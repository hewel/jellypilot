//! Playback surface (ADR 0029): the MPV playback session and its projected
//! player-bar view, seek/volume previews, track popovers, player artwork, and
//! the folded-in remote Playback Target cluster bridged to the resource-owning
//! [`remote`] runtime (lifecycle, command translation, and registration).
//!
//! Two entry points share the private helpers below: [`update`] reduces
//! [`PlaybackMessage`] and [`update_remote`] reduces [`RemoteMessage`]; each
//! also records the diagnostics/toast follow-ups its cluster produces, so the
//! top-level router is a plain delegation. `quit_requested` is the shell's
//! quit-handshake flag, computed by the router so this module never reads
//! window/shell state.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use iced::Task;
use jellypilot_auth::login::ConnectionPhase;
use jellypilot_core::audio_tracks::AudioTrackStore;
use jellypilot_core::config::{IntroMode, Settings};
use jellypilot_core::diagnostics::{coalescing_key, DiagnosticCategory, DiagnosticLevel};
use jellypilot_core::now_playing_adjustments::{
  Adjustments, Command as AdjustmentCommand, Control, Input as AdjustmentInput, Values,
};
use jellypilot_core::request_gate::{RemotePlayToken, RemoteToken, RequestGate, SessionToken};
use jellypilot_core::volume_memory::SeasonVolumeStore;
use jellypilot_core::watchlist::ProfileScope;
use jellypilot_media_server::artwork::{ArtworkSizeClass, DerivedArtwork};
use jellypilot_media_server::{
  ticks_to_seconds, VideoLibraryItem, VideoSeasonEpisodes, VideoSeasonEpisodesRequest,
};
use jellypilot_mpv::configured_mpv_args;
use jellypilot_mpv::playback::{
  media_item_from_playable, rich_playable, Playable, PlaybackController, PlaybackControllerConfig,
  PlaybackSelection, PlaybackStartPosition, PlaybackWarning, VolumeMemoryPreference,
};
use jellypilot_mpv::playback_session::{
  AdjacentAvailability, AdjacentDirection, ControllerAcceptance, ControllerCommand,
  ControllerSettlement, EffectId, PlaybackEffect, PlaybackEvent, PlaybackInput, PlaybackIntent,
  PlaybackNotice, PlaybackSession, PlaybackStep, PlaybackTransition, SessionView,
};
use jellypilot_mpv::remote_commands::{
  remote_command_action, RemoteCommandAction, RemotePlaybackIntent,
};
use jellypilot_session::{JellyfinCommand, RemoteControlState};

use crate::i18n::UiText;
use crate::tray::TrayAction;
use jellypilot_mpv::playback::PlaybackError;

use super::accounts;
use super::artwork::{ImageCollection, ImagePriority, ImageSpec};
use super::kernel::Kernel;
use super::message::{Message, PlaybackMessage, RemoteMessage, SettingsMessage};
use super::state::{intro_skip_mode, NoticeLevel, PlaybackControllerHandle};

pub(crate) mod remote;
pub(crate) mod tools;
pub(crate) mod viewing_queue;

pub(crate) const PLAYER_IMAGE_KEY: &str = "now-playing";
pub(crate) const PLAYER_THUMBNAIL_KEY: &str = "now-playing-thumbnail";
pub(crate) const PLAYER_LOGO_KEY: &str = "now-playing-logo";

#[derive(Clone)]
pub enum QueueState {
  Unavailable,
  Loading,
  Ready(Vec<VideoLibraryItem>),
  Failed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct QueueSeasonKey {
  series_id: String,
  season_number: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ActiveQueueLoad {
  session: SessionToken,
  generation: u64,
  season: QueueSeasonKey,
}

struct AccountPlaybackHandoff {
  generation: u64,
  settlement: Option<Result<(), String>>,
}

pub(crate) struct AccountHandoffStart {
  pub task: Task<Message>,
  pub playback_cleanup: Option<Result<(), String>>,
}

/// One playback reduction: the task tree to run plus the session's lifecycle
/// transition, which the router consumes for embedded Back navigation.
pub struct PlaybackUpdate {
  pub task: Task<Message>,
  pub transition: PlaybackTransition,
}

impl PlaybackUpdate {
  fn without_transition(task: Task<Message>) -> Self {
    Self {
      task,
      transition: PlaybackTransition::default(),
    }
  }
}

/// Shared only with tasks for one controller. Configuration snapshots and the
/// live memory preference have separate revisions because MPV arguments may
/// change without a volume-memory transition.
struct ControllerConfiguration {
  revision: AtomicU64,
  volume_memory: VolumeMemoryPreference,
}

impl Default for ControllerConfiguration {
  fn default() -> Self {
    Self {
      revision: AtomicU64::new(0),
      volume_memory: VolumeMemoryPreference::new(true),
    }
  }
}

impl ControllerConfiguration {
  fn publish(&self, enabled: bool) -> u64 {
    // Publish without waiting for the controller lock: an in-flight start may
    // still be resolving media when the user disables restoration/persistence.
    self.volume_memory.set_enabled(enabled);
    self.revision.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
  }

  fn invalidate_pending(&self) {
    // Shutdown still needs the last desired gate to capture the old account's
    // final accepted volume. Retire config snapshots without disabling memory.
    self.revision.fetch_add(1, Ordering::AcqRel);
  }
}

/// Playback surface slice: the playback session machine and its projected
/// view, the resolved current/adjacent playables, the MPV controller handle,
/// seek/volume previews, track popover flags, player-bar artwork, and the
/// remote Playback Target runtime.
pub struct Surface {
  pub notice: Option<UiText>,
  pub artwork: ImageCollection,
  pub artwork_enabled: bool,
  pub controller: Option<PlaybackControllerHandle>,
  controller_configuration: Arc<ControllerConfiguration>,
  pub session: PlaybackSession,
  account_admission: Option<jellypilot_sdk::PlaybackAdmission>,
  pub view: SessionView,
  pub playable: Option<Playable>,
  pub pending_playable: Option<Playable>,
  pub adjacent_playables: [Option<Playable>; 2],
  pub queue: QueueState,
  queue_session: Option<SessionToken>,
  queue_season: Option<QueueSeasonKey>,
  queue_generation: u64,
  active_queue_load: Option<ActiveQueueLoad>,
  pub queue_menu_open: bool,
  pub viewing_queue: viewing_queue::QueueSurface,
  pub tools: tools::ToolsSurface,
  /// Resource-owning remote target runtime; its view/token gate all remote
  /// readiness, event, and teardown decisions.
  pub remote: remote::Runtime,
  /// The current presentation lease (ADR 0043): commands capture it at
  /// dispatch and the IPC writer reads it when their unpause is written.
  /// Close revokes the lease permanently and mints a fresh held one, so work
  /// admitted before the close can never unpause again; an ordinary Show
  /// clears only the fresh lease. External MPV ignores it.
  pub(crate) presentation_hold: Arc<AtomicBool>,
  /// Clone of the embedded controller's MPV client, retained so the close
  /// path can enqueue `pause=true` directly on the serialized writer without
  /// waiting on the controller mutex.
  presentation_client: Option<jellypilot_mpv::MpvClient>,
  /// An explicit play command waiting for a visible window. Replaced by a
  /// newer command and cancelled by a close or an open timeout.
  pending_play: Option<PendingPlay>,
  /// The docked player bar's last visible content, captured when Now Playing
  /// clears so the view layer can draw its exit reveal (motion contract).
  pub(crate) retained_player_bar: Option<crate::app::view::motion::RetainedPlayerBar>,
  account_playback_handoff: Option<AccountPlaybackHandoff>,
  pub(crate) adjustments: Adjustments,
  pub audio_menu_open: bool,
  pub subtitle_menu_open: bool,
  /// This launch has a usable browsing shell but no selected playback engine.
  pub(crate) playback_unavailable: bool,
}

impl Surface {
  pub fn new(request_gate: &mut RequestGate) -> Self {
    let session = PlaybackSession::default();
    Self {
      playback_unavailable: crate::embedded::playback_unavailable(),
      notice: None,
      artwork: ImageCollection::default(),
      artwork_enabled: true,
      view: session.view(),
      session,
      account_admission: None,
      playable: None,
      pending_playable: None,
      adjacent_playables: [None, None],
      queue: QueueState::Unavailable,
      queue_session: None,
      queue_season: None,
      queue_generation: 0,
      active_queue_load: None,
      queue_menu_open: false,
      viewing_queue: Default::default(),
      tools: Default::default(),
      // Embedded playback starts held: the first admitted window lifts it.
      // This covers start-minimized boots without a separate boot path.
      presentation_hold: Arc::new(AtomicBool::new(crate::embedded::enabled())),
      remote: remote::Runtime::new(request_gate),
      pending_play: None,
      presentation_client: None,
      retained_player_bar: None,
      account_playback_handoff: None,
      adjustments: Adjustments::default(),
      audio_menu_open: false,
      subtitle_menu_open: false,
      controller: None,
      controller_configuration: Arc::default(),
    }
  }
}

/// Playback surface entry point: reduces a [`PlaybackMessage`] and records
/// the diagnostics/toast follow-up for a changed playback notice. The returned
/// transition carries the session's controller acceptance for the router.
pub fn update(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  message: PlaybackMessage,
) -> PlaybackUpdate {
  sync_account_admission(surface, kernel);
  tracing::debug!(
    message = playback_message_name(&message),
    "playback message"
  );
  let previous_notice = surface.notice.as_ref().map(UiText::id);
  let previous_view_notice = surface.view.notice.clone();
  let PlaybackUpdate { task, transition } =
    update_playback(surface, kernel, quit_requested, message);
  let toast_task = record_playback_notice(
    surface,
    kernel,
    previous_notice,
    previous_view_notice.as_ref(),
  );
  PlaybackUpdate {
    task: Task::batch([task, toast_task]),
    transition,
  }
}

/// Remote Playback Target entry point: reduces a [`RemoteMessage`] and
/// records the diagnostics/toast follow-ups for remote-state and notice
/// changes.
pub fn update_remote(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  message: RemoteMessage,
  player_visible: bool,
) -> Task<Message> {
  let previous_state = surface.remote.view().state;
  let previous_notice = kernel.notice.as_ref().map(UiText::id);
  let task = handle_remote(surface, kernel, quit_requested, message, player_visible);
  let toast_task = record_remote_change(surface, kernel, previous_state, previous_notice);
  Task::batch([task, toast_task])
}

fn record_playback_notice(
  surface: &mut Surface,
  kernel: &mut Kernel,
  previous: Option<&str>,
  previous_view_notice: Option<&PlaybackNotice>,
) -> Task<Message> {
  let Some(notice) = surface.notice.clone() else {
    if previous.is_some() {
      kernel.diagnostics.reset_coalescing();
    }
    return Task::none();
  };
  if Some(notice.id()) == previous && surface.view.notice.as_ref() == previous_view_notice {
    return Task::none();
  }
  let level = match &surface.view.notice {
    Some(PlaybackNotice::Warnings(_)) => DiagnosticLevel::Warning,
    _ => DiagnosticLevel::Error,
  };
  let diagnostic = match &surface.view.notice {
    Some(PlaybackNotice::Failed(error)) => error.to_string(),
    Some(PlaybackNotice::CleanupFailed(error)) => error.to_string(),
    Some(PlaybackNotice::Warnings(warnings)) => warnings
      .iter()
      .map(ToString::to_string)
      .collect::<Vec<_>>()
      .join("; "),
    None => "External playback is unavailable because MPV could not be found.".to_owned(),
  };
  let key = coalescing_key("playback", &diagnostic);
  kernel
    .diagnostics
    .record_coalesced(&key, level, DiagnosticCategory::Playback, &diagnostic);

  let toast_level = match level {
    DiagnosticLevel::Error => NoticeLevel::Error,
    _ => NoticeLevel::Warning,
  };
  kernel.show_toast(toast_level, notice)
}

fn record_failed_shutdown_warnings(
  kernel: &mut Kernel,
  warnings: &[PlaybackWarning],
) -> Task<Message> {
  if warnings.is_empty() {
    return Task::none();
  }
  for warning in warnings {
    kernel.diagnostics.record(
      DiagnosticLevel::Warning,
      DiagnosticCategory::Playback,
      format!("Playback cleanup warning: {warning}."),
    );
  }
  kernel.show_toast(
    NoticeLevel::Warning,
    UiText::new("player-reporting-incomplete"),
  )
}

fn record_remote_change(
  surface: &mut Surface,
  kernel: &mut Kernel,
  previous_state: RemoteControlState,
  previous_notice: Option<&str>,
) -> Task<Message> {
  let state = surface.remote.view().state;
  if state != previous_state {
    let (level, message) = match state {
      RemoteControlState::Connecting => {
        (DiagnosticLevel::Info, "Remote playback target connecting.")
      }
      RemoteControlState::Available => (DiagnosticLevel::Info, "Remote playback target available."),
      RemoteControlState::Lost => (
        DiagnosticLevel::Warning,
        "Remote playback target connection lost.",
      ),
      RemoteControlState::Unavailable => (
        DiagnosticLevel::Warning,
        "Remote playback target unavailable.",
      ),
    };
    kernel
      .diagnostics
      .record(level, DiagnosticCategory::RemoteControl, message);
  }
  if let Some(notice) = kernel
    .notice
    .clone()
    .filter(|notice| Some(notice.id()) != previous_notice)
  {
    return kernel.show_toast(NoticeLevel::Warning, notice);
  }
  Task::none()
}

fn remote_notice(kernel: &mut Kernel, id: &'static str, diagnostic: &str) {
  kernel.diagnostics.record(
    DiagnosticLevel::Warning,
    DiagnosticCategory::RemoteControl,
    diagnostic,
  );
  kernel.notice = Some(UiText::new(id));
}

fn playback_error_text(error: PlaybackError) -> UiText {
  UiText::new(match error {
    PlaybackError::MpvNotFound => "player-mpv-not-found",
    PlaybackError::UnsupportedItemType => "player-unsupported-item",
    PlaybackError::ItemNotPlayable => "player-item-not-playable",
    PlaybackError::InvalidStartPosition => "player-invalid-position",
    PlaybackError::InvalidVolume => "player-invalid-volume",
    PlaybackError::PlaybackInfoUnavailable => "player-playback-info-unavailable",
    PlaybackError::MediaSourceUnavailable => "player-source-unavailable",
    PlaybackError::StreamUrlUnavailable => "player-stream-unavailable",
    PlaybackError::SubtitleUrlUnavailable => "player-subtitle-stream-unavailable",
    PlaybackError::TrackUnavailable => "player-track-unavailable",
    PlaybackError::MpvStartFailed => "player-mpv-start-failed",
    PlaybackError::MpvLoadFailed => "player-mpv-load-failed",
    PlaybackError::MpvControlFailed => "player-mpv-control-failed",
    PlaybackError::NoActivePlayback => "player-no-active-playback",
  })
}

/// Re-applies the configured MPV path/arguments: reconfigures the live
/// controller when one exists, otherwise retries discovery. Called by the
/// router after playback-relevant settings mutate (ADR 0029).
pub(crate) fn apply_playback_configuration(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
) -> Task<Message> {
  if surface.playback_unavailable {
    surface.notice = Some(UiText::new("recovery-playback-disabled"));
    return Task::none();
  }
  let config = playback_controller_config(kernel.settings.snapshot());
  let revision = surface
    .controller_configuration
    .publish(kernel.settings.snapshot().remember_season_volume());
  if let Some(controller) = surface.controller.as_ref().map(Arc::clone) {
    let desired = Arc::clone(&surface.controller_configuration);
    return Task::perform(
      async move {
        let mut controller = controller.lock().await;
        controller.synchronize_volume_memory_preference().await;
        if desired.revision.load(Ordering::Acquire) != revision {
          return Ok(());
        }
        let result = controller.configure_for_next_start(config).await;
        controller.synchronize_volume_memory_preference().await;
        result
      },
      |result| Message::Settings(SettingsMessage::PlaybackConfigApplied(result)),
    );
  }
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    return Task::none();
  };
  match discover_playback_controller(kernel, client, config) {
    Ok(mut controller) => {
      surface.controller_configuration = Arc::new(ControllerConfiguration::default());
      surface
        .controller_configuration
        .publish(kernel.settings.snapshot().remember_season_volume());
      controller
        .set_volume_memory_preference(surface.controller_configuration.volume_memory.clone());
      surface.presentation_client = Some(controller.mpv_client());
      surface.controller = Some(Arc::new(tokio::sync::Mutex::new(controller)));
      let _ = surface.session.handle(
        PlaybackInput::Event(Box::new(PlaybackEvent::EngineAvailability(true))),
        Instant::now(),
      );
      sync_playback_projection(surface, kernel, quit_requested);
      surface.notice = None;
      Task::none()
    }
    Err(error) => {
      let _ = surface.session.handle(
        PlaybackInput::Event(Box::new(PlaybackEvent::EngineAvailability(false))),
        Instant::now(),
      );
      sync_playback_projection(surface, kernel, quit_requested);
      surface.notice = Some(playback_error_text(PlaybackError::MpvNotFound));
      let toast_task = kernel.show_toast(
        NoticeLevel::Error,
        playback_error_text(PlaybackError::MpvNotFound),
      );
      Task::batch([
        Task::done(Message::Settings(SettingsMessage::PlaybackConfigApplied(
          Err(error),
        ))),
        toast_task,
      ])
    }
  }
}

/// Re-registers the playback target after the configured name changes.
/// Called by the router after settings mutate (ADR 0029). The runtime owns
/// whether the new desired name re-registers; the client write keeps the
/// shared auth header's device name current either way.
pub(crate) fn refinalize_playback_target(
  surface: &mut Surface,
  kernel: &mut Kernel,
) -> Task<Message> {
  let name = kernel
    .settings
    .snapshot()
    .playback_target_name()
    .unwrap_or("JellyPilot")
    .to_owned();
  if let Some(client) = kernel.client.as_ref() {
    client.set_device_name(name.clone());
  }
  let update = surface
    .remote
    .update(remote::Input::Rename(name), &mut kernel.request_gate);
  if kernel.connection == ConnectionPhase::Connected
    && surface.remote.view().state == RemoteControlState::Available
  {
    kernel.diagnostics.record(
      DiagnosticLevel::Info,
      DiagnosticCategory::RemoteControl,
      "Playback target name changed; remote registration requested.",
    );
  }
  apply_remote_update(surface, kernel, false, update, true)
}

/// Starts the remote Playback Target runtime for the connected account.
/// Called by the router when the login surface connects.
pub(crate) fn start_remote_session(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  if surface.playback_unavailable {
    return Task::none();
  }
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    return Task::none();
  };
  let name = kernel
    .settings
    .snapshot()
    .playback_target_name()
    .unwrap_or("JellyPilot")
    .to_owned();
  let update = surface.remote.update(
    remote::Input::Start { client, name },
    &mut kernel.request_gate,
  );
  apply_remote_update(surface, kernel, false, update, true)
}

