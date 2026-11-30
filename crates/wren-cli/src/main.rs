//! `wren-cli.exe`. See `wren_cli::HELP` for the commands.

use std::io::IsTerminal;
use std::process::ExitCode;

use wren_cli::{run, Backend, Io};
use wren_core::{DataDir, WrenError};
use wren_ipc::{Reply, Request};
use wren_speech::model::ModelSpec;
use wren_speech::SharedEngine;

struct Real;

impl Backend for Real {
    fn start_log(&self, data: &DataDir) {
        // The guard must live until exit; logging is best effort for the CLI.
        if let Ok(guard) = wren_core::init_logging(data, "wren-cli") {
            std::mem::forget(guard);
        }
    }

    #[cfg(feature = "engine")]
    fn engine(&self, model: &'static ModelSpec, data: &DataDir) -> Result<SharedEngine, WrenError> {
        use wren_speech::sherpa::{SherpaEngine, DEFAULT_THREADS};
        #[cfg(windows)]
        load_engine_library()?;
        let roots = wren_speech::model::search_roots(data.root());
        let verified = wren_speech::model::locate(model, &roots, &wren_core::CancelToken::new())?;
        Ok(wren_speech::share(SherpaEngine::load(
            &verified,
            DEFAULT_THREADS,
        )?))
    }

    #[cfg(not(feature = "engine"))]
    fn engine(&self, _: &'static ModelSpec, _: &DataDir) -> Result<SharedEngine, WrenError> {
        Err(WrenError::EngineFailed {
            reason: "this wren-cli was built without the speech engine".to_owned(),
        })
    }

    #[cfg(windows)]
    fn send(&self, data: &DataDir, request: &Request) -> Result<Reply, WrenError> {
        let scope = wren_ipc::windows::Scope::for_data_dir(data.root())?;
        wren_ipc::windows::send(&scope, request)
    }

    #[cfg(not(windows))]
    fn send(&self, _: &DataDir, _: &Request) -> Result<Reply, WrenError> {
        Err(WrenError::AppNotRunning)
    }
}

/// Loads the speech engine's DLL (delay-loaded, see `build.rs`) from beside `wren-cli.exe`
/// (a development build in `target\`) or from the folder above (installed: the CLI is in
/// `<install>\bin`, the DLLs in `<install>`). Its own dependency, `onnxruntime.dll`, is then
/// found in the same folder before `System32`, whose copy is incompatible (see
/// `docs/rewrite/decisions/engine.md`). Failing here is an error message, not the crash a
/// missing delay-loaded DLL would cause.
#[cfg(all(windows, feature = "engine"))]
fn load_engine_library() -> Result<(), WrenError> {
    use windows::core::HSTRING;
    use windows::Win32::System::LibraryLoader::{LoadLibraryW, SetDllDirectoryW};
    const DLL: &str = "sherpa-onnx-c-api.dll";
    let failed = |reason: String| WrenError::EngineFailed { reason };
    let exe = std::env::current_exe().map_err(|e| failed(e.to_string()))?;
    let here = exe
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default();
    if !here.join(DLL).is_file() {
        if let Some(install) = here.parent().filter(|up| up.join(DLL).is_file()) {
            // SAFETY: a valid, NUL-terminated path.
            unsafe { SetDllDirectoryW(&HSTRING::from(install)) }
                .map_err(|e| failed(format!("cannot use {}: {e}", install.display())))?;
        }
    }
    // SAFETY: loads a library by name; it stays loaded for the life of the process.
    unsafe { LoadLibraryW(&HSTRING::from(DLL)) }.map_err(|e| {
        failed(format!(
            "{DLL} was not found next to wren-cli.exe or in the folder above it ({e}). Reinstall Wren."
        ))
    })?;
    Ok(())
}

fn main() -> ExitCode {
    let mut out = std::io::stdout().lock();
    let mut err = std::io::stderr();
    let err_is_terminal = err.is_terminal();
    let code = run(
        std::env::args_os().skip(1).collect(),
        &Real,
        &mut Io {
            out: &mut out,
            err: &mut err,
            err_is_terminal,
        },
    );
    ExitCode::from(code)
}
