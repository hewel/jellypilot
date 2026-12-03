//! Viewport-sliced artwork grid with animated column reflow.
//!
//! Renders a full-height sparse range where cells look up items by global index.
//! This allows the browse grid to represent the total item count while only
//! generating iced widget trees for the visible and overscanned rows.
//!
//! A change in column count animates each materialized cell from its previous
//! grid position to its new one over `durations.ms300` under the enclosing
//! [`motion::scope`] policy. Animated positions belong to the actual layout,
//! so drawing, pointer/touch input, focus, and image observation agree.
//! Continuous sizing, scrolling, and data updates stay direct.

use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::mouse;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{overlay, Shell};
use iced::widget::{scrollable, Space};
use iced::{Element, Event, Length, Padding, Point, Rectangle, Size, Theme, Vector};

use crate::tokens::TOKENS;

use super::motion::{self, GridMotion};

/// Poster width used when the available width cannot yet be measured.
pub const MIN_ARTWORK_CELL_WIDTH: f32 = TOKENS.spacing.x9l;
/// JellyPilot poster height divided by poster width.
pub const POSTER_ASPECT_RATIO: f32 = 1.5;

const COLUMN_GAP: f32 = TOKENS.spacing.s4;
const ROW_GAP: f32 = TOKENS.spacing.s4;

/// The full parent scroll viewport in signed grid-local coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArtworkGridViewport {
    pub offset_y: f32,
    pub height: f32,
}

impl ArtworkGridViewport {
    /// Converts an iced viewport to grid-local geometry.
    ///
    /// `grid_scroll_margin` is the grid's vertical offset in the scrollable
    /// content. Pass zero when the grid is the first child.
    #[must_use]
    pub fn from_scrollable(viewport: scrollable::Viewport, grid_scroll_margin: f32) -> Self {
        Self::from_scroll_geometry(
            viewport.absolute_offset().y,
            viewport.bounds.height,
            grid_scroll_margin,
        )
    }

    /// Converts raw scroll geometry to grid-local coordinates.
    #[must_use]
    pub fn from_scroll_geometry(
        viewport_offset: f32,
        viewport_height: f32,
        grid_scroll_margin: f32,
    ) -> Self {
        let offset_y = viewport_offset - grid_scroll_margin;
        Self {
            offset_y: if offset_y.is_finite() { offset_y } else { 0.0 },
            height: if offset_y.is_finite() {
                finite_non_negative(viewport_height)
            } else {
                0.0
            },
        }
    }
}

/// Fixed metrics derived from the measured grid width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArtworkGridMetrics {
    pub columns: usize,
    pub cell_width: f32,
    pub cell_height: f32,
    pub row_height: f32,
}

impl ArtworkGridMetrics {
    /// Measures the responsive columns and fixed poster cell geometry.
    /// Metrics for poster cards with a copy area below the artwork: the
    /// artwork keeps the exact 2:3 poster aspect and `copy_height` adds room
    /// for title/caption lines beneath it.
    #[must_use]
    pub fn for_cards(available_width: f32, copy_height: f32) -> Self {
        let mut metrics = Self::for_width(available_width);
        metrics.cell_height += copy_height.max(0.0);
        metrics.row_height = metrics.cell_height + ROW_GAP;
        metrics
    }

    #[must_use]
    pub fn for_width(available_width: f32) -> Self {
        let width = if available_width.is_finite() && available_width > 0.0 {
            available_width
        } else {
            MIN_ARTWORK_CELL_WIDTH
        };
        let columns = (((width + COLUMN_GAP) / (MIN_ARTWORK_CELL_WIDTH + COLUMN_GAP)).floor()
            as usize)
            .max(1);
        let cell_width =
            ((width - COLUMN_GAP * (columns.saturating_sub(1) as f32)) / columns as f32).max(0.0);
        let cell_height = cell_width * POSTER_ASPECT_RATIO;

        Self {
            columns,
            cell_width,
            cell_height,
            row_height: cell_height + ROW_GAP,
        }
    }
}

