"""Builds the Spike A test set in data/: 16 kHz mono 16-bit WAVs plus manifest.json.

- ls/*.wav: all 73 utterances of hf-internal-testing/librispeech_asr_dummy (LibriSpeech, CC BY 4.0)
- long/long60.wav: consecutive LibriSpeech utterances joined with 0.4 s silence, about 60 s
- tts/*.wav: written by tts.ps1 (Windows SAPI, synthetic dictation-style sentences)
"""
import json, subprocess, sys, wave, urllib.request
from pathlib import Path

import pyarrow.parquet as pq

root = Path(sys.argv[1])
data = root / "data"
(data / "ls").mkdir(parents=True, exist_ok=True)
(data / "long").mkdir(exist_ok=True)
pq_path = root / "dl" / "librispeech_dummy" / "validation.parquet"
pq_path.parent.mkdir(parents=True, exist_ok=True)
if not pq_path.exists():
    url = "https://huggingface.co/datasets/hf-internal-testing/librispeech_asr_dummy/resolve/main/clean/validation-00000-of-00001.parquet"
    urllib.request.urlretrieve(url, pq_path)

table = pq.read_table(pq_path).to_pylist()
items = []
for row in table:
    uid = row["id"]
    raw = row["audio"]["bytes"]
    out = data / "ls" / f"{uid}.wav"
    if not out.exists():
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", "pipe:0", "-ar", "16000", "-ac", "1", "-sample_fmt", "s16", str(out)],
                       input=raw, check=True)
    with wave.open(str(out)) as w:
        dur = w.getnframes() / w.getframerate()
    items.append({"id": uid, "set": "librispeech", "wav": str(out), "ref": row["text"], "seconds": round(dur, 3)})

# ~60 s clip from consecutive utterances (same chapter order as the dataset).
gap = b"\x00\x00" * int(16000 * 0.4)
frames, refs, total = [], [], 0.0
for it in items:
    with wave.open(it["wav"]) as w:
        frames.append(w.readframes(w.getnframes()))
    refs.append(it["ref"])
    total += it["seconds"] + 0.4
    if total >= 60:
        break
long_path = data / "long" / "long60.wav"
with wave.open(str(long_path), "wb") as w:
    w.setnchannels(1); w.setsampwidth(2); w.setframerate(16000)
    w.writeframes(gap.join(frames))
items.append({"id": "long60", "set": "long", "wav": str(long_path), "ref": " ".join(refs), "seconds": round(total - 0.4, 3)})

tts_manifest = data / "tts" / "tts.json"
if tts_manifest.exists():
    items.extend(json.loads(tts_manifest.read_text(encoding="utf-8-sig")))

(data / "manifest.json").write_text(json.dumps(items, indent=1), encoding="utf-8")
by = {}
for it in items:
    by.setdefault(it["set"], []).append(it["seconds"])
for k, v in by.items():
    print(f"{k}: {len(v)} files, {sum(v):.1f} s total, {min(v):.1f}-{max(v):.1f} s")

