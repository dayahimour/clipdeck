#!/bin/sh
# One distro, end to end, inside a fresh container (run as root by the CI job):
#
#   1. install a minimal "desktop baseline" — what any graphical install already has
#      (Python, an X server, fonts, GL) and nothing ClipDeck-specific;
#   2. run ./install.sh as a normal user (or as root with RUN_AS=root, e.g. Kali);
#   3. when the installer tells the user to install packages, do exactly that and run
#      it again — so the installer's own instructions are tested too;
#   4. run ci/distro/smoke.py against the installed app on a virtual X11 display.
#
# Usage: sh ci/distro/run.sh   (env: RUN_AS=user|root, OUT=/out, SRC=/src)
set -eu

SRC="${SRC:-/src}"
OUT="${OUT:-/out}"
RUN_AS="${RUN_AS:-user}"
mkdir -p "$OUT"
LOG="$OUT/run.log"
: > "$OUT/user-installed-packages.txt"

say() { echo "==> $*" | tee -a "$LOG"; }

. /etc/os-release
say "Distro: ${PRETTY_NAME:-$ID} (ID=$ID ID_LIKE=${ID_LIKE:-}) · $(uname -m) · run as $RUN_AS"

# ----------------------------------------------------------------- 1. desktop baseline
case " $ID ${ID_LIKE:-} " in
  *" debian "*|*" ubuntu "*)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends \
      python3 bash curl ca-certificates xvfb xauth dbus fonts-dejavu-core \
      libgl1 libegl1 libxtst6 libfontconfig1 >/dev/null
    PKG_INSTALL="apt-get install -y -qq --no-install-recommends" ;;
  *" suse "*|*" opensuse "*)
    zypper -n -q refresh
    zypper -n -q install --no-recommends python3 bash curl xvfb-run xorg-x11-server-Xvfb dbus-1 \
      dejavu-fonts Mesa-libGL1 Mesa-libEGL1 libXtst6 fontconfig findutils gzip tar
    PKG_INSTALL="zypper -n -q install --no-recommends" ;;
  *" fedora "*|*" rhel "*|*" centos "*)
    # (no "curl": RHEL-family images ship curl-minimal, which provides it and conflicts)
    # RHEL 10 dropped the X server (its desktop is GNOME on Wayland only); for this
    # X11 smoke test, take Xvfb from EPEL when the base repos no longer have it.
    if ! dnf -q list --available xorg-x11-server-Xvfb >/dev/null 2>&1; then
      say "No Xvfb in the base repos (RHEL 10+: Wayland-only desktop); trying EPEL"
      dnf -y -q install epel-release >/dev/null 2>&1 || true
      dnf config-manager --set-enabled crb >/dev/null 2>&1 || true
    fi
    XVFB_PKG=xorg-x11-server-Xvfb
    dnf -q list --available "$XVFB_PKG" >/dev/null 2>&1 || dnf -q list --installed "$XVFB_PKG" >/dev/null 2>&1 \
      || { say "No Xvfb anywhere (RHEL 10+ is Wayland-only): install + start check only"; XVFB_PKG=""; }
    dnf -y -q install python3 bash $XVFB_PKG dbus-daemon dejavu-sans-fonts \
      mesa-libGL mesa-libEGL libXtst fontconfig findutils which tar gzip
    PKG_INSTALL="dnf -y -q install" ;;
  *" arch "*)
    pacman -Syu --noconfirm --needed python bash curl xorg-server-xvfb dbus ttf-dejavu \
      mesa libxtst fontconfig findutils >/dev/null
    PKG_INSTALL="pacman -S --noconfirm --needed" ;;
  *" alpine "*)
    apk add -q python3 bash curl xvfb dbus font-dejavu mesa-gl mesa-egl libxtst fontconfig findutils
    PKG_INSTALL="apk add -q" ;;
  *" void "*)
    xbps-install -Syu xbps >/dev/null 2>&1 || true
    xbps-install -Syu >/dev/null
    xbps-install -y python3 bash curl xorg-server-xvfb dbus dejavu-fonts-ttf mesa libXtst fontconfig findutils >/dev/null
    PKG_INSTALL="xbps-install -y" ;;
  *)
    say "No baseline recipe for $ID"; exit 2 ;;
esac
say "Baseline installed"

# ----------------------------------------------------------------- the user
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
rm -rf "$THOME/clipdeck-src/.git"
chown -R "$TUSER" "$THOME/clipdeck-src" "$OUT"

