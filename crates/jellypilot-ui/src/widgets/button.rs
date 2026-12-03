//! JellyPilot button catalog styles.

use iced::widget::button;
use iced::{Background, Border, Color, Theme};

use crate::tokens::{palette, LIGHT_PALETTE, TOKENS};
use crate::variants::ButtonVariant;

/// Chrome-free artwork hit surface; ControlButton supplies its focus ring.
pub fn media_artwork(
    _theme: &Theme,
    _variant: ButtonVariant,
    _status: button::Status,
) -> button::Style {
    button::Style {
        snap: false,
        border: Border {
            radius: super::rounded_image::full_radius(TOKENS.radii.xl),
            ..Border::default()
        }
        .smoothing(super::container::SURFACE_SMOOTHING),
        ..button::Style::default()
    }
}

/// Resolves a button variant and interaction status to an iced style.
pub fn style(theme: &Theme, variant: ButtonVariant, status: button::Status) -> button::Style {
    let palette = palette(theme);
    let colors = palette.colors;
    let text = palette.text;

    let mut background: Option<Color>;
    let mut text_color: Color;
    let mut border_color = Color::TRANSPARENT;
    let mut border_width = 0.0;

    let radius = match variant {
        ButtonVariant::Pill | ButtonVariant::PillActive => TOKENS.radii.lg,
        _ => TOKENS.radii.xl,
    };

    match variant {
        ButtonVariant::Primary => {
            background = Some(colors.action);
            text_color = colors.onAction;
        }
        ButtonVariant::Secondary => {
            background = Some(colors.secondaryContainer);
            text_color = colors.onSecondaryContainer;
        }
        ButtonVariant::Tonal | ButtonVariant::Icon | ButtonVariant::Pill => {
            background = Some(colors.surfaceContainerHigh);
            text_color = colors.onControl;
            border_color = colors.borderSubtle;
            border_width = 1.0;
        }
        ButtonVariant::TonalActive => {
            background = Some(colors.controlHover);
            text_color = colors.onControlHover;
            border_color = colors.borderSubtle;
            border_width = 1.0;
        }
        ButtonVariant::Text => {
            background = None;
            text_color = text.body;
        }
        ButtonVariant::PillActive => {
            background = Some(colors.primaryContainer);
            text_color = colors.secondary;
        }
    }

    match status {
        button::Status::Active => {}
        button::Status::Hovered => match variant {
            ButtonVariant::Primary => {
                background = Some(colors.actionHover);
            }
            ButtonVariant::Tonal | ButtonVariant::Icon | ButtonVariant::Pill => {
                background = Some(colors.controlHover);
                text_color = colors.onControlHover;
            }
            ButtonVariant::Text => {
                background = Some(colors.control);
                text_color = text.heading;
            }
            ButtonVariant::Secondary | ButtonVariant::TonalActive | ButtonVariant::PillActive => {}
        },
        button::Status::Pressed => match variant {
            ButtonVariant::Primary => {
                background = Some(colors.actionPressed);
            }
            ButtonVariant::Tonal | ButtonVariant::Icon | ButtonVariant::Pill => {
                background = Some(colors.surfaceContainer);
                text_color = colors.onControl;
            }
            ButtonVariant::Text => {
                background = None;
                text_color = text.body;
            }
            ButtonVariant::Secondary | ButtonVariant::TonalActive | ButtonVariant::PillActive => {}
        },
        button::Status::Disabled => {
            background = Some(colors.control);
            text_color = text.muted;
            border_width = 0.0;
            border_color = Color::TRANSPARENT;
        }
    }

    button::Style {
        background: background.map(Background::Color),
        text_color,
        border: Border {
            smoothing: super::container::SURFACE_SMOOTHING,
            radius: radius.into(),
            color: border_color,
            width: border_width,
        },
        shadow: palette.shadows.none.iced(),
        ..button::Style::default()
    }
}

/// Translucent Hero fills over the native Backdrop blur.
///
/// * Primary keeps its solid accent fill (`action` / `actionHover` /
///   `actionPressed`).
/// * Non-primary variants use a borderless 10% tint, lifted to 24% on hover
///   and 18% when pressed. Dark mode uses white; light mode uses on-surface
///   ink to stay legible over its light fade. Keyboard focus is separate.
pub fn hero_glass(theme: &Theme, variant: ButtonVariant, status: button::Status) -> button::Style {
    let mut style = style(theme, variant, status);

    if variant == ButtonVariant::Primary {
        return style;
    }

    style.border.width = 0.0;
    style.border.color = Color::TRANSPARENT;

    let fill_alpha = match status {
        button::Status::Active => 0.10,
        button::Status::Hovered => 0.24,
        button::Status::Pressed => 0.18,
        button::Status::Disabled => return style,
    };

    let colors = palette(theme).colors;
    let ink = if colors.background == LIGHT_PALETTE.colors.background {
        colors.onSurface
    } else {
        Color::WHITE
    };
    style.background = Some(Background::Color(ink.scale_alpha(fill_alpha)));
    style.text_color = ink;
    style
}

/// Detail navigation over the hero's sampled, blurred backdrop.
pub fn detail_back(theme: &Theme, variant: ButtonVariant, status: button::Status) -> button::Style {
    let mut style = style(theme, variant, status);
    let palette = palette(theme);
    let alpha = match status {
        button::Status::Hovered => 0.5,
        button::Status::Pressed => 0.6,
        button::Status::Disabled => 0.2,
        button::Status::Active => 0.4,
    };
    style.background = Some(palette.colors.background.scale_alpha(alpha).into());
    style.border.width = 0.0;
    style.border.color = Color::TRANSPARENT;
    style.text_color = palette
        .text
        .heading
        .scale_alpha(if status == button::Status::Disabled {
            0.5
        } else {
            1.0
        });
    style
}
