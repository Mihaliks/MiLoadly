# MiLoadly updater (Rust)

Independent native CLI, invoked by the desktop client. No Python or browser runtime is required.

## Check and confirmation contract

```text
miloadly-updater check --current 0.4.0
```

Returns one JSON object (`version`, `tag`, `release_url`, `asset_name`, `bytes`, `sha256`, `mandatory`, `notes`) or `null`. The updater scans bounded pages of published GitHub releases and selects the newest eligible SemVer with a matching asset/checksum. Stable installations are offered stable versions only. Prerelease installations may move to newer versions of their same prerelease channel (for example `0.5.0-beta.1` → `0.5.0-beta.2`) or to a newer stable release. Draft, mismarked, non-newer, and different-channel releases are never offered. Offline or no eligible matching release returns `null`. The client must display the offered version and ask the person before invoking:

Since 0.5.0-beta.6, the exact archive must also have a matching `<archive>.sig` asset containing the base64-encoded Ed25519 signature over the archive bytes. The key is pinned in the client. A release missing this sidecar is skipped. The updater verifies SHA-256 and the detached signature before unpacking. The changes endpoint `https://solutions.mihaliks.ru/api/v1/changes/miloadly/{platform}?from={current}` supplies the notes, target version, minimum, size, hash and signature. A mandatory prompt requires those values to agree with the verified catalog and GitHub assets.

After a GitHub offer is confirmed, the updater consults the fixed HTTPS policy endpoint `https://solutions.mihaliks.ru/api/v1/policy/miloadly/{platform}` (`macos-arm64`, `macos-x64`, `windows-x64`, `linux-x64`) with `{"version":"…","minimum":"…"}` where `minimum` may be empty. `mandatory` is `true` only when `current < minimum <= offer.version`, the offer is the verified GitHub release, and `policy.version` matches the offered version. Missing, offline, or malformed policy responses keep the ordinary optional update behavior. A mandatory client update cannot be dismissed or bypassed: the only actions are updating (with retry on failure) or exiting. Download and installation still use only the verified GitHub asset for the confirmed version.

```text
miloadly-updater apply --current 0.4.0 --version 0.4.1 --target /absolute/install/root --pid 1234
```

The `--version` is the exact version the person accepted. An intervening newer release never substitutes for the confirmed version; if the exact version was withdrawn, reclassified, or has lost its matching asset, the update is refused. `apply` stages and verifies the download before returning `{"started":true,"version":"0.4.1","log_path":"..."}` with exit status 0. The GUI must exit only after this success response; the detached worker waits up to 120 seconds for that PID to disappear. A failure during download leaves the existing app running and unchanged. The worker waits up to five minutes for the background and manual install locks without killing a signing operation.

## Release asset layout

Stable tags are `vX.Y.Z` or `X.Y.Z`; prerelease tags use SemVer, for example `vX.Y.Z-beta.2`, and must be marked prerelease in GitHub. Include the full version (including any prerelease suffix) in exact platform-specific asset names:

- `MiLoadly-X.Y.Z-macos-arm64.zip` / `MiLoadly-X.Y.Z-macos-x64.zip`, enclosing `MiLoadly.app`.
- `MiLoadly-X.Y.Z-windows-x64.zip` (or `windows-arm64.zip`).
- `MiLoadly-X.Y.Z-linux-x64.tar.gz` (or `linux-arm64.tar.gz`).

Portable archives must contain a `MiLoadly/` root with `.miloadly-install` text `MiLoadly`, `MiLoadly(.exe)`, `backend/miloadly(.exe)`, `backend/miloadly-updater(.exe)`, `backend/engine/bin/{sidelight-cli,miloadly-probe}(.exe)`. The Mac equivalent is `Contents/MacOS/MiLoadly` and `Contents/Resources/backend/` in its app bundle. GitHub's release asset SHA-256 digest is preferred; if it is absent, attach an asset-specific checksum named `<exact-archive-name>.sha256` containing one line of `<64-character-hex-hash>  <exact-archive-name>`.

## Security and recovery

The updater cannot accept a user-supplied download URL; it uses only the fixed GitHub repository `Mihaliks/MiLoadly`, HTTPS, exact asset names, strict redirects to GitHub's release hosting domains, bounded download/extraction, and SHA-256 verification. Linux/Windows portable archives cannot contain symlinks, hardlinks or special files. Mac ZIP bundle symlinks are accepted only when relative and resolving within that app. The Mac app must pass strict code-signature verification and match the existing TeamIdentifier if it has one. GitHub trust/digests do not provide an independent publisher signature on Windows/Linux, and an ad-hoc macOS signature is not notarization.

The worker is staged in a private, same-volume `.miloadly-update-*` directory beside the installation, never runs from the directory being replaced, waits until the GUI has exited, sets `~/MiLoadly/State/update-requested` (or `MILOADLY_HOME`), and holds `agent.lock` and `run.lock` through the replacement. macOS and Linux exchange complete directories atomically on filesystems supporting this; other filesystems/Windows use two renames with rollback. The old installation is retained in the hidden stage's `previous/` for recovery, without an additional `.app` path. State and user data remain in their normal external location. The update log is in that stage; a persistent `update-requested` after a machine crash requires checking that no update worker is running before removing the stale marker. The previous installation can be restored manually if the new GUI has a later runtime failure; stop MiLoadly and its agent before doing so. The updater does not elevate privileges or change system configuration.

Run `cargo test --locked` for fixture-based tests of version/platform selection, hash/size checks, archive path/link validation, safe directory exchange/rollback, and the signing-agent pause coordination. Keep `Cargo.lock` in source control.
