//! The dictation state machine. Pure: it is told what happened and what time it is, and answers
//! with [`Effect`]s for the driver ([`crate::Session`]) to carry out. Nothing here waits,
//! spawns or reads a clock, so every transition is tested directly.
//!
//! ```text
//! Idle ─key down─► Listening(hold) ─key up─► Transcribing ─► (Review) ─► Inserting ─► Inserted
//!                    │  tap, tap again                          │                        Failed(why)
//!                    ▼                                          ▼
//!                  Listening(locked) ─key, silence, limit─► Transcribing
//! ```
//!
//! `Inserted` and `Failed` are resting states: they say what happened until the next
//! dictation or until they are dismissed. Esc, Cancel and a chord return to `Idle`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use wren_audio::CaptureEnd;
use wren_core::{ShortcutKey, WrenError};
use wren_formatter::{Category, FormatInput, FormatResult, OutputKind};
use wren_input::KeyEvent;
use wren_insert::{Delivery, InsertOptions, Target};
use wren_store::history::{NewEntry, Outcome};
use wren_store::settings::{Config, InsertMode, ShortcutMode};

/// A press shorter than this is a tap.
pub const TAP: Duration = Duration::from_millis(300);
/// After a tap, a second press within this time locks the session (hold-and-lock mode).
pub const DOUBLE_TAP: Duration = Duration::from_millis(400);
/// Input level (on the meter scale of `wren_audio::level::meter`) at or above which the
/// microphone is taken to be hearing a voice: about -36 dBFS.
pub const VOICE_LEVEL: f32 = 0.4;
/// A locked session in which no voice has been heard at all stops after this long, or after
/// the silence setting if that is longer.
pub const NO_SPEECH_STOP: Duration = Duration::from_secs(10);

/// A failure as people see it: no codes, a message and what to do. Built from [`WrenError`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// For logs and tests, never the main message.
    pub code: &'static str,
    pub message: String,
    pub next_step: &'static str,
}

impl From<&WrenError> for Problem {
    fn from(error: &WrenError) -> Self {
        Self {
            code: error.code(),
            message: error.user_message(),
            next_step: error.next_step(),
        }
    }
}

/// Why a dictation ended without inserting text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Nothing was said, or the key was only tapped.
    NothingHeard,
    /// No microphone, a blocked one, or one that disappeared.
    Microphone(Problem),
    /// The speech engine failed.
    Recognition(Problem),
    /// The text could not be inserted. It is kept: `on_clipboard` says whether it is on the
    /// clipboard, `saved` whether history has it.
    NotInserted {
        problem: Problem,
        text: String,
        app: String,
        on_clipboard: bool,
        saved: bool,
    },
}

/// What every surface (indicator, tray, CLI `status`) shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Idle,
    Listening {
        locked: bool,
    },
    Transcribing,
    /// Waiting for the person to approve, edit, copy or discard the text.
    Review {
        text: String,
        app: String,
    },
    Inserting,
    Inserted {
        delivery: Delivery,
        app: String,
        words: usize,
    },
    Failed(Failure),
}

/// Whether the dictation key works.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ShortcutHealth {
    #[default]
    Working,
    /// The keyboard hook could not be installed; the key does nothing (finding R1).
    Unavailable(Problem),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    /// The dictation key is paused and works as a normal key.
    pub paused: bool,
    pub key: ShortcutKey,
    pub shortcut: ShortcutHealth,
}

/// What the speech engine heard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    /// The engine's text.
    pub raw: String,
    /// The same with pause marks, for the formatter.
    pub with_pauses: String,
    pub duration_ms: u32,
    /// WAV of the recording when audio is being kept.
    pub audio: Option<Vec<u8>>,
    pub model: String,
}

