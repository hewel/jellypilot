# Build and package JellyPilot

This guide shows you how to build JellyPilot from source and package it for every platform. It also covers manual CI test builds and maintenance tasks.

## Install development prerequisites

Install Rust 1.100.0 through `rustup`. The root `rust-toolchain.toml` selects version 1.100.0 with `rustfmt` and `clippy`.

All maintained build, lint, test, and packaging commands run through native Rust `cargo xtask`. Normal desktop builds and checks do not need Java or Node.js.

Install these platform dependencies before building desktop targets:

- On Linux for the GUI shell, install `build-essential`, `pkg-config`, `libgtk-3-dev`, `libxkbcommon-dev`, `libwayland-dev`, and `wayland-protocols`.
- On Linux for Embedded MPV (optional if you use External MPV), install Meson 1.3 or newer, Ninja, C and C++ compilers, and `python3`. Also install Vulkan headers and loader 1.4.309 or newer, `libplacebo >= 7.387.0`, `libass >= 0.12.2`, and Lua or LuaJIT dev files (`libluajit-5.1-dev` on Ubuntu, `luajit` on Arch). Install FFmpeg dev libraries (`libavcodec >= 60.31.102`, `libavfilter >= 9.12.100`, `libavformat >= 60.16.100`, `libavutil >= 58.29.100`, `libswresample >= 4.12.100`, and `libswscale >= 7.5.100`).
- On Windows for Embedded MPV, install Rust with MSVC. Install the same native build tools, media libraries, and LuaJIT dev files inside MSYS2 UCRT64.

Lua support is mandatory for Embedded MPV builds on both Linux and Windows because the host sets `osc=no`, which requires Lua inside `libmpv`.

## Build and run the desktop app from source

Follow these steps to compile and run the desktop application locally:

1. Clone the repository and enter the checkout directory:

```bash
git clone https://github.com/hewel/jellypilot.git
cd jellypilot
```

2. Optional on Linux and Windows: build and stage the pinned mpv fork for Embedded MPV Playback:

```bash
cargo xtask mpv build
```

This command fetches the revision pinned in `clients/desktop/embedded-mpv/source.json` and stages `target/embedded-mpv/lib/jellypilot/libmpv.so` on Linux (or `libmpv-2.dll` on Windows), `target/embedded-mpv/share/jellypilot/mpv-baseline.conf`, and `target/embedded-mpv/manifest.json`. The build records host compilers and libraries in `manifest.json` rather than producing a portable or bit-reproducible binary.

If your Linux distribution ships an older `libplacebo`, install `libplacebo` 7.387.0 or newer into a private prefix instead of replacing system packages. Pass `PKG_CONFIG_PATH` when building mpv and `LD_LIBRARY_PATH` when running or testing, and keep that prefix on disk:

```bash
LIBPLACEBO_PREFIX=/absolute/path/to/libplacebo-7.387.0/install
PKG_CONFIG_PATH="$LIBPLACEBO_PREFIX/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}" \
	cargo xtask mpv build
LD_LIBRARY_PATH="$LIBPLACEBO_PREFIX/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
	cargo xtask iced run
```

If you need custom Vulkan headers, pass `CFLAGS=-I/absolute/sdk/include` explicitly rather than relying on another build tree.

3. Build the release launcher and diagnostics executables:

```bash
cargo xtask iced build --release
```

Maintained Cargo tasks materialize `target/vendor/iced` automatically from `clients/desktop/iced-source.json`. To fetch committed contents from a clean local iced checkout without modifying it, run `cargo xtask iced prepare --source /absolute/path/to/iced` first.

The release build writes `target/release/jellypilot` and `target/release/jellypilot-diagnostics` (with `.exe` suffixes on Windows).

4. Run the desktop application locally:

```bash
cargo xtask iced run
```

Use these flags and overrides as needed:

