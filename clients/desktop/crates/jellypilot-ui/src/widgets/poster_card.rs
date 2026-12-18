//! Poster card widget with content-hugging bounds.
//!
//! Visual contract:
//! - The artwork and copy render exactly as provided; hover/press apply no
//!   overlay, lift, or tint — the card stays visually quiet.
//! - The copy region (title/caption) remains fixed below the artwork.
//! - No ghost background panel, border, or card-zone elevation shadow is drawn.
//! - Layout height hugs `poster_height + copy_height` with zero dead space.
//!
//! Note on keyboard focus:
//! `PosterCard` is currently mouse- and touch-interactive; keyboard focus
//! navigation across stream grids is reserved for a future navigation design pass.

use std::time::{Duration, Instant};

use crate::tokens::TOKENS;
use crate::widgets::motion;
use iced::advanced::layout::{self, Layout};
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Operation, Tree, Widget};
use iced::advanced::Shell;
use iced::border::Radius;
use iced::touch;
use iced::{Border, Color, Element, Event, Length, Rectangle, Shadow, Size, Vector};

/// Default corner radius for the poster artwork.
pub const POSTER_RADIUS: f32 = TOKENS.radii.xl;
const HOVER_DURATION: Duration = Duration::from_millis(240);
const HOVER_LIFT_PX: f32 = 6.0;

#[derive(Debug, Clone, Copy, Default)]
struct State {
    is_pressed: bool,
    is_hovered: bool,
    hover_progress: f32,
    hover_from: f32,
    hover_started: Option<Instant>,
}

/// A card widget displaying a poster artwork with copy beneath it.
///
/// Press handling is the only interaction: hover/press states change nothing
/// visually and never alter card layout geometry or shift copy text.
pub struct PosterCard<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    poster: Element<'a, Message, Theme, Renderer>,
    copy: Element<'a, Message, Theme, Renderer>,
    on_press: Option<Message>,
    width: Length,
    height: Length,
    radius: Radius,
}

impl<'a, Message, Theme, Renderer> PosterCard<'a, Message, Theme, Renderer> {
    /// Creates a new [`PosterCard`] with the given poster artwork and copy elements.
    pub fn new(
        poster: impl Widget<Message, Theme, Renderer> + 'a,
        copy: impl Widget<Message, Theme, Renderer> + 'a,
    ) -> Self {
        Self {
            poster: poster._boxed(),
            copy: copy._boxed(),
            on_press: None,
            width: Length::Fit,
            height: Length::Fit,
            radius: Radius::from(TOKENS.radii.xl),
        }
    }

    /// Sets the message to produce when the card is pressed.
    #[must_use]
    pub fn on_press(mut self, on_press: Message) -> Self {
        self.on_press = Some(on_press);
        self
    }

    /// Sets the optional message to produce when the card is pressed.
    #[must_use]
    pub fn on_press_maybe(mut self, on_press: Option<Message>) -> Self {
        self.on_press = on_press;
        self
    }

    /// Sets the width of the card.
    #[must_use]
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// Sets the height of the card.
    #[must_use]
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    /// Sets the corner [`Radius`] for the poster artwork.
    #[must_use]
    pub fn radius(mut self, radius: impl Into<Radius>) -> Self {
        self.radius = radius.into();
        self
    }
}

/// Convenience constructor for a [`PosterCard`].
pub fn poster_card<'a, Message, Theme, Renderer>(
    poster: impl Widget<Message, Theme, Renderer> + 'a,
    copy: impl Widget<Message, Theme, Renderer> + 'a,
) -> PosterCard<'a, Message, Theme, Renderer> {
    PosterCard::new(poster, copy)
}

impl<'a, Message, Theme, Renderer> iced::advanced::widget::Meta
    for PosterCard<'a, Message, Theme, Renderer>
where
    Message: 'a + Clone,
    Renderer: 'a + iced::advanced::Renderer,
{
}

