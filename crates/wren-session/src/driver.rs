//! Runs the [`Machine`] on its own thread and carries out its effects with the real (or fake)
//! microphone, speech engine, inserter and history.
//!
//! Threads: the session thread only routes messages and never blocks on slow work. Opening
//! the microphone, recognition, target capture, insertion and saving each run on a short-lived
//! worker that posts its result back. The keyboard hook and capture have their own threads.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use wren_audio::{
    CaptureEvent, CaptureOptions, Cue, CueGate, Microphone, MicrophoneChoice, Recording,
};
use wren_core::CancelToken;
use wren_input::{HookShared, KeyEvent};
use wren_insert::{Correction, InsertOptions, Inserter, Target};
use wren_speech::{LiveOptions, LiveTranscriber, SharedEngine, PAUSE_GAP_MS};
use wren_store::settings::Config;
use wren_store::Store;

use crate::machine::{Command, Effect, Heard, Input, Machine, Problem, ShortcutHealth, Status};

/// Plays start and stop cues.
pub trait CuePlayer: Send + Sync {
    /// Returns at once. For the start cue, `gate` must be told when the sound ends (or
    /// released if it cannot play).
    fn play(&self, cue: Cue, gate: Option<CueGate>);
}

/// No sounds (tests, and when cues are unavailable).
pub struct Silent;

impl CuePlayer for Silent {
    fn play(&self, _cue: Cue, gate: Option<CueGate>) {
        if let Some(gate) = gate {
            gate.release();
        }
    }
}

/// What the session tells the app, from several threads.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Status(Status),
    /// Input level, 0..=1, about every 50 ms while listening.
    Level(f32),
    /// What the engine hears so far (live caption).
    Partial(String),
    /// The person fixed a word by hand after inserting; offer to remember it.
    Correction {
        heard: String,
        corrected: String,
        app: String,
    },
}

pub type Observer = Arc<dyn Fn(Update) + Send + Sync>;

/// What the session drives.
pub struct Services {
    pub microphone: Arc<dyn Microphone>,
    pub engine: SharedEngine,
    pub inserter: Arc<dyn Inserter>,
    pub cues: Arc<dyn CuePlayer>,
    /// History. `None` when it could not be opened; dictation still works.
    pub store: Option<Arc<Mutex<Store>>>,
    /// The keyboard hook's settings (key, pause, Esc).
    pub hook: Arc<HookShared>,
}

enum Msg {
    Input(Input),
    Audio(u64, Vec<f32>),
    Started(u64, Result<Box<dyn Recording>, Problem>),
    Shutdown,
}

/// Sends to a running session. Cheap to clone; usable from any thread.
#[derive(Clone)]
pub struct SessionHandle(Sender<Msg>);

impl SessionHandle {
    pub fn key(&self, key: KeyEvent) {
        let _ = self.0.send(Msg::Input(Input::Key(key)));
    }

    pub fn command(&self, command: Command) {
        let _ = self.0.send(Msg::Input(Input::Command(command)));
    }

    pub fn settings(&self, config: Config) {
        let _ = self.0.send(Msg::Input(Input::Settings(Arc::new(config))));
    }

    pub fn shortcut(&self, health: ShortcutHealth) {
        let _ = self.0.send(Msg::Input(Input::Shortcut(health)));
    }

    fn input(&self, input: Input) {
        let _ = self.0.send(Msg::Input(input));
    }
}

/// The running session. Dropping it cancels any dictation and stops the thread.
pub struct Session {
    handle: SessionHandle,
    thread: Option<JoinHandle<()>>,
}

impl Session {
    pub fn start(services: Services, config: Config, observer: Observer) -> Self {
        let (tx, rx) = mpsc::channel();
        let handle = SessionHandle(tx);
        let config = Arc::new(config);
        services
            .hook
            .set_key(config.settings.dictation.shortcut_key);
        let mut driver = Driver {
            model: model_id(&services.engine),
            services,
            observer,
            me: handle.clone(),
            recording: None,
            starting: None,
            pending_stop: None,
            live: None,
            recognizing: None,
            corrections: None,
        };
        let mut machine = Machine::new(Arc::clone(&config));
        let thread = std::thread::Builder::new()
            .name("wren-session".into())
            .spawn(move || {
                // First status, so every surface starts from the truth.
                let status = machine.status();
                (driver.observer)(Update::Status(status));
                driver.run(&mut machine, &rx);
            })
            .ok();
        Self { handle, thread }
    }

