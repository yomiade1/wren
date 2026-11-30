# Checking the recording indicator (milestone 4)

**Status:** not run yet. Put off on 30 November 2026. It must be done during the final
release work (milestone 8), together with the milestone 2 and 3 checklists.

## In short

- The recording indicator is the small dark bar that appears while Wren listens, works or
  needs you. Nothing is on screen when Wren is idle.
- The computer has already checked everything it could by itself on this PC, and it all
  passed (see "What the computer already checked" at the end).
- What is left needs ears and eyes: hearing Narrator, judging how it looks, and a monitor
  set to a different scale.
- **Time needed:** about 30 minutes.

## What this is for

In milestone 4 the Wren app itself shows the indicator. You can see every state in two ways:

- **Debug menu.** In Wren, **Settings › Diagnostics › Recording indicator preview** (development
  builds; since milestone 5) has one button
  per state. The preview uses sample text and an app called "Wren preview", and its buttons
  work like the real thing. You don't need to speak.
- **Real use.** Hold **Right Ctrl**, speak, let go. The real microphone, speech engine and
  pasting are used.

Write the result of each check in the table at the end: **Pass**, **Fail** or **Skipped**,
with a short note about anything odd.

## Before you start (once)

### 1. Open PowerShell in the Wren folder

Start, type **PowerShell**, open it, then run:

```
cd D:\Projects\wren
```

### 2. Build and start Wren

If you did the milestone 2 or 3 checklist, the speech files are already there; otherwise run
`powershell -File scripts\fetch-deps.ps1` first.

```
npm --prefix ui run build
cargo run -p wren-app -- --data-dir $env:TEMP\wren-m4
```

The first build takes a few minutes. The Wren window opens with first-run setup; finish it
(turn "Start Wren when I sign in" off on the last step). The debug panel is under Settings ›
Diagnostics. A second
or two later dictation is ready.