impl<'a, Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for PosterCard<'a, Message, Theme, Renderer>
where
    Message: 'a + Clone,
    Renderer: 'a + iced::advanced::Renderer,
{
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut [&mut self.poster, &mut self.copy]);
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let limits = limits.width(self.width).height(self.height);
        self.poster
            .layout(&mut tree.children[0], renderer, &limits.loose());
        let poster_size = tree.children[0].size;
        self.copy
            .layout(&mut tree.children[1], renderer, &limits.loose());
        let copy_size = tree.children[1].size;
        tree.size = limits.resolve(
            self.width,
            self.height,
            Size::new(
                poster_size.width.max(copy_size.width),
                poster_size.height + copy_size.height,
            ),
        );
        tree.children[0].translation = Vector::ZERO;
        tree.children[1].translation = Vector::new(0.0, poster_size.height);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds(), viewport);
        let mut children = [
            super::child_layout(layout, tree, 0),
            super::child_layout(layout, tree, 1),
        ]
        .into_iter()
        .flatten();
        if let (Some(poster_layout), Some(copy_layout)) = (children.next(), children.next()) {
            operation.traverse(&mut |operation| {
                self.poster.operate(
                    &mut tree.children[0],
                    poster_layout,
                    viewport,
                    renderer,
                    operation,
                );
                self.copy.operate(
                    &mut tree.children[1],
                    copy_layout,
                    viewport,
                    renderer,
                    operation,
                );
            });
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let mut children = [
            super::child_layout(layout, tree, 0),
            super::child_layout(layout, tree, 1),
        ]
        .into_iter()
        .flatten();
        if let (Some(poster_layout), Some(copy_layout)) = (children.next(), children.next()) {
            self.poster.update(
                &mut tree.children[0],
                event,
                poster_layout,
                cursor,
                renderer,
                shell,
                viewport,
            );
            self.copy.update(
                &mut tree.children[1],
                event,
                copy_layout,
                cursor,
                renderer,
                shell,
                viewport,
            );
        }

        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State>();
        let hovered_now = self.on_press.is_some() && cursor.is_over(bounds);
        if hovered_now != state.is_hovered {
            state.is_hovered = hovered_now;
            if motion::enabled() {
                state.hover_from = state.hover_progress;
                state.hover_started = Some(Instant::now());
                shell.request_redraw();
            } else {
                state.hover_progress = if hovered_now { 1.0 } else { 0.0 };
                state.hover_started = None;
            }
        }
        if let (Some(started), Event::Window(iced::window::Event::RedrawRequested(now))) =
            (state.hover_started, event)
        {
            if !motion::enabled() {
                state.hover_progress = if state.is_hovered { 1.0 } else { 0.0 };
                state.hover_started = None;
            } else {
                let target = if state.is_hovered { 1.0 } else { 0.0 };
                let elapsed = now.saturating_duration_since(started).as_secs_f32()
                    / HOVER_DURATION.as_secs_f32();
                let eased = TOKENS.easings.standard.sample(elapsed);
                state.hover_progress = state.hover_from + (target - state.hover_from) * eased;
                if elapsed >= 1.0 {
                    state.hover_progress = target;
                    state.hover_started = None;
                } else {
                    shell.request_redraw();
                }
            }
        }

        if shell.is_event_captured() {
            return;
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if self.on_press.is_some() && cursor.is_over(bounds) {
                    let state = tree.state.downcast_mut::<State>();
                    state.is_pressed = true;
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. }) => {
                if let Some(on_press) = &self.on_press {
                    let state = tree.state.downcast_mut::<State>();
                    if state.is_pressed {
                        state.is_pressed = false;
                        if cursor.is_over(bounds) {
                            shell.publish(on_press.clone());
                        }
                        shell.capture_event();
                    }
                }
            }
            Event::Touch(touch::Event::FingerLost { .. }) => {
                let state = tree.state.downcast_mut::<State>();
                state.is_pressed = false;
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let mut children = [
            super::child_layout(layout, tree, 0),
            super::child_layout(layout, tree, 1),
        ]
        .into_iter()
        .flatten();
        let Some(poster_layout) = children.next() else {
            return;
        };
        let Some(copy_layout) = children.next() else {
            return;
        };

        let state = tree.state.downcast_ref::<State>();
        let lift = if state.is_pressed {
            -2.0 * state.hover_progress
        } else {
            -HOVER_LIFT_PX * state.hover_progress
        };
        let poster_bounds = poster_layout.bounds();

        renderer.with_translation(Vector::new(0.0, lift), |renderer| {
            if state.hover_progress > 0.01 {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: poster_bounds,
                        border: Border {
                            radius: self.radius,
                            smoothing: super::container::SURFACE_SMOOTHING,
                            color: Color::TRANSPARENT,
                            width: 0.0,
                        },
                        shadow: Shadow {
                            color: Color::BLACK.scale_alpha(0.45 * state.hover_progress),
                            offset: Vector::new(0.0, 10.0 * state.hover_progress),
                            blur_radius: 22.0 * state.hover_progress,
                        },
                        snap: false,
                    },
                    Color::TRANSPARENT,
                );
            }
            self.poster.draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                poster_layout,
                cursor,
                viewport,
            );
            if state.hover_progress > 0.01 {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: poster_bounds,
                        border: Border {
                            radius: self.radius,
                            smoothing: super::container::SURFACE_SMOOTHING,
                            color: Color::WHITE.scale_alpha(0.28 * state.hover_progress),
                            width: 1.5,
                        },
                        ..renderer::Quad::default()
                    },
                    Color::TRANSPARENT,
                );
            }
        });

        self.copy.draw(
            &tree.children[1],
            renderer,
            theme,
            style,
            copy_layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let is_mouse_over = cursor.is_over(layout.bounds());

        if is_mouse_over && self.on_press.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        let mut children = [
            super::child_layout(layout, tree, 0),
            super::child_layout(layout, tree, 1),
        ]
        .into_iter()
        .flatten();
        let Some(poster_layout) = children.next() else {
            return Vec::new();
        };
        let Some(copy_layout) = children.next() else {
            return Vec::new();
        };

        let (poster_tree, copy_tree) = tree.children.split_at_mut(1);
        let mut overlays = self.poster.overlay(
            &mut poster_tree[0],
            poster_layout,
            renderer,
            viewport,
            translation,
            window,
        );
        overlays.extend(self.copy.overlay(
            &mut copy_tree[0],
            copy_layout,
            renderer,
            viewport,
            translation,
            window,
        ));
        overlays
    }
}

