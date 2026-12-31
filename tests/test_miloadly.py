#!/usr/bin/env python3
import base64
import hashlib
import shutil
import datetime as dt
import json
import os
import plistlib
import subprocess
import sys
import tempfile
import time
import unittest
import zipfile
from pathlib import Path

PROJECT = Path(__file__).resolve().parent.parent
SCRIPT = PROJECT / "miloadly.py"

FAKE_PROBE = r'''#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
home = Path(os.environ["MILOADLY_HOME"])
cmd = sys.argv[1]
if cmd == "devices":
    data = json.loads((home / "fake_devices.json").read_text()) if (home / "fake_devices.json").exists() else []
    print(json.dumps(data))
elif cmd == "installed":
    udid = sys.argv[sys.argv.index("--udid") + 1]
    bundles = [sys.argv[i + 1] for i, a in enumerate(sys.argv) if a == "--bundle"]
    phone = json.loads((home / "fake_phone.json").read_text()) if (home / "fake_phone.json").exists() else {}
    apps = phone.get(udid, {})
    unreachable = json.loads((home / "fake_unreachable.json").read_text()) if (home / "fake_unreachable.json").exists() else False
    if unreachable:
        print(json.dumps({"udid": udid, "apps": {b: None for b in bundles}, "errors": ["device locked"]}))
    else:
        print(json.dumps({"udid": udid, "apps": {b: apps.get(b) for b in bundles}, "errors": []}))
elif cmd == "contents":
    udid = sys.argv[sys.argv.index("--udid") + 1]
    p = home / "fake_contents.json"
    if not p.exists():
        sys.exit(2)
    data = json.loads(p.read_text())
    if "apps" not in data:
        data = data.get(udid)
    if not data:
        sys.exit(2)
    print(json.dumps(data))
elif cmd == "account":
    p = home / "fake_account.json"
    if not p.exists():
        sys.exit(2)
    print(p.read_text())
else:
    sys.exit(2)
'''

FAKE_ENGINE = r'''#!/usr/bin/env python3
import datetime as dt, json, os, plistlib, sys, time, zipfile
from pathlib import Path
home = Path(os.environ["MILOADLY_HOME"])
args = sys.argv[1:]
if args[0] == "account":
    if len(args) >= 3 and args[1] == "switch":
        accts_path = Path(os.environ["MILOADLY_SIDELIGHT_DIR"]) / "accounts.json"
        data = json.loads(accts_path.read_text())
        email = args[2]
        if email not in (data.get("accounts") or {}):
            print("account not found", file=sys.stderr)
            sys.exit(1)
        data["selected_account"] = email
        accts_path.write_text(json.dumps(data))
        print("switched", email)
        sys.exit(0)
    print("account list", json.dumps(sorted((json.loads((Path(os.environ["MILOADLY_SIDELIGHT_DIR"]) / "accounts.json").read_text()).get("accounts") or {}).keys())))
    sys.exit(0)
assert args[0] == "sign"
pkg = Path(args[args.index("--package") + 1])
udid = args[args.index("--udid") + 1]
out = Path(args[args.index("--output") + 1])
accts_path = Path(os.environ["MILOADLY_SIDELIGHT_DIR"]) / "accounts.json"
accts = json.loads(accts_path.read_text())
selected = accts.get("selected_account") or ""
team = str(((accts.get("accounts") or {}).get(selected) or {}).get("team_id") or "TEAM123456")
logp = home / "fake_engine.log"
with logp.open("a") as f:
    f.write(json.dumps({"pkg": str(pkg), "udid": udid, "time": time.time(), "account": selected, "team": team}) + "\n")
with zipfile.ZipFile(pkg) as z:
    name = [n for n in z.namelist() if n.endswith(".app/Info.plist")][0]
    info = plistlib.loads(z.read(name))
version = str(info["CFBundleShortVersionString"]); build = str(info.get("CFBundleVersion", "0"))
signed_id = str(info["CFBundleIdentifier"]) + "." + team
info["CFBundleIdentifier"] = signed_id
expiry = dt.datetime.now(dt.timezone.utc) + dt.timedelta(days=7)
prof = plistlib.dumps({"Name": "fake", "TeamIdentifier": [team], "ExpirationDate": expiry,
    "Entitlements": {"application-identifier": team + "." + signed_id}})
app_prefix = [n for n in zipfile.ZipFile(pkg).namelist() if n.endswith(".app/Info.plist")][0].rsplit("/", 1)[0] + "/"
with zipfile.ZipFile(out, "w") as z:
    z.writestr(app_prefix + "Info.plist", plistlib.dumps(info))
    z.writestr(app_prefix + "embedded.mobileprovision", b"cmsjunk" + prof + b"junk")
phone = json.loads((home / "fake_phone.json").read_text()) if (home / "fake_phone.json").exists() else {}
phone.setdefault(udid, {})[signed_id] = f"{build} {version}"
(home / "fake_phone.json").write_text(json.dumps(phone))
print("installed", signed_id, version)
'''

