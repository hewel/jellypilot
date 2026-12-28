//! JellyPilot scrollable catalog styles.

use iced::widget::scrollable;
use iced::{Background, Border, Color, Theme};

use crate::tokens::{palette, SemanticColors, ThemePalette, TOKENS};

/// Resolves a scrollable interaction status to JellyPilot scrollbar chrome.
/// Scrollbars auto-hide when idle (`Status::Active`) and appear smoothly on
/// hover or drag.
pub fn style(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let palette = palette(theme);
    let visible = !matches!(status, scrollable::Status::Active { .. });
    let (horizontal_interactive, vertical_interactive) = axis_interactions(status);

    scrollable::Style {
        container: Default::default(),
        vertical_rail: rail(palette.colors, visible, vertical_interactive),
        horizontal_rail: rail(palette.colors, visible, horizontal_interactive),
        gap: None,
        auto_scroll: auto_scroll(palette),
    }
}

fn rail(colors: SemanticColors, visible: bool, is_interactive: bool) -> scrollable::Rail {
    scrollable::Rail {
        background: None,
        border: Border {
            smoothing: 0.0,
            radius: TOKENS.radii.full.into(),
            color: Color::TRANSPARENT,
            width: 0.0,
        },
        scroller: scrollable::Scroller {
            background: Background::Color(scroller_background(colors, visible, is_interactive)),
            border: Border {
                smoothing: 0.0,
                radius: TOKENS.radii.full.into(),
                color: Color::TRANSPARENT,
                width: 0.0,
            },
        },
    }
}

fn axis_interactions(status: scrollable::Status) -> (bool, bool) {
    match status {
        scrollable::Status::Active { .. } => (false, false),
        scrollable::Status::Hovered {
            is_horizontal_scrollbar_hovered,
            is_vertical_scrollbar_hovered,
            ..
        } => (
            is_horizontal_scrollbar_hovered,
            is_vertical_scrollbar_hovered,
        ),
        scrollable::Status::Dragged {
            is_horizontal_scrollbar_dragged,
            is_vertical_scrollbar_dragged,
            ..
        } => (
            is_horizontal_scrollbar_dragged,
            is_vertical_scrollbar_dragged,
        ),
    }
}

fn scroller_background(colors: SemanticColors, visible: bool, is_interactive: bool) -> Color {
    if !visible {
        Color::TRANSPARENT
    } else if is_interactive {
        with_alpha(colors.onSurface, 0.55)
    } else {
        with_alpha(colors.onSurface, 0.26)
    }
}

fn auto_scroll(palette: &ThemePalette) -> scrollable::AutoScroll {
    scrollable::AutoScroll {
        background: Background::Color(palette.colors.surface),
        border: Border {
            smoothing: 0.0,
            radius: TOKENS.radii.full.into(),
            color: Color::TRANSPARENT,
            width: 0.0,
        },
        shadow: palette.shadows.raised.iced(),
        icon: palette.colors.onSurfaceVariant,
    }
}

fn with_alpha(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}
