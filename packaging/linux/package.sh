#!/usr/bin/env bash
set -euo pipefail
export VERSION="${1:?release version required}"
case "$(uname -m)" in
  x86_64) export ARCH=amd64 ;;
  aarch64) export ARCH=arm64 ;;
  *) exit 1 ;;
esac
out="$PWD/dist/out"
name="better-mail-linux-$(uname -m)"
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
install -Dm755 target/release/better-mail "$stage/bin/better-mail"
install -Dm644 apps/desktop/linux/com.bettermail.Desktop.desktop "$stage/share/applications/com.bettermail.Desktop.desktop"
install -Dm644 apps/desktop/assets/icon.svg "$stage/share/icons/hicolor/scalable/apps/com.bettermail.Desktop.svg"
tar -C "$stage" -czf "$out/$name.tar.gz" bin share
nfpm package --config packaging/nfpm.yaml --packager deb --target "$out/$name.deb"
nfpm package --config packaging/nfpm.yaml --packager rpm --target "$out/$name.rpm"
nfpm package --config packaging/nfpm.yaml --packager archlinux --target "$out/$name.pkg.tar.zst"

# linuxdeploy supplies its own patched patchelf and appimagetool.
case "$ARCH" in
  amd64) digest=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d ;;
  arm64) digest=620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff ;;
esac
deploy="$stage/linuxdeploy"
curl -fsSL "https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-$(uname -m).AppImage" -o "$deploy"
echo "$digest  $deploy" | sha256sum --check --status
chmod +x "$deploy"
cp packaging/icons/better-mail-256.png "$stage/com.bettermail.Desktop.png"
# Cargo strips the release binary. Preserve system libraries from the build host.
NO_STRIP=1 APPIMAGE_EXTRACT_AND_RUN=1 LDAI_OUTPUT="$out/$name.AppImage" LINUXDEPLOY_OUTPUT_VERSION="$VERSION" \
  "$deploy" --appdir "$stage/AppDir" --executable "$PWD/target/release/better-mail" \
  --desktop-file "$PWD/apps/desktop/linux/com.bettermail.Desktop.desktop" \
  --icon-file "$stage/com.bettermail.Desktop.png" --output appimage