const REMOTE_CONNECTION_LOST_NOTICE: &str = "player-remote-connection-lost";
const REMOTE_TRACKS_UNAVAILABLE_NOTICE: &str = "player-remote-tracks-unavailable";

fn handle_remote(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  message: RemoteMessage,
  player_visible: bool,
) -> Task<Message> {
  sync_account_admission(surface, kernel);
  match message {
    RemoteMessage::Completed(completion) => {
      let update = surface.remote.update(
        remote::Input::Completed(completion),
        &mut kernel.request_gate,
      );
      apply_remote_update(surface, kernel, quit_requested, update, player_visible)
    }
    RemoteMessage::Event { remote, event } => {
      let update = surface.remote.update(
        remote::Input::Event { remote, event },
        &mut kernel.request_gate,
      );
      apply_remote_update(surface, kernel, quit_requested, update, player_visible)
    }
    RemoteMessage::PlayResolved {
      remote,
      play,
      result,
      start_position_ticks,
      selection,
    } => {
      // A close or quit that landed after the command was admitted supersedes
      // the in-flight resolution: the item never starts while the
      // presentation is held or the session is shutting down.
      if kernel.sdk.content_mutations_blocked() {
        return Task::none();
      }
      if quit_requested || surface.presentation_hold.load(Ordering::Acquire) {
        kernel.diagnostics.record(
          DiagnosticLevel::Info,
          DiagnosticCategory::RemoteControl,
          "Remote play resolution arrived after the window closed; playback stays paused.",
        );
        return Task::none();
      }
      if remote != surface.remote.token()
        || !kernel.request_gate.is_current_remote(remote)
        || !kernel.request_gate.is_current_remote_play(play)
      {
        return Task::none();
      }
      let Ok(item) = *result else {
        remote_notice(
          kernel,
          "player-remote-item-unavailable",
          "Remote playback item could not be loaded.",
        );
        return Task::none();
      };
      let position = start_position_ticks.map_or(PlaybackStartPosition::Beginning, |ticks| {
        PlaybackStartPosition::At(ticks_to_seconds(ticks))
      });
      let intro = kernel.intro_availability();
      apply_playback_input(
        surface,
        kernel,
        quit_requested,
        PlaybackInput::Intent(Box::new(PlaybackIntent::Start {
          item,
          position,
          intro,
          selection: Box::new(selection),
        })),
      )
      .task
    }
  }
}

/// Applies one runtime update: surfaces its notices, translates accepted
/// commands into playback work, schedules owned futures, and resolves the
/// waiters whose teardown just settled.
fn apply_remote_update(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  update: remote::Update,
  player_visible: bool,
) -> Task<Message> {
  let remote::Update {
    work,
    notices,
    commands,
    settled,
  } = update;
  for notice in notices {
    apply_remote_notice(kernel, notice);
  }
  let mut tasks: Vec<Task<Message>> = work
    .into_iter()
    .map(|work| {
      Task::perform(work.run(), |completion| {
        Message::Remote(RemoteMessage::Completed(completion))
      })
    })
    .collect();
  for (remote, command) in commands {
    tasks.push(handle_remote_command(
      surface,
      kernel,
      quit_requested,
      remote,
      command,
      player_visible,
    ));
  }
  for waiter in settled {
    match waiter {
      remote::Waiter::Quit => {
        if quit_may_exit(surface, quit_requested) {
          tasks.push(iced::exit());
        }
      }
      remote::Waiter::Account(generation) => {
        tasks.push(Task::done(Message::Account(
          accounts::Message::RemoteHandoffSettled { generation },
        )));
      }
      remote::Waiter::Disconnect => {}
    }
  }
  Task::batch(tasks)
}

fn apply_remote_notice(kernel: &mut Kernel, notice: remote::Notice) {
  match notice {
    remote::Notice::StartFailed(error) => remote_notice(
      kernel,
      match error {
        remote::StartError::SessionUnavailable => "player-remote-session-unavailable",
        remote::StartError::ConnectionFailed => "player-remote-connect-failed",
        remote::StartError::CapabilityRegistrationFailed => "player-remote-registration-failed",
      },
      error.diagnostic(),
    ),
    remote::Notice::ValidationPending { reconnected } => remote_notice(
      kernel,
      if reconnected {
        "player-remote-revalidation-pending"
      } else {
        "player-remote-validation-pending"
      },
      if reconnected {
        "Remote playback target reconnected, but server session validation is still pending."
      } else {
        "Remote playback target connected, but server session validation is still pending."
      },
    ),
    remote::Notice::ConnectionLost => remote_notice(
      kernel,
      REMOTE_CONNECTION_LOST_NOTICE,
      "Remote playback connection lost; reconnecting…",
    ),
    remote::Notice::ConnectionRestored => {
      if kernel.notice.as_ref().map(UiText::id) == Some(REMOTE_CONNECTION_LOST_NOTICE) {
        kernel.notice = None;
      }
    }
    remote::Notice::RegistrationFailed => remote_notice(
      kernel,
      "player-remote-registration-failed",
      "Remote playback target capabilities could not be registered.",
    ),
  }
}

fn handle_remote_command(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  remote: RemoteToken,
  command: JellyfinCommand,
  player_visible: bool,
) -> Task<Message> {
  if surface.playback_unavailable {
    surface.notice = Some(UiText::new("recovery-playback-disabled"));
    return Task::none();
  }
  sync_account_admission(surface, kernel);
  if kernel.sdk.content_mutations_blocked() {
    return Task::none();
  }
  let Some(action) = remote_command_action(command, &surface.view) else {
    return Task::none();
  };
  // ADR 0043: an explicit play command needs a visible embedded player. It
  // defers while the presentation is held (window closed) and, for embedded
  // playback, whenever the player is not the visible page — a remote resume
  // on the Home page must surface Now Playing before it unpauses. During
  // the quit handshake commands dispatch normally: the hold still blocks
  // the unpause at the engine and no window is opened. External MPV never
  // defers.
  let player_hidden = surface.presentation_hold.load(Ordering::Acquire)
    || (crate::embedded::enabled() && !player_visible);
  if !quit_requested && player_hidden && remote_action_requires_window(&action, &surface.view) {
    // Capture the resume now; a newer snapshot during Show must not turn it into pause.
    let action = match action {
      RemoteCommandAction::Intent(RemotePlaybackIntent::TogglePaused) => {
        RemoteCommandAction::Intent(RemotePlaybackIntent::SetPaused(false))
      }
      action => action,
    };
    if defer_play(surface, PendingPlay::Remote(remote, action)) {
      return Task::done(Message::Window(
        super::message::WindowMessage::ShowForPlayback,
      ));
    }
    // A newer play command replaced the deferred one; it stays pending.
    return Task::none();
  }
  dispatch_remote_action(surface, kernel, quit_requested, remote, action)
}

/// Runs one translated remote command against the session. Deferred commands
/// re-enter here once the window is admitted, so admission and direct
/// dispatch share one path.
fn dispatch_remote_action(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  remote: RemoteToken,
  action: RemoteCommandAction,
) -> Task<Message> {
  match action {
    RemoteCommandAction::Intent(intent) => {
      if intent.invalidates_remote_play() {
        kernel.request_gate.begin_remote_play();
      }
      // A headless Stop supersedes a deferred play: the window admission must
      // not replay a command the user already replaced. An adjacent command
      // with nothing available changes nothing and leaves the deferral.
      if matches!(intent, RemotePlaybackIntent::Stop) {
        surface.pending_play = None;
      }
      let Some(intent) = intent.into_playback_intent(&surface.view) else {
        remote_notice(
          kernel,
          REMOTE_TRACKS_UNAVAILABLE_NOTICE,
          "Remote track selection ignored because playback tracks are not loaded.",
        );
        return Task::none();
      };
      apply_playback_input(
        surface,
        kernel,
        quit_requested,
        PlaybackInput::Intent(Box::new(intent)),
      )
      .task
    }
    RemoteCommandAction::Play {
      item_id,
      start_position_ticks,
      selection,
    } => {
      let play = kernel.request_gate.begin_remote_play();
      let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
        return Task::none();
      };
      Task::perform(
        async move {
          let item = client.playback().get_item(&item_id).await.map_err(|_| ())?;
          Ok(
            client
              .library()
              .item_detail(item_id)
              .await
              .map(Playable::Detail)
              .unwrap_or_else(|_| Playable::Media(item)),
          )
        },
        move |result| {
          Message::Remote(RemoteMessage::PlayResolved {
            remote,
            play,
            result: Box::new(result),
            start_position_ticks,
            selection,
          })
        },
      )
    }
  }
}

