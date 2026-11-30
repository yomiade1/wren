//! What the keyboard hook does with each key: pass it on, swallow it, or replace it. Pure logic,
//! tested on any platform; `crate::windows` feeds it real key events.
//!
//! Rules:
//!
//! - The dictation key is swallowed, down and up, so no app sees it (finding R2): Right Alt
//!   cannot open a menu or act as AltGr, the Windows key cannot open Start, Caps Lock does not
//!   toggle. On layouts with AltGr, Windows sends a fake Left Ctrl with Right Alt; that is
//!   swallowed too.
//! - **Chords.** If another key goes down within [`CHORD_WINDOW`] of the dictation key, the
//!   person meant a shortcut (Right Ctrl+C). Dictation is cancelled ([`KeyEvent::Chord`]) and
//!   the dictation key is replayed, followed by the other key, so the shortcut still works.
//!   Later keys pass through untouched and dictation goes on.
//! - Esc is swallowed only while a dictation is running, and cancels it.
//! - The Copilot key sends Win+Shift+F23. With F23 as the dictation key a harmless key is
//!   injected while Win is held, so letting go of Win does not open Start.
//! - While paused, everything passes through.
//! - Wren's own synthetic keystrokes (tagged with [`WREN_INPUT_TAG`]) pass through untouched;
//!   the watchdog's probe ([`PROBE_TAG`]) is swallowed.

use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::time::{Duration, Instant};

use wren_core::ShortcutKey;

/// `dwExtraInfo` on every keystroke Wren injects (paste, typing, replays). The hook lets these
/// through without interpreting them. ASCII "WREN".
pub const WREN_INPUT_TAG: usize = 0x5752_454E;

/// `dwExtraInfo` on the watchdog's probe keystroke. ASCII "WRPB".
pub const PROBE_TAG: usize = 0x5752_5042;

/// An unassigned virtual-key code, used for the probe and to mask the Windows key.
pub const VK_UNASSIGNED: u16 = 0xE8;

/// Another key this soon after the dictation key makes a chord.
pub const CHORD_WINDOW: Duration = Duration::from_millis(500);

const VK_ESCAPE: u16 = 0x1B;
const VK_LCONTROL: u16 = 0xA2;
const VK_LWIN: u16 = 0x5B;
/// Scan code of the Left Ctrl that Windows fakes when AltGr is pressed.
const ALTGR_FAKE_CTRL_SCAN: u32 = 0x21D;

/// What the hook reports to the dictation session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    /// The dictation key went down (not repeated while held).
    TriggerDown,
    TriggerUp,
    /// Esc while a dictation was running.
    Escape,
    /// The dictation key was used as a modifier; the dictation it started should be dropped.
    Chord,
}

/// One key event as the low-level hook sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKey {
    pub vk: u16,
    pub scan: u32,
    pub extended: bool,
    pub up: bool,
    /// `dwExtraInfo`.
    pub tag: usize,
    pub at: Instant,
}

/// A keystroke for the hook to inject, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Synthetic {
    pub vk: u16,
    pub scan: u32,
    pub extended: bool,
    pub up: bool,
}

/// What to do with a [`RawKey`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Decision {
    /// Stop the key here: no app sees it.
    pub swallow: bool,
    pub event: Option<KeyEvent>,
    /// Keystrokes to inject (tagged with [`WREN_INPUT_TAG`]).
    pub inject: Vec<Synthetic>,
    /// The watchdog's probe arrived, so the hook is alive.
    pub probe: bool,
}

impl Decision {
    fn pass() -> Self {
        Self::default()
    }

    fn swallow(event: Option<KeyEvent>) -> Self {
        Self {
            swallow: true,
            event,
            ..Self::default()
        }
    }
}

/// Settings the hook reads on every key, changed from other threads.
#[derive(Debug)]
pub struct HookShared {
    key: AtomicU16,
    paused: AtomicBool,
    escape_active: AtomicBool,
}

