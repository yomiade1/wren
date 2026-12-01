//! Dictation history in SQLite (finding R18).
//!
//! Each dictation is one inserted row; nothing is rewritten in full. Reads are paged, can be
//! searched and filtered by app, and single entries can be deleted. The oldest entries are
//! pruned automatically past [`Limits::max_entries`], so the store never reaches a size where
//! saving fails.
//!
//! With a [`Cipher`], the spoken and formatted text of every row is encrypted. What stays
//! readable is what the list needs without the key: time, app name, word count and the like.
//!
//! All calls block on disk I/O. Callers run them off the UI thread.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Row};
use serde::de::DeserializeOwned;
use serde::Serialize;
use wren_core::WrenError;
use wren_formatter::{Category, PolishLevel, Rule};

use crate::crypto::Cipher;
use crate::files::quarantine;

/// Version of the database layout written by this build (`PRAGMA user_version`).
pub const HISTORY_VERSION: u32 = 1;

/// How much history is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Entries beyond this many, oldest first, are removed when a new one is added.
    pub max_entries: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 10_000,
        }
    }
}

/// What happened to the text of a dictation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Inserted at the cursor.
    #[default]
    Inserted,
    /// Put on the clipboard because the user chose copy-only.
    Copied,
    /// Could not be inserted; kept on the clipboard and here so it is not lost.
    NotInserted,
}

/// A dictation to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    /// When it was dictated: milliseconds since the Unix epoch, UTC.
    pub created_at_ms: i64,
    /// The words as the engine heard them.
    pub raw_text: String,
    /// The text that was inserted.
    pub text: String,
    /// Display name of the app it went to ("Slack").
    pub app_name: String,
    /// Process name of that app ("slack.exe").
    pub app_process: String,
    pub category: Category,
    pub polish: PolishLevel,
    /// Identifier of the speech model used.
    pub model: String,
    /// Length of the recording.
    pub duration_ms: u32,
    /// Formatter rules that applied.
    pub trace: Vec<Rule>,
    pub outcome: Outcome,
}

/// A recorded dictation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: i64,
    pub created_at_ms: i64,
    pub raw_text: String,
    pub text: String,
    pub app_name: String,
    pub app_process: String,
    pub category: Category,
    pub polish: PolishLevel,
    pub model: String,
    pub duration_ms: u32,
    /// Words in `text`, counted when the entry was saved.
    pub word_count: u32,
    pub trace: Vec<Rule>,
    pub outcome: Outcome,
    /// File name of the audio recording in the recordings folder, if one is kept.
    pub recording: Option<String>,
}

/// Which entries to list. Newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// Only entries whose spoken or formatted text contains this, ignoring case.
    pub text: Option<String>,
    /// Only entries for this app name.
    pub app: Option<String>,
    /// Only entries older than this one: pass the previous page's `next_before_id`.
    pub before_id: Option<i64>,
    /// Most entries to return.
    pub limit: usize,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            text: None,
            app: None,
            before_id: None,
            limit: 50,
        }
    }
}

/// One page of entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub entries: Vec<Entry>,
    /// Pass as [`Query::before_id`] for the next page. `None` when there are no more.
    pub next_before_id: Option<i64>,
}

/// Totals over a period, for the home page. Computed from history, never invented.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stats {
    pub dictations: u64,
    pub words: u64,
    pub duration_ms: u64,
}

/// The result of adding an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    pub id: i64,
    /// Recordings of entries pruned to make room. The caller deletes the files.
    pub pruned_recordings: Vec<String>,
}

/// The result of deleting an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deleted {
    pub existed: bool,
    /// Its recording, which the caller deletes.
    pub recording: Option<String>,
}

/// The result of opening the history.
#[derive(Debug)]
pub struct Opened {
    pub history: History,
    /// If the existing database was unreadable: where it was moved, untouched. The history
    /// starts empty.
    pub recovered_from: Option<PathBuf>,
}

pub struct History {
    connection: Connection,
    path: PathBuf,
    cipher: Option<Cipher>,
    limits: Limits,
}

impl std::fmt::Debug for History {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("History")
            .field("path", &self.path)
            .field("encrypted", &self.cipher.is_some())
            .finish_non_exhaustive()
    }
}

const COLUMNS: &str = "id, created_at_ms, encrypted, raw_text, text, app_name, app_process, \
                       category, polish, model, duration_ms, word_count, trace, outcome, recording";

fn is_damage(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
    )
}

/// Stores an enum by its serde name.
fn name_of<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => String::new(),
    }
}

/// Reads an enum by its serde name. A name this build does not know gives the default, so
/// one odd row never hides the rest of the history.
fn from_name<T: DeserializeOwned + Default>(name: String) -> T {
    serde_json::from_value(serde_json::Value::String(name)).unwrap_or_default()
}

