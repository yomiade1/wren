# Wren for Windows

> **Wren 2.0 is being rebuilt in Rust (Tauri 2).** The plan and status are in [docs/rewrite/PLAN.md](docs/rewrite/PLAN.md); build commands and tool versions are in [docs/rewrite/decisions/toolchain.md](docs/rewrite/decisions/toolchain.md). The C# app described below now lives in `legacy/` as a behaviour reference only: run its scripts as `legacy\test.ps1` and `legacy\build-all.ps1`. This README is rewritten in milestone M8.

## Legacy C# build (reference only)

Wren is a Windows desktop dictation application with a CLI for PCM WAV transcription. The legacy implementation is `legacy/native-win/`, built with C# and .NET Framework. Version 1.7.5 is a development build; a signed release and interactive acceptance testing are still required before distribution.

## Supported behavior

- Hold Right Alt to record; release to transcribe. A quick tap latches hands-free recording. Escape cancels recording, processing, or review.
- The selected microphone supplies both the saved recording and speech-recognition input. Recognition runs locally through an installed Windows Speech recognizer **after recording stops**. This build does not provide streaming captions.
- Choose an installed speech language in Models & Language. Missing languages and unsupported legacy models produce actionable errors.
- Deterministic cleanup, spoken punctuation, dictionary replacements, optional fuzzy vocabulary correction, snippets, selection transforms, and per-app formatting rules. “Polished” means additional layout rules; it does not invoke an LLM. Verbatim still applies configured vocabulary, snippets, punctuation and developer substitutions.
- Insertion verifies the original process, window, focused control, and password status. If Windows cannot verify the destination, insertion stops and review retains the transcript. Copy-only mode remains available.
- Clipboard restoration snapshots available formats and restores only while Wren still owns the clipboard sequence. If a format cannot be read, insertion fails rather than discarding it. Clipboard interoperability still requires acceptance testing in your applications.
- WAV transcription exports TXT, JSON, Markdown, SRT, and VTT with recognized phrase positions. There is no audio/video decoder or speaker diarization.

External ASR models, downloadable model installation, GPU routing, LLM refinement, translation, automatic language detection, wake words, automatic voice activation, mouse triggers, startup registration, media-volume controls, and commercial license enforcement are **unavailable**. Their old controls are removed or disabled. Existing unsupported configuration is preserved; use **Models & Language → Use supported Windows Speech settings** to explicitly select the implemented path. The previous settings remain in `settings.json.bak` after saving.

The current informational website is `marketing/index.html`.

## Build and test

Requirements: Windows x64, .NET Framework desktop assemblies including System.Speech and UI Automation, and Visual Studio Build Tools with Roslyn C#. The scripts discover Build Tools through `vswhere`, or accept `-Compiler <absolute csc.exe path>`. No dependencies or system tools are installed automatically.

```powershell
.\test.ps1
.\build-all.ps1 -OutputDirectory .\dist-dev
```

Tests compile the production C# sources and exercise storage, malformed inputs, exports, IPC cancellation/deadlines, and the packaged installer. Installer tests pass `--no-integrations` and do not change your registry, PATH, shortcuts, microphone, or clipboard. Test output is kept under `.test-output/` for inspection. The JavaScript prototype is not used to validate the desktop formatter.

The builder stages all artifacts, checks every compiler exit code, and refuses to overwrite existing output. It does not depend on an unbuilt HTML artifact. Development builds are unsigned. Release builds require a trusted code-signing certificate with a private key in `Cert:/CurrentUser/My`:

```powershell
.\build-all.ps1 -Release -SigningThumbprint YOUR_CERTIFICATE_THUMBPRINT -OutputDirectory .\dist-release
```

The builder signs the application and CLI before embedding them, signs the installer, verifies signature status, and outputs SHA-256 hashes. Signing contacts the configured timestamp service. A certificate is not included in this repository. Never commit private keys, executables, generated distributions, or user data.

## CLI

```powershell
wren transcribe interview.wav --txt --srt --vtt --md --json
wren transcribe interview.wav --language en-US --model windows-speech-builtin --mode clean
wren transcribe interview.wav --srt --force
wren status
wren start
wren stop
wren cancel
wren --run-self-tests
wren transcribe interview.wav --data-dir C:\WrenData
```

