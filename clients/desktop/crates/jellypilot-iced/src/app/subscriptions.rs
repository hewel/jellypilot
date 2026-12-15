use std::time::Duration;

#[cfg(test)]
use iced::futures::StreamExt;
use iced::futures::{SinkExt, Stream};
use iced::{event, keyboard, time, window, Event, Subscription};
use jellypilot_core::config::ThemeMode;
use jellypilot_mpv::playback_session::{AdjacentDirection, PlaybackIntent};

use super::message::{Message, PlaybackMessage, RemoteMessage, ShellMessage, WindowMessage};
use super::playback::remote::EventChannel;
use super::state::State;

pub fn subscription(state: &State) -> Subscription<Message> {
  let window_events = event::listen_with(|event, status, window_id| match event {
    Event::Window(window::Event::CloseRequested) if status == event::Status::Ignored => {
      Some(Message::Window(WindowMessage::CloseRequested(window_id)))
    }
    // A compositor-driven close (kill, session end) bypasses CloseRequested;
    // the shell still needs to drop the dead window id and suspend demand.
    Event::Window(window::Event::Closed) => Some(Message::Window(WindowMessage::Closed(window_id))),
    // The compositor can constrain the requested startup size before a resize
    // subscription exists. Opened carries the actual logical layout size.
    Event::Window(window::Event::Opened { size, .. } | window::Event::Resized(size)) => {
      Some(Message::Window(WindowMessage::Resized(window_id, size)))
    }
    _ => None,
  });
  let mut subscriptions = vec![
    window_events,
    // Account operations must finish even while the last window is hidden.
    Subscription::run_with(state.kernel.sdk_handoff.clone(), account_handoff_stream),
  ];
  if let Some(preview) = &state.preview {
    subscriptions.push(preview.subscription());
  }
  if let Some(session) = state
    .full
    .as_ref()
    .and_then(|full| full.browse.session.as_ref())
  {
    subscriptions.push(Subscription::run_with(
      BrowseNotifications(std::sync::Arc::clone(session)),
      browse_snapshot_stream,
    ));
  }
  subscriptions.push(super::embedded_player::subscription(state));
  subscriptions.push(super::pip::subscription(state));
  if state.tv_mode() {
    subscriptions.push(super::tv::subscription(state));
  }
  if !state.kernel.undo.notices.is_empty() {
    subscriptions.push(
      time::every(Duration::from_millis(100)).map(|_| Message::Undo(super::undo::Message::Tick)),
    );
  }
  if cfg!(target_os = "linux") && crate::embedded::enabled() {
    subscriptions.push(
      Subscription::run(crate::embedded::hdr_events)
        .map(|status| Message::Settings(super::message::SettingsMessage::HdrStatusChanged(status))),
    );
    subscriptions.push(
      Subscription::run(crate::embedded::hdr_content_events)
        .map(|hdr| Message::Settings(super::message::SettingsMessage::HdrContentChanged(hdr))),
    );
  }
  if state.playback.view.now_playing.is_some() {
    subscriptions.push(
      time::every(Duration::from_secs(1))
        .map(|_| Message::Playback(PlaybackMessage::Intent(Box::new(PlaybackIntent::Tick)))),
    );
  }
  if state.shell.images_visible
    && state.shell.destination == super::state::Destination::Home
    && !state.playback.view.lifecycle.playback_active
    && !state.kernel.settings.snapshot().reduced_motion()
  {
    if let Some(full) = state.full.as_ref() {
      let candidates: Vec<&str> = full
        .home
        .data
        .hero_candidates()
        .map(|(_, item)| item.id.as_str())
        .collect();
      if candidates.len() > 1 {
        let current_id = full.home.data.featured_item().map(|item| item.id.as_str());
        let current_index = current_id
          .and_then(|id| candidates.iter().position(|candidate| *candidate == id))
          .unwrap_or(0);
        let next_id = candidates[(current_index + 1) % candidates.len()].to_owned();
        subscriptions.push(
          time::every(Duration::from_secs(7))
            .with(next_id)
            .map(|(id, _)| Message::Home(super::message::HomeMessage::HeroSelected(id))),
        );
      }
    }
  }
  if let Some(main) = state
    .shell
    .window_id
    .filter(|_| state.shell.pending_close.is_none())
  {
    if state.tv_mode() {
      subscriptions.push(
        main_events(main).filter_map(|(event, status, _)| super::tv::keyboard(event, status)),
      );
    } else if state.saved_browse.editor.is_some() {
      subscriptions.push(
        main_events(main)
          .with(super::saved_browse::target(state))
          .filter_map(saved_editor_keyboard),
      );
    } else if super::playback::tools::is_open(state) {
      subscriptions.push(
        main_events(main)
          .filter_map(|(event, status, id)| playback_tools_keyboard(event, status, id)),
      );
    } else if state.playback.viewing_queue.open {
      subscriptions.push(
        main_events(main)
          .filter_map(|(event, status, id)| viewing_queue_keyboard(event, status, id)),
      );
    } else if state.settings.view.shortcut_capture.is_some() {
      subscriptions.push(
        main_events(main).filter_map(|(event, status, id)| shortcut_capture(event, status, id)),
      );
    } else {
      if state.kernel.connection == jellypilot_auth::login::ConnectionPhase::Connected
        || super::accounts::blocking_modal(&state.accounts)
      {
        subscriptions.push(
          main_events(main)
            .map(|(event, status, _)| (event, status))
            .with((
              state.full.is_some(),
              state.shell.settings_open,
              state.shell.account_popover_open,
              state.shell.compact_search_open,
              super::accounts::blocking_modal(&state.accounts),
            ))
            .with((
              super::embedded_player::active(state),
              state.shell.player_fullscreen,
            ))
            .filter_map(visible_application_shortcut),
        );
      } else if state.shell.settings_open {
        subscriptions.push(
          main_events(main)
            .filter_map(|(event, status, id)| settings_modal_events(event, status, id)),
        );
      }
      if !state.shell.settings_open
        && !state.shell.account_popover_open
        && !state.shell.compact_search_open
        && !super::pip::active(state)
        && !super::accounts::blocking_modal(&state.accounts)
        && !state.kernel.sdk.content_mutations_blocked()
        && state.playback.view.now_playing.is_some()
      {
        subscriptions.push(
          main_events(main)
            .map(|(event, status, _)| (event, status))
            .with((
              playback_shortcuts(state.kernel.settings.snapshot()),
              super::embedded_player::active(state),
            ))
            .with(super::embedded_player::input_blocked(state))
            .filter_map(|(blocked, event)| {
              if event.0 .1 {
                if blocked {
                  return None;
                }
                if super::embedded_player::reserved_key(&event.1 .0) {
                  return super::embedded_player::keyboard(event.1 .0, event.1 .1);
                }
              }
              playback_shortcut(event)
            }),
        );
      }
    }
  }
  if let Some(channel) = state.playback.remote.events() {
    subscriptions.push(Subscription::run_with(channel, remote_event_stream));
  }
  if let Some(tray) = &state.kernel.tray {
    subscriptions.push(Subscription::run_with(tray.channel(), tray_event_stream));
  }
  if let Some(channel) = state.instance.as_ref().map(crate::instance::Guard::channel) {
    subscriptions.push(Subscription::run_with(channel, instance_event_stream));
  }
  // Follow OS light/dark flips only while the theme mode setting is System;
  // an explicit Dark/Light setting makes the subscription dead weight.
  if state.kernel.settings.snapshot().theme_mode() == ThemeMode::System {
    subscriptions.push(iced::system::theme_changes().map(Message::SystemThemeChanged));
  }

  // Theme and skeleton motion share one bounded frame stream; settled or
  // invisible UI must not keep requesting application updates.
  if state.shell.window_id.is_some()
    && (state.shell.smoke
      || (state.shell.images_visible
        && (state.skeletons_active() || state.motion.active())
        && !state.kernel.settings.snapshot().reduced_motion()))
  {
    subscriptions
      .push(window::frames().map(|instant| Message::Window(WindowMessage::FrameTick(instant))));
  }
  Subscription::batch(subscriptions)
}

