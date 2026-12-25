# Browsing, accounts, and localization

This reference specifies JellyPilot behavior for authentication, saved accounts, shell navigation, Video Home, Library Browser, Detail views, Personal Lists, Saved Filters, and UI Internationalization.

Domain terms are defined in [GLOSSARY.md](../../GLOSSARY.md). Related contracts live in [architecture](../architecture.md), [design system](../design-system.md), [playback and engine](playback-and-engine.md), [TV mode](tv-mode.md), and [Android](android.md).

## Authentication and account lifecycle

### Known Server URL and login methods

Every authentication flow targets one user-entered **Server URL**. JellyPilot does not perform server discovery or server picking inside login flows.

JellyPilot exposes two Login Methods:

- **Quick Connect** is the default Login Method for Jellyfin. Starting a **Quick Connect Request** locks the entered Server URL and Login Method until the user cancels. JellyPilot shows the short **Quick Connect Code** and polls automatically every 5 seconds (`QUICK_CONNECT_POLL_INTERVAL`) for up to 5 minutes (`QUICK_CONNECT_TIMEOUT`) on an isolated client. The server-issued pairing secret stays inside the async workflow, zeroizes when the workflow ends, and never enters widgets, diagnostics, or error messages. Expiration, denial, or server rejection produces a **Quick Connect Failure**. The user remains in the Quick Connect flow to retry or explicitly choose **Password Login**, with no automatic method switch. Approval creates a Saved Service Profile identical to Password Login.
- **Password Login** is the fallback Login Method for Jellyfin and the Login Method for Emby. It authenticates against the entered Server URL with username and password. `AuthCredentials` zeroizes password bytes on drop.

**Login Prefill** remembers unauthenticated Server URL and username inputs to simplify Password Login. Login Prefill never stores passwords and stays separate from Saved Service Profiles.

### Saved Service Profiles and Profile Scope

**Profile Scope** (`crates/jellypilot-core/src/watchlist.rs`) is the tuple `(provider, normalized_server_url, user_id)`. Display names, usernames, and item IDs alone never identify ownership. Identical user IDs on different servers or providers belong to distinct scopes. URL normalization follows authentication rules without merging domain names and IP aliases automatically.

A **Saved Service Profile** stores an authenticated session so JellyPilot can restore it after restart without asking for credentials again:

- Desktop persists saved profiles in the OS keyring (`io.github.hewel.JellyPilot`, account `saved-media-server-profiles-v1`) on a dedicated worker thread (`jellypilot-secret-service`). Android stores encrypted profile bytes through its platform `SecureCredential` adapter.
- Access tokens cross crate boundaries only inside `SensitiveSavedSession`, which zeroizes token memory on drop.
- JellyPilot maintains at most one active media-server connection at a time. Home, Search, libraries, Favorites, Watchlist, Watch History, and Saved Filters all belong strictly to the active Profile Scope without cross-server aggregation.
- If the OS keyring is unavailable, JellyPilot falls back to an explicitly disclosed temporary session and never writes tokens to `watchlist.json` or plain configuration files. Failure to persist a profile or startup selection reports separately after connecting.
- Offline or failed saved profiles remain listed for retry or Sign Out rather than deleting automatically.

### Startup Auto Login

**Startup Auto Login** is a device-level preference persisted in `config.json` and controlled in Settings under **Account** ("Sign in to the last-used account at startup"). It does not appear in the Sidebar Account Popover.

- Startup Auto Login targets the last successfully activated, restorable Saved Service Profile recorded by auth storage. Failed login or switch candidates never replace that record.
- When disabled, or when no valid stored profile exists, cold startup stays on the login screen.
- When startup restoration fails, JellyPilot retains the recorded profile for retry rather than cycling through other saved profiles.
- Startup Auto Login is distinct from network reconnection of an already-connected remote Playback Target.

### Validate-before-handoff switching and adding

Account switching (from the Account Popover or Settings) and adding an account via **Connect and switch** share one serialized sequence. This prevents an offline or invalid target from dropping a working session:

