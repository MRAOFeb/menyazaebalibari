#!/usr/bin/env python3
"""Per-user installation. No daemon, package manager or running session is touched."""
import argparse
from dataclasses import dataclass
import fcntl
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import tomllib

APP = "menyazaebalibari"
ROOT = Path(__file__).resolve().parents[1]
INTEGRATION = ROOT / "integration" / "driftwm"
PROFILES = {"minimal": "Minimal", "minimap": "Minimap only", "spatial": "Spatial", "full": "Full Rice"}
DRIFTWM_PROFILES = {"spatial", "full"}


def xdg(name, default):
    value = Path(os.environ.get(name, ""))
    return value if value.is_absolute() else Path.home() / default


class Layout:
    def __init__(self):
        self.base = xdg("XDG_CONFIG_HOME", ".config")
        self.config = self.base / APP
        self.data = xdg("XDG_DATA_HOME", ".local/share")
        self.state = xdg("XDG_STATE_HOME", ".local/state") / APP / "installs"
        self.targets = {
            "binary": Path.home() / ".local/bin" / APP,
            "desktop": self.data / "applications" / f"{APP}-settings.desktop",
            "panel": self.config / "config.toml",
            "driftwm": self.base / "driftwm/config.toml",
            "example": self.config / "driftwm/config.toml",
            "overview": self.config / "driftwm/overview.py",
            "search": self.config / "driftwm/window-search.py",
            "launcher": self.config / "driftwm/fuzzel.ini",
            "shader": self.config / "assets/eclipse.glsl",
            "wallpaper": self.config / "assets/eclipse.png",
        }
        for key, title in PROFILES.items():
            self.targets[key] = self.config / "presets" / (title + ".toml")

    def compositor(self, full):
        text = (INTEGRATION / "config.toml").read_text(encoding="utf-8")
        start, end = text.index("[background]"), text.index("[keybindings]")
        if full:
            # Quote both file names as TOML strings, including spaces in XDG paths.
            for key in ("shader", "wallpaper"):
                path = self.targets[key]
                text = text.replace(f'"~/.config/{APP}/assets/{path.name}"',
                                    json.dumps(str(path), ensure_ascii=False))
        else:
            text = text[:start] + text[end:]
        tomllib.loads(text)
        return text.encode()

    def desktop_entry(self):
        # The desktop-entry specification unescapes the value once, then
        # tokenizes Exec. Keep the executable a single argument at both stages.
        path = str(self.targets["binary"])
        if any(c in path for c in "\n\r\t"):
            raise ValueError("The application path contains a control character")
        quoted = "".join(("\\" + c if c in '"$\x60\\' else c) for c in path)
        quoted = quoted.replace("\\", "\\\\").replace("%", "%%")
        template = ROOT / "integration" / f"{APP}-settings.desktop.in"
        return template.read_text(encoding="utf-8").replace("@EXEC@", f'"{quoted}"').encode()

    def plan(self, args):
        files = {"binary": args.binary, "desktop": self.desktop_entry()}
        profiles = {k: ROOT / "profiles" / (k + ".toml") for k in PROFILES}

        def preserve(key, source, replace=False):
            path = self.targets[key]
            if not replace and os.path.lexists(path):
                print(f"keep     {path}")
            else:
                files[key] = source

        preserve("panel", profiles[args.profile], args.replace_config)
        for key, path in profiles.items():
            tomllib.loads(path.read_text(encoding="utf-8"))
            preserve(key, path)
        if args.profile in DRIFTWM_PROFILES:
            for key in ("overview", "search"):
                files[key] = INTEGRATION / self.targets[key].name
            full = args.profile == "full"
            if full:
                files["launcher"] = INTEGRATION / "fuzzel.ini"
                files["shader"] = ROOT / "assets/eclipse.glsl"
                files["wallpaper"] = ROOT / "assets/eclipse.png"
            files["example"] = self.compositor(full)
            preserve("driftwm", files["example"], args.replace_driftwm)
        return files


@dataclass(frozen=True)
class File:
    data: bytes
    mode: int

    def stamp(self):
        return [hashlib.sha256(self.data).hexdigest(), self.mode]


def read(path):
    try:
        info = path.lstat()
    except FileNotFoundError:
        return None
    if not stat.S_ISREG(info.st_mode):
        raise ValueError(f"Refusing to replace a symlink or non-regular file at {path}")
    return File(path.read_bytes(), stat.S_IMODE(info.st_mode))


def stamp(file):
    return None if file is None else file.stamp()


def write(path, file):
    if file is None:
        path.unlink()
        return
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        name = Path(tmp.name)
        try:
            tmp.write(file.data)
            tmp.flush()
            os.fchmod(tmp.fileno(), file.mode)
            os.fsync(tmp.fileno())
            os.replace(name, path)
        finally:
            name.unlink(missing_ok=True)


def replace(path, expected, new):
    if read(path) != expected:
        raise ValueError(f"File changed during installation, leaving it alone: {path}")
    write(path, new)


def prepare(files, layout):
    binary = files["binary"]
    if binary is None:
        # Keep the build away from target/release, which may be watched by a live session.
        target = ROOT / "target/installer"
        subprocess.run(["cargo", "build", "--release", "--locked", "--target-dir", target],
                       cwd=ROOT, check=True)
        binary = target / "release" / APP
    binary = binary.resolve(strict=True)
    version = subprocess.check_output([binary, "--version"], text=True, timeout=10)
    if not version.startswith(APP + " "):
        raise ValueError(f"Unexpected executable: {binary}")
    files["binary"] = binary
    for key in PROFILES:
        subprocess.run([binary, "--check-config", ROOT / "profiles" / (key + ".toml")],
                       check=True, timeout=10)
    if "example" in files and shutil.which("driftwm"):
        with tempfile.TemporaryDirectory() as work:
            sample = Path(work) / "config.toml"
            sample.write_bytes(files["example"])
            subprocess.run(["driftwm", "--config", sample, "--check-config"], check=True, timeout=10)
    changes = {}
    for key, source in files.items():
        dst = layout.targets[key]
        data = source.read_bytes() if isinstance(source, Path) else source
        new = File(data, 0o755 if key == "binary" else 0o600)
        before = read(dst)
        if before != new:
            changes[key] = (before, new)
    return changes


