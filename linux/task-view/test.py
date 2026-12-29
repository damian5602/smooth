"""Run with /usr/bin/python3 test.py. All desktop services live on a private bus."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from threading import Thread

import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

if len(sys.argv) == 1:
    os.execlp("dbus-run-session", "dbus-run-session", "--", sys.executable, __file__, "private")


class Desktop(dbus.service.Object):
    shown = False
    actions = ["Overview", "ExposeAll"]
    events = []

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        assert (interface, name) == ("org.gnome.Shell", "OverviewActive")
        return dbus.Boolean(self.shown)

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ssv")
    def Set(self, interface, name, value):
        assert (interface, name) == ("org.gnome.Shell", "OverviewActive")
        assert isinstance(value, dbus.Boolean)
        self.shown = bool(value)

    @dbus.service.method("org.kde.kglobalaccel.Component", out_signature="as")
    def shortcutNames(self):
        return self.actions

    @dbus.service.method("org.kde.kglobalaccel.Component", in_signature="s")
    def invokeShortcut(self, action):
        self.events.append(str(action))

    @dbus.service.method("org.Cinnamon")
    def ShowOverview(self):
        self.events.append("Cinnamon")


DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
services = [Desktop(dbus.service.BusName(name, bus), path) for name, path in (
    ("org.gnome.Shell", "/org/gnome/Shell"),
    ("org.kde.kglobalaccel", "/component/kwin"),
    ("org.Cinnamon", "/org/Cinnamon"),
)]
loop = GLib.MainLoop()
Thread(target=loop.run, daemon=True).start()

with tempfile.TemporaryDirectory(prefix="Smooth test ") as temp:
    root = Path(temp)
    os.chdir(Path(__file__).parent)
    os.environ.update(HOME=temp, XDG_DATA_HOME=temp, PATH=f"{temp}:/usr/bin:/bin")
    exe = root / "smooth-task-view/smooth-task-view"
    entry = root / "applications/smooth-task-view.desktop"
    icon = root / "icons/hicolor/scalable/apps/smooth-task-view.svg"
    subprocess.run(["sh", "install.sh"], check=True)
    assert icon.exists() and f'Exec="{exe}"' in entry.read_text()
    for cmd in ("xfce4-popup-windowmenu", "notify-send"):
        stub = root / cmd
        stub.write_text('#!/bin/sh\necho "$@" > "$HOME/' + cmd + '.args"\n')
        stub.chmod(0o755)

    def click(desktop, ok=True):
        os.environ["XDG_CURRENT_DESKTOP"] = desktop
        result = subprocess.run([exe], capture_output=True, timeout=6)
        assert (result.returncode == 0) == ok, (desktop, result.stderr)

    click("ubuntu:GNOME")
    assert services[0].shown
    click("GNOME")
    assert not services[0].shown
    click("KDE")
    services[1].actions = ["ExposeAll"]
    click("plasma")
    services[1].actions = []
    click("KDE", False)
    os.environ["XDG_CURRENT_DESKTOP"] = "X-Cinnamon"
    subprocess.run(["gio", "launch", entry], check=True, timeout=6)
    for _ in range(100):
        if "Cinnamon" in Desktop.events:
            break
        time.sleep(0.02)
    assert Desktop.events == ["Overview", "ExposeAll", "Cinnamon"]
    click("XFCE")
    assert (root / "xfce4-popup-windowmenu.args").read_text().strip() == "--pointer"
    click("unknown", False)
    subprocess.run(["sh", "install.sh", "uninstall"], check=True)
    assert not any(p.exists() for p in (entry, icon, exe))
loop.quit()
print("Task View integration checks passed")
