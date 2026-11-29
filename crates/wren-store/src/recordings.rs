//! Audio recordings of dictations, and the policies that delete them.
//!
//! Wren only ever touches files it created: names of the form `wren-<id>.wav` (or
//! `.wav.enc` when encrypted) directly inside its own recordings folder. It refuses to work
//! through a folder that is a link or junction, and skips any file that is one.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use wren_core::WrenError;

use crate::crypto::Cipher;
use crate::files::{atomic_write, is_link, read_limited, Backup};
use crate::settings::AudioRetention;

/// Largest recording Wren keeps or reads back (the capture limit is ten minutes).
pub const MAX_RECORDING_BYTES: u64 = 256 * 1024 * 1024;

const PREFIX: &str = "wren-";
const PLAIN_SUFFIX: &str = ".wav";
const SEALED_SUFFIX: &str = ".wav.enc";

/// True for a file name Wren itself would have written.
fn is_own(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_prefix(PREFIX).and_then(|rest| {
        rest.strip_suffix(SEALED_SUFFIX)
            .or_else(|| rest.strip_suffix(PLAIN_SUFFIX))
    });
    stem.is_some_and(|stem| {
        !stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

/// The folder of recordings.
#[derive(Debug, Clone)]
pub struct Recordings {
    dir: PathBuf,
}

fn io_error(context: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> WrenError {
    let path = path.to_path_buf();
    move |source| WrenError::Io {
        context,
        path,
        source,
    }
}

impl Recordings {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Makes sure the folder exists and is a real folder of Wren's own.
    fn checked_dir(&self, create: bool) -> Result<bool, WrenError> {
        match is_link(&self.dir) {
            Ok(true) => Err(WrenError::UnsafeFolder {
                path: self.dir.clone(),
            }),
            Ok(false) if self.dir.is_dir() => Ok(true),
            Ok(false) => Err(WrenError::Io {
                context: "open recordings folder",
                path: self.dir.clone(),
                source: std::io::Error::new(std::io::ErrorKind::NotADirectory, "not a folder"),
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if create {
                    fs::create_dir_all(&self.dir)
                        .map_err(io_error("create recordings folder", &self.dir))?;
                }
                Ok(create)
            }
            Err(error) => Err(io_error("open recordings folder", &self.dir)(error)),
        }
    }

    /// Path of a recording, after checking that `name` is one of Wren's own file names and
    /// nothing else (no folders, no `..`).
    fn own_path(&self, name: &str) -> Result<PathBuf, WrenError> {
        if is_own(name) {
            Ok(self.dir.join(name))
        } else {
            Err(WrenError::Io {
                context: "open recording",
                path: self.dir.join("?"),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "not a Wren recording name",
                ),
            })
        }
    }

    /// Saves the audio of history entry `id` and returns the file name. Encrypted when a
    /// cipher is given.
    pub fn save(
        &self,
        id: i64,
        audio: &[u8],
        cipher: Option<&Cipher>,
    ) -> Result<String, WrenError> {
        self.checked_dir(true)?;
        let (name, bytes) = match cipher {
            Some(cipher) => (format!("{PREFIX}{id}{SEALED_SUFFIX}"), cipher.seal(audio)?),
            None => (format!("{PREFIX}{id}{PLAIN_SUFFIX}"), audio.to_vec()),
        };
        let path = self.own_path(&name)?;
        if bytes.len() as u64 > MAX_RECORDING_BYTES {
            return Err(WrenError::Io {
                context: "save recording",
                path,
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "recording is too large",
                ),
            });
        }
        atomic_write(&path, &bytes, Backup::None).map_err(io_error("save recording", &path))?;
        Ok(name)
    }

    /// Reads a recording back, decrypting it if it was saved encrypted.
    pub fn read(&self, name: &str, cipher: Option<&Cipher>) -> Result<Vec<u8>, WrenError> {
        self.checked_dir(false)?;
        let path = self.own_path(name)?;
        if is_link(&path).map_err(io_error("open recording", &path))? {
            return Err(WrenError::UnsafeFolder { path });
        }
        let bytes =
            read_limited(&path, MAX_RECORDING_BYTES).map_err(io_error("read recording", &path))?;
        if !name.to_ascii_lowercase().ends_with(SEALED_SUFFIX) {
            return Ok(bytes);
        }
        match cipher {
            Some(cipher) => cipher.open(&bytes),
            None => Err(WrenError::DataLocked {
                path,
                reason: "the recording is encrypted and no key was supplied".to_owned(),
            }),
        }
    }

    /// Deletes one recording. Returns whether a file was removed.
    pub fn delete(&self, name: &str) -> Result<bool, WrenError> {
        if !self.checked_dir(false)? {
            return Ok(false);
        }
        let path = self.own_path(name)?;
        match is_link(&path) {
            Ok(true) => Ok(false),
            Ok(false) => fs::remove_file(&path)
                .map(|()| true)
                .map_err(io_error("delete recording", &path)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(io_error("delete recording", &path)(error)),
        }
    }

    /// Wren's own recordings, newest first, with their modification times.
    fn own_files(&self) -> Result<Vec<(String, SystemTime)>, WrenError> {
        if !self.checked_dir(false)? {
            return Ok(Vec::new());
        }
        let mut files = Vec::new();
        for item in fs::read_dir(&self.dir).map_err(io_error("list recordings", &self.dir))? {
            let item = item.map_err(io_error("list recordings", &self.dir))?;
            let Some(name) = item.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !is_own(&name) {
                continue;
            }
            // Only plain files; never a link, junction or folder that happens to match.
            let path = item.path();
            let plain_file = !is_link(&path).unwrap_or(true)
                && fs::symlink_metadata(&path).is_ok_and(|m| m.is_file());
            if !plain_file {
                continue;
            }
            let modified = item
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            files.push((name, modified));
        }
        files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
        Ok(files)
    }

    /// Names of Wren's own recordings, newest first.
    pub fn list(&self) -> Result<Vec<String>, WrenError> {
        Ok(self
            .own_files()?
            .into_iter()
            .map(|(name, _)| name)
            .collect())
    }

    fn delete_all(&self, names: impl Iterator<Item = String>) -> Result<Vec<String>, WrenError> {
        let mut deleted = Vec::new();
        let mut first_error = None;
        for name in names {
            match self.delete(&name) {
                Ok(true) => deleted.push(name),
                Ok(false) => {}
                // Keep going: one locked file must not stop the rest being cleaned up.
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        match first_error {
            Some(error) if deleted.is_empty() => Err(error),
            _ => Ok(deleted),
        }
    }

    /// Deletes the recordings a retention policy no longer keeps, and returns their names so
    /// history can forget them.
    pub fn apply_retention(
        &self,
        policy: AudioRetention,
        now: SystemTime,
    ) -> Result<Vec<String>, WrenError> {
        let max_age = match policy {
            AudioRetention::Keep => return Ok(Vec::new()),
            AudioRetention::Latest50 => None,
            AudioRetention::Hours24 => Some(Duration::from_secs(24 * 60 * 60)),
            AudioRetention::Days7 => Some(Duration::from_secs(7 * 24 * 60 * 60)),
            AudioRetention::Days30 => Some(Duration::from_secs(30 * 24 * 60 * 60)),
        };
        let files = self.own_files()?;
        let expired = files
            .into_iter()
            .enumerate()
            .filter_map(|(index, (name, modified))| {
                let remove = match max_age {
                    Some(max_age) => now.duration_since(modified).is_ok_and(|age| age > max_age),
                    None => index >= 50,
                };
                remove.then_some(name)
            });
        self.delete_all(expired)
    }

    /// Deletes every recording Wren made. Other files in the folder are left alone.
    pub fn clear(&self) -> Result<Vec<String>, WrenError> {
        let names = self.list()?;
        self.delete_all(names.into_iter())
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use crate::crypto::testing::FakeProtector;

    use super::*;

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    fn folder() -> (tempfile::TempDir, Recordings) {
        let dir = tempfile::tempdir().expect("tempdir");
        let recordings = Recordings::new(dir.path().join("recordings"));
        (dir, recordings)
    }

    fn aged(recordings: &Recordings, id: i64, age: Duration, now: SystemTime) -> String {
        let name = recordings.save(id, b"RIFF....WAVE", None).expect("save");
        File::options()
            .write(true)
            .open(recordings.dir().join(&name))
            .and_then(|file| file.set_modified(now - age))
            .expect("set time");
        name
    }

    fn make_link(target: &Path, link: &Path) {
        #[cfg(windows)]
        {
            // A junction needs no special privilege, unlike a symbolic link.
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .expect("run mklink");
            assert!(status.status.success(), "mklink failed: {status:?}");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).expect("symlink");
    }

    #[test]
    fn own_names_only() {
        for good in [
            "wren-1.wav",
            "wren-42.wav.enc",
            "WREN-7.WAV",
            "wren-old.wav",
            "wren-a-b.wav",
        ] {
            assert!(is_own(good), "{good}");
        }
        for bad in [
            "personal.wav",
            "wren-.wav",
            "wren-1.mp3",
            "wren-1.wav.bak",
            "wren-../x.wav",
            "wren-1\\..\\x.wav",
            "wren-1/2.wav",
            "..",
            "",
            "wren-1.wav ",
            "xwren-1.wav",
        ] {
            assert!(!is_own(bad), "{bad}");
        }
    }

    #[test]
    fn save_read_delete_round_trip() {
        let (_dir, recordings) = folder();
        let name = recordings.save(5, b"audio bytes", None).expect("save");
        assert_eq!(name, "wren-5.wav");
        assert_eq!(recordings.read(&name, None).expect("read"), b"audio bytes");
        assert!(recordings.delete(&name).expect("delete"));
        assert!(!recordings.delete(&name).expect("delete again"));
        assert!(recordings.read(&name, None).is_err());
    }

    #[test]
    fn encrypted_recordings_are_unreadable_without_the_key() {
        let (dir, recordings) = folder();
        let cipher = Cipher::load_or_create(&dir.path().join("k"), &FakeProtector { user: 3 })
            .expect("cipher");
        let name = recordings
            .save(9, b"RIFF secret audio", Some(&cipher))
            .expect("save");
        assert_eq!(name, "wren-9.wav.enc");
        let on_disk = fs::read(recordings.dir().join(&name)).expect("read");
        assert!(!on_disk.windows(6).any(|w| w == b"secret"));
        assert_eq!(
            recordings.read(&name, Some(&cipher)).expect("read"),
            b"RIFF secret audio"
        );
        assert_eq!(
            recordings.read(&name, None).expect_err("locked").code(),
            "data_locked"
        );
    }

    #[test]
    fn names_cannot_escape_the_folder() {
        let (dir, recordings) = folder();
        recordings.save(1, b"x", None).expect("save");
        let outside = dir.path().join("outside.wav");
        fs::write(&outside, b"keep").expect("write");
        for name in [
            "../outside.wav",
            "..\\outside.wav",
            "outside.wav",
            "wren-1.wav/../../outside.wav",
        ] {
            assert!(recordings.read(name, None).is_err(), "{name}");
            assert!(recordings.delete(name).is_err(), "{name}");
        }
        assert_eq!(fs::read(&outside).expect("read"), b"keep");
    }

    #[test]
    fn age_policies_delete_only_expired_recordings() {
        let now = SystemTime::now();
        for (policy, expect_deleted) in [
            (
                AudioRetention::Hours24,
                vec!["wren-2.wav", "wren-3.wav", "wren-4.wav"],
            ),
            (AudioRetention::Days7, vec!["wren-3.wav", "wren-4.wav"]),
            (AudioRetention::Days30, vec!["wren-4.wav"]),
            (AudioRetention::Keep, vec![]),
            (AudioRetention::Latest50, vec![]),
        ] {
            let (_dir, recordings) = folder();
            aged(&recordings, 1, Duration::from_secs(60 * 60), now);
            aged(&recordings, 2, DAY * 2, now);
            aged(&recordings, 3, DAY * 8, now);
            aged(&recordings, 4, DAY * 31, now);
            let mut deleted = recordings.apply_retention(policy, now).expect("retention");
            deleted.sort();
            assert_eq!(deleted, expect_deleted, "{policy:?}");
            assert_eq!(
                recordings.list().expect("list").len(),
                4 - expect_deleted.len(),
                "{policy:?}"
            );
        }
    }

    #[test]
    fn latest_50_keeps_the_newest_fifty() {
        let (_dir, recordings) = folder();
        let now = SystemTime::now();
        for id in 0..53 {
            aged(&recordings, id, Duration::from_secs(60 * id as u64), now);
        }
        let mut deleted = recordings
            .apply_retention(AudioRetention::Latest50, now)
            .expect("retention");
        deleted.sort();
        assert_eq!(deleted, ["wren-50.wav", "wren-51.wav", "wren-52.wav"]);
        assert_eq!(recordings.list().expect("list").len(), 50);
    }

    #[test]
    fn only_wrens_own_files_are_ever_deleted() {
        let (_dir, recordings) = folder();
        let now = SystemTime::now();
        aged(&recordings, 1, DAY * 400, now);
        let foreign = [
            "personal.wav",
            "wren-notes.txt",
            "wren-1.wav.bak",
            "holiday.mp3",
        ];
        for name in foreign {
            fs::write(recordings.dir().join(name), b"keep").expect("write");
        }
        fs::create_dir(recordings.dir().join("wren-99.wav"))
            .expect("a folder with a matching name");
        fs::write(
            recordings.dir().join("wren-99.wav").join("inner.wav"),
            b"keep",
        )
        .expect("write");

        assert_eq!(
            recordings
                .apply_retention(AudioRetention::Hours24, now)
                .expect("retention"),
            ["wren-1.wav"]
        );
        aged(&recordings, 2, Duration::ZERO, now);
        assert_eq!(recordings.clear().expect("clear"), ["wren-2.wav"]);
        for name in foreign {
            assert_eq!(
                fs::read(recordings.dir().join(name)).expect("still there"),
                b"keep",
                "{name}"
            );
        }
        assert!(recordings
            .dir()
            .join("wren-99.wav")
            .join("inner.wav")
            .is_file());
    }

    #[test]
    fn a_linked_recordings_folder_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let elsewhere = dir.path().join("someone-elses-audio");
        fs::create_dir(&elsewhere).expect("mkdir");
        let victim = elsewhere.join("wren-1.wav");
        fs::write(&victim, b"not ours").expect("write");
        let link = dir.path().join("recordings");
        make_link(&elsewhere, &link);

        let recordings = Recordings::new(link);
        let now = SystemTime::now() + DAY * 365;
        for error in [
            recordings
                .apply_retention(AudioRetention::Hours24, now)
                .expect_err("retention"),
            recordings.clear().expect_err("clear"),
            recordings.delete("wren-1.wav").expect_err("delete"),
            recordings.save(2, b"x", None).expect_err("save"),
            recordings.read("wren-1.wav", None).expect_err("read"),
        ] {
            assert_eq!(error.code(), "unsafe_folder");
        }
        assert_eq!(fs::read(&victim).expect("untouched"), b"not ours");
        assert_eq!(fs::read_dir(&elsewhere).expect("list").count(), 1);
    }

    #[test]
    fn a_linked_file_inside_the_folder_is_skipped() {
        let (dir, recordings) = folder();
        let now = SystemTime::now();
        aged(&recordings, 1, DAY * 400, now);
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).expect("mkdir");
        fs::write(elsewhere.join("inner.wav"), b"not ours").expect("write");
        // A link whose name looks like one of Wren's recordings.
        make_link(&elsewhere, &recordings.dir().join("wren-2.wav"));

        assert_eq!(recordings.clear().expect("clear"), ["wren-1.wav"]);
        assert!(!recordings
            .delete("wren-2.wav")
            .expect("delete skips the link"));
        assert_eq!(
            fs::read(elsewhere.join("inner.wav")).expect("untouched"),
            b"not ours"
        );
    }

    #[test]
    fn missing_folder_is_simply_empty() {
        let (_dir, recordings) = folder();
        assert!(recordings.list().expect("list").is_empty());
        assert!(recordings.clear().expect("clear").is_empty());
        assert!(recordings
            .apply_retention(AudioRetention::Hours24, SystemTime::now())
            .expect("retention")
            .is_empty());
        assert!(
            !recordings.dir().exists(),
            "nothing was created just by looking"
        );
    }
}
