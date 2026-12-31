<div align="center">
  <img src="gui/Assets/AppIcon.png" width="108" alt="MiLoadly icon">
  <h1>MiLoadly</h1>
  <p><strong>Sideload your own iOS apps. Keep them signed. Know your limits.</strong></p>
  <p>A small, open-source desktop companion for iPhone owners.</p>
  <a href="https://github.com/Mihaliks/MiLoadly/releases"><img alt="Downloads" src="https://img.shields.io/github/v/release/Mihaliks/MiLoadly?include_prereleases&style=flat-square&label=download"></a>
  <a href="https://github.com/Mihaliks/MiLoadly/actions/workflows/build.yml"><img alt="Native builds" src="https://github.com/Mihaliks/MiLoadly/actions/workflows/build.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square"></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-native-orange?style=flat-square">
  <br><br>
  <a href="https://github.com/Mihaliks/MiLoadly/releases"><b>Download</b></a> · <a href="README.ru.md">Русский</a> · <a href="CONTRIBUTING.md">Contribute</a> · <a href="https://github.com/Mihaliks/MiLoadly/issues">Report an issue</a>
</div>

> **Public beta:** We are shipping a small, testable native installer rather than claiming perfect Apple-device compatibility. Check the release notes for verified builds and current limitations. Use your own trusted apps, devices and Apple account.

<div align="center">
  <img src="docs/screenshots/macos-light.png" alt="MiLoadly account limits, IPA queue and devices" width="820">
  <p><sub>macOS preview with synthetic data</sub></p>
</div>

## Why MiLoadly?

You should not have to guess how long your signatures last, how many App IDs you have left, or which device an IPA is being sent to.

- **A transparent dashboard.** See certificates, registered devices and App IDs separately, with explanations of each Apple quota.
- **A real IPA queue.** Drop files, import several at once, choose a device, explicitly approve installation. New artifacts are content-addressed so renewal never silently signs a changed file.
- **Renew before expiry.** Keep app signing current when the paired iPhone is reachable. Optional auto-update only updates apps already installed on that device; brand-new installations still require consent.
- **Device and account awareness.** See signed apps, profile expiry and the selected Apple team. A confirmed manual removal disappears from installed apps; failed/offline queries preserve the last known state rather than inventing a removal.
- **Native, local and open.** Rust core, native SwiftUI on macOS, Rust desktop client for Windows/Linux. No bundled Python runtime. Your IPAs and local state remain on your computer.
- **Updates from GitHub.** The app checks official stable releases at launch and offers a verified update. It installs only after your confirmation for that exact version.

## Get started

Download the native artifact for your platform from [GitHub Releases](https://github.com/Mihaliks/MiLoadly/releases). The release notes list the artifacts that actually passed build verification; a planned platform is not an available download.

| Platform | Package | Device connection |
| --- | --- | --- |
| macOS 14+ (Apple silicon / Intel) | `.zip` → `MiLoadly.app` | USB or paired Wi-Fi |
| Windows x64 | portable `.zip` | Apple's supported device driver / pairing service |
| Linux x64 | portable `.tar.gz` | running `usbmuxd` service and device permissions |

1. Extract the complete archive. On macOS move `MiLoadly.app` to Applications; on Windows/Linux keep the whole `MiLoadly` directory together. Run the app from a location you own and can write to.
2. Add your Apple account. The signing engine handles secure interactive login and 2FA; the app does not collect the password.
3. Connect and unlock your iPhone, accept the trust prompt, and enable Developer Mode if required by iOS.
4. Click **Add IPA**, choose the destination device and **Install selected**. Enable the background agent for unattended renewals when you are signed in.

Beta macOS binaries are ad-hoc signed, not notarized. Windows binaries are not yet Authenticode-signed. Run only a release you trust and verify its SHA-256 checksum. Do not bypass OS security for downloads from unknown sources.

### Understand the limits

| Limit | Meaning |
| --- | --- |
| Certificates | Signing identities for an Apple team. One can sign many apps; limits vary by certificate type. |
| Devices | Registered unique devices for that team, independent of how many apps are installed. |
| App IDs | Unique app and extension identifiers registered for the team. This is separate from the on-device sideload-app limit. |

Apple controls all quotas, profile validity and developer-account restrictions. MiLoadly cannot remove those restrictions. Free Personal Teams typically have short-lived profiles; paid teams have different quotas. The actual account's returned information is shown when available.

## Privacy and security

The signing engine communicates with Apple and its Anisette provider. See [engine/SOURCE.md](engine/SOURCE.md) for the upstream engine, license and data flow. Local state and IPA files live in `~/MiLoadly` by default; session credentials are kept by Sidelight in the platform's user configuration directory. Do not share session tokens, device pairing data, Apple ID, private logs, or signed IPAs. See [SECURITY.md](SECURITY.md).

GitHub updates use HTTPS, select the exact platform build and verify its release checksum. The updater does not run content from an arbitrary URL. The current beta has no independent platform-signed update manifest; that is a separate security improvement from checksum and HTTPS verification.

## Build locally

You need Rust, Cargo, the native compiler/toolchain and platform dependencies described in [Sidelight's build notes](engine/source/BUILDING.md). macOS additionally needs Xcode Command Line Tools; Linux uses the desktop and usbmuxd dependencies. Python is used only by the development regression harness and release packaging tools, not by the distributed application.

```sh
# Native package and tests for the machine doing the build
./scripts/build-platform.sh
```

Components:
- `rust-core/` — Rust queue, device reconciliation, app signing orchestration, state and CLI.
- `rust-gui/` — cross-platform Rust desktop frontend.
- `rust-updater/` — Rust release checker and verified self-updater.
- `gui/` — native SwiftUI macOS frontend.
- `engine/source/` — vendored Sidelight source and `miloadly-probe`; [provenance](engine/SOURCE.md).

See the [contribution guide](CONTRIBUTING.md) and [release checklist](docs/RELEASE-CHECKLIST.md). `main` contains release source; `develop` and feature branches are for development. Tagged builds are distributed through GitHub Releases. This repository's artifacts are intentionally independent of private files or credentials.

## Credits and license

MiLoadly is open source under **GPL-3.0-only**. The Rust signing engine is based on [Sidelight](https://github.com/second-light/Sidelight), whose original notices and corresponding source are included. Third-party license notices accompany native builds. MiLoadly is not affiliated with Apple, Sideloadly or SideStore.

If you find MiLoadly useful, a star or a reproducible issue is a great way to help the project grow.