`--data-dir $env:TEMP\wren-m4` keeps this test's settings and history in a temporary folder,
not in your real Wren folder. To change a setting for a check, close Wren, edit
`%TEMP%\wren-m4\settings.json` in Notepad (create it if it doesn't exist), save, and start
Wren again with the same command. For example, to turn on review:

```
{ "settings": { "dictation": { "review_before_insert": true } } }
```

Since milestone 5 the same settings can be changed on Wren's Dictation page instead.

**Important:** while Wren is running, holding **Right Ctrl** starts dictation in *every* app.
Close the Wren window when you are done.

## The checks

### A. Every state from the debug menu

1. Open Notepad and put it next to the Wren window.
2. In the Wren window, tick **Show after 3 seconds**, click **Listening**, then click into
   Notepad straight away.
3. The indicator appears at the top centre of the screen Notepad is on. Notepad keeps the
   blinking cursor (type a letter to be sure).
4. Repeat for each button: Locked, Transcribing, Review, Inserted, Nothing heard, Can't
   paste, No microphone, Inserting, Copied only, Couldn't transcribe. Then Idle: the
   indicator disappears.

**Pass if:** each state looks like the "Recording indicator" page of the prototype
(`docs/proposal/wren-ui-prototype.html`), text is not cut off, and Notepad keeps focus in
every state except Review.

### B. Review with the keyboard only

1. Tick **Show after 3 seconds**, click **Review**, then click into Notepad.
2. The text box in the indicator gets the cursor by itself.
3. Without the mouse: type a few words at the end, press **Tab** to move through Discard, Copy
   and Insert and back to the text box (each shows a yellow outline), then go back to the text
   box and press **Enter**.
4. The indicator shows "Inserted into Wren preview" and hides after about 3 seconds. Notepad
   has the cursor again (type a letter).
5. Repeat, but press **Esc** instead of Enter: the indicator closes and Notepad has the cursor.

**Pass if:** you never needed the mouse, and Notepad got focus back both times.

### C. Narrator

1. Turn on Narrator (**Ctrl + Windows key + Enter**).
2. Click into Notepad. In the debug panel use **Show after 3 seconds** for each state.
3. Listen. Narrator should say a short sentence for each state, for example "Listening.",
   "Transcribing.", "Inserted into Wren preview. 15 words.", "Didn't catch anything. Nothing
   was inserted…". It should not read every word of the live caption.
4. Review: Narrator says "Review the text before inserting. Enter inserts, Escape discards."
   and then reads the text box.
5. Turn Narrator off (same keys).

**Pass if:** every state change is spoken while you stay in Notepad. Note any state where
Narrator said nothing. (If states are silent, M4's fallback is to send the announcement from
Wren itself; tell the agent which states.)

### D. Real use

Use Notepad as the target. Close Wren, set this in `%TEMP%\wren-m4\settings.json`, and start
it again:

```
{ "settings": { "dictation": { "shortcut_mode": "hold_and_lock" } } }
```

1. **Listening and live caption:** hold Right Ctrl and say a sentence of 10 words or more,
   slowly. The indicator shows "Listening", a moving level meter, a timer, and your words
   appearing as you speak (the newest two in white).
2. **Inserted:** let go. "Transcribing…", then "Inserted into Notepad · N words"; the text is
   in Notepad; the indicator hides after about 3 seconds.
3. **Locked:** double-tap Right Ctrl, speak, then tap it once. You saw "Listening · locked"
   and a **Done Right Ctrl** button. Try once more and click **Done** instead of tapping.
4. **Nothing heard:** tap Right Ctrl once, quickly. "Didn't catch anything" shows and hides
   by itself after about 5 seconds.
5. **Can't paste:** hold Right Ctrl, speak, and while still holding click into another
   window (for example the Wren window's title), then let go. "Couldn't paste into Notepad"
   shows your text and says where it is kept. Click into Notepad and press **Try pasting
   again**: the text goes into Notepad.
6. **Review:** close Wren, set `"review_before_insert": true` (as in "Before you start"),
   start Wren again. Dictate into Notepad. The review box takes the cursor; edit a word and
   press Enter. The edited text lands in Notepad and Notepad has the cursor again.
7. **No microphone:** open Windows Settings › Privacy & security › Microphone and turn off
   "Let desktop apps access your microphone". Hold Right Ctrl. "Microphone unavailable"
   shows with a reason and a next step. Turn microphone access back on and click Dismiss.

**Pass if:** each step shows the state described, and focus never leaves Notepad except in
review.

### E. Two monitors with different scaling

1. Windows Settings › System › Display: select your second monitor and set **Scale** to
   150% (note the old value to put it back).
2. Open Notepad on the second monitor and use the debug menu (Show after 3 seconds,
   Listening, then click into Notepad). Then do the same with Notepad on the first monitor.
3. Try Review too, and real dictation once on each monitor.
4. On Wren's **Dictation** page, try each **Position** and the three **Sizes** on both monitors.
5. Put the scale back.

**Pass if:** on each monitor the indicator is on the same screen as Notepad, sharp (not
blurry), fully on screen, and the right size for that screen (it looks the same physical
size relative to the text around it).

### F. Reduced motion and high contrast

1. Windows Settings › Accessibility › Visual effects: turn **Animation effects** off. Show
   Listening and Transcribing from the debug menu. The red dot no longer pulses, the spinner
   no longer spins, and the moving bars become a simple level bar. Turn animation back on.
2. Turn on a contrast theme (**Left Alt + Left Shift + Print Screen**). Show Listening,
   Review and Can't paste. All text and buttons are readable. Turn it off with the same keys.

**Pass if:** both look right.

## Results

| Check | Result | Note |
| --- | --- | --- |
| A. Every state from the debug menu | | |
| B. Review with the keyboard only | | |
| C. Narrator | | |
| D1. Listening and live caption | | |
| D2. Inserted | | |
| D3. Locked | | |
| D4. Nothing heard | | |
| D5. Can't paste | | |
| D6. Review (real) | | |
| D7. No microphone | | |
| E. Two monitors, different scaling | | |
| F. Reduced motion and high contrast | | |

## What the computer already checked

Run on this PC on 30 November 2026 (Windows 11 build 26300, two monitors, both at 100%):

- `docs\rewrite\checklists\m4-indicator-check.ps1`, once with the target window on each
  monitor: 29 and 30 checks, all passed. It runs `wren.exe --hud-demo`, which walks the
  indicator through every state, and checks that showing it never takes focus, it is
  top-most and never activated, it sits inside the work area of the target window's
  monitor, clicking it keeps focus in the target, clicking its **Done** button reaches Wren,
  review takes focus into the "Dictated text" box, accepts typing and Enter, sends the edited
  text and gives focus back to the target, inserted and "nothing heard" hide by themselves,
  and each state's sentence can be read through UI Automation (what Narrator uses).
- Real use with the speech engine and the real microphone, with Right Ctrl pressed by a
  script: holding the key showed Listening, letting go showed Transcribing, then "Didn't
  catch anything" (the room was quiet), which hid by itself; holding the key and pressing
  Esc hid the indicator.
- Screenshots of listening, review and can't paste were compared with the prototype for
  layout (nothing cut off or overlapping). Whether it looks good is for you to judge.

Not checked by the computer: anything heard (Narrator, sound), real speech and live captions,
a monitor at a scale other than 100%, reduced motion, high contrast, and the real review,
locked, inserted, can't paste and no-microphone states (the preview covered how they look
and behave).
