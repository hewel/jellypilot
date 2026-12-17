//! Framework-independent external MPV playback for the native GTK shell.

mod preview;
pub use preview::{PlaybackPreviewIdentity, PlaybackPreviewSource};
pub mod tools;
use preview::PreviewMedia;
use tools::{PlaybackToolsView, SubtitleRole};

use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::playback_session::{ControllerCommand, ControllerSettlement};
use crate::MpvError;
use crate::{
  collect_player_state_sample, find_mpv, has_mpv_option, statistics::StatisticsReader, MpvClient,
  MpvEvent, PlayerState, PropertyValue,
};
use jellypilot_core::audio_tracks::{
  AudioTrackKey, AudioTrackPreference, AudioTrackStore, SubtitleTrackPreference,
};
use jellypilot_core::volume_memory::{SeasonVolumeKey, SeasonVolumeStore};
use jellypilot_media_server::{
  ticks_to_seconds, JellyfinClient, MediaItem, MediaStream, VideoItemDetail, VideoLibraryItem,
};
use jellypilot_sdk::playback::{
  checked_seconds_to_ticks, item_title, passive_progress_report_due, prepare_media,
  reporting_succeeded_with_timeout, volume_level, PreparationPreferences, PreparationRequest,
  PASSIVE_PROGRESS_REPORT_INTERVAL, PLAYBACK_REPORT_TIMEOUT,
};
pub use jellypilot_sdk::playback::{
  AuthenticatedUrl, ExternalSubtitle, JellyfinPlaybackServer, PlaybackError, PlaybackReport,
  PlaybackResolution, PlaybackResolutionRequest, PlaybackSelection, PlaybackServer,
  PlaybackServerFuture, PlaybackStartPosition, PlaybackStopReport,
};

const DIRECT_PLAYBACK_CACHE_OPTIONS: [(&str, &str); 8] = [
  ("cache", "cache=yes"),
  ("cache-on-disk", "cache-on-disk=yes"),
  ("demuxer-max-bytes", "demuxer-max-bytes=256MiB"),
  ("demuxer-max-back-bytes", "demuxer-max-back-bytes=128MiB"),
  ("demuxer-seekable-cache", "demuxer-seekable-cache=yes"),
  ("cache-pause", "cache-pause=yes"),
  ("cache-pause-initial", "cache-pause-initial=yes"),
  ("cache-pause-wait", "cache-pause-wait=1.5"),
];
const MPV_FILE_LOAD_TIMEOUT: Duration = Duration::from_secs(15);

/// MPV process settings used when constructing a playback controller.
#[derive(Default)]
pub struct PlaybackControllerConfig {
  mpv_path: Option<PathBuf>,
  extra_args: Vec<String>,
  demuxer_cache_dir: Option<PathBuf>,
  volume_memory_disabled: bool,
  embedded_ipc: Option<PathBuf>,
  embedded_preferences: Vec<String>,
  original_audio_enabled: bool,
  subtitle_languages: Vec<String>,
  progress_report_interval: Option<Duration>,
}

impl PlaybackControllerConfig {
  /// Apply supported decoder/cache preferences when the embedded host loads its next file.
  ///
  /// Only the generated `--hwdec=auto-safe|no` and supported cache-size arguments
  /// are accepted. Process arguments and comma-separated values never become load options.
  #[must_use]
  pub fn with_embedded_preferences(mut self, args: &[String]) -> Self {
    self.embedded_preferences = per_file_preferences(args);
    self
  }

  /// Passive progress cadence; transport changes and stopping still report immediately.
  #[must_use]
  pub fn with_progress_report_interval(mut self, interval: Duration) -> Self {
    self.progress_report_interval =
      Some(interval.clamp(Duration::from_secs(1), Duration::from_secs(60)));
    self
  }

  /// Use the application's already-initialized embedded host.
  #[must_use]
  pub fn with_embedded_ipc(mut self, path: PathBuf) -> Self {
    self.embedded_ipc = Some(path);
    self
  }

  /// Enable per-season volume restoration and capture without changing current volume.
  #[must_use]
  pub fn with_volume_memory_enabled(mut self, enabled: bool) -> Self {
    self.volume_memory_disabled = !enabled;
    self
  }

  /// Automatically select the original-language audio track when playback starts.
  #[must_use]
  pub fn with_original_audio_enabled(mut self, enabled: bool) -> Self {
    self.original_audio_enabled = enabled;
    self
  }

  /// Preferred subtitle languages tried in order when no per-series choice exists.
  #[must_use]
  pub fn with_subtitle_languages(mut self, languages: Vec<String>) -> Self {
    self.subtitle_languages = languages;
    self
  }

  /// Use an explicit MPV executable instead of PATH discovery.
  #[must_use]
  pub fn with_mpv_path(mut self, mpv_path: PathBuf) -> Self {
    self.mpv_path = Some(mpv_path);
    self
  }

  /// Pass additional process arguments to MPV.
  #[must_use]
  pub fn with_extra_args(mut self, extra_args: Vec<String>) -> Self {
    self.extra_args = extra_args;
    self
  }

  /// Put MPV's temporary demuxer cache under the application cache directory.
  #[must_use]
  pub fn with_demuxer_cache_dir(mut self, demuxer_cache_dir: PathBuf) -> Self {
    self.demuxer_cache_dir = Some(demuxer_cache_dir);
    self
  }
}

/// An item accepted by the playback controller.
#[derive(Debug, Clone)]
pub enum Playable {
  Library(VideoLibraryItem),
  Detail(VideoItemDetail),
  Media(MediaItem),
}

impl Playable {
  #[must_use]
  pub fn item_id(&self) -> &str {
    match self {
      Self::Library(item) => &item.id,
      Self::Detail(item) => &item.id,
      Self::Media(item) => &item.id,
    }
  }

  /// Artwork image for the player bar: the series poster when present, the
  /// item's own artwork otherwise. Bare media items carry no image reference.
  #[must_use]
  pub fn image_id(&self) -> Option<&str> {
    match self {
      Self::Library(item) => item
        .series_poster_image_id
        .as_deref()
        .or(item.artwork_image_id.as_deref()),
      Self::Detail(item) => item
        .series_poster_image_id
        .as_deref()
        .or(item.artwork_image_id.as_deref()),
      Self::Media(_) => None,
    }
  }
}

/// Enriches a bare media-item playable with the fully resolved adjacent
/// playable when the same item was already looked up in either direction.
#[must_use]
pub fn rich_playable(adjacent: &[Option<Playable>; 2], item: &Playable) -> Playable {
  let Playable::Media(media) = item else {
    return item.clone();
  };
  adjacent
    .iter()
    .flatten()
    .find(|playable| playable.item_id() == media.id)
    .cloned()
    .unwrap_or_else(|| item.clone())
}

impl From<VideoLibraryItem> for Playable {
  fn from(item: VideoLibraryItem) -> Self {
    Self::Library(item)
  }
}

impl From<VideoItemDetail> for Playable {
  fn from(item: VideoItemDetail) -> Self {
    Self::Detail(item)
  }
}

impl From<MediaItem> for Playable {
  fn from(item: MediaItem) -> Self {
    Self::Media(item)
  }
}

/// Reconstructs the media-server item needed for adjacent episode lookup.
#[must_use]
pub fn media_item_from_playable(item: &Playable) -> MediaItem {
  match item {
    Playable::Library(item) => MediaItem {
      id: item.id.clone(),
      name: item.name.clone(),
      item_type: item.item_type.clone(),
      series_id: item.series_id.clone(),
      series_name: item.series_name.clone(),
      season_name: None,
      index_number: item.episode_number,
      parent_index_number: item.season_number,
      run_time_ticks: crate::player::runtime_seconds_to_ticks(item.runtime_seconds),
      overview: item.overview.clone(),
      series_primary_image_tag: None,
    },
    Playable::Detail(item) => MediaItem {
      id: item.id.clone(),
      name: item.name.clone(),
      item_type: item.item_type.clone(),
      series_id: item.series_id.clone(),
      series_name: item.series_name.clone(),
      season_name: None,
      index_number: item.episode_number,
      parent_index_number: item.season_number,
      run_time_ticks: crate::player::runtime_seconds_to_ticks(item.runtime_seconds),
      overview: item.overview.clone(),
      series_primary_image_tag: None,
    },
    Playable::Media(item) => item.clone(),
  }
}

/// Track metadata read from MPV's authoritative track-list property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackInfo {
  pub id: i64,
  pub track_type: String,
  pub title: Option<String>,
  pub language: Option<String>,
  pub selected: bool,
  pub codec: Option<String>,
  pub subtitle_role: Option<SubtitleRole>,
  /// Provider media-stream index corresponding to this MPV track, when known.
  pub provider_index: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MpvSubtitleSelection {
  Track(i64),
  Value(&'static str),
}

fn mpv_subtitle_selection(id: Option<i64>) -> MpvSubtitleSelection {
  match id {
    Some(id) if id >= 0 => MpvSubtitleSelection::Track(id),
    Some(_) | None => MpvSubtitleSelection::Value("no"),
  }
}

/// Token-free metadata suitable for a Now Playing view.
#[derive(Debug, Clone, PartialEq)]
pub struct NowPlayingItem {
  pub item_id: String,
  pub title: String,
  pub item_type: String,
  /// Parent series for episodes; absent for movies and unresolved items.
  pub series_id: Option<String>,
  pub runtime_seconds: Option<f64>,
  pub start_position_seconds: f64,
  pub play_method: String,
  /// Original audio language of the playing item when known (Jellyfin only).
  pub original_language: Option<String>,
}

/// Current item metadata plus the authoritative MPV transport state.
#[derive(Debug, Clone)]
pub struct PlaybackSnapshot {
  pub now_playing: Option<NowPlayingItem>,
  pub transport: PlayerState,
  pub tools: PlaybackToolsView,
}

/// Non-fatal work that could not be completed after media started playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackWarning {
  PreviousPlaybackStopNotReported,
  PlaybackStartNotReported,
  PlaybackProgressNotReported,
  PlaybackStopNotReported,
  MediaTitleUnavailable,
  ExternalSubtitleUnavailable,
}

