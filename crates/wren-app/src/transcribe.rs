//! "Transcribe a file": one job at a time on a worker, with progress, cancel, and saving the
//! result in the five export formats. Nothing is written until the person picks a file name.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use tauri::{Emitter, EventTarget};
use wren_core::{CancelToken, TranscriptSegment, WrenError};
use wren_formatter::{format, FormatInput};
use wren_store::export::{ExportFormat, Transcript};

use crate::state::{lock, App};

#[derive(Debug, Clone, Serialize)]
pub struct Done {
    pub name: String,
    pub duration_ms: u64,
    pub segments: Vec<Segment>,
    pub model: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Segment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Event {
    Progress {
        job: u64,
        fraction: Option<f64>,
        done_ms: u64,
        total_ms: Option<u64>,
        seconds_left: Option<u64>,
    },
    Done {
        job: u64,
        result: Done,
    },
    Failed {
        job: u64,
        message: String,
    },
    Cancelled {
        job: u64,
    },
}

#[derive(Default)]
pub struct Jobs {
    running: Mutex<Option<(u64, CancelToken)>>,
    next: Mutex<u64>,
    last: Mutex<Option<(Done, Vec<TranscriptSegment>, String)>>,
}

impl Jobs {
    /// Starts transcribing `path`; events go to `window` as `transcribe:event`.
    pub fn start(&self, app: &Arc<App>, window: String, path: PathBuf) -> Result<u64, String> {
        let engine = app.shared_engine().ok_or_else(|| {
            "The speech engine is not ready, so files cannot be transcribed yet.".to_owned()
        })?;
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !wren_audio::SUPPORTED_EXTENSIONS.contains(&ext.as_str()) {
            return Err(format!(
                "Wren can transcribe {} files. “{}” is not one of them.",
                wren_audio::SUPPORTED_EXTENSIONS
                    .iter()
                    .map(|e| e.to_uppercase())
                    .collect::<Vec<_>>()
                    .join(", "),
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ));
        }
        self.cancel();
        let job = {
            let mut next = lock(&self.next);
            *next += 1;
            *next
        };
        let cancel = CancelToken::new();
        *lock(&self.running) = Some((job, cancel.clone()));
        let config = app.config();
        let app = Arc::clone(app);
        std::thread::Builder::new()
            .name("wren-transcribe".into())
            .spawn(move || {
                let target = EventTarget::webview_window(window.as_str());
                let emit = |event: Event| {
                    let _ = app
                        .handle
                        .emit_to(target.clone(), "transcribe:event", event);
                };
                let started = Instant::now();
                let mut last_sent = Instant::now() - std::time::Duration::from_secs(1);
                let mut progress = |p: wren_speech::FileProgress| {
                    if last_sent.elapsed().as_millis() < 150 {
                        return;
                    }
                    last_sent = Instant::now();
                    let fraction = p.fraction();
                    let seconds_left = fraction.filter(|f| *f > 0.02).map(|f| {
                        let spent = started.elapsed().as_secs_f64();
                        (spent / f - spent).max(0.0).round() as u64
                    });
                    emit(Event::Progress {
                        job,
                        fraction,
                        done_ms: p.done.as_millis() as u64,
                        total_ms: p.total.map(|t| t.as_millis() as u64),
                        seconds_left,
                    });
                };
                let result = wren_speech::transcribe_file(&path, &engine, &cancel, &mut progress);
                let model = wren_speech::model::find(config.settings.speech.model.as_deref())
                    .name
                    .to_owned();
                match result {
                    Ok(transcript) => {
                        let options = config
                            .settings
                            .formatting
                            .options_for(None, &config.settings.speech.language);
                        let segments: Vec<TranscriptSegment> = transcript
                            .segments
                            .into_iter()
                            .map(|mut s| {
                                let formatted = format(
                                    &FormatInput::new(&s.raw_text),
                                    &options,
                                    &config.vocabulary,
                                );
                                if !formatted.text.trim().is_empty() {
                                    s.text = formatted.text;
                                }
                                s
                            })
                            .collect();
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let done = Done {
                            name: name.clone(),
                            duration_ms: transcript.duration.as_millis() as u64,
                            segments: segments
                                .iter()
                                .map(|s| Segment {
                                    start_ms: s.start_ms,
                                    end_ms: s.end_ms,
                                    text: s.text.clone(),
                                })
                                .collect(),
                            model: model.clone(),
                        };
                        *lock(&app.jobs.last) = Some((
                            done.clone(),
                            segments,
                            config.settings.speech.language.clone(),
                        ));
                        emit(Event::Done { job, result: done });
                    }
                    Err(WrenError::Cancelled) => emit(Event::Cancelled { job }),
                    Err(error) => {
                        tracing::warn!(code = error.code(), "file transcription failed");
                        emit(Event::Failed {
                            job,
                            message: format!("{} {}", error.user_message(), error.next_step()),
                        });
                    }
                }
                let mut running = lock(&app.jobs.running);
                if running.as_ref().is_some_and(|(j, _)| *j == job) {
                    *running = None;
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(job)
    }

    pub fn cancel(&self) {
        if let Some((_, cancel)) = lock(&self.running).take() {
            cancel.cancel();
        }
    }

    /// The last finished transcript rendered as `format`, with a suggested file name.
    pub fn render(&self, format: ExportFormat) -> Option<(String, String)> {
        let last = lock(&self.last);
        let (done, segments, language) = last.as_ref()?;
        let text = Transcript {
            source_name: &done.name,
            engine: &done.model,
            language,
            segments,
        }
        .render(format);
        let stem = Path::new(&done.name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "transcript".into());
        Some((format!("{stem}.{}", format.extension()), text))
    }
}
