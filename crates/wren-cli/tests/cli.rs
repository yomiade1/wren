//! Runs the real `wren-cli` binary: exit codes, messages, preflight, the named pipe to a
//! (test) app, and a real transcription when the bundled model is present.
//!
//! The model test is skipped when the model is missing unless `WREN_REQUIRE_MODEL=1` (CI).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_wren-cli");

fn wren_cli(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(BIN)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("run wren-cli: {e}"))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

struct Dir {
    tmp: tempfile::TempDir,
}

impl Dir {
    fn new() -> Self {
        Self {
            tmp: tempfile::tempdir().unwrap_or_else(|e| panic!("{e}")),
        }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }
    fn data(&self) -> PathBuf {
        self.path("data")
    }
}

fn os<T: AsRef<std::ffi::OsStr> + ?Sized>(s: &T) -> &std::ffi::OsStr {
    s.as_ref()
}

/// Half a second of silence as a WAV file.
fn silence(path: &Path) {
    let samples = vec![0.0f32; 8_000];
    fs::write(path, wren_audio::wav::encode_pcm16(&samples, 16_000))
        .unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn help_and_version() {
    let o = wren_cli(&[os("--help")]);
    assert_eq!(code(&o), 0);
    assert!(text(&o.stdout).contains("wren-cli transcribe"));
    let o = wren_cli(&[os("--version")]);
    assert_eq!(code(&o), 0);
    assert_eq!(
        text(&o.stdout).trim(),
        format!("wren-cli {}", env!("CARGO_PKG_VERSION"))
    );
}

// Legacy regression check "CLI rejects unknown options and missing values".
#[test]
fn bad_command_lines_exit_2_with_a_reason() {
    let d = Dir::new();
    let wav = d.path("silence.wav");
    silence(&wav);
    for args in [
        vec![os("transcribe"), os("--bogus")],
        vec![os("transcribe"), os("--language")],
        vec![
            os("transcribe"),
            os("--model"),
            os("parakeet"),
            wav.as_os_str(),
        ],
        vec![os("status"), os("--verbose")],
        vec![os("dictate")],
    ] {
        let o = wren_cli(&args);
        assert_eq!(code(&o), 2, "{args:?}");
        let err = text(&o.stderr);
        assert!(err.starts_with("wren-cli: "), "{err}");
        assert!(err.contains("--help"), "{err}");
        assert!(o.stdout.is_empty());
    }
}

// Legacy regression check "CLI catches unavailable storage without unhandled exception".
#[test]
fn unusable_data_folder_exits_1() {
    let d = Dir::new();
    let wav = d.path("silence.wav");
    silence(&wav);
    let not_dir = d.path("not-directory");
    fs::write(&not_dir, "x").unwrap_or_else(|e| panic!("{e}"));
    let o = wren_cli(&[
        os("transcribe"),
        wav.as_os_str(),
        os("--data-dir"),
        not_dir.as_os_str(),
    ]);
    assert_eq!(code(&o), 1);
    assert!(text(&o.stderr).contains("can't use"), "{}", text(&o.stderr));
}

// Legacy regression check "CLI preflight protects an entire batch from collisions".
#[test]
fn preflight_protects_existing_files() {
    let d = Dir::new();
    let wav = d.path("silence.wav");
    silence(&wav);
    let srt = d.path("silence.srt");
    fs::write(&srt, "existing subtitles").unwrap_or_else(|e| panic!("{e}"));
    let o = wren_cli(&[
        os("--data-dir"),
        d.data().as_os_str(),
        os("transcribe"),
        wav.as_os_str(),
        os("--srt"),
    ]);
    assert_eq!(code(&o), 1);
    assert!(text(&o.stderr).contains("already exists"));
    assert_eq!(
        fs::read_to_string(&srt).unwrap_or_default(),
        "existing subtitles"
    );
    assert!(!d.path("silence.txt").exists());
}

#[test]
fn control_without_a_running_app_exits_3() {
    let d = Dir::new();
    for cmd in ["status", "start", "stop", "toggle", "cancel"] {
        let o = wren_cli(&[os("--data-dir"), d.data().as_os_str(), os(cmd)]);
        assert_eq!(code(&o), 3, "{cmd}");
        assert!(text(&o.stderr).contains("Wren isn't running"), "{cmd}");
    }
}

/// A stand-in for the app on the real pipe for `--data-dir`: answers `status` with idle and
/// refuses `start` as paused.
#[cfg(windows)]
#[test]
fn control_commands_reach_the_app_and_exit_with_its_answer() {
    use wren_core::WrenError;
    use wren_ipc::windows::{Listener, Scope};
    use wren_ipc::{Reply, Request};

    let d = Dir::new();
    fs::create_dir_all(d.data()).unwrap_or_else(|e| panic!("{e}"));
    let scope = Scope::for_data_dir(&d.data()).unwrap_or_else(|e| panic!("{e}"));
    let listener = Listener::bind(&scope).unwrap_or_else(|e| panic!("{e:?}"));
    let stop = listener.stopper();
    let server = std::thread::spawn(move || {
        listener.serve(|request, _| {
            let idle = Reply::ok("idle", "Ready · hold Right Ctrl", false);
            match request {
                Request::Status => idle,
                Request::Start => {
                    Reply::ok("idle", "Paused", true).failed(&WrenError::DictationPaused)
                }
                Request::Stop => idle.failed(&WrenError::NotListening),
                _ => idle,
            }
        })
    });

    let data = d.data();
    let o = wren_cli(&[os("--data-dir"), data.as_os_str(), os("status")]);
    assert_eq!(code(&o), 0, "{}", text(&o.stderr));
    assert_eq!(
        text(&o.stdout).replace("\r\n", "\n"),
        "state: idle\nsummary: Ready · hold Right Ctrl\npaused: no\n"
    );

    let o = wren_cli(&[
        os("--data-dir"),
        data.as_os_str(),
        os("status"),
        os("--json"),
    ]);
    assert_eq!(code(&o), 0);
    assert!(text(&o.stdout).contains(r#""state":"idle""#));

    let o = wren_cli(&[os("--data-dir"), data.as_os_str(), os("start")]);
    assert_eq!(code(&o), 1, "a refused command must not exit 0 (I6)");
    assert!(text(&o.stderr).contains("Dictation is paused."));

    let o = wren_cli(&[os("--data-dir"), data.as_os_str(), os("stop")]);
    assert_eq!(code(&o), 1);
    assert!(text(&o.stderr).contains("nothing to stop"));

    let o = wren_cli(&[os("--data-dir"), data.as_os_str(), os("cancel")]);
    assert_eq!(code(&o), 0);

    // Another data folder is another app: not running.
    let other = d.path("other");
    let o = wren_cli(&[os("--data-dir"), other.as_os_str(), os("status")]);
    assert_eq!(code(&o), 3);

    stop.stop();
    let _ = server.join();
}

/// The bundled model's sample, or `None` (skip) when the model is not installed here.
fn model_sample() -> Option<PathBuf> {
    let roots = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.deps/models")];
    match wren_speech::model::locate(
        &wren_speech::model::BUNDLED_MODEL,
        &roots,
        &wren_core::CancelToken::new(),
    ) {
        Ok(model) => Some(model.dir.join("test_wavs/0.wav")),
        Err(e) if std::env::var("WREN_REQUIRE_MODEL").as_deref() != Ok("1") => {
            eprintln!("skipped: bundled model not available ({e})");
            None
        }
        Err(e) => panic!("WREN_REQUIRE_MODEL=1 but the model is missing: {e}"),
    }
}

#[cfg(feature = "engine")]
#[test]
fn transcribes_with_the_real_engine() {
    let Some(sample) = model_sample() else {
        return;
    };
    let d = Dir::new();
    // A name with non-ASCII characters that starts with a dash: needs `--`.
    let wav = d.path("-Grüße.wav");
    fs::copy(&sample, &wav).unwrap_or_else(|e| panic!("{e}"));
    let o = wren_cli(&[
        os("--data-dir"),
        d.data().as_os_str(),
        os("transcribe"),
        os("--txt"),
        os("--srt"),
        os("--"),
        wav.as_os_str(),
    ]);
    assert_eq!(code(&o), 0, "{}", text(&o.stderr));
    let txt = fs::read_to_string(d.path("-Grüße.txt")).unwrap_or_else(|e| panic!("{e}"));
    assert!(txt.split_whitespace().count() >= 5, "{txt}");
    let srt = fs::read_to_string(d.path("-Grüße.srt")).unwrap_or_else(|e| panic!("{e}"));
    assert!(srt.starts_with("1\n00:00:"), "{srt}");
    assert!(srt.contains(" --> "));
    let listed = text(&o.stdout);
    assert_eq!(listed.lines().count(), 2, "{listed}");

    // Again without --force: refused, files unchanged.
    let o = wren_cli(&[
        os("--data-dir"),
        d.data().as_os_str(),
        os("transcribe"),
        os("--"),
        wav.as_os_str(),
    ]);
    assert_eq!(code(&o), 1);
    assert_eq!(
        fs::read_to_string(d.path("-Grüße.txt")).unwrap_or_default(),
        txt
    );
}