fn main_events(id: window::Id) -> Subscription<(Event, event::Status, window::Id)> {
  event::listen_with(|event, status, source| Some((event, status, source)))
    .with(id)
    .filter_map(|(id, event)| (id == event.2).then_some(event))
}

#[derive(Clone)]
struct BrowseNotifications(std::sync::Arc<jellypilot_sdk::browse::BrowseSession>);

impl PartialEq for BrowseNotifications {
  fn eq(&self, other: &Self) -> bool {
    self.0.id() == other.0.id()
  }
}
impl Eq for BrowseNotifications {}
impl std::hash::Hash for BrowseNotifications {
  fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
    std::hash::Hash::hash(&self.0.id(), state);
  }
}

fn browse_snapshot_stream(owner: &BrowseNotifications) -> impl Stream<Item = Message> {
  let session = std::sync::Arc::clone(&owner.0);
  iced::stream::channel(1, async move |mut output| {
    let mut next = session.snapshot();
    loop {
      let revision = match next {
        Ok(snapshot) => {
          let revision = snapshot.revision;
          if output
            .send(Message::Browse(
              super::message::BrowseMessage::SnapshotChanged {
                session_id: session.id(),
                snapshot: Box::new(snapshot),
              },
            ))
            .await
            .is_err()
          {
            return;
          }
          revision
        }
        Err(_) => {
          let Ok(revision) = session.revision() else {
            return;
          };
          // A recovery may have overtaken the failed read. Publish that
          // snapshot instead; otherwise wait at the failure's revision.
          match session.snapshot() {
            Ok(snapshot) => {
              next = Ok(snapshot);
              continue;
            }
            Err(error) => {
              if matches!(
                error,
                jellypilot_sdk::SdkError::Cancelled
                  | jellypilot_sdk::SdkError::Closed
                  | jellypilot_sdk::SdkError::Stale
                  | jellypilot_sdk::SdkError::NoActiveProfile
                  | jellypilot_sdk::SdkError::OperationInProgress
              ) {
                return;
              }
              if output
                .send(Message::Browse(
                  super::message::BrowseMessage::SnapshotFailed {
                    session_id: session.id(),
                    revision,
                    error,
                  },
                ))
                .await
                .is_err()
              {
                return;
              }
            }
          }
          revision
        }
      };
      next = session.next_snapshot(revision).await;
    }
  })
}

