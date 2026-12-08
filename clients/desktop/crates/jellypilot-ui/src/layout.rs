//! Window-width size classes that drive adaptive layout.
//!
//! Size classes describe geometry only: they select how much content fits and
//! which layout variant a screen uses at a given window width. Typography
//! stays fixed across classes so readability never depends on window size.

/// Widest width (exclusive) classified as [`SizeClass::Compact`].
///
/// Aligned with the design tokens' `breakpoints.xl` ("1280px"). Breakpoints are stored as
/// `&'static str`, so the value is duplicated here as a plain `f32`.
pub const COMPACT_MAX_WIDTH: f32 = 1280.0;

/// Narrowest width (inclusive) classified as [`SizeClass::Wide`].
pub const WIDE_MIN_WIDTH: f32 = 1920.0;

/// Window-width size class driving adaptive layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SizeClass {
    /// Width below [`COMPACT_MAX_WIDTH`].
    Compact,
    /// Width between [`COMPACT_MAX_WIDTH`] and [`WIDE_MIN_WIDTH`].
    Standard,
    /// Width at or above [`WIDE_MIN_WIDTH`].
    Wide,
}

impl SizeClass {
    /// Classify a window width into a size class.
    ///
    /// Total and defensive: non-finite or negative widths fall back to
    /// `Compact` so degenerate geometry never panics downstream layout code.
    #[must_use]
    pub fn from_width(width: f32) -> Self {
        if !width.is_finite() || width < 0.0 {
            return Self::Compact;
        }
        if width < COMPACT_MAX_WIDTH {
            Self::Compact
        } else if width < WIDE_MIN_WIDTH {
            Self::Standard
        } else {
            Self::Wide
        }
    }
}
