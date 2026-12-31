# One watched folder, not another complicated signing UI

Set MiLoadly's watched IPA folder in **Settings** to a general development output location. It can hold builds from several projects; bundle identifiers distinguish them. Old files are not moved or deleted when this setting changes. The retained library used for renewals is separate from the watched folder.

## Integration from an IDE, CI, or AI coding assistant

1. Build your IPA on an authorized Apple development environment. The build tool remains responsible for creating a compatible IPA.
2. Add it with `miloadly add /absolute/path/build.ipa`, or atomically copy a fully written IPA straight to the watched folder. Check the directory with `miloadly settings --json`.
3. For an app's first install, let the user choose the exact device and confirm the installation in MiLoadly. If the user explicitly authorizes a CLI install, use `miloadly install --device DEVICE_UDID BUNDLE_ID`. Do not guess a destination when several devices are known.
4. For subsequent builds, MiLoadly detects the new version. If the owner opted into Auto-update, existing apps on an available iPhone can be updated automatically; otherwise wait for explicit user approval. Do not enable the switch on their behalf without their decision.
5. Verify the result with `miloadly status --json`; do not equate approval or a queued job with installation success. The owner's Apple account and device must be available.

Settings can also be scripted explicitly:

```sh
miloadly settings --json
miloadly settings --language en --renew-mode before_3_days
miloadly settings --renew-mode daily --renew-hour 6
miloadly settings --apps-dir '/absolute/path/to/IPA-builds'
```

Never paste account credentials or pairing files into a prompt, or send Apple ID/device identifiers, raw logs or signed IPAs to an external AI service. MiLoadly does not require an AI service. Agents use its local CLI and can receive only the relevant fields they need.
