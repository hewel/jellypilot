//! Browse presentation: query ownership and execution live in the SDK.

use std::sync::Arc;

use crate::i18n::UiText;
use iced::widget::operation;
use iced::Task;
use jellypilot_core::browse_model::{BrowsePreferences, BrowseSource, LibraryBrowseView};
use jellypilot_core::browse_window::visible_display_range;
use jellypilot_core::config::BrowseFilterSettings;
use jellypilot_core::diagnostics::{sanitize_message, DiagnosticCategory, DiagnosticLevel};
use jellypilot_media_server::artwork::{ArtworkSizeClass, DerivedArtwork};
use jellypilot_media_server::{VideoLibraryFilters, VideoLibrarySortDirection};
use jellypilot_sdk::browse::{
  AppliedSavedBrowse, BrowsePresentation, BrowseQuery, BrowseSession, BrowseSnapshot,
};
use jellypilot_ui::layout::SizeClass;
use jellypilot_ui::widgets::artwork_grid::{ArtworkGridMetrics, ArtworkGridViewport};

use super::artwork::{ImageCollection, ImageSpec};
use super::kernel::Kernel;
use super::message::{BrowseMessage, Message};
use super::state::BrowseViewport;
use super::view::browse::{browse_metrics, grid_available_width};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ViewMode {
  #[default]
  Grid,
  List,
}

struct ScrollSnapshot {
  viewport: BrowseViewport,
  grid_viewport: Option<ArtworkGridViewport>,
  id: iced::widget::Id,
}

pub struct Surface {
  pub session: Option<Arc<BrowseSession>>,
  /// Read-only query metadata projected from SDK notifications.
  pub projection: Option<BrowseProjection>,
  pub view: LibraryBrowseView,
  pub artwork: ImageCollection,
  pub viewport: BrowseViewport,
  pub grid_viewport: Option<ArtworkGridViewport>,
  pub scroll_id: iced::widget::Id,
  pub sort_menu_open: bool,
  pub search_input: String,
  pub mode: ViewMode,
  pub presentation: BrowsePresentation,
  pub presentation_grid: Option<ArtworkGridMetrics>,
  alternate_scroll: Option<ScrollSnapshot>,
}

/// Cached SDK metadata; the item window is moved into `Surface::view`.
pub struct BrowseProjection {
  pub revision: u64,
  pub identity: String,
  pub source: BrowseSource,
  pub preferences: BrowsePreferences,
  pub saved: Option<AppliedSavedBrowse>,
  pub viewport_revision: u64,
  pub refreshing: bool,
  pub refresh_failure: Option<jellypilot_core::LibraryBrowseFailure>,
}

fn install_projection(surface: &mut Surface, snapshot: BrowseSnapshot) {
  surface.view = snapshot.view;
  surface.projection = Some(BrowseProjection {
    revision: snapshot.revision,
    identity: snapshot.identity,
    source: snapshot.source,
    preferences: snapshot.preferences,
    saved: snapshot.saved,
    viewport_revision: snapshot.viewport_revision,
    refreshing: snapshot.refreshing,
    refresh_failure: snapshot.refresh_failure,
  });
}

impl Default for Surface {
  fn default() -> Self {
    Self {
      session: None,
      projection: None,
      view: LibraryBrowseView::Inactive,
      artwork: ImageCollection::default(),
      viewport: BrowseViewport::default(),
      grid_viewport: None,
      scroll_id: iced::widget::Id::unique(),
      sort_menu_open: false,
      search_input: String::new(),
      mode: ViewMode::Grid,
      presentation: BrowsePresentation::Desktop,
      presentation_grid: None,
      alternate_scroll: None,
    }
  }
}

impl Surface {
  pub(crate) fn grid_viewport(&self, window_size: iced::Size) -> ArtworkGridViewport {
    self.grid_viewport.unwrap_or_else(|| {
      ArtworkGridViewport::from_scroll_geometry(self.viewport.offset_y, window_size.height, 0.0)
    })
  }

