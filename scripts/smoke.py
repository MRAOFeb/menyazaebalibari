"""Boot the installed full profile in a disposable DriftWM session on Xvfb."""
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

ROOT = Path(__file__).resolve().parents[1]
APP = "menyazaebalibari"
WINDOWS = """
import gi
gi.require_version('Gtk', '4.0')
from gi.repository import Gtk
app = Gtk.Application(application_id='org.example.PanelSmoke')
def activate(app):
    for title in ['West', 'Center', 'East']:
        Gtk.ApplicationWindow(application=app, title=title, decorated=False,
                              default_width=410, default_height=280).present()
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

    def focused(title, overview):
        def check():
            s = state()
            if not (s["zoom"] < 0.501 if overview else abs(s["zoom"] - 1) < 0.0001):
                return False
            return any(w["title"] == title and w["is_focused"] for w in s["windows"])
        until(check, f"focus on {title}, overview={overview}")

    def move(direction):
        run("busctl", "--user", "call", "org.menyazaebalibari.Bar", "/org/menyazaebalibari/Bar",
            "org.menyazaebalibari.Bar.Navigation", "MoveFocus", "s", direction)

    layer("menyazaebalibari-bar")
    for test in ("map_is_visible_without_opening_a_popover",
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
    run(exe, "--overview")
    layer("menyazaebalibari-overview")
    layer("menyazaebalibari-desktop-minimap")
    focused("West", True)
    move("right")
    focused("Center", True)
    run(exe, "--overview")
    focused("Center", False)
    run(exe, "--overview")
    focused("Center", True)
    move("right")
    focused("East", True)
    run(exe, "--cancel")
    focused("Center", False)
    run(exe, "--hints")
    layer("menyazaebalibari-window-picker")
    run(exe, "--cancel")
    layer("menyazaebalibari-window-picker", False)
    focused("Center", False)
    run(exe, "--open-here")
    layer("menyazaebalibari-control-popup")
    run(exe, "--open-here")
    layer("menyazaebalibari-control-popup", False)
    path = cfg / APP / "config.toml"
    old = path.read_text()
    path.write_text("[bar]\nenabled = false\n")
    layer("menyazaebalibari-bar", False)
    path.write_text(old)
    layer("menyazaebalibari-bar")
    run(exe, "--settings")
    layer("menyazaebalibari-bar-settings")
    print("DriftWM passed: autostart, selection, re-entry, cancellation, hints, center, reload and settings")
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
