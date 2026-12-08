use iced::widget::container;
use iced::{Background, Border, Color, Theme};

use crate::tokens::{palette, TOKENS};
use crate::widgets::container::SURFACE_SMOOTHING;

pub(super) fn popover_surface(theme: &Theme) -> container::Style {
    let palette = palette(theme);
    container::Style {
        background: Some(Background::Color(palette.colors.surfaceContainerHigh)),
        text_color: Some(palette.colors.onSurface),
        border: Border {
            smoothing: SURFACE_SMOOTHING,
            radius: TOKENS.radii.lg.into(),
            color: palette.colors.outlineVariant,
            width: 1.0,
        },
        shadow: palette.shadows.raised_high.iced(),
        ..container::Style::default()
    }
}

/// Read-only track list surface: the opaque raised layer at the Paper detail
/// popover's 16px radius.
pub(super) fn track_list_surface(theme: &Theme) -> container::Style {
    let mut style = popover_surface(theme);
    style.border.radius = 16.0.into();
    style
}

pub(super) fn tooltip_surface(theme: &Theme) -> container::Style {
    let palette = palette(theme);
    container::Style {
        background: Some(Background::Color(palette.colors.surfaceContainerHighest)),
        text_color: Some(palette.colors.onSurface),
        border: Border {
            smoothing: SURFACE_SMOOTHING,
            radius: TOKENS.radii.md.into(),
            color: Color::TRANSPARENT,
            width: 0.0,
        },
        shadow: palette.shadows.raised.iced(),
        ..container::Style::default()
    }
}
