use crate::i18n::{Localizer, UiText};
use iced::widget::Widget as _;
use iced::widget::{
  column, container, hover, responsive, row, scrollable, space, text, Column, Row, Stack,
};
use iced::{Alignment, ContentFit, Element, Fill, Length, Pixels};
use jellypilot_ui::fonts::{DISPLAY_FONT, HEADING_FONT};
use jellypilot_ui::icons::{icon_with_color, Icon, IconSize};
use jellypilot_ui::overlay::{focus_tooltip, TooltipOptions};
use jellypilot_ui::tokens::{ThemePalette, TOKENS};
use jellypilot_ui::variants::ButtonVariant;
use jellypilot_ui::widgets::artwork_progress::ArtworkProgress;
use jellypilot_ui::widgets::control_button::{control_button, control_button_content};
use jellypilot_ui::widgets::ellipsis_text::ellipsis_text;
use jellypilot_ui::widgets::skeleton::skeleton_panel;
use jellypilot_ui::{full_radius, rounded_image};

use super::image_observer::{observe_image, ImageAxis};
use crate::app::artwork::{ArtworkSurface, ImageStatus};
use crate::app::collections::CollectionMessage;
use crate::app::item_actions;
use crate::app::list_playback::{self, Target};
use crate::app::message::{HomeMessage, Message};
use crate::app::personal_lists::{
  artwork_key, artwork_spec, ItemAvailability, Kind, ListEntry, ListPage, PersonalListsMessage,
  Route, PAGE_SIZE,
};
use crate::app::state::{Destination, State};
use jellypilot_core::cards::{episode_card_code, is_episode_item};

const LANDSCAPE_WIDTH: f32 = 272.0;
const POSTER_WIDTH: f32 = 174.66667;
const COPY_HEIGHT: f32 = 74.0;

pub fn view(state: &State) -> Element<'_, Message> {
  responsive(move |bounds| {
    let width = (bounds.width - TOKENS.spacing.s9 * 2.0).max(1.0);
    match state.shell.destination {
      Destination::PersonalLists(Route::Favorites) => list_page(state, Kind::Favorites, width),
      Destination::PersonalLists(Route::Watchlist) => list_page(state, Kind::Watchlist, width),
      Destination::PersonalLists(Route::History) => list_page(state, Kind::History, width),
      _ => overview(state, width),
    }
  })
  .boxed()
}

fn overview(state: &State, width: f32) -> Element<'_, Message> {
  let lists = &state.full.as_ref().expect("FullUi required").personal_lists;
  let content = column![
    page_heading(state.palette(), state.t("lists-title"), String::new()),
    space().height(TOKENS.spacing.s7),
    overview_section(state, Kind::Watchlist, &lists.watchlist, width),
    space().height(TOKENS.spacing.s7),
    overview_section(state, Kind::Favorites, &lists.favorites, width),
    space().height(TOKENS.spacing.s7),
    overview_section(state, Kind::History, &lists.history, width),
  ]
  .padding(iced::Padding {
    top: 76.0,
    right: TOKENS.spacing.s9,
    bottom: TOKENS.spacing.s10,
    left: TOKENS.spacing.s9,
  })
  .width(Fill);
  scrollable(content)
    .smooth_scroll(false)
    .id(iced::widget::Id::new("personal-lists-overview"))
    .width(Fill)
    .height(Fill)
    .style(jellypilot_ui::theme::scrollable)
    .boxed()
}

fn count_label(kind: Kind, page: &ListPage) -> String {
  if kind == Kind::History {
    page
      .known_total
      .map_or_else(String::new, |total| total.to_string())
  } else if page.total == 0 && (page.loading || page.error.is_some()) {
    "—".to_owned()
  } else {
    page.total.to_string()
  }
}

fn overview_section<'a>(
  state: &'a State,
  kind: Kind,
  page: &'a ListPage,
  width: f32,
) -> Element<'a, Message> {
  let view_all = control_button(
    Some(Icon::ChevronRight),
    Some(state.t("lists-view-all")),
    ButtonVariant::Text,
  )
  .trailing_icon(true)
  .icon_size(IconSize::Xs)
  .label_size(12.0)
  .spacing(TOKENS.spacing.s1)
  .padding([6, 10])
  .id(iced::widget::Id::from(format!(
    "personal-view-all-{kind:?}"
  )))
  .on_press(Message::Home(HomeMessage::Navigate(
    Destination::PersonalLists(route_for(kind)),
  )));
  column![
    row![
      text(title_for(state.kernel.locale, kind))
        .font(HEADING_FONT)
        .size(20)
        .line_height(Pixels(28.0))
        .color(state.palette().text.heading),
      text(count_label(kind, page))
        .size(12)
        .line_height(Pixels(16.0))
        .color(state.palette().text.metadata),
      space::horizontal(),
      view_all,
    ]
    .spacing(TOKENS.spacing.s2_5)
    .align_y(Alignment::Center),
    list_body(state, kind, page, width, true),
  ]
  .spacing(14)
  .width(Fill)
  .boxed()
}

