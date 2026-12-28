# Playback and engine specification

This specification defines JellyPilot's desktop playback backends, interface renderer selection, embedded Vulkan presentation, desktop window lifecycle, active playback tools, and diagnostics contracts. For domain terms, see the [Glossary](../../GLOSSARY.md). For system structure and visual tokens, see [Architecture](../architecture.md) and the [Design system](../design-system.md). For living-room PC and mobile rules, see the [TV mode specification](tv-mode.md) and the [Android client specification](android.md).

## Playback backends

JellyPilot plays original or direct streams from Jellyfin and Emby. It never requests Provider Transcode.

| Platform | Default backend | Alternative backend | Notes |
| --- | --- | --- | --- |
| Linux | Embedded MPV Playback | External MPV Playback | Settings revision 0 files recording External migrate once to Embedded. Later explicit External choices persist. |
| Windows | External MPV Playback | Embedded MPV Playback (opt-in) | Opt in through **Settings** or `--embedded`. The Windows baseline requests `hwdec=d3d11va-copy`. |
| macOS | External MPV Playback | None | Passing `--embedded` returns an error. |

Command-line overrides and settings follow fixed rules:

- Persisted Playback Backend changes in **Settings** take effect on the next application launch.
- `--embedded` and `--external` are mutually exclusive launch flags.
- `--smoke-test` selects External MPV Playback unless `--embedded` is also passed.
- Missing embedded assets or unsupported Vulkan formats return explicit errors. JellyPilot never falls back to a system `libmpv` library or silently switches to External MPV Playback.

### Embedded MPV playback

Embedded MPV Playback renders inside JellyPilot's native window using the pinned host-enabled `libmpv` fork and an application-owned baseline configuration. On Windows, `clients/desktop/embedded-mpv/baseline-windows.conf` configures `hwdec=d3d11va-copy` to decode through D3D11VA and copy frames through system memory into Vulkan. Unsupported codecs or adapters fall back to software decoding inside mpv.

### External MPV playback

External MPV Playback spawns a standalone `mpv` process so user `mpv.conf`, scripts, and shaders remain active.

- Process discovery checks the configured executable path first, then `PATH`, then platform default install paths. On Windows, `mpv.com` resolves to `mpv.exe` and spawns with `CREATE_NO_WINDOW`.
- Control and observation run over JSON IPC (`$XDG_RUNTIME_DIR/jellypilot-mpv-<pid>.sock` or `/tmp/jellypilot-mpv-<pid>.sock` on Unix, and `\\.\pipe\jellypilot-mpv-<pid>` on Windows).
- JellyPilot writes customizable episode and intro-skip bindings to `<config>/jellypilot/input.conf` (defaults `Shift+>`, `Shift+<`, and `g`) and appends them with `--input-conf`.
- Each launch appends a process-scoped Lua hook via `--scripts-append`. The hook captures `user-data/jellypilot-volume-generation` on `on_load` and emits `script-message jellypilot-volume-unload <generation> <volume> <mute>` on `on_unload` so per-season volume memory records external volume and mute changes before file unload.

## Interface renderer selection and Linux recovery

The Interface Rendering Backend draws JellyPilot's UI and is separate from the Playback Backend. Saved renderer changes (`render_backend`) apply on the next launch.

| Platform | Available renderers | Default resolution for `auto` |
| --- | --- | --- |
| Windows | `auto`, `dx12`, `vulkan`, `open-gl`, `software` | `dx12` (or `vulkan` when Embedded MPV is active) |
| Linux | `auto`, `vulkan`, `open-gl`, `software` | `vulkan` |
| macOS | `auto`, `metal`, `open-gl`, `software` | `metal` |

Embedded MPV Playback accepts only `auto` and `vulkan`. Combining Embedded MPV with `dx12`, `metal`, `open-gl`, or `software` returns an error directing the user to `--renderer vulkan` or `--external --renderer software`.

At startup, JellyPilot resolves the renderer in this priority order:

1. Command-line override via `--renderer <value>` or `--renderer=<value>`. Accepted values are `auto`, `dx12`, `vulkan`, `metal`, `open-gl`, `gl`, `opengl`, `software`, `vello-cpu`, and `vello_cpu`. Option parsing stops at `--`. Duplicate or invalid values fail without echoing raw argument text.
2. Environment variables `ICED_BACKEND` and `WGPU_BACKEND`. `ICED_BACKEND` accepts `wgpu`, `vello-cpu`, or `vello_cpu`. Setting `ICED_BACKEND=vello-cpu` selects `software` and ignores `WGPU_BACKEND`. Otherwise `WGPU_BACKEND` accepts a comma-separated list of `dx12`, `d3d12`, `vulkan`, `vk`, `metal`, `mtl`, `gl`, `gles`, and `opengl`. Every listed backend is validated against platform and embedded rules.
3. Saved `render_backend` preference in `config.json`. If settings fail to load, resolution falls back to `auto`.

### Linux Vulkan startup recovery

Linux Embedded MPV startup includes an explicit software-shell recovery path when initial Vulkan graphics creation fails.

