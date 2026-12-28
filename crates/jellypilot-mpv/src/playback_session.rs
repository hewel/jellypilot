use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

use jellypilot_core::intro_skipper::{
  IntroPromptToken, IntroSkipAction, IntroSkipInput, IntroSkipMode, IntroSkipper,
  ManualPromptPolicy,
};
use jellypilot_core::viewing_queue::{QueueClaim, QueueEntryId, ViewingQueue};
use jellypilot_media_server::{IntroSkipKind, IntroSkipRange, MediaItem};

mod viewing_queue;
use viewing_queue::QueuedPlayback;
pub use viewing_queue::{UpcomingQueueEntry, UpcomingQueueView};

use crate::playback::tools::{
  PlaybackFileToken, PlaybackToolAction, PlaybackToolsView, SubtitleRole,
};
use crate::playback::{
  NowPlayingItem, Playable, PlaybackCleanupError, PlaybackEndReason, PlaybackError,
  PlaybackOutcome, PlaybackRefreshOutcome, PlaybackRefreshState, PlaybackSelection,
  PlaybackShutdownOutcome, PlaybackSnapshot, PlaybackStartOutcome, PlaybackStartPosition,
  PlaybackStopOutcome, PlaybackWarning, TrackInfo, TrackSelectionOutcome,
};

const INTRO_CONFIRMATION_DURATION_MS: i64 = 1_500;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectId {
  epoch: u64,
  sequence: u64,
}

#[derive(Clone)]
pub enum PlaybackInput {
  Intent(Box<PlaybackIntent>),
  Event(Box<PlaybackEvent>),
}

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub enum PlaybackIntent {
  Start {
    item: Playable,
    position: PlaybackStartPosition,
    intro: IntroAvailability,
    selection: Box<PlaybackSelection>,
  },
  TogglePaused,
  ToggleFullscreen,
  ToggleStats,
  SetPaused(bool),
  Seek(f64),
  SetVolume(f64),
  /// Set playback speed in the supported range 0.25 through 4.0.
  SetSpeed(f64),
  SetMuted(bool),
  SelectAudioTrack(i64),
  SelectSubtitleTrack(Option<i64>),
  PlaybackTool {
    file: PlaybackFileToken,
    action: PlaybackToolAction,
  },
  Stop,
  PlayAdjacent(AdjacentDirection),
  /// Starts the exact upcoming entry shown in a queue revision.
  PlayQueued {
    revision: u64,
    id: QueueEntryId,
    intro: IntroAvailability,
  },
  /// Display-free suspension (ADR 0043): the main window closed while the
  /// session stays resident. Queued start/resume work is cancelled, pending
  /// adjacent authorization is revoked, and the active item is held paused;
  /// automatic adjacent/end-file work stays suspended until an explicit
  /// Start, resume, or PlayAdjacent intent lifts the suspension.
  Suspend,
  #[cfg_attr(not(test), allow(dead_code))]
  SkipIntro,
  DismissIntro,
  Tick,
  Disconnect,
  Quit,
  SetIntroMode(IntroSkipMode),
}

#[derive(Clone, Copy)]
pub struct IntroAvailability {
  pub mode: IntroSkipMode,
  pub skipper_available: bool,
}

#[derive(Clone)]
pub enum PlaybackEvent {
  EngineAvailability(bool),
  ControllerSettled {
    id: EffectId,
    settlement: ControllerSettlement,
  },
  IntroRangesSettled {
    id: EffectId,
    result: Result<Vec<IntroSkipRange>, ()>,
  },
  AdjacentSettled {
    id: EffectId,
    direction: AdjacentDirection,
    result: Result<Option<MediaItem>, ()>,
  },
}

#[derive(Clone)]
pub enum ControllerSettlement {
  /// A queued start or resume lost admission before touching the player.
  /// Retire its receipt without changing the observed playback or reporting
  /// an engine failure; cleanup and other queued work may still settle.
  AdmissionRejected,
  Started(Result<PlaybackStartOutcome, PlaybackError>),
  Controlled(Result<PlaybackOutcome, PlaybackError>),
  Stopped(Result<PlaybackStopOutcome, PlaybackError>),
  Refreshed {
    outcome: PlaybackRefreshOutcome,
    client_messages: Vec<String>,
  },
  TrackSelected(Result<TrackSelectionOutcome, PlaybackError>),
  ToolApplied {
    tools: PlaybackToolsView,
    seeked: Option<Box<PlaybackOutcome>>,
  },
  OsdShown(Result<(), PlaybackError>),
  Shutdown(PlaybackShutdownOutcome),
}

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub enum PlaybackEffect {
  Controller(EffectId, ControllerCommand),
  FetchIntroRanges(EffectId, String),
  LookupAdjacent(EffectId, AdjacentDirection),
}

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub enum ControllerCommand {
  Start {
    item: Playable,
    position: PlaybackStartPosition,
    selection: PlaybackSelection,
    continue_playback: bool,
  },
  SetPaused(bool),
  ToggleFullscreen,
  Seek(f64),
  SetVolume(f64),
  SetSpeed(f64),
  SetMuted(bool),
  SelectAudioTrack(i64),
  SelectSubtitleTrack(Option<i64>),
  PlaybackTool {
    file: PlaybackFileToken,
    action: PlaybackToolAction,
  },
  ShowText {
    text: String,
    duration_ms: i64,
  },
  /// Intro Skipper prompt presentation owned by the session: a non-empty
  /// `text` shows the prompt, an empty `text` retires the session-owned
  /// prompt without touching unrelated OSD feedback.
  IntroPrompt {
    text: String,
    duration_ms: i64,
  },
  ToggleStats,
  Stop,
  Refresh,
  Shutdown,
}

