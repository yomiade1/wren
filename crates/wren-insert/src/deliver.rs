//! The insertion procedure, platform-neutral so every outcome is tested. The Windows code
//! supplies the primitives through [`Backend`].
//!
//! Order:
//!
//! 1. Copy-only: put the text on the clipboard and stop.
//! 2. Refuse at once (text onto the clipboard instead) when there is no window, the field is a
//!    password field, or the app runs as administrator.
//! 3. Wait for the person to let go of Shift, Ctrl, Alt and Windows, releasing them
//!    synthetically after [`MODIFIER_WAIT`], so the paste is Ctrl+V and not Ctrl+Alt+V
//!    (finding R6).
//! 4. Check the same window and field still have focus, retrying for [`VERIFY_WAIT`] so a
//!    window that is just getting focus back has time to (R16). Refuse if not.
//! 5. Put the text on the clipboard (keeping what was there), wait [`CLIPBOARD_SETTLE`], and
//!    press Ctrl+V (Ctrl+Shift+V in terminals). The previous clipboard is put back later,
//!    and only if nothing else changed it.
//! 6. If the clipboard is locked by another app, type the text instead (finding R5, gap 7),
//!    stopping if another window comes to the front while it types.
//!
//! Every refusal and failure leaves the text on the clipboard when the clipboard can be used,
//! and says so in [`NotInserted::on_clipboard`].

use std::time::Duration;

use wren_core::WrenError;

use crate::target::{pastes_with_shift, precheck, verify, Target};

/// Longest wait for held modifier keys before releasing them synthetically.
pub const MODIFIER_WAIT: Duration = Duration::from_millis(1_500);
/// How long focus may take to settle back on the target before giving up.
pub const VERIFY_WAIT: Duration = Duration::from_millis(400);
const VERIFY_STEP: Duration = Duration::from_millis(50);
/// Pause between putting the text on the clipboard and pressing Ctrl+V. Right after the
/// clipboard changes, other programs look at it (clipboard history, sync, managers), and an
/// app that is asked to paste at that moment can find it locked and paste nothing. Measured
/// in M8 against Windows 11's Notepad: no pause lost 7 pastes of 24, 5 to 20 ms lost 2 of 24
/// each, 40 ms and 80 ms lost 0 of 72.
pub const CLIPBOARD_SETTLE: Duration = Duration::from_millis(80);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InsertOptions {
    /// Put the text on the clipboard only (the person pastes).
    pub copy_only: bool,
    /// Put the previous clipboard back after pasting.
    pub restore_clipboard: bool,
}

/// How the text arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Pasted at the cursor.
    Pasted,
    /// Typed key by key because the clipboard was locked by another app.
    Typed,
    /// Put on the clipboard only (copy-only mode or the person's choice).
    Copied,
}

/// The text was not inserted.
#[derive(Debug)]
pub struct NotInserted {
    pub error: WrenError,
    /// The text was left on the clipboard so the person can paste it.
    pub on_clipboard: bool,
}

/// What the Windows code (or a test fake) provides.
pub trait Backend {
    /// The foreground window and focused field now, without reading any text.
    fn current(&mut self) -> Target;
    /// Waits up to `limit` for modifier keys to be released, then releases any still held.
    fn release_modifiers(&mut self, limit: Duration);
    fn sleep(&mut self, duration: Duration);
    /// Puts `text` on the clipboard, excluded from clipboard history and cloud sync. With
    /// `keep_previous`, first saves what is there for [`Backend::restore_clipboard_later`].
    /// `Err(WrenError::ClipboardBusy)` when another app holds the clipboard.
    fn set_clipboard(&mut self, text: &str, keep_previous: bool) -> Result<(), WrenError>;
    /// Presses Ctrl+V, or Ctrl+Shift+V with `shift`.
    fn paste(&mut self, shift: bool) -> Result<(), WrenError>;
    /// Types `text` as keystrokes.
    fn type_text(&mut self, text: &str) -> Result<(), WrenError>;
    /// Puts the saved clipboard back once the paste has had time to happen, unless something
    /// else has changed the clipboard by then.
    fn restore_clipboard_later(&mut self);
}

