# JellyPilot design system

JellyPilot uses a desktop-first native design system built for iced in `clients/desktop/crates/jellypilot-ui`. Design tokens live in `clients/desktop/crates/jellypilot-ui/src/tokens.rs` (`TOKENS`, `DARK_PALETTE`, and `LIGHT_PALETTE`), variant enums live in `clients/desktop/crates/jellypilot-ui/src/variants.rs`, and widget styles live under `clients/desktop/crates/jellypilot-ui/src/widgets/` and `clients/desktop/crates/jellypilot-ui/src/overlay/`. Views in `clients/desktop/crates/jellypilot-iced/src/app/view/` compose those pieces and never construct ad-hoc `Color` values outside `jellypilot-ui`.

Related reference documents cover domain terms in [GLOSSARY.md](../GLOSSARY.md) and account behavior in [browsing and accounts](specs/browsing-and-accounts.md). Playback contracts live in [playback and engine](specs/playback-and-engine.md), television rules in [TV mode](specs/tv-mode.md), and mobile rules in [Android](specs/android.md).

## Core rules

The design system enforces these baseline constraints across all desktop screens:

- Ordinary backgrounds are flat, solid, and opaque. Charcoal dark mode holds 4% to 7% lightness rather than pure black.
- Visual separation relies on whitespace first and the two shell hairlines second. Blanket element framing and decorative tinted borders are prohibited.
- Status displays combine text and icons rather than relying on color alone.
- Missing artwork, unavailable playback progress, and absent media facts remain explicit rather than fabricated.
- Normal text (`heading` through `metadata`) meets a minimum 4.5:1 contrast ratio on its theme canvas. Large text and meaningful icons meet at least 3:1.
- Translucent panels without blur are prohibited. Text placeholders, text selection fills, and disabled alpha values are not panels.
- Controls never draw white hover overlay rectangles or gain elevation shadows on hover. Hover feedback changes the control fill and content color directly.
- Linux graphics recovery renders inside the ordinary application shell rather than a standalone error dialog. Sign-in and browsing stay usable, and switching to External MPV remains an explicit one-launch choice.

## Android phone surfaces

Android calibrates the bundled fonts independently. In Manrope V5 / MiSans VF `wght` values, phone popup sheet and player panel titles use 300/270 at 20/24 sp, lighter than regular text (400/330). Poster titles use regular at 14/20 sp, captions and navigation labels at 12/16 sp. Section headings (18/24 sp) and unselected player options use 400/360, actions use 450/430, and page titles (24/32 sp) and selected player options use 480/430. The selected destination changes icon silhouette and color, not text weight.

- Keep 16 dp page margins, 12 dp gaps and corners on artwork, and 48 dp minimum interaction targets. Let text wrap and move controls to a new line before reducing target sizes.
- On phones and tablets, Home and Detail artwork fills the pane to the top edge. Across the lower 55%, increase blur from 0 to 20 dp, building more quickly at first and easing toward the bottom. Keep the top sharp and apply no grain. Static episode previews use the same Hero. Titles, logos, controls and shelf cards stay sharp.
- At 600 dp of window width the floating capsule becomes a left rail. Both use filled active icons and outline inactive icons. Wide Home shelves fit whole columns to the available width and font scale, with 24 dp gutters and 16 dp gaps. Limit wide Hero copy and actions to 560 dp. On wide Series Detail, let the episode list and preview scroll independently in a 42:58 split.
- In dark mode, fade the Hero to the dark canvas behind white text and controls. In light mode, confine the dark title shadow to the middle of the lower artwork behind white titles, metadata and track controls. A diagonal reflection and poster-tinted mist lift the play row onto a light surface, with frosted Favorite and Watchlist buttons and dark pager dots. Continue the mist without a gap into the first Home shelf or through Detail watch status and synopsis, dissolving to `#FBFCFD`. When the synopsis is absent, finish the fade in watch status or the season picker.
- The primary playback action shows resume progress without obscuring its label. Read-only media facts stay visually separate from the audio and subtitle controls.
- The floating navigation bar is a single capsule, 62 dp high at normal text size, 16 dp from each side and at least 26 dp above the bottom of the window. Narrow windows and enlarged text use 12 dp margins. Enlarged labels have at least 76 dp of bar height and can take unequal widths. Use 24 dp icons and a 3 dp label gap.
- Keep the capsule matte: a uniform 1 dp rim at 6% `onSurface`, no highlights or refraction, and a 10 dp shadow offset 3 dp downward (20% black in dark mode, 8% `onSurface` in light mode). Ease the page fade gently at both ends, reaching the solid canvas only at the window edge.
- Starting 16 dp above the capsule, soften the page across the full window width. Increase the radius quadratically from 0 to 22 dp at the bottom edge, including the gesture area. Start the color fade at the capsule's top edge. The capsule adds 10 dp of blur and subtle grain (2.5%). Keep icons, text and the system gesture handle sharp.
- Use 88% graphite (`#14161E`) with `#ADB4FF` selected and `#C8CAD4` inactive in dark mode. Use 92% soft white (`#FBFCFD`) with `#4338CA` selected and `#344259` inactive in light mode. Solid variants use `#20222B` and white. Keep both navigation blur layers out of the video player, its panels, and the tablet rail.

Ease scrims smoothly at both ends. The Hero's top shade fades from 58% black to clear over 144 dp. In dark mode, begin the lower fade 112 dp above the copy and reach the canvas at the bottom. In immersive light mode, fade from 52% black behind the status icons to clear 12 dp below the status bar.

Phone and tablet browsing sheets rise from the bottom without a card edge or drag handle. Dim the full page, including the floating bar or rail, uniformly over the blur (38% in dark mode, 20% in light mode). Keep the fade full-width and center the sharp header and controls in a column no wider than 520 dp. Begin 56 dp above the header. Over 148 dp or the sheet height, whichever is shorter, increase blur from 0 to 16 dp and fade in `#0A0B10` to 82% in dark mode or the light canvas to 92% in light mode. Hold both steady below the fade. Without blur, fade to a solid canvas over the same distance. Mark the selected row with a subtle fill and a bare 18 dp check in `#ADB4FF` (secondary in light mode).

