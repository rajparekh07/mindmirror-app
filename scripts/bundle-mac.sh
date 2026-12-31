#!/usr/bin/env bash
# Build mindmirror.app for Apple silicon and package it as a .dmg and a zipped .app.
# Runs on a Mac (CI's macOS job, or your own): needs Xcode's command line tools and the rune CLI.
#
# Usage: scripts/bundle-mac.sh [out-dir]   (default: dist/)
#   MM_BUILD_VERSION   CFBundleVersion (CI passes the run number; default 1)
#   MM_TRY_UPDATES=1   a test build that updates from this Mac, not from GitHub (RELEASING.md)
#
# The app is signed ad hoc unless APPLE_SIGN_IDENTITY names a Developer ID, so macOS asks before the
# first open. scripts/release-mac.sh makes the signed and notarized download.
set -euo pipefail

out="${1:-dist}"
build_version="${MM_BUILD_VERSION:-1}"
target=aarch64-apple-darwin

if [[ "$(uname -s)" != Darwin ]]; then
  echo "bundle-mac: run this on macOS (it needs iconutil, codesign and hdiutil)" >&2
  exit 1
fi

# The app icon: macOS wants an .icns, so build one from the PNGs scripts/make-icon.py drew.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
iconutil -c icns assets/icon/mindmirror.iconset -o "$work/mindmirror.icns"

rm -rf "$out"
mkdir -p "$out"

# The licences of everything in the app, which its Licences menu item opens.
licences=crates/mm-app/assets/Licences.txt

# Release build of mm-app, wrapped as mindmirror.app with Info.plist, the icon and an ad hoc
# signature. No --sign-identity: on a Mac, rune bundle signs ad hoc by default.
rune bundle ${MM_TRY_UPDATES:+--features try-updates} \
  --package mm-app \
  --bin mm-app \
  --target "$target" \
  --name mindmirror \
  --id co.parekhs.mindmirror \
  --build-version "$build_version" \
  --icon "$work/mindmirror.icns" \
  --resource "$licences" \
  --category public.app-category.productivity \
  --min-macos 13.0 \
  --format app,app-zip \
  --out-dir "$out"

app="$out/mindmirror.app"
plist="$app/Contents/Info.plist"

# Check what we made before anyone downloads it.
plutil -lint "$plist"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$plist")" = co.parekhs.mindmirror
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$plist")" = mm-app
test -s "$app/Contents/Resources/mindmirror.icns"
cmp "$licences" "$app/Contents/Resources/Licences.txt"
lipo -archs "$app/Contents/MacOS/mm-app" | grep -qw arm64
codesign --verify --strict --verbose=2 "$app"

# rune bundle names the zip after the binary (mm-app-macos-aarch64.app.zip); use the app's name.
mv "$out/mm-app-macos-aarch64.app.zip" "$out/mindmirror-macos-arm64.app.zip"
scripts/make-dmg.sh "$app" "$out/mindmirror-macos-arm64.dmg"
hdiutil verify "$out/mindmirror-macos-arm64.dmg"

ls -la "$out"
echo "bundle-mac: ok ($out)"
