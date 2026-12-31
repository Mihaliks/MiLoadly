# Changelog

## 0.5.0-beta.6

- Show device readiness and actionable guidance before install on macOS, Windows and Linux.
- Sort signatures by expiry. Renew just the selected device’s managed apps due within 72 hours, preserving their original IPA versions.
- Show update notes and size. Require detached Ed25519 archive signatures for subsequent updates.
- Consult Solutions for release policy. An update becomes mandatory only when its version, digest and signature match the published target.

## 0.5.0-beta.4

- Localize explanations, popovers, settings and common status messages in both native frontends.
- Add German, Spanish and French alongside English, Russian and system language.
- Fix a platform-sensitive timestamp comparison in the settings regression test.

## 0.5.0-beta.3

- Compact settings for language, renewal timing (adaptive/daily/3-day/1-day, optional hour), and watched IPA folder. Existing files are not moved or deleted.
- Cross-platform UI honors backend preferences and includes locale selection.
- Developer workflow and AI-agent CLI documentation, fresh screenshots, explicit physical-device testing disclaimer.
- Fix older Xcode lipo argument ordering and verify real release archives in CI.

## 0.5.0-beta.2

- Denser adaptive two-column macOS dashboard and tighter Rust frontend.
- Beta channel update selection; stable users stay on stable releases.
- Confirmed removal regression tests and safer release archive smoke checks.

## 0.5.0-beta.1

- Rust application core, cross-platform GUI, native SwiftUI macOS frontend.
- Device-aware installation approvals, accurate display of confirmed removals and last known device state.
- Simpler app icon, clearer IPA import, explanatory quota popovers and auto-update help.
- Native release artifacts and verified GitHub release update checks after user confirmation.
- Public development workflow, build matrix, contribution and security guidelines.

This is a beta. See the release notes for the exact tested platforms and remaining physical-device verification.
