#!/usr/bin/env bash
# Rebuild with Node 22+, npm, Chrome and FFmpeg on PATH.
set -euo pipefail
cd "$(dirname "$0")"
out=$PWD
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/film/assets/fonts"
cp index.html score.mjs "$work/film/"
cp ../brand/wordmark.svg "$work/film/assets/logo.svg"
cd "$work"
npm install --ignore-scripts --no-fund --no-audit gsap@3.15.1 @fontsource/space-grotesk@5.3.1 @fontsource/jetbrains-mono@5.3.1
cp node_modules/gsap/dist/gsap.min.js film/assets/
cp node_modules/@fontsource/space-grotesk/files/space-grotesk-latin-700-normal.woff2 film/assets/fonts/title.woff2
cp node_modules/@fontsource/jetbrains-mono/files/jetbrains-mono-latin-500-normal.woff2 film/assets/fonts/code.woff2
cd film
node score.mjs
npx --yes hyperframes@0.10.61 check
npx --yes hyperframes@0.10.61 render -o "$work/grasp.mp4" --workers 1 --fps 30 --quality high --crf 15 --no-browser-gpu
ffmpeg -loglevel error -i "$work/grasp.mp4" -c copy -movflags +faststart -y "$out/grasp.mp4"
ffmpeg -loglevel error -i "$out/grasp.mp4" -vf 'fps=10,scale=840:-2:flags=lanczos,palettegen=max_colors=160:stats_mode=diff' -y "$work/palette.png"
ffmpeg -loglevel error -i "$out/grasp.mp4" -i "$work/palette.png" \
  -filter_complex '[0:v]fps=10,scale=840:-2:flags=lanczos[v];[v][1:v]paletteuse=dither=none:diff_mode=rectangle' \
  -loop 0 -y "$out/preview.gif"
