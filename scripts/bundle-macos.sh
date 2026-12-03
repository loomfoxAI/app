#!/usr/bin/env bash
# Builds Loomfox in release mode and assembles target/release/Loomfox.app.
# Usage: scripts/bundle-macos.sh [--install]   (--install copies it to /Applications)
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

VERSION=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="loomfox"))')
cargo build --release -p loomfox

APP=target/release/Loomfox.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/loomfox "$APP/Contents/MacOS/loomfox"
cp app/assets/icon/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Loomfox</string>
  <key>CFBundleDisplayName</key><string>Loomfox</string>
  <key>CFBundleIdentifier</key><string>si.loomfox.app</string>
  <key>CFBundleExecutable</key><string>loomfox</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>© 2026 Loomfox</string>
</dict>
</plist>
PLIST

# Ad-hoc signature so it runs locally on Apple Silicon. Distribution needs a
# Developer ID signature and notarization instead.
codesign --force --sign - "$APP"
echo "Built $APP ($VERSION)"

if [[ "${1:-}" == "--install" ]]; then
  rm -rf /Applications/Loomfox.app
  cp -R "$APP" /Applications/Loomfox.app
  echo "Installed /Applications/Loomfox.app"
fi
