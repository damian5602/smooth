# Smooth Task View for Linux

<img src="smooth-task-view.svg" alt="Two overlapping windows" width="64">

Pin this standalone launcher to your desktop panel or dock. Clicking it opens the desktop's own window switcher. Smooth does not inject keystrokes or keep a service running. The full Smooth bar remains Windows-only.

| Desktop | Action |
| --- | --- |
| [GNOME Shell](https://github.com/GNOME/gnome-shell/blob/main/js/ui/shellDBus.js) | Toggle Activities using the `OverviewActive` property. |
| [KDE Plasma](https://github.com/KDE/kwin/blob/master/src/plugins/overview/overvieweffect.cpp) | Invoke KWin Overview. If unavailable, use Present Windows on all desktops when registered. |
| [Cinnamon](https://github.com/linuxmint/cinnamon/blob/master/js/ui/cinnamonDBus.js) | Toggle the window overview using `ShowOverview`. |
| [Xfce](https://docs.xfce.org/xfce/xfce4-panel/windowmenu) | Open Window Menu at the pointer. Add the Window Menu plugin to the panel first. |

## Install

For the monitor and automatic updates, follow the [current Linux installation guide](../README.md). The instructions below cover the standalone launcher.

Choose one method. GNOME, KDE and Cinnamon need `dbus-send` in the desktop session. Xfce uses `xfce4-popup-windowmenu`. If available, `notify-send` displays errors.

- **Current user** — Extract the archive, open a terminal in the folder containing `install.sh` and run `sh install.sh`. No root permissions are needed. Files go under `$XDG_DATA_HOME` or `~/.local/share`.
- **Debian or Ubuntu package** — Open the supplied `.deb` in the software installer or run `sudo apt install ./smooth-task-view_0.6.25_all.deb`.

Search the applications menu for **Smooth**, then pin the launcher to your panel or dock. In Polish, look for **Smooth · Widok zadań**. On GNOME choose **Add to Favorites**. On KDE choose **Pin to Task Manager**. If the launcher is missing, sign out and back in.

## Remove

Unpin the launcher first. For the per-user installation run `sh install.sh uninstall` from the extracted folder. For the package run `sudo apt remove smooth-task-view`.

## Test

Run `/usr/bin/python3 test.py` with `dbus-run-session`, Python D-Bus, PyGObject and `gio` installed. The checks use a temporary home and a private bus with simulated desktop services. To test the actual compositor, run `sh smooth-task-view` from a terminal inside the desktop session.
