# JellyPilot architecture

JellyPilot is a native Jellyfin and Emby client with custom-drawn desktop apps for Linux, Windows, and macOS plus a native Android client. Both clients share display-free Rust domain crates and one business SDK while keeping rendering and platform integration separate.

## Workspace layout and crate boundaries

The repository uses two Cargo workspaces on Rust 1.100.0 (`rust-toolchain.toml`, edition 2021). Splitting them keeps Android and shared Rust builds independent of the pinned desktop UI fork.

The root workspace (`Cargo.toml`) builds display-free domain crates, the shared business SDK, UniFFI bindings, and `xtask`. It excludes `clients/desktop`, the generated OpenAPI crates, and `target/vendor/iced`.

The desktop virtual workspace (`clients/desktop/Cargo.toml`) builds the iced application, the design system, the embedded MPV Vulkan host, and the launcher binaries under `clients/desktop/crates/`. It resolves `iced`, `iced_runtime`, `iced_renderer`, `iced_wgpu`, and `iced_mpv_preview` from `target/vendor/iced`, materialized from `clients/desktop/iced-source.json`.

Native Rust `cargo xtask` runs all maintained build, lint, test, and packaging workflows. Java is required only on demand when regenerating OpenAPI clients, and Android Gradle manages its own JDK separately.

```mermaid
flowchart LR
	subgraph Desktop["Desktop workspace (clients/desktop/Cargo.toml)"]
		Launcher["jellypilot-launcher"]
		App["jellypilot-iced"]
		UI["jellypilot-ui"]
		Host["jellypilot-mpv-host"]
		Launcher --> App
		Launcher --> Host
		App --> UI
		App --> Host
	end

	subgraph Shared["Shared workspace (Cargo.toml)"]
		Sdk["jellypilot-sdk"]
		Ffi["jellypilot-ffi"]
		Core["jellypilot-core"]
		Auth["jellypilot-auth"]
		MS["jellypilot-media-server"]
		Mpv["jellypilot-mpv"]
		Session["jellypilot-session"]
		Api["media-server-api"]
		Ffi --> Sdk
		Sdk --> Core
		Sdk --> Auth
		Sdk --> MS
		Sdk --> Session
		MS --> Api
	end

	subgraph Android["Android client (clients/android/)"]
		Compose["Kotlin and Compose UI"]
		AndroidMpv["JNI libmpv and Media3"]
	end

	App --> Sdk
	App --> Core
	App --> Auth
	App --> MS
	App --> Mpv
	App --> Session
	Compose --> Ffi
	MS <-->|REST| Server["Jellyfin or Emby server"]
	Session <-->|WebSocket| Server
	Mpv <-->|JSON IPC| ExtMpv["External MPV"]
	Mpv <-->|JSON IPC| Host
	Host -->|10-bit GPU copy| App
```

Each package in the repository has one clear boundary:

