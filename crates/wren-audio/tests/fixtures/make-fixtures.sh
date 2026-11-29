#!/usr/bin/env bash
# Regenerates the Media Foundation test fixtures (ffmpeg 9). Content: 1 s of a 1 kHz tone at
# amplitude 0.25, then 0.5 s of silence. Synthetic, so there is nothing to license.
set -euo pipefail
cd "$(dirname "$0")"
tone='aevalsrc=0.25*sin(2*PI*1000*t):s=48000:d=1,apad=pad_dur=0.5'
stereo='aevalsrc=0.25*sin(2*PI*1000*t)|0.25*sin(2*PI*1000*t):s=48000:d=1,apad=pad_dur=0.5'
ffmpeg -v error -y -f lavfi -i "$stereo" -ar 44100 -c:a libmp3lame -b:a 128k tone.mp3
ffmpeg -v error -y -f lavfi -i "$tone" -ac 1 -ar 48000 -c:a aac -b:a 96k tone.m4a
ffmpeg -v error -y -f lavfi -i "$stereo" -f lavfi -i color=c=black:s=64x64:r=5:d=1.5 \
  -shortest -ar 44100 -c:a aac -b:a 96k -c:v libx264 -pix_fmt yuv420p tone.mp4
ffmpeg -v error -y -f lavfi -i color=c=black:s=64x64:r=5:d=1 -c:v libx264 -pix_fmt yuv420p video-only.mp4
# A WAV holding MP3 audio (format tag 0x55): not PCM, so it goes to Media Foundation.
ffmpeg -v error -y -f lavfi -i "$tone" -ac 1 -ar 44100 -c:a libmp3lame -b:a 64k -f wav mp3-in.wav
