//! Transcribing an audio file into timed segments for the export writers (gap 5).
//!
//! The file is decoded as a stream, cut into pieces at quiet moments, and each piece is
//! recognised in turn. Progress is reported after every piece and cancellation is checked
//! between pieces (a piece is at most 25 s of audio, about a second of work). Segment times
//! come from the engine's word timings, never from estimates.

use std::path::Path;
use std::time::Duration;

use wren_audio::AudioSource;
use wren_core::{CancelToken, TranscriptSegment, WrenError};

use crate::long::{ms, Piecer};
use crate::{lock, Recognition, SharedEngine, Word};

/// A subtitle cue is closed after this long.
const CUE_MAX_MS: u64 = 7_000;
/// ... or this many characters (two lines of 42).
const CUE_MAX_CHARS: usize = 84;
/// ... or at a silence this long.
const CUE_GAP_MS: u64 = 1_000;
/// A sentence end closes a cue once it is at least this long.
const CUE_SENTENCE_MIN_MS: u64 = 1_000;

/// How far file transcription has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileProgress {
    /// Audio recognised so far.
    pub done: Duration,
    /// Length of the file, when known.
    pub total: Option<Duration>,
}

impl FileProgress {
    /// 0..=1 when the length is known.
    pub fn fraction(&self) -> Option<f64> {
        self.total
            .filter(|t| !t.is_zero())
            .map(|t| (self.done.as_secs_f64() / t.as_secs_f64()).clamp(0.0, 1.0))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTranscript {
    /// Timed segments. `text` equals `raw_text` until the caller formats it.
    pub segments: Vec<TranscriptSegment>,
    /// Length of the decoded audio.
    pub duration: Duration,
}

impl FileTranscript {
    pub fn text(&self) -> String {
        self.segments
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Transcribes the audio file at `path` (WAV everywhere; MP3, M4A and MP4 on Windows).
pub fn transcribe_file(
    path: &Path,
    engine: &SharedEngine,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(FileProgress),
) -> Result<FileTranscript, WrenError> {
    let mut source = wren_audio::open_file(path)?;
    transcribe_source(source.as_mut(), engine, cancel, progress)
}

/// Transcribes any [`AudioSource`].
pub fn transcribe_source(
    source: &mut dyn AudioSource,
    engine: &SharedEngine,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(FileProgress),
) -> Result<FileTranscript, WrenError> {
    let total = source.duration();
    let mut piecer = Piecer::default();
    let mut segments = Vec::new();
    let mut decoded = 0usize;
    let mut buffer = Vec::new();
    let mut finished = false;
    progress(FileProgress {
        done: Duration::ZERO,
        total,
    });
    loop {
        cancel.check()?;
        if !finished {
            buffer.clear();
            if source.read(&mut buffer)? == 0 {
                finished = true;
            }
            decoded += buffer.len();
            piecer.push(&buffer);
        }
        while let Some((offset, piece)) = piecer.next_piece(finished) {
            cancel.check()?;
            let r = lock(engine).recognize(&piece, cancel)?;
            let end_ms = ms(offset + piece.len());
            segments.extend(cues(r.shifted(ms(offset)), ms(offset), end_ms));
            progress(FileProgress {
                done: Duration::from_millis(end_ms),
                total,
            });
        }
        if finished {
            break;
        }
    }
    if segments.is_empty() {
        return Err(WrenError::NoSpeech);
    }
    Ok(FileTranscript {
        segments,
        duration: Duration::from_millis(ms(decoded)),
    })
}

/// Groups a piece's words into subtitle-sized segments.
fn cues(r: Recognition, piece_start_ms: u64, piece_end_ms: u64) -> Vec<TranscriptSegment> {
    if r.is_empty() {
        return Vec::new();
    }
    if r.words.is_empty() {
        return vec![TranscriptSegment::new(
            piece_start_ms,
            piece_end_ms,
            r.text.trim(),
        )];
    }
    let mut out = Vec::new();
    let mut current: Vec<&Word> = Vec::new();
    let flush = |current: &mut Vec<&Word>, out: &mut Vec<TranscriptSegment>| {
        if let (Some(first), Some(last)) = (current.first(), current.last()) {
            let text = current
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            out.push(TranscriptSegment::new(first.start_ms, last.end_ms, text));
        }
        current.clear();
    };
    for word in &r.words {
        if let (Some(first), Some(prev)) = (current.first(), current.last()) {
            let chars: usize = current.iter().map(|w| w.text.len() + 1).sum();
            let sentence_end = prev.text.ends_with(['.', '?', '!'])
                && prev.end_ms - first.start_ms >= CUE_SENTENCE_MIN_MS;
            if sentence_end
                || word.start_ms.saturating_sub(prev.end_ms) >= CUE_GAP_MS
                || word.end_ms - first.start_ms > CUE_MAX_MS
                || chars + word.text.len() > CUE_MAX_CHARS
            {
                flush(&mut current, &mut out);
            }
        }
        current.push(word);
    }
    flush(&mut current, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{speech, FakeEngine};

    /// An in-memory source delivering `chunk` samples at a time.
    struct Memory {
        audio: Vec<f32>,
        pos: usize,
        chunk: usize,
        known_length: bool,
    }

    impl AudioSource for Memory {
        fn duration(&self) -> Option<Duration> {
            self.known_length
                .then(|| Duration::from_millis(ms(self.audio.len())))
        }

        fn read(&mut self, out: &mut Vec<f32>) -> Result<usize, WrenError> {
            let end = (self.pos + self.chunk).min(self.audio.len());
            out.extend_from_slice(&self.audio[self.pos..end]);
            let n = end - self.pos;
            self.pos = end;
            Ok(n)
        }
    }

    fn memory(audio: Vec<f32>) -> Memory {
        Memory {
            audio,
            pos: 0,
            chunk: 7_919,
            known_length: true,
        }
    }

    fn w(text: &str, start_ms: u64, end_ms: u64) -> Word {
        Word {
            text: text.into(),
            start_ms,
            end_ms,
        }
    }

    #[test]
    fn segments_have_real_times_across_pieces() {
        // 90 s with a word every 1.5 s: several pieces, and a cue break at every gap ≥ 1 s.
        let words: Vec<(u32, u64)> = (0..60).map(|i| (10 + i % 80, 300)).collect();
        let audio = speech(&words, 1_200);
        let engine = crate::share(FakeEngine::new());
        let mut reports = Vec::new();
        let t = transcribe_source(&mut memory(audio), &engine, &CancelToken::new(), &mut |p| {
            reports.push(p)
        })
        .expect("transcript");
        assert_eq!(t.segments.len(), 60);
        for (i, s) in t.segments.iter().enumerate() {
            assert_eq!(s.start_ms, i as u64 * 1_500);
            assert_eq!(s.end_ms, i as u64 * 1_500 + 300);
            assert_eq!(s.raw_text, format!("w{}", 10 + i as u32 % 80));
        }
        assert_eq!(t.duration, Duration::from_secs(90));
        assert_eq!(reports.first().and_then(FileProgress::fraction), Some(0.0));
        assert_eq!(reports.last().and_then(FileProgress::fraction), Some(1.0));
        assert!(reports.len() >= 5);
        assert!(reports.windows(2).all(|p| p[0].done <= p[1].done));
    }

    #[test]
    fn silence_only_is_no_speech() {
        let engine = crate::share(FakeEngine::new());
        let err = transcribe_source(
            &mut memory(vec![0.0; 48_000]),
            &engine,
            &CancelToken::new(),
            &mut |_| {},
        )
        .err();
        assert!(matches!(err, Some(WrenError::NoSpeech)));
    }

    #[test]
    fn cancellation_and_engine_failure_stop_the_job() {
        let audio = speech(&[(30, 300)], 1_000).repeat(60);
        let engine = crate::share(FakeEngine::new());
        let cancel = CancelToken::new();
        let mut pieces = 0;
        let err = transcribe_source(&mut memory(audio.clone()), &engine, &cancel, &mut |_| {
            pieces += 1;
            if pieces == 2 {
                cancel.cancel();
            }
        })
        .err();
        assert!(matches!(err, Some(WrenError::Cancelled)));

        let failing = crate::share(FakeEngine {
            fail_after: Some(1),
            ..FakeEngine::new()
        });
        let err = transcribe_source(
            &mut memory(audio),
            &failing,
            &CancelToken::new(),
            &mut |_| {},
        )
        .err();
        assert!(matches!(err, Some(WrenError::EngineFailed { .. })));
    }

    #[test]
    fn unknown_length_reports_no_fraction() {
        let mut source = memory(speech(&[(30, 300)], 300));
        source.known_length = false;
        let engine = crate::share(FakeEngine::new());
        let mut last = None;
        transcribe_source(&mut source, &engine, &CancelToken::new(), &mut |p| {
            last = Some(p)
        })
        .expect("ok");
        assert_eq!(last.and_then(|p| p.fraction()), None);
    }

    #[test]
    fn cues_break_at_sentences_gaps_and_length() {
        let r = Recognition {
            text: String::new(),
            words: vec![
                w("Hello", 0, 400),
                w("there.", 450, 1_200),
                w("This", 1_300, 1_500),
                w("is", 1_550, 1_600),
                w("Wren.", 1_650, 1_900),
                w("Later", 4_000, 4_300),
            ],
        };
        let r = Recognition {
            text: "x".into(),
            ..r
        };
        let c = cues(r, 0, 5_000);
        let texts: Vec<_> = c.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["Hello there.", "This is Wren.", "Later"]);
        assert_eq!((c[1].start_ms, c[1].end_ms), (1_300, 1_900));

        let long = Recognition {
            text: "x".into(),
            words: (0..40).map(|i| w("word", i * 300, i * 300 + 250)).collect(),
        };
        for cue in cues(long, 0, 12_000) {
            assert!(cue.end_ms - cue.start_ms <= CUE_MAX_MS);
            assert!(cue.text.len() <= CUE_MAX_CHARS);
        }
    }

    #[test]
    fn wav_files_transcribe_end_to_end() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("talk.wav");
        // 48 kHz stereo file; the fake hears bursts after resampling to 16 kHz.
        let mono = speech(&[(50, 400), (70, 400)], 600);
        let mut up = Vec::new();
        for s in &mono {
            for _ in 0..3 {
                up.push(*s);
                up.push(*s);
            }
        }
        let mut bytes = wren_audio::wav::encode_pcm16(&up, 96_000);
        // Rewrite the header as 48 kHz stereo (same byte rate).
        bytes[22] = 2;
        bytes[24..28].copy_from_slice(&48_000u32.to_le_bytes());
        bytes[32] = 4;
        std::fs::write(&path, bytes).expect("write");
        let engine = crate::share(FakeEngine::new());
        let t = transcribe_file(&path, &engine, &CancelToken::new(), &mut |_| {}).expect("ok");
        assert_eq!(t.text().split(' ').count(), 2);
        // Both words in one cue (the gap is under a second), timed from the audio.
        assert_eq!(t.segments.len(), 1);
        assert!(t.segments[0].start_ms <= 20);
        assert!((t.segments[0].end_ms as i64 - 1_400).abs() <= 20);
    }
}