impl HookShared {
    pub fn new(key: ShortcutKey) -> Self {
        Self {
            key: AtomicU16::new(key.virtual_key()),
            paused: AtomicBool::new(false),
            escape_active: AtomicBool::new(false),
        }
    }

    pub fn set_key(&self, key: ShortcutKey) {
        self.key.store(key.virtual_key(), Ordering::SeqCst);
    }

    pub fn key(&self) -> ShortcutKey {
        let vk = self.key.load(Ordering::SeqCst);
        ShortcutKey::ALL
            .into_iter()
            .find(|k| k.virtual_key() == vk)
            .unwrap_or_default()
    }

    /// While paused every key passes through, including the dictation key.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    /// Whether Esc belongs to Wren (a dictation is running) or to the app.
    pub fn set_escape_active(&self, active: bool) {
        self.escape_active.store(active, Ordering::SeqCst);
    }

    pub fn escape_active(&self) -> bool {
        self.escape_active.load(Ordering::SeqCst)
    }
}

/// The hook's memory between key events.
#[derive(Debug, Default)]
pub struct Filter {
    /// When the dictation key went down, while it is held and swallowed.
    held: Option<(u16, Instant)>,
    /// The dictation key was replayed as a real key; its repeats and release pass through.
    chorded: bool,
    /// AltGr's fake Left Ctrl went down (swallowed) with the dictation key.
    altgr_seen: bool,
    /// A fake Left Ctrl was replayed and its release must pass through.
    altgr_replayed: bool,
    escape_swallowed: bool,
    lwin_down: bool,
}

fn is_extended(key: ShortcutKey) -> bool {
    matches!(
        key,
        ShortcutKey::RightCtrl | ShortcutKey::RightAlt | ShortcutKey::RightWin | ShortcutKey::Menu
    )
}

impl Filter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn decide(&mut self, raw: RawKey, shared: &HookShared) -> Decision {
        if raw.tag == PROBE_TAG {
            return Decision {
                swallow: true,
                probe: true,
                ..Decision::default()
            };
        }
        if raw.tag == WREN_INPUT_TAG {
            return Decision::pass();
        }
        if raw.vk == VK_LWIN {
            self.lwin_down = !raw.up;
        }

        let key = shared.key();
        let trigger = key.virtual_key();
        if self.held.is_some_and(|(vk, _)| vk != trigger) {
            // The key was changed in Settings while held.
            self.held = None;
        }

        if shared.is_paused() {
            // Swallow only the release of a press that was swallowed before pausing.
            if raw.vk == trigger && raw.up && self.held.take().is_some() {
                return Decision::swallow(None);
            }
            return Decision::pass();
        }

        if raw.vk == trigger {
            return self.trigger(raw, key);
        }

        if key == ShortcutKey::RightAlt && raw.vk == VK_LCONTROL && raw.scan == ALTGR_FAKE_CTRL_SCAN
        {
            return self.altgr_fake_ctrl(raw);
        }

        if raw.vk == VK_ESCAPE {
            if !raw.up && (shared.escape_active() || self.held.is_some()) {
                self.escape_swallowed = true;
                return Decision::swallow(Some(KeyEvent::Escape));
            }
            if raw.up && self.escape_swallowed {
                self.escape_swallowed = false;
                return Decision::swallow(None);
            }
            return Decision::pass();
        }