Inputs must be uncompressed PCM WAV, up to 256 MiB. Invalid, unsupported, missing, and unrecognized audio produces an error, never sample text. Export collisions fail before processing the batch. `--force` explicitly permits replacement and retains a `.bak` copy. Unknown options and unsupported model selections fail. `--` ends option parsing for filenames beginning with a dash. CLI errors print a reason to stderr and return a nonzero status, including inaccessible storage.

The GUI background app must be running for IPC commands. IPC is restricted to the current Windows user, session and selected data directory, denies network access, bounds requests to 32 KiB, and applies read/write deadlines. Command responses beginning with `ACCEPTED_` acknowledge scheduling; they do not claim that recognition or insertion completed. Query status separately. Browser URI activation is not registered by the installer.

## Privacy, recovery, and limits

Settings, transcript history, and opted-in WAV recordings are stored in `%LOCALAPPDATA%\Wren`, or the explicit `--data-dir`. Audio recording storage is off by default. Data is ordinary local files, not encrypted by Wren; Windows account and disk protection apply. Exported files and `.bak` copies remain until you delete them.

Disabling context awareness prevents reading field text, selections, titles, and workspace filenames. Minimal UI Automation identity/password checks remain necessary for safe insertion. Correction observation is disabled with context awareness. Wren does not read password-field values.

Settings/history use atomic replacement and one backup. Invalid JSON is preserved and reported rather than overwritten. Recover the `.bak` file or move the damaged file aside explicitly. Storage access failures return an actionable error instead of an unhandled runtime exception. Histories are bounded to 16 MiB; export or clear history when full.

Audio retention runs at startup, on settings changes, and after dictation. Policies include 24 hours, 7 days, 30 days, latest 50, and explicit retention. “Clear All History” deletes Wren-produced recordings, current transcript history, and its backup. It preserves unrelated files and rejects junctions/symbolic links for the recording directory. Personal data is deliberately retained by uninstall; clear it in the app first if desired.

Microphone PCM is bounded to ten minutes. The session timer defaults to 180 seconds (the legacy `HandsFreeIdleTimeoutSeconds` setting is now a maximum session duration). Recognition has a ten-minute processing deadline and supports cancellation. Review retains original text, actual audio duration, destination, and recording path.

## Installation and removal

In the setup wizard, keep the default installation folder, type another path, or click **Browse...** to choose or create a dedicated folder. The selected folder is used for the application, CLI, shortcuts, and uninstall registration.

```powershell
.\Wren-Setup-1.7.5.exe --silent --no-launch --dir C:\Apps\Wren
.\Wren-Setup-1.7.5.exe --silent --uninstall --dir C:\Apps\Wren
# File-only operation, without registry, PATH or shortcut integration:
.\Wren-Setup-1.7.5.exe --silent --no-launch --no-integrations --dir C:\Apps\Wren
```

Use an empty dedicated directory, or an installation with a Wren ownership manifest. Close Wren before upgrade or removal. The installer never kills processes by name. Payload replacement and configuration changes roll back on failure; failed rollback retains staging files and reports their location. Previous binaries and configuration are backed up for recovery. Integration adds the exact CLI directory to user PATH, registers WAV-only Explorer transcription and Installed Apps, and creates shortcuts. Registrations owned by another installation are not overwritten.

Uninstall verifies the manifest, removes owned files and matching integrations, removes the exact PATH entry, and preserves unrelated files. Changed payloads are retained with an explicit error so you can repair or preserve them before retrying. Launching the installed uninstaller copies a small helper to the Windows temporary directory so the installed executable can be removed after the launcher exits; the helper may remain in temporary storage. For synchronous silent-uninstall exit status, run the original setup executable from outside the installation directory.

Legacy builds without ownership manifests are not automatically overwritten or removed. Preserve their directory and data before migration. Legacy `wren://` and wildcard Explorer registrations are not installed by this version; inspect any old registration's executable path before removing it manually.

## Release acceptance still required

Automated checks do not establish real microphone accuracy, desktop focus behavior, every clipboard format, elevated/custom-editor compatibility, multi-user isolation, or a signed installer lifecycle. Verify those in a disposable Windows 10/11 environment before publishing a release. See [docs/validation.md](docs/validation.md) for the executed checks and remaining acceptance scope.