impl fmt::Display for PlaybackWarning {
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter.write_str(match self {
      Self::PreviousPlaybackStopNotReported => "the previous playback stop could not be reported",
      Self::PlaybackStartNotReported => "playback start could not be reported",
      Self::PlaybackProgressNotReported => "playback progress could not be reported",
      Self::PlaybackStopNotReported => "playback stop could not be reported",
      Self::MediaTitleUnavailable => "the external player title could not be updated",
      Self::ExternalSubtitleUnavailable => "the external subtitle could not be loaded",
    })
  }
}

/// Why a refresh cleared the current playback session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackEndReason {
  /// MPV emitted an end-of-file event for the current item.
  EndOfFile,
  /// MPV could not continue playing the current item or was stopped externally.
  Error,
  /// The MPV IPC connection disappeared while an item was active.
  Disconnected,
}

/// Playback lifecycle state observed by [`PlaybackController::refresh`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackRefreshState {
  Idle,
  Active,
  Ended(PlaybackEndReason),
}

/// Result returned after MPV accepted a new item or a transport control.
#[must_use = "playback warnings must be surfaced to the user"]
#[derive(Debug, Clone)]
pub struct PlaybackOutcome {
  pub snapshot: PlaybackSnapshot,
  pub warnings: Vec<PlaybackWarning>,
}

/// Result returned after MPV accepted a new item, pairing the playback
/// outcome with the initial track list read that follows a successful start.
///
/// The start settlement waits for the track read so the session installs
/// tracks atomically with the accepted start; a track read failure is carried
/// as `Err` and never fails playback that already started.
#[must_use = "playback warnings must be surfaced to the user"]
#[derive(Debug, Clone)]
pub struct PlaybackStartOutcome {
  pub playback: PlaybackOutcome,
  pub tracks: Result<Vec<TrackInfo>, PlaybackError>,
}

/// Result returned after selecting a media track.
#[must_use = "playback warnings must be surfaced to the user"]
#[derive(Debug, Clone)]
pub struct TrackSelectionOutcome {
  pub tracks: Vec<TrackInfo>,
  pub warnings: Vec<PlaybackWarning>,
}

/// Result returned after the current item is stopped.
#[must_use = "playback warnings must be surfaced to the user"]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackStopOutcome {
  pub warnings: Vec<PlaybackWarning>,
}

/// Result of reconciling MPV with the controller's active item.
#[must_use = "refresh state and playback warnings must be handled"]
#[derive(Debug, Clone)]
pub struct PlaybackRefreshOutcome {
  pub snapshot: PlaybackSnapshot,
  pub state: PlaybackRefreshState,
  pub warnings: Vec<PlaybackWarning>,
}

/// Result of gracefully disposing the playback controller's runtime state.
#[must_use = "shutdown cleanup and reporting warnings must be handled"]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackShutdownOutcome {
  pub warnings: Vec<PlaybackWarning>,
  pub cleanup: Result<(), PlaybackCleanupError>,
}

/// Sanitized failure to complete the MPV cleanup boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackCleanupError {
  MpvCleanupFailed,
}

impl fmt::Display for PlaybackCleanupError {
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter.write_str(match self {
      Self::MpvCleanupFailed => "MPV process cleanup could not be confirmed",
    })
  }
}

impl std::error::Error for PlaybackCleanupError {}

/// Live desired preference, publishable while a controller command is awaiting IPC.
#[derive(Clone)]
pub struct VolumeMemoryPreference(Arc<std::sync::atomic::AtomicU64>);

impl VolumeMemoryPreference {
  #[must_use]
  pub fn new(enabled: bool) -> Self {
    Self(Arc::new(std::sync::atomic::AtomicU64::new(u64::from(
      enabled,
    ))))
  }

  pub fn set_enabled(&self, enabled: bool) {
    let _ = self.0.try_update(
      std::sync::atomic::Ordering::AcqRel,
      std::sync::atomic::Ordering::Acquire,
      |current| {
        ((current & 1 != 0) != enabled)
          .then_some(((current & !1).wrapping_add(2)) | u64::from(enabled))
      },
    );
  }

  #[must_use]
  pub fn snapshot(&self) -> (u64, bool) {
    let value = self.0.load(std::sync::atomic::Ordering::Acquire);
    (value >> 1, value & 1 != 0)
  }
}

/// Single-current-item playback adapter shared by GTK application code.
pub struct PlaybackController {
  server: Arc<dyn PlaybackServer>,
  mpv: MpvClient,
  configured_mpv_args: Vec<String>,
  per_file_preferences: Vec<String>,
  active: Option<ActivePlayback>,
  active_transport_matches_mpv: bool,
  last_transport: PlayerState,
  last_progress_report_at: Option<Instant>,
  progress_report_interval: Duration,
  load_event_boundary: LoadEventBoundary,
  pending_client_messages: Vec<String>,
  /// Fullscreen flag captured when a playback-owned process ended, applied
  /// once to the next process a play starts, then cleared. Manual stops keep
  /// no carry-over: an explicit stop resets the window state.
  pending_fullscreen: Option<bool>,
  volume_memory: Option<SeasonVolumeStore>,
  audio_tracks: Option<AudioTrackStore>,
  original_audio_enabled: bool,
  volume_memory_enabled: bool,
  active_volume_key: Option<SeasonVolumeKey>,
  active_volume_generation: Option<u64>,
  next_volume_generation: u64,
  startup_volume: Option<f64>,
  subtitle_languages: Vec<String>,
  observed_volume: Option<f64>,
  pending_mute: Option<bool>,
  volume_observer: Option<i64>,
  next_volume_observer: i64,
  playback_events: Option<async_channel::Receiver<MpvEvent>>,
  volume_observer_initial: bool,
  pending_end_reason: Option<PlaybackEndReason>,
  unloading: bool,
  volume_preference: Option<VolumeMemoryPreference>,
  volume_preference_revision: u64,
  /// The presentation lease captured by the command currently executing.
  /// Each dispatched controller command re-attaches the lease it was
  /// admitted under, so a close revoking an old lease still vetoes that
  /// command's unpause even after a later admission minted a fresh one
  /// (ADR 0043); external MPV never receives a lease.
  presentation_hold: Option<Arc<AtomicBool>>,
  tools: PlaybackToolsView,
  tools_playlist_entry: Option<i64>,
}

impl PlaybackController {
  /// Discover MPV and create a controller without starting the process.
  ///
  /// # Errors
  ///
  /// Returns [`PlaybackError::MpvNotFound`] when no configured or discoverable
  /// executable is available.
  pub fn discover(
    server: Arc<JellyfinClient>,
    config: PlaybackControllerConfig,
  ) -> Result<Self, PlaybackError> {
    let embedded = config.embedded_ipc.is_some();
    let mpv = if let Some(path) = config.embedded_ipc {
      MpvClient::embedded(path)
    } else {
      let mpv_path = match config.mpv_path {
        Some(path) => path,
        None => find_mpv().ok_or(PlaybackError::MpvNotFound)?,
      };
      MpvClient::new(Some(mpv_path))
    };
    mpv.set_extra_args(config.extra_args.clone());
    if let Some(cache_dir) = config.demuxer_cache_dir {
      mpv.set_demuxer_cache_dir(cache_dir);
    }

    let mut controller = Self::from_mpv(server, mpv, config.extra_args);
    if embedded {
      controller.per_file_preferences = config.embedded_preferences;
    }
    controller.subtitle_languages = config.subtitle_languages;
    controller.volume_memory_enabled = !config.volume_memory_disabled;
    controller.original_audio_enabled = config.original_audio_enabled;
    controller.progress_report_interval = config
      .progress_report_interval
      .unwrap_or(PASSIVE_PROGRESS_REPORT_INTERVAL);
    Ok(controller)
  }

  /// Create a controller around an existing MPV client.
  ///
  /// This seam lets callers share process configuration and lets tests install
  /// the MPV crate's feature-gated in-memory IPC connection.
  #[must_use]
  pub fn from_mpv(
    server: Arc<JellyfinClient>,
    mpv: MpvClient,
    configured_mpv_args: Vec<String>,
  ) -> Self {
    Self::from_server(
      Arc::new(JellyfinPlaybackServer::from(server)),
      mpv,
      configured_mpv_args,
    )
  }

  fn from_server(
    server: Arc<dyn PlaybackServer>,
    mpv: MpvClient,
    configured_mpv_args: Vec<String>,
  ) -> Self {
    let per_file_preferences = per_file_preferences(&configured_mpv_args);
    Self {
      server,
      mpv,
      configured_mpv_args,
      per_file_preferences,
      active: None,
      active_transport_matches_mpv: false,
      last_transport: PlayerState::default(),
      last_progress_report_at: None,
      progress_report_interval: PASSIVE_PROGRESS_REPORT_INTERVAL,
      load_event_boundary: LoadEventBoundary::Settled,
      pending_client_messages: Vec::new(),
      pending_fullscreen: None,
      volume_memory: None,
      audio_tracks: None,
      original_audio_enabled: false,
      volume_memory_enabled: true,
      active_volume_key: None,
      active_volume_generation: None,
      next_volume_generation: 0,
      startup_volume: None,
      observed_volume: None,
      subtitle_languages: Vec::new(),
      pending_mute: None,
      volume_observer: None,
      next_volume_observer: 1,
      playback_events: None,
      volume_observer_initial: false,
      pending_end_reason: None,
      unloading: false,
      volume_preference: None,
      volume_preference_revision: 0,
      presentation_hold: None,
      tools: PlaybackToolsView::default(),
      tools_playlist_entry: None,
    }
  }

  /// Clone of the MPV client for the shell's presentation pause. The close
  /// path enqueues `pause=true` directly on the serialized writer so the
  /// pause is ordered before any later play command without waiting on the
  /// controller mutex (ADR 0043). Callers must not use it for anything else.
  pub fn mpv_client(&self) -> MpvClient {
    self.mpv.clone()
  }

  fn presentation_held(&self) -> bool {
    self
      .presentation_hold
      .as_ref()
      .is_some_and(|hold| hold.load(Ordering::Acquire))
  }

  /// Unpause through the revocable lease when one is attached: the IPC
  /// writer downgrades the command to `pause=true` if the lease was revoked
  /// before the write. Without a lease this is an ordinary resume.
  async fn resume_guarded(&self) -> Result<(), MpvError> {
    match &self.presentation_hold {
      Some(hold) => self.mpv.set_pause_guarded(Arc::clone(hold)).await,
      None => self.mpv.set_pause(false).await,
    }
  }

