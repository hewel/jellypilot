use iced::widget::Widget as _;
use std::borrow::Cow;

use super::{account, browse, detail, home, motion, personal_lists, player, settings};
use crate::app::message::{BrowseMessage, HomeMessage, Message, SettingsMessage, ShellMessage};
use crate::app::personal_lists::Route;
use crate::app::shell::{SEARCH_INPUT_ID, SEARCH_TRIGGER_ID, SETTINGS_TRIGGER_ID};
use crate::app::state::{Destination, State};
use crate::i18n::Localizer;
use iced::widget::{
  button, column, container, modal, row, scrollable, space, stack, text, text_input, Column, Id,
  Row,
};
use iced::{Alignment, Background, Element, Fill, Length};
use jellypilot_core::config::AppMode;
use jellypilot_core::LoadState;
use jellypilot_ui::fonts::{BODY_FONT, HEADING_FONT};
use jellypilot_ui::icons::{
  icon_for_control_state, icon_with_color, Icon, IconControlState, IconSize,
};
use jellypilot_ui::layout::SizeClass;
use jellypilot_ui::overlay::{focus_tooltip, popover, PopoverOptions, TooltipOptions};
use jellypilot_ui::tokens::{SETTINGS_MODAL_HEIGHT, SETTINGS_MODAL_WIDTH, TOKENS};
use jellypilot_ui::variants::{ButtonVariant, SurfaceVariant};
use jellypilot_ui::widgets::control_button::{control_button, control_button_content};
use jellypilot_ui::widgets::ellipsis_text::ellipsis_text;
use jellypilot_ui::widgets::escape_input::clear_on_escape;
use jellypilot_ui::widgets::inert::inert;
use jellypilot_ui::widgets::search_field::search_field;
use jellypilot_ui::widgets::skeleton::skeleton_block;
use jellypilot_ui::widgets::{settings as settings_style, sidebar};
#[allow(dead_code)]
pub(crate) const SIDEBAR_WIDTH: f32 = 220.0;
#[allow(dead_code)]
pub(crate) const SIDEBAR_RAIL_WIDTH: f32 = 72.0;
/// Width of the two shell hairlines (sidebar edge and player-bar edge).
pub(crate) const HAIRLINE_WIDTH: f32 = 1.0;

fn platform_search_hint() -> &'static str {
  if cfg!(target_os = "macos") {
    "⌘K"
  } else {
    "Ctrl K"
  }
}

/// Floating top navigation takes no horizontal gutter width.
pub(crate) fn sidebar_width(_class: SizeClass) -> f32 {
  0.0
}

pub fn view(state: &State) -> Element<'_, Message> {
  if state.app_mode() == AppMode::ControlOnly {
    return control_only_view(state);
  }
  if crate::embedded::enabled()
    && state.shell.destination == Destination::NowPlaying
    && state.playback.view.lifecycle.playback_active
  {
    let player = player::embedded(state);
    return stack![
      if state.shell.settings_open {
        inert(player)
      } else {
        player
      },
      settings_layer(state)
    ]
    .width(Fill)
    .height(Fill)
    .boxed();
  }
  let palette = state.palette();
  let class = SizeClass::from_width(state.shell.window_size.width);
  let is_hero_page = matches!(
    state.shell.destination,
    Destination::Home | Destination::Detail(_)
  );
  let ambient_bg = super::hero_morph::backdrop(
    ambient_backdrop_handle(state),
    if is_hero_page { 0.0 } else { 1.0 },
    is_hero_page,
  );
  let content: Element<'_, Message> = match &state.shell.destination {
    Destination::Home => home::view(state),
    Destination::Library { .. } | Destination::Search(_) => browse::view(state),
    Destination::PersonalLists(_) => personal_lists::view(state),
    Destination::SavedBrowse => super::saved_browse::page(state),
    Destination::Detail(_) => detail::view(state),
    Destination::NowPlaying if crate::embedded::enabled() => player::full(state),
    Destination::NowPlaying => home::view(state),
  };
  let content = motion::transition(
    super::scroll_memory::remember(content, &state.shell.scroll_memory),
    motion::page_key(&state.shell.destination),
  );
  let main_stage = stack![
    ambient_bg,
    content,
    top_nav_island(state, class),
    super::undo_notice::view(state),
  ]
  .width(Fill)
  .height(Fill);
  let mut right = Column::<Element<'_, Message>>::new().spacing(0.0).push(
    (container(main_stage).width(Fill).height(Fill)).boxed(),
  );
  // The docked bar is a player-control surface: it collapses over the surface
  // duration so the content above reclaims its slot as it exits. When playback
  // stops, the retained snapshot keeps drawing the real bar through the exit.
  let player_bar = player::bar(state);
  let player_bar_visible = player_bar.is_some();
  let player_bar: Element<'_, Message> =
    if let Some(player_bar) = player_bar.or_else(|| player::retained_bar(state)) {
      Column::<Element<'_, Message>>::new()
        .spacing(0.0)
        .push(
          (container(space::horizontal())
            .width(Fill)
            .height(HAIRLINE_WIDTH)
            .style(move |_| {
              iced::widget::container::Style::default().background(palette.colors.outlineVariant)
            }))
          .boxed(),
        )
        .push((player_bar).boxed())
        .boxed()
    } else {
      space().boxed()
    };
  let player_bar = motion::collapse(player_bar, player_bar_visible);
  right = right.push((player_bar).boxed());
  let body = right.width(Fill).height(Fill);

  let base_view = container(body)
    .width(Fill)
    .height(Fill)
    .style(|theme| jellypilot_ui::theme::surface_variant(theme, SurfaceVariant::Canvas));

  // The modal layer stays mounted so its exit can animate; the inert shield
  // follows the logical open state, not the animation.
  let mut layers = stack![if state.shell.settings_open {
    inert(base_view)
  } else {
    base_view.boxed()
  }];
  if let Some(loading) = player::starting_indicator(state) {
    layers = layers.push(loading);
  }
  layers = layers.push(settings_layer(state));
  layers.width(Fill).height(Fill).boxed()
}

