<!--suppress ALL -->
<p align="center">
    <img src="docs/social-preview.png" alt="GameFocus" width="640">
</p>
<p align="center">
    <a href="https://doc.rust-lang.org/edition-guide/rust-2024/">
        <img src="https://img.shields.io/badge/rust-2024_edition-informational" alt="Rust edition">
    </a>
    <a href="https://crates.io/crates/eframe/0.38.0">
        <img src="https://img.shields.io/badge/eframe-v0.38.0-informational" alt="eframe version">
    </a>
    <a href="https://crates.io/crates/rusqlite/0.43.0">
        <img src="https://img.shields.io/badge/rusqlite-v0.43.0-informational" alt="rusqlite version">
    </a>
    <a href="https://crates.io/crates/windows/0.101.0">
        <img src="https://img.shields.io/badge/windows-v0.101.0-informational" alt="windows version">
    </a>
    <a href="https://crates.io/crates/tray-icon/0.28.0">
        <img src="https://img.shields.io/badge/tray--icon-v0.28.0-informational" alt="tray-icon version">
    </a>
</p>
<p align="center">
    <a href="https://github.com/iRingil/game-focus/actions/workflows/dependabot/dependabot-updates">
        <img src="https://github.com/iRingil/game-focus/actions/workflows/dependabot/dependabot-updates/badge.svg" alt="Dependabot Updates">
    </a>
    <a href="https://github.com/iRingil/game-focus/actions/workflows/github-code-scanning/codeql">
        <img src="https://github.com/iRingil/game-focus/actions/workflows/github-code-scanning/codeql/badge.svg" alt="CodeQL">
    </a>
    <a href="https://github.com/iRingil/game-focus/actions/workflows/audit.yml">
        <img src="https://github.com/iRingil/game-focus/actions/workflows/audit.yml/badge.svg" alt="Audit">
    </a>
    <a href="https://github.com/iRingil/game-focus/actions/workflows/lint.yml">
        <img src="https://github.com/iRingil/game-focus/actions/workflows/lint.yml/badge.svg" alt="Lint">
    </a>
    <a href="https://github.com/iRingil/game-focus/actions/workflows/test.yml">
        <img src="https://github.com/iRingil/game-focus/actions/workflows/test.yml/badge.svg" alt="Test">
    </a>
    <a href="https://github.com/iRingil/game-focus/actions/workflows/test.yml">
        <img src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2FiRingil%2Fgame-focus%2Fbadges%2Fcoverage.json" alt="Coverage">
    </a>
</p>
<p align="center">
    <a href="https://github.com/iRingil/game-focus/releases/latest">
        <img src="https://img.shields.io/github/v/release/iRingil/game-focus" alt="Latest release">
    </a>
    <a href="LICENSE.md">
        <img src="https://img.shields.io/badge/license-PolyForm_Noncommercial_1.0.0-informational" alt="License">
    </a>
    <a href="https://github.com/rust-lang/rust-clippy">
        <img src="https://img.shields.io/badge/linted_with-clippy-informational" alt="Clippy">
    </a>
    <a href="https://deepwiki.com/iRingil/game-focus">
        <img src="https://img.shields.io/badge/Ask-DeepWiki-informational" alt="Ask DeepWiki">
    </a>
</p>

**GameFocus** frees memory for your games: while a game runs, it closes the background apps you choose, and after
the game it starts them again, the way they ran.

Chat apps, cloud sync, hardware monitors and launchers hold gigabytes of memory while you play. Pick them once, add
your games, and GameFocus takes care of the rest: no closing and reopening by hand, no forgotten tray apps.

<p align="center">
    <img src="docs/main-window.webp" alt="The GameFocus window in the light and the dark theme: waiting for a game, the memory bar with Windows and other apps, the background apps and the free memory, the list of background apps with the memory each holds, and the list of games with Play buttons" width="880">
</p>

## Features

