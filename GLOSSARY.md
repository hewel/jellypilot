# JellyPilot domain glossary

JellyPilot is a Jellyfin and Emby client that acts as a controllable Playback Target, browses video libraries, and plays direct media through MPV. Use these exact terms in specifications, code comments, tests, and issue titles.

## Connection and authentication terms

### Server URL

The base address of one Jellyfin or Emby server that JellyPilot connects to. A user supplies a known Server URL before authentication starts.

Avoid: server discovery, server selection.

### Login Method

One user-selectable way to authenticate to a known Server URL. JellyPilot exposes Quick Connect and Password Login.

Avoid: account type, server type.

### Quick Connect

A Jellyfin authentication flow where JellyPilot displays a short code for approval in another signed-in Jellyfin client. Quick Connect is the default Jellyfin Login Method against a known Server URL.

Avoid: discovery, pairing, device link.

### Quick Connect Request

A user-started login attempt against a known Server URL that returns a short approval code. While a Quick Connect Request waits for approval, its Server URL stays fixed until the user cancels the request.

Avoid: auto-started login, background pairing.

### Quick Connect Code

The short server-issued code that JellyPilot displays during a Quick Connect Request.

Avoid: pairing code, device link code.

### Quick Connect Approval

The moment a signed-in Jellyfin user authorizes the displayed Quick Connect Code. JellyPilot polls for approval automatically after showing the code.

Avoid: manual confirmation.

### Quick Connect Failure

An unsuccessful Quick Connect Request caused by expiration, denial, or server rejection. After a Quick Connect Failure, JellyPilot stays in the Quick Connect flow until the user retries or chooses Password Login.

Avoid: automatic password fallback.

### Password Login

An authentication method where the user signs in to a known Server URL with a username and password. Password Login is the fallback method for Jellyfin and the only method for Emby.

Avoid: remembered password.

### Login Prefill

Remembered unauthenticated login inputs, such as Server URL and username, that speed up Password Login. Login Prefill never stores a password and is separate from a Saved Service Profile.

Avoid: Saved Service Profile, remembered password.

### Saved Service Profile

An authenticated media-server account stored on this device so JellyPilot can reconnect without asking the user to sign in again. Both Quick Connect and Password Login create a Saved Service Profile. JellyPilot keeps at most one active profile at a time.

Avoid: remembered password.

### Profile Scope

The tuple of media-server provider, normalized Server URL, and server user ID that owns one user's data in JellyPilot. Display names do not identify a Profile Scope. The same user ID on two different servers belongs to two different scopes.

Avoid: username as account identity, server name as account identity.

### Profile Switch

Replacing the active media-server connection with another authenticated Saved Service Profile. JellyPilot validates the target profile before replacing the current connection. A successful Profile Switch ends the active Playback Session, while a target authentication failure leaves the current connection and Playback Session unchanged.

Avoid: parallel server connection, App Mode switch.

### Startup Auto Login

The preference to restore the last successfully activated Saved Service Profile when JellyPilot launches. Startup Auto Login is distinct from network reconnection of an active Playback Target.

Avoid: network auto-reconnect, first saved account.

### Disconnect

Ending the current live media-server connection while keeping all Saved Service Profiles on this device for later reconnect.

Avoid: Sign Out, clear session.

### Sign Out

Deleting one selected Saved Service Profile and its credentials from this device, and ending the live connection if that profile is active. Other Saved Service Profiles stay untouched. Deleting the selected profile's local Watchlist is a separate opt-in choice.

Avoid: temporary disconnect, server account deletion, server-side token revocation.

## Playback and engine terms

### Playback Target

The JellyPilot installation as it appears to media-server clients when users choose where media should play. The configured device name identifies the Playback Target.

Avoid: generic app instance.

### Remote Controller

The Android interface for choosing one server-authorized Playback Target and sending playback commands through the current media server. Selecting a remote target never redirects ordinary local Play actions.

Avoid: pairing service, remote login, local player.

### Playback Session

One active presentation of a media item through a desktop Playback Backend or Android MPV Playback.

Avoid: player process, transcode job.

### Playback Backend

The saved desktop choice between Embedded MPV Playback and External MPV Playback. Embedded MPV Playback is the default on Linux and an explicit opt-in on Windows. External MPV Playback is the default on Windows and macOS and an explicit option on Linux. Changing the Playback Backend takes effect on restart and is independent of App Mode.

Avoid: renderer preference, App Mode.

### Embedded MPV Playback

Playback drawn inside the JellyPilot window on Linux or Windows through the pinned host-enabled `libmpv` build and an application-owned baseline configuration. Embedded MPV Playback is isolated from the user's standalone MPV configuration.