1. Recovery triggers only on Linux when Embedded MPV is active and no compositor has initialized yet. It never runs in `--smoke-test` or native regression mode. It requires the typed initial graphics failure (`JellyPilot embedded MPV`) and ignores host or `libmpv` errors (`JellyPilot MPV host`).
2. After iced, the tray worker, the preview worker, and the IPC owner drop, JellyPilot replaces the process in place (`exec`). Keeping the PID preserves any active AppImage mount. The new process receives `--graphics-recovery --renderer software`, keeps `--tv` if present, and drops all other arguments.
3. The recovery shell forces `AppMode::Full` even when `AppMode::ControlOnly` is saved. Sign-in and library browsing remain usable without altering saved settings.
4. A persistent notice banner appears at the top of the window with **Open JellyPilot with external MPV** and **Quit**. Playback stays disabled in this shell.
5. Selecting **Open JellyPilot with external MPV** runs an orderly quit handshake and replaces the process with `--external --renderer software` (plus `--tv` when active) without changing saved settings.

## Embedded Vulkan presentation

Embedded MPV shares one Vulkan 1.2 or newer device and one graphics-and-compute present queue between iced and `libmpv` (`gpu-next` with `libplacebo`). Device creation requires `hostQueryReset` and `timelineSemaphore`. Optional decoder-import extensions are enabled when advertised by the driver: `VK_KHR_external_memory_fd`, `VK_EXT_external_memory_dma_buf`, and `VK_EXT_image_drm_format_modifier` on Linux, and `VK_KHR_external_memory_win32` and `VK_KHR_external_semaphore_win32` on Windows.

### SDR presentation formats and scene attachment

Both Linux and Windows select the window presentation format in this fallback order:

1. `Rgb10a2Unorm`
2. `Bgra8Unorm`
3. `Rgba8Unorm`

Format selection follows these invariants:

- sRGB surface formats are excluded. `mpv` outputs gamma-encoded SDR values and iced uses `web-colors`, so automatic sRGB encoding would double-encode video and UI colors.
- Internal `mpv` producer images (`A2B10G10R10_UNORM_PACK32`), the GPU copy, and the private sampled texture stay 10-bit `Rgb10a2Unorm`. That holds even when the window surface uses an 8-bit UNORM format. Startup logs emit a warning on 8-bit output because reduced precision can show banding.
- Linux retains a non-sRGB `Rgba16Float` scene attachment for both SDR and HDR modes. A final presentation pass converts that scene into the swapchain format so translucent UI keeps full alpha precision and HDR transitions do not rebuild renderer pipelines. Windows renders directly into its selected surface format.
- `DeviceContext` retains the chosen surface format for the lifetime of the engine. Reopened windows must support that format. Surface capabilities are queried once per newly created surface and cached so redraws and resizes do not trigger repeated Mesa Wayland WSI registry allocations.

### Experimental Linux Wayland HDR10 presentation

Linux Wayland builds expose an experimental **HDR output** setting (`hdr_output`) with three modes: **Auto** (default), **On**, and **Off**. Changes apply on the next frame without restarting playback.

HDR10 output requires all four conditions:

- The session runs on Linux Wayland.
- The negotiated host ABI is version 2 or newer.
- The selected window surface format is `Rgb10a2Unorm`.
- The surface advertises `BT2100_PQ` color-space support.

If any requirement is absent (including X11, Windows, an 8-bit surface, or ABI version 1), presentation remains SDR. When the user requests HDR under those conditions, **Settings** reports HDR10 as unavailable and `mpv` continues SDR tone mapping.

HDR10 presentation obeys this color and detection contract:

- The host target uses BT.2020 primaries, PQ transfer, 203-nit reference white, 0.0001-nit minimum luminance, 1000-nit target peak, and 10-bit depth. Static HDR10 metadata (MaxCLL and mastering display) is not signaled.
- The video shader decodes PQ BT.2020 video into extended sRGB relative to 203 nits. Iced composes overlays and UI in its `web-colors` gamma domain inside the `Rgba16Float` scene, and the final pass encodes the scene back to BT.2020 PQ. Opaque UI white maps to 203 nits.
- **On** keeps the whole Wayland window surface in PQ whenever supported and maps SDR video into the PQ container. **Off** stays in SDR.
- **Auto** subscribes to `video-params/gamma` over a dedicated read-only JSON IPC connection (`VideoSourceObserver`). This observer runs independently of controls visibility, pause, and account sessions. Values `pq` and `hlg` request HDR10. SDR, unknown, unavailable, video unload, and IPC disconnect clear HDR content state. Pause retains the current source state. Observing decoded source transfer prevents renderer-output feedback loops.
- Changing target color increments a host color epoch and marks cached video invalid until a matching-epoch frame copies. The video region draws black during the transition. The host requests a redraw even while paused. **Settings** receives status updates (`Sdr`, `Active`, or `Unavailable`) through a watch stream.
- RGBA8 screenshots remain SDR previews with out-of-range highlights and wide-gamut colors clipped.

### Host ABI, timeline slots, queue locking, and fatal errors

`jellypilot-mpv-host` maintains a pool of three 10-bit producer images. Synchronization depends on the `JELLYPILOT_MPV_HOST_ABI` environment variable:

- `legacy` (default) negotiates host ABI version 2 (dynamic target color callback) and falls back to version 1 (fixed SDR) on older fork builds.
- `3` requires host ABI version 3 with per-slot Vulkan timeline semaphores. It never falls back to legacy mode, and registration failure is fatal.

In ABI version 3, each producer slot owns an independent timeline semaphore initialized to `0` and advancing by `2` per cycle:

