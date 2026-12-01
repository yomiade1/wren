//! The Windows [`Inserter`].
//!
//! Insertion runs on one dedicated thread that owns a message-only window: the clipboard
//! needs an owner window whose thread answers messages (other apps' clipboard calls wait on
//! it), and every wait on that thread keeps answering them. The thread also puts the saved
//! clipboard back [`RESTORE_DELAY`] after a paste, if nothing else has changed the clipboard
//! by then. A new insertion waits for a pending restore first, so it never saves Wren's own
//! text as "the previous clipboard".
//!
//! Capture runs on the caller's thread (a session worker), as does the correction observer
//! on a thread of its own.

mod capture;
mod clipboard;
mod keys;
mod tracker;

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{w, HRESULT};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RPC_E_CHANGED_MODE, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    MsgWaitForMultipleObjects, PeekMessageW, PostThreadMessageW, RegisterClassW, HWND_MESSAGE, MSG,
    PM_NOREMOVE, PM_REMOVE, QS_ALLINPUT, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_QUIT, WNDCLASSW,
};
use wren_core::{CancelToken, WrenError};

use crate::correction::{detect, Correction};
use crate::deliver::{deliver, Backend, Delivery, InsertOptions, NotInserted};
use crate::target::Target;
use crate::Inserter;

use capture::{field_text, runtime_id, snapshot, Uia};
use clipboard::Saved;

/// Time between pasting and putting the previous clipboard back. Slow apps (Word, Excel)
/// read the clipboard some time after Ctrl+V arrives; restoring too early would paste the
/// old content.
pub const RESTORE_DELAY: Duration = Duration::from_millis(1_000);

/// The correction observer reads the field this often, this many times.
const WATCH_EVERY: Duration = Duration::from_millis(2_500);
const WATCH_TIMES: u32 = 6;
/// Longest field text the observer reads.
const WATCH_LIMIT: i32 = 20_000;

const WM_WAKE: u32 = WM_APP + 1;

/// Longest wait for one insertion. Covers the modifier wait (1.5 s), focus settling, a
/// pending restore (1 s) and reading a large clipboard, with room to spare. The time the
/// typed fallback would need for the text is added to it.
pub const INSERT_TIMEOUT: Duration = Duration::from_secs(10);

/// COM for the current thread, released on drop if this guard initialised it.
pub(crate) struct ComGuard {
    owned: bool,
}

impl ComGuard {
    pub(crate) fn init() -> Result<Self, HRESULT> {
        // SAFETY: balanced by CoUninitialize in Drop when it succeeded.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self { owned: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self { owned: false })
        } else {
            Err(hr)
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: matches the successful CoInitializeEx on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Handles every message waiting for this thread (our window's and the clipboard's).
fn pump() {
    let mut msg = MSG::default();
    // SAFETY: standard message pumping on the current thread.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}

/// Sleeps while still answering messages.
fn pump_sleep(duration: Duration) {
    let deadline = Instant::now() + duration;
    loop {
        pump();
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        // SAFETY: waits on this thread's message queue only.
        unsafe { MsgWaitForMultipleObjects(None, false, left.as_millis() as u32, QS_ALLINPUT) };
    }
}

unsafe extern "system" fn owner_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: default handling for our message-only window.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

struct InsertJob {
    target: Target,
    text: String,
    options: InsertOptions,
    reply: Sender<Result<Delivery, NotInserted>>,
}

enum Job {
    Insert(Box<InsertJob>),
    /// Runs on the insert thread with its clipboard owner window (tests only).
    #[cfg(test)]
    Run(Box<dyn FnOnce(HWND) + Send>),
}

/// What the insert thread is doing, so a timeout can say where it stopped.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Stage {
    Idle,
    PreviousClipboard,
    Modifiers,
    Focus,
    Clipboard,
    Paste,
    Typing,
}

impl Stage {
    fn describe(value: u8) -> &'static str {
        match value {
            v if v == Stage::Idle as u8 => "not started",
            v if v == Stage::PreviousClipboard as u8 => "putting the previous clipboard back",
            v if v == Stage::Modifiers as u8 => "waiting for modifier keys",
            v if v == Stage::Focus as u8 => "checking the focused field",
            v if v == Stage::Clipboard as u8 => "using the clipboard",
            v if v == Stage::Paste as u8 => "sending the paste keys",
            _ => "typing",
        }
    }
}

/// The insert thread's side of [`Backend`].
struct Worker {
    stage: Arc<AtomicU8>,
    owner: HWND,
    uia: Option<Uia>,
    /// Saved clipboard waiting to go back, with the sequence number after our text went on.
    pending: Option<(Instant, Saved, u32)>,
    /// Set by `set_clipboard`, picked up by `restore_clipboard_later`.
    saved: Option<(Saved, u32)>,
}

impl Worker {
    fn stage(&self, stage: Stage) {
        self.stage.store(stage as u8, Ordering::Relaxed);
    }

