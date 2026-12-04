#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "Usage: $0 <linux-binary> <version> <output-directory>" >&2
  exit 2
fi

binary=$1
version=$2
output_dir=$3

if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Expected a version in X.Y.Z format, got $version." >&2
  exit 2
fi
if [[ "$(uname -s)" != Linux ]]; then
  echo "This script must run on Linux." >&2
  exit 1
fi
if file "$binary" | grep -qv 'x86-64'; then
  echo "Expected an x86_64 Linux binary at $binary." >&2
  exit 1
fi

repo_root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$output_dir"

name="Portus-v${version}-linux-x86_64.tar.gz"
staging=$(mktemp -d "$output_dir/.portus-package.XXXXXXXX")
trap 'rm -rf "$staging"' EXIT

pkg="$staging/Portus-v$version-linux-x86_64"
mkdir -p "$pkg"
install -m 755 "$binary" "$pkg/Portus"
install -m 644 "$repo_root/README.md" "$pkg/README.md"
install -m 644 "$repo_root/assets/logo.png" "$pkg/Portus.png"

cat > "$pkg/Portus.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Portus
Comment=Terminal, SSH and SFTP client
Exec=Portus
Icon=Portus
Categories=Development;System;TerminalEmulator;
Keywords=terminal;ssh;sftp;
DESKTOP

GZIP=-9 tar -czf "$staging/$name" -C "$staging" "$(basename "$pkg")"
mv -f "$staging/$name" "$output_dir/$name"
printf 'Created %s\n' "$output_dir/$name"