1. `mpv` acquires an idle slot with wait value `2n` and signals `2n+1` when rendering finishes.
2. When `mpv` releases the slot with status `0`, the host queues a three-command-buffer copy that waits on `2n+1` and signals `2n+2`. The batch runs a tracked `COPY_DST` transition, a raw `vkCmdCopyImage`, and a tracked `RESOURCE` transition. No CPU readback or color conversion occurs in the copy.
3. Only GPU completion of that copy returns the slot to idle at value `2n+2`.

Vulkan synchronization and error isolation follow strict rules:

- `DeviceContext::queue_lock` serializes all `VkQueue` submissions, surface configurations, configured-surface drops, presents, and unpresented frame discards between `mpv` and iced.
- Code never holds `QueueLock` across `Host` methods, synchronous `mpv` IPC calls, or swapchain acquisition.
- Native Vulkan swapchain acquisition (`Surface::get_current_texture`) and final composite command encoding execute outside `QueueLock` so blocking WSI waits cannot starve `mpv` queue submissions.
- Any failed producer release (`status != 0`), invalid slot token, duplicate release, or timeline exhaustion halts the host session permanently. Allocation failure, copy submission failure, and `mpv` shutdown have the same fatal effect. The host records the error, wakes the UI, and never manufactures completion or downgrades the ABI.

### Embedded asset resolution and environment variables

Embedded MPV resolves its library and baseline relative to the executable directory first, then the parent install prefix. Bundled relative paths are `lib/jellypilot/libmpv.so` on Linux, `lib/jellypilot/libmpv-2.dll` on Windows, and `share/jellypilot/mpv-baseline.conf` on both platforms. Environment overrides must be absolute existing file paths.

| Environment variable | Purpose | Default |
| --- | --- | --- |
| `JELLYPILOT_LIBMPV` | Absolute path to the pinned host-enabled `libmpv` shared library. | Bundled path relative to executable or prefix |
| `JELLYPILOT_MPV_BASELINE` | Absolute path to the embedded `mpv` baseline configuration file. | Bundled baseline relative to executable or prefix |
| `JELLYPILOT_MPV_HOST_ABI` | Selects `legacy` (ABI 2 then 1) or `3` (strict timeline ABI 3). | `legacy` |

After loading the baseline, the host locks down core player options. It forces `config=no`, `vo=gpu-next`, `gpu-api=vulkan`, `idle=yes`, `terminal=no`, `load-scripts=no`, `osc=no`, and `input-default-bindings=no`. It also assigns an app-scoped `demuxer-cache-dir` and a process-private `input-ipc-server` (mode `0700` socket directory on Linux, named pipe on Windows). Any extra options must use `--name=value` syntax from an explicit playback allowlist.

## Linux idle inhibition

The embedded host context returns `VO_NOTIMPL` for `mpv` screensaver calls. JellyPilot therefore manages Linux idle inhibition directly whenever an embedded Playback Session has a loaded item and is not paused. External MPV handles its own screensaver inhibition.

- On Wayland, `IdleInhibit` binds `zwp_idle_inhibit_manager_v1` once per display connection and creates a `zwp_idle_inhibitor_v1` on the active video `wl_surface`. Caching the display session avoids leaking `wl_registry` objects across pause, resume, reopen, and Picture-in-Picture transitions.
- On X11, `IdleInhibit` requires XScreenSaver 1.1 or newer and calls `XScreenSaverSuspend` on a private X11 connection per active inhibition. Closing the process releases that suspension automatically.
- Only the currently selected presentation surface holds the inhibitor. Pausing, stopping, closing all windows, or switching to another surface releases the prior inhibitor immediately.

## Desktop app modes, single instance, and background residency

Desktop App Modes (`AppMode::Full` and `AppMode::ControlOnly`) are persisted top-level modes that switch live from **Settings** without restarting JellyPilot or interrupting playback. App Mode is independent of Playback Backend and `UiMode`.

| Mode | Default logical size | Minimum size | Resizable | Included views |
| --- | --- | --- | --- | --- |
| `Full` | 1760 by 900 | 1024 by 640 | Yes | Library Browser, Sidebar, Detail, Personal Lists, Saved Filters, player, Login, Settings Modal |
| `ControlOnly` | 480 by 760 | 480 by 760 (equal max) | No | Now Playing, Login, Settings Modal, tray, remote Playback Target |

Window sizing and lifecycle follow these rules:

- On window open, restore, and App Mode switch, JellyPilot caps sizes and minimums to 80 percent of the current monitor's logical dimensions. A 10 percent inset stays free on each edge for native decorations and panels. `ControlOnly` keeps equal minimum and maximum bounds at the fitted size, while `Full` stays resizable. If monitor geometry is unavailable, the compositor owns sizing.
- A primary process owns a local single-instance socket. Launching a second instance forwards `show` (normal launch) or `tvui` (`--tv` launch) to the primary process and exits. `--smoke-test` skips single-instance acquisition.
- **Start Minimized** opens directly into Background Residency only when enabled in settings, the tray initialized, and neither `--smoke-test` nor TV mode is active.

### Background residency and close rules

Closing the main window behaves identically in `Full` and `ControlOnly`:

- When a usable system tray exists, closing the main window destroys the native window and releases its GPU resources rather than hiding it. Animation clocks and image loading demand stop, while authentication, the remote Playback Target, the tray, and the playback runtime stay alive. Saved App Mode does not change.
- `Full` retains its current page, navigation stack, filters, scroll positions, and unsaved **Settings** drafts while dismissing dialogs, popovers, and menus. Reopening restores context and reloads images on demand.
- On main-window close during Embedded MPV Playback, JellyPilot requests a pause and waits for the MPV pause acknowledgement while keeping the window mounted with input disabled. Pause failure retains the window and reports the error. Each close permanently revokes the active presentation lease so earlier queued play or resume commands cannot unpause after close. Close also cancels pending adjacent starts and suspends automatic EOF advancement.
- **Tray Show** or a second launch restores the window without automatically resuming paused embedded playback.
- An explicit remote, tray, or MPRIS **Play**, **Resume**, or new-item request restores a visible embedded player before playback starts or resumes. Failed window restoration leaves playback paused and reports an error, with no headless audio fallback. Non-play commands (Pause, Stop, volume, and seek) and network reconnect never open the window.
- On main-window close during External MPV Playback, the standalone MPV window continues playing normally.
- If the tray failed to initialize, closing the last window runs an orderly quit. An active Picture-in-Picture window is the sole exception and keeps the process alive until closed or returned.
- **Quit Application** ends the Playback Session, closes all windows including Picture-in-Picture, disconnects the media server and tray, and exits cleanly.

## Native picture-in-picture

Linux and Windows Embedded MPV builds can transfer an active Playback Session to one auxiliary native window outside TV mode via **More** then **Picture-in-picture**. External MPV keeps its independent window, and macOS does not expose this feature.

- The auxiliary window shares the same MPV host, media item, Playback Session, position, tracks, and Linux idle inhibitor. It does not reload media, change Playback Backend, or switch App Mode. Only one window controls the video copy target, presentation color target, and idle inhibitor at a time.
- The frameless always-on-top window opens at 480 by 270 logical pixels (minimum 280 by 158, resizable) with the stable title `JellyPilot — Picture-in-Picture`.
- In `Full` mode, the main window stays usable for browsing. Its Now Playing view shows a placeholder with **Return** and **Back**. Entering TV mode first returns video to the main window before activating TV mode.
- Dragging the video background moves the window. Six-pixel edge strips (north, south, east, and west) and 12-pixel corner regions initiate native window resize without intercepting control clicks.
- The header shows the truncated media title plus 40 px **Return** and **Close** buttons. The footer centers a 40 px **Play** or **Pause** button and monospace elapsed time. Controls hide after 3 idle seconds or pointer exit, stay visible when paused, focused, transitioning, or showing an error notice, and release hit targets when hidden. Scoped shortcuts are `Space` (toggle pause), `Escape` (return), and `Tab` or `Shift+Tab` (focus traversal).

Transition handshakes protect playback continuity:

- **Return** (or `Escape`) reopens a closed main window if needed and restores prior fullscreen state. It waits for the main presentation to become `Ready` before closing the auxiliary window, and keeps playing or paused state unchanged. Failure or timeout retains the auxiliary window and shows an inline error.
- **Close** sends a pause command, waits for controller acknowledgement before closing the auxiliary window, and preserves any browsed main page. Pause failure retains the auxiliary window with an inline error. A newer explicit pause cancels any deferred resume.
- Closing the main window while the auxiliary window is active never pauses playback or quits the app, even without a tray. Compositor-forced closure of the auxiliary window pauses playback, revokes queued commands, and triggers orderly quit if no main window or tray remains.
- Window IDs, transition generations, session tokens, and media replacement generations fence stale callbacks. Playback end, account handoff, and Quit retire the window.
- On Linux, desktop windows (main and auxiliary) advertise Wayland `app_id` and X11 `WM_CLASS` `top.pigfun.jellypilot` to match the installed desktop entry. On Wayland, applications do not control arbitrary screen placement or guaranteed always-on-top stacking. On niri, float the window manually or match `app-id` `top.pigfun.jellypilot` with exact title `JellyPilot — Picture-in-Picture` in a window rule. Cross-workspace stickiness is not provided.

## Embedded player input and chrome behavior

Embedded player controls use dark cinema styles regardless of app theme. **Complete** and **Minimal** are automatic visibility states, not user-selected layouts. All visibility changes are instantaneous with no fade animation or outgoing inert hit targets.

### Visibility states and hide timers

Control visibility and auto-hide rules operate independently per zone:

- Moving the pointer into the bottom control zone (including a 48 px approach band above the controls height) reveals bottom **Complete** controls. Top corner zones reveal the top **Back** button independently. Central pointer movement reveals only the cursor.
- Leaving a control zone hides that zone immediately. Leaving the player window enters **Minimal** immediately.
- Stationary **Complete** controls, the top **Back** button, and the cursor each run an independent 3-second idle hide timer.
- Slider drags, keyboard focus inside controls, and open menus or popovers hold controls and the cursor visible. Focus inside **Information** alone does not hold transport open. Releasing a hold outside a control zone enters **Minimal** immediately.
- **Minimal** shows an 80 px bottom scrim and a read-only 4 px bottom progress line with buffered ranges alongside real chapter and intro or credit markers. Buffer-range sampling stays active while **Complete** or **Minimal** chrome is visible and stops when the chrome hides. During playback, **Minimal** hides after 3 seconds without central pointer motion extending it. While paused, **Minimal** and a circular 72 px central pause indicator stay visible without forcing **Complete** controls open. Resuming while **Complete** controls are hidden starts a fresh 3-second **Minimal** timer.
- **Complete** controls use a 340 px bottom scrim and 160 px top scrim without video sampling or progressive blur.

