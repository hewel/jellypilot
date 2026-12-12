//! Top-level message router (ADR 0029): per-surface messages delegate to the
//! surface modules; navigation lives in the shell surface, and cross-surface
//! follow-ups (login connection transitions, settings playback snapshots,
//! window resize/close effects, tray window actions) are hoisted here.

use iced::Task;
use jellypilot_auth::login::ConnectionPhase;
use jellypilot_core::config::{AppMode, IntroMode, Settings, UiMode};
use jellypilot_core::diagnostics::{DiagnosticCategory, DiagnosticLevel};
use jellypilot_core::locale::LanguagePreference;
use jellypilot_mpv::playback_session::{PlaybackInput, PlaybackIntent};

use crate::i18n::{Localizer, UiText};
use crate::tray::TrayAction;

use super::accounts;
use super::avatars;
use super::browse;
use super::detail;
use super::home;
use super::login;
use super::message::{
  BrowseMessage, DetailMessage, HomeMessage, LoginMessage, Message, SettingsMessage, WindowMessage,
};
use super::playback;
use super::settings;
use super::shell;
use super::state::{Destination, NoticeLevel, State};

/// Settings fields whose mutation triggers cross-surface follow-ups (playback
/// reconfiguration, intro-mode input, remote refinalization). The top-level
/// router snapshots them around the settings surface update so it can hoist
/// those follow-up writes (ADR 0029).
struct SettingsPlaybackSnapshot {
  mpv_path: Option<String>,
  mpv_args: Vec<String>,
  subtitle_languages: Vec<String>,
  intro_mode: IntroMode,
  remember_season_volume: bool,
  prefer_original_audio: bool,
  auto_next_episode: bool,
  progress_sync_seconds: u64,
  playback_target_name: Option<String>,
}

impl SettingsPlaybackSnapshot {
  fn capture(settings: &Settings) -> Self {
    Self {
      mpv_path: settings.mpv_path().map(str::to_owned),
      mpv_args: settings.mpv_args().to_vec(),
      subtitle_languages: settings.subtitle_languages().to_vec(),
      intro_mode: settings.intro_mode(),
      remember_season_volume: settings.remember_season_volume(),
      prefer_original_audio: settings.prefer_original_audio(),
      auto_next_episode: settings.auto_next_episode(),
      progress_sync_seconds: settings.progress_sync_seconds(),
      playback_target_name: settings.playback_target_name().map(str::to_owned),
    }
  }
}

fn activate_connection(state: &mut State) -> Task<Message> {
  let control_only = state.app_mode() == AppMode::ControlOnly;
  state.shell.destination = if control_only {
    Destination::NowPlaying
  } else {
    Destination::Home
  };
  playback::initialize_playback(
    &mut state.playback,
    &mut state.kernel,
    state.shell.quit_requested,
  );
  let mut tasks = vec![playback::start_remote_session(
    &mut state.playback,
    &mut state.kernel,
  )];
  if let Some(full) = state.full.as_mut() {
    tasks.push(home::start_load(&mut full.home, &mut state.kernel));
    tasks.push(super::personal_lists::load_membership(
      &mut full.personal_lists,
      &mut state.kernel,
      &state.watchlist,
    ));
  }
  Task::batch(tasks)
}

fn update_account(state: &mut State, message: accounts::Message) -> Task<Message> {
  let was_modal = accounts::blocking_modal(&state.accounts);
  let closing = matches!(
    &message,
    accounts::Message::CancelConfirmation | accounts::Message::CloseAddAccount
  );
  match &message {
    accounts::Message::SwitchProfile(key) | accounts::Message::AskSignOut(key) => {
      if let Some(index) = state
        .login
        .flow
        .profiles
        .iter()
        .position(|profile| profile.key() == key)
      {
        let action = if matches!(&message, accounts::Message::SwitchProfile(_)) {
          "switch"
        } else {
          "signout"
        };
        state.shell.account_focus_return = shell::profile_action_id(index, action);
      }
    }
    accounts::Message::AddAccount => {
      state.shell.account_focus_return = shell::ACCOUNT_ADD_TRIGGER_ID.to_owned()
    }
    accounts::Message::Disconnect => {
      state.shell.account_focus_return = shell::ACCOUNT_DISCONNECT_TRIGGER_ID.to_owned()
    }
    _ => {}
  }
  let previous_error = accounts::view(state).error.cloned();
  let result = accounts::update(
    &mut state.accounts,
    &mut state.login.flow,
    &mut state.kernel,
    accounts::RuntimeFacts {
      quit_requested: state.shell.quit_requested,
      playback_active: state.playback.view.lifecycle.playback_active,
    },
    message,
  );
  if let Some(diagnostic) = state.accounts.diagnostic.take() {
    state
      .kernel
      .diagnostics
      .record(DiagnosticLevel::Error, DiagnosticCategory::Auth, diagnostic);
  }
  let mut tasks = vec![result.task.map(Message::Account)];
  match result.effect {
    Some(accounts::Effect::BeginHandoff { generation }) => {
      let start = playback::begin_account_handoff(
        &mut state.playback,
        &mut state.kernel,
        state.shell.quit_requested,
        generation,
      );
      tasks.push(start.task);
      if let Some(result) = start.playback_cleanup {
        tasks.push(Task::done(Message::Account(
          accounts::Message::PlaybackHandoffSettled { generation, result },
        )));
      }
    }
    Some(accounts::Effect::Activated) => {
      shell::reset_connected_content(state);
      tasks.push(activate_connection(state));
      tasks.push(login::load_saved_profiles(&state.login.flow, &state.kernel).map(Message::Login));
    }
    Some(accounts::Effect::Disconnected) => shell::reset_connected_content(state),
    Some(accounts::Effect::MembershipInvalidated) => {
      if let Some(full) = state.full.as_mut() {
        tasks.push(super::personal_lists::load_membership(
          &mut full.personal_lists,
          &mut state.kernel,
          &state.watchlist,
        ));
      }
    }
    None => {}
  }
  if let Some(error) = accounts::view(state)
    .error
    .cloned()
    .filter(|error| Some(error) != previous_error.as_ref())
  {
    tasks.push(state.kernel.show_toast(NoticeLevel::Error, error));
  }
  if playback::quit_may_exit(&state.playback, state.shell.quit_requested) {
    tasks.push(iced::exit());
  }
  let is_modal = accounts::blocking_modal(&state.accounts);
  if !was_modal && is_modal {
    tasks.push(iced::widget::operation::focus_next());
  } else if closing && was_modal && !is_modal {
    tasks.push(iced::widget::operation::focus(
      state.shell.account_focus_return.clone(),
    ));
  }
  tasks.push(avatars::refresh(
    &mut state.kernel,
    &state.login.flow.profiles,
  ));
  Task::batch(tasks)
}

fn select_ui_language(state: &mut State, preference: LanguagePreference) -> Task<Message> {
  if let Err(error) = state.kernel.settings.set_ui_language(preference) {
    state.kernel.diagnostics.record(
      DiagnosticLevel::Error,
      DiagnosticCategory::Config,
      error.to_string(),
    );
    return state
      .kernel
      .show_toast(NoticeLevel::Error, UiText::new("language-save-failed"));
  }
  // A repeated System choice still samples the current OS preferences. The
  // persisted-field change flag says nothing about the effective language.
  let locale = Localizer::resolve(preference);
  state.kernel.locale = locale;
  if let Some(tray) = &state.kernel.tray {
    tray.sync(&state.playback.view, state.shell.quit_requested, locale);
  }
  Task::none()
}

