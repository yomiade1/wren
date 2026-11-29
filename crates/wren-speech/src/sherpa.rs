//! The sherpa-onnx engine running NVIDIA Parakeet TDT models on the CPU (decision D2).

use wren_audio::SAMPLE_RATE;
use wren_core::{CancelToken, WrenError};

use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineRecognizerResult};

use crate::model::VerifiedModel;
use crate::{Recognition, SpeechEngine, Word};

/// Engine threads. Spike A: 2 was as fast as 4 or faster for every model on short input.
pub const DEFAULT_THREADS: i32 = 2;

pub struct SherpaEngine {
    recognizer: OfflineRecognizer,
    model_id: &'static str,
}

impl SherpaEngine {
    /// Loads a verified model. Takes about a second for the bundled model.
    pub fn load(model: &VerifiedModel, threads: i32) -> Result<Self, WrenError> {
        let spec = model.spec;
        let path = |f| Some(model.path(f).to_string_lossy().into_owned());
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.transducer.encoder = path(&spec.encoder);
        config.model_config.transducer.decoder = path(&spec.decoder);
        config.model_config.transducer.joiner = path(&spec.joiner);
        config.model_config.tokens = path(&spec.tokens);
        config.model_config.model_type = Some("nemo_transducer".into());
        config.model_config.num_threads = threads.clamp(1, 16);
        config.model_config.provider = Some("cpu".into());
        config.model_config.debug = false;
        config.decoding_method = Some("greedy_search".into());
        let recognizer =
            OfflineRecognizer::create(&config).ok_or_else(|| WrenError::EngineFailed {
                reason: format!("sherpa-onnx could not load {}", spec.id),
            })?;
        tracing::info!(model = spec.id, threads, "speech engine loaded");
        Ok(Self {
            recognizer,
            model_id: spec.id,
        })
    }
}

impl SpeechEngine for SherpaEngine {
    fn model_id(&self) -> &str {
        self.model_id
    }

    fn recognize(&mut self, audio: &[f32], cancel: &CancelToken) -> Result<Recognition, WrenError> {
        cancel.check()?;
        if audio.is_empty() {
            return Ok(Recognition::default());
        }
        let stream = self.recognizer.create_stream();
        stream.accept_waveform(SAMPLE_RATE as i32, audio);
        // Not interruptible; a piece is at most 25 s of audio, about a second of work.
        self.recognizer.decode(&stream);
        cancel.check()?;
        let result = stream.get_result().ok_or_else(|| WrenError::EngineFailed {
            reason: "sherpa-onnx returned no result".into(),
        })?;
        Ok(to_recognition(&result, audio.len()))
    }
}

/// Turns sub-word tokens with start times (and, for TDT, durations) into words.
fn to_recognition(result: &OfflineRecognizerResult, audio_len: usize) -> Recognition {
    let audio_ms = audio_len as u64 * 1000 / u64::from(SAMPLE_RATE);
    let text = result.text.trim().to_owned();
    let (Some(starts), true) = (&result.timestamps, !result.tokens.is_empty()) else {
        return Recognition {
            text,
            words: Vec::new(),
        };
    };
    if starts.len() != result.tokens.len() {
        return Recognition {
            text,
            words: Vec::new(),
        };
    }
    let durations = result
        .durations
        .as_ref()
        .filter(|d| d.len() == result.tokens.len());
    let to_ms = |s: f32| ((s.max(0.0) * 1000.0).round() as u64).min(audio_ms);
    let mut words: Vec<Word> = Vec::new();
    for (i, token) in result.tokens.iter().enumerate() {
        let start = to_ms(starts[i]);
        let end = match durations {
            Some(d) if d[i] > 0.0 => to_ms(starts[i] + d[i]),
            _ => starts
                .get(i + 1)
                .map(|next| to_ms(*next))
                .unwrap_or_else(|| to_ms(starts[i] + 0.08)),
        }
        .max(start);
        let new_word = token.starts_with(' ') || token.starts_with('\u{2581}');
        let piece = token.trim_start_matches([' ', '\u{2581}']);
        match words.last_mut() {
            Some(last) if !new_word => {
                last.text.push_str(piece);
                last.end_ms = end;
            }
            _ if piece.is_empty() => {}
            _ => words.push(Word {
                text: piece.to_owned(),
                start_ms: start,
                end_ms: end,
            }),
        }
    }
    Recognition { text, words }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(
        tokens: &[&str],
        starts: &[f32],
        durations: Option<&[f32]>,
    ) -> OfflineRecognizerResult {
        OfflineRecognizerResult {
            text: tokens.concat(),
            tokens: tokens.iter().map(|t| (*t).to_owned()).collect(),
            timestamps: Some(starts.to_vec()),
            durations: durations.map(<[f32]>::to_vec),
            lang: String::new(),
            lang_probs: Vec::new(),
        }
    }

    #[test]
    fn tokens_join_into_words_with_times() {
        let r = to_recognition(
            &result(
                &[" Hel", "lo", ",", " W", "ren", "."],
                &[0.10, 0.20, 0.30, 0.90, 1.00, 1.10],
                Some(&[0.08, 0.08, 0.04, 0.08, 0.08, 0.04]),
            ),
            32_000,
        );
        assert_eq!(r.text, "Hello, Wren.");
        assert_eq!(
            r.words,
            vec![
                Word {
                    text: "Hello,".into(),
                    start_ms: 100,
                    end_ms: 340
                },
                Word {
                    text: "Wren.".into(),
                    start_ms: 900,
                    end_ms: 1_140
                },
            ]
        );
    }

    #[test]
    fn without_durations_a_word_ends_where_the_next_token_starts() {
        let r = to_recognition(
            &result(&["\u{2581}one", "\u{2581}two"], &[0.0, 0.5], None),
            16_000,
        );
        assert_eq!(r.words[0].end_ms, 500);
        assert_eq!(r.words[1].end_ms, 580);
    }

    #[test]
    fn mismatched_timing_falls_back_to_text_only() {
        let mut bad = result(&[" a", " b"], &[0.0], None);
        bad.text = "a b".into();
        let r = to_recognition(&bad, 16_000);
        assert_eq!(r.text, "a b");
        assert!(r.words.is_empty());
    }
}