### Controls, keyboard shortcuts, and click-to-activate guard

The lower bar holds left metadata, centered transport, and four right tools. Transport buttons are 40 px previous, 44 px play or pause, and 40 px next. Right tools are four 40 px targets: **Subtitles**, **Volume**, **More**, and **Fullscreen**. The 85 by 48 thumbnail hides at 900 px or narrower. Controls stay on one row through 768 px and reflow below that width without shrinking targets. **Volume** opens an on-demand 84 px slider and mute button. **More** opens a 300 px popover containing **Audio**, **Viewing Queue**, **A-B Repeat**, **Information**, **Picture-in-picture** (when available), and the series Intro Skipper switch for eligible episodes. **Information** opens a right-aligned popover (max 380 px, no pin mode) that samples MPV statistics once per second only while open. It strips URL credentials and query strings before decoding filenames.

Keyboard shortcuts operate only during active embedded playback when input is not captured by text fields, menus, or modals:

| Input | Behavior |
| --- | --- |
| `Left` and `Right` | Seek backward or forward 5 seconds (repeats while held). |
| `Up` and `Down` | Raise or lower volume by 5 percentage points within 0 to 100 percent (repeats while held). |
| `Space` | Toggle play and pause (no repeat). |
| `F` | Toggle fullscreen (no repeat). |
| `Escape` | Exit fullscreen after dismissing open menus or modals (no repeat). |
| `Tab` and `Shift+Tab` | Reveal **Complete** controls and traverse focus. |
| Left click on video | Toggle play and pause in an already focused window (no double-click action), or dismiss an open player menu without toggling playback. |

`ActivationGuard` tracks window focus transitions across the player and its overlays without a timed lockout. A background click that activates an unfocused window never toggles playback, while clicking explicit controls (play, pause, timeline, or volume) works on that first click. Iced exposes no activation-origin metadata. Keyboard or taskbar activation followed directly by a background click with no intervening pointer motion or key event therefore also consumes one click conservatively.

### Global toast suppression

Desktop and TV suppress all global warning and error toasts while a Playback Session is active. Suppression covers paused sessions as well as pending start and stop transitions. Entering playback hides any active toast immediately. Toasts raised during playback are discarded rather than replayed after exit, while diagnostic event recording continues normally.

## Direct playback, track resolution, and season volume memory

Direct Playback starts immediately when the user activates **Play**, **Resume**, or **Play from beginning**, without an intermediate track-picker dialog. Desktop passes null explicit stream indices so `jellypilot-sdk` resolves initial audio and subtitle tracks consistently across Desktop and Android.

Audio track resolution follows this precedence order, re-derived against the resolved media source after PlaybackInfo returns:

1. Explicit audio stream index or media source selection (when supplied by a caller such as Android preplay sheets).
2. Remembered per-series (episodes) or per-item (movies) audio preference in device-local `audio-tracks.json` within the active Profile Scope (matched by language and optional server title).
3. Original audio language when **Prefer original audio** is enabled, resolved from server metadata or TMDb context.
4. Media server default audio stream index, then the container default stream flag.

Subtitle track resolution follows this precedence order:

1. Explicit subtitle stream index (when supplied).
2. Remembered per-series or per-item subtitle preference in `audio-tracks.json`, which can specify a track or explicit **Off**.
3. Global **Subtitle languages** preference list.
4. Media server default subtitle stream index, then the container default stream flag.

### Per-season volume memory

When **Remember season volume** is enabled (default on), JellyPilot stores device-local MPV volumes in `season-volumes.json` keyed by `(ProfileScope, series_id, season_number)`, where season `0` represents specials. Stored volumes accept any finite nonnegative MPV value (0, normal range, or values above 100) and restore before audio playback starts. Invalid inputs or write failures leave live memory and the file intact. Unreadable or corrupt files return errors instead of acting as empty memory.

## Seek preview

The desktop embedded player's complete timeline uses `iced::widget::timeline` paired with the standalone `iced_mpv_preview` decoder. Android, TV mode, and External MPV do not use this timeline preview integration.

### Source resolution and security

Preview frame sourcing follows strict authentication, fallback, and resource rules:

- Existing server Trickplay metadata and atlases for the current item and resolved media source take priority. JellyPilot never requests server-side Trickplay generation.
- When Trickplay metadata or atlases are unavailable, on-demand decoding runs only if the native decoder is available and the stream is fully seekable (`seekable=true` and `partially-seekable=false`).
- Authentication or session errors block fallback rather than issuing another authenticated read.
- Loading and decoder errors retain the timestamp and real chapter or intro range labels without displaying a stale image. Nonseekable streams display time-only hints. Unknown or invalid durations keep elapsed time without inventing a range.
- `iced_mpv_preview` borrows the playback controller's already-resolved `AuthenticatedUrl` through a revocable source capability. It preserves query credentials verbatim with no new headers, URL synthesis, playback negotiation, or main-stream changes. Targets and frame timestamps use `mpv`'s normalized timeline unchanged, with default HLS and TS start-time rebasing intact.
- Preview work binds to the authenticated session, active file, and source lease generation. Lock ordering is source admission, then decoder binding, then mailbox mutation. Revocation invalidates the mailbox before terminal cleanup awaits.
- Sizes and caching are bounded: Trickplay limits metadata to 2 MiB, atlases to 8 MiB, and decoded atlases to 16 million pixels. Failed decoder generations do not retry on every hover change. Window exit retires the decoder binding before discarding UI state, and reopening mints a new timeline generation. Credentials never enter preview identities, diagnostics, or rendered UI.

