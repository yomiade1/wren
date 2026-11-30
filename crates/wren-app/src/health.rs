//! What Wren says about its own state: the readiness checks on Home and in Settings, the tray
//! icon's badge and tooltip, and the status line in the app window. Everything here is
//! derived from things that were measured (findings U1, R22): nothing is assumed.

use serde::Serialize;
use wren_core::ShortcutKey;
use wren_session::{Failure, Problem, ShortcutHealth, State, Status};

use crate::tray_icon::Badge;

/// The speech engine as the app knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Engine {
    /// Verifying and loading the model.
    Loading,
    Ready {
        model: String,
    },
    Failed(Problem),
    /// This build has no speech engine (built without the `dictation` feature).
    NotBuilt,
}

/// Whether Wren starts when the person signs in, read from Windows each time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Startup {
    On,
    Off,
    /// The Run entry exists but was switched off in Task Manager or Windows Settings.
    DisabledInWindows,
    /// The Run entry starts a different copy of Wren.
    OtherCopy(String),
    Unknown(String),
}

/// The command pipe (`wren-cli`, a second start) and the Explorer verb.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Integration {
    /// `None` while starting; `Err` with the reason if the pipe could not be created.
    pub pipe: Option<Result<(), String>>,
    pub explorer: Explorer,
    /// Installed per user: `(<install>\bin, whether it is on the user's PATH)`. `None` for
    /// the MSI (system PATH, managed by the MSI), a development build, or not yet checked.
    pub cli_on_path: Option<(String, bool)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Explorer {
    #[default]
    Checking,
    On,
    /// This copy uses another data folder (`--data-dir`); the verb belongs to the usual one.
    OtherDataFolder,
    Failed(String),
}

/// History as the app opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum History {
    Ready {
        encrypted: bool,
    },
    /// Keeping history is switched off.
    Off,
    Failed(Problem),
}

/// Microphones as last listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Microphones {
    pub listed: Result<Vec<Device>, Problem>,
    /// `settings.dictation.microphone`; `None` is the Windows default.
    pub chosen: Option<String>,
    /// Seconds since the microphone last picked up a voice, if it has since Wren started.
    pub voice_seconds_ago: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Everything the checks look at.
#[derive(Debug, Clone)]
pub struct Inputs {
    pub status: Option<Status>,
    pub engine: Engine,
    pub microphones: Microphones,
    /// Text insertion (UI Automation and the clipboard owner) started; `None` while starting.
    pub insertion: Option<Result<(), Problem>>,
    pub startup: Startup,
    pub history: History,
    pub language: String,
    pub integration: Integration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Ok,
    /// Works, but something deserves attention.
    Warn,
    /// Dictation cannot work until this is fixed.
    Bad,
    /// Still being checked.
    Pending,
}

/// A button that fixes or changes what a check is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fix {
    pub label: &'static str,
    /// `page:<name>` opens a page; other values are app actions the UI knows.
    pub action: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub title: String,
    pub detail: String,
    pub level: Level,
    pub fix: Option<Fix>,
}

fn check(
    id: &'static str,
    level: Level,
    title: impl Into<String>,
    detail: impl Into<String>,
) -> Check {
    Check {
        id,
        title: title.into(),
        detail: detail.into(),
        level,
        fix: None,
    }
}

fn with_fix(mut c: Check, label: &'static str, action: &'static str) -> Check {
    c.fix = Some(Fix { label, action });
    c
}

fn problem_text(p: &Problem) -> String {
    if p.next_step.is_empty() {
        p.message.clone()
    } else {
        format!("{} {}", p.message, p.next_step)
    }
}

fn ago(seconds: u64) -> String {
    match seconds {
        0..=59 => "just now".to_owned(),
        60..=119 => "a minute ago".to_owned(),
        120..=3599 => format!("{} minutes ago", seconds / 60),
        3600..=7199 => "an hour ago".to_owned(),
        _ => format!("{} hours ago", seconds / 3600),
    }
}

