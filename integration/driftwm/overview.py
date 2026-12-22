#!/usr/bin/env python3
"""Enter the DriftWM overview, confirm, show letter hints or cancel."""

import fcntl
import json
import os
from pathlib import Path
import socket
import sys
import subprocess
import time

# Same strict comparison as DriftWM's [zoom].interact_min. Its dynamic
# minimum is exactly 0.5 if all windows already fit at native scale.
PICK_LIMIT = 0.501
COMPACT_ZOOM = 0.4
SEARCH_LAYER = "menyazaebalibari-window-search"


def first_press(key):
    # DriftWM repeats spawn actions after 200 ms, then every 40 ms. Do not
    # repeatedly enter and exit while Super+S or Super+H is held down.
    runtime = Path(os.environ["XDG_RUNTIME_DIR"]) / "driftwm"
    display = Path(os.environ["WAYLAND_DISPLAY"]).name
    with (runtime / f".{display}-{key}.press").open("a+") as stamp:
        fcntl.flock(stamp, fcntl.LOCK_EX)
        now = time.monotonic()
        stamp.seek(0)
        try:
            last = float(stamp.read())
        except ValueError:
            last = 0.0
        stamp.truncate(0)
        stamp.write(str(now))
        return not 0 < now - last < 0.24


def navigation(method):
    # The overview must still work while the bar restarts after a rebuild.
    try:
        subprocess.run(
            ["busctl", "--user", "call", "org.menyazaebalibari.Bar", "/org/menyazaebalibari/Bar",
             "org.menyazaebalibari.Bar.Navigation", method],
            timeout=0.65, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        return True
    except (OSError, subprocess.SubprocessError):
        return False


def frame_bounds(windows):
    # IPC centres use integer division before the compositor flips Y.
    left = min(w["position"][0] - w["size"][0] // 2 for w in windows)
    right = max(w["position"][0] + (w["size"][0] + 1) // 2 for w in windows)
    bottom = min(w["position"][1] - (w["size"][1] + 1) // 2 for w in windows)
    top = max(w["position"][1] + w["size"][1] // 2 for w in windows)
    return [(left, right), (bottom, top)]


def commands(state, letters=False, rail=48):
    zoom = state["zoom"]
    if zoom < PICK_LIMIT and not letters:
        # A second zoom-to-fit would restore the entry camera, even if the
        # arrow keys have already selected a different window.
        return [{"Action": "center-window"}]

    windows = [w for w in state["windows"] if not w["is_widget"]]
    output = next((o for o in state.get("outputs", ()) if o["active"]), None)
    if not windows or not output:
        return []
    bounds = frame_bounds(windows)
    size = output["size"]
    left, right = max(-rail, 0), max(rail, 0)
    usable = (size[0] - left - right, size[1])
    if zoom < PICK_LIMIT and all(
        (c - low) * zoom <= extent / 2 - start
        and (high - c) * zoom <= extent / 2 - end
        for (low, high), c, extent, (start, end) in zip(
            bounds, output["camera"], size, ((left, right), (0, 0))
        )
    ):
        # Already in a complete overview. Keep the exact view. A cropped
        # pinch view, on the other hand, could hide the requested letters.
        return []
    # Clear any stale toggle destination in the same dispatch. Fit small
    # layouts directly with the 80 px gutters configured in zoom.fit_padding.
    if all((high - low) * COMPACT_ZOOM <= extent - 160
           for (low, high), extent in zip(bounds, usable)):
        center = [(low + high) / 2 for low, high in bounds]
        # Camera coordinates are in canvas units. Compensate for the bar
        # exactly once here. Native zoom-to-fit already accounts for it.
        center[0] += rail / (2 * COMPACT_ZOOM)
        batch = [{"Zoom": COMPACT_ZOOM}, {"Camera": center}]
    else:
        batch = [{"Zoom": zoom}, {"Action": "zoom-to-fit"}]
    current = next((w for w in windows if w["is_focused"]), None)
    if current is not None:
        # Focus tests the landing view. The window is already in that view,
        # so this keeps focus stable during the flight without recentering.
        batch.append({"Focus": current["id"]})
    return batch


def reply(reader):
    message = json.loads(reader.readline())
    if "Err" in message:
        raise RuntimeError(message["Err"])
    return message["Ok"]


def leave_fullscreen(client, reader, window_id, size):
    # The first inventory after unfullscreen may still have the client's
    # old, monitor-sized buffer. Use its windowed frame once it commits.
    client.sendall(b'{"Zoom":1}\n')
    reply(reader)
    for _ in range(8):
        time.sleep(0.012)
        client.sendall(b'"State"\n')
        state = reply(reader)["State"]
        frame = next((w for w in state["windows"] if w.get("id") == window_id), None)
        if not frame or any(a < b for a, b in zip(frame["size"], size)):
            break
    return state


def picker_action(name, argument):
    subprocess.run(
        ["gdbus", "call", "--session", "--dest", "org.menyazaebalibari.Bar", "--object-path",
         "/org/menyazaebalibari/Bar", "--method", "org.gtk.Actions.Activate", name,
         "[<" + json.dumps(argument) + ">]", "{}"],
        check=True, timeout=2, stdout=subprocess.DEVNULL,
    )


def close_letters():
    picker_action("picker-command", "Close")


def main():
    rail = next((int(arg.split("=", 1)[1]) for arg in sys.argv[1:]
                 if arg.startswith("--rail=")), 48)
    letters = "--hints" in sys.argv[1:]
    cancel = "--cancel" in sys.argv[1:]
    if not first_press("hints" if letters else "cancel" if cancel else "overview"):
        return
    endpoint = os.environ.get("DRIFTWM_SOCKET")
    if not endpoint:
        endpoint = Path(os.environ["XDG_RUNTIME_DIR"]) / "driftwm" / (
            "ipc-" + os.environ["WAYLAND_DISPLAY"] + ".sock"
        )
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.settimeout(1.0)
        client.connect(str(endpoint))
        with client.makefile("rb") as reader:
            client.sendall(b'"State"\n')
            state = reply(reader)["State"]
            if SEARCH_LAYER in state.get("layers", ()):
                return
            if "menyazaebalibari-window-picker" in state.get("layers", ()):
                if not letters and not cancel and navigation("Confirm"):
                    return
                # Release the temporary keyboard layer before handing focus back.
                close_letters()
                if not cancel:
                    return
                for _ in range(20):
                    time.sleep(0.015)
                    client.sendall(b'"State"\n')
                    state = reply(reader)["State"]
                    if "menyazaebalibari-window-picker" not in state.get("layers", ()):
                        break
            if cancel:
                if state["zoom"] < PICK_LIMIT and not navigation("Cancel"):
                    client.sendall(b'{"Action":"center-window"}\n')
                    reply(reader)
                return
            output = next((o for o in state["outputs"] if o["active"]), None)
            if not output:
                return
            fullscreen = next(
                (w for w in state.get("fullscreen", ()) if w["output"] == output["name"]), None
            )
            if not fullscreen and not any(not w["is_widget"] for w in state["windows"]):
                return
            if state["zoom"] >= PICK_LIMIT:
                navigation("Remember")
            if fullscreen:
                state = leave_fullscreen(client, reader, fullscreen.get("id"), output["size"])
                if not any(not w["is_widget"] for w in state["windows"]):
                    return
            batch = commands(state, letters, rail)
            # DriftWM processes complete JSON lines from a single read in order.
            client.sendall(b"".join(json.dumps(cmd).encode() + b"\n" for cmd in batch))
            for _ in batch:
                reply(reader)
            if letters:
                # The panel maps its overlay asynchronously during the zoom.
                for _ in range(40):
                    if state["zoom"] < PICK_LIMIT and "menyazaebalibari-overview" in state.get("layers", ()):
                        picker_action("pick-window", output["name"])
                        return
                    time.sleep(0.02)
                    client.sendall(b'"State"\n')
                    state = reply(reader)["State"]


if __name__ == "__main__":
    try:
        main()
    except (KeyError, OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        print(f"driftwm overview: {error}", file=sys.stderr)
        sys.exit(1)