/// Inserts `text` into `target`.
pub fn deliver(
    backend: &mut dyn Backend,
    target: &Target,
    text: &str,
    options: InsertOptions,
) -> Result<Delivery, NotInserted> {
    if options.copy_only {
        return match backend.set_clipboard(text, false) {
            Ok(()) => Ok(Delivery::Copied),
            Err(error) => Err(NotInserted {
                error,
                on_clipboard: false,
            }),
        };
    }
    if let Err(error) = precheck(target) {
        return Err(keep(backend, text, error));
    }

    backend.release_modifiers(MODIFIER_WAIT);

    let mut waited = Duration::ZERO;
    loop {
        match verify(target, &backend.current()) {
            Ok(()) => break,
            Err(error) if waited >= VERIFY_WAIT => return Err(keep(backend, text, error)),
            Err(_) => {
                backend.sleep(VERIFY_STEP);
                waited += VERIFY_STEP;
            }
        }
    }

    match backend.set_clipboard(text, options.restore_clipboard) {
        Ok(()) => {
            backend.sleep(CLIPBOARD_SETTLE);
            match backend.paste(pastes_with_shift(&target.process)) {
                Ok(()) => {
                    if options.restore_clipboard {
                        backend.restore_clipboard_later();
                    }
                    Ok(Delivery::Pasted)
                }
                Err(error) => Err(NotInserted {
                    error,
                    on_clipboard: true,
                }),
            }
        }
        Err(_busy) => match backend.type_text(text) {
            Ok(()) => Ok(Delivery::Typed),
            Err(error) => {
                tracing::warn!(code = error.code(), "typing the text failed");
                Err(NotInserted {
                    // Stopped part-way because the person moved on: say that, not "busy".
                    error: match error {
                        WrenError::TargetChanged => error,
                        _ => WrenError::ClipboardBusy,
                    },
                    on_clipboard: false,
                })
            }
        },
    }
}