fn list_page(state: &State, kind: Kind, width: f32) -> Element<'_, Message> {
  let page = page_for(state, kind);
  let back = control_button(
    Some(Icon::ChevronLeft),
    Some(state.t("lists-title")),
    ButtonVariant::Text,
  )
  .icon_size(IconSize::Sm)
  .label_size(12.0)
  .min_height(40.0)
  .padding([6, 10])
  .id(iced::widget::Id::from(format!("personal-back-{kind:?}")))
  .on_press(Message::Home(HomeMessage::Navigate(
    Destination::PersonalLists(Route::Overview),
  )));
  let content = column![
    back,
    page_heading(
      state.palette(),
      title_for(state.kernel.locale, kind),
      if kind == Kind::History && page.known_total.is_none() {
        String::new()
      } else {
        state.format(
          "lists-item-count",
          &[("count", count_label(kind, page).into())],
        )
      },
    ),
    list_body(state, kind, page, width, false),
    pagination(state.kernel.locale, kind, page),
  ]
  .spacing(14)
  .padding(iced::Padding {
    top: 76.0,
    right: TOKENS.spacing.s9,
    bottom: TOKENS.spacing.s10,
    left: TOKENS.spacing.s9,
  })
  .width(Fill);
  scrollable(content)
    .smooth_scroll(false)
    .id(iced::widget::Id::from(format!(
      "personal-list-{kind:?}-{}",
      page.offset
    )))
    .width(Fill)
    .height(Fill)
    .style(jellypilot_ui::theme::scrollable)
    .boxed()
}

fn page_heading(
  palette: &'static ThemePalette,
  title: impl Into<String>,
  subtitle: impl Into<String>,
) -> Element<'static, Message> {
  let title: String = title.into();
  let mut heading = column![text(title)
    .font(DISPLAY_FONT)
    .size(36)
    .line_height(Pixels(40.0))
    .color(palette.text.heading)];
  let subtitle: String = subtitle.into();
  if !subtitle.is_empty() {
    heading = heading.push(
      (text(subtitle)
        .size(12)
        .line_height(Pixels(16.0))
        .color(palette.text.metadata))
      .boxed(),
    );
  }
  heading.spacing(TOKENS.spacing.s2).boxed()
}

fn frame_size(kind: Kind, width: f32, shelf: bool) -> (usize, f32, f32) {
  let (reference_columns, preferred) = match kind {
    Kind::Favorites => (6, POSTER_WIDTH),
    Kind::Watchlist | Kind::History => (4, LANDSCAPE_WIDTH),
  };
  let gap = TOKENS.spacing.s5;
  let columns = if shelf {
    reference_columns
  } else {
    ((width + gap) / (preferred + gap)).floor().max(1.0) as usize
  };
  let card_width = ((width - gap * (columns - 1) as f32) / columns as f32).max(if shelf {
    preferred
  } else {
    1.0
  });
  let height = match kind {
    Kind::Favorites => card_width * 1.5,
    Kind::Watchlist | Kind::History => card_width * 9.0 / 16.0,
  };
  (columns, card_width, height)
}

