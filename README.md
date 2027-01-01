<div align="center">
  <img src="gui/Assets/AppIcon.png" width="106" alt="MiLoadly icon" />
  <h1>MiLoadly</h1>
  <h3>One folder. Every build. Your iPhone.</h3>
  <p>A lightweight, open-source sideloading companion for iOS developers and power users.<br>Ship a new IPA to your test device without repeating the same signing routine.</p>
  <a href="https://github.com/Mihaliks/MiLoadly/releases"><img alt="Release" src="https://img.shields.io/github/v/release/Mihaliks/MiLoadly?include_prereleases&style=flat-square&label=download"></a>
  <a href="https://github.com/Mihaliks/MiLoadly/actions/workflows/build.yml"><img alt="Native builds" src="https://github.com/Mihaliks/MiLoadly/actions/workflows/build.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square"></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-native-orange?style=flat-square">
  <a href="https://github.com/Mihaliks/MiLoadly/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/Mihaliks/MiLoadly?style=flat-square"></a>
  <br><br>
  <a href="https://github.com/Mihaliks/MiLoadly/releases"><b>⬇ Download MiLoadly</b></a> &nbsp;·&nbsp; <a href="README.ru.md">Русский</a> &nbsp;·&nbsp; <a href="docs/DEVELOPER-WORKFLOW.md">For developers & AI agents</a>
  <br>
  <sub>Built by <a href="https://github.com/Mihaliks">@Mihaliks</a></sub>
  <br><br>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/macos-dark.png">
    <img src="docs/screenshots/macos-light.png" alt="MiLoadly's compact desktop with account limits, app queue and devices" width="820">
  </picture>
  <br><sub>Native macOS interface · synthetic example data</sub>
</div>

> [!IMPORTANT]
> **Public beta — not manually end-to-end tested on Windows or macOS with a physical iPhone.** The same physical-device verification is outstanding on Linux. We have run automated tests, native macOS build/smoke checks and CI compilation; those do not prove real login, pairing, install, update or renewal on a real phone. Check each release's build results, use non-critical test apps first, and report bugs. No notarization or Windows Authenticode signing yet.

## From a new build to your device

<table>
  <tr><td align="center"><b>① Build</b><br><sub>Your IDE, CI, script or AI agent</sub></td><td align="center">→</td><td align="center"><b>② Drop an IPA</b><br><sub>One watched folder for all projects</sub></td><td align="center">→</td><td align="center"><b>③ MiLoadly</b><br><sub>Sign, install, update and renew</sub></td><td align="center">→</td><td align="center"><b>④ Test on iPhone</b><br><sub>Choose your paired device</sub></td></tr>
</table>

**A single local IPA library for every app you develop.** No more hunting through Downloads, moving files into separate signing tools, or forgetting which build is installed. Set the watched folder to your shared build-output directory; MiLoadly detects the latest version per bundle ID and retains the exact approved original for renewal. The storage is local, not a cloud-sync claim.

### Designed for development with AI

Give your coding assistant a repeatable, command-line workflow instead of asking it to click around a sideloading tool:

```bash
# Any coding assistant or build pipeline can add a new build.
miloadly add ./dist/MyApp.ipa

# Structured status for the assistant (no passwords or session tokens).
miloadly status --json

# The first install requires your explicit approval and a device target.
miloadly install --device DEVICE_UDID com.example.myapp
```

Once an app is installed, **optional auto-update** can install later builds from the watched folder when the chosen iPhone is available. You focus on the next change, not the signing workflow. New apps still require approval; the auto-update switch is off by default. See the [developer and AI-agent guide](docs/DEVELOPER-WORKFLOW.md) for a safe integration recipe.

## Everything that matters, in one window

|  | Feature | Why it matters |
|:--:|:--|:--|
| 📁 | **Unified IPA folder** | Import via drag-and-drop or CLI. Multiple projects, multiple builds, one source of truth. |
| ↻ | **Automatic renewal** | Choose adaptive, daily, or expiry-based renewal; an optional daily time. |
| ⎋ | **Device-aware installs** | Choose a paired iPhone; approvals bind the exact IPA and device. Confirmed deletions disappear. |
| ◎ | **Visible Apple quotas** | Certificates, registered devices and App IDs are explained separately. |
| ⌁ | **Accounts & signatures** | Track signing accounts, installed versions, expiry and device connectivity. |
| ⚙ | **Your workflow, your settings** | Change language, renewal timing and the watched folder without moving your existing files. |
| ↓ | **GitHub release updates** | Check for newer official releases at startup and verify the selected artifact before updating. |

<div align="center">
  <img src="docs/screenshots/settings.png" alt="MiLoadly settings: language, renewal schedule, and watched IPA folder" width="390">
  <br><sub>Choose when signatures renew and where your builds live.</sub>
