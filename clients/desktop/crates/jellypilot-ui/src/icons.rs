//! Curated Reicon outline/filled SVG icon catalog and iced widget helpers.

use std::sync::LazyLock;

use iced::widget::svg::{self, Handle, Svg};
use iced::{Color, Length, Theme};

use crate::tokens::{palette, ThemePalette};
use crate::variants::ButtonVariant;

/// Default icon dimension in logical pixels (18.0px).
pub const DEFAULT_ICON_SIZE: f32 = IconSize::MD;

/// Semantic icon size constants in logical pixels.
pub const ICON_SIZE_XS: f32 = IconSize::XS;
pub const ICON_SIZE_SM: f32 = IconSize::SM;
pub const ICON_SIZE_MD: f32 = IconSize::MD;
pub const ICON_SIZE_LG: f32 = IconSize::LG;
pub const ICON_SIZE_XL: f32 = IconSize::XL;
pub const ICON_SIZE_2XL: f32 = IconSize::X2L;

/// Semantic icon sizes in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IconSize {
    /// 14.0px — Compact inline icons, badges, and dense actions.
    Xs,
    /// 16.0px — Standard buttons, menu items, and input adornments.
    Sm,
    /// 18.0px — Primary navigation, prominent actions, default size.
    Md,
    /// 20.0px — Transport controls, section headers.
    Lg,
    /// 24.0px — Large display icons.
    Xl,
    /// 28.0px — Hero display icons (e.g. QR codes, splash indicators).
    X2l,
    /// Custom size in logical pixels.
    Custom(f32),
}

impl IconSize {
    pub const XS: f32 = 14.0;
    pub const SM: f32 = 16.0;
    pub const MD: f32 = 18.0;
    pub const LG: f32 = 20.0;
    pub const XL: f32 = 24.0;
    pub const X2L: f32 = 28.0;

    /// Logical pixel dimension for this size variant.
    #[must_use]
    pub const fn pixels(self) -> f32 {
        match self {
            Self::Xs => Self::XS,
            Self::Sm => Self::SM,
            Self::Md => Self::MD,
            Self::Lg => Self::LG,
            Self::Xl => Self::XL,
            Self::X2l => Self::X2L,
            Self::Custom(px) => px,
        }
    }
}

impl From<IconSize> for f32 {
    fn from(size: IconSize) -> Self {
        size.pixels()
    }
}

impl From<f32> for IconSize {
    fn from(px: f32) -> Self {
        if (px - IconSize::XS).abs() < f32::EPSILON {
            Self::Xs
        } else if (px - IconSize::SM).abs() < f32::EPSILON {
            Self::Sm
        } else if (px - IconSize::MD).abs() < f32::EPSILON {
            Self::Md
        } else if (px - IconSize::LG).abs() < f32::EPSILON {
            Self::Lg
        } else if (px - IconSize::XL).abs() < f32::EPSILON {
            Self::Xl
        } else if (px - IconSize::X2L).abs() < f32::EPSILON {
            Self::X2l
        } else {
            Self::Custom(px)
        }
    }
}

const ICON_COUNT: usize = Icon::all().len();
static ICON_HANDLES: LazyLock<[Handle; ICON_COUNT]> = LazyLock::new(|| {
    let mut handles = std::array::from_fn(|_| Handle::from_memory(&[]));
    for icon in Icon::all() {
        handles[icon.index()] = Handle::from_memory(icon.bytes());
    }
    handles
});

/// Semantic icon variants vendored from Reicon icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    // Media transport
    Play,
    Pause,
    Stop,
    Previous,
    Next,
    VolumeLow,
    VolumeMedium,
    VolumeMuted,
    VolumeLoud,
    VolumeMute,
    AudioTrack,
    HeadphonesSquare,
    Subtitles,
    IntroSkip,
    Playlist,
    More,
    Repeat,

    // Navigation & library types
    Home,
    Movie,
    Tv,
    Music,
    Photo,
    Folder,
    Search,
    Settings,

    // Actions & state toggles
    Copy,
    Heart,
    HeartFilled,
    Bookmark,
    BookmarkFilled,
    Check,
    CircleCheck,
    Circle,
    CircleDot,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    ArrowUp,
    ArrowDown,
    SortAscending,
    SortDescending,
    Filter,
    Refresh,
    Trash,
    Close,
    Sun,
    Moon,

    // Settings & diagnostics
    Server,
    Cpu,
    Sliders,
    Keyboard,
    Database,
    Activity,
    Info,
    Warning,
    Error,

    // Login & authentication
    QrCode,
    Lock,
    User,
    User2,
    UserCheck,
    // App mode switching
    ControlMode,
    PictureInPicture,
    ArrowsMaximize,
    ArrowsMinimize,

    // Diagnostics export
    Download,
    Grid,
    List,
}