  /// Attach account-scoped persistent volume memory.
  pub fn set_volume_memory(&mut self, store: SeasonVolumeStore) {
    self.volume_memory = Some(store);
    self.observed_volume = None;
  }

  /// Attach account-scoped persistent audio track memory.
  pub fn set_audio_track_memory(&mut self, store: AudioTrackStore) {
    self.audio_tracks = Some(store);
  }

  pub fn set_volume_memory_preference(&mut self, preference: VolumeMemoryPreference) {
    self.volume_preference_revision = preference.snapshot().0;
    self.volume_preference = Some(preference);
  }

  pub async fn synchronize_volume_memory_preference(&mut self) {
    while let Some(preference) = &self.volume_preference {
      let (revision, enabled) = preference.snapshot();
      if revision == self.volume_preference_revision && enabled == self.volume_memory_enabled {
        break;
      }
      self.set_volume_memory_enabled(false).await;
      self.set_volume_memory_enabled(enabled).await;
      self.volume_preference_revision = revision;
    }
  }

  fn volume_memory_is_enabled(&self) -> bool {
    self
      .volume_preference
      .as_ref()
      .map_or(self.volume_memory_enabled, |preference| {
        preference.snapshot().1
      })
  }

  /// Change volume memory without changing the playing file's volume.
  pub async fn set_volume_memory_enabled(&mut self, enabled: bool) {
    if enabled == self.volume_memory_enabled {
      return;
    }
    self.volume_memory_enabled = false;
    if let Some(observer) = self.volume_observer.take() {
      let _ = self.mpv.unobserve_property(observer).await;
    }
    self.observed_volume = if enabled && !self.unloading {
      self.read_volume().await.ok()
    } else {
      None
    };
    self.volume_memory_enabled = enabled;
    if enabled && self.active.is_some() && !self.unloading {
      self.observe_volume().await;
    }
  }

  /// Discard mute retained for an adjacent start without changing window state.
  fn discard_continuation(&mut self) {
    self.pending_mute = None;
  }

  /// Update process settings used the next time MPV starts.
  ///
  /// # Errors
  ///
  /// Returns [`PlaybackError::MpvNotFound`] when no explicit or discoverable
  /// executable is available.
  pub async fn configure_for_next_start(
    &mut self,
    config: PlaybackControllerConfig,
  ) -> Result<(), PlaybackError> {
    if self.volume_preference.is_some() {
      self.synchronize_volume_memory_preference().await;
    } else {
      self
        .set_volume_memory_enabled(!config.volume_memory_disabled)
        .await;
    }
    self.original_audio_enabled = config.original_audio_enabled;
    self.per_file_preferences = if config.embedded_ipc.is_some() {
      config.embedded_preferences
    } else {
      per_file_preferences(&config.extra_args)
    };
    self.progress_report_interval = config
      .progress_report_interval
      .unwrap_or(PASSIVE_PROGRESS_REPORT_INTERVAL);
    self.subtitle_languages = config.subtitle_languages;
    if config.embedded_ipc.is_none() {
      let mpv_path = match config.mpv_path {
        Some(path) => path,
        None => find_mpv().ok_or(PlaybackError::MpvNotFound)?,
      };
      self.mpv.set_mpv_path(Some(mpv_path));
    }
    self.mpv.set_extra_args(config.extra_args.clone());
    if let Some(cache_dir) = config.demuxer_cache_dir {
      self.mpv.set_demuxer_cache_dir(cache_dir);
    }
    self.configured_mpv_args = config.extra_args;
    Ok(())
  }

  /// Execute a session-dispatched controller command under its admitted
  /// presentation lease and produce the settlement the session consumes.
  ///
  /// The lease is bound before the first await so a close revoking it still
  /// vetoes this command's unpause even after a later admission minted a
  /// fresh lease (ADR 0043). The live volume-memory preference is
  /// synchronized at command time so a change published while the command
  /// was queued still applies. A successful start waits for the initial
  /// track read and carries its result in [`PlaybackStartOutcome`]; the
  /// track read never fails a start that already succeeded. On the embedded
  /// backend the session-owned intro prompt renders natively, so only the
  /// `IntroPrompt` OSD is suppressed — `ShowText` and `ToggleStats` still
  /// reach MPV.
  pub async fn execute(
    &mut self,
    command: ControllerCommand,
    presentation_hold: Arc<AtomicBool>,
  ) -> ControllerSettlement {
    self.presentation_hold = Some(presentation_hold);
    self.synchronize_volume_memory_preference().await;
    match command {
      ControllerCommand::Start {
        item,
        position,
        selection,
        continue_playback,
      } => {
        if !continue_playback {
          self.discard_continuation();
        }
        match self.play_selected(item, position, selection).await {
          Ok(playback) => ControllerSettlement::Started(Ok(PlaybackStartOutcome {
            playback,
            tracks: self.tracks().await,
          })),
          Err(error) => ControllerSettlement::Started(Err(error)),
        }
      }
      ControllerCommand::SetPaused(paused) => {
        ControllerSettlement::Controlled(self.set_paused(paused).await)
      }
      ControllerCommand::ToggleFullscreen => {
        ControllerSettlement::Controlled(self.toggle_fullscreen().await)
      }
      ControllerCommand::Seek(position) => {
        ControllerSettlement::Controlled(self.seek(position).await)
      }
      ControllerCommand::SetVolume(volume) => {
        ControllerSettlement::Controlled(self.set_volume(volume).await)
      }
      ControllerCommand::SetSpeed(speed) => {
        ControllerSettlement::Controlled(self.set_speed(speed).await)
      }
      ControllerCommand::SetMuted(muted) => {
        ControllerSettlement::Controlled(self.set_muted(muted).await)
      }
      ControllerCommand::SelectAudioTrack(id) => {
        ControllerSettlement::TrackSelected(self.select_audio_track(id).await)
      }
      ControllerCommand::SelectSubtitleTrack(id) => {
        ControllerSettlement::TrackSelected(self.select_subtitle_track(id).await)
      }
      ControllerCommand::PlaybackTool { file, action } => {
        let (tools, seeked) = self.execute_tool(file, action).await;
        ControllerSettlement::ToolApplied {
          tools,
          seeked: seeked.map(Box::new),
        }
      }
      ControllerCommand::ShowText { text, duration_ms } => {
        ControllerSettlement::OsdShown(self.show_text(&text, duration_ms).await)
      }
      ControllerCommand::IntroPrompt { text, duration_ms } => {
        ControllerSettlement::OsdShown(if self.mpv.is_embedded() {
          // The embedded surface owns the prompt; MPV OSD is reserved for
          // unrelated feedback and its independently toggled statistics.
          Ok(())
        } else {
          self.show_text(&text, duration_ms).await
        })
      }
      ControllerCommand::ToggleStats => ControllerSettlement::OsdShown(self.toggle_stats().await),
      ControllerCommand::Stop => ControllerSettlement::Stopped(self.stop().await),
      ControllerCommand::Refresh => ControllerSettlement::Refreshed {
        outcome: self.refresh().await,
        client_messages: self.take_client_messages(),
      },
      ControllerCommand::Shutdown => ControllerSettlement::Shutdown(self.shutdown().await),
    }
  }

  /// Resolve and play an item.
  ///
  /// # Errors
  ///
  /// Returns a sanitized [`PlaybackError`] when the item, server response, MPV
  /// startup, or MPV load command cannot be completed.
  pub async fn play(
    &mut self,
    playable: Playable,
    position: PlaybackStartPosition,
  ) -> Result<PlaybackOutcome, PlaybackError> {
    self
      .play_selected(playable, position, PlaybackSelection::default())
      .await
  }

  /// Resolve and play an item with provider media-source and track selections.
  ///
  /// # Errors
  ///
  /// Returns a sanitized [`PlaybackError`] when the selected source or track is
  /// unavailable, or when MPV cannot start or load it.
  pub async fn play_selected(
    &mut self,
    playable: Playable,
    position: PlaybackStartPosition,
    selection: PlaybackSelection,
  ) -> Result<PlaybackOutcome, PlaybackError> {
    let request = PlayableRequest::from_playable(playable, position, selection)?;
    self.play_request(request).await
  }

  /// Read the active MPV track list without changing playback state.
  pub async fn tracks(&self) -> Result<Vec<TrackInfo>, PlaybackError> {
    let value = self
      .mpv
      .get_property("track-list")
      .await
      .map_err(|_| PlaybackError::MpvControlFailed)?;
    let crate::PropertyValue::Json(json) = value else {
      return Err(PlaybackError::TrackUnavailable);
    };
    let mut tracks = parse_track_list(&json)?;
    if let Some(active) = &self.active {
      assign_provider_indexes(
        &mut tracks,
        &active.media_streams,
        &active.loaded_external_subtitle_indexes,
      );
    }
    Ok(tracks)
  }

  /// Select an audio track by MPV track id and return the refreshed track list.
  pub async fn select_audio_track(
    &mut self,
    id: i64,
  ) -> Result<TrackSelectionOutcome, PlaybackError> {
    self
      .mpv
      .set_audio_track(id)
      .await
      .map_err(|_| PlaybackError::MpvControlFailed)?;
    let tracks = self.tracks().await?;
    self.remember_audio_track(&tracks);
    Ok(TrackSelectionOutcome {
      tracks,
      warnings: Vec::new(),
    })
  }

  /// Persist the just-selected audio track for the active series or item. Tracks
  /// without a provider stream or language are not memorable and are skipped.
  fn remember_audio_track(&mut self, tracks: &[TrackInfo]) {
    let (Some(store), Some(active)) = (&mut self.audio_tracks, &self.active) else {
      return;
    };
    let Some(key) = active.audio_track_key.clone() else {
      return;
    };
    let Some(stream) = tracks
      .iter()
      .find(|track| track.track_type == "audio" && track.selected)
      .and_then(|track| track.provider_index)
      .and_then(|index| {
        active
          .media_streams
          .iter()
          .find(|stream| stream.stream_type == "Audio" && stream.index == index)
      })
    else {
      return;
    };
    let Some(preference) = AudioTrackPreference::new(
      stream.language.as_deref().unwrap_or(""),
      stream.display_title.as_deref(),
    ) else {
      return;
    };
    if let Err(error) = store.remember(&key, preference) {
      log::warn!("could not persist audio track memory: {error}");
    }
  }

