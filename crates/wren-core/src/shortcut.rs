//! The dictation key. One enum, used by settings, the keyboard hook and the UI, so a key
//! offered in Settings is always a key the hook recognises (finding R3).

use serde::{Deserialize, Serialize};

/// A key that can start dictation. Stored in settings by [`ShortcutKey::id`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutKey {
    #[default]
    RightCtrl,
    /// AltGr on many keyboard layouts; see [`ShortcutKey::warning`].
    RightAlt,
    RightShift,
    RightWin,
    /// The context-menu key.
    Menu,
    CapsLock,
    ScrollLock,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    /// Also what the Copilot key sends on new keyboards (with Win and Shift held).
    F23,
    F24,
}

impl ShortcutKey {
    pub const ALL: [ShortcutKey; 19] = [
        Self::RightCtrl,
        Self::RightAlt,
        Self::RightShift,
        Self::RightWin,
        Self::Menu,
        Self::CapsLock,
        Self::ScrollLock,
        Self::F13,
        Self::F14,
        Self::F15,
        Self::F16,
        Self::F17,
        Self::F18,
        Self::F19,
        Self::F20,
        Self::F21,
        Self::F22,
        Self::F23,
        Self::F24,
    ];

    /// Stable identifier: the value stored in settings and used by the UI.
    pub fn id(self) -> &'static str {
        match self {
            Self::RightCtrl => "right_ctrl",
            Self::RightAlt => "right_alt",
            Self::RightShift => "right_shift",
            Self::RightWin => "right_win",
            Self::Menu => "menu",
            Self::CapsLock => "caps_lock",
            Self::ScrollLock => "scroll_lock",
            Self::F13 => "f13",
            Self::F14 => "f14",
            Self::F15 => "f15",
            Self::F16 => "f16",
            Self::F17 => "f17",
            Self::F18 => "f18",
            Self::F19 => "f19",
            Self::F20 => "f20",
            Self::F21 => "f21",
            Self::F22 => "f22",
            Self::F23 => "f23",
            Self::F24 => "f24",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.id() == id)
    }

    /// Name shown to people.
    pub fn label(self) -> &'static str {
        match self {
            Self::RightCtrl => "Right Ctrl",
            Self::RightAlt => "Right Alt",
            Self::RightShift => "Right Shift",
            Self::RightWin => "Right Windows key",
            Self::Menu => "Menu key",
            Self::CapsLock => "Caps Lock",
            Self::ScrollLock => "Scroll Lock",
            Self::F13 => "F13",
            Self::F14 => "F14",
            Self::F15 => "F15",
            Self::F16 => "F16",
            Self::F17 => "F17",
            Self::F18 => "F18",
            Self::F19 => "F19",
            Self::F20 => "F20",
            Self::F21 => "F21",
            Self::F22 => "F22",
            Self::F23 => "F23 (Copilot key)",
            Self::F24 => "F24",
        }
    }

    /// The Windows virtual-key code the low-level keyboard hook reports for this key. Left and
    /// right modifiers have their own codes there.
    pub fn virtual_key(self) -> u16 {
        match self {
            Self::RightCtrl => 0xA3,  // VK_RCONTROL
            Self::RightAlt => 0xA5,   // VK_RMENU
            Self::RightShift => 0xA1, // VK_RSHIFT
            Self::RightWin => 0x5C,   // VK_RWIN
            Self::Menu => 0x5D,       // VK_APPS
            Self::CapsLock => 0x14,   // VK_CAPITAL
            Self::ScrollLock => 0x91, // VK_SCROLL
            Self::F13 => 0x7C,
            Self::F14 => 0x7D,
            Self::F15 => 0x7E,
            Self::F16 => 0x7F,
            Self::F17 => 0x80,
            Self::F18 => 0x81,
            Self::F19 => 0x82,
            Self::F20 => 0x83,
            Self::F21 => 0x84,
            Self::F22 => 0x85,
            Self::F23 => 0x86,
            Self::F24 => 0x87,
        }
    }

    /// Something people should know before choosing this key, shown next to the choice.
    pub fn warning(self) -> Option<&'static str> {
        match self {
            Self::RightAlt => Some(
                "On many keyboard layouts Right Alt is AltGr, which types characters such as @, \u{20ac} and {. While it is Wren's key, hold Right Alt and press the other key within half a second to type them.",
            ),
            Self::RightShift => Some(
                "While it is Wren's key, Right Shift only works as Shift when you press the other key within half a second.",
            ),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_match_serde() {
        for key in ShortcutKey::ALL {
            assert_eq!(ShortcutKey::from_id(key.id()), Some(key));
            let json = serde_json::to_string(&key).expect("serialise");
            assert_eq!(json, format!("\"{}\"", key.id()));
            assert!(!key.label().is_empty());
        }
        assert_eq!(ShortcutKey::from_id("F23 (Copilot)"), None);
    }

    #[test]
    fn every_key_is_listed_once_with_its_own_code() {
        let mut codes: Vec<u16> = ShortcutKey::ALL.iter().map(|k| k.virtual_key()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), ShortcutKey::ALL.len());
    }

    #[test]
    fn f23_is_the_copilot_key_and_matches_its_code() {
        // Finding R3: the legacy settings offered "F23" but the hook compared another string.
        let key: ShortcutKey = serde_json::from_str("\"f23\"").expect("parse");
        assert_eq!(key, ShortcutKey::F23);
        assert_eq!(key.virtual_key(), 0x86);
    }

    #[test]
    fn default_is_right_ctrl_and_right_alt_carries_a_warning() {
        assert_eq!(ShortcutKey::default(), ShortcutKey::RightCtrl);
        assert!(ShortcutKey::RightCtrl.warning().is_none());
        assert!(ShortcutKey::RightAlt.warning().is_some());
    }
}