</div>

### Small by design

Rust for the entire signing orchestration, state, updater and cross-platform desktop client; native SwiftUI for macOS. No Electron and no bundled Python runtime. The local Apple-silicon beta archive is about 13 MB. Actual release sizes are displayed on GitHub.

## Download & first launch

Choose your platform on [GitHub Releases](https://github.com/Mihaliks/MiLoadly/releases). Only published, verified build artifacts are downloads; a planned platform is not an available package.

| Platform | Package | Device connection |
| --- | --- | --- |
| macOS 13+ Ventura or newer (Apple silicon / Intel) | `.zip` → `MiLoadly.app` | USB or paired Wi-Fi |
| Windows x64 | portable `.zip` | Apple's supported device driver / pairing service |
| Linux x64 | portable `.tar.gz` | running `usbmuxd` service and device permissions |

1. Extract the complete archive. On macOS move `MiLoadly.app` to Applications; on Windows/Linux keep the whole `MiLoadly` directory together. Use a location you own and can write to.
2. Add your Apple account. The signing engine handles secure interactive login and 2FA.
3. Connect and unlock your iPhone, approve the trust prompt, and enable Developer Mode if required by iOS.
4. Click **Add IPA**, choose the destination device and **Install**. Enable the background agent for unattended renewals.
5. Open **Settings** to choose your IPA folder, auto-renew timing, and system, English, Russian, German, Spanish or French interface language.

Beta macOS binaries are ad-hoc signed, not notarized. Windows binaries are not yet Authenticode-signed. Run only a release you trust and verify its SHA-256 checksum. Do not bypass OS security for downloads from unknown sources.

## Understand the three Apple limits

| Limit | Meaning |
| --- | --- |
| Certificates | Signing identities for an Apple team. One can sign many apps; limits vary by certificate type. |
| Devices | Registered unique devices for that team, independent of how many apps are installed. |
| App IDs | Unique app and extension identifiers registered for the team. This is separate from the on-device sideload-app limit. |

Apple controls all quotas, profile validity and account restrictions. MiLoadly cannot remove those restrictions. Free Personal Teams typically have short-lived profiles; paid teams have different quotas. The actual account's returned information appears when available.

## Privacy & security

The open-source signing engine communicates with Apple and its Anisette provider. See [engine/SOURCE.md](engine/SOURCE.md) for provenance and data flow. Local state and retained IPA files live in `~/MiLoadly` by default; the watched folder is configurable, and Sidelight retains session credentials in the platform's user configuration directory. The CLI status can contain account names and device identifiers, so do not post raw status or logs publicly. MiLoadly does not embed an AI service or send your IPA to a language model.

The updater checks the canonical GitHub repository over HTTPS, selects the exact platform archive, and verifies its SHA-256 digest and detached Ed25519 signature (from 0.5.0-beta.6). Stable users receive stable releases; beta users can receive newer betas or a stable release. Updates require your confirmation for the specific offered version. HTTPS and digest verification do not substitute for independent publisher signing. See [SECURITY.md](SECURITY.md).

## Build & contribute

Install Rust/Cargo and the native compiler/toolchain and platform dependencies described in [Sidelight's build notes](engine/source/BUILDING.md). macOS additionally needs Xcode Command Line Tools; Linux uses the desktop and usbmuxd dependencies. Python is used by development tests and packaging tools only, never by the distributed application.

```sh
./scripts/build-platform.sh
```

- `rust-core/` — queue, device reconciliation, app signing orchestration, settings, state and CLI.
- `rust-gui/` — Rust desktop frontend for Windows/Linux.
- `rust-updater/` — release checker and verified self-updater.
- `gui/` — native SwiftUI macOS frontend.
- `engine/source/` — vendored Sidelight source and `miloadly-probe`; [provenance](engine/SOURCE.md).

Read [CONTRIBUTING.md](CONTRIBUTING.md), [CHANGELOG.md](CHANGELOG.md), [release checklist](docs/RELEASE-CHECKLIST.md) and [report an issue](https://github.com/Mihaliks/MiLoadly/issues). `main` contains release source; `develop` and feature branches are for development. Tagged builds are distributed through GitHub Releases after successful native CI.

## Credits & license

Made by [Mihaliks](https://github.com/Mihaliks). Distributed under **GPL-3.0-only**, powered by [Sidelight](https://github.com/second-light/Sidelight), whose original notices and corresponding source are included. Third-party license notices accompany native builds. MiLoadly is not affiliated with Apple, Sideloadly or SideStore.

If MiLoadly makes your workflow easier, give the repository a ⭐ or share a reproducible issue to help it improve.