- **Auto mode.** Every five seconds GameFocus looks for the games in your list. When one starts, the running
  background apps close; when no game has run for the restore delay (15 seconds by default, Settings → Advanced),
  they start again. An app you start yourself during the game is left alone and isn't started twice.
- **Manual mode.** Nothing is watched: **Close all** and **Start all** close and start the background apps when you
  click them, in the window or in the tray menu. The ⓘ next to the mode switch tells the two apart.
- **Back the way they ran.** When an app is closed, GameFocus notes how it was started: the switches of its own
  autostart entry (Run keys, Startup folders, sign-in tasks), which bring a tray app back to the tray, or else those of
  its command line; its working folder; Store (MSIX) apps through their package. An app that ran with administrator
  rights gets them again; one that ran without them never does. A Store app may come back with its window shown.
- **Gentle closing.** Every window of an app, hidden ones included, is asked to close, all apps at once; only what is
  still running five seconds later is ended. An app with many processes (a browser, an Electron app) is one entry.
- **Games and launchers.** A game is added by its exe, with optional arguments. If it starts through a launcher, Play
  starts the launcher (online games may need what it passes), and the background apps close only when the game
  itself runs. A switch has Play start it as administrator.
- **More memory for the game, if you want it.** With Settings → Advanced → Free memory for games, when a game starts
  (and on Close all in Manual mode) GameFocus also moves the memory of all other programs out of RAM, the games of the
  list and their launchers excepted, and flushes the file cache of Windows; the status bar tells how much less memory
  is in use. The programs load back what they use. It is off by default.
- **Windows Update waits.** With Settings → Advanced → Pause Windows Update during games, updates are paused the way
  Settings → Windows Update pauses them while the background apps are closed, for a day at most, and resumed when
  they come back. Updates already paused, or turned off by a service or a policy, are left alone. Off by default.
- **Memory at a glance.** A bar shows what Windows and other apps use, what the running background apps hold and, while
  they are closed, how much closing them freed; each app in the list shows its own share.
- **Survives a restart.** The apps closed for a game are remembered: after a restart of GameFocus or of Windows
  mid-game, they still come back.
- **Results are visible.** The status bar tells the last event (a game started or closed, apps closed with the memory
  freed, apps started, failures in red), the recent ones in its tooltip; an app that couldn't be closed or started is
  also named in a Windows notification, and a missing exe is told as such.
- **In the background.** The close button can hide GameFocus to the notification area, where its icon shows the mode
  and whether apps are closed, and it can start with Windows, hidden there, without a UAC prompt each time. It
  comes back as it was left: hidden in the tray or shown, where the window was, at its size, maximized or not.
- **Updates.** Once a day GameFocus asks GitHub whether a newer version is out, and tells you in a notification and
  in Settings → About, which has the link to download it (it can be turned off). About also has the links to the site,
  the source, feedback and the licenses.
- **Two languages.** English and Russian.
- **Light and dark themes**, or the one Windows uses.

GameFocus frees memory first of all by closing what you don't need while you play. It never flushes the standby list
(the cache of recently used files): a game would then load from disk what was already in memory.

## Installation

