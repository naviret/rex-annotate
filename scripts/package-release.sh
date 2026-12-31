#!/bin/sh
# Build rex-annotate for one Rust target and pack it for a release: dist/rex-annotate-OS-ARCH.tar.gz.
#   scripts/package-release.sh TARGET
# TARGET is one of the four below. Its standard library has to be installed: rustup target add TARGET
# Needs cargo-about, which `mise run package TARGET` brings along.
set -eu
umask 022

REPO=$(cd "$(dirname "$0")/.." && pwd -P)
TARGET=${1:-}
case $TARGET in
  aarch64-apple-darwin) platform=darwin-arm64 ;;
  x86_64-apple-darwin) platform=darwin-amd64 ;;
  aarch64-unknown-linux-musl) platform=linux-arm64 ;;
  x86_64-unknown-linux-musl) platform=linux-amd64 ;;
  *) sed -n '2,5p' "$0" | sed 's/^# //' >&2; exit 2 ;;
esac

fail() { echo "package-release.sh: $*" >&2; exit 1; }

cd "$REPO"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
top=$work/rex-annotate
mkdir -p "$top/bin" "$top/lua/rex-annotate" "$top/licenses" dist

# === Build ===
sysroot=$(rustc --print sysroot)
cargo_home=${CARGO_HOME:-$HOME/.cargo}
# When a Rust program panics (crashes), its message names the source file. These flags keep this
# machine's folder names out of that.
sep=$(printf '\037')
flags="--remap-path-prefix=$REPO=.$sep--remap-path-prefix=$cargo_home=/cargo"
flags="$flags$sep--remap-path-prefix=$sysroot/lib/rustlib/src/rust=/rust"
case $platform in
  # The oldest macOS that the Rex app runs on.
  darwin-*) export MACOSX_DEPLOYMENT_TARGET=15.0 ;;
  linux-*) flags="$flags$sep-Ctarget-feature=+crt-static" ;;
esac
# cargo passes the flags on to rustc, the compiler.
CARGO_ENCODED_RUSTFLAGS=$flags cargo build --release --locked --target "$TARGET" --target-dir target
program=target/$TARGET/release/rex-annotate

# A static program has everything inside: it must not need a library from the user's Linux.
case $platform in linux-*)
  readelf -ld "$program" > "$work/elf"
  if grep -E 'INTERP|NEEDED' "$work/elf" >&2; then fail "the program is not static"; fi ;;
esac

# === Files ===
install -m 755 "$program" "$top/bin/"
install -m 644 lua/rex-annotate/init.lua "$top/lua/rex-annotate/"
install -m 644 README.md LICENSE "$top/"

# === Licenses of what is compiled in ===
install -m 644 "$sysroot/share/doc/rust/COPYRIGHT-library.html" "$top/licenses/rust-standard-library.html"
licenses=$top/licenses/licenses.txt
# cargo about reads every crate in Cargo.lock, also those for other platforms, and then stays offline.
cargo fetch --locked
cargo about generate --frozen --fail --target "$TARGET" --output-file "$licenses" about.hbs
# For a crate without a license text, cargo about uses a general one. about.hbs marks those.
if grep ': NO LICENSE TEXT$' "$licenses" >&2; then fail "found no license text for the crates above"; fi

# === Archive ===
# LC_ALL=C: search the raw bytes, because the program isn't text.
if LC_ALL=C grep -raoF -e "$HOME/" -e "$REPO/" -e "$cargo_home/" -e "$sysroot/" "$top" >&2; then
  fail "the files above name folders of this machine"
fi
# The same files give the same archive: sorted names, one owner and one time.
find "$top" -exec env TZ=UTC touch -t 202601010000 {} +
archive=dist/rex-annotate-$platform.tar.gz
(cd "$work" && find rex-annotate | LC_ALL=C sort > names)
# COPYFILE_DISABLE keeps macOS tar from adding hidden ._ files.
COPYFILE_DISABLE=1 tar -C "$work" --format ustar --no-recursion --owner=0 --group=0 --numeric-owner \
  -cf "$work/archive.tar" -T "$work/names"
gzip -9nc "$work/archive.tar" > "$archive"
echo "$archive"