Avoid: external player window, zero-copy guarantee, hardware-decoding guarantee, system libmpv.

### External MPV Playback

Playback presented by a standalone `mpv` executable controlled over JSON IPC. External MPV Playback leaves the user's `mpv.conf`, custom scripts, and shaders in charge.

Avoid: Embedded MPV, libmpv.

### HDR Output

The saved desktop preference (`Auto`, `On`, or `Off`) that controls whether Linux Wayland Embedded MPV Playback outputs HDR10 PQ when the presentation chain accepts PQ signaling. `Auto` enables HDR10 only for HDR sources, `On` keeps HDR10 active whenever PQ signaling is accepted, and `Off` stays in SDR.

Avoid: display HDR mode, video-region-only HDR, External MPV HDR.

### Interface Rendering Backend

The graphics backend that draws the JellyPilot user interface, separate from the Playback Backend that decodes and presents media. Saved changes apply on the next full restart, while the reported current backend reflects the initialized compositor for the running process.

Avoid: player renderer, playback decoder.

### Android MPV Playback

Playback presented inside the Android client while the app is visible and the device is unlocked. Leaving the playback screen ends the Playback Session. Hiding the app or locking the device pauses playback, and returning never resumes playback automatically.

Avoid: desktop Playback Backend, background playback, picture-in-picture.

### Local Playback Recovery Point

A device-local record of the media item and last observed position for an interrupted Android Playback Session within one Profile Scope. It is separate from server progress and Watch History. Explicit stop, natural end of playback, successful Profile Switch, and Sign Out clear it.

Avoid: offline media, server resume position, permanent viewing history.

### Restore Local Playback

The explicit user action that resumes an interrupted Android item from its Local Playback Recovery Point. It uses the local position without automatically merging with server Continue Watching progress.

Avoid: Startup Auto Login, automatic playback, Continue Watching.

### Provider Transcode

Media conversion performed by the connected Jellyfin or Emby server. JellyPilot plays the direct or original source and never requests a Provider Transcode.

Avoid: local playback conversion.

### Direct Playback

Starting playback immediately when the user activates Play, Resume, or Play from beginning without showing a pre-playback track picker. JellyPilot passes null audio and subtitle indices so the backend resolves series preferences, global language order, and file defaults. Users switch tracks from Now Playing after playback starts.

Avoid: track chooser dialog, pre-playback modal, stream picker.

### Now Playing

The user-facing playback status for the active Playback Session, which can display transport controls before full server metadata arrives. Its Favorites button targets the currently playing movie or, for an episode, the parent series, independently of the Featured Item.

Avoid: MPV state, playback session internals.

### Viewing Queue

A temporary, device-local ordered list of movies and episodes waiting to play within one Profile Scope. It is separate from the current-season episode list, Watchlist, and server playlists.

Avoid: episode list, Watchlist, playback history.

### Seek Preview

A preview frame for a candidate timeline position shown with timestamp and chapter labels while inspecting the playback timeline without seeking. Server Trickplay images take priority. Seekable sources may use independent on-demand decoding when Trickplay is unavailable, while nonseekable streams keep time and chapter hints.

Avoid: Episode Still, playback seek, Provider Transcode.

### Intro Skipper

The playback feature that skips server-published intro and credit ranges from Jellyfin native media segments, including segments populated by the Intro Skipper plugin. Each range is independent even when several share a type. Recap, preview, commercial, and unknown segments are excluded.

Avoid: media segment skipping, chapter skipping, generic skip markers.

### Automatic Intro Skip

Advancing playback past an Intro Skipper range without confirmation after the observed position enters that range. Each fetched range triggers at most one automatic seek attempt per Playback Session even if that seek fails. Desktop automatic skipping is silent. Android offers an 8-second Undo action that returns to the prior position and switches that session to Manual.

Avoid: pre-skip confirmation, countdown.

### Manual Intro Skip

Advancing playback past an Intro Skipper range only when the user activates its skip action. On desktop, the skip prompt stays available while playback remains in that range unless used or dismissed, and reappears on re-entry.

Avoid: Automatic Intro Skip, next episode command.

### Credit Skip

Advancing playback past an Intro Skipper credit range. Credit Skip seeks to the range end and relies on natural end of playback to trigger next-episode progression.

Avoid: next episode command, outro button.

### Intro Skipper Setting

The global user preference for Intro Skipper. Desktop offers Automatic (default) or Manual. Android stores Automatic, Manual, or Off as its starting preference, and its in-player toggle affects only the current session.

