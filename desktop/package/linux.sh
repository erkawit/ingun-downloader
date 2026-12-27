#!/bin/sh
# Packs a built binary for Linux: linux.sh <binary> <output folder>
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
out=$2
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

deb=$stage/deb
install -Dm755 "$1" "$deb/usr/bin/ingun-downloader"
install -Dm644 "$root/desktop/package/ingun-downloader.desktop" "$deb/usr/share/applications/ingun-downloader.desktop"
install -Dm644 "$root/assets/icon-256.png" "$deb/usr/share/icons/hicolor/256x256/apps/ingun-downloader.png"
mkdir -p "$deb/DEBIAN"
cat > "$deb/DEBIAN/control" <<END
Package: ingun-downloader
Version: $version
Section: net
Priority: optional
Architecture: amd64
Depends: libwebkit2gtk-4.1-0, libgtk-3-0t64 | libgtk-3-0, libc6 (>= 2.35)
Recommends: xdg-utils
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Maintainer: IngUn Soft Tech <erkawit@users.noreply.github.com>
Homepage: https://github.com/erkawit/ingun-downloader
Description: Downloads files and videos quickly
 Loads files over several connections, goes on after a break, finds the
 videos in web pages and takes over downloads from IngUn Browser.
END
dpkg-deb --root-owner-group -Zxz --build "$deb" "$out/IngUn-Downloader-Linux-x64.deb"

folder=$stage/ingun-downloader
mkdir "$folder"
install -m755 "$1" "$folder/ingun-downloader"
install -m755 "$root/desktop/package/install.sh" "$folder/install.sh"
cp "$root/desktop/package/ingun-downloader.desktop" "$folder/"
cp "$root/assets/icon-256.png" "$folder/ingun-downloader.png"
tar -C "$stage" --owner=0 --group=0 -czf "$out/IngUn-Downloader-Linux-x64.tar.gz" ingun-downloader
ls -l "$out"
