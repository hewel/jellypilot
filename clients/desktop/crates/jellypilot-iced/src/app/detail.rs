//! Detail surface (ADR 0029): item/show detail loading, auxiliary shelves,
//! season episode paging, user-data actions, and the detail artwork pipeline.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::i18n::UiText;
use iced::Task;
use jellypilot_core::detail::{
  append_season_page, apply_user_data_update, detail_episode_key, detail_similar_key,
  detail_user_data, initial_season, load_detail_content, load_season_neighbors, load_similar_items,
  next_season_page_request, season_for_number, selected_season_request, DetailContent,
  SEASON_EPISODE_PAGE_SIZE,
};
use jellypilot_core::request_gate::{DetailAuxKind, DetailToken, RequestGate};
use jellypilot_media_server::artwork::{ArtworkSizeClass, DerivedArtwork};
use jellypilot_media_server::{
  VideoLibraryItem, VideoSeasonEpisodesPage, VideoSeasonEpisodesPageRequest, VideoUserDataAction,
  VideoUserDataUpdate,
};

use super::artwork::{ImageCollection, ImageSpec};
use super::kernel::Kernel;
use super::message::{DetailMessage, Message};
use super::state::{DetailState, TrackMenu, UserDataActionKind};

const DETAIL_FAILURE: &str = "detail-load-error";
const SEASON_FAILURE: &str = "detail-season-error";
const SIMILAR_FAILURE: &str = "detail-similar-error";
pub(crate) const USER_DATA_FAILURE: &str = "detail-user-data-error";

pub(crate) const DETAIL_LOGO_KEY: &str = "detail-logo";
pub(crate) const DETAIL_BACKDROP_KEY: &str = "detail-backdrop";

/// Detail surface slice: the library items opened into Detail, the loaded
/// detail view state, and the artwork cells bound for hero and shelf artwork.
#[derive(Default)]
pub struct Surface {
  pub items: HashMap<String, VideoLibraryItem>,
  pub data: DetailState,
  pub artwork: ImageCollection,
  pub(crate) season_menu_open: bool,
  /// The Media Specifications track list currently open; at most one at a time.
  pub(crate) track_menu_open: Option<TrackMenu>,
  /// Season preselection requested by the navigation that opened the current
  /// detail item: (detail item id, originating season number). Consumed by the
  /// next load; a mismatched or stale request is dropped, never applied.
  pub(crate) pending_season: Option<(String, i32)>,
  /// Item the current detail view presents; set by `start_load`/`restore`.
  view_item_id: Option<String>,
  /// Identity of the current detail view instance, minted from a process-wide
  /// counter so a recreated surface can never collide with a pending write's
  /// recorded origin.
  view_generation: u64,
  refresh_token: Option<DetailToken>,
}

/// Process-wide detail view identity source: pending writes outlive a Detail
/// surface (app-mode switches drop and recreate `FullUi`), so generations must
/// never restart at zero.
static NEXT_VIEW_GENERATION: AtomicU64 = AtomicU64::new(0);

