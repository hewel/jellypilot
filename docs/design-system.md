# JellyPilot Design System (iced)

JellyPilot uses a desktop-first design system: a Neon Indigo accent over Charcoal (dark) and Light Clean (light) surface systems — flat, clean surfaces and clear operational state in both modes. The interface should feel like a reliable media companion for a Jellyfin Playback Target, not a generic mobile settings app.

The design system lives in `crates/jellypilot-ui`: tokens in `tokens.rs` (`TOKENS`), variant enums in `variants.rs`, and the widget catalog in `widgets/`. Views under `src-iced/src/app/view/` compose those pieces; they never invent new token values.

Linux graphics recovery uses the ordinary application shell, not a standalone
error dialog. Keep sign-in and browsing available. Explain why Embedded playback
is unavailable and make switching to External MPV an explicit, one-launch choice.

The scoped [TV presentation](tv-design-spec.md) uses the same native renderer and shared
resources with its own `jellypilot-ui` TV geometry and Catalog styles. The updated TV
focus treatment uses a light `#E8E9ED` fill, `#17181C` foreground and `#494B54` secondary
text for controls, retaining independent selection indicators. Posters grow 3% from
their bottom center inside fixed slots, with a 2px light edge and viewport clearance.
Primary transport grows from 80px to 84px; seek emphasis is confined to the track and
thumb. Interruptible 175ms transitions honor reduced motion. These rules apply only to
TV; desktop controls and the saved desktop theme retain their own contracts. Visual
acceptance on a television remains human.

