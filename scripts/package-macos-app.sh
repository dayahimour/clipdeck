#!/usr/bin/env bash
set -euo pipefail

# Package a standalone ClipDeck macOS .app bundle (`ClipDeck.app`) with LSUIElement=true
# (menu-bar app, no Dock clutter), iconset/icns (when iconutil is present), and ad-hoc signing.

BIN_PATH="${1:?Usage: package-macos-app.sh <clipdeck-binary> <output-dir> [version]}"
OUT_DIR="${2:?Usage: package-macos-app.sh <clipdeck-binary> <output-dir> [version]}"
VERSION="${3:-2.0.0}"

APP_DIR="$OUT_DIR/ClipDeck.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$BIN_PATH" "$APP_DIR/Contents/MacOS/clipdeck"
chmod +x "$APP_DIR/Contents/MacOS/clipdeck"

# Generate native macOS .icns from hicolor PNGs if iconutil is available (macOS runners/hosts)
SCRIPT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
ICON_SRC="$SCRIPT_DIR/assets/icons/hicolor"
if command -v iconutil >/dev/null 2>&1 && [ -d "$ICON_SRC" ]; then
  ICONSET="$OUT_DIR/clipdeck.iconset"
  rm -rf "$ICONSET" && mkdir -p "$ICONSET"
  [ -f "$ICON_SRC/16x16/apps/clipdeck.png" ]   && cp "$ICON_SRC/16x16/apps/clipdeck.png"   "$ICONSET/icon_16x16.png"
  [ -f "$ICON_SRC/32x32/apps/clipdeck.png" ]   && cp "$ICON_SRC/32x32/apps/clipdeck.png"   "$ICONSET/icon_16x16@2x.png"
  [ -f "$ICON_SRC/32x32/apps/clipdeck.png" ]   && cp "$ICON_SRC/32x32/apps/clipdeck.png"   "$ICONSET/icon_32x32.png"
  [ -f "$ICON_SRC/64x64/apps/clipdeck.png" ]   && cp "$ICON_SRC/64x64/apps/clipdeck.png"   "$ICONSET/icon_32x32@2x.png"
  [ -f "$ICON_SRC/128x128/apps/clipdeck.png" ] && cp "$ICON_SRC/128x128/apps/clipdeck.png" "$ICONSET/icon_128x128.png"
  [ -f "$ICON_SRC/256x256/apps/clipdeck.png" ] && cp "$ICON_SRC/256x256/apps/clipdeck.png" "$ICONSET/icon_128x128@2x.png"
  [ -f "$ICON_SRC/256x256/apps/clipdeck.png" ] && cp "$ICON_SRC/256x256/apps/clipdeck.png" "$ICONSET/icon_256x256.png"
  [ -f "$ICON_SRC/512x512/apps/clipdeck.png" ] && cp "$ICON_SRC/512x512/apps/clipdeck.png" "$ICONSET/icon_256x256@2x.png"
  [ -f "$ICON_SRC/512x512/apps/clipdeck.png" ] && cp "$ICON_SRC/512x512/apps/clipdeck.png" "$ICONSET/icon_512x512.png"
  iconutil -c icns "$ICONSET" -o "$APP_DIR/Contents/Resources/clipdeck.icns" || true
  rm -rf "$ICONSET"
fi

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleExecutable</key><string>clipdeck</string>
  <key>CFBundleIconFile</key><string>clipdeck</string>
  <key>CFBundleIdentifier</key><string>org.clipdeck.app</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>ClipDeck</string>
  <key>CFBundleDisplayName</key><string>ClipDeck</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP_DIR" || true
fi

echo "Packaged macOS bundle: $APP_DIR"
