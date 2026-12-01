# Validation record

What has been checked on Wren 2.0, how, and what has not. Written 2026-11-30 in the milestone 8 session, for commit `m8-hardening-release` on top of `e02bed9`. It replaces the record for the old C# app.

**In one paragraph.** The automated suite passes: 441 tests (the formatter corpus, real pipes, the real speech engine among them) and the lints. Milestone 8 ran checks that earlier milestones had put off and found seven faults, six of them in the dictation path; all seven are fixed. A security review found no way for another account to read dictated text or run code; what it did find is fixed. **Wren is not ready to tag as 2.0.0.** The checks that need a person have not been run. The PC was in use during the second half of the session, so several scripted desktop checks were not re-run on the final build, the soak was not run, and one question about pasting is open (section 7). There is no code-signing certificate, and an update has never been taken from GitHub. All of that is listed in `docs/rewrite/checklists/m8-release.md`.

Where this record says "on this PC" it means the owner's PC: Windows 11 build 26300, x64, two monitors both at 100%.

## 1. What was run

| Check | Result |
| --- | --- |
| `cargo fmt --all --check` | Clean. |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | Clean. |
| `cargo test --workspace --all-features` with `WREN_REQUIRE_MODEL=1` (the real speech model must be present and is used) | 441 passed, 0 failed, 3 ignored. The three ignored ones need an interactive desktop and are the next two rows (the third is a second Notepad check that runs with the first). |
| Formatter corpus (`crates/wren-formatter/tests/corpus.json`) | 471 cases pass: F1 27, F2 52, F3 24, F4 41, F5 49, F6 187, S3 16, general 75. The test fails if a finding has fewer than 10 cases or the total drops under 300. |
| `cargo test -p wren-insert -- --ignored --test-threads=1` (pastes and types into a real Notepad window, real clipboard) | **Not clean yet.** Before the fixes in section 2 it failed about every second run. After them it passed 20 runs of 20 with nobody at the PC. Three assertions were then added (the clipboard-history marks, and a copy made by another program being left alone). With those it passed 13 of 15 and 15 of 20, and by then the PC was in use (a game was running with the processor at about 90%, and someone was typing in other windows). Of the seven failures, two were plainly that person (the focused window held their text; an insertion was refused as "the cursor moved", as designed). The other five were a paste that did not arrive: once the first paste, four times the second of two pastes made within a second of each other. Whether that is the load, the person, or a paste still being lost when the clipboard has just changed twice is **not established**; see section 7. A run of 20 on an idle PC is owed (release checklist A4). |
| `cargo test -p wren-input -- --ignored` (installs the real keyboard hook, injects keys, removes and re-installs it, pauses) | Pass. |
| `docs/rewrite/checklists/m8-own-window-key-check.ps1` (the dictation key with another app in front and with Wren's own window in front) | Failed before the fix, passed all nine checks after it (debug build, Right Ctrl). The script was changed afterwards (it now uses F13, so it never reacts to someone typing) and **has not been run again**: the PC was in use and the script clicks and presses keys. |
| `docs/rewrite/checklists/m4-indicator-check.ps1` (every indicator state, focus, review by keyboard, both monitors) | **Not run in milestone 8** (it passed 29 and 30 checks in milestone 4). It clicks and types, and the PC was in use. One line of it changed with the logging fix (it now reads the review text from a separate line). |
| `wren.exe --ui-smoke` on the release build (setup and all seven pages at 1040×720 and 400×480, accessible names, no sideways scrolling, no sample data, a vocabulary round trip, the tray panel) | **Not run in milestone 8** on the final build, for the same reason (it opens the window and takes focus); it runs in CI. What was checked instead, silently: the release `wren.exe` started in the tray, its three windows loaded their pages, the log had no refused command, no warning and no error, and `wren-cli status` answered. That shows the new per-window command guard does not block the app's own pages. |
| `scripts/build-installer.ps1`, also as `-CompileOnly` then `-BundleOnly` | Both ways built the per-user setup and the MSI on this PC (unsigned here: no certificate). |
| The same lint for the Linux target, on the crates that can be built for it from this PC (`wren-core`, `-formatter`, `-audio`, `-input`, `-insert`, `-ipc`) | Clean. The others need a Linux C compiler (SQLite); CI's Linux job builds and tests them. |
| `scripts/measure-performance.ps1` | Section 3. |
| `scripts/soak.ps1` | Section 4. |
| CI on GitHub | Last green run on `main` before this work: 46542900374 (Windows: lints, tests, signed installers with a test certificate, install/upgrade/uninstall on the runner, UI smoke; Linux: the platform-neutral crates). Milestone 5's branch was green too (46459605304). Milestone 8's branch (PR #11) was green: run 46578740177 (Windows: lints, 441 tests, the UI smoke test, and the installer test with 91 checks including the refused folder names; Linux: the platform-neutral crates). |

## 2. What milestone 8 found and fixed

All of these were present in the code that milestones 3 to 7 had marked done. They were found by running the checks those milestones deferred.

| Fault | Seen as | Cause | Fix | Evidence |
| --- | --- | --- | --- | --- |
| The dictation key did nothing while a Wren window had focus. | Known since milestone 5. | The window toolkit registers the process for raw keyboard input while one of its windows is focused; Windows then stops calling that process's low-level keyboard hook. | Raw device input turned off (`device_event_filter(Always)` in `wren-app/src/main.rs`). | `m8-own-window-key-check.ps1`: failed before the fix ("holding the key listens: state idle"), passes after. A physical key press is checklist M5, B2. |
| The clipboard you had before dictating was never put back. | The hands-off Notepad test: clipboard still held the dictated text. | Wren read the clipboard's change counter while the clipboard was still open. Windows raises it again on closing (measured: 364 after setting the text, 367 after closing), so Wren always saw "changed by someone else". | The counter is read after closing, and Wren also checks that it still owns the clipboard (`clipboard.rs`, `still_ours`). | `notepad_round_trip` asserts the previous text is back, that a copy made by another program meanwhile is left alone, and that the three "keep out of clipboard history" formats are present. |
| A paste was sometimes lost: the indicator said "Inserted" and nothing arrived. | The same test: Notepad empty after the paste. | Ctrl+V was sent the instant the clipboard changed, while other programs were still inspecting it. | 80 ms pause between setting the clipboard and the keys (`deliver.rs`, `CLIPBOARD_SETTLE`). | Measured against Windows 11's Notepad: no pause lost 7 of 24, 5 to 20 ms lost 2 of 24 each, 40 ms and 80 ms lost 0 of 72. Unit test `the_paste_waits_for_the_clipboard_to_settle`. |
| Now and then an insertion did not start and failed after 10 seconds. | "paste refused: input_rejected" about once in ten runs; in milestone 3, before there was a timeout, as a hang. | The insert thread looked for work, then removed pending messages (including the wake-up for work that had just arrived), then slept. | Messages first, then work, then sleep (`windows/mod.rs`); a timeout now says at which stage the thread was. | None in the 65 runs after the fix (it was about 1 in 10 before). |
| The typed fallback (used when another program holds the clipboard) garbled text in Windows 11's Notepad. | Doubled and missing letters, always starting after a word boundary. | Notepad corrects spelling as text arrives; injected characters faster than a person types collide with it. | One character every 30 ms, and typing stops if another window comes to the front (`keys.rs`). The insertion timeout grows with the text. | 56 characters, 8 runs each: 100 per call 8 bad; one per 5 ms 4 bad; per 10 ms 1 bad; per 15, 20 (24 runs) and 30 ms 0 bad. |
| A settings file saved with a byte-order mark was treated as damaged: moved aside and replaced by defaults. | The check scripts' settings were being ignored (written by Windows PowerShell, which adds the mark). | The three invisible bytes at the start made the file "not JSON". Some editors add them too, and the settings file is meant to be editable by hand. | The mark is skipped when reading (`settings.rs`, `without_bom`). | `a_byte_order_mark_is_not_damage`. |
| A long vocabulary file froze the app for minutes. | New test with 200,000 lines did not finish. | Each line was found again from the start of the file. | Lines split once; limits on what is kept (section 2 of `security.md`). | `a_huge_or_hostile_list_is_bounded_and_quick`: under 5 s. |

Also added: a **Copy** button on "Couldn't paste" when the text is not on the clipboard (carried over from milestones 4 and 5; `kept_text_can_be_copied_when_it_was_not_put_on_the_clipboard`), and duration-only lines in the log for measuring the wait after letting go of the key.

The security review and its fixes are in `docs/rewrite/decisions/security.md`.

## 3. Performance

Measured with `scripts/measure-performance.ps1` on this PC (Intel Core i7-9700, 8 logical processors, 32 GB), release build, in the tray with no window shown. **The PC was not idle:** a game was running and the processor was at about 90% throughout, so the times are worse than on a quiet PC (the same model load that took 1.6 s in milestone 2 took 3.5 to 4 s now, measured with the unchanged milestone 2 tool). Run the script again on a quiet PC before quoting these.

| Budget | Measured | Note |
| --- | --- | --- |
| Start to ready (model verified and loaded, hook installed) | 7.3, 5.7 and 4.6 s (three starts in a row) | About 1 s is the app and its windows; the rest is checking the 130 MB model against its hash (about 1 s) and loading it (2.5 to 3 s under this load). Dictation is not available until then; the tray says so. |
| Idle CPU | `wren.exe` 0.000% of one core over 120 s; the WebView2 processes it starts 0.117% | The plan asks for "near zero". |
| Memory | `wren.exe` 184 MB private (220 MB working set), 29 threads, 488 handles. Eight WebView2 processes: 251 MB private (456 MB working set). | The speech model accounts for most of `wren.exe`'s share. The plan sets no number; this is the baseline. |
| Engine speed | 7.4 s of speech recognised in 0.5 to 0.6 s once the model is loaded (about 13 times faster than real time, under load). End to end through `wren-cli`: 4.6 to 5.4 s, nearly all of it loading the model. | Through `wren-cli`, which also loads and verifies the model each time. |
| Time from letting go of the key to text | **Not measured.** | Needs real speech. Since this milestone the log has a `recognised` line (`audio_ms`, `recognise_ms`) and an `insertion finished` line (`insert_ms`) per dictation; release checklist part C. Fixed costs known from the code: 80 ms clipboard settle, and up to 400 ms waiting for focus only when focus is changing. |
| A slow PC | **Not measured.** | Decision D3 (no fallback engine) still needs confirming on the slowest PC people are expected to use; release checklist B10. |

## 4. Soak

The plan asks for eight hours of the shortcut. `scripts/soak.ps1` does it: it presses the dictation key every 20 seconds in its own window, checks each time that Wren listened and came back to rest, and records memory, handles, threads and how often the watchdog had to put the hook back.

**It has not been run at all**, not even briefly: the script brings its own window to the front and presses a key every few seconds, and the PC was in use for the whole session. The script parses and its pieces (starting Wren with a throwaway folder, F13 as the key, `wren-cli status`) were used by the other checks, but the loop itself is untested. Release checklist part D.

## 5. The "must not be lost" list (plan, section 4)

One line per behaviour, with tests that pass. Names are test functions; the crate is in brackets.

| Behaviour | Tests |
| --- | --- |
| Insertion refuses password fields and refuses when the destination cannot be verified. | `password_fields_elevated_apps_and_no_window_are_refused`, `every_kind_of_change_is_refused` (wren-insert, `target.rs`); `password_and_elevated_targets_are_refused_before_anything_is_pressed`, `a_changed_field_is_refused_and_the_text_stays_on_the_clipboard` (`deliver.rs`); `every_refusal_reaches_the_state` (wren-session). |
| Dictated text on the clipboard is excluded from clipboard history and cloud sync; the previous clipboard is restored only if nothing else changed it. | `notepad_round_trip` (wren-insert, real clipboard: the three exclusion formats are present; the previous text comes back; a copy made by another program is left alone); `pastes_after_modifiers_are_up_and_restores_the_clipboard`, `no_restore_when_turned_off`. Whether Windows' clipboard history really leaves it out is checklist M3, check 8. |
| Settings and history writes are atomic with one backup; a corrupt file is preserved, never overwritten. | `atomic_write_replaces_and_keeps_one_backup`, `failed_write_leaves_the_original_and_no_temp_file`, `quarantine_never_overwrites` (wren-store, `files.rs`); `round_trip_with_backup`, `damaged_file_is_kept_and_defaults_are_used`, `other_shapes_of_damage_are_also_kept`, `newer_file_is_refused_and_never_overwritten` (`settings.rs`); `damaged_database_is_kept_and_history_starts_again`, `truncated_database_is_also_recovered` (`history.rs`). |
| Audio retention policies (24 hours, 7 days, 30 days, latest 50, keep) and "clear all" delete only Wren's own files and refuse junctions and symbolic links. | `age_policies_delete_only_expired_recordings`, `latest_50_keeps_the_newest_fifty`, `only_wrens_own_files_are_ever_deleted`, `a_linked_recordings_folder_is_refused` (a real junction), `a_linked_file_inside_the_folder_is_skipped` (`recordings.rs`); `clear_deletes_history_and_recordings_but_not_foreign_files`, `retention_deletes_expired_audio_and_repairs_history` (`lib.rs`). |
| Recording, recognition and file transcription are bounded (10 minutes, 256 MiB) and cancellable at every stage, including with Esc. | `the_time_limit_is_never_above_ten_minutes`, `accumulator_stops_at_the_time_limit` (wren-audio); `refuses_files_over_the_size_limit`; `the_session_time_limit_stops_and_transcribes`, `escape_cancels_listening_transcribing_and_review`, `escape_while_holding_the_key_cancels_without_a_chord` (wren-session, wren-input); `cancelling_stops_between_pieces`, `cancellation_and_engine_failure_stop_the_job`, `transcription_can_be_cancelled` with the real engine (wren-speech); `dropping_a_source_part_way_stops_the_decoder`. The full 10 minutes on a real microphone is checklist M2, check 7. |
| IPC is limited to the current Windows user and session, denies network access, bounds message size and has deadlines. | `pipe_is_owned_by_the_user_and_denies_the_network`, `round_trip_with_verified_identification_level_peer`, `names_depend_on_user_session_and_folder`, `oversized_request_gets_no_reply`, `idle_client_is_cut_off_and_the_next_one_served`, `rejects_oversized_messages`, `deadline_and_stop_are_reported` (wren-ipc, nine of them against real pipes). Another account and another session were not tried. |
| CLI: strict option parsing, nonzero exit with a reason on stderr for every failure, export collision protection, `--` to end options. | `rejects_unknown_options_and_missing_values`, `double_dash_ends_options`, `usage_errors_exit_2`, `control_exit_codes_follow_the_reply`, `refuses_collisions_inside_the_batch`, `existing_output_needs_force_and_a_free_backup_name`, `failed_commit_is_undone` (wren-cli); `bad_command_lines_exit_2_with_a_reason`, `preflight_protects_existing_files`, `unusable_data_folder_exits_1` (the built `wren-cli.exe`). |
| Exports: TXT, Markdown, SRT, WebVTT, JSON with real timestamps. | `every_format_has_an_extension_and_renders`, `subtitles_use_the_real_timestamps`, `webvtt_escapes_markup_and_arrows`, `srt_cue_text_cannot_contain_a_timing_arrow`, `json_is_valid_and_keeps_both_texts` (wren-store, `export.rs`); `transcribes_with_the_real_engine`, `segments_have_real_times_across_pieces`. |
| Review before insert; copy-only mode; per-app formatting categories; spoken punctuation, self-corrections, dictionary replacements, snippets, selection transforms, developer substitutions. | `review_shows_the_text_and_inserts_the_edited_version`, `review_copy_and_empty_approval`, `copy_only_mode_copies_and_records_it`, `formatting_uses_the_target_app_rules_and_window_files` (wren-session); `app_rules_choose_formatter_options` (wren-store); the formatter corpus (471 cases) and `marks_replace_words_and_engine_punctuation`, `a_cue_without_a_pause_is_speech`, `exact_trigger_beats_an_earlier_near_match`, `only_whole_utterance_commands_parse`, `commands_and_flags` (wren-formatter). |

## 6. Findings (plan, appendix A)

**Closed** means there is a passing automated test or scripted check for it. **Closed, to confirm** means the same, and a person's check that would show it to eyes or ears has not been run yet (the reference is to a checklist). **Open** means something is still missing.

### Reliability

| ID | State | Evidence |
| --- | --- | --- |
| R1 hook on the UI thread, silently removed, install unchecked | Closed, to confirm | Own thread, install checked, watchdog: `the_hook_reports_the_dictation_key_and_survives_reinstall` (real hook), `the_shortcut_health_and_key_are_part_of_the_status`; own-window check script. Long use: soak, checklist part D. |
| R2 key not swallowed | Closed, to confirm | `the_dictation_key_is_swallowed_down_and_up`, `altgr_fake_ctrl_is_swallowed_in_a_plain_dictation`, `a_quick_second_key_replays_the_shortcut`, `copilot_key_masks_the_windows_key`. Real keys and AltGr: M3, checks 4 and 9. |
| R3 F23 never matches | Closed | `f23_is_the_copilot_key_and_matches_its_code`, `shortcut_keys_load_by_id_and_unknown_names_reset_to_right_ctrl`. |
| R4 fonts freed while in use | Closed, to confirm | The UI is a web page with fonts bundled in `ui/dist`; there is no native font handling left. Looks right: M5, check D. |
| R5 unreadable clipboard format aborts insertion | Closed, to confirm | Unreadable formats are skipped (`clipboard.rs`); `a_locked_clipboard_falls_back_to_typing`; `notepad_round_trip`. Images, files, Excel ranges: M3, check 8. |
| R6 paste while modifiers are held | Closed | `pastes_after_modifiers_are_up_and_restores_the_clipboard`; `SendInput` throughout. |
| R7 flyout "Paste" targets the flyout | Closed, to confirm | `paste_from_history_goes_to_the_last_app`. By hand: M5, check C4. |
| R8 Add buttons stack controls | Closed | Lists are drawn from the data each time; the UI smoke test adds and deletes a term. |
| R9 leaks; unpaged history | Closed, to confirm | `paging_search_and_app_filter`, `many_entries_stay_fast_and_bounded`; the page loads 50 at a time. Leaks over hours: soak, part D. |
| R10 modal error boxes with codes | Closed | `every_variant_has_message_and_next_step_without_codes`, `microphone_problem_shows_message_and_next_step_without_code`; no message box exists in the code. |
| R11 corrupt or out-of-range settings prevent start | Closed | `damaged_file_is_kept_and_defaults_are_used`, `out_of_range_values_are_clamped_not_rejected`, `invalid_values_fall_back_one_by_one`. |
| R12 microphone failure leaves capture stuck | Closed, to confirm | `losing_a_chosen_device_keeps_what_was_said`, `following_the_default_switches_to_the_new_device`, `losing_the_device_before_any_audio_is_an_error`. Really unplugging: M2, checks 4 to 6. |
| R13 microphone by index, names cut off | Closed | `microphone_choice_from_settings`; both microphones listed with full names on this PC (M2). |
| R14 tap-locked sessions never stop on silence | Closed | `tap_locked_sessions_stop_after_silence`, `a_locked_session_where_nothing_is_said_stops`, `held_sessions_never_stop_on_silence`. |
| R15 start beep recorded; no stop cue | Closed, to confirm | `audio_during_the_start_cue_is_silenced`, `pending_gate_mutes_until_the_cue_end_plus_tail`. By ear: M2, check 3. |
| R16 indicator cannot take focus for review; focus restore | Closed, to confirm | `review_takes_focus_after_showing_and_returns_it_before_the_command`, `focus_coming_back_in_time_is_accepted`; `m4-indicator-check.ps1`. Real review: M4, B and D6. |
| R17 primary screen only; always-on timer | Closed, to confirm | `monitors_left_of_and_above_the_primary_have_negative_coordinates`, `scales_to_the_monitor`, `idle_start_shows_nothing`; indicator check on both monitors. A monitor at another scale: M4, check E. |
| R18 history rewritten whole, hard stop at 16 MiB | Closed | SQLite: `many_entries_stay_fast_and_bounded`, `oldest_entries_are_pruned_automatically`. |
| R19 legacy wake-word value breaks settings | Closed | `unsupported_legacy_values_are_dropped_once_and_saving_keeps_working`. |
| R20 workspace files read from Wren's own folder | Closed | `file_names_come_from_the_window_title`, `formatting_uses_the_target_app_rules_and_window_files`. |
| R21 no log, version resource or manifest | Closed | `writes_to_rotating_file_and_refuses_second_init`, `version_matches_workspace`; `wren.exe.manifest` and the version resource are built in. |
| R22 stale tray text; flyout dismissal; corrections only in empty fields | Closed, to confirm | `badge_and_summary_follow_the_state`, `works_in_a_field_that_already_had_text`, `a_hand_correction_is_offered`. By hand: M5, check C; M3, check 10. |

### Security and privacy

| ID | State | Evidence |
| --- | --- | --- |
| S1 installer flattens `%VARIABLES%` in the PATH | Closed | `registry_path_keeps_variables_and_value_type`, `adding_then_removing_restores_the_exact_text`; CI compares the PATH byte for byte after install, upgrade and uninstall. |
| S2 uninstall trusts the registry | Closed | Steps work from the running `wren.exe`'s folder; `deleting_data_removes_links_but_not_what_they_point_at`; CI. |
| S3 replacement text used as a regex pattern | Closed | `phrases_are_literal_and_whole`, 16 corpus cases, `search_text_is_literal`. |
| S4 history and recordings unencrypted | Closed | `encrypted_store_keeps_nothing_readable_on_disk`, `seal_and_open_round_trip_and_hide_the_text`, `store_encrypts_with_dpapi` (real DPAPI), and the milestone 8 tests in `security.md`. |
| S5 pipe client does not verify the server | Closed | `round_trip_with_verified_identification_level_peer`, `pipe_is_owned_by_the_user_and_denies_the_network`. |
| S6 unsigned, no manifest | **Open** | Manifest: done. Signing: wired and proven in CI with a test certificate. No publicly trusted certificate has been supplied, so nothing real is signed. Release checklist R3. |
| S7 elevated targets fail without explanation; unregistered `wren://` | Closed, to confirm | `password_fields_elevated_apps_and_no_window_are_refused`; the message is in `error.rs`; nothing registers or mentions `wren://`. A real elevated window: M3, check 7.2. |

### Installer and CLI

| ID | State | Evidence |
| --- | --- | --- |
| I1 trailing backslash in the folder | Closed | CI installer test (`/D=` with a trailing backslash). |
| I2 silent uninstall reports success early | Closed | CI: `QuietUninstallString` waits and returns the real exit code. |
| I3 uninstall order | Closed | CI: integrations removed before files, while Wren is running. |
| I4 setup wizard: blocking, no progress, contrast, scaling | **Open** | The wizard is NSIS's own, DPI-aware, with progress. Nobody has looked at it at other scales or in high contrast: M7, checks A1 to A3. |
| I5 output name collisions and partial batches | Closed | `refuses_collisions_inside_the_batch`, `failed_batch_writes_nothing`, `a_file_that_appears_during_the_batch_is_not_replaced`. |
| I6 unsanitised subtitle cues; IPC commands always exit 0 | Closed | `srt_cue_text_cannot_contain_a_timing_arrow`, `webvtt_escapes_markup_and_arrows`, `control_exit_codes_follow_the_reply`, `control_commands_reach_the_app_and_exit_with_its_answer`. |

### Formatter

| ID | State | Evidence |
| --- | --- | --- |
| F1 to F6 | Closed | The corpus, with the corrected expected output for every example in the review (case counts in section 1), plus `only_whole_utterance_commands_parse` (F1), `a_cue_without_a_pause_is_speech` (F2), `names_stop_at_stop_words` (F3), `exact_trigger_beats_an_earlier_near_match`, `protected_text_round_trips_and_is_opaque` (F4), `german_words_survive_in_german`, `commands_and_flags` (F5), `cardinals`, `ordinals_and_years`, `folding_follows_the_language_not_the_machine` (F6). 20,000 odd inputs never panic (`odd_input_never_panics_or_leaks_internal_marks`). |

### UI and UX

| ID | State | Evidence |
| --- | --- | --- |
| U1 invented status and data | Closed | `microphone_reports_what_was_measured`, `defaults_carry_no_invented_vocabulary`, `inserted_without_app_does_not_invent_one`; the UI smoke test fails on sample data. |
| U2 not responsive or DPI-aware | **Open** | Smoke test at 1040×720 and 400×480 with no sideways scrolling; per-monitor DPI manifest. Never looked at above 100% scaling (carried from milestone 0): M5, check E3. |
| U3 not accessible | **Open** | Every control has an accessible name (smoke test); setup and the pages were driven through UI Automation; the indicator's sentences are readable by it. Narrator has not been listened to, and high contrast has not been looked at: M5, check E; M4, checks C and F. |
| U4 add-only lists; no per-app rules; history without search, replay, delete | Closed, to confirm | Store tests for search, paging, delete and replay; `app_rules_choose_formatter_options`; smoke test round trip. By hand: M5, check D. |
| U5 disabled controls for missing features | Closed | Removed, and listed as "Not in this build"; `only_a_per_user_install_with_a_key_and_no_policy_updates_itself`. |
| U6 indicator always on screen, no working or error states | Closed, to confirm | `every_session_state_is_reachable`, `every_state_announces_something`, `idle_shows_nothing`; indicator check script. How it looks: M4, check A. |
| U7 one-screen "wizard"; settings open on every start | Closed, to confirm | Five-step setup walked by the smoke test; `--background`. A real sign-in: M5, check F1. |
| U8 jargon and inaccurate labels | Closed, to confirm | Copy follows the prototype; errors have a message and a next step and no codes (test above). A read-through by a person: M5, check D. |
| U9 no primary action; static tray icon; website defects | Closed, to confirm | `each_badge_draws_its_own_colour_in_the_corner`; the website was rewritten in milestone 8 (plain ASCII with entities, no placeholder price, facts match this release). Looks right: M5, check C1. |

### Feature gaps

| Gap | State | Evidence |
| --- | --- | --- |
| 1 live captions | Closed, to confirm | `partials_follow_the_audio_and_the_final_covers_everything`, `live_partials_arrive_while_listening`. With a voice: M4, check D1. |
| 2 modern speech engine | Closed, to confirm | `transcribes_the_sample_with_real_timings` (real model). Your voice: M2, check 10. |
| 3 start with Windows, pause, custom key | Closed, to confirm | `commands_compare_by_executable`, `pausing_passes_the_key_through_and_cancels_listening`, `every_key_is_listed_once_with_its_own_code`. A real sign-in: M5, check F. |
| 4 per-app rules editor, vocabulary import and export, history search | Closed | `export_then_import_round_trips`, `paging_search_and_app_filter`, `app_rules_choose_formatter_options`. |
| 5 more input formats | Closed | `decodes_mp3_m4a_mp4_and_compressed_wav`, `reads_paths_with_non_ascii_names`. |
| 6 enterprise controls and packaging | Closed for 2.0 | MSI, and the `DisableUpdates` policy. Other policy controls are after 2.0 by decision D7. |
| 7 typed-text fallback | Closed | `a_locked_clipboard_falls_back_to_typing`, `typing_cut_short_by_another_window_says_the_target_changed`; typed into the real Notepad in `notepad_round_trip`. |

Of the 52 rows above, 28 are closed, 20 are closed with a person's confirmation outstanding, and 4 are open (S6, I4, U2, U3). The plan's "done when" for milestone 8, every finding closed with evidence, is therefore **not met yet**.

## 7. Not established

- **Whether a paste can still be lost.** With the 80 ms pause, 72 single pastes into Notepad on an idle PC all arrived. Later, with a game running and someone using the PC, five pastes in 35 runs of the Notepad test did not arrive, four of them the second of two pastes made within a second of each other. When this happens the indicator says "Inserted", nothing arrives, and a second later the dictated text is no longer on the clipboard (it is in History if history is on). The cause is not known: it needs the 20-run check on an idle PC (release checklist A4), and then the same under load. If it is real, the fix to consider is for Wren to confirm the text arrived wherever it can read the field, and to report "Couldn't paste" and keep the clipboard when it did not.
- The scripted desktop checks on the final build: the own-window key check (changed since its last run), the indicator check, and the soak script (never run). The UI smoke test passed on the final build in CI but was not re-run on this PC. Release checklist A0 and D.
- Anything spoken or heard: recognition of a real voice, live captions, the start and stop sounds, Narrator.
- How anything looks: scaling above 100%, a second monitor at another scale, high contrast, reduced motion, the setup wizard, the tray icon.
- Real hardware events: unplugging a microphone, Bluetooth, the full 10-minute recording.
- Other apps: Word, Excel, Outlook, browsers, terminals, an elevated window, a password field, clipboard contents other than text.
- Windows 10. Everything above ran on Windows 11.
- A second Windows account or a second sign-in session against the pipe; a low-integrity client.
- A publicly trusted code-signing certificate, SmartScreen, and an update taken from a GitHub release.
- The installer changes of milestone 8 installed on a person's PC, or on one without WebView2 (CI's installer test installed them on the runner and passed, run 46578740177; the runner already has WebView2).
- The release workflow since it was changed.
- Eight hours of use, and speed on a slow PC.
- The time from letting go of the key to text with a real voice.