    fn restore_now(&mut self) {
        let Some((_, saved, sequence)) = self.pending.take() else {
            return;
        };
        if !clipboard::still_ours(self.owner, sequence) {
            tracing::info!("clipboard changed after pasting; not restoring it");
            return;
        }
        match clipboard::open(self.owner, pump_sleep) {
            Ok(open) => {
                // Checked again with the clipboard open, so nothing can slip in between.
                if clipboard::still_ours(self.owner, sequence) {
                    clipboard::restore(&open, saved);
                }
            }
            Err(_) => tracing::info!("clipboard busy; previous content not restored"),
        }
    }

    /// Waits for a pending restore to fall due, then does it.
    fn finish_pending(&mut self) {
        if let Some((due, _, _)) = &self.pending {
            pump_sleep(due.saturating_duration_since(Instant::now()));
            self.restore_now();
        }
    }
}

impl Backend for Worker {
    fn current(&mut self) -> Target {
        self.stage(Stage::Focus);
        snapshot(self.uia.as_ref(), false, false)
    }

    fn release_modifiers(&mut self, limit: Duration) {
        self.stage(Stage::Modifiers);
        keys::release_modifiers(limit, pump_sleep);
    }

    fn sleep(&mut self, duration: Duration) {
        pump_sleep(duration);
    }

    fn set_clipboard(&mut self, text: &str, keep_previous: bool) -> Result<(), WrenError> {
        self.saved = None;
        self.stage(Stage::Clipboard);
        let open = clipboard::open(self.owner, pump_sleep)?;
        let saved = if keep_previous {
            let saved = clipboard::save(&open);
            if let Some(saved) = &saved {
                if saved.skipped > 0 {
                    tracing::info!(skipped = saved.skipped, "some clipboard formats not saved");
                }
            }
            saved
        } else {
            None
        };
        clipboard::put_text(&open, text)?;
        // Closed first: the counter that names our content is the one after closing.
        drop(open);
        let sequence = clipboard::sequence();
        self.saved = saved.map(|saved| (saved, sequence));
        Ok(())
    }

    fn paste(&mut self, shift: bool) -> Result<(), WrenError> {
        self.stage(Stage::Paste);
        keys::paste(shift)
    }

    fn type_text(&mut self, text: &str) -> Result<(), WrenError> {
        // Typing takes a while (see `keys::TYPE_PAUSE`); stop if another window comes to
        // the front meanwhile.
        // SAFETY: no arguments.
        let front = || unsafe { GetForegroundWindow() };
        let start = front();
        self.stage(Stage::Typing);
        keys::type_text(text, pump_sleep, || front() == start)
    }