/// Requests from the app, the tray, the indicator or the CLI.
///
/// `Debug` is written by hand: it prints the length of dictated text, never the text, so a
/// command can be logged (the log never holds dictated text; see `wren_core::logging`).
#[derive(Clone, PartialEq, Eq)]
pub enum Command {
    /// Start a locked session (tray, CLI).
    Start,
    /// Finish listening and transcribe.
    Stop,
    Toggle,
    /// Discard the dictation (or dismiss a result).
    Cancel,
    SetPaused(bool),
    /// Insert the reviewed text (possibly edited).
    ApproveReview(String),
    /// Copy the reviewed text instead of inserting it.
    CopyReview(String),
    /// After "Couldn't paste here": paste the kept text where the cursor is now.
    RetryInsert,
    /// After "Couldn't paste here": put the kept text on the clipboard (offered when Wren
    /// could not put it there at the time, so the text is never stuck on the indicator).
    CopyKept,
    /// Paste text chosen in Wren (history, tray) into the last app the person used (R7).
    PasteText(String),
    /// Clear an `Inserted` or `Failed` state.
    Dismiss,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = |f: &mut std::fmt::Formatter<'_>, name: &str, text: &str| {
            write!(f, "{name}({} characters)", text.chars().count())
        };
        match self {
            Self::Start => f.write_str("Start"),
            Self::Stop => f.write_str("Stop"),
            Self::Toggle => f.write_str("Toggle"),
            Self::Cancel => f.write_str("Cancel"),
            Self::SetPaused(paused) => write!(f, "SetPaused({paused})"),
            Self::ApproveReview(t) => text(f, "ApproveReview", t),
            Self::CopyReview(t) => text(f, "CopyReview", t),
            Self::RetryInsert => f.write_str("RetryInsert"),
            Self::CopyKept => f.write_str("CopyKept"),
            Self::PasteText(t) => text(f, "PasteText", t),
            Self::Dismiss => f.write_str("Dismiss"),
        }
    }
}

/// Everything the machine is told.
#[derive(Debug)]
pub enum Input {
    Key(KeyEvent),
    Command(Command),
    /// Time passed (the driver sends this at [`Machine::deadline`]).
    Tick,
    Settings(Arc<Config>),
    Shortcut(ShortcutHealth),
    Level {
        session: u64,
        meter: f32,
    },
    CaptureFailed {
        session: u64,
        problem: Problem,
    },
    /// Capture stopped by itself (time limit, device lost, failure).
    CaptureEnded {
        session: u64,
        end: CaptureEnd,
    },
    TargetCaptured {
        session: u64,
        target: Target,
    },
    Recognized {
        session: u64,
        result: Result<Heard, Problem>,
    },
    Inserted {
        session: u64,
        /// The app it went to (it can differ from the captured one for pastes from Wren).
        app: Option<String>,
        result: Result<Delivery, (Problem, bool)>,
    },
    /// History confirmed (or failed) saving a dictation.
    Saved {
        session: u64,
        ok: bool,
    },
}

/// What the driver must do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Read the focused window and field (on a worker; answer with `TargetCaptured`).
    CaptureTarget {
        session: u64,
        read_context: bool,
    },
    /// Open the microphone (play the start cue first when `cue`).
    StartCapture {
        session: u64,
        microphone: Option<String>,
        max: Duration,
        cue: bool,
    },
    /// Stop the microphone, play the stop cue when `cue`, recognise; answer with
    /// `Recognized`.
    StopCapture {
        session: u64,
        cue: bool,
        keep_audio: bool,
    },
    /// Stop and discard the microphone and any recognition in progress.
    CancelCapture {
        session: u64,
    },
    Insert {
        session: u64,
        target: Target,
        text: String,
        options: InsertOptions,
    },
    /// Put the text on the clipboard, nothing else (answer with `Inserted`).
    CopyText {
        session: u64,
        text: String,
    },
    /// Bring back the last app that was not Wren, then capture and insert there.
    PasteElsewhere {
        session: u64,
        text: String,
        options: InsertOptions,
    },
    /// Add to history (answer with `Saved`). `created_at_ms` is filled in by the driver.
    Save {
        session: u64,
        entry: NewEntry,
        audio: Option<Vec<u8>>,
    },
    WatchCorrections {
        target: Target,
        text: String,
    },
    /// Whether Esc belongs to Wren (the hook swallows it).
    EscapeActive(bool),
    SetPaused(bool),
    Publish(Status),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gesture {
    /// The key is down.
    Held { pressed: Instant },
    /// Tapped once; a second press locks.
    AwaitingSecondTap { until: Instant },
    /// Listening hands-free until the key is pressed again, silence, or the limit.
    Locked { since: Instant },
}

