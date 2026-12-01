# Security pass (M8)

Done 2026-11-30 in the M8 session: a read of the command pipe, file handling, the updater and the installer steps, by a reviewer that had not written the code, followed by fixes. Each fix has a test where a test is possible; where it has none, the table says so.

Who Wren defends against: other accounts and other sign-in sessions on the same PC, a sandboxed (low-integrity) program running as the same person, anyone on the network, hostile files handed to the app or the CLI (audio, settings, history, vocabulary), someone in the path of the update download, and web content inside Wren's own windows. It does not defend against a program already running as the same person with full rights: that program can read the person's files and keys directly.

No finding let another account read dictated text or run code. The findings were about availability, about the release keys, and about keeping promises the app makes ("encrypted", "nothing dictated in the log").

## Found and fixed

| What was wrong | Fix | Evidence |
| --- | --- | --- |
| Another account could make a pipe with Wren's (predictable) name first. Wren then took it for a running copy, failed to hand over to it, and exited without a word. | When the pipe that holds the name is not owned by this person in this session, Wren starts anyway; the "Command line and Explorer" health check says why they cannot reach it. `crates/wren-app/src/main.rs` (`PIPE_NAME_TAKEN`). | By reading; the squatting itself needs a second account and was not run. |
| Every window, including the recording indicator that sits over other apps, could call every app command (paste, history, settings, update). | `window_may_call` in `main.rs`: the indicator window may call only `hud_*`, and no other window may call those. | Test `the_indicator_window_may_only_call_its_own_commands`. The release app, started in the tray, loaded all three windows with no refused command in its log. CI's UI smoke test passed with the guard (run 46578740177). The indicator check has not been re-run with it (the PC was in use). |
| A reviewed dictation could be written to the log at debug level (`Command`'s `Debug` printed the text). | `Command` has a hand-written `Debug` that prints lengths only (`wren-session/src/machine.rs`). The indicator demo, whose text is a sample, prints it separately for its check script. | By reading. `docs/rewrite/checklists/m4-indicator-check.ps1` was changed to read the new lines and has not been re-run. |
| The 30-second limit for "is there an update?" also covered the download of the installer (over 100 MB): most connections could never update. | 30 s for the check, 30 minutes for the download (`updates.rs`). | By reading the plugin; a real download from GitHub is checklist item R6. |
| "Not while dictating" was checked before the download only; the install could close Wren in the middle of a dictation that started meanwhile. | Asked again when the download has finished; if busy, nothing is installed and the update stays on offer. | By reading. |
| Release notes come from the update server, not from the signed installer, and were shown in full. | Plain text, first 600 characters. | By reading. |
| Turning encryption on or off stopped at the first recording it could not convert: the rest stayed as they were, new recordings kept the old scheme until restart, and Settings still said "encrypted". | The switch takes effect for new data as soon as the history text is converted; each recording is tried; with encryption on, anything still in the clear is sealed when the store is opened. | `opening_with_encryption_seals_what_an_interrupted_switch_left`, `one_unreadable_recording_does_not_stop_the_switch`. |
| After switching encryption on, old readable text could remain in the database file's free pages (the test hid this by compacting the file itself). | `set_cipher` compacts the file when turning encryption on; the test no longer does. | `encrypted_history_hides_text_on_disk_but_still_searches`. |
| "Clear history" left `history.db.corrupt-<time>` copies of a damaged database, which can hold readable text. | `Store::clear` deletes them. | `clear_also_deletes_kept_copies_of_a_damaged_history`. |
| A hostile `history.db` could carry a view or trigger. | `trusted_schema = OFF` and SQLite's defensive mode on every connection. | All history tests pass with both set. |
| A large or crafted vocabulary file froze the app (one pass over the whole file per line, and a quadratic duplicate check under the settings lock), and enough imports made the settings file too big to load, which discards the settings at the next start. | Limits: 5,000 entries per list, 200 characters per term or trigger, 20,000 per replacement or snippet, 2 MB in all; set-based duplicate checks; the file's size is checked before it is read. | `a_huge_or_hostile_list_is_bounded_and_quick` (200,000 lines in under 5 s; it took minutes before), `vocabulary_limits_bound_what_is_kept`. |
| Saving a transcript or vocabulary from the app wrote through a fixed temporary name beside the target: an existing file or link of that name was overwritten or followed. | The store's `atomic_write` (new, randomly named file). | Covered by the `files.rs` tests of `atomic_write`. |
| `wren-cli`, when its engine library was not where it should be, asked Windows for it by name, which also searches the current folder and the PATH. | Loaded only by full path from beside `wren-cli.exe` or the folder above; otherwise an error. | `transcribes_with_the_real_engine` (the real load path); the missing-library case by reading. |
| `wren-cli --force` on an output path that is a link copied whatever the link pointed at into `<name>.bak`. | A link at an output path is never replaced. | `a_link_is_never_replaced_even_with_force` (runs where the account can create a symbolic link; otherwise it reports itself skipped). |
| `wren-cli` logged the failing file's path at warning level; the log keeps paths at debug level. | Code at warning, text at debug. | By reading. |
| A sandboxed program running as the same person could probably connect to the pipe read-only and hold it busy for five seconds at a time. | The pipe carries a medium integrity label that refuses reads and writes from below. | `pipe_is_owned_by_the_user_and_denies_the_network` reads the label back from the real pipe. A low-integrity client was not run. |
| The clipboard snapshot copied each format before checking the 64 MB limit. | Size checked before copying. | By reading. |
| The in-place uninstall ran `ping` by bare name from `%TEMP%`. | Runs from the system folder with the full path to `ping.exe`. | Installer test in CI (quiet uninstall), run 46578740177. |
| An install folder with `;` or `%` in its name would split the PATH entry or be expanded by Windows. | The installer refuses such a folder (directory page and install section). | Installer test in CI, run 46578740177: `Wren;Dir` and `Wren %TEMP% Dir` refused with exit code 2. The wizard's folder page was not tried. |
| The MSI's WebView2 step downloaded a bootstrapper to `%TEMP%` at install time and ran it (as SYSTEM when deployed that way). | `embedBootstrapper`: the bootstrapper is inside the installer. | Installer builds with it; install on a PC without WebView2 not run. |
| The release workflow gave the signing keys to every build script and would sign any branch run by hand. | Compile first with no secrets present (`build-installer.ps1 -CompileOnly`), then package and sign; the updater key is used on release tags only, the certificate on tags and manual runs from `main`; the job runs in a `release` environment; no shared tool cache in that job. | The compile/package split built both installers on this PC. The workflow itself runs only on GitHub and has not run since the change. |

## For the owner before the first release

These cannot be done from a coding session. They are in the release checklist (`docs/rewrite/checklists/m8-release.md`, part R).

1. **Updater key.** It was made without a password and sits in one file. Nothing is released, so replacing it costs nothing: make a new key with a password, put the new public key in `tauri.conf.json`, keep an offline copy, delete the old file. Steps in `release.md`, "Protecting the signing keys".
2. **GitHub environment.** Create the `release` environment, move the signing secrets into it, require a reviewer, and limit it to `v*` tags and `main`. Until then the workflow change alone does not stop another branch's workflow from reading repository-level secrets.
3. **MSI location.** The MSI puts `<install>\bin` on the system PATH. Deploy it to Program Files (the default). A folder ordinary users can write to would give them a system PATH entry they control.

## Looked at and left as it is

- **Sealed data has no context binding.** Someone who can already write the data folder could swap one encrypted row or recording for another. That takes the same rights as reading the key.
- **The update address is tied to the GitHub repository name.** Renaming or transferring the repository stops update checks. Taking over the name could only show "update available"; installing still needs the key.
- **`DisableUpdates` must be a DWORD.** A value of another type is ignored (updates stay as configured). Documented in `release.md`.
- **`--ui-smoke`, `--hud-demo` and `--debug-indicator` work in release builds.** CI uses the first on the release build. None is reachable through Explorer or the pipe; they need the person to start Wren that way.
- **The engine and model files under `.deps` are trusted once fetched.** They come from hash-pinned archives; this only matters for a release built on a developer PC, which is not how releases are made.

## Checked and found sound

Command pipe: owner is the person, protected access list (deny network, allow the person only), one instance created with first-instance-only, remote clients rejected, the server reads the client's account and session from its token before handling anything, the client checks the pipe's owner and session before sending a byte and connects at identification level, messages capped at 32 KiB while reading, five-second deadlines, replies carry state and never dictated text. `Open` needs an absolute path to an existing file with a supported extension, goes only to the main window, and the transcript leaves only through a Save dialog.

Windows and commands: content security policy without inline script, only bundled pages, page text escaped, `open_place` limited to a fixed list, Windows' own file dialogs, no window can call the updater plugin directly.

Store: settings read is size-capped and a damaged file is moved aside, never overwritten; writes are atomic; history SQL is parameterised with secure delete; recordings accept only `wren-<id>.wav[.enc]`, refuse a linked folder and skip linked files; XChaCha20-Poly1305 with a fresh nonce per item and a key wrapped by DPAPI for the Windows account. Encrypted: dictated text (both forms) and recordings. Not encrypted: app names, times, counts, model name, settings, vocabulary, logs.

CLI outputs: the whole batch is planned before any work, collisions compared without case, new files never replace one that appeared meanwhile, backups never replaced, failures rolled back.

Audio: header sizes widened before arithmetic, channel and rate ranges checked, reads bounded per call, 256 MiB limit checked before opening, decoder output sanitised.

Models and libraries: every model file is checked against a size and SHA-256 compiled into the program before loading; `wren.exe` loads the engine from its own folder.

Updater: HTTPS, signature checked after download and again before install, the signed version must match the offered one (no replay of an older installer), test overrides ignored in release builds, checks only on request or daily when turned on, never for MSI installs.

Installer steps: every step works from the running `wren.exe`'s own folder, never a registry path; the PATH is read and written unexpanded with its type kept; the Explorer item and the start-with-Windows value are removed only where they point at this copy; the data folder is deleted only on request and never through a link.

Logging: no error carries dictated text; log calls record codes, counts, states and device names; the diagnostics text has no dictated text or audio. Clipboard: dictated text is marked to stay out of clipboard history and cloud sync, and the previous content is put back only when nothing else changed the clipboard.

## Not reviewed

The keyboard hook, the password and administrator checks before insertion (both covered by tests and the manual checklists), the unmodified parts of Tauri's installer template, `scripts/test-installer.ps1`, and the insides of sherpa-onnx, ONNX Runtime and Media Foundation.

## Not verified

- The installer changes (no `;` or `%` in the folder, the in-place uninstall command, the embedded WebView2 bootstrapper) were installed only on the CI runner (run 46578740177, 91 checks passed), not on this PC: the installer test deletes `%LOCALAPPDATA%\Wren`. The runner already has WebView2, so the embedded bootstrapper was not exercised.
- The release workflow has not run on GitHub since it was changed.
- Nothing here was tried from a second Windows account or a low-integrity process.
