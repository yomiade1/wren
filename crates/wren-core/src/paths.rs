use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::WrenError;

/// Command-line flag that overrides the data folder, as `--data-dir <path>` or `--data-dir=<path>`.
pub const DATA_DIR_FLAG: &str = "--data-dir";

/// Wren's per-user data folder: settings, vocabulary, history, recordings and logs.
///
/// Default on Windows: `%LOCALAPPDATA%\Wren`. On other platforms (tests and the
/// platform-neutral crates only): `$XDG_DATA_HOME/wren`, else `$HOME/.local/share/wren`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDir {
    root: PathBuf,
}

impl DataDir {
    /// Resolves the data folder from an optional override and the process environment, and
    /// creates it if needed.
    pub fn resolve(override_dir: Option<&Path>) -> Result<Self, WrenError> {
        Self::resolve_with(override_dir, |key| std::env::var_os(key))
    }

    /// Where the usual data folder is (`%LOCALAPPDATA%\Wren` on Windows), without creating
    /// it. For the uninstaller, which may delete it.
    pub fn default_location() -> Result<PathBuf, WrenError> {
        default_root(&|key| std::env::var_os(key))
    }

    /// As [`DataDir::resolve`], with the environment supplied by the caller (for tests).
    pub fn resolve_with(
        override_dir: Option<&Path>,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Self, WrenError> {
        let root = match override_dir {
            Some(dir) => absolute(dir)?,
            None => default_root(&env)?,
        };
        Self::at(root)
    }

    /// Uses `root` exactly (must be absolute) and creates it if needed.
    pub fn at(root: PathBuf) -> Result<Self, WrenError> {
        if !root.is_absolute() {
            return Err(WrenError::InvalidArgument {
                argument: DATA_DIR_FLAG.to_owned(),
                reason: "the data folder must be an absolute path".to_owned(),
            });
        }
        if root.exists() && !root.is_dir() {
            return Err(WrenError::DataDirUnusable {
                path: root,
                source: std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "path exists and is not a directory",
                ),
            });
        }
        std::fs::create_dir_all(&root).map_err(|source| WrenError::DataDirUnusable {
            path: root.clone(),
            source,
        })?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Folder for rotating log files. Not created until logging starts.
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
}

fn absolute(dir: &Path) -> Result<PathBuf, WrenError> {
    if dir.as_os_str().is_empty() {
        return Err(WrenError::InvalidArgument {
            argument: DATA_DIR_FLAG.to_owned(),
            reason: "needs a folder path".to_owned(),
        });
    }
    std::path::absolute(dir).map_err(|source| WrenError::DataDirUnusable {
        path: dir.to_path_buf(),
        source,
    })
}

fn non_empty(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn default_root(env: &impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, WrenError> {
    if cfg!(windows) {
        let base = non_empty(env("LOCALAPPDATA")).ok_or_else(|| WrenError::DataDirUnavailable {
            reason: "LOCALAPPDATA is not set".to_owned(),
        })?;
        return Ok(base.join("Wren"));
    }
    if let Some(xdg) = non_empty(env("XDG_DATA_HOME")).filter(|p| p.is_absolute()) {
        return Ok(xdg.join("wren"));
    }
    let home = non_empty(env("HOME")).ok_or_else(|| WrenError::DataDirUnavailable {
        reason: "neither XDG_DATA_HOME nor HOME is set".to_owned(),
    })?;
    Ok(home.join(".local").join("share").join("wren"))
}

/// Removes `--data-dir <path>` or `--data-dir=<path>` from `args` (which must not include the
/// program name) and returns the path plus the remaining arguments in order.
///
/// Parsing stops at `--`; everything after it is passed through untouched. Repeating the flag
/// or leaving out its value is an error.
pub fn split_data_dir_arg<I>(args: I) -> Result<(Option<PathBuf>, Vec<OsString>), WrenError>
where
    I: IntoIterator<Item = OsString>,
{
    let mut found: Option<PathBuf> = None;
    let mut rest = Vec::new();
    let mut iter = args.into_iter();
    let prefix = format!("{DATA_DIR_FLAG}=");
    let missing = || WrenError::InvalidArgument {
        argument: DATA_DIR_FLAG.to_owned(),
        reason: "needs a folder path".to_owned(),
    };

    while let Some(arg) = iter.next() {
        if arg == OsStr::new("--") {
            rest.push(arg);
            rest.extend(iter);
            break;
        }
        let value = if arg == OsStr::new(DATA_DIR_FLAG) {
            match iter.next() {
                Some(v) if !v.is_empty() && v != OsStr::new("--") => PathBuf::from(v),
                _ => return Err(missing()),
            }
        } else if let Some(v) = arg.to_str().and_then(|s| s.strip_prefix(&prefix)) {
            if v.is_empty() {
                return Err(missing());
            }
            PathBuf::from(v)
        } else {
            rest.push(arg);
            continue;
        };
        if found.replace(value).is_some() {
            return Err(WrenError::InvalidArgument {
                argument: DATA_DIR_FLAG.to_owned(),
                reason: "can only be given once".to_owned(),
            });
        }
    }
    Ok((found, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    #[test]
    fn override_is_used_and_created() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("nested").join("data");
        let dir = DataDir::resolve_with(Some(&target), |_| None).expect("resolve");
        assert_eq!(dir.root(), target);
        assert!(target.is_dir());
        assert_eq!(dir.logs(), target.join("logs"));
    }

    #[test]
    fn relative_override_becomes_absolute() {
        let dir = std::path::absolute("target-test-data-dir").expect("abs");
        let resolved = DataDir::resolve_with(Some(Path::new("target-test-data-dir")), |_| None)
            .expect("resolve");
        assert_eq!(resolved.root(), dir);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn override_pointing_at_file_is_refused() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let file = tmp.path().join("not-a-dir");
        std::fs::write(&file, b"x").expect("write");
        let err = DataDir::resolve_with(Some(&file), |_| None).expect_err("must fail");
        assert_eq!(err.code(), "data_dir_unusable");
    }

    #[test]
    fn empty_override_is_refused() {
        let err = DataDir::resolve_with(Some(Path::new("")), |_| None).expect_err("must fail");
        assert_eq!(err.code(), "invalid_argument");
    }

    #[test]
    fn default_uses_platform_environment() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let base = tmp.path().to_path_buf();
        let env = |key: &str| {
            matches!(key, "LOCALAPPDATA" | "XDG_DATA_HOME").then(|| base.clone().into_os_string())
        };
        let dir = DataDir::resolve_with(None, env).expect("resolve");
        let expected = if cfg!(windows) {
            base.join("Wren")
        } else {
            base.join("wren")
        };
        assert_eq!(dir.root(), expected);
    }

    #[test]
    fn missing_environment_is_an_error_not_a_guess() {
        let err = DataDir::resolve_with(None, |_| None).expect_err("must fail");
        assert_eq!(err.code(), "data_dir_unavailable");
        let err = DataDir::resolve_with(None, |_| Some(OsString::new())).expect_err("must fail");
        assert_eq!(err.code(), "data_dir_unavailable");
    }

    #[test]
    fn split_handles_both_forms_and_keeps_order() {
        let (dir, rest) =
            split_data_dir_arg(os(&["status", "--data-dir", "D:\\w", "-v"])).expect("parse");
        assert_eq!(dir, Some(PathBuf::from("D:\\w")));
        assert_eq!(rest, os(&["status", "-v"]));

        let (dir, rest) = split_data_dir_arg(os(&["--data-dir=D:\\w x", "a"])).expect("parse");
        assert_eq!(dir, Some(PathBuf::from("D:\\w x")));
        assert_eq!(rest, os(&["a"]));
    }

    #[test]
    fn split_stops_at_double_dash() {
        let (dir, rest) = split_data_dir_arg(os(&["a", "--", "--data-dir", "x"])).expect("parse");
        assert_eq!(dir, None);
        assert_eq!(rest, os(&["a", "--", "--data-dir", "x"]));
    }

    #[test]
    fn split_rejects_missing_empty_and_repeated() {
        for args in [
            &["--data-dir"][..],
            &["--data-dir", ""],
            &["--data-dir="],
            &["--data-dir", "--"],
            &["--data-dir", "a", "--data-dir=b"],
        ] {
            let err = split_data_dir_arg(os(args)).expect_err("must fail");
            assert_eq!(err.code(), "invalid_argument", "{args:?}");
        }
    }
}
