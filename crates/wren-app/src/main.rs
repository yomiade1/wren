//! `wren.exe`, the tray app. Resolves the data folder, starts logging, reads settings, opens
//! history, and starts the tray icon, the app window, the recording indicator and the
//! dictation session. One copy runs per user, sign-in session and data folder: the command
//! pipe (`wren-ipc`, `src/ipc.rs`) is created first and doubles as the single-instance
//! check. Starting Wren again hands over to the running copy, which shows its window.
//!
//! Options (besides `--data-dir`):
//! - `--background`: start in the tray without showing the window (used by start with
//!   Windows). Setup still shows if it was never finished.
//! - `--transcribe <file>`: open the Transcribe page on this file (Explorer's "Transcribe
//!   with Wren"; see `src/explorer.rs`).
//! - `--ui-smoke <report.json>`: UI smoke test; see `src/smoke.rs`.
//! - `--debug-indicator`: Settings shows a menu that puts the indicator in any state.
//!   Always on in debug builds.
//! - `--hud-demo`: walks the indicator through every state and exits; used by
//!   `docs/rewrite/checklists/m4-indicator-check.ps1`.
//! - `--hud-echo`: print what the indicator does on stdout (implied by `--hud-demo`).
//! - `--installer installed | uninstall [--delete-data]`: steps the installers run (PATH,
//!   Explorer verb, start with Windows, data folder); see `src/install.rs`. Must come first.

// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod dialog;
mod dictation;
mod dpapi;
mod explorer;
mod flyout_place;
mod health;
mod indicator;
mod install;
mod ipc;
mod mic;
mod smoke;
mod startup;
mod state;
mod transcribe;
mod tray;
mod tray_icon;
mod updates;
mod vocab_io;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tauri::Manager;
use wren_core::{init_logging, split_data_dir_arg, DataDir, WrenError};
use wren_ipc::windows::{BindError, Listener, Scope};
use wren_store::settings::{Config, LoadNotice, SettingsFile};

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            tracing::error!(code = error.code(), %error, "startup failed");
            // Only reached before any window exists (bad options, no data folder).
            eprintln!("{} {}", error.user_message(), error.next_step());
            ExitCode::from(2)
        }
    }
}

#[derive(Default)]
struct Flags {
    debug_indicator: bool,
    hud_demo: bool,
    hud_echo: bool,
    background: bool,
    smoke: Option<PathBuf>,
    transcribe: Option<PathBuf>,
}

fn flags(rest: &[std::ffi::OsString]) -> Result<Flags, WrenError> {
    let mut flags = Flags {
        debug_indicator: cfg!(debug_assertions),
        ..Flags::default()
    };
    let mut args = rest.iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--debug-indicator") => flags.debug_indicator = true,
            Some("--hud-demo") => flags.hud_demo = true,
            Some("--hud-echo") => flags.hud_echo = true,
            Some(startup::BACKGROUND_FLAG) => flags.background = true,
            Some(explorer::TRANSCRIBE_FLAG) => match args.next() {
                Some(path) if flags.transcribe.is_none() => {
                    // Relative to where this copy was started, not where the app runs.
                    let path =
                        std::path::absolute(path).map_err(|e| WrenError::InvalidArgument {
                            argument: explorer::TRANSCRIBE_FLAG.to_owned(),
                            reason: e.to_string(),
                        })?;
                    flags.transcribe = Some(path);
                }
                _ => {
                    return Err(WrenError::InvalidArgument {
                        argument: explorer::TRANSCRIBE_FLAG.to_owned(),
                        reason: "needs one audio file".to_owned(),
                    })
                }
            },
            Some("--ui-smoke") => match args.next() {
                Some(path) => flags.smoke = Some(PathBuf::from(path)),
                None => {
                    return Err(WrenError::InvalidArgument {
                        argument: "--ui-smoke".to_owned(),
                        reason: "needs the path of the report to write".to_owned(),
                    })
                }
            },
            _ => {
                return Err(WrenError::InvalidArgument {
                    argument: arg.to_string_lossy().into_owned(),
                    reason: "unknown option".to_owned(),
                })
            }
        }
    }
    Ok(flags)
}

fn load_settings(data: &DataDir) -> (Config, Vec<LoadNotice>) {
    match SettingsFile::in_dir(data.root()).load() {
        Ok(loaded) => (loaded.config, loaded.notices),
        Err(error) => {
            tracing::error!(code = error.code(), %error, "settings unreadable; using defaults");
            (Config::default(), Vec::new())
        }
    }
}

