//! JellyPilot container surface roles.
//!
//! Every surface is exactly one role:
//! - `Canvas`: flush with the window background — opaque, square, flat.
//! - `Block`: a docked block (sidebar, player bar) — opaque `sidebarBg`,
//!   square, flat; separation comes from the two shell hairlines, not from
//!   borders or shadows.
//! - `Raised`: a floating layer (cards, toasts, popovers) — opaque
//!   `surfaceContainerHigh`, `lg` radius, `raised_high` shadow.
//! - `Floating`: an outlined floating layer using the `lg` radius.
//! - `Dialog`: an outlined large dialog using the `x2l` radius.

use iced::widget::container;
use iced::{Background, Border, Color, Theme};

use crate::tokens::{palette, TOKENS};
use crate::variants::SurfaceVariant;

/// Shared contour choice for ordinary rounded rectangle surfaces.
pub const SURFACE_SMOOTHING: f32 = 0.6;

/// Floating glass pill surface for the top navigation island.
pub fn glass_island(theme: &Theme) -> container::Style {
    let palette = palette(theme);
    let colors = palette.colors;
    container::Style {
        background: Some(Background::Color(colors.surfaceContainer.scale_alpha(0.84))),
        text_color: Some(colors.onSurface),
        border: Border {
            smoothing: 0.0,
            radius: TOKENS.radii.full.into(),
            color: colors.borderSubtle,
            width: 1.0,
        },
        shadow: palette.shadows.raised_high.iced(),
        ..container::Style::default()
    }
}

/// Resolves a surface role to an iced container style.
pub fn style(theme: &Theme, variant: SurfaceVariant) -> container::Style {
    let palette = palette(theme);
    let colors = palette.colors;
    let (background, shadow, border) = match variant {
        SurfaceVariant::Canvas => (
            colors.background,
            iced::Shadow::default(),
            Border {
                smoothing: 0.0,
                radius: TOKENS.radii.none.into(),
                color: Color::TRANSPARENT,
                width: 0.0,
            },
        ),
        SurfaceVariant::Block => (
            colors.surfaceContainerLowest,
            iced::Shadow::default(),
            Border {
                smoothing: 0.0,
                radius: TOKENS.radii.none.into(),
                color: Color::TRANSPARENT,
                width: 0.0,
            },
        ),
        SurfaceVariant::Raised => (
            colors.surfaceContainerHigh,
            palette.shadows.raised_high.iced(),
            Border {
                smoothing: SURFACE_SMOOTHING,
                radius: TOKENS.radii.lg.into(),
                color: Color::TRANSPARENT,
                width: 0.0,
            },
        ),
        SurfaceVariant::Floating => (
            colors.surfaceContainerHigh,
            palette.shadows.raised_high.iced(),
            Border {
                smoothing: SURFACE_SMOOTHING,
                radius: TOKENS.radii.lg.into(),
                color: colors.outlineVariant,
                width: 1.0,
            },
        ),
        SurfaceVariant::Dialog => (
            colors.surfaceContainerHigh,
            palette.shadows.raised_high.iced(),
            Border {
                smoothing: SURFACE_SMOOTHING,
                radius: TOKENS.radii.x2l.into(),
                color: colors.outlineVariant,
                width: 1.0,
            },
        ),
    };

    container::Style {
        background: Some(Background::Color(background)),
        text_color: Some(colors.onSurface),
        border,
        shadow,
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeMode;

    #[test]
    fn all_roles_use_fully_opaque_backgrounds() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let theme = crate::theme::theme(mode);
            for variant in [
                SurfaceVariant::Canvas,
                SurfaceVariant::Block,
                SurfaceVariant::Raised,
                SurfaceVariant::Floating,
                SurfaceVariant::Dialog,
            ] {
                let style = style(&theme, variant);
                let Some(Background::Color(color)) = style.background else {
                    panic!("role {variant:?} must have a color background");
                };
                assert_eq!(
                    color.a, 1.0,
                    "{mode:?} role {variant:?} must be fully opaque"
                );
            }
        }
    }
}