  pub(crate) fn preferences(&self) -> BrowsePreferences {
    self
      .projection
      .as_ref()
      .map(|snapshot| snapshot.preferences.clone())
      .unwrap_or_default()
  }

  pub(crate) fn filter_settings(&self) -> BrowseFilterSettings {
    self
      .projection
      .as_ref()
      .map_or_else(BrowseFilterSettings::default, |projection| {
        let preferences = &projection.preferences;
        BrowseFilterSettings::default()
          .with_sort(preferences.sort)
          .with_sort_direction(preferences.sort_direction)
          .with_played_filter(preferences.played_filter)
          .with_favorites_only(preferences.favorites_only)
      })
  }

  pub(crate) fn saved(&self) -> Option<&AppliedSavedBrowse> {
    self.projection.as_ref()?.saved.as_ref()
  }

  pub(crate) fn identity(&self) -> Option<&str> {
    self
      .projection
      .as_ref()
      .map(|snapshot| snapshot.identity.as_str())
  }

  pub(crate) fn refreshing(&self) -> bool {
    self
      .projection
      .as_ref()
      .is_some_and(|snapshot| snapshot.refreshing)
  }

  pub(crate) fn viewport_revision(&self) -> u64 {
    self
      .projection
      .as_ref()
      .map_or(0, |snapshot| snapshot.viewport_revision)
  }
}

/// Navigation retains the same query owner, never a reconstructed query.
pub(crate) struct Snapshot {
  session: Option<Arc<BrowseSession>>,
  viewport: BrowseViewport,
  grid_viewport: Option<ArtworkGridViewport>,
  scroll_id: iced::widget::Id,
  search_input: String,
  mode: ViewMode,
  viewport_revision: Option<u64>,
  saved: bool,
  alternate_scroll: Option<ScrollSnapshot>,
}

pub(crate) fn snapshot_uses_saved(snapshot: &Snapshot) -> bool {
  snapshot.saved
}

pub(crate) fn snapshot(surface: &mut Surface, submitted_query: Option<&str>) -> Snapshot {
  if let Some(session) = &surface.session {
    let _ = session.suspend();
  }
  let snapshot = Snapshot {
    session: surface.session.take(),
    viewport: surface.viewport,
    grid_viewport: surface.grid_viewport,
    scroll_id: surface.scroll_id.clone(),
    search_input: submitted_query.unwrap_or(&surface.search_input).to_owned(),
    mode: surface.mode,
    viewport_revision: surface
      .projection
      .as_ref()
      .map(|snapshot| snapshot.viewport_revision),
    saved: surface.saved().is_some(),
    alternate_scroll: surface.alternate_scroll.take(),
  };
  surface.projection = None;
  surface.view = LibraryBrowseView::Inactive;
  snapshot
}

pub(crate) fn restore(
  surface: &mut Surface,
  kernel: &mut Kernel,
  snapshot: Snapshot,
  window_size: iced::Size,
  tv: bool,
) -> Task<Message> {
  leave_view(surface);
  surface.session = snapshot.session;
  surface.viewport = snapshot.viewport;
  surface.grid_viewport = snapshot.grid_viewport;
  surface.scroll_id = snapshot.scroll_id;
  surface.search_input = snapshot.search_input;
  surface.mode = snapshot.mode;
  surface.alternate_scroll = snapshot.alternate_scroll;
  surface.sort_menu_open = false;
  surface.presentation = if tv {
    BrowsePresentation::Tv
  } else {
    BrowsePresentation::Desktop
  };
  let Some(session) = surface.session.clone() else {
    return Task::none();
  };
  // Restore the old revision before presentation normalization so a reset
  // invalidates the retained geometry even if requests finish immediately.
  if let Ok(projection) = session.snapshot() {
    install_projection(surface, projection);
    if let (Some(projection), Some(revision)) =
      (&mut surface.projection, snapshot.viewport_revision)
    {
      projection.viewport_revision = revision;
    }
  }
  if let Err(error) = session
    .set_presentation(surface.presentation)
    .and_then(|()| session.resume())
  {
    return report_error(kernel, "browse-open-failed", error);
  }
  Task::batch([
    sync_snapshot(surface, kernel),
    sync_scroll_window(surface, kernel, window_size),
    prepare_artwork(surface),
  ])
}

