//! Skeleton loading placeholder with an optional breathing pulse animation.
//!
//! The pulse animation is implemented as a style-closure background alpha modulation
//! rather than a custom widget: swapping `container::Style::background` is a
//! draw-only change, so the animation never invalidates layout. This matters
//! because iced_winit treats repeated layout invalidation as a runaway-layout
//! signal and breaks the event loop after more than three consecutive invalidating
//! frames. The phase driver (see `State::skeleton_phase` in `jellypilot-iced`) therefore
//! only needs to request a redraw; the geometry of the block is identical at
//! every phase and under reduced motion.
//!
//! Visual feedback drove two revisions: the initial travelling white sweep was
//! too flashy, and the follow-up alpha-breathing pulse was imperceptible —
//! modulating the alpha of near-black surface colors against a near-black
//! window changes almost nothing. The pulse therefore interpolates between two
//! opaque surface tones (Low ↔ High), which reads clearly on the dark theme
//! while staying strictly tone-on-tone.

use iced::advanced::Widget as _;
use iced::border::Radius;
use iced::widget::{container, space, Container};
use iced::{Background, Border, Color, Element, Length, Shadow, Theme};

use crate::tokens::{palette, TOKENS};

/// Interpolates between two surface tones for the breathing pulse at a
/// normalized `phase` in `[0.0, 1.0]`.
///
/// Smooth cosine curve: phase 0.0 -> `dim`, 0.5 -> `bright`, 1.0 -> `dim`.
/// The function is total: any non-finite `phase` (e.g. `NaN`, `INFINITY`)
/// returns `dim`.
pub fn pulse_color(phase: f32, dim: Color, bright: Color) -> Color {
    let factor = if phase.is_finite() {
        0.5 - 0.5 * (phase * std::f32::consts::TAU).cos()
    } else {
        0.0
    };
    let lerp = |a: f32, b: f32| a + (b - a) * factor;
    Color {
        r: lerp(dim.r, bright.r),
        g: lerp(dim.g, bright.g),
        b: lerp(dim.b, bright.b),
        a: lerp(dim.a, bright.a),
    }
}

/// Builds a breathing placeholder block sized to `width` × `height`.
///
/// When `reduced_motion` is set or `phase` is non-finite this renders a
/// static `surfaceContainerLow` block. Otherwise the background breathes
/// between `surfaceContainerLow` and `surfaceContainerHigh`.
pub fn skeleton_block<'a, Message: 'a>(
    width: impl Into<Length>,
    height: impl Into<Length>,
    phase: f32,
    reduced_motion: bool,
) -> Container<'a, Element<'a, Message>> {
    container(space::horizontal()._boxed())
        .width(width)
        .height(height)
        .style(move |theme: &Theme| skeleton_style(theme, phase, reduced_motion))
}

/// Builds a breathing placeholder block with an explicit corner radius.
pub fn skeleton_block_with_radius<'a, Message: 'a>(
    width: impl Into<Length>,
    height: impl Into<Length>,
    radius: Radius,
    phase: f32,
    reduced_motion: bool,
) -> Container<'a, Element<'a, Message>> {
    container(space::horizontal()._boxed())
        .width(width)
        .height(height)
        .style(move |theme: &Theme| {
            skeleton_style_with_radius(theme, radius, phase, reduced_motion)
        })
}

/// Builds a pulsing placeholder panel sized to `width` × `height` with a custom `base` color and `radius`.
///
/// When `reduced_motion` is set or `phase` is non-finite this renders a static flat panel with the
/// unmodified `base` color. Otherwise the background alpha is modulated by [`pulse_scale`].
pub fn skeleton_panel<'a, Message: 'a>(
    width: impl Into<Length>,
    height: impl Into<Length>,
    base: Color,
    radius: iced::border::Radius,
    phase: f32,
    reduced_motion: bool,
) -> Container<'a, Element<'a, Message>> {
    container(space::horizontal()._boxed())
        .width(width)
        .height(height)
        .style(move |theme: &Theme| {
            skeleton_panel_style(theme, base, radius, phase, reduced_motion)
        })
}

