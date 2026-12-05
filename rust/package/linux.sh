#!/bin/sh
# Linux packages for one Rust app: a .deb (Ubuntu 22.04+, Debian 12+) and an AppImage (uses the system's WebKitGTK).
#   sh linux.sh CRATE "Name" APP_ID ICON_1024.png FILE_STEM [deb-package-name]
# e.g. sh linux.sh hwl-launcher "HWL Launcher" org.civilinitiatives.hwllauncher ../../launcher/icons/launcher-1024.png HWLLauncher
set -e
CRATE=$1; NAME=$2; ID=$3; ICON=$4; STEM=$5; PKG=${6:-$CRATE}
cd "$(dirname "$0")/.."
VER=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=${OUT:-$PWD/out}; B=$PWD/target/pkg-$CRATE
mkdir -p "$OUT" "$B"
cargo build --release -p "$CRATE"
BIN=target/release/$CRATE
python3 -c "import sys;from PIL import Image;Image.open(sys.argv[1]).resize((256,256)).save(sys.argv[2])" "$ICON" "$B/$ID.png" 2>/dev/null || cp "$ICON" "$B/$ID.png"
cat > "$B/$ID.desktop" <<D
[Desktop Entry]
Type=Application
Name=$NAME
Exec=$PKG %U
Icon=$ID
Categories=Education;Office;
Terminal=false
StartupWMClass=$CRATE
D
# ---- .deb ----
D=$B/deb; rm -rf "$D"
install -Dm755 "$BIN" "$D/usr/bin/$PKG"
install -Dm644 "$B/$ID.desktop" "$D/usr/share/applications/$ID.desktop"
install -Dm644 "$B/$ID.png" "$D/usr/share/icons/hicolor/256x256/apps/$ID.png"
mkdir -p "$D/DEBIAN"
cat > "$D/DEBIAN/control" <<C
Package: $PKG
Version: $VER
Section: education
Priority: optional
Architecture: amd64
Depends: libwebkit2gtk-4.1-0 (>= 2.36), libgtk-3-0, unzip
Maintainer: silocell <noreply@civilinitiatives.org>
Homepage: https://civilinitiatives.org/
Description: $NAME
 $NAME by HWL Systems.
C
printf '#!/bin/sh\nupdate-desktop-database -q /usr/share/applications 2>/dev/null || true\ngtk-update-icon-cache -q /usr/share/icons/hicolor 2>/dev/null || true\n' > "$D/DEBIAN/postinst"
chmod 755 "$D/DEBIAN/postinst"
dpkg-deb --root-owner-group --build "$D" "$OUT/${PKG}_${VER}_amd64.deb"
# ---- AppImage ----
A=$B/AppDir; rm -rf "$A"
install -Dm755 "$BIN" "$A/usr/bin/$PKG"
cp "$B/$ID.desktop" "$B/$ID.png" "$A/"; cp "$B/$ID.png" "$A/.DirIcon"
printf '#!/bin/sh\nHERE="$(dirname "$(readlink -f "$0")")"\nexport APPDIR="$HERE"\nexec "$HERE/usr/bin/%s" "$@"\n' "$PKG" > "$A/AppRun"
chmod 755 "$A/AppRun"
T=$PWD/target/appimagetool
if [ ! -x "$T" ]; then
  curl -sSfL -o "$T" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$T"
fi
ARCH=x86_64 "$T" --appimage-extract-and-run "$A" "$OUT/$STEM-x86_64.AppImage"
ls -la "$OUT"
