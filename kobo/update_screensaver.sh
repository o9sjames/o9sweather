#!/bin/sh
AREA="${1:-guanyin}"
DIR="/mnt/onboard/.kobo/screensaver"
URL="https://o9sjames.github.io/o9sweather/assets/kobo-${AREA}.png"
TMP="${DIR}/weather.png.tmp"
OUT="${DIR}/weather.png"

mkdir -p "$DIR"

if command -v curl >/dev/null 2>&1; then
  curl -fsSL -o "$TMP" "$URL" && mv "$TMP" "$OUT"
elif command -v wget >/dev/null 2>&1; then
  wget -q -O "$TMP" "$URL" && mv "$TMP" "$OUT"
fi
