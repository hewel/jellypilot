//! Embedded-only presentation lifecycle and keyboard intent orchestration.

mod seek_preview;

pub(crate) use seek_preview::ImagePreview;

use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::SinkExt;
use iced::{event, keyboard, Event, Subscription, Task};
use jellypilot_core::config::AppMode;
use jellypilot_core::now_playing_adjustments::{Control, Input as AdjustmentInput};
use jellypilot_mpv::playback_session::{ControllerAcceptance, PlaybackIntent, StopCompletion};
use jellypilot_mpv::statistics::PlaybackStatistics;

use super::message::{Message as AppMessage, PlaybackMessage, ShellMessage};
use super::state::{Destination, State};

const IDLE: Duration = Duration::from_secs(3);
const DEADLINE_REFRESH: Duration = Duration::from_millis(250);
const FEEDBACK: Duration = Duration::from_millis(1200);

#[derive(Clone, Copy, Debug)]
pub enum FocusRegion {
  Back,
  Tools,
  Transport,
}

#[derive(Clone)]
pub enum Message {
  FocusChanged(FocusRegion, bool),
  PointerMoved {
    position: iced::Point,
    bounds: iced::Size,
    controls_height: f32,
  },
  PointerLeft,
  Back,
  SeekBy(f64),
  VolumeBy(f64),
  Timeline {
    generation: u64,
    action: iced::widget::timeline::Action,
  },
  SeekPreviewLoaded(seek_preview::Completion),
  DecodedPreviewReady,
  Wake(Instant),
  OptionsToggled,
  OptionsDismissed,
  VolumeToggled,
  VolumeDismissed,
  InformationToggled,
  InformationDismissed,
  InformationSampled {
    token: Instant,
    sample: Option<Box<PlaybackStatistics>>,
  },
  BufferSampled {
    token: Instant,
    ranges: Vec<(f64, f64)>,
  },
  ChaptersLoaded {
    generation: u64,
    chapters: Option<Arc<Vec<jellypilot_mpv::statistics::PlaybackChapter>>>,
  },
  QueueArtworkLoaded(super::artwork::ImageCompletion),
  QueueScrolled {
    epoch: u64,
    item_count: usize,
    top: bool,
    bottom: bool,
  },
}

impl std::fmt::Debug for Message {
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    formatter.write_str(match self {
      Self::FocusChanged(..) => "FocusChanged",
      Self::PointerMoved { .. } => "PointerMoved",
      Self::PointerLeft => "PointerLeft",
      Self::Back => "Back",
      Self::SeekBy(_) => "SeekBy",
      Self::VolumeBy(_) => "VolumeBy",
      Self::Timeline { .. } => "Timeline",
      Self::SeekPreviewLoaded(_) => "SeekPreviewLoaded([redacted])",
      Self::DecodedPreviewReady => "DecodedPreviewReady",
      Self::Wake(_) => "Wake",
      Self::OptionsToggled => "OptionsToggled",
      Self::OptionsDismissed => "OptionsDismissed",
      Self::VolumeToggled => "VolumeToggled",
      Self::VolumeDismissed => "VolumeDismissed",
      Self::InformationToggled => "InformationToggled",
      Self::InformationDismissed => "InformationDismissed",
      Self::InformationSampled { .. } => "InformationSampled([redacted])",
      Self::BufferSampled { .. } => "BufferSampled",
      Self::ChaptersLoaded { .. } => "ChaptersLoaded",
      Self::QueueArtworkLoaded(_) => "QueueArtworkLoaded([redacted])",
      Self::QueueScrolled { .. } => "QueueScrolled",
    })
  }
}

#[derive(Default)]
pub struct Surface {
  visible: bool,
  idle_deadline: Option<Instant>,
  minimal_deadline: Option<Instant>,
  paused: bool,
  pointer_regions: Option<(bool, bool)>,
  focused_regions: [bool; 3],
  back_visible: bool,
  back_deadline: Option<Instant>,
  cursor_visible: bool,
  cursor_deadline: Option<Instant>,
  feedback: Option<(String, Instant)>,
  seek_hover: Option<f64>,
  seek_preview: seek_preview::Surface,
  returning: bool,
  replacement_generation: u64,
  was_active: bool,
  options_open: bool,
  volume_open: bool,
  information_open: bool,
  information: Option<Box<PlaybackStatistics>>,
  information_failed: bool,
  buffered_ranges: Vec<(f64, f64)>,
  observation: Option<Observation>,
  queue_artwork: super::artwork::ImageCollection,
  queue_observed: bool,
  queue_scroll_edges: (bool, bool),
  /// Chapter metadata fetched once per media generation; `None` while the
  /// request is pending or was never issued, `Some` (possibly empty) once
  /// the reader answered for the current generation.
  chapters: Option<Arc<Vec<jellypilot_mpv::statistics::PlaybackChapter>>>,
  /// Chapter start times mirrored for the marker widget, which cannot see
  /// the MPV chapter type.
  chapter_times: Vec<f64>,
  /// Generation the outstanding chapter fetch belongs to.
  chapter_demand: Option<u64>,
  /// Real intro/credit intervals converted for the marker widget.
  intro_ranges: Vec<(f64, f64)>,
  queue_item_count: usize,
}

impl Surface {
  fn reveal_for_focus(&mut self, now: Instant) {
    self.visible = true;
    self.back_visible = true;
    self.minimal_deadline = None;
    self.pointer_regions = None;
    self.idle_deadline = Some(now + IDLE);
    self.back_deadline = Some(now + IDLE);
  }

  fn focus_held(&self) -> bool {
    self.focused_regions[FocusRegion::Back as usize]
      || self.focused_regions[FocusRegion::Transport as usize]
      || (self.focused_regions[FocusRegion::Tools as usize] && !self.information_open)
  }

  fn minimal_visible(&self) -> bool {
    !self.visible && (self.paused || self.minimal_deadline.is_some())
  }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct Observation {
  token: Instant,
  generation: u64,
  information: bool,
}

#[derive(Clone)]
struct ObservationSubscription {
  demand: Observation,
  controller: super::state::PlaybackControllerHandle,
}

impl Hash for ObservationSubscription {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.demand.hash(state);
    Arc::as_ptr(&self.controller).hash(state);
  }
}

#[derive(Clone)]
struct ChapterSubscription {
  generation: u64,
  controller: super::state::PlaybackControllerHandle,
}

impl Hash for ChapterSubscription {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.generation.hash(state);
    Arc::as_ptr(&self.controller).hash(state);
  }
}

pub(super) fn queue_artwork(state: &State) -> &super::artwork::ImageCollection {
  &state.shell.embedded_player.queue_artwork
}

