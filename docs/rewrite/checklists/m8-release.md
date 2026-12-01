# What is left before Wren 2.0.0 (milestone 8)

**Status:** not run yet. Written 30 November 2026.

## In short

- Everything a computer can check has been checked and passes. The record is in
  `docs/validation.md`.
- What is left needs a person: speaking, listening, looking, a second PC, and the
  code-signing certificate. This page lists all of it in one place, in the order that wastes
  the least time.
- Wren must not be tagged 2.0.0 until parts A to D pass and part R is done.
- **Time needed:** about 3 hours at the PC spread over the six checklists, one overnight
  run, and the release steps.

Write the result of each line in the tables: **Pass**, **Fail** or **Skipped**, with a short
note about anything odd. If something fails, copy what was on screen into the note, and the
last lines of the log (`%LOCALAPPDATA%\Wren\logs`, or the test folder's `logs`).

## Before you start

Use the installers from the latest green CI run on `main` (the **wren-installers** artifact),
or build them here:

```
powershell -File scripts\fetch-deps.ps1
npm ci --prefix ui
powershell -File scripts\build-installer.ps1
```

The older checklists were written while Wren was being built and some start a development
build with `cargo run`. For the release, do them with the **installed** Wren wherever the
checklist allows it; that is the thing people will get.

## Part A. The six checklists, on this PC

Do them in this order. Each has its own results table; put the overall result here.

| # | Checklist | About | What changed since it was written |
| --- | --- | --- | --- |
| A0 | Four scripted checks, hands off, nothing else running (they click and press keys in their own windows): `powershell -File docs\rewrite\checklists\m8-own-window-key-check.ps1`, `powershell -File docs\rewrite\checklists\m4-indicator-check.ps1` (and again with `-Screen 2`), the UI smoke test (command in `ci.yml`, step "UI smoke test"), and `powershell -File scripts\measure-performance.ps1`. | 10 min | The computer could not run these at the end of milestone 8 because the PC was in use. The first was changed after its last run (it uses the F13 key now). Each prints PASS or FAIL lines. |
| A1 | `m7-installer-signing-updates.md`, checks A to C | 30 min | Install first, so the rest runs on the installed copy. The setup now refuses a folder with `;` or `%` in its name: try one once (`C:\Temp\Wren;test`) and check it is refused with a clear message. |
| A2 | `m5-app-tray-setup.md` | 40 min | Check B2 (the key while Wren's own window is in front) was a known failure. It is fixed and passes with a scripted key press; confirm with a real one. |
| A3 | `m4-recording-indicator.md` | 30 min | "Couldn't paste" now has a **Copy** button when Wren could not put the text on the clipboard (hard to provoke by hand; the tests cover it). |
| A4 | `m3-shortcut-session-insert.md` | 40 min | Step 3 (the computer's Notepad test) found four faults, now fixed, but its last runs were not clean because the PC was in use: **run it 20 times first, with nothing else running and hands off** (`1..20 | % { cargo test -p wren-insert -- --ignored --test-threads=1 2>&1 | Select-String 'test result' }`); every line should say `ok. 2 passed`. If a paste is still lost now and then, stop and say so: that is a fault to fix before release. The checks can be done with the installed Wren instead of `wren-dictate-tool`; the lines it printed are now what the indicator shows. Check 8 (your clipboard comes back) and check 6 (other apps) matter most: three faults in exactly this area were found and fixed in milestone 8. |
| A5 | `m2-audio-speech.md` | 30 min | Uses `wren-speech-tool`; unchanged. Checks 4 to 7 (unplugging, Bluetooth, the 10-minute limit) cannot be done any other way. |
| A6 | `m6-cli-ipc-explorer.md` | 15 min | Unchanged. With the installed Wren, check A needs no development build. |

| # | Result | Notes |
| --- | --- | --- |
| A0 Scripted checks | | |
| A1 Installers | | |
| A2 App window, tray, setup | | |
| A3 Recording indicator | | |
| A4 Key and pasting | | |
| A5 Microphone and speech | | |
| A6 Command line and Explorer | | |

## Part B. The wider matrix

The checklists above cover one PC. These lines are what else the plan asks for. Each one is a
few minutes with the installed Wren: dictate two sentences and watch the indicator.

| # | What | How | Result | Notes |
| --- | --- | --- | --- | --- |
| B1 | **Windows 10 22H2** | Install on a Windows 10 PC or virtual machine. Setup, one dictation into Notepad, the tray panel with the taskbar at the top, left and right, a file transcription. Notepad there is the old one; Windows 11's Notepad is where milestone 8's paste faults showed. | | |
| B2 | **A second keyboard layout** | Checklist M3, check 9 (German, AltGr). | | |
| B3 | **USB microphone** | Checklist M2, checks 1, 4 and 5. | | |
| B4 | **Bluetooth headset** | Checklist M2, check 6. | | |
| B5 | **Two monitors at different scales** | Checklist M4, check E, and M5, check E3 and E5. | | |
| B6 | **Word, Excel, Outlook** | Dictate into a document, a cell (selected, then in edit mode), and a new email's body. After each, press Ctrl+V somewhere else two seconds later: what you had copied before comes back, not the dictation. | | |
| B7 | **A browser** | A search box, a multi-line box (a comment or an email), and the address bar. | | |
| B8 | **A terminal** | Windows Terminal and the old console window. Words arrive as spoken, without a capital or a full stop. Do not press Enter. | | |
| B9 | **An app running as administrator** | Checklist M3, check 7.2. | | |
| B10 | **A slow PC** | On the slowest PC you expect people to use (decision D3): dictate a 10-second sentence five times and read the times as in part C. If text takes more than about two seconds to appear after you let go, say so; the answer may be a smaller model or a note in the requirements. | | |

## Part C. Speed with a real voice

The computer measured start-up, idle processor use and memory (`docs/validation.md`). It
cannot speak, so the time from letting go of the key to text is yours to measure.

1. With the installed Wren running, dictate five sentences of about 5, 10 and 30 seconds into
   Notepad.
2. Open the newest file in `%LOCALAPPDATA%\Wren\logs` in Notepad. For each dictation there are
   two lines:

   ```
   recognised session=3 audio_ms=9800 stop_ms=12 recognise_ms=410
   insertion finished session=3 insert_ms=130 outcome="delivered"
   ```

   `recognise_ms` plus `insert_ms` is the wait after letting go. No dictated text is in the
   log.
3. Write the numbers down. Target: under one second for a 10-second sentence on this PC.

| # | Result | Notes (audio length → recognise + insert, in ms) |
| --- | --- | --- |
| C1 Release to text, this PC | | |
| C2 Release to text, slow PC (B10) | | |

## Part D. Eight hours of the key

Leave the PC alone overnight with:

```
powershell -ExecutionPolicy Bypass -File scripts\soak.ps1 -Hours 8
```

It presses and releases the key every 20 seconds in its own small window (about 1,400
times), checks each time that Wren listened and came back, and writes memory, handles and
threads to a file. It never presses the key while another window is in front. In the
morning the last lines say whether every check passed. To include recognition and pasting,
add `-PlayWav` with a speech recording and leave the speakers on.

The script has never been run end to end (the PC was in use during milestone 8). Try it for
ten minutes first: `powershell -ExecutionPolicy Bypass -File scripts\soak.ps1 -Minutes 10 -EverySeconds 10`.

| # | Result | Notes (rounds, memory at start and end, hook put back how often) |
| --- | --- | --- |
| D1 Eight-hour soak | | |

## Part R. Releasing

Only when A to D pass.

| # | Step | Done |
| --- | --- | --- |
| R1 | **Replace the updater key with one that has a password.** `node ui\scripts\tauri.mjs signer generate -w $env:USERPROFILE\.wren-release\wren-updater-2.key` (it asks for a password; keep the password in a password manager, not beside the key). Put the new public key (the `.pub` file's contents) in `crates/wren-app/tauri.conf.json`, `plugins.updater.pubkey`. Keep an offline copy of the key. Delete the old `wren-updater.key`. Nothing has been released, so no installed copy depends on the old key. | |
| R2 | **Protect the keys on GitHub.** Settings › Environments › `release` (the workflow already names it): add yourself as required reviewer; under deployment branches and tags allow `main` and `v*` only. Add the secrets **to that environment**, not to the repository: `TAURI_SIGNING_PRIVATE_KEY` (the key file's contents), `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, and the certificate (`WREN_SIGN_PFX_BASE64` and `WREN_SIGN_PFX_PASSWORD`, or the variable `WREN_SIGN_COMMAND` for a certificate held by a signing service). | |
| R3 | **Certificate rehearsal.** Actions › Release › Run workflow, on `main`. Download **wren-release-build**. Checklist M7, check D: the setup, `wren.exe` and `bin\wren-cli.exe` show your organisation and a timestamp under Properties › Digital Signatures. | |
| R4 | **Version.** Set `version = "2.0.0"` in the root `Cargo.toml` (the only place), merge to `main` with CI green. | |
| R5 | **Tag.** `git tag v2.0.0` on that commit and push the tag. Approve the `release` environment when GitHub asks. The workflow builds, signs, installs and uninstalls on the runner, and makes a **draft** release. | |
| R6 | **A real update, before publishing 2.0.0 widely.** The updater has only ever been tried against a test server on this PC. Publish a `v2.0.0-rc.1` first (same steps with that version; publish the draft as a normal release, not a pre-release, so it is "latest"), install it, then release 2.0.0 and use Settings › Check for updates in the rc: it finds 2.0.0, downloads it (over 100 MB), installs and restarts. Then delete the rc release. Checklist M7, check E. | |
| R7 | **Publish** the 2.0.0 draft. Check the SHA-256 sums on the release page against `SHA256SUMS.txt`. | |
| R8 | **Website.** `marketing/index.html` says "Wren 2.0 has not been released yet" and has no price. Change both when they are true. | |

## What the computer did in milestone 8

For reference; you don't need to repeat these. Details and numbers are in
`docs/validation.md`.

- Found why the key did nothing with Wren's own window in front, fixed it, and wrote a check
  that failed before the fix and passes after (`m8-own-window-key-check.ps1`).
- Ran the hands-off Notepad test that had been put off. It failed about half the time, for
  four separate reasons, all real and all fixed: your previous clipboard was never put back;
  a paste sent the instant the clipboard changed was sometimes lost (7 of 24 in Windows 11's
  Notepad); now and then an insertion did not start until it timed out; and the typed
  fallback garbled text in Notepad. It then passed 20 runs of 20; later runs of an extended
  version were disturbed because the PC was in use, so a clean run is line A4 above.
- Had the pipe, file handling, updater and installer steps reviewed for security and fixed
  what was found (`docs/rewrite/decisions/security.md`).
- Measured start-up, idle processor use and memory (with a game running on the PC, so the
  times are pessimistic), and wrote the soak script. The soak was not run, not even briefly.
- Added the Copy button the indicator lacked.
- Removed the old C# app from the tree, rewrote the README, the validation record and the
  website.

Not done by the computer, and why: anything spoken or heard, Narrator, how things look,
other monitors, layouts, microphones and PCs, Office, a real certificate, a real update from
GitHub, and the eight-hour run.
