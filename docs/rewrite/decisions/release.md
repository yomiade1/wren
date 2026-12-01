# Installers, signing and updates (M7)

Written 2026-11-30 in the M7 session. Covers S1, S2, S6, I1 to I4 and D4. Revised the same day in M8 after the security pass (`security.md`): "Protecting the signing keys" is new, and the release workflow, the WebView2 step and two installer checks changed.

## What gets installed

| | Per-user NSIS setup (`Wren_<version>_x64-setup.exe`) | Per-machine MSI (`Wren_<version>_x64_en-US.msi`) |
| --- | --- | --- |
| Who | Anyone, no administrator rights | Administrators deploying to a PC |
| Folder | `%LOCALAPPDATA%\Programs\Wren` | `%ProgramFiles%\Wren` |
| `wren-cli` on the PATH | `<install>\bin` on the user PATH, written by `wren.exe --installer installed` | `<install>\bin` on the system PATH, written by Windows Installer (`installer/wix-fragment.wxs`) |
| Updates itself | Yes (`src/updates.rs`) | No: updates come from whoever deployed it |
| Scripted uninstall | `QuietUninstallString`: `"<install>\uninstall.exe" /S /INPLACE _?=<install>` (add `/DELETEAPPDATA` to delete the data folder) | `msiexec /x <msi or product code> /qn` |

Layout of the install folder: `wren.exe`, `sherpa-onnx-c-api.dll`, `onnxruntime.dll`, `models\parakeet-tdt-110m-en\*`, `uninstall.exe` (NSIS), and `bin\wren-cli.exe` alone, so only the CLI is on the PATH: not the engine DLLs (another program could pick them up) and not `wren.exe`. `wren-cli.exe` delay-loads the engine DLL and points the loader one folder up (`crates/wren-cli/build.rs`, `load_engine_library`), which also keeps Windows 11's incompatible `System32\onnxruntime.dll` from being used. Both executables link the VC runtime statically, so no Visual C++ redistributable is needed.

The data folder `%LOCALAPPDATA%\Wren` is never inside the install folder. Tauri's default NSIS folder is `%LOCALAPPDATA%\<product>`, which is exactly Wren's data folder, so Wren has its own NSIS template (`crates/wren-app/installer/installer.nsi`): Tauri 2.13's template with every change marked `WREN:`. Re-apply them when Tauri is updated.

### Uninstall order and what is removed

Before any file is removed (I3), the uninstaller runs `wren.exe --installer uninstall [--delete-data]` (`crates/wren-app/src/install.rs`), which works from that `wren.exe`'s own folder, never from a path read from the registry (S2):

