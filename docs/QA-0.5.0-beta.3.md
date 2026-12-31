# QA — 0.5.0-beta.3

- 22/22 synthetic integration tests against the native macOS distribution's Rust core, including confirmed-removal, device scope, settings/folder preservation, renewal schedule and zero signing calls during settings changes.
- 6/6 Rust core unit tests; 11/11 Rust desktop headless UI and settings tests; 15/15 Rust updater tests on macOS, including actual signed ZIP extraction and integrity verification.
- SwiftUI compilation, English light/dark and Russian dark off-screen synthetic screenshots, settings popover visually reviewed. No real desktop screen captured.
- Native Apple-silicon bundle built with no Python runtime, ad-hoc signature verified. Local package about 13 MB. Installed macOS app and existing background agent replacement verified (no real phone installation test).
- Earlier CI beta.1 Linux x64 build and synthetic tests succeeded. macOS ARM64 compiled and ran core/updater tests but older Xcode rejected the lipo argument order at packaging; fixed for beta.3. See native workflow and release for actual beta.3 platform results.

**Not manually end-to-end tested on Windows or macOS with a physical iPhone; Linux also requires real device verification.** Apple account login, provisioning, install/renew, device drivers and pairing on actual platforms, notarization and Authenticode are outstanding. No actual user credentials or iPhone data are included in tests or screenshots.
