//! Login surface (ADR 0029): provider/server/credential form state, Quick
//! Connect, password authentication, and saved-profile restore.
//!
//! Authentication itself is owned by the shared [`jellypilot_sdk::Sdk`]:
//! password, Quick Connect, and saved-profile validation all produce an SDK
//! [`ProfileCandidate`], and [`Sdk::activate_candidate`] performs the single
//! committed adoption. This module keeps only form state, presentation, and
//! the message plumbing between the SDK and the UI loop.

use std::sync::Arc;

use iced::futures::SinkExt;
use iced::Task;
use jellypilot_auth::login::{can_start_login, provider_key, validate_server_url, ConnectionPhase};
use jellypilot_auth::SavedProfileKey;
use jellypilot_core::config::{LoginPrefill, Settings};
use jellypilot_media_server::MediaServerProvider;
use jellypilot_sdk::{
  ProfileCandidate, QuickConnectListener, QuickConnectOutcome, QuickConnectSession, Sdk, SdkError,
};
use zeroize::Zeroizing;

use super::accounts;
use super::kernel::Kernel;
use super::message::{
  LoginMessage, Message, PasswordSubmission, ProtectedCandidate, ProtectedOutcome,
  QuickConnectEvent,
};
use super::state::{LoginMethod, LoginState, QuickConnectState};
use crate::i18n::UiText;
use jellypilot_core::diagnostics::{DiagnosticCategory, DiagnosticLevel};

/// Maps an SDK failure to the closest localized login error.
pub(crate) fn sdk_error_text(error: &SdkError) -> UiText {
  UiText::new(match error {
    SdkError::ProfileNotFound => "login-profile-missing",
    SdkError::Storage(_) => "login-storage-unavailable",
    _ => "login-request-failed",
  })
}

fn invalid_server_text(provider: MediaServerProvider) -> UiText {
  UiText::new("login-invalid-server").arg(
    "provider",
    match provider {
      MediaServerProvider::Jellyfin => "Jellyfin",
      MediaServerProvider::Emby => "Emby",
    },
  )
}

/// Login surface slice: the credential form flow plus the live SDK Quick
/// Connect session and its event generation.
pub struct Surface {
  pub flow: LoginState,
  pub password_task: Option<iced::task::Handle>,
  /// Password and restore completions retain their request identity even after
  /// their task has queued a message and can no longer be cancelled.
  pub request_seq: u64,
  /// Activation cannot be replaced once its committed SDK task is admitted.
  pub activation_pending: bool,
  pub quick_connect_session: Option<Arc<QuickConnectSession>>,
  /// Monotonic session counter; events carry the sequence they belong to so
  /// a late terminal outcome can never settle a newer session.
  pub qc_seq: u64,
}

/// Login form used while another media-server session remains active.
///
/// A successful request yields a validated SDK candidate; adopting it remains
/// the account coordinator's responsibility. Cancellation drops in-flight
/// futures and cancels the SDK Quick Connect session; late events are fenced
/// by the surface instance and per-method request sequences.
pub struct CandidateSurface {
  pub flow: LoginState,
  pub password_busy: bool,
  instance: u64,
  quick_connect_session: Option<Arc<QuickConnectSession>>,
  qc_seq: u64,
  password_task: Option<iced::task::Handle>,
  password_seq: u64,
}

impl CandidateSurface {
  pub fn new(settings: &Settings, instance: u64) -> Self {
    let mut flow = LoginState::from_settings(settings);
    flow.profiles_loading = false;
    flow.auto_login_attempted = true;
    Self {
      flow,
      password_busy: false,
      instance,
      quick_connect_session: None,
      qc_seq: 0,
      password_task: None,
      password_seq: 0,
    }
  }

  pub fn busy(&self) -> bool {
    self.password_busy
      || self.quick_connect_session.is_some()
      || matches!(
        self.flow.quick_connect,
        QuickConnectState::Requesting
          | QuickConnectState::Waiting(_)
          | QuickConnectState::Approving
      )
  }

  pub fn cancel(&mut self) {
    self.qc_seq = self.qc_seq.wrapping_add(1);
    self.password_seq = self.password_seq.wrapping_add(1);
    if let Some(session) = self.quick_connect_session.take() {
      session.cancel();
    }
    if let Some(handle) = self.password_task.take() {
      handle.abort();
    }
    self.password_busy = false;
    self.flow.password.clear();
    self.flow.reset_quick_connect();
  }
}

#[derive(Clone)]
pub enum CandidateMessage {
  ProviderSelected(MediaServerProvider),
  MethodSelected(LoginMethod),
  ServerUrlChanged(String),
  UsernameChanged(String),
  PasswordChanged(String),
  RememberToggled,
  QuickConnectSubmitted,
  QuickConnectCancelled,
  PasswordSubmitted,
  QuickConnectEvent {
    instance: u64,
    session: u64,
    event: QuickConnectEvent,
  },
  PasswordFinished {
    instance: u64,
    request: u64,
    result: Result<ProtectedCandidate, SdkError>,
    submission: PasswordSubmission,
  },
}

