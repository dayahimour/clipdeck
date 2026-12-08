#!/usr/bin/env bash
set -euo pipefail

# ClipDeck Universal Linux Installer
# Supports Ubuntu, Debian, Linux Mint, Xubuntu, Fedora, Arch, openSUSE, and more.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || pwd)"
REPO_URL="${CLIPDECK_REPO:-https://github.com/dayahimour/clipdeck}"
APP_ID="clipdeck"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/$APP_ID"
VENV_DIR="$DATA_DIR/venv"
BIN_DIR="$HOME/.local/bin"
APPS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICON_ROOT="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"
AUTOSTART_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/autostart"

ENABLE_AUTOSTART=1
DEV_MODE=0
for arg in "$@"; do
  case "$arg" in
    --no-autostart) ENABLE_AUTOSTART=0 ;;
    --autostart) ENABLE_AUTOSTART=1 ;;
    --dev) DEV_MODE=1 ;;
    -h|--help)
      echo "Usage: ./install.sh [--autostart | --no-autostart] [--dev]"
      echo "  --dev           Link launcher directly to ./src for live development edits"
      exit 0
      ;;
  esac
done

# ---------------------------------------------------------------- bootstrap
# Supports `curl -fsSL …/install.sh | bash`: without a source tree next to this
# script, fetch the project into ~/.local/share/clipdeck/source and run from there.
if [ ! -f "$SCRIPT_DIR/pyproject.toml" ] || [ ! -d "$SCRIPT_DIR/src/clipdeck" ]; then
  SRC_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/clipdeck/source"
  echo "==> Downloading ClipDeck into $SRC_DIR"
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
    echo "Error: git or curl is required to download ClipDeck." >&2
    exit 1
  fi
  exec bash "$SRC_DIR/install.sh" "$@"
fi

echo "==> Installing ClipDeck from: $SCRIPT_DIR"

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
    *" debian "*|*" ubuntu "*) echo debian ;;
    *" fedora "*|*" rhel "*|*" centos "*) echo fedora ;;
    *" arch "*) echo arch ;;
    *" suse "*|*" opensuse "*|*" opensuse-tumbleweed "*|*" opensuse-leap "*) echo suse ;;
    *) echo other ;;
  esac
}
FAMILY="$(family)"

# pkg_hint <debian> <fedora> <arch> <suse>
pkg_hint() {
  case "$FAMILY" in
    debian) echo "sudo apt install $1" ;;
    fedora) echo "sudo dnf install $2" ;;
    arch)   echo "sudo pacman -S --needed $3" ;;
    suse)   echo "sudo zypper install $4" ;;
    *)      echo "install: $1 (Debian/Ubuntu name) via your package manager" ;;
  esac
}

die() { echo "" >&2; echo "Error: $1" >&2; [ -n "${2:-}" ] && echo "  Fix: $2" >&2; exit 1; }
warn() { echo "  ! $1"; [ -n "${2:-}" ] && echo "    $2"; }

# ---------------------------------------------------------------- python
command -v python3 >/dev/null 2>&1 \
  || die "python3 (3.10 or newer) is required." "$(pkg_hint python3 python3 python python3)"

python3 -c 'import sys; sys.exit(0 if sys.version_info >= (3, 10) else 1)' \
  || die "Python $(python3 -c 'import sys; print("%d.%d" % sys.version_info[:2])') is too old; ClipDeck needs 3.10+." \
         "Use a newer distro release, or install python3.10+ from your distro's backports."

# Debian/Ubuntu split venv/ensurepip into a separate package.
python3 -c 'import venv, ensurepip' >/dev/null 2>&1 \
  || die "Python's venv module is missing." "$(pkg_hint python3-venv python3 python python3)"

mkdir -p "$DATA_DIR" "$BIN_DIR" "$APPS_DIR" "$ICON_ROOT"
chmod 700 "$DATA_DIR"

# Lightweight venv that can reuse the distro's PyQt6 when it is new enough.
if [ ! -x "$VENV_DIR/bin/python" ]; then
  echo "==> Creating virtual environment at $VENV_DIR"
  rm -rf "$VENV_DIR"
  python3 -m venv --system-site-packages "$VENV_DIR"
fi

# ---------------------------------------------------------------- PyQt6
# Needs >= 6.5 *and* the QtSvg/QtNetwork modules (separate packages on some distros).
QT_CHECK='
import sys
try:
    from PyQt6 import QtCore, QtGui, QtWidgets, QtSvg, QtNetwork  # noqa: F401
except Exception as exc:
    print(f"missing: {exc}"); sys.exit(1)
if QtCore.PYQT_VERSION < 0x060500:
    print(f"too old: PyQt6 {QtCore.PYQT_VERSION_STR}"); sys.exit(1)
print(f"ok: PyQt6 {QtCore.PYQT_VERSION_STR} / Qt {QtCore.QT_VERSION_STR}")
'
QT_STATUS="$("$VENV_DIR/bin/python" -c "$QT_CHECK" 2>&1 || true)"
QT_FROM_PIP=0
if [ "${QT_STATUS#ok}" = "$QT_STATUS" ]; then
  echo "==> System PyQt6 not usable ($QT_STATUS); installing PyQt6 from PyPI into the venv..."
  "$VENV_DIR/bin/python" -m pip install --quiet --upgrade pip 2>/dev/null || true
  # --ignore-installed: an incomplete *system* PyQt6 (e.g. Ubuntu without
  # python3-pyqt6.qtsvg) would otherwise "satisfy" the requirement and pip
  # would install nothing. The venv copy then shadows the system one.
  "$VENV_DIR/bin/python" -m pip install --quiet --ignore-installed "PyQt6>=6.5.0" \
    || die "Could not download PyQt6." "$(pkg_hint 'python3-pyqt6 python3-pyqt6.qtsvg' python3-pyqt6 'python-pyqt6 qt6-svg' python3-PyQt6) — then re-run ./install.sh"
  QT_STATUS="$("$VENV_DIR/bin/python" -c "$QT_CHECK" 2>&1 || true)"
  [ "${QT_STATUS#ok}" != "$QT_STATUS" ] || die "PyQt6 still not usable: $QT_STATUS"
  QT_FROM_PIP=1
