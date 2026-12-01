//! Everything Wren keeps on disk: settings and vocabulary, dictation history, audio
//! recordings and their retention, plus the transcript export writers. Platform-neutral.
//!
//! - [`SettingsFile`]: one JSON file, replaced atomically with one backup; a damaged file is
//!   kept and never stops Wren starting.
//! - [`Store`]: history (SQLite) and recordings together, so the two never disagree: deleting
//!   an entry deletes its audio, and deleting audio clears the entry's reference.
//! - [`export`]: text, Markdown, SRT, WebVTT and JSON.
//!
//! Failures are returned as [`wren_core::WrenError`] values. Nothing here panics on bad
//! input or a failing disk, and nothing logs transcript text.

pub mod crypto;
pub mod export;
pub mod files;
pub mod history;
pub mod recordings;
pub mod settings;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use wren_core::WrenError;

pub use crypto::{Cipher, KeyProtector};
pub use export::{ExportFormat, Transcript};
pub use history::{Entry, History, Limits, NewEntry, Outcome, Page, Query, Stats};
pub use recordings::Recordings;
pub use settings::{
    AppRule, AudioRetention, Config, Dictation, Formatting, General, IndicatorPosition,
    IndicatorSize, InsertMode, LoadNotice, Loaded, Privacy, Settings, SettingsFile, ShortcutMode,
    Speech, Theme,
};

/// Where each part of the store lives inside the data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorePaths {
    pub settings: PathBuf,
    pub history: PathBuf,
    pub key: PathBuf,
    pub recordings: PathBuf,
}

impl StorePaths {
    pub fn in_dir(data_dir: &Path) -> Self {
        Self {
            settings: data_dir.join("settings.json"),
            history: data_dir.join("history.db"),
            key: data_dir.join("history.key"),
            recordings: data_dir.join("recordings"),
        }
    }
}

/// Whether the audio of a dictation was kept.
#[derive(Debug)]
pub enum RecordingOutcome {
    /// No audio was offered.
    NotRequested,
    /// Saved under this file name.
    Saved(String),
    /// The text was saved; the audio could not be.
    Failed(WrenError),
}

/// The result of [`Store::add`].
#[derive(Debug)]
pub struct Saved {
    /// Id of the new history entry.
    pub id: i64,
    pub recording: RecordingOutcome,
}

/// History and recordings, kept consistent with each other.
#[derive(Debug)]
pub struct Store {
    history: History,
    recordings: Recordings,
    cipher: Option<Cipher>,
    paths: StorePaths,
    /// Where an unreadable history database was moved when the store was opened.
    recovered_from: Option<PathBuf>,
}

impl Store {
    /// Opens the store in `data_dir`.
    ///
    /// With a `protector`, history text and recordings are encrypted for the current user;
    /// with `None`, new data is written in the clear. Call [`Store::set_encryption`] after
    /// the user changes the setting so that existing data is converted too.
    pub fn open(
        data_dir: &Path,
        protector: Option<&dyn KeyProtector>,
        limits: Limits,
    ) -> Result<Self, WrenError> {
        let paths = StorePaths::in_dir(data_dir);
        let cipher = protector
            .map(|protector| Cipher::load_or_create(&paths.key, protector))
            .transpose()?;
        let opened = History::open(&paths.history, cipher.clone(), limits)?;
        let mut store = Self {
            history: opened.history,
            recordings: Recordings::new(paths.recordings.clone()),
            cipher,
            paths,
            recovered_from: opened.recovered_from,
        };
        store.finish_encrypting();
        Ok(store)
    }

    /// With encryption on: seals anything still stored in the clear, which is what an
    /// interrupted switch (a crash, a locked recording) leaves behind. Without this the
    /// setting would say "encrypted" while old text or audio stayed readable. Failures are
    /// logged and tried again at the next start; opening the store never fails over them.
    fn finish_encrypting(&mut self) {
        if self.cipher.is_none() {
            return;
        }
        match self.history.has_text_stored_as(false) {
            Ok(false) => {}
            Ok(true) => {
                if let Err(error) = self.history.set_cipher(self.cipher.clone()) {
                    tracing::warn!(code = error.code(), "history text left unencrypted");
                }
            }
            Err(error) => tracing::warn!(code = error.code(), "could not check history"),
        }
        match self.convert_recordings(None) {
            Ok(0) => {}
            Ok(left) => tracing::warn!(left, "recordings left unencrypted"),
            Err(error) => tracing::warn!(code = error.code(), "could not check recordings"),
        }
    }

    pub fn paths(&self) -> &StorePaths {
        &self.paths
    }