/// Resolves the skeleton block container style: a static `surfaceContainerLow`
/// block under reduced motion or non-finite phase, tone-breathing between
/// `surfaceContainerLow` and `surfaceContainerHigh` otherwise. Skeletons are
/// flat: `lg` radius, no border, no shadow.
fn skeleton_style(theme: &Theme, phase: f32, reduced_motion: bool) -> container::Style {
    skeleton_style_with_radius(theme, Radius::from(TOKENS.radii.lg), phase, reduced_motion)
}

fn skeleton_style_with_radius(
    theme: &Theme,
    radius: Radius,
    phase: f32,
    reduced_motion: bool,
) -> container::Style {
    let colors = palette(theme).colors;
    let background = if reduced_motion || !phase.is_finite() || !super::motion::enabled() {
        colors.surfaceContainerLow
    } else {
        pulse_color(
            phase,
            colors.surfaceContainerLow,
            colors.surfaceContainerHigh,
        )
    };

    container::Style {
        background: Some(Background::Color(background)),
        border: Border {
            smoothing: super::container::SURFACE_SMOOTHING,
            radius,
            color: Color::TRANSPARENT,
            width: 0.0,
        },
        shadow: Shadow::default(),
        ..container::Style::default()
    }
}

/// Resolves the skeleton panel container style: static base color under reduced
/// motion or non-finite phase, breathing between `base` and `surfaceContainerHigh` otherwise.
fn skeleton_panel_style(
    theme: &Theme,
    base: Color,
    radius: Radius,
    phase: f32,
    reduced_motion: bool,
) -> container::Style {
    let background_color = if reduced_motion || !phase.is_finite() || !super::motion::enabled() {
        base
    } else {
        pulse_color(phase, base, palette(theme).colors.surfaceContainerHigh)
    };

    container::Style {
        background: Some(Background::Color(background_color)),
        border: Border {
            smoothing: super::container::SURFACE_SMOOTHING,
            radius,
            color: Color::TRANSPARENT,
            width: 0.0,
        },
        shadow: Shadow::default(),
        ..container::Style::default()
    }
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "test fixture constructs arbitrary non-token base colors for animation math"
)]
mod tests {
    use super::*;
    use crate::tokens::DARK_PALETTE;

    const DIM: Color = Color::from_rgb(0.1, 0.2, 0.3);
    const BRIGHT: Color = Color::from_rgb(0.4, 0.5, 0.6);

    #[test]
    fn pulse_color_rises_falls_and_is_total_on_non_finite_phases() {
        assert_eq!(pulse_color(0.0, DIM, BRIGHT), DIM);
        assert_eq!(pulse_color(0.5, DIM, BRIGHT), BRIGHT);
        assert_eq!(pulse_color(1.0, DIM, BRIGHT), DIM);

        let quarter = pulse_color(0.25, DIM, BRIGHT);
        assert!((quarter.r - 0.25).abs() < 1e-6);
        assert!(pulse_color(0.1, DIM, BRIGHT).r < quarter.r);
        assert!(quarter.r < pulse_color(0.4, DIM, BRIGHT).r);
        assert!(pulse_color(0.6, DIM, BRIGHT).r > pulse_color(0.9, DIM, BRIGHT).r);

        for non_finite in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(pulse_color(non_finite, DIM, BRIGHT), DIM);
        }
    }

    #[test]
    fn reduced_motion_policy_and_non_finite_phases_stay_static() {
        let theme = crate::theme::theme(crate::theme::ThemeMode::Dark);
        let static_block = Some(Background::Color(DARK_PALETTE.colors.surfaceContainerLow));
        let radius = Radius::from(8.0);

        for phase in [0.0, 0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(skeleton_style(&theme, phase, true).background, static_block);
            assert_eq!(
                skeleton_panel_style(&theme, DIM, radius, phase, true).background,
                Some(Background::Color(DIM))
            );
        }
        for non_finite in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                skeleton_style(&theme, non_finite, false).background,
                static_block
            );
            assert_eq!(
                skeleton_panel_style(&theme, DIM, radius, non_finite, false).background,
                Some(Background::Color(DIM))
            );
        }
        super::super::motion::with_policy(false, || {
            assert_eq!(skeleton_style(&theme, 0.5, false).background, static_block);
            assert_eq!(
                skeleton_panel_style(&theme, DIM, radius, 0.5, false).background,
                Some(Background::Color(DIM))
            );
        });
    }
}
