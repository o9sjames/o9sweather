#!/bin/sh
DIR="/mnt/onboard/.kobo/screensaver"
LOG_DIR="/mnt/onboard/.adds/weather"
LOG="${LOG_DIR}/update.log"
URL="https://o9sjames.github.io/o9sweather/assets/kobo-dayuan.png"
TMP="${DIR}/weather.png.tmp"
OUT="${DIR}/weather.png"

mkdir -p "$DIR" "$LOG_DIR"

echo "=== $(date) ===" > "$LOG"

if command -v curl >/dev/null 2>&1; then
  if curl -fsSLk --connect-timeout 15 -o "$TMP" "$URL" 2>>"$LOG"; then
    mv "$TMP" "$OUT"
    echo "?湔?? (curl)" | tee -a "$LOG"
    exit 0
  else
    echo "curl 銝?憭望?嚗?蝣箄? Kobo 撌脤?? Wi-Fi" | tee -a "$LOG"
  fi
elif command -v wget >/dev/null 2>&1; then
  if wget -q --no-check-certificate -O "$TMP" "$URL" 2>>"$LOG" || wget -q -O "$TMP" "$URL" 2>>"$LOG"; then
    mv "$TMP" "$OUT"
    echo "?湔?? (wget)" | tee -a "$LOG"
    exit 0
  else
    echo "wget 銝?憭望?嚗?蝣箄? Wi-Fi ??HTTPS ?舀" | tee -a "$LOG"
  fi
else
  echo "?曆???curl ??wget" | tee -a "$LOG"
fi

rm -f "$TMP"
cat "$LOG"
exit 1