Avoid: automation, plugin install state, server setting.

### Series Intro Skipper Preference

A saved desktop Automatic or Manual override for one series within one Profile Scope. Only values different from the global Intro Skipper Setting persist as overrides. Picking the global value or changing the global setting to match an override clears the override.

Avoid: global setting, current-episode-only toggle, server-side preference.

## Shell, browsing, and media terms

### App Mode

The saved desktop operating mode: Full or Control-Only. App Mode determines which windows and screens exist and switches live from Settings without restarting JellyPilot or stopping the active Playback Session.

Avoid: view preference, layout setting, window profile.

### Control-Only Mode

The low-overhead desktop media-controller App Mode. It displays a fixed-size window (preferring 480 by 760 pixels, bounded to the monitor) centered on Now Playing, login flows, and the Settings Modal, alongside the system tray and remote Playback Target. Entering Control-Only Mode drops Library Browser state.

Avoid: mini player, compact view, floating widget.

### TV Mode

The living-room PC presentation of the desktop client, separate from Android TV. TV Mode is independent of App Mode and Playback Backend: entering it activates fullscreen Full-mode capability without overwriting the saved App Mode, and exiting it restores the prior desktop window geometry and active Playback Session.

Avoid: Android TV, big picture mode, separate TV app, TV App Mode.

### Background Residency

The desktop state where the main window is closed while the system tray and remote Playback Target stay alive. Background Residency is distinct from App Mode and from Quit Application.

Avoid: quit, minimize, Control-Only Mode.

### Quit Application

Ending the JellyPilot process cleanly, including any active Playback Session and live media-server connection. Closing the main window does not trigger Quit Application when a usable system tray exists.

Avoid: close window, Disconnect, Sign Out.

### Sidebar

The left navigation column of the authenticated desktop Full-mode window. It contains Video Home, Personal Lists, video libraries, search, and account controls. Narrow windows collapse the Sidebar to icons. Control-Only Mode has no Sidebar.

Avoid: navigation rail, app drawer, floating controls.

### Account Popover

The Sidebar panel for inspecting the active connection and saved accounts, switching profiles, adding a login, disconnecting, and signing out. Control-Only Mode exposes the same account actions inside Settings.

Avoid: server cluster, member directory.

### Settings Modal

The closable desktop settings overlay centered over the current window in every window size and App Mode. It is never a navigation stack destination.

Avoid: settings page, settings destination, drawer.

### UI Language

The language used for JellyPilot-owned interface text on desktop and Android, including tray menus. UI Language is independent of media-server metadata language and audio or subtitle track preferences.

Avoid: subtitle language, metadata language, MPV language.

### UI Language Preference

The saved choice to follow system language preferences or lock one UI Language. Changing it applies live without restarting JellyPilot or interrupting playback or login.

Avoid: system locale override.

### Library Browser

The authenticated Full-mode area for browsing video libraries, opening item details, starting Direct Playback, and running User Data Actions.

Avoid: full media-server replacement.

### Video Home

The Library Browser landing view built from live server rows: Continue Watching, Next Up, latest library rows, and library shortcuts. Video Home belongs to the active Profile Scope and is not cached offline.

Avoid: dashboard mock data.

### Featured Item

The item displayed in the Video Home hero. Selecting a Featured Item neither starts playback nor removes its card from home rows. Playback targets the Featured Item, while Favorites and Watchlist target the movie itself or an episode's parent series.

Avoid: playback queue item, exclusive resume entry.

### Hero Selection Rail

The manual row of image cards used to choose the Featured Item without starting playback. Candidates place Continue Watching before Next Up, include each series at most once with resumable items preferred, and fall back to latest home content only when both continuation sources are empty.

Avoid: playback queue, Continue Watching.

### Continue Watching

The Video Home row of unfinished movies and episodes with a valid resume position. Activating a card resumes that item directly, even when that item is also the Featured Item.

Avoid: Next Up, hero selection.

### Next Up

Server-supplied episode continuation suggestions for the current Profile Scope. Suggestions can include resumable episodes, so Next Up and Continue Watching can overlap.

Avoid: discovery recommendations, guaranteed zero-progress episodes.

### Collection

A media-server-managed `BoxSet` container (from a `boxsets` library) that groups direct member items such as movies, series, episodes, or nested collections in server-defined display order. A Collection is non-playable and distinct from Personal Lists (Watchlist, Favorites, Watch History) and Saved Filters.

Avoid: Personal Lists, Watchlist, playlist.

### Personal Lists