pub fn microphone(m: &Microphones) -> Check {
    let devices = match &m.listed {
        Err(p) => {
            return with_fix(
                check("microphone", Level::Bad, "Microphone", problem_text(p)),
                "Change",
                "page:dictation",
            )
        }
        Ok(d) => d,
    };
    if devices.is_empty() {
        return with_fix(
            check(
                "microphone",
                Level::Bad,
                "No microphone found",
                "Connect a microphone, or allow desktop apps to use it in Windows Settings › Privacy & security › Microphone.",
            ),
            "Check again",
            "refresh",
        );
    }
    let heard = m.voice_seconds_ago.map_or_else(
        || "no voice heard yet since Wren started".to_owned(),
        |s| format!("voice heard {}", ago(s)),
    );
    match &m.chosen {
        Some(id) => match devices.iter().find(|d| &d.id == id) {
            Some(d) => with_fix(
                check("microphone", Level::Ok, "Microphone", format!("{} · {heard}", d.name)),
                "Change",
                "page:dictation",
            ),
            None => with_fix(
                check(
                    "microphone",
                    Level::Bad,
                    "Your microphone is not connected",
                    "The microphone chosen in Wren is unplugged or turned off. Reconnect it, or choose another.",
                ),
                "Choose",
                "page:dictation",
            ),
        },
        None => {
            let name = devices
                .iter()
                .find(|d| d.is_default)
                .map_or("no default set in Windows", |d| d.name.as_str());
            with_fix(
                check("microphone", Level::Ok, "Microphone", format!("Windows default ({name}) · {heard}")),
                "Change",
                "page:dictation",
            )
        }
    }
}

pub fn speech(engine: &Engine, language: &str) -> Check {
    match engine {
        Engine::Loading => check(
            "speech",
            Level::Pending,
            "Speech engine",
            "Checking and loading the speech model…",
        ),
        Engine::Ready { model } => with_fix(
            check(
                "speech",
                Level::Ok,
                "Speech engine",
                format!(
                    "{model} · language: {} · on this device",
                    language_name(language)
                ),
            ),
            "Change",
            "page:prefs",
        ),
        Engine::Failed(p) => with_fix(
            check(
                "speech",
                Level::Bad,
                "Speech engine unavailable",
                problem_text(p),
            ),
            "Details",
            "page:prefs",
        ),
        Engine::NotBuilt => check(
            "speech",
            Level::Bad,
            "Speech engine not included",
            "This build of Wren was made without the speech engine, so it cannot dictate.",
        ),
    }
}

pub fn shortcut(status: Option<&Status>, key: ShortcutKey) -> Check {
    let Some(status) = status else {
        return check(
            "shortcut",
            Level::Pending,
            "Shortcut",
            format!("{} · starting…", key.label()),
        );
    };
    match &status.shortcut {
        ShortcutHealth::Unavailable(p) => with_fix(
            check(
                "shortcut",
                Level::Bad,
                "Shortcut not working",
                problem_text(p),
            ),
            "Change",
            "page:dictation",
        ),
        ShortcutHealth::Working if status.paused => with_fix(
            check(
                "shortcut",
                Level::Warn,
                "Shortcut paused",
                format!(
                    "{} works as a normal key until you resume.",
                    status.key.label()
                ),
            ),
            "Resume",
            "resume",
        ),
        ShortcutHealth::Working => with_fix(
            check(
                "shortcut",
                Level::Ok,
                "Shortcut",
                format!(
                    "{} · listening for the key in every app",
                    status.key.label()
                ),
            ),
            "Change",
            "page:dictation",
        ),
    }
}

pub fn insertion(state: Option<&Result<(), Problem>>) -> Check {
    match state {
        None => check("insertion", Level::Pending, "Text insertion", "Starting…"),
        Some(Ok(())) => check(
            "insertion",
            Level::Ok,
            "Text insertion",
            "Can read the focused field and paste. Password fields and apps running as administrator are refused.",
        ),
        Some(Err(p)) => check("insertion", Level::Bad, "Text insertion unavailable", problem_text(p)),
    }
}

pub fn startup(state: &Startup) -> Check {
    match state {
        Startup::On => check("startup", Level::Ok, "Starts with Windows", "Wren starts quietly in the tray when you sign in."),
        Startup::Off => with_fix(
            check("startup", Level::Warn, "Start with Windows is off", "Wren only works while it is running in the tray."),
            "Turn on",
            "startup_on",
        ),
        Startup::DisabledInWindows => with_fix(
            check(
                "startup",
                Level::Warn,
                "Start with Windows is blocked",
                "It was turned off in Task Manager or Windows Settings › Apps › Startup. Turn it back on there.",
            ),
            "Open Startup apps",
            "open_startup_settings",
        ),
        Startup::OtherCopy(path) => with_fix(
            check("startup", Level::Warn, "Another copy of Wren starts with Windows", format!("Windows starts {path}.")),
            "Use this copy",
            "startup_on",
        ),
        Startup::Unknown(reason) => check("startup", Level::Warn, "Start with Windows", format!("Could not be checked: {reason}")),
    }
}

