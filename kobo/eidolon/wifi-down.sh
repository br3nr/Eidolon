#!/bin/sh
# Power down Kobo Sage Wi-Fi & Bluetooth combo radio cleanly to preserve battery
# and allow the Allwinner B300 (Sunxi) kernel to enter deep suspend (`mem`).

INTERFACE="${INTERFACE:-wlan0}"
WIFI_MODULE="${WIFI_MODULE:-moal}"

# Fast-path: if neither wireless interface nor radio kernel modules/daemons are
# active, return immediately (<2ms) instead of sleeping 200ms and forking tools.
if [ ! -e "/sys/class/net/${INTERFACE}" ] \
    && ! grep -q -E "^(btnxpuart|btusb|${WIFI_MODULE}|mlan|bcmdhd|dhd|8189fs|8189es|sdio_wifi_pwr) " /proc/modules 2>/dev/null \
    && ! pidof wpa_supplicant bluetoothd >/dev/null 2>&1; then
    exit 0
fi

# 1. Tear down Wi-Fi userspace & network interface (avoid wpa_cli which can block on stale sockets)
killall -q udhcpc default.script wpa_supplicant 2>/dev/null || true
ifconfig "${INTERFACE}" down 2>/dev/null || true

# 2. Tear down Bluetooth (shares combo chip on Kobo Sage; blocks deep suspend if left active)
hciconfig hci0 down 2>/dev/null || true
killall -q bluetoothd hciattach btd 2>/dev/null || true

usleep 200000 2>/dev/null || true

# 3. Unload wireless kernel modules cleanly
for mod in btnxpuart btusb "${WIFI_MODULE}" mlan bcmdhd dhd 8189fs 8189es; do
    if grep -q "^${mod} " /proc/modules 2>/dev/null; then
        rmmod "${mod}" 2>/dev/null || true
    fi
done

# 4. Cut hardware SDIO/combo power rail via NTX ioctl or power module
if [ "${WIFI_MODULE}" = "moal" ]; then
    ioctl -q -v 0 /dev/ntx_io 208 2>/dev/null || true
else
    grep -q "^sdio_wifi_pwr " /proc/modules 2>/dev/null && rmmod sdio_wifi_pwr 2>/dev/null || true
fi
exit 0
