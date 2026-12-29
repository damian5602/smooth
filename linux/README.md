# Smooth for Linux

The Linux download contains [Task View](task-view/README.md) and a CPU/GPU monitor. Pin either launcher from the applications menu. The full Smooth bar runs on Windows.

![Smooth monitor with sample sensor readings](../docs/releases/0.6.26/linux.png)

## Install for your account with automatic updates

Download [smooth-linux.pyz](https://github.com/damian5602/smooth/releases/latest/download/smooth-linux.pyz). In the download directory, run the following command as your desktop user.

```sh
/usr/bin/python3 -I smooth-linux.pyz install
```

Use Python 3.9 or later. The graph window uses GTK 3, PyGObject and the Cairo bindings. On Debian and Ubuntu the packages are `python3-gi`, `gir1.2-gtk-3.0` and `python3-gi-cairo`. Task View uses `dbus-send` on GNOME, Cinnamon and Plasma, or `xfce4-popup-windowmenu` on Xfce. A previous per-user Task View launcher is replaced.

The installed copy checks [stable releases](https://github.com/damian5602/smooth/releases) in the background when either tool starts, at most once per 24 hours. An open window or Waybar process keeps its current version until restarted. No service or root permission is needed. Smooth checks the asset name, version, size, archive and GitHub SHA-256 digest before replacing the bundle in your profile. This relies on the security of the GitHub release account. If the check or download fails, the existing file stays in place. Sensor readings stay local.

```sh
app="${XDG_DATA_HOME:-$HOME/.local/share}/smooth-linux/smooth-linux.pyz"
"$app" --version
"$app" monitor --text
"$app" monitor --json
```

Use `"$app" auto-off` to disable background checks, `"$app" auto-on` to resume them, `"$app" update` to check immediately or `"$app" uninstall` to remove the user installation.

## Debian or Ubuntu system package

Alternatively, download `smooth-task-view_0.7.32_all.deb` from the [release](https://github.com/damian5602/smooth/releases/tag/v0.7.32) and run `sudo apt install ./smooth-task-view_0.7.32_all.deb`. This upgrades the earlier Task View package and includes the monitor. Install subsequent packages the same way. The system package leaves updates to the package manager. Use `sudo apt remove smooth-task-view` to remove it. Choose one installation method to avoid duplicate launchers.

## Sensors and Waybar

- CPU usage comes from `/proc/stat`. Temperature and package energy depend on readable [hwmon](https://docs.kernel.org/hwmon/k10temp.html) and [powercap](https://docs.kernel.org/power/powercap/powercap.html) counters.
- Smooth checks AMD, Intel and NVIDIA graphics devices for [driver counters](https://docs.kernel.org/gpu/amdgpu/thermal.html). It can also use [NVML](https://docs.nvidia.com/deploy/nvml-api/index.html) from the NVIDIA driver. Intel load is unavailable if the driver lacks `gpu_busy_percent`.
- A dash or JSON `null` indicates a missing reading. A virtual machine may expose only CPU usage. Graphs show 60 load samples, with one to five seconds between readings. Orange indicates at least 90 °C for CPU or 85 °C for GPU.

For Waybar, add `custom/smooth` to a module list and use the following configuration with the default per-user path. For a system installation use `smooth-monitor --waybar` and `smooth-monitor` instead.

```json
"custom/smooth": {
    "exec": "$HOME/.local/share/smooth-linux/smooth-linux.pyz monitor --waybar",
    "return-type": "json",
    "on-click": "$HOME/.local/share/smooth-linux/smooth-linux.pyz monitor"
}
```

## Build and test

From the repository root on Linux, run `sh linux/package.sh` with Python and `dpkg-deb` installed. The output goes to `target/publish-<version>/`. Run `python3 -B linux/test.py` and [the desktop integration checks](task-view/README.md#test) as a regular user.
