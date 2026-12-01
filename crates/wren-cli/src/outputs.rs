//! Where transcripts are written, and writing them safely (finding I5).
//!
//! 1. **Plan** every output of the batch before any work: inputs exist and are audio, no two
//!    outputs share a name (or an input's name), and nothing would be replaced without
//!    `--force`, or replaced at all if that would mean replacing an old backup.
//! 2. Transcribe the whole batch into memory (the caller). A failure there writes nothing.
//! 3. **Commit** at the end: each file is written to a temporary file in its folder and
//!    moved into place. A new file never replaces one that appeared in the meantime. With
//!    `--force`, the old file is first copied to `<name>.bak`, which must not exist. If any
//!    step fails, what this batch already wrote is undone, so a retry finds the folder as
//!    it was.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use wren_core::WrenError;
use wren_store::export::ExportFormat;

use crate::args::Transcribe;

/// One input and the files it will produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub input: PathBuf,
    pub outputs: Vec<(ExportFormat, PathBuf)>,
}

/// A rendered file waiting to be written.
#[derive(Debug, Clone)]
pub struct Staged {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

/// `notes.md` → `notes.md.bak`.
pub fn backup_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    PathBuf::from(name)
}

/// File names compare without case on Windows.
fn key(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// Whether `path` may be written: free, or replaceable with `--force` and a free backup name.
pub fn check_free(path: &Path, force: bool) -> Result<(), WrenError> {
    if !exists(path) {
        return Ok(());
    }
    // Never replaced, even with `--force`: a folder, and a link (replacing it would copy
    // whatever it points at into the backup and could write somewhere else entirely).
    let link = wren_store::files::is_link(path).unwrap_or(true);
    if !force || path.is_dir() || link {
        return Err(WrenError::OutputExists {
            path: path.to_owned(),
        });
    }
    let backup = backup_of(path);
    if exists(&backup) {
        return Err(WrenError::BackupExists { path: backup });
    }
    Ok(())
}

/// Checks the whole batch and works out every output path. Touches nothing.
pub fn plan(t: &Transcribe) -> Result<Vec<Planned>, WrenError> {
    let formats = if t.formats.is_empty() {
        vec![ExportFormat::Text]
    } else {
        t.formats.clone()
    };
    let out_dir = match &t.out_dir {
        Some(dir) => {
            let dir = absolute(dir)?;
            if !dir.is_dir() {
                return Err(WrenError::Io {
                    context: "use the output folder",
                    path: dir,
                    source: io::Error::new(io::ErrorKind::NotFound, "not a folder"),
                });
            }
            Some(dir)
        }
        None => None,
    };

    let mut inputs = Vec::new();
    for input in &t.inputs {
        let input = absolute(input)?;
        if !input.is_file() {
            return Err(WrenError::Io {
                context: "find the audio file",
                path: input,
                source: io::Error::new(io::ErrorKind::NotFound, "no such file"),
            });
        }
        let ext = input
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !wren_audio::SUPPORTED_EXTENSIONS.contains(&ext.as_str()) {
            return Err(WrenError::AudioFormatUnsupported { path: input });
        }
        inputs.push(input);
    }

    let input_keys: HashSet<String> = inputs.iter().map(|p| key(p)).collect();
    let mut seen = HashSet::new();
    let mut planned = Vec::new();
    for input in inputs {
        let folder = match &out_dir {
            Some(dir) => dir.clone(),
            None => input.parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        let stem = input.file_stem().unwrap_or_default().to_owned();
        let mut outputs = Vec::new();
        for &format in &formats {
            let mut name = stem.clone();
            name.push(".");
            name.push(format.extension());
            let path = folder.join(name);
            let k = key(&path);
            if input_keys.contains(&k) || !seen.insert(k) {
                return Err(WrenError::OutputCollision { path });
            }
            check_free(&path, t.force)?;
            outputs.push((format, path));
        }
        planned.push(Planned { input, outputs });
    }
    Ok(planned)
}

fn absolute(path: &Path) -> Result<PathBuf, WrenError> {
    std::path::absolute(path).map_err(|source| WrenError::Io {
        context: "resolve the path",
        path: path.to_owned(),
        source,
    })
}

/// What one commit step did, so it can be undone.
enum Step {
    Created(PathBuf),
    Replaced { path: PathBuf, backup: PathBuf },
}

/// Writes every staged file, or none: on failure, files this call wrote are removed and
/// replaced files restored from their backups. Returns the paths written.
pub fn commit(staged: &[Staged], force: bool) -> Result<Vec<PathBuf>, WrenError> {
    let mut done = Vec::new();
    for file in staged {
        if let Err(error) = commit_one(file, force, &mut done) {
            rollback(done);
            return Err(error);
        }
    }
    Ok(staged.iter().map(|s| s.path.clone()).collect())
}

fn io_error<'a>(context: &'static str, path: &'a Path) -> impl Fn(io::Error) -> WrenError + 'a {
    move |source| WrenError::Io {
        context,
        path: path.to_owned(),
        source,
    }
}

fn commit_one(file: &Staged, force: bool, done: &mut Vec<Step>) -> Result<(), WrenError> {
    let path = &file.path;
    // Checked again: something may have appeared while the batch was transcribed.
    check_free(path, force)?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut temp = tempfile::Builder::new()
        .prefix(".wren-")
        .suffix(".tmp")
        .tempfile_in(folder)
        .map_err(io_error("write the transcript", path))?;
    temp.write_all(&file.bytes)
        .and_then(|()| temp.as_file().sync_all())
        .map_err(io_error("write the transcript", path))?;

    if exists(path) {
        // `--force`: keep the old file as the backup first. `create_new` never replaces
        // a backup that appeared in the meantime.
        let backup = backup_of(path);
        copy_new(path, &backup).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                WrenError::BackupExists {
                    path: backup.clone(),
                }
            } else {
                io_error("back up the old file", path)(e)
            }
        })?;
        if let Err(e) = temp.persist(path) {
            let _ = fs::remove_file(&backup);
            return Err(io_error("replace the old file", path)(e.error));
        }
        done.push(Step::Replaced {
            path: path.clone(),
            backup,
        });
    } else {
        temp.persist_noclobber(path).map_err(|e| {
            if e.error.kind() == io::ErrorKind::AlreadyExists {
                WrenError::OutputExists { path: path.clone() }
            } else {
                io_error("save the transcript", path)(e.error)
            }
        })?;
        done.push(Step::Created(path.clone()));
    }
    Ok(())
}

