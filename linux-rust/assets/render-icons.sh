#!/bin/sh
# Rebuild embedded PNGs from the SVG sources with librsvg.
set -eu
cd "$(dirname "$0")"
rsvg-convert -w 256 icon.svg -o icon.png
rsvg-convert -w 64 icon.svg -o icons/tray.png
for mark in earbuds charge; do
    rsvg-convert -w 36 "icons/$mark.svg" -o "icons/$mark.png"
done
