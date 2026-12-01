//! Every transition and failure of the dictation state machine, with explicit times.

use std::sync::Arc;
use std::time::{Duration, Instant};

use wren_audio::CaptureEnd;
use wren_core::{ShortcutKey, WrenError};
use wren_formatter::{Category, Replacement};
use wren_input::KeyEvent;
use wren_insert::{Delivery, Focus, InsertOptions, Target};
use wren_session::machine::{Effect, Input};
use wren_session::{
    Command, Failure, Heard, Machine, Problem, ShortcutHealth, State, DOUBLE_TAP, NO_SPEECH_STOP,
    TAP,
};
use wren_store::history::Outcome;
use wren_store::settings::{Config, InsertMode, ShortcutMode};

struct Bench {
    m: Machine,
    t0: Instant,
    now: u64,
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

impl Bench {
    fn new() -> Self {
        Self::with(|_| {})
    }

    fn with(change: impl FnOnce(&mut Config)) -> Self {
        let mut config = Config::default();
        change(&mut config);
        Self {
            m: Machine::new(Arc::new(config)),
            t0: Instant::now(),
            now: 0,
        }
    }

    /// Sends `input` at `at` ms after the start.
    fn at(&mut self, at: u64, input: Input) -> Vec<Effect> {
        self.now = at;
        self.m.handle(input, self.t0 + ms(at))
    }

    fn key(&mut self, at: u64, key: KeyEvent) -> Vec<Effect> {
        self.at(at, Input::Key(key))
    }

    fn command(&mut self, at: u64, command: Command) -> Vec<Effect> {
        self.at(at, Input::Command(command))
    }

    fn tick(&mut self, at: u64) -> Vec<Effect> {
        self.at(at, Input::Tick)
    }

    fn state(&self) -> State {
        self.m.status().state
    }

    fn deadline_ms(&self) -> Option<u64> {
        self.m
            .deadline()
            .map(|d| d.duration_since(self.t0).as_millis() as u64)
    }

    /// Hold the key from `down` to `up` and return the effects of the release.
    fn hold(&mut self, down: u64, up: u64) -> Vec<Effect> {
        self.key(down, KeyEvent::TriggerDown);
        self.key(up, KeyEvent::TriggerUp)
    }

