#!/usr/bin/env bash
set -euo pipefail

APP_ID="clipdeck"
BIN_PATH="$HOME/.local/bin/$APP_ID"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/$APP_ID"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/$APP_ID"
DESKTOP_FILE="${XDG_DATA_HOME:-$HOME/.local/share}/applications/$APP_ID.desktop"
ICON_ROOT="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"
AUTOSTART_FILE="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/$APP_ID.desktop"

PURGE=0
for arg in "$@"; do
  if [ "$arg" = "--purge" ]; then
    PURGE=1
  fi
done

# Only touch systemd when *this* installation's unit file exists.
UNIT_FILE="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/clipdeck.service"
if [ -f "$UNIT_FILE" ] && command -v systemctl >/dev/null 2>&1; then
  systemctl --user disable --now clipdeck.service >/dev/null 2>&1 || true
  rm -f "$UNIT_FILE"
  systemctl --user daemon-reload >/dev/null 2>&1 || true
fi

if [ -x "$BIN_PATH" ]; then
  "$BIN_PATH" --quit >/dev/null 2>&1 || true
fi

rm -f "$BIN_PATH" "$DESKTOP_FILE" "$AUTOSTART_FILE"
rm -f "$ICON_ROOT"/*/apps/"$APP_ID".png "$ICON_ROOT"/scalable/apps/"$APP_ID".svg
rm -rf "${XDG_RUNTIME_DIR:-/nonexistent}/$APP_ID"
rm -rf "$DATA_DIR/venv" "$DATA_DIR/source"

if [ "$PURGE" -eq 1 ]; then
  rm -rf "$DATA_DIR" "$CONFIG_DIR"
  echo "ClipDeck and all stored clipboard data/settings removed."
else
  echo "ClipDeck uninstalled. (Your history & settings remain in $DATA_DIR and $CONFIG_DIR; pass --purge to delete them.)"
fi