/// Renders the visible and overscanned rows of a responsive artwork grid.
///
/// The parent supplies measured, grid-local viewport geometry and grid width.
/// Before its first measurement it may supply a bounded fallback viewport.
/// Cells look up items by global item index and may contain any normal
/// iced widgets.
///
/// When `metrics.columns` changes, materialized cells animate from their
/// previous positions; every other change (width, scroll, data) is direct.
pub fn artwork_grid<'a, Message, Builder>(
    item_count: usize,
    metrics: ArtworkGridMetrics,
    viewport: ArtworkGridViewport,
    column_gap: f32,
    cell_builder: Builder,
) -> Element<'a, Message>
where
    Message: 'a,
    Builder: Fn(usize) -> Element<'a, Message>,
{
    artwork_grid_with_overflow(
        item_count,
        metrics,
        viewport,
        column_gap,
        Padding::ZERO,
        cell_builder,
    )
}

/// Like [`artwork_grid`], with a bounded pointer region for artwork that expands
/// outside its fixed slot. Original neighboring slots retain input precedence,
/// and the actual child still decides whether its visible bounds accept input.
pub fn artwork_grid_with_overflow<'a, Message, Builder>(
    item_count: usize,
    metrics: ArtworkGridMetrics,
    viewport: ArtworkGridViewport,
    column_gap: f32,
    visual_overflow: Padding,
    cell_builder: Builder,
) -> Element<'a, Message>
where
    Message: 'a,
    Builder: Fn(usize) -> Element<'a, Message>,
{
    if metrics.columns == 0 {
        return Space::new()._boxed();
    }
    let row_count = item_count.div_ceil(metrics.columns);
    let window = row_window(
        row_count,
        viewport.offset_y,
        viewport.height,
        metrics.row_height,
    );
    let first_item = window.start * metrics.columns;
    let last_item = (window.end * metrics.columns).min(item_count);
    (ArtworkGrid {
        cells: (first_item..last_item).map(&cell_builder).collect(),
        first_item,
        item_count,
        metrics,
        column_gap,
        visual_overflow,
    })
    ._boxed()
}

/// The materialized window of grid cells. `cells[i]` renders item
/// `first_item + i`; positions are absolute in grid-local coordinates, which
/// replaces the former top/bottom spacer elements.
struct ArtworkGrid<'a, Message, Renderer = iced::Renderer> {
    cells: Vec<Element<'a, Message, Theme, Renderer>>,
    first_item: usize,
    item_count: usize,
    metrics: ArtworkGridMetrics,
    column_gap: f32,
    visual_overflow: Padding,
}

/// Grid animation state; `motion` holds the per-item position maps.
#[derive(Debug, Default)]
pub(crate) struct ArtworkGridState {
    pub(crate) motion: GridMotion,
    first_item: usize,
    pointer_owner: Option<usize>,
    touch_owner: Option<(iced::touch::Finger, usize)>,
}

impl ArtworkGridState {
    pub(crate) fn motion_active(&self) -> bool {
        self.motion.tween.is_some()
    }
}

impl<Message, Renderer> ArtworkGrid<'_, Message, Renderer> {
    fn topmost(
        &self,
        layout: Layout,
        children: &[Tree],
        point: Option<Point>,
        viewport: &Rectangle,
    ) -> Option<usize> {
        let point = point.filter(|point| viewport.contains(*point))?;
        layout
            .iter(children)
            .map(|(layout, _)| layout)
            .enumerate()
            .rev()
            .find(|(_, child)| child.bounds().contains(point))
            .or_else(|| {
                layout
                    .iter(children)
                    .map(|(layout, _)| layout)
                    .enumerate()
                    .rev()
                    .find(|(_, child)| {
                        let bounds = child.bounds();
                        Rectangle {
                            x: bounds.x - self.visual_overflow.left,
                            y: bounds.y - self.visual_overflow.top,
                            width: bounds.width
                                + self.visual_overflow.left
                                + self.visual_overflow.right,
                            height: bounds.height
                                + self.visual_overflow.top
                                + self.visual_overflow.bottom,
                        }
                        .contains(point)
                    })
            })
            .map(|(slot, _)| self.first_item + slot)
    }
}