See [Android phone navigation and browsing](specs/android.md#phone-navigation-and-browsing) for platform fallbacks and behavior.

The Android launcher uses the application icon from `assets/icons` with a full-bleed graphite background, a shadowed color mark, and a separate shadow-free silhouette for themed icons. The launcher supplies the outer mask.

### Android player

Phones and tablets share the same controls, gestures and video effects. Use 16 dp horizontal gutters, increasing to 24 dp at a window width of 960 dp. Reflow controls in windows narrower than 560 dp, shorter than 320 dp or at font scales above 1.3.

- Use the full window, including the camera cutout area. Center the transport, timeline and gesture zones on the video axis. Do not add cutout clearance to either side of the player.
- With Full controls visible, apply a 19% dark veil. Ease the top shade from 68% to clear over 128 dp. Ease the bottom shade from clear to 84% over the height of the bottom controls plus 96 dp (at least 216 dp). Never blur player video. Video and subtitles stay sharp beneath controls and panels.
- Use 52% white with a 1 dp rim of 24% white for the 64 dp play/pause disc and 48 dp Skip and Undo discs. Optically center each glyph and knock it out so the video shows through. Flank play/pause with 48 dp seek discs filled with 52% `#090A0F` and edged with a 1 dp rim of 13% white. Center each seek icon by its circular arrow arc.
- Place the title and track actions above the timeline. Equal-width time labels flank the 4 dp gradient rail. Center its 12 dp white thumb on the rail in a 48 dp touch target.
- Use 24 dp icons in 48 dp targets for settings, episodes, audio and subtitles. Keep the bottom actions 8 dp apart. Use icons for adjacent episodes, skip, undo and reset. Pair icons with values for levels, speed, zoom, subtitle size and timing. Keep text for named choices, hints and screen readers.
- Align the 23 dp touch lock with the transport, 24 dp from the left edge, moving it into the top row when controls reflow. A closed lock uses only a local radial shade; a 3 dp progress arc traces the hold to unlock.
- Landscape panels are frameless. Replace the top and bottom gradients with a trailing shade that spans the column width plus 240 dp, capped at the window width. Ease to 88% dark over the first 72% of the shade and hold to the edge. Inset the column 16 dp from that edge. Use a 340 dp column, widening to 380 dp at 960 dp. Center short lists vertically.
- In portrait or square windows, center the same content in a frameless bottom sheet up to 520 dp wide over the 19% veil. Start the full-width fade 56 dp above the header and ease to 92% `#0A0B10` over 148 dp or the sheet height, whichever is shorter.
- Keep the header, episode navigation and subtitle actions outside scrolling lists. Mark selections with a subtle fill, `#ADB4FF` text and a check icon. Anchor the local Skip and Undo shade to the upper trailing corner when above transport and the lower trailing corner otherwise.
- Double taps use a dark arc on the active side. Brightness and volume follow edge scales; seeking uses a borderless ruler. Speed and zoom appear at the top. Keep passive feedback clear of the bottom subtitle lane.
- **Picture zoom** is a nested single-selection list. Show the active mode in its parent row, or the percentage with no preset checked during manual zoom. **Subtitle size** has a marked default at 100%, a live percentage, and a reset action. **Subtitle timing** uses a separate 0.1-second scale.

## Color tokens

The palette pairs a Neon Indigo brand accent (`#6366f1`) with Charcoal (dark) and Light Clean (light) theme systems. Filled primary actions use dedicated `action` roles (`#4f46e5`, `#5b55e7`, and `#4338ca`) in both themes, independent of the `primary` accent. Brand identity, playback progress bars, on-state switch tracks, and non-primary keyboard focus rings use `primary`. Active and selected accent text uses `secondary` (`#818cf8` in dark mode and `#4f46e5` in light mode) rather than `primary`.

Dark mode uses bright 400-series status colors. Light mode drops status colors to 700-series tones so text and icons maintain the 4.5:1 contrast floor on the light canvas.

### Semantic colors

`SemanticColors` in `clients/desktop/crates/jellypilot-ui/src/tokens.rs` defines the complete color token contract:

| Token | Dark mode | Light mode | Role |
| --- | --- | --- | --- |
| `action` | `#4f46e5` | `#4f46e5` | Filled primary button default fill |
| `actionHover` | `#5b55e7` | `#5b55e7` | Filled primary button hover fill |
| `actionPressed` | `#4338ca` | `#4338ca` | Filled primary button pressed fill |
| `onAction` | `#ffffff` | `#ffffff` | Icon, label, and focus ring color on primary buttons |
| `primary` | `#6366f1` | `#6366f1` | Brand identity, progress fill, active switch track, and focus ring |
| `onPrimary` | `#ffffff` | `#ffffff` | Content on `primary` fills and active switch knobs |
| `primaryContainer` | `#1a1b37` | `#e0e2ff` | Active pill, active segment, and selected Settings navigation fill |
| `onPrimaryContainer` | `#e0e2ff` | `#1f2152` | High-contrast content on `primaryContainer` |
| `secondary` | `#818cf8` | `#4f46e5` | Active accent text and icons on `primaryContainer` |
| `onSecondary` | `#0b0a24` | `#ffffff` | Content on `secondary` fills |
| `secondaryContainer` | `#18192f` | `#e8e8f9` | Active `Secondary` switch-group chip fill |
| `onSecondaryContainer` | `#818cf8` | `#4f46e5` | Active `Secondary` switch-group content |
| `background` | `#0a0b0e` | `#fbfcfd` | Window `Canvas` background |
| `onBackground` | `#ffffff` | `#0f172a` | Primary content on `background` |
| `surface` | `#15161c` | `#ffffff` | Settings content background and light Account Popover fill |
| `onSurface` | `#ffffff` | `#0f172a` | Primary content on elevated panels and text fields |
| `surfaceVariant` | `#1b1d26` | `#e5eaf1` | Settings left navigation pane fill |
| `onSurfaceVariant` | `#a1a1aa` | `#64748b` | Secondary icons and labels on variant containers |
| `surfaceTint` | `#6366f1` | `#6366f1` | Theme tint identifier |
| `surfaceContainerLowest` | `#0e0f14` | `#fafafa` | `Block` fill for docked non-Sidebar regions |
| `sidebarBg` | `#0f1016` | `#fafafa` | Docked full and compact Sidebar fill |
| `surfaceContainerLow` | `#121318` | `#f1f5f9` | Resting skeleton tone and quiet inset account rows |
| `surfaceContainer` | `#191a21` | `#e9edf2` | Pressed tonal control fill and dark Account Popover fill |
| `surfaceContainerHigh` | `#20222b` | `#e2e8f0` | `Raised`, `Floating`, `Dialog`, field rest, and tonal control rest fill |
| `surfaceContainerHighest` | `#2a2d38` | `#d3dae4` | Tooltip fill and off-state switch track |
| `control` | `#1c1d22` | `#f1f5f9` | `Text` button hover fill and disabled control or field fill |
| `controlHover` | `#292a31` | `#e2e8f0` | Tonal hover fill, `TonalActive` fill, and focused field fill |
| `onControl` | `#e5e5e5` | `#334155` | Tonal control rest content and light off-state switch knob |
| `onControlHover` | `#ffffff` | `#0f172a` | Tonal hover and `TonalActive` content |
| `outline` | `#52525b` | `#94a3b8` | Hovered or dragged scrollbar thumb |
| `outlineVariant` | `#23262b` | `#e7ecf3` | Shell hairlines, floating-layer 1 px edges, and resting scrollbar thumb |
| `borderSubtle` | `rgba(255, 255, 255, 0.08)` | `#e7ecf3` | Quiet 1 px structural edge on tonal controls, pills, fields, and Settings |
| `imageOutline` | `rgba(255, 255, 255, 0.10)` | `rgba(255, 255, 255, 0.10)` | 1 px image-local outline overlaid on artwork and avatars |
| `tertiary` | `#34d399` | `#047857` | Healthy and ready status content |
| `onTertiary` | `#001f16` | `#ffffff` | Content on `tertiary` fills |
| `tertiaryContainer` | `#06382a` | `#d1fae5` | Success status tag fill |
| `onTertiaryContainer` | `#a7f3d0` | `#065f46` | High-contrast content on `tertiaryContainer` |
| `warning` | `#fbbf24` | `#b45309` | Ratings, degraded state, and retryable warning content |
| `onWarning` | `#2a1a00` | `#ffffff` | Content on `warning` fills |
| `warningContainer` | `#3f2e08` | `#fef3c7` | Warning status tag fill |
| `onWarningContainer` | `#fde68a` | `#92400e` | Star glyph color in rating badges and warning container text |
| `error` | `#ff6b7a` | `#4b1119` | Failure content, destructive actions, and invalid field border |
| `onError` | `#330006` | `#ffd9de` | Content on `error` fills |
| `errorContainer` | `#4b1119` | `#ffd9de` | Error status tag and error toast fill |
| `onErrorContainer` | `#ffd9de` | `#4b1119` | Content on `errorContainer` |
| `favorite` | `#f87171` | `#e11d48` | Active favorited heart icon |

### Text hierarchy

`ThemePalette.text` defines five semantic rungs resolved per mode:

| Rung | Dark mode | Light mode | Contrast floor | Use |
| --- | --- | --- | --- | --- |
| `heading` | `#ffffff` | `#0f172a` | 4.5:1 minimum | Page titles, item names, and primary values |
| `secondary` | `#f4f4f5` | `#1e293b` | 4.5:1 minimum | Cast and genre values, important subtitles, and setting labels |
| `body` | `#d4d4d8` | `#475569` | 4.5:1 minimum | Overviews, descriptions, and reading text |
| `metadata` | `#a1a1aa` | `#64748b` | 4.5:1 minimum | Labels, years, timestamps, captions, and empty-state copy |
| `muted` | `#71717a` | `#94a3b8` | Exempt | Auxiliary hints, placeholders, device IDs, and disabled text only |

Required information never uses `muted`.

### Artwork progress tracks

Image-local playback strips keep fixed white tracks in both themes paired with `primary` played fill:

- `POSTER_PROGRESS_TRACK` uses white at 18% alpha over a 10 px native artwork blur.
- `LANDSCAPE_PROGRESS_TRACK` uses white at 24% alpha without blur.

## Surface roles, borders, and shadows

Every container resolves through `SurfaceVariant` in `clients/desktop/crates/jellypilot-ui/src/widgets/container.rs`. All five base roles are 100% opaque. Rounded containers apply `SURFACE_SMOOTHING` (`0.6`), while square containers (`Canvas` and `Block`) use `0.0`.

### Surface roles

| Role | Background | Radius | Border | Shadow | Use |
| --- | --- | --- | --- | --- | --- |
| `Canvas` | `background` | `none` (0 px) | None | `none` | Window root, page content, and whitespace-separated inline sections |
| `Block` | `surfaceContainerLowest` | `none` (0 px) | None | `none` | Docked blocks such as the footer player bar (Sidebar overrides fill to `sidebarBg`) |
| `Raised` | `surfaceContainerHigh` | `lg` (8 px) | None | `raised_high` | Standalone floating login card |
| `Floating` | `surfaceContainerHigh` | `lg` (8 px) | 1 px `outlineVariant` | `raised_high` | Layered popovers, modal cards, toasts, and floating prompts |
| `Dialog` | `surfaceContainerHigh` | `x2l` (20 px) | 1 px `outlineVariant` | `raised_high` | Large outlined dialog cards (Settings and Account Popover keep scoped 16 px radii) |

Inline content such as Home sections, episode rows, Settings groups, and saved login lists sits directly on `Canvas` or the Settings `surface` without nested card chrome. Skeleton placeholders animate between `surfaceContainerLow` and `surfaceContainerHigh` with radius `lg` (8 px), no border, and no shadow.

### Shell hairlines and border widths

`clients/desktop/crates/jellypilot-iced/src/app/view/shell.rs` draws two explicit 1 px `outlineVariant` divider containers:

1. A vertical hairline separating the Sidebar from the main content region.
2. A horizontal hairline above the docked footer player bar.

Border width encodes persistence across the desktop UI:

- 1 px marks persistent structural or functional state. This covers shell dividers, `Floating` and `Dialog` edges, scoped Sidebar and Account Popover outlines, quiet tonal edges (`borderSubtle`), focused fields (`primary`), and invalid fields (`error`).
- 2 px is reserved exclusively for transient keyboard-only button focus rings.

### Opaque preblended border workaround

When a control requires the look of a translucent outline without true border alpha, compute an opaque preblended color against the intended reference backing color.

```text
	result = opacity * foreground + (1 - opacity) * backing
```

Render `result` with alpha `1.0` through semantic tokens and Catalog styles. Compute separate values for light mode, dark mode, and hover or pressed backing changes rather than placing literal grays in views.

This workaround is an approximation only. It does not reproduce transparency over changing artwork, gradients, or blur, and it never adds borders to borderless components.

Known deferred visual issue: removing decorative borders from Hero glass buttons still leaves a visible edge or corner artifact in close inspection. The background or blur mask is suspected, and the issue remains deferred.

### Shadows

`Shadows` in `clients/desktop/crates/jellypilot-ui/src/tokens.rs` defines two non-zero elevation tiers:

| Token | Offset | Blur radius | Black alpha (dark) | Black alpha (light) | Use |
| --- | --- | --- | --- | --- | --- |
| `none` | 0, 0 | 0 px | 0.00 | 0.00 | Flush layouts and all buttons |
| `raised` | 0, 2 px | 8 px | 0.45 | 0.06 | Small floating chrome such as tooltips and auto-scroll indicators |
| `raised_high` | 0, 8 px | 24 px | 0.65 | 0.10 | Floating layers: popovers, toasts, `Raised`, `Floating`, and `Dialog` cards |

Buttons never cast shadows.

## Radii, spacing, and window geometry

Structural tokens in `TOKENS` are mode-independent and expressed in logical pixels.

### Radius scale

| Token | Value | Use |
| --- | --- | --- |
| `none` | 0 px | `Canvas`, `Block`, and docked shell edges |
| `sm` | 2 px | Dense inline dismiss chrome |
| `md` | 6 px | Tooltips, legacy badges, segmented options, and Account Popover inset rows |
| `lg` | 8 px | `Raised` and `Floating` cards, pills, segmented tracks, skeletons, list thumbnails, rating badges, and Sidebar library rows |
| `xl` | 12 px | Buttons, text fields, poster and 16:9 media cards, Sidebar search, and Sidebar personal navigation |
| `x2l` | 20 px | `Dialog` modals |
| `full` | 9999 px | Toggle switches, status tags, circular card play buttons, and scrollbars |

Scoped constants define two additional radii: `ACCOUNT_POPOVER_RADIUS` (`16.0` px) and `SETTINGS_MODAL_RADIUS` (`16.0` px).

Nested rounding follows the concentric rule: `inner_radius = max(0, outer_radius - padding)`. Segmented tracks use radius 8 px with 2 px padding and radius 6 px options. Sidebar search uses radius 12 px (`SIDEBAR_CONTROL_RADIUS`) with 3 px padding and radius 9 px inset buttons (`SIDEBAR_INSET_RADIUS`). Account Popover uses radius 16 px with 10 px padding and radius 6 px inset rows.

### Size classes and window bounds

`SizeClass` in `clients/desktop/crates/jellypilot-ui/src/layout.rs` classifies window width into three ranges:

| Class | Window width | Layout effect |
| --- | --- | --- |
| `Compact` | Below 1280 px (including non-finite or negative widths) | 72 px icon-only Sidebar |
| `Standard` | 1280 px to below 1920 px | 220 px expanded Sidebar |
| `Wide` | 1920 px and above | 220 px expanded Sidebar |

Window sizing (`crates/jellypilot-core/src/window_geometry.rs`) distinguishes the two desktop App Modes:

- Full mode opens at 1760 x 900 logical px (or restores its previous in-session size) with a preferred minimum of 1024 x 640 logical px and free resizing.
- Control-Only mode uses a fixed 480 x 760 logical px window with native OS window decorations and equal minimum and maximum bounds.
- On open, restore, and App Mode changes, JellyPilot caps window sizes and minimums to 80% of the active monitor's logical dimensions (`MONITOR_EDGE_FRACTION = 0.1` per edge). Missing monitor dimensions leave sizing to the native compositor.

## Typography

JellyPilot bundles complete, unmodified local variable TrueType fonts under `assets/ui/fonts/` (shared by desktop and Android) and forbids network font imports.

### Bundled typefaces

| File | Family and version | Weight axis | Raw size | SHA-256 |
| --- | --- | --- | --- | --- |
| `ManropeV5VF.ttf` | `Manrope V5` v5.000 | `wght` 200 to 800 (default 200) | 159,428 bytes | `89e6661b47ecc06cbc857a5804bf43a3ab7503a8bbc1b3cfed545e4ddc561f8c` |
| `MiSansVF.ttf` | `MiSans VF` v4.009 | `wght` 150 to 700 (default and named Regular 330) | 20,093,424 bytes | `0ddef90648998900175cfdca9a6f087a2544c182f130b0ad4f7e94a03a115e79` |

`TOKENS.fonts.sans` and `TOKENS.fonts.display` both reference `'Manrope V5', 'MiSans VF', ui-sans-serif, system-ui, sans-serif`. `TOKENS.fonts.mono` references `ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace`.

### Semantic font constants and initialization

`clients/desktop/crates/jellypilot-ui/src/fonts.rs` exposes the runtime typography constants:

- `BODY_FONT` selects `Manrope V5` at weight 300 (`Weight::Light`).
- `DISPLAY_FONT` selects `Manrope V5` at weight 400 (`Weight::Normal`) for page-level and hero titles.
- `HEADING_FONT` selects `Manrope V5` at weight 500 (`Weight::Medium`) for section headings and emphasized labels.
- `DEFAULT_LINE_HEIGHT` sets relative line height `1.3`.
- `MONO_FONT` uses `Font::MONOSPACE`. Runtime callers prefer `resolved_mono_font()` and `resolved_bold_mono_font()`, which pick a concrete non-color system monospace family verified for ASCII text coverage and weight support in `cosmic-text`, skipping emoji or symbol fonts flagged as fixed-pitch. Mixed CJK and symbol strings then retain monospace metrics.

`jellypilot_ui::fonts::initialize()` runs before application construction. It loads both bundled TTF files into iced's shared font system and removes conflicting system-installed faces with the same family names. It registers runtime descriptors at weights 300, 400, and 500 alongside each font's original default weight (200 and 330). It then installs `BundledFallback` with `MiSans VF` ahead of platform Han and common fallbacks. Both typefaces stay loaded in both UI Languages so mixed Chinese and English text shapes consistently. Native system tray menus remain governed by platform typography.

### Font licensing and attribution

Neither bundled font uses the SIL Open Font License. Both TTF files must stay unmodified, unsubsetted, and under their original filenames. `FONT_ATTRIBUTIONS` exposes the required in-software notices, and `FONT_LICENSES` embeds both full agreements in Settings under **Diagnostics** as untranslated legal text:

- Manrope V5 uses the Manrope V5 Font Software License Agreement v1.0 (`https://www.sharanda.com/manrope`). It allows embedding and redistribution of the unmodified file under its original name and forbids modification, derivatives, reverse engineering, and standalone sale. Required notice: `Manrope V5 by Mikhail Sharanda. © 2025 Mikhail Sharanda. All Rights Reserved.`
- MiSans VF uses the MiSans Font Intellectual Property License Agreement (FAQ at `https://hyperos.mi.com/font/en/faq/`). Section 2 requires in-software attribution and retention of the copyright notice and agreement, forbids adaptation or redevelopment, and restricts standalone font distribution. Required notice: `This software uses MiSans fonts. Copyright © 2020-2025 Beijing Xiaomi Mobile Software Co.,Ltd. All Rights Reserved.`

## Icons

All UI icons come from the Reicon set (MIT license, 24 x 24 grid) vendored in `assets/ui/icons/` (shared by desktop and Android) with license text in `assets/ui/icons/LICENSE`. Desktop views consume icons exclusively through the semantic `Icon` enum and `icon*` helpers in `clients/desktop/crates/jellypilot-ui/src/icons.rs`.

`IconSize` defines six named logical pixel sizes:

| Variant | Size | Use |
| --- | --- | --- |
| `Xs` | 14 px | Compact inline glyphs, badges, and dense ordering controls |
| `Sm` | 16 px | Standard buttons, menu rows, Sidebar tools, and input adornments |
| `Md` | 18 px | Default size, primary navigation, and circular card play glyphs |
| `Lg` | 20 px | Transport controls and section headers |
| `Xl` | 24 px | Large display icons |
| `X2l` | 28 px | Hero icons such as QR displays |

Icon rules enforce visual and theme consistency:

- Outline is the default weight. Filled marks active state only where the vocabulary pairs weights (`HeartFilled` for favorited items, `BookmarkFilled` for Watchlist items) or requires a solid marker (`CircleDot` for the played filter).
- Every vendored SVG paints with `currentColor` so iced `svg::Style::color` tints it across themes and states. Hardcoded fills or strokes are rejected by icon asset tests.
- `Icon::ControlMode` uses the window-with-inward-arrow glyph to enter Control-Only mode and does not represent picture-in-picture.
- Missing glyphs are retrieved from Reicon (`https://reicon.dev`) and added to `Icon` with preserved MIT attribution rather than drawn as ad-hoc approximations.

## Controls, fields, overlays, and scrollbars

### Button variants and control_button

`ButtonVariant` in `clients/desktop/crates/jellypilot-ui/src/widgets/button.rs` defines eight variants. All variants cast no shadow and use `control` fill, `text.muted` content, and no border when disabled.

| Variant | Rest fill and content | Hover fill and content | Pressed fill and content | Border | Radius | Use |
| --- | --- | --- | --- | --- | --- | --- |
| `Primary` | `action`, `onAction` | `actionHover`, `onAction` | `actionPressed`, `onAction` | None | `xl` (12 px) | Single primary action per section or state |
| `Secondary` | `secondaryContainer`, `onSecondaryContainer` | Unchanged | Unchanged | None | `xl` (12 px) | Active state of a switch group or Sidebar destination only (never for actions) |
| `Tonal` | `surfaceContainerHigh`, `onControl` | `controlHover`, `onControlHover` | `surfaceContainer`, `onControl` | 1 px `borderSubtle` | `xl` (12 px) | Quiet action button |
| `TonalActive` | `controlHover`, `onControlHover` | Unchanged | Unchanged | 1 px `borderSubtle` | `xl` (12 px) | Selected or on state paired with `Tonal` |
| `Text` | Transparent, `text.body` | `control`, `text.heading` | Transparent, `text.body` | None | `xl` (12 px) | Navigation rows and switch-group inactive items (never for standalone actions) |
| `Icon` | `surfaceContainerHigh`, `onControl` | `controlHover`, `onControlHover` | `surfaceContainer`, `onControl` | 1 px `borderSubtle` | `xl` (12 px) | Standard framed icon actions |
| `Pill` | `surfaceContainerHigh`, `onControl` | `controlHover`, `onControlHover` | `surfaceContainer`, `onControl` | 1 px `borderSubtle` | `lg` (8 px) | Filter, sort, and Season pills at rest |
| `PillActive` | `primaryContainer`, `secondary` | Unchanged | Unchanged | None | `lg` (8 px) | Active filter or selected Season pill |

Simple icon and label controls use `control_button` (`clients/desktop/crates/jellypilot-ui/src/widgets/control_button.rs`) so whole-control hover, press, disabled, and keyboard focus states drive both icon and label colors together. Composite Sidebar and account rows use `control_button_content`.

The control size ladder defines visual proportions:

| Tier | Visual dimensions | Radius | Typography | Use |
| --- | --- | --- | --- | --- |
| M button | 36 px height, 16 px horizontal padding, 8 px gap, 15 px icon | `xl` (12 px) | 14 px | Primary and Tonal action buttons |
| S button | 32 px height, 7 px vertical and 12 px horizontal padding | `lg` (8 px) | 12 px | Compact in-row buttons and inline saves |
| Icon button | 36 x 36 px frame, 16 px icon | `xl` (12 px) | None | Standard icon actions |
| Pill | 32 px height, 8 px vertical and 12 px horizontal padding, 7 px gap | `lg` (8 px) | 12 px | Filter, sort, and Season triggers |
| Toggle | 40 x 22 px track, 18 px knob | `full` | None | Boolean preferences |
| Status tag | 24 px height, 10 px horizontal padding, 6 px dot | `full` | 12 px semibold | Connection and remote-control status |

### Minimum hit targets

Interactive desktop controls enforce a minimum 40 logical px hit height. Compact icon buttons enforce at least a 40 x 40 logical px hit target. This applies to Sidebar tools, copy icons, close icons, Settings rows and selectors, subtitle ordering arrows, Detail triggers, sliders, and footer transport controls. `ControlButton::min_height` negotiates a true minimum height so wrapped labels grow vertically without clipping.

Four scoped exceptions keep their explicit sizes:

- Dense Sidebar search inset controls occupy 30 px slots inside the 36 px search frame.
- Primary playback buttons keep larger 44 px or 48 px sizes.
- Inline prose links keep text sizing.
- Read-only minimal progress rails are non-interactive.

### Focus rings

Keyboard focus rings and focus-triggered tooltips appear only during keyboard interaction (`FocusVisibility` via `focus_scope`). Primary pointer or touch presses clear button focus even when an overlay consumes the event. Pointer dismissal never leaves hidden button focus behind.

When keyboard focus is visible on a `ControlButton`, it draws a 2 px border using `onAction` (white) for `Primary` controls and `primary` (`#6366f1`) for all other variants. Text inputs retain native editing focus and caret behavior with a 1 px `primary` border while focused and a 1 px `error` border while invalid.

### Toggle switches

Boolean preferences use `widgets::switch::switch` (`clients/desktop/crates/jellypilot-ui/src/widgets/switch.rs`) rather than text toggle buttons:

- Track dimensions are 40 x 22 px (`full` radius, borderless) centered inside a 40 px minimum height hit target.
- The circular knob is 18 px with a 2 px inset.
- On state uses `primary` track and `onPrimary` knob.
- Off state uses `surfaceContainerHighest` track (`controlHover` on hover) with `onPrimary` knob in dark mode and `onControl` knob in light mode.
- Disabled state uses `control` track and `text.muted` knob.
- Knob travel and color changes animate over 150 ms under the active motion policy.

### Text inputs, status tags, and overlays

Standard form and overlay components use these styles:

- Filled text inputs (`FieldVariant::Filled`, `widgets/field.rs`) use opaque `surfaceContainerHigh` fill, radius `xl` (12 px), 1 px `borderSubtle` idle edge, and 12 px text (monospace for paths and parameters). Focus switches to `controlHover` fill and a 1 px `primary` border. Invalid input draws a 1 px `error` border. Disabled input draws `control` fill, `text.muted` text, and no border.
- Status tags (`widgets::badge::status_tag`) are 24 px tall with 10 px horizontal padding, radius `full`, and no border. Each tag centers a 6 px dot beside a 12 px semibold label over `tertiaryContainer`, `warningContainer`, `surfaceContainerHigh`, or `errorContainer`. `badge_variant` (radius `md`) remains only for large non-tag panels such as Quick Connect code containers.
- Default popovers (`overlay/popover.rs`) use opaque `surfaceContainerHigh`, radius `lg` (8 px), a 1 px `outlineVariant` edge, and `raised_high` shadow. Specialized popovers select `PopoverAppearance` variants (`Account`, `EmbeddedPlayer`, `EmbeddedQueue`, `PlaybackInformation`, `PlaybackMenu`, and `TrackList` with 16 px radius). Open popovers suppress hover and focus tooltips belonging to their trigger while keeping tooltips inside the popover active.
- Tooltips (`overlay/tooltip.rs`) use opaque `surfaceContainerHighest`, radius `md` (6 px), no border, `raised` shadow, a 200 ms delay, 300 px max width, and word-or-glyph wrapping.
- Toasts use `Floating` styling with opaque severity container fills, a neutral 1 px `outlineVariant` edge, radius `lg`, and `raised_high` shadow. While a Playback Session is active (including pause and pending start or stop commands), Desktop and TV hide active global warning and error toasts immediately. Notifications raised during playback are discarded without replay on exit, while diagnostics still record them.

### Scrollbars

Scrollbars (`widgets/scrollable.rs`) obey these geometry and interaction rules:

- Minimum thumb length on both axes is 32 px, capped to available track length.
- Track and drag hit width is 14 px. Visible thumb width is 10 px inside a 2 px transparent border.
- Track fill uses `surfaceContainerLowest` at 40% alpha. The thumb uses `outlineVariant` at rest and `outline` when hovered or dragged, tracked independently for horizontal and vertical rails.
- Dragging preserves the initial grab point along the thumb and maps cleanly to both ends of scrollable content. Tracks too short for thumb travel preserve the current offset.

## Motion and native blur

### Desktop motion

Desktop transitions across both App Modes use `jellypilot_ui::widgets::motion` (`scope`, `transition`, `resize`, `reveal`, and `collapse`) with one shared easing curve: `TOKENS.easings.standard` = `cubic-bezier(0.24, 1, 0.4, 1)`. `Easing::sample` inverts the x axis against elapsed time rather than sampling by curve parameter.

Timing hierarchy follows change scope:

| Duration token | Value | Scope |
| --- | --- | --- |
| `durations.ms150` | 150 ms | Button hover, button press, and toggle switches |
| `durations.ms200` | 200 ms | Settings modal, account overlays, and menus |
| `durations.ms300` | 300 ms | Page navigation, Sidebar expand and collapse, grid-column reflow, App Mode changes, long-overview disclosure, theme color transitions, and manual Hero changes |

Motion obeys five behavioral invariants:

- Continuous window resizing, maximize, restore, playback timecodes, loading progress, first-arriving artwork, background list refreshes, and direct seek or volume dragging update immediately without animation.
- Transitions are interruptible and retarget from the currently displayed state without queuing. Actions execute immediately, and hit targets follow visible geometry during movement.
- Popover callers continue supplying real panel content during exit animations so geometry does not collapse prematurely.
- Embedded player chrome (complete, minimal, and hidden states) and its central pause chip switch instantaneously with zero animation so drawing and hit targets change together.
- Under reduced motion, transitions jump directly to final states and skeletons stay static on `surfaceContainerLow`. First paint, restoration from Background Residency, hidden UI, window close, and Quit Application never run stale or blocking animations.

### Native blur treatments

JellyPilot permits blur only in four explicit, token-governed cases rather than as a general translucent UI style:

| Treatment | Token or parameters | Scope and fallback |
| --- | --- | --- |
| Modal backdrop blur | `TOKENS.modal.backdrop_blur_sigma` = `40.0` logical px | Settings, add-account, confirmation, and saved-filter naming modals blur the live lower scene before dimming (`surface` at 60% alpha) while dialogs and toasts stay sharp. Account-over-Settings shares one scene marker. Opening or closing Settings keeps background page ancestry and scroll position stable. Primary click or touch on the dimmed backdrop dismisses only the topmost dialog. |
| Sticky navigation blur | `TOKENS.navigation_blur`: sigma `20.0` logical px, bottom falloff `88.0` px (capped to measured header height), `0.92` canvas tint alpha fading to zero at bottom edge | Library and Search headers and Detail Back navigation (`widgets/sticky_navigation.rs`). Placed inside `Scrollable` so native scrollbars paint after blur and stay sharp. Navigation bounds capture pointer hits. Software rendering uses opaque canvas without blur. |
| Hero progressive blur | `TOKENS.artwork_blur.hero`: vertical sigma gradient `0.0` to `12.0` logical px across the lower `55%` of the frame, capped at `240.0` logical px | Ready Desktop Home Hero and Detail Hero backdrops (`widgets/artwork_blur.rs`), drawn after the image and before scrims and copy. Preserves bottom corner radii and smoothing. Scrolling clips without restarting the gradient, and offscreen bands emit no marker. Software rendering keeps the sharp image and scrim. Never applied to Continue Watching cards, portrait posters, the Hero Selection Rail, or embedded video. |
| Hero image and card progress blur | 10.0 logical px native image blur | Home Hero non-primary glass buttons (`button::hero_glass`) sample the selected Hero backdrop at its `Contain` frame (never Title Logos) under borderless tint (10% rest, 24% hover, 18% pressed, white ink dark, `onSurface` ink light). Poster card 4 px progress strips (`ArtworkProgress`) sample the poster with 10 px blur inside the full-frame mask (`POSTER_PROGRESS_TRACK` white 18%, `primary` fill). 16:9 strips use 0 px blur and `LANDSCAPE_PROGRESS_TRACK` (white 24%). Home cards use 6 px height through the same full-frame mask. |

The wgpu backend uses isolated downsampled Gaussian targets capped at 1024 px per active rendition axis. The software backend uses a premultiplied three-box approximation capped at 2048 px. Matching sources and blur parameters share cached convolutions, so position, opacity, mask, tint, or progress-only updates skip recomputation.

## Shell and screen visual contracts

### Sidebar and Account Popover

The Sidebar renders only in authenticated Full mode over `sidebarBg`. At 1280 px window width and above it measures 220 px including the 1 px right hairline. Expanded padding is 16 px vertical and 12 px horizontal with 8 px section gaps and 195 px content width. Below 1280 px it collapses to a 72 px icon-only rail with full-name tooltips.

| Region | Geometry and visual rules |
| --- | --- |
| Search field (`SearchField`) | 36 px minimum height, 12 px radius (`SIDEBAR_CONTROL_RADIUS`), 3 px padding, 9 px inset action radius (`SIDEBAR_INSET_RADIUS`), 30 px inset slots for leading magnifier and trailing shortcut keycap (`⌘K` on macOS, `Ctrl K` elsewhere) or clear button. Rest uses `surfaceContainerHigh` fill and 1 px `borderSubtle` border. Focused input swaps frame to `controlHover` fill and 1 px `primary` border while the inner `text_input` stays transparent and borderless. Compact rail opens a 288 px search popover. |
| Personal navigation | Home, Personal Lists, and Saved Filters rows at 38 px minimum height and 12 px radius. Selected row uses `secondaryContainer` fill and `onSecondaryContainer` content. |
| Library heading | Label on the left and actual library count right-aligned on the opposite edge (never an inline dot separator). |
| Library rows | 38 px minimum height (including loading skeletons in both widths), 8 px radius, typed collection icons, and independent vertical scrolling. |
| Footer row | Transparent 40 px single row with 16 px bottom clearance, no card fill, border, shadow, or dividers. Holds a 40 x 40 px avatar trigger (4 px padding around a 32 px radius-8 avatar, no permanent text or chevron), a 4 px gap, and equal-width icon-only **Settings**, **Refresh**, and **Control mode** buttons (16 px icons, 8 px radius, minimum 40 px width, 8 px group horizontal padding, 4 px gaps). Compact rail stacks tools vertically. Refresh failure adds a 40 px retry row 8 px below. |
| Identity hint | Appears on avatar hover or keyboard focus, start-aligned 8 px above the avatar and clamped or flipped within the window. 195 px wide, 8 px padding, 2 px gap, 8 px radius, 1 px `outlineVariant` edge, `surfaceContainer` dark and `surface` light fill. Displays 14 px (20 px line height) semibold username and 12 px (16 px line height) provider and server wrapped without ellipsis. Suppressed while Account Popover is open. |
| Account Popover | Targets 340 px width (clamped to window width), 16 px outer radius, 10 px padding, concentric 6 px inset rows, opaque `surface` fill in light mode and `surfaceContainer` in dark mode, 1 px `outlineVariant` edge, and `raised_high` shadow. Anchors 8 px above the actual avatar hitbox. Hugs content for short lists and caps alternative-profile list scrolling at 192 px. Shows current identity once in header with connection status tag, unframed single-line address with 40 x 40 px copy button, alternative saved accounts with fixed-size rounded-square monograms, and quiet transparent 40 px minimum height **Add account**, **Manage accounts**, and connected-only **Disconnect** rows. |

### Settings modal

The Settings Modal uses one floating two-column layout across every window size and both App Modes (`widgets/settings.rs` and `view/settings.rs`). Target size is 1080 x 700 logical px (`SETTINGS_MODAL_WIDTH` and `SETTINGS_MODAL_HEIGHT`), clamped to window dimensions minus 48 px (24 px margin on each side).

- Outer shell uses scoped 16 px radius (`SETTINGS_MODAL_RADIUS`), `surface` content background, 1 px `borderSubtle` edge, `raised_high` shadow, and live 40 px backdrop blur.
- Left navigation is 208 px wide on `surfaceVariant` with 12 px vertical padding, 10 px horizontal padding, 6 px row gaps, and 40 px minimum row height. Selected rows use `primaryContainer` fill and `secondary` content. The pane scrolls independently so the pinned 40 x 40 px bottom Close button (with tooltip including Esc) stays reachable.
- Right content pane uses 20 px vertical and 24 px horizontal padding, 20 px group spacing, flat settings groups directly on `surface`, and vertical scrolling only. Control-Only keeps Now Playing inert behind the same floating dialog.
- Segmented tracks use `surfaceContainerHigh`, radius 8 px, 2 px padding, and radius 6 px options. Subtitle priority up, down, and remove buttons each have independent 40 x 40 px hit targets that wrap cleanly on narrow panes.

### Video Home Hero

Video Home places a fixed 440 logical px foreground Hero over an uncropped, full-width Backdrop (`view/home.rs`):

- The Backdrop scales to full content width preserving its source aspect ratio, extends naturally behind following rows, and scrolls with Home content. A vertical bottom gradient blends the Backdrop into the active theme canvas.
- Lower-left foreground group displays the Title Logo or a text-headline fallback, episode identity, duration, and actions. The Title Logo uses an 88 px reference height with visual-area normalization and a baked alpha drop shadow. Actions include primary **Play** or **Resume**, **Details**, **Favorites**, and **Watchlist**.
- Non-primary Hero controls use borderless `hero_glass` over the 10 px blurred Backdrop (falling back to opaque tonal styles when artwork is absent). The primary button stays solid `action` fill.
- Lower-right Hero Selection Rail displays compact image-only 96 x 54 px cards with `imageOutline` and separate selected and keyboard-focus indicators. Hover and focus hints expose full title, episode, and source role.
- Home shelves use 272 x 153 px 16:9 cards (6 px progress bar) and 175 x 262 px portrait posters.

### Library Browser, Personal Lists, and Saved Filters

Library Browser (`view/browse.rs`) and Personal Lists (`view/personal_lists.rs`) share card chrome and spacing rules:

- Library uses 36 px horizontal insets, 28 px top spacing, and a 36 px (40 px line height) heading. Its two-row sticky toolbar keeps 40 px minimum targets. Row one groups viewing-state controls and the independent Favorites filter. Row two puts the result count on the left and sort plus Grid or List controls on the right.
- Library Grid lays out six 175 x 262 px posters at 1148 px inner width. Column gaps are 20 px, copy height is 74 px, and row gaps are 24 px. Sparse grid height derives from exact row pitch and cell height without trailing row-gap overhang.
- Library List uses a 35 px header and 81 px rows, switching to 132 px stacked rows below 860 px content width. Rows align 40 x 60 px thumbnails (8 px corners), index, title, year, amber tabular rating, a 220 px resume lane, and favorite actions. The wide resume lane pairs resolved episode identity and remaining time with an inline play or resume control.
- `PosterCard` (`widgets/poster_card.rs`) hugs `poster_height + copy_height` with 12 px (`xl`) artwork corners, 1 px `imageOutline`, and no card-zone hover lift or border. Library Grid and Personal Lists layer hover and keyboard-focus actions over card artwork. Play uses a 48 px circular filled button (`library::card_play`, zero corner smoothing, centered 18 px play or replay glyph), and corner collection controls use 40 px targets. Each control owns its tooltip and stops event bubbling into card Detail navigation.
- Rating badges stay dark-scrim in both themes: dark `background` at 65% alpha, 8 px corners, dark `text.secondary` digits, and dark `onWarningContainer` star glyph.
- Personal Lists uses 40 px top and 36 px horizontal insets, a 36 px (40 px line height) page title, and 20 px (28 px line height) section headings. Sections keep 28 px separation, 14 px heading-to-content spacing, and a separate 16 px bottom gutter below horizontal shelves for the floating scrollbar. Watchlist and Watch History use four 272 x 153 px 16:9 cards with 74 px copy. Favorites uses six 175 x 262 px posters.
- Saved Filters (`view/saved_browse.rs`) uses 36 px wide (16 px compact) horizontal insets and 40 px minimum targets. Its `Floating` naming modal caps at `min(520 px, viewport width - 32 px)` by `min(560 px, viewport height - 64 px)`. Fixed header **Close** and footer **Cancel** and **Save** controls stay outside the scrolling form body.

### Detail pages

Movie, series, and episode details (`view/detail.rs`) share one layout skeleton:

- The full-bleed hero is 520 logical px tall with centered `Cover` artwork and two theme-resolved canvas scrims. The vertical bottom fade uses alpha 0.30 at top, 0.28 at 45%, 0.72 at 78%, and 1.0 at bottom. The horizontal left darkening lane fades from alpha 0.55 at left to 0.0 at 55% width.
- **Back** sits at 18 px top and left inside the sticky navigation backdrop using borderless `button::detail_back` (canvas tint 40% rest, 50% hover, 60% pressed, 20% disabled).
- Title Logo uses a 96 px reference height near lower-left and falls back to the text headline when absent.
- Below-hero content sits on `Canvas` with 28 px top spacing and 36 px horizontal insets (18 px below 600 px width). Metadata uses 14 px (18 px line height) text. Overview uses 16 px (24 px line height) text clamped to 2 measured lines with an end fade and overflow-only toggle. Action buttons use M-tier dimensions, 10 px spacing, and 40 px minimum hit targets.
- Media Specifications sit between metadata and overview on movies and episodes. Static resolution and dynamic range text precede clickable **Audio** and **Subtitles** chips that open 16 px radius `TrackList` popovers.
- Season selection uses one 32 px Season Pill (40 px minimum hit height) and a bounded popover. Episode rows are flat with 300 x 169 px artwork (4 px full-frame progress mask) and 20 px lane gaps. Copy uses 16 px titles, 12 px metadata, and 12 px (20 px line height) two-line overviews. Rows stack below 720 px content width.
- Cast cells are 96 px wide with 72 px circular portraits, 24 px spacing, and wrapped 12 px names and roles. Missing portraits show only the centered Outline `Icon::User2` glyph.
- Similar posters are 150 x 225 px with 18 px spacing. Complete Media Information aligns to the same content insets with consistent label and value columns wide and stacked rows narrow.

### Docked footer Player Bar and Control-Only

The footer Player Bar docks flush to the bottom of the Full-mode content area with zero outer margin, zero outer radius, and the 1 px top hairline (`view/player.rs`):

- The left zone shows the 2:3 poster, title, remaining time, and Favorite action. The center zone holds transport controls (including direct **Stop**) and the integrated seek rail. The right zone holds icon tools for queue, audio, subtitles, permanent volume slider, fullscreen, and backend-specific **Show video**.
- Seeking uses a 4 px resting rail and 6 px hovered or dragged rail inside a 40 px hit region. Intro and credit segments paint a 9% white wash with 2 px boundary ticks. Footer transport, mute, and volume controls each enforce at least 40 px hit heights. Narrow widths reflow without dropping controls.
- Queue, audio, and subtitle popovers use radius `xl` (12 px), `surfaceContainer` fill, a 1 px edge, and a 280 px max height with scrollbar. Selected rows use `primaryContainer` fill and a `secondary` checkmark. Opening a queue scrolls the current episode near center when bounds allow.
- External MPV Control-Only renders full-window Now Playing with a 200 x 300 px poster and independent truncating title and caption. It keeps icon-only queue, audio, and subtitle triggers with tooltips, a permanent volume slider, return-to-Full, and Settings entry.

### Embedded player chrome

Embedded playback (`widgets/embedded_player.rs`, `view/player.rs`, and `view/player_info.rs`) always uses dark Charcoal cinema chrome in normal, fullscreen, and Control-Only video regardless of the app theme. It uses a compact card-free scrim layout with no filled control card, no upward queue chevron, and no progressive live-video blur.

- Complete chrome uses a 160 px top scrim and a 340 px bottom scrim (`TOKENS.player_chrome.backdrop_height`) with controls floating directly on the bottom scrim. Outer horizontal inset is 36 px (12 px below 600 px width).
- Top-left holds a framed **Back** control. **Information** opens from **More** rather than a second top-corner button.
- Left metadata shows an 85 x 48 px thumbnail (hidden at or below 900 px width) and truncating title and caption. Activating episode metadata opens the 320 px season queue popover (186 px max list height, 56 x 32 px thumbnails, and scroll-edge fades).
- Center transport is 156 px wide with 16 px gaps. Previous and next use 40 px targets with 22 px glyphs. Play or pause uses a 44 px target, 18 px glyph, 16 px radius, and 80% `action` fill.
- Right tools span 184 px with four 40 px controls and 8 px gaps: **Subtitles**, **Volume**, **More**, and **Fullscreen** (`ArrowsMaximize` and `ArrowsMinimize`). One row holds through 768 px width, and narrower viewports reflow without shrinking targets.
- **Volume** opens its 84 px white 4 px rail (40 px hit height, 4 px radius hover knob) and mute toggle on demand. The 18 px volume glyph follows four states: muted or 0%, 1% to 33%, 34% to 66%, and above 66%.
- **More** opens a viewport-clamped 300 px popover with 10 px padding, 16 px radius, `surfaceContainer` fill, and a black 45% shadow (y 16 px, blur 40 px). Its 44 px rows expose **Audio**, **Viewing queue**, **A-B repeat**, **Information**, and **Picture-in-picture** (when available). Eligible episodes add a separated 48 px Automatic or Manual Intro Skipper row with a 34 x 20 px switch (16 px knob, 2 px inset).
- **Information** opens a right-aligned viewport-clamped popover capped at 380 px with 16 px radius, `#191a21` at 80% alpha fill, a 1 px `borderSubtle` edge, and no cast shadow. Its green play-method badge (`#10b981`, 18 px height, 6 px dot, 10 px bold text) and **Close** button sit above scrollable File, Display, Video, and Audio groups. There is no pin action, and **Information** stays open independently while transport auto-hides.
- The complete timeline uses a 4 px rail inside a 40 px hit region. It paints a white 22% rail, white 35% buffered ranges and intro or credit washes, and `#6366f1` to `#818cf8` gradient progress. Chapter and skip ticks are 2 x 10 px at white 70%, and the hover tick is 2 x 12 px. The persistent 14 px outlined knob uses a 7 px radius and 2.5 px border.
- Seek Preview renders a 256 x 179 px card with 12 px outer radius, opaque `#191a21` fill, and a black 45% shadow (y 8 px, blur 24 px). Inside 8 px padding sits a 240 x 135 px aspect-preserving image slot with 8 px image corners (an explicit non-concentric exception). An 8 px gap separates the image from a 20 px line of bold 14 px monospace timestamp and real label. The card bottom sits 22 px above the 4 px rail center (2 px above the 40 px hit region). Vertical position stays fixed across pointer Y movement and image aspect changes.
- Minimal chrome uses an 80 px bottom scrim (black 30% to transparent) and a read-only full-width 4 px bottom progress line that paints white 35% buffered ranges alongside chapter and intro or credit markers. It omits the knob and never applies extra paused dimming. During playback, minimal chrome hides after 3 seconds. While paused, it stays visible alongside a centered 72 px circular pause chip. That chip uses black 60% fill, a 1 px white 15% border, zero corner smoothing, and a black 35% shadow (y 8 px, blur 32 px). All chrome visibility changes are instantaneous.

### Native picture-in-picture

Picture-in-picture (`view/pip.rs`) opens a separate video-first dark cinema window. It reuses player scrims (68 px top scrim and 96 px minimal bottom scrim) and control styles without extra blur or palette tokens:

- The header truncates the real media title next to 40 px **Return** (`ArrowsMaximize`) and **Close** controls.
- The footer centers a 40 px **Play** or **Pause** button and a 12 px monospace playback timestamp.
- Pressing the video background starts native window dragging. Six-pixel edge strips and 12 px corner squares start native resizing while control hits remain isolated.
- Controls auto-hide on idle, reveal on pointer motion or keyboard focus, stay open while focused or showing a transition notice, and release hit targets when hidden. The main player displays a placeholder with **Return** and, in Full mode, **Back to library**.

### Danmaku renderer

The native danmaku module (`jellypilot_core::danmaku` and `jellypilot_ui::widgets::danmaku`) is a standalone overlay exercised through `cargo xtask iced danmaku`. It is not yet connected to normal playback or External MPV:

- It renders cached native shaped paragraphs directly in iced, clips to viewport bounds, and passes all pointer input through. Scrolling comments request redraws. Pause, buffering, seeking, stale observations, disabled or exhausted tracks, and clipped overlays run no frame loop.
- Clock interpolation extrapolates confirmed playback samples for at most 500 ms. Tracks cap at 100,000 comments and 4,096 bytes per comment. Colliding or excess comments drop rather than queuing a late barrage.
- Default `Style` sets 24 px font size, 75% opacity, 50% vertical coverage, and 48 simultaneous comments (widget hard cap 128). Lifetimes default to 10 s for scrolling comments and 5 s for top-fixed or bottom-fixed comments. Top and bottom insets default to zero because callers reserve subtitle space explicitly.
- Comments render in their supplied `0xRRGGBB` RGB color over a 1 px eight-direction cinema-dark outline (`OUTLINE_OFFSETS`). A soft downward shadow uses the dark `raised` color at 2 px vertical offset with a five-sample weighted kernel (0.5 center weight and four 0.125 cardinal weights). Shadow, outline, and foreground share one shaped paragraph and follow comment opacity (zero opacity leaves no residue). `Style::outline_enabled` and `Style::shadow_enabled` default to `true` and toggle independently without reshaping glyphs or changing lane geometry.

### TV presentation summary

Native TV mode shares the renderer and `jellypilot-ui` crate with scoped TV styles defined in [TV mode](specs/tv-mode.md). Focused TV controls use a light `#e8e9ed` fill, `#17181c` foreground, and `#494b54` secondary text. Focused posters grow 3% from bottom center inside fixed slots with a 2 px light edge and concentric 12 px and 10 px corners. Primary transport grows from 80 px to 84 px, controls scale on a 64 px grid, and interruptible 175 ms transitions honor reduced motion.
