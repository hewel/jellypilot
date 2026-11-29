<div align="center">

<img src="assets/promo/brand-light.webp" alt="JellyPilot — a native Jellyfin & Emby desktop client with embedded MPV playback." width="100%" />

# JellyPilot

[![CI](https://github.com/hewel/jellypilot/actions/workflows/ci.yml/badge.svg)](https://github.com/hewel/jellypilot/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.100.0-orange?logo=rust)](https://www.rust-lang.org/)
[![iced](https://img.shields.io/badge/iced-pinned_fork-blue)](https://iced.rs/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

**English** · [简体中文](README_zh.md)

**A native desktop client for Jellyfin & Emby — real MPV playback with no Electron, no WebView, and no forced transcoding.**

Custom-drawn in safe Rust with [iced](https://iced.rs/): lightweight, cross-platform, and responsive. Linux plays through the pinned embedded MPV fork; Windows and macOS drive your own MPV. Direct Play from your server, every time.

</div>

---

**Android preview:** The native Kotlin/Compose client under `android/` includes mobile browsing, accounts, personal lists, shared-SDK playback/reporting, remote control and interruption recovery. The releases described below remain desktop-specific. See the [Android implementation and acceptance status](docs/android-client-design-spec.md), plus [automated checks and the device test checklist](docs/android-testing.md). Current physical-device UI/output acceptance and controlled release delivery remain separate from the development APK.

## 🎥 Demo

<a href="assets/promo/demo.webm">
  <img src="assets/promo/demo-poster.webp" alt="JellyPilot demo — a 65-second tour of library browsing, series details, and embedded MPV playback with floating controls on Linux." width="100%" />
</a>

<p align="center"><sub>▶ Watch the 65-second demo: launch → browse → series detail → embedded MPV playback with floating controls.</sub></p>

## 📖 Overview

**JellyPilot** is a native desktop client for [Jellyfin](https://jellyfin.org/) and [Emby](https://emby.media/): a complete library browser, player, and cast receiver — not a wrapper around the web interface. Native UI and real MPV playback, with no browser in between.

- **🖥️ A full desktop client, not a web wrapper**: Browse movies and series, curate Favorites, Watchlist, and Watch History, and switch between multiple servers and accounts — all in a fast, custom-drawn native interface.
- **🎬 Embedded MPV playback (Linux default)**: The pinned, host-enabled mpv fork renders right inside the player window — 10-bit video textures with 8-bit SDR presentation fallback, direct VAAPI hardware decoding, and Dolby Vision Profile 5 SDR tone-mapping — with floating controls and zero interference from your system MPV configuration.
- **🚀 External MPV playback (Windows & macOS default, optional on Linux)**: Drives a standalone MPV process over JSON IPC. Your personal `mpv.conf`, custom GLSL shaders, input scripts, and profiles remain fully in charge.
- **📺 Cast receiver & remote control**: Automatically discovered on your local network as a native cast target by Jellyfin clients. Transport commands, playback progress, and track changes sync bidirectionally across the main window, player bar, and system tray.

## 🖼️ Screenshots

### Full library and playback

<a href="assets/screenshots/readme-home.webp">
  <img src="assets/screenshots/readme-home.webp" alt="JellyPilot dark theme home screen with Continue Watching, Next Up, and the playback control bar." width="100%" />
</a>

<p align="center"><sub>Dark theme · Home and playback controls</sub></p>

### Library browsing

<a href="assets/screenshots/readme-library.webp">
  <img src="assets/screenshots/readme-library.webp" alt="JellyPilot dark theme series library with filters, a poster grid, and playback controls." width="100%" />
</a>

<p align="center"><sub>Dark theme · Series library and filters</sub></p>

### Embedded player

<a href="assets/screenshots/readme-player.webp">
  <img src="assets/screenshots/readme-player.webp" alt="JellyPilot embedded MPV player with on-screen transport controls, timeline, and audio and subtitle track selection." width="100%" />
</a>

<p align="center"><sub>Embedded MPV playback · On-screen controls and track selection</sub></p>

## ✨ Features

| Feature | Description |
| :--- | :--- |
| 🎞️ **Multi-Server & Account Management** | Connect to multiple Jellyfin and Emby servers with saved profiles, OS keychain credential storage, Quick Connect, and instant account switching |
| 📚 **Rich Browsing & Personal Lists** | Movies and series libraries with live filters, virtualized poster grids, and cached artwork; account-scoped Watchlist, Favorites, and detailed Watch History |
| 🎬 **Dual-Mode MPV Playback Engine** | Embedded MPV by default on Linux (10-bit video textures, 8-bit SDR presentation fallback, direct VAAPI hardware decoding, Dolby Vision Profile 5 SDR tone-mapping); External MPV on Windows/macOS over JSON IPC (your configs, shaders, and scripts stay in charge) |
| ⏭️ **Smart Playback & Binge-Watching** | In-player episode drawer, automatic/manual native intro skipping, per-season volume memory, automatic next-episode progression, responsive floating controls, and customizable shortcuts |
| 💬 **Audio Tracks & External Subtitles** | Server-hosted external subtitles, embedded audio/subtitle stream switcher, and configurable preferred subtitle language order |
| 📺 **Cast Receiver & Remote Sync** | Discovered as a native cast device in Jellyfin; bidirectional playback command mirroring, progress reporting, and full system tray background integration |
| 🎨 **Thoughtfully Crafted Native UI** | Light and Dark themes, title logo hero headers, native corner smoothing, and backdrop blur; instant English & Simplified Chinese switching, plus a compact Control-Only mode |
| 🍏 **Pure Native Architecture & Diagnostics** | 100% safe Rust and iced with zero WebViews or Electron overhead; built-in diagnostic event viewer, MPV player log capture, and one-click support bundle export |

### Playback and browsing tools

- **Desktop embedded seek previews:** prefer existing server Trickplay images; when metadata or an atlas is unavailable, independently decode the current resolved, authenticated seekable source on demand. Nonseekable streams and unavailable decoders retain time and real chapter hints. Authentication/session failures do not trigger decoder fallback. Full controls retain the cinema scrim without video blur. See the [provider and isolation contract](docs/playback-features-spec.md#seek-preview).
- **Temporary viewing queue:** add movies or episodes from the current account, reorder them, play an entry, or clear upcoming items. This queue is separate from the season episode list and Watchlist. See the [queue contract](docs/viewing-queue-spec.md).
- **Dual text subtitles and A/B repeat:** open Subtitles for the current file's primary and secondary tracks, or Playback settings for A/B. Marking points does not seek; Restart from A is explicit. See [supported tracks and loop behavior](docs/playback-tools-spec.md).
- **Saved filters:** save a named library query locally for the current account, then apply, rename or delete it from Saved filters. Desktop and TV retain all applied conditions across presentation changes. See [saved-filter behavior](docs/saved-browse-filters-spec.md).

The Android preview also offers a [remote controller](docs/remote-controller-spec.md)
for server-authorized playback targets. Selecting a target does not send playback;
starting playback on the selected device is a separate action. Native TV means the living-room PC
presentation, not Android TV. Delivery checks and remaining human acceptance are
tracked in the [feature delivery report](docs/playback-features-spec.md).

## 🧩 Server Support

| Server       | Supported | Capabilities                                                                                                                                   |
| :----------- | :-------- | :--------------------------------------------------------------------------------------------------------------------------------------------- |
| **Jellyfin** | ✅        | Password login, Quick Connect, saved profiles, multi-account switching, library browsing, personal lists (Favorites, Watchlist, Watch History), user data actions, embedded & external MPV playback, cast target registration, remote control, and native Intro Skipper |
| **Emby**     | ✅        | Password login, saved profiles, multi-account switching, library browsing, personal lists (Favorites, Watchlist, Watch History), user data actions, embedded & external MPV playback, remote control, and playback progress reporting |

Emby support uses the same library, personal lists, and player workflow as Jellyfin where the server APIs are compatible. Jellyfin-specific features such as Quick Connect and Intro Skipper are not advertised for Emby connections.

### Jellyfin 12+ Compatibility
Jellyfin 12.0 does not require legacy authorization to be enabled: JellyPilot uses the standard `Authorization` header for API requests and `ApiKey` query parameters for playback, subtitles, and remote sessions. Modern `ApiKey` values are redacted in exported diagnostics.
Enter the server's actual base URL, including any configured reverse-proxy base path; Jellyfin 12 removed the automatic `/emby` and `/mediabrowser` route aliases.

### Native Media Segments & Intro Skipper
Intro Skipper reads Jellyfin's native media segments, including ranges published by the Intro Skipper plugin or server-side scheduled tasks. Desktop playback offers Automatic and Manual modes for intro/credit ranges; older Off settings migrate to Manual, never to automatic skipping. The embedded episode player's toggle remembers a series-specific choice for the current server and account. Choices matching the global setting follow that setting instead of retaining an override.

Manual skip actions remain available while playback stays inside a range, unless dismissed or used; leaving and re-entering offers them again. Automatic mode silently attempts each range at most once per playback session. Credit skipping seeks to the range end; normal playback completion handles the next episode. The deprecated plugin endpoint is no longer used. If no native segment ranges are available, playback continues without skipping; ensure the server's segment extraction or plugin synchronization has populated them.

## 🗺️ Roadmap

- [x] **MPRIS support** — Linux desktop media controls for the current JellyPilot session, with scoped commands and live capabilities. Paused next/previous remains unavailable; a missing or occupied session bus leaves playback working without system integration. See the [playback feature contract](docs/playback-features-spec.md).

## 🚀 Quick Start

### Runtime Prerequisites

- **Embedded Playback (Linux default)**: Requires the pinned host-enabled `libmpv` build and baseline configuration (provided by packaged installs or built via `cargo xtask mpv build`), along with a Vulkan driver supporting `Rgb10a2Unorm` presentation surfaces. Missing capability triggers an explicit error rather than falling back to an unverified configuration or external player. While a Playback Session is active and unpaused, embedded playback also holds a session idle inhibitor — the Wayland idle-inhibit protocol (`zwp_idle_inhibitor_v1`) on the presentation surface under Wayland, `XScreenSaverSuspend` under X11 — so the desktop does not auto-lock mid-episode. Pausing or stopping playback releases it. On Wayland the inhibitor follows the visible window: closing the window to the tray pauses embedded playback and releases it; it is reacquired only after playback resumes in a visible window. Compositors without the idle-inhibit protocol cannot be inhibited (playback continues normally).
- **External Playback (Windows & macOS default, optional on Linux)**: Requires [MPV](https://mpv.io/) with Lua scripting support, discoverable on `PATH` or configured explicitly in **Settings → Playback**. A bundled Lua hook captures volume and temporary mute states before MPV resets options at the end of playback.

### Window Close and Playback

- In both **Full** and **Control-Only**, closing the main window with an initialized tray keeps JellyPilot's runtime and remote Playback Target available. Full restores its page, history, filters, scroll position, and unsaved Settings drafts; dialogs and menus are dismissed.
- **Embedded Playback** normally pauses before a requested main-window close completes and retains its Playback Session. If pause fails, the window stays visible and reports the error. Tray **Show** or a second launch restores the window without resuming playback; explicit remote/tray Play or Resume first restores the player. With an active **picture-in-picture** window, closing main instead leaves video playing in that window, including when no tray is available.
- **External Playback** continues in MPV's independent window when JellyPilot's main window closes.
- Use **Quit** to end playback, the connection, and all application windows. Without a tray, closing the last JellyPilot window performs orderly shutdown.

### Picture-in-Picture

During Embedded Playback, choose **More → Picture-in-picture**. The independent small
window shares the current playback session; in Full mode, the main window can continue
browsing. **Return to player** preserves play/pause state; **Close and pause** waits for
pause confirmation before closing. Drag the video background to move the window and
drag an edge or corner to resize it.

This entry is available in Linux and Windows embedded builds, not External MPV or macOS.
Wayland placement and topmost behavior belong to the compositor. On niri, use its floating
window controls or a window rule matching the stable title
`JellyPilot — Picture-in-Picture`; JellyPilot does not change your desktop configuration.
Cross-workspace sticky placement is not provided on niri. See the
[picture-in-picture contract](docs/playback-features-spec.md#native-picture-in-picture)
for failure handling and acceptance limits.

### Installation

#### Linux

All packaged Linux distributions install the pinned mpv fork (`/usr/lib/jellypilot/libmpv.so` and `/usr/share/jellypilot/mpv-baseline.conf`) and start **Embedded MPV Playback** by default. External MPV remains an option in Settings.

##### Arch Linux

Install the prebuilt package from the AUR:

```bash
paru -S jellypilot-bin
```

Or build from source via the AUR:

```bash
paru -S jellypilot
```

`yay` and other AUR helpers work the same way. The two packages conflict; pick one.

##### Debian / Ubuntu (.deb)

Download the latest `jellypilot_*_amd64.deb` from [GitHub Releases](https://github.com/hewel/jellypilot/releases), then install it:

```bash
sudo apt install ./jellypilot_*_amd64.deb
```

##### Universal Linux (AppImage)

Download the standalone `jellypilot-*-x86_64.AppImage` from [GitHub Releases](https://github.com/hewel/jellypilot/releases), make it executable, and run:

```bash
chmod +x jellypilot-*-x86_64.AppImage
./jellypilot-*-x86_64.AppImage
```

#### Windows

Download `jellypilot-*-setup.exe` from [GitHub Releases](https://github.com/hewel/jellypilot/releases) and run the installer.

> [!NOTE]
> Windows uses **External MPV Playback** by default. Install [MPV](https://mpv.io/) and ensure it is available on `PATH`, or specify its executable path in **Settings → Playback**.

#### macOS

Download `jellypilot-*.dmg` from [GitHub Releases](https://github.com/hewel/jellypilot/releases), open the disk image, and drag JellyPilot to Applications.

> [!NOTE]
> macOS uses **External MPV Playback** by default. Install [MPV](https://mpv.io/) (e.g. `brew install mpv`) and ensure it is available on `PATH`, or specify its executable path in **Settings → Playback**.

#### Interface rendering backend

**Settings → Interface → Interface rendering backend** (TV: **Settings → Appearance**)
saves the choice for the next full application restart. The current backend is reported
from the initialized compositor, separately from the saved choice.
Automatic uses DirectX 12 on Windows, Vulkan on Linux, and Metal on macOS.
Platform-supported alternatives and software rendering are available for troubleshooting.
Embedded MPV requires Vulkan: only Automatic and Vulkan are compatible while embedded
playback is active or selected for the next start. Select External playback and restart
before selecting another interface renderer.

On Linux, if the first Embedded window cannot initialize Vulkan, JellyPilot opens
the regular interface with software rendering. Sign-in and browsing remain
available, even with a saved Control-Only preference. Playback stays unavailable
unless you explicitly choose External MPV for this launch. Recovery does not change
your saved settings. Playback in External mode requires a separate `mpv` executable.

If a saved choice prevents startup, quit any existing tray instance and override it:

```powershell
.\jellypilot.exe --external --renderer software
.\jellypilot-diagnostics.exe --capture-startup --output "$env:TEMP\jellypilot-dx12.txt" -- --external --renderer dx12
```

`--renderer` accepts `auto`, `dx12`, `vulkan`, `metal`, `open-gl`, or `software`.
Priority is command line, then `ICED_BACKEND` / `WGPU_BACKEND`, then the saved preference.
Overrides do not save a preference. `ICED_BACKEND=tiny-skia` selects software and ignores
`WGPU_BACKEND`; `ICED_BACKEND=wgpu` permits the hardware API specified by `WGPU_BACKEND`
(including comma-separated API lists). Unsupported platforms or embedded combinations
fail explicitly. There is no promise of recovery after a native driver crash.

#### Local diagnostics when the app will not start

New packages include a separate console executable, `jellypilot-diagnostics`. Its default
mode does not start iced, the tray, a GPU device, or MPV, so it can inspect local prerequisites
even when the desktop executable cannot initialize.

```bash
jellypilot-diagnostics
jellypilot-diagnostics --output jellypilot-diagnostics.txt
```

On Windows, run `.\jellypilot-diagnostics.exe --output jellypilot-diagnostics.txt` from
the installation directory in PowerShell. On macOS, use
`/Applications/JellyPilot.app/Contents/MacOS/jellypilot-diagnostics`.
For an AppImage, extract it with `./jellypilot-*.AppImage --appimage-extract`, then run
`./squashfs-root/usr/bin/jellypilot-diagnostics`. Run it from the extracted package,
not after moving it elsewhere, so relative runtime-resource checks remain meaningful.
Source builds place both executables in `target/release` after
`cargo xtask iced build --release`.

The default report checks configuration readability/parsing, the selected playback backend,
local session indicators, and player/runtime file availability. It does not migrate
settings, read credentials from the keyring, contact servers, or execute a configured
player. Reports omit raw configuration, account/server details, environment values,
and raw logs. `--output` creates a new file and refuses to overwrite existing evidence.
Use `--config PATH` to inspect an explicit configuration file or private backup instead of
the platform default; a missing explicit file is reported as an issue, not silently replaced.

For the **actual startup error**, quit existing JellyPilot instances using **Quit** (closing
the window may leave the tray process running), then reproduce through the helper:

```bash
jellypilot-diagnostics --capture-startup --output startup-report.txt
# Reproduce a particular launch mode, with a longer observation window:
jellypilot-diagnostics --capture-startup --timeout-secs 60 --output startup-external.txt -- --external
```

On Windows use `.\jellypilot-diagnostics.exe` in PowerShell. The helper starts the
`jellypilot` executable beside itself; use `--app /path/to/jellypilot` when running a
standalone helper from elsewhere. Arguments after `--` are forwarded literally, without
a shell. `--config` cannot be combined with capture: reproduction uses the application's
normal configuration, not a silently substituted copy.

Capture **really launches the application**: it may open windows, migrate/save settings,
access the keyring, and auto-login. It inherits the current environment and working
directory. `JELLYPILOT_LOG=info,jellypilot_iced=debug,wgpu_hal=info,naga=warn,iced_winit=warn` and
`RUST_BACKTRACE=1` are supplied only when not already set. The default deadline is
**30 seconds**, configurable from 1 to 300 seconds.
At the deadline the helper stops only its own spawned application process, not an existing
instance or all processes with the same name. It does not manage independently spawned
descendants. An existing-instance handoff is reported as inconclusive, not successful startup.

The capture report includes stdout/stderr, startup phases, elapsed time, exit code or signal,
and explicit timeout/output-loss information. A timeout means the observation window ended;
it does not establish a hang or successful startup. Panic/backtrace text is captured when the
application emits it; a native crash before logging may provide only an exit status.
Configured/requested/observed renderer metadata is retained separately from the bounded
log tail; an uninitialized renderer remains pending, not a claimed successful selection.
Raw output is processed in bounded memory, never saved as a raw log. Capture redacts known
sensitive fields, URLs and private paths, but arbitrary third-party messages may contain
unrecognized secrets: **review the report before sharing**. Existing output files are refused
before an application is launched.

Exit status: **0** means no blocking local finding, or the captured process exited zero
(not a desktop-readiness guarantee); **1** means findings, a failed/inconclusive capture,
timeout, or incomplete capture; **2** means a command or output error.
Neither mode recovers logs from an earlier exited process. The helper still requires a
compatible OS and its own system runtime. For detailed playback logs from a running app,
use **Settings → Diagnostics** instead.

#### Manually triggered test builds

Maintainers can open [Actions → Native Release](https://github.com/hewel/jellypilot/actions/workflows/release.yml),
choose **Run workflow**, select a branch, and start a test build without creating a tag.
After the platform jobs finish, signed-in GitHub users can download their artifacts from
that run's **Artifacts** section. These builds are manual, not scheduled nightly releases.
They do not publish or update GitHub Releases.

Manual builds produce Windows NSIS, macOS DMG, and Linux DEB/AppImage packages, plus
standalone diagnostic downloads. Arch packages remain part of tagged releases only.
Linux builds require the project's `jellypilot-lan` runner to be online.
Keep the included build identity and checksums with bug reports so a test package can
be traced to its exact commit and workflow run.
Test artifacts are retained for **14 days**. Extract the downloaded artifact ZIP and then
its `.tar.gz`; the latter preserves executable permissions. Each test bundle includes
`build-info.json` (commit, run URL, platform) and `SHA256SUMS`.

Test packages retain the source package version, application identifier, and configuration
location: they can replace an installed stable build and are **not** an isolated side-by-side
channel. Back up your JellyPilot configuration before testing.

#### Build from Source

<details>
<summary>Development prerequisites</summary>

- [Rust](https://rustup.rs/) 1.100.0 (selected by `rust-toolchain.toml`; CI and release builds use the same version, with rustfmt and Clippy)
- Cargo runs the native Rust `xtask` dispatcher; normal builds and checks require neither Bun nor the Java OpenAPI generator
- Linux GUI: GTK 3, `libxkbcommon`, and Wayland development packages (`libgtk-3-dev`, `libxkbcommon-dev`, `libwayland-dev`, `wayland-protocols`)
- Linux Embedded MPV (optional if using external MPV): Meson >= 1.3, Ninja, C/C++ compiler, pkg-config, Vulkan development headers/loader >= 1.4.309, FFmpeg dev libraries, `libplacebo` >= 7.387.0, `libass`, and Lua or LuaJIT development files (Ubuntu: `libluajit-5.1-dev`; Arch: `luajit`). Lua support is required for the host's `osc=no` option.
- Windows Embedded MPV: the same native build tools and media libraries in a Windows environment such as MSYS2 UCRT64, plus Lua or LuaJIT development files. The build requires D3D hardware decoding and Lua support; Lua provides the `osc` option even when the host sets `osc=no`.

</details>

```bash
git clone https://github.com/hewel/jellypilot.git
cd jellypilot

# Optional (Linux or Windows): build and stage the pinned mpv fork for Embedded Playback
cargo xtask mpv build

# Build the release launcher binary
cargo xtask iced build --release
```

The release binary is `target/release/jellypilot` (`jellypilot.exe` on Windows).

Maintained Cargo tasks prepare the repository-owned `target/vendor/iced` before building.
`tools/embedded-mpv/iced-source.json` is the authority for the published fork revision and
remote. Preparation fetches that exact commit remotely, verifies HEAD and tracked cleanliness,
and makes all iced crates use the same checkout. There is no checked-in patch or fallback
revision. Existing owned vendor checkouts are preserved when the stable link changes.
An inaccessible commit fails explicitly. An optional local source can provide the same
committed contents without being modified; it is not the remote cold-prepare acceptance path:

```bash
cargo xtask iced prepare --source /absolute/path/to/iced
```

### Embedded MPV: build, select, and recover

This accepted integration supersedes ADR 0027's external-only playback restriction, not its
native iced/no-webview decision. Linux defaults to Embedded MPV Playback with the pinned
fork, including a one-time migration of existing settings that still recorded External.
Windows and macOS keep External as their default. Windows also supports Embedded MPV with
the pinned DLL and its Windows baseline. In **Settings → Playback**, select External if you want
your own MPV process, configuration, shaders, and scripts; restart to apply. Switching
preserves the external executable and arguments. **Show video** opens the player surface
while browsing. The same player, transport, queue, volume, subtitles, and remote-session
controller are reused.

The embedded player uses one full-window video surface with floating controls in both windowed
and fullscreen playback; the video keeps its aspect ratio without cropping.

| Input | Embedded player action |
|---|---|
| Left / Right | Seek −5 / +5 seconds; held keys repeat |
| Up / Down | Volume +5 / −5 percentage points, limited to 0–100%; held keys repeat |
| F | Toggle fullscreen; held-key repeats ignored |
| I | Toggle mpv's stats overlay; held-key repeats ignored |
| Esc | Leave fullscreen; an open menu or modal takes priority |
| Space / click video | Toggle pause; Space repeats ignored |
| Back button | Stop playback, then restore the source page and leave fullscreen |

These keys apply only while the embedded player is visible, not while browsing. Captured input,
menus, modals and shortcut capture take priority; the listed unmodified keys are reserved in the
player. Other configured episode/intro bindings remain available. Search is unavailable within
the standalone player; Settings can open over windowed playback.

The cursor reappears on any pointer movement and hides after three idle seconds while playing,
independently of the controls. Moving near the bottom control area (including a 48px approach
band) reveals the bar; movement over the middle of the picture does not reveal or prolong it.
The top corners reveal their controls independently. Dragging, keyboard focus within
controls and open menus hold complete controls visible; pausing retains the minimal
progress line and central pause indicator rather than forcing complete controls open.
Hovering the complete timeline requests a preview without seeking. Pointer/touch
dragging updates a draft and commits once on release. Timeline commits require a
finite, positive duration and MPV-reported full seekability; nonseekable streams
keep time hints without image decoding or timeline seek commits. A failed Stop
keeps the player open so Back can be retried.

The shared timeline owns its focused keyboard input: Left/Down and Right/Up commit
−1/+1 second, Shift changes that increment to 10 seconds, and Home/End commit the
range endpoints. These captured keys do not also run the global player shortcuts.
Temporary command-busy periods retain timeline focus but consume those seek keys
without submitting another command; ordinary focused increments resume afterwards.
Wheel scrolling does not submit a timeline seek. The volume slider retains its
existing drag, keyboard and wheel behavior.

Escape/Tab, focus loss, lost touch, fullscreen transitions, hidden controls and
playback/source replacement cancel unfinished timeline demand; a later release
does not commit the cancelled draft. Cancellation does not cancel an independent
volume gesture or undo a seek already submitted. Clicking the picture outside an
open player menu only dismisses that menu and does not pause or resume playback.

The bar uses a translucent background without blur. Its transport stays centered in one row
down to 768 logical pixels; at 900 pixels and below, the landscape thumbnail is hidden.

```bash
# Linux prerequisites: Meson >=1.3, Ninja, C/C++ compiler, pkg-config,
# Vulkan development headers/loader >=1.4.309, FFmpeg, libplacebo >=7.387.0, libass, Lua/LuaJIT.
cargo xtask mpv build
cargo xtask iced run
```

`tools/embedded-mpv/source.json` is the authority for the mpv revision, baseline and Meson
options. The supplied source must be at that revision with no tracked changes. Without
`--source`, the task fetches that revision from the configured fork; an inaccessible
revision is a hard prerequisite failure. No source commit or push is performed.

The build stages `target/embedded-mpv/lib/jellypilot/libmpv.so`,
`target/embedded-mpv/share/jellypilot/mpv-baseline.conf`, and `manifest.json`.
On Windows, the library is `lib/jellypilot/libmpv-2.dll` and the baseline comes from
`tools/embedded-mpv/baseline-windows.conf`. The task adds `windowsMesonOptions` from
`source.json`, so missing D3D hardware decoding or Lua support fails at configuration time.
The Windows baseline requests `hwdec=d3d11va-copy`: hardware-decoded frames pass through
system memory before upload to the existing Vulkan renderer. Unsupported codecs or devices
can fall back to software decoding. Start it with `cargo xtask iced run --release --embedded`.
Linux and Windows presentation prefer `Rgb10a2Unorm`, then fall back to `Bgra8Unorm` or
`Rgba8Unorm` if the window surface cannot present 10-bit output. The mpv producer and
private video texture remain 10-bit. Linux keeps its float scene attachment; Windows
uses the selected surface format for UI composition. Final presentation on either
platform uses the selected bit depth, so 8-bit output may increase visible banding.
The selected format is recorded in startup logs, with a warning on 8-bit fallback.
sRGB attachments are excluded to avoid encoding mpv's gamma-encoded SDR pixels twice.
See [ADR 0047](docs/adr/0047-linux-embedded-sdr-presentation.md).
The MPV build task stages the main DLL; use the Windows packaging task below to collect
its runtime dependencies for distribution. Changing the source baseline requires restaging
it (the MPV build task does this); an already running player keeps its startup configuration.
Confirm `hwdec-current=d3d11va-copy` during playback before claiming hardware decoding;
the current `iced regress` runner remains Linux-only.

For a Windows installer, build MPV in MSYS2 UCRT64, then run from a native Windows shell
with Rust/MSVC available:

```powershell
cargo xtask package windows --runtime-dir C:\msys64\ucrt64\bin
```

If `cargo-packager` 0.11.8 is unavailable, the task installs that exact version under
`target/tools` without replacing a globally installed version.

Use the UCRT64 directory from the same environment that built MPV. The task verifies the
staged MPV revision and artifact hashes, collects the recursive x64 DLL dependency closure
into a fresh directory, includes MPV/MSYS2 license notices and manifests, then builds the
launcher and NSIS installer under `target/release/bundle`. The launcher's VC runtime DLLs are
collected from the installed Visual Studio x64 redistributable directory and placed beside
the EXE. Missing dependencies fail packaging.
The shared `Packager.toml` remains the metadata authority; the task adds Windows resources
without affecting Linux/macOS packages. Direct `cargo packager --config Packager.toml` does
not add Windows embedded resources.

The release workflow installs and checks the NSIS payload on a disposable Windows runner,
including hashes, pinned host exports, baseline options, and headless libmpv initialization
without the build toolchain on PATH. This gate does not verify GPU playback. On a real Windows
desktop, select Embedded MPV in Settings → Playback, restart, play a video, and confirm
`hwdec-current=d3d11va-copy`. For local package inspection without installing over an existing
app, extract NSIS with 7-Zip and run `packaging/windows/verify-package.ps1 -Root <extracted-dir>
-ExpectedExecutable target/release/jellypilot.exe` in a separate PowerShell process.

The manifest records source, configuration, tool/dependency versions and artifact hashes.
Source and options are pinned; host libraries/compiler and auto-selected dependencies are
recorded, **not pinned**, so this is not a bit-reproducible or self-contained distribution.
Vulkan headers may be supplied explicitly through `CFLAGS=-I/absolute/sdk/include` (and
dependencies through `PKG_CONFIG_PATH`); neither is silently obtained from another build tree.

When the distribution's libplacebo is older, use a separately installed, trusted
7.387.0-or-newer prefix rather than replacing system libraries. Select its pkg-config
directory for the build and its shared-library directory for every run or native regression:

```bash
LIBPLACEBO_PREFIX=/absolute/path/to/libplacebo-7.387.0/install
PKG_CONFIG_PATH="$LIBPLACEBO_PREFIX/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}" \
  cargo xtask mpv build
LD_LIBRARY_PATH="$LIBPLACEBO_PREFIX/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
  cargo xtask iced run
```

This local build is not a portable release payload. Keep the prefix available for its
lifetime; the generated manifest records the selected dependency and link inputs.
System FFmpeg may additionally load its own older libplacebo SONAME. That is not a
fallback for the pinned libmpv's direct `libplacebo.so.387` dependency.

Linux release builds use `cargo xtask mpv linux-runtime` instead of the development
`mpv build` command. It fetches the libplacebo revision in
`packaging/linux/libplacebo-source.json`, builds it in a private prefix, builds pinned
mpv against it, and stages libplacebo's required ELF dependencies beside libmpv.
The additional prerequisites are glslang, shaderc, lcms2, binutils/readelf, patchelf,
and dpkg-query or pacman (plus Arch's `licenses` package) for provenance and notices.
Staged libraries use `$ORIGIN` lookup. Debian and Arch keep mpv's distribution
dependencies; the AppImage stages libmpv's ELF dependencies too, including FFmpeg
and its notices. All three use the host glibc and Vulkan loader/drivers.
The generated manifest records bundled origins, normalized system dependency paths
and post-patch hashes. Packages install it as `share/jellypilot/mpv-manifest.json`.
The task checks library resolution with `LD_LIBRARY_PATH` removed; it does not make
host-specific optional dependencies or CPU/glibc requirements portable across distributions.

The Linux release workflow and source Arch PKGBUILD stage this private runtime for
packaging; they do not assume a distribution already provides libplacebo 7.387.0.
The `.deb` targets Ubuntu 26.04. The x86-64 AppImage is built separately on Ubuntu
22.04, including its native media dependencies. Before upload, the release job checks
the same AppImage offline as a regular user both with and without a Vulkan driver.
Both cases require the normal main window within 30 seconds, without forcing a
renderer or passing launch flags. The driver-free case must use the software
recovery path. This checks startup, not hardware playback. Windows keeps the MSYS2 runtime
dependency closure and the shared minimum-version check; macOS remains
External-only. A Linux staging or playback pass is not Windows/macOS/Android device
acceptance or verification of a generated installer.

Development run/hot commands pass staged asset paths for the Linux Embedded default and for
saved Embedded settings. Absolute `JELLYPILOT_LIBMPV` and `JELLYPILOT_MPV_BASELINE` overrides are
supported; only trusted files implementing the pinned host ABI may be loaded. A directly
launched binary looks beside itself, then in the executable prefix (`../lib/jellypilot` and
`../share/jellypilot`), so `/usr/bin/jellypilot` loads `/usr/lib/jellypilot/libmpv.so`.
Linux packages ship that pinned fork; they do not use system libmpv. Missing Vulkan or
host assets is an error, not a fallback to system libmpv or External MPV. To start External
MPV instead, launch `jellypilot --external` or select External in Settings and restart.

Host synchronization defaults to **legacy** (ABI v2, with v1 negotiation for older trusted
libraries). Explicitly set `JELLYPILOT_MPV_HOST_ABI=3` to require the pinned ABI v3 timeline
handoff; unset it or select `legacy` for the compatibility path. Invalid values and rejected
v3 registration fail explicitly, without falling back to legacy or another playback backend.

The host retains the actual enabled Vulkan feature chain and shares its device/queue with
the official iced renderer. Video reaches a private 10-bit texture through three ordered
command buffers: tracked `COPY_DST` transition, raw copy, tracked `RESOURCE` transition.
Queue submissions, acquisition/presentation/discard and image/screenshot submits share a
gate; device polling and synchronous mpv calls stay outside it. MPV owns playback time.
In v3, each producer slot owns a separate timeline: mpv waits for `2n` and signals `2n+1`;
the private copy waits for `2n+1` and signals `2n+2`. Attaching the next-submit wait/signal
and issuing that copy are one gate transaction, including cleanup on failure. Slots return
only after their copy submission completes. The completion worker sleeps without submissions;
mpv notifications and completed work drive wakeups, not a periodic host polling timer.
Resize retains slot timelines. mpv termination and outstanding host work finish before
their resources are destroyed outside pool/queue locks.

A fatal acquire, failed release or GPU synchronization error stops that host session.
An error release promises no producer signal, so the host never waits for it. Ordinary
stop/file reload does **not** rebuild a failed VO or restore the host; quit and relaunch to
recreate it. No silent ABI downgrade is attempted. Ordinary file-loading errors remain
recoverable through the existing playback/IPC path and are not synchronization failures.

The private launcher contains only the two unsafe engine/surface handoffs; Vulkan/libmpv
FFI lives in `jellypilot-mpv-host`, while `src-iced` retains its unsafe-code prohibition.
Direct VAAPI hardware decoding is supported via DMA-BUF import extensions on the shared
Vulkan device when supported by hardware and drivers. This does not claim HDR presentation,
zero-copy playback, or downstream compositor presentation feedback. Windows uses the
D3D11VA-copy path described above; embedded startup on macOS remains unavailable.
The daemon factory retains the host/device resources across last-window close; reopening
creates a new surface and renderer for the same playback session. Daemon exit terminates
mpv before removing its process-private IPC directory.

Linux Wayland Embedded MPV offers **experimental HDR10 output** in Settings →
MPV → HDR output (experimental).
**Auto** selects HDR for decoded PQ or HLG video when the pinned host and a 10-bit Vulkan
surface support PQ, returning to SDR for SDR video or when video is unloaded.
Pausing retains the source mode. **On** keeps the whole window in HDR whenever
supported, including SDR video mapped into PQ; **Off** stays SDR. Unsupported
chains remain SDR, with status in Settings and Diagnostics. PQ signaling does not
prove the physical display's HDR mode; human verification is still required.
Compatibility across display chains and automatic transitions still need broader
human validation. Select **Off** if colors or brightness appear incorrect.
UI white is fixed at 203 nits. Linux embedded composition uses a float scene and
a final presentation pass, preserving video clipping and backdrop blur; RGBA8
screenshots remain clipped SDR previews, not HDR captures. See
[ADR 0044](docs/adr/0044-linux-embedded-hdr10-presentation.md).

### Fork maintenance and joint acceptance

The locked combination is the **JellyPilot commit and its working-tree state**, root
`Cargo.lock`, desktop `src-iced/Cargo.lock`, `tools/embedded-mpv/iced-source.json`, and
`tools/embedded-mpv/source.json`, together with the staged `target/embedded-mpv/manifest.json`
and actual library/baseline hashes. These manifests and lockfiles are the source of truth;
this document intentionally has no second version table.
The native manifest records host tools and dependencies, not a bit-reproducible environment.
An override library is not attested by the staged manifest: retain its actual hash and origin.

JellyPilot consumes the shared `iced::widget::timeline` and standalone
`iced_mpv_preview` package, alongside `iced`, `iced_runtime` and `iced_wgpu`.
Dependency paths resolve under `target/vendor/iced`; the product does not
depend on `examples/mpv_sdr_gpu` or copy its controls. The shared widget owns timeline
input and the viewport-clamped preview overlay; the product supplies the existing
cinema rail, buffering/chapter/intro markers and provider selection. The volume
slider and compositor handoff contract are unchanged.

The product's seek commands still use its JSON IPC controller, not the example's
request-correlated `SeekAbsolute` / `SeekFinished` API or timeout/reload state
machine. `src-iced/src/app/embedded_player/seek_preview.rs` selects Trickplay first
and independently decoded frames when appropriate. `src-iced/src/preview.rs`
binds the shared decoder to a revocable resolved-source capability; hover does not
renegotiate playback or change the main player's pause/clock. The decoder owner
outlives the iced UI runtime so its final worker join is outside that runtime.
The desktop dependency graph and `src-iced/Cargo.lock` now include
`iced_mpv_preview`; the root workspace lockfile is unaffected by this package.

This stream-preview integration consumes the published iced revision recorded in
`tools/embedded-mpv/iced-source.json`, materialized by `cargo xtask iced prepare`.
The four temporary consumer path overrides were restored exactly. All source files
and executable bits in the published checkout matched the accepted task-only export;
the unchanged provider and interaction matrix was reused rather than rerun.
The formal-source binary separately passed playing-hover acceptance: independent
stream thumbnails appeared while the main player remained unpaused and its clock
advanced, without another main seek, PlaybackInfo request or main-stream request.
Normal Quit terminated the product and preview workers.

In an existing build directory, a changed vendor symlink can leave stale iced
compiler metadata. This sync required isolating the old `iced_widget` Cargo
fingerprints and rebuilding through the dispatcher; no vendor source was edited.
Source equivalence alone is not proof that a binary consumes the new implementation.

Acceptance used authenticated localhost fixtures on Linux with a GPU-backed
headless Gamescope/Xwayland compositor. It does not establish production
Jellyfin authorization, physical Niri behavior, display color or other platforms.

The shared decoder converts PQ/HLG preview frames to sRGB and requires `zscale`,
`tonemap` and `format` in libmpv's linked libavfilter. DV8 uses only its
HDR10-compatible base layer, without RPU/enhancement-layer processing. These are
decoder capabilities, not JellyPilot HDR/Dolby Vision or display-output acceptance
claims.

For local direct VAAPI candidates, the product enables supported DMA-BUF import extensions
on the shared Vulkan device. Direct decoding additionally requires the host-enabled mpv
implementation that resolves a DRM render node from that same physical device; extension
support alone does not establish hardware decoding. The RGB10A2 three-slot output, private
texture copy and queue synchronization are unchanged. A dirty fork candidate must be loaded
with the explicit asset overrides above, retaining its HEAD, dirty patch and actual library
hash; the published source pin does not describe those uncommitted changes.

GPU regression reports include `decoderSamples` read from the actual embedded IPC client:
`hwdec-current`, requested `hwdec`, input/output formats and dropped-frame counters at each
settled lifecycle stage. Optional `--hwdec <no|vaapi|vaapi-copy>` on `gpu`/`all` exercises
the host's explicit playback-option override after the baseline. Check the actual decoder
and interop logs to distinguish direct VAAPI from CPU copy-back; the lifecycle pass alone
does not assert a decoder. For diagnostic logging, use a full trusted baseline copy with
`log-file` and `msg-level` settings, retaining its hash, rather than a nested include wrapper.
The runner retains audio-session endpoint lookup while keeping app configuration and IPC
private, respecting existing PipeWire/Pulse routing overrides. For real audio acceptance,
set one strict backend in the full candidate baseline (for example `ao=pipewire`, without
a fallback comma). GPU samples record `current-ao`, `audio-params` and `audio-out-params`,
and reject a mismatch with that explicit backend. Report negotiated channels separately
from physical speakers and human listening acceptance.
Native regressions select `--host-abi legacy|3` (default `legacy`) independently of hardware
decoding. Reports retain requested and actual host ABI; a v3 run cannot pass on legacy,
and a legacy run requires ABI v1 or v2. They also record both Cargo lockfile hashes.

For sustained GPU lifecycle acceptance, use the same entry with an explicit minimum duration:

```bash
cargo xtask iced regress gpu --host-abi 3 --file /absolute/path/to/real-moving-clip.mp4 --duration-secs 300 --out target/native-regression-sustained
```

`--duration-secs N` accepts **ASCII decimal digits only**, with an integer value from **1 to
3600** inclusive, and may appear only once. It is valid only for `gpu`, not `tray`, `external`
or `all`. Omitting it keeps the existing short probe and deadlines unchanged.
The sustained probe repeats the complete GPU lifecycle on the **same embedded host**, with
an active-playback dwell of `min(N, 30)` seconds per cycle. Duration is a minimum elapsed
time from probe creation, not an exact stop time: it finishes a complete cycle at or after
`N` seconds and then performs normal teardown and exit. Keep the fixture long enough for
the dwell and seek phases; a timeout or interrupted run is not acceptance evidence.

The native process watchdog is `N + 120` seconds and the dispatcher's child-process timeout
is `N + 180` seconds (short defaults: 120 and 180 seconds). Preparation/build time is not
part of these child-process deadlines. The idle-inhibitor driver has a per-cycle budget of
90 seconds in sustained mode (20 seconds by default); each active-playback phase gets its
dwell plus 20 seconds, and all other phases get 20 seconds.
Native evidence includes `processId`, `hostsCreated`, `hostsDropped`, `hostIdentity`,
`phase`, `cycle` and timestamped `phaseHistory`; same-host lifecycle checks must still pass.
The optional/null `sustained` object records `requestedSeconds`, `elapsedSeconds` finalized
at cycle completion and `completedCycles`. A sustained pass requires a matching duration,
finite elapsed time at least that duration, at least one completed cycle, all normal
assertions and a successful process exit. Aggregate reports retain `requestedDurationSeconds`;
short or stale reports cannot substitute for a requested sustained run.

Resource collection remains a **separate read-only observer**, for example
`cargo xtask monitor --pid <processId> --out target/resources/sustained.ndjson` while the
probe runs. Correlate observations with the current run, PID and phase/cycle timestamps;
retain raw samples and unavailable metrics separately from lifecycle status. A sustained
pass or a resource trend alone makes no leak-free, color, HDR or decoder-acceptance claim.

For an upstream synchronization, work on a disposable sync branch in each affected fork.
Read the [iced maintenance guide](https://github.com/hewel/iced/blob/main/FORK_MAINTENANCE.md)
and [mpv maintenance guide](https://github.com/hewel/mpv/blob/iced-player/DOCS/fork-maintenance.md).
Review the upstream range and the fork's actual ABI/source changes; do not invent an ABI
version bump when no ABI contract changes. Publish the candidate fork commits through the
normal owner workflow, update the application manifests as one candidate combination, then:

1. In a fresh application checkout, run
   `cargo xtask iced prepare` **without `--source`**. Preparation must fetch the manifest's
   exact published commit and all iced packages must resolve under `target/vendor/iced`.
2. Build the pinned mpv with `cargo xtask mpv build`, preserving its generated manifest and
   any explicit SDK/dependency inputs. Run the applicable [project gates](docs/agents/validation.md).
3. Run `cargo xtask iced regress all --host-abi 3 --file /absolute/path/to/real-moving-clip.mp4`.
   This is the sole joint-probe entry; [native regression policy](docs/agents/validation.md#opt-in-native-regressions)
   defines prerequisites and evidence. A missing GPU fixture is rejected before preparation,
   build or application startup. Normal run/hot/smoke commands do not enable these probes.
   Run `cargo xtask iced regress gpu --host-abi legacy` with the same `--file` and a separate `--out`
   directory for compatibility evidence. The GPU scenario also checks that a rejected local
   file can be followed by valid playback without recreating the host; this is not fatal
   synchronization recovery.
4. Complete the separate [manual color comparison](#manual-three-way-color-comparison).
   Review the exact candidate combination, current-run automatic report, human record and
   explicitly unavailable coverage before accepting a sync. A passing lifecycle probe alone
   is not color, HDR presentation, hardware decoding or Dolby Vision acceptance.

The default local artifact directory is `target/native-regression/`: `report.json` aggregates
only the requested scenarios; `tray.json`, `external.json` and `gpu.json` carry individual
results. Every automatic report has a fresh `runId`; every scenario is `pass`, `fail` or
`unavailable`. Check both the command exit status and that identity, not an old file's presence.
Unrequested scenario files can belong to earlier runs. Preserve reports outside this directory
before the next invocation if needed. These ignored local artifacts are not published docs.

Rollback means restoring the **last accepted combination**, not mixing one old library with
new host bindings. Preserve the pre-sync application revision, source manifests/lockfile,
baseline, native build manifest and binary hashes before changing pins. In a separate checkout
of that accepted application revision, prepare its iced pin and rebuild/stage its mpv pin
with the recorded inputs, or restore its verified archived artifacts. Keep the candidate tree
and local work intact. Start with `jellypilot --external` if embedded prerequisites are absent,
then rerun the applicable gates and joint acceptance before calling embedded recovery complete.

### Manual three-way color comparison

This is a **human** protocol, separate from the automatic GPU lifecycle probe. Keep
`target/native-regression/color-comparison.json` as a human-authored record; the regression
command never writes it, captures reference images, changes display settings, or updates a
reference to make a candidate pass. Retain the old accepted native binary and baseline before
the sync; if they are unavailable, mark that comparison `unavailable`, not equivalent.

Compare **old accepted native mpv / candidate native mpv / candidate embedded JellyPilot**.
The native executables must come from the respective recorded fork revisions, not an
unidentified system `mpv`. The application mpv build stages libmpv only; obtain native comparison
binaries from the corresponding fork build workflow and record their source/binary hashes.
Use the same explicitly loaded, hash-recorded baseline (`--no-config --include=<baseline>`
for native mpv) and record the embedded host backend differences; do not silently change color,
tone-mapping, scaling or hardware-decoding options between columns.

For each of **SDR**, **HDR10**, and **Dolby Vision Profile 5**:

- Use a real authorized local fixture. Record its hash and ffprobe stream metadata: codec,
  dimensions, pixel format, color primaries/transfer/matrix/range, and HDR/DOVI side data.
  HDR10 requires actual PQ/BT.2020/HDR metadata evidence. Profile 5 requires an actual DOVI
  configuration record identifying `dv_profile=5`; a filename, HEVC 10-bit stream, BT.2020 tag,
  synthetic pattern or another DV profile is not proof. Missing evidence or fixture is
  `unavailable`; do not synthesize a substitute and claim Profile 5 coverage.
- Fix and record the same timestamp/frame, physical video-picture dimensions (not logical
  window size), monitor, compositor session, display mode/HDR state, scaling and baseline
  hash for all three columns. Pause at the agreed timestamp, wait for the decoded frame,
  and compare the same picture region with overlays removed equally.
- The human checks hue/skin tones, neutral grays, shadow detail, highlights/clipping,
  saturation and gradients. Record what was actually observed and the compared column pair,
  with `pass`, `fail` or `unavailable`, reviewer and timestamp. Do not promote screenshot
  byte differences or an automated decode success to a visual conclusion.
- Identify the run and candidate/accepted artifacts in the human record and link any
  intentionally captured human evidence. Automatic `report.json` continues to describe only
  automated coverage. Approval or replacement of an old reference is a separate explicit
  human decision; retain the old record rather than overwriting it during a sync.

### Usage

1. **Launch JellyPilot** from your application menu or terminal.
2. **Choose a server type**: Jellyfin or Emby on the login screen.
3. **Authenticate** with your Server URL and credentials; Jellyfin also supports Quick Connect.
4. **Manage accounts**: Add multiple server accounts and switch between them anytime via the sidebar profile menu.
5. **Browse and curate**: Browse movies and series with live filters, explore Personal Lists (Watchlist, Favorites, Watch History), and view rich details.
6. **Play or cast**: Start playback directly in JellyPilot (Embedded MPV on Linux, External MPV on Windows/macOS), or cast to "JellyPilot" from another Jellyfin client.
7. **Control playback**: Use responsive on-screen player controls, keyboard shortcuts, the player bar, system tray, or remote media server sessions. Open the episode queue to jump anywhere in the current season.
8. **Switch app modes**: Toggle between Full library mode and Control-Only mode (a compact standalone controller window) in Settings.

**TV mode** is available under **Settings → Appearance → Enter TV mode**. It opens a
full-screen interface for a computer connected to a television, including Search,
Home, Library, Detail, Personal Lists, playback and Settings. Use the arrow keys, Enter
to confirm, and Esc/Backspace to return; a remote that sends those keyboard keys works
through the same input path. Hold Enter on a media card to open its actions; the Menu
key or Shift+F10 opens the same menu. Login and search support an on-screen keyboard
and native keyboard/IME entry.
Choose **Return to desktop** in the TV navigation to leave. The in-app choice is saved.
`jellypilot --tv` (or `cargo xtask iced run --tv`) enters TV for that launch, including
when the application is already running, without changing the saved presentation.
TV temporarily makes full browsing available even if the desktop is configured for
Control-Only; leaving TV restores that desktop preference.

Video inside the TV interface requires Embedded MPV Playback. TV mode does not change
the selected Playback Backend; External MPV continues to open its own player window.
TV Settings reuse the same accounts and preferences as desktop. Decoder and playback
cache changes apply to the next media load; external audio passthrough applies to the
next MPV process. Unsupported image enhancement, display refresh-rate switching and
embedded audio passthrough have explicit explanations. Native gamepad input and
HDMI-CEC adapters are separate from keyboard-style remote support.
See the [TV implementation contract](docs/tv-design-spec.md) for input and acceptance.

**Season volume memory** is enabled by default under **Settings → Playback**. Player volume
adjustments are remembered per season on this device, separately for each server and account.
The next episode, a manually selected episode, or a later session restores that season's volume
before playback starts. Movies and episodes without a saved, reliably identified season use
MPV's startup volume instead. This remembers the player's volume, not system volume, and does
not normalize audio loudness.

Turning the switch off stops saving and restoring without deleting existing records or changing
the current volume. Turning it back on restores saved values on the next load. Temporary mute
is retained during continuous episode playback, but is not saved for a later playback session.

**Diagnostics and player logs** under **Settings → Diagnostics** provide retained event logging
with category and level filtering. Enabling **Capture player logs** records raw embedded or external
MPV log entries across playback events. You can export complete support logs with a single click.

## 🏗️ Architecture

One Rust workspace: `jellypilot-ui` owns the custom iced presentation layer, while the domain and infrastructure crates remain display-free and test-covered.

```mermaid
flowchart LR
    subgraph JellyPilot[JellyPilot — iced application]
        App[src-iced shell and screens]
        UI[jellypilot-ui design system]
        Core[jellypilot-core browse/config/diagnostics]
        Session[jellypilot-session WebSocket remote sessions]
        MS[jellypilot-media-server HTTP + artwork]
        Auth[jellypilot-auth login + keyring]
        Mpv[jellypilot-mpv process lifecycle + IPC]
        App --> UI
        App --> Core
        App --> Session
        App --> MS
        App --> Auth
        App --> Mpv
    end

    Session <-->|WebSocket| Server[Jellyfin / Emby server]
    MS <-->|REST| Server
    Server -->|original/direct source| MPV[External MPV process]
    Mpv <-->|JSON IPC| MPV
    Mpv <-->|JSON IPC, Linux default| Host[Embedded MPV host]
    Server -->|original/direct source| Host
    Host -->|10-bit Vulkan copy and sample| App
```

- `src-iced` — the application: shell, screens, tray, subscriptions, orchestration, embedded compositor, and player primitives.
- `crates/jellypilot-launcher` — executable-only entry point and private unsafe engine/surface handoffs.
- `crates/jellypilot-mpv-host` — Linux host ABI, retained Vulkan device/features, DMA-BUF import extensions for VAAPI, bounded producer images, and GPU copy lifecycle.
- `crates/jellypilot-ui` — the design system: tokens, theme/Catalog styles, custom widgets, overlay, and Reicon iconography.
- `crates/jellypilot-core` — display-free browse model, personal lists, configuration, request gate, diagnostics, player logs, and artwork load planning.
- `crates/jellypilot-media-server` — Jellyfin/Emby HTTP adapter over the generated OpenAPI clients in `crates/media-server-api/`.
- `crates/media-server-api` — generated OpenAPI client bindings for Jellyfin and Emby APIs.
- `crates/jellypilot-auth` — login workflows, session persistence, and OS keychain token storage.
- `crates/jellypilot-mpv` — MPV process lifecycle, JSON IPC, player logs, and the authoritative Playback Session transition/projection contract.
- `crates/jellypilot-session` — media-server WebSocket transport and Playback Target capability registration.

Playback orchestration consumes the Playback Session's accepted transitions instead of predicting
controller acceptance. Replacement invalidation happens when a start, stop, or teardown is accepted,
including queued replacements. Presentation busy state excludes background refreshes; cleanup
settlement still waits for all controller work, including detached operations.

`src-iced/src/app/playback/remote.rs` owns remote resources across profile initialization.
It serializes capability registration, coalesces target-name changes, and keeps reconnecting targets
unavailable to commands until current registration completes. Disconnect, profile switch, failure,
and quit share one cleanup path; late waiters join the same resource cleanup rather than starting
another close.

## 💻 Development

### Commands

| Task                        | Command                                      |
| :-------------------------- | :------------------------------------------- |
| **Run the app**             | `cargo xtask iced run` |
| **Startup smoke gate**      | `xvfb-run -a cargo xtask iced run --smoke` |
| **Build release binary**    | `cargo xtask iced build --release` |
| **Build embedded MPV**      | `cargo xtask mpv build` |
| **Native regression probes**| `cargo xtask iced regress all --file <clip>` |
| **Check everything**        | `cargo xtask check` |
| **Format code**             | `cargo xtask fmt` |
| **Rust tests**              | `cargo xtask test` |
| **Rust clippy**             | `cargo xtask rust clippy` |
| **Regenerate API clients**  | `cargo xtask api generate <jellyfin\|emby>` |
| **Update API schema/client**| `cargo xtask api update <jellyfin\|emby>` |
| **Install optional hooks**  | `cargo xtask hooks install` |

API clients are checked in. For desktop workflows, Java is needed only by the explicit
`api generate` / `api update` commands, which download the pinned OpenAPI Generator 7.22.0 JAR.
Normal build, check, test, and packaging commands do not regenerate clients. Android's
Gradle toolchain still requires its JDK independently; see [Android testing](docs/android-testing.md).
Git hooks are opt-in: `hooks install` activates
`.githooks`, whose pre-commit checks formatting without changing staged files and whose
pre-push runs `cargo xtask check`.

The optional Reicon MCP integration uses pinned `reicon-mcp@1.1.102` through `npx`.
Node.js/npm are needed only when using that integration, not for normal builds or checks.

### Conventions

- **Rust**: formatting is enforced by `cargo xtask fmt`; `unsafe_code` is forbidden workspace-wide; clippy warnings are errors.
- **Display-free logic** lives in `jellypilot-core` and is tested there; `src-iced` keeps orchestration and views.
- **Domain language**: [GLOSSARY.md](GLOSSARY.md) is the glossary; [docs/adr/](docs/adr/) records architecture decisions.
- **Design and promo artwork**: logo sources, screenshots, fonts, and the renderer live in the separate `jellypilot-design` project. From that checkout, run `bun run promo`, then preview publication with `bun run sync:app -- /absolute/path/to/jellypilot`; add `--write` to copy the selected exports. This repository keeps the published files in `assets/promo/` and `assets/screenshots/`, plus the logo used by those assets. `assets/promo/demo.webm` and `demo-poster.webp` are a recorded demo, not design-project exports.

## 📜 Project History

Releases ≤ 1.4.x shipped a Tauri/Solid.js frontend with an embedded web player and a local FFmpeg HLS pipeline. That stack was retired per [ADR 0027](docs/adr/0027-cross-platform-iced-frontend.md). Linux now defaults to the pinned Embedded MPV fork ([ADR 0040](docs/adr/0040-linux-embedded-mpv-default.md)); settings and saved profiles start fresh — no Tauri Store data is imported.

## 🙏 Credits

- [MPV](https://mpv.io/) — the best media player in existence.
- [iced](https://iced.rs/) — the cross-platform GUI library this app is drawn with.
- [Jellyfin](https://jellyfin.org/) and [Emby](https://emby.media/) — the media servers JellyPilot is built for.
