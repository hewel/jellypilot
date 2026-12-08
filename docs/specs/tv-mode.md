# TV mode specification

TV mode (`UiMode::Tv`) is the living-room PC presentation of JellyPilot's desktop iced application. It is separate from Android TV, which is outside the Android client scope. TV mode shares authentication, saved profiles, the Rust SDK, the Library Browser, and the artwork pipeline with desktop mode. It also shares the Viewing Queue, Saved Filters, and the active Playback Session. For domain terms, see the [Glossary](../../GLOSSARY.md). For shared desktop playback rules and visual tokens, see the [Playback and engine specification](playback-and-engine.md), [Browsing and accounts](browsing-and-accounts.md), and the [Design system](../design-system.md).

## Ownership, entry, and backend boundaries

`clients/desktop/crates/jellypilot-iced/src/app/tv` owns TV layout, input handling, navigation focus, and TV player chrome. Display-free focus and TV player rules live in `jellypilot-core`, and scoped TV tokens live in `jellypilot-ui` (`jellypilot_ui::tv`). Root application wiring runs one presentation and one keyboard subscription at a time.

Presentation state is independent of App Mode and Playback Backend. Entry and exit obey these rules:

- Persisted presentation (`UiMode::Desktop` or `UiMode::Tv`) updates in **Settings** only after a confirmed disk write.
- Passing `--tv` applies a one-launch override and does not overwrite the saved preference. When JellyPilot is already running, a second launch with `--tv` forwards `tvui` over the single-instance socket to switch the existing process.
- Entering TV mode activates effective `Full` capability, enters fullscreen, and takes priority over **Start Minimized**. The saved desktop App Mode stays unchanged.
- If native Picture-in-Picture is active when TV mode is requested, JellyPilot returns video to the main window before entering TV mode.
- Exiting TV mode restores the prior desktop window geometry and configured App Mode. Switching presentation never reconnects accounts or recreates the player.
- Video playback inside TV mode requires Embedded MPV Playback. With External MPV Playback, External MPV retains its independent player window and TV mode acts as a remote-friendly controller.

## Layout geometry, scaling, and focus treatment

TV mode scales every coordinate, typography size, and control target uniformly from a 1920 by 1080 logical-pixel reference canvas using `clamp(width / 1920.0, 0.5, 2.0)`. All runtime metadata and artwork come from the connected server.

| Element | Reference value at 1920 by 1080 |
| --- | --- |
| Safe inset | 96 px horizontal and 60 px vertical |
| Left navigation rail | 288 px wide |
| Content origin | x 336 px (288 px rail plus 48 px content inset) |
| Library grid | 5 columns |
| Control target height | 64 px |
| Typography ladder | 40 px title, 32 px section, 24 px body, 22 px metadata |
| Standard spacing gap | 24 px |
| Focus transition duration | 175 ms, interruptible |

Visual styling and focus behavior follow a living-room dark palette (`DARK_PALETTE`) with explicit focus tokens:

- Interactive controls replace outline rings with a light filled background (`#E8E9ED`) and dark foreground text (`#17181C`, secondary `#494B54`). Selection retains indigo accents and check marks independently of focus.
- Focused posters grow 3 percent (`1.03`) from bottom center with a constant 2 px light edge (`#E8E9ED`). Grid slots and labels do not shift. Artwork is inset by 2 px at both 1080p and 720p scales. Loaded images and placeholders share concentric 12 px outer and 10 px inner corners.
- Main player transport grows from 80 px to 84 px on focus. The seek bar grows from a 6 px track and 16 px thumb to an 8 px track and 24 px thumb.
- Focus transitions take 175 ms and are interruptible. When **Reduced motion** is enabled, the final state applies immediately.
- Home uses one 540 px-scaled Hero frame. Home and Detail backdrop scrims cover the image's resolved layout bounds, and a bottom gradient reaches the opaque page background at the edge. Missing backdrops remain square.
- Home clamps the Hero title to one ellipsized line and the synopsis to three 32 px-scaled lines. Long metadata never crowds the 64 px **Play**, **Details**, and **Watchlist** buttons.
- Short contextual action hints replace persistent directional tutorials. Page headers display the clock, connection facts live in **Account**, and actual errors retain recovery actions.

## Remote, keyboard, and text entry

TV mode uses directional keys for focus movement, `Enter` to confirm, and `Escape` or `Backspace` to go back. Keyboard-style remotes use the same mapping. Gamepad and HDMI-CEC adapters are excluded.

- Browsing preserves source focus and scroll position when returning from Detail or playback.
- Library grid navigation keeps the column index during vertical movement and clamps to existing items on the final row. Focus-driven loading uses the shared paged browser and bounded artwork materialization.
- Rail focus scrolling uses measured button and viewport bounds in both normal and short windows. Pressing `Back` from content or `Left` from **Personal Lists** or **Saved Filters** reveals the restored rail target even when the rail scrolled far down.
- Holding `Enter` for 650 ms on a media card opens its context menu without activating the card on key release. `Menu` and `Shift+F10` open the same menu. Leaving the target, losing window focus, or switching input layers cancels a pending hold. Context menus trap focus, restore their source target on close, and never mutate collections on focus alone.
- **Search**, **Account** forms, and **Saved Filters** naming support both a directional on-screen keyboard (OSK) and native IME input. Confirming a text field opens text entry. Keyboard **Done** closes only the keyboard and moves focus to the form's commit action. Pressing `Back` exits native IME input first, then closes the on-screen keyboard back to the field, and finally cancels the form.