impl ControllerCommand {
  /// Settlement synthesized when no controller process is available, so the
  /// session settles the pending effect instead of waiting on MPV forever.
  #[must_use]
  pub fn missing_controller_settlement(&self) -> ControllerSettlement {
    match self {
      Self::Start { .. } => ControllerSettlement::Started(Err(PlaybackError::MpvNotFound)),
      Self::Stop => ControllerSettlement::Stopped(Err(PlaybackError::NoActivePlayback)),
      Self::SelectAudioTrack(_) | Self::SelectSubtitleTrack(_) => {
        ControllerSettlement::TrackSelected(Err(PlaybackError::NoActivePlayback))
      }
      Self::PlaybackTool { .. } => ControllerSettlement::ToolApplied {
        tools: PlaybackToolsView::default(),
        seeked: None,
      },
      Self::ShowText { .. } | Self::IntroPrompt { .. } | Self::ToggleStats => {
        ControllerSettlement::OsdShown(Err(PlaybackError::NoActivePlayback))
      }
      Self::Shutdown => ControllerSettlement::Shutdown(PlaybackShutdownOutcome {
        warnings: Vec::new(),
        cleanup: Ok(()),
      }),
      Self::Refresh => ControllerSettlement::Refreshed {
        outcome: PlaybackRefreshOutcome {
          snapshot: PlaybackSnapshot {
            tools: PlaybackToolsView::default(),
            now_playing: None,
            transport: Default::default(),
          },
          state: PlaybackRefreshState::Ended(PlaybackEndReason::Disconnected),
          warnings: Vec::new(),
        },
        client_messages: Vec::new(),
      },
      Self::SetPaused(_)
      | Self::ToggleFullscreen
      | Self::Seek(_)
      | Self::SetVolume(_)
      | Self::SetSpeed(_)
      | Self::SetMuted(_) => ControllerSettlement::Controlled(Err(PlaybackError::NoActivePlayback)),
    }
  }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdjacentDirection {
  Previous,
  Next,
}

impl AdjacentDirection {
  /// Slot in a previous/next pair of adjacent playables.
  #[must_use]
  pub const fn index(self) -> usize {
    match self {
      Self::Previous => 0,
      Self::Next => 1,
    }
  }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AdjacentAvailability {
  Idle,
  Loading,
  Available { title: String },
  Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdjacentView {
  pub previous: AdjacentAvailability,
  pub next: AdjacentAvailability,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TracksView {
  Loading,
  Ready {
    tracks: Vec<TrackInfo>,
    audio: Option<i64>,
    subtitle: Option<i64>,
  },
  Unavailable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlayingView {
  pub item: NowPlayingItem,
  pub paused: bool,
  pub position_seconds: f64,
  pub duration_seconds: Option<f64>,
  pub volume: f64,
  pub muted: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IntroPromptView {
  pub kind: IntroSkipKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackNotice {
  Failed(PlaybackError),
  Warnings(Vec<PlaybackWarning>),
  CleanupFailed(PlaybackCleanupError),
}

/// Lifecycle facts the session accepted while handling one input.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlaybackTransition {
  /// A replacement (start, stop, or teardown) was accepted, invalidating
  /// transient presentation tied to the previous controller generation.
  /// Reported once at acceptance; dispatching an already-accepted queued
  /// replacement never repeats it.
  pub replacement_accepted: bool,
  /// How the input's controller-facing work was accepted.
  pub controller: ControllerAcceptance,
}

/// How one input's controller-facing work was accepted by the session.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ControllerAcceptance {
  /// The input carried no controller work.
  #[default]
  None,
  /// Controller-directed input the session declined: a guard rejection, a
  /// refresh dropped while busy, or a stale or mismatched settlement.
  Ignored,
  /// Controller work was accepted. `stop` carries the completion of an
  /// accepted Stop settlement so a waiting navigation resolves exactly once.
  Applied { stop: Option<StopCompletion> },
  /// The settlement retired a controller detached by teardown. Its result is
  /// consumed only to drive shutdown and is never applied to presentation.
  DetachedCleanup,
}

/// Outcome of an accepted Stop settlement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StopCompletion {
  Succeeded,
  Failed,
}

/// Result of handling one input: the effects to execute plus the lifecycle
/// facts accepted during the step.
#[derive(Clone, Default)]
pub struct PlaybackStep {
  pub effects: Vec<PlaybackEffect>,
  pub transition: PlaybackTransition,
}

impl PlaybackStep {
  /// Accepted controller work carrying `effects`.
  fn applied(effects: Vec<PlaybackEffect>) -> Self {
    Self {
      effects,
      transition: PlaybackTransition {
        controller: ControllerAcceptance::Applied { stop: None },
        ..PlaybackTransition::default()
      },
    }
  }

  /// An accepted Stop settlement carrying its completion.
  fn stop_settled(stop: StopCompletion) -> Self {
    Self {
      effects: Vec::new(),
      transition: PlaybackTransition {
        controller: ControllerAcceptance::Applied { stop: Some(stop) },
        ..PlaybackTransition::default()
      },
    }
  }

  /// Controller-directed input the session declined.
  fn ignored() -> Self {
    Self {
      effects: Vec::new(),
      transition: PlaybackTransition {
        controller: ControllerAcceptance::Ignored,
        ..PlaybackTransition::default()
      },
    }
  }

  /// A settlement that retired a detached controller.
  fn detached_cleanup(effects: Vec<PlaybackEffect>) -> Self {
    Self {
      effects,
      transition: PlaybackTransition {
        controller: ControllerAcceptance::DetachedCleanup,
        ..PlaybackTransition::default()
      },
    }
  }
}

/// Lifecycle projection of the session's controller occupancy.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaybackLifecycleView {
  /// No controller operation is in flight or detached.
  pub settled: bool,
  /// An accepted replacement is still in progress.
  pub replacing: bool,
  /// Bumped each time a replacement is accepted; consumers invalidate
  /// transient presentation when it changes.
  pub replacement_generation: u64,
  /// Playback is active for account gating: Now Playing is held or a
  /// command-class operation occupies the controller.
  pub playback_active: bool,
  /// Presentation must be retained: Now Playing is held or any controller
  /// operation other than transient OSD text is outstanding.
  pub retain_presentation: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionView {
  pub tools: PlaybackToolsView,
  pub now_playing: Option<NowPlayingView>,
  pub tracks: TracksView,
  pub adjacent: AdjacentView,
  pub upcoming: UpcomingQueueView,
  pub intro_prompt: Option<IntroPromptView>,
  /// Real fetched intro/credit ranges for the active item; empty while no
  /// playback is active, the fetch has not settled, or ranges were retired.
  pub intro_ranges: Arc<[IntroSkipRange]>,
  pub notice: Option<PlaybackNotice>,
  pub engine_available: bool,
  pub busy: bool,
  pub lifecycle: PlaybackLifecycleView,
  pub can_start_login: bool,
  pub quit_may_proceed: bool,
}
pub struct PlaybackSession {
  snapshot: Option<crate::playback::PlaybackSnapshot>,
  tracks: TracksView,
  adjacent: AdjacentState,
  upcoming: ViewingQueue<QueuedPlayback>,
  upcoming_view: UpcomingQueueView,
  intro: IntroSkipper,
  skipper_available: bool,
  notice: Option<PlaybackNotice>,
  engine_available: bool,
  desired_paused: Option<bool>,
  desired_muted: Option<bool>,
  epoch: u64,
  sequence: u64,
  in_flight: Option<InFlight>,
  detached: Option<DetachedController>,
  pending_intro: Option<EffectId>,
  pending_adjacent: [Option<EffectId>; 2],
  pending: VecDeque<ControllerRequest>,
  cleanup_pending: bool,
  quitting: bool,
  /// Display-free suspension: queued start/resume work was cancelled and
  /// automatic adjacent/end-file advancement stays parked until an explicit
  /// play intent lifts it (ADR 0043).
  suspended: bool,
  auto_next_episode: bool,
  playback_admitted: bool,
  /// The session-owned intro prompt text is on the controller's OSD; only a
  /// dedicated clear may retire it so unrelated feedback is never clobbered.
  prompt_osd: bool,
  replacing: bool,
  replacement_generation: u64,
}

impl Default for PlaybackSession {
  fn default() -> Self {
    let upcoming = ViewingQueue::default();
    let upcoming_view = UpcomingQueueView {
      revision: upcoming.revision(),
      ..Default::default()
    };
    Self {
      snapshot: None,
      tracks: TracksView::Unavailable,
      adjacent: AdjacentState::default(),
      upcoming,
      upcoming_view,
      intro: IntroSkipper::default(),
      skipper_available: false,
      notice: None,
      engine_available: false,
      desired_paused: None,
      desired_muted: None,
      epoch: 0,
      sequence: 0,
      in_flight: None,
      detached: None,
      pending_intro: None,
      pending_adjacent: [None, None],
      pending: VecDeque::new(),
      cleanup_pending: false,
      quitting: false,
      suspended: false,
      auto_next_episode: true,
      playback_admitted: true,
      prompt_osd: false,
      replacing: false,
      replacement_generation: 0,
    }
  }
}

impl PlaybackSession {
  /// Controls natural-end advancement; an explicit Next command stays available.
  pub fn set_auto_next_episode(&mut self, enabled: bool) {
    self.auto_next_episode = enabled;
  }

  /// The effective mode of this playback session, including temporary UI choices.
  pub fn intro_mode(&self) -> IntroSkipMode {
    self.intro.mode()
  }

  /// Resolves the actual target's current intro policy immediately before its
  /// Start settlement. Only that in-flight Start is updated; retired effects
  /// cannot change the active policy or revive an earlier range fetch.
  pub fn set_start_intro_availability(
    &mut self,
    id: EffectId,
    target_item_id: &str,
    availability: IntroAvailability,
  ) -> bool {
    if id.epoch != self.epoch {
      return false;
    }
    let Some(in_flight) = self.in_flight.as_mut().filter(|pending| pending.id == id) else {
      return false;
    };
    let ControllerOperation::Start {
      target_id, intro, ..
    } = &mut in_flight.operation
    else {
      return false;
    };
    if target_id != target_item_id {
      return false;
    }
    *intro = availability;
    true
  }

  pub fn handle(&mut self, input: PlaybackInput, now: Instant) -> PlaybackStep {
    let generation = self.replacement_generation;
    let mut step = match input {
      PlaybackInput::Intent(intent) => self.handle_intent(*intent, now),
      PlaybackInput::Event(event) => self.handle_event(*event, now),
    };
    // The policy may have retired a live prompt this step (range exit,
    // dismissal, mode change, or replacement); retire its OSD without
    // touching unrelated on-screen feedback.
    step.effects.extend(self.retire_prompt_osd());
    // Acceptance bumps the generation, so a queued or coalesced replacement
    // reports once here and its later dispatch never repeats the fact.
    step.transition.replacement_accepted = self.replacement_generation != generation;
    // A replacement completes when the controller is idle again; clearing on
    // every step also releases replacements that needed no controller work.
    if !self.controller_busy() {
      self.replacing = false;
    }
    self.sync_upcoming_view();
    step
  }

  /// Revokes queued starts, resumes, and automatic advancement without
  /// pausing the current player. Reopening admission never replays revoked
  /// commands. Already dispatched work must also check admission at execution.
  pub fn set_playback_admitted(&mut self, admitted: bool) {
    self.playback_admitted = admitted;
    if !admitted {
      self.upcoming.release_pending();
      self.pending.retain(|pending| {
        !matches!(
          pending.command,
          ControllerCommand::Start { .. }
            | ControllerCommand::SetPaused(false)
            | ControllerCommand::PlaybackTool { .. }
        )
      });
      self.desired_paused = None;
      self.sync_upcoming_view();
    }
  }

  pub fn view(&self) -> SessionView {
    let mut tools = self
      .snapshot
      .as_ref()
      .map(|snapshot| snapshot.tools.clone())
      .unwrap_or_default();
    if self.replacing || self.cleanup_pending || self.quitting {
      tools = PlaybackToolsView::default();
    }
    tools.busy = self
      .in_flight
      .as_ref()
      .is_some_and(|flight| matches!(flight.operation, ControllerOperation::PlaybackTool { .. }))
      || self
        .pending
        .iter()
        .any(|pending| matches!(pending.operation, ControllerOperation::PlaybackTool { .. }));
    let tracks = if tools.tracks.is_empty() {
      self.tracks.clone()
    } else {
      ready_tracks(tools.tracks.clone())
    };
    let now_playing = self.snapshot.as_ref().and_then(|snapshot| {
      snapshot.now_playing.as_ref().map(|item| {
        let duration_seconds = (snapshot.transport.duration.is_finite()
          && snapshot.transport.duration > 0.0)
          .then_some(snapshot.transport.duration)
          .or(item.runtime_seconds);
        NowPlayingView {
          item: item.clone(),
          paused: self.desired_paused.unwrap_or(snapshot.transport.paused),
          position_seconds: snapshot.transport.time_pos,
          duration_seconds,
          volume: snapshot.transport.volume,
          muted: self.desired_muted.unwrap_or(snapshot.transport.muted),
        }
      })
    });
    SessionView {
      tools,
      now_playing,
      tracks,
      adjacent: self.effective_adjacent(),
      upcoming: self.upcoming_view.clone(),
      intro_prompt: self
        .intro
        .prompt_kind()
        .map(|kind| IntroPromptView { kind }),
      intro_ranges: self.intro.ranges(),
      notice: self.notice.clone(),
      engine_available: self.engine_available,
      busy: self.presentation_busy(),
      lifecycle: self.lifecycle(),
      can_start_login: !self.cleanup_pending,
      quit_may_proceed: self.quitting && !self.controller_busy() && !self.cleanup_pending,
    }
  }

  /// Whether a fullscreen action can still target the currently visible player.
  #[must_use]
  pub fn can_toggle_fullscreen(&self) -> bool {
    self
      .snapshot
      .as_ref()
      .and_then(|snapshot| snapshot.now_playing.as_ref())
      .is_some()
      && !self.controller_busy()
      && !self.quitting
      && !self.cleanup_pending
  }

  fn handle_intent(&mut self, intent: PlaybackIntent, now: Instant) -> PlaybackStep {
    if let PlaybackIntent::PlayQueued { revision, id, .. } = &intent {
      if *revision != self.upcoming.revision()
        || self.upcoming.pending().is_some()
        || self.queued_playable(*id).is_none()
      {
        return PlaybackStep::ignored();
      }
    }
    // An explicit play intent is the only way out of display-free
    // suspension; it is lifted before the intent is evaluated so the command
    // authorizes fresh controller work on its own lease.
    if matches!(
      intent,
      PlaybackIntent::Start { .. }
        | PlaybackIntent::PlayQueued { .. }
        | PlaybackIntent::PlayAdjacent(_)
        | PlaybackIntent::TogglePaused
        | PlaybackIntent::SetPaused(false)
    ) {
      if !self.playback_admitted {
        return PlaybackStep::ignored();
      }
      self.suspended = false;
    }
    match intent {
      PlaybackIntent::Start {
        item,
        position,
        intro,
        selection,
      } => {
        if !self.engine_available || self.quitting {
          return PlaybackStep::ignored();
        }
        self.enqueue(ControllerRequest::start(
          item, position, intro, *selection, false,
        ))
      }
      PlaybackIntent::TogglePaused => {
        let Some(paused) = self.current_paused() else {
          return PlaybackStep::ignored();
        };
        self.desired_paused = Some(!paused);
        self.enqueue(ControllerRequest::controlled(
          RequestKind::Paused,
          ControllerCommand::SetPaused(!paused),
        ))
      }
      PlaybackIntent::ToggleFullscreen => {
        // A toggle must not queue behind a replacement or shutdown and affect
        // a different player session than the one visible when it was pressed.
        if !self.can_toggle_fullscreen() {
          return PlaybackStep::ignored();
        }
        self.enqueue(ControllerRequest::controlled(
          RequestKind::Fullscreen,
          ControllerCommand::ToggleFullscreen,
        ))
      }
      PlaybackIntent::ToggleStats => {
        if self.snapshot.is_none() {
          return PlaybackStep::ignored();
        }
        self.enqueue(ControllerRequest::stats())
      }
      PlaybackIntent::SetPaused(paused) => {
        if self.snapshot.is_none() {
          return PlaybackStep::ignored();
        }
        self.desired_paused = Some(paused);
        self.enqueue(ControllerRequest::controlled(
          RequestKind::Paused,
          ControllerCommand::SetPaused(paused),
        ))
      }
      PlaybackIntent::Seek(position) => {
        if self.snapshot.is_none() {
          return PlaybackStep::ignored();
        }
        self.enqueue(ControllerRequest::controlled(
          RequestKind::Seek,
          ControllerCommand::Seek(position),
        ))
      }
      PlaybackIntent::SetVolume(volume) => {
        if self.snapshot.is_none() {
          return PlaybackStep::ignored();
        }
        self.enqueue(ControllerRequest::controlled(
          RequestKind::Volume,
          ControllerCommand::SetVolume(volume),
        ))
      }
      PlaybackIntent::SetSpeed(speed) => {
        if self.snapshot.is_none() || self.replacing {
          return PlaybackStep::ignored();
        }
        self.enqueue(ControllerRequest::controlled(
          RequestKind::Speed,
          ControllerCommand::SetSpeed(speed),
        ))
      }
      PlaybackIntent::SetMuted(muted) => {
        if self.snapshot.is_none() {
          return PlaybackStep::ignored();
        }
        self.desired_muted = Some(muted);
        self.enqueue(ControllerRequest::controlled(
          RequestKind::Muted,
          ControllerCommand::SetMuted(muted),
        ))
      }
      PlaybackIntent::SelectAudioTrack(id) => self.select_track(true, Some(id)),
      PlaybackIntent::SelectSubtitleTrack(id) => self.select_track(false, id),
      PlaybackIntent::PlaybackTool { file, action } => {
        if self.replacing
          || self.suspended
          || !self.playback_admitted
          || self.view().tools.busy
          || self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.tools.file)
            != Some(file)
        {
          return PlaybackStep::ignored();
        }
        self.enqueue(ControllerRequest {
          kind: RequestKind::PlaybackTool,
          command: ControllerCommand::PlaybackTool { file, action },
          operation: ControllerOperation::PlaybackTool { file },
        })
      }
      PlaybackIntent::Stop => {
        self.upcoming.release_pending();
        self.enqueue(ControllerRequest::stop())
      }
      PlaybackIntent::Suspend => self.suspend(),
      PlaybackIntent::PlayAdjacent(direction) => self.play_adjacent(direction),
      PlaybackIntent::PlayQueued {
        revision,
        id,
        intro,
      } => self.play_queued(revision, id, intro, false),
      PlaybackIntent::SkipIntro => self.apply_intro_action(now, true),
      PlaybackIntent::DismissIntro => {
        self.intro.dismiss_prompt();
        PlaybackStep::default()
      }
      PlaybackIntent::Tick => {
        self.intro.advance_time(now);
        if self.snapshot.is_none() || self.quitting {
          PlaybackStep::ignored()
        } else {
          self.enqueue(ControllerRequest::refresh())
        }
      }
      PlaybackIntent::Disconnect => self.begin_teardown(false),
      PlaybackIntent::Quit => self.begin_teardown(true),
      PlaybackIntent::SetIntroMode(mode) => {
        self.intro.set_mode(mode);
        if mode == IntroSkipMode::Off {
          self.pending_intro = None;
        }
        PlaybackStep::default()
      }
    }
  }

  fn handle_event(&mut self, event: PlaybackEvent, now: Instant) -> PlaybackStep {
    match event {
      PlaybackEvent::EngineAvailability(available) => {
        self.engine_available = available;
        PlaybackStep::default()
      }
      PlaybackEvent::ControllerSettled { id, settlement } => {
        self.settle_controller(id, settlement, now)
      }
      PlaybackEvent::IntroRangesSettled { id, result } => {
        if id.epoch != self.epoch || self.pending_intro != Some(id) {
          return PlaybackStep::default();
        }
        self.pending_intro = None;
        self.intro.replace_ranges(result.unwrap_or_default());
        PlaybackStep::default()
      }
      PlaybackEvent::AdjacentSettled {
        id,
        direction,
        result,
      } => {
        let index = direction.index();
        if id.epoch != self.epoch || self.pending_adjacent[index] != Some(id) {
          return PlaybackStep::default();
        }
        self.pending_adjacent[index] = None;
        self.adjacent.set(direction, result);
        PlaybackStep::default()
      }
    }
  }

  fn enqueue(&mut self, request: ControllerRequest) -> PlaybackStep {
    let is_start = matches!(request.kind, RequestKind::Start { .. });
    if self.controller_busy() {
      if request.kind == RequestKind::Refresh {
        return PlaybackStep::ignored();
      }
      if self.is_duplicate_in_flight(&request) {
        if let RequestKind::Start { target_id } = &request.kind {
          for pending in &self.pending {
            if matches!(&pending.kind, RequestKind::Start { target_id: queued_target } if queued_target != target_id)
            {
              if let Some(claim) = pending.operation.queue_claim() {
                self.upcoming.settle(claim, false);
              }
            }
          }
          self.pending.retain(|pending| {
            !matches!(
              &pending.kind,
              RequestKind::Start {
                target_id: queued_target,
              } if queued_target != target_id
            )
          });
          self.invalidate_auxiliary();
        }
        // A coalesced replacement is still accepted: it cancels queued
        // different-target starts and invalidates the old transient UI.
        self.mark_replacement();
        return PlaybackStep::applied(Vec::new());
      }
      if is_start {
        self.invalidate_auxiliary();
      }
      // Accepted replacements invalidate transient presentation at enqueue
      // time, not when the queued request reaches the controller.
      if is_start || request.kind == RequestKind::Stop {
        self.mark_replacement();
      }
      self.queue_request(request);
      return PlaybackStep::applied(Vec::new());
    }
    if is_start || request.kind == RequestKind::Stop {
      self.mark_replacement();
    }
    PlaybackStep::applied(self.dispatch(request))
  }

  fn is_duplicate_in_flight(&self, request: &ControllerRequest) -> bool {
    let Some(in_flight) = self.in_flight.as_ref() else {
      return false;
    };
    match (&request.operation, &in_flight.operation) {
      (
        ControllerOperation::Start {
          target_id: new_target,
          ..
        },
        ControllerOperation::Start {
          target_id: current_target,
          ..
        },
      ) => new_target == current_target,
      (ControllerOperation::Stop, ControllerOperation::Stop) => true,
      _ => false,
    }
  }

  fn queue_request(&mut self, request: ControllerRequest) {
    if matches!(request.kind, RequestKind::Start { .. } | RequestKind::Stop) {
      for pending in &self.pending {
        if let Some(claim) = pending.operation.queue_claim() {
          self.upcoming.settle(claim, false);
        }
      }
      self.pending.clear();
    } else {
      self.pending.retain(|pending| pending.kind != request.kind);
    }
    self.pending.push_back(request);
  }

  fn dispatch(&mut self, request: ControllerRequest) -> Vec<PlaybackEffect> {
    if matches!(request.kind, RequestKind::Start { .. }) {
      self.bump_epoch();
      self.invalidate_auxiliary();
    }
    if matches!(
      request.kind,
      RequestKind::AudioTrack | RequestKind::SubtitleTrack
    ) {
      self.tracks = TracksView::Loading;
    }
    match &request.command {
      ControllerCommand::SetPaused(paused) => self.desired_paused = Some(*paused),
      ControllerCommand::SetMuted(muted) => self.desired_muted = Some(*muted),
      _ => {}
    }
    // Any dispatched OSD text replaces whatever the screen shows: the
    // session-owned prompt flag only survives until something else displays.
    if matches!(
      request.command,
      ControllerCommand::ShowText { .. } | ControllerCommand::IntroPrompt { .. }
    ) {
      self.prompt_osd = false;
    }
    let id = self.next_effect_id();
    let ControllerRequest {
      command, operation, ..
    } = request;
    self.in_flight = Some(InFlight { id, operation });
    vec![PlaybackEffect::Controller(id, command)]
  }

  fn dispatch_next(&mut self) -> Vec<PlaybackEffect> {
    while let Some(request) = self.pending.pop_front() {
      if let ControllerCommand::PlaybackTool { file, .. } = &request.command {
        if self.suspended
          || !self.playback_admitted
          || self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.tools.file)
            != Some(*file)
        {
          continue;
        }
      }
      return self.dispatch(request);
    }
    Vec::new()
  }

  fn settle_controller(
    &mut self,
    id: EffectId,
    settlement: ControllerSettlement,
    now: Instant,
  ) -> PlaybackStep {
    if let Some(detached) = self.detached {
      if detached.id == id {
        self.detached = None;
        if detached.was_shutdown {
          if let ControllerSettlement::Shutdown(outcome) = settlement {
            self.finish_shutdown(outcome);
          }
          return PlaybackStep::detached_cleanup(Vec::new());
        }
        return PlaybackStep::detached_cleanup(self.dispatch_shutdown());
      }
    }
    if id.epoch != self.epoch || self.in_flight.as_ref().map(|effect| effect.id) != Some(id) {
      return PlaybackStep::ignored();
    }
    let Some(in_flight) = self.in_flight.take() else {
      return PlaybackStep::ignored();
    };
    let mut step = self.apply_settlement(in_flight.operation, settlement, now);
    if self.in_flight.is_none() && !self.cleanup_pending && !self.quitting {
      step.effects.extend(self.dispatch_next());
    }
    step
  }

  fn apply_settlement(
    &mut self,
    operation: ControllerOperation,
    settlement: ControllerSettlement,
    now: Instant,
  ) -> PlaybackStep {
    if let Some(claim) = operation.queue_claim() {
      let started = matches!(&settlement, ControllerSettlement::Started(Ok(outcome))
        if self.upcoming.claimed(claim).is_some_and(|entry| outcome.playback.snapshot.now_playing.as_ref()
          .is_some_and(|playing| playing.item_id == entry.playable.item_id())));
      self.upcoming.settle(claim, started);
    }
    match (operation, settlement) {
      (
        ControllerOperation::Start { .. }
        | ControllerOperation::Controlled
        | ControllerOperation::PlaybackTool { .. },
        ControllerSettlement::AdmissionRejected,
      ) => {
        self.desired_paused = None;
        PlaybackStep::ignored()
      }
      (ControllerOperation::Start { intro, .. }, ControllerSettlement::Started(result)) => {
        PlaybackStep::applied(self.finish_start(result, intro))
      }
      (ControllerOperation::Controlled, ControllerSettlement::Controlled(result)) => {
        self.finish_control(result);
        PlaybackStep::applied(Vec::new())
      }
      (ControllerOperation::Stop, ControllerSettlement::Stopped(result)) => {
        let stop = if result.is_ok() {
          StopCompletion::Succeeded
        } else {
          StopCompletion::Failed
        };
        self.finish_stop(result);
        PlaybackStep::stop_settled(stop)
      }
      (
        ControllerOperation::Refresh,
        ControllerSettlement::Refreshed {
          outcome,
          client_messages,
        },
      ) => PlaybackStep::applied(self.finish_refresh(outcome, &client_messages, now)),
      (ControllerOperation::TrackSelection, ControllerSettlement::TrackSelected(result)) => {
        self.finish_track_selection(result);
        PlaybackStep::applied(Vec::new())
      }
      (
        ControllerOperation::PlaybackTool { file },
        ControllerSettlement::ToolApplied { tools, seeked },
      ) => {
        if self.replacing || (seeked.is_some() && tools.file != Some(file)) {
          return PlaybackStep::ignored();
        }
        if !self.replacing {
          if self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.tools.file)
            != Some(file)
          {
            return PlaybackStep::ignored();
          }
          if let Some(outcome) = seeked {
            self.finish_control(Ok(*outcome));
          }
          if let Some(snapshot) = self
            .snapshot
            .as_mut()
            .filter(|snapshot| snapshot.tools.file == Some(file))
          {
            if tools.file == Some(file) || tools.file.is_none() {
              snapshot.tools = tools;
            }
          }
        }
        PlaybackStep::applied(Vec::new())
      }
      (ControllerOperation::Prompt { token }, ControllerSettlement::OsdShown(result)) => {
        self.prompt_osd = result.is_ok();
        self.intro.prompt_settled(token, result.is_ok(), now);
        if let Err(error) = result {
          self.notice = Some(PlaybackNotice::Failed(error));
        }
        PlaybackStep::applied(Vec::new())
      }
      (ControllerOperation::Osd, ControllerSettlement::OsdShown(result)) => {
        if let Err(error) = result {
          self.notice = Some(PlaybackNotice::Failed(error));
        }
        PlaybackStep::applied(Vec::new())
      }
      // Retiring the session-owned prompt is housekeeping: its result never
      // surfaces as a notice.
      (ControllerOperation::PromptClear, ControllerSettlement::OsdShown(_)) => {
        PlaybackStep::applied(Vec::new())
      }
      (ControllerOperation::Shutdown, ControllerSettlement::Shutdown(outcome)) => {
        self.finish_shutdown(outcome);
        PlaybackStep::applied(Vec::new())
      }
      // A settlement whose kind does not match the in-flight operation is
      // consumed so the queue can advance, but its result is never applied.
      _ => PlaybackStep::ignored(),
    }
  }