1. Selecting the currently active account is a no-op and does not rebuild its connection. If a Playback Session is active, confirm with the user that switching will end playback before starting validation.
2. Validate the saved login or authenticate the new credentials (Quick Connect or Password Login) on an isolated candidate client (`ValidatedProfileCandidate`). The existing account stays the sole active runtime connection. Cancellation or target authentication failure discards the candidate and leaves the existing connection and Playback Session intact.
3. After validation succeeds, enter serialized handoff and block concurrent profile switches, Sign Out, and scoped content writes. If playback started during validation and ending it has not yet been confirmed for this attempt, ask for confirmation first. Cancelling discards the candidate.
4. End the old Playback Session, attempt its server stop report while the old authentication is still available, and complete MPV cleanup before adopting the candidate. A failed stop report records diagnostics without skipping cleanup. An MPV cleanup failure blocks candidate adoption and reports an explicit retryable error without claiming that ended playback was restored.
5. Once playback shutdown begins, closing the dialog dismisses only the UI layer and no longer cancels handoff. After MPV cleanup succeeds, adopt the candidate and clear the old account's browse state, navigation history, and Undo notices. Then record the newly activated profile for Startup Auto Login and enter the new account's Video Home. Control-Only mode stays in controller mode.

Switching App Mode between Full and Control-Only keeps the active profile and Playback Session alive and never runs Profile Switch.

### Disconnect and Sign Out

Disconnect and Sign Out have distinct local-data lifecycles:

- **Disconnect** ends the active server connection and Playback Session while retaining all Saved Service Profiles and Watchlist records. Server stop reporting and MPV cleanup run before runtime authentication clears.
- **Sign Out** removes one selected Saved Service Profile from the device. It does not revoke server tokens or delete the server user. The confirmation dialog names the account and includes an unchecked-by-default toggle **Also delete this account's local watchlist**.
- Signing out an inactive saved profile removes its stored credentials without disturbing the active connection or playback.
- Signing out the active profile deletes its stored credentials first. If credential deletion fails, the active connection stays intact. After deletion succeeds, JellyPilot uses the held in-memory authentication to stop playback, report stop status, and disconnect before clearing memory.
- Credential deletion and opt-in Watchlist deletion are separate operations, not one atomic transaction. Credential deletion failure prevents Watchlist deletion. If Watchlist deletion fails after credentials are removed, JellyPilot reports that the login was removed while the Watchlist remains. It then offers a retry scoped to that exact Profile Scope. Restoring the same Profile Scope later regains access to any retained Watchlist.

## Shell navigation, search, refresh, and shortcuts

### Navigation history and scroll restoration

Authenticated Full mode provides the persistent Sidebar: 220 px wide at 1280 px and above, or a 72 px icon-only rail below 1280 px. It contains Search, personal destinations (**Home**, **Personal lists**, **Saved filters**), video libraries, and footer actions (**Account**, **Settings**, **Refresh**, **Control mode**). Control-Only mode omits the Sidebar and Library Browser.

Navigation history preserves page state and scroll offsets across routes:

- **Back** restores the history entry's exact absolute logical scroll offsets during layout before ready content paints. That covers vertical views, horizontal Video Home rows, and Detail carousels. Loading placeholders never consume a saved ready-content offset.
- Browse history retains loaded pages, filters, sorting, and the committed search query. Detail history retains loaded metadata, selected season, and expanded overview state. Personal Lists retains pagination offsets and visible entries.
- Pushing a Browse page into history pauses active page requests before transferring its `BrowseSession`. Restoring it resumes with fresh delivery tokens so late responses cannot overwrite restored state.
- Starting a new search or changing filters or sorting opens fresh results at scroll offset zero. Navigating directly to an existing non-detail destination in history restores that entry and truncates later entries.
- History is in-memory and account-scoped. Disconnect, committed Profile Switch, and switching to Control-Only clear it. Restoration uses absolute logical offsets rather than item anchors, so resizing into a different grid column count does not pin the same card to the same viewport coordinates.

### Sidebar search

Search queries `Movie`, `Series`, and `Episode` items across all video libraries of the active account using the server's `SearchTerm` capability. JellyPilot does not promise tag matching, boolean syntax, or client-side fuzzy matching.

- The expanded Sidebar exposes the search input directly. The compact 72 px Sidebar opens an anchored 288 px search popover when the search icon or shortcut is activated, closing on submission.
- Typing updates only the local draft. Pressing **Enter** or activating the leading magnifier submits the search and displays paginated results in the main area (24 items per page, ascending name order). Whitespace-only drafts do not submit.
- Empty input shows the platform shortcut hint (`⌘K` on macOS, `Ctrl K` elsewhere). Nonempty input shows a Clear button. Activating Clear or pressing `Esc` inside the field empties the draft and removes focus while keeping previously displayed search results on screen until the next submission or navigation.
- A new submission cancels prior queries and rejects stale pages. Errors expose **Retry**, and zero matches show an explicit empty state.