/// SQLite integers are signed; counts and sums of non-negative columns never are.
fn unsigned(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

fn word_count(text: &str) -> u32 {
    u32::try_from(text.split_whitespace().count()).unwrap_or(u32::MAX)
}

impl History {
    /// Opens the history at `path`, creating it if needed.
    ///
    /// A file that is not a usable database is moved aside, untouched, and a new history is
    /// started; [`Opened::recovered_from`] says where the old file went. A database from a
    /// newer version of Wren is an error and is not touched.
    pub fn open(path: &Path, cipher: Option<Cipher>, limits: Limits) -> Result<Opened, WrenError> {
        Self::open_at(path, cipher, limits, SystemTime::now())
    }

    /// As [`History::open`], with the time used to name a damaged file (for tests).
    pub fn open_at(
        path: &Path,
        cipher: Option<Cipher>,
        limits: Limits,
        now: SystemTime,
    ) -> Result<Opened, WrenError> {
        let failed = |error: rusqlite::Error| WrenError::HistoryFailed {
            path: path.to_path_buf(),
            reason: error.to_string(),
        };
        let mut recovered_from = None;
        let connection = match Self::connect(path) {
            Ok(connection) => connection,
            Err(Problem::Sqlite(error)) if is_damage(&error) => {
                let kept = quarantine(path, now).map_err(|source| WrenError::Io {
                    context: "move damaged history aside",
                    path: path.to_path_buf(),
                    source,
                })?;
                // Journal files belong to the damaged database, not the new one.
                for suffix in ["-wal", "-shm"] {
                    let mut side = path.as_os_str().to_owned();
                    side.push(suffix);
                    let _ = std::fs::remove_file(PathBuf::from(side));
                }
                recovered_from = Some(kept);
                Self::connect(path).map_err(|problem| match problem {
                    Problem::Sqlite(error) => failed(error),
                    Problem::Newer(found) => newer(path, found),
                })?
            }
            Err(Problem::Sqlite(error)) => return Err(failed(error)),
            Err(Problem::Newer(found)) => return Err(newer(path, found)),
        };
        Ok(Opened {
            history: Self {
                connection,
                path: path.to_path_buf(),
                cipher,
                limits,
            },
            recovered_from,
        })
    }

    fn connect(path: &Path) -> Result<Connection, Problem> {
        let connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(2))?;
        // The first statement that touches the file fails if it is not a database.
        let version: u32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > HISTORY_VERSION {
            return Err(Problem::Newer(version));
        }
        let check: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        if check != "ok" {
            return Err(Problem::Sqlite(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
                Some(check),
            )));
        }
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        // Deleted rows are overwritten, not just unlinked.
        connection.pragma_update(None, "secure_delete", "ON")?;
        // The file may have been edited by another program: nothing in its schema (a view or
        // trigger someone added) may call functions with side effects, and the schema itself
        // cannot be rewritten through this connection.
        connection.pragma_update(None, "trusted_schema", "OFF")?;
        connection.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
        if version == 0 {
            connection.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS entries (
                     id            INTEGER PRIMARY KEY AUTOINCREMENT,
                     created_at_ms INTEGER NOT NULL,
                     encrypted     INTEGER NOT NULL,
                     raw_text      BLOB NOT NULL,
                     text          BLOB NOT NULL,
                     app_name      TEXT NOT NULL,
                     app_process   TEXT NOT NULL,
                     category      TEXT NOT NULL,
                     polish        TEXT NOT NULL,
                     model         TEXT NOT NULL,
                     duration_ms   INTEGER NOT NULL,
                     word_count    INTEGER NOT NULL,
                     trace         TEXT NOT NULL,
                     outcome       TEXT NOT NULL,
                     recording     TEXT
                 );
                 CREATE INDEX IF NOT EXISTS entries_by_time ON entries (created_at_ms);
                 CREATE INDEX IF NOT EXISTS entries_by_app ON entries (app_name);
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
        }
        Ok(connection)
    }

    fn failed(&self, error: rusqlite::Error) -> WrenError {
        WrenError::HistoryFailed {
            path: self.path.clone(),
            reason: error.to_string(),
        }
    }

    fn locked(&self) -> WrenError {
        WrenError::DataLocked {
            path: self.path.clone(),
            reason: "history is encrypted and no key was supplied".to_owned(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether new entries are encrypted.
    pub fn is_encrypted(&self) -> bool {
        self.cipher.is_some()
    }

    fn encode(&self, text: &str) -> Result<Vec<u8>, WrenError> {
        match &self.cipher {
            Some(cipher) => cipher.seal(text.as_bytes()),
            None => Ok(text.as_bytes().to_vec()),
        }
    }

    fn decode(&self, encrypted: bool, bytes: Vec<u8>) -> Result<String, WrenError> {
        let plain = if encrypted {
            self.cipher
                .as_ref()
                .ok_or_else(|| self.locked())?
                .open(&bytes)?
        } else {
            bytes
        };
        Ok(String::from_utf8_lossy(&plain).into_owned())
    }

    /// Records a dictation and prunes the oldest entries past the limit.
    pub fn add(&mut self, entry: &NewEntry) -> Result<Added, WrenError> {
        let raw = self.encode(&entry.raw_text)?;
        let text = self.encode(&entry.text)?;
        let trace: Vec<&str> = entry.trace.iter().map(|rule| rule.id()).collect();
        let trace = serde_json::to_string(&trace).unwrap_or_else(|_| "[]".to_owned());
        let keep = i64::try_from(self.limits.max_entries.max(1)).unwrap_or(i64::MAX);
        let encrypted = self.cipher.is_some();

        let run = |connection: &mut Connection| -> rusqlite::Result<Added> {
            let tx = connection.transaction()?;
            tx.execute(
                "INSERT INTO entries (created_at_ms, encrypted, raw_text, text, app_name, app_process,
                                      category, polish, model, duration_ms, word_count, trace, outcome)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    entry.created_at_ms,
                    encrypted,
                    raw,
                    text,
                    entry.app_name,
                    entry.app_process,
                    name_of(&entry.category),
                    name_of(&entry.polish),
                    entry.model,
                    entry.duration_ms,
                    word_count(&entry.text),
                    trace,
                    name_of(&entry.outcome),
                ],
            )?;
            let id = tx.last_insert_rowid();
            // The newest entry past the limit, and everything older, goes.
            let cutoff: Option<i64> = tx
                .query_row(
                    "SELECT id FROM entries ORDER BY id DESC LIMIT 1 OFFSET ?1",
                    [keep],
                    |row| row.get(0),
                )
                .optional()?;
            let mut pruned_recordings = Vec::new();
            if let Some(cutoff) = cutoff {
                let mut statement = tx.prepare(
                    "SELECT recording FROM entries WHERE id <= ?1 AND recording IS NOT NULL",
                )?;
                pruned_recordings = statement
                    .query_map([cutoff], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                drop(statement);
                tx.execute("DELETE FROM entries WHERE id <= ?1", [cutoff])?;
            }
            tx.commit()?;
            Ok(Added {
                id,
                pruned_recordings,
            })
        };
        run(&mut self.connection).map_err(|error| self.failed(error))
    }

    fn entry(&self, row: &Row<'_>) -> rusqlite::Result<Result<Entry, WrenError>> {
        let encrypted: bool = row.get(2)?;
        let raw: Vec<u8> = row.get(3)?;
        let text: Vec<u8> = row.get(4)?;
        let trace: String = row.get(12)?;
        let trace: Vec<String> = serde_json::from_str(&trace).unwrap_or_default();
        let (raw_text, text) = match (self.decode(encrypted, raw), self.decode(encrypted, text)) {
            (Ok(raw_text), Ok(text)) => (raw_text, text),
            (Err(error), _) | (_, Err(error)) => return Ok(Err(error)),
        };
        Ok(Ok(Entry {
            id: row.get(0)?,
            created_at_ms: row.get(1)?,
            raw_text,
            text,
            app_name: row.get(5)?,
            app_process: row.get(6)?,
            category: from_name(row.get(7)?),
            polish: from_name(row.get(8)?),
            model: row.get(9)?,
            duration_ms: row.get(10)?,
            word_count: row.get(11)?,
            trace: trace.iter().filter_map(|id| Rule::from_id(id)).collect(),
            outcome: from_name(row.get(13)?),
            recording: row.get(14)?,
        }))
    }

    /// One entry by id.
    pub fn get(&self, id: i64) -> Result<Option<Entry>, WrenError> {
        let sql = format!("SELECT {COLUMNS} FROM entries WHERE id = ?1");
        self.connection
            .query_row(&sql, [id], |row| self.entry(row))
            .optional()
            .map_err(|error| self.failed(error))?
            .transpose()
    }

    /// A page of entries, newest first.
    ///
    /// The text filter is applied after decryption, in memory: the database cannot search
    /// encrypted text, and the history is small enough that this takes a few milliseconds.
    pub fn page(&self, query: &Query) -> Result<Page, WrenError> {
        let limit = query.limit.clamp(1, 1_000);
        let needle = query
            .text
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_lowercase);
        let app = query.app.as_deref().filter(|app| !app.is_empty());
        let sql = format!(
            "SELECT {COLUMNS} FROM entries
             WHERE (?1 IS NULL OR id < ?1) AND (?2 IS NULL OR app_name = ?2)
             ORDER BY id DESC"
        );
        let mut statement = self.connection.prepare(&sql).map_err(|e| self.failed(e))?;
        let mut rows = statement
            .query(params![query.before_id, app])
            .map_err(|e| self.failed(e))?;

        let mut entries = Vec::new();
        let mut more = false;
        while let Some(row) = rows.next().map_err(|e| self.failed(e))? {
            let entry = self.entry(row).map_err(|e| self.failed(e))??;
            let matches = needle.as_deref().is_none_or(|needle| {
                entry.text.to_lowercase().contains(needle)
                    || entry.raw_text.to_lowercase().contains(needle)
            });
            if !matches {
                continue;
            }
            if entries.len() == limit {
                more = true;
                break;
            }
            entries.push(entry);
        }
        let next_before_id = entries.last().map(|entry| entry.id).filter(|_| more);
        Ok(Page {
            entries,
            next_before_id,
        })
    }

    /// Number of entries.
    pub fn count(&self) -> Result<u64, WrenError> {
        self.connection
            .query_row("SELECT COUNT(*) FROM entries", [], |row| {
                row.get::<_, i64>(0)
            })
            .map(unsigned)
            .map_err(|error| self.failed(error))
    }

    /// Names of the apps that have entries, most used first. For the filter list.
    pub fn apps(&self) -> Result<Vec<String>, WrenError> {
        let run = || -> rusqlite::Result<Vec<String>> {
            let mut statement = self.connection.prepare(
                "SELECT app_name FROM entries WHERE app_name <> ''
                 GROUP BY app_name ORDER BY COUNT(*) DESC, app_name",
            )?;
            let names = statement.query_map([], |row| row.get(0))?.collect();
            names
        };
        run().map_err(|error| self.failed(error))
    }

    /// Totals for entries dictated at or after `since_ms`.
    pub fn stats(&self, since_ms: i64) -> Result<Stats, WrenError> {
        self.connection
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(word_count), 0), COALESCE(SUM(duration_ms), 0)
                 FROM entries WHERE created_at_ms >= ?1",
                [since_ms],
                |row| {
                    Ok(Stats {
                        dictations: unsigned(row.get(0)?),
                        words: unsigned(row.get(1)?),
                        duration_ms: unsigned(row.get(2)?),
                    })
                },
            )
            .map_err(|error| self.failed(error))
    }

    /// Totals for entries dictated in `[from_ms, to_ms)`. The app asks for one range per
    /// local calendar day; the store does not know the time zone.
    pub fn stats_between(&self, from_ms: i64, to_ms: i64) -> Result<Stats, WrenError> {
        self.connection
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(word_count), 0), COALESCE(SUM(duration_ms), 0)
                 FROM entries WHERE created_at_ms >= ?1 AND created_at_ms < ?2",
                [from_ms, to_ms],
                |row| {
                    Ok(Stats {
                        dictations: unsigned(row.get(0)?),
                        words: unsigned(row.get(1)?),
                        duration_ms: unsigned(row.get(2)?),
                    })
                },
            )
            .map_err(|error| self.failed(error))
    }

    /// Flushes the journal into the database so deleted text does not linger there.
    fn settle(&self) {
        let result: rusqlite::Result<()> =
            self.connection
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        if let Err(error) = result {
            tracing::debug!(%error, "history checkpoint skipped");
        }
    }

    /// Deletes one entry.
    pub fn delete(&mut self, id: i64) -> Result<Deleted, WrenError> {
        let run = |connection: &mut Connection| -> rusqlite::Result<Deleted> {
            let tx = connection.transaction()?;
            let recording: Option<Option<String>> = tx
                .query_row("SELECT recording FROM entries WHERE id = ?1", [id], |row| {
                    row.get(0)
                })
                .optional()?;
            tx.execute("DELETE FROM entries WHERE id = ?1", [id])?;
            tx.commit()?;
            Ok(Deleted {
                existed: recording.is_some(),
                recording: recording.flatten(),
            })
        };
        let deleted = run(&mut self.connection).map_err(|error| self.failed(error))?;
        self.settle();
        Ok(deleted)
    }

    /// Deletes every entry and returns how many there were. The freed space is overwritten
    /// and given back, so the text cannot be read out of the file afterwards.
    pub fn clear(&mut self) -> Result<u64, WrenError> {
        let removed = self
            .connection
            .execute("DELETE FROM entries", [])
            .map_err(|error| self.failed(error))?;
        self.settle();
        self.connection
            .execute_batch("VACUUM")
            .map_err(|error| self.failed(error))?;
        self.settle();
        Ok(removed as u64)
    }

    /// Notes which file holds an entry's recording, or that it has none.
    pub fn set_recording(&mut self, id: i64, recording: Option<&str>) -> Result<(), WrenError> {
        self.connection
            .execute(
                "UPDATE entries SET recording = ?2 WHERE id = ?1",
                params![id, recording],
            )
            .map(|_| ())
            .map_err(|error| self.failed(error))
    }

    /// Forgets recordings that no longer exist. Returns how many entries were updated.
    pub fn forget_recordings(&mut self, names: &[String]) -> Result<usize, WrenError> {
        let run = |connection: &mut Connection| -> rusqlite::Result<usize> {
            let tx = connection.transaction()?;
            let mut updated = 0;
            for name in names {
                updated += tx.execute(
                    "UPDATE entries SET recording = NULL WHERE recording = ?1 COLLATE NOCASE",
                    [name],
                )?;
            }
            tx.commit()?;
            Ok(updated)
        };
        run(&mut self.connection).map_err(|error| self.failed(error))
    }

    /// Switches encryption on (with a cipher) or off (`None`) and rewrites existing entries to
    /// match, in one transaction. The current cipher must be able to read what is stored.
    pub fn set_cipher(&mut self, cipher: Option<Cipher>) -> Result<(), WrenError> {
        let target = cipher.is_some();
        let rows = {
            let run = || -> rusqlite::Result<Vec<StoredText>> {
                let mut statement = self
                    .connection
                    .prepare("SELECT id, encrypted, raw_text, text FROM entries")?;
                let rows = statement
                    .query_map([], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .collect();
                rows
            };
            run().map_err(|error| self.failed(error))?
        };

        // Decode everything with the current key before changing anything.
        let mut rewritten = Vec::with_capacity(rows.len());
        for (id, encrypted, raw, text) in rows {
            let raw = self.decode(encrypted, raw)?;
            let text = self.decode(encrypted, text)?;
            let seal = |plain: String| match &cipher {
                Some(cipher) => cipher.seal(plain.as_bytes()),
                None => Ok(plain.into_bytes()),
            };
            rewritten.push((id, seal(raw)?, seal(text)?));
        }

        let run = |connection: &mut Connection| -> rusqlite::Result<()> {
            let tx = connection.transaction()?;
            for (id, raw, text) in &rewritten {
                tx.execute(
                    "UPDATE entries SET encrypted = ?2, raw_text = ?3, text = ?4 WHERE id = ?1",
                    params![id, target, raw, text],
                )?;
            }
            tx.commit()
        };
        run(&mut self.connection).map_err(|error| self.failed(error))?;
        self.cipher = cipher;
        self.settle();
        if target {
            // Rewriting the rows leaves their old, readable text in free pages until they
            // are reused; rebuild the file so none of it is left on disk.
            self.connection
                .execute_batch("VACUUM")
                .map_err(|error| self.failed(error))?;
            self.settle();
        }
        Ok(())
    }

    /// Whether any entry's text is stored the other way round from `encrypted` (left over
    /// from a switch that did not finish).
    pub fn has_text_stored_as(&self, encrypted: bool) -> Result<bool, WrenError> {
        self.connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM entries WHERE encrypted = ?1)",
                [encrypted],
                |row| row.get(0),
            )
            .map_err(|error| self.failed(error))
    }
}