impl Icon {
    /// Returns the raw SVG byte slice for this icon.
    #[must_use]
    pub const fn bytes(self) -> &'static [u8] {
        match self {
            Self::Play => include_bytes!("../../../../../assets/ui/icons/player-play.svg"),
            Self::Pause => include_bytes!("../../../../../assets/ui/icons/player-pause.svg"),
            Self::Stop => include_bytes!("../../../../../assets/ui/icons/player-stop.svg"),
            Self::Previous => include_bytes!("../../../../../assets/ui/icons/player-skip-back.svg"),
            Self::Next => include_bytes!("../../../../../assets/ui/icons/player-skip-forward.svg"),
            Self::VolumeLow => include_bytes!("../../../../../assets/ui/icons/volume.svg"),
            Self::VolumeMedium => {
                include_bytes!("../../../../../assets/ui/icons/volume-medium.svg")
            }
            Self::VolumeMuted => include_bytes!("../../../../../assets/ui/icons/volume-muted.svg"),
            Self::VolumeLoud => include_bytes!("../../../../../assets/ui/icons/volume-loud.svg"),
            Self::VolumeMute => include_bytes!("../../../../../assets/ui/icons/volume-off.svg"),
            Self::AudioTrack => include_bytes!("../../../../../assets/ui/icons/headphones.svg"),
            Self::HeadphonesSquare => {
                include_bytes!("../../../../../assets/ui/icons/headphones-square.svg")
            }
            Self::Subtitles => include_bytes!("../../../../../assets/ui/icons/subtitles.svg"),
            Self::IntroSkip => include_bytes!("../../../../../assets/ui/icons/sparkles.svg"),
            Self::Playlist => include_bytes!("../../../../../assets/ui/icons/playlist.svg"),
            Self::More => include_bytes!("../../../../../assets/ui/icons/dots.svg"),
            Self::Repeat => include_bytes!("../../../../../assets/ui/icons/repeat.svg"),

            Self::Home => include_bytes!("../../../../../assets/ui/icons/home.svg"),
            Self::Movie => include_bytes!("../../../../../assets/ui/icons/movie.svg"),
            Self::Tv => include_bytes!("../../../../../assets/ui/icons/device-tv.svg"),
            Self::Music => include_bytes!("../../../../../assets/ui/icons/music.svg"),
            Self::Photo => include_bytes!("../../../../../assets/ui/icons/photo.svg"),
            Self::Folder => include_bytes!("../../../../../assets/ui/icons/folder.svg"),
            Self::Search => include_bytes!("../../../../../assets/ui/icons/search.svg"),
            Self::Settings => include_bytes!("../../../../../assets/ui/icons/settings.svg"),

            Self::Copy => include_bytes!("../../../../../assets/ui/icons/copy.svg"),
            Self::Heart => include_bytes!("../../../../../assets/ui/icons/heart.svg"),
            Self::HeartFilled => include_bytes!("../../../../../assets/ui/icons/heart-filled.svg"),
            Self::Bookmark => include_bytes!("../../../../../assets/ui/icons/bookmark.svg"),
            Self::BookmarkFilled => {
                include_bytes!("../../../../../assets/ui/icons/bookmark-filled.svg")
            }
            Self::Check => include_bytes!("../../../../../assets/ui/icons/check.svg"),
            Self::CircleCheck => include_bytes!("../../../../../assets/ui/icons/circle-check.svg"),
            Self::Circle => include_bytes!("../../../../../assets/ui/icons/circle.svg"),
            Self::CircleDot => include_bytes!("../../../../../assets/ui/icons/circle-dot.svg"),
            Self::ChevronLeft => include_bytes!("../../../../../assets/ui/icons/chevron-left.svg"),
            Self::ChevronRight => {
                include_bytes!("../../../../../assets/ui/icons/chevron-right.svg")
            }
            Self::ChevronUp => include_bytes!("../../../../../assets/ui/icons/chevron-up.svg"),
            Self::ChevronDown => include_bytes!("../../../../../assets/ui/icons/chevron-down.svg"),
            Self::ArrowUp => include_bytes!("../../../../../assets/ui/icons/arrow-up.svg"),
            Self::ArrowDown => include_bytes!("../../../../../assets/ui/icons/arrow-down.svg"),
            Self::SortAscending => {
                include_bytes!("../../../../../assets/ui/icons/sort-ascending.svg")
            }
            Self::SortDescending => {
                include_bytes!("../../../../../assets/ui/icons/sort-descending.svg")
            }
            Self::Filter => include_bytes!("../../../../../assets/ui/icons/filter.svg"),
            Self::Refresh => include_bytes!("../../../../../assets/ui/icons/refresh.svg"),
            Self::Trash => include_bytes!("../../../../../assets/ui/icons/trash.svg"),
            Self::Close => include_bytes!("../../../../../assets/ui/icons/x.svg"),
            Self::Sun => include_bytes!("../../../../../assets/ui/icons/sun.svg"),
            Self::Moon => include_bytes!("../../../../../assets/ui/icons/moon.svg"),

            Self::Server => include_bytes!("../../../../../assets/ui/icons/server.svg"),
            Self::Cpu => include_bytes!("../../../../../assets/ui/icons/cpu.svg"),
            Self::Sliders => include_bytes!("../../../../../assets/ui/icons/adjustments.svg"),
            Self::Keyboard => include_bytes!("../../../../../assets/ui/icons/keyboard.svg"),
            Self::Database => include_bytes!("../../../../../assets/ui/icons/database.svg"),
            Self::Activity => include_bytes!("../../../../../assets/ui/icons/activity.svg"),
            Self::Info => include_bytes!("../../../../../assets/ui/icons/info-circle.svg"),
            Self::Warning => include_bytes!("../../../../../assets/ui/icons/alert-triangle.svg"),
            Self::Error => include_bytes!("../../../../../assets/ui/icons/alert-circle.svg"),

            Self::QrCode => include_bytes!("../../../../../assets/ui/icons/qrcode.svg"),
            Self::Lock => include_bytes!("../../../../../assets/ui/icons/lock.svg"),
            Self::User => include_bytes!("../../../../../assets/ui/icons/user.svg"),
            Self::User2 => include_bytes!("../../../../../assets/ui/icons/user2.svg"),
            Self::UserCheck => include_bytes!("../../../../../assets/ui/icons/user-check.svg"),
            Self::ControlMode => include_bytes!("../../../../../assets/ui/icons/control-mode.svg"),
            Self::PictureInPicture => {
                include_bytes!("../../../../../assets/ui/icons/picture-in-picture.svg")
            }
            Self::ArrowsMaximize => {
                include_bytes!("../../../../../assets/ui/icons/arrows-maximize.svg")
            }
            Self::ArrowsMinimize => {
                include_bytes!("../../../../../assets/ui/icons/arrows-minimize.svg")
            }
            Self::Download => include_bytes!("../../../../../assets/ui/icons/download.svg"),
            Self::Grid => include_bytes!("../../../../../assets/ui/icons/grid.svg"),
            Self::List => include_bytes!("../../../../../assets/ui/icons/list.svg"),
        }
    }

    /// Returns the zero-based index of this icon variant.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Returns a cached iced SVG handle cloned for this icon.
    #[must_use]
    pub fn handle(self) -> Handle {
        ICON_HANDLES[self.index()].clone()
    }

    /// Resolves an appropriate icon for a media library collection type string.
    #[must_use]
    pub fn for_collection_type(collection_type: &str) -> Self {
        let normalized = collection_type.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "movies" | "movie" | "films" | "film" | "videos" | "video" => Self::Movie,
            "tvshows" | "tvshow" | "series" | "shows" | "show" | "tv" => Self::Tv,
            "music" | "songs" | "audio" | "audiobooks" => Self::Music,
            "photos" | "photo" | "homevideos" | "pictures" => Self::Photo,
            _ => Self::Folder,
        }
    }

    /// Slice of all defined [`Icon`] variants.
    #[must_use]
    pub const fn all() -> &'static [Self] {
        &[
            Self::Play,
            Self::Pause,
            Self::Stop,
            Self::Previous,
            Self::Next,
            Self::VolumeLow,
            Self::VolumeMedium,
            Self::VolumeMuted,
            Self::VolumeLoud,
            Self::VolumeMute,
            Self::AudioTrack,
            Self::HeadphonesSquare,
            Self::Subtitles,
            Self::IntroSkip,
            Self::Playlist,
            Self::More,
            Self::Repeat,
            Self::Home,
            Self::Movie,
            Self::Tv,
            Self::Music,
            Self::Photo,
            Self::Folder,
            Self::Search,
            Self::Settings,
            Self::Copy,
            Self::Heart,
            Self::HeartFilled,
            Self::Bookmark,
            Self::BookmarkFilled,
            Self::Check,
            Self::CircleCheck,
            Self::Circle,
            Self::CircleDot,
            Self::ChevronLeft,
            Self::ChevronRight,
            Self::ChevronUp,
            Self::ChevronDown,
            Self::ArrowUp,
            Self::ArrowDown,
            Self::SortAscending,
            Self::SortDescending,
            Self::Filter,
            Self::Refresh,
            Self::Trash,
            Self::Close,
            Self::Sun,
            Self::Moon,
            Self::Server,
            Self::Cpu,
            Self::Sliders,
            Self::Keyboard,
            Self::Database,
            Self::Activity,
            Self::Info,
            Self::Warning,
            Self::Error,
            Self::QrCode,
            Self::Lock,
            Self::User,
            Self::User2,
            Self::UserCheck,
            Self::ControlMode,
            Self::PictureInPicture,
            Self::ArrowsMaximize,
            Self::ArrowsMinimize,
            Self::Download,
            Self::Grid,
            Self::List,
        ]
    }
}

