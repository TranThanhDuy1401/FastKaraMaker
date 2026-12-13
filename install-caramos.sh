#!/usr/bin/env bash
# Installs the newest FastKaraMaker .deb (x64) on CaramOS / Debian-based systems.

set -euo pipefail

REPO="TranThanhDuy1401/FastKaraMaker"

if [ "$(uname -m)" != "x86_64" ]; then
    echo "This installer only supports x64 (x86_64) systems." >&2
    exit 1
fi

if ! command -v apt >/dev/null 2>&1; then
    echo "This installer needs apt (CaramOS, Ubuntu, Linux Mint, Debian...)." >&2
    exit 1
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "Looking for the latest FastKaraMaker release..."
URL="$(curl -fsSL "https://api.github.com/repos/$REPO/releases?per_page=1" \
    | grep -o 'https://[^"]*amd64[^"]*\.deb' | head -1)"

if [ -z "$URL" ]; then
    echo "Could not find an x64 .deb file in the latest release." >&2
    exit 1
fi

echo "Downloading $URL"
curl -fL -o "$TMP_DIR/fastkaramaker.deb" "$URL"

echo "Installing (sudo password may be needed)..."
sudo apt install -y "$TMP_DIR/fastkaramaker.deb"

echo "Done! Run: fastkaramaker"