pub(super) fn queue_scroll_edges(state: &State) -> (bool, bool) {
  state.shell.embedded_player.queue_scroll_edges
}

pub(super) fn observe_queue_image(
  state: &mut State,
  epoch: u64,
  spec: super::artwork::ImageSpec,
  priority: Option<super::artwork::ImagePriority>,
) -> Task<AppMessage> {
  if !active(state) || !state.shell.embedded_player.queue_observed {
    return Task::none();
  }
  let collection = &mut state.shell.embedded_player.queue_artwork;
  if epoch != collection.epoch() {
    return Task::none();
  }
  let Some(client) = state.kernel.client.as_ref() else {
    return Task::none();
  };
  collection.observe(
    state.kernel.request_gate.current_session(),
    spec,
    priority,
    Arc::clone(client),
    Arc::clone(&state.kernel.artwork_adapter),
    |completion| AppMessage::EmbeddedPlayer(Message::QueueArtworkLoaded(completion)),
  )
}

fn settle_information(
  surface: &mut Surface,
  token: Instant,
  sample: Option<Box<PlaybackStatistics>>,
) {
  if surface.information_open
    && surface
      .observation
      .is_some_and(|demand| demand.token == token && demand.information)
  {
    surface.buffered_ranges.clear();
    surface.information_failed = sample.is_none();
    surface.information = sample;
  }
}

pub(super) fn information_open(state: &State) -> bool {
  state.shell.embedded_player.information_open
}

pub(super) fn options_open(state: &State) -> bool {
  state.shell.embedded_player.options_open
}

pub(super) fn volume_open(state: &State) -> bool {
  state.shell.embedded_player.volume_open
}

pub(super) fn information(state: &State) -> Option<&PlaybackStatistics> {
  state.shell.embedded_player.information.as_deref()
}

pub(super) fn information_failed(state: &State) -> bool {
  state.shell.embedded_player.information_failed
}

pub(super) fn buffered_ranges(state: &State) -> &[(f64, f64)] {
  let surface = &state.shell.embedded_player;
  surface
    .information
    .as_ref()
    .map_or(surface.buffered_ranges.as_slice(), |information| {
      information.buffered_ranges.as_slice()
    })
}

fn surface_active(state: &State) -> bool {
  !super::pip::active(state)
    && state.shell.images_visible
    && state.shell.window_id.is_some()
    && state.playback.view.lifecycle.playback_active
    && (state.shell.destination == Destination::NowPlaying
      || state.shell.player_fullscreen
      || state.app_mode() == AppMode::ControlOnly)
}

pub(super) fn active(state: &State) -> bool {
  crate::embedded::enabled() && surface_active(state)
}

fn presentation_active(state: &State) -> bool {
  active(state) || (state.tv_mode() && super::tv::player::active(state))
}

fn menu_open(state: &State) -> bool {
  state.playback.audio_menu_open
    || state.playback.subtitle_menu_open
    || state.playback.queue_menu_open
    || state.playback.viewing_queue.open
    || state.playback.tools.open
}

pub(super) fn input_blocked(state: &State) -> bool {
  controls_blocked(state) || options_open(state) || volume_open(state)
}

/// Options may operate their own controls while blocking picture shortcuts.
pub(super) fn controls_blocked(state: &State) -> bool {
  state.shell.settings_open
    || state.shell.account_popover_open
    || state.shell.compact_search_open
    || state.settings.view.shortcut_capture.is_some()
    || state.playback.view.lifecycle.replacing
    || state.shell.embedded_player.returning
    || super::accounts::blocking_modal(&state.accounts)
    || state.kernel.sdk.content_mutations_blocked()
    || menu_open(state)
}

fn controls_visible_when(state: &State, embedded_active: bool) -> bool {
  !embedded_active || state.shell.embedded_player.visible || held(state)
}

fn minimal_visible_when(state: &State, embedded_active: bool) -> bool {
  !controls_visible_when(state, embedded_active) && state.shell.embedded_player.minimal_visible()
}

pub(super) fn controls_visible(state: &State) -> bool {
  controls_visible_when(state, active(state))
}

pub(super) fn minimal_visible(state: &State) -> bool {
  minimal_visible_when(state, active(state))
}

pub(super) fn back_visible(state: &State) -> bool {
  !active(state) || state.shell.embedded_player.back_visible || held(state)
}

pub(super) fn cursor_visible(state: &State) -> bool {
  !active(state) || state.shell.embedded_player.cursor_visible || held(state)
}

pub(super) fn feedback(state: &State) -> Option<String> {
  active(state)
    .then(|| {
      state
        .shell
        .embedded_player
        .feedback
        .as_ref()
        .map(|(text, _)| text.clone())
    })
    .flatten()
}

pub(super) fn seek_hover(state: &State) -> Option<f64> {
  state.shell.embedded_player.seek_hover
}

pub(super) fn seek_preview_frame(state: &State) -> Option<ImagePreview<'_>> {
  state.shell.embedded_player.seek_preview.frame()
}

pub(super) fn timeline_generation(state: &State) -> u64 {
  state
    .shell
    .embedded_player
    .seek_preview
    .interaction_generation
}

pub(super) fn is_seek_dragging(state: &State) -> bool {
  state.playback.adjustments.view().seek_dragging
}

pub(super) fn is_volume_dragging(state: &State) -> bool {
  state.playback.adjustments.view().volume_dragging
}

fn held(state: &State) -> bool {
  // Only interactions that genuinely need the controls keep them open: an
  // in-flight drag, keyboard focus, an open track/queue menu, or blocked input. Pausing, a
  // live skip prompt, and the Information panel stay visible on their own
  // without forcing the complete presentation.
  let adjustments = state.playback.adjustments.view();
  adjustments.seek_dragging
    || adjustments.volume_dragging
    || state.shell.embedded_player.focus_held()
    || input_blocked(state)
    || state.shell.embedded_player.returning
}

/// Reveal before focus traversal so logically hidden controls can receive Tab.
/// Playback keys retain their existing independent feedback and visibility.
pub(super) fn reveal_for_focus(state: &mut State) {
  if !active(state) || input_blocked(state) || information_open(state) {
    return;
  }
  state.shell.embedded_player.reveal_for_focus(Instant::now());
}

pub(super) fn reconcile(state: &mut State) {
  reconcile_with(state, crate::embedded::enabled(), Instant::now());
}