fn run() -> Result<u8, WrenError> {
    // The installers' steps run before anything else: no log, no pipe, no window.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = install::run_if_asked(&args) {
        return Ok(code);
    }
    let (data_override, rest) = split_data_dir_arg(args)?;
    let flags = flags(&rest)?;
    let data = DataDir::resolve(data_override.as_deref())?;

    // A missing log must not stop the app (see WrenError::LoggingUnavailable::next_step).
    let _log = match init_logging(&data, "wren") {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("{} {}", error.user_message(), error.next_step());
            None
        }
    };
    tracing::info!(data_dir = %data.root().display(), "starting");

    // The command pipe first: if another copy already has it, hand over and stop here.
    let mut pipe_state: Result<(), String> = Ok(());
    let listener = if flags.hud_demo {
        None
    } else {
        match bind_pipe(&data) {
            Ok(listener) => Some(listener),
            Err(BindError::AlreadyRunning) if flags.smoke.is_some() => {
                return Err(WrenError::IpcFailed {
                    reason: "another copy of Wren uses this data folder".to_owned(),
                });
            }
            Err(BindError::AlreadyRunning) => {
                match hand_over(&data, flags.transcribe.as_deref(), flags.background) {
                    // The name is taken, but not by a copy of Wren run by this person in
                    // this session (the pipe's owner or session is someone else's): another
                    // account's program made a pipe with Wren's name. Wren must still start;
                    // only the command line and Explorer cannot reach it, and the health
                    // check says why. A real second copy passes the check and never gets here.
                    Err(error @ WrenError::IpcUntrusted { .. }) => {
                        tracing::error!(code = error.code(), %error, "command pipe name taken by another program");
                        pipe_state = Err(PIPE_NAME_TAKEN.to_owned());
                        None
                    }
                    other => return other,
                }
            }
            Err(BindError::Failed(error)) => {
                // Wren still works; the CLI and Explorer cannot reach it (health says so).
                tracing::error!(code = error.code(), %error, "command pipe unavailable");
                pipe_state = Err(error.user_message());
                None
            }
        }
    };
    let ready = Arc::new(OnceLock::<Arc<state::App>>::new());
    let pipe_stopper = match listener {
        Some(listener) => match ipc::serve(listener, Arc::clone(&ready)) {
            Ok(stopper) => Some(stopper),
            Err(reason) => {
                pipe_state = Err(reason);
                None
            }
        },
        None => None,
    };
    let usual_data_folder = data_override.is_none();

    let (config, notices) = load_settings(&data);

    let dictation_slot = Arc::new(Mutex::new(None::<dictation::Dictation>));
    let slot = Arc::clone(&dictation_slot);

    let hud_demo = flags.hud_demo;
    let hud_echo = flags.hud_echo || flags.hud_demo;
    let smoke = flags.smoke.clone();
    let background = flags.background;
    let transcribe = flags.transcribe.clone();
    let app = tauri::Builder::default()
        // No raw device input. By default the window toolkit registers the process for raw
        // keyboard and mouse input while one of its windows has focus, and Windows then stops
        // calling this process's low-level keyboard hook: the dictation key did nothing with
        // Wren's own window in front (found in M5). Wren uses no device events, so turn them
        // off. Checked by docs/rewrite/checklists/m8-own-window-key-check.ps1.
        .device_event_filter(tauri::DeviceEventFilter::Always)
        // Used only from Rust (src/updates.rs); no window is given the plugin's own commands.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(indicator::DebugMenu(flags.debug_indicator))
        .manage(mic::Monitor::default())
        .manage(mic::Practice::default())
        .invoke_handler(guarded(tauri::generate_handler![
            indicator::hud_ready,
            indicator::hud_measured,
            indicator::hud_action,
            indicator::debug_indicator_info,
            indicator::debug_indicator_show,
            indicator::debug_indicator_layout,
            commands::app_info,
            commands::get_config,
            commands::update_config,
            commands::get_status,
            commands::get_health,
            commands::get_notices,
            commands::notice_action,
            commands::update_state,
            commands::update_check,
            commands::update_install,
            commands::get_suggestions,
            commands::suggestion_accept,
            commands::suggestion_dismiss,
            commands::set_paused,
            commands::start_dictation,
            commands::paste_text,
            commands::microphones,
            commands::mic_monitor_start,
            commands::mic_monitor_stop,
            commands::startup_set,
            commands::open_place,
            commands::diagnostics,
            commands::restart_app,
            commands::quit_app,
            commands::show_main,
            commands::hide_window,
            commands::flyout_measured,
            commands::history_page,
            commands::history_apps,
            commands::history_delete,
            commands::history_clear,
            commands::history_recording,
            commands::history_stats,
            commands::format_preview,
            commands::vocab_import,
            commands::vocab_export,
            commands::transcribe_pick,
            commands::transcribe_start,
            commands::transcribe_cancel,
            commands::transcribe_save,
            commands::take_pending_file,
            commands::setup_done,
            commands::smoke_report,
            commands::smoke_resize,
            commands::practice_start,
            commands::practice_stop,
            commands::practice_cancel,
        ]))
        .setup(move |app| {
            let handle = app.handle();
            let dictation = &config.settings.dictation;
            let hud = indicator::start(
                handle,
                dictation.shortcut_key,
                dictation.indicator_position,
                dictation.indicator_size,
                indicator::Options {
                    echo: hud_echo,
                    sample_text: hud_demo,
                },
            )?;
            app.manage(hud.clone());
            if hud_demo {
                indicator::run_demo(handle.clone(), hud);
                return Ok(());
            }
            let theme = config.settings.general.theme;
            let show_window = !background || !config.settings.general.setup_completed;
            let state = state::App::new(
                handle.clone(),
                data.clone(),
                config.clone(),
                notices.clone(),
                hud,
                smoke.clone(),
            );
            state.open_store();
            app.manage(Arc::clone(&state));
            app.manage(updates::Updates::new(handle));
            if smoke.is_none() {
                updates::start_daily_check(Arc::clone(&state));
            }
            state::lock(&state.integration).pipe = Some(pipe_state.clone());
            let _ = ready.set(Arc::clone(&state));
            register_explorer(&state, usual_data_folder && smoke.is_none());
            note_cli_on_path(&state);
            // The window is made here, after the state its page asks for (tauri.conf.json
            // has `"create": false`), so the page never calls a command too early.
            if let Some(config) = app.config().app.windows.iter().find(|w| w.label == "main") {
                tauri::WebviewWindowBuilder::from_config(handle, config)?.build()?;
            }
            tray::create(handle)?;
            state::apply_theme(handle, theme);
            state.refresh_tray();
            dictation::start(Arc::clone(&state), slot.clone());

            // Recordings past the retention period are removed hourly, not only at start.
            let weak = Arc::downgrade(&state);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(3600));
                match weak.upgrade() {
                    Some(app) => app.apply_retention(),
                    None => break,
                }
            });

            if show_window || smoke.is_some() {
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.show();
                    let _ = main.set_focus();
                }
            }
            if let Some(path) = transcribe.clone() {
                state.open_file(path);
            }
            if let Some(path) = smoke.clone() {
                tray::open_flyout_for_check(handle);
                smoke::watchdog(handle.clone(), path);
            }
            Ok(())
        })
        .on_window_event(|window, event| match (window.label(), event) {
            // The window closes to the tray; Quit is in the tray menu and flyout.
            ("main", tauri::WindowEvent::CloseRequested { api, .. }) => {
                api.prevent_close();
                let _ = window.hide();
                if let Some(monitor) = window.app_handle().try_state::<mic::Monitor>() {
                    monitor.stop();
                }
            }
            (tray::FLYOUT, tauri::WindowEvent::Focused(false))
                if window
                    .app_handle()
                    .try_state::<Arc<state::App>>()
                    .is_some_and(|a| a.smoke.is_none()) =>
            {
                tray::flyout_blurred(window.app_handle());
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .map_err(|error| WrenError::WindowFailed {
            reason: error.to_string(),
        })?;
    let code = app.run_return(|_app, event| {
        if let tauri::RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            // Windows only close to the tray; the app ends through Quit.
            api.prevent_exit();
        }
    });
    if let Some(stopper) = pipe_stopper {
        stopper.stop();
    }
    if let Ok(mut slot) = dictation_slot.lock() {
        // Stop the session (cancels any dictation) before the process exits.
        slot.take();
    }
    tracing::info!(code, "exited");
    Ok(u8::try_from(code).unwrap_or(1))
}

/// Shown by the health check when another program holds Wren's pipe name.
const PIPE_NAME_TAKEN: &str = "Another program on this PC is using the name Wren receives commands on, so wren-cli and Explorer cannot reach Wren. Wren itself works. Signing out and in again usually clears it.";

/// What each window may call. The recording indicator's page may call only its own three
/// commands (`hud_*`), and no other window may call those: the indicator sits on top of
/// other apps and never needs history, settings, files or pasting. Tauri checks app commands
/// per window only when the app declares a permission for each one; this does the same in one
/// place. Returns the refusal when the call is not allowed.
fn window_may_call(window: &str, command: &str) -> bool {
    (window == indicator::LABEL) == command.starts_with("hud_")
}

/// Wraps the generated command handler with [`window_may_call`].
fn guarded<R: tauri::Runtime>(
    inner: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        let window = invoke.message.webview_ref().label().to_owned();
        if !window_may_call(&window, invoke.message.command()) {
            tracing::warn!(%window, command = invoke.message.command(), "command refused for this window");
            invoke.resolver.reject("This window cannot do that.");
            return true;
        }
        inner(invoke)
    }
}

