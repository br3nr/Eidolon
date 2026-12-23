#!/usr/bin/env bash
set -euo pipefail

# Fast Wi-Fi SSH deploy for Kobo Sage once Dropbear/SSH is enabled.
# Usage: ./scripts/deploy-ssh.sh root@192.168.1.42

TARGET_HOST="${1:-}"
if [[ -z "${TARGET_HOST}" ]]; then
    echo "Usage: $0 <user@kobo-ip>  (e.g. $0 root@192.168.1.42)" >&2
    exit 1
fi

BIN="target/armv7-unknown-linux-musleabihf/release/eidolon"
if [[ ! -f "${BIN}" ]]; then
    ./scripts/build-kobo.sh
fi

REMOTE_DIR="/mnt/onboard/.adds/eidolon"
echo "[deploy-ssh] Uploading Eidolon to ${TARGET_HOST}:${REMOTE_DIR} ..."
ssh "${TARGET_HOST}" "mkdir -p ${REMOTE_DIR} && killall -TERM eidolon 2>/dev/null || true"
scp "${BIN}" "${TARGET_HOST}:${REMOTE_DIR}/eidolon.new"
scp kobo/eidolon/launch.sh kobo/eidolon/nickel.sh kobo/eidolon/usbms.sh "${TARGET_HOST}:${REMOTE_DIR}/"
ssh "${TARGET_HOST}" "mv ${REMOTE_DIR}/eidolon.new ${REMOTE_DIR}/eidolon && nohup ${REMOTE_DIR}/launch.sh >/dev/null 2>&1 &"
echo "[deploy-ssh] Deployed and restarted Eidolon on ${TARGET_HOST}."