fn reconcile_with(state: &mut State, embedded_enabled: bool, now: Instant) {
  observe_replacement(
    &mut state.shell.embedded_player,
    state.playback.view.lifecycle.replacement_generation,
  );
  let embedded_active = embedded_enabled && surface_active(state);
  let active = embedded_active || (state.tv_mode() && super::tv::player::active(state));
  if !active || controls_blocked(state) || state.playback.view.now_playing.is_none() {
    state.shell.embedded_player.options_open = false;
    close_volume(state);
  }
  let settled = state.playback.view.lifecycle.settled;
  // The core adjustment state owns drag flags and desired targets; embedded
  // only reports whether its presentation is active and settled.
  let _ = super::playback::adjust(
    &mut state.playback,
    AdjustmentInput::Presentation { active, settled },
  );
  let held = held(state);
  let paused = state
    .playback
    .view
    .now_playing
    .as_ref()
    .is_some_and(|playing| playing.paused);
  reconcile_surface(&mut state.shell.embedded_player, active, held, paused, now);
  let blocked = state.shell.settings_open
    || state.shell.account_popover_open
    || super::accounts::blocking_modal(&state.accounts)
    || state.shell.quit_requested;
  if blocked || menu_open(state) || options_open(state) || volume_open(state) {
    state.shell.embedded_player.information_open = false;
    state.shell.embedded_player.information = None;
  }
  // Information keeps its statistics demand while the rest of the chrome is
  // allowed to auto-hide; buffer-only sampling follows either Complete or
  // Minimal timeline visibility on desktop.
  let timeline_visible = !state.tv_mode()
    && (controls_visible_when(state, embedded_active)
      || minimal_visible_when(state, embedded_active));
  let visible =
    active && (timeline_visible || state.shell.embedded_player.information_open) && !blocked;
  let generation = state.playback.view.lifecycle.replacement_generation;
  let replacing = state.playback.view.lifecycle.replacing;
  reconcile_observation(
    &mut state.shell.embedded_player,
    visible && !replacing,
    generation,
    now,
  );
  let surface = &mut state.shell.embedded_player;
  let queue_open = active && state.playback.queue_menu_open;
  let item_count = match &state.playback.queue {
    super::playback::QueueState::Ready(items) => items.len(),
    _ => 0,
  };
  reconcile_queue(surface, queue_open, queue_open && !blocked, item_count);
  reconcile_chapters(
    surface,
    active && !replacing && state.playback.view.now_playing.is_some(),
    generation,
  );
  sync_intro_ranges(surface, &state.playback.view.intro_ranges);
  state
    .image_diagnostics
    .record(surface.queue_artwork.take_summary());
  seek_preview::reconcile(state);
}

fn reconcile_queue(surface: &mut Surface, open: bool, observed: bool, item_count: usize) {
  if surface.queue_observed && !observed {
    surface.queue_artwork.clear();
  }
  if !open || surface.queue_item_count != item_count {
    // Fitting lists emit no on_scroll. Retain geometry across artwork refreshes,
    // but never carry overflow indicators into a new list or a reopened popup.
    surface.queue_scroll_edges = (false, false);
  }
  surface.queue_observed = observed;
  surface.queue_item_count = item_count;
}

fn observe_replacement(surface: &mut Surface, generation: u64) {
  if surface.replacement_generation != generation {
    surface.replacement_generation = generation;
    surface.returning = false;
    surface.feedback = None;
    surface.options_open = false;
    surface.volume_open = false;
    surface.information = None;
    surface.information_failed = false;
    surface.buffered_ranges.clear();
    surface.observation = None;
    surface.chapters = None;
    surface.chapter_times.clear();
    surface.chapter_demand = None;
    surface.intro_ranges.clear();
    surface.queue_artwork.clear();
  }
}

/// Chapter metadata is queried once per media generation, only while a real
/// item is playing and not mid-replacement. The demand survives until the
/// reader answers; a failed read still settles it so the timeline never
fn reconcile_chapters(surface: &mut Surface, needed: bool, generation: u64) {
  if !needed {
    surface.chapter_demand = None;
    return;
  }
  if surface.chapters.is_none() && surface.chapter_demand.is_none() {
    surface.chapter_demand = Some(generation);
  }
}

/// Mirrors the session's fetched intro/credit intervals into the marker
/// widget's plain pair form; empty while inactive, unfetched, or retired.
fn sync_intro_ranges(surface: &mut Surface, ranges: &[jellypilot_media_server::IntroSkipRange]) {
  let converted = ranges
    .iter()
    .map(|range| (range.start_seconds, range.end_seconds));
  if !surface.intro_ranges.iter().copied().eq(converted.clone()) {
    surface.intro_ranges.clear();
    surface.intro_ranges.extend(converted);
  }
}

pub(super) fn chapters(state: &State) -> Option<&[jellypilot_mpv::statistics::PlaybackChapter]> {
  state
    .shell
    .embedded_player
    .chapters
    .as_deref()
    .map(Vec::as_slice)
}

pub(super) fn chapter_times(state: &State) -> &[f64] {
  &state.shell.embedded_player.chapter_times
}

pub(super) fn intro_ranges(state: &State) -> &[(f64, f64)] {
  &state.shell.embedded_player.intro_ranges
}

fn reconcile_surface(surface: &mut Surface, active: bool, held: bool, paused: bool, now: Instant) {
  if !active {
    // Preview reconciliation still owns decoder retirement and the next window's generation.
    if surface.was_active {
      *surface = Surface {
        seek_preview: std::mem::take(&mut surface.seek_preview),
        ..Surface::default()
      };
    }
    return;
  }
  if !surface.was_active {
    surface.visible = true;
    surface.back_visible = true;
    surface.cursor_visible = true;
  }
  surface.was_active = true;
  if !held {
    if let Some((bottom, top)) = surface.pointer_regions {
      if !bottom {
        hide_controls(surface, now);
      }
      if !top {
        surface.back_visible = false;
        surface.back_deadline = None;
      }
    }
  }
  if held {
    surface.visible = true;
    surface.idle_deadline = None;
    surface.back_visible = true;
    surface.back_deadline = None;
    surface.cursor_visible = true;
    surface.cursor_deadline = None;
  } else if surface.visible && surface.idle_deadline.is_none() {
    surface.idle_deadline = Some(now + IDLE);
  }
  if !held && surface.back_visible && surface.back_deadline.is_none() {
    surface.back_deadline = Some(now + IDLE);
  }
  if !held && surface.cursor_visible && surface.cursor_deadline.is_none() {
    surface.cursor_deadline = Some(now + IDLE);
  }
  if surface.paused && !paused && !surface.visible {
    surface.minimal_deadline = Some(now + IDLE);
  }
  surface.paused = paused;
  if surface.visible || paused {
    surface.minimal_deadline = None;
  }
}

