//! Single-line text that truncates with an ellipsis ("…") to fit its bounds.
//!
//! [`iced::widget::text`] with [`Wrapping::None`] reports
//! a clamped node but still paints the full unwrapped line, so long titles
//! bleed past fixed-width cards. [`EllipsisText`] measures the content during
//! layout and shortens it to the longest prefix (plus an ellipsis) that fits
//! the available width, keeping single-line card copy inside its frame.

use std::borrow::Cow;

use iced::advanced::text::{self, paragraph, Paragraph as _};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{layout, renderer, Layout, Widget};
use iced::mouse;
use iced::widget::text::{Catalog, Format, Style, StyleFn, Wrapping};
use iced::{Color, Element, Font, Length, Pixels, Rectangle, Size};

const ELLIPSIS: &str = "…";

/// Returns `content` unchanged when it fits `max_width`; otherwise the longest
/// char-boundary prefix that fits with an ellipsis appended.
///
/// `measure` reports the single-line width of a candidate string. Trailing
/// whitespace is trimmed before the ellipsis. Bounds with no usable width,
/// including those too narrow for the ellipsis, return an empty string.
#[must_use]
pub fn truncate_to_fit<'a>(
    content: &'a str,
    max_width: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> Cow<'a, str> {
    if max_width.is_nan() || max_width <= 0.0 {
        return Cow::Borrowed("");
    }
    if content.is_empty() || measure(content) <= max_width {
        return Cow::Borrowed(content);
    }
    if measure(ELLIPSIS) > max_width {
        return Cow::Borrowed("");
    }

    // Start byte of each char; `boundaries[k]` ends a prefix of exactly k chars.
    let boundaries: Vec<usize> = content.char_indices().map(|(index, _)| index).collect();

    // Widest fitting prefix is monotone in prefix length: binary search.
    let mut best: Option<usize> = None;
    let mut lo = 0;
    let mut hi = boundaries.len();
    while lo < hi {
        let kept = lo + (hi - lo) / 2;
        let prefix = content[..boundaries[kept]].trim_end();
        let candidate = format!("{prefix}{ELLIPSIS}");
        if measure(&candidate) <= max_width {
            best = Some(kept);
            lo = kept + 1;
        } else {
            hi = kept;
        }
    }

    Cow::Owned(match best {
        Some(kept) => {
            format!("{}{}", content[..boundaries[kept]].trim_end(), ELLIPSIS)
        }
        None => ELLIPSIS.to_string(),
    })
}

/// A single-line [`iced::widget::Text`] replacement that
/// truncates overflowing content with an ellipsis instead of painting past
/// its layout bounds.
pub struct EllipsisText<'a, Theme = iced::Theme>
where
    Theme: Catalog,
{
    fragment: text::Fragment<'a>,
    format: Format,
    class: Theme::Class<'a>,
}

impl<'a, Theme> EllipsisText<'a, Theme>
where
    Theme: Catalog,
{
    /// Creates a new [`EllipsisText`] with the given content.
    pub fn new(fragment: impl text::IntoFragment<'a>) -> Self {
        Self {
            fragment: fragment.into_fragment(),
            format: Format {
                wrapping: Wrapping::None,
                ..Format::default()
            },
            class: Theme::default(),
        }
    }

    /// Selects the font used for both measuring and drawing the shortened text.
    #[must_use]
    pub fn font(mut self, font: Font) -> Self {
        self.format.font = Some(font);
        self
    }

    /// Sets the size of the text.
    #[must_use]
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.format.size = Some(size.into());
        self
    }

    /// Sets the line height; use [`Pixels`] for an absolute height.
    #[must_use]
    pub fn line_height(mut self, line_height: impl Into<text::LineHeight>) -> Self {
        self.format.line_height = Some(line_height.into());
        self
    }

    /// Sets the [`Color`] of the text.
    #[must_use]
    pub fn color(self, color: impl Into<Color>) -> Self
    where
        Theme::Class<'a>: From<StyleFn<'a, Theme>>,
    {
        self.color_maybe(Some(color))
    }

    /// Sets the [`Color`] of the text, if `Some`.
    #[must_use]
    pub fn color_maybe(self, color: Option<impl Into<Color>>) -> Self
    where
        Theme::Class<'a>: From<StyleFn<'a, Theme>>,
    {
        let color = color.map(Into::into);
        self.style(move |_theme| Style {
            color,
            ..Style::default()
        })
    }

    /// Sets the style class of the text.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> Style + 'a) -> Self
    where
        Theme::Class<'a>: From<StyleFn<'a, Theme>>,
    {
        self.class = (Box::new(style) as StyleFn<'a, Theme>).into();
        self
    }
}

/// Convenience constructor for [`EllipsisText`].
pub fn ellipsis_text<'a, Theme>(fragment: impl text::IntoFragment<'a>) -> EllipsisText<'a, Theme>
where
    Theme: Catalog,
{
    EllipsisText::new(fragment)
}

