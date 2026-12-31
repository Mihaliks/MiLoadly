#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) ext=.exe;; *) ext=;; esac
stage=$(mktemp -d "${TMPDIR:-/tmp}/miloadly-engine.XXXXXX")
trap 'rm -rf "$stage"' EXIT
export CARGO_TARGET_DIR="$stage/target"
if [[ -n "$ext" ]]; then export CARGO_TARGET_DIR="$(cygpath -w "$stage/target")"; fi
export CARGO_PROFILE_RELEASE_DEBUG=false CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
(cd "$root/engine/source" && cargo build --release --locked -p sidelight-cli -p miloadly-probe)
mkdir -p engine/bin
cp "$stage/target/release/sidelight-cli$ext" "$stage/target/release/miloadly-probe$ext" engine/bin/
