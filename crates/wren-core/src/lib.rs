//! Shared foundations for every Wren crate: the error type, logging, the version and
//! data-folder resolution. Platform-neutral; builds and tests on Linux.

mod cancel;
mod error;
mod logging;
mod paths;
mod shortcut;
mod transcript;

pub use cancel::CancelToken;
pub use error::WrenError;
pub use logging::{init_logging, LogGuard, LOG_FILTER_ENV};
pub use paths::{split_data_dir_arg, DataDir, DATA_DIR_FLAG};
pub use shortcut::ShortcutKey;
pub use transcript::TranscriptSegment;

/// The product version. Comes from `[workspace.package] version` in the root `Cargo.toml`,
/// which is the only place the version is typed.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Product name as shown to people.
pub const PRODUCT_NAME: &str = "Wren";

pub type Result<T, E = WrenError> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    #[test]
    fn version_matches_workspace() {
        assert_eq!(super::VERSION, env!("CARGO_PKG_VERSION"));
        assert!(!super::VERSION.is_empty());
    }
}
