#!/usr/bin/env bash
set -euo pipefail

# Build and bundle Watchkeeper.app (LSUIElement=1, ad-hoc codesigned).
# Usage: bash macos/bundle.sh [--out <dir>] [--zip]

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/macos/dist"
DO_ZIP=0

while [ $# -gt 0 ]; do
  case "$1" in
    --out)
      OUT="${2:?missing value for --out}"
      shift 2
      ;;
    --zip)
      DO_ZIP=1
      shift
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"

swift build -c release --package-path "$ROOT/macos" --product Watchkeeper
BIN_DIR="$(swift build -c release --package-path "$ROOT/macos" --show-bin-path)"
BIN="$BIN_DIR/Watchkeeper"
[ -x "$BIN" ] || { echo "Missing built binary: $BIN" >&2; exit 1; }

APP="$OUT/Watchkeeper.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/Watchkeeper"
chmod +x "$APP/Contents/MacOS/Watchkeeper"

VERSION="1.0.0"
if [ -f "$ROOT/crates/watchkeeper/Cargo.toml" ]; then
  v=$(sed -nE 's/^version = "([^"]+)"/\1/p' "$ROOT/crates/watchkeeper/Cargo.toml" | head -n1 || true)
  [ -n "$v" ] && VERSION="$v"
elif [ -f "$ROOT/.claude-plugin/plugin.json" ]; then
  v=$(sed -nE 's/^[[:space:]]*"version"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/p' "$ROOT/.claude-plugin/plugin.json" | head -n1 || true)
  [ -n "$v" ] && VERSION="$v"
fi

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>Watchkeeper</string>
  <key>CFBundleIdentifier</key>
  <string>io.watchkeeper.app</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Watchkeeper</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$VERSION</string>
  <key>CFBundleVersion</key>
  <string>$VERSION</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>LSUIElement</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
PLIST

codesign --force --sign - "$APP"
codesign --verify --strict "$APP"

if [ "$DO_ZIP" = 1 ]; then
  ZIP="$OUT/Watchkeeper.app.zip"
  rm -f "$ZIP"
  ditto -c -k --keepParent "$APP" "$ZIP"
  echo "Packaged $ZIP"
else
  echo "Built $APP"
fi