pub(crate) fn set_presentation(
  surface: &mut Surface,
  kernel: &mut Kernel,
  presentation: BrowsePresentation,
) -> Task<Message> {
  surface.presentation = presentation;
  if let Some(session) = &surface.session {
    if let Err(error) = session.set_presentation(presentation) {
      return report_error(kernel, "browse-open-failed", error);
    }
  }
  sync_snapshot(surface, kernel)
}

pub(crate) fn commit_preferences(
  surface: &mut Surface,
  kernel: &mut Kernel,
  preferences: BrowsePreferences,
) -> Task<Message> {
  let Some(session) = &surface.session else {
    return Task::none();
  };
  if let Err(error) = session.set_preferences(preferences) {
    return report_error(kernel, "browse-save-filters-failed", error);
  }
  sync_snapshot(surface, kernel)
}

/// Route admission remains in the shell; mutations apply only to Library routes.
pub fn update(
  surface: &mut Surface,
  kernel: &mut Kernel,
  in_library: bool,
  window_size: iced::Size,
  message: BrowseMessage,
) -> Task<Message> {
  match message {
    // Handled entirely by the top-level router: submission reads the search
    // input and navigates to a Search destination, which drives this
    // surface's enter hook.
    BrowseMessage::SearchSubmitted => Task::none(),
    BrowseMessage::SearchInputChanged(value) => {
      surface.search_input = value;
      Task::none()
    }
    BrowseMessage::ViewModeSelected(mode) => {
      if surface.mode == mode {
        return Task::none();
      }
      let next = surface
        .alternate_scroll
        .take()
        .unwrap_or_else(|| ScrollSnapshot {
          viewport: BrowseViewport::default(),
          grid_viewport: None,
          id: iced::widget::Id::unique(),
        });
      surface.alternate_scroll = Some(ScrollSnapshot {
        viewport: surface.viewport,
        grid_viewport: surface.grid_viewport,
        id: surface.scroll_id.clone(),
      });
      surface.mode = mode;
      surface.viewport = next.viewport;
      surface.grid_viewport = next.grid_viewport;
      surface.scroll_id = next.id;
      surface.sort_menu_open = false;
      // A fresh observer epoch rejects geometry and image visibility events
      // emitted by the departed presentation, without discarding metadata.
      surface.artwork.clear();
      Task::batch([
        sync_scroll_window(surface, kernel, window_size),
        prepare_artwork(surface),
      ])
    }
    BrowseMessage::SortMenuToggled => {
      surface.sort_menu_open = !surface.sort_menu_open;
      Task::none()
    }
    BrowseMessage::SortMenuDismissed => {
      surface.sort_menu_open = false;
      Task::none()
    }
    BrowseMessage::SortChanged(sort) => {
      surface.sort_menu_open = false;
      persist_filters(surface, kernel, in_library, |filters| {
        filters.with_sort(sort)
      })
    }
    BrowseMessage::SortDirectionToggled => {
      surface.sort_menu_open = false;
      persist_filters(surface, kernel, in_library, |filters| {
        let direction = match filters.sort_direction() {
          VideoLibrarySortDirection::Ascending => VideoLibrarySortDirection::Descending,
          VideoLibrarySortDirection::Descending => VideoLibrarySortDirection::Ascending,
        };
        filters.with_sort_direction(direction)
      })
    }
    BrowseMessage::PlayedFilterChanged(played_filter) => {
      persist_filters(surface, kernel, in_library, |filters| {
        filters.with_played_filter(played_filter)
      })
    }
    BrowseMessage::FavoritesToggled => persist_filters(surface, kernel, in_library, |filters| {
      filters.with_favorites_only(!filters.favorites_only())
    }),
    BrowseMessage::Scrolled {
      epoch,
      viewport_revision,
      viewport,
    } => {
      if !current_geometry(surface, epoch, viewport_revision) {
        return Task::none();
      }
      let offset = viewport.absolute_offset();
      surface.viewport = BrowseViewport { offset_y: offset.y };
      Task::none()
    }
    BrowseMessage::GridViewportMeasured {
      epoch,
      viewport_revision,
      offset_y,
      height,
    } => {
      if !current_geometry(surface, epoch, viewport_revision) {
        return Task::none();
      }
      let measured = ArtworkGridViewport { offset_y, height };
      if surface.grid_viewport == Some(measured) {
        return Task::none();
      }
      surface.grid_viewport = Some(measured);
      sync_scroll_window(surface, kernel, window_size)
    }
    BrowseMessage::Retry => {
      let Some(session) = &surface.session else {
        return Task::none();
      };
      if let Err(error) = session.retry() {
        return report_error(kernel, "browse-retry-failed", error);
      }
      sync_snapshot(surface, kernel)
    }
    BrowseMessage::SnapshotChanged {
      session_id,
      snapshot,
    } => {
      if surface
        .session
        .as_ref()
        .is_none_or(|session| session.id() != session_id)
        || surface
          .projection
          .as_ref()
          .is_some_and(|current| current.revision >= snapshot.revision)
      {
        return Task::none();
      }
      // A queued notification must not revive a revoked profile/session.
      if surface
        .session
        .as_ref()
        .is_none_or(|session| session.viewport_revision().is_err())
      {
        return Task::none();
      }
      let reset = apply_snapshot(surface, *snapshot, kernel);
      Task::batch([
        reset,
        sync_scroll_window(surface, kernel, window_size),
        prepare_artwork(surface),
      ])
    }
    BrowseMessage::SnapshotFailed {
      session_id,
      revision,
      error,
    } => {
      if surface.session.as_ref().is_none_or(|session| {
        session.id() != session_id || session.revision().ok() != Some(revision)
      }) || surface
        .projection
        .as_ref()
        .is_some_and(|current| current.revision >= revision)
      {
        return Task::none();
      }
      let message = sanitize_message(&error.to_string());
      if matches!(surface.view, LibraryBrowseView::Loading) {
        surface.view = LibraryBrowseView::Failed {
          message: message.clone(),
          retryable: true,
          retry_busy: false,
        };
      }
      if let Some(projection) = &mut surface.projection {
        projection.revision = revision;
        projection.refreshing = false;
        projection.refresh_failure = Some(jellypilot_core::LibraryBrowseFailure {
          message,
          retryable: true,
        });
      }
      report_error(kernel, "browse-apply-failed", error)
    }
    BrowseMessage::ArtworkLoaded(completion) => {
      surface
        .artwork
        .settle(kernel.request_gate.current_session(), completion);
      Task::none()
    }
  }
}