type ApplicationShortcutEvent = ((bool, bool, bool, bool, bool), (Event, event::Status));

fn visible_application_shortcut(
  ((embedded, fullscreen), event): ((bool, bool), ApplicationShortcutEvent),
) -> Option<Message> {
  let message = application_shortcut(event);
  match message {
    Some(Message::Shell(ShellMessage::SearchEscape | ShellMessage::FocusSearch)) if embedded => {
      None
    }
    Some(Message::Settings(super::message::SettingsMessage::Open)) if fullscreen => None,
    message => message,
  }
}

fn saved_editor_keyboard(
  (target, (event, status, window)): (
    super::saved_browse::Target,
    (Event, event::Status, window::Id),
  ),
) -> Option<Message> {
  viewing_queue_keyboard(event, status, window).map(|message| match message {
    Message::Playback(PlaybackMessage::ViewingQueue(_)) => {
      Message::SavedBrowse(super::saved_browse::Message::Action {
        target,
        action: super::saved_browse::Action::CloseEditor,
      })
    }
    other => other,
  })
}

fn playback_tools_keyboard(
  event: Event,
  status: event::Status,
  window: window::Id,
) -> Option<Message> {
  viewing_queue_keyboard(event, status, window).map(|message| match message {
    Message::Playback(PlaybackMessage::ViewingQueue(_)) => Message::Playback(
      PlaybackMessage::Tools(super::playback::tools::Message::Close),
    ),
    other => other,
  })
}

fn viewing_queue_keyboard(event: Event, status: event::Status, _: window::Id) -> Option<Message> {
  if status == event::Status::Captured {
    return None;
  }
  let Event::Keyboard(keyboard::Event::KeyPressed {
    modified_key,
    modifiers,
    repeat: false,
    ..
  }) = event
  else {
    return None;
  };
  match (modified_key.as_ref(), modifiers) {
    (keyboard::Key::Named(keyboard::key::Named::Escape), _) => Some(Message::Playback(
      PlaybackMessage::ViewingQueue(super::playback::viewing_queue::Message::Close),
    )),
    (keyboard::Key::Named(keyboard::key::Named::Tab), keyboard::Modifiers::NONE) => {
      Some(Message::Shell(ShellMessage::FocusNext))
    }
    (keyboard::Key::Named(keyboard::key::Named::Tab), keyboard::Modifiers::SHIFT) => {
      Some(Message::Shell(ShellMessage::FocusPrevious))
    }
    _ => None,
  }
}

