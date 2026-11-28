# Wren

Windows voice-dictation app, unreleased. It is being rebuilt in Rust (Tauri 2 front end).

- The plan, milestones and status table are in `docs/rewrite/PLAN.md`. Read it before doing any work, and work on one milestone at a time.
- `native-win/` (C#) is the behaviour reference for the rewrite, not code to extend. `crates/` and `ui/` are early skeletons that milestone M0 restructures.
- UI source of truth: `docs/proposal/wren-ui-prototype.html`. Review findings: `docs/proposal/wren-review-and-plan.html` and Appendix A of the plan.
- Do not claim Windows behaviour (microphone, keyboard hook, focus, clipboard, display) works unless it ran on Windows in this session; say what was and was not verified. Linux cloud sessions can only build and test the platform-neutral crates.
- "Do the next milestone" means the first row of the status table that is not done and whose prerequisites are done.
- Update the status table in `docs/rewrite/PLAN.md` in the same commit as milestone work.
