#!/usr/bin/env bash
set -euo pipefail

# Developer convenience runner: runs or restarts ClipDeck directly from ./src
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
export PYTHONPATH="$ROOT_DIR/src${PYTHONPATH:+:$PYTHONPATH}"

if [ "${1:-}" = "--restart" ]; then
  if command -v systemctl >/dev/null 2>&1 && systemctl --user list-unit-files clipdeck.service >/dev/null 2>&1; then
    systemctl --user restart clipdeck.service
    sleep 0.9
    "$HOME/.local/bin/clipdeck" --status
  else
    python3 -m clipdeck --quit >/dev/null 2>&1 || true
    sleep 0.3
    nohup python3 -m clipdeck --background >/dev/null 2>&1 &
    sleep 0.9
    python3 -m clipdeck --status
  fi
else
  exec python3 -m clipdeck "$@"
fi
