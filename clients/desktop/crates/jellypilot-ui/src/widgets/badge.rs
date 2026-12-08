//! JellyPilot status tags (recast of legacy badges).

use iced::advanced::Widget as _;
use iced::font::Weight;
use iced::widget::{container, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Font, Length, Theme};

use crate::fonts::BODY_FONT;
use crate::tokens::{palette, ThemePalette, TOKENS};
use crate::variants::BadgeVariant;

fn variant_colors(variant: BadgeVariant, palette: &ThemePalette) -> (Color, Color) {
    let colors = palette.colors;
    match variant {
        BadgeVariant::Success => (colors.tertiaryContainer, colors.tertiary),
        BadgeVariant::Warning => (colors.warningContainer, colors.warning),
        BadgeVariant::Neutral => (colors.surfaceContainerHigh, palette.text.secondary),
        BadgeVariant::Error => (colors.errorContainer, colors.error),
    }
}

/// Resolves a legacy status badge variant to an iced container style.
///
/// Prefer [`status_tag`] for new call sites; this style exists only for
/// callers that have not yet migrated to the dot+label tag form.
pub fn style(theme: &Theme, variant: BadgeVariant) -> container::Style {
    let (background, text_color) = variant_colors(variant, palette(theme));

    container::Style {
        background: Some(Background::Color(background)),
        text_color: Some(text_color),
        border: Border {
            smoothing: 0.0,
            radius: TOKENS.radii.md.into(),
            color: Color::TRANSPARENT,
            width: 0.0,
        },
        ..container::Style::default()
    }
}

/// Builds a complete status tag: 6px dot + 12px/600 label in a 24px-high,
/// fully rounded container with 10px inline padding and an opaque semantic
/// container fill. No border.
pub fn status_tag<'a, Message: 'a>(
    label: impl ToString,
    variant: BadgeVariant,
) -> Element<'a, Message> {
    let dot = container(space()).width(6).height(6).style(move |theme| {
        let (_, content) = variant_colors(variant, palette(theme));
        container::Style {
            background: Some(Background::Color(content)),
            border: Border::default().rounded(TOKENS.radii.full),
            ..container::Style::default()
        }
    });
    let label = text(label.to_string())
        .size(TOKENS.font_sizes.s12)
        .font(Font {
            weight: Weight::Semibold,
            ..BODY_FONT
        });

    container(
        row![dot, label]
            .spacing(TOKENS.spacing.s1_5)
            .align_y(Alignment::Center),
    )
    .height(Length::Fixed(24.0))
    .padding([0.0, TOKENS.spacing.s2_5])
    .align_y(Alignment::Center)
    .style(move |theme| {
        let (background, text_color) = variant_colors(variant, palette(theme));
        container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(text_color),
            border: Border {
                smoothing: 0.0,
                radius: TOKENS.radii.full.into(),
                color: Color::TRANSPARENT,
                width: 0.0,
            },
            ..container::Style::default()
        }
    })
    ._boxed()
}
