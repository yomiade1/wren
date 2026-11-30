//! Where dictated text is going, and the check that it is still the same place when the text
//! is ready.

use wren_core::WrenError;

/// Whether Windows lets Wren send keystrokes to the target's process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Access {
    #[default]
    Normal,
    /// Runs with higher rights than Wren (as administrator). Windows silently drops
    /// keystrokes from Wren to it (finding S7).
    Elevated,
    /// Could not be determined.
    Unknown,
}

/// The field that had keyboard focus.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Focus {
    /// Window handle that has keyboard focus inside the target window's thread.
    pub window: isize,
    /// UI Automation runtime ID of the focused element. Empty if UI Automation did not answer.
    pub element: Vec<i32>,
    pub is_password: bool,
    pub is_search: bool,
}

/// A window and field to insert into, captured when dictation starts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Target {
    /// Top-level window handle. 0 when nothing had focus.
    pub window: isize,
    pub process_id: u32,
    /// Executable file name, for example `notepad.exe`. Matches per-app rules.
    pub process: String,
    /// Name to show people ("Notepad"): the program's description, or its file name.
    pub app_name: String,
    /// Window title. Only read when the person allows Wren to use context.
    pub title: Option<String>,
    /// `None` when the focused field could not be determined at all.
    pub focus: Option<Focus>,
    pub access: Access,
    /// Text selected in the field. Context only, never from a password field.
    pub selected_text: Option<String>,
    /// Up to [`PRECEDING_CHARS`] characters before the cursor. Context only.
    pub preceding_text: Option<String>,
    /// File names visible in the window title, for spoken file names in editors (R20).
    pub workspace_files: Vec<String>,
}

/// How much text before the cursor is read for context.
pub const PRECEDING_CHARS: usize = 120;
/// How much selected text is read for selection commands.
pub const SELECTION_CHARS: usize = 4_000;

impl Target {
    pub fn is_password(&self) -> bool {
        self.focus.as_ref().is_some_and(|f| f.is_password)
    }

    pub fn is_search(&self) -> bool {
        self.focus.as_ref().is_some_and(|f| f.is_search)
    }
}

/// Refusals that do not depend on what happened since capture: no window, a password field, an
/// elevated app.
pub fn precheck(target: &Target) -> Result<(), WrenError> {
    if target.window == 0 {
        return Err(WrenError::NoTarget);
    }
    if target.is_password() {
        return Err(WrenError::PasswordField);
    }
    if target.access == Access::Elevated {
        return Err(WrenError::TargetElevated);
    }
    Ok(())
}

/// Whether `now` (the foreground window and focused field at insertion time) is still the
/// place captured as `target`. Section 4 of the plan: insertion refuses password fields and
/// refuses when the destination cannot be verified.
pub fn verify(target: &Target, now: &Target) -> Result<(), WrenError> {
    precheck(target)?;
    if now.window != target.window || now.process_id != target.process_id {
        return Err(WrenError::TargetChanged);
    }
    let (Some(then), Some(now)) = (&target.focus, &now.focus) else {
        return Err(WrenError::TargetUnverified);
    };
    if now.is_password {
        return Err(WrenError::PasswordField);
    }
    if then.window != now.window {
        return Err(WrenError::TargetChanged);
    }
    match (then.element.is_empty(), now.element.is_empty()) {
        (false, false) if then.element != now.element => Err(WrenError::TargetChanged),
        (false, false) => Ok(()),
        // UI Automation answered once but not the other time: not enough to be sure.
        (false, true) | (true, false) => Err(WrenError::TargetUnverified),
        // Neither time: the focus window is all there is, and it matched.
        (true, true) => Ok(()),
    }
}

/// Terminals that paste with Ctrl+Shift+V rather than Ctrl+V.
pub fn pastes_with_shift(process: &str) -> bool {
    const SHIFT_PASTE: [&str; 4] = [
        "windowsterminal.exe",
        "wt.exe",
        "alacritty.exe",
        "wezterm-gui.exe",
    ];
    SHIFT_PASTE.iter().any(|p| p.eq_ignore_ascii_case(process))
}

