#!/bin/bash
# Builds and signs the SwiftUI macOS frontend with its Rust backend and updater.
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
dest="${MILOADLY_APP_OUTPUT:-$HOME/Applications/MiLoadly.app}"
version="$(tr -d '\r\n' < VERSION)"
short_version="${version%%-*}"
core_bin="${MILOADLY_CORE_BIN:-$root/rust-core/target/release/miloadly}"
updater_bin="${MILOADLY_UPDATER_BIN:-$root/rust-updater/target/release/miloadly-updater}"
engine_bin_dir="${MILOADLY_ENGINE_DIR:-$root/engine/bin}"
arch="${MILOADLY_ARCH:-$(uname -m)}"
case "$arch" in
  arm64|x86_64) ;;
  *) echo "Unsupported architecture: $arch" >&2; exit 2 ;;
esac
macos_min="13.0"
if [[ "$dest" != /* || "$dest" != *.app ]]; then echo "MILOADLY_APP_OUTPUT must be an absolute .app path" >&2; exit 2; fi
icon_src="$root/gui/Assets/AppIcon.png"
stage=$(mktemp -d "${TMPDIR:-/tmp}/miloadly-app.XXXXXX")
staged_dest=""
old_dest=""
cleanup() {
  rm -rf "$stage"
  if [[ -n "$staged_dest" ]]; then rm -rf "$staged_dest"; fi
  if [[ -n "$old_dest" && -d "$old_dest" && ! -e "$dest" ]]; then mv "$old_dest" "$dest"; fi
}
trap cleanup EXIT

app="$stage/MiLoadly.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
if [[ -d gui/Resources ]]; then ditto gui/Resources "$contents/Resources"; fi

swiftc -parse-as-library -O -swift-version 5 -target "$arch-apple-macosx$macos_min" \
  -framework SwiftUI -framework AppKit -framework UniformTypeIdentifiers \
  gui/Models.swift gui/Client.swift gui/Views.swift gui/SettingsPanel.swift gui/ReleaseWatcher.swift gui/MiLoadlyApp.swift \
  -o "$contents/MacOS/MiLoadly"

if [[ -f "$icon_src" ]]; then
  iconset="$stage/AppIcon.iconset"
  mkdir -p "$iconset"
  while read -r name size; do
    sips -z "$size" "$size" "$icon_src" --out "$iconset/$name" >/dev/null
  done <<'SIZES'
icon_16x16.png 16
icon_16x16@2x.png 32
icon_32x32.png 32
icon_32x32@2x.png 64
icon_128x128.png 128
icon_128x128@2x.png 256
icon_256x256.png 256
icon_256x256@2x.png 512
icon_512x512.png 512
icon_512x512@2x.png 1024
SIZES
  iconutil -c icns "$iconset" -o "$contents/Resources/AppIcon.icns"
fi

# No Python installation or runtime required. Build the Rust binaries first if not supplied.
if [[ ! -x "$core_bin" ]]; then (cd rust-core && cargo build --release --locked); fi
if [[ ! -x "$updater_bin" ]]; then (cd rust-updater && cargo build --release --locked); fi
minimum_macos() {
  xcrun vtool -show-build "$1" | awk '
    /^[[:space:]]*minos / { print $2; found = 1; exit }
    /^[[:space:]]*version / { legacy = $2 }
    END { if (!found && legacy != "") print legacy }
  '
}
version_at_most() {
  awk -v a="$1" -v b="$2" 'BEGIN {
    split(a, x, "."); split(b, y, ".")
    exit !((x[1] + 0 < y[1] + 0) || (x[1] + 0 == y[1] + 0 && x[2] + 0 <= y[2] + 0))
  }'
}
for binary in "$core_bin" "$updater_bin" "$engine_bin_dir/sidelight-cli" "$engine_bin_dir/miloadly-probe"; do
  if [[ ! -x "$binary" ]] || ! lipo "$binary" -verify_arch "$arch"; then
    echo "Missing $arch Rust binary: $binary" >&2; exit 2
  fi
  min="$(minimum_macos "$binary")"
  if [[ -z "$min" ]] || ! version_at_most "$min" "$macos_min"; then
    echo "Rust binary requires macOS $min (maximum supported: $macos_min): $binary" >&2; exit 2
  fi
done
app_min="$(minimum_macos "$contents/MacOS/MiLoadly")"
if [[ -z "$app_min" ]] || ! version_at_most "$app_min" "$macos_min"; then
  echo "MiLoadly requires macOS $app_min (maximum supported: $macos_min)" >&2; exit 2
fi
mkdir -p "$contents/Resources/backend/engine/bin" "$contents/Resources/licenses"
cp "$core_bin" "$contents/Resources/backend/miloadly"
cp "$updater_bin" "$contents/Resources/backend/miloadly-updater"
cp "$engine_bin_dir/sidelight-cli" "$engine_bin_dir/miloadly-probe" "$contents/Resources/backend/engine/bin/"
cp "$root/LICENSE" "$contents/Resources/licenses/MiLoadly-GPLv3.txt"
cp "$root/engine/source/LICENSE" "$contents/Resources/licenses/Sidelight-GPLv3.txt"
cp "$root/engine/source/THIRD_PARTY_LICENSES.txt" "$contents/Resources/licenses/Sidelight-THIRD_PARTY_LICENSES.txt"
cp "$root/engine/SOURCE.md" "$contents/Resources/licenses/SOURCE.md"
if [[ -n "${MILOADLY_LICENSE_DIR:-}" && -d "$MILOADLY_LICENSE_DIR" ]]; then ditto "$MILOADLY_LICENSE_DIR" "$contents/Resources/licenses/Rust"; fi

cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>MiLoadly</string>
  <key>CFBundleDevelopmentRegion</key><string>ru</string>
  <key>CFBundleLocalizations</key><array><string>ru</string><string>en</string><string>de</string><string>es</string><string>fr</string></array>
  <key>CFBundleDisplayName</key><string>MiLoadly</string>
  <key>CFBundleIdentifier</key><string>ru.mihaliks.miloadly</string>
  <key>CFBundleExecutable</key><string>MiLoadly</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$short_version</string>
  <key>MiLoadlyReleaseVersion</key><string>$version</string>
  <key>CFBundleVersion</key><string>11</string>
  <key>LSMinimumSystemVersion</key><string>$macos_min</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
PLIST
chmod +x "$contents/MacOS/MiLoadly"
codesign --force --deep --sign - "$app" >/dev/null
codesign --verify --strict --deep "$app"

mkdir -p "$(dirname "$dest")"
staged_dest="$(dirname "$dest")/.MiLoadly.app.new.$$"
if [[ -e "$staged_dest" ]]; then echo "Staging path already exists" >&2; exit 2; fi
ditto "$app" "$staged_dest"
codesign --verify --strict --deep "$staged_dest"
if [[ -e "$dest" ]]; then
  old_dest="$(dirname "$dest")/.MiLoadly.app.old.$$"
  if [[ -e "$old_dest" ]]; then echo "Backup path already exists" >&2; exit 2; fi
  mv "$dest" "$old_dest"
fi
mv "$staged_dest" "$dest"
staged_dest=""
if [[ -n "$old_dest" ]]; then rm -rf "$old_dest"; old_dest=""; fi
echo "Собрано: $dest"