### Refresh

**Refresh** reloads the active account's library directory and the current page without starting a server library scan. On Personal Lists, Refresh reloads Favorites, Watch History, and server metadata for currently visible Watchlist entries without changing local Watchlist membership.

- Refresh displays active progress, coalesces duplicate triggers while busy, and binds requests to the active account generation so replies from an old account are ignored.
- Refresh captures the destination and query selected at trigger time. Leaving that route or changing filters or sorting detaches page refresh while still updating the library directory.
- If directory refresh confirms that the open library is no longer accessible, JellyPilot navigates to Video Home and explains why.
- On Library and Search routes, Refresh retains the current scroll position and the complete last usable result set through bootstrap and the pages covering the captured viewport. Failed refresh preserves browsable content (including an empty retained result) and exposes a retry control below the Sidebar footer. Successful refresh replaces the result set atomically without mixing old and new pages, and it clamps scroll range when fewer results return.

### Keyboard shortcuts and modal layering

Fixed application shortcuts operate within the active application window and never register OS-wide global hotkeys:

| Shortcut | Scope | Behavior |
| --- | --- | --- |
| `Ctrl+K` (Windows and Linux) or `Cmd+K` (macOS) | Authenticated Full mode, with no blocking modal or active shortcut recording | Focuses and selects the search draft. Opens the compact search popover first when collapsed. Never switches out of Control-Only mode. |
| `Ctrl+,` (Windows and Linux) or `Cmd+,` (macOS) | Active application window in either App Mode, with no other blocking modal or active shortcut recording | Opens or focuses the Settings Modal. Refocusing an already-open Settings Modal preserves its original focus-return trigger. |
| `Esc` | Topmost active layer | Dismisses only the topmost popover, modal, or search draft and restores keyboard focus to its originating trigger. |

Shortcut recording in Settings detects conflicts with fixed application shortcuts. Focused text inputs never trigger playback shortcuts.

Choosing **Manage accounts** in the Account Popover closes the popover and opens Settings directly at the **Account** section. Closing Settings then restores keyboard focus to the Sidebar avatar trigger.

## Video Home and Hero selection

Video Home loads live media-server sections for the active Profile Scope: **Continue Watching**, **Next Up**, per-library latest video rows, and video library shortcuts (Movies, TV Shows, Mixed Movies and Shows, and — on desktop — **Collections** (`BoxSet`) libraries). Video Home is not cached offline. Per-library latest video rows skip `boxsets` libraries because grouped `/Items/Latest` responses omit unsupported container types such as `BoxSet`, `Folder`, or orphan `Season` entries. When a server's grouped `/Items/Latest` response returns a `Season` item with a parent series ID, JellyPilot normalizes it to its parent series (preserving the season poster with series-poster fallback, parent backdrop/logo fallback, and season number so desktop detail preselects that season) and deduplicates repeated IDs in server order. TV Mode and Android currently omit `boxsets` library shortcuts until dedicated TV and Android Collection detail support lands.

### Hero, selection rail, and direct resume

Video Home separates three distinct interactions:

| Area | Role | Activation behavior |
| --- | --- | --- |
| **Hero** | Presents the **Featured Item** | Primary button plays or resumes that item. **Details** opens its detail page. **Favorites** and **Watchlist** target the movie itself for a movie, or the parent series for a featured episode, while playback always targets the episode. Missing parent identity or unresolved collection state disables collection writes without falling back to episode-level mutations. |
| **Hero Selection Rail** | Selects which candidate the Hero displays | Activating a rail card changes the Featured Item manually without starting playback. Hover alone never changes selection or launches playback. There is no automatic rotation, countdown timer, or global carousel shortcut. Single-candidate Heroes omit redundant rail controls. |
| **Continue Watching** | Direct one-step resume for unfinished items | Activating a card immediately resumes that item without changing the Featured Item or visiting Details. Items may intentionally appear in both Continue Watching and the Hero Selection Rail. |

### Candidate ordering and grouping

`crates/jellypilot-core/src/home_hero.rs` computes Hero candidates deterministically:

1. Include **Continue Watching** items with a usable resume position (`!played`, finite positive position below valid runtime when runtime is known). Append **Next Up** items after them.
2. Preserve server order inside each source without local recommendation scoring.
3. Deduplicate by nonblank item ID, with Continue Watching taking precedence over Next Up.
4. Represent each series at most once using server series identity, never display titles. Missing series IDs never merge unrelated episodes. A resumable episode wins over that series' Next Up entry, and the first qualifying item wins within the same source. Movies remain independent candidates. Series grouping affects only Hero candidates and never removes episodes from Continue Watching or Next Up rows.
5. Fall back to latest-content rows in their existing order only when both Continue Watching and Next Up have resolved empty. Pending or failed continuation requests never trigger fallback. Fallback items carry a latest-content label and a normal **Play** action rather than a fabricated Resume action.
6. Omit the Hero and selection rail when no candidates exist while preserving all other real Video Home sections and empty states.

### Selection stability and image priority

Hero selection tracks item ID rather than list index in memory for the active Profile Scope and Full-mode session:

- Returning to Video Home or refreshing preserves a manually selected Featured Item while it stays in the eligible candidate set. Directly resuming another item from Continue Watching does not change the Featured Item.
- If the selected item leaves the eligible set, selection falls back to the first candidate. Application restart, committed Profile Switch, and entering Control-Only (which drops Full browse state) initialize a fresh selection.
- Changing selection updates title, metadata, actions, and Details target together without explicitly scrolling the page vertically. Late artwork loads never restore an older candidate.
- Movie Hero backdrops fall back from movie Backdrop to movie Primary. Episode Hero backdrops fall back from series Backdrop to item Backdrop to item Primary. Title Logo prefers the movie or parent series logo and falls back to the text headline. Episode cards in Continue Watching and the selection rail use the **Episode Still** (episode Primary), then episode Thumb, series Thumb, and series Backdrop.

## Library Browser and BrowseSession

### SDK BrowseSession and pagination

Each retained Library or Search query is owned by one SDK `BrowseSession` (`crates/jellypilot-sdk/src/browse.rs`) wrapping display-free `BrowseModel` (`crates/jellypilot-core/src/browse_model.rs`). Desktop, TV, and Android (through its thin FFI adapter) share this query lifecycle:

- Page size is 24 items (`LIBRARY_BROWSE_PAGE_SIZE`). Rendered grids and metadata windows stay sparse, fetching only visible and measured prefetch ranges.
- Process-unique `BrowseDeliveryToken` values reject stale or cancelled page deliveries after navigation, filter changes, refresh, or account changes.
- Ordinary Desktop and TV library views open with SDK-managed defaults (`BrowsePreferences::default()`: Title ascending, All watched states, Favorites off, and no quality, country, or genre constraints). Explicit ordinary condition resets persist those defaults. Automatic TV normalization and advanced-only edits do not. Failed defaults writes leave the active query unchanged.

### Grid and List presentation, filters, and playback targets

Library Browser provides watch-status filters (**All**, **Unplayed**, **Played**), an independent **Favorites** toggle, and a **Grid** or **List** toggle. It supports Movies, TV Shows, Mixed Movies and Shows, and (on desktop) Collections (`BoxSet`) libraries (browsing `Movie` and `Series` entries in Mixed libraries and `BoxSet` entries in Collections libraries without a `MediaTypes=Video` filter; quality facets remain Movie-only), sorting (Title ascending, Title descending, Recently added descending, Release date descending), plus quality, country, and genre filters:

- Toggling between **Grid** and **List** keeps the active query, filters, sorting, and loaded pages intact while maintaining independent in-memory scroll positions across navigation.
- Cards and rows expose explicit Play or Resume actions and collection toggles independently of Detail navigation (omitted for non-playable Collection (`BoxSet`) items).
- For series items, displayed progress, episode identity, remaining time, and Play or Resume target only the resolved native Next Up episode. JellyPilot never synthesizes a first-unwatched or all-watched first-episode fallback. Loading, no Next Up target, failed lookup (with retry), unavailable media, and no progress stay distinct states.

### Demand-owned Library Images and shared disk cache

Pages own a local `ImageCollection` driven by `jellypilot_core::image_lifecycle` and root widget layout measurement after input handling:

- Visible cold images admit immediately with synchronous authorized raster-cache hits. Prefetch extends one actual viewport before and after along the scrolling axis, clipped to ancestor scroll containers.
- Prefetched decodes stay in the adapter's budgeted in-memory raster cache without creating native display handles until promoted to visible. Demotion drops display handles. Navigating away revokes page demand, and hidden windows suspend image demand.
- `ArtworkAdapter::demand` shares one concrete worker per unique image, size class, and derived variant across independent RAII consumers. Dropping the final consumer cancels waiting or interruptible network work.
- Application composition shares one `ArtworkDiskCache` owner across Library Image and saved-profile avatar adapters while keeping authentication, demand registries, and in-memory caches independent. Disk cache stores origin-encoded bytes only. Clearing the disk cache deletes existing files and invalidates in-flight disk writes without cancelling active demand or clearing displayed artwork.

## Detail views and Media Specifications

Movie, series, and episode pages share a 520 px hero, metadata, below-hero actions, overview, Cast, Similar, and (for movies and episodes) Complete Media Information. Desktop **Collection** (`BoxSet`) detail pages share the 520 px hero, metadata, and measured overview, omit playback and Personal Lists/watched actions (Watchlist, Favorites, and Watch History remain scoped to `Movie`, `Series`, and `Episode`), omit Media Specifications and Complete Media Information, hide Cast when both cast and creators are empty, and render an incrementally paginated **In this collection** shelf (`COLLECTION_ITEMS_PAGE_SIZE = 30`). Collection member paging queries direct `Movie`, `Series`, `Episode`, and nested `BoxSet` members without overriding server `DisplayOrder`, advances cursors by raw server record counts, retains loaded items on append failure for single-page retry, cancels in-flight requests on replacement or navigation, and preserves loaded pages and paging state across **Back** navigation. Premiere dates preserve the server's calendar date rather than shifting midnight through the local time zone.

### Media Specifications

Media Specifications appear only on movie and individual episode pages between item metadata and overview:

- Series pages have no series-wide Media Specifications, never borrow the Next Up episode's specifications, and never attach specifications to season rows.
- The top summary, track popovers, and bottom Complete Media Information all read from the first media source returned by the server without combining tracks across versions. When multiple sources exist, the UI states explicitly that the summary describes the first media version. There is no version selector and no promise that playback will pick that version.
- Specifications report source file metadata, never playback output or display capabilities. Codec alone never implies HDR or Dolby Atmos. Format labels appear only when backed by server metadata. Unknown fields are omitted, and explicitly absent subtitles stay distinct from unavailable subtitle metadata.
- The top summary shows static video resolution and dynamic range text plus clickable **Audio** and **Subtitles** chips. Each chip summarizes the source track marked default (or the first track in server order). A `+N` suffix counts other tracks of that type in the same source without merging same-language tracks.
- Clicking **Audio** or **Subtitles** opens a viewport-bounded, keyboard-operable read-only track list popover showing real language (labeled Unknown when absent), format, and default-track metadata. Popovers never highlight a selected playback state, select tracks, change preferences, disable subtitles, or control active playback. Only one track popover stays open at a time. `Esc`, outside click, and navigation dismiss it.
- Starting playback from Detail uses **Direct Playback**, which sends null audio and subtitle stream indices so the backend resolves preferences. Live track selection stays in Now Playing. Complete Media Information at the bottom retains full video codec, frame rate, container, file size, bitrate, audio, and subtitle facts.

### Measured overview disclosure

Overviews measure actual shaped text rather than character counts. Text clamps to 2 lines with an end fade and shows the **More** or **Less** disclosure link only when text overflows. Expanding or collapsing moves subsequent sections without resizing the 520 px hero.

### Series Next Up, season pagination, and parent-series navigation

Series and episode details follow these continuation, paging, and hierarchy rules:

- Series detail binds its primary playback action to the resolved native Next Up episode with played or remaining progress when known, with no duplicate Next Up card below. Opening a series selects the Next Up episode's season or falls back to the first listed season. Selecting the already-open season closes the season menu without reloading. Pending loads disable season selection.
- Series season lists and an episode's same-season neighbor shelf load 30 items per page (`SEASON_EPISODE_PAGE_SIZE = 30`). **Load more** appends subsequent pages without replacing loaded episodes or resetting scroll position. Neighbor shelves exclude the current episode while keeping the server cursor intact. Failed appends remain retryable. Switching seasons, leaving Detail, or switching Profile Scope retires in-flight requests.
- Episode detail shows the parent series name in metadata as a keyboard-operable text link backed by the server-provided parent series ID. It never guesses by display name and renders plain text when the parent ID is absent. Activating the link opens the parent series detail at the top and selects the episode's originating season by server season ID, or uses the series default season if unavailable. It does not auto-scroll to the episode, start playback, or alter Next Up. Favorites, Watchlist, and watched actions on an episode detail still target the episode, and **Back** still follows browsing history.