fn current_geometry(surface: &Surface, epoch: u64, viewport_revision: u64) -> bool {
  epoch == surface.artwork.epoch()
    && viewport_revision == surface.viewport_revision()
    && surface.session.as_ref().is_some_and(|session| {
      session
        .viewport_revision()
        .is_ok_and(|current| current == viewport_revision)
    })
}

/// Commits a TV filter draft to the current SDK query.
pub(crate) fn apply_advanced_filters(
  surface: &mut Surface,
  kernel: &mut Kernel,
  filters: VideoLibraryFilters,
) -> Task<Message> {
  if !surface
    .projection
    .as_ref()
    .is_some_and(|projection| matches!(projection.source, BrowseSource::Library { .. }))
  {
    return Task::none();
  }
  let mut preferences = surface.preferences();
  preferences.filters = filters;
  commit_preferences(surface, kernel, preferences)
}

fn persist_filters(
  surface: &mut Surface,
  kernel: &mut Kernel,
  in_library: bool,
  mutation: impl FnOnce(BrowseFilterSettings) -> BrowseFilterSettings,
) -> Task<Message> {
  if !in_library {
    return Task::none();
  }
  let filters = mutation(surface.filter_settings());
  let mut preferences = surface.preferences();
  preferences.sort = filters.sort();
  preferences.sort_direction = filters.sort_direction();
  preferences.played_filter = filters.played_filter();
  preferences.favorites_only = filters.favorites_only();
  commit_preferences(surface, kernel, preferences)
}

