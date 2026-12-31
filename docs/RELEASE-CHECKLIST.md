# Release checklist

- Build from the exact production commit with a locked Cargo dependency graph on Apple silicon, Intel macOS, Linux and Windows. CI artifacts and sidecar checksums must match the release tag.
- Verify backend tests on synthetic fixtures, including missing apps, failed/offline probes, multiple devices, account limits, unchanged IPA caching, approval binding and renewals. Never use developer credentials in CI.
- Review synthetic screenshots and native GUI compilation; verify physical pairing, free/paid accounts, first login, 2FA, install/update/renew and disconnected/locked device recovery on consented test accounts.
- Exercise update check, exact-version confirmation, checksum rejection, archive traversal rejection, failed download, safe background-agent stop, restart and rollback. Never apply an update to a production installation just to test it.
- Publish only curated source and artifacts; exclude private files, generated target directories and personal IPA files. Preserve upstream corresponding source and notices.
- Beta artifacts are explicitly marked pre-release until physical-device behavior and platform support are verified. Platform code-signing/notarization and independent update signing are release-quality milestones; they are not silently implied by a SHA-256 digest.

The main build prepares a draft. The local publish command checks the exact main commit, matches all draft assets against the CI run, signs the four archives on the signing Mac (`MILOADLY_SIGNING_KEY` is a private file path), and rechecks every digest before publishing. The CI runner has no signing key.
