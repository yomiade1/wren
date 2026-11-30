//! The low-level keyboard hook on its own thread (finding R1).
//!
//! The legacy hook shared the UI thread, which also did slow work; Windows silently removes a
//! low-level hook whose callback is too slow, and the install result was never checked. Here:
//!
//! - The hook lives on a dedicated, high-priority thread whose only job is its message loop.
//!   The callback runs [`Filter::decide`], sends at most one event down a channel and returns.
//! - Installation is checked; [`KeyboardHook::start`] fails with
//!   [`WrenError::ShortcutUnavailable`] when Windows refuses.
//! - A watchdog notices when Windows has removed the hook and installs it again. When the
//!   person has been using the keyboard or mouse in the last two seconds but the hook has not
//!   seen a key for [`PROBE_AFTER`], it injects one invisible probe keystroke (an unassigned
//!   key, swallowed by the hook itself). If the probe does not come back, the hook is gone
//!   and is re-installed. Probing only right after real input means it never keeps an idle
//!   PC awake.

use std::cell::RefCell;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetLastInputInfo, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, LASTINPUTINFO, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KillTimer, PeekMessageW, PostThreadMessageW, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_UP, MSG,
    PM_NOREMOVE, WH_KEYBOARD_LL, WM_QUIT, WM_TIMER, WM_USER,
};
use wren_core::WrenError;

use crate::filter::{
    Filter, HookShared, KeyEvent, RawKey, Synthetic, PROBE_TAG, VK_UNASSIGNED, WREN_INPUT_TAG,
};

/// How often the watchdog looks.
const WATCHDOG_TICK: Duration = Duration::from_secs(2);
/// The hook has seen no key for this long while the person was active: probe it.
pub const PROBE_AFTER: Duration = Duration::from_secs(15);
/// "Active" means real input this recently.
const RECENT_INPUT: Duration = Duration::from_secs(2);

/// Posted to the hook thread to ask for an immediate re-install (tests and diagnostics).
const WM_REINSTALL: u32 = WM_USER + 1;

/// What the hook thread reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookEvent {
    Key(KeyEvent),
    /// Windows had removed the hook; it has been installed again.
    Reinstalled,
    /// The hook is gone and could not be installed again. Retried every few seconds.
    Failed {
        reason: String,
    },
}

struct HookState {
    filter: Filter,
    shared: Arc<HookShared>,
    events: Sender<HookEvent>,
    /// Last time the callback saw a key that was not Wren's.
    last_key: Instant,
    probe_seen: bool,
}