/// Retires the remote target for the shell's quit handshake; the runtime
/// settles [`remote::Waiter::Quit`] once teardown completes. Called by the
/// router's window/tray quit arms.
pub(crate) fn stop_remote_session_for_quit(
  surface: &mut Surface,
  kernel: &mut Kernel,
) -> Task<Message> {
  let update = surface.remote.update(
    remote::Input::Retire(remote::Waiter::Quit),
    &mut kernel.request_gate,
  );
  apply_remote_update(surface, kernel, true, update, true)
}

/// Tray transport actions map onto playback intents. `Show`/`Quit` stay at
/// the top-level router: showing the window routes through the window
/// surface, and Quit owns the shell's quit handshake (ADR 0029).
pub(crate) fn update_tray(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  action: TrayAction,
  player_visible: bool,
) -> Task<Message> {
  sync_account_admission(surface, kernel);
  if kernel.sdk.content_mutations_blocked() {
    return Task::none();
  }
  // ADR 0043: an explicit play command needs a visible embedded player. The
  // presentation hold covers the closed window; for embedded playback a
  // hidden player page (e.g. Home) defers the same way so Now Playing is
  // shown before the command unpauses. External MPV never defers.
  let player_hidden = surface.presentation_hold.load(Ordering::Acquire)
    || (crate::embedded::enabled() && !player_visible);
  match action {
    TrayAction::PlayPause => {
      let resuming = surface
        .view
        .now_playing
        .as_ref()
        .is_some_and(|playing| playing.paused);
      if !quit_requested && player_hidden && resuming {
        if defer_play(surface, PendingPlay::Resume) {
          return Task::done(Message::Window(
            super::message::WindowMessage::ShowForPlayback,
          ));
        }
        // A newer command replaced the deferred one; it stays pending.
        return Task::none();
      }
      apply_playback_input(
        surface,
        kernel,
        quit_requested,
        PlaybackInput::Intent(Box::new(PlaybackIntent::TogglePaused)),
      )
      .task
    }
    TrayAction::Next | TrayAction::Previous => {
      let direction = match action {
        TrayAction::Next => AdjacentDirection::Next,
        _ => AdjacentDirection::Previous,
      };
      let availability = match direction {
        AdjacentDirection::Next => &surface.view.adjacent.next,
        AdjacentDirection::Previous => &surface.view.adjacent.previous,
      };
      if !quit_requested
        && player_hidden
        && matches!(availability, AdjacentAvailability::Available { .. })
      {
        if defer_play(surface, PendingPlay::Adjacent(direction)) {
          return Task::done(Message::Window(
            super::message::WindowMessage::ShowForPlayback,
          ));
        }
        // A newer command replaced the deferred one; it stays pending.
        return Task::none();
      }
      apply_local_playback_intent(
        surface,
        kernel,
        quit_requested,
        PlaybackIntent::PlayAdjacent(direction),
      )
      .task
    }
    TrayAction::Mute => {
      let Some(muted) = surface
        .view
        .now_playing
        .as_ref()
        .map(|playing| playing.muted)
      else {
        return Task::none();
      };
      apply_playback_input(
        surface,
        kernel,
        quit_requested,
        PlaybackInput::Intent(Box::new(PlaybackIntent::SetMuted(!muted))),
      )
      .task
    }
    TrayAction::Show | TrayAction::Quit => Task::none(),
  }
}

/// System controls carry their observed account/media identity through window
/// restoration. A later replacement can never inherit an old Resume or Next.
#[cfg(target_os = "linux")]
pub(super) fn update_system_media(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  scope: super::system_media::Scope,
  intent: PlaybackIntent,
  player_visible: bool,
) -> Task<Message> {
  sync_account_admission(surface, kernel);
  if quit_requested
    || !scope.is_current()
    || kernel.sdk.content_mutations_blocked()
    || super::system_media::Scope::from_playback(surface, kernel).as_ref() != Some(&scope)
  {
    return Task::none();
  }
  let needs_window = matches!(
    intent,
    PlaybackIntent::SetPaused(false) | PlaybackIntent::PlayAdjacent(_)
  );
  let player_hidden = surface.presentation_hold.load(Ordering::Acquire)
    || (crate::embedded::enabled() && !player_visible);
  if needs_window && player_hidden {
    if defer_play(surface, PendingPlay::SystemMedia(scope, Box::new(intent))) {
      return Task::done(Message::Window(
        super::message::WindowMessage::ShowForPlayback,
      ));
    }
    return Task::none();
  }
  if matches!(
    intent,
    PlaybackIntent::SetPaused(true) | PlaybackIntent::Stop
  ) {
    surface.pending_play = None;
  }
  apply_local_playback_intent(surface, kernel, quit_requested, intent).task
}

/// Resets the playback session and discovers the MPV controller after the
/// login surface connects. Called by the router's login arm.
pub(crate) fn initialize_playback(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
) {
  surface.session = PlaybackSession::default();
  surface.viewing_queue = Default::default();
  surface.tools = Default::default();
  surface
    .session
    .set_auto_next_episode(kernel.settings.snapshot().auto_next_episode());
  refresh_view(surface, kernel);
  surface.retained_player_bar = None;
  surface.notice = None;
  surface.playable = None;
  surface.pending_playable = None;
  surface.adjacent_playables = [None, None];
  clear_queue(surface);
  surface.artwork.clear();
  surface.adjustments = Adjustments::default();
  // The remote runtime survives surface initialization and profile handoff;
  // it owns its own lifecycle across account transitions.
  // Retire the old controller's settings tasks before creating an account-scoped
  // replacement. Old futures retain only the retired controller and gate.
  surface.controller_configuration.invalidate_pending();
  surface.controller_configuration = Arc::new(ControllerConfiguration::default());
  surface
    .controller_configuration
    .publish(kernel.settings.snapshot().remember_season_volume());

  if surface.playback_unavailable {
    surface.controller = None;
    surface.presentation_client = None;
    surface.notice = Some(UiText::new("recovery-playback-disabled"));
    sync_tray(surface, kernel, quit_requested);
    return;
  }
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    surface.controller = None;
    surface.presentation_client = None;
    return;
  };
  client.set_tmdb_api_key(kernel.settings.snapshot().tmdb_api_key().map(str::to_owned));
  let config = playback_controller_config(kernel.settings.snapshot());
  match discover_playback_controller(kernel, client, config) {
    Ok(mut controller) => {
      controller
        .set_volume_memory_preference(surface.controller_configuration.volume_memory.clone());
      surface.presentation_client = Some(controller.mpv_client());
      surface.controller = Some(Arc::new(tokio::sync::Mutex::new(controller)));
      let _ = surface.session.handle(
        PlaybackInput::Event(Box::new(PlaybackEvent::EngineAvailability(true))),
        Instant::now(),
      );
      refresh_view(surface, kernel);
    }
    Err(_) => {
      surface.controller = None;
      surface.presentation_client = None;
      surface.notice = Some(playback_error_text(PlaybackError::MpvNotFound));
    }
  }
  sync_tray(surface, kernel, quit_requested);
}

fn playback_controller_config(settings: &Settings) -> PlaybackControllerConfig {
  if let Some(options) = crate::embedded::options() {
    return PlaybackControllerConfig::default()
      .with_embedded_preferences(settings.mpv_args())
      .with_progress_report_interval(std::time::Duration::from_secs(
        settings.progress_sync_seconds(),
      ))
      .with_subtitle_languages(settings.subtitle_languages().to_vec())
      .with_embedded_ipc(options.ipc.clone())
      .with_volume_memory_enabled(settings.remember_season_volume())
      .with_subtitle_languages(settings.subtitle_languages().to_vec())
      .with_original_audio_enabled(settings.prefer_original_audio());
  }
  let config = PlaybackControllerConfig::default()
    .with_progress_report_interval(std::time::Duration::from_secs(
      settings.progress_sync_seconds(),
    ))
    .with_extra_args(configured_mpv_args(settings))
    .with_volume_memory_enabled(settings.remember_season_volume())
    .with_subtitle_languages(settings.subtitle_languages().to_vec())
    .with_original_audio_enabled(settings.prefer_original_audio());
  match settings.mpv_path() {
    Some(path) => config.with_mpv_path(PathBuf::from(path)),
    None => config,
  }
}

fn discover_playback_controller(
  kernel: &mut Kernel,
  client: Arc<jellypilot_media_server::JellyfinClient>,
  config: PlaybackControllerConfig,
) -> Result<PlaybackController, PlaybackError> {
  let connection = client.login().connection_state();
  let mut controller = PlaybackController::discover(client, config)?;
  if let (true, Some(server_url), Some(user_id)) = (
    connection.connected,
    connection.server_url,
    connection.user_id,
  ) {
    match ProfileScope::new(connection.provider, server_url, user_id) {
      Ok(scope) => {
        match AudioTrackStore::load(scope.clone()) {
          Ok(store) => controller.set_audio_track_memory(store),
          Err(error) => {
            kernel.diagnostics.record(
              DiagnosticLevel::Warning,
              DiagnosticCategory::Config,
              format!("Could not load audio track memory: {error}"),
            );
          }
        }
        match SeasonVolumeStore::load(scope) {
          Ok(store) => controller.set_volume_memory(store),
          Err(error) => {
            kernel.diagnostics.record(
              DiagnosticLevel::Warning,
              DiagnosticCategory::Config,
              format!("Could not load season volume memory: {error}"),
            );
          }
        }
      }
      Err(error) => {
        kernel.diagnostics.record(
          DiagnosticLevel::Warning,
          DiagnosticCategory::Config,
          format!("Could not identify playback memory account: {error}"),
        );
      }
    }
  }
  Ok(controller)
}

fn apply_local_playback_intent(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  intent: PlaybackIntent,
) -> PlaybackUpdate {
  let starting_artwork = if let PlaybackIntent::Start { item, .. } = &intent {
    surface.pending_playable = Some(item.clone());
    Some(prepare_player_artwork(surface, kernel))
  } else {
    None
  };
  if matches!(
    &intent,
    PlaybackIntent::Start { .. }
      | PlaybackIntent::PlayQueued { .. }
      | PlaybackIntent::Stop
      | PlaybackIntent::PlayAdjacent(_)
  ) {
    kernel.request_gate.begin_remote_play();
  }
  let mut update = apply_playback_input(
    surface,
    kernel,
    quit_requested,
    PlaybackInput::Intent(Box::new(intent)),
  );
  if let Some(artwork_task) = starting_artwork {
    update.task = Task::batch([artwork_task, update.task]);
  }
  update
}

fn episode_queue_request(
  playable: &Playable,
) -> Option<(QueueSeasonKey, VideoSeasonEpisodesRequest)> {
  let (item_type, series_id, season_number) = match playable {
    Playable::Library(item) => (
      item.item_type.as_str(),
      item.series_id.as_deref(),
      item.season_number,
    ),
    Playable::Detail(item) => (
      item.item_type.as_str(),
      item.series_id.as_deref(),
      item.season_number,
    ),
    Playable::Media(item) => (
      item.item_type.as_str(),
      item.series_id.as_deref(),
      item.parent_index_number,
    ),
  };
  if item_type != "Episode" {
    return None;
  }
  let series_id = series_id?.trim();
  if series_id.is_empty() {
    return None;
  }
  let season = QueueSeasonKey {
    series_id: series_id.to_owned(),
    season_number: season_number?,
  };
  let request = VideoSeasonEpisodesRequest {
    series_id: season.series_id.clone(),
    season_id: None,
    season_number: Some(season.season_number),
  };
  Some((season, request))
}

fn queue_item_start_intent(
  item: VideoLibraryItem,
  intro: jellypilot_mpv::playback_session::IntroAvailability,
) -> PlaybackIntent {
  PlaybackIntent::Start {
    item: Playable::Library(item),
    position: PlaybackStartPosition::Resume,
    intro,
    selection: Box::new(PlaybackSelection::default()),
  }
}

/// The connected profile's scope for device-local playback preferences.
/// `None` while signed out or when the connection lacks a usable identity.
fn playback_scope(kernel: &Kernel) -> Option<ProfileScope> {
  let connection = kernel.client.as_ref()?.login().connection_state();
  if !connection.connected {
    return None;
  }
  ProfileScope::new(
    connection.provider,
    connection.server_url?,
    connection.user_id?,
  )
  .ok()
}

/// The effective mode for a series id: its profile-scoped override recorded in
/// settings, or the global setting. A scope that cannot be resolved (signed
/// out, missing identity) never matches a record, so the global applies.
fn effective_intro_mode(kernel: &Kernel, series_id: Option<&str>) -> IntroMode {
  let settings = kernel.settings.snapshot();
  series_id
    .filter(|id| !id.trim().is_empty())
    .zip(playback_scope(kernel))
    .map_or_else(
      || settings.intro_mode(),
      |(id, scope)| settings.series_intro_mode(id, &scope),
    )
}

/// The series an episode belongs to; movies and unidentified items have none.
fn playable_series_id(item: &Playable) -> Option<&str> {
  let (item_type, series_id) = match item {
    Playable::Library(item) => (item.item_type.as_str(), item.series_id.as_deref()),
    Playable::Detail(item) => (item.item_type.as_str(), item.series_id.as_deref()),
    Playable::Media(item) => (item.item_type.as_str(), item.series_id.as_deref()),
  };
  (item_type == "Episode").then_some(series_id).flatten()
}

/// Intro availability for one start: the effective per-series mode plus the
/// provider capability. Every start path resolves here so library, remote,
/// queue, and adjacent starts all honor the current preferences.
fn start_intro_availability(
  kernel: &Kernel,
  item: &Playable,
) -> jellypilot_mpv::playback_session::IntroAvailability {
  intro_availability_for_series(kernel, playable_series_id(item))
}

