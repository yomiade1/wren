fn main() {
    // Our own manifest replaces tauri-build's default so it can declare per-monitor-v2 DPI
    // awareness, long paths and the supported OS. It keeps the Common Controls v6 dependency
    // that Tauri needs for native dialogs.
    let windows =
        tauri_build::WindowsAttributes::new().app_manifest(include_str!("wren.exe.manifest"));
    let attributes = tauri_build::Attributes::new().windows_attributes(windows);
    if let Err(error) = tauri_build::try_build(attributes) {
        panic!("tauri-build failed: {error:#}");
    }
}
