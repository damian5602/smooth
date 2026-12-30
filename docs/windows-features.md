# Windows features in Smooth

Smooth rendered the screenshots with sample data. The game icons use initials in the preview.

## App icons

![App icons, League of Legends and Counter-Strike 2](images/game-status.png)

- Right-click a pinned app, choose **Folder**, then choose another pin. Open the folder to launch or switch apps, add more pins or dissolve the folder. Removing a folder keeps the pins.
- Hold **Ctrl** and scroll over an app icon to adjust matching sessions on the active sound device by two percentage points per wheel step. The pill shows the app name and the highest level Windows reports for those sessions for 1.5 seconds. The pill expands away from the app icons to keep the same icon under the pointer. On crowded bars it shortens the meter or hides the name to keep the percentage visible. If no session responds, it shows **Not available**.
- Microphone and camera indicators use Windows activity reports. Discord, RustCord and Telegram show a count when the title includes one. When Discord or RustCord omits the count, Smooth counts alerts from Windows and the system tray on pinned and running icons. Opening the client resets this count. Muted channels and messages without desktop alerts may be missing. If no number is available, Smooth shows the app's own overlay when supplied.
- Click a Discord notification in the pill or Home to open its conversation. This also works with other Electron apps that register a notification activator and recognize the [notification tag](https://github.com/fursonek/smooth/commit/ffea01f380d5bbd9ee13da7d4a54c0feaf9e0148). When the callback is unavailable, Smooth opens the app.
- On Windows 10 and 11, Smooth [checks the notification database and log](https://github.com/fursonek/smooth/commit/e5fe98ae9227ebf3dde282e00645a9a06397cb1e) every 1.5 seconds for changes. A Windows signal triggers an immediate read and a follow-up after 150 ms.
- When Smooth replaces the Windows taskbar, the ring prefers [native app progress](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-itaskbarlist3). Explorer operations such as copying files also appear in the pill. Click the pill to return to the window. An app has to report progress for this to work.

![Before changing the volume](releases/0.7.29/before.png)
![App icons stay in place during the volume change](releases/0.7.29/volume.png)

## Bar and quick settings

Under **Settings → Bar and islands → Bar**, choose which islands appear on each screen and whether the mouse wheel switches desktops. Drop files onto app icons to open them. Rearrange tiles in **Settings → Quick settings** or use one brightness slider for supported screens. The Bluetooth panel can connect and disconnect supported headphones.

![Quick settings with brightness and volume sliders](releases/0.7.32/quick.png)

Choose the calendar reminder interval under **Settings → Panels → Home panel**. Configure Notch, song progress, lyrics and hover controls under **Settings → Bar and islands → Pill / Notch**. Click a reminder to open the calendar or use **Join** for a meeting link. A timer alert opens Home and a resource alert opens the CPU panel.

**Settings → System → Privacy** saves and loads settings as TOML. Keep this file private because it may include your name, location and app paths. Calendars, Home Assistant, printers, AI accounts and custom data sources stay on each PC. Review the file before loading it. Import replaces other preferences.

## Game scores

Under **Settings → Notifications and games → Games**, turn on the games you use. The full-screen visibility setting still applies. The information stays next to the game icon when you switch out of a match.

- **League of Legends** shows your team's kills first and seconds to respawn while your champion is dead. Smooth reads the active player name and player list from [Riot's Live Client Data API](https://developer.riotgames.com/docs/lol#game-client-api_live-client-data-api) at `127.0.0.1:2999` while the match window exists. It accepts Riot's self-signed certificate only on these two local requests. No account key is needed.
- **Counter-Strike 2** is opt-in. Enable it before starting the game or restart CS2. Smooth creates `game/csgo/cfg/gamestate_integration_smooth.cfg` in the Steam installation. The [Game State Integration](https://github.com/Counter-Strike-HUD/gsi-documentation/blob/main/STRUCTURE.md) receiver listens on `127.0.0.1:47632` while the CS2 task is present. It checks a per-installation token, displays CT and T round scores, and shows **Next round** for four seconds when the new round starts or the local player respawns. A death alone never triggers the notice. Click the desktop notification to return to the game. The person icon and underline mark your own team (blue CT, gold T), even when you spectate someone else after dying. The bar shows the round number when available. C4 events appear in amber when planted, red-orange on explosion and green on defusal. There is no predicted respawn time. Disabling the option removes only the unchanged Smooth file.

![CT player after a defusal](images/cs2-defused.png)

![C4 explosion in the CS2 score display](images/cs2-exploded.png)

While a full-screen game is in the foreground and automatic game mode is active, Smooth shows notifications as a single silent island centred along the bottom of the game display, even when the bar is at the top. Clicks pass through to the game. With Liquid Glass GPU enabled, only the notification island renders refraction during gameplay. Capture pauses when the island closes. HDR notifications use a stronger tint for readability. Opening Start from a game gives the search field focus immediately. With Liquid Glass GPU enabled, the bar and Start appear together when the first frame arrives, with a 200 ms fallback. Switching to another app restores regular notifications. Do Not Disturb still applies.

![Next round notification during a game](images/cs2-round.png)

**CS2 connection check.** Next to the game icon, **GSI…** means Smooth is waiting for its first update. **GSI !** appears after ten seconds without data or when the receiver cannot start. Check the switch in **Settings → Notifications and games → Games**, then restart CS2 if the configuration was just created. **Menu** means the game is connected without a scoreboard. Smooth also displays scores during warmup and at the end of the match when the game supplies them.

## Epic Games Launcher

![Download rings](images/app-downloads.png)

Enable **Settings → Integrations → Downloads**. Older clients still use launcher logs and pending manifests. Epic 0.139.0 uses the local `com.epicgames.eglv2` queue and log. Smooth matches the game name to accessible controls for the percentage and remaining time. If the launcher hides those controls, the game can appear without a percentage. A pause overrides an outdated active queue entry. Closing the launcher alone never confirms completion.

## Terminal notifications

![Codex CLI permission request](releases/0.7.28/pill-codex.png)

Click the message to bring the originating window to the front. The × dismisses it. Smooth looks for the application or terminal that launched the hook. If the launcher has exited, Smooth checks for a unique matching window. Multiple sessions can share one terminal window. Smooth cannot switch tabs within it. If the window has closed or the match is ambiguous, the pill shows **Not available**.

Enable **Codex CLI** or **Claude Code** under **Settings → Notifications and games → Notifications → CLI**. Keep **Show in the pill** enabled. Start a fresh session and review the hooks in `/hooks` if prompted.

Smooth adds command hooks for permission requests and the end of a turn. Claude Code also reports when it waits for input. The helper discards standard input and forwards the client, event kind and window handle to the running bar. It never grants permission. Do Not Disturb silences these messages.

- [Codex hooks](https://developers.openai.com/codex/hooks/) use `%CODEX_HOME%\hooks.json` or `%USERPROFILE%\.codex\hooks.json`.
- [Claude Code hooks](https://code.claude.com/docs/en/hooks) use `%CLAUDE_CONFIG_DIR%\settings.json` or `%USERPROFILE%\.claude\settings.json`.

Turn each switch off to remove the corresponding Smooth entries. Other hooks and status line settings are preserved.

## Home Assistant

### Light controls

![Home Assistant light tiles with sample brightness levels](images/home-assistant.png)

Click a light tile to turn it on or off. Scroll over a dimmable light to adjust brightness in steps of five percentage points. Scrolling up from off starts at 5%. Going down to zero turns the lamp off. Lights with a brightness bar support this control. Simple on/off lights ignore the wheel.

Open **Edit entities** at the bottom of the widget or in **Settings → Integrations → Home Assistant**. Use **Add**, the trash icon and the up/down arrows to change the selection and order. The first entry appears on the bar. **Apply** saves the list after checking the readings. The gear opens connection settings.


### Setup wizard

Open **Settings → Integrations → Home Assistant** or **Open settings** in the widget.

1. Choose your server from the [Zeroconf](https://www.home-assistant.io/integrations/zeroconf/) results. On first setup, Smooth listens for Home Assistant announcements for four seconds. Select **Refresh** to search again. If multicast is unavailable, enter the HTTPS address and select **Continue**.
2. Check the address before selecting **Sign in**. Complete [Home Assistant authorization](https://contributors.home-assistant.io/core/internals/auth-api/) in your default browser. Smooth waits up to three minutes on a temporary loopback port. Return to Smooth after approval. For a saved server, **Edit** opens the entity list with the existing credential.
3. Search by name or entity ID. Select **Add** for up to six entities. The first appears on the bar. Select **Apply** to verify the readings and save the connection. Closing the wizard before applying preserves the previous settings.

<p>
  <img src="images/setup-assistant.png" width="48%" alt="Choosing a discovered Home Assistant server">
  <img src="images/setup-ha-login.png" width="48%" alt="Sign in with Home Assistant or expand manual setup">
</p>

![Searching and adding Home Assistant entities](images/setup-ha-entities.png)

Use HTTPS whenever possible. Local HTTP requires an explicit switch and a private IPv4 address with a port. Use it only on a trusted network because credentials and readings travel unencrypted. Login uses PKCE. Windows DPAPI protects the refresh token for the current user and server. Smooth renews access automatically. **Remove** forgets the connection locally and requests revocation of the browser grant. If the server is offline, revoke the session in your Home Assistant profile.

### Manual setup

Enter the base URL, a long-lived access token and one to six comma-separated entity IDs such as `sensor.office_temperature, sensor.office_power`. Select **Connect**. In the wizard, expand **Manual setup** after choosing the address. Leave the ID field empty to load the catalog with a manual token. Smooth keeps existing manual connections and does not revoke manually issued tokens.

The wizard reads the [entity catalog](https://contributors.home-assistant.io/core/internals/rest-api/) during selection. The widget reads only selected entities. It refreshes immediately on opening, every second while open and every 10 seconds on the bar, including during games. Light controls use the [Home Assistant service API](https://contributors.home-assistant.io/core/internals/rest-api/) for the selected light and check the state again after sending a command. Other domains and unavailable lights are read-only.

## Performance

![Processor history](images/power-history.png)

- The processor widget shows watts when the AMD Zen PawnIO helper or the AMD ADL or NVIDIA NVML driver supplies them. To refresh an older CPU helper, turn the PawnIO reader off and on again and approve the Windows prompt. AMD cards prefer board power and fall back to ASIC power.
- Under **Notifications**, temperature alerts trigger at 90 °C for CPU and 85 °C for GPU and rearm after a 5 °C drop. These are display thresholds. Readings depend on the enabled sensors and visible performance widgets.
- Resource alerts identify an app whose CPU share rose by at least 25 percentage points or whose private memory grew by at least 512 MiB between samples. Smooth limits these alerts to one per minute.
- Performance sampling adjusts from one to five seconds. **Save resources in games** suspends background spike scans and reduces idle polling. Open performance panels still refresh every second. Active downloads keep their usual cadence.
- `smooth.exe --diagnostics` reports selected buffer sizes and CPU time by live worker name in `%LOCALAPPDATA%\Smooth\memory.json`. Buffers cover only part of the process's RAM. CPU values are cumulative milliseconds.

## 3D printers

![Print progress and nozzle and bed temperatures](images/printer-history.png)

The print panel keeps the last 60 temperature samples per printer. It shows layer counts supplied by the device and retrieves the selected Moonraker job's [thumbnail](https://moonraker.readthedocs.io/en/latest/external_api/file_manager/) when available. Alerts cover new crossings of 25%, 50% and 75%. Only a confirmed finish produces the 100% alert.
