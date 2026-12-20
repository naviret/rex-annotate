#!/bin/sh
# Run the unit tests and the headless integration test in a throwaway Ubuntu container.
#   tests/integration/run-in-container.sh [IMAGE]
# Uses $CONTAINER_CLI (default docker; podman and nerdctl take the same arguments).
# The repo is copied in with tar, so nothing in the container writes back to it.
set -eu

REPO=$(cd "$(dirname "$0")/../.." && pwd -P)
IMAGE=${1:-ubuntu:24.04}
CLI=${CONTAINER_CLI:-docker}

# COPYFILE_DISABLE keeps macOS tar from adding AppleDouble files.
COPYFILE_DISABLE=1 tar -C "$REPO" --exclude .git --exclude __pycache__ --exclude .pytest_cache -cf - . |
"$CLI" run --rm -i --init "$IMAGE" sh -c '
  set -eu
  mkdir -p /work && tar -C /work -xf - 2>/dev/null
  cd /work
  start=$(date +%s)
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends ca-certificates curl python3 python3-pytest xvfb xclip lua5.4 >/dev/null
  curl -fsSL https://pkgs.superlogical.com/rex/install.sh | sh >/tmp/rex-install.log 2>&1 || { cat /tmp/rex-install.log; exit 1; }
  rex version | head -1
  echo "setup took $(( $(date +%s) - start )) s"
  echo "=== unit tests ==="
  python3 -m pytest -q -p no:cacheprovider
  echo "=== integration test ==="
  python3 tests/integration/headless.py
'