fn next_view_generation() -> u64 {
  NEXT_VIEW_GENERATION
    .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
      value.checked_add(1)
    })
    .expect("detail view identity exhausted")
    + 1
}
/// Updates Detail content and its locally owned images.
pub fn update(
  surface: &mut Surface,
  kernel: &mut Kernel,
  detail_item_id: Option<&str>,
  message: DetailMessage,
) -> Task<Message> {
  match message {
    // Handled entirely by the top-level router: navigation writes the shared
    // destination stack and drives the other surfaces' leave/enter hooks.
    DetailMessage::Back | DetailMessage::OpenSeries => Task::none(),
    DetailMessage::Retry => start_load(surface, kernel, detail_item_id),
    DetailMessage::RetryNeighbors => start_followup(surface, kernel, false),
    DetailMessage::RetrySeason => start_selected_season_load(surface, kernel),
    DetailMessage::LoadMoreNeighbors => start_more_neighbors(surface, kernel),
    DetailMessage::LoadMoreSeason => start_more_season(surface, kernel),
    DetailMessage::OverviewToggled => {
      surface.data.overview_expanded = !surface.data.overview_expanded;
      Task::none()
    }
    DetailMessage::EpisodeOverviewToggled(item_id) => {
      if !surface.data.expanded_episode_ids.remove(&item_id) {
        surface.data.expanded_episode_ids.insert(item_id);
      }
      Task::none()
    }
    DetailMessage::SeasonMenuToggled => {
      surface.season_menu_open = !surface.season_menu_open
        && matches!(&surface.data.content, jellypilot_core::LoadState::Ready(DetailContent::Show(show)) if !show.seasons.is_empty())
        && !matches!(
          surface.data.season_episodes,
          jellypilot_core::LoadState::Loading
        );
      Task::none()
    }
    DetailMessage::SeasonMenuDismissed => {
      surface.season_menu_open = false;
      Task::none()
    }
    DetailMessage::SeasonSelected(season_id) => {
      surface.season_menu_open = false;
      if !select_season(&mut surface.data, &season_id) {
        return Task::none();
      }
      start_selected_season_load(surface, kernel)
    }
    DetailMessage::TrackMenuToggled(menu) => {
      surface.track_menu_open = (surface.track_menu_open != Some(menu)).then_some(menu);
      Task::none()
    }
    DetailMessage::TrackMenuDismissed => {
      surface.track_menu_open = None;
      Task::none()
    }
    DetailMessage::Loaded { token, result } => {
      if surface.refresh_token == Some(token) {
        surface.refresh_token = None;
      }
      let failed_refresh =
        result.is_err() && matches!(surface.data.content, jellypilot_core::LoadState::Ready(_));
      if !settle_load(&mut surface.data, &mut kernel.request_gate, token, *result) {
        return Task::none();
      }
      if failed_refresh {
        return kernel.show_toast(
          super::state::NoticeLevel::Error,
          UiText::new("detail-refresh-error"),
        );
      }
      let followup = start_followup(surface, kernel, false);
      Task::batch([followup, prepare_artwork(surface)])
    }
    DetailMessage::SeasonLoaded { token, result } => {
      if !settle_season_load(&mut surface.data, &mut kernel.request_gate, token, result) {
        return Task::none();
      }
      prepare_artwork(surface)
    }
    DetailMessage::NeighborsLoaded { token, result } => {
      if !kernel.request_gate.finish_detail_aux(token) {
        return Task::none();
      }
      settle_episode_page(
        &mut surface.data.season_neighbors,
        &mut surface.data.neighbors_append,
        result,
      );
      prepare_artwork(surface)
    }
    DetailMessage::SimilarLoaded { token, result } => {
      if !kernel.request_gate.finish_detail_aux(token) {
        return Task::none();
      }
      surface.data.similar_items = match result {
        Ok(items) => jellypilot_core::LoadState::Ready(items),
        Err(error) => {
          tracing::warn!(error = %jellypilot_core::diagnostics::sanitize_message(error.as_str()), "Detail request failed");
          jellypilot_core::LoadState::Failed(UiText::new(SIMILAR_FAILURE))
        }
      };
      prepare_artwork(surface)
    }
    DetailMessage::ArtworkLoaded(completion) => {
      surface
        .artwork
        .settle(kernel.request_gate.current_session(), completion);
      Task::none()
    }
  }
}

/// Starts (or reloads) the detail load for `item_id`. The top-level router
/// also calls this when navigating to a Detail destination.
pub fn start_load(
  surface: &mut Surface,
  kernel: &mut Kernel,
  item_id: Option<&str>,
) -> Task<Message> {
  surface.season_menu_open = false;
  surface.track_menu_open = None;
  surface.refresh_token = None;
  surface.view_generation = next_view_generation();
  surface.view_item_id = item_id.map(str::to_owned);
  let Some(item_id) = item_id else {
    return Task::none();
  };
  let Some(item) = surface.items.get(item_id).cloned() else {
    surface.data.content = jellypilot_core::LoadState::Failed(UiText::new(DETAIL_FAILURE));
    return Task::none();
  };
  // DetailState belongs to the current history entry. Preserve unresolved
  // preselection through retries/restoration; leaving the entry clears it.
  let requested_season_number = match surface.pending_season.take() {
    Some((id, season_number)) => (id == item_id).then_some(season_number),
    None => surface.data.requested_season_number,
  };
  surface.data.clear();
  surface.data.requested_season_number = requested_season_number;
  surface.artwork.clear();
  let mut initial_specs = Vec::new();
  initial_specs.extend(preview_hero_image_spec(&item, DETAIL_LOGO_KEY));
  initial_specs.extend(preview_hero_image_spec(&item, DETAIL_BACKDROP_KEY));
  if !initial_specs.is_empty() {
    surface.artwork.retain(&initial_specs);
  }
  kernel
    .request_gate
    .set_detail_item(Some(item_id.to_owned()));
  let token = kernel.request_gate.begin_detail();
  surface.data.content = jellypilot_core::LoadState::Loading;
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    surface.data.content = jellypilot_core::LoadState::Failed(UiText::new(DETAIL_FAILURE));
    return Task::none();
  };

  Task::perform(
    async move {
      load_detail_content(client, item)
        .await
        .map_err(|error| error.to_string())
    },
    move |result| {
      Message::Detail(DetailMessage::Loaded {
        token,
        result: Box::new(result),
      })
    },
  )
}

