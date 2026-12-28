#!/usr/bin/env bash
set -euo pipefail

# Reusable Calibre-free KCC + Metadata + Cover + Sorting pipeline for Kobo Sage / Eidolon.
# Usage:
#   ./tools/manga-prep/run.sh ~/Documents/manga/"One Piece (Digital) (1r0n)" --series "One Piece"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
KCC_HOME="${EIDOLON_KCC_HOME:-$HOME/.local/share/eidolon-kcc}"

if [ ! -x "${KCC_HOME}/.venv/bin/python" ] || [ ! -f "${KCC_HOME}/src/kcc-c2e.py" ]; then
  echo "[manga-prep] Bootstrapping Kindle Comic Converter v13.0.4 into ${KCC_HOME}..."
  mkdir -p "${KCC_HOME}"
  if [ ! -d "${KCC_HOME}/src" ]; then
    git clone --depth 1 --branch v13.0.4 https://github.com/ciromattia/kcc.git "${KCC_HOME}/src"
  fi
  uv venv --python 3.13 "${KCC_HOME}/.venv"
  grep -v -iE 'pyside6|raven|pywin32' "${KCC_HOME}/src/requirements.txt" > "${KCC_HOME}/cli-reqs.txt"
  uv pip install --python "${KCC_HOME}/.venv/bin/python" -r "${KCC_HOME}/cli-reqs.txt" PySide6-Essentials
fi

exec "${KCC_HOME}/.venv/bin/python" "${SCRIPT_DIR}/manga_prep.py" "$@"