#[derive(Debug, Clone)]
struct Listening {
    gesture: Gesture,
    started: Instant,
    last_voice: Option<Instant>,
}

/// A dictation in progress after the key: its settings are frozen at the start, so changing
/// Settings cannot change it midway.
#[derive(Debug, Clone)]
struct Dictation {
    session: u64,
    config: Arc<Config>,
    target: Option<Target>,
}

#[derive(Debug, Clone)]
struct Ready {
    dictation: Dictation,
    heard: Heard,
    formatted: FormatResult,
    category: Category,
}

#[derive(Debug, Clone)]
enum Origin {
    /// A dictation: record it in history.
    Dictation(Box<Ready>),
    /// Text chosen in Wren (history, retry): already recorded.
    Paste,
}

#[derive(Debug, Clone)]
enum Phase {
    Idle,
    Listening(Dictation, Listening),
    Transcribing(Dictation, Option<Result<Heard, Problem>>),
    Review(Box<Ready>),
    Inserting {
        session: u64,
        origin: Origin,
        text: String,
        app: String,
        config: Arc<Config>,
        target: Option<Target>,
    },
    Rest(State),
}

pub struct Machine {
    config: Arc<Config>,
    phase: Phase,
    session: u64,
    paused: bool,
    shortcut: ShortcutHealth,
    published: Option<Status>,
    escape: bool,
}

impl Machine {
    pub fn new(config: Arc<Config>) -> Self {
        Self {
            config,
            phase: Phase::Idle,
            session: 0,
            paused: false,
            shortcut: ShortcutHealth::Working,
            published: None,
            escape: false,
        }
    }

    pub fn status(&self) -> Status {
        Status {
            state: self.state(),
            paused: self.paused,
            key: self.config.settings.dictation.shortcut_key,
            shortcut: self.shortcut.clone(),
        }
    }

    fn state(&self) -> State {
        match &self.phase {
            Phase::Idle => State::Idle,
            Phase::Listening(_, l) => State::Listening {
                locked: matches!(l.gesture, Gesture::Locked { .. }),
            },
            Phase::Transcribing(..) => State::Transcribing,
            Phase::Review(ready) => State::Review {
                text: ready.formatted.text.clone(),
                app: app_name(&ready.dictation),
            },
            Phase::Inserting { .. } => State::Inserting,
            Phase::Rest(state) => state.clone(),
        }
    }

    /// When the machine next needs a [`Input::Tick`], if ever.
    pub fn deadline(&self) -> Option<Instant> {
        let Phase::Listening(d, l) = &self.phase else {
            return None;
        };
        let dictation = &d.config.settings.dictation;
        let limit = l.started + Duration::from_secs(u64::from(dictation.max_session_seconds));
        let gesture = match l.gesture {
            Gesture::AwaitingSecondTap { until } => Some(until),
            Gesture::Locked { since } => dictation.silence_stop_ms.map(|ms| {
                let silence = Duration::from_millis(u64::from(ms));
                match l.last_voice {
                    Some(voice) => voice.max(since) + silence,
                    None => since + silence.max(NO_SPEECH_STOP),
                }
            }),
            Gesture::Held { .. } => None,
        };
        Some(gesture.map_or(limit, |g| g.min(limit)))
    }