pub(crate) fn restore(
  surface: &mut Surface,
  kernel: &mut Kernel,
  item_id: &str,
  data: DetailState,
) -> Task<Message> {
  surface.data = data;
  // Leaving the history entry retired these requests. Retain the loaded rows
  // and let the user continue from the same cursor when returning.
  for append in [
    &mut surface.data.season_append,
    &mut surface.data.neighbors_append,
  ] {
    if matches!(append, jellypilot_core::LoadState::Loading) {
      *append = jellypilot_core::LoadState::Idle;
    }
  }
  surface.view_generation = next_view_generation();
  surface.view_item_id = Some(item_id.to_owned());
  surface.refresh_token = None;
  kernel
    .request_gate
    .set_detail_item(Some(item_id.to_owned()));
  if !matches!(surface.data.content, jellypilot_core::LoadState::Ready(_)) {
    return start_load(surface, kernel, Some(item_id));
  }
  Task::batch([
    start_followup(surface, kernel, true),
    prepare_artwork(surface),
  ])
}

fn settle_load(
  detail: &mut DetailState,
  gate: &mut RequestGate,
  token: DetailToken,
  result: Result<DetailContent, String>,
) -> bool {
  if !gate.finish_detail(token) {
    return false;
  }
  match result {
    Ok(mut content) => {
      if let (
        DetailContent::Show(show),
        jellypilot_core::LoadState::Ready(DetailContent::Show(previous)),
      ) = (&mut content, &detail.content)
      {
        if let Some(next) = &mut show.next_episode {
          if next.artwork_image_id.is_none() {
            next.artwork_image_id = previous
              .next_episode
              .as_ref()
              .filter(|previous| previous.id == next.id)
              .and_then(|previous| previous.artwork_image_id.clone());
          }
        }
      }
      detail.content = jellypilot_core::LoadState::Ready(content);
    }
    Err(error) if matches!(detail.content, jellypilot_core::LoadState::Ready(_)) => {
      tracing::warn!(error = %jellypilot_core::diagnostics::sanitize_message(error.as_str()), "Detail refresh failed");
    }
    Err(error) => {
      tracing::warn!(error = %jellypilot_core::diagnostics::sanitize_message(error.as_str()), "Detail request failed");
      detail.content = jellypilot_core::LoadState::Failed(UiText::new(DETAIL_FAILURE));
    }
  }
  true
}

pub(crate) fn refresh(surface: &mut Surface, kernel: &mut Kernel, item_id: &str) -> Task<Message> {
  if kernel.item_actions.pending(item_id).is_some()
    || matches!(
      surface.data.season_episodes,
      jellypilot_core::LoadState::Loading
    )
    || matches!(
      surface.data.season_append,
      jellypilot_core::LoadState::Loading
    )
    || matches!(
      surface.data.neighbors_append,
      jellypilot_core::LoadState::Loading
    )
  {
    return Task::none();
  }
  if !matches!(surface.data.content, jellypilot_core::LoadState::Ready(_)) {
    return start_load(surface, kernel, Some(item_id));
  }
  let Some(item) = surface.items.get(item_id).cloned() else {
    return Task::none();
  };
  let Some(client) = kernel.client.clone() else {
    return Task::none();
  };
  surface.track_menu_open = None;
  let token = kernel.request_gate.begin_detail();
  surface.refresh_token = Some(token);
  Task::perform(
    async move {
      load_detail_content(client, item)
        .await
        .map_err(|error| error.to_string())
    },
    move |result| {
      Message::Detail(DetailMessage::Loaded {
        token,
        result: Box::new(result),
      })
    },
  )
}

