#!/bin/sh
# One distro, end to end, inside a fresh container (run as root by CI):
#   1. Install minimal desktop test harness (Xvfb, dbus, fonts, python3 + libX11/libXtst for the test driver — NOT needed by ClipDeck 2.0!)
#   2. Run ./install.sh --no-autostart (with --bin $PREBUILT_BIN when staged by CI)
#   3. Drive the installed ClipDeck 2.0 binary on a real virtual X11 display with ci/distro/smoke.py
set -eu

SRC="${SRC:-/src}"
OUT="${OUT:-/out}"
RUN_AS="${RUN_AS:-user}"
PREBUILT_BIN="${PREBUILT_BIN:-}"
mkdir -p "$OUT"
LOG="$OUT/run.log"

say() { echo "==> $*" | tee -a "$LOG"; }

. /etc/os-release
say "Distro: ${PRETTY_NAME:-$ID} (ID=$ID ID_LIKE=${ID_LIKE:-}) · $(uname -m) · run as $RUN_AS"

# ----------------------------------------------------------------- 1. minimal test baseline
case " $ID ${ID_LIKE:-} " in
  *" debian "*|*" ubuntu "*)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends \
      python3 bash xvfb xauth dbus fonts-dejavu-core libx11-6 libxtst6 >/dev/null ;;
  *" suse "*|*" opensuse "*)
    zypper -n -q --gpg-auto-import-keys refresh
    XVFB_PKG=xorg-x11-server-Xvfb
    zypper -n -q search -x "$XVFB_PKG" >/dev/null 2>&1 || XVFB_PKG=""
    zypper -n -q install --no-recommends python3 bash $XVFB_PKG dbus-1 \
      dejavu-fonts libX11-6 libXtst6 ;;
  *" fedora "*|*" rhel "*|*" centos "*)
    if ! dnf -q list --available xorg-x11-server-Xvfb >/dev/null 2>&1; then
      dnf -y -q install epel-release >/dev/null 2>&1 || true
      dnf config-manager --set-enabled crb >/dev/null 2>&1 || true
    fi
    XVFB_PKG=xorg-x11-server-Xvfb
    dnf -q list --available "$XVFB_PKG" >/dev/null 2>&1 || dnf -q list --installed "$XVFB_PKG" >/dev/null 2>&1 || XVFB_PKG=""
    dnf -y -q install python3 bash $XVFB_PKG dbus-daemon dejavu-sans-fonts libX11 libXtst ;;
  *" arch "*)
    pacman -Syu --noconfirm --needed python bash xorg-server-xvfb dbus ttf-dejavu libx11 libxtst >/dev/null ;;
  *" alpine "*)
    apk add -q python3 bash xvfb dbus font-dejavu libx11 libxtst ;;
  *" void "*)
    xbps-install -Syu xbps >/dev/null 2>&1 || true
    xbps-install -Syu >/dev/null
    xbps-install -y python3 bash xorg-server-xvfb dbus dejavu-fonts-ttf libX11 libXtst >/dev/null ;;
  *)
    say "No baseline recipe for $ID"; exit 2 ;;
esac
say "Baseline installed (ZERO Qt / Mesa / OpenGL / GTK installed!)"

# ----------------------------------------------------------------- 2. test user
if [ "$RUN_AS" = root ]; then
  TUSER=root
  THOME=/root
else
  TUSER=tester
  THOME=/home/tester
  id tester >/dev/null 2>&1 || useradd -m -s /bin/bash tester 2>/dev/null || adduser -D -s /bin/bash tester
fi
TUID="$(id -u "$TUSER")"
RUNTIME="/run/user/$TUID"
mkdir -p "$RUNTIME" && chown "$TUSER" "$RUNTIME" && chmod 700 "$RUNTIME"

rm -rf "$THOME/clipdeck-src"
cp -R "$SRC" "$THOME/clipdeck-src"
rm -rf "$THOME/clipdeck-src/.git" "$THOME/clipdeck-src/target"
chown -R "$TUSER" "$THOME/clipdeck-src" "$OUT"

as_user() {
  python3 - "$TUSER" "$THOME" "$RUNTIME" "$@" <<'PY'
import os, pwd, sys
user, home, runtime, cmd = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
pw = pwd.getpwnam(user)
env = {
    "HOME": home, "USER": user, "LOGNAME": user, "SHELL": "/bin/bash",
    "PATH": f"{home}/.local/bin:{home}/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
    "LANG": "C.UTF-8", "XDG_RUNTIME_DIR": runtime,
}
for key in ("DISPLAY", "XDG_SESSION_TYPE", "SMOKE_OUT", "SMOKE_OUT_DIR", "PREBUILT_BIN"):
    if key in os.environ:
        env[key] = os.environ[key]
if pw.pw_uid != os.getuid():
    os.initgroups(user, pw.pw_gid)
    os.setgid(pw.pw_gid)
    os.setuid(pw.pw_uid)
os.chdir(home)
os.execvpe("bash", ["bash", "-c", cmd], env)
PY
}

# ----------------------------------------------------------------- 3. install.sh
BIN_FLAG=""
if [ -n "$PREBUILT_BIN" ] && [ -x "$PREBUILT_BIN" ]; then
  BIN_FLAG="--bin $PREBUILT_BIN"
fi
as_user "bash ~/clipdeck-src/install.sh --no-autostart $BIN_FLAG" 2>&1 | tee -a "$LOG"
say "Installed ClipDeck 2.0 cleanly"

# ----------------------------------------------------------------- 4. smoke test on X11
if ! command -v Xvfb >/dev/null 2>&1; then
  as_user "~/.local/bin/clipdeck --version && echo 'PASS binary executes (no Xvfb on this distro)'" > "$OUT/result.txt" 2>&1
  cat "$OUT/result.txt" | tee -a "$LOG"
  exit 0
fi

export DISPLAY=:99 XDG_SESSION_TYPE=x11 SMOKE_OUT="$OUT"
as_user "Xvfb :99 -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
  for i in \$(seq 1 50); do [ -e /tmp/.X11-unix/X99 ] && break; sleep 0.1; done
  DR=''; command -v dbus-run-session >/dev/null 2>&1 && DR='dbus-run-session --'
  \$DR python3 ~/clipdeck-src/ci/distro/smoke.py" 2>&1 | tee -a "$LOG"

if ! [ -f "$OUT/result.txt" ] || grep -q '^FAIL' "$OUT/result.txt"; then
  echo "---- ClipDeck log (last 60 lines) ----"
  tail -n 60 "$OUT/clipdeck.log" 2>/dev/null || true
  exit 1
fi
say "All ClipDeck 2.0 smoke checks passed"