fn select_ui_mode(state: &mut State, mode: UiMode) -> Task<Message> {
  if state.shell.quit_requested
    || accounts::content_mutations_blocked(&state.kernel)
    || accounts::blocking_modal(&state.accounts)
  {
    return Task::none();
  }
  if mode == UiMode::Tv && super::pip::window_id(state).is_some() {
    return super::pip::return_for_tv(state, true);
  }
  if let Err(error) = state.kernel.settings.set_ui_mode(mode) {
    state.kernel.diagnostics.record(
      DiagnosticLevel::Error,
      DiagnosticCategory::Config,
      error.to_string(),
    );
    return state
      .kernel
      .show_toast(NoticeLevel::Error, UiText::new("presentation-save-failed"));
  }
  shell::apply_ui_mode(state, mode)
}

pub fn update(state: &mut State, message: Message) -> Task<Message> {
  let session = state.kernel.request_gate.current_session();
  let client = state.kernel.client.as_ref().map(std::sync::Arc::as_ptr);
  let was_fullscreen = state.shell.player_fullscreen;
  let task = route_message(state, message);
  if state.kernel.request_gate.current_session() != session
    || state.kernel.client.as_ref().map(std::sync::Arc::as_ptr) != client
  {
    super::item_actions::sync_scope(&mut state.kernel);
    state.kernel.undo.clear();
    state.playback.viewing_queue = Default::default();
    super::playback::tools::close(&mut state.playback);
    super::saved_browse::reset(state);
    state.tv = Default::default();
  }
  if was_fullscreen && !state.shell.player_fullscreen {
    playback::cancel_slider_drags(&mut state.playback);
  }
  shell::reconcile_refresh(state);
  super::saved_browse::reconcile(state);
  let collections_task = super::collections::reconcile(state);
  super::undo::reconcile(state);
  let list_playback_task = super::list_playback::sync(state);
  let pip_task = super::pip::reconcile(state);
  let fullscreen_task = shell::reconcile_player_fullscreen(state);
  super::playback::tools::reconcile(state);
  super::embedded_player::reconcile(state);
  let tv_return = shell::reconcile_tv_playback(state);
  let tv_task = super::tv::reconcile(state);
  if let Some(full) = state.full.as_mut() {
    state
      .image_diagnostics
      .record(full.home.artwork.take_summary());
    state
      .image_diagnostics
      .record(full.browse.artwork.take_summary());
    state
      .image_diagnostics
      .record(full.detail.artwork.take_summary());
    state
      .image_diagnostics
      .record(full.personal_lists.artwork.take_summary());
  }
  state
    .image_diagnostics
    .record(state.playback.artwork.take_summary());
  Task::batch([
    task,
    pip_task,
    collections_task,
    list_playback_task,
    fullscreen_task,
    tv_task,
    tv_return,
    state.image_diagnostics.schedule(),
  ])
}

