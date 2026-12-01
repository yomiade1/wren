//! What the installers ask `wren.exe` to do (`wren.exe --installer <step>`), so that the PATH
//! and registry edits are Rust code with tests rather than installer script.
//!
//! - `installed`: puts `<install dir>\bin` (only `wren-cli.exe` is there) on the user's PATH.
//! - `uninstall [--delete-data]`: takes it off again, removes "Transcribe with Wren" and the
//!   start-with-Windows value if they point at this `wren.exe`, and with `--delete-data`
//!   deletes the data folder. The uninstallers run this before they delete any file, so
//!   integrations go first (I3).
//!
//! Every step works from this `wren.exe`'s own folder, never from a location read from the
//! registry (S2). The PATH is read and written raw: entries such as `%JAVA_HOME%\bin` are
//! never expanded, other entries are kept byte for byte and in order, and the value keeps its
//! registry type (S1). Expansion is used only to recognise our own entry.
//!
//! The NSIS installer calls this for the per-user install. The MSI puts `bin` on the system
//! PATH itself (WiX `Environment`) and calls only `uninstall`, for the person uninstalling.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, LPARAM, WIN32_ERROR, WPARAM};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_EXPAND_SZ, REG_VALUE_TYPE, RRF_NOEXPAND,
    RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};

/// The option that selects installer mode. It must come first.
pub const FLAG: &str = "--installer";
/// The user's environment, under `HKEY_CURRENT_USER`.
const ENVIRONMENT: &str = "Environment";
const PATH: &str = "Path";
/// The folder under the install folder that goes on the PATH.
pub const BIN: &str = "bin";

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Installed,
    Uninstall { delete_data: bool },
}

fn parse(args: &[OsString]) -> Result<Step, String> {
    let args: Vec<&str> = args
        .iter()
        .map(|a| a.to_str().ok_or_else(|| "options must be text".to_owned()))
        .collect::<Result<_, _>>()?;
    match args.as_slice() {
        ["installed"] => Ok(Step::Installed),
        ["uninstall"] => Ok(Step::Uninstall { delete_data: false }),
        ["uninstall", "--delete-data"] => Ok(Step::Uninstall { delete_data: true }),
        _ => Err(format!(
            "expected `{FLAG} installed` or `{FLAG} uninstall [--delete-data]`, got {args:?}"
        )),
    }
}

/// Runs an installer step if `args` (without the program name) start with [`FLAG`].
/// Returns the exit code: 0 when every part worked, 1 when any part failed (the others still
/// run), 2 for a wrong command line. Nothing is logged: the data folder may be deleted.
pub fn run_if_asked(args: &[OsString]) -> Option<u8> {
    if args.first().and_then(|a| a.to_str()) != Some(FLAG) {
        return None;
    }
    let step = match parse(&args[1..]) {
        Ok(step) => step,
        Err(reason) => {
            eprintln!("{reason}");
            return Some(2);
        }
    };
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            eprintln!("cannot find wren.exe's own path: {error}");
            return Some(1);
        }
    };
    let failures = run(&step, &exe);
    for failure in &failures {
        eprintln!("{failure}");
    }
    Some(u8::from(!failures.is_empty()))
}