impl<Theme: Catalog> iced::advanced::widget::Meta for EllipsisText<'_, Theme> {}

#[derive(Default)]
struct State<P: text::Paragraph> {
    paragraph: paragraph::Plain<P>,
    source: String,
    initialized: bool,
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for EllipsisText<'_, Theme>
where
    Theme: Catalog,
    Renderer: text::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Renderer::Paragraph>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<Renderer::Paragraph>::default())
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.format.width,
            height: self.format.height,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let state = tree.state.downcast_mut::<State<Renderer::Paragraph>>();

        tree.size = layout::sized(limits, self.format.width, self.format.height, |limits| {
            let raw_bounds = limits.max;
            let bounds = Size::new(
                if raw_bounds.width.is_nan() {
                    0.0
                } else {
                    raw_bounds.width
                },
                if raw_bounds.height.is_nan() {
                    0.0
                } else {
                    raw_bounds.height
                },
            );
            let size = self.format.size.unwrap_or_else(|| renderer.text_size());
            let font = self.format.font.unwrap_or_else(|| renderer.font());
            let line_height = self
                .format
                .line_height
                .unwrap_or_else(|| renderer.line_height());
            let hint_factor = renderer.hint_factor();
            let spec = text::Text {
                content: (),
                bounds,
                size,
                line_height,
                font,
                align_x: self.format.align_x,
                align_y: self.format.align_y,
                shaping: self.format.shaping,
                wrapping: Wrapping::None,
                ellipsis: text::Ellipsis::None,
                hint_factor,
            };
            if state.initialized
                && state.source == self.fragment.as_ref()
                && state.paragraph.raw().compare(spec) == text::Difference::None
            {
                return state.paragraph.min_bounds();
            }

            let truncated = truncate_to_fit(&self.fragment, bounds.width, |content| {
                let _ = state.paragraph.update(spec.with_content(content));
                state.paragraph.min_bounds().width
            });

            // The last measured candidate is not necessarily the chosen one;
            // leave the paragraph holding exactly what draw() will paint.
            let _ = state.paragraph.update(spec.with_content(&truncated));
            state.source.clear();
            state.source.push_str(&self.fragment);
            state.initialized = true;

            state.paragraph.min_bounds()
        });
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        defaults: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State<Renderer::Paragraph>>();
        let style = theme.style(&self.class);

        iced::widget::text::draw(
            renderer,
            defaults,
            layout.bounds(),
            state.paragraph.raw(),
            style,
            iced::Color::TRANSPARENT,
            viewport,
        );
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        layout: Layout,
        _viewport: &Rectangle,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.text(None, layout.bounds(), &mut UnselectableText(&self.fragment));
    }
}

// Text operations retain the original label even when the drawn paragraph is ellipsized.
struct UnselectableText<'a>(&'a str);

impl iced::advanced::widget::operation::Text for UnselectableText<'_> {
    fn text(&self) -> text::Fragment<'_> {
        self.0.into()
    }
    fn select(&mut self, _start: iced::Point, _end: iced::Point, _target: text::Target) {}
    fn select_all(&mut self) {}
    fn deselect(&mut self) {}
    fn copy(&mut self) -> Option<String> {
        None
    }
}

impl<'a, Message, Theme, Renderer> From<EllipsisText<'a, Theme>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: text::Renderer + 'a,
{
    fn from(text: EllipsisText<'a, Theme>) -> Self {
        text._boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(content: &str) -> f32 {
        content.chars().count() as f32 * 10.0
    }

    #[test]
    fn truncate_to_fit_handles_boundaries_multibyte_whitespace_and_degenerate_widths() {
        let borrowed = truncate_to_fit("Alive", 160.0, measure);
        assert!(matches!(borrowed, Cow::Borrowed("Alive")));

        let cases = [
            ("", 100.0, ""),
            ("abc", f32::INFINITY, "abc"),
            ("1234567890", 100.0, "1234567890"),
            ("12345678901234567890", 100.0, "123456789…"),
            ("12345678901234567890", 105.0, "123456789…"),
            (
                "机动战士高达剧场版机动战士高达剧场版II补",
                100.0,
                "机动战士高达剧场版…",
            ),
            ("1234  567890", 60.0, "1234…"),
            ("long media title", 10.0, ELLIPSIS),
            ("long media title", 5.0, ""),
            ("long media title", 0.0, ""),
            ("long media title", -1.0, ""),
            ("long media title", f32::NEG_INFINITY, ""),
            ("long media title", f32::NAN, ""),
        ];
        for (input, width, expected) in cases {
            let actual = truncate_to_fit(input, width, measure);
            assert_eq!(actual, expected, "input={input:?} width={width}");
            if width.is_finite() && width >= 0.0 {
                assert!(measure(&actual) <= width);
            }
        }
    }
}