fn intro_availability_for_series(
  kernel: &Kernel,
  series_id: Option<&str>,
) -> jellypilot_mpv::playback_session::IntroAvailability {
  jellypilot_mpv::playback_session::IntroAvailability {
    mode: intro_skip_mode(effective_intro_mode(kernel, series_id)),
    skipper_available: kernel
      .client
      .as_ref()
      .is_some_and(|client| client.supports_intro_skipper()),
  }
}

/// The effective intro mode for the currently playing episode: `Some` only for
/// an episode with an identified series on a provider that supports the
/// skipper, in a session whose profile scope resolves. The player toggle is
/// hidden whenever this returns `None`.
pub(crate) fn series_intro_mode(surface: &Surface, kernel: &Kernel) -> Option<IntroMode> {
  if !kernel
    .client
    .as_ref()
    .is_some_and(|client| client.supports_intro_skipper())
  {
    return None;
  }
  let item = surface.view.now_playing.as_ref()?;
  if item.item.item_type != "Episode" {
    return None;
  }
  let series_id = item
    .item
    .series_id
    .as_deref()
    .filter(|id| !id.trim().is_empty())?;
  let scope = playback_scope(kernel)?;
  Some(
    kernel
      .settings
      .snapshot()
      .series_intro_mode(series_id, &scope),
  )
}

/// Re-feeds the effective intro mode into the session after a preference
/// change (global or per-series), so an active playback observes the new
/// choice without restarting.
pub(crate) fn refresh_intro_mode(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
) -> Task<Message> {
  let series_id = surface
    .view
    .now_playing
    .as_ref()
    .and_then(|view| (view.item.item_type == "Episode").then_some(view.item.series_id.as_deref()))
    .flatten();
  let mode = intro_skip_mode(effective_intro_mode(kernel, series_id));
  apply_playback_input(
    surface,
    kernel,
    quit_requested,
    PlaybackInput::Intent(Box::new(PlaybackIntent::SetIntroMode(mode))),
  )
  .task
}

fn load_queue_after_start(
  surface: &mut Surface,
  kernel: &Kernel,
  playable: &Playable,
) -> Task<Message> {
  let Some((season, request)) = episode_queue_request(playable) else {
    clear_queue(surface);
    return Task::none();
  };
  let session = kernel.request_gate.current_session();
  let same_queue =
    surface.queue_session == Some(session) && surface.queue_season.as_ref() == Some(&season);
  if same_queue
    && (matches!(surface.queue, QueueState::Ready(_))
      || (matches!(surface.queue, QueueState::Loading)
        && surface.active_queue_load.as_ref().is_some_and(|active| {
          active.session == session
            && active.generation == surface.queue_generation
            && active.season == season
        })))
  {
    return Task::none();
  }
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    surface.active_queue_load = None;
    surface.queue_session = Some(session);
    surface.queue_season = Some(season);
    surface.queue = QueueState::Failed;
    surface.queue_menu_open = false;
    return Task::none();
  };
  surface.queue_generation = surface.queue_generation.wrapping_add(1);
  let generation = surface.queue_generation;
  surface.queue_session = Some(session);
  surface.queue_season = Some(season.clone());
  surface.active_queue_load = Some(ActiveQueueLoad {
    session,
    generation,
    season: season.clone(),
  });
  surface.queue = QueueState::Loading;
  let series_id = season.series_id;
  let season_number = season.season_number;
  Task::perform(
    async move {
      client
        .library()
        .season_episodes(request)
        .await
        .map_err(|error| error.to_string())
    },
    move |result| {
      Message::Playback(PlaybackMessage::QueueLoaded {
        session,
        generation,
        series_id,
        season_number,
        result,
      })
    },
  )
}

fn apply_queue_loaded(
  surface: &mut Surface,
  kernel: &Kernel,
  session: SessionToken,
  generation: u64,
  series_id: String,
  season_number: i32,
  result: Result<VideoSeasonEpisodes, String>,
) {
  let season = QueueSeasonKey {
    series_id,
    season_number,
  };
  let completion = ActiveQueueLoad {
    session,
    generation,
    season: season.clone(),
  };
  if !kernel.request_gate.is_current_session(session)
    || surface.active_queue_load.as_ref() != Some(&completion)
    || surface.queue_generation != generation
    || surface.queue_session != Some(session)
    || surface.queue_season.as_ref() != Some(&season)
    || surface
      .playable
      .as_ref()
      .and_then(episode_queue_request)
      .is_none_or(|(current, _)| current != season)
  {
    return;
  }
  surface.active_queue_load = None;
  surface.queue = match result {
    Ok(season) => QueueState::Ready(season.episodes),
    Err(_) => QueueState::Failed,
  };
}

fn clear_queue(surface: &mut Surface) {
  surface.queue_generation = surface.queue_generation.wrapping_add(1);
  surface.active_queue_load = None;
  surface.queue_session = None;
  surface.queue_season = None;
  surface.queue = QueueState::Unavailable;
  surface.queue_menu_open = false;
}

/// Resolves a local adjustment without performing controller work. Presentation
/// adapters may format feedback from the returned intent before dispatching it.
pub(crate) fn adjust(surface: &mut Surface, input: AdjustmentInput) -> Option<PlaybackIntent> {
  let playing = surface.view.now_playing.as_ref().map(|playing| Values {
    position_seconds: playing.position_seconds,
    duration_seconds: playing.duration_seconds,
    volume: playing.volume,
  });
  surface
    .adjustments
    .handle(input, playing)
    .map(|command| match command {
      AdjustmentCommand::Seek(position) => PlaybackIntent::Seek(position),
      AdjustmentCommand::SetVolume(volume) => PlaybackIntent::SetVolume(volume),
    })
}

fn update_adjustment(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  input: AdjustmentInput,
) -> PlaybackUpdate {
  let Some(intent) = adjust(surface, input) else {
    return PlaybackUpdate::without_transition(Task::none());
  };
  apply_playback_input(
    surface,
    kernel,
    quit_requested,
    PlaybackInput::Intent(Box::new(intent)),
  )
}

fn update_playback(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  message: PlaybackMessage,
) -> PlaybackUpdate {
  match message {
    PlaybackMessage::Tools(message) => tools::update(surface, kernel, quit_requested, message),
    PlaybackMessage::ViewingQueue(message) => {
      viewing_queue::update(surface, kernel, quit_requested, message)
    }
    PlaybackMessage::Intent(intent) => {
      apply_local_playback_intent(surface, kernel, quit_requested, *intent)
    }
    PlaybackMessage::Event(event) => apply_playback_input(
      surface,
      kernel,
      quit_requested,
      PlaybackInput::Event(Box::new(*event)),
    ),
    PlaybackMessage::IntroModeChanged(automatic) => {
      // The player toggle writes the current series' profile-scoped choice.
      // Busy or replacing playback rejects the write so a stale toggle can
      // never land on a different item than the one it was shown for.
      if surface.view.busy || surface.view.lifecycle.replacing {
        return PlaybackUpdate::without_transition(Task::none());
      }
      let Some(mode) = series_intro_mode(surface, kernel) else {
        return PlaybackUpdate::without_transition(Task::none());
      };
      let Some((series_id, scope)) = surface
        .view
        .now_playing
        .as_ref()
        .and_then(|view| view.item.series_id.clone())
        .zip(playback_scope(kernel))
      else {
        return PlaybackUpdate::without_transition(Task::none());
      };
      let selected = if automatic {
        IntroMode::Automatic
      } else {
        IntroMode::Manual
      };
      if selected == mode {
        return PlaybackUpdate::without_transition(Task::none());
      }
      match kernel
        .settings
        .set_series_intro_mode(&series_id, &scope, selected)
      {
        Ok(_) => {
          PlaybackUpdate::without_transition(refresh_intro_mode(surface, kernel, quit_requested))
        }
        Err(error) => {
          kernel.diagnostics.record(
            DiagnosticLevel::Error,
            DiagnosticCategory::Config,
            format!("Could not save the series intro preference: {error}"),
          );
          PlaybackUpdate::without_transition(
            kernel.show_toast(NoticeLevel::Error, UiText::new("settings-save-error")),
          )
        }
      }
    }
    PlaybackMessage::SeekDragStarted => update_adjustment(
      surface,
      kernel,
      quit_requested,
      AdjustmentInput::DragStarted(Control::Seek),
    ),
    PlaybackMessage::SeekChanged(position) => update_adjustment(
      surface,
      kernel,
      quit_requested,
      AdjustmentInput::Preview(Control::Seek, position),
    ),
    PlaybackMessage::SeekReleased => update_adjustment(
      surface,
      kernel,
      quit_requested,
      AdjustmentInput::Release(Control::Seek),
    ),
    PlaybackMessage::SeekAdjusted(position) => update_adjustment(
      surface,
      kernel,
      quit_requested,
      AdjustmentInput::Adjust(Control::Seek, position),
    ),
    PlaybackMessage::VolumeDragStarted => update_adjustment(
      surface,
      kernel,
      quit_requested,
      AdjustmentInput::DragStarted(Control::Volume),
    ),
    PlaybackMessage::VolumeChanged(volume) => update_adjustment(
      surface,
      kernel,
      quit_requested,
      AdjustmentInput::Preview(Control::Volume, volume),
    ),
    PlaybackMessage::VolumeReleased => update_adjustment(
      surface,
      kernel,
      quit_requested,
      AdjustmentInput::Release(Control::Volume),
    ),
    PlaybackMessage::VolumeAdjusted(volume) => update_adjustment(
      surface,
      kernel,
      quit_requested,
      AdjustmentInput::Adjust(Control::Volume, volume),
    ),
    PlaybackMessage::AudioMenuToggled => {
      tools::close(surface);
      surface.audio_menu_open = !surface.audio_menu_open;
      surface.subtitle_menu_open = false;
      surface.queue_menu_open = false;
      PlaybackUpdate::without_transition(Task::none())
    }
    PlaybackMessage::AudioMenuDismissed => {
      surface.audio_menu_open = false;
      PlaybackUpdate::without_transition(Task::none())
    }
    PlaybackMessage::AudioTrackSelected(id) => {
      surface.audio_menu_open = false;
      apply_local_playback_intent(
        surface,
        kernel,
        quit_requested,
        PlaybackIntent::SelectAudioTrack(id),
      )
    }
    PlaybackMessage::SubtitleMenuToggled => {
      surface.subtitle_menu_open = !surface.subtitle_menu_open;
      surface.tools.open = false;
      surface.tools.options_open = false;
      surface.viewing_queue.open = false;
      tools::bind(surface);
      surface.audio_menu_open = false;
      surface.queue_menu_open = false;
      PlaybackUpdate::without_transition(Task::none())
    }
    PlaybackMessage::SubtitleTrackSelected(id) => {
      surface.subtitle_menu_open = false;
      apply_local_playback_intent(
        surface,
        kernel,
        quit_requested,
        PlaybackIntent::SelectSubtitleTrack(id),
      )
    }
    PlaybackMessage::QueueMenuToggled => {
      tools::close(surface);
      surface.queue_menu_open = !surface.queue_menu_open;
      surface.audio_menu_open = false;
      surface.subtitle_menu_open = false;
      PlaybackUpdate::without_transition(if surface.queue_menu_open {
        super::view::player::reveal_current_queue_item()
      } else {
        Task::none()
      })
    }
    PlaybackMessage::QueueMenuDismissed => {
      surface.queue_menu_open = false;
      PlaybackUpdate::without_transition(Task::none())
    }
    PlaybackMessage::QueueItemSelected(item) => {
      surface.queue_menu_open = false;
      let intro = kernel.intro_availability();
      apply_local_playback_intent(
        surface,
        kernel,
        quit_requested,
        queue_item_start_intent(*item, intro),
      )
    }
    PlaybackMessage::QueueLoaded {
      session,
      generation,
      series_id,
      season_number,
      result,
    } => {
      let was_loading = matches!(surface.queue, QueueState::Loading);
      apply_queue_loaded(
        surface,
        kernel,
        session,
        generation,
        series_id,
        season_number,
        result,
      );
      PlaybackUpdate::without_transition(
        if was_loading && surface.queue_menu_open && matches!(surface.queue, QueueState::Ready(_)) {
          super::view::player::reveal_current_queue_item()
        } else {
          Task::none()
        },
      )
    }
    PlaybackMessage::ControllerSettled {
      id,
      settlement,
      started,
    } => {
      // The session decides whether this settlement is a normal acceptance,
      // detached cleanup, or stale; sidecars and shutdown effects follow its
      // verdict, never the raw message.
      let started_ok = matches!(settlement.as_ref(), ControllerSettlement::Started(Ok(_)));
      let shutdown_cleanup = match settlement.as_ref() {
        ControllerSettlement::Shutdown(outcome) => {
          Some(outcome.cleanup.map_err(|error| error.to_string()))
        }
        _ => None,
      };
      let failed_shutdown_warnings = match settlement.as_ref() {
        ControllerSettlement::Shutdown(outcome) if outcome.cleanup.is_err() => {
          outcome.warnings.clone()
        }
        _ => Vec::new(),
      };
      let settlement_error = match settlement.as_ref() {
        ControllerSettlement::Started(Err(error)) => Some(error.to_string()),
        _ => None,
      };
      if let ControllerSettlement::Started(Ok(outcome)) = settlement.as_ref() {
        if let Some(item) = outcome.playback.snapshot.now_playing.as_ref() {
          // Resolve the actual target before its auxiliary requests start. Next/EOF
          // may cross series whose intro preference differs from the previous item.
          let series_id = (item.item_type == "Episode")
            .then_some(item.series_id.as_deref())
            .flatten();
          let availability = intro_availability_for_series(kernel, series_id);
          surface
            .session
            .set_start_intro_availability(id, &item.item_id, availability);
        }
      }
      let PlaybackStep {
        effects,
        transition,
      } = surface.session.handle(
        PlaybackInput::Event(Box::new(PlaybackEvent::ControllerSettled {
          id,
          settlement: *settlement,
        })),
        Instant::now(),
      );
      let accepted = matches!(transition.controller, ControllerAcceptance::Applied { .. });
      let cleanup_accepted = matches!(
        transition.controller,
        ControllerAcceptance::Applied { .. } | ControllerAcceptance::DetachedCleanup
      );
      if transition.replacement_accepted {
        // An accepted replacement invalidates transient UI immediately, even
        // when the new controller effect only just dispatched.
        if crate::embedded::enabled() {
          let _ = adjust(surface, AdjustmentInput::Replace);
        }
      }
      let started = if accepted && started_ok {
        started
      } else {
        None
      };
      if let Some(playable) = started.as_deref() {
        surface.playable = Some(playable.clone());
        surface.pending_playable = None;
        surface.adjacent_playables = [None, None];
      } else if !surface.view.busy {
        surface.pending_playable = None;
      }
      let mut tasks = vec![finish_playback_step(
        surface,
        kernel,
        quit_requested,
        effects,
      )];
      if cleanup_accepted && !failed_shutdown_warnings.is_empty() {
        tasks.push(record_failed_shutdown_warnings(
          kernel,
          &failed_shutdown_warnings,
        ));
      }
      tracing::debug!(
        started = ?started.as_deref().map(|playable| (playable_kind(playable), playable.image_id().map(str::to_owned))),
        now_playing = ?surface.view.now_playing.as_ref().map(|view| view.item.item_id.clone()),
        playable = ?surface.playable.as_ref().map(|playable| (playable_kind(playable), playable.image_id().map(str::to_owned))),
        error = ?settlement_error,
        "controller settled"
      );
      if accepted {
        if let Some(playable) = started.as_deref() {
          tasks.push(load_queue_after_start(surface, kernel, playable));
          tasks.push(super::undo::playback_started(
            kernel,
            playable.item_id().to_owned(),
          ));
        }
        if started_ok {
          // A start queued behind in-flight work captured its intro mode at
          // dispatch; re-feed the effective mode so a preference change made
          // while the start was queued still governs the first observation.
          tasks.push(refresh_intro_mode(surface, kernel, quit_requested));
        }
      }
      if cleanup_accepted && matches!(shutdown_cleanup, Some(Ok(()))) {
        surface.controller_configuration.invalidate_pending();
        surface.controller = None;
        surface.presentation_client = None;
        let _ = surface.session.handle(
          PlaybackInput::Event(Box::new(PlaybackEvent::EngineAvailability(false))),
          Instant::now(),
        );
        sync_playback_projection(surface, kernel, quit_requested);
      }
      if cleanup_accepted {
        if let (Some(result), Some(handoff)) =
          (shutdown_cleanup, surface.account_playback_handoff.as_mut())
        {
          handoff.settlement = Some(result);
        }
      }
      let busy = surface.view.busy;
      let _ = adjust(surface, AdjustmentInput::ControllerSettled { busy });
      tasks.push(clear_inactive_playback(surface));
      if quit_may_exit(surface, quit_requested) {
        tasks.push(iced::exit());
      }
      PlaybackUpdate {
        task: Task::batch(tasks),
        transition,
      }
    }
    PlaybackMessage::AdjacentSettled {
      remote,
      play,
      id,
      direction,
      result,
      detail,
    } => {
      // A close or quit supersedes an in-flight adjacent lookup the same way
      // it supersedes a play resolution.
      if quit_requested || surface.presentation_hold.load(Ordering::Acquire) {
        return PlaybackUpdate::without_transition(Task::none());
      }
      if remote != surface.remote.token()
        || !kernel.request_gate.is_current_remote(remote)
        || !kernel.request_gate.is_current_remote_play(play)
      {
        return PlaybackUpdate::without_transition(Task::none());
      }
      surface.adjacent_playables[direction.index()] =
        result.as_ref().ok().and_then(Option::as_ref).map(|item| {
          detail
            .map(|detail| Playable::Detail(*detail))
            .unwrap_or_else(|| Playable::Media(item.clone()))
        });
      // When the current item started from a bare Media playable (cast, or an
      // adjacent start that beat its own prefetch), the settled enrichment is
      // the first chance to resolve its artwork.
      let mut tasks = Vec::new();
      if let Some(rich) = surface.adjacent_playables[direction.index()].as_ref() {
        if surface.playable.as_ref().is_some_and(|current| {
          matches!(current, Playable::Media(_)) && current.item_id() == rich.item_id()
        }) {
          surface.playable = Some(rich.clone());
          tasks.push(prepare_player_artwork(surface, kernel));
        }
      }
      tasks.push(
        apply_playback_input(
          surface,
          kernel,
          quit_requested,
          PlaybackInput::Event(Box::new(PlaybackEvent::AdjacentSettled {
            id,
            direction,
            result,
          })),
        )
        .task,
      );
      PlaybackUpdate::without_transition(Task::batch(tasks))
    }
    PlaybackMessage::ArtworkLoaded(completion) => {
      surface
        .artwork
        .settle(kernel.request_gate.current_session(), completion);
      PlaybackUpdate::without_transition(Task::none())
    }
    PlaybackMessage::PresentationPaused(result) => {
      // The engine pause for a close that already completed (compositor
      // kill, session end) resolved; a failure means the engine may still be
      // playing without a visible player, so it is reported, not swallowed.
      if let Err(error) = result {
        kernel.diagnostics.record(
          DiagnosticLevel::Error,
          DiagnosticCategory::Playback,
          format!("The close-path pause was not acknowledged: {error}."),
        );
        return PlaybackUpdate::without_transition(
          kernel.show_toast(NoticeLevel::Error, playback_error_text(error)),
        );
      }
      PlaybackUpdate::without_transition(Task::none())
    }
  }
}

