#!/bin/sh
# release でビルドした実行ファイルを target/dist/zz.app にまとめる（macOS）。
# 使い方: scripts/build-app.sh [version]   （省略時は bundle/Info.plist の値）
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
dist="$root/target/dist"
app="$dist/zz.app"

cargo build --release --manifest-path "$root/Cargo.toml" >&2

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$root/target/release/zz" "$app/Contents/MacOS/zz"
cp "$root/bundle/Info.plist" "$app/Contents/Info.plist"

if [ $# -ge 1 ]; then
    version="${1#v}"
    /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $version" "$app/Contents/Info.plist"
    /usr/libexec/PlistBuddy -c "Set :CFBundleVersion $version" "$app/Contents/Info.plist"
fi

# アイコン: スクリプトが変わったときだけ描き直す
icon="$dist/AppIcon.icns"
if [ ! -f "$icon" ] || [ "$root/scripts/make-icon.swift" -nt "$icon" ]; then
    swiftc -O "$root/scripts/make-icon.swift" -o "$dist/make-icon"
    rm -rf "$dist/AppIcon.iconset"
    "$dist/make-icon" "$dist/AppIcon.iconset"
    iconutil -c icns "$dist/AppIcon.iconset" -o "$icon"
fi
cp "$icon" "$app/Contents/Resources/AppIcon.icns"

# 自分の Mac で動かすためのアドホック署名
codesign --force --sign - "$app" >/dev/null

echo "$app"
