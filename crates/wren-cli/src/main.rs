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
    use windows::Win32::System::LibraryLoader::{
        LoadLibraryExW, SetDllDirectoryW, LOAD_WITH_ALTERED_SEARCH_PATH,
    };
    const DLL: &str = "sherpa-onnx-c-api.dll";
    let failed = |reason: String| WrenError::EngineFailed { reason };
    let exe = std::env::current_exe().map_err(|e| failed(e.to_string()))?;
    let here = exe
        .parent()
        .filter(|folder| folder.is_absolute())
        .ok_or_else(|| failed("cannot tell where wren-cli.exe is".to_owned()))?;
    // Only ever loaded by its full path from one of these two folders. If it is in neither,
    // nothing is loaded: asking Windows for it by name alone would also look in the current
    // folder and along the PATH, where anyone could have put a file with that name.
    let folder = [Some(here), here.parent()]
        .into_iter()
        .flatten()
        .find(|folder| folder.join(DLL).is_file())
        .ok_or_else(|| {
            failed(format!(
                "{DLL} was not found next to wren-cli.exe or in the folder above it. Reinstall Wren."
            ))
        })?;
    // Later loads by name (the delay-loaded import itself) look in that folder, and no
    // longer in the current folder.
    // SAFETY: a valid, NUL-terminated path.
    unsafe { SetDllDirectoryW(&HSTRING::from(folder)) }
        .map_err(|e| failed(format!("cannot use {}: {e}", folder.display())))?;
    // SAFETY: loads a library by its full path; its own imports are looked for in its
    // folder first. It stays loaded for the life of the process.
    unsafe {
        LoadLibraryExW(
            &HSTRING::from(folder.join(DLL).as_os_str()),
            None,
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    }
    .map_err(|e| failed(format!("{DLL} could not be loaded ({e}). Reinstall Wren.")))?;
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
