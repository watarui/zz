#!/bin/sh
# zz.app を作り、Applications へのリンク付きの target/dist/zz-<version>.dmg にまとめる（macOS）。
# 使い方: scripts/build-dmg.sh [version]   （省略時は bundle/Info.plist の値）
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
version="${1:-$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$root/bundle/Info.plist")}"
version="${version#v}"

app="$(sh "$root/scripts/build-app.sh" "$version")"

staging="$(mktemp -d)"
trap 'rm -rf "$staging"' EXIT
cp -R "$app" "$staging/"
ln -s /Applications "$staging/Applications"

dmg="$root/target/dist/zz-$version.dmg"
rm -f "$dmg"
hdiutil create -volname "zz $version" -srcfolder "$staging" -fs HFS+ -format UDZO -ov "$dmg" >/dev/null
echo "$dmg"
