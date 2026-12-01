# Checking the command line and Explorer (milestone 6)

**Status:** not run yet. Deferred to M8 by the owner on 2026-11-30.

## In short

- Milestone 6 adds `wren-cli` (transcribe files, and start or stop dictation from a script or
  a shortcut), the private channel it uses to talk to the running Wren, and "Transcribe with
  Wren" in Explorer's right-click menu for audio files.
- The computer already checked what it could on this PC (see the end). What is left needs a
  person: looking at Explorer's menu, speaking, and an administrator terminal.
- **Time needed:** about 15 minutes.

Write the result of each check in the table at the end: **Pass**, **Fail** or **Skipped**,
with a short note about anything odd.

## Before you start (once)

1. Open PowerShell in the Wren folder (`cd D:\Projects\wren`).
2. If the speech files are not there yet: `powershell -File scripts\fetch-deps.ps1`.
3. Build: `npm --prefix ui run build` then `cargo build -p wren-app -p wren-cli`.

Checks B to D use a test folder so your real settings are not touched:
`$data = "$env:TEMP\wren-m6"`, and start Wren with
`target\debug\wren.exe --data-dir $data`. Check A needs Wren started **without**
`--data-dir`, because only that copy adds the Explorer menu item.

**Note for check A:** starting a development build without `--data-dir` points Explorer's
"Transcribe with Wren" at `target\debug\wren.exe`. Starting the installed Wren later points
it back. Nothing else is changed.

## The checks

### A. Explorer

1. Start `target\debug\wren.exe` (no `--data-dir`). Home's health list shows "Command line
   and Explorer" as working.
2. In Explorer, right-click a WAV file. "Transcribe with Wren" is in the menu (on Windows 11
   it may be under "Show more options"). It also appears for MP3, M4A and MP4 files.
3. Choose it. Wren comes to the front on "Transcribe a file" and transcribes that file.
4. Select two audio files and right-click: the item is not offered (one file at a time).
5. Quit Wren (tray icon › Quit Wren). Right-click a file and choose the item again: Wren
   starts and transcribes it once the speech model has loaded (a few seconds).

### B. Dictation from the command line (test folder)

1. Start Wren with `--data-dir $data`. Open Notepad and a second PowerShell window.
2. In PowerShell: `target\debug\wren-cli.exe --data-dir $data status`. It prints the state
   (`idle`) and exits with 0 (`$LASTEXITCODE`).
3. Run `Start-Sleep 3; target\debug\wren-cli.exe --data-dir $data start` and click into
   Notepad within three seconds. The indicator shows "Listening · locked". Speak a sentence.
4. Click into PowerShell, run `Start-Sleep 3; target\debug\wren-cli.exe --data-dir $data stop`
   and click back into Notepad (the same spot) within three seconds. The text appears in
   Notepad.
5. Repeat 3, but this time leave PowerShell focused when `stop` runs. Wren must not paste
   into PowerShell: the indicator says it couldn't paste and keeps the text (focus moved
   away from where listening started). This is why `start`/`stop` are meant for hotkey tools
   and scripts that do not take focus.
6. Pause dictation from the tray, then run `start`. It prints "Dictation is paused." and
   exits with 1.

### C. Second start

1. With Wren running from the test folder and its window hidden (closed to the tray), run
   `target\debug\wren.exe --data-dir $data` again. The running Wren's window comes to the
   **front** (not just flashing in the taskbar), and no second tray icon appears.

### D. Administrator terminal

1. Open PowerShell as administrator and run
   `D:\Projects\wren\target\debug\wren-cli.exe --data-dir $data status`. It reports the
   state of the Wren you started normally (exit code 0).

### E. Subtitles from the command line

1. Copy a short MP3 or MP4 with speech to a folder and run
   `target\debug\wren-cli.exe transcribe --srt --vtt <file>`. Open the `.srt` or `.vtt` in a
   video player next to the video: the captions are in time.

## Results

| Check | Result | Notes |
| --- | --- | --- |
| A. Explorer | | |
| B. Dictation from the command line | | |
| C. Second start | | |
| D. Administrator terminal | | |
| E. Subtitles | | |

## What the computer already checked (2026-11-30, this PC)

Automated tests (`cargo test --workspace --all-features`, also run in CI):

| Legacy regression check (`legacy/tests/RegressionTests.cs`, removed in M8; in git history at `e02bed9`) | Rust test |
| --- | --- |
| export refuses overwrite and explicit force preserves backup | `wren-cli` `outputs::commit_refuses_overwrite_and_force_keeps_a_backup` |
| CLI rejects unknown options and missing values | `wren-cli` `args::rejects_unknown_options_and_missing_values`, `tests/cli.rs` `bad_command_lines_exit_2_with_a_reason` |
| CLI catches unavailable storage without unhandled exception | `wren-cli` `unusable_data_folder_fails_cleanly`, `tests/cli.rs` `unusable_data_folder_exits_1` |
| CLI preflight protects an entire batch from collisions | `wren-cli` `outputs::existing_output_needs_force_and_a_free_backup_name`, `existing_output_stops_before_any_work`, `tests/cli.rs` `preflight_protects_existing_files` |
| subtitle exporters use real segment timestamps and syntax | `wren-store` export tests (M1), `tests/cli.rs` `transcribes_with_the_real_engine` |
| IPC rejects oversized messages | `wren-ipc` `rejects_oversized_messages`, `windows::oversized_request_gets_no_reply` |
| IPC rejects unterminated messages | `wren-ipc` `rejects_unterminated_messages` |
| IPC read timeout closes idle client and permits next connection | `wren-ipc` `windows::idle_client_is_cut_off_and_the_next_one_served` |
| IPC cancellation interrupts a connected read | `wren-ipc` `windows::stopping_interrupts_a_connected_read` |

New checks for the findings: S5 (`windows::pipe_is_owned_by_the_user_and_denies_the_network`,
`round_trip_with_verified_identification_level_peer`, `second_bind_reports_already_running`),
I5 (`refuses_collisions_inside_the_batch`, `failed_commit_is_undone`,
`a_file_that_appears_during_the_batch_is_not_replaced`, `failed_batch_writes_nothing`),
I6 (`control_exit_codes_follow_the_reply`, `control_commands_reach_the_app_and_exit_with_its_answer`,
and the app's `ipc` tests for when start, stop, toggle and cancel are refused). The Explorer
registry entries are tested under a private registry key (`explorer` test).

Run by hand against the real app (debug build, test data folder, real microphone, quiet
room): `status` before and after start (3, then 0 idle); `stop` while idle refused (1);
`start` reached "Listening · locked" (0) and a second `start` was refused as busy (1);
`cancel` (0, idle) and `cancel` with nothing in progress (0); `toggle` twice (locked, then
transcribing; cancelled straight away, and history stayed empty, so nothing was pasted);
a second `wren.exe` handed over and exited 0 in about 1 s with one Wren still running;
`wren.exe --transcribe <file>` handed over (0), a missing file was refused (1); another
`--data-dir` reported "not running" (3); after the app ended, `status` gave 3. A handed-over
file named `Grüße sample.wav` was transcribed (2 segments, from the log) both when Wren was
running and when `--transcribe` started it (4 of 4 cold starts after a fix). `wren-cli
transcribe` of the model's sample wrote correct text and SRT with real timestamps; `--force`
kept a `.bak`, and a second `--force` refused to replace that backup.

Not checked by the computer: Explorer's menu itself (needs eyes), focus coming to the front
on a second start, real speech through `start`/`stop`, an elevated terminal.
