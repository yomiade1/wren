//! "Transcribe with Wren" on audio files in Explorer's right-click menu.
//!
//! Per user, under `HKCU\Software\Classes\SystemFileAssociations\.<ext>\shell\Wren.Transcribe`
//! for every extension Wren opens, so it does not take over the file type or replace any
//! other app's verbs. The command is `"<wren.exe>" --transcribe "%1"`: it starts Wren, or
//! hands the file to the running copy over the command pipe.
//!
//! Like the Run key, it is checked on every start and repaired if it points elsewhere (a
//! moved or updated install). Only the copy that uses the usual data folder registers it.
//! `MultiSelectModel = Single` shows it for one file at a time, since the Transcribe page
//! works on one file at a time.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

/// Opens Wren on the Transcribe page with this file.
pub const TRANSCRIBE_FLAG: &str = "--transcribe";
const CLASSES: &str = r"Software\Classes";
const VERB: &str = "Wren.Transcribe";
const LABEL: &str = "Transcribe with Wren";

fn verb_key(base: &str, ext: &str) -> String {
    format!(r"{base}\SystemFileAssociations\.{ext}\shell\{VERB}")
}

fn command_for(exe: &str) -> String {
    format!("\"{exe}\" {TRANSCRIBE_FLAG} \"%1\"")
}

fn get(key: &str, value: &str) -> Result<Option<String>, String> {
    let key = HSTRING::from(key);
    let value = HSTRING::from(value);
    let mut size = 0u32;
    // SAFETY: valid strings; the first call asks for the size only.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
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
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    // SAFETY: the buffer has the size the first call reported.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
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
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    Ok(Some(String::from_utf16_lossy(&buffer[..end])))
}

fn set(key: &str, value: &str, data: &str) -> Result<(), String> {
    let key = HSTRING::from(key);
    let value = HSTRING::from(value);
    let wide: Vec<u16> = data.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: valid strings and a NUL-terminated UTF-16 buffer of the stated size. The key
    // is created if missing.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            REG_SZ.0,
            Some(wide.as_ptr().cast()),
            (wide.len() * 2) as u32,
        )
    };
    if status != WIN32_ERROR(0) {
        return Err(format!("registry error {}", status.0));
    }
    Ok(())
}

/// Whether every extension has the verb pointing at `exe`.
fn registered_at(base: &str, exe: &str) -> Result<bool, String> {
    let want = command_for(exe);
    for ext in wren_audio::SUPPORTED_EXTENSIONS {
        let key = format!(r"{}\command", verb_key(base, ext));
        match get(&key, "")? {
            Some(found) if found.eq_ignore_ascii_case(&want) => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// Writes the verb for every extension, pointing at `exe`. Returns whether anything changed.
fn ensure_at(base: &str, exe: &str) -> Result<bool, String> {
    if registered_at(base, exe)? {
        return Ok(false);
    }
    for ext in wren_audio::SUPPORTED_EXTENSIONS {
        let key = verb_key(base, ext);
        set(&key, "", LABEL)?;
        set(&key, "Icon", &format!("\"{exe}\",0"))?;
        set(&key, "MultiSelectModel", "Single")?;
        set(&format!(r"{key}\command"), "", &command_for(exe))?;
    }
    Ok(true)
}

/// Registers the verb for the running `wren.exe` if it is missing or points elsewhere.
pub fn ensure() -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    ensure_at(CLASSES, &exe.display().to_string())
}

/// Deletes the verb for every extension where it points at `exe`; a verb pointing at another
/// copy of Wren is left alone. Returns how many were removed.
fn remove_at(base: &str, exe: &str) -> Result<usize, String> {
    let ours = command_for(exe);
    let mut removed = 0;
    for ext in wren_audio::SUPPORTED_EXTENSIONS {
        let key = verb_key(base, ext);
        match get(&format!(r"{key}\command"), "")? {
            Some(found) if found.eq_ignore_ascii_case(&ours) => {
                let wide = HSTRING::from(key.as_str());
                // SAFETY: valid string; deletes only Wren's own verb key.
                let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())) };
                if status != WIN32_ERROR(0) && status != ERROR_FILE_NOT_FOUND {
                    return Err(format!("registry error {}", status.0));
                }
                removed += 1;
            }
            _ => {}
        }
    }
    Ok(removed)
}

/// Removes the verb where it points at `exe` (the uninstallers, `install.rs`).
pub fn remove(exe: &str) -> Result<usize, String> {
    remove_at(CLASSES, exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A private registry location instead of `Software\Classes`.
    struct TestKey(String);

    impl TestKey {
        fn new() -> Self {
            Self(format!(
                r"Software\WrenTest-explorer-{}",
                std::process::id()
            ))
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let key = HSTRING::from(self.0.as_str());
            // SAFETY: deletes only the test's own key.
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()));
            }
        }
    }

    #[test]
    fn registers_every_extension_once_and_repairs_a_moved_install() {
        let base = TestKey::new();
        let exe = r"C:\Program Files\Wren\wren.exe";
        assert_eq!(registered_at(&base.0, exe), Ok(false));
        assert_eq!(ensure_at(&base.0, exe), Ok(true));
        assert_eq!(registered_at(&base.0, exe), Ok(true));
        assert_eq!(
            ensure_at(&base.0, exe),
            Ok(false),
            "nothing to change the second time"
        );

        let wav = verb_key(&base.0, "wav");
        assert_eq!(get(&wav, ""), Ok(Some(LABEL.to_owned())));
        assert_eq!(get(&wav, "MultiSelectModel"), Ok(Some("Single".to_owned())));
        assert_eq!(
            get(&format!(r"{wav}\command"), ""),
            Ok(Some(format!(r#""{exe}" --transcribe "%1""#)))
        );
        for ext in wren_audio::SUPPORTED_EXTENSIONS {
            let key = format!(r"{}\command", verb_key(&base.0, ext));
            assert!(get(&key, "").ok().flatten().is_some(), "{ext}");
        }

        // Another location (an update installed elsewhere) is put right.
        let moved = r"D:\Apps\Wren\wren.exe";
        assert_eq!(registered_at(&base.0, moved), Ok(false));
        assert_eq!(ensure_at(&base.0, moved), Ok(true));
        assert_eq!(registered_at(&base.0, moved), Ok(true));

        // Uninstalling the old copy leaves the moved copy's verb alone; the moved copy's own
        // uninstall removes every one of them.
        assert_eq!(remove_at(&base.0, exe), Ok(0));
        assert_eq!(registered_at(&base.0, moved), Ok(true));
        let count = wren_audio::SUPPORTED_EXTENSIONS.len();
        assert_eq!(remove_at(&base.0, &moved.to_uppercase()), Ok(count));
        assert_eq!(get(&verb_key(&base.0, "wav"), ""), Ok(None));
        assert_eq!(remove_at(&base.0, moved), Ok(0), "nothing left");
    }
}