| Package | Workspace or tree | Responsibility |
| --- | --- | --- |
| `jellypilot-core` | Shared (`Cargo.toml`) | Display-free browse state machine, JSON settings, request gate, Intro Skipper policy, artwork demand lifecycle, diagnostics, player logs, startup capture, and viewing queue |
| `jellypilot-auth` | Shared (`Cargo.toml`) | Password login, Quick Connect, Saved Service Profiles, zeroizing session wrappers, and OS keychain storage |
| `jellypilot-media-server` | Shared (`Cargo.toml`) | Jellyfin and Emby HTTP facades, signed image references, shared disk cache, and RGBA raster decoding adapter |
| `jellypilot-mpv` | Shared (`Cargo.toml`) | External and embedded MPV JSON IPC, process lifecycle, player log capture, and `PlaybackSession` state transitions |
| `jellypilot-session` | Shared (`Cargo.toml`) | Media-server WebSocket command channel, `SessionsStart` handshake, keepalive, and reconnect lifecycle |
| `jellypilot-sdk` | Shared (`Cargo.toml`) | Active profile scope, serialized account transactions, `OperationToken` cancellation, playback admission, and shared business rules |
| `jellypilot-ffi` | Shared (`Cargo.toml`) | Thin UniFFI conversion layer that exposes `jellypilot-sdk` to Kotlin |
| `xtask` | Shared (`Cargo.toml`) | Build, check, test, fork preparation, embedded MPV staging, packaging, Android automation, monitoring, and architecture guardrails |
| `crates/media-server-api` | Excluded generated crates | Checked-in OpenAPI client bindings for Jellyfin and Emby |
| `jellypilot-ui` | Desktop (`clients/desktop/Cargo.toml`) | Design tokens, palettes, iced `Catalog` styles, custom widgets, overlay positioning, and desktop loaders for shared `assets/ui/` fonts, Reicon icons, and brand marks |
| `jellypilot-mpv-host` | Desktop (`clients/desktop/Cargo.toml`) | Audited Vulkan, libmpv host ABI, DMA-BUF and Win32 import extensions, GPU copy pool, and Linux idle inhibition |
| `jellypilot-iced` | Desktop (`clients/desktop/Cargo.toml`) | Safe Rust desktop application shell, screens, tray, subscriptions, embedded compositor, and TV mode |
| `jellypilot-launcher` | Desktop (`clients/desktop/Cargo.toml`) | Executable entry points (`jellypilot` and `jellypilot-diagnostics`) plus the two private unsafe graphics handoffs |
| `clients/android/` | Separate Gradle build | Native Kotlin and Jetpack Compose client, Android Keystore wrapper, JNI libmpv player, Media3 `MediaSession`, and shared `assets/ui/` fonts and icons |

### OpenAPI facades, configuration, and credentials

Checked-in OpenAPI clients live under `crates/media-server-api/jellyfin` and `crates/media-server-api/emby`. Application code never imports generated API models directly. All HTTP calls pass through JellyPilot facades (`JellyfinLogin`, `JellyfinLibrary`, `JellyfinPlayback`, and `JellyfinRemoteControl`) in `jellypilot-media-server`. Narrow manual HTTP code remains allowed only where OpenAPI is not a fit, such as WebSocket remote sessions.

Credential-bearing and token-bearing HTTP clients never follow redirects. Authenticated image requests never follow redirects. Only token-free public server discovery follows bounded redirects, and every hop must keep the same scheme, host, and effective port.

Desktop settings are stored as JSON in `config.json` under the platform configuration directory (`jellypilot/config.json`) through `jellypilot-core::config::SettingsStore`. Access tokens never appear in `config.json`. Desktop stores credentials in the OS keychain through `jellypilot-auth` (`keyring`), and Android stores credentials in Android Keystore-backed encrypted storage. Access tokens cross frontend boundaries only inside zeroizing wrappers (`SensitiveSavedSession` and `Zeroizing<String>`).

Quick Connect stays inside Login for one explicit Jellyfin server URL. It polls on an isolated client for up to five minutes and discards partial state on cancellation. Pairing secrets stay inside the async workflow and are zeroized when that workflow finishes.

## Unsafe isolation and compile-time guardrails

Both workspaces set `[workspace.lints.rust] unsafe_code = "forbid"` and deny all Clippy warnings. Every maintained crate inherits `[lints] workspace = true` except two audited desktop packages:

- `jellypilot-mpv-host` owns all Vulkan, libmpv, Wayland idle-inhibit, and X11 screensaver FFI behind safe Rust types.
- `jellypilot-launcher` owns the `jellypilot` GUI binary and the `jellypilot-diagnostics` console binary. Its `main.rs` sets `mimalloc` as the global allocator to avoid large idle glibc thread arenas. That file defines the two private unsafe graphics handoffs (`application_engine` and `configure_surface`) injected via `EmbeddedEngineFactory`. On Windows, it also supplies the Win32 message pump for the tray worker thread. Its `diagnostics.rs` binary sets `#![forbid(unsafe_code)]` and references no desktop or player crates.