/// The Settings dialog wrapped in the shared surface reveal so open/close
/// animate over the surface duration.
fn settings_layer(state: &State) -> Element<'_, Message> {
  motion::reveal(settings_modal(state), state.shell.settings_open)
}

/// Control-Only shell: full-window Now Playing without browser chrome,
/// with the same Settings dialog used by the full shell.
fn control_only_view(state: &State) -> Element<'_, Message> {
  let player = player::full(state);
  let content = stack![
    if state.shell.settings_open {
      inert(player)
    } else {
      player
    },
    settings_layer(state)
  ];
  container(content)
    .width(Fill)
    .height(Fill)
    .style(|theme| jellypilot_ui::theme::surface_variant(theme, SurfaceVariant::Canvas))
    .boxed()
}

/// Picks the ambient backdrop image for the fixed full-window morph shader:
/// on Detail, uses the selected item's backdrop if loaded; otherwise falls
/// back to the Home screen's current featured backdrop.
pub(crate) fn ambient_backdrop_handle(state: &State) -> Option<iced::widget::image::Handle> {
  let full = state.full.as_ref()?;
  if let Destination::Detail(item_id) = &state.shell.destination {
    if let Some(handle) = full
      .detail
      .artwork
      .get(crate::app::detail::DETAIL_BACKDROP_KEY)
      .and_then(crate::app::artwork::ImageCell::handle)
    {
      return Some(handle.clone());
    }
    // Immediate zero-latency fallback while full-res Detail backdrop decodes:
    // reuse any already-loaded Home HeroBackdrop or Browse card artwork for this item.
    let series_id = full
      .detail
      .items
      .get(item_id)
      .and_then(|item| item.series_id.as_deref());
    for candidate_id in [Some(item_id.as_str()), series_id].into_iter().flatten() {
      let hero_key = crate::app::home::ArtworkPlacement::HeroBackdrop.key(candidate_id);
      if let Some(handle) = full
        .home
        .artwork
        .get(&hero_key)
        .and_then(crate::app::artwork::ImageCell::handle)
      {
        return Some(handle.clone());
      }
      if let Some(handle) = full
        .browse
        .artwork
        .get(candidate_id)
        .and_then(crate::app::artwork::ImageCell::handle)
      {
        return Some(handle.clone());
      }
    }
  }
  let featured = full.home.data.featured_item()?;
  let key = crate::app::home::ArtworkPlacement::HeroBackdrop.key(&featured.id);
  full
    .home
    .artwork
    .get(&key)
    .and_then(crate::app::artwork::ImageCell::handle)
    .cloned()
}

struct ExpandableNavPill<'a> {
  icon: Element<'a, Message>,
  label: Element<'a, Message>,
  active: bool,
  on_press: Option<Message>,
}

#[derive(Default)]
struct NavPillState {
  hovered: bool,
  pressed: bool,
  progress: f32,
  from: f32,
  started: Option<std::time::Instant>,
}

impl iced::advanced::widget::Meta for ExpandableNavPill<'_> {}

impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> for ExpandableNavPill<'_> {
  fn tag(&self) -> iced::advanced::widget::tree::Tag {
    iced::advanced::widget::tree::Tag::of::<NavPillState>()
  }

  fn state(&self) -> iced::advanced::widget::tree::State {
    let initial = if self.active { 1.0 } else { 0.0 };
    iced::advanced::widget::tree::State::new(NavPillState {
      hovered: false,
      pressed: false,
      progress: initial,
      from: initial,
      started: None,
    })
  }

  fn diff(&mut self, tree: &mut iced::advanced::widget::Tree) {
    tree.diff_children(&mut [&mut self.icon, &mut self.label]);
    let state = tree.state.downcast_mut::<NavPillState>();
    let target = if self.active || state.hovered {
      1.0
    } else {
      0.0
    };
    if (state.progress - target).abs() > 0.001 && state.started.is_none() {
      if jellypilot_ui::widgets::motion::enabled() {
        state.from = state.progress;
        state.started = Some(std::time::Instant::now());
      } else {
        state.progress = target;
      }
    }
  }

  fn size(&self) -> iced::Size<Length> {
    iced::Size::new(Length::Shrink, Length::Fixed(36.0))
  }

  fn layout(
    &mut self,
    tree: &mut iced::advanced::widget::Tree,
    renderer: &iced::Renderer,
    limits: &iced::advanced::layout::Limits,
  ) {
    let state = tree.state.downcast_ref::<NavPillState>();
    let progress = state.progress;
    self.icon.layout(
      &mut tree.children[0],
      renderer,
      &iced::advanced::layout::Limits::new(iced::Size::ZERO, iced::Size::new(36.0, 36.0)),
    );
    self.label.layout(
      &mut tree.children[1],
      renderer,
      &iced::advanced::layout::Limits::new(iced::Size::ZERO, iced::Size::new(220.0, 36.0)),
    );
    let icon_size = tree.children[0].size;
    let label_size = tree.children[1].size;
    let collapsed_w = 36.0_f32;
    let expanded_w = (12.0 + icon_size.width + 8.0 + label_size.width + 14.0).max(collapsed_w);
    let width = collapsed_w + (expanded_w - collapsed_w) * progress;
    let size = limits.resolve(width, 36.0, iced::Size::new(width, 36.0));
    let icon_x = (collapsed_w - icon_size.width) * 0.5 * (1.0 - progress) + 12.0 * progress;
    let icon_y = (size.height - icon_size.height) * 0.5;
    let label_x = 12.0 + icon_size.width + 8.0;
    let label_y = (size.height - label_size.height) * 0.5;
    tree.children[0].translation = iced::Vector::new(icon_x, icon_y);
    tree.children[1].translation = iced::Vector::new(label_x, label_y);
    tree.size = size;
  }

  fn update(
    &mut self,
    tree: &mut iced::advanced::widget::Tree,
    event: &iced::Event,
    layout: iced::advanced::Layout,
    cursor: iced::mouse::Cursor,
    _renderer: &iced::Renderer,
    shell: &mut iced::advanced::Shell<'_, Message>,
    _viewport: &iced::Rectangle,
  ) {
    let bounds = layout.bounds();
    let state = tree.state.downcast_mut::<NavPillState>();
    let hovered_now = cursor.is_over(bounds);
    let want_expanded = self.active || hovered_now;
    let target = if want_expanded { 1.0 } else { 0.0 };

    if hovered_now != state.hovered {
      state.hovered = hovered_now;
      if jellypilot_ui::widgets::motion::enabled() {
        state.from = state.progress;
        state.started = Some(std::time::Instant::now());
        shell.request_redraw();
      } else {
        state.progress = target;
        state.started = None;
        shell.invalidate_layout();
      }
    }

    if let (Some(started), iced::Event::Window(iced::window::Event::RedrawRequested(now))) =
      (state.started, event)
    {
      if !jellypilot_ui::widgets::motion::enabled() {
        state.progress = target;
        state.started = None;
        shell.invalidate_layout();
      } else {
        let elapsed = now.saturating_duration_since(started).as_secs_f32() / 0.22;
        let eased = TOKENS.easings.standard.sample(elapsed);
        state.progress = state.from + (target - state.from) * eased;
        shell.invalidate_layout();
        if elapsed >= 1.0 {
          state.progress = target;
          state.started = None;
        } else {
          shell.request_redraw();
        }
      }
    }

    match event {
      iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)) => {
        if hovered_now && self.on_press.is_some() {
          state.pressed = true;
          shell.capture_event();
        }
      }
      iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
        if state.pressed {
          state.pressed = false;
          if hovered_now {
            if let Some(message) = self.on_press.clone() {
              shell.publish(message);
            }
          }
          shell.capture_event();
        }
      }
      _ => {}
    }
  }

  fn mouse_interaction(
    &self,
    _tree: &iced::advanced::widget::Tree,
    layout: iced::advanced::Layout,
    cursor: iced::mouse::Cursor,
    _viewport: &iced::Rectangle,
    _renderer: &iced::Renderer,
  ) -> iced::mouse::Interaction {
    if cursor.is_over(layout.bounds()) && self.on_press.is_some() {
      iced::mouse::Interaction::Pointer
    } else {
      iced::mouse::Interaction::default()
    }
  }

  fn draw(
    &self,
    tree: &iced::advanced::widget::Tree,
    renderer: &mut iced::Renderer,
    theme: &iced::Theme,
    style: &iced::advanced::renderer::Style,
    layout: iced::advanced::Layout,
    cursor: iced::mouse::Cursor,
    viewport: &iced::Rectangle,
  ) {
    use iced::advanced::Renderer as _;
    let state = tree.state.downcast_ref::<NavPillState>();
    let bounds = layout.bounds();
    let palette = jellypilot_ui::tokens::palette(theme);
    let background = if self.active {
      Some(Background::Color(if state.hovered {
        palette.colors.actionHover
      } else {
        palette.colors.action
      }))
    } else if state.hovered || state.progress > 0.02 {
      Some(Background::Color(
        palette
          .colors
          .onSurface
          .scale_alpha(0.14 * state.progress.max(if state.hovered { 1.0 } else { 0.0 })),
      ))
    } else {
      None
    };
    if let Some(bg) = background {
      renderer.fill_quad(
        iced::advanced::renderer::Quad {
          bounds,
          border: iced::Border {
            radius: TOKENS.radii.full.into(),
            ..iced::Border::default()
          },
          ..iced::advanced::renderer::Quad::default()
        },
        bg,
      );
    }
    let mut children = layout.iter(&tree.children);
    if let Some((icon_layout, icon_tree)) = children.next() {
      self.icon.draw(
        icon_tree,
        renderer,
        theme,
        style,
        icon_layout,
        cursor,
        viewport,
      );
    }
    if state.progress > 0.12 {
      if let Some((label_layout, label_tree)) = children.next() {
        let clip_bounds = bounds.intersection(viewport).unwrap_or(*viewport);
        renderer.with_layer(clip_bounds, |renderer| {
          self.label.draw(
            label_tree,
            renderer,
            theme,
            style,
            label_layout,
            cursor,
            &clip_bounds,
          );
        });
      }
    }
  }
}