pub(super) fn subscription(state: &State) -> Subscription<AppMessage> {
  if !presentation_active(state) {
    return Subscription::none();
  }
  let surface = &state.shell.embedded_player;
  let deadline = surface
    .idle_deadline
    .into_iter()
    .chain(surface.back_deadline)
    .chain(surface.cursor_deadline)
    .chain(surface.minimal_deadline)
    .chain(surface.feedback.as_ref().map(|(_, deadline)| *deadline))
    .min();
  let wake = deadline
    .filter(|_| !state.tv_mode())
    .map_or_else(Subscription::none, |deadline| {
      Subscription::run_with(deadline, wake_stream)
    });
  let observation = match (surface.observation, state.playback.controller.as_ref()) {
    (Some(demand), Some(controller)) => Subscription::run_with(
      ObservationSubscription {
        demand,
        controller: Arc::clone(controller),
      },
      observation_stream,
    ),
    _ => Subscription::none(),
  };
  let chapters = match (surface.chapter_demand, state.playback.controller.as_ref()) {
    (Some(generation), Some(controller)) => Subscription::run_with(
      ChapterSubscription {
        generation,
        controller: Arc::clone(controller),
      },
      chapter_stream,
    ),
    _ => Subscription::none(),
  };
  Subscription::batch([
    wake,
    observation,
    chapters,
    seek_preview::subscription(state),
  ])
}

fn reconcile_observation(surface: &mut Surface, visible: bool, generation: u64, now: Instant) {
  if !visible {
    surface.observation = None;
    surface.buffered_ranges.clear();
    return;
  }
  if !surface.observation.is_some_and(|demand| {
    demand.generation == generation && demand.information == surface.information_open
  }) {
    surface.observation = Some(Observation {
      token: now,
      generation,
      information: surface.information_open,
    });
  }
}

fn observation_stream(
  subscription: &ObservationSubscription,
) -> impl iced::futures::Stream<Item = AppMessage> {
  let subscription = subscription.clone();
  iced::stream::channel(1, async move |mut output| {
    loop {
      // Only copy the read handle under the controller lock. Property sampling
      // must never hold up a seek, track change, stop, or account handoff.
      let reader = subscription.controller.lock().await.statistics_reader();
      let token = subscription.demand.token;
      let message = if subscription.demand.information {
        let sample = match reader {
          Some(reader) => reader.sample().await.ok().map(Box::new),
          None => None,
        };
        Message::InformationSampled { token, sample }
      } else {
        let ranges = match reader {
          Some(reader) => reader.buffered_ranges().await.unwrap_or_default(),
          None => Vec::new(),
        };
        Message::BufferSampled { token, ranges }
      };
      if output
        .send(AppMessage::EmbeddedPlayer(message))
        .await
        .is_err()
      {
        break;
      }
      tokio::time::sleep(Duration::from_secs(1)).await;
    }
  })
}

/// One chapter metadata read per demand generation. The stream stays alive
/// after answering so the subscription is not respawned into a second query;
/// `ChaptersLoaded` settles the demand and drops the stream.
fn chapter_stream(
  subscription: &ChapterSubscription,
) -> impl iced::futures::Stream<Item = AppMessage> {
  let subscription = subscription.clone();
  iced::stream::channel(1, async move |mut output| {
    let reader = subscription.controller.lock().await.statistics_reader();
    let chapters = match reader {
      Some(reader) => reader.chapters().await.ok().map(Arc::new),
      None => None,
    };
    let _ = output
      .send(AppMessage::EmbeddedPlayer(Message::ChaptersLoaded {
        generation: subscription.generation,
        chapters,
      }))
      .await;
    std::future::pending::<()>().await;
  })
}

pub(super) fn reserved_key(event: &Event) -> bool {
  let Event::Keyboard(keyboard::Event::KeyPressed {
    modified_key,
    modifiers,
    ..
  }) = event
  else {
    return false;
  };
  modifiers.is_empty()
    && matches!(
      modified_key.as_ref(),
      keyboard::Key::Named(
        keyboard::key::Named::ArrowLeft
          | keyboard::key::Named::ArrowRight
          | keyboard::key::Named::ArrowUp
          | keyboard::key::Named::ArrowDown
          | keyboard::key::Named::Space
          | keyboard::key::Named::Escape
      ) | keyboard::Key::Character("f" | "F")
    )
}

fn wake_stream(deadline: &Instant) -> impl iced::futures::Stream<Item = AppMessage> {
  let deadline = *deadline;
  iced::futures::stream::once(async move {
    tokio::time::sleep_until(deadline.into()).await;
    AppMessage::EmbeddedPlayer(Message::Wake(deadline))
  })
}

pub(super) fn keyboard(event: Event, status: event::Status) -> Option<AppMessage> {
  use keyboard::key::Named;

  if status == event::Status::Captured {
    return None;
  }
  let Event::Keyboard(keyboard::Event::KeyPressed {
    modified_key,
    modifiers,
    repeat,
    ..
  }) = event
  else {
    return None;
  };
  if !modifiers.is_empty() {
    return None;
  }
  let message = match modified_key.as_ref() {
    keyboard::Key::Named(Named::ArrowLeft) => Message::SeekBy(-5.0),
    keyboard::Key::Named(Named::ArrowRight) => Message::SeekBy(5.0),
    keyboard::Key::Named(Named::ArrowUp) => Message::VolumeBy(5.0),
    keyboard::Key::Named(Named::ArrowDown) => Message::VolumeBy(-5.0),
    keyboard::Key::Character("f" | "F") if !repeat => {
      return Some(AppMessage::Playback(PlaybackMessage::Intent(Box::new(
        PlaybackIntent::ToggleFullscreen,
      ))))
    }
    keyboard::Key::Named(Named::Space) if !repeat => {
      return Some(AppMessage::Playback(PlaybackMessage::Intent(Box::new(
        PlaybackIntent::TogglePaused,
      ))))
    }
    keyboard::Key::Named(Named::Escape) if !repeat => {
      return Some(AppMessage::Shell(ShellMessage::ExitPlayerFullscreen))
    }
    _ => return None,
  };
  Some(AppMessage::EmbeddedPlayer(message))
}

fn close_volume(state: &mut State) {
  if state.shell.embedded_player.volume_open {
    state.shell.embedded_player.volume_open = false;
    // A hidden popup cannot deliver the pointer release for its staged drag.
    // Preserve independent seeks and volume commands already sent to MPV.
    let _ = super::playback::adjust(
      &mut state.playback,
      AdjustmentInput::Cancel(Control::Volume),
    );
  }
}

pub(super) fn update(state: &mut State, message: Message) -> Task<AppMessage> {
  update_with(state, message, crate::embedded::enabled(), Instant::now())
}

