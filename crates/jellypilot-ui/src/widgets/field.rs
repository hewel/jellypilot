//! JellyPilot text-input catalog styles.

use iced::widget::text_input;
use iced::{Background, Border, Color, Theme};

use crate::tokens::{palette, TOKENS};
use crate::variants::FieldVariant;

/// Resolves a normal text-input variant and interaction status.
pub fn style(
    theme: &Theme,
    variant: FieldVariant,
    status: text_input::Status,
) -> text_input::Style {
    resolve(theme, variant, status, false)
}

/// Resolves an invalid text-input variant and interaction status.
pub fn error_style(
    theme: &Theme,
    variant: FieldVariant,
    status: text_input::Status,
) -> text_input::Style {
    resolve(theme, variant, status, true)
}

fn resolve(
    theme: &Theme,
    variant: FieldVariant,
    status: text_input::Status,
    is_error: bool,
) -> text_input::Style {
    let palette = palette(theme);
    let colors = palette.colors;
    let disabled = matches!(status, text_input::Status::Disabled);
    // Filled fields rest on a subtle container surface with a quiet structural
    // edge. The 1px border is functional: primary while focused, error while
    // invalid. Disabled fields keep an opaque control fill and muted content.
    let FieldVariant::Filled = variant;
    let (background, mut border_color, mut border_width) = match status {
        text_input::Status::Focused { .. } => (colors.controlHover, colors.primary, 1.0),
        _ => (colors.surfaceContainerHigh, colors.borderSubtle, 1.0),
    };

    if is_error && !disabled {
        border_color = colors.error;
        border_width = 1.0;
    }

    text_input::Style {
        background: Background::Color(if disabled { colors.control } else { background }),
        border: Border {
            smoothing: super::container::SURFACE_SMOOTHING,
            radius: TOKENS.radii.xl.into(),
            color: if disabled {
                Color::TRANSPARENT
            } else {
                border_color
            },
            width: if disabled { 0.0 } else { border_width },
        },
        placeholder: palette.text.muted,
        value: if disabled {
            palette.text.muted
        } else {
            colors.onSurface
        },
        selection: with_alpha(colors.secondary, 0.3),
    }
}

fn with_alpha(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}
