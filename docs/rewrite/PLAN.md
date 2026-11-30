# Wren 2.0: Rust rewrite plan

Status: **approved by the owner on 2026-11-28.** The decisions in section 9 are settled.
Written 2026-11-28 against commit `0a8c50a`. Supersedes the WPF plan in `docs/proposal/wren-review-and-plan.html` (sections "Direction" and "Plan" there now mirror this file).

Wren has not been released and has no users. That removes the two constraints that made a rewrite risky: there is nothing to migrate and nobody waiting on a fix release. The C# app in `native-win/` becomes a behaviour reference, not a product to maintain.

## 1. How to use this file in a new session

Each milestone below is written to be picked up cold. Start a session with:

> Read `docs/rewrite/PLAN.md` and do the next milestone.

"Next" means the first row in the status table (section 8) that is not `done` and whose prerequisites in the order diagram are `done`. If a milestone is `in progress`, continue it from its carry-over notes. Follow the milestone's scope and "done when" list, update the status table when you finish, and list anything you could not verify.

The intended setup is Claude Code running locally on the owner's Windows PC, where everything can be built and run. Prerequisites on that machine: Rust (stable, `x86_64-pc-windows-msvc`), Visual Studio Build Tools with the C++ workload, Node.js LTS, and the WebView2 runtime. M0 confirms and records exact versions.

Rules for every milestone session:

1. Read sections 2 to 5 and the milestone itself before writing code. Read the C# file named under "Reference" for behaviour, not for structure.
2. Stay inside the milestone's scope. If something outside it is broken, note it under "Carry-over" in the status table rather than fixing it.
3. Every finding ID listed in the milestone (R1, U4, ...) needs a test or a written manual check that proves it is closed. Appendix A says what each ID means.
4. Do not claim a Windows behaviour works unless it ran on Windows. In a local Windows session, build and run it. An agent still cannot speak into a microphone or judge what a screen looks like, so anything involving real audio, the physical keyboard, focus across apps or visual quality ends with a short manual checklist for the owner. In a Linux cloud session, only the platform-neutral crates can be built and tested; say so.
5. Update the status table (section 8) in the same commit as the work.

## 2. Product definition (unchanged by the rewrite)

Hold a key in any Windows app, speak, release; cleaned-up text appears at the cursor. Everything runs on the device. Secondary: transcribe an audio file to text or subtitles, from the app, Explorer or a CLI.

Quality bar for 2.0: responsive, accessible, dependable, honest about its own state. Concretely:

- The shortcut never silently stops working.
- Dictated text is never lost: if it cannot be inserted it stays visible, on the clipboard and in history.
- No modal error boxes on the dictation path; nothing steals focus from the app being typed into.
- No invented status or data anywhere in the UI.
- Fully usable by keyboard and with Narrator; follows Windows light, dark and high-contrast themes; correct from 100% to 250% scaling and across monitors.

## 3. Architecture

```
wren.exe (tray app, Tauri 2)                 wren-cli.exe
 ├─ ui/            HTML/CSS/TS front end       └─ talks to the app over a
 │                 (from the prototype)           current-user named pipe,
 ├─ wren-app       Tauri commands, tray,          or runs file transcription
 │                 windows, single instance       in-process
 ├─ wren-hud       recording indicator window
 ├─ wren-session   dictation state machine  ← the only place that sequences
 ├─ wren-input     keyboard hook thread        hook → audio → engine →
 ├─ wren-audio     WASAPI capture, decode      format → insert
 ├─ wren-speech    engine trait + engines
 ├─ wren-insert    target capture (UIA), paste, type fallback
 ├─ wren-formatter pure text rules
 ├─ wren-store     settings, vocabulary, history, retention
 ├─ wren-ipc       named pipe server/client
 └─ wren-core      shared types, errors, logging, version
```

Principles:

- **Platform-neutral where possible.** `wren-core`, `wren-formatter`, `wren-store`, `wren-session` (against traits) and export code must build and test on Linux. Windows API calls live only in `wren-input`, `wren-audio`, `wren-insert`, `wren-hud`, `wren-ipc` and `wren-app`, behind traits so `wren-session` can be tested with fakes.
- **One state machine.** `Idle → Listening(hold|locked) → Transcribing → (Review) → Inserting → Done | Failed(reason)`. Every surface (indicator, tray icon, flyout, CLI `status`) renders that state. No booleans scattered across the app.
- **Threads.** Keyboard hook on its own thread with its own message loop, doing nothing but posting events. Audio capture on its own thread. Engine work on a worker. UI thread never blocks on any of them.
- **Errors are values.** One `WrenError` enum with a user-facing message and a next step for each variant. Internal codes go to the log, not the screen.
- **One version.** Workspace `version` in `Cargo.toml` is the only place the version is typed.

### Technology choices

| Area | Choice | Why |
| --- | --- | --- |
| UI shell | Tauri 2 | The prototype is HTML and carries over; browser-grade accessibility, reflow and theming; built-in tray, single-instance, bundler and updater. |
| Windows APIs | `windows` crate | Already in the workspace. |
| Audio capture | WASAPI through the `windows` crate (or `cpal` if the M0 spike shows it handles device loss and endpoint IDs) | Replaces legacy waveIn. |
| Speech | `SpeechEngine` trait; engine chosen by the M0 spike (section 9, D2) | Recognition quality is the main reason for the rewrite. |
| Storage | SQLite (`rusqlite`, bundled) for history; a single JSON file with atomic replace for settings and vocabulary | History needs search, paging and per-item delete; settings should stay hand-readable. |
| Installer | Tauri bundler (NSIS per-user), plus MSI for IT | Replaces the hand-written installer and its findings. |
| Logging | `tracing` to a rotating file in the data folder | Never logs transcript text or audio. |

Crate and tool versions are to be pinned in M0 after checking current releases; do not trust version numbers from memory.

## 4. What must not be lost from the C# build

The rewrite must keep these behaviours, each with a test. They are the "no regression" list.

