#!/bin/sh
# Run a command in the build container, e.g.  packaging/dev/run.sh cargo build
# The cargo download cache lives in a podman volume.
set -eu
cd "$(dirname "$0")/../.."
podman image exists neorgb-dev || podman build -t neorgb-dev -f packaging/dev/Containerfile packaging/dev
exec podman run --rm --security-opt label=disable -v "$PWD:/src" -w /src \
    -v neorgb-cargo:/root/.cargo -e CARGO_TERM_COLOR=never neorgb-dev "$@"