fn application_shortcut(
  ((full, settings, account, compact_search, blocking), (event, status)): ApplicationShortcutEvent,
) -> Option<Message> {
  let Event::Keyboard(keyboard::Event::KeyPressed {
    modified_key,
    modifiers,
    repeat: false,
    ..
  }) = event
  else {
    return None;
  };
  let command = if cfg!(target_os = "macos") {
    keyboard::Modifiers::LOGO
  } else {
    keyboard::Modifiers::CTRL
  };
  if modifiers == command && !blocking {
    match modified_key.as_ref() {
      keyboard::Key::Character("k" | "K") if full && !settings && !account => {
        return Some(Message::Shell(ShellMessage::FocusSearch));
      }
      keyboard::Key::Character(",") if !account && !compact_search => {
        return Some(Message::Settings(super::message::SettingsMessage::Open));
      }
      _ => {}
    }
  }
  // Account forms contain text inputs which consume Escape while removing
  // focus. The account layer still owns dismissal of that same key press.
  if blocking && modified_key.as_ref() == keyboard::Key::Named(keyboard::key::Named::Escape) {
    return Some(Message::Shell(ShellMessage::DismissAccountLayer));
  }
  if status == event::Status::Captured {
    return None;
  }
  if modified_key.as_ref() == keyboard::Key::Named(keyboard::key::Named::Tab) {
    return match modifiers {
      keyboard::Modifiers::NONE => Some(Message::Shell(ShellMessage::FocusNext)),
      keyboard::Modifiers::SHIFT => Some(Message::Shell(ShellMessage::FocusPrevious)),
      _ => None,
    };
  }
  if modified_key.as_ref() != keyboard::Key::Named(keyboard::key::Named::Escape) {
    return None;
  }
  if blocking {
    return None;
  }
  if compact_search {
    Some(Message::Shell(ShellMessage::DismissCompactSearch))
  } else if account {
    Some(Message::Shell(ShellMessage::DismissAccountPopover))
  } else if settings {
    Some(Message::Settings(super::message::SettingsMessage::Close))
  } else if full {
    Some(Message::Shell(ShellMessage::SearchEscape))
  } else {
    None
  }
}

fn playback_shortcuts(settings: &jellypilot_core::config::Settings) -> (String, String, String) {
  (
    settings.key_next_episode().to_owned(),
    settings.key_previous_episode().to_owned(),
    settings.key_intro_skip().to_owned(),
  )
}

type PlaybackShortcutEvent = (((String, String, String), bool), (Event, event::Status));

fn playback_shortcut(
  (((next, previous, intro_skip), embedded), (event, status)): PlaybackShortcutEvent,
) -> Option<Message> {
  if status == event::Status::Captured {
    return None;
  }
  let Event::Keyboard(keyboard::Event::KeyPressed {
    modified_key,
    modifiers,
    repeat: false,
    ..
  }) = event
  else {
    return None;
  };
  let intent = if shortcut_matches(&next, &modified_key, modifiers) {
    PlaybackIntent::PlayAdjacent(AdjacentDirection::Next)
  } else if shortcut_matches(&previous, &modified_key, modifiers) {
    PlaybackIntent::PlayAdjacent(AdjacentDirection::Previous)
  } else if shortcut_matches(&intro_skip, &modified_key, modifiers) {
    PlaybackIntent::SkipIntro
  } else if embedded
    && modifiers.is_empty()
    && modified_key.as_ref() == keyboard::Key::Named(keyboard::key::Named::Space)
  {
    PlaybackIntent::TogglePaused
  } else if embedded
    && (modifiers.is_empty() || modifiers == keyboard::Modifiers::SHIFT)
    && matches!(modified_key.as_ref(), keyboard::Key::Character("i" | "I"))
  {
    PlaybackIntent::ToggleStats
  } else {
    return None;
  };
  Some(Message::Playback(PlaybackMessage::Intent(Box::new(intent))))
}

