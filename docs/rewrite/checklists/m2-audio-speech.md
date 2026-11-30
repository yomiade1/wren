# Checking microphone recording and speech recognition (milestone 2)

**Status:** not run yet. Put off on 30 November 2026; it must be done before the final
release work (milestone 8) at the latest.

## What this is for

Wren can now record from a microphone and turn speech into text, but the Wren app itself does
not use this yet. Until it does, these checks use a small test program called
`wren-speech-tool`. You type commands into PowerShell (a window where you type instructions
instead of clicking) and it shows what it hears.

The computer checked everything it can check by itself. What is left needs a person: someone to
speak, listen, and plug and unplug things.

**Time needed:** about 30 minutes. Most of that is one test that records for 10 minutes.

**You will need:**

- This PC, with the Wren project folder at `D:\Projects\wren`.
- The USB microphone or headset you normally use, plus a second microphone if you have one
  (a webcam or laptop microphone is fine).
- Speakers (not headphones) for check 3.
- A Bluetooth headset, if you have one, for check 6. Skip check 6 if you don't.
- For checks 8 and 9: a few audio and video files with someone talking. You can make them on
  this PC; see "Making test files" below.

Write down the result of each check in the table at the end: **Pass**, **Fail**, or
**Skipped**, plus a short note about anything that looked odd. If something fails, copy the
words the program printed into your note. That text is what is needed to find the problem.

## Before you start (once)

### 1. Open PowerShell in the Wren folder

1. Click the Start button, type **PowerShell**, and open **Windows PowerShell**.
2. A window with a blinking cursor opens. Type this line and press **Enter**:

   ```
   cd D:\Projects\wren
   ```

   The line in front of the cursor should now end in `D:\Projects\wren>`.

**How to type a command in this checklist:** each grey box is one command. Copy the whole line
(select it, then Ctrl+C), click in the PowerShell window, paste with a right-click, then press
**Enter**. Wait until the blinking cursor comes back before typing the next command.

### 2. Get the speech files and build the test program

Run these two commands, one after the other:

```
powershell -File scripts\fetch-deps.ps1
```

This downloads the speech recognition files (about 110 MB) and checks they are not damaged.
Lines ending in `ok`, `verified` or `extracted` are good. Red text means something went
wrong; write it down.

```
cargo build --release -p wren-speech --features sherpa --bin wren-speech-tool
```

This builds the test program. The first time it can take several minutes and prints many lines.
It is finished when the last line starts with `Finished`.

### 3. List your microphones

```
.\target\release\wren-speech-tool.exe devices
```

You get one pair of lines per microphone, for example:

```
* Microphone (2- Logi USB Headset)
    {0.0.1.00000000}.{b9aab4cf-d515-42d6-bb89-182eb0312251}
  Input terminal (Mic-j5 WebCam JVCU100)
    {0.0.1.00000000}.{eab3a72b-3900-4d53-9c40-a2253847cfd4}
```

- The first line is the microphone's name. A `*` in front means it is the one Windows uses at
  the moment (the "default").
- The second line, starting with `{0.0.1`, is the microphone's **ID**: a code that names that
  one device. Some checks ask you to type an ID. To copy one, select the whole line with the
  mouse (from `{` to the last `}`), then press **Enter** to copy it. Paste it with a
  right-click.

### How recording works in these checks

When you run a `record` command:

- It prints `started on:` and the microphone's name.
- A bar like `[########          ]` moves when you speak. That shows the sound level.
- Lines starting with `…` appear while you talk. They show what Wren hears so far and can
  change as you keep talking.
- Press **Enter** when you have finished speaking. After a moment the final text appears on
  its own line.
- To cancel instead, type the letter **c** and then press **Enter**. Nothing is kept.
- If the program seems stuck, press **Ctrl+C** to stop it, and write that down as a fail.

### Changing which microphone Windows uses (needed in checks 5 and 6)

Open **Settings**, then **System**, then **Sound**. Under **Input**, pick the microphone in the
list "Choose a device for speaking or recording". Wren follows this choice unless a command
names a microphone ID.

## The checks

### Check 1. Your usual microphone

Make sure your usual microphone is the Windows default (it has the `*` in the device list).

```
.\target\release\wren-speech-tool.exe record
```

Say one or two normal sentences, then press **Enter**.

**Pass if:** the bar moves while you speak, `…` lines appear within about a second of you
starting to speak, and the final text matches what you said (small mistakes are fine, note
them).

### Check 2. A different microphone

Pick a microphone in the device list that does **not** have the `*`, and copy its ID. Type the
command below, but replace `PASTE-ID-HERE` with the ID. Keep the quotation marks.

```
.\target\release\wren-speech-tool.exe record --mic "PASTE-ID-HERE"
```

Speak a sentence, then press **Enter**.

**Pass if:** the `started on:` line names the microphone you chose, and the text is right.

If you only have one microphone, mark this **Skipped**.

### Check 3. The start and stop sounds are not recorded

Wren plays a short sound when recording starts and another when it stops. This check makes
sure the microphone does not pick those sounds up and turn them into words.

1. Unplug or switch off your headset so the sound comes out of the **speakers**.
2. In the Sound settings, choose a microphone that can hear the speakers (a webcam or laptop
   microphone).
3. Run:

   ```
   .\target\release\wren-speech-tool.exe record
   ```

4. Say nothing for about 3 seconds, then press **Enter**.

**Pass if:** you hear two short rising notes at the start and two falling notes at the end,
and the final text says `(nothing heard)`. It fails if a word appears even though you were
silent.

