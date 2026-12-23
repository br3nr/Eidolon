#!/usr/bin/env bash
set -euo pipefail

# Wireless OTA deploy directly to Eidolon's built-in Wi-Fi Server (no USB or SSH required!).
# 1. On your Kobo Sage, open Controls -> tap "Wi-Fi Server"
# 2. Note the IP and 4-digit PIN shown in Device Controls
# 3. Run: ./scripts/deploy-wifi.sh <kobo-ip> <pin>

KOBO_IP="${1:-}"
PIN="${2:-}"
PORT="${3:-8080}"

if [[ -z "${KOBO_IP}" || -z "${PIN}" ]]; then
    echo "Usage: $0 <kobo-ip> <4-digit-pin> [port]" >&2
    echo "Example: $0 192.168.1.42 4829" >&2
    exit 1
fi

BIN="target/armv7-unknown-linux-musleabihf/release/eidolon"
./scripts/build-kobo.sh

echo "[deploy-wifi] Pushing ${BIN} to http://${KOBO_IP}:${PORT}/deploy ..."
curl -fS --progress-bar \
    -X POST \
    -H "X-Eidolon-Pin: ${PIN}" \
    -H "Content-Type: application/octet-stream" \
    --data-binary "@${BIN}" \
    "http://${KOBO_IP}:${PORT}/deploy"
echo ""
echo "[deploy-wifi] Done! Eidolon is restarting with the new build on your Kobo Sage."