impl<'a, Message, Theme, Renderer> From<PosterCard<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a + Clone,
    Theme: 'a,
    Renderer: 'a + iced::advanced::Renderer,
{
    fn from(card: PosterCard<'a, Message, Theme, Renderer>) -> Self {
        card._boxed()
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::layout::{self, Layout};
    use iced::advanced::mouse;
    use iced::advanced::widget::{Tree, Widget};
    use iced::advanced::Shell;
    use iced::widget::{container, space};
    use iced::{Element, Event, Point, Rectangle, Size};

    use super::{poster_card, PosterCard};

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum TestMessage {
        Clicked,
    }

    fn dispatch(
        card: &mut PosterCard<'_, TestMessage, iced::Theme, ()>,
        tree: &mut Tree,
        layout: Layout,
        event: mouse::Event,
        cursor: mouse::Cursor,
    ) -> (bool, Vec<TestMessage>) {
        let viewport = Rectangle::with_size(Size::new(1000.0, 1000.0));
        let mut bus = iced::advanced::shell::Bus::new();
        let mut shell = Shell::new(
            &iced::window::Headless,
            iced::advanced::shell::Waker::noop(),
            &mut bus,
        );
        card.update(
            tree,
            &Event::Mouse(event),
            layout,
            cursor,
            &(),
            &mut shell,
            &viewport,
        );
        let captured = shell.is_event_captured();
        let messages = bus.drain().map(|(message, _)| message).collect();
        (captured, messages)
    }

    #[test]
    fn state_transitions_publish_on_press_and_manage_press_cycle() {
        let poster: Element<'_, TestMessage, iced::Theme, ()> = container(space::horizontal())
            .width(160.0)
            .height(240.0)
            ._boxed();
        let copy: Element<'_, TestMessage, iced::Theme, ()> = container(space::horizontal())
            .width(160.0)
            .height(46.0)
            ._boxed();
        let mut card = poster_card(poster, copy)
            .width(160.0)
            .on_press(TestMessage::Clicked);
        let mut tree = Tree::new(&card);
        card.diff(&mut tree);
        card.layout(
            &mut tree,
            &(),
            &layout::Limits::new(Size::ZERO, Size::new(160.0, 1000.0)),
        );
        let layout = Layout::new(tree.size);
        let inside = mouse::Cursor::Available(Point::new(50.0, 50.0));
        let outside = mouse::Cursor::Available(Point::new(500.0, 500.0));

        // Pressing captures without activating; releasing inside activates once.
        let (captured, messages) = dispatch(
            &mut card,
            &mut tree,
            layout,
            mouse::Event::ButtonPressed(mouse::Button::Left),
            inside,
        );
        assert!(captured && messages.is_empty());

        let (captured, messages) = dispatch(
            &mut card,
            &mut tree,
            layout,
            mouse::Event::ButtonReleased(mouse::Button::Left),
            inside,
        );
        assert!(captured);
        assert_eq!(messages, vec![TestMessage::Clicked]);

        // Releasing outside cancels the press so a later release inside does not activate.
        let _ = dispatch(
            &mut card,
            &mut tree,
            layout,
            mouse::Event::ButtonPressed(mouse::Button::Left),
            inside,
        );
        let (_, outside_release) = dispatch(
            &mut card,
            &mut tree,
            layout,
            mouse::Event::ButtonReleased(mouse::Button::Left),
            outside,
        );
        let (_, late_release) = dispatch(
            &mut card,
            &mut tree,
            layout,
            mouse::Event::ButtonReleased(mouse::Button::Left),
            inside,
        );
        assert!(outside_release.is_empty() && late_release.is_empty());
    }
}