**2026-09-06 Sidebar surface revision: implemented; human visual acceptance pending.** The scoped rules below describe the Sidebar and Account Popover treatment. Existing default tokens and unrelated surfaces are unchanged; see the [native Sidebar specification](sidebar-design-spec.md#appearance) for geometry and pending human acceptance.

## Principles

- **Clean and flat first**: ordinary surfaces are flat, solid, and opaque — Charcoal keeps 4–7% lightness instead of OLED pure black. Depth comes from the two semantic shadow tiers on floating layers. The scoped native blur treatments below are exceptions, not a general glass surface system. Permitted structural outlines identify boundaries, not elevation.
- **Visual restraint**: separation is whitespace first, shell hairlines second. The Sidebar surface revision permits a small, explicit set of structural outlines and toolbar separators, not blanket element framing.
- **Operational clarity**: every status uses text and icon, not color alone.
- **No fake state**: never show fake media artwork, fake playback progress, or pretend controls.
- **Accessible by default**: normal text contrast must be at least 4.5:1. Large text and meaningful icons must be at least 3:1.

## Surface Roles

Every container has a semantic surface role (`SurfaceVariant`, styled by `widgets/container.rs`). Base roles remain fully opaque and borderless by default. The accepted Sidebar surface treatments below refine those defaults through jellypilot-ui styles; they are not a second styling system.

| Role | Background | Radius | Shadow | Use |
|---|---|---:|---|---|
| `Canvas` | `background` | 0 | none | Flush with the window: shell root, page content, inline content groups separated by whitespace |
| `Block` | `surfaceContainerLowest` | 0 | none | Docked blocks: sidebar, player bar |
| `Raised` | `surfaceContainerHigh` | `lg` (8) | `raised_high` | Standalone floating card: the login card |
| `Floating` | `surfaceContainerHigh` | `lg` (8) | `raised_high` + 1px `outlineVariant` edge | Layered floating cards: popovers, modal cards, toasts (with severity fills), floating prompts (Skip Intro) |

Inline content (home hero and action cards, detail episode rows, settings sections and rows, saved sign-ins) is **flat Canvas with whitespace separation** — no card chrome. Skeleton placeholders are flat `surfaceContainerLow`↔`surfaceContainerHigh` breathing blocks, radius `lg`, no border or shadow.

## Shell Hairlines and Structural Boundaries

The shell keeps two 1px `outlineVariant` dividers, both built as explicit divider containers in `view/shell.rs` (iced has no per-edge borders):

1. A vertical hairline between the sidebar and the content area.
2. A horizontal hairline above the player bar.

Outside the scoped Sidebar treatment below, surfaces retain their borderless defaults. Badges, media cards, and ordinary navigation rows do not gain outlines. The exception is layered floating surfaces — popovers, modal cards, toasts, and floating prompts — which carry a 1px `outlineVariant` structural edge alongside their shadow so they read as a separate layer above content; the standalone login card, tooltips, and the scroll-to-bottom indicator stay borderless. Decorative primary-tinted halo borders remain prohibited; functional focus and error indications are distinct from decorative structure. Outline width encodes persistence: 1px marks persistent structural or functional state (boundaries, floating-layer edges, field focus, field error); 2px is reserved for the transient keyboard-only button focus ring.

### Temporary Opaque Approximation for Translucent Borders

- When a component needs the appearance of a translucent border, the current workaround is an **opaque, preblended border color**, not actual border alpha. For example, a neutral gray can approximate translucent white over a dark surface; apply the same principle to black or colored outlines over other surfaces.
- Derive the approximation from the intended foreground color, opacity, and reference backing surface: `result = opacity × foreground + (1 − opacity) × backing`, in the color space used for the intended composition, then render the resulting color with alpha `1`. There is no single gray that works over every background.
- Use semantic tokens and Catalog styles. Choose the reference backing surface deliberately and account for light/dark themes and hover/pressed surface changes; do not scatter hard-coded gray borders across widgets.
- This is only an approximation over artwork, gradients, blur, or other changing backgrounds. It does not reproduce true transparency, fix antialiasing/coverage defects, or establish that iced's renderer is correct. Exact translucent-border rendering remains a separate renderer investigation, not a dependency change authorized by this workaround.
- The strategy does not add borders to otherwise borderless components. Hero glass currently remains decoratively borderless; keyboard focus and error indications retain their independent semantics and visibility. This records an allowed temporary approach, not a completed migration of existing outlines.
- **Known visual issue — deferred, not resolved:** after removing the Hero glass decorative border, human inspection of a supplied close-up still found a visible edge/corner artifact. The background/blur mask is a suspected cause, not a confirmed diagnosis. Removing the border did not fully eliminate the visible defect. Record only for now; no further rendering investigation or fix is authorized by this observation.

### Sidebar Surface Revision

**Implemented scoped treatment; human visual acceptance pending.** Scope: the entire Sidebar, including search, navigation, library heading/rows, single-row footer, identity hint, and Account Popover. It does not extend to Home, Settings, add-account or confirmation modals. Shared account functionality is not permission to restyle its Settings presentation.

- Keep the general 6/8 radius scale and default palette values unchanged. Represent the new treatments with semantic tokens and Catalog styles in jellypilot-ui, not per-widget literals, a global token replacement, or a separate theme mechanism.
- Target radius 12 for Sidebar search, personal navigation and the avatar hit target; radius 8 for the avatar image, library rows and independent toolbar controls. The current Paper Account Popover uses radius 16 with padding 10 and concentric radius 6 inset rows/controls, superseding the initial 20/12/8 treatment. Geometry and dimensions are authoritative in the [native Sidebar specification](sidebar-design-spec.md#accepted-visual-targets).
- Light-mode Account Popover: white opaque surface, quiet transparent menu rows, pale neutral hover surfaces, and a soft floating shadow. Dark mode uses corresponding Charcoal roles with preserved hierarchy and contrast. Do not globally recolor the shared `Raised` role to achieve this.
- Permit low-contrast 1px structural outlines on the Account Popover, identity hint, and necessary inset controls. The footer has no shared card fill, border, shadow or segment dividers. These boundaries use theme-aware neutral semantics. Do not frame every row, badge, or action button, and do not add Account Popover section rules by default.
- Search and docked controls remain visually quiet; they do not inherit prominent `Raised` elevation merely to achieve rounded geometry. Account Popover elevation uses the existing semantic shadow vocabulary, without glass blur or decorative looping effects.
- Selected Sidebar navigation rows use a pale indigo fill with readable accent content. The Account Popover instead shows the current identity once in its header and lists only alternatives. Fixed-size avatars must not absorb spare row width; Settings retains its existing profile-selection presentation.
- Opening the Account Popover does not add a permanent selected-avatar fill or outline. Preserve separately visible keyboard focus and error states; the ban on decorative outlines must not suppress functional accessibility feedback.
- The Account Popover is a quick menu: identity/address, alternate accounts, then Add account, Manage accounts, and connected-only Disconnect. Startup Auto Login, remote-control details, and Sign Out remain in Accounts and connection Settings with their existing controls and semantics.

The revision restores the reference's surface hierarchy, not every reference detail: no sample account roles, fake Mbps, avatar gradients, or new product capabilities. Implementation must leave unrelated default components unchanged and pass human visual acceptance in both themes.

## Shadows

Two semantic tiers (`Shadows` in `tokens.rs`); everything else was deleted.

| Token | Offset / Blur | Alpha | Use |
|---|---|---:|---|
| `none` | — | — | Flush surfaces, controls |
| `raised` | y 2, blur 8 | 0.45 dark / 0.06 light | Small floating chrome: tooltips, scroll-to-bottom indicator |
| `raised_high` | y 8, blur 24 | 0.65 dark / 0.10 light | Floating layers: popovers, toasts, `Raised` surfaces |

Buttons never cast a shadow. `ShadowToken` keeps the CSS spread/inset fields; the `iced()` conversion maps offset, blur, and color.

## Radii

The scale in `tokens.rs` is `none` (0), `sm` (2), `md` (6), `lg` (8), `xl` (12), `x2l` (20), `full` (9999) — `tokens.rs` is authoritative. Usage mapping:

| Radius | Use |
|---|---|
| `none` (0) | Docked blocks (sidebar), canvas |
| `sm` (2) | Small inline chrome (toast dismiss button) |
| `md` (6) | Small controls: compact icon buttons, badges, tooltips |
| `lg` (8) | Segmented toggles, skeletons, list-view thumbnail artwork |
| `xl` (12) | Media cards and poster artwork, buttons, fields |
| `x2l` (20) | Surfaces explicitly using `Dialog`; Settings and Account Popover retain their scoped 16px radii |
| `full` | Scrollbars, status dots, toggle switches |

Nested rounding follows the concentric rule: inner radius = parent radius − padding, floored at 0.
Settings and Grid/List segmented tracks use radius 8 with 2px padding and radius 6 options. The search frame uses radius 12 with 3px padding and radius 9 inset actions; its leading action, shortcut hint and clear action share a 30px slot inside the 36px field.

## Buttons

Variants (`ButtonVariant`, styled by `widgets/button.rs`): `Primary`, `Secondary`, `Tonal`, `TonalActive`, `Text`, `Icon`, `Pill`, `PillActive`. Buttons cast no shadow. Default radius is `xl` (12), with `lg` (8) for pills and explicit S-tier overrides. Scoped Sidebar Catalog geometry remains authoritative for its controls.
Simple controls with an optional icon and label use the status-aware `control_button` widget; whole-control hover drives both icon and label through the variant's content colors.
Composite Sidebar and profile rows use `control_button_content` for whole-control hover and keyboard focus. Existing iced `button` consumers and fixed-color icons (the favorited heart, the theme toggle) retain their established `button_variant` treatment.

- **Secondary** is the borderless tint chip — filled `secondaryContainer` with `onSecondaryContainer` content. It exists ONLY as the active state of a switch group (sidebar destinations, three-way selectors like login method or Intro Mode). Never use it for actions; actions are Tonal or Primary.
- **Tonal** is the quiet action control: `surfaceContainerHigh` fill, `onControl` content, and a 1px `borderSubtle` edge at rest; `controlHover`/`onControlHover` on hover and `surfaceContainer` while pressed.
- **TonalActive** is the selected/on state of a tonal control: always `controlHover` fill with `onControlHover` content. Toggle call sites use the `TonalActive`/`Tonal` pair.
- **Primary** holds one primary action per section or state. Its fill uses `action`, `actionHover`, and `actionPressed`, with white `onAction` content. Brand/progress `primary` remains independent.
- **Text** is the neutral ghost vocabulary: `text.body` content on a transparent background, then `control` fill with `text.heading` content on hover. It belongs to navigation-like, switch-group contexts (sidebar destinations, selector rows). Indigo accent text marks ONLY the active/selected state. Actions never use Text — they are Tonal or Primary.
- **Sidebar menu actions** opt into a scoped Tonal/Icon Catalog treatment: transparent at rest, neutral hover/press feedback, and minimum 40px hit height. The copy icon has a 40×40 target. This exception avoids a stack of filled buttons in the Account Popover without changing other Tonal controls.
- **Button focus**: focus rings and focus-triggered hints appear only for keyboard interaction. Pointer presses clear button focus, including presses captured by overlays; pointer-origin dismissal must not create hidden button focus that later reappears. Native text-input focus and caret behavior are unchanged. The ring is 2px; Primary controls use white `onAction` for contrast with all action fills, while other variants use `primary`.

## Fields, Badges, Overlays

- **Fields**: opaque `surfaceContainerHigh` fill, radius `xl`, and a 1px `borderSubtle` idle border. Settings values use 12px text, with monospace for path/parameter values. Focus retains `controlHover` fill and a 1px `primary` border; invalid fields retain a 1px `error` border. Paper's 2px outer field-focus ring is deliberately not adopted.
- **Status tags**: H24, 10px inline padding, radius `full`, vertically centered 12px/600 label and 6px status dot. Success/Warning/Neutral/Error use opaque semantic container fills without borders. Large non-tag Quick Connect panels retain the separate badge surface treatment.
- **Popover**: opaque `surfaceContainerHigh`, `raised_high` shadow, radius `lg`, and the floating-layer 1px `outlineVariant` edge. The Account Popover keeps its scoped Sidebar treatment with the same outline color.
- **Tooltip**: `raised` shadow, radius `md`, no border. Opt-in Sidebar full-value hints also appear on keyboard focus and wrap long unbroken values within their bounded surface. An open popover suppresses its trigger's hover and focus hints while preserving hints within the popover content.
- **Toast**: floating-layer treatment (opaque severity container fill, `raised_high` shadow, radius `lg`, 1px `outlineVariant` edge). Severity is shown by icon, text color, and fill — the structural edge is always neutral.
- **Modal cards** (settings, add-account, confirmation): `Floating` role. Narrow or control-only layouts that render edge-to-edge use `Canvas` and stay borderless.

## Scrollbars

- Both axes use a minimum 32px thumb length, capped to the available track.
- Default track and drag hit width is 14px; the thumb remains 10px wide before the existing transparent border treatment. Side padding retains the axial grab position rather than jumping to the track center.
- Dragging maps through the actual movable track distance and reaches both content ends. A track too short for thumb travel preserves the current offset; native wheel and touch scrolling remain available.

## Media Cards

`PosterCard` draws no hover or press overlay, lift, or tint — the artwork and copy render exactly as provided, and interaction only publishes the press message. Media images use radius `lg`.

Detail Backdrops use the two-layer canvas scrim and fixed-height composition specified in [Accepted Paper Detail Composition](#accepted-paper-detail-composition).

### Native Image and Modal Blur

- Home Hero actions sample only the selected Hero background (Backdrop, or Primary when no Backdrop reference exists), at its full-width natural-aspect `Contain` frame with the same theme fade. Native image blur sits below local semantic button tint, sharp labels/icons, and focus borders. Missing artwork retains normal opaque button surfaces; Title Logos are never the blur source.
- Card progress samples the original artwork with native blur. The full card frame, radius, smoothing, and snap policy define the mask; a separate rectangular reveal exposes the bottom four logical pixels. Track tint precedes the percentage-clipped played color, with selection/focus treatment above both. Updating progress does not change blur parameters.
- Settings and account dialogs blur the live lower scene before dimming it; dialogs and higher Toasts remain sharp. Account dialogs retain the underlying widget tree while shielding its input, focus traversal, and overlays. Account-over-Settings uses one scene marker. Narrow and Control-Only Settings use the same modal treatment; ordinary Popovers keep their existing presentation.
- Modal backdrop blur uses the shared mode-independent `TOKENS.modal.backdrop_blur_sigma` token (`40.0`, approximate Gaussian sigma in logical pixels). Hero/card image blur and shadow radii are separate semantics.
- Opening or closing Settings retains the background page's scroll position by keeping its stack ancestry stable. A primary mouse press or touch on the dimmed backdrop dismisses only the topmost dialog through its existing Close/Cancel action. The complete dialog bounds, including passive content and padding, shield dismissal.
- This integration was introduced with iced fork revision `f812ae504989444eb57d9f8669c1ab5a2e326c95`; the current compatible pin is recorded in `tools/embedded-mpv/iced-source.json`. WGPU uses isolated targets and downsampled Gaussian blur; software uses a premultiplied three-box approximation. Active rendition axes are capped at 1024 pixels on GPU and 2048 in software; backend results are not pixel-identical.
- Matching sources and effective blur parameters can share cached results. Position, opacity, mask, tint, or progress-only changes do not require another convolution; source, crop, scale, and sigma changes can miss. Scene-cache hits neither freeze the background nor eliminate all lower-scene drawing. Large software-blurred scenes remain expensive.
- Advanced WGPU drawing with `Renderer::draw(None)` rejects positive scene blur; the ordinary window compositor supplies a clear color. Human acceptance must check both themes, scrolling/resize alignment, the card's bottom corners, live modal backgrounds, sharp Toasts, and keyboard focus. Code-level/headless checks do not establish visual acceptance.

### 2026-10-05 Progressive Artwork Trial

The current trial applies gradual blur to the Desktop Home Hero and Detail
Hero. Continue Watching/Next Up landscape artwork stays sharp after the user
removed the card effect. Keep the existing layout, scrims, copy, image loading
and interaction targets. Text, Title Logos, buttons, progress indicators and focus treatment
are drawn after the effect and stay sharp. Missing/loading artwork, portrait
posters and the small Hero-selection rail do not request this effect.

Use the shared `artwork_blur` tokens: Hero sigma 0–12 over the lower 55% of its
transition frame, capped at 240 logical pixels. Home ends this frame at its
existing copy-fade point, not the image's opaque tail. Detail uses its fixed Hero
frame. The effect preserves the image's bottom corner radii and smoothing, and scrolling
clips the output without restarting the gradient.

This uses the current fork's scene-backdrop API after the image and before
foreground content. It is not a separately cached progressive image filter:
each visible band takes a scene snapshot, and filtering can sample neighboring
pixels near its edges. Keep one narrow band per eligible image, no marker when
its band is offscreen, and no added timer or animation. Software rendering
retains the sharp image and existing scrim. Actual scrolling cost, edge color,
two themes, long copy, narrow windows and Hero switching require human trial.
Player progressive blur remains removed; modal and existing image blur keep
their separate settings.

## Slop Prohibitions

- **No translucency without blur.** Surfaces, fields, and badges are 100% opaque semantic colors. (Text placeholders, selection, and disabled-state alpha are not surfaces.)
- **No blanket element-wrapping outlines.** Keep the two shell hairlines, scoped Sidebar structural boundaries, and functional focus/error feedback; do not extend outlines to unrelated surfaces.
- **No decorative tinted borders.** Primary halo and severity framing remain prohibited. This does not prohibit visible functional focus or invalid-field indicators.
- **No hover overlay lifts.** No white overlay rectangles, ghost panels, or elevation changes on hover/press; hover feedback is a fill change on the control itself.

## Color Semantics

The locked palette is a **Neon Indigo** accent over two surface systems: **Charcoal** (dark: near-zero-chroma deep charcoal, 4–7% lightness, never OLED pure black) and **Light Clean** (light: cold-white canvas, pure-white surfaces). Concrete values live in `tokens.rs` (`DARK_PALETTE` / `LIGHT_PALETTE`) and are pinned by contract tests.

- Indigo `#6366f1` (`primary`) means JellyPilot identity and primary app action in both modes. It is a fill and focus color, not general-purpose small text: when accent text marks an active/selected state, it uses `secondary` — `#818cf8` on dark, the deeper `#4f46e5` on light.
- Control roles keep reusable controls neutral: `control` / `controlHover` are the rest and hover/focus fills, while `onControl` / `onControlHover` are their corresponding content colors.
- Emerald means healthy/ready (`tertiary`: `#34d399` dark / `#047857` light); amber means ratings and degraded or retryable states (`warning`: `#fbbf24` / `#b45309`); red means failure or destructive (`error`: `#ff6b7a` dark, dark red on light). The favorited heart uses the rose `favorite` accent (`#f87171` / `#e11d48`).
- Dark mode uses the bright 400-series status steps; light mode drops to 700-series steps so text and icons hold the 4.5:1 floor on the light canvas.

## Text Hierarchy

Five semantic rungs (`ThemePalette.text`), resolved per mode:

| Rung | Dark | Light | Use |
|---|---|---|---|
| `heading` | `#ffffff` | `#0f172a` | Page titles, item names, primary values |
| `secondary` | `#f4f4f5` | `#1e293b` | Cast and genre values, important subtitles, setting names |
| `body` | `#d4d4d8` | `#475569` | Overviews, descriptions, long-form reading text |
| `metadata` | `#a1a1aa` | `#64748b` | Labels, years, timestamps, captions, empty-state messages |
| `muted` | `#71717a` | `#94a3b8` | Auxiliary hints and placeholders only |

`heading` through `metadata` hold at least 4.5:1 contrast on their mode's canvas. `muted` is exempt from the floor: it marks non-essential text (device IDs, version strings, placeholders, loading hints) and must never carry information the user has to read.

## Typography

Bundled local fonts only; no network font imports. Body text uses Inter (`sans`), headlines and brand type use Space Grotesk (`display`, exposed as `SPACE_GROTESK_FONT`), diagnostics values use the mono stack. Sizes and weights come from the `font_sizes`, `line_heights`, and `font_weights` tokens.


## Icons

All UI icons are vendored from the Reicon set (MIT, `crates/jellypilot-ui/assets/icons/`, see [ADR 0034](adr/0034-reicon-icon-set.md)) and render on a 24×24 grid. The default weight is Outline; the Filled weight marks active state only where the vocabulary already pairs them (favorited heart, watchlist bookmark, the played-filter disc). Icons are consumed exclusively through the semantic `Icon` enum and the `icon*` helpers in `jellypilot-ui`, which tint via `currentColor` — never hardcode colors in vendored SVGs, and extend the enum from Reicon rather than importing one-off artwork.

Missing icon assets may be obtained directly from [Reicon](https://reicon.dev); reuse suitable vendored glyphs first rather than drawing approximations. Add retrieved assets through the existing semantic icon pipeline and preserve their source and license attribution.

The Sidebar's `ControlMode` glyph matches Paper's window-with-inward-arrow:
it reuses the vendored Reicon window geometry with the arrow from the accepted
Paper SVG. Both Sidebar widths keep the Control mode label and existing
Control-Only action; the icon is not a picture-in-picture capability declaration.

## Motion

- Skeleton placeholders breathe between two opaque surface tones; under reduced motion (or a non-finite phase) they render the static `surfaceContainerLow` block.
- Avoid decorative looping animation except subtle indeterminate waiting indicators.
- Respect the user's reduce-motion setting.

### 2026-09-15 Desktop Motion Contract

**Implemented; code-level validated, human visual acceptance pending.** This desktop-wide contract covers both App Modes, not Android. It supersedes older motion exceptions below where explicitly noted.

- Use one shared native `standard` easing token with `cubic-bezier(0.24, 1, 0.4, 1)`, corresponding to the requested `--ease-standard` design name. Do not introduce CSS or a second styling mechanism.
- Keep motion restrained: color, opacity, and small translations where appropriate; no bounce or decorative staggered entrances. Target 150ms for hover, press, and switches; 200ms for Settings, account surfaces, and menus; 300ms for page navigation, Sidebar expansion/collapse, grid-column reflow, App Mode transitions, and long-overview expansion/collapse. Theme color changes and user-selected Hero changes also transition within this timing hierarchy. Embedded player chrome is a scoped exception: complete/minimal/hidden visibility switches immediately, with drawing and hit targets changing together and no entrance or exit animation. Its central pause indicator also appears and disappears without animation.
- Window dimensions and continuous layout sizing follow the actual window immediately, including dragging, maximize, and restore. Animate discrete structural changes such as Sidebar collapse and grid reflow, not a delayed layout chasing the window. This does not animate the operating system's window frame.
- User-invoked interface changes transition; real-time data does not. Playback time, loading progress, first-arriving images, and background list refreshes update directly. Do not stagger poster arrivals or replay entrances on each network response.
- Seek and volume dragging remain direct. The volume slider remains permanently visible rather than acquiring an expansion animation.
- Transitions are interruptible and retarget from the currently displayed state, never queued. Actions take effect without waiting for animation; hit targets track visible geometry throughout movement.
- Reduced motion presents the final state immediately. Existing skeleton waiting behavior and its static reduced-motion fallback remain unchanged. First display and restoration from Background Residency do not replay old transitions, and invisible UI keeps no animation frame loop.
- Window close and Quit Application do not wait for exit animations. Their lifecycle is governed by [ADR 0043](adr/0043-desktop-background-residency.md).
- Native integration uses `jellypilot_ui::widgets::motion::scope`, `transition`/`resize`, and `reveal`/`collapse`. Transition keys represent user-intended state changes, not data arrivals. Animated layout geometry is shared by drawing, hit-testing, widget operations, and nested overlays.
- Popover callers keep supplying their actual panel content through dismissal. Replacing it with an empty or filling placeholder before the exit finishes changes the geometry of the still-visible surface.

Human acceptance: review both themes and UI languages; rapidly reverse page, Sidebar, and overview transitions; resize across Sidebar/grid thresholds, maximize, and restore; exercise menus, Settings, account surfaces, and player controls during transitions; check direct seek/volume response, stable click targets, immediate background refreshes, and reduced-motion behavior. Confirm no stale entrance animations on first display or tray restoration. Headless regressions and native startup smoke pass, but do not establish visual acceptance.

## Out of Scope

- UI sounds or haptics.
- Raw URL playback controls.
- Fake artwork or fake playback state.

## 2026-09-08 Paper Design Sync (Media Streamer file)

**Design reference accepted in the Paper file; implementation acceptance pending.** The Paper file ("Media Streamer") is the visual reference for the home, library browse, detail pages, player bar, control-only window, account popover, and settings window. Where this section differs from older text above, this section wins for new work; `tokens.rs` remains authoritative for token values.

### Surfaces and Edges

- **Image outline**: all artwork (posters, episode thumbnails, avatars, cast photos) carries the `imageOutline` token's 1px pure-white 10% outline. Never a tinted near-white — tinted outlines pick up the surface beneath and read as dirt. Full-bleed hero backdrops and transparent title logos are exempt.
- **Quiet control edge**: secondary/tonal controls filled `surfaceContainerHigh` gain a 1px neutral structural edge (`border-subtle`, white 8%) so they hold their shape over imagery and canvas. Primary buttons stay borderless — the fill is the boundary. One primary action per section stands.
- **Sidebar background** uses a Paper-only `sidebar-bg` (#0F1016) between `surfaceContainerLowest` and `surfaceContainerLow`; add a semantic token when implemented. `border-subtle` (white 8%) stays a Paper-only semantic until the code has an equivalent translucent neutral.

### Player Bar

- **Docked presentation, reaffirmed 2026-09-21:** the footer Player Bar already docks to the bottom of the main content area at full content width, with zero outer margin, zero outer radius and a top hairline. The Accepted Paper Home Composition below superseded this section's older floating-card target. Retain native commands and responsive reflow; reference alignment follows the [desktop synchronization specification](desktop-design-sync-spec.md#docked-footer). Embedded video chrome and Control-Only remain separate compositions.
- Three zones: now-playing (poster 2:3, never square-cropped; title + remaining time; favorite) | transport + integrated progress | icon-only cluster (queue, audio, subtitles, volume, fullscreen). The later native Home contract retains Stop and backend-specific Show video; reference controls do not remove those actions. Labels live in tooltips.
- Progress: the older target was a 6px track with native-blurred sampling, flanking times, buffering and a hover knob/time bubble. Current Library and Detail contracts already use scoped 4px card tracks. The [2026-09-21 synchronization specification](desktop-design-sync-spec.md#reference-derived-presentation-details) defines the implemented 4px resting / 6px hovered footer track and 40px interaction region; it preserves seeking and real media information.
- Intro/outro media segments on the track: 9% white wash plus a 2px tick at each skip boundary. No amber fills, no always-visible skip buttons; the skip affordance appears only while the playhead is inside a segment.
- Queue/audio/subtitle popovers: radius `xl`, `surfaceContainer` fill, 1px `border-subtle`, no header titles, selected row = `primaryContainer` + `secondary` check, max-height with scroll fade + thin scrollbar. Volume slider is permanent (no expand animation).

### Control-Only Window

Control-Only prefers a fixed 480×760 logical-pixel window with native decorations, not a new playback backend. External MPV uses the existing poster/controller view with return-to-Full and Settings actions; Embedded uses the shared video controls below. Full mode restores its previous size with a preferred 1024×640 minimum. On open/restore and App Mode changes, both sizes and minimums are capped to 80% of the current monitor's logical dimensions; Control-Only keeps equal minimum/maximum bounds at the fitted size, while Full remains freely resizable. Main windows are initially hidden and positioned with a 10% monitor-edge inset, then fitted before admission/show. This reserves room for native decorations and desktop controls; it is not an OS work-area query. When monitor information or positioning is unavailable, the native compositor remains authoritative. TV still enters native fullscreen, and fixed native regression probes keep their explicit geometry. Close retains Background Residency and the embedded-pause handshake, not a new quit action. Do not add an iced-drawn titlebar or alter native minimize/maximize/fullscreen behavior as part of player styling.

### Embedded Player Synchronization

Accepted native targets: the [Paper complete player](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/A4P-1) and [Paper minimal player](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/CUA-0). **Implemented and code-level validated; human visual acceptance pending.** [ADR 0045](adr/0045-desktop-series-intro-skipper-preferences.md) records the desktop policy changes confirmed 2026-09-19. Paper remains unchanged. Player chrome changes apply to shared embedded-video presentation in normal, fullscreen, and Control-Only playback, not the home/footer Player Bar or External MPV controller presentation. Global and series Intro Skipper preferences are desktop playback policy, not a new App Mode; the Android client contract is unchanged.

- Cinema chrome stays dark in either app theme. Complete presentation uses a 160px top scrim and 340px bottom scrim, with controls floating directly on the bottom gradient rather than inside a filled card. The 36px horizontal inset becomes 12px on narrow surfaces. Scoped transparency, neutral translucent edges, timeline glow, and the compact green play-method pill live in `widgets/embedded_player.rs`; they do not change global palette, font, shadow, or opacity rules.
- **Compact player controls:** retain Back in the upper-left corner; Information is reached through More, not a second top-corner button. The lower row keeps metadata at left, previous/play-pause/next centered at 40/44/40px with 16px gaps, and Subtitles, Volume, More and Fullscreen at right: four 40px targets with 8px gaps. Volume opens the existing independent 84px slider and mute action on demand; it is not permanently expanded. Metadata and controls reflow before the tools overflow. Do not add always-visible text beside these icon actions.
- **2026-09-21 responsive alignment:** use the [six-width PlayBar reference](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/4-0/735-0) for control arrangement while retaining the current card-free scrim treatment. Keep identity, centered transport, and right-side tools on one row through 768px. Hide the 85×48 thumbnail at ≤900px and truncate both metadata lines independently. Below the single-row fit threshold, reflow without shrinking or clipping controls; below 600px retain 12px outer insets.
- More is a viewport-constrained 300px cinema popover, with 10px padding, 16px outer radius, `surfaceContainer` fill and a scoped black 45% shadow at y=16px, blur=40px. Its 44px rows contain Audio, Viewing Queue, A/B Repeat and Information; real selected-audio, queue-count and repeat-state values appear at right. Keep unknown/loading/failed values explicit. Eligible episodes add a separated 48px Automatic/Manual row with a 34×20 switch and 16px knob. The preference never returns inline at wider widths. Movies retain More but have no series preference row. Open menus hold chrome/cursor visible and block picture shortcuts, not their own controls. Esc and outside presses dismiss without activating the picture. Playback replacement, leaving the player and competing menus/modals retire the popup. Closing Volume cancels only its staged gesture, preserving independent seeks and volume commands already sent to MPV.
- The complete timeline uses a 4px rail, genuine buffered ranges, indigo gradient progress, and a persistent 14px outlined knob. Show elapsed time and remaining / total time, real chapter markers and names, and real intro/credit ranges. Chapters are time points; Intro Skipper ranges are intervals, never inferred from ordinary chapter names. The shared timeline owns input and the viewport-clamped overlay; its render-only track retains cinema decoration. Hover shows time and real labels, preferring Trickplay images and otherwise independently decoding the current authenticated seekable source under the [Seek Preview contract](playback-features-spec.md#seek-preview). Nonseekable streams retain time hints. Missing data produces no invented markers, labels, ranges, or buffer values. Preserve drag previews, release-to-seek, focused keyboard adjustment and busy-input guards; do not migrate the volume slider.
- Episode metadata opens a 320px queue with real 56×32 thumbnails, a highlighted current episode, and a scrollable list capped at 186px. Image demand belongs only to the visible queue viewport; closing or covering the queue retires its image demand. Overflow fades follow measured scroll geometry. Preserve manual scroll state across same-list media changes and temporary Settings coverage; discard stale geometry when the list changes or the popup actually closes.
- Information is a native, right-aligned popover capped at 380px and constrained to the window, using a 16px radius, `#191A21CC` fill and a neutral 1px edge, without an additional cast shadow. The single rounded boundary replaces the former heavy offset shadow, which could be cut into a hard rectangle by the overlay clip. Its filename/title header, actual Direct Play / Direct Stream badge, and Close action precede File, Display, Video, and Audio groups. There is **no pin or fixed-panel feature**, regardless of the Paper icon. Once opened from More, Information remains visible and updated while the transport may auto-hide; close it explicitly, with Esc, or by pressing outside the panel. The whole panel scrolls in short windows so Close remains reachable.
- Populate Information from real MPV properties. Unavailable values remain explicit, never fabricated zeros. Derive the display filename from the raw playback path, separating URL components before decoding so credentials, query parameters, and fragments cannot appear in the filename. GPU timing is the sum of MPV GPU passes (last / average / per-pass peak), **not** total JellyPilot frame time or a whole-frame peak. Source color/HDR metadata is not a claim about display HDR output.
- Full statistics are sampled only while Information is open; buffer-only sampling is limited to visible controls. Closing, hiding, or replacing playback cancels retired observation demand and rejects late replies. Information and the existing MPV stats shortcut are independent entry points; retain the shortcut's MPV OSD behavior.
- Complete and minimal presentation are automatic visibility states, not selectable layouts or App Modes. Leaving a control region hides that region immediately; leaving the player also enters minimal presentation. Retain independent reveal zones: the bottom region reveals bottom controls, the top corners reveal top controls, and continued central pointer movement renews only the cursor. Stationary complete controls retain the 3-second idle timeout. Dragging, keyboard focus within controls, and active menu interaction prevent control hiding; releasing that hold outside the control regions enters minimal immediately. Tab/Shift+Tab reveals controls before focus traversal, while ordinary playback shortcuts keep their independent feedback instead of expanding complete chrome. Focus inside Information alone does not hold the transport open. All chrome visibility changes are instantaneous, with no entrance/exit transition or outgoing visible-but-inert controls.
- Minimal presentation uses the reference's shallow 80px bottom scrim and a read-only, full-width 4px bottom progress line with available real chapter and intro/credit markers; seeking uses the complete timeline after reveal. During playback, the minimal scrim and progress line hide after 3 seconds without central pointer movement extending that timeout. While paused, retain the minimal line and central 72px pause indicator; the indicator appears and disappears immediately, with no animation, and uses a circular contour without continuous corner smoothing. Resuming with complete controls hidden starts a fresh 3-second minimal timeout. Pause never forces complete controls to remain visible. Do **not** apply the Paper paused example's extra 60% opacity to the progress line. The extra paused-state example and its explanatory captions on the Paper artboard are design annotations, not additional runtime content.
- The player skip toggle selects Automatic when on and Manual when off. Changing it for an episode persists a Series Intro Skipper Preference within the active Profile Scope, without changing the global default. Store only values different from the global setting: selecting the global value clears that series' override; changing the global setting also clears every override that now matches it. There is no separate reset action. The global Intro Skipper Setting becomes Automatic / Manual, with legacy Off migrated to Manual and existing Automatic / Manual preserved. Keep this capability episode-only: movies and content without an identified series do not expose the toggle, and this change does not add movie intro/credit fetching or per-movie preferences. Retain existing provider capability boundaries and do not invent missing ranges.
- In Manual mode, a real intro/credit range offers its skip action throughout the current stay in the range, rather than for only three seconds, unless dismissed or used. Leaving and re-entering the range makes the manual action available again; dismissal does not suppress the range for the rest of the Playback Session. The prompt remains independently available even after the minimal timeline hides and does not force complete controls to stay visible. Automatic mode remains silent with at most one attempt per range per Playback Session, including failed attempts. Credit Skip seeks to the range end rather than directly selecting the next episode.
- Preserve captured-input handling, adjacent playback, track selection, truthful statistics, queue image ownership, and existing playback safety boundaries. Do not restyle External MPV or the footer bar to match this embedded-only reference.

Human acceptance (pending): check normal, fullscreen, and Control-Only embedded playback in both app themes and languages; wide/narrow layout and long titles/timestamps; independent top/bottom reveal, immediate region/window exit, and instantaneous visibility changes with matching hit targets; playing minimal presentation disappearing after 3 seconds despite continued picture motion; paused minimal presentation without extra progress opacity or central-indicator animation; resume restarting the minimal timeout; a read-only minimal line and complete seek hover/drag/release; real chapters and intro/credit intervals, including missing data; independent Information visibility, every dismissal path, and the separate MPV stats shortcut; queue thumbnails/current-row reveal, scrolling, short-season replacement, and Settings cover/uncover without losing manual scroll position. Exercise a manual prompt beyond the minimal timeout, dismiss it, leave and re-enter its range, and verify that it never forces complete controls open. Confirm unchanged external-controller and footer-bar presentation. Code-level acceptance covers old Off-to-Manual migration, profile-scoped series persistence across restarts, normalization after either series or global changes, once-only automatic attempts including failure, manual re-entry, and stale observation rejection. Initial delivery passed focused regressions and clippy, `bun run check`, workspace Rust tests, and the isolated headless native smoke gate. Visibility refinements passed focused iced tests/clippy and Rust format checking; the earlier timer/subscription change also passed isolated native startup smoke. Regressions cover immediate exit, minimal expiry, pause/resume, stale wakes, and leaving during a control hold. A real headless MPV smoke also verified production chapter reads and the persistent-prompt duration boundary. Agents did not perform visual acceptance, capture desktop screenshots, or inject desktop input.

### Danmaku Rendering Module

This delivery provides the rendering module and an opt-in native verification scene only. The normal player has no danmaku entry or data source yet. External MPV is excluded; no MPV adapter, online provider, file import, subtitle-stream modification, or synthetic data is added to normal playback.

- `jellypilot_core::danmaku` owns validated immutable tracks, the confirmed playback clock, and shared lane scheduling for right-to-left, top-fixed, and bottom-fixed comments. Colliding or excess comments are dropped rather than queued for a late barrage. Seek reconstruction may reflow lane choices at its lookback boundary.
- `jellypilot_ui::widgets::danmaku` draws cached native shaped paragraphs, not ASS or MPV OSD. It clips to the viewport and passes input through. Scrolling uses renderer redraws; pause, buffering, seeking, stale observations, disabled/empty/exhausted tracks, and fully clipped overlays do not keep a frame loop.
- The clock interpolates confirmed samples for at most 500 ms. A future playback adapter must supply fresh observations and reject retired-generation responses itself; `media_id` is an identity tag, not asynchronous-response authorization.
- Renderer defaults are 24px text, 75% opacity, 50% coverage, 48 simultaneous comments (hard cap 128), 10-second scrolling and 5-second fixed lifetimes. Text keeps its supplied RGB color above a 1px eight-direction cinema-dark outline and a soft downward shadow. The shadow uses the dark `raised` color and 2px vertical offset with a compact five-sample kernel, not the surface-shadow blur radius. Shadow, outline and foreground reuse the same shaped paragraph, share viewport clipping and follow comment opacity; zero opacity leaves no residual effects. Callers reserve top/bottom subtitle space explicitly; the module does not infer subtitle bounds.
- `Style::outline_enabled` and `Style::shadow_enabled` independently enable the effects; both default to `true`. Disabling an effect skips its draw passes without reshaping glyphs or changing lane geometry. These are renderer settings, not persisted player preferences.

Run the isolated scene with `cargo xtask iced danmaku`. It labels its synthetic clock and comments, offers pause/buffering, seek, speed, typography, coverage, opacity, offset, dense-burst and track-replacement controls, and reports clicks that pass through the overlay. Independent 描边 and 阴影 switches apply immediately, including while paused. It opens no media session or network source.

The nonvisual startup gate is `env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET xvfb-run -a cargo xtask iced danmaku --smoke`. It cycles all four outline/shadow combinations through the scene's real toggle handlers across frames, then restores both effects. Passing it proves native scene startup and toggle/frame progress, not rendering performance or appearance.

Human acceptance remains pending: inspect mixed CJK/Latin/RTL and long text, diagonal outline coverage, the downward shadow on light/dark backgrounds, colored foreground legibility, scrolling/fixed lane separation, subtitle-safe insets, resizing, the dense segment, pause/buffering/resume, backward seeks, track replacement and click-through. Real-video, SDR/HDR contrast and integration with actual player controls require separate acceptance once the playback adapter is connected.

### Content Patterns

- **Long overviews**: clamp to 2 lines with an end-fade and a 展开/收起 toggle, shown only when the text actually overflows (measured, not character-counted). Expansion/collapse follows the [desktop motion contract](#2026-09-15-desktop-motion-contract), replacing the former no-animation decision.
- **Library browse**: grid/list segmented toggle; grid posters carry watch-progress bars; long titles single-line ellipsis; infinite scroll shows a loading indicator. List view lanes: index, 40×60 poster, title + episode count, year, rating (amber, tabular-nums), watch progress, favorite — fixed-width slots keep the lanes aligned.
- **Empty/loading/focus**: empty states are centered icon + message + one primary recovery action; loading uses flat breathing skeleton blocks; keyboard focus is a 2px `primary` outer ring.
- **Detail pages** share one skeleton (full-bleed hero with two-layer scrim — bottom fade to canvas plus a left darkening lane for the logo/legibility — action row, info columns, cast carousel, similar posters). 接下来观看 exists only on the series page, never on the single-episode page. Episode rows show watched check + 重看, in-progress bar + 继续, or plain 播放.

### Settings and Account Popover

- Settings uses the scoped [2026-09-13 Settings synchronization](#2026-09-13-settings-synchronization) below: a floating panel over the existing dimmed blurred backdrop, with 208px section navigation and `primaryContainer` / `secondary` selection colors.
- Boolean settings use real switches (40×22 track, 18px knob) — never 开启/关闭 text buttons. Destructive actions (`退出登录`) render in `error` and sit right; recovery actions sit left.
- The Account Popover shows the current identity once in its header; only alternative accounts appear in the switch list. The sidebar's 40×40 avatar target exposes complete username and provider/server information through a wrapping hover/focus hint, suppressed while the menu is open. There is no permanent identity subline or switch chevron in the footer; never substitute a raw device ID for human-readable server identity.

### 2026-09-13 Settings Synchronization

Accepted native target: all eight sections in the [Paper Settings reference](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/2ZF-0), with the [shared switch reference](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/4-0/3ZR-0). Paper remains unchanged; human visual acceptance is pending.

- Settings always uses the normal floating layout in both App Modes and at every window size, targeting 1080×700 and constrained to the available window with 24px outer margins. Its scoped 16px radius and `surface` content background do not retarget other dialogs. Retain the semantic high shadow, neutral 1px edge, live backdrop blur, and existing dismissal/focus behavior.
- The full-height 208px navigation uses `surfaceVariant`, 12px vertical / 10px horizontal padding, and 6px row gaps. Selected rows use `primaryContainer` with `secondary` content. Remove the large Settings header and redundant section titles. The pinned navigation footer contains a 40×40 Close icon with a localized hover/focus hint that includes Esc, rather than a separate decorative keycap. There is no global auto-save guidance; section navigation scrolls independently in short windows so Close remains reachable.
- Content uses 20px vertical / 24px horizontal padding with 20px group separation. Settings groups are flat on the panel surface, not nested Canvas cards. Field/save pairs, subtitle-priority rows, shortcuts, appearance segments, diagnostics, and account management follow their corresponding reference hierarchy.
- There is no compact header, section picker, full-window Settings, or alternate account arrangement. The 208px left navigation remains beside content that fills the remaining width. The right pane scrolls vertically only: never give it a fixed desktop width or move trailing controls outside the viewport behind horizontal scrolling. Control-Only retains Now Playing inert beneath the same dialog and exposed backdrop.
- Every existing setting remains available, including settings absent from Paper. Preserve field Save/Enter handling, immediate selections, validation, persistence failures, backend restart requirements, account safeguards, and shortcut capture. Never claim all changes auto-save. Keep real connection and remote-control states instead of reference sample data.
- Start minimized belongs to Interface beside App Mode, retaining its existing tray-availability and persistence rules. Subtitle priority up/down/remove controls have independent 40×40 hit regions around their existing 14px icons; the first up and last down actions remain disabled. On narrow settings panes the action group wraps without compressing its targets.
- Interface Rendering Backend uses the existing select/popover pattern in Interface (TV: Appearance), separately showing the saved next-start preference and observed current backend. Explain the full restart requirement and Vulkan-only Embedded MPV restriction inline; incompatible choices remain visibly disabled. Keep software recovery available through the command line when the UI cannot start.
- Settings navigation, segmented/select/filter controls, menu rows, subtitle addition, shortcut capture, export, license expansion and Save use a 40px minimum target height. Text may grow the target; do not force a fixed height that clips it. The global Intro Skipper selector is labeled Default skip mode and explains that matching series choices follow the default, retaining ADR 0045's Automatic/Manual normalization.
- Boolean preferences use the shared 40×22 switch with an 18px knob and 2px inset, not On/Off buttons. On uses `primary` / `onPrimary`; off uses `surfaceContainerHighest`, with `onPrimary` in dark mode and the readable `onControl` adaptation in light mode. Preserve disabled styling, keyboard focus, and a 40px-high hit target.
- Keep both themes and all UI languages through existing tokens and localization. Settings-only Catalog styles must not restyle the Sidebar Account Popover, add-account dialog, or confirmation dialogs; the explicitly app-wide switch migration also covers the sign-out confirmation's delete-Watchlist preference.

Human acceptance: check all eight sections in both themes; wide, short, and 480px Control-Only windows; unchanged left-navigation/right-content organization during resizing; visible rightmost controls without horizontal scrolling; reachable navigation and Close during scrolling; localized long labels; visible switch positions/focus; field Save/Enter and error feedback; subtitle ordering; shortcut capture/Esc; account switching and sign-out confirmation; diagnostic menus/export; backdrop dismissal in both App Modes and nested-dialog dismissal priority.

## 2026-09-09 Paper Controls Sync (组件库 02 按钮与控件)

**Controls implementation delivered; human visual acceptance pending.** Scope: the controls artboard only — buttons, icon buttons, filter/season pills, toggle, status tags, inputs, and interaction states. Transition animations are explicitly excluded from this delivery; the season-selector popover remains deferred. Where this section differs from older text above, this section wins for new work; `tokens.rs` remains authoritative for token values. The pill active treatment was synced back into the Paper file in both themes.

### Terminology

- Paper's "SECONDARY · 次按钮" is the quiet action button and maps to the code's **Tonal** variant. The code's `Secondary` variant keeps its existing meaning — the switch-group active chip — and is not the Paper secondary button.

### Size Ladder (统一规范 · 尺寸阶梯)

| Tier | Geometry | Radius | Font | Use |
|---|---|---|---|---|
| M button | H36, PX16, gap 8, icon 15px | `xl` (12) | 14px/600 (Tonal 500) | Primary and Tonal action buttons |
| S button | H32, PY7, PX12 | `lg` (8) | 12px | Compact in-row buttons (episode-card 播放, inline save) |
| Icon button | 36×36, icon 16px | `xl` (12) | — | Icon-only actions; carousel arrows stay an 18px link-style exception |
| Pill | H32, PY8, PX12, gap 7 | `lg` (8) | 12px | Filter/sort pills and the Season Pill |
| Toggle | 40×22 track, 18px knob | `full` | — | Boolean settings |
| Status Tag | H24, PX10, 6px dot | `full` | 12px/600 | Connection/remote-control status |

### Buttons and States

- **2026-09-21 implemented; human visual acceptance pending:** desktop filled primary actions use shared tokens/Catalogs for the Paper action palette: `#4F46E5` default, `#5B55E7` hover, `#4338CA` pressed in both themes. Keep brand/progress primary, switch tracks, selected-state colors and other roles independent; see [shared action-palette synchronization](desktop-design-sync-spec.md#shared-filled-action-palette).
- The filled-action roles are `action`, `actionHover`, `actionPressed`, and `onAction`; `primary` continues to own brand/progress/switch treatment.
- Disabled: `control` fill with `text.muted` content, non-interactive — supersedes the legacy 50% alpha scaling, for buttons and fields alike.
- Pressed has a distinct fill (Primary → `actionPressed`; Tonal → `surfaceContainer`; glass → white/18%). Custom ControlButton styles also supply the actual icon and label colors.
- State transitions remain instantaneous. The Paper 175ms easing treatment is explicitly excluded from this implementation.

### Tonal (Paper Secondary Button)

- Global retarget: `surfaceContainerHigh` fill with a 1px `border-subtle` structural edge and `onControl` content at weight 500; hover uses `controlHover` fill with `onControlHover` content; pressed uses `surfaceContainer`. This applies to every Tonal action button (browse toolbar, settings, detail action rows); the Sidebar menu-action exception stays as scoped. Light mode uses the Paper light counterparts (`surface-container-high` fill, `light-outline-variant` edge) until a translucent light `border-subtle` equivalent is accepted.

### Icon Buttons

- Icon controls use radius `xl`; the reference geometry is 36×36 with a 16px icon, with existing scoped sizes retained where specified. Canvas controls use the neutral Tonal treatment. Hero glass applies over imagery only: white/10% fill and native blur(10), with no decorative border in any interaction state; hover white/24%, pressed white/18%. Its labels/icons are white and blur masks match the glass controls' radii. Functional keyboard focus remains separately visible. Primary actions stay solid and do not request a glass mask. Missing artwork uses ordinary opaque styles.

### Pills

- **Filter Pill**: default `surfaceContainerHigh` fill + 1px `borderSubtle` edge, 12px text. `PillActive` uses `primaryContainer` fill with `secondary` content; browse filters and season buttons now use the `Pill`/`PillActive` pair. Other switch groups retain their existing active treatments.
- **Season Pill**: same pill spec plus a trailing chevron. Detail pages now use one selected-season trigger and a bounded native popover; see [Accepted Paper Detail Composition](#accepted-paper-detail-composition).

### Toggle

- Implemented: 40×22 borderless track, 18px knob, off track `surfaceContainerHighest`, and disabled `control` track with muted knob. The 40px hit target remains.

### Status Tag

- Account and settings status displays use the shared `status_tag` constructor: vertically centered dot and label in H24, with Error mapping for failures. The legacy badge surface remains only for non-tag uses such as Quick Connect's large code/progress panels; it is not a second status-tag implementation.

### Inputs

- Accepted target: `surfaceContainerHigh` fill, radius `xl`, 1px `border-subtle` idle border, 12px text, mono stack for path/parameter values, and inline save buttons at S tier (`lg` radius). The sidebar search frame already uses radius `xl` and the Ctrl-K keycap exists.
- **Deliberate deviation from Paper**: field focus keeps the existing 1px `primary` inset border for any modality; the Paper 2px outer focus ring is not adopted for fields, and the outline-width encoding (1px functional field focus/error, 2px keyboard focus rings) is unchanged. The Paper file's focused-search drawing retains the 2px ring — the design file is not authoritative for this detail.

### Delivery and Verification

- Palette roles: `action`, `actionHover`, `actionPressed`, `onAction`, `borderSubtle`, `imageOutline`, and `sidebarBg`. Light `borderSubtle` preserves the code palette's `outlineVariant` value (`#e7ecf3`), rather than silently recoloring the existing role to Paper's different value.
- `sidebarBg` applies only to the full/compact shell Sidebar. Other `Block` consumers retain `surfaceContainerLowest`. `imageOutline` is available as a token; applying artwork outlines belongs to the separate artwork/card scope.
- Scoped Sidebar menu actions remain borderless at rest; their Catalog radii survive unless a caller explicitly uses `.radius(...)`.
- Post-review verification: `bun run check` and `bun run task rust test iced` passed. Workspace Rust tests passed before the review fixes; the final fixes were rechecked in the affected iced group. No application visual acceptance is claimed.

## Accepted Paper Home Composition

The [Home specification](home-hero-design-spec.md#accepted-paper-home-synchronization) supersedes the older Home/player/Sidebar geometry above. Human visual acceptance remains separate from code-level verification.

- Hero foreground: fixed 440 logical pixels, lower-left identity/actions and lower-right compact selection rail. The original-aspect, full-width Backdrop is independently sized and scrolls with Home; Logo remains preferred over text.
- Keep real Home sections and independent direct resume. Continue Watching may require vertical scrolling; selection never explicitly scrolls the page vertically.
- Hero Favorite/Watchlist target the movie or episode's parent series. The player-bar Favorite independently targets Now Playing's movie/series. Unknown target/status disables mutation with an explanatory hint.
- Sidebar: expanded 220 including the right divider, compact 72; expanded padding 16 vertically/12 horizontally, gaps 8, and 38px navigation/library targets. Its transparent 40px footer row contains the 40×40 avatar and centered Settings, Refresh and Control mode icons. The tool group follows a 4px gap, uses 8px horizontal padding and 4px gaps, and divides remaining width into targets of at least 40px. Tab order follows these four targets; the compact rail retains vertical tools. Full identity wraps in a separate 195px-wide hover/focus hint, never a permanent label. Account Popover targets 340px width, constrained by the window, with radius 16 and padding 10; it anchors 8px above the actual avatar even when refresh failure/retry adds a row below. Long menu addresses retain truncation and full-value hints. Native window decorations and Control-Only behavior are unchanged.
- Player bar remains docked, with metadata/Favorite, transport/seek, and queue/audio/subtitle/volume/fullscreen controls. Preserve direct Stop; reflow at narrow widths rather than discarding controls.
- Fullscreen operates the current playback backend. External MPV receives its fullscreen command. Embedded playback uses the scoped composition below, preserving the concealed browser's widget state when fullscreen is entered from browsing.
- Opening or reopening a playback queue scrolls the current episode into view, centered where the list bounds permit. This uses the rendered row bounds, including wrapped titles, and also runs when an open queue finishes loading. Ordinary redraws preserve manual scrolling.
- Dark and light themes resolve separately through semantic tokens/Catalogs. Hero glass controls stay borderless, including disabled states; keyboard focus remains distinct.

## Accepted Paper Library and Personal Lists

References: [Library Grid TK-0](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/TK-0),
[Library List 23D-0](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/23D-0),
and [Personal Lists 7XI-0](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/7XI-0).
These measurements supersede the older generic browse geometry. Human visual acceptance remains pending.

- Library uses 36px desktop side insets and 28px top spacing, with a 36px/40px heading, 40px minimum filter targets, real result count and keyboard-operable Grid/List segments. The first toolbar row groups viewing state and independent Favorites; the second places count left and sort/presentation controls right.
- At 1148px inner width, Grid shows six approximately 175×262 posters, 20px column gaps, 74px title/metadata areas and 24px row gaps. Sparse paging, loading placeholders and image visibility use the same measured cell geometry.
- List uses a 35px header and 81px rows with 40×60 artwork, 8px thumbnail corners, and aligned index/title/year/rating/resume/favorite lanes. The wide resume lane is 220px and pairs the resolved episode identity/remaining time with an inline play/resume action. Narrow rows reflow metadata without losing actions.
- Grid and List retain the same query, sorting and filters, but keep independent in-memory scroll positions through navigation. Confirmed collection changes update visible flags immediately and refresh server-side membership/order without accepting pre-write deliveries.
- Favorite, watched-state, and local Watchlist writes share one pending slot per item across Detail, Library, Personal Lists, Hero, and Now Playing. All same-item write controls disable together; other items remain independently actionable. Flags and local membership change only after confirmation, never optimistically. Server success must return the requested item and flag; Watchlist storage remains independent of server Favorites.
- Pending writes survive navigation and App Mode changes. Accepted flags update live projections and saved Detail pages; pending reads are superseded before they can restore older flags. Detail failures stay inline only while the originating view is current, otherwise use the existing error Toast. Detail also shows the existing Updating indicator during a pending Watchlist write.
- Personal Lists shows Watchlist, Favorites, then Watch History. Its header has 40px top/36px side spacing; the title uses 36px/40px, sections use 20px/28px, section separation is 28px and title-to-content spacing is 14px. Counts belong to each section. Watchlist/History use four approximately 272×153 landscape cards plus 74px copy areas; Favorites uses six posters. Narrow overviews scroll shelves horizontally; View all pages reflow.
- Library and Personal Lists expose independent 48px circular play and 40px collection actions on artwork hover/keyboard focus. The play action uses a true circular contour without continuous corner smoothing. The play/replay glyph is 18px and centered on both axes within its 48px target, independently of poster size. Outside controls, cards open Detail. Each control owns its tooltip; episode identity and time remain separate from flexible titles.
- Series playback/progress describes only the real native Next Up target. Loading, no target, failed lookup with retry, unavailable media and no resume progress remain distinct; no first-episode fallback is synthesized.
- Successful Favorites, Watchlist and local History removals provide independent Undo notices in the content area above the docked footer. At most three are visible, fewer in short windows. Each receives eight seconds of actual presentation, paused by its own hover/focus/pending Undo; overflow waits FIFO. Failed Undo retains retry, ordinary navigation keeps receipts, and committed scope changes or exit retire them.
- History hiding persists locally per Profile Scope. A strictly newer comparable server last-played observation or successful new local Playback Session restores visibility. Display visible History counts only when known, and retain server cursors for pagination. See [the desktop specification](desktop-design-sync-spec.md) and ADR 0046.
- Footer seeking uses a 4px resting rail, 6px hover/drag rail and 40px hit area; the bar remains docked and retains native controls and narrow-window reflow.
- Footer transport, mute and volume controls also retain independent hit regions at least 40px high without enlarging their existing glyphs. These shared controls remain available in the external Control-Only composition.
- Embedded and responsive seeking/volume use 40px input regions around their existing rails. Player action buttons and detail hero, season-selection, episode-play and track controls use at least 40px targets; keep the larger 44px main transport and existing content text-link presentation. Read-only minimal progress lines retain their visual size and do not become seek targets.
- Personal Lists shelves reserve a separate 16px bottom gutter below the full card copy area for the floating horizontal scrollbar; card dimensions do not include this gutter.
- Artwork has a 1px `imageOutline`. New card progress strips are 4px: poster strips use a white-18% frosted track, landscape strips white-24%, with `primary` progress. Home retains its existing 6px treatment through the same native full-frame masking primitive.
- Rating badges stay artwork-local in both themes: dark-background 65% scrim, 8px corners, light secondary digits and dark-palette `onWarningContainer` stars. Keyboard focus remains separate from pointer hover.
- Counts, ratings, progress and landscape images come from real data. Jellyfin series episode totals use its episode-only recursive count; unknown Emby totals are omitted rather than relabeling descendants or issuing per-card count requests. Watchlist remains a local viewing plan, not Continue Watching.
- Watch History merges server-played and resumable movie/episode records, newest first. It is a latest-item list, not a per-play event log. Timestamps show local calendar dates, with an honest Played fallback when absent; no sample counts or relative-time labels are fabricated. See [Personal Lists contract](sidebar-design-spec.md#3-personal-lists) for paging semantics.

### Saved Filters

The [saved-filter contract](saved-browse-filters-spec.md) adds an independent
personal-navigation destination for device-local named queries. Records show
their name, library snapshot and complete conditions, with Apply, Rename and
Delete. The Browse save action retains the current query. Use existing surface,
field and button Catalogs, wrapping text, bounded scrolling and at least 40px
Desktop targets; TV uses its existing scaled 64px controls and text entry.

Applying a definition retains every condition across Detail and presentation
changes. Expose those conditions with individual removal and clear actions;
mark later query edits Modified without silently overwriting the saved record.
Loading, network failure and a confirmed missing library are separate states.
Input and focus use stable record identity, and saving or renaming failures
retain the entered name. Saved Filters does not merge with Personal Lists,
Favorites, Watchlist or server playlists.

## 2026-09-09 Embedded Player

**Implemented; human visual acceptance pending.** References: [Desktop - 播放器 Player](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/5QE-0) and [responsive player frames](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/4-0/735-0), not the neighboring Apple Blur variant. Scope is embedded playback only; the browser's docked playback bar and external Control-Only screen retain their existing treatment.

- **2026-10-05 global notification revision:** Desktop and TV suppress all global warning/error toasts while the Playback Session is active, including pause and pending start/stop commands. Entering playback hides an existing toast immediately; notifications raised during playback are discarded rather than replayed after exit. Diagnostic recording remains available. New notifications outside playback retain their normal presentation. Player controls and user-requested dialogs follow their own interaction contracts.
- Windowed and fullscreen playback share uncropped, aspect-preserving video and the same controls. The standalone player omits the Sidebar and duplicate docked bar. Back stops successfully before restoring the source page and leaving fullscreen.
- Floating chrome uses scoped `jellypilot-ui::widgets::embedded_player` Catalog styles, independently of the browser theme. Wide composition uses 36px outer insets, 24px horizontal/20px vertical card padding, and `x2l` radius. The 14px timeline row, 16px gap and 48px controls row produce a 118px card. At ≤900 logical pixels the thumbnail is hidden and the card is 114px tall; the single controls row and centered transport remain through the 768px reference. Only smaller widths reflow controls; below 600px, outer insets reduce to 12px.
- The left identity uses real 85×48 landscape artwork, the unprefixed media title, series/episode metadata and remaining time. Metadata truncates within symmetric side slots, without displacing transport. The title/chevron queue trigger is content-sized with 6px horizontal and 4px vertical padding around its 20px line, giving a 28px-high target. The subtitle is separately aligned with the title text and is not clickable; unused side-slot width remains noninteractive. There is no duplicate queue icon on the right. Audio/subtitle menus remain anchored to their controls; Intro skip/dismiss appears above the card.
- The upward queue chevron is shown only when an episode queue is available; movies have no queue chevron. Busy playback can temporarily disable queue activation without removing an otherwise available episode affordance.
- Primary play/pause is 44×44 with an 18px glyph; previous/next have 40px targets and 22px glyphs. Framed Back/audio/subtitle/fullscreen controls use the reference's 36px targets, 12px radius and centered 16px glyphs. The [Right Zone reference](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/6Y8-0) retains its 251×36 extent and 8px visual gaps: audio, subtitles, volume, a 1×18 separator, and fullscreen. Volume retains the 18px glyph and 84px rail. Its 34×36 mute target incorporates the 8px whitespace on each side of the glyph without moving the glyph or rail or overlapping adjacent targets. The square-headband and sound-wave glyphs use the supplied reference geometry, leaving external-player icons unchanged.
- The embedded fullscreen control uses Reicon `maximize` to enter fullscreen and `minimize` to leave it. Both retain the same framed 36px target and centered 16px glyph.
- Centered control buttons apply spacing only between actual icon/label content, not between the content and its centering spacers. Glyph dimensions and pointer-target dimensions are independent.
- Embedded volume follows the [four-state reference](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/4-0/7GC-0): crossed speaker for mute or zero volume, bare speaker through 33%, one wave through 66%, two waves above 66%. These numeric boundaries are an implementation choice; the reference does not specify them. Drag previews update the glyph immediately. All states remain 18px within the unchanged 34×36 target; rest uses white at 85%, hover/press uses white at 100%, and neither paints a background block. Keyboard focus indication remains available.
- Timeline uses a 4px track and persistent 14px indigo knob with a 2px white border; volume uses an 84px white 4px track and reveals its small knob on hover/drag. Timestamps use monospace type. No fabricated buffering or chapter markers are shown when real data is unavailable.
- **2026-10-05 revision:** the user removed progressive live-video blur. Full controls retain the native 340px bottom scrim without video sampling or blur. The scrim stays below all controls and follows Full visibility; Minimal, independent top controls and Floating Popovers keep their accepted behavior. See the [playback feature specification](playback-features-spec.md#embedded-player-progressive-blur).
- Visibility follows the [current embedded-player synchronization contract](#embedded-player-synchronization): immediate control-region exit, transient minimal presentation during playback, and persistent paused indication. Hidden transport reveals near the bottom control area, including a 48px approach band derived from the responsive controls height. The cursor reappears on pointer motion and has its own three-second idle deadline, independent of either control region. Dragging and open menus hold controls and cursor visible; pause, Information, and intro prompts do not. Seek/volume feedback expires independently. Complete-timeline hover shows time and available real labels; the [Seek Preview contract](playback-features-spec.md#seek-preview) adds Trickplay-first images and independent resolved-source decoding without changing the main playback clock. Dragging previews a target and release submits one seek only for fully seekable media. Preview cancellation/retirement clears the image. Keep the 12px tooltip contour, 8px inset and concentric 4px image corners; do not add a debug panel or restyle cinema chrome.
- Left/Right seek five seconds, Up/Down change volume five percentage points within 0–100%, and held arrows repeat. F toggles fullscreen without repeating; Esc leaves fullscreen after menu/modal priority. Space or a video click in an already active window toggles pause; no double-click action. Browsing and captured input do not trigger these player keys.
- Click-to-activate background presses do not toggle playback; explicit play/pause controls, seek, and volume remain operable on that same first click. Focus bookkeeping belongs to the stable window view, survives player mounting, and observes captured menu input in event order. No timed input lockout is used. iced does not expose activation-origin metadata: keyboard/taskbar activation followed by a background click without intervening distinct pointer movement or a key event can also consume one click conservatively.
- Windowed Settings is composed above the player. Search is not opened into an absent Sidebar; fullscreen does not open hidden Settings. Busy controls do not begin new slider drags, but an existing drag retains release delivery through asynchronous commands.
- Slider drag lifetime follows actual pointer press/release, including pressing the existing knob without changing its value. Tooltip or responsive relayouts before the application processes drag-start must not cancel the gesture. Keyboard/wheel adjustments submit immediately without holding a drag open. An actual fullscreen transition cancels unfinished previews and resets the slider's private interaction state, so a later release cannot submit a cancelled target. Clicking the picture while a player menu is open dismisses the menu without toggling playback.
- Seek/volume drafts and accumulated committed targets belong to one display-free adjustment module (`jellypilot-core::now_playing_adjustments`), owned by playback rather than embedded chrome. Repeated keys accumulate from the committed target while transport observations lag; an uncommitted drag draft stays distinct. Relative-key feedback does not replace the slider's preview. Playback Session still owns command ordering and coalescing; widgets own pointer tracking, while embedded presentation owns feedback text, timing, and hover.

Human acceptance: check windowed/fullscreen video proportions, 1099/900/768/400px layouts, true transport centering, thumbnail removal at ≤900px, title-triggered queue and track menus, readable translucent chrome and scrims under both browser themes, bottom-only reveal and independent Back reveal, three-second hiding/cursor recovery, hover/drag times, held arrows, F/Esc, and Back restoring the source page after playback stops. Also switch away and click back onto the picture (no pause toggle), cold timeline (one seek on release), and explicit play/volume controls (first click works); verify normal picture clicks after selecting a menu item. Headless layout tests measure actual card/control bounds and exercise pointer events; native smoke proves startup, not appearance, OS focus-event ordering, or actual media presentation.

## Accepted Paper Detail Composition

**Implemented; human visual acceptance pending.** References: [single episode](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/102-0), [series](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/2BU-0), and [movie](https://app.paper.design/file/01M1XG9QCM2M58ENY2ZVA2YTWA/1-0/2I6-0). This section supersedes older Detail geometry and scrim descriptions, not the Home or player compositions. The 2026-09-15 additions below are implemented alongside the base composition.

- The hero is full-bleed within the content lane, 520 logical pixels high, with centered `Cover` artwork. Unlike actual playback video, decorative Detail Backdrops are deliberately cropped. Logos preserve their intrinsic aspect near the lower-left; unavailable logos fall back to the real title.
- Two independent canvas-colored scrims provide legibility: bottom fade (top-to-bottom alpha 0.30, 0.28 at 45%, 0.72 at 78%, 1.0 at the bottom) and left darkening (0.55 at the left to transparent at 55% width). Both resolve through the active theme.
- Back sits 18px from the top/left, with native 10px blur sampled from the same full hero frame, a scoped 40% canvas tint, and no decorative border. Its localized label, keyboard focus and disabled behavior remain sharp and independent of the blur.
- Metadata, overview and actions live **below** the hero on Canvas. Sections start with 28px top spacing and 36px horizontal insets; content widths below 600px use 18px insets. Metadata is 14px/18px; the overview is 16px/24px. Actions use the 36px M tier with 10px inter-button spacing and wrap instead of disappearing.
- Overview disclosure measures actual shaped text, clamps to two lines with an end fade, and exposes More/Less only on overflow. Expanding text moves subsequent content without resizing the hero. These prose-disclosure links are not primary action buttons.
- The 2026-09-22 subtraction revision removes the duplicate genre/cast summary. Keep the complete Cast section and unique creator information there.
- Series pages use the main playback action for the real Next Up target, with compact played/remaining progress when known; no duplicate Next Up card appears below. The season control is one 32px Season Pill and a bounded, keyboard-operable popover. Choosing the current season closes the menu without reloading; changing seasons preserves exact server IDs. Pending season loads disable selection, and leaving/reloading Detail closes the menu.
- The episode reference contains series-level sample copy; production episode pages keep the actual episode identity and existing current-season neighbor navigation rather than presenting that sample as real data. Next Up resolution remains series-only. Movies have no episode shelf. All three types include Cast and Similar; file-level media information remains available after those core sections.
- Episode rows are flat, with 300×169 artwork, 20px between lanes, 16px titles, 12px metadata and 12px/20px two-line overviews. Below 720px content width, rows stack without losing actions. Play, Resume and Replay retain their actual playback start semantics. Watched rows show a check; in-progress artwork carries the reference's **4px** progress rail, a Detail-specific exception to the older generic 6px target.
- Cast cells are 96px wide with 72px round portraits, 24px spacing, wrapped 12px names/roles, and honest missing-art placeholders. Missing or failed portraits show only the centered Reicon `user2` Outline glyph inside the avatar, with no movie icon or name initial; names and roles remain below. Jellyfin and Emby supply real names, roles and tagged portrait references; no reference assets or fabricated credits are bundled. Each credit has a separate visibility slot even when multiple roles share an image, while the underlying image cache remains shared.
- Similar cards are 150×225 posters with 18px spacing and real title/year/type metadata. Both Cast and Similar scroll horizontally, retain measured visibility admission, and show explicit empty states. Decorative outlines and placeholders preserve the requested image box; they must not inflate an unbounded scroll layout.
- Premiere dates preserve the server's calendar date rather than shifting midnight through the desktop time zone. Missing dates, portraits and roles remain absent or use the established empty presentation.

Human acceptance: compare a movie, series and episode against the references in both themes; check hero crop/logo/scrims, below-hero copy, season popover and its dismissal, one main series playback action with truthful progress, Play/Resume/Replay, long-text disclosure, real cast photos/roles, horizontal shelves, and narrow-width reflow. Headless tests exercise layout and pointer/state behavior; they do not establish visual acceptance.

### 2026-09-15 Media Specifications and Parent Series Navigation

**Implemented; human visual acceptance pending.** The updated single-episode and movie references above add a Media Specifications row between metadata and overview, plus a read-only track popover. These rules apply across the movie, episode and series detail family; they supersede only the affected presentation rules above. Existing Hero composition, real episode identity, section ordering and playback semantics remain unchanged.

#### Scope and Source Ownership

- Movies and individual episodes show Media Specifications. Series details have no series-wide specifications, do not borrow the Next Up episode's specifications, and do not add per-episode specifications to the season list.
- Continue using the first media source returned by the server. The top summary, track popovers and bottom media information describe the same source; never combine video facts or tracks across versions.
- When multiple sources are available, explicitly identify the summary as describing the first media version. There is no version selector, and this source is not promised to be the version eventually chosen for playback.
- Specifications describe source media, not effective playback output or device capabilities. HEVC alone is not evidence of HDR; EAC3 alone is not evidence of Dolby Atmos. Show a specific format only when the server metadata supports it; otherwise use the available ordinary codec/channel facts.

#### Specifications Row and Track Popovers

- The 2026-09-22 summary contains resolution and dynamic range as unboxed static text, followed by interactive audio and subtitle controls, between item metadata and overview. Video codec and frame rate remain in Complete Media Information. Use actual server facts, never the reference's sample values.
- Audio and subtitle summaries prefer a track explicitly marked default in the source metadata, otherwise the first track in server order. This choice does not resolve user preferences or predict the track the backend will play.
- `+N` counts the other tracks of that type in the same source, not additional languages or tracks from other versions. Do not merge tracks sharing a language; each remains a separate entry.
- Clicking the entire audio or subtitle chip opens its read-only track list. Preserve real language, format and default-track information. The Paper selected-row highlight and checkmark are deliberately not adopted: a default marker is metadata, not a selected playback state.
- The popovers do not select tracks, change preferences, start playback or control an active Playback Session. They have no “disable subtitles” action; Direct Playback remains unchanged.
- Only one track popover is open at a time. Support keyboard opening and dismissal; Esc, outside click and navigation close it. Bound long lists to the available viewport with scrolling rather than clipping inaccessible rows.
- Omit unknown specification fields rather than inventing values. Keep known tracks with missing language metadata and label their language as unknown. Distinguish explicitly absent subtitles from unavailable subtitle metadata; unavailable data must not be presented as a confirmed zero-track count.
- Chips wrap at narrow widths rather than disappearing or overflowing. Adapt their treatment through the existing light/dark theme tokens rather than copying hard-coded dark-only colors from Paper.

#### Complete Media Information Alignment

- Keep the full media-information section after the existing core sections for movies and episodes, including video, audio, subtitles, container, file size and bitrate when available. The top summary does not replace or silently remove this information.
- Align the section heading and information body to the same content insets as overview, summary, cast and similar sections. Remove the extra inner indentation that currently shifts the information body away from that shared edge.
- At wide widths, use consistent label and value columns across all information rows; allow long track descriptions and values to wrap. At narrow widths, stack labels above values without losing fields.

#### Episode to Parent Series

- Make the parent series name in the episode metadata area a discoverable, keyboard-operable text link. Keep the episode title separate; do not add a competing action-row button or make the Title Logo the navigation control.
- Follow the episode's server-provided parent series ID, never a name-based guess. Without a usable parent ID, retain any available series name as plain text rather than offering a broken link.
- Open the parent series detail at the top and preselect the episode's season using the real server season identity. If that season cannot be identified or is unavailable, use the series page's normal default season.
- Do not auto-scroll to the originating episode, start playback or change Next Up. Favorites, Watchlist and watched actions on the episode still target the episode.
- This is parent navigation, not Back: Back continues to follow browsing history, which may lead to Video Home, search or Personal Lists.

#### Delivery and Acceptance

The desktop implementation and shared media-info/FFI contracts are delivered; Paper references remain unchanged. Headless regressions cover provider metadata boundaries, default-first summaries, long-text layout, keyboard popover behavior, and originating-season navigation through retry and history restoration. Workspace checks/tests and the isolated native first-frame smoke gate pass; these checks do not establish visual acceptance. No new ADR is needed for these presentation and information-ownership rules.

Human acceptance: compare all three detail types in both themes and at narrow widths; check truthful resolution/range summaries and complete codec/frame-rate information, default-first track summaries and `+N` counts, same-language tracks, missing/default-less metadata, confirmed no-subtitle versus unavailable data, multi-source disclosure, long read-only popovers and keyboard dismissal, complete bottom-information alignment, and absent series-wide specifications. From a non-first-season episode opened through home, search or Personal Lists, check the series-name link, top-of-series arrival with the originating season selected, missing-parent/season fallbacks, and unchanged Back, Next Up and playback behavior.


### 2026-10-08 Sticky navigation backdrop

Desktop Library/Search titles, filters and presentation controls now pin to the top of their
own Scrollable. Detail Back navigation uses the same surface above the hero and subsequent
sections; its previous hero-image-only sampling is replaced by the live page backdrop.
Sidebar, TV navigation and player controls retain their existing surfaces and behavior.

`TOKENS.navigation_blur` owns sigma 20 logical px, an 88 px falloff within the bottom of
the measured navigation height, and a 92% canvas tint underneath controls. For shorter
navigation, the falloff spans its height. Blur and tint fade vertically to zero at the
navigation's bottom edge; content below that edge stays sharp, including the first poster
row before scrolling. The wgpu renderer
samples the page already drawn in scene order; navigation text, controls and independent
popover/tooltip overlays draw afterwards. The wrapper stays inside Scrollable so native
scrollbars draw after the blur and remain clear. Software rendering uses an opaque canvas
surface without blur. No transition or timer is introduced, including with reduced motion.

Browse retains sparse artwork-grid viewport measurement, page-specific scroll IDs, filters,
retry banners and focus behavior. Loading placeholders do not carry result scroll IDs or
update result viewport state. The page scroll memory restores real results and the independent
Grid/List offsets after layout. Result identity changes reset Scrollable's drag/touch state
before restoration, including Loading settlement, while preserving toolbar focus. Detail keeps its original hero/section heights
and Back action. Retry banners remain outside the scrolling scene. Navigation owns pointer hits in
its measured bounds so obscured cards cannot activate through its surface.

Human acceptance: check Library and Search scrolling in light/dark themes and a narrow
window with wrapped filters; open sort/Save Filters menus and verify focus and popup anchors
while scrolled; on Detail scroll past the hero, use Back, and check the scrollbar remains
sharp. Native smoke and headless tests establish startup/behavior, not visual acceptance.

## 2026-10-28 UI geometry consistency

This correction preserves the accepted compositions, colors and interaction contracts:

- Sidebar loading and ready library rows reserve the same 38px height, including the compact rail.
- Sparse grids derive their final extent from their own row pitch and cell height. Zero-gap List rows must expose the complete last row; Grid layouts must not leave an extra trailing row gap.
- Detail episode progress uses the shared full-artwork mask with a 4px bottom reveal, not a separately rounded inset strip. Loading artwork/actions and Similar-card copy retain ready-state radii and dimensions. Ready Home card and selection-rail artwork carries the existing `imageOutline`.
- Wrapped controls keep vertical separation. Login cards shrink to available width; account actions, diagnostics and long recovery messages wrap instead of displacing adjacent controls. Shared button labels, tooltips and toast messages allow glyph-level wrapping for unbroken values. Single-line ellipsis draws nothing when even the ellipsis cannot fit.
- External MPV Control-Only keeps queue/audio/subtitle actions icon-only with tooltips and a permanent volume slider; title and caption truncate independently. Embedded transport uses the compact four-action, 184px tools group and demand-open Volume described above.
- TV poster artwork uses a constant 2px inset and concentric 12px/10px frame/image corners at both supported scales; missing backdrops stay square. Fixed-height Settings values truncate while reserving their toggle/chevron slots. Explicit Up Next start positions display their real resume time.
- Android Appearance groups share one content inset; multiline empty/error states, cast captions and track continuation hints follow their centered containers. Phone player bottom-chrome measurements include padding in both ordinary and reflow layouts; see the [Android presentation contract](android-client-design-spec.md#prototype-and-presentation-contract).

Code-level validation: shared-workspace Rust tests, the iced test group, `bun run check`,
`bun run task android check`, and desktop/TV Xvfb startup smoke passed. Android lint still
reports 60 warnings across its three modules; this is not a warning-free result.
Human acceptance remains required: check both themes/languages, narrow and short windows,
loading-to-ready transitions, final list rows, episode progress corners, TV focused posters,
and Android large-text player/Appearance layouts. Startup smoke does not verify appearance.

## Interaction simplification

Keep primary task labels and meaningful state; remove repeated labels and decoration rather than
features. Play/Resume, Sign in/Sign out, Clear queue, Undo/Retry, watched state, sort/filter values,
track names, and TV navigation remain explicit. Do not use an ambiguous glyph for Rename,
Play next versus Add to queue, or A/B point operations.

- Desktop secondary Close, Refresh, Copy, Favorite/Watchlist, queue reorder/remove and saved-filter
  Delete use recognizable icons and localized pointer/keyboard-focus hints. New compact actions
  retain at least 40×40 targets, selected/disabled feedback, stable identities and existing guards.
  The dense Sidebar search keeps its established inset geometry.
- Settings no longer repeats Close as text plus an Esc keycap. Error/Undo notices use quiet,
  reachable icon dismissals; actionable failure and Undo/Retry copy remains.
- Playback tools fit their content up to the window-height cap instead of reserving an empty tall
  sheet. Close stays outside the scrolling body; the compact Refresh action remains available
  under its existing admission rules. Information uses its rounded edge without a black shadow.
- Android uses 48dp Refresh, player Settings and tablet Watchlist icons with existing localized
  content descriptions. Player-panel Close has no second inset background. Connections exposes
  one confirmed Sign out action per saved account, without repeating the active account at the
  bottom. TV filters omit the idle instructional subtitle but retain pending-change status and
  contextual remote-control hints.

Validation: `bun run check` and the shared-workspace Rust tests passed. After removing obsolete
text-width and total-panel-height assertions, the iced package group, focused Clippy and Rust
format checks passed; behavioral reachability/scroll/focus checks remain. Android check passed
111 app host tests, with zero lint errors and 60 warnings across the three modules. The native
first-frame smoke exited successfully under isolated Xvfb, D-Bus and configuration directories.
These are code-level/startup results, not visual acceptance or new native screen-reader support.

Human acceptance: inspect the Information edge over bright and dark video; compare narrow/short
desktop windows in both themes and languages; Tab through icon actions and verify their hints,
selected states and disabled boundaries. Check Android large text/TalkBack and TV remote focus.
No physical-device, screen-color or screenshot acceptance is claimed.

## Compact embedded controls and stable preview

The compact player synchronization keeps native window decorations, Control-Only geometry,
return-to-Full, close/hide semantics, TV/Android surfaces and the footer Player Bar unchanged.
Subtitles retain their primary/secondary editor; Audio selects real MPV tracks; Viewing Queue
and A/B Repeat open the existing independent panels. The season queue remains reachable
through episode metadata without a decorative chevron.

Preview images occupy a stable 240×135 slot inside a 256×179 card: 8px padding, an 8px
image/text gap and a fixed 20px line of bold 14px monospace time/real labels. Long labels
truncate rather than changing the card height. Image aspect ratio is preserved inside the
slot; narrow timelines shrink it proportionally. The card uses radius 12, image radius 8,
opaque `#191A21` fill and a scoped black 45% shadow at y=8px, blur=24px. This is an explicit
Paper contour exception, not a change to shared concentric-radius tokens.
The card bottom sits 22px above the 4px visual rail center (24px from its bottom edge);
the shared timeline's 40px input region therefore uses a 2px preview gap. Pointer Y and
decoded-image aspect changes cannot move the card vertically. Actual viewport clamping
still applies. Missing images retain truthful time/label hints, not a stale image.
The decoder, authentication/source leases, cancellation and keyboard/drag semantics are
unchanged; see [Seek Preview](playback-features-spec.md#seek-preview).

No video blur, glass sampling or hidden inline control is restored. Historical Paper names
such as FrostedPanel describe design layers, not an implemented blur effect.

Validation: focused iced tests and Clippy passed; `bun run check` passed all gates including
46 script tests. Workspace Rust tests passed 1711 independent cases, with one existing
ignored lifecycle helper; the private D-Bus child is not counted twice. Isolated Xvfb/D-Bus
native first-frame smoke exited successfully. Xvfb/portal/XRandR/DRI3 warnings remain;
this is startup evidence, not hardware presentation or visual acceptance.

Regression coverage measures actual software-renderer layout and overlay draw bounds at
left/center/right hover positions, within-target pointer Y changes and multiple image
aspect ratios. Real popup interactions cover 1440×900, 768×576 and 480×480 layouts, skip
selection, mute/slider isolation, dismissal capture and cancellation of an unfinished
volume gesture without discarding another control's state.

Human acceptance remains pending: inspect both themes/languages and long metadata in normal,
fullscreen and Control-Only video; check 22px preview clearance over bright/dark footage,
frame changes during hover/drag and time-only fallback; exercise More, audio selection,
both subtitle roles, Viewing Queue, A/B Repeat, automatic skip and independent Information;
confirm native close/hide, return-to-Full and fullscreen behavior. No desktop capture/input
automation or Windows/macOS visual acceptance was performed.

## Native picture-in-picture

PiP is a separate video-first window, not a compact variant of the main application shell.
Its dark cinema surface reuses the player's existing scrims and control styles; there is
no new blur, palette or main-window decoration change. The header truncates the real media
title and provides Return and Close; the footer centers Play/Pause and the current time.
These controls use 40px targets and localized labels/tooltips.

The video background initiates native window dragging. Six-pixel edge zones and twelve-pixel
corner zones initiate native resizing; control presses do not also drag the window.
Controls hide after idle, reveal on pointer movement or keyboard interaction, and remain
available while focused or reporting a transition failure. Hidden controls release their
hit targets. Keyboard traversal is scoped to the window's own controls.

The main player becomes a truthful “Playing in picture-in-picture” placeholder with Return
and, in Full mode, Back to library. Its menus and playback tools are not duplicated in
the small window. Session and close behavior are defined in the
[playback feature contract](playback-features-spec.md#native-picture-in-picture).

Headless interaction coverage exercises English and Chinese at 280×158, 480×270 and
280×480, including control hit isolation, dragging, corners and hidden hit targets.
Human acceptance remains required: inspect long titles and subtitles over bright/dark
footage, keyboard focus and idle controls, native dragging/resizing, return from fullscreen,
main-window close while playing, and repeated return/re-entry. Check niri floating placement
and workspace behavior separately; an application topmost request is not a Wayland guarantee.
Windows native playback and desktop appearance were not exercised by the Linux checks.
