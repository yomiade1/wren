# Checking the app window, tray and setup (milestone 5)

**Status:** not run yet.

## In short

- Milestone 5 is everything you see apart from the recording indicator: the Wren window with
  its seven pages, the tray icon and the small panel it opens, and the five-step setup.
- The computer already checked what it could on this PC (see "What the computer already
  checked" at the end). What is left needs a person: speaking, listening to Narrator, looking
  at high contrast and other display scales, and a real sign-in.
- **Time needed:** about 40 minutes.

Write the result of each check in the table at the end: **Pass**, **Fail** or **Skipped**,
with a short note about anything odd.

## Before you start (once)

1. Open PowerShell in the Wren folder (`cd D:\Projects\wren`).
2. If the speech files are not there yet: `powershell -File scripts\fetch-deps.ps1`.
3. Build and start Wren with a test folder, so your real settings are not touched:

   ```
   npm --prefix ui run build
   cargo run -p wren-app -- --data-dir $env:TEMP\wren-m5
   ```

   To start again from scratch, quit Wren (tray icon › Quit Wren) and delete
   `%TEMP%\wren-m5`.

To check the installer build instead, run the `Wren_…_x64-setup.exe` from
`target\release\bundle\nsis` and start Wren from the Start menu.

## The checks

### A. First-run setup (fresh test folder)

1. Wren opens on "Type with your voice, anywhere in Windows". Use only the keyboard from here
   (Tab, Shift+Tab, Space, Enter, arrow keys).
2. Step 2: speak. The meter moves and "We can hear you" appears. Pick another microphone if
   you have one; the meter follows it.
3. Step 3: press your key once. "Wren saw Right Ctrl" appears. Try Caps Lock and "Another
   key" too; a warning appears for Right Alt and Right Shift.
4. Step 4: Tab to **Hold to dictate**, hold Space, say a sentence with "comma" or a number in
   it, let go. "As heard" and "Written" show your words, and the rules that ran.
5. Step 5: leave **Start Wren when I sign in** on, Finish. Home opens.

### B. Dictation from the key (important: one known problem)

1. Open Notepad, hold Right Ctrl, speak, let go. The text appears in Notepad.
2. **Fixed in milestone 8, to confirm with a real key:** click in Wren's own window (for
   example the Vocabulary search box), hold Right Ctrl and speak. The indicator should show
   "Listening" and the text should arrive in that box. Before milestone 8 nothing happened:
   the window toolkit had asked Windows for raw keyboard input for the whole process, and
   Windows then stopped calling Wren's own keyboard hook while a Wren window had focus. That
   is turned off now, and `m8-own-window-key-check.ps1` passes with a scripted key press.

### C. Tray icon and panel

1. The tray icon shows the Wren bird. While you dictate it gets a rose dot; when paused, it
   is grey with a grey dot. If the speech engine is missing, an amber dot.
2. Hover the icon: the tooltip says the current state ("Ready · hold Right Ctrl", "Paused",
   "Listening"). It changes as you use Wren.
3. Click the icon: the panel opens right above the icon. Click elsewhere or press Esc: it
   closes. Click the icon twice: it opens and closes.
4. In the panel: pause (Right Ctrl now works as a normal key; try Right Ctrl+C), resume.
   **Start dictating** listens straight away and puts the text in the app you were in.
   **Paste** on the last dictation pastes it into the app you were in, not into the panel.
   **Copy** copies. **Open Wren**, **Transcribe a file…** and **Quit** do what they say.
5. Right-click the icon: Open Wren, Pause, Transcribe a file, Quit Wren.
6. Windows 10 only (Windows 11's taskbar is always at the bottom): move the taskbar to the
   top, left and right; the panel opens next to the icon each time.

### D. Pages

1. Home: the readiness list matches reality (unplug the microphone: Microphone turns red;
   pause: Shortcut says paused). After dictating, "Last dictation" and "Last 7 days" fill in.
2. Dictation: change each setting, close Wren, start it again: the setting was kept. The meter
   moves while you speak. Change Position and Size, then dictate: the indicator follows.
3. Formatting: type in the box; the result changes as you type. Add, edit and remove an app
   rule (for example `notepad.exe`, Chat message), then dictate into Notepad.
4. Vocabulary: add, edit, delete (and Undo) in all three lists; Export, then Import the file
   into an empty test folder.
5. Transcribe a file: drop an MP3 or WAV onto the window, and use Choose a file. Cancel one.
   Save as each of the five formats and open the files.
6. History: search, filter by app, play a recording (turn on "Keep audio recordings" first),
   copy, Paste, delete and Undo, Clear history.
7. Settings: Appearance Light/Dark/System changes every Wren window. Open folder and Open logs
   open Explorer. Copy diagnostics, paste into Notepad: no dictated text in it.
8. After dictating, edit a word by hand in the app within a few seconds (for example change a
   name's spelling). Home offers to remember it.

### E. Accessibility and display

1. **Narrator** (Ctrl+Win+Enter): Tab through every page. Every button, switch and box is read
   with a name; page headings are read; status changes ("Ready", "Paused") are announced.
2. **High contrast** (Settings › Accessibility › Contrast themes, pick any): every control has
   a visible border and the focus outline is visible. Switch back afterwards.
3. **Display scale**: set the main display to 100%, 150%, 200% and 250% in turn (Settings ›
   System › Display). At each, Wren's window, the tray panel and setup are sharp and nothing
   is cut off. This also covers the 200% check carried over from milestone 0.
4. Make the Wren window as small as it goes: the navigation becomes a row of icons along the
   top and nothing needs sideways scrolling.
5. With two monitors at different scales, drag Wren between them.

### F. Start with Windows and single copy

1. With "Start Wren when I sign in" on, sign out and in. Wren starts in the tray without
   opening its window.
2. Start Wren again from the Start menu while it is running: the existing window comes to the
   front; no second tray icon.
3. Turn the setting off in Task Manager › Startup apps. Wren's Home says it is blocked there.

## What the computer already checked (30 November 2026, this PC)

- `wren.exe --ui-smoke` (also in CI): walks setup and all seven pages at 1040×720 and at the
  minimum 400×480, checks that every control has an accessible name, that nothing scrolls
  sideways and that no sample data is shown, adds and deletes a vocabulary term, and checks
  the tray panel. Passed.
- Driven through UI Automation (the interface Narrator reads): setup steps 1 to 4 by keyboard
  only; the real microphone listed; the key check saw an injected Right Ctrl; "Hold to
  dictate" recorded from the real microphone and ran the engine ("Didn't catch anything" in a
  quiet room); Transcribe a file transcribed a WAV ("I love you.") and saved it as SRT through
  the real Save dialog; the tray icon opened the panel above the icon inside the work area;
  pausing from the panel updated the tray tooltip and the window's status line; dark theme;
  "Turn on" for start with Windows wrote the Run key and the Settings switch removed it again;
  Quit ended the process with code 0.
- Unit tests: panel placement on all four taskbar edges and on a monitor with negative
  coordinates, tray icon badges, health checks and tray text, vocabulary import and export,
  settings merging, start-with-Windows command comparison.

## Results

| Check | Result | Notes |
| --- | --- | --- |
| A. Setup | | |
| B. Dictation from the key | | |
| C. Tray icon and panel | | |
| D. Pages | | |
| E. Accessibility and display | | |
| F. Start with Windows, single copy | | |