    pub fn handle(&mut self, input: Input, now: Instant) -> Vec<Effect> {
        let mut fx = Vec::new();
        match input {
            Input::Settings(config) => self.config = config,
            Input::Shortcut(health) => self.shortcut = health,
            Input::Key(key) => self.key(key, now, &mut fx),
            Input::Command(command) => self.command(command, now, &mut fx),
            Input::Tick => {}
            Input::Level { session, meter } => {
                if let Phase::Listening(d, l) = &mut self.phase {
                    if d.session == session && meter >= VOICE_LEVEL {
                        l.last_voice = Some(now);
                    }
                }
            }
            Input::CaptureFailed { session, problem } => {
                if self.listening(session) {
                    self.phase = Phase::Rest(State::Failed(Failure::Microphone(problem)));
                }
            }
            Input::CaptureEnded { session, end } => {
                if self.listening(session) {
                    tracing::info!(?end, "capture ended by itself");
                    self.stop(&mut fx);
                }
            }
            Input::TargetCaptured { session, target } => match &mut self.phase {
                Phase::Listening(d, _) | Phase::Transcribing(d, _) if d.session == session => {
                    d.target = Some(target);
                    self.try_format(&mut fx);
                }
                _ => {}
            },
            Input::Recognized { session, result } => {
                if let Phase::Transcribing(d, heard) = &mut self.phase {
                    if d.session == session {
                        *heard = Some(result);
                        self.try_format(&mut fx);
                    }
                }
            }
            Input::Inserted {
                session,
                app,
                result,
            } => self.inserted(session, app, result, &mut fx),
            Input::Saved { session, ok } => {
                if let Phase::Rest(State::Failed(Failure::NotInserted { saved, .. })) =
                    &mut self.phase
                {
                    if self.session == session {
                        *saved = ok;
                    }
                }
            }
        }
        self.timers(now, &mut fx);
        self.publish(&mut fx);
        fx
    }

    fn listening(&self, session: u64) -> bool {
        matches!(&self.phase, Phase::Listening(d, _) if d.session == session)
    }

    fn idle_or_resting(&self) -> bool {
        matches!(self.phase, Phase::Idle | Phase::Rest(_))
    }

    fn start(&mut self, now: Instant, locked: bool, fx: &mut Vec<Effect>) {
        self.session += 1;
        let session = self.session;
        let config = Arc::clone(&self.config);
        let settings = &config.settings;
        fx.push(Effect::CaptureTarget {
            session,
            read_context: settings.formatting.use_context,
        });
        fx.push(Effect::StartCapture {
            session,
            microphone: settings.dictation.microphone.clone(),
            max: Duration::from_secs(u64::from(settings.dictation.max_session_seconds)),
            cue: settings.dictation.sound_cues,
        });
        let gesture = if locked {
            Gesture::Locked { since: now }
        } else {
            Gesture::Held { pressed: now }
        };
        self.phase = Phase::Listening(
            Dictation {
                session,
                config,
                target: None,
            },
            Listening {
                gesture,
                started: now,
                last_voice: None,
            },
        );
    }

    /// Stop listening and transcribe.
    fn stop(&mut self, fx: &mut Vec<Effect>) {
        let Phase::Listening(d, _) = &self.phase else {
            return;
        };
        let settings = &d.config.settings;
        fx.push(Effect::StopCapture {
            session: d.session,
            cue: settings.dictation.sound_cues,
            keep_audio: settings.privacy.keep_audio && settings.privacy.keep_history,
        });
        self.phase = Phase::Transcribing(d.clone(), None);
    }

    /// Discard whatever is in progress.
    fn cancel(&mut self, fx: &mut Vec<Effect>, then: Phase) {
        match &self.phase {
            Phase::Listening(d, _) | Phase::Transcribing(d, _) => {
                fx.push(Effect::CancelCapture { session: d.session });
            }
            Phase::Inserting { .. } => return, // a paste cannot be taken back halfway
            _ => {}
        }
        self.phase = then;
    }

