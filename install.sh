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
    *" debian "*|*" ubuntu "*) echo debian ;;            # Ubuntu, Mint, Pop!_OS, Kali, elementary, Zorin, MX…
    *" suse "*|*" opensuse "*|*" opensuse-tumbleweed "*|*" opensuse-leap "*) echo suse ;;
    *" fedora "*|*" rhel "*|*" centos "*|*" mageia "*) echo fedora ;;  # Fedora, RHEL, Alma, Rocky, CentOS, Nobara…
    *" arch "*) echo arch ;;                             # Arch, Manjaro, EndeavourOS, Garuda, CachyOS…
    *" alpine "*) echo alpine ;;
    *" void "*) echo void ;;
    *) echo other ;;
  esac
}
FAMILY="$(family)"

# pkg_hint <debian> <fedora> <arch> <suse> [<alpine>] [<void>]
# (alpine/void default to the Arch name, which matches for most X11 libraries)
pkg_hint() {
  case "$FAMILY" in
    debian) echo "sudo apt install $1" ;;
    fedora) echo "sudo dnf install $2" ;;
    arch)   echo "sudo pacman -S --needed $3" ;;
    suse)   echo "sudo zypper install $4" ;;
    alpine) echo "sudo apk add ${5:-$3}" ;;
    void)   echo "sudo xbps-install ${6:-$3}" ;;
    *)      echo "install: $1 (Debian/Ubuntu name) via your package manager" ;;
  esac
}

# Package that provides a shared library (by soname), for the families whose package
# managers can't install by soname directly.
soname_pkg() {
  local so="$1" base
  base="${so%%.so*}"
  case "$FAMILY" in
    debian)
      case "$base" in
        libglib-2.0|libgthread-2.0|libgobject-2.0) echo "libglib2.0-0" ;;
        *) # Debian policy: libfoo.so.N -> libfooN, libfoo1.so.N -> libfoo1-N
          local ver="${so##*.so.}"; ver="${ver%%.*}"
          base="$(echo "$base" | tr '[:upper:]' '[:lower:]')"
          case "$base" in *[0-9]) echo "$base-$ver" ;; *) echo "$base$ver" ;; esac ;;
      esac ;;
    arch|void)
      local p=""
      case "$base" in
        libxcb-cursor) p=xcb-util-cursor ;;
        libxcb-icccm|libxcb-ewmh) p=xcb-util-wm ;;
        libxcb-image) p=xcb-util-image ;;
        libxcb-keysyms) p=xcb-util-keysyms ;;
        libxcb-render-util) p=xcb-util-renderutil ;;
        libxcb-util) p=xcb-util ;;
        libxkbcommon-x11) p=libxkbcommon-x11 ;;
        libxkbcommon) p=libxkbcommon ;;
        libxcb*) p=libxcb ;;
        libX11*) [ "$FAMILY" = arch ] && p=libx11 || p=libX11 ;;
        libEGL|libGL|libOpenGL|libGLX) p=libglvnd ;;
        libfontconfig) p=fontconfig ;;
        libfreetype) [ "$FAMILY" = arch ] && p=freetype2 || p=freetype ;;
        libdbus-1) [ "$FAMILY" = arch ] && p=dbus || p=dbus-libs ;;
        libglib-2.0|libgthread-2.0|libgobject-2.0) [ "$FAMILY" = arch ] && p=glib2 || p=glib ;;
        *) p="$so" ;;
      esac
      echo "$p" ;;
    *) echo "$so" ;;
  esac
}

# One install command for a list of missing sonames.
missing_libs_hint() {
  local so pkgs="" arch_tag=""
  case "$(uname -m)" in x86_64|aarch64|ppc64le|s390x|riscv64) arch_tag="(64bit)" ;; esac
  for so in "$@"; do
    case "$FAMILY" in
      fedora|suse) pkgs="$pkgs '$so()$arch_tag'" ;;  # rpm can install by soname
      alpine) pkgs="$pkgs so:$so" ;;                 # apk too
      *) pkgs="$pkgs $(soname_pkg "$so")" ;;
    esac
  done
  pkgs="$(echo "$pkgs" | tr ' ' '\n' | awk 'NF && !seen[$0]++' | tr '\n' ' ')"
  case "$FAMILY" in
    debian) echo "sudo apt install $pkgs" ;;
    fedora) echo "sudo dnf install $pkgs" ;;
    suse)   echo "sudo zypper install $pkgs" ;;
    arch)   echo "sudo pacman -S --needed $pkgs" ;;
    alpine) echo "sudo apk add $pkgs" ;;
    void)   echo "sudo xbps-install $pkgs" ;;
    *)      echo "install the packages that provide: $*" ;;
  esac
}