pub(super) fn route_message(state: &mut State, message: Message) -> Task<Message> {
  #[cfg(target_os = "linux")]
  let (message, seek_scope) = match message {
    Message::SystemMedia(super::system_media::Message::SeekSettled { scope, message }) => {
      (Message::Playback(*message), Some(scope))
    }
    message => (message, None),
  };
  match message {
    #[cfg(target_os = "linux")]
    Message::GraphicsRecoveryOpenExternal => {
      if !crate::recovery::active() {
        return Task::none();
      }
      crate::recovery::request_external();
      Task::done(Message::Tray(TrayAction::Quit))
    }
    Message::Tv(message) => super::tv::update(state, message),
    Message::Pip(message) => super::pip::update(state, message),
    Message::NativeProbe(_) => Task::none(),
    Message::UiModeSelected(mode) => select_ui_mode(state, mode),
    Message::TvLaunch => {
      if state.shell.quit_requested
        || accounts::content_mutations_blocked(&state.kernel)
        || accounts::blocking_modal(&state.accounts)
      {
        return Task::done(Message::Window(WindowMessage::ShowRequested(None)));
      }
      if super::pip::window_id(state).is_some() {
        return super::pip::return_for_tv(state, false);
      }
      Task::batch([
        shell::apply_ui_mode(state, UiMode::Tv),
        Task::done(Message::Window(WindowMessage::ShowRequested(None))),
      ])
    }
    Message::EmbeddedPlayer(message) => super::embedded_player::update(state, message),
    Message::Collections(message) => super::collections::update(state, message),
    Message::UiLanguageSelected(preference) => select_ui_language(state, preference),
    Message::Account(message) => update_account(state, message),
    Message::Shell(super::message::ShellMessage::ExitPlayerFullscreen) => {
      shell::exit_player_fullscreen(state)
    }
    Message::Shell(message) => {
      if matches!(message, super::message::ShellMessage::RefreshCurrent) {
        super::collections::invalidate(state);
        super::list_playback::invalidate(state);
      }
      let previous_notice = state.kernel.notice.clone();
      let task = shell::update_shell(state, message);
      if let Some(notice) = state
        .kernel
        .notice
        .clone()
        .filter(|notice| Some(notice) != previous_notice.as_ref())
      {
        Task::batch([task, state.kernel.show_toast(NoticeLevel::Error, notice)])
      } else {
        task
      }
    }
    Message::ItemActions(message) => super::item_actions::update(state, message),
    Message::Undo(message) => super::undo::update(state, message),
    Message::ListPlayback(message) => super::list_playback::update(state, message),
    Message::SavedBrowse(message) => super::saved_browse::update(state, message),
    Message::PersonalLists(message) => {
      let Some(full) = state.full.as_mut() else {
        return Task::none();
      };
      super::personal_lists::update(
        &mut full.personal_lists,
        &mut state.kernel,
        &state.watchlist,
        message,
      )
    }
    // Theme re-resolves every frame from state, so recording the OS mode is
    // the whole update; the next frame picks up the new effective theme.
    Message::SystemThemeDiscovered(mode) | Message::SystemThemeChanged(mode) => {
      state.system_theme = mode;
      Task::none()
    }
    Message::Window(message) => {
      if let Some(task) = super::pip::window_event(state, message) {
        return task;
      }
      if let WindowMessage::Resized(id, _) = message {
        if state.shell.window_id != Some(id) && state.shell.pending_window_id != Some(id) {
          return Task::none();
        }
      }
      // A deferred play's show loses authority when a later close cancels it.
      let message = if matches!(message, WindowMessage::ShowForPlayback) {
        if !playback::play_pending(&state.playback) || state.shell.quit_requested {
          return Task::none();
        }
        if state.shell.pip.keeps_alive() {
          return super::pip::admit_playback(state);
        }
        WindowMessage::ShowRequested(None)
      } else {
        message
      };
      let skeletons_active = state.skeletons_active();
      let live_before = state.shell.window_id;
      let pending_before = state.shell.pending_window_id;
      let close_before = state.shell.pending_close;
      let visible_before = state.shell.images_visible;
      let pause_before_close = crate::embedded::enabled() && !state.shell.pip.keeps_alive();
      let window_task = shell::update(
        &mut state.shell,
        &mut state.kernel,
        skeletons_active,
        state.playback.view.now_playing.is_some(),
        pause_before_close,
        message,
      );
      let mut tasks = vec![window_task];
      let is_open = state.shell.window_id.is_some();
      let close_without_tray = state.kernel.tray.is_none()
        && state.shell.quit_requested
        && matches!(
          message,
          WindowMessage::CloseRequested(_) | WindowMessage::Closed(_)
        );
      let close_started = state
        .shell
        .pending_close
        .filter(|ticket| Some(*ticket) != close_before);
      let pause_failure = match &message {
        WindowMessage::BackgroundPauseSettled {
          id,
          generation,
          result: Err(error),
        } if close_before == Some((*id, *generation))
          || (!is_open
            && state.shell.pending_window_id.is_none()
            && state.shell.close_generation == *generation) =>
        {
          Some(*error)
        }
        _ => None,
      };
      let became_visible = state.shell.images_visible && !visible_before;
      if !state.shell.images_visible {
        playback::suspend_artwork(&mut state.playback);
        if let Some(full) = state.full.as_mut() {
          full.home.artwork.clear();
          full.browse.artwork.clear();
          full.detail.artwork.clear();
          full.personal_lists.artwork.clear();
        }
      } else if matches!(message, WindowMessage::ShowRequested(_)) || !visible_before {
        if became_visible {
          if let Some(full) = state.full.as_mut() {
            full.home.artwork.clear();
            full.browse.artwork.clear();
            full.detail.artwork.clear();
            full.personal_lists.artwork.clear();
          }
        }
        tasks.push(playback::resume_artwork(
          &mut state.playback,
          &mut state.kernel,
        ));
      }
      // ADR 0043: closing the last window pauses embedded playback at the
      // engine and holds it; admitting a window lifts the hold and replays
      // any deferred play command. Showing alone never resumes.
      let failed_open = match message {
        WindowMessage::OpenTimedOut(id) | WindowMessage::Closed(id) => Some(id),
        _ => None,
      };
      if let Some(id) = failed_open {
        // The timeout only fails the deferred play when its window never
        // arrived; a foreign admission or a user close already resolved it.
        // Runs before window_closed so the pending command is still there
        // to report.
        if pending_before == Some(id)
          && state.shell.window_id.is_none()
          && state.shell.pending_window_id.is_none()
          && playback::play_pending(&state.playback)
        {
          tasks.push(playback::open_failed(
            &mut state.playback,
            &mut state.kernel,
          ));
        }
      }
      // The close only counts when this message's id actually removed a
      // tracked window; a stale timeout for an already-retired id must not
      // cancel a newer deferred play.
      let removed = !is_open
        && match message {
          WindowMessage::CloseRequested(id)
          | WindowMessage::Closed(id)
          | WindowMessage::OpenTimedOut(id) => {
            live_before == Some(id)
              || (pending_before == Some(id) && state.shell.pending_window_id.is_none())
          }
          _ => false,
        };
      if !state.shell.pip.keeps_alive()
        && !close_without_tray
        && (close_started.is_some() || (removed && close_before.is_none()))
      {
        // Enqueue the pause now; only its acknowledgement runs asynchronously.
        let pause = playback::window_closed(
          &mut state.playback,
          &mut state.kernel,
          state.shell.quit_requested,
        );
        tasks.push(pause.task);
        tasks.push(if let Some((id, generation)) = close_started {
          pause.acknowledgement.map(move |result| {
            Message::Window(WindowMessage::BackgroundPauseSettled {
              id,
              generation,
              result,
            })
          })
        } else {
          // A compositor-destroyed window is already gone; report real errors
          // without trying to resurrect it.
          pause.acknowledgement.map(|result| {
            Message::Playback(super::message::PlaybackMessage::PresentationPaused(result))
          })
        });
      }
      if !close_without_tray && (close_started.is_some() || removed) {
        if let Some(full) = state.full.as_mut() {
          full.browse.sort_menu_open = false;
        }
        state.settings.view.shortcut_capture = None;
        accounts::dismiss_transient(&mut state.accounts);
        state.playback.audio_menu_open = false;
        state.playback.subtitle_menu_open = false;
        state.playback.queue_menu_open = false;
      }
      let admitted_show = match message {
        WindowMessage::ShowRequested(None) => is_open,
        WindowMessage::ShowRequested(Some(id)) => is_open && pending_before == Some(id),
        _ => false,
      };
      if is_open
        && !state.shell.quit_requested
        && !super::pip::transitioning(state)
        && (admitted_show || pause_failure.is_some())
      {
        if let Some(play) = playback::window_opened(
          &mut state.playback,
          &mut state.kernel,
          state.shell.quit_requested,
        ) {
          // Navigation mutates state before the admitted playback task runs.
          if !state.shell.pip.keeps_alive() && (crate::embedded::enabled() || state.tv_mode()) {
            tasks.push(shell::navigate(state, Destination::NowPlaying));
          }
          tasks.push(play);
        }
      }
      // Retry an unready Video Home only after deferred playback navigation
      // resolves the final destination, so a playback-driven Show never starts
      // a Home load that is immediately invalidated.
      if became_visible && state.images_active() && state.shell.destination == Destination::Home {
        if let Some(full) = state.full.as_mut() {
          if !full.home.data.has_ready_content()
            && !full
              .home
              .data
              .rows()
              .iter()
              .any(|row| matches!(row.items, jellypilot_core::LoadState::Loading))
          {
            tasks.push(home::start_load(&mut full.home, &mut state.kernel));
          }
        }
      }
      if let Some(error) = pause_failure {
        tasks.push(Task::done(Message::Playback(
          super::message::PlaybackMessage::PresentationPaused(Err(error)),
        )));
      }
      if close_without_tray {
        tasks.push(
          playback::apply_playback_input(
            &mut state.playback,
            &mut state.kernel,
            state.shell.quit_requested,
            PlaybackInput::Intent(Box::new(PlaybackIntent::Quit)),
          )
          .task,
        );
        tasks.push(playback::stop_remote_session_for_quit(
          &mut state.playback,
          &mut state.kernel,
        ));
      }
      if let WindowMessage::Resized(_, size) = message {
        if let Some(full) = state.full.as_mut() {
          tasks.push(browse::sync_scroll_window(
            &mut full.browse,
            &mut state.kernel,
            size,
          ));
        }
      }
      Task::batch(tasks)
    }
    Message::Login(message) => {
      let was_connected = state.kernel.connection == ConnectionPhase::Connected;
      let profiles_landed = matches!(&message, LoginMessage::ProfilesLoaded { .. });
      let login_task = login::update(
        &mut state.login,
        &mut state.kernel,
        state.playback.view.can_start_login,
        message,
      );
      let avatar_task = if profiles_landed {
        avatars::refresh(&mut state.kernel, &state.login.flow.profiles)
      } else {
        Task::none()
      };
      let login_task = Task::batch([login_task, avatar_task]);
      let is_connected = state.kernel.connection == ConnectionPhase::Connected;
      if !was_connected && is_connected {
        state.kernel.diagnostics.record(
          DiagnosticLevel::Info,
          DiagnosticCategory::Connection,
          "Connected to media server.",
        );
        Task::batch([login_task, activate_connection(state)])
      } else if was_connected && !is_connected {
        state.kernel.diagnostics.record(
          DiagnosticLevel::Info,
          DiagnosticCategory::Connection,
          "Disconnected from media server.",
        );
        Task::batch([login_task, shell::reset_connected_surface(state)])
      } else {
        login_task
      }
    }
    Message::ProfileAvatarLoaded { key, outcome } => {
      avatars::settle(&mut state.kernel, key, outcome);
      Task::none()
    }
    Message::Home(HomeMessage::Navigate(destination)) => {
      // Control-Only mode has no Library Browser; reject its destinations.
      if shell::destination_allowed(state.app_mode(), &destination) {
        shell::navigate(state, destination)
      } else {
        Task::none()
      }
    }
    Message::Home(message) => {
      let Some(full) = state.full.as_mut() else {
        return Task::none();
      };
      home::update(&mut full.home, &mut state.kernel, message)
    }
    Message::Browse(BrowseMessage::SearchSubmitted) => {
      state.shell.compact_search_open = false;
      // Navigation stays at the top-level router; Control-Only has no browse
      // composition, so its messages are ignored.
      let Some(full) = state.full.as_ref() else {
        return Task::none();
      };
      let query = full.browse.search_input.trim().to_owned();
      let destination = (!query.is_empty()).then_some(Destination::Search(query));
      match destination {
        Some(destination) if shell::destination_allowed(state.app_mode(), &destination) => {
          shell::navigate(state, destination)
        }
        _ => Task::none(),
      }
    }
    Message::Browse(message) => {
      if state.full.is_none() {
        return Task::none();
      }
      let previous_notice = state.kernel.notice.clone();
      let full = state.full.as_mut().expect("FullUi checked above");
      let task = browse::update(
        &mut full.browse,
        &mut state.kernel,
        matches!(state.shell.destination, Destination::Library { .. }),
        state.shell.window_size,
        message,
      );
      if let Some(notice) = state
        .kernel
        .notice
        .clone()
        .filter(|notice| Some(notice) != previous_notice.as_ref())
      {
        let toast_task = state.kernel.show_toast(NoticeLevel::Error, notice);
        Task::batch([task, toast_task])
      } else {
        task
      }
    }
    Message::OpenDetail(item) => {
      let destination = Destination::Detail(item.id.clone());
      if shell::destination_allowed(state.app_mode(), &destination) {
        shell::open_detail(state, *item)
      } else {
        Task::none()
      }
    }
    Message::Detail(DetailMessage::Back) if state.full.is_some() => shell::navigate_back(state),
    Message::Detail(DetailMessage::Back) => Task::none(),
    Message::Detail(DetailMessage::OpenSeries) => {
      // Follow the episode's server-provided parent identity; the season
      // request rides the navigation and resolves against the loaded show.
      let parent = state.full.as_ref().and_then(|full| {
        let jellypilot_core::LoadState::Ready(jellypilot_core::detail::DetailContent::Item(item)) =
          &full.detail.data.content
        else {
          return None;
        };
        let series_id = item.series_id.as_deref()?.trim().to_owned();
        (!series_id.is_empty()).then(|| (series_id, item.series_name.clone(), item.season_number))
      });
      match parent {
        Some((series_id, series_name, season_number))
          if shell::destination_allowed(
            state.app_mode(),
            &Destination::Detail(series_id.clone()),
          ) =>
        {
          shell::open_parent_series(state, series_id, series_name, season_number)
        }
        _ => Task::none(),
      }
    }
    Message::Detail(message) => {
      let Some(full) = state.full.as_mut() else {
        return Task::none();
      };
      let detail_item_id = match &state.shell.destination {
        Destination::Detail(item_id) => Some(item_id.as_str()),
        _ => None,
      };
      detail::update(&mut full.detail, &mut state.kernel, detail_item_id, message)
    }
    Message::Settings(message @ (SettingsMessage::Open | SettingsMessage::OpenAccounts)) => {
      if state.tv_mode() {
        return super::tv::settings::open_category(
          state,
          if matches!(message, SettingsMessage::OpenAccounts) {
            super::tv::settings::Category::Account
          } else {
            super::tv::settings::Category::Playback
          },
        );
      }
      if !state.shell.settings_open {
        state.shell.settings_focus_return = if matches!(message, SettingsMessage::OpenAccounts) {
          shell::ACCOUNT_TRIGGER_ID
        } else {
          shell::SETTINGS_TRIGGER_ID
        };
      }
      let prepare = if matches!(message, SettingsMessage::OpenAccounts) {
        settings::update(
          &mut state.settings,
          &mut state.kernel,
          SettingsMessage::SectionSelected(super::state::SettingsSection::Account),
        )
      } else {
        Task::none()
      };
      shell::open_settings(state);
      prepare.chain(iced::widget::operation::focus(
        shell::SETTINGS_INITIAL_FOCUS_ID,
      ))
    }
    Message::Settings(SettingsMessage::Close) => {
      if state.tv_mode() {
        super::tv::settings::close(state);
        return Task::none();
      }
      accounts::hide(&mut state.accounts);
      shell::close_settings(state);
      iced::widget::operation::focus(state.shell.settings_focus_return)
    }
    Message::Settings(message) => {
      // Cross-surface writes hoisted out of the settings surface (ADR 0029):
      // mutations that change playback-relevant settings reconfigure playback,
      // re-feed the intro mode, or refinalize the remote target here.
      let previous_mode = state.app_mode();
      let settings_before = SettingsPlaybackSnapshot::capture(state.kernel.settings.snapshot());
      let settings_task = settings::update(&mut state.settings, &mut state.kernel, message);
      let settings_after = SettingsPlaybackSnapshot::capture(state.kernel.settings.snapshot());
      let mut tasks = vec![settings_task];
      if settings_after.mpv_path != settings_before.mpv_path
        || settings_after.mpv_args != settings_before.mpv_args
        || settings_after.subtitle_languages != settings_before.subtitle_languages
        || settings_after.remember_season_volume != settings_before.remember_season_volume
        || settings_after.prefer_original_audio != settings_before.prefer_original_audio
        || settings_after.progress_sync_seconds != settings_before.progress_sync_seconds
      {
        tasks.push(playback::apply_playback_configuration(
          &mut state.playback,
          &mut state.kernel,
          state.shell.quit_requested,
        ));
      }
      if settings_after.intro_mode != settings_before.intro_mode {
        tasks.push(playback::refresh_intro_mode(
          &mut state.playback,
          &mut state.kernel,
          state.shell.quit_requested,
        ));
      }
      if settings_after.auto_next_episode != settings_before.auto_next_episode {
        state
          .playback
          .session
          .set_auto_next_episode(settings_after.auto_next_episode);
      }
      if settings_after.playback_target_name != settings_before.playback_target_name {
        tasks.push(playback::refinalize_playback_target(
          &mut state.playback,
          &mut state.kernel,
        ));
      }
      if state.app_mode() != previous_mode {
        tasks.push(shell::apply_app_mode(state, state.app_mode()));
      }

      Task::batch(tasks)
    }
    #[cfg(target_os = "linux")]
    Message::SystemMedia(message) => super::system_media::update(state, message),
    Message::Playback(message) => {
      if state.kernel.sdk.content_mutations_blocked()
        && !matches!(&message, super::message::PlaybackMessage::Intent(intent)
          if matches!(intent.as_ref(), PlaybackIntent::Tick))
        && matches!(
          &message,
          super::message::PlaybackMessage::Intent(_)
            | super::message::PlaybackMessage::SeekDragStarted
            | super::message::PlaybackMessage::SeekAdjusted(_)
            | super::message::PlaybackMessage::VolumeDragStarted
            | super::message::PlaybackMessage::VolumeAdjusted(_)
            | super::message::PlaybackMessage::SeekChanged(_)
            | super::message::PlaybackMessage::SeekReleased
            | super::message::PlaybackMessage::VolumeChanged(_)
            | super::message::PlaybackMessage::VolumeReleased
            | super::message::PlaybackMessage::AudioTrackSelected(_)
            | super::message::PlaybackMessage::SubtitleTrackSelected(_)
            | super::message::PlaybackMessage::QueueItemSelected(_)
            | super::message::PlaybackMessage::IntroModeChanged(_)
        )
      {
        return Task::none();
      }
      if crate::embedded::enabled()
        && matches!(&message, super::message::PlaybackMessage::Intent(intent)
          if matches!(intent.as_ref(), PlaybackIntent::ToggleFullscreen))
      {
        return shell::toggle_player_fullscreen(state);
      }
      let started_ok = matches!(&message, super::message::PlaybackMessage::ControllerSettled {
        settlement, ..
      } if matches!(settlement.as_ref(), jellypilot_mpv::playback_session::ControllerSettlement::Started(Ok(_))));
      #[cfg(target_os = "linux")]
      let seek_succeeded = matches!(&message, super::message::PlaybackMessage::ControllerSettled {
        settlement, ..
      } if matches!(settlement.as_ref(), jellypilot_mpv::playback_session::ControllerSettlement::Controlled(Ok(_)) | jellypilot_mpv::playback_session::ControllerSettlement::ToolApplied { seeked: Some(_), .. }));
      let queue_focus = super::view::viewing_queue::focus_after_edit(state, &message);
      let queue_revision = state.playback.view.upcoming.revision;
      let had_playback = state.playback.view.now_playing.is_some();
      let playback_update = playback::update(
        &mut state.playback,
        &mut state.kernel,
        state.shell.quit_requested,
        message,
      );
      #[cfg(target_os = "linux")]
      if seek_succeeded
        && matches!(
          playback_update.transition.controller,
          jellypilot_mpv::playback_session::ControllerAcceptance::Applied { .. }
        )
      {
        if let Some(scope) = seek_scope {
          super::system_media::seek_applied(state, scope);
        }
      }
      if started_ok
        && matches!(
          playback_update.transition.controller,
          jellypilot_mpv::playback_session::ControllerAcceptance::Applied { .. }
        )
      {
        super::list_playback::invalidate(state);
      }
      let return_to_source =
        super::embedded_player::after_playback(state, playback_update.transition.controller);
      let task = if state.playback.view.upcoming.revision != queue_revision {
        Task::batch([
          playback_update.task,
          queue_focus.map_or_else(Task::none, iced::widget::operation::focus),
        ])
      } else {
        playback_update.task
      };
      let task = if !state.shell.pip.keeps_alive()
        && (crate::embedded::enabled() || state.tv_mode())
        && !had_playback
        && state.playback.view.now_playing.is_some()
        && state.app_mode() == AppMode::Full
      {
        Task::batch([task, shell::navigate(state, Destination::NowPlaying)])
      } else {
        task
      };
      let task = if return_to_source {
        Task::batch([task, super::embedded_player::return_to_source(state)])
      } else {
        task
      };
      if let Some((generation, result)) =
        playback::take_account_handoff_settlement(&mut state.playback)
      {
        Task::batch([
          task,
          Task::done(Message::Account(
            accounts::Message::PlaybackHandoffSettled { generation, result },
          )),
        ])
      } else {
        task
      }
    }
    Message::Remote(message) => {
      let player_visible = super::embedded_player::active(state) || super::pip::active(state);
      playback::update_remote(
        &mut state.playback,
        &mut state.kernel,
        state.shell.quit_requested,
        message,
        player_visible,
      )
    }
    // Tray window actions stay at the router (ADR 0029): Show routes through
    // the window surface and Quit owns the shell's quit handshake; transport
    // actions delegate to the playback surface.
    Message::Tray(TrayAction::Show) => {
      Task::done(Message::Window(WindowMessage::ShowRequested(None)))
    }
    Message::Tray(TrayAction::Quit) => {
      if state.shell.quit_requested {
        return Task::none();
      }
      state.shell.quit_requested = true;
      playback::sync_tray(&state.playback, &state.kernel, state.shell.quit_requested);
      Task::batch([
        playback::apply_playback_input(
          &mut state.playback,
          &mut state.kernel,
          state.shell.quit_requested,
          PlaybackInput::Intent(Box::new(PlaybackIntent::Quit)),
        )
        .task,
        playback::stop_remote_session_for_quit(&mut state.playback, &mut state.kernel),
      ])
    }
    Message::Tray(action) => {
      if state.kernel.sdk.content_mutations_blocked() {
        return Task::none();
      }
      let player_visible = super::embedded_player::active(state) || super::pip::active(state);
      playback::update_tray(
        &mut state.playback,
        &mut state.kernel,
        state.shell.quit_requested,
        action,
        player_visible,
      )
    }
    Message::DismissNotice(id) => {
      state.dismiss_toast(id);
      Task::none()
    }
    Message::ArtworkSummaryReady => {
      let summary = state.image_diagnostics.drain();
      if let Some(message) = summary.diagnostic_message() {
        state.kernel.diagnostics.record(
          DiagnosticLevel::Info,
          DiagnosticCategory::Artwork,
          message,
        );
      }
      Task::none()
    }
    Message::ImageObserved {
      surface,
      epoch,
      spec,
      priority,
    } => observe_image(state, surface, epoch, spec, priority),
  }
}

