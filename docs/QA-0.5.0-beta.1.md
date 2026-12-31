# QA — 0.5.0-beta.1

Native Rust backend on macOS ARM64: 20/20 synthetic integration tests (including confirmed GBox removal, locked phone preservation, unauthorized installs and multi-device scope), 3/3 Rust unit tests. Cross-platform Rust GUI: 9/9 tests, including synthetic headless rendering in Russian/English, light/dark, narrow/wide layouts. Rust updater: 11/11 unit tests including exact release/asset matching, SHA-256, path traversal, locking and transactional rollback. Native SwiftUI compilation and synthetic light/dark snapshots verified. Local arm64 .app compiled, ad-hoc signature verified, and release ZIP generated. Windows/Linux/Intel native build verification is provided by GitHub Actions; see the run and release notes for actual outcomes.

No real Apple account, device installation, or signature renewal was used for testing. Physical-device operation, Windows driver and Linux usbmuxd setup, clean-account login, and notarization/Authenticode remain beta release limitations.

Vendored Sidelight source provenance: matched against the upstream pinned GitHub tree; differences limited to Cargo.toml, Cargo.lock, signing command, certificate logic, the two added files for the probe, plus a Git attribute to preserve upstream PEM fixture bytes. No personal account data or private keys outside public upstream test fixtures are included.
