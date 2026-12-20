#!/usr/bin/env bash
# Cài bản .deb (x64) mới nhất của FastKaraMaker trên CaramOS / các hệ thống dựa trên Debian.

set -euo pipefail

REPO="TranThanhDuy1401/FastKaraMaker"

if [ "$(uname -m)" != "x86_64" ]; then
    echo "Trình cài đặt này chỉ hỗ trợ máy x64 (x86_64)." >&2
    exit 1
fi

if ! command -v apt >/dev/null 2>&1; then
    echo "Trình cài đặt này cần apt (CaramOS, Ubuntu, Linux Mint, Debian...)." >&2
    exit 1
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "Đang tìm bản FastKaraMaker mới nhất..."
URL="$(curl -fsSL "https://api.github.com/repos/$REPO/releases?per_page=1" \
    | grep -o 'https://[^"]*amd64[^"]*\.deb' | head -1)"

if [ -z "$URL" ]; then
    echo "Không tìm thấy file .deb x64 trong bản phát hành mới nhất." >&2
    exit 1
fi

echo "Đang tải $URL"
curl -fL -o "$TMP_DIR/fastkaramaker.deb" "$URL"

echo "Đang cài đặt (có thể cần nhập mật khẩu sudo)..."
sudo apt install -y "$TMP_DIR/fastkaramaker.deb"

echo "Xong rồi! Chạy lệnh: fastkaramaker"
