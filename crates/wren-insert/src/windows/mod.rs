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

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{w, HRESULT};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RPC_E_CHANGED_MODE, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MsgWaitForMultipleObjects,
    PeekMessageW, PostThreadMessageW, RegisterClassW, HWND_MESSAGE, MSG, PM_NOREMOVE, PM_REMOVE,
    QS_ALLINPUT, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_QUIT, WNDCLASSW,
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
/// pending restore (1 s) and reading a large clipboard, with room to spare.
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

/// The insert thread's side of [`Backend`].
struct Worker {
    owner: HWND,
    uia: Option<Uia>,
    /// Saved clipboard waiting to go back, with the sequence number after our text went on.
    pending: Option<(Instant, Saved, u32)>,
    /// Set by `set_clipboard`, picked up by `restore_clipboard_later`.
    saved: Option<(Saved, u32)>,
}

impl Worker {
    fn restore_now(&mut self) {
        let Some((_, saved, sequence)) = self.pending.take() else {
            return;
        };
        if !clipboard::unchanged_since(sequence) {
            tracing::info!("clipboard changed after pasting; not restoring it");
            return;
        }
        match clipboard::open(self.owner, pump_sleep) {
            Ok(open) => {
                // Checked again with the clipboard open, so nothing can slip in between.
                if clipboard::unchanged_since(sequence) {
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
        snapshot(self.uia.as_ref(), false, false)
    }

    fn release_modifiers(&mut self, limit: Duration) {
        keys::release_modifiers(limit, pump_sleep);
    }

    fn sleep(&mut self, duration: Duration) {
        pump_sleep(duration);
    }

    fn set_clipboard(&mut self, text: &str, keep_previous: bool) -> Result<(), WrenError> {
        self.saved = None;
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
        let sequence = clipboard::put_text(&open, text)?;
        self.saved = saved.map(|saved| (saved, sequence));
        Ok(())
    }

    fn paste(&mut self, shift: bool) -> Result<(), WrenError> {
        keys::paste(shift)
    }

    fn type_text(&mut self, text: &str) -> Result<(), WrenError> {
        keys::type_text(text, pump_sleep)
    }

    fn restore_clipboard_later(&mut self) {
        if let Some((saved, sequence)) = self.saved.take() {
            self.pending = Some((Instant::now() + RESTORE_DELAY, saved, sequence));
        }
    }
}

fn run_worker(jobs: Receiver<Job>, ready: Sender<Result<u32, String>>) {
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
        owner,
        uia: Uia::new(),
        pending: None,
        saved: None,
    };
    loop {
        // Jobs first, then messages; then sleep until a message, a job (which posts WM_WAKE)
        // or the pending restore.
        match jobs.try_recv() {
            Ok(Job::Insert(job)) => {
                worker.finish_pending();
                let result = deliver(&mut worker, &job.target, &job.text, job.options);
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
        let thread = std::thread::Builder::new()
            .name("wren-insert".into())
            .spawn(move || run_worker(rx, ready_tx))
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
        match result.recv_timeout(INSERT_TIMEOUT) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(stopped()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Usually another app that is slow to hand over its clipboard data. The
                // session must not wait forever; the text is still in Wren and history.
                tracing::warn!("insertion did not finish in time");
                Err(NotInserted {
                    error: WrenError::InputRejected {
                        reason: format!(
                            "insertion did not finish in {} s",
                            INSERT_TIMEOUT.as_secs()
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
        let mut child = std::process::Command::new("notepad.exe")
            .spawn()
            .expect("notepad");
        eprintln!("step: notepad started");
        // A test run from a terminal is not the foreground process, so Windows opens Notepad
        // behind it. Bring it forward the way a test may (not something Wren itself does).
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            // SAFETY: test-only window calls on handles from FindWindow.
            let found = unsafe {
                use windows::Win32::System::Threading::AttachThreadInput;
                use windows::Win32::UI::WindowsAndMessaging::{
                    BringWindowToTop, FindWindowW, GetForegroundWindow, GetWindowThreadProcessId,
                    SetForegroundWindow,
                };
                match FindWindowW(w!("Notepad"), None) {
                    Ok(hwnd) if !hwnd.is_invalid() => {
                        let theirs = GetWindowThreadProcessId(GetForegroundWindow(), None);
                        let ours = GetCurrentThreadId();
                        let _ = AttachThreadInput(ours, theirs, true);
                        let _ = BringWindowToTop(hwnd);
                        let _ = SetForegroundWindow(hwnd);
                        let _ = AttachThreadInput(ours, theirs, false);
                        GetForegroundWindow() == hwnd
                    }
                    _ => false,
                }
            };
            if found {
                break;
            }
            assert!(Instant::now() < deadline, "could not bring Notepad forward");
            std::thread::sleep(Duration::from_millis(200));
        }
        eprintln!("step: notepad in front");
        let target = loop {
            let t = inserter.capture(true);
            if t.process.eq_ignore_ascii_case("notepad.exe") && t.focus.is_some() {
                break t;
            }
            assert!(Instant::now() < deadline, "Notepad never got focus: {t:?}");
            std::thread::sleep(Duration::from_millis(100));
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
        assert_eq!(
            inserter.insert(&target, &marker, paste).ok(),
            Some(Delivery::Pasted)
        );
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
        // Typing, the fallback when another app holds the clipboard.
        let typed = " typed \u{e9}\u{1F600}";
        keys::type_text(typed, std::thread::sleep).expect("typed");
        std::thread::sleep(Duration::from_millis(500));
        let text = notepad_text(&uia);
        assert!(text.contains(typed.trim_start()), "Notepad has {text:?}");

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

        let _ = child.kill();
        let _ = child.wait();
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