  fn finish_start(
    &mut self,
    result: Result<PlaybackStartOutcome, PlaybackError>,
    intro: IntroAvailability,
  ) -> Vec<PlaybackEffect> {
    match result {
      Ok(outcome) => {
        let PlaybackStartOutcome { playback, tracks } = outcome;
        let PlaybackOutcome { snapshot, warnings } = playback;
        self.snapshot = Some(snapshot);
        self.sync_desired_transport();
        self.tracks = match tracks {
          Ok(tracks) => ready_tracks(tracks),
          Err(_) => TracksView::Unavailable,
        };
        self.adjacent = AdjacentState::default();
        self.intro = IntroSkipper::with_manual_policy(intro.mode, ManualPromptPolicy::WholeRange);
        self.skipper_available = intro.skipper_available;
        self.set_warning_notice(warnings);
        self.start_auxiliary(intro)
      }
      Err(error) => {
        if clears_snapshot_on_start_failure(error) {
          self.clear_playback_context();
        } else {
          self.sync_desired_transport();
        }
        self.notice = Some(PlaybackNotice::Failed(error));
        Vec::new()
      }
    }
  }

  fn finish_control(&mut self, result: Result<PlaybackOutcome, PlaybackError>) {
    match result {
      Ok(outcome) => {
        self.intro.update_stays(outcome.snapshot.transport.time_pos);
        self.snapshot = Some(outcome.snapshot);
        self.sync_desired_transport();
        self.set_warning_notice(outcome.warnings);
      }
      Err(error) => {
        self.sync_desired_transport();
        self.notice = Some(PlaybackNotice::Failed(error));
      }
    }
  }