fn shortcut_capture(
  event: Event,
  _status: event::Status,
  _window_id: window::Id,
) -> Option<Message> {
  let Event::Keyboard(keyboard::Event::KeyPressed {
    modified_key,
    modifiers,
    repeat: false,
    ..
  }) = event
  else {
    return None;
  };
  let key = match modified_key.as_ref() {
    keyboard::Key::Named(keyboard::key::Named::Escape) => {
      return Some(Message::Settings(
        super::message::SettingsMessage::CancelShortcutCapture,
      ));
    }
    keyboard::Key::Character("+") => "Plus".to_owned(),
    keyboard::Key::Character(value) => value.to_owned(),
    keyboard::Key::Named(
      keyboard::key::Named::Alt
      | keyboard::key::Named::AltGraph
      | keyboard::key::Named::Control
      | keyboard::key::Named::Shift
      | keyboard::key::Named::Meta
      | keyboard::key::Named::Super,
    )
    | keyboard::Key::Unidentified => return None,
    keyboard::Key::Named(value) => format!("{value:?}"),
  };
  let mut binding = String::new();
  if modifiers.control() {
    binding.push_str("Ctrl+");
  }
  if modifiers.alt() {
    binding.push_str("Alt+");
  }
  if modifiers.logo() {
    binding.push_str("Super+");
  }
  if modifiers.shift() {
    binding.push_str("Shift+");
  }
  binding.push_str(&key);
  Some(Message::Settings(
    super::message::SettingsMessage::ShortcutCaptured(binding),
  ))
}

fn settings_modal_events(
  event: Event,
  status: event::Status,
  _window_id: window::Id,
) -> Option<Message> {
  if status == event::Status::Captured {
    return None;
  }
  let Event::Keyboard(keyboard::Event::KeyPressed {
    modified_key,
    repeat: false,
    ..
  }) = event
  else {
    return None;
  };
  if let keyboard::Key::Named(keyboard::key::Named::Escape) = modified_key.as_ref() {
    Some(Message::Settings(super::message::SettingsMessage::Close))
  } else {
    None
  }
}

fn account_handoff_stream(channel: &super::kernel::HandoffChannel) -> impl Stream<Item = Message> {
  let channel = channel.clone();
  iced::stream::channel(1, async move |mut output| loop {
    let Some(request) = channel.receiver.lock().await.recv().await else {
      break;
    };
    if output
      .send(Message::Account(
        super::accounts::Message::HandoffRequested(request),
      ))
      .await
      .is_err()
    {
      break;
    }
  })
}

fn remote_event_stream(channel: &EventChannel) -> impl Stream<Item = Message> {
  let channel = channel.clone();
  iced::stream::channel(32, async move |mut output| loop {
    let Some(event) = channel.receiver.lock().await.recv().await else {
      break;
    };
    if output
      .send(Message::Remote(RemoteMessage::Event {
        remote: channel.remote,
        event,
      }))
      .await
      .is_err()
    {
      break;
    }
  })
}

fn tray_event_stream(channel: &crate::tray::TrayEventChannel) -> impl Stream<Item = Message> {
  let channel = channel.clone();
  iced::stream::channel(1, async move |mut output| loop {
    let Some(action) = channel.receiver.lock().await.recv().await else {
      break;
    };
    if output.send(Message::Tray(action)).await.is_err() {
      break;
    }
  })
}
fn instance_event_stream(
  channel: &crate::instance::ActivationChannel,
) -> impl Stream<Item = Message> {
  let channel = channel.clone();
  iced::stream::channel(1, async move |mut output| loop {
    let Some(activation) = channel.receiver.lock().await.recv().await else {
      break;
    };
    let message = match activation {
      crate::instance::Activation::Show => Message::Window(WindowMessage::ShowRequested(None)),
      crate::instance::Activation::ShowTv => Message::TvLaunch,
    };
    if output.send(message).await.is_err() {
      break;
    }
  })
}

