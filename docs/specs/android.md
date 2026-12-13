# Android client specification

The Android client is an independent native Kotlin and Jetpack Compose application for phones and tablets. It shares JellyPilot's repository and Rust business SDK with desktop without depending on iced, desktop windows, or desktop playback assets. For domain terms, see the [Glossary](../../GLOSSARY.md). For shared architecture, accounts, and playback rules, see [Architecture](../architecture.md), [Browsing and accounts](browsing-and-accounts.md), and the [Playback and engine specification](playback-and-engine.md).

## Module layout and toolchain

The Android build contains three Gradle modules under `clients/android/` backed by two shared Rust crates in the root Cargo workspace. The root workspace excludes `clients/desktop` so Android builds never require `target/vendor/iced` or desktop MPV staging.

| Module | Responsibility |
| --- | --- |
| `clients/android/app` | Compose screens, navigation, ViewModels, MediaSession wiring, Coil artwork, shared `assets/ui/` fonts and icons, and Android lifecycle integration. |
| `clients/android/core-bridge` | Kotlin SDK wrapper (`CoreBridge.kt`), generated UniFFI bindings, `libjellypilot_ffi.so`, and Keystore-backed credential storage (`KeystoreCredentialStore.kt`). |
| `clients/android/player-mpv` | Thin JNI bindings (`MpvJni.kt`, CMake `jellypilot_player`), `libmpv` host (`MpvPlayerHost.kt`), `SurfaceView` wrapper (`MpvSurfaceView.kt`), Media3 `SimpleBasePlayer` adapter (`MpvMedia3Player.kt`), and subtitle timing session (`SubtitleTiming.kt`). |
| `crates/jellypilot-sdk` | Shared account, browse, collection, playback, and remote business orchestration consumed directly by desktop and through FFI by Android. |
| `crates/jellypilot-ffi` | UniFFI conversion layer, async operations, typed errors, and object lifetime management. |

### Pinned toolchain and packaging requirements

Dependency versions are authoritative in `clients/android/gradle/libs.versions.toml`, `clients/android/app/build.gradle.kts`, `clients/android/gradle/wrapper/gradle-wrapper.properties`, `clients/android/mpv/mpv-deps.json`, and `Cargo.lock`:

| Component | Pinned value |
| --- | --- |
| Android `minSdk` | 26 |
| Android `compileSdk` and `targetSdk` | 37 |
| Android NDK | `28.2.13676358` |
| CMake (`player-mpv`) | `3.22.1` |
| Java and JVM target | Java 17 |
| Gradle | `9.7.1` |
| Android Gradle Plugin (AGP) | `9.4.0` |
| Kotlin and Compose compiler | `2.4.0` |
| Jetpack Compose BOM | `2026.09.00` |
| Haze (`dev.chrisbanes.haze:haze` and `haze-blur`) | `2.2.0` |
| AndroidX Media3 (`common` and `session`) | `1.11.1` |
| Coil (`coil-compose` and `coil-network-okhttp`) | `3.6.2` |
| UniFFI | `0.32.1` (Cargo spec `0.32.0`) |
| JNA (`jna` AAR) | `5.19.1` |
| Target ABI | `arm64-v8a` only |
| Native library packaging | Uncompressed (`useLegacyPackaging = false`), 16 KB ELF load-segment alignment and ZIP alignment. Debug APKs retain symbols; Release APKs ship stripped libraries with a separate symbol archive. |