fn island_action_pill<'a>(
  state: &'a State,
  icon: Icon,
  label: String,
  active: bool,
  on_press: Option<Message>,
) -> Element<'a, Message> {
  let palette = state.palette();
  let ink = if active {
    palette.colors.onAction
  } else {
    palette.colors.onControl
  };
  iced::advanced::Widget::_boxed(ExpandableNavPill {
    icon: icon_with_color(icon, IconSize::Sm, ink).boxed(),
    label: text(label)
      .font(if active { HEADING_FONT } else { BODY_FONT })
      .size(13)
      .color(ink)
      .wrapping(iced::widget::text::Wrapping::None)
      .boxed(),
    active,
    on_press,
  })
}

fn island_nav_button<'a>(
  state: &'a State,
  icon: Icon,
  label: String,
  destination: Destination,
  active: bool,
) -> Element<'a, Message> {
  island_action_pill(
    state,
    icon,
    label,
    active,
    Some(Message::Home(HomeMessage::Navigate(destination))),
  )
}

/// Floating top glass pill navigation bar.
/// Library and navigation pills stay compact icon circles at rest and expand
/// smoothly sideways on hover (or when active) to reveal their names.
fn top_nav_island(state: &State, _class: SizeClass) -> Element<'_, Message> {
  let mut nav_items = Row::<Element<'_, Message>>::new()
    .spacing(TOKENS.spacing.s1)
    .align_y(Alignment::Center)
    .push(island_nav_button(
      state,
      Icon::Home,
      state.t("common-home"),
      Destination::Home,
      state.shell.destination == Destination::Home,
    ));

  if let LoadState::Ready(shortcuts) = &state
    .full
    .as_ref()
    .expect("FullUi required")
    .home
    .data
    .shortcuts
  {
    for shortcut in shortcuts.iter().take(8) {
      let destination = Destination::Library {
        library_id: shortcut.id.clone(),
        collection_type: shortcut.collection_type.clone(),
      };
      let active = state.shell.destination == destination;
      nav_items = nav_items.push(island_nav_button(
        state,
        Icon::for_collection_type(&shortcut.collection_type),
        shortcut.name.clone(),
        destination,
        active,
      ));
    }
  }

  let personal_destination = Destination::PersonalLists(Route::Overview);
  let personal_active = matches!(state.shell.destination, Destination::PersonalLists(_));
  nav_items = nav_items
    .push(island_nav_button(
      state,
      Icon::Heart,
      state.t("shell-personal-lists"),
      personal_destination,
      personal_active,
    ))
    .push(island_nav_button(
      state,
      Icon::Filter,
      state.t("saved-filters-title"),
      Destination::SavedBrowse,
      state.shell.destination == Destination::SavedBrowse,
    ));

  let main_island = container(nav_items)
    .padding([5, 8])
    .style(jellypilot_ui::widgets::container::glass_island);

  let search_active =
    state.shell.compact_search_open || matches!(state.shell.destination, Destination::Search(_));
  let search_trigger = container(island_action_pill(
    state,
    Icon::Search,
    state.t("common-search"),
    search_active,
    Some(Message::Shell(ShellMessage::ToggleCompactSearch)),
  ))
  .id(SEARCH_TRIGGER_ID);
  let search_draft = &state
    .full
    .as_ref()
    .expect("FullUi required")
    .browse
    .search_input;
  let search_popover = popover(
    search_trigger,
    unified_search_field(state.kernel.locale, search_draft, None),
    state.shell.compact_search_open,
    PopoverOptions {
      width: Some(300.0),
      ..PopoverOptions::default()
    },
    Message::Shell(ShellMessage::DismissCompactSearch),
  );

  let refreshing = crate::app::shell::refresh_busy(state);
  let refresh = container(island_action_pill(
    state,
    Icon::Refresh,
    if refreshing {
      state.t("shell-refreshing")
    } else {
      state.t("common-refresh")
    },
    refreshing,
    (!refreshing).then_some(Message::Shell(ShellMessage::RefreshCurrent)),
  ))
  .id("shell.refresh");

  let settings = container(island_action_pill(
    state,
    Icon::Settings,
    state.t("common-settings"),
    state.shell.settings_open,
    Some(Message::Settings(SettingsMessage::Open)),
  ))
  .id(SETTINGS_TRIGGER_ID);

  let secondary_island = container(
    row![
      search_popover,
      refresh,
      settings,
      container(account::sidebar_popover(state)).width(Length::Fixed(36.0)),
    ]
    .spacing(TOKENS.spacing.s1)
    .align_y(Alignment::Center),
  )
  .padding([5, 8])
  .style(jellypilot_ui::widgets::container::glass_island);

  container(
    row![main_island, secondary_island]
      .spacing(TOKENS.spacing.s3)
      .align_y(Alignment::Center),
  )
  .padding(iced::Padding {
    top: 12.0,
    right: 16.0,
    bottom: 0.0,
    left: 16.0,
  })
  .width(Fill)
  .align_x(Alignment::Center)
  .align_y(Alignment::Start)
  .boxed()
}