## Personal Lists and collection writes

**Personal lists** (`个人列表` in Simplified Chinese) opens from one Sidebar destination and displays three sections in fixed order: **Watchlist**, **Favorites**, and **Watch History**. Each section has its own count, empty state, loading and error feedback, and **View all** paginated route (`PAGE_SIZE = 24`).

### Shared pending slot and confirmed writes

Favorites, watched-state, and local Watchlist writes share one pending slot per item ID across Detail, Library, Personal Lists, Video Home Hero, and Now Playing:

- While a write for an item is in flight, all write controls for that item disable together while other items stay interactive.
- Visible flags and local membership update only after server or disk confirmation, never optimistically. Server confirmation must return the requested item and flag.
- Pending writes survive navigation and App Mode changes. Confirmed updates patch live views and saved Detail history entries while superseding in-flight reads. Failed writes report inline only while the originating Detail page is active and use an error toast otherwise.

### Watchlist

Watchlist is a device-local viewing plan persisted per Profile Scope in versioned `watchlist.json` inside the application configuration directory, separate from `config.json`, keyring secrets, and the disk image cache:

- Supports movies, complete series, and individual episodes, ordered most recently added first and deduplicated by `(ProfileScope, item_id)`.
- Membership is independent of Favorites and watched status and changes only on explicit manual removal.
- Each `WatchlistRecord` stores `scope`, `item_id`, `added_at_unix_millis`, `name`, `item_type`, and optional `series_name`, `season_number`, and `episode_number`. Online batch queries enrich entries with live artwork and metadata.
- When a successful server response confirms an item is missing or inaccessible, Watchlist renders it as **Unavailable** while keeping its count and manual removal action. Network failures never mark items unavailable or delete entries. Failed file writes keep both the prior file and in-memory snapshot intact.

### Favorites

Favorites belong to the current Jellyfin or Emby server user and sync across clients independently of Watchlist and watched status:

- Queries traverse recursively from the user root across `Movie`, `Series`, and `Episode` with `IsFavorite=true` and no `ParentId`. Results order by name ascending with accurate cross-library totals.

### Watch History and local hiding

Watch History belongs to the current server user and lists played or resumable movies and individual episodes once by latest server playback timestamp. It is not a per-play event log. Manually marked items without timestamps show an honest Played fallback:

- Neither provider exposes one played-or-resumable endpoint. JellyPilot fetches disjoint played and unplayed-resumable streams sorted by `DatePlayed` descending, merges prefixes through the requested page end, and sums accurate server totals.
- Desktop **Watch History Removal** hides an item locally within its Profile Scope in versioned `history-visibility.json` without changing server Played state, resume position, or server history. Hiding persists across restarts.
- Local hiding ends automatically only on two accepted signals. The first signal is a strictly newer comparable server `last_played_date` timestamp than the observation stored when hiding (including updates from other clients, never compared against the device wall clock). The second signal is a successful new local Playback Session for that item. Repeated reads, progress-only updates, pause and resume inside one session, failed playback starts, and manual Played toggles do not restore visibility. Missing or incomparable timestamps keep the item hidden until a qualifying observation or Undo occurs. Existing item-only hidden records and Android's item-only hide semantics remain compatible.
- Because server History totals include locally hidden rows, the UI shows a visible History count only when the exact visible total is known and omits the total otherwise. Pagination retains server cursors without scanning the entire history to fabricate a badge.

### Independent removal Undo queue

Confirmed removals from Watchlist, Favorites, and Watch History create independent Undo notices managed by `UndoNoticeQueue` (`crates/jellypilot-core/src/undo_notices.rs`) and displayed above the docked footer without stealing keyboard focus:

