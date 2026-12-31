# MiLoadly Desktop (Rust)

Windows and Linux desktop interface; the existing native Swift interface is used on macOS. This crate uses `egui`/`eframe` and native file dialogs and does not embed Python or a webview. All device, signing, account and update operations stay in the Rust backend/updater processes.

## Portable layout

The release packager renames the GUI binary to `MiLoadly.exe` on Windows and `MiLoadly` on Linux. Keep these files together:

```
MiLoadly/                    # writable, user-selected installation directory
  MiLoadly[.exe]
  .miloadly-install          # exactly MiLoadly
  backend/
    miloadly[.exe]
    miloadly-updater[.exe]
    engine/bin/
      sidelight-cli[.exe]
      miloadly-probe[.exe]
```

The `backend` directory intentionally avoids a case-insensitive Windows executable-name collision. Development builds can set `MILOADLY_CLI` to an absolute path to the core executable. Release bundles discover their update helper automatically and check GitHub once on startup; an update is downloaded only after the user chooses the version. The updater, not the GUI, downloads, verifies, stages and replaces the portable installation.

Apple ID sign-in opens the real backend in a terminal, so authentication, hidden password and 2FA entry stay in the signing engine. Linux requires a desktop terminal and native file-dialog portal or dragging files into the window. An installed `usbmuxd` service is needed to discover iPhones on Linux; Windows requires the Apple device communication driver. See the parent project's platform installation notes.

## Build and tests

```
cargo build --locked --release
cargo test --locked
```

The tests render the interface in a synthetic `egui::Context` on narrow/wide windows, in light/dark mode and Russian/English. They do not start a window or access a real Apple account, device, update service or other live state. To launch a local interactive mock manually, run `cargo run --locked -- --fixture fixtures/full-status.json` (fixture mode disables backend actions).

The Windows target includes the app icon in executable resources. The icon is also set as a window icon; it is deliberately not rendered inside the app content.
