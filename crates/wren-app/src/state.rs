//! The app's shared state: settings, history, the dictation session and what is known about
//! each part's health. Every window reads it through the commands in `commands.rs`; changes
//! are announced with one event, `wren:changed`, and pages fetch what they need again.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};
use wren_core::DataDir;
use wren_insert::Inserter;
use wren_session::{Problem, SessionHandle, State, Status, Update, VOICE_LEVEL};
use wren_speech::SharedEngine;
use wren_store::settings::{Config, LoadNotice, SettingsFile, Theme};
use wren_store::{Limits, Store};

use crate::health::{self, Engine};
use crate::indicator::{Hud, Msg};

/// Something to tell the person once, with buttons, on Home and Settings.
#[derive(Debug, Clone, Serialize)]
pub struct Notice {
    pub id: String,
    pub message: String,
    /// `restore_backup`, `dismiss`: what the buttons do.
    pub actions: Vec<(&'static str, &'static str)>,
}

/// A spelling the person fixed by hand after inserting (`Update::Correction`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    pub heard: String,
    pub corrected: String,
    pub app: String,
}

pub struct App {
    pub handle: AppHandle,
    pub data: DataDir,
    pub settings_file: SettingsFile,
    config: Mutex<Config>,
    notices: Mutex<Vec<Notice>>,
    store: Mutex<Option<Arc<Mutex<Store>>>>,
    history: Mutex<health::History>,
    engine: Mutex<Engine>,
    shared_engine: Mutex<Option<SharedEngine>>,
    session: Mutex<Option<SessionHandle>>,
    status: Mutex<Option<Status>>,
    /// Signalled on every status update (the command pipe waits for commands to take effect).
    status_changed: Condvar,
    /// A file to transcribe, handed over by Explorer or a second start, until the page takes it.
    pending_file: Mutex<Option<PathBuf>>,
    /// The command pipe and the Explorer verb, for the health check.
    pub integration: Mutex<health::Integration>,
    insertion: Mutex<Option<Result<(), Problem>>>,
    inserter: Mutex<Option<Arc<dyn Inserter>>>,
    last_voice: Mutex<Option<Instant>>,
    suggestions: Mutex<Vec<Suggestion>>,
    /// The speech model in use when the app started; a different setting needs a restart.
    pub started_model: Option<String>,
    pub hud: Hud,
    pub smoke: Option<std::path::PathBuf>,
    pub jobs: crate::transcribe::Jobs,
}

