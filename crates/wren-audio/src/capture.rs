//! Microphone capture: the types every implementation shares and the [`Microphone`] trait
//! that `wren-session` drives. The WASAPI implementation is in `crate::windows`; a fake for
//! tests is in [`crate::fake`].

use std::time::{Duration, Instant};

use wren_core::WrenError;

use crate::cue::CueGate;
use crate::level::{Level, LevelTracker};
use crate::{wav, SAMPLE_RATE};

/// Longest recording, after which capture stops by itself (section 4 of the plan).
pub const MAX_CAPTURE: Duration = Duration::from_secs(10 * 60);

/// Samples per level reading: 50 ms.
pub const LEVEL_BLOCK: usize = (SAMPLE_RATE / 20) as usize;

/// Which microphone to record from. Devices are identified by their Windows endpoint ID,
/// never by position in a list, so a plugged-in headset cannot silently swap the choice
/// (finding R13).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MicrophoneChoice {
    /// Whatever Windows has as the default recording device, re-checked at each recording
    /// and followed if it changes during one.
    #[default]
    SystemDefault,
    /// One device by endpoint ID.
    Endpoint(String),
}

impl MicrophoneChoice {
    /// From `settings.dictation.microphone`, where `None` means the Windows default.
    pub fn from_setting(setting: Option<&str>) -> Self {
        match setting {
            Some(id) if !id.trim().is_empty() => Self::Endpoint(id.to_owned()),
            _ => Self::SystemDefault,
        }
    }
}

/// A recording device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Windows endpoint ID; what settings store.
    pub id: String,
    /// Full friendly name, untruncated (R13).
    pub name: String,
    /// Windows' current default recording device.
    pub is_default: bool,
}

#[derive(Debug, Clone)]
pub struct CaptureOptions {
    pub microphone: MicrophoneChoice,
    /// Stops by itself after this much audio. Clamped to [`MAX_CAPTURE`].
    pub max_duration: Duration,
    /// Mutes audio while the start cue plays. `None` when cues are off.
    pub cue_gate: Option<CueGate>,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            microphone: MicrophoneChoice::SystemDefault,
            max_duration: MAX_CAPTURE,
            cue_gate: None,
        }
    }
}

/// Why capture ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureEnd {
    /// [`Recording::stop`] was called.
    Stopped,
    /// The time limit was reached.
    TimeLimit,
    /// The device disappeared and no replacement could be opened. The audio captured
    /// before is kept.
    DeviceLost,
    /// Windows reported an error while recording. The audio captured before is kept.
    Failed,
}

/// Something that happened during a recording. Delivered on the capture thread, so the
/// receiver must return quickly (post it to a channel or atomics, do not block).
#[derive(Debug, Clone, PartialEq)]
pub enum CaptureEvent {
    /// Capture is running on this device.
    Started { device: String },
    /// New 16 kHz mono audio, already muted where the cue played.
    Audio(Vec<f32>),
    /// Input level for the last 50 ms.
    Level(Level),
    /// The device went away and recording continued on Windows' new default device.
    Switched { device: String },
    /// Capture ended by itself (time limit, device lost, failure). Not sent after
    /// [`Recording::stop`] or [`Recording::cancel`].
    Ended(CaptureEnd),
}

/// Receives [`CaptureEvent`]s.
pub type EventSink = Box<dyn FnMut(CaptureEvent) + Send>;

/// The audio of a finished recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Captured {
    /// 16 kHz mono, full scale 1.0.
    pub samples: Vec<f32>,
    pub end: CaptureEnd,
    /// Device the recording ended on.
    pub device: String,
}

impl Captured {
    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.samples.len() as f64 / f64::from(SAMPLE_RATE))
    }

    /// 16-bit WAV bytes, for `wren_store::Store::add`.
    pub fn wav_bytes(&self) -> Vec<u8> {
        wav::encode_pcm16(&self.samples, SAMPLE_RATE)
    }
}

/// A source of microphone audio.
pub trait Microphone: Send + Sync {
    /// Active recording devices, the default first.
    fn devices(&self) -> Result<Vec<DeviceInfo>, WrenError>;

    /// Opens the device and starts capturing on a dedicated thread. Returns once capture is
    /// running, or with the reason it could not start (no device, missing device, privacy
    /// block).
    fn start(
        &self,
        options: CaptureOptions,
        events: EventSink,
    ) -> Result<Box<dyn Recording>, WrenError>;
}

/// A recording in progress. Dropping it cancels.
pub trait Recording: Send {
    /// Stops capture and returns everything recorded. `Err` only when nothing was captured
    /// and the device failed or vanished.
    fn stop(self: Box<Self>) -> Result<Captured, WrenError>;

    /// Stops capture and discards the audio.
    fn cancel(self: Box<Self>);
}

/// The bookkeeping shared by every capture implementation: the time limit, the cue mute,
/// level readings and forwarding audio to the sink.
pub(crate) struct Accumulator {
    samples: Vec<f32>,
    limit: usize,
    gate: Option<CueGate>,
    levels: LevelTracker,
    chunk: Vec<f32>,
}

