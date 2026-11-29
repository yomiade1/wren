# Decision: speech engine (M0 Spike A)

Date: 2026-11-28. Status: **decided by the owner on 2026-11-28** (D2): sherpa-onnx, with Parakeet TDT 110M int8 bundled and Parakeet TDT 0.6B v2 (English) and v3 (multilingual) as optional downloads. No Windows Speech fallback (D3).

## Recommendation

- **Engine: sherpa-onnx** (Apache-2.0) through its official Rust crate `sherpa-onnx` 2.0.3 (static linking, ONNX Runtime on the CPU). One engine covers the bundled model, the optional larger models and file transcription.
- **Bundled model: NVIDIA Parakeet TDT 110M, int8** (136 MB, English, CC-BY-4.0).
  - 4.6% WER on LibriSpeech.
  - About 0.2 s from releasing the key to final text for a typical 2–10 s dictation.
  - Real-time factor 0.04 on 2 threads.
  - Output has punctuation and capitals. Numbers come out as words ("twelve hundred dollars"), so the formatter's spoken-number rules (M1) do that conversion.
- **Optional downloads:**
  - Parakeet TDT 0.6B v2, int8: 661 MB, English, the most accurate model tested (3.0% WER), about 0.6–0.7 s to final.
  - Parakeet TDT 0.6B v3, int8: 671 MB, 25 European languages, for non-English users. Both CC-BY-4.0.
- **Windows Speech fallback (D3): not needed.** The bundled model is at least 25× faster than real time even on 2 threads. The test PC is not a low-end machine, though, so confirm on a real low-end laptop in M2 or M8.
- **Live captions (gap 1):** don't use a true streaming model yet. The only streaming model tested (Nemotron 0.6B, 160 ms chunks) was at the edge of real time on 4 threads. M2 should instead re-decode the growing recording with the bundled model every 0.5–1 s, which costs about 0.04 s of CPU per second of audio, and measure the result.
- **Not recommended:**
  - whisper.cpp: every clip is padded to 30 s, so short dictation is slow on the CPU (1.6–5.6 s to final; 25 s for large-v3-turbo), and it is less accurate than Parakeet at the same size.
  - Moonshine: fast and MIT, but it loops on audio longer than about 30 s and is less accurate.

## Machine and method

- PC: Intel Core i7-9700 (8 cores, 8 threads, 3.0 GHz), 32 GB RAM, Windows 11 build 26300. The RTX 2060 was not used; everything ran on the CPU.
- Engines:
  - sherpa-onnx 2.0.3 via its Python wheel. Same native library as the Rust crate. In-process timing.
  - whisper.cpp build b5907 (`whisper-bin-x64.zip`, CPU) via `whisper-cli.exe`. Default beam 5 / best-of 5. Decode time is whisper's own "total time − load time".
- Every model is loaded once and warmed up. "Final" is the time from handing over the finished recording to having text, which is what a person waits for after releasing the key.
- The streaming model also had a paced run: 160 ms chunks fed at speaking speed. First partial is measured from the start of speech; final is measured from the moment speech ended.
- Test audio, identical for every engine, 16 kHz mono:
  - **LS:** all 73 utterances of `hf-internal-testing/librispeech_asr_dummy` (LibriSpeech dev-clean, CC BY 4.0). 481 s in total, 1.6–29 s each.
  - **60 s:** the first 11 of those joined with 0.4 s gaps (64 s), to test long recordings.
  - **TTS:** 10 dictation-style sentences (names, times, money, percentages) spoken by Windows SAPI "Microsoft David". This is **synthetic** speech: it checks formatting and vocabulary, not real-voice accuracy.
- WER: reference and output both go through one normaliser. It lowercases, drops punctuation, converts number words to digits ("twelve hundred" and "$1,200" both become "1200 dollars"), and maps "dr" to "doctor". See `engine-bench/wer.py`.
- Memory: peak working set of the process, including Python and NumPy (about 34 MB at start) for sherpa-onnx, or of `whisper-cli.exe` for whisper. It peaks on the 29 s and 64 s inputs.

## Results

4 threads unless the second column says 2. Disk size is the files the engine loads.

