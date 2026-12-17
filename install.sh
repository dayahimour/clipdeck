#!/usr/bin/env bash
set -euo pipefail

# ClipDeck 2.0 Universal Installer — Linux (All Distros: x86_64 & ARM64, glibc & musl) & macOS (Apple Silicon & Intel)
# Pure Rust standalone binary — Zero Qt, Zero Python, Zero GTK, Zero GPU deps.
# For Windows 10/11 (x86_64 & ARM64), use install.ps1 instead.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || pwd)"
REPO_SLUG="${CLIPDECK_REPO_SLUG:-dayahimour/clipdeck}"
REPO_URL="${CLIPDECK_REPO:-https://github.com/$REPO_SLUG}"
APP_ID="clipdeck"

OS_NAME="$(uname -s)"
RAW_ARCH="$(uname -m)"
case "$RAW_ARCH" in
  x86_64|amd64)  ARCH="x86_64" ;;
  aarch64|arm64) ARCH="arm64" ;;
  *)
    echo "Error: Unsupported CPU architecture: $RAW_ARCH" >&2
    exit 1
    ;;
esac

ENABLE_AUTOSTART=1
DEV_MODE=0
FROM_SOURCE=0
FORCE_RELEASE=0
PREBUILT_BIN=""

while [ $# -gt 0 ]; do
  case "$1" in
    --no-autostart) ENABLE_AUTOSTART=0 ;;
    --autostart) ENABLE_AUTOSTART=1 ;;
    --dev) DEV_MODE=1 ;;
    --from-source) FROM_SOURCE=1 ;;
    --release) FORCE_RELEASE=1 ;;
    --bin)
      shift
      PREBUILT_BIN="${1:-}"
      ;;
    -h|--help)
      echo "Usage: ./install.sh [--autostart | --no-autostart] [--dev] [--from-source] [--release] [--bin PATH]"
      echo "  --dev           Link ~/.local/bin/clipdeck directly to ./target/release/clipdeck"
      echo "  --from-source   Force building from Rust source with cargo"
      echo "  --release       Download the prebuilt release binary from GitHub Releases"
      echo "  --bin PATH      Install a prebuilt clipdeck binary instead of compiling"
      exit 0
      ;;
  esac
  shift
done

die() { echo "" >&2; echo "Error: $1" >&2; [ -n "${2:-}" ] && echo "  Fix: $2" >&2; exit 1; }
warn() { echo "  ! $1"; [ -n "${2:-}" ] && echo "    $2"; }

verify_sha256() {
  local file="$1"
  local sums="$2"
  local asset="$3"
  local expected actual
  expected="$(awk -v a="$asset" '$2 == a || $2 == "*"a {print $1; exit}' "$sums" 2>/dev/null || true)"
  [ -n "$expected" ] || return 0
  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$file" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 "$file" | awk '{print $1}')"
  else
    return 0
  fi
  if [ "$actual" != "$expected" ]; then
    die "SHA-256 checksum mismatch for $asset (expected $expected, got $actual)"
  fi
  echo "==> SHA-256 checksum verified."
}

download_release_binary() {
  local asset="$1"
  local out_bin="$2"
  local url="https://github.com/$REPO_SLUG/releases/latest/download/$asset"
  local sums_url="https://github.com/$REPO_SLUG/releases/latest/download/SHA256SUMS.txt"
  local tmp_dir
  tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/clipdeck-dl.XXXXXX")"
  trap 'rm -rf "$tmp_dir"' RETURN

  echo "==> Downloading prebuilt binary ($asset)..."
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url" -o "$tmp_dir/$asset" || return 1
    curl -fsSL "$sums_url" -o "$tmp_dir/SHA256SUMS.txt" 2>/dev/null || true
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$tmp_dir/$asset" "$url" || return 1
    wget -qO "$tmp_dir/SHA256SUMS.txt" "$sums_url" 2>/dev/null || true
  else
    return 1
  fi

  if [ -s "$tmp_dir/SHA256SUMS.txt" ]; then
    verify_sha256 "$tmp_dir/$asset" "$tmp_dir/SHA256SUMS.txt" "$asset"
  fi

  tar -xzf "$tmp_dir/$asset" -C "$tmp_dir"
  if [ -f "$tmp_dir/clipdeck" ]; then
    cp "$tmp_dir/clipdeck" "$out_bin"
  elif [ -f "$tmp_dir/ClipDeck.app/Contents/MacOS/clipdeck" ]; then
    cp "$tmp_dir/ClipDeck.app/Contents/MacOS/clipdeck" "$out_bin"
  else
    return 1
  fi
  chmod +x "$out_bin"
  return 0
}

