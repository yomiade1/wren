# M2 manual checklist: audio and speech

For the owner, on the Windows PC. About 20 minutes, most of it the 10-minute cap check.
The app does not use the microphone or the engine yet (that is M3 to M5), so these checks use
the developer tool `wren-speech-tool`.

## Setup (once)

```powershell
powershell -File scripts\fetch-deps.ps1
cargo build --release -p wren-speech --features sherpa --bin wren-speech-tool
$tool = "target\release\wren-speech-tool.exe"
& $tool devices        # lists microphones; * marks the Windows default
```

`record` shows a level meter and live captions (`… text`) while you speak. Press **Enter** to
stop and see the final text, or type **c** then Enter to cancel. Use `--mic "<id>"` with an ID
from `devices` to choose a device; without it, recording follows the Windows default.

Write down pass or fail for each line, with a note for anything odd.

## Checks

1. **Default microphone.** `& $tool record`, say a sentence or two, press Enter.
   - Pass: the meter moves when you speak, captions appear within about a second, the final
     text matches what you said.
2. **Non-default microphone.** Pick a device that is not the default:
   `& $tool record --mic "<id>"`.
   - Pass: "started on:" names that device and the text is right.
3. **Start and stop cues are not recorded.** Use speakers, not a headset, and a microphone
   that can hear them (a webcam or laptop mic). `& $tool record`, stay silent for 3 seconds,
   press Enter.
   - Pass: you hear a rising two-note sound at the start and a falling one at the end, and
     the final text is "(nothing heard)", not a word made from the beep.
   - Then `& $tool record --no-cues`: no sounds play.
4. **Unplug during recording, chosen device.** `& $tool record --mic "<USB mic id>"`, speak,
   unplug the USB microphone mid-sentence.
   - Pass: within about 2 seconds it prints "capture ended by itself: DeviceLost", then the
     text of what you said before unplugging. Nothing hangs. Plug it back in and run
     `record` again: it works.
5. **Unplug during recording, following the default.** Make the USB mic the Windows default.
   `& $tool record` (no `--mic`), speak, unplug it, keep speaking.
   - Pass: it prints "switched to:" with the new default device and keeps recording; the
     final text has what you said on both devices (a short gap is fine).
6. **Bluetooth headset.** Connect a Bluetooth headset, make it the default input, run checks
   1 and 5 with it (turn the headset off instead of unplugging).
   - Pass: same as 1 and 5. Note how long the text takes and whether the audio sounded
     narrow (hands-free mode); that is expected for Bluetooth microphones.
7. **10-minute cap.** `& $tool record`, leave it running (talk now and then).
   - Pass: at 10:00 it prints "capture ended by itself: TimeLimit" and shows the text. It
     does not need Enter. Transcribing 10 minutes should take under about 30 seconds.
8. **Cancel during transcription.** Make or pick a long recording (5+ minutes, any of WAV,
   MP3, M4A or MP4), then `& $tool transcribe "<file>"` and press Enter while the percentage
   is still climbing.
   - Pass: it stops within about 2 seconds and prints "Cancelled." with no segments.
9. **File formats.** `& $tool transcribe "<file>"` on one real MP3, one M4A (a phone voice
   memo is ideal) and one MP4 video with speech.
   - Pass: progress reaches 100% and the timed segments match the speech.
10. **Real voice accuracy.** Not pass/fail. Dictate a few typical messages (names, times,
    numbers) with check 1 and note anything the engine gets wrong; this is the first time the
    engine hears a real voice (Spike A used recordings and synthetic speech).

## What the agent checked on this PC (2026-11-28)

- `devices` listed both microphones (Logi USB Headset as default, webcam mic) with their
  endpoint IDs and full names.
- `record --seconds 3` on the default and on the webcam mic: capture started on the right
  device, the level meter showed room noise, the first ~0.2 s was muted for the start cue,
  the time limit ended capture by itself, and silence gave "(nothing heard)".
- An unknown endpoint ID failed with "The microphone chosen in Wren isn't connected."
- `transcribe` on WAV and MP3 versions of the model's sample gave the right text with
  timings; a model folder under a non-ASCII path loaded; cancelling a 2-minute file worked
  (automated test).
- Not checked: anything needing speech, hearing the cues, unplugging, Bluetooth, and the
  full 10-minute cap with a real microphone (the cap is unit-tested with the fake
  microphone).
