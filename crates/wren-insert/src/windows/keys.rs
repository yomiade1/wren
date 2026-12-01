//! Synthetic keystrokes through `SendInput`, tagged so Wren's keyboard hook ignores them.

use std::time::Duration;

use windows::Win32::Foundation::GetLastError;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT,
    VK_LWIN, VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_V,
};
use wren_core::WrenError;
use wren_input::WREN_INPUT_TAG;

const MODIFIERS: [VIRTUAL_KEY; 8] = [
    VK_LSHIFT,
    VK_RSHIFT,
    VK_LCONTROL,
    VK_RCONTROL,
    VK_LMENU,
    VK_RMENU,
    VK_LWIN,
    VK_RWIN,
];
const POLL: Duration = Duration::from_millis(10);
/// Pause after each typed character. Windows 11's Notepad (and other apps that correct
/// spelling as you type) garble text that arrives faster than a person types: measured in M8
/// against Notepad, 100 characters per call lost or doubled letters in 8 runs of 8, one
/// character every 5 ms in 4 of 8, every 10 ms in 1 of 8, every 15 to 30 ms in 0 of 48.
/// Typing is only the fallback for a locked clipboard, so it is slow and right.
pub(crate) const TYPE_PAUSE: Duration = Duration::from_millis(30);
/// Whether the typing may go on is asked again after this many characters.
const TYPE_CHECK_EVERY: usize = 8;

/// About how long [`type_text`] takes for `text` (for the caller's timeout).
pub(crate) fn typing_time(text: &str) -> Duration {
    // The pause plus the time the wait itself overshoots by.
    (TYPE_PAUSE + Duration::from_millis(15)) * text.chars().count() as u32
}

fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: WREN_INPUT_TAG,
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> Result<(), WrenError> {
    if inputs.is_empty() {
        return Ok(());
    }
    // SAFETY: a valid INPUT slice with the right element size.
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        // SAFETY: no arguments.
        let error = unsafe { GetLastError() };
        Err(WrenError::InputRejected {
            reason: format!("SendInput sent {sent} of {}: {error:?}", inputs.len()),
        })
    }
}

fn held(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: plain call. The high bit means "down now".
    (unsafe { GetAsyncKeyState(i32::from(vk.0)) }) < 0
}

/// Waits up to `limit` for Shift, Ctrl, Alt and Windows to be let go, then releases any still
/// down, so the paste arrives as plain Ctrl+V (finding R6).
pub(crate) fn release_modifiers(limit: Duration, mut sleep: impl FnMut(Duration)) {
    let mut waited = Duration::ZERO;
    while waited < limit {
        if !MODIFIERS.iter().any(|vk| held(*vk)) {
            return;
        }
        sleep(POLL);
        waited += POLL;
    }
    let ups: Vec<INPUT> = MODIFIERS
        .iter()
        .filter(|vk| held(**vk))
        .map(|vk| key(*vk, 0, KEYEVENTF_KEYUP))
        .collect();
    tracing::info!(
        count = ups.len(),
        "releasing held modifier keys before pasting"
    );
    let _ = send(&ups);
}

/// Ctrl+V, or Ctrl+Shift+V.
pub(crate) fn paste(shift: bool) -> Result<(), WrenError> {
    let none = KEYBD_EVENT_FLAGS(0);
    let mut inputs = vec![key(VK_CONTROL, 0, none)];
    if shift {
        inputs.push(key(VK_SHIFT, 0, none));
    }
    inputs.push(key(VK_V, 0, none));
    inputs.push(key(VK_V, 0, KEYEVENTF_KEYUP));
    if shift {
        inputs.push(key(VK_SHIFT, 0, KEYEVENTF_KEYUP));
    }
    inputs.push(key(VK_CONTROL, 0, KEYEVENTF_KEYUP));
    send(&inputs)
}

/// The keystrokes that type `text`, one group per character: Enter for line breaks, Unicode
/// input for the rest (both halves of a surrogate pair stay in one group).
pub(crate) fn typing_groups(text: &str) -> Vec<Vec<INPUT>> {
    let none = KEYBD_EVENT_FLAGS(0);
    let normalised = text.replace("\r\n", "\n").replace('\r', "\n");
    normalised
        .chars()
        .map(|ch| {
            if ch == '\n' {
                return vec![key(VK_RETURN, 0, none), key(VK_RETURN, 0, KEYEVENTF_KEYUP)];
            }
            let mut units = [0u16; 2];
            let mut inputs = Vec::with_capacity(4);
            for unit in ch.encode_utf16(&mut units) {
                inputs.push(key(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE));
                inputs.push(key(
                    VIRTUAL_KEY(0),
                    *unit,
                    KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                ));
            }
            inputs
        })
        .collect()
}

/// All the keystrokes of [`typing_groups`] in order.
#[cfg(test)]
pub(crate) fn typing_inputs(text: &str) -> Vec<INPUT> {
    typing_groups(text).into_iter().flatten().collect()
}

/// Types `text` one character at a time with [`TYPE_PAUSE`] between them. `may_continue` is
/// asked every few characters; when it says no (the person moved to another window), typing
/// stops with [`WrenError::TargetChanged`] so the rest does not land somewhere else.
pub(crate) fn type_text(
    text: &str,
    mut sleep: impl FnMut(Duration),
    mut may_continue: impl FnMut() -> bool,
) -> Result<(), WrenError> {
    for (index, group) in typing_groups(text).iter().enumerate() {
        if index % TYPE_CHECK_EVERY == 0 && !may_continue() {
            return Err(WrenError::TargetChanged);
        }
        send(group)?;
        sleep(TYPE_PAUSE);
    }
    Ok(())
}
