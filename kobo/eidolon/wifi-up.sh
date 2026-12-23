#!/bin/sh
# Bring up Kobo Sage Wi-Fi using Kobo's saved /etc/wpa_supplicant/wpa_supplicant.conf.
# Modeled after Plato/KOReader's proven Kobo Wi-Fi scripts.

INTERFACE="${INTERFACE:-wlan0}"
WIFI_MODULE="${WIFI_MODULE:-moal}"
PLATFORM="${PLATFORM:-b300-ntx}"
MODULE_PATH="/drivers/${PLATFORM}/wifi"
WPA_DRIVER="wext"
POWER_TOGGLE="module"

case "${WIFI_MODULE}" in
    moal)
        WPA_DRIVER="nl80211"
        POWER_TOGGLE="ntx_io"
        ;;
    8821cs|8189fs|8723ds)
        WPA_DRIVER="wext"
        POWER_TOGGLE="module"
        ;;
esac

if ! grep -q "^${WIFI_MODULE} " /proc/modules 2>/dev/null; then
    case "${POWER_TOGGLE}" in
        ntx_io)
            # CM_WIFI_CTRL = 208
            ioctl -q -v 1 /dev/ntx_io 208 2>/dev/null || true
            ;;
        module)
            [ -e "${MODULE_PATH}/sdio_wifi_pwr.ko" ] && insmod "${MODULE_PATH}/sdio_wifi_pwr.ko" 2>/dev/null || true
            ;;
    esac

    MOD_PARAMS=""
    COUNTRY_CODE="$(grep '^WifiRegulatoryDomain=' '/mnt/onboard/.kobo/Kobo/Kobo eReader.conf' 2>/dev/null | head -n 1 | cut -d'=' -f2)"
    if [ -n "${COUNTRY_CODE}" ]; then
        case "${WIFI_MODULE}" in
            8821cs) MOD_PARAMS=" rtw_country_code=${COUNTRY_CODE}" ;;
            moal)   MOD_PARAMS=" reg_alpha2=${COUNTRY_CODE}" ;;
        esac
    fi

    if [ "${WIFI_MODULE}" = "moal" ]; then
        MOD_PARAMS="${MOD_PARAMS} mod_para=nxp/wifi_mod_para_sd8987.conf"
        if [ -e "/drivers/${PLATFORM}/mlan.ko" ]; then
            insmod "/drivers/${PLATFORM}/mlan.ko" 2>/dev/null || true
        elif [ -e "${MODULE_PATH}/mlan.ko" ]; then
            insmod "${MODULE_PATH}/mlan.ko" 2>/dev/null || true
        fi
    fi

    if [ -e "/drivers/${PLATFORM}/${WIFI_MODULE}.ko" ]; then
        # shellcheck disable=SC2086
        insmod "/drivers/${PLATFORM}/${WIFI_MODULE}.ko"${MOD_PARAMS} 2>/dev/null || true
    elif [ -e "${MODULE_PATH}/${WIFI_MODULE}.ko" ]; then
        # shellcheck disable=SC2086
        insmod "${MODULE_PATH}/${WIFI_MODULE}.ko"${MOD_PARAMS} 2>/dev/null || true
    fi
fi

tries=25
while [ "${tries}" -gt 0 ]; do
    [ -e "/sys/class/net/${INTERFACE}" ] && break
    tries=$((tries - 1))
    usleep 200000 2>/dev/null || sleep 1
done

ifconfig "${INTERFACE}" up 2>/dev/null || true

if ! pidof wpa_supplicant >/dev/null 2>&1; then
    env -u LD_LIBRARY_PATH wpa_supplicant -D "${WPA_DRIVER}" -s -i "${INTERFACE}" \
        -c /etc/wpa_supplicant/wpa_supplicant.conf -C /var/run/wpa_supplicant -B 2>/dev/null || true
fi

env -u LD_LIBRARY_PATH udhcpc -S -i "${INTERFACE}" -s /etc/udhcpc.d/default.script \
    -t15 -T10 -A3 -b -q >/dev/null 2>&1 &
exit 0