impl<Message, Renderer> iced::advanced::widget::Meta for ArtworkGrid<'_, Message, Renderer> where
    Renderer: iced::advanced::Renderer
{
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for ArtworkGrid<'_, Message, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<ArtworkGridState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(ArtworkGridState::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<ArtworkGridState>();
        if !motion::enabled() {
            state.motion.tween = None;
            state.motion.from.clear();
        } else if state.motion.columns != self.metrics.columns
            && state.motion.columns != 0
            && !state.motion.current.is_empty()
        {
            // Column-count change: animate materialized cells from their
            // displayed positions — final positions plus any in-flight delta —
            // so an interrupted reflow continues from what the user sees.
            // Items without a recorded position appear directly.
            let now = Instant::now();
            state.motion.from = state
                .motion
                .current
                .iter()
                .map(|(item, to)| (*item, *to + state.motion.delta(*item)))
                .collect();
            state.motion.reflow_target = Some((self.metrics, self.column_gap));
            state.motion.tween = Some(motion::Tween::new(0.0, 1.0, now, TOKENS.durations.ms300));
            state.motion.shown = 0.0;
        }
        state.motion.columns = self.metrics.columns;
        // Widget state follows the item index, not its temporary viewport slot.
        let old_first = state.first_item;
        let old_end = old_first.saturating_add(tree.children.len());
        let new_end = self.first_item.saturating_add(self.cells.len());
        if self.first_item >= old_end || new_end <= old_first {
            tree.children.clear();
        } else if self.first_item > old_first {
            tree.children.drain(..self.first_item - old_first);
        } else if self.first_item < old_first {
            tree.children
                .splice(0..0, (self.first_item..old_first).map(|_| Tree::empty()));
        }
        state.first_item = self.first_item;
        state.pointer_owner = state
            .pointer_owner
            .filter(|item| (self.first_item..new_end).contains(item));
        state.touch_owner = state
            .touch_owner
            .filter(|(_, item)| (self.first_item..new_end).contains(item));
        tree.diff_children(&mut self.cells);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fit)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let state = tree.state.downcast_mut::<ArtworkGridState>();
        let cell_size = Size::new(self.metrics.cell_width, self.metrics.cell_height);
        let cell_limits = layout::Limits::new(Size::ZERO, cell_size);
        state.motion.current.clear();
        for (slot, (cell, child)) in self.cells.iter_mut().zip(&mut tree.children).enumerate() {
            let item = self.first_item + slot;
            let position = motion::cell_position(
                item,
                self.metrics.columns,
                self.metrics.cell_width,
                self.metrics.row_height,
                self.column_gap,
            );
            state.motion.current.insert(item, position);
            cell.layout(child, renderer, &cell_limits);
            child.translation = position + state.motion.delta(item) - iced::Point::ORIGIN;
        }
        let row_count = self.item_count.div_ceil(self.metrics.columns.max(1));
        let height = if row_count == 0 {
            0.0
        } else {
            let row_gap = finite_non_negative(self.metrics.row_height - self.metrics.cell_height);
            (row_count as f32 * self.metrics.row_height - row_gap).max(0.0)
        };
        tree.size = limits.resolve(
            Length::Fill,
            Length::Fit,
            Size::new(limits.max.width, height),
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        operation.custom(
            None,
            layout.bounds(),
            tree.state.downcast_mut::<ArtworkGridState>(),
        );
        // Image demand and keyboard focus use the same presented bounds as input.
        operation.traverse(&mut |operation| {
            for (cell, (child_layout, child)) in self
                .cells
                .iter_mut()
                .zip(layout.iter_mut(&mut tree.children))
            {
                cell.operate(child, child_layout, viewport, renderer, operation);
            }
        });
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
        let state = tree.state.downcast_mut::<ArtworkGridState>();
        motion::tick_layout(
            &mut state.motion.tween,
            &mut state.motion.shown,
            1.0,
            event,
            shell,
        );
        if state.motion.tween.is_none() {
            state.motion.from.clear();
        }
        let touch = match event {
            Event::Touch(
                iced::touch::Event::FingerPressed { id, .. }
                | iced::touch::Event::FingerMoved { id, .. }
                | iced::touch::Event::FingerLifted { id, .. }
                | iced::touch::Event::FingerLost { id, .. },
            ) => Some(*id),
            _ => None,
        };
        // Scrollable has already translated the cursor into content coordinates;
        // raw touch positions remain in window coordinates.
        let hit = self.topmost(layout, &tree.children, cursor.position(), viewport);
        let target = if let Some(id) = touch {
            state
                .touch_owner
                .filter(|(owner, _)| *owner == id)
                .map(|(_, item)| item)
                .or_else(|| state.touch_owner.is_none().then_some(hit).flatten())
        } else {
            state.pointer_owner.or(hit)
        };
        for (slot, (cell, (child_layout, child))) in self
            .cells
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .enumerate()
            .rev()
        {
            let item = self.first_item + slot;
            if touch.is_some() && target != Some(item) {
                continue;
            }
            let available = target == Some(item);
            let child_cursor = if available {
                cursor
            } else {
                mouse::Cursor::Unavailable
            };
            let was_captured = shell.is_event_captured();
            cell.update(
                child,
                event,
                child_layout,
                child_cursor,
                renderer,
                shell,
                viewport,
            );
            if available && !was_captured && shell.is_event_captured() {
                match event {
                    Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                        state.pointer_owner = Some(item)
                    }
                    Event::Touch(iced::touch::Event::FingerPressed { id, .. }) => {
                        state.touch_owner = Some((*id, item))
                    }
                    _ => {}
                }
            }
        }
        match event {
            Event::Mouse(mouse::Event::ButtonReleased(_))
            | Event::Window(iced::window::Event::Unfocused) => state.pointer_owner = None,
            Event::Touch(
                iced::touch::Event::FingerLifted { id, .. }
                | iced::touch::Event::FingerLost { id, .. },
            ) if state.touch_owner.is_some_and(|(owner, _)| owner == *id) => {
                state.touch_owner = None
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
        let state = tree.state.downcast_ref::<ArtworkGridState>();
        let target = state
            .pointer_owner
            .or_else(|| self.topmost(layout, &tree.children, cursor.position(), viewport));
        for (slot, (cell, (child_layout, child))) in self
            .cells
            .iter()
            .zip(layout.iter(&tree.children))
            .enumerate()
        {
            let cursor = if target == Some(self.first_item + slot) {
                cursor
            } else {
                mouse::Cursor::Unavailable
            };
            cell.draw(
                child,
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<ArtworkGridState>();
        let target = state
            .pointer_owner
            .or_else(|| self.topmost(layout, &tree.children, cursor.position(), viewport));
        let Some(slot) = target
            .and_then(|item| item.checked_sub(self.first_item))
            .filter(|slot| *slot < self.cells.len())
        else {
            return mouse::Interaction::None;
        };
        self.cells[slot].mouse_interaction(
            &tree.children[slot],
            super::child_layout(layout, tree, slot).expect("laid out child"),
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'a, Message, Theme, Renderer>> {
        overlay::from_children(
            &mut self.cells,
            tree,
            layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct RowWindow {
    visible_start: usize,
    visible_end: usize,
    start: usize,
    end: usize,
}

fn row_window(row_count: usize, offset_y: f32, viewport_height: f32, row_height: f32) -> RowWindow {
    if row_count == 0 || !row_height.is_finite() || row_height <= 0.0 {
        return RowWindow {
            visible_start: 0,
            visible_end: 0,
            start: 0,
            end: 0,
        };
    }

    let viewport_height = if offset_y.is_finite() {
        finite_non_negative(viewport_height)
    } else {
        0.0
    };
    let visible_start = ((offset_y / row_height).floor() as usize).min(row_count);
    let visible_end = if viewport_height == 0.0 {
        visible_start
    } else {
        (((offset_y + viewport_height) / row_height).ceil() as usize).min(row_count)
    };
    let (start, end) = if viewport_height == 0.0 {
        (0, 0)
    } else {
        (
            (((offset_y - viewport_height).max(0.0) / row_height).floor() as usize).min(row_count),
            (((offset_y + 2.0 * viewport_height) / row_height).ceil() as usize).min(row_count),
        )
    };

    RowWindow {
        visible_start,
        visible_end,
        start,
        end,
    }
}

fn finite_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::renderer::Headless;
    use iced::advanced::{
        layout, mouse, renderer, shell, widget::Tree, Layout, Shell, Widget as _,
    };
    use iced::{Alignment, Event, Padding, Point, Rectangle, Size};

    use super::{artwork_grid_with_overflow, ArtworkGridMetrics, ArtworkGridViewport, COLUMN_GAP};
    use crate::widgets::tv_focus;

    fn clickable_grid(width: f32, first_item: usize) -> super::ArtworkGrid<'static, usize, ()> {
        super::ArtworkGrid {
            cells: (first_item..first_item + 8)
                .map(|item| {
                    iced::widget::button(iced::widget::Space::new())
                        .padding(0)
                        .width(iced::Length::Fill)
                        .height(iced::Length::Fill)
                        .on_press(item)
                        ._boxed()
                })
                .collect(),
            first_item,
            item_count: 100,
            metrics: ArtworkGridMetrics::for_width(width),
            column_gap: COLUMN_GAP,
            visual_overflow: Padding::ZERO,
        }
    }

    fn pointer(
        grid: &mut super::ArtworkGrid<'_, usize, ()>,
        tree: &mut Tree,
        node: &Layout,
        event: mouse::Event,
        point: Point,
    ) -> Vec<usize> {
        let mut bus = shell::Bus::new();
        grid.update(
            tree,
            &Event::Mouse(event),
            *node,
            mouse::Cursor::Available(point),
            &(),
            &mut Shell::new(&iced::window::Headless, shell::Waker::noop(), &mut bus),
            &Rectangle::with_size(Size::new(800.0, 800.0)),
        );
        bus.into_iter().collect()
    }

    #[test]
    fn overlapping_reflow_activates_the_topmost_painted_item() {
        let limits = layout::Limits::new(Size::ZERO, Size::new(800.0, 800.0));
        let mut grid = clickable_grid(560.0, 0);
        let mut tree = Tree::new(&grid);
        grid.diff(&mut tree);
        grid.layout(&mut tree, &(), &limits);

        let mut grid = clickable_grid(559.0, 0);
        grid.diff(&mut tree);
        grid.layout(&mut tree, &(), &limits);
        let node = Layout::new(tree.size);
        let point = Point::new(170.0, 30.0);
        assert!(super::super::child_layout(node, &tree, 0)
            .expect("laid out child")
            .bounds()
            .contains(point));
        assert!(super::super::child_layout(node, &tree, 1)
            .expect("laid out child")
            .bounds()
            .contains(point));
        assert!(pointer(
            &mut grid,
            &mut tree,
            &node,
            mouse::Event::ButtonPressed(mouse::Button::Left),
            point,
        )
        .is_empty());
        assert_eq!(
            pointer(
                &mut grid,
                &mut tree,
                &node,
                mouse::Event::ButtonReleased(mouse::Button::Left),
                point,
            ),
            vec![1]
        );
    }

    #[test]
    fn tv_focus_growth_accepts_visible_edges_without_stealing_neighbor_or_clipped_input() {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            renderer::Settings::default(),
            Some("tiny-skia"),
        ))
        .expect("software renderer");
        let metrics = ArtworkGridMetrics {
            columns: 2,
            cell_width: 100.0,
            cell_height: 150.0,
            row_height: 174.0,
        };
        let mut grid = artwork_grid_with_overflow(
            2,
            metrics,
            ArtworkGridViewport {
                offset_y: 0.0,
                height: 400.0,
            },
            24.0,
            Padding {
                top: 18.0,
                left: 8.0,
                right: 80.0,
                bottom: 0.0,
            },
            |index| {
                tv_focus::focus(index == 0, move |progress| {
                    iced::widget::button(iced::widget::space())
                        .padding(0)
                        .width(100.0 * (1.0 + progress * 0.03))
                        .height(150.0 * (1.0 + progress * 0.03))
                        .on_press(index)
                        ._boxed()
                })
                .frame(Size::new(100.0, 150.0), Alignment::Center, Alignment::End)
                ._boxed()
            },
        );
        let mut tree = Tree::new(&grid);
        tree.diff(&mut grid);
        grid.layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(224.0, 400.0)),
        );
        let node = Layout::new(tree.size).move_to(Point::new(20.0, 20.0));
        for (point, viewport, expected) in [
            (
                Point::new(19.0, 18.0),
                Rectangle::with_size(Size::new(400.0, 400.0)),
                vec![0],
            ),
            (
                Point::new(145.0, 21.0),
                Rectangle::with_size(Size::new(400.0, 400.0)),
                vec![1],
            ),
            (
                Point::new(19.0, 18.0),
                Rectangle::new(Point::new(20.0, 20.0), Size::new(224.0, 400.0)),
                vec![],
            ),
        ] {
            let mut bus = shell::Bus::new();
            for event in [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                grid.update(
                    &mut tree,
                    &Event::Mouse(event),
                    node,
                    mouse::Cursor::Available(point),
                    &renderer,
                    &mut Shell::new(&iced::window::Headless, shell::Waker::noop(), &mut bus),
                    &viewport,
                );
            }
            assert_eq!(bus.into_iter().collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn virtualized_slot_reuse_cannot_transfer_a_press_to_another_item() {
        let limits = layout::Limits::new(Size::ZERO, Size::new(800.0, 800.0));
        let mut grid = clickable_grid(560.0, 0);
        let mut tree = Tree::new(&grid);
        grid.diff(&mut tree);
        grid.layout(&mut tree, &(), &limits);
        let node = Layout::new(tree.size);
        pointer(
            &mut grid,
            &mut tree,
            &node,
            mouse::Event::ButtonPressed(mouse::Button::Left),
            Point::new(20.0, 20.0),
        );

        let mut grid = clickable_grid(560.0, 4);
        grid.diff(&mut tree);
        grid.layout(&mut tree, &(), &limits);
        let node = Layout::new(tree.size);
        let point = Point::new(20.0, grid.metrics.row_height + 20.0);
        assert!(pointer(
            &mut grid,
            &mut tree,
            &node,
            mouse::Event::ButtonReleased(mouse::Button::Left),
            point,
        )
        .is_empty());
        pointer(
            &mut grid,
            &mut tree,
            &node,
            mouse::Event::ButtonPressed(mouse::Button::Left),
            point,
        );
        assert_eq!(
            pointer(
                &mut grid,
                &mut tree,
                &node,
                mouse::Event::ButtonReleased(mouse::Button::Left),
                point,
            ),
            vec![4]
        );
    }

    #[test]
    fn touch_selects_the_scrolled_item_using_content_coordinates() {
        use iced::touch;

        let limits = layout::Limits::new(Size::ZERO, Size::new(800.0, 800.0));
        let mut grid = clickable_grid(560.0, 4);
        let mut tree = Tree::new(&grid);
        grid.diff(&mut tree);
        grid.layout(&mut tree, &(), &limits);
        let node = Layout::new(tree.size);
        let viewport = Rectangle::new(
            Point::new(0.0, grid.metrics.row_height),
            Size::new(560.0, 200.0),
        );
        let cursor = mouse::Cursor::Available(Point::new(20.0, grid.metrics.row_height + 20.0));
        let position = Point::new(20.0, 20.0);
        let mut messages = shell::Bus::new();
        // Native Scrollable translates the cursor, not the raw touch event.
        for event in [
            touch::Event::FingerPressed {
                id: touch::Finger(1),
                position,
            },
            touch::Event::FingerLifted {
                id: touch::Finger(1),
                position,
            },
        ] {
            grid.update(
                &mut tree,
                &Event::Touch(event),
                node,
                cursor,
                &(),
                &mut Shell::new(&iced::window::Headless, shell::Waker::noop(), &mut messages),
                &viewport,
            );
        }
        assert_eq!(messages.into_iter().collect::<Vec<_>>(), vec![4]);
    }

    #[test]
    fn continuous_resize_remains_direct_during_column_reflow() {
        let limits = layout::Limits::new(Size::ZERO, Size::new(800.0, 800.0));
        let mut grid = clickable_grid(560.0, 0);
        let mut tree = Tree::new(&grid);
        grid.diff(&mut tree);
        grid.layout(&mut tree, &(), &limits);
        let mut grid = clickable_grid(559.0, 0);
        grid.diff(&mut tree);
        grid.layout(&mut tree, &(), &limits);
        let before = super::super::child_layout(Layout::new(tree.size), &tree, 1)
            .expect("laid out child")
            .bounds();
        let previous_width = grid.metrics.cell_width;

        let mut grid = clickable_grid(558.0, 0);
        grid.diff(&mut tree);
        grid.layout(&mut tree, &(), &limits);
        let after = super::super::child_layout(Layout::new(tree.size), &tree, 1)
            .expect("laid out child")
            .bounds();
        let width_delta = grid.metrics.cell_width - previous_width;
        assert!((after.x - before.x - width_delta).abs() < 0.001);
        assert!((after.width - before.width - width_delta).abs() < 0.001);
    }
}