/// Feeds one input into the playback session, executes the resulting effects,
/// re-projects the view, and completes the shell's quit handshake when the
/// session is done. `pub(crate)` for the router's window/tray/settings quit
/// and configuration arms.
pub(crate) fn apply_playback_input(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  input: PlaybackInput,
) -> PlaybackUpdate {
  // Local, remote, queue and media-key starts share this boundary. Even stale
  // engine-availability events cannot admit playback in the recovery shell.
  if surface.playback_unavailable
    && !matches!(
      &input,
      PlaybackInput::Intent(intent)
        if matches!(intent.as_ref(), PlaybackIntent::Quit | PlaybackIntent::Stop)
    )
  {
    surface.notice = Some(UiText::new("recovery-playback-disabled"));
    return PlaybackUpdate::without_transition(Task::none());
  }
  sync_account_admission(surface, kernel);
  // Every start resolves its effective intro mode here — after the per-series
  // preferences are bound — so library, remote, queue, and adjacent starts all
  // honor the active profile's choices rather than a stale dispatch-time value.
  // Mutate in place: other intents pass through without re-boxing.
  let mut input = input;
  if let PlaybackInput::Intent(intent) = &mut input {
    // A later explicit Pause supersedes a deferred Resume even if a window
    // admission or close acknowledgement is still in flight.
    if matches!(
      intent.as_ref(),
      PlaybackIntent::SetPaused(true) | PlaybackIntent::Stop | PlaybackIntent::Quit
    ) || (matches!(intent.as_ref(), PlaybackIntent::TogglePaused)
      && surface
        .view
        .now_playing
        .as_ref()
        .is_some_and(|playing| !playing.paused))
    {
      surface.pending_play = None;
    }
    match intent.as_mut() {
      PlaybackIntent::Start { item, intro, .. } => *intro = start_intro_availability(kernel, item),
      PlaybackIntent::PlayQueued { id, intro, .. } => {
        if let Some(item) = surface.session.queued_playable(*id) {
          *intro = start_intro_availability(kernel, item);
        }
      }
      _ => {}
    }
  }
  let PlaybackStep {
    effects,
    transition,
  } = surface.session.handle(input, Instant::now());
  if transition.replacement_accepted && crate::embedded::enabled() {
    // An accepted replacement invalidates transient UI immediately, even when
    // its controller effect is still queued behind an in-flight command.
    let _ = adjust(surface, AdjustmentInput::Replace);
  }
  PlaybackUpdate {
    task: finish_playback_step(surface, kernel, quit_requested, effects),
    transition,
  }
}

/// Executes the effects of one session step, re-projects the view, and
/// completes the shell's quit handshake when the session is done.
fn finish_playback_step(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  effects: Vec<PlaybackEffect>,
) -> Task<Message> {
  let task = execute_playback_effects(surface, kernel, effects);
  sync_playback_projection(surface, kernel, quit_requested);
  let artwork_task = ensure_player_artwork(surface, kernel);
  if quit_may_exit(surface, quit_requested) {
    Task::batch([task, artwork_task, iced::exit()])
  } else {
    Task::batch([task, artwork_task])
  }
}

fn sync_account_admission(surface: &mut Surface, kernel: &mut Kernel) {
  if surface
    .account_admission
    .as_ref()
    .is_some_and(|admission| !admission.is_current())
  {
    // The entire transition may have settled between UI turns. Its generation
    // still revokes session-queued play intents before admission reopens.
    surface.session.set_playback_admitted(false);
    surface.pending_play = None;
    kernel.request_gate.begin_remote_play();
    surface.account_admission = None;
  }
  if surface.account_admission.is_none() {
    surface.account_admission = kernel.sdk.playback_admission().ok();
  }
  surface
    .session
    .set_playback_admitted(surface.account_admission.is_some());
}

pub(crate) fn cancel_slider_drags(surface: &mut Surface) {
  let _ = adjust(surface, AdjustmentInput::CancelDrags);
}
/// Re-prepares the player-bar artwork whenever the projected Now Playing item
/// matches the resolved playable but the artwork cell does not cover it.
/// Settlements and adjacent enrichments race with projection updates; this
/// keeps the poster eventually consistent after either ordering.
fn ensure_player_artwork(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  let covered = surface.view.now_playing.as_ref().is_some_and(|view| {
    surface
      .playable
      .as_ref()
      .is_some_and(|playable| playable.item_id() == view.item.item_id)
  });
  tracing::debug!(
    covered,
    now_playing = ?surface.view.now_playing.as_ref().map(|view| view.item.item_id.clone()),
    playable = ?surface.playable.as_ref().map(|playable| (playable_kind(playable), playable.image_id().map(str::to_owned))),
    "ensure player artwork"
  );
  if covered {
    prepare_player_artwork(surface, kernel)
  } else {
    Task::none()
  }
}

fn playback_message_name(message: &PlaybackMessage) -> &'static str {
  match message {
    PlaybackMessage::Intent(_) => "intent",
    PlaybackMessage::Event(_) => "event",
    PlaybackMessage::SeekDragStarted => "seek-drag-started",
    PlaybackMessage::SeekAdjusted(_) => "seek-adjusted",
    PlaybackMessage::VolumeDragStarted => "volume-drag-started",
    PlaybackMessage::VolumeAdjusted(_) => "volume-adjusted",
    PlaybackMessage::SeekChanged(_) => "seek-changed",
    PlaybackMessage::SeekReleased => "seek-released",
    PlaybackMessage::VolumeChanged(_) => "volume-changed",
    PlaybackMessage::VolumeReleased => "volume-released",
    PlaybackMessage::AudioMenuToggled => "audio-menu-toggled",
    PlaybackMessage::AudioMenuDismissed => "audio-menu-dismissed",
    PlaybackMessage::AudioTrackSelected(_) => "audio-track-selected",
    PlaybackMessage::SubtitleMenuToggled => "subtitle-menu-toggled",
    PlaybackMessage::SubtitleTrackSelected(_) => "subtitle-track-selected",
    PlaybackMessage::QueueMenuToggled => "queue-menu-toggled",
    PlaybackMessage::QueueMenuDismissed => "queue-menu-dismissed",
    PlaybackMessage::QueueItemSelected(_) => "queue-item-selected",
    PlaybackMessage::ViewingQueue(_) => "viewing-queue",
    PlaybackMessage::Tools(_) => "playback-tools",
    PlaybackMessage::IntroModeChanged(_) => "intro-mode-changed",
    PlaybackMessage::QueueLoaded { .. } => "queue-loaded",
    PlaybackMessage::ControllerSettled { .. } => "controller-settled",
    PlaybackMessage::AdjacentSettled { .. } => "adjacent-settled",
    PlaybackMessage::ArtworkLoaded(_) => "artwork-loaded",
    PlaybackMessage::PresentationPaused(_) => "presentation-paused",
  }
}
fn playable_kind(playable: &Playable) -> &'static str {
  match playable {
    Playable::Library(_) => "library",
    Playable::Detail(_) => "detail",
    Playable::Media(_) => "media",
  }
}
/// The shell's quit handshake may exit once the playback session finished
/// cleaning up and the remote runtime is quiescent.
pub(crate) fn quit_may_exit(surface: &Surface, quit_requested: bool) -> bool {
  quit_requested && surface.view.quit_may_proceed && surface.remote.view().quiescent
}