    /// Answer the capture and recognition for session `session` with `text`.
    fn transcribed(&mut self, at: u64, session: u64, text: &str) -> Vec<Effect> {
        let mut fx = self.at(
            at,
            Input::TargetCaptured {
                session,
                target: notepad(),
            },
        );
        fx.extend(self.at(
            at,
            Input::Recognized {
                session,
                result: Ok(heard(text)),
            },
        ));
        fx
    }
}

fn notepad() -> Target {
    Target {
        window: 1,
        process_id: 2,
        process: "notepad.exe".into(),
        app_name: "Notepad".into(),
        focus: Some(Focus {
            window: 3,
            element: vec![42, 1],
            ..Focus::default()
        }),
        ..Target::default()
    }
}

fn heard(text: &str) -> Heard {
    Heard {
        raw: text.into(),
        with_pauses: text.into(),
        duration_ms: 1_500,
        audio: None,
        model: "fake".into(),
    }
}

fn problem(error: WrenError) -> Problem {
    Problem::from(&error)
}

fn insert_of(fx: &[Effect]) -> Option<(String, InsertOptions)> {
    fx.iter().find_map(|e| match e {
        Effect::Insert { text, options, .. } => Some((text.clone(), *options)),
        _ => None,
    })
}

fn saved_outcome(fx: &[Effect]) -> Option<Outcome> {
    fx.iter().find_map(|e| match e {
        Effect::Save { entry, .. } => Some(entry.outcome),
        _ => None,
    })
}

fn has(fx: &[Effect], wanted: impl Fn(&Effect) -> bool) -> bool {
    fx.iter().any(wanted)
}

fn stops(fx: &[Effect]) -> bool {
    has(fx, |e| matches!(e, Effect::StopCapture { .. }))
}

fn cancels(fx: &[Effect]) -> bool {
    has(fx, |e| matches!(e, Effect::CancelCapture { .. }))
}

// --- Starting --------------------------------------------------------------------------------

#[test]
fn starts_idle_and_publishes_once() {
    let mut b = Bench::new();
    assert_eq!(b.state(), State::Idle);
    let first = b.tick(0);
    assert!(has(&first, |e| matches!(e, Effect::Publish(_))));
    assert!(b.tick(10).is_empty(), "nothing changed, nothing published");
    assert_eq!(b.deadline_ms(), None, "idle needs no timer");
}

#[test]
fn key_down_captures_the_target_and_opens_the_microphone() {
    let mut b = Bench::with(|c| {
        c.settings.dictation.microphone = Some("mic-1".into());
        c.settings.dictation.max_session_seconds = 30;
    });
    let fx = b.key(0, KeyEvent::TriggerDown);
    assert_eq!(b.state(), State::Listening { locked: false });
    assert!(has(&fx, |e| matches!(
        e,
        Effect::CaptureTarget {
            session: 1,
            read_context: true
        }
    )));
    assert!(has(&fx, |e| matches!(
        e,
        Effect::StartCapture { session: 1, microphone: Some(m), max, cue: true }
            if m == "mic-1" && *max == Duration::from_secs(30)
    )));
    assert!(has(&fx, |e| *e == Effect::EscapeActive(true)));
    assert_eq!(b.deadline_ms(), Some(30_000), "the session limit is armed");
}

#[test]
fn context_and_cues_follow_settings() {
    let mut b = Bench::with(|c| {
        c.settings.formatting.use_context = false;
        c.settings.dictation.sound_cues = false;
    });
    let fx = b.key(0, KeyEvent::TriggerDown);
    assert!(has(&fx, |e| matches!(
        e,
        Effect::CaptureTarget {
            read_context: false,
            ..
        }
    )));
    assert!(has(&fx, |e| matches!(
        e,
        Effect::StartCapture { cue: false, .. }
    )));
    let fx = b.key(1_000, KeyEvent::TriggerUp);
    assert!(has(&fx, |e| matches!(
        e,
        Effect::StopCapture { cue: false, .. }
    )));
}

// --- Hold -------------------------------------------------------------------------------------

#[test]
fn hold_release_transcribe_insert_save() {
    let mut b = Bench::new();
    let fx = b.hold(0, 1_200);
    assert!(stops(&fx));
    assert_eq!(b.state(), State::Transcribing);
    let fx = b.transcribed(1_500, 1, "hello world");
    let (text, options) = insert_of(&fx).expect("insert");
    assert_eq!(text, "Hello world.");
    assert_eq!(
        options,
        InsertOptions {
            copy_only: false,
            restore_clipboard: true
        }
    );
    assert_eq!(b.state(), State::Inserting);
    assert!(has(&fx, |e| *e == Effect::EscapeActive(false)));

    let fx = b.at(
        1_600,
        Input::Inserted {
            session: 1,
            app: None,
            result: Ok(Delivery::Pasted),
        },
    );
    assert_eq!(saved_outcome(&fx), Some(Outcome::Inserted));
    assert!(has(
        &fx,
        |e| matches!(e, Effect::WatchCorrections { text, .. } if text == "Hello world.")
    ));
    assert_eq!(
        b.state(),
        State::Inserted {
            delivery: Delivery::Pasted,
            app: "Notepad".into(),
            words: 2
        }
    );
}

#[test]
fn the_saved_entry_describes_the_dictation() {
    let mut b = Bench::new();
    b.hold(0, 1_000);
    b.transcribed(1_100, 1, "hello world");
    let fx = b.at(
        1_200,
        Input::Inserted {
            session: 1,
            app: None,
            result: Ok(Delivery::Pasted),
        },
    );
    let Some(Effect::Save { entry, audio, .. }) =
        fx.iter().find(|e| matches!(e, Effect::Save { .. }))
    else {
        panic!("no save in {fx:?}");
    };
    assert_eq!(entry.raw_text, "hello world");
    assert_eq!(entry.text, "Hello world.");
    assert_eq!(entry.app_process, "notepad.exe");
    assert_eq!(entry.app_name, "Notepad");
    assert_eq!(entry.model, "fake");
    assert_eq!(entry.duration_ms, 1_500);
    assert!(audio.is_none());
}

#[test]
fn a_tap_in_hold_mode_is_nothing_heard() {
    let mut b = Bench::with(|c| c.settings.dictation.shortcut_mode = ShortcutMode::Hold);
    let fx = b.hold(0, TAP.as_millis() as u64 - 1);
    assert!(cancels(&fx));
    assert_eq!(b.state(), State::Failed(Failure::NothingHeard));
    assert!(has(&fx, |e| *e == Effect::EscapeActive(false)));
}

#[test]
fn hold_mode_never_locks() {
    let mut b = Bench::with(|c| c.settings.dictation.shortcut_mode = ShortcutMode::Hold);
    b.hold(0, 100);
    b.key(200, KeyEvent::TriggerDown);
    assert_eq!(b.state(), State::Listening { locked: false });
}

// --- Hold and lock ------------------------------------------------------------------------------

#[test]
fn double_tap_locks_and_a_further_press_finishes() {
    let mut b = Bench::new();
    b.hold(0, 120);
    assert_eq!(b.state(), State::Listening { locked: false });
    assert_eq!(b.deadline_ms(), Some(120 + DOUBLE_TAP.as_millis() as u64));
    b.key(300, KeyEvent::TriggerDown);
    assert_eq!(b.state(), State::Listening { locked: true });
    // Releasing the second tap changes nothing.
    assert!(!stops(&b.key(380, KeyEvent::TriggerUp)));
    assert_eq!(b.state(), State::Listening { locked: true });
    let fx = b.key(5_000, KeyEvent::TriggerDown);
    assert!(stops(&fx));
    assert_eq!(b.state(), State::Transcribing);
    // Its release, arriving while transcribing, is ignored.
    assert!(b.key(5_100, KeyEvent::TriggerUp).is_empty());
}

#[test]
fn a_single_tap_times_out_as_nothing_heard() {
    let mut b = Bench::new();
    b.hold(0, 100);
    assert!(b.tick(100 + DOUBLE_TAP.as_millis() as u64 - 1).is_empty());
    let fx = b.tick(100 + DOUBLE_TAP.as_millis() as u64);
    assert!(cancels(&fx));
    assert_eq!(b.state(), State::Failed(Failure::NothingHeard));
}

#[test]
fn tap_locked_sessions_stop_after_silence() {
    // Finding R14: the legacy app decided auto-stop when recording started, before the tap
    // made the session locked, so tap-locked sessions ran to the time limit.
    let mut b = Bench::with(|c| c.settings.dictation.silence_stop_ms = Some(2_000));
    b.hold(0, 100);
    b.key(250, KeyEvent::TriggerDown); // locked at 250
    b.at(
        1_000,
        Input::Level {
            session: 1,
            meter: 0.8,
        },
    );
    b.at(
        1_500,
        Input::Level {
            session: 1,
            meter: 0.7,
        },
    );
    b.at(
        1_600,
        Input::Level {
            session: 1,
            meter: 0.1,
        },
    );
    assert_eq!(
        b.deadline_ms(),
        Some(3_500),
        "two seconds after the last voice"
    );
    assert!(!stops(&b.tick(3_499)));
    let fx = b.tick(3_500);
    assert!(stops(&fx));
    assert_eq!(b.state(), State::Transcribing);
}

#[test]
fn quiet_noise_does_not_count_as_voice() {
    let mut b = Bench::with(|c| c.settings.dictation.silence_stop_ms = Some(1_000));
    b.command(0, Command::Start);
    b.at(
        500,
        Input::Level {
            session: 1,
            meter: 0.2,
        },
    );
    assert_eq!(
        b.deadline_ms(),
        Some(NO_SPEECH_STOP.as_millis() as u64),
        "with no voice yet, the no-speech allowance applies"
    );
}

#[test]
fn a_locked_session_where_nothing_is_said_stops() {
    let mut b = Bench::new();
    b.command(0, Command::Start);
    let stop_at = NO_SPEECH_STOP.as_millis() as u64;
    assert!(!stops(&b.tick(stop_at - 1)));
    assert!(stops(&b.tick(stop_at)));
}

#[test]
fn silence_stop_can_be_turned_off() {
    let mut b = Bench::with(|c| {
        c.settings.dictation.silence_stop_ms = None;
        c.settings.dictation.max_session_seconds = 60;
    });
    b.command(0, Command::Start);
    assert_eq!(b.deadline_ms(), Some(60_000), "only the session limit");
}

#[test]
fn held_sessions_never_stop_on_silence() {
    let mut b = Bench::with(|c| c.settings.dictation.silence_stop_ms = Some(200));
    b.key(0, KeyEvent::TriggerDown);
    assert!(!stops(&b.tick(5_000)));
    assert_eq!(b.state(), State::Listening { locked: false });
}

// --- Tap to toggle ------------------------------------------------------------------------------

#[test]
fn tap_toggle_starts_locked_and_the_next_press_stops() {
    let mut b = Bench::with(|c| c.settings.dictation.shortcut_mode = ShortcutMode::TapToggle);
    b.key(0, KeyEvent::TriggerDown);
    assert_eq!(b.state(), State::Listening { locked: true });
    b.key(80, KeyEvent::TriggerUp);
    assert_eq!(b.state(), State::Listening { locked: true });
    assert!(stops(&b.key(3_000, KeyEvent::TriggerDown)));
}

// --- Limits and the microphone ----------------------------------------------------------------

#[test]
fn the_session_time_limit_stops_and_transcribes() {
    let mut b = Bench::with(|c| c.settings.dictation.max_session_seconds = 10);
    b.key(0, KeyEvent::TriggerDown);
    assert!(!stops(&b.tick(9_999)));
    assert!(stops(&b.tick(10_000)));
}

#[test]
fn capture_ending_by_itself_transcribes_what_was_heard() {
    for end in [
        CaptureEnd::TimeLimit,
        CaptureEnd::DeviceLost,
        CaptureEnd::Failed,
    ] {
        let mut b = Bench::new();
        b.key(0, KeyEvent::TriggerDown);
        let fx = b.at(2_000, Input::CaptureEnded { session: 1, end });
        assert!(stops(&fx), "{end:?}");
        assert_eq!(b.state(), State::Transcribing);
    }
}

#[test]
fn no_microphone_is_a_microphone_failure() {
    let mut b = Bench::new();
    b.key(0, KeyEvent::TriggerDown);
    let p = problem(WrenError::MicrophoneBlocked);
    let fx = b.at(
        50,
        Input::CaptureFailed {
            session: 1,
            problem: p.clone(),
        },
    );
    assert_eq!(b.state(), State::Failed(Failure::Microphone(p)));
    assert!(has(&fx, |e| *e == Effect::EscapeActive(false)));
}

#[test]
fn a_microphone_lost_before_any_audio_is_a_microphone_failure() {
    let mut b = Bench::new();
    b.hold(0, 1_000);
    b.at(
        1_000,
        Input::TargetCaptured {
            session: 1,
            target: notepad(),
        },
    );
    let p = problem(WrenError::MicrophoneLost);
    b.at(
        1_100,
        Input::Recognized {
            session: 1,
            result: Err(p.clone()),
        },
    );
    assert_eq!(b.state(), State::Failed(Failure::Microphone(p)));
}

// --- Recognition --------------------------------------------------------------------------------

#[test]
fn silence_or_fillers_only_is_nothing_heard() {
    for text in ["", "   ", "um uh"] {
        let mut b = Bench::new();
        b.hold(0, 1_000);
        let fx = b.transcribed(1_100, 1, text);
        assert!(insert_of(&fx).is_none(), "{text:?}");
        assert_eq!(b.state(), State::Failed(Failure::NothingHeard), "{text:?}");
    }
}

#[test]
fn engine_failure_is_reported() {
    let mut b = Bench::new();
    b.hold(0, 1_000);
    b.at(
        1_000,
        Input::TargetCaptured {
            session: 1,
            target: notepad(),
        },
    );
    let p = problem(WrenError::EngineFailed {
        reason: "onnx".into(),
    });
    b.at(
        1_100,
        Input::Recognized {
            session: 1,
            result: Err(p.clone()),
        },
    );
    assert_eq!(b.state(), State::Failed(Failure::Recognition(p)));
}

#[test]
fn the_target_arriving_after_the_words_still_inserts() {
    let mut b = Bench::new();
    b.hold(0, 1_000);
    let fx = b.at(
        1_100,
        Input::Recognized {
            session: 1,
            result: Ok(heard("hello")),
        },
    );
    assert!(insert_of(&fx).is_none());
    assert_eq!(b.state(), State::Transcribing);
    let fx = b.at(
        1_300,
        Input::TargetCaptured {
            session: 1,
            target: notepad(),
        },
    );
    assert_eq!(insert_of(&fx).map(|(t, _)| t), Some("Hello.".into()));
}

#[test]
fn formatting_uses_the_target_app_rules_and_window_files() {
    // Slack's default rule drops the closing full stop.
    let mut b = Bench::new();
    b.hold(0, 1_000);
    b.at(
        1_000,
        Input::TargetCaptured {
            session: 1,
            target: Target {
                process: "slack.exe".into(),
                app_name: "Slack".into(),
                ..notepad()
            },
        },
    );
    let fx = b.at(
        1_100,
        Input::Recognized {
            session: 1,
            result: Ok(heard("see you soon")),
        },
    );
    assert_eq!(insert_of(&fx).map(|(t, _)| t), Some("See you soon".into()));

    // In a terminal, developer terms apply and spoken file names match the window's files
    // (finding R20).
    let mut b = Bench::new();
    b.hold(0, 1_000);
    b.at(
        1_000,
        Input::TargetCaptured {
            session: 1,
            target: Target {
                process: "Code.exe".into(),
                workspace_files: vec!["main.rs".into()],
                ..notepad()
            },
        },
    );
    let fx = b.at(
        1_100,
        Input::Recognized {
            session: 1,
            result: Ok(heard("open main dot rs")),
        },
    );
    let text = insert_of(&fx).map(|(t, _)| t).expect("insert");
    assert!(text.contains("main.rs"), "{text}");
}

#[test]
fn a_search_box_without_a_rule_is_formatted_as_search() {
    let mut b = Bench::new();
    b.hold(0, 1_000);
    let mut target = notepad();
    target.process = "msedge.exe".into();
    target.focus.as_mut().expect("focus").is_search = true;
    b.at(1_000, Input::TargetCaptured { session: 1, target });
    b.at(
        1_100,
        Input::Recognized {
            session: 1,
            result: Ok(heard("hello")),
        },
    );
    let fx = b.at(
        1_200,
        Input::Inserted {
            session: 1,
            app: None,
            result: Ok(Delivery::Pasted),
        },
    );
    let category = fx.iter().find_map(|e| match e {
        Effect::Save { entry, .. } => Some(entry.category),
        _ => None,
    });
    assert_eq!(category, Some(Category::Search));
}

#[test]
fn settings_changed_mid_dictation_do_not_change_it() {
    let mut b = Bench::new();
    b.key(0, KeyEvent::TriggerDown);
    let mut changed = Config::default();
    changed
        .vocabulary
        .replacements
        .push(Replacement::new("hello", "bye"));
    changed.settings.dictation.insert_mode = InsertMode::CopyOnly;
    b.at(500, Input::Settings(Arc::new(changed)));
    b.key(1_000, KeyEvent::TriggerUp);
    let fx = b.transcribed(1_100, 1, "hello");
    assert_eq!(
        insert_of(&fx),
        Some((
            "Hello.".into(),
            InsertOptions {
                copy_only: false,
                restore_clipboard: true
            }
        ))
    );
    // The next dictation uses them.
    b.at(
        1_200,
        Input::Inserted {
            session: 1,
            app: None,
            result: Ok(Delivery::Pasted),
        },
    );
    b.hold(2_000, 3_000);
    let fx = b.transcribed(3_100, 2, "hello");
    let (text, options) = insert_of(&fx).expect("insert");
    assert_eq!(text, "bye.", "replacements are literal, never recased (M1)");
    assert!(options.copy_only);
}

// --- Cancelling -------------------------------------------------------------------------------

#[test]
fn escape_cancels_listening_transcribing_and_review() {
    let mut b = Bench::new();
    b.key(0, KeyEvent::TriggerDown);
    let fx = b.key(500, KeyEvent::Escape);
    assert!(cancels(&fx));
    assert_eq!(b.state(), State::Idle);

    let mut b = Bench::new();
    b.hold(0, 1_000);
    assert!(cancels(&b.key(1_200, KeyEvent::Escape)));
    assert_eq!(b.state(), State::Idle);
    // The late result of the cancelled session is ignored.
    assert!(insert_of(&b.transcribed(1_500, 1, "hello")).is_none());
    assert_eq!(b.state(), State::Idle);

    let mut b = Bench::with(|c| c.settings.dictation.review_before_insert = true);
    b.hold(0, 1_000);
    b.transcribed(1_100, 1, "hello");
    assert!(matches!(b.state(), State::Review { .. }));
    b.key(1_500, KeyEvent::Escape);
    assert_eq!(b.state(), State::Idle);
}

#[test]
fn escape_does_not_interrupt_a_paste() {
    let mut b = Bench::new();
    b.hold(0, 1_000);
    b.transcribed(1_100, 1, "hello");
    assert!(b.key(1_150, KeyEvent::Escape).is_empty());
    assert_eq!(b.state(), State::Inserting);
}

#[test]
fn a_chord_drops_the_dictation_quietly() {
    let mut b = Bench::new();
    b.key(0, KeyEvent::TriggerDown);
    let fx = b.key(100, KeyEvent::Chord);
    assert!(cancels(&fx));
    assert_eq!(b.state(), State::Idle);
}

#[test]
fn cancel_and_stop_commands() {
    let mut b = Bench::new();
    b.command(0, Command::Start);
    assert_eq!(b.state(), State::Listening { locked: true });
    assert!(stops(&b.command(1_000, Command::Stop)));
    assert!(cancels(&b.command(1_100, Command::Cancel)));
    assert_eq!(b.state(), State::Idle);

    let mut b = Bench::new();
    b.command(0, Command::Toggle);
    assert_eq!(b.state(), State::Listening { locked: true });
    assert!(stops(&b.command(1_000, Command::Toggle)));
}

#[test]
fn presses_while_busy_are_ignored() {
    let mut b = Bench::new();
    b.hold(0, 1_000);
    assert!(b.key(1_100, KeyEvent::TriggerDown).is_empty());
    assert_eq!(b.state(), State::Transcribing);
    assert!(b.command(1_100, Command::Start).is_empty());
}

#[test]
fn a_new_press_after_a_result_starts_a_new_dictation() {
    let mut b = Bench::with(|c| c.settings.dictation.shortcut_mode = ShortcutMode::Hold);
    b.hold(0, 50);
    assert_eq!(b.state(), State::Failed(Failure::NothingHeard));
    let fx = b.key(1_000, KeyEvent::TriggerDown);
    assert!(has(&fx, |e| matches!(
        e,
        Effect::StartCapture { session: 2, .. }
    )));
    // Results for the first session no longer matter.
    b.at(
        1_100,
        Input::CaptureFailed {
            session: 1,
            problem: problem(WrenError::MicrophoneLost),
        },
    );
    assert_eq!(b.state(), State::Listening { locked: false });
}

#[test]
fn dismiss_clears_a_result() {
    let mut b = Bench::with(|c| c.settings.dictation.shortcut_mode = ShortcutMode::Hold);
    b.hold(0, 50);
    b.command(100, Command::Dismiss);
    assert_eq!(b.state(), State::Idle);
}

// --- Review --------------------------------------------------------------------------------------

#[test]
fn review_shows_the_text_and_inserts_the_edited_version() {
    let mut b = Bench::with(|c| c.settings.dictation.review_before_insert = true);
    b.hold(0, 1_000);
    let fx = b.transcribed(1_100, 1, "hello");
    assert!(insert_of(&fx).is_none());
    assert_eq!(
        b.state(),
        State::Review {
            text: "Hello.".into(),
            app: "Notepad".into()
        }
    );
    let fx = b.command(5_000, Command::ApproveReview("Hello there.".into()));
    assert_eq!(insert_of(&fx).map(|(t, _)| t), Some("Hello there.".into()));
}

#[test]
fn review_copy_and_empty_approval() {
    let mut b = Bench::with(|c| c.settings.dictation.review_before_insert = true);
    b.hold(0, 1_000);
    b.transcribed(1_100, 1, "hello");
    let fx = b.command(2_000, Command::CopyReview("Hello.".into()));
    assert!(insert_of(&fx).expect("insert").1.copy_only);
    let fx = b.at(
        2_100,
        Input::Inserted {
            session: 1,
            app: None,
            result: Ok(Delivery::Copied),
        },
    );
    assert_eq!(saved_outcome(&fx), Some(Outcome::Copied));

    let mut b = Bench::with(|c| c.settings.dictation.review_before_insert = true);
    b.hold(0, 1_000);
    b.transcribed(1_100, 1, "hello");
    b.command(2_000, Command::ApproveReview("   ".into()));
    assert_eq!(
        b.state(),
        State::Idle,
        "everything deleted: nothing to insert"
    );
}

// --- Insertion outcomes ---------------------------------------------------------------------

#[test]
fn copy_only_mode_copies_and_records_it() {
    let mut b = Bench::with(|c| c.settings.dictation.insert_mode = InsertMode::CopyOnly);
    b.hold(0, 1_000);
    let fx = b.transcribed(1_100, 1, "hello");
    assert!(insert_of(&fx).expect("insert").1.copy_only);
    let fx = b.at(
        1_200,
        Input::Inserted {
            session: 1,
            app: None,
            result: Ok(Delivery::Copied),
        },
    );
    assert_eq!(saved_outcome(&fx), Some(Outcome::Copied));
    assert!(
        !has(&fx, |e| matches!(e, Effect::WatchCorrections { .. })),
        "nothing was pasted to watch"
    );
}

#[test]
fn a_failed_insert_keeps_the_text_and_says_why() {
    let mut b = Bench::new();
    b.hold(0, 1_000);
    b.transcribed(1_100, 1, "hello");
    let p = problem(WrenError::TargetChanged);
    let fx = b.at(
        1_200,
        Input::Inserted {
            session: 1,
            app: None,
            result: Err((p.clone(), true)),
        },
    );
    assert_eq!(saved_outcome(&fx), Some(Outcome::NotInserted));
    let expected = |saved| {
        State::Failed(Failure::NotInserted {
            problem: p.clone(),
            text: "Hello.".into(),
            app: "Notepad".into(),
            on_clipboard: true,
            saved,
        })
    };
    assert_eq!(
        b.state(),
        expected(false),
        "not claimed as saved until confirmed"
    );
    b.at(
        1_300,
        Input::Saved {
            session: 1,
            ok: true,
        },
    );
    assert_eq!(b.state(), expected(true));
}

#[test]
fn every_refusal_reaches_the_state() {
    for error in [
        WrenError::NoTarget,
        WrenError::TargetChanged,
        WrenError::PasswordField,
        WrenError::TargetElevated,
        WrenError::TargetUnverified,
        WrenError::ClipboardBusy,
        WrenError::InputRejected { reason: "x".into() },
    ] {
        let mut b = Bench::new();
        b.hold(0, 1_000);
        b.transcribed(1_100, 1, "hello");
        let p = problem(error);
        b.at(
            1_200,
            Input::Inserted {
                session: 1,
                app: None,
                result: Err((p.clone(), false)),
            },
        );
        let State::Failed(Failure::NotInserted { problem, text, .. }) = b.state() else {
            panic!("{p:?} did not fail the insert");
        };
        assert_eq!(problem, p);
        assert_eq!(text, "Hello.");
    }
}

#[test]
fn history_off_saves_nothing() {
    let mut b = Bench::with(|c| c.settings.privacy.keep_history = false);
    b.hold(0, 1_000);
    b.transcribed(1_100, 1, "hello");
    let fx = b.at(
        1_200,
        Input::Inserted {
            session: 1,
            app: None,
            result: Ok(Delivery::Pasted),
        },
    );
    assert_eq!(saved_outcome(&fx), None);
}

#[test]
fn audio_is_kept_only_when_both_settings_allow() {
    let mut b = Bench::with(|c| c.settings.privacy.keep_audio = true);
    let fx = b.hold(0, 1_000);
    assert!(has(&fx, |e| matches!(
        e,
        Effect::StopCapture {
            keep_audio: true,
            ..
        }
    )));
    let mut b = Bench::with(|c| {
        c.settings.privacy.keep_audio = true;
        c.settings.privacy.keep_history = false;
    });
    let fx = b.hold(0, 1_000);
    assert!(has(&fx, |e| matches!(
        e,
        Effect::StopCapture {
            keep_audio: false,
            ..
        }
    )));
}

#[test]
fn corrections_are_watched_only_when_allowed() {
    let mut b = Bench::with(|c| c.settings.formatting.learn_from_corrections = false);
    b.hold(0, 1_000);
    b.transcribed(1_100, 1, "hello");
    let fx = b.at(
        1_200,
        Input::Inserted {
            session: 1,
            app: None,
            result: Ok(Delivery::Typed),
        },
    );
    assert!(!has(&fx, |e| matches!(e, Effect::WatchCorrections { .. })));
}

// --- Retry and paste from Wren ------------------------------------------------------------------

#[test]
fn retry_pastes_the_kept_text_into_the_current_app_without_saving_again() {
    let mut b = Bench::new();
    b.hold(0, 1_000);
    b.transcribed(1_100, 1, "hello");
    b.at(
        1_200,
        Input::Inserted {
            session: 1,
            app: None,
            result: Err((problem(WrenError::TargetChanged), true)),
        },
    );
    let fx = b.command(3_000, Command::RetryInsert);
    assert!(has(
        &fx,
        |e| matches!(e, Effect::PasteElsewhere { session: 2, text, .. } if text == "Hello.")
    ));
    let fx = b.at(
        3_200,
        Input::Inserted {
            session: 2,
            app: Some("Word".into()),
            result: Ok(Delivery::Pasted),
        },
    );
    assert_eq!(saved_outcome(&fx), None);
    assert_eq!(
        b.state(),
        State::Inserted {
            delivery: Delivery::Pasted,
            app: "Word".into(),
            words: 1
        }
    );
}

#[test]
fn kept_text_can_be_copied_when_it_was_not_put_on_the_clipboard() {
    // The clipboard was locked when the paste was refused, so the text is only on the
    // indicator: Copy puts it on the clipboard, and a second failure still keeps it.
    let mut b = Bench::new();
    b.hold(0, 1_000);
    b.transcribed(1_100, 1, "hello");
    b.at(
        1_200,
        Input::Inserted {
            session: 1,
            app: None,
            result: Err((problem(WrenError::ClipboardBusy), false)),
        },
    );
    let fx = b.command(3_000, Command::CopyKept);
    assert!(has(
        &fx,
        |e| matches!(e, Effect::CopyText { session: 2, text } if text == "Hello.")
    ));
    assert!(!has(&fx, |e| matches!(e, Effect::PasteElsewhere { .. })));
    // Still locked: the same failure, with the text kept.
    b.at(
        3_100,
        Input::Inserted {
            session: 2,
            app: None,
            result: Err((problem(WrenError::ClipboardBusy), false)),
        },
    );
    assert!(matches!(
        b.state(),
        State::Failed(Failure::NotInserted { text, on_clipboard: false, .. }) if text == "Hello."
    ));
    // The second try works; nothing is saved to history a second time.
    b.command(4_000, Command::CopyKept);
    let fx = b.at(
        4_100,
        Input::Inserted {
            session: 3,
            app: None,
            result: Ok(Delivery::Copied),
        },
    );
    assert_eq!(saved_outcome(&fx), None);
    assert!(matches!(
        b.state(),
        State::Inserted {
            delivery: Delivery::Copied,
            ..
        }
    ));
    // Copy does nothing when there is no kept text.
    let mut idle = Bench::new();
    assert!(!has(&idle.command(0, Command::CopyKept), |e| matches!(
        e,
        Effect::CopyText { .. }
    )));
}

#[test]
fn paste_from_history_goes_to_the_last_app() {
    // Finding R7.
    let mut b = Bench::new();
    let fx = b.command(0, Command::PasteText("From history.".into()));
    assert!(has(
        &fx,
        |e| matches!(e, Effect::PasteElsewhere { text, .. } if text == "From history.")
    ));
    assert_eq!(b.state(), State::Inserting);
    assert!(b.command(10, Command::PasteText("   ".into())).is_empty());
}

// --- Pause and shortcut health --------------------------------------------------------------

#[test]
fn pausing_passes_the_key_through_and_cancels_listening() {
    let mut b = Bench::new();
    b.key(0, KeyEvent::TriggerDown);
    let fx = b.command(100, Command::SetPaused(true));
    assert!(has(&fx, |e| *e == Effect::SetPaused(true)));
    assert!(cancels(&fx));
    assert!(b.m.status().paused);
    assert!(b
        .key(200, KeyEvent::TriggerDown)
        .iter()
        .all(|e| !matches!(e, Effect::StartCapture { .. })));
    assert_eq!(b.state(), State::Idle);
    // The tray can still start a dictation while the key is paused.
    assert!(has(&b.command(300, Command::Start), |e| matches!(
        e,
        Effect::StartCapture { .. }
    )));
    let fx = b.command(400, Command::SetPaused(false));
    assert!(has(&fx, |e| *e == Effect::SetPaused(false)));
}

#[test]
fn the_shortcut_health_and_key_are_part_of_the_status() {
    // Finding R1: a broken shortcut is shown, never silent.
    let mut b = Bench::with(|c| c.settings.dictation.shortcut_key = ShortcutKey::F23);
    assert_eq!(b.m.status().key, ShortcutKey::F23);
    let p = problem(WrenError::ShortcutUnavailable {
        reason: "hook".into(),
    });
    let fx = b.at(0, Input::Shortcut(ShortcutHealth::Unavailable(p.clone())));
    assert!(has(
        &fx,
        |e| matches!(e, Effect::Publish(s) if s.shortcut == ShortcutHealth::Unavailable(p.clone()))
    ));
}
