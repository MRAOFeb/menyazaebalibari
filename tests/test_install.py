"""Black-box tests use a temporary HOME. Set BAR_BINARY to test a real build."""
import contextlib
import io
import os
import shutil
from pathlib import Path
import stat
import subprocess
import tempfile
import tomllib
import unittest
from unittest import mock

from scripts import install as installer

ROOT = Path(__file__).resolve().parents[1]
APP = "menyazaebalibari"


class Installer(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.home = root / "Guest home – test"
        self.config = root / 'cfg "two"'
        self.state = root / "state"
        self.data = root / "data"
        self.desktop = self.data / "applications" / f"{APP}-settings.desktop"
        self.exe = self.home / ".local/bin" / APP
        self.wm = self.config / "driftwm/config.toml"
        self.panel = self.config / APP / "config.toml"
        self.example = self.panel.parent / "driftwm/config.toml"
        self.binary = os.environ.get("BAR_BINARY")
        if not self.binary:
            self.binary = root / "fixture"
            self.binary.write_text(f'#!/bin/sh\necho "{APP} 0.test"\n')
            self.binary.chmod(0o755)
        self.env = dict(HOME=str(self.home), PATH=os.environ["PATH"],
                        XDG_CONFIG_HOME=str(self.config), XDG_STATE_HOME=str(self.state),
                        XDG_DATA_HOME=str(self.data), XDG_RUNTIME_DIR=str(root), LANG="C.UTF-8")

    def run_installer(self, *args, fail=False):
        p = subprocess.run([ROOT / "install.sh", *args], env=self.env, capture_output=True,
                           timeout=20, text=True)
        self.assertEqual(p.returncode != 0, fail, p.stdout + p.stderr)
        return p.stdout + p.stderr

    def install(self, profile, *args, fail=False):
        return self.run_installer("--profile", profile, "--binary", self.binary, *args, fail=fail)

    def test_dry_run_does_not_write_or_compile(self):
        output = self.run_installer("--dry-run", "--profile", "full")
        self.assertIn("target/installer", output)
        self.assertIn("eclipse.png", output)
        self.assertFalse(any(p.exists() for p in (self.home, self.state, self.config)))

    def test_minimal_never_creates_a_driftwm_setup(self):
        self.install("minimal")
        self.assertTrue(os.access(self.exe, os.X_OK))
        self.assertFalse(tomllib.loads(self.panel.read_text())["overview"]["enabled"])
        self.assertFalse(self.example.exists())
        self.assertFalse(self.wm.parent.exists())
        self.assertIn(f'Exec="{self.exe}" --settings', self.desktop.read_text())
        if shutil.which("desktop-file-validate"):
            subprocess.run(["desktop-file-validate", self.desktop], check=True)
        self.assertIn("Already up to date", self.install("minimal"))
        self.run_installer("--rollback", "--dry-run")
        self.assertTrue(self.exe.is_file())
        self.run_installer("--rollback")
        self.assertFalse(self.panel.exists())
        self.assertFalse(self.desktop.exists())
        self.assertFalse(self.exe.exists())
        self.run_installer("--rollback", fail=True)

    def test_minimap_is_a_standalone_profile_and_a_portable_preset(self):
        self.install("minimap")
        preset = self.panel.parent / "presets/Minimap only.toml"
        self.assertEqual(preset.read_bytes(), self.panel.read_bytes())
        self.assertEqual(self.panel.read_bytes(), (ROOT / "profiles/minimap.toml").read_bytes())
        self.assertFalse(tomllib.loads(self.panel.read_text())["bar"]["enabled"])
        self.assertFalse(self.wm.parent.exists())
        self.assertFalse(self.example.parent.exists())
        self.install("minimap", "--replace-driftwm", fail=True)
        self.run_installer("--rollback")
        self.assertFalse(preset.exists())
        self.assertFalse(self.panel.exists())

    def test_fresh_driftwm_profiles_use_portable_display_and_keyboard_defaults(self):
        for profile, flags in (("spatial", []), ("full", ["--profile", "full"])):
            with self.subTest(profile=profile):
                self.run_installer("--binary", self.binary, *flags)
                self.assertEqual(self.panel.read_bytes(), (ROOT / f"profiles/{profile}.toml").read_bytes())
                self.assertEqual(self.wm.read_bytes(), self.example.read_bytes())
                config = tomllib.loads(self.wm.read_text())
                self.assertEqual(config["outputs"], [
                    {"name": "*", "mode": "1920x1080", "scale": 1.0}
                ])
                self.assertEqual(config["input"]["keyboard"]["layout"], "us")
                self.assertEqual(config["mod_key"], "super")
                self.assertEqual(config["autostart"], [f'"$HOME/.local/bin/{APP}"'])
                self.assertEqual("background" in config, profile == "full")
                self.run_installer("--rollback")
                self.assertFalse(self.wm.exists())

    def test_spatial_preserves_user_preferences(self):
        self.wm.parent.mkdir(parents=True)
        self.wm.write_text("# private\n")
        self.panel.parent.mkdir()
        self.panel.write_text("[bar]\nwidth=60\n")
        self.install("spatial")
        self.assertEqual(self.wm.read_text(), "# private\n")
        self.assertEqual(self.panel.read_text(), "[bar]\nwidth=60\n")
        sample = tomllib.loads(self.example.read_text())
        self.assertEqual(sample["zoom"]["interact_min"], 0.501)
        self.assertNotIn("background", sample)
        self.assertTrue(self.example.with_name("overview.py").is_file())
        self.assertTrue(self.example.with_name("window-search.py").is_file())
        self.run_installer("--rollback")
        self.assertEqual(self.wm.read_text(), "# private\n")
        self.assertEqual(self.panel.read_text(), "[bar]\nwidth=60\n")

    def test_full_links_assets_with_escaped_xdg_paths(self):
        self.install("full")
        self.assertEqual(self.wm.read_bytes(), self.example.read_bytes())
        bg = tomllib.loads(self.wm.read_text())["background"]
        self.assertEqual(Path(bg["path"]).read_bytes(), (ROOT / "assets/eclipse.glsl").read_bytes())
        self.assertEqual(Path(bg["texture"]).read_bytes(), (ROOT / "assets/eclipse.png").read_bytes())
        self.assertTrue(self.example.with_name("fuzzel.ini").is_file())

    def test_successive_rollbacks_restore_bytes_and_modes(self):
        self.wm.parent.mkdir(parents=True)
        self.wm.write_text("# local config\n")
        self.wm.chmod(0o640)
        self.install("minimal")
        before = self.panel.read_bytes()
        self.install("full", "--replace-config", "--replace-driftwm")
        self.assertNotEqual(self.panel.read_bytes(), before)
        self.run_installer("--rollback")
        self.assertEqual(self.panel.read_bytes(), before)
        self.assertEqual(self.wm.read_text(), "# local config\n")
        self.assertEqual(stat.S_IMODE(self.wm.stat().st_mode), 0o640)
        self.assertFalse(self.example.exists())
        self.run_installer("--rollback")
        self.assertFalse(self.exe.exists())
        self.assertTrue(self.wm.exists())

    def test_later_edits_and_damaged_backups_stop_the_whole_rollback(self):
        self.wm.parent.mkdir(parents=True)
        self.wm.write_text("original")
        self.install("full", "--replace-driftwm")
        old = self.panel.read_bytes()
        self.panel.write_text("# keep my work")
        self.assertIn("Edited since", self.run_installer("--rollback", fail=True))
        self.assertTrue(self.exe.is_file())
        self.assertEqual(self.panel.read_text(), "# keep my work")
        self.assertEqual(self.wm.read_bytes(), self.example.read_bytes())
        self.panel.write_bytes(old)
        backup = next(self.state.glob(f"{APP}/installs/*/driftwm"))
        backup.write_text("broken")
        self.assertIn("Damaged backup", self.run_installer("--rollback", fail=True))
        self.assertTrue(self.exe.is_file())

    def test_keep_edits_skips_only_modified_files(self):
        self.install("minimal")
        self.panel.write_text("# modified")
        self.run_installer("--rollback", fail=True)
        self.assertIn("(changed)", self.run_installer("--rollback", "--dry-run", "--keep-edits"))
        self.assertTrue(self.exe.exists())
        self.run_installer("--rollback", "--keep-edits")
        self.assertEqual(self.panel.read_text(), "# modified")
        self.assertFalse(self.desktop.exists())
        self.assertFalse(self.exe.exists())
        self.run_installer("--keep-edits", fail=True)

    def test_replacing_a_dotfile_symlink_is_refused_before_any_install(self):
        self.wm.parent.mkdir(parents=True)
        target = self.config / "managed"
        target.write_text("# dotfiles")
        self.wm.symlink_to(target)
        self.assertIn("symlink", self.install("spatial", "--replace-driftwm", fail=True))
        self.assertFalse(self.exe.exists())
        self.install("spatial")
        self.assertTrue(self.wm.is_symlink())
        self.assertEqual(target.read_text(), "# dotfiles")

    def test_invalid_target_fails_in_preflight(self):
        # An invalid parent causes an I/O error before any backup is applied.
        self.panel.parent.mkdir(parents=True)
        (self.panel.parent / "assets").write_text("conflict")
        self.install("full", fail=True)
        self.assertFalse(self.exe.exists())
        self.assertFalse(self.wm.exists())
        self.assertEqual((self.panel.parent / "assets").read_text(), "conflict")

    def test_interrupted_write_restores_the_binary_and_config(self):
        self.exe.parent.mkdir(parents=True)
        self.exe.write_bytes(b"old")
        self.exe.chmod(0o711)
        with mock.patch.dict(os.environ, self.env, clear=True):
            layout = installer.Layout()
            layout.state.mkdir(parents=True)
            changes = {
                "binary": (installer.read(self.exe), installer.File(b"new", 0o755)),
                "panel": (None, installer.File(b"[bar]", 0o600)),
                "driftwm": (None, installer.File(b"# test", 0o600)),
            }
            original = installer.write

            def broken(path, file):
                if path == self.wm:
                    raise OSError("simulated I/O failure on the last file")
                return original(path, file)

            with (mock.patch.object(installer, "write", side_effect=broken),
                  contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO())):
                with self.assertRaisesRegex(OSError, "last file"):
                    installer.install(layout, changes)
            self.assertEqual(installer.read(self.exe), installer.File(b"old", 0o711))
            self.assertFalse(self.panel.exists())
            self.assertFalse(self.wm.exists())
            self.assertIsNone(installer.latest(layout.state))


if __name__ == "__main__":
    unittest.main()
