"""macOS Ventura compatibility contract checks; no Apple account or real device required."""
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class MacOSSupportTests(unittest.TestCase):
    def test_build_app_targets_macos_13_and_accepts_x86_64(self):
        script = (ROOT / "scripts" / "build-app.sh").read_text(encoding="utf-8")
        self.assertIn('macos_min="13.0"', script)
        self.assertIn('arch="${MILOADLY_ARCH:-$(uname -m)}"', script)
        self.assertIn("arm64|x86_64)", script)
        self.assertIn('-target "$arch-apple-macosx$macos_min"', script)
        self.assertIn("<key>LSMinimumSystemVersion</key><string>$macos_min</string>", script)
        self.assertIn("version_at_most", script)
        # x86_64 Rust binaries use LC_VERSION_MIN_MACOSX ("version 10.12").
        self.assertIn('legacy = $2', script)
        self.assertIn('if (!found && legacy != "") print legacy', script)

    def test_readme_documents_macos_13(self):
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        self.assertIn("macOS 13+", readme)
        self.assertNotIn("macOS 14+", readme)


if __name__ == "__main__":
    unittest.main()