/// Copies `from` to a new file `to`; fails if `to` exists.
fn copy_new(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = fs::File::open(from)?;
    let mut target = OpenOptions::new().write(true).create_new(true).open(to)?;
    let copied = io::copy(&mut source, &mut target).and_then(|_| target.sync_all());
    if copied.is_err() {
        drop(target);
        let _ = fs::remove_file(to);
    }
    copied
}

fn rollback(done: Vec<Step>) {
    for step in done.into_iter().rev() {
        let result = match &step {
            Step::Created(path) => fs::remove_file(path),
            Step::Replaced { path, backup } => fs::rename(backup, path),
        };
        if let Err(error) = result {
            tracing::warn!(kind = ?error.kind(), "could not undo a partly written batch");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"))
    }

    fn write(path: &Path, text: &str) {
        fs::write(path, text).unwrap_or_else(|e| panic!("{e}"));
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn t(inputs: &[&Path], formats: &[ExportFormat], force: bool) -> Transcribe {
        Transcribe {
            inputs: inputs.iter().map(|p| p.to_path_buf()).collect(),
            formats: formats.to_vec(),
            force,
            ..Transcribe::default()
        }
    }

    fn staged(path: &Path, text: &str) -> Staged {
        Staged {
            path: path.to_owned(),
            bytes: text.as_bytes().to_vec(),
        }
    }

    #[test]
    fn plans_names_beside_the_input_or_in_out_dir() {
        let d = dir();
        let talk = d.path().join("talk.wav");
        write(&talk, "x");
        let p = plan(&t(&[&talk], &[], false)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            p[0].outputs,
            vec![(ExportFormat::Text, d.path().join("talk.txt"))]
        );

        let out = d.path().join("out");
        fs::create_dir(&out).unwrap_or_else(|e| panic!("{e}"));
        let mut job = t(&[&talk], &[ExportFormat::Srt, ExportFormat::Json], false);
        job.out_dir = Some(out.clone());
        let p = plan(&job).unwrap_or_else(|e| panic!("{e}"));
        let paths: Vec<_> = p[0].outputs.iter().map(|(_, p)| p.clone()).collect();
        assert_eq!(paths, vec![out.join("talk.srt"), out.join("talk.json")]);

        job.out_dir = Some(d.path().join("missing"));
        assert!(matches!(plan(&job), Err(WrenError::Io { .. })));
    }

    #[test]
    fn refuses_missing_and_unsupported_inputs() {
        let d = dir();
        let missing = d.path().join("nope.wav");
        assert!(matches!(
            plan(&t(&[&missing], &[], false)),
            Err(WrenError::Io { .. })
        ));
        let doc = d.path().join("notes.docx");
        write(&doc, "x");
        assert!(matches!(
            plan(&t(&[&doc], &[], false)),
            Err(WrenError::AudioFormatUnsupported { .. })
        ));
    }

    // I5: two inputs of one batch must not write the same file.
    #[test]
    fn refuses_collisions_inside_the_batch() {
        let d = dir();
        let a = d.path().join("talk.wav");
        let b = d.path().join("TALK.mp3");
        write(&a, "x");
        write(&b, "x");
        let e = plan(&t(&[&a, &b], &[], false)).err();
        if cfg!(windows) {
            assert!(
                matches!(e, Some(WrenError::OutputCollision { .. })),
                "{e:?}"
            );
        }
        let e = plan(&t(&[&a, &a], &[], false)).err();
        assert!(
            matches!(e, Some(WrenError::OutputCollision { .. })),
            "{e:?}"
        );
    }

    // Legacy regression check "CLI preflight protects an entire batch from collisions".
    #[test]
    fn existing_output_needs_force_and_a_free_backup_name() {
        let d = dir();
        let talk = d.path().join("talk.wav");
        write(&talk, "x");
        let srt = d.path().join("talk.srt");
        write(&srt, "existing subtitles");
        assert!(matches!(
            plan(&t(&[&talk], &[ExportFormat::Srt], false)),
            Err(WrenError::OutputExists { .. })
        ));
        assert!(plan(&t(&[&talk], &[ExportFormat::Srt], true)).is_ok());
        write(&backup_of(&srt), "older backup");
        assert!(matches!(
            plan(&t(&[&talk], &[ExportFormat::Srt], true)),
            Err(WrenError::BackupExists { .. })
        ));
        assert_eq!(read(&srt), "existing subtitles");
    }

    #[test]
    fn a_link_is_never_replaced_even_with_force() {
        let d = dir();
        let talk = d.path().join("talk.wav");
        write(&talk, "x");
        let elsewhere = d.path().join("elsewhere.txt");
        write(&elsewhere, "someone else's file");
        let srt = d.path().join("talk.srt");
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&elsewhere, &srt);
        #[cfg(not(windows))]
        let made = std::os::unix::fs::symlink(&elsewhere, &srt);
        if made.is_err() {
            // Windows only lets some accounts create symbolic links (developer mode or an
            // administrator); without one there is nothing to test here.
            eprintln!("skipped: this account cannot create a symbolic link");
            return;
        }
        assert!(matches!(
            plan(&t(&[&talk], &[ExportFormat::Srt], true)),
            Err(WrenError::OutputExists { .. })
        ));
        assert!(matches!(
            check_free(&srt, true),
            Err(WrenError::OutputExists { .. })
        ));
        assert_eq!(read(&elsewhere), "someone else's file");
        assert!(!exists(&backup_of(&srt)));
    }

    // Legacy regression check "export refuses overwrite and explicit force preserves backup".
    #[test]
    fn commit_refuses_overwrite_and_force_keeps_a_backup() {
        let d = dir();
        let md = d.path().join("notes.md");
        write(&md, "user document");
        assert!(matches!(
            commit(&[staged(&md, "replacement")], false),
            Err(WrenError::OutputExists { .. })
        ));
        assert_eq!(read(&md), "user document");

        commit(&[staged(&md, "replacement")], true).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(read(&md), "replacement");
        assert_eq!(read(&backup_of(&md)), "user document");

        // I5: running it again must not destroy the user's document in the backup.
        assert!(matches!(
            commit(&[staged(&md, "third")], true),
            Err(WrenError::BackupExists { .. })
        ));
        assert_eq!(read(&md), "replacement");
        assert_eq!(read(&backup_of(&md)), "user document");
    }

    // I5: a batch that fails part-way leaves nothing behind that would block the retry.
    #[test]
    fn failed_commit_is_undone() {
        let d = dir();
        let first = d.path().join("a.txt");
        let replaced = d.path().join("b.txt");
        write(&replaced, "original b");
        let impossible = d.path().join("no such folder").join("c.txt");
        let result = commit(
            &[
                staged(&first, "new a"),
                staged(&replaced, "new b"),
                staged(&impossible, "new c"),
            ],
            true,
        );
        assert!(result.is_err());
        assert!(!first.exists(), "created file must be removed");
        assert_eq!(
            read(&replaced),
            "original b",
            "replaced file must be restored"
        );
        assert!(!backup_of(&replaced).exists(), "backup must be moved back");
        let left: Vec<_> = fs::read_dir(d.path())
            .unwrap_or_else(|e| panic!("{e}"))
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            left,
            vec!["b.txt".to_owned()],
            "no temporary files left: {left:?}"
        );

        // The retry succeeds.
        let ok = commit(&[staged(&first, "new a"), staged(&replaced, "new b")], true);
        assert!(ok.is_ok());
        assert_eq!(read(&first), "new a");
        assert_eq!(read(&replaced), "new b");
    }

    #[test]
    fn a_file_that_appears_during_the_batch_is_not_replaced() {
        let d = dir();
        let out = d.path().join("talk.txt");
        // Planned while free; someone creates it before the commit.
        write(&out, "appeared meanwhile");
        assert!(matches!(
            commit(&[staged(&out, "transcript")], false),
            Err(WrenError::OutputExists { .. })
        ));
        assert_eq!(read(&out), "appeared meanwhile");
    }
}