thread_local! {
    static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

/// The running hook. Dropping it removes the hook and ends its thread.
pub struct KeyboardHook {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl KeyboardHook {
    /// Installs the hook on a new thread. Returns once it is installed, or with the reason it
    /// could not be.
    pub fn start(shared: Arc<HookShared>, events: Sender<HookEvent>) -> Result<Self, WrenError> {
        let (ready_tx, ready_rx) = mpsc::channel::<Result<u32, String>>();
        let thread = std::thread::Builder::new()
            .name("wren-keyboard-hook".into())
            .spawn(move || run(shared, events, ready_tx))
            .map_err(|e| WrenError::ShortcutUnavailable {
                reason: format!("could not start the hook thread: {e}"),
            })?;
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(reason)) => {
                let _ = thread.join();
                Err(WrenError::ShortcutUnavailable { reason })
            }
            Err(_) => Err(WrenError::ShortcutUnavailable {
                reason: "the hook thread ended during start-up".into(),
            }),
        }
    }

    /// Removes and installs the hook again, as the watchdog does. For tests and diagnostics.
    pub fn reinstall(&self) {
        // SAFETY: posting a message to a thread we own; failure only means it already ended.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_REINSTALL, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for KeyboardHook {
    fn drop(&mut self) {
        // SAFETY: as above. The thread unhooks before it returns.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn install() -> Result<HHOOK, String> {
    // SAFETY: the hook procedure is a plain function that lives for the whole program; the
    // module handle is this executable's.
    unsafe {
        let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(module.into()), 0)
            .map_err(|e| format!("SetWindowsHookEx failed: {e}"))
    }
}

fn run(shared: Arc<HookShared>, events: Sender<HookEvent>, ready: Sender<Result<u32, String>>) {
    // SAFETY: plain Win32 calls on this thread. PeekMessage creates the message queue so that
    // PostThreadMessage (used to stop the thread) works as soon as `start` returns.
    let thread_id = unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        GetCurrentThreadId()
    };
    STATE.with(|state| {
        *state.borrow_mut() = Some(HookState {
            filter: Filter::new(),
            shared,
            events: events.clone(),
            last_key: Instant::now(),
            probe_seen: false,
        });
    });
    let mut hook = match install() {
        Ok(hook) => Some(hook),
        Err(reason) => {
            let _ = ready.send(Err(reason));
            return;
        }
    };
    let _ = ready.send(Ok(thread_id));
    tracing::info!("keyboard hook installed");

    // SAFETY: a thread timer (no window); removed below.
    let timer = unsafe { SetTimer(None, 0, WATCHDOG_TICK.as_millis() as u32, None) };
    let mut watchdog = Watchdog::default();
    let mut msg = MSG::default();
    // SAFETY: standard message loop on the thread that installed the hook.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        let reinstall = match msg.message {
            WM_TIMER => watchdog.tick(hook.is_none()),
            WM_REINSTALL => true,
            _ => false,
        };
        if reinstall {
            if let Some(old) = hook.take() {
                // SAFETY: a hook handle we installed; failure means Windows already removed it.
                let _ = unsafe { UnhookWindowsHookEx(old) };
            }
            match install() {
                Ok(new) => {
                    hook = Some(new);
                    tracing::warn!("keyboard hook was not responding; installed again");
                    let _ = events.send(HookEvent::Reinstalled);
                }
                Err(reason) => {
                    tracing::error!(%reason, "keyboard hook could not be installed again");
                    let _ = events.send(HookEvent::Failed { reason });
                }
            }
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().as_mut() {
                    state.last_key = Instant::now();
                }
            });
        }
    }
    // SAFETY: the timer and hook were created on this thread.
    unsafe {
        let _ = KillTimer(None, timer);
        if let Some(hook) = hook {
            let _ = UnhookWindowsHookEx(hook);
        }
    }
    STATE.with(|state| state.borrow_mut().take());
    tracing::info!("keyboard hook removed");
}

#[derive(Default)]
struct Watchdog {
    probe_sent: Option<Instant>,
    last_probe: Option<Instant>,
}

impl Watchdog {
    /// Returns true when the hook must be installed again.
    fn tick(&mut self, missing: bool) -> bool {
        if missing {
            return true;
        }
        let now = Instant::now();
        let (last_key, seen) = STATE.with(|state| {
            state
                .borrow()
                .as_ref()
                .map_or((now, false), |s| (s.last_key, s.probe_seen))
        });
        if let Some(sent) = self.probe_sent {
            if seen {
                self.probe_sent = None;
                return false;
            }
            if now.duration_since(sent) >= Duration::from_secs(1) {
                self.probe_sent = None;
                return true;
            }
            return false;
        }
        let quiet = now.duration_since(last_key) >= PROBE_AFTER;
        let probed_recently = self
            .last_probe
            .is_some_and(|t| now.duration_since(t) < PROBE_AFTER);
        if quiet && !probed_recently && user_active_recently() {
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().as_mut() {
                    state.probe_seen = false;
                }
            });
            let probe = [keyboard_input(
                Synthetic {
                    vk: VK_UNASSIGNED,
                    scan: 0,
                    extended: false,
                    up: true,
                },
                PROBE_TAG,
            )];
            // SAFETY: a valid INPUT array. Zero means input is blocked (secure desktop, lock
            // screen); try again later rather than conclude anything.
            let sent = unsafe { SendInput(&probe, std::mem::size_of::<INPUT>() as i32) };
            self.last_probe = Some(now);
            if sent == 1 {
                self.probe_sent = Some(now);
            }
        }
        false
    }
}

fn user_active_recently() -> bool {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: valid out-parameter with its size set.
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return false;
    }
    // SAFETY: no arguments.
    let now = unsafe { GetTickCount() };
    u128::from(now.wrapping_sub(info.dwTime)) <= RECENT_INPUT.as_millis()
}

