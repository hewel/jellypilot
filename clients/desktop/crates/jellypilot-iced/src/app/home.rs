//! Home surface (ADR 0029): Video Home section/shortcut loading and the home
//! artwork pipeline (featured hero plus the section card rows).

use std::sync::Arc;

use super::artwork::{ImageCollection, ImageSpec};
use super::kernel::Kernel;
use super::message::{HomeMessage, Message};
use super::state::{HomeSection, HomeState};
use crate::i18n::UiText;
use iced::Task;
use jellypilot_core::diagnostics::{DiagnosticCategory, DiagnosticLevel, Diagnostics};
use jellypilot_core::request_gate::{HomeToken, RequestGate};
use jellypilot_media_server::artwork::{ArtworkSizeClass, DerivedArtwork};
use jellypilot_media_server::home::{load_home_data, HomeDataResult};
use jellypilot_media_server::VideoLibraryItem;

/// Home surface slice: Video Home section data plus the artwork cells bound
/// for the hero and the section card rows.
#[derive(Default)]
pub struct Surface {
  pub data: HomeState,
  pub artwork: ImageCollection,
}

/// Updates Home content and its locally owned images.
pub fn update(surface: &mut Surface, kernel: &mut Kernel, message: HomeMessage) -> Task<Message> {
  match message {
    // Handled entirely by the top-level router: navigation writes the shared
    // destination stack and drives the other surfaces' leave/enter hooks.
    HomeMessage::Navigate(_) => Task::none(),
    HomeMessage::Retry => start_load(surface, kernel),
    HomeMessage::HeroSelected(item_id) => {
      let Some(index) = surface.data.select_hero(&item_id) else {
        return Task::none();
      };
      Task::batch([
        prepare_artwork(surface),
        super::view::home::reveal_hero_selection(index),
      ])
    }
    HomeMessage::CardHoverEnter(item_id) => {
      surface.data.hovered_card = Some(item_id);
      Task::none()
    }
    HomeMessage::CardHoverExit(item_id) => {
      if surface.data.hovered_card.as_deref() == Some(item_id.as_str()) {
        surface.data.hovered_card = None;
      }
      Task::none()
    }
    HomeMessage::Loaded { token, result } => {
      let failed = result.0.is_err()
        || result.1.is_err()
        || result
          .2
          .as_ref()
          .map_or(true, |rows| rows.iter().any(|row| row.result.is_err()));
      if !settle(
        &mut surface.data,
        &mut kernel.request_gate,
        &mut kernel.diagnostics,
        token,
        result,
      ) {
        return Task::none();
      }
      surface.data.hovered_card = None;
      let artwork = prepare_artwork(surface);
      if failed {
        Task::batch([
          artwork,
          kernel.show_toast(
            super::state::NoticeLevel::Error,
            UiText::new("home-refresh-failed"),
          ),
        ])
      } else {
        artwork
      }
    }
    HomeMessage::ArtworkLoaded(completion) => {
      surface
        .artwork
        .settle(kernel.request_gate.current_session(), completion);
      Task::none()
    }
  }
}

/// Starts (or refreshes) the Video Home load. The top-level router also calls
/// this after connect and when navigating to Home.
pub fn start_load(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  if !surface.data.has_ready_content() {
    surface.data.begin_load();
  }
  let token = kernel.request_gate.begin_home();
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    let error = "media-server-session-unavailable".to_owned();
    settle(
      &mut surface.data,
      &mut kernel.request_gate,
      &mut kernel.diagnostics,
      token,
      (Err(error.clone()), Err(error.clone()), Err(error)),
    );
    return Task::none();
  };

  Task::perform(load_home_data(client), move |result| {
    Message::Home(HomeMessage::Loaded { token, result })
  })
}

pub(crate) fn restore(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  if !surface.data.has_ready_content()
    || surface
      .data
      .rows()
      .iter()
      .any(|row| matches!(row.items, jellypilot_core::LoadState::Loading))
  {
    start_load(surface, kernel)
  } else {
    prepare_artwork(surface)
  }
}

fn settle(
  data: &mut HomeState,
  request_gate: &mut RequestGate,
  diagnostics: &mut Diagnostics,
  token: HomeToken,
  result: HomeDataResult,
) -> bool {
  if !request_gate.finish_home(token) {
    return false;
  }
  let (video_home, shortcuts, latest_rows) = result;
  if let Err(error) = &video_home {
    diagnostics.record(
      DiagnosticLevel::Error,
      DiagnosticCategory::Connection,
      format!("Home content load failed: {error}"),
    );
  }
  if let Err(error) = &shortcuts {
    diagnostics.record(
      DiagnosticLevel::Error,
      DiagnosticCategory::Connection,
      format!("Home libraries load failed: {error}"),
    );
  }
  match &latest_rows {
    Err(error) => {
      diagnostics.record(
        DiagnosticLevel::Error,
        DiagnosticCategory::Connection,
        format!("Home latest rows load failed: {error}"),
      );
    }
    Ok(rows) => {
      for row in rows {
        if let Err(error) = &row.result {
          diagnostics.record(
            DiagnosticLevel::Error,
            DiagnosticCategory::Connection,
            format!("Home latest row {} load failed: {error}", row.library_id),
          );
        }
      }
    }
  }
  data.settle_video_home(video_home);
  if shortcuts.is_ok() || !matches!(data.shortcuts, jellypilot_core::LoadState::Ready(_)) {
    data.settle_shortcuts(shortcuts);
  }
  let latest_ready = data
    .rows()
    .iter()
    .skip(2)
    .any(|row| matches!(row.items, jellypilot_core::LoadState::Ready(_)));
  let latest_failed = latest_rows
    .as_ref()
    .map_or(true, |rows| rows.iter().any(|row| row.result.is_err()));
  if !latest_failed || !latest_ready {
    data.settle_latest_rows(latest_rows);
  }
  data.reconcile_hero_selection();
  true
}

