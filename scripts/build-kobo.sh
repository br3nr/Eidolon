#!/usr/bin/env bash
set -euo pipefail

export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

TARGET="armv7-unknown-linux-musleabihf"
echo "[build-kobo] Cross-compiling eidolon for Kobo Sage (${TARGET}, Cortex-A53 + NEON) via cargo-zigbuild..."
RUSTFLAGS="-C target-cpu=cortex-a53 -C target-feature=+neon" \
  cargo zigbuild --release --package eidolon-app --target "${TARGET}"

BIN="target/${TARGET}/release/eidolon"
ls -lh "${BIN}"
file "${BIN}"
