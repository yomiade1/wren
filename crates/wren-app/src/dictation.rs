//! Real dictation in `wren.exe` (feature `dictation`): keyboard hook, microphone, speech
//! engine, insertion and history, wired like `wren-dictate-tool` but reporting to the
//! recording indicator instead of a console.
//!
//! Behind a feature until M5/M7 bundle the speech engine's DLLs with the installer; without
//! them an installed `wren.exe` linked to the engine would not start.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use wren_audio::{Cue, CueGate};
use wren_core::{CancelToken, DataDir, WrenError};
use wren_input::windows::{HookEvent, KeyboardHook};
use wren_input::HookShared;
use wren_insert::windows::WindowsInserter;
use wren_session::{CuePlayer, Problem, Services, Session, ShortcutHealth};
use wren_speech::model::{find, locate};
use wren_speech::sherpa::{SherpaEngine, DEFAULT_THREADS};
use wren_speech::{share, SharedEngine};
use wren_store::settings::Config;
use wren_store::{Limits, Store};

use crate::indicator::{Hud, Msg};

/// Keeps the session and the hook alive for the life of the app.
pub struct Dictation {
    _session: Session,
    _hook: Option<KeyboardHook>,
}

struct WasapiCues;

impl CuePlayer for WasapiCues {
    fn play(&self, cue: Cue, gate: Option<CueGate>) {
        wren_audio::windows::play_cue(cue, gate);
    }
}

fn model_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
    {
        dirs.push(dir.join("models"));
    }
    // Development builds: the model fetched by scripts/fetch-deps.ps1.
    if cfg!(debug_assertions) {
        dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.deps/models"));
    }
    dirs
}

fn load_engine(config: &Config) -> Result<SharedEngine, WrenError> {
    let spec = find(config.settings.speech.model.as_deref());
    let model = locate(spec, &model_dirs(), &CancelToken::new())?;
    Ok(share(SherpaEngine::load(&model, DEFAULT_THREADS)?))
}

/// Loads the engine and starts the session, on a worker so the window is not held up. The
/// result is stored in `slot`.
pub fn start(data: &DataDir, config: Config, hud: Hud, slot: Arc<Mutex<Option<Dictation>>>) {
    let data_dir = data.root().to_path_buf();
    std::thread::spawn(move || {
        let engine = match load_engine(&config) {
            Ok(engine) => engine,
            Err(error) => {
                // M5 shows this in the app window and the tray.
                tracing::error!(code = error.code(), %error, "speech engine unavailable; dictation is off");
                return;
            }
        };
        let store = match Store::open(&data_dir, None, Limits::default()) {
            Ok(store) => Some(Arc::new(Mutex::new(store))),
            Err(error) => {
                tracing::warn!(
                    code = error.code(),
                    "history unavailable; dictation still works"
                );
                None
            }
        };
        let inserter = match WindowsInserter::start() {
            Ok(inserter) => Arc::new(inserter),
            Err(error) => {
                tracing::error!(code = error.code(), %error, "insertion unavailable; dictation is off");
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
                store,
                hook: Arc::clone(&hook_shared),
            },
            config,
            hud.observer(),
        );
        hud.send(Msg::Attach(session.handle()));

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
