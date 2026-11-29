//! `wren.exe`, the tray app. M0: resolves the data folder, starts logging and opens an empty
//! shell window. Tray, single instance and the dictation pipeline arrive in later milestones.

// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Used by the store once the app opens it (M5); until then only its tests call it.
#[cfg(windows)]
#[cfg_attr(not(test), allow(dead_code))]
mod dpapi;

use std::process::ExitCode;

use wren_core::{init_logging, split_data_dir_arg, DataDir, WrenError};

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

fn run() -> Result<(), WrenError> {
    let (data_override, _rest) = split_data_dir_arg(std::env::args_os().skip(1))?;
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

    let result = tauri::Builder::default().run(tauri::generate_context!());
    if let Err(error) = result {
        tracing::error!(%error, "tauri runtime failed");
        return Err(WrenError::WindowFailed {
            reason: error.to_string(),
        });
    }
    tracing::info!("exited");
    Ok(())
}