  fn finish_stop(&mut self, result: Result<PlaybackStopOutcome, PlaybackError>) {
    match result {
      Ok(_outcome) => {
        self.clear_playback_context();
        self.notice = None;
      }
      Err(error) => {
        self.sync_desired_transport();
        self.notice = Some(PlaybackNotice::Failed(error));
      }
    }
  }

  fn finish_refresh(
    &mut self,
    outcome: PlaybackRefreshOutcome,
    client_messages: &[String],
    now: Instant,
  ) -> Vec<PlaybackEffect> {
    let PlaybackRefreshOutcome {
      snapshot,
      state,
      warnings,
    } = outcome;
    // A refresh may finish after the user queued Play or Stop. The upcoming
    // list survives replacement, so unlike adjacent caches it must explicitly
    // yield to that already accepted command.
    let replacement_pending = self
      .pending
      .iter()
      .any(|request| matches!(request.kind, RequestKind::Start { .. } | RequestKind::Stop));
    match state {
      PlaybackRefreshState::Active => {
        self.snapshot = Some(snapshot);
        self.sync_desired_transport();
        self.set_warning_notice(warnings);
        // Automatic follow-on work stays parked while the session is
        // suspended; only explicit play intents resume it.
        if self.suspended || !self.playback_admitted || replacement_pending {
          return Vec::new();
        }
        if let Some(direction) = adjacent_direction_from_client_messages(client_messages) {
          return self.play_adjacent(direction).effects;
        }
        self
          .apply_intro_action(now, manual_intro_skip_requested(client_messages))
          .effects
      }
      PlaybackRefreshState::Idle => {
        self.clear_playback_context();
        self.set_warning_notice(warnings);
        Vec::new()
      }
      PlaybackRefreshState::Ended(PlaybackEndReason::EndOfFile) => {
        self.notice = None;
        // Natural end of playback advances to the prefetched next episode,
        // dispatching the same start a manual Next press would. A suspended
        // session never advances on its own: the ended item is retired and
        // the next one waits for an explicit play intent.
        if self.playback_admitted
          && !self.suspended
          && !replacement_pending
          && self.auto_next_episode
          && (!self.upcoming.entries().is_empty()
            || self.adjacent.item(AdjacentDirection::Next).is_some())
        {
          return self.play_adjacent(AdjacentDirection::Next).effects;
        }
        self.clear_playback_context();
        Vec::new()
      }
      PlaybackRefreshState::Ended(PlaybackEndReason::Error | PlaybackEndReason::Disconnected) => {
        self.clear_playback_context();
        self.notice = Some(PlaybackNotice::Failed(PlaybackError::MpvControlFailed));
        Vec::new()
      }
    }
  }

