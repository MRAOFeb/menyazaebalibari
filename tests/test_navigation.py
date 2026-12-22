"""Check the DriftWM command batch without connecting to the compositor."""
import importlib.util
from pathlib import Path
import sys
import unittest
from unittest import mock

INTEGRATION = Path(__file__).resolve().parents[1] / "integration/driftwm"


def load(name):
    spec = importlib.util.spec_from_file_location(name, INTEGRATION / (name + ".py"))
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


overview = load("overview")
search = load("window-search")


def scene(x=0, zoom=1):
    return {
        "zoom": zoom,
        "outputs": [{"active": True, "camera": [0, 0], "size": [1920, 1080]}],
        "windows": [
            {"id": 31, "is_widget": False, "is_focused": True,
             "position": [x, 0], "size": [501, 401]},
            {"id": 32, "is_widget": True, "is_focused": False,
             "position": [0, 100000], "size": [80, 80]},
        ],
    }


class Overview(unittest.TestCase):
    def test_confirmation_centers_the_current_window_without_using_toggle_history(self):
        state = scene(zoom=0.5)
        state["windows"][0]["id"] = 952
        self.assertEqual(overview.commands(state), [{"Action": "center-window"}])

    def test_small_layout_reserves_the_correct_edge(self):
        for inset in (0, 48, -80, 128):
            actions = overview.commands(scene(), rail=inset)
            self.assertEqual(actions, [{"Zoom": 0.4}, {"Camera": [0.5 + inset / 0.8, -0.5]},
                                       {"Focus": 31}])

    def test_letters_refit_only_when_the_rail_would_cover_a_window(self):
        for sign in (-1, 1):
            state = scene(x=sign * 1600, zoom=0.5)
            self.assertEqual(overview.commands(state, True, 0), [])
            self.assertEqual(overview.commands(state, True, -sign * 70), [])
            self.assertTrue(overview.commands(state, True, sign * 70))

    def test_wide_canvas_delegates_fit_and_keeps_focus(self):
        state = scene(x=10**10)
        state["windows"][1]["is_widget"] = False
        self.assertEqual(overview.commands(state), [{"Zoom": 1}, {"Action": "zoom-to-fit"},
                                                    {"Focus": 31}])

    def test_empty_outputs_or_widgets_alone_are_not_targets(self):
        state = scene()
        state["windows"][0]["is_widget"] = True
        self.assertEqual(overview.commands(state), [])
        state = scene()
        state["outputs"].clear()
        self.assertEqual(overview.commands(state), [])

    def test_window_search_handles_missing_and_small_active_outputs(self):
        for outputs, width, lines in (([], 68, 18),
                                      ([{"active": False, "size": [320, 240]}], 68, 18),
                                      ([{"active": True, "size": [640, 480]}], 40, 9)):
            with self.subTest(outputs=outputs):
                state = scene()
                state["outputs"] = outputs
                with (mock.patch.object(search, "snapshot", return_value=state),
                      mock.patch.object(search, "build_desktop_map", return_value={}),
                      mock.patch.object(search, "project_names", return_value={}),
                      mock.patch.object(search.subprocess, "run") as run):
                    run.return_value.returncode = 1  # Simulate closing Fuzzel.
                    self.assertEqual(search.main(), 0)
                    run.assert_called_once()
                    args = run.call_args.args[0]
                    self.assertEqual(args[0], "fuzzel")
                    self.assertIn(f"--width={width}", args)
                    self.assertIn(f"--lines={lines}", args)

    def test_titles_cannot_create_extra_rows_or_icon_fields(self):
        row = search.window_row({"id": 1, "title": "a\nb\x00icon\x1fc", "app_id": "notes"},
                                {"notes": ("A\nB", "x\0x")}, {})
        self.assertEqual(row.count("\n"), 1)
        self.assertEqual(row.count("\0"), 1)
        self.assertEqual(row.count("\x1f"), 1)


if __name__ == "__main__":
    unittest.main()
