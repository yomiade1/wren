//! Experimental Rust entry point. The supported Windows CLI is built from native-win/.
//! Fail closed until this adapter has a real recognition and IPC implementation.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        println!("Experimental Rust Wren CLI. Use build-all.ps1 to build the supported Windows Speech CLI from native-win/. Recognition and IPC are not implemented in this adapter.");
        return;
    }
    eprintln!("ADAPTER_UNAVAILABLE: This Rust prototype cannot transcribe audio or dispatch desktop commands. Use the native-win CLI. No output files were written.");
    std::process::exit(2);
}
