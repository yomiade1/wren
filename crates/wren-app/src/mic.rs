//! The microphone list and the live level meter on the Dictation page and in setup.
//!
//! The meter opens its own WASAPI capture (shared mode, so it can run beside dictation) and
//! sends the level to the window that asked for it. It keeps no audio: samples are dropped
//! as they arrive, and it stops by itself after [`MONITOR_LIMIT`] unless the page asks again.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, EventTarget};
use wren_audio::{CaptureEvent, CaptureOptions, Microphone, MicrophoneChoice, Recording};
use wren_core::WrenError;
use wren_session::VOICE_LEVEL;

use crate::health::Device;
use crate::state::{lock, App};

/// The meter runs at most this long per request.
pub const MONITOR_LIMIT: Duration = Duration::from_secs(90);

pub fn devices() -> Result<Vec<Device>, WrenError> {
    Ok(wren_audio::windows::devices::list()?
        .into_iter()
        .map(|d| Device {
            id: d.id,
            name: d.name,
            is_default: d.is_default,
        })
        .collect())
}

#[derive(Clone, Serialize)]
struct LevelMsg {
    run: u64,
    meter: f32,
    voice: bool,
}

#[derive(Clone, Serialize)]
struct EndedMsg {
    run: u64,
    reason: &'static str,
}

/// The running meter, if any.
#[derive(Default)]
pub struct Monitor {
    recording: Mutex<Option<Box<dyn Recording>>>,
    run: AtomicU64,
}

impl Monitor {
    /// Starts (or restarts) the meter on `microphone` (`None`: the Windows default) and
    /// sends `mic:level` events to `window`. Returns the run number the events carry.
    pub fn start(
        &self,
        app: &Arc<App>,
        window: String,
        microphone: Option<String>,
    ) -> Result<u64, String> {
        self.stop();
        let run = self.run.fetch_add(1, Ordering::SeqCst) + 1;
        let handle: AppHandle = app.handle.clone();
        let weak = Arc::downgrade(app);
        // Capture buffers the samples; drop them by keeping only the level events.
        let sink = Box::new(move |event: CaptureEvent| match event {
            CaptureEvent::Level(level) => {
                let voice = level.meter >= VOICE_LEVEL;
                if voice {
                    if let Some(app) = weak.upgrade() {
                        app.heard_voice();
                    }
                }
                let _ = handle.emit_to(
                    EventTarget::webview_window(window.as_str()),
                    "mic:level",
                    LevelMsg {
                        run,
                        meter: level.meter,
                        voice,
                    },
                );
            }
            CaptureEvent::Ended(end) => {
                let reason = match end {
                    wren_audio::CaptureEnd::TimeLimit | wren_audio::CaptureEnd::Stopped => "limit",
                    wren_audio::CaptureEnd::DeviceLost => "device_lost",
                    wren_audio::CaptureEnd::Failed => "failed",
                };
                let _ = handle.emit_to(
                    EventTarget::webview_window(window.as_str()),
                    "mic:ended",
                    EndedMsg { run, reason },
                );
            }
            _ => {}
        });
        let options = CaptureOptions {
            microphone: MicrophoneChoice::from_setting(microphone.as_deref()),
            max_duration: MONITOR_LIMIT,
            cue_gate: None,
        };
        let recording = wren_audio::windows::WasapiMicrophone
            .start(options, sink)
            .map_err(|e| format!("{} {}", e.user_message(), e.next_step()))?;
        *lock(&self.recording) = Some(recording);
        Ok(run)
    }

    pub fn stop(&self) {
        if let Some(recording) = lock(&self.recording).take() {
            recording.cancel();
        }
    }
}

/// Setup's "Try it": records while the person holds the button, then runs the real speech
/// engine and formatter on it, without inserting anything. It checks the microphone, the
/// engine and the formatting in one go, and works whatever window has focus.
#[derive(Default)]
pub struct Practice {
    recording: Mutex<Option<Box<dyn Recording>>>,
}

#[derive(Serialize)]
pub struct PracticeResult {
    pub heard: String,
    pub written: String,
    pub rules: Vec<&'static str>,
    pub seconds: f32,
}

impl Practice {
    pub fn start(&self, app: &Arc<App>, window: String) -> Result<(), String> {
        if app.shared_engine().is_none() {
            return Err("The speech engine is not ready yet.".to_owned());
        }
        self.cancel();
        let handle: AppHandle = app.handle.clone();
        let sink = Box::new(move |event: CaptureEvent| {
            if let CaptureEvent::Level(level) = event {
                let _ = handle.emit_to(
                    EventTarget::webview_window(window.as_str()),
                    "practice:level",
                    level.meter,
                );
            }
        });
        let config = app.config();
        let options = CaptureOptions {
            microphone: MicrophoneChoice::from_setting(
                config.settings.dictation.microphone.as_deref(),
            ),
            max_duration: Duration::from_secs(30),
            cue_gate: None,
        };
        let recording = wren_audio::windows::WasapiMicrophone
            .start(options, sink)
            .map_err(|e| format!("{} {}", e.user_message(), e.next_step()))?;
        *lock(&self.recording) = Some(recording);
        Ok(())
    }

    pub fn cancel(&self) {
        if let Some(recording) = lock(&self.recording).take() {
            recording.cancel();
        }
    }

    pub fn finish(&self, app: &Arc<App>) -> Result<PracticeResult, String> {
        let recording = lock(&self.recording)
            .take()
            .ok_or("Nothing was recorded.")?;
        let captured = recording
            .stop()
            .map_err(|e| format!("{} {}", e.user_message(), e.next_step()))?;
        let engine = app
            .shared_engine()
            .ok_or("The speech engine is not ready yet.")?;
        let recognition =
            wren_speech::recognize(&engine, &captured.samples, &wren_core::CancelToken::new())
                .map_err(|e| format!("{} {}", e.user_message(), e.next_step()))?;
        let config = app.config();
        let options = config
            .settings
            .formatting
            .options_for(None, &config.settings.speech.language);
        let with_pauses = recognition.text_with_pauses(wren_speech::PAUSE_GAP_MS);
        let formatted = wren_formatter::format(
            &wren_formatter::FormatInput::new(&with_pauses),
            &options,
            &config.vocabulary,
        );
        let mut rules: Vec<&'static str> = formatted.trace.iter().map(|r| r.label()).collect();
        rules.dedup();
        Ok(PracticeResult {
            heard: recognition.text.trim().to_owned(),
            written: formatted.text,
            rules,
            seconds: captured.duration().as_secs_f32(),
        })
    }
}