Both allowlisted packages set `unsafe_op_in_unsafe_fn = "deny"` and enable `clippy::disallowed_methods` and `clippy::disallowed_types`.

Root `clippy.toml` and `xtask/src/guardrails.rs` enforce architectural invariants during `cargo xtask check`:

| Rule | Enforced by | Purpose |
| --- | --- | --- |
| Ban `std::env::set_var` and `std::env::remove_var` | `clippy.toml` | Prevent process-global environment races across threads and parallel tests |
| Ban `std::process::exit` | `clippy.toml` | Prevent skipping `Drop` teardown for MPV host, IPC sockets, tray, and single-instance locks |
| Ban `iced_core::Color::from_rgb*` outside `jellypilot-ui` | `clippy.toml` | Keep every UI color inside design-system tokens and `Catalog` styles |
| Ban direct `wgpu::Surface::get_capabilities` and `get_default_config` | `clippy.toml` | Force cold-path surface capability caching through `DeviceContext` |
| Ban direct `wayland_client::globals::registry_queue_init` | `clippy.toml` | Keep Wayland global binding to once per display inside `IdleInhibit` |
| Keep `jellypilot-core` free of display and desktop crates | `xtask/src/guardrails.rs` | Protect Android and display-free tests from iced, GTK, wgpu, and tray dependencies |
| Keep desktop packages out of root `Cargo.toml` | `xtask/src/guardrails.rs` | Prevent shared and Android builds from resolving `target/vendor/iced` |
| Enforce `unsafe_code = "forbid"` and exact allowlist | `xtask/src/guardrails.rs` | Stop new crates from introducing `unsafe` without audit |
| Ban built-in `iced::Theme` variants in views | `xtask/src/guardrails.rs` | Prevent silent dark-palette fallbacks in `jellypilot-ui` theme lookup |

## Desktop application state and Background Residency

The desktop application in `clients/desktop/crates/jellypilot-iced` splits state into one shared `Kernel` (`clients/desktop/crates/jellypilot-iced/src/app/kernel.rs`) plus focused per-module state slices. Top-level `update` routes each message enum directly to its owning module.

`Kernel` holds cross-module runtime resources only. It owns `SettingsStore`, `Localizer`, `AuthStore`, `Arc<Sdk>`, `HandoffChannel`, and the projected connection state (`client`, `connection`, `connected_identity`, and `active_profile`). It also holds `RequestGate`, `ItemActions`, `Diagnostics`, notices and toasts, undo state, `Tray`, `artwork_adapter`, and `avatar_adapter`. State used by one screen stays private to that module's slice.

Remote Playback Target ownership lives inside `clients/desktop/crates/jellypilot-iced/src/app/playback/remote.rs` because remote commands share `SessionView` and terminate in playback controller actions. Playback orchestration consumes accepted transitions from `jellypilot-mpv`'s `PlaybackSession` rather than predicting controller acceptance. Disconnect, profile switch, failure, and quit share one serialized remote cleanup path.

### Single-instance compositions and close lifecycle

Desktop runs as one single-instance OS process. The single-instance listener uses a blocking accept loop with self-connection wakeup rather than polling, so idle background wakeups stay near zero. A second launch notifies the running instance and exits.

Inside that process, `State` selects between two mutually exclusive UI compositions without restarting the runtime, MPV IPC, remote Playback Target, or tray:

- Full mode and TV mode populate `State.full` (`FullUi`), which holds `home`, `browse`, `detail`, `personal_lists`, `collections`, and `list_playback`.
- Control-Only drops `State.full` and keeps only the shared runtime, `Kernel`, Login, Settings, Now Playing, remote Playback Target, and tray.

Both Full and Control-Only use the same Background Residency close lifecycle:

1. If no tray initialized, closing the last window performs an orderly shutdown.
2. If a tray is active and no picture-in-picture window is open, closing the main window destroys the native window. That path releases rendering resources instead of hiding a mapped window with `Mode::Hidden`.
3. Invisible UI animation clocks and image loading or decoding stop while the window is closed.
4. Full mode retains its current page, navigation history, filters, scroll position, and unsaved Settings drafts. Open dialogs, popovers, and menus close.
5. External MPV continues playing in its own window when the main window closes.
6. Embedded MPV waits for MPV pause acknowledgement before destroying the main window. Close revokes prior presentation leases so in-flight commands cannot unpause after close. If pause fails, the window stays visible and reports the error.
7. If a picture-in-picture window is active, closing the main window keeps embedded video playing in the picture-in-picture window.
8. Showing the window from the tray or a second launch restores the previous view without resuming paused embedded playback. An explicit remote or tray play command restores a visible embedded player before starting or resuming playback.

All desktop styling uses `jellypilot-ui` tokens, palettes, and iced `Catalog` styles. See [Design system](design-system.md) for visual rules and component patterns.

## Embedded MPV host and Vulkan rendering

Linux defaults to Embedded MPV Playback using the pinned mpv fork in `clients/desktop/embedded-mpv/source.json`. Older Linux `config.json` files that recorded External migrate once to Embedded. Windows keeps External MPV as its default and supports Embedded MPV as an explicit opt-in through **Settings** or `--embedded`. macOS supports External MPV only. On Linux, `--external` or **Settings** selects External MPV without losing your external executable or arguments.

### Shared Vulkan device, formats, and scene passes

`jellypilot-mpv-host::DeviceContext` creates one Vulkan 1.2 or newer device shared between libmpv (`vo=gpu-next`, `gpu-api=vulkan`) and iced's `iced_wgpu` engine. Creation verifies `hostQueryReset` and `timelineSemaphore` support and retains the exact enabled `VkPhysicalDeviceFeatures2` chain on the heap until `mpv_terminate_destroy` completes.

When supported by the driver, `DeviceContext` enables platform decoder-import extensions on that shared device:

- On Linux, it enables `VK_KHR_external_memory_fd`, `VK_EXT_external_memory_dma_buf`, and `VK_EXT_image_drm_format_modifier` for direct VAAPI hardware decoding.
- On Windows, it enables `VK_KHR_external_memory_win32` and `VK_KHR_external_semaphore_win32`. The Windows baseline (`clients/desktop/embedded-mpv/baseline-windows.conf`) requests `hwdec=d3d11va-copy`. Decoded frames copy through system memory before Vulkan upload, and unsupported codecs or GPUs fall back to software decoding.

Both Linux and Windows select the window presentation format in this exact order: `Rgb10a2Unorm`, then `Bgra8Unorm`, then `Rgba8Unorm`. sRGB swapchain formats are excluded because mpv outputs gamma-encoded SDR pixels and iced uses `web-colors`, so an sRGB attachment would encode colors twice. Startup logs record the selected format and warn on 8-bit fallback, which can increase visible banding. MPV producer images and the private sampled video texture remain 10-bit `Rgb10a2Unorm` on both platforms.

Final composition differs by platform:

- On Linux, iced renders UI and the embedded video widget into a non-sRGB `Rgba16Float` scene attachment (`DeviceContext::render_format`). Keeping video inside iced's draw order keeps clipping, overlays, translucent gamma-domain blending, backdrop blur, and clipped SDR RGBA8 screenshots intact. A final pass writes SDR code values directly for SDR output. For experimental Wayland HDR10 (`Auto`, `On`, or `Off`), that pass maps extended sRGB into BT.2020 PQ with UI white at 203 nits.
- On Windows, iced renders directly in the selected swapchain format (`Rgb10a2Unorm`, `Bgra8Unorm`, or `Rgba8Unorm`) for SDR output.