# Ensure rustup/cargo user bin is visible
if [ -d "$HOME/.cargo/bin" ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi

# ============================================================================
# macOS Installation Path (Apple Silicon arm64 & Intel x86_64)
# ============================================================================
if [ "$OS_NAME" = "Darwin" ]; then
  echo "==> Installing ClipDeck 2.0 for macOS ($ARCH)..."
  BIN_DIR="$HOME/.local/bin"
  APPS_DIR="$HOME/Applications"
  APP_BUNDLE="$APPS_DIR/ClipDeck.app"
  PLIST_PATH="$HOME/Library/LaunchAgents/org.clipdeck.app.plist"
  mkdir -p "$BIN_DIR" "$APPS_DIR"

  BUILT_BIN=""
  TMP_BIN=""
  if [ -n "$PREBUILT_BIN" ]; then
    [ -x "$PREBUILT_BIN" ] || die "Prebuilt binary not executable: $PREBUILT_BIN"
    BUILT_BIN="$PREBUILT_BIN"
  elif [ "$FROM_SOURCE" -eq 0 ] && [ "$FORCE_RELEASE" -eq 1 -o ! -f "$SCRIPT_DIR/Cargo.toml" -o ! -x "$(command -v cargo 2>/dev/null || true)" ]; then
    TMP_BIN="$(mktemp "${TMPDIR:-/tmp}/clipdeck-mac.XXXXXX")"
    if download_release_binary "clipdeck-macos-$ARCH.tar.gz" "$TMP_BIN"; then
      BUILT_BIN="$TMP_BIN"
    else
      rm -f "$TMP_BIN"
      TMP_BIN=""
    fi
  fi

  if [ -z "$BUILT_BIN" ]; then
    [ -f "$SCRIPT_DIR/Cargo.toml" ] || die "Could not download prebuilt macOS binary and no local source found." "Install Rust (https://rustup.rs) and clone $REPO_URL"
    command -v cargo >/dev/null 2>&1 || die "Rust (cargo) is required to build from source." "Install Rust via https://rustup.rs"
    echo "==> Building optimized ClipDeck macOS release binary ($(rustc --version))..."
    (cd "$SCRIPT_DIR" && cargo build --release)
    BUILT_BIN="$SCRIPT_DIR/target/release/$APP_ID"
  fi

  if [ -x "$BIN_DIR/$APP_ID" ]; then
    "$BIN_DIR/$APP_ID" --quit >/dev/null 2>&1 || true
  fi

  if [ -x "$SCRIPT_DIR/scripts/package-macos-app.sh" ]; then
    bash "$SCRIPT_DIR/scripts/package-macos-app.sh" "$BUILT_BIN" "$APPS_DIR"
  else
    rm -rf "$APP_BUNDLE"
    mkdir -p "$APP_BUNDLE/Contents/MacOS"
    cp "$BUILT_BIN" "$APP_BUNDLE/Contents/MacOS/$APP_ID"
    chmod +x "$APP_BUNDLE/Contents/MacOS/$APP_ID"
    cat > "$APP_BUNDLE/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>clipdeck</string>
  <key>CFBundleIdentifier</key><string>org.clipdeck.app</string>
  <key>CFBundleName</key><string>ClipDeck</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
  fi

  rm -f "$BIN_DIR/$APP_ID"
  if [ "$DEV_MODE" -eq 1 ]; then
    ln -sf "$BUILT_BIN" "$BIN_DIR/$APP_ID"
  else
    ln -sf "$APP_BUNDLE/Contents/MacOS/$APP_ID" "$BIN_DIR/$APP_ID"
  fi
  [ -n "$TMP_BIN" ] && rm -f "$TMP_BIN"

  if [ "$ENABLE_AUTOSTART" -eq 1 ]; then
    mkdir -p "$(dirname "$PLIST_PATH")"
    cat > "$PLIST_PATH" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>org.clipdeck.app</string>
  <key>ProgramArguments</key>
  <array><string>$APP_BUNDLE/Contents/MacOS/$APP_ID</string><string>--background</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
</dict>
</plist>
EOF
    launchctl unload "$PLIST_PATH" >/dev/null 2>&1 || true
    launchctl load -w "$PLIST_PATH" >/dev/null 2>&1 || true
    echo "==> LaunchAgent enabled ($PLIST_PATH)"
  fi

  echo ""
  echo "ClipDeck 2.0 installed for macOS!"
  echo "  App:      $APP_BUNDLE"
  echo "  CLI:      $BIN_DIR/$APP_ID"
  echo "  Shortcut: Cmd + Shift + V (customizable in Settings)"
  exit 0
fi

# ============================================================================
# Linux Universal Installation Path (All Distros: glibc & musl, x86_64 & ARM64)
# ============================================================================
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/$APP_ID"
BIN_DIR="$HOME/.local/bin"
APPS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICON_ROOT="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"
AUTOSTART_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/autostart"

detect_libc() {
  if ldd --version 2>&1 | grep -qi musl; then
    echo musl
  elif [ -f /etc/alpine-release ]; then
    echo musl
  else
    echo glibc
  fi
}
LIBC="$(detect_libc)"
LINUX_ARCH="$( [ "$ARCH" = "arm64" ] && echo aarch64 || echo x86_64 )"

# ---------------------------------------------------------------- bootstrap
# Supports `curl -fsSL …/install.sh | bash`: without a Cargo.toml next to this
# script, fetch the repository into ~/.local/share/clipdeck/source for assets & desktop file.
if [ ! -f "$SCRIPT_DIR/Cargo.toml" ] || [ ! -d "$SCRIPT_DIR/src" ]; then
  SRC_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/clipdeck/source"
  echo "==> Downloading ClipDeck assets into $SRC_DIR"
  mkdir -p "$(dirname "$SRC_DIR")"
  if command -v git >/dev/null 2>&1; then
    if [ -d "$SRC_DIR/.git" ]; then
      git -C "$SRC_DIR" pull --ff-only --quiet
    else
      rm -rf "$SRC_DIR"
      git clone --depth 1 --quiet "$REPO_URL.git" "$SRC_DIR"
    fi
  elif command -v curl >/dev/null 2>&1; then
    rm -rf "$SRC_DIR" && mkdir -p "$SRC_DIR"
    curl -fsSL "$REPO_URL/archive/refs/heads/main.tar.gz" | tar -xz --strip-components=1 -C "$SRC_DIR"
  else
    die "git or curl is required to download ClipDeck."
  fi
  exec bash "$SRC_DIR/install.sh" \
    $([ "$ENABLE_AUTOSTART" -eq 0 ] && echo --no-autostart || echo --autostart) \
    $([ "$DEV_MODE" -eq 1 ] && echo --dev || true) \
    $([ "$FROM_SOURCE" -eq 1 ] && echo --from-source || true) \
    $([ "$FORCE_RELEASE" -eq 1 ] && echo --release || true) \
    ${PREBUILT_BIN:+--bin "$PREBUILT_BIN"}
fi

echo "==> Installing ClipDeck 2.0 (Rust · Linux $LINUX_ARCH/$LIBC) from: $SCRIPT_DIR"

# ---------------------------------------------------------------- distro hints
DISTRO_ID=""
DISTRO_LIKE=""
if [ -r /etc/os-release ]; then
  # shellcheck disable=SC1091
  . /etc/os-release
  DISTRO_ID="${ID:-}"
  DISTRO_LIKE="${ID_LIKE:-}"
fi

family() {
  case " $DISTRO_ID $DISTRO_LIKE " in
    *" debian "*|*" ubuntu "*|*" pop "*|*" mint "*|*" kali "*|*" devuan "*) echo debian ;;
    *" suse "*|*" opensuse "*|*" opensuse-tumbleweed "*|*" opensuse-leap "*) echo suse ;;
    *" fedora "*|*" rhel "*|*" centos "*|*" rocky "*|*" alma "*|*" mageia "*|*" bazzite "*) echo fedora ;;
    *" arch "*|*" manjaro "*|*" endeavouros "*|*" cachyos "*|*" garuda "*|*" artix "*) echo arch ;;
    *" alpine "*) echo alpine ;;
    *" void "*) echo void ;;
    *" nixos "*) echo nixos ;;
    *" gentoo "*) echo gentoo ;;
    *" solus "*) echo solus ;;
    *) echo other ;;
  esac
}
FAMILY="$(family)"

