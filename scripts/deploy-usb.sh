#!/usr/bin/env bash
set -euo pipefail

KOBO_MOUNT="${1:-/Volumes/KOBOeReader}"
BIN="target/armv7-unknown-linux-musleabihf/release/eidolon"

if [[ ! -d "${KOBO_MOUNT}" ]]; then
    echo "Error: Kobo volume not mounted at ${KOBO_MOUNT}" >&2
    exit 1
fi

if [[ ! -f "${BIN}" ]]; then
    echo "Error: Kobo binary not found at ${BIN}. Run ./scripts/build-kobo.sh first." >&2
    exit 1
fi

export COPYFILE_DISABLE=1

mkdir -p "${KOBO_MOUNT}/.adds/eidolon" "${KOBO_MOUNT}/.adds/nm"
cp "${BIN}" "${KOBO_MOUNT}/.adds/eidolon/eidolon"
cp kobo/eidolon/launch.sh "${KOBO_MOUNT}/.adds/eidolon/launch.sh"
cp kobo/eidolon/nickel.sh "${KOBO_MOUNT}/.adds/eidolon/nickel.sh"
cp kobo/eidolon/usbms.sh "${KOBO_MOUNT}/.adds/eidolon/usbms.sh"
cp kobo/eidolon/wifi-up.sh "${KOBO_MOUNT}/.adds/eidolon/wifi-up.sh"
cp kobo/eidolon/wifi-down.sh "${KOBO_MOUNT}/.adds/eidolon/wifi-down.sh"
cp kobo/nm/eidolon "${KOBO_MOUNT}/.adds/nm/eidolon"

# Strip any stray macOS AppleDouble files in our deployed directories
find "${KOBO_MOUNT}/.adds/eidolon" "${KOBO_MOUNT}/.adds/nm" -name '._*' -delete 2>/dev/null || true

sync
echo "[deploy-usb] Deployed Eidolon + NickelMenu entry to ${KOBO_MOUNT}."
echo "[deploy-usb] Eject KOBOeReader cleanly, then tap NickelMenu -> Eidolon."
