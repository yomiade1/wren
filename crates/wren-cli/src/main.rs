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