## Library browsing, bounded advanced filters, and saved filters

Library exposes **All**, **Unwatched**, **Filters**, and **Sort** on the primary toolbar, with the result count shown only in the header. A second toolbar row holds **Save current filters** and **All conditions** inside a shared 272 px-scaled browse header and grid offset.

### Advanced filters and bounded metadata snapshots

Opening **Filters** displays a draft panel anchored at the top-right safe inset. It uses a 768 px reference width, 40 px padding, and 24 px gaps, and shrinks to content with internal scroll in short windows. **Cancel** or `Back` discards draft edits. **Apply** commits once and returns focus to the **Filters** button, which shows the active dimension count.

Filter options follow strict source-data rules:

- Quality, production country, and genre values come only from the active library's metadata. Audio language and UI locale never stand in for production country.
- Series libraries have no episode-wide quality index and expose only country and genre filters. Mixed Movies and Shows libraries expose country and genre filters across both movies and series and extract quality options only from movies; selecting a quality filter excludes series, and a Mixed library with no movie video metadata reports quality unavailable.
- Nominal HD (1280), Full HD (1920), and 4K (3840) bands use source width with height fallback (720, 1080, and 2160). Cropped widescreen 4K stays classified as 4K.
- **4K Dolby Vision** requires both 4K resolution and Dolby Vision metadata on the same video stream or version.

Unfiltered library browsing uses standard server paging. When advanced filters are active, both server adapters build a bounded complete metadata snapshot. Filtering, counts, and pagination then run against that single snapshot.

| Snapshot limit | Value |
| --- | --- |
| Scan page size | 100 items per page |
| Maximum items scanned | 20,000 items |
| Maximum HTTP response size per page | 4 MiB |
| Maximum total metadata size per scan | 32 MiB |
| Maximum scan duration | 60 seconds |
| Facet freshness window | 60 seconds |

Snapshot lifecycle and error handling enforce these invariants:

- Loading, timeout, incomplete responses, and capacity overflow are explicit states. Partial scans never return as successful results.
- Active snapshots remain stable until an explicit refresh, a query change, or a confirmed user-data mutation. Continuation pages never start a new snapshot silently after invalidation.
- **Retry** rebuilds from page 0 and keeps the visible window until replacement succeeds. Returning from Detail refreshes advanced filter results without discarding scroll position.
- Facet loading never evicts an active query.
- Ordinary TV advanced filters survive a TV Detail round trip, reset for a different library, and clear when switching back to desktop browsing.

### Saved filters

**Saved Filters** is a dedicated left-rail destination for device-local saved queries within the active Profile Scope. Each scope holds up to 50 records. Names are trimmed to at most 80 Unicode characters, reject control characters, and enforce Unicode case-insensitive uniqueness per scope.

- Applying a saved definition checks its exact library ID and collection type against refreshed server shortcuts. If the library is absent after a valid server read, JellyPilot shows **Library unavailable** and keeps the record for rename or delete. A network failure offers **Retry**.
- An applied saved filter is an explicit exception to ordinary TV normalization and desktop filter clearing. All saved conditions (including played state and Favorites) survive Detail round trips and Desktop or TV presentation switches.
- Editing a condition updates the live query and displays **Modified** by comparing against the saved baseline. Edits never overwrite the saved definition or rewrite ordinary global browse defaults.
- **All conditions** opens a centered 960 px-scaled panel with fixed **Close** and **Clear** controls. Its scrolling body lists every active condition, even conditions TV does not normally edit. Removing a condition resets that field to `BrowsePreferences::default()` (`Title`, `Ascending`, `All`, Favorites off, and no quality, country, or genre filter). **Clear** resets every field to defaults while keeping the applied saved-filter context.
- Deleting an applied definition retains the live query and applied-condition snapshot through Detail and presentation switches. The UI labels it **Deleted saved filters**, retains **Save current filters**, and omits reapply.
- The naming form centers within the 96 px and 60 px safe insets with a 1280 px-scaled width cap. It keeps header **Close** and footer **Cancel** and **Save** fixed around a scrolling body. Below 480 px-scaled height, section gaps tighten from 24 px to 12 px. Below 384 px-scaled height, they tighten to 4 px so the body remains reachable.
- Management records expose every stored condition to directional scroll above the **Apply**, **Rename**, and **Delete** row. Pending actions bind to stable record IDs, and **Delete** settles focus on a nearby record or a safe **Back** or **Close** control when empty.

## Detail screens

