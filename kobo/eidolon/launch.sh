#!/bin/sh
# Safe NickelMenu launcher for Eidolon on Kobo Sage (N778).
# Stops nickel cleanly so Eidolon owns the full EPDC/RAM/input stack,
# and ALWAYS restores nickel on exit or crash via trap.

EIDOLON_DIR="/mnt/onboard/.adds/eidolon"
LOG_FILE="${EIDOLON_DIR}/eidolon.log"

mkdir -p "${EIDOLON_DIR}"

restore_nickel() {
    echo "[eidolon] restoring nickel at $(date)" >> "${LOG_FILE}"
    # Re-launch Kobo's stock rcS UI startup if nickel is not running
    if ! pgrep -x nickel >/dev/null 2>&1; then
        /etc/init.d/rcS >/dev/null 2>&1 &
    fi
}

trap restore_nickel EXIT INT TERM

echo "[eidolon] launching at $(date)" > "${LOG_FILE}"

# Pause/stop Kobo stock UI processes so they do not fight over /dev/fb0 or evdev
killall -TERM nickel hindenburg sickel fickel 2>/dev/null || true
sleep 1
killall -KILL nickel hindenburg sickel fickel 2>/dev/null || true

# Run Eidolon natively
chmod +x "${EIDOLON_DIR}/eidolon" 2>/dev/null || true
"${EIDOLON_DIR}/eidolon" >> "${LOG_FILE}" 2>&1
RC=$?
echo "[eidolon] exited with status ${RC}" >> "${LOG_FILE}"
exit 0
