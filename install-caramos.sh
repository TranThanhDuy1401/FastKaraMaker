#!/usr/bin/env bash
# Cài bản .deb mới nhất của FastKaraMaker trên CaramOS / các hệ thống dựa trên Debian.
# Tự nhận diện kiến trúc máy (amd64 hoặc arm64...) rồi tải đúng file.

set -euo pipefail

REPO="TranThanhDuy1401/FastKaraMaker"

if ! command -v apt >/dev/null 2>&1; then
    echo "Trình cài đặt này cần apt (CaramOS, Ubuntu, Linux Mint, Debian...)." >&2
    exit 1
fi

ARCH="$(dpkg --print-architecture 2>/dev/null || true)"

if [ -z "$ARCH" ]; then
    echo "Không nhận diện được kiến trúc của máy." >&2
    exit 1
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "Kiến trúc máy: $ARCH"
echo "Đang tìm bản FastKaraMaker mới nhất..."
URL="$(curl -fsSL "https://api.github.com/repos/$REPO/releases?per_page=1" \
    | grep -o "https://[^\"]*${ARCH}[^\"]*\.deb" | head -1 || true)"

if [ -z "$URL" ]; then
    echo "Không tìm thấy file .deb cho $ARCH trong bản phát hành mới nhất." >&2
    exit 1
fi

echo "Đang tải $URL"
curl -fL -o "$TMP_DIR/fastkaramaker.deb" "$URL"

echo "Đang cài đặt (có thể cần nhập mật khẩu sudo)..."
sudo apt install -y "$TMP_DIR/fastkaramaker.deb"

echo "Xong rồi! Chạy lệnh: fastkaramaker"
