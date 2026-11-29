"""Benchmark a whisper.cpp model with the official whisper-cli. Usage: bench_whisper.py ROOT MODEL_FILE THREADS

One process per file. decode_s = whisper's own 'total time' minus 'load time', i.e. the time
with the model already loaded, as in the app. Uses whisper-cli defaults (beam 5, best-of 5).
"""
import json, re, subprocess, sys, time
from pathlib import Path

import psutil

root, model_file, threads = Path(sys.argv[1]), sys.argv[2], int(sys.argv[3])
cli = next((root / "dl" / "whisper-bin" / "x").rglob("whisper-cli.exe"))
model = root / "models" / "whisper" / model_file
items = json.loads((root / "data" / "manifest.json").read_text(encoding="utf-8"))
ms = lambda name, err: float(re.search(rf"{name}\s*=\s*([\d.]+) ms", err).group(1)) / 1000


def run(wav):
    p = subprocess.Popen([str(cli), "-m", str(model), "-f", wav, "-t", str(threads), "-l", "en", "-nt"],
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace")
    ps, peak = psutil.Process(p.pid), 0
    while p.poll() is None:
        try:
            peak = max(peak, ps.memory_info().peak_wset)
        except psutil.Error:
            pass
        time.sleep(0.02)
    out, err = p.communicate()
    assert p.returncode == 0, err[-2000:]
    return " ".join(out.split()), ms("load time", err), ms("total time", err), peak / 2**20


run(items[0]["wav"])  # warm file cache
rows, load_s, peak = [], 0, 0
for it in items:
    text, load, total, pk = run(it["wav"])
    load_s, peak = max(load_s, load), max(peak, pk)
    rows.append({"id": it["id"], "set": it["set"], "seconds": it["seconds"], "decode_s": total - load, "hyp": text, "ref": it["ref"]})

key = "whisper-" + model_file.removeprefix("ggml-").removesuffix(".bin")
out = {"engine": "whisper.cpp b5907", "key": key, "model": model_file, "threads": threads, "load_s": load_s,
       "rss_base_mb": 0, "peak_wset_mb": peak, "rows": rows, "paced": []}
(root / "results" / f"{key}-t{threads}.json").write_text(json.dumps(out, indent=1), encoding="utf-8")
ta = sum(r["seconds"] for r in rows); td = sum(r["decode_s"] for r in rows)
print(f"{key} t{threads}: load {load_s:.1f}s, RTF {td / ta:.3f}, peak {peak:.0f} MB")
