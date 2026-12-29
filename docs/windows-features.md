# Windows features in Smooth 0.6.26

Smooth rendered the screenshots with sample data. The game icons use initials in the preview.

## App icons

![App icons, League of Legends and Counter-Strike 2](images/game-status.png)

- Right-click a pinned app, choose **Folder**, then choose another pin. Open the folder to launch or switch apps, add more pins or dissolve the folder. Removing a folder keeps the pins.
- Hold **Ctrl** and scroll over an app icon to adjust matching sessions on the active sound device by two percentage points per wheel step.
- Microphone and camera indicators use Windows activity reports. Discord, RustCord and Telegram show a count when the title includes one. Smooth can also display an app's own overlay badge. Some clients supply only a dot.
- When Smooth replaces the Windows taskbar, the ring prefers [native app progress](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-itaskbarlist3). Explorer operations such as copying files also appear in the pill. Click the pill to return to the window. An app has to report progress for this to work.

## Game scores

Under **Settings → General**, turn on the games you use. The full-screen visibility setting still applies. The information stays next to the game icon when you switch out of a match.

- **League of Legends** shows your team's kills first and seconds to respawn while your champion is dead. Smooth reads the active player name and player list from [Riot's Live Client Data API](https://developer.riotgames.com/docs/lol#game-client-api_live-client-data-api) at `127.0.0.1:2999` while the match window exists. It accepts Riot's self-signed certificate only on these two local requests. No account key is needed.
- **Counter-Strike 2** is opt-in. Enable it before starting the game or restart CS2. Smooth creates `game/csgo/cfg/gamestate_integration_smooth.cfg` in the Steam installation. The [Game State Integration](https://github.com/Counter-Strike-HUD/gsi-documentation/blob/main/STRUCTURE.md) receiver listens on `127.0.0.1:47632` while the CS2 task is present. It checks a per-installation token, displays CT and T round scores, and shows **Next round** after a reported death in round-based modes. There is no predicted respawn time. Disabling the option removes only the unchanged Smooth file.

**CS2 connection check.** Next to the game icon, **GSI…** means Smooth is waiting for its first update. **GSI !** appears after ten seconds without data or when the receiver cannot start. Check the switch in **Settings → General**, then restart CS2 if the configuration was just created. **Menu** means the game is connected without a scoreboard. Smooth also displays scores during warmup and at the end of the match when the game supplies them.

## Epic Games Launcher

![Download rings](images/app-downloads.png)

Enable **Settings → Notifications → Downloads**. Older clients still use launcher logs and pending manifests. Epic 0.139.0 uses the local `com.epicgames.eglv2` queue and log. Smooth matches the game name to accessible controls for the percentage and remaining time. If the launcher hides those controls, the game can appear without a percentage. A pause overrides an outdated active queue entry. Closing the launcher alone never confirms completion.

## Terminal notifications

Enable **Codex CLI** or **Claude Code** under **Settings → Notifications → CLI**. Keep **Show in the pill** enabled. Start a fresh session and review the hooks in `/hooks` if prompted.

Smooth adds command hooks for permission requests and the end of a turn. Claude Code also reports when it waits for input. The helper discards standard input and forwards only the client and event kind. It never grants permission. Do Not Disturb silences these messages.

- [Codex hooks](https://developers.openai.com/codex/hooks/) use `%CODEX_HOME%\hooks.json` or `%USERPROFILE%\.codex\hooks.json`.
- [Claude Code hooks](https://code.claude.com/docs/en/hooks) use `%CLAUDE_CONFIG_DIR%\settings.json` or `%USERPROFILE%\.claude\settings.json`.

Turn each switch off to remove the corresponding Smooth entries. Other hooks and status line settings are preserved.

## Home Assistant

![Selected Home Assistant sensors](images/home-assistant.png)

Open **Settings → Weather and accounts → Home Assistant**. Enter the HTTPS base URL, one to six comma-separated entity IDs such as `sensor.office_temperature, sensor.office_power` and a long-lived access token. Select **Connect**. Local testing also accepts HTTP on `127.0.0.1` with an explicit port. Windows DPAPI protects the token for the current user and endpoint.

The first value appears on the bar. The widget shows all selected [entity states](https://developers.home-assistant.io/docs/api/rest/) and units. It reads them every 10 seconds while open, every minute on the bar and every two minutes while saving resources in a game. Access is read-only.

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
