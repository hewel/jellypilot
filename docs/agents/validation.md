# Validation policy

This document sets the verification scope for code and documentation changes, including the final check before handoff. Match your checks to the changed contract. Never skip verification, and do not pause to ask approval just because the required tier is broader than a single crate.

Use `cargo xtask` for all maintained Rust and Android workflows. OpenAPI clients in `crates/media-server-api/` are checked in, so ordinary checks never regenerate them or require Java.

## Choose a verification tier

Run the lowest tier that exercises every contract your change touches. When a change spans multiple tiers, verify each completed step at its own tier and verify the final state at the highest applicable tier.

| Tier | When to run it | Required commands |
|---|---|---|
| Docs and metadata only | Markdown, comments, or non-code metadata edits | Verify relative links, command names, and `cargo xtask rust test xtask` when `AGENTS.md`, `GLOSSARY.md`, or `docs/agents/` change |
| Focused | Single-crate behavior or `xtask` edits with no cross-crate contract change | `cargo xtask fmt --check`, `cargo xtask rust clippy <crate>`, and `cargo xtask rust test <crate>` |
| Suite | Public API changes, cross-crate contract changes, or multi-crate refactors | Focused gates first, then `cargo xtask check` and `cargo xtask test` |
| Native smoke | Changes crossing app startup, window or shell wiring, subscriptions, tray startup, or config persistence | Suite gates plus `xvfb-run -a cargo xtask iced run --smoke` |
| Android | Changes under `clients/android/`, `crates/jellypilot-ffi`, or shared Android SDK flows | `cargo xtask android check` and `./clients/android/gradlew -p clients/android :app:testDebugUnitTest :player-mpv:testDebugUnitTest` |

## Respect smoke and platform boundaries

The standard smoke gate proves that the desktop app compiles, renders one frame, and exits cleanly. Visual appearance remains a human check.

1. Keep in mind that standard `--smoke` skips system tray creation. Any GTK or tray initialization change requires a nonvisual native probe that initializes the real tray under a non-C `LC_ALL` inside a private D-Bus session.
2. Remember that `XDG_CONFIG_HOME` isolates temporary test configuration only on Linux. Windows resolves configuration through KnownFolder APIs, so changing `APPDATA` does not isolate tests on Windows.
3. If `xvfb-run` lacks a presentation-capable Vulkan adapter, record the default smoke failure rather than masking it. You may run a separate software-startup probe after `cargo xtask iced build`, though a software pass never substitutes for default Embedded MPV or GPU validation.

```bash
xvfb-run -a env WAYLAND_DISPLAY= WINIT_UNIX_BACKEND=x11 \
	cargo run --manifest-path clients/desktop/Cargo.toml --package jellypilot-launcher -- \
	--smoke-test --external --renderer software
```

4. For Linux AppImage releases, test the finished AppImage offline on X11 as a non-root user in both Ubuntu 22.04 runtime images from `clients/desktop/packaging/linux/appimage-smoke.Containerfile` (Vulkan embedded and driver-free software recovery).

For opt-in hardware regression probes (`cargo xtask iced regress`), sustained runs, resource sampling (`cargo xtask monitor`), Android instrumented tests, and manual three-way color comparison, follow [the verification and fork maintenance guide](../guides/verification-and-forks.md).

## Diagnose smoke and playback failures

Follow this route when the smoke gate or MPV playback fails instead of guessing.

1. Re-run the failing command with debug tracing to stderr using `JELLYPILOT_LOG`, which accepts `tracing` `EnvFilter` syntax and defaults to `warn`.

```bash
JELLYPILOT_LOG=debug cargo xtask iced run --smoke
```

2. Separate compile failures from runtime failures in the output stream. Cargo compiler messages appear before the `Running ...` line, and app tracing starts after it. A failing smoke run ends with an `=== iced smoke [FAILED] ===` block. If that block is missing, inspect the Cargo or tooling error above it.
3. For MPV playback bugs, enable **Capture player logs** in **Settings** and then **Diagnostics**, reproduce the bug, and export diagnostics. Capture subscribes to native MPV `log-message` events at `v` level over JSON IPC, strips URL and credential strings before buffering, and retains an 8 MiB tail. Confirm that the export contains `Player log subscription active`.
4. Check for a missing external executable (`MPV executable not found`) and inspect captured external MPV stderr or `JELLYPILOT_LOG=debug` IPC diagnostics.

## Write high-signal tests

Apply these rules whenever you add, edit, or prune tests.

- Test observable behavior, meaningful boundaries, security invariants, and realistic regressions.
- Never add tests that mirror constants, design tokens, default struct fields, enum-to-enum mappings, trivial getters, or simple command forwarding.
- Avoid white-box tests that mutate private state fields, downcast internal widget state, or assert internal helper call counts when an end-to-end boundary test covers the contract.
- Assert error semantics (rejection, error variant, or structured context) rather than incidental error wording, unless exact copy is a documented contract.
- Prefer deterministic coordination and stateful property tests over sleeps or fragmented single-branch micro-tests.
- Prefer cached incremental reruns during iteration, and reserve full `cargo xtask check` and `cargo xtask test` runs for the final pass.
- Treat any failed, timed-out, or cancelled command as not passing. Fix the cause or report the exact external blocker rather than retrying unchanged failures.
