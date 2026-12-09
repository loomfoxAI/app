#!/usr/bin/env bash
# Builds the Mac release: Loomfox.app zipped as target/dist/Loomfox-<version>-macos-arm64.zip,
# and prints its sha256. It uploads nothing; attach the zip to a GitHub release yourself.
# Usage: scripts/release-macos.sh
#
# The app is ad-hoc signed, not notarized, so people open it the first time with right-click >
# Open (or System Settings > Privacy & Security > Open Anyway).
#
# The release builds in its own target dir (target/dist-build) with the builder's home folder and
# this checkout's path remapped out of the binaries, and the bundle leaves out LoomfoxSourceDir.
# It refuses a tree with uncommitted changes to tracked files, since the build would be .dirty;
# LOOMFOX_RELEASE_ALLOW_DIRTY=1 builds anyway (for trying the script out).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

if [[ "$(uname -s)/$(uname -m)" != Darwin/arm64 ]]; then
  echo "Build the macos-arm64 release on an Apple Silicon Mac." >&2
  exit 1
fi
if [[ -n "$(git status --porcelain --untracked-files=no)" && -z "${LOOMFOX_RELEASE_ALLOW_DIRTY:-}" ]]; then
  echo "Commit or stash your changes first: a release is built from a clean tree." >&2
  exit 1
fi

VERSION=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="loomfox-app"))')
DIST="$(pwd)/target/dist"
ZIP="$DIST/Loomfox-$VERSION-macos-arm64.zip"
mkdir -p "$DIST"

# The last matching remap wins, so the checkout (inside the home folder) comes after it.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=~ --remap-path-prefix=$(pwd)=loomfox"
export CARGO_TARGET_DIR="$(pwd)/target/dist-build"
export LOOMFOX_RELEASE=1
# Progress goes here, not to the card of a Loomfox running on this Mac.
export LOOMFOX_UPDATE_STATUS="$DIST/update.json"
export LOOMFOX_BUNDLE_OUT="$DIST"
scripts/bundle-macos.sh

APP="$DIST/Loomfox.app"
if grep -rlF "$HOME" "$APP" >/dev/null; then
  echo "The bundle still names $HOME in:" >&2
  grep -rlF "$HOME" "$APP" >&2
  exit 1
fi

rm -f "$ZIP"
ditto -c -k --keepParent "$APP" "$ZIP"
echo "Zipped $ZIP"
shasum -a 256 "$ZIP"
