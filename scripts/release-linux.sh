#!/usr/bin/env bash
# Build the Linux downloads for x86_64: mindmirror-linux-x86_64.deb for Debian, Ubuntu and what's
# based on them, and mindmirror-linux-x86_64.tar.gz for every other distribution. Needs Docker: the
# build runs in Debian 11, so the app starts on any distribution with glibc 2.31 (2020) or later.
#
# Usage: scripts/release-linux.sh [out-dir]   (default: dist/)
#   MM_LINUX_IMAGE   the image to build in (default: rust:bullseye, Debian 11 with Rust and gcc)
#   MM_LINUX_CACHE   a folder to keep the build in, for a quicker next one (default: none)
set -euo pipefail

# The oldest glibc the app has to start with, which is the build image's.
glibc=2.31
arch=x86_64
id=co.parekhs.mindmirror

fail() {
  echo "release-linux: $*" >&2
  exit 1
}

# ---- Outside the image: start the build in it ----

if [[ "${1:-}" != --in-image ]]; then
  out="${1:-dist}"
  [[ "$(uname -s)-$(uname -m)" == "Linux-$arch" ]] || fail "run this on Linux on $arch"
  [[ "$out" == /* ]] || out="$PWD/$out" # from the folder you ran this in
  cd "$(git rev-parse --show-toplevel)"
  [[ -z "$(git status --porcelain)" ]] || fail "commit or stash your changes first"
  mkdir -p "$out"
  cache=()
  if [[ -n "${MM_LINUX_CACHE:-}" ]]; then
    mkdir -p "$MM_LINUX_CACHE"
    cache=(-v "$(realpath "$MM_LINUX_CACHE"):/build")
  fi
  # The source is this commit's, read-only. Nothing else of this computer's is in the image. A
  # proxy that's set here is passed on.
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  git archive HEAD | tar -x -C "$work"
  docker run --rm --network host \
    -e HTTPS_PROXY -e HTTP_PROXY -e NO_PROXY \
    -e "SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)" \
    -e "OWNER=$(id -u):$(id -g)" \
    -v "$work:/mindmirror:ro" -v "$out:/out" ${cache[@]+"${cache[@]}"} \
    -w /mindmirror "${MM_LINUX_IMAGE:-rust:bullseye}" scripts/release-linux.sh --in-image
  (cd "$out" && sha256sum "mindmirror-linux-$arch".{deb,tar.gz})
  image="${MM_LINUX_IMAGE:-rust:bullseye}"
  built_in="$(docker image inspect --format '{{.Id}}' "$image" 2>/dev/null || echo unknown)"
  echo "release-linux: ok ($out, commit $(git rev-parse HEAD), built in $image $built_in)"
  exit
fi

# ---- In the image: build ----

export CARGO_TARGET_DIR=/build/target
# No folder names of the build in the app. Later mappings win, so the broadest comes first.
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"
rust_flags=""
c_flags=""
for pair in "/build=/build" "$cargo_home=/cargo" "$rustup_home=/rustup"; do
  rust_flags+="${rust_flags:+ }--remap-path-prefix=$pair"
  c_flags+="${c_flags:+ }-ffile-prefix-map=$pair"
done
export RUSTFLAGS="$rust_flags" CFLAGS="$c_flags" CXXFLAGS="$c_flags"
cargo build --release --locked -p mm-app

stage="$(mktemp -d)/mindmirror"
mkdir -p "$stage"/{bin,share/mindmirror,share/applications}
strip -o "$stage/bin/mindmirror" "$CARGO_TARGET_DIR/release/mm-app"
chmod 755 "$stage/bin/mindmirror"
install -m 644 crates/mm-app/assets/Licences.txt "$stage/share/mindmirror/Licences.txt"
install -m 644 "assets/linux/$id.desktop" "$stage/share/applications/$id.desktop"
for size in 16 32 128 256 512; do
  icons="$stage/share/icons/hicolor/${size}x$size/apps"
  mkdir -p "$icons"
  install -m 644 "assets/icon/mindmirror.iconset/icon_${size}x$size.png" "$icons/$id.png"
done

# ---- Check the app before packing it ----

app="$stage/bin/mindmirror"
needs="$(objdump -T "$app" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)"
[[ "$(printf 'GLIBC_%s\n%s\n' "$glibc" "$needs" | sort -V | tail -1)" == "GLIBC_$glibc" ]] ||
  fail "the app needs $needs, newer than glibc $glibc"
# Anything it links has to be on every distribution; the rest it looks for when it starts.
linked="$(objdump -p "$app" | awk '/NEEDED/ {print $2}' | sort | tr '\n' ' ')"
for lib in $linked; do
  case "$lib" in
    libc.so.6 | libm.so.6 | libdl.so.2 | libpthread.so.0 | librt.so.1 | libgcc_s.so.1 | ld-linux-x86-64.so.2) ;;
    *) fail "the app links $lib, which not every distribution has" ;;
  esac
done
# "/root/." and not "/root/", which is also in the name of the desktop's accessibility service.
if grep -aqE "/root/\\.|/home/[a-z]|$cargo_home/|$rustup_home/" "$app"; then
  fail "the app has a folder of the computer that built it in it"
fi

# ---- Pack ----

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
[[ -n "$version" ]] || fail "no version in Cargo.toml"
name="mindmirror-linux-$arch"
rm -f "/out/$name.deb" "/out/$name.tar.gz"

# The archive: a folder to run it from, with a script that adds it to the apps menu. The folder
# isn't called mindmirror, because the notes are in ~/mindmirror and people unpack things at home.
tree="$(mktemp -d)"
cp -a "$stage" "$tree/$name"
install -m 755 assets/linux/install.sh "$tree/$name/install.sh"
install -m 644 assets/linux/README.txt "$tree/$name/README.txt"
install -m 644 LICENSE "$tree/$name/LICENSE"
tar --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
  -C "$tree" -c "$name" | gzip -9n >"/out/$name.tar.gz"

# The package: the same files under /usr.
pkg="$(mktemp -d)"
mkdir -p "$pkg/DEBIAN" "$pkg/usr/share/doc/mindmirror"
cp -a "$stage/." "$pkg/usr/"
install -m 644 LICENSE "$pkg/usr/share/doc/mindmirror/copyright"
size="$(du -sk "$pkg/usr" | cut -f1)"
sed -e "s/@VERSION@/$version/" -e "s/@SIZE@/$size/" -e "s/@GLIBC@/$glibc/" \
  assets/linux/control >"$pkg/DEBIAN/control"
find "$pkg" -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group -Zxz --build "$pkg" "/out/$name.deb"

chown "$OWNER" "/out/$name.deb" "/out/$name.tar.gz"