    fn key(&mut self, key: KeyEvent, now: Instant, fx: &mut Vec<Effect>) {
        let mode = self.config.settings.dictation.shortcut_mode;
        match key {
            KeyEvent::TriggerDown => {
                if self.paused {
                    return;
                }
                if self.idle_or_resting() {
                    self.start(now, mode == ShortcutMode::TapToggle, fx);
                    return;
                }
                if let Phase::Listening(_, l) = &mut self.phase {
                    match l.gesture {
                        Gesture::AwaitingSecondTap { .. } => {
                            l.gesture = Gesture::Locked { since: now };
                        }
                        Gesture::Locked { .. } => self.stop(fx),
                        Gesture::Held { .. } => {}
                    }
                }
            }
            KeyEvent::TriggerUp => {
                let Phase::Listening(_, l) = &mut self.phase else {
                    return;
                };
                let Gesture::Held { pressed } = l.gesture else {
                    return;
                };
                if now.saturating_duration_since(pressed) >= TAP {
                    self.stop(fx);
                } else if mode == ShortcutMode::HoldAndLock {
                    l.gesture = Gesture::AwaitingSecondTap {
                        until: now + DOUBLE_TAP,
                    };
                } else {
                    self.cancel(fx, Phase::Rest(State::Failed(Failure::NothingHeard)));
                }
            }
            KeyEvent::Escape => {
                if matches!(
                    self.phase,
                    Phase::Listening(..) | Phase::Transcribing(..) | Phase::Review(_)
                ) {
                    self.cancel(fx, Phase::Idle);
                }
            }
            KeyEvent::Chord => {
                if let Phase::Listening(_, l) = &self.phase {
                    if matches!(l.gesture, Gesture::Held { .. }) {
                        self.cancel(fx, Phase::Idle);
                    }
                }
            }
        }
    }

    fn command(&mut self, command: Command, now: Instant, fx: &mut Vec<Effect>) {
        match command {
            Command::Start => {
                if self.idle_or_resting() {
                    self.start(now, true, fx);
                }
            }
            Command::Stop => {
                if matches!(self.phase, Phase::Listening(..)) {
                    self.stop(fx);
                }
            }
            Command::Toggle => {
                if matches!(self.phase, Phase::Listening(..)) {
                    self.stop(fx);
                } else if self.idle_or_resting() {
                    self.start(now, true, fx);
                }
            }
            Command::Cancel => self.cancel(fx, Phase::Idle),
            Command::Dismiss => {
                if matches!(self.phase, Phase::Rest(_)) {
                    self.phase = Phase::Idle;
                }
            }
            Command::SetPaused(paused) => {
                if paused != self.paused {
                    self.paused = paused;
                    fx.push(Effect::SetPaused(paused));
                    if paused && matches!(self.phase, Phase::Listening(..)) {
                        self.cancel(fx, Phase::Idle);
                    }
                }
            }
            Command::ApproveReview(text) => self.review_done(text, false, fx),
            Command::CopyReview(text) => self.review_done(text, true, fx),
            Command::RetryInsert => {
                if let Phase::Rest(State::Failed(Failure::NotInserted { text, .. })) = &self.phase {
                    let text = text.clone();
                    self.paste_elsewhere(text, fx);
                }
            }
            Command::CopyKept => {
                if let Phase::Rest(State::Failed(Failure::NotInserted { text, .. })) = &self.phase {
                    let text = text.clone();
                    self.session += 1;
                    fx.push(Effect::CopyText {
                        session: self.session,
                        text: text.clone(),
                    });
                    // Answered with `Inserted`: "Copied", or the same failure again with the
                    // text still kept.
                    self.phase = Phase::Inserting {
                        session: self.session,
                        origin: Origin::Paste,
                        text,
                        app: String::new(),
                        config: Arc::clone(&self.config),
                        target: None,
                    };
                }
            }
            Command::PasteText(text) => {
                if self.idle_or_resting() && !text.trim().is_empty() {
                    self.paste_elsewhere(text, fx);
                }
            }
        }
    }

