//! Start and stop sounds, and the gate that keeps them out of the recording (finding R15).
//!
//! The legacy app played its start beep while the microphone was already open, so the beep
//! ended up in every recording and sometimes in the transcript. Here:
//!
//! - the **stop** cue plays only after capture has stopped, so it cannot be recorded;
//! - the **start** cue plays while capture starts, and capture replaces everything it
//!   receives until the cue has finished playing (plus [`CUE_TAIL`] for output latency and
//!   room echo) with silence. The mute lasts about 0.2 s in all.
//!
//! [`CueGate`] is the shared flag between the player and the capture thread. It is
//! platform-neutral so the timing rules are unit-tested; playback itself is Windows-only.

use std::f32::consts::PI;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Extra mute after the cue's last sample leaves the speaker: covers the device period and
/// echo from the room.
pub const CUE_TAIL: Duration = Duration::from_millis(120);

/// How long a gate may stay pending (player still opening the speaker) before capture stops
/// muting anyway, so a stuck output device can never silence a whole dictation.
pub const MAX_PENDING: Duration = Duration::from_millis(400);

/// Which sound to play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// Recording has started: two rising notes.
    Start,
    /// Recording has stopped: two falling notes.
    Stop,
}

impl Cue {
    /// The cue as mono samples at `rate`, peak amplitude 0.2.
    pub fn samples(self, rate: u32) -> Vec<f32> {
        let notes = match self {
            Self::Start => [660.0, 880.0],
            Self::Stop => [880.0, 660.0],
        };
        let note_len = (rate as f32 * 0.04) as usize; // 40 ms per note
        let fade = (rate as f32 * 0.006) as usize;
        let mut out = Vec::with_capacity(note_len * 2);
        for freq in notes {
            for i in 0..note_len {
                let t = i as f32 / rate as f32;
                let edge = i.min(note_len - 1 - i);
                let envelope = if edge < fade {
                    0.5 - 0.5 * (PI * edge as f32 / fade as f32).cos()
                } else {
                    1.0
                };
                out.push((2.0 * PI * freq * t).sin() * 0.2 * envelope);
            }
        }
        out
    }

    pub fn duration(self) -> Duration {
        Duration::from_millis(80)
    }
}

#[derive(Debug, Clone, Copy)]
enum GateState {
    Open,
    Pending { since: Instant },
    Until(Instant),
}

/// Tells capture when to replace incoming audio with silence. Clones share state.
#[derive(Debug, Clone)]
pub struct CueGate(Arc<Mutex<GateState>>);

impl CueGate {
    /// No cue: never mutes.
    pub fn open() -> Self {
        Self(Arc::new(Mutex::new(GateState::Open)))
    }

    /// A start cue is about to play: mute until the player says when it ends.
    pub fn pending(now: Instant) -> Self {
        Self(Arc::new(Mutex::new(GateState::Pending { since: now })))
    }

    /// The cue's last sample will have left the speaker at `end`.
    pub fn playing_until(&self, end: Instant) {
        self.set(GateState::Until(end + CUE_TAIL));
    }

    /// The cue could not play; stop muting.
    pub fn release(&self) {
        self.set(GateState::Open);
    }

    /// Whether audio arriving at `at` must be replaced with silence.
    pub fn is_muted(&self, at: Instant) -> bool {
        match self.get() {
            GateState::Open => false,
            GateState::Pending { since } => at.saturating_duration_since(since) < MAX_PENDING,
            GateState::Until(end) => at < end,
        }
    }

    fn get(&self) -> GateState {
        match self.0.lock() {
            Ok(state) => *state,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }

    fn set(&self, value: GateState) {
        match self.0.lock() {
            Ok(mut state) => *state = value,
            Err(poisoned) => *poisoned.into_inner() = value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_are_short_quiet_and_start_and_end_at_silence() {
        for cue in [Cue::Start, Cue::Stop] {
            let s = cue.samples(48_000);
            assert_eq!(s.len(), 3_840);
            assert!(s.iter().all(|v| v.abs() <= 0.2 + 1e-6));
            assert!(s[0].abs() < 1e-3 && s[s.len() - 1].abs() < 0.01);
        }
        assert_ne!(Cue::Start.samples(16_000), Cue::Stop.samples(16_000));
    }

    #[test]
    fn open_gate_never_mutes() {
        assert!(!CueGate::open().is_muted(Instant::now()));
    }

    #[test]
    fn pending_gate_mutes_until_the_cue_end_plus_tail() {
        let t0 = Instant::now();
        let gate = CueGate::pending(t0);
        let capture = gate.clone();
        assert!(capture.is_muted(t0 + Duration::from_millis(50)));
        gate.playing_until(t0 + Duration::from_millis(100));
        assert!(capture.is_muted(t0 + Duration::from_millis(219)));
        assert!(!capture.is_muted(t0 + Duration::from_millis(221)));
    }

    #[test]
    fn a_stuck_player_cannot_mute_the_whole_recording() {
        let t0 = Instant::now();
        let gate = CueGate::pending(t0);
        assert!(gate.is_muted(t0 + MAX_PENDING - Duration::from_millis(1)));
        assert!(!gate.is_muted(t0 + MAX_PENDING));
    }

    #[test]
    fn failed_cue_releases_the_gate() {
        let t0 = Instant::now();
        let gate = CueGate::pending(t0);
        gate.release();
        assert!(!gate.is_muted(t0));
    }
}
