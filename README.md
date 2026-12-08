<div align="center">

<img src="assets/promo/brand-light.webp" alt="JellyPilot native desktop client for Jellyfin and Emby with embedded MPV playback." width="100%" />

# JellyPilot

[![CI](https://github.com/hewel/jellypilot/actions/workflows/ci.yml/badge.svg)](https://github.com/hewel/jellypilot/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.100.0-orange?logo=rust)](https://www.rust-lang.org/)
[![iced](https://img.shields.io/badge/iced-pinned_fork-blue)](https://iced.rs/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

**English** · [简体中文](README_zh.md)

JellyPilot is a native Jellyfin and Emby client written in safe Rust with a pinned iced fork. It plays original media directly through MPV without Electron, WebView, or server transcoding.

</div>

## Watch the demo

<a href="assets/promo/demo.webm">
	<img src="assets/promo/demo-poster.webp" alt="JellyPilot 65-second demo of library browsing, series details, and Linux embedded MPV playback." width="100%" />
</a>

Select the preview above to watch a 65-second recording of startup, library browsing, series details, and Linux embedded MPV playback.

## View screenshots

### Home and playback controls

<a href="assets/screenshots/readme-home.webp">
	<img src="assets/screenshots/readme-home.webp" alt="JellyPilot dark theme home screen with Continue Watching, Next Up, and the playback bar." width="100%" />
</a>

### Library browsing

<a href="assets/screenshots/readme-library.webp">
	<img src="assets/screenshots/readme-library.webp" alt="JellyPilot dark theme series library with filters, a poster grid, and playback controls." width="100%" />
</a>

### Embedded MPV player

<a href="assets/screenshots/readme-player.webp">
	<img src="assets/screenshots/readme-player.webp" alt="JellyPilot embedded MPV player with on-screen controls and track selection." width="100%" />
</a>

## Understand what JellyPilot supports

JellyPilot runs on Linux, Windows, and macOS, with a native Kotlin and Compose preview client for Android under `clients/android/`.

- Connect to multiple Jellyfin and Emby servers with Saved Service Profiles, OS keychain credential storage, Quick Connect on Jellyfin, and zero-interruption Profile Switching.
- Browse movies and series with demand-loaded poster grids, an origin-encoded disk image cache, Saved Filters, server Favorites, a device-local Watchlist, and Watch History with reversible local hiding.
- Play media through Embedded MPV Playback by default on Linux (10-bit internal video textures, 8-bit SDR presentation fallback, VAAPI hardware decoding, and experimental Wayland HDR10) or as an explicit opt-in on Windows (`d3d11va-copy`).
- Drive a standalone `mpv` process through External MPV Playback by default on Windows and macOS, or as an explicit option on Linux, keeping your `mpv.conf`, scripts, and shaders intact.
- Use Seek Preview (server Trickplay first, then independent on-demand decode), a temporary Viewing Queue, dual text subtitles, A-B repeat, native media-segment Intro Skipper with per-series overrides, Native Picture-in-Picture (Linux and Windows embedded), and Linux MPRIS controls.
- Register on your local network as a controllable Playback Target with bidirectional progress sync, system tray Background Residency, Control-Only Mode, and a living-room PC TV mode (`--tv`).
- Inspect local health with the in-app **Diagnostics** viewer, opt-in MPV player log capture, and the standalone `jellypilot-diagnostics` console executable.

The Android preview under `clients/android/` shares `jellypilot-sdk` and `jellypilot-ffi` for browsing, accounts, playback reporting, Local Playback Recovery Points, and Remote Controller actions. Tagged releases remain desktop-only until physical-device acceptance and signed Android release delivery complete.

## Check media server compatibility

JellyPilot supports both Jellyfin and Emby with a shared client workflow.

| Server | Supported capabilities |
|---|---|
| Jellyfin | Password Login, Quick Connect, Saved Service Profiles, Profile Switching, Library Browser, Personal Lists, User Data Actions, Embedded and External MPV Playback, Playback Target registration, remote control, and native Intro Skipper |
| Emby | Password Login, Saved Service Profiles, Profile Switching, Library Browser, Personal Lists, User Data Actions, Embedded and External MPV Playback, remote control, and playback progress reporting |

Jellyfin 12 and later work without legacy authorization. JellyPilot sends the standard `Authorization` header for API calls and `ApiKey` query parameters for streams, subtitles, and remote sessions, and redacts `ApiKey` values from exported diagnostics. Enter the full server base URL, including any reverse-proxy base path.

## Install JellyPilot

### Linux

All packaged Linux releases include the pinned host-enabled `libmpv` build and baseline configuration, and start with Embedded MPV Playback by default. You can switch to External MPV Playback in **Settings**. If Vulkan initialization fails when the first embedded window opens, JellyPilot opens the regular shell with software rendering so sign-in and browsing remain usable without altering saved settings.

Install on Arch Linux from the AUR by choosing one of the two conflicting packages.

```bash
paru -S jellypilot-bin
paru -S jellypilot
```

Install on Debian or Ubuntu by downloading `jellypilot_*_amd64.deb` from [GitHub Releases](https://github.com/hewel/jellypilot/releases) and running `apt`.

```bash
sudo apt install ./jellypilot_*_amd64.deb
```

Run the universal Linux AppImage by downloading `jellypilot-*-x86_64.AppImage` from [GitHub Releases](https://github.com/hewel/jellypilot/releases), marking it executable, and launching it.

```bash
chmod +x jellypilot-*-x86_64.AppImage
./jellypilot-*-x86_64.AppImage
```

### Windows

Download `jellypilot-*-setup.exe` from [GitHub Releases](https://github.com/hewel/jellypilot/releases) and run the installer. Windows uses External MPV Playback by default. Install [MPV](https://mpv.io/) on `PATH` or set the executable path in **Settings** and then **Playback**. The installer also bundles the optional Windows Embedded MPV runtime.

### macOS

Download `jellypilot-*.dmg` from [GitHub Releases](https://github.com/hewel/jellypilot/releases), open the disk image, and drag JellyPilot into **Applications**. macOS uses External MPV Playback only. Install [MPV](https://mpv.io/) with `brew install mpv` and ensure it is on `PATH` or configured in **Settings** and then **Playback**.

## Override startup settings and collect diagnostics

If a saved renderer or playback backend prevents startup, quit any running tray instance first. Then launch JellyPilot with temporary command-line flags that do not modify saved settings.

```bash
jellypilot --external --renderer software
jellypilot --tv
jellypilot-diagnostics --output jellypilot-diagnostics.txt
jellypilot-diagnostics --capture-startup --output startup-report.txt -- --external --renderer software
```

The `--renderer` flag accepts `auto`, `dx12`, `vulkan`, `metal`, `open-gl`, and `software`. Command-line flags override `ICED_BACKEND` and `WGPU_BACKEND`, which in turn override the saved preference. `jellypilot-diagnostics` runs without initializing iced, a GPU device, the system tray, or MPV, and redacts credentials from its report.

## Read the full documentation

Each document below follows one documentation mode so reference facts and procedures stay separate.

- [Architecture overview](docs/architecture.md) explains the two-workspace layout, unsafe boundaries, embedded compositor, and artwork cache design.
- [Design system specification](docs/design-system.md) defines desktop color tokens, typography, widgets, motion, and screen chrome.
- [Browsing and accounts specification](docs/specs/browsing-and-accounts.md) specifies authentication, Video Home, Library Browser, Detail, Personal Lists, Saved Filters, and UI Language.
- [Playback and engine specification](docs/specs/playback-and-engine.md) specifies Playback Backends, Vulkan SDR and HDR10 presentation, Background Residency, Picture-in-Picture, Seek Preview, Viewing Queue, playback tools, Intro Skipper, MPRIS, and diagnostics.
- [TV mode specification](docs/specs/tv-mode.md) specifies living-room PC TV presentation, remote input, and bounded advanced filtering.
- [Android client specification](docs/specs/android.md) specifies the native Kotlin and Compose client, foreground lifecycle, gestures, Remote Controller, and release gates.
- [Building and packaging guide](docs/guides/building-and-packaging.md) gives step-by-step build, `cargo xtask`, packaging, and release procedures for every platform.
- [Verification and fork maintenance guide](docs/guides/verification-and-forks.md) gives procedures for pinned fork updates, hardware regression probes, resource monitoring, three-way color checks, and acceptance checklists.
- [Domain glossary](GLOSSARY.md) defines canonical JellyPilot terminology.
- [Release history](CHANGELOG.md) lists changes by version.