#[allow(dead_code)]
fn sidebar(
  state: &State,
  class: SizeClass,
  skeleton_phase: f32,
  reduced_motion: bool,
) -> container::Container<'_, Element<'_, Message>> {
  match class {
    SizeClass::Compact => sidebar_compact(state),
    SizeClass::Standard | SizeClass::Wide => sidebar_full(state, skeleton_phase, reduced_motion),
  }
}

fn sidebar_full(
  state: &State,
  skeleton_phase: f32,
  reduced_motion: bool,
) -> container::Container<'_, Element<'_, Message>> {
  let search_draft = &state
    .full
    .as_ref()
    .expect("FullUi required")
    .browse
    .search_input;
  let search_slot =
    unified_search_field(state.kernel.locale, search_draft, Some(SEARCH_TRIGGER_ID));
  let personal_destination = Destination::PersonalLists(Route::Overview);
  let personal_active = matches!(state.shell.destination, Destination::PersonalLists(_));
  let personal_navigation = Column::<Element<'_, Message>>::new()
    .spacing(TOKENS.spacing.s0_5)
    .push(
      (destination_button(
        Icon::Home,
        state.t("common-home"),
        Destination::Home,
        state.shell.destination == Destination::Home,
      ))
      .boxed(),
    )
    .push(
      (destination_button(
        Icon::Heart,
        state.t("shell-personal-lists"),
        personal_destination,
        personal_active,
      ))
      .boxed(),
    )
    .push(
      (destination_button(
        Icon::Filter,
        state.t("saved-filters-title"),
        Destination::SavedBrowse,
        state.shell.destination == Destination::SavedBrowse,
      ))
      .boxed(),
    );

  let libraries = match &state
    .full
    .as_ref()
    .expect("FullUi required")
    .home
    .data
    .shortcuts
  {
    LoadState::Idle | LoadState::Loading => Column::<Element<'_, Message>>::new()
      .spacing(TOKENS.spacing.s0_5)
      .push((shortcut_skeleton(skeleton_phase, reduced_motion)).boxed())
      .push((shortcut_skeleton(skeleton_phase, reduced_motion)).boxed()),
    LoadState::Ready(shortcuts) => {
      let mut libraries = Column::<Element<'_, Message>>::new().spacing(TOKENS.spacing.s0_5);
      for shortcut in shortcuts {
        let destination = Destination::Library {
          library_id: shortcut.id.clone(),
          collection_type: shortcut.collection_type.clone(),
        };
        let active = state.shell.destination == destination;
        libraries = libraries.push(
          (destination_button(
            Icon::for_collection_type(&shortcut.collection_type),
            &shortcut.name,
            destination,
            active,
          ))
          .boxed(),
        );
      }
      libraries
    }
    LoadState::Failed(_) => Column::<Element<'_, Message>>::new().push(
      (text(state.t("shell-libraries-unavailable"))
        .size(12)
        .color(state.palette().colors.warning))
      .boxed(),
    ),
  };

  let mut library_heading = row![text(state.t("shell-libraries"))
    .size(12)
    .color(state.palette().text.metadata)]
  .width(Fill)
  .align_y(Alignment::Center);
  if let LoadState::Ready(shortcuts) = &state
    .full
    .as_ref()
    .expect("FullUi required")
    .home
    .data
    .shortcuts
  {
    library_heading = library_heading.push((space::horizontal()).boxed()).push(
      (text(shortcuts.len().to_string())
        .size(12)
        .color(state.palette().text.metadata))
      .boxed(),
    );
  }
  let library_heading = container(library_heading).padding(iced::Padding {
    top: 0.0,
    right: TOKENS.spacing.s3,
    bottom: TOKENS.spacing.s1_5,
    left: TOKENS.spacing.s3,
  });
  let main = column![search_slot, personal_navigation, library_heading]
    .spacing(TOKENS.spacing.s2)
    .width(Fill);
  let libraries = scrollable(libraries)
    .smooth_scroll(false)
    .width(Fill)
    .height(Fill)
    .style(jellypilot_ui::theme::scrollable);
  let bottom = sidebar_footer(state, false);
  let content = column![main, libraries, bottom]
    .spacing(TOKENS.spacing.s2)
    .width(Fill)
    .height(Fill);

  container(content.boxed())
    .padding([TOKENS.spacing.s4, TOKENS.spacing.s3])
    .height(Fill)
    .style(|_theme| container::Style {
      background: Some(Background::Color(state.palette().colors.sidebarBg)),
      ..container::Style::default()
    })
}

