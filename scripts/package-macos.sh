#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "Usage: $0 <arm64-binary> <version> <output-directory>" >&2
  exit 2
fi

binary=$1
version=$2
output_dir=$3

if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Expected a version in X.Y.Z format, got $version." >&2
  exit 2
fi
archs=$(lipo -archs "$binary")
case " $archs " in
  " arm64 " | " x86_64 ") arch=$archs ;;
  *)
    echo "Expected a single-architecture macOS binary at $binary, got: $archs." >&2
    exit 1
    ;;
esac

repo_root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$output_dir"
staging=$(mktemp -d "$output_dir/.portus-package.XXXXXXXX")
trap 'rm -rf "$staging"' EXIT

image_root="$staging/image"
app="$image_root/Portus.app"
contents="$app/Contents"
iconset="$staging/Portus.iconset"

mkdir -p "$contents/MacOS" "$contents/Resources" "$iconset"
install -m 755 "$binary" "$contents/MacOS/portus"
ln -s /Applications "$image_root/Applications"

for size in 16 32 128 256 512; do
  double=$((size * 2))
  sips -z "$size" "$size" "$repo_root/assets/logo.png" \
    --out "$iconset/icon_${size}x${size}.png" >/dev/null
  sips -z "$double" "$double" "$repo_root/assets/logo.png" \
    --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$contents/Resources/Portus.icns"

if command -v python3 >/dev/null 2>&1; then
  python3 - "$contents/Resources/Portus.icns" "$repo_root/assets/logo.png" <<'PY'
import struct, sys, zlib

icns_path, logo_path = sys.argv[1], sys.argv[2]
orig = open(icns_path, "rb").read()
logo_bytes = open(logo_path, "rb").read()

def recompress_png(png_data: bytes) -> bytes:
    if not png_data.startswith(b"\x89PNG\r\n\x1a\n"):
        return png_data
    pos, idat_parts, chunks = 8, [], []
    while pos < len(png_data):
        length = struct.unpack(">I", png_data[pos:pos + 4])[0]
        ctype = png_data[pos + 4:pos + 8]
        cdata = png_data[pos + 8:pos + 8 + length]
        pos += 12 + length
        if ctype == b"IDAT":
            idat_parts.append(cdata)
        else:
            chunks.append((ctype, cdata))
    if not idat_parts:
        return png_data
    raw = zlib.decompress(b"".join(idat_parts))
    best = b"".join(idat_parts)
    for strat in (zlib.Z_DEFAULT_STRATEGY, zlib.Z_FILTERED):
        c = zlib.compressobj(level=9, method=zlib.DEFLATED, wbits=15, memLevel=9, strategy=strat)
        cand = c.compress(raw) + c.flush()
        if len(cand) < len(best):
            best = cand
    if len(best) >= sum(len(x) for x in idat_parts):
        return png_data
    out = bytearray(png_data[:8])
    for ctype, cdata in chunks:
        if ctype == b"IEND":
            crc = zlib.crc32(b"IDAT" + best) & 0xFFFFFFFF
            out += struct.pack(">I", len(best)) + b"IDAT" + best + struct.pack(">I", crc)
        if ctype in (b"IHDR", b"PLTE", b"tRNS", b"sRGB", b"iCCP", b"gAMA", b"cHRM", b"IEND"):
            crc = zlib.crc32(ctype + cdata) & 0xFFFFFFFF
            out += struct.pack(">I", len(cdata)) + ctype + cdata + struct.pack(">I", crc)
    return bytes(out) if len(out) < len(png_data) else png_data

if orig[:4] == b"icns":
    pos, body = 8, bytearray()
    while pos < len(orig):
        tag = orig[pos:pos + 4]
        length = struct.unpack(">I", orig[pos + 4:pos + 8])[0]
        payload = orig[pos + 8:pos + length]
        pos += length
        if tag == b"ic10" and logo_bytes.startswith(b"\x89PNG\r\n\x1a\n") and len(logo_bytes) < len(payload):
            payload = logo_bytes
        else:
            payload = recompress_png(payload)
        body += tag + struct.pack(">I", 8 + len(payload)) + payload
    optimized = b"icns" + struct.pack(">I", 8 + len(body)) + bytes(body)
    if len(optimized) < len(orig):
        open(icns_path, "wb").write(optimized)
PY
fi

cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDisplayName</key>
  <string>Portus</string>
  <key>CFBundleExecutable</key>
  <string>portus</string>
  <key>CFBundleIconFile</key>
  <string>Portus.icns</string>
  <key>CFBundleIdentifier</key>
  <string>com.github.tyuan511.portus</string>
  <key>CFBundleName</key>
  <string>Portus</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$version</string>
  <key>CFBundleVersion</key>
  <string>$version</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
PLIST

plutil -lint "$contents/Info.plist"
if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  codesign --force --deep --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$app"
else
  codesign --force --sign - "$app"
fi
codesign --verify --deep --strict "$app"

name="Portus-v${version}-macos-${arch}.dmg"
hdiutil create -quiet -srcfolder "$image_root" -volname Portus -fs HFS+ -format ULMO "$staging/$name"
hdiutil verify -quiet "$staging/$name"

if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$staging/$name"
  codesign --verify --strict "$staging/$name"
fi

if [[ -n "${APPLE_API_KEY_PATH:-}" && -n "${APPLE_API_KEY_ID:-}" && -n "${APPLE_API_ISSUER_ID:-}" ]]; then
  xcrun notarytool submit "$staging/$name" \
    --key "$APPLE_API_KEY_PATH" \
    --key-id "$APPLE_API_KEY_ID" \
    --issuer "$APPLE_API_ISSUER_ID" \
    --wait
  xcrun stapler staple "$staging/$name"
  xcrun stapler validate "$staging/$name"
elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_ID_PASSWORD:-}" && -n "${APPLE_TEAM_ID:-}" ]]; then
  xcrun notarytool submit "$staging/$name" \
    --apple-id "$APPLE_ID" \
    --password "$APPLE_ID_PASSWORD" \
    --team-id "$APPLE_TEAM_ID" \
    --wait
  xcrun stapler staple "$staging/$name"
  xcrun stapler validate "$staging/$name"
fi

mv -f "$staging/$name" "$output_dir/$name"
printf 'Created %s\n' "$output_dir/$name"