    fn timers(&mut self, now: Instant, fx: &mut Vec<Effect>) {
        let Some(deadline) = self.deadline() else {
            return;
        };
        if now < deadline {
            return;
        }
        let Phase::Listening(_, l) = &self.phase else {
            return;
        };
        if matches!(l.gesture, Gesture::AwaitingSecondTap { until } if now >= until) {
            // A single tap: nothing to transcribe.
            self.cancel(fx, Phase::Rest(State::Failed(Failure::NothingHeard)));
        } else {
            // Silence in a locked session (R14) or the session time limit.
            self.stop(fx);
        }
    }

    /// Once the words and the target are both known, format and go to review or insertion.
    fn try_format(&mut self, fx: &mut Vec<Effect>) {
        let Phase::Transcribing(d, Some(result)) = &self.phase else {
            return;
        };
        if d.target.is_none() {
            return;
        }
        let d = d.clone();
        let heard = match result {
            Err(problem) => {
                let failure = match problem.code {
                    "no_speech" => Failure::NothingHeard,
                    "microphone_lost"
                    | "microphone_unavailable"
                    | "microphone_missing"
                    | "microphone_blocked" => Failure::Microphone(problem.clone()),
                    _ => Failure::Recognition(problem.clone()),
                };
                self.phase = Phase::Rest(State::Failed(failure));
                return;
            }
            Ok(heard) => heard.clone(),
        };
        let Some(target) = d.target.clone() else {
            return;
        };
        let settings = &d.config.settings;
        let mut options = settings
            .formatting
            .options_for(Some(&target.process), &settings.speech.language);
        if settings.formatting.rule_for(&target.process).is_none() && target.is_search() {
            options.category = Category::Search;
        }
        let input = FormatInput {
            text: &heard.with_pauses,
            selected_text: target.selected_text.as_deref(),
            preceding_text: target.preceding_text.as_deref(),
            workspace_files: &target.workspace_files,
        };
        let formatted = wren_formatter::format(&input, &options, &d.config.vocabulary);
        let review = settings.dictation.review_before_insert;
        let copy_only = settings.dictation.insert_mode == InsertMode::CopyOnly;
        if heard.raw.trim().is_empty()
            || formatted.kind == OutputKind::Empty
            || formatted.text.trim().is_empty()
        {
            self.phase = Phase::Rest(State::Failed(Failure::NothingHeard));
            return;
        }
        let ready = Box::new(Ready {
            dictation: d,
            heard,
            formatted,
            category: options.category,
        });
        if review {
            self.phase = Phase::Review(ready);
        } else {
            let text = ready.formatted.text.clone();
            self.begin_insert(ready, text, copy_only, fx);
        }
    }

    fn review_done(&mut self, text: String, copy: bool, fx: &mut Vec<Effect>) {
        let Phase::Review(ready) = &self.phase else {
            return;
        };
        if text.trim().is_empty() {
            self.phase = Phase::Idle;
            return;
        }
        let ready = ready.clone();
        let copy_only =
            copy || ready.dictation.config.settings.dictation.insert_mode == InsertMode::CopyOnly;
        self.begin_insert(ready, text, copy_only, fx);
    }

    fn begin_insert(
        &mut self,
        ready: Box<Ready>,
        text: String,
        copy_only: bool,
        fx: &mut Vec<Effect>,
    ) {
        let d = &ready.dictation;
        let Some(target) = d.target.clone() else {
            return;
        };
        fx.push(Effect::Insert {
            session: d.session,
            target: target.clone(),
            text: text.clone(),
            options: InsertOptions {
                copy_only,
                restore_clipboard: d.config.settings.dictation.restore_clipboard,
            },
        });
        self.phase = Phase::Inserting {
            session: d.session,
            app: app_name(d),
            config: Arc::clone(&d.config),
            target: Some(target),
            origin: Origin::Dictation(ready),
            text,
        };
    }

