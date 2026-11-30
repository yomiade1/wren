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
/// Inputs per `SendInput` call when typing.
const TYPE_BATCH: usize = 200;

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

/// The keystrokes that type `text`: Enter for line breaks, Unicode input for the rest.
pub(crate) fn typing_inputs(text: &str) -> Vec<INPUT> {
    let none = KEYBD_EVENT_FLAGS(0);
    let mut inputs = Vec::with_capacity(text.len() * 2);
    let normalised = text.replace("\r\n", "\n").replace('\r', "\n");
    for ch in normalised.chars() {
        if ch == '\n' {
            inputs.push(key(VK_RETURN, 0, none));
            inputs.push(key(VK_RETURN, 0, KEYEVENTF_KEYUP));
            continue;
        }
        let mut units = [0u16; 2];
        for unit in ch.encode_utf16(&mut units) {
            inputs.push(key(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE));
            inputs.push(key(
                VIRTUAL_KEY(0),
                *unit,
                KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
            ));
        }
    }
    inputs
}

/// Types `text` in batches, pausing briefly between them so the target keeps up.
pub(crate) fn type_text(text: &str, mut sleep: impl FnMut(Duration)) -> Result<(), WrenError> {
    for batch in typing_inputs(text).chunks(TYPE_BATCH) {
        send(batch)?;
        sleep(Duration::from_millis(5));
    }
    Ok(())
}