  /// Persist the just-selected subtitle track (or deliberate disable) for the
  /// active series or item. Tracks without a provider stream or language are not
  /// memorable and are skipped.
  fn remember_subtitle_track(&mut self, provider_index: i32) {
    let (Some(store), Some(active)) = (&mut self.audio_tracks, &self.active) else {
      return;
    };
    let Some(key) = active.audio_track_key.clone() else {
      return;
    };
    let preference = if provider_index < 0 {
      SubtitleTrackPreference::disabled()
    } else {
      let Some(stream) = active
        .media_streams
        .iter()
        .find(|stream| stream.stream_type == "Subtitle" && stream.index == provider_index)
      else {
        return;
      };
      let Some(preference) = stream.language.as_deref().and_then(|language| {
        SubtitleTrackPreference::enabled(language, stream.display_title.as_deref())
      }) else {
        return;
      };
      preference
    };
    if let Err(error) = store.remember_subtitle(&key, preference) {
      log::warn!("could not persist subtitle track memory: {error}");
    }
  }

  /// Select or disable a subtitle track and return the refreshed track list.
  pub async fn select_subtitle_track(
    &mut self,
    id: Option<i64>,
  ) -> Result<TrackSelectionOutcome, PlaybackError> {
    self
      .active
      .as_ref()
      .ok_or(PlaybackError::NoActivePlayback)?;
    let file = self.tools.file;
    let selection = mpv_subtitle_selection(id);
    let before = self.tracks().await?;
    let provider_index = match selection {
      MpvSubtitleSelection::Track(id) => before
        .iter()
        .find(|track| track.track_type == "sub" && track.id == id)
        .and_then(|track| track.provider_index)
        .ok_or(PlaybackError::TrackUnavailable)?,
      MpvSubtitleSelection::Value(_) => -1,
    };
    let primary_id = match selection {
      MpvSubtitleSelection::Track(id) => Some(id),
      _ => None,
    };
    let target_text = before
      .iter()
      .any(|track| Some(track.id) == primary_id && track.is_text_subtitle());
    let secondary_conflict = before.iter().any(|track| {
      track.subtitle_role == Some(SubtitleRole::Secondary)
        && (!target_text || Some(track.id) == primary_id)
    });
    if let Some(file) = file {
      self
        .check_tool_file(file)
        .await
        .map_err(|_| PlaybackError::TrackUnavailable)?;
    }
    if secondary_conflict {
      self
        .mpv
        .set_property_string("file-local-options/secondary-sid", "no")
        .await
        .map_err(|_| PlaybackError::MpvControlFailed)?;
      if !matches!(
        self.mpv.get_property("secondary-sid").await,
        Ok(PropertyValue::Bool(false))
      ) {
        return Err(PlaybackError::MpvControlFailed);
      }
    }
    if let Some(file) = file {
      self
        .check_tool_file(file)
        .await
        .map_err(|_| PlaybackError::TrackUnavailable)?;
    }
    match selection {
      MpvSubtitleSelection::Track(id) => self.mpv.set_subtitle_track(id).await,
      MpvSubtitleSelection::Value(value) => self.mpv.set_property_string("sid", value).await,
    }
    .map_err(|_| PlaybackError::MpvControlFailed)?;
    let tracks = self.tracks().await?;
    if let Some(file) = file {
      self
        .check_tool_file(file)
        .await
        .map_err(|_| PlaybackError::TrackUnavailable)?;
    }
    let confirmed = tracks
      .iter()
      .find(|track| track.subtitle_role == Some(SubtitleRole::Primary))
      .map(|track| track.id);
    if confirmed != primary_id {
      return Err(PlaybackError::MpvControlFailed);
    }
    self
      .active
      .as_mut()
      .ok_or(PlaybackError::NoActivePlayback)?
      .subtitle_stream_index = Some(provider_index);
    self.remember_subtitle_track(provider_index);
    Ok(TrackSelectionOutcome {
      tracks,
      warnings: Vec::new(),
    })
  }

  /// Show a transient message in MPV's on-screen display.
  pub async fn show_text(&self, text: &str, duration_ms: i64) -> Result<(), PlaybackError> {
    self
      .mpv
      .show_text(text, duration_ms)
      .await
      .map_err(|_| PlaybackError::MpvControlFailed)
  }

  /// Toggle MPV's stats overlay (the builtin `stats` script's `i` binding).
  pub async fn toggle_stats(&self) -> Result<(), PlaybackError> {
    self
      .mpv
      .script_binding("stats/display-stats-toggle")
      .await
      .map_err(|_| PlaybackError::MpvControlFailed)
  }

  /// Return a statistics reader for the active MPV playback.
  ///
  /// `Some` only while an item is active, its transport still matches MPV, no
  /// unload is in flight, and the IPC connection is live. The reader clones
  /// the client handle and samples over IPC on demand; it holds no controller
  /// state and never polls on its own.
  pub fn statistics_reader(&self) -> Option<StatisticsReader> {
    if self.active.is_none()
      || !self.active_transport_matches_mpv
      || self.unloading
      || !self.mpv.is_connected()
    {
      return None;
    }
    Some(StatisticsReader::new(self.mpv.clone()))
  }

  /// Drain script-message names observed since the last shell refresh.
  fn take_client_messages(&mut self) -> Vec<String> {
    std::mem::take(&mut self.pending_client_messages)
  }
  /// Reconcile the active item with MPV and report periodic progress.
  ///
  /// A disconnected process or MPV end-of-file event ends the active session,
  /// reports stop from its last known position, and cleans the MPV runtime.
  /// Reporting failures are returned as sanitized warnings for the shell.
  pub async fn refresh(&mut self) -> PlaybackRefreshOutcome {
    if self.active.is_none() {
      self.last_progress_report_at = None;
      self.load_event_boundary = LoadEventBoundary::Settled;
      self.active_transport_matches_mpv = false;
      self.pending_client_messages.clear();
      return PlaybackRefreshOutcome {
        snapshot: self.snapshot_with_transport(PlayerState::default()),
        state: PlaybackRefreshState::Idle,
        warnings: Vec::new(),
      };
    }

    let ended = self.take_terminal_end_reason().await;
    if ended.is_some() {
      self.retire_preview_source();
    }
    self.capture_volume().await;
    if let Some(reason) = ended {
      return self.finish_ended_playback(reason).await;
    }

    let Some(transport) = self.collect_transport().await else {
      return self
        .finish_ended_playback(PlaybackEndReason::Disconnected)
        .await;
    };

    self.record_transport(&transport);
    self.refresh_tools().await;
    let warnings = if passive_progress_report_due(
      self.last_progress_report_at,
      Instant::now(),
      self.progress_report_interval,
    ) {
      warning_for_reporting(
        self.report_progress_now(&transport).await,
        PlaybackWarning::PlaybackProgressNotReported,
      )
    } else {
      Vec::new()
    };
    PlaybackRefreshOutcome {
      snapshot: self.snapshot_with_transport(transport),
      state: PlaybackRefreshState::Active,
      warnings,
    }
  }

  /// Gracefully report any active item stopped, then clean the MPV runtime.
  ///
  /// Stop-report failure is returned as a warning and never skips cleanup.
  /// An MPV cleanup command failure is returned separately so a connection
  /// handoff can retain this controller and retry before adopting a new account.
  pub async fn shutdown(&mut self) -> PlaybackShutdownOutcome {
    self.retire_preview_source();
    self.take_terminal_end_reason().await;
    self.capture_volume().await;
    self.unload_before_quit().await;
    self.reset_volume_session();
    self.pending_fullscreen = None;
    if self.active.is_some() && self.active_transport_matches_mpv {
      let transport = self
        .collect_transport()
        .await
        .unwrap_or_else(|| self.last_transport.clone());
      self.record_transport(&transport);
    }
    let active = self.active.clone();
    let warnings = match active.as_ref() {
      Some(active) => warning_for_reporting(
        self.report_stop(active).await,
        PlaybackWarning::PlaybackStopNotReported,
      ),
      None => Vec::new(),
    };
    self.active = None;
    self.retire_tools();
    self.last_progress_report_at = None;
    self.load_event_boundary = LoadEventBoundary::Settled;
    self.active_transport_matches_mpv = false;
    self.last_transport = PlayerState::default();
    self.pending_client_messages.clear();
    let cleanup = self
      .mpv
      .quit_and_confirm_cleanup()
      .await
      .then_some(())
      .ok_or(PlaybackCleanupError::MpvCleanupFailed);

    PlaybackShutdownOutcome { warnings, cleanup }
  }

  /// Pause or resume the current item and report the resulting state.
  ///
  /// # Errors
  ///
  /// Returns [`PlaybackError::NoActivePlayback`] without an item, or
  /// [`PlaybackError::MpvControlFailed`] when MPV rejects the command.
  pub async fn set_paused(&mut self, paused: bool) -> Result<PlaybackOutcome, PlaybackError> {
    self.require_active()?;
    // Resumes go through the revocable lease: the serialized writer turns
    // the command back into a pause when the lease was revoked before the
    // write, so a close landing mid-command cannot leave the engine
    // unpaused. A failed write propagates — the transport is never reported
    // paused on the strength of the hold alone.
    if paused {
      self
        .mpv
        .set_pause(true)
        .await
        .map_err(|_| PlaybackError::MpvControlFailed)?;
    } else {
      self
        .resume_guarded()
        .await
        .map_err(|_| PlaybackError::MpvControlFailed)?;
    }

    let mut transport = self
      .collect_transport()
      .await
      .unwrap_or_else(|| self.last_transport.clone());
    transport.paused = paused || self.presentation_held();
    self.record_transport(&transport);
    let reporting = self.report_progress_now(&transport).await;
    Ok(self.control_outcome(transport, reporting))
  }

