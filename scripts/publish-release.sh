#!/usr/bin/env bash
# Maintainer command: publish only verified artifacts from a successful main-branch CI run.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# != 2 ]]; then echo "Usage: $0 RUN_ID RELEASE_NOTES.md" >&2; exit 2; fi
run="$1"; notes="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"
version="$(tr -d '\r\n' <VERSION)"; tag="v$version"
expected="$(git rev-parse main)"
actual="$(gh run view "$run" --json headBranch,headSha,conclusion --jq 'select(.headBranch=="main" and .conclusion=="success")|.headSha')"
[[ "$actual" == "$expected" ]] || { echo 'Run must be successful and match main' >&2; exit 2; }
stage=$(mktemp -d "${TMPDIR:-/tmp}/miloadly-release.XXXXXX"); trap 'rm -rf "$stage"' EXIT
gh run download "$run" -D "$stage"
artifacts=()
for platform in macos-arm64 macos-x64 windows-x64 linux-x64; do
  case "$platform" in linux-*) ext=tar.gz ;; *) ext=zip ;; esac
  base="MiLoadly-$version-$platform.$ext"; p="$stage/MiLoadly-$platform/$base"
  [[ -f "$p" && -f "$p.sha256" ]] || { echo "Missing $base" >&2; exit 2; }
  (cd "$(dirname "$p")" && shasum -a 256 -c "$base.sha256")
  artifacts+=("$p" "$p.sha256")
done
flags=(); [[ "$version" == *-* ]] && flags+=(--prerelease)
gh release create "$tag" --target "$expected" --title "MiLoadly $version" --notes-file "$notes" "${flags[@]}" "${artifacts[@]}"