pub struct CandidateCompletion {
  pub candidate: ProfileCandidate,
  pub submission: Option<PasswordSubmission>,
}

pub struct CandidateUpdate {
  pub task: Task<CandidateMessage>,
  pub completion: Option<CandidateCompletion>,
}

impl CandidateUpdate {
  fn none() -> Self {
    Self {
      task: Task::none(),
      completion: None,
    }
  }
}

/// Forwards SDK Quick Connect callbacks into the UI event stream.
struct UiQuickConnectListener {
  sender: tokio::sync::mpsc::UnboundedSender<QuickConnectEvent>,
}

impl QuickConnectListener for UiQuickConnectListener {
  fn on_code(&self, code: String) {
    let _ = self.sender.send(QuickConnectEvent::Code(code));
  }

  fn on_approving(&self) {
    let _ = self.sender.send(QuickConnectEvent::Approving);
  }

  fn on_completed(&self, outcome: QuickConnectOutcome) {
    let _ = self
      .sender
      .send(QuickConnectEvent::Completed(ProtectedOutcome::new(outcome)));
  }
}

/// Starts an SDK Quick Connect session and returns its handle plus the task
/// draining listener events into `map`ped messages. The drain ends when the
/// SDK drops the listener after the terminal outcome.
fn start_sdk_quick_connect(
  sdk: &Sdk,
  provider: MediaServerProvider,
  server_url: String,
  map: impl Fn(QuickConnectEvent) -> CandidateMessage + Send + 'static,
) -> Result<(Arc<QuickConnectSession>, Task<CandidateMessage>), SdkError> {
  let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
  let listener: Arc<dyn QuickConnectListener> = Arc::new(UiQuickConnectListener { sender });
  let session = sdk.start_quick_connect(provider, server_url, listener)?;
  let stream = iced::stream::channel(8, async move |mut output| {
    while let Some(event) = receiver.recv().await {
      if output.send(map(event)).await.is_err() {
        break;
      }
    }
  });
  Ok((session, Task::run(stream, std::convert::identity)))
}

/// Reduces one isolated add-account authentication event.
///
/// The returned completion owns the validated candidate but does not replace
/// the live [`Kernel`] client. Callers may discard it safely on cancellation.
pub fn update_candidate(
  surface: &mut CandidateSurface,
  sdk: &Arc<Sdk>,
  message: CandidateMessage,
) -> CandidateUpdate {
  match message {
    CandidateMessage::ProviderSelected(provider) => {
      if !surface.busy() {
        surface.flow.select_provider(provider);
        surface.flow.error = None;
      }
      CandidateUpdate::none()
    }
    CandidateMessage::MethodSelected(method) => {
      if !surface.busy() && surface.flow.provider == MediaServerProvider::Jellyfin {
        surface.flow.method = method;
        surface.flow.error = None;
      }
      CandidateUpdate::none()
    }
    CandidateMessage::ServerUrlChanged(value) => {
      // Keep the exact address fixed while a Quick Connect code is live.
      if !surface.busy() {
        surface.flow.server_url = value;
        surface.flow.error = None;
      }
      CandidateUpdate::none()
    }
    CandidateMessage::UsernameChanged(value) => {
      if !surface.busy() {
        surface.flow.username = value;
        surface.flow.error = None;
      }
      CandidateUpdate::none()
    }
    CandidateMessage::PasswordChanged(value) => {
      if !surface.busy() {
        surface.flow.password = Zeroizing::new(value);
        surface.flow.error = None;
      }
      CandidateUpdate::none()
    }
    CandidateMessage::RememberToggled => {
      if !surface.busy() {
        surface.flow.remember = !surface.flow.remember;
      }
      CandidateUpdate::none()
    }
    CandidateMessage::QuickConnectSubmitted => start_candidate_quick_connect(surface, sdk),
    CandidateMessage::QuickConnectCancelled => {
      surface.cancel();
      surface.flow.error = None;
      CandidateUpdate::none()
    }
    CandidateMessage::PasswordSubmitted => start_candidate_password_login(surface, sdk),
    CandidateMessage::QuickConnectEvent {
      instance,
      session,
      event,
    } => {
      if instance != surface.instance || session != surface.qc_seq {
        return CandidateUpdate::none();
      }
      handle_candidate_qc_event(surface, event)
    }
    CandidateMessage::PasswordFinished {
      instance,
      request,
      result,
      submission,
    } => {
      if instance != surface.instance
        || request != surface.password_seq
        || surface.password_task.take().is_none()
      {
        return CandidateUpdate::none();
      }
      surface.password_busy = false;
      finish_candidate_authentication(surface, result, Some(submission))
    }
  }
}