# pkg_hint <debian> <fedora> <arch> <suse> <alpine> <void> <nixos> <gentoo>
pkg_hint() {
  case "$FAMILY" in
    debian) echo "sudo apt install $1" ;;
    fedora) echo "sudo dnf install $2" ;;
    arch)   echo "sudo pacman -S --needed $3" ;;
    suse)   echo "sudo zypper install $4" ;;
    alpine) echo "sudo apk add $5" ;;
    void)   echo "sudo xbps-install $6" ;;
    nixos)  echo "nix-shell -p ${7:-rustc cargo gcc}" ;;
    gentoo) echo "sudo emerge ${8:-dev-lang/rust}" ;;
    *)      echo "install: $1 via your package manager" ;;
  esac
}

# ---------------------------------------------------------------- build or download binary
BUILT_BIN=""
TMP_DL_BIN=""
if [ -n "$PREBUILT_BIN" ]; then
  [ -x "$PREBUILT_BIN" ] || die "Prebuilt binary not executable: $PREBUILT_BIN"
  BUILT_BIN="$PREBUILT_BIN"
elif [ "$FORCE_RELEASE" -eq 1 ] || { [ "$FROM_SOURCE" -eq 0 ] && { ! command -v cargo >/dev/null 2>&1 || ! command -v cc >/dev/null 2>&1; }; }; then
  ASSET="clipdeck-linux-${LINUX_ARCH}-${LIBC}.tar.gz"
  TMP_DL_BIN="$(mktemp "${TMPDIR:-/tmp}/clipdeck-bin.XXXXXX")"
  if download_release_binary "$ASSET" "$TMP_DL_BIN" && "$TMP_DL_BIN" --version >/dev/null 2>&1; then
    BUILT_BIN="$TMP_DL_BIN"
  else
    # Fallback to universal static musl build if glibc asset unavailable or host glibc is older (e.g. RHEL 9 / Debian 11)
    if [ "$LIBC" = "glibc" ] && download_release_binary "clipdeck-linux-${LINUX_ARCH}-musl.tar.gz" "$TMP_DL_BIN" && "$TMP_DL_BIN" --version >/dev/null 2>&1; then
      BUILT_BIN="$TMP_DL_BIN"
    else
      rm -f "$TMP_DL_BIN"
      TMP_DL_BIN=""
    fi
  fi
