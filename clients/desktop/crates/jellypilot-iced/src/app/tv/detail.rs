//! TV detail projection and remote traversal over the shared detail reducer.

use iced::Task;
use jellypilot_core::detail::DetailContent;
use jellypilot_core::home_hero::has_resume_position;
use jellypilot_core::tv_navigation::Input;
use jellypilot_core::LoadState;
use jellypilot_media_server::VideoSeasonEpisodesPage;

use super::{navigation, AppMessage, Focus, Message, State};
use crate::app::message::DetailMessage;
use crate::app::state::Destination;
use crate::i18n::UiText;

pub(super) fn episodes(state: &State) -> Option<&LoadState<VideoSeasonEpisodesPage, UiText>> {
  let data = &state.full.as_ref()?.detail.data;
  match &data.content {
    LoadState::Ready(DetailContent::Show(_)) => Some(&data.season_episodes),
    LoadState::Ready(DetailContent::Item(item))
      if item.item_type.eq_ignore_ascii_case("episode") =>
    {
      Some(&data.season_neighbors)
    }
    _ => None,
  }
}

pub(super) fn append(state: &State) -> Option<&LoadState<(), UiText>> {
  let data = &state.full.as_ref()?.detail.data;
  match &data.content {
    LoadState::Ready(DetailContent::Show(_)) => Some(&data.season_append),
    LoadState::Ready(DetailContent::Item(item))
      if item.item_type.eq_ignore_ascii_case("episode") =>
    {
      Some(&data.neighbors_append)
    }
    _ => None,
  }
}

pub(super) fn has_more(state: &State) -> bool {
  matches!(episodes(state), Some(LoadState::Ready(page)) if page.has_more)
}

pub(super) fn retry_episodes(state: &State) -> bool {
  matches!(episodes(state), Some(LoadState::Failed(_)))
}

pub(super) fn episode_message(state: &State, more: bool) -> DetailMessage {
  let is_show = state.full.as_ref().is_some_and(|full| {
    matches!(
      full.detail.data.content,
      LoadState::Ready(DetailContent::Show(_))
    )
  });
  match (is_show, more) {
    (true, true) => DetailMessage::LoadMoreSeason,
    (true, false) => DetailMessage::RetrySeason,
    (false, true) => DetailMessage::LoadMoreNeighbors,
    (false, false) => DetailMessage::RetryNeighbors,
  }
}

pub(super) fn overview(state: &State) -> Option<&str> {
  let content = &state.full.as_ref()?.detail.data.content;
  let copy = match content {
    LoadState::Ready(DetailContent::Item(item)) => item.overview.as_deref(),
    LoadState::Ready(DetailContent::Show(show)) => show.overview.as_deref(),
    _ => None,
  };
  copy.filter(|value| !value.trim().is_empty())
}

pub(super) fn overview_expanded(state: &State) -> bool {
  state
    .full
    .as_ref()
    .is_some_and(|full| full.detail.data.overview_expanded)
}

fn actions(state: &State) -> Vec<Focus> {
  match state.full.as_ref().map(|full| &full.detail.data.content) {
    Some(LoadState::Ready(DetailContent::Item(item)))
      if item.item_type.eq_ignore_ascii_case("BoxSet") =>
    {
      return Vec::new();
    }
    Some(LoadState::Ready(_)) => {}
    _ => return Vec::new(),
  }
  navigation::detail_playable(state)
    .map(|_| Focus::DetailPlay)
    .into_iter()
    .chain([
      Focus::DetailWatchlist,
      Focus::DetailFavorite,
      Focus::DetailMenu,
    ])
    .collect()
}

pub(super) fn first_action(state: &State) -> Focus {
  actions(state).first().copied().unwrap_or_else(|| {
    if state
      .full
      .as_ref()
      .is_some_and(|full| matches!(full.detail.data.content, LoadState::Failed(_)))
    {
      Focus::Retry
    } else {
      Focus::DetailBack
    }
  })
}

pub(super) fn after_overview(state: &State) -> Focus {
  actions(state)
    .first()
    .copied()
    .or_else(|| below_actions(state))
    .unwrap_or(Focus::DetailOverview)
}

fn selected_season(state: &State) -> Option<Focus> {
  let selected = state
    .full
    .as_ref()?
    .detail
    .data
    .selected_season_id
    .as_deref();
  let seasons = navigation::seasons(state);
  (!seasons.is_empty()).then(|| {
    Focus::Season(
      seasons
        .iter()
        .position(|season| Some(season.id.as_str()) == selected)
        .unwrap_or(0),
    )
  })
}