fn start_candidate_quick_connect(
  surface: &mut CandidateSurface,
  sdk: &Arc<Sdk>,
) -> CandidateUpdate {
  if surface.busy() {
    return CandidateUpdate::none();
  }
  if surface.flow.provider != MediaServerProvider::Jellyfin {
    surface.flow.method = LoginMethod::Password;
    return CandidateUpdate::none();
  }
  let server_url = match validate_server_url(&surface.flow.server_url, surface.flow.provider) {
    Ok(server_url) => server_url,
    Err(_) => {
      surface.flow.error = Some(invalid_server_text(surface.flow.provider));
      return CandidateUpdate::none();
    }
  };
  surface.flow.server_url = server_url.clone();
  if let Some(session) = surface.quick_connect_session.take() {
    session.cancel();
  }
  surface.qc_seq = surface.qc_seq.wrapping_add(1);
  let qc_seq = surface.qc_seq;
  let instance = surface.instance;
  match start_sdk_quick_connect(sdk, surface.flow.provider, server_url, move |event| {
    CandidateMessage::QuickConnectEvent {
      instance,
      session: qc_seq,
      event,
    }
  }) {
    Ok((session, task)) => {
      surface.quick_connect_session = Some(session);
      surface.flow.quick_connect = QuickConnectState::Requesting;
      surface.flow.error = None;
      CandidateUpdate {
        task,
        completion: None,
      }
    }
    Err(error) => {
      surface.flow.error = Some(sdk_error_text(&error));
      CandidateUpdate::none()
    }
  }
}

fn start_candidate_password_login(
  surface: &mut CandidateSurface,
  sdk: &Arc<Sdk>,
) -> CandidateUpdate {
  if surface.busy() {
    return CandidateUpdate::none();
  }
  let server_url = match validate_server_url(&surface.flow.server_url, surface.flow.provider) {
    Ok(server_url) => server_url,
    Err(_) => {
      surface.flow.error = Some(invalid_server_text(surface.flow.provider));
      return CandidateUpdate::none();
    }
  };
  surface.flow.server_url = server_url.clone();
  let username = surface.flow.username.trim().to_owned();
  if username.is_empty() {
    surface.flow.error = Some(UiText::new("login-username-required"));
    return CandidateUpdate::none();
  }

  let instance = surface.instance;
  surface.password_seq = surface.password_seq.wrapping_add(1);
  let request = surface.password_seq;
  surface.password_busy = true;
  surface.flow.error = None;
  let submission = candidate_password_submission(surface, server_url.clone(), username.clone());
  let password = std::mem::take(&mut *surface.flow.password);
  let sdk = Arc::clone(sdk);
  let provider = surface.flow.provider;
  let task = Task::perform(
    async move {
      sdk
        .password_login(provider, server_url, username, password)
        .await
    },
    move |result| CandidateMessage::PasswordFinished {
      instance,
      request,
      result: result.map(ProtectedCandidate::new),
      submission,
    },
  );
  let (task, handle) = task.abortable();
  surface.password_task = Some(handle);
  CandidateUpdate {
    task,
    completion: None,
  }
}

fn candidate_password_submission(
  surface: &CandidateSurface,
  server_url: String,
  username: String,
) -> PasswordSubmission {
  PasswordSubmission {
    remember: surface.flow.remember,
    prefill: LoginPrefill::new(server_url, username),
    provider: surface.flow.provider,
  }
}

fn handle_candidate_qc_event(
  surface: &mut CandidateSurface,
  event: QuickConnectEvent,
) -> CandidateUpdate {
  match event {
    QuickConnectEvent::Code(code) => {
      surface.flow.quick_connect = QuickConnectState::Waiting(code);
      CandidateUpdate::none()
    }
    QuickConnectEvent::Approving => {
      surface.flow.quick_connect = QuickConnectState::Approving;
      CandidateUpdate::none()
    }
    QuickConnectEvent::Completed(outcome) => {
      surface.qc_seq = surface.qc_seq.wrapping_add(1);
      surface.quick_connect_session = None;
      match outcome.take() {
        Some(QuickConnectOutcome::Success(candidate)) => {
          finish_candidate_authentication(surface, Ok(ProtectedCandidate::new(*candidate)), None)
        }
        Some(QuickConnectOutcome::Failed(error)) => {
          finish_candidate_authentication(surface, Err(error), None)
        }
        Some(QuickConnectOutcome::Cancelled) | None => {
          surface.flow.reset_quick_connect();
          CandidateUpdate::none()
        }
      }
    }
  }
}

fn finish_candidate_authentication(
  surface: &mut CandidateSurface,
  result: Result<ProtectedCandidate, SdkError>,
  submission: Option<PasswordSubmission>,
) -> CandidateUpdate {
  match result.and_then(|candidate| candidate.take().ok_or(SdkError::Cancelled)) {
    Ok(candidate) => {
      surface.flow.password.clear();
      surface.flow.reset_quick_connect();
      surface.flow.error = None;
      CandidateUpdate {
        task: Task::none(),
        completion: Some(CandidateCompletion {
          candidate,
          submission,
        }),
      }
    }
    Err(error) => {
      surface.flow.error = Some(sdk_error_text(&error));
      surface.flow.quick_connect = QuickConnectState::Failed;
      CandidateUpdate::none()
    }
  }
}

