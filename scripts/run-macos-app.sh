#!/usr/bin/env bash
set -euo pipefail

# Build and run Gravbay inside a lightweight macOS .app bundle during development.
# Gives macOS the Concept B Dock/App-Switcher icon and enables UNUserNotificationCenter
# (eliminates "system notifications disabled: not running from an app bundle").
# Flags:
#   --debug       Build unoptimized debug binary for faster iteration.
#   --release     Build optimized release binary (default).
#   --build-only  Build and assemble dist/Gravbay-dev.app without launching it.
#   --open        Launch detached via macOS `open` instead of keeping stderr attached.

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="$(awk -F'"' '/^\[workspace\.package\]/{s=1;next} /^\[/{s=0} s && /^version[[:space:]]*=/{print $2; exit}' "${ROOT_DIR}/Cargo.toml")"
if [ -z "${VERSION}" ]; then
  echo "Failed to read [workspace.package] version from ${ROOT_DIR}/Cargo.toml" >&2
  exit 1
fi
APP_DIR="${ROOT_DIR}/dist/Gravbay-dev.app"
MODE="exec"
PROFILE="release"

for arg in "$@"; do
  case "$arg" in
    --debug) PROFILE="debug" ;;
    --release) PROFILE="release" ;;
    --build-only) MODE="build-only" ;;
    --open) MODE="open" ;;
    *)
      echo "Unknown option: $arg (expected --debug, --release, --build-only, or --open)" >&2
      exit 1
      ;;
  esac
done

echo "Building gravbay (${PROFILE})..."
if [ "${PROFILE}" = "release" ]; then
  cargo build --release -p gravbay-app --manifest-path "${ROOT_DIR}/Cargo.toml"
else
  cargo build -p gravbay-app --manifest-path "${ROOT_DIR}/Cargo.toml"
fi

rm -rf "${APP_DIR}"
mkdir -p "${APP_DIR}/Contents/MacOS" "${APP_DIR}/Contents/Resources"

cp "${ROOT_DIR}/target/${PROFILE}/gravbay" "${APP_DIR}/Contents/MacOS/gravbay"
cp "${ROOT_DIR}/assets/icons/gravbay.icns" "${APP_DIR}/Contents/Resources/gravbay.icns"

cat > "${APP_DIR}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Gravbay</string>
  <key>CFBundleDisplayName</key><string>Gravbay</string>
  <key>CFBundleIdentifier</key><string>io.gravbay.app.dev</string>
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

echo "Assembled ${APP_DIR}"
case "$MODE" in
  build-only) exit 0 ;;
  open) open "${APP_DIR}" ;;
  exec) exec "${APP_DIR}/Contents/MacOS/gravbay" ;;
esac
