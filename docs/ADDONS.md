# Write an add-on for Smooth

This guide targets the experimental Add-ons build on Windows. The examples work in an isolated profile. No GitHub account, calendar login or helper program is needed for the first exercise.

| You want to… | Start with |
| --- | --- |
| Display a changing value or download progress | [Transfer in a fresh profile](#try-a-card-locally) |
| Supply meetings and reminders | [A local calendar](#supply-a-calendar) |
| Choose which cards share a window | [Orbit Island](#orbit-island) |
| Synchronise private calendars | [CalDAV Calendar](#caldav-calendar) |
| Release an add-on and update it from its own repository | [Publishing](#publish-on-github) |

An add-on **describes** what Smooth can show. A provider **writes** its data. A layout **chooses** the order of the cards. One program can publish a download snapshot and another can supply a calendar. Turning the layout off leaves the calendar and its reminders available. Smooth owns the drawing, controls and notifications.

## Try a card locally

Use a fresh PowerShell window at the root of this checkout. See [building Smooth](../CONTRIBUTING.md#building) for the prerequisites. The following commands create a unique profile and copy two small test add-ons. Keep this PowerShell window for the next steps.

```powershell
cargo build --locked --profile fast -p smooth-shell
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
$env:SMOOTH_HOME = Join-Path $env:TEMP ("smooth-addons-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $env:SMOOTH_HOME | Out-Null
Copy-Item -LiteralPath .\examples\addons -Destination $env:SMOOTH_HOME -Recurse
$addons = Join-Path $env:SMOOTH_HOME 'addons'
function Write-SmoothSample([string]$Path, [string]$Text) {
    [IO.File]::WriteAllText($Path, $Text, [Text.UTF8Encoding]::new($false))
    $digest = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
    [IO.File]::WriteAllText("$Path.sha256", $digest, [Text.Encoding]::ASCII)
}
Start-Process -FilePath .\target\fast\smooth.exe -ArgumentList '--try'
```

1. Open **Settings → Add-ons**. Expand **Transfer** and turn it on. The switch and the disclosure arrow are independent.
2. To see the card offline, follow the [minimal layout](#minimal-layout) below. Alternatively, install [Orbit](#orbit-island). Use one layout at a time.
3. Switch to **Transfer**. The [example snapshot](../examples/addons/transfer/data/transfer.json) reports 720,000,000 of 1,000,000,000 bytes. Look for **film.mp4 · 72%**.
4. Enable **Team agenda**. Find **Plan tygodnia** on Monday at 09:00 in the calendar. Disable the layout and check that the meeting is still there.

![Transfer settings in the light German interface, with an English description and data unit as fallback](images/addons/transfer.png)

*The host is in German. Transfer supplies English defaults and a Polish translation, so the description and unit use English here.*

## Build your own provider

Give each add-on a stable ID such as `build_status`. Use 1–40 lowercase ASCII letters, digits, underscores or hyphens. Avoid Windows device names such as `con`, `nul`, `com1` and `lpt1`. Smooth accepts up to 64 providers. The directory supplies the ID locally. On GitHub it comes from the asset filename.

```text
<profile>/
  addons.json                     preferences owned by Smooth
  addons/
    build_status/
      manifest.toml
      manifest.toml.sha256
      data/
        build_status.json
        build_status.json.sha256
      bin/                        optional companion files
      locales/                    optional companion resources
```

The profile is `SMOOTH_HOME` when set or `%LOCALAPPDATA%\Smooth` otherwise. **Open folder** in the expanded row opens that add-on’s directory. Smooth also reads the earlier flat layout. Keep only one copy of each ID.

### Create a manifest and a snapshot

Run these commands after the first exercise. They only create a new folder. Choose a different ID if that folder already exists. The `example/…` repositories in this guide are local placeholders.

```powershell
$provider = Join-Path $addons 'build_status'
if (Test-Path -LiteralPath $provider) { throw 'Choose an unused add-on ID' }
foreach ($part in 'data','bin','locales') {
    New-Item -ItemType Directory -Path (Join-Path $provider $part) | Out-Null
}
$manifest = Join-Path $provider 'manifest.toml'
$snapshot = Join-Path $provider 'data\build_status.json'
Write-SmoothSample $manifest @'
name = "Build status"
version = "1.0.0"
repository = "example/smooth-build-status"
description = "Shows the current build and its progress."
accent = "#59c8ed"
tags = ["build", "progress"]

[[options]]
key = "detail"
label = "Show build number"

[i18n.pl]
name = "Stan kompilacji"
description = "Pokazuje postęp bieżącej kompilacji."

[i18n.pl.options.detail]
label = "Pokaż numer kompilacji"
'@
Write-SmoothSample $snapshot @'
{"summary":"Compiling","percent":40,"i18n":{"pl":{"summary":"Kompilowanie"}}}
'@
```

Enable **Build status**. Use the dots on the right to find the new card. Expect **Compiling · 40%**. The shell watches the directory, including `data/`. No restart is required. The sample writes a static value. A real build tool would update the snapshot when progress changes.

### Read a setting and send a notice

Enable **Notifications** and **Show build number** in the provider row. Wait for the first card to appear. The next snippet reads the option and publishes a completed build. The provider chooses how the option affects its data.

```powershell
$prefs = Get-Content -LiteralPath (Join-Path $env:SMOOTH_HOME 'addons.json') -Raw -Encoding UTF8 |
    ConvertFrom-Json
$show = $prefs.items.build_status.options.detail -eq 1
$result = @{
    summary = 'Build passed'
    percent = 100
    notice = 'Build finished'
    i18n = @{ pl = @{ summary = 'Kompilacja udana'; notice = 'Kompilacja zakończona' } }
}
if ($show) { $result.detail = 'Build 1042' }
Write-SmoothSample $snapshot ($result | ConvertTo-Json -Compress -Depth 5)
```

The card should show **100%** and **Build 1042**. A new, non-empty `notice` on an existing card is eligible for a notification. Identical notices and the first snapshot are silent. Delivery depends on Smooth’s notification setting, quiet mode, an available message slot and a five-second interval between add-on notices. A missed notice is not queued. Add-ons have no access to the Windows notification history through this interface.

### Files and integrity

| File inside the add-on | Required content | Limit |
| --- | --- | --- |
| `manifest.toml` | UTF-8 TOML with `name`, `repository` and `version` | 16 KiB |
| `data/<id>.json` | UTF-8 JSON with a non-empty `summary` | 16 KiB |
| `data/<id>.ics` | iCalendar events when `calendar = true` | 2 MiB |
| `<filename>.sha256` | 64 hexadecimal characters for the exact bytes next to it | 80 bytes |

A manifest needs its own checksum even if there is no data file. Hash every data file separately. Line endings, spaces and a byte order mark change the digest. For a production writer, prepare complete temporary files beside the targets and replace the data and checksum in succession. A reader between the two writes can reject that sample. Never recompute a checksum just to suppress a warning about someone else’s download.

**Test rejection.** In your test profile, append a space to `$snapshot` without changing the checksum. The data becomes unavailable. Run the previous `Write-SmoothSample` call to restore a verified file. A bad manifest prevents loading the add-on. A bad snapshot affects that input. A digest check cannot protect against someone who can replace both files.

## Choose fields and settings

| Field | Rules |
| --- | --- |
| `name`, `description` | English defaults. Up to 48 and 320 characters respectively. Description is optional. |
| `repository`, `version` | Exact `owner/repository` and a three-part version such as `1.0.0`. |
| `tags`, `screenshots` | Up to 10 tags of 24 characters and 6 PNG basenames such as `overview.png`. Reserved for discovery. This build has no store or gallery. |
| `[[options]]` | Up to eight unique ID-like keys. A label can have 48 characters. Omit `choices` for a switch or use 2–4 labels of up to 12 characters. |
| `calendar`, `credentials`, `caldav` | Optional flags. CalDAV requires the other two. Use only `calendar` for an ordinary ICS provider. |
| `island` | An ordered list for a layout. Cannot be combined with calendar or credential flags. |

Smooth stores choices as zero-based indices under `items.<id>.options.<key>` in the profile’s `addons.json`. Missing values mean zero, the first choice or off. Read only the fields you need. Keep option IDs and choice order stable across releases. Smooth owns the preferences file.

**Snapshots.** Use up to 64 characters for `summary` and 120 each for `detail` and `notice`. For progress use an integer `percent` from 0 to 100 or `download` with non-negative integer `received` and `total` in the same unit. The total must be positive and at least as large as the received count. Providing both formats invalidates the snapshot. See [Transfer’s manifest](../examples/addons/transfer/manifest.toml) for a choice between MB and MiB. The writer formats the displayed text.

**Languages.** Write English directly on the manifest and snapshot. Add `[i18n.pl]` or another lowercase Smooth locale for translated text. Use `[i18n.pl.options.detail]` for an option label and its translated choices. Match the original number and order of choices. The snapshot can translate `summary`, `detail` and `notice` independently. A translated notice needs a base notice. Missing fields fall back to English. Smooth reads these translations inline. Companion programs may use `locales/` separately.

**Appearance.** Cards follow Smooth by default. To offer a second palette, put `accent` with the top-level keys, then add a style table. Use `#RRGGBB` values and a name up to 16 characters.

```toml
[style]
name = "Lagoon"
background = "#0d1b27"
text = "#f1f8ff"
border = "#2c5063"
```

Users choose the palette in the expanded row. Smooth falls back to its own colours if text contrast is below 4.5:1. High contrast takes precedence. Animation speed, motion style and disabled animations follow Smooth.

## Supply a calendar

Copy the [Team agenda manifest](../examples/addons/agenda/manifest.toml) and the [weekly event](../examples/addons/agenda/data/agenda.ics) as a starting point. Set `calendar = true` with the root keys. Write `data/<id>.ics` and its checksum. Use stable event UIDs. Keep names and event details out of source control unless they are demonstrably fictional.

Smooth imports the enabled source into the existing calendar and reminders. A layout with `widgets` can show the next event when there is no JSON card. A user who only needs a public ICS subscription can also use Smooth’s existing calendar settings.

## Orbit Island

Paste `https://github.com/damian5602/smooth-orbit` into **Settings → Add-ons**. Select **Next**, review the [published manifest](https://github.com/damian5602/smooth-orbit/blob/v1.1.0/orbit.toml), install and enable it. Orbit uses only its manifest. Its appearance and behaviour are implemented by the shell.

![Orbit expanded in dark mode with the Smooth palette selected, Hover and Floating active](images/addons/orbit.png)

*Switch from Smooth to Lagoon, or change Floating to Notch. The activation switch is independent of the expanded settings.*

### Minimal layout

For a fully local layout, run this in the PowerShell window from the first exercise. Skip this step if Orbit is already installed. A second layout conflicts even when the first is disabled.

```powershell
$layout = Join-Path $addons 'week'
if (Test-Path -LiteralPath $layout) { throw 'Layout folder already exists' }
New-Item -ItemType Directory -Path $layout | Out-Null
Write-SmoothSample (Join-Path $layout 'manifest.toml') @'
name = "Week"
version = "1.0.0"
repository = "example/smooth-week"
island = ["clock", "calendar", "widgets"]
'@
```

Enable **Week**. A layout must include `clock`. Each entry can appear once. Other entries are `music`, `weather`, `calendar`, `system`, `network`, `battery` and `widgets`. Availability depends on device and data. `calendar` shows today’s agenda. `widgets` inserts cards contributed by enabled providers. Layouts select built-in views and their order. A TOML file cannot define a new renderer.

Orbit uses `open` for hover or click, `shape` for floating or notch, and `activity` for automatic or manual compact content. The switches `hide_calendar`, `hide_stats` and `hide_widgets` hide groups. The [Orbit source](https://github.com/damian5602/smooth-orbit/tree/v1.1.0) shows the option definitions and translations.

## CalDAV Calendar

Paste `https://github.com/damian5602/smooth-caldav` and review the [CalDAV manifest](https://github.com/damian5602/smooth-caldav/blob/v1.3.0/caldav.toml). It declares `calendar = true`, `credentials = true` and `caldav = true`. This combination uses the host’s specific CalDAV account flow. Other protocols should publish a local snapshot or ICS file.

![Light theme sample showing the DAV URL input, one account, a refresh button and local and automatic colours](images/addons/caldav.png)

1. Enable **CalDAV Calendar**. Enter the final HTTPS DAV URL, for example `https://cloud.example.org/remote.php/dav/`. Avoid credentials, tokens, query strings and fragments in the URL. Press **Enter** or **+** and use the Windows prompt. Prefer a read-only test account and app password.
2. Smooth checks the login and discovers calendars using read-only HTTPS requests. If the check fails, verify the final URL, credentials and permissions. A successful check stores the credential in Windows Credential Manager. Expand the account. Repeat for a second account if needed.
3. Download `SmoothCalDAV.exe` and `SmoothCalDAV.exe.sha256` from [release 1.3.0](https://github.com/damian5602/smooth-caldav/releases/tag/v1.3.0). Put them in the **test profile’s** `addons/caldav/bin/`. Smooth only downloads the manifest. The program requires .NET Framework 4.8. Review its source and verify the download before choosing to run it.

```powershell
$helper = Join-Path $addons 'caldav\bin\SmoothCalDAV.exe'
$expected = (Get-Content -LiteralPath "$helper.sha256" -Raw).Trim()
$actual = (Get-FileHash -LiteralPath $helper -Algorithm SHA256).Hash
if ($actual -ne $expected -or $actual -ne '9DC163AF3D8E4A67AF1B92764B48A2D7C87C8A3860AD1814377F783DE398CC1A') {
    throw 'Unexpected SmoothCalDAV.exe for v1.3.0'
}
Start-Process -FilePath $helper -ArgumentList '--listen' -WindowStyle Hidden
```

4. Check the calendars you want. New calendars start unselected. **A** follows the server colour and otherwise uses the Smooth accent. A chosen swatch overrides it locally. Neither colours nor events are written back to the server.
5. A changed selection or **Last sync → Refresh** requests an account sync. Confirm the expected server when prompted. After the first successful sync in that session the helper follows the account’s interval of 5, 15 or 60 minutes, or manual. Look-ahead options are 30, 90 or 365 days. Failed refreshes preserve the last successful time and events.
6. Start the helper without arguments for its separate panel. **Refresh list** discovers calendars and server colours. **Sync now** fetches events for active accounts. Run `& $helper --stop` to close the listener for this profile.

### Account data and privacy

Smooth writes account preferences to `items.caldav.accounts`. The companion reads the request marker for each account and writes these files under `addons/caldav/data/`, each with a matching digest.

| File | Purpose |
| --- | --- |
| `caldav.collections.json` | Discovered calendars, addresses and server colours, up to 512 KiB |
| `caldav.<account-key>.ics` | Selected events for that account, up to 2 MiB |
| `caldav.sync.json` | Last attempt, success, request marker, status and count by account, up to 128 KiB |

See [Profile.cs](https://github.com/damian5602/smooth-caldav/blob/v1.3.0/Profile.cs) for the companion’s data contract. The profile stores addresses and metadata in plain text. Calendar files can contain private event details. The saved secret is a Windows credential named `Smooth/Addons/<id>/<account-key>`. Generic credential providers use `Smooth/Addons/<id>`. Other programs running as the same Windows user may have access. Exclude real profiles from repositories, screenshots and release archives.

## Publish on GitHub

1. Use one public repository per add-on. Replace the sample repository with your exact `owner/repository`. Give the manifest a canonical version such as `1.0.0`. Retain the same add-on ID between releases.
2. Test in a new profile. Include a README with the data format, permissions, screenshots made from sample data and any companion installation steps. Publish checksums for independently downloaded files.
3. Create a stable release tagged `v1.0.0` or `1.0.0`. Attach exactly one TOML file, `<id>.toml`. For the tutorial, copy `manifest.toml` to `build_status.toml` before uploading. The default branch alone is insufficient. Additional assets may include images and a separately verified helper.
4. Paste the repository URL into a fresh Smooth profile. Check the preview and install. The installer verifies the asset path, size, version and GitHub SHA-256, saves `manifest.toml` and its checksum, then creates `bin/`, `data/` and `locales/`. New installations start disabled. Supply the actual data separately.
5. Publish a higher version, then use **Refresh** and **Update**. The installer preserves data and preferences. Keep the ID, base name, repository, credential and calendar flags, and ordered layout stable. For a change to the integration type, document a fresh installation. Helper binaries have a separate update cycle.

## Diagnose and remove

| Symptom | Check |
| --- | --- |
| Missing add-on | Check the ID, unknown TOML fields, byte limits and checksum. Look for another add-on with the same repository, name in any locale or layout ownership. |
| Settings visible, no card | Enable the provider and a layout with `widgets`. Check the JSON filename, contents and digest. |
| No completion notice | Publish an initial snapshot, then a different notice. Check provider and Smooth notification switches and quiet mode. |
| CalDAV lists calendars but has no events | Select a calendar, run the verified listener with the same profile, confirm the server and request a refresh. Inspect **Last sync**. |
| Update unavailable | Check that the release is stable, the version is higher, there is one TOML asset and the GitHub digest is available. |

Disable the add-on, stop its companion and move the add-on directory out of `addons/`. Disabling preserves account preferences and credentials. Remove unneeded credentials through Windows Credential Manager and handle cached event files separately. To end the isolated Smooth session, run `.\target\fast\smooth.exe --quit` from the same PowerShell window with the test `SMOOTH_HOME` still set.

## Check the translated interface

These are native `--render settings-addons` previews with sample data. The German host labels and English add-on fallbacks exercise the same layout in both themes.

| Orbit in light mode | CalDAV in dark mode |
| --- | --- |
| ![German Orbit settings with appearance and activation choices](images/addons/orbit-de.png) | ![German CalDAV settings with a sample account and calendar colours](images/addons/caldav-de.png) |
