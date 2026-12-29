"""Run with python3 -B linux/test.py after building linux/package.sh."""
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import launcher
from monitor.sensors import Monitor


class Sandbox(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)

    def put(self, rel, value):
        path = self.root / rel
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_text(str(value))


class Sensors(Sandbox):
    def test_cpu_and_energy_wrap(self):
        hw = "sys/class/hwmon/hwmon0/"
        rapl = "sys/class/powercap/intel-rapl:0/"
        self.put(hw + "name", "k10temp")
        self.put(hw + "temp1_label", "Tctl")
        self.put(hw + "temp1_input", 82000)
        self.put(hw + "temp2_label", "Tdie")
        self.put(hw + "temp2_input", 63500)
        self.put(rapl + "name", "package-0")
        self.put(rapl + "max_energy_range_uj", 100000000)
        self.put(rapl + "energy_uj", 80000000)
        self.put("proc/stat", "cpu 10 0 0 40 0 0 0 0 3")
        monitor = Monitor(self.root)
        with patch("time.monotonic", side_effect=[10, 11]):
            self.assertIsNone(monitor.sample()["cpu"]["load"])
            self.put("proc/stat", "cpu 30 0 5 115 0 0 0 0 9")
            self.put(rapl + "energy_uj", 15000000)
            cpu = monitor.sample()["cpu"]
        self.assertEqual((cpu["load"], cpu["temp_c"], cpu["watts"]), (25, 63.5, 35))
        self.put(hw + "name", "coretemp")
        self.put(hw + "temp1_label", "Package id 0")
        self.assertEqual(monitor.sample()["cpu"]["temp_c"], 82)

    def test_graphics_and_suspend(self):
        monitor = Monitor(self.root)
        self.assertEqual(monitor.sample()["gpus"], [])
        dev = "sys/devices/0000:03:00.0/"
        self.put(dev + "vendor", "0x1002")
        link = self.root / "sys/class/drm/card1/device"
        link.parent.mkdir(parents=True)
        link.symlink_to(self.root / dev)
        self.put(dev + "gpu_busy_percent", 0)
        hw = dev + "hwmon/hwmon1/"
        self.put(hw + "name", "amdgpu")
        self.put(hw + "temp1_input", 52000)
        self.put(hw + "power1_average", 42300000)
        gpu, = monitor.sample()["gpus"]
        self.assertEqual((gpu["load"], gpu["temp_c"], gpu["watts"]), (0, 52, 42.3))
        self.put(dev + "power/runtime_status", "suspended")
        self.assertIsNone(monitor.sample()["gpus"][0]["watts"])
        self.put(dev + "power/runtime_status", "active")
        self.put(dev + "vendor", "0x10de")
        with patch("monitor.sensors.Nvidia") as driver:
            driver.return_value.sample.return_value = {"load": 81}
            self.assertEqual(monitor.sample()["gpus"][0]["load"], 81)
            driver.return_value.sample.assert_called_once_with("0000:03:00.0")


class Update(Sandbox):
    def test_upgrade(self):
        app = self.root / launcher.ASSET
        payload = io.BytesIO()
        with zipfile.ZipFile(payload, "w") as archive:
            for name in ("__main__.py", "monitor.py", "sensors.py", "smooth-task-view"):
                archive.writestr(name, "")
            archive.writestr("VERSION", "1.0.10")
        data = payload.getvalue()
        asset = dict(name=app.name, size=len(data), digest="sha256:" + hashlib.sha256(data).hexdigest(),
                     browser_download_url=f"https://github.com/{launcher.REPO}/releases/download/v1.0.10/{app.name}")
        metadata = json.dumps(dict(tag_name="v1.0.10", draft=False, prerelease=False, assets=[asset])).encode()
        with zipfile.ZipFile(app, "w") as installed:
            installed.writestr("VERSION", "1.0.9")
        old = app.read_bytes()
        with patch.multiple(launcher, APP=app, CHECKED=self.root / "checked", MANUAL=self.root / "manual"):
            with patch.object(launcher, "fetch", side_effect=[metadata, data[:-1] + b"!"]):
                with self.assertRaises(ValueError):
                    launcher.update(True)
                self.assertEqual(app.read_bytes(), old)
            with patch.object(launcher, "fetch", side_effect=[metadata, data]) as fetch:
                launcher.update(True)
                fetch.assert_not_called()
                launcher.update(False)
                self.assertEqual(app.read_bytes(), data)
            with patch.object(launcher, "fetch", return_value=metadata) as fetch:
                self.assertEqual(launcher.upgrade("1.1.0"), "1.1.0")
                self.assertEqual(fetch.call_count, 1)
            launcher.CHECKED.unlink()
            launcher.MANUAL.touch()
            self.assertFalse(launcher.due())

    def test_package(self):
        version = next(line.split('"')[1] for line in (Path(__file__).parents[1] / "Cargo.toml").read_text().splitlines()
                       if line.startswith("version ="))
        package = Path(__file__).parents[1] / "target" / ("publish-" + version) / launcher.ASSET
        data = self.root / "test data"
        app = data / "smooth-linux" / launcher.ASSET

        def run(program, *args):
            return subprocess.check_output([sys.executable, "-I", program, *args], text=True,
                                           env=dict(os.environ, XDG_DATA_HOME=str(data)))

        run(package, "install")
        self.assertIn(version, run(app, "--version"))
        for cmd in launcher.COMMANDS:
            entry = data / "applications" / f"smooth-{cmd}.desktop"
            self.assertIn(f'"{app}" {cmd}', entry.read_text())
        run(app, "auto-off")
        self.assertIn("cpu", json.loads(run(app, "monitor", "--json")))
        run(app, "auto-on")
        self.assertFalse(app.with_name("manual").exists())
        run(app, "uninstall")
        self.assertFalse(app.exists())
        self.assertFalse(entry.exists())


if __name__ == "__main__":
    unittest.main()
