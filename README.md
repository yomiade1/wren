# Wren for Windows

Hold a key in any Windows app, speak, let go: the text appears where your cursor is. Speech recognition runs on your PC; nothing you say leaves it. Wren can also turn an audio or video file into text or subtitles, from the app, from File Explorer or from the command line.

**Status: 2.0 is not released.** The code for every milestone is written and the automated checks pass. What stands between this and a 2.0.0 tag is listed in [docs/rewrite/checklists/m8-release.md](docs/rewrite/checklists/m8-release.md): checks that need a person (speech, Narrator, other monitors and PCs) and the owner's code-signing certificate. [docs/validation.md](docs/validation.md) says exactly what has and has not been checked.

Wren 2.0 is a rewrite in Rust with a Tauri 2 front end. The earlier C# app was the behaviour reference for it and was removed from the tree when the rewrite caught up; it is in the git history up to commit `e02bed9` (`legacy/`). The plan the rewrite followed, with a status table per milestone, is [docs/rewrite/PLAN.md](docs/rewrite/PLAN.md).

## What it does

- **Dictation.** Hold Right Ctrl and speak; let go to finish. Double-tap to keep listening hands-free, and tap once (or stay silent for two seconds) to finish. Esc discards. The key, the mode (hold, hold and lock, tap to start and stop) and the limits are settings. The key is swallowed while you dictate, and Right Ctrl+C and the like still work.
- **A recording indicator** that appears only while Wren is listening, working or needs you, on the monitor you are working on, without taking focus. It shows what Wren hears as you speak.
- **On-device recognition.** NVIDIA Parakeet TDT 110M (English) through sherpa-onnx, bundled with the installer and checked by SHA-256 before every load. This release recognises English only.
- **Tidying, not rewriting.** Hesitation words removed, spoken punctuation, numbers, times and money as figures, self-corrections ("scratch that"), your terms, replacements and snippets, and a style per app (prose, email, chat, developer). Every rule is deterministic; there is no language model. You can try the rules on a sentence in the app.
- **Careful insertion.** Wren pastes only when the same window and field still have focus. It never types into password fields or apps running as administrator. If it cannot insert, the text stays on the indicator, on the clipboard and in history, and the indicator says why. What was on your clipboard is put back afterwards unless something else changed it, and dictated text is kept out of Windows clipboard history and cloud sync.
- **Review first, if you like.** The text can be shown for editing before it is inserted, or only copied.
- **Files to text.** WAV, MP3, M4A and MP4 (up to 256 MiB) to plain text, Markdown, SRT, WebVTT or JSON with real timings.
- **History** with search, per-app filter, replay and per-item delete. Text and recordings are encrypted for your Windows account by default; recordings are kept only if you turn that on, with a retention period you choose.
- **A tray icon** that shows ready, recording, paused or a problem, and a small panel for the last dictation.

Not in this release: other languages and larger models, translation, speaker labels, a wake word, mouse buttons as the key, ARM64, and policy controls for managed PCs beyond turning updates off.

## Install

Requirements: Windows 10 22H2 or Windows 11, x64, and a microphone. The WebView2 runtime is installed with Wren if it is missing.

There are two installers (built by CI; none is published yet):

- `Wren_<version>_x64-setup.exe` installs for the current user without administrator rights, into `%LOCALAPPDATA%\Programs\Wren`, and can update itself.
- `Wren_<version>_x64_en-US.msi` installs for all users into Program Files, for administrators deploying to a PC. It does not update itself.

Both put `wren-cli` on the PATH and add "Transcribe with Wren" to the right-click menu of audio files. Uninstalling removes those and keeps your data in `%LOCALAPPDATA%\Wren` unless you ask for it to be deleted. Details, silent switches and how releases are signed: [docs/rewrite/decisions/release.md](docs/rewrite/decisions/release.md).

Wren checks for updates only when you press the button in Settings, or once a day if you turn that on. Update checks are off by default.

## Command line

