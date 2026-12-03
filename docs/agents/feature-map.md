# Feature map and lifecycle statechart rule

This reference maps JellyPilot user areas and [glossary](../../GLOSSARY.md) terms to their desktop views, desktop orchestration modules, and display-free domain crates.

## Locate modules by product area

| Product area | Canonical glossary terms | Desktop views (`src-iced/src/app/`) | Desktop orchestration (`src-iced/src/`) | Shared domain crates (`crates/`) |
|---|---|---|---|---|
| Login and accounts | `Server URL`, `Quick Connect`, `Password Login`, `Saved Service Profile`, `Profile Switch`, `Account Popover`, `Disconnect`, `Sign Out` | `view/login.rs`, `view/account.rs`, `view/modal_dismiss.rs` | `app/login.rs`, `app/accounts.rs`, `app/avatars.rs` | `jellypilot-auth/`, `jellypilot-sdk/src/account.rs`, `jellypilot-sdk/src/quick_connect.rs`, `jellypilot-core/src/request_gate.rs` |
| Desktop shell and modes | `App Mode`, `Control-Only Mode`, `Sidebar`, `Settings Modal`, `Background Residency`, `Quit Application`, `UI Language` | `view/mod.rs`, `view/shell.rs`, `view/settings.rs`, `view/undo_notice.rs` | `lib.rs`, `runner.rs`, `tray.rs`, `instance.rs`, `i18n.rs`, `app/shell.rs`, `app/settings.rs`, `app/kernel.rs` | `jellypilot-core/src/config.rs`, `jellypilot-core/src/settings.rs`, `jellypilot-core/src/locale.rs`, `jellypilot-core/src/rendering.rs`, `jellypilot-core/src/window_geometry.rs`, `jellypilot-core/src/undo_notices.rs`, `jellypilot-ui/` |
| Video Home and hero | `Video Home`, `Featured Item`, `Hero Selection Rail`, `Continue Watching`, `Next Up`, `Title Logo`, `Episode Still` | `view/home.rs`, `view/motion.rs` | `app/home.rs`, `app/motion.rs` | `jellypilot-core/src/home_hero.rs`, `jellypilot-core/src/cards.rs`, `jellypilot-media-server/src/home.rs` |
| Library, detail, and lists | `Library Browser`, `Saved Filters`, `Personal Lists`, `Watchlist`, `Favorites`, `Watch History`, `Watch History Removal`, `User Data Action`, `Media Specifications` | `view/browse.rs`, `view/detail.rs`, `view/detail/`, `view/personal_lists.rs`, `view/saved_browse.rs`, `view/scroll_memory.rs` | `app/browse.rs`, `app/detail.rs`, `app/personal_lists.rs`, `app/saved_browse.rs`, `app/collections.rs`, `app/item_actions.rs`, `app/undo.rs` | `jellypilot-core/src/browse.rs`, `jellypilot-core/src/browse_model.rs`, `jellypilot-core/src/browse_window.rs`, `jellypilot-core/src/reducer.rs`, `jellypilot-core/src/detail.rs`, `jellypilot-core/src/history.rs`, `jellypilot-core/src/watchlist.rs`, `jellypilot-core/src/saved_browse.rs`, `jellypilot-core/src/item_actions.rs`, `jellypilot-sdk/src/browse.rs`, `jellypilot-sdk/src/history.rs`, `jellypilot-sdk/src/watchlist.rs`, `jellypilot-sdk/src/saved_browse.rs`, `jellypilot-sdk/src/item_actions.rs` |
| Artwork pipeline | `Library Image`, `Library Image Cache`, `Library Image Raster` | `view/image_observer.rs`, `view/image_transition.rs` | `app/artwork.rs` | `jellypilot-core/src/image_lifecycle.rs`, `jellypilot-media-server/src/artwork.rs`, `jellypilot-media-server/src/artwork_cache.rs`, `jellypilot-media-server/src/image_ref.rs`, `jellypilot-sdk/src/image.rs` |
| Playback, tools, and PiP | `Playback Session`, `Embedded MPV Playback`, `External MPV Playback`, `Playback Backend`, `HDR Output`, `Now Playing`, `Direct Playback`, `Viewing Queue`, `Intro Skipper`, `Seek Preview` | `view/player.rs`, `view/player_info.rs`, `view/playback_tools.rs`, `view/viewing_queue.rs`, `view/pip.rs` | `app/playback.rs`, `app/playback/`, `app/list_playback.rs`, `app/embedded_player.rs`, `app/embedded_player/`, `app/pip.rs`, `app/system_media.rs`, `embedded/`, `preview.rs` | `jellypilot-mpv/`, `jellypilot-mpv-host/`, `jellypilot-core/src/viewing_queue.rs`, `jellypilot-core/src/intro_skipper.rs`, `jellypilot-core/src/seek_preview.rs`, `jellypilot-core/src/audio_tracks.rs`, `jellypilot-core/src/volume_memory.rs`, `jellypilot-core/src/now_playing_adjustments.rs`, `jellypilot-core/src/danmaku.rs`, `jellypilot-sdk/src/playback/` |
| Cast target and diagnostics | `Playback Target`, `Remote Controller`, `Diagnostics` | `view/settings.rs` | `app/playback/remote.rs`, `regression.rs` | `jellypilot-session/`, `jellypilot-core/src/diagnostics.rs`, `jellypilot-core/src/logs.rs`, `jellypilot-core/src/player_logs.rs`, `jellypilot-sdk/src/remote.rs`, `jellypilot-sdk/src/remote_control.rs`, `jellypilot-launcher/src/diagnostics.rs` |
| TV mode | `UiMode::Tv` | `tv/view.rs`, `tv/account.rs`, `tv/navigation.rs`, `tv/search.rs`, `tv/lists.rs`, `tv/detail.rs`, `tv/player.rs`, `tv/filters.rs`, `tv/saved_browse.rs`, `tv/settings.rs` | `app/tv/mod.rs`, `app/tv/input.rs`, `app/tv/text_entry.rs` | `jellypilot-ui/src/tv.rs`, `jellypilot-ui/src/widgets/tv_focus.rs`, `jellypilot-ui/src/widgets/tv_player.rs`, `jellypilot-core/src/tv_navigation.rs`, `jellypilot-core/src/tv_player.rs` |

## Draw a lifecycle statechart before editing state boundaries

Before changing any cross-generation or cross-window state machine, write a Mermaid `stateDiagram-v2` in your design or plan and review it before editing code.

This rule applies to four state boundaries.

- Playback Session admission, window close and reopen, and presentation lease revocation (Background Residency and Picture-in-Picture handoff).
- Profile Switch, Disconnect, and Sign Out generation gates (`RequestGate`).
- Remote Playback Target lifecycle (`src-iced/src/app/playback/remote.rs`).
- `IntroSkipper`, `ViewingQueue`, and `LibraryBrowseCore` state transitions.

Include three elements in every diagram.

1. States and owned resources, naming which handles or windows are live in each state.
2. Generation or lease tokens that guard asynchronous completions.
3. Stale-event rejection transitions that drop late callbacks without reviving closed sessions.