- At most 3 notices display simultaneously (`MAX_VISIBLE = 3`, reduced dynamically when window height requires it). Additional removals queue in FIFO order and never overwrite or merge earlier notices.
- Each notice starts an 8-second timer (`DISPLAY_DURATION = 8 s`) when first displayed, not while queued. Hovering, focusing, or running an in-flight Undo write pauses only that notice's timer. Requeuing on window shrink keeps remaining time and clears old hover or focus holds.
- Notices survive ordinary page navigation. Committed Profile Switch, Disconnect, active-account Sign Out, and Quit Application retire all displayed and queued notices without reversing removals. Cancelled or failed handoffs preserve eligible notices. Undo is disabled while account handoff blocks writes.
- Watchlist Undo restores the exact saved record and original order unless a newer re-addition supersedes it. Favorites Undo executes a confirmed server favorite write. History Undo deletes the local hide entry. Intervening same-item mutations prevent stale Undo operations from overwriting newer intent. Failed Undo retains a retryable error state. Explicit dismissal ends that Undo opportunity without reversing the removal.

## Saved Filters

**Saved filters** (`保存的筛选` in Simplified Chinese) stores device-local named library queries per Profile Scope in versioned `saved-browse.json` (`crates/jellypilot-core/src/saved_browse.rs`) using atomic replacement writes. Desktop and TV share this store. Android exposes no Saved Filters UI.

### Identity, validation, and limits

Saved filters enforce strict identity and validation rules:

- Each `SavedBrowseFilter` stores a monotonically increasing, never-reused `SavedBrowseId`, trimmed `name`, `ProfileScope`, exact `library_id`, `collection_type` (`movies`, `tvshows`, `mixed`, or `boxsets`), and display-only `library_name` snapshot. It also stores complete `BrowsePreferences` (sort, sort direction, played filter, Favorites filter, quality, country, and genre). Result items, credentials, page numbers, scroll offsets, Grid or List mode, and search input are never saved.
- Names are trimmed, nonempty, and 1 to 80 Unicode scalar characters with control characters rejected. Within each Profile Scope, uniqueness compares trimmed names using Unicode lowercase.
- Each Profile Scope holds at most 50 saved filters (`MAX_RECORDS_PER_SCOPE = 50`).
- Renaming keeps the existing `SavedBrowseId`. Validation or persistence failures preserve both the previous file and live snapshot. Account names and library IDs alone never establish ownership across scopes.

### Save, manage, apply, and modified state

Saved filters follow these management and application behaviors:

