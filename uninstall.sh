#!/usr/bin/env bash
set -euo pipefail

APP_ID="clipdeck"
BIN_PATH="$HOME/.local/bin/$APP_ID"

PURGE=0
for arg in "$@"; do
  if [ "$arg" = "--purge" ]; then
    PURGE=1
  fi
done

if [ "$(uname -s)" = "Darwin" ]; then
  PLIST_PATH="$HOME/Library/LaunchAgents/org.clipdeck.app.plist"
  APP_BUNDLE="$HOME/Applications/ClipDeck.app"
  DATA_DIR="$HOME/Library/Application Support/ClipDeck"
  CACHE_DIR="$HOME/Library/Caches/ClipDeck"

  if [ -f "$PLIST_PATH" ]; then
    launchctl unload "$PLIST_PATH" >/dev/null 2>&1 || true
    rm -f "$PLIST_PATH"
  fi
  if [ -x "$BIN_PATH" ]; then
    "$BIN_PATH" --quit >/dev/null 2>&1 || true
  fi
  rm -f "$BIN_PATH"
  rm -rf "$APP_BUNDLE" "$CACHE_DIR"

  if [ "$PURGE" -eq 1 ]; then
    rm -rf "$DATA_DIR"
    echo "ClipDeck and all stored macOS clipboard data/settings removed."
  else
    echo "ClipDeck uninstalled. (Your history & settings remain in '$DATA_DIR'; pass --purge to delete them.)"
  fi
  exit 0
fi

DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/$APP_ID"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/$APP_ID"
DESKTOP_FILE="${XDG_DATA_HOME:-$HOME/.local/share}/applications/$APP_ID.desktop"
ICON_ROOT="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"
AUTOSTART_FILE="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/$APP_ID.desktop"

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

rm -f "$BIN_PATH" "$HOME/.local/bin/clipdeck-native" "$DESKTOP_FILE" "$AUTOSTART_FILE"
rm -f "$ICON_ROOT"/*/apps/"$APP_ID".png "$ICON_ROOT"/scalable/apps/"$APP_ID".svg
rm -rf "${XDG_RUNTIME_DIR:-/nonexistent}/$APP_ID"
rm -rf "$DATA_DIR/venv" "$DATA_DIR/source"

if [ "$PURGE" -eq 1 ]; then
  rm -rf "$DATA_DIR" "$CONFIG_DIR"
  echo "ClipDeck and all stored clipboard data/settings removed."
else
  echo "ClipDeck uninstalled. (Your history & settings remain in $DATA_DIR and $CONFIG_DIR; pass --purge to delete them.)"
fi