fi

if [ -z "$BUILT_BIN" ]; then
  if ! command -v cargo >/dev/null 2>&1 || ! command -v cc >/dev/null 2>&1; then
    die "Rust (cargo) and a C compiler (gcc/cc) are required to build ClipDeck from source (and prebuilt release download was unavailable)." \
        "$(pkg_hint 'cargo gcc libc6-dev' 'cargo gcc' 'rust gcc' 'cargo gcc' 'cargo gcc musl-dev' 'cargo gcc' 'rustc cargo gcc' 'dev-lang/rust') — or install Rust via https://rustup.rs"
  fi
  echo "==> Building optimized ClipDeck release binary ($(rustc --version))..."
  (cd "$SCRIPT_DIR" && cargo build --release)
  BUILT_BIN="$SCRIPT_DIR/target/release/$APP_ID"
fi

[ -x "$BUILT_BIN" ] || die "Built binary missing at $BUILT_BIN"

mkdir -p "$DATA_DIR" "$BIN_DIR" "$APPS_DIR" "$ICON_ROOT"
chmod 700 "$DATA_DIR"

# Reclaim legacy Python v1.2 virtual environment if present (never touches history.db or settings.json!)
if [ -d "$DATA_DIR/venv" ]; then
  echo "==> Cleaning up legacy Python v1.2 virtual environment (your history & settings are preserved)"
  rm -rf "$DATA_DIR/venv"
fi

# Install binary atomically (remove first so overwriting a running binary never hits ETXTBSY)
rm -f "$BIN_DIR/$APP_ID"
if [ "$DEV_MODE" -eq 1 ] && [ -z "$TMP_DL_BIN" ]; then
  ln -sf "$BUILT_BIN" "$BIN_DIR/$APP_ID"
  echo "==> Linked $BIN_DIR/$APP_ID -> $BUILT_BIN (dev mode)"
