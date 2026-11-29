"""Benchmark one sherpa-onnx model in this process. Usage: bench_sherpa.py ROOT KEY THREADS

Offline models: per file, time from handing over the whole recording to final text (what a
person feels after releasing the key; the model is already loaded).
Streaming model: same unpaced pass for accuracy and speed, plus a real-time-paced pass on a
subset (160 ms chunks fed at speaking pace) for time to first partial and time to final after
the last chunk.
"""
import json, sys, time, wave
from pathlib import Path

import numpy as np
import psutil
import sherpa_onnx

root, key, threads = Path(sys.argv[1]), sys.argv[2], int(sys.argv[3])
proc = psutil.Process()
base_mb = proc.memory_info().rss / 2**20


def mdir(name):
    d = root / "models" / f"x-{name}" / name
    assert d.is_dir(), d
    return d


def pick(d, *cands):
    for c in cands:
        p = d / c
        if p.exists():
            return str(p)
    raise FileNotFoundError(f"{d}: {cands}")


def transducer(name):
    d = mdir(name)
    return sherpa_onnx.OfflineRecognizer.from_transducer(
        encoder=pick(d, "encoder.int8.onnx", "encoder.onnx"), decoder=pick(d, "decoder.int8.onnx", "decoder.onnx"),
        joiner=pick(d, "joiner.int8.onnx", "joiner.onnx"), tokens=str(d / "tokens.txt"),
        num_threads=threads, model_type="nemo_transducer")


def moonshine(name):
    d = mdir(name)
    return sherpa_onnx.OfflineRecognizer.from_moonshine_v2(
        encoder=str(d / "encoder_model.ort"), decoder=str(d / "decoder_model_merged.ort"),
        tokens=str(d / "tokens.txt"), num_threads=threads)


def streaming(name):
    d = mdir(name)
    return sherpa_onnx.OnlineRecognizer.from_transducer(
        tokens=str(d / "tokens.txt"), encoder=pick(d, "encoder.int8.onnx", "encoder.onnx"),
        decoder=pick(d, "decoder.int8.onnx", "decoder.onnx"), joiner=pick(d, "joiner.int8.onnx", "joiner.onnx"),
        num_threads=threads)


MODELS = {
    "moonshine-tiny": ("sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27", moonshine, False),
    "moonshine-base": ("sherpa-onnx-moonshine-base-en-quantized-2026-02-27", moonshine, False),
    "parakeet-110m": ("sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8", transducer, False),
    "parakeet-v2": ("sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8", transducer, False),
    "parakeet-v3": ("sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8", transducer, False),
    "nemotron-stream": ("sherpa-onnx-nemotron-speech-streaming-en-0.6b-160ms-int8-2026-04-25", streaming, True),
}
name, loader, is_stream = MODELS[key]


def read(path):
    with wave.open(path) as w:
        assert w.getframerate() == 16000 and w.getnchannels() == 1
        return np.frombuffer(w.readframes(w.getnframes()), dtype=np.int16).astype(np.float32) / 32768


def decode_offline(rec, samples):
    s = rec.create_stream()
    s.accept_waveform(16000, samples)
    rec.decode_stream(s)
    return s.result.text


def decode_stream_unpaced(rec, samples):
    s = rec.create_stream()
    s.accept_waveform(16000, samples)
    s.accept_waveform(16000, np.zeros(int(0.66 * 16000), dtype=np.float32))  # tail padding
    s.input_finished()
    while rec.is_ready(s):
        rec.decode_stream(s)
    return rec.get_result(s)


def decode_stream_paced(rec, samples, chunk=0.16):
    s = rec.create_stream()
    n = int(chunk * 16000)
    start = time.perf_counter()
    first = None
    for i in range(0, len(samples), n):
        target = start + i / 16000  # chunk i becomes available when it has been spoken
        now = time.perf_counter()
        if target > now:
            time.sleep(target - now)
        s.accept_waveform(16000, samples[i:i + n])
        while rec.is_ready(s):
            rec.decode_stream(s)
        if first is None and rec.get_result(s).strip():
            first = time.perf_counter() - start
    audio_end = start + len(samples) / 16000
    now = time.perf_counter()
    if audio_end > now:
        time.sleep(audio_end - now)
    # Measured from the moment the speaker stopped (audio_end), so any backlog the decoder
    # built up while falling behind real time is included.
    s.accept_waveform(16000, np.zeros(int(0.66 * 16000), dtype=np.float32))
    s.input_finished()
    while rec.is_ready(s):
        rec.decode_stream(s)
    text = rec.get_result(s)
    return text, first, time.perf_counter() - audio_end


t0 = time.perf_counter()
rec = loader(name)
load_s = time.perf_counter() - t0
items = json.loads((root / "data" / "manifest.json").read_text(encoding="utf-8"))
decode = decode_stream_unpaced if is_stream else decode_offline
decode(rec, read(items[0]["wav"]))  # warm-up

paced_only = len(sys.argv) > 4 and sys.argv[4] == "paced-only"
result_path = root / "results" / f"{key}-t{threads}.json"
rows = json.loads(result_path.read_text(encoding="utf-8"))["rows"] if paced_only else []
for it in ([] if paced_only else items):
    x = read(it["wav"])
    t = time.perf_counter()
    text = decode(rec, x)
    rows.append({"id": it["id"], "set": it["set"], "seconds": it["seconds"], "decode_s": time.perf_counter() - t, "hyp": text, "ref": it["ref"]})

paced = []
if is_stream:
    subset = [it for it in items if it["set"] == "tts"] + [it for it in items if it["set"] == "librispeech"][:15] + [it for it in items if it["set"] == "long"]
    for it in subset:
        text, first, final = decode_stream_paced(rec, read(it["wav"]))
        paced.append({"id": it["id"], "set": it["set"], "seconds": it["seconds"], "first_partial_s": first, "final_after_end_s": final, "hyp": text})

mem = proc.memory_info()
out = {"engine": "sherpa-onnx " + sherpa_onnx.__version__, "key": key, "model": name, "threads": threads,
       "load_s": load_s, "rss_base_mb": base_mb, "peak_wset_mb": mem.peak_wset / 2**20, "rows": rows, "paced": paced}
(root / "results" / f"{key}-t{threads}.json").write_text(json.dumps(out, indent=1), encoding="utf-8")
tot_a = sum(r["seconds"] for r in rows); tot_d = sum(r["decode_s"] for r in rows)
print(f"{key} t{threads}: load {load_s:.1f}s, RTF {tot_d / tot_a:.3f}, peak {mem.peak_wset / 2**20:.0f} MB")