| Model | Thr | Disk MB | LS WER % | 60 s WER % | TTS WER % | RTF | Final, 2–10 s utterances, median / p90 (s) | Final, 64 s clip (s) | First partial (s) | Peak RAM MB |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **Parakeet TDT 110M int8** | 2 | 136 | 4.6 | 6.0 | 0.9 | 0.037 | 0.18 / 0.29 | 2.9 | batch | 743 |
| Parakeet TDT 110M int8 | 4 | 136 | 4.6 | 6.0 | 0.9 | 0.041 | 0.21 / 0.31 | 2.9 | batch | 745 |
| **Parakeet TDT 0.6B v2 int8** | 2 | 661 | 3.0 | 2.0 | 2.6 | 0.117 | 0.55 / 0.98 | 8.5 | batch | 1616 |
| Parakeet TDT 0.6B v2 int8 | 4 | 661 | 3.0 | 2.0 | 2.6 | 0.159 | 0.72 / 1.34 | 9.4 | batch | 1616 |
| Parakeet TDT 0.6B v3 int8 (multilingual) | 4 | 671 | 4.1 | 4.0 | 6.8 | 0.243 | 1.11 / 2.16 | 13.8 | batch | 1627 |
| Nemotron streaming 0.6B int8, 160 ms | 4 | 662 | 5.4 | 5.3 | 4.3 | 1.47 unpaced | 1.03 / 2.73 (paced) | 4.5 (paced) | 1.1 | 786 |
| Moonshine tiny en (2026, quantised) | 2 | 44 | 10.6 | 347 | 1.7 | 0.053 | 0.11 / 0.19 | 18.2 | batch | 844 |
| Moonshine base en (2026, quantised) | 4 | 141 | 7.5 | 393 | 2.6 | 0.097 | 0.24 / 0.38 | 31.1 | batch | 1016 |
| whisper tiny.en q5_1 | 4 | 32 | 10.0 | 9.9 | 4.3 | 0.596 | 2.62 / 6.82 | 7.8 | batch | 194 |
| whisper base.en q5_1 | 2 | 60 | 9.5 | 10.6 | 1.7 | 0.415 | 2.67 / 3.05 | 11.7 | batch | 258 |
| whisper base.en q5_1 | 4 | 60 | 9.5 | 10.6 | 1.7 | 0.321 | 1.63 / 3.66 | 6.6 | batch | 260 |
| whisper small.en q5_1 | 4 | 190 | 5.4 | 10.6 | 0.9 | 0.864 | 5.64 / 6.29 | 21.8 | batch | 527 |
| whisper large-v3-turbo q5_0 | 4 | 574 | 4.0 | 6.6 | 0.0 | 3.77 | 25.5 / 26.5 | 84.4 | batch | 872 |

Full table, with the sample outputs: `engine-bench/results.md`.

How to read it:

- **2 vs 4 threads.** Two threads were as fast as or faster than four for every sherpa-onnx model, so ONNX Runtime's threading overhead outweighs the gain on short inputs. M2 should default to 2 threads and tune it.
- **TTS outputs differ in style, not just accuracy.** Parakeet 110M and Nemotron write numbers as words. Parakeet 0.6B, Moonshine and whisper write digits but vary: "3.30", "330", "3:30", "for$1,200". The formatter has to tidy these up whichever model is used.
- **Moonshine on long audio.** On the 64 s clip, tiny produced 572 words against a 151-word reference by looping on "The cash.". It needs to be split on silence before decoding.
- **Nemotron.** Run unpaced, it decodes at 1.47× real time. Run paced, it keeps up on short utterances but finishes 4.5 s late on the 64 s clip. 160 ms chunks are too fine for this CPU. Larger-chunk exports (560 ms, 1120 ms) exist but were not tested.

## Per-engine notes

**sherpa-onnx**
- Code: Apache-2.0.
- Rust: the official crate `sherpa-onnx` 2.0.3 (repository k2-fsa/sherpa-onnx) links statically by default.
  - Its build script `sherpa-onnx-sys` **downloads prebuilt libraries from GitHub during the build without checking a hash**. M2 must pin the archive: store or cache it with our own SHA-256 and point `SHERPA_ONNX_ARCHIVE_DIR` (or `SHERPA_ONNX_LIB_DIR`) at it, so CI and offline builds are reproducible. Not tried in this spike.