/// Replaces the projected session view and maintains the retained player-bar
/// snapshot: captured once when Now Playing clears (so the view layer can
/// draw the bar's exit reveal) and dropped when a new item appears.
fn refresh_view(surface: &mut Surface, kernel: &Kernel) {
  let new_view = surface.session.view();
  if surface.view.now_playing.is_some() && new_view.now_playing.is_none() {
    surface.retained_player_bar =
      crate::app::view::player::retained_player_bar_snapshot(surface, kernel.locale);
  } else if new_view.now_playing.is_some() {
    surface.retained_player_bar = None;
  }
  surface.view = new_view;
}
pub(crate) fn sync_playback_projection(
  surface: &mut Surface,
  kernel: &Kernel,
  quit_requested: bool,
) {
  refresh_view(surface, kernel);
  surface.notice = surface.view.notice.as_ref().map(|notice| match notice {
    PlaybackNotice::Failed(error) => playback_error_text(*error),
    PlaybackNotice::Warnings(_) => UiText::new("player-setup-incomplete"),
    PlaybackNotice::CleanupFailed(_) => UiText::new("player-cleanup-failed"),
  });
  // Embedded playback owns session idle inhibition; the call is a no-op
  // unless the desired state changed or a surface is (un)available.
  crate::embedded::idle::set_desired(crate::embedded::idle::wants_inhibit(
    surface.view.now_playing.as_ref(),
  ));
  sync_tray(surface, kernel, quit_requested);
}

/// Mirrors the projected playback view into the tray menu. Writes only
/// kernel tray state; `pub(crate)` for the router's tray Quit arm.
pub(crate) fn sync_tray(surface: &Surface, kernel: &Kernel, quit_requested: bool) {
  if let Some(tray) = &kernel.tray {
    tray.sync(&surface.view, quit_requested, kernel.locale);
  }
}

/// Releases only Now Playing's image demand while its window is hidden.
pub(crate) fn suspend_artwork(surface: &mut Surface) {
  surface.artwork_enabled = false;
  surface.artwork.clear();
}

/// Restores the selected image after the shell makes playback visible.
pub(crate) fn resume_artwork(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  surface.artwork_enabled = true;
  ensure_player_artwork(surface, kernel)
}

/// An explicit play command deferred until a visible window is admitted
/// (ADR 0043). The translated remote action is retained so admission replays
/// the same command through the normal path.
enum PendingPlay {
  Remote(RemoteToken, RemoteCommandAction),
  Resume,
  Adjacent(AdjacentDirection),
  Queued {
    session: SessionToken,
    revision: u64,
    id: jellypilot_core::viewing_queue::QueueEntryId,
  },
  #[cfg(target_os = "linux")]
  SystemMedia(super::system_media::Scope, Box<PlaybackIntent>),
}

/// Whether a translated remote command needs a visible embedded player before
/// it may reach the session. Pause, stop, volume, seek, and track commands
/// stay headless; resume and new-item commands must show the player first.
fn remote_action_requires_window(action: &RemoteCommandAction, view: &SessionView) -> bool {
  match action {
    RemoteCommandAction::Play { .. } => true,
    RemoteCommandAction::Intent(intent) => match intent {
      RemotePlaybackIntent::SetPaused(paused) => !paused,
      RemotePlaybackIntent::TogglePaused => view
        .now_playing
        .as_ref()
        .is_some_and(|playing| playing.paused),
      RemotePlaybackIntent::PlayAdjacent(direction) => {
        let availability = match direction {
          AdjacentDirection::Next => &view.adjacent.next,
          AdjacentDirection::Previous => &view.adjacent.previous,
        };
        matches!(availability, AdjacentAvailability::Available { .. })
      }
      RemotePlaybackIntent::Seek(_)
      | RemotePlaybackIntent::SetVolume(_)
      | RemotePlaybackIntent::SetMuted(_)
      | RemotePlaybackIntent::SelectAudioStream(_)
      | RemotePlaybackIntent::SelectSubtitleStream(_)
      | RemotePlaybackIntent::Stop => false,
    },
  }
}

/// Defers an explicit play command while the presentation is held. Returns
/// true only for the first deferred command, so the router requests a window
/// exactly once per close cycle.
fn defer_play(surface: &mut Surface, pending: PendingPlay) -> bool {
  let first = surface.pending_play.is_none();
  surface.pending_play = Some(pending);
  first
}

/// Result of the close path: the session-effects task plus the engine-pause
/// acknowledgement. The pause is enqueued synchronously before this returns,
/// so it is ordered on the wire before any later play command; the
/// acknowledgement resolves independently so the router can hold the close
/// until MPV confirms it (ADR 0043).
pub(crate) struct BackgroundPause {
  pub(crate) task: Task<Message>,
  pub(crate) acknowledgement: Task<Result<(), PlaybackError>>,
}

/// The main window closed (or never opened) while the tray keeps the app
/// resident. The old presentation lease is revoked permanently and replaced
/// by a fresh held one: commands admitted before the close keep their
/// revoked lease and can never unpause again, while commands dispatched
/// under the fresh lease stay paused until a window is admitted. The engine
/// pause is enqueued on the serialized IPC writer before this returns —
/// ahead of any later play command — and the session is suspended so queued
/// start/resume work and pending adjacent authorization are cancelled.
/// External MPV is untouched.
pub(crate) fn window_closed(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
) -> BackgroundPause {
  if !crate::embedded::enabled() {
    return BackgroundPause {
      task: Task::none(),
      acknowledgement: Task::done(Ok(())),
    };
  }
  suspend_for_close(surface, kernel, quit_requested)
}

/// The embedded close path, split from `window_closed` so tests can drive it
/// without an embedded engine. Revokes the captured lease, mints the fresh
/// held one, enqueues the engine pause synchronously, and suspends the
/// session.
fn suspend_for_close(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
) -> BackgroundPause {
  surface.pending_play = None;
  // Revoke the lease every in-flight and queued command captured, then mint
  // the fresh held lease new commands dispatch under.
  surface.presentation_hold.store(true, Ordering::Release);
  surface.presentation_hold = Arc::new(AtomicBool::new(true));
  // Invalidate every in-flight remote play token: a resolution or adjacent
  // lookup that outlives the close must not start playback when a later Show
  // lifts the hold. Deferred commands re-issue fresh tokens at admission.
  kernel.request_gate.begin_remote_play();
  // The engine pause bypasses the controller mutex: it is admitted to the
  // writer queue now, before any play a later Show can dispatch. A pause
  // that cannot be enqueued only resolves Ok when nothing could be playing;
  // while playback is active or a start is in flight the engine may still
  // be live behind a dead IPC connection, so the close must surface the
  // failure instead of hiding a playing video.
  let playback_active = surface.view.lifecycle.playback_active;
  let acknowledgement = match surface.presentation_client.as_ref() {
    Some(client) => match client.queue_pause() {
      Ok(ack) => Task::perform(ack, |result| {
        result.map_err(|_| PlaybackError::MpvControlFailed)
      }),
      Err(_) if playback_active => Task::done(Err(PlaybackError::MpvControlFailed)),
      Err(_) => Task::done(Ok(())),
    },
    None if playback_active => Task::done(Err(PlaybackError::MpvControlFailed)),
    None => Task::done(Ok(())),
  };
  let task = apply_playback_input(
    surface,
    kernel,
    quit_requested,
    PlaybackInput::Intent(Box::new(PlaybackIntent::Suspend)),
  )
  .task;
  BackgroundPause {
    task,
    acknowledgement,
  }
}
/// A window became visible. The fresh presentation lease clears and a
/// deferred play command dispatches through the normal remote/local paths;
/// without one the session stays paused — showing the window never resumes
/// by itself. Leases revoked by earlier closes stay revoked, so work
/// admitted before a close can never unpause again.
/// Returns the play task when a deferred command was admitted.
pub(crate) fn window_opened(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
) -> Option<Task<Message>> {
  sync_account_admission(surface, kernel);
  surface.presentation_hold.store(false, Ordering::Release);
  if kernel.sdk.content_mutations_blocked() {
    surface.pending_play = None;
    return None;
  }
  match surface.pending_play.take()? {
    #[cfg(target_os = "linux")]
    PendingPlay::SystemMedia(scope, intent) => {
      if quit_requested
        || !scope.is_current()
        || super::system_media::Scope::from_playback(surface, kernel).as_ref() != Some(&scope)
      {
        return None;
      }
      Some(apply_local_playback_intent(surface, kernel, quit_requested, *intent).task)
    }
    PendingPlay::Queued {
      session,
      revision,
      id,
    } => {
      if !kernel.request_gate.is_current_session(session) || quit_requested {
        return None;
      }
      Some(
        viewing_queue::update(
          surface,
          kernel,
          quit_requested,
          viewing_queue::Message::Edit {
            session,
            revision,
            action: viewing_queue::Action::PlayNow(id),
          },
        )
        .task,
      )
    }
    PendingPlay::Remote(remote, action) => {
      // A remote session that restarted while the command was deferred can no
      // longer run it; report instead of dispatching into a stale token.
      if !kernel.request_gate.is_current_remote(remote) {
        remote_notice(
          kernel,
          "player-remote-session-unavailable",
          "The remote playback session was replaced while the window was opening.",
        );
        return Some(kernel.show_toast(
          NoticeLevel::Warning,
          UiText::new("player-remote-session-unavailable"),
        ));
      }
      Some(dispatch_remote_action(
        surface,
        kernel,
        quit_requested,
        remote,
        action,
      ))
    }
    PendingPlay::Resume => Some(
      apply_local_playback_intent(
        surface,
        kernel,
        quit_requested,
        PlaybackIntent::SetPaused(false),
      )
      .task,
    ),
    PendingPlay::Adjacent(direction) => Some(
      apply_local_playback_intent(
        surface,
        kernel,
        quit_requested,
        PlaybackIntent::PlayAdjacent(direction),
      )
      .task,
    ),
  }
}

/// A window opened for a deferred play never arrived. The command fails
/// loudly and the hold stays in place; there is no headless playback.
pub(crate) fn open_failed(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  let had_play = surface.pending_play.take().is_some();
  kernel.diagnostics.record(
    DiagnosticLevel::Error,
    DiagnosticCategory::Player,
    "The main window could not be restored for playback.",
  );
  if had_play {
    kernel.show_toast(NoticeLevel::Error, UiText::new("player-window-unavailable"))
  } else {
    Task::none()
  }
}

/// Whether a deferred play command is waiting for a window.
pub(crate) fn play_pending(surface: &Surface) -> bool {
  surface.pending_play.is_some()
}

fn clear_inactive_playback(surface: &mut Surface) -> Task<Message> {
  // Controller occupancy can transiently project no Now Playing between
  // files; clearing here would wipe the incoming item's artwork.
  if surface.view.lifecycle.retain_presentation {
    return Task::none();
  }
  tracing::debug!(
    settled = surface.view.lifecycle.settled,
    playable = ?surface.playable.as_ref().map(playable_kind),
    "clearing inactive playback"
  );
  surface.playable = None;
  surface.pending_playable = None;
  surface.adjacent_playables = [None, None];
  clear_queue(surface);
  surface.artwork.clear();
  let _ = adjust(surface, AdjustmentInput::Replace);
  surface.audio_menu_open = false;
  surface.subtitle_menu_open = false;
  Task::none()
}

fn execute_playback_effects(
  surface: &mut Surface,
  kernel: &mut Kernel,
  effects: Vec<PlaybackEffect>,
) -> Task<Message> {
  let adjacent_play = effects
    .iter()
    .any(|effect| matches!(effect, PlaybackEffect::LookupAdjacent(_, _)))
    .then(|| kernel.request_gate.begin_remote_play());
  Task::batch(
    effects
      .into_iter()
      .map(|effect| execute_playback_effect(surface, kernel, effect, adjacent_play)),
  )
}

fn execute_playback_effect(
  surface: &mut Surface,
  kernel: &mut Kernel,
  effect: PlaybackEffect,
  adjacent_play: Option<RemotePlayToken>,
) -> Task<Message> {
  match effect {
    PlaybackEffect::Controller(id, command) => {
      execute_controller_command(surface, kernel, id, command)
    }
    PlaybackEffect::LookupAdjacent(id, direction) => {
      let Some(play) = adjacent_play else {
        return Task::none();
      };
      let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
        return Task::done(Message::Playback(PlaybackMessage::AdjacentSettled {
          remote: surface.remote.token(),
          play,
          id,
          direction,
          result: Err(()),
          detail: None,
        }));
      };
      let Some(playable) = surface.playable.as_ref() else {
        return Task::none();
      };
      let current = media_item_from_playable(playable);
      let remote = surface.remote.token();
      Task::perform(
        async move {
          let result = match direction {
            AdjacentDirection::Previous => client.playback().get_previous_episode(&current).await,
            AdjacentDirection::Next => client.playback().get_next_episode(&current).await,
          }
          .map_err(|_| ());
          let detail = match &result {
            Ok(Some(item)) => client.library().item_detail(item.id.clone()).await.ok(),
            Ok(None) | Err(()) => None,
          };
          (result, detail)
        },
        move |(result, detail)| {
          Message::Playback(PlaybackMessage::AdjacentSettled {
            remote,
            play,
            id,
            direction,
            result,
            detail: detail.map(Box::new),
          })
        },
      )
    }
    PlaybackEffect::FetchIntroRanges(id, item_id) => {
      let Some(client) = kernel
        .client
        .as_ref()
        .filter(|client| client.supports_intro_skipper())
        .map(Arc::clone)
      else {
        return Task::done(Message::Playback(PlaybackMessage::Event(Box::new(
          PlaybackEvent::IntroRangesSettled {
            id,
            result: Err(()),
          },
        ))));
      };
      Task::perform(
        async move {
          client
            .playback()
            .get_intro_skipper_ranges(&item_id)
            .await
            .map_err(|_| ())
        },
        move |result| {
          Message::Playback(PlaybackMessage::Event(Box::new(
            PlaybackEvent::IntroRangesSettled { id, result },
          )))
        },
      )
    }
  }
}