Experimental Wayland HDR10 requires Linux Wayland, negotiated host ABI v2 or newer, an `Rgb10a2Unorm` surface, and advertised `BT2100_PQ` capability. In `Auto` mode, a connection-local JSON IPC observer watches mpv's decoded `video-params/gamma` (`pq` and `hlg` request HDR10). Changing target color advances a host color epoch and discards frames rendered for the previous epoch until a matching frame is copied.

### Producer pool, host ABI, and queue synchronization

The embedded host allocates three 10-bit producer images. Video reaches the private sampled texture through three ordered command buffers. The sequence runs a tracked `COPY_DST` transition, a raw image copy, and a tracked `RESOURCE` transition. No CPU readback or color conversion occurs in that copy.

Host synchronization selects between two contracts:

- Legacy mode (the default) negotiates ABI v2 (adding target-color callbacks) and falls back to ABI v1 (fixed SDR) for older trusted fork builds.
- Timeline mode (`JELLYPILOT_MPV_HOST_ABI=3`) requires ABI v3 per-slot Vulkan timeline semaphores. Each producer slot owns its own timeline. On cycle `n`, mpv waits on `2n` and signals `2n+1`. The private copy then waits on `2n+1` and signals `2n+2`. Rejected v3 registration fails with an error and never falls back to legacy mode.

`QueueLock` serializes `VkQueue` access between mpv and the iced compositor. It wraps iced queue submissions (through `Engine::new_with_queue_synchronization`), surface configuration, configured-surface drop, final composite submission and presentation (`DeviceContext::submit_and_present`), and unpresented frame discard.

Vulkan swapchain acquisition (`Surface::get_current_texture`) and composite command buffer encoding (`Composite::encode`) stay outside `QueueLock`. Native Vulkan swapchain acquisition synchronizes only on the exclusively owned swapchain, semaphore, and fence. Because it never touches `VkQueue`, blocking WSI waits cannot starve concurrent mpv queue submissions. Device polling and synchronous mpv IPC calls also stay outside `QueueLock`.

Cold-path WSI discovery is cached to prevent Wayland resource leaks:

- `DeviceContext::surface_capabilities` queries `wgpu::Surface::get_capabilities` once on native surface creation and caches the result on `Surface`. This avoids Mesa's four `wl_registry` allocations and twelve Wayland roundtrips per query.
- `jellypilot-mpv-host::IdleInhibit` binds Wayland globals once per display and reuses them to acquire `zwp_idle_inhibitor_v1` during active unpaused playback (or `XScreenSaverSuspend` on X11).

A fatal target acquire, error release, or GPU synchronization error stops that host session without ABI downgrade or automatic External fallback. Relaunching the app recreates the host. Ordinary file-loading errors remain recoverable over JSON IPC without recreating the host.

### Seek preview decoder and Linux software recovery

Desktop embedded seek previews prefer server Trickplay atlases and fall back to independent on-demand decoding through `iced_mpv_preview`. `clients/desktop/crates/jellypilot-iced/src/preview.rs` binds that decoder to a revocable resolved-source capability so hovering the timeline does not change the main player's clock, pause state, or stream. The runner keeps the preview owner alive until after the iced runtime exits so its worker joins outside UI teardown.

On Linux, startup can recover if the initial Embedded window fails Vulkan adapter or surface creation. This applies only outside smoke tests and regression probes, before any compositor initializes. `clients/desktop/crates/jellypilot-iced/src/recovery.rs` replaces the current process in place via `exec` with `--graphics-recovery --renderer software`. Keeping the same PID keeps AppImage wrapper mounts alive. The recovered window runs the normal interface with software rendering so sign-in and browsing remain usable even with a saved Control-Only preference. Saved settings are not modified, and playback stays unavailable unless you explicitly choose External MPV for that launch.

## Shared business SDK and Android boundary

`jellypilot-sdk` orchestrates `jellypilot-core`, `jellypilot-auth`, `jellypilot-media-server`, and `jellypilot-session` so business rules have one owner across desktop and Android.