impl Accumulator {
    pub(crate) fn new(options: &CaptureOptions) -> Self {
        let max = options.max_duration.min(MAX_CAPTURE);
        let limit = (max.as_secs_f64() * f64::from(SAMPLE_RATE)) as usize;
        Self {
            samples: Vec::with_capacity(limit.min(SAMPLE_RATE as usize * 30)),
            limit,
            gate: options.cue_gate.clone(),
            levels: LevelTracker::new(LEVEL_BLOCK),
            chunk: Vec::new(),
        }
    }

    /// Adds 16 kHz mono audio that arrived at `arrived`. Returns `true` once the time limit
    /// is reached; later audio is ignored.
    pub(crate) fn push(&mut self, audio: &[f32], arrived: Instant, sink: &mut EventSink) -> bool {
        let room = self.limit.saturating_sub(self.samples.len());
        let take = audio.len().min(room);
        if take > 0 {
            self.chunk.clear();
            if self.gate.as_ref().is_some_and(|g| g.is_muted(arrived)) {
                self.chunk.resize(take, 0.0);
            } else {
                self.chunk.extend_from_slice(&audio[..take]);
            }
            self.samples.extend_from_slice(&self.chunk);
            self.levels
                .push(&self.chunk, |level| sink(CaptureEvent::Level(level)));
            sink(CaptureEvent::Audio(self.chunk.clone()));
        }
        self.samples.len() >= self.limit
    }

    pub(crate) fn finish(self, end: CaptureEnd, device: String) -> Captured {
        Captured {
            samples: self.samples,
            end,
            device,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn collecting_sink() -> (EventSink, Arc<Mutex<Vec<CaptureEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink_events = Arc::clone(&events);
        let sink: EventSink = Box::new(move |e| {
            sink_events.lock().expect("lock").push(e);
        });
        (sink, events)
    }

    #[test]
    fn microphone_choice_from_settings() {
        assert_eq!(
            MicrophoneChoice::from_setting(None),
            MicrophoneChoice::SystemDefault
        );
        assert_eq!(
            MicrophoneChoice::from_setting(Some("  ")),
            MicrophoneChoice::SystemDefault
        );
        assert_eq!(
            MicrophoneChoice::from_setting(Some("{0.0.1.00000000}.{abc}")),
            MicrophoneChoice::Endpoint("{0.0.1.00000000}.{abc}".into())
        );
    }

    #[test]
    fn accumulator_stops_at_the_time_limit() {
        let options = CaptureOptions {
            max_duration: Duration::from_millis(100),
            ..CaptureOptions::default()
        };
        let (mut sink, events) = collecting_sink();
        let mut acc = Accumulator::new(&options);
        let now = Instant::now();
        assert!(!acc.push(&[0.1; 1_000], now, &mut sink));
        assert!(acc.push(&[0.1; 1_000], now, &mut sink));
        assert!(acc.push(&[0.1; 1_000], now, &mut sink));
        assert_eq!(acc.samples.len(), 1_600);
        let levels = events
            .lock()
            .expect("lock")
            .iter()
            .filter(|e| matches!(e, CaptureEvent::Level(_)))
            .count();
        assert_eq!(levels, 2);
    }

    #[test]
    fn the_time_limit_is_never_above_ten_minutes() {
        let options = CaptureOptions {
            max_duration: Duration::from_secs(3_600),
            ..CaptureOptions::default()
        };
        assert_eq!(Accumulator::new(&options).limit, 600 * SAMPLE_RATE as usize);
    }

    #[test]
    fn audio_during_the_start_cue_is_silenced() {
        let t0 = Instant::now();
        let gate = CueGate::pending(t0);
        gate.playing_until(t0 + Duration::from_millis(80));
        let options = CaptureOptions {
            cue_gate: Some(gate),
            ..CaptureOptions::default()
        };
        let (mut sink, events) = collecting_sink();
        let mut acc = Accumulator::new(&options);
        acc.push(&[0.5; 160], t0 + Duration::from_millis(10), &mut sink);
        acc.push(&[0.5; 160], t0 + Duration::from_millis(300), &mut sink);
        let captured = acc.finish(CaptureEnd::Stopped, "Mic".into());
        assert!(captured.samples[..160].iter().all(|s| *s == 0.0));
        assert!(captured.samples[160..].iter().all(|s| *s == 0.5));
        // What the live caption sees is muted too.
        let first_audio = events
            .lock()
            .expect("lock")
            .iter()
            .find_map(|e| match e {
                CaptureEvent::Audio(a) => Some(a.clone()),
                _ => None,
            })
            .expect("audio event");
        assert!(first_audio.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn captured_audio_converts_to_a_wav_recording() {
        let c = Captured {
            samples: vec![0.0; 16_000],
            end: CaptureEnd::Stopped,
            device: "Mic".into(),
        };
        assert_eq!(c.duration(), Duration::from_secs(1));
        let bytes = c.wav_bytes();
        assert_eq!(bytes.len(), 44 + 32_000);
        assert_eq!(&bytes[..4], b"RIFF");
    }
}