- Pass `--release`, `--smoke`, `--embedded`, or `--tv` to `cargo xtask iced run`.
- Run `cargo xtask iced hot` for hot-reload development with the `dev` feature.
- Pass `--external` or `--embedded` directly to `jellypilot` to select a playback backend for one launch.
- Pass `--renderer <auto|dx12|vulkan|metal|open-gl|software>` directly to `jellypilot` to override the interface renderer without saving it. Precedence is `--renderer`, then `ICED_BACKEND` and `WGPU_BACKEND`, then saved settings in `config.json`.
- Set absolute `JELLYPILOT_LIBMPV` and `JELLYPILOT_MPV_BASELINE` paths only for trusted fork builds. Without overrides, a directly launched binary checks beside itself and then `../lib/jellypilot` and `../share/jellypilot`.

### Common xtask commands

Use these commands for day-to-day verification and compilation:

| Task | Command |
| --- | --- |
| Format all maintained Rust packages | `cargo xtask fmt` |
| Check formatting only | `cargo xtask fmt --check` |
| Run formatting, Clippy, and `xtask` tests | `cargo xtask check` |
| Run tests in both Rust workspaces | `cargo xtask test` |
| Check, lint, or test specific crates | `cargo xtask rust <check\|clippy\|test> [crate...]` |
| Prepare pinned iced checkout | `cargo xtask iced prepare [--source <dir>]` |
| Run Linux startup smoke test | `xvfb-run -a cargo xtask iced run --smoke` |

Valid crate selectors for `cargo xtask rust` are `auth`, `core`, `media-server`, `mpv`, `mpv-host`, `session`, `sdk`, `ffi`, `iced`, and `xtask`.

## Package Linux releases

Linux release builds stage a private embedded runtime with `cargo xtask mpv linux-runtime` instead of `cargo xtask mpv build`. That command builds the `libplacebo` commit pinned in `clients/desktop/packaging/linux/libplacebo-source.json` (`v7.387.0`, `libplacebo.so.387`) and compiles pinned mpv against it. It bundles `libplacebo` and required ELF dependencies with `$ORIGIN` lookup, collects provenance and license notices, and writes `manifest.json` (packaged as `share/jellypilot/mpv-manifest.json`). It then verifies library resolution with `LD_LIBRARY_PATH` unset. Host glibc and the Vulkan loader stay external.