Then run it once more without the sounds:

```
.\target\release\wren-speech-tool.exe record --no-cues
```

**Pass if:** this time no sounds play. Press **Enter** to finish.

### Check 4. Unplugging the microphone you chose

This uses a USB microphone that you choose by its ID, then unplug.

1. Plug in the USB microphone and run the device list again to copy its ID.
2. Run (with the ID pasted in):

   ```
   .\target\release\wren-speech-tool.exe record --mic "PASTE-ID-HERE"
   ```

3. Start saying a sentence, and pull out the USB plug halfway through.

**Pass if:** within about 2 seconds the program prints
`capture ended by itself: DeviceLost`, and then shows the words you said **before** you
unplugged it. It must not freeze. Then plug the microphone back in, run check 1 again, and
make sure it still works.

### Check 5. Unplugging the microphone Windows is using

This time the program follows whatever Windows uses, and should move to another microphone
when you unplug.

1. Plug in the USB microphone and make it the Windows default in the Sound settings.
2. Make sure a second microphone is connected (webcam or laptop microphone).
3. Run:

   ```
   .\target\release\wren-speech-tool.exe record
   ```

4. Start talking, unplug the USB microphone, and **keep talking** for a few more seconds.
   Then press **Enter**.

**Pass if:** a line `switched to:` appears with the name of the other microphone, recording
carries on, and the final text includes what you said before **and** after unplugging. A
short missing bit in the middle is fine.

### Check 6. Bluetooth headset

Skip this check if you have no Bluetooth headset.

1. Connect the headset and make it the Windows default microphone in the Sound settings.
2. Repeat check 1 with it.
3. Repeat check 5, but switch the headset **off** instead of unplugging something.

**Pass if:** the results match checks 1 and 5. Also note roughly how long the final text takes
to appear. Bluetooth microphones often sound muffled or like a phone call. That is normal and
not a fail.

### Check 7. Recording stops by itself after 10 minutes

```
.\target\release\wren-speech-tool.exe record
```

Leave it running for 10 minutes. Talk now and then (or play the radio near the microphone) so
there is something to hear. Do **not** press Enter.

**Pass if:** at about the 10-minute mark it prints `capture ended by itself: TimeLimit` on its
own, and then shows the text. Turning those 10 minutes into text should take under about
30 seconds.

### Check 8. Cancelling a long file part way through

You need an audio or video file at least 5 minutes long with talking in it (see "Making test
files" below). Type the command, replacing `PATH-TO-FILE` with the file's location. Keep the
quotation marks.

```
.\target\release\wren-speech-tool.exe transcribe "PATH-TO-FILE"
```

A percentage counts up. While it is still well below 100%, press **Enter**.

**Pass if:** within about 2 seconds it stops and prints a message containing `Cancelled.`,
and no text from the file is shown.

**Tip for file locations:** in File Explorer, hold **Shift**, right-click the file, and choose
**Copy as path**. Then paste it into the command in place of `"PATH-TO-FILE"`. It already
includes the quotation marks.

### Check 9. Different kinds of files

Run the same `transcribe` command (without pressing Enter this time) on:

- an **MP3** file (for example a podcast episode),
- an **M4A** file (a recording from a phone, or from the Windows Sound Recorder app),
- an **MP4** video with someone talking (for example a phone video, or one from the Windows
  Camera app).

**Pass if:** the percentage reaches 100%, and lines appear like
`[   12.40 -    15.80] text of what was said`. The numbers are the start and end time in
seconds. Check that the text matches the speech and that the times are roughly right.

### Check 10. How well it understands you

This is not pass or fail. Run check 1 a few times and say the kind of things you would
normally dictate: names, times, dates, amounts of money, email-style sentences. Note any words
it gets wrong. This is the first time the speech recognition hears your real voice; until now
it was only tested with recordings and computer-generated speech.

## Making test files

- **M4A:** open the **Sound Recorder** app from the Start menu, record yourself talking (or
  hold the microphone near a radio or video). Five minutes or more gives you a file for
  check 8 as well. Recordings are saved in your **Documents\Sound Recordings** folder.
- **MP4:** open the **Camera** app, switch to video, and record yourself talking for a
  minute. Videos are saved in **Pictures\Camera Roll**.
- **MP3:** any podcast or audio book you have downloaded will do.

## Results

| Check | Result (Pass / Fail / Skipped) | Notes |
| --- | --- | --- |
| 1. Usual microphone | | |
| 2. Different microphone | | |
| 3. Start and stop sounds not recorded | | |
| 4. Unplugging the chosen microphone | | |
| 5. Unplugging the default microphone | | |
| 6. Bluetooth headset | | |
| 7. Stops after 10 minutes | | |
| 8. Cancelling a long file | | |
| 9. MP3, M4A and MP4 files | | |
| 10. How well it understands you | (no pass/fail) | |

## What was already checked automatically (28 November 2026)

For reference; you don't need to repeat these.

- The device list showed both microphones on this PC with their full names.
- Recording worked on both the default and the second microphone, and it stopped by itself at
  a short time limit.
- A microphone ID that is not connected gave the message "The microphone chosen in Wren isn't
  connected."
- WAV and MP3 versions of a sample recording were turned into the right text with the right
  times.
- Cancelling a 2-minute file worked.
- Not checked, because it needs a person: speaking, hearing the sounds, unplugging,
  Bluetooth, and the full 10 minutes on a real microphone.