  fn finish_track_selection(&mut self, result: Result<TrackSelectionOutcome, PlaybackError>) {
    match result {
      Ok(outcome) => {
        if let Some(snapshot) = self.snapshot.as_mut() {
          snapshot.tools.tracks = outcome.tracks.clone();
        }
        self.tracks = ready_tracks(outcome.tracks);
        self.set_warning_notice(outcome.warnings);
      }
      Err(error) => {
        self.tracks = TracksView::Unavailable;
        self.notice = Some(PlaybackNotice::Failed(error));
      }
    }
  }

  fn finish_shutdown(&mut self, outcome: PlaybackShutdownOutcome) {
    match outcome.cleanup {
      Ok(()) => {
        self.cleanup_pending = false;
        self.set_warning_notice(outcome.warnings);
      }
      Err(error) => {
        self.cleanup_pending = !self.quitting;
        self.notice = Some(PlaybackNotice::CleanupFailed(error));
      }
    }
  }

  fn start_auxiliary(&mut self, availability: IntroAvailability) -> Vec<PlaybackEffect> {
    let Some(item) = self
      .snapshot
      .as_ref()
      .and_then(|snapshot| snapshot.now_playing.as_ref())
    else {
      return Vec::new();
    };
    let item_id = item.item_id.clone();
    let is_episode = item.item_type == "Episode";
    let fetch_intro = should_fetch_intro_ranges(availability, &item.item_type);
    let mut effects = Vec::with_capacity(3);
    if is_episode {
      self.adjacent.previous = AdjacentSlot::Loading;
      self.adjacent.next = AdjacentSlot::Loading;
      for direction in [AdjacentDirection::Previous, AdjacentDirection::Next] {
        let id = self.next_effect_id();
        self.pending_adjacent[direction.index()] = Some(id);
        effects.push(PlaybackEffect::LookupAdjacent(id, direction));
      }
    }
    if fetch_intro {
      let id = self.next_effect_id();
      self.pending_intro = Some(id);
      effects.push(PlaybackEffect::FetchIntroRanges(id, item_id));
    }
    effects
  }

