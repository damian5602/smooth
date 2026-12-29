![Smooth Task View launcher icon](../../linux/task-view/smooth-task-view.svg)

Pin **Smooth Task View** to your Linux panel or dock to open the desktop's own window overview. The launcher runs only when clicked. The full Smooth bar is still Windows-only.

- **GNOME** toggles the Activities overview.
- **KDE Plasma** opens Overview or falls back to Present Windows across desktops when available.
- **Cinnamon** toggles the window overview.
- **Xfce** opens the Window Menu at the pointer. Add the Window Menu plugin to the panel first.

### Install

- **Debian and Ubuntu** — Download `smooth-task-view_0.6.25_all.deb` and open it with your software installer.
- **Other distributions or per-user installation** — Extract `smooth-task-view-0.6.25.tar.gz` and run `sh install.sh` in the extracted folder.

Search for **Smooth** in your applications menu and pin the launcher. See the [setup and removal guide](../../linux/task-view/README.md) for requirements.

Installation and desktop calls were tested on Ubuntu under WSL using a private D-Bus session with simulated desktop services. Visual behavior on live desktops remains unverified.
