#!/usr/bin/env bash
# Spike A downloads. Each archive goes into its own new empty directory under dl/, models under models/.
set -u
S="$(cd "$(dirname "$0")/.." && pwd)"
get() { # url dest
  [ -s "$2" ] && { echo "have $2"; return; }
  curl -sSL --fail --retry 3 -o "$2.part" "$1" && mv "$2.part" "$2" && echo "got $(basename "$2") $(stat -c %s "$2")" || echo "FAILED $1"
}
WREL=https://github.com/ggml-org/whisper.cpp/releases/download/b5907
SREL=https://github.com/k2-fsa/sherpa-onnx/releases/download
mkdir -p "$S/dl/whisper-bin" "$S/dl/sherpa-bin" "$S/models/whisper"
get $WREL/whisper-bin-x64.zip "$S/dl/whisper-bin/whisper-bin-x64.zip"
get $SREL/v2.0.3/sherpa-onnx-v2.0.3-win-x64-shared-MD-Release-no-tts.tar.bz2 "$S/dl/sherpa-bin/sherpa.tar.bz2"
for f in ggml-tiny.en-q5_1.bin ggml-base.en-q5_1.bin ggml-small.en-q5_1.bin ggml-large-v3-turbo-q5_0.bin; do
  get "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/$f" "$S/models/whisper/$f"
done
for m in \
  sherpa-onnx-moonshine-tiny-en-quantized-2026-02-27 \
  sherpa-onnx-moonshine-base-en-quantized-2026-02-27 \
  sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8 \
  sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8 \
  sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8 \
  sherpa-onnx-nemotron-speech-streaming-en-0.6b-160ms-int8-2026-04-25; do
  mkdir -p "$S/dl/$m"
  get "$SREL/asr-models/$m.tar.bz2" "$S/dl/$m/$m.tar.bz2"
  # curl rejected GitHub's redirect URL for one asset in the M0 run; gh fetches the same asset.
  [ -s "$S/dl/$m/$m.tar.bz2" ] || gh release download asr-models -R k2-fsa/sherpa-onnx -p "$m.tar.bz2" -D "$S/dl/$m" --clobber
  if [ -s "$S/dl/$m/$m.tar.bz2" ] && [ ! -d "$S/models/$m" ]; then
    mkdir -p "$S/models/x-$m" && tar -xjf "$S/dl/$m/$m.tar.bz2" -C "$S/models/x-$m" && echo "extracted $m"
  fi
done
echo ALL_DONE