- the PATH entry for this copy's `bin` (other entries kept byte for byte, `%VARIABLES%` unexpanded, value type kept: S1);
- "Transcribe with Wren" for each audio type, only where it points at this `wren.exe`;
- the start-with-Windows value, only where it starts this `wren.exe` (Tauri's template deletes it unconditionally);
- with "Delete app data" or `/DELETEAPPDATA`: `%LOCALAPPDATA%\Wren`, refused if that folder is itself a junction or link; links inside it are removed, never followed.

The NSIS uninstaller also removes the remembered install folder (`HKCU\Software\The Wren authors\Wren`), which Tauri's template keeps unless app data is deleted. An update (`/UPDATE`, used by the in-app updater) skips all of this.

The WebView2 runtime, when a PC does not have it, is installed by Microsoft's bootstrapper carried inside the installer (`embedBootstrapper`), not downloaded by an installer script at install time.

A folder name with `;` or `%` in it is refused (the directory page's Next button stays disabled, and the install section stops): `<install>\bin` goes on the PATH, where `;` would split the entry and `%NAME%` would be expanded. Deploy the MSI to Program Files, its default: it puts `<install>\bin` on the system PATH, and a folder that ordinary users can write to would hand them a system PATH entry.

`/D=` with a trailing backslash is normalised (I1). A drive root is never used: NSIS ignores `/D=` naming one and installs to the usual folder, the directory page will not accept one, and the install section refuses one as a last check. The NSIS wizard is DPI-aware (PerMonitorV2), uses Windows' own dialog colours, shows progress and runs installation off the window thread (I4); the manual checklist covers how it looks.

## Signing (S6)

The bundler calls `scripts/sign.ps1` for every binary it packages (`wren.exe`, `bin\wren-cli.exe`, the engine DLLs when they are unsigned), for `uninstall.exe`, and for both installers. It signs with SHA-256 and an RFC 3161 timestamp, trying `WREN_SIGN_TIMESTAMP_URLS` in order, twice each, so one timestamp server being down does not fail a release.

Configure one of:

- `WREN_SIGN_THUMBPRINT`: a certificate in the Windows certificate store. The release workflow imports it from the secrets `WREN_SIGN_PFX_BASE64` (the `.pfx`, base64) and `WREN_SIGN_PFX_PASSWORD`.
- `WREN_SIGN_COMMAND` (repository variable): any command that signs the file whose path is appended, for a certificate held in a cloud HSM. Publicly trusted code-signing certificates issued since June 2023 must keep their key in hardware, so a `.pfx` may not be available; services such as Azure Artifact Signing or DigiCert KeyLocker provide a signtool-compatible command.

Without either, files are left unsigned and the build says so, except on a release tag, where it fails. **The owner has not supplied a certificate yet.** Until then, CI signs every build with a throwaway self-signed certificate that it trusts on the runner only, and checks every signature with `Get-AuthenticodeSignature`. That shows the wiring works end to end. It does not show SmartScreen reputation, which needs the real certificate.

## Updates (D4)

`tauri-plugin-updater` 2.14.1, used only from Rust (no window can call it directly).

- **Where**: `https://github.com/yomiade1/wren/releases/latest/download/latest.json`, which GitHub resolves to the newest published release that is not a pre-release. `scripts/write-update-manifest.ps1` writes it.
- **What is trusted**: the installer's minisign signature, checked against the public key in `tauri.conf.json`. `requireSignedVersion` makes the signature name the version, so an attacker who controls the manifest cannot replay an older signed installer as a "new" one.
- **When**: only when the person presses Check for updates, or daily (first two minutes after start) if they turn on `general.check_for_updates`. **Off by default**, because the product promise is that nothing leaves the PC unless the person asks.
- **How**: the signed NSIS installer runs with `/P /UPDATE` (progress only, no questions), replaces the files, keeps the PATH, Explorer verb and start with Windows, and starts Wren again. Wren refuses to start an update while dictating or transcribing a file.
- **Limits**: 30 seconds to get an answer to "is there an update?", 30 minutes for the download. Whether Wren is dictating or transcribing is asked before the download and again before the installer starts. The release notes shown are plain text, at most 600 characters.
- **Turned off** for: policy `DisableUpdates` = 1 (it must be a DWORD; a value of another type is ignored) under `HKLM\SOFTWARE\Policies\Wren` or `HKCU\SOFTWARE\Policies\Wren`; MSI installs; copies not installed by an installer (development builds). Settings says which and why, and shows no update controls (U5).

### The updater key

Generated 2026-11-30 with `tauri signer generate`, **without a password**. The private key is at `%USERPROFILE%\.wren-release\wren-updater.key` on the owner's PC and nowhere else: not in the repository and not on GitHub.

That key is the only thing between "can change `latest.json`" and "can run code on every installed copy", and an installed copy trusts it for good. A key with no password in one file is too easy to lose to a backup or to malware. Nothing has been released, so replacing it is free. **Before the first release, replace it** (release checklist, R1):

```powershell
node ui\scripts\tauri.mjs signer generate -w $env:USERPROFILE\.wren-release\wren-updater-2.key   # asks for a password
```

Put the contents of the new `.pub` file in `tauri.conf.json` (`plugins.updater.pubkey`), keep an offline copy of the key and keep the password somewhere else, and delete the old key file.

If the key is lost, installed copies can never be updated again and need a manual reinstall. If it leaks, replace the public key in `tauri.conf.json` and ship a release signed with the old key that contains the new one.

### Protecting the signing keys

The release job runs in a GitHub environment called `release`. The workflow names it; the protection is set on GitHub and is the owner's to do (release checklist, R2):

1. Settings › Environments › `release`: add a required reviewer, and under deployment branches and tags allow only `main` and `v*`.
2. Store the secrets **in that environment**, not at repository level: `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, and the certificate (`WREN_SIGN_PFX_BASE64`, `WREN_SIGN_PFX_PASSWORD`, or the variable `WREN_SIGN_COMMAND`). A repository-level secret can be read by a workflow file on any branch; an environment secret only by a job that the environment's rules let through.

What the workflow does on its side:

- **Compiles before any secret exists.** `build-installer.ps1 -CompileOnly` runs every dependency's build script and the front-end build with no secret in the environment and no certificate in the store. Signing and packaging (`-BundleOnly`) come after.
- **Updater key on tags only.** A run started by hand never gets the updater key, so it cannot produce a file that installed copies would accept as an update. (`requireSignedVersion` ties a signature to a version number, not to a commit: a signed build of other code with the same version would be accepted.)
- **Certificate on tags, and on runs started by hand from `main`**, so signing can be rehearsed before a release (checklist M7, check D). A run from any other branch builds unsigned installers.
- **No shared cache** of the installer tools in this job. `ci.yml` caches them; a cache can be written by any branch.

## Cutting a release

1. Set `version` in the root `Cargo.toml` (the only place it is typed) and merge.
2. `git tag v<version>` and push the tag. `.github/workflows/release.yml` checks the tag matches the version, builds and signs both installers and the update signature, runs `scripts/test-installer.ps1` on the runner, and creates a **draft** release with the setup, its `.sig`, the MSI, `latest.json` and `SHA256SUMS.txt`.
3. Check the draft, then publish it. Publish as a normal release (not a pre-release) for installed copies to see it.

## Decisions made here (say if you want them changed)

- Updates are checked only on request, or daily when turned on; off by default.
- MSI installs never update themselves; the per-user setup is the one that does.
- The MSI's version is the numeric part of the workspace version (`2.0.0-alpha.1` is packaged as `2.0.0`). Windows Installer compares only three parts anyway, and the MSI allows same-version upgrades, so pre-releases of one version replace each other.
- `wren-cli.exe` lives in `<install>\bin`, alone, and only that folder goes on the PATH.
- Silent installs create a desktop shortcut unless `/NS` is passed (Tauri's default).
- The NSIS uninstaller started from Settings › Apps still runs from a copy in `%TEMP%` (NSIS's normal behaviour, needed to delete itself). Scripts should use `QuietUninstallString`, which runs in place, waits, and returns the real exit code.