fn start_followup(surface: &mut Surface, kernel: &mut Kernel, only_missing: bool) -> Task<Message> {
  enum Followup {
    Episode {
      item_id: String,
      series_id: Option<String>,
      season_number: Option<i32>,
    },
    Movie(String),
    BoxSet(String),
    Show {
      item_id: String,
      selected_season_id: Option<String>,
    },
    None,
  }

  // A season requested by the navigation that opened this detail (e.g. the
  // originating season of an episode's parent series) is consumed once: it
  // resolves only against a season the loaded show actually lists.
  let requested_season = if matches!(surface.data.content, jellypilot_core::LoadState::Ready(_)) {
    surface.data.requested_season_number.take()
  } else {
    None
  };
  let followup = match &surface.data.content {
    jellypilot_core::LoadState::Ready(DetailContent::Item(item))
      if item.item_type.eq_ignore_ascii_case("episode") =>
    {
      Followup::Episode {
        item_id: item.id.clone(),
        series_id: item.series_id.clone(),
        season_number: item.season_number,
      }
    }
    jellypilot_core::LoadState::Ready(DetailContent::Item(item))
      if item.item_type.eq_ignore_ascii_case("movie") =>
    {
      Followup::Movie(item.id.clone())
    }
    jellypilot_core::LoadState::Ready(DetailContent::Item(item))
      if item.item_type.eq_ignore_ascii_case("boxset") =>
    {
      Followup::BoxSet(item.id.clone())
    }
    jellypilot_core::LoadState::Ready(DetailContent::Show(show)) => Followup::Show {
      item_id: show.id.clone(),
      selected_season_id: requested_season
        .and_then(|season_number| {
          season_for_number(show, season_number).map(|season| season.id.clone())
        })
        .or_else(|| {
          surface
            .data
            .selected_season_id
            .as_ref()
            .filter(|id| show.seasons.iter().any(|season| &season.id == *id))
            .cloned()
        })
        .or_else(|| initial_season(show).map(|season| season.id.clone())),
    },
    jellypilot_core::LoadState::Ready(DetailContent::Item(_))
    | jellypilot_core::LoadState::Idle
    | jellypilot_core::LoadState::Loading
    | jellypilot_core::LoadState::Failed(_) => Followup::None,
  };

  match followup {
    Followup::Episode {
      item_id,
      series_id,
      season_number,
    } => {
      let similar = if !only_missing
        || matches!(
          surface.data.similar_items,
          jellypilot_core::LoadState::Idle | jellypilot_core::LoadState::Loading
        ) {
        start_similar_load(
          surface,
          kernel,
          series_id.as_ref().unwrap_or(&item_id).clone(),
        )
      } else {
        Task::none()
      };
      let neighbors = if !only_missing
        || matches!(
          surface.data.season_neighbors,
          jellypilot_core::LoadState::Idle | jellypilot_core::LoadState::Loading
        ) {
        if let (Some(series_id), Some(season_number)) = (series_id, season_number) {
          start_neighbors_load(surface, kernel, item_id, series_id, season_number)
        } else {
          surface.data.season_neighbors = jellypilot_core::LoadState::Idle;
          Task::none()
        }
      } else {
        Task::none()
      };
      Task::batch([neighbors, similar])
    }
    Followup::Movie(item_id) => {
      if only_missing
        && !matches!(
          surface.data.similar_items,
          jellypilot_core::LoadState::Idle | jellypilot_core::LoadState::Loading
        )
      {
        return Task::none();
      }
      surface.data.season_neighbors = jellypilot_core::LoadState::Idle;
      start_similar_load(surface, kernel, item_id)
    }
    Followup::BoxSet(item_id) => {
      if only_missing
        && !matches!(
          surface.data.similar_items,
          jellypilot_core::LoadState::Idle | jellypilot_core::LoadState::Loading
        )
      {
        return Task::none();
      }
      surface.data.season_neighbors = jellypilot_core::LoadState::Idle;
      start_collection_items_load(surface, kernel, item_id)
    }
    Followup::Show {
      item_id,
      selected_season_id,
    } => {
      surface.data.selected_season_id = selected_season_id;
      let episodes = if !only_missing
        || matches!(
          surface.data.season_episodes,
          jellypilot_core::LoadState::Idle | jellypilot_core::LoadState::Loading
        ) {
        start_selected_season_load(surface, kernel)
      } else {
        Task::none()
      };
      let similar = if !only_missing
        || matches!(
          surface.data.similar_items,
          jellypilot_core::LoadState::Idle | jellypilot_core::LoadState::Loading
        ) {
        start_similar_load(surface, kernel, item_id)
      } else {
        Task::none()
      };
      Task::batch([episodes, similar])
    }
    Followup::None => {
      surface.data.season_neighbors = jellypilot_core::LoadState::Idle;
      surface.data.similar_items = jellypilot_core::LoadState::Idle;
      Task::none()
    }
  }
}