else
  install -Dm755 "$BUILT_BIN" "$BIN_DIR/$APP_ID"
  echo "==> Installed standalone binary: $BIN_DIR/$APP_ID ($(du -h "$BIN_DIR/$APP_ID" | awk '{print $1}'))"
fi
[ -n "$TMP_DL_BIN" ] && rm -f "$TMP_DL_BIN"

# Desktop integration hints (purely optional; zero required runtime libraries beyond libc/libm)
SESSION="${XDG_SESSION_TYPE:-}"
echo "==> Checking desktop integration ($FAMILY · $LINUX_ARCH/$LIBC · ${SESSION:-unknown session} · ${XDG_CURRENT_DESKTOP:-unknown desktop})"
if [ "$SESSION" = "wayland" ]; then
  command -v wtype >/dev/null 2>&1 || warn "Optional: install 'wtype' for automatic paste on wlroots compositors (Sway, Hyprland)." ""
fi
case "${XDG_CURRENT_DESKTOP:-}" in
  *GNOME*)
    if command -v gnome-extensions >/dev/null 2>&1 && ! gnome-extensions list --enabled 2>/dev/null | grep -qi appindicator; then
      warn "GNOME hides tray icons by default; enable the AppIndicator extension to see the panel icon." \
           "$(pkg_hint gnome-shell-extension-appindicator gnome-shell-extension-appindicator gnome-shell-extension-appindicator gnome-shell-extension-appindicator gnome-shell-extension-appindicator gnome-shell-extension-appindicator)"
    fi
    ;;
esac

# Install icons (scalable + pixel-perfect PNG sizes) and the desktop entry
for icon in "$SCRIPT_DIR"/assets/icons/hicolor/*/apps/clipdeck.*; do
  [ -f "$icon" ] || continue
  rel="${icon#"$SCRIPT_DIR/assets/icons/hicolor/"}"
  install -Dm644 "$icon" "$ICON_ROOT/$rel"
done
sed "s|^Exec=clipdeck|Exec=$BIN_DIR/$APP_ID|" "$SCRIPT_DIR/assets/clipdeck.desktop" > "$APPS_DIR/clipdeck.desktop"
chmod 644 "$APPS_DIR/clipdeck.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$ICON_ROOT" >/dev/null 2>&1 || true
fi

if [ "$ENABLE_AUTOSTART" -eq 1 ]; then
  if command -v systemctl >/dev/null 2>&1 && systemctl --user is-system-running >/dev/null 2>&1; then
    SYSTEMD_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
    mkdir -p "$SYSTEMD_DIR"
    cat > "$SYSTEMD_DIR/clipdeck.service" <<EOF
[Unit]
Description=ClipDeck clipboard manager
PartOf=graphical-session.target
After=graphical-session.target
StartLimitIntervalSec=0

[Service]
Type=simple
ExecStart=$BIN_DIR/$APP_ID --background
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
EOF
    rm -f "$AUTOSTART_DIR/clipdeck.desktop"
    systemctl --user daemon-reload
    systemctl --user enable clipdeck.service >/dev/null 2>&1 || true
    systemctl --user restart clipdeck.service
    echo "==> Persistent systemd user service enabled & restarted (clipdeck.service)"
  else
    mkdir -p "$AUTOSTART_DIR"
    cat > "$AUTOSTART_DIR/clipdeck.desktop" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=ClipDeck
Comment=Clipboard history for Linux
Comment[ar]=سجل الحافظة لنظام لينكس
Exec=$BIN_DIR/$APP_ID --background
Icon=clipdeck
Terminal=false
Categories=Utility;
X-GNOME-Autostart-enabled=true
StartupNotify=false
EOF
    echo "==> Autostart enabled ($AUTOSTART_DIR/clipdeck.desktop)"
  fi
fi

echo ""
echo "ClipDeck 2.0 installed successfully!"
echo "  Binary: $BIN_DIR/$APP_ID"
if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
  echo "  Note: Add '$BIN_DIR' to your PATH (e.g. export PATH=\"\$HOME/.local/bin:\$PATH\")"
fi
echo ""
echo "Quick start:"
echo "  $BIN_DIR/$APP_ID --background   # Start in system tray"
echo "  Default global shortcut (X11):  Super + V"
if [ "${XDG_SESSION_TYPE:-}" = "wayland" ]; then
  echo "  Wayland tip: Bind your desktop shortcut to '$BIN_DIR/$APP_ID --toggle'"
fi