TV Detail reuses the shared detail and pagination services and completes directional navigation for unavailable playback targets, long seasons, and long descriptions.

- Hero actions describe the actual playable target, with resume position and episode identity when available. Episode detail collection actions target the episode, while series detail collection actions target the series. Favorites stay server-owned and Watchlist stays local to the Profile Scope.
- Directional focus follows only actions that exist. A missing Play target never prevents reaching **Watchlist**, **Favorite**, or **More**. Returning upward from the episode shelf to the season row restores the selected season instead of resetting to season 1.
- Series detail displays the selected season. Episode detail displays other episodes from the same season and excludes the current episode. Both use shared 30-item server paging with a focusable **Load more** control that appends pages without discarding loaded cards.
- In-flight append blocks duplicate requests, and a failed append retains loaded cards with **Retry**. Focus stays on the append control during loading or retry and moves to the first new card after a successful append. A page adding zero visible cards retains the append control if more pages exist. On the final page, focus settles on the last valid card or an available action.
- Initial detail loading shows no **Retry** button. An initial failure shows a reachable **Retry** button and keeps `Back` working throughout.
- Long descriptions expose a focusable **Read more** and **Read less** control. Pressing `Up` from the action row focuses it, and `Confirm` expands or collapses the copy without covering collection actions or episodes. While expanded, `Up` and `Down` scroll through actual text bounds even when taller than the viewport. `Right` returns to the action row, and `Back` performs normal detail exit.

## Personal lists

**Watchlist** and **Favorites** keep independent item counts, focus, and horizontal scroll on 320 by 480 poster shelves that show four complete cards plus a next-card peek. Bounded loading windows cover visible cards across page boundaries.

Removing an item keeps the other collection and playback history intact, moves focus to the surviving neighbor, and displays the shared 8-second **Undo** notice. Focusing the notice or covering it with playback, search, settings, or a modal pauses expiry. A failed removal retains previous state with a reachable retry. Activating **Undo** restores the item, order, and focus.

## TV player controls

The TV player defines its own input model so directional keys never trigger desktop volume adjustments or 5-second seeks:

- In pure-video mode, the first directional or `Confirm` press reveals controls without running another action. Dedicated play or pause keys operate directly.
- Controls hide after 5 idle seconds during active playback. Pause, seek preview, and open panels keep their required chrome visible. Pressing `Back` hides controls before exiting playback.
- Progress preview steps in 10-second increments inside actual seekable intervals. `Confirm` commits one seek, while `Back` or `Down` cancels. Seeking never resumes paused playback.
- Track panels separate the focused candidate from the applied selection. `Back` cancels and restores focus to the invoking trigger, while `Confirm` invokes the shared track-control route.
- Subtitles open a role selection page (**Primary** and **Secondary**) leading to track subpages. `Back` returns to the role page, **A-B Repeat** `Back` returns to playback settings, and **Close** exits the panel chain and restores the invoking main control.
- Playback settings and decoder information panels anchor at the top-right safe inset and shrink to content. Playback settings uses a 744 px reference width with a 64 px **Close** icon in its title row, and decoder information uses a 768 px reference width. Below 480 px-scaled height, playback tool panels reduce padding from 40 px to 16 px and header gap from 24 px to 12 px. Controls stay 64 px tall inside a scrolling body.
- The Viewing Queue side panel uses an 800 px reference width inside 96 px and 60 px safe margins. It is reachable from the player and from a left-rail entry even when stopped. Focus follows stable entry IDs and actions across reorders. At disabled boundary **Up** or **Down** buttons, focus stays in place so directional keys can leave without repeated `Enter` activating **Play** or **Remove**.
- The TV player's Intro Skipper switch changes only the current Playback Session and never modifies global or per-series preferences.
- Global warning and error toasts stay suppressed while a Playback Session is active.

## Settings and account management

TV **Settings** uses a two-column category and detail layout with 3, 3, and 2 playback groupings and contextual help that does not alter row height.

- Option lists separate focus from the saved choice. Only confirmed disk writes update displayed values. Failed writes preserve the prior setting and offer **Retry** for the exact intended edit.
- Hardware or software decoder and cache preferences apply on the next media load. Without an explicit decoder choice, the row displays the player default rather than claiming hardware decoding.
- **Auto-next** controls natural EOF advancement while manual **Next** remains active. **Progress sync** adjusts the passive report interval while transport changes and stop continue to report immediately.
- External audio passthrough applies on the next external MPV process. Unsupported controls (picture shaders, display refresh-rate switching, and embedded audio passthrough) state their unsupported capability explicitly.
- Global **Default skip mode** exposes **Automatic** (default) and **Manual**, following desktop's lossy series-override normalization rules.
- Account confirmation dialogs focus **Cancel** by default and route through the shared account reducer so delayed confirmations for one profile cannot authorize another. Canceling **Sign Out** keeps saved credentials and local data intact.

## Verification

For automated test commands, desktop and TV native startup smoke gates, and the human television acceptance checklist, see the [Verification and forks guide](../guides/verification-and-forks.md).
