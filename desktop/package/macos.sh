#!/bin/sh
# Wraps a built binary in an app bundle: macos.sh <binary> <output folder>
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
app="$2/IngUn Downloader.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
sed "s/@VERSION@/$version/" "$root/desktop/package/Info.plist" > "$app/Contents/Info.plist"
cp "$1" "$app/Contents/MacOS/ingun-downloader"
cp "$root/assets/icon.icns" "$app/Contents/Resources/icon.icns"
# An ad-hoc signature is enough to run on Apple silicon. Gatekeeper still asks users to confirm the first launch.
codesign --force --sign - "$app"
echo "$app"
