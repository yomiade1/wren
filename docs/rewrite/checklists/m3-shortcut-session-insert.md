# Checking the dictation key and pasting into apps (milestone 3)

**Status:** not run yet. Put off on 30 November 2026. It must be done during the final
release work (milestone 8), together with the milestone 2 checklist.

## In short

- Wren can now listen while you hold a key and type what you said into the app you are using.
- The computer has tested everything it could test by itself, and those tests pass.
- What is left needs you: speaking, pressing real keys, and trying different apps.
- One test runs by itself but needs you to leave the PC alone for a minute (step 3 below).
- Nothing here is urgent. Until it is done, we only know these parts work in the computer's
  own tests, not with your voice and your apps.

## What this is for

Wren can now do the whole job: you hold a key, speak, let go, and the text appears where your
cursor is. The Wren app itself does not do this yet (that needs the on-screen indicator in
milestone 4 and the tray icon in milestone 5). Until then, these checks use a small test
program called `wren-dictate-tool`. It runs in a PowerShell window and writes a line there
for each step ("Listening...", "Inserted into Notepad: 12 words, pasted.").

The computer checked what it can by itself (see the end). What is left needs a person at the
keyboard and microphone, and a few different apps.

**Time needed:** about 40 minutes.

**You will need:**

- This PC, with the Wren project folder at `D:\Projects\wren`.
- Your usual microphone.
- Notepad, Word, Excel, a web browser and Windows Terminal. Skip any you don't have and
  write "Skipped" for it.
- For check 9, a second keyboard layout with an AltGr key (German or French). The steps
  are in check 9.

Write the result of each check in the table at the end: **Pass**, **Fail** or **Skipped**,
with a short note about anything odd. If something fails, copy the line the program printed
into your note.

**Important:** while the test program is running, holding **Right Ctrl** starts dictation in
*every* app. Close the program (type `q` and press Enter in its window) when you are done.

## Before you start (once)

### 1. Open PowerShell in the Wren folder

Same as in the milestone 2 checklist: Start, type **PowerShell**, open it, then run:

```
cd D:\Projects\wren
```

### 2. Get the speech files and build the test program

If you already did the milestone 2 checklist, skip the first command.

```
powershell -File scripts\fetch-deps.ps1
```

```
cargo build -p wren-session --features tool --bin wren-dictate-tool
```

The second command takes a few minutes the first time. It is finished when the blinking
cursor comes back. The last line should start with `Finished`.

### 3. Let the computer test pasting into Notepad (hands off for one minute)

This test opens Notepad, pastes a line into it, types a few characters and checks the
result. It presses keys for you, so **do not touch the mouse or keyboard while it runs**, or
the keys may go into the wrong window. It puts back whatever you had copied when it ends.

```
cargo test -p wren-insert -- --ignored --test-threads=1
```

Wait until the cursor comes back (under a minute). Near the end you should see
`test result: ok. 2 passed`. If you see `FAILED`, copy the lines around it into your notes.
You can close the Notepad window it opened without saving.

### 4. Start the test program

```
target\debug\wren-dictate-tool.exe
```

After a few seconds it prints `Ready.` and how to use the key. Leave this window open and
visible at the side of the screen, so you can read what it prints. Click into another app
before dictating; the text goes wherever your cursor is.

To change how the key works, close the program (`q`, Enter) and start it again with one of
these added at the end of the line:

- `--mode tap_toggle`: tap once to start, tap again to finish.
- `--mode hold`: hold only, no hands-free mode.
- `--key right_alt` (or `caps_lock`, `f23`, ...): use another key.
- `--copy-only`: put the text on the clipboard instead of pasting.

## The checks

### Check 1. Hold to dictate in Notepad

1. Open Notepad and click in it.
2. Hold **Right Ctrl**. You should hear two rising notes. The program prints `Listening...`.
3. Say "This is a test of Wren, comma, the voice dictation app."
4. Let go. You hear two falling notes, then `Transcribing...`, then
   `Inserted into Notepad: ...`.
5. The text appears in Notepad where the cursor was.

**Pass if:** the text appears in Notepad, with sensible punctuation, and nothing else
happened (no menu opened, no extra characters).

### Check 2. Hands-free (double-tap), finishing with the key and with silence

1. In Notepad, quickly tap **Right Ctrl** twice. The program prints
   `Listening (locked: press the key again to finish)...`.
2. Let go of the key completely and say a sentence.
3. Tap **Right Ctrl** once. The text should be inserted.
4. Double-tap again, say a sentence, then stay silent. After about 2 seconds of silence it
   should finish by itself and insert the text.

**Pass if:** both ways finish and insert the text. (This is finding R14: the old app never
stopped a tapped session on silence.)

### Check 3. A quick tap, and Esc

1. Tap **Right Ctrl** once, quickly, and do nothing else. After about half a second the
   program prints `Didn't catch anything. Nothing was inserted.`
2. Hold **Right Ctrl**, say a few words, and while still holding, press **Esc**. Then let go.
   The program prints `Ready.` and nothing is inserted.
3. Make sure Esc did not also do something in Notepad (for example, close a dialog).

**Pass if:** nothing is inserted in either case.

### Check 4. Right Ctrl still works as Ctrl

1. In Notepad, select some text and press **Right Ctrl + C** quickly (as you normally would),
   then click elsewhere and press **Right Ctrl + V**.
2. The text should be copied and pasted as normal, and no dictation should be inserted.

**Pass if:** the shortcuts work. You may briefly hear the start sound; that is expected.

### Check 5. Pause

