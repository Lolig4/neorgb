#!/bin/sh
# Build coolercontrold (vendor/coolercontrol) without the Vue web UI and copy the
# binary to target/cooling/coolercontrold.
#
# The daemon embeds the UI with include_dir!("resources/app") and its build.rs aborts a
# release build when resources/app/index.html is missing. We do not want the UI, so this
# drops a one-line placeholder index.html into that directory. The directory is
# git-ignored by the submodule (".gitignore" is "*"), so the submodule stays clean, and the
# placeholder is removed again afterwards. The submodule is not otherwise touched.
#
# Run it inside the dev container (cargo is not installed on the host):
#   packaging/dev/run.sh packaging/build-cooling.sh
#
# The binary is only built here, never run. Do not start it on a machine whose fans
# you do not want it to control.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SRC="$ROOT/vendor/coolercontrol/coolercontrold"
APP="$SRC/resources/app"
OUT="$ROOT/target/cooling"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target/cooling-build}"

[ -f "$SRC/Cargo.toml" ] || { echo "submodule vendor/coolercontrol is not checked out" >&2; exit 1; }

made_placeholder=0
if [ ! -e "$APP/index.html" ]; then
    printf '%s\n' '<!doctype html><title>NeoRGB cooling daemon</title><p>Web UI not built.</p>' > "$APP/index.html"
    made_placeholder=1
fi
cleanup() { [ "$made_placeholder" = 1 ] && rm -f "$APP/index.html"; return 0; }
trap cleanup EXIT

# --locked: use the submodule's own Cargo.lock. Same command as `make build` minus sync-app.
(cd "$SRC" && cargo build --locked --release -p coolercontrold)

mkdir -p "$OUT"
install -m755 "$CARGO_TARGET_DIR/release/coolercontrold" "$OUT/coolercontrold"
echo "built $OUT/coolercontrold"