/// Leaving Home revokes only its own image demand and invalidates metadata work.
pub(crate) fn leave_view(surface: &mut Surface, kernel: &mut Kernel) {
  surface.data.hovered_card = None;
  kernel.request_gate.begin_home();
  surface.artwork.clear();
}

#[derive(Clone, Copy)]
pub(crate) enum ArtworkPlacement {
  Hero,
  HeroBackdrop,
  Card(HomeSection),
  Selection(HomeSection),
}

impl ArtworkPlacement {
  pub(crate) fn key(self, item_id: &str) -> String {
    match self {
      Self::Hero => format!("home-logo:{item_id}"),
      Self::HeroBackdrop => format!("home-backdrop:{item_id}"),
      Self::Card(section) => format!("home-card:{}:{item_id}", section.index()),
      Self::Selection(section) => format!("home-selection:{}:{item_id}", section.index()),
    }
  }

  pub(crate) fn spec(self, item: &VideoLibraryItem) -> Option<ImageSpec> {
    Some(ImageSpec {
      key: self.key(&item.id),
      image_id: artwork_image_id(self, item)?.to_owned(),
      size_class: match self {
        Self::Hero => ArtworkSizeClass::Hero,
        Self::HeroBackdrop => ArtworkSizeClass::Backdrop,
        Self::Card(_) | Self::Selection(_) => ArtworkSizeClass::Card,
      },
      derived: DerivedArtwork {
        logo_shadow: matches!(self, Self::Hero),
      },
    })
  }
}

fn prepare_artwork(surface: &mut Surface) -> Task<Message> {
  surface.artwork.retain(&artwork_specs(&surface.data));
  Task::none()
}

fn artwork_specs(data: &HomeState) -> Vec<ImageSpec> {
  const HERO_BATCH_SIZE: usize = 10;
  let mut specs = Vec::new();
  let candidates: Vec<(HomeSection, &VideoLibraryItem)> = data.hero_candidates().collect();
  if let Some(item) = data.featured_item() {
    specs.extend(ArtworkPlacement::Hero.spec(item));
    specs.extend(ArtworkPlacement::HeroBackdrop.spec(item));
  }
  if !candidates.is_empty() {
    let selected_idx = data
      .featured_item()
      .and_then(|featured| candidates.iter().position(|(_, item)| item.id == featured.id))
      .unwrap_or(0);
    let batch_start = (selected_idx / HERO_BATCH_SIZE) * HERO_BATCH_SIZE;
    let batch_end = (batch_start + HERO_BATCH_SIZE).min(candidates.len());
    // Retain logos & backdrops for the entire active 10-item batch (plus the
    // first slide of the next batch) so manual dot clicks morph instantly.
    for &(section, candidate) in &candidates[batch_start..batch_end] {
      specs.extend(ArtworkPlacement::Hero.spec(candidate));
      specs.extend(ArtworkPlacement::HeroBackdrop.spec(candidate));
      if candidates.len() > 1 {
        specs.extend(ArtworkPlacement::Selection(section).spec(candidate));
      }
    }
    if candidates.len() > HERO_BATCH_SIZE {
      let next_batch_first = candidates[batch_end % candidates.len()].1;
      specs.extend(ArtworkPlacement::Hero.spec(next_batch_first));
      specs.extend(ArtworkPlacement::HeroBackdrop.spec(next_batch_first));
    }
  }
  for row in data.rows() {
    if let jellypilot_core::LoadState::Ready(items) = &row.items {
      specs.extend(
        items
          .iter()
          .filter_map(|item| ArtworkPlacement::Card(row.section).spec(item)),
      );
    }
  }
  specs
}

fn artwork_image_id(placement: ArtworkPlacement, item: &VideoLibraryItem) -> Option<&str> {
  match placement {
    ArtworkPlacement::Hero => item.logo_image_id.as_deref(),
    ArtworkPlacement::HeroBackdrop if item.item_type.eq_ignore_ascii_case("Episode") => item
      .series_backdrop_image_id
      .as_deref()
      .or(item.backdrop_image_id.as_deref())
      .or(item.artwork_image_id.as_deref()),
    ArtworkPlacement::HeroBackdrop => item
      .backdrop_image_id
      .as_deref()
      .or(item.artwork_image_id.as_deref()),
    ArtworkPlacement::Card(section) if section.is_action() => landscape_image_id(item),
    ArtworkPlacement::Selection(_) => landscape_image_id(item),
    ArtworkPlacement::Card(_) if item.item_type.eq_ignore_ascii_case("Episode") => item
      .season_poster_image_id
      .as_deref()
      .or(item.series_poster_image_id.as_deref()),
    ArtworkPlacement::Card(_) => item.artwork_image_id.as_deref(),
  }
}

pub(super) fn landscape_image_id(item: &VideoLibraryItem) -> Option<&str> {
  if item.item_type.eq_ignore_ascii_case("Episode") {
    item
      .artwork_image_id
      .as_deref()
      .or(item.episode_thumb_image_id.as_deref())
      .or(item.series_thumb_image_id.as_deref())
      .or(item.series_backdrop_image_id.as_deref())
  } else {
    item
      .backdrop_image_id
      .as_deref()
      .or(item.artwork_image_id.as_deref())
  }
}