/// Locks, recovering from a poisoned lock (a panic elsewhere must not take the app down).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl App {
    pub fn new(
        handle: AppHandle,
        data: DataDir,
        config: Config,
        notices: Vec<LoadNotice>,
        hud: Hud,
        smoke: Option<std::path::PathBuf>,
    ) -> Arc<Self> {
        let settings_file = SettingsFile::in_dir(data.root());
        let started_model = config.settings.speech.model.clone();
        let notices = notices
            .iter()
            .filter_map(|n| notice_for(n, &settings_file))
            .collect();
        Arc::new(Self {
            handle,
            data,
            settings_file,
            config: Mutex::new(config),
            notices: Mutex::new(notices),
            store: Mutex::new(None),
            history: Mutex::new(health::History::Off),
            engine: Mutex::new(if cfg!(feature = "dictation") {
                Engine::Loading
            } else {
                Engine::NotBuilt
            }),
            shared_engine: Mutex::new(None),
            session: Mutex::new(None),
            status: Mutex::new(None),
            status_changed: Condvar::new(),
            pending_file: Mutex::new(None),
            integration: Mutex::new(health::Integration::default()),
            insertion: Mutex::new(None),
            inserter: Mutex::new(None),
            last_voice: Mutex::new(None),
            suggestions: Mutex::new(Vec::new()),
            started_model,
            hud,
            smoke,
            jobs: crate::transcribe::Jobs::default(),
        })
    }

    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    /// Tells every window that `what` changed (`status`, `health`, `config`, `history`,
    /// `suggestions`, `notices`).
    pub fn changed(&self, what: &str) {
        let _ = self.handle.emit("wren:changed", what);
    }

    // --- History --------------------------------------------------------------------------

    /// Opens history (encrypted when the setting says so). Never fails the app: without
    /// history, dictation still works.
    pub fn open_store(&self) {
        let config = self.config();
        if !config.settings.privacy.keep_history {
            *lock(&self.history) = health::History::Off;
        }
        let protector = crate::dpapi::Dpapi;
        let encrypt = config.settings.privacy.encrypt;
        let opened = Store::open(
            self.data.root(),
            encrypt.then_some(&protector as &dyn wren_store::KeyProtector),
            Limits::default(),
        );
        match opened {
            Ok(store) => {
                if let Some(old) = store.recovered_from() {
                    lock(&self.notices).push(Notice {
                        id: "history_recovered".into(),
                        message: format!(
                            "Your history could not be read, so Wren started a new one. The old file was kept at {}.",
                            old.display()
                        ),
                        actions: vec![("dismiss", "OK")],
                    });
                }
                let encrypted = store.is_encrypted();
                *lock(&self.store) = Some(Arc::new(Mutex::new(store)));
                if config.settings.privacy.keep_history {
                    *lock(&self.history) = health::History::Ready { encrypted };
                }
            }
            Err(error) => {
                tracing::warn!(code = error.code(), %error, "history unavailable");
                *lock(&self.history) = health::History::Failed(Problem::from(&error));
            }
        }
        self.apply_retention();
    }

    pub fn store(&self) -> Option<Arc<Mutex<Store>>> {
        lock(&self.store).clone()
    }

    pub fn history_state(&self) -> health::History {
        lock(&self.history).clone()
    }

    /// Deletes recordings the retention policy no longer keeps.
    pub fn apply_retention(&self) {
        let Some(store) = self.store() else { return };
        let policy = self.config().settings.privacy.audio_retention;
        let result = lock(&store).apply_retention(policy, SystemTime::now());
        match result {
            Ok(0) => {}
            Ok(n) => {
                tracing::info!(deleted = n, "recordings removed by the retention policy");
                self.changed("history");
            }
            Err(error) => tracing::warn!(code = error.code(), "retention failed"),
        }
    }

    // --- Engine, session, insertion -------------------------------------------------------

    pub fn engine(&self) -> Engine {
        lock(&self.engine).clone()
    }

    pub fn set_engine(&self, engine: Engine, shared: Option<SharedEngine>) {
        *lock(&self.engine) = engine;
        *lock(&self.shared_engine) = shared;
        self.refresh_tray();
        self.changed("health");
    }

    pub fn shared_engine(&self) -> Option<SharedEngine> {
        lock(&self.shared_engine).clone()
    }

    /// Waits up to `timeout` while the speech model is loading. Blocks; call it off the UI
    /// thread.
    pub fn wait_for_engine(&self, timeout: Duration) {
        let give_up = Instant::now() + timeout;
        while matches!(self.engine(), Engine::Loading) && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn set_session(&self, session: SessionHandle) {
        *lock(&self.session) = Some(session);
    }

    pub fn session(&self) -> Option<SessionHandle> {
        lock(&self.session).clone()
    }

    pub fn set_insertion(&self, result: Result<(), Problem>, inserter: Option<Arc<dyn Inserter>>) {
        *lock(&self.insertion) = Some(result);
        *lock(&self.inserter) = inserter;
        self.changed("health");
    }

    pub fn inserter(&self) -> Option<Arc<dyn Inserter>> {
        lock(&self.inserter).clone()
    }

    pub fn status(&self) -> Option<Status> {
        lock(&self.status).clone()
    }

    /// Waits up to `timeout` for a status update that satisfies `done`, and returns the
    /// status then (or at the timeout). Only updates after the call count.
    pub fn wait_status(&self, timeout: Duration, done: impl Fn(&Status) -> bool) -> Option<Status> {
        let give_up = Instant::now() + timeout;
        let mut status = lock(&self.status);
        loop {
            let left = give_up.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return status.clone();
            }
            status = match self.status_changed.wait_timeout(status, left) {
                Ok((guard, _)) => guard,
                Err(poisoned) => poisoned.into_inner().0,
            };
            if status.as_ref().is_some_and(&done) {
                return status.clone();
            }
        }
    }

    // --- Files handed over by Explorer and the CLI ----------------------------------------

    /// Shows the window on the Transcribe page and has the page transcribe `path`.
    pub fn open_file(&self, path: PathBuf) {
        tracing::info!("file handed over for transcription");
        *lock(&self.pending_file) = Some(path);
        crate::tray::show_main(&self.handle, Some("transcribe"));
        // The page asks for it on this event, and once when it loads (it may not be
        // listening yet if the window was just created).
        let _ = self.handle.emit_to("main", "wren:open-file", ());
    }

    pub fn take_pending_file(&self) -> Option<PathBuf> {
        lock(&self.pending_file).take()
    }

    /// The observer for the session: the indicator gets every update; the app keeps the
    /// status for the tray and pages, notes when a voice was heard, and keeps correction
    /// offers.
    pub fn observer(self: &Arc<Self>) -> wren_session::Observer {
        let hud = self.hud.observer();
        let app = Arc::downgrade(self);
        Arc::new(move |update: Update| {
            if let Some(app) = app.upgrade() {
                app.session_update(&update);
            }
            hud(update);
        })
    }

    fn session_update(&self, update: &Update) {
        match update {
            Update::Status(status) => {
                let finished = matches!(status.state, State::Inserted { .. } | State::Failed(_));
                *lock(&self.status) = Some(status.clone());
                self.status_changed.notify_all();
                self.refresh_tray();
                self.changed("status");
                if finished {
                    // History gets the entry on the session's worker; pages re-read it.
                    self.changed("history");
                }
            }
            Update::Level(level) if *level >= VOICE_LEVEL => self.heard_voice(),
            Update::Correction {
                heard,
                corrected,
                app,
            } => {
                if !self.config().settings.formatting.learn_from_corrections {
                    return;
                }
                let mut list = lock(&self.suggestions);
                let s = Suggestion {
                    heard: heard.clone(),
                    corrected: corrected.clone(),
                    app: app.clone(),
                };
                if !list.contains(&s) {
                    list.insert(0, s);
                    list.truncate(5);
                }
                drop(list);
                self.changed("suggestions");
            }
            _ => {}
        }
    }

    pub fn heard_voice(&self) {
        *lock(&self.last_voice) = Some(Instant::now());
    }

    pub fn voice_seconds_ago(&self) -> Option<u64> {
        lock(&self.last_voice).map(|at| at.elapsed().as_secs())
    }

    pub fn suggestions(&self) -> Vec<Suggestion> {
        lock(&self.suggestions).clone()
    }

    pub fn drop_suggestion(&self, heard: &str, corrected: &str) {
        lock(&self.suggestions).retain(|s| !(s.heard == heard && s.corrected == corrected));
        self.changed("suggestions");
    }

    pub fn command(&self, command: wren_session::Command) -> Result<(), String> {
        match self.session() {
            Some(session) => {
                session.command(command);
                Ok(())
            }
            None => Err("Dictation is not running, so this cannot be done right now.".to_owned()),
        }
    }

    // --- Notices --------------------------------------------------------------------------

    pub fn notices(&self) -> Vec<Notice> {
        lock(&self.notices).clone()
    }

    /// Shows `notice`, replacing an earlier one with the same id.
    pub fn add_notice(&self, notice: Notice) {
        {
            let mut notices = lock(&self.notices);
            notices.retain(|n| n.id != notice.id);
            notices.push(notice);
        }
        self.changed("notices");
    }

    pub fn dismiss_notice(&self, id: &str) {
        lock(&self.notices).retain(|n| n.id != id);
        self.changed("notices");
    }

    pub fn restore_backup(&self) -> Result<(), String> {
        let loaded = self
            .settings_file
            .restore_backup()
            .map_err(|e| format!("{} {}", e.user_message(), e.next_step()))?;
        lock(&self.notices).retain(|n| n.id != "settings_damaged");
        self.install_config(loaded.config);
        self.changed("notices");
        Ok(())
    }

    // --- Settings -------------------------------------------------------------------------

    /// Applies `patch` (a partial settings tree, merged into the current one), checks and
    /// saves it, and carries the change to every part of the app. Returns the saved config.
    pub fn update_config(&self, patch: &Value) -> Result<Config, String> {
        let mut guard = lock(&self.config);
        let mut tree = serde_json::to_value(&*guard).map_err(|e| e.to_string())?;
        merge(&mut tree, patch);
        let mut next: Config =
            serde_json::from_value(tree).map_err(|e| format!("That value is not allowed: {e}"))?;
        next.normalize();
        if next == *guard {
            return Ok(next);
        }
        self.settings_file
            .save(&next)
            .map_err(|e| format!("{} {}", e.user_message(), e.next_step()))?;
        let before = std::mem::replace(&mut *guard, next.clone());
        drop(guard);
        self.apply(&before, &next);
        Ok(next)
    }

    /// Replaces the config wholesale (after restoring a backup) and applies it.
    fn install_config(&self, config: Config) {
        let before = std::mem::replace(&mut *lock(&self.config), config.clone());
        self.apply(&before, &config);
    }

    fn apply(&self, before: &Config, after: &Config) {
        let (b, a) = (&before.settings, &after.settings);
        if let Some(session) = self.session() {
            session.settings(after.clone());
        }
        if (b.dictation.indicator_position, b.dictation.indicator_size)
            != (a.dictation.indicator_position, a.dictation.indicator_size)
        {
            self.hud.send(Msg::Settings(
                a.dictation.indicator_position,
                a.dictation.indicator_size,
            ));
        }
        if b.general.theme != a.general.theme {
            apply_theme(&self.handle, a.general.theme);
        }
        if b.general.start_at_sign_in != a.general.start_at_sign_in {
            if let Err(error) = crate::startup::set(a.general.start_at_sign_in) {
                tracing::warn!(%error, "could not change start with Windows");
            }
        }
        if b.privacy.encrypt != a.privacy.encrypt {
            if let Some(store) = self.store() {
                let protector = crate::dpapi::Dpapi;
                let result = lock(&store).set_encryption(
                    a.privacy
                        .encrypt
                        .then_some(&protector as &dyn wren_store::KeyProtector),
                );
                match result {
                    Ok(left) => {
                        if left > 0 {
                            tracing::warn!(left, "some recordings could not be converted");
                        }
                        *lock(&self.history) = health::History::Ready {
                            encrypted: a.privacy.encrypt,
                        };
                    }
                    Err(error) => {
                        tracing::warn!(code = error.code(), %error, "could not change encryption")
                    }
                }
            }
        }
        if b.privacy.keep_history != a.privacy.keep_history {
            let mut history = lock(&self.history);
            *history = match (a.privacy.keep_history, self.store()) {
                (false, _) => health::History::Off,
                (true, Some(store)) => health::History::Ready {
                    encrypted: lock(&store).is_encrypted(),
                },
                (true, None) => history.clone(),
            };
        }
        if b.privacy.audio_retention != a.privacy.audio_retention {
            self.apply_retention();
        }
        self.changed("config");
        self.changed("health");
    }

    // --- Tray -----------------------------------------------------------------------------

    pub fn refresh_tray(&self) {
        let status = self.status();
        let engine = self.engine();
        crate::tray::update(&self.handle, status.as_ref(), &engine);
    }

    /// Every check, measured now.
    pub fn health(&self) -> Vec<health::Check> {
        let config = self.config();
        let listed = crate::mic::devices().map_err(|e| Problem::from(&e));
        let inputs = health::Inputs {
            status: self.status(),
            engine: self.engine(),
            microphones: health::Microphones {
                listed,
                chosen: config.settings.dictation.microphone.clone(),
                voice_seconds_ago: self.voice_seconds_ago(),
            },
            insertion: lock(&self.insertion).clone(),
            startup: crate::startup::read(),
            history: self.history_state(),
            language: config.settings.speech.language.clone(),
            integration: lock(&self.integration).clone(),
        };
        health::checks(&inputs, config.settings.dictation.shortcut_key)
    }
}

