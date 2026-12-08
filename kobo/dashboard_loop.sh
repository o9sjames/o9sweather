#!/bin/sh
# Kobo Clara Colour auto-wakeup and weather dashboard loop script.
# Downloads the first image before stopping Nickel (while Wi-Fi is active),
# turns off the frontlight explicitly, renders via FBInk, and sleeps via RTC wakealarm.
# To exit back to Kobo reader UI: press and hold the power button to reboot.

WORK_DIR="/mnt/onboard/.adds/weather"
LOG_FILE="${WORK_DIR}/dashboard.log"
IMG_URL="https://o9sjames.github.io/o9sweather/assets/kobo-dayuan.png"
TMP_IMG="/tmp/kobo-dayuan.png"
SLEEP_SECONDS=1800

mkdir -p "$WORK_DIR"
echo "=== Start dashboard loop $(date) ===" > "$LOG_FILE"

# 1. Locate FBInk binary (regular file) and copy to /tmp/fbink with +x permission.
FBINK_SRC=""
for candidate in "${WORK_DIR}/fbink" "/mnt/onboard/.adds/koreader/fbink" "/usr/local/bin/fbink"; do
  if [ -f "$candidate" ]; then
    FBINK_SRC="$candidate"
    break
  fi
done

if [ -z "$FBINK_SRC" ]; then
  echo "Error: fbink binary file not found." >> "$LOG_FILE"
  exit 1
fi

FBINK_BIN="/tmp/fbink"
cp "$FBINK_SRC" "$FBINK_BIN"
chmod +x "$FBINK_BIN"
echo "Using fbink from: $FBINK_SRC" >> "$LOG_FILE"

# Turn off all frontlight/backlight channels (MT8113 devices keep frontlight on during suspend otherwise).
turn_off_frontlight() {
  for bl in /sys/class/backlight/*/brightness; do
    if [ -w "$bl" ]; then
      echo 0 > "$bl" 2>/dev/null
    fi
  done
}

# Detect active Wi-Fi interface (commonly wlan0 or eth0 on Kobo devices).
detect_wifi_iface() {
  for iface in wlan0 eth0; do
    if [ -d "/sys/class/net/${iface}" ]; then
      echo "$iface"
      return 0
    fi
  done
  return 1
}

# Download the latest dashboard PNG with retries.
download_image() {
  RETRY=0
  while [ "$RETRY" -lt 5 ]; do
    if wget -q -O "${TMP_IMG}.part" "$IMG_URL" 2>>"$LOG_FILE"; then
      mv "${TMP_IMG}.part" "$TMP_IMG"
      return 0
    fi
    RETRY=$((RETRY + 1))
    sleep 2
  done
  return 1
}

# 2. Download the initial image BEFORE stopping Nickel (so current Wi-Fi stays active).
if download_image; then
  echo "$(date) Initial image downloaded" >> "$LOG_FILE"
else
  echo "$(date) Initial download failed" >> "$LOG_FILE"
fi

# 3. Stop Kobo watchdog (sickel) and Nickel UI, then turn off frontlight.
killall -TERM sickel 2>/dev/null
killall -TERM nickel 2>/dev/null
sleep 2
turn_off_frontlight

# Render the initial downloaded image if available.
if [ -f "$TMP_IMG" ]; then
  "$FBINK_BIN" -c -f -g "file=${TMP_IMG}" >>"$LOG_FILE" 2>&1
  echo "$(date) Initial screen draw rc=$?" >> "$LOG_FILE"
fi

# 4. Main loop: sleep via RTC wakealarm -> wake up -> bring up Wi-Fi -> fetch & draw.
while true; do
  turn_off_frontlight

  # Schedule hardware RTC wakealarm (+SLEEP_SECONDS) and suspend to RAM.
  if [ -w /sys/class/rtc/rtc0/wakealarm ]; then
    NOW_EPOCH=$(date +%s)
    WAKE_EPOCH=$((NOW_EPOCH + SLEEP_SECONDS))
    echo 0 > /sys/class/rtc/rtc0/wakealarm 2>>"$LOG_FILE"
    echo "$WAKE_EPOCH" > /sys/class/rtc/rtc0/wakealarm 2>>"$LOG_FILE"
    sync
    echo "mem" > /sys/power/state 2>>"$LOG_FILE"
  else
    echo "Warning: /sys/class/rtc/rtc0/wakealarm not writable; falling back to sleep" >> "$LOG_FILE"
    sleep "$SLEEP_SECONDS"
  fi

  # Re-enable Wi-Fi after waking from suspend and request DHCP lease if needed.
  IFACE=$(detect_wifi_iface)
  if [ -n "$IFACE" ]; then
    ifconfig "$IFACE" up 2>>"$LOG_FILE"
    udhcpc -i "$IFACE" -n -q -t 5 2>>"$LOG_FILE"
  fi

  if download_image; then
    "$FBINK_BIN" -c -f -g "file=${TMP_IMG}" >>"$LOG_FILE" 2>&1
    echo "$(date) Cycle screen draw rc=$?" >> "$LOG_FILE"
  else
    echo "$(date) Cycle download failed" >> "$LOG_FILE"
  fi
done
