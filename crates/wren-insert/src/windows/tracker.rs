//! Remembers the last foreground window that was not one of Wren's, so "Paste" in Wren's own
//! windows goes back to the app the person was using (finding R7).

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, IsIconic, IsWindow, PeekMessageW,
    PostThreadMessageW, SetForegroundWindow, ShowWindow, EVENT_SYSTEM_FOREGROUND, MSG, PM_NOREMOVE,
    SW_RESTORE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT,
};
use wren_core::WrenError;

static LAST_EXTERNAL: AtomicIsize = AtomicIsize::new(0);

fn is_external(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    let mut pid = 0u32;
    // SAFETY: valid out-pointer; a stale handle gives pid 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    // SAFETY: no arguments.
    pid != 0 && pid != unsafe { GetCurrentProcessId() }
}

unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if is_external(hwnd) {
        LAST_EXTERNAL.store(hwnd.0 as isize, Ordering::SeqCst);
    }
}

/// Watches foreground changes on its own thread. Dropping it stops the thread.
pub(crate) struct ForegroundTracker {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl ForegroundTracker {
    pub(crate) fn start() -> Option<Self> {
        // SAFETY: no arguments.
        let now = unsafe { GetForegroundWindow() };
        if is_external(now) {
            LAST_EXTERNAL.store(now.0 as isize, Ordering::SeqCst);
        }
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("wren-foreground".into())
            .spawn(move || {
                // SAFETY: the event hook and message loop belong to this thread; the hook is
                // removed before it ends.
                unsafe {
                    let mut msg = MSG::default();
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                    let hook = SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND,
                        EVENT_SYSTEM_FOREGROUND,
                        None,
                        Some(on_foreground),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    );
                    let _ = tx.send(GetCurrentThreadId());
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                    if !hook.is_invalid() {
                        let _ = UnhookWinEvent(hook);
                    }
                }
            })
            .ok()?;
        let thread_id = rx.recv().ok()?;
        Some(Self {
            thread_id,
            thread: Some(thread),
        })
    }
}

impl Drop for ForegroundTracker {
    fn drop(&mut self) {
        // SAFETY: posting to our own thread.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Brings the last non-Wren window back to the front and waits for it to have focus.
/// Windows only allows this while Wren is in the foreground, which is the case when the
/// person has just clicked something in a Wren window.
pub(crate) fn activate_last(mut sleep: impl FnMut(Duration)) -> Result<(), WrenError> {
    let hwnd = HWND(LAST_EXTERNAL.load(Ordering::SeqCst) as *mut _);
    // SAFETY: window calls on a handle that may be stale; IsWindow checks it first.
    unsafe {
        if hwnd.is_invalid() || !IsWindow(Some(hwnd)).as_bool() {
            return Err(WrenError::NoTarget);
        }
        if GetForegroundWindow() == hwnd {
            return Ok(());
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        // SAFETY: no arguments.
        if unsafe { GetForegroundWindow() } == hwnd {
            // Give the window a moment to put focus back into its field.
            sleep(Duration::from_millis(80));
            return Ok(());
        }
        sleep(Duration::from_millis(20));
    }
    Err(WrenError::NoTarget)
}
