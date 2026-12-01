//! Settings and vocabulary: one hand-readable JSON file, replaced atomically, with one backup.
//!
//! Loading never fails because of what the file contains (findings R11 and R19):
//!
//! - a file that is not valid JSON is moved aside, untouched, and defaults are used;
//! - a value of the wrong type or an unknown choice falls back to its default, on its own;
//! - a number outside its range is moved into the range;
//! - settings this version does not know are dropped.
//!
//! Each of those is reported once as a [`LoadNotice`], and the cleaned file is written back
//! so the notice does not come back on the next start.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use wren_core::{ShortcutKey, TranscriptSegment, WrenError};
use wren_formatter::{Category, FormatOptions, PolishLevel, Tone, Vocabulary};

use crate::files::{atomic_write, backup_path, quarantine, read_limited, Backup, MAX_JSON_BYTES};

/// Version of the settings file layout written by this build.
pub const SETTINGS_VERSION: u32 = 1;

/// Shortest and longest silence, in milliseconds, that can end a locked session.
pub const SILENCE_STOP_RANGE_MS: (u32, u32) = (200, 30_000);
/// Shortest and longest session, in seconds. Ten minutes is the capture limit.
pub const MAX_SESSION_RANGE_SECONDS: (u32, u32) = (10, 600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Follow Windows, including high contrast.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutMode {
    /// Speak while the key is down.
    Hold,
    /// Hold, or double-tap to keep listening and tap once to finish.
    #[default]
    HoldAndLock,
    /// Tap to start, tap to stop.
    TapToggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndicatorPosition {
    #[default]
    TopEdge,
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndicatorSize {
    Compact,
    #[default]
    Regular,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsertMode {
    /// Paste at the cursor.
    #[default]
    Paste,
    /// Put the text on the clipboard and leave pasting to the user.
    CopyOnly,
}

/// How long audio recordings are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioRetention {
    Hours24,
    #[default]
    Days7,
    Days30,
    /// Keep the newest 50 recordings.
    Latest50,
    /// Keep until the user deletes them.
    Keep,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub start_at_sign_in: bool,
    pub theme: Theme,
    /// First-run setup has been finished.
    pub setup_completed: bool,
    /// Ask GitHub once a day whether a newer Wren is out. Off by default: Wren makes no
    /// network request unless the person asks for one (Settings › Check for updates) or turns
    /// this on. A policy value can turn update checks off altogether (wren-app `updates.rs`).
    pub check_for_updates: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dictation {
    /// The dictation key. The same enum the keyboard hook uses (finding R3).
    pub shortcut_key: ShortcutKey,
    pub shortcut_mode: ShortcutMode,
    /// Windows audio endpoint ID. `None` follows the Windows default device.
    pub microphone: Option<String>,
    pub sound_cues: bool,
    pub indicator_position: IndicatorPosition,
    pub indicator_size: IndicatorSize,
    pub review_before_insert: bool,
    pub insert_mode: InsertMode,
    pub restore_clipboard: bool,
    /// Silence that ends a locked or tap-to-toggle session. `None` never stops on silence.
    pub silence_stop_ms: Option<u32>,
    /// Recording stops and is transcribed when a session reaches this length.
    pub max_session_seconds: u32,
}

impl Default for Dictation {
    fn default() -> Self {
        Self {
            shortcut_key: ShortcutKey::default(),
            shortcut_mode: ShortcutMode::default(),
            microphone: None,
            sound_cues: true,
            indicator_position: IndicatorPosition::default(),
            indicator_size: IndicatorSize::default(),
            review_before_insert: false,
            insert_mode: InsertMode::default(),
            restore_clipboard: true,
            silence_stop_ms: Some(2_000),
            max_session_seconds: 180,
        }
    }
}

/// Formatting style for one app, matched by its process name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppRule {
    /// Executable name, for example `slack.exe`. Compared without regard to case.
    pub process: String,
    /// Name shown in the rules table.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub category: Category,
    #[serde(default)]
    pub tone: Tone,
    #[serde(default)]
    pub lowercase_start: bool,
    #[serde(default)]
    pub drop_trailing_period: bool,
}

impl AppRule {
    fn new(process: &str, name: &str, category: Category, tone: Tone) -> Self {
        Self {
            process: process.to_owned(),
            name: name.to_owned(),
            category,
            tone,
            lowercase_start: false,
            drop_trailing_period: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Formatting {
    pub polish: PolishLevel,
    pub default_tone: Tone,
    pub spoken_punctuation: bool,
    pub self_corrections: bool,
    pub developer_terms: bool,
    pub selection_commands: bool,
    /// Correct near misses of dictionary terms. Off unless the user turns it on.
    pub fuzzy_terms: bool,
    /// Read the focused field (never a password field) to choose a style.
    pub use_context: bool,
    /// Offer to remember spellings the user fixes after inserting.
    pub learn_from_corrections: bool,
    pub app_rules: Vec<AppRule>,
}

impl Default for Formatting {
    fn default() -> Self {
        let exact =
            |process, name| AppRule::new(process, name, Category::ExactWords, Tone::Neutral);
        Self {
            polish: PolishLevel::Clean,
            default_tone: Tone::Auto,
            spoken_punctuation: true,
            self_corrections: true,
            developer_terms: true,
            selection_commands: true,
            fuzzy_terms: false,
            use_context: true,
            learn_from_corrections: true,
            app_rules: vec![
                exact("WindowsTerminal.exe", "Windows Terminal"),
                exact("Code.exe", "VS Code"),
                exact("Cursor.exe", "Cursor"),
                AppRule {
                    drop_trailing_period: true,
                    ..AppRule::new("slack.exe", "Slack", Category::ChatMessage, Tone::Casual)
                },
                AppRule::new(
                    "OUTLOOK.EXE",
                    "Outlook",
                    Category::Email,
                    Tone::Professional,
                ),
            ],
        }
    }
}

impl Formatting {
    /// The rule for an app, by process name.
    pub fn rule_for(&self, process: &str) -> Option<&AppRule> {
        let wanted = process.trim();
        self.app_rules
            .iter()
            .find(|rule| rule.process.eq_ignore_ascii_case(wanted))
    }

    /// Formatter options for a dictation into `process`, in spoken `language`. With no rule
    /// for the app, or no app, the defaults apply.
    pub fn options_for(&self, process: Option<&str>, language: &str) -> FormatOptions {
        let rule = process.and_then(|process| self.rule_for(process));
        FormatOptions {
            polish: self.polish,
            category: rule.map_or(Category::StandardProse, |rule| rule.category),
            tone: rule
                .map(|rule| rule.tone)
                .filter(|tone| *tone != Tone::Auto)
                .unwrap_or(self.default_tone),
            language: language.to_owned(),
            spoken_punctuation: self.spoken_punctuation,
            self_corrections: self.self_corrections,
            developer_terms: self.developer_terms,
            selection_commands: self.selection_commands,
            fuzzy_terms: self.fuzzy_terms,
            lowercase_start: rule.is_some_and(|rule| rule.lowercase_start),
            drop_trailing_period: rule.is_some_and(|rule| rule.drop_trailing_period),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Speech {
    /// Spoken language as a BCP 47 tag.
    pub language: String,
    /// Speech model to use. `None` is the model bundled with Wren.
    pub model: Option<String>,
}

impl Default for Speech {
    fn default() -> Self {
        Self {
            language: "en".to_owned(),
            model: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Privacy {
    /// Keep the text of dictations. Off keeps nothing after inserting.
    pub keep_history: bool,
    /// Keep the audio of dictations so they can be replayed.
    pub keep_audio: bool,
    pub audio_retention: AudioRetention,
    /// Encrypt history text and recordings for this Windows account.
    pub encrypt: bool,
}

impl Default for Privacy {
    fn default() -> Self {
        Self {
            keep_history: true,
            keep_audio: false,
            audio_retention: AudioRetention::default(),
            encrypt: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub general: General,
    pub dictation: Dictation,
    pub formatting: Formatting,
    pub speech: Speech,
    pub privacy: Privacy,
}

/// Everything in the settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub vocabulary: Vocabulary,
}

fn clamp_into(value: &mut u32, (low, high): (u32, u32), field: &str, adjusted: &mut Vec<String>) {
    let clamped = (*value).clamp(low, high);
    if clamped != *value {
        *value = clamped;
        adjusted.push(field.to_owned());
    }
}

/// Most entries in each vocabulary list (terms, replacements, snippets). Far more than a
/// person keeps; it bounds what an imported file can add.
pub const MAX_VOCABULARY_ENTRIES: usize = 5_000;
/// Longest term, "heard" phrase or snippet trigger, in characters.
pub const MAX_VOCABULARY_KEY_CHARS: usize = 200;
/// Longest replacement or snippet text, in characters.
pub const MAX_VOCABULARY_VALUE_CHARS: usize = 20_000;
/// Most text in the whole vocabulary, in bytes. Keeps the settings file well under the size
/// at which loading treats it as damaged ([`MAX_JSON_BYTES`]), whatever is imported.
pub const MAX_VOCABULARY_BYTES: usize = 2 * 1024 * 1024;

/// Keeps the first of each key (compared without case), trims, and drops blanks and keys
/// longer than [`MAX_VOCABULARY_KEY_CHARS`].
fn dedupe<T>(items: &mut Vec<T>, key: impl Fn(&mut T) -> &mut String) -> bool {
    let before = items.len();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut trimmed = false;
    items.retain_mut(|item| {
        let text = key(item);
        if text.trim().len() != text.len() {
            *text = text.trim().to_owned();
            trimmed = true;
        }
        if text.chars().count() > MAX_VOCABULARY_KEY_CHARS {
            return false;
        }
        let folded = text.to_lowercase();
        !folded.is_empty() && seen.insert(folded)
    });
    trimmed || items.len() != before
}

/// Applies the vocabulary limits: over-long texts and entries past the limits are dropped
/// (the first entries are the ones kept). Returns whether anything was dropped.
fn limit_vocabulary(vocabulary: &mut Vocabulary) -> bool {
    let before = (
        vocabulary.terms.len(),
        vocabulary.replacements.len(),
        vocabulary.snippets.len(),
    );
    let fits = |text: &str| text.chars().count() <= MAX_VOCABULARY_VALUE_CHARS;
    vocabulary.replacements.retain(|r| fits(&r.written));
    vocabulary.snippets.retain(|s| fits(&s.expansion));
    vocabulary.terms.truncate(MAX_VOCABULARY_ENTRIES);
    vocabulary.replacements.truncate(MAX_VOCABULARY_ENTRIES);
    vocabulary.snippets.truncate(MAX_VOCABULARY_ENTRIES);
    let mut left = MAX_VOCABULARY_BYTES;
    let mut take = |bytes: usize| match left.checked_sub(bytes) {
        Some(rest) => {
            left = rest;
            true
        }
        None => false,
    };
    vocabulary.terms.retain(|t| take(t.text.len()));
    vocabulary
        .replacements
        .retain(|r| take(r.heard.len() + r.written.len()));
    vocabulary
        .snippets
        .retain(|s| take(s.trigger.len() + s.expansion.len()));
    before
        != (
            vocabulary.terms.len(),
            vocabulary.replacements.len(),
            vocabulary.snippets.len(),
        )
}

impl Config {
    /// Formats the segments of a file transcript in place, as both the app and the CLI do:
    /// the default rules (no app) for `language`, with the person's vocabulary. A segment
    /// the formatter would empty keeps the engine's text.
    pub fn format_segments(&self, segments: &mut [TranscriptSegment], language: &str) {
        let options = self.settings.formatting.options_for(None, language);
        for segment in segments {
            let formatted = wren_formatter::format(
                &wren_formatter::FormatInput::new(&segment.raw_text),
                &options,
                &self.vocabulary,
            );
            if !formatted.text.trim().is_empty() {
                segment.text = formatted.text;
            }
        }
    }

    /// Brings every value into its allowed range and removes blank and duplicate list
    /// entries. Returns the names of the fields that changed.
    pub fn normalize(&mut self) -> Vec<String> {
        let mut adjusted = Vec::new();
        let dictation = &mut self.settings.dictation;
        if let Some(silence) = &mut dictation.silence_stop_ms {
            clamp_into(
                silence,
                SILENCE_STOP_RANGE_MS,
                "dictation.silence_stop_ms",
                &mut adjusted,
            );
        }
        clamp_into(
            &mut dictation.max_session_seconds,
            MAX_SESSION_RANGE_SECONDS,
            "dictation.max_session_seconds",
            &mut adjusted,
        );
        if dictation
            .microphone
            .as_deref()
            .is_some_and(|id| id.trim().is_empty())
        {
            dictation.microphone = None;
            adjusted.push("dictation.microphone".to_owned());
        }

        let speech = &mut self.settings.speech;
        let language = speech.language.trim().to_owned();
        let valid_tag = !language.is_empty()
            && language.len() <= 35
            && language
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !valid_tag {
            speech.language = Speech::default().language;
            adjusted.push("speech.language".to_owned());
        } else if language.len() != speech.language.len() {
            speech.language = language;
        }
        if speech
            .model
            .as_deref()
            .is_some_and(|model| model.trim().is_empty())
        {
            speech.model = None;
            adjusted.push("speech.model".to_owned());
        }

        let rules = &mut self.settings.formatting.app_rules;
        if dedupe(rules, |rule| &mut rule.process) {
            adjusted.push("formatting.app_rules".to_owned());
        }
        for rule in rules.iter_mut().filter(|rule| rule.name.trim().is_empty()) {
            rule.name = rule.process.clone();
        }

        let vocabulary = &mut self.vocabulary;
        if dedupe(&mut vocabulary.terms, |term| &mut term.text) {
            adjusted.push("vocabulary.terms".to_owned());
        }
        if dedupe(&mut vocabulary.replacements, |replacement| {
            &mut replacement.heard
        }) {
            adjusted.push("vocabulary.replacements".to_owned());
        }
        if dedupe(&mut vocabulary.snippets, |snippet| &mut snippet.trigger) {
            adjusted.push("vocabulary.snippets".to_owned());
        }
        if limit_vocabulary(vocabulary) {
            adjusted.push("vocabulary (limits)".to_owned());
        }
        adjusted
    }
}

/// Something the user should be told once about how their settings were loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadNotice {
    /// The file could not be read as settings. It was kept, unchanged, at `kept_at`, and
    /// defaults are in use. `backup_available` says whether [`SettingsFile::restore_backup`]
    /// has something to restore.
    Damaged {
        kept_at: PathBuf,
        backup_available: bool,
    },
    /// These values were not valid and were replaced by their defaults.
    Reset { fields: Vec<String> },
    /// These values were outside their allowed range and were moved into it.
    Adjusted { fields: Vec<String> },
    /// These settings are not used by this version and were dropped.
    Dropped { keys: Vec<String> },
}

/// The result of loading settings: always usable, with anything worth telling the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub config: Config,
    pub notices: Vec<LoadNotice>,
}

/// The settings file on disk.
#[derive(Debug, Clone)]
pub struct SettingsFile {
    path: PathBuf,
}

/// The file as written: the layout version, then the configuration.
#[derive(Serialize)]
struct OnDisk<'a> {
    version: u32,
    settings: &'a Settings,
    vocabulary: &'a Vocabulary,
}

/// The file's bytes without a leading UTF-8 byte-order mark. Some editors and Windows
/// PowerShell's `Set-Content -Encoding utf8` put one at the start of a file; a settings file
/// edited by hand must not be thrown away as damaged over three invisible bytes.
fn without_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

fn io_error(context: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> WrenError {
    let path = path.to_path_buf();
    move |source| WrenError::Io {
        context,
        path,
        source,
    }
}

impl SettingsFile {
    /// The settings file inside a data folder.
    pub fn in_dir(data_dir: &Path) -> Self {
        Self::at(data_dir.join("settings.json"))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn backup_path(&self) -> PathBuf {
        backup_path(&self.path)
    }

    /// Loads the settings. See the module documentation for what happens to a damaged file.
    ///
    /// The only errors are a file that exists but cannot be opened (for example no
    /// permission) and a file from a newer version of Wren; neither is touched.
    pub fn load(&self) -> Result<Loaded, WrenError> {
        self.load_at(SystemTime::now())
    }

    /// As [`SettingsFile::load`], with the time used to name a damaged file (for tests).
    pub fn load_at(&self, now: SystemTime) -> Result<Loaded, WrenError> {
        let bytes = match read_limited(&self.path, MAX_JSON_BYTES) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Loaded {
                    config: Config::default(),
                    notices: Vec::new(),
                });
            }
            // Too large to be a settings file: damaged, not unreadable.
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                return Ok(self.damaged(now));
            }
            Err(error) => return Err(io_error("read settings", &self.path)(error)),
        };

        let root = match serde_json::from_slice::<Value>(without_bom(&bytes)) {
            Ok(Value::Object(root)) => root,
            _ => return Ok(self.damaged(now)),
        };
        self.refuse_newer(&root)?;

        let (mut config, mut notices) = lenient(&root);
        let adjusted = config.normalize();
        if !adjusted.is_empty() {
            notices.push(LoadNotice::Adjusted { fields: adjusted });
        }
        if !notices.is_empty() {
            // Write the cleaned file once so the notices do not repeat. The file as it was
            // becomes the backup. If this fails the settings still work; it is retried on
            // the next load.
            if let Err(error) = self.save(&config) {
                tracing::warn!(code = error.code(), "could not rewrite cleaned settings");
            }
        }
        Ok(Loaded { config, notices })
    }

    /// Reads the settings without changing anything on disk, for other programs (the CLI)
    /// while the app may be running: a damaged file gives defaults but is not moved, and
    /// cleaned values are not written back. Notices are not returned; the app reports them.
    pub fn read_only(&self) -> Result<Config, WrenError> {
        let bytes = match read_limited(&self.path, MAX_JSON_BYTES) {
            Ok(bytes) => bytes,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData
                ) =>
            {
                return Ok(Config::default());
            }
            Err(error) => return Err(io_error("read settings", &self.path)(error)),
        };
        let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(without_bom(&bytes)) else {
            return Ok(Config::default());
        };
        self.refuse_newer(&root)?;
        let (mut config, _) = lenient(&root);
        config.normalize();
        Ok(config)
    }

    fn refuse_newer(&self, root: &Map<String, Value>) -> Result<(), WrenError> {
        match root.get("version").and_then(Value::as_u64) {
            Some(found) if found > u64::from(SETTINGS_VERSION) => Err(WrenError::NewerData {
                path: self.path.clone(),
                found: u32::try_from(found).unwrap_or(u32::MAX),
                supported: SETTINGS_VERSION,
            }),
            _ => Ok(()),
        }
    }

    /// Moves the damaged file aside and returns defaults with a notice.
    fn damaged(&self, now: SystemTime) -> Loaded {
        let kept_at = match quarantine(&self.path, now) {
            Ok(kept_at) => kept_at,
            Err(error) => {
                // It could not be moved. It is still preserved: the next save turns it into
                // the backup instead of overwriting it.
                tracing::warn!(kind = ?error.kind(), "could not move damaged settings aside");
                self.path.clone()
            }
        };
        Loaded {
            config: Config::default(),
            notices: vec![LoadNotice::Damaged {
                kept_at,
                backup_available: self.backup_path().is_file(),
            }],
        }
    }

    /// Saves the settings: normalised, written to a temporary file, then swapped in. The file
    /// being replaced is kept as the backup.
    pub fn save(&self, config: &Config) -> Result<(), WrenError> {
        // Never write over settings saved by a newer version.
        if let Ok(bytes) = read_limited(&self.path, MAX_JSON_BYTES) {
            if let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(without_bom(&bytes)) {
                self.refuse_newer(&root)?;
            }
        }
        let mut config = config.clone();
        config.normalize();
        let bytes = encode(&config).map_err(io_error("encode settings", &self.path))?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(io_error("create data folder", parent))?;
        }
        atomic_write(&self.path, &bytes, Backup::Keep)
            .map_err(io_error("write settings", &self.path))
    }

    /// Puts the backup back as the current settings and loads it. The backup itself is kept.
    /// Fails, changing nothing, if there is no backup or it is not readable as settings.
    pub fn restore_backup(&self) -> Result<Loaded, WrenError> {
        let backup = self.backup_path();
        let bytes = read_limited(&backup, MAX_JSON_BYTES)
            .map_err(io_error("read settings backup", &backup))?;
        match serde_json::from_slice::<Value>(without_bom(&bytes)) {
            Ok(Value::Object(root)) => self.refuse_newer(&root)?,
            _ => {
                return Err(WrenError::Io {
                    context: "read settings backup",
                    path: backup,
                    source: std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "the backup is not a settings file",
                    ),
                });
            }
        }
        atomic_write(&self.path, &bytes, Backup::None)
            .map_err(io_error("restore settings", &self.path))?;
        self.load()
    }

    /// Replaces the settings with defaults. The current file becomes the backup.
    pub fn reset(&self) -> Result<Config, WrenError> {
        let config = Config::default();
        self.save(&config)?;
        Ok(config)
    }
}

fn encode(config: &Config) -> std::io::Result<Vec<u8>> {
    let on_disk = OnDisk {
        version: SETTINGS_VERSION,
        settings: &config.settings,
        vocabulary: &config.vocabulary,
    };
    let mut bytes = serde_json::to_vec_pretty(&on_disk).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Reads a configuration out of a JSON object, keeping every value that is valid and
/// falling back to the default, value by value, for the rest.
fn lenient(root: &Map<String, Value>) -> (Config, Vec<LoadNotice>) {
    let defaults = serde_json::to_value(Config::default()).unwrap_or(Value::Null);
    let mut merged = defaults.clone();
    let mut reset = Vec::new();
    let mut dropped = Vec::new();

    for (key, value) in root {
        if key != "version" && defaults.get(key).is_none() {
            dropped.push(key.clone());
        } else if key == "version" && !value.is_u64() {
            reset.push("version".to_owned());
        }
    }
    if let Some(sections) = defaults.as_object() {
        for (section, default) in sections {
            if let Some(loaded) = root.get(section) {
                merge(
                    &mut merged,
                    &[section.as_str()],
                    default,
                    loaded,
                    &mut reset,
                    &mut dropped,
                );
            }
        }
    }

    let config = serde_json::from_value(merged).unwrap_or_default();
    let mut notices = Vec::new();
    if !reset.is_empty() {
        notices.push(LoadNotice::Reset { fields: reset });
    }
    if !dropped.is_empty() {
        notices.push(LoadNotice::Dropped { keys: dropped });
    }
    (config, notices)
}

fn pointer(path: &[&str]) -> String {
    path.iter().map(|part| format!("/{part}")).collect()
}

/// True if the configuration still parses with `candidate` in place at `path`.
fn accepts(tree: &Value, path: &[&str], candidate: &Value) -> bool {
    let mut trial = tree.clone();
    match trial.pointer_mut(&pointer(path)) {
        Some(slot) => *slot = candidate.clone(),
        None => return false,
    }
    serde_json::from_value::<Config>(trial).is_ok()
}

fn merge(
    tree: &mut Value,
    path: &[&str],
    default: &Value,
    loaded: &Value,
    reset: &mut Vec<String>,
    dropped: &mut Vec<String>,
) {
    let name = path.join(".");
    match (default, loaded) {
        (Value::Object(default_fields), Value::Object(loaded_fields)) => {
            for key in loaded_fields
                .keys()
                .filter(|key| !default_fields.contains_key(*key))
            {
                dropped.push(format!("{name}.{key}"));
            }
            for (key, default_value) in default_fields {
                if let Some(loaded_value) = loaded_fields.get(key) {
                    let mut deeper = path.to_vec();
                    deeper.push(key);
                    merge(tree, &deeper, default_value, loaded_value, reset, dropped);
                }
            }
        }
        (Value::Array(_), Value::Array(items)) => {
            // Keep each entry that is valid on its own.
            let kept: Vec<Value> = items
                .iter()
                .filter(|item| accepts(tree, path, &Value::Array(vec![(*item).clone()])))
                .cloned()
                .collect();
            if kept.len() != items.len() {
                reset.push(name);
            }
            if let Some(slot) = tree.pointer_mut(&pointer(path)) {
                *slot = Value::Array(kept);
            }
        }
        (Value::Object(_) | Value::Array(_), _) => reset.push(name),
        _ => {
            if accepts(tree, path, loaded) {
                if let Some(slot) = tree.pointer_mut(&pointer(path)) {
                    *slot = loaded.clone();
                }
            } else {
                reset.push(name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, UNIX_EPOCH};

    use wren_formatter::{Replacement, Snippet, Term};

    use super::*;

    fn file() -> (tempfile::TempDir, SettingsFile) {
        let dir = tempfile::tempdir().expect("tempdir");
        let settings = SettingsFile::in_dir(dir.path());
        (dir, settings)
    }

    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000)
    }

    #[test]
    fn read_only_never_touches_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let settings = SettingsFile::in_dir(dir.path());
        assert!(settings.read_only().is_ok());
        assert!(!settings.path().exists());
        // Damaged: defaults, and the file stays where it is, unchanged.
        fs::write(settings.path(), "{broken").expect("write");
        assert!(settings.read_only().is_ok());
        assert_eq!(
            fs::read_to_string(settings.path()).expect("read"),
            "{broken"
        );
        // Values needing cleaning are cleaned in memory only.
        let odd = r#"{"version":1,"unknown_key":true}"#;
        fs::write(settings.path(), odd).expect("write");
        assert!(settings.read_only().is_ok());
        assert_eq!(fs::read_to_string(settings.path()).expect("read"), odd);
        assert_eq!(fs::read_dir(dir.path()).expect("list").count(), 1);
        // Newer data is still refused.
        fs::write(settings.path(), r#"{"version":999}"#).expect("write");
        assert!(matches!(
            settings.read_only(),
            Err(WrenError::NewerData { .. })
        ));
    }

    #[test]
    fn missing_file_gives_defaults_and_writes_nothing() {
        let (dir, settings) = file();
        let loaded = settings.load().expect("load");
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.notices.is_empty());
        assert_eq!(fs::read_dir(dir.path()).expect("list").count(), 0);
    }

    #[test]
    fn defaults_carry_no_invented_vocabulary() {
        let config = Config::default();
        assert!(config.vocabulary.terms.is_empty());
        assert!(config.vocabulary.replacements.is_empty());
        assert!(config.vocabulary.snippets.is_empty());
        assert!(!config.settings.privacy.keep_audio, "audio is opt-in");
        assert!(
            !config.settings.formatting.fuzzy_terms,
            "fuzzy correction is opt-in"
        );
        assert_eq!(
            config.settings.dictation.shortcut_key,
            ShortcutKey::RightCtrl
        );
        assert_eq!(config.settings.dictation.microphone, None);
    }

    #[test]
    fn round_trip_with_backup() {
        let (_dir, settings) = file();
        let mut config = Config::default();
        config.settings.speech.language = "en".to_owned();
        settings.save(&config).expect("save");
        config.settings.speech.language = "de-DE".to_owned();
        config.settings.dictation.silence_stop_ms = None;
        config.vocabulary.terms.push(Term::new("Supabase"));
        config
            .vocabulary
            .replacements
            .push(Replacement::new("super base", "$1 Supabase"));
        config
            .vocabulary
            .snippets
            .push(Snippet::new("sign off", "Thanks,\nSam"));
        settings.save(&config).expect("save again");

        let loaded = settings.load().expect("load");
        assert_eq!(loaded.config, config);
        assert!(loaded.notices.is_empty());
        let backup = fs::read_to_string(settings.backup_path()).expect("backup");
        assert!(backup.contains("\"language\": \"en\""));
        let text = fs::read_to_string(settings.path()).expect("read");
        assert!(
            text.starts_with("{\n  \"version\": 1,"),
            "hand-readable: {text}"
        );
    }

    #[test]
    fn a_byte_order_mark_is_not_damage() {
        // Saved by hand from an editor (or PowerShell) that starts UTF-8 files with a mark.
        let (_dir, settings) = file();
        let text = "\u{feff}{ \"settings\": { \"general\": { \"theme\": \"dark\" } } }";
        fs::write(settings.path(), text).expect("write");
        let loaded = settings.load().expect("load");
        assert_eq!(loaded.config.settings.general.theme, Theme::Dark);
        assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
        assert_eq!(
            settings.read_only().expect("read").settings.general.theme,
            Theme::Dark
        );
        // Saving writes it back without the mark.
        settings.save(&loaded.config).expect("save");
        assert!(!fs::read(settings.path())
            .expect("read")
            .starts_with(b"\xEF\xBB\xBF"));
    }

    #[test]
    fn damaged_file_is_kept_and_defaults_are_used() {
        let (_dir, settings) = file();
        settings.save(&Config::default()).expect("save");
        let mut good = Config::default();
        good.settings.general.theme = Theme::Dark;
        settings.save(&good).expect("save");
        fs::write(settings.path(), "{broken").expect("corrupt");

        let loaded = settings.load_at(now()).expect("load must not fail");
        assert_eq!(loaded.config, Config::default());
        let [LoadNotice::Damaged {
            kept_at,
            backup_available,
        }] = loaded.notices.as_slice()
        else {
            panic!("expected one damaged notice, got {:?}", loaded.notices);
        };
        assert!(*backup_available);
        assert_eq!(fs::read_to_string(kept_at).expect("kept"), "{broken");
        assert!(
            !settings.path().exists(),
            "the damaged file was moved, not left to be overwritten"
        );

        // Saving afterwards does not disturb the kept file.
        settings
            .save(&Config::default())
            .expect("save after damage");
        assert_eq!(fs::read_to_string(kept_at).expect("kept"), "{broken");
    }

    #[test]
    fn other_shapes_of_damage_are_also_kept() {
        for content in [
            "",
            "null",
            "[1,2]",
            "\"text\"",
            "\u{0}\u{0}\u{0}",
            "{\"a\":",
        ] {
            let (_dir, settings) = file();
            fs::write(settings.path(), content).expect("write");
            let loaded = settings.load_at(now()).expect("load");
            assert_eq!(loaded.config, Config::default(), "{content:?}");
            assert!(
                matches!(
                    loaded.notices.as_slice(),
                    [LoadNotice::Damaged {
                        backup_available: false,
                        ..
                    }]
                ),
                "{content:?}: {:?}",
                loaded.notices
            );
        }
    }

    #[test]
    fn restore_backup_brings_back_the_last_good_settings() {
        let (_dir, settings) = file();
        let mut good = Config::default();
        good.settings.general.theme = Theme::Dark;
        settings.save(&good).expect("save");
        good.settings.general.theme = Theme::Light;
        settings.save(&good).expect("save");
        fs::write(settings.path(), "garbage").expect("corrupt");
        settings.load_at(now()).expect("load");

        let restored = settings.restore_backup().expect("restore");
        assert_eq!(restored.config.settings.general.theme, Theme::Dark);
        assert!(settings.backup_path().is_file(), "the backup is kept");
        assert_eq!(
            settings.load().expect("load").config.settings.general.theme,
            Theme::Dark
        );
    }

    #[test]
    fn restore_without_a_usable_backup_changes_nothing() {
        let (_dir, settings) = file();
        assert!(settings.restore_backup().is_err());
        settings.save(&Config::default()).expect("save");
        fs::write(settings.backup_path(), "not json").expect("write");
        let before = fs::read(settings.path()).expect("read");
        let error = settings.restore_backup().expect_err("bad backup");
        assert_eq!(error.code(), "io");
        assert_eq!(fs::read(settings.path()).expect("read"), before);
    }

    #[test]
    fn out_of_range_values_are_clamped_not_rejected() {
        let (_dir, settings) = file();
        fs::write(
            settings.path(),
            r#"{"version":1,"settings":{"dictation":{"silence_stop_ms":5,"max_session_seconds":99999},
                "speech":{"language":"not a tag!"}}}"#,
        )
        .expect("write");
        let loaded = settings.load().expect("load");
        let dictation = &loaded.config.settings.dictation;
        assert_eq!(dictation.silence_stop_ms, Some(200));
        assert_eq!(dictation.max_session_seconds, 600);
        assert_eq!(loaded.config.settings.speech.language, "en");
        let [LoadNotice::Adjusted { fields }] = loaded.notices.as_slice() else {
            panic!("expected one adjusted notice, got {:?}", loaded.notices);
        };
        assert_eq!(fields.len(), 3, "{fields:?}");
        // The cleaned file was written, so the next load is quiet.
        assert!(settings.load().expect("load").notices.is_empty());
    }

    #[test]
    fn shortcut_keys_load_by_id_and_unknown_names_reset_to_right_ctrl() {
        // Finding R3: legacy settings stored "F23 (Copilot)", which matched no key.
        let (_dir, settings) = file();
        for (stored, expected) in [
            ("\"f23\"", ShortcutKey::F23),
            ("\"caps_lock\"", ShortcutKey::CapsLock),
            ("\"F23 (Copilot)\"", ShortcutKey::RightCtrl),
            ("\"  \"", ShortcutKey::RightCtrl),
            ("7", ShortcutKey::RightCtrl),
        ] {
            fs::write(
                settings.path(),
                format!(
                    r#"{{"version":1,"settings":{{"dictation":{{"shortcut_key":{stored}}}}}}}"#
                ),
            )
            .expect("write");
            let loaded = settings.load().expect("load");
            assert_eq!(
                loaded.config.settings.dictation.shortcut_key, expected,
                "{stored}"
            );
        }
    }

    #[test]
    fn invalid_values_fall_back_one_by_one() {
        let (_dir, settings) = file();
        fs::write(
            settings.path(),
            r#"{"version":1,"settings":{
                "general":{"theme":"neon","start_at_sign_in":true},
                "dictation":{"indicator_size":999,"sound_cues":"yes","max_session_seconds":-4,"review_before_insert":true,"microphone":"{0.0.1}.{abc}"},
                "formatting":"everything",
                "privacy":{"audio_retention":"forever","keep_audio":true},
                "speech":null},
               "vocabulary":{"terms":[{"text":"Wren"},{"nope":1},"bare",{"text":"Parakeet"}],"snippets":{}}}"#,
        )
        .expect("write");
        let loaded = settings.load().expect("load");
        let config = &loaded.config;
        // Valid neighbours of invalid values are kept.
        assert!(config.settings.general.start_at_sign_in);
        assert!(config.settings.dictation.review_before_insert);
        assert_eq!(
            config.settings.dictation.microphone.as_deref(),
            Some("{0.0.1}.{abc}")
        );
        assert!(config.settings.privacy.keep_audio);
        let terms: Vec<_> = config
            .vocabulary
            .terms
            .iter()
            .map(|t| t.text.as_str())
            .collect();
        assert_eq!(terms, ["Wren", "Parakeet"]);
        // Invalid values took their defaults.
        assert_eq!(config.settings.general.theme, Theme::System);
        assert_eq!(
            config.settings.dictation.indicator_size,
            IndicatorSize::Regular
        );
        assert!(config.settings.dictation.sound_cues);
        assert_eq!(config.settings.dictation.max_session_seconds, 180);
        assert_eq!(config.settings.formatting, Formatting::default());
        assert_eq!(
            config.settings.privacy.audio_retention,
            AudioRetention::Days7
        );
        assert_eq!(config.settings.speech, Speech::default());

        let [LoadNotice::Reset { fields }] = loaded.notices.as_slice() else {
            panic!("expected one reset notice, got {:?}", loaded.notices);
        };
        for expected in [
            "settings.general.theme",
            "settings.dictation.indicator_size",
            "settings.dictation.sound_cues",
            "settings.dictation.max_session_seconds",
            "settings.formatting",
            "settings.privacy.audio_retention",
            "settings.speech",
            "vocabulary.terms",
            "vocabulary.snippets",
        ] {
            assert!(
                fields.iter().any(|f| f == expected),
                "{expected} missing from {fields:?}"
            );
        }
        assert_eq!(fields.len(), 9, "{fields:?}");
    }

    /// Finding R19: a value left by an older build must not break every later change.
    #[test]
    fn unsupported_legacy_values_are_dropped_once_and_saving_keeps_working() {
        let (_dir, settings) = file();
        let legacy = r#"{"WakeWordEnabled":true,"HoldToTalkKey":"F23 (Copilot)","SelectedMicrophoneIndex":3,
            "settings":{"general":{"theme":"dark","LaunchAtLogin":true}},"version":1}"#;
        fs::write(settings.path(), legacy).expect("write");

        let loaded = settings.load().expect("load");
        assert_eq!(loaded.config.settings.general.theme, Theme::Dark);
        let [LoadNotice::Dropped { keys }] = loaded.notices.as_slice() else {
            panic!("expected one dropped notice, got {:?}", loaded.notices);
        };
        assert_eq!(
            keys,
            &[
                "HoldToTalkKey",
                "SelectedMicrophoneIndex",
                "WakeWordEnabled",
                "settings.general.LaunchAtLogin"
            ]
        );
        // The legacy file is the backup, untouched.
        assert_eq!(
            fs::read_to_string(settings.backup_path()).expect("backup"),
            legacy
        );

        // Every later change saves, and the notice does not come back.
        let mut config = loaded.config;
        for seconds in [60, 120, 180] {
            config.settings.dictation.max_session_seconds = seconds;
            settings.save(&config).expect("save");
            let again = settings.load().expect("load");
            assert!(again.notices.is_empty(), "{:?}", again.notices);
            assert_eq!(again.config, config);
        }
    }

    #[test]
    fn newer_file_is_refused_and_never_overwritten() {
        let (_dir, settings) = file();
        let newer = r#"{"version":2,"settings":{"future":true}}"#;
        fs::write(settings.path(), newer).expect("write");
        let error = settings.load().expect_err("newer");
        assert_eq!(error.code(), "newer_data");
        assert_eq!(
            settings.save(&Config::default()).expect_err("save").code(),
            "newer_data"
        );
        assert_eq!(fs::read_to_string(settings.path()).expect("read"), newer);
    }

    #[test]
    fn vocabulary_limits_bound_what_is_kept() {
        let mut config = Config::default();
        // Too many entries, an over-long key and an over-long text.
        config.vocabulary.terms = (0..MAX_VOCABULARY_ENTRIES + 50)
            .map(|i| Term::new(format!("term {i}")))
            .collect();
        config
            .vocabulary
            .terms
            .insert(0, Term::new("k".repeat(MAX_VOCABULARY_KEY_CHARS + 1)));
        config.vocabulary.replacements = vec![
            Replacement::new("ok", "fine"),
            Replacement::new("long", "x".repeat(MAX_VOCABULARY_VALUE_CHARS + 1)),
        ];
        // More text than the whole vocabulary may hold: the first snippets are the ones kept.
        config.vocabulary.snippets = (0..200)
            .map(|i| {
                Snippet::new(
                    format!("snippet {i}"),
                    "y".repeat(MAX_VOCABULARY_VALUE_CHARS),
                )
            })
            .collect();
        let started = std::time::Instant::now();
        let adjusted = config.normalize();
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert!(adjusted.iter().any(|a| a.starts_with("vocabulary")));
        assert_eq!(config.vocabulary.terms.len(), MAX_VOCABULARY_ENTRIES);
        assert_eq!(config.vocabulary.terms[0].text, "term 0");
        assert_eq!(config.vocabulary.replacements.len(), 1);
        let kept = config.vocabulary.snippets.len();
        assert!(kept > 0 && kept < 200, "{kept}");
        assert_eq!(config.vocabulary.snippets[0].trigger, "snippet 0");
        // Whatever is kept always fits the size loading accepts.
        let bytes = encode(&config).expect("encode");
        assert!((bytes.len() as u64) < MAX_JSON_BYTES);
        // Normalising again changes nothing.
        assert!(config.normalize().is_empty());
    }

    #[test]
    fn save_normalizes_lists() {
        let (_dir, settings) = file();
        let mut config = Config::default();
        config.vocabulary.terms = vec![Term::new(" Wren "), Term::new("wren"), Term::new("  ")];
        config.settings.formatting.app_rules.push(AppRule {
            name: String::new(),
            ..AppRule::new(" SLACK.EXE ", "", Category::Email, Tone::Auto)
        });
        config.settings.formatting.app_rules.push(AppRule::new(
            "notes.exe",
            "",
            Category::MarkdownNote,
            Tone::Auto,
        ));
        config.settings.dictation.max_session_seconds = 1;
        settings.save(&config).expect("save");
        let loaded = settings.load().expect("load");
        assert!(loaded.notices.is_empty());
        assert_eq!(loaded.config.vocabulary.terms, vec![Term::new("Wren")]);
        assert_eq!(loaded.config.settings.dictation.max_session_seconds, 10);
        let rules = &loaded.config.settings.formatting.app_rules;
        assert_eq!(rules.len(), 6, "the duplicate slack rule was dropped");
        assert_eq!(rules[5].name, "notes.exe");
    }

    #[test]
    fn unwritable_location_is_an_error_value_with_a_next_step() {
        let dir = tempfile::tempdir().expect("tempdir");
        // The "data folder" is a file, so nothing can be created inside it.
        let not_a_folder = dir.path().join("file");
        fs::write(&not_a_folder, b"x").expect("write");
        let settings = SettingsFile::in_dir(&not_a_folder);
        let error = settings.save(&Config::default()).expect_err("must fail");
        assert_eq!(error.code(), "io");
        assert!(!error.user_message().is_empty() && !error.next_step().is_empty());
        // And a settings path that is a folder cannot be read as a file.
        let folder_as_file = SettingsFile::at(dir.path().to_path_buf());
        assert_eq!(
            folder_as_file
                .load()
                .expect_err("a folder is not a file")
                .code(),
            "io"
        );
    }

    #[test]
    fn app_rules_choose_formatter_options() {
        let formatting = Formatting::default();
        let slack = formatting.options_for(Some("SLACK.EXE"), "en-GB");
        assert_eq!(slack.category, Category::ChatMessage);
        assert_eq!(slack.tone, Tone::Casual);
        assert!(slack.drop_trailing_period);
        assert_eq!(slack.language, "en-GB");

        let terminal = formatting.options_for(Some("windowsterminal.exe"), "en");
        assert_eq!(terminal.category, Category::ExactWords);
        assert!(terminal.category.is_code_context());

        let unknown = formatting.options_for(Some("notepad.exe"), "en");
        assert_eq!(unknown.category, Category::StandardProse);
        assert_eq!(unknown.tone, Tone::Auto);
        assert!(!unknown.drop_trailing_period);
        assert_eq!(formatting.options_for(None, "en"), unknown);
        assert!(!unknown.fuzzy_terms);
    }
}
