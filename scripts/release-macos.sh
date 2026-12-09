#!/usr/bin/env bash
# Builds the Mac releases: Loomfox.app for Apple Silicon and for Intel, each zipped as
# target/dist/Loomfox-<version>-macos-<arch>.zip, and the command alone (the app's own signed and
# notarized copy) as target/dist/loomfox-cli-<version>-macos-<arch>.tar.gz for Homebrew's
# loomfox-cli formula. It writes target/dist/SHA256SUMS and uploads nothing; attach the files to
# a GitHub release yourself, then bump the tap (loomfoxAI/homebrew-tap, scripts/bump.py; its bump workflow does it hourly).
# Usage: scripts/release-macos.sh   (LOOMFOX_RELEASE_ARCHS="arm64" builds only one; the default is
# "arm64 x86_64". The Intel build is cross-compiled and needs
# `rustup target add x86_64-apple-darwin` for the pinned toolchain.)
#
# Signing: with a "Developer ID Application" identity in the keychain (or LOOMFOX_SIGN_IDENTITY),
# the app is signed with it, notarized by Apple through the notarytool keychain profile
# LOOMFOX_NOTARY_PROFILE (default loomfox-notary) and stapled, so it opens without a warning.
# Store the profile once with `xcrun notarytool store-credentials loomfox-notary ...`.
# Without an identity the app is ad-hoc signed, and people open it the first time through
# System Settings > Privacy & Security > Open Anyway.
#
# The release builds in its own target dir (target/dist-build) with the builder's home folder and
# this checkout's path remapped out of the binaries, and the bundle leaves out LoomfoxSourceDir.
# It refuses a tree with uncommitted changes to tracked files, since the build would be .dirty;
# LOOMFOX_RELEASE_ALLOW_DIRTY=1 builds anyway (for trying the script out).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

if [[ "$(uname -s)/$(uname -m)" != Darwin/arm64 ]]; then
  echo "Build the Mac releases on an Apple Silicon Mac." >&2
  exit 1
fi
if [[ -n "$(git status --porcelain --untracked-files=no)" && -z "${LOOMFOX_RELEASE_ALLOW_DIRTY:-}" ]]; then
  echo "Commit or stash your changes first: a release is built from a clean tree." >&2
  exit 1
fi

VERSION=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="loomfox-app"))')
DIST="$(pwd)/target/dist"
ARCHS="${LOOMFOX_RELEASE_ARCHS:-arm64 x86_64}"
mkdir -p "$DIST"

# The last matching remap wins, so the checkout (inside the home folder) comes after it.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=~ --remap-path-prefix=$(pwd)=loomfox"
export CARGO_TARGET_DIR="$(pwd)/target/dist-build"
export LOOMFOX_RELEASE=1
# Progress goes here, not to the card of a Loomfox running on this Mac.
export LOOMFOX_UPDATE_STATUS="$DIST/update.json"
if [[ -z "${LOOMFOX_SIGN_IDENTITY:-}" ]]; then
  LOOMFOX_SIGN_IDENTITY=$(security find-identity -v -p codesigning | sed -nE 's/.*"(Developer ID Application: [^"]+)".*/\1/p' | head -1)
fi
export LOOMFOX_SIGN_IDENTITY="${LOOMFOX_SIGN_IDENTITY:--}"
NOTARY_PROFILE="${LOOMFOX_NOTARY_PROFILE:-loomfox-notary}"
if [[ "$LOOMFOX_SIGN_IDENTITY" == "-" ]]; then
  echo "No Developer ID Application identity: the apps are ad-hoc signed and not notarized." >&2
else
  echo "Signing as $LOOMFOX_SIGN_IDENTITY; notarizing with the $NOTARY_PROFILE profile."
  xcrun notarytool history --keychain-profile "$NOTARY_PROFILE" >/dev/null \
    || { echo "No working notarytool profile $NOTARY_PROFILE (see the top of this script)." >&2; exit 1; }
fi

# Builds, signs, notarizes and zips one architecture: arm64 or x86_64.
release() {
  local arch="$1" triple out app zip
  case "$arch" in
    arm64) triple=aarch64-apple-darwin ;;
    x86_64) triple=x86_64-apple-darwin ;;
    *) echo "Unknown architecture $arch (arm64 or x86_64)." >&2; exit 1 ;;
  esac
  out="$DIST/$arch"
  app="$out/Loomfox.app"
  zip="$DIST/Loomfox-$VERSION-macos-$arch.zip"
  mkdir -p "$out"
  echo "== $arch ($triple)"
  LOOMFOX_BUNDLE_OUT="$out" LOOMFOX_CARGO_TARGET="$triple" scripts/bundle-macos.sh
  if [[ "$(lipo -archs "$app/Contents/MacOS/loomfox-app")" != "$arch" ]]; then
    echo "$app is built for $(lipo -archs "$app/Contents/MacOS/loomfox-app"), not $arch." >&2
    exit 1
  fi
  if grep -rlF "$HOME" "$app" >/dev/null; then
    echo "The bundle still names $HOME in:" >&2
    grep -rlF "$HOME" "$app" >&2
    exit 1
  fi
  rm -f "$zip"
  if [[ "$LOOMFOX_SIGN_IDENTITY" != "-" ]]; then
    # Apple checks a zip of the app; the ticket is then stapled to the app itself, so it opens
    # offline too, and the zip people download is made after that.
    local submit="$out/notarize.zip" result status id
    rm -f "$submit"
    ditto -c -k --keepParent "$app" "$submit"
    result=$(xcrun notarytool submit "$submit" --keychain-profile "$NOTARY_PROFILE" --wait --output-format json)
    rm -f "$submit"
    status=$(printf '%s' "$result" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("status",""))')
    if [[ "$status" != "Accepted" ]]; then
      id=$(printf '%s' "$result" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("id",""))')
      echo "Notarization of $arch: ${status:-no answer}." >&2
      [[ -n "$id" ]] && xcrun notarytool log "$id" --keychain-profile "$NOTARY_PROFILE" >&2
      exit 1
    fi
    xcrun stapler staple "$app"
    spctl --assess --type execute --verbose=2 "$app"
  fi
  ditto -c -k --keepParent "$app" "$zip"
  echo "Zipped $zip"
  # The command by itself: the same file as in the app, so Apple's ticket for the app covers it.
  local cli="$DIST/loomfox-cli-$VERSION-macos-$arch.tar.gz"
  COPYFILE_DISABLE=1 tar --uid 0 --gid 0 --uname root --gname wheel -czf "$cli" -C "$app/Contents/Resources/bin" loomfox
  echo "Packed $cli"
}

for arch in $ARCHS; do release "$arch"; done
echo
files=()
for arch in $ARCHS; do files+=("Loomfox-$VERSION-macos-$arch.zip" "loomfox-cli-$VERSION-macos-$arch.tar.gz"); done
(cd "$DIST" && shasum -a 256 "${files[@]}" > SHA256SUMS && cat SHA256SUMS && ls -lh "${files[@]}" | awk '{print "  " $5 "  " $9}')
