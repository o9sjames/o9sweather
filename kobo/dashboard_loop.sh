#!/bin/sh
# Kobo Clara Colour ?芸?摰????予瘞???踵?啗??# ?身瘥?30 ????銝甈～?頛??啣之????蒂?? FBInk ?刻撟＊蝷綽??典??脣瘛勗惜隡???# ??箸撘??瑟??餅??菟????喳?甇?虜 Kobo ?梯?隞??
WORK_DIR="/mnt/onboard/.adds/weather"
LOG_FILE="${WORK_DIR}/dashboard.log"
IMG_URL="https://o9sjames.github.io/o9sweather/assets/kobo-dayuan.png"
TMP_IMG="/tmp/kobo-dayuan.png"
SLEEP_SECONDS=1800

mkdir -p "$WORK_DIR"
echo "=== ???芸?? $(date) ===" > "$LOG_FILE"

# 1. 撠 FBInk ?瑁?瑼??芸?雿輻?函??曄蔭??fbink嚗甈∩蝙??KOReader ?批遣??
FBINK_BIN=""
for candidate in "${WORK_DIR}/fbink" "/mnt/onboard/.adds/koreader/fbink" "/usr/local/bin/fbink"; do
  if [ -x "$candidate" ]; then
    FBINK_BIN="$candidate"
    break
  fi
done

if [ -z "$FBINK_BIN" ]; then
  echo "?航炊嚗銝 fbink ?瑁?瑼?隢?摰? KOReader ?? fbink ?曉 ${WORK_DIR}/fbink" >> "$LOG_FILE"
  exit 1
fi

# 2. ?怠? Kobo ?? Nickel 隞嚗?????恍?瑟銵?
killall -TERM nickel 2>/dev/null
sleep 2

# ?菜葫 Wi-Fi 隞?迂嚗obo 璈?撣貉???wlan0 ??eth0嚗?detect_wifi_iface() {
  for iface in wlan0 eth0; do
    if [ -d "/sys/class/net/${iface}" ]; then
      echo "$iface"
      return 0
    fi
  done
  return 1
}

# 蝑?蝬脰楝撠梁?銝虫?頛??啣???fetch_and_draw() {
  IFACE=$(detect_wifi_iface)
  if [ -n "$IFACE" ]; then
    ifconfig "$IFACE" up 2>>"$LOG_FILE"
    udhcpc -i "$IFACE" -n -q -t 5 2>>"$LOG_FILE"
  fi

  # ?憭?閰?5 甈∴?瘥活?? 2 蝘?蝑? Wi-Fi ???蝛拙?
  RETRY=0
  while [ "$RETRY" -lt 5 ]; do
    if wget -q -O "${TMP_IMG}.part" "$IMG_URL" 2>>"$LOG_FILE"; then
      mv "${TMP_IMG}.part" "$TMP_IMG"
      "$FBINK_BIN" -c -f -g "file=${TMP_IMG}" >>"$LOG_FILE" 2>&1
      echo "$(date) ?湔?恍??" >> "$LOG_FILE"
      return 0
    fi
    RETRY=$((RETRY + 1))
    sleep 2
  done

  echo "$(date) 銝???憭望?嚗雯頝舀撠梁?嚗? >> "$LOG_FILE"
  return 1
}

# 3. 銝餃儐?堆??湔?恍 -> ?? Wi-Fi ? -> 閮剖? RTC 擛折? -> 瘛勗惜隡?
while true; do
  fetch_and_draw

  # ?? Wi-Fi 隞隞交扔憭批??
  IFACE=$(detect_wifi_iface)
  if [ -n "$IFACE" ]; then
    ifconfig "$IFACE" down 2>/dev/null
  fi

  # 閮剖? RTC 蝖祇???擛折?嚗?1800 蝘?= 30 ??敺?
  if [ -w /sys/class/rtc/rtc0/wakealarm ]; then
    NOW_EPOCH=$(date +%s)
    WAKE_EPOCH=$((NOW_EPOCH + SLEEP_SECONDS))
    echo 0 > /sys/class/rtc/rtc0/wakealarm 2>>"$LOG_FILE"
    echo "$WAKE_EPOCH" > /sys/class/rtc/rtc0/wakealarm 2>>"$LOG_FILE"
    sync
    echo "mem" > /sys/power/state 2>>"$LOG_FILE"
  else
    # ?亥?蝵桐??舀 wakealarm 撖怠嚗????sleep 蝑?
    echo "霅血?嚗瘜神??/sys/class/rtc/rtc0/wakealarm嚗??sleep" >> "$LOG_FILE"
    sleep "$SLEEP_SECONDS"
  fi
done
