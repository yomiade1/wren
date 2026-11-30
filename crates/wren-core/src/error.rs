use std::path::PathBuf;

/// The one error type shared across Wren.
///
/// `Display` (from `thiserror`) is the internal description that goes to the log, together
/// with [`WrenError::code`]. What a person sees is [`WrenError::user_message`] and
/// [`WrenError::next_step`]; those never contain codes, paths of other users or transcript text.
///
/// Later milestones add variants (microphone, engine, insertion, IPC, ...). Every new variant
/// must get a user message and a next step; the exhaustive `match` below enforces it.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum WrenError {
    /// No data folder could be determined (for example `%LOCALAPPDATA%` is not set).
    #[error("data folder unavailable: {reason}")]
    DataDirUnavailable { reason: String },

    /// The data folder path exists but is not a directory, or could not be created.
    #[error("data folder {path:?} unusable: {source}")]
    DataDirUnusable {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// A command-line argument was missing, repeated or malformed.
    #[error("invalid argument {argument}: {reason}")]
    InvalidArgument { argument: String, reason: String },

    /// The log file could not be opened, or logging was already initialised.
    #[error("logging unavailable at {path:?}: {reason}")]
    LoggingUnavailable { path: PathBuf, reason: String },

    /// The app window or its web view could not start.
    #[error("window failed: {reason}")]
    WindowFailed { reason: String },

    /// The history database could not be opened, read or written.
    #[error("history at {path:?} failed: {reason}")]
    HistoryFailed { path: PathBuf, reason: String },

    /// Encrypted history or recordings could not be unlocked or protected.
    #[error("protected data at {path:?} unavailable: {reason}")]
    DataLocked { path: PathBuf, reason: String },

    /// A folder Wren would delete from is a link or junction to somewhere else.
    #[error("{path:?} is a link, junction or other reparse point")]
    UnsafeFolder { path: PathBuf },

    /// A data file was written by a newer version of Wren.
    #[error("{path:?} has data version {found}; this build supports up to {supported}")]
    NewerData {
        path: PathBuf,
        found: u32,
        supported: u32,
    },

    /// No microphone could be opened: none is connected, or Windows refused to start it.
    #[error("microphone unavailable: {reason}")]
    MicrophoneUnavailable { reason: String },

    /// The microphone chosen in settings is not connected (or no longer exists).
    #[error("microphone {id:?} not found")]
    MicrophoneMissing { id: String },

    /// Windows privacy settings block desktop apps from using the microphone.
    #[error("microphone access denied by Windows privacy settings")]
    MicrophoneBlocked,

    /// The microphone disappeared during a recording before any audio was captured.
    #[error("microphone lost during recording")]
    MicrophoneLost,

    /// An audio file could not be read or decoded.
    #[error("audio file {path:?} unreadable: {reason}")]
    AudioUnreadable { path: PathBuf, reason: String },

    /// An audio file is of a kind Wren does not open.
    #[error("audio file {path:?} has an unsupported format")]
    AudioFormatUnsupported { path: PathBuf },

    /// An input file is bigger than Wren accepts.
    #[error("{path:?} is larger than {limit_bytes} bytes")]
    FileTooLarge { path: PathBuf, limit_bytes: u64 },

    /// The files of a speech model are not where Wren expects them.
    #[error("speech model {model} missing at {path:?}")]
    ModelMissing { model: String, path: PathBuf },

    /// A speech model file failed its size or SHA-256 check.
    #[error("speech model {model} file {file} failed verification: {reason}")]
    ModelDamaged {
        model: String,
        file: String,
        reason: String,
    },

    /// The speech engine could not start or failed while recognising.
    #[error("speech engine failed: {reason}")]
    EngineFailed { reason: String },

    /// Recognition finished but heard no words.
    #[error("no speech recognised")]
    NoSpeech,

    /// The work was cancelled (Esc, a Cancel button, or the CLI's `cancel`).
    #[error("cancelled")]
    Cancelled,

    /// The keyboard hook that listens for the dictation key could not be installed, or
    /// Windows removed it and it could not be put back.
    #[error("shortcut unavailable: {reason}")]
    ShortcutUnavailable { reason: String },

    /// There was no window to insert into (for example the desktop had focus).
    #[error("no insertion target")]
    NoTarget,

    /// Focus moved to another window or field between dictating and inserting.
    #[error("insertion target changed")]
    TargetChanged,

    /// The focused field is a password field. Wren never types into one.
    #[error("insertion target is a password field")]
    PasswordField,

    /// The target runs with higher rights than Wren (as administrator), so Windows drops
    /// Wren's keystrokes (finding S7).
    #[error("insertion target is elevated")]
    TargetElevated,

    /// The focused field could not be identified, so it could not be checked.
    #[error("insertion target could not be verified")]
    TargetUnverified,

    /// The clipboard stayed locked by another app and typing the text was not possible.
    #[error("clipboard busy")]
    ClipboardBusy,

    /// Windows rejected the synthetic keystrokes.
    #[error("input rejected: {reason}")]
    InputRejected { reason: String },

    /// No running copy of Wren answered on the command pipe for this user and data folder.
    #[error("wren is not running")]
    AppNotRunning,

    /// Talking to the running copy failed: it did not answer in time, the message was too
    /// long, cut short or malformed.
    #[error("ipc failed: {reason}")]
    IpcFailed { reason: String },

    /// The other end of the command pipe is not Wren running as this Windows user in this
    /// session (finding S5).
    #[error("ipc peer untrusted: {reason}")]
    IpcUntrusted { reason: String },

    /// Dictation is not running yet (the speech engine is loading) or cannot run.
    #[error("dictation unavailable")]
    DictationUnavailable,

    /// Dictation is paused, so it cannot be started.
    #[error("dictation paused")]
    DictationPaused,

    /// Dictation is in a state where the command cannot be carried out.
    #[error("dictation busy: {doing}")]
    DictationBusy { doing: String },

    /// `stop` was asked for while nothing was being recorded.
    #[error("not listening")]
    NotListening,

    /// An export would replace an existing file and `--force` was not given.
    #[error("output {path:?} exists")]
    OutputExists { path: PathBuf },

    /// Two inputs of one batch would write the same output file (finding I5).
    #[error("two inputs write {path:?}")]
    OutputCollision { path: PathBuf },

    /// `--force` would have to replace an existing backup, which Wren never does (I5).
    #[error("backup {path:?} exists")]
    BackupExists { path: PathBuf },

    /// Any other file-system failure, with what Wren was doing at the time.
    #[error("{context} failed for {path:?}: {source}")]
    Io {
        context: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

impl WrenError {
    /// Stable identifier for logs and support. Never shown as the main message.
    pub fn code(&self) -> &'static str {
        match self {
            Self::DataDirUnavailable { .. } => "data_dir_unavailable",
            Self::DataDirUnusable { .. } => "data_dir_unusable",
            Self::InvalidArgument { .. } => "invalid_argument",
            Self::LoggingUnavailable { .. } => "logging_unavailable",
            Self::WindowFailed { .. } => "window_failed",
            Self::HistoryFailed { .. } => "history_failed",
            Self::DataLocked { .. } => "data_locked",
            Self::UnsafeFolder { .. } => "unsafe_folder",
            Self::NewerData { .. } => "newer_data",
            Self::MicrophoneUnavailable { .. } => "microphone_unavailable",
            Self::MicrophoneMissing { .. } => "microphone_missing",
            Self::MicrophoneBlocked => "microphone_blocked",
            Self::MicrophoneLost => "microphone_lost",
            Self::AudioUnreadable { .. } => "audio_unreadable",
            Self::AudioFormatUnsupported { .. } => "audio_format_unsupported",
            Self::FileTooLarge { .. } => "file_too_large",
            Self::ModelMissing { .. } => "model_missing",
            Self::ModelDamaged { .. } => "model_damaged",
            Self::EngineFailed { .. } => "engine_failed",
            Self::NoSpeech => "no_speech",
            Self::Cancelled => "cancelled",
            Self::ShortcutUnavailable { .. } => "shortcut_unavailable",
            Self::NoTarget => "no_target",
            Self::TargetChanged => "target_changed",
            Self::PasswordField => "password_field",
            Self::TargetElevated => "target_elevated",
            Self::TargetUnverified => "target_unverified",
            Self::ClipboardBusy => "clipboard_busy",
            Self::InputRejected { .. } => "input_rejected",
            Self::AppNotRunning => "app_not_running",
            Self::IpcFailed { .. } => "ipc_failed",
            Self::IpcUntrusted { .. } => "ipc_untrusted",
            Self::DictationUnavailable => "dictation_unavailable",
            Self::DictationPaused => "dictation_paused",
            Self::DictationBusy { .. } => "dictation_busy",
            Self::NotListening => "not_listening",
            Self::OutputExists { .. } => "output_exists",
            Self::OutputCollision { .. } => "output_collision",
            Self::BackupExists { .. } => "backup_exists",
            Self::Io { .. } => "io",
        }
    }

    /// One plain sentence saying what went wrong, for people.
    pub fn user_message(&self) -> String {
        match self {
            Self::DataDirUnavailable { .. } => {
                "Wren couldn't find a folder to keep its settings in.".to_owned()
            }
            Self::DataDirUnusable { path, .. } => {
                format!("Wren can't use {} for its settings.", path.display())
            }
            Self::InvalidArgument { argument, reason } => format!("{argument}: {reason}"),
            Self::LoggingUnavailable { .. } => "Wren couldn't start its log file.".to_owned(),
            Self::WindowFailed { .. } => "Wren's window couldn't open.".to_owned(),
            Self::HistoryFailed { .. } => {
                "Wren couldn't read or save your dictation history.".to_owned()
            }
            Self::DataLocked { .. } => {
                "Wren can't unlock your encrypted history and recordings.".to_owned()
            }
            Self::UnsafeFolder { path } => format!(
                "Wren won't delete anything in {} because it is a link to another folder.",
                path.display()
            ),
            Self::NewerData { .. } => {
                "Your Wren data was saved by a newer version of Wren.".to_owned()
            }
            Self::MicrophoneUnavailable { .. } => "Wren can't use a microphone.".to_owned(),
            Self::MicrophoneMissing { .. } => {
                "The microphone chosen in Wren isn't connected.".to_owned()
            }
            Self::MicrophoneBlocked => {
                "Windows is blocking Wren from using the microphone.".to_owned()
            }
            Self::MicrophoneLost => {
                "The microphone was disconnected before Wren heard anything.".to_owned()
            }
            Self::AudioUnreadable { path, .. } => {
                format!("Wren couldn't read the audio in {}.", file_name(path))
            }
            Self::AudioFormatUnsupported { path } => {
                format!("Wren can't open {}.", file_name(path))
            }
            Self::FileTooLarge { path, limit_bytes } => format!(
                "{} is larger than the {} MB Wren accepts.",
                file_name(path),
                limit_bytes / (1024 * 1024)
            ),
            Self::ModelMissing { .. } => "Wren's speech model is missing.".to_owned(),
            Self::ModelDamaged { .. } => "Wren's speech model is damaged.".to_owned(),
            Self::EngineFailed { .. } => "Speech recognition stopped working.".to_owned(),
            Self::NoSpeech => "Wren didn't hear any speech.".to_owned(),
            Self::Cancelled => "Cancelled.".to_owned(),
            Self::ShortcutUnavailable { .. } => "Wren's dictation key isn't working.".to_owned(),
            Self::NoTarget => "There was no app to paste into.".to_owned(),
            Self::TargetChanged => {
                "The cursor moved to a different field, so Wren didn't paste.".to_owned()
            }
            Self::PasswordField => "Wren doesn't type into password fields.".to_owned(),
            Self::TargetElevated => {
                "Windows doesn't let Wren type into apps running as administrator.".to_owned()
            }
            Self::TargetUnverified => {
                "Wren couldn't check the field you're typing in, so it didn't paste.".to_owned()
            }
            Self::ClipboardBusy => {
                "Another app is holding the clipboard, so Wren couldn't paste.".to_owned()
            }
            Self::InputRejected { .. } => "Windows didn't accept Wren's keystrokes.".to_owned(),
            Self::AppNotRunning => "Wren isn't running.".to_owned(),
            Self::IpcFailed { .. } => "Wren didn't answer properly.".to_owned(),
            Self::IpcUntrusted { .. } => {
                "The program answering as Wren isn't Wren running under your Windows account."
                    .to_owned()
            }
            Self::DictationUnavailable => "Dictation isn't ready.".to_owned(),
            Self::DictationPaused => "Dictation is paused.".to_owned(),
            Self::DictationBusy { doing } => format!("Wren is busy: {doing}."),
            Self::NotListening => "Wren isn't listening, so there is nothing to stop.".to_owned(),
            Self::OutputExists { path } => format!("{} already exists.", path.display()),
            Self::OutputCollision { path } => {
                format!(
                    "Two of the files would both be saved as {}.",
                    path.display()
                )
            }
            Self::BackupExists { path } => format!(
                "{} already exists, and Wren never replaces a backup.",
                path.display()
            ),
            Self::Io { path, .. } => format!("Wren couldn't read or write {}.", path.display()),
        }
    }

    /// One plain sentence saying what the person can do about it.
    pub fn next_step(&self) -> &'static str {
        match self {
            Self::DataDirUnavailable { .. } => {
                "Sign in to Windows normally, or start Wren with --data-dir and a folder you own."
            }
            Self::DataDirUnusable { .. } => {
                "Check that the folder exists, is not a file, and that you can write to it."
            }
            Self::InvalidArgument { .. } => "Run the command with --help to see the options.",
            Self::LoggingUnavailable { .. } => {
                "Wren keeps working without a log. Check that the data folder is writable."
            }
            Self::WindowFailed { .. } => {
                "Make sure the Microsoft Edge WebView2 Runtime is installed, then start Wren again."
            }
            Self::HistoryFailed { .. } => {
                "Check that the disk isn't full and that you can write to the data folder, then start Wren again."
            }
            Self::DataLocked { .. } => {
                "They were encrypted by another Windows account or on another PC. Sign in with that account, or clear history in Settings to start again."
            }
            Self::UnsafeFolder { .. } => {
                "Replace the link with an ordinary folder, or start Wren with --data-dir and another folder."
            }
            Self::NewerData { .. } => {
                "Update Wren, or start it with --data-dir and an empty folder."
            }
            Self::MicrophoneUnavailable { .. } => {
                "Check that a microphone is connected and turned on, then try again."
            }
            Self::MicrophoneMissing { .. } => {
                "Connect it, or choose another microphone in Settings."
            }
            Self::MicrophoneBlocked => {
                "Turn on \"Let desktop apps access your microphone\" in Windows Settings, Privacy & security, Microphone."
            }
            Self::MicrophoneLost => "Reconnect the microphone, or choose another one in Settings.",
            Self::AudioUnreadable { .. } => {
                "Check that the file plays in another app. If it does, convert it to WAV or MP3 and try again."
            }
            Self::AudioFormatUnsupported { .. } => "Use a WAV, MP3, M4A or MP4 file.",
            Self::FileTooLarge { .. } => "Split the recording into smaller files.",
            Self::ModelMissing { .. } | Self::ModelDamaged { .. } => {
                "Download the model again in Settings, or reinstall Wren."
            }
            Self::EngineFailed { .. } => "Try again. If it keeps happening, restart Wren.",
            Self::NoSpeech => {
                "Check that the right microphone is chosen, or that the file contains speech."
            }
            Self::Cancelled => "Nothing was changed.",
            Self::ShortcutUnavailable { .. } => {
                "Restart Wren. If it keeps happening, choose another key in Settings."
            }
            Self::NoTarget | Self::TargetChanged | Self::TargetUnverified => {
                "Click where the text should go, then paste it with Ctrl+V."
            }
            Self::PasswordField => "Type the password yourself.",
            Self::TargetElevated => "Click in that app and paste the text yourself with Ctrl+V.",
            Self::ClipboardBusy => "Try again in a moment, or copy the text from History.",
            Self::InputRejected { .. } => {
                "Click where the text should go and paste it yourself with Ctrl+V."
            }
            Self::AppNotRunning => "Start Wren from the Start menu, then try again.",
            Self::IpcFailed { .. } => {
                "Wait a moment and try again. If it keeps happening, restart Wren."
            }
            Self::IpcUntrusted { .. } => {
                "Quit other copies of Wren, sign out of Windows and back in, then try again."
            }
            Self::DictationUnavailable => {
                "Wait for Wren to finish starting. If it says it can't dictate, open Wren to see why."
            }
            Self::DictationPaused => "Resume dictation from the tray icon, then try again.",
            Self::DictationBusy { .. } => {
                "Wait for it to finish, or cancel it with wren-cli cancel."
            }
            Self::NotListening => "Start a dictation first.",
            Self::OutputExists { .. } => {
                "Use --force to replace it (the old file is kept as .bak), or save somewhere else with --out-dir."
            }
            Self::OutputCollision { .. } => {
                "Transcribe those files separately, or into different folders with --out-dir."
            }
            Self::BackupExists { .. } => "Move or delete the old backup, then try again.",
            Self::Io { .. } => {
                "Check that the file isn't open elsewhere and that you can write to its folder."
            }
        }
    }
}

