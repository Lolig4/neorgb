#!/bin/sh
# Screenshot of one page of the app, against a fake service with a fixed state: no
# hardware, no running neorgbd needed, the user's own app and settings stay untouched.
#
#   tools/screenshot/shot.sh STATE PAGE OUT.png ['Button,Other button']
#
# STATE is a file in tools/screenshot/states/ (or any path), PAGE the page index
# (0 overview, 1 cooling, 2 lighting, 3 devices, 4 settings, 5 keyboard), and the last
# argument presses buttons by their text, one after the other (NEORGB_PRESS in main.cpp).
# Set NEORGB_LANG=en for English.  Builds the app first; only the changed parts compile.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
state=$1; page=$2; out=$3; press=${4:-}
[ -f "$state" ] || state="$here/states/$state.json"
case $out in /*) ;; *) out="$PWD/$out" ;; esac

cargo build -q --manifest-path "$root/Cargo.toml" -p neorgb-gui
tmp=$(mktemp -d)
trap 'kill "$fake" 2>/dev/null || true; rm -rf "$tmp"' EXIT
mkdir -m 700 "$tmp/run" "$tmp/config"
python3 -I "$here/fake-service.py" "$tmp/run/neorgb.sock" "$state" 2>"$tmp/calls.log" &
fake=$!
while [ ! -S "$tmp/run/neorgb.sock" ]; do sleep 0.1; done

if [ -n "$press" ]; then export NEORGB_PRESS="$press"; fi   # empty would press a button without text
# offscreen: no window shows up, and the app's own instance check sees another runtime dir
env XDG_RUNTIME_DIR="$tmp/run" XDG_CONFIG_HOME="$tmp/config" NEORGB_LANG="${NEORGB_LANG:-de}" \
    QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
    NEORGB_SCREENSHOT="$out" NEORGB_PAGE="$page" NEORGB_DELAY="${NEORGB_DELAY:-4000}" \
    timeout 30 "$root/target/debug/neorgb"
cat "$tmp/calls.log" >&2
[ -f "$out" ] && echo "$out"
