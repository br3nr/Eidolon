#!/bin/sh
# Safe NickelMenu launcher & USBMS supervisor for Eidolon on Kobo Sage (b300-ntx).
# Modeled after Plato/KOReader's proven Kobo launch, USBMS, and Nickel restore sequence.

EIDOLON_DIR="/mnt/onboard/.adds/eidolon"
TMP_RUN="/tmp/eidolon-run"
LOG_FILE="${EIDOLON_DIR}/eidolon.log"

# Stage supervisor scripts into /tmp and re-exec from /tmp so NO shell holds
# open file descriptors or cwd on /mnt/onboard when USB Mass Storage unmounts it.
if [ "${EIDOLON_SUPERVISOR:-0}" != "1" ]; then
    mkdir -p "${TMP_RUN}"
    cp -f "${EIDOLON_DIR}/launch.sh" "${TMP_RUN}/launch.sh"
    cp -f "${EIDOLON_DIR}/nickel.sh" "${TMP_RUN}/nickel.sh"
    [ -f "${EIDOLON_DIR}/usbms.sh" ] && cp -f "${EIDOLON_DIR}/usbms.sh" "${TMP_RUN}/usbms.sh"
    [ -f "${EIDOLON_DIR}/wifi-up.sh" ] && cp -f "${EIDOLON_DIR}/wifi-up.sh" "${TMP_RUN}/wifi-up.sh"
    [ -f "${EIDOLON_DIR}/wifi-down.sh" ] && cp -f "${EIDOLON_DIR}/wifi-down.sh" "${TMP_RUN}/wifi-down.sh"
    chmod +x "${TMP_RUN}/"*.sh 2>/dev/null || true
    cd /tmp || exit 1
    EIDOLON_SUPERVISOR=1 exec "${TMP_RUN}/launch.sh"
fi

cd /tmp || exit 1
mkdir -p "${EIDOLON_DIR}"

# Preserve Nickel environment variables before stopping nickel
NICKEL_PID="$(pidof -s nickel 2>/dev/null)"
if [ -n "${NICKEL_PID}" ] && [ -r "/proc/${NICKEL_PID}/environ" ]; then
    # shellcheck disable=SC2046
    export $(tr '\0' '\n' < "/proc/${NICKEL_PID}/environ" | grep -E '^(PLATFORM|PRODUCT|INTERFACE|WIFI_MODULE|DBUS_SESSION_BUS_ADDRESS|NICKEL_HOME|LANG)=')
fi

# Enforce Portrait upright rotation on Sunxi (b300-ntx / Kobo Sage)
export FBINK_FORCE_ROTA=0

# Rotate prior session log so crash diagnostics remain inspectable
if [ -f "${LOG_FILE}" ]; then
    mv -f "${LOG_FILE}" "${EIDOLON_DIR}/eidolon.prev.log" 2>/dev/null || true
fi

echo "[eidolon] launching at $(date)" > "${LOG_FILE}"
echo "[eidolon] PLATFORM=${PLATFORM:-unknown} PRODUCT=${PRODUCT:-unknown}" >> "${LOG_FILE}"

sync
killall -TERM nickel hindenburg sickel fickel adobehost foxitpdf iink fmon 2>/dev/null || true

# Wait up to 4 seconds for nickel to exit cleanly
kill_timeout=0
while pidof nickel >/dev/null 2>&1; do
    if [ "${kill_timeout}" -ge 16 ]; then
        killall -KILL nickel hindenburg sickel fickel 2>/dev/null || true
        break
    fi
    usleep 250000 2>/dev/null || sleep 1
    kill_timeout=$((kill_timeout + 1))
done

rm -f /tmp/nickel-hardware-status /run/kobo/udev/fifo

# Ensure CPU scales down cleanly while reading (bursts to full speed on page turns)
for gov in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
    if [ -w "${gov}" ]; then
        echo interactive > "${gov}" 2>/dev/null || echo ondemand > "${gov}" 2>/dev/null || true
    fi
done

# Power down idle Wi-Fi & Bluetooth combo radio left active by Nickel (saves ~150 mW
# and prevents Sunxi deep-suspend EPERM rejections; toggled back on when needed).
if [ -x "${TMP_RUN}/wifi-down.sh" ]; then
    "${TMP_RUN}/wifi-down.sh" >> "${LOG_FILE}" 2>&1 || true
fi

while true; do
    LIBC_FATAL_STDERR_=1 "${EIDOLON_DIR}/eidolon" >> "${LOG_FILE}" 2>&1
    RC=$?
    echo "[eidolon] exited with status ${RC} at $(date)" >> "${LOG_FILE}"

    # Exit code 42 = user accepted USB Mass Storage ("Connect") inside Eidolon.
    if [ "${RC}" -eq 42 ] && [ -x "${TMP_RUN}/usbms.sh" ]; then
        "${TMP_RUN}/usbms.sh"
        # Append USBMS session log once /mnt/onboard is remounted, then relaunch Eidolon!
        if [ -f /tmp/eidolon-usbms.log ] && [ -d "${EIDOLON_DIR}" ]; then
            cat /tmp/eidolon-usbms.log >> "${LOG_FILE}" 2>/dev/null || true
        fi
        # Refresh staged scripts in case an updated Eidolon was just deployed over USB
        [ -f "${EIDOLON_DIR}/usbms.sh" ] && cp -f "${EIDOLON_DIR}/usbms.sh" "${TMP_RUN}/usbms.sh" && chmod +x "${TMP_RUN}/usbms.sh"
        [ -f "${EIDOLON_DIR}/nickel.sh" ] && cp -f "${EIDOLON_DIR}/nickel.sh" "${TMP_RUN}/nickel.sh" && chmod +x "${TMP_RUN}/nickel.sh"
        [ -f "${EIDOLON_DIR}/wifi-up.sh" ] && cp -f "${EIDOLON_DIR}/wifi-up.sh" "${TMP_RUN}/wifi-up.sh" && chmod +x "${TMP_RUN}/wifi-up.sh"
        [ -f "${EIDOLON_DIR}/wifi-down.sh" ] && cp -f "${EIDOLON_DIR}/wifi-down.sh" "${TMP_RUN}/wifi-down.sh" && chmod +x "${TMP_RUN}/wifi-down.sh"
        continue
    fi

    # Exit code 43 = wireless OTA update staged at eidolon.new via built-in Wi-Fi server!
    if [ "${RC}" -eq 43 ] && [ -f "${EIDOLON_DIR}/eidolon.new" ]; then
        echo "[eidolon] applying wireless OTA update..." >> "${LOG_FILE}"
        mv -f "${EIDOLON_DIR}/eidolon.new" "${EIDOLON_DIR}/eidolon"
        chmod +x "${EIDOLON_DIR}/eidolon" 2>/dev/null || true
        sync
        continue
    fi

    break
done

# Restore Kobo stock UI cleanly
"${TMP_RUN}/nickel.sh" >> "${LOG_FILE}" 2>&1 &
exit 0
