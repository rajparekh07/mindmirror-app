#!/usr/bin/env bash
# Try the Linux downloads the way someone new would: install each on a clean Ubuntu, open it, type a
# note, quit, and take it out again. Needs Docker. It has no graphics card and no agent.
#
# Usage: scripts/try-linux.sh [dir]   (default: dist/, where scripts/release-linux.sh leaves them)
set -euo pipefail

if [[ "${1:-}" != --in-image ]]; then
  dir="$(realpath "${1:-dist}")"
  here="$(cd "$(dirname "$0")" && pwd)"
  # The oldest Ubuntu the app runs on, and a newer one.
  for try in "ubuntu:20.04 deb" "ubuntu:24.04 tar.gz"; do
    read -r image kind <<<"$try"
    echo "== $image, .$kind"
    docker run --rm --network host -e HTTPS_PROXY -e HTTP_PROXY -e NO_PROXY \
      -v "$dir:/files:ro" -v "$here/try-linux.sh:/try-linux.sh:ro" \
      "$image" bash /try-linux.sh --in-image "$kind"
  done
  echo "try-linux: ok"
  exit
fi

# ---- In the image, as root ----

file="/files/mindmirror-linux-x86_64.$2"
export DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
quietly() { "$@" >/tmp/out 2>&1 || { tail -30 /tmp/out >&2; exit 1; }; }
quietly apt-get update
quietly apt-get install -y --no-install-recommends xvfb openbox xdotool
useradd -m me
as_me() { runuser -u me -- env HOME=/home/me DISPLAY=:9 "$@"; }

if [[ "$2" == deb ]]; then
  quietly apt-get install -y "$file"
  app=/usr/bin/mindmirror
else
  # What assets/linux/README.txt says most desktops have.
  quietly apt-get install -y --no-install-recommends \
    libfontconfig1 libxkbcommon-x11-0 libwayland-client0 libvulkan1
  as_me tar -xzf "$file" -C /home/me
  as_me /home/me/mindmirror-linux-x86_64/install.sh
  app=/home/me/.local/bin/mindmirror
fi

Xvfb :9 -screen 0 1280x860x24 >/dev/null 2>&1 &
sleep 2
as_me openbox >/dev/null 2>&1 &
sleep 1
as_me "$app" >/tmp/app.log 2>&1 &
stop() { echo "try-linux: $*" >&2; cat /tmp/app.log >&2; exit 1; }

as_me timeout 30 xdotool search --sync --onlyvisible --name '^mindmirror$' >/dev/null ||
  stop "no window opened"
sleep 3
as_me xdotool key ctrl+n
sleep 1
as_me xdotool type --delay 60 "Hello from Linux"
sleep 3
as_me xdotool key ctrl+q
for _ in $(seq 20); do
  pgrep -x mindmirror >/dev/null || break
  sleep 0.5
done
pgrep -x mindmirror >/dev/null && stop "it didn't quit"
grep -rqx "Hello from Linux" /home/me/mindmirror --include='*.md' || stop "the note wasn't saved"

if [[ "$2" == deb ]]; then
  quietly apt-get remove -y mindmirror
else
  as_me /home/me/mindmirror-linux-x86_64/install.sh --remove
fi
[[ ! -e "$app" ]] || stop "it's still there after removing it"
grep -rqx "Hello from Linux" /home/me/mindmirror --include='*.md' || stop "removing it took the note"
echo "installed, opened, saved a note, quit and removed"