/// File names in a window title (finding R20). Editors put the open file there ("● main.rs -
/// wren - Visual Studio Code"), so spoken file names match the project being worked on rather
/// than Wren's own folder.
pub fn files_from_title(title: &str) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for raw in title.split(|c: char| {
        c.is_whitespace() || matches!(c, '|' | '\u{2014}' | '\u{2013}' | '[' | ']' | '(' | ')')
    }) {
        let word = raw
            .trim_start_matches(['\u{25cf}', '*', '"', '\''])
            .trim_end_matches(['*', '"', '\'', ',', ':', ';']);
        let name = word.rsplit(['\\', '/']).next().unwrap_or(word);
        if looks_like_file(name) && !files.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            files.push(name.to_owned());
        }
    }
    files
}

fn looks_like_file(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && (1..=8).contains(&ext.len())
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
        && ext.chars().any(|c| c.is_ascii_alphabetic())
        && stem
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && stem.chars().any(char::is_alphanumeric)
        // "Visual Studio Code" never matches, but "www.example.com" would: no web hosts.
        && !matches!(ext.to_ascii_lowercase().as_str(), "com" | "org" | "net" | "io")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(element: &[i32]) -> Target {
        Target {
            window: 100,
            process_id: 7,
            process: "notepad.exe".into(),
            app_name: "Notepad".into(),
            focus: Some(Focus {
                window: 101,
                element: element.to_vec(),
                ..Focus::default()
            }),
            ..Target::default()
        }
    }

    fn code(r: Result<(), WrenError>) -> &'static str {
        match r {
            Ok(()) => "ok",
            Err(e) => e.code(),
        }
    }

    #[test]
    fn same_window_and_field_verifies() {
        assert_eq!(code(verify(&field(&[42, 1]), &field(&[42, 1]))), "ok");
        assert_eq!(code(verify(&field(&[]), &field(&[]))), "ok");
    }

    #[test]
    fn every_kind_of_change_is_refused() {
        let then = field(&[42, 1]);
        let mut other_window = field(&[42, 1]);
        other_window.window = 200;
        assert_eq!(code(verify(&then, &other_window)), "target_changed");

        let mut other_process = field(&[42, 1]);
        other_process.process_id = 8;
        assert_eq!(code(verify(&then, &other_process)), "target_changed");

        assert_eq!(code(verify(&then, &field(&[42, 2]))), "target_changed");

        let mut other_focus_window = field(&[42, 1]);
        other_focus_window.focus.as_mut().expect("focus").window = 102;
        assert_eq!(code(verify(&then, &other_focus_window)), "target_changed");

        let mut unknown = field(&[42, 1]);
        unknown.focus = None;
        assert_eq!(code(verify(&then, &unknown)), "target_unverified");
        assert_eq!(code(verify(&unknown, &then)), "target_unverified");
        assert_eq!(code(verify(&then, &field(&[]))), "target_unverified");
    }

    #[test]
    fn password_fields_elevated_apps_and_no_window_are_refused() {
        let mut password = field(&[1]);
        password.focus.as_mut().expect("focus").is_password = true;
        assert_eq!(code(verify(&password, &password)), "password_field");
        // The field became a password field (e.g. a login form swapped in).
        assert_eq!(code(verify(&field(&[1]), &password)), "password_field");

        let mut elevated = field(&[1]);
        elevated.access = Access::Elevated;
        assert_eq!(code(verify(&elevated, &elevated)), "target_elevated");

        assert_eq!(code(precheck(&Target::default())), "no_target");
    }

    #[test]
    fn terminals_paste_with_shift() {
        assert!(pastes_with_shift("WindowsTerminal.exe"));
        assert!(!pastes_with_shift("notepad.exe"));
    }

    #[test]
    fn file_names_come_from_the_window_title() {
        assert_eq!(
            files_from_title("\u{25cf} main.rs - wren - Visual Studio Code"),
            vec!["main.rs"]
        );
        assert_eq!(
            files_from_title(
                "PLAN.md \u{2014} D:\\Projects\\wren\\docs\\rewrite\\PLAN.md (Workspace)"
            ),
            vec!["PLAN.md"]
        );
        assert_eq!(
            files_from_title("build.rs, lib.rs | Cursor"),
            vec!["build.rs", "lib.rs"]
        );
        assert!(files_from_title("Windows PowerShell").is_empty());
        assert!(files_from_title("Version 1.2 - Notes").is_empty());
        assert!(files_from_title("www.example.com - Edge").is_empty());
    }
}