fn shortcut_matches(binding: &str, key: &keyboard::Key, modifiers: keyboard::Modifiers) -> bool {
  let mut parts = binding
    .split('+')
    .map(str::trim)
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>();
  let Some(expected_key) = parts.pop() else {
    return false;
  };
  let mut expected_modifiers = keyboard::Modifiers::NONE;
  for modifier in parts {
    if modifier.eq_ignore_ascii_case("shift") {
      expected_modifiers.insert(keyboard::Modifiers::SHIFT);
    } else if modifier.eq_ignore_ascii_case("ctrl") || modifier.eq_ignore_ascii_case("control") {
      expected_modifiers.insert(keyboard::Modifiers::CTRL);
    } else if modifier.eq_ignore_ascii_case("alt") {
      expected_modifiers.insert(keyboard::Modifiers::ALT);
    } else if modifier.eq_ignore_ascii_case("super")
      || modifier.eq_ignore_ascii_case("meta")
      || modifier.eq_ignore_ascii_case("command")
    {
      expected_modifiers.insert(keyboard::Modifiers::LOGO);
    } else {
      return false;
    }
  }
  if modifiers != expected_modifiers {
    return false;
  }
  match key.as_ref() {
    keyboard::Key::Character(value) => {
      value.eq_ignore_ascii_case(expected_key)
        || (value == "+" && expected_key.eq_ignore_ascii_case("Plus"))
    }
    keyboard::Key::Named(value) => format!("{value:?}").eq_ignore_ascii_case(expected_key),
    keyboard::Key::Unidentified => false,
  }
}

#[cfg(test)]
mod tests {
  use super::super::message::SettingsMessage as SM;
  use super::super::playback::{tools, viewing_queue};
  use super::*;
  use event::Status::{Captured, Ignored};
  use keyboard::key::Named;
  use keyboard::{Key, Modifiers as M};
  use ShellMessage as Sh;

  fn press(key: Key, modifiers: M, repeat: bool) -> Event {
    let physical_key = keyboard::key::Physical::Code(keyboard::key::Code::KeyA);
    Event::Keyboard(keyboard::Event::KeyPressed {
      modified_key: key.clone(),
      key,
      physical_key,
      location: keyboard::Location::Standard,
      modifiers,
      text: None,
      repeat,
    })
  }
  fn ch(c: &str, m: M) -> Event {
    press(Key::Character(c.into()), m, false)
  }
  fn cmd() -> M {
    if cfg!(target_os = "macos") {
      M::LOGO
    } else {
      M::CTRL
    }
  }
  async fn emit_key(state: &State, window: window::Id, event: Event) -> Vec<Message> {
    use iced::advanced::subscription::{into_recipes, Event as SE};
    use iced::futures::stream;
    state.kernel.sdk_handoff.receiver.lock().await.close();
    let ev = SE::Interaction {
      window,
      event,
      status: Ignored,
    };
    let it = into_recipes(subscription(state))
      .into_iter()
      .map(|r| r.stream(Box::pin(stream::iter([ev.clone()]))));
    stream::select_all(it).collect().await
  }

  #[test]
  fn shortcut_matching_and_precedence_respect_modifiers_and_surface_scope() {
    let b = playback_shortcuts(&jellypilot_core::config::Settings::default());
    let gt = Key::Character(">".into());
    assert!(shortcut_matches("Shift+>", &gt, M::SHIFT));
    assert!(!shortcut_matches("Shift+>", &gt, M::NONE));
    assert!(!shortcut_matches("Shift+>", &gt, M::SHIFT | M::CTRL));
    let cap = shortcut_capture(ch("+", M::SHIFT), Captured, window::Id::unique());
    let Some(Message::Settings(SM::ShortcutCaptured(plus))) = cap else {
      panic!("{cap:?}")
    };
    assert!(plus == "Shift+Plus" && shortcut_matches(&plus, &Key::Character("+".into()), M::SHIFT));

    let sp = press(Key::Named(Named::Space), M::NONE, false);
    let sp_rep = press(Key::Named(Named::Space), M::NONE, true);
    let ki = ch("i", M::NONE);
    let pb = |k, emb, ev, st| playback_shortcut(((k, emb), (ev, st)));
    let is_pi = |m: Option<Message>, f: fn(&PlaybackIntent) -> bool| match m {
      Some(Message::Playback(PlaybackMessage::Intent(i))) => f(&i),
      _ => false,
    };
    assert!(is_pi(
      pb(b.clone(), true, sp.clone(), Ignored),
      |i| matches!(i, PlaybackIntent::TogglePaused)
    ));
    assert!(pb(b.clone(), true, sp.clone(), Captured).is_none());
    assert!(pb(b.clone(), false, sp.clone(), Ignored).is_none());
    assert!(pb(b.clone(), true, sp_rep, Ignored).is_none());
    let custom = ("Space".into(), "Shift+<".into(), "g".into());
    assert!(is_pi(pb(custom, true, sp, Ignored), |i| matches!(
      i,
      PlaybackIntent::PlayAdjacent(AdjacentDirection::Next)
    )));
    assert!(is_pi(
      pb(b.clone(), true, ki.clone(), Ignored),
      |i| matches!(i, PlaybackIntent::ToggleStats)
    ));
    assert!(pb(b, false, ki, Ignored).is_none());

    let app =
      |emb, fs, sc, k| visible_application_shortcut(((emb, fs), (sc, (ch(k, cmd()), Ignored))));
    let ok = (true, false, false, false, false);
    let is = |m: Option<Message>, f: fn(&Message) -> bool| m.as_ref().is_some_and(f);
    assert!(is(app(false, false, ok, "k"), |m| matches!(
      m,
      Message::Shell(Sh::FocusSearch)
    )));
    assert!(app(true, false, ok, "k").is_none());
    assert!(app(false, false, (false, false, false, false, false), "k").is_none());
    assert!(app(false, false, (true, true, false, false, false), "k").is_none());
    assert!(is(app(true, false, ok, ","), |m| matches!(
      m,
      Message::Settings(SM::Open)
    )));
    assert!(app(true, true, ok, ",").is_none());
  }

