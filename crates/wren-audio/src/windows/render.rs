//! Plays the start and stop cues on the default output device.
//!
//! Playback runs on its own short-lived thread and never blocks the caller. For the start
//! cue, the [`CueGate`] learns when the sound will have finished so capture can mute it
//! (finding R15). If there is no speaker or playback fails, the gate is released at once.

use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioClient, IAudioRenderClient, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::CLSCTX_ALL;

use super::devices::enumerator;
use super::{hr_text, ComGuard};
use crate::cue::{Cue, CueGate};

const CUE_RATE: u32 = 48_000;

/// Starts playing `cue`. Returns at once. `gate` (for the start cue) is told when the sound
/// ends, or released if it cannot play.
pub fn play_cue(cue: Cue, gate: Option<CueGate>) {
    let spawned = std::thread::Builder::new().name("wren-cue".into()).spawn({
        let gate = gate.clone();
        move || {
            if let Err(reason) = play(cue, gate.as_ref()) {
                tracing::info!("cue not played: {reason}");
                if let Some(gate) = gate {
                    gate.release();
                }
            }
        }
    });
    if spawned.is_err() {
        if let Some(gate) = gate {
            gate.release();
        }
    }
}

fn play(cue: Cue, gate: Option<&CueGate>) -> Result<(), String> {
    let _com = ComGuard::init().map_err(|hr| format!("COM {}", hr_text(hr)))?;
    let enumerator = enumerator().map_err(|e| e.to_string())?;
    let samples = cue.samples(CUE_RATE);
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
        nChannels: 1,
        nSamplesPerSec: CUE_RATE,
        nAvgBytesPerSec: CUE_RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    // SAFETY: COM calls on live interfaces on this thread. The render buffer from GetBuffer is
    // valid for `frames` mono f32 frames until ReleaseBuffer and is only written in between.
    unsafe {
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("no output device {}", hr_text(e.code())))?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("activate {}", hr_text(e.code())))?;
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                2_000_000,
                0,
                &format,
                None,
            )
            .map_err(|e| format!("initialize {}", hr_text(e.code())))?;
        let capacity = client
            .GetBufferSize()
            .map_err(|e| format!("buffer size {}", hr_text(e.code())))?;
        let frames = (samples.len() as u32).min(capacity);
        let render: IAudioRenderClient = client
            .GetService()
            .map_err(|e| format!("render service {}", hr_text(e.code())))?;
        let buffer = render
            .GetBuffer(frames)
            .map_err(|e| format!("get buffer {}", hr_text(e.code())))?;
        std::ptr::copy_nonoverlapping(samples.as_ptr(), buffer as *mut f32, frames as usize);
        render
            .ReleaseBuffer(frames, 0)
            .map_err(|e| format!("release buffer {}", hr_text(e.code())))?;
        let latency =
            Duration::from_nanos(client.GetStreamLatency().unwrap_or(0).max(0) as u64 * 100);
        client
            .Start()
            .map_err(|e| format!("start {}", hr_text(e.code())))?;
        let started = Instant::now();
        let length = Duration::from_secs_f64(f64::from(frames) / f64::from(CUE_RATE));
        if let Some(gate) = gate {
            gate.playing_until(started + length + latency);
        }
        // Let the sound finish before releasing the device; bounded in case it never drains.
        let deadline = started + length + Duration::from_millis(500);
        while Instant::now() < deadline {
            match client.GetCurrentPadding() {
                Ok(0) | Err(_) => break,
                Ok(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        std::thread::sleep(latency.min(Duration::from_millis(100)));
        let _ = client.Stop();
    }
    Ok(())
}