- Size: the Windows release with ONNX Runtime is 26 MB compressed (`sherpa-onnx-v2.0.3-win-x64-shared-MD-Release-no-tts`). The effect on `wren.exe`'s size was not measured.
- GPU: DirectML and CUDA providers exist but were not tested.

**Parakeet (NVIDIA)**
- Licence: CC-BY-4.0 for TDT 110M (model card `nvidia/parakeet-tdt_ctc-110m`), 0.6B v2 and 0.6B v3. Commercial use is allowed with attribution; Wren must credit NVIDIA and link the licence in its About/licences screen.
- The 110M file tested is the sherpa-onnx export of the TDT branch of that hybrid model.

**Nemotron speech streaming 0.6B (NVIDIA)**
- Licence: NVIDIA Open Model License ("ready for commercial/non-commercial use"). Read the terms before shipping it.

**Moonshine (Moonshine AI)**
- Code and **English** models: MIT.
- Models for **other languages are under the non-commercial Moonshine Community License.** Don't use them.

**whisper.cpp**
- Code: MIT. OpenAI Whisper weights: MIT. Rust crate: `whisper-rs` 0.16.0, which builds whisper.cpp from source and needs CMake.
- Build b5907 also ships a `parakeet-cli.exe`, so whisper.cpp has added Parakeet support. It was not benchmarked. It could be a fallback route to the same models if sherpa-onnx's Rust crate becomes a problem.

## Reproducing

Scripts are in `docs/rewrite/decisions/engine-bench/`. Run them from a scratch folder with this layout: `scripts/` (copy the scripts there), `dl/`, `models/`, `data/`, `results/`, and a Python venv in `venv/` with `sherpa-onnx==2.0.3 numpy pyarrow psutil`. ffmpeg must be on PATH.

```bash
bash scripts/download.sh                       # binaries and models, one folder per archive
powershell -File scripts/tts.ps1 -Out data/tts
venv/Scripts/python -I scripts/prep_data.py .  # LibriSpeech subset, 64 s clip, manifest
venv/Scripts/python -I scripts/bench_sherpa.py . parakeet-110m 2
venv/Scripts/python -I scripts/bench_whisper.py . ggml-base.en-q5_1.bin 4
venv/Scripts/python -I scripts/summarize.py .
```

Sources (official releases only):
- sherpa-onnx binaries: `github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/sherpa-onnx-v2.0.3-win-x64-shared-MD-Release-no-tts.tar.bz2`.
- sherpa-onnx models: `github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/<name>.tar.bz2`.
- whisper.cpp: `github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip`.
- whisper models: `huggingface.co/ggerganov/whisper.cpp`.

SHA-256 of what was tested:

```
88adaac47d3b3fe5b341634fd17f8287340d1b99e23ba1b5a57ffc0a2a38d0bc  sherpa-onnx-v2.0.3-win-x64-shared-MD-Release-no-tts.tar.bz2
f628312e9fdf8686374cb01a69425c41732529d540860311f16f37cbc32cfe9b  sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8.tar.bz2
6fc4426b54aa549a0019b8a75b8dea59164e71790a37ac56a045ad57f915f714  sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8.tar.bz2
1495e91b59d7fc53ddca91f3431758ec99f8fa253fdb0e1e851be0f72b14b0f9  sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2
0ae73a41cd51599dc7cac9ac083d9d35de53d762ca45923505fde47a3751814b  sherpa-onnx-nemotron-speech-streaming-en-0.6b-160ms-int8-2026-04-25.tar.bz2
9ec31b342d8fa3240c3b81b8f82e1cf7e3ac467c93ca5a999b741d5887164f8d  sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27.tar.bz2
43232c1d13013d37317163baec3135bd771a186a4356f28c889bab453bb0e891  sherpa-onnx-moonshine-base-en-quantized-2026-02-27.tar.bz2
ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b  whisper-bin-x64.zip (b5907)
c77c5766f1cef09b6b7d47f21b546cbddd4157886b3b5d6d4f709e91e66c7c2b  ggml-tiny.en-q5_1.bin
4baf70dd0d7c4247ba2b81fafd9c01005ac77c2f9ef064e00dcf195d0e2fdd2f  ggml-base.en-q5_1.bin
bfdff4894dcb76bbf647d56263ea2a96645423f1669176f4844a1bf8e478ad30  ggml-small.en-q5_1.bin
394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2  ggml-large-v3-turbo-q5_0.bin
```