The Library Browser destination (labeled "个人列表" in Simplified Chinese) that shows Watchlist, Favorites, and Watch History as separate sections for the current Profile Scope.

Avoid: cross-server collection, merged favorite and watchlist state.

### Favorites

Server-owned liked movies, series, and episodes shared across clients for the active server user. Favorites are independent of Watchlist membership and watched status.

Avoid: Watchlist, planned viewing.

### Watchlist

A device-local viewing plan stored per Profile Scope (labeled "稍后观看" in Simplified Chinese). Entries remain until explicitly removed, including after viewing or when an item becomes unavailable on the server.

Avoid: Favorites, unwatched filter, cross-device list.

### Watch History

The current server user's movies and individual episodes marked played or available to resume, sorted by latest recorded playback time. Each item appears once.

Avoid: navigation history, per-play event log, viewing plan.

### Watch History Removal

Hiding one movie or episode from Watch History on this device for its Profile Scope without changing Played status or server history. Undo restores visibility immediately. On desktop, hiding persists across restarts until a strictly newer server playback timestamp or a new local Playback Session is observed.

Avoid: clear playback progress, mark unplayed, delete server history.

### Saved Filters

A named set of library filter and sort conditions stored on this device for one Profile Scope (labeled "保存的筛选" in Simplified Chinese). Applying Saved Filters queries current matching items from that same library.

Avoid: saved media list, server playlist, frozen search results.

### Media Specifications

Read-only file-level facts about the first media source of a movie or episode, covering video format and available audio and subtitle tracks. Media Specifications describe the media file rather than a whole series, active session tracks, or display capabilities.

Avoid: playback statistics, playback preferences, series-wide quality.

### User Data Action

A user-scoped Jellyfin or Emby write mutation such as favorite, unfavorite, mark played, or mark unplayed. Visible Library Browser state updates only after the server confirms the mutation.

Avoid: optimistic toggle, local-only media state.

### Library Image

Any still image displayed for media content in the Library Browser, including portrait posters, Episode Stills, Backdrops, and Title Logos.

Avoid: poster as the umbrella term, thumbnail.

### Library Image Cache

A best-effort disk cache of origin-encoded Library Image bytes shared across Saved Service Profiles that point to the same server. It never stores decoded images and is never an offline source of truth.

Avoid: image optimizer, offline artwork library, profile cache.

### Library Image Raster

An in-memory, display-sized RGBA decode of a Library Image on desktop, keyed by its image reference and size class. Library Image Rasters are never written to disk.

Avoid: texture, transformed cache variant, decoded cache entry.

### Episode Still

An episode's Primary Library Image, showing a landscape frame from that episode. Episode cards in Continue Watching and Next Up prefer the Episode Still and fall back sequentially to episode Thumb, series Thumb, and series Backdrop. Portrait poster slots never use Episode Stills.

Avoid: screenshot, episode thumbnail as the preferred card image.

### Title Logo

A transparent Logo-type Library Image for a movie or series. Heroes display the Title Logo with an alpha-baked drop shadow and area-normalized sizing, falling back to a text headline when no logo exists. Episode detail heroes show the parent series Title Logo alongside the episode title.

Avoid: poster substitute, watermark, app icon.

### Diagnostics

The user-facing support view and standalone `jellypilot-diagnostics` tool that inspect sanitized runtime events, local configuration, playback prerequisites, and opt-in MPV player logs for both Embedded MPV Playback and External MPV Playback. Diagnostics never expose secrets or arbitrary developer console output.

Avoid: frontend logs, debug console, telemetry.

## Boundary examples

These question-and-answer pairs clarify common term boundaries.

- **Can Quick Connect find a Jellyfin server?** No. The user enters the Server URL first, then starts a Quick Connect Request against that server.
- **Does a failed Profile Switch stop the active movie?** No. JellyPilot validates the target profile first and leaves the active connection and Playback Session running if validation fails.
- **Does switching to Control-Only Mode change the active account?** No. App Mode switches keep the active profile and Playback Session.
- **Is TV Mode a separate client or an App Mode?** Neither. TV Mode is a living-room presentation of the desktop client that leaves the saved App Mode unchanged and is separate from Android TV.
- **Does finishing a movie remove it from Watchlist?** No. Watchlist stays under manual control until the user removes the entry.
- **Does Credit Skip launch the next episode directly?** No. Credit Skip seeks to the end of the credit range so normal end-of-file progression handles the next episode.
- **Does the Library Image Cache save decoded RGBA rasters?** No. The disk cache stores only origin-encoded response bytes. Decoded Library Image Rasters live only in memory.
