# Changelog

## 0.5.0-beta.9

- Give update requests from a paired iPhone priority over background scans and retry temporary connection failures sooner.
- Check the installed version on the phone before acknowledging an update. Reconnecting after a Wi-Fi interruption can complete a pending request without signing the same app twice.
- Show a short reason when an update needs attention. First installations still require local approval.

## 0.5.0-beta.8

- Optional Mi ID sign-in preloads verified iPhone updates for MiSound, MiDay and MiVoice. Unused managed versions are cleaned up while renewal originals and your own files stay intact.
- Request an update from a paired iPhone or enable automatic installation for existing apps. The first install still needs approval.
- macOS can check again from the top bar, keep a deferred offer visible and update MiLoadly automatically when enabled.

## 0.5.0-beta.7

- Fix Apple ID sign-in after Apple's 1 January 2027 change: the engine now presents the new Mac serial number `C02000010000` when setting up and signing in, so a first sign-in no longer stops with `-20970`.
- Update the bundled Sidelight engine to 1.6.0: retry interrupted Mac set-ups, hold set-up while Apple is busy, show clear sign-in errors, pass over a silent Anisette server after 20 seconds, and refuse apps built for the wrong device kind before signing.
- Support macOS 13 Ventura and Intel (x86_64) builds alongside Apple silicon.
- New app icon in the glossy MiSound style, keeping the download-into-tray mark.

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