/// Opens ordinary browsing with the SDK's persisted default policy.
pub fn start(
  surface: &mut Surface,
  kernel: &mut Kernel,
  source: Option<BrowseSource>,
) -> Task<Message> {
  let Some(source) = source else {
    leave_view(surface);
    kernel.notice = Some(UiText::new("browse-library-unavailable"));
    return Task::none();
  };
  if surface.saved().is_none()
    && surface
      .projection
      .as_ref()
      .is_some_and(|snapshot| match (&snapshot.source, &source) {
        (
          BrowseSource::Library {
            shortcut: current, ..
          },
          BrowseSource::Library { shortcut: next, .. },
        ) => current.id == next.id && current.collection_type == next.collection_type,
        (BrowseSource::Search { query: current, .. }, BrowseSource::Search { query: next, .. }) => {
          current == next
        }
        _ => false,
      })
  {
    return sync_snapshot(surface, kernel);
  }
  let opened = match source {
    BrowseSource::Library { shortcut, .. } => kernel
      .sdk
      .open_library_browser(shortcut, surface.presentation),
    BrowseSource::Search { query, .. } => kernel
      .sdk
      .open_browser(BrowseQuery::Search { query }, surface.presentation),
  };
  match opened {
    Ok(session) => adopt(surface, kernel, session),
    Err(error) => report_error(kernel, "browse-open-failed", error),
  }
}

pub(crate) fn adopt(
  surface: &mut Surface,
  kernel: &mut Kernel,
  session: Arc<BrowseSession>,
) -> Task<Message> {
  leave_view(surface);
  surface.session = Some(session);
  sync_snapshot(surface, kernel)
}

/// Recomputes the scroll-driven display window and loads newly visible pages.
///
/// The model no-ops an unchanged range, so callers may invoke this freely
/// after scroll, resize, and page-settlement events.
/// `pub(crate)` because the top-level router also invokes this on window resize.
pub(crate) fn sync_scroll_window(
  surface: &mut Surface,
  kernel: &mut Kernel,
  window_size: iced::Size,
) -> Task<Message> {
  let LibraryBrowseView::Ready {
    total_record_count, ..
  } = &surface.view
  else {
    return Task::none();
  };
  let total = *total_record_count;
  let class = SizeClass::from_width(window_size.width);
  let metrics = surface.presentation_grid.unwrap_or_else(|| {
    browse_metrics(grid_available_width(window_size.width, class), surface.mode)
  });
  let viewport = surface.grid_viewport(window_size);
  let range = visible_display_range(
    viewport.offset_y,
    viewport.height,
    metrics.columns,
    metrics.row_height,
    total,
  );
  set_display_range(surface, kernel, range)
}

/// Both presentations share the SDK request/cancellation and artwork ownership boundary.
pub(crate) fn set_display_range(
  surface: &mut Surface,
  kernel: &mut Kernel,
  range: std::ops::Range<u32>,
) -> Task<Message> {
  let (Some(session), Some(projection)) = (&surface.session, &surface.projection) else {
    return Task::none();
  };
  if let LibraryBrowseView::Ready {
    visible_start,
    visible_items,
    ..
  } = &surface.view
  {
    if *visible_start == range.start && visible_items.len() == (range.end - range.start) as usize {
      return Task::none();
    }
  }
  if let Err(error) =
    session.set_display_range_for_revision(projection.viewport_revision, range.start, range.end)
  {
    return report_error(kernel, "browse-load-more-failed", error);
  }
  sync_snapshot(surface, kernel)
}