  /// Toggle the current MPV player's fullscreen state.
  ///
  /// # Errors
  ///
  /// Returns an error without active playback or when MPV rejects the command.
  pub async fn toggle_fullscreen(&mut self) -> Result<PlaybackOutcome, PlaybackError> {
    self.require_active()?;
    self
      .mpv
      .toggle_fullscreen()
      .await
      .map_err(|_| PlaybackError::MpvControlFailed)?;
    let transport = self
      .collect_transport()
      .await
      .unwrap_or_else(|| self.last_transport.clone());
    self.record_transport(&transport);
    Ok(self.control_outcome(transport, true))
  }

  /// Seek the current item to an absolute position in seconds.
  ///
  /// # Errors
  ///
  /// Returns an error for missing playback, a negative/non-finite position, or
  /// a rejected MPV command.
  pub async fn seek(&mut self, position_seconds: f64) -> Result<PlaybackOutcome, PlaybackError> {
    self.require_active()?;
    checked_seconds_to_ticks(position_seconds)?;
    self
      .mpv
      .seek(position_seconds)
      .await
      .map_err(|_| PlaybackError::MpvControlFailed)?;

    let mut transport = self
      .collect_transport()
      .await
      .unwrap_or_else(|| self.last_transport.clone());
    transport.time_pos = position_seconds;
    self.record_transport(&transport);
    let reporting = self.report_progress_now(&transport).await;
    Ok(self.control_outcome(transport, reporting))
  }

  /// Set MPV volume, including amplification above 100 when MPV accepts it.
  ///
  /// # Errors
  ///
  /// Returns an error for missing playback, out-of-range volume, or a rejected
  /// MPV command.
  pub async fn set_volume(&mut self, volume: f64) -> Result<PlaybackOutcome, PlaybackError> {
    self.require_active()?;
    validate_volume(volume)?;
    self.capture_volume().await;
    self
      .mpv
      .set_volume(volume)
      .await
      .map_err(|_| PlaybackError::MpvControlFailed)?;

    let accepted_volume = self.read_volume().await?;
    self.remember_volume(accepted_volume);
    let mut transport = self
      .collect_transport()
      .await
      .unwrap_or_else(|| self.last_transport.clone());
    transport.volume = accepted_volume;
    self.record_transport(&transport);
    let reporting = self.report_progress_now(&transport).await;
    Ok(self.control_outcome(transport, reporting))
  }

  /// Set playback speed and confirm that MPV accepted the requested value.
  ///
  /// This does not change the paused state. Presentations should use
  /// [`StatisticsReader::controls`] for the observed speed, including changes
  /// originating outside the application.
  ///
  /// # Errors
  ///
  /// Returns an error without active playback, for a non-finite speed or one
  /// outside 0.25 through 4.0, or if MPV cannot confirm the change.
  pub async fn set_speed(&mut self, speed: f64) -> Result<PlaybackOutcome, PlaybackError> {
    self.require_active()?;
    if !speed.is_finite() || !(0.25..=4.0).contains(&speed) {
      return Err(PlaybackError::MpvControlFailed);
    }
    self
      .mpv
      .set_speed(speed)
      .await
      .map_err(|_| PlaybackError::MpvControlFailed)?;
    match self.mpv.get_property("speed").await {
      Ok(PropertyValue::Number(observed))
        if observed.is_finite() && (observed - speed).abs() <= f64::EPSILON => {}
      _ => return Err(PlaybackError::MpvControlFailed),
    }
    let transport = self
      .collect_transport()
      .await
      .unwrap_or_else(|| self.last_transport.clone());
    self.record_transport(&transport);
    Ok(self.control_outcome(transport, true))
  }

  /// Set MPV mute state idempotently.
  ///
  /// # Errors
  ///
  /// Returns an error for missing playback or a rejected MPV command.
  pub async fn set_muted(&mut self, muted: bool) -> Result<PlaybackOutcome, PlaybackError> {
    self.require_active()?;
    self
      .mpv
      .set_mute(muted)
      .await
      .map_err(|_| PlaybackError::MpvControlFailed)?;

    let mut transport = self
      .collect_transport()
      .await
      .unwrap_or_else(|| self.last_transport.clone());
    transport.muted = muted;
    self.record_transport(&transport);
    let reporting = self.report_progress_now(&transport).await;
    Ok(self.control_outcome(transport, reporting))
  }

  /// Stop the current item, terminate the owned MPV process, and report stop.
  ///
  /// # Errors
  ///
  /// Returns [`PlaybackError::NoActivePlayback`] when no item is current.
  pub async fn stop(&mut self) -> Result<PlaybackStopOutcome, PlaybackError> {
    self.require_active()?;
    self.retire_preview_source();
    self.take_terminal_end_reason().await;
    self.capture_volume().await;
    self.unload_before_quit().await;
    self.reset_volume_session();
    self.pending_fullscreen = None;
    let transport = self
      .collect_transport()
      .await
      .unwrap_or_else(|| self.last_transport.clone());
    self.record_transport(&transport);
    let active = self.active.clone().ok_or(PlaybackError::NoActivePlayback)?;
    self.last_progress_report_at = None;
    self.load_event_boundary = LoadEventBoundary::Settled;
    self.active_transport_matches_mpv = false;
    self.last_transport = PlayerState::default();
    self.pending_client_messages.clear();
    let _ = self.mpv.quit().await;

    let warnings = warning_for_reporting(
      self.report_stop(&active).await,
      PlaybackWarning::PlaybackStopNotReported,
    );
    self.active = None;
    self.retire_tools();
    Ok(PlaybackStopOutcome { warnings })
  }

  async fn play_request(
    &mut self,
    request: PlayableRequest,
  ) -> Result<PlaybackOutcome, PlaybackError> {
    // Revoke outgoing preview access before negotiation can suspend. If it
    // fails, a later capture may lease the still-active file, never revive an
    // already-issued capability.
    self.retire_preview_source();
    let resolved = self.resolve(request).await?;
    self.capture_volume().await;
    let mut warnings = self.settle_disconnected_previous().await;
    // Keep the outgoing observer until on_unload has captured its final value.
    // Keep the previous item owned by the controller until the replacement is
    // fully loaded. This makes cancellation safe: shutdown can still report and
    // clean the old item if the shell drops an in-flight start future.
    let previous = self.active.clone();
    self.last_progress_report_at = None;
    self.pending_client_messages.clear();
    if !self.mpv.is_connected() && self.mpv.start().await.is_err() {
      self.cleanup_failed_load(previous.as_ref()).await;
      return Err(PlaybackError::MpvStartFailed);
    }
    if self.startup_volume.is_none() {
      match self.read_volume().await {
        Ok(volume) => self.startup_volume = Some(volume),
        Err(_) => {
          self.cleanup_failed_load(previous.as_ref()).await;
          return Err(PlaybackError::MpvLoadFailed);
        }
      }
    }
    let mute = match self.pending_mute.take() {
      Some(muted) => Some(muted),
      None if previous.is_some() => self.read_mute().await,
      None => None,
    };

    // A playback-owned process takes its window state with it on teardown;
    // restore the captured fullscreen flag before loading so the replacement
    // window opens in the same state the user left.
    if let Some(fullscreen) = self.pending_fullscreen.take() {
      if self.mpv.set_fullscreen(fullscreen).await.is_err() {
        log::warn!("could not restore MPV fullscreen state");
      }
    }

    let mut file_options = direct_playback_file_options(
      &resolved.active.now_playing.play_method,
      &self.configured_mpv_args,
    );
    for preference in &self.per_file_preferences {
      let name = preference.split('=').next().unwrap_or_default();
      file_options.retain(|option| option.split('=').next() != Some(name));
      file_options.push(preference.clone());
    }
    // Per-file pause prevents profiles and loadfile options from exposing audio
    // before the final accepted volume and temporary mute have been restored.
    file_options.push("pause=yes".to_owned());
    // MPV's HTTP fetch defaults to ffmpeg's Lavf agent, which media-fronting
    // proxies commonly block; presenting the player's identity passes
    // player-allowlisted servers. The user's own MPV arguments win.
    if !has_mpv_option(&self.configured_mpv_args, "user-agent")
      && self
        .mpv
        .set_property_string("user-agent", "mpv")
        .await
        .is_err()
    {
      log::warn!("could not pass the player user agent to MPV");
    }
    self.next_volume_generation = self.next_volume_generation.wrapping_add(1);
    let generation = self.next_volume_generation;
    if self
      .mpv
      .set_property_string(
        "user-data/jellypilot-volume-generation",
        &generation.to_string(),
      )
      .await
      .is_err()
    {
      self.cleanup_failed_load(previous.as_ref()).await;
      return Err(PlaybackError::MpvLoadFailed);
    }
    if !self.load_resolved(&resolved, file_options).await {
      self.cleanup_failed_load(previous.as_ref()).await;
      return Err(PlaybackError::MpvLoadFailed);
    }
    self.initialize_tools().await;
    // The loadfile aid option is not honored on every backend/fork (embedded
    // replace-load can drop per-file options); re-assert through the same IPC
    // command manual switching uses.
    if let Some(aid) = resolved.mpv_audio_index {
      if self.mpv.set_audio_track(aid).await.is_err() {
        log::warn!("could not re-apply the selected audio track after load");
      }
    }
    let restored_volume = if self.volume_memory_is_enabled() {
      resolved
        .volume_key
        .as_ref()
        .and_then(|key| self.volume_memory.as_ref()?.get(key))
        .or(self.startup_volume)
    } else {
      None
    };
    let mute = self.pending_mute.take().or(mute);
    let restore = async {
      if let Some(volume) = restored_volume {
        self.mpv.set_volume(volume).await?;
      }
      if let Some(muted) = mute {
        self.mpv.set_mute(muted).await?;
      }
      Ok::<(), crate::MpvError>(())
    }
    .await;
    if restore.is_err() {
      log::warn!("could not restore MPV volume or mute before playback");
      self.cleanup_failed_load(previous.as_ref()).await;
      return Err(PlaybackError::MpvLoadFailed);
    }
    let observed_volume = match self.read_volume().await {
      Ok(volume) => volume,
      Err(_) => {
        self.cleanup_failed_load(previous.as_ref()).await;
        return Err(PlaybackError::MpvLoadFailed);
      }
    };
    self.active_volume_key = resolved.volume_key;
    self.active_volume_generation = Some(generation);
    self.observed_volume = Some(observed_volume);
    self.observe_volume().await;
    // The unpause goes through the revocable lease: a close landing while
    // the command is queued turns it back into a pause at the writer, so the
    // new file never plays behind a held presentation. The per-file
    // `pause=yes` load option already covers the pre-write window. A failed
    // write fails the load instead of leaving the engine state ambiguous.
    if self.resume_guarded().await.is_err() {
      self.cleanup_failed_load(previous.as_ref()).await;
      return Err(PlaybackError::MpvLoadFailed);
    }

    if let Some(previous) = previous.as_ref() {
      if !self.report_stop(previous).await {
        warnings.push(PlaybackWarning::PreviousPlaybackStopNotReported);
      }
    }
    self.active = Some(resolved.active);
    self.active_transport_matches_mpv = true;

    let (title, start_position_seconds, runtime_seconds) = {
      let active = self
        .active
        .as_ref()
        .ok_or(PlaybackError::NoActivePlayback)?;
      (
        active.now_playing.title.clone(),
        active.now_playing.start_position_seconds,
        active.now_playing.runtime_seconds,
      )
    };
    if self
      .mpv
      .set_property_string("force-media-title", &title)
      .await
      .is_err()
    {
      warnings.push(PlaybackWarning::MediaTitleUnavailable);
    }

    let mut external_subtitle_unavailable = resolved.external_subtitle_unavailable;
    let selected_external_index = resolved.selected_external_subtitle_index;
    for subtitle in resolved
      .external_subtitles
      .iter()
      .filter(|subtitle| Some(subtitle.provider_index) != selected_external_index)
      .chain(
        resolved
          .external_subtitles
          .iter()
          .filter(|subtitle| Some(subtitle.provider_index) == selected_external_index),
      )
    {
      let select = Some(subtitle.provider_index) == selected_external_index;
      if let Some(active) = self.active.as_mut() {
        active
          .loaded_external_subtitle_indexes
          .push(subtitle.provider_index);
      }
      if self
        .mpv
        .sub_add(
          subtitle.url.as_str(),
          select,
          subtitle.title.as_deref(),
          subtitle.language.as_deref(),
        )
        .await
        .is_err()
      {
        if let Some(active) = self.active.as_mut() {
          active.loaded_external_subtitle_indexes.pop();
        }
        external_subtitle_unavailable = true;
      }
    }
    if selected_external_index.is_none()
      && !resolved.external_subtitles.is_empty()
      && resolved.mpv_subtitle_index.is_some()
    {
      let result = match mpv_subtitle_selection(resolved.mpv_subtitle_index) {
        MpvSubtitleSelection::Track(id) => self.mpv.set_subtitle_track(id).await,
        MpvSubtitleSelection::Value(value) => self.mpv.set_property_string("sid", value).await,
      };
      external_subtitle_unavailable |= result.is_err();
    }
    if external_subtitle_unavailable {
      warnings.push(PlaybackWarning::ExternalSubtitleUnavailable);
    }

    let mut baseline = self.last_transport.clone();
    baseline.connected = true;
    baseline.paused = self.presentation_held();
    baseline.time_pos = start_position_seconds;
    baseline.duration = runtime_seconds.unwrap_or_default();
    let sample = collect_player_state_sample(&self.mpv).await;
    let mut transport = if sample.is_connected() {
      sample.merge(&baseline)
    } else {
      baseline
    };
    // The load boundary is authoritative for the new item's initial transport.
    // A late property response can still describe the replaced file.
    transport.connected = true;
    transport.paused = self.presentation_held();
    transport.time_pos = start_position_seconds;
    self.record_transport(&transport);
    let active = self
      .active
      .as_ref()
      .ok_or(PlaybackError::NoActivePlayback)?;
    if !self.report_start(active, &transport).await {
      warnings.push(PlaybackWarning::PlaybackStartNotReported);
    }
    self.last_progress_report_at = Some(Instant::now());
    self.refresh_tools().await;

    Ok(PlaybackOutcome {
      snapshot: self.snapshot_with_transport(transport),
      warnings,
    })
  }