fn start_neighbors_load(
  surface: &mut Surface,
  kernel: &mut Kernel,
  item_id: String,
  series_id: String,
  season_number: i32,
) -> Task<Message> {
  let Some(token) = kernel
    .request_gate
    .begin_detail_aux(DetailAuxKind::SeasonNeighbors)
  else {
    return Task::none();
  };
  surface.data.season_neighbors = jellypilot_core::LoadState::Loading;
  surface.data.neighbors_append = jellypilot_core::LoadState::Idle;
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    surface.data.season_neighbors = jellypilot_core::LoadState::Failed(UiText::new(SEASON_FAILURE));
    return Task::none();
  };
  Task::perform(
    async move {
      load_season_neighbors(
        client,
        item_id,
        VideoSeasonEpisodesPageRequest {
          series_id,
          season_id: None,
          season_number: Some(season_number),
          start_index: 0,
          limit: SEASON_EPISODE_PAGE_SIZE,
        },
      )
      .await
      .map_err(|error| error.to_string())
    },
    move |result| Message::Detail(DetailMessage::NeighborsLoaded { token, result }),
  )
}

fn start_more_neighbors(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  if surface.refresh_token.is_some()
    || matches!(
      surface.data.neighbors_append,
      jellypilot_core::LoadState::Loading
    )
  {
    return Task::none();
  }
  let jellypilot_core::LoadState::Ready(page) = &surface.data.season_neighbors else {
    return Task::none();
  };
  let Some(request) = next_season_page_request(page) else {
    return Task::none();
  };
  let jellypilot_core::LoadState::Ready(DetailContent::Item(item)) = &surface.data.content else {
    return Task::none();
  };
  let item_id = item.id.clone();
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    return Task::none();
  };
  let Some(token) = kernel
    .request_gate
    .begin_detail_aux(DetailAuxKind::SeasonNeighbors)
  else {
    return Task::none();
  };
  surface.data.neighbors_append = jellypilot_core::LoadState::Loading;
  Task::perform(
    load_season_neighbors(client, item_id, request),
    move |result| Message::Detail(DetailMessage::NeighborsLoaded { token, result }),
  )
}

fn start_similar_load(
  surface: &mut Surface,
  kernel: &mut Kernel,
  item_id: String,
) -> Task<Message> {
  let Some(token) = kernel
    .request_gate
    .begin_detail_aux(DetailAuxKind::SimilarItems)
  else {
    return Task::none();
  };
  surface.data.similar_items = jellypilot_core::LoadState::Loading;
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    surface.data.similar_items = jellypilot_core::LoadState::Failed(UiText::new(SIMILAR_FAILURE));
    return Task::none();
  };
  Task::perform(
    async move {
      load_similar_items(client.as_ref(), item_id)
        .await
        .map_err(|error| error.to_string())
    },
    move |result| Message::Detail(DetailMessage::SimilarLoaded { token, result }),
  )
}

fn start_collection_items_load(
  surface: &mut Surface,
  kernel: &mut Kernel,
  boxset_id: String,
) -> Task<Message> {
  let Some(token) = kernel
    .request_gate
    .begin_detail_aux(DetailAuxKind::SimilarItems)
  else {
    return Task::none();
  };
  surface.data.similar_items = jellypilot_core::LoadState::Loading;
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    surface.data.similar_items = jellypilot_core::LoadState::Failed(UiText::new(SIMILAR_FAILURE));
    return Task::none();
  };
  Task::perform(
    async move {
      client
        .library()
        .browse_video(jellypilot_media_server::VideoLibraryPageRequest {
          library_id: boxset_id,
          collection_type: jellypilot_media_server::VideoLibraryKind::Mixed,
          start_index: 0,
          limit: 100,
          sort: jellypilot_media_server::VideoLibrarySort::ReleaseDate,
          sort_direction: jellypilot_media_server::VideoLibrarySortDirection::Ascending,
          played_filter: jellypilot_media_server::VideoLibraryPlayedFilter::All,
          favorites_only: false,
          filters: jellypilot_media_server::VideoLibraryFilters::default(),
        })
        .await
        .map(|page| page.items)
        .map_err(|error| error.to_string())
    },
    move |result| Message::Detail(DetailMessage::SimilarLoaded { token, result }),
  )
}

fn select_season(detail: &mut DetailState, season_id: &str) -> bool {
  let jellypilot_core::LoadState::Ready(DetailContent::Show(show)) = &detail.content else {
    return false;
  };
  if detail.selected_season_id.as_deref() == Some(season_id)
    || !show.seasons.iter().any(|season| season.id == season_id)
  {
    return false;
  }
  detail.selected_season_id = Some(season_id.to_owned());
  true
}

