# Security policy

MiLoadly manages signing credentials and installs code to personal devices. Please do not include passwords, session tokens, device pairing records, UDIDs, signed IPAs or private logs in public issues.

For a suspected vulnerability, use GitHub's private vulnerability reporting on this repository if enabled. If unavailable, open a minimal issue requesting a private reporting channel, without exposing reproduction secrets. Report the affected release and a non-sensitive description. Beta releases may contain unknown defects and should be tested with non-critical apps only.

Update checks fetch release metadata from the canonical `Mihaliks/MiLoadly` GitHub repository. From 0.5.0-beta.6 the updater verifies the release artifact's SHA-256 digest and detached Ed25519 signature and requires consent for the exact offered version. HTTPS and digest verification do not substitute for platform code-signing or an independently signed update manifest. Never disable platform security to install an untrusted build.