  async fn resolve(&self, request: PlayableRequest) -> Result<ResolvedPlayback, PlaybackError> {
    let start_position_seconds = request.start_position_seconds()?;
    let audio_track_key =
      AudioTrackKey::new(request.series_id.as_deref().unwrap_or(&request.item_id));
    let prepared = prepare_media(
      self.server.as_ref(),
      PreparationRequest {
        item_id: request.item_id.clone(),
        start_position_seconds,
        selection: request.selection,
        runtime_seconds: request.runtime_seconds,
        original_language: request.original_language,
      },
      PreparationPreferences {
        original_audio_enabled: self.original_audio_enabled,
        subtitle_languages: self.subtitle_languages.clone(),
        remembered_audio: audio_track_key
          .as_ref()
          .and_then(|key| self.audio_tracks.as_ref()?.get(key)),
        remembered_subtitle: audio_track_key
          .as_ref()
          .and_then(|key| self.audio_tracks.as_ref()?.get_subtitle(key)),
      },
    )
    .await?;
    let PlaybackResolution {
      media_source,
      play_session_id,
      stream_url,
      external_subtitles,
    } = prepared.resolution;
    Ok(ResolvedPlayback {
      volume_key: request.volume_key,
      active: ActivePlayback {
        now_playing: NowPlayingItem {
          item_id: request.item_id,
          title: request.title,
          item_type: request.item_type,
          series_id: request.series_id,
          runtime_seconds: prepared.runtime_seconds,
          start_position_seconds,
          play_method: jellypilot_sdk::playback::play_method(&media_source).to_owned(),
          original_language: prepared.original_language,
        },
        media_source_id: media_source.id,
        preview_media: PreviewMedia::new(stream_url),
        play_session_id,
        audio_stream_index: prepared.audio_stream_index,
        subtitle_stream_index: prepared.subtitle_stream_index,
        media_streams: media_source.media_streams,
        loaded_external_subtitle_indexes: Vec::new(),
        last_known_position_seconds: start_position_seconds,
        audio_track_key,
      },
      external_subtitles,
      external_subtitle_unavailable: prepared.external_subtitle_unavailable,
      selected_external_subtitle_index: prepared.selected_external_subtitle_index,
      mpv_audio_index: prepared.mpv_audio_index,
      mpv_subtitle_index: prepared.mpv_subtitle_index,
    })
  }

  fn require_active(&self) -> Result<&ActivePlayback, PlaybackError> {
    self.active.as_ref().ok_or(PlaybackError::NoActivePlayback)
  }

  fn record_transport(&mut self, transport: &PlayerState) {
    let Some(active) = self.active.as_mut() else {
      return;
    };
    if transport.connected && checked_seconds_to_ticks(transport.time_pos).is_ok() {
      active.last_known_position_seconds = transport.time_pos;
      self.last_transport = transport.clone();
    }
  }

  async fn collect_transport(&self) -> Option<PlayerState> {
    let sample = collect_player_state_sample(&self.mpv).await;
    if !sample.is_connected() {
      return None;
    }
    Some(sample.merge(&self.last_transport))
  }

  async fn read_volume(&self) -> Result<f64, PlaybackError> {
    let value = self.mpv.get_property("volume").await;
    let volume = match value {
      Ok(PropertyValue::Number(volume)) => Some(volume),
      _ => None,
    };
    match volume.filter(|volume| validate_volume(*volume).is_ok()) {
      Some(volume) => Ok(volume),
      None => {
        log::warn!("could not read a valid MPV volume");
        Err(PlaybackError::MpvControlFailed)
      }
    }
  }

  async fn read_mute(&self) -> Option<bool> {
    match self.mpv.get_property("mute").await {
      Ok(PropertyValue::Bool(muted)) => Some(muted),
      _ => {
        log::warn!("could not read MPV mute state");
        None
      }
    }
  }

  async fn capture_volume(&mut self) {
    self.pending_end_reason = self.take_terminal_end_reason().await;
    if self.active.is_some() && self.active_transport_matches_mpv && !self.unloading {
      let volume = self.read_volume().await;
      // The script may have finalized this file while get_property was in
      // flight. Drain its ordered message before trusting the sampled value.
      self.pending_end_reason = self.take_terminal_end_reason().await;
      if !self.unloading {
        if let Ok(volume) = volume {
          self.remember_volume(volume);
        }
      }
      if self.volume_observer.is_none() && self.volume_memory_enabled && !self.unloading {
        self.observe_volume().await;
      }
    }
  }

  fn remember_volume(&mut self, volume: f64) {
    let previous = self.observed_volume.replace(volume);
    if self.volume_memory_is_enabled()
      && self
        .volume_preference
        .as_ref()
        .is_none_or(|preference| preference.snapshot().0 == self.volume_preference_revision)
      && previous.is_some_and(|previous| previous != volume)
    {
      if let (Some(store), Some(key)) = (&mut self.volume_memory, &self.active_volume_key) {
        if let Err(error) = store.remember(key, volume) {
          log::warn!("could not persist season volume: {error}");
        }
      }
    }
  }

  fn reset_volume_session(&mut self) {
    self.active_volume_key = None;
    self.active_volume_generation = None;
    self.observed_volume = None;
    self.startup_volume = None;
    self.pending_mute = None;
    self.volume_observer = None;
    self.playback_events = None;
    self.pending_end_reason = None;
    self.unloading = false;
  }