  fn select_track(&mut self, audio: bool, id: Option<i64>) -> PlaybackStep {
    if self.replacing || self.suspended || !self.playback_admitted {
      return PlaybackStep::ignored();
    }
    let TracksView::Ready { tracks, .. } = &self.tracks else {
      return PlaybackStep::ignored();
    };
    let expected_type = if audio { "audio" } else { "sub" };
    if let Some(id) = id {
      if !tracks
        .iter()
        .any(|track| track.track_type == expected_type && track.id == id)
      {
        return PlaybackStep::ignored();
      }
    } else if audio {
      return PlaybackStep::ignored();
    }
    let (kind, command) = if audio {
      (
        RequestKind::AudioTrack,
        ControllerCommand::SelectAudioTrack(id.unwrap_or_default()),
      )
    } else {
      (
        RequestKind::SubtitleTrack,
        ControllerCommand::SelectSubtitleTrack(id),
      )
    };
    self.enqueue(ControllerRequest {
      kind,
      command,
      operation: ControllerOperation::TrackSelection,
    })
  }

  fn play_adjacent(&mut self, direction: AdjacentDirection) -> PlaybackStep {
    if direction == AdjacentDirection::Next {
      if let Some(entry) = self.upcoming.entries().first() {
        return self.play_queued(
          self.upcoming.revision(),
          entry.id,
          IntroAvailability {
            mode: self.intro.mode(),
            skipper_available: self.skipper_available,
          },
          true,
        );
      }
    }
    let Some(item) = self.adjacent.item(direction).cloned() else {
      return PlaybackStep::ignored();
    };
    self.enqueue(ControllerRequest::start(
      Playable::Media(item),
      PlaybackStartPosition::Beginning,
      IntroAvailability {
        mode: self.intro.mode(),
        skipper_available: self.skipper_available,
      },
      PlaybackSelection::default(),
      true,
    ))
  }

  fn apply_intro_action(&mut self, now: Instant, manual_requested: bool) -> PlaybackStep {
    let Some(position) = self
      .snapshot
      .as_ref()
      .map(|snapshot| snapshot.transport.time_pos)
    else {
      return PlaybackStep::ignored();
    };
    let input = if manual_requested {
      IntroSkipInput::ManualSkip
    } else {
      IntroSkipInput::Position
    };
    let Some(action) = self.intro.observe(position, now, input) else {
      return PlaybackStep::ignored();
    };
    match action {
      IntroSkipAction::Seek(target) => self.enqueue(ControllerRequest::controlled(
        RequestKind::Seek,
        ControllerCommand::Seek(target),
      )),
      IntroSkipAction::ShowPrompt { token, duration_ms } => {
        self.enqueue(ControllerRequest::prompt(
          token,
          duration_ms,
          "Skip available — use the JellyPilot skip-intro shortcut".to_owned(),
        ))
      }
      IntroSkipAction::ManualSkip(seek_target) => {
        let step = self.enqueue(ControllerRequest::controlled(
          RequestKind::Seek,
          ControllerCommand::Seek(seek_target),
        ));
        self.queue_request(ControllerRequest::osd(
          "Skipped segment".to_owned(),
          INTRO_CONFIRMATION_DURATION_MS,
        ));
        step
      }
    }
  }

