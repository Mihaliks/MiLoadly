"""Static catalog regression tests; no Apple account or real device required."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LANGUAGES = ("ru", "en", "de", "es", "fr")


def catalog(lang):
    path = ROOT / "gui" / "Resources" / f"{lang}.lproj" / "Localizable.strings"
    pairs = [re.fullmatch(r'"(.*)" = "(.*)";', line).groups()
             for line in path.read_text(encoding="utf-8").splitlines() if line]
    if len(dict(pairs)) != len(pairs):
        raise AssertionError(f"Duplicate key in {lang}")
    return dict(pairs)


class LocalizationTests(unittest.TestCase):
    def test_swift_catalogs_cover_the_same_keys_and_format_parameters(self):
        russian = catalog("ru")
        for lang in LANGUAGES:
            translations = catalog(lang)
            self.assertEqual(translations.keys(), russian.keys())
            for key, value in translations.items():
                self.assertTrue(value)
                self.assertEqual(sorted(re.findall(r"%@|%lld", key)),
                                 sorted(re.findall(r"%@|%lld", value)),
                                 (lang, key))

    def test_russian_explanations_remain_russian(self):
        russian = catalog("ru")
        for prefix in ("Сертификат —", "Это число iPhone", "App ID —",
                       "Если в папке IPA"):
            key = next(x for x in russian if x.startswith(prefix))
            self.assertEqual(russian[key], key)
            for lang in LANGUAGES[1:]:
                self.assertNotEqual(catalog(lang)[key], key)
