"""Exercise the installed panel and standalone map in a disposable DriftWM session."""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import secrets
import select
import shutil
import subprocess as sp
import sys
import tempfile
import time
import tomllib

ROOT = Path(__file__).resolve().parents[1]
APP = "menyazaebalibari"
WINDOWS = """
import gi
import os
from pathlib import Path
gi.require_version('Gtk', '4.0')
from gi.repository import Gtk
app = Gtk.Application(application_id='org.example.PanelSmoke')
def activate(app):
    for title in ['West', 'Center', 'East']:
        w = Gtk.ApplicationWindow(application=app, title=title, decorated=False,
                                  default_width=410, default_height=280)
        click = Gtk.GestureClick.new()
        click.connect('pressed', lambda *_, t=title:
                      (Path(os.environ['XDG_RUNTIME_DIR']) / 'clicked').write_text(t))
        w.add_controller(click)
        w.present()
app.connect('activate', activate)
app.run([])
"""


def until(test, what, timeout=10):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = test()
        if result:
            return result
        time.sleep(0.05)
    raise RuntimeError(f"Timed out waiting for {what}")


def stop(child):
    if child.poll() is None:
        child.terminate()
        try:
            child.wait(3)
        except sp.TimeoutExpired:
            child.kill()
            child.wait()


