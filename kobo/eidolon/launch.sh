#!/bin/sh
# Safe NickelMenu launcher for Eidolon on Kobo Sage (N778 / Allwinner B300 Sunxi).
# Modeled after Plato/KOReader's proven Kobo launch & Nickel restore sequence.

EIDOLON_DIR="/mnt/onboard/.adds/eidolon"
LOG_FILE="${EIDOLON_DIR}/eidolon.log"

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

cd "${EIDOLON_DIR}" || exit 1
LIBC_FATAL_STDERR_=1 "${EIDOLON_DIR}/eidolon" >> "${LOG_FILE}" 2>&1
RC=$?
echo "[eidolon] exited with status ${RC} at $(date)" >> "${LOG_FILE}"

# Restore Kobo stock UI cleanly
"${EIDOLON_DIR}/nickel.sh" >> "${LOG_FILE}" 2>&1 &
exit 0
