#!/bin/sh
# Build rex-annotate and link it into the Rex config directory.
#   ./install.sh           build bin/rex-annotate, link the Lua module and print the line to add to init.lua
#   ./install.sh --enable  also back up init.lua, add that line, check and reload the config
set -eu

REPO=$(cd "$(dirname "$0")" && pwd -P)
REQUIRE_LINE='require("rex-annotate").setup{}'

if [ -n "${REX_CONFIG:-}" ]; then
  INIT=$REX_CONFIG
else
  INIT=${XDG_CONFIG_HOME:-$HOME/.config}/rex/init.lua
fi
CONFIG_DIR=$(dirname "$INIT")
LINK=$CONFIG_DIR/rex-annotate
TARGET=$REPO/lua/rex-annotate

enable=0
for arg in "$@"; do
  case $arg in
    --enable) enable=1 ;;
    -h|--help) sed -n '2,4p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "install.sh: unknown option $arg" >&2; exit 2 ;;
  esac
done

find_rex() {
  if [ -n "${REX_ANNOTATE_REX:-}" ]; then echo "$REX_ANNOTATE_REX"; return; fi
  # Only a PATH entry spelled exactly "rex": on macOS "rex" also matches the app binary "Rex".
  old_ifs=$IFS; IFS=:
  for d in $PATH; do
    if [ -n "$d" ] && ls "$d" 2>/dev/null | grep -qx rex && [ -x "$d/rex" ]; then IFS=$old_ifs; echo "$d/rex"; return; fi
  done
  IFS=$old_ifs
  for root in /Applications "$HOME/Applications"; do
    p="$root/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex"
    if [ -x "$p" ]; then echo "$p"; return; fi
  done
}

if ! command -v cargo >/dev/null 2>&1; then
  echo "install.sh: cargo not found; building rex-annotate needs Rust 1.89 or later. Get it from https://rustup.rs, then run install.sh again" >&2
  exit 1
fi
# With bin/ on PATH, cargo doesn't warn that it isn't.
PATH="$REPO/bin:$PATH" cargo install --path "$REPO" --root "$REPO" --locked --no-track --force
mkdir -p "$CONFIG_DIR"

if [ -L "$LINK" ]; then
  current=$(readlink "$LINK")
  if [ "$current" != "$TARGET" ]; then
    echo "install.sh: $LINK already links to $current; remove it first" >&2
    exit 1
  fi
  echo "Already linked: $LINK -> $TARGET"
elif [ -e "$LINK" ]; then
  echo "install.sh: $LINK exists and is not a link; move it away first" >&2
  exit 1
else
  ln -s "$TARGET" "$LINK"
  echo "Linked $LINK -> $TARGET"
fi

if [ "$enable" -eq 0 ]; then
  echo
  echo "Add this line to $INIT:"
  echo
  echo "  $REQUIRE_LINE"
  echo
  echo "Then reload Rex's config (rex config reload), or run ./install.sh --enable to do both."
  exit 0
fi

if [ -f "$INIT" ] && grep -q 'require("rex-annotate")' "$INIT"; then
  echo "$INIT already requires rex-annotate"
else
  if [ -f "$INIT" ]; then
    backup="$INIT.bak-$(date +%Y%m%d-%H%M%S)"
    cp -p "$INIT" "$backup"
    echo "Backed up $INIT to $backup"
    # Start on a new line if the file doesn't end with one.
    [ -n "$(tail -c 1 "$INIT")" ] && printf '\n' >> "$INIT"
  fi
  printf '%s\n' "$REQUIRE_LINE" >> "$INIT"
  echo "Added to $INIT: $REQUIRE_LINE"
fi

REX=$(find_rex || true)
if [ -z "$REX" ]; then
  echo "rex CLI not found; reload the config from Rex yourself" >&2
  exit 0
fi
"$REX" --autostart=false config check "$INIT" | grep -E '^(path|bindings|actions|error|warning)' || true
"$REX" --autostart=false config reload
