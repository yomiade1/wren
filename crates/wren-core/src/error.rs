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
            Self::Io { .. } => {
                "Check that the file isn't open elsewhere and that you can write to its folder."
            }
        }
    }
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
            WrenError::Io {
                context: "write settings",
                path: "C:/x".into(),
                source: io(),
            },
        ]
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
