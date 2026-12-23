#!/usr/bin/env bash
set -euo pipefail

export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

TARGET="armv7-unknown-linux-musleabihf"
echo "[build-kobo] Cross-compiling eidolon for Kobo Sage (${TARGET}) via cargo-zigbuild..."
cargo zigbuild --release --package eidolon-app --target "${TARGET}"

BIN="target/${TARGET}/release/eidolon"
ls -lh "${BIN}"
file "${BIN}"