fn execute_controller_command(
  surface: &Surface,
  kernel: &Kernel,
  id: EffectId,
  command: ControllerCommand,
) -> Task<Message> {
  let started = match &command {
    ControllerCommand::Start { item, .. } => Some(rich_playable(&surface.adjacent_playables, item)),
    _ => None,
  };
  let requires_admission = matches!(
    command,
    ControllerCommand::Start { .. }
      | ControllerCommand::SetPaused(false)
      | ControllerCommand::PlaybackTool { .. }
  );
  let admission = requires_admission
    .then(|| kernel.sdk.playback_admission())
    .transpose();
  let Ok(admission) = admission else {
    return Task::done(Message::Playback(PlaybackMessage::ControllerSettled {
      id,
      settlement: Box::new(ControllerSettlement::AdmissionRejected),
      started: None,
    }));
  };
  // Capture the presentation lease before the async block: the command keeps
  // the lease it was admitted under even when a close later replaces the
  // surface's lease with a fresh held one.
  let lease = Arc::clone(&surface.presentation_hold);
  #[cfg(target_os = "linux")]
  let seek_scope = matches!(
    command,
    ControllerCommand::Seek(_)
      | ControllerCommand::PlaybackTool {
        action: jellypilot_mpv::playback::tools::PlaybackToolAction::RestartFromA,
        ..
      }
  )
  .then(|| super::system_media::Scope::from_playback(surface, kernel))
  .flatten();
  let Some(controller) = surface.controller.as_ref().map(Arc::clone) else {
    let settlement = command.missing_controller_settlement();
    return Task::done(Message::Playback(PlaybackMessage::ControllerSettled {
      id,
      settlement: Box::new(settlement),
      started: started.map(Box::new),
    }));
  };
  Task::perform(
    async move {
      let mut controller = controller.lock().await;
      // The controller binds this command's own lease before executing: a
      // revoked lease stays revoked for this command even when a newer
      // admission already minted a fresh one.
      let execution = controller.execute(command, lease);
      match admission {
        Some(admission) => admission
          .run(execution)
          .await
          .unwrap_or(ControllerSettlement::AdmissionRejected),
        None => execution.await,
      }
    },
    move |settlement| {
      let message = PlaybackMessage::ControllerSettled {
        id,
        settlement: Box::new(settlement),
        started: started.map(Box::new),
      };
      #[cfg(target_os = "linux")]
      if let Some(scope) = seek_scope {
        return Message::SystemMedia(super::system_media::Message::SeekSettled {
          scope,
          message: Box::new(message),
        });
      }
      Message::Playback(message)
    },
  )
}

fn prepare_player_artwork(surface: &mut Surface, kernel: &mut Kernel) -> Task<Message> {
  if !surface.artwork_enabled {
    return Task::none();
  }
  let mut specs = Vec::with_capacity(3);
  if let Some(playable) = surface
    .pending_playable
    .as_ref()
    .or(surface.playable.as_ref())
  {
    if let Some(image_id) = playable.image_id() {
      specs.push(ImageSpec {
        key: PLAYER_IMAGE_KEY.to_owned(),
        image_id: image_id.to_owned(),
        size_class: ArtworkSizeClass::Card,
        derived: DerivedArtwork::default(),
      });
    }
    if let Some(image_id) = player_logo_id(playable) {
      specs.push(ImageSpec {
        key: PLAYER_LOGO_KEY.to_owned(),
        image_id: image_id.to_owned(),
        size_class: ArtworkSizeClass::Hero,
        derived: DerivedArtwork::default(),
      });
    }
    if crate::embedded::enabled() {
      if let Some(image_id) = player_thumbnail_id(playable) {
        specs.push(ImageSpec {
          key: PLAYER_THUMBNAIL_KEY.to_owned(),
          image_id: image_id.to_owned(),
          size_class: ArtworkSizeClass::Card,
          derived: DerivedArtwork::default(),
        });
      }
    }
  }
  surface.artwork.retain(&specs);
  let Some(client) = kernel.client.as_ref().map(Arc::clone) else {
    return Task::none();
  };
  Task::batch(specs.into_iter().map(|spec| {
    surface.artwork.observe(
      kernel.request_gate.current_session(),
      spec,
      Some(ImagePriority::Visible),
      Arc::clone(&client),
      Arc::clone(&kernel.artwork_adapter),
      |completion| Message::Playback(PlaybackMessage::ArtworkLoaded(completion)),
    )
  }))
}

fn player_logo_id(playable: &Playable) -> Option<&str> {
  match playable {
    Playable::Library(item) => item.logo_image_id.as_deref(),
    Playable::Detail(item) => item.logo_image_id.as_deref(),
    Playable::Media(_) => None,
  }
}

fn player_thumbnail_id(playable: &Playable) -> Option<&str> {
  match playable {
    Playable::Library(item) => super::home::landscape_image_id(item),
    Playable::Detail(item) if item.item_type.eq_ignore_ascii_case("Episode") => item
      .artwork_image_id
      .as_deref()
      .or(item.backdrop_image_id.as_deref()),
    Playable::Detail(item) => item.backdrop_image_id.as_deref(),
    Playable::Media(_) => None,
  }
}

/// Starts the teardown barrier used by profile switch, Disconnect, and active
/// Sign Out. The caller keeps the old [`Kernel`] client alive until both the
/// remote runtime's account waiter and playback cleanup settlement complete.
pub(crate) fn begin_account_handoff(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
  generation: u64,
) -> AccountHandoffStart {
  surface.controller_configuration.invalidate_pending();
  let playback = apply_playback_input(
    surface,
    kernel,
    quit_requested,
    PlaybackInput::Intent(Box::new(PlaybackIntent::Disconnect)),
  );
  clear_queue(surface);
  let remote_update = surface.remote.update(
    remote::Input::Retire(remote::Waiter::Account(generation)),
    &mut kernel.request_gate,
  );
  let remote = apply_remote_update(surface, kernel, quit_requested, remote_update, true);

  let playback_cleanup = if surface.view.can_start_login {
    surface.account_playback_handoff = None;
    Some(Ok(()))
  } else {
    surface.account_playback_handoff = Some(AccountPlaybackHandoff {
      generation,
      settlement: None,
    });
    None
  };

  AccountHandoffStart {
    task: Task::batch([playback.task, remote]),
    playback_cleanup,
  }
}

/// Takes one sanitized playback-cleanup settlement for the account reducer.
pub(crate) fn take_account_handoff_settlement(
  surface: &mut Surface,
) -> Option<(u64, Result<(), String>)> {
  let handoff = surface.account_playback_handoff.as_mut()?;
  let settlement = handoff.settlement.take()?;
  let generation = handoff.generation;
  surface.account_playback_handoff = None;
  Some((generation, settlement))
}

/// Tears down playback and retires the remote target on sign-out/disconnect.
/// The router performs the other surfaces' resets around this call (ADR 0029).
pub(crate) fn disconnect(
  surface: &mut Surface,
  kernel: &mut Kernel,
  quit_requested: bool,
) -> Task<Message> {
  surface.controller_configuration.invalidate_pending();
  let playback = apply_playback_input(
    surface,
    kernel,
    quit_requested,
    PlaybackInput::Intent(Box::new(PlaybackIntent::Disconnect)),
  );
  clear_queue(surface);
  let remote_update = surface.remote.update(
    remote::Input::Retire(remote::Waiter::Disconnect),
    &mut kernel.request_gate,
  );
  let remote = apply_remote_update(surface, kernel, quit_requested, remote_update, true);
  Task::batch([playback.task, remote])
}

#[cfg(test)]
mod tests {
  use std::sync::Arc;
  use std::time::Instant;

  use jellypilot_core::intro_skipper::IntroSkipMode;
  use jellypilot_media_server::{JellyfinClient, MediaItem, VideoLibraryItem};
  use jellypilot_mpv::playback::{
    PlaybackEndReason, PlaybackOutcome, PlaybackRefreshOutcome, PlaybackRefreshState,
    PlaybackSelection, PlaybackSnapshot, PlaybackStartOutcome,
  };
  use jellypilot_mpv::playback_session::{
    ControllerSettlement as CS, IntroAvailability, PlaybackEvent as PE, PlaybackInput as PIn,
    PlaybackIntent as PI,
  };
  use jellypilot_session::{JellyfinCommand, PlayRequest};

  use super::*;
  use crate::app::test_support::{test_episode, test_playback_snapshot, test_saved_session};

  fn test_fixture() -> (Surface, Kernel) {
    let s = crate::app::update::tests::test_state();
    (s.playback, s.kernel)
  }
  fn ep(id: &str, season: i32) -> VideoLibraryItem {
    test_episode(id, "Episode", "show-1", season, 1)
  }
  fn snap(pos: f64) -> PlaybackSnapshot {
    test_playback_snapshot("episode-1", "Pilot", "series-1", pos, 75.0, false)
  }
  fn h_in(s: &mut Surface, input: PIn) -> Vec<PlaybackEffect> {
    s.session.handle(input, Instant::now()).effects
  }
  fn ctrl_fx(fx: Vec<PlaybackEffect>) -> (EffectId, ControllerCommand) {
    match fx.as_slice() {
      [PlaybackEffect::Controller(id, cmd)] => (*id, cmd.clone()),
      _ => panic!("expected one controller effect"),
    }
  }
  fn start_intent(id: &str) -> PI {
    PI::Start {
      item: Playable::Library(ep(id, 1)),
      position: PlaybackStartPosition::Beginning,
      intro: IntroAvailability {
        mode: IntroSkipMode::Off,
        skipper_available: false,
      },
      selection: Box::default(),
    }
  }

  fn active_playback_with_aux() -> (Surface, Kernel, Vec<PlaybackEffect>) {
    let (mut s, k) = test_fixture();
    let _ = h_in(&mut s, PIn::Event(Box::new(PE::EngineAvailability(true))));
    let (id, _) = ctrl_fx(h_in(
      &mut s,
      PIn::Intent(Box::new(start_intent("episode-1"))),
    ));
    let ok = PlaybackStartOutcome {
      playback: PlaybackOutcome {
        snapshot: snap(10.0),
        warnings: vec![],
      },
      tracks: Err(PlaybackError::TrackUnavailable),
    };
    let aux = h_in(
      &mut s,
      PIn::Event(Box::new(PE::ControllerSettled {
        id,
        settlement: CS::Started(Ok(ok)),
      })),
    );
    s.view = s.session.view();
    (s, k, aux)
  }
  fn active_playback() -> (Surface, Kernel) {
    let (s, k, _) = active_playback_with_aux();
    (s, k)
  }
  fn settle_refresh(s: &mut Surface, snapshot: PlaybackSnapshot) {
    let (id, _) = ctrl_fx(h_in(s, PIn::Intent(Box::new(PI::Tick))));
    let ref_ok = CS::Refreshed {
      outcome: PlaybackRefreshOutcome {
        snapshot,
        state: PlaybackRefreshState::Active,
        warnings: vec![],
      },
      client_messages: vec![],
    };
    let _ = h_in(
      s,
      PIn::Event(Box::new(PE::ControllerSettled {
        id,
        settlement: ref_ok,
      })),
    );
  }

  async fn assert_no_output(task: Task<Message>, label: &str) {
    use iced::futures::StreamExt;
    if let Some(mut acts) = iced_runtime::task::into_stream(task) {
      assert!(acts.next().await.is_none(), "{label}");
    }
  }

  fn dummy_controller(k: &Kernel) -> Arc<tokio::sync::Mutex<PlaybackController>> {
    let mpv = jellypilot_mpv::MpvClient::new(Some("/must-not-launch-mpv".into()));
    let client = k.client.as_ref().unwrap().clone();
    Arc::new(tokio::sync::Mutex::new(PlaybackController::from_mpv(
      client,
      mpv,
      vec![],
    )))
  }

  fn adopt_and_sync(s: &mut Surface, k: &mut Kernel, user: &str) -> jellypilot_sdk::ActiveProfile {
    k.sdk
      .adopt_test_session(test_saved_session("https://media.example.test", user, user));
    let profile = k.sdk.active_profile().unwrap();
    accounts::sync_activated(k, &profile);
    sync_account_admission(s, k);
    profile
  }

  #[test]
  fn graphics_recovery_blocks_the_real_shared_playback_start_boundary() {
    let (mut s, mut k) = test_fixture();
    s.playback_unavailable = true;
    k.connection = ConnectionPhase::Connected;
    let client = JellyfinClient::new();
    client.login().adopt_validated_session(&test_saved_session(
      "https://media.example.com",
      "u1",
      "User",
    ));
    k.client = Some(Arc::new(client));
    initialize_playback(&mut s, &mut k, false);
    drop(apply_playback_configuration(&mut s, &mut k, false));
    let avail = PIn::Event(Box::new(PE::EngineAvailability(true)));
    drop(apply_playback_input(&mut s, &mut k, false, avail));
    let item = ep("unavailable-start", 1);
    let intro = start_intro_availability(&k, &Playable::Library(item.clone()));
    let start = PIn::Intent(Box::new(queue_item_start_intent(item, intro)));
    let up = apply_playback_input(&mut s, &mut k, false, start);
    assert!(!up.transition.replacement_accepted && s.controller.is_none());
    assert!(s.view.now_playing.is_none() && !s.view.engine_available);
    assert!(!s.view.lifecycle.playback_active);
    assert_eq!(
      s.notice.as_ref().map(UiText::id),
      Some("recovery-playback-disabled")
    );
    drop(start_remote_session(&mut s, &mut k));
    assert!(s.remote.events().is_none());
  }