fn update_with(
  state: &mut State,
  message: Message,
  embedded_enabled: bool,
  now: Instant,
) -> Task<AppMessage> {
  let embedded_active = embedded_enabled && surface_active(state);
  let presentation_active =
    embedded_active || (state.tv_mode() && super::tv::player::active(state));
  if !presentation_active && !matches!(message, Message::InformationDismissed) {
    return Task::none();
  }
  match message {
    Message::SeekPreviewLoaded(completion) => seek_preview::settle(state, completion),
    Message::DecodedPreviewReady => seek_preview::decoded_ready(state),
    Message::FocusChanged(region, focused) => {
      state.shell.embedded_player.focused_regions[region as usize] = focused;
    }
    Message::QueueScrolled {
      epoch,
      item_count,
      top,
      bottom,
    } => {
      let surface = &mut state.shell.embedded_player;
      if surface.queue_observed
        && surface.queue_artwork.epoch() == epoch
        && surface.queue_item_count == item_count
      {
        surface.queue_scroll_edges = (top, bottom);
      }
    }
    Message::QueueArtworkLoaded(completion) => {
      state
        .shell
        .embedded_player
        .queue_artwork
        .settle(state.kernel.request_gate.current_session(), completion);
    }
    Message::OptionsToggled => {
      if state.playback.view.busy
        || controls_blocked(state)
        || state.shell.quit_requested
        || state.playback.view.now_playing.is_none()
      {
        return Task::none();
      }
      state.shell.embedded_player.options_open = !options_open(state);
      close_volume(state);
    }
    Message::OptionsDismissed => {
      state.shell.embedded_player.options_open = false;
      state.playback.audio_menu_open = false;
    }
    Message::VolumeToggled => {
      if state.playback.view.busy || controls_blocked(state) || state.shell.quit_requested {
        return Task::none();
      }
      if volume_open(state) {
        close_volume(state);
      } else {
        state.shell.embedded_player.volume_open = true;
      }
      state.shell.embedded_player.options_open = false;
    }
    Message::VolumeDismissed => {
      close_volume(state);
    }
    Message::InformationToggled => {
      if state.playback.view.lifecycle.replacing || state.shell.quit_requested {
        return Task::none();
      }
      close_volume(state);
      let surface = &mut state.shell.embedded_player;
      surface.options_open = false;
      surface.information_open = !surface.information_open;
      surface.information = None;
      surface.information_failed = false;
      surface.observation = None;
      state.playback.audio_menu_open = false;
      state.playback.subtitle_menu_open = false;
      state.playback.queue_menu_open = false;
      state.playback.viewing_queue.open = false;
      super::playback::tools::close(&mut state.playback);
    }
    Message::InformationDismissed => {
      let surface = &mut state.shell.embedded_player;
      surface.information_open = false;
      surface.information = None;
      surface.information_failed = false;
      surface.observation = None;
    }
    Message::InformationSampled { token, sample } => {
      let surface = &mut state.shell.embedded_player;
      settle_information(surface, token, sample);
    }
    Message::BufferSampled { token, ranges } => {
      let surface = &mut state.shell.embedded_player;
      if surface
        .observation
        .is_some_and(|demand| demand.token == token && !demand.information)
      {
        surface.buffered_ranges = ranges;
      }
    }
    Message::ChaptersLoaded {
      generation,
      chapters,
    } => {
      let surface = &mut state.shell.embedded_player;
      if surface.chapter_demand == Some(generation) {
        surface.chapter_demand = None;
      }
      // Late replies for a replaced media generation are dropped, never
      // stored against the new item.
      if surface.replacement_generation == generation {
        if let Some(chapters) = chapters {
          surface.chapter_times = chapters
            .iter()
            .map(|chapter| chapter.time_seconds)
            .collect();
          surface.chapters = Some(chapters);
        } else {
          surface.chapters = Some(Arc::new(Vec::new()));
        }
      }
    }
    Message::PointerMoved {
      position,
      bounds,
      controls_height,
    } => {
      pointer_moved(
        &mut state.shell.embedded_player,
        position,
        bounds,
        controls_height,
        now,
      );
    }
    Message::PointerLeft => pointer_left(&mut state.shell.embedded_player, now),
    Message::Timeline { generation, action } => {
      use iced::widget::timeline::Action;
      seek_preview::reconcile(state);
      if generation != timeline_generation(state) {
        return Task::none();
      }
      if matches!(action, Action::Cancel) {
        let _ =
          super::playback::adjust(&mut state.playback, AdjustmentInput::Cancel(Control::Seek));
        state.shell.embedded_player.seek_hover = None;
        return Task::none();
      }
      if !embedded_active
        || !controls_visible_when(state, embedded_active)
        || input_blocked(state)
        || state.playback.view.lifecycle.replacing
      {
        return Task::none();
      }
      match action {
        Action::Hover(position) => {
          state.shell.embedded_player.seek_hover = position.filter(|value| value.is_finite());
          if position.is_some() {
            state.shell.embedded_player.visible = true;
            state.shell.embedded_player.idle_deadline = Some(now + IDLE);
          }
        }
        Action::Preview(position) if state.playback.view.tools.seekable => {
          state.shell.embedded_player.seek_hover = position.is_finite().then_some(position);
          let task = if !is_seek_dragging(state) {
            super::playback::update(
              &mut state.playback,
              &mut state.kernel,
              state.shell.quit_requested,
              PlaybackMessage::SeekDragStarted,
            )
            .task
          } else {
            Task::none()
          };
          let _ = super::playback::adjust(
            &mut state.playback,
            AdjustmentInput::Preview(Control::Seek, position),
          );
          return task;
        }
        Action::Preview(position) => {
          // A nonseekable stream still previews time under pointer/touch input,
          // but never creates a seek draft or admits decoder work.
          state.shell.embedded_player.seek_hover = position.is_finite().then_some(position);
        }
        Action::Commit(position) if state.playback.view.tools.seekable => {
          state.shell.embedded_player.seek_hover = None;
          let message = if is_seek_dragging(state) {
            let _ = super::playback::adjust(
              &mut state.playback,
              AdjustmentInput::Preview(Control::Seek, position),
            );
            PlaybackMessage::SeekReleased
          } else {
            PlaybackMessage::SeekAdjusted(position)
          };
          return super::playback::update(
            &mut state.playback,
            &mut state.kernel,
            state.shell.quit_requested,
            message,
          )
          .task;
        }
        _ => {}
      }
    }
    Message::Wake(deadline) => {
      let held = held(state);
      expire(&mut state.shell.embedded_player, deadline, now, held);
    }
    Message::Back => {
      if input_blocked(state) || state.shell.embedded_player.returning {
        return Task::none();
      }
      let update = dispatch(state, PlaybackIntent::Stop);
      observe_replacement(
        &mut state.shell.embedded_player,
        state.playback.view.lifecycle.replacement_generation,
      );
      state.shell.embedded_player.returning = update.transition.replacement_accepted;
      return update.task;
    }
    Message::SeekBy(delta) | Message::VolumeBy(delta) => {
      if input_blocked(state) || state.playback.view.now_playing.is_none() {
        return Task::none();
      }
      let control = if matches!(message, Message::SeekBy(_)) {
        Control::Seek
      } else {
        Control::Volume
      };
      let Some(intent) =
        super::playback::adjust(&mut state.playback, AdjustmentInput::Step(control, delta))
      else {
        return Task::none();
      };
      let text = match intent {
        PlaybackIntent::Seek(position) => format!(
          "{:+.0} s · {}:{:02}",
          delta,
          position as u64 / 60,
          position as u64 % 60
        ),
        PlaybackIntent::SetVolume(volume) => format!("{volume:.0}%"),
        _ => return Task::none(),
      };
      state.shell.embedded_player.feedback = Some((text, now + FEEDBACK));
      return dispatch(state, intent).task;
    }
  }
  Task::none()
}

