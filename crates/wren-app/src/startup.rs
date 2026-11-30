//! Start with Windows (gap 3): a value in the current user's Run key, read back from the
//! registry every time it is shown, so the app never claims a state Windows does not have.
//!
//! Windows keeps a second, separate switch per entry under `Explorer\StartupApproved\Run`,
//! set from Task Manager or Settings › Apps › Startup. When the person turns startup on in
//! Wren, that switch is cleared too, since they just asked for it.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
    RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
};

use crate::health::Startup;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE: &str = "Wren";
/// Wren started by Windows stays in the tray.
pub const BACKGROUND_FLAG: &str = "--background";

fn command_line() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(format!("\"{}\" {BACKGROUND_FLAG}", exe.display()))
}

fn get(
    key: &str,
    kind: windows::Win32::System::Registry::REG_ROUTINE_FLAGS,
) -> Result<Option<Vec<u8>>, String> {
    let key = HSTRING::from(key);
    let value = HSTRING::from(VALUE);
    let mut size = 0u32;
    // SAFETY: valid strings; first call asks for the size only.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            kind,
            None,
            None,
            Some(&mut size),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != WIN32_ERROR(0) {
        return Err(format!("registry error {}", status.0));
    }
    let mut buffer = vec![0u8; size as usize];
    // SAFETY: the buffer has the size the first call reported.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            kind,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != WIN32_ERROR(0) {
        return Err(format!("registry error {}", status.0));
    }
    buffer.truncate(size as usize);
    Ok(Some(buffer))
}

fn utf16_string(bytes: &[u8]) -> String {
    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|c| *c != 0)
        .collect();
    String::from_utf16_lossy(&wide)
}

/// What Windows will do at the next sign-in.
pub fn read() -> Startup {
    let run = match get(RUN, RRF_RT_REG_SZ) {
        Ok(Some(bytes)) => utf16_string(&bytes),
        Ok(None) => return Startup::Off,
        Err(e) => return Startup::Unknown(e),
    };
    // StartupApproved: the first byte is even when enabled (02, 06) and odd when the
    // person disabled the entry (03, 07). No value means enabled.
    if let Ok(Some(flags)) = get(APPROVED, RRF_RT_REG_BINARY) {
        if flags.first().is_some_and(|b| b & 1 == 1) {
            return Startup::DisabledInWindows;
        }
    }
    match command_line() {
        Ok(ours) if same_command(&run, &ours) => Startup::On,
        Ok(_) => Startup::OtherCopy(exe_of(&run)),
        Err(e) => Startup::Unknown(e),
    }
}

fn exe_of(command: &str) -> String {
    let command = command.trim();
    match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest).to_owned(),
        None => command.split(' ').next().unwrap_or(command).to_owned(),
    }
}

fn same_command(a: &str, b: &str) -> bool {
    exe_of(a).eq_ignore_ascii_case(&exe_of(b))
}

/// Turns start with Windows on or off for this copy of Wren.
pub fn set(on: bool) -> Result<(), String> {
    let run = HSTRING::from(RUN);
    let approved = HSTRING::from(APPROVED);
    let value = HSTRING::from(VALUE);
    if on {
        let command = command_line()?;
        let wide: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: valid strings and a NUL-terminated UTF-16 buffer of the stated size.
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(run.as_ptr()),
                PCWSTR(value.as_ptr()),
                REG_SZ.0,
                Some(wide.as_ptr().cast()),
                (wide.len() * 2) as u32,
            )
        };
        if status != WIN32_ERROR(0) {
            return Err(format!("registry error {}", status.0));
        }
        // SAFETY: valid strings. A missing value is fine.
        let _ = unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(approved.as_ptr()),
                PCWSTR(value.as_ptr()),
            )
        };
    } else {
        // SAFETY: valid strings.
        let status = unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(run.as_ptr()),
                PCWSTR(value.as_ptr()),
            )
        };
        if status != WIN32_ERROR(0) && status != ERROR_FILE_NOT_FOUND {
            return Err(format!("registry error {}", status.0));
        }
    }
    Ok(())
}

/// Removes the Run value (and its Task Manager switch) when it starts `exe`; one that starts
/// another copy of Wren is left alone. Returns whether it was removed. For the uninstallers.
pub fn remove_if_ours(exe: &str) -> Result<bool, String> {
    let run = match get(RUN, RRF_RT_REG_SZ)? {
        Some(bytes) => utf16_string(&bytes),
        None => return Ok(false),
    };
    if !exe_of(&run).eq_ignore_ascii_case(exe) {
        return Ok(false);
    }
    let value = HSTRING::from(VALUE);
    for key in [RUN, APPROVED] {
        let key = HSTRING::from(key);
        // SAFETY: valid strings. A missing value is fine.
        let status = unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
            )
        };
        if status != WIN32_ERROR(0) && status != ERROR_FILE_NOT_FOUND {
            return Err(format!("registry error {}", status.0));
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_compare_by_executable() {
        assert!(same_command(
            r#""C:\Apps\Wren\wren.exe" --background"#,
            r#""c:\apps\wren\WREN.EXE" --background"#
        ));
        assert!(!same_command(
            r#""C:\Old\wren.exe" --background"#,
            r#""C:\Apps\Wren\wren.exe" --background"#
        ));
        assert_eq!(
            exe_of(r"C:\Wren\wren.exe --background"),
            r"C:\Wren\wren.exe"
        );
    }

    #[test]
    fn registry_strings_stop_at_the_terminator() {
        let bytes: Vec<u8> = "abc\0zz"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(utf16_string(&bytes), "abc");
    }
}