  #[tokio::test]
  async fn tool_waiting_for_controller_lock_cannot_cross_account_admission() {
    use iced::futures::{FutureExt, StreamExt};
    use jellypilot_mpv::playback::tools::{
      AbLoopView, PlaybackFileToken, PlaybackToolAction, ToolState,
    };

    let (mut s, mut k) = active_playback();
    s.artwork_enabled = false;
    adopt_and_sync(&mut s, &mut k, "first");
    let file = PlaybackFileToken::default();
    let mut snapshot = snap(10.0);
    snapshot.tools.file = Some(file);
    snapshot.tools.ab_loop = ToolState::Ready(AbLoopView {
      a_seconds: Some(5.0),
      b_seconds: Some(20.0),
      enabled: true,
      editable: true,
    });
    settle_refresh(&mut s, snapshot);
    s.view = s.session.view();

    let tool = PI::PlaybackTool {
      file,
      action: PlaybackToolAction::ClearLoop,
    };
    let (id, cmd) = ctrl_fx(h_in(&mut s, PIn::Intent(Box::new(tool))));
    let ctrl = dummy_controller(&k);
    s.controller = Some(ctrl.clone());
    let lock = ctrl.lock_owned().await;
    let task = execute_controller_command(&s, &k, id, cmd);
    let mut msgs = iced_runtime::task::into_stream(task).unwrap();
    assert!(msgs.next().now_or_never().is_none());
    let sdk = Arc::clone(&k.sdk);
    let disc = sdk.disconnect();
    tokio::pin!(disc);
    let hook = tokio::select! {
      _ = &mut disc => panic!("account transition must wait for playback teardown"),
      h = async { k.sdk_handoff.receiver.lock().await.recv().await } => h.unwrap(),
    };
    assert!(sdk.content_mutations_blocked());
    drop(hook);
    assert!(disc.await.is_err() && !sdk.content_mutations_blocked());
    drop(lock);
    let Some(iced_runtime::Action::Output(Message::Playback(PlaybackMessage::ControllerSettled {
      settlement,
      ..
    }))) = msgs.next().await
    else {
      panic!("waiting tool must settle without touching MPV");
    };
    assert!(matches!(*settlement, CS::AdmissionRejected));
  }

  #[test]
  fn deferred_resume_does_not_toggle_an_already_playing_session_to_pause() {
    for remote_cmd in [false, true] {
      let (mut s, mut k) = active_playback();
      s.presentation_hold.store(true, Ordering::Release);
      let mut paused = snap(0.0);
      paused.transport.paused = true;
      settle_refresh(&mut s, paused);
      sync_playback_projection(&mut s, &k, false);
      if remote_cmd {
        let remote = s.remote.token();
        assert!(k.request_gate.is_current_remote(remote));
        let ps = JellyfinCommand::Playstate(jellypilot_session::PlaystateRequest {
          command: "PlayPause".into(),
          seek_position_ticks: None,
        });
        drop(handle_remote_command(
          &mut s, &mut k, false, remote, ps, false,
        ));
      } else {
        drop(update_tray(
          &mut s,
          &mut k,
          false,
          TrayAction::PlayPause,
          false,
        ));
      }
      assert!(play_pending(&s));
      settle_refresh(&mut s, snap(0.0));
      sync_playback_projection(&mut s, &k, false);
      drop(window_opened(&mut s, &mut k, false).expect("resume admitted"));
      assert!(!s.view.now_playing.as_ref().unwrap().paused && k.active_toast.is_none());
    }
  }

  #[tokio::test]
  async fn account_handoff_blocks_remote_and_deferred_play_without_pausing() {
    use iced::futures::FutureExt;
    let (mut s, mut k) = active_playback();
    s.artwork_enabled = false;
    sync_account_admission(&mut s, &mut k);
    k.sdk
      .adopt_test_session(test_saved_session("https://example.test", "user", "User"));
    let sdk = Arc::clone(&k.sdk);
    let op = sdk.disconnect();
    tokio::pin!(op);
    let hook = tokio::time::timeout(std::time::Duration::from_secs(5), async {
      tokio::select! {
        _ = &mut op => panic!("disconnect must wait for physical teardown"),
        r = async { k.sdk_handoff.receiver.lock().await.recv().await } => r.unwrap(),
      }
    })
    .await
    .unwrap();

    assert!(k.sdk.content_mutations_blocked() && !s.view.now_playing.as_ref().unwrap().paused);
    let (remote, tok) = (s.remote.token(), k.request_gate.begin_remote_play());
    let play_req = JellyfinCommand::Play(PlayRequest {
      item_ids: vec!["episode-2".into()],
      start_position_ticks: None,
      play_command: "PlayNow".into(),
      media_source_id: None,
      audio_stream_index: None,
      subtitle_stream_index: None,
    });
    let task = handle_remote_command(&mut s, &mut k, false, remote, play_req, false);
    assert!(iced_runtime::task::into_stream(task).is_none());
    assert!(!play_pending(&s) && !k.request_gate.is_current_remote_play(tok));

    s.pending_play = Some(PendingPlay::Resume);
    assert!(window_opened(&mut s, &mut k, false).is_none() && !play_pending(&s));
    let next = PIn::Intent(Box::new(PI::PlayAdjacent(AdjacentDirection::Next)));
    let res = apply_playback_input(&mut s, &mut k, false, next);
    assert_no_output(res.task, "blocked playback emits no controller work").await;
    assert!(!s.view.now_playing.as_ref().unwrap().paused && op.as_mut().now_or_never().is_none());

    hook.resolve(false);
    assert!(op.await.is_err() && !k.sdk.content_mutations_blocked());
    assert!(!s.view.now_playing.as_ref().unwrap().paused);
  }

  #[tokio::test]
  async fn credential_deletion_fences_queued_and_automatic_playback() {
    use iced::futures::{FutureExt, StreamExt};
    use jellypilot_auth::{AuthStore, CredentialError, SecureCredential, SensitiveSavedSession};
    use std::sync::{mpsc, Mutex};

    struct BlockingCred {
      secret: Mutex<Option<Vec<u8>>>,
      entered: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
      release: Mutex<mpsc::Receiver<()>>,
    }
    impl SecureCredential for BlockingCred {
      fn read(&self) -> Result<Vec<u8>, CredentialError> {
        let g = self.secret.lock().unwrap();
        g.clone().ok_or(CredentialError::Missing)
      }
      fn write(&self, secret: &[u8]) -> Result<(), CredentialError> {
        *self.secret.lock().unwrap() = Some(secret.to_vec());
        Ok(())
      }
      fn delete(&self) -> Result<(), CredentialError> {
        let tx = self.entered.lock().unwrap().take().unwrap();
        tx.send(()).unwrap();
        let _ = self.release.lock().unwrap().recv();
        Err(CredentialError::WriteFailed)
      }
    }
    let next_media = MediaItem {
      id: "episode-2".into(),
      name: "Pilot".into(),
      item_type: "Episode".into(),
      series_id: Some("series-1".into()),
      series_name: Some("Series".into()),
      season_name: None,
      index_number: Some(1),
      parent_index_number: Some(1),
      run_time_ticks: Some(1_800_000_000),
      overview: None,
      series_primary_image_tag: None,
    };

    let scenarios = [
      "queued-start",
      "queued-resume",
      "eof",
      "dispatched-start",
      "queued-reopened",
      "mutex-reopened",
      "remote-reopened",
      "deferred-reopened",
    ];
    for sc in scenarios {
      let (mut s, mut k, aux) = active_playback_with_aux();
      s.artwork_enabled = false;
      for fx in aux {
        if let PlaybackEffect::LookupAdjacent(id, AdjacentDirection::Next) = fx {
          let settled = PE::AdjacentSettled {
            id,
            direction: AdjacentDirection::Next,
            result: Ok(Some(next_media.clone())),
          };
          let _ = h_in(&mut s, PIn::Event(Box::new(settled)));
        }
      }
      let first = if matches!(sc, "dispatched-start" | "mutex-reopened") {
        start_intent("episode-2")
      } else {
        PI::Tick
      };
      let (id, cmd) = ctrl_fx(h_in(&mut s, PIn::Intent(Box::new(first))));
      let queued = match sc {
        "queued-start" | "queued-reopened" => Some(start_intent("episode-2")),
        "queued-resume" => Some(PI::SetPaused(false)),
        _ => None,
      };
      if let Some(intent) = queued {
        assert!(h_in(&mut s, PIn::Intent(Box::new(intent))).is_empty());
      }

      let (entered, entered_rx) = tokio::sync::oneshot::channel();
      let (release, release_rx) = mpsc::channel();
      let cred = BlockingCred {
        secret: Mutex::new(None),
        entered: Mutex::new(Some(entered)),
        release: Mutex::new(release_rx),
      };
      let store = AuthStore::with_credential(Arc::new(cred));
      (k.sdk, k.sdk_handoff) = crate::app::kernel::test_account_runtime(&store);
      let sess = test_saved_session("https://media.example.test", "user", "user");
      store
        .save_session(SensitiveSavedSession::from_saved_session(sess))
        .await
        .unwrap();
      let profile = adopt_and_sync(&mut s, &mut k, "user");
      let prev_play = k.request_gate.begin_remote_play();
      if sc == "deferred-reopened" {
        s.pending_play = Some(PendingPlay::Resume);
      }
      let waiting = if sc == "mutex-reopened" {
        let ctrl = dummy_controller(&k);
        s.controller = Some(ctrl.clone());
        let lock = ctrl.lock_owned().await;
        let task = execute_controller_command(&s, &k, id, cmd.clone());
        let mut msgs = iced_runtime::task::into_stream(task).unwrap();
        assert!(msgs.next().now_or_never().is_none());
        Some((lock, msgs))
      } else {
        None
      };

      let sdk = Arc::clone(&k.sdk);
      let op = tokio::spawn(async move { sdk.sign_out(profile.key, false).await });
      let wait = tokio::time::timeout(std::time::Duration::from_secs(5), entered_rx);
      wait.await.unwrap().unwrap();
      assert!(k.sdk.content_mutations_blocked());
      let mut done = Some(async move {
        release.send(()).unwrap();
        assert!(op.await.unwrap().is_err());
      });
      if sc.ends_with("-reopened") {
        done.take().unwrap().await;
        assert!(!k.sdk.content_mutations_blocked());
      }
      if sc == "remote-reopened" {
        let rm = RemoteMessage::PlayResolved {
          remote: s.remote.token(),
          play: prev_play,
          result: Box::new(Ok(Playable::Library(ep("episode-2", 1)))),
          start_position_ticks: None,
          selection: PlaybackSelection::default(),
        };
        let t = handle_remote(&mut s, &mut k, false, rm, true);
        assert!(iced_runtime::task::into_stream(t).is_none());
        assert!(!k.request_gate.is_current_remote_play(prev_play));
      }
      if sc == "deferred-reopened" {
        assert!(window_opened(&mut s, &mut k, false).is_none() && !play_pending(&s));
      }

      let message = if matches!(sc, "dispatched-start" | "mutex-reopened") {
        let mut msgs = match waiting {
          Some((lock, msgs)) => {
            drop(lock);
            msgs
          }
          None => {
            let t = execute_controller_command(&s, &k, id, cmd);
            iced_runtime::task::into_stream(t).unwrap()
          }
        };
        let Some(iced_runtime::Action::Output(Message::Playback(m))) = msgs.next().await else {
          panic!("rejected command settles receipt");
        };
        let ok = matches!(
          &m,
          PlaybackMessage::ControllerSettled { settlement, .. }
            if matches!(settlement.as_ref(), CS::AdmissionRejected)
        );
        assert!(ok);
        m
      } else {
        let state = if sc == "eof" {
          PlaybackRefreshState::Ended(PlaybackEndReason::EndOfFile)
        } else {
          PlaybackRefreshState::Active
        };
        let outcome = PlaybackRefreshOutcome {
          snapshot: snap(12.0),
          state,
          warnings: vec![],
        };
        let settlement = Box::new(CS::Refreshed {
          outcome,
          client_messages: vec![],
        });
        PlaybackMessage::ControllerSettled {
          id,
          settlement,
          started: None,
        }
      };
      let step = update(&mut s, &mut k, false, message).task;
      assert_no_output(step, sc).await;
      assert!(s.view.lifecycle.settled && s.view.notice.is_none());
      if sc == "eof" {
        assert!(s.view.now_playing.is_none());
      } else {
        let cur = s.view.now_playing.as_ref().unwrap();
        assert!(cur.item.item_id == "episode-1" && !cur.paused);
      }
      if let Some(done) = done {
        done.await;
      }
      assert!(!k.sdk.content_mutations_blocked());
      assert!(k.client.as_ref().unwrap().login().is_connected());
      assert!(k.sdk_handoff.receiver.lock().await.try_recv().is_err());
      let avail = PlaybackMessage::Event(Box::new(PE::EngineAvailability(true)));
      let resumed = update(&mut s, &mut k, false, avail).task;
      assert_no_output(resumed, "no replay after failed deletion").await;
    }
  }

  #[test]
  fn close_pause_acknowledgement_enforces_engine_client_when_active_and_ignores_dead_when_idle() {
    use iced::futures::StreamExt;
    for (active, has_client, expected) in [
      (true, true, Err(PlaybackError::MpvControlFailed)),
      (true, false, Err(PlaybackError::MpvControlFailed)),
      (false, true, Ok(())),
    ] {
      let (mut s, mut k) = if active {
        active_playback()
      } else {
        test_fixture()
      };
      assert_eq!(s.view.lifecycle.playback_active, active);
      s.presentation_client = has_client.then(|| jellypilot_mpv::MpvClient::new(None));
      let pause = suspend_for_close(&mut s, &mut k, false);
      let res = iced::futures::executor::block_on(async {
        let mut st = iced_runtime::task::into_stream(pause.acknowledgement)?;
        while let Some(a) = st.next().await {
          if let iced_runtime::Action::Output(r) = a {
            return Some(r);
          }
        }
        None
      });
      assert_eq!(
        res,
        Some(expected),
        "active={active}, has_client={has_client}"
      );
    }
  }
}
