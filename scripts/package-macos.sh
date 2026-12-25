#!/usr/bin/env bash
set -euo pipefail

# Build a macOS .app bundle and drag-to-Applications .dmg for Gravbay.
# Usage: ./scripts/package-macos.sh [VERSION] [--target <rust-triple>]
# Optional signing/notarization env vars:
#   APPLE_SIGNING_IDENTITY        Developer ID Application identity
#   APPLE_NOTARY_KEYCHAIN_PROFILE Keychain profile for xcrun notarytool
#   APPLE_ID / APPLE_TEAM_ID / APPLE_PASSWORD  Alternative notarytool credentials

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION=""
TARGET=""

while [ $# -gt 0 ]; do
  case "$1" in
    --target)
      TARGET="${2:-}"
      shift 2
      ;;
    *)
      if [ -z "${VERSION}" ]; then
        VERSION="$1"
      else
        echo "Unknown argument: $1" >&2
        exit 1
      fi
      shift
      ;;
  esac
done

if [ -z "${VERSION}" ]; then
  VERSION="$(awk -F'"' '/^\[workspace\.package\]/{s=1;next} /^\[/{s=0} s && /^version[[:space:]]*=/{print $2; exit}' "${ROOT_DIR}/Cargo.toml")"
fi
if [ -z "${VERSION}" ]; then
  echo "Failed to read [workspace.package] version from ${ROOT_DIR}/Cargo.toml" >&2
  exit 1
fi

if [ -n "${TARGET}" ]; then
  case "${TARGET}" in
    aarch64-apple-darwin) ARCH="arm64" ;;
    x86_64-apple-darwin) ARCH="x86_64" ;;
    *) ARCH="${TARGET%%-*}" ;;
  esac
  BIN_PATH="${ROOT_DIR}/target/${TARGET}/release/gravbay"
  BUILD_ARGS=(--release -p gravbay-app --target "${TARGET}")
else
  ARCH="$(uname -m)"
  BIN_PATH="${ROOT_DIR}/target/release/gravbay"
  BUILD_ARGS=(--release -p gravbay-app)
fi

OUT_DIR="${ROOT_DIR}/dist"
STAGE_DIR="${OUT_DIR}/dmg-root-${ARCH}"
APP_DIR="${OUT_DIR}/Gravbay.app"
DMG_PATH="${OUT_DIR}/gravbay-${VERSION}-macos-${ARCH}.dmg"
BG_PNG="${ROOT_DIR}/assets/packaging/dmg-background.png"

echo "Building gravbay release binary (${ARCH})..."
cargo build "${BUILD_ARGS[@]}" --manifest-path "${ROOT_DIR}/Cargo.toml"

rm -rf "${APP_DIR}" "${STAGE_DIR}" "${DMG_PATH}"
mkdir -p "${APP_DIR}/Contents/MacOS" "${APP_DIR}/Contents/Resources" "${STAGE_DIR}"

cp "${BIN_PATH}" "${APP_DIR}/Contents/MacOS/gravbay"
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
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  echo "Signing ${APP_DIR} with ${APPLE_SIGNING_IDENTITY}..."
  codesign --force --deep --options runtime --timestamp --sign "${APPLE_SIGNING_IDENTITY}" "${APP_DIR}"
fi

notarize_and_staple() {
  local target_file="$1"
  if [ -z "${APPLE_SIGNING_IDENTITY:-}" ]; then
    return 0
  fi
  if [ -n "${APPLE_NOTARY_KEYCHAIN_PROFILE:-}" ]; then
    echo "Notarizing ${target_file} via keychain profile..."
    xcrun notarytool submit "${target_file}" --keychain-profile "${APPLE_NOTARY_KEYCHAIN_PROFILE}" --wait
    xcrun stapler staple "${target_file}"
  elif [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ] && [ -n "${APPLE_PASSWORD:-}" ]; then
    echo "Notarizing ${target_file} via Apple ID..."
    xcrun notarytool submit "${target_file}" \
      --apple-id "${APPLE_ID}" --team-id "${APPLE_TEAM_ID}" --password "${APPLE_PASSWORD}" --wait
    xcrun stapler staple "${target_file}"
  else
    echo "Notarization credentials not set; skipping notarytool."
  fi
}

cp -R "${APP_DIR}" "${STAGE_DIR}/Gravbay.app"
ln -s /Applications "${STAGE_DIR}/Applications"

echo "Creating ${DMG_PATH}..."
if command -v create-dmg >/dev/null 2>&1; then
  DMG_ARGS=(
    --volname "Gravbay"
    --window-pos 200 120
    --window-size 660 400
    --icon-size 96
    --text-size 13
    --icon "Gravbay.app" 175 186
    --hide-extension "Gravbay.app"
    --app-drop-link 485 186
    --no-internet-enable
  )
  if [ -f "${BG_PNG}" ]; then
    DMG_ARGS+=(--background "${BG_PNG}")
  fi
  create-dmg "${DMG_ARGS[@]}" "${DMG_PATH}" "${APP_DIR}"
else
  echo "create-dmg not found; using hdiutil with Applications symlink."
  hdiutil create -volname "Gravbay" -srcfolder "${STAGE_DIR}" -ov -format UDZO "${DMG_PATH}"
fi

rm -rf "${STAGE_DIR}"
if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  codesign --force --timestamp --sign "${APPLE_SIGNING_IDENTITY}" "${DMG_PATH}"
fi
notarize_and_staple "${DMG_PATH}"
echo "Done: ${DMG_PATH}"