fn run(step: &Step, exe: &Path) -> Vec<String> {
    let Some(install_dir) = exe.parent() else {
        return vec!["wren.exe has no folder".to_owned()];
    };
    let bin = bin_dir(install_dir);
    let mut failures = Vec::new();
    match step {
        Step::Installed => {
            if let Err(e) = add_to_path(ENVIRONMENT, &bin) {
                failures.push(format!("could not add {} to the PATH: {e}", bin.display()));
            }
        }
        Step::Uninstall { delete_data } => {
            if let Err(e) = remove_from_path(ENVIRONMENT, &bin) {
                failures.push(format!(
                    "could not take {} off the PATH: {e}",
                    bin.display()
                ));
            }
            let exe_text = exe.display().to_string();
            if let Err(e) = crate::explorer::remove(&exe_text) {
                failures.push(format!("could not remove “Transcribe with Wren”: {e}"));
            }
            if let Err(e) = crate::startup::remove_if_ours(&exe_text) {
                failures.push(format!("could not remove start with Windows: {e}"));
            }
            if *delete_data {
                // The path as Windows names it, never canonicalised: a junction must be seen
                // as a junction (and refused), not followed. Not created if it is missing.
                match wren_core::DataDir::default_location() {
                    Ok(root) => {
                        if let Err(e) = delete_folder(&root) {
                            failures.push(format!("could not delete {}: {e}", root.display()));
                        }
                    }
                    Err(e) => failures.push(format!("no data folder: {e}")),
                }
            }
        }
    }
    failures
}

pub fn bin_dir(install_dir: &Path) -> PathBuf {
    install_dir.join(BIN)
}

// --- PATH text ----------------------------------------------------------------------------

/// Splits a PATH value at `;`, keeping a quoted entry (which may contain `;`) whole. Empty
/// entries are kept, so joining the parts with `;` gives back the same text.
fn split(raw: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    for (i, c) in raw.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                parts.push(&raw[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&raw[start..]);
    parts
}

fn normalise(entry: &str) -> String {
    entry
        .trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/'])
        .to_lowercase()
}

/// Whether a PATH entry names `dir`, as written or once its `%VARIABLES%` are expanded.
fn names(entry: &str, dir: &str, expand: &dyn Fn(&str) -> String) -> bool {
    let want = normalise(dir);
    if want.is_empty() {
        return false;
    }
    normalise(entry) == want || (entry.contains('%') && normalise(&expand(entry)) == want)
}

/// `raw` with `dir` added at the end, or `None` when it is already there. Nothing else in
/// the text changes, and [`without_entry`] gives back exactly `raw`: a value that ended
/// with `;` still does (`a;` becomes `a;dir;`).
fn with_entry(raw: &str, dir: &str, expand: &dyn Fn(&str) -> String) -> Option<String> {
    if split(raw).iter().any(|e| names(e, dir, expand)) {
        return None;
    }
    Some(if raw.is_empty() {
        dir.to_owned()
    } else if raw.ends_with(';') {
        format!("{raw}{dir};")
    } else {
        format!("{raw};{dir}")
    })
}

/// `raw` without any entry naming `dir`, or `None` when there is none. Every other entry,
/// including empty ones and `%VARIABLES%`, is kept as written and in order.
fn without_entry(raw: &str, dir: &str, expand: &dyn Fn(&str) -> String) -> Option<String> {
    let parts = split(raw);
    let kept: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|e| !names(e, dir, expand))
        .collect();
    (kept.len() != parts.len()).then(|| kept.join(";"))
}

fn expand_variables(text: &str) -> String {
    let source = HSTRING::from(text);
    // SAFETY: valid string; the first call asks for the size only.
    let needed = unsafe { ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), None) };
    if needed == 0 {
        return text.to_owned();
    }
    let mut buffer = vec![0u16; needed as usize];
    // SAFETY: the buffer has the size the first call reported.
    let written = unsafe { ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), Some(&mut buffer)) };
    if written == 0 || written as usize > buffer.len() {
        return text.to_owned();
    }
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

// --- PATH in the registry -----------------------------------------------------------------

/// The raw PATH value under `HKCU\<key>` and its type, or `None` when there is no value.
fn read_path(key: &str) -> Result<Option<(String, REG_VALUE_TYPE)>, String> {
    let key = HSTRING::from(key);
    let value = HSTRING::from(PATH);
    // RRF_NOEXPAND: REG_EXPAND_SZ comes back as stored, with its %VARIABLES%.
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    loop {
        let mut size = 0u32;
        // SAFETY: valid strings; this call asks for the size only.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                flags,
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
        let mut kind = REG_VALUE_TYPE(0);
        // SAFETY: the buffer has the size the first call reported.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                flags,
                Some(&mut kind),
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        // ERROR_MORE_DATA: the value grew between the calls; ask again.
        if status.0 == 234 {
            continue;
        }
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != WIN32_ERROR(0) {
            return Err(format!("registry error {}", status.0));
        }
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        return Ok(Some((String::from_utf16_lossy(&buffer[..end]), kind)));
    }
}

