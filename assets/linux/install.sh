#!/bin/sh
# Adds mindmirror to your apps menu, for you only. Nothing outside your home folder changes, and
# you don't need to be an administrator.
#
#   ./install.sh            install it, or update it
#   ./install.sh --remove   remove it (your notes and settings stay)
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
bin="$HOME/.local/bin"
app="$data/mindmirror/app"
id=co.parekhs.mindmirror

# Tells the desktop to look at the icons again. A cache is only brought up to date, never made: the
# desktop would trust a new one over icons that other apps add later.
refresh() {
  icons="$data/icons/hicolor"
  [ -d "$icons" ] || return 0
  touch "$icons"
  if [ -e "$icons/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -f -t "$icons" 2>/dev/null || true
  fi
}

remove() {
  rm -rf "$app"
  rmdir "$data/mindmirror" 2>/dev/null || true
  rm -f "$data/applications/$id.desktop"
  rm -f "$data"/icons/hicolor/*/apps/"$id.png"
  if [ -L "$bin/mindmirror" ] && [ "$(readlink "$bin/mindmirror")" = "$app/bin/mindmirror" ]; then
    rm -f "$bin/mindmirror"
  fi
}

case "${1:-}" in
  "") ;;
  --remove)
    remove
    refresh
    echo "mindmirror is removed. Your notes and settings are still there."
    exit
    ;;
  *)
    echo "usage: ./install.sh [--remove]" >&2
    exit 2
    ;;
esac

if [ -e "$bin/mindmirror" ] && [ ! -L "$bin/mindmirror" ]; then
  echo "$bin/mindmirror is there already and isn't mindmirror's link, so nothing was installed." >&2
  exit 1
fi

# The new copy goes in beside the old one and takes its place, so a copy that fails part way
# leaves the old one as it was.
mkdir -p "$data/mindmirror" "$data/applications" "$bin"
new="$data/mindmirror/app.new"
rm -rf "$new"
mkdir "$new"
cp -R "$here/bin" "$here/share" "$here/LICENSE" "$new/"
rm -rf "$app"
mv "$new" "$app"
ln -sfn "$app/bin/mindmirror" "$bin/mindmirror"

# The menu entry names the program in full: ~/.local/bin isn't on every desktop's PATH. Characters
# that mean something in a menu entry are escaped, in case the home folder's name has one.
run="$(printf '%s' "$app/bin/mindmirror" | sed 's/[\\"`$]/\\&/g; s/\\/\\\\/g; s/%/%%/g')"
{
  grep -v '^Exec=' "$app/share/applications/$id.desktop"
  printf 'Exec="%s"\n' "$run"
} >"$data/applications/$id.desktop"
for icon in "$app"/share/icons/hicolor/*/apps/"$id.png"; do
  size="$(basename "$(dirname "$(dirname "$icon")")")"
  mkdir -p "$data/icons/hicolor/$size/apps"
  cp "$icon" "$data/icons/hicolor/$size/apps/$id.png"
done
refresh
echo "mindmirror is in your apps menu. To remove it, run this again with --remove."