pub fn command_line(state: &Integration) -> Check {
    let check = pipe_and_explorer(state);
    match &state.cli_on_path {
        Some((bin, false)) if check.level == Level::Ok => Check {
            level: Level::Warn,
            title: "wren-cli is not on your PATH".to_owned(),
            detail: format!(
                "{} Terminals cannot find wren-cli by name: run it as {bin}\\wren-cli.exe, or reinstall Wren to put it back on the PATH.",
                check.detail
            ),
            ..check
        },
        _ => check,
    }
}

fn pipe_and_explorer(state: &Integration) -> Check {
    const ID: &str = "command_line";
    match (&state.pipe, &state.explorer) {
        (None, _) => check(ID, Level::Pending, "Command line", "Starting."),
        (Some(Err(reason)), _) => check(
            ID,
            Level::Warn,
            "Command line unavailable",
            format!("wren-cli and “Transcribe with Wren” can't reach this copy of Wren ({reason}). Restart Wren."),
        ),
        (Some(Ok(())), Explorer::On) => check(
            ID,
            Level::Ok,
            "Command line and Explorer",
            "wren-cli can control Wren, and audio files have “Transcribe with Wren” in Explorer.",
        ),
        (Some(Ok(())), Explorer::Checking) => check(
            ID,
            Level::Ok,
            "Command line",
            "wren-cli can control Wren. Checking “Transcribe with Wren” in Explorer.",
        ),
        (Some(Ok(())), Explorer::OtherDataFolder) => check(
            ID,
            Level::Ok,
            "Command line",
            "wren-cli with the same --data-dir can control this copy. “Transcribe with Wren” in Explorer opens the copy that uses the usual data folder.",
        ),
        (Some(Ok(())), Explorer::Failed(reason)) => check(
            ID,
            Level::Warn,
            "“Transcribe with Wren” is missing from Explorer",
            format!("It could not be added ({reason}). wren-cli works. Restart Wren to try again."),
        ),
    }
}

pub fn history(state: &History) -> Check {
    match state {
        History::Ready { encrypted: true } => check(
            "history",
            Level::Ok,
            "History",
            "Kept on this PC, encrypted for your Windows account.",
        ),
        History::Ready { encrypted: false } => check(
            "history",
            Level::Ok,
            "History",
            "Kept on this PC, not encrypted.",
        ),
        History::Off => with_fix(
            check(
                "history",
                Level::Ok,
                "History is off",
                "Nothing is kept after inserting.",
            ),
            "Change",
            "page:prefs",
        ),
        History::Failed(p) => with_fix(
            check(
                "history",
                Level::Warn,
                "History unavailable",
                format!("{} Dictation still works.", problem_text(p)),
            ),
            "Details",
            "page:prefs",
        ),
    }
}

/// Every check, in the order Home lists them.
pub fn checks(inputs: &Inputs, key: ShortcutKey) -> Vec<Check> {
    vec![
        microphone(&inputs.microphones),
        speech(&inputs.engine, &inputs.language),
        shortcut(inputs.status.as_ref(), key),
        insertion(inputs.insertion.as_ref()),
        startup(&inputs.startup),
        history(&inputs.history),
        command_line(&inputs.integration),
    ]
}

/// The tray icon's badge.
pub fn badge(status: Option<&Status>, engine: &Engine) -> Badge {
    if matches!(engine, Engine::Failed(_) | Engine::NotBuilt) {
        return Badge::Problem;
    }
    let Some(status) = status else {
        return Badge::None;
    };
    if matches!(status.shortcut, ShortcutHealth::Unavailable(_)) {
        return Badge::Problem;
    }
    match status.state {
        State::Listening { .. } | State::Transcribing | State::Inserting => Badge::Recording,
        _ if status.paused => Badge::Paused,
        _ => Badge::None,
    }
}

