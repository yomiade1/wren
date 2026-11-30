fn main() {
    // Like wren.exe (tauri-build does the same): the VC runtime is linked in, so wren-cli.exe
    // runs on a PC without the Visual C++ redistributable. The UCRT is part of Windows 10+.
    static_vcruntime::metabuild();

    // Installed, wren-cli.exe is alone in `<install>\bin` (the folder on the PATH) and the
    // engine DLLs are one folder up, so they never end up on the PATH. The engine DLL is
    // delay-loaded and `main.rs` points the loader at that folder before the first engine call.
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc");
    if msvc && std::env::var_os("CARGO_FEATURE_ENGINE").is_some() {
        println!("cargo:rustc-link-arg-bin=wren-cli=/DELAYLOAD:sherpa-onnx-c-api.dll");
        println!("cargo:rustc-link-arg-bin=wren-cli=delayimp.lib");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