### Card geometry and timeline input

The timeline preview card and its input handling obey these rules:

- Preview images keep their aspect ratio inside a fixed 240 by 135 logical-pixel slot in a 256 by 179 card. The card uses 8 px padding, an 8 px gap, and a fixed 20 px line of bold 14 px monospace time and truncated real labels. The slot shrinks proportionally only when the measured timeline is narrower.
- The card has a 12 px outer radius, an 8 px image radius, and an opaque `#191A21` fill. A black 45 percent shadow sits at y 8 px with 24 px blur, with no video blur sampling.
- The card anchors 22 px above the 4 px rail center (24 px from the rail bottom edge, 2 px above the 40 px input region). It clamps to the viewport. Pointer Y movement and differing image aspect ratios never move the card vertically.
- Hovering never seeks. Pointer or touch drag release commits one seek only when the stream is fully seekable.
- When the timeline has keyboard focus, `Left` and `Right` commit 1-second seeks, `Shift+Left` and `Shift+Right` commit 10-second seeks, and `Home` and `End` seek to range endpoints. A temporarily disabled focused timeline consumes these keys without issuing commands or falling through to global shortcuts.
- Mouse wheel scrolling does not seek through the timeline.
- Unfinished preview demand cancels on `Escape`, `Tab`, focus or touch loss, control hide, fullscreen transition, or playback replacement. Cancellation never undoes an already submitted seek or an independent volume gesture.

## Viewing queue

The Viewing Queue (**Up next** in English, **待播队列** in Simplified Chinese) is a temporary, device-local list of movies and episodes within one Profile Scope. It runs on desktop and native TV. It has no disk persistence and stays separate from the current-season episode list, Watchlist, Favorites, and server playlists.

### Queue capacity, management, and focus

Queue storage and editing enforce these rules:

- The queue holds up to 100 entries. Adding an item already in the queue repositions the existing upcoming entry instead of creating a duplicate.
- Detail pages offer **Play next** and **Add to queue** for playable movies or resolved episodes without starting playback. Adding opens the queue panel even when playback is stopped.
- Entries carry their explicit Resume or Beginning start position. Supported edits are **Play now**, move up, move down, remove, and clear. Editing never seeks, stops, or switches the active item.
- Every action targets a stable entry ID rather than a visible row index. Stale edits after queue or Profile Scope changes are rejected. In-flight starts disable conflicting edits until settlement.
- First **Up** and last **Down** actions are disabled. On desktop, reaching a disabled sort boundary focuses **Close**. On TV, focus remains on the disabled action so directional keys can leave it. Repeated `Enter` never converts sorting into **Play** or **Remove**.

### Consumption, lifetime, and layout

Playback advancement and panel layout follow these rules:

- **Play now** starts through the standard playback path and removes that exact entry only after confirmed start. Start failure keeps the entry queued with retry feedback.
- Manual **Next** and natural **EOF** select the queued head first and fall back to next-episode lookup only when the queue is empty. Natural EOF still requires **Automatically play next item**, open admission, and visible playback.
- **Previous** remains previous-episode lookup without inventing history. MPRIS, tray, remote Next, and TV share the same effective next-item projection.
- Ordinary Play, Stop, and embedded window close preserve the queue, and suspension never triggers automatic advancement. Application exit, explicit **Disconnect**, and successful **Profile Switch** clear the queue. Failed candidate logins keep the current profile's queue.
- Desktop shows a popover within 16 px margins capped at `min(520 px, viewport width - 32 px)` wide and `min(640 px, viewport height - 64 px)` tall. It uses 40 px minimum targets, fixed **Close** and **Clear** controls, and a scrolling body.
- TV displays an 800 px scaled side panel inside 96 px horizontal and 60 px vertical safe margins. It keeps **Close** fixed in the header, places the action hint in the footer, and puts current playback, entries, **Clear**, and feedback in one scrolling region.

## Secondary text subtitles and A-B repeat

Desktop and native TV share current-file secondary text subtitles and A-B Repeat through the serialized MPV controller. Detail track specifications remain read-only, and Android is unchanged.

### Secondary text subtitles

Secondary subtitle selection obeys these constraints:

- The subtitle menu separates **Primary subtitle** from **Secondary text subtitle**. Primary selection keeps saved preferences and server reporting. Secondary selection is file-local, defaults to **Off**, and is never persisted as a primary preference or reported to the server.
- Candidate lists include only MPV-loaded tracks whose codec identifies a text format. Unknown and bitmap codecs are excluded.
- Secondary selection must differ from the primary track and requires an active known text primary track. Turning primary **Off** or choosing a non-text primary clears secondary selection. Promoting the active secondary track to primary clears the secondary role first.
- Every change reads back observed roles from MPV to confirm settlement. Busy, unavailable, and failed states remain distinct from **Off**. If an external MPV change removes an eligible primary while a secondary track is active, **Off** remains enabled so the user can clear it.
- Secondary subtitles use MPV's upper-screen placement and stripped ASS styling while preserving primary styling. Stop, media replacement, and profile retirement clear selection and reject late commands from prior media generations.