- Library Browse exposes **Save current filters**, which previews the target library and complete active conditions without modifying the current query.
- **Saved filters** in Desktop personal navigation lists all active-scope records in creation order (TV Mode omits `boxsets` records while leaving them intact in the shared store) with **Apply**, **Rename**, and **Delete** (affecting only the local definition).
- **Apply** takes a `SavedBrowseId` and operation token, refreshes active-account library shortcuts (preserving Jellyfin's `movies` and `tvshows` preset views so existing shadow library IDs remain valid alongside Mixed and Collections (`boxsets`) collection folders), and re-checks record and scope ownership after directory resolution. It then installs the route and full `BrowsePreferences` atomically, resets the viewport, and starts one new `BrowseSession` while cancelling the old query. It never briefly loads default preferences first.
- If a successful directory refresh cannot find that exact library ID and collection type, JellyPilot displays **This library is no longer available**. The record stays available for Rename or Delete without falling back to another library. A directory network failure offers **Retry**. Saved genre or country values remain active filters even when current facet options omit them, and zero results remain valid.
- Applied saved queries retain all conditions across Detail navigation and Desktop or TV switches. They bypass ordinary Desktop advanced-filter clearing and TV normalization without rewriting global browse defaults.
- Both Desktop and TV show all active conditions with per-field removal controls that reset each field to `BrowsePreferences::default()`. **Clear conditions** resets all fields to defaults while keeping the applied saved-filter context active.
- **Modified** compares current conditions against the applied baseline rather than setting a permanent dirty flag. Returning to the exact saved preferences clears the indicator. Editing a query never overwrites the stored filter, and saving edits requires a distinct name. Navigating explicitly to another ordinary library exits the saved-filter context and restores global defaults.
- Renaming an applied filter updates its visible name without changing the query or baseline. Deleting an applied filter (confirmed only after a successful read shows absence, never on storage failure) keeps the active query and baseline. The banner switches to **Deleted saved filters**, retains **Save current filters**, and omits the unavailable reapply action.
- Focus restoration uses stable record IDs. Saving returns focus to **Save current filters**, renaming returns to that record's **Rename** control, and deleting focuses a neighboring record's **Delete** control or **Back** when empty.

## UI Internationalization

### Embedded Fluent resources and boundaries

JellyPilot embeds Fluent translation resources (`fluent-templates`) inside the application binary for **English** (`en-US`) and **Simplified Chinese** (`zh-CN`). External language packs and runtime translation hot reload are not used.

- Coverage spans the entire application across Full and Control-Only modes. Translated areas include login, Sidebar, Video Home, Library Browser, Detail views, Personal Lists, Saved Filters, Now Playing, Settings, dialogs, tooltips, toasts, native tray menus, and app-generated errors.
- Reading-oriented counts (passing numeric arguments for Fluent plural selection) and reading-oriented durations are localized. Fluent bidirectional isolation applies to interpolated text. Clipboard copy always copies raw original addresses, paths, and diagnostic text.
- Server-provided media names, overviews, metadata requests, audio or subtitle preferences, and External MPV's own interface stay untranslated.
- Diagnostic event bodies, technical log details, support exports, UTC timestamps, playback timecodes, IEC byte units, and protocol tokens stay untranslated. Product and provider names (`JellyPilot`, `Jellyfin`, `Emby`, `MPV`), the brand-only native window title, and third-party font license agreements also stay untranslated.
- English (`en-US`) and core Simplified Chinese flows (language selector, login, Settings, primary playback controls, and critical feedback) must be complete. Missing non-core Chinese messages fall back to English and are distinguished from formatting defects via exact-language validation (`lookup_single_language`).

### System-language negotiation

`crates/jellypilot-core/src/locale.rs` owns `LanguagePreference` (`System` by default, or `Fixed(UiLanguage)`) persisted in `config.json`. Missing or invalid saved values recover safely to `System` without discarding other settings.

- **Follow system** persists as `"system"`, never as the language resolved on a previous run.
- System locale candidates are read in reported order at startup and whenever the user explicitly selects or reselects **Follow system**. No continuous OS locale-change watcher is promised.
- Pure negotiation strips valid POSIX `.encoding` suffixes, converts `_` to `-`, skips malformed tags, parses BCP 47 language, script, and region, and ignores locale extensions:

| Candidate or ordered preference list | Resolved locale |
| --- | --- |
| `en-US`, `en-GB`, or any other `en` tag | `en-US` |
| `zh-Hans` with any region | `zh-CN` |
| `zh`, `zh-CN`, or `zh-SG` without explicit script | `zh-CN` |
| `zh-TW`, `zh-HK`, `zh-MO`, `zh-Hant`, or `zh-Hant-CN` | Not Simplified Chinese. Continues to next system candidate. |
| `zh-TW`, then `en-US` | `en-US` |
| `fr-FR`, then `zh-CN` | `zh-CN` |
| `C`, `POSIX`, or no supported candidate | `en-US` |

Only the resolved supported tag (`en-US` or `zh-CN`) reaches the Fluent loader so generic range negotiation cannot override the script policy. Users can always pick **简体中文** explicitly on any system.

### Selector access, live switching, and language-only commit

The language selector appears before sign-in on the Login screen and inside Settings under **Appearance**. Both edit the same device-level preference and display language self-names (**English** and **简体中文**) so users can recover from an unreadable selection.

- Domain and application state keep typed error and operation data until rendering rather than storing pre-translated strings. Manual switching updates all visible views, cached app-owned labels, retained dialogs, feedback, and native tray menus immediately. Switching never restarts the app, interrupts playback or login, clears inputs, or extends existing toast timers.
- Saving a language selection uses a language-only live commit. Persistence reads the current disk file and writes only the updated language field while keeping unrelated disk edits intact. The runtime updates only the language field in its live snapshot without adopting unrelated disk edits or triggering App Mode or playback side effects. Other settings saves preserve pending disk language values without importing them into the live snapshot.
- Failed preference persistence retains the previous live preference and locale and shows a localized persistence error.
- Reselecting **Follow system** always re-evaluates current system candidates even when the persisted preference did not change.

### Bundled font support

Both `Manrope V5` and `MiSans VF` load unconditionally in either UI Language so mixed Chinese and English text shapes cleanly regardless of the selected interface language. Exact font files, semantic weights, fallback configuration, and required software attributions are specified in [design system typography](../design-system.md#typography).