The SDK enforces five runtime invariants:

- Only one active profile scope exists at a time. Activation, disconnect, sign-out, and close advance the scope epoch and cancel all tokens from the previous epoch.
- Profile activation validates a single-use `ProfileCandidate` before running teardown hooks and switching the active scope.
- Account operations are serialized through an async permit, rejecting concurrent account transitions with `SdkError::OperationInProgress`.
- Scoped requests carry an `OperationToken`. Dropping a caller future does not define business cancellation, and results from an older scope epoch resolve as `SdkError::Stale`.
- Irreversible account cleanup (such as credential deletion) runs on a dedicated SDK-owned thread guarded by `CommittedCleanup`. Closing the caller cannot abandon teardown halfway.

Desktop constructs `Sdk::with_handle` on its existing Tokio executor and bridges `SdkHooks::before_profile_handoff` to the iced update loop through `HandoffChannel`. Android accesses `jellypilot-sdk` through `jellypilot-ffi`, a thin UniFFI conversion layer that generates Kotlin bindings under `clients/android/core-bridge/build/generated/uniffi`.

Android uses Kotlin and Jetpack Compose for UI. Its player module runs a thin JNI bridge to ARM64 `libmpv` hosted on an Android `Surface` inside `AndroidView`. Media3 `SimpleBasePlayer` adapts observed player state into a `MediaSession` so system controls enter the same SDK business path. Video frames and Android `Surface` handles never cross Rust FFI.

Library browse paging uses the synchronous, metadata-only state machine in `jellypilot-core::LibraryBrowseCore`. It accepts `Configure`, `WindowChanged`, `LoadNext`, `Retry`, and token-correlated `PageSettled` inputs and emits ordered `ResetViewport`, `LoadPage`, `CancelLoad`, and `ReleasePages` commands. Sort direction travels to the server on every page query rather than reversing loaded pages locally.

## Library Image cache and raster pipeline

Desktop artwork loading separates shared disk coordination, per-consumer decoding, and per-page UI demand into three layers.

1. Shared disk owner (`ArtworkDiskCache` in `jellypilot-media-server`): application boot creates one `ArtworkDiskCache` and shares it between `artwork_adapter` (library images) and `avatar_adapter` (saved-profile photos). It caches origin-encoded response bytes and MIME types without transcoding or a localhost proxy. Entries are scoped to the media server rather than individual user profiles. Cached image bytes are non-sensitive, while browsing and playback remain permission-checked. Clearing the cache removes disk entries and invalidates disk writes started earlier, without cancelling active UI demand or discarding currently displayed images.
2. Per-consumer `ArtworkAdapter` (`jellypilot-media-server`): `artwork_adapter` and `avatar_adapter` keep independent auth, demand registries, and memory caches. Each adapter bounds its encoded-byte LRU (32 MiB, 256 entries) and decoded RGBA raster LRU (64 MiB, 512 entries). Admission enforces 24 concurrent loads, a 384 MiB active byte reservation budget, and an 8 MiB maximum response size. Decoding and downsampling run on a blocking thread pool into three render size classes (`Card`, `Hero`, and `Backdrop`). The decoder applies EXIF orientation and rejects animated containers. Callers receive ready RGBA pixels and construct `image::Handle::from_rgba` synchronously instead of queueing through iced's single decode worker.
3. Demand-owned UI lifecycle (`jellypilot-core::image_lifecycle` and page `ImageCollection` in `jellypilot-iced`): a root widget observer measures visible markers on each layout pass. Prefetch covers one viewport before and after along the scroll axis. Visible cold images preempt prefetch with live promotion and demotion. Prefetch warms only the adapter's raster LRU without eagerly creating display handles, and demotion drops display handles. Each consumer holds an RAII demand handle. Dropping one consumer leaves shared work active for others, while dropping the last cancels waiting or interruptible network work. Navigation, mode switches, and hidden windows revoke demand cleanly.