  async fn observe_volume(&mut self) {
    if !self.volume_memory_enabled || self.volume_memory.is_none() {
      return;
    }
    if self.next_volume_observer > 1
      && self
        .mpv
        .unobserve_property(self.next_volume_observer - 1)
        .await
        .is_err()
    {
      log::warn!("could not retire MPV volume observer");
    }
    let observer = self.next_volume_observer;
    self.next_volume_observer += 1;
    self.volume_observer_initial = true;
    self.playback_events = self.mpv.events();
    match self.mpv.observe_property(observer, "volume").await {
      Ok(()) => self.volume_observer = Some(observer),
      Err(_) => log::warn!("could not observe MPV volume changes"),
    }
  }
  async fn load_resolved(
    &mut self,
    resolved: &ResolvedPlayback,
    file_options: Vec<String>,
  ) -> bool {
    let Some(events) = self.mpv.events() else {
      self.load_event_boundary = LoadEventBoundary::Settled;
      return false;
    };
    self.take_terminal_end_reason().await;
    self.retire_tools();
    self.load_event_boundary = LoadEventBoundary::AwaitingStart;
    // From this point MPV may already have accepted the replacement even if
    // the awaiting Rust future is cancelled. Keep the previous server item for
    // stop attribution, but never sample the replacement transport into it.
    self.active_transport_matches_mpv = false;

    if self
      .mpv
      .loadfile_with_options(
        resolved.active.preview_media.url.as_str(),
        Some(resolved.active.now_playing.start_position_seconds),
        resolved.mpv_audio_index,
        resolved.mpv_subtitle_index,
        file_options,
      )
      .await
      .is_err()
    {
      log::warn!("MPV rejected the resolved media loadfile command");
      return false;
    }

    load_completed_with_timeout(MPV_FILE_LOAD_TIMEOUT, async {
      loop {
        let Ok(event) = events.recv().await else {
          return false;
        };
        self.handle_unload_hook(&event);
        if let Some(reason) = self.load_event_boundary.observe(&event) {
          log::warn!("MPV could not load the resolved media: {reason:?}");
          return false;
        }
        if self.load_event_boundary == LoadEventBoundary::Settled {
          self.unloading = false;
          // Events still queued for the outgoing observer describe its option
          // reset, not a user adjustment belonging to the replacement.
          self.volume_observer = None;
          return true;
        }
      }
    })
    .await
  }

  async fn cleanup_failed_load(&mut self, previous: Option<&ActivePlayback>) {
    self.retire_preview_source();
    self.reset_volume_session();
    self.last_progress_report_at = None;
    self.load_event_boundary = LoadEventBoundary::Settled;
    self.active_transport_matches_mpv = false;
    self.last_transport = PlayerState::default();
    self.mpv.stop().await;
    if let Some(previous) = previous {
      let _ = self.report_stop(previous).await;
    }
    self.active = None;
    self.retire_tools();
  }

  /// Snapshot the outgoing process's fullscreen flag so the next process a
  /// play starts can restore the window state. A dead or disconnected
  /// process yields `None`, leaving the next start at MPV's own default.
  async fn capture_fullscreen(&self) -> Option<bool> {
    match self.mpv.get_property("fullscreen").await {
      Ok(PropertyValue::Bool(fullscreen)) => Some(fullscreen),
      _ => None,
    }
  }

  async fn unload_before_quit(&mut self) {
    self.retire_preview_source();
    if self.unloading || self.active.is_none() {
      return;
    }
    let Some(events) = self.mpv.events() else {
      return;
    };
    if self.mpv.stop_playback().await.is_err() {
      return;
    }
    // Service on_unload before quit closes IPC, including the final local
    // adjustment. If MPV is broken, process cleanup remains authoritative.
    let _ = tokio::time::timeout(MPV_FILE_LOAD_TIMEOUT, async {
      while let Ok(event) = events.recv().await {
        self.handle_unload_hook(&event);
        if event.event == "end-file" || event.event == "shutdown" {
          break;
        }
      }
    })
    .await;
  }

  fn handle_unload_hook(&mut self, event: &MpvEvent) {
    let Some(args) = event.args.as_deref() else {
      return;
    };
    if event.event != "client-message"
      || args.first().map(String::as_str) != Some("jellypilot-volume-unload")
    {
      return;
    }
    self.unloading = true;
    self.retire_preview_source();
    let generation = args.get(1).and_then(|value| value.parse::<u64>().ok());
    if generation.is_none() || generation != self.active_volume_generation {
      return;
    }
    // Lua samples inside on_unload before MPV restores option backups. The
    // message is queued before end-file; querying MPV here would be too late.
    if let Some(volume) = args
      .get(2)
      .and_then(|value| value.parse::<f64>().ok())
      .filter(|volume| validate_volume(*volume).is_ok())
    {
      self.remember_volume(volume);
    }
    self.pending_mute = args.get(3).and_then(|value| value.parse::<bool>().ok());
  }
  async fn take_terminal_end_reason(&mut self) -> Option<PlaybackEndReason> {
    let events = self.playback_events.clone().or_else(|| self.mpv.events())?;
    let mut reason = self.pending_end_reason.take();
    while let Ok(event) = events.try_recv() {
      self.handle_unload_hook(&event);
      if event.event == "property-change"
        && event.name.as_deref() == Some("volume")
        && event.id == self.volume_observer
        && self.volume_observer.is_some()
        && !self.unloading
      {
        if self.volume_observer_initial {
          self.volume_observer_initial = false;
          continue;
        }
        if let Some(volume) = event
          .data
          .as_ref()
          .and_then(serde_json::Value::as_f64)
          .filter(|volume| validate_volume(*volume).is_ok())
        {
          self.remember_volume(volume);
        }
      }
      if event.event == "client-message" {
        if let Some(message) = event.args.as_ref().and_then(|args| args.first()) {
          self.pending_client_messages.push(message.clone());
        }
      }
      reason = self.load_event_boundary.observe(&event).or(reason);
    }
    reason
  }

  async fn settle_disconnected_previous(&mut self) -> Vec<PlaybackWarning> {
    if self.active.is_none() {
      return Vec::new();
    }

    let reason = self.take_terminal_end_reason().await;
    if reason.is_none() {
      if let Some(transport) = self.collect_transport().await {
        self.record_transport(&transport);
        return Vec::new();
      }
    }
    self.retire_preview_source();

    let active = self.active.clone();
    self.pending_fullscreen = self.capture_fullscreen().await;
    if reason != Some(PlaybackEndReason::EndOfFile) {
      self.pending_mute = None;
    }
    self.startup_volume = None;
    self.active_volume_key = None;
    self.observed_volume = None;
    self.volume_observer = None;
    self.playback_events = None;
    self.pending_end_reason = None;
    self.unloading = false;
    self.last_progress_report_at = None;
    self.load_event_boundary = LoadEventBoundary::Settled;
    self.active_transport_matches_mpv = false;
    self.last_transport = PlayerState::default();
    let _ = self.mpv.quit().await;
    let warnings = match active {
      Some(active) => warning_for_reporting(
        self.report_stop(&active).await,
        PlaybackWarning::PreviousPlaybackStopNotReported,
      ),
      None => Vec::new(),
    };
    self.active = None;
    self.retire_tools();
    warnings
  }

  async fn finish_ended_playback(&mut self, reason: PlaybackEndReason) -> PlaybackRefreshOutcome {
    self.retire_preview_source();
    let active = self.active.clone();
    self.pending_fullscreen = self.capture_fullscreen().await;
    if reason != PlaybackEndReason::EndOfFile {
      self.pending_mute = None;
    } else if !self.unloading {
      self.pending_mute = self.read_mute().await;
    }
    self.startup_volume = None;
    self.active_volume_key = None;
    self.observed_volume = None;
    self.volume_observer = None;
    self.playback_events = None;
    self.pending_end_reason = None;
    self.unloading = false;
    self.last_progress_report_at = None;
    self.load_event_boundary = LoadEventBoundary::Settled;
    self.active_transport_matches_mpv = false;
    self.last_transport = PlayerState::default();
    let _ = self.mpv.quit().await;
    let warnings = match active {
      Some(active) => warning_for_reporting(
        self.report_stop(&active).await,
        PlaybackWarning::PlaybackStopNotReported,
      ),
      None => Vec::new(),
    };
    self.active = None;
    self.retire_tools();

    PlaybackRefreshOutcome {
      snapshot: self.snapshot_with_transport(PlayerState::default()),
      state: PlaybackRefreshState::Ended(reason),
      warnings,
    }
  }

  fn snapshot_with_transport(&self, transport: PlayerState) -> PlaybackSnapshot {
    PlaybackSnapshot {
      tools: if self.active_transport_matches_mpv {
        self.tools.clone()
      } else {
        PlaybackToolsView::default()
      },
      now_playing: self
        .active
        .as_ref()
        .map(|active| active.now_playing.clone()),
      transport,
    }
  }

  fn control_outcome(&self, transport: PlayerState, reported: bool) -> PlaybackOutcome {
    PlaybackOutcome {
      snapshot: self.snapshot_with_transport(transport),
      warnings: warning_for_reporting(reported, PlaybackWarning::PlaybackProgressNotReported),
    }
  }

  async fn report_start(&self, active: &ActivePlayback, transport: &PlayerState) -> bool {
    reporting_succeeded_with_timeout(
      PLAYBACK_REPORT_TIMEOUT,
      self
        .server
        .report_playback_start(playback_report(active, transport)),
    )
    .await
  }

  async fn report_progress_for_transport(&self, transport: &PlayerState) -> bool {
    let Some(active) = self.active.as_ref() else {
      return false;
    };
    reporting_succeeded_with_timeout(
      PLAYBACK_REPORT_TIMEOUT,
      self
        .server
        .report_playback_progress(playback_report(active, transport)),
    )
    .await
  }

  async fn report_progress_now(&mut self, transport: &PlayerState) -> bool {
    let reported = self.report_progress_for_transport(transport).await;
    self.last_progress_report_at = Some(Instant::now());
    reported
  }

  async fn report_stop(&self, active: &ActivePlayback) -> bool {
    reporting_succeeded_with_timeout(
      PLAYBACK_REPORT_TIMEOUT,
      self.server.report_playback_stop(PlaybackStopReport {
        item_id: active.now_playing.item_id.clone(),
        media_source_id: active.media_source_id.clone(),
        play_session_id: active.play_session_id.clone(),
        position_ticks: checked_seconds_to_ticks(active.last_known_position_seconds).ok(),
      }),
    )
    .await
  }
}

