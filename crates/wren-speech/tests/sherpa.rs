//! The real engine on the bundled model, through `wren-speech-tool`.
//!
//! The engine is a DLL pair (sherpa-onnx-c-api.dll, onnxruntime.dll) copied next to the
//! binaries in `target\<profile>`. Windows 11 also has an older, incompatible
//! `System32\onnxruntime.dll`; a process only gets ours if the DLLs sit beside its
//! executable, as they do for the tool and for `wren.exe`. So these tests run the tool
//! rather than loading the engine in the test process.
//!
//! Needs `scripts/fetch-deps.ps1`; skipped when the model is missing unless
//! `WREN_REQUIRE_MODEL=1` (CI sets it).
#![cfg(feature = "sherpa")]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use wren_core::CancelToken;
use wren_speech::model::{locate, BUNDLED_MODEL};

const TOOL: &str = env!("CARGO_BIN_EXE_wren-speech-tool");

fn sample() -> Option<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.deps/models");
    match locate(&BUNDLED_MODEL, &[root], &CancelToken::new()) {
        Ok(model) => Some(model.dir.join("test_wavs/0.wav")),
        Err(e) if std::env::var("WREN_REQUIRE_MODEL").as_deref() != Ok("1") => {
            eprintln!("skipping: {e} (run scripts/fetch-deps.ps1)");
            None
        }
        Err(e) => panic!("bundled model required: {e}"),
    }
}

#[test]
fn transcribes_the_sample_with_real_timings() {
    let Some(wav) = sample() else { return };
    let out = Command::new(TOOL)
        .args(["transcribe", "--json"])
        .arg(&wav)
        .output()
        .expect("run tool");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "tool failed: {stderr}");
    eprintln!("{stderr}");
    let json = String::from_utf8_lossy(&out.stdout);
    eprintln!("{json}");
    let text: String = json
        .split("\"text\":\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        text.split_whitespace().count() >= 5,
        "too few words: {text}"
    );
    // start_ms/end_ms pairs are increasing and inside the 0.wav length (about 6.6 s).
    let numbers: Vec<u64> = json
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    assert!(
        numbers.windows(2).all(|w| w[0] <= w[1]),
        "times out of order"
    );
    assert!(numbers.last().is_some_and(|ms| *ms < 20_000));
}

#[test]
fn a_damaged_model_is_refused_before_loading() {
    let Some(wav) = sample() else { return };
    let models = tempfile::tempdir().expect("tempdir");
    let dir = models.path().join(BUNDLED_MODEL.id);
    std::fs::create_dir(&dir).expect("mkdir");
    let real = wav
        .parent()
        .and_then(|p| p.parent())
        .expect("model dir")
        .to_owned();
    for f in BUNDLED_MODEL.files() {
        std::fs::copy(real.join(f.name), dir.join(f.name)).expect("copy");
    }
    // Same size, one byte different.
    let tokens = dir.join(BUNDLED_MODEL.tokens.name);
    let mut bytes = std::fs::read(&tokens).expect("read");
    bytes[0] ^= 1;
    std::fs::write(&tokens, bytes).expect("write");
    let out = Command::new(TOOL)
        .args(["transcribe", "--models"])
        .arg(models.path())
        .arg(&wav)
        .output()
        .expect("run tool");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("model_damaged"), "{stderr}");
}

#[test]
fn transcription_can_be_cancelled() {
    let Some(wav) = sample() else { return };
    // Two minutes of audio, so it is certainly still running when the cancel arrives.
    let mut source = wren_audio::open_file(&wav).expect("open");
    let one = wren_audio::source::read_to_end(source.as_mut()).expect("decode");
    let long: Vec<f32> = one.iter().copied().cycle().take(16_000 * 120).collect();
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("long.wav");
    std::fs::write(&path, wren_audio::wav::encode_pcm16(&long, 16_000)).expect("write");

    let mut child = Command::new(TOOL)
        .arg("transcribe")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"\n")
        .expect("send Enter");
    let out = child.wait_with_output().expect("wait");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "finished instead of cancelling: {stderr}"
    );
    assert!(stderr.contains("[cancelled"), "{stderr}");
}
