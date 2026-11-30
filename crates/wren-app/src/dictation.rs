//! Real dictation in `wren.exe` (feature `dictation`): keyboard hook, microphone, speech
//! engine, insertion and history, wired like `wren-dictate-tool` but reporting to the
//! recording indicator instead of a console.
//!
//! The `dictation` feature (on by default) links the speech engine. The installer ships its
//! DLLs and the bundled model beside `wren.exe` (`tauri.conf.json`, `bundle.resources`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use wren_core::DataDir;
#[cfg(feature = "dictation")]
use {
    std::sync::mpsc,
    wren_audio::{Cue, CueGate},
    wren_core::{CancelToken, WrenError},
    wren_input::windows::{HookEvent, KeyboardHook},
    wren_input::HookShared,
    wren_insert::windows::WindowsInserter,
    wren_insert::Inserter,
    wren_session::{CuePlayer, Problem, Services, Session, ShortcutHealth},
    wren_speech::model::{find, locate},
    wren_speech::sherpa::{SherpaEngine, DEFAULT_THREADS},
    wren_speech::{share, SharedEngine},
    wren_store::settings::Config,
};

use crate::health::Engine;
#[cfg(feature = "dictation")]
use crate::indicator::Msg;
use crate::state::App;

/// Keeps the session and the hook alive for the life of the app.
pub struct Dictation {
    #[cfg(feature = "dictation")]
    _session: Session,
    #[cfg(feature = "dictation")]
    _hook: Option<KeyboardHook>,
}

#[cfg(feature = "dictation")]
struct WasapiCues;

#[cfg(feature = "dictation")]
impl CuePlayer for WasapiCues {
    fn play(&self, cue: Cue, gate: Option<CueGate>) {
        wren_audio::windows::play_cue(cue, gate);
    }
}

/// Where speech models are looked for: beside `wren.exe` (the bundled model), then in the
/// data folder (downloads), then, in development builds, `.deps\models`.
pub fn model_dirs(data: &DataDir) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
    {
        dirs.push(dir.join("models"));
    }
    dirs.push(data.root().join("models"));
    if cfg!(debug_assertions) {
        dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.deps/models"));
    }
    dirs
}

#[cfg(feature = "dictation")]
fn load_engine(config: &Config, data: &DataDir) -> Result<(SharedEngine, String), WrenError> {
    let spec = find(config.settings.speech.model.as_deref());
    let model = locate(spec, &model_dirs(data), &CancelToken::new())?;
    Ok((
        share(SherpaEngine::load(&model, DEFAULT_THREADS)?),
        spec.name.to_owned(),
    ))
}

/// Loads the engine and starts the session, on a worker so the window is not held up. The
/// result is stored in `slot`; progress and failures are reported to `app`.
#[cfg(feature = "dictation")]
pub fn start(app: Arc<App>, slot: Arc<Mutex<Option<Dictation>>>) {
    std::thread::spawn(move || {
        let config = app.config();
        let engine = match load_engine(&config, &app.data) {
            Ok((engine, name)) => {
                app.set_engine(Engine::Ready { model: name }, Some(engine.clone()));
                engine
            }
            Err(error) => {
                tracing::error!(code = error.code(), %error, "speech engine unavailable; dictation is off");
                app.set_engine(Engine::Failed(Problem::from(&error)), None);
                return;
            }
        };
        let inserter = match WindowsInserter::start() {
            Ok(inserter) => {
                let inserter = Arc::new(inserter);
                app.set_insertion(Ok(()), Some(Arc::clone(&inserter) as Arc<dyn Inserter>));
                inserter
            }
            Err(error) => {
                tracing::error!(code = error.code(), %error, "insertion unavailable; dictation is off");
                app.set_insertion(Err(Problem::from(&error)), None);
                return;
            }
        };
        let key = config.settings.dictation.shortcut_key;
        let hook_shared = Arc::new(HookShared::new(key));
        let session = Session::start(
            Services {
                microphone: Arc::new(wren_audio::windows::WasapiMicrophone),
                engine,
                inserter,
                cues: Arc::new(WasapiCues),
                store: app.store(),
                hook: Arc::clone(&hook_shared),
            },
            config,
            app.observer(),
        );
        app.hud.send(Msg::Attach(session.handle()));
        app.set_session(session.handle());

        let (hook_tx, hook_rx) = mpsc::channel();
        let hook = match KeyboardHook::start(Arc::clone(&hook_shared), hook_tx) {
            Ok(hook) => Some(hook),
            Err(error) => {
                session
                    .handle()
                    .shortcut(ShortcutHealth::Unavailable(Problem::from(&error)));
                None
            }
        };
        let keys = session.handle();
        std::thread::spawn(move || {
            for event in hook_rx {
                match event {
                    HookEvent::Key(key) => keys.key(key),
                    HookEvent::Reinstalled => {
                        tracing::warn!("keyboard hook was removed by Windows and put back");
                        keys.shortcut(ShortcutHealth::Working);
                    }
                    HookEvent::Failed { reason } => keys.shortcut(ShortcutHealth::Unavailable(
                        Problem::from(&WrenError::ShortcutUnavailable { reason }),
                    )),
                }
            }
        });
        tracing::info!(key = key.id(), "dictation ready");
        if let Ok(mut slot) = slot.lock() {
            *slot = Some(Dictation {
                _session: session,
                _hook: hook,
            });
        }
    });
}

/// Without the speech engine there is no session; the app says so.
#[cfg(not(feature = "dictation"))]
pub fn start(app: Arc<App>, _slot: Arc<Mutex<Option<Dictation>>>) {
    app.set_engine(Engine::NotBuilt, None);
}
