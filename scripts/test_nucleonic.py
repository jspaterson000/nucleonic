import importlib.machinery
import importlib.util
import json
import os
import pty
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from scripts import nucleonic_release

ROOT = Path(__file__).resolve().parent.parent


def load(name):
    loader = importlib.machinery.SourceFileLoader(name.replace("-", "_"), str(ROOT / "contrib" / name))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
    with mock.patch("sys.dont_write_bytecode", True):
        loader.exec_module(module)
    return module


class UsageTests(unittest.TestCase):
    def setUp(self):
        self.usage = load("nucleonic-usage")

    def test_antigravity_quota_uses_the_gemini_group(self):
        def bucket(window, left):
            return {"window": window, "remaining_fraction": left, "reset_time": "2026-12-30T04:26:27Z"}

        payload = {"command": {"data": {"groups": [
            {"name": "Claude and GPT models", "buckets": [bucket("weekly", 0.1)]},
            {"name": "Gemini Models", "buckets": [bucket("weekly", 0.75), bucket("5h", 0.5), bucket("odd", 1)]},
        ]}}}
        entry = self.usage.parse_antigravity_quota(payload, 100)
        self.assertEqual([(w["minutes"], w["used_percent"]) for w in entry["windows"]], [(300, 50.0), (10080, 25.0)])
        self.assertEqual(entry["windows"][0]["resets_at"], 1798604787)
        for bad in (None, {}, {"command": {"data": {"groups": []}}}):
            self.assertIsNone(self.usage.parse_antigravity_quota(bad, 100))

    def test_a_failed_refresh_keeps_the_last_reading(self):
        with tempfile.TemporaryDirectory() as tmp:
            u = self.usage
            u.CACHE_DIR = Path(tmp)
            u.ANTIGRAVITY_CACHE, u.ANTIGRAVITY_LOCK = Path(tmp) / "a.json", Path(tmp) / "a.lock"
            u.ANTIGRAVITY_CACHE.write_text(json.dumps({"provider": "antigravity", "status": "ok", "windows": [{"minutes": 300}]}))
            with mock.patch.object(u, "antigravity_binary", return_value="/usr/bin/false"):
                self.assertEqual(u.refresh_antigravity(), 0)
            kept = json.loads(u.ANTIGRAVITY_CACHE.read_text())
            self.assertEqual((kept["status"], kept["windows"]), ("ok", [{"minutes": 300}]))
            self.assertIn("attempted_at", kept)

    def test_colours_accept_only_hex_values(self):
        with mock.patch.dict(os.environ, {"NUCLEONIC_USAGE_COLORS": "claude=#6db08d, codex=red,junk"}):
            self.assertEqual(self.usage.configured_colors(), {"claude": "#6db08d"})


class TitleTests(unittest.TestCase):
    def test_newest_claude_title_wins_and_new_lines_are_read(self):
        titles = load("nucleonic-titles")
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "s.jsonl"
            path.write_text('{"type":"user"}\n{"type":"ai-title","aiTitle":"First title"}\n')
            with mock.patch.object(titles, "_find_transcript", return_value=path):
                self.assertEqual(titles.claude_own_title("s"), "First title")
                with path.open("a") as handle:
                    handle.write('{"type":"custom-title","customTitle":"My name"}\n{"type":"ai-ti')
                self.assertEqual(titles.claude_own_title("s"), "My name")
                with path.open("a") as handle:
                    handle.write('tle","aiTitle":"Later title"}\n')
                self.assertEqual(titles.claude_own_title("s"), "Later title")

    def test_local_title_skips_contractions(self):
        name = load("nucleonic-name")
        self.assertEqual(name.heuristic_title(["I'm fixing invoice totals"]), "Fixing invoice totals")

    def test_only_one_background_copy_runs(self):
        titles = load("nucleonic-titles")
        with tempfile.TemporaryDirectory() as tmp:
            titles.LOCK_PATH = Path(tmp) / "titles.lock"
            first = titles.acquire_lock()
            self.assertIsNotNone(first)
            self.assertIsNone(titles.acquire_lock())
            first.close()
            again = titles.acquire_lock()
            self.assertIsNotNone(again)
            again.close()


