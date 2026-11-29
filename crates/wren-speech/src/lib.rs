//! Speech recognition: the [`SpeechEngine`] trait, the model catalogue and verification,
//! live partial results, long-audio and file transcription, and the engines.
//!
//! Platform-neutral. The sherpa-onnx engine (decision D2) is behind the `sherpa` feature,
//! which the app enables; without it the crate builds and tests anywhere with
//! [`fake::FakeEngine`].
//!
//! Audio everywhere is 16 kHz mono `f32` ([`wren_audio::SAMPLE_RATE`]).

pub mod fake;
pub mod file;
pub mod live;
pub mod long;
pub mod model;
#[cfg(feature = "sherpa")]
pub mod sherpa;

use std::sync::{Arc, Mutex, MutexGuard};

use wren_core::{CancelToken, WrenError};

pub use file::{transcribe_file, transcribe_source, FileProgress, FileTranscript};
pub use live::{LiveOptions, LiveTranscriber, Partial};
pub use model::{ModelSpec, VerifiedModel, BUNDLED_MODEL};

/// One recognised word with its position in the audio it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    /// The word as written, including punctuation the engine attached ("Hello,").
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// The engine's result for one piece of audio.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recognition {
    /// Full text with the engine's punctuation and capitals.
    pub text: String,
    /// Words with times from the engine. May be empty for engines without timing.
    pub words: Vec<Word>,
}

/// Gap between words treated as a pause for the formatter.
pub const PAUSE_GAP_MS: u64 = 600;

impl Recognition {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Text for the formatter: words joined with [`wren_formatter::PAUSE_MARKER`] after any
    /// silence of at least `min_gap_ms` where the engine wrote no punctuation. Self-correction
    /// cues ("scratch that") only fire after a pause (finding F2), and Parakeet often writes
    /// none, so this is how a real pause in speech reaches the formatter.
    pub fn text_with_pauses(&self, min_gap_ms: u64) -> String {
        if self.words.is_empty() {
            return self.text.trim().to_owned();
        }
        let mut out = String::with_capacity(self.text.len() + 8);
        for (i, word) in self.words.iter().enumerate() {
            if i > 0 {
                let prev = &self.words[i - 1];
                let gap = word.start_ms.saturating_sub(prev.end_ms);
                let punctuated = prev.text.ends_with([',', '.', '?', '!', ';', ':']);
                if gap >= min_gap_ms && !punctuated {
                    out.push(wren_formatter::PAUSE_MARKER);
                }
                out.push(' ');
            }
            out.push_str(&word.text);
        }
        out
    }

    /// Moves every word `offset_ms` later (used when audio was decoded in pieces).
    pub fn shifted(mut self, offset_ms: u64) -> Self {
        for w in &mut self.words {
            w.start_ms += offset_ms;
            w.end_ms += offset_ms;
        }
        self
    }
}

/// A speech recogniser.
///
/// Engines are loaded once (loading takes about a second) and reused for every dictation
/// and file, through a [`SharedEngine`].
pub trait SpeechEngine: Send {
    /// Id of the loaded model (see [`model::catalogue`]).
    fn model_id(&self) -> &str;

    /// Recognises one stretch of 16 kHz mono audio. Works best up to about 30 seconds;
    /// longer audio goes through [`long::recognize_long`].
    ///
    /// Returns [`WrenError::Cancelled`] if `cancel` is set before or during the work. Engines
    /// that cannot stop mid-decode check before and after.
    fn recognize(&mut self, audio: &[f32], cancel: &CancelToken) -> Result<Recognition, WrenError>;
}

/// An engine shared by dictation, live captions and file transcription. Each caller holds
/// the lock for one piece of audio at a time, so a long file never blocks dictation for more
/// than one piece.
pub type SharedEngine = Arc<Mutex<Box<dyn SpeechEngine>>>;

pub fn share(engine: impl SpeechEngine + 'static) -> SharedEngine {
    Arc::new(Mutex::new(Box::new(engine)))
}

/// Locks the engine, recovering from a panic in an earlier holder.
pub(crate) fn lock(engine: &SharedEngine) -> MutexGuard<'_, Box<dyn SpeechEngine>> {
    match engine.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Recognises a whole dictation (any length up to the capture limit), checking `cancel`
/// between pieces.
pub fn recognize(
    engine: &SharedEngine,
    audio: &[f32],
    cancel: &CancelToken,
) -> Result<Recognition, WrenError> {
    long::recognize_long(engine, audio, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wren_formatter::PAUSE_MARKER;

    fn w(text: &str, start_ms: u64, end_ms: u64) -> Word {
        Word {
            text: text.into(),
            start_ms,
            end_ms,
        }
    }

    #[test]
    fn pauses_become_markers_only_where_the_engine_wrote_no_punctuation() {
        let r = Recognition {
            text: "Meet at the lobby scratch that, the cafe.".into(),
            words: vec![
                w("Meet", 0, 200),
                w("at", 250, 300),
                w("the", 320, 400),
                w("lobby", 420, 800),
                w("scratch", 1_600, 1_900),
                w("that,", 1_950, 2_100),
                w("the", 2_900, 3_000),
                w("cafe.", 3_050, 3_400),
            ],
        };
        assert_eq!(
            r.text_with_pauses(PAUSE_GAP_MS),
            format!("Meet at the lobby{PAUSE_MARKER} scratch that, the cafe.")
        );
    }

    #[test]
    fn without_word_times_the_text_is_used_as_is() {
        let r = Recognition {
            text: " Hello there. ".into(),
            words: vec![],
        };
        assert_eq!(r.text_with_pauses(PAUSE_GAP_MS), "Hello there.");
        assert!(!r.is_empty());
        assert!(Recognition::default().is_empty());
    }

    #[test]
    fn shifting_moves_every_word() {
        let r = Recognition {
            text: "a b".into(),
            words: vec![w("a", 0, 10), w("b", 20, 30)],
        }
        .shifted(1_000);
        assert_eq!(r.words[1], w("b", 1_020, 1_030));
    }
}