/// Interaction states used by icons owned by a [`crate::widgets::ControlButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconControlState {
    Rest,
    Hovered,
    Disabled,
}

fn control_color(
    palette: &ThemePalette,
    variant: ButtonVariant,
    hovered: bool,
    disabled: bool,
) -> Color {
    let colors = palette.colors;

    if disabled {
        return palette.text.muted;
    }

    match variant {
        ButtonVariant::Primary => colors.onAction,
        ButtonVariant::Secondary => colors.onSecondaryContainer,
        ButtonVariant::TonalActive => colors.onControlHover,
        ButtonVariant::PillActive => colors.secondary,
        ButtonVariant::Tonal | ButtonVariant::Icon | ButtonVariant::Pill if hovered => {
            colors.onControlHover
        }
        ButtonVariant::Tonal | ButtonVariant::Icon | ButtonVariant::Pill => colors.onControl,
        ButtonVariant::Text if hovered => palette.text.heading,
        ButtonVariant::Text => palette.text.body,
    }
}

/// Creates a standard-sized iced `Svg` widget with default surface text color.
pub fn icon<'a>(icon: Icon) -> Svg<'a, Theme> {
    icon_sized(icon, IconSize::Md)
}

/// Creates an iced `Svg` widget with explicit size and default surface text color.
pub fn icon_sized<'a>(icon: Icon, size: impl Into<IconSize>) -> Svg<'a, Theme> {
    let px = size.into().pixels();
    Svg::new(icon.handle())
        .width(Length::Fixed(px))
        .height(Length::Fixed(px))
        .style(|theme: &Theme, _status| svg::Style {
            color: Some(palette(theme).colors.onSurface),
        })
}

