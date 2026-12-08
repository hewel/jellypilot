# Agent instructions

JellyPilot is a cross-platform Jellyfin and Emby client built in safe Rust with a pinned iced fork, paired with a native Kotlin and Compose Android client. Linux defaults to Embedded MPV Playback using a pinned host-enabled mpv fork. Windows supports Embedded MPV Playback as an opt-in backend and defaults to External MPV Playback. macOS uses External MPV Playback. There is no WebView, Electron, or Tauri layer.

## Separate implementation and review roles

Two roles define work boundaries in this repository.

- A `scoped-implementer` edits only the requested scope, inspects its own diff, and runs the required checks. Independent approval belongs to a reviewer.
- A `reviewer` finds bugs and explains why code can fail. A reviewer never edits files or writes fixes.

## Understand the repository layout

The codebase is split into two Cargo workspaces and one Android Gradle project so shared and Android builds never pull the pinned desktop iced fork.

| Area | Path | Responsibility |
|---|---|---|
| Shared workspace | `Cargo.toml` | Display-free Rust crates (`jellypilot-core`, `jellypilot-auth`, `jellypilot-media-server`, `jellypilot-mpv`, `jellypilot-session`, `jellypilot-sdk`, `jellypilot-ffi`, `xtask`) |
| Desktop workspace | `clients/desktop/Cargo.toml` | Virtual workspace for desktop crates (`jellypilot-iced`, `jellypilot-ui`, `jellypilot-mpv-host`, `jellypilot-launcher`) |
| Desktop screens and orchestration | `clients/desktop/crates/jellypilot-iced/src/app/` | Application state, messages, update handlers, subscriptions, desktop views, and TV views |
| Embedded compositor | `clients/desktop/crates/jellypilot-iced/src/embedded/` | Closed Vulkan video compositor and presentation state for embedded playback |
| Trusted FFI and launcher | `clients/desktop/crates/jellypilot-mpv-host/`, `clients/desktop/crates/jellypilot-launcher/` | Audited Vulkan and libmpv FFI, plus the `jellypilot` and `jellypilot-diagnostics` executables |
| Design system and shared UI assets | `clients/desktop/crates/jellypilot-ui/`, `assets/ui/` | Color and layout tokens, themes, widgets, overlays, and cross-client fonts, Reicon SVGs, and brand marks |
| Desktop native pins and packaging | `clients/desktop/iced-source.json`, `clients/desktop/embedded-mpv/`, `clients/desktop/packaging/` | Pinned iced and mpv fork manifests, `Packager.toml`, Linux/Arch/Windows packaging recipes |
| Generated API clients | `crates/media-server-api/{jellyfin,emby}` | Checked-in OpenAPI clients regenerated only on demand |
| Android client | `clients/android/` | Native Kotlin and Compose phone and tablet app (`app`, `core-bridge`, `player-mpv`, `mpv`) |
| Task dispatcher | `xtask/src/` | Native Rust build, lint, test, packaging, regression, and guardrail CLI |

## Run maintained commands through `cargo xtask`

Use `cargo xtask` for builds, formatting, linting, tests, and packaging. Ordinary desktop work requires neither Bun nor Java.

```bash
cargo xtask check                                    # Format check, clippy, and xtask tests
cargo xtask test                                     # Tests in both Rust workspaces
cargo xtask fmt [--check]                            # Format maintained Rust packages
cargo xtask rust check [crate...]                    # Check both workspaces or selected crates
cargo xtask rust clippy [crate...]                   # Run clippy with warnings denied
cargo xtask rust test [crate...]                     # Run tests in selected crates
cargo xtask iced build [--release]                   # Prepare vendored iced and build desktop
cargo xtask iced run [--smoke] [--release] [--tv]    # Run the desktop app
cargo xtask iced hot                                 # Hot-reload desktop dev run
cargo xtask mpv build                                # Build staged embedded libmpv
cargo xtask package desktop --format <dmg|deb|appimage> # Build macOS/Linux package via Packager.toml
cargo xtask android check                            # Check Android Rust, FFI, and Kotlin
cargo xtask api generate <jellyfin|emby>             # Regenerate OpenAPI client (needs Java)
cargo xtask api update <jellyfin|emby>               # Update OpenAPI schema and client (needs Java)
cargo xtask monitor --pid <pid> --out <target/path>  # Sample Linux process resource metrics
cargo xtask hooks install                            # Activate repository git hooks
```

Valid crate short names for `cargo xtask rust` are `auth`, `core`, `media-server`, `mpv`, `mpv-host`, `session`, `sdk`, `ffi`, `iced` (all four desktop crates), and `xtask`.

## Follow repository conventions

These rules apply to every code or documentation change.

1. Keep Rust formatting at two spaces (`rustfmt.toml`) and keep Clippy warning-free. Both workspaces set `unsafe_code = "forbid"`. Only `jellypilot-mpv-host` and `jellypilot-launcher` may opt out with `unsafe_op_in_unsafe_fn = "deny"`.
2. Respect the banned APIs in `clippy.toml` and the architecture checks in `xtask/src/guardrails.rs`.
3. Put display-free domain logic in `jellypilot-core` or `jellypilot-sdk`. Keep `jellypilot-iced` focused on iced orchestration, views, and subscriptions.
4. Style desktop UI only through `jellypilot-ui` tokens and theme catalog styles. Never add raw `iced_core::Color::from_rgb*` values, built-in `iced::Theme` variants, CSS frameworks, or a second theme system. Update [the design system specification](docs/design-system.md) in the same change if a visual decision changes.
5. Use the exact domain terms from [the glossary](GLOSSARY.md) in code, tests, docs, and issues. Read the relevant end-state specification before editing a subsystem, and update it in the same change when behavior changes.
6. Scale test runs to blast radius according to [the validation policy](docs/agents/validation.md). Never skip verification.

## Obey git and verification safety limits

Follow strict boundaries when running git commands or inspecting behavior.

- Never run `git stash`, `git reset`, `git add -A`, `git add .`, or any destructive or broad git command. Stage and commit only explicit named files in one step when a commit is requested.
- Never perform visual verification as an agent. Do not launch the desktop app to inspect appearance, capture screenshots, change desktop settings such as `gsettings`, or inject desktop input. Verify behavior through code checks, automated tests, and the native smoke gate (`xvfb-run -a cargo xtask iced run --smoke`), then give the user a concrete visual checklist.
- Never treat JellyPilot as a web app. There is no DOM, no CSS, and no browser target. Do not revive Tauri, Solid.js, WebView playback, FFmpeg transcoding sidecars, or `tauri-specta`.

## Read linked agent references and specifications

Consult these documents before making cross-module changes.

- [Agent workflow, glossary rules, and GitHub issue labels](docs/agents/workflow.md)
- [Validation policy and failure diagnosis](docs/agents/validation.md)
- [Feature map and lifecycle statechart rule](docs/agents/feature-map.md)
- [Architecture overview](docs/architecture.md)
- [Design system specification](docs/design-system.md)
- [Browsing and accounts specification](docs/specs/browsing-and-accounts.md)
- [Playback and engine specification](docs/specs/playback-and-engine.md)
- [TV mode specification](docs/specs/tv-mode.md)
- [Android client specification](docs/specs/android.md)
- [Building and packaging guide](docs/guides/building-and-packaging.md)
- [Verification and fork maintenance guide](docs/guides/verification-and-forks.md)
