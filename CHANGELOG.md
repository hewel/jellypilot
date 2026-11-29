# Changelog

All notable changes to JellyPilot are documented in this file.

## [Unreleased]

## [2.2.7] - 2026-11-29

### Fixed
- On Linux, if Vulkan is unavailable at Embedded startup, keep sign-in and browsing available using software rendering. Using External MPV for playback is an explicit choice for one launch; saved preferences do not change. Release packaging now verifies the finished AppImage offline both with and without a Vulkan driver.
- Eliminated Linux Wayland `wl_registry` accumulation during Embedded MPV playback by caching static Vulkan surface capabilities per surface and reusing a single Wayland idle-inhibitor registry connection across playback sessions.
- Fixed Embedded MPV video frame drops when hovering or sweeping across the playback timeline by moving Vulkan swapchain acquisition and composite command encoding outside the shared queue lock, updating `wgpu-hal` to 30.0.1, coalescing rapid uncached seek-preview requests, deduplicating redundant timeline hover motion, and avoiding repeated text fallback and truncation reshaping.

## [2.2.6] - 2026-11-22

### Fixed
- Build the Linux AppImage and its native media dependencies on Ubuntu 22.04 so the launcher no longer requires the newer glibc from the Ubuntu 26.04 Debian package. Gate release on an offline, non-root window startup from the finished AppImage.

## [2.2.5] - 2026-11-22

### Added
- Added the standalone `jellypilot-diagnostics` command for read-only local startup checks without initializing the desktop, GPU, tray, or player; reports exclude credentials and refuse to overwrite existing output files.
- Added opt-in startup reproduction capture with real application stdout/stderr, startup phases, exit codes/signals and bounded timeouts; sanitized reports preserve actionable failures without writing raw logs to disk.
- Added manually triggered Windows, macOS, and Linux test builds in GitHub Actions, with traceable artifacts and checksums, without publishing a release or requiring a tag.
- Added restart-required interface renderer selection in desktop and TV settings, with observed runtime status, command-line recovery overrides, and explicit Embedded MPV compatibility checks.

### Changed
- Migrated both Rust workspaces to Rust 1.100 and pinned local, CI, and release toolchains to 1.100.0; replaced deprecated atomic update calls without weakening warning checks.
- Automatic interface rendering now selects DirectX 12 on Windows; startup captures retain renderer selection metadata outside the bounded log tail and suppress verbose shader debug output by default.
- Replaced Bun/TypeScript build orchestration with native Rust `cargo xtask` commands across desktop, Android, packaging and CI. OpenAPI generation is now explicit and on-demand; ordinary builds need neither Bun nor the Java generator. Git hooks are opt-in through `cargo xtask hooks install`.

### Fixed
- Fixed `AppRun: Permission denied` when launching the Linux AppImage as a non-root user. The release job now checks the launcher mode inside the finished image before upload.
- Fixed a Windows packaging failure when Git received a verbatim drive path while preparing the pinned iced checkout. The `v2.2.4` tag did not produce a public release.
- Fixed Linux runtime license collection for Debian packages whose documentation directories are symlinks, including `libstdc++6`; standard copyright paths are checked while missing notices still fail packaging.
- Fit startup, restored, and App Mode window sizes and minimums to the current monitor's logical dimensions, preventing oversized windows on high-DPI displays such as the 1920×1080 / 150% setup in [#236](https://github.com/hewel/jellypilot/issues/236). This addresses window sizing, not the separately reported graphics initialization failure.

## [2.2.3] - 2026-10-22

### Added
- Added desktop Jellyfin Trickplay seek previews, Linux MPRIS controls, a temporary editable Viewing Queue, secondary text subtitles, and A/B repeat.
- Added profile-scoped Saved Filters, native TV presentation for living-room PCs, and sticky browse/detail navigation.
- Added explicit Library Browser play/resume controls and independent removal Undo for Personal Lists, including local Watch History visibility.

