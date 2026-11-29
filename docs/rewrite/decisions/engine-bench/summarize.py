"""Summarise results/*.json into a Markdown table plus sample outputs. Usage: summarize.py ROOT"""
import json, statistics, sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from wer import edits, normalise

root = Path(sys.argv[1])
SIZES = {}  # key -> MB on disk of the files the engine loads


def size_mb(res):
    m = res["model"]
    p = root / "models" / "whisper" / m
    if p.exists():
        return p.stat().st_size / 1e6
    d = root / "models" / f"x-{m}" / m
    return sum(f.stat().st_size for f in d.iterdir() if f.is_file() and f.suffix in (".onnx", ".ort", ".txt") and f.name != "README.md") / 1e6


def wer(rows):
    e = n = 0
    for r in rows:
        ref, hyp = normalise(r["ref"]), normalise(r["hyp"])
        e += edits(ref, hyp); n += len(ref)
    return 100 * e / n


def pct(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(q * (len(xs) - 1))))]


lines = ["| Model | Threads | Disk MB | LS WER % | 60 s WER % | TTS WER % | RTF | Final, short (median / p90 s) | Final, 60 s clip (s) | First partial (median s) | Peak RAM MB | Load s |",
         "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"]
samples = []
for f in sorted((root / "results").glob("*.json")):
    r = json.loads(f.read_text(encoding="utf-8"))
    rows = r["rows"]
    ls = [x for x in rows if x["set"] == "librispeech"]
    lg = [x for x in rows if x["set"] == "long"]
    tts = [x for x in rows if x["set"] == "tts"]
    short = [x["decode_s"] for x in rows if x["set"] != "long" and x["seconds"] <= 10]
    rtf = sum(x["decode_s"] for x in rows) / sum(x["seconds"] for x in rows)
    if r["paced"]:
        ps = [p for p in r["paced"] if p["set"] != "long"]
        final_short = f"{statistics.median(p['final_after_end_s'] for p in ps):.2f} / {pct([p['final_after_end_s'] for p in ps], .9):.2f} (paced)"
        final_long = f"{[p for p in r['paced'] if p['set'] == 'long'][0]['final_after_end_s']:.2f} (paced)"
        first = f"{statistics.median(p['first_partial_s'] for p in ps if p['first_partial_s'] is not None):.2f}"
    else:
        final_short = f"{statistics.median(short):.2f} / {pct(short, .9):.2f}"
        final_long = f"{lg[0]['decode_s']:.2f}"
        first = "n/a (batch)"
    lines.append(f"| {r['key']} | {r['threads']} | {size_mb(r):.0f} | {wer(ls):.1f} | {wer(lg):.1f} | {wer(tts):.1f} | {rtf:.3f} | {final_short} | {final_long} | {first} | {r['peak_wset_mb']:.0f} | {r['load_s']:.1f} |")
    for x in tts[:3]:
        samples.append(f"- {r['key']}: `{x['hyp']}`")
print("\n".join(lines))
print("\nTTS samples (first three sentences):\n")
print("\n".join(samples))
