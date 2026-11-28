#!/bin/sh
# Build Clanker.app (release, ad-hoc signed) into ./dist.
#   ./bundle.sh            build
#   ./bundle.sh --install  build and copy to /Applications
set -eu
cd "$(dirname "$0")"

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
APP=dist/Clanker.app

cargo build --release

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/clanker "$APP/Contents/MacOS/Clanker"

# App icon from the 1024px source.
ICONSET=$(mktemp -d)/Clanker.iconset
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/icon.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) assets/icon.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Clanker.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>com.clanker.app</string>
  <key>CFBundleName</key><string>Clanker</string>
  <key>CFBundleDisplayName</key><string>Clanker</string>
  <key>CFBundleExecutable</key><string>Clanker</string>
  <key>CFBundleIconFile</key><string>Clanker</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSAppleEventsUsageDescription</key>
  <string>Clanker uses System Events to hide the menu bar, only when you turn that on.</string>
</dict>
</plist>
PLIST

# Sign with the local "Clanker Local Signing" identity when it exists, so the
# signature (and with it Input Monitoring permission) stays the same across
# rebuilds. Falls back to ad-hoc signing, which macOS treats as a new app
# after every build.
IDENTITY=$(security find-identity -p codesigning 2>/dev/null | awk '/"Clanker Local Signing"/ {print $2; exit}')
if [ -n "$IDENTITY" ]; then
  codesign --force --deep --sign "$IDENTITY" "$APP"
else
  echo "note: no \"Clanker Local Signing\" identity; signing ad-hoc (Input Monitoring resets each build)"
  codesign --force --deep --sign - "$APP"
fi
echo "Built $APP ($VERSION)"

if [ "${1:-}" = "--install" ]; then
  pkill -x Clanker 2>/dev/null || true
  rm -rf /Applications/Clanker.app
  cp -R "$APP" /Applications/
  echo "Installed /Applications/Clanker.app"
fi