fn start_selected_season_load(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  surface.data.season_append = jellypilot_core::LoadState::Idle;
  let Some(request) = selected_season_request(
    &surface.data.content,
    surface.data.selected_season_id.as_deref(),
  ) else {
    surface.data.season_episodes = jellypilot_core::LoadState::Idle;
    return Task::none();
  };
  cancel_refresh(surface, kernel);
  let token = kernel.request_gate.begin_detail();
  surface.data.season_episodes = jellypilot_core::LoadState::Loading;
  drop(prepare_artwork(surface));
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    surface.data.season_episodes = jellypilot_core::LoadState::Failed(UiText::new(SEASON_FAILURE));
    return Task::none();
  };
  Task::perform(
    async move {
      client
        .library()
        .season_episodes_page(request)
        .await
        .map_err(|error| error.to_string())
    },
    move |result| Message::Detail(DetailMessage::SeasonLoaded { token, result }),
  )
}

fn start_more_season(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  if surface.refresh_token.is_some()
    || matches!(
      surface.data.season_append,
      jellypilot_core::LoadState::Loading
    )
  {
    return Task::none();
  }
  let jellypilot_core::LoadState::Ready(page) = &surface.data.season_episodes else {
    return Task::none();
  };
  let Some(request) = next_season_page_request(page) else {
    return Task::none();
  };
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    return Task::none();
  };
  let token = kernel.request_gate.begin_detail();
  surface.data.season_append = jellypilot_core::LoadState::Loading;
  Task::perform(
    async move {
      client
        .library()
        .season_episodes_page(request)
        .await
        .map_err(|error| error.to_string())
    },
    move |result| Message::Detail(DetailMessage::SeasonLoaded { token, result }),
  )
}

fn settle_episode_page(
  episodes: &mut jellypilot_core::LoadState<VideoSeasonEpisodesPage, UiText>,
  append: &mut jellypilot_core::LoadState<(), UiText>,
  result: Result<VideoSeasonEpisodesPage, String>,
) {
  if let Err(error) = &result {
    tracing::warn!(error = %jellypilot_core::diagnostics::sanitize_message(error.as_str()), "Detail request failed");
  }
  if matches!(append, jellypilot_core::LoadState::Loading) {
    let appended = match (episodes, result) {
      (jellypilot_core::LoadState::Ready(loaded), Ok(page)) => append_season_page(loaded, page),
      _ => false,
    };
    *append = if appended {
      jellypilot_core::LoadState::Idle
    } else {
      jellypilot_core::LoadState::Failed(UiText::new("detail-more-episodes-error"))
    };
  } else {
    *episodes = match result {
      Ok(page) => jellypilot_core::LoadState::Ready(page),
      Err(_) => jellypilot_core::LoadState::Failed(UiText::new(SEASON_FAILURE)),
    };
  }
}

fn settle_season_load(
  detail: &mut DetailState,
  gate: &mut RequestGate,
  token: DetailToken,
  result: Result<VideoSeasonEpisodesPage, String>,
) -> bool {
  if !gate.finish_detail(token) {
    return false;
  }
  if let Ok(page) = &result {
    // Preserve richer season metadata for Next Up across season switches.
    if let jellypilot_core::LoadState::Ready(DetailContent::Show(show)) = &mut detail.content {
      if let Some(next) = &mut show.next_episode {
        if next.artwork_image_id.is_none() {
          next.artwork_image_id = page
            .episodes
            .iter()
            .find(|episode| episode.id == next.id)
            .and_then(|episode| episode.artwork_image_id.clone());
        }
      }
    }
  }
  settle_episode_page(
    &mut detail.season_episodes,
    &mut detail.season_append,
    result,
  );
  true
}

/// Resolves the current detail content's user-data flags into the server write
/// a `kind` intent requests; `None` while no content is ready.
pub(crate) fn action_target(
  surface: &Surface,
  kind: UserDataActionKind,
) -> Option<(String, VideoUserDataAction)> {
  let (item_id, played, favorite) = detail_user_data(&surface.data.content)?;
  let action = match kind {
    UserDataActionKind::Favorite if favorite => VideoUserDataAction::Unfavorite,
    UserDataActionKind::Favorite => VideoUserDataAction::Favorite,
    UserDataActionKind::Played if played => VideoUserDataAction::MarkUnplayed,
    UserDataActionKind::Played => VideoUserDataAction::MarkPlayed,
  };
  Some((item_id, action))
}