    fn restore_clipboard_later(&mut self) {
        if let Some((saved, sequence)) = self.saved.take() {
            self.pending = Some((Instant::now() + RESTORE_DELAY, saved, sequence));
        }
    }
}

fn run_worker(jobs: Receiver<Job>, ready: Sender<Result<u32, String>>, stage: Arc<AtomicU8>) {
    let _com = match ComGuard::init() {
        Ok(com) => com,
        Err(hr) => {
            let _ = ready.send(Err(format!("COM 0x{:08X}", hr.0 as u32)));
            return;
        }
    };
    // SAFETY: registers a class and creates a message-only window on this thread; it is
    // destroyed before the thread ends.
    let owner = unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let instance = GetModuleHandleW(None).ok();
        let class = WNDCLASSW {
            lpfnWndProc: Some(owner_proc),
            hInstance: instance.map(Into::into).unwrap_or_default(),
            lpszClassName: w!("WrenClipboardOwner"),
            ..WNDCLASSW::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("WrenClipboardOwner"),
            w!("Wren"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            instance.map(Into::into),
            None,
        )
    };
    let owner = match owner {
        Ok(owner) => owner,
        Err(e) => {
            let _ = ready.send(Err(format!("clipboard window: {e}")));
            return;
        }
    };
    // SAFETY: no arguments.
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));

    let mut worker = Worker {
        stage,
        owner,
        uia: Uia::new(),
        pending: None,
        saved: None,
    };
    loop {
        // Messages first, then jobs, then sleep until a message, a job (which posts WM_WAKE)
        // or the pending restore. The order matters: a job is put in the channel before its
        // WM_WAKE is posted, so a WM_WAKE removed here always has its job found just below,
        // and one posted later ends the wait. Looking for jobs first and removing messages
        // second lost the wake-up now and then, and the insertion sat there until it timed
        // out (found by the M8 Notepad runs).
        let mut msg = MSG::default();
        let mut quit = false;
        // SAFETY: standard pumping on this thread.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    quit = true;
                }
                DispatchMessageW(&msg);
            }
        }
        if quit {
            break;
        }
        match jobs.try_recv() {
            Ok(Job::Insert(job)) => {
                worker.stage(Stage::PreviousClipboard);
                worker.finish_pending();
                let result = deliver(&mut worker, &job.target, &job.text, job.options);
                worker.stage(Stage::Idle);
                let _ = job.reply.send(result);
                continue;
            }
            #[cfg(test)]
            Ok(Job::Run(work)) => {
                worker.finish_pending();
                work(worker.owner);
                continue;
            }
            Err(mpsc::TryRecvError::Disconnected) => break,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        let wait = match &worker.pending {
            Some((due, _, _)) => {
                let left = due.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    worker.restore_now();
                    continue;
                }
                left.as_millis() as u32
            }
            None => u32::MAX, // INFINITE
        };
        // SAFETY: waits on this thread's message queue only.
        unsafe { MsgWaitForMultipleObjects(None, false, wait, QS_ALLINPUT) };
    }
    worker.finish_pending();
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(owner) };
}

/// The Windows implementation of [`Inserter`].
pub struct WindowsInserter {
    /// The insert thread's current [`Stage`].
    stage: Arc<AtomicU8>,
    jobs: Mutex<Option<Sender<Job>>>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
    _tracker: Option<tracker::ForegroundTracker>,
}

impl WindowsInserter {
    /// Starts the insert thread and the foreground tracker.
    pub fn start() -> Result<Self, WrenError> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let stage = Arc::new(AtomicU8::new(Stage::Idle as u8));
        let worker_stage = Arc::clone(&stage);
        let thread = std::thread::Builder::new()
            .name("wren-insert".into())
            .spawn(move || run_worker(rx, ready_tx, worker_stage))
            .map_err(|e| WrenError::InputRejected {
                reason: format!("could not start the insert thread: {e}"),
            })?;
        let thread_id = match ready_rx.recv() {
            Ok(Ok(id)) => id,
            Ok(Err(reason)) => return Err(WrenError::InputRejected { reason }),
            Err(_) => {
                return Err(WrenError::InputRejected {
                    reason: "the insert thread ended during start-up".into(),
                })
            }
        };
        Ok(Self {
            stage,
            jobs: Mutex::new(Some(tx)),
            thread_id,
            thread: Some(thread),
            _tracker: tracker::ForegroundTracker::start(),
        })
    }
}