Download `GameFocus-<version>-setup.exe` from [Releases](https://github.com/iRingil/game-focus/releases/latest) and
run it. It runs on 64-bit Windows 10 and 11.

The installer asks for administrator rights and installs GameFocus for all users into `C:\Program Files\GameFocus`,
with a Start menu shortcut and an entry in Installed apps to uninstall it. GameFocus itself always runs as
administrator: it closes and starts apps that may run with these rights and reads how other programs were started.
It works for the account signed in to Windows, which must be an administrator: started from a standard account with
another administrator's password, it says so and quits.

The app is not code-signed yet, so Windows SmartScreen may warn about it: click **More info → Run anyway**. To be
sure the file is the one GitHub built, compare its SHA-256 with `SHA256SUMS.txt` of the release, or check its build
provenance with `gh attestation verify GameFocus-<version>-setup.exe -R iRingil/game-focus`.

### Where the app keeps its files

|                                                      | Where                                                     |
|------------------------------------------------------|-----------------------------------------------------------|
| The lists, the settings, the apps closed for a game  | `%LOCALAPPDATA%\GameFocus\GameFocus.sqlite`               |
| The log of this run and of the one before            | `%LOCALAPPDATA%\GameFocus\GameFocus.log`, `GameFocus.old.log` |
| Start with Windows, when turned on in the settings   | the task `GameFocus (<user>)` in Task Scheduler           |
| Name of the app's notifications                      | `HKCU\Software\Classes\AppUserModelId\iRingil.GameFocus`  |
| The pause of Windows Update, while it lasts          | `HKLM\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings`       |

Uninstalling removes the task, the notification registration and the app's entries among the notification area icons,
and asks whether to delete the settings and the lists as well.

## Privacy

GameFocus has no accounts, telemetry, ads or analytics. The only thing it sends is a daily check for updates, which
you can turn off:

- **GitHub** (`api.github.com`): once a day, a request for the latest release of this repository, to tell you when a
  new version is out (Settings → Check for updates turns it off), and when you click About → Check for updates.

To do its job it reads, on this PC only:

- **The programs running in your Windows session:** their exe paths, command lines, working folders and rights, to
  find your games and background apps and to start the closed ones again the way they ran.
- **Autostart entries** (Run keys, Startup folders, Task Scheduler sign-in tasks), for the switches that start an app
  quietly.
- **Installed programs** (Installed apps entries, Steam and Epic Games libraries), to name an app whose exe has no
  name of its own.
- **Windows Update settings** (its pause, its services and policies), only when the pause during games is turned on.

How each listed app is started, its arguments included, is kept in the database above and nowhere else.

## How releases are built

Every release is built from this repository by [GitHub Actions](.github/workflows/build.yml) and published by the
[Release workflow](.github/workflows/release.yml) from the files of a tested build, after a scan by VirusTotal (the
release notes link to its report).

## Building from source

With Rust (stable, edition 2024) on Windows, from the repository root:

```shell
cargo run                                             # run from source (asks for administrator rights)
cargo run -- --tray                                   # start hidden in the tray, as at sign-in
cargo fmt                                             # format
cargo clippy --all-targets                            # lint
cargo test                                            # tests
cargo audit                                           # advisories (cargo install cargo-audit)
infrastructure\inno\build.cmd                         # release build and installer (needs Inno Setup 7
                                                      # and cargo install cargo-about --locked --features cli)
```

## License

GameFocus is released under the [PolyForm Noncommercial License 1.0.0](LICENSE.md): you may use, change and share it
for any noncommercial purpose. It is built with these third-party components:

- [egui and eframe](https://github.com/emilk/egui): MIT or Apache-2.0; their embedded fonts: SIL Open Font License
  1.1 and Ubuntu Font Licence 1.0
- [rusqlite](https://github.com/rusqlite/rusqlite): MIT; [SQLite](https://sqlite.org): public domain
- [windows, windows-registry](https://github.com/microsoft/windows-rs): MIT or Apache-2.0
- [tray-icon](https://github.com/tauri-apps/tray-icon): MIT or Apache-2.0; [rfd](https://github.com/PolyMeilex/rfd): MIT
- [tauri-winrt-notification](https://github.com/tauri-apps/winrt-notification): MIT or Apache-2.0
- [ctrlc](https://github.com/Detegr/rust-ctrlc): MIT or Apache-2.0
- [anyhow, thiserror](https://github.com/dtolnay), [log, env_logger](https://github.com/rust-lang/log):
  MIT or Apache-2.0
- [Rust](https://www.rust-lang.org) standard library: MIT or Apache-2.0

These are the main ones. The complete list, every crate in the build with its license text, is in `THIRD-PARTY.html`
next to `GameFocus.exe`, written at build time by [cargo-about](https://github.com/EmbarkStudios/cargo-about) from
`about.toml`.
