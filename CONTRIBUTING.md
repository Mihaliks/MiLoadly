# Contributing to MiLoadly

Thanks for helping improve the project. `main` is the release source. New changes go to feature branches based on `develop`, with pull requests and native CI checks before promotion to `main`. Please open an issue before a major architectural change.

## Development

Follow the README build instructions. Product logic and Windows/Linux UI are Rust; the macOS frontend is native SwiftUI. The vendored Sidelight signing engine is kept at its documented upstream version, with local changes under `engine/source`.

Tests must use synthetic device/account fixtures and must not install a real IPA, call Apple with a real account or modify credentials. If you have an authorized physical test setup, report the OS and device class, never the UDID, email, tokens or signing keys. Reproduction steps and before/after screenshots with synthetic data are particularly useful.

Run `cargo test` in each Rust crate and the native build workflow. Keep changes focused, preserve backward-compatible data, and verify that new installations or destructive changes require explicit confirmation. By submitting source you agree to its distribution under GPL-3.0-only.