/// The last part of a path, for messages: a full path can reveal another user's folders.
fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<WrenError> {
        let io = || std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        vec![
            WrenError::DataDirUnavailable {
                reason: "LOCALAPPDATA not set".into(),
            },
            WrenError::DataDirUnusable {
                path: "C:/x".into(),
                source: io(),
            },
            WrenError::InvalidArgument {
                argument: "--data-dir".into(),
                reason: "needs a value".into(),
            },
            WrenError::LoggingUnavailable {
                path: "C:/x".into(),
                reason: "busy".into(),
            },
            WrenError::WindowFailed {
                reason: "webview".into(),
            },
            WrenError::HistoryFailed {
                path: "C:/x".into(),
                reason: "disk full".into(),
            },
            WrenError::DataLocked {
                path: "C:/x".into(),
                reason: "wrong account".into(),
            },
            WrenError::UnsafeFolder {
                path: "C:/x".into(),
            },
            WrenError::NewerData {
                path: "C:/x".into(),
                found: 9,
                supported: 1,
            },
            WrenError::MicrophoneUnavailable {
                reason: "no endpoint".into(),
            },
            WrenError::MicrophoneMissing {
                id: "{0.0.1}".into(),
            },
            WrenError::MicrophoneBlocked,
            WrenError::MicrophoneLost,
            WrenError::AudioUnreadable {
                path: "C:/x/talk.mp3".into(),
                reason: "bad frame".into(),
            },
            WrenError::AudioFormatUnsupported {
                path: "C:/x/talk.ogg".into(),
            },
            WrenError::FileTooLarge {
                path: "C:/x/talk.wav".into(),
                limit_bytes: 256 * 1024 * 1024,
            },
            WrenError::ModelMissing {
                model: "parakeet".into(),
                path: "C:/x".into(),
            },
            WrenError::ModelDamaged {
                model: "parakeet".into(),
                file: "encoder.onnx".into(),
                reason: "hash".into(),
            },
            WrenError::EngineFailed {
                reason: "onnx".into(),
            },
            WrenError::NoSpeech,
            WrenError::Cancelled,
            WrenError::ShortcutUnavailable {
                reason: "hook".into(),
            },
            WrenError::NoTarget,
            WrenError::TargetChanged,
            WrenError::PasswordField,
            WrenError::TargetElevated,
            WrenError::TargetUnverified,
            WrenError::ClipboardBusy,
            WrenError::InputRejected {
                reason: "uipi".into(),
            },
            WrenError::AppNotRunning,
            WrenError::IpcFailed {
                reason: "timeout".into(),
            },
            WrenError::IpcUntrusted {
                reason: "owner".into(),
            },
            WrenError::DictationUnavailable,
            WrenError::DictationPaused,
            WrenError::DictationBusy {
                doing: "transcribing".into(),
            },
            WrenError::NotListening,
            WrenError::OutputExists {
                path: "C:/x/talk.txt".into(),
            },
            WrenError::OutputCollision {
                path: "C:/x/talk.txt".into(),
            },
            WrenError::BackupExists {
                path: "C:/x/talk.txt.bak".into(),
            },
            WrenError::Io {
                context: "write settings",
                path: "C:/x".into(),
                source: io(),
            },
        ]
    }

    #[test]
    fn audio_file_messages_name_the_file_not_the_folder() {
        let e = WrenError::FileTooLarge {
            path: "C:/Users/someone/private/talk.wav".into(),
            limit_bytes: 256 * 1024 * 1024,
        };
        assert_eq!(
            e.user_message(),
            "talk.wav is larger than the 256 MB Wren accepts."
        );
    }

    #[test]
    fn every_variant_has_message_and_next_step_without_codes() {
        for e in samples() {
            let msg = e.user_message();
            assert!(!msg.is_empty());
            assert!(!e.next_step().is_empty());
            assert!(!msg.contains(e.code()), "user message leaks code: {msg}");
            assert!(!e.next_step().contains(e.code()));
        }
    }

    #[test]
    fn codes_are_unique() {
        let mut codes: Vec<_> = samples().iter().map(WrenError::code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), samples().len());
    }
}