fn episode_entry(state: &State) -> Option<Focus> {
  if !navigation::episodes(state).is_empty() {
    Some(Focus::Episode(0))
  } else if has_more(state) {
    Some(Focus::DetailEpisodesMore)
  } else if retry_episodes(state) {
    Some(Focus::DetailEpisodesRetry)
  } else {
    None
  }
}

fn below_actions(state: &State) -> Option<Focus> {
  selected_season(state).or_else(|| episode_entry(state))
}

pub(super) fn normalize(state: &State, focus: Focus) -> Focus {
  match focus {
    Focus::DetailPlay | Focus::DetailWatchlist | Focus::DetailFavorite | Focus::DetailMenu
      if !actions(state).contains(&focus) =>
    {
      first_action(state)
    }
    Focus::DetailOverview if overview(state).is_none() => first_action(state),
    Focus::Season(index) => selected_season(state).map_or_else(
      || first_action(state),
      |_| Focus::Season(index.min(navigation::seasons(state).len() - 1)),
    ),
    Focus::Episode(index) => {
      let items = navigation::episodes(state);
      if items.is_empty() {
        below_actions(state).unwrap_or_else(|| first_action(state))
      } else {
        let index = state
          .tv
          .focused_item
          .as_ref()
          .and_then(|id| items.iter().position(|item| &item.id == id))
          .unwrap_or(index.min(items.len() - 1));
        Focus::Episode(index)
      }
    }
    Focus::DetailEpisodesMore if !has_more(state) => navigation::episodes(state)
      .len()
      .checked_sub(1)
      .map(Focus::Episode)
      .or_else(|| below_actions(state))
      .unwrap_or_else(|| first_action(state)),
    Focus::DetailEpisodesRetry if !retry_episodes(state) => {
      below_actions(state).unwrap_or_else(|| first_action(state))
    }
    Focus::Retry
      if !state
        .full
        .as_ref()
        .is_some_and(|full| matches!(full.detail.data.content, LoadState::Failed(_))) =>
    {
      first_action(state)
    }
    other => other,
  }
}

pub(super) fn navigate(state: &State, input: Input) -> Focus {
  let focus = state.tv.focus;
  let actions = actions(state);
  if let Some(index) = actions.iter().position(|action| action == &focus) {
    return match input {
      Input::Left => index
        .checked_sub(1)
        .map_or(Focus::DetailBack, |index| actions[index]),
      Input::Right => actions.get(index + 1).copied().unwrap_or(focus),
      Input::Up => {
        if overview(state).is_some() {
          Focus::DetailOverview
        } else {
          Focus::DetailBack
        }
      }
      Input::Down => below_actions(state).unwrap_or(focus),
      _ => focus,
    };
  }
  match (focus, input) {
    (Focus::DetailBack, Input::Down | Input::Right) => {
      if actions.is_empty() && overview(state).is_some() {
        Focus::DetailOverview
      } else {
        first_action(state)
      }
    }
    (Focus::DetailOverview, Input::Down | Input::Right) => after_overview(state),
    (Focus::DetailOverview, Input::Up | Input::Left) => Focus::DetailBack,
    (Focus::Season(index), Input::Left) => Focus::Season(index.saturating_sub(1)),
    (Focus::Season(index), Input::Right) => {
      Focus::Season((index + 1).min(navigation::seasons(state).len().saturating_sub(1)))
    }
    (Focus::Season(_), Input::Up) => first_action(state),
    (Focus::Season(_), Input::Down) => episode_entry(state).unwrap_or(focus),
    (Focus::Episode(index), Input::Left) => Focus::Episode(index.saturating_sub(1)),
    (Focus::Episode(index), Input::Right) => {
      if index + 1 < navigation::episodes(state).len() {
        Focus::Episode(index + 1)
      } else if has_more(state) {
        Focus::DetailEpisodesMore
      } else {
        focus
      }
    }
    (Focus::Episode(_), Input::Down) if has_more(state) => Focus::DetailEpisodesMore,
    (Focus::DetailEpisodesMore, Input::Left | Input::Up) => navigation::episodes(state)
      .len()
      .checked_sub(1)
      .map(Focus::Episode)
      .or_else(|| selected_season(state))
      .unwrap_or_else(|| first_action(state)),
    (Focus::Episode(_) | Focus::DetailEpisodesRetry, Input::Up) => {
      selected_season(state).unwrap_or_else(|| first_action(state))
    }
    (Focus::Retry, Input::Up | Input::Left) => Focus::DetailBack,
    _ => focus,
  }
}