fn observe_image(
  state: &mut State,
  surface: super::artwork::ArtworkSurface,
  epoch: u64,
  spec: super::artwork::ImageSpec,
  priority: Option<super::artwork::ImagePriority>,
) -> Task<Message> {
  use super::artwork::ArtworkSurface;
  if !state.images_active() {
    return Task::none();
  }
  if surface == ArtworkSurface::PlayerQueue {
    return super::embedded_player::observe_queue_image(state, epoch, spec, priority);
  }
  let Some(client) = state.kernel.client.clone() else {
    return Task::none();
  };
  let collection = match (&state.shell.destination, surface, state.full.as_mut()) {
    (Destination::Home, ArtworkSurface::Home, Some(full)) => &mut full.home.artwork,
    (Destination::Library { .. } | Destination::Search(_), ArtworkSurface::Browse, Some(full)) => {
      &mut full.browse.artwork
    }
    (Destination::Detail(_), ArtworkSurface::Detail, Some(full)) => &mut full.detail.artwork,
    (Destination::PersonalLists(_), ArtworkSurface::PersonalLists, Some(full)) => {
      &mut full.personal_lists.artwork
    }
    _ => return Task::none(),
  };
  if collection.epoch() != epoch {
    return Task::none();
  }
  collection.observe(
    state.kernel.request_gate.current_session(),
    spec,
    priority,
    client,
    std::sync::Arc::clone(&state.kernel.artwork_adapter),
    move |completion| match surface {
      ArtworkSurface::Home => Message::Home(HomeMessage::ArtworkLoaded(completion)),
      ArtworkSurface::Browse => Message::Browse(BrowseMessage::ArtworkLoaded(completion)),
      ArtworkSurface::Detail => Message::Detail(DetailMessage::ArtworkLoaded(completion)),
      ArtworkSurface::PersonalLists => Message::PersonalLists(
        super::personal_lists::PersonalListsMessage::ArtworkLoaded(completion),
      ),
      ArtworkSurface::PlayerQueue => Message::EmbeddedPlayer(
        super::embedded_player::Message::QueueArtworkLoaded(completion),
      ),
    },
  )
}