die() { echo "" >&2; echo "Error: $1" >&2; [ -n "${2:-}" ] && echo "  Fix: $2" >&2; exit 1; }
warn() { echo "  ! $1"; [ -n "${2:-}" ] && echo "    $2"; }

# ---------------------------------------------------------------- python
# The newest Python 3.10+ on the system: some distros keep an old `python3` and ship
# newer ones side by side (openSUSE Leap: 3.6 + python312; RHEL/Alma/Rocky 9: 3.9 + python3.12).
PY=""
for cand in python3.14 python3.13 python3.12 python3.11 python3.10 python3; do
  if command -v "$cand" >/dev/null 2>&1 \
     && "$cand" -c 'import sys; sys.exit(0 if sys.version_info >= (3, 10) else 1)' 2>/dev/null; then
    PY="$(command -v "$cand")"
    break
  fi
done
if [ -z "$PY" ]; then
  if command -v python3 >/dev/null 2>&1; then
    die "Python $(python3 -c 'import sys; print("%d.%d" % sys.version_info[:2])') is too old; ClipDeck needs 3.10 or newer." \
        "$(pkg_hint python3.12 python3.12 python python312 python3 python3) — or use a newer release of your distro."
  fi
  die "python3 (3.10 or newer) is required." "$(pkg_hint python3 python3 python python3 python3 python3)"
fi
PY_NAME="$(basename "$PY")"
echo "==> Using $PY_NAME ($("$PY" -c 'import sys; print("%d.%d.%d" % sys.version_info[:3])'))"

# Debian/Ubuntu split venv/ensurepip into a separate package.
if ! "$PY" -c 'import venv, ensurepip' >/dev/null 2>&1; then
  VENV_PKG="python3-venv"
  [ "$PY_NAME" != "python3" ] && VENV_PKG="$PY_NAME-venv"
  die "Python's venv module is missing." "$(pkg_hint "$VENV_PKG" "$PY_NAME" python "$PY_NAME" "$PY_NAME" "$PY_NAME")"
fi

mkdir -p "$DATA_DIR" "$BIN_DIR" "$APPS_DIR" "$ICON_ROOT"
chmod 700 "$DATA_DIR"

# Lightweight venv that can reuse the distro's PyQt6 when it is new enough.
if [ ! -x "$VENV_DIR/bin/python" ]; then
  echo "==> Creating virtual environment at $VENV_DIR"
  rm -rf "$VENV_DIR"
  "$PY" -m venv --system-site-packages "$VENV_DIR"
fi

# ---------------------------------------------------------------- PyQt6
# Needs >= 6.5 *and* the QtSvg module (separate package on some distros).
QT_CHECK='
import sys
try:
    from PyQt6 import QtCore, QtGui, QtWidgets, QtSvg  # noqa: F401
except Exception as exc:
    print(f"missing: {exc}"); sys.exit(1)
if QtCore.PYQT_VERSION < 0x060500:
    print(f"too old: PyQt6 {QtCore.PYQT_VERSION_STR}"); sys.exit(1)
print(f"ok: PyQt6 {QtCore.PYQT_VERSION_STR} / Qt {QtCore.QT_VERSION_STR}")
'
# Shared libraries PyQt6's own modules and Qt's X11 plugin can't find (asked from
# the dynamic loader, all at once, so the user gets one complete install command).
qt_missing_libs() {
  "$VENV_DIR/bin/python" - 2>/dev/null <<'PY' | xargs -r ldd 2>/dev/null | awk '/not found/ {print $1}' | sort -u | tr '\n' ' '
import glob, importlib.util, os
spec = importlib.util.find_spec("PyQt6")
if spec and spec.submodule_search_locations:
    d = list(spec.submodule_search_locations)[0]
    for name in ("QtCore", "QtGui", "QtWidgets", "QtSvg"):
        for f in glob.glob(os.path.join(d, name + ".*so")):
            print(f)
    for f in glob.glob(os.path.join(d, "Qt6", "plugins", "platforms", "libqxcb.so")):
        print(f)
PY
}