fi
echo "==> $QT_STATUS"

# ---------------------------------------------------------------- runtime libs
has_lib() { ldconfig -p 2>/dev/null | grep -q "$1" || [ -n "$(find /usr/lib* /lib* -maxdepth 3 -name "$1*" -print -quit 2>/dev/null)" ]; }
SESSION="${XDG_SESSION_TYPE:-}"
echo "==> Checking desktop integration ($FAMILY, ${SESSION:-unknown session}, ${XDG_CURRENT_DESKTOP:-unknown desktop})"
if [ "$QT_FROM_PIP" -eq 1 ] && ! has_lib libxcb-cursor.so.0; then
  warn "Qt from PyPI needs libxcb-cursor to open windows on X11." \
       "$(pkg_hint libxcb-cursor0 xcb-util-cursor xcb-util-cursor libxcb-cursor0)"
fi
if ! has_lib libXtst.so.6; then
  warn "libXtst is missing: auto-paste on X11 won't work (copy still does)." \
       "$(pkg_hint libxtst6 libXtst libxtst libXtst6)"
fi
if [ "$SESSION" = "wayland" ]; then
  command -v wl-paste >/dev/null 2>&1 || warn "Install wl-clipboard for background capture on Wayland." \
       "$(pkg_hint wl-clipboard wl-clipboard wl-clipboard wl-clipboard)"
  command -v wtype >/dev/null 2>&1 || warn "Optional: install wtype for auto-paste on wlroots compositors (Sway, Hyprland)." ""
fi
case "${XDG_CURRENT_DESKTOP:-}" in
  *GNOME*)
    if ! gnome-extensions list --enabled 2>/dev/null | grep -qi appindicator; then
      warn "GNOME hides tray icons by default; enable the AppIndicator extension to see the panel icon." \
           "$(pkg_hint gnome-shell-extension-appindicator gnome-shell-extension-appindicator gnome-shell-extension-appindicator gnome-shell-extension-appindicator)"
    fi
    ;;
esac

if [ "$DEV_MODE" -eq 1 ]; then
  echo "==> Installing ClipDeck in live development mode (linked to $SCRIPT_DIR/src)..."
  rm -f "$BIN_DIR/$APP_ID"
  cat > "$BIN_DIR/$APP_ID" <<EOF
#!/usr/bin/env bash
export PYTHONPATH="$SCRIPT_DIR/src\${PYTHONPATH:+:\$PYTHONPATH}"
exec "$VENV_DIR/bin/python" -m clipdeck "\$@"
EOF
  chmod +x "$BIN_DIR/$APP_ID"
else
  echo "==> Installing ClipDeck package..."
  "$VENV_DIR/bin/pip" install --no-deps --no-build-isolation "$SCRIPT_DIR" >/dev/null 2>&1 \
    || "$VENV_DIR/bin/pip" install --no-deps "$SCRIPT_DIR" >/dev/null 2>&1 \
    || {
      echo "==> Using direct source launcher mode"
      rm -f "$BIN_DIR/$APP_ID"
      cat > "$BIN_DIR/$APP_ID" <<EOF
#!/usr/bin/env bash
export PYTHONPATH="$SCRIPT_DIR/src\${PYTHONPATH:+:\$PYTHONPATH}"
exec "$VENV_DIR/bin/python" -m clipdeck "\$@"
EOF
      chmod +x "$BIN_DIR/$APP_ID"
    }
  rm -rf "$SCRIPT_DIR/build" "$SCRIPT_DIR/src/"*.egg-info
  if [ -x "$VENV_DIR/bin/$APP_ID" ]; then
    ln -sf "$VENV_DIR/bin/$APP_ID" "$BIN_DIR/$APP_ID"
  fi
fi

# Install icons (scalable + pixel-perfect PNG sizes) and the desktop entry
for icon in "$SCRIPT_DIR"/assets/icons/hicolor/*/apps/clipdeck.*; do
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
# Keep retrying until the graphical session (DISPLAY/WAYLAND_DISPLAY) is ready.
StartLimitIntervalSec=0

[Service]
Type=simple
ExecStart=$BIN_DIR/$APP_ID --background
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
EOF
    # Remove duplicate XDG autostart file when managed by systemd --user
    rm -f "$AUTOSTART_DIR/clipdeck.desktop"
    systemctl --user daemon-reload
    systemctl --user enable --now clipdeck.service
    echo "==> Persistent systemd user service enabled & started (clipdeck.service)"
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
echo "ClipDeck installed successfully!"
echo "  Launcher: $BIN_DIR/$APP_ID"
if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
  echo "  Note: Add '$BIN_DIR' to your PATH (e.g. export PATH=\"\$HOME/.local/bin:\$PATH\")"
fi
echo ""
echo "Quick start:"
echo "  $BIN_DIR/$APP_ID --background   # Start in system tray"
echo "  Default global shortcut (X11):  Super + V"
if [ "${XDG_SESSION_TYPE:-}" = "wayland" ]; then
  echo "  Wayland tip: Bind your desktop shortcut to '$BIN_DIR/$APP_ID --toggle'"
  echo "  Optional: install 'wl-clipboard' (and 'wtype' for auto-paste)."
fi