fn refresh_deadline(slot: &mut Option<Instant>, now: Instant) {
  let next = now + IDLE;
  if slot.is_none_or(|current| next.saturating_duration_since(current) >= DEADLINE_REFRESH) {
    *slot = Some(next);
  }
}

fn pointer_moved(
  surface: &mut Surface,
  position: iced::Point,
  bounds: iced::Size,
  controls_height: f32,
  now: Instant,
) {
  if !iced::Rectangle::with_size(bounds).contains(position) {
    pointer_left(surface, now);
    return;
  }
  surface.cursor_visible = true;
  refresh_deadline(&mut surface.cursor_deadline, now);
  let bottom = position.y >= (bounds.height - controls_height).max(0.0);
  let top = position.y <= 100.0 && (position.x <= 112.0 || position.x >= bounds.width - 144.0);
  if !bottom
    && !top
    && surface
      .pointer_regions
      .is_some_and(|(bottom, top)| bottom || top)
  {
    surface.minimal_deadline = Some(now + IDLE);
  }
  surface.pointer_regions = Some((bottom, top));
  if bottom {
    surface.visible = true;
    refresh_deadline(&mut surface.idle_deadline, now);
    surface.minimal_deadline = None;
  } else {
    hide_controls(surface, now);
  }
  surface.back_visible = top;
  if top {
    refresh_deadline(&mut surface.back_deadline, now);
  } else {
    surface.back_deadline = None;
  }
}

fn pointer_left(surface: &mut Surface, now: Instant) {
  if surface
    .pointer_regions
    .is_some_and(|(bottom, top)| bottom || top)
  {
    surface.minimal_deadline = Some(now + IDLE);
  }
  surface.pointer_regions = Some((false, false));
  hide_controls(surface, now);
  surface.back_visible = false;
  surface.back_deadline = None;
  surface.cursor_visible = false;
  surface.cursor_deadline = None;
}

fn hide_controls(surface: &mut Surface, now: Instant) {
  if surface.visible {
    surface.minimal_deadline = Some(now + IDLE);
  }
  surface.visible = false;
  surface.idle_deadline = None;
  surface.seek_hover = None;
}

fn dispatch(state: &mut State, intent: PlaybackIntent) -> super::playback::PlaybackUpdate {
  super::playback::update(
    &mut state.playback,
    &mut state.kernel,
    state.shell.quit_requested,
    PlaybackMessage::Intent(Box::new(intent)),
  )
}

/// Navigation consumes the session's accepted outcome, never a raw controller message.
pub(super) fn after_playback(state: &mut State, acceptance: ControllerAcceptance) -> bool {
  if !crate::embedded::enabled() && !state.tv_mode() {
    return false;
  }
  let surface = &mut state.shell.embedded_player;
  observe_replacement(
    surface,
    state.playback.view.lifecycle.replacement_generation,
  );
  let stop = match acceptance {
    ControllerAcceptance::Applied { stop } => stop,
    _ => None,
  };
  stop_return(surface, stop)
}

fn stop_return(surface: &mut Surface, stop: Option<StopCompletion>) -> bool {
  stop.is_some_and(|outcome| {
    std::mem::take(&mut surface.returning) && outcome == StopCompletion::Succeeded
  })
}

pub(super) fn return_to_source(state: &mut State) -> Task<AppMessage> {
  let fullscreen = super::shell::exit_player_fullscreen(state);
  if state.full.is_some() && state.shell.destination == Destination::NowPlaying {
    Task::batch([fullscreen, super::shell::navigate_back(state)])
  } else {
    fullscreen
  }
}