#[cfg(test)]
pub(crate) mod tests {
  use std::fs;
  use std::path::PathBuf;
  use std::sync::Arc;
  use std::time::Instant;

  use jellypilot_core::browse_model::LibraryBrowseView;
  use jellypilot_core::config::SettingsStore;
  use jellypilot_core::intro_skipper::IntroSkipMode;
  use jellypilot_mpv::playback::{
    Playable, PlaybackError, PlaybackOutcome, PlaybackRefreshOutcome, PlaybackRefreshState,
    PlaybackStartOutcome,
  };
  use jellypilot_mpv::playback_session::{
    ControllerCommand, ControllerSettlement, IntroAvailability, PlaybackEffect, PlaybackEvent,
  };
  use jellypilot_ui::fonts;

  use super::*;
  use crate::app::kernel::Kernel;
  use crate::app::state::LoginState;
  use crate::app::test_support::{test_episode, test_playback_snapshot, test_saved_session};

  pub(crate) fn test_state() -> State {
    let settings = SettingsStore::default();
    let mut request_gate = jellypilot_core::request_gate::RequestGate::default();
    let playback = playback::Surface::new(&mut request_gate);
    let settings_view = crate::app::state::SettingsState::from_settings(settings.snapshot());
    let login_flow = LoginState::from_settings(settings.snapshot());
    let auth_store = crate::app::kernel::test_auth_store();
    let (sdk, sdk_handoff) = crate::app::kernel::test_account_runtime(&auth_store);
    State {
      preview: None,
      saved_browse: Default::default(),
      #[cfg(target_os = "linux")]
      system_media: Default::default(),
      tv: Default::default(),
      system_theme: iced::theme::Mode::None,
      motion: Default::default(),
      image_diagnostics: Default::default(),
      kernel: Kernel {
        item_actions: Default::default(),
        settings,
        locale: Localizer::default(),
        diagnostics: jellypilot_core::diagnostics::Diagnostics::default(),
        auth_store,
        sdk,
        sdk_handoff,
        request_gate,
        client: None,
        connection: ConnectionPhase::SignedOut,
        connected_identity: None,
        active_profile: None,
        notice: None,
        active_toast: None,
        undo: crate::app::undo::Runtime::default(),
        next_toast_id: 0,
        tray: None,
        artwork_adapter: Arc::new(jellypilot_media_server::artwork::ArtworkAdapter::new()),
        avatar_adapter: Arc::new(jellypilot_media_server::artwork::ArtworkAdapter::new()),
        profile_avatars: Default::default(),
      },
      login: crate::app::login::Surface {
        flow: login_flow,
        password_task: None,
        request_seq: 0,
        activation_pending: false,
        quick_connect_session: None,
        qc_seq: 0,
      },
      settings: crate::app::settings::Surface {
        view: settings_view,
      },
      instance: None,
      full: Some(crate::app::state::FullUi {
        home: home::Surface::default(),
        detail: detail::Surface::default(),
        browse: browse::Surface::default(),
        personal_lists: super::super::personal_lists::Surface::default(),
        collections: super::super::collections::Surface::default(),
        list_playback: super::super::list_playback::Surface::default(),
      }),
      playback,
      shell: shell::Surface::new(false),
      watchlist: super::super::personal_lists::Runtime::default(),
      accounts: super::super::accounts::Surface::new(),
    }
  }