def smoke(binary, suite, home, stack, log):
    runtime = home / "run"
    runtime.mkdir(mode=0o700)
    tools = home / "tools"
    tools.mkdir()
    # Deliberately exclude device utilities, Xwayland and the user's shell.
    for cmd in ("driftwm", "python3", "busctl", "gdbus", "dirname", "sh"):
        (tools / cmd).symlink_to(shutil.which(cmd))
    # Stand in for the blocking setpriv ... pactl subscribe command. Never
    # open the host sound server, even when testing a live profile switch.
    audio = runtime / "subscription"
    subscriber = tools / "setpriv"
    subscriber.write_text("""#!/usr/bin/env python3
import os, time
from pathlib import Path
parent = os.getppid()
Path(os.environ["XDG_RUNTIME_DIR"], "subscription").write_text(str(os.getpid()))
while parent > 1 and os.getppid() == parent:
    time.sleep(0.2)
""")
    subscriber.chmod(0o700)
    cfg = home / ".config"
    bus = runtime / "bus"
    auth = runtime / "xauth"
    auth.touch(mode=0o600)
    env = dict(HOME=str(home), PATH=str(tools), LANG="C.UTF-8",
               XDG_CONFIG_HOME=str(cfg), XDG_RUNTIME_DIR=str(runtime),
               XDG_CURRENT_DESKTOP="driftwm", XDG_SESSION_TYPE="wayland",
               DBUS_SESSION_BUS_ADDRESS=f"unix:path={bus}",
               DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={runtime}/no-system-bus",
               XAUTHORITY=str(auth), WINIT_UNIX_BACKEND="x11",
               GDK_BACKEND="wayland", GTK_A11Y="none", GSK_RENDERER="cairo",
               LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="3", PYTHONDONTWRITEBYTECODE="1")

    def start(*args, **kwargs):
        p = sp.Popen(args, env=env, stdout=log, stderr=log, **kwargs)
        stack.callback(stop, p)
        return p

    def run(*args):
        return sp.check_output(args, env=env, text=True, timeout=12)

    run(ROOT / "install.sh", "--profile", "full", "--binary", binary)
    path = cfg / APP / "config.toml"
    old = path.read_text()
    standalone = (cfg / APP / "presets/Minimap only.toml").read_text()
    path.write_text(standalone)
    # Authenticate the virtual display before starting it. Xvfb allocates a
    # free display number itself, so no request can reach the caller's X server.
    cookie = secrets.token_hex(16)
    xauth = shutil.which("xauth")
    run(xauth, "add", ":0", ".", cookie)
    read_fd, write_fd = os.pipe()
    with os.fdopen(read_fd) as number, os.fdopen(write_fd, "w") as fd:
        start(shutil.which("Xvfb"), "-displayfd", str(write_fd), "-noreset",
              "-screen", "0", "1920x1080x24", "-nolisten", "tcp", "-auth", auth,
              pass_fds=(write_fd,))
        fd.close()
        if not select.select([number], [], [], 8)[0]:
            raise RuntimeError("Xvfb did not start")
        env["DISPLAY"] = f":{int(number.readline())}"
    run(xauth, "add", env["DISPLAY"], ".", cookie)
    # No activatable services from the host (portals, keyrings or applets).
    bus_config = runtime / "session.conf"
    bus_config.write_text("""<busconfig>
      <type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth>
      <policy context="default">
        <allow own="*"/><allow send_destination="*"/><allow receive_sender="*"/>
      </policy>
    </busconfig>""")
    start(shutil.which("dbus-daemon"), f"--config-file={bus_config}", "--nofork", "--nopidfile",
          "--address=" + env["DBUS_SESSION_BUS_ADDRESS"])
    until(bus.is_socket, "session bus")
    wm = start("driftwm", "--backend", "winit", "--config", cfg / "driftwm/config.toml")
    env["WAYLAND_DISPLAY"] = until(lambda: next((p.name for p in runtime.glob("wayland-*")
                                                 if p.is_socket()), None), "Wayland socket")
    until(lambda: any((runtime / "driftwm").glob("ipc-*.sock")), "DriftWM IPC")
    exe = home / ".local/bin" / APP

    def state():
        return json.loads(run("driftwm", "msg", "--json", "state"))["Ok"]["State"]

    def layer(name, present=True):
        until(lambda: (name in state()["layers"]) == present, f"{name} visible={present}")

    def tray(present):
        until(lambda: ("org.kde.StatusNotifierWatcher" in run("busctl", "--user", "list"))
              == present, f"tray registered={present}")

    def configure(text):
        draft = path.with_suffix(".tmp")
        draft.write_text(text)
        draft.replace(path)
        run(exe, "--reload")

    def focused(title, overview):
        def check():
            s = state()
            if not (s["zoom"] < 0.501 if overview else abs(s["zoom"] - 1) < 0.0001):
                return False
            return any(w["title"] == title and w["is_focused"] for w in s["windows"])
        until(check, f"focus on {title}, overview={overview}")

    # Separate presses of the same shortcut must clear overview.py's
    # 240 ms key-repeat guard even when the whole animation is faster.
    last_press = {}

    def shortcut(command):
        gap = time.monotonic() - last_press.get(command, 0)
        if gap < 0.25:
            time.sleep(0.25 - gap)
        run(exe, command)
        last_press[command] = time.monotonic()

    def move(direction):
        run("busctl", "--user", "call", "org.menyazaebalibari.Bar", "/org/menyazaebalibari/Bar",
            "org.menyazaebalibari.Bar.Navigation", "MoveFocus", "s", direction)

    rail = APP + "-bar"
    floating = APP + "-desktop-minimap"
    layer(floating)
    layer(rail, False)
    tray(False)
    if audio.exists():
        raise RuntimeError("Standalone minimap started an audio subscription")
    configure(standalone.replace("[minimap]", "[minimap]\nhide_when_empty = true"))
    layer(floating, False)
    configure(old)
    layer(rail)
    tray(True)
    pid = until(lambda: audio.exists() and audio.read_text(), "audio subscription")
    for test in ("map_is_visible_without_opening_a_popover",
                 "floating_map_reconfigures_without_covering_settings_or_reserving_space",
                 "gtk_picker_selects_on_release_and_cancels_on_escape"):
        results = run(suite, test, "--ignored", "--test-threads=1")
        if "1 passed" not in results:
            raise RuntimeError(results)
        print(f"GTK passed: {test}")
    start("python3", "-c", WINDOWS)
    until(lambda: len(state()["windows"]) == 3, "three GTK windows")
    ids = {w["title"]: str(w["id"]) for w in state()["windows"]}
    for x, title in zip((-1100, 0, 1100), ("West", "Center", "East")):
        run("driftwm", "msg", "move", "--id", ids[title], str(x), "0")
    run("driftwm", "msg", "focus", "--id", ids["West"])
    run("driftwm", "msg", "action", "center-window")
    focused("West", False)
    shortcut("--overview")
    layer("menyazaebalibari-overview")
    layer("menyazaebalibari-desktop-minimap")
    focused("West", True)
    move("right")
    focused("Center", True)
    shortcut("--overview")
    focused("Center", False)
    shortcut("--overview")
    focused("Center", True)
    move("right")
    focused("East", True)
    shortcut("--cancel")
    focused("Center", False)
    shortcut("--hints")
    layer("menyazaebalibari-window-picker")
    shortcut("--cancel")
    layer("menyazaebalibari-window-picker", False)
    focused("Center", False)
    run(exe, "--open-here")
    layer("menyazaebalibari-control-popup")
    run(exe, "--open-here")
    layer("menyazaebalibari-control-popup", False)
    # The file watcher must also handle changes with no zoom or focus event.
    path.write_text(standalone)
    layer(rail, False)
    layer(floating)
    tray(False)
    until(lambda: not Path("/proc", pid).exists(), "audio subscription shutdown")
    report = run(exe, "--diagnose")
    if "Reported layers · panel=false floating=true" not in report or "PanelSmoke" in report:
        raise RuntimeError("Unexpected map diagnostics")
    run(exe, "--toggle-minimap")
    layer(floating, False)
    run(exe, "--toggle-minimap")
    layer(floating)
    if path.read_text() != standalone:
        raise RuntimeError("Toggling a layer changed the saved profile")
    configure(standalone.replace('"always"', '"manual"'))
    layer(floating, False)
    run(exe, "--toggle-minimap")
    layer(floating)
    configure(standalone.replace('"always"', '"normal"'))
    run("driftwm", "msg", "zoom", "0.4")
    layer(floating, False)
    configure(standalone)
    layer(floating)
    layer(APP + "-overview", False)
    run("driftwm", "msg", "action", "center-window")
    focused("Center", False)
    # Only send input to the authenticated, nested X display we created above.
    xdotool = shutil.which("xdotool")
    if xdotool:
        # Resizing can leave a mapped bottom layer outside the new output.
        # Click East on the resized map before another IPC event can fix it.
        window = run(xdotool, "search", "--onlyvisible", "--name", ".+").splitlines()[-1]
        width, height = state()["outputs"][0]["size"]
        height -= 120
        run(xdotool, "windowsize", window, str(width), str(height))
        until(lambda: state()["outputs"][0]["size"][1] == height, "output resize")
        m = tomllib.loads(standalone)["minimap"]
        margin = m.get("margin", 20)
        x = margin + round(m["width"] * 0.88)
        y = str(height - margin - m["height"] // 2)
        run(xdotool, "sleep", "0.2", "mousemove", str(x), y, "click", "1")
        focused("East", False)
        run("driftwm", "msg", "focus", "--id", ids["Center"])
        run("driftwm", "msg", "action", "center-window")
        focused("Center", False)
    configure(standalone.replace("show_in_fullscreen = true", "show_in_fullscreen = false"))
    run("driftwm", "msg", "action", "toggle-fullscreen")
    until(lambda: state()["fullscreen"], "fullscreen")
    layer(floating, False)
    configure(standalone.replace("click_through = false", "click_through = true"))
    layer(floating)
    if xdotool:
        run(xdotool, "mousemove", str(x + 1), y, "click", "1")
        clicked = runtime / "clicked"
        until(lambda: clicked.exists() and clicked.read_text() == "Center",
              "click through the map to the fullscreen client")
        configure(standalone)
        layer(floating)
        run(xdotool, "mousemove", str(x - 1), y, "click", "1")
        until(lambda: not state()["fullscreen"], "map selection leaving fullscreen")
        focused("East", False)
        print("Pointer passed: resized output, click-through and live restoration of map input")
    else:
        run("driftwm", "msg", "action", "toggle-fullscreen")
        until(lambda: not state()["fullscreen"], "fullscreen exit")
        print("Pointer check skipped (optional xdotool not found)")
    configure("[bar]\nenabled = false\n[minimap]\nenabled = false\n")
    layer(floating, False)
    result = sp.run([exe, "--toggle-minimap"], env=env, capture_output=True, timeout=5)
    if result.returncode != 1 or b"must be enabled" not in result.stderr:
        raise RuntimeError("A disabled minimap accepted the shortcut")
    run(exe, "--open-here")
    layer(APP + "-control-popup")
    run(exe, "--open-here")
    layer(APP + "-control-popup", False)
    path.write_text(old)
    layer(rail)
    tray(True)
    until(lambda: audio.read_text() and audio.read_text() != pid, "audio subscription restart")
    layer(floating, False)
    run(exe, "--settings")
    layer("menyazaebalibari-bar-settings")
    print("DriftWM passed: map-only startup, visibility, fullscreen, navigation, center, reload and settings")
    run("driftwm", "msg", "action", "quit")
    if wm.wait(timeout=5) != 0:
        raise RuntimeError("DriftWM failed to exit cleanly")


if __name__ == "__main__":
    required = ("Xvfb", "xauth", "dbus-daemon", "driftwm", "busctl", "gdbus", "python3")
    missing = [cmd for cmd in required if not shutil.which(cmd)]
    if missing:
        sys.exit("Missing test tools: " + ", ".join(missing))
    with tempfile.TemporaryDirectory(prefix="panel-smoke-") as work:
        home = Path(work)
        with (home / "session.log").open("w+") as log:
            try:
                with ExitStack() as cleanup:
                    smoke(*sys.argv[1:], home, cleanup, log)
            except Exception:
                log.seek(0)
                print(log.read()[-3000:], file=sys.stderr)
                raise