  #[tokio::test]
  async fn escape_and_overlays_route_only_to_the_top_layer_and_block_pending_close() {
    let esc = press(Key::Named(Named::Escape), M::NONE, false);
    let w = window::Id::unique();
    let sh = |sc, st| application_shortcut((sc, (esc.clone(), st)));
    let is = |m: Option<Message>, f: fn(&Message) -> bool| m.as_ref().is_some_and(f);
    assert!(is(
      sh((true, false, false, false, true), Captured),
      |m| matches!(m, Message::Shell(Sh::DismissAccountLayer))
    ));
    assert!(sh((true, true, false, false, false), Captured).is_none());
    assert!(is(
      sh((true, true, true, false, false), Ignored),
      |m| matches!(m, Message::Shell(Sh::DismissAccountPopover))
    ));
    assert!(is(
      sh((true, false, false, true, false), Ignored),
      |m| matches!(m, Message::Shell(Sh::DismissCompactSearch))
    ));
    assert!(is(
      settings_modal_events(esc.clone(), Ignored, w),
      |m| matches!(m, Message::Settings(SM::Close))
    ));
    assert!(settings_modal_events(esc.clone(), Captured, w).is_none());
    assert!(is(
      shortcut_capture(esc.clone(), Captured, w),
      |m| matches!(m, Message::Settings(SM::CancelShortcutCapture))
    ));

    let make_state = || {
      let mut s = super::super::update::tests::test_state();
      let id = window::Id::unique();
      s.kernel.connection = jellypilot_auth::login::ConnectionPhase::Connected;
      s.shell.window_id = Some(id);
      (s, id)
    };
    for tools_open in [false, true] {
      let (mut s, id) = make_state();
      (s.playback.viewing_queue.open, s.playback.tools.open) = (!tools_open, tools_open);
      let out = emit_key(&s, id, esc.clone()).await;
      let hit = out.iter().any(|m| match m {
        Message::Playback(PlaybackMessage::Tools(tools::Message::Close)) => tools_open,
        Message::Playback(PlaybackMessage::ViewingQueue(viewing_queue::Message::Close)) => {
          !tools_open
        }
        _ => false,
      });
      assert!(hit);
      let sp = press(Key::Named(Named::Space), M::NONE, false);
      let blocked = emit_key(&s, id, sp).await;
      assert!(!blocked
        .iter()
        .any(|m| matches!(m, Message::Playback(_) | Message::Shell(_))));
    }

    let (mut s, id) = make_state();
    let k = ch("k", cmd());
    let is_search = |m: &Message| matches!(m, Message::Shell(Sh::FocusSearch));
    s.shell.pending_close = Some((id, 1));
    assert!(!emit_key(&s, id, k.clone()).await.iter().any(is_search));
    s.shell.pending_close = None;
    assert!(emit_key(&s, id, k).await.iter().any(is_search));
  }
}