        match self.held {
            Some((_, since))
                if !raw.up
                    && !self.chorded
                    && raw.at.saturating_duration_since(since) <= CHORD_WINDOW =>
            {
                self.chord(raw, key)
            }
            _ => Decision::pass(),
        }
    }

    fn trigger(&mut self, raw: RawKey, key: ShortcutKey) -> Decision {
        if !raw.up {
            if self.chorded || self.held.is_some() {
                // Auto-repeat: pass while replayed, otherwise keep swallowing.
                return if self.chorded {
                    Decision::pass()
                } else {
                    Decision::swallow(None)
                };
            }
            self.held = Some((raw.vk, raw.at));
            let mut decision = Decision::swallow(Some(KeyEvent::TriggerDown));
            if key == ShortcutKey::F23 && self.lwin_down {
                // Copilot key: without another key in between, releasing Win opens Start.
                decision.inject = vec![
                    synthetic(VK_UNASSIGNED, false),
                    synthetic(VK_UNASSIGNED, true),
                ];
            }
            return decision;
        }
        if self.chorded {
            self.chorded = false;
            self.held = None;
            return Decision::pass();
        }
        self.altgr_seen = false;
        if self.held.take().is_some() {
            Decision::swallow(Some(KeyEvent::TriggerUp))
        } else {
            // A release whose press Wren never saw (pressed before Wren started or resumed).
            Decision::pass()
        }
    }

    fn altgr_fake_ctrl(&mut self, raw: RawKey) -> Decision {
        if raw.up {
            if self.altgr_replayed {
                self.altgr_replayed = false;
                return Decision::pass();
            }
            return Decision::swallow(None);
        }
        if self.chorded {
            return Decision::pass();
        }
        self.altgr_seen = true;
        Decision::swallow(None)
    }

    fn chord(&mut self, raw: RawKey, key: ShortcutKey) -> Decision {
        self.chorded = true;
        let mut inject = Vec::with_capacity(3);
        if key == ShortcutKey::RightAlt && self.altgr_seen {
            self.altgr_replayed = true;
            inject.push(Synthetic {
                vk: VK_LCONTROL,
                scan: ALTGR_FAKE_CTRL_SCAN,
                extended: false,
                up: false,
            });
        }
        inject.push(Synthetic {
            vk: key.virtual_key(),
            scan: 0,
            extended: is_extended(key),
            up: false,
        });
        inject.push(Synthetic {
            vk: raw.vk,
            scan: raw.scan,
            extended: raw.extended,
            up: false,
        });
        Decision {
            swallow: true,
            event: Some(KeyEvent::Chord),
            inject,
            probe: false,
        }
    }
}

