#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT HUP INT TERM
magick -background none assets/cove.svg -resize 144x144 PNG32:assets/cove-mark.png
magick assets/cove-mark.png -resize 44x44 -gravity center -background none -extent 44x36 -channel RGB -fill black -colorize 100 +channel PNG32:assets/menu-bar.png
magick -background none assets/cove.svg -resize 800x800 +repage "PNG32:$temporary/app-mark.png"
magick -size 1024x1024 xc:none -fill '#151515' -draw 'roundrectangle 64,64,960,960,200,200' "$temporary/app-mark.png" -gravity center -composite PNG32:assets/Cove.png
mkdir "$temporary/Cove.iconset"
for size in 16 32 128 256 512; do
  for scale in 1 2; do
    pixels=$((size * scale))
    suffix=
    if [ "$scale" -eq 2 ]; then suffix=@2x; fi
    magick assets/Cove.png -resize "${pixels}x${pixels}" "PNG32:$temporary/Cove.iconset/icon_${size}x${size}${suffix}.png"
  done
done
python3 - "$temporary/Cove.iconset" <<'PY'
from pathlib import Path
import struct
import sys

iconset = Path(sys.argv[1])
names = {'ic07': '128x128', 'ic08': '256x256', 'ic09': '512x512', 'ic10': '512x512@2x', 'ic11': '16x16@2x', 'ic12': '32x32@2x', 'ic13': '128x128@2x', 'ic14': '256x256@2x'}
entries = [(tag.encode(), (iconset / f'icon_{name}.png').read_bytes()) for tag, name in names.items()]
toc = b''.join(tag + struct.pack('>I', len(data) + 8) for tag, data in entries)
body = b'TOC ' + struct.pack('>I', len(toc) + 8) + toc
body += b''.join(tag + struct.pack('>I', len(data) + 8) + data for tag, data in entries)
Path('assets/Cove.icns').write_bytes(b'icns' + struct.pack('>I', len(body) + 8) + body)
PY
sips -g format assets/Cove.icns
