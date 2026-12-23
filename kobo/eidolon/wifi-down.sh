#!/bin/sh
# Power down Kobo Sage Wi-Fi radio cleanly to preserve battery.

INTERFACE="${INTERFACE:-wlan0}"
WIFI_MODULE="${WIFI_MODULE:-moal}"

killall -q udhcpc default.script 2>/dev/null || true
wpa_cli -i "${INTERFACE}" terminate >/dev/null 2>&1 || true
killall -q wpa_supplicant 2>/dev/null || true
ifconfig "${INTERFACE}" down 2>/dev/null || true
usleep 200000 2>/dev/null || true

if grep -q "^${WIFI_MODULE} " /proc/modules 2>/dev/null; then
    rmmod "${WIFI_MODULE}" 2>/dev/null || true
fi
if [ "${WIFI_MODULE}" = "moal" ] && grep -q "^mlan " /proc/modules 2>/dev/null; then
    rmmod mlan 2>/dev/null || true
fi

if [ "${WIFI_MODULE}" = "moal" ]; then
    ioctl -q -v 0 /dev/ntx_io 208 2>/dev/null || true
else
    grep -q "^sdio_wifi_pwr " /proc/modules 2>/dev/null && rmmod sdio_wifi_pwr 2>/dev/null || true
fi
exit 0
