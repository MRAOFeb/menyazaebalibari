"""Read-only diagnostics must work without a display, session bus or live panel."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

APP = "menyazaebalibari"


@unittest.skipUnless(os.environ.get("BAR_BINARY"), "requires a built panel")
class Diagnostics(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.config = root / "config" / APP / "config.toml"
        self.state = root / "run/driftwm/state"
        self.state.parent.mkdir(parents=True)
        self.env = dict(HOME=str(root), XDG_CONFIG_HOME=str(root / "config"),
                        XDG_RUNTIME_DIR=str(root / "run"), LANG="C.UTF-8")

    def diagnose(self, status):
        result = subprocess.run([os.environ["BAR_BINARY"], "--diagnose"], env=self.env,
                                capture_output=True, text=True, timeout=4)
        self.assertEqual(result.returncode, status, result.stdout + result.stderr)
        return result.stdout + result.stderr

    def test_default_settings_and_missing_or_incomplete_state(self):
        report = self.diagnose(1)
        self.assertIn("Default settings", report)
        self.assertIn("No DriftWM IPC", report)
        self.assertFalse(self.config.exists())
        for data in ("", "x=0\ny=0\nzoom=nan\n", "x=0\ny=0\nzoom=1\nwindows=[{"):
            self.state.write_text(data)
            self.assertIn("No DriftWM IPC", self.diagnose(1))

    def test_fallback_reports_layers_without_identifying_windows(self):
        self.config.parent.mkdir(parents=True)
        self.config.write_text('[bar]\nenabled=false\n[minimap]\nvisibility="manual"\n')
        self.state.write_text(
            'x=0\ny=10\nzoom=0.4\n'
            'windows=[{"id":0,"title":"private title","app_id":"private app"}]\n'
            'layers=private layer,menyazaebalibari-desktop-minimap\n')
        report = self.diagnose(0)
        self.assertIn("Saved settings · panel=false compact=false floating=true mode=Manual", report)
        self.assertIn("state file (IPC unavailable)", report)
        self.assertIn("zoom 40.0% · canvas windows=1", report)
        self.assertIn("Reported layers · panel=false floating=true", report)
        self.assertNotIn("private", report)
