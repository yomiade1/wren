//! Audio files as a stream of 16 kHz mono samples, for file transcription.
//!
//! WAV is read here on every platform. MP3, M4A and MP4 (and WAV files holding compressed
//! audio) go through Media Foundation on Windows. Files are streamed, so a long recording
//! never has to fit in memory, and input is bounded at [`MAX_INPUT_BYTES`].

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

use wren_core::WrenError;

use crate::resample::Converter;
use crate::wav::{self, WavError, WavReader};
use crate::SAMPLE_RATE;

/// Largest input file accepted (section 4 of the plan).
pub const MAX_INPUT_BYTES: u64 = 256 * 1024 * 1024;

/// File extensions Wren offers to transcribe. WAV is recognised by content, not name.
pub const SUPPORTED_EXTENSIONS: &[&str] = &["wav", "mp3", "m4a", "mp4"];

/// Decoded audio, delivered in pieces.
pub trait AudioSource: Send {
    /// Length of the audio, when the file says.
    fn duration(&self) -> Option<Duration>;

    /// Appends the next piece of 16 kHz mono audio to `out` and returns how many samples were
    /// added. `Ok(0)` means the end of the file.
    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize, WrenError>;
}

/// Opens `path` for decoding after checking it is an ordinary file no larger than
/// [`MAX_INPUT_BYTES`].
pub fn open_file(path: &Path) -> Result<Box<dyn AudioSource>, WrenError> {
    let meta = std::fs::metadata(path).map_err(|source| WrenError::Io {
        context: "open audio file",
        path: path.to_owned(),
        source,
    })?;
    if !meta.is_file() {
        return Err(WrenError::AudioUnreadable {
            path: path.to_owned(),
            reason: "not a file".into(),
        });
    }
    if meta.len() > MAX_INPUT_BYTES {
        return Err(WrenError::FileTooLarge {
            path: path.to_owned(),
            limit_bytes: MAX_INPUT_BYTES,
        });
    }
    if meta.len() == 0 {
        return Err(WrenError::AudioUnreadable {
            path: path.to_owned(),
            reason: "empty file".into(),
        });
    }

    let file = File::open(path).map_err(|source| WrenError::Io {
        context: "open audio file",
        path: path.to_owned(),
        source,
    })?;
    let mut reader = BufReader::new(file);
    match wav::read_header(&mut reader) {
        Ok(info) => {
            let reader = WavReader::new(reader, info).map_err(|e| unreadable(path, &e))?;
            Ok(Box::new(WavSource::new(reader, path.to_owned())))
        }
        Err(Err(e)) => Err(unreadable(path, &e)),
        Err(Ok(WavError::Invalid(reason))) => Err(WrenError::AudioUnreadable {
            path: path.to_owned(),
            reason: reason.into(),
        }),
        Err(Ok(WavError::Compressed(_))) => platform_decoder(path),
        Err(Ok(WavError::NotWav)) => {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if SUPPORTED_EXTENSIONS.contains(&ext.as_str()) && ext != "wav" {
                platform_decoder(path)
            } else {
                Err(WrenError::AudioFormatUnsupported {
                    path: path.to_owned(),
                })
            }
        }
    }
}

#[cfg(windows)]
fn platform_decoder(path: &Path) -> Result<Box<dyn AudioSource>, WrenError> {
    crate::windows::media_foundation::open(path)
}

#[cfg(not(windows))]
fn platform_decoder(path: &Path) -> Result<Box<dyn AudioSource>, WrenError> {
    Err(WrenError::AudioFormatUnsupported {
        path: path.to_owned(),
    })
}

fn unreadable(path: &Path, e: &std::io::Error) -> WrenError {
    WrenError::AudioUnreadable {
        path: path.to_owned(),
        reason: e.to_string(),
    }
}