fn list_body<'a>(
  state: &'a State,
  kind: Kind,
  page: &'a ListPage,
  width: f32,
  shelf: bool,
) -> Element<'a, Message> {
  let (columns, card_width, art_height) = frame_size(kind, width, shelf);
  let mut body = Column::<Element<'_, Message>>::new()
    .spacing(TOKENS.spacing.s4)
    .width(Fill);
  if page.loading && !page.entries.is_empty() {
    body = body.push(
      (text(state.t("common-loading"))
        .size(12)
        .color(state.palette().text.metadata))
      .boxed(),
    );
  }
  if let Some(error) = &page.error {
    body = body.push((failure_surface(state.palette(), state.kernel.locale, kind, error)).boxed());
  }
  if page.entries.is_empty() && !page.loading {
    if page.error.is_none() {
      body = body.push((empty_surface(state.palette(), state.kernel.locale, kind)).boxed());
    }
    return body.boxed();
  }
  let mut grid = Column::<Element<'_, Message>>::new()
    .spacing(TOKENS.spacing.s8)
    .width(Fill);
  let rows = if shelf {
    1
  } else {
    page.entries.len().max(columns).div_ceil(columns)
  };
  for row_index in 0..rows {
    let mut cards = Row::<Element<'_, Message>>::new().spacing(TOKENS.spacing.s5);
    if page.entries.is_empty() {
      for _ in 0..columns {
        cards = cards.push((skeleton_card(state, card_width, art_height)).boxed());
      }
    } else {
      for entry in page.entries.iter().skip(row_index * columns).take(columns) {
        cards = cards.push((list_card(state, kind, entry, card_width, art_height, shelf)).boxed());
      }
    }
    if shelf {
      return body
        .push(
          (scrollable(cards)
            .smooth_scroll(false)
            .id(iced::widget::Id::from(format!("personal-shelf-{kind:?}")))
            .direction(scrollable::Direction::Horizontal(
              scrollable::Scrollbar::new(),
            ))
            .width(Fill)
            // The floating scrollbar needs its own gutter below both text lines.
            .height(art_height + COPY_HEIGHT + TOKENS.spacing.s4)
            .style(jellypilot_ui::theme::scrollable))
          .boxed(),
        )
        .boxed();
    }
    grid = grid.push((cards).boxed());
  }
  body.push((grid).boxed()).boxed()
}

fn list_card<'a>(
  state: &'a State,
  kind: Kind,
  entry: &'a ListEntry,
  width: f32,
  art_height: f32,
  shelf: bool,
) -> Element<'a, Message> {
  let progress = entry
    .item
    .as_ref()
    .and_then(|item| super::browse::resolved_progress(state, item))
    .map(f64::from)
    .map(|value| {
      (
        value,
        jellypilot_ui::widgets::library::artwork_progress_style(
          &state.native_theme(),
          kind == Kind::Favorites,
        ),
      )
    });
  let artwork = control_button_content(
    move |_| {
      let mut art = Stack::<Element<'_, Message>>::new()
        .push((list_artwork(state, kind, entry, art_height)).boxed());
      if let Some((progress, style)) = progress {
        let handle = state
          .full
          .as_ref()
          .expect("FullUi required")
          .personal_lists
          .artwork
          .get(&artwork_key(kind, &entry.id))
          .and_then(|cell| cell.handle())
          .cloned();
        art = art.push(
          (container(ArtworkProgress::new(
            progress,
            art_height,
            4.0,
            full_radius(TOKENS.radii.xl),
            handle,
            style,
          ))
          .width(Fill)
          .height(Fill)
          .align_y(Alignment::End))
          .boxed(),
        );
      }
      art
        .push(
          (container(space().width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .style(|theme| jellypilot_ui::widgets::library::artwork_outline(theme, false)))
          .boxed(),
        )
        .boxed()
    },
    ButtonVariant::Text,
  )
  .padding(0)
  .width(Length::Fixed(width))
  .min_height(art_height)
  .overlay_border()
  .style(jellypilot_ui::widgets::button::media_artwork)
  .id(iced::widget::Id::from(format!(
    "personal-open-{}",
    artwork_key(kind, &entry.id)
  )))
  .on_press_maybe(
    entry
      .item
      .as_ref()
      .map(|item| Message::OpenDetail(Box::new(item.clone()))),
  );
  let mut layers = Stack::<Element<'_, Message>>::new()
    .width(width)
    .height(art_height)
    .push((artwork).boxed());
  if kind == Kind::Favorites {
    if let Some(rating) = entry
      .item
      .as_ref()
      .and_then(|item| item.community_rating)
      .filter(|rating| rating.is_finite() && (0.0..=10.0).contains(rating))
    {
      layers = layers.push(
        (container(
          container(
            row![
              text("★").size(12).line_height(Pixels(14.0)).color(
                jellypilot_ui::tokens::DARK_PALETTE
                  .colors
                  .onWarningContainer
              ),
              text(format!("{rating:.1}"))
                .font(HEADING_FONT)
                .size(12)
                .line_height(Pixels(14.0)),
            ]
            .spacing(TOKENS.spacing.s1),
          )
          .padding([4, 8])
          .style(jellypilot_ui::widgets::library::rating),
        )
        .padding(TOKENS.spacing.s2)
        .width(Fill)
        .height(Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::End))
        .boxed(),
      );
    }
  }
  let mut actions = Stack::<Element<'_, Message>>::new()
    .width(width)
    .height(art_height);
  if let Some(item) = entry.item.as_ref() {
    actions = actions.push(
      (container(super::browse::play_button(
        state,
        item,
        true,
        format!("personal-play-{}", artwork_key(kind, &entry.id)),
      ))
      .center_x(Fill)
      .center_y(Fill))
      .boxed(),
    );
  }
  if let Some(action) = card_action(state, kind, entry) {
    actions = actions.push(
      (container(action)
        .padding(TOKENS.spacing.s2)
        .width(Fill)
        .height(Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Start))
      .boxed(),
    );
  }
  let mut artwork: Element<'a, Message> = hover(layers, actions).boxed();
  if let Some(spec) = artwork_spec(kind, entry) {
    artwork = observe_image(
      artwork,
      ArtworkSurface::PersonalLists,
      state
        .full
        .as_ref()
        .expect("FullUi required")
        .personal_lists
        .artwork
        .epoch(),
      spec,
      if shelf {
        ImageAxis::Horizontal
      } else {
        ImageAxis::Vertical
      },
    );
  }
  let copy = control_button_content(move |_| card_copy(state, kind, entry), ButtonVariant::Text)
    .padding(0)
    .width(Fill)
    .min_height(COPY_HEIGHT)
    .style(jellypilot_ui::widgets::button::media_artwork)
    .id(iced::widget::Id::from(format!(
      "personal-title-{}",
      artwork_key(kind, &entry.id)
    )))
    .on_press_maybe(
      entry
        .item
        .as_ref()
        .map(|item| Message::OpenDetail(Box::new(item.clone()))),
    );
  column![
    artwork,
    focus_tooltip(copy, entry.name.clone(), TooltipOptions::default())
  ]
  .width(width)
  .boxed()
}