impl Drop for WindowsInserter {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.take();
        }
        // SAFETY: posting to our own thread.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Inserter for WindowsInserter {
    fn capture(&self, read_context: bool) -> Target {
        let _com = ComGuard::init();
        let uia = Uia::new();
        snapshot(uia.as_ref(), true, read_context)
    }

    fn activate_last_app(&self) -> Result<(), WrenError> {
        tracker::activate_last(std::thread::sleep)
    }

    fn insert(
        &self,
        target: &Target,
        text: &str,
        options: InsertOptions,
    ) -> Result<Delivery, NotInserted> {
        // Only the typed fallback takes long, but which path runs is decided on the thread.
        let timeout = INSERT_TIMEOUT + keys::typing_time(text);
        let (reply, result) = mpsc::channel();
        let job = Job::Insert(Box::new(InsertJob {
            target: target.clone(),
            text: text.to_owned(),
            options,
            reply,
        }));
        let sent = self
            .jobs
            .lock()
            .ok()
            .and_then(|jobs| jobs.as_ref().map(|tx| tx.send(job).is_ok()))
            .unwrap_or(false);
        // SAFETY: posting to our own thread to wake it.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_WAKE, WPARAM(0), LPARAM(0)) };
        let stopped = || NotInserted {
            error: WrenError::InputRejected {
                reason: "the insert thread has stopped".into(),
            },
            on_clipboard: false,
        };
        if !sent {
            return Err(stopped());
        }
        match result.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(stopped()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Usually another app that is slow to hand over its clipboard data. The
                // session must not wait forever; the text is still in Wren and history.
                let stage = Stage::describe(self.stage.load(Ordering::Relaxed));
                tracing::warn!(stage, "insertion did not finish in time");
                Err(NotInserted {
                    error: WrenError::InputRejected {
                        reason: format!(
                            "insertion did not finish in {} s ({stage})",
                            timeout.as_secs()
                        ),
                    },
                    on_clipboard: false,
                })
            }
        }
    }

    fn watch_corrections(
        &self,
        target: &Target,
        pasted: &str,
        cancel: CancelToken,
        found: Box<dyn FnOnce(Correction) + Send>,
    ) {
        let Some(element) = target.focus.as_ref().map(|f| f.element.clone()) else {
            return;
        };
        if element.is_empty() || target.is_password() {
            return;
        }
        let pasted = normalise(pasted);
        let _ = std::thread::Builder::new()
            .name("wren-corrections".into())
            .spawn(move || watch(&element, &pasted, &cancel, found));
    }
}