/// Identity of the current detail view instance; bumped on every load start,
/// restore, and leave so a write's origin can never alias a later view of the
/// same item.
pub(crate) fn view_generation(surface: &Surface) -> u64 {
  surface.view_generation
}

/// A confirmed write must not be overwritten by an older metadata refresh.
pub(crate) fn cancel_refresh(surface: &mut Surface, kernel: &mut Kernel) {
  if let Some(token) = surface.refresh_token.take() {
    let _ = kernel.request_gate.finish_detail(token);
  }
}

/// Prepares the surface for an admitted write on `item_id`: an in-flight
/// refresh of the presented item is cancelled (its response predates the
/// write) and the current inline error clears.
pub(crate) fn prepare_mutation(surface: &mut Surface, kernel: &mut Kernel, item_id: &str) {
  if surface.view_item_id.as_deref() == Some(item_id) {
    cancel_refresh(surface, kernel);
  }
  surface.data.user_data_error = None;
}

/// Updates live projections and supersedes pending reads that could contain
/// pre-write flags. Navigation snapshots are updated by their shell owner.
pub(crate) fn apply_confirmed(
  surface: &mut Surface,
  kernel: &mut Kernel,
  update: &VideoUserDataUpdate,
  refresh: bool,
) -> Task<Message> {
  let was_refreshing = surface.refresh_token.is_some();
  cancel_refresh(surface, kernel);
  apply_snapshot_update(&mut surface.data, update);
  if let Some(item) = surface.items.get_mut(&update.item_id) {
    overlay_item(item, update);
  }
  let Some(current_id) = surface.view_item_id.clone() else {
    return Task::none();
  };
  if matches!(surface.data.content, jellypilot_core::LoadState::Loading) {
    return start_load(surface, kernel, Some(&current_id));
  }
  let followup = start_followup(surface, kernel, true);
  let reload = if was_refreshing || (refresh && current_id == update.item_id) {
    self::refresh(surface, kernel, &current_id)
  } else {
    Task::none()
  };
  Task::batch([followup, reload])
}

/// Marks the inline error of a failed write that originated from this view.
/// Returns `false` when the origin view is gone or superseded so the caller
/// can fall back to a toast.
pub(crate) fn mutation_failed(surface: &mut Surface, item_id: &str, generation: u64) -> bool {
  let current = surface.view_generation == generation
    && detail_user_data(&surface.data.content).is_some_and(|(id, _, _)| id == item_id);
  if !current {
    return false;
  }
  surface.data.user_data_error = Some(UiText::new(USER_DATA_FAILURE));
  true
}

fn overlay_item(item: &mut VideoLibraryItem, update: &VideoUserDataUpdate) {
  if item.id == update.item_id {
    item.played = update.played;
    item.favorite = update.favorite;
  }
}

/// Patches a live or saved Detail projection without retaining mutation state.
pub(crate) fn apply_snapshot_update(data: &mut DetailState, update: &VideoUserDataUpdate) {
  apply_user_data_update(&mut data.content, update);
  if let jellypilot_core::LoadState::Ready(DetailContent::Show(show)) = &mut data.content {
    if let Some(next) = &mut show.next_episode {
      overlay_item(next, update);
    }
  }
  for state in [&mut data.season_episodes, &mut data.season_neighbors] {
    if let jellypilot_core::LoadState::Ready(page) = state {
      for item in &mut page.episodes {
        overlay_item(item, update);
      }
    }
  }
  if let jellypilot_core::LoadState::Ready(items) = &mut data.similar_items {
    for item in items {
      overlay_item(item, update);
    }
  }
}

fn prepare_artwork(surface: &mut Surface) -> Task<Message> {
  let mut specs = Vec::new();
  if let jellypilot_core::LoadState::Ready(content) = &surface.data.content {
    specs.extend(hero_image_spec(content, DETAIL_LOGO_KEY));
    specs.extend(hero_image_spec(content, DETAIL_BACKDROP_KEY));
    let cast = match content {
      DetailContent::Item(item) => &item.metadata.cast,
      DetailContent::Show(show) => &show.metadata.cast,
    };
    specs.extend(
      cast
        .iter()
        .enumerate()
        .filter_map(|(index, member)| cast_image_spec(index, member)),
    );
    match content {
      DetailContent::Item(_) => {
        if let jellypilot_core::LoadState::Ready(page) = &surface.data.season_neighbors {
          specs.extend(
            page
              .episodes
              .iter()
              .filter_map(|item| card_image_spec(detail_episode_key(&item.id), item)),
          );
        }
      }
      DetailContent::Show(show) => {
        if let Some(next) = &show.next_episode {
          specs.extend(card_image_spec(detail_next_up_key(&next.id), next));
        }
        if let jellypilot_core::LoadState::Ready(page) = &surface.data.season_episodes {
          specs.extend(page.episodes.iter().filter_map(|item| {
            episode_image_spec(&surface.data, detail_episode_key(&item.id), item)
          }));
        }
      }
    }
    if let jellypilot_core::LoadState::Ready(items) = &surface.data.similar_items {
      specs.extend(
        items
          .iter()
          .filter_map(|item| card_image_spec(detail_similar_key(&item.id), item)),
      );
    }
  }
  surface.artwork.retain(&specs);
  Task::none()
}

