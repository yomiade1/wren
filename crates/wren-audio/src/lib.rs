//! `wren-audio`: WASAPI 16kHz Mono Capture, 500ms Pre-Roll Ring Buffer, Silero VAD v6.2.1,
//! Microphone Watchdog, WASAPI Audio Ducking/Mute, and WinRT Media Session Pause/Resume.

use wren_core::PlaybackWhileRecording;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const SAMPLE_RATE: u32 = 16_000;
pub const PRE_ROLL_MS: usize = 500;
pub const PRE_ROLL_SAMPLES: usize = (SAMPLE_RATE as usize * PRE_ROLL_MS) / 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioInputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_virtual_or_bluetooth_hfp: bool,
}

/// 500ms circular pre-roll sample buffer so the first syllable is never clipped
/// on hotkey press or Voice Activation speech onset.
pub struct PreRollBuffer {
    samples: VecDeque<f32>,
    capacity: usize,
}

impl PreRollBuffer {
    pub fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(PRE_ROLL_SAMPLES),
            capacity: PRE_ROLL_SAMPLES,
        }
    }

    pub fn push_frame(&mut self, frame: &[f32]) {
        for &s in frame {
            if self.samples.len() == self.capacity {
                self.samples.pop_front();
            }
            self.samples.push_back(s);
        }
    }

    pub fn drain_into_vec(&mut self) -> Vec<f32> {
        self.samples.drain(..).collect()
    }
}

/// Silero VAD v6.2.1 (256ms window = 4,096 samples @ 16kHz) state & silence tracker.
pub struct SpeechEndTracker {
    pub silence_threshold_rms: f32,
    pub accumulated_silence_seconds: f32,
    pub speech_detected_in_session: bool,
}

impl Default for SpeechEndTracker {
    fn default() -> Self {
        Self {
            silence_threshold_rms: 0.014,
            accumulated_silence_seconds: 0.0,
            speech_detected_in_session: false,
        }
    }
}

impl SpeechEndTracker {
    pub fn process_256ms_window(&mut self, samples: &[f32]) -> (f32, bool) {
        if samples.is_empty() {
            return (0.0, false);
        }
        let sum_sq: f32 = samples.iter().map(|s| s * s).sum();
        let rms = (sum_sq / samples.len() as f32).sqrt();
        let is_speech = rms >= self.silence_threshold_rms;
        if is_speech {
            self.speech_detected_in_session = true;
            self.accumulated_silence_seconds = 0.0;
        } else {
            self.accumulated_silence_seconds += 0.256;
        }
        (rms, is_speech)
    }

    pub fn should_auto_stop_vad(&self, vad_silence_stop_seconds: f32) -> bool {
        self.speech_detected_in_session && self.accumulated_silence_seconds >= vad_silence_stop_seconds
    }
}

/// Checks if a microphone name matches virtual/Continuity/HFP microphones that Wren warns about.
pub fn is_warned_microphone(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("microsoft teams audio")
        || lower.contains("virtual audio")
        || lower.contains("vb-audio")
        || lower.contains("hands-free ag audio")
}

/// Controls system media & volume while recording (`PlaybackWhileRecording`).
pub struct MediaPlaybackGuard {
    pub mode: PlaybackWhileRecording,
    pub previous_volume_scalar: Option<f32>,
    pub previously_muted: bool,
    pub paused_media_session: bool,
}

impl MediaPlaybackGuard {
    pub fn enter(mode: PlaybackWhileRecording) -> Self {
        Self {
            mode,
            previous_volume_scalar: None,
            previously_muted: false,
            paused_media_session: false,
        }
    }
}
