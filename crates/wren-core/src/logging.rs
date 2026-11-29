//! Logging to a rotating file in the data folder.
//!
//! Policy: never log transcript text, clipboard contents, context text from other apps or
//! audio. Log states, timings, error codes and counts. Window titles and file paths chosen by
//! the person are personal data too; log them only at `debug` level.

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;

use crate::{DataDir, WrenError};

/// Environment variable holding a `tracing` filter, e.g. `WREN_LOG=debug`. Default `info`.
pub const LOG_FILTER_ENV: &str = "WREN_LOG";

/// Number of daily log files kept per component.
const KEEP_FILES: usize = 7;

/// Keeps the background log writer alive. Drop it last, at the end of `main`, so buffered
/// lines are flushed.
#[must_use = "logging stops when the guard is dropped"]
pub struct LogGuard {
    _worker: WorkerGuard,
}

/// Starts logging for `component` (for example `"wren"` or `"wren-cli"`) to
/// `<data>\logs\<component>.<date>.log`, rotated daily, keeping the last seven files.
///
/// Can be called once per process; a second call returns `LoggingUnavailable`.
pub fn init_logging(data: &DataDir, component: &str) -> Result<LogGuard, WrenError> {
    let dir = data.logs();
    let fail = |reason: String| WrenError::LoggingUnavailable {
        path: dir.clone(),
        reason,
    };

    std::fs::create_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(component)
        .filename_suffix("log")
        .max_log_files(KEEP_FILES)
        .build(&dir)
        .map_err(|e| fail(e.to_string()))?;
    let (writer, worker) = tracing_appender::non_blocking(appender);

    let filter = EnvFilter::try_from_env(LOG_FILTER_ENV).unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
        .with_thread_names(true)
        .try_init()
        .map_err(|e| fail(e.to_string()))?;

    tracing::info!(version = crate::VERSION, component, "logging started");
    Ok(LogGuard { _worker: worker })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only one test may install the global subscriber per test binary.
    #[test]
    fn writes_to_rotating_file_and_refuses_second_init() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let data = DataDir::at(tmp.path().to_path_buf()).expect("data dir");
        let guard = init_logging(&data, "wren-test").expect("init");
        tracing::warn!(code = "example", "hello from test");

        let second = init_logging(&data, "wren-test");
        assert!(matches!(second, Err(WrenError::LoggingUnavailable { .. })));

        drop(guard); // flush
        let files: Vec<_> = std::fs::read_dir(data.logs())
            .expect("logs dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        let name = files[0]
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        assert!(
            name.starts_with("wren-test.") && name.ends_with(".log"),
            "{name}"
        );
        let text = std::fs::read_to_string(&files[0]).expect("read log");
        assert!(text.contains("logging started"));
        assert!(text.contains("hello from test"));
        assert!(text.contains(crate::VERSION));
    }
}
