#!/usr/bin/env bash
set -euo pipefail

# Build an unsigned macOS .app bundle and .dmg for Gravbay beta releases.
# Signing & notarization require APPLE_SIGNING_IDENTITY and notarytool credentials.

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${1:-$(awk -F'"' '/^\[workspace\.package\]/{s=1;next} /^\[/{s=0} s && /^version[[:space:]]*=/{print $2; exit}' "${ROOT_DIR}/Cargo.toml")}"
if [ -z "${VERSION}" ]; then
  echo "Failed to read [workspace.package] version from ${ROOT_DIR}/Cargo.toml" >&2
  exit 1
fi
OUT_DIR="${ROOT_DIR}/dist"
APP_DIR="${OUT_DIR}/Gravbay.app"
DMG_PATH="${OUT_DIR}/gravbay-${VERSION}-macos-$(uname -m).dmg"

echo "Building gravbay release binary..."
cargo build --release -p gravbay-app --manifest-path "${ROOT_DIR}/Cargo.toml"

rm -rf "${APP_DIR}" "${DMG_PATH}"
mkdir -p "${APP_DIR}/Contents/MacOS" "${APP_DIR}/Contents/Resources"

cp "${ROOT_DIR}/target/release/gravbay" "${APP_DIR}/Contents/MacOS/gravbay"
cp "${ROOT_DIR}/assets/icons/gravbay.icns" "${APP_DIR}/Contents/Resources/gravbay.icns"

cat > "${APP_DIR}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Gravbay</string>
  <key>CFBundleDisplayName</key><string>Gravbay</string>
  <key>CFBundleIdentifier</key><string>io.gravbay.app</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>gravbay</string>
  <key>CFBundleIconFile</key><string>gravbay</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  echo "Signing ${APP_DIR} with ${APPLE_SIGNING_IDENTITY}..."
  codesign --force --deep --options runtime --sign "${APPLE_SIGNING_IDENTITY}" "${APP_DIR}"
fi

echo "Creating ${DMG_PATH}..."
hdiutil create -volname "gravbay" -srcfolder "${APP_DIR}" -ov -format UDZO "${DMG_PATH}"
echo "Done: ${DMG_PATH}"