fn card_copy<'a>(state: &'a State, kind: Kind, entry: &'a ListEntry) -> Element<'a, Message> {
  let item = entry.item.as_ref();
  let episode = item.filter(|item| is_episode_item(item));
  let title = if entry.availability == ItemAvailability::Unavailable {
    state.format(
      "lists-unavailable-item",
      &[("name", entry.name.as_str().into())],
    )
  } else {
    episode
      .and_then(|item| item.series_name.clone())
      .unwrap_or_else(|| entry.name.clone())
  };
  let mut copy = column![ellipsis_text(title)
    .font(HEADING_FONT)
    .size(14)
    .line_height(Pixels(18.0))
    .color(state.palette().text.heading)]
  .spacing(TOKENS.spacing.s1)
  .width(Fill);
  if let Some(episode) = episode {
    let identity = row![
      text(episode_card_code(episode).unwrap_or_default())
        .size(12)
        .line_height(Pixels(16.0))
        .color(state.palette().text.metadata),
      ellipsis_text(&episode.name)
        .size(12)
        .line_height(Pixels(16.0))
        .color(state.palette().text.metadata),
    ]
    .spacing(TOKENS.spacing.s2)
    .width(Fill);
    copy = copy.push((identity).boxed());
  } else {
    copy = copy.push(
      (ellipsis_text(
        item
          .and_then(|item| {
            if item.item_type.eq_ignore_ascii_case("Series") {
              if let Target::Ready(target) = list_playback::target(state, item) {
                return episode_card_code(target);
              }
            }
            None
          })
          .unwrap_or_else(|| entry.subtitle.text(state.kernel.locale)),
      )
      .size(12)
      .line_height(Pixels(16.0))
      .color(state.palette().text.metadata))
      .boxed(),
    );
  }
  let activity = if kind == Kind::History {
    Some(crate::i18n::media::history_timestamp(
      state.kernel.locale,
      item.and_then(|item| item.last_played_date.as_deref()),
    ))
  } else {
    item.and_then(|item| match list_playback::target(state, item) {
      Target::Ready(target) => super::browse::remaining_caption(state, target).or_else(|| {
        (item.item_type.eq_ignore_ascii_case("Series"))
          .then(|| state.t("list-playback-no-progress"))
      }),
      Target::Loading => Some(state.t("common-loading")),
      Target::Failed(_) => Some(state.t("list-playback-failed")),
      Target::NoNextUp => Some(state.t("list-playback-no-target")),
      Target::Unavailable => Some(state.t("list-playback-unavailable")),
    })
  };
  if let Some(activity) = activity {
    copy = copy.push(
      (text(activity)
        .size(12)
        .line_height(Pixels(16.0))
        .color(state.palette().text.metadata))
      .boxed(),
    );
  }
  container(copy)
    .padding(iced::Padding {
      top: TOKENS.spacing.s3,
      ..iced::Padding::ZERO
    })
    .width(Fill)
    .height(COPY_HEIGHT)
    .boxed()
}