/// `can_start_login` is the playback surface's readiness fact
/// (`playback_view.can_start_login`), hoisted by the top-level router so this
/// module never reads playback state.
pub fn update(
  surface: &mut Surface,
  kernel: &mut Kernel,
  can_start_login: bool,
  message: LoginMessage,
) -> Task<Message> {
  if !can_start_login
    && matches!(
      &message,
      LoginMessage::QuickConnectSubmitted
        | LoginMessage::PasswordSubmitted
        | LoginMessage::RestoreProfile(_)
    )
  {
    kernel.diagnostics.record(
      DiagnosticLevel::Error,
      DiagnosticCategory::Auth,
      "Finishing external playback shutdown. Try again in a moment.",
    );
  }
  update_login(surface, kernel, can_start_login, message).map(Message::Login)
}

fn update_login(
  surface: &mut Surface,
  kernel: &mut Kernel,
  can_login: bool,
  message: LoginMessage,
) -> Task<LoginMessage> {
  match message {
    LoginMessage::ProviderSelected(provider) => {
      interrupt_quick_connect(surface, kernel);
      surface.flow.select_provider(provider);
      surface.flow.error = None;
      Task::none()
    }
    LoginMessage::MethodSelected(method) => {
      if surface.flow.provider == MediaServerProvider::Jellyfin {
        if method == LoginMethod::Password {
          interrupt_quick_connect(surface, kernel);
        }
        surface.flow.method = method;
        surface.flow.error = None;
      }
      Task::none()
    }
    LoginMessage::ServerUrlChanged(value) => {
      surface.flow.server_url = value;
      surface.flow.error = None;
      Task::none()
    }
    LoginMessage::UsernameChanged(value) => {
      surface.flow.username = value;
      surface.flow.error = None;
      Task::none()
    }
    LoginMessage::PasswordChanged(value) => {
      surface.flow.password = Zeroizing::new(value);
      surface.flow.error = None;
      Task::none()
    }
    LoginMessage::RememberToggled => {
      surface.flow.remember = !surface.flow.remember;
      Task::none()
    }
    LoginMessage::QuickConnectSubmitted => {
      if playback_allows_login(surface, can_login) {
        start_quick_connect(surface, kernel)
      } else {
        Task::none()
      }
    }
    LoginMessage::QuickConnectCancelled => {
      interrupt_quick_connect(surface, kernel);
      surface.flow.error = None;
      Task::none()
    }
    LoginMessage::PasswordSubmitted => {
      if playback_allows_login(surface, can_login) {
        start_password_login(surface, kernel)
      } else {
        Task::none()
      }
    }
    LoginMessage::ProfilesLoaded { revision, result } => {
      if revision != surface.flow.profiles_revision {
        return Task::none();
      }
      surface.flow.profiles_loading = false;
      match result {
        Ok(snapshot) => {
          let selected = snapshot.last_successfully_activated().cloned();
          surface.flow.profiles = snapshot.into_profiles();
          if should_auto_login(&mut surface.flow, kernel, selected.is_some()) {
            if let Some(selected) = selected {
              return start_restore(surface, kernel, selected);
            }
          }
        }
        Err(error) => {
          should_auto_login(&mut surface.flow, kernel, false);
          kernel.diagnostics.record(
            DiagnosticLevel::Error,
            DiagnosticCategory::Auth,
            error.to_string(),
          );
          surface.flow.error = Some(sdk_error_text(&error));
        }
      }
      Task::none()
    }
    LoginMessage::QuickConnectEvent { session, event } => {
      if session != surface.qc_seq {
        return Task::none();
      }
      handle_qc_event(surface, kernel, event)
    }
    LoginMessage::PasswordFinished {
      request,
      result,
      submission,
    } => {
      if request != surface.request_seq || surface.password_task.take().is_none() {
        return Task::none();
      }
      match result {
        Ok(candidate) => {
          persist_password_submission(kernel, submission);
          begin_activation(surface, kernel, candidate)
        }
        Err(error) => {
          fail_password_login(surface, kernel, &error);
          Task::none()
        }
      }
    }
    LoginMessage::RestoreProfile(key) => {
      if playback_allows_login(surface, can_login) {
        start_restore(surface, kernel, key)
      } else {
        Task::none()
      }
    }
    LoginMessage::RestoreFinished {
      request,
      key,
      result,
    } => {
      // Only the tracked restore may settle; a stale completion for another
      // key must not clear the in-flight busy marker.
      if request != surface.request_seq || surface.flow.busy_profile.as_ref() != Some(&key) {
        return Task::none();
      }
      surface.request_seq = surface.request_seq.wrapping_add(1);
      match result {
        Ok(candidate) => begin_activation(surface, kernel, candidate),
        Err(error) => {
          surface.flow.busy_profile = None;
          fail_restore(surface, kernel, &error);
          Task::none()
        }
      }
    }
    LoginMessage::ActivationFinished { result } => finish_activation(surface, kernel, result),
  }
}

fn should_auto_login(flow: &mut LoginState, kernel: &Kernel, has_profiles: bool) -> bool {
  if flow.auto_login_attempted {
    return false;
  }
  flow.auto_login_attempted = true;
  kernel.connection == ConnectionPhase::SignedOut
    && has_profiles
    && kernel.settings.snapshot().auto_login()
}

