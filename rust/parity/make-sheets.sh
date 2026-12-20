#!/usr/bin/env bash
# Run inside the dev container: contact sheets (12 shots, 4x3, captioned) in rust/parity/sheets/<theme>-NN.png
set -e
cd /workspaces/shellport/rust/parity
mkdir -p sheets
for th in dark light; do
  rm -f sheets/$th-*.png
  files=(reference/$th/*.png)
  n=0; i=1
  while [ $n -lt ${#files[@]} ]; do
    chunk=("${files[@]:$n:12}")
    montage -label '%t' "${chunk[@]}" -font /usr/share/fonts/truetype/noto/NotoSans-Regular.ttf -pointsize 16 -fill white -background '#444' -tile 4x3 -geometry 640x400+6+6 "sheets/$th-$(printf %02d $i).png"
    n=$((n+12)); i=$((i+1))
  done
done
ls sheets | wc -l
