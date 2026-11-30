//! The session driver end to end on real threads, with the fake microphone, engine and
//! desktop and a real history database in a temporary folder.

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wren_audio::fake::{FakeMicrophone, FakeScript, FakeStartFailure};
use wren_audio::{CaptureOptions, DeviceInfo, EventSink, Microphone, Recording};
use wren_core::{ShortcutKey, WrenError};
use wren_input::{HookShared, KeyEvent};
use wren_insert::fake::FakeInserter;
use wren_insert::{Correction, Delivery, Focus, Target};
use wren_session::{Command, Failure, Services, Session, Silent, State, Update, TAP};
use wren_speech::fake::{speech, FakeEngine};
use wren_speech::share;
use wren_store::history::{Outcome, Query};
use wren_store::settings::Config;
use wren_store::{Limits, Store};

const WAIT: Duration = Duration::from_secs(10);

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

/// A microphone that takes a while to open.
struct SlowMicrophone(FakeMicrophone, Duration);

impl Microphone for SlowMicrophone {
    fn devices(&self) -> Result<Vec<DeviceInfo>, WrenError> {
        self.0.devices()
    }

    fn start(
        &self,
        options: CaptureOptions,
        events: EventSink,
    ) -> Result<Box<dyn Recording>, WrenError> {
        std::thread::sleep(self.1);
        self.0.start(options, events)
    }
}

struct Rig {
    session: Session,
    updates: Receiver<Update>,
    inserter: Arc<FakeInserter>,
    store: Arc<Mutex<Store>>,
    hook: Arc<HookShared>,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new(microphone: Arc<dyn Microphone>, engine: FakeEngine, config: Config) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Arc::new(Mutex::new(
            Store::open(dir.path(), None, Limits::default()).expect("store"),
        ));
        let inserter = Arc::new(FakeInserter::new(notepad()));
        let hook = Arc::new(HookShared::new(ShortcutKey::RightCtrl));
        let (tx, updates) = mpsc::channel();
        let tx = Mutex::new(tx);
        let session = Session::start(
            Services {
                microphone,
                engine: share(engine),
                inserter: Arc::clone(&inserter) as Arc<dyn wren_insert::Inserter>,
                cues: Arc::new(Silent),
                store: Some(Arc::clone(&store)),
                hook: Arc::clone(&hook),
            },
            config,
            Arc::new(move |u| {
                if let Ok(tx) = tx.lock() {
                    let _ = tx.send(u);
                }
            }),
        );
        Self {
            session,
            updates,
            inserter,
            store,
            hook,
            _dir: dir,
        }
    }

    fn speaking() -> Arc<dyn Microphone> {
        Arc::new(FakeMicrophone::new(FakeScript::speaking(speech(
            &[(31, 300), (45, 300)],
            200,
        ))))
    }

    /// Waits for an update matching `wanted`, returning it.
    fn wait(&self, what: &str, wanted: impl Fn(&Update) -> bool) -> Update {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.updates.recv_timeout(left) {
                Ok(update) if wanted(&update) => return update,
                Ok(_) => {}
                Err(_) => panic!("timed out waiting for {what}"),
            }
        }
    }

    fn wait_state(&self, what: &str, wanted: impl Fn(&State) -> bool) -> State {
        match self.wait(what, |u| matches!(u, Update::Status(s) if wanted(&s.state))) {
            Update::Status(s) => s.state,
            _ => unreachable!(),
        }
    }

    /// Holds the dictation key long enough to be a hold, with audio flowing.
    fn dictate(&self) {
        let handle = self.session.handle();
        handle.key(KeyEvent::TriggerDown);
        self.wait("a level reading", |u| matches!(u, Update::Level(_)));
        std::thread::sleep(TAP + Duration::from_millis(50));
        handle.key(KeyEvent::TriggerUp);
    }

    fn entries(&self) -> Vec<wren_store::Entry> {
        let store = self.store.lock().expect("store");
        store
            .history()
            .page(&Query::default())
            .expect("page")
            .entries
    }
}

#[test]
fn a_dictation_is_inserted_and_saved() {
    let rig = Rig::new(Rig::speaking(), FakeEngine::new(), Config::default());
    rig.wait_state("idle", |s| *s == State::Idle);
    rig.dictate();
    let state = rig.wait_state("inserted", |s| matches!(s, State::Inserted { .. }));
    assert_eq!(
        state,
        State::Inserted {
            delivery: Delivery::Pasted,
            app: "Notepad".into(),
            words: 2
        }
    );
    let delivered = rig.inserter.with(|d| d.delivered.clone());
    assert_eq!(delivered.len(), 1);
    assert!(delivered[0].0.contains("31"), "{delivered:?}");
    // Escape was Wren's while listening and handed back afterwards.
    assert!(!rig.hook.escape_active());

    // History is written on a worker; give it a moment.
    let deadline = Instant::now() + WAIT;
    while rig.entries().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let entries = rig.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].outcome, Outcome::Inserted);
    assert_eq!(entries[0].raw_text, "w31 w45");
    assert_eq!(entries[0].app_process, "notepad.exe");
    assert_eq!(entries[0].model, "fake");
    assert!(entries[0].duration_ms > 0);
}

#[test]
fn live_partials_arrive_while_listening() {
    let rig = Rig::new(Rig::speaking(), FakeEngine::new(), Config::default());
    rig.session.handle().command(Command::Start);
    let partial = rig.wait("a partial", |u| matches!(u, Update::Partial(_)));
    assert!(matches!(partial, Update::Partial(text) if text.contains("w31")));
    rig.session.handle().command(Command::Cancel);
    rig.wait_state("idle", |s| *s == State::Idle);
}

