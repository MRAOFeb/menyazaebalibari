#!/usr/bin/env python3
"""Search the DriftWM canvas through Fuzzel."""

import glob
import json
import os
from pathlib import Path
import subprocess
import sys
import time

sys.dont_write_bytecode = True
from overview import PICK_LIMIT, SEARCH_LAYER, close_letters


def project_names():
    try:
        result = subprocess.run(
            ["busctl", "--user", "--json=short", "call", "org.menyazaebalibari.Bar",
             "/org/menyazaebalibari/Bar", "org.menyazaebalibari.Bar.Navigation", "ProjectNames"],
            capture_output=True, text=True, timeout=0.5, check=True,
        )
        names = json.loads(result.stdout)["data"][0]
        return names if isinstance(names, dict) else {}
    except (OSError, subprocess.SubprocessError, ValueError, TypeError, KeyError, IndexError):
        return {}


def one_line(text):
    # Keep application titles out of fuzzel's NUL-delimited icon metadata.
    return " ".join(text.replace("\0", " ").split())


def window_row(window, desktops, projects):
    app = window.get("app_id") or ""
    title = projects.get(str(window.get("id"))) or window.get("title") or app or f"Window {window.get('id')}"
    if len(title) > 2 and "\u2800" <= title[0] <= "\u28ff" and title[1] == " ":
        title = title[2:]
    desktop_id = app.lower()
    name, icon = desktops.get(desktop_id, (app, app))
    marker = "● " if window.get("is_focused") else "  "
    suffix = f"  [{one_line(name)}]" if name else ""
    return f"{marker}{one_line(title)}{suffix}\0icon\x1f{one_line(icon or 'application-x-executable')}\n"


def build_desktop_map():
    xdg_data = os.environ.get("XDG_DATA_DIRS", "/usr/local/share:/usr/share")
    home = os.environ.get("HOME", "")
    data = os.environ.get("XDG_DATA_HOME") or os.path.join(home, ".local/share")
    dirs = [os.path.join(data, "applications")] + [
        os.path.join(p, "applications") for p in xdg_data.split(":") if p
    ]
    by_id = {}
    for d in dirs:
        if not os.path.isdir(d):
            continue
        for path in glob.glob(os.path.join(d, "*.desktop")):
            try:
                with open(path, "r", encoding="utf-8", errors="ignore") as f:
                    name = None
                    icon = None
                    wm_class = None
                    for line in f:
                        line = line.strip()
                        if line.startswith("Name=") and name is None:
                            name = line[5:]
                        elif line.startswith("Icon=") and icon is None:
                            icon = line[5:]
                        elif line.startswith("StartupWMClass=") and wm_class is None:
                            wm_class = line[15:]
            except OSError:
                continue
            stem = os.path.basename(path)[:-8].lower()
            entry = (name or stem, icon or stem)
            by_id.setdefault(stem, entry)
            if wm_class:
                by_id.setdefault(wm_class.lower(), entry)
            if name:
                by_id.setdefault(name.lower(), entry)
            if icon:
                by_id.setdefault(icon.lower(), entry)
    return by_id


def snapshot():
    res = subprocess.run(
        ["driftwm", "msg", "--json", "state"],
        capture_output=True, text=True, check=True, timeout=1,
    )
    return json.loads(res.stdout)["Ok"]["State"]


def main():
    state = snapshot()
    if SEARCH_LAYER in state.get("layers", ()):
        return 0
    if "menyazaebalibari-window-picker" in state.get("layers", ()):
        # Two exclusive keyboard surfaces can make focus snap back to the
        # old client just as fuzzel returns its selection.
        close_letters()
        for _ in range(20):
            time.sleep(0.015)
            state = snapshot()
            if "menyazaebalibari-window-picker" not in state.get("layers", ()):
                break
        else:
            return 0
    windows = [w for w in state.get("windows", []) if not w.get("is_widget", False)]
    for pin in state.get("pinned", []):
        windows.insert(
            0,
            {
                "id": pin.get("id"),
                "app_id": pin.get("app_id", ""),
                "title": pin.get("title", ""),
                "position": None,
            },
        )
    for fs in state.get("fullscreen", []):
        windows.insert(
            0,
            {
                "id": fs.get("id"),
                "app_id": fs.get("app_id", ""),
                "title": fs.get("title", ""),
                "position": None,
            },
        )
    if not windows:
        return 0

    desktop_map = build_desktop_map()
    projects = project_names()
    fuzzel_input = [window_row(w, desktop_map, projects) for w in windows]
    width, height = next(
        (o["size"] for o in state.get("outputs", ()) if o["active"]), (1920, 1080)
    )

    theme = Path(__file__).with_name("fuzzel.ini")
    proc = subprocess.run(
        [
            "fuzzel",
            *([f"--config={theme}"] if theme.is_file() else []),
            "--dmenu",
            f"--namespace={SEARCH_LAYER}",
            "--prompt=Window ❯ ",
            "--placeholder=Title, project or app",
            f"--width={max(24, min(68, (width - 120) // 13))}",
            f"--lines={max(3, min(18, (height - 140) // 36))}",
            "--minimal-lines",
            "--selection-radius=7",
            "--match-mode=fzf",
            "--counter",
            "--no-run-if-empty",
            "--index",
        ],
        input="".join(fuzzel_input),
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0 or not proc.stdout.strip():
        return 0

    try:
        idx = int(proc.stdout.strip())
        if idx < 0:
            return 0
        target = windows[idx]
    except (ValueError, IndexError):
        return 0

    # DriftWM raises the selected window and moves the camera.
    window_id = target.get("id")
    if isinstance(window_id, int):
        result = subprocess.run(
            ["driftwm", "msg", "focus", "--id", str(window_id)], check=False
        )
        # Focus alone does not zoom into an already visible window.
        if result.returncode == 0 and target.get("position") and state.get("zoom", 1) < PICK_LIMIT:
            current = snapshot()
            if current["zoom"] < PICK_LIMIT and any(
                w.get("id") == window_id and w.get("is_focused") for w in current["windows"]
            ):
                return subprocess.run(
                    ["driftwm", "msg", "action", "center-window"], check=False
                ).returncode
        return result.returncode

    # Fallback for older versions without IDs.
    app_id = target.get("app_id", "")
    if app_id:
        subprocess.run(["driftwm", "msg", "focus", app_id], check=False)
    pos = target.get("position")
    if isinstance(pos, list) and len(pos) == 2:
        subprocess.run(
            ["driftwm", "msg", "camera", str(pos[0]), str(pos[1])],
            check=False,
        )
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (KeyError, OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"driftwm window search: {error}", file=sys.stderr)
        sys.exit(1)