fn bind_pipe(data: &DataDir) -> Result<Listener, BindError> {
    let scope = Scope::for_data_dir(data.root()).map_err(BindError::Failed)?;
    Listener::bind(&scope)
}

/// Another copy runs with this data folder: ask it to show its window (or to transcribe
/// the file) and exit. A background start (start with Windows) leaves it as it is.
fn hand_over(
    data: &DataDir,
    file: Option<&std::path::Path>,
    background: bool,
) -> Result<u8, WrenError> {
    let request = match file {
        Some(path) => wren_ipc::Request::Open {
            path: path
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| WrenError::InvalidArgument {
                    argument: explorer::TRANSCRIBE_FLAG.to_owned(),
                    reason: "the file name cannot be passed to the running Wren".to_owned(),
                })?,
        },
        None if background => wren_ipc::Request::Status,
        None => wren_ipc::Request::Show,
    };
    let scope = Scope::for_data_dir(data.root())?;
    let reply = wren_ipc::windows::send(&scope, &request)?;
    tracing::info!(
        request = request.name(),
        ok = reply.ok,
        "handed over to the running copy"
    );
    match reply.error {
        None => Ok(0),
        Some(failure) => {
            tracing::warn!(code = %failure.code, "the running copy refused the hand-over");
            Ok(1)
        }
    }
}