/// Reads every sample of a source into memory. For short files and tests; transcription
/// streams instead.
pub fn read_to_end(source: &mut dyn AudioSource) -> Result<Vec<f32>, WrenError> {
    let mut out = Vec::new();
    while source.read(&mut out)? > 0 {}
    Ok(out)
}

/// Frames read from a WAV file per [`AudioSource::read`]: about 0.1 to 0.5 s.
const WAV_FRAMES_PER_READ: usize = 16_384;

struct WavSource {
    reader: WavReader<BufReader<File>>,
    converter: Converter,
    frames: Vec<f32>,
    finished: bool,
    path: PathBuf,
}

impl WavSource {
    fn new(reader: WavReader<BufReader<File>>, path: PathBuf) -> Self {
        let info = reader.info();
        Self {
            converter: Converter::new(info.sample_rate, info.channels, SAMPLE_RATE),
            reader,
            frames: Vec::new(),
            finished: false,
            path,
        }
    }
}

impl AudioSource for WavSource {
    fn duration(&self) -> Option<Duration> {
        let info = self.reader.info();
        Some(Duration::from_secs_f64(
            info.frames() as f64 / f64::from(info.sample_rate),
        ))
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize, WrenError> {
        let before = out.len();
        while out.len() == before && !self.finished {
            self.frames.clear();
            let n = self
                .reader
                .read_frames(WAV_FRAMES_PER_READ, &mut self.frames)
                .map_err(|e| unreadable(&self.path, &e))?;
            if n == 0 {
                self.converter.finish(out);
                self.finished = true;
            } else {
                self.converter.process(&self.frames, out);
            }
        }
        Ok(out.len() - before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).expect("write");
        path
    }

    #[test]
    fn reads_a_wav_file_at_any_rate_as_16k_mono() {
        let dir = tempfile::tempdir().expect("tempdir");
        let samples: Vec<f32> = (0..44_100)
            .map(|i| ((i % 100) as f32 / 100.0) - 0.5)
            .collect();
        // A file named .mp3 that is really WAV is read as WAV.
        let path = write(
            dir.path(),
            "talk.mp3",
            &crate::wav::encode_pcm16(&samples, 44_100),
        );
        let mut source = open_file(&path).expect("open");
        assert_eq!(source.duration(), Some(Duration::from_secs(1)));
        let audio = read_to_end(source.as_mut()).expect("read");
        assert_eq!(audio.len(), 16_000);
    }

    #[test]
    fn refuses_folders_empty_files_and_unknown_formats() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(matches!(
            open_file(dir.path()).err(),
            Some(WrenError::AudioUnreadable { .. })
        ));
        let empty = write(dir.path(), "empty.wav", b"");
        assert!(matches!(
            open_file(&empty).err(),
            Some(WrenError::AudioUnreadable { .. })
        ));
        let text = write(dir.path(), "notes.txt", b"hello");
        assert!(matches!(
            open_file(&text).err(),
            Some(WrenError::AudioFormatUnsupported { .. })
        ));
        let broken = write(dir.path(), "broken.wav", b"RIFF\x04\0\0\0WAVE");
        assert!(matches!(
            open_file(&broken).err(),
            Some(WrenError::AudioUnreadable { .. })
        ));
        assert!(matches!(
            open_file(&dir.path().join("missing.wav")).err(),
            Some(WrenError::Io { .. })
        ));
    }

    #[test]
    fn refuses_files_over_the_size_limit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("huge.wav");
        let file = File::create(&path).expect("create");
        file.set_len(MAX_INPUT_BYTES + 1).expect("sparse length");
        drop(file);
        assert!(matches!(
            open_file(&path).err(),
            Some(WrenError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_INPUT_BYTES
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn compressed_formats_need_windows() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write(dir.path(), "talk.m4a", b"\0\0\0\x20ftypM4A ");
        assert!(matches!(
            open_file(&path).err(),
            Some(WrenError::AudioFormatUnsupported { .. })
        ));
    }
}