Android runs its own HTTP image fetch, origin-byte disk cache, and bitmap decoding in Kotlin. Rust supplies signed image references, server-origin validation, and fallback selection without passing decoded pixels across FFI.

## Control-Only idle resource budgets on Linux

Control-Only exists to minimize idle desktop overhead while keeping Now Playing, remote Playback Target, and tray behavior intact. Releasing `FullUi` and destroying the native window during Background Residency are evaluated against frozen Linux budgets measured through a fixed local protocol.

The protocol runs three valid repetitions per state on the same host and desktop session. Each repetition starts signed in with no active playback, waits five minutes to stabilize, and collects 301 samples at 1 Hz (five minutes) with `cargo xtask monitor --pid <pid> --out <file> --label "<state>"`. Any repetition whose within-run RSS spread `(max - median) / median` exceeds 5 percent is invalid and replaced. Memory metrics use the run median, and rate metrics use the per-second rate. A candidate passes when the mean across three valid repetitions meets every frozen budget:

| Metric | Visible Control-Only window | Zero-window daemon |
| --- | --- | --- |
| RSS | At most 487,713 KiB | At most 334,432 KiB |
| PSS | At most 435,674 KiB | At most 298,748 KiB |
| GPU resident memory | At most 379,274,650 B | At most 36,121,396 B |
| CPU time | At most 1.0 ms per second | At most 1.0 ms per second |
| Context switches | At most 10 per second | At most 5 per second |
| Tray Show to interactive first frame | At most 1 second | Not applicable |

Windows and macOS do not have frozen idle resource budgets yet.

## Design tradeoffs and related documentation

These core architectural tradeoffs shape the codebase:

| Decision | Tradeoff and rationale |
| --- | --- |
| Custom-drawn iced desktop UI | Trades OS widget inheritance and full native accessibility for one cross-platform Rust UI and full visual control |
| Two Cargo workspaces | Adds a second lockfile (`clients/desktop/Cargo.lock`) so Android and shared Rust builds never fetch or build the pinned iced fork |
| Separate Kotlin and Compose Android UI | Accepts two presentation stacks to get native Android lifecycle, Media3, and JNI `Surface` integration instead of porting iced |
| Three-slot Vulkan copy into a private 10-bit texture | Keeps one GPU copy instead of full-chain zero-copy so mpv producer slots stay isolated from iced renderer lifetimes and resize cleanly |
| Linux `Rgba16Float` scene attachment | Adds one full-window presentation pass in SDR mode to keep video inside iced draw order for clipping, backdrop blur, and clean HDR10 transitions |
| Single-process Background Residency | Keeps lightweight Full navigation state in RAM while destroying window GPU resources, avoiding a second daemon process unless budgets fail |

Use these documents for adjacent contracts and procedures:

- [Overview](../README.md) for user-facing features, installation, and runtime prerequisites.
- [Glossary](../GLOSSARY.md) for canonical domain terms.
- [Design system](design-system.md) for desktop tokens, palettes, widgets, and motion rules.
- [Browsing and accounts specification](specs/browsing-and-accounts.md) for login, profiles, library browsing, and personal lists.
- [Playback and engine specification](specs/playback-and-engine.md) for embedded and external playback, queue, subtitles, Intro Skipper, and picture-in-picture.
- [TV mode specification](specs/tv-mode.md) for living-room navigation and input contracts.
- [Android specification](specs/android.md) for mobile design, player lifecycle, and delivery criteria.
- [Building and packaging guide](guides/building-and-packaging.md) for source builds, platform installers, and maintenance commands.
- [Verification and forks guide](guides/verification-and-forks.md) for fork syncing, native regressions, diagnostics, and acceptance checklists.
- [Validation policy](agents/validation.md) for required check tiers and diagnostic routing.
- [Feature map](agents/feature-map.md) for mapping product features to code modules.
- [Workflow guide](agents/workflow.md) for contributor and agent operating procedures.