/// Adds or repairs "Transcribe with Wren" in Explorer, on a worker. Only the copy using the
/// usual data folder does this, because the verb starts `wren.exe` without `--data-dir`.
fn register_explorer(state: &Arc<state::App>, usual_data_folder: bool) {
    if !usual_data_folder {
        state::lock(&state.integration).explorer = health::Explorer::OtherDataFolder;
        return;
    }
    let state = Arc::clone(state);
    std::thread::spawn(move || {
        let explorer = match explorer::ensure() {
            Ok(changed) => {
                tracing::info!(changed, "Explorer verb checked");
                health::Explorer::On
            }
            Err(reason) => {
                tracing::warn!(%reason, "Explorer verb could not be registered");
                health::Explorer::Failed(reason)
            }
        };
        state::lock(&state.integration).explorer = explorer;
        state.changed("health");
    });
}

/// For the health check: whether the per-user installer's `bin` folder (`wren-cli.exe`) is
/// still on the PATH. Not checked for the MSI (system PATH) or a development build.
fn note_cli_on_path(state: &Arc<state::App>) {
    if updates::installed_by() != updates::InstalledBy::PerUserInstaller {
        return;
    }
    let Some(install_dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
    else {
        return;
    };
    let on_path = install::bin_on_user_path(&install_dir).unwrap_or_else(|reason| {
        tracing::warn!(%reason, "could not read the PATH");
        true
    });
    let bin = install::bin_dir(&install_dir).display().to_string();
    tracing::info!(%bin, on_path, "wren-cli on the PATH");
    state::lock(&state.integration).cli_on_path = Some((bin, on_path));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<std::ffi::OsString> {
        args.iter().map(std::ffi::OsString::from).collect()
    }

    #[test]
    fn transcribe_takes_one_file_made_absolute() {
        let f = flags(&os(&["--transcribe", "talk.mp3"])).unwrap_or_else(|e| panic!("{e}"));
        let path = f.transcribe.unwrap_or_default();
        assert!(path.is_absolute());
        assert!(path.ends_with("talk.mp3"));
        assert!(flags(&os(&["--transcribe"])).is_err());
        assert!(flags(&os(&["--transcribe", "a.wav", "--transcribe", "b.wav"])).is_err());
    }

    #[test]
    fn the_indicator_window_may_only_call_its_own_commands() {
        assert!(window_may_call("indicator", "hud_ready"));
        assert!(window_may_call("indicator", "hud_action"));
        for command in [
            "paste_text",
            "history_page",
            "update_config",
            "update_install",
        ] {
            assert!(!window_may_call("indicator", command), "{command}");
            assert!(window_may_call("main", command), "{command}");
            assert!(window_may_call("flyout", command), "{command}");
        }
        assert!(!window_may_call("main", "hud_action"));
        assert!(!window_may_call("flyout", "hud_ready"));
    }

    #[test]
    fn options_are_strict() {
        assert!(flags(&os(&["--nope"])).is_err());
        assert!(flags(&os(&["--ui-smoke"])).is_err());
        let f = flags(&os(&[
            "--debug-indicator",
            "--hud-demo",
            "--background",
            "--ui-smoke",
            "r.json",
        ]))
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(f.debug_indicator && f.hud_demo && f.background);
        assert_eq!(f.smoke, Some(PathBuf::from("r.json")));
    }
}