fn playback_allows_login(surface: &mut Surface, can_login: bool) -> bool {
  if can_login {
    true
  } else {
    surface.flow.error = Some(UiText::new("login-playback-cleanup"));
    false
  }
}

pub fn load_saved_profiles(flow: &LoginState, kernel: &Kernel) -> Task<LoginMessage> {
  let sdk = Arc::clone(&kernel.sdk);
  let revision = flow.profiles_revision;
  Task::perform(async move { sdk.saved_profiles().await }, move |result| {
    LoginMessage::ProfilesLoaded { revision, result }
  })
}

/// Admission shared by form controls and the reducer. Authentication keeps its
/// request identity until settlement; another saved profile must wait for it.
pub fn can_start_authentication(surface: &Surface, kernel: &Kernel) -> bool {
  can_start_login(kernel.connection)
    && !surface.activation_pending
    && surface.password_task.is_none()
    && surface.flow.busy_profile.is_none()
    && surface.quick_connect_session.is_none()
    && !kernel.sdk.content_mutations_blocked()
    && kernel.sdk.active_profile().is_none()
}

fn start_quick_connect(surface: &mut Surface, kernel: &mut Kernel) -> Task<LoginMessage> {
  if !can_start_authentication(surface, kernel) {
    return Task::none();
  }
  if surface.flow.provider != MediaServerProvider::Jellyfin {
    surface.flow.method = LoginMethod::Password;
    return Task::none();
  }
  let server_url = match validate_server_url(&surface.flow.server_url, surface.flow.provider) {
    Ok(server_url) => server_url,
    Err(error) => {
      kernel
        .diagnostics
        .record(DiagnosticLevel::Error, DiagnosticCategory::Auth, &error);
      surface.flow.error = Some(invalid_server_text(surface.flow.provider));
      return Task::none();
    }
  };
  surface.flow.server_url = server_url.clone();

  if let Some(session) = surface.quick_connect_session.take() {
    session.cancel();
  }
  surface.qc_seq = surface.qc_seq.wrapping_add(1);
  let qc_seq = surface.qc_seq;
  match start_sdk_quick_connect(
    &kernel.sdk,
    surface.flow.provider,
    server_url,
    move |event| CandidateMessage::QuickConnectEvent {
      instance: 0,
      session: qc_seq,
      event,
    },
  ) {
    Ok((session, task)) => {
      surface.quick_connect_session = Some(session);
      kernel.connection = ConnectionPhase::Connecting;
      surface.flow.quick_connect = QuickConnectState::Requesting;
      surface.flow.error = None;
      task.map(|message| match message {
        CandidateMessage::QuickConnectEvent { session, event, .. } => {
          LoginMessage::QuickConnectEvent { session, event }
        }
        _ => unreachable!("quick connect drain only emits QuickConnectEvent"),
      })
    }
    Err(error) => {
      kernel.diagnostics.record(
        DiagnosticLevel::Error,
        DiagnosticCategory::Auth,
        "Could not start or activate this sign-in. Try again.",
      );
      surface.flow.error = Some(sdk_error_text(&error));
      Task::none()
    }
  }
}

fn start_password_login(surface: &mut Surface, kernel: &mut Kernel) -> Task<LoginMessage> {
  if !can_start_authentication(surface, kernel) {
    return Task::none();
  }
  let server_url = match validate_server_url(&surface.flow.server_url, surface.flow.provider) {
    Ok(server_url) => server_url,
    Err(error) => {
      kernel
        .diagnostics
        .record(DiagnosticLevel::Error, DiagnosticCategory::Auth, &error);
      surface.flow.error = Some(invalid_server_text(surface.flow.provider));
      return Task::none();
    }
  };
  surface.flow.server_url = server_url.clone();
  let username = surface.flow.username.trim().to_owned();
  if username.is_empty() {
    kernel.diagnostics.record(
      DiagnosticLevel::Error,
      DiagnosticCategory::Auth,
      "Enter your username before signing in.",
    );
    surface.flow.error = Some(UiText::new("login-username-required"));
    return Task::none();
  }

  interrupt_quick_connect(surface, kernel);
  invalidate_pending_authentication(surface);
  let request = surface.request_seq;
  kernel.connection = ConnectionPhase::Connecting;
  surface.flow.error = None;
  let submission = password_submission(surface, server_url.clone(), username.clone());
  let password = std::mem::take(&mut *surface.flow.password);
  let sdk = Arc::clone(&kernel.sdk);
  let provider = surface.flow.provider;
  let task = Task::perform(
    async move {
      sdk
        .password_login(provider, server_url, username, password)
        .await
    },
    move |result| LoginMessage::PasswordFinished {
      request,
      result: result.map(ProtectedCandidate::new),
      submission,
    },
  );
  let (task, handle) = task.abortable();
  surface.password_task = Some(handle);
  task
}

fn password_submission(
  surface: &Surface,
  server_url: String,
  username: String,
) -> PasswordSubmission {
  PasswordSubmission {
    remember: surface.flow.remember,
    prefill: LoginPrefill::new(server_url, username),
    provider: surface.flow.provider,
  }
}

