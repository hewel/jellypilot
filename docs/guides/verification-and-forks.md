# Verify JellyPilot and maintain pinned forks

This guide covers pinned fork maintenance, Linux native regression probes, resource monitoring, and manual color comparisons. It also covers startup diagnostics, Android testing, and human acceptance checklists.

## Maintain pinned forks and roll back

One locked combination consists of the JellyPilot commit and working tree, `Cargo.lock`, `clients/desktop/Cargo.lock`, `clients/desktop/iced-source.json`, and `clients/desktop/embedded-mpv/source.json`. Linux release runtimes also pin `clients/desktop/packaging/linux/libplacebo-source.json`. Keep `target/embedded-mpv/manifest.json` and its binary and baseline hashes with each build. These files are the single authority for versions.

### Sync a pinned fork

Follow this sequence to sync upstream changes into the pinned forks and verify the result:

1. Create a disposable sync branch in each affected fork. Follow the [iced maintenance guide](https://github.com/hewel/iced/blob/main/FORK_MAINTENANCE.md) and [mpv maintenance guide](https://github.com/hewel/mpv/blob/iced-player/DOCS/fork-maintenance.md).
2. Review the upstream commit range and actual ABI changes. Do not bump the host ABI version when the ABI contract does not change.
3. Publish the candidate commits through the owner workflow, then update the JellyPilot source manifests together as one candidate combination.
4. Before building in an existing workspace, watch for stale Cargo fingerprints after a `target/vendor/iced` symlink change. Clean or isolate old `iced_widget` fingerprints rather than assuming matching source files mean the compiled binary uses the updated fork.
5. In a fresh JellyPilot checkout, run cold preparation without `--source` to fetch the exact published commit. Confirm `iced`, `iced_runtime`, `iced_renderer`, `iced_wgpu`, and `iced_mpv_preview` resolve under `target/vendor/iced`:

```bash
cargo xtask iced prepare
```

6. Build pinned mpv and retain its generated `target/embedded-mpv/manifest.json` plus any explicit `PKG_CONFIG_PATH` or `CFLAGS` inputs:

```bash
cargo xtask mpv build
```

7. Run the applicable project checks from the [Validation policy](../agents/validation.md).
8. Run the joint native regression probes for ABI v3 and legacy compatibility:

```bash
cargo xtask iced regress all --host-abi 3 \
	--file /absolute/path/to/real-moving-clip.mp4
cargo xtask iced regress gpu --host-abi legacy \
	--file /absolute/path/to/real-moving-clip.mp4 \
	--out target/native-regression-legacy
```

9. Complete the manual three-way color comparison before accepting the sync. An automated lifecycle pass alone does not prove color accuracy, HDR presentation, hardware decoding, or Dolby Vision handling.

To test an uncommitted local mpv fork candidate before publishing, set explicit absolute `JELLYPILOT_LIBMPV` and `JELLYPILOT_MPV_BASELINE` overrides. Record the candidate HEAD, dirty patch, and actual library hash.

### Roll back a fork sync

Before changing any pin, preserve the pre-sync JellyPilot revision, source manifests, both lockfiles, baseline file, native build manifest, and binary hashes. Never mix an older `libmpv` binary with newer host bindings.

1. Keep your candidate checkout and local edits untouched.
2. Open a separate checkout at the last accepted JellyPilot revision.
3. Prepare its pinned iced commit with `cargo xtask iced prepare`.
4. Rebuild its pinned mpv with `cargo xtask mpv build` using the recorded dependency inputs, or restore the verified archived artifacts.
5. If embedded prerequisites are unavailable on the machine, start JellyPilot with `jellypilot --external`.
6. Rerun the applicable validation checks and joint native regressions before treating embedded recovery as complete.

## Run Linux native regressions

The sole maintained joint-probe command is `cargo xtask iced regress`:

```bash
cargo xtask iced regress <tray|external|gpu|all> \
	[--file <media>] \
	[--out <report-dir>] \
	[--hwdec <no|vaapi|vaapi-copy>] \
	[--host-abi <legacy|3>] \
	[--duration-secs <N>]
```

Normal `run`, `hot`, and `smoke` commands do not enable these probes.

### Prerequisites and audio routing

Before running `cargo xtask iced regress`, confirm these Linux prerequisites:

- `dbus-run-session` and the desktop launcher build dependencies are installed.
- `xvfb-run` is installed for the `external` recovery scenario.
- Pinned `libmpv` and `mpv-baseline.conf` are staged via `cargo xtask mpv build`, and an installed non-C locale is available.
- The current native display has a presentation-capable Vulkan adapter. `tray` and `gpu` use your real Wayland socket or X11 `DISPLAY` and never substitute Xvfb or software drivers.
- Wayland sessions expose `zwp_idle_inhibit_manager_v1` and X11 sessions support `XScreenSaverSuspend` for GPU idle-inhibitor checks.
- `ffprobe` is installed and you pass a real, seekable, moving local media clip via `--file` for `gpu` and `all`. Missing media fails before preparation, build, or startup.

The runner isolates app configuration and IPC in temporary directories while keeping `PIPEWIRE_RUNTIME_DIR`, `PULSE_RUNTIME_PATH`, `PIPEWIRE_REMOTE`, and `PULSE_SERVER`. For strict audio backend acceptance, supply an audio-bearing clip and a full trusted baseline copy. Set one explicit backend such as `ao=pipewire`, with no trailing fallback comma. A mismatched `current-ao` then fails the GPU probe. Negotiated channel counts in the report do not replace human listening on physical speakers.

### Scenarios and options

Each scenario verifies a distinct native boundary:

| Scenario | What it verifies | What it does not establish |
| --- | --- | --- |
| `tray` | Creates the real GTK tray under a non-C locale before embedded host creation and renders through the live compositor | Playback, hardware decoding, or color accuracy |
| `external` | Confirms missing embedded assets fail explicitly, then launches and exits External mode cleanly without `libmpv`, baseline, or Vulkan drivers | Embedded playback or external video rendering |
| `gpu` | Rejects a missing local file and recovers on the same host, decodes real video, checks paused clock, seek, layout resize, auxiliary window video transfer, Linux idle inhibitor bind and release, last-window close and reopen, and clean stop | Color accuracy, production picture-in-picture controls, window-manager placement, or a specific decoder without inspecting `decoderSamples` |
| `all` | Runs `tray`, `external`, and `gpu` in one invocation | Visual or human audio acceptance |

Use `--host-abi` and `--hwdec` to select synchronization and decoding modes:

- `--host-abi legacy` (default) requires negotiated ABI v1 or v2. `--host-abi 3` requires ABI v3 timeline handoff and fails on any downgrade.
- `--hwdec <no|vaapi|vaapi-copy>` applies to `gpu` and `all` only. Inspect `decoderSamples` (`hwdec-current`, requested `hwdec`, input and output formats, dropped frames, `current-ao`, `audio-params`, and `audio-out-params`) plus interop logs to distinguish direct VAAPI from CPU copy-back. For verbose mpv diagnostics, pass a full trusted baseline copy with `log-file` and `msg-level` and keep its hash rather than using a nested include wrapper.

### Run a sustained GPU probe

Pass `--duration-secs N` only with `gpu` (never `tray`, `external`, or `all`). Supply it once as ASCII decimal digits from 1 to 3600:

```bash
cargo xtask iced regress gpu --host-abi 3 \
	--file /absolute/path/to/real-moving-clip.mp4 \
	--duration-secs 300 \
	--out target/native-regression-sustained
```

Sustained mode repeats the full GPU lifecycle on the same host with `min(N, 30)` seconds of active-playback dwell per cycle. `N` is a minimum elapsed time from probe creation, so the probe finishes its current cycle at or after `N` seconds before tearing down. Choose a clip longer than `min(duration / 2, 10)` seconds plus the dwell time plus a 2-second reopen margin.

Deadlines exclude preparation and compilation:

- Short probe (default): 120-second native watchdog, 180-second child timeout, 20-second idle-inhibitor driver budget.
- Sustained probe: `N + 120`-second native watchdog, `N + 180`-second child timeout, 90-second per-cycle idle driver budget. Active playback gets its dwell plus 20 seconds, and other phases get 20 seconds. Waiting for `file-loaded` gets 20 seconds with 2-second IPC socket timeouts.

### Inspect regression reports and WSI counter bounds

By default, reports write to `target/native-regression/`: `report.json` aggregates only the requested scenarios, while `tray.json`, `external.json`, and `gpu.json` hold individual results. Copy reports elsewhere before the next run if you need to keep them.

Always verify both the command exit status and a matching fresh `runId` across `report.json` and each scenario file. Unselected JSON files in the directory can remain from earlier runs. Every scenario status is `pass`, `fail`, or `unavailable`.

Native reports record run identity and lockfile state: `processId`, `hostsCreated`, `hostsDropped`, `hostIdentity`, requested and actual host ABI, and both `Cargo.lock` hashes. Sustained fields include `requestedDurationSeconds` and `sustained` (`requestedSeconds`, `elapsedSeconds`, and `completedCycles`). WSI and progress fields include `surfacesCreated`, `capabilityQueries`, `surfaceConfigurations`, `hdrReconfigurations`, `waylandRegistryInits`, `waylandDisplay`, `phase`, `cycle`, `phaseHistory`, `presentations`, `copiedFrames`, `lastPresentElapsedSeconds`, and `decoderSamples`.

Phase codes map to GPU probe stages:

| Code | Stage |
| --- | --- |
| `0` | Load media |
| `8` | Settle paused frame |
| `1` | Paused hold |
| `2` | Paused seek |
| `3` | Paused video-region resize |
| `4` | Active playback dwell |
| `10` | Transfer to auxiliary video surface |
| `11` | Return video to main surface |
| `12` | Close auxiliary surface |
| `5` | Last-window close and reopen |
| `6` | Advancing reopened playback |
| `7` | Stop and idle |
| `9` | Probe complete |

Passing embedded scenarios enforce these cold-path WSI and Wayland counter bounds:

- Surface and configuration counts are non-vacuous.
- `capabilityQueries <= 1 + surfacesCreated`.
- `waylandRegistryInits <= 1` (`0` for `tray` and X11, `1` for Wayland `gpu`).
- In each cycle's unchanged-surface GPU spans (phase `1` to `10` and phase `6` to `7`), `capabilityQueries` must grow by `0`. Unexplained `surfaceConfigurations` growth must be `0`, with `hdrReconfigurations` bounded to at most `2` per span.

### Run the desktop startup smoke gate

For routine startup verification on Linux, run the native smoke gate:

```bash
xvfb-run -a cargo xtask iced run --smoke
```

If Xvfb lacks a Vulkan presentation adapter, keep that default failure visible. After `cargo xtask iced build`, you can run a separate software-startup probe (which does not satisfy the default smoke or GPU gates):

```bash
xvfb-run -a env WAYLAND_DISPLAY= WINIT_UNIX_BACKEND=x11 \
	cargo run --manifest-path clients/desktop/Cargo.toml --package jellypilot-launcher -- \
	--smoke-test --external --renderer software
```

See the [Validation policy](../agents/validation.md) for full check tiers and app logging details.

## Monitor Linux resource usage

`cargo xtask monitor` is a separate read-only observer that samples `/proc` and GPU memory without changing the target process. Attach it to a running JellyPilot PID or the `processId` emitted by a sustained GPU probe:

```bash
cargo xtask monitor --pid <pid> \
	--out target/resources/sustained.ndjson \
	--samples 301 \
	--interval-ms 1000 \
	--label "sustained-gpu-abi3"
```

Default options take 301 samples at 1000 ms intervals (five minutes). Correlate NDJSON timestamps with the probe's `runId`, PID, and `phaseHistory` transitions, and retain raw samples and unavailable metrics separately from pass status. For Control-Only idle budget runs, follow the three-repetition protocol and frozen Linux budgets in [Architecture](../architecture.md). Neither a sustained lifecycle pass nor resource trends alone prove absence of leaks, color fidelity, or decoder acceptance.

## Perform the manual three-way color comparison

Color comparison is a human protocol. `cargo xtask iced regress` never writes `target/native-regression/color-comparison.json`, captures reference images, changes display settings, or updates references.

Before starting a fork sync, retain the old accepted native `mpv` executable and its baseline file. If either is missing, record the affected comparison as `unavailable` instead of equivalent.

1. Obtain the native `mpv` executables built from the old accepted fork revision and the candidate fork revision. Do not substitute an unidentified system `mpv`. Record source revisions and binary hashes.
2. Prepare real authorized local fixtures for **SDR**, **HDR10**, and **Dolby Vision Profile 5**. Record each file's hash and `ffprobe` stream metadata (codec, dimensions, pixel format, color primaries, transfer, matrix, range, and HDR or Dolby Vision side data). HDR10 requires actual PQ, BT.2020, and HDR metadata evidence. Dolby Vision Profile 5 requires a DOVI configuration record reporting `dv_profile=5` (do not substitute synthetic clips, plain 10-bit HEVC, or other DV profiles). Mark missing fixtures `unavailable`.
3. Launch both native `mpv` builds with `--no-config --include=<absolute-baseline-path>` using the exact hash-recorded baseline, and launch candidate embedded JellyPilot with that same baseline. Record embedded host backend differences without silently changing color, tone-mapping, scaling, or hardware-decoding options.
4. Compare three columns: old accepted native `mpv`, candidate native `mpv`, and candidate embedded JellyPilot. Match the exact timestamp, physical video dimensions (not logical window size), monitor, compositor session, HDR state, scaling, and baseline hash across all three.
5. Pause at the agreed timestamp, wait for the decoded frame, and remove overlays equally. Compare the same picture region for hue, skin tones, neutral grays, shadow detail, highlights, clipping, saturation, and gradients.
6. Record observed results, compared column pairs, verdict (`pass`, `fail`, or `unavailable`), reviewer, timestamp, and artifact hashes in `target/native-regression/color-comparison.json`. Retain old records rather than overwriting them during a sync.

## Capture local startup diagnostics

`jellypilot-diagnostics` is a standalone console executable built beside `jellypilot` (`target/release/jellypilot-diagnostics` from source, next to `jellypilot.exe` on Windows, `/Applications/JellyPilot.app/Contents/MacOS/jellypilot-diagnostics` on macOS). For an AppImage, extract it first and run the helper from the extracted tree so relative runtime checks stay valid:

```bash
./jellypilot-*.AppImage --appimage-extract
./squashfs-root/usr/bin/jellypilot-diagnostics --output jellypilot-diagnostics.txt
```

### Run read-only prerequisite checks

Default mode does not initialize iced, the tray, a GPU, the keyring, networking, or MPV:

```bash
jellypilot-diagnostics
jellypilot-diagnostics --output jellypilot-diagnostics.txt
jellypilot-diagnostics --config /path/to/config.json --output backup-check.txt
```

It checks `config.json` readability and parsing, selected playback backend, local session indicators, and player or runtime file availability. Reports omit raw config contents, account details, environment values, and raw logs. `--output` always creates a new file and refuses to overwrite an existing file.

### Capture a failing startup

Before running startup capture, quit every running JellyPilot instance using **Quit** because closing a window may leave the tray process running. Startup capture launches the real application with its normal configuration, so `--config` cannot be combined with `--capture-startup`. Capture may open windows, migrate settings, read the keyring, and auto-login. Review the generated report before sharing because third-party output may contain secrets not caught by automatic redaction.

Run capture on Linux or macOS:

```bash
jellypilot-diagnostics --capture-startup --output startup-report.txt
jellypilot-diagnostics --capture-startup --timeout-secs 60 \
	--output startup-external.txt -- --external
```

Run capture on Windows PowerShell:

```powershell
.\jellypilot-diagnostics.exe --capture-startup `
	--output "$env:TEMP\jellypilot-dx12.txt" -- --external --renderer dx12
```

Use `--app /path/to/jellypilot` when invoking a standalone diagnostics binary from another directory. Arguments after `--` forward literally without a shell.

Capture behavior follows strict limits:

- Timeout defaults to 30 seconds and accepts 1 to 300 seconds. At timeout, the helper terminates only its own spawned application process and does not treat timeout as proof of a hang or successful startup.
- `JELLYPILOT_LOG=info,jellypilot_iced=debug,wgpu_hal=info,naga=warn,iced_winit=warn` and `RUST_BACKTRACE=1` are added only when unset.
- Existing-instance handoffs are reported as inconclusive rather than successful startup.
- Configured, requested, and observed renderer metadata are stored separately from the bounded log tail.

Exit codes for `jellypilot-diagnostics`:

| Code | Meaning |
| --- | --- |
| `0` | No blocking local findings in report mode, or captured child exited `0` (not a readiness guarantee) |
| `1` | Local findings, failed or inconclusive capture, timeout, or incomplete capture |
| `2` | Command-line error or output file creation error |

For playback logs after the application starts normally, open **Settings**, then **Diagnostics**, enable **Capture player logs**, reproduce the issue, and export the support log.

## Run Android automated tests and device instrumentation

Android testing splits at the Rust SDK, Compose host UI, and ARM64 JNI player boundaries so host tests are never mistaken for physical device acceptance.

### Run host checks and shared SDK tests

Run these host commands before testing on a device:

1. Check prerequisites, regenerate Kotlin UniFFI bindings, and run Android lint and Robolectric host tests:

```bash
cargo xtask android doctor
cargo xtask android check
cargo xtask android build
```

2. When modifying shared business contracts, run the shared Rust SDK suite and repository checks from the [Validation policy](../agents/validation.md):

```bash
cargo xtask rust test sdk
```

Robolectric host tests cover selection, failure handling, undo, and track controls without loading the ARM64 player. They do not verify visual fidelity, native rendering, TalkBack output, or physical device timing. Shared SDK tests exercise real HTTP and storage fixtures for direct playback, progress reporting, retryable failures, profile admission, and cancellation. They also cover interruption recovery, hidden history pagination, and collection undo.

### Run ARM64 device instrumentation

Connect an ARM64 Android device or an emulator with working ARM64 translation, then run the instrumentation suite:

```bash
ANDROID_SERIAL=<device> clients/android/gradlew -p clients/android :app:connectedDebugAndroidTest --no-daemon
```

For startup, theme, and navigation changes, run `AppStartupTest` directly:

```bash
ANDROID_SERIAL=<device> clients/android/gradlew -p clients/android :app:connectedDebugAndroidTest --no-daemon \
	-Pandroid.testInstrumentationRunnerArguments.class=io.github.hewel.jellypilot.AppStartupTest
```

Instrumentation suites cover these real boundaries using synthetic media generated by host FFmpeg:

| Area | Instrumentation test classes |
| --- | --- |
| Startup, themes, layouts, and predictive Back | `AppStartupTest`, `DetailPredictiveBackTest`, `TabletLayoutTest`, `TabletDetailInteractionTest` |
| Auth, browsing, personal lists, connection health, and remote targets | `LoginFlowTest`, `SignInInteractionTest`, `AccountInteractionTest`, `LibraryControlsInteractionTest`, `SeasonSelectionTest`, `PersonalListRetentionTest`, `AccountConnectionHealthTest`, `BrowserContinuationTest`, `RemoteTargetLifecycleTest` |
| Player lifecycle, controls, gestures, subtitles, picture settings, and Media3 | `PlayerOrientationTest`, `PlayerTimelineInteractionTest`, `PlayerPanelInteractionTest`, `PlayerChromeInteractionTest`, `PlayerGestureMachineTest`, `PlayerGestureInputTest`, `SeekFeedbackLayoutTest`, `GesturePlaybackBoundaryTest`, `SubtitleTimingInteractionTest`, `SubtitleTimingBoundaryTest`, `SubtitleTimingPlayerTest`, `PictureSettingsBoundaryTest`, `PreparedPlaybackBoundaryTest`, `MediaSessionStateTest` |

An emulator pass tests JNI, descriptor, `Surface`, and Keystore lifetimes. It does not prove hardware decoding, physical audio output, HDR rendering, or 16 KB page-size runtime compatibility.

## Complete human acceptance checklists

All visual and audio output acceptance is performed by humans, never by automated agents. Record `pass`, `fail`, or `unavailable` explicitly for each item.

### Desktop acceptance checklist

Verify these desktop behaviors manually on your target display and desktop session:

1. Verify Background Residency in both Full and Control-Only modes. Close the main window and confirm one tray icon and remote Playback Target stay active. Restore through Tray **Show** and a second launch without spawning a duplicate runtime. In Full mode, verify page, navigation history, filters, scroll position, and unsaved Settings drafts survive while menus and dialogs close.
2. Test main-window close during embedded playback, while already paused, and while a play command is in flight. Confirm embedded playback pauses before the window closes, stays paused after Tray **Show**, and ignores late unpause work. Verify explicit remote or tray play restores a visible player window, while non-play commands and reconnects do not. Confirm picture-in-picture continues on main-window close, External MPV continues in its own window, **Quit** ends everything, and closing without a tray exits cleanly.
3. On Linux and Windows Embedded MPV, confirm expected hardware decoding (`hwdec-current=d3d11va-copy` on Windows, direct VAAPI on supported Linux GPUs). Inspect 10-bit SDR output or 8-bit fallback banding, Trickplay and decoded seek previews, dual subtitles, A and B repeat, audio output, and Intro Skipper behavior.
4. On Linux Wayland with an HDR-capable display chain, test experimental HDR10 **Auto**, **On**, and **Off** modes. Inspect physical display HDR state, highlights, neutral colors, translucent controls, backdrop blur, paused mode switches, and last-window close and reopen.
5. In TV mode, verify full-screen navigation with arrow keys, Enter, Esc, and Backspace. Check card action menus (hold Enter, Menu key, or Shift+F10), on-screen keyboard and native IME entry, and **Return to desktop**.

### Android physical-device acceptance checklist

Before testing, record the APK SHA-256, device model and Android version, server type and version, and media stream metadata. Use a test account whose Favorites and Played flags you can safely modify.

1. Connect to Jellyfin and Emby with every supported login method, non-default ports, reverse-proxy base paths, and optional empty passwords. Verify remembered accounts, temporary login, reconnect, account switching, disconnect, and sign-out with optional local Watchlist deletion. Test Back during pending login and confirm failed logins leave active playback intact.
2. Inspect Home, Personal Lists, Library, and Search in light, dark, and system themes plus English and Simplified Chinese. Check phone, tablet, and large-text layouts with keyboard focus and TalkBack. Verify predictive Back cancel and commit on filtered routes, rapid season changes, and tablet two-pane resizing without unintended autoplay. Check personal lists deeper than 50 entries and connection-probe retry on **My** without interrupting playback.
3. Remove single and multiple Watchlist and Favorites items, undo within the feedback window, and test a failed server write. Hide and undo a History entry while confirming server progress and Played flags stay unchanged. Confirm unavailable saved items remain removable.
4. Play movies and episodes from detail pages. Verify server resume, play from beginning, preplay and in-player audio and subtitle switching, external subtitles, seeking, episode navigation, natural-end advance, and server progress reporting.
5. Test Intro Skipper **Automatic**, **Manual**, and **Off** with a supported server. Confirm Automatic-skip Undo switches the session to Manual and TalkBack focus keeps transient actions visible.
6. Test backgrounding, screen lock, rotation, split-screen, audio-focus loss, and headset unplugging. Confirm returning stays paused, phone playback locks horizontal orientation, system bars hide over open panels, and exit restores prior orientation. Test all player gestures: double-tap seek, horizontal drag with downward cancel, vertical brightness and volume, center 2x hold, and disabling gestures. Verify **Subtitle timing** offsets across 0.1-second steps, 10-second limits, reset, track switches, and rotation, plus launcher icon masks and themed icons.
7. Trigger OS process reclamation during playback, reopen the app, and restore the local recovery point as a new session separately from server Continue Watching. Send remote start and control commands while visible, backgrounded, locked, and switching accounts. Confirm stale commands never run late.
8. Play representative SDR, HDR10, and metadata-confirmed Dolby Vision Profile 5 clips and inspect real color, audio output, and styled subtitles. Lower picture brightness from 100 percent to 20 percent and confirm only video dims. Subtitles, controls, and system brightness must stay unchanged, and new sessions must reset to 100 percent. Verify cache clear and diagnostics export.

Activity recreation does not prove process-loss recovery, successful decoding does not prove accurate color, and a debug APK does not prove signed release upgrades.

## Related documentation

Use these guides and specifications for adjacent topics:

- [Architecture](../architecture.md) for Vulkan host synchronization, workspace layout, and Linux Control-Only idle resource budgets.
- [Building and packaging guide](building-and-packaging.md) for source builds, platform packaging, and Windows installer checks.
- [Validation policy](../agents/validation.md) for verification tiers and diagnostic log routing.
- [Playback and engine specification](../specs/playback-and-engine.md) for playback, seek preview, picture-in-picture, and MPRIS contracts.
- [Android specification](../specs/android.md) for Android product scope and controlled release criteria.
- [TV mode specification](../specs/tv-mode.md) for living-room navigation and input rules.