fn synthetic(vk: u16, up: bool) -> Synthetic {
    Synthetic {
        vk,
        scan: 0,
        extended: false,
        up,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VK_RCONTROL: u16 = 0xA3;
    const VK_RMENU: u16 = 0xA5;
    const VK_C: u16 = 0x43;
    const VK_Q: u16 = 0x51;

    struct Bench {
        filter: Filter,
        shared: HookShared,
        t0: Instant,
    }

    impl Bench {
        fn new(key: ShortcutKey) -> Self {
            Self {
                filter: Filter::new(),
                shared: HookShared::new(key),
                t0: Instant::now(),
            }
        }

        fn key(&mut self, vk: u16, up: bool, ms: u64) -> Decision {
            self.raw(vk, 0, up, 0, ms)
        }

        fn raw(&mut self, vk: u16, scan: u32, up: bool, tag: usize, ms: u64) -> Decision {
            let raw = RawKey {
                vk,
                scan,
                extended: false,
                up,
                tag,
                at: self.t0 + Duration::from_millis(ms),
            };
            self.filter.decide(raw, &self.shared)
        }
    }

    #[test]
    fn the_dictation_key_is_swallowed_down_and_up() {
        // Finding R2.
        let mut b = Bench::new(ShortcutKey::RightCtrl);
        let down = b.key(VK_RCONTROL, false, 0);
        assert!(down.swallow);
        assert_eq!(down.event, Some(KeyEvent::TriggerDown));
        let repeat = b.key(VK_RCONTROL, false, 30);
        assert!(repeat.swallow);
        assert_eq!(repeat.event, None, "auto-repeat is not a new press");
        let up = b.key(VK_RCONTROL, true, 900);
        assert!(up.swallow);
        assert_eq!(up.event, Some(KeyEvent::TriggerUp));
    }

    #[test]
    fn other_keys_pass_when_nothing_is_held() {
        let mut b = Bench::new(ShortcutKey::RightCtrl);
        assert_eq!(b.key(VK_C, false, 0), Decision::pass());
        assert_eq!(
            b.key(0xA2, false, 0),
            Decision::pass(),
            "left ctrl is not the key"
        );
    }

    #[test]
    fn a_quick_second_key_replays_the_shortcut() {
        let mut b = Bench::new(ShortcutKey::RightCtrl);
        b.key(VK_RCONTROL, false, 0);
        let c = b.raw(VK_C, 0x2E, false, 0, 120);
        assert!(c.swallow);
        assert_eq!(c.event, Some(KeyEvent::Chord));
        assert_eq!(
            c.inject,
            vec![
                Synthetic {
                    vk: VK_RCONTROL,
                    scan: 0,
                    extended: true,
                    up: false
                },
                Synthetic {
                    vk: VK_C,
                    scan: 0x2E,
                    extended: false,
                    up: false
                },
            ]
        );
        // From here the real keys pass, including the dictation key's repeat and release.
        assert_eq!(b.key(VK_C, true, 150), Decision::pass());
        assert_eq!(b.key(VK_RCONTROL, false, 160), Decision::pass());
        assert_eq!(b.key(VK_RCONTROL, true, 200), Decision::pass());
        // And the next press is a dictation again.
        assert_eq!(
            b.key(VK_RCONTROL, false, 1_000).event,
            Some(KeyEvent::TriggerDown)
        );
    }

    #[test]
    fn keys_typed_long_after_the_press_do_not_cancel_dictation() {
        let mut b = Bench::new(ShortcutKey::RightCtrl);
        b.key(VK_RCONTROL, false, 0);
        assert_eq!(b.key(VK_C, false, 2_000), Decision::pass());
        assert_eq!(
            b.key(VK_RCONTROL, true, 2_500).event,
            Some(KeyEvent::TriggerUp)
        );
    }

    #[test]
    fn altgr_fake_ctrl_is_swallowed_and_replayed_in_a_chord() {
        let mut b = Bench::new(ShortcutKey::RightAlt);
        // AltGr+Q (@ on a German layout): fake LCtrl, RAlt, Q.
        assert!(
            b.raw(VK_LCONTROL, ALTGR_FAKE_CTRL_SCAN, false, 0, 0)
                .swallow
        );
        assert_eq!(b.key(VK_RMENU, false, 1).event, Some(KeyEvent::TriggerDown));
        let q = b.key(VK_Q, false, 80);
        assert_eq!(q.event, Some(KeyEvent::Chord));
        assert_eq!(q.inject.len(), 3);
        assert_eq!(q.inject[0].vk, VK_LCONTROL);
        assert_eq!(q.inject[1].vk, VK_RMENU);
        // The fake Ctrl's release must reach the app, or Ctrl would stay down.
        assert!(
            !b.raw(VK_LCONTROL, ALTGR_FAKE_CTRL_SCAN, true, 0, 120)
                .swallow
        );
        assert!(!b.key(VK_RMENU, true, 121).swallow);
    }

    #[test]
    fn altgr_fake_ctrl_is_swallowed_in_a_plain_dictation() {
        let mut b = Bench::new(ShortcutKey::RightAlt);
        assert!(
            b.raw(VK_LCONTROL, ALTGR_FAKE_CTRL_SCAN, false, 0, 0)
                .swallow
        );
        b.key(VK_RMENU, false, 1);
        assert!(
            b.raw(VK_LCONTROL, ALTGR_FAKE_CTRL_SCAN, true, 0, 900)
                .swallow
        );
        assert_eq!(b.key(VK_RMENU, true, 901).event, Some(KeyEvent::TriggerUp));
        // A real Left Ctrl is never touched.
        assert!(!b.raw(VK_LCONTROL, 0x1D, false, 0, 1_000).swallow);
    }

    #[test]
    fn escape_belongs_to_wren_only_during_a_dictation() {
        let mut b = Bench::new(ShortcutKey::RightCtrl);
        assert_eq!(b.key(VK_ESCAPE, false, 0), Decision::pass());
        assert_eq!(b.key(VK_ESCAPE, true, 10), Decision::pass());
        b.shared.set_escape_active(true);
        let esc = b.key(VK_ESCAPE, false, 20);
        assert!(esc.swallow);
        assert_eq!(esc.event, Some(KeyEvent::Escape));
        b.shared.set_escape_active(false);
        assert!(b.key(VK_ESCAPE, true, 30).swallow, "its release goes too");
    }

    #[test]
    fn escape_while_holding_the_key_cancels_without_a_chord() {
        let mut b = Bench::new(ShortcutKey::RightCtrl);
        b.key(VK_RCONTROL, false, 0);
        let esc = b.key(VK_ESCAPE, false, 100);
        assert_eq!(esc.event, Some(KeyEvent::Escape));
        assert!(esc.inject.is_empty());
    }

    #[test]
    fn paused_passes_everything() {
        let mut b = Bench::new(ShortcutKey::CapsLock);
        b.shared.set_paused(true);
        assert_eq!(b.key(0x14, false, 0), Decision::pass());
        assert_eq!(b.key(0x14, true, 100), Decision::pass());
        b.shared.set_escape_active(true);
        assert_eq!(b.key(VK_ESCAPE, false, 200), Decision::pass());
    }

    #[test]
    fn pausing_while_held_still_swallows_the_release() {
        let mut b = Bench::new(ShortcutKey::RightCtrl);
        b.key(VK_RCONTROL, false, 0);
        b.shared.set_paused(true);
        let up = b.key(VK_RCONTROL, true, 500);
        assert!(up.swallow);
        assert_eq!(up.event, None);
    }

    #[test]
    fn wren_keystrokes_pass_and_the_probe_is_swallowed() {
        let mut b = Bench::new(ShortcutKey::RightCtrl);
        assert_eq!(
            b.raw(VK_RCONTROL, 0, false, WREN_INPUT_TAG, 0),
            Decision::pass(),
            "Wren's own Ctrl (paste) is not the dictation key"
        );
        let probe = b.raw(VK_UNASSIGNED, 0, true, PROBE_TAG, 0);
        assert!(probe.swallow && probe.probe);
    }

    #[test]
    fn other_apps_injected_keys_still_count() {
        // Remapping tools (PowerToys, AutoHotkey) inject the dictation key.
        let mut b = Bench::new(ShortcutKey::F23);
        assert_eq!(
            b.raw(0x86, 0, false, 0x1234, 0).event,
            Some(KeyEvent::TriggerDown)
        );
    }

    #[test]
    fn copilot_key_masks_the_windows_key() {
        let mut b = Bench::new(ShortcutKey::F23);
        b.key(VK_LWIN, false, 0);
        b.key(0xA0, false, 1); // left shift
        let f23 = b.key(0x86, false, 2);
        assert_eq!(f23.event, Some(KeyEvent::TriggerDown));
        assert_eq!(f23.inject.len(), 2);
        assert!(f23.inject.iter().all(|s| s.vk == VK_UNASSIGNED));
        // Plain F23 (no Win held) injects nothing.
        let mut plain = Bench::new(ShortcutKey::F23);
        assert!(plain.key(0x86, false, 0).inject.is_empty());
    }

    #[test]
    fn changing_the_key_while_held_resets() {
        let mut b = Bench::new(ShortcutKey::RightCtrl);
        b.key(VK_RCONTROL, false, 0);
        b.shared.set_key(ShortcutKey::CapsLock);
        assert_eq!(b.key(VK_RCONTROL, true, 100), Decision::pass());
        assert_eq!(b.shared.key(), ShortcutKey::CapsLock);
        assert_eq!(b.key(0x14, false, 200).event, Some(KeyEvent::TriggerDown));
    }

    #[test]
    fn a_release_without_a_seen_press_passes() {
        let mut b = Bench::new(ShortcutKey::RightCtrl);
        assert_eq!(b.key(VK_RCONTROL, true, 0), Decision::pass());
    }
}
