# Feature map and lifecycle statechart rule

This reference maps JellyPilot user areas and [glossary](../../GLOSSARY.md) terms to their desktop views, desktop orchestration modules, and display-free domain crates.

## Locate modules by product area

| Product area | Canonical glossary terms | Desktop views (`clients/desktop/crates/jellypilot-iced/src/app/`) | Desktop orchestration (`clients/desktop/crates/jellypilot-iced/src/`) | Supporting crates (`crates/` & `clients/desktop/crates/`) |
|---|---|---|---|---|
| Login and accounts | `Server URL`, `Quick Connect`, `Password Login`, `Saved Service Profile`, `Profile Switch`, `Account Popover`, `Disconnect`, `Sign Out` | `view/login.rs`, `view/account.rs`, `view/modal_dismiss.rs` | `app/login.rs`, `app/accounts.rs`, `app/avatars.rs` | `crates/jellypilot-auth/`, `crates/jellypilot-sdk/src/account.rs`, `crates/jellypilot-sdk/src/quick_connect.rs`, `crates/jellypilot-core/src/request_gate.rs` |
| Desktop shell and modes | `App Mode`, `Control-Only Mode`, `Sidebar`, `Settings Modal`, `Background Residency`, `Quit Application`, `UI Language` | `view/mod.rs`, `view/shell.rs`, `view/settings.rs`, `view/undo_notice.rs` | `lib.rs`, `runner.rs`, `tray.rs`, `instance.rs`, `i18n.rs`, `app/shell.rs`, `app/settings.rs`, `app/kernel.rs` | `crates/jellypilot-core/src/config.rs`, `crates/jellypilot-core/src/settings.rs`, `crates/jellypilot-core/src/locale.rs`, `crates/jellypilot-core/src/rendering.rs`, `crates/jellypilot-core/src/window_geometry.rs`, `crates/jellypilot-core/src/undo_notices.rs`, `clients/desktop/crates/jellypilot-ui/` |
| Video Home and hero | `Video Home`, `Featured Item`, `Hero Selection Rail`, `Continue Watching`, `Next Up`, `Title Logo`, `Episode Still` | `view/home.rs`, `view/motion.rs` | `app/home.rs`, `app/motion.rs` | `crates/jellypilot-core/src/home_hero.rs`, `crates/jellypilot-core/src/cards.rs`, `crates/jellypilot-media-server/src/home.rs` |
| Library, detail, and lists | `Library Browser`, `Saved Filters`, `Personal Lists`, `Watchlist`, `Favorites`, `Watch History`, `Watch History Removal`, `User Data Action`, `Media Specifications` | `view/browse.rs`, `view/detail.rs`, `view/detail/`, `view/personal_lists.rs`, `view/saved_browse.rs`, `view/scroll_memory.rs` | `app/browse.rs`, `app/detail.rs`, `app/personal_lists.rs`, `app/saved_browse.rs`, `app/collections.rs`, `app/item_actions.rs`, `app/undo.rs` | `crates/jellypilot-core/src/browse.rs`, `crates/jellypilot-core/src/browse_model.rs`, `crates/jellypilot-core/src/browse_window.rs`, `crates/jellypilot-core/src/reducer.rs`, `crates/jellypilot-core/src/detail.rs`, `crates/jellypilot-core/src/history.rs`, `crates/jellypilot-core/src/watchlist.rs`, `crates/jellypilot-core/src/saved_browse.rs`, `crates/jellypilot-core/src/item_actions.rs`, `crates/jellypilot-sdk/src/browse.rs`, `crates/jellypilot-sdk/src/history.rs`, `crates/jellypilot-sdk/src/watchlist.rs`, `crates/jellypilot-sdk/src/saved_browse.rs`, `crates/jellypilot-sdk/src/item_actions.rs` |
| Artwork pipeline | `Library Image`, `Library Image Cache`, `Library Image Raster` | `view/image_observer.rs`, `view/image_transition.rs` | `app/artwork.rs` | `crates/jellypilot-core/src/image_lifecycle.rs`, `crates/jellypilot-media-server/src/artwork.rs`, `crates/jellypilot-media-server/src/artwork_cache.rs`, `crates/jellypilot-media-server/src/image_ref.rs`, `crates/jellypilot-sdk/src/image.rs` |
| Playback, tools, and PiP | `Playback Session`, `Embedded MPV Playback`, `External MPV Playback`, `Playback Backend`, `HDR Output`, `Now Playing`, `Direct Playback`, `Viewing Queue`, `Intro Skipper`, `Seek Preview` | `view/player.rs`, `view/player_info.rs`, `view/playback_tools.rs`, `view/viewing_queue.rs`, `view/pip.rs` | `app/playback.rs`, `app/playback/`, `app/list_playback.rs`, `app/embedded_player.rs`, `app/embedded_player/`, `app/pip.rs`, `app/system_media.rs`, `embedded/`, `preview.rs` | `crates/jellypilot-mpv/`, `clients/desktop/crates/jellypilot-mpv-host/`, `crates/jellypilot-core/src/viewing_queue.rs`, `crates/jellypilot-core/src/intro_skipper.rs`, `crates/jellypilot-core/src/seek_preview.rs`, `crates/jellypilot-core/src/audio_tracks.rs`, `crates/jellypilot-core/src/volume_memory.rs`, `crates/jellypilot-core/src/now_playing_adjustments.rs`, `crates/jellypilot-core/src/danmaku.rs`, `crates/jellypilot-sdk/src/playback/` |
| Cast target and diagnostics | `Playback Target`, `Remote Controller`, `Diagnostics` | `view/settings.rs` | `app/playback/remote.rs`, `regression.rs` | `crates/jellypilot-session/`, `crates/jellypilot-core/src/diagnostics.rs`, `crates/jellypilot-core/src/logs.rs`, `crates/jellypilot-core/src/player_logs.rs`, `crates/jellypilot-sdk/src/remote.rs`, `crates/jellypilot-sdk/src/remote_control.rs`, `clients/desktop/crates/jellypilot-launcher/src/diagnostics.rs` |
| TV mode | `TV Mode` (`UiMode::Tv`) | `tv/view.rs`, `tv/account.rs`, `tv/navigation.rs`, `tv/search.rs`, `tv/lists.rs`, `tv/detail.rs`, `tv/player.rs`, `tv/filters.rs`, `tv/saved_browse.rs`, `tv/settings.rs` | `app/tv/mod.rs`, `app/tv/input.rs`, `app/tv/text_entry.rs` | `clients/desktop/crates/jellypilot-ui/src/tv.rs`, `clients/desktop/crates/jellypilot-ui/src/widgets/tv_focus.rs`, `clients/desktop/crates/jellypilot-ui/src/widgets/tv_player.rs`, `crates/jellypilot-core/src/tv_navigation.rs`, `crates/jellypilot-core/src/tv_player.rs` |

## Draw a lifecycle statechart before editing state boundaries

Before changing any cross-generation or cross-window state machine, write a Mermaid `stateDiagram-v2` in your design or plan and review it before editing code.

This rule applies to four state boundaries.

- Playback Session admission, window close and reopen, and presentation lease revocation (Background Residency and Picture-in-Picture handoff).
- Profile Switch, Disconnect, and Sign Out generation gates (`RequestGate`).
- Remote Playback Target lifecycle (`clients/desktop/crates/jellypilot-iced/src/app/playback/remote.rs`).
- `IntroSkipper`, `ViewingQueue`, and `LibraryBrowseCore` state transitions.

Include three elements in every diagram.

1. States and owned resources, naming which handles or windows are live in each state.
2. Generation or lease tokens that guard asynchronous completions.
3. Stale-event rejection transitions that drop late callbacks without reviving closed sessions.
