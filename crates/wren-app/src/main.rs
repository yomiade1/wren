//! `wren.exe`, the tray app. Resolves the data folder, starts logging, reads settings, opens
//! the shell window and the (hidden) recording indicator. With the `dictation` feature it also
//! runs the dictation session. Tray, single instance and the app pages arrive in M5.
//!
//! Options (besides `--data-dir`):
//! - `--debug-indicator`: the window shows a menu that puts the indicator in any state.
//!   Always on in debug builds.
//! - `--hud-demo`: walks the indicator through every state and exits; used by
//!   `docs/rewrite/checklists/m4-indicator-check.ps1`.
//! - `--hud-echo`: print what the indicator does on stdout (implied by `--hud-demo`).

// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Used by the store once the app opens it (M5); until then only its tests call it.
#[cfg(all(windows, feature = "dictation"))]
mod dictation;
#[cfg(windows)]
#[cfg_attr(not(test), allow(dead_code))]
mod dpapi;
mod indicator;

use std::process::ExitCode;

use tauri::Manager;
use wren_core::{init_logging, split_data_dir_arg, DataDir, WrenError};
use wren_store::settings::{Config, SettingsFile};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(code = error.code(), %error, "startup failed");
            // M5 replaces this with a proper first-run / recovery window. Until then the
            // reason goes to stderr (visible in debug builds and when started from a console).
            eprintln!("{} {}", error.user_message(), error.next_step());
            ExitCode::from(2)
        }
    }
}

struct Flags {
    debug_indicator: bool,
    hud_demo: bool,
    hud_echo: bool,
}

fn flags(rest: &[std::ffi::OsString]) -> Result<Flags, WrenError> {
    let mut flags = Flags {
        debug_indicator: cfg!(debug_assertions),
        hud_demo: false,
        hud_echo: false,
    };
    for arg in rest {
        match arg.to_str() {
            Some("--debug-indicator") => flags.debug_indicator = true,
            Some("--hud-demo") => flags.hud_demo = true,
            Some("--hud-echo") => flags.hud_echo = true,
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

fn load_settings(data: &DataDir) -> Config {
    match SettingsFile::in_dir(data.root()).load() {
        Ok(loaded) => {
            for notice in &loaded.notices {
                // M5 shows these with "restore backup / reset".
                tracing::warn!(?notice, "settings notice");
            }
            loaded.config
        }
        Err(error) => {
            tracing::error!(code = error.code(), %error, "settings unreadable; using defaults");
            Config::default()
        }
    }
}

fn run() -> Result<(), WrenError> {
    let (data_override, rest) = split_data_dir_arg(std::env::args_os().skip(1))?;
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
    let config = load_settings(&data);

    #[cfg(all(windows, feature = "dictation"))]
    let dictation_slot = std::sync::Arc::new(std::sync::Mutex::new(None::<dictation::Dictation>));
    #[cfg(all(windows, feature = "dictation"))]
    let slot = std::sync::Arc::clone(&dictation_slot);

    let hud_demo = flags.hud_demo;
    let hud_echo = flags.hud_echo || flags.hud_demo;
    let result = tauri::Builder::default()
        .manage(indicator::DebugMenu(flags.debug_indicator))
        .invoke_handler(tauri::generate_handler![
            indicator::hud_ready,
            indicator::hud_measured,
            indicator::hud_action,
            indicator::debug_indicator_info,
            indicator::debug_indicator_show,
            indicator::debug_indicator_layout,
        ])
        .setup(move |app| {
            let dictation = &config.settings.dictation;
            let hud = indicator::start(
                app.handle(),
                dictation.shortcut_key,
                dictation.indicator_position,
                dictation.indicator_size,
                indicator::Options { echo: hud_echo },
            )?;
            app.manage(hud.clone());
            if hud_demo {
                indicator::run_demo(app.handle().clone(), hud);
                return Ok(());
            }
            #[cfg(all(windows, feature = "dictation"))]
            dictation::start(&data, config.clone(), hud, slot.clone());
            #[cfg(not(all(windows, feature = "dictation")))]
            let _ = (&data, hud);
            Ok(())
        })
        .on_window_event(|window, event| {
            // No tray yet (M5): closing the main window ends the app, even though the hidden
            // indicator window still exists.
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { .. } = event {
                    indicator::stop(window.app_handle());
                    window.app_handle().exit(0);
                }
            }
        })
        .run(tauri::generate_context!());
    #[cfg(all(windows, feature = "dictation"))]
    if let Ok(mut slot) = dictation_slot.lock() {
        // Stop the session (cancels any dictation) before the process exits.
        slot.take();
    }
    if let Err(error) = result {
        tracing::error!(%error, "tauri runtime failed");
        return Err(WrenError::WindowFailed {
            reason: error.to_string(),
        });
    }
    tracing::info!("exited");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_options_are_refused() {
        let rest = vec![std::ffi::OsString::from("--nope")];
        assert!(flags(&rest).is_err());
        let rest = vec![
            std::ffi::OsString::from("--debug-indicator"),
            std::ffi::OsString::from("--hud-demo"),
        ];
        let f = flags(&rest).unwrap_or_else(|e| panic!("{e}"));
        assert!(f.debug_indicator && f.hud_demo);
    }
}
