//! Long audio is cut at quiet moments into pieces of at most [`PIECE_MAX`], decoded one at a
//! time and joined. That keeps accuracy (the models are trained on short utterances), bounds
//! memory, lets file transcription report progress and stop between pieces, and keeps one
//! long job from holding the shared engine for minutes.

use std::time::Duration;

use wren_audio::SAMPLE_RATE;
use wren_core::{CancelToken, WrenError};

use crate::{lock, Recognition, SharedEngine};

/// Longest piece handed to the engine.
pub const PIECE_MAX: Duration = Duration::from_secs(25);
/// Shortest piece cut from longer audio, so cuts do not land in the first pause.
pub const PIECE_MIN: Duration = Duration::from_secs(8);

const FRAME: usize = (SAMPLE_RATE / 100) as usize; // 10 ms
const WINDOW_FRAMES: usize = 30; // 300 ms of quiet

pub(crate) fn samples(d: Duration) -> usize {
    (d.as_secs_f64() * f64::from(SAMPLE_RATE)) as usize
}

pub(crate) fn ms(samples: usize) -> u64 {
    samples as u64 * 1000 / u64::from(SAMPLE_RATE)
}

/// Where to cut `audio`: the middle of the quietest 300 ms between `min` and `max` samples.
/// Returns `audio.len()` when it already fits in `max`.
pub fn split_point(audio: &[f32], min: usize, max: usize) -> usize {
    if audio.len() <= max {
        return audio.len();
    }
    let energy: Vec<f32> = audio
        .chunks(FRAME)
        .map(|f| f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32)
        .collect();
    let first = (min / FRAME).min(energy.len());
    let last = (max / FRAME).saturating_sub(WINDOW_FRAMES).max(first);
    let mut best = (f32::INFINITY, max);
    for start in first..=last.min(energy.len().saturating_sub(WINDOW_FRAMES)) {
        let sum: f32 = energy[start..start + WINDOW_FRAMES].iter().sum();
        if sum < best.0 {
            best = (sum, (start + WINDOW_FRAMES / 2) * FRAME);
        }
    }
    best.1.clamp(min.min(max), max)
}

/// Collects streaming audio and hands out pieces ready to decode.
#[derive(Debug, Default)]
pub struct Piecer {
    buffer: Vec<f32>,
    /// Samples handed out before `buffer[0]`.
    offset: usize,
}

impl Piecer {
    pub fn push(&mut self, audio: &[f32]) {
        self.buffer.extend_from_slice(audio);
    }

    /// The next piece as (offset in samples, audio), once enough audio is buffered; at the
    /// end of input (`last`), whatever remains.
    pub fn next_piece(&mut self, last: bool) -> Option<(usize, Vec<f32>)> {
        let max = samples(PIECE_MAX);
        if self.buffer.is_empty() || (!last && self.buffer.len() <= max) {
            return None;
        }
        let cut = split_point(&self.buffer, samples(PIECE_MIN), max);
        let rest = self.buffer.split_off(cut);
        let piece = std::mem::replace(&mut self.buffer, rest);
        let offset = self.offset;
        self.offset += piece.len();
        Some((offset, piece))
    }
}

/// Joins piece results in order.
pub(crate) fn append(total: &mut Recognition, piece: Recognition) {
    if piece.is_empty() {
        return;
    }
    if !total.text.is_empty() {
        total.text.push(' ');
    }
    total.text.push_str(piece.text.trim());
    total.words.extend(piece.words);
}

/// Recognises audio of any length, a piece at a time.
pub fn recognize_long(
    engine: &SharedEngine,
    audio: &[f32],
    cancel: &CancelToken,
) -> Result<Recognition, WrenError> {
    let mut piecer = Piecer::default();
    piecer.push(audio);
    let mut total = Recognition::default();
    while let Some((offset, piece)) = piecer.next_piece(true) {
        cancel.check()?;
        let r = lock(engine).recognize(&piece, cancel)?;
        append(&mut total, r.shifted(ms(offset)));
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{silence, speech, FakeEngine};
    use std::sync::atomic::Ordering;

    #[test]
    fn short_audio_is_one_piece() {
        let audio = speech(&[(10, 200)], 100);
        assert_eq!(split_point(&audio, 10, samples(PIECE_MAX)), audio.len());
    }

    #[test]
    fn cuts_land_in_the_quietest_gap() {
        // 12 s of sound, a 1 s pause, then 20 s more: the cut must fall inside the pause.
        let mut audio = speech(&[(30, 12_000)], 0);
        let pause_start = audio.len();
        audio.extend(silence(1_000));
        audio.extend(speech(&[(30, 20_000)], 0));
        let cut = split_point(&audio, samples(PIECE_MIN), samples(PIECE_MAX));
        assert!(cut > pause_start && cut < pause_start + samples(Duration::from_secs(1)));
    }

    #[test]
    fn continuous_sound_is_cut_at_the_maximum() {
        let audio = speech(&[(30, 40_000)], 0);
        let cut = split_point(&audio, samples(PIECE_MIN), samples(PIECE_MAX));
        assert!(cut >= samples(PIECE_MIN) && cut <= samples(PIECE_MAX));
    }

    #[test]
    fn long_dictation_is_decoded_in_pieces_with_correct_times() {
        // Two minutes: a word every 3 s.
        let words: Vec<(u32, u64)> = (0..40).map(|i| (10 + i % 50, 400)).collect();
        let audio = speech(&words, 2_600);
        let fake = FakeEngine::new();
        let calls = fake.calls.clone();
        let longest = fake.longest.clone();
        let engine = crate::share(fake);
        let r = recognize_long(&engine, &audio, &CancelToken::new()).expect("ok");
        assert_eq!(r.words.len(), 40);
        assert!(calls.load(Ordering::SeqCst) >= 5);
        assert!(longest.load(Ordering::SeqCst) <= samples(PIECE_MAX));
        for (i, w) in r.words.iter().enumerate() {
            assert_eq!(w.text, format!("w{}", 10 + i as u32 % 50));
            assert_eq!(w.start_ms, i as u64 * 3_000, "word {i}");
            assert_eq!(w.end_ms, i as u64 * 3_000 + 400, "word {i}");
        }
    }

    #[test]
    fn cancelling_stops_between_pieces() {
        let audio = speech(&[(20, 60_000)], 0);
        let cancel = CancelToken::new();
        cancel.cancel();
        let engine = crate::share(FakeEngine::new());
        assert!(matches!(
            recognize_long(&engine, &audio, &cancel),
            Err(WrenError::Cancelled)
        ));
    }
}
