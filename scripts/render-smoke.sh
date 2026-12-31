#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# != 5 ]]; then echo "Usage: $0 fixture.json output.png width height light|dark" >&2; exit 2; fi
stage=$(mktemp -d "${TMPDIR:-/tmp}/miloadly-render.XXXXXX")
trap 'rm -rf "$stage"' EXIT
swiftc -parse-as-library -O -swift-version 5 -framework AppKit -framework SwiftUI \
  gui/Models.swift gui/Client.swift gui/Views.swift gui/SmokeRender.swift -o "$stage/render"
"$stage/render" "$@"
