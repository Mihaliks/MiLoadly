#!/usr/bin/env bash
# Maintainer command: publish only verified artifacts from a successful main-branch CI run.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# != 2 ]]; then echo "Usage: $0 RUN_ID RELEASE_NOTES.md" >&2; exit 2; fi
run="$1"; notes="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"
: "${MILOADLY_SIGNING_KEY:?Set the path to the release signing key on the signing Mac}"
version="$(tr -d '\r\n' <VERSION)"; tag="v$version"
expected="$(git rev-parse main)"
[[ "$(git rev-parse HEAD)" == "$expected" && "$(gh api repos/Mihaliks/MiLoadly/commits/main --jq .sha)" == "$expected" ]]
[[ -z "$(git status --porcelain -- VERSION scripts/publish-release.sh scripts/sign-release.swift)" ]]
actual="$(gh run view "$run" --json headBranch,headSha,conclusion --jq 'select(.headBranch=="main" and .conclusion=="success")|.headSha')"
[[ "$actual" == "$expected" ]] || { echo 'Run must be successful and match main' >&2; exit 2; }
stage=$(mktemp -d "${TMPDIR:-/tmp}/miloadly-release.XXXXXX"); trap 'rm -rf "$stage"' EXIT
gh run download "$run" -D "$stage"
artifacts=(); archives=()
for platform in macos-arm64 macos-x64 windows-x64 linux-x64; do
  case "$platform" in linux-*) ext=tar.gz ;; *) ext=zip ;; esac
  base="MiLoadly-$version-$platform.$ext"; p="$stage/MiLoadly-$platform/$base"
  [[ -f "$p" && -f "$p.sha256" ]] || { echo "Missing $base" >&2; exit 2; }
  [[ "$(tr -d '\r' <"$p.sha256")" == "$(cd "$(dirname "$p")" && shasum -a 256 "$base")" ]]
  archives+=("$p")
  artifacts+=("$p" "$p.sha256")
done
swift scripts/sign-release.swift "$MILOADLY_SIGNING_KEY" "${archives[@]}"
for p in "${archives[@]}"; do artifacts+=("$p.sig"); done
# CI prepares a private draft. Publish it only if its source and every single byte match.
python3 - "$tag" "$expected" "${artifacts[@]}" <<'PYEND'
import hashlib, json, pathlib, subprocess, sys
tag, commit, *paths = sys.argv[1:]
def check():
    releases=json.loads(subprocess.check_output(["gh","api","repos/Mihaliks/MiLoadly/releases?per_page=100"]))
    release=next(r for r in releases if r["tag_name"] == tag)
    if not release["draft"] or release["target_commitish"] != commit or release["prerelease"] != ("-" in tag):
        sys.exit("Wrong draft or commit")
    hashes={pathlib.Path(p).name: "sha256:"+hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest() for p in paths}
    for asset in release["assets"]:
        if asset["name"] not in hashes or hashes.pop(asset["name"]) != asset["digest"]:
            sys.exit("Unexpected draft asset")
    return hashes
missing=check()
for p in paths:
    if pathlib.Path(p).name in missing:
        if not p.endswith(".sig"): sys.exit("Incomplete CI draft")
        subprocess.run(["gh","release","upload",tag,"-R","Mihaliks/MiLoadly",p],check=True)
if check(): sys.exit("Missing signatures")
PYEND
gh release edit "$tag" -R Mihaliks/MiLoadly --notes-file "$notes" --draft=false