/// One shared neutral field keeps the full sidebar and compact-search popover
/// visually and behaviorally identical. The compact rail owns the trigger ID;
/// the expanded field owns it directly.
fn unified_search_field<'a>(
  locale: Localizer,
  search_draft: &'a str,
  trigger_id: Option<&'static str>,
) -> Element<'a, Message> {
  let leading = control_button(Some(Icon::Search), None, ButtonVariant::Text)
    .style(sidebar::search_action)
    .icon_size(IconSize::Sm)
    .min_height(30.0)
    .padding([7, 8])
    .on_press(Message::Browse(BrowseMessage::SearchSubmitted));
  let leading = match trigger_id {
    Some(id) => leading.id(id),
    None => leading,
  };
  let input = clear_on_escape(
    text_input(locale.text("shell-search-placeholder"), search_draft)
      .on_input(|value| Message::Browse(BrowseMessage::SearchInputChanged(value)))
      .on_submit(Message::Browse(BrowseMessage::SearchSubmitted))
      .id(Id::new(SEARCH_INPUT_ID))
      .padding([5, 0])
      .size(12)
      .width(Fill)
      .style(sidebar::search_input),
    Message::Shell(ShellMessage::ClearSearch),
  );
  let keycap = container(
    text(platform_search_hint())
      .size(11)
      .style(|theme| text::Style {
        color: Some(jellypilot_ui::tokens::palette(theme).text.metadata),
        ..text::Style::default()
      }),
  )
  .center_x(Length::Fixed(44.0))
  .center_y(Length::Fixed(30.0));
  let trailing: Element<'_, Message> = if search_draft.is_empty() {
    keycap.boxed()
  } else {
    focus_tooltip(
      control_button(Some(Icon::Close), None, ButtonVariant::Text)
        .style(sidebar::search_action)
        .icon_size(IconSize::Sm)
        .min_height(30.0)
        .padding([7, 8])
        .width(Length::Fixed(44.0))
        .content_centered(true)
        .on_press(Message::Shell(ShellMessage::ClearSearch)),
      locale.text("shell-clear-search"),
      TooltipOptions::default(),
    )
  };

  search_field(leading, input, trailing).boxed()
}

fn sidebar_compact(state: &State) -> container::Container<'_, Element<'_, Message>> {
  let search_trigger = focus_tooltip(
    control_button(Some(Icon::Search), None, ButtonVariant::Tonal)
      .style(sidebar::personal)
      .id(SEARCH_TRIGGER_ID)
      .min_height(36.0)
      .padding([7, 0])
      .width(Fill)
      .content_centered(true)
      .on_press(Message::Shell(ShellMessage::ToggleCompactSearch)),
    state.t("common-search"),
    TooltipOptions::default(),
  );
  let search_draft = &state
    .full
    .as_ref()
    .expect("FullUi required")
    .browse
    .search_input;
  let compact_search_content = unified_search_field(state.kernel.locale, search_draft, None);
  let compact_search = popover(
    search_trigger,
    compact_search_content,
    state.shell.compact_search_open,
    PopoverOptions {
      width: Some(288.0),
      ..PopoverOptions::default()
    },
    Message::Shell(ShellMessage::DismissCompactSearch),
  );
  let personal_destination = Destination::PersonalLists(Route::Overview);
  let personal_active = matches!(state.shell.destination, Destination::PersonalLists(_));
  let personal_navigation = Column::<Element<'_, Message>>::new()
    .spacing(TOKENS.spacing.s1_5)
    .align_x(Alignment::Center)
    .width(Fill)
    .push(
      (compact_destination_button(
        Icon::Home,
        state.t("common-home"),
        Destination::Home,
        state.shell.destination == Destination::Home,
      ))
      .boxed(),
    );
  let libraries = match &state
    .full
    .as_ref()
    .expect("FullUi required")
    .home
    .data
    .shortcuts
  {
    LoadState::Idle | LoadState::Loading => Column::<Element<'_, Message>>::new()
      .spacing(TOKENS.spacing.s2)
      .align_x(Alignment::Center)
      .push(
        (shortcut_skeleton(
          state.shell.skeleton_phase,
          state.kernel.settings.snapshot().reduced_motion(),
        ))
        .boxed(),
      )
      .push(
        (shortcut_skeleton(
          state.shell.skeleton_phase,
          state.kernel.settings.snapshot().reduced_motion(),
        ))
        .boxed(),
      ),
    LoadState::Ready(shortcuts) => {
      let mut libraries = Column::<Element<'_, Message>>::new()
        .spacing(TOKENS.spacing.s1_5)
        .align_x(Alignment::Center);
      for shortcut in shortcuts {
        let destination = Destination::Library {
          library_id: shortcut.id.clone(),
          collection_type: shortcut.collection_type.clone(),
        };
        let active = state.shell.destination == destination;
        libraries = libraries.push(
          (compact_destination_button(
            Icon::for_collection_type(&shortcut.collection_type),
            &shortcut.name,
            destination,
            active,
          ))
          .boxed(),
        );
      }
      libraries
    }
    LoadState::Failed(_) => Column::<Element<'_, Message>>::new()
      .push((icon_with_color(Icon::Warning, IconSize::Sm, state.palette().colors.warning)).boxed()),
  };
  let personal_navigation = personal_navigation
    .push(
      (compact_destination_button(
        Icon::Heart,
        state.t("shell-personal-lists"),
        personal_destination,
        personal_active,
      ))
      .boxed(),
    )
    .push(
      (compact_destination_button(
        Icon::Filter,
        state.t("saved-filters-title"),
        Destination::SavedBrowse,
        state.shell.destination == Destination::SavedBrowse,
      ))
      .boxed(),
    );
  let bottom = sidebar_footer(state, true);

  let content = column![
    compact_search,
    personal_navigation,
    scrollable(libraries).smooth_scroll(false).height(Fill),
    bottom
  ]
  .spacing(TOKENS.spacing.s4)
  .width(Fill)
  .height(Fill);

  container(content.boxed())
    .padding(TOKENS.spacing.s4)
    .height(Fill)
    .style(|_theme| container::Style {
      background: Some(Background::Color(state.palette().colors.sidebarBg)),
      ..container::Style::default()
    })
}

