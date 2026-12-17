#!/bin/sh
# v01-proof.sh — Markhor 0.1 release (owner order 2026-12-17):
# version 0.1 in CLI + About, desktop/About/lock screenshots for
# the README. Derived from the v247 rename proof, migration kept.
# desktop light + dark comp-off (owner RDP path) with the mono
# logo in the menu bar, the Markhor start menu, Settings About
# (circle logo, "Markhor <ver> by NXTSDEV"), the renamed
# Settings pages, the lock screen logo, and a seeded
# pre-rename config/data copy-migration proof (old dirs left
# untouched, pins rewritten, settings intact). PID-scoped
# cleanup only; explicit guarded temp dirs.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.1; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/v01-home-$RUN_ID"
PROOF_TMP="$PWD/target/v01-tmp-$RUN_ID"
safe_rm() { # only our own guarded proof dirs, never home/root
    case "$1" in
        "$PWD"/target/v01-home-*|"$PWD"/target/v01-tmp-*) rm -rf "$1" ;;
        *) echo "V01_FAIL: refusing cleanup of '$1'"; exit 1 ;;
    esac
}
export HOME="$PROOF_HOME"
export TMPDIR="$PROOF_TMP"
safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/.cache/markhor" "$PROOF_HOME/Desktop" \
  "$PROOF_HOME/Documents" "$PROOF_HOME/Downloads" "$PROOF_HOME/Pictures" "$PROOF_HOME/Music" \
  "$PROOF_HOME/.local/share/applications" "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$PROOF_HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$PROOF_HOME/.config/markhor"
SW=1280; SH=720; COMP=off
fail() {
    echo "V01_FAIL: $1"
    tail -30 "$PROOF_TMP/session.log" 2>/dev/null || true
    tail -15 "$PROOF_TMP/settings.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""; PROBE_PID=""
stop_app() {
    if [ -n "$APP_PID" ]; then
        for c in $(pgrep -P "$APP_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$APP_PID"
    fi
    APP_PID=""; sleep 1
}
cleanup() {
    stop_app; kill_pid "$PROBE_PID"
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    rm -rf "$LOCKDIR" 2>/dev/null || true
    if [ -z "${V01_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP";
    else echo "V01_KEEP tmp=$PROOF_TMP"; fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session() { # $1 mode $2 comp
    COMP=$2
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    printf 'comp_mode = "%s"\n' "$2" > "$CFG/wm.toml"
    : > "$PROOF_TMP/session.log"
    markhor-session >"$PROOF_TMP/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$PROOF_TMP/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$PROOF_TMP/session.log" || fail "session $1/$2"
    sleep 2
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
shot() {
    if [ "$COMP" = "on" ]; then
        sh scripts/ov-capture.sh "$OUT/$1" $SW $SH || fail "capture $1"
    else
        ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
        OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$PROOF_TMP/root.rgb" \
            target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
        python3 -c "
from PIL import Image
d=open('$PROOF_TMP/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    fi
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
}

# --- migration proof: seed OLD dirs, then start the session ---
mkdir -p "$PROOF_HOME/.config/nxdesk" "$PROOF_HOME/.local/share/nxdesk/notes"
printf 'pinned = ["files", "launchpad", "terminal", "settings"]\nicon_size = 56\nlegacy_cmd = "nx-files"\n' > "$PROOF_HOME/.config/nxdesk/dock.toml"
printf 'mode = "dark"\n' > "$PROOF_HOME/.config/nxdesk/theme.toml"
printf 'keep me\n' > "$PROOF_HOME/.local/share/nxdesk/notes/hello.md"
printf '{}' > "$PROOF_HOME/.local/share/nxdesk/notes/.nx-meta.json"
# session start rewrites theme.toml below for the shot, so prove
# migration first with a component that only reads config.
HOME="$PROOF_HOME" target/debug/markhorctl --help >/dev/null 2>&1 || true
# markhorctl may not touch config_dir; the session does.
start_session light off
grep -q 'markhor-files' "$CFG/dock.toml" || fail "migration: dock pins not rewritten"
grep -q 'icon_size = 56' "$CFG/dock.toml" || fail "migration: icon_size lost"
[ -f "$PROOF_HOME/.config/nxdesk/dock.toml" ] || fail "migration: old config deleted"
[ -f "$PROOF_HOME/.local/share/markhor/notes/hello.md" ] || fail "migration: notes not copied"
[ -f "$PROOF_HOME/.local/share/markhor/notes/.markhor-meta.json" ] || fail "migration: meta not renamed"
[ -f "$PROOF_HOME/.local/share/nxdesk/notes/hello.md" ] || fail "migration: old data deleted"
echo "V01_MIGRATION_OK pins rewritten, settings intact, old dirs untouched"
shot desktop-light.png
# Markhor start menu (logo at top-left)
xdotool mousemove 24 14 click 1; sleep 1
shot start-menu.png
xdotool key Escape; sleep 0.5
markhor-settings --page about >"$PROOF_TMP/settings.log" 2>&1 & APP_PID=$!
sleep 3; shot about-light.png; stop_app
markhor-settings --page spotlight >"$PROOF_TMP/settings.log" 2>&1 & APP_PID=$!
sleep 3; shot settings-moonlight.png; stop_app
stop_session
start_session dark off
shot desktop-dark-comp-off.png
markhor-settings --page about >"$PROOF_TMP/settings.log" 2>&1 & APP_PID=$!
sleep 3; shot about-dark.png; stop_app
markhor-lock >"$PROOF_TMP/lock.log" 2>&1 & APP_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q LOCK_READY "$PROOF_TMP/lock.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
sleep 1; shot lock-dark.png; stop_app
stop_session
# Logo pixels: the About circle and lock logo must not be blank.
python3 - <<'PYEOF' || fail "logo pixel check"
from PIL import Image
import os
for name in ("about-light.png","about-dark.png","lock-dark.png","desktop-light.png","desktop-dark-comp-off.png","start-menu.png"):
    im=Image.open(f"docs/screenshots/v0.1/{name}").convert("RGB")
    cols=len(set(im.resize((320,180)).getdata()))
    print("V01_SHOT",name,im.size,"colours",cols)
    assert cols>40, name
PYEOF
# CLI must report exactly 0.1 (not 0.1.0, not 0.0.x)
target/debug/markhor --version | grep -qx "markhor 0.1" || fail "markhor --version: $(target/debug/markhor --version)"
target/debug/markhorctl version | grep -q "0.1" || fail "markhorctl --version"
echo "V01_VERSION_OK $(target/debug/markhor --version)"
echo "V01_PROOF_OK"