/// A row's id, whether its text is encrypted, and the stored spoken and formatted text.
type StoredText = (i64, bool, Vec<u8>, Vec<u8>);

enum Problem {
    Sqlite(rusqlite::Error),
    /// The database's layout version is newer than this build's.
    Newer(u32),
}

impl From<rusqlite::Error> for Problem {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

fn newer(path: &Path, found: u32) -> WrenError {
    WrenError::NewerData {
        path: path.to_path_buf(),
        found,
        supported: HISTORY_VERSION,
    }
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use crate::crypto::testing::FakeProtector;

    use super::*;

    fn entry(text: &str, app: &str, at: i64) -> NewEntry {
        NewEntry {
            created_at_ms: at,
            raw_text: text.to_lowercase(),
            text: text.to_owned(),
            app_name: app.to_owned(),
            app_process: format!("{}.exe", app.to_lowercase()),
            category: Category::ChatMessage,
            polish: PolishLevel::Clean,
            model: "test-model".to_owned(),
            duration_ms: 2_000,
            trace: vec![Rule::Filler, Rule::Numbers],
            outcome: Outcome::Inserted,
        }
    }

    fn open(dir: &Path) -> History {
        let opened = History::open(&dir.join("history.db"), None, Limits::default()).expect("open");
        assert!(opened.recovered_from.is_none());
        opened.history
    }

    fn cipher(dir: &Path, user: u8) -> Cipher {
        Cipher::load_or_create(&dir.join("history.key"), &FakeProtector { user }).expect("cipher")
    }

    #[test]
    fn fresh_history_is_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let history = open(dir.path());
        assert_eq!(history.count().expect("count"), 0);
        assert!(history
            .page(&Query::default())
            .expect("page")
            .entries
            .is_empty());
        assert_eq!(history.stats(0).expect("stats"), Stats::default());
        assert!(history.apps().expect("apps").is_empty());
    }

