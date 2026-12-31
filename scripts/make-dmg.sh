#!/usr/bin/env bash
# Put mindmirror.app in a compressed disk image, beside a link to Applications.
# bundle-mac.sh and release-mac.sh use it. Usage: scripts/make-dmg.sh <mindmirror.app> <out.dmg>
set -euo pipefail

app="$1"
dmg="$2"
image="$(mktemp -d)"
trap 'rm -rf "$image"' EXIT
ditto "$app" "$image/mindmirror.app"
ln -s /Applications "$image/Applications"

# hdiutil works out the size of the volume itself, and is sometimes just short: "No space left on
# device". So give it plenty. Empty space takes no room in the compressed image.
mb=$(($(du -sm "$image" | cut -f1) * 2 + 50))
hdiutil create -volname mindmirror -srcfolder "$image" -size "${mb}m" -ov -format UDZO "$dmg"