- Insertion refuses password fields and refuses when the destination cannot be verified.
- Dictated text put on the clipboard is excluded from Windows clipboard history and cloud sync; the previous clipboard is restored only if nothing else changed it.
- Settings and history writes are atomic with one backup; a corrupt file is preserved, never overwritten.
- Audio retention policies (24 hours, 7 days, 30 days, latest 50, keep) and "clear all" delete only Wren's own files and refuse junctions and symbolic links.
- Recording, recognition and file transcription are bounded (10 minutes of capture, 256 MiB input) and cancellable at every stage, including with Esc.
- IPC is limited to the current Windows user and session, denies network access, bounds message size and has read/write deadlines.
- CLI: strict option parsing, nonzero exit with a reason on stderr for every failure, export collision protection, `--` to end options.
- Exports: TXT, Markdown, SRT, WebVTT, JSON with real timestamps.
- Review before insert; copy-only mode; per-app formatting categories; spoken punctuation, self-corrections, dictionary replacements, snippets, selection transforms, developer substitutions.

## 5. Front end

Source of truth for layout, copy and states: `docs/proposal/wren-ui-prototype.html` (published at https://claude.ai/artifact/C63V38NQ7KdKAM8iGPXg5b).

- Seven pages: Home, Dictation, Formatting, Vocabulary, Transcribe a file, History, Settings.
- Recording indicator states: idle (nothing on screen), listening, locked, transcribing, review, inserted, nothing heard, can't paste, no microphone.
- Tray flyout and five-step first-run setup.
- Tokens (colour, type, radius) are the `:root` block of the prototype. Fonts are the repo's Geist and DM Serif Display, bundled locally, never fetched.
- Plain TypeScript and CSS unless M5 finds a concrete need for a framework. No network requests from the UI.

## 6. Milestones

Sizes are rough guesses from reading the code, not measured. A milestone may take more than one session.

### M0. Foundations and two spikes

Scope:
- Move `native-win/`, `tests/`, `build-all.ps1`, `test.ps1` to `legacy/` (kept as reference until M8). Remove `marketing.html` and decide the fate of `marketing/` (D5).
- Restructure the Cargo workspace to the crate list in section 3. Audit the existing `crates/` code: keep what is correct in `wren-formatter` and `wren-core` as a starting point, delete the rest (model catalogue, licence code, unused `ed25519-dalek`). Fix `authors`.
- Scaffold the Tauri 2 app with the prototype's tokens and an empty shell window; app manifest with per-monitor-v2 DPI awareness.
- `wren-core`: error type, logging, version, data-folder resolution (`%LOCALAPPDATA%\Wren`, `--data-dir`).
- CI on `windows-latest`: `cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace`, Tauri build. Linux job for the platform-neutral crates. Commit `Cargo.lock`.
- **Spike A, speech engine.** Compare candidate on-device engines on the same recordings for accuracy, time to first partial, time to final, memory, model size and licence. Write the result to `docs/rewrite/decisions/engine.md` with a recommendation.
- **Spike B, indicator window.** Prove a top-most, non-activating, per-monitor window that is still exposed to screen readers, as either a Tauri window or a native one. Record the choice.

Done when: CI is green on both jobs; an empty Wren window opens on Windows at 100% and 200% scaling; both spike write-ups exist and the owner has picked an engine.
Closes: R21, S6 (manifest and version parts).

### M1. Formatter, storage and exports (all testable on Linux)

Reference: `legacy/native-win/FormattingEngine.cs`, `CoreModels.cs`, `CliProgram.cs`.

Scope:
- Build the formatter test corpus first: at least 300 table-driven cases in a data file, including every example in findings F1 to F6 with the *corrected* expected output, non-English and Turkish-locale cases, and idiom protection.
- Port and fix the formatter. Literal replacement for user text; anchored whole-utterance selection commands; self-correction cues that need a pause marker; exact snippet matches before fuzzy; relative fuzzy thresholds; developer substitutions only in code contexts; protected snippet expansions; trace of rules applied.
- `wren-store`: settings and vocabulary (JSON, atomic, backup, clamped ranges, recovery to defaults with the bad file kept), history (SQLite with search, paging, per-item delete, automatic pruning), retention policies, optional DPAPI encryption behind a trait so it compiles on Linux.
- Export writers with cue sanitising and escaping.

Done when: the corpus passes; store tests cover corruption, permission failure, retention and the junction check; no `unwrap` on I/O paths.
Closes: F1 to F6, S3, S4, R11, R18, R19, I6 (cue part).

### M2. Audio and speech

Reference: `legacy/native-win/NativeServices.cs` (`AudioCaptureAndSpeechEngine`).

Scope:
- Capture on a dedicated thread; devices identified by endpoint ID; "follow Windows default" as the default; clean recovery when a device disappears mid-recording; live input level.
- `SpeechEngine` trait with streaming partials and final result, cancellation, and a fake engine for tests. Implement the engine chosen in M0. Model files verified by hash before use.
- File transcription with decoding of WAV and, through Media Foundation, MP3, M4A and MP4 audio; progress reporting; cancellation.
- Start and stop cues that cannot be recorded.

Done when: unit tests pass with the fake engine; on Windows, the manual checklist passes (default and non-default mic, unplug during recording, Bluetooth headset, 10-minute cap, cancel during transcription).
Closes: R12, R13, R15; gaps 1, 2 and 5.

### M3. Shortcut, session state machine and insertion

Reference: `legacy/native-win/Program.cs` (hook and session), `NativeServices.cs` (`ContextAndInsertionService`).

Scope:
- Hook thread that swallows the configured key, with install-failure reporting and a watchdog that re-installs. One key enum shared with the UI. Default Right Ctrl. Hold, hold + lock, tap-to-toggle. Pause.
- `wren-session` state machine against traits, fully unit-tested with fakes, including silence auto-stop in locked sessions and the session time limit.
- Target capture: window, process, focused element, password and elevation checks, optional context text. Track the last non-Wren foreground window.
- Insertion: wait for modifiers to be released, paste with `SendInput`, tolerant clipboard snapshot and restore, typed-text fallback, and a defined outcome for every failure (text kept on clipboard and in history, indicator shows why).
- Post-insert correction observer that works in non-empty fields.

Done when: state-machine tests cover every transition and failure; Windows manual checklist passes (US and a layout with AltGr; Notepad, Word, Excel, a browser, Windows Terminal, an elevated window, a password field; clipboard holding text, an image, files, an Excel range).
Closes: R1, R2, R3, R5, R6, R7, R14, R16 (focus part), R20, S7.

### M4. Recording indicator

Scope: build the indicator per the prototype and Spike B. All nine states driven by the session state. Appears on the monitor of the focused window. Review editor that can take focus and returns it. Live caption from engine partials. Animations stop when hidden and honour reduced motion.

Done when: every state is reachable from a debug menu and from real use; Narrator announces state changes; keyboard-only review works; correct on two monitors with different scaling.
Closes: R10, R16, R17, U6.

### M5. App window, tray and first-run setup

Scope: the seven pages wired to real data and settings; tray icon with idle, recording and paused states; flyout that opens next to the tray on any taskbar edge; five-step setup that actually tests the microphone and key; start with Windows; live health checks; honest empty states; virtualised history list.

Done when: every control in the prototype either works or has been removed; no hard-coded status; accessibility pass (Narrator, keyboard only, high contrast, 100 to 250% scaling, window resized to minimum); UI smoke tests in CI.
Closes: R4, R8, R9, R22, U1 to U5, U7 to U9; gaps 3 and 4.

### M6. CLI, IPC and Explorer integration

Reference: `legacy/native-win/CliProgram.cs`, `RuntimeServices.cs`.

Scope: `wren-cli` with `transcribe`, `status`, `start`, `stop`, `toggle`, `cancel`; exit codes that reflect the reply; staged outputs committed at the end; single instance; named pipe with current-user ACL, owner verification and identification-level impersonation; "Transcribe with Wren" Explorer verb.

Done when: the legacy regression checks for CLI and IPC have Rust equivalents and pass in CI.
Closes: S5, I5, I6.

### M7. Installer, signing and updates

Scope: per-user NSIS installer and an MSI; adds the CLI directory to the user PATH without expanding existing entries; clean uninstall that leaves user data unless asked; code signing wired into CI (certificate supplied by the owner); update mechanism per D4; SHA-256 of release artefacts.

Done when: install, upgrade and uninstall pass in a disposable Windows profile, including a PATH that contains `%VARIABLES%`; signed build verifies.
Closes: S1, S2, S6, I1 to I4.

### M8. Hardening and release

Scope: first run every manual checklist put off by earlier milestones (`docs/rewrite/checklists/`: M2, M3, M4, M5 and M6 so far) and fix what fails; full manual matrix (Windows 10 and 11, two layouts, USB and Bluetooth mics, two monitors, Office, browser, terminal, elevated window); performance budgets (idle CPU near zero, time from release to text, memory); 8-hour soak with the shortcut; security pass over IPC, file handling and the updater; delete `legacy/`; rewrite `README.md` and `docs/validation.md`; tag 2.0.0.

Done when: every ID in Appendix A is marked closed with evidence, and section 4 has a passing test per line.

### Order

```
M0 ─► M1 ─┬─► M2 ─┐
          ├─► M3 ─┼─► M4 ─► M5 ─► M7 ─► M8
          └───────┴─► M6 ──────────┘
```

M2 and M3 can run in parallel after M1. M5 can start against fakes once M1 is done. M6 needs M3.

## 7. Verification limits to plan around

- Local Windows sessions can compile, run tests, launch the app and drive it. They cannot supply speech or eyes: each Windows-facing milestone ends with a manual checklist (a few minutes) for the owner.
- Linux cloud sessions can build and test M1 and the state machine in M3 only. Do not use them for M2, M4, M5 or M7.
- CI on `windows-latest` is the shared check that the tree builds and tests pass from a clean machine.

## 8. Status

| Milestone | State | Session / commit | Carry-over |
| --- | --- | --- | --- |
| M0 Foundations and spikes | done | 2026-11-28, local Windows session, branch `m0-foundations` | Done and run on Windows: legacy move, `marketing.html` removed (`marketing/` kept, D5), workspace restructured to the section 3 crates (`wren-core` and a trimmed `wren-formatter` kept; old model catalogue, LLM prompt/guards, licence and `ed25519-dalek` code deleted; authors fixed), `wren-core` (error, logging, version, data folder, `--data-dir`), Tauri 2 shell with prototype tokens and bundled fonts, PerMonitorV2 manifest and version resource, CI workflow, Spike B (`decisions/indicator.md`, Tauri window, 9/9 checks pass), Spike A (`decisions/engine.md`: recommends sherpa-onnx with Parakeet TDT 110M bundled and Parakeet 0.6B v2/v3 as downloads; no Windows Speech fallback), CI green on both jobs on GitHub (branch `m0-foundations`). Versions: `decisions/toolchain.md`. Engine picked by the owner: sherpa-onnx, Parakeet TDT 110M bundled, 0.6B v2/v3 optional (D2). Marked done by the owner on 2026-11-28. **Not verified:** the window at 200% scaling. It was checked at 100% only (by the agent and by the owner; both monitors at 100%), so the 200% check moves to the M5 accessibility pass (100 to 250%). Notes for M2: pin the `sherpa-onnx-sys` prebuilt archive by SHA-256 (its build script downloads it without a hash check); default to 2 engine threads; measure live captions by re-decoding with the bundled model. Notes for M1: `wren-formatter` test `test_numbers_currencies_and_initialisms` already failed before M0 and is `#[ignore]`d (F6); the crate allows `clippy::unwrap_used` until it is ported. For M4: Narrator announcements, two monitors, review focus (see `decisions/indicator.md`). |
| M1 Formatter, storage, exports | done | 2026-11-28, local Windows session, branch `m1-formatter-store-exports`, commit `87fdf98` | CI green on both jobs on GitHub for `87fdf98` (run 46220845159): Windows (fmt, clippy, tests, Tauri build) and Linux (clippy and tests for the platform-neutral crates, including the symlink and read-only-folder tests). The same checks also ran locally on Windows. The branch is not merged to `main` yet. **Formatter** (`wren-formatter`, one entry point `format`): corpus of 471 table-driven cases in `tests/corpus.json`, written before the rules, all passing; it fails if a finding group shrinks below 10 cases or the total below 300. Covers F1 to F6 and S3 with corrected output, German, French, Spanish and Turkish-locale cases. A 20,000-input robustness test checks for panics and leaked internal marks. Closed: F1 (selection commands must be the whole utterance), F2 (a cue needs a pause: engine punctuation, a dash, a removed filler, or `PAUSE_MARKER`), F3 (file names stop at stop words; workspace names win), F4 (fuzzy terms off by default and relative to length; exact snippet before fuzzy; user text protected from later rules), F5 (developer substitutions only in `ExactWords`; fillers per language), F6 (numbers, times, years, ordinals, money; capitals after a full stop; literal "period"/"comma"; case rules follow the spoken language, never the system locale), S3 (user text is literal). **Store** (`wren-store`): `SettingsFile` (settings and vocabulary in one JSON file, atomic replace, one backup; damaged file moved aside and defaults used; invalid values reset one by one; ranges clamped; unknown keys dropped once, R11 and R19), `Store` = `History` (SQLite: paging, search, app filter, per-item delete, pruning past 10,000 entries, damaged database kept and replaced, R18) + `Recordings` (five retention policies, clear all, only `wren-<id>.wav[.enc]`, refuses linked folders; junction test ran with a real junction). Encryption (S4): XChaCha20-Poly1305 data key wrapped by a `KeyProtector`; the DPAPI implementation is `crates/wren-app/src/dpapi.rs` and its tests ran against real DPAPI. **Exports** (`wren_store::export`): TXT, Markdown, SRT, WebVTT, JSON with cue sanitising and escaping (I6 cue part). **Decisions made here, say if you want them changed:** fuzzy term correction is opt-in; "three dots" is no longer a punctuation phrase; "nine out of ten" becomes "9 out of 10", not "9/10"; "pounds" is never converted to £; one to nine stay words unless a unit follows; a user's term, replacement or snippet is never recased, even at the start of a sentence. **For M2:** `Store::add(entry, Some(wav_bytes))` keeps audio; segments are `wren_core::TranscriptSegment`; the engine may insert `wren_formatter::PAUSE_MARKER` at word-timing gaps. **For M3:** `dictation.shortcut_key` is still a string, replace it with the shared key enum; build options with `Formatting::options_for(process, language)`; pass workspace files in `FormatInput` (R20); when `privacy.keep_history` is off do not call `Store::add`; store calls block, keep them off the UI thread. **For M5:** show `LoadNotice` and `Store::recovered_from` with "restore backup / reset"; open the store with `Dpapi` when `privacy.encrypt` is on and call `Store::set_encryption` when it changes; the prototype's Formatting sample has no pause before "scratch that", so the real formatter leaves it alone and the sample text needs a comma; vocabulary import and export are not built. **For M6:** exports are renderers only; staged file writes and collision protection (I5) are still to do. |
| M2 Audio and speech | done | 2026-11-28, local Windows session, branch `m2-audio-speech`, PR #3. CI green on both jobs on GitHub (run 46308184920), including the real-engine tests with `WREN_REQUIRE_MODEL=1`. Marked done by the owner on 2026-11-30 with the manual checklist deferred. | **Manual checklist not run yet:** the owner deferred `docs/rewrite/checklists/m2-audio-speech.md` on 2026-11-30. It must be run before M8 at the latest; until then R12, R13 and R15 are closed by code and automated tests only, and real-voice accuracy, hearing the cues, unplugging, Bluetooth and the full 10-minute cap on a real microphone are unchecked. **Done and run on Windows:** `wren-audio`: WASAPI capture on its own thread (shared mode, Windows converts to 16 kHz mono), devices by endpoint ID with full names, "follow the Windows default" as the default, device loss (invalidated or 2 s without packets) either continues on the new default or ends with `DeviceLost` keeping the audio so far, live level every 50 ms, 10-minute cap, cancel; start and stop cues synthesised and played through WASAPI, with `CueGate` muting capture until the start cue has finished plus 120 ms, and the stop cue played only after capture stops; WAV reader (PCM 8/16/24/32, float 32/64, extensible) and writer; windowed-sinc resampler; Media Foundation decoding of MP3, M4A, MP4 and compressed WAV on a decode thread; 256 MiB input limit; `FakeMicrophone`. `wren-speech`: `SpeechEngine` trait with cancellation, `SharedEngine`, model catalogue (bundled Parakeet TDT 110M, optional 0.6B v2 and v3) with per-file size and SHA-256 checked before every load, long audio cut at quiet points into pieces of at most 25 s, `LiveTranscriber` (partials by re-decoding the last 6 s every 0.7 s, skips rounds while the engine is busy), file transcription with progress, cancellation between pieces and subtitle-sized segments from real word times, `Recognition::text_with_pauses` (inserts `PAUSE_MARKER` at 600 ms gaps for F2), `FakeEngine`, and the sherpa-onnx engine (`sherpa` feature). `wren-core`: `CancelToken` and 12 new error variants with messages and next steps. `wren-audio` joins the Linux job. Tests: 32 + 5 (Media Foundation) in `wren-audio`, 27 + 3 (real engine via `wren-speech-tool`) in `wren-speech`; full workspace clippy and tests pass locally with `--all-features`; Linux-target clippy is clean for the three crates (Linux tests not run here). On this PC: both microphones listed and recorded, unknown endpoint refused, MP3 and non-ASCII model path transcribed. **Closes (manual confirmation deferred, see above):** R12 (device loss tests with the fake; no callback re-queue), R13 (endpoint IDs, untruncated names, seen on Windows), R15 (`CueGate` tests; owner to listen), gaps 1, 2, 5. **Decisions made here, say if you want them changed:** sherpa-onnx is linked as DLLs, not statically (the static build needs a newer MSVC than VS 2019 Build Tools and mixes C runtimes; details in `decisions/engine.md`); the live-caption window is 6 s, not the whole recording (cost table in `engine.md`); following the default device switches devices mid-recording rather than stopping. **For M3:** start capture with `CaptureOptions { microphone: MicrophoneChoice::from_setting(..), cue_gate }` and play `Cue::Start` with the same gate when `dictation.sound_cues` is on, `Cue::Stop` after `Recording::stop`; `max_session_seconds` maps to `max_duration` (clamped to 10 min); feed `CaptureEvent::Audio` to `LiveTranscriber::push`; final text is `wren_speech::recognize` then `text_with_pauses(PAUSE_GAP_MS)` into the formatter; `captured.wav_bytes()` goes to `Store::add`; silence auto-stop (R14) can use `CaptureEvent::Level`. Verify and load the model on a worker at startup (0.5 s + 1.1 s in release). **For M5/M6:** file transcription is `transcribe_file` with a `FileProgress` callback; the CLI should reuse it; the About screen must show `ModelSpec::attribution` (CC BY 4.0). **For M7:** bundle `sherpa-onnx-c-api.dll` and `onnxruntime.dll` beside `wren.exe` (Windows 11's own `System32\onnxruntime.dll` is incompatible and crashes the engine if found first) and the bundled model in `<install>\models\parakeet-tdt-110m-en`; add the model download (archive URL and hash are in the catalogue). `wren-app` does not link the engine yet, so the current installer is unaffected. |
| M3 Shortcut, session, insertion | done | 2026-11-30, local Windows session, branch `m3-shortcut-session-insert`. Marked done by the owner on 2026-11-30 with the manual checklist and the hands-off Notepad test deferred to M8. | **Manual checklist not run yet:** the owner deferred `docs/rewrite/checklists/m3-shortcut-session-insert.md` (uses `wren-dictate-tool`, since the app does not dictate until M4/M5) and the hands-off Notepad test to M8. Until they pass, every Windows behaviour below is closed by code and automated tests only. **Done:** `wren-core`: `ShortcutKey` (one enum for settings, hook and UI; ids like `right_ctrl`, labels, virtual keys, a warning for Right Alt and Right Shift; R3) and 8 new error variants for the shortcut and insertion refusals. `wren-store`: `dictation.shortcut_key` is now `ShortcutKey`; unknown names such as the legacy "F23 (Copilot)" reset to Right Ctrl. `wren-input`: platform-neutral `Filter` (swallows the key down and up, and AltGr's fake Left Ctrl, R2; a second key within 500 ms is a chord: dictation is dropped and the key replayed so Right Ctrl+C still works; Esc swallowed only while dictating; Copilot key masks Win so Start does not open; pause passes everything; Wren's own keystrokes tagged and ignored), and on Windows `KeyboardHook` on its own high-priority thread with checked install and a watchdog that probes the hook right after real input and re-installs it (R1). `wren-insert`: platform-neutral `Target`, `verify` (same window, process, focus window and UI Automation element; refuses password fields, elevated apps and anything it cannot verify), the `deliver` procedure with an outcome for every failure (copy-only; refuse with text on the clipboard; wait 1.5 s for modifiers then release them, R6; poll 400 ms for focus to settle, R16 focus part; paste with Ctrl+V or Ctrl+Shift+V in terminals; typed fallback when the clipboard is locked, R5 and gap 7), `files_from_title` (R20), correction detection that works in non-empty fields (R22 part), and fakes. On Windows: UI Automation capture (runtime ID, password flag, selection, 120 characters before the cursor), elevation by integrity level (S7), app name from the version resource, a tolerant clipboard snapshot (skips unreadable and GDI-handle formats, 64 MiB cap, R5), text excluded from clipboard history and cloud sync, restore after 1 s only if the clipboard is unchanged, `SendInput` paste and Unicode typing, a foreground tracker for the last non-Wren app (R7), the correction observer, all on one insert thread with a message-only clipboard owner, and a 10 s insert timeout. `wren-session`: pure `Machine` (Idle, Listening hold/locked, Transcribing, Review, Inserting, Inserted, Failed with NothingHeard / Microphone / Recognition / NotInserted{text, on_clipboard, saved}; hold, hold-and-lock, tap-to-toggle; silence stop from the moment of locking, R14; session limit; settings frozen per dictation; pause; retry and paste-from-Wren; shortcut health in the status) and the threaded `Session` driver (microphone, live captions, cues, recognition, formatting with per-app rules and window file names, insertion, history, correction watch). Tests: 44 state-machine tests, 9 threaded driver tests with fakes and a real history database (15 repeated runs green), 15 filter, 22 insertion (procedure, verification, corrections, title files), plus store and core tests. fmt, clippy (`--workspace --all-targets --all-features`) and all tests pass locally; Linux-target clippy clean for wren-core, -formatter, -audio, -input and -insert (wren-session and wren-store need a Linux C compiler for SQLite; CI covers them). **Run on Windows here:** the real hook test (install, key down/up, own keystrokes ignored, re-install, pause); target capture against Notepad (window, `Notepad.exe`, app name "Notepad", focused element, not password, not elevated); a real paste into Notepad (the line was visible on screen); `wren-dictate-tool` loading the model, installing the hook and exiting cleanly. **Not verified:** the rest of the Notepad round-trip test (`cargo test -p wren-insert -- --ignored --test-threads=1`): reading the text back failed while the owner was using the PC, and one earlier run hung for over 2 minutes at an unknown step (the insert timeout was added after); rerun it with hands off the PC. No real speech, real key presses, other apps, clipboard types, AltGr, elevated window or password field were tried. CI has not run on this branch yet. **Decisions made here, say if you want them changed:** a single tap in hold-and-lock mode is "nothing heard" (a double tap locks; legacy locked on one tap); a tap under 0.3 s in hold mode is "nothing heard"; a locked session where no voice is heard stops after 10 s; "voice" is input above about -36 dBFS; if focus moved, Wren refuses rather than pulling focus back (legacy did `SetForegroundWindow`); the previous clipboard is restored after 1 s (legacy 0.4 s); window-title file names replace "files in Wren's own folder"; a correction must be similar relative to word length ("Bob" to "Robert" is not one); a retry after "Couldn't paste" does not change the history entry, which stays "not inserted". **For M4:** render `Status`; review sends `Command::ApproveReview`/`CopyReview` and must hand focus back to the target (verification waits 400 ms); `Update::Partial` and `Update::Level` feed the indicator; "Try pasting again" is `Command::RetryInsert`, dismiss is `Command::Dismiss`; the indicator must never take focus outside review. **For M5:** wire `Session` into `wren.exe` the way `wren-dictate-tool` does (hook, `WindowsInserter`, `WasapiMicrophone`, sherpa engine, store); this links the engine DLLs into the app, so bundle them then (M2 note for M7); key picker from `ShortcutKey::ALL`, `label`, `warning`; tray pause is `Command::SetPaused`; paste from history and the flyout is `Command::PasteText` (R7); show `ShortcutHealth`; `Update::Correction` is the "remember this spelling" offer. **For M6:** CLI `status`, `start`, `stop`, `toggle`, `cancel` map onto `Status` and `Command`. |
| M4 Recording indicator | done | 2026-11-30, local Windows session, branch `m4-recording-indicator`. Marked done by the owner on 2026-11-30 with the manual checklist deferred to M8. | **Manual checklist not run yet:** the owner deferred `docs/rewrite/checklists/m4-recording-indicator.md` to M8 (Narrator by ear, two monitors at different scaling, real speech and live captions, real review/locked/can't paste/no microphone, reduced motion, high contrast). Until it passes, R16 (review part), R17 (scaling part) and U6 (announcements) are closed by code, automated tests and the check script only. **Done:** `wren-hud` (platform-neutral, joins the Linux job): `view` maps every `Status` to what the indicator shows (nine prototype states plus inserting and engine failure; idle shows nothing; message and next step, never a code; text kept visible when it could not be pasted; key hints only where the key really works; one screen-reader sentence per state); `controller` decides show, update, hide, take and return focus (only review takes focus, and focus goes back before the review's command so insertion's 400 ms focus check passes; inserted and "nothing heard" dismiss themselves after 2.6 s and 5.2 s; level and caption only reach the page while listening); `place` puts it in the work area of the focused window's monitor at that monitor's scale for all seven positions and three sizes; `preview` is a stand-in session for the debug menu; `windows` finds the focused monitor and moves focus without faking key presses. `wren-app`: the indicator window (Spike B options, opaque, Windows 11 rounded corners when floating) on its own HUD thread; the page `ui/src/indicator.{html,css,ts}` from the prototype (live level bars, timer, live caption from engine partials with the newest two words bold, review editor with Enter and Esc, reduced-motion and forced-colours styles, animations and timers stopped when hidden); the debug menu in the main window (`--debug-indicator`, on in debug builds: every state, a 3 s delay, position and size); `--hud-demo` and `--hud-echo` for checks; and real dictation in `wren.exe` behind the `dictation` feature (hook, microphone, engine, insertion and history wired like `wren-dictate-tool`). Closing the main window exits the app (no tray yet). Tests: 42 in `wren-hud`, 1 in `wren-app`; fmt, clippy (`--workspace --all-targets --all-features`) and all workspace tests pass locally. **Run on Windows here:** `docs/rewrite/checklists/m4-indicator-check.ps1` passed 29/29 with the target on the primary monitor and 30/30 with it on the second monitor (both at 100%): shown without taking focus, top-most, never activated, inside the target monitor's work area, clicks keep focus, a button click reaches Wren, review takes focus into its text box, takes typing and Enter, sends the edited text and returns focus to the target, inserted and nothing heard hide themselves, every state's sentence readable by UI Automation. Real use with the engine and the real microphone, Right Ctrl injected by a script: Listening, Transcribing, "Didn't catch anything" (quiet room) and its auto-hide; Esc while held hid it. Screenshots of three states compared with the prototype for layout. **Not verified:** Narrator speaking, real speech and live captions, monitors at other scales, reduced motion, high contrast, elevated foreground apps. **Decisions made here, say if you want them changed:** the indicator's Undo (prototype) and "Check microphone", "Use Windows default" and "Open text" buttons are left out until something real backs them (M5 can add the microphone ones); copy-only delivery shows "Copied to the clipboard" for 4 s; a typed fallback says so; when the dictated text is neither on the clipboard nor in history it stays on the indicator until dismissed, but there is no Copy button yet (text in a window that never takes focus cannot be selected) — M5 should add one; the `dictation` feature is off by default so the installer keeps working until the engine DLLs are bundled. **For M5:** make `dictation` the default and bundle `sherpa-onnx-c-api.dll`, `onnxruntime.dll` and the bundled model (M2 note for M7 moves here); send `Msg::Settings` when indicator position or size change; show engine-load and settings errors (logged only now); the "remember this spelling" offer (`Update::Correction`) is only logged; the tray replaces "closing the window exits". |
| M5 App window, tray, setup | in progress (code done; manual checklist and CI pending) | 2026-11-30, local Windows session, branch `m5-app-tray-setup` (not pushed; CI has not run on it). | **Manual checklist not run yet:** `docs/rewrite/checklists/m5-app-tray-setup.md` (real speech, Narrator by ear, high contrast, 100 to 250% scaling including the 200% check carried from M0, two monitors, Windows 10 taskbar edges, a real sign-in). **Done:** `wren-app` is now the real tray app. `state.rs`: one shared state (settings, history, engine, session status, insertion, notices, correction offers); every change is announced as `wren:changed` and pages re-read. Settings are changed by merging a partial tree, checked with `Config::normalize`, saved, and applied to the session, indicator (`Msg::Settings`), theme, Run key, encryption (`Store::set_encryption` with DPAPI) and retention (also hourly). `commands.rs`: every page's calls (history paging/search/app filter/delete/clear/replay as WAV bytes/per-day stats, formatter preview, vocabulary import/export, file transcription with progress/cancel/five save formats, microphones and a live level meter, pause, start dictating and paste into the last app (R7), start with Windows, diagnostics without dictated text, notices with restore backup). `health.rs`: Home's readiness checks, the tray badge and the tray/status text, all from measured state (U1, R22). `tray.rs` + `tray_icon.rs` + `flyout_place.rs`: tray icon with ready/recording/paused/problem badges drawn from the app icon, a tooltip rebuilt on every status change, a right-click menu, and the flyout window placed next to the icon on whichever edge and monitor the taskbar is (all four edges and negative coordinates unit-tested), closing on Esc or focus loss (R22). `startup.rs`: the HKCU Run value, read back every time, including the Task Manager switch (gap 3). `dialog.rs`: Windows' own Open/Save dialogs (tauri-plugin-dialog could not be used: its GTK dependency conflicts with Tauri's on the lock file). `mic.rs`: device list, level meter, and setup's practice recording. `transcribe.rs`, `vocab_io.rs` (CSV with formula guard, or plain lists), `smoke.rs`. Single instance (tauri-plugin-single-instance 2.5.5): a second start shows the window. Closing the window hides it to the tray; `--background` (used by the Run value) starts without the window unless setup is unfinished (U7). The main window is created after the state exists (`"create": false`), which fixed a start-up race. `dictation` is now a default feature and the installer bundles `sherpa-onnx-c-api.dll` and `onnxruntime.dll` (which `scripts/fetch-deps.ps1` now extracts from the pinned archive into `.depsin`, since Tauri checks resource paths on every build) and the four bundled model files (`bundle.resources`; the M2/M4 note for M7 moves here). `wren-store`: `History::stats_between`. **Front end** (`ui/src`, plain TypeScript): the seven pages, setup and the flyout from the prototype, with no inline styles (CSP), container-query layout down to 400×480, forced-colours and reduced-motion styles, keyboard-only use (dialogs keep focus inside and return it), accessible names on every control. The history list loads 50 at a time as you scroll and leaves off-screen rows unrendered (`content-visibility`) (R9). Deletes offer Undo and happen when the offer runs out. **Tests:** 29 unit tests in `wren-app`, plus store tests; `wren.exe --ui-smoke <report>` walks setup and every page at 1040×720 and 400×480 against the real backend (accessible names, no sideways scrolling, no sample data, a vocabulary round trip, the flyout) and is a new CI step after the Tauri build. **Run on Windows here:** fmt, clippy (`--workspace --all-targets --all-features`) and all workspace tests; the NSIS installer built (103 MB) with the DLLs and model listed in its script; the release `wren.exe` in a folder laid out like the install loaded the engine from beside itself and passed the smoke test; a second start handed over to the running copy; the smoke test passed in debug too; through UI Automation: setup by keyboard, the real microphone listed, the key check, practice recording with the real engine (quiet room: "Didn't catch anything"), Home/Dictation/Formatting/Settings with real data, a WAV transcribed and saved as SRT through the real Save dialog, the flyout opened above the tray icon, pause from the flyout updated the tooltip and status line, dark theme, start with Windows on and off (Run key written and removed), Quit (exit 0). **Not verified:** anything needing speech, Narrator, high contrast, other scales or a second taskbar edge; CI. **Found, not fixed (for M8):** with Wren's own window in front, Wren's keyboard hook receives no keys (injected Right Ctrl did nothing and the watchdog re-installed the hook every ~30 s), while a hook in another process (`wren-dictate-tool --key f24`) did get keys at the same time; other apps are unaffected. Not tried with a physical key press (checklist B2). Because of it, setup's "Try it" records with a hold-to-talk button (the prototype's design) instead of the key. **Decisions made here, say if you want them changed:** Home has no "Start dictating" button (it would dictate into Wren's own window); the flyout's does, and gives focus back to the last app first. Home's "Try it" sample became "Last dictation" from history, and "This week" became the last 7 days from history. Correction offers are kept in memory (up to 5) and shown on Home; accepting adds a replacement (or a term when only the case differs). Changing the speech model takes effect after "Restart Wren". Removed for now (listed under "Not in this build"): Check for updates (M7, D4), downloading models, the "CLI link" health pill (M6), "Add a language", mouse buttons as the key. Minimum window 400×480. The initial tray tooltip is just "Wren" because Explorer keeps it in the icon's accessible name. **Carry-over:** the indicator still has no Copy button for text that is neither on the clipboard nor in history (needs a session command and clipboard access from the HUD thread); app commands are callable from every window (no per-window command permissions yet, M8 security pass). |
| M6 CLI, IPC, Explorer | done | 2026-11-30, local Windows session, branch `m6-cli-ipc-explorer`, PR #8 (merged). CI green on both jobs on GitHub (run 46482171240). Marked done by the owner on 2026-11-30 with the manual checklist deferred to M8. | **Manual checklist not run yet:** the owner deferred `docs/rewrite/checklists/m6-cli-ipc-explorer.md` to M8 (Explorer's menu by eye, real speech through `start`/`stop`, the window coming to the front on a second start, an administrator terminal, subtitles in a player)). Until it passes, S5, I5 and I6 are closed by code, automated tests and the runs listed below only. **Done:** `wren-ipc` (protocol part platform-neutral, joins the Linux job): one JSON request and one reply per connection, each one line of at most 32 KiB, protocol version checked both ways; reads stop at the limit, a message cut short or not UTF-8 is refused, 5 s deadlines. On Windows: pipe `\\.\pipe\Wren-<SID>-<session>-<hash of data folder>`, created once with `FILE_FLAG_FIRST_PIPE_INSTANCE`, one instance, handle kept for the app's lifetime (so nobody can take the name between clients); owner set to the user, protected DACL (deny network logons, allow the user only), remote clients rejected; the client checks the pipe's owner and the server's session and connects at identification level; the server reads the client's user from its token (by impersonating at the level allowed) and its session, and refuses others (S5); all waits are overlapped I/O with deadlines, and a stop event interrupts them when the app quits. `wren-cli` (library + binary): `transcribe` (`--txt --md --srt --vtt --json`, `--out-dir`, `--force`, `--model`, `--language`, `--raw`, `-q`, `--`), `status`, `start`, `stop`, `toggle`, `cancel` (`--json`), `--data-dir`; strict parsing; exit codes 0 done, 1 failed or refused, 2 wrong command line, 3 not running (I6). Transcription runs in-process with the app's engine, model folders (`wren_speech::model::search_roots`, moved from the app), settings read without writing (`SettingsFile::read_only`) and formatting (`Config::format_segments`, now shared with the app). Outputs (I5): the whole batch is checked first (inputs, collisions between outputs and with inputs, existing files, existing `.bak`), transcribed into memory, then committed: new files never replace one that appeared meanwhile, `--force` copies the old file to `<name>.bak` (never replacing a backup) and swaps the new one in, and a failure undoes the batch. `wren-app`: the pipe replaces `tauri-plugin-single-instance` (removed) as the single-instance check, now per user, session and data folder; a second start hands over (`show`, or `open` with `--transcribe <file>`; a `--background` start only asks for the status, so start with Windows never pops the window) and lets the running copy take the foreground; `src/ipc.rs` refuses commands that cannot run (paused, busy, nothing to stop, inserting) and waits up to 3 s for the session to act, so `start` with no microphone fails; `src/explorer.rs` registers "Transcribe with Wren" for WAV, MP3, M4A and MP4 under `HKCU\Software\Classes\SystemFileAssociations\.<ext>\shell\Wren.Transcribe` (single file, repaired on every start, only by the copy using the usual data folder); the Transcribe page takes a handed-over file and waits for the model if it is still loading; a "Command line" health check (the M5 "CLI link" pill). `wren-core`: 10 new error variants. **Tests:** 18 `wren-ipc` (9 against real pipes), 20 unit + 7 binary tests in `wren-cli` (one transcribes with the real engine; CI requires it), 5 new `ipc` decision tests and a registry test in `wren-app`; every legacy CLI and IPC regression check has a Rust equivalent (mapping in the checklist). **Run on Windows here:** fmt, clippy (`--workspace --all-targets --all-features`) and all workspace tests with `WREN_REQUIRE_MODEL=1`; Linux-target clippy for `wren-core`, `wren-ipc`, `wren-formatter`, `wren-speech`; the NSIS installer built and the release `wren.exe` passed the UI smoke test (which now creates the pipe); the debug app driven by `wren-cli` with the real microphone (16 checks: refusals, start to locked, cancel, toggle, hand-over, `--transcribe`, one instance, other data folder, not running; history stayed empty, so nothing was pasted); handed-over files transcribed with Wren running and when `--transcribe` started it (a fix was needed: the page now waits for the model; 4 of 4 cold starts passed after it; one cold run straight after the fix failed and could not be reproduced in 5 later runs). **Not verified:** Explorer's real menu and the real `Software\Classes` key (only a private test key was written, to leave this PC's registry alone), a physical second start bringing the window to the front, real speech via `start`/`stop`, an elevated `wren-cli`. CI runs as the built-in Administrator, so the pipe test there also covers an SDDL account alias. **Decisions made here, say if you want them changed:** outputs are `<name>.<ext>` (legacy `.wren.txt`/`.wren.json`); a batch is all or nothing; `--mode` is replaced by `--raw`, and legacy `settings` and `--run-self-tests` are dropped; `cancel` with nothing in progress succeeds, `stop` when not listening fails; `start` dictates into the app that has focus, and the text is pasted only if that app still has focus at the end (M3 rule), so `start`/`stop` suit hotkey tools rather than a focused terminal; the Explorer item is always added (no setting) and one file at a time; Ctrl+C during transcription ends the CLI with nothing written. **For M7:** install `wren-cli.exe` beside `wren.exe` (it needs the two engine DLLs and `models\` there) and put that folder on the user PATH; the uninstaller must delete the four `...\shell\Wren.Transcribe` keys; the "Command line" health check could also say whether `wren-cli` is on the PATH. **For M8:** security pass over the pipe and `Open` requests (any file the user can read is transcribed and shown, never written). |
| M7 Installer, signing, updates | not started | | |
| M8 Hardening and release | not started | | |

## 9. Decisions (settled 2026-11-28)

| # | Decision | Outcome |
| --- | --- | --- |
| D1 | UI shell | Tauri 2. |
| D2 | Speech engine and model delivery | sherpa-onnx (picked 2026-11-28 from `decisions/engine.md`). Bundled: Parakeet TDT 110M int8 (English). Optional downloads: Parakeet TDT 0.6B v2 (English) and v3 (multilingual). One small model is bundled in the installer so dictation works offline on first run; larger models are an optional download. Revisit only if the spike contradicts this. |
| D3 | Windows Speech as a fallback engine | Not included. Spike A: the bundled model ran over 25x faster than real time on 2 threads; confirm on a real low-end PC in M2 or M8. |
| D4 | Updates | Signed in-app update check that policy can disable. |
| D5 | Marketing | Keep `marketing/` and fix it in M8; delete `marketing.html` in M0. |
| D6 | Minimum OS | Windows 10 22H2 and Windows 11, x64. ARM64 after 2.0. |
| D7 | Policy controls for managed PCs | After 2.0. |

## Appendix A. Findings to close

Full detail with file and line references: `docs/proposal/wren-review-and-plan.html`.

Reliability
- R1 Hook shares the UI thread and can be silently removed; install result unchecked.
- R2 Trigger key is not swallowed (AltGr, menu focus, Start menu, Caps Lock).
- R3 F23 option never matches.
- R4 Embedded fonts freed while in use; mostly not rendered.
- R5 Unreadable clipboard format aborts insertion.
- R6 Paste sent while user modifiers may still be held; legacy `keybd_event`.
- R7 Flyout "Paste" targets the flyout.
- R8 Add buttons stack controls behind old ones.
- R9 Control and font leaks; unpaged history.
- R10 Modal error boxes with codes on the dictation path.
- R11 Corrupt or out-of-range settings prevent startup.
- R12 Microphone failure leaves capture stuck; re-queue inside callback.
- R13 Microphone stored by index; names truncated.
- R14 Tap-locked sessions never auto-stop on silence.
- R15 Start beep is recorded; no stop cue.
- R16 Indicator cannot be activated for review; 50 ms focus restore.
- R17 Primary screen only; always-on timer; region leak.
- R18 History rewritten in full on the UI thread; hard stop at 16 MiB.
- R19 Legacy wake-word value makes every settings change throw.
- R20 Workspace files read from Wren's own directory.
- R21 No log, version resource or manifest.
- R22 Stale tray text; flyout dismissal; correction observer only works in empty fields.

Security and privacy
- S1 Installer flattens `%VARIABLES%` in the user PATH.
- S2 Uninstall trusts the registry location; tests can remove a real install.
- S3 User replacement text used as a regex replacement pattern.
- S4 History and recordings unencrypted.
- S5 Pipe client does not verify the server.
- S6 Unsigned, no manifest.
- S7 Elevated targets fail without explanation; unregistered `wren://` advertised.

Installer and CLI
- I1 Trailing backslash in `--dir`. I2 Silent uninstall reports success early; uninstaller opens the install wizard. I3 Uninstall order and rollback; foreign shortcut aborts install. I4 Setup wizard blocks, no progress, poor contrast, not DPI-aware. I5 Output name collisions and partial batches. I6 Unsanitised subtitle cues; IPC commands always exit 0.

Formatter
- F1 Selection transform fires on "list"/"bullet" anywhere. F2 Self-correction cues need no pause. F3 Greedy spoken filenames. F4 Fuzzy correction and snippet precedence; expansions re-processed. F5 "get" to "git" in prose; German "er" deleted. F6 Number, capitalisation, idiom and locale gaps.

UI and UX
- U1 Invented status and data. U2 Not responsive or DPI-aware. U3 Not accessible. U4 Lists are add-only; no per-app rules screen; history lacks search, replay, delete. U5 Disabled controls for missing features. U6 Indicator always on screen, no processing or error states. U7 One-screen "wizard"; settings opens on every launch. U8 Implementation jargon and inaccurate labels. U9 No primary action hierarchy; static tray icon; marketing page defects.

Feature gaps
- 1 Live captions. 2 Modern speech engine. 3 Start with Windows, pause, custom key. 4 Per-app rules editor, vocabulary import/export, history search. 5 More input formats. 6 Enterprise controls and packaging. 7 Typed-text fallback.