#[test]
fn a_blocked_microphone_is_reported() {
    let mut script = FakeScript::speaking(Vec::new());
    script.start_failure = Some(FakeStartFailure::Blocked);
    let rig = Rig::new(
        Arc::new(FakeMicrophone::new(script)),
        FakeEngine::new(),
        Config::default(),
    );
    rig.session.handle().key(KeyEvent::TriggerDown);
    let state = rig.wait_state("failure", |s| matches!(s, State::Failed(_)));
    let State::Failed(Failure::Microphone(problem)) = state else {
        panic!("{state:?}");
    };
    assert_eq!(problem.code, "microphone_blocked");
    assert!(rig.inserter.with(|d| d.delivered.is_empty()));
}

#[test]
fn focus_moving_away_keeps_the_text_on_the_clipboard_and_in_history() {
    let engine = FakeEngine {
        delay: Duration::from_millis(300),
        ..FakeEngine::new()
    };
    let rig = Rig::new(Rig::speaking(), engine, Config::default());
    rig.dictate();
    rig.wait_state("transcribing", |s| *s == State::Transcribing);
    // The person clicks into another field while Wren transcribes.
    rig.inserter
        .with(|d| d.focused.focus.as_mut().expect("focus").element = vec![42, 9]);
    let state = rig.wait_state("saved failure", |s| {
        matches!(s, State::Failed(Failure::NotInserted { saved: true, .. }))
    });
    let State::Failed(Failure::NotInserted {
        problem,
        text,
        on_clipboard,
        ..
    }) = state
    else {
        unreachable!()
    };
    assert_eq!(problem.code, "target_changed");
    assert!(on_clipboard);
    assert_eq!(
        rig.inserter.with(|d| d.clipboard.clone()),
        Some(text.clone())
    );
    assert_eq!(rig.entries()[0].outcome, Outcome::NotInserted);
    assert_eq!(rig.entries()[0].text, text);

    // "Try pasting again" after clicking back.
    rig.inserter.with(|d| d.last_app = Some(notepad()));
    rig.session.handle().command(Command::RetryInsert);
    rig.wait_state("inserted", |s| matches!(s, State::Inserted { .. }));
    assert_eq!(rig.entries().len(), 1, "a retry is not a second dictation");
}

#[test]
fn escape_while_transcribing_inserts_nothing() {
    let engine = FakeEngine {
        delay: Duration::from_millis(500),
        ..FakeEngine::new()
    };
    let rig = Rig::new(Rig::speaking(), engine, Config::default());
    rig.dictate();
    rig.wait_state("transcribing", |s| *s == State::Transcribing);
    assert!(
        rig.hook.escape_active(),
        "Esc belongs to Wren while transcribing"
    );
    rig.session.handle().key(KeyEvent::Escape);
    rig.wait_state("idle", |s| *s == State::Idle);
    std::thread::sleep(Duration::from_millis(700));
    assert!(rig.inserter.with(|d| d.delivered.is_empty()));
    assert!(rig.entries().is_empty());
}

#[test]
fn stop_before_the_microphone_has_opened_still_transcribes() {
    let microphone = Arc::new(SlowMicrophone(
        FakeMicrophone::new(FakeScript::speaking(speech(&[(31, 300)], 100))),
        Duration::from_millis(300),
    ));
    let rig = Rig::new(microphone, FakeEngine::new(), Config::default());
    let handle = rig.session.handle();
    handle.command(Command::Start);
    handle.command(Command::Stop);
    rig.wait_state("a result", |s| {
        matches!(s, State::Inserted { .. } | State::Failed(_))
    });
}

#[test]
fn cancel_while_the_microphone_opens_leaves_nothing_running() {
    let microphone = Arc::new(SlowMicrophone(
        FakeMicrophone::new(FakeScript::speaking(speech(&[(31, 300)], 100))),
        Duration::from_millis(300),
    ));
    let rig = Rig::new(microphone, FakeEngine::new(), Config::default());
    let handle = rig.session.handle();
    handle.command(Command::Start);
    handle.command(Command::Cancel);
    rig.wait_state("idle", |s| *s == State::Idle);
    std::thread::sleep(Duration::from_millis(500));
    // A later dictation works normally.
    rig.dictate();
    rig.wait_state("inserted", |s| matches!(s, State::Inserted { .. }));
}

#[test]
fn a_hand_correction_is_offered() {
    let rig = Rig::new(Rig::speaking(), FakeEngine::new(), Config::default());
    rig.inserter.with(|d| {
        d.correction = Some(Correction {
            heard: "superbase".into(),
            corrected: "Supabase".into(),
        })
    });
    rig.dictate();
    let update = rig.wait("a correction", |u| matches!(u, Update::Correction { .. }));
    assert_eq!(
        update,
        Update::Correction {
            heard: "superbase".into(),
            corrected: "Supabase".into(),
            app: "Notepad".into()
        }
    );
}

#[test]
fn settings_reach_the_keyboard_hook() {
    let rig = Rig::new(Rig::speaking(), FakeEngine::new(), Config::default());
    let mut config = Config::default();
    config.settings.dictation.shortcut_key = ShortcutKey::CapsLock;
    rig.session.handle().settings(config);
    rig.session.handle().command(Command::SetPaused(true));
    let status = rig.wait("paused", |u| matches!(u, Update::Status(s) if s.paused));
    assert!(matches!(status, Update::Status(s) if s.key == ShortcutKey::CapsLock));
    assert_eq!(rig.hook.key(), ShortcutKey::CapsLock);
    assert!(rig.hook.is_paused());
}