/// Creates an iced `Svg` widget with explicit size and color styling.
pub fn icon_with_color<'a>(icon: Icon, size: impl Into<IconSize>, color: Color) -> Svg<'a, Theme> {
    let px = size.into().pixels();
    Svg::new(icon.handle())
        .width(Length::Fixed(px))
        .height(Length::Fixed(px))
        .style(move |_theme: &Theme, _status| svg::Style { color: Some(color) })
}

/// Creates an iced `Svg` with a fixed color for a whole-control interaction state.
pub fn icon_for_control_state<'a>(
    icon: Icon,
    size: impl Into<IconSize>,
    variant: ButtonVariant,
    state: IconControlState,
) -> Svg<'a, Theme> {
    let px = size.into().pixels();
    Svg::new(icon.handle())
        .width(Length::Fixed(px))
        .height(Length::Fixed(px))
        .style(move |theme: &Theme, _status| {
            let (hovered, disabled) = match state {
                IconControlState::Rest => (false, false),
                IconControlState::Hovered => (true, false),
                IconControlState::Disabled => (false, true),
            };
            svg::Style {
                color: Some(control_color(palette(theme), variant, hovered, disabled)),
            }
        })
}

/// Creates an iced `Svg` widget with colors matching a button variant.
pub fn icon_for_variant<'a>(
    icon: Icon,
    size: impl Into<IconSize>,
    variant: ButtonVariant,
) -> Svg<'a, Theme> {
    icon_for_variant_disabled(icon, size, variant, false)
}