def latest(state):
    if state.is_dir():
        for p in sorted(state.glob("*/manifest.json"), reverse=True):
            if not (p.parent / "rolled-back").exists():
                return p.parent
    return None


def rollback(layout, folder, dry_run, keep_edits=False, applied=None):
    manifest = json.loads((folder / "manifest.json").read_text(encoding="utf-8"))
    # Verify the entire transaction before restoring even the first file.
    changes = []
    for key, item in manifest.items():
        if applied is not None and key not in applied:
            continue
        path = layout.targets[key]
        if str(path.resolve()) != item["target"]:
            raise ValueError(f"Installation path changed since the backup: {path}")
        old = item["before"]
        before = None if old is None else File((folder / key).read_bytes(), old[1])
        if stamp(before) != old:
            raise ValueError(f"Damaged backup for {path}")
        current = read(path)
        if current == before:
            continue
        if stamp(current) != item["after"]:
            if keep_edits:
                print(f"keep     {path} (changed)")
                continue
            raise ValueError(f"Edited since installation, rollback stopped: {path}")
        changes.append((path, current, before))
    for path, current, before in reversed(changes):
        action = "remove" if before is None else "restore"
        print(f"{action:8} {path}")
        if not dry_run:
            replace(path, current, before)
    if not dry_run:
        (folder / "rolled-back").touch()
        print("Restored the previous installation.")


def install(layout, changes):
    if not changes:
        print("Already up to date.")
        return
    folder = Path(tempfile.mkdtemp(prefix=f"{time.time_ns()}-", dir=layout.state))
    print(f"Backup   {folder}")
    manifest = {}
    for key, (before, after) in changes.items():
        if before is not None:
            write(folder / key, File(before.data, 0o600))
        manifest[key] = {"target": str(layout.targets[key].resolve()),
                         "before": stamp(before), "after": stamp(after)}
    write(folder / "manifest.json", File(json.dumps(manifest, indent=2).encode(), 0o600))
    applied = set()
    try:
        for key, (before, after) in changes.items():
            path = layout.targets[key]
            print(f"install  {path}")
            replace(path, before, after)
            applied.add(key)
        (folder / "complete").touch()
    except BaseException:
        print("Installation interrupted. Restoring the backup.", file=sys.stderr)
        rollback(layout, folder, False, applied=applied)
        raise


def run(args):
    layout = Layout()
    if args.rollback:
        folder = latest(layout.state)
        if not folder:
            raise ValueError("No installation to roll back.")
        if args.dry_run:
            return rollback(layout, folder, True, args.keep_edits)
    elif args.dry_run:
        files = layout.plan(args)
        if not args.binary:
            print("build    cargo build --release --locked --target-dir target/installer")
        for key in files:
            dst = layout.targets[key]
            action = "replace" if read(dst) else "create"
            print(f"{action:8} {dst}")
        return
    layout.state.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (layout.state / ".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        current = latest(layout.state)
        if args.rollback:
            if current != folder:
                raise ValueError("Installation changed. Check --rollback --dry-run again.")
            return rollback(layout, folder, False, args.keep_edits)
        if current and not (current / "complete").is_file():
            raise ValueError("Interrupted installation detected. Run ./install.sh --rollback first.")
        files = layout.plan(args)
        changes = prepare(files, layout)
        # A settings window can create these while Cargo is building.
        protected = set(PROFILES)
        if not args.replace_config:
            protected.add("panel")
        if not args.replace_driftwm:
            protected.add("driftwm")
        for key in protected.intersection(changes):
            if changes[key][0] is not None:
                del changes[key]
        install(layout, changes)
        if args.profile in DRIFTWM_PROFILES and "driftwm" not in files:
            print(f"Merge the DriftWM example manually: {layout.targets['example']}")
        print(f"Run {layout.targets['binary']} --settings in your Wayland session.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", choices=PROFILES, help="bundle to install (default: spatial)")
    parser.add_argument("--binary", type=Path, help="install an existing build instead of running Cargo")
    parser.add_argument("--dry-run", action="store_true", help="list the plan without building or writing")
    parser.add_argument("--replace-config", action="store_true", help="back up and replace the bar configuration")
    parser.add_argument("--replace-driftwm", action="store_true", help="back up and replace the DriftWM configuration")
    parser.add_argument("--rollback", action="store_true", help="undo the last installation, preserving later edits")
    parser.add_argument("--keep-edits", action="store_true", help="skip files modified after installation during rollback")
    args = parser.parse_args()
    if args.keep_edits and not args.rollback:
        parser.error("--keep-edits is only for rollback")
    if args.rollback and (args.profile or args.binary or args.replace_config or args.replace_driftwm):
        parser.error("--rollback only accepts --dry-run and --keep-edits")
    args.profile = args.profile or "spatial"
    if args.replace_driftwm and args.profile not in DRIFTWM_PROFILES:
        parser.error(f"the {args.profile} profile does not install a DriftWM config")
    try:
        run(args)
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        print(f"{APP}: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