fn handle_qc_event(
  surface: &mut Surface,
  kernel: &mut Kernel,
  event: QuickConnectEvent,
) -> Task<LoginMessage> {
  match event {
    QuickConnectEvent::Code(code) => {
      surface.flow.quick_connect = QuickConnectState::Waiting(code);
      Task::none()
    }
    QuickConnectEvent::Approving => {
      surface.flow.quick_connect = QuickConnectState::Approving;
      Task::none()
    }
    QuickConnectEvent::Completed(outcome) => {
      surface.qc_seq = surface.qc_seq.wrapping_add(1);
      surface.quick_connect_session = None;
      match outcome.take() {
        Some(QuickConnectOutcome::Success(candidate)) => {
          begin_activation(surface, kernel, ProtectedCandidate::new(*candidate))
        }
        Some(QuickConnectOutcome::Failed(error)) => {
          kernel.connection = ConnectionPhase::Failed;
          kernel.diagnostics.record(
            DiagnosticLevel::Error,
            DiagnosticCategory::Auth,
            "Quick Connect failed. Try signing in again.",
          );
          surface.flow.error = Some(sdk_error_text(&error));
          surface.flow.quick_connect = QuickConnectState::Failed;
          Task::none()
        }
        Some(QuickConnectOutcome::Cancelled) | None => {
          surface.flow.reset_quick_connect();
          if kernel.connection == ConnectionPhase::Connecting {
            kernel.connection = ConnectionPhase::SignedOut;
          }
          Task::none()
        }
      }
    }
  }
}

/// Hands a validated candidate to the SDK for the single committed adoption.
///
/// The SDK owns teardown ordering, the client swap, session persistence, and
/// startup-restore recording; this surface only projects the outcome.
fn begin_activation(
  surface: &mut Surface,
  kernel: &mut Kernel,
  candidate: ProtectedCandidate,
) -> Task<LoginMessage> {
  if surface.activation_pending {
    return Task::none();
  }
  let Some(candidate) = candidate.take() else {
    return Task::none();
  };
  surface.activation_pending = true;
  kernel.connection = ConnectionPhase::Connecting;
  surface.flow.password.clear();
  surface.flow.reset_quick_connect();
  surface.flow.error = None;
  let sdk = Arc::clone(&kernel.sdk);
  Task::perform(
    async move { sdk.activate_candidate(candidate, true).await },
    move |result| LoginMessage::ActivationFinished { result },
  )
}

fn finish_activation(
  surface: &mut Surface,
  kernel: &mut Kernel,
  result: Result<jellypilot_sdk::ActivationOutcome, SdkError>,
) -> Task<LoginMessage> {
  if !std::mem::take(&mut surface.activation_pending) {
    return Task::none();
  }
  match result {
    Ok(outcome) => {
      accounts::sync_activated(kernel, &outcome.profile);
      surface.flow.busy_profile = None;
      if let Some(warning) = outcome.persistence_warning {
        kernel.diagnostics.record(
          DiagnosticLevel::Error,
          DiagnosticCategory::Auth,
          format!("Connected, but the login could not be persisted: {warning}."),
        );
        kernel.notice = Some(UiText::new("account-session-save-failed"));
      }
      // The SDK persisted the session itself; refresh the saved-profile list
      // so the new/updated entry appears without a restart.
      surface.flow.profiles_revision = surface.flow.profiles_revision.wrapping_add(1);
      surface.flow.profiles_loading = true;
      load_saved_profiles(&surface.flow, kernel)
    }
    Err(SdkError::HandoffAborted) => {
      // Reversible teardown was abandoned; no profile was adopted.
      surface.flow.busy_profile = None;
      if kernel.client.is_none() {
        kernel.connection = ConnectionPhase::SignedOut;
      }
      Task::none()
    }
    Err(error) => {
      surface.flow.busy_profile = None;
      kernel.connection = ConnectionPhase::Failed;
      kernel.diagnostics.record(
        DiagnosticLevel::Error,
        DiagnosticCategory::Auth,
        "Could not start or activate this sign-in. Try again.",
      );
      surface.flow.error = Some(sdk_error_text(&error));
      Task::none()
    }
  }
}

pub(crate) fn persist_password_submission(kernel: &mut Kernel, submission: PasswordSubmission) {
  let settings_result = if submission.remember {
    kernel.settings.set_login_prefill(
      submission.prefill,
      provider_key(submission.provider).to_owned(),
    )
  } else {
    kernel.settings.clear_login_prefill()
  };
  if let Err(error) = settings_result {
    kernel.diagnostics.record(
      DiagnosticLevel::Error,
      DiagnosticCategory::Auth,
      format!("Could not update remembered sign-in: {error}"),
    );
    kernel.notice = Some(UiText::new("login-prefill-save-failed"));
  }
}

