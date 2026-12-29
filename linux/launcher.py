"""Entry point for the Smooth Linux zipapp."""
import fcntl
import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import urllib.request
import zipfile

REPO = "damian5602/smooth"
ASSET = "smooth-linux.pyz"
HERE = Path(sys.argv[0]).resolve()
DATA = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
APP = DATA / "smooth-linux" / ASSET
MANUAL = APP.with_name("manual")
CHECKED = APP.with_name("checked")
COMMANDS = ("monitor", "task-view")
LIMIT = 2 * 1024 * 1024


def version(value):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", value):
        raise ValueError("Invalid Smooth version")
    return tuple(map(int, value.split(".")))


def store(path, content, mode=0o644):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        try:
            out.write(content)
            out.flush()
            os.fchmod(out.fileno(), mode)
            os.fsync(out.fileno())
            os.replace(out.name, path)
        finally:
            Path(out.name).unlink(missing_ok=True)


def install(bundle, remove=False):
    if not DATA.is_absolute() or any(c in str(DATA) for c in '"\\$%\n\r' + chr(96)):
        raise ValueError("Unsupported data directory")
    if remove and not APP.is_file():
        return
    if not remove:
        store(APP, HERE.read_bytes(), 0o755)
    for cmd in COMMANDS:
        name = "smooth-" + cmd
        icon = DATA / "icons/hicolor/scalable/apps" / (name + ".svg")
        desktop = DATA / "applications" / (name + ".desktop")
        if remove:
            desktop.unlink(missing_ok=True)
            icon.unlink(missing_ok=True)
        else:
            store(icon, bundle.read(icon.name))
            entry = bundle.read(desktop.name).decode()
            entry = entry.replace("Exec=" + name, f'Exec=/usr/bin/python3 -I "{APP}" {cmd}')
            store(desktop, entry.encode())
    if remove:
        for path in (APP, MANUAL, CHECKED):
            path.unlink(missing_ok=True)
    else:
        print(f"Installed {APP}. Automatic updates on launch unless disabled with auto-off.")


def fetch(url):
    with urllib.request.urlopen(url, timeout=10) as response:
        data = response.read(LIMIT + 1)
        if not response.url.startswith("https://") or len(data) > LIMIT:
            raise ValueError("Unexpected update response")
        return data


def upgrade(current):
    release = json.loads(fetch(f"https://api.github.com/repos/{REPO}/releases/latest"))
    tag = release["tag_name"]
    if not tag.startswith("v") or release["draft"] or release["prerelease"]:
        raise ValueError("Expected a stable Smooth release")
    if version(tag[1:]) <= version(current):
        return current
    url = f"https://github.com/{REPO}/releases/download/{tag}/{ASSET}"
    asset = next((a for a in release["assets"] if a["name"] == ASSET), None)
    if not asset or asset["browser_download_url"] != url:
        raise ValueError("Missing Smooth Linux release asset")
    payload = fetch(url)
    if len(payload) != asset["size"] or asset["digest"] != "sha256:" + hashlib.sha256(payload).hexdigest():
        raise ValueError("Linux update failed verification")
    with zipfile.ZipFile(io.BytesIO(payload)) as bundle:
        if sum(item.file_size for item in bundle.infolist()) > LIMIT or bundle.testzip():
            raise ValueError("Invalid Linux update")
        for name in ("__main__.py", "monitor.py", "sensors.py"):
            compile(bundle.read(name), name, "exec")
        bundle.getinfo("smooth-task-view")
        if bundle.read("VERSION").decode().strip() != tag[1:]:
            raise ValueError("Release version mismatch")
    if not APP.is_file():
        raise ValueError("Smooth has been uninstalled")
    store(APP, payload, 0o755)
    return tag[1:]


def due():
    if MANUAL.exists():
        return False
    try:
        age = time.time() - CHECKED.stat().st_mtime
        return age < 0 or age >= 86400
    except FileNotFoundError:
        return True


def update(automatic):
    lock = os.open(APP.parent, os.O_RDONLY | os.O_DIRECTORY)
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if automatic and not due():
            return
        with zipfile.ZipFile(APP) as installed:
            current = installed.read("VERSION").decode().strip()
        store(CHECKED, b"")
        latest = upgrade(current)
        print(f"Smooth Linux {latest}", "is current." if current == latest else "ready for next launch.")
    finally:
        os.close(lock)


def main():
    cmd = sys.argv.pop(1) if len(sys.argv) > 1 else "monitor"
    with zipfile.ZipFile(HERE) as bundle:
        current = bundle.read("VERSION").decode().strip()
        if cmd == "--version":
            print("Smooth Linux", current)
            return
        if cmd in COMMANDS:
            if HERE == APP and os.geteuid():
                try:
                    if due():
                        subprocess.Popen([sys.executable, "-I", str(APP), "_check"], start_new_session=True,
                                         stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                except OSError as exc:
                    print(f"Update check unavailable: {exc}", file=sys.stderr)
            if cmd == "task-view":
                return subprocess.run(["/bin/sh"], input=bundle.read("smooth-task-view")).returncode
            from monitor import main as monitor
            return monitor()
        if not os.geteuid():
            sys.exit("Run this command as your desktop user.")
        if cmd in ("install", "uninstall"):
            return install(bundle, cmd == "uninstall")
        if not APP.is_file():
            sys.exit("Run install first.")
        if cmd == "auto-off":
            store(MANUAL, b"")
        elif cmd == "auto-on":
            MANUAL.unlink(missing_ok=True)
        elif cmd in ("update", "_check"):
            update(cmd == "_check")
        else:
            sys.exit("Use monitor, task-view, install, uninstall, update, auto-on, auto-off or --version.")


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, zipfile.BadZipFile) as exc:
        sys.exit(f"Smooth Linux: {exc}")
