//! File primitives shared by the store: bounded reads, atomic replacement with one backup,
//! moving a damaged file aside, and link detection.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Largest settings file Wren will read. Anything bigger is treated as damaged.
pub const MAX_JSON_BYTES: u64 = 16 * 1024 * 1024;

/// Reads a whole file, refusing one larger than `limit`.
pub fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if size > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file is {size} bytes, over the {limit} byte limit"),
        ));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    // `take` also bounds a file that grows while it is being read.
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file grew past the size limit while being read",
        ));
    }
    Ok(bytes)
}

/// Path of the single backup kept next to `path`.
pub fn backup_path(path: &Path) -> PathBuf {
    with_suffix(path, ".bak")
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn unique_temp(path: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let suffix = format!(
        ".{}-{}-{nanos}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    with_suffix(path, &suffix)
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    // The data must be on disk before the rename makes it the real file.
    file.sync_all()
}

/// Renames, retrying briefly: on Windows a scanner or indexer can hold a file for a moment.
fn rename_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    let mut attempt = 0;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) if attempt < 3 && error.kind() == io::ErrorKind::PermissionDenied => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(15 * attempt));
            }
            Err(error) => return Err(error),
        }
    }
}

/// Whether [`atomic_write`] keeps the file it replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backup {
    /// Keep the replaced file as `<name>.bak` (one generation).
    Keep,
    /// Replace without touching any existing backup.
    None,
}

/// Replaces `path` with `bytes` so that a reader sees either the old file or the new one,
/// never a mixture, and a crash or failure leaves the old file in place.
pub fn atomic_write(path: &Path, bytes: &[u8], backup: Backup) -> io::Result<()> {
    let temp = unique_temp(path);
    let result = (|| {
        write_new(&temp, bytes)?;
        if backup == Backup::Keep && path.is_file() {
            // Copy, then rename: the backup itself is never half written.
            let staged = unique_temp(&backup_path(path));
            let copied = fs::copy(path, &staged)
                .and_then(|_| rename_with_retry(&staged, &backup_path(path)));
            if let Err(error) = copied {
                let _ = fs::remove_file(&staged);
                return Err(error);
            }
        }
        rename_with_retry(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Moves a damaged file aside as `<name>.corrupt-<unix seconds>` without overwriting anything,
/// and returns where it went. Falls back to copying if the file cannot be renamed.
pub fn quarantine(path: &Path, now: SystemTime) -> io::Result<PathBuf> {
    let seconds = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut last_error = io::Error::other("no free name for the damaged file");
    for attempt in 0..100 {
        let suffix = if attempt == 0 {
            format!(".corrupt-{seconds}")
        } else {
            format!(".corrupt-{seconds}-{attempt}")
        };
        let target = with_suffix(path, &suffix);
        if target.symlink_metadata().is_ok() {
            continue;
        }
        match fs::rename(path, &target) {
            Ok(()) => return Ok(target),
            Err(rename_error) => {
                // `copy` would follow an existing target, but we just saw there is none.
                match fs::copy(path, &target) {
                    Ok(_) => return Ok(target),
                    Err(_) => last_error = rename_error,
                }
            }
        }
    }
    Err(last_error)
}

/// True if `path` is a symbolic link, a junction or any other reparse point. Wren never
/// deletes through one: the files on the other side are not its own.
pub fn is_link(path: &Path) -> io::Result<bool> {
    let metadata = fs::symlink_metadata(path)?;
    Ok(metadata.file_type().is_symlink() || is_reparse_point(&metadata))
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_and_keeps_one_backup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        atomic_write(&path, b"one", Backup::Keep).expect("first write");
        assert!(!backup_path(&path).exists(), "nothing to back up yet");
        atomic_write(&path, b"two", Backup::Keep).expect("second write");
        atomic_write(&path, b"three", Backup::Keep).expect("third write");
        assert_eq!(fs::read(&path).expect("read"), b"three");
        assert_eq!(fs::read(backup_path(&path)).expect("read backup"), b"two");
        atomic_write(&path, b"four", Backup::None).expect("no-backup write");
        assert_eq!(fs::read(backup_path(&path)).expect("read backup"), b"two");
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .expect("list")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temporary files left behind");
    }

    #[test]
    fn failed_write_leaves_the_original_and_no_temp_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        // The target is a directory, so the final rename cannot succeed.
        let path = dir.path().join("settings.json");
        fs::create_dir(&path).expect("mkdir");
        fs::write(path.join("inside"), b"keep").expect("write");
        assert!(atomic_write(&path, b"new", Backup::Keep).is_err());
        assert_eq!(fs::read(path.join("inside")).expect("read"), b"keep");
        assert_eq!(fs::read_dir(dir.path()).expect("list").count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn locked_file_is_not_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        fs::write(&path, b"original").expect("write");
        // Open with no sharing, as another program holding the file would.
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .expect("lock");
        assert!(atomic_write(&path, b"replacement", Backup::Keep).is_err());
        drop(lock);
        assert_eq!(fs::read(&path).expect("read"), b"original");
        assert_eq!(fs::read_dir(dir.path()).expect("list").count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn read_only_folder_fails_cleanly() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        fs::write(&path, b"original").expect("write");
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).expect("chmod");
        let result = atomic_write(&path, b"replacement", Backup::Keep);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).expect("chmod back");
        // Root ignores directory permissions; the check only means something otherwise.
        if result.is_err() {
            assert_eq!(fs::read(&path).expect("read"), b"original");
        }
    }

    #[test]
    fn read_limited_refuses_big_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("big");
        fs::write(&path, vec![b'x'; 100]).expect("write");
        assert_eq!(read_limited(&path, 100).expect("at limit").len(), 100);
        let error = read_limited(&path, 99).expect_err("over limit");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn quarantine_never_overwrites() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        fs::write(&path, b"bad one").expect("write");
        let first = quarantine(&path, now).expect("first");
        fs::write(&path, b"bad two").expect("write");
        let second = quarantine(&path, now).expect("second");
        assert_ne!(first, second);
        assert_eq!(fs::read(&first).expect("read"), b"bad one");
        assert_eq!(fs::read(&second).expect("read"), b"bad two");
        assert!(!path.exists());
    }

    #[test]
    fn plain_folders_and_files_are_not_links() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("f");
        fs::write(&file, b"x").expect("write");
        assert!(!is_link(dir.path()).expect("dir"));
        assert!(!is_link(&file).expect("file"));
        assert!(is_link(&dir.path().join("missing")).is_err());
    }
}