fn start_restore(
  surface: &mut Surface,
  kernel: &mut Kernel,
  key: SavedProfileKey,
) -> Task<LoginMessage> {
  if !can_start_authentication(surface, kernel) {
    return Task::none();
  }
  interrupt_quick_connect(surface, kernel);
  invalidate_pending_authentication(surface);
  let request = surface.request_seq;
  kernel.connection = ConnectionPhase::Connecting;
  surface.flow.busy_profile = Some(key.clone());
  surface.flow.error = None;
  let sdk = Arc::clone(&kernel.sdk);
  let request_key = key.as_str().to_owned();
  Task::perform(
    async move { sdk.restore_saved_profile(request_key).await },
    move |result| LoginMessage::RestoreFinished {
      request,
      key,
      result: result.map(ProtectedCandidate::new),
    },
  )
}

fn invalidate_pending_authentication(surface: &mut Surface) {
  surface.request_seq = surface.request_seq.wrapping_add(1);
  if let Some(handle) = surface.password_task.take() {
    handle.abort();
  }
  surface.flow.busy_profile = None;
}

fn interrupt_quick_connect(surface: &mut Surface, kernel: &mut Kernel) {
  surface.qc_seq = surface.qc_seq.wrapping_add(1);
  if surface.quick_connect_session.is_some()
    || !matches!(surface.flow.quick_connect, QuickConnectState::Idle)
  {
    if let Some(session) = surface.quick_connect_session.take() {
      session.cancel();
    }
    if kernel.connection == ConnectionPhase::Connecting {
      kernel.connection = ConnectionPhase::SignedOut;
    }
    surface.flow.reset_quick_connect();
  }
}

fn fail_password_login(surface: &mut Surface, kernel: &mut Kernel, _error: &SdkError) {
  kernel.connection = ConnectionPhase::Failed;
  kernel.diagnostics.record(
    DiagnosticLevel::Error,
    DiagnosticCategory::Auth,
    "Sign-in failed. Check your server, username, and password, then try again.",
  );
  surface.flow.error = Some(UiText::new("login-password-failed"));
}

fn fail_restore(surface: &mut Surface, kernel: &mut Kernel, _error: &SdkError) {
  kernel.connection = ConnectionPhase::Failed;
  kernel.diagnostics.record(
    DiagnosticLevel::Error,
    DiagnosticCategory::Auth,
    "Could not restore this saved sign-in. Sign in again to refresh it.",
  );
  surface.flow.error = Some(UiText::new("login-restore-failed"));
}

#[cfg(test)]
mod tests {
  use std::fs;
  use std::path::PathBuf;
  use std::sync::atomic::{AtomicU64, Ordering};
  use std::time::Duration;

  use iced::futures::StreamExt;
  use jellypilot_auth::SensitiveSavedSession;
  use jellypilot_core::config::SettingsStore;
  use jellypilot_media_server::SavedSession;

  use super::*;
  use crate::app::test_support::{test_saved_session, BrowseFixture, FixtureReply};

  struct TestSettingsFile(PathBuf);
  impl Drop for TestSettingsFile {
    fn drop(&mut self) {
      let _ = fs::remove_file(&self.0);
    }
  }