fn normalise(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn watch(
    element_id: &[i32],
    pasted: &str,
    cancel: &CancelToken,
    found: Box<dyn FnOnce(Correction) + Send>,
) {
    let Ok(_com) = ComGuard::init() else {
        return;
    };
    let Some(uia) = Uia::new() else {
        return;
    };
    std::thread::sleep(Duration::from_millis(500));
    // The field that has focus just after pasting must be the field pasted into.
    let Some(element) = uia.focused().filter(|el| runtime_id(el) == element_id) else {
        return;
    };
    let Some(baseline) = field_text(&element, WATCH_LIMIT).map(|t| normalise(&t)) else {
        return;
    };
    if !baseline.contains(pasted) {
        return;
    }
    for _ in 0..WATCH_TIMES {
        std::thread::sleep(WATCH_EVERY);
        if cancel.is_cancelled() {
            return;
        }
        let Some(now) = field_text(&element, WATCH_LIMIT).map(|t| normalise(&t)) else {
            return;
        };
        if let Some(correction) = detect(&baseline, &now, pasted) {
            found(correction);
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    //! These drive a real Notepad window and the real clipboard, so they need an interactive
    //! desktop and change what is on the clipboard. Ignored by default; run with
    //! `cargo test -p wren-insert -- --ignored --test-threads=1`.

    use super::*;
    use crate::target::Access;
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::GetClipboardData;
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    fn clipboard_text(inserter: &WindowsInserter) -> Option<String> {
        let _ = inserter;
        let open = clipboard::open(HWND::default(), std::thread::sleep).ok()?;
        // SAFETY: the clipboard is open; the text is read while its memory is locked.
        let text = unsafe {
            let handle = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
            let memory = HGLOBAL(handle.0);
            let ptr = GlobalLock(memory) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let text = windows::core::PCWSTR(ptr).to_string().ok();
            let _ = GlobalUnlock(memory);
            text
        };
        drop(open);
        text
    }

    /// Whether the clipboard holds data in the named (registered) format.
    fn clipboard_has(format_name: &str) -> bool {
        use windows::Win32::System::DataExchange::{
            IsClipboardFormatAvailable, RegisterClipboardFormatW,
        };
        // SAFETY: plain calls with a valid string.
        unsafe {
            let format = RegisterClipboardFormatW(&windows::core::HSTRING::from(format_name));
            format != 0 && IsClipboardFormatAvailable(format).is_ok()
        }
    }

    /// Replaces the clipboard from the test's own thread with no owner window, as another
    /// program copying something would.
    fn set_clipboard_as_another_app(text: &str) {
        let open = clipboard::open(HWND::default(), std::thread::sleep).expect("open");
        clipboard::put_text(&open, text).expect("put");
    }

    /// Saves the clipboard of whoever runs the test and puts it back when dropped, even if
    /// the test fails. Both happen on the insert thread, which owns a clipboard window.
    struct KeepClipboard<'a> {
        inserter: &'a WindowsInserter,
        saved: Option<Saved>,
    }

    impl WindowsInserter {
        fn run_on_thread<T: Send + 'static>(
            &self,
            work: impl FnOnce(HWND) -> T + Send + 'static,
        ) -> T {
            let (tx, rx) = mpsc::channel();
            let job = Job::Run(Box::new(move |owner| {
                let _ = tx.send(work(owner));
            }));
            self.jobs
                .lock()
                .expect("jobs")
                .as_ref()
                .expect("running")
                .send(job)
                .expect("send");
            // SAFETY: posting to our own thread to wake it.
            let _ = unsafe { PostThreadMessageW(self.thread_id, WM_WAKE, WPARAM(0), LPARAM(0)) };
            rx.recv().expect("reply")
        }
    }

    impl<'a> KeepClipboard<'a> {
        fn save(inserter: &'a WindowsInserter) -> Self {
            let saved = inserter.run_on_thread(|owner| {
                clipboard::open(owner, std::thread::sleep)
                    .ok()
                    .and_then(|open| clipboard::save(&open))
            });
            Self { inserter, saved }
        }
    }

    impl Drop for KeepClipboard<'_> {
        fn drop(&mut self) {
            if let Some(saved) = self.saved.take() {
                self.inserter.run_on_thread(move |owner| {
                    // Only over the test's own leftovers: if the person copied something
                    // while the test ran, the clipboard is no longer the insert thread's
                    // and their copy stays.
                    // SAFETY: no arguments.
                    let ours = unsafe { windows::Win32::System::DataExchange::GetClipboardOwner() }
                        .is_ok_and(|current| current == owner);
                    if !ours {
                        return;
                    }
                    if let Ok(open) = clipboard::open(owner, std::thread::sleep) {
                        clipboard::restore(&open, saved);
                    }
                });
            }
        }
    }

    fn notepad_text(uia: &Uia) -> String {
        normalise(
            &uia.focused()
                .and_then(|el| field_text(&el, 100_000))
                .unwrap_or_default(),
        )
    }

    /// A Notepad window opened by the test, and only that one. On Windows 11 `notepad.exe`
    /// hands over to a Notepad process that may already be running with the person's own
    /// documents, so the test's window is the one that was not there before, never "any
    /// Notepad". Dropping it empties and closes that window, also when the test fails.
    struct TestNotepad {
        window: isize,
        launcher: std::process::Child,
    }

    fn notepad_windows() -> Vec<isize> {
        use windows::core::BOOL;
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetClassNameW, IsWindowVisible,
        };
        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
            // SAFETY: lparam is the Vec passed below, alive for the whole enumeration.
            let list = unsafe { &mut *(lparam.0 as *mut Vec<isize>) };
            let mut class = [0u16; 64];
            // SAFETY: plain window queries on a handle Windows just gave us.
            let (len, visible) = unsafe {
                (
                    GetClassNameW(hwnd, &mut class),
                    IsWindowVisible(hwnd).as_bool(),
                )
            };
            if visible && String::from_utf16_lossy(&class[..len.max(0) as usize]) == "Notepad" {
                list.push(hwnd.0 as isize);
            }
            BOOL(1)
        }
        let mut list: Vec<isize> = Vec::new();
        // SAFETY: the callback only uses the pointer during this call.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut list as *mut Vec<isize> as isize)) };
        list
    }

    impl TestNotepad {
        fn open() -> Self {
            use std::process::Stdio;
            let before = notepad_windows();
            // No inherited output: the launcher can outlive the test and would keep a pipe
            // to `cargo test | ...` open (it looked like a hang).
            let launcher = std::process::Command::new("notepad.exe")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("notepad");
            let mut notepad = Self {
                window: 0,
                launcher,
            };
            let deadline = Instant::now() + Duration::from_secs(15);
            while notepad.window == 0 {
                assert!(
                    Instant::now() < deadline,
                    "Notepad did not open a new window"
                );
                std::thread::sleep(Duration::from_millis(200));
                let new = notepad_windows().into_iter().find(|w| !before.contains(w));
                notepad.window = new.unwrap_or(0);
            }
            notepad
        }

        fn hwnd(&self) -> HWND {
            HWND(self.window as *mut core::ffi::c_void)
        }

        fn in_front(&self) -> bool {
            // SAFETY: no arguments.
            unsafe { GetForegroundWindow() == self.hwnd() }
        }

        /// A test run from a terminal is not the foreground process, so Windows opens Notepad
        /// behind it. Bring it forward the way a test may (not something Wren itself does).
        fn bring_forward(&self) {
            use windows::Win32::System::Threading::AttachThreadInput;
            use windows::Win32::UI::WindowsAndMessaging::{
                BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId,
                SetForegroundWindow,
            };
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                // SAFETY: test-only window calls on a window this test opened.
                let front = unsafe {
                    let theirs = GetWindowThreadProcessId(GetForegroundWindow(), None);
                    let ours = GetCurrentThreadId();
                    let _ = AttachThreadInput(ours, theirs, true);
                    let _ = BringWindowToTop(self.hwnd());
                    let _ = SetForegroundWindow(self.hwnd());
                    let _ = AttachThreadInput(ours, theirs, false);
                    GetForegroundWindow() == self.hwnd()
                };
                if front {
                    return;
                }
                assert!(Instant::now() < deadline, "could not bring Notepad forward");
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }

    impl Drop for TestNotepad {
        fn drop(&mut self) {
            use windows::Win32::UI::Accessibility::{
                IUIAutomationValuePattern, UIA_ValuePatternId,
            };
            use windows::Win32::UI::WindowsAndMessaging::{
                GetForegroundWindow, PostMessageW, WM_CLOSE,
            };
            // Empty the text first, so Notepad neither asks to save nor keeps the test's text
            // for its next start. Only while our window is the one in front.
            // SAFETY: test-only calls on a window this test opened; COM on live interfaces.
            unsafe {
                if self.window != 0 && GetForegroundWindow() == self.hwnd() {
                    if let Some(el) = Uia::new().and_then(|uia| uia.focused()) {
                        if let Ok(value) =
                            el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        {
                            let _ = value.SetValue(&windows::core::BSTR::new());
                        }
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
                if self.window != 0 {
                    let _ = PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            let _ = self.launcher.kill();
            let _ = self.launcher.wait();
        }
    }

    /// Opens Notepad, pastes into it through the real inserter and reads the result back.
    /// Checks the paste, that the previous clipboard comes back, typing (the fallback), and
    /// that a changed field is refused with the text left on the clipboard.
    #[test]
    #[ignore = "needs an interactive desktop; opens Notepad and uses the clipboard"]
    fn notepad_round_trip() {
        let _com = ComGuard::init().expect("com");
        let uia = Uia::new().expect("uia");
        // Whatever the person running this had on the clipboard is put back at the end.
        let inserter = WindowsInserter::start().expect("start");
        let _theirs = KeepClipboard::save(&inserter);
        let notepad = TestNotepad::open();
        eprintln!("step: notepad started");
        notepad.bring_forward();
        eprintln!("step: notepad in front");
        let deadline = Instant::now() + Duration::from_secs(10);
        // Wait for the focus to settle: a window that has just opened reports its text box
        // a moment after it reports itself. Two identical captures in a row, in our window.
        let mut last: Option<Target> = None;
        let target = loop {
            let t = inserter.capture(true);
            let ours =
                t.window == notepad.window && t.focus.as_ref().is_some_and(|f| f.window != 0);
            if ours && last.as_ref().is_some_and(|l| l.focus == t.focus) {
                break t;
            }
            assert!(Instant::now() < deadline, "Notepad never got focus: {t:?}");
            last = ours.then_some(t);
            std::thread::sleep(Duration::from_millis(250));
        };
        eprintln!("step: target {target:?}");
        assert_eq!(target.access, Access::Normal);
        assert!(!target.is_password());

        let copy = InsertOptions {
            copy_only: true,
            restore_clipboard: false,
        };
        inserter
            .insert(&Target::default(), "previous clipboard", copy)
            .expect("copied");
        eprintln!("step: clipboard set");
        let marker = format!("Wren check {}", std::process::id());
        let paste = InsertOptions {
            copy_only: false,
            restore_clipboard: true,
        };
        match inserter.insert(&target, &marker, paste) {
            Ok(delivery) => assert_eq!(delivery, Delivery::Pasted),
            Err(refused) => panic!(
                "paste refused: {} (on clipboard: {}); now: {:?}",
                refused.error.code(),
                refused.on_clipboard,
                inserter.capture(false)
            ),
        }
        eprintln!("step: pasted");
        std::thread::sleep(RESTORE_DELAY + Duration::from_millis(600));
        let text = notepad_text(&uia);
        assert!(text.contains(&marker), "Notepad has {text:?}");
        assert_eq!(
            clipboard_text(&inserter).as_deref(),
            Some("previous clipboard"),
            "the previous clipboard was put back"
        );

        eprintln!("step: paste checked");
        // Dictated text on the clipboard is marked to stay out of Windows clipboard history
        // and cloud sync (plan, section 4).
        inserter
            .insert(&Target::default(), "kept out of history", copy)
            .expect("copied");
        for name in [
            "ExcludeClipboardContentFromMonitorProcessing",
            "CanIncludeInClipboardHistory",
            "CanUploadToCloudClipboard",
        ] {
            assert!(clipboard_has(name), "{name} is not on the clipboard");
        }
        // The previous clipboard is put back only if nothing else changed the clipboard:
        // here "another app" copies something right after the paste, and that must stay.
        let second = format!(" second {}", std::process::id());
        match inserter.insert(&target, &second, paste) {
            Ok(delivery) => assert_eq!(delivery, Delivery::Pasted),
            Err(refused) => panic!("second paste refused: {}", refused.error.code()),
        }
        // A moment later, once Notepad has taken the paste, but before Wren's restore is due.
        std::thread::sleep(RESTORE_DELAY / 3);
        set_clipboard_as_another_app("copied by someone else");
        std::thread::sleep(RESTORE_DELAY + Duration::from_millis(600));
        assert_eq!(
            clipboard_text(&inserter).as_deref(),
            Some("copied by someone else"),
            "a clipboard changed by someone else is left alone"
        );
        let text = notepad_text(&uia);
        assert!(text.contains(second.trim_start()), "Notepad has {text:?}");

        eprintln!("step: clipboard rules checked");
        // Typing, the fallback when another app holds the clipboard.
        let typed = " typed \u{e9}\u{1F600}";
        // Only ever into the test's own window: if someone brings another window forward,
        // the typing stops rather than landing in their work.
        keys::type_text(typed, std::thread::sleep, || notepad.in_front()).expect("typed");
        std::thread::sleep(Duration::from_millis(500));
        let text = notepad_text(&uia);
        assert!(
            text.contains(typed.trim_start()),
            "Notepad has {text:?} ({})",
            text.escape_unicode()
        );

        eprintln!("step: typing checked");
        // A changed field is refused; the text stays on the clipboard, not in Notepad.
        let mut moved = target.clone();
        moved.focus.as_mut().expect("focus").element = vec![1, 2, 3];
        let refused = inserter
            .insert(&moved, "should not appear", paste)
            .expect_err("refused");
        assert_eq!(refused.error.code(), "target_changed");
        assert!(refused.on_clipboard);
        assert_eq!(
            clipboard_text(&inserter).as_deref(),
            Some("should not appear")
        );
        assert!(!notepad_text(&uia).contains("should not appear"));
    }

    #[test]
    #[ignore = "needs an interactive desktop"]
    fn own_process_is_not_elevated_relative_to_itself() {
        let target = WindowsInserter::start().expect("start").capture(true);
        // Whatever has focus while the test runs (a terminal), it is a real window.
        assert_ne!(target.window, 0);
        assert!(!target.process.is_empty());
        assert_ne!(target.access, Access::Elevated);
    }

    #[test]
    fn typing_turns_line_breaks_into_enter() {
        let inputs = keys::typing_inputs("a\r\nb\n\u{1F600}");
        // a (2) + Enter (2) + b (2) + Enter (2) + emoji as two UTF-16 units (4).
        assert_eq!(inputs.len(), 12);
    }
}