pub(super) fn reconcile_page(state: &mut State) -> bool {
  let Destination::Detail(id) = &state.shell.destination else {
    state.tv.detail_page = None;
    state.tv.detail_overview_expanded = false;
    return false;
  };
  let season = state
    .full
    .as_ref()
    .and_then(|full| full.detail.data.selected_season_id.clone());
  let count = navigation::episodes(state).len();
  if let Some((old_id, old_season, previous_count)) = &state.tv.detail_page {
    if id == old_id
      && &season == old_season
      && count > *previous_count
      && state.tv.focus == Focus::DetailEpisodesMore
    {
      state.tv.focus = Focus::Episode(*previous_count);
      state.tv.focused_item = None;
    }
  }
  state.tv.detail_page = Some((id.clone(), season, count));
  let expanded = overview_expanded(state);
  let changed = state.tv.detail_overview_expanded != expanded;
  state.tv.detail_overview_expanded = expanded;
  changed
}

pub(super) fn play_label(state: &State) -> String {
  let episode_label = |season: Option<i32>, episode: Option<i32>| match (season, episode) {
    (Some(season), Some(episode)) => format!("S{season:02}E{episode:02}"),
    _ => state.t("detail-episode"),
  };
  match state.full.as_ref().map(|full| &full.detail.data.content) {
    Some(LoadState::Ready(DetailContent::Show(show))) => show.next_episode.as_ref().map_or_else(
      || state.t("detail-play"),
      |episode| {
        state.format(
          if has_resume_position(episode) {
            "detail-continue-episode"
          } else {
            "detail-play-episode"
          },
          &[(
            "episode",
            episode_label(episode.season_number, episode.episode_number).into(),
          )],
        )
      },
    ),
    Some(LoadState::Ready(DetailContent::Item(item)))
      if item.item_type.eq_ignore_ascii_case("episode") =>
    {
      state.format(
        if item.can_resume {
          "detail-continue-episode"
        } else {
          "detail-play-episode"
        },
        &[(
          "episode",
          episode_label(item.season_number, item.episode_number).into(),
        )],
      )
    }
    Some(LoadState::Ready(DetailContent::Item(item))) if item.can_resume => {
      state.t("detail-resume")
    }
    _ => state.t("detail-play"),
  }
}

/// Uses the rendered paragraph bounds, so long translations remain readable by remote.
/// Confirm still collapses; Left/Right leaves reading immediately.
pub(super) fn read_overview(state: &State, direction: Input) -> Task<AppMessage> {
  use iced::advanced::widget;
  struct Read {
    destination: Destination,
    session: jellypilot_core::request_gate::SessionToken,
    direction: Input,
    overview: Option<iced::Rectangle>,
    trigger: Option<iced::Rectangle>,
    viewport: Option<(iced::Rectangle, iced::Rectangle)>,
    offset: f32,
  }
  impl widget::Operation<AppMessage> for Read {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation<AppMessage>)) {
      visit(self);
    }
    fn container(
      &mut self,
      id: Option<&widget::Id>,
      bounds: iced::Rectangle,
      _viewport: &iced::Rectangle,
    ) {
      if id == Some(&widget::Id::new("tv-detail-overview")) {
        self.overview = Some(bounds);
      }
      if id == Some(&navigation::focus_id(Focus::DetailOverview)) {
        self.trigger = Some(bounds);
      }
    }
    fn scrollable(
      &mut self,
      id: Option<&widget::Id>,
      bounds: iced::Rectangle,
      content: iced::Size,
      _translation: iced::Vector,
      _state: &mut dyn widget::operation::Scrollable,
    ) {
      let content = iced::Rectangle::new(bounds.position(), content);
      if id == Some(&navigation::scroll_id()) {
        self.viewport = Some((bounds, content));
      }
    }
    fn finish(&self) -> widget::operation::Outcome<AppMessage> {
      let (Some(overview), Some((viewport, content))) = (self.overview, self.viewport) else {
        return widget::operation::Outcome::None;
      };
      let start = (self.trigger.map_or(overview.y, |trigger| trigger.y) - content.y).max(0.0);
      let end = (overview.y + overview.height - content.y - viewport.height).max(start);
      let offset = match self.direction {
        Input::Down if self.offset + 1.0 < end => {
          Some((self.offset + viewport.height * 0.7).min(end))
        }
        Input::Up if self.offset > start + 1.0 => {
          Some((self.offset - viewport.height * 0.7).max(start))
        }
        _ => None,
      };
      widget::operation::Outcome::Some(AppMessage::Tv(Message::OverviewMoved {
        destination: self.destination.clone(),
        session: self.session,
        direction: self.direction,
        offset,
      }))
    }
  }
  widget::operate(Read {
    destination: state.shell.destination.clone(),
    session: state.kernel.request_gate.current_session(),
    direction,
    overview: None,
    trigger: None,
    viewport: None,
    offset: state.tv.offset,
  })
}
