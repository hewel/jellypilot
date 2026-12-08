//! Recovery actions share the TV remote's focus owner, including before sign-in.

use iced::widget::Widget as _;
use iced::widget::{button, row, text};
use iced::{Element, Task};
use jellypilot_core::tv_navigation::Input;
use jellypilot_ui::tv as style;
use jellypilot_ui::widgets::tv_focus::focus;

use super::{account, filters, lists, player, saved_browse, AppMessage, Focus, Message, State};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
  Continue,
  External,
  Quit,
}

#[derive(Default)]
pub struct Surface {
  focused: Option<Action>,
  pressed: Option<Action>,
}

pub(crate) fn focused(state: &State) -> bool {
  state.tv.recovery.focused.is_some()
}

fn entry(state: &State, input: Input) -> bool {
  if account::modal_open(state)
    || state.tv.settings.open
    || state.tv.search.open
    || filters::is_open(state)
    || lists::menu_open(state)
    || saved_browse::overlay_open(state)
    || player::active(state)
  {
    return false;
  }
  if state.kernel.connection != jellypilot_auth::login::ConnectionPhase::Connected {
    account::recovery_entry(state, input)
  } else {
    input == Input::Back && matches!(state.tv.focus, Focus::Rail(_))
  }
}

fn activate(state: &mut State, action: Action) -> Task<AppMessage> {
  state.tv.recovery.pressed = None;
  match action {
    Action::Continue => {
      state.tv.recovery.focused = None;
      Task::none()
    }
    Action::External => Task::done(AppMessage::GraphicsRecoveryOpenExternal),
    Action::Quit => Task::done(AppMessage::Tray(crate::tray::TrayAction::Quit)),
  }
}

/// Runs before the logged-out account router so the banner is always reachable.
pub(super) fn update(state: &mut State, message: &Message) -> Option<Task<AppMessage>> {
  if !state.tv_mode()
    || !state.playback.playback_unavailable
    || state.shell.quit_requested
    || state.shell.pending_close.is_some()
  {
    state.tv.recovery = Surface::default();
    return None;
  }
  if let Message::RecoveryActivate(action) = message {
    return Some(activate(state, *action));
  }
  let Some(selected) = state.tv.recovery.focused else {
    if let Message::Input(input) = message {
      if entry(state, *input) {
        state.tv.recovery.focused = Some(Action::Continue);
        state.tv.recovery.pressed = None;
        return Some(Task::none());
      }
    }
    return None;
  };
  match message {
    Message::Input(input) => {
      state.tv.recovery.pressed = None;
      state.tv.recovery.focused = match input {
        Input::Back | Input::Down => None,
        Input::Left => Some(match selected {
          Action::Continue | Action::External => Action::Continue,
          Action::Quit => Action::External,
        }),
        Input::Right => Some(match selected {
          Action::Continue => Action::External,
          Action::External | Action::Quit => Action::Quit,
        }),
        _ => Some(selected),
      };
    }
    Message::ConfirmPressed => state.tv.recovery.pressed = Some(selected),
    Message::ConfirmReleased => {
      if state.tv.recovery.pressed.take() == Some(selected) {
        return Some(activate(state, selected));
      }
    }
    Message::CancelPress => state.tv.recovery.pressed = None,
    Message::ConfirmHeld(_) | Message::OpenMenu => {}
    _ => return None,
  }
  Some(Task::none())
}

pub(crate) fn actions(state: &State) -> Element<'_, AppMessage> {
  let scale = style::scale(state.shell.window_size.width);
  let action = |value: Action, label: String| {
    focus(state.tv.recovery.focused == Some(value), move |progress| {
      button(
        text(label.clone())
          .size(style::META * scale)
          .color(style::foreground(style::PALETTE, progress, false)),
      )
      .padding([12.0 * scale, 20.0 * scale])
      .style(style::button_progress(style::PALETTE, progress, false))
      .on_press(AppMessage::Tv(Message::RecoveryActivate(value)))
      .boxed()
    })
    .boxed()
  };
  row![
    action(Action::Continue, state.t("recovery-continue")),
    action(Action::External, state.t("recovery-open-external")),
    action(Action::Quit, state.t("recovery-quit")),
  ]
  .spacing(style::GAP * scale)
  .wrap()
  .boxed()
}

#[cfg(test)]
mod tests {
  use super::*;
  use iced::futures::StreamExt;
  use jellypilot_core::config::UiMode;

  fn state(connected: bool) -> State {
    let mut state = State::boot(true);
    state.shell.ui_mode = UiMode::Tv;
    state.playback.playback_unavailable = true;
    if connected {
      state.kernel.connection = jellypilot_auth::login::ConnectionPhase::Connected;
      state.tv.focus = Focus::Rail(1);
    }
    state
  }

  #[tokio::test]
  async fn remote_recovery_requires_explicit_consent_and_leaves_login_usable() {
    for connected in [false, true] {
      let mut state = state(connected);
      drop(super::super::update(
        &mut state,
        Message::Input(Input::Back),
      ));
      assert_eq!(state.tv.recovery.focused, Some(Action::Continue));
      // Stale release from an earlier control never acts as consent.
      assert!(iced_runtime::task::into_stream(super::super::update(
        &mut state,
        Message::ConfirmReleased,
      ))
      .is_none());
      // Moving focus while confirm is held cancels pending consent.
      drop(super::super::update(
        &mut state,
        Message::Input(Input::Right),
      ));
      assert_eq!(state.tv.recovery.focused, Some(Action::External));
      drop(super::super::update(&mut state, Message::ConfirmPressed));
      drop(super::super::update(
        &mut state,
        Message::Input(Input::Right),
      ));
      assert_eq!(state.tv.recovery.focused, Some(Action::Quit));
      assert!(iced_runtime::task::into_stream(super::super::update(
        &mut state,
        Message::ConfirmReleased,
      ))
      .is_none());
      // Explicit confirm on External dispatches external recovery; Continue leaves recovery.
      drop(super::super::update(
        &mut state,
        Message::Input(Input::Left),
      ));
      drop(super::super::update(&mut state, Message::ConfirmPressed));
      let mut stream =
        iced_runtime::task::into_stream(super::super::update(&mut state, Message::ConfirmReleased))
          .expect("explicit external choice");
      assert!(matches!(
        stream.next().await,
        Some(iced_runtime::Action::Output(
          AppMessage::GraphicsRecoveryOpenExternal
        ))
      ));
    }

    // Signed-out login text entry intercepts the first Back before opening recovery.
    let mut state = state(false);
    drop(super::super::update(
      &mut state,
      Message::Input(Input::Back),
    ));
    drop(super::super::update(
      &mut state,
      Message::Input(Input::Down),
    ));
    assert!(!focused(&state));
    drop(super::super::update(&mut state, Message::ConfirmPressed));
    assert!(!account::recovery_entry(&state, Input::Back));
    drop(super::super::update(
      &mut state,
      Message::Input(Input::Back),
    ));
    assert!(!focused(&state));
    drop(super::super::update(
      &mut state,
      Message::Input(Input::Back),
    ));
    assert_eq!(state.tv.recovery.focused, Some(Action::Continue));
  }
}