pub(crate) fn preview_hero_image_spec(item: &VideoLibraryItem, key: &str) -> Option<ImageSpec> {
  let image_id = if key == DETAIL_LOGO_KEY {
    item.logo_image_id.as_ref()?
  } else if item.item_type.eq_ignore_ascii_case("episode") {
    item
      .series_backdrop_image_id
      .as_ref()
      .or(item.backdrop_image_id.as_ref())
      .or(item.artwork_image_id.as_ref())?
  } else {
    item
      .backdrop_image_id
      .as_ref()
      .or(item.artwork_image_id.as_ref())?
  };
  Some(ImageSpec {
    key: key.to_owned(),
    image_id: image_id.clone(),
    size_class: if key == DETAIL_LOGO_KEY {
      ArtworkSizeClass::Hero
    } else {
      ArtworkSizeClass::Backdrop
    },
    derived: DerivedArtwork::default(),
  })
}

pub(crate) fn detail_next_up_key(item_id: &str) -> String {
  format!("detail-next-up:{item_id}")
}

pub(crate) fn card_image_spec(key: String, item: &VideoLibraryItem) -> Option<ImageSpec> {
  Some(ImageSpec {
    key,
    image_id: item.artwork_image_id.clone()?,
    size_class: ArtworkSizeClass::Card,
    derived: DerivedArtwork::default(),
  })
}

pub(crate) fn cast_image_spec(
  index: usize,
  member: &jellypilot_media_server::VideoCastMember,
) -> Option<ImageSpec> {
  let image_id = member.image_id.as_ref()?;
  Some(ImageSpec {
    key: format!("detail-cast:{index}"),
    image_id: image_id.clone(),
    size_class: ArtworkSizeClass::Avatar,
    derived: DerivedArtwork::default(),
  })
}

pub(crate) fn hero_image_spec(content: &DetailContent, key: &str) -> Option<ImageSpec> {
  let (logo, backdrop, primary) = match content {
    DetailContent::Item(item) => (
      &item.logo_image_id,
      &item.backdrop_image_id,
      &item.artwork_image_id,
    ),
    DetailContent::Show(show) => (
      &show.logo_image_id,
      &show.backdrop_image_id,
      &show.artwork_image_id,
    ),
  };
  let is_logo = key == DETAIL_LOGO_KEY;
  Some(ImageSpec {
    key: key.to_owned(),
    image_id: if is_logo {
      logo.as_ref()
    } else {
      backdrop.as_ref().or(primary.as_ref())
    }?
    .clone(),
    size_class: if is_logo {
      ArtworkSizeClass::Hero
    } else {
      ArtworkSizeClass::Backdrop
    },
    derived: DerivedArtwork {
      logo_shadow: is_logo,
    },
  })
}

pub(crate) fn episode_image_spec(
  data: &DetailState,
  key: String,
  item: &VideoLibraryItem,
) -> Option<ImageSpec> {
  if let jellypilot_core::LoadState::Ready(DetailContent::Show(show)) = &data.content {
    if let Some(next) = show
      .next_episode
      .as_ref()
      .filter(|next| next.id == item.id && next.artwork_image_id.is_some())
    {
      return card_image_spec(key, next);
    }
  }
  card_image_spec(key, item)
}

/// Leaving Detail revokes only its own images and invalidates metadata work.
/// The view generation advances so a write that outlives this view can never
/// deliver its failure to the next view of the same item.
pub(crate) fn leave_view(surface: &mut Surface, kernel: &mut Kernel) {
  surface.season_menu_open = false;
  surface.track_menu_open = None;
  surface.refresh_token = None;
  surface.view_generation = next_view_generation();
  surface.view_item_id = None;
  kernel.request_gate.navigate();
  surface.artwork.clear();
  surface.data.clear();
}
