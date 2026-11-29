//! A deterministic engine for tests.
//!
//! It "hears" one word for every burst of sound separated by silence, and names the word
//! after the burst's loudness: a burst peaking at 0.31 is the word `w31`. Tests build audio
//! with [`speech`] and know exactly what text and timings to expect, including across the
//! pieces that long audio is cut into.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use wren_audio::SAMPLE_RATE;
use wren_core::{CancelToken, WrenError};

use crate::{Recognition, SpeechEngine, Word};

const FRAME: usize = (SAMPLE_RATE / 100) as usize; // 10 ms
const THRESHOLD: f32 = 0.005;

/// Builds test audio: each `(word, ms)` is a burst whose loudness names the word (`w31` is
/// 0.31), followed by `gap_ms` of silence.
pub fn speech(words: &[(u32, u64)], gap_ms: u64) -> Vec<f32> {
    let mut out = Vec::new();
    for &(word, ms) in words {
        let level = word as f32 / 100.0;
        let n = (ms as usize) * SAMPLE_RATE as usize / 1000;
        // A 1 kHz tone: inside the speech band, so it survives resampling, and its samples hit
        // the peak exactly (16 per cycle).
        out.extend((0..n).map(|i| {
            level * (2.0 * std::f32::consts::PI * 1_000.0 * i as f32 / SAMPLE_RATE as f32).sin()
        }));
        out.extend(std::iter::repeat_n(
            0.0,
            gap_ms as usize * SAMPLE_RATE as usize / 1000,
        ));
    }
    out
}

/// Silence of `ms` milliseconds.
pub fn silence(ms: u64) -> Vec<f32> {
    vec![0.0; ms as usize * SAMPLE_RATE as usize / 1000]
}

#[derive(Debug, Clone, Default)]
pub struct FakeEngine {
    /// Time each call takes, spent in small steps that watch for cancellation.
    pub delay: Duration,
    /// Fail every call after this many successful ones.
    pub fail_after: Option<usize>,
    /// Calls so far, shared with clones so tests can observe a shared engine.
    pub calls: Arc<AtomicUsize>,
    /// Longest audio (in samples) seen in one call.
    pub longest: Arc<AtomicUsize>,
}

impl FakeEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl SpeechEngine for FakeEngine {
    fn model_id(&self) -> &str {
        "fake"
    }

    fn recognize(&mut self, audio: &[f32], cancel: &CancelToken) -> Result<Recognition, WrenError> {
        cancel.check()?;
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        self.longest.fetch_max(audio.len(), Ordering::SeqCst);
        let mut waited = Duration::ZERO;
        while waited < self.delay {
            cancel.check()?;
            let step = Duration::from_millis(2).min(self.delay - waited);
            std::thread::sleep(step);
            waited += step;
        }
        cancel.check()?;
        if self.fail_after.is_some_and(|n| call >= n) {
            return Err(WrenError::EngineFailed {
                reason: "fake engine failure".into(),
            });
        }

        let mut words = Vec::new();
        let mut run: Option<(usize, f32)> = None; // (start frame, peak)
        let frames = audio.len().div_ceil(FRAME);
        for f in 0..=frames {
            let peak = audio
                .get(f * FRAME..((f + 1) * FRAME).min(audio.len()))
                .map(|s| s.iter().fold(0.0f32, |m, v| m.max(v.abs())))
                .unwrap_or(0.0);
            match (&mut run, peak > THRESHOLD) {
                (None, true) => run = Some((f, peak)),
                (Some((_, p)), true) => *p = p.max(peak),
                (Some((start, p)), false) => {
                    words.push(Word {
                        text: format!("w{}", (*p * 100.0).round() as u32),
                        start_ms: *start as u64 * 10,
                        end_ms: f as u64 * 10,
                    });
                    run = None;
                }
                (None, false) => {}
            }
        }
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Ok(Recognition { text, words })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_one_word_per_burst_with_times() {
        let mut e = FakeEngine::new();
        let audio = speech(&[(12, 300), (40, 200)], 500);
        let r = e.recognize(&audio, &CancelToken::new()).expect("ok");
        assert_eq!(r.text, "w12 w40");
        assert_eq!(r.words[0].start_ms, 0);
        assert_eq!(r.words[0].end_ms, 300);
        assert_eq!(r.words[1].start_ms, 800);
        assert_eq!(r.words[1].end_ms, 1_000);
        assert!(e
            .recognize(&silence(500), &CancelToken::new())
            .expect("ok")
            .is_empty());
        assert_eq!(e.calls(), 2);
    }

    #[test]
    fn stops_when_cancelled_and_fails_on_request() {
        let cancel = CancelToken::new();
        cancel.cancel();
        let mut e = FakeEngine::new();
        assert!(matches!(
            e.recognize(&[], &cancel),
            Err(WrenError::Cancelled)
        ));
        let mut e = FakeEngine {
            fail_after: Some(0),
            ..FakeEngine::new()
        };
        assert!(matches!(
            e.recognize(&[], &CancelToken::new()),
            Err(WrenError::EngineFailed { .. })
        ));
    }
}