### Fixed
- Fixed Linux Embedded MPV startup failing with `embedded mpv option osc failed: -5` by requiring Lua support and supplying LuaJIT build/runtime dependencies (#234).
- Allowed compatible 8-bit UNORM SDR presentation surfaces on Linux while retaining 10-bit internal video textures and the HDR10 presentation requirement; corrected the SDR target black level to avoid lifted blacks.
- Preserved logical scroll offsets across view rebuilds and refined artwork transitions, player focus, narrow controls, action icons, and missing cast portraits.
- Suppressed global notification toasts during playback and removed progressive video backdrop blur.

### Known limitations
- HDR10 remains experimental; display-chain, real playback and UI appearance acceptance remain human checks. Windows embedded runtime DLLs remain unsigned. Android is not an artifact in this desktop release.

## [2.2.2] - 2026-09-20

### Added
- Added profile-scoped desktop Intro Skipper choices per series, persisted across episodes and restarts, with overrides following the global setting whenever their values match.
- Added real MPV chapter markers and available chapter names to the embedded timeline, alongside fetched intro/credit ranges; seek hover remains free of preview frames and invented metadata.
- Added experimental HDR10 output for Linux Wayland Embedded MPV Playback, with Auto / On / Off selection, decoded PQ/HLG detection, a 203-nit UI reference white, and SDR fallback when unsupported. Broader display-chain compatibility and automatic-transition visual acceptance remain under validation.
- Added Android risk bring-up modules for Compose account/browse queries, a shared Rust SDK/UniFFI bridge, Keystore-backed credentials, and an independent libmpv/Media3 player. Debug builds and nonvisual emulator checks pass, and physical-device manual verification was reported passed by the user; the complete client and detailed device/HDR evidence remain outstanding.
- Added desktop movie and episode Media Specifications with first-source resolution, range, codec and frame rate, default-first audio/subtitle summaries, and bounded read-only track popovers. Missing metadata remains distinct from confirmed empty track lists.
- Added episode-to-parent-series navigation through the series name, preserving browsing history and selecting the originating season when available.
- Added shared, interruptible desktop motion for controls, floating surfaces, navigation, responsive structural changes, overview expansion, theme colors, and user-selected Hero changes, with reduced-motion support and no invisible animation frame loop.

### Changed
- Centralized desktop playback command execution in the controller and bundled initial tracks with the accepted start result, while keeping track-query failures nonfatal to playback.
- Unified desktop Favorite, watched-state, and local Watchlist write coordination: same-item controls share one pending state, server responses must confirm the requested flag, and accepted changes survive navigation without stale reads undoing them.
- Centralized desktop Now Playing seek/volume adjustment state across sliders, wheel input, and repeated keys, preserving release-to-commit, cancellation, and existing feedback behavior.
- Added automatic complete/minimal embedded-player presentation: leaving controls immediately reveals a read-only edge timeline, which hides after three seconds during playback and remains while paused. Visibility switches without animation so drawing and hit targets change together; the central pause indicator is also instantaneous. Information and manual skip prompts remain independent of hidden controls.
- Changed desktop Intro Skipper to Automatic / Manual, migrating legacy Off to Manual. Manual actions last for the current range stay and return after re-entry; automatic attempts remain once per range per playback session, including failures. Android retains its existing contract.
- Separated display-free and desktop Rust workspaces and added Android preparation, native build, and validation entries to the existing task dispatcher. Desktop business-SDK migration and clean-room Android release acceptance remain later gates.
- Aligned complete detail-page media information with the main content lane and added narrow-width stacking and long-value wrapping.
- With an initialized tray, closing either desktop App Mode now destroys its window while retaining the runtime and Full-mode browsing context. Embedded playback pauses before a requested close completes; explicit Play restores the player, while ordinary Show does not resume. External MPV continues, and explicit Quit still shuts down.

### Fixed
- Fixed saved-profile handling for v3 storage, preserving profile metadata and unsupported-provider accounts during supported-account writes, maintaining legacy readability, and preventing session-incarnation reuse after sign-out.
- Prevented outside presses that dismiss embedded playback Information from also activating the underlying video or controls.
- Prevented detail-page audio and subtitle popovers from stretching into a blank full-height panel during dismissal.

### Known limitations
- Linux Wayland HDR10 output remains experimental; broader display-chain compatibility and automatic-transition visual acceptance are not established by this release.
- Windows embedded runtime DLLs remain unsigned and may be blocked by Smart App Control. Windows and macOS continue to default to External MPV Playback.
- Android remains a separate risk bring-up, not a complete client or a release artifact in this desktop version.

## [2.2.1] - 2026-09-14

### Added
- Added opt-in Embedded MPV Playback on Windows, with the pinned libmpv runtime and its dependencies included in the NSIS installer and D3D11VA-copy hardware decoding when supported.
- Added an 8-bit SDR presentation fallback on Windows devices without a compatible 10-bit Vulkan window surface, while retaining 10-bit internal video textures.
- Inhibit idle auto-lock during active, unpaused embedded playback on supported Linux Wayland and X11 desktops.
- Added a native embedded-player information popover with demand-only MPV file, cache, output, video, and audio statistics, explicit unavailable values, and credential-safe filenames; the existing MPV stats shortcut remains independent.

### Changed
- Centralized Playback Session acceptance and lifecycle projections; queued replacements invalidate transient player controls immediately, while background refreshes remain non-busy.
- Unified remote Playback Target resource cleanup so disconnect, profile switching, failures, and quit join outstanding work instead of racing separate teardown paths.
- Reworked all eight Settings sections to the accepted Paper layout, with the same sidebar-and-content layout at every window size and in both App Modes, a reachable Close action, and consistent switches across the app while retaining existing settings and save behavior.
- Synchronized shared embedded playback chrome across normal, fullscreen, and Control-Only views with the accepted Paper design, including floating controls, time-only seek hover, real buffered ranges, and viewport-loaded episode queue thumbnails; the external controller and footer bar are unchanged.

### Fixed
- Reduced embedded-player Information popup stalls caused by repeated monospace font fallback searches for filenames, localized statistics, and the play-method badge.
- Fixed embedded timeline clicks losing their seek submission when the hover tooltip triggers an immediate relayout.
- Prevented click-to-activate video-background presses from toggling playback while preserving first-click player controls and captured menu interactions.
- Prevented stale or detached controller results from adopting playback metadata or completing the embedded player's stop-before-return navigation.
- Preserved the latest Playback Target name during startup and serial re-registration, and rejected obsolete registration results after a reconnect.
- Removed the embedded player's upward queue chevron for movies while retaining it for episode queues.
- Kept Settings content within the available right-pane width instead of clipping trailing controls behind horizontal scrolling.
- Added the Windows executable icon, suppressed auxiliary console windows, and restored tray menu message handling.

### Known limitations
- Windows embedded runtime DLLs are currently unsigned and may be blocked by Smart App Control. Windows still defaults to External MPV Playback; this release does not resolve the signing limitation.

## [2.2.0] - 2026-09-10

### Added
- Added opt-in original-language audio selection: JellyPilot resolves each title's original language from Jellyfin metadata or TMDb (on-disk cached, with a settings API-key field), selects the matching audio track at playback start, and marks the native track in the player audio menu. Detail pages show the original language. Works on Jellyfin and Emby.
- Added per-series and per-item audio/subtitle choice memory stored per server and account, including subtitle-off, with the global subtitle language preference as fallback.
- Added native player log capture under Settings → Diagnostics: subscribe to embedded or external MPV log events, retain a sanitized tail, and export it with the support bundle.
- Added direct VAAPI hardware decoding via DMA-BUF imports on the shared Vulkan device with the published host-enabled mpv pin, plus opt-in decoder regression probes that record actual `hwdec` and audio properties.

### Fixed
- Restored disk caching for embedded playback.
- Updated the pinned mpv fork to fix audio track switching with Dolby Vision content.

### Removed
- Removed the retired isolated GStreamer playback experiment; Embedded and External MPV playback are unaffected.

## [2.1.2] - 2026-09-10

### Added
- Linux packages install the pinned mpv fork and baseline under `/usr/lib/jellypilot` and `/usr/share/jellypilot` so Embedded MPV Playback works from the packaged prefix.
- Debian and AppImage packages are built on Ubuntu 26.04 so the pinned fork can link libplacebo 7.360.

### Changed
- Linux now defaults to Embedded MPV Playback with the pinned mpv fork. Existing Linux settings that still recorded External migrate once; an explicit External choice after that is kept. Windows and macOS stay on External.

### Fixed
- Resolve embedded assets from the executable prefix (`../lib`, `../share`) as well as beside the binary, so `/usr/bin/jellypilot` no longer looks under `/usr/bin/lib`.

## [2.1.1] - 2026-09-09

### Fixed
- Scroll opened playback queues to the current episode, including wrapped titles and queues that finish loading while open, without overriding manual scrolling during playback.
- Switch the embedded fullscreen control between Reicon `maximize` and `minimize` to distinguish entering and leaving fullscreen.
- Matched Home Hero background selection to Details by falling back to the item's Primary image when no Backdrop is available, while preserving series-Backdrop priority for episodes.
- Updated the pinned iced fork to keep scrollbar thumbs at least 32px long where the track permits, enlarge their drag hit area without thickening the thumb, and preserve stable grabbing and full-range scrolling in large libraries.

## [2.1.0] - 2026-09-09

### Added
- Published the prebuilt Arch package to the AUR as `jellypilot-bin`, and updated the source `jellypilot` AUR package to the native iced build.
- Added English, Simplified Chinese, and Follow system interface preferences shared by Login and Settings, with immediate relocalization of screens, retained feedback, and available tray controls without resetting login or playback.
- Added embedded Fluent resources, localized count/duration grammar, and font license notices in Settings.
- Added default-enabled per-season player volume memory, stored locally per server and account, with a Playback setting that pauses saving/restoring without deleting records. Unknown seasons and movies use MPV startup volume; temporary mute carries across continuous episode playback only.
- Added an isolated, reusable `jellypilot-player` crate for GStreamer local-video playback and an iced/wgpu surface, with a standalone demo and private worker/frame/shutdown ownership. Production playback remains External MPV Playback; no GStreamer dependency was added to the application workspace.
- Added explicit HTTP(S)/HLS sources to the isolated player/demo, with a cancellable same-origin authenticated relay, bounded playlist rewriting, network deadlines, buffering/seek-window state, and a credential-safe `--url-env` launch path. Production Jellyfin/Emby playback remains External MPV Playback.
- Added opt-in native maintenance regressions for real-tray locale startup, missing embedded-dependency recovery, and GPU video-copy/window lifecycle, with fresh run-identified reports and separate human color acceptance.
- Added movie/series collection controls to Home and the playback bar: Hero Favorites/Watchlist target the movie or parent series, while the player Favorite follows Now Playing independently. Unknown state remains disabled; mutations retain account and in-flight ownership.
- Added real Jellyfin/Emby cast portraits and credited roles to details, plus localized episode premiere dates and related-series recommendations on episode pages.
- Added account-scoped Watch History for Jellyfin and Emby, merging played and resumable movies/episodes with real totals, paging, timestamps and landscape artwork.

### Changed
- Replaced bundled Inter/Space Grotesk typography with the original Manrope V5 and MiSans variable fonts, including mixed-script fallback and explicit body/heading weights.
- Synchronized the Paper Home Sidebar and Account Popover with a 220px expanded Sidebar, compact flat tools, a 320px account menu, and separately resolved light/dark surfaces.
- Simplified the Account Popover into a quick menu: show the current account once, quiet the address and actions, and move preferences and saved-login removal to a direct Accounts Settings entry.
- Widened the default Full-mode window from 1600×900 to 1760×900 logical pixels without changing its height, minimum size, or Control-Only sizing.
- Reworked Video Home with a fixed 440px foreground, full-width uncropped Backdrop, Logo-first identity, and compact thumbnail selection rail. Preserved real Home rows, independent direct resume, and selection without automatic vertical scrolling; Continue Watching may require scrolling in compact windows.
- Made Library Image loading follow measured visibility, with immediate visible-image admission and one viewport of prefetch before and after scrolling across Home, Browse, Detail, and Personal Lists.
- Moved Library/Search restoration and refresh ownership into the display-free browse model, retaining complete usable results and scroll position while replacement data loads.
- Consolidated Intro Skipper eligibility and prompt lifetime into one display-free policy, preserving Automatic, Manual, and Off modes, exact-start skipping, and one automatic attempt per range.
- Migrated Intro Skipper playback to Jellyfin's native media-segment API, preserving multiple intro/credit ranges and Automatic/Manual/Off behavior without the deprecated plugin endpoint or elevated editor API.
- Replaced checked-in iced patch preparation with the exact published fork revision from the source manifest, preserving unified repository-owned vendor paths and rejecting dirty or non-owned checkout reuse.
- Removed decorative translucent borders from Hero glass controls while preserving their fills, blur, and independent keyboard focus indication.
- Restyled the docked playback bar while retaining direct Stop and existing transport/track controls; its expand action toggles the current player, with Escape and browser-state restoration for existing embedded playback.
- Reworked only the embedded player with full-window video, a translucent nonblurred control bar, centered responsive transport, real landscape artwork and hover/drag time previews. Controls reveal near the bottom region rather than on every pointer movement; Back has its own top-left reveal region. Added repeatable five-second seek and five-point volume keys, F fullscreen, and stop-before-return navigation; external player interfaces remain unchanged.
- Redesigned movie, series and episode details with full-bleed 520px heroes, below-hero metadata/actions, measured two-line overviews, a season dropdown, flat episode rows, cast carousels and smaller similar-title posters. Preserved real playback, collection actions, neighbor navigation and media information.
- Synchronized Library Grid/List and Personal Lists with the Paper layouts: responsive poster/list geometry, keyboard-operable view switching, independent scroll restoration, real ratings/progress and Watchlist/Favorites/History shelves.

### Fixed
- Reserved space below Personal Lists card captions so horizontal scrollbars no longer cover text or intercept clicks on it.
- Added horizontal padding to Personal Lists “View all” buttons so their hover backgrounds frame the label and chevron without crowding the edges.
- Decoupled embedded-player cursor recovery from control reveal, padded the title/chevron queue trigger without including its subtitle, and corrected right-side spacing, reference audio/volume glyphs and the volume/fullscreen separator. Centering no longer compresses narrow button icons; the mute target uses adjacent whitespace without shifting the icon or slider.
- Fixed embedded slider lifecycle for keyboard/wheel adjustments and unchanged-value presses; fullscreen transitions cancel unfinished drag previews without stray release commits. Dismissing a player menu by clicking the picture no longer also toggles playback.
- Matched embedded volume to the four reference glyph states and replaced its hover background with icon-only brightness feedback, retaining the existing click target.
- Kept Hero playback/Details buttons content-sized instead of stretching across the action row, and horizontally centered carousel arrows within their unchanged 40×40 hit areas.
- Added Jellyfin 12.0 compatibility: updated the generated API client, migrated API and playback/subtitle/WebSocket authentication away from disabled legacy forms, and redacted the modern `ApiKey` query parameter in diagnostics. Emby authentication remains unchanged.
- Restored history-specific vertical and horizontal scroll positions when returning to Home, browse results, details, and Personal Lists. Back navigation retains loaded content and query context; new searches and filter changes still start at the top.
- Avoided repeated overview text shaping on detail pages during playback updates, preventing long layout stalls while scrolling.
- Kept account avatars fixed-size, fitted short account menus to their content, and exposed truncated names and addresses through hover and keyboard-focus hints.
- Centered Sidebar control icons and labels, restricted button focus feedback to keyboard use, and prevented trigger tooltips from overlapping open popovers.
- Preserved the Account trigger's keyboard focus return when Settings is refocused with Ctrl/Cmd+, after entering through Manage accounts.
- Isolated shared image demand between pages and Now Playing, cancelled work when its final consumer leaves, and released native image handles outside the visible range without adding another pixel cache.
- Kept Browse poster placeholders at the image's fixed height, preventing repeated image admission and cancellation at prefetch boundaries and the resulting redraw-invalidation loop while scrolling.
- Rejected late browse deliveries across history restoration and model recreation, kept failed refreshes retryable, and tied refresh activity to the captured page/query rather than the lifetime of its first task.
- Sized Browse columns from the actual opened window instead of the requested startup size, preventing clipped posters when the window manager constrains the default window.
- Kept expanded detail copy and wrapped actions below the fixed-height hero; bounded artwork outlines and placeholders prevent infinite cast-shelf layout, and duplicate cast credits retain independent portrait visibility.
- Shared disk-cache coordination between Library Images and account avatars, keeping their authentication and in-memory lifecycles independent while coordinating cache clearing, writes, and eviction.
- Propagated confirmed Favorites changes into browse results immediately and rejected pre-write refresh deliveries, including Favorites-only membership reloads.

## [2.0.0] - 2026-09-02

### Added
- Rebuilt JellyPilot as a native Rust application with iced, including Jellyfin and Emby sign-in, saved profiles, library browsing, search, filters, media details, and favorite/played user-data actions.
- Added External MPV Playback with episode queues, server-hosted subtitles, preferred subtitle languages, automatic next-episode playback, and Jellyfin Intro Skipper support.
- Added Jellyfin cast-target discovery and Jellyfin/Emby remote transport control across the player bar, Control-Only window, and system tray.
- Added a disk-cached artwork pipeline, light and dark themes, Control-Only mode, and native Windows, macOS, and Linux packaging.

### Changed
- Consolidated the application into a display-free Rust workspace with a custom iced presentation layer, OS-keychain authentication, and resilient media-server sessions.
- Raised the minimum supported Rust version to 1.98 and added the native Arch release artifact that the forthcoming `jellypilot-bin` AUR package will consume.

### Fixed
- Loaded server-hosted external subtitle tracks into MPV and applied the selected default subtitle.
- Hardened artwork loading, WebSocket reconnection, MPV lifecycle handling, and playback progress synchronization.

### Breaking Changes
- Removed the Tauri/Solid.js webview frontend and its embedded web playback and local FFmpeg/HLS pipeline.
- An external MPV executable is required for all playback; `PATH` is the default discovery mechanism, and a custom executable path can be selected in Settings.
- Existing Tauri settings and saved service profiles are not migrated; connections and preferences must be configured again.

## [1.4.2] - 2026-07-23

### Added
- Emby media server support: login, library browsing, playback, and progress reporting through a provider-neutral session facade.
- Collapsible sidebar with persisted preference and compositor-animated FLIP transitions.
- Virtualized large browse grids with prefetched paging and persisted filter state.
- Redesigned item detail pages for desktop with back navigation and scroll restore.
- Disk-cached artwork scoped to the active service connection.
- Saved service profile switching.
- AUR package (`jellypilot`) for Arch Linux source-built installation.

### Changed
- Completed full Panda CSS styling cutover across all application surfaces, replacing vanilla-extract and utility bridges.
- Replaced floating controls with a persistent sidebar.
- Migrated data flows to solid-query with structured Effect Exit boundaries.
- Upgraded to TypeScript 7.

### Fixed
- Cleared closed MPV IPC connections to prevent stale socket references.
- Decoupled artwork loading from data fetches to avoid layout churn.
- Stabilized browse card layout and corrected virtual grid row height estimates.
- Redirected stale browse routes on server change and avoided reload churn.
- Kept tall service dialog content reachable and fixed Settings modal nesting.
- Fixed Windows CI race condition in release workflow (`bun install --ignore-scripts`).

### Maintenance
- Added rsdoctor build diagnostics.
- Added isolated native WebDriver E2E harness and Tauri parity evidence workflow.
- Consolidated agent documentation and Effect rules into docs/agents/.

## [1.4.1] - 2026-06-21

### Added
- Media info hover-cards for detailed movie and series views.
- Playback stream selection and episodes-first series detail page hierarchy.
- Manual MPV skip prompt for the Intro Skipper integration.

### Changed
- Redesigned the application frontend with sticky segment group navbars, horizontal header layouts, and modern layout spacing.
- Migrated navigation and layout architecture to TanStack Router file-based nested routing.
- Adopted vanilla-extract for design tokens and component-specific styling.
- Migrated playback controls to a clean header drawer and consolidated search filters and sort controls using Ark UI Menu and Toggle.

### Fixed
- Aligned browse filter-error mock to resolve backend error code mismatches.
- Fixed aspect ratios for library home cards to match active category rows.
- Resolved type boundaries and error handling for operations console, quick connect, and password command failures using Effect.

### Maintenance
- Migrated from Biome to Oxc linting/formatting and updated Tailwind to Rsbuild plugin integration.
- Migrated library data workflows to structured, typed Effect Exit results.
- Configured local release note reader workflow to replace git-cliff.
- Updated default episode switching keyboard shortcuts to `Shift+>` and `Shift+<` and moved shortcuts display to the right panel.

[Unreleased]: https://github.com/hewel/jellypilot/compare/v2.2.7...HEAD
[2.2.7]: https://github.com/hewel/jellypilot/compare/v2.2.6...v2.2.7
[2.2.6]: https://github.com/hewel/jellypilot/compare/v2.2.5...v2.2.6
[2.2.5]: https://github.com/hewel/jellypilot/compare/v2.2.3...v2.2.5
[2.2.3]: https://github.com/hewel/jellypilot/compare/v2.2.2...v2.2.3
[2.2.2]: https://github.com/hewel/jellypilot/compare/v2.2.1...v2.2.2
[2.2.1]: https://github.com/hewel/jellypilot/compare/v2.2.0...v2.2.1
[2.2.0]: https://github.com/hewel/jellypilot/compare/v2.1.2...v2.2.0
[2.1.2]: https://github.com/hewel/jellypilot/compare/v2.1.1...v2.1.2
[2.1.1]: https://github.com/hewel/jellypilot/compare/v2.1.0...v2.1.1
[2.1.0]: https://github.com/hewel/jellypilot/compare/v2.0.0...v2.1.0
[2.0.0]: https://github.com/hewel/jellypilot/compare/v1.4.2...v2.0.0
[1.4.2]: https://github.com/hewel/jellypilot/compare/v1.4.1...v1.4.2
[1.4.1]: https://github.com/hewel/jellypilot/compare/v1.4.0...v1.4.1