fn card_action<'a>(
  state: &'a State,
  kind: Kind,
  entry: &'a ListEntry,
) -> Option<Element<'a, Message>> {
  let (icon, action) = match kind {
    Kind::Favorites => {
      let item = entry.item.as_ref()?;
      (
        Icon::HeartFilled,
        Message::Collections(CollectionMessage::Favorite {
          session: state.kernel.request_gate.current_session(),
          item_id: item.id.clone(),
          favorite: false,
        }),
      )
    }
    Kind::Watchlist => (
      Icon::Trash,
      Message::ItemActions(item_actions::Message::WatchlistRemove(entry.id.clone())),
    ),
    Kind::History => (
      Icon::Trash,
      Message::Undo(crate::app::undo::Message::RemoveHistory(Box::new(
        entry.item.as_ref()?.clone(),
      ))),
    ),
  };
  let busy = item_actions::busy(&state.kernel, &entry.id)
    || (kind == Kind::History && crate::app::undo::history_busy(&state.kernel, &entry.id));
  let disabled = busy || crate::app::accounts::content_mutations_blocked(&state.kernel);
  let control = control_button(Some(icon), None, ButtonVariant::Tonal)
    .icon_size(IconSize::Sm)
    .padding(12)
    .width(Length::Fixed(40.0))
    .min_height(40.0)
    .id(iced::widget::Id::from(format!(
      "personal-remove-{}",
      artwork_key(kind, &entry.id)
    )))
    .on_press_maybe((!disabled).then_some(action));
  Some(focus_tooltip(
    control,
    if busy {
      state.t("lists-removing")
    } else {
      state.t("lists-remove")
    },
    TooltipOptions::default(),
  ))
}

fn list_artwork<'a>(
  state: &'a State,
  kind: Kind,
  entry: &'a ListEntry,
  height: f32,
) -> Element<'a, Message> {
  let cell = state
    .full
    .as_ref()
    .expect("FullUi required")
    .personal_lists
    .artwork
    .get(&artwork_key(kind, &entry.id));
  if let Some(cell) = cell {
    if cell.state == ImageStatus::Ready {
      if let Some(handle) = cell.handle() {
        return rounded_image(handle.clone(), full_radius(TOKENS.radii.xl))
          .content_fit(ContentFit::Cover)
          .width(Fill)
          .height(height)
          .boxed();
      }
    }
    if cell.state == ImageStatus::Loading {
      return skeleton_panel(
        Fill,
        height,
        state.palette().colors.surfaceContainerLowest,
        full_radius(TOKENS.radii.xl),
        state.shell.skeleton_phase,
        state.kernel.settings.snapshot().reduced_motion(),
      )
      .boxed();
    }
  }
  let unavailable = entry.availability == ItemAvailability::Unavailable;
  container(icon_with_color(
    if unavailable {
      Icon::Warning
    } else {
      Icon::Movie
    },
    IconSize::Custom(36.0),
    if unavailable {
      state.palette().colors.warning
    } else {
      state.palette().text.metadata
    },
  ))
  .width(Fill)
  .height(height)
  .center_x(Fill)
  .center_y(Fill)
  .style(jellypilot_ui::widgets::library::poster_placeholder)
  .boxed()
}

fn skeleton_card(state: &State, width: f32, height: f32) -> Element<'_, Message> {
  let base = state.palette().colors.surfaceContainerLowest;
  let phase = state.shell.skeleton_phase;
  let reduced_motion = state.kernel.settings.snapshot().reduced_motion();
  column![
    skeleton_panel(
      width,
      height,
      base,
      full_radius(TOKENS.radii.xl),
      phase,
      reduced_motion
    ),
    column![
      skeleton_panel(
        width,
        18.0,
        base,
        full_radius(TOKENS.radii.sm),
        phase,
        reduced_motion
      ),
      skeleton_panel(
        width * 0.7,
        16.0,
        base,
        full_radius(TOKENS.radii.sm),
        phase,
        reduced_motion
      ),
    ]
    .spacing(TOKENS.spacing.s1)
    .padding(iced::Padding {
      top: TOKENS.spacing.s3,
      ..iced::Padding::ZERO
    })
    .height(COPY_HEIGHT),
  ]
  .width(width)
  .boxed()
}

