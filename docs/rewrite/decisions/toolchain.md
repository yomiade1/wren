# Toolchain and pinned versions (M0)

Recorded 2026-11-28 on the owner's Windows PC, where M0 was built and run. Versions were checked against crates.io and npm on that date, not taken from memory.

## Machine prerequisites

| Tool | Version | Notes |
| --- | --- | --- |
| Windows | 11, build 26300, x64 | |
| Rust | 1.100.1 (`stable-x86_64-pc-windows-msvc`) | Pinned in `rust-toolchain.toml`; rustup installs it on first `cargo` run. Installed with `winget install Rustlang.Rustup`. |
| MSVC Build Tools | Visual Studio 2019 Build Tools, MSVC 14.29.30133, Windows SDK 10.0.19041.0 | C++ workload. Builds Tauri without problems. |
| Node.js | 22.17.0 (npm 10.9.2) | LTS line. CI uses Node 22. |
| WebView2 Runtime | 158.0.4370.45 | Evergreen. The installer bootstraps it when it's missing. |

## Pinned dependencies

| Dependency | Version | Where |
| --- | --- | --- |
| tauri / tauri-build | 2.13.0 / 2.8.0 | `Cargo.toml` (D1 picks Tauri 2; 3.0 is in alpha) |
| @tauri-apps/cli | 2.13.0 | `ui/package.json` (exact) |
| typescript | 7.0.2 | `ui/package.json` (exact) |
| windows (crate) | 0.62.2 | `Cargo.toml` |
| thiserror, tracing, tracing-subscriber, tracing-appender | 2.0.21, 0.1.44, 0.3.23, 0.2.5 | `Cargo.toml` |
| serde, regex, tempfile | 1.0.229, 1.13.2, 3.27.0 | `Cargo.toml` |
| serde_json | 1.0.154 | `Cargo.toml` (M1: settings file, corpus, JSON export) |
| rusqlite | 0.43.0, `bundled` | `Cargo.toml` (M1: history). Compiles SQLite from source, so a C compiler is needed on every build machine; MSVC Build Tools cover Windows. |
| chacha20poly1305, getrandom | 0.11.0, 0.4.3 | `Cargo.toml` (M1: optional encryption of history and recordings) |
| sha2 | 0.11.2 | `Cargo.toml` (M2: model file verification) |
| sherpa-onnx | 2.0.3, `shared` feature | `Cargo.toml` (M2: speech engine, see `engine.md`). Prebuilt library archive and models are pinned by SHA-256 in `scripts/fetch-deps.ps1`. |
| tauri-plugin-updater | 2.14.1, features `rustls-tls`, `system-proxy` (no `zip`) | `Cargo.toml` (M7: in-app updates, see `release.md`). Checked on crates.io 2026-11-30; the 3.0 line is in alpha. |
| static_vcruntime | 3.0.0 | `crates/wren-cli` build dependency (M7): links the VC runtime into `wren-cli.exe` as tauri-build already does for `wren.exe`. |
| NSIS, WiX | NSIS 3.13 and WiX 3, downloaded by the Tauri CLI into `%LOCALAPPDATA%\tauri` | M7: the installers. The NSIS template is Wren's own copy of Tauri's (`crates/wren-app/installer/installer.nsi`). |
| ffmpeg | 9.0.2 | Only to regenerate the audio test fixtures (`crates/wren-audio/tests/fixtures/make-fixtures.sh`); not a build dependency. |

`Cargo.lock` and `ui/package-lock.json` are committed. GitHub Actions are pinned by commit SHA in `.github/workflows/ci.yml`.

## Commands

```powershell
powershell -File scripts\fetch-deps.ps1             # once: speech engine DLLs and bundled model, hash-checked
npm ci --prefix ui                                  # once
npm --prefix ui run build                           # front end -> ui/dist
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features               # --all-features includes the sherpa-onnx engine
powershell -File scripts\build-installer.ps1        # wren.exe, wren-cli.exe, the NSIS setup and the MSI (see release.md)
target\release\wren.exe --data-dir D:\some\folder   # run against a throwaway data folder
```

A cold release build of the app took about 5 minutes on this machine.
