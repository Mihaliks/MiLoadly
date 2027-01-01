#!/usr/bin/env bash
# Build reproducible native artifacts from Rust source on the target OS. Does not install anything.
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
version="$(tr -d '\r\n' <VERSION)"
case "$(uname -s)" in
  Darwin) os=macos ; ext="" ;;
  Linux) os=linux ; ext="" ;;
  MINGW*|MSYS*|CYGWIN*) os=windows ; ext=.exe ;;
  *) echo 'Unsupported build platform' >&2; exit 2 ;;
esac
case "$(uname -m)" in
  arm64|aarch64) arch=arm64 ;;
  x86_64|amd64) arch=x64 ;;
  *) echo 'Unsupported build architecture' >&2; exit 2 ;;
esac
output="${MILOADLY_RELEASE_DIR:-$root/dist}"
mkdir -p "$output"; output="$(cd "$output" && pwd)"
stage="$(mktemp -d "${TMPDIR:-/tmp}/miloadly-package.XXXXXX")"
trap 'rm -rf "$stage"' EXIT
# All target outputs remain isolated from the working tree. GitHub Windows path translation is handled by git-bash.
target_posix="${MILOADLY_TARGET_DIR:-$stage/target}"
if [[ "$os" == windows ]]; then
  target_posix="$(cygpath -u "$target_posix")"
  export CARGO_TARGET_DIR="$(cygpath -w "$target_posix")"
else
  export CARGO_TARGET_DIR="$target_posix"
fi
PYTHON_BIN="${PYTHON_BIN:-python3}"
if ! command -v "$PYTHON_BIN" >/dev/null; then PYTHON_BIN=python; fi
export CARGO_PROFILE_RELEASE_DEBUG=false CARGO_INCREMENTAL=0
# The upstream engine defaults to fat LTO/one codegen unit; avoid runner OOM and very long links.
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-false}" CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-16}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
(cd "$root/engine/source" && cargo build --release --locked -p sidelight-cli -p miloadly-probe)
(cd "$root/rust-core" && cargo test --release --locked && cargo build --release --locked)
(cd "$root/rust-updater" && cargo test --release --locked && cargo build --release --locked)
if [[ "$os" != macos ]]; then (cd "$root/rust-gui" && cargo test --release --locked && cargo build --release --locked); fi
binary="$target_posix/release"
# Regression tests use fake phones/accounts and run on POSIX. The distribution contains no Python runtime.
if [[ "$os" != windows && -f tests/test_miloadly.py ]]; then
  MILOADLY_TEST_EXECUTABLE="$binary/miloadly" "$PYTHON_BIN" -m unittest discover -s tests -v
fi
mkdir -p "$stage/licenses"
# Collect SPDX metadata and available full license/notice text for direct and transitive Cargo packages.
for crate in rust-core rust-updater rust-gui; do
  if [[ "$crate" == rust-gui && "$os" == macos ]]; then continue; fi
  (cd "$root/$crate" && cargo metadata --format-version 1 --locked) | "$PYTHON_BIN" "$root/scripts/collect-licenses.py" "$stage/licenses"
done
if [[ "$os" == macos ]]; then
  app="$stage/MiLoadly.app"
  MILOADLY_CORE_BIN="$binary/miloadly" MILOADLY_UPDATER_BIN="$binary/miloadly-updater" MILOADLY_ENGINE_DIR="$binary" MILOADLY_LICENSE_DIR="$stage/licenses" MILOADLY_APP_OUTPUT="$app" scripts/build-app.sh
  codesign --verify --strict --deep "$app"
  name="MiLoadly-$version-$os-$arch.zip"
  ditto -c -k --sequesterRsrc --keepParent "$app" "$stage/$name"
else
  app="$stage/MiLoadly"; mkdir -p "$app/backend/engine/bin" "$app/licenses/Rust"
  # The root path and marker are checked by the updater before atomic replacement.
  printf 'MiLoadly\n' > "$app/.miloadly-install"
  cp "$binary/miloadly-desktop$ext" "$app/MiLoadly$ext"
  cp "$binary/miloadly$ext" "$binary/miloadly-updater$ext" "$app/backend/"
  cp "$binary/sidelight-cli$ext" "$binary/miloadly-probe$ext" "$app/backend/engine/bin/"
  cp LICENSE "$app/licenses/MiLoadly-GPLv3.txt"
  cp engine/source/LICENSE "$app/licenses/Sidelight-GPLv3.txt"
  cp engine/source/THIRD_PARTY_LICENSES.txt "$app/licenses/Sidelight-THIRD_PARTY_LICENSES.txt"
  cp engine/SOURCE.md "$app/licenses/SOURCE.md"
  cp -R "$stage/licenses/." "$app/licenses/Rust/"
  cp README.md "$app/README.md"
  if [[ "$os" == windows ]]; then
    name="MiLoadly-$version-$os-$arch.zip"
    (cd "$stage" && "$PYTHON_BIN" "$root/scripts/archive-windows.py" "$name")
  else
    name="MiLoadly-$version-$os-$arch.tar.gz"
    tar -C "$stage" -czf "$stage/$name" MiLoadly
  fi
fi
test_archive="$stage/$name"
if [[ "$os" == windows ]]; then test_archive="$(cygpath -w "$test_archive")"; fi
(cd "$root/rust-updater" && MILOADLY_TEST_ARCHIVE="$test_archive" cargo test --release --locked actual_ -- --nocapture)
if [[ -e "$output/$name" ]]; then echo "Output exists: $output/$name" >&2; exit 2; fi
cp "$stage/$name" "$output/$name"
"$PYTHON_BIN" "$root/scripts/checksum.py" "$output/$name"
printf 'Artifact: %s\n' "$output/$name"
