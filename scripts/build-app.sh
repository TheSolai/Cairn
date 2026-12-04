#!/usr/bin/env bash
#
# Builds Cairn.app — a standalone, double-clickable macOS application.
#
#   ./scripts/build-app.sh [output-directory]
#
# The result is self-contained: a Rust binary, the Swift bridge dylib, an icon and
# an Info.plist. No installer, no runtime dependencies, no admin rights.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${1:-$ROOT/dist}"
APP="$OUT/Cairn.app"

export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"

echo "==> Building the Rust binary (release)"
cd "$ROOT"
cargo build --release -p cairn-app

echo "==> Building the Swift bridge"
# The bridge's own build script compiles the dylib into target/cairn-bridge.
BRIDGE="$ROOT/target/cairn-bridge/libcairnbridge.dylib"
if [ ! -f "$BRIDGE" ]; then
  echo "error: the Swift bridge was not built" >&2
  exit 1
fi

echo "==> Assembling the bundle"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Frameworks" "$APP/Contents/Resources"

cp "$ROOT/target/release/cairn" "$APP/Contents/MacOS/Cairn"
cp "$BRIDGE" "$APP/Contents/Frameworks/libcairnbridge.dylib"
cp "$ROOT/resources/Info.plist" "$APP/Contents/Info.plist"

echo "==> Drawing the icon"
ICONSET="$OUT/AppIcon.iconset"
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
swift "$ROOT/scripts/make-icon.swift" "$OUT/icon-1024.png"

# iconutil wants a fixed set of sizes.
for size in 16 32 128 256 512; do
  sips -z $size $size "$OUT/icon-1024.png" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z $double $double "$OUT/icon-1024.png" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$ICONSET" "$OUT/icon-1024.png"

# The binary's own rpath points at @executable_path/../Frameworks, which is where
# the dylib now lives. Strip the build-time rpath so the bundle is relocatable and
# carries no reference to the build machine.
echo "==> Fixing the runtime search path"
install_name_tool -delete_rpath "$ROOT/target/cairn-bridge" "$APP/Contents/MacOS/Cairn" 2>/dev/null || true
install_name_tool -rpath "@executable_path/../Frameworks" "$APP/Contents/MacOS/Cairn" 2>/dev/null || true

echo "==> Signing (ad-hoc)"
codesign --force --deep --sign - "$APP" 2>&1 | sed 's/^/    /' || true

echo "==> Verifying"
codesign --verify --deep --strict "$APP" 2>&1 | sed 's/^/    /' || true
"$APP/Contents/MacOS/Cairn" --version

echo
echo "Built $APP"
du -sh "$APP"