  struct TestSettingsFile(PathBuf);
  impl Drop for TestSettingsFile {
    fn drop(&mut self) {
      let _ = fs::remove_file(&self.0);
    }
  }

  fn isolated_settings(name: &str) -> (SettingsStore, TestSettingsFile) {
    let p = std::env::temp_dir().join(format!("jp-iced-cfg-{}-{name}.json", std::process::id()));
    let _ = fs::remove_file(&p);
    (SettingsStore::for_test(p.clone()), TestSettingsFile(p))
  }

  async fn software_renderer() -> iced::Renderer {
    use iced::advanced::renderer::{Headless, Settings as RS};
    let cfg = RS {
      font: iced::Font::DEFAULT,
      text_size: 14.0.into(),
      line_height: fonts::DEFAULT_LINE_HEIGHT,
      metrics_hinting: false,
    };
    let renderer = iced::Renderer::new(cfg, Some("software"))
      .await
      .expect("software renderer");
    assert_eq!(renderer.name(), "vello_cpu");
    renderer
  }

  fn drive_events(
    ui: &mut iced_runtime::user_interface::UserInterface<'_, Message, iced::Theme, iced::Renderer>,
    r: &mut iced::Renderer,
    events: &[iced::Event],
    cursor: iced::mouse::Cursor,
    keep_images: bool,
  ) -> (iced_runtime::user_interface::State, Vec<Message>) {
    let mut bus = iced::advanced::shell::Bus::new();
    let (st, _) = ui.update(
      &iced::window::Headless,
      &iced::advanced::shell::Waker::noop(),
      events,
      cursor,
      r,
      &mut bus,
    );
    let msgs = bus
      .drain()
      .map(|(m, _)| m)
      .filter(|m| keep_images || !matches!(m, Message::ImageObserved { .. }))
      .collect();
    (st, msgs)
  }

  pub(crate) fn active_intro_prompt_state() -> State {
    use jellypilot_media_server::{IntroSkipKind, IntroSkipRange};
    use jellypilot_mpv::playback::PlaybackStartPosition::Beginning;
    use ControllerSettlement as CS;
    use PlaybackEvent as PE;
    use PlaybackInput::{Event, Intent};
    let (mut s, now) = (test_state(), Instant::now());
    let h = |s: &mut State, i| s.playback.session.handle(i, now).effects;
    let settled = |s: &mut State, id, cs| {
      h(
        s,
        Event(Box::new(PE::ControllerSettled { id, settlement: cs })),
      )
    };
    let ctrl = |fx: Vec<PlaybackEffect>| match fx.as_slice() {
      [PlaybackEffect::Controller(id, cmd)] => (*id, cmd.clone()),
      _ => panic!("expected one controller effect"),
    };
    let snap = |p| test_playback_snapshot("episode-1", "Pilot", "series-1", p, 75.0, false);
    let _ = h(&mut s, Event(Box::new(PE::EngineAvailability(true))));
    let intro = IntroAvailability {
      mode: IntroSkipMode::Manual,
      skipper_available: true,
    };
    let item = Playable::Library(test_episode("episode-1", "Episode", "show-1", 1, 1));
    let start = PlaybackIntent::Start {
      item,
      position: Beginning,
      intro,
      selection: Box::default(),
    };
    let (sid, _) = ctrl(h(&mut s, Intent(Box::new(start))));
    let pb = PlaybackOutcome {
      snapshot: snap(0.0),
      warnings: vec![],
    };
    let ok = PlaybackStartOutcome {
      playback: pb,
      tracks: Err(PlaybackError::TrackUnavailable),
    };
    let aux = settled(&mut s, sid, CS::Started(Ok(ok)));
    let id = aux
      .iter()
      .find_map(|e| match e {
        PlaybackEffect::FetchIntroRanges(id, _) => Some(*id),
        _ => None,
      })
      .unwrap();
    let range = IntroSkipRange {
      kind: IntroSkipKind::Introduction,
      start_seconds: 10.0,
      end_seconds: 30.0,
    };
    let _ = h(
      &mut s,
      Event(Box::new(PE::IntroRangesSettled {
        id,
        result: Ok(vec![range]),
      })),
    );
    let (rid, _) = ctrl(h(&mut s, Intent(Box::new(PlaybackIntent::Tick))));
    let outcome = PlaybackRefreshOutcome {
      snapshot: snap(10.0),
      state: PlaybackRefreshState::Active,
      warnings: vec![],
    };
    let cs = CS::Refreshed {
      outcome,
      client_messages: vec![],
    };
    let (pid, cmd) = ctrl(settled(&mut s, rid, cs));
    assert!(matches!(cmd, ControllerCommand::IntroPrompt { .. }));
    let _ = settled(&mut s, pid, CS::OsdShown(Ok(())));
    s.playback.view = s.playback.session.view();
    assert!(s.playback.view.intro_prompt.is_some());
    s
  }

  #[test]
  fn language_selection_retranslates_retained_feedback_without_adopting_external_settings() {
    use jellypilot_core::locale::UiLanguage::{English, SimplifiedChinese};
    use LanguagePreference::Fixed;
    let (mut settings, file) = isolated_settings("language-isolation");
    settings.set_ui_language(Fixed(English)).unwrap();
    let mut ext = SettingsStore::for_test(file.0.clone());
    ext.set_app_mode(AppMode::ControlOnly).unwrap();
    ext.set_mpv_path("/external/mpv".into()).unwrap();
    ext.set_ui_language(Fixed(SimplifiedChinese)).unwrap();

    let mut s = active_intro_prompt_state();
    s.kernel.settings = settings;
    let qc = crate::app::state::QuickConnectState::Waiting("731731".into());
    s.login.flow.quick_connect = qc.clone();
    *s.login.flow.password = "unsaved credential".into();
    let msg = UiText::new("player-playback-info-unavailable");
    drop(s.kernel.show_toast(NoticeLevel::Error, msg));
    let toast = s.kernel.active_toast.clone().unwrap();
    let before_txt = s.kernel.locale.message(&toast.message);
    let before_pb = s.playback.session.view();

    let zh = Message::UiLanguageSelected(Fixed(SimplifiedChinese));
    drop(update(&mut s, zh));
    assert_eq!(s.kernel.locale, Localizer::new(SimplifiedChinese));
    assert_ne!(s.kernel.locale.message(&toast.message), before_txt);
    assert!(s.kernel.active_toast == Some(toast) && s.playback.view == before_pb);
    assert!(s.playback.session.view() == before_pb && s.login.flow.quick_connect == qc);
    assert!(
      s.login.flow.password.as_str() == "unsaved credential" && s.app_mode() == AppMode::Full
    );
    assert!(s.full.is_some() && s.kernel.settings.snapshot().mpv_path().is_none());
    let disk: Settings = serde_json::from_str(&fs::read_to_string(&file.0).unwrap()).unwrap();
    assert!(disk.app_mode() == AppMode::ControlOnly && disk.mpv_path() == Some("/external/mpv"));
  }

