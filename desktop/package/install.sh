#!/bin/sh
# Installs IngUn Downloader for this user, without administrator rights. "./install.sh remove" takes it away again.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin=$HOME/.local/bin/ingun-downloader
entry=$HOME/.local/share/applications/ingun-downloader.desktop
icon=$HOME/.local/share/icons/hicolor/256x256/apps/ingun-downloader.png
if [ "${1:-}" = remove ]; then
  rm -f "$bin" "$entry" "$icon"
  echo "IngUn Downloader was removed. Your downloads and settings are still there."
  exit
fi
mkdir -p "$(dirname "$bin")" "$(dirname "$entry")" "$(dirname "$icon")"
# A running program cannot be written to, but another one can take its place.
cp "$here/ingun-downloader" "$bin.new"
chmod 755 "$bin.new"
mv "$bin.new" "$bin"
sed "s|^Exec=ingun-downloader|Exec=\"$bin\"|" "$here/ingun-downloader.desktop" > "$entry"
cp "$here/ingun-downloader.png" "$icon"
if command -v ldd > /dev/null && ldd "$bin" | grep -q "not found"; then
  echo "Some libraries are missing. Install WebKitGTK 4.1, for example the package webkit2gtk4.1 or webkit2gtk-4.1:"
  ldd "$bin" | grep "not found"
fi
echo "IngUn Downloader is in your list of apps now."