Release builds shrink code and resources while retaining the name-based UniFFI/JNA and MPV JNI entry points. A locally test-signed Release APK is not a distribution build. See the [Android build instructions](../guides/building-and-packaging.md#build-the-android-client) for installation and symbol files.

The native `libmpv` pipeline (`clients/android/mpv/mpv-deps.json`) builds the pinned `mpv` fork as a shared library with Vulkan-first `gpu-next` and GLES fallback. Lua and curl are disabled. The Android patch restricts forced directory demuxing, enables bounded picture sampling, and keeps subtitle margins on screen when zoomed. Transitive native pins are `ffmpeg 9.0`, `libplacebo 7.387.0`, `glslang 16.6.0`, `libass 0.17.5`, `dav1d 1.5.4`, and `mbedtls 3.6.7`. Text shaping and XML pins are `freetype2 2.14.3`, `fontconfig 2.18.2`, `fribidi 1.0.16`, `harfbuzz 14.3.1`, `libunibreak 1.3`, and `libxml2 2.15.3`.

## Shared SDK and Kotlin ownership

Desktop and Android share one implementation of business rules in `jellypilot-sdk`. Kotlin ViewModels retain presentation state only and do not reimplement account handoff, paging admission, track precedence, or reporting cadence.

| Responsibility | Owner |
| --- | --- |
| Login, profile transitions, provider compatibility, and authenticated server queries | `jellypilot-sdk` and domain crates |
| `BrowseSession` paging admission, superseded HTTP cancellation, stale-result rejection, and confirmed user-data reconciliation | `jellypilot-sdk` (Android supplies viewport demand and renders bounded sparse snapshots) |
| `item_actions` per-item admission for Favorite, Played, and Watchlist writes | `jellypilot-sdk` (server flags update only after server acceptance) |
| Playback planning, track preference resolution, reporting cadence, Intro Skipper policy, and remote command translation | `jellypilot-sdk` and domain crates |
| `libmpv` instance, JNI event handling, Android `Surface` attachment, and foreground eligibility | `clients/android/player-mpv` and `clients/android/app` |
| Media3 `SimpleBasePlayer` and `MediaSession` system media integration | `clients/android/player-mpv` and `clients/android/app` |
| Protected credential storage and app-private directories | Kotlin host adapter (Android Keystore keys and encrypted private files outside backup storage) |
| Android theme, navigation, and gesture preferences | Kotlin platform storage (one authoritative copy per setting) |
| Shared business preferences and local recovery rules | Rust SDK with platform-provided storage roots |
| Image references, authentication rules, and fallback order | Rust SDK |
| Image download, original-response disk cache, decoding, and memory cache | Android Coil module (no parallel Rust image cache and no RGBA pixels across FFI) |

The FFI boundary enforces these invariants:

- Operations expose structured requests, snapshots, and typed errors. `Disconnect` and `Sign Out` remain separate operations.
- The SDK and Tokio runtime live at application process scope rather than per Compose recomposition. Closing an Android `BrowseSession` calls `shutdown()` before releasing its UniFFI handle.
- Playback plans bind to the originating Profile Scope and operation generation. Secret-bearing media URLs stay out of ordinary UI state, logs, and persistent recovery files.
- Platform callbacks never block the Android UI thread on Rust or network calls.
- No video frames, raw cover rasters, or desktop viewport geometry cross FFI.

## Product scope and explicit non-goals

The first release implements JellyPilot's applicable media-client capabilities for Android phones and tablets:

- Two-step full-screen server connection and login. Public probing preserves ports and reverse-proxy paths without sending saved credentials or altering the active profile. Restricted public info (HTTP 401 or 403) offers manual server-type selection. Supports Jellyfin Quick Connect, Jellyfin Password Login, and Emby Password Login. Passwords remain optional and memory-only and clear on address edit, flow exit, or activation. `Back` cancels in-flight requests.
- Multi-profile management with validated Profile Switch, scoped connection checks separate from account identity, and Disconnect. Saved profiles expose one confirmed Sign Out action each with separate opt-in Watchlist deletion.
- Four-destination phone shell (**Home**, **Personal Lists**, **Library**, and **Account**) with a Search entry, and a docked navigation rail on wide tablets.
- Video Home (Featured Item, Continue Watching, Next Up, and latest shelves) plus retained Library and Search filters and scroll with temporary preferences. Movie, Series, and Episode Detail include preplay track selection sheets.
- Personal Lists with device-local Watchlist, server Favorites (count stays unknown until the server answers), local Watch History hiding (never modifies Played or server resume), and 8-second batch Undo.
- Direct Playback, per-season volume memory, Media3 system controls, audio focus and headset disconnection pause, sanitized diagnostics export, and image cache clearing.
- Dark, light, and system themes, English and Simplified Chinese UI languages, reduced motion, Local Playback Recovery Point, and the Android Remote Controller.

These items are explicit non-goals for the Android client:

- Android TV and remote-focus television layouts.
- Fold-posture Split View or Tabletop hinge behavior. Ordinary phone and tablet window-size adaptation remains required on foldables.
- Background audio playback, picture-in-picture, and remote playback while the app is invisible or the device is locked.
- Desktop App Modes, Control-Only Mode, system tray, close-to-tray, external MPV processes, and the desktop iced compositor.
- Arbitrary `mpv.conf`, Lua scripts, user shaders, user-supplied player arguments, and editable playback hotkeys.
- Provider Transcode, a second playback engine, offline media downloads, Watchlist cloud sync, Saved Filters, public SDK publication, and store release as first-release gates.

## Phone navigation and browsing

On Android 17 (API 37) and later, JellyPilot requests `ACCESS_LOCAL_NETWORK` when connecting to local or private-network media servers. If you deny access, **Open settings** takes you to the app's permissions. Grant access and return to retry the connection automatically.

Below 600 dp of available width, **Home**, **Personal Lists**, **Library**, and **Account** share a floating bottom bar. The page scrolls behind it, but the last item can scroll fully above it. Batch actions, **Undo**, and notices clear the bar and the system navigation area. Search, Detail, Account subpages, login, the Remote Controller, and playback do not show this bar. Wider layouts use the navigation rail.

On hardware-accelerated Android 12 and later, scrolling content softens across the full width from just above the bar to the bottom of the window. The matte capsule adds its own blur without distorting artwork at its edges. Home and Detail artwork softens toward the bottom, leaving titles, actions and ordinary cards sharp. Older devices, software rendering, **Reduce motion**, predictive Back previews and Android 16 or later with high-contrast text enabled use an opaque bar and contrast gradients without either navigation blur layer or artwork blur. Both appearances keep the same labels, selected state and touch targets. See the [mobile design rules](../design-system.md#android-phone-surfaces).

On phones and tablets, Home landscape shelves, Library switching and sorting, Detail tracks, seasons and watch menus, and Account sign-out confirmation open as frameless bottom sheets. The live page and floating bar or rail dim behind a full-width progressive blur. The header and controls stay centered at up to 520 dp wide. The same platform, accessibility, motion and Back-preview fallbacks apply: a gradient to a solid canvas replaces blur without changing the controls. Back, Close or a tap outside dismisses the sheet without navigating or activating the page underneath.

- **Home** pairs the Featured Item with its playback action and Watchlist control. Continue Watching cards show available episode and remaining-time information. Missing artwork falls back to the title or a media icon.
- **Detail** distinguishes media facts from the selectable audio and subtitle rows. The play action refers to the actual movie or resolved episode. **Play on another device** opens the Remote Controller without issuing a command. Reading the complete synopsis, changing seasons, and marking an item watched do not start playback.
- **Library** keeps the selected library, order, watched filter, and Favorites filter visible. **Search** covers movies, series, and episodes. Editing the query removes the old results immediately, including while waiting to start the replacement search.
- **Personal Lists** distinguishes saved Watchlist entries from server Favorites. The removal notice describes the confirmed collection and item or count, even after switching tabs. After a partial Undo, retry applies only to still-missing items. A failed initial **Watch History** request can be retried in place.
- **Account** groups the current profile, connection status, saved connections, settings, and Remote Controller. Disconnect retains credentials. Sign Out requires confirmation and leaves local Watchlist deletion unchecked by default.

## Player engine, foreground lifecycle, and Media3

Android playback uses Kotlin, a thin JNI wrapper, and an application-managed `libmpv` instance. Compose hosts the video output through `AndroidView` and `SurfaceView`. `TextureView` is rejected. The engine is fixed to `libmpv` with Direct Play only. JellyPilot never switches engines or requests Provider Transcode if a sample fails.

Playback starts through `NativePlayback.startMedia` inside the coordinator's serialized SDK-admitted operation. That module performs paused media loading, external subtitle source-to-track resolution, acknowledged volume and track configuration, a `beforeResume` business checkpoint, and physical resume. Startup succeeds only after resume is acknowledged. Failure or cancellation waits for confirmed stop or full disposal before releasing SDK admission.

### Foreground-only unlocked playback

Foreground eligibility means the application UI is visible and the device is unlocked. A visible split-screen window remains eligible without input focus. Audio focus loss and headset disconnection are honored separately.

| Event | Required outcome |
| --- | --- |
| User starts media locally or via an eligible remote command | Resolve within active Profile Scope, open the player screen, and tag commands and observations with the session generation. |
| User explicitly leaves the player screen | End the Playback Session, attempt the stop report, release resources, and clear that session's Local Playback Recovery Point. |
| App becomes invisible or device locks | Acknowledge pause, retain the session while its owner survives, and keep the Local Playback Recovery Point. Do not treat this as an explicit stop. |
| App becomes visible and unlocked again | Remain paused until an explicit eligible play action. Never auto-resume on visibility return. |
| `Surface` detaches or recreates on rotation or resize | Wait for safe native handoff before detach and rebind without ending playback, duplicating the session, or resetting position. |
| Playback ends naturally | End the item, clear its recovery point, and run natural-end next-episode rules only while foreground-eligible. Keep the same player window, orientation and video surface during automatic and manual episode changes. Return to browsing when there is no successor, preparation fails or the user exits. |
| Profile Switch succeeds | Complete old playback and remote teardown before activating the candidate and clear recovery for the ended playback. |
| Candidate login fails or cancels before handoff | Keep the existing active profile and Playback Session unchanged. |
| Android reclaims the process | The live session no longer exists. Never claim final stop reporting succeeded or automatically resurrect the session on reopen. |

Player instance lifetime and `Surface` ownership stay separate. Composable disposal or transient `Surface` loss does not destroy `libmpv`, and retaining the instance never permits background audio or background remote starts. Remote command admission rechecks foreground eligibility at execution time. Commands arriving while ineligible are never queued for replay after returning, though stop and cleanup commands remain permitted.

### Media3 `SimpleBasePlayer` and `MediaSession`

`MpvMedia3Player` extends Media3 `SimpleBasePlayer` over `PlayerHost` and exposes a unique `MediaSession` per player owner for system media controls and hardware media keys.

- Media3 reflects actual observed `PlayerSnapshot` facts. Buffering, desired play state, actual playing state, seek completion, natural end, errors, and tracks remain distinct rather than collapsing into one boolean.
- Every MediaSession command translates into a `PlayerIntent` routed through the same SDK admission and foreground eligibility checks as local and remote controls.
- Unconfirmed play and seek intents are discarded on admission loss, generation replacement, and terminal states so stale commands cannot replay later.
- Media3 owns no independent queue or reporting loop. Exposing `MediaSession` does not adopt `MediaSessionService` or allow background playback.

## Local playback recovery point

A Local Playback Recovery Point is a device-local, Profile-Scope-owned record of the item reference and last observed playback position for interrupted Android playback. It persists while the process is alive so correctness does not depend on receiving a process-death callback. Persisted recovery records contain no access tokens or authenticated playback URLs.

- **Restore Local Playback** is an explicit user action that resumes from the local position. If the old session no longer exists, JellyPilot validates the active profile, prepares playback again, and starts a new Playback Session.
- **Continue Watching** and ordinary server-resume actions continue to use server progress. JellyPilot never merges local and server positions or picks the larger timestamp automatically.
- Temporary backgrounding, device locking, and process reclamation preserve the recovery point. Explicit player exit, natural completion, and a successful Profile Switch ending that playback clear it. Sign Out clears that profile's recovery point regardless of whether the user deletes its Watchlist.
- If authentication or item resolution fails during restore, JellyPilot reports a real error and never reuses stale credentials or stored media URLs.

## Remote controller contract

The Android **Remote Controller** controls one server-authorized Playback Target on the current media server. It is distinct from Android's local foreground Playback Target receiver and never redirects ordinary local **Play** actions.

- Entry points are **Remote control** under **Account** and **Play on another device** on any playable movie or resolved episode Detail screen. Both open the same independent, back-navigable single-column screen (centered on tablets, with 48 dp minimum button and slider targets) showing the current server and selected target.
- Discovery queries each provider's generated Sessions API with `ControllableByUserId` fixed to the authenticated user and excludes the local device identity. Target identity combines session ID and device ID. Selection accepts only targets from the current server-authorized response. Jellyfin `IsActive` and Emby session fields follow their native provider contracts without inventing a shared online flag.
- Opening from Detail retains the resolved item ID and start position while the user selects a target. Selecting a target never sends `PlayNow`. The user must explicitly press **Play on this device**. A series without a resolved playable episode cannot be sent as an arbitrary first episode.
- Sending `PlayNow` never prepares local playback, opens a local video surface, or submits local playback reports. Provider item IDs preserve their native formats (Jellyfin UUIDs and Emby numeric IDs).
- The first version exposes text metadata and playback state without a media-image reference. Unknown pause state never invents a play or pause button, and unknown position or volume renders as an em dash. Independent capabilities (`Stop`, seek on seekable targets with valid duration, and `SetVolume` within 0 to 100) enable only when advertised by the target.
- Sliders preview locally during drag and dispatch one serialized command on release. Accepted HTTP responses show command-sent or updating status, while authoritative playback state comes solely from refreshed snapshots.
- The SDK binds the controller to the active Profile Scope epoch, a unique process-wide controller generation, target identity, and the target's Now Playing identity. Changing targets or Now Playing identity retires the previous generation. Buttons capture rendered generation and sliders lock identity at drag start so late releases never retarget a different item.
- Write admission is rechecked after target refresh and before command dispatch so account handoffs or pending credential cleanup block writes.
- Polling runs only while the controller screen is visible and the device is unlocked, with at most one refresh in flight plus a post-command refresh. Closing, backgrounding, locking, or switching profiles cancels waiting work. Missing targets or failed refreshes disable stale controls until retry succeeds.
- First-version scope covers one selected target on the current server. It excludes pairing services, cross-server discovery, direct phone-to-PC sockets, TV key emulation, and server-independent remote services.

## Android player, gestures, brightness shader, subtitle timing, and intro skipper

### Orientation, immersive bars, and controls

Phones and tablets share one player. The current window determines layout, not which actions are available. Horizontal gutters increase from 16 to 24 dp and landscape panels widen from 340 to 380 dp at 960 dp of window width. Short or narrow windows and large text reflow the controls.

- Entering playback requests `ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE` to allow either horizontal orientation. Leaving restores the Activity's prior orientation policy. Rotation and window-size changes update Compose layout without restarting the Activity or interrupting playback. The player remains adaptive when Android ignores orientation requests in multi-window mode or on large screens.
- Status and navigation bars hide during playback and while track-selection dialogs are open. Edge swipes reveal transient system bars, and exiting playback restores browsing bars.
- Full controls put **Back** and **Settings** at the top. The centered transport uses 56 dp seek-back and seek-forward targets around a 72 dp play or pause target. The bottom region puts title, episode, queue, audio and subtitles above the timeline. Elapsed and remaining times flank the rail, moving below it when space is limited. The thumb remains centered on the rail throughout its travel. Icon-only actions keep accessible names and at least 48 dp touch targets.
- **Lock player** hides controls and disables picture gestures without changing playback or pause. A tap reveals only the closed lock for 2 seconds. Hold it for 0.6 seconds to unlock; releasing early, moving outside the target or losing focus cancels the hold. Screen readers can unlock directly. System Back still exits playback. The lock survives continuous episode changes and clears when leaving the player.
- The player extends under camera cutouts. Position video, controls, gesture feedback and landscape panels relative to the full window without adding cutout padding on either side. Keep the design gutters and the 24 dp gesture-start margin. Restore the browsing window policy on exit.
- Full controls darken the top and bottom edges. A 12 dp frosted blur follows the visible 64 dp play/pause disc and 48 dp seek, Skip and Undo discs. The rest of the picture stays sharp. **Reduce motion** disables disc blur. An open landscape panel replaces disc blur with progressive blur toward its edge. **Subtitle size** and **Subtitle timing** keep separate subtitle tracks sharp for live preview. Closing the panel removes the edge blur even while paused. Compose controls always remain sharp.
- Minimal view renders only clean video with no progress line or pause badge. Starting paused or pausing reveals Full controls, which the user can dismiss while staying paused. Controls auto-hide after 3 seconds of active playback. Slider drags, keyboard focus and touch exploration keep them visible. Opening a panel hides the controls until the panel closes.
- Landscape panels use a frameless, progressively shaded right edge. Short lists center vertically. The header and Close remain visible while rows scroll. Previous and Next stay above the episode list; the current episode is highlighted. **Settings** houses volume, speed, picture and gestures, session skip and video details. Back returns one level and restores row focus. Close returns to the original player control. Portrait and square windows use a bottom sheet with the same actions and navigation.

### Picture zoom

**Picture zoom** under **Picture and gestures** preserves the video’s display aspect ratio. **Original aspect** shows the entire frame. **Smart zoom** (default) fits the visible picture inside the screen, so a different aspect ratio can still leave bars on one axis. **Fill screen** covers the screen and can crop picture edges or burned-in subtitles.

Smart zoom and Fill screen periodically sample a small unzoomed video frame in memory, before player overlays. Stable paired bars across different frames allow zooming in; dark scenes alone do not. Newly visible picture or detected text in a bar reduces the crop without waiting for another consensus. Sampling can miss brief or faint burned-in text; use Original aspect to guarantee the full frame. Separate subtitle tracks stay within the visible output. Without a usable sample, the modes fit or cover the full frame instead.

A pinch overrides the preset for this video. Selecting any mode clears manual zoom. Continuous playback keeps the preset and starts checking the picture as soon as the first frame becomes available. For the same series and display aspect, the first clear frame with matching paired bars can confirm the previous episode’s framing. A different picture must establish its own crop. Leaving the player clears the hint and restores Smart zoom.

### Picture gestures

The device-local **Player gestures** switch defaults to on and includes a scrollable help page under Picture and gestures. Gesture recognition reserves system insets and at least 24 dp at each edge. Visible controls and overlays own their hit regions. A second pointer cancels single-finger recognition immediately; only two touches inside the gesture area can begin zooming. When touch exploration is active, custom gestures disable and Full controls stay visible. Passive feedback indicators use a 130 ms opacity fade (disabled by **Reduced motion**), sit behind actionable controls, and reserve the bottom 64 dp subtitle lane.

| Gesture | Behavior |
| --- | --- |
| Single tap | Toggles Full and Minimal control visibility without altering playback state. |
| Two-finger pinch | Zoom from 1× to 4× relative to the fitted frame on phones and tablets. Cancellation restores the previous framing. |
| Left or right double tap | Seeks backward or forward 10 seconds. A dark arc on the active side shows the actual cumulative seconds at a fixed position, including when the seek reaches a boundary. |
| Horizontal drag | Captures start position and intended play state, pauses the native clock and automatic marker skips, and commits one seek on release. A borderless ruler shows the target, signed offset and starting point in 5-second divisions. |
| Downward cancel during horizontal drag | Latches cancellation, freezes the readout at its last position with the captured start time and cancel label, and restores the origin on release. |
| Left-side vertical drag | Adjusts picture brightness between 20 and 100 percent. The readout follows the left scale. |
| Right-side vertical drag | Adjusts player volume on the right scale. Zero shows the mute icon and 0%. |
| Center press-and-hold | Shows 2× at the top and restores the captured base rate on release, pause, interruption, or media replacement. |

The first horizontal drag explains release to seek and swipe down to cancel. The readout tracks the finger horizontally and locks its vertical offset at gesture lock. It sits 36 dp above the touch point when space fits, otherwise below touch, or at top center. Explicit pause, focus or background loss, and media replacement revoke a pending seek transaction's permission to resume. Token and generation checks reject stale releases.

### Video backdrop and picture brightness

The application-owned `picture-dim.glsl` shader multiplies video RGB from 20 to 100 percent after color management and before subtitle composition (`blend-subtitles=no`). `panel-blur.glsl` softens the live display surface, including letterbox margins, behind landscape panels or inside visible control discs. Clean Minimal playback stays sharp with the shader off. Separate subtitles keep their normal positions and colors. The player draws them before the blur for discs and ordinary panels and after it for subtitle adjustment previews. Burned-in subtitles are part of the picture in every mode.

- Brightness defaults to 100 percent and never modifies Android system or window brightness, Compose controls, or rendered subtitles.
- Picture brightness and playback speed persist across continuous episode replacement and reset to defaults when exiting the player.
- This shader is a relative signal multiplier and does not claim calibrated display luminance or HDR accuracy.

### Subtitle size and timing

The playback **Subtitles** panel keeps **Subtitle size** and **Subtitle timing** side by side below the scrolling tracks. Both disable when subtitles are off. Preplay track sheets do not expose these controls.

**Subtitle size** adjusts supported text subtitles live from 50% to 200% in 10-point steps. Use the slider, minus and plus buttons, or **Restore default** for 100%. Bitmap subtitles cannot be resized here. The confirmed size survives Back, track changes and continuous episode playback. Exiting the player restores 100%. Resizing never seeks, changes pause state or adjusts timing.

**Subtitle timing** uses a separate scale:

- Adjusts `sub-delay` from minus 10.0 seconds to plus 10.0 seconds in 0.1-second steps, with hold-to-repeat and reset. Positive values delay subtitles.
- Displays only the offset confirmed by reading `sub-delay` back from `libmpv`. Pending writes disable controls, and failed writes retain the last confirmed value with retry.
- Adjustment capability is determined by applying and reading back `sub-delay` on an active subtitle track rather than inspecting format names. No burned-in subtitle detector is claimed. UI states distinguish `NO_TRACKS`, `SUBTITLES_OFF`, `UNSUPPORTED`, and `AVAILABLE`.
- Offsets persist per track ID across subtitle Off and track switches within one media load. Every new media load or explicit stop resets the offset to `0.0`.
- Context tuples `(generation, trackId, revision)` reject stale or concurrent replies, even across track A to B to A round trips. Rotation and nested `Back` retain the confirmed offset. Timing adjustments never seek or alter play state.

### Android intro skipper

Android retains a three-state global Intro Skipper preference (**Automatic**, **Manual**, and **Off**) and does not import desktop's persisted per-series overrides. The in-player skip toggle changes only the current session.

- Automatic skip shows the skipped time range and a compact **Undo** action for 8 seconds without forcing Full controls open. It appears at the bottom right during clean playback and clears visible controls. Accessibility, focus and open panels extend the timeout. Activating **Undo** seeks back to the pre-skip position and switches that session to **Manual**.
- Explicitly seeking into an intro or credit marker suppresses automatic skipping for that marker until playback leaves it.
- Credit Skip seeks past the credit range and leaves next-episode advancement to natural EOF while foreground-eligible.

## Tablet layout and predictive Back

### Tablet two-pane detail

The left rail and floating capsule use the same filled active and outline inactive icons. On phones and tablets, signed-in Home and Detail extend the Hero behind the status bar. The same progressive artwork blur and light-mode poster tint carry into the first Home section or Detail watch status and synopsis. At 600 dp of Home content width, gutters widen to 24 dp, the Hero minimum height increases from 440 to 460 dp, and shelf column counts adapt to width and font scale.

On tablet Series Detail, tapping an episode updates the static Hero without autoplaying. Use **Play** to start playback. In two panes, the episode list takes 42% of the width and the preview takes 58%. Both single-column and split layouts include the synopsis, cast and related titles when available.

Detail activates its two-pane layout only when `contentWidth - 48 dp >= 960 dp * max(fontScale, 1.0)`. Narrower windows or enlarged text fall back to a single column. Selected episode ID and all three pane scroll anchors survive layout transitions. Restored selections beyond the loaded episode page are validated against the current series and season before playback or item actions enable.

### Predictive Back

Detail screens support Android predictive Back gestures when returning to their retained source (Library, Search, Personal Lists, or a related Detail).

- Preview and active compositions share one keyed rendering entry so saveable scroll state uses identical keys in both layers.
- Previewing never changes routes, triggers source reloads, enables hidden source actions, or allows collection Undo timers to expire.
- Canceling leaves the Detail screen mounted. Committing checks live navigation, player, and login state synchronously before popping only the route where the gesture began.
- Profile changes and route replacements retire active gestures. **Reduced motion** disables the visual page transform while keeping identical cancel and commit semantics.

## Output acceptance and delivery gates

For metadata-confirmed Dolby Vision Profile 5 media, validated HDR-capable Android targets must deliver correct HDR output (native Dolby Vision signaling is not required). Other supported devices must deliver correct SDR tone mapping. Opening a file or reporting a decoder name is not proof of color accuracy. Unsupported combinations report explicit playback errors.

| Gate | Scope | Current status |
| --- | --- | --- |
| Gate 1 (Risk bring-up) | Compose-to-Rust login and query error propagation plus independent `libmpv` playback, `Surface` recreation, and Profile 5 HDR and SDR evidence. | Implemented and verified in host and translated emulator instrumentation, plus an uncatalogued physical-device pass. Detailed device-recorded Profile 5 HDR and SDR evidence remains pending. |
| Gate 2 (Shared vertical path) | Real-server account, browse, detail, playback, reporting, and resume flow shared by desktop and Android through `jellypilot-sdk`. | Implemented and verified in protocol fixtures and shared tests. Real-server physical-device acceptance remains pending. |
| Gate 3 (Product completeness) | Full phone and tablet UI, gestures, subtitle timing, output brightness shader, Media3 `MediaSession`, Remote Controller, Local Playback Recovery Point, and predictive Back. | Implemented and verified in host, Compose, and translated emulator suites. Physical phone and tablet human visual, audio, HDR, and process-loss acceptance remains pending. |
| Gate 4 (Controlled delivery) | Clean-room Android-only build, reproducible native pins and bindings, signed install and upgrade, release symbol and license bundling, 16 KB-page device runtime verification, and recorded device output matrix. | Open. Clean-room Android-only isolation, controlled signing, 16 KB-page hardware runtime, and human output matrix acceptance remain pending. |

For Android build commands and verification checklists, see the [Building and packaging guide](../guides/building-and-packaging.md) and the [Verification and forks guide](../guides/verification-and-forks.md).
