<h1 align="center">Smooth · damian5602</h1>

This independent fork builds on [Smooth](https://github.com/fursonek/smooth) by fursonek and the Smooth contributors.
The base is [version 0.6.0](https://github.com/fursonek/smooth/commit/f8599a83c7216d11eca02cb884f4af203839281f).
[Credits and licences](#credits) · [Upstream releases](https://github.com/fursonek/smooth/releases)

<p align="center">A shell for Windows 11: a floating bar of glass islands, and one pill that grows into whatever you need.</p>
<p align="center"><a href="https://github.com/damian5602/smooth/releases/latest">Download</a> · <a href="CHANGELOG.md">What is new</a> · <a href="https://discord.gg/CBC4t98Etr">Join the Smooth Discord</a></p>

**Linux** · [Download CPU/GPU monitor and Task View](https://github.com/damian5602/smooth/releases/latest/download/smooth-linux.pyz) · [Installation, automatic updates and Waybar](linux/README.md)

## [What's new in 0.7.36](docs/releases/0.7.36.md)

Use **Win+Tab** or the button beside Start to switch windows and desktops in an optional Smooth Shell session. Task View reopens faster and closes when you click outside. Steam estimates and notification scrolling also work with the standalone bar.

![Smooth Task View desktop tiles and window grid in demo mode](docs/releases/0.7.36/preview.png)

## Optional Smooth Shell integration

Open [Smooth Shell](https://github.com/damian5602/smooth-shell) from **Settings → System → Smooth Shell**. When the manager is installed, shortcuts open its Modules, Appearance, Updates and Sign-in tabs. Choose Arke for folders and Argus for task manager actions there. The optional desktop session provides its own window switcher, Show Desktop and Run. The bar keeps its existing tray and update channel. Explorer remains the default shell.

[Smooth File Picker](https://github.com/damian5602/smooth-file-picker) adds an Arke-inspired dialog for choosing application icons and opening or saving Smooth settings. A compatible picker searches the running bar's index through process pipes. Turn it off under **Smooth Shell → Modules** to keep using Windows dialogs.

During a replacement session, **Ctrl+Shift+Esc** follows the Argus preference. Smooth handles tray icon updates without Explorer and tells Recovery how much screen space to reserve for the bar. Use the combined Smooth Shell installer and select the taskbar component to install matching builds. Test shell replacement in a disposable Windows account first.

Enable **Liquid Glass** with a live background to share the bar's current monitor capture with installed Smooth Shell windows. The bar renders a separate lens for each visible surface. GPU mode excludes participating windows from screen captures. Choose **Recording** for screenshots. If the bar stops, the modules return to a local translucent background.

![Smooth Shell running over the demo desktop in Recording mode](docs/images/shell-glass.png)

## Windows and Linux features

On Windows, group pins, adjust app volume with Ctrl and the mouse wheel, and follow transfers, game scores and respawn times on app icons. In game mode, new notifications appear silently in a single, click-through island at the bottom centre of the active full-screen game. [See the setup guide](docs/windows-features.md) for CS2, League of Legends, Epic, Home Assistant, Codex CLI, Claude Code, printers and hardware monitoring.

![Windows app bar with sample badges, microphone activity, respawn timer and game scores](docs/images/game-status.png)

Linux includes a CPU/GPU monitor and a Task View launcher for GNOME, KDE Plasma, Cinnamon and Xfce. Per-user installations update automatically. The full bar runs on Windows 11.

<p align="center">
  <img src="docs/images/printer-history.png" width="48%" alt="Windows print progress and temperature history">
  <img src="docs/releases/0.6.26/linux.png" width="45%" alt="Linux CPU and GPU monitor with sample readings">
</p>

## Smooth for Windows

Smooth takes the place of the taskbar, the Start menu, Alt+Tab and the quick settings. It is one native program
written in Rust, drawn by the compositor that Windows itself uses. A small guard helps restore the taskbar. Optional hardware readers run separately.

> **State: 0.6, early.** It runs, and it is careful with your taskbar, but it is young, so expect
> rough edges. `smooth --try` runs beside the Windows taskbar and leaves keyboard shortcuts with Windows. It shares your Smooth settings.

## Requests and bug reports

[Write a prompt or report a bug](docs/requests.md) with a short example, expected behaviour and a screenshot.
For code changes, see [Contributing](CONTRIBUTING.md).

## What it does

| Feature | Guide |
|---|---|
| Search | [Built-in file index and Windows Search](#file-indexing) |
| Home Assistant | [Windows setup wizard, light tiles, wheel dimming and entity editing](docs/windows-features.md#home-assistant) |
| Calendar | [CalDAV account discovery, ICS, refresh intervals and event colours](#calendars) |
| Bar | [Island positions](#island-positions), [Pill controls](#pill-controls), [battery levels](#accessory-batteries), [appearance and settings search](#appearance-and-settings) |
| Activity | [Game downloads](#game-downloads), [browser downloads and qBittorrent](#optional-integrations), [3D printing](#3d-printers) |
| Hardware | [Network usage by app](#status-and-network), [CPU and GPU readings](#cpu-temperature) |
| Installation | [Setup and update checks](#getting-it) |
| Performance | [RAM, CPU, indexing and local diagnostics](#what-it-costs) |

This fork includes selected features and fixes from [Smooth 0.7.0](https://github.com/fursonek/smooth/releases/tag/v0.7.0) and the notification fixes from [0.7.1](https://github.com/fursonek/smooth/releases/tag/v0.7.1). [Configure alerts and quick settings](docs/windows-features.md).

**The bar** has one island per thing: apps, date and weather, memory, processor, disks, network, AI plan limits, GitHub
activity, screen time, wallpaper. Drag islands and apps to reorder them. Icons grow under the pointer, windows show live
previews that can be dragged to where the window should go, a program that wants you turns amber. It appears on every
screen, at the bottom or at the top. Centre the islands or position them manually. The bar can hide automatically, always or only
while a window reaches it: touch the edge of the screen and it comes out from under the pointer, spreading to both
sides.

Hover over a player on the bar to play, pause or skip tracks from its window preview. Smooth shows the controls the
player offers to Windows when it can match the app to a single media session. Turn off *Settings → Panels → Home panel → Music*
to hide these controls.

**It answers to the touch.** Icons give way when pressed and hop when they open something, until its window is there. Buttons
light up from the point of the click, islands rise to meet the pointer. There is a calm style without the bounces, and
three speeds.

### Island positions

![Manually spaced islands with the apps in the centre](docs/releases/0.6.23/bar-manual.png)

Open **Settings → Bar and islands → Bar → Islands** and turn on **Manual island positions**. Drag the pill or a widget to leave a gap.
The app icons stay in the centre when space allows. Smooth remembers positions as a fraction of the available width.
Choose **Reset island positions** to clear the gaps or turn off manual positioning to return to the compact row.

Enable **Lock island positions** in Settings or right-click the bar to lock or unlock the layout. You can still reorder app icons.

### Pill controls

<img src="docs/images/pill-switching.gif" width="600" alt="The pill cycles through a focus timer, Steam download, 3D print and music. The blue dot marks the selected activity.">

Use the mouse wheel over the pill to switch between a timer, individual downloads, a 3D print and music. The highlighted dot marks the selected item. Choose their priority in *Settings → Bar and islands → Pill / Notch*. The classic pill can open Home after a 550 ms hover.

To adjust system volume over the pill or clock, enable **Volume · Mouse wheel over the bar** under *Settings → Bar and islands → Bar → Islands*. It is off by default. Switching between pill items takes priority over desktop and volume controls. Ctrl + wheel on an app icon still adjusts that app's volume independently.

On Windows, choose **Notch** on that page to move the pill to the top centre of the screen. Hover over the drop for 200 ms or click it to expand. It folds back 450 ms after you leave. The expanded Notch stays attached to the top edge. Set **Drop width** from 30 to 120 px and **Drop height** from 8 to 24 px. The default is 40 × 15 px. You can hide the dot, adjust both delays, turn off the stretch animation and control the two shadows separately. **Shadow under the pill** also applies to the classic pill. New notifications and track changes appear automatically. Move onto the player to reveal the playback controls. In full-screen games, notifications stay at the bottom.

![Notch demo with playback controls and a notification](docs/releases/0.7.34/notch.gif)

![Notch controls and the grouped settings sidebar](docs/releases/0.7.34/preview.png)

**The pill** can show a sound wave, a timer, an event, a notification, a volume change, microphone or camera activity,
or a login code. Click a download or the idle pill to open Home. Click an update title to open its release notes.

Home includes a player, timer, focus mode, notifications, to-do list and calendar. Type “Dentist at 3 pm tomorrow”
to add an event. Drop files on the pill to keep them in the stash and drag them out to another app later.

**What you copied** opens with <kbd>Win</kbd>+<kbd>V</kbd>: texts, links, colours, files, and pictures you can actually see.
Type to search, arrows to choose, and <kbd>Enter</kbd> puts it right where you were typing. What you use often can be kept for good.

**A screenshot** flies into the pill and waits there for a few seconds. Drag it straight into a chat or a folder, or point at it for a
closer look and draw on it. If you do nothing, it goes away by itself, and is in the list if you need it later.

![Clipboard history with search](docs/releases/0.7.29/clipboard.png)

**Start and search** open with the Windows key: apps, Steam games, settings, files, sums, a few words with a meaning
of their own (`timer 10`, `yt lo-fi`, `gh rust`), and the web. A right click on an app pins it, runs it as administrator, shows where
its file is, or uninstalls it.

### File indexing

Smooth searches file and folder names through Windows Search by default.
To use Smooth’s own index, turn on *Settings → Panels → Start and search → Find files → Built-in file index*.
Smooth saves a compressed snapshot of local file and folder names after a complete scan. Windows DPAPI protects the file for the
current user. At startup Smooth searches the saved names while checking the drives in the background. New or renamed
files become searchable as their directories are checked. While running, Smooth tracks additions, moves, renames and
deletions in memory. *Refresh* bypasses the snapshot and detects newly mounted drives.

Smooth stores each folder name in its parent and reconstructs full paths for search results.
A temporary search buffer handles case and accents. See [measurements](#what-it-costs) for a large index.

It skips reparse points, AppData, Start Menu, the Recycle Bin and System Volume Information. File contents are never read by the index.
Indexing progress appears in Start and search settings. Later scans use the last completed count to estimate the percentage. Turning off *Find files* or *Built-in file index* removes the snapshot and the saved count.

![Built-in file index, item count and manual refresh](docs/images/file-index.png)

### Windows controls

**Alt+Tab** shows live windows. Type to filter, press a number to jump, Delete to close.

**AI plan limits** of all your accounts are one small mark on the bar, a ring for each that empties as the plan is used,
quiet until little is left. A click shows how much of every limit is left, when it starts over, and whether it will last at
this pace. The numbers come from what other programs keep on your computer: [T3 Code](https://github.com/pingdotgg/t3code)
(every account you use in it), the Claude app, Claude Code, Codex, or [any file or address of your own](#limits-from-anywhere).

**Agents.** If you let several of them work in T3 Code, the pill can tell you when one is done, has a question or needs your
permission, and a click opens that thread. Off until you switch it on under *Notifications*.

*Settings → Notifications and games → Notifications → CLI* connects Codex CLI and Claude Code to the pill. [How to enable and remove the hooks](docs/windows-features.md#terminal-notifications).

**Quick settings** hold Wi-Fi, Bluetooth, sound output, a volume for every app, brightness (external monitors too), power
mode, colour picker, night light, and the icons other programs keep in the notification area.

![Quick settings and the per-app volume mixer](docs/releases/0.7.32/mixer.png)

### Appearance and settings

Choose **Classic** or **Glass** in *Settings → Appearance → Glass → Theme*. Glass adds soft highlights to islands and controls.
Adjust **Reflections** to change their intensity. A subtle glow follows the pointer unless you choose *Calm* or disable Windows animations.
Set **Transparency** from 5% to 100% independently of blur and reflections. At 100% the background tint disappears. In HDR games, live notifications retain some tint for readability.
Both themes support light, dark and automatic colours. Keep your accent or choose *Automatic* to match the wallpaper.

### Liquid Glass

![Liquid Glass in Recording mode with a neutral background and green controls](docs/images/glass-settings.png)

On Windows 11, open **Settings → Appearance → Glass**, choose the **Glass** theme and **Live** background, then turn on **Liquid Glass**. Choose a mode according to what you want to capture.

| Mode | Frame limit | Screenshots and recordings |
| --- | --- | --- |
| **GPU** | 30–265 FPS | Windows hides Smooth to prevent the bar from reflecting itself. This mode keeps frames on the GPU and supports 16-bit floating-point HDR. |
| **Recording** | 30–60 FPS | Smooth stays visible. Windows Magnification samples the areas behind the islands and panels, excluding Smooth only from its own view. This mode uses 8-bit pixels and samples less often when the background is still. |

Both modes apply refraction on the GPU. Smooth processes frames locally without saving or sending them. If capture stalls, Smooth uses system blur while it retries. In automatic game mode, capture runs only while the notification island is visible. GPU mode waits for the Windows permission result before starting capture, including when returning from a full-screen game. The border remains if access is denied or another app requires it.

Turn off **Accent on background** to keep the glass neutral while buttons and sliders retain your accent. Select **Wallpaper** to refract just the wallpaper without capturing the display.

The Recording mode was inspired by the [Magnification approach in 123gg456atonix/smooth](https://github.com/123gg456atonix/smooth/blob/c8ba182245dcdab1b4cb2293506675ba6e6cd8a5/crates/platform/src/wallpaper.rs#L74).

![A white line on the wallpaper bends at the edges of a Smooth notification](docs/images/liquid-glass.png)

Use the search field to jump to a control. The settings window stays open when you click another app, so you can
check the effect of transparency and blur against different backgrounds. Controls support keyboard navigation and screen readers.

The Windows build offers **40 languages** under *Settings → General → Basics*. Some fork-specific labels use English in the 24 additional languages. Smooth follows the display language of Windows, or the one you choose under *Settings → General → Basics*. A better word
or another language is [a small change](CONTRIBUTING.md#languages).

| Keys | |
|---|---|
| <kbd>Win</kbd> or <kbd>Ctrl</kbd>+<kbd>Esc</kbd> | Start and search |
| <kbd>Win</kbd>+<kbd>X</kbd> or right-click Start | System tools, Terminal, Task Manager and power options |
| <kbd>Win</kbd>+<kbd>Tab</kbd> or click Task view beside Start | Switch windows and desktops in Smooth Task View when enabled in Smooth Shell, otherwise use Windows Task View |
| <kbd>Win</kbd>+<kbd>1</kbd>…<kbd>9</kbd> | that app on the bar; with <kbd>Shift</kbd> a new window |
| <kbd>Win</kbd>+<kbd>A</kbd> | quick settings |
| <kbd>Win</kbd>+<kbd>N</kbd> | notifications in the home panel |
| <kbd>Win</kbd>+<kbd>Ctrl</kbd>+<kbd>V</kbd> | volume of each app, and where the sound goes |
| <kbd>Win</kbd>+<kbd>B</kbd> | focus the first notification-area icon in quick settings. Use the arrows to choose one and <kbd>Shift</kbd>+<kbd>F10</kbd> or the Menu key to open its menu |
| <kbd>Win</kbd>+<kbd>V</kbd> | what you copied; <kbd>Ctrl</kbd>+<kbd>Enter</kbd> copies it without pasting, <kbd>Ctrl</kbd>+<kbd>P</kbd> keeps it, <kbd>Ctrl</kbd>+<kbd>Tab</kbd> shows only pictures, texts or files |
| <kbd>Alt</kbd>+<kbd>Tab</kbd> | windows |
| middle click on an app | new window by default. Turn on *Settings → Bar and islands → Bar → Apps → Middle-click to close an app* to close all its windows instead |
| drag a window's preview | move the window there, also to another screen; <kbd>Esc</kbd> puts it back |
| right click | menu; <kbd>Shift</kbd>+right click on a notification-area icon to pin it, unpin it or end its program |

Choose which system shortcuts Smooth handles in *Settings → General → Shortcuts*.

Settings open in a separate window. Drag the header to move it, minimize it or leave it open while using Start and other apps.
Close it with the × button or Alt+F4.

Start and search expand from the app icons. Click a widget to expand it in place. Click the date or time to open the calendar in the status island.
Turn on *Settings → Bar and islands → Bar → Floating panels* to open Start, search, quick settings and other panels above the bar without moving its icons.
If the bar is at the top, panels open below it. Turn the switch off to let the islands expand again.

To show the bar on the main monitor alone, turn off *Settings → Bar and islands → Bar → On every screen*. With a bar on every screen, *Open apps* below it chooses
whether each shows all open apps or only those with a window on that screen.

Turn on *Settings → Bar and islands → Bar → Islands → Show desktop* for a button in the corner that works like <kbd>Win</kbd>+<kbd>D</kbd>.
Click it to show the desktop and click again to bring your windows back. Drag it along the bar to move it.

When Smooth replaces the Windows taskbar, it asks apps to restore missing tray icons at startup and when you open quick settings. This includes apps that register through the classic Windows 10 notification area.

To keep a notification-area icon on the bar, open quick settings and choose *Pin icons* beside *In the background*.
You can also use *Settings → Bar and islands → Bar → Tray icons*. Pinned icons appear together while their apps are running.
Drag the group to move it. When space runs out, select the count to see the rest in quick settings.

## Taskbar recovery

In **Settings → General → Basics → Windows**, enable **Replace the taskbar**, then **Strict taskbar replacement**. Smooth keeps Explorer running so your desktop, tray and Task View remain available.

![Strict taskbar replacement in General settings](docs/images/strict-taskbar.png)

Strict mode enables **Start with Windows** and takes over the taskbar before loading integrations. The scheduled task has no added delay. Windows may still show its taskbar briefly during sign-in. If task registration is unavailable, Smooth uses the Windows startup list. You can turn off startup separately.

Smooth responds when an Explorer taskbar reappears. Strict mode also checks every display once a second in case Windows misses an event. You can still choose which monitors show Smooth under **Bar and islands**.

A guard restores the Windows taskbar when you quit. In strict mode it also retries crashes during the first minute. After three consecutive crashes it leaves the Windows taskbar visible. To restore the taskbar manually, run `smooth.exe --restore`.

## Getting it

Download the **Setup.exe** installer from the [latest release](https://github.com/damian5602/smooth/releases/latest)
for a per-user installation. For a portable copy, download `smooth.exe` and run it directly.
Close a running copy before switching builds.

```
smooth.exe --try        beside the Windows taskbar, no keys taken
smooth.exe              the real thing
smooth.exe --install    copies it to your programs, with a shortcut
```

The file is not signed, so Windows may warn about it the first time. To build it yourself, get [Rust](https://rustup.rs) and the
Visual Studio C++ build tools, and run `cargo build --release`; the program is then in `target\release`.

`--quit` ends it, and `--uninstall` (or *Installed apps* in Windows) removes it, with everything it added elsewhere. Settings, to-dos and the rest live in
`%LOCALAPPDATA%\Smooth`; `config.toml` can be edited by hand. They are only deleted if you say so.

Smooth targets Windows 11 on x64.

**Updates** come from [damian5602/smooth releases](https://github.com/damian5602/smooth/releases). Install this fork once
with the setup program or run the install command above. Background checks normally run every six hours.
Turn them on or off in **Settings → System → About**.

- **Version 0.6.23** can install updates automatically. Clear **Install updates automatically** to stop automatic installation.
- **Version 0.6.24 and later** check release metadata and wait for your choice in the pill.

<img src="docs/releases/0.6.24/pill-update-offer.png" width="357" alt="Example update prompt with Update now and Dismiss buttons">

The version shown above is an example. Click the version to read the release notes.
**Update now** downloads the executable, verifies its size, GitHub SHA-256 digest and version, and restarts Smooth.
**Dismiss** skips that version across restarts. You can still install it from **Settings → System → About**.
Smooth can restore its previous executable if startup fails.

![The release notes window](docs/releases/0.7.32/news.png)

## Optional integrations

On first installation choose your update preference and optional AMD temperature and live network readings.
Ready readers keep their existing settings. Both missing tasks can be approved in one Windows prompt.
The optional PawnIO driver has its own confirmation and may require separate elevation.
Updating the user copy leaves these privileged components in place.

- **Settings → Integrations → Downloads** enables downloads from the local qBittorrent Web UI. Enter its loopback port, or 0 to turn it off.
  Smooth only reads a local API already accessible without credentials. Keep your authentication settings enabled.
- Enable [browser downloads without extensions](#browser-downloads-without-extensions) there for Firefox, Chrome, Edge, Brave, Opera or Opera GX.
- For the optional Chrome or Edge extension, enable **Browser downloads** (Native Messaging) there and load the opened folder in developer mode
  at chrome://extensions or edge://extensions. The extension sends file names and counters to the local Smooth host.
  It skips private downloads. Remove the extension in the browser when you no longer want it.
- Enable the Batteries island to see supported Bluetooth, HID and XInput devices. Coarse readings are shown in steps.
- Configure 3D printers in Settings. Their island hides by default when all configured printers are disconnected.

## Credits

- [Original Smooth](https://github.com/fursonek/smooth) by fursonek and the Smooth contributors. [GPL-3.0-only](LICENSE).
- [Manual island positions and locking, PR #700](https://github.com/fursonek/smooth/pull/700) by raizelkisuke. Adapted for Task View, printer visibility and expanding widgets.
- [App badges, PR #1040](https://github.com/fursonek/smooth/pull/1040) by Marco Fariña and [app progress, PR #1549](https://github.com/fursonek/smooth/pull/1549) by MihCWats. Smooth adapts their tray code to this fork's download rings.
- [Tray icon recovery, PR #1194](https://github.com/fursonek/smooth/pull/1194) by MihCWats.
- [Wallpaper Engine report #545](https://github.com/fursonek/smooth/issues/545) and [input window fix #415](https://github.com/fursonek/smooth/pull/415). This fork also keeps the visual overlay narrower than the monitor.
- [Fork source and changes](https://github.com/damian5602/smooth) maintained by damian5602. See [release notes](CHANGELOG.md).
- [Plyline Slicer 0.1.4](vendor/plyline/README.md) by Damian Owczarek. The adapted network printer sources are included under [AGPL-3.0-or-later](vendor/plyline/LICENSE).
- [PawnIO.Modules 0.2.12](crates/platform/vendor/pawnio/README.md) by namazso. The signed AMD module and corresponding source are included under [LGPL-2.1-or-later](crates/platform/vendor/pawnio/COPYING).

## What it costs

These measurements predate 0.6.26. New sensors and game integrations may change the results.

Smooth averaged **89 MiB of RAM** in a test profile using Windows Search and **324 MiB** in a daily-use
profile with **4.8 million files and folders** in the [built-in index](#file-indexing).
Windows Search is the default. We measured the x64 build during development of 0.6.24.

| Main process | Windows Search | Built-in index |
|---|---:|---:|
| Average working set (RAM) | 89.1 MiB | 324.0 MiB |
| Working set range | 88.9–89.3 MiB | 323.9–324.1 MiB |
| Average private commit | 36.1 MiB | 266.4 MiB |
| Index buffers inside Smooth | 0 MiB | 167.6 MiB |

The test profile used about **235 MiB less RAM (72%)**. It ran in `--try` mode with the same island layout,
without personal integrations, clipboard history or notifications. Those differences also affect memory use.
The table covers only the Smooth process. It excludes Windows Search, the guard and optional helpers.

Both profiles ran side by side for 30 seconds. We took 15 readings at two-second intervals after the scan finished.
The test PC ran Windows 11 build 26300 on a Ryzen 9 9950X3D and Radeon RX 9070 XT with one 2560 × 1440 display.

### Other measurements

In two earlier sessions with the built-in index, the main process averaged **286 MiB** and **311 MiB** after
a restart and scan. The CPU, memory and network islands were active. The second session included opening Settings.

| Measurement | Observed range |
|---|---:|
| x64 executable | 8.38–8.40 MiB |
| Compressed index on disk | 54.7–54.8 MiB |
| Guard working set | 4.6–4.7 MiB |
| Main process CPU usage across 32 logical processors | 0.015–0.031% |

The first run with an older index peaked at **450 MiB** while converting it. In a separate test loading the same
snapshot, the compact index reduced additional private commit from 347 to 192 MiB. Loading took 3.69 seconds
instead of 3.22 seconds. The median time for a `smooth` query rose from 47 to 53 ms across five runs.

### Check your own memory use

While Smooth 0.6.24 or later is running, run `smooth.exe --diagnostics`. Smooth writes a local snapshot to
`%LOCALAPPDATA%\Smooth\memory.json`. If `index_scanning` is `true`, request a fresh snapshot after the scan finishes.
The report breaks down the index, icons, previews and other buffers. Their sizes only account for part of the working set.
Smooth also reports cumulative CPU milliseconds for currently running threads, grouped by name in `live_thread_cpu_ms`. Compare two snapshots for the same running workers. Threads that have exited are absent.

The Windows report includes a `startup` section. Both times start when Smooth enters `main`. `first_submit_ms` marks the first visible bar submitted to Windows. `first_visible_ms` estimates presentation after the composition commit and a DWM flush. A missing measurement is `null`, for example while the bar stays hidden. `cached_icons` counts the icons loaded from the last session.

## Privacy

On Windows, Smooth keeps the last app order, pins and icon pixels in `bar.cache` in its data folder. The normal Windows profile protects this file with DPAPI. The preview excludes window titles and notification content. Smooth refreshes it from live data after launch. You can delete the cache while Smooth is closed.

Smooth has no telemetry and requires no account. Background update checks contact GitHub by default.
GitHub receives the client’s IP address and user agent. You can disable these checks in *Settings → System → About*.

| Feature | Data and destination |
|---|---|
| New versions | Release metadata, optional preview and executable from [GitHub](https://github.com/damian5602/smooth/releases) |
| Accessory batteries | Smooth saves names, device types and reading methods locally in `%LOCALAPPDATA%\Smooth\accessories.json`. It keeps no charge history. |
| 3D printers | Status, camera and supported controls go to the printer or server you configure |
| Local browser downloads | The optional readers use browser download metadata and file sizes. Smooth does not save download URLs or read the contents of downloaded files. |
| Chrome, Edge and qBittorrent | The extension uses local native messaging. qBittorrent uses the local Web UI. |
| Lyrics | With lyrics enabled, Smooth sends the song title and artist to [LRCLIB](https://lrclib.net). |
| Weather | what you type to find your town, then its coordinates, to [Open-Meteo](https://open-meteo.com) |
| Home Assistant | Local mDNS discovery during first setup or manual refresh. The selected server handles sign-in, provides entity states and receives light commands from tile clicks and wheel adjustments. |
| GitHub activity | your public contributions page, once you enter a user name |
| Calendars | the `.ics` addresses you add, or your CalDAV user name, app password and requested date range sent to your calendar server over HTTPS |
| AI plan limits | the `https://` addresses you add, if any |

Login codes are found by looking at notifications on your computer, stay there, and are never written to the disk unless you
pin one. Windows OCR reads text from clipboard pictures locally. Links can be displayed as QR codes. Under *Settings → System → Privacy*, choose when unpinned items expire. Smooth protects new clipboard history writes with Windows DPAPI in the default folder. A custom `SMOOTH_HOME` folder stays portable and unencrypted. Pictures shared with another app remain readable on disk. Clipboard history stays on your computer. It can be switched off, and
leaves out what password managers mark as private. AI plan limits come from files T3 Code, the Claude app and Codex keep on
your computer and from the status line of Claude Code, which you can connect and disconnect in the settings; Smooth never
signs in anywhere for them. The pictures of people in notifications come from the list of notifications Windows keeps, which
is only read while the home panel, the pill or login codes need it.

## Browser downloads without extensions

Open **Settings → Integrations → Downloads**, turn on **Downloads**, then enable
**Firefox** or **Chrome · Edge · Brave · Opera · Opera GX**. Both switches are off by default. Neither requires developer mode.

![Local download tracking in Notifications settings](docs/releases/0.7.28/opera-gx-settings.png)

- **Chrome, Edge, Brave, Opera and Opera GX** — Smooth matches `.crdownload` and `.opdownload` files in the Windows Downloads folder to entries in
  the browser's local `shared_proto_db` logs for `Default` and numbered profiles. Opera and Opera GX also support older profile folders and GX side profiles. Smooth skips unmatched files
  and downloads saved elsewhere. If the Chrome or Edge extension also reports the same download, it takes priority.
- **Firefox** — Smooth checks the profiles in `%APPDATA%\Mozilla\Firefox\profiles.ini` for `downloads.json`.
  It skips private entries and tracks the matching `.part` file on a local drive.

The pill shows a download once the file grows. Open Home for transferred bytes and speed.
Browser progress shows two decimal places. Smooth estimates time remaining from the smoothed transfer speed. Both require a known total size. Idle checks run every five seconds and active
transfers refresh every 750 ms. Very short downloads can finish between checks. Smooth reports completion
only when the partial file disappears and a matching final file appears or changes. An explicit error from
Firefox can trigger a failure notification.

### Download rings on app icons

![The app bar showing simultaneous Firefox and Steam downloads](docs/images/app-downloads.png)

Open and pinned apps show a ring for the first active download from each client, even while the pill shows something else.
A dashed ring means the total progress is unknown. Hover over the app icon for the file or game name and percentage.
Pinning a hidden app again brings it back to the bar.

## Game downloads

![Steam download with the client icon and remaining time](docs/releases/0.6.23/pill-download.png)

The pill shows the client icon and remaining time in hours, minutes and seconds. Downloads longer than a day still show total hours. If Smooth cannot load the icon, it uses the client’s initial. The time field shows `--:--` until a speed estimate is available.

For one active Steam download, Smooth uses the network rate Steam writes to its content log, typically about once a minute. Between checkpoints this rate limits the progress inferred from disk writes, so unpacking files cannot push the estimate beyond the network budget. The byte count, percentage and remaining time use the same progress estimate. A new checkpoint overrides it. If the rate is missing or stale, Smooth uses measured progress. Times can differ from Steam’s internal estimate, especially after a speed change. This works with or without Smooth Shell.

Active Steam transfers refresh every two seconds. Other active downloads refresh every 750 ms. When idle, Smooth checks for new transfers every five seconds.

Open the pill to see the browser or client icon beside each transfer. The list also shows progress reported through the Windows taskbar, including File Explorer operations. A client with tracked downloads appears only once per download. Select a row to return to its window when available. A letter stands in for an unavailable icon.

Turn the download monitor on or off under **Settings → Integrations → Downloads**. The pill shows the game, launcher, progress and an estimated time remaining when available. Click the pill to open Home. Click a download notification to return to the launcher window when available. The pill can notify you with a chime on completion or failure, subject to notification and focus settings.

Smooth skips Steamworks Common Redistributables. For a single active Steam game, ≈ before the percentage marks an estimate from Steam process writes since the latest checkpoint. Each new checkpoint replaces the estimate. Smooth reads local Steam manifests, chunk progress journals and content logs, Epic Games Launcher logs and pending installation metadata, and Heroic installation logs. For a fresh Epic installation, the sizes of staged files can provide an approximate percentage. ETA depends on observed changes or a value supplied by the launcher. GOG Galaxy, Battle.net, Ubisoft Connect, EA app, Riot Client and Xbox support is limited to percentages exposed in window titles. For those clients only an observed transition to 100% triggers a completion alert. Closing a window or pausing a transfer does not count as completion.

Smooth also reads the [Epic 0.139.0 queue and accessible progress controls](docs/windows-features.md#epic-games-launcher). Support for older Epic launchers remains available.

## Accessory batteries

Open *Settings → Bar and islands → Bar → Islands → Batteries* for supported Bluetooth, USB/HID and Xbox accessories.
Turn on **Show on the bar** to keep the lowest charge visible. Click the island for individual readings.
XInput controllers may report a level in steps.

Smooth also reads the battery directly from compatible Logitech HID++ 2.0 receivers.
The **PRO X3 SUPERSTRIKE** was tested with its original LIGHTSPEED USB receiver (`046D:C54F`).
Smooth checks supported LIGHTSPEED, Bolt and Unifying receivers for devices that report a percentage
through Unified Battery or Battery Status. Other proprietary dongles need a Windows battery reading or
a compatible reader. A sleeping device can disappear until it responds again.

**Low battery** shows red device icons at **15% or below** beside Sound when the separate
Batteries island is hidden. With the island enabled, the icons appear there alongside the lowest reading.
Up to four icons appear before an overflow count. Hover for names and levels or click to open the full list.
Smooth checks once a minute and every ten seconds with the battery panel open. Only devices with a current reading
appear on the list. Smooth remembers the type and last successful method by device name across restarts.

<img src="docs/releases/0.6.24/status-low.png" width="475" alt="Status island with low mouse, keyboard and headphone batteries">
<img src="docs/releases/0.6.24/bar-batteries.png" width="194" alt="Batteries island showing the lowest charge and three low devices">

<img src="docs/releases/0.6.24/preview.png" width="436" alt="Individual mouse, keyboard, headphone and controller readings">

## Status and network

The weather panel shows an hourly forecast, UV, sunrise or sunset and optional air quality.

![Weather and hourly forecast](docs/releases/0.7.28/weather-hourly.png)

The status island keeps its controls visible when expanded. Switch between weather, quick settings, sound, power and the calendar without closing the panel. Floating panels keep the original controls on the bar.

The network widget lists up to five apps by downloaded bytes over the past minute. For current download and upload speeds, enable **Live app speeds** in *Settings → Bar and islands → Bar → Network*. Approve once with your own Windows administrator account. Once enabled, the reader starts with Smooth and keeps measuring in the background, even when the widget is closed or shows the one-minute totals. It keeps the latest one-second sample in memory. It reports process IDs and byte counts to Smooth. It does not record traffic to disk. Disable it in Settings → Bar and islands → Bar → Network to remove its scheduled task and protected executable. Uninstalling Smooth removes these too.

## CPU temperature

Under *Settings → Bar and islands → Bar → Processor*, choose whether to show the GPU and a chart on the bar. Hover over the expanded
history to see a reading and its time. Temperature readings depend on the sensors available on your hardware.

Smooth shows power readings where available, temperature warnings and per-app CPU and memory spike detection.

![CPU and GPU readings with power history](docs/images/power-history.png)

On supported AMD Zen processors, open Settings → Bar and islands → Bar → Processor and enable PawnIO. If you already enabled it in an earlier build, click **Set up**. Installing a missing PawnIO driver requires separate confirmation.

Approve setup once with your own Windows administrator account. Task Scheduler starts the dedicated reader in Program Files at sign-in. Smooth can also start it on demand, without another prompt. The bar keeps its normal privileges. No password is stored. Disabling PawnIO or uninstalling Smooth asks for approval to remove the task and reader. The driver stays installed.

## 3D printers

Open *Settings → Integrations → 3D printers* to choose a connection and enter a name and address.
Moonraker and OctoPrint support monitoring and confirmed axis homing. The five
[Plyline integrations](vendor/plyline/README.md) provide monitoring only.
Smooth checks every 30 seconds with monitoring enabled, refreshes when the widget opens and checks every five seconds while it is open.
When available, the widget shows nozzle and bed temperatures, progress, time left and a camera preview.

| Connection | Address and credentials |
| --- | --- |
| PrusaLink | Enter the user (usually `maker`) and password for Digest, or leave the user empty for an API key. |
| Bambu Lab LAN | Enter the printer IP, serial number and LAN access code. Use a trusted LAN. The printer certificate is self-signed and its identity is not verified. |
| Creality OS | Enter the printer IP. Stock firmware uses WebSocket port 9999 by default. |
| Duet | Enter the RepRapFirmware 3 or DSF address and optional password. |
| Repetier-Server | Enter the server address including its port, API key and printer slug. An empty slug selects the first printer. |

Credentials are protected with Windows DPAPI. Use a trusted network for local HTTP devices.
A manual JPEG or MJPEG URL overrides automatic camera discovery. PrusaLink needs a manual camera URL.
With several printers, the bar prioritizes printing, then paused jobs, then faults. Select a different printer in the
open widget to keep watching it. A confirmed finish or fault after a printing or paused report triggers a single alert.
Click the alert to open the affected printer. A lost connection or a return to idle alone does not trigger an alert.

Smooth shows layer counts, nozzle and bed history, milestone alerts and Moonraker model thumbnails where available.

![Printer layer and temperature history](docs/images/printer-history.png)

## Calendars

![Calendar discovery](docs/releases/0.6.22/settings-discovery.png)

Under *Settings → Integrations → Calendars*, paste an `.ics` feed and press Enter. For CalDAV, enter the HTTPS address of your
CalDAV account, your user name and an app password. Choose *Find calendars*, then *Add* beside each calendar you want.
*Account calendars* opens the list again. If your server does not list calendars, enter the direct collection URL
and choose *Connect*. Include any trailing slash. Re-enter the same collection URL and user name to replace a password.
Smooth uses HTTP Basic over HTTPS and limits discovery to the same host and port. It does not follow CalDAV redirects.

Each calendar has its own visibility switch, connection status, last sync time and *Refresh* button.
Choose an interval of 1, 5, 15, 30, 60 or 180 minutes. The default is 30 minutes. Hidden calendars still refresh,
so showing one again works offline. Both sources are read-only. Events you add in Smooth stay on this PC.
With *Automatic* selected, events use their own colour when available, then the calendar colour from CalDAV or ICS,
then the Smooth accent. Choosing a swatch overrides the colours on this PC. Smooth never changes the server.
Click an event in the calendar or in Home to read its time, location and description. Click the selected date or the extra event count
to see the whole day. Back or Esc returns to the previous view.

Windows encrypts the CalDAV password for the current user. As with ICS, the last successful calendar response is cached
locally in plain text so events remain available offline.

## Limits from anywhere

*Settings → Integrations → AI limits → Something else* takes the path of a JSON file or an `https://` address. Whatever can write this
can put a limit on the bar:

```json
{
  "name": "Budget",
  "windows": [{ "label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200 }]
}
```

`used` is a percentage unless there is an `of`. `resets_at` is a date or Unix seconds, `minutes` is how long the limit runs; both
may be left out. For several accounts, give a list of these, or `{"accounts": [...]}`. The file is read again every few minutes.

## Known limits

- In a managed Smooth Shell session, **Win+Tab** and the button next to Start toggle the enabled Smooth Task View module. Click the desktop to dismiss it. Otherwise the button uses Windows UI Automation and requires Task view in Windows taskbar settings. Hide the Smooth button under *Settings → Bar and islands → Bar → Apps*.
- Night light and casting have no public interface, so those tiles open the page Windows has for them.
- While a program that runs as administrator is in front, Windows keeps its keys from normal programs, so the Windows key and
  Alt+Tab behave as usual there.
- Laptop battery and brightness controls and joining Wi-Fi networks have only been tested with simulated data.
- Touch screens, input method editors, games in exclusive full screen and ARM64 remain untested.

## The code

| | |
|---|---|
| [`crates/motion`](crates/motion) | springs that can be interrupted at any moment |
| [`crates/shapes`](crates/shapes) | colours, palettes from a wallpaper, rectangles |
| [`crates/compose`](crates/compose) | glass, shadows, text and springs on the Windows compositor |
| [`crates/core`](crates/core) | file index, configuration, search ranking, calendars and other platform-independent logic |
| [`crates/platform`](crates/platform) | windows, sound, media, notifications, network, accessory batteries, taskbar |
| [`crates/shell`](crates/shell) | the program |

[docs/DESIGN.md](docs/DESIGN.md) explains how it works and why. [CONTRIBUTING.md](CONTRIBUTING.md) says how to change it.
The original animated presentation is in [`film`](film).

## Licence

The program is free software under the [GNU GPL, version 3](LICENSE). `motion`, `shapes` and `compose` can be used in anything, under
MIT or Apache 2.0. Weather data by [Open-Meteo](https://open-meteo.com), CC BY 4.0.

Smooth is an independent project, not affiliated with or endorsed by Microsoft. Windows is a trademark of Microsoft.
