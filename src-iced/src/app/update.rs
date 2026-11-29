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
      if !state.shell.images_visible {
        playback::suspend_artwork(&mut state.playback);
        if let Some(full) = state.full.as_mut() {
          full.home.artwork.clear();
          full.browse.artwork.clear();
          full.detail.artwork.clear();
          full.personal_lists.artwork.clear();
        }
      } else if matches!(message, WindowMessage::ShowRequested(_)) || !visible_before {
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
  if !state.shell.images_visible || !matches!(state.kernel.connection, ConnectionPhase::Connected) {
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
  use crate::app::message::LoginMessage;
  use iced::widget::Widget as _;
  use std::fs;
  use std::path::PathBuf;
  use std::sync::Arc;
  use std::time::Instant;

  use jellypilot_auth::{AuthStorageError, SavedProfileKey};
  use jellypilot_core::browse_model::LibraryBrowseView;
  use jellypilot_core::config::SettingsStore;
  use jellypilot_core::intro_skipper::IntroSkipMode;
  use jellypilot_media_server::{
    JellyfinClient, MediaServerProvider, VideoItemDetail, VideoLibraryItem,
  };
  use jellypilot_mpv::playback::{
    Playable, PlaybackError, PlaybackOutcome, PlaybackRefreshOutcome, PlaybackRefreshState,
    PlaybackSnapshot, PlaybackStartOutcome,
  };
  use jellypilot_mpv::playback_session::{
    ControllerCommand, ControllerSettlement, IntroAvailability, PlaybackEffect, PlaybackEvent,
  };
  use jellypilot_ui::fonts;

  use super::super::artwork::{ArtworkSurface, ImagePriority, ImageSpec, ImageStatus};
  use super::*;
  use crate::app::kernel::Kernel;
  use crate::app::state::LoginState;

  fn update_ui(
    ui: &mut iced_runtime::user_interface::UserInterface<'_, Message, iced::Theme, iced::Renderer>,
    renderer: &mut iced::Renderer,
    events: &[iced::Event],
    cursor: iced::mouse::Cursor,
    messages: &mut Vec<Message>,
  ) {
    let mut bus = iced::advanced::shell::Bus::new();
    let (_, _) = ui.update(
      &iced::window::Headless,
      &iced::advanced::shell::Waker::noop(),
      events,
      cursor,
      renderer,
      &mut bus,
    );
    messages.extend(
      bus
        .drain()
        .map(|(message, _)| message)
        .filter(|message| !matches!(message, Message::ImageObserved { .. })),
    );
  }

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

  #[tokio::test]
  async fn season_volume_switch_is_keyboard_operable_and_persists() {
    use iced::advanced::{renderer::Headless, widget};
    use iced::{keyboard, mouse, Event, Font, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let (settings, _file) = isolated_settings("season-volume-keyboard");
    let mut state = test_state();
    state.kernel.settings = settings;
    state.kernel.connection = ConnectionPhase::Connected;
    state.shell.settings_open = true;
    state.settings.view.active_section = crate::app::state::SettingsSection::Playback;
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings {
        font: Font::DEFAULT,
        text_size: 14.0.into(),
        line_height: fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let mut ui = UserInterface::build(
      crate::app::view(&state, iced::window::Id::unique()),
      Size::new(1200.0, 900.0),
      Cache::new(),
      &mut renderer,
    );
    let key = |named| {
      Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(named),
        modified_key: keyboard::Key::Named(named),
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::NONE,
        text: None,
        repeat: false,
      })
    };
    let mut messages = Vec::new();
    update_ui(
      &mut ui,
      &mut renderer,
      &[key(keyboard::key::Named::Tab)],
      mouse::Cursor::Unavailable,
      &mut messages,
    );
    ui.operate(
      &renderer,
      &mut widget::operation::focusable::focus::<()>(widget::Id::new("settings-season-volume")),
    );
    update_ui(
      &mut ui,
      &mut renderer,
      &[key(keyboard::key::Named::Enter)],
      mouse::Cursor::Unavailable,
      &mut messages,
    );
    drop(ui);
    let message = messages
      .into_iter()
      .find(|message| {
        matches!(
          message,
          Message::Settings(SettingsMessage::RememberSeasonVolumeChanged(_))
        )
      })
      .expect("keyboard activation should toggle season volume memory");
    drop(update(&mut state, message));
    assert!(!state.kernel.settings.snapshot().remember_season_volume());
  }

  #[tokio::test]
  async fn original_audio_switch_is_keyboard_operable_and_persists() {
    use iced::advanced::{renderer::Headless, widget};
    use iced::{keyboard, mouse, Event, Font, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let (settings, _file) = isolated_settings("original-audio-keyboard");
    let mut state = test_state();
    state.kernel.settings = settings;
    state.kernel.connection = ConnectionPhase::Connected;
    state.shell.settings_open = true;
    state.settings.view.active_section = crate::app::state::SettingsSection::Playback;
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings {
        font: Font::DEFAULT,
        text_size: 14.0.into(),
        line_height: fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let mut ui = UserInterface::build(
      crate::app::view(&state, iced::window::Id::unique()),
      Size::new(1200.0, 900.0),
      Cache::new(),
      &mut renderer,
    );
    let key = |named| {
      Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(named),
        modified_key: keyboard::Key::Named(named),
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::NONE,
        text: None,
        repeat: false,
      })
    };
    let mut messages = Vec::new();
    update_ui(
      &mut ui,
      &mut renderer,
      &[key(keyboard::key::Named::Tab)],
      mouse::Cursor::Unavailable,
      &mut messages,
    );
    ui.operate(
      &renderer,
      &mut widget::operation::focusable::focus::<()>(widget::Id::new("settings-original-audio")),
    );
    update_ui(
      &mut ui,
      &mut renderer,
      &[key(keyboard::key::Named::Enter)],
      mouse::Cursor::Unavailable,
      &mut messages,
    );
    drop(ui);
    let message = messages
      .into_iter()
      .find(|message| {
        matches!(
          message,
          Message::Settings(SettingsMessage::PreferOriginalAudioChanged(_))
        )
      })
      .expect("keyboard activation should toggle original audio preference");
    drop(update(&mut state, message));
    assert!(state.kernel.settings.snapshot().prefer_original_audio());
  }

  fn image_reference(state: &mut State, name: &str) -> String {
    use jellypilot_media_server::{
      image_id_for_url, ImageRefKind, MediaServerProvider, SavedSession,
    };
    let server_url = "https://images.example.com";
    let client = Arc::new(JellyfinClient::new());
    client.login().adopt_validated_session(&SavedSession {
      provider: MediaServerProvider::Jellyfin,
      server_url: server_url.into(),
      access_token: "test-token".into(),
      user_id: "user".into(),
      user_name: "user".into(),
      server_name: None,
      device_id: None,
    });
    state.kernel.client = Some(client);
    state.kernel.connection = ConnectionPhase::Connected;
    image_id_for_url(
      MediaServerProvider::Jellyfin,
      server_url,
      format!("{server_url}/Items/{name}/Images/Primary"),
      ImageRefKind::Artwork,
    )
    .expect("signed test image")
  }

  fn observe_browse_image(state: &mut State, key: &str, image_id: &str) {
    let epoch = state.full.as_ref().unwrap().browse.artwork.epoch();
    drop(update(
      state,
      Message::ImageObserved {
        surface: ArtworkSurface::Browse,
        epoch,
        spec: ImageSpec {
          key: key.into(),
          image_id: image_id.into(),
          size_class: jellypilot_media_server::artwork::ArtworkSizeClass::Card,
          derived: Default::default(),
        },
        priority: Some(ImagePriority::Visible),
      },
    ));
  }

  #[tokio::test]
  async fn account_settings_entry_keeps_its_focus_origin_when_reopened() {
    use iced::advanced::{renderer::Headless, widget};
    use iced::futures::StreamExt;
    use iced::{keyboard, mouse, Event, Font, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    type Ui<'a> = UserInterface<'a, Message, iced::Theme, iced::Renderer>;

    async fn apply_focus(task: Task<Message>, ui: &mut Ui<'_>, renderer: &iced::Renderer) {
      if let Some(mut stream) = iced_runtime::task::into_stream(task) {
        while let Some(action) = stream.next().await {
          if let iced_runtime::Action::Widget(mut operation) = action {
            loop {
              ui.operate(renderer, operation.as_mut());
              match operation.finish() {
                widget::operation::Outcome::Chain(next) => operation = next,
                _ => break,
              }
            }
          }
        }
      }
    }

    fn key(key: keyboard::key::Named) -> Event {
      Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(key),
        modified_key: keyboard::Key::Named(key),
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::NONE,
        text: None,
        repeat: false,
      })
    }

    let mut state = test_state();
    state.kernel.connection = ConnectionPhase::Connected;
    state.kernel.connected_identity = Some(crate::app::state::ConnectedIdentity {
      user_name: "Current user".to_owned(),
      provider: jellypilot_media_server::MediaServerProvider::Jellyfin,
      server_url: "https://media.example.test".to_owned(),
      server_name: Some("Media server".to_owned()),
    });
    state.login.flow.profiles_loading = false;
    state.settings.view.active_section = crate::app::state::SettingsSection::Appearance;
    state.shell.account_popover_open = true;
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings {
        font: Font::DEFAULT,
        text_size: 14.0.into(),
        line_height: fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let bounds = Size::new(1600.0, 900.0);
    let window = iced::window::Id::unique();
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      Cache::new(),
      &mut renderer,
    );
    let mut messages = Vec::new();
    update_ui(
      &mut ui,
      &mut renderer,
      &[key(keyboard::key::Named::Tab)],
      mouse::Cursor::Unavailable,
      &mut messages,
    );
    ui.operate(
      &renderer,
      &mut widget::operation::focusable::focus::<()>(widget::Id::new("account-settings")),
    );
    update_ui(
      &mut ui,
      &mut renderer,
      &[key(keyboard::key::Named::Enter)],
      mouse::Cursor::Unavailable,
      &mut messages,
    );
    let open = messages.pop().expect("Manage accounts keyboard activation");
    let cache = ui.into_cache();
    let task = update(&mut state, open);
    assert!(state.shell.settings_open);
    assert!(!state.shell.account_popover_open);
    assert_eq!(
      state.settings.view.active_section,
      crate::app::state::SettingsSection::Account
    );
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      cache,
      &mut renderer,
    );
    apply_focus(task, &mut ui, &renderer).await;
    let cache = ui.into_cache();

    // Ctrl/Cmd+, focuses an already-open modal; it must not replace its origin.
    let task = update(&mut state, Message::Settings(SettingsMessage::Open));
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      cache,
      &mut renderer,
    );
    apply_focus(task, &mut ui, &renderer).await;
    let cache = ui.into_cache();
    let task = update(&mut state, Message::Settings(SettingsMessage::Close));
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      cache,
      &mut renderer,
    );
    apply_focus(task, &mut ui, &renderer).await;
    messages.clear();
    update_ui(
      &mut ui,
      &mut renderer,
      &[key(keyboard::key::Named::Enter)],
      mouse::Cursor::Unavailable,
      &mut messages,
    );
    assert!(matches!(
      messages.as_slice(),
      [Message::Shell(
        crate::app::message::ShellMessage::ToggleAccountPopover
      )]
    ));
    let cache = ui.into_cache();

    // A subsequent ordinary Settings entry restores its own trigger instead.
    let task = update(&mut state, Message::Settings(SettingsMessage::Open));
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      cache,
      &mut renderer,
    );
    apply_focus(task, &mut ui, &renderer).await;
    let cache = ui.into_cache();
    let task = update(&mut state, Message::Settings(SettingsMessage::Close));
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      cache,
      &mut renderer,
    );
    apply_focus(task, &mut ui, &renderer).await;
    messages.clear();
    update_ui(
      &mut ui,
      &mut renderer,
      &[key(keyboard::key::Named::Enter)],
      mouse::Cursor::Unavailable,
      &mut messages,
    );
    assert!(matches!(
      messages.as_slice(),
      [Message::Settings(SettingsMessage::Open)]
    ));
  }

  #[tokio::test]
  async fn opening_play_queue_reveals_current_episode_without_pinning_manual_scroll() {
    use crate::app::message::PlaybackMessage;
    use iced::advanced::{renderer::Headless, widget};
    use iced::futures::StreamExt;
    use iced::{Element, Rectangle, Size, Vector};
    use iced_runtime::user_interface::{Cache, UserInterface};
    use jellypilot_mpv::playback::NowPlayingItem;
    use jellypilot_mpv::playback_session::NowPlayingView;

    #[derive(Default)]
    struct QueuePosition {
      viewport: Option<Rectangle>,
      current: Option<Rectangle>,
      translation: Vector,
    }
    impl widget::Operation for QueuePosition {
      fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
      }
      fn scrollable(
        &mut self,
        id: Option<&widget::Id>,
        bounds: Rectangle,
        _: iced::Size,
        translation: Vector,
        _: &mut dyn widget::operation::Scrollable,
      ) {
        if id == Some(&widget::Id::new("player-queue")) {
          self.viewport = Some(bounds);
          self.translation = translation;
        }
      }
      fn container(
        &mut self,
        id: Option<&widget::Id>,
        bounds: Rectangle,
        _viewport: &iced::Rectangle,
      ) {
        if id == Some(&widget::Id::new("player-queue-current")) {
          self.current = Some(bounds);
        }
      }
    }
    fn player(state: &State) -> Element<'_, Message> {
      iced::widget::container(crate::app::view::player::bar(state).unwrap())
        .width(iced::Fill)
        .height(iced::Fill)
        .align_y(iced::Alignment::End)
        .boxed()
    }
    let mut state = State::boot(false);
    state.playback.queue = crate::app::playback::QueueState::Ready(
      (0..30)
        .map(|index| {
          let mut item = episode(&format!("episode-{index}"), 1);
          item.episode_number = Some(index + 1);
          item.name = "A long episode title that wraps within the queue ".repeat(3);
          item
        })
        .collect(),
    );
    state.playback.view.now_playing = Some(NowPlayingView {
      item: NowPlayingItem {
        item_id: String::new(),
        title: "Current episode".to_owned(),
        item_type: "Episode".to_owned(),
        series_id: Some("series-1".to_owned()),
        runtime_seconds: Some(1800.0),
        start_position_seconds: 0.0,
        play_method: "DirectPlay".to_owned(),
        original_language: None,
      },
      paused: false,
      position_seconds: 0.0,
      duration_seconds: Some(1800.0),
      volume: 80.0,
      muted: false,
    });
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .unwrap();
    let bounds = Size::new(900.0, 600.0);
    let mut cache = Cache::new();
    // Reopen the same episode after scrolling away, then exercise both list ends.
    for current in [24, 24, 0, 29] {
      state
        .playback
        .view
        .now_playing
        .as_mut()
        .unwrap()
        .item
        .item_id = format!("episode-{current}");
      let task = update(
        &mut state,
        Message::Playback(PlaybackMessage::QueueMenuToggled),
      );
      let mut ui = UserInterface::build(player(&state), bounds, cache, &mut renderer);
      if let Some(mut stream) = iced_runtime::task::into_stream(task) {
        while let Some(action) = stream.next().await {
          if let iced_runtime::Action::Widget(mut operation) = action {
            loop {
              ui.operate(&renderer, operation.as_mut());
              match operation.finish() {
                widget::operation::Outcome::Chain(next) => operation = next,
                _ => break,
              }
            }
          }
        }
      }
      drop(crate::app::test_support::redraw_ui(&mut ui, &mut renderer));
      let mut position = QueuePosition::default();
      ui.operate(&renderer, &mut position);
      let viewport = position.viewport.expect("open queue viewport");
      let row = position.current.expect("current episode row");
      let top = row.y - position.translation.y;
      assert!(
        top >= viewport.y - 0.5 && top + row.height <= viewport.y + viewport.height + 0.5,
        "episode {current} must be visible: row={row:?}, viewport={viewport:?}, offset={:?}",
        position.translation
      );

      ui.operate(
        &renderer,
        &mut widget::operation::scrollable::scroll_to::<()>(
          widget::Id::new("player-queue"),
          iced::widget::scrollable::AbsoluteOffset {
            x: None,
            y: Some(0.0),
          },
          iced::advanced::widget::operation::Animation::Instant,
        ),
      );
      let mut ui = UserInterface::build(player(&state), bounds, ui.into_cache(), &mut renderer);
      drop(crate::app::test_support::redraw_ui(&mut ui, &mut renderer));
      let mut manual = QueuePosition::default();
      ui.operate(&renderer, &mut manual);
      assert_eq!(
        manual.translation.y, 0.0,
        "ordinary redraws must not recenter the queue"
      );
      cache = ui.into_cache();
      let _ = update(
        &mut state,
        Message::Playback(PlaybackMessage::QueueMenuToggled),
      );
      cache = UserInterface::build(player(&state), bounds, cache, &mut renderer).into_cache();
    }
  }

  fn episode_detail(id: &str, season_number: i32) -> VideoItemDetail {
    VideoItemDetail {
      id: id.to_owned(),
      name: "Episode".to_owned(),
      item_type: "Episode".to_owned(),
      overview: None,
      original_language: None,
      production_year: None,
      runtime_seconds: Some(1_800.0),
      series_id: Some("show-1".to_owned()),
      series_name: Some("Show".to_owned()),
      season_number: Some(season_number),
      episode_number: Some(1),
      genres: Vec::new(),
      played: false,
      favorite: false,
      played_percentage: None,
      resume_position_seconds: None,
      can_resume: false,
      can_play: true,
      artwork_image_id: None,
      backdrop_image_id: None,
      logo_image_id: None,
      series_poster_image_id: None,
      media_info: None,
      metadata: Default::default(),
    }
  }

  #[test]
  fn open_series_navigates_to_parent_and_requests_the_originating_season() {
    let mut state = test_state();
    let episode_item = episode("episode-1", 2);
    drop(shell::open_detail(&mut state, episode_item));
    state.full.as_mut().unwrap().detail.data.content = jellypilot_core::LoadState::Ready(
      jellypilot_core::detail::DetailContent::Item(Box::new(episode_detail("episode-1", 2))),
    );

    drop(update(
      &mut state,
      Message::Detail(DetailMessage::OpenSeries),
    ));

    assert_eq!(
      state.shell.destination,
      Destination::Detail("show-1".to_owned())
    );
    let detail = &state.full.as_ref().unwrap().detail;
    assert_eq!(detail.data.requested_season_number, Some(2));
    assert_eq!(detail.pending_season, None);
    assert!(
      detail.items["show-1"].item_type == "Series",
      "the parent stub must load as a series"
    );

    // Back returns to the episode through browsing history, not to Home.
    drop(shell::navigate_back(&mut state));
    assert_eq!(
      state.shell.destination,
      Destination::Detail("episode-1".to_owned())
    );
  }

  #[test]
  fn open_series_without_a_parent_id_stays_on_the_episode() {
    let mut state = test_state();
    drop(shell::open_detail(&mut state, episode("episode-1", 2)));
    let mut detail_item = episode_detail("episode-1", 2);
    detail_item.series_id = None;
    state.full.as_mut().unwrap().detail.data.content = jellypilot_core::LoadState::Ready(
      jellypilot_core::detail::DetailContent::Item(Box::new(detail_item)),
    );

    drop(update(
      &mut state,
      Message::Detail(DetailMessage::OpenSeries),
    ));

    assert_eq!(
      state.shell.destination,
      Destination::Detail("episode-1".to_owned())
    );
    assert_eq!(
      state
        .full
        .as_ref()
        .unwrap()
        .detail
        .data
        .requested_season_number,
      None
    );
  }
  fn episode(id: &str, season_number: i32) -> VideoLibraryItem {
    VideoLibraryItem {
      community_rating: None,
      episode_count: None,
      last_played_date: None,
      premiere_date: None,
      logo_image_id: None,
      id: id.to_owned(),
      name: "Episode".to_owned(),
      item_type: "Episode".to_owned(),
      production_year: None,
      runtime_seconds: Some(1_800.0),
      played: false,
      favorite: false,
      artwork_image_id: None,
      backdrop_image_id: None,
      series_poster_image_id: None,
      episode_thumb_image_id: None,
      series_thumb_image_id: None,
      series_backdrop_image_id: None,
      season_number: Some(season_number),
      episode_number: Some(1),
      series_id: Some("show-1".to_owned()),
      series_name: Some("Show".to_owned()),
      resume_position_seconds: None,
      played_percentage: None,
      overview: None,
      index_number_end: None,
      season_poster_image_id: None,
      end_year: None,
      series_continuing: false,
      unplayed_item_count: None,
    }
  }

  #[tokio::test]
  async fn hero_selection_and_visible_resume_cards_have_independent_keyboard_actions() {
    use iced::advanced::{renderer::Headless, widget};
    use iced::futures::StreamExt;
    use iced::{keyboard, mouse, Event, Font, Rectangle, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    struct FindControl {
      id: widget::Id,
      bounds: Option<Rectangle>,
      rail: Option<(Rectangle, iced::Vector)>,
      page: Option<Rectangle>,
      background: Option<Rectangle>,
      captions: Vec<Rectangle>,
      hero_text: Vec<Rectangle>,
      hero_controls: Vec<Rectangle>,
    }
    impl widget::Operation for FindControl {
      fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
      }
      fn container(
        &mut self,
        id: Option<&widget::Id>,
        bounds: Rectangle,
        _viewport: &iced::Rectangle,
      ) {
        if id == Some(&widget::Id::new("home-backdrop")) {
          self.background = Some(bounds);
        }
      }
      fn focusable(
        &mut self,
        id: Option<&widget::Id>,
        bounds: Rectangle,
        _state: &mut dyn widget::operation::Focusable,
      ) {
        if id == Some(&self.id) {
          self.bounds = Some(bounds);
        }
        if [
          "home-hero-play",
          "home-hero-details",
          "home-hero-rail-prev",
          "home-hero-rail-next",
        ]
        .iter()
        .any(|name| id == Some(&widget::Id::new(name)))
        {
          self.hero_controls.push(bounds);
        }
      }
      fn scrollable(
        &mut self,
        id: Option<&widget::Id>,
        bounds: Rectangle,
        _content: iced::Size,
        translation: iced::Vector,
        _state: &mut dyn widget::operation::Scrollable,
      ) {
        if id == Some(&widget::Id::new("home-hero-rail")) {
          self.rail = Some((bounds, translation));
        } else if id == Some(&widget::Id::new("home-page")) {
          self.page = Some(bounds);
          assert_eq!(translation.y, 0.0, "selection must not scroll the page");
        }
      }
      fn text(
        &mut self,
        _id: Option<&widget::Id>,
        bounds: Rectangle,
        state: &mut dyn iced::advanced::widget::operation::Text,
      ) {
        let text = state.text();
        let text = text.as_ref();
        if text.starts_with("A long series") || text == "S1:E1 - Episode A" {
          self.captions.push(bounds);
        }
        if text.starts_with("B long series") || text.contains("Episode B") {
          self.hero_text.push(bounds);
        }
      }
    }
    impl FindControl {
      fn new(id: &'static str) -> Self {
        Self {
          id: widget::Id::new(id),
          bounds: None,
          rail: None,
          page: None,
          background: None,
          captions: Vec::new(),
          hero_text: Vec::new(),
          hero_controls: Vec::new(),
        }
      }

      fn assert_selected_visible(&self) {
        let card = self.bounds.expect("selected rail control");
        let (rail, translation) = self.rail.expect("selection rail");
        let x = card.x - translation.x;
        assert!(
          x >= rail.x && x + card.width <= rail.x + rail.width,
          "selected card is clipped: {card:?}, rail {rail:?}, offset {translation:?}"
        );
        let page = self.page.expect("Home viewport");
        for control in &self.hero_controls {
          assert!(
            control.x >= page.x
              && control.y >= page.y
              && control.x + control.width <= page.x + page.width
              && control.y + control.height <= page.y + page.height,
            "Hero control outside the viewport: {control:?}, page {page:?}"
          );
        }
        for text in self
          .hero_text
          .iter()
          .filter(|text| text.y < rail.y + rail.height)
        {
          for control in self.hero_controls.iter().chain(std::iter::once(&rail)) {
            assert!(
              text.x + text.width <= control.x
                || text.x >= control.x + control.width
                || text.y + text.height <= control.y
                || text.y >= control.y + control.height,
              "Hero identification overlaps a control: {text:?}, control {control:?}"
            );
          }
        }
      }
    }

    async fn apply_widgets(
      task: Task<Message>,
      ui: &mut UserInterface<'_, Message, iced::Theme, iced::Renderer>,
      renderer: &iced::Renderer,
    ) {
      if let Some(mut stream) = iced_runtime::task::into_stream(task) {
        while let Some(action) = stream.next().await {
          if let iced_runtime::Action::Widget(mut operation) = action {
            loop {
              ui.operate(renderer, operation.as_mut());
              match operation.finish() {
                widget::operation::Outcome::Chain(next) => operation = next,
                _ => break,
              }
            }
          }
        }
      }
    }
    fn key(key: keyboard::key::Named) -> Event {
      Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(key),
        modified_key: keyboard::Key::Named(key),
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::NONE,
        text: None,
        repeat: false,
      })
    }
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings {
        font: Font::DEFAULT,
        text_size: 14.0.into(),
        line_height: fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    for (bounds, with_player, with_prompt) in [
      (Size::new(1024.0, 640.0), false, false),
      (Size::new(1024.0, 640.0), true, false),
      (Size::new(1024.0, 640.0), true, true),
      (Size::new(1760.0, 900.0), false, false),
      (Size::new(1760.0, 900.0), true, false),
      (Size::new(1760.0, 900.0), true, true),
    ] {
      let mut state = test_state();
      state.kernel.connection = ConnectionPhase::Connected;
      let backdrop_id = image_reference(&mut state, "backdrop-b");
      state.shell.window_size = bounds;
      state.playback.view.engine_available = true;
      let mut a = episode("a", 1);
      a.series_id = Some("series-a".to_owned());
      a.resume_position_seconds = Some(120.0);
      a.name = "Episode A".to_owned();
      a.series_name =
        Some("A long series title that must remain identifiable in a compact window".to_owned());
      let mut b = episode("b", 1);
      b.series_id = Some("series-b".to_owned());
      b.series_backdrop_image_id = Some(backdrop_id.clone());
      b.resume_position_seconds = Some(360.0);
      b.name = "Episode B".to_owned();
      b.series_name = Some("B long series title with many words that must not expand the selection card or cover the playback controls".to_owned());
      let mut candidates = vec![a];
      candidates.extend((0..8).map(|index| {
        let mut candidate = episode(&format!("filler-{index}"), 1);
        candidate.series_id = Some(format!("series-{index}"));
        candidate.resume_position_seconds = Some(120.0);
        candidate
      }));
      candidates.push(b);
      state
        .full
        .as_mut()
        .expect("Full mode")
        .home
        .data
        .settle_video_home(Ok(jellypilot_media_server::VideoHome {
          continue_watching: candidates,
          next_up: Vec::new(),
        }));
      if with_player {
        state.playback.view.now_playing = Some(jellypilot_mpv::playback_session::NowPlayingView {
          item: jellypilot_mpv::playback::NowPlayingItem {
            item_id: "another".to_owned(),
            title: "Another movie".to_owned(),
            item_type: "Movie".to_owned(),
            series_id: None,
            runtime_seconds: Some(2400.0),
            start_position_seconds: 0.0,
            play_method: "DirectPlay".to_owned(),
            original_language: None,
          },
          paused: false,
          position_seconds: 120.0,
          duration_seconds: Some(2400.0),
          volume: 85.0,
          muted: false,
        });
      }
      if with_prompt {
        state.playback.view.intro_prompt =
          Some(jellypilot_mpv::playback_session::IntroPromptView {
            kind: jellypilot_media_server::IntroSkipKind::Introduction,
          });
      }
      let window = iced::window::Id::unique();
      let mut ui = UserInterface::build(
        crate::app::view(&state, window),
        bounds,
        Cache::new(),
        &mut renderer,
      );
      let mut messages = Vec::new();
      update_ui(
        &mut ui,
        &mut renderer,
        &[key(keyboard::key::Named::Tab)],
        mouse::Cursor::Unavailable,
        &mut messages,
      );
      ui.operate(
        &renderer,
        &mut widget::operation::focusable::focus::<()>(widget::Id::new("home-hero-rail-card-b")),
      );
      update_ui(
        &mut ui,
        &mut renderer,
        &[key(keyboard::key::Named::Enter)],
        mouse::Cursor::Unavailable,
        &mut messages,
      );
      assert!(
        matches!(
          messages.as_slice(),
          [Message::Home(HomeMessage::HeroSelected(id))] if id == "b"
        ),
        "unexpected rail action: {messages:?}, window {bounds:?}, player {with_player}"
      );
      let selected = messages.pop().expect("selection action");
      let cache = ui.into_cache();
      let selection_task = update(&mut state, selected);
      assert_eq!(
        state
          .full
          .as_ref()
          .expect("Full mode")
          .home
          .data
          .featured_item()
          .map(|item| item.id.as_str()),
        Some("b"),
      );
      let mut ui = UserInterface::build(
        crate::app::view(&state, window),
        bounds,
        cache,
        &mut renderer,
      );
      apply_widgets(selection_task, &mut ui, &renderer).await;
      drop(crate::app::test_support::redraw_ui(&mut ui, &mut renderer));
      let mut selected_geometry = FindControl::new("home-hero-rail-card-b");
      ui.operate(&renderer, &mut selected_geometry);
      selected_geometry.assert_selected_visible();
      let mut before_artwork = FindControl::new("home-card-play-0-a");
      ui.operate(&renderer, &mut before_artwork);
      let resume_before_artwork = before_artwork.bounds.expect("resume before backdrop");

      // An uncached Backdrop settling must not reset the rail's scroll or focus.
      let cache = ui.into_cache();
      let (image_width, image_height) = if with_prompt {
        (9_u32, 16_u32)
      } else {
        (16, 9)
      };
      state.kernel.artwork_adapter.seed_raster_for_test(
        &backdrop_id,
        jellypilot_media_server::artwork::ArtworkSizeClass::Backdrop,
        jellypilot_media_server::artwork::ArtworkRaster::from_raw_for_test(
          image_width,
          image_height,
          [120, 180, 210, 255].repeat((image_width * image_height) as usize),
        ),
      );
      let epoch = state.full.as_ref().unwrap().home.artwork.epoch();
      drop(update(
        &mut state,
        Message::ImageObserved {
          surface: ArtworkSurface::Home,
          epoch,
          spec: ImageSpec {
            key: home::ArtworkPlacement::HeroBackdrop.key("b"),
            image_id: backdrop_id,
            size_class: jellypilot_media_server::artwork::ArtworkSizeClass::Backdrop,
            derived: Default::default(),
          },
          priority: Some(ImagePriority::Visible),
        },
      ));
      let mut ui = UserInterface::build(
        crate::app::view(&state, window),
        bounds,
        cache,
        &mut renderer,
      );
      drop(crate::app::test_support::redraw_ui(&mut ui, &mut renderer));
      let mut settled_geometry = FindControl::new("home-hero-rail-card-b");
      ui.operate(&renderer, &mut settled_geometry);
      settled_geometry.assert_selected_visible();
      ui.draw(
        &mut renderer,
        &iced::Theme::Dark,
        &iced::advanced::renderer::Style::default(),
        mouse::Cursor::Unavailable,
      );
      update_ui(
        &mut ui,
        &mut renderer,
        &[key(keyboard::key::Named::Enter)],
        mouse::Cursor::Unavailable,
        &mut messages,
      );
      assert!(
        matches!(messages.as_slice(),
          [Message::Home(HomeMessage::HeroSelected(id))] if id == "b"
        ),
        "artwork settlement must preserve selection focus"
      );
      messages.clear();
      let mut query = FindControl::new("home-card-play-0-a");
      ui.operate(&renderer, &mut query);
      let card = query.bounds.expect("independent resume control");
      let page = query.page.expect("Home viewport");
      assert_eq!(
        card, resume_before_artwork,
        "backdrop must not move the resume row"
      );
      let background = query.background.expect("ready backdrop");
      assert_eq!(background.x, page.x, "backdrop must start at the page edge");
      assert_eq!(background.y, page.y, "backdrop must start at the page top");
      assert_eq!(
        background.width, page.width,
        "backdrop must span the full page width"
      );
      assert!(
        (background.height / background.width - image_height as f32 / image_width as f32).abs()
          < 0.0001,
        "backdrop aspect changed: {background:?}, source {image_width}x{image_height}"
      );
      // The fixed Hero can put Continue Watching below the initial viewport.
      // Scroll as a user would before exercising its independent resume target.
      let scroll_y = (card.y + card.height - page.y - page.height + 80.0).max(0.0);
      ui.operate(
        &renderer,
        &mut widget::operation::scrollable::scroll_to::<()>(
          widget::Id::new("home-page"),
          iced::widget::scrollable::AbsoluteOffset {
            x: None,
            y: Some(scroll_y),
          },
          iced::advanced::widget::operation::Animation::Instant,
        ),
      );
      drop(crate::app::test_support::redraw_ui(&mut ui, &mut renderer));
      ui.operate(
        &renderer,
        &mut widget::operation::focusable::focus::<()>(query.id),
      );
      update_ui(
        &mut ui,
        &mut renderer,
        &[key(keyboard::key::Named::Enter)],
        mouse::Cursor::Unavailable,
        &mut messages,
      );
      assert!(matches!(
        messages.as_slice(),
        [Message::Playback(crate::app::message::PlaybackMessage::Intent(intent))]
          if matches!(intent.as_ref(), jellypilot_mpv::playback_session::PlaybackIntent::Start {
            item: Playable::Library(item),
            position: jellypilot_mpv::playback::PlaybackStartPosition::Resume,
            ..
          } if item.id == "a")
      ));
      messages.clear();
      let cursor = mouse::Cursor::Available(iced::Point::new(
        card.center_x(),
        card.y + card.height - 3.0 - scroll_y,
      ));
      update_ui(
        &mut ui,
        &mut renderer,
        &[
          Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
          Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ],
        cursor,
        &mut messages,
      );
      assert!(
        messages.iter().any(|message| matches!(
          message,
          Message::Playback(crate::app::message::PlaybackMessage::Intent(intent))
            if matches!(intent.as_ref(), jellypilot_mpv::playback_session::PlaybackIntent::Start {
              item: Playable::Library(item),
              position: jellypilot_mpv::playback::PlaybackStartPosition::Resume,
              ..
            } if item.id == "a")
        )),
        "the resume target's lower edge must not be clipped by the viewport or player bar"
      );
      assert!(!messages
        .iter()
        .any(|message| matches!(message, Message::Home(HomeMessage::HeroSelected(_)))));
    }
  }

  struct TestSettingsFile(PathBuf);

  impl Drop for TestSettingsFile {
    fn drop(&mut self) {
      let _ = fs::remove_file(&self.0);
    }
  }

  fn isolated_settings(name: &str) -> (SettingsStore, TestSettingsFile) {
    let path = std::env::temp_dir().join(format!(
      "jellypilot-iced-settings-{}-{name}.json",
      std::process::id()
    ));
    let _ = fs::remove_file(&path);
    (
      SettingsStore::for_test(path.clone()),
      TestSettingsFile(path),
    )
  }

  #[test]
  fn tv_launch_temporarily_expands_control_only_without_changing_saved_capability_or_session() {
    let (mut settings, _file) = isolated_settings("tv-control-only");
    settings.set_app_mode(AppMode::ControlOnly).unwrap();
    let mut state = test_state();
    state.kernel.settings = settings;
    state.full = None;
    state.shell.destination = Destination::NowPlaying;
    let session = state.kernel.request_gate.current_session();
    let controller_generation = state.playback.view.lifecycle.replacement_generation;
    drop(update(&mut state, Message::TvLaunch));
    assert!(state.tv_mode());
    assert_eq!(state.app_mode(), AppMode::Full);
    assert!(state.full.is_some());
    assert_eq!(
      state.kernel.settings.snapshot().app_mode(),
      AppMode::ControlOnly
    );
    assert_eq!(state.kernel.settings.snapshot().ui_mode(), UiMode::Desktop);
    assert_eq!(state.kernel.request_gate.current_session(), session);
    assert_eq!(
      state.playback.view.lifecycle.replacement_generation,
      controller_generation
    );

    drop(update(&mut state, Message::UiModeSelected(UiMode::Desktop)));
    assert!(!state.tv_mode());
    assert_eq!(state.app_mode(), AppMode::ControlOnly);
    assert!(state.full.is_none());
    assert_eq!(state.shell.destination, Destination::NowPlaying);
    assert_eq!(state.kernel.request_gate.current_session(), session);
  }

  #[test]
  fn tv_preference_failure_keeps_the_running_presentation_and_saved_capability() {
    let (mut settings, file) = isolated_settings("tv-save-failure");
    settings.set_app_mode(AppMode::ControlOnly).unwrap();
    fs::write(&file.0, "invalid JSON").unwrap();
    let mut state = test_state();
    state.kernel.settings = settings;
    state.full = None;
    drop(update(&mut state, Message::UiModeSelected(UiMode::Tv)));
    assert!(!state.tv_mode());
    assert!(state.full.is_none());
    assert_eq!(state.app_mode(), AppMode::ControlOnly);
    assert_eq!(
      state.kernel.active_toast.as_ref().unwrap().message.id(),
      "presentation-save-failed"
    );
    assert_eq!(fs::read_to_string(&file.0).unwrap(), "invalid JSON");
  }

  #[test]
  fn entering_tv_preserves_visible_playback_from_control_only_and_fullscreen_detail() {
    for control_only in [false, true] {
      let (mut settings, _file) = isolated_settings(if control_only {
        "tv-playing-control"
      } else {
        "tv-playing-detail"
      });
      if control_only {
        settings.set_app_mode(AppMode::ControlOnly).unwrap();
      }
      let mut state = test_state();
      state.kernel.settings = settings;
      state.playback.view.lifecycle.playback_active = true;
      state.shell.destination = if control_only {
        Destination::NowPlaying
      } else {
        Destination::Detail("movie".into())
      };
      state.shell.player_fullscreen = !control_only;
      if control_only {
        state.full = None;
      }
      let session = state.kernel.request_gate.current_session();
      drop(shell::apply_ui_mode(&mut state, UiMode::Tv));
      assert_eq!(state.shell.destination, Destination::NowPlaying);
      assert!(state.playback.view.lifecycle.playback_active);
      assert_eq!(state.kernel.request_gate.current_session(), session);
    }
  }

  #[test]
  fn tv_roundtrip_preserves_the_desktop_full_size_stashed_by_control_only() {
    let (mut settings, _file) = isolated_settings("tv-geometry");
    settings.set_app_mode(AppMode::ControlOnly).unwrap();
    let mut state = test_state();
    state.kernel.settings = settings;
    state.full = None;
    state.shell.window_id = Some(iced::window::Id::unique());
    state.shell.window_size = iced::Size::new(480.0, 760.0);
    let desktop = iced::Size::new(1400.0, 900.0);
    state.shell.full_window_size = Some(desktop);
    drop(shell::apply_ui_mode(&mut state, UiMode::Tv));
    state.shell.window_size = iced::Size::new(1920.0, 1080.0);
    drop(shell::apply_ui_mode(&mut state, UiMode::Desktop));
    assert_eq!(state.app_mode(), AppMode::ControlOnly);
    assert_eq!(state.shell.full_window_size, Some(desktop));
  }

  #[tokio::test]
  async fn second_instance_tv_launch_still_shows_the_window_with_an_account_modal() {
    use iced::futures::StreamExt;
    let mut state = test_state();
    drop(update(
      &mut state,
      Message::Account(accounts::Message::AddAccount),
    ));
    assert!(accounts::blocking_modal(&state.accounts));
    let session = state.kernel.request_gate.current_session();
    let task = update(&mut state, Message::TvLaunch);
    let mut stream = iced_runtime::task::into_stream(task).expect("activation remains scheduled");
    let mut show = false;
    while let Some(action) = stream.next().await {
      show |= matches!(
        action,
        iced_runtime::Action::Output(Message::Window(WindowMessage::ShowRequested(None)))
      );
    }
    assert!(show);
    assert!(!state.tv_mode());
    assert!(accounts::blocking_modal(&state.accounts));
    assert_eq!(state.kernel.request_gate.current_session(), session);
  }

  #[test]
  fn explicit_tv_selection_persists_without_replacing_full_browser_or_account() {
    let (settings, file) = isolated_settings("tv-persist");
    let mut state = test_state();
    state.kernel.settings = settings;
    state.full.as_mut().unwrap().browse.search_input = "retained search".into();
    let session = state.kernel.request_gate.current_session();
    drop(update(&mut state, Message::UiModeSelected(UiMode::Tv)));
    assert!(state.tv_mode());
    assert_eq!(
      state.full.as_ref().unwrap().browse.search_input,
      "retained search"
    );
    assert_eq!(state.kernel.request_gate.current_session(), session);
    let saved: Settings = serde_json::from_str(&fs::read_to_string(&file.0).unwrap()).unwrap();
    assert_eq!(saved.ui_mode(), UiMode::Tv);
    assert_eq!(saved.app_mode(), AppMode::Full);
  }

  #[test]
  fn tv_selection_does_not_adopt_an_external_app_mode_before_allocating_browse_state() {
    let (mut settings, file) = isolated_settings("tv-external-mode");
    settings.set_app_mode(AppMode::ControlOnly).unwrap();
    let mut state = test_state();
    state.kernel.settings = settings;
    state.full = None;
    state.shell.destination = Destination::NowPlaying;
    let mut external = SettingsStore::for_test(file.0.clone());
    external.set_app_mode(AppMode::Full).unwrap();
    drop(update(&mut state, Message::UiModeSelected(UiMode::Tv)));
    assert!(state.tv_mode());
    assert!(state.full.is_some());
    assert_eq!(
      state.kernel.settings.snapshot().app_mode(),
      AppMode::ControlOnly
    );
    let disk: Settings = serde_json::from_str(&fs::read_to_string(&file.0).unwrap()).unwrap();
    assert_eq!(disk.app_mode(), AppMode::Full);
    assert_eq!(disk.ui_mode(), UiMode::Tv);
  }

  #[test]
  fn tv_returns_to_source_after_playback_ends_but_waits_for_automatic_next() {
    let mut state = test_state();
    state.shell.ui_mode = UiMode::Tv;
    state.kernel.connection = ConnectionPhase::Connected;
    drop(shell::navigate(&mut state, Destination::NowPlaying));
    state.playback.view.lifecycle.retain_presentation = true;
    state.playback.view.lifecycle.replacing = true;
    state.playback.view.lifecycle.settled = false;
    drop(shell::reconcile_tv_playback(&mut state));
    assert_eq!(state.shell.destination, Destination::NowPlaying);

    state.playback.view.lifecycle.retain_presentation = false;
    state.playback.view.lifecycle.replacing = false;
    state.playback.view.lifecycle.settled = true;
    drop(shell::reconcile_tv_playback(&mut state));
    assert_eq!(state.shell.destination, Destination::Home);

    state.shell.destination = Destination::NowPlaying;
    state.shell.navigation_stack.clear();
    drop(shell::reconcile_tv_playback(&mut state));
    assert_eq!(state.shell.destination, Destination::Home);
  }

  #[test]
  fn language_selection_retranslates_retained_feedback_without_adopting_external_settings() {
    use jellypilot_core::locale::UiLanguage;

    let (mut settings, file) = isolated_settings("language-isolation");
    settings
      .set_ui_language(LanguagePreference::Fixed(UiLanguage::English))
      .unwrap();
    let mut external = SettingsStore::for_test(file.0.clone());
    external.set_app_mode(AppMode::ControlOnly).unwrap();
    external.set_mpv_path("/external/mpv".to_owned()).unwrap();
    external
      .set_ui_language(LanguagePreference::Fixed(UiLanguage::SimplifiedChinese))
      .unwrap();

    let mut state = active_intro_prompt_state();
    state.kernel.settings = settings;
    state.login.flow.quick_connect =
      crate::app::state::QuickConnectState::Waiting("731731".to_owned());
    *state.login.flow.password = "unsaved credential".to_owned();
    drop(state.kernel.show_toast(
      NoticeLevel::Error,
      UiText::new("player-playback-info-unavailable"),
    ));
    let toast = state.kernel.active_toast.clone().unwrap();
    let before_text = state.kernel.locale.message(&toast.message);
    let before_playback = state.playback.session.view();

    drop(update(
      &mut state,
      Message::UiLanguageSelected(LanguagePreference::Fixed(UiLanguage::SimplifiedChinese)),
    ));

    assert_eq!(
      state.kernel.locale,
      Localizer::new(UiLanguage::SimplifiedChinese)
    );
    assert_ne!(state.kernel.locale.message(&toast.message), before_text);
    assert_eq!(state.kernel.active_toast, Some(toast));
    assert_eq!(state.playback.session.view(), before_playback);
    assert_eq!(state.playback.view, before_playback);
    assert_eq!(
      state.login.flow.quick_connect,
      crate::app::state::QuickConnectState::Waiting("731731".to_owned())
    );
    assert_eq!(state.login.flow.password.as_str(), "unsaved credential");
    assert_eq!(state.app_mode(), AppMode::Full);
    assert!(state.full.is_some());
    assert_eq!(state.kernel.settings.snapshot().mpv_path(), None);
    let persisted: Settings = serde_json::from_str(&fs::read_to_string(&file.0).unwrap()).unwrap();
    assert_eq!(persisted.app_mode(), AppMode::ControlOnly);
    assert_eq!(persisted.mpv_path(), Some("/external/mpv"));
  }

  #[test]
  fn repeated_system_selection_resolves_again_even_when_preference_is_unchanged() {
    use jellypilot_core::locale::UiLanguage;

    let (settings, _file) = isolated_settings("language-system");
    let mut state = test_state();
    state.kernel.settings = settings;
    let current = Localizer::resolve(LanguagePreference::System);
    state.kernel.locale = if current == Localizer::default() {
      Localizer::new(UiLanguage::SimplifiedChinese)
    } else {
      Localizer::default()
    };
    drop(update(
      &mut state,
      Message::UiLanguageSelected(LanguagePreference::System),
    ));
    assert_eq!(state.kernel.locale, current);
    assert_eq!(
      state.kernel.settings.snapshot().ui_language(),
      LanguagePreference::System
    );
  }

  #[tokio::test]
  async fn failed_language_save_preserves_the_selected_preference_and_live_text() {
    use iced::advanced::{renderer::Headless, widget};
    use iced::{Font, Rectangle, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};
    use jellypilot_core::locale::UiLanguage;

    #[derive(Default)]
    struct VisibleText(Vec<String>);
    impl widget::Operation for VisibleText {
      fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
      }
      fn text(
        &mut self,
        _id: Option<&widget::Id>,
        _bounds: Rectangle,
        state: &mut dyn iced::advanced::widget::operation::Text,
      ) {
        let text = state.text();
        let text = text.as_ref();
        self.0.push(text.to_owned());
      }
    }

    let (mut settings, file) = isolated_settings("language-failure");
    let previous = LanguagePreference::Fixed(UiLanguage::English);
    settings.set_ui_language(previous).unwrap();
    fs::write(&file.0, "unreadable JSON").unwrap();
    let mut state = test_state();
    state.kernel.settings = settings;
    state.login.flow.error = Some(UiText::new("login-password-failed"));
    drop(update(
      &mut state,
      Message::UiLanguageSelected(LanguagePreference::Fixed(UiLanguage::SimplifiedChinese)),
    ));
    assert_eq!(state.kernel.locale, Localizer::default());
    assert_eq!(state.kernel.settings.snapshot().ui_language(), previous);
    assert!(matches!(
      state.kernel.active_toast,
      Some(crate::app::state::ToastNotice {
        level: NoticeLevel::Error,
        ..
      })
    ));
    assert_eq!(fs::read_to_string(&file.0).unwrap(), "unreadable JSON");

    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings {
        font: Font::DEFAULT,
        text_size: 14.0.into(),
        line_height: fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    for settings_open in [false, true] {
      state.shell.settings_open = settings_open;
      state.kernel.connection = if settings_open {
        ConnectionPhase::Connected
      } else {
        ConnectionPhase::SignedOut
      };
      let mut ui = UserInterface::build(
        crate::app::view(&state, iced::window::Id::unique()),
        Size::new(1600.0, 900.0),
        Cache::new(),
        &mut renderer,
      );
      let mut visible = VisibleText::default();
      ui.operate(&renderer, &mut visible);
      assert!(
        visible.0.contains(&state.t("language-save-failed")),
        "language save failure must be visible on the active surface"
      );
      if !settings_open {
        assert!(
          visible.0.contains(&state.t("login-password-failed")),
          "language feedback must not replace authentication feedback"
        );
      }
    }
  }

  #[tokio::test]
  async fn playback_suppresses_toasts_and_does_not_replay_them_after_exit() {
    use iced::advanced::{renderer::Headless, widget};
    use iced::{Font, Rectangle, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    #[derive(Default)]
    struct VisibleText(Vec<String>);
    impl widget::Operation for VisibleText {
      fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
      }
      fn text(
        &mut self,
        _id: Option<&widget::Id>,
        _bounds: Rectangle,
        state: &mut dyn iced::advanced::widget::operation::Text,
      ) {
        let text = state.text();
        let text = text.as_ref();
        self.0.push(text.to_owned());
      }
    }

    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings {
        font: Font::DEFAULT,
        text_size: 14.0.into(),
        line_height: fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let window = iced::window::Id::unique();
    let mut cache = Cache::new();
    let mut state = test_state();
    let warning = UiText::new("player-setup-incomplete");
    let error = UiText::new("language-save-failed");
    drop(
      state
        .kernel
        .show_toast(NoticeLevel::Warning, warning.clone()),
    );
    drop(crate::app::update(
      &mut state,
      Message::DismissNotice(u64::MAX),
    ));

    for phase in 0..5 {
      match phase {
        1 => state.playback = active_intro_prompt_state().playback,
        2 => {
          state.playback.view.now_playing.as_mut().unwrap().paused = true;
          state.shell.player_fullscreen = true;
          drop(state.kernel.show_toast(NoticeLevel::Error, error.clone()));
          drop(crate::app::update(
            &mut state,
            Message::DismissNotice(u64::MAX),
          ));
          assert!(state.kernel.active_toast.is_none());
          assert!(state.motion.toast.is_none());
          assert_eq!(state.kernel.notice, Some(error.clone()));
        }
        3 => {
          state.playback = test_state().playback;
          state.shell.player_fullscreen = false;
        }
        4 => drop(
          state
            .kernel
            .show_toast(NoticeLevel::Warning, warning.clone()),
        ),
        _ => {}
      }
      let mut ui = UserInterface::build(
        crate::app::view(&state, window),
        Size::new(1600.0, 900.0),
        cache,
        &mut renderer,
      );
      let mut visible = VisibleText::default();
      ui.operate(&renderer, &mut visible);
      assert_eq!(
        visible.0.contains(&state.kernel.locale.message(&warning)),
        phase == 0 || phase == 4,
        "warning visibility in phase {phase}"
      );
      assert!(
        !visible.0.contains(&state.kernel.locale.message(&error)),
        "playback errors must not pop up during playback or replay after exit"
      );
      cache = ui.into_cache();
    }
  }

  #[tokio::test]
  async fn toast_appearance_and_dismissal_preserve_login_input_focus() {
    use iced::advanced::{renderer::Headless, widget};
    use iced::{mouse, Event, Font, Rectangle, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    #[derive(Default)]
    struct InputProbe {
      input: Option<Rectangle>,
      focused: bool,
    }
    impl widget::Operation for InputProbe {
      fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
      }
      fn text_input(
        &mut self,
        _id: Option<&widget::Id>,
        bounds: Rectangle,
        _state: &mut dyn widget::operation::TextInput,
      ) {
        if self.input.is_none() {
          self.input = Some(bounds);
        }
      }
      fn focusable(
        &mut self,
        _id: Option<&widget::Id>,
        _bounds: Rectangle,
        state: &mut dyn widget::operation::Focusable,
      ) {
        self.focused |= state.is_focused();
      }
    }
    let mut state = test_state();
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings {
        font: Font::DEFAULT,
        text_size: 14.0.into(),
        line_height: fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let bounds = Size::new(1600.0, 900.0);
    let window = iced::window::Id::unique();
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      Cache::new(),
      &mut renderer,
    );
    let mut probe = InputProbe::default();
    ui.operate(&renderer, &mut probe);
    update_ui(
      &mut ui,
      &mut renderer,
      &[
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      mouse::Cursor::Available(probe.input.expect("login server input").center()),
      &mut Vec::new(),
    );
    let mut probe = InputProbe::default();
    ui.operate(&renderer, &mut probe);
    assert!(
      probe.focused,
      "the input must receive focus before feedback appears"
    );
    let mut cache = ui.into_cache();

    drop(
      state
        .kernel
        .show_toast(NoticeLevel::Error, UiText::new("language-save-failed")),
    );
    for visible in [true, false] {
      if !visible {
        let id = state.kernel.active_toast.as_ref().unwrap().id;
        drop(update(&mut state, Message::DismissNotice(id)));
      }
      let mut ui = UserInterface::build(
        crate::app::view(&state, window),
        bounds,
        cache,
        &mut renderer,
      );
      let mut probe = InputProbe::default();
      ui.operate(&renderer, &mut probe);
      assert!(
        probe.focused,
        "the active input must survive toast visibility={visible}"
      );
      cache = ui.into_cache();
    }
  }

  fn profile_key(name: &str) -> SavedProfileKey {
    let server_url = format!("https://{name}.example.test");
    let user_id = format!("{name}-user-id");
    SavedProfileKey::for_identity(MediaServerProvider::Jellyfin, &server_url, &user_id)
  }

  fn playback_snapshot(position: f64) -> PlaybackSnapshot {
    PlaybackSnapshot {
      tools: Default::default(),
      now_playing: Some(jellypilot_mpv::playback::NowPlayingItem {
        item_id: "episode-1".to_owned(),
        title: "Pilot".to_owned(),
        item_type: "Episode".to_owned(),
        series_id: Some("series-1".to_owned()),
        runtime_seconds: Some(1_800.0),
        start_position_seconds: 0.0,
        play_method: "Transcode".to_owned(),
        original_language: None,
      }),
      transport: jellypilot_mpv::PlayerState {
        connected: true,
        paused: false,
        muted: false,
        time_pos: position,
        duration: 1_800.0,
        volume: 75.0,
      },
    }
  }

  fn controller_effect(
    effects: Vec<PlaybackEffect>,
  ) -> (
    jellypilot_mpv::playback_session::EffectId,
    ControllerCommand,
  ) {
    let [PlaybackEffect::Controller(id, command)] = effects.as_slice() else {
      panic!("expected one controller effect");
    };
    (*id, command.clone())
  }

  pub(crate) fn active_intro_prompt_state() -> State {
    let mut state = test_state();
    let now = Instant::now();
    state.playback.session.handle(
      PlaybackInput::Event(Box::new(PlaybackEvent::EngineAvailability(true))),
      now,
    );
    let effects = state.playback.session.handle(
      PlaybackInput::Intent(Box::new(PlaybackIntent::Start {
        item: Playable::Library(episode("episode-1", 1)),
        position: jellypilot_mpv::playback::PlaybackStartPosition::Beginning,
        intro: IntroAvailability {
          mode: IntroSkipMode::Manual,
          skipper_available: true,
        },
        selection: Box::default(),
      })),
      now,
    );
    let (start_id, _) = controller_effect(effects.effects);
    let auxiliary = state.playback.session.handle(
      PlaybackInput::Event(Box::new(PlaybackEvent::ControllerSettled {
        id: start_id,
        settlement: ControllerSettlement::Started(Ok(PlaybackStartOutcome {
          playback: PlaybackOutcome {
            snapshot: playback_snapshot(0.0),
            warnings: Vec::new(),
          },
          tracks: Err(PlaybackError::TrackUnavailable),
        })),
      })),
      now,
    );
    let intro_id = auxiliary
      .effects
      .iter()
      .find_map(|effect| match effect {
        PlaybackEffect::FetchIntroRanges(id, _) => Some(*id),
        PlaybackEffect::Controller(_, _) | PlaybackEffect::LookupAdjacent(_, _) => None,
      })
      .expect("active intro playback should fetch ranges");
    state.playback.session.handle(
      PlaybackInput::Event(Box::new(PlaybackEvent::IntroRangesSettled {
        id: intro_id,
        result: Ok(vec![jellypilot_media_server::IntroSkipRange {
          kind: jellypilot_media_server::IntroSkipKind::Introduction,
          start_seconds: 10.0,
          end_seconds: 30.0,
        }]),
      })),
      now,
    );
    let (refresh_id, _) = controller_effect(
      state
        .playback
        .session
        .handle(PlaybackInput::Intent(Box::new(PlaybackIntent::Tick)), now)
        .effects,
    );
    let effects = state.playback.session.handle(
      PlaybackInput::Event(Box::new(PlaybackEvent::ControllerSettled {
        id: refresh_id,
        settlement: ControllerSettlement::Refreshed {
          outcome: PlaybackRefreshOutcome {
            snapshot: playback_snapshot(10.0),
            state: PlaybackRefreshState::Active,
            warnings: Vec::new(),
          },
          client_messages: Vec::new(),
        },
      })),
      now,
    );
    let (prompt_id, command) = controller_effect(effects.effects);
    assert!(matches!(command, ControllerCommand::IntroPrompt { .. }));
    state.playback.session.handle(
      PlaybackInput::Event(Box::new(PlaybackEvent::ControllerSettled {
        id: prompt_id,
        settlement: ControllerSettlement::OsdShown(Ok(())),
      })),
      now,
    );
    state.playback.view = state.playback.session.view();
    assert!(state.playback.view.intro_prompt.is_some());
    state
  }

  #[test]
  fn newer_notice_replaces_older_and_older_timeout_does_not_dismiss_newer() {
    let mut state = test_state();

    drop(state.kernel.show_toast(
      NoticeLevel::Warning,
      UiText::new("player-remote-connection-lost"),
    ));
    let older = state.kernel.active_toast.as_ref().unwrap().id;
    drop(
      state
        .kernel
        .show_toast(NoticeLevel::Error, UiText::new("player-mpv-control-failed")),
    );
    let newer = state.kernel.active_toast.as_ref().unwrap().id;

    drop(update(&mut state, Message::DismissNotice(older)));
    assert_eq!(
      state.kernel.active_toast.as_ref().map(|toast| toast.id),
      Some(newer)
    );

    drop(update(&mut state, Message::DismissNotice(newer)));
    assert!(state.kernel.active_toast.is_none());
  }

  #[tokio::test]
  async fn intro_mode_mutation_updates_the_active_playback_session() {
    use iced::futures::StreamExt;

    let (mut settings, _file) = isolated_settings("live-intro-mode");
    settings
      .set_intro_mode(jellypilot_core::config::IntroMode::Manual)
      .unwrap();
    let mut state = active_intro_prompt_state();
    state.kernel.settings = settings;
    state.settings.view =
      crate::app::state::SettingsState::from_settings(state.kernel.settings.snapshot());

    let task = update(
      &mut state,
      Message::Settings(SettingsMessage::IntroModeSelected(
        jellypilot_core::config::IntroMode::Automatic,
      )),
    );
    assert!(state.playback.view.intro_prompt.is_none());
    // Settle the prompt-clear command before asking the serialized controller
    // for its next observation.
    if let Some(mut actions) = iced_runtime::task::into_stream(task) {
      while let Some(action) = actions.next().await {
        if let iced_runtime::Action::Output(message) = action {
          drop(update(&mut state, message));
        }
      }
    }

    // The re-fed mode governs the next observation: inside the fetched range,
    // Automatic issues the skip seek instead of presenting the manual prompt.
    let now = Instant::now();
    let (refresh_id, _) = controller_effect(
      state
        .playback
        .session
        .handle(PlaybackInput::Intent(Box::new(PlaybackIntent::Tick)), now)
        .effects,
    );
    let effects = state.playback.session.handle(
      PlaybackInput::Event(Box::new(PlaybackEvent::ControllerSettled {
        id: refresh_id,
        settlement: ControllerSettlement::Refreshed {
          outcome: PlaybackRefreshOutcome {
            snapshot: playback_snapshot(15.0),
            state: PlaybackRefreshState::Active,
            warnings: Vec::new(),
          },
          client_messages: Vec::new(),
        },
      })),
      now,
    );
    let (_, command) = controller_effect(effects.effects);
    assert!(
      matches!(command, ControllerCommand::Seek(target) if target == 30.0),
      "the re-fed Automatic mode must drive the skip seek"
    );
    assert_eq!(
      state.kernel.settings.snapshot().intro_mode(),
      jellypilot_core::config::IntroMode::Automatic
    );
  }

  #[tokio::test]
  async fn account_disconnect_waits_for_both_cleanup_settlements_while_hidden() {
    use iced::advanced::subscription::into_recipes;
    use iced::futures::{stream, FutureExt, StreamExt};

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
    let mut state = test_state();
    state.shell.window_id = None;
    state.shell.images_visible = false;
    state.kernel.sdk.adopt_test_session(jellypilot_media_server::SavedSession {
        provider: MediaServerProvider::Jellyfin,
        server_url: "https://example.test".to_owned(),
        user_id: "user".to_owned(),
        user_name: "User".to_owned(),
        access_token: "test-token".to_owned(),
        server_name: None,
        device_id: None,
      });
    let profile = state.kernel.sdk.active_profile().unwrap();
    accounts::sync_activated(&mut state.kernel, &profile);
    let client = state.kernel.client.clone().unwrap();

    let task = update(
      &mut state,
      Message::Account(accounts::Message::Disconnect),
    );
    let mut operation = iced_runtime::task::into_stream(task).expect("SDK operation task");
    let mut events = stream::select_all(
      into_recipes(super::super::subscriptions::subscription(&state))
        .into_iter()
        .map(|recipe| recipe.stream(Box::pin(stream::pending()))),
    );
    let hook = loop {
      tokio::select! {
        action = operation.next() => panic!("account operation completed before teardown: {action:?}"),
        event = events.next() => if let Some(message @ Message::Account(accounts::Message::HandoffRequested(_))) = event {
          break message;
        },
      }
    };
    let mut cleanup = iced_runtime::task::into_stream(update(&mut state, hook)).unwrap();
    let mut playback_receipt = None;
    let mut remote_receipt = None;
    while playback_receipt.is_none() || remote_receipt.is_none() {
      match cleanup.next().await.expect("both physical teardown receipts") {
        iced_runtime::Action::Output(message @ Message::Account(accounts::Message::PlaybackHandoffSettled { .. })) => playback_receipt = Some(message),
        iced_runtime::Action::Output(message @ Message::Account(accounts::Message::RemoteHandoffSettled { .. })) => remote_receipt = Some(message),
        iced_runtime::Action::Output(message) => drop(update(&mut state, message)),
        _ => {},
      }
    }
    assert_eq!(state.kernel.connection, ConnectionPhase::Connected);
    assert!(Arc::ptr_eq(state.kernel.client.as_ref().unwrap(), &client));
    assert!(state.kernel.sdk.content_mutations_blocked());
    drop(update(
      &mut state,
      Message::ItemActions(super::super::item_actions::Message::WatchlistToggle(
        Box::new(episode("late-write", 1)),
      )),
    ));
    assert!(state.kernel.item_actions.pending("late-write").is_none());
    assert!(matches!(
      state.kernel.active_toast.as_ref().map(|toast| toast.level),
      Some(NoticeLevel::Warning)
    ));
    drop(update(&mut state, playback_receipt.unwrap()));
    assert_eq!(state.kernel.connection, ConnectionPhase::Connected);
    assert!(state.kernel.sdk.active_profile().is_some());
    assert!(operation.next().now_or_never().is_none());
    drop(update(&mut state, remote_receipt.unwrap()));
    loop {
      if let iced_runtime::Action::Output(message) = operation.next().await.expect("SDK completion") {
        let finished = matches!(message, Message::Account(accounts::Message::DisconnectFinished { .. }));
        drop(update(&mut state, message));
        if finished { break; }
      }
    }
    assert!(state.kernel.connection == ConnectionPhase::SignedOut);
    assert!(state.kernel.client.is_none());
    assert!(state.kernel.sdk.active_profile().is_none());
    assert!(!client.login().connection_state().connected);
    }).await.expect("account handoff must settle without a visible window");
  }

  #[tokio::test]
  async fn fullscreen_reconciliation_keeps_the_player_visible_while_pause_is_pending() {
    use iced::futures::StreamExt;

    let mut state = active_intro_prompt_state();
    let id = iced::window::Id::unique();
    state.shell.window_id = Some(id);
    state.shell.player_fullscreen = true;
    state.shell.images_visible = false;
    state.shell.pending_close = Some((id, 1));

    let task = update(
      &mut state,
      Message::Window(WindowMessage::FrameTick(Instant::now())),
    );
    if let Some(mut actions) = iced_runtime::task::into_stream(task) {
      while let Some(action) = actions.next().await {
        assert!(!matches!(
          action,
          iced_runtime::Action::Window(iced_runtime::window::Action::SetMode(
            _,
            iced::window::Mode::Windowed
          ))
        ));
      }
    }
    assert!(state.shell.player_fullscreen);
  }

  #[test]
  fn an_untracked_close_cannot_start_the_quit_handshake() {
    let mut state = test_state();
    let live = iced::window::Id::unique();
    state.shell.window_id = Some(live);

    drop(update(
      &mut state,
      Message::Window(WindowMessage::CloseRequested(iced::window::Id::unique())),
    ));

    assert!(!state.shell.quit_requested);
    assert!(!state.playback.view.quit_may_proceed);
    assert_eq!(state.shell.window_id, Some(live));
  }

  #[tokio::test]
  async fn a_stale_playback_show_cannot_reopen_a_closed_window() {
    use iced::futures::StreamExt;

    let mut state = test_state();
    state.kernel.tray = Some(crate::tray::Tray::stub());
    let id = iced::window::Id::unique();
    state.shell.window_id = Some(id);
    drop(update(
      &mut state,
      Message::Window(WindowMessage::CloseRequested(id)),
    ));

    let task = update(&mut state, Message::Window(WindowMessage::ShowForPlayback));
    if let Some(mut actions) = iced_runtime::task::into_stream(task) {
      while let Some(action) = actions.next().await {
        assert!(!matches!(
          action,
          iced_runtime::Action::Window(iced_runtime::window::Action::Open(..))
        ));
      }
    }
  }

  #[test]
  fn close_without_an_available_tray_uses_the_quit_cleanup_handshake() {
    let mut state = test_state();
    let id = iced::window::Id::unique();
    state.shell.window_id = Some(id);

    drop(update(
      &mut state,
      Message::Window(WindowMessage::CloseRequested(id)),
    ));

    assert!(state.shell.quit_requested);
    assert!(state.playback.view.quit_may_proceed);
  }

  #[test]
  fn close_with_tray_suspends_demand_and_show_restores_it() {
    let mut state = test_state();
    state.kernel.tray = Some(crate::tray::Tray::stub());
    let id = iced::window::Id::unique();
    state.shell.window_id = Some(id);
    state.shell.settings_open = true;

    drop(update(
      &mut state,
      Message::Window(WindowMessage::CloseRequested(id)),
    ));

    assert!(state.shell.window_id.is_none());
    assert!(!state.shell.images_visible);
    assert!(!state.shell.settings_open);
    assert!(!state.shell.quit_requested);
    assert!(!state.playback.artwork_enabled);
    assert!(state.full.is_some(), "the Full browser context is retained");

    // A second-instance activation opens a fresh window; admission restores
    // image demand without touching the retained browsing state.
    drop(update(
      &mut state,
      Message::Window(WindowMessage::ShowRequested(None)),
    ));
    let pending = state
      .shell
      .pending_window_id
      .expect("a new window open is pending");
    drop(update(
      &mut state,
      Message::Window(WindowMessage::ShowRequested(Some(pending))),
    ));
    assert_eq!(state.shell.window_id, Some(pending));
    assert!(state.shell.images_visible);
    assert!(state.playback.artwork_enabled);
  }

  #[test]
  fn saving_mpv_path_discovers_a_missing_playback_controller() {
    let (settings, _file) = isolated_settings("discover-mpv-path");
    let mut state = test_state();
    state.kernel.settings = settings;
    state.settings.view =
      crate::app::state::SettingsState::from_settings(state.kernel.settings.snapshot());
    state.kernel.client = Some(Arc::new(JellyfinClient::new()));
    state.settings.view.mpv_path_input = std::env::current_exe()
      .expect("test executable path should resolve")
      .to_string_lossy()
      .into_owned();

    let task = update(&mut state, Message::Settings(SettingsMessage::SaveMpvPath));

    assert_eq!(task.units(), 0);
    assert!(state.playback.controller.is_some());
    assert!(state.playback.view.engine_available);
    assert!(state.playback.notice.is_none());
  }

  #[test]
  fn escape_and_closing_settings_modal_both_clear_shortcut_capture() {
    let mut state = test_state();
    state.shell.settings_open = true;
    state.settings.view.shortcut_capture = Some(jellypilot_core::config::ShortcutKind::Next);

    drop(update(
      &mut state,
      Message::Settings(SettingsMessage::CancelShortcutCapture),
    ));
    assert!(state.settings.view.shortcut_capture.is_none());

    state.settings.view.shortcut_capture = Some(jellypilot_core::config::ShortcutKind::Previous);
    drop(update(
      &mut state,
      Message::Settings(SettingsMessage::Close),
    ));
    assert!(!state.shell.settings_open);
    assert!(state.settings.view.shortcut_capture.is_none());
  }

  #[test]
  fn sign_out_does_not_remove_credentials_when_the_saved_profile_summary_is_missing() {
    let key = profile_key("active");
    let mut disconnect = test_state();
    disconnect.kernel.connection = ConnectionPhase::Connected;
    disconnect.kernel.active_profile = Some(key.clone());

    drop(update(
      &mut disconnect,
      Message::Account(accounts::Message::Disconnect),
    ));

    assert!(disconnect.login.flow.busy_profile.is_none());

    let mut sign_out = test_state();
    sign_out.kernel.connection = ConnectionPhase::Connected;
    sign_out.kernel.active_profile = Some(key.clone());
    drop(update(
      &mut sign_out,
      Message::Account(accounts::Message::AskSignOut(key.clone())),
    ));

    assert!(sign_out.login.flow.busy_profile.is_none());
    assert!(accounts::view(&sign_out).error.is_some());
    assert_eq!(sign_out.kernel.active_profile.as_ref(), Some(&key));
    assert_eq!(sign_out.kernel.connection, ConnectionPhase::Connected);
  }

  #[test]
  fn login_failures_feed_the_sanitized_diagnostics_buffer() {
    let mut state = test_state();
    let revision = state.login.flow.profiles_revision;

    drop(update(
      &mut state,
      Message::Login(LoginMessage::ProfilesLoaded {
        revision,
        result: Err(AuthStorageError::Corrupt.into()),
      }),
    ));

    assert!(state.kernel.diagnostics.rows().any(|event| {
      event.level == DiagnosticLevel::Error && event.category == DiagnosticCategory::Auth
    }));
  }

  #[test]
  fn image_bursts_record_one_event_only_when_the_aggregate_is_flushed() {
    let mut state = test_state();
    let image_id = image_reference(&mut state, "shared");
    state.shell.destination = Destination::Search("images".into());
    state.kernel.artwork_adapter.seed_raster_for_test(
      &image_id,
      jellypilot_media_server::artwork::ArtworkSizeClass::Card,
      jellypilot_media_server::artwork::ArtworkRaster::from_raw_for_test(1, 1, vec![1, 2, 3, 255]),
    );
    observe_browse_image(&mut state, "one", &image_id);
    observe_browse_image(&mut state, "two", &image_id);
    assert!(!state
      .kernel
      .diagnostics
      .rows()
      .any(|event| event.category == DiagnosticCategory::Artwork));
    drop(update(&mut state, Message::ArtworkSummaryReady));
    drop(update(&mut state, Message::ArtworkSummaryReady));
    assert_eq!(
      state
        .kernel
        .diagnostics
        .rows()
        .filter(|event| event.category == DiagnosticCategory::Artwork)
        .count(),
      1
    );
  }

  #[test]
  fn disappearing_image_revocation_survives_metadata_retention_and_allows_reentry() {
    let mut state = test_state();
    let image_id = image_reference(&mut state, "retained");
    state.shell.destination = Destination::Search("images".into());
    let spec = ImageSpec {
      key: "card".into(),
      image_id: image_id.clone(),
      size_class: jellypilot_media_server::artwork::ArtworkSizeClass::Card,
      derived: Default::default(),
    };
    state.kernel.artwork_adapter.seed_raster_for_test(
      &image_id,
      spec.size_class,
      jellypilot_media_server::artwork::ArtworkRaster::from_raw_for_test(1, 1, vec![1, 2, 3, 255]),
    );
    observe_browse_image(&mut state, "card", &image_id);
    let images = &mut state.full.as_mut().unwrap().browse.artwork;
    let epoch = images.epoch();
    // A failed refresh may retain its data while replacing all cards with an
    // error surface. Its last rendered marker still owns the final revocation.
    images.retain(std::slice::from_ref(&spec));
    drop(update(
      &mut state,
      Message::ImageObserved {
        surface: ArtworkSurface::Browse,
        epoch,
        spec,
        priority: None,
      },
    ));
    assert!(state
      .full
      .as_ref()
      .unwrap()
      .browse
      .artwork
      .get("card")
      .is_none());
    observe_browse_image(&mut state, "card", &image_id);
    assert!(state
      .full
      .as_ref()
      .unwrap()
      .browse
      .artwork
      .get("card")
      .unwrap()
      .handle()
      .is_some());
  }

  #[tokio::test]
  async fn browse_scrolling_with_cached_images_settles_before_redraw_retry_limit() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, Event, Font, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut state = test_state();
    let mut fixture = crate::app::test_support::BrowseFixture::new();
    crate::app::test_support::activate_sdk_fixture(&mut state.kernel, &fixture);
    state.kernel.connection = ConnectionPhase::Connected;
    state
      .shell
      .navigate_to(Destination::Search("scroll regression".into()));
    let source = shell::browse_source(&state).unwrap();
    let browse = &mut state.full.as_mut().unwrap().browse;
    drop(browse::start(browse, &mut state.kernel, Some(source)));
    let session = browse.session.clone().unwrap();
    fixture
      .settle_session(&session, |_| crate::app::test_support::FixtureReply::Page {
        total: 240,
        artwork: true,
      })
      .await;
    session.set_display_range(0, 240).unwrap();
    fixture
      .settle_session(&session, |_| crate::app::test_support::FixtureReply::Page {
        total: 240,
        artwork: true,
      })
      .await;
    drop(browse::sync_snapshot(browse, &mut state.kernel));
    let image_id = {
      let LibraryBrowseView::Ready { visible_items, .. } = &browse.view else {
        panic!("fixture pages must ready the view");
      };
      visible_items
        .iter()
        .find_map(|slot| slot.item.as_ref()?.artwork_image_id.clone())
        .expect("fixture items carry artwork")
    };
    state.kernel.artwork_adapter.seed_raster_for_test(
      &image_id,
      jellypilot_media_server::artwork::ArtworkSizeClass::Card,
      jellypilot_media_server::artwork::ArtworkRaster::from_raw_for_test(2, 3, vec![255; 24]),
    );
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings {
        font: Font::DEFAULT,
        text_size: 14.0.into(),
        line_height: fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    )
    .await
    .unwrap();
    // Fractional card sizes expose demand-boundary crossings where a placeholder
    // that fills the copy area can repeatedly admit and revoke the same image.
    let bounds = Size::new(1349.0, 731.0);
    state.shell.window_size = bounds;
    let window = iced::window::Id::unique();
    let cursor = mouse::Cursor::Available(Point::new(800.0, 450.0));
    let mut cache = Cache::new();
    for frame in 0..80 {
      if frame > 0 {
        let mut ui = UserInterface::build(
          crate::app::view(&state, window),
          bounds,
          cache,
          &mut renderer,
        );
        let mut bus = iced::advanced::shell::Bus::new();
        ui.update(
          &iced::window::Headless,
          &iced::advanced::shell::Waker::noop(),
          &[Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -100.0 },
          })],
          cursor,
          &mut renderer,
          &mut bus,
        );
        cache = ui.into_cache();
        for (message, _) in bus.drain() {
          drop(update(&mut state, message));
        }
      }
      let redraw = Event::Window(iced::window::Event::RedrawRequested(Instant::now()));
      for pass in 0..3 {
        let mut ui = UserInterface::build(
          crate::app::view(&state, window),
          bounds,
          cache,
          &mut renderer,
        );
        let mut bus = iced::advanced::shell::Bus::new();
        let (ui_state, _) = ui.update(
          &iced::window::Headless,
          &iced::advanced::shell::Waker::noop(),
          std::slice::from_ref(&redraw),
          cursor,
          &mut renderer,
          &mut bus,
        );
        cache = ui.into_cache();
        let messages = bus.drain().map(|(message, _)| message).collect::<Vec<_>>();
        let unstable = !messages.is_empty()
          || matches!(
            ui_state,
            iced_runtime::user_interface::State::Outdated
              | iced_runtime::user_interface::State::Updated {
                change: iced_runtime::user_interface::Change::Layout,
                ..
              }
          );
        assert!(
          !unstable || pass < 2,
          "redraw retry limit at frame {frame}, pass {pass}: {messages:?}",
        );
        for message in messages {
          drop(update(&mut state, message));
        }
        if !unstable {
          break;
        }
      }
    }
  }

  #[tokio::test]
  async fn back_restores_search_results_viewport_and_cached_artwork() {
    use crate::app::test_support::{drain_state_task, BrowseFixture, FixtureReply};

    let mut state = test_state();
    let mut fixture = BrowseFixture::new();
    crate::app::test_support::activate_sdk_fixture(&mut state.kernel, &fixture);
    state.kernel.connection = ConnectionPhase::Connected;
    let destination = Destination::Search("original query".to_owned());
    state.shell.navigate_to(destination.clone());
    let source = shell::browse_source(&state).expect("search source");
    let task = browse::start(
      &mut state.full.as_mut().unwrap().browse,
      &mut state.kernel,
      Some(source),
    );
    drain_state_task(&mut state, &mut fixture, task, &mut |_| {
      FixtureReply::Page {
        total: 24,
        artwork: true,
      }
    })
    .await;
    let (first_id, image_id) = {
      let browse = &state.full.as_ref().unwrap().browse;
      let LibraryBrowseView::Ready { visible_items, .. } = &browse.view else {
        panic!("fixture page must ready the view");
      };
      let item = visible_items[0].item.as_ref().expect("fixture item");
      (
        item.id.clone(),
        item.artwork_image_id.clone().expect("fixture artwork"),
      )
    };
    {
      let browse = &mut state.full.as_mut().unwrap().browse;
      browse.viewport.offset_y = 500.0;
      browse.search_input = "original query".to_owned();
    }
    state.kernel.artwork_adapter.seed_raster_for_test(
      &image_id,
      jellypilot_media_server::artwork::ArtworkSizeClass::Card,
      jellypilot_media_server::artwork::ArtworkRaster::from_raw_for_test(1, 1, vec![1, 2, 3, 4]),
    );

    drop(shell::open_detail(&mut state, episode("detail-item", 1)));
    // Visiting a second result set must not overwrite the earlier history entry.
    drop(shell::navigate(
      &mut state,
      Destination::Search("second query".to_owned()),
    ));
    drop(shell::navigate_back(&mut state));
    drop(shell::navigate_back(&mut state));
    drop(update(
      &mut state,
      Message::Browse(BrowseMessage::SearchInputChanged("third query".to_owned())),
    ));
    drop(update(
      &mut state,
      Message::Browse(BrowseMessage::SearchSubmitted),
    ));
    drop(shell::navigate_back(&mut state));
    observe_browse_image(&mut state, &first_id, &image_id);

    assert_eq!(state.shell.destination, destination);
    let browse = &state.full.as_ref().unwrap().browse;
    assert_eq!(browse.search_input, "original query");
    assert_eq!(browse.viewport.offset_y, 500.0);
    let LibraryBrowseView::Ready { visible_items, .. } = &browse.view else {
      panic!("back must show cached results without entering Loading");
    };
    assert_eq!(visible_items[0].item.as_ref().unwrap().id, first_id);
    let cell = browse.artwork.get(&first_id).expect("restored poster");
    assert!(cell.handle().is_some());
  }

  #[tokio::test]
  async fn reselecting_active_played_filter_keeps_loaded_artwork() {
    use crate::app::test_support::{drain_state_task, BrowseFixture, FixtureReply};

    let mut state = test_state();
    let mut fixture = BrowseFixture::new();
    crate::app::test_support::activate_sdk_fixture(&mut state.kernel, &fixture);
    state.kernel.connection = ConnectionPhase::Connected;
    state.full.as_mut().unwrap().home.data.shortcuts =
      jellypilot_core::LoadState::Ready(vec![jellypilot_media_server::VideoLibraryShortcut {
        id: "movies".to_owned(),
        name: "Movies".to_owned(),
        collection_type: "movies".to_owned(),
        item_count: Some(1),
        artwork_image_id: None,
      }]);
    state.shell.destination = Destination::Library {
      library_id: "movies".to_owned(),
      collection_type: "movies".to_owned(),
    };

    // Drive the real start path so the Ready view comes from a settled page.
    let source = shell::browse_source(&state).expect("library source resolves");
    let task = browse::start(
      &mut state.full.as_mut().unwrap().browse,
      &mut state.kernel,
      Some(source),
    );
    drain_state_task(&mut state, &mut fixture, task, &mut |_| {
      FixtureReply::Page {
        total: 1,
        artwork: true,
      }
    })
    .await;
    let (item_id, image_id) = {
      let browse = &state.full.as_ref().unwrap().browse;
      let LibraryBrowseView::Ready { visible_items, .. } = &browse.view else {
        panic!("fixture page must ready the view");
      };
      let item = visible_items[0].item.as_ref().expect("fixture item");
      (
        item.id.clone(),
        item.artwork_image_id.clone().expect("fixture artwork"),
      )
    };
    // Data settlement retains candidates; geometry admits the cached image.
    state.kernel.artwork_adapter.seed_raster_for_test(
      &image_id,
      jellypilot_media_server::artwork::ArtworkSizeClass::Card,
      jellypilot_media_server::artwork::ArtworkRaster::from_raw_for_test(1, 1, vec![1, 2, 3, 4]),
    );

    observe_browse_image(&mut state, &item_id, &image_id);
    assert_eq!(
      state
        .full
        .as_ref()
        .unwrap()
        .browse
        .artwork
        .get(&item_id)
        .map(|cell| cell.state),
      Some(ImageStatus::Ready)
    );

    // `All` is the default played filter: this click changes nothing, so the
    // reconfigure emits no page request and no settlement will re-drive
    // artwork preparation.
    drop(update(
      &mut state,
      Message::Browse(BrowseMessage::PlayedFilterChanged(
        jellypilot_media_server::VideoLibraryPlayedFilter::All,
      )),
    ));

    let browse = &state.full.as_ref().unwrap().browse;
    assert!(
      matches!(browse.view, LibraryBrowseView::Ready { .. }),
      "no-op reconfigure must keep the settled grid view"
    );
    let cell = browse
      .artwork
      .get(&item_id)
      .expect("reselecting the active filter must not drop artwork cells");
    assert_eq!(cell.state, ImageStatus::Ready);
    assert!(cell.handle().is_some());
  }
  #[test]
  fn search_draft_and_escape_do_not_replace_submitted_results() {
    let mut state = test_state();
    state.shell.destination = Destination::Search("submitted title".to_owned());
    drop(update(
      &mut state,
      Message::Browse(BrowseMessage::SearchInputChanged("new draft".to_owned())),
    ));
    assert_eq!(
      state.shell.destination,
      Destination::Search("submitted title".to_owned())
    );
    state.shell.compact_search_open = true;
    drop(update(
      &mut state,
      Message::Shell(super::super::message::ShellMessage::ClearSearch),
    ));
    assert!(state.full.as_ref().unwrap().browse.search_input.is_empty());
    assert!(!state.shell.compact_search_open);
    assert_eq!(
      state.shell.destination,
      Destination::Search("submitted title".to_owned())
    );
    drop(update(
      &mut state,
      Message::Browse(BrowseMessage::SearchSubmitted),
    ));
    assert_eq!(
      state.shell.destination,
      Destination::Search("submitted title".to_owned())
    );
  }

  #[test]
  fn control_only_mode_rejects_library_browser_navigation() {
    let mut state = test_state();
    let (mut settings, _guard) = isolated_settings("app-mode-guard");
    settings
      .set_app_mode(jellypilot_core::config::AppMode::ControlOnly)
      .unwrap();
    state.kernel.settings = settings;
    state.full = None;
    state.shell.destination = Destination::NowPlaying;

    drop(update(
      &mut state,
      Message::Home(HomeMessage::Navigate(Destination::Library {
        library_id: "movies".to_owned(),
        collection_type: "movies".to_owned(),
      })),
    ));
    assert_eq!(state.shell.destination, Destination::NowPlaying);

    // The browser composition is absent in Control-Only, so stale input is
    // not retained or routed.
    drop(update(
      &mut state,
      Message::Browse(BrowseMessage::SearchSubmitted),
    ));
    assert_eq!(state.shell.destination, Destination::NowPlaying);

    drop(update(
      &mut state,
      Message::OpenDetail(Box::new(episode("movie-1", 1))),
    ));
    assert_eq!(state.shell.destination, Destination::NowPlaying);

    // Now Playing is the root; Settings modal opens over it.
    drop(update(&mut state, Message::Settings(SettingsMessage::Open)));
    assert!(state.shell.settings_open);
    assert_eq!(state.shell.destination, Destination::NowPlaying);
    drop(update(
      &mut state,
      Message::Settings(SettingsMessage::Close),
    ));
    assert!(!state.shell.settings_open);
    assert_eq!(state.shell.destination, Destination::NowPlaying);
  }

  #[test]
  fn entering_control_only_closes_settings_modal() {
    let mut state = test_state();
    state.shell.settings_open = true;
    drop(shell::apply_app_mode(
      &mut state,
      jellypilot_core::config::AppMode::ControlOnly,
    ));
    assert!(!state.shell.settings_open);
    assert_eq!(state.shell.destination, Destination::NowPlaying);
  }

  #[tokio::test]
  async fn entering_control_only_cancels_browse_and_resets_library_surfaces() {
    use crate::app::test_support::{activate_sdk_fixture, BrowseFixture};

    let mut state = test_state();
    let mut fixture = BrowseFixture::new();
    activate_sdk_fixture(&mut state.kernel, &fixture);
    state.kernel.connection = ConnectionPhase::Connected;
    state.shell.window_size = iced::Size::new(1440.0, 810.0);
    state.shell.destination = Destination::Library {
      library_id: "movies".to_owned(),
      collection_type: "movies".to_owned(),
    };
    state.full.as_mut().unwrap().home.data.shortcuts =
      jellypilot_core::LoadState::Ready(vec![jellypilot_media_server::VideoLibraryShortcut {
        id: "movies".to_owned(),
        name: "Movies".to_owned(),
        collection_type: "movies".to_owned(),
        item_count: Some(1),
        artwork_image_id: None,
      }]);
    let source = shell::browse_source(&state).unwrap();
    drop(browse::start(
      &mut state.full.as_mut().unwrap().browse,
      &mut state.kernel,
      Some(source),
    ));
    let request = fixture.receive_request().await;
    let session = state.full.as_ref().unwrap().browse.session.clone().unwrap();

    drop(shell::apply_app_mode(
      &mut state,
      jellypilot_core::config::AppMode::ControlOnly,
    ));

    assert!(matches!(
      session.snapshot(),
      Err(jellypilot_sdk::SdkError::Closed)
    ));
    drop(request);
    assert_eq!(state.shell.destination, Destination::NowPlaying);
    assert!(state.shell.navigation_stack.is_empty());
    assert!(state.full.is_none());
  }

  #[test]
  fn entering_full_restores_home_and_consumes_the_stashed_size() {
    let mut state = test_state();
    state.shell.destination = Destination::NowPlaying;
    state.shell.window_id = Some(iced::window::Id::unique());
    state.shell.full_window_size = Some(iced::Size::new(1280.0, 800.0));

    drop(shell::apply_app_mode(
      &mut state,
      jellypilot_core::config::AppMode::Full,
    ));

    assert_eq!(state.shell.destination, Destination::Home);
    assert!(state.shell.navigation_stack.is_empty());
    assert_eq!(state.shell.full_window_size, None);
  }

  #[tokio::test]
  async fn settings_modal_preserves_home_scroll_after_open_and_close() {
    use iced::advanced::{renderer::Headless, widget};
    use iced_runtime::user_interface::{Cache, UserInterface};

    #[derive(Default)]
    struct PageScroll {
      set: Option<f32>,
      observed: Option<f32>,
    }
    impl widget::Operation for PageScroll {
      fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
      }
      fn scrollable(
        &mut self,
        id: Option<&widget::Id>,
        _bounds: iced::Rectangle,
        _content: iced::Size,
        translation: iced::Vector,
        scroll: &mut dyn widget::operation::Scrollable,
      ) {
        if id == Some(&widget::Id::new("home-page-loading")) {
          self.observed = Some(translation.y);
          if let Some(y) = self.set {
            scroll.scroll_to(
              widget::operation::scrollable::AbsoluteOffset {
                x: None,
                y: Some(y),
              },
              widget::operation::Animation::Instant,
              _bounds,
              _content,
            );
          }
        }
      }
    }

    let mut state = test_state();
    state.kernel.connection = ConnectionPhase::Connected;
    state.full.as_mut().expect("full UI").home.data.begin_load();
    let bounds = iced::Size::new(1400.0, 600.0);
    state.shell.window_size = bounds;
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings {
        font: iced::Font::DEFAULT,
        text_size: 14.0.into(),
        line_height: fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let window = iced::window::Id::unique();
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      Cache::new(),
      &mut renderer,
    );
    ui.operate(
      &renderer,
      &mut PageScroll {
        set: Some(120.0),
        observed: None,
      },
    );
    drop(crate::app::test_support::redraw_ui(&mut ui, &mut renderer));
    let mut before = PageScroll::default();
    ui.operate(&renderer, &mut before);
    assert_eq!(before.observed, Some(120.0));
    let cache = ui.into_cache();
    drop(update(&mut state, Message::Settings(SettingsMessage::Open)));
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      cache,
      &mut renderer,
    );
    let mut obscured = PageScroll::default();
    ui.operate(&renderer, &mut obscured);
    assert_eq!(
      obscured.observed, None,
      "background stays excluded from operations"
    );
    let cache = ui.into_cache();
    drop(update(
      &mut state,
      Message::Settings(SettingsMessage::Close),
    ));
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      cache,
      &mut renderer,
    );
    drop(crate::app::test_support::redraw_ui(&mut ui, &mut renderer));
    let mut after = PageScroll::default();
    ui.operate(&renderer, &mut after);
    assert_eq!(after.observed, before.observed);
    let cache = ui.into_cache();
    state.playback = active_intro_prompt_state().playback;
    state.shell.window_id = Some(window);
    drop(shell::toggle_player_fullscreen(&mut state));
    assert!(state.shell.player_fullscreen);
    let fullscreen_bounds = iced::Size::new(1920.0, 1080.0);
    drop(update(
      &mut state,
      Message::Window(WindowMessage::Resized(window, fullscreen_bounds)),
    ));
    let ui = UserInterface::build(
      crate::app::view(&state, window),
      fullscreen_bounds,
      cache,
      &mut renderer,
    );
    let cache = ui.into_cache();
    drop(update(
      &mut state,
      Message::Shell(crate::app::message::ShellMessage::ExitPlayerFullscreen),
    ));
    assert!(!state.shell.player_fullscreen);
    assert_eq!(state.shell.window_size, bounds);
    let mut ui = UserInterface::build(
      crate::app::view(&state, window),
      bounds,
      cache,
      &mut renderer,
    );
    let mut restored = PageScroll::default();
    ui.operate(&renderer, &mut restored);
    assert_eq!(
      restored.observed, before.observed,
      "fullscreen must preserve browser scroll"
    );
  }

  #[tokio::test]
  async fn backdrop_click_dismisses_only_the_top_modal_and_never_the_dialog_body() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings {
        font: iced::Font::DEFAULT,
        text_size: 14.0.into(),
        line_height: fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    for kind in [
      "settings",
      "add-account",
      "confirmation",
      "compact-settings",
      "control-only-settings",
    ] {
      let mut state = test_state();
      let (mut settings, _guard) = isolated_settings("modal-dismissal");
      if kind == "control-only-settings" {
        settings
          .set_app_mode(jellypilot_core::config::AppMode::ControlOnly)
          .unwrap();
        state.full = None;
        state.shell.destination = Destination::NowPlaying;
      }
      state.kernel.settings = settings;
      state.kernel.connection = ConnectionPhase::Connected;
      let bounds = if kind == "control-only-settings" {
        jellypilot_core::window_geometry::CONTROL_ONLY_SIZE.into()
      } else if kind == "compact-settings" {
        Size::new(600.0, 600.0)
      } else {
        Size::new(1400.0, 900.0)
      };
      state.shell.window_size = bounds;
      state.shell.settings_open = true;
      if kind == "add-account" {
        drop(update(
          &mut state,
          Message::Account(accounts::Message::AddAccount),
        ));
      } else if kind == "confirmation" {
        drop(accounts::update(
          &mut state.accounts,
          &mut state.login.flow,
          &mut state.kernel,
          accounts::RuntimeFacts {
            quit_requested: false,
            playback_active: true,
          },
          accounts::Message::Disconnect,
        ));
      }
      let mut ui = UserInterface::build(
        crate::app::view(&state, iced::window::Id::unique()),
        bounds,
        Cache::new(),
        &mut renderer,
      );
      let dismisses = |message: &Message| {
        matches!(
          message,
          Message::Settings(SettingsMessage::Close)
            | Message::Account(
              accounts::Message::CloseAddAccount | accounts::Message::CancelConfirmation
            )
        )
      };
      let mut messages = Vec::new();
      update_ui(
        &mut ui,
        &mut renderer,
        &[
          Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
          Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ],
        mouse::Cursor::Available(Point::new(bounds.width / 2.0, bounds.height / 2.0)),
        &mut messages,
      );
      assert!(!messages.iter().any(dismisses), "dialog interior: {kind}");
      messages.clear();
      update_ui(
        &mut ui,
        &mut renderer,
        &[
          Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
          Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right)),
        ],
        mouse::Cursor::Available(Point::new(5.0, 5.0)),
        &mut messages,
      );
      assert!(!messages.iter().any(dismisses), "secondary click: {kind}");
      messages.clear();
      let inside = Point::new(bounds.width / 2.0, bounds.height / 2.0);
      update_ui(
        &mut ui,
        &mut renderer,
        &[
          Event::Touch(iced::touch::Event::FingerPressed {
            id: iced::touch::Finger(1),
            position: inside,
          }),
          Event::Touch(iced::touch::Event::FingerLifted {
            id: iced::touch::Finger(1),
            position: inside,
          }),
        ],
        mouse::Cursor::Available(inside),
        &mut messages,
      );
      assert!(
        !messages.iter().any(dismisses),
        "touch inside dialog: {kind}"
      );
      messages.clear();
      let outside = Point::new(5.0, 5.0);
      update_ui(
        &mut ui,
        &mut renderer,
        &[
          Event::Touch(iced::touch::Event::FingerPressed {
            id: iced::touch::Finger(2),
            position: outside,
          }),
          Event::Touch(iced::touch::Event::FingerLifted {
            id: iced::touch::Finger(2),
            position: outside,
          }),
        ],
        mouse::Cursor::Unavailable,
        &mut messages,
      );
      assert_eq!(
        messages.iter().filter(|message| dismisses(message)).count(),
        1,
        "touch backdrop: {kind}"
      );
      messages.clear();
      update_ui(
        &mut ui,
        &mut renderer,
        &[
          Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
          Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ],
        mouse::Cursor::Available(Point::new(5.0, 5.0)),
        &mut messages,
      );
      drop(ui);
      match kind {
        "settings" | "compact-settings" | "control-only-settings" => assert!(matches!(
          messages.as_slice(),
          [Message::Settings(SettingsMessage::Close)]
        )),
        "add-account" => assert!(matches!(
          messages.as_slice(),
          [Message::Account(accounts::Message::CloseAddAccount)]
        )),
        "confirmation" => assert!(matches!(
          messages.as_slice(),
          [Message::Account(accounts::Message::CancelConfirmation)]
        )),
        _ => unreachable!("covered modal kind"),
      }
      for message in messages {
        drop(update(&mut state, message));
      }
      assert_eq!(
        state.shell.settings_open,
        matches!(kind, "add-account" | "confirmation")
      );
      assert!(!accounts::blocking_modal(&state.accounts));
    }
  }
}