    fn paste_elsewhere(&mut self, text: String, fx: &mut Vec<Effect>) {
        self.session += 1;
        let config = Arc::clone(&self.config);
        fx.push(Effect::PasteElsewhere {
            session: self.session,
            text: text.clone(),
            options: InsertOptions {
                copy_only: false,
                restore_clipboard: config.settings.dictation.restore_clipboard,
            },
        });
        self.phase = Phase::Inserting {
            session: self.session,
            origin: Origin::Paste,
            text,
            app: String::new(),
            config,
            target: None,
        };
    }

    fn inserted(
        &mut self,
        session: u64,
        app: Option<String>,
        result: Result<Delivery, (Problem, bool)>,
        fx: &mut Vec<Effect>,
    ) {
        let Phase::Inserting {
            session: current,
            origin,
            text,
            app: captured_app,
            config,
            target,
        } = &self.phase
        else {
            return;
        };
        if *current != session {
            return;
        }
        let app = app.unwrap_or_else(|| captured_app.clone());
        let settings = &config.settings;
        let mut saved = false;
        if let Origin::Dictation(ready) = origin {
            if settings.privacy.keep_history {
                let outcome = match &result {
                    Ok(Delivery::Copied) => Outcome::Copied,
                    Ok(_) => Outcome::Inserted,
                    Err(_) => Outcome::NotInserted,
                };
                fx.push(Effect::Save {
                    session,
                    entry: entry(ready, text, &app, outcome),
                    audio: ready.heard.audio.clone(),
                });
                // Confirmed by `Saved`; until then the failure state does not claim it.
                saved = false;
            }
        }
        let next = match result {
            Ok(delivery) => {
                let learn = settings.formatting.learn_from_corrections
                    && settings.formatting.use_context
                    && matches!(delivery, Delivery::Pasted | Delivery::Typed);
                if let (true, Some(target)) = (learn, target) {
                    fx.push(Effect::WatchCorrections {
                        target: target.clone(),
                        text: text.clone(),
                    });
                }
                State::Inserted {
                    delivery,
                    app,
                    words: text.split_whitespace().count(),
                }
            }
            Err((problem, on_clipboard)) => State::Failed(Failure::NotInserted {
                problem,
                text: text.clone(),
                app,
                on_clipboard,
                saved,
            }),
        };
        self.phase = Phase::Rest(next);
    }

    fn publish(&mut self, fx: &mut Vec<Effect>) {
        let status = self.status();
        let escape = matches!(
            status.state,
            State::Listening { .. } | State::Transcribing | State::Review { .. }
        );
        if escape != self.escape {
            self.escape = escape;
            fx.push(Effect::EscapeActive(escape));
        }
        if self.published.as_ref() != Some(&status) {
            self.published = Some(status.clone());
            fx.push(Effect::Publish(status));
        }
    }
}

/// The name to show for the dictation's app: the per-app rule's name, else the program's.
fn app_name(d: &Dictation) -> String {
    let Some(target) = &d.target else {
        return String::new();
    };
    d.config
        .settings
        .formatting
        .rule_for(&target.process)
        .map(|rule| rule.name.clone())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| target.app_name.clone())
}

fn entry(ready: &Ready, text: &str, app: &str, outcome: Outcome) -> NewEntry {
    let settings = &ready.dictation.config.settings;
    NewEntry {
        created_at_ms: 0,
        raw_text: ready.heard.raw.clone(),
        text: text.to_owned(),
        app_name: app.to_owned(),
        app_process: ready
            .dictation
            .target
            .as_ref()
            .map(|t| t.process.clone())
            .unwrap_or_default(),
        category: ready.category,
        polish: settings.formatting.polish,
        model: ready.heard.model.clone(),
        duration_ms: ready.heard.duration_ms,
        trace: ready.formatted.trace.clone(),
        outcome,
    }
}
