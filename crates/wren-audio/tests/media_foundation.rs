//! Media Foundation decoding of MP3, M4A and MP4 (Windows only). Fixtures are a 1 s 1 kHz
//! tone at amplitude 0.25 followed by 0.5 s of silence; see `fixtures/make-fixtures.sh`.
#![cfg(windows)]

use std::path::PathBuf;
use std::time::Duration;

use wren_audio::source::read_to_end;
use wren_audio::{open_file, SAMPLE_RATE};
use wren_core::WrenError;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn rms(s: &[f32]) -> f32 {
    (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt()
}

fn check_tone(path: &std::path::Path) {
    let mut source = open_file(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let duration = source.duration().expect("duration");
    assert!(
        (duration.as_secs_f64() - 1.5).abs() < 0.1,
        "{}: duration {duration:?}",
        path.display()
    );
    let audio = read_to_end(source.as_mut()).expect("decode");
    let seconds = audio.len() as f64 / f64::from(SAMPLE_RATE);
    assert!(
        (seconds - 1.5).abs() < 0.1,
        "{}: {seconds} s",
        path.display()
    );
    // Find the tone: the loud region should be about 1 s at 0.25 / sqrt(2).
    let rate = SAMPLE_RATE as usize;
    let middle = &audio[rate / 4..rate * 3 / 4];
    let level = rms(middle);
    assert!(
        (level - 0.25 / 2f32.sqrt()).abs() < 0.03,
        "{}: tone level {level}",
        path.display()
    );
    let tail = &audio[audio.len() - rate / 5..];
    assert!(rms(tail) < 0.01, "{}: tail not silent", path.display());
    // Still a 1 kHz tone after decoding and resampling.
    let crossings = middle
        .windows(2)
        .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
        .count();
    assert!(
        (crossings as i64 - 1_000).abs() < 20,
        "{crossings} crossings"
    );
}

#[test]
fn decodes_mp3_m4a_mp4_and_compressed_wav() {
    for name in ["tone.mp3", "tone.m4a", "tone.mp4", "mp3-in.wav"] {
        check_tone(&fixture(name));
    }
}

#[test]
fn reads_paths_with_non_ascii_names() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("Aufnahme ä ö ü — 録音.mp3");
    std::fs::copy(fixture("tone.mp3"), &path).expect("copy");
    check_tone(&path);
}

#[test]
fn a_video_without_sound_is_unreadable() {
    let err = open_file(&fixture("video-only.mp4")).err();
    assert!(
        matches!(err, Some(WrenError::AudioUnreadable { .. })),
        "{err:?}"
    );
}

#[test]
fn garbage_with_an_audio_extension_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("not-really.mp3");
    std::fs::write(&path, vec![0x5Au8; 4096]).expect("write");
    let err = open_file(&path).err();
    assert!(
        matches!(
            err,
            Some(WrenError::AudioUnreadable { .. } | WrenError::AudioFormatUnsupported { .. })
        ),
        "{err:?}"
    );
}

#[test]
fn dropping_a_source_part_way_stops_the_decoder() {
    let mut source = open_file(&fixture("tone.m4a")).expect("open");
    let mut out = Vec::new();
    source.read(&mut out).expect("first piece");
    drop(source);
    // The decoder thread notices on its next send; nothing to join, so just make sure a new
    // decode still works afterwards.
    std::thread::sleep(Duration::from_millis(50));
    check_tone(&fixture("tone.m4a"));
}