fn empty_surface<'a>(
  palette: &'static ThemePalette,
  locale: Localizer,
  kind: Kind,
) -> Element<'a, Message> {
  let (label, icon) = match kind {
    Kind::Favorites => ("lists-favorites-empty", Icon::Heart),
    Kind::Watchlist => ("lists-watchlist-empty", Icon::Bookmark),
    Kind::History => ("lists-history-empty", Icon::Playlist),
  };
  container(
    column![
      icon_with_color(icon, IconSize::Xl, palette.text.metadata),
      text(locale.text(label))
        .size(14)
        .color(palette.text.secondary),
    ]
    .spacing(TOKENS.spacing.s2)
    .align_x(Alignment::Center),
  )
  .padding(TOKENS.spacing.s6)
  .width(Fill)
  .center_x(Fill)
  .boxed()
}

fn failure_surface<'a>(
  palette: &'static ThemePalette,
  locale: Localizer,
  kind: Kind,
  error: &'a UiText,
) -> Element<'a, Message> {
  let retry = control_button(
    Some(Icon::Refresh),
    Some(locale.text("lists-retry")),
    ButtonVariant::Tonal,
  )
  .icon_size(IconSize::Sm)
  .label_size(12.0)
  .padding([6, 12])
  .min_height(40.0)
  .on_press(Message::PersonalLists(PersonalListsMessage::Retry(kind)));
  column![
    text(locale.text("lists-load-heading"))
      .font(HEADING_FONT)
      .size(15)
      .color(palette.text.heading),
    text(locale.message(error))
      .size(13)
      .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
      .width(Fill)
      .color(palette.colors.error),
    retry,
  ]
  .spacing(TOKENS.spacing.s2)
  .width(Fill)
  .boxed()
}

fn pagination(locale: Localizer, kind: Kind, page: &ListPage) -> Element<'_, Message> {
  let previous = control_button(
    Some(Icon::ChevronLeft),
    Some(locale.text("lists-previous")),
    ButtonVariant::Tonal,
  )
  .icon_size(IconSize::Sm)
  .label_size(12.0)
  .padding([6, 10])
  .min_height(40.0)
  .on_press_maybe(
    ((if kind == Kind::History {
      !page.previous_offsets.is_empty()
    } else {
      page.offset > 0
    }) && !page.loading)
      .then_some(Message::PersonalLists(PersonalListsMessage::PreviousPage(
        kind,
      ))),
  );
  let next = control_button(
    Some(Icon::ChevronRight),
    Some(locale.text("lists-next")),
    ButtonVariant::Tonal,
  )
  .trailing_icon(true)
  .icon_size(IconSize::Sm)
  .label_size(12.0)
  .padding([6, 10])
  .min_height(40.0)
  .on_press_maybe(
    ((if kind == Kind::History {
      page.next_offset.is_some()
    } else {
      page.offset.saturating_add(PAGE_SIZE) < page.total
    }) && !page.loading)
      .then_some(Message::PersonalLists(PersonalListsMessage::NextPage(kind))),
  );
  row![previous, space::horizontal(), next]
    .align_y(Alignment::Center)
    .width(Fill)
    .boxed()
}

fn route_for(kind: Kind) -> Route {
  match kind {
    Kind::Favorites => Route::Favorites,
    Kind::Watchlist => Route::Watchlist,
    Kind::History => Route::History,
  }
}

fn page_for(state: &State, kind: Kind) -> &ListPage {
  let lists = &state.full.as_ref().expect("FullUi required").personal_lists;
  match kind {
    Kind::Favorites => &lists.favorites,
    Kind::Watchlist => &lists.watchlist,
    Kind::History => &lists.history,
  }
}

fn title_for(locale: Localizer, kind: Kind) -> String {
  locale.text(match kind {
    Kind::Favorites => "lists-favorites",
    Kind::Watchlist => "lists-watchlist",
    Kind::History => "lists-history",
  })
}
