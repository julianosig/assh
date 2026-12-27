#!/bin/sh
# Regenerates every favicon and app icon from static/favicon.svg and
# src/lib/brand/mark.svg. Needs rsvg-convert (librsvg) and python3.
#   scripts/icons.sh
set -eu
cd "$(dirname "$0")/.."
command -v rsvg-convert >/dev/null || { echo 'rsvg-convert is needed (brew install librsvg)' >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

png() { rsvg-convert -w "$2" -h "$2" "$1" -o "$3"; }

# Browsers and Android: the rounded tile.
png static/favicon.svg 16 "$tmp/16.png"
png static/favicon.svg 32 "$tmp/32.png"
png static/favicon.svg 192 static/icon-192.png
png static/favicon.svg 512 static/icon-512.png

# iOS rounds the corners itself and shows transparency as black: a full
# square background with the mark inset.
mark=$(tr -d '\n' <src/lib/brand/mark.svg | sed 's/.*<svg[^>]*>//; s/<\/svg>.*//')
[ -n "$mark" ] || { echo 'no shapes found in src/lib/brand/mark.svg' >&2; exit 1; }
printf '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#0c0d0f"/><g transform="translate(8 8) scale(0.75)">%s</g></svg>' "$mark" >"$tmp/apple.svg"
png "$tmp/apple.svg" 180 static/apple-touch-icon.png

# favicon.ico holds the 16 and 32 pixel PNGs.
python3 - "$tmp/16.png" "$tmp/32.png" static/favicon.ico <<'PY'
import struct, sys
*sources, target = sys.argv[1:]
images = [open(path, 'rb').read() for path in sources]
sizes = [16, 32]
header = struct.pack('<HHH', 0, 1, len(images))
offset = len(header) + 16 * len(images)
entries = b''
for size, data in zip(sizes, images):
    entries += struct.pack('<BBBBHHII', size, size, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
open(target, 'wb').write(header + entries + b''.join(images))
PY
echo 'icons written to static/'