    #[test]
    fn entries_round_trip_and_survive_reopening() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut history = open(dir.path());
        let mut new = entry("Sounds good, I'll push the fix after lunch", "Slack", 1_000);
        new.outcome = Outcome::NotInserted;
        let added = history.add(&new).expect("add");
        assert!(added.pruned_recordings.is_empty());
        drop(history);

        let history = open(dir.path());
        let got = history.get(added.id).expect("get").expect("exists");
        assert_eq!(got.text, new.text);
        assert_eq!(got.raw_text, new.raw_text);
        assert_eq!(got.app_name, "Slack");
        assert_eq!(got.category, Category::ChatMessage);
        assert_eq!(got.trace, vec![Rule::Filler, Rule::Numbers]);
        assert_eq!(got.outcome, Outcome::NotInserted);
        assert_eq!(got.word_count, 8);
        assert_eq!(got.recording, None);
        assert!(history.get(added.id + 1).expect("get").is_none());
    }

    #[test]
    fn paging_search_and_app_filter() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut history = open(dir.path());
        for i in 0..25 {
            let app = if i % 5 == 0 { "Outlook" } else { "Slack" };
            let text = if i % 2 == 0 {
                format!("Budget review {i}")
            } else {
                format!("Lunch plans {i}")
            };
            history.add(&entry(&text, app, i)).expect("add");
        }

        // Pages walk from newest to oldest without gaps or repeats.
        let mut seen = Vec::new();
        let mut query = Query {
            limit: 10,
            ..Query::default()
        };
        loop {
            let page = history.page(&query).expect("page");
            seen.extend(page.entries.iter().map(|e| e.id));
            match page.next_before_id {
                Some(next) => query.before_id = Some(next),
                None => break,
            }
        }
        assert_eq!(seen.len(), 25);
        assert!(
            seen.windows(2).all(|pair| pair[0] > pair[1]),
            "newest first, no repeats"
        );

        let found = history
            .page(&Query {
                text: Some("  BUDGET ".to_owned()),
                limit: 100,
                ..Query::default()
            })
            .expect("search");
        assert_eq!(found.entries.len(), 13);
        assert!(found.next_before_id.is_none());

        // Search also looks at what was heard, and pages correctly.
        let first = history
            .page(&Query {
                text: Some("lunch plans".to_owned()),
                limit: 5,
                ..Query::default()
            })
            .expect("search");
        assert_eq!(first.entries.len(), 5);
        let rest = history
            .page(&Query {
                text: Some("lunch plans".to_owned()),
                limit: 100,
                before_id: first.next_before_id,
                ..Query::default()
            })
            .expect("search");
        assert_eq!(first.entries.len() + rest.entries.len(), 12);

        let outlook = history
            .page(&Query {
                app: Some("Outlook".to_owned()),
                limit: 100,
                ..Query::default()
            })
            .expect("filter");
        assert_eq!(outlook.entries.len(), 5);
        let both = history
            .page(&Query {
                app: Some("Outlook".to_owned()),
                text: Some("budget".to_owned()),
                limit: 100,
                ..Query::default()
            })
            .expect("filter");
        assert_eq!(both.entries.len(), 3);
        assert_eq!(history.apps().expect("apps"), ["Slack", "Outlook"]);
        let none = history
            .page(&Query {
                text: Some("no such words".to_owned()),
                ..Query::default()
            })
            .expect("search");
        assert!(none.entries.is_empty() && none.next_before_id.is_none());
    }

    #[test]
    fn search_text_is_literal() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut history = open(dir.path());
        history
            .add(&entry("100% done_ok", "Notes", 1))
            .expect("add");
        history
            .add(&entry("nothing special", "Notes", 2))
            .expect("add");
        for (needle, expected) in [
            ("%", 1),
            ("_", 1),
            ("'; DROP TABLE entries; --", 0),
            ("", 2),
        ] {
            let page = history
                .page(&Query {
                    text: Some(needle.to_owned()),
                    ..Query::default()
                })
                .expect("search");
            assert_eq!(page.entries.len(), expected, "{needle:?}");
        }
        assert_eq!(history.count().expect("count"), 2);
    }

    #[test]
    fn delete_one_entry() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut history = open(dir.path());
        let a = history.add(&entry("first", "Notes", 1)).expect("add").id;
        let b = history.add(&entry("second", "Notes", 2)).expect("add").id;
        history.set_recording(a, Some("wren-1.wav")).expect("set");
        let deleted = history.delete(a).expect("delete");
        assert!(deleted.existed);
        assert_eq!(deleted.recording.as_deref(), Some("wren-1.wav"));
        assert!(history.get(a).expect("get").is_none());
        assert!(history.get(b).expect("get").is_some());
        let again = history.delete(a).expect("delete again");
        assert!(!again.existed && again.recording.is_none());
    }

    #[test]
    fn oldest_entries_are_pruned_automatically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let limits = Limits { max_entries: 5 };
        let mut history = History::open(&dir.path().join("history.db"), None, limits)
            .expect("open")
            .history;
        let mut pruned = Vec::new();
        for i in 0..12 {
            let added = history
                .add(&entry(&format!("entry {i}"), "Notes", i))
                .expect("add");
            history
                .set_recording(added.id, Some(&format!("wren-{}.wav", added.id)))
                .expect("set");
            pruned.extend(added.pruned_recordings);
        }
        assert_eq!(history.count().expect("count"), 5);
        let page = history.page(&Query::default()).expect("page");
        let texts: Vec<_> = page.entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(
            texts,
            ["entry 11", "entry 10", "entry 9", "entry 8", "entry 7"]
        );
        // The recordings of pruned entries are handed back for deletion.
        assert_eq!(pruned.len(), 7);
        assert_eq!(pruned[0], "wren-1.wav");
    }

    #[test]
    fn many_entries_stay_fast_and_bounded() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut history = open(dir.path());
        let long = "word ".repeat(400);
        for i in 0..2_000 {
            history
                .add(&entry(&long, "Notes", i))
                .expect("add never fails as history grows");
        }
        assert_eq!(history.count().expect("count"), 2_000);
        assert_eq!(
            history.page(&Query::default()).expect("page").entries.len(),
            50
        );
        let stats = history.stats(1_000).expect("stats");
        assert_eq!(stats.dictations, 1_000);
        assert_eq!(stats.words, 400_000);
        assert_eq!(stats.duration_ms, 2_000_000);
    }

    #[test]
    fn stats_between_counts_only_the_range() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut history = open(dir.path());
        for at in [100, 199, 200, 299, 300] {
            history
                .add(&entry("one two three", "Notes", at))
                .expect("add");
        }
        let day = history.stats_between(200, 300).expect("stats");
        assert_eq!(day.dictations, 2);
        assert_eq!(day.words, 6);
        assert_eq!(
            history.stats_between(400, 500).expect("stats").dictations,
            0
        );
    }

    #[test]
    fn clear_removes_the_text_from_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.db");
        let mut history = open(dir.path());
        for i in 0..50 {
            history
                .add(&entry(&format!("zebracrossing secret {i}"), "Notes", i))
                .expect("add");
        }
        assert_eq!(history.clear().expect("clear"), 50);
        assert_eq!(history.count().expect("count"), 0);
        drop(history);
        for name in ["history.db", "history.db-wal"] {
            if let Ok(bytes) = std::fs::read(dir.path().join(name)) {
                assert!(
                    !bytes.windows(13).any(|w| w == b"zebracrossing"),
                    "cleared text is still readable in {name}"
                );
            }
        }
        assert!(path.exists());
    }

    #[test]
    fn damaged_database_is_kept_and_history_starts_again() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.db");
        std::fs::write(&path, "garbled, not a database at all").expect("write");
        let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let opened =
            History::open_at(&path, None, Limits::default(), now).expect("open must recover");
        let kept = opened.recovered_from.expect("the damaged file was kept");
        assert_eq!(
            std::fs::read_to_string(&kept).expect("kept"),
            "garbled, not a database at all"
        );
        let mut history = opened.history;
        assert_eq!(history.count().expect("count"), 0, "no invented records");
        history.add(&entry("works again", "Notes", 1)).expect("add");
    }

    #[test]
    fn truncated_database_is_also_recovered() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.db");
        {
            let mut history = open(dir.path());
            for i in 0..200 {
                history
                    .add(&entry(&"long text ".repeat(50), "Notes", i))
                    .expect("add");
            }
            history.settle();
        }
        let bytes = std::fs::read(&path).expect("read");
        std::fs::write(&path, &bytes[..bytes.len() / 3]).expect("truncate");
        let _ = std::fs::remove_file(dir.path().join("history.db-wal"));
        let _ = std::fs::remove_file(dir.path().join("history.db-shm"));
        let opened = History::open(&path, None, Limits::default()).expect("open must recover");
        assert!(opened.recovered_from.is_some());
        assert_eq!(opened.history.count().expect("count"), 0);
    }

    #[test]
    fn newer_database_is_refused_untouched() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.db");
        drop(open(dir.path()));
        Connection::open(&path)
            .and_then(|c| c.pragma_update(None, "user_version", 99))
            .expect("bump version");
        let error = History::open(&path, None, Limits::default()).expect_err("newer");
        assert_eq!(error.code(), "newer_data");
        assert!(path.exists());
    }

    #[test]
    fn unopenable_location_is_an_error_value() {
        let dir = tempfile::tempdir().expect("tempdir");
        // A folder where the database file should be.
        let path = dir.path().join("history.db");
        std::fs::create_dir(&path).expect("mkdir");
        let error = History::open(&path, None, Limits::default()).expect_err("must fail");
        assert_eq!(error.code(), "history_failed");
        assert!(path.is_dir(), "the folder was not moved or deleted");
    }

    #[test]
    fn encrypted_history_hides_text_on_disk_but_still_searches() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.db");
        let mut history = History::open(&path, Some(cipher(dir.path(), 7)), Limits::default())
            .expect("open")
            .history;
        assert!(history.is_encrypted());
        history
            .add(&entry("The zebracrossing budget is approved", "Outlook", 1))
            .expect("add");
        history
            .add(&entry("Lunch at noon", "Slack", 2))
            .expect("add");

        let found = history
            .page(&Query {
                text: Some("ZEBRAcrossing".to_owned()),
                ..Query::default()
            })
            .expect("search");
        assert_eq!(found.entries.len(), 1);
        assert_eq!(
            found.entries[0].text,
            "The zebracrossing budget is approved"
        );
        history.settle();
        drop(history);

        for name in ["history.db", "history.db-wal"] {
            if let Ok(bytes) = std::fs::read(dir.path().join(name)) {
                assert!(
                    !bytes.windows(13).any(|w| w == b"zebracrossing"),
                    "plain text in {name}"
                );
            }
        }

        // Without the key, or with another account's key, the text cannot be read.
        let no_key = History::open(&path, None, Limits::default())
            .expect("open")
            .history;
        assert_eq!(
            no_key.page(&Query::default()).expect_err("locked").code(),
            "data_locked"
        );
        assert_eq!(no_key.count().expect("count still works"), 2);
        drop(no_key);
        let other_dir = tempfile::tempdir().expect("tempdir");
        let wrong = History::open(&path, Some(cipher(other_dir.path(), 9)), Limits::default())
            .expect("open")
            .history;
        assert_eq!(
            wrong.page(&Query::default()).expect_err("locked").code(),
            "data_locked"
        );
    }

    #[test]
    fn encryption_can_be_switched_on_and_off() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.db");
        let mut history = open(dir.path());
        history
            .add(&entry("zebracrossing one", "Notes", 1))
            .expect("add");
        history
            .add(&entry("zebracrossing two", "Notes", 2))
            .expect("add");

        let contains_plain = |dir: &Path| {
            ["history.db", "history.db-wal"].iter().any(|name| {
                std::fs::read(dir.join(name))
                    .is_ok_and(|bytes| bytes.windows(13).any(|w| w == b"zebracrossing"))
            })
        };
        history.settle();
        assert!(contains_plain(dir.path()));

        let key = cipher(dir.path(), 7);
        history.set_cipher(Some(key.clone())).expect("encrypt");
        history
            .add(&entry("zebracrossing three", "Notes", 3))
            .expect("add");
        assert!(
            !contains_plain(dir.path()),
            "plain text left after switching encryption on"
        );
        let texts: Vec<_> = history
            .page(&Query::default())
            .expect("page")
            .entries
            .into_iter()
            .map(|e| e.text)
            .collect();
        assert_eq!(
            texts,
            [
                "zebracrossing three",
                "zebracrossing two",
                "zebracrossing one"
            ]
        );

        history.set_cipher(None).expect("decrypt");
        drop(history);
        let reopened = History::open(&path, None, Limits::default())
            .expect("open")
            .history;
        assert_eq!(
            reopened
                .page(&Query::default())
                .expect("page")
                .entries
                .len(),
            3
        );

        // Switching with a key that cannot read the stored rows changes nothing.
        let mut locked = History::open(&path, None, Limits::default())
            .expect("open")
            .history;
        locked.set_cipher(Some(key)).expect("encrypt");
        drop(locked);
        let mut without_key = History::open(&path, None, Limits::default())
            .expect("open")
            .history;
        assert_eq!(
            without_key.set_cipher(None).expect_err("locked").code(),
            "data_locked"
        );
    }

    #[test]
    fn forget_recordings_repairs_references() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut history = open(dir.path());
        let a = history.add(&entry("a", "Notes", 1)).expect("add").id;
        let b = history.add(&entry("b", "Notes", 2)).expect("add").id;
        history.set_recording(a, Some("wren-1.wav")).expect("set");
        history.set_recording(b, Some("wren-2.wav")).expect("set");
        let updated = history
            .forget_recordings(&["WREN-1.WAV".to_owned(), "missing.wav".to_owned()])
            .expect("forget");
        assert_eq!(updated, 1);
        assert_eq!(history.get(a).expect("get").expect("a").recording, None);
        assert_eq!(
            history
                .get(b)
                .expect("get")
                .expect("b")
                .recording
                .as_deref(),
            Some("wren-2.wav")
        );
    }
}