/// One line for the tray tooltip and the app window's status, rebuilt on every status change
/// so it is never stale (R22).
pub fn summary(status: Option<&Status>, engine: &Engine) -> String {
    match engine {
        Engine::Failed(_) | Engine::NotBuilt => {
            return "Can't dictate: speech engine unavailable".to_owned()
        }
        Engine::Loading if status.is_none_or(|s| matches!(s.state, State::Idle)) => {
            return "Starting: loading the speech model".to_owned()
        }
        _ => {}
    }
    let Some(status) = status else {
        return "Starting".to_owned();
    };
    if let ShortcutHealth::Unavailable(_) = status.shortcut {
        return "Shortcut not working".to_owned();
    }
    let key = status.key.label();
    match &status.state {
        State::Idle if status.paused => format!("Paused · {key} works as a normal key"),
        State::Idle => format!("Ready · hold {key}"),
        State::Listening { locked: false } => "Listening".to_owned(),
        State::Listening { locked: true } => "Listening · locked".to_owned(),
        State::Transcribing => "Transcribing".to_owned(),
        State::Review { .. } => "Waiting for your review".to_owned(),
        State::Inserting => "Inserting".to_owned(),
        State::Inserted { app, .. } if app.is_empty() => "Inserted".to_owned(),
        State::Inserted { app, .. } => format!("Inserted into {app}"),
        State::Failed(Failure::NothingHeard) => "Didn't catch anything".to_owned(),
        State::Failed(Failure::Microphone(_)) => "Microphone unavailable".to_owned(),
        State::Failed(Failure::Recognition(_)) => "Couldn't transcribe".to_owned(),
        State::Failed(Failure::NotInserted { .. }) => "Couldn't paste · text kept".to_owned(),
    }
}

/// A short machine-readable name for the state, for the pages.
pub fn state_id(status: &Status) -> &'static str {
    match &status.state {
        State::Idle => "idle",
        State::Listening { locked: false } => "listening",
        State::Listening { locked: true } => "locked",
        State::Transcribing => "transcribing",
        State::Review { .. } => "review",
        State::Inserting => "inserting",
        State::Inserted { .. } => "inserted",
        State::Failed(Failure::NothingHeard) => "nothing_heard",
        State::Failed(Failure::Microphone(_)) => "no_microphone",
        State::Failed(Failure::Recognition(_)) => "recognition_failed",
        State::Failed(Failure::NotInserted { .. }) => "not_inserted",
    }
}

/// Languages people can choose, by BCP 47 primary tag, with their own names.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("es", "Español"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("tr", "Türkçe"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("sv", "Svenska"),
    ("da", "Dansk"),
    ("fi", "Suomi"),
    ("cs", "Čeština"),
    ("sk", "Slovenčina"),
    ("hu", "Magyar"),
    ("ro", "Română"),
    ("bg", "Български"),
    ("hr", "Hrvatski"),
    ("sl", "Slovenščina"),
    ("el", "Ελληνικά"),
    ("et", "Eesti"),
    ("lv", "Latviešu"),
    ("lt", "Lietuvių"),
    ("mt", "Malti"),
];