fn notice_for(notice: &LoadNotice, file: &SettingsFile) -> Option<Notice> {
    match notice {
        LoadNotice::Damaged { kept_at, backup_available } => Some(Notice {
            id: "settings_damaged".into(),
            message: format!(
                "Your settings file could not be read, so Wren is using default settings. The damaged file was kept at {}.",
                kept_at.display()
            ),
            actions: if *backup_available {
                vec![("restore_backup", "Restore the backup"), ("dismiss", "Keep defaults")]
            } else {
                vec![("dismiss", "OK")]
            },
        }),
        LoadNotice::Reset { fields } => Some(Notice {
            id: "settings_reset".into(),
            message: format!(
                "Some settings in {} were not valid and were set back to their defaults: {}.",
                file.path().display(),
                fields.join(", ")
            ),
            actions: vec![("dismiss", "OK")],
        }),
        // Values moved into range or old keys dropped need no attention; they are logged.
        LoadNotice::Adjusted { .. } | LoadNotice::Dropped { .. } => {
            tracing::info!(?notice, "settings adjusted on load");
            None
        }
    }
}

/// Sets every window's title bar to the theme (the pages follow the same setting).
pub fn apply_theme(app: &AppHandle, theme: Theme) {
    let tauri_theme = match theme {
        Theme::System => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    };
    for (label, window) in app.webview_windows() {
        if label != crate::indicator::LABEL {
            let _ = window.set_theme(tauri_theme);
        }
    }
}