  fn fixture() -> (Surface, Kernel, TestSettingsFile) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("jp-login-{}-{n}.json", std::process::id()));
    let _ = fs::remove_file(&p);
    let settings = SettingsStore::for_test(p.clone());
    let mut s = crate::app::update::tests::test_state();
    s.login.flow = LoginState::from_settings(settings.snapshot());
    s.kernel.settings = settings;
    (s.login, s.kernel, TestSettingsFile(p))
  }

  fn sess(name: &str) -> SavedSession {
    let url = format!("https://{name}.example.test");
    test_saved_session(&url, &format!("{name}-user-id"), name)
  }
  fn pkey(name: &str) -> SavedProfileKey {
    let s = sess(name);
    SavedProfileKey::for_identity(s.provider, &s.server_url, &s.user_id)
  }
  fn fill_pw(flow: &mut LoginState) {
    flow.server_url = "https://media.example.test".into();
    flow.username = "ada".into();
    flow.password = Zeroizing::new("secret".into());
  }

  async fn login_output(task: Task<LoginMessage>) -> LoginMessage {
    let mut st = iced_runtime::task::into_stream(task).expect("login task");
    let work = async {
      while let Some(a) = st.next().await {
        if let iced_runtime::Action::Output(m) = a {
          return m;
        }
      }
      panic!("login task finished without output");
    };
    tokio::time::timeout(Duration::from_secs(5), work)
      .await
      .unwrap()
  }

  #[tokio::test]
  async fn running_sdk_restore_rejects_competing_profile_and_can_still_activate() {
    let (mut fx, (mut s, mut k, _f)) = (BrowseFixture::new(), fixture());
    let mut ses = sess("first");
    ses.server_url = fx.server_url().into();
    ses.user_id = "00000000000000000000000000000001".into();
    let saved = SensitiveSavedSession::from_saved_session(ses);
    let (key1, _) = k.auth_store.save_session(saved).await.unwrap();
    let msg = LoginMessage::RestoreProfile(key1.clone());
    let task = update_login(&mut s, &mut k, true, msg);
    let req_seq = s.request_seq;
    let mut st = iced_runtime::task::into_stream(task).unwrap();
    let held = tokio::select! {
      _ = st.next() => panic!("restore settled before server reply"),
      req = fx.receive_request() => req,
    };
    assert!(held.target().starts_with("/Users/Me"));

    let m2 = LoginMessage::RestoreProfile(pkey("second"));
    drop(update_login(&mut s, &mut k, true, m2));
    assert!(s.request_seq == req_seq && s.flow.busy_profile.as_ref() == Some(&key1));
    assert!(!can_start_authentication(&s, &k));

    let me = r#"{"Id":"00000000000000000000000000000001","Name":"Ada"}"#;
    held.reply(FixtureReply::Json(me.into()));
    let wait = async {
      loop {
        tokio::select! {
          a = st.next() => if let Some(iced_runtime::Action::Output(m)) = a { break m; },
          req = fx.receive_request() => req.reply(FixtureReply::Json(r#"{"ServerName":"Fix","Version":"10.10.0","Id":"s1"}"#.into())),
        }
      }
    };
    let comp = tokio::time::timeout(Duration::from_secs(5), wait)
      .await
      .unwrap();
    let act = update_login(&mut s, &mut k, true, comp);
    assert!(s.activation_pending);
    let done = login_output(act).await;
    drop(update_login(&mut s, &mut k, true, done));
    assert!(k.active_profile == Some(key1.clone()) && s.flow.error.is_none());
    assert_eq!(k.sdk.active_profile().unwrap().key, key1.as_str());
  }

  #[tokio::test]
  async fn sdk_sign_out_handoff_blocks_standalone_authentication_starts() {
    let (mut s, mut k, _f) = fixture();
    fill_pw(&mut s.flow);
    let ses = sess("active");
    let saved = SensitiveSavedSession::from_saved_session(ses.clone());
    let (key, _) = k.auth_store.save_session(saved).await.unwrap();
    k.sdk.adopt_test_session(ses);
    let sdk = Arc::clone(&k.sdk);
    let sign_out = tokio::spawn(async move { sdk.sign_out(key.as_str().into(), false).await });
    let recv = async { k.sdk_handoff.receiver.lock().await.recv().await.unwrap() };
    let hook = tokio::time::timeout(Duration::from_secs(5), recv)
      .await
      .unwrap();
    assert!(k.sdk.content_mutations_blocked() && k.connection == ConnectionPhase::SignedOut);
    for m in [
      LoginMessage::PasswordSubmitted,
      LoginMessage::QuickConnectSubmitted,
      LoginMessage::RestoreProfile(pkey("other")),
    ] {
      drop(update_login(&mut s, &mut k, true, m));
      assert!(s.request_seq == 0 && s.flow.busy_profile.is_none());
      assert!(s.password_task.is_none() && s.quick_connect_session.is_none());
    }
    hook.resolve(true);
    let res = tokio::time::timeout(Duration::from_secs(5), sign_out).await;
    res.unwrap().unwrap().unwrap();
  }

  #[test]
  fn authentication_failures_keep_server_secrets_out_of_localized_ui_and_diagnostics() {
    use jellypilot_core::locale::UiLanguage::{English, SimplifiedChinese};
    for method in ["password", "restore", "quick-connect"] {
      let (mut s, mut k, _f) = fixture();
      let err = SdkError::Authentication("response echoed credential-sequence-9382".into());
      let msg = match method {
        "password" => {
          fill_pw(&mut s.flow);
          drop(update_login(
            &mut s,
            &mut k,
            true,
            LoginMessage::PasswordSubmitted,
          ));
          let prefill = LoginPrefill::new("https://media.example.test".into(), "ada".into());
          let submission = PasswordSubmission {
            remember: false,
            prefill,
            provider: MediaServerProvider::Jellyfin,
          };
          LoginMessage::PasswordFinished {
            request: s.request_seq,
            result: Err(err),
            submission,
          }
        }
        "restore" => {
          let key = pkey("restore-error");
          let start = LoginMessage::RestoreProfile(key.clone());
          drop(update_login(&mut s, &mut k, true, start));
          LoginMessage::RestoreFinished {
            request: s.request_seq,
            key,
            result: Err(err),
          }
        }
        _ => {
          k.connection = ConnectionPhase::Connecting;
          s.flow.quick_connect = QuickConnectState::Approving;
          let out = ProtectedOutcome::new(QuickConnectOutcome::Failed(err));
          let event = QuickConnectEvent::Completed(out);
          LoginMessage::QuickConnectEvent {
            session: s.qc_seq,
            event,
          }
        }
      };
      drop(update_login(&mut s, &mut k, true, msg));
      for lang in [English, SimplifiedChinese] {
        let txt = crate::i18n::Localizer::new(lang).message(s.flow.error.as_ref().unwrap());
        assert!(!txt.contains("credential-sequence-9382"));
      }
      assert!(k.diagnostics.rows().len() > 0);
      assert!(k
        .diagnostics
        .rows()
        .all(|r| !r.message.contains("credential-sequence-9382")));
    }
  }
}