/// A keyboard `INPUT` for `SendInput`, tagged so Wren's hook recognises it.
pub fn keyboard_input(key: Synthetic, tag: usize) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if key.up {
        flags |= KEYEVENTF_KEYUP;
    }
    if key.extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if key.scan != 0 && key.vk == 0 {
        flags |= KEYEVENTF_SCANCODE;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key.vk),
                wScan: (key.scan & 0xFFFF) as u16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: tag,
            },
        },
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_KEYBOARD_LL with code >= 0, lparam points to a KBDLLHOOKSTRUCT that is
        // valid for the duration of this call.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let raw = RawKey {
            vk: (info.vkCode & 0xFFFF) as u16,
            scan: info.scanCode,
            extended: info.flags.contains(LLKHF_EXTENDED),
            up: info.flags.contains(LLKHF_UP),
            tag: info.dwExtraInfo,
            at: Instant::now(),
        };
        let decision = STATE.with(|state| {
            let mut state = state.borrow_mut();
            let state = state.as_mut()?;
            let decision = state.filter.decide(raw, &state.shared);
            if decision.probe {
                state.probe_seen = true;
            } else if raw.tag != WREN_INPUT_TAG {
                state.last_key = raw.at;
            }
            if let Some(event) = decision.event {
                let _ = state.events.send(HookEvent::Key(event));
            }
            Some(decision)
        });
        if let Some(decision) = decision {
            if !decision.inject.is_empty() {
                let inputs: Vec<INPUT> = decision
                    .inject
                    .iter()
                    .map(|k| keyboard_input(*k, WREN_INPUT_TAG))
                    .collect();
                // SAFETY: a valid INPUT array. The injected keys are queued and come back
                // through this hook later, tagged, so they pass.
                unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
            }
            if decision.swallow {
                return LRESULT(1);
            }
        }
    }
    // SAFETY: passes the event to the next hook unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    //! These install a real hook and inject keys, so they need an interactive desktop. They are
    //! ignored by default; run them with `cargo test -p wren-input -- --ignored`.

    use super::*;
    use wren_core::ShortcutKey;

    fn send(keys: &[(u16, bool)], tag: usize) {
        let inputs: Vec<INPUT> = keys
            .iter()
            .map(|&(vk, up)| {
                keyboard_input(
                    Synthetic {
                        vk,
                        scan: 0,
                        extended: false,
                        up,
                    },
                    tag,
                )
            })
            .collect();
        // SAFETY: valid INPUT array.
        let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
        assert_eq!(sent as usize, inputs.len(), "SendInput was blocked");
    }

    #[test]
    #[ignore = "needs an interactive desktop"]
    fn the_hook_reports_the_dictation_key_and_survives_reinstall() {
        let shared = Arc::new(HookShared::new(ShortcutKey::F24));
        let (tx, rx) = mpsc::channel();
        let hook = KeyboardHook::start(Arc::clone(&shared), tx).expect("install");
        let wait = |rx: &mpsc::Receiver<HookEvent>| rx.recv_timeout(Duration::from_secs(2));

        // Injected by another tool (tag 0): counts, like a remapped key.
        send(&[(0x87, false), (0x87, true)], 0);
        assert_eq!(wait(&rx), Ok(HookEvent::Key(KeyEvent::TriggerDown)));
        assert_eq!(wait(&rx), Ok(HookEvent::Key(KeyEvent::TriggerUp)));

        // Wren's own keystrokes are ignored.
        send(&[(0x87, false), (0x87, true)], WREN_INPUT_TAG);
        assert!(wait(&rx).is_err());

        hook.reinstall();
        assert_eq!(wait(&rx), Ok(HookEvent::Reinstalled));
        send(&[(0x87, false), (0x87, true)], 0);
        assert_eq!(wait(&rx), Ok(HookEvent::Key(KeyEvent::TriggerDown)));
        assert_eq!(wait(&rx), Ok(HookEvent::Key(KeyEvent::TriggerUp)));

        // Paused: nothing.
        shared.set_paused(true);
        send(&[(0x87, false), (0x87, true)], 0);
        assert!(wait(&rx).is_err());
        drop(hook);
    }
}