  /// Retire the session-owned intro prompt OSD once the policy no longer
  /// presents it. The dedicated clear only runs while the prompt text is
  /// still the last thing shown and no other text is queued, so unrelated
  /// feedback is never clobbered.
  fn retire_prompt_osd(&mut self) -> Vec<PlaybackEffect> {
    if !self.prompt_osd || self.intro.prompt_kind().is_some() {
      return Vec::new();
    }
    if self.pending.iter().any(|request| {
      matches!(
        request.command,
        ControllerCommand::ShowText { .. } | ControllerCommand::IntroPrompt { .. }
      )
    }) {
      return Vec::new();
    }
    let request = ControllerRequest::clear_prompt();
    if self.controller_busy() {
      self.queue_request(request);
      Vec::new()
    } else {
      self.dispatch(request)
    }
  }
  /// Display-free suspension (ADR 0043): the window closed while the session
  /// stays resident. Queued work that could start or resume playback is
  /// cancelled outright — it must never inherit a fresh presentation lease
  /// from a later explicit command — while display-free controls (pause,
  /// volume, seek, tracks) still drain. Outstanding adjacent lookups lose
  /// their authorization; resolved adjacent items stay available for an
  /// explicit PlayAdjacent. The transport projection is untouched: it keeps
  /// reporting the real engine state, so a close pause that never landed
  /// never masquerades as paused.
  fn suspend(&mut self) -> PlaybackStep {
    self.suspended = true;
    self.upcoming.release_pending();
    self.pending.retain(|pending| {
      !matches!(
        pending.kind,
        RequestKind::Start { .. } | RequestKind::PlaybackTool
      ) && !matches!(pending.command, ControllerCommand::SetPaused(false))
    });
    self.pending_adjacent = [None, None];
    // Lookups cancelled above must not project Loading forever.
    for slot in [&mut self.adjacent.previous, &mut self.adjacent.next] {
      if matches!(slot, AdjacentSlot::Loading) {
        *slot = AdjacentSlot::Idle;
      }
    }
    PlaybackStep::default()
  }

  fn begin_teardown(&mut self, quitting: bool) -> PlaybackStep {
    self.upcoming.reset();
    if quitting {
      self.quitting = true;
    }
    let controller_owned = self.snapshot.is_some() || self.engine_available;
    self.bump_epoch();
    self.pending.clear();
    self.invalidate_auxiliary();
    if !quitting {
      self.clear_playback_context();
      self.notice = None;
    }
    // Teardown always invalidates the current presentation generation, even
    // when no controller work remains to retire.
    self.mark_replacement();
    if let Some(in_flight) = self.in_flight.take() {
      self.cleanup_pending = true;
      self.detached = Some(DetachedController {
        id: in_flight.id,
        was_shutdown: matches!(in_flight.operation, ControllerOperation::Shutdown),
        occupancy: in_flight.operation.occupancy(),
      });
      PlaybackStep::applied(Vec::new())
    } else if self.detached.is_some() {
      self.cleanup_pending = true;
      PlaybackStep::applied(Vec::new())
    } else if controller_owned {
      PlaybackStep::applied(self.dispatch_shutdown())
    } else {
      self.cleanup_pending = false;
      PlaybackStep::applied(Vec::new())
    }
  }

  fn dispatch_shutdown(&mut self) -> Vec<PlaybackEffect> {
    let id = self.next_effect_id();
    self.in_flight = Some(InFlight {
      id,
      operation: ControllerOperation::Shutdown,
    });
    self.cleanup_pending = true;
    vec![PlaybackEffect::Controller(id, ControllerCommand::Shutdown)]
  }

  fn controller_busy(&self) -> bool {
    self.in_flight.is_some() || self.detached.is_some()
  }

  /// Refresh occupancy never blocks presentation, even with queued controls.
  /// OSD text counts as busy while it occupies the controller.
  fn presentation_busy(&self) -> bool {
    self
      .controller_occupancy()
      .is_some_and(|occupancy| !matches!(occupancy, ControllerOccupancy::Refresh))
  }

  fn controller_occupancy(&self) -> Option<ControllerOccupancy> {
    self
      .in_flight
      .as_ref()
      .map(|in_flight| in_flight.operation.occupancy())
      .or_else(|| self.detached.map(|detached| detached.occupancy))
  }

  fn has_now_playing(&self) -> bool {
    self
      .snapshot
      .as_ref()
      .is_some_and(|snapshot| snapshot.now_playing.is_some())
  }

  fn lifecycle(&self) -> PlaybackLifecycleView {
    let occupancy = self.controller_occupancy();
    PlaybackLifecycleView {
      settled: !self.controller_busy(),
      replacing: self.replacing,
      replacement_generation: self.replacement_generation,
      playback_active: self.has_now_playing()
        || matches!(occupancy, Some(ControllerOccupancy::Command)),
      retain_presentation: self.has_now_playing()
        || matches!(
          occupancy,
          Some(ControllerOccupancy::Command | ControllerOccupancy::Refresh)
        ),
    }
  }

  /// Records an accepted replacement: transient presentation is invalidated
  /// once at acceptance and `replacing` holds until the controller is idle.
  fn mark_replacement(&mut self) {
    self.replacing = true;
    self.replacement_generation = self.replacement_generation.wrapping_add(1);
  }

  fn current_paused(&self) -> Option<bool> {
    self.desired_paused.or_else(|| {
      self
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.transport.paused)
    })
  }
  fn sync_desired_transport(&mut self) {
    if let Some(snapshot) = self.snapshot.as_ref() {
      // The projection reports the real transport even while suspended: a
      // close whose pause was never acknowledged must not leave the player
      // and tray showing paused while the engine still plays. Suspension
      // only parks automatic work; it never falsifies the transport.
      self.desired_paused = Some(snapshot.transport.paused);
      self.desired_muted = Some(snapshot.transport.muted);
    } else {
      self.desired_paused = None;
      self.desired_muted = None;
    }
  }

  fn clear_playback_context(&mut self) {
    self.snapshot = None;
    self.desired_paused = None;
    self.desired_muted = None;
    self.tracks = TracksView::Unavailable;
    self.adjacent = AdjacentState::default();
    self.intro = IntroSkipper::default();
    self.skipper_available = false;
    self.invalidate_auxiliary();
  }

  fn invalidate_auxiliary(&mut self) {
    self.pending_intro = None;
    self.pending_adjacent = [None, None];
    self.adjacent = AdjacentState::default();
  }

  fn set_warning_notice(&mut self, warnings: Vec<PlaybackWarning>) {
    self.notice = (!warnings.is_empty()).then_some(PlaybackNotice::Warnings(warnings));
  }

  fn bump_epoch(&mut self) {
    self.epoch = self.epoch.wrapping_add(1);
    self.sequence = 0;
  }

  fn next_effect_id(&mut self) -> EffectId {
    self.sequence = self.sequence.wrapping_add(1);
    EffectId {
      epoch: self.epoch,
      sequence: self.sequence,
    }
  }
}

#[derive(Clone, Copy)]
struct DetachedController {
  id: EffectId,
  was_shutdown: bool,
  /// Occupancy class the abandoned operation held, so lifecycle projection
  /// keeps reporting its presentation weight until the settlement arrives.
  occupancy: ControllerOccupancy,
}

struct InFlight {
  id: EffectId,
  operation: ControllerOperation,
}

