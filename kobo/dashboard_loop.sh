#!/bin/sh
# Kobo Clara Colour auto-wakeup and weather dashboard loop script.
# Wakes up every 30 minutes, downloads the latest Dayuan dashboard PNG,
# draws it full-screen via FBInk, and puts the device back into deep sleep.
# To exit back to Kobo reader UI: press and hold the power button to reboot.

WORK_DIR="/mnt/onboard/.adds/weather"
LOG_FILE="${WORK_DIR}/dashboard.log"
IMG_URL="https://o9sjames.github.io/o9sweather/assets/kobo-dayuan.png"
TMP_IMG="/tmp/kobo-dayuan.png"
SLEEP_SECONDS=1800

mkdir -p "$WORK_DIR"
echo "=== Start dashboard loop $(date) ===" > "$LOG_FILE"

# 1. Locate the FBInk binary (must be a regular file, not a directory),
#    then copy to /tmp/fbink with +x in case /mnt/onboard is mounted noexec.
FBINK_SRC=""
for candidate in "${WORK_DIR}/fbink" "/mnt/onboard/.adds/koreader/fbink" "/usr/local/bin/fbink"; do
  if [ -f "$candidate" ]; then
    FBINK_SRC="$candidate"
    break
  fi
done

if [ -z "$FBINK_SRC" ]; then
  echo "Error: fbink binary file not found. Install KOReader or place fbink file at ${WORK_DIR}/fbink" >> "$LOG_FILE"
  exit 1
fi

FBINK_BIN="/tmp/fbink"
cp "$FBINK_SRC" "$FBINK_BIN"
chmod +x "$FBINK_BIN"

# 2. Stop native Nickel UI to prevent screen and power-state conflicts.
killall -TERM nickel 2>/dev/null
sleep 2

# Detect active Wi-Fi network interface (commonly wlan0 or eth0 on Kobo devices).
detect_wifi_iface() {
  for iface in wlan0 eth0; do
    if [ -d "/sys/class/net/${iface}" ]; then
      echo "$iface"
      return 0
    fi
  done
  return 1
}

# Bring up Wi-Fi, download the latest dashboard PNG, and render it with FBInk.
fetch_and_draw() {
  IFACE=$(detect_wifi_iface)
  if [ -n "$IFACE" ]; then
    ifconfig "$IFACE" up 2>>"$LOG_FILE"
    udhcpc -i "$IFACE" -n -q -t 5 2>>"$LOG_FILE"
  fi

  # Retry up to 5 times (2s interval) while Wi-Fi association completes.
  RETRY=0
  while [ "$RETRY" -lt 5 ]; do
    if wget -q -O "${TMP_IMG}.part" "$IMG_URL" 2>>"$LOG_FILE"; then
      mv "${TMP_IMG}.part" "$TMP_IMG"
      "$FBINK_BIN" -c -f -g "file=${TMP_IMG}" >>"$LOG_FILE" 2>&1
      echo "$(date) Screen updated successfully" >> "$LOG_FILE"
      return 0
    fi
    RETRY=$((RETRY + 1))
    sleep 2
  done

  echo "$(date) Failed to download image (network not ready)" >> "$LOG_FILE"
  return 1
}

# 3. Main loop: update screen -> disable Wi-Fi -> program RTC wakealarm -> suspend to RAM.
while true; do
  fetch_and_draw

  # Turn off Wi-Fi interface to minimize battery drain during sleep.
  IFACE=$(detect_wifi_iface)
  if [ -n "$IFACE" ]; then
    ifconfig "$IFACE" down 2>/dev/null
  fi

  # Schedule hardware RTC wakealarm (+1800s = 30 minutes) and suspend to memory.
  if [ -w /sys/class/rtc/rtc0/wakealarm ]; then
    NOW_EPOCH=$(date +%s)
    WAKE_EPOCH=$((NOW_EPOCH + SLEEP_SECONDS))
    echo 0 > /sys/class/rtc/rtc0/wakealarm 2>>"$LOG_FILE"
    echo "$WAKE_EPOCH" > /sys/class/rtc/rtc0/wakealarm 2>>"$LOG_FILE"
    sync
    echo "mem" > /sys/power/state 2>>"$LOG_FILE"
  else
    # Fallback to regular sleep if RTC wakealarm is not writable.
    echo "Warning: /sys/class/rtc/rtc0/wakealarm not writable; falling back to sleep" >> "$LOG_FILE"
    sleep "$SLEEP_SECONDS"
  fi
done