BID = "ru.mihaliks.miday.next.ios"
SIGNED = BID + ".TEAM123456"
UDID = "00008130-TEST"
PNG_1X1 = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/lQn6WQAAAABJRU5ErkJggg==")


def make_ipa(path: Path, bundle_id: str, version: str, build: str = "1", name: str = "MiDay",
             icon_png: bytes | None = None) -> None:
    info = {"CFBundleIdentifier": bundle_id, "CFBundleShortVersionString": version, "CFBundleVersion": build,
            "CFBundleDisplayName": name, "CFBundleName": name, "CFBundleExecutable": name}
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w") as z:
        z.writestr(f"Payload/{name}.app/Info.plist", plistlib.dumps(info))
        z.writestr(f"Payload/{name}.app/{name}", b"binary")
        if icon_png is not None:
            z.writestr(f"Payload/{name}.app/AppIcon60x60@3x.png", icon_png)


class MiLoadlyFlowTests(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="miloadly-test-"))
        self.home = self.tmp / "home"
        (self.home / "State").mkdir(parents=True)
        (self.home / "fake_probe").write_text(FAKE_PROBE)
        (self.home / "fake_engine").write_text(FAKE_ENGINE)
        os.chmod(self.home / "fake_probe", 0o755)
        os.chmod(self.home / "fake_engine", 0o755)
        self.sidelight = self.tmp / "sidelight"
        self.sidelight.mkdir()
        (self.sidelight / "accounts.json").write_text(json.dumps({"selected_account": "u@example.com",
            "accounts": {"u@example.com": {"email": "u@example.com", "adsid": "x", "team_id": "TEAM123456"}}}))
        os.chmod(self.sidelight / "accounts.json", 0o600)
        (self.home / "fake_devices.json").write_text(json.dumps([
            {"udid": UDID, "name": "Test iPhone", "transport": "wifi:192.168.1.5"}]))
        self.env = os.environ.copy()
        self.env.update({
            "MILOADLY_HOME": str(self.home),
            "MILOADLY_ENGINE_CLI": str(self.home / "fake_engine"),
            "MILOADLY_ENGINE_PROBE": str(self.home / "fake_probe"),
            "MILOADLY_LOG": str(self.tmp / "miloadly.log"),
            "MILOADLY_SIDELIGHT_DIR": str(self.sidelight),
            "MILOADLY_NO_UI": "1",
        })
        self.apps = self.home / "Apps"

    def run_miloadly(self, *args):
        executable = os.environ.get("MILOADLY_TEST_EXECUTABLE") or str(PROJECT / "rust-core/target/debug/miloadly")
        command = [executable]
        p = subprocess.run([*command, *args], env=self.env, capture_output=True, text=True, timeout=30)
        return p

    def state(self):
        return json.loads((self.home / "State/state.json").read_text())

    def save_state(self, st):
        (self.home / "State/state.json").write_text(json.dumps(st))

    def engine_calls(self):
        p = self.home / "fake_engine.log"
        if not p.exists():
            return []
        return [json.loads(l) for l in p.read_text().splitlines() if l.strip()]

    def logtext(self):
        p = self.tmp / "miloadly.log"
        return p.read_text() if p.exists() else ""

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_targeted_install_never_uses_another_connected_phone(self):
        other = "00008130-OTHER"
        make_ipa(self.apps / "Demo.ipa", BID, "1.0")
        (self.home / "fake_devices.json").write_text(json.dumps([
            {"udid": UDID, "name": "First", "transport": "usb"},
            {"udid": other, "name": "Second", "transport": "usb"},
        ]))
        result = self.run_miloadly("install", BID)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(len(self.engine_calls()), 0)
        result = self.run_miloadly("install", "--device", other, BID)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual([x["udid"] for x in self.engine_calls()], [other])

    def test_auto_update_does_not_restore_manually_removed_app(self):
        make_ipa(self.apps / "Demo.ipa", BID, "1.0")
        self.run_miloadly("install", BID)
        self.assertEqual(len(self.engine_calls()), 1)
        self.run_miloadly("auto-update", "on")
        (self.home / "fake_phone.json").write_text(json.dumps({UDID: {}}))
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 1)
        self.assertIn(BID, self.state()["pending"])

    def test_confirmed_removed_app_disappears_but_locked_phone_keeps_last_known(self):
        make_ipa(self.apps / "Demo.ipa", BID, "1.0")
        self.assertEqual(self.run_miloadly("install", BID).returncode, 0)
        self.assertEqual(len(self.engine_calls()), 1)
        (self.home / "fake_phone.json").write_text(json.dumps({UDID: {}}))
        (self.home / "fake_unreachable.json").write_text("true")
        locked = json.loads(self.run_miloadly("status", "--json", "--refresh").stdout)
        self.assertIn(BID, [a["bundle_id"] for a in locked["devices"][0]["apps"]])
        self.assertFalse(locked["devices"][0]["verified"])
        (self.home / "fake_unreachable.json").write_text("false")
        removed = json.loads(self.run_miloadly("status", "--json", "--refresh").stdout)
        self.assertNotIn(BID, [a["bundle_id"] for a in removed["devices"][0]["apps"]])
        self.assertTrue(removed["devices"][0]["verified"])
        self.assertEqual(len(self.engine_calls()), 1, "refresh must never reinstall")
        self.assertEqual(removed["apps"][0]["status"], "ready", "IPA queue is separate")

    def test_unmanaged_deleted_app_refreshes_even_without_account(self):
        self.set_accounts({}, "")
        contents = {"udid": UDID, "apps": [{"bundle_id":"com.example.gbox","name":"GBox","version":"1.0"}], "profiles": []}
        p = self.home / "fake_contents.json"
        p.write_text(json.dumps(contents))
        data = json.loads(self.run_miloadly("status", "--json", "--refresh").stdout)
        self.assertEqual([a["name"] for a in data["devices"][0]["apps"]], ["GBox"])
        contents["apps"] = []; p.write_text(json.dumps(contents))
        data = json.loads(self.run_miloadly("status", "--json", "--refresh").stdout)
        self.assertEqual(data["devices"][0]["apps"], [])
        self.assertEqual(len(self.engine_calls()), 0)

    def test_settings_folder_switch_preserves_original_files(self):
        old = self.apps / "Original.ipa"; make_ipa(old, BID, "1.0")
        custom = self.tmp / "Shared Builds"; custom.mkdir()
        result = self.run_miloadly("settings", "--language", "en", "--apps-dir", str(custom), "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        changed = json.loads(result.stdout)
        self.assertEqual(changed["language"], "en")
        self.assertEqual(Path(changed["apps_dir"]), custom.resolve())
        self.assertTrue(old.exists())
        self.assertNotIn(BID, self.run_miloadly("apps").stdout)
        new = self.tmp / "New.ipa"; make_ipa(new, "com.example.second", "2.0")
        self.assertEqual(self.run_miloadly("add", str(new)).returncode, 0)
        self.assertEqual(len(list(custom.glob("*.ipa"))), 1)
        status = json.loads(self.run_miloadly("status", "--json").stdout)
        self.assertEqual(Path(status["settings"]["apps_dir"]), custom.resolve())
        reset = self.run_miloadly("settings", "--reset-apps-dir", "--json")
        self.assertEqual(reset.returncode, 0, reset.stderr)
        self.assertEqual(Path(json.loads(reset.stdout)["apps_dir"]).resolve(), self.apps.resolve())
        self.assertTrue(old.exists()); self.assertEqual(len(list(custom.glob("*.ipa"))), 1)
        self.assertEqual(len(self.engine_calls()), 0)

    def test_all_ui_languages_persist_through_status(self):
        for language in ("ru", "en", "de", "es", "fr", "system"):
            result = self.run_miloadly("settings", "--language", language, "--json")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout)["language"], language)
            state = json.loads(self.run_miloadly("status", "--json").stdout)
            self.assertEqual(state["settings"]["language"], language)
        self.assertNotEqual(self.run_miloadly("settings", "--language", "xx").returncode, 0)
        self.assertEqual(len(self.engine_calls()), 0)

    def test_settings_renewal_schedule_does_not_sign_or_enable_renewal(self):
        make_ipa(self.apps / "Demo.ipa", BID, "1.0")
        self.assertEqual(self.run_miloadly("install", BID).returncode, 0)
        self.run_miloadly("auto-renew", "off")
        result = self.run_miloadly("settings", "--renew-mode", "before_3_days", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["renew_mode"], "before_3_days")
        rec = self.state()["devices"][UDID]["apps"][BID]
        self.assertAlmostEqual(rec["next_refresh"], rec["profile_expiry"] - 3*86400, delta=120)
        self.assertFalse(self.state()["auto_renew"])
        result = self.run_miloadly("settings", "--renew-mode", "daily", "--renew-hour", "6", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["renew_hour"], 6)
        self.assertEqual(len(self.engine_calls()), 1, "settings never sign anything")

    def test_multi_import_preserves_same_name_and_build(self):
        a, b = self.tmp / "a.ipa", self.tmp / "b.ipa"
        make_ipa(a, "com.example.one", "1.0", "1", "Same")
        make_ipa(b, "com.example.two", "1.0", "1", "Same")
        result = self.run_miloadly("add", str(a), str(b))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(list(self.apps.glob("*.ipa"))), 2)
        result = self.run_miloadly("apps")
        self.assertIn("com.example.one", result.stdout)
        self.assertIn("com.example.two", result.stdout)
        self.assertEqual(self.run_miloadly("add", str(a)).returncode, 0)
        self.assertEqual(len(list(self.apps.glob("*.ipa"))), 2)
        self.assertFalse(list(self.apps.glob("*.part")))

    def test_invalid_bundle_and_partial_batch_are_safe(self):
        good, bad = self.tmp / "good.ipa", self.tmp / "bad.ipa"
        make_ipa(good, "com.example.valid", "1.0")
        make_ipa(bad, "..", "1.0")
        result = self.run_miloadly("add", str(good), str(bad))
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(len(list(self.apps.glob("*.ipa"))), 1)
        self.assertFalse(list(self.apps.glob("*.part")))

    def test_ipa_index_is_reused_and_invalidates_changed_bytes(self):
        ipa = self.apps / "Demo.ipa"
        make_ipa(ipa, BID, "1.0", icon_png=b"abc")
        self.assertEqual(self.run_miloadly("apps").returncode, 0)
        cache = self.home / "State/ipa-index.json"
        first = json.loads(cache.read_text())[str(ipa)]["info"]["sha256"]
        stamp = cache.stat().st_mtime_ns
        self.assertEqual(self.run_miloadly("apps").returncode, 0)
        self.assertEqual(stamp, cache.stat().st_mtime_ns)
        old = ipa.stat()
        make_ipa(ipa, BID, "1.0", icon_png=b"def")
        os.utime(ipa, ns=(old.st_atime_ns, old.st_mtime_ns))
        self.assertEqual(self.run_miloadly("apps").returncode, 0)
        now = json.loads(cache.read_text())[str(ipa)]["info"]["sha256"]
        self.assertNotEqual(first, now)
        self.assertEqual(now, hashlib.sha256(ipa.read_bytes()).hexdigest())

    def test_calendar_refreshes_only_due_originals_on_chosen_device(self):
        make_ipa(self.apps / "Original.ipa", BID, "1.0", "1")
        self.assertEqual(self.run_miloadly("install", BID).returncode, 0)
        make_ipa(self.apps / "Update.ipa", BID, "2.0", "2")
        self.run_miloadly("auto-update", "on")
        self.run_miloadly("auto-renew", "off")
        inventory = self.home / "fake_contents.json"
        def report(days):
            inventory.write_text(json.dumps({"apps": [{"bundle_id": SIGNED, "name": "MiDay",
                "version": "1.0", "profile_expiry": time.time() + days * 86400}]}))
        report(5)
        self.assertNotEqual(self.run_miloadly("renew-soon", "--device", UDID).returncode, 0)
        report(2)
        self.assertNotEqual(self.run_miloadly("renew-soon", "--device", "offline").returncode, 0)
        data = json.loads(self.run_miloadly("status", "--json", "--refresh").stdout)
        device = data["devices"][0]
        self.assertTrue(device["preflight"]["trusted"])
        self.assertTrue(device["apps"][0]["renew_soon"])
        self.assertTrue(device["apps"][0]["expires_text"])
        result = self.run_miloadly("renew-soon", "--device", UDID)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(self.engine_calls()), 2)
        self.assertEqual(self.state()["devices"][UDID]["apps"][BID]["version"], "1.0")
        self.assertFalse(self.state()["auto_renew"])

    def test_renewal_refuses_modified_library_ipa(self):
        make_ipa(self.apps / "Original.ipa", BID, "1.0", "1")
        result = self.run_miloadly("install", BID)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(self.engine_calls()), 1)
        state = self.state()
        rec = state["devices"][UDID]["apps"][BID]
        lib = Path(rec["library_ipa"])
        make_ipa(lib, BID, "1.0", "1", icon_png=b"changed")
        rec["next_refresh"] = 0
        self.save_state(state)
        self.assertEqual(self.run_miloadly("run").returncode, 0)
        self.assertEqual(len(self.engine_calls()), 1, "never sign different bytes as a renewal")

    def test_parse_version_and_ipa(self):
        make_ipa(self.apps / "App-1.2.ipa", "com.example.app", "1.2.0", "7", "App")
        make_ipa(self.apps / "App-1.10.ipa", "com.example.app", "1.10.0", "8", "App")
        make_ipa(self.apps / "App-1.9.ipa", "com.example.app", "1.9.0", "9", "App")
        out = self.run_miloadly("apps")
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertIn("1.10.0", out.stdout)
        self.assertNotIn("1.9.0", out.stdout)

    def test_updates_require_approval_and_daily_renewal(self):
        make_ipa(self.apps / "MiDay-0.1.2.ipa", BID, "0.1.2", "1")
        # first sight: no auto-install, only a pending question
        r = self.run_miloadly("run")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(len(self.engine_calls()), 0, r.stdout)
        st = self.state()
        self.assertIn(BID, st["pending"])
        self.assertEqual(st["pending"][BID]["version"], "0.1.2")
        # approve installs immediately
        r = self.run_miloadly("approve", "MiDay")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(len(self.engine_calls()), 1, r.stdout)
        st = self.state()
        rec = st["devices"][UDID]["apps"][BID]
        self.assertEqual(rec["version"], "0.1.2")
        self.assertEqual(rec["signed_bundle_id"], SIGNED)
        self.assertGreater(rec["profile_expiry"], time.time() + 6 * 86400)
        self.assertLess(rec["next_refresh"], time.time() + 2 * 86400)  # daily renewal, not 3 days before
        self.assertGreater(rec["next_refresh"], time.time() + 0.9 * 86400)
        self.assertNotIn(BID, st.get("pending", {}))
        # second pass: nothing
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 1)
        # new version: again asks first, does not install on its own
        make_ipa(self.apps / "MiDay-0.2.0.ipa", BID, "0.2.0", "2")
        r = self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 1, r.stdout)
        self.assertEqual(self.state()["pending"][BID]["version"], "0.2.0")
        self.run_miloadly("approve", BID)
        self.assertEqual(len(self.engine_calls()), 2)
        rec = self.state()["devices"][UDID]["apps"][BID]
        self.assertEqual(rec["version"], "0.2.0")
        # daily renewal due: renews the installed 0.2.0 copy from the library, even with a newer pending 0.3.0
        make_ipa(self.apps / "MiDay-0.3.0.ipa", BID, "0.3.0", "3")
        st = self.state()
        rec = st["devices"][UDID]["apps"][BID]
        rec["next_refresh"] = time.time() - 10
        rec["last_attempt"] = time.time() - 100
        self.save_state(st)
        r = self.run_miloadly("run")
        st = self.state()
        self.assertEqual(st["pending"][BID]["version"], "0.3.0")  # update still waiting for approval
        self.assertEqual(st["devices"][UDID]["apps"][BID]["version"], "0.2.0")  # renewal did not update version
        calls = self.engine_calls()
        self.assertEqual(len(calls), 3, r.stdout)
        self.assertIn("0.2.0_2", calls[-1]["pkg"])  # library old version, not Apps/0.3.0
        rec = st["devices"][UDID]["apps"][BID]
        self.assertEqual(rec["last_result"], "renewed")
        self.assertGreater(rec["next_refresh"], time.time() + 0.9 * 86400)
        # dismiss 0.3.0: stays pending but no new install
        self.run_miloadly("dismiss", "MiDay")
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 3)
        self.assertEqual(self.state()["dismissed"][BID], self.state()["pending"][BID]["key"])

    def test_expiry_warning_at_one_day_and_offline(self):
        make_ipa(self.apps / "MiDay-0.1.2.ipa", BID, "0.1.2", "1")
        self.run_miloadly("approve", "MiDay")
        st = self.state()
        rec = st["devices"][UDID]["apps"][BID]
        rec["profile_expiry"] = time.time() + 20 * 3600
        rec["next_refresh"] = rec["profile_expiry"] + 999  # not due yet
        rec["warned_expiry"] = 0
        self.save_state(st)
        # phone unplugged: local countdown still warns once
        (self.home / "fake_devices.json").write_text("[]")
        self.run_miloadly("run")
        st = self.state()
        rec = st["devices"][UDID]["apps"][BID]
        self.assertEqual(rec["warned_expiry"], rec["profile_expiry"])
        self.assertIn("перестанет работать", self.logtext())
        self.run_miloadly("status")
        out = self.run_miloadly("status")
        self.assertIn("подпись до", out.stdout)
        self.assertIn("20 ч", out.stdout)
        # no duplicate warning on next pass
        before = self.logtext().count("перестанет работать")
        self.run_miloadly("run")
        self.assertEqual(self.logtext().count("перестанет работать"), before)

    def test_adopts_already_installed_same_version_and_wifi_label(self):
        make_ipa(self.apps / "MiDay.ipa", BID, "0.1.2", "1")
        (self.home / "fake_phone.json").write_text(json.dumps({UDID: {SIGNED: "1 0.1.2"}}))
        r = self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 0, r.stdout)
        rec = self.state()["devices"][UDID]["apps"][BID]
        self.assertEqual(rec["last_result"], "adopted")
        self.assertLess(rec["next_refresh"], time.time() + 2 * 86400)
        out = self.run_miloadly("status")
        self.assertIn("по Wi-Fi", out.stdout)
        self.assertIn("192.168.1.5", out.stdout)

    def test_unreachable_and_no_account(self):
        make_ipa(self.apps / "App.ipa", "com.example.app", "1.0", "1")
        (self.home / "fake_unreachable.json").write_text("true")
        r = self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 0, r.stdout)
        (self.home / "fake_unreachable.json").unlink()
        (self.sidelight / "accounts.json").unlink()
        r = self.run_miloadly("run")
        self.assertIn("need_login", r.stdout)
        self.assertEqual(len(self.engine_calls()), 0)

    def test_status_json_accounts_switch_and_auto_renew(self):
        make_ipa(self.apps / "MiDay-0.1.2.ipa", BID, "0.1.2", "1")
        accounts = {
            "selected_account": "u@example.com",
            "accounts": {
                "u@example.com": {"email": "u@example.com", "team_id": "TEAM123456"},
                "second@example.com": {"email": "second@example.com", "team_id": "TEAM654321", "token": "secret"},
            },
        }
        (self.sidelight / "accounts.json").write_text(json.dumps(accounts))
        r = self.run_miloadly("status", "--json")
        self.assertEqual(r.returncode, 0, r.stderr)
        data = json.loads(r.stdout)
        self.assertEqual(data["selected_account"], "u@example.com")
        self.assertEqual([a["email"] for a in data["accounts"]], ["second@example.com", "u@example.com"])
        self.assertTrue(any(a["selected"] and a["team"] == "TEAM123456" for a in data["accounts"]))
        self.assertNotIn("secret", r.stdout)
        self.assertTrue(data["login_needed"] is False and data["auto_renew"] is True)
        self.assertEqual(data["apps"][0]["bundle_id"], BID)
        self.assertEqual(data["apps"][0]["status"], "ready")
        self.assertTrue(data["agent_running"] in (True, False))

        r = self.run_miloadly("switch", "second@example.com")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(json.loads((self.sidelight / "accounts.json").read_text())["selected_account"], "second@example.com")
        r = self.run_miloadly("switch", "nobody@example.com")
        self.assertEqual(r.returncode, 2)

        # Auto-renew off: due signature is not renewed by a normal pass, but manual renew still works (Wi-Fi/one device).
        self.run_miloadly("approve", "MiDay")
        self.assertEqual(len(self.engine_calls()), 1)
        self.run_miloadly("status", "--json")
        st = self.state()
        self.assertIn("days_left", json.loads(self.run_miloadly("status", "--json").stdout)["devices"][0]["apps"][0])
        rec = st["devices"][UDID]["apps"][BID]
        rec["next_refresh"] = time.time() - 10
        self.save_state(st)
        r = self.run_miloadly("auto-renew", "off")
        self.assertEqual(r.returncode, 0, r.stderr)
        data = json.loads(self.run_miloadly("status", "--json").stdout)
        self.assertFalse(data["auto_renew"])
        self.assertEqual(data["apps"][0]["status"], "installed")
        self.assertEqual(data["devices"][0]["online"], True)
        self.assertEqual(data["devices"][0]["transport"], "wifi:192.168.1.5")
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 1)
        r = self.run_miloadly("renew")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(len(self.engine_calls()), 2)
        st = self.state()
        rec = st["devices"][UDID]["apps"][BID]
        self.assertGreater(rec["next_refresh"], time.time() + 0.9 * 86400)
        # Turn auto-renew back on: next due renewal runs by itself.
        self.run_miloadly("auto-renew", "on")
        st = self.state()
        rec = st["devices"][UDID]["apps"][BID]
        rec["next_refresh"] = time.time() - 10
        self.save_state(st)
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 3)
        self.assertTrue(self.state()["auto_renew"])

    def test_install_selected_apps_in_one_command(self):
        make_ipa(self.apps / "MiDay-0.1.2.ipa", BID, "0.1.2", "1")
        make_ipa(self.apps / "Other-1.0.ipa", "com.example.other", "1.0", "1", "Other")
        r = self.run_miloadly("install", "MiDay", "Other")
        self.assertEqual(r.returncode, 0, r.stderr)
        st = self.state()
        installed = st["devices"][UDID]["apps"]
        self.assertIn(BID, installed)
        self.assertIn("com.example.other", installed)
        self.assertEqual(len(self.engine_calls()), 2, r.stdout)
        r = self.run_miloadly("install", "Missing")
        self.assertEqual(r.returncode, 2)

    def set_accounts(self, accounts, selected):
        (self.sidelight / "accounts.json").write_text(json.dumps({
            "selected_account": selected,
            "accounts": {email: {"email": email, "team_id": team} for email, team in accounts.items()},
        }))

    def test_auto_update_is_separate_and_off_by_default(self):
        make_ipa(self.apps / "MiDay-1.0.ipa", BID, "1.0", "1")
        self.run_miloadly("approve", "MiDay")
        self.assertEqual(len(self.engine_calls()), 1)
        data = json.loads(self.run_miloadly("status", "--json").stdout)
        self.assertFalse(data["auto_update"])
        self.assertTrue(data["auto_renew"])
        # new release: still waits for an explicit yes while auto-update is off
        make_ipa(self.apps / "MiDay-2.0.ipa", BID, "2.0", "2")
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 1)
        self.assertEqual(self.state()["pending"][BID]["version"], "2.0")
        # auto-update on: an already installed app updates without asking
        r = self.run_miloadly("auto-update", "on")
        self.assertIn("включено", r.stdout)
        self.assertTrue(json.loads(self.run_miloadly("status", "--json").stdout)["auto_update"])
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 2)
        self.assertEqual(self.state()["devices"][UDID]["apps"][BID]["version"], "2.0")
        # brand-new app is not installed automatically even with auto-update on
        make_ipa(self.apps / "Other-1.0.ipa", "com.example.other", "1.0", "1", "Other")
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 2)
        self.assertIn("com.example.other", self.state()["pending"])
        # auto-renew and auto-update are independent
        self.run_miloadly("auto-renew", "off")
        make_ipa(self.apps / "MiDay-3.0.ipa", BID, "3.0", "3")
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 3)
        self.assertEqual(self.state()["devices"][UDID]["apps"][BID]["version"], "3.0")
        st = self.state()
        st["devices"][UDID]["apps"][BID]["next_refresh"] = time.time() - 10
        self.save_state(st)
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 3, "auto-renew is off: no renewal")
        self.run_miloadly("auto-renew", "on")
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 4)
        r = self.run_miloadly("auto-update", "off")
        self.assertIn("выключено", r.stdout)
        self.assertFalse(json.loads(self.run_miloadly("status", "--json").stdout)["auto_update"])

    def test_two_phones_two_accounts_renew_with_bound_accounts(self):
        self.set_accounts({"u@example.com": "TEAM123456", "v@example.com": "TEAM654321"}, "u@example.com")
        udid_a = "00008130-AAA"
        udid_b = "00008130-BBB"
        make_ipa(self.apps / "MiDay-1.0.ipa", BID, "1.0", "1")
        (self.home / "fake_devices.json").write_text(json.dumps([{"udid": udid_a, "name": "iPhone A", "transport": "usb"}]))
        self.run_miloadly("approve", "MiDay")
        st = self.state()
        self.assertEqual(st["devices"][udid_a]["apps"][BID]["account"], "u@example.com")
        self.assertEqual(st["devices"][udid_a]["apps"][BID]["team"], "TEAM123456")
        # second phone on a second Apple ID
        (self.home / "fake_devices.json").write_text(json.dumps([{"udid": udid_b, "name": "iPhone B", "transport": "usb"}]))
        self.run_miloadly("switch", "v@example.com")
        self.run_miloadly("run")
        self.run_miloadly("approve", "MiDay")
        st = self.state()
        self.assertEqual(st["devices"][udid_b]["apps"][BID]["account"], "v@example.com")
        self.assertEqual(st["devices"][udid_b]["apps"][BID]["team"], "TEAM654321")
        calls = self.engine_calls()
        self.assertEqual([c["account"] for c in calls], ["u@example.com", "v@example.com"])
        self.assertIn(BID + ".TEAM123456", json.loads((self.home / "fake_phone.json").read_text())[udid_a])
        self.assertIn(BID + ".TEAM654321", json.loads((self.home / "fake_phone.json").read_text())[udid_b])
        # both phones online, current selected account v: each renewal must use its bound Apple ID
        (self.home / "fake_devices.json").write_text(json.dumps([
            {"udid": udid_a, "name": "iPhone A", "transport": "usb"},
            {"udid": udid_b, "name": "iPhone B", "transport": "wifi:10.0.0.2"},
        ]))
        st = self.state()
        for udid in (udid_a, udid_b):
            rec = st["devices"][udid]["apps"][BID]
            rec["next_refresh"] = 0
            rec["retry_after"] = 0
        self.save_state(st)
        before = len(calls)
        self.run_miloadly("run")
        new_calls = self.engine_calls()[before:]
        self.assertEqual(len(new_calls), 2)
        by_udid = {c["udid"]: c for c in new_calls}
        self.assertEqual(by_udid[udid_a]["account"], "u@example.com")
        self.assertEqual(by_udid[udid_b]["account"], "v@example.com")
        self.assertEqual(json.loads((self.sidelight / "accounts.json").read_text())["selected_account"], "v@example.com")
        st = self.state()
        self.assertEqual(st["devices"][udid_a]["apps"][BID]["account"], "u@example.com")
        self.assertEqual(st["devices"][udid_b]["apps"][BID]["account"], "v@example.com")

    def test_adopt_existing_copy_binds_team_account(self):
        self.set_accounts({"u@example.com": "TEAM123456", "v@example.com": "TEAM654321"}, "u@example.com")
        make_ipa(self.apps / "MiDay-1.0.ipa", BID, "1.0", "1")
        (self.home / "fake_phone.json").write_text(json.dumps({UDID: {BID + ".TEAM654321": "1 1.0"}}))
        self.run_miloadly("run")
        self.assertEqual(len(self.engine_calls()), 0)
        rec = self.state()["devices"][UDID]["apps"][BID]
        self.assertEqual(rec["last_result"], "adopted")
        self.assertEqual(rec["team"], "TEAM654321")
        self.assertEqual(rec["account"], "v@example.com")

    def test_account_limits_reported_in_status_and_limits_command(self):
        now = time.time()
        fake_account = {
            "email": "u@example.com", "team": "TEAM123456", "team_name": "Test Person", "is_free": True,
            "certificates": [
                {"name": "Apple Development: Test", "machine_name": "AltStore", "expires": now + 30 * 86400,
                 "type": {"name": "Apple Development", "max_active": 2}},
                {"name": "iOS Development: Test", "machine_name": "MacBook", "expires": now + 40 * 86400,
                 "type": {"name": "iOS Development", "max_active": 2}},
            ],
            "devices": [{"name": "iPhone", "device_class": "iphone", "udid": UDID, "expires": now + 3 * 86400}],
            "app_ids": [{"identifier": BID + ".TEAM123456", "name": "MiDay"}],
        }
        (self.home / "fake_account.json").write_text(json.dumps(fake_account))
        r = self.run_miloadly("status", "--json", "--refresh")
        self.assertEqual(r.returncode, 0, r.stderr)
        data = json.loads(r.stdout)
        lim = data["limits"]
        self.assertEqual(lim["email"], "u@example.com")
        self.assertTrue(lim["is_free"])
        self.assertEqual(lim["certificates"]["active"], 2)
        self.assertEqual(lim["certificates"]["limit"], 4)
        self.assertEqual(lim["certificates"]["free"], 2)
        self.assertEqual({t["name"]: t["active"] for t in lim["certificates"]["by_type"]},
                         {"Apple Development": 1, "iOS Development": 1})
        self.assertEqual(lim["devices"]["active"], 1)
        self.assertEqual(lim["devices"]["limit"], 3)
        self.assertEqual(lim["devices"]["free"], 2)
        self.assertEqual(lim["app_ids"]["active"], 1)
        self.assertEqual(lim["app_ids"]["limit"], 10)
        self.assertEqual(lim["app_ids"]["free"], 9)
        self.assertIn("u@example.com", self.state()["account_usage"])
        # cached response is enough for normal status calls
        data2 = json.loads(self.run_miloadly("status", "--json").stdout)
        self.assertEqual(data2["limits"]["certificates"]["active"], 2)
        r = self.run_miloadly("limits")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("Сертификаты подписи: 2", r.stdout)
        self.assertIn("Устройства: 1 из 3", r.stdout)
        self.assertIn("App ID: 1 из 10", r.stdout)
        r = self.run_miloadly("status")
        self.assertIn("Лимиты u@example.com", r.stdout)
        self.assertIn("Автообновление приложений: выключено", r.stdout)

    def test_device_contents_icons_and_ipa_icon(self):
        make_ipa(self.apps / "MiDay-1.0.ipa", BID, "1.0", "1", icon_png=PNG_1X1)
        self.run_miloadly("approve", "MiDay")
        now = time.time()
        fake_contents = {
            "udid": UDID, "model": "iPhone 15 Pro", "system": "iOS 26.0", "developer_mode": True,
            "apps": [
                {"bundle_id": SIGNED, "name": "MiDay", "version": "1.0", "profile_expiry": now + 5 * 86400,
                 "icon_base64": base64.b64encode(PNG_1X1).decode()},
                {"bundle_id": "com.example.other.TEAM123456", "name": "Other", "version": "2.0",
                 "profile_expiry": now + 2 * 86400, "icon_base64": base64.b64encode(PNG_1X1).decode()},
            ],
            "profiles": [{"app_id": SIGNED, "team": "Test (TEAM123456)", "name": "p1", "expires": now + 5 * 86400}],
        }
        (self.home / "fake_contents.json").write_text(json.dumps(fake_contents))
        self.run_miloadly("run")
        data = json.loads(self.run_miloadly("status", "--json").stdout)
        dev = data["devices"][0]
        self.assertEqual(dev["model"], "iPhone 15 Pro")
        self.assertEqual(dev["system"], "iOS 26.0")
        self.assertEqual(dev["sideloaded_count"], 2)
        self.assertEqual(dev["sideloaded_limit"], 3)
        self.assertEqual(dev["profiles_count"], 1)
        apps = {a["bundle_id"]: a for a in dev["apps"]}
        self.assertIn(BID, apps)
        self.assertIn("com.example.other.TEAM123456", apps)
        self.assertTrue(apps[BID]["managed"])
        self.assertFalse(apps["com.example.other.TEAM123456"]["managed"])
        for key in (BID, "com.example.other.TEAM123456"):
            icon = apps[key]["icon"]
            self.assertTrue(icon, key)
            self.assertTrue(Path(icon).is_file())
            self.assertEqual(Path(icon).read_bytes()[:8], b"\x89PNG\r\n\x1a\n")
        app = data["apps"][0]
        self.assertTrue(app["icon"])
        self.assertTrue(Path(app["icon"]).is_file())


if __name__ == "__main__":
    unittest.main()