fn settings_modal(state: &State) -> Element<'_, Message> {
  let palette = state.palette();
  let modal_content = container(settings::view(state)).width(Fill).height(Fill);

  let dialog = container(super::modal_dismiss::dismissible(
    modal_content
      .width(Length::Fixed(
        (state.shell.window_size.width - 48.0).clamp(0.0, SETTINGS_MODAL_WIDTH),
      ))
      .height(Length::Fixed(
        (state.shell.window_size.height - 48.0).clamp(0.0, SETTINGS_MODAL_HEIGHT),
      ))
      .padding(1)
      .clip(true)
      .style(settings_style::dialog),
    Message::Settings(SettingsMessage::Close),
  ))
  .width(Fill)
  .height(Fill)
  .padding(24)
  .center_x(Fill)
  .center_y(Fill)
  .style(move |_| container::Style::default().background(palette.colors.surface.scale_alpha(0.6)));
  // The account layer blurs the complete scene, including Settings, once.
  if crate::app::accounts::blocking_modal(&state.accounts) {
    dialog.boxed()
  } else {
    modal(TOKENS.modal.backdrop_blur_sigma, dialog).boxed()
  }
}

fn sidebar_footer(state: &State, compact: bool) -> Element<'_, Message> {
  let account = account::sidebar_popover(state);
  let tools = footer_toolbar(state, compact);
  let main = if compact {
    column![account, tools]
      .spacing(TOKENS.spacing.s1)
      .width(Fill)
      .boxed()
  } else {
    row![account, tools]
      .spacing(TOKENS.spacing.s1)
      .align_y(Alignment::Center)
      .width(Fill)
      .boxed()
  };
  let mut content = column![main].spacing(TOKENS.spacing.s2).width(Fill);
  if !crate::app::shell::refresh_busy(state) {
    if let Some(failure) = crate::app::shell::refresh_failure(state) {
      let detail = state.kernel.locale.message(failure);
      let feedback: Element<'_, Message> = if compact {
        focus_tooltip(
          control_button(Some(Icon::Refresh), None, ButtonVariant::Text)
            .id("shell.refresh-retry")
            .style(sidebar::footer_retry)
            .icon_size(IconSize::Sm)
            .padding(0)
            .min_height(40.0)
            .width(Fill)
            .content_centered(true)
            .on_press(Message::Shell(ShellMessage::RefreshCurrent)),
          format!("{} · {detail}", state.t("common-retry")),
          TooltipOptions::default(),
        )
      } else {
        container(
          row![
            text(state.t("shell-refresh-failed"))
              .size(12)
              .line_height(iced::Pixels(16.0))
              .color(state.palette().colors.error)
              .width(Fill),
            focus_tooltip(
              control_button(None, Some(state.t("common-retry")), ButtonVariant::Tonal)
                .id("shell.refresh-retry")
                .style(sidebar::footer_retry)
                .label_size(12.0)
                .padding(TOKENS.spacing.s2)
                .width(Length::Fixed(56.0))
                .min_height(40.0)
                .content_centered(true)
                .on_press(Message::Shell(ShellMessage::RefreshCurrent)),
              detail,
              TooltipOptions::default(),
            ),
          ]
          .spacing(TOKENS.spacing.s2)
          .align_y(Alignment::Center),
        )
        .padding([0.0, TOKENS.spacing.s2])
        .boxed()
      };
      content = content.push(feedback);
    }
  }
  container(content).id("shell.footer").boxed()
}

