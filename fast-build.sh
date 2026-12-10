#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

# ---------- Version (đọc từ file VERSION, ví dụ 0.1.0-beta5) ----------
VER="$(tr -d '[:space:]' < VERSION)"
VER="${VER#v}"
DEB_VER="$(echo "$VER" | sed 's/-/~/g')"    # 0.1.0~beta5
echo ">> Version: $VER (deb/rpm: $DEB_VER)"

APPID="io.github.TranThanhDuy1401.FastKaraMaker"
SOURCE_DONE=0

# ---------- source: build bản PyInstaller trong podman ----------
build_source() {
  if [ "$SOURCE_DONE" = 1 ]; then return; fi
  podman build -t fkm-build .
  podman run --rm -v "$PWD":/src fkm-build pyinstaller --noconfirm fastkaramaker.spec
  SOURCE_DONE=1
}

# ---------- AppImage ----------
build_appimage() {
  build_source
  mkdir -p FastKaraMaker.AppDir/usr/lib
  rm -rf FastKaraMaker.AppDir/usr/lib/FastKaraMaker
  cp -r dist/FastKaraMaker FastKaraMaker.AppDir/usr/lib/
  ARCH=x86_64 ./appimagetool-x86_64.AppImage \
    FastKaraMaker.AppDir FastKaraMaker-x86_64.AppImage
}

# ---------- .deb (amd64, bundle PySide6) ----------
build_deb() {
  build_source
  local STAGE="packaging/debian/stage"
  rm -rf "$STAGE"
  mkdir -p "$STAGE"/DEBIAN \
           "$STAGE"/usr/bin \
           "$STAGE"/usr/lib \
           "$STAGE"/usr/share/applications \
           "$STAGE"/usr/share/metainfo \
           "$STAGE"/usr/share/icons/hicolor/512x512/apps

  # control: lấy từ bản đã bump, chỉ ép Architecture thành amd64
  sed 's/^Architecture:.*/Architecture: amd64/' \
    packaging/debian/pkg/DEBIAN/control > "$STAGE/DEBIAN/control"

  # app (thư mục PyInstaller)
  cp -r dist/FastKaraMaker "$STAGE/usr/lib/fastkaramaker"

  # launcher
  cat > "$STAGE/usr/bin/fastkaramaker" <<'EOF'
#!/bin/sh
exec /usr/lib/fastkaramaker/FastKaraMaker "$@"
EOF
  chmod 755 "$STAGE/usr/bin/fastkaramaker"

  # desktop, metainfo, icon
  cp "packaging/$APPID.desktop"      "$STAGE/usr/share/applications/"
  cp "packaging/$APPID.metainfo.xml" "$STAGE/usr/share/metainfo/"
  cp "packaging/$APPID.png"          "$STAGE/usr/share/icons/hicolor/512x512/apps/"

  find "$STAGE" -type d -exec chmod 755 {} +
  dpkg-deb --build --root-owner-group "$STAGE" \
    "packaging/debian/fastkaramaker_${DEB_VER}_amd64.deb"
}

# ---------- Arch (.pkg.tar.zst) ----------
build_arch() {
  ( cd packaging/arch && makepkg -df )
}

# ---------- rpm (Fedora 44 trong podman) ----------
build_rpm() {
  podman run --rm -v "$PWD/packaging/fedora:/work" \
    registry.fedoraproject.org/fedora:44 bash -c '
      set -eo pipefail
      dnf install -y -q rpm-build rpmdevtools
      cd /work
      spectool -g -C /work fastkaramaker.spec
      rpmbuild -bb --define "_sourcedir /work" --define "_rpmdir /work/out" fastkaramaker.spec 2>&1 | tail -n 20
    '
}

# ---------- Chọn lệnh ----------
case "${1:-}" in
  source)   build_source ;;
  appimage) build_appimage ;;
  deb)      build_deb ;;
  arch)     build_arch ;;
  rpm)      build_rpm ;;
  all)      build_appimage; build_deb; build_arch; build_rpm ;;
  *) echo "Usage: ./build.sh {source|appimage|deb|arch|rpm|all}" ;;
esac