## Not measured

- **Real voices into a real microphone,** including accents, noise and a Bluetooth headset. LibriSpeech is clean read speech and the TTS set is synthetic. The owner should dictate a few sentences once M2 wires the engine in.
- **A real low-end PC.** "2 threads on an i7-9700" is only a stand-in for one.
- **The Rust crate itself:** build time, binary size, and memory without Python. Peak RAM above includes long inputs; memory for a 5 s dictation alone was not separated out.
- **GPU** (DirectML or CUDA) and **whisper.cpp's Parakeet support.**
- **Pseudo-streaming** with the bundled model for live captions, and larger-chunk streaming models.
- **Non-English accuracy** for Parakeet v3. Only English audio was used.
- **Vosk** and **Windows Speech:** skipped. Vosk has no official Windows command-line binary to benchmark the same way, so it is unmeasured. Windows Speech is out of scope unless D3 is reopened.

## M2 implementation notes (2026-11-28)

What changed from the recommendation, and what was measured with the Rust crate on the same PC.

- **Linked as DLLs, not statically.** `sherpa-onnx` 2.0.3 uses the `shared` feature (archive `sherpa-onnx-v2.0.3-win-x64-shared-MT-Release-lib.tar.bz2`, SHA-256 `61a0b037…95e7fb`, pinned in `scripts/fetch-deps.ps1`). The static archive was built with a newer MSVC STL than the documented toolchain (VS 2019 Build Tools, MSVC 14.29) and fails to link (unresolved `__std_find_trivial_4` and similar). It is also built with the static C runtime (`/MT`) while Rust uses `/MD`. The DLLs carry their own runtime, so any MSVC links them.
- **Ship two DLLs next to `wren.exe`:** `sherpa-onnx-c-api.dll` (5.5 MB) and `onnxruntime.dll` (17.8 MB). `sherpa-onnx-cxx-api.dll` and `onnxruntime_providers_shared.dll` are not needed for the CPU engine. They must sit in the executable's folder: Windows 11 has its own, older `C:\Windows\System32\onnxruntime.dll` (ONNX Runtime 1.17), and a process that finds that one first crashes ("requested API version [28] is not available"). The installer work (M7) must bundle both DLLs beside `wren.exe`.
- **No unverified download at build time.** `.cargo/config.toml` sets `SHERPA_ONNX_ARCHIVE_DIR` to `.deps/dl`, where `scripts/fetch-deps.ps1` puts the archive after checking its hash. Without it the build fails instead of downloading. The library archive hash was recorded on first download from the official v2.0.3 release; the model archive hashes match the table above.
- **Model files are verified before every load** (size, then SHA-256 of each file; `wren_speech::model`). Release build: 0.53 s to verify the bundled model, 1.1 s to load it. Both must run off the UI thread at startup.
- **Accuracy and speed in Rust** match the spike: the sample `test_wavs/0.wav` (7.4 s) comes out word for word, as WAV or as MP3 via Media Foundation, in 0.2–0.5 s.
- **Live captions** (gap 1) re-decode the most recent audio every 0.7 s. Cost per decode, release, 2 threads:

  | Window | 2 s | 4 s | 6 s | 8 s | 10 s | 15 s |
  | --- | --- | --- | --- | --- | --- | --- |
  | Decode (s) | 0.057 | 0.104 | 0.152 | 0.200 | 0.248 | 0.384 |

  The default window is 6 s (about 0.15 s of work every 0.7 s while someone speaks); the interval backs off to twice the decode time on slower PCs. Measure with `wren-speech-tool live-cost <wav>`.
- **Long audio** is cut at the quietest 300 ms between 8 and 25 s and decoded piece by piece, for dictations up to the 10-minute cap and for files.
- **Paths:** a model folder under a non-ASCII path (`Jörg ü 録音`) loads correctly.
- Still not measured: a real voice, a low-end PC (D3), GPU providers.
