#!/usr/bin/env bash
# Build the download: mindmirror.app signed with a Developer ID, in a notarized mindmirror.dmg.
# Runs on a Mac that has the certificate, from a clean checkout. RELEASING.md has the other steps.
#
# Usage: APPLE_SIGN_IDENTITY=<Developer ID> NOTARY_PROFILE=<name> scripts/release-mac.sh [out-dir]
#   APPLE_SIGN_IDENTITY   the Developer ID Application certificate: its name or its SHA-1
#   NOTARY_PROFILE        the keychain profile made with `xcrun notarytool store-credentials`
#   MM_BUILD_VERSION      CFBundleVersion (default: 200 plus the number of commits)
set -euo pipefail

out="${1:-dist}"
: "${APPLE_SIGN_IDENTITY:?set it to your Developer ID Application certificate}"
: "${NOTARY_PROFILE:?set it to your notarytool keychain profile}"
export APPLE_SIGN_IDENTITY

fail() {
  echo "release-mac: $*" >&2
  exit 1
}
[[ "$(uname -s)" == Darwin ]] || fail "run this on macOS"
[[ "$out" == /* ]] || out="$PWD/$out" # from the folder you ran this in
cd "$(git rev-parse --show-toplevel)"
[[ -z "$(git status --porcelain)" ]] || fail "commit or stash your changes first"

# Earlier builds went up to about 140 and a build number must never go down, so this starts at 200.
export MM_BUILD_VERSION="${MM_BUILD_VERSION:-$((200 + $(git rev-list --count HEAD)))}"

# Keep this Mac's folder names out of the binary. Later mappings win, so the broadest comes first.
root="$PWD"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"
rust_flags=""
sep=$'\x1f' # what cargo splits these flags on
c_flags=""
for pair in "$HOME=/home" "$cargo_home=/cargo" "$rustup_home=/rustup" "$root=/mindmirror"; do
  rust_flags+="${rust_flags:+$sep}--remap-path-prefix=$pair"
  c_flags+="${c_flags:+ }$(printf '%q' "-ffile-prefix-map=$pair")"
done
# These forms take folder names with spaces in them.
unset RUSTFLAGS
export CARGO_ENCODED_RUSTFLAGS="$rust_flags"
export CC_SHELL_ESCAPED_FLAGS=1
export CFLAGS_aarch64_apple_darwin="$c_flags"
export CXXFLAGS_aarch64_apple_darwin="$c_flags"

scripts/bundle-mac.sh "$out"
app="$out/mindmirror.app"
dmg="$out/mindmirror.dmg"
rm -f "$out"/*.dmg "$out"/*.app.zip # made before notarization

codesign --verify --deep --strict "$app"
signature="$(codesign -dvv "$app" 2>&1)"
[[ "$signature" == *"Authority=Developer ID Application"* ]] ||
  fail "the app isn't signed with a Developer ID"
if grep -raqF "$HOME/" "$app"; then
  fail "the app has this Mac's home folder in it"
fi

work="$(mktemp -d)"
mount="$work/mount"
trap 'hdiutil detach "$mount" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

notarize() {
  xcrun notarytool submit "$1" --keychain-profile "$NOTARY_PROFILE" --wait | tee "$work/notary.log"
  grep -q 'status: Accepted' "$work/notary.log" || fail "Apple didn't accept $1"
}

# The app first, so it opens without a network once it's copied out of the disk image.
ditto -c -k --keepParent "$app" "$work/app.zip"
notarize "$work/app.zip"
xcrun stapler staple "$app"

mkdir "$work/image"
ditto "$app" "$work/image/mindmirror.app"
ln -s /Applications "$work/image/Applications"
hdiutil create -volname mindmirror -srcfolder "$work/image" -format UDZO "$dmg"
codesign --sign "$APPLE_SIGN_IDENTITY" --timestamp "$dmg"
notarize "$dmg"
xcrun stapler staple "$dmg"

# Check the download the way a new Mac will.
hdiutil verify "$dmg"
spctl -a -vv -t open --context context:primary-signature "$dmg"
mkdir "$mount"
hdiutil attach "$dmg" -nobrowse -readonly -mountpoint "$mount" >/dev/null
spctl -a -vv -t exec "$mount/mindmirror.app"
xcrun stapler validate "$mount/mindmirror.app"
diff -r "$app" "$mount/mindmirror.app"

shasum -a 256 "$dmg"
echo "release-mac: ok ($dmg, build $MM_BUILD_VERSION, commit $(git rev-parse HEAD))"