pub fn language_name(tag: &str) -> &str {
    let primary = tag.split(['-', '_']).next().unwrap_or(tag);
    LANGUAGES
        .iter()
        .find(|(t, _)| t.eq_ignore_ascii_case(primary))
        .map_or(tag, |(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem() -> Problem {
        Problem {
            code: "E_TEST",
            message: "It broke.".to_owned(),
            next_step: "Try again.",
        }
    }

    fn status(state: State, paused: bool) -> Status {
        Status {
            state,
            paused,
            key: ShortcutKey::RightCtrl,
            shortcut: ShortcutHealth::Working,
        }
    }

    fn mics(chosen: Option<&str>) -> Microphones {
        Microphones {
            listed: Ok(vec![
                Device {
                    id: "a".into(),
                    name: "Jabra Evolve2 65".into(),
                    is_default: true,
                },
                Device {
                    id: "b".into(),
                    name: "Microphone Array (Realtek)".into(),
                    is_default: false,
                },
            ]),
            chosen: chosen.map(str::to_owned),
            voice_seconds_ago: Some(150),
        }
    }

    #[test]
    fn microphone_reports_what_was_measured() {
        let c = microphone(&mics(None));
        assert_eq!(c.level, Level::Ok);
        assert_eq!(
            c.detail,
            "Windows default (Jabra Evolve2 65) · voice heard 2 minutes ago"
        );

        let c = microphone(&mics(Some("b")));
        assert!(c.detail.starts_with("Microphone Array (Realtek)"));

        let c = microphone(&mics(Some("gone")));
        assert_eq!(c.level, Level::Bad);

        let mut none = mics(None);
        none.listed = Ok(vec![]);
        assert_eq!(microphone(&none).level, Level::Bad);

        let mut quiet = mics(None);
        quiet.voice_seconds_ago = None;
        assert!(microphone(&quiet)
            .detail
            .ends_with("no voice heard yet since Wren started"));

        let mut failed = mics(None);
        failed.listed = Err(problem());
        assert_eq!(microphone(&failed).detail, "It broke. Try again.");
    }

    #[test]
    fn shortcut_follows_the_session() {
        assert_eq!(shortcut(None, ShortcutKey::CapsLock).level, Level::Pending);
        assert_eq!(
            shortcut(Some(&status(State::Idle, false)), ShortcutKey::RightCtrl).level,
            Level::Ok
        );
        let paused = shortcut(Some(&status(State::Idle, true)), ShortcutKey::RightCtrl);
        assert_eq!(paused.level, Level::Warn);
        assert_eq!(paused.fix.map(|f| f.action), Some("resume"));
        let mut broken = status(State::Idle, false);
        broken.shortcut = ShortcutHealth::Unavailable(problem());
        assert_eq!(
            shortcut(Some(&broken), ShortcutKey::RightCtrl).level,
            Level::Bad
        );
    }

    #[test]
    fn startup_offers_the_right_fix() {
        assert_eq!(startup(&Startup::On).fix, None);
        assert_eq!(
            startup(&Startup::Off).fix.map(|f| f.action),
            Some("startup_on")
        );
        assert_eq!(
            startup(&Startup::DisabledInWindows).fix.map(|f| f.action),
            Some("open_startup_settings")
        );
    }

    #[test]
    fn engine_and_history_states() {
        assert_eq!(speech(&Engine::Loading, "en").level, Level::Pending);
        assert_eq!(speech(&Engine::Failed(problem()), "en").level, Level::Bad);
        assert!(speech(
            &Engine::Ready {
                model: "Parakeet".into()
            },
            "de"
        )
        .detail
        .contains("Deutsch"));
        assert_eq!(history(&History::Failed(problem())).level, Level::Warn);
        assert_eq!(insertion(Some(&Err(problem()))).level, Level::Bad);
        assert_eq!(insertion(None).level, Level::Pending);
    }

    #[test]
    fn badge_and_summary_follow_the_state() {
        let ready = Engine::Ready { model: "m".into() };
        assert_eq!(
            badge(Some(&status(State::Idle, false)), &ready),
            Badge::None
        );
        assert_eq!(
            badge(
                Some(&status(State::Listening { locked: false }, false)),
                &ready
            ),
            Badge::Recording
        );
        assert_eq!(
            badge(Some(&status(State::Transcribing, true)), &ready),
            Badge::Recording
        );
        assert_eq!(
            badge(Some(&status(State::Idle, true)), &ready),
            Badge::Paused
        );
        assert_eq!(badge(None, &Engine::Failed(problem())), Badge::Problem);

        assert_eq!(
            summary(Some(&status(State::Idle, false)), &ready),
            "Ready · hold Right Ctrl"
        );
        assert_eq!(
            summary(Some(&status(State::Idle, true)), &ready),
            "Paused · Right Ctrl works as a normal key"
        );
        assert_eq!(
            summary(None, &Engine::Loading),
            "Starting: loading the speech model"
        );
        let inserted = State::Inserted {
            delivery: wren_insert::Delivery::Pasted,
            app: "Notepad".into(),
            words: 3,
        };
        assert_eq!(
            summary(Some(&status(inserted, false)), &ready),
            "Inserted into Notepad"
        );
        let failed = State::Failed(Failure::NotInserted {
            problem: problem(),
            text: "x".into(),
            app: String::new(),
            on_clipboard: true,
            saved: true,
        });
        assert_eq!(state_id(&status(failed, false)), "not_inserted");
    }

    #[test]
    fn language_names() {
        assert_eq!(language_name("en-GB"), "English");
        assert_eq!(language_name("tr"), "Türkçe");
        assert_eq!(language_name("xx"), "xx");
    }

    #[test]
    fn command_line_warns_when_the_installed_cli_is_off_the_path() {
        let mut integration = Integration {
            pipe: Some(Ok(())),
            explorer: Explorer::On,
            cli_on_path: None,
        };
        assert_eq!(command_line(&integration).level, Level::Ok);
        integration.cli_on_path = Some((r"C:\Wren\bin".to_owned(), true));
        assert_eq!(command_line(&integration).level, Level::Ok);
        integration.cli_on_path = Some((r"C:\Wren\bin".to_owned(), false));
        let check = command_line(&integration);
        assert_eq!(check.level, Level::Warn);
        assert!(
            check.detail.contains(r"C:\Wren\bin\wren-cli.exe"),
            "{}",
            check.detail
        );
        // A worse problem is not hidden behind the PATH warning.
        integration.pipe = Some(Err("no pipe".to_owned()));
        assert!(command_line(&integration).title.contains("unavailable"));
    }
}