### A-B repeat

A-B Repeat configuration obeys these rules:

- Controls provide **Mark A**, **Mark B**, repeat on and off, **Restart from A**, and **Clear**. Unset points display as an em dash in the UI.
- Editing requires active, fully seekable media with a known finite positive duration and enforces `0 <= A < B <= duration`. Unknown or cache-only seekability disables editing.
- **Mark A** records the displayed current position and clears B. **Mark B** requires a valid A and a later position, then installs unlimited repetition after confirmed settlement. Marking never seeks or resumes. **Restart from A** is the only action that explicitly seeks, and it preserves pause state.
- Turning repeat off keeps points A and B. Turning repeat back on reinstalls B in MPV's required property order without jumping to A. **Clear** removes both points.
- If seekability or duration becomes unavailable while an interval is set, new marks, enable, and restart disable while disabling repeat, **Clear**, **Refresh**, and **Close** remain reachable.
- Loop options are file-local and reset on every app-controlled load so global MPV options never leak intervals into the next item. Closing the panel keeps the loop active. Stop, media replacement, and profile retirement clear it.
- Desktop **Subtitles** (240 px wide) anchors at the lower-right 16 px margin and opens upward. Desktop **A-B Repeat** (`min(320 px, viewport width - 32 px)`) anchors at the upper-right 16 px margin and opens downward. Both shrink to content above an inert background with 40 px minimum targets and a fixed **Close** button. TV uses 744 px scaled panels inside 96 px and 60 px safe margins with role-to-track subtitle subpages.

## Native media segments intro skipper

Intro Skipper reads `GET /MediaSegments/{itemId}` through the generated Jellyfin OpenAPI client. It has no legacy Intro Skipper plugin endpoint fallback and excludes elevation-gated segment editor endpoints. Native `Intro` and `Outro` segments map to Introduction and Credits with ticks converted to seconds. Every valid range is preserved independently, even when multiple ranges share a type. `Recap`, `Preview`, `Commercial`, and `Unknown` segments are ignored. Intro Skipper applies to episodes only and respects provider capabilities.

Policy state lives in `jellypilot_core::intro_skipper::IntroSkipper`:

- Eligibility is exact start-inclusive and end-exclusive with no lookahead. Ordinary media chapters are never inferred as skip ranges.
- Desktop global **Intro Skipper Setting** has two choices: **Automatic** (default) and **Manual**. Legacy `off` preferences migrate once to **Manual** without opting former Off users into automatic skipping.
- Desktop persists a profile-scoped **Series Intro Skipper Preference** in `config.json` that overrides the global setting across episodes and restarts. Normalization stores only overrides that differ from the global setting. Choosing the global value removes that series override, and changing the global setting removes every matching override across all scopes.
- In TV mode, the in-player skip toggle changes only the current Playback Session without mutating global or per-series preferences.
- **Automatic** mode is silent and performs at most one automatic seek attempt per fetched range per Playback Session. Eligibility is consumed when the seek is issued, even if the seek fails. Seeking back does not re-arm a consumed range.
- Desktop **Manual** mode keeps the skip action visible for the entire current stay inside the range unless dismissed or activated. The prompt does not force **Complete** controls open and stays available after **Minimal** hides. Leaving and re-entering the range makes the manual prompt available again even after prior dismissal or manual skip.
- **Credit Skip** seeks to the end of the credit range rather than directly starting another item. Normal natural-EOF handling advances to the next queued item or episode when auto-next is enabled.

## Linux MPRIS D-Bus contract

On Linux, JellyPilot exposes the current Playback Session on the session D-Bus at bus name `org.mpris.MediaPlayer2.JellyPilot` and object path `/org/mpris/MediaPlayer2`, implementing `org.mpris.MediaPlayer2` and `org.mpris.MediaPlayer2.Player`.

- Bus name acquisition uses `DoNotQueue` so a second instance neither replaces nor queues behind an existing owner. A missing session bus, name conflict, or lost connection disables MPRIS cleanly until restart without blocking startup or playback. `--smoke-test` omits MPRIS registration.
- Supported root properties are `Identity="JellyPilot"`, `CanRaise=true`, `CanQuit=false`, and `HasTrackList=false`. `Quit`, `OpenUri`, TrackList, and Playlists are unsupported.
- Metadata publishes locally minted `mpris:trackid`, `xesam:title`, and `mpris:length` only. Credential-bearing media and artwork URLs never cross D-Bus.
- Every incoming command is revalidated against the active authenticated session, playback admission, replacement generation, and track identity within a 5-second timeout. `SetPosition` rejects stale track IDs and out-of-range timestamps.
- Explicit `Play` or `PlayPause` resume of hidden embedded playback restores the main window through the presentation lifecycle before unpausing.
- `CanGoNext` and `CanGoPrevious` are true only while playing (never while paused) and when an effective next item or previous episode exists.
- `Rate` reports actual observed speed even when External MPV runs outside 0.25 to 4.0. Declared `MinimumRate` and `MaximumRate` expand to contain that observed rate. New positive `SetRate` requests clamp into 0.25 to 4.0 under MPRIS best-fit rules, and `Rate(0.0)` pauses.
- `Seeked` emits once per confirmed applied seek (and on paused position changes or jumps over 2 seconds), never on rejected or stale receipts.

