#!/bin/sh
# Build dist/PasteManager-x86_64.AppImage from target/release/paste-manager-gpui.
# Usage: ./appimage/build.sh
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="$ROOT/target/release/paste-manager-gpui"
APP="$ROOT/appimage/AppDir"
OUT="$ROOT/dist/PasteManager-x86_64.AppImage"
TOOLS="$ROOT/appimage/.tools"

[ -x "$BIN" ] || { echo "缺少 $BIN，先 cargo build --release"; exit 1; }

APPIMAGETOOL="$TOOLS/appimagetool"
RUNTIME="$TOOLS/runtime-x86_64"

download() {
  # github.com redirects to a CDN that occasionally drops the TLS handshake;
  # retries make this reliable.
  curl -fsSL --http1.1 --retry 5 --retry-all-errors -o "$2" "$1"
}

if [ ! -x "$APPIMAGETOOL" ]; then
  mkdir -p "$TOOLS"
  echo "下载 appimagetool..."
  download https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage "$APPIMAGETOOL"
  chmod +x "$APPIMAGETOOL"
fi

if [ ! -x "$RUNTIME" ]; then
  echo "下载 type2 runtime..."
  download https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64 "$RUNTIME"
  chmod +x "$RUNTIME"
fi

rm -rf "$APP"
mkdir -p "$APP/usr/bin" "$APP/usr/lib" \
  "$APP/usr/share/icons/hicolor/256x256/apps"

cp "$BIN" "$APP/usr/bin/paste-manager-gpui"
cp "$ROOT/appimage/paste-manager-gpui.png" "$APP/paste-manager-gpui.png"
cp "$ROOT/appimage/paste-manager-gpui.png" \
  "$APP/usr/share/icons/hicolor/256x256/apps/paste-manager-gpui.png"
cp "$ROOT/appimage/paste-manager-gpui.desktop" "$APP/paste-manager-gpui.desktop"

# Bundle the non-glibc shared libraries (libxcb / libxkbcommon family), so the
# AppImage does not depend on the host having them.
ldd "$BIN" | awk '/=> \// {print $3}' | while read -r so; do
  case "$so" in
    */libc.so*|*/libm.so*|*/libgcc_s.so*|*/ld-linux*) continue ;;
  esac
  cp -L "$so" "$APP/usr/lib/"
done

cat > "$APP/AppRun" <<'EOF'
#!/bin/sh
export LD_LIBRARY_PATH="${APPDIR}/usr/lib:${LD_LIBRARY_PATH}"
exec "${APPDIR}/usr/bin/paste-manager-gpui" "$@"
EOF
chmod +x "$APP/AppRun"

mkdir -p "$ROOT/dist"
ARCH=x86_64 "$APPIMAGETOOL" --runtime-file "$RUNTIME" "$APP" "$OUT"
echo "OK: $OUT"
