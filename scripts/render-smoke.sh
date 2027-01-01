#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# != 5 ]]; then echo "Usage: $0 fixture.json output.png width height light|dark" >&2; exit 2; fi
stage=$(mktemp -d "${TMPDIR:-/tmp}/miloadly-render.XXXXXX")
trap 'rm -rf "$stage"' EXIT
bundle="$stage/Render.app/Contents"
mkdir -p "$bundle/MacOS" "$bundle/Resources"
ditto gui/Resources "$bundle/Resources"
cat > "$bundle/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>render</string><key>CFBundleIdentifier</key><string>ru.mihaliks.miloadly.synthetic-render</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleDevelopmentRegion</key><string>ru</string><key>CFBundleLocalizations</key><array><string>ru</string><string>en</string><string>de</string><string>es</string><string>fr</string></array></dict></plist>
PLIST
swiftc -parse-as-library -O -swift-version 5 -framework AppKit -framework SwiftUI \
  gui/Models.swift gui/Client.swift gui/Views.swift gui/SettingsPanel.swift gui/ReleaseWatcher.swift gui/SmokeRender.swift -o "$bundle/MacOS/render"
"$bundle/MacOS/render" "$@"