    /// If the history database was unreadable when the store was opened: where the old file
    /// was kept. The UI tells the user once.
    pub fn recovered_from(&self) -> Option<&Path> {
        self.recovered_from.as_deref()
    }

    /// Read access to history: paging, search, statistics.
    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn is_encrypted(&self) -> bool {
        self.cipher.is_some()
    }

    /// Records a dictation and, if given, its audio.
    ///
    /// The text is what matters most: if the audio cannot be saved the entry is still
    /// recorded, and [`Saved::recording`] says what went wrong.
    pub fn add(&mut self, entry: &NewEntry, audio: Option<&[u8]>) -> Result<Saved, WrenError> {
        let added = self.history.add(entry)?;
        for name in &added.pruned_recordings {
            if let Err(error) = self.recordings.delete(name) {
                tracing::warn!(code = error.code(), "could not delete a pruned recording");
            }
        }
        let recording = match audio {
            None => RecordingOutcome::NotRequested,
            Some(audio) => {
                let saved = self
                    .recordings
                    .save(added.id, audio, self.cipher.as_ref())
                    .and_then(|name| {
                        self.history.set_recording(added.id, Some(&name))?;
                        Ok(name)
                    });
                match saved {
                    Ok(name) => RecordingOutcome::Saved(name),
                    Err(error) => {
                        tracing::warn!(code = error.code(), "could not keep a recording");
                        RecordingOutcome::Failed(error)
                    }
                }
            }
        };
        Ok(Saved {
            id: added.id,
            recording,
        })
    }

    /// The audio of an entry, if one is kept.
    pub fn recording(&self, id: i64) -> Result<Option<Vec<u8>>, WrenError> {
        let Some(name) = self.history.get(id)?.and_then(|entry| entry.recording) else {
            return Ok(None);
        };
        self.recordings.read(&name, self.cipher.as_ref()).map(Some)
    }

    /// Deletes one entry and its audio. Returns whether the entry existed.
    pub fn delete(&mut self, id: i64) -> Result<bool, WrenError> {
        let deleted = self.history.delete(id)?;
        if let Some(name) = &deleted.recording {
            self.recordings.delete(name)?;
        }
        Ok(deleted.existed)
    }

    /// Deletes all history and every recording Wren made. Returns how many entries there
    /// were. Files in the recordings folder that are not Wren's are left alone.
    pub fn clear(&mut self) -> Result<u64, WrenError> {
        // Audio first: if it fails, the entries that point at it are still there to retry.
        self.recordings.clear()?;
        let removed = self.history.clear()?;
        self.delete_kept_damaged_history();
        Ok(removed)
    }

