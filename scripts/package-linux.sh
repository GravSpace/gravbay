#!/usr/bin/env bash
set -euo pipefail

# Assemble a Linux AppDir (and AppImage if appimagetool is installed).

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${1:-$(awk -F'"' '/^\[workspace\.package\]/{s=1;next} /^\[/{s=0} s && /^version[[:space:]]*=/{print $2; exit}' "${ROOT_DIR}/Cargo.toml")}"
if [ -z "${VERSION}" ]; then
  echo "Failed to read [workspace.package] version from ${ROOT_DIR}/Cargo.toml" >&2
  exit 1
fi
OUT_DIR="${ROOT_DIR}/dist"
APPDIR="${OUT_DIR}/gravbay.AppDir"
ARCH="$(uname -m)"

cargo build --release -p gravbay-app --manifest-path "${ROOT_DIR}/Cargo.toml"

rm -rf "${APPDIR}"
mkdir -p "${APPDIR}/usr/bin" \
         "${APPDIR}/usr/share/applications" \
         "${APPDIR}/usr/share/icons/hicolor/256x256/apps" \
         "${APPDIR}/usr/share/icons/hicolor/symbolic/apps"

cp "${ROOT_DIR}/target/release/gravbay" "${APPDIR}/usr/bin/gravbay"
cp "${ROOT_DIR}/assets/icons/png/gravbay-256.png" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/gravbay.png"
cp "${ROOT_DIR}/assets/icons/gravbay-symbolic.svg" "${APPDIR}/usr/share/icons/hicolor/symbolic/apps/gravbay-symbolic.svg"
cp "${ROOT_DIR}/assets/icons/png/gravbay-256.png" "${APPDIR}/gravbay.png"

cat > "${APPDIR}/gravbay.desktop" <<EOF
[Desktop Entry]
Name=gravbay
Comment=Native cross-platform file transfer client
Exec=gravbay
Icon=gravbay
Terminal=false
Type=Application
Categories=Network;FileTransfer;Utility;
EOF
cp "${APPDIR}/gravbay.desktop" "${APPDIR}/usr/share/applications/gravbay.desktop"

cat > "${APPDIR}/AppRun" <<'EOF'
#!/usr/bin/env sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "${HERE}/usr/bin/gravbay" "$@"
EOF
chmod +x "${APPDIR}/AppRun"

if command -v appimagetool >/dev/null 2>&1; then
  OUT_FILE="${OUT_DIR}/gravbay-${VERSION}-linux-${ARCH}.AppImage"
  appimagetool "${APPDIR}" "${OUT_FILE}"
  echo "Done: ${OUT_FILE}"
else
  OUT_TAR="${OUT_DIR}/gravbay-${VERSION}-linux-${ARCH}.tar.gz"
  tar -czf "${OUT_TAR}" -C "${OUT_DIR}" "gravbay.AppDir"
  echo "appimagetool not found; packaged fallback tarball: ${OUT_TAR}"
fi
