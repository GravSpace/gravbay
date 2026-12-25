#!/usr/bin/env bash
set -euo pipefail

# Assemble Linux installers: AppImage (or .tar.gz fallback) and .deb (via cargo-deb).

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${1:-$(awk -F'"' '/^\[workspace\.package\]/{s=1;next} /^\[/{s=0} s && /^version[[:space:]]*=/{print $2; exit}' "${ROOT_DIR}/Cargo.toml")}"
if [ -z "${VERSION}" ]; then
  echo "Failed to read [workspace.package] version from ${ROOT_DIR}/Cargo.toml" >&2
  exit 1
fi
OUT_DIR="${ROOT_DIR}/dist"
APPDIR="${OUT_DIR}/gravbay.AppDir"
DESKTOP_SRC="${ROOT_DIR}/packaging/linux/gravbay.desktop"
ARCH="$(uname -m)"

mkdir -p "${OUT_DIR}"
echo "Building gravbay release binary (${ARCH})..."
cargo build --release -p gravbay-app --manifest-path "${ROOT_DIR}/Cargo.toml"

rm -rf "${APPDIR}"
mkdir -p "${APPDIR}/usr/bin" \
         "${APPDIR}/usr/share/applications" \
         "${APPDIR}/usr/share/icons/hicolor/64x64/apps" \
         "${APPDIR}/usr/share/icons/hicolor/128x128/apps" \
         "${APPDIR}/usr/share/icons/hicolor/256x256/apps" \
         "${APPDIR}/usr/share/icons/hicolor/512x512/apps" \
         "${APPDIR}/usr/share/icons/hicolor/symbolic/apps"

cp "${ROOT_DIR}/target/release/gravbay" "${APPDIR}/usr/bin/gravbay"
for sz in 64 128 256 512; do
  cp "${ROOT_DIR}/assets/icons/png/gravbay-${sz}.png" \
     "${APPDIR}/usr/share/icons/hicolor/${sz}x${sz}/apps/gravbay.png"
done
cp "${ROOT_DIR}/assets/icons/gravbay-symbolic.svg" \
   "${APPDIR}/usr/share/icons/hicolor/symbolic/apps/gravbay-symbolic.svg"
cp "${ROOT_DIR}/assets/icons/png/gravbay-256.png" "${APPDIR}/gravbay.png"

cp "${DESKTOP_SRC}" "${APPDIR}/gravbay.desktop"
cp "${DESKTOP_SRC}" "${APPDIR}/usr/share/applications/gravbay.desktop"

cat > "${APPDIR}/AppRun" <<'EOF'
#!/usr/bin/env sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "${HERE}/usr/bin/gravbay" "$@"
EOF
chmod +x "${APPDIR}/AppRun"

if command -v appimagetool >/dev/null 2>&1; then
  OUT_FILE="${OUT_DIR}/gravbay-${VERSION}-linux-${ARCH}.AppImage"
  rm -f "${OUT_FILE}"
  APPIMAGE_EXTRACT_AND_RUN=1 appimagetool "${APPDIR}" "${OUT_FILE}"
  echo "Done: ${OUT_FILE}"
else
  OUT_TAR="${OUT_DIR}/gravbay-${VERSION}-linux-${ARCH}.tar.gz"
  tar -czf "${OUT_TAR}" -C "${OUT_DIR}" "gravbay.AppDir"
  echo "appimagetool not found; packaged fallback tarball: ${OUT_TAR}"
fi

if command -v cargo-deb >/dev/null 2>&1 || cargo deb --version >/dev/null 2>&1; then
  echo "Building Debian package (.deb)..."
  cargo deb -p gravbay-app --no-build --manifest-path "${ROOT_DIR}/Cargo.toml" --output "${OUT_DIR}"
  echo "Done: .deb in ${OUT_DIR}"
else
  echo "cargo-deb not found; skipping .deb package."
fi
