#!/bin/sh
# Mac package for one Rust app: a universal (Apple chip + Intel) .app in a DMG, ad-hoc signed.
#   sh mac.sh CRATE "Name" BUNDLE_ID ICON_1024.png FILE_STEM
set -e
CRATE=$1; NAME=$2; ID=$3; ICON=$4; STEM=$5
cd "$(dirname "$0")/.."
VER=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=${OUT:-$PWD/out}; B=$PWD/target/pkg-$CRATE
rm -rf "$B"; mkdir -p "$OUT" "$B"
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
cargo build --release -p "$CRATE" --target aarch64-apple-darwin
cargo build --release -p "$CRATE" --target x86_64-apple-darwin
APP="$B/$NAME.app"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/$CRATE" target/aarch64-apple-darwin/release/$CRATE target/x86_64-apple-darwin/release/$CRATE
# icon
IS="$B/icon.iconset"; mkdir -p "$IS"
for s in 16 32 128 256 512; do
  sips -z $s $s "$ICON" --out "$IS/icon_${s}x${s}.png" >/dev/null
  d=$((s*2)); sips -z $d $d "$ICON" --out "$IS/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$IS" -o "$APP/Contents/Resources/icon.icns"
cat > "$APP/Contents/Info.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleIdentifier</key><string>$ID</string>
  <key>CFBundleVersion</key><string>$VER</string>
  <key>CFBundleShortVersionString</key><string>$VER</string>
  <key>CFBundleExecutable</key><string>$CRATE</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.education</string>
</dict></plist>
PL
codesign --force --deep -s - "$APP"
S="$B/dmg"; mkdir -p "$S"; cp -R "$APP" "$S/"; ln -s /Applications "$S/Applications"
hdiutil create -volname "$NAME" -srcfolder "$S" -ov -format UDZO "$OUT/$STEM.dmg"
ls -la "$OUT"
