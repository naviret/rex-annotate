#!/bin/sh
# Build the plugin and run its pytest tests and the headless integration test in a throwaway Ubuntu container.
#   tests/integration/headless/run-in-container.sh [IMAGE]
# Uses $CONTAINER_CLI (default docker; podman and nerdctl take the same arguments).
# The repo is copied in with tar, so nothing in the container writes back to it.
# Rust is the oldest version Cargo.toml allows.
set -eu

REPO=$(cd "$(dirname "$0")/../../.." && pwd -P)
IMAGE=${1:-ubuntu:24.04}
CLI=${CONTAINER_CLI:-docker}

# COPYFILE_DISABLE keeps macOS tar from adding AppleDouble files.
COPYFILE_DISABLE=1 tar -C "$REPO" --exclude .git --exclude __pycache__ --exclude .pytest_cache \
  --exclude ./target --exclude ./bin --exclude ./.venv -cf - . |
"$CLI" run --rm -i --init "$IMAGE" sh -c '
  set -eu
  mkdir -p /work && tar -C /work -xf - 2>/dev/null
  cd /work
  start=$(date +%s)
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends ca-certificates curl python3 python3-pytest xvfb xclip lua5.4 \
    cargo-1.89 rustc-1.89 >/dev/null
  curl -fsSL https://pkgs.superlogical.com/rex/install.sh | sh >/tmp/rex-install.log 2>&1 || { cat /tmp/rex-install.log; exit 1; }
  rex version | head -1
  echo "setup took $(( $(date +%s) - start )) s"
  echo "=== build ==="
  start=$(date +%s)
  PATH=/usr/lib/rust-1.89/bin:$PATH REX_CONFIG=/tmp/rex/init.lua ./install.sh
  echo "build took $(( $(date +%s) - start )) s"
  echo "=== pytest ==="
  REX_ANNOTATE_RUST_BIN=/work/bin/rex-annotate python3 -m pytest -q -p no:cacheprovider
  echo "=== headless test ==="
  python3 tests/integration/headless/run.py
'