fn write_path(key: &str, text: &str, kind: REG_VALUE_TYPE) -> Result<(), String> {
    let key = HSTRING::from(key);
    let value = HSTRING::from(PATH);
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: valid strings and a NUL-terminated UTF-16 buffer of the stated size.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            kind.0,
            Some(wide.as_ptr().cast()),
            u32::try_from(wide.len() * 2).map_err(|_| "PATH too long".to_owned())?,
        )
    };
    if status != WIN32_ERROR(0) {
        return Err(format!("registry error {}", status.0));
    }
    Ok(())
}

/// Tells Explorer and other programs that the environment changed, so new terminals see it.
fn announce_environment_change() {
    let what = HSTRING::from("Environment");
    // SAFETY: a broadcast with a valid string; hung windows are skipped after 5 s.
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(what.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            5000,
            None,
        );
    }
}

/// Adds `dir` to the PATH under `HKCU\<key>`. Returns whether anything changed.
fn add_to_path(key: &str, dir: &Path) -> Result<bool, String> {
    let dir = dir.display().to_string();
    // No PATH yet: create it as Windows does, expandable.
    let (raw, kind) = read_path(key)?.unwrap_or((String::new(), REG_EXPAND_SZ));
    let Some(new) = with_entry(&raw, &dir, &expand_variables) else {
        return Ok(false);
    };
    write_path(key, &new, kind)?;
    if key == ENVIRONMENT {
        announce_environment_change();
    }
    Ok(true)
}

/// Removes `dir` from the PATH under `HKCU\<key>`. Returns whether anything changed.
fn remove_from_path(key: &str, dir: &Path) -> Result<bool, String> {
    let Some((raw, kind)) = read_path(key)? else {
        return Ok(false);
    };
    let Some(new) = without_entry(&raw, &dir.display().to_string(), &expand_variables) else {
        return Ok(false);
    };
    write_path(key, &new, kind)?;
    if key == ENVIRONMENT {
        announce_environment_change();
    }
    Ok(true)
}

/// Whether `<install dir>\bin` is on the user's PATH as saved in the registry (for the health
/// check; the app's own environment is from when it started).
pub fn bin_on_user_path(install_dir: &Path) -> Result<bool, String> {
    let dir = bin_dir(install_dir).display().to_string();
    Ok(match read_path(ENVIRONMENT)? {
        Some((raw, _)) => split(&raw)
            .iter()
            .any(|e| names(e, &dir, &expand_variables)),
        None => false,
    })
}

// --- Data folder --------------------------------------------------------------------------