Before running `cargo xtask mpv linux-runtime`, install the extra Linux runtime prerequisites: `glslang`, `shaderc`, `lcms2`, `binutils` (`readelf`), `patchelf`, and `dpkg-query` or `pacman` (plus Arch's `licenses` package).

### Build the Debian and Ubuntu package

The `.deb` package targets Ubuntu 26.04 and keeps mpv's distribution FFmpeg, `libass`, and LuaJIT dependencies while bundling private `libplacebo`.

1. Install the Ubuntu build dependencies listed in `.github/workflows/release.yml`, Rust 1.100.0, and `cargo-packager` 0.11.8:

```bash
cargo install cargo-packager --version 0.11.8 --locked
```

2. Stage the private Linux runtime and build the `.deb` package:

```bash
cargo xtask mpv linux-runtime
cargo xtask package desktop --format deb
```

3. Collect the `.deb` artifact from `target/release/bundle/`.

### Build and check the Linux AppImage

Do not reuse a `target/` directory or staged runtime from an Ubuntu 26.04 `.deb` build. Build the AppImage in an isolated Ubuntu 22.04 container so its glibc baseline and bundled FFmpeg libraries stay compatible with older distributions.

1. Build the Ubuntu 22.04 AppImage builder image and export a clean source tree:

```bash
podman build -t localhost/jellypilot-appimage-build:jammy \
	-f clients/desktop/packaging/linux/appimage-build.Containerfile .
WORK_DIR=$(mktemp -d)
git archive HEAD | tar -x -C "$WORK_DIR"
```

2. Stage the runtime, package the AppImage, and verify that `AppRun` has mode `755`:

```bash
podman run --rm --security-opt label=disable \
	-v "$WORK_DIR:/work" -w /work -e APPIMAGE_EXTRACT_AND_RUN=1 \
	localhost/jellypilot-appimage-build:jammy bash -euc '
	cargo xtask mpv linux-runtime
	cargo xtask package desktop --format appimage
	images=(/work/target/release/bundle/*.AppImage)
	test "${#images[@]}" -eq 1
	cd "$(mktemp -d)"
	"${images[0]}" --appimage-extract AppRun
	test "$(stat -c %a squashfs-root/AppRun)" = 755
'
```

`clients/desktop/packaging/Packager.toml` excludes `libvulkan.so*` from the AppImage so the user's Vulkan loader and drivers stay paired on the host.

3. Verify the finished AppImage offline as a regular user against `clients/desktop/packaging/linux/appimage-smoke.Containerfile`. Run both the `embedded` (Mesa Vulkan) and `recovery` (no Vulkan ICD or `/dev/dri`) targets:

```bash
IMAGE=$(realpath "$WORK_DIR"/target/release/bundle/*.AppImage)
for scenario in embedded recovery; do
	podman build --target "$scenario" \
		-t "localhost/jellypilot-appimage-smoke:jammy-$scenario" \
		-f clients/desktop/packaging/linux/appimage-smoke.Containerfile .
	podman run --rm --init --timeout 90 --network none --read-only \
		--user 1000:1000 --cap-drop ALL --security-opt no-new-privileges \
		--security-opt label=disable --tmpfs /tmp:rw,exec,nosuid,nodev,size=2g,mode=1777 \
		-v "$IMAGE:/input/JellyPilot.AppImage:ro" \
		"localhost/jellypilot-appimage-smoke:jammy-$scenario" "$scenario"
done
```

Both scenarios must open the normal main window within 30 seconds without extra launch flags. The `recovery` scenario verifies the software recovery shell. This check verifies startup only, not hardware video playback.

### Build the Arch Linux package

`clients/desktop/packaging/arch/PKGBUILD` builds JellyPilot from source with `options=('!lto' '!strip' '!debug')`. Keeping LTO off avoids GCC fat-LTO conflicts in `aws-lc-sys`, and disabling strip preserves staged runtime hashes.

1. Install the `makedepends` listed in `clients/desktop/packaging/arch/PKGBUILD` along with Rust 1.100.0.
2. Build the package inside `clients/desktop/packaging/arch`:

```bash
cd clients/desktop/packaging/arch
makepkg --noconfirm --cleanbuild
```

The `build()` function runs `cargo xtask mpv linux-runtime` and `cargo xtask iced build --release`.

`clients/desktop/packaging/arch/bin/PKGBUILD` repackages the tagged release `.pkg.tar.zst` archive for the AUR `jellypilot-bin` package. Before publishing an AUR update, populate `sha256sums` in `clients/desktop/packaging/arch/bin/PKGBUILD` from the verified release `SHA256SUMS`.

## Package Windows releases

Windows releases bundle the pinned `libmpv-2.dll`, its MSYS2 UCRT64 runtime DLL closure, `clients/desktop/embedded-mpv/baseline-windows.conf`, and the Visual Studio x64 VC runtime DLLs alongside `jellypilot.exe` and `jellypilot-diagnostics.exe`.

### Build embedded MPV in MSYS2 UCRT64

Build the Windows `libmpv` DLL inside MSYS2 UCRT64 before creating the installer:

1. Open an MSYS2 UCRT64 shell and install the build dependencies:

```bash
pacman -S --needed --noconfirm \
	git \
	mingw-w64-ucrt-x86_64-gcc \
	mingw-w64-ucrt-x86_64-meson \
	mingw-w64-ucrt-x86_64-ninja \
	mingw-w64-ucrt-x86_64-pkgconf \
	mingw-w64-ucrt-x86_64-python \
	mingw-w64-ucrt-x86_64-ffmpeg \
	mingw-w64-ucrt-x86_64-libplacebo \
	mingw-w64-ucrt-x86_64-libass \
	mingw-w64-ucrt-x86_64-luajit \
	mingw-w64-ucrt-x86_64-vulkan-headers \
	mingw-w64-ucrt-x86_64-vulkan-loader
```

2. Build and stage pinned Windows MPV from the repository root inside MSYS2 UCRT64:

```bash
cargo xtask mpv build
```

This step applies `windowsMesonOptions` (`-Dd3d-hwaccel=enabled`) from `clients/desktop/embedded-mpv/source.json` and stages `target/embedded-mpv/lib/jellypilot/libmpv-2.dll` and `clients/desktop/embedded-mpv/baseline-windows.conf` (`hwdec=d3d11va-copy`).

### Build the NSIS installer

Do not call `cargo packager --config clients/desktop/packaging/Packager.toml` directly on Windows. Direct `cargo packager` skips Windows embedded resources and runtime DLL collection and changes working directory into `clients/desktop/packaging/`.

Use the exact UCRT64 `bin` directory from the environment that built MPV. From a native Windows PowerShell with Rust and MSVC on `PATH`, run:

```powershell
cargo xtask package windows --runtime-dir C:\msys64\ucrt64\bin
```

If `cargo-packager` 0.11.8 is not installed, the task installs that exact version under `target/tools` without replacing any global installation. The task verifies the staged MPV revision and artifact hashes, then collects the recursive x64 DLL closure and MSYS2 license notices. It also copies Visual Studio x64 VC runtime DLLs beside the EXE and builds the NSIS installer under `target/release/bundle/`.

### Verify the packaged Windows payload

Before inspecting locally, extract the NSIS installer with 7-Zip so you do not overwrite an existing installation. On a disposable machine or CI runner, you can install silently with `/S /NS /D=<destination>` instead.

Run the verification script in a separate PowerShell process:

```powershell
./clients/desktop/packaging/windows/verify-package.ps1 `
	-Root <extracted-or-installed-dir> `
	-ExpectedExecutable target/release/jellypilot.exe
```

This headless gate checks executable and DLL SHA-256 hashes, `hwdec=d3d11va-copy` in the packaged baseline, and bundled license notices. It runs `jellypilot-diagnostics.exe` without a developer `PATH` (testing real GUI startup error capture), verifies pinned host exports, and runs `mpv_initialize`. It does not verify GPU playback. On a real Windows desktop, select Embedded MPV in **Settings**, then **Playback**, restart, play a video, and confirm `hwdec-current=d3d11va-copy`.

## Package macOS releases

macOS builds ship External MPV only and do not build embedded MPV.

1. Install `cargo-packager` 0.11.8:

```bash
cargo install cargo-packager --version 0.11.8 --locked
```

2. Build the DMG disk image from the repository root:

```bash
cargo xtask package desktop --format dmg
```

3. Collect the `.dmg` file from `target/release/bundle/`.

Before pushing a release tag `v<MAJOR.MINOR.PATCH>`, confirm matching `MAJOR.MINOR.PATCH` versions across `Cargo.toml`, `clients/desktop/Cargo.toml`, `clients/desktop/packaging/Packager.toml`, `clients/desktop/packaging/arch/PKGBUILD`, and `clients/desktop/packaging/arch/bin/PKGBUILD`. Add `.github/release-notes/v<MAJOR.MINOR.PATCH>.md` starting with `## v<MAJOR.MINOR.PATCH>`.

## Build the Android client

Android builds use the root Cargo workspace (`Cargo.toml`) and Gradle under `clients/android/`. They never materialize `target/vendor/iced` or desktop embedded MPV.

Install these prerequisites before building Android:

- A JDK on `PATH` or pointed to by `JAVA_HOME`.
- Android SDK (`ANDROID_HOME` or `ANDROID_SDK_ROOT`) with platform `android-37` and build-tools `36.0.0`.
- Android NDK `28.2.13676358` and CMake.
- The Rust ARM64 Android target (`rustup target add aarch64-linux-android`).

Run the Android workflow through `cargo xtask`:

1. Verify every prerequisite and staged native input:

```bash
cargo xtask android doctor
```

2. Regenerate Kotlin UniFFI bindings and run Gradle lint and host tests:

```bash
cargo xtask android check
```

3. Build the ARM64 Rust FFI library, ARM64 `libmpv.so`, Kotlin bindings, and debug APK:

```bash
cargo xtask android build
```

The debug APK is written to `clients/android/app/build/outputs/apk/debug/app-debug.apk`. You can also run individual stages with `cargo xtask android bindings`, `cargo xtask android rust [--release]`, and `cargo xtask android mpv`.

`cargo xtask android build --release` builds an optimized, unsigned APK by default. To test the same optimizations on a phone with the local debug signing certificate:

```bash
JELLYPILOT_ANDROID_TEST_SIGNING=1 cargo xtask android build --release
adb install -r clients/android/app/build/outputs/apk/release/app-release.apk
```

Use this only for local testing, not distribution. An in-place update requires the same signing certificate and a compatible version code. Keep `clients/android/app/build/outputs/native-debug-symbols/release/native-debug-symbols.zip` and `clients/android/app/build/outputs/mapping/release/mapping.txt` alongside the matching build for crash diagnosis. Neither file is needed on the device.

## Trigger manual test builds in GitHub Actions

Back up your JellyPilot configuration before installing a manual test package. Test packages keep the source package version, application identifier (`top.pigfun.jellypilot`), and configuration directory, so they can replace an installed stable build.

1. Open GitHub Actions in the repository and select **Native Release** (`.github/workflows/release.yml`).
2. Select **Run workflow**, pick your branch, and start the run.
3. Wait for the jobs to complete. Linux packaging requires the self-hosted `jellypilot-lan` runner to be online.
4. Download the archives from the run's **Artifacts** section. Artifacts expire after 14 days and never publish to GitHub Releases.
5. Extract the downloaded ZIP file and then extract the inner `.tar.gz` archive so Unix executable permissions stay intact.

Manual builds produce Windows NSIS, macOS DMG, Linux DEB, Linux AppImage, and standalone diagnostics archives. Arch packages build only on tagged releases. Keep the bundled `build-info.json` and `SHA256SUMS` files with any bug report so the package maps to its exact commit and workflow run.

## Run optional maintenance tasks

### Regenerate OpenAPI clients

API clients under `crates/media-server-api/jellyfin` and `crates/media-server-api/emby` are checked in and never regenerated during ordinary builds. Install Java only when you need to update or regenerate them.

Run `generate` to rebuild a client from its checked-in OpenAPI schema using the SHA-256 verified OpenAPI Generator 7.22.0 JAR:

```bash
cargo xtask api generate jellyfin
cargo xtask api generate emby
```

Run `update` to download the upstream provider schema and regenerate the client transactionally:

```bash
cargo xtask api update jellyfin
cargo xtask api update emby
```

### Use the optional Reicon MCP server

The optional Reicon MCP integration runs pinned `reicon-mcp@1.1.102` through `npx`. Install Node.js and npm only when using that MCP server for icon lookup.

### Install opt-in Git hooks

Repository Git hooks live in `.githooks` and are opt-in. Run:

```bash
cargo xtask hooks install
```

This sets local `core.hooksPath` to `.githooks`. The command refuses to overwrite an unrelated custom `core.hooksPath` or active hook files under `.git/hooks`. The `pre-commit` hook runs `cargo xtask fmt --check` without modifying staged files, and `pre-push` runs `cargo xtask check`.

### Sync promo and design assets

Logo sources, marketing screenshots, fonts, and the asset renderer live in the separate `jellypilot-design` repository. This repository stores the published outputs under `assets/promo/` and `assets/screenshots/`.

1. In your `jellypilot-design` checkout, render the promo assets:

```bash
bun run promo
```

2. Preview the sync against your JellyPilot checkout:

```bash
bun run sync:app -- /absolute/path/to/jellypilot
```

3. Add `--write` to copy the selected exports into JellyPilot:

```bash
bun run sync:app -- /absolute/path/to/jellypilot --write
```

`assets/promo/demo.webm` and `assets/promo/demo-poster.webp` are recorded demos rather than exports from `jellypilot-design`.

## Related documentation

Use these guides and specifications for adjacent topics:

- [Architecture](../architecture.md) for workspace boundaries, Vulkan host design, and crate responsibilities.
- [Verification and forks guide](verification-and-forks.md) for fork syncing, native regressions, diagnostics capture, and acceptance checklists.
- [Validation policy](../agents/validation.md) for required verification tiers.
- [Android specification](../specs/android.md) for Android product scope and release requirements.
- [README](../../README.md) for installation links and end-user usage.