# Run a command as the test user with a login-like environment (no su/sudo needed:
# not every minimal image ships them, but Python is in the baseline).
as_user() {
  python3 - "$TUSER" "$THOME" "$RUNTIME" "$@" <<'PY'
import os, pwd, sys
user, home, runtime, cmd = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
pw = pwd.getpwnam(user)
env = {
    "HOME": home, "USER": user, "LOGNAME": user, "SHELL": "/bin/bash",
    "PATH": f"{home}/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
    "LANG": "C.UTF-8", "XDG_RUNTIME_DIR": runtime,
}
for key in ("DISPLAY", "XDG_SESSION_TYPE", "SMOKE_OUT", "SMOKE_OUT_DIR"):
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

# ----------------------------------------------------------------- 2+3. installer, following its hints
export SMOKE_OUT_DIR="$OUT"
APPLIED="$OUT/.applied-hints"
: > "$APPLIED"
round=1
installed=0
while [ "$round" -le 4 ]; do
  say "install.sh, round $round"
  set +e
  as_user "bash ~/clipdeck-src/install.sh --no-autostart" > "$OUT/install-round$round.log" 2>&1
  code=$?
  set -e
  echo "---- install.sh output (exit $code) ----"
  cat "$OUT/install-round$round.log" | tee -a "$LOG"
  echo "----"
  # Every "sudo <package manager> …" line the installer printed for the user.
  grep -oE 'sudo (apt|dnf|zypper|pacman|apk|xbps-install) [^—]*' "$OUT/install-round$round.log" \
    | sed 's/[[:space:]]*$//' | sort -u > "$OUT/.hints" || true
  new=0
  while IFS= read -r hint; do
    [ -n "$hint" ] || continue
    grep -qxF "$hint" "$APPLIED" && continue
    echo "$hint" >> "$APPLIED"
    new=1
    pkgs="$(echo "$hint" | sed -E 's/^sudo (apt install|dnf install|zypper install|pacman -S --needed|apk add|xbps-install) //')"
    say "Installer asked the user for: $pkgs"
    echo "$hint" >> "$OUT/user-installed-packages.txt"
    sh -c "$PKG_INSTALL $pkgs" >> "$LOG" 2>&1 || say "  (that command failed: the hint is wrong for this distro)"
  done < "$OUT/.hints"
  if [ "$code" -eq 0 ] && [ "$new" -eq 0 ]; then
    installed=1
    break
  fi
  round=$((round + 1))
done
if [ "$installed" -ne 1 ]; then
  say "FAILED: install.sh did not succeed by following its own instructions"
  exit 1
fi
say "Installed (user had to install: $(wc -l < "$OUT/user-installed-packages.txt") command(s))"

# ----------------------------------------------------------------- 4. smoke test on X11
if ! command -v Xvfb >/dev/null 2>&1; then
  # No X server on this distro at all: prove the installed app starts, answers over
  # IPC and quits cleanly (offscreen), and say plainly what was not tested.
  as_user "QT_QPA_PLATFORM=offscreen ~/.local/bin/clipdeck --background > \$SMOKE_OUT_DIR/clipdeck.log 2>&1 &
    ok=0; for i in \$(seq 1 60); do ~/.local/bin/clipdeck --status 2>/dev/null | grep -q state=active && { ok=1; break; }; sleep 0.5; done
    if [ \$ok = 1 ]; then echo 'PASS installed app starts and answers --status (offscreen)'; else echo 'FAIL installed app did not start'; fi
    ~/.local/bin/clipdeck --quit >/dev/null 2>&1; sleep 2
    if grep -q Traceback \$SMOKE_OUT_DIR/clipdeck.log; then echo 'FAIL Python traceback in the app log'; else echo 'PASS no Python traceback in the app log'; fi
    echo 'NOTE no X server on this distro (Wayland-only): clipboard capture and window checks need the Wayland test'" \
    > "$OUT/result.txt" 2>&1 || true
  cat "$OUT/result.txt" | tee -a "$LOG"
  grep -q '^FAIL' "$OUT/result.txt" && exit 1
  say "Install + start checks passed (no X11 on this distro)"
  exit 0
fi
export DISPLAY=:99 XDG_SESSION_TYPE=x11 SMOKE_OUT="$OUT"
as_user "Xvfb :99 -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
  for i in \$(seq 1 50); do [ -e /tmp/.X11-unix/X99 ] && break; sleep 0.1; done
  DR=''; command -v dbus-run-session >/dev/null 2>&1 && DR='dbus-run-session --'
  \$DR ~/.local/share/clipdeck/venv/bin/python ~/clipdeck-src/ci/distro/smoke.py" 2>&1 | tee -a "$LOG"
if ! [ -f "$OUT/result.txt" ] || grep -q '^FAIL' "$OUT/result.txt"; then
  echo "---- ClipDeck log (last 60 lines) ----"
  tail -n 60 "$OUT/clipdeck.log" 2>/dev/null || true
  exit 1
fi
say "All smoke checks passed"