/// Deletes `root` and everything in it. Refuses when `root` itself is a link or junction (the
/// folder it points at may hold anything). Links inside are removed as links; what they
/// point at is left alone (`remove_dir_all` does not follow them on Windows).
fn delete_folder(root: &Path) -> Result<bool, String> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let meta = match std::fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("it is a link to another folder, so it was left alone".to_owned());
    }
    if !meta.is_dir() {
        return Err("it is not a folder".to_owned());
    }
    std::fs::remove_dir_all(root).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{RegDeleteTreeW, REG_SZ};

    fn fake_expand(text: &str) -> String {
        text.replace("%WREN_HOME%", r"C:\Users\Ann\AppData\Local\Programs\Wren")
            .replace("%JAVA_HOME%", r"C:\Java")
    }

    #[test]
    fn split_keeps_empty_and_quoted_entries() {
        assert_eq!(split(""), vec![""]);
        assert_eq!(split("a;;b;"), vec!["a", "", "b", ""]);
        assert_eq!(split(r#"a;"C:\x;y";b"#), vec!["a", r#""C:\x;y""#, "b"]);
        let raw = r#"%JAVA_HOME%\bin;;"C:\x;y";C:\Tools\"#;
        assert_eq!(split(raw).join(";"), raw);
    }

    #[test]
    fn adding_appends_once_and_never_rewrites_other_entries() {
        let dir = r"C:\Users\Ann\AppData\Local\Programs\Wren\bin";
        let raw = r"%USERPROFILE%\AppData\Local\Microsoft\WindowsApps;%JAVA_HOME%\bin";
        let added = with_entry(raw, dir, &fake_expand).unwrap_or_default();
        assert_eq!(added, format!("{raw};{dir}"));
        assert_eq!(with_entry(&added, dir, &fake_expand), None, "already there");
        // Trailing separator, empty value.
        assert_eq!(
            with_entry("a;", dir, &fake_expand),
            Some(format!("a;{dir};")),
            "the trailing separator is kept"
        );
        assert_eq!(with_entry("", dir, &fake_expand), Some(dir.to_owned()));
        // Already there in another spelling: case, trailing backslash, quotes, a variable.
        for spelling in [
            dir.to_uppercase(),
            format!(r"{dir}\"),
            format!("\"{dir}\""),
            r"%WREN_HOME%\bin".to_owned(),
        ] {
            assert_eq!(
                with_entry(&format!("x;{spelling};y"), dir, &fake_expand),
                None,
                "{spelling}"
            );
        }
    }

    /// Installing and then uninstalling gives back the PATH exactly, whatever it looked like.
    #[test]
    fn adding_then_removing_restores_the_exact_text() {
        let dir = r"C:\Users\Ann\AppData\Local\Programs\Wren\bin";
        for raw in [
            "",
            ";",
            "a",
            "a;",
            "a;;",
            ";a",
            r"%JAVA_HOME%\bin;;C:\Plain Folder;",
            r#"%USERPROFILE%\bin;"C:\x;y";C:\Tools\"#,
        ] {
            let added = with_entry(raw, dir, &fake_expand).unwrap_or_default();
            assert_eq!(
                without_entry(&added, dir, &fake_expand).as_deref(),
                Some(raw),
                "{raw:?} -> {added:?}"
            );
        }
    }

    #[test]
    fn removing_takes_out_only_our_entry() {
        let dir = r"D:\Apps\Wren Custom\bin";
        let raw = format!(
            r"%JAVA_HOME%\bin;{dir};;C:\Tools;{}\;%JAVA_HOME%",
            dir.to_lowercase()
        );
        assert_eq!(
            without_entry(&raw, dir, &fake_expand),
            Some(r"%JAVA_HOME%\bin;;C:\Tools;%JAVA_HOME%".to_owned())
        );
        assert_eq!(
            without_entry(r"%JAVA_HOME%\bin;C:\Tools", dir, &fake_expand),
            None
        );
        // A variable that expands to our folder is ours too.
        let ours = r"C:\Users\Ann\AppData\Local\Programs\Wren\bin";
        assert_eq!(
            without_entry(r"%WREN_HOME%\bin;%JAVA_HOME%\bin", ours, &fake_expand),
            Some(r"%JAVA_HOME%\bin".to_owned())
        );
        // Our entry alone: the value becomes empty, not removed.
        assert_eq!(without_entry(dir, dir, &fake_expand), Some(String::new()));
        // A folder that only starts like ours is not ours.
        assert_eq!(
            without_entry(r"D:\Apps\Wren Custom\bin2", dir, &fake_expand),
            None
        );
    }

    /// A private key instead of `HKCU\Environment`.
    struct TestKey(String);

    impl TestKey {
        fn new(name: &str) -> Self {
            Self(format!(
                r"Software\WrenTest-install-{name}-{}",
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
    fn registry_path_keeps_variables_and_value_type() {
        let key = TestKey::new("path");
        let dir = Path::new(r"C:\Wren Test\bin");
        let original = r"%USERPROFILE%\bin;%WREN_TEST_UNSET_VARIABLE%\tools;;C:\Plain";
        write_path(&key.0, original, REG_EXPAND_SZ).unwrap_or_else(|e| panic!("{e}"));

        assert_eq!(add_to_path(&key.0, dir), Ok(true));
        assert_eq!(add_to_path(&key.0, dir), Ok(false), "only once");
        let (raw, kind) = read_path(&key.0).ok().flatten().unwrap_or_default();
        assert_eq!(raw, format!(r"{original};C:\Wren Test\bin"));
        assert_eq!(kind, REG_EXPAND_SZ);

        assert_eq!(remove_from_path(&key.0, dir), Ok(true));
        assert_eq!(remove_from_path(&key.0, dir), Ok(false));
        assert_eq!(
            read_path(&key.0),
            Ok(Some((original.to_owned(), REG_EXPAND_SZ)))
        );

        // A plain REG_SZ value stays REG_SZ.
        write_path(&key.0, r"C:\One", REG_SZ).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(add_to_path(&key.0, dir), Ok(true));
        assert_eq!(
            read_path(&key.0),
            Ok(Some((r"C:\One;C:\Wren Test\bin".to_owned(), REG_SZ)))
        );
    }

    #[test]
    fn registry_path_is_created_when_missing() {
        let key = TestKey::new("missing");
        let dir = Path::new(r"C:\Wren Test\bin");
        assert_eq!(read_path(&key.0), Ok(None));
        assert_eq!(remove_from_path(&key.0, dir), Ok(false));
        assert_eq!(add_to_path(&key.0, dir), Ok(true));
        assert_eq!(
            read_path(&key.0),
            Ok(Some((r"C:\Wren Test\bin".to_owned(), REG_EXPAND_SZ)))
        );
    }

    #[test]
    fn steps_parse_strictly() {
        let os = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(parse(&os(&["installed"])), Ok(Step::Installed));
        assert_eq!(
            parse(&os(&["uninstall", "--delete-data"])),
            Ok(Step::Uninstall { delete_data: true })
        );
        assert!(parse(&os(&[])).is_err());
        assert!(parse(&os(&["installed", "x"])).is_err());
        assert!(parse(&os(&["uninstall", "--delete"])).is_err());
        assert_eq!(run_if_asked(&os(&["--background"])), None);
        assert_eq!(run_if_asked(&os(&["--installer", "nope"])), Some(2));
    }

    fn junction(link: &Path, target: &Path) {
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap_or_else(|e| panic!("mklink: {e}"));
        assert!(status.status.success(), "mklink /J failed: {status:?}");
    }

    #[test]
    fn deleting_data_removes_links_but_not_what_they_point_at() {
        let temp = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(outside.join("keep.txt"), "keep").unwrap_or_else(|e| panic!("{e}"));

        let data = temp.path().join("Wren");
        std::fs::create_dir_all(data.join("logs")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(data.join("settings.json"), "{}").unwrap_or_else(|e| panic!("{e}"));
        junction(&data.join("linked"), &outside);

        assert_eq!(delete_folder(&data), Ok(true));
        assert!(!data.exists());
        assert!(
            outside.join("keep.txt").exists(),
            "the junction's target survives"
        );
        assert_eq!(delete_folder(&data), Ok(false), "already gone");

        // The data folder itself a junction: refused, nothing deleted.
        junction(&data, &outside);
        assert!(delete_folder(&data).is_err());
        assert!(outside.join("keep.txt").exists());
        std::fs::remove_dir(&data).unwrap_or_else(|e| panic!("{e}"));
    }
}