/// How an outstanding controller operation weighs on presentation.
#[derive(Clone, Copy)]
enum ControllerOccupancy {
  /// Start, control, stop, track selection, and shutdown: presentation busy,
  /// playback active, and artwork retained.
  Command,
  /// The periodic poll: never presentation busy, never playback active on its
  /// own, but its in-flight load still retains the outgoing item's artwork.
  Refresh,
  /// Transient on-screen text: presentation busy, but neither playback active
  /// nor artwork retaining.
  Osd,
}

enum ControllerOperation {
  Start {
    target_id: String,
    intro: IntroAvailability,
    queue_claim: Option<QueueClaim>,
  },
  Controlled,
  Stop,
  Refresh,
  TrackSelection,
  PlaybackTool {
    file: PlaybackFileToken,
  },
  Prompt {
    token: IntroPromptToken,
  },
  /// Retiring the session-owned prompt text; its result is housekeeping and
  /// never surfaces as a notice.
  PromptClear,
  Osd,
  Shutdown,
}

impl ControllerOperation {
  fn queue_claim(&self) -> Option<QueueClaim> {
    match self {
      Self::Start { queue_claim, .. } => *queue_claim,
      _ => None,
    }
  }
  fn occupancy(&self) -> ControllerOccupancy {
    match self {
      Self::Refresh => ControllerOccupancy::Refresh,
      Self::Prompt { .. } | Self::PromptClear | Self::Osd => ControllerOccupancy::Osd,
      Self::Start { .. }
      | Self::Controlled
      | Self::Stop
      | Self::TrackSelection
      | Self::PlaybackTool { .. }
      | Self::Shutdown => ControllerOccupancy::Command,
    }
  }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum RequestKind {
  Start { target_id: String },
  Paused,
  Fullscreen,
  Seek,
  Volume,
  Speed,
  Muted,
  AudioTrack,
  SubtitleTrack,
  PlaybackTool,
  ShowText,
  IntroPrompt,
  Stats,
  Stop,
  Refresh,
}

struct ControllerRequest {
  kind: RequestKind,
  command: ControllerCommand,
  operation: ControllerOperation,
}

impl ControllerRequest {
  fn start(
    item: Playable,
    position: PlaybackStartPosition,
    intro: IntroAvailability,
    selection: PlaybackSelection,
    continue_playback: bool,
  ) -> Self {
    let target_id = item.item_id().to_owned();
    Self {
      kind: RequestKind::Start {
        target_id: target_id.clone(),
      },
      command: ControllerCommand::Start {
        item,
        position,
        selection,
        continue_playback,
      },
      operation: ControllerOperation::Start {
        target_id,
        intro,
        queue_claim: None,
      },
    }
  }

  fn controlled(kind: RequestKind, command: ControllerCommand) -> Self {
    Self {
      kind,
      command,
      operation: ControllerOperation::Controlled,
    }
  }

  fn stop() -> Self {
    Self {
      kind: RequestKind::Stop,
      command: ControllerCommand::Stop,
      operation: ControllerOperation::Stop,
    }
  }

  fn refresh() -> Self {
    Self {
      kind: RequestKind::Refresh,
      command: ControllerCommand::Refresh,
      operation: ControllerOperation::Refresh,
    }
  }

  fn prompt(token: IntroPromptToken, duration_ms: u32, text: String) -> Self {
    Self {
      kind: RequestKind::IntroPrompt,
      command: ControllerCommand::IntroPrompt {
        text,
        duration_ms: i64::from(duration_ms),
      },
      operation: ControllerOperation::Prompt { token },
    }
  }

  fn clear_prompt() -> Self {
    Self {
      kind: RequestKind::IntroPrompt,
      command: ControllerCommand::IntroPrompt {
        text: String::new(),
        duration_ms: 0,
      },
      operation: ControllerOperation::PromptClear,
    }
  }

  fn osd(text: String, duration_ms: i64) -> Self {
    Self {
      kind: RequestKind::ShowText,
      command: ControllerCommand::ShowText { text, duration_ms },
      operation: ControllerOperation::Osd,
    }
  }

  fn stats() -> Self {
    Self {
      kind: RequestKind::Stats,
      command: ControllerCommand::ToggleStats,
      operation: ControllerOperation::Osd,
    }
  }
}

#[derive(Default)]
struct AdjacentState {
  previous: AdjacentSlot,
  next: AdjacentSlot,
}

impl AdjacentState {
  fn slot(&self, direction: AdjacentDirection) -> &AdjacentSlot {
    match direction {
      AdjacentDirection::Previous => &self.previous,
      AdjacentDirection::Next => &self.next,
    }
  }

  fn set(&mut self, direction: AdjacentDirection, result: Result<Option<MediaItem>, ()>) {
    let slot = match result {
      Ok(Some(item)) => AdjacentSlot::Available(item),
      Ok(None) | Err(()) => AdjacentSlot::Unavailable,
    };
    match direction {
      AdjacentDirection::Previous => self.previous = slot,
      AdjacentDirection::Next => self.next = slot,
    }
  }

  fn item(&self, direction: AdjacentDirection) -> Option<&MediaItem> {
    match self.slot(direction) {
      AdjacentSlot::Available(item) => Some(item),
      AdjacentSlot::Idle | AdjacentSlot::Loading | AdjacentSlot::Unavailable => None,
    }
  }

  fn view(&self) -> AdjacentView {
    AdjacentView {
      previous: self.previous.view(),
      next: self.next.view(),
    }
  }
}

#[derive(Default)]
#[allow(clippy::large_enum_variant)]
enum AdjacentSlot {
  #[default]
  Idle,
  Loading,
  Available(MediaItem),
  Unavailable,
}

impl AdjacentSlot {
  fn view(&self) -> AdjacentAvailability {
    match self {
      Self::Idle => AdjacentAvailability::Idle,
      Self::Loading => AdjacentAvailability::Loading,
      Self::Available(item) => AdjacentAvailability::Available {
        title: item.name.clone(),
      },
      Self::Unavailable => AdjacentAvailability::Unavailable,
    }
  }
}

fn should_fetch_intro_ranges(availability: IntroAvailability, item_type: &str) -> bool {
  availability.mode != IntroSkipMode::Off
    && availability.skipper_available
    && matches!(item_type, "Episode" | "Movie")
}

fn manual_intro_skip_requested(messages: &[String]) -> bool {
  messages
    .iter()
    .any(|message| message == "jellypilot-skip-intro")
}

fn adjacent_direction_from_client_messages(messages: &[String]) -> Option<AdjacentDirection> {
  messages.iter().find_map(|message| match message.as_str() {
    "jellypilot-next" => Some(AdjacentDirection::Next),
    "jellypilot-prev" => Some(AdjacentDirection::Previous),
    _ => None,
  })
}

const fn clears_snapshot_on_start_failure(error: PlaybackError) -> bool {
  matches!(
    error,
    PlaybackError::MpvStartFailed | PlaybackError::MpvLoadFailed
  )
}

fn ready_tracks(tracks: Vec<TrackInfo>) -> TracksView {
  let audio = tracks
    .iter()
    .find(|track| track.track_type == "audio" && track.selected)
    .map(|track| track.id);
  let subtitle = tracks
    .iter()
    .find(|track| track.subtitle_role == Some(SubtitleRole::Primary))
    .map(|track| track.id);
  TracksView::Ready {
    tracks,
    audio,
    subtitle,
  }
}

#[cfg(test)]
mod tests;