    /// A history database that could not be read is kept beside the new one as
    /// `history.db.corrupt-<time>` (and may hold readable text). "Clear history" means all
    /// of it, so those copies go too. Only plain files with exactly that name pattern.
    fn delete_kept_damaged_history(&self) {
        let (Some(folder), Some(name)) = (
            self.paths.history.parent(),
            self.paths.history.file_name().and_then(|n| n.to_str()),
        ) else {
            return;
        };
        let prefix = format!("{name}.corrupt-");
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            let ours = entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(&prefix));
            let plain_file = entry.file_type().is_ok_and(|t| t.is_file());
            if ours && plain_file {
                if let Err(error) = std::fs::remove_file(entry.path()) {
                    tracing::warn!(%error, "could not delete a kept damaged history file");
                }
            }
        }
    }

    /// Deletes the audio that `policy` no longer keeps and clears those entries' references.
    /// Returns how many recordings were deleted.
    pub fn apply_retention(
        &mut self,
        policy: AudioRetention,
        now: SystemTime,
    ) -> Result<usize, WrenError> {
        let deleted = self.recordings.apply_retention(policy, now)?;
        self.history.forget_recordings(&deleted)?;
        Ok(deleted.len())
    }

    /// Turns encryption on or off and converts what is already stored: history text in one
    /// transaction, then each recording.
    ///
    /// An error means nothing changed. `Ok(n)` means the switch happened and new data uses
    /// it; `n` recordings could not be converted (unreadable or locked) and stay as they
    /// were. With encryption on, those are tried again each time the store is opened.
    pub fn set_encryption(
        &mut self,
        protector: Option<&dyn KeyProtector>,
    ) -> Result<usize, WrenError> {
        let target = protector
            .map(|protector| Cipher::load_or_create(&self.paths.key, protector))
            .transpose()?;
        self.history.set_cipher(target.clone())?;
        // From here on new recordings follow the setting, whatever happens to the old ones.
        let old = std::mem::replace(&mut self.cipher, target);
        self.convert_recordings(old.as_ref())
    }

    /// Re-saves every recording that is stored the other way round from the current
    /// setting; `old` is the key the sealed ones were written with. One that fails is left
    /// as it is and counted; the rest still go ahead.
    fn convert_recordings(&mut self, old: Option<&Cipher>) -> Result<usize, WrenError> {
        let target = self.cipher.clone();
        let mut left = 0;
        for name in self.recordings.list()? {
            let sealed = name.to_ascii_lowercase().ends_with(".wav.enc");
            if sealed == target.is_some() {
                continue;
            }
            let Some(id) = name
                .split(['-', '.'])
                .nth(1)
                .and_then(|id| id.parse::<i64>().ok())
            else {
                continue;
            };
            let converted = (|| -> Result<(), WrenError> {
                let audio = self.recordings.read(&name, old)?;
                let new_name = self.recordings.save(id, &audio, target.as_ref())?;
                self.history
                    .forget_recordings(std::slice::from_ref(&name))?;
                if self.history.get(id)?.is_some() {
                    self.history.set_recording(id, Some(&new_name))?;
                }
                self.recordings.delete(&name).map(|_| ())
            })();
            if let Err(error) = converted {
                tracing::warn!(code = error.code(), "a recording could not be converted");
                left += 1;
            }
        }
        Ok(left)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use wren_formatter::{Category, PolishLevel, Rule};

    use crate::crypto::testing::FakeProtector;

    use super::*;

    fn entry(text: &str) -> NewEntry {
        NewEntry {
            created_at_ms: 1_800_000_000_000,
            raw_text: text.to_lowercase(),
            text: text.to_owned(),
            app_name: "Notes".to_owned(),
            app_process: "notes.exe".to_owned(),
            category: Category::StandardProse,
            polish: PolishLevel::Clean,
            model: "test-model".to_owned(),
            duration_ms: 1_500,
            trace: vec![Rule::Numbers],
            outcome: Outcome::Inserted,
        }
    }

    fn saved_name(saved: &Saved) -> String {
        match &saved.recording {
            RecordingOutcome::Saved(name) => name.clone(),
            other => panic!("expected a saved recording, got {other:?}"),
        }
    }

    #[test]
    fn text_and_audio_are_saved_and_read_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(dir.path(), None, Limits::default()).expect("open");
        assert!(store.recovered_from().is_none());

        let without = store.add(&entry("No audio"), None).expect("add");
        assert!(matches!(without.recording, RecordingOutcome::NotRequested));
        assert_eq!(store.recording(without.id).expect("recording"), None);

        let with = store
            .add(&entry("With audio"), Some(b"RIFF audio"))
            .expect("add");
        assert_eq!(saved_name(&with), format!("wren-{}.wav", with.id));
        assert_eq!(
            store.recording(with.id).expect("recording").as_deref(),
            Some(&b"RIFF audio"[..])
        );
        assert_eq!(store.history().count().expect("count"), 2);
        assert_eq!(store.recording(9_999).expect("missing entry"), None);
    }

    #[test]
    fn deleting_an_entry_deletes_its_audio() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(dir.path(), None, Limits::default()).expect("open");
        let saved = store.add(&entry("Delete me"), Some(b"audio")).expect("add");
        let file = store.paths().recordings.join(saved_name(&saved));
        assert!(file.is_file());
        assert!(store.delete(saved.id).expect("delete"));
        assert!(!file.exists());
        assert!(!store.delete(saved.id).expect("delete again"));
    }

    #[test]
    fn clear_deletes_history_and_recordings_but_not_foreign_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(dir.path(), None, Limits::default()).expect("open");
        for i in 0..3 {
            store
                .add(&entry(&format!("private {i}")), Some(b"audio"))
                .expect("add");
        }
        let foreign = store.paths().recordings.join("personal.wav");
        fs::write(&foreign, b"keep").expect("write");

        assert_eq!(store.clear().expect("clear"), 3);
        assert_eq!(store.history().count().expect("count"), 0);
        let left: Vec<_> = fs::read_dir(&store.paths().recordings)
            .expect("list")
            .filter_map(Result::ok)
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, ["personal.wav"]);
        assert_eq!(fs::read(&foreign).expect("read"), b"keep");
    }

    #[test]
    fn retention_deletes_expired_audio_and_repairs_history() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(dir.path(), None, Limits::default()).expect("open");
        let old = store.add(&entry("Old"), Some(b"audio")).expect("add");
        let recent = store.add(&entry("Recent"), Some(b"audio")).expect("add");

        // Eight days from now, with the recent one refreshed, only the old one has expired.
        let now = SystemTime::now() + Duration::from_secs(8 * 24 * 60 * 60);
        fs::File::options()
            .write(true)
            .open(store.paths().recordings.join(saved_name(&recent)))
            .and_then(|file| file.set_modified(now))
            .expect("set time");

        assert_eq!(
            store
                .apply_retention(AudioRetention::Days7, now)
                .expect("retention"),
            1
        );
        let history = store.history();
        assert_eq!(
            history.get(old.id).expect("get").expect("old").recording,
            None,
            "reference cleared"
        );
        assert!(history
            .get(recent.id)
            .expect("get")
            .expect("recent")
            .recording
            .is_some());
        assert_eq!(
            history.get(old.id).expect("get").expect("old").text,
            "Old",
            "the text is kept"
        );
        assert_eq!(
            store
                .apply_retention(AudioRetention::Keep, now)
                .expect("retention"),
            0
        );
    }

    #[test]
    fn pruned_entries_take_their_audio_with_them() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(dir.path(), None, Limits { max_entries: 3 }).expect("open");
        for i in 0..8 {
            store
                .add(&entry(&format!("entry {i}")), Some(b"audio"))
                .expect("add");
        }
        assert_eq!(store.history().count().expect("count"), 3);
        assert_eq!(
            fs::read_dir(&store.paths().recordings)
                .expect("list")
                .count(),
            3
        );
    }

    #[test]
    fn a_failed_recording_never_loses_the_text() {
        let dir = tempfile::tempdir().expect("tempdir");
        // A file where the recordings folder should be: audio cannot be saved.
        fs::write(dir.path().join("recordings"), b"in the way").expect("write");
        let mut store = Store::open(dir.path(), None, Limits::default()).expect("open");
        let saved = store
            .add(&entry("Still here"), Some(b"audio"))
            .expect("the text must be saved");
        assert!(matches!(saved.recording, RecordingOutcome::Failed(_)));
        let got = store.history().get(saved.id).expect("get").expect("entry");
        assert_eq!(got.text, "Still here");
        assert_eq!(got.recording, None);
    }

    #[test]
    fn encrypted_store_keeps_nothing_readable_on_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        let protector = FakeProtector { user: 5 };
        let mut store = Store::open(dir.path(), Some(&protector), Limits::default()).expect("open");
        assert!(store.is_encrypted());
        let saved = store
            .add(
                &entry("The zebracrossing plan"),
                Some(b"RIFF zebracrossing audio"),
            )
            .expect("add");
        assert_eq!(saved_name(&saved), format!("wren-{}.wav.enc", saved.id));
        assert_eq!(
            store.recording(saved.id).expect("recording").as_deref(),
            Some(&b"RIFF zebracrossing audio"[..])
        );
        drop(store);

        fn files(dir: &Path, out: &mut Vec<PathBuf>) {
            for item in fs::read_dir(dir).expect("list").filter_map(Result::ok) {
                if item.path().is_dir() {
                    files(&item.path(), out);
                } else {
                    out.push(item.path());
                }
            }
        }
        let mut all = Vec::new();
        files(dir.path(), &mut all);
        assert!(all.len() >= 3, "database, key and recording: {all:?}");
        for path in all {
            let bytes = fs::read(&path).expect("read");
            assert!(
                !bytes.windows(13).any(|w| w == b"zebracrossing"),
                "plain text found in {path:?}"
            );
        }

        // Another account cannot open it, and nothing is destroyed by trying.
        let error = Store::open(
            dir.path(),
            Some(&FakeProtector { user: 6 }),
            Limits::default(),
        )
        .expect_err("another user");
        assert_eq!(error.code(), "data_locked");
        let store = Store::open(dir.path(), Some(&protector), Limits::default()).expect("reopen");
        assert_eq!(
            store
                .history()
                .get(saved.id)
                .expect("get")
                .expect("entry")
                .text,
            "The zebracrossing plan"
        );
    }

    #[test]
    fn switching_encryption_converts_existing_data_both_ways() {
        let dir = tempfile::tempdir().expect("tempdir");
        let protector = FakeProtector { user: 5 };
        let mut store = Store::open(dir.path(), None, Limits::default()).expect("open");
        let first = store
            .add(&entry("Plain to start"), Some(b"audio one"))
            .expect("add");

        store.set_encryption(Some(&protector)).expect("encrypt");
        assert!(store.is_encrypted());
        let second = store
            .add(&entry("Added encrypted"), Some(b"audio two"))
            .expect("add");
        let names: Vec<_> = fs::read_dir(&store.paths().recordings)
            .expect("list")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| n.ends_with(".wav.enc")), "{names:?}");
        assert_eq!(
            store.recording(first.id).expect("recording").as_deref(),
            Some(&b"audio one"[..])
        );

        store.set_encryption(None).expect("decrypt");
        assert!(!store.is_encrypted());
        drop(store);
        let store = Store::open(dir.path(), None, Limits::default()).expect("reopen without a key");
        assert_eq!(
            store
                .history()
                .get(second.id)
                .expect("get")
                .expect("entry")
                .text,
            "Added encrypted"
        );
        assert_eq!(
            store.recording(second.id).expect("recording").as_deref(),
            Some(&b"audio two"[..])
        );
        assert_eq!(
            store.recording(first.id).expect("recording").as_deref(),
            Some(&b"audio one"[..])
        );
    }

    #[test]
    fn damaged_history_is_reported_and_kept() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("history.db"), b"not a database").expect("write");
        let store = Store::open(dir.path(), None, Limits::default()).expect("open must recover");
        let kept = store.recovered_from().expect("reported").to_path_buf();
        assert_eq!(fs::read(kept).expect("kept"), b"not a database");
        assert_eq!(store.history().count().expect("count"), 0);
    }

    fn recording_names(store: &Store) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&store.paths().recordings)
            .expect("list")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn opening_with_encryption_seals_what_an_interrupted_switch_left() {
        // The setting says "encrypted" but the conversion never ran (a crash in between).
        let dir = tempfile::tempdir().expect("tempdir");
        let protector = FakeProtector { user: 5 };
        let mut store = Store::open(dir.path(), None, Limits::default()).expect("open");
        let saved = store
            .add(&entry("Left in the clear"), Some(b"plain audio"))
            .expect("add");
        drop(store);

        let store =
            Store::open(dir.path(), Some(&protector), Limits::default()).expect("open encrypted");
        assert!(!store.history().has_text_stored_as(false).expect("check"));
        let names = recording_names(&store);
        assert!(names.iter().all(|n| n.ends_with(".wav.enc")), "{names:?}");
        assert_eq!(
            store
                .history()
                .get(saved.id)
                .expect("get")
                .expect("entry")
                .text,
            "Left in the clear"
        );
        assert_eq!(
            store.recording(saved.id).expect("recording").as_deref(),
            Some(&b"plain audio"[..])
        );
    }

    #[test]
    fn one_unreadable_recording_does_not_stop_the_switch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let protector = FakeProtector { user: 5 };
        let mut store = Store::open(dir.path(), Some(&protector), Limits::default()).expect("open");
        let first = store.add(&entry("One"), Some(b"audio one")).expect("add");
        let second = store.add(&entry("Two"), Some(b"audio two")).expect("add");
        // The first recording is damaged on disk and can no longer be unsealed.
        let damaged = store.paths().recordings.join(saved_name(&first));
        fs::write(&damaged, b"not a sealed recording").expect("damage");

        assert_eq!(store.set_encryption(None).expect("switch"), 1);
        // The switch happened: text and the other recording are converted, new data is plain.
        assert!(!store.is_encrypted());
        assert!(!store.history().has_text_stored_as(true).expect("check"));
        assert_eq!(
            store.recording(second.id).expect("recording").as_deref(),
            Some(&b"audio two"[..])
        );
        let third = store
            .add(&entry("Three"), Some(b"audio three"))
            .expect("add");
        assert!(saved_name(&third).ends_with(".wav"));
        // The damaged one is left as it was, not deleted.
        assert!(damaged.exists());
    }

    #[test]
    fn clear_also_deletes_kept_copies_of_a_damaged_history() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("history.db"), b"not a database").expect("write");
        fs::write(dir.path().join("notes.txt"), b"mine").expect("write");
        let mut store = Store::open(dir.path(), None, Limits::default()).expect("open");
        let kept = store.recovered_from().expect("reported").to_path_buf();
        assert!(kept.exists());
        store.clear().expect("clear");
        assert!(!kept.exists(), "the kept copy may hold readable text");
        assert!(dir.path().join("notes.txt").exists());
        assert!(dir.path().join("history.db").exists());
    }

    #[test]
    fn unusable_data_folder_is_an_error_value() {
        let dir = tempfile::tempdir().expect("tempdir");
        let not_a_folder = dir.path().join("file");
        fs::write(&not_a_folder, b"x").expect("write");
        let error = Store::open(&not_a_folder, None, Limits::default()).expect_err("must fail");
        assert_eq!(error.code(), "history_failed");
        assert!(!error.next_step().is_empty());
    }
}