/// Refuses, leaving the text on the clipboard if possible.
fn keep(backend: &mut dyn Backend, text: &str, error: WrenError) -> NotInserted {
    let on_clipboard = backend.set_clipboard(text, false).is_ok();
    NotInserted {
        error,
        on_clipboard,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;
    use crate::target::{Access, Focus};

    fn target() -> Target {
        Target {
            window: 10,
            process_id: 1,
            process: "notepad.exe".into(),
            app_name: "Notepad".into(),
            focus: Some(Focus {
                window: 11,
                element: vec![5],
                ..Focus::default()
            }),
            ..Target::default()
        }
    }

    const PASTE: InsertOptions = InsertOptions {
        copy_only: false,
        restore_clipboard: true,
    };

    #[test]
    fn pastes_after_modifiers_are_up_and_restores_the_clipboard() {
        let mut b = FakeBackend::at(target());
        assert_eq!(
            deliver(&mut b, &target(), "Hello.", PASTE).ok(),
            Some(Delivery::Pasted)
        );
        assert_eq!(
            b.log,
            vec![
                "release_modifiers",
                "set_clipboard Hello. keep",
                "paste ctrl+v",
                "restore_later"
            ]
        );
    }

    #[test]
    fn no_restore_when_turned_off() {
        let mut b = FakeBackend::at(target());
        let options = InsertOptions {
            restore_clipboard: false,
            ..PASTE
        };
        deliver(&mut b, &target(), "Hi", options).expect("pasted");
        assert!(!b.log.iter().any(|l| l == "restore_later"));
        assert!(b.log.iter().any(|l| l == "set_clipboard Hi"));
    }

    #[test]
    fn terminals_get_ctrl_shift_v() {
        let mut t = target();
        t.process = "WindowsTerminal.exe".into();
        let mut b = FakeBackend::at(t.clone());
        deliver(&mut b, &t, "ls", PASTE).expect("pasted");
        assert!(b.log.iter().any(|l| l == "paste ctrl+shift+v"));
    }

    #[test]
    fn copy_only_never_touches_the_target() {
        let mut b = FakeBackend::at(Target::default());
        let options = InsertOptions {
            copy_only: true,
            ..PASTE
        };
        assert_eq!(
            deliver(&mut b, &target(), "x", options).ok(),
            Some(Delivery::Copied)
        );
        assert_eq!(b.log, vec!["set_clipboard x"]);
    }

    #[test]
    fn a_changed_field_is_refused_and_the_text_stays_on_the_clipboard() {
        let mut moved = target();
        moved.focus.as_mut().expect("focus").element = vec![6];
        let mut b = FakeBackend::at(moved);
        let refused = deliver(&mut b, &target(), "Hi", PASTE).expect_err("refused");
        assert_eq!(refused.error.code(), "target_changed");
        assert!(refused.on_clipboard);
        assert!(!b.log.iter().any(|l| l.starts_with("paste")));
        assert_eq!(b.log.last().map(String::as_str), Some("set_clipboard Hi"));
        // It retried for the verify window before giving up.
        assert!(b.slept >= VERIFY_WAIT);
    }

    #[test]
    fn focus_coming_back_in_time_is_accepted() {
        // R16: after review, focus returns to the field a moment later.
        let mut b = FakeBackend::at(Target::default());
        b.settle_after = Some((3, target()));
        assert_eq!(
            deliver(&mut b, &target(), "Hi", PASTE).ok(),
            Some(Delivery::Pasted)
        );
    }

    #[test]
    fn password_and_elevated_targets_are_refused_before_anything_is_pressed() {
        let mut password = target();
        password.focus.as_mut().expect("focus").is_password = true;
        let mut b = FakeBackend::at(password.clone());
        let refused = deliver(&mut b, &password, "secret", PASTE).expect_err("refused");
        assert_eq!(refused.error.code(), "password_field");
        assert_eq!(b.log, vec!["set_clipboard secret"]);

        let mut elevated = target();
        elevated.access = Access::Elevated;
        let mut b = FakeBackend::at(elevated.clone());
        let refused = deliver(&mut b, &elevated, "x", PASTE).expect_err("refused");
        assert_eq!(refused.error.code(), "target_elevated");
        assert!(refused.on_clipboard);
    }

    #[test]
    fn a_locked_clipboard_falls_back_to_typing() {
        let mut b = FakeBackend::at(target());
        b.clipboard_busy = true;
        assert_eq!(
            deliver(&mut b, &target(), "Hi", PASTE).ok(),
            Some(Delivery::Typed)
        );
        assert!(b.log.iter().any(|l| l == "type Hi"));
    }

    #[test]
    fn when_neither_works_the_text_is_reported_as_not_on_the_clipboard() {
        let mut b = FakeBackend::at(target());
        b.clipboard_busy = true;
        b.typing_fails = true;
        let refused = deliver(&mut b, &target(), "Hi", PASTE).expect_err("refused");
        assert_eq!(refused.error.code(), "clipboard_busy");
        assert!(!refused.on_clipboard);
    }

    #[test]
    fn typing_cut_short_by_another_window_says_the_target_changed() {
        let mut b = FakeBackend::at(target());
        b.clipboard_busy = true;
        b.typing_interrupted = true;
        let refused = deliver(&mut b, &target(), "Hi", PASTE).expect_err("refused");
        assert_eq!(refused.error.code(), "target_changed");
        assert!(!refused.on_clipboard);
    }

    #[test]
    fn the_paste_waits_for_the_clipboard_to_settle() {
        // Ctrl+V sent the instant the clipboard changes is sometimes lost (see
        // CLIPBOARD_SETTLE): the wait comes after the clipboard is set, before the keys.
        let mut b = FakeBackend::at(target());
        assert_eq!(
            deliver(&mut b, &target(), "Hi", PASTE).ok(),
            Some(Delivery::Pasted)
        );
        assert_eq!(b.slept_at_paste, Some(CLIPBOARD_SETTLE));
        let set = b.log.iter().position(|l| l.starts_with("set_clipboard"));
        let paste = b.log.iter().position(|l| l.starts_with("paste"));
        assert!(set < paste);
    }

    #[test]
    fn a_rejected_paste_keystroke_leaves_the_text_on_the_clipboard() {
        let mut b = FakeBackend::at(target());
        b.paste_fails = true;
        let refused = deliver(&mut b, &target(), "Hi", PASTE).expect_err("refused");
        assert_eq!(refused.error.code(), "input_rejected");
        assert!(refused.on_clipboard);
        assert!(!b.log.iter().any(|l| l == "restore_later"));
    }
}