#[derive(Clone)]
struct ActivePlayback {
  now_playing: NowPlayingItem,
  media_source_id: String,
  preview_media: Arc<PreviewMedia>,
  play_session_id: Option<String>,
  audio_stream_index: Option<i32>,
  subtitle_stream_index: Option<i32>,
  media_streams: Vec<MediaStream>,
  loaded_external_subtitle_indexes: Vec<i32>,
  last_known_position_seconds: f64,
  audio_track_key: Option<AudioTrackKey>,
}
fn playback_report(active: &ActivePlayback, transport: &PlayerState) -> PlaybackReport {
  PlaybackReport {
    item_id: active.now_playing.item_id.clone(),
    media_source_id: active.media_source_id.clone(),
    play_session_id: active.play_session_id.clone(),
    position_ticks: checked_seconds_to_ticks(transport.time_pos).ok(),
    is_paused: transport.paused,
    is_muted: transport.muted,
    volume_level: volume_level(transport.volume),
    audio_stream_index: active.audio_stream_index,
    subtitle_stream_index: active.subtitle_stream_index,
    play_method: active.now_playing.play_method.clone(),
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoadEventBoundary {
  Settled,
  AwaitingStart,
  Loading,
}

impl LoadEventBoundary {
  fn observe(&mut self, event: &MpvEvent) -> Option<PlaybackEndReason> {
    match *self {
      Self::Settled => playback_end_reason(event),
      Self::AwaitingStart => match event.event.as_str() {
        "start-file" => {
          *self = Self::Loading;
          None
        }
        "file-loaded" => {
          *self = Self::Settled;
          None
        }
        _ => None,
      },
      Self::Loading => match event.event.as_str() {
        "file-loaded" => {
          *self = Self::Settled;
          None
        }
        "end-file" if event.reason.as_deref() == Some("redirect") => {
          *self = Self::AwaitingStart;
          None
        }
        "end-file" => {
          *self = Self::Settled;
          playback_end_reason(event)
        }
        _ => None,
      },
    }
  }
}

struct ResolvedPlayback {
  volume_key: Option<SeasonVolumeKey>,
  active: ActivePlayback,
  external_subtitles: Vec<ExternalSubtitle>,
  external_subtitle_unavailable: bool,
  selected_external_subtitle_index: Option<i32>,
  mpv_audio_index: Option<i64>,
  mpv_subtitle_index: Option<i64>,
}

struct PlayableRequest {
  volume_key: Option<SeasonVolumeKey>,
  item_id: String,
  title: String,
  item_type: String,
  runtime_seconds: Option<f64>,
  resume_position_seconds: Option<f64>,
  position: PlaybackStartPosition,
  selection: PlaybackSelection,
  series_id: Option<String>,
  original_language: Option<String>,
}

impl PlayableRequest {
  fn from_playable(
    playable: Playable,
    position: PlaybackStartPosition,
    selection: PlaybackSelection,
  ) -> Result<Self, PlaybackError> {
    match playable {
      Playable::Library(item) => {
        validate_item_type(&item.item_type)?;
        Ok(Self {
          volume_key: season_volume_key(
            &item.item_type,
            item.series_id.as_deref(),
            item.season_number,
          ),
          item_id: item.id,
          title: item_title(
            &item.name,
            &item.item_type,
            item.series_name.as_deref(),
            item.season_number,
            item.episode_number,
          ),
          item_type: item.item_type,
          runtime_seconds: item.runtime_seconds,
          resume_position_seconds: item.resume_position_seconds,
          position,
          selection,
          series_id: item.series_id,
          original_language: None,
        })
      }
      Playable::Detail(item) => {
        validate_item_type(&item.item_type)?;
        if !item.can_play {
          return Err(PlaybackError::ItemNotPlayable);
        }
        Ok(Self {
          volume_key: season_volume_key(
            &item.item_type,
            item.series_id.as_deref(),
            item.season_number,
          ),
          item_id: item.id,
          title: item_title(
            &item.name,
            &item.item_type,
            item.series_name.as_deref(),
            item.season_number,
            item.episode_number,
          ),
          item_type: item.item_type,
          runtime_seconds: item.runtime_seconds,
          resume_position_seconds: item.resume_position_seconds,
          position,
          selection,
          series_id: item.series_id,
          original_language: item.original_language,
        })
      }
      Playable::Media(item) => {
        validate_item_type(&item.item_type)?;
        Ok(Self {
          volume_key: season_volume_key(
            &item.item_type,
            item.series_id.as_deref(),
            item.parent_index_number,
          ),
          item_id: item.id,
          title: item_title(
            &item.name,
            &item.item_type,
            item.series_name.as_deref(),
            item.parent_index_number,
            item.index_number,
          ),
          item_type: item.item_type,
          runtime_seconds: item
            .run_time_ticks
            .filter(|ticks| *ticks >= 0)
            .map(ticks_to_seconds),
          resume_position_seconds: None,
          position,
          selection,
          series_id: item.series_id,
          original_language: None,
        })
      }
    }
  }

  fn start_position_seconds(&self) -> Result<f64, PlaybackError> {
    let seconds = match self.position {
      PlaybackStartPosition::Beginning => 0.0,
      PlaybackStartPosition::Resume => self.resume_position_seconds.unwrap_or(0.0),
      PlaybackStartPosition::At(seconds) => seconds,
    };
    checked_seconds_to_ticks(seconds)?;
    Ok(seconds)
  }
}

fn season_volume_key(
  item_type: &str,
  series_id: Option<&str>,
  season: Option<i32>,
) -> Option<SeasonVolumeKey> {
  if item_type != "Episode" {
    return None;
  }
  SeasonVolumeKey::new(series_id?, season?)
}

fn validate_item_type(item_type: &str) -> Result<(), PlaybackError> {
  if matches!(item_type, "Movie" | "Episode") {
    Ok(())
  } else {
    Err(PlaybackError::UnsupportedItemType)
  }
}

fn validate_volume(volume: f64) -> Result<(), PlaybackError> {
  if volume.is_finite() && volume >= 0.0 {
    Ok(())
  } else {
    Err(PlaybackError::InvalidVolume)
  }
}

async fn load_completed_with_timeout(
  timeout: Duration,
  wait_for_load: impl Future<Output = bool>,
) -> bool {
  tokio::time::timeout(timeout, wait_for_load)
    .await
    .unwrap_or(false)
}

fn warning_for_reporting(reported: bool, warning: PlaybackWarning) -> Vec<PlaybackWarning> {
  if reported {
    Vec::new()
  } else {
    vec![warning]
  }
}

fn playback_end_reason(event: &MpvEvent) -> Option<PlaybackEndReason> {
  if event.event != "end-file" {
    return None;
  }
  match event.reason.as_deref() {
    Some("eof") => Some(PlaybackEndReason::EndOfFile),
    Some("redirect") => None,
    _ => Some(PlaybackEndReason::Error),
  }
}

fn parse_track_list(json: &str) -> Result<Vec<TrackInfo>, PlaybackError> {
  let values: Vec<serde_json::Value> =
    serde_json::from_str(json).map_err(|_| PlaybackError::TrackUnavailable)?;
  let mut tracks = Vec::new();
  for value in values {
    let Some(id) = value.get("id").and_then(serde_json::Value::as_i64) else {
      continue;
    };
    let Some(track_type) = value.get("type").and_then(serde_json::Value::as_str) else {
      continue;
    };
    if !matches!(track_type, "audio" | "sub") {
      continue;
    }
    tracks.push(TrackInfo {
      id,
      track_type: track_type.to_owned(),
      title: value
        .get("title")
        .and_then(|value| value.as_str())
        .map(str::to_owned),
      language: value
        .get("lang")
        .and_then(|value| value.as_str())
        .map(str::to_owned),
      selected: value
        .get("selected")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false),
      codec: value
        .get("codec")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned),
      subtitle_role: if track_type == "sub" {
        match value
          .get("main-selection")
          .and_then(serde_json::Value::as_i64)
        {
          Some(0) => Some(SubtitleRole::Primary),
          Some(1) => Some(SubtitleRole::Secondary),
          _ if value.get("selected").and_then(serde_json::Value::as_bool) == Some(true) => {
            Some(SubtitleRole::Primary)
          }
          _ => None,
        }
      } else {
        None
      },
      provider_index: None,
    });
  }
  Ok(tracks)
}

fn assign_provider_indexes(
  tracks: &mut [TrackInfo],
  streams: &[MediaStream],
  loaded_external_subtitle_indexes: &[i32],
) {
  for track_type in ["audio", "sub"] {
    for (position, track) in tracks
      .iter_mut()
      .filter(|track| track.track_type == track_type)
      .enumerate()
    {
      track.provider_index = provider_index_for_mpv_track(
        streams,
        track_type,
        position,
        loaded_external_subtitle_indexes,
      );
    }
  }
}

fn provider_index_for_mpv_track(
  streams: &[MediaStream],
  track_type: &str,
  position: usize,
  loaded_external_subtitle_indexes: &[i32],
) -> Option<i32> {
  let provider_type = if track_type == "audio" {
    "Audio"
  } else {
    "Subtitle"
  };
  let mut internal = streams
    .iter()
    .filter(|stream| stream.stream_type == provider_type && !stream.is_external);
  let internal_count = internal.clone().count();
  if position < internal_count {
    return internal.nth(position).map(|stream| stream.index);
  }
  if track_type != "sub" {
    return None;
  }
  loaded_external_subtitle_indexes
    .get(position - internal_count)
    .copied()
}

fn direct_playback_file_options(play_method: &str, configured_args: &[String]) -> Vec<String> {
  if !matches!(play_method, "DirectPlay" | "DirectStream" | "Transcode") {
    return Vec::new();
  }
  DIRECT_PLAYBACK_CACHE_OPTIONS
    .iter()
    .filter(|(name, _)| !has_mpv_option(configured_args, name))
    .map(|(_, option)| (*option).to_owned())
    .collect()
}

// `loadfile` receives comma-separated options. Admit complete, known-safe values,
// never a general option prefix, so a saved process argument cannot inject a file option.
// A later process-only value retires an earlier supported value instead of being
// overridden again at every load.
fn per_file_preferences(args: &[String]) -> Vec<String> {
  let mut hwdec = None;
  let mut cache = None;
  for argument in args {
    let Some(option) = argument.strip_prefix("--") else {
      continue;
    };
    let name = option.split('=').next().unwrap_or_default();
    match name {
      "hwdec" => hwdec = matches!(option, "hwdec=auto-safe" | "hwdec=no").then_some(option),
      "demuxer-max-bytes" => {
        cache = matches!(
          option,
          "demuxer-max-bytes=128MiB"
            | "demuxer-max-bytes=256MiB"
            | "demuxer-max-bytes=512MiB"
            | "demuxer-max-bytes=1GiB"
        )
        .then_some(option)
      }
      "no-hwdec" => hwdec = None,
      _ => {}
    }
  }
  hwdec.into_iter().chain(cache).map(str::to_owned).collect()
}

#[cfg(test)]
mod e2e_tests;
