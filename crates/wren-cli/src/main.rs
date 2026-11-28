//! `wren-cli.exe`. M0: only `--version` and `--help`. Commands arrive in M6; until then every
//! other invocation fails with a reason on stderr and a nonzero exit code.

use std::process::ExitCode;

const HELP: &str = "\
Usage: wren-cli [--version | --help]

Wren 2.0 is being rebuilt. The transcribe, status, start, stop, toggle and cancel
commands are not available in this build yet.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--version" || flag == "-V" => {
            println!("wren-cli {}", wren_core::VERSION);
            ExitCode::SUCCESS
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        [] => {
            eprintln!("{HELP}");
            ExitCode::from(2)
        }
        _ => {
            eprintln!(
                "wren-cli: this command is not available in this build yet. Run wren-cli --help."
            );
            ExitCode::from(2)
        }
    }
}