```
wren-cli transcribe interview.mp3 --srt --vtt        subtitles beside the file
wren-cli transcribe *.wav --txt --out-dir notes      one text file per recording
wren-cli transcribe talk.m4a --json --force          replace talk.json, keeping talk.json.bak
wren-cli status                                      what the running Wren is doing
wren-cli start | stop | toggle | cancel              control dictation from a hotkey tool
```

A whole batch is checked before any work starts and nothing is written unless every file was transcribed. Existing files are never replaced without `--force`, and a backup is never replaced at all. `--` ends the options. Exit codes: 0 done, 1 failed or refused (the reason is on stderr), 2 wrong command line, 3 Wren is not running. `wren-cli --help` has the rest.

`start`, `stop`, `toggle` and `cancel` talk to the running app over a named pipe that only the same person in the same sign-in session can open.

## Privacy and your data

Everything is in `%LOCALAPPDATA%\Wren` (or the folder given with `--data-dir`):

| | |
| --- | --- |
| `settings.json` | Settings and vocabulary. Readable, written atomically, with one backup. A damaged file is kept aside and never overwritten. |
| `history.db` | Dictated text (encrypted by default), with the app, time and word count (not encrypted). |
| `recordings\` | Audio, only if "Keep audio recordings" is on. Removed after the period you choose. |
| `logs\` | What Wren did and what went wrong. Never dictated text, audio or clipboard contents. |

"Clear history" deletes the text, the recordings and any kept copy of a damaged history file. Encryption protects against other accounts and against someone reading the disk; it does not protect against a program running as you. More in [docs/rewrite/decisions/security.md](docs/rewrite/decisions/security.md).

## Build and test

Tool versions are pinned and recorded in [docs/rewrite/decisions/toolchain.md](docs/rewrite/decisions/toolchain.md): Rust (from `rust-toolchain.toml`), Visual Studio Build Tools with the C++ workload, Node.js 22.

```powershell
powershell -File scripts\fetch-deps.ps1             # once: speech engine and bundled model, hash-checked
npm ci --prefix ui                                  # once
npm --prefix ui run build                           # front end -> ui\dist
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo run -p wren-app -- --data-dir $env:TEMP\wren-dev   # run with a throwaway data folder
powershell -File scripts\build-installer.ps1        # release build and both installers
```

CI (`.github/workflows/ci.yml`) runs the same on Windows, then builds and signs the installers with a test certificate, installs, upgrades and uninstalls them on the runner, and runs a UI smoke test. A Linux job builds and tests the crates that have no Windows code.

Checks that drive the real app on a Windows desktop (keep hands off while they run):

```powershell
cargo test -p wren-insert -- --ignored --test-threads=1                 # paste and type into Notepad
cargo test -p wren-input -- --ignored                                   # the real keyboard hook
powershell -File docs\rewrite\checklists\m4-indicator-check.ps1         # the indicator, every state
powershell -File docs\rewrite\checklists\m8-own-window-key-check.ps1    # the key with Wren in front
powershell -File scripts\measure-performance.ps1                        # start-up, idle CPU, memory
powershell -File scripts\soak.ps1 -Hours 8                              # the key, for hours
```

## Layout

```
crates/
  wren-app        wren.exe: tray, windows, commands, installer steps, updates
  wren-cli        wren-cli.exe
  wren-session    the dictation state machine and its driver
  wren-input      keyboard hook and key filter
  wren-audio      microphone capture, cues, WAV and Media Foundation decoding
  wren-speech     speech engine, models, live captions, file transcription
  wren-insert     target capture, paste, typed fallback, correction watching
  wren-formatter  text rules (pure, table-tested)
  wren-store      settings, vocabulary, history, recordings, exports
  wren-hud        what the indicator shows and where
  wren-ipc        the command pipe
  wren-core       errors, logging, version, paths
ui/               front end (TypeScript and CSS, no framework)
scripts/          dependencies, installers, signing, performance, soak
docs/             plan, decisions, checklists, validation record
marketing/        the website (static)
```

The version is typed once, in the root `Cargo.toml`.

## Licence

Proprietary. The bundled speech model is NVIDIA Parakeet TDT 110M, licensed CC BY 4.0; the app's Settings page carries the attribution.