PYQT_SYSTEM_HINT="$(pkg_hint 'python3-pyqt6 python3-pyqt6.qtsvg' python3-pyqt6 'python-pyqt6 qt6-svg' python3-PyQt6 'py3-pyqt6 qt6-qtsvg' 'python3-PyQt6 qt6-svg')"
QT_STATUS="$("$VENV_DIR/bin/python" -c "$QT_CHECK" 2>&1 || true)"
QT_FROM_PIP=0
if [ "${QT_STATUS#ok}" = "$QT_STATUS" ]; then
  # PyPI only has PyQt6 builds for glibc systems; on musl (Alpine…) pip would try to
  # compile Qt bindings from source, which never works on a desktop install.
  if ldd --version 2>&1 | grep -qi musl; then
    die "PyQt6 from your distribution is needed ($QT_STATUS)." "$PYQT_SYSTEM_HINT — then re-run ./install.sh"
  fi
  echo "==> System PyQt6 not usable ($QT_STATUS); installing PyQt6 from PyPI into the venv..."
  "$VENV_DIR/bin/python" -m pip install --quiet --upgrade pip 2>/dev/null || true
  # --ignore-installed: an incomplete *system* PyQt6 (e.g. Ubuntu without
  # python3-pyqt6.qtsvg) would otherwise "satisfy" the requirement and pip
  # would install nothing. The venv copy then shadows the system one.
  # --only-binary: never try to compile PyQt6 (needs a full Qt SDK).
  "$VENV_DIR/bin/python" -m pip install --quiet --ignore-installed --only-binary=:all: "PyQt6>=6.5.0" \
    || die "Could not download PyQt6 for this system." "$PYQT_SYSTEM_HINT — then re-run ./install.sh"
  QT_STATUS="$("$VENV_DIR/bin/python" -c "$QT_CHECK" 2>&1 || true)"
  if [ "${QT_STATUS#ok}" = "$QT_STATUS" ]; then
    MISSING_LIBS="$(qt_missing_libs)"
    if [ -n "${MISSING_LIBS// /}" ]; then
      die "Qt needs system libraries that are missing: $MISSING_LIBS" "$(missing_libs_hint $MISSING_LIBS) — then re-run ./install.sh"
    fi
    die "PyQt6 still not usable: $QT_STATUS"
  fi
  QT_FROM_PIP=1
fi
echo "==> $QT_STATUS"

# ---------------------------------------------------------------- runtime libs
has_lib() { ldconfig -p 2>/dev/null | grep -q "$1" || [ -n "$(find /usr/lib* /lib* -maxdepth 3 -name "$1*" -print -quit 2>/dev/null)" ]; }
SESSION="${XDG_SESSION_TYPE:-}"
echo "==> Checking desktop integration ($FAMILY, ${SESSION:-unknown session}, ${XDG_CURRENT_DESKTOP:-unknown desktop})"
# Qt's X11 plugin links a set of xcb/xkb/GL libraries that minimal installs may lack
# (libxcb-cursor is the usual one). Ask the dynamic loader which are really missing
# and name the exact packages, instead of guessing.
QT_XCB="$("$VENV_DIR/bin/python" -c 'import os; from PyQt6.QtCore import QLibraryInfo as L; print(os.path.join(L.path(L.LibraryPath.PluginsPath), "platforms", "libqxcb.so"))' 2>/dev/null || true)"
MISSING_LIBS=""
if [ -n "$QT_XCB" ] && [ -f "$QT_XCB" ] && command -v ldd >/dev/null 2>&1; then
  MISSING_LIBS="$(ldd "$QT_XCB" 2>/dev/null | awk '/not found/ {print $1}' | sort -u | tr '\n' ' ')"
fi
if [ -n "${MISSING_LIBS// /}" ]; then
  warn "Qt can't open windows yet — missing libraries: $MISSING_LIBS" "$(missing_libs_hint $MISSING_LIBS)"
fi
if ! has_lib libXtst.so.6; then
  warn "libXtst is missing: auto-paste on X11 won't work (copy still does)." \
       "$(pkg_hint libxtst6 libXtst libxtst libXtst6 libxtst libXtst)"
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