1. Click in the program's own window, type `p` and press Enter. It prints `[key paused: Right
   Ctrl works normally]`.
2. Click in Notepad and hold Right Ctrl: nothing should happen.
3. Back in the program's window, type `p` and Enter again to resume.

**Pass if:** the key does nothing while paused and works again after.

### Check 6. Different apps

Dictate one sentence into each of these, with the cursor in a text box:

1. **Word**, in a document.
2. **Excel**, in a cell (click the cell, or double-click it to edit). Note which you did.
3. **A web browser**, in a text box on any web page (for example a search box or a comment
   box).
4. **Windows Terminal** (or PowerShell), at the prompt. Do not press Enter afterwards: say
   something harmless like "echo hello".

**Pass if:** each time the text appears where the cursor was. In the terminal the words
should be as spoken, without a capital letter or full stop added.

### Check 7. Places Wren must not paste

1. **A password box.** Open a web page with a login form (for example
   https://github.com/login), click in the **password** box and dictate. The program should
   print `Couldn't paste into ...: Wren doesn't type into password fields.` Nothing appears
   in the password box.
2. **An app running as administrator.** Click Start, type **Notepad**, right-click it, choose
   **Run as administrator**, and accept. Click in that Notepad and dictate. The program should
   print that Windows doesn't let Wren type into apps running as administrator, and that
   your text is on the clipboard. Press **Ctrl+V** yourself: the text should paste.
3. **Moving away while it works.** Hold Right Ctrl in Notepad, say a long sentence, let go,
   and *immediately* click into a different app (for example the browser address bar). The
   program should print `Couldn't paste into Notepad: The cursor moved to a different field`.
   Nothing should be pasted into the browser. Press Ctrl+V: the text should paste.

**Pass if:** nothing is pasted in the wrong place in all three, and each time the text was
on the clipboard as described.

### Check 8. What was on your clipboard comes back

For each of these, first copy the item, then dictate into Notepad, then wait two seconds and
paste (Ctrl+V) into the place named:

1. **Text:** copy a sentence from a web page. Paste into Notepad afterwards: your sentence,
   not the dictation.
2. **An image:** right-click an image on a web page, choose **Copy image**. Paste into Word or
   Paint afterwards: the image.
3. **Files:** in File Explorer, select two files and press Ctrl+C. Paste into another folder
   afterwards: the files are copied.
4. **An Excel range:** select a few cells in Excel, press Ctrl+C. Paste into another part of
   the sheet afterwards: the values arrive (the "marching ants" border around the copied
   cells may disappear; that is expected).

Also open the clipboard history (**Windows key + V**) once: the dictated text should **not**
be listed there.

**Pass if:** each original item pastes correctly afterwards, every dictation was inserted,
and dictations never appear in clipboard history.

### Check 9. A keyboard with AltGr

1. Add a German keyboard: Settings, Time & language, Language & region, your language's
   **...** menu, Language options, Add a keyboard, **German**. Switch to it with
   **Windows key + Space**.
2. With the default key (Right Ctrl), dictate into Notepad. It should work as before.
3. Close the program and start it again with `--key right_alt` at the end. The program prints
   a note about AltGr.
4. In Notepad press **Right Alt + Q** quickly. It should type **@** and not dictate.
5. Hold **Right Alt** alone and dictate. It should work, and Notepad's menu should not get
   highlighted when you let go.
6. Switch back to your usual keyboard (Windows key + Space) and start the program again
   without `--key`.

**Pass if:** steps 2, 4 and 5 behave as described.

### Check 10. Fixing a word afterwards

1. In Notepad, type a line of your own first, then press Enter.
2. Dictate a sentence that includes a name Wren is likely to get wrong (for example
   "Supabase" or a colleague's surname).
3. Within 10 seconds, fix just that word by hand.
4. Within about 15 seconds the program should print
   `You changed "..." to "..." in Notepad. Wren would offer to remember that spelling.`

**Pass if:** the message appears even though the field already had your own line in it.
(Finding R22: the old app only noticed corrections in empty fields.)

### Check 11. Copy-only mode

Close the program, start it again with `--copy-only` at the end, and dictate in Notepad. The
program prints `copied to the clipboard only`. Nothing appears in Notepad until you press
Ctrl+V.

**Pass if:** it behaves that way.

## Results

| Check | Result (Pass / Fail / Skipped) | Notes |
| --- | --- | --- |
| Step 3. Computer's Notepad test | | |
| 1. Hold to dictate in Notepad | | |
| 2. Hands-free, key and silence | | |
| 3. Quick tap and Esc | | |
| 4. Right Ctrl still works as Ctrl | | |
| 5. Pause | | |
| 6a. Word | | |
| 6b. Excel | | |
| 6c. Browser | | |
| 6d. Windows Terminal | | |
| 7a. Password box | | |
| 7b. App as administrator | | |
| 7c. Moving away | | |
| 8a. Clipboard: text | | |
| 8b. Clipboard: image | | |
| 8c. Clipboard: files | | |
| 8d. Clipboard: Excel range | | |
| 8e. Not in clipboard history | | |
| 9. AltGr keyboard | | |
| 10. Fixing a word afterwards | | |
| 11. Copy-only | | |

## What was already checked automatically (30 November 2026)

For reference; you don't need to repeat these.

- The keyboard hook installed on this PC, reported the key going down and up, ignored Wren's
  own keystrokes, kept working after being removed and put back, and let the key through
  while paused.
- With Notepad in front, Wren found the right window, program name ("Notepad") and text box,
  saw that it was not a password box and not running as administrator, and pasted a test
  line into it. Reading the text back afterwards did not work in that run, because someone
  was using the PC at the same time; the pasted line was visible in Notepad. Step 3 repeats
  this test with nobody using the PC.
- The test program loaded the speech model, installed the key, and closed cleanly.
- Not checked, because it needs a person or would type into whatever app was in front:
  speaking, real keys, every app above, the clipboard contents, AltGr and clipboard history.
