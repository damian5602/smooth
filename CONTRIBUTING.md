# Changing Smooth

Start with [docs/DESIGN.md](docs/DESIGN.md); it is short and says which rules must hold.
See the [illustrated guide to prompts, issues and pull requests](docs/requests.md) for examples and templates.

## Building

[Rust](https://rustup.rs) and the Visual Studio C++ build tools are all that is needed.

```
cargo build -p smooth-shell --profile fast     builds in seconds, runs like the release
target\fast\smooth.exe --try                   beside your taskbar, no keys taken
```

Please use `--try` while working. If you do hide the taskbar and something goes wrong, `smooth --restore` brings it back.

## Before you send a change

```
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

- Logic belongs in `core`, with a test. A bug that can be tested gets a test that failed before the fix.
- A change to a view comes with a picture: `smooth --render home out.png`, dark and light, and once with `de` or `ru`, whose texts are
  longer. It also says which texts did not fit.
- Nothing may run while nothing happens. After a change to timers or animations, look at the processor time of an idle copy.
- Anything near the taskbar must survive `taskkill /F` at any moment.
- `unsafe` stays in `platform`, `compose` and the few window files of `shell`, close to the call that needs it.
- Texts of the interface go through `tr("…")`. English is the key; the other languages are files in `crates/core/src/lang/`, one line each.
  A sentence with a value in it is one text with `{}`, never pieces put together, because the order of words differs.
- New dependencies need a reason. There are few on purpose.

## Languages

A better translation is a change to one line in one file, and very welcome. Another language is a copy of `lang/pl.txt` and its name in
`languages!` in `i18n.rs`; the list in the settings, the detection of the language of Windows and `--render` pick it up, and a test checks that the file has
everything the others have. At the top of a file:

- `@tags`: what Windows calls the language, such as `zh-TW|zh-HK`. Only needed when it is not the name of the file.
- `@plural`: how many forms a number has: `one`, `one-other`, `french`, `czech`, `polish` or `east-slavic`. The texts with `one|many` as the key need as many forms.
  The number goes in front, or where a form has `{}`.
- `@long_date`, `@month_year`, `@months` (as in a date), `@months_nominative` (on their own), `@days`, `@days_short`, `@units`.
- `@add_…`: words that are understood when somebody adds an appointment or starts a timer, with commas between them. `@add_short` are those names of days
  that are also ordinary words, `@add_joiners` the words in front of a day or a time ("on", "at"), `@add_at` those of them that only stand before a time.

Look at the result with `smooth --render settings-general out.png de`, and at narrow places such as `quick`, `home`, `settings-bar` and `settings-ai`.
The command names the texts that were cut.

## Making a release of this fork

Start a build or publish a release only after the maintainer confirms it. Community setup is independent of the Windows build.

1. Set the version in Cargo.toml and run cargo check to refresh Cargo.lock.
2. Write English release notes in docs/releases/x.y.z.md. Link the file from CHANGELOG.md.
3. Render changed views in English using the demo data, e.g. smooth.exe --render settings-look settings-look.png en light scale=1.5.
   Save screenshots under docs/releases/x.y.z/ and link them with standalone Markdown image lines using relative paths.
   Keep the earlier screenshots for older releases. Update the screenshots of changed views in the main README.
4. Save an English preview of the changes as preview.png in the same version folder, under 2 MB. Smooth embeds the notes and preview for offline viewing.
5. After building the release executable, run `.\scripts\package.ps1` in Windows PowerShell.
   In a fresh test profile, launch the installer, accept its first prompt and confirm that the settings dialog is visible.
   Cancel the dialog and verify that the installer exits without changing the installed copy.
6. Test, commit and push to damian5602/smooth. Publish the release from that commit with the tag vx.y.z.
   Include smooth.exe, preview.png, the installer and their SHA-256 sums. The manual workflow can also publish the build from a tag.
   Release text must use absolute URLs for screenshots. Keep the executable name and GitHub digest available to installed copies.

## Reporting a problem

Say which build of Windows you have (`winver`), how many screens and at what scaling, and whether it also happens with `--try`. If Smooth ended by itself,
add `%LOCALAPPDATA%\Smooth\crash.txt`.

## Licence

Contributions to `motion`, `shapes` and `compose` are under MIT or Apache-2.0, at the choice of whoever uses them; everything else is under GPL-3.0.