## Danmaku rendering module status

Danmaku support consists of display-free core logic, a native iced overlay widget, and an isolated verification scene. Normal desktop, TV, and Android playback do not load or display danmaku yet, and External MPV is excluded.

- `jellypilot_core::danmaku::Track` validates immutable timelines capped at 100,000 comments and 4,096 UTF-8 bytes per comment. Colors use `0xRRGGBB`, and line breaks normalize to single spaces.
- `jellypilot_core::danmaku::Clock` interpolates confirmed playback samples for at most 500 ms. It freezes on pause or buffering and hides the position while seeking.
- `jellypilot_core::danmaku::Scheduler` places `Scroll`, `Top`, and `Bottom` comments across up to 256 lanes (hard cap 256 visible). Colliding or excess comments drop instead of queuing. Backward seeks and forward jumps above 1 second trigger binary-search reconstruction.
- `jellypilot_ui::widgets::danmaku` draws cached shaped paragraphs clipped to the viewport with click-through input. It stops redraws when paused, buffering, seeking, stale, disabled, or empty. Defaults are 24 px text, 75 percent opacity, 50 percent coverage, 48 visible comments (hard cap 128), 10-second scroll, and 5-second fixed lifetimes. Independent switches control the 1 px eight-direction dark outline (`outline_enabled`) and the 2 px five-sample downward shadow (`shadow_enabled`).
- Run the isolated scene with `cargo xtask iced danmaku` or the headless smoke gate with `cargo xtask iced danmaku --smoke`.

## Diagnostics and startup capture

JellyPilot provides in-app sanitized diagnostics, opt-in session player logs, and a standalone console preflight and capture binary.

### In-app logs and player log capture

In-app diagnostic capture and export obey these bounds:

- `JELLYPILOT_LOG` sets the tracing filter (default `warn`). Output writes to stderr and tees into a bounded 8 MiB in-memory `LogBuffer` that evicts oldest complete lines when full.
- `jellypilot_core::diagnostics::Diagnostics` retains at most 200 sanitized rows across seven categories (`Connection`, `Auth`, `Playback`, `Player`, `Remote Control`, `Artwork`, and `Config`). Consecutive identical events coalesce into one row with a repetition count. Sanitization redacts bearer tokens and sensitive URL query parameters (`api_key`, `apikey`, `access_token`, `token`, `password`, `auth`, and `authorization`).
- Session-only player log capture (`jellypilot_core::player_logs::PlayerLogs`) is disabled by default. When enabled, IPC sends `request_log_messages` at level `v` and retains up to 8 MiB in memory (16 KiB max per message). Capture never writes continuously to disk or forwards `mpv` output into application tracing. Before storage, it omits oversized messages, URLs, query strings, indented continuation lines, credential keywords, and HTTP headers (except `ao` and `vo`) and redacts remaining tokens. Disabling capture keeps already recorded lines in memory until exit.
- **Settings** exports a combined support document with the app header, 200-row sanitized diagnostics, 8 MiB tracing tail, and sanitized player log. Export writes a new timestamped file under `<config>/jellypilot/logs/jellypilot-logs-YYYYMMDD-HHMMSS.log` and never overwrites existing files.

### Standalone `jellypilot-diagnostics` helper

`jellypilot-diagnostics` is a console-only binary built with `#![forbid(unsafe_code)]` that links no desktop or player crates.

#### Preflight mode

Run `jellypilot-diagnostics [--config PATH] [--output PATH]` for read-only local checks without desktop, player, keyring, or network initialization. Preflight never migrates or writes settings. It emits allowlisted check lines (`ok`, `info`, `issue`, or `not probed`) with no file paths, environment values, raw settings, or logs. `--output` creates a new file (mode `0600` on Unix) and refuses to overwrite existing files.

#### Startup capture mode

Run `jellypilot-diagnostics --capture-startup [--app PATH] [--timeout-secs N] [--output PATH] [-- APP_ARGS...]` to observe the real `jellypilot` binary beside the helper (or at `--app`) for 1 to 300 seconds (default 30 seconds). This mode cannot combine with `--config`. It preserves existing `JELLYPILOT_LOG` and `RUST_BACKTRACE` values, or sets defaults `info,jellypilot_iced=debug,wgpu_hal=info,naga=warn,iced_winit=warn` and `1`. Raw output stays in bounded memory (16 KiB per line, 1 MiB sanitized tail per stream). The helper records startup stages and `JELLYPILOT_RENDERER` metadata, stops only the spawned child at the deadline, and emits a sanitized report.

| Exit code | Preflight meaning | Startup capture meaning |
| --- | --- | --- |
| `0` | No blocking local findings (not a readiness proof). | Captured child exited `0` with complete output and did not hand off to an existing instance. |
| `1` | One or more local `issue` findings detected. | Spawn error, non-zero exit, timeout, existing-instance handoff, or truncated capture evidence. |
| `2` | Invalid command-line arguments or report output failure. | Invalid command-line arguments or report output failure. |

For automated test tiers and fork pinning details, see the [Verification and forks guide](../guides/verification-and-forks.md).