fn expire(surface: &mut Surface, deadline: Instant, now: Instant, held: bool) {
  if surface.idle_deadline == Some(deadline) && now >= deadline && !held {
    hide_controls(surface, now);
  }
  if surface.back_deadline == Some(deadline) && now >= deadline && !held {
    surface.back_visible = false;
    surface.back_deadline = None;
  }
  if surface.minimal_deadline == Some(deadline) && now >= deadline && !held {
    surface.minimal_deadline = None;
  }
  if surface.cursor_deadline == Some(deadline) && now >= deadline && !held {
    surface.cursor_visible = false;
    surface.cursor_deadline = None;
  }
  if surface
    .feedback
    .as_ref()
    .is_some_and(|(_, expires)| *expires <= now)
  {
    surface.feedback = None;
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use event::Status::{Captured, Ignored};
  use keyboard::key::Named;
  use keyboard::Key;

  fn key(key: Key, repeat: bool) -> Event {
    let physical_key = keyboard::key::Physical::Code(keyboard::key::Code::KeyA);
    Event::Keyboard(keyboard::Event::KeyPressed {
      modified_key: key.clone(),
      key,
      physical_key,
      location: keyboard::Location::Standard,
      modifiers: keyboard::Modifiers::NONE,
      text: None,
      repeat,
    })
  }

  fn fire(s: &mut State, m: AppMessage) {
    drop(crate::app::update::update(s, m));
  }

  #[test]
  fn embedded_keyboard_overlays_and_visibility_follow_public_messages() {
    let right = key(Key::Named(Named::ArrowRight), true);
    assert!(keyboard(right.clone(), Captured).is_none());
    let seek = keyboard(right, Ignored);
    assert!(matches!(
      seek,
      Some(AppMessage::EmbeddedPlayer(Message::SeekBy(5.0)))
    ));
    let f = keyboard(key(Key::Character("f".into()), false), Ignored);
    assert!(matches!(
      f,
      Some(AppMessage::Playback(PlaybackMessage::Intent(i)))
        if matches!(*i, PlaybackIntent::ToggleFullscreen)
    ));
    assert!(keyboard(key(Key::Character("f".into()), true), Ignored).is_none());
    assert!(keyboard(key(Key::Named(Named::Space), true), Ignored).is_none());

    let mut s = crate::app::update::tests::active_intro_prompt_state();
    s.shell.ui_mode = jellypilot_core::config::UiMode::Tv;
    s.shell.window_id = Some(iced::window::Id::unique());
    (s.shell.images_visible, s.shell.destination) = (true, Destination::NowPlaying);
    reconcile(&mut s);

    fire(&mut s, AppMessage::EmbeddedPlayer(Message::OptionsToggled));
    assert!(options_open(&s) && input_blocked(&s) && !controls_blocked(&s));
    fire(&mut s, AppMessage::EmbeddedPlayer(Message::VolumeToggled));
    assert!(!options_open(&s) && volume_open(&s) && input_blocked(&s));

    for m in [
      PlaybackMessage::SeekDragStarted,
      PlaybackMessage::SeekChanged(30.0),
      PlaybackMessage::VolumeDragStarted,
      PlaybackMessage::VolumeChanged(50.0),
    ] {
      fire(&mut s, AppMessage::Playback(m));
    }
    fire(&mut s, AppMessage::EmbeddedPlayer(Message::VolumeDismissed));
    let adj = s.playback.adjustments.view();
    assert!(!volume_open(&s) && adj.volume_preview.is_none());
    assert!(adj.seek_dragging && adj.seek_preview == Some(30.0));

    fire(
      &mut s,
      AppMessage::EmbeddedPlayer(Message::InformationToggled),
    );
    assert!(information_open(&s) && !options_open(&s) && !volume_open(&s));
    fire(
      &mut s,
      AppMessage::EmbeddedPlayer(Message::InformationDismissed),
    );
    assert!(!information_open(&s));
  }

  fn desktop_embedded_state() -> State {
    let mut s = crate::app::update::tests::active_intro_prompt_state();
    s.shell.window_id = Some(iced::window::Id::unique());
    s.shell.images_visible = true;
    s.shell.destination = Destination::NowPlaying;
    assert!(!s.tv_mode());
    assert!(surface_active(&s));
    s
  }

  #[test]
  fn complete_to_minimal_and_back_preserves_buffer_observation_without_churn() {
    let mut s = desktop_embedded_state();
    let t0 = Instant::now();
    reconcile_with(&mut s, true, t0);
    assert!(controls_visible_when(&s, true));
    assert!(!minimal_visible_when(&s, true));
    let initial = s
      .shell
      .embedded_player
      .observation
      .expect("Complete chrome should start buffer observation");
    assert!(!initial.information);
    assert_eq!(initial.token, t0);
    assert_eq!(
      initial.generation,
      s.playback.view.lifecycle.replacement_generation
    );

    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: initial.token,
        ranges: vec![(0.0, 45.0), (60.0, 90.0)],
      },
      true,
      t0,
    ));
    assert_eq!(buffered_ranges(&s), &[(0.0, 45.0), (60.0, 90.0)]);

    // Expire Complete controls into Minimal; observation and samples must stay intact.
    let idle_deadline = s
      .shell
      .embedded_player
      .idle_deadline
      .expect("Complete chrome should arm idle hide timer");
    let t1 = t0 + IDLE;
    drop(update_with(&mut s, Message::Wake(idle_deadline), true, t1));
    reconcile_with(&mut s, true, t1);
    assert!(!controls_visible_when(&s, true));
    assert!(minimal_visible_when(&s, true));
    assert_eq!(s.shell.embedded_player.observation, Some(initial));
    assert_eq!(buffered_ranges(&s), &[(0.0, 45.0), (60.0, 90.0)]);

    // Ongoing samples continue updating while Minimal is visible.
    let t1_sample = t1 + Duration::from_secs(1);
    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: initial.token,
        ranges: vec![(0.0, 55.0)],
      },
      true,
      t1_sample,
    ));
    assert_eq!(buffered_ranges(&s), &[(0.0, 55.0)]);

    // Returning from Minimal to Complete keeps the same observation token.
    let t2 = t1 + Duration::from_secs(2);
    drop(update_with(
      &mut s,
      Message::PointerMoved {
        position: iced::Point::new(100.0, 680.0),
        bounds: iced::Size::new(1280.0, 720.0),
        controls_height: 120.0,
      },
      true,
      t2,
    ));
    reconcile_with(&mut s, true, t2);
    assert!(controls_visible_when(&s, true));
    assert!(!minimal_visible_when(&s, true));
    assert_eq!(s.shell.embedded_player.observation, Some(initial));
    assert_eq!(buffered_ranges(&s), &[(0.0, 55.0)]);

    // Leaving the window enters Minimal immediately without token churn or clearing.
    let t3 = t2 + Duration::from_secs(1);
    drop(update_with(&mut s, Message::PointerLeft, true, t3));
    reconcile_with(&mut s, true, t3);
    assert!(!controls_visible_when(&s, true));
    assert!(minimal_visible_when(&s, true));
    assert_eq!(s.shell.embedded_player.observation, Some(initial));
    assert_eq!(buffered_ranges(&s), &[(0.0, 55.0)]);
  }

  #[test]
  fn minimal_to_hidden_stops_observation_and_clears_buffered_ranges() {
    let mut s = desktop_embedded_state();
    let t0 = Instant::now();
    reconcile_with(&mut s, true, t0);
    let initial = s.shell.embedded_player.observation.unwrap();
    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: initial.token,
        ranges: vec![(0.0, 40.0)],
      },
      true,
      t0,
    ));

    let idle_deadline = s.shell.embedded_player.idle_deadline.unwrap();
    let t1 = t0 + IDLE;
    drop(update_with(&mut s, Message::Wake(idle_deadline), true, t1));
    reconcile_with(&mut s, true, t1);
    assert!(minimal_visible_when(&s, true));
    assert_eq!(s.shell.embedded_player.observation, Some(initial));
    assert_eq!(buffered_ranges(&s), &[(0.0, 40.0)]);

    let minimal_deadline = s
      .shell
      .embedded_player
      .minimal_deadline
      .expect("playing Minimal chrome should arm its hide timer");
    let t2 = t1 + IDLE;
    drop(update_with(
      &mut s,
      Message::Wake(minimal_deadline),
      true,
      t2,
    ));
    reconcile_with(&mut s, true, t2);
    assert!(!controls_visible_when(&s, true));
    assert!(!minimal_visible_when(&s, true));
    assert!(s.shell.embedded_player.observation.is_none());
    assert!(buffered_ranges(&s).is_empty());

    // Late samples arriving after Minimal hides are ignored.
    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: initial.token,
        ranges: vec![(0.0, 50.0)],
      },
      true,
      t2,
    ));
    assert!(buffered_ranges(&s).is_empty());
  }

  #[test]
  fn paused_keeps_minimal_visible_and_preserves_buffer_observation() {
    let mut s = desktop_embedded_state();
    let t0 = Instant::now();
    reconcile_with(&mut s, true, t0);
    let initial = s.shell.embedded_player.observation.unwrap();
    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: initial.token,
        ranges: vec![(0.0, 35.0)],
      },
      true,
      t0,
    ));

    s.playback.view.now_playing.as_mut().unwrap().paused = true;
    reconcile_with(&mut s, true, t0);

    let idle_deadline = s.shell.embedded_player.idle_deadline.unwrap();
    let t1 = t0 + IDLE;
    drop(update_with(&mut s, Message::Wake(idle_deadline), true, t1));
    reconcile_with(&mut s, true, t1);
    assert!(!controls_visible_when(&s, true));
    assert!(minimal_visible_when(&s, true));
    assert!(s.shell.embedded_player.minimal_deadline.is_none());
    assert_eq!(s.shell.embedded_player.observation, Some(initial));
    assert_eq!(buffered_ranges(&s), &[(0.0, 35.0)]);

    // Staying paused well past IDLE keeps Minimal and buffer observation alive.
    let t2 = t1 + Duration::from_secs(30);
    reconcile_with(&mut s, true, t2);
    assert!(minimal_visible_when(&s, true));
    assert_eq!(s.shell.embedded_player.observation, Some(initial));
    assert_eq!(buffered_ranges(&s), &[(0.0, 35.0)]);

    // Resuming arms a fresh Minimal timer without churning the observation.
    s.playback.view.now_playing.as_mut().unwrap().paused = false;
    let t3 = t2 + Duration::from_secs(1);
    reconcile_with(&mut s, true, t3);
    assert!(minimal_visible_when(&s, true));
    let minimal_deadline = s.shell.embedded_player.minimal_deadline.unwrap();
    assert_eq!(s.shell.embedded_player.observation, Some(initial));
    assert_eq!(buffered_ranges(&s), &[(0.0, 35.0)]);

    let t4 = t3 + IDLE;
    drop(update_with(
      &mut s,
      Message::Wake(minimal_deadline),
      true,
      t4,
    ));
    reconcile_with(&mut s, true, t4);
    assert!(!minimal_visible_when(&s, true));
    assert!(s.shell.embedded_player.observation.is_none());
    assert!(buffered_ranges(&s).is_empty());
  }

  #[test]
  fn replacement_and_blocking_modal_clear_buffered_ranges_and_reject_stale_samples() {
    let mut s = desktop_embedded_state();
    let t0 = Instant::now();
    reconcile_with(&mut s, true, t0);
    let obs_initial = s.shell.embedded_player.observation.unwrap();
    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: obs_initial.token,
        ranges: vec![(0.0, 42.0)],
      },
      true,
      t0,
    ));
    assert_eq!(buffered_ranges(&s), &[(0.0, 42.0)]);

    // Enter Minimal, then open a blocking account modal: observation stops and ranges clear.
    let idle_deadline = s.shell.embedded_player.idle_deadline.unwrap();
    let t1 = t0 + IDLE;
    drop(update_with(&mut s, Message::Wake(idle_deadline), true, t1));
    reconcile_with(&mut s, true, t1);
    assert!(minimal_visible_when(&s, true));
    assert_eq!(buffered_ranges(&s), &[(0.0, 42.0)]);

    s.accounts.add_account = Some(super::super::login::CandidateSurface::new(
      s.kernel.settings.snapshot(),
      1,
    ));
    assert!(super::super::accounts::blocking_modal(&s.accounts));
    reconcile_with(&mut s, true, t1);
    assert!(s.shell.embedded_player.observation.is_none());
    assert!(buffered_ranges(&s).is_empty());
    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: obs_initial.token,
        ranges: vec![(0.0, 88.0)],
      },
      true,
      t1,
    ));
    assert!(buffered_ranges(&s).is_empty());

    // Closing the modal resumes observation with a fresh token and accepts samples.
    s.accounts.add_account = None;
    let t2 = t1 + Duration::from_secs(1);
    reconcile_with(&mut s, true, t2);
    let obs_before_replace = s.shell.embedded_player.observation.unwrap();
    assert_ne!(obs_before_replace.token, obs_initial.token);
    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: obs_before_replace.token,
        ranges: vec![(0.0, 60.0)],
      },
      true,
      t2,
    ));
    assert_eq!(buffered_ranges(&s), &[(0.0, 60.0)]);

    // Starting media replacement clears buffered ranges and stops observation while replacing.
    let t3 = t2 + Duration::from_secs(1);
    s.playback.view.lifecycle.replacement_generation += 1;
    s.playback.view.lifecycle.replacing = true;
    reconcile_with(&mut s, true, t3);
    assert!(s.shell.embedded_player.observation.is_none());
    assert!(buffered_ranges(&s).is_empty());
    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: obs_before_replace.token,
        ranges: vec![(0.0, 99.0)],
      },
      true,
      t3,
    ));
    assert!(buffered_ranges(&s).is_empty());

    // Once replacement settles on the new generation, stale samples from the old
    // generation are still rejected while samples for the new generation apply.
    let t4 = t3 + Duration::from_secs(1);
    s.playback.view.lifecycle.replacing = false;
    reconcile_with(&mut s, true, t4);
    let obs_after_replace = s.shell.embedded_player.observation.unwrap();
    assert_eq!(
      obs_after_replace.generation,
      obs_before_replace.generation + 1
    );
    assert_ne!(obs_after_replace.token, obs_before_replace.token);
    assert!(buffered_ranges(&s).is_empty());

    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: obs_before_replace.token,
        ranges: vec![(0.0, 99.0)],
      },
      true,
      t4,
    ));
    assert!(buffered_ranges(&s).is_empty());

    drop(update_with(
      &mut s,
      Message::BufferSampled {
        token: obs_after_replace.token,
        ranges: vec![(0.0, 18.0)],
      },
      true,
      t4,
    ));
    assert_eq!(buffered_ranges(&s), &[(0.0, 18.0)]);
  }
}