  #[tokio::test]
  async fn account_disconnect_waits_for_both_cleanup_settlements_while_hidden() {
    use accounts::Message as AM;
    use iced::advanced::subscription::into_recipes;
    use iced::futures::{stream, FutureExt, StreamExt};

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
      let mut s = test_state();
      (s.shell.window_id, s.shell.images_visible) = (None, false);
      let sess = test_saved_session("https://example.test", "user", "User");
      s.kernel.sdk.adopt_test_session(sess);
      let profile = s.kernel.sdk.active_profile().unwrap();
      accounts::sync_activated(&mut s.kernel, &profile);
      let client = s.kernel.client.clone().unwrap();

      let task = update(&mut s, Message::Account(AM::Disconnect));
      let mut op = iced_runtime::task::into_stream(task).unwrap();
      let sub = super::super::subscriptions::subscription(&s);
      let mut ev = stream::select_all(
        into_recipes(sub).into_iter().map(|r| r.stream(Box::pin(stream::pending()))),
      );
      let hook = loop {
        tokio::select! {
          a = op.next() => panic!("completed before teardown: {a:?}"),
          e = ev.next() => if let Some(m @ Message::Account(AM::HandoffRequested(_))) = e { break m; },
        }
      };
      let mut cleanup = iced_runtime::task::into_stream(update(&mut s, hook)).unwrap();
      let (mut pb_r, mut rm_r) = (None, None);
      while pb_r.is_none() || rm_r.is_none() {
        match cleanup.next().await.expect("teardown receipts") {
          iced_runtime::Action::Output(m @ Message::Account(AM::PlaybackHandoffSettled { .. })) => pb_r = Some(m),
          iced_runtime::Action::Output(m @ Message::Account(AM::RemoteHandoffSettled { .. })) => rm_r = Some(m),
          iced_runtime::Action::Output(m) => drop(update(&mut s, m)),
          _ => {}
        }
      }
      assert_eq!(s.kernel.connection, ConnectionPhase::Connected);
      assert!(Arc::ptr_eq(s.kernel.client.as_ref().unwrap(), &client));
      assert!(s.kernel.sdk.content_mutations_blocked());
      let late = Box::new(test_episode("late-write", "Episode", "show-1", 1, 1));
      let wl = Message::ItemActions(super::super::item_actions::Message::WatchlistToggle(late));
      drop(update(&mut s, wl));
      assert!(s.kernel.item_actions.pending("late-write").is_none());
      let lvl = s.kernel.active_toast.as_ref().map(|t| t.level);
      assert_eq!(lvl, Some(NoticeLevel::Warning));

      drop(update(&mut s, pb_r.unwrap()));
      assert_eq!(s.kernel.connection, ConnectionPhase::Connected);
      assert!(s.kernel.sdk.active_profile().is_some() && op.next().now_or_never().is_none());
      drop(update(&mut s, rm_r.unwrap()));
      while let Some(a) = op.next().await {
        if let iced_runtime::Action::Output(m) = a {
          let done = matches!(m, Message::Account(AM::DisconnectFinished { .. }));
          drop(update(&mut s, m));
          if done { break; }
        }
      }
      assert_eq!(s.kernel.connection, ConnectionPhase::SignedOut);
      assert!(s.kernel.client.is_none() && s.kernel.sdk.active_profile().is_none());
      assert!(!client.login().connection_state().connected);
    })
    .await
    .expect("handoff settles while hidden");
  }

  #[tokio::test]
  async fn browse_scrolling_with_cached_images_settles_before_redraw_retry_limit() {
    use crate::app::test_support::{
      activate_sdk_fixture, BrowseFixture, FixtureReply, FixtureRequest,
    };
    use iced::{mouse, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, Change, State as UiState, UserInterface};
    use jellypilot_media_server::artwork::{ArtworkRaster, ArtworkSizeClass};

    let (mut s, mut fx) = (test_state(), BrowseFixture::new());
    activate_sdk_fixture(&mut s.kernel, &fx);
    s.kernel.connection = ConnectionPhase::Connected;
    s.shell
      .navigate_to(Destination::Search("scroll regression".into()));
    let src = shell::browse_source(&s).unwrap();
    let b = &mut s.full.as_mut().unwrap().browse;
    drop(browse::start(b, &mut s.kernel, Some(src)));
    let session = b.session.clone().unwrap();
    let page = |_: &FixtureRequest| FixtureReply::Page {
      total: 240,
      artwork: true,
    };
    fx.settle_session(&session, page).await;
    session.set_display_range(0, 240).unwrap();
    fx.settle_session(&session, page).await;
    drop(browse::sync_snapshot(b, &mut s.kernel));
    let LibraryBrowseView::Ready { visible_items, .. } = &b.view else {
      panic!()
    };
    let img = visible_items
      .iter()
      .find_map(|x| x.item.as_ref()?.artwork_image_id.clone())
      .unwrap();
    let raster = ArtworkRaster::from_raw_for_test(2, 3, vec![255; 24]);
    s.kernel
      .artwork_adapter
      .seed_raster_for_test(&img, ArtworkSizeClass::Card, raster);

    let mut r = software_renderer().await;
    let (bounds, win) = (Size::new(1349.0, 731.0), iced::window::Id::unique());
    s.shell.window_id = Some(win);
    s.shell.images_visible = true;
    s.shell.window_size = bounds;
    let (cur, mut cache) = (
      mouse::Cursor::Available(Point::new(800.0, 450.0)),
      Cache::new(),
    );
    let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -100.0 };
    let wheel = Event::Mouse(mouse::Event::WheelScrolled { delta });
    let step = |s: &mut State, cache: Cache, r: &mut iced::Renderer, ev: &Event| {
      let mut ui = UserInterface::build(crate::app::view(s, win), bounds, cache, r);
      let (st, msgs) = drive_events(&mut ui, r, std::slice::from_ref(ev), cur, true);
      (ui.into_cache(), st, msgs)
    };
    for frame in 0..80 {
      if frame > 0 {
        let (c, _, msgs) = step(&mut s, cache, &mut r, &wheel);
        cache = c;
        msgs.into_iter().for_each(|m| drop(update(&mut s, m)));
      }
      let redraw = Event::Window(iced::window::Event::RedrawRequested(Instant::now()));
      for pass in 0..3 {
        let (c, st, msgs) = step(&mut s, cache, &mut r, &redraw);
        cache = c;
        let lay = matches!(
          st,
          UiState::Outdated
            | UiState::Updated {
              change: Change::Layout,
              ..
            }
        );
        let unstable = !msgs.is_empty() || lay;
        assert!(!unstable || pass < 2, "frame {frame} pass {pass}: {msgs:?}");
        msgs.into_iter().for_each(|m| drop(update(&mut s, m)));
        if !unstable {
          break;
        }
      }
    }
  }

  #[tokio::test]
  async fn backdrop_click_dismisses_only_the_top_modal_and_never_the_dialog_body() {
    use accounts::Message as AM;
    use iced::{mouse, touch, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};
    use mouse::Button::{Left, Right};
    use mouse::Cursor::{Available, Unavailable};

    let mut r = software_renderer().await;
    let is_close = |m: &Message| {
      matches!(
        m,
        Message::Settings(SettingsMessage::Close)
          | Message::Account(AM::CloseAddAccount | AM::CancelConfirmation)
      )
    };
    let click = |b| {
      [
        Event::Mouse(mouse::Event::ButtonPressed(b)),
        Event::Mouse(mouse::Event::ButtonReleased(b)),
      ]
    };
    let tap = |id, position| {
      let id = touch::Finger(id);
      [
        Event::Touch(touch::Event::FingerPressed { id, position }),
        Event::Touch(touch::Event::FingerLifted { id, position }),
      ]
    };

    let cases = [
      "settings",
      "add-account",
      "confirmation",
      "compact",
      "control-only",
    ];
    for kind in cases {
      let mut s = test_state();
      let (mut cfg, _g) = isolated_settings("modal-dismissal");
      if kind == "control-only" {
        cfg.set_app_mode(AppMode::ControlOnly).unwrap();
        (s.full, s.shell.destination) = (None, Destination::NowPlaying);
      }
      s.kernel.settings = cfg;
      s.kernel.connection = ConnectionPhase::Connected;
      s.shell.settings_open = true;
      let bounds = match kind {
        "control-only" => jellypilot_core::window_geometry::CONTROL_ONLY_SIZE.into(),
        "compact" => Size::new(600.0, 600.0),
        _ => Size::new(1400.0, 900.0),
      };
      s.shell.window_size = bounds;
      if kind == "add-account" {
        drop(update(&mut s, Message::Account(AM::AddAccount)));
      } else if kind == "confirmation" {
        let f = accounts::RuntimeFacts {
          quit_requested: false,
          playback_active: true,
        };
        let up = accounts::update(
          &mut s.accounts,
          &mut s.login.flow,
          &mut s.kernel,
          f,
          AM::Disconnect,
        );
        drop(up);
      }
      let view = crate::app::view(&s, iced::window::Id::unique());
      let mut ui = UserInterface::build(view, bounds, Cache::new(), &mut r);
      let (in_p, out_p) = (
        Point::new(bounds.width / 2.0, bounds.height / 2.0),
        Point::new(5.0, 5.0),
      );
      let mut send = |ev: &[Event], cur| drive_events(&mut ui, &mut r, ev, cur, false).1;
      let closed = |v: Vec<Message>| v.into_iter().filter(is_close).count();

      assert_eq!(closed(send(&click(Left), Available(in_p))), 0, "{kind}");
      assert_eq!(closed(send(&click(Right), Available(out_p))), 0, "{kind}");
      assert_eq!(closed(send(&tap(1, in_p), Available(in_p))), 0, "{kind}");
      assert_eq!(closed(send(&tap(2, out_p), Unavailable)), 1, "{kind}");

      let msgs = send(&click(Left), Available(out_p));
      drop(ui);
      let ok = matches!(
        (kind, msgs.as_slice()),
        ("add-account", [Message::Account(AM::CloseAddAccount)])
          | ("confirmation", [Message::Account(AM::CancelConfirmation)])
          | (
            "settings" | "compact" | "control-only",
            [Message::Settings(SettingsMessage::Close)]
          )
      );
      assert!(ok, "{kind}: {msgs:?}");
      msgs.into_iter().for_each(|m| drop(update(&mut s, m)));
      let stays = matches!(kind, "add-account" | "confirmation");
      assert!(s.shell.settings_open == stays && !accounts::blocking_modal(&s.accounts));
    }
  }

  #[tokio::test]
  async fn login_before_window_admission_keeps_images_inactive_until_show_and_skips_home_retry_on_playback_show(
  ) {
    use crate::app::artwork::{ArtworkSurface, ImagePriority, ImageSpec};
    use crate::app::test_support::{activate_sdk_fixture, BrowseFixture};
    use jellypilot_media_server::artwork::{ArtworkRaster, ArtworkSizeClass, DerivedArtwork};
    use std::sync::atomic::Ordering;

    // Part A: normal cold boot before window admission keeps images inactive
    // even after login succeeds, then activates images and retries unready Home
    // once ShowRequested(Some(win)) admits the window.
    let (mut s, fx) = (test_state(), BrowseFixture::new());
    activate_sdk_fixture(&mut s.kernel, &fx);
    s.kernel.connection = ConnectionPhase::Connected;
    let win = iced::window::Id::unique();
    s.shell.pending_window_id = Some(win);
    assert!(!s.images_active());

    let server_url = fx.server_url();
    let image_id = jellypilot_media_server::image_id_for_url(
      jellypilot_media_server::MediaServerProvider::Jellyfin,
      server_url,
      format!("{server_url}/Items/one/Images/Primary"),
      jellypilot_media_server::ImageRefKind::Artwork,
    )
    .expect("signed image");
    let raster = ArtworkRaster::from_raw_for_test(2, 3, vec![255; 24]);
    s.kernel
      .artwork_adapter
      .seed_raster_for_test(&image_id, ArtworkSizeClass::Card, raster);
    let spec = ImageSpec {
      key: "home-poster".into(),
      image_id,
      size_class: ArtworkSizeClass::Card,
      derived: DerivedArtwork::default(),
    };
    let before_epoch = s.full.as_ref().unwrap().home.artwork.epoch();
    drop(update(
      &mut s,
      Message::ImageObserved {
        surface: ArtworkSurface::Home,
        epoch: before_epoch,
        spec: spec.clone(),
        priority: Some(ImagePriority::Visible),
      },
    ));
    assert!(s.full.as_ref().unwrap().home.artwork.is_empty());

    drop(update(
      &mut s,
      Message::Window(WindowMessage::ShowRequested(Some(win))),
    ));
    assert!(s.images_active());
    let after_epoch = s.full.as_ref().unwrap().home.artwork.epoch();
    assert_ne!(after_epoch, before_epoch);
    assert!(s
      .full
      .as_ref()
      .unwrap()
      .home
      .data
      .rows()
      .iter()
      .any(|row| matches!(row.items, jellypilot_core::LoadState::Loading)));

    drop(update(
      &mut s,
      Message::ImageObserved {
        surface: ArtworkSurface::Home,
        epoch: after_epoch,
        spec: spec.clone(),
        priority: Some(ImagePriority::Visible),
      },
    ));
    assert!(s
      .full
      .as_ref()
      .unwrap()
      .home
      .artwork
      .get(&spec.key)
      .is_some());

    // Part B: deferred playback Show navigates to NowPlaying before the Home
    // retry check so no invalidated Home load is spawned.
    let mut pb = active_intro_prompt_state();
    activate_sdk_fixture(&mut pb.kernel, &fx);
    pb.kernel.connection = ConnectionPhase::Connected;
    pb.shell.ui_mode = jellypilot_core::config::UiMode::Tv;
    pb.shell.destination = Destination::Home;
    pb.shell.window_id = None;
    pb.shell.images_visible = false;
    pb.playback.presentation_hold.store(true, Ordering::Release);
    pb.playback.view.now_playing.as_mut().unwrap().paused = true;

    drop(update(
      &mut pb,
      Message::Tray(crate::tray::TrayAction::PlayPause),
    ));
    assert!(playback::play_pending(&pb.playback));
    let pb_win = iced::window::Id::unique();
    pb.shell.pending_window_id = Some(pb_win);
    drop(update(
      &mut pb,
      Message::Window(WindowMessage::ShowRequested(Some(pb_win))),
    ));
    assert_eq!(pb.shell.destination, Destination::NowPlaying);
    assert!(!pb
      .full
      .as_ref()
      .unwrap()
      .home
      .data
      .rows()
      .iter()
      .any(|row| matches!(row.items, jellypilot_core::LoadState::Loading)));
  }
}