/// Merges `patch` into `tree`: objects merge key by key, everything else is replaced.
pub fn merge(tree: &mut Value, patch: &Value) {
    match (tree, patch) {
        (Value::Object(tree), Value::Object(patch)) => {
            for (key, value) in patch {
                match tree.get_mut(key) {
                    Some(slot) => merge(slot, value),
                    None => {
                        tree.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (tree, patch) => *tree = patch.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merge_replaces_leaves_and_lists_and_keeps_siblings() {
        let mut tree = json!({"settings": {"dictation": {"sound_cues": true, "review_before_insert": false}, "speech": {"language": "en"}}, "vocabulary": {"terms": [{"text": "a"}]}});
        merge(
            &mut tree,
            &json!({"settings": {"dictation": {"sound_cues": false}}, "vocabulary": {"terms": []}}),
        );
        assert_eq!(tree["settings"]["dictation"]["sound_cues"], json!(false));
        assert_eq!(
            tree["settings"]["dictation"]["review_before_insert"],
            json!(false)
        );
        assert_eq!(tree["settings"]["speech"]["language"], json!("en"));
        assert_eq!(tree["vocabulary"]["terms"], json!([]));
    }

    #[test]
    fn a_merged_patch_still_has_to_be_valid_settings() {
        let mut tree = serde_json::to_value(Config::default()).expect("json");
        merge(
            &mut tree,
            &json!({"settings": {"dictation": {"shortcut_key": "caps_lock", "insert_mode": "copy_only"}}}),
        );
        let config: Config = serde_json::from_value(tree.clone()).expect("valid");
        assert_eq!(
            config.settings.dictation.shortcut_key,
            wren_core::ShortcutKey::CapsLock
        );

        merge(
            &mut tree,
            &json!({"settings": {"dictation": {"shortcut_key": "space_bar"}}}),
        );
        assert!(serde_json::from_value::<Config>(tree).is_err());
    }
}