/// Creates an iced `Svg` widget with colors matching a button variant and disabled status.
pub fn icon_for_variant_disabled<'a>(
    icon: Icon,
    size: impl Into<IconSize>,
    variant: ButtonVariant,
    disabled: bool,
) -> Svg<'a, Theme> {
    let px = size.into().pixels();
    Svg::new(icon.handle())
        .width(Length::Fixed(px))
        .height(Length::Fixed(px))
        .style(move |theme: &Theme, status: svg::Status| {
            let hovered = !disabled && matches!(status, svg::Status::Hovered);
            svg::Style {
                color: Some(control_color(palette(theme), variant, hovered, disabled)),
            }
        })
}

#[cfg(test)]
mod tests {
    use super::Icon;

    #[test]
    fn every_icon_variant_has_valid_non_empty_svg_bytes() {
        for icon in Icon::all() {
            let bytes = icon.bytes();
            assert!(!bytes.is_empty(), "Icon {icon:?} must not have empty bytes");
            let text = std::str::from_utf8(bytes)
                .unwrap_or_else(|_| panic!("Icon {icon:?} must be valid UTF-8"));

            // XML structure verification via roxmltree
            let doc = roxmltree::Document::parse(text)
                .unwrap_or_else(|err| panic!("Icon {icon:?} failed XML parsing: {err}"));
            assert_eq!(
                doc.root_element().tag_name().name(),
                "svg",
                "Icon {icon:?} root element must be <svg>"
            );
            assert!(
                doc.root_element().default_namespace() == Some("http://www.w3.org/2000/svg")
                    || doc
                        .root_element()
                        .namespaces()
                        .any(|ns| ns.uri() == "http://www.w3.org/2000/svg"),
                "Icon {icon:?} must declare xmlns=\"http://www.w3.org/2000/svg\""
            );
            assert!(
                doc.root_element().attribute("viewBox").is_some(),
                "Icon {icon:?} must have a viewBox attribute"
            );

            // Production SVG parser verification (usvg/resvg pipeline used by iced)
            let tree = usvg::Tree::from_data(bytes, &usvg::Options::default())
                .unwrap_or_else(|err| panic!("Icon {icon:?} failed usvg parse: {err}"));
            assert!(
                tree.size().width() > 0.0 && tree.size().height() > 0.0,
                "Icon {icon:?} must have non-zero dimensions in usvg"
            );

            // iced recolors icons through `svg::Style::color`, which only reaches
            // artwork painted with `currentColor`; a hardcoded fill/stroke would
            // silently ignore theme tinting.
            assert!(
                text.contains("currentColor"),
                "Icon {icon:?} must paint with currentColor so theme tinting applies"
            );
        }
    }

    #[test]
    fn cached_handles_reuse_backing_storage() {
        for icon in Icon::all() {
            let handle1 = icon.handle();
            let handle2 = icon.handle();
            assert_eq!(
                format!("{handle1:?}"),
                format!("{handle2:?}"),
                "Icon {icon:?} cached handle must be stable across calls"
            );
        }
    }
}
