#!/usr/bin/env bash
set -euo pipefail

# Developer convenience runner for ClipDeck 2.0 (Rust)
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
BIN_LOCAL="$ROOT_DIR/target/release/clipdeck"
BIN_INSTALLED="$HOME/.local/bin/clipdeck"

if [ ! -x "$BIN_LOCAL" ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
  (cd "$ROOT_DIR" && cargo build --release)
fi

if [ "${1:-}" = "--restart" ]; then
  if command -v systemctl >/dev/null 2>&1 && systemctl --user list-unit-files clipdeck.service >/dev/null 2>&1; then
    systemctl --user restart clipdeck.service
    sleep 0.5
    "${BIN_INSTALLED}" --status
  else
    "$BIN_LOCAL" --quit >/dev/null 2>&1 || true
    sleep 0.2
    nohup "$BIN_LOCAL" --background >/dev/null 2>&1 &
    sleep 0.5
    "$BIN_LOCAL" --status
  fi
else
  exec "$BIN_LOCAL" "$@"
fi