fn footer_toolbar(state: &State, compact: bool) -> Element<'_, Message> {
  let settings = focus_tooltip(
    control_button(Some(Icon::Settings), None, ButtonVariant::Text)
      .icon_size(IconSize::Sm)
      .content_centered(true)
      .style(sidebar::footer_action)
      .id(SETTINGS_TRIGGER_ID)
      .padding(0)
      .min_height(40.0)
      .width(Fill)
      .on_press(Message::Settings(SettingsMessage::Open)),
    state.t("common-settings"),
    TooltipOptions::default(),
  );
  let refreshing = crate::app::shell::refresh_busy(state);
  let refresh = focus_tooltip(
    control_button(Some(Icon::Refresh), None, ButtonVariant::Text)
      .id("shell.refresh")
      .style(sidebar::footer_action)
      .icon_size(IconSize::Sm)
      .padding(0)
      .min_height(40.0)
      .width(Fill)
      .content_centered(true)
      .on_press_maybe((!refreshing).then_some(Message::Shell(ShellMessage::RefreshCurrent))),
    if refreshing {
      state.t("shell-refreshing")
    } else {
      state.t("common-refresh")
    },
    TooltipOptions::default(),
  );
  let control = focus_tooltip(
    control_button(Some(Icon::ControlMode), None, ButtonVariant::Text)
      .id("shell.control-mode")
      .style(sidebar::footer_action)
      .icon_size(IconSize::Sm)
      .padding(0)
      .min_height(40.0)
      .width(Fill)
      .content_centered(true)
      .on_press(Message::Settings(SettingsMessage::AppModeSelected(
        AppMode::ControlOnly,
      ))),
    state.t("shell-control-mode"),
    TooltipOptions::default(),
  );
  let tools = if compact {
    column![settings, refresh, control]
      .spacing(TOKENS.spacing.s1)
      .align_x(Alignment::Center)
      .width(Fill)
      .boxed()
  } else {
    row![settings, refresh, control]
      .spacing(TOKENS.spacing.s1)
      .align_y(Alignment::Center)
      .width(Fill)
      .boxed()
  };
  container(tools)
    .width(if compact {
      Fill
    } else {
      Length::Fill.min(144.0)
    })
    .padding(iced::Padding {
      left: if compact { 0.0 } else { TOKENS.spacing.s2 },
      right: if compact { 0.0 } else { TOKENS.spacing.s2 },
      ..iced::Padding::ZERO
    })
    .boxed()
}

fn destination_button<'a>(
  icon: Icon,
  label: impl Into<Cow<'a, str>>,
  destination: Destination,
  active: bool,
) -> Element<'a, Message> {
  let label = label.into();
  let tooltip_label = label.clone();
  let is_library = matches!(&destination, Destination::Library { .. });
  let variant = if active {
    ButtonVariant::Secondary
  } else {
    ButtonVariant::Text
  };
  let btn = control_button_content(
    move |state| {
      let status = match state {
        IconControlState::Rest => button::Status::Active,
        IconControlState::Hovered => button::Status::Hovered,
        IconControlState::Disabled => button::Status::Disabled,
      };
      row![
        icon_for_control_state(icon, IconSize::Md, variant, state),
        container(
          ellipsis_text(label.clone())
            .size(14)
            .font(if active { HEADING_FONT } else { BODY_FONT })
            .style(move |theme| text::Style {
              color: Some(jellypilot_ui::widgets::button::style(theme, variant, status).text_color),
              ..text::Style::default()
            })
        )
        .width(Fill),
      ]
      .spacing(TOKENS.spacing.s2_5)
      .align_y(Alignment::Center)
      .width(Fill)
      .boxed()
    },
    variant,
  )
  .style(if is_library {
    sidebar::library
  } else {
    sidebar::personal
  })
  .min_height(38.0)
  .padding([9, 12])
  .width(Fill)
  .on_press(Message::Home(HomeMessage::Navigate(destination)));

  focus_tooltip(btn, tooltip_label, TooltipOptions::default())
}
fn shortcut_skeleton<'a>(skeleton_phase: f32, reduced_motion: bool) -> Element<'a, Message> {
  skeleton_block(Length::Fill, 38.0, skeleton_phase, reduced_motion).boxed()
}

fn compact_destination_button<'a>(
  icon: Icon,
  label: impl Into<String>,
  destination: Destination,
  active: bool,
) -> Element<'a, Message> {
  let is_library = matches!(&destination, Destination::Library { .. });
  let variant = if active {
    ButtonVariant::Secondary
  } else {
    ButtonVariant::Text
  };
  let btn = control_button(Some(icon), None, variant)
    .style(if is_library {
      sidebar::library
    } else {
      sidebar::personal
    })
    .min_height(38.0)
    .padding([7, 0])
    .width(Fill)
    .content_centered(true)
    .on_press(Message::Home(HomeMessage::Navigate(destination)));

  focus_tooltip(btn, label, TooltipOptions::default())
}