pub(crate) fn sync_snapshot(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  let Some(session) = &surface.session else {
    return Task::none();
  };
  match session.snapshot() {
    Ok(snapshot) => {
      if surface
        .projection
        .as_ref()
        .is_some_and(|current| current.revision == snapshot.revision)
      {
        return Task::none();
      }
      let reset = apply_snapshot(surface, snapshot, kernel);
      Task::batch([reset, prepare_artwork(surface)])
    }
    Err(error) => report_error(kernel, "browse-open-failed", error),
  }
}

fn apply_snapshot(
  surface: &mut Surface,
  snapshot: BrowseSnapshot,
  kernel: &mut Kernel,
) -> Task<Message> {
  let reset_viewport = surface
    .projection
    .as_ref()
    .is_none_or(|current| current.viewport_revision != snapshot.viewport_revision);
  if snapshot.refresh_failure.is_some()
    && surface
      .projection
      .as_ref()
      .is_some_and(|current| current.refreshing)
  {
    if let Some(error) = &snapshot.refresh_failure {
      kernel.notice =
        Some(UiText::new("browse-refresh-failed").arg("details", sanitize_message(&error.message)));
    }
  }
  install_projection(surface, snapshot);
  if !reset_viewport {
    return Task::none();
  }
  surface.viewport.offset_y = 0.0;
  surface.grid_viewport = None;
  surface.alternate_scroll = None;
  surface.scroll_id = iced::widget::Id::unique();
  // Retire geometry callbacks before accepting any new-query page projection.
  surface.artwork.clear();
  operation::scrollable::scroll_to(
    surface.scroll_id.clone(),
    operation::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
    iced::advanced::widget::operation::Animation::Instant,
  )
}

pub(crate) fn refresh(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  let Some(session) = &surface.session else {
    return Task::none();
  };
  if let Err(error) = session.refresh() {
    return report_error(kernel, "browse-refresh-failed", error);
  }
  sync_snapshot(surface, kernel)
}

fn report_error(
  kernel: &mut Kernel,
  label: &'static str,
  error: jellypilot_sdk::SdkError,
) -> Task<Message> {
  kernel.diagnostics.record(
    DiagnosticLevel::Error,
    DiagnosticCategory::Connection,
    format!("Library browsing failed: {error}"),
  );
  kernel.notice = Some(UiText::new(label).arg("details", sanitize_message(&error.to_string())));
  Task::none()
}

/// Retains candidates in the sparse metadata window; measured images start loads.
pub(crate) fn prepare_artwork(surface: &mut Surface) -> Task<Message> {
  let specs = match &surface.view {
    LibraryBrowseView::Ready { visible_items, .. } => visible_items
      .iter()
      .filter_map(|slot| slot.item.as_ref())
      .filter_map(|item| {
        Some(ImageSpec {
          key: item.id.clone(),
          image_id: item.artwork_image_id.clone()?,
          size_class: ArtworkSizeClass::Card,
          derived: DerivedArtwork::default(),
        })
      })
      .collect::<Vec<_>>(),
    _ => Vec::new(),
  };
  surface.artwork.retain(&specs);
  Task::none()
}

fn begin_artwork_view(surface: &mut Surface) {
  surface.artwork.clear();
  surface.grid_viewport = None;
}

/// Browse leave hook, invoked by the top-level router when the destination
/// switches away from Library/Search: cancels in-flight page requests,
/// releases this view's image demand, and resets the browser.
pub(crate) fn leave_view(surface: &mut Surface) {
  begin_artwork_view(surface);
  if let Some(session) = surface.session.take() {
    session.close();
  }
  surface.projection = None;
  surface.view = LibraryBrowseView::Inactive;
  surface.alternate_scroll = None;
}

/// Browse portion of the router's connected-surface reset: cancels in-flight
/// page requests, drops the artwork cells, and resets the browser and view.
pub(crate) fn reset(surface: &mut Surface) {
  leave_view(surface);
}