    pub fn handle(&self) -> SessionHandle {
        self.handle.clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.handle.0.send(Msg::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn model_id(engine: &SharedEngine) -> String {
    match engine.lock() {
        Ok(engine) => engine.model_id().to_owned(),
        Err(poisoned) => poisoned.into_inner().model_id().to_owned(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(work) {
        tracing::error!(%error, "could not start a session worker");
    }
}

struct Driver {
    services: Services,
    observer: Observer,
    me: SessionHandle,
    model: String,
    /// The microphone for the current session.
    recording: Option<(u64, Box<dyn Recording>)>,
    /// A session whose microphone is still opening.
    starting: Option<u64>,
    /// Stop was asked for before the microphone finished opening: (session, cue, keep audio).
    pending_stop: Option<(u64, bool, bool)>,
    live: Option<(u64, LiveTranscriber)>,
    recognizing: Option<(u64, CancelToken)>,
    corrections: Option<CancelToken>,
}

impl Driver {
    fn run(&mut self, machine: &mut Machine, rx: &Receiver<Msg>) {
        loop {
            let msg = match machine.deadline() {
                Some(deadline) => {
                    match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                        Ok(msg) => msg,
                        Err(RecvTimeoutError::Timeout) => Msg::Input(Input::Tick),
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
                None => match rx.recv() {
                    Ok(msg) => msg,
                    Err(_) => break,
                },
            };
            let input = match msg {
                Msg::Shutdown => break,
                Msg::Input(input) => input,
                Msg::Audio(session, audio) => {
                    if let Some((live_session, live)) = &self.live {
                        if *live_session == session {
                            live.push(&audio);
                        }
                    }
                    continue;
                }
                Msg::Started(session, result) => match self.started(session, result) {
                    Some(input) => input,
                    None => continue,
                },
            };
            if let Input::Settings(config) = &input {
                self.services
                    .hook
                    .set_key(config.settings.dictation.shortcut_key);
            }
            for effect in machine.handle(input, Instant::now()) {
                self.apply(effect);
            }
        }
        self.discard_capture();
        if let Some(cancel) = self.corrections.take() {
            cancel.cancel();
        }
    }

    /// The microphone finished opening.
    fn started(
        &mut self,
        session: u64,
        result: Result<Box<dyn Recording>, Problem>,
    ) -> Option<Input> {
        let wanted = self.starting == Some(session);
        self.starting = None;
        match result {
            Ok(recording) if wanted => {
                self.recording = Some((session, recording));
                if let Some((stop_session, cue, keep_audio)) = self.pending_stop.take() {
                    if stop_session == session {
                        self.stop_capture(session, cue, keep_audio);
                    }
                }
                None
            }
            // Cancelled while opening.
            Ok(recording) => {
                recording.cancel();
                None
            }
            Err(problem) => {
                if let Some((live_session, live)) = self.live.take() {
                    if live_session == session {
                        live.cancel();
                    }
                }
                if self.pending_stop.is_some_and(|(s, _, _)| s == session) {
                    self.pending_stop = None;
                    // The machine is already transcribing; tell it nothing was captured.
                    return Some(Input::Recognized {
                        session,
                        result: Err(problem),
                    });
                }
                wanted.then_some(Input::CaptureFailed { session, problem })
            }
        }
    }

    fn apply(&mut self, effect: Effect) {
        match effect {
            Effect::Publish(status) => (self.observer)(Update::Status(status)),
            Effect::EscapeActive(active) => self.services.hook.set_escape_active(active),
            Effect::SetPaused(paused) => self.services.hook.set_paused(paused),
            Effect::CaptureTarget {
                session,
                read_context,
            } => {
                let inserter = Arc::clone(&self.services.inserter);
                let me = self.me.clone();
                spawn("wren-target", move || {
                    let target = inserter.capture(read_context);
                    me.input(Input::TargetCaptured { session, target });
                });
            }
            Effect::StartCapture {
                session,
                microphone,
                max,
                cue,
            } => self.start_capture(session, microphone, max, cue),
            Effect::StopCapture {
                session,
                cue,
                keep_audio,
            } => self.stop_capture(session, cue, keep_audio),
            Effect::CancelCapture { session } => {
                if self.starting == Some(session) {
                    self.starting = None;
                }
                if self.pending_stop.is_some_and(|(s, _, _)| s == session) {
                    self.pending_stop = None;
                }
                self.discard_capture();
                if let Some((s, cancel)) = self.recognizing.take() {
                    if s == session {
                        cancel.cancel();
                    }
                }
            }
            Effect::Insert {
                session,
                target,
                text,
                options,
            } => {
                let inserter = Arc::clone(&self.services.inserter);
                let me = self.me.clone();
                spawn("wren-insert-job", move || {
                    let started = Instant::now();
                    let result = inserter
                        .insert(&target, &text, options)
                        .map_err(|e| (Problem::from(&e.error), e.on_clipboard));
                    tracing::info!(
                        session,
                        insert_ms = started.elapsed().as_millis() as u64,
                        outcome = match &result {
                            Ok(_) => "delivered",
                            Err((problem, _)) => problem.code,
                        },
                        "insertion finished"
                    );
                    me.input(Input::Inserted {
                        session,
                        app: None,
                        result,
                    });
                });
            }
            Effect::CopyText { session, text } => {
                let inserter = Arc::clone(&self.services.inserter);
                let me = self.me.clone();
                spawn("wren-copy-job", move || {
                    let options = InsertOptions {
                        copy_only: true,
                        restore_clipboard: false,
                    };
                    let result = inserter
                        .insert(&Target::default(), &text, options)
                        .map_err(|e| (Problem::from(&e.error), e.on_clipboard));
                    me.input(Input::Inserted {
                        session,
                        app: None,
                        result,
                    });
                });
            }
            Effect::PasteElsewhere {
                session,
                text,
                options,
            } => {
                let inserter = Arc::clone(&self.services.inserter);
                let me = self.me.clone();
                spawn("wren-paste-job", move || {
                    let target = match inserter.activate_last_app() {
                        Ok(()) => inserter.capture(false),
                        Err(_) => Target::default(),
                    };
                    let app = Some(target.app_name.clone()).filter(|a| !a.is_empty());
                    let result = inserter
                        .insert(&target, &text, options)
                        .map_err(|e| (Problem::from(&e.error), e.on_clipboard));
                    me.input(Input::Inserted {
                        session,
                        app,
                        result,
                    });
                });
            }
            Effect::Save {
                session,
                mut entry,
                audio,
            } => {
                let Some(store) = self.services.store.clone() else {
                    self.me.input(Input::Saved { session, ok: false });
                    return;
                };
                entry.created_at_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
                let me = self.me.clone();
                spawn("wren-save", move || {
                    let ok = match lock(&store).add(&entry, audio.as_deref()) {
                        Ok(_) => true,
                        Err(error) => {
                            tracing::warn!(code = error.code(), "could not save to history");
                            false
                        }
                    };
                    me.input(Input::Saved { session, ok });
                });
            }
            Effect::WatchCorrections { target, text } => {
                if let Some(old) = self.corrections.take() {
                    old.cancel();
                }
                let cancel = CancelToken::new();
                self.corrections = Some(cancel.clone());
                let observer = Arc::clone(&self.observer);
                let app = target.app_name.clone();
                self.services.inserter.watch_corrections(
                    &target,
                    &text,
                    cancel,
                    Box::new(move |found: Correction| {
                        observer(Update::Correction {
                            heard: found.heard,
                            corrected: found.corrected,
                            app,
                        });
                    }),
                );
            }
        }
    }

    fn start_capture(
        &mut self,
        session: u64,
        microphone: Option<String>,
        max: Duration,
        cue: bool,
    ) {
        if let Some(old) = self.corrections.take() {
            old.cancel();
        }
        self.discard_capture();
        self.starting = Some(session);

        let observer = Arc::clone(&self.observer);
        let live = LiveTranscriber::start(
            SharedEngine::clone(&self.services.engine),
            LiveOptions::default(),
            Box::new(move |partial| observer(Update::Partial(partial.text))),
        );
        self.live = Some((session, live));

        let gate = cue.then(|| CueGate::pending(Instant::now()));
        if let Some(gate) = &gate {
            self.services.cues.play(Cue::Start, Some(gate.clone()));
        }
        let options = CaptureOptions {
            microphone: MicrophoneChoice::from_setting(microphone.as_deref()),
            max_duration: max,
            cue_gate: gate,
        };
        let microphone = Arc::clone(&self.services.microphone);
        let me = self.me.clone();
        let observer = Arc::clone(&self.observer);
        spawn("wren-mic-open", move || {
            let events = me.clone();
            let sink = Box::new(move |event: CaptureEvent| match event {
                CaptureEvent::Audio(audio) => {
                    let _ = events.0.send(Msg::Audio(session, audio));
                }
                CaptureEvent::Level(level) => {
                    observer(Update::Level(level.meter));
                    events.input(Input::Level {
                        session,
                        meter: level.meter,
                    });
                }
                CaptureEvent::Ended(end) => events.input(Input::CaptureEnded { session, end }),
                CaptureEvent::Started { device } | CaptureEvent::Switched { device } => {
                    tracing::info!(%device, "recording");
                }
            });
            let result = microphone
                .start(options, sink)
                .map_err(|e| Problem::from(&e));
            let _ = me.0.send(Msg::Started(session, result));
        });
    }

    fn stop_capture(&mut self, session: u64, cue: bool, keep_audio: bool) {
        if let Some((live_session, live)) = self.live.take() {
            if live_session == session {
                live.cancel();
            }
        }
        let recording = match self.recording.take() {
            Some((s, recording)) if s == session => recording,
            other => {
                self.recording = other;
                if self.starting == Some(session) {
                    self.pending_stop = Some((session, cue, keep_audio));
                }
                return;
            }
        };
        let cancel = CancelToken::new();
        self.recognizing = Some((session, cancel.clone()));
        let engine = SharedEngine::clone(&self.services.engine);
        let cues = Arc::clone(&self.services.cues);
        let model = self.model.clone();
        let me = self.me.clone();
        spawn("wren-recognize", move || {
            let released = Instant::now();
            let result: Result<Heard, Problem> = (|| {
                let captured = recording.stop().map_err(|e| Problem::from(&e))?;
                let stopped = released.elapsed();
                if cue {
                    // Only after the microphone has stopped, so it cannot be recorded (R15).
                    cues.play(Cue::Stop, None);
                }
                let recognition = wren_speech::recognize(&engine, &captured.samples, &cancel)
                    .map_err(|e| Problem::from(&e))?;
                // Durations only, never what was said: these lines are how "time from
                // letting go of the key to text" is measured (docs/validation.md).
                tracing::info!(
                    session,
                    audio_ms = captured.duration().as_millis() as u64,
                    stop_ms = stopped.as_millis() as u64,
                    recognise_ms = (released.elapsed() - stopped).as_millis() as u64,
                    "recognised"
                );
                Ok(Heard {
                    raw: recognition.text.trim().to_owned(),
                    with_pauses: recognition.text_with_pauses(PAUSE_GAP_MS),
                    duration_ms: u32::try_from(captured.duration().as_millis()).unwrap_or(u32::MAX),
                    audio: keep_audio.then(|| captured.wav_bytes()),
                    model,
                })
            })();
            if result.as_ref().is_err_and(|p| p.code == "cancelled") {
                return;
            }
            me.input(Input::Recognized { session, result });
        });
    }

    fn discard_capture(&mut self) {
        if let Some((_, live)) = self.live.take() {
            live.cancel();
        }
        if let Some((_, recording)) = self.recording.take() {
            recording.cancel();
        }
    }
}
