//! Microphone capture, audio file decoding, start and stop cues.
//!
//! Everything Wren hands to the speech engine is 16 kHz mono `f32` ([`SAMPLE_RATE`]).
//!
//! Platform-neutral (built and tested on Linux): the [`Microphone`] trait and its types,
//! [`fake::FakeMicrophone`], WAV reading and writing, resampling, the level meter, cue sounds
//! and the [`cue::CueGate`] that keeps the start cue out of recordings.
//!
//! Windows only ([`windows`]): WASAPI capture on a dedicated thread with endpoint IDs and
//! device-loss recovery, cue playback, and Media Foundation decoding of MP3, M4A and MP4.

pub mod capture;
pub mod cue;
pub mod fake;
pub mod level;
pub mod resample;
pub mod source;
pub mod wav;
#[cfg(windows)]
pub mod windows;

pub use capture::{
    CaptureEnd, CaptureEvent, CaptureOptions, Captured, DeviceInfo, EventSink, Microphone,
    MicrophoneChoice, Recording, MAX_CAPTURE,
};
pub use cue::{Cue, CueGate};
pub use level::Level;
pub use source::{open_file, AudioSource, MAX_INPUT_BYTES, SUPPORTED_EXTENSIONS};

/// Sample rate of all audio handed to the speech engine.
pub const SAMPLE_RATE: u32 = 16_000;