class LauncherTests(unittest.TestCase):
    def run_launch(self, env, settings=""):
        with tempfile.TemporaryDirectory() as home:
            (Path(home) / ".config/nucleonic").mkdir(parents=True)
            (Path(home) / ".config/nucleonic/env").write_text(settings)
            out = subprocess.run(
                ["sh", "-c", f'. "{ROOT}/contrib/launch.sh"; echo "${{NUCLEONIC_CUSTOM_ICONS:-0}} ${{NUCLEONIC_USAGE_COLORS:-none}}"'],
                env={"HOME": home, "PATH": os.environ["PATH"], **env}, capture_output=True, text=True, check=True,
            )
            return out.stdout.strip()

    def test_logos_only_show_in_a_mapped_terminal(self):
        self.assertEqual(self.run_launch({"TERM_PROGRAM": "Apple_Terminal"}), "0 none")
        self.assertEqual(self.run_launch({"TERM_PROGRAM": "iTerm.app", "ITERM_PROFILE": "Default"}), "0 none")
        self.assertEqual(self.run_launch({"TERM_PROGRAM": "iTerm.app", "ITERM_PROFILE": "Nucleonic"}), "1 none")
        self.assertEqual(self.run_launch({"TERM_PROGRAM": "ghostty"}), "0 none")

    def test_personal_settings_are_exported(self):
        self.assertEqual(self.run_launch({}, "NUCLEONIC_CUSTOM_ICONS=1\nNUCLEONIC_USAGE_COLORS='claude=#6db08d'\n"), "1 claude=#6db08d")

    def run_in_iterm(self, permission, settings="", profile="Work"):
        """Run the launcher on a terminal, with a fake `defaults` and a fake interface."""
        with tempfile.TemporaryDirectory() as home:
            home = Path(home)
            profiles = home / "Library/Application Support/iTerm2/DynamicProfiles"
            for folder in (profiles, home / "bin", home / ".config/nucleonic"):
                folder.mkdir(parents=True)
            (profiles / "nucleonic.json").write_text("{}")
            (home / ".config/nucleonic/env").write_text(settings)
            scripts = {
                "defaults": f"echo {permission}" if permission else "exit 1",
                "nucleonic": f'. "{ROOT}/contrib/launch.sh"\necho "[ui $ITERM_PROFILE ${{NUCLEONIC_CUSTOM_ICONS:-0}}]"\nexit 3',
            }
            for name, body in scripts.items():
                (home / "bin" / name).write_text(f"#!/bin/sh\n{body}\n")
                (home / "bin" / name).chmod(0o755)
            master, slave = pty.openpty()
            code = subprocess.run(
                [str(home / "bin/nucleonic")], stdin=slave, stdout=slave, stderr=slave, timeout=20,
                env={"HOME": str(home), "PATH": f"{home}/bin:/usr/bin:/bin",
                     "TERM_PROGRAM": "iTerm.app", "ITERM_PROFILE": profile},
            ).returncode
            out = os.read(master, 4096).decode()
            os.close(slave)
            os.close(master)
        self.assertEqual(code, 3)
        return out.replace("\x1b]1337;SetProfile=", "<").replace("\x07", ">").strip()

    def test_iterm_profile_is_used_only_while_the_interface_is_open(self):
        self.assertEqual(self.run_in_iterm("0"), "<Nucleonic>[ui Nucleonic 1]\r\n<><Work>")

    def test_iterm_profile_needs_permission(self):
        self.assertEqual(self.run_in_iterm(""), "<Nucleonic>[ui Work 0]")
        self.assertEqual(self.run_in_iterm("1"), "[ui Work 0]")

    def test_iterm_profile_switch_can_be_turned_off(self):
        self.assertEqual(self.run_in_iterm("0", "NUCLEONIC_KEEP_ITERM_PROFILE=1\n"), "[ui Work 0]")
        self.assertEqual(self.run_in_iterm("0", profile="Nucleonic"), "[ui Nucleonic 1]")


class ReleaseTests(unittest.TestCase):
    def test_manifest_lists_each_target_and_keeps_old_builds(self):
        with tempfile.TemporaryDirectory() as tmp:
            for target in nucleonic_release.TARGETS:
                (Path(tmp) / f"nucleonic-{target}").write_bytes(target.encode())
            cwd = os.getcwd()
            os.chdir(ROOT)
            try:
                manifest = nucleonic_release.build_manifest(
                    build_id="new", commit="c", built_at="t", notes="- one", asset_dir=Path(tmp),
                    download_base="https://x/new", previous={"builds": {str(i): {} for i in range(40)}},
                )
            finally:
                os.chdir(cwd)
        self.assertEqual(set(manifest["assets"]), set(nucleonic_release.TARGETS))
        self.assertEqual(manifest["channel"], "preview")
        self.assertEqual(len(manifest["builds"]), nucleonic_release.KEPT_BUILDS)
        self.assertIn("new", manifest["builds"])


if __name__ == "__main__":
    unittest.main()
