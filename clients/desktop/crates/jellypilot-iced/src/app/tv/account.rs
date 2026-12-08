//! TV account presentation. Authentication, persistence and handoff remain in their reducers.

use iced::widget::Widget as _;
use iced::widget::{button, column, container, opaque, responsive, row, scrollable, space, text};
use iced::{Element, Fill, Task};
use jellypilot_auth::login::ConnectionPhase;
use jellypilot_core::config::UiMode;
use jellypilot_core::tv_navigation::Input;
use jellypilot_media_server::MediaServerProvider;
use jellypilot_ui::fonts::{DISPLAY_FONT, HEADING_FONT};
use jellypilot_ui::tv as style;
use jellypilot_ui::widgets::ellipsis_text::ellipsis_text;
use jellypilot_ui::widgets::tv_focus::focus;

use crate::app::accounts::{self, ConfirmationKind};
use crate::app::login::{self, CandidateMessage};
use crate::app::message::{LoginMessage, Message as AppMessage};
use crate::app::state::{LoginMethod, LoginState, QuickConnectState, State};

use super::text_entry;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Field {
  Server,
  Username,
  Password,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Control {
  #[default]
  Server,
  Username,
  Password,
  Jellyfin,
  Emby,
  QuickConnect,
  PasswordMethod,
  Remember,
  ShowPassword,
  Submit,
  CancelQuickConnect,
  Close,
  Profile(usize),
  Remove(usize),
  Confirm,
  Cancel,
  DeleteWatchlist,
  ExitTv,
}

#[derive(Clone, PartialEq, Eq)]
enum Context {
  Login,
  Add,
  Confirmation(ConfirmationKind, Option<String>),
}

#[derive(Default)]
pub struct Surface {
  context: Option<Context>,
  focus: Control,
  form_focus: Control,
  editing: Option<Field>,
  keyboard: text_entry::Surface,
  show_password: bool,
  epoch: u64,
  offset: f32,
}

#[derive(Clone)]
pub enum Message {
  Activate(Control),
  Entry(text_entry::Message),
  Scrolled(f32),
  Revealed {
    epoch: u64,
    control: Control,
    offset: f32,
  },
}

fn message(message: Message) -> AppMessage {
  AppMessage::Tv(super::Message::Account(message))
}

pub fn modal_open(state: &State) -> bool {
  accounts::blocking_modal(&state.accounts)
}

fn context(state: &State) -> Option<Context> {
  let account = accounts::view(state);
  if let Some(confirmation) = account.confirmation {
    Some(Context::Confirmation(
      confirmation.kind,
      confirmation.account.map(str::to_owned),
    ))
  } else if account.add_account.is_some() {
    Some(Context::Add)
  } else if state.kernel.connection != ConnectionPhase::Connected {
    Some(Context::Login)
  } else {
    None
  }
}

fn flow(state: &State) -> &LoginState {
  state
    .accounts
    .add_account
    .as_ref()
    .map_or(&state.login.flow, |candidate| &candidate.flow)
}

fn busy(state: &State) -> bool {
  state.accounts.add_account.as_ref().map_or_else(
    || !login::can_start_authentication(&state.login, &state.kernel),
    |candidate| candidate.busy() || accounts::view(state).handoff_blocking,
  )
}

fn quick_connect_live(state: &State) -> bool {
  matches!(
    flow(state).quick_connect,
    QuickConnectState::Requesting | QuickConnectState::Waiting(_) | QuickConnectState::Approving
  )
}

fn controls(state: &State) -> Vec<Vec<Control>> {
  if let Some(confirmation) = accounts::view(state).confirmation {
    let mut rows = vec![vec![Control::Cancel, Control::Confirm]];
    if confirmation.kind == ConfirmationKind::SignOut {
      rows.insert(0, vec![Control::DeleteWatchlist]);
    }
    return rows;
  }
  let mut rows = Vec::new();
  if !busy(state) {
    rows.extend([
      vec![Control::Jellyfin, Control::Emby],
      vec![Control::Server],
    ]);
    if flow(state).provider == MediaServerProvider::Jellyfin {
      rows.push(vec![Control::QuickConnect, Control::PasswordMethod]);
    }
    if flow(state).method == LoginMethod::Password {
      rows.extend([
        vec![Control::Username, Control::Password],
        vec![Control::Remember, Control::ShowPassword],
      ]);
    }
    rows.push(vec![Control::Submit]);
  } else if quick_connect_live(state) {
    rows.push(vec![Control::CancelQuickConnect]);
  }
  if state.accounts.add_account.is_some() {
    rows.push(vec![Control::Close]);
  } else {
    if !busy(state) {
      rows.extend(
        state
          .login
          .flow
          .profiles
          .iter()
          .enumerate()
          .map(|(index, _)| vec![Control::Profile(index), Control::Remove(index)]),
      );
    }
    rows.push(vec![Control::ExitTv]);
  }
  rows
}

pub fn reconcile(state: &mut State) -> Task<AppMessage> {
  let next = context(state);
  if !state.tv_mode() || next.is_none() {
    if state.tv.account.context.is_some() {
      state.tv.account = Surface::default();
      return text_entry::unfocus();
    }
    return Task::none();
  }
  let previous_focus = state.tv.account.focus;
  let changed_context = state.tv.account.context != next;
  if changed_context {
    let previous_form = matches!(
      state.tv.account.context,
      Some(Context::Add | Context::Login)
    );
    if previous_form {
      state.tv.account.form_focus = state.tv.account.focus;
    }
    state.tv.account.focus = if matches!(next, Some(Context::Confirmation(..))) {
      Control::Cancel
    } else if matches!(state.tv.account.context, Some(Context::Confirmation(..))) {
      state.tv.account.form_focus
    } else {
      Control::Server
    };
    state.tv.account.context = next;
    state.tv.account.editing = None;
    state.tv.account.show_password = false;
    state.tv.account.offset = 0.0;
    state.tv.account.epoch = state.tv.account.epoch.wrapping_add(1);
  }
  let rows = controls(state);
  if !rows
    .iter()
    .flatten()
    .any(|control| *control == state.tv.account.focus)
  {
    state.tv.account.focus = rows
      .first()
      .and_then(|row| row.first())
      .copied()
      .unwrap_or(Control::Close);
  }
  if busy(state) {
    state.tv.account.editing = None;
  }
  if changed_context || previous_focus != state.tv.account.focus {
    Task::batch([text_entry::unfocus(), reveal(state)])
  } else {
    Task::none()
  }
}

fn form_message(state: &State, input: CandidateMessage, login: LoginMessage) -> AppMessage {
  if state.accounts.add_account.is_some() {
    AppMessage::Account(accounts::Message::AddLogin(input))
  } else {
    AppMessage::Login(login)
  }
}

fn field_value(state: &State, field: Field) -> &str {
  match field {
    Field::Server => &flow(state).server_url,
    Field::Username => &flow(state).username,
    Field::Password => flow(state).password.as_str(),
  }
}

fn field_changed(state: &State, field: Field, value: String) -> AppMessage {
  match field {
    Field::Server => form_message(
      state,
      CandidateMessage::ServerUrlChanged(value.clone()),
      LoginMessage::ServerUrlChanged(value),
    ),
    Field::Username => form_message(
      state,
      CandidateMessage::UsernameChanged(value.clone()),
      LoginMessage::UsernameChanged(value),
    ),
    Field::Password => form_message(
      state,
      CandidateMessage::PasswordChanged(value.clone()),
      LoginMessage::PasswordChanged(value),
    ),
  }
}

fn apply_entry(
  state: &mut State,
  field: Field,
  action: Option<text_entry::Action>,
  task: Task<text_entry::Message>,
) -> Task<AppMessage> {
  let effect = match action {
    Some(text_entry::Action::Changed(value)) => {
      let event = field_changed(state, field, value);
      crate::app::update::route_message(state, event)
    }
    Some(text_entry::Action::Done | text_entry::Action::Cancel) => {
      state.tv.account.editing = None;
      reveal(state)
    }
    None => Task::none(),
  };
  Task::batch([task.map(|entry| message(Message::Entry(entry))), effect])
}

#[cfg(target_os = "linux")]
pub(super) fn recovery_entry(state: &State, input: Input) -> bool {
  input == Input::Back
    && context(state) == Some(Context::Login)
    && state.tv.account.editing.is_none()
    && !quick_connect_live(state)
}

pub fn input(state: &mut State, input: Input) -> Task<AppMessage> {
  drop(reconcile(state));
  if let Some(field) = state.tv.account.editing {
    let value = zeroize::Zeroizing::new(field_value(state, field).to_owned());
    let (action, task) = text_entry::input(&mut state.tv.account.keyboard, &value, input);
    return apply_entry(state, field, action, task);
  }
  if input == Input::Back {
    let event = if accounts::view(state).confirmation.is_some() {
      AppMessage::Account(accounts::Message::CancelConfirmation)
    } else if state.accounts.add_account.is_some() {
      AppMessage::Account(accounts::Message::CloseAddAccount)
    } else if quick_connect_live(state) {
      AppMessage::Login(LoginMessage::QuickConnectCancelled)
    } else {
      AppMessage::UiModeSelected(UiMode::Desktop)
    };
    return crate::app::update::route_message(state, event);
  }
  if input == Input::Confirm {
    return activate(state, state.tv.account.focus);
  }
  let rows = controls(state);
  let Some((row, column)) = rows.iter().enumerate().find_map(|(row, controls)| {
    controls
      .iter()
      .position(|control| *control == state.tv.account.focus)
      .map(|column| (row, column))
  }) else {
    return Task::none();
  };
  let (next_row, next_column) = match input {
    Input::Up => (row.saturating_sub(1), column),
    Input::Down => ((row + 1).min(rows.len() - 1), column),
    Input::Left => (row, column.saturating_sub(1)),
    Input::Right => (row, (column + 1).min(rows[row].len() - 1)),
    _ => return Task::none(),
  };
  state.tv.account.focus = rows[next_row][next_column.min(rows[next_row].len() - 1)];
  reveal(state)
}

pub fn update(state: &mut State, event: Message) -> Task<AppMessage> {
  if !state.tv_mode() || context(state).is_none() {
    return Task::none();
  }
  match event {
    Message::Activate(control) => activate(state, control),
    Message::Entry(entry) => {
      let Some(field) = state.tv.account.editing else {
        return Task::none();
      };
      if busy(state) {
        return Task::none();
      }
      let value = zeroize::Zeroizing::new(field_value(state, field).to_owned());
      let (action, task) = text_entry::update(&mut state.tv.account.keyboard, &value, entry);
      apply_entry(state, field, action, task)
    }
    Message::Scrolled(offset) => {
      state.tv.account.offset = offset;
      Task::none()
    }
    Message::Revealed {
      epoch,
      control,
      offset,
    } => {
      if epoch != state.tv.account.epoch || control != state.tv.account.focus {
        return Task::none();
      }
      state.tv.account.offset = offset;
      iced::widget::operation::scrollable::scroll_to(
        "tv-account-scroll",
        iced::widget::operation::scrollable::AbsoluteOffset { x: 0.0, y: offset },
        iced::advanced::widget::operation::Animation::Instant,
      )
    }
  }
}

fn activate(state: &mut State, control: Control) -> Task<AppMessage> {
  if !controls(state)
    .iter()
    .flatten()
    .any(|candidate| *candidate == control)
  {
    return Task::none();
  }
  state.tv.account.focus = control;
  let event = match control {
    Control::Server | Control::Username | Control::Password => {
      state.tv.account.editing = Some(match control {
        Control::Username => Field::Username,
        Control::Password => Field::Password,
        _ => Field::Server,
      });
      state.tv.account.keyboard = text_entry::Surface::default();
      return text_entry::unfocus();
    }
    Control::Jellyfin | Control::Emby => {
      let provider = if control == Control::Jellyfin {
        MediaServerProvider::Jellyfin
      } else {
        MediaServerProvider::Emby
      };
      form_message(
        state,
        CandidateMessage::ProviderSelected(provider),
        LoginMessage::ProviderSelected(provider),
      )
    }
    Control::QuickConnect | Control::PasswordMethod => {
      let method = if control == Control::QuickConnect {
        LoginMethod::QuickConnect
      } else {
        LoginMethod::Password
      };
      form_message(
        state,
        CandidateMessage::MethodSelected(method),
        LoginMessage::MethodSelected(method),
      )
    }
    Control::Remember => form_message(
      state,
      CandidateMessage::RememberToggled,
      LoginMessage::RememberToggled,
    ),
    Control::ShowPassword => {
      state.tv.account.show_password = !state.tv.account.show_password;
      return Task::none();
    }
    Control::Submit => {
      if flow(state).method == LoginMethod::Password {
        form_message(
          state,
          CandidateMessage::PasswordSubmitted,
          LoginMessage::PasswordSubmitted,
        )
      } else {
        form_message(
          state,
          CandidateMessage::QuickConnectSubmitted,
          LoginMessage::QuickConnectSubmitted,
        )
      }
    }
    Control::CancelQuickConnect => form_message(
      state,
      CandidateMessage::QuickConnectCancelled,
      LoginMessage::QuickConnectCancelled,
    ),
    Control::Close => AppMessage::Account(accounts::Message::CloseAddAccount),
    Control::Cancel => AppMessage::Account(accounts::Message::CancelConfirmation),
    Control::Confirm => AppMessage::Account(accounts::Message::Confirm),
    Control::DeleteWatchlist => AppMessage::Account(accounts::Message::ToggleDeleteWatchlist),
    Control::ExitTv => AppMessage::UiModeSelected(UiMode::Desktop),
    Control::Profile(index) | Control::Remove(index) => {
      let Some(profile) = state.login.flow.profiles.get(index) else {
        return Task::none();
      };
      if matches!(control, Control::Remove(_)) {
        AppMessage::Account(accounts::Message::AskSignOut(profile.key().clone()))
      } else {
        AppMessage::Login(LoginMessage::RestoreProfile(profile.key().clone()))
      }
    }
  };
  // Admit the action against the surface the user actually confirmed. Delaying
  // an unscoped Confirm could apply it to a subsequently opened confirmation.
  crate::app::update::route_message(state, event)
}

fn control_id(control: Control) -> iced::widget::Id {
  iced::widget::Id::from(format!("tv-account-{control:?}"))
}

fn action<'a>(
  state: &State,
  control: Control,
  label: String,
  selected: bool,
  scale: f32,
) -> Element<'a, AppMessage> {
  let focused = state.tv.account.focus == control;
  let enabled = controls(state)
    .iter()
    .flatten()
    .any(|candidate| *candidate == control);
  container(focus(focused && enabled, move |progress| {
    button(
      ellipsis_text(label.clone())
        .size(style::BODY * scale)
        .color(style::foreground(style::PALETTE, progress, selected)),
    )
    .width(Fill)
    .height(style::CONTROL * scale)
    .padding([12.0 * scale, 20.0 * scale])
    .style(style::button_progress(style::PALETTE, progress, selected))
    .on_press_maybe(enabled.then_some(message(Message::Activate(control))))
    .boxed()
  }))
  .id(control_id(control))
  .width(Fill)
  .boxed()
}

fn heading<'a>(label: String, scale: f32) -> Element<'a, AppMessage> {
  text(label)
    .size(style::TITLE * scale)
    .font(DISPLAY_FONT)
    .color(style::PALETTE.text.heading)
    .boxed()
}

fn field_label(state: &State, field: Field) -> String {
  state.t(match field {
    Field::Server => "login-server-url",
    Field::Username => "login-username",
    Field::Password => "tv-account-password-optional",
  })
}

fn field<'a>(state: &State, field: Field, control: Control, scale: f32) -> Element<'a, AppMessage> {
  let value = field_value(state, field);
  let label = if value.is_empty() {
    state.t("tv-account-enter")
  } else if field == Field::Password && !state.tv.account.show_password {
    "•".repeat(value.chars().count())
  } else {
    value.to_owned()
  };
  column![
    text(field_label(state, field))
      .size(style::META * scale)
      .color(style::PALETTE.text.metadata),
    action(state, control, label, false, scale)
  ]
  .spacing(8.0 * scale)
  .width(Fill)
  .boxed()
}

fn form(state: &State, scale: f32) -> Element<'_, AppMessage> {
  let login = flow(state);
  let add = state.accounts.add_account.is_some();
  if let Some(field) = state.tv.account.editing {
    return column![
      heading(field_label(state, field), scale),
      text_entry::view(
        &state.tv.account.keyboard,
        state.kernel.locale,
        field_label(state, field),
        field_value(state, field),
        field == Field::Password && !state.tv.account.show_password,
        true,
        scale
      )
      .map(|entry| message(Message::Entry(entry)))
    ]
    .spacing(style::GAP * scale)
    .boxed();
  }
  let mut form = column![
    heading(
      state.t(if add { "account-add" } else { "login-title" }),
      scale
    ),
    text(state.t(if add {
      "account-add-description"
    } else {
      "login-subtitle"
    }))
    .size(style::META * scale)
    .color(style::PALETTE.text.metadata),
    row![
      action(
        state,
        Control::Jellyfin,
        "Jellyfin".to_owned(),
        login.provider == MediaServerProvider::Jellyfin,
        scale
      ),
      action(
        state,
        Control::Emby,
        "Emby".to_owned(),
        login.provider == MediaServerProvider::Emby,
        scale
      )
    ]
    .spacing(16.0 * scale),
    field(state, Field::Server, Control::Server, scale),
  ]
  .spacing(20.0 * scale)
  .width(Fill);
  if login.provider == MediaServerProvider::Jellyfin {
    form = form.push(
      (row![
        action(
          state,
          Control::QuickConnect,
          state.t("login-quick-connect"),
          login.method == LoginMethod::QuickConnect,
          scale
        ),
        action(
          state,
          Control::PasswordMethod,
          state.t("login-password"),
          login.method == LoginMethod::Password,
          scale
        )
      ]
      .spacing(16.0 * scale))
      .boxed(),
    );
  }
  if login.method == LoginMethod::Password {
    form = form.push(
      (row![
        field(state, Field::Username, Control::Username, scale),
        field(state, Field::Password, Control::Password, scale)
      ]
      .spacing(20.0 * scale))
      .boxed(),
    );
    form = form.push(
      (row![
        action(
          state,
          Control::Remember,
          state.t(if login.remember {
            "login-remember-on"
          } else {
            "login-remember-off"
          }),
          login.remember,
          scale
        ),
        action(
          state,
          Control::ShowPassword,
          state.t(if state.tv.account.show_password {
            "tv-account-hide-password"
          } else {
            "tv-account-show-password"
          }),
          state.tv.account.show_password,
          scale
        )
      ]
      .spacing(16.0 * scale))
      .boxed(),
    );
  } else {
    form = form.push(
      (text(state.t("login-quick-connect-description"))
        .size(style::META * scale)
        .color(style::PALETTE.text.metadata))
      .boxed(),
    );
    match &login.quick_connect {
      QuickConnectState::Waiting(code) => {
        form = form
          .push(
            (text(code)
              .font(HEADING_FONT)
              .size(56.0 * scale)
              .color(style::PALETTE.text.heading))
            .boxed(),
          )
          .push(
            (text(state.t("login-code-instructions"))
              .size(style::BODY * scale)
              .color(style::PALETTE.text.body))
            .boxed(),
          );
      }
      QuickConnectState::Requesting | QuickConnectState::Approving => {
        form = form.push(
          (text(
            state.t(if login.quick_connect == QuickConnectState::Requesting {
              "login-requesting-code"
            } else {
              "login-approving"
            }),
          )
          .size(style::BODY * scale))
          .boxed(),
        );
      }
      _ => {}
    }
  }
  if let Some(error) = login.error.as_ref().or(state.accounts.error.as_ref()) {
    form = form.push(
      (text(state.kernel.locale.message(error))
        .size(style::META * scale)
        .color(style::PALETTE.colors.error))
      .boxed(),
    );
  }
  if quick_connect_live(state) {
    form = form.push(
      (action(
        state,
        Control::CancelQuickConnect,
        state.t("common-cancel"),
        false,
        scale,
      ))
      .boxed(),
    );
  } else {
    let label = if busy(state) {
      "login-signing-in"
    } else if login.method == LoginMethod::QuickConnect {
      "login-request-code"
    } else if add {
      "account-connect-switch"
    } else {
      "login-sign-in"
    };
    form = form.push((action(state, Control::Submit, state.t(label), true, scale)).boxed());
  }
  form = form.push(
    (action(
      state,
      if add { Control::Close } else { Control::ExitTv },
      state.t(if add {
        "common-cancel"
      } else {
        "tv-account-desktop"
      }),
      false,
      scale,
    ))
    .boxed(),
  );
  if !add {
    if login.profiles_loading {
      form = form.push((text(state.t("login-loading-saved")).size(style::META * scale)).boxed());
    }
    if !login.profiles.is_empty() {
      form = form.push(
        (text(state.t("login-saved"))
          .size(style::SECTION * scale)
          .font(HEADING_FONT))
        .boxed(),
      );
      for (index, profile) in login.profiles.iter().enumerate() {
        form = form.push(
          (column![
            row![
              action(
                state,
                Control::Profile(index),
                if login.busy_profile.as_ref() == Some(profile.key()) {
                  state.t("login-checking-saved")
                } else {
                  profile.title()
                },
                false,
                scale
              ),
              container(action(
                state,
                Control::Remove(index),
                state.t("account-sign-out"),
                false,
                scale
              ))
              .width(220.0 * scale)
            ]
            .spacing(16.0 * scale),
            text(profile.subtitle())
              .size(style::META * scale)
              .color(style::PALETTE.text.metadata)
          ]
          .spacing(8.0 * scale))
          .boxed(),
        );
      }
    }
  }
  form.boxed()
}

fn confirmation(state: &State, scale: f32) -> Element<'_, AppMessage> {
  let Some(confirmation) = accounts::view(state).confirmation else {
    return iced::widget::Column::<Element<'_, AppMessage>>::new().boxed();
  };
  let account = confirmation
    .account
    .map_or_else(|| state.t("account-this-account"), str::to_owned);
  let (title, detail) = match confirmation.kind {
    ConfirmationKind::SwitchAccount => (
      state.t("account-switch"),
      state.format("account-confirm-switch", &[("account", account.into())]),
    ),
    ConfirmationKind::ConnectAndSwitch => (
      state.t("account-connect-switch"),
      state.t("account-confirm-connect-switch"),
    ),
    ConfirmationKind::Disconnect => (
      state.t("account-disconnect"),
      state.t("account-confirm-disconnect"),
    ),
    ConfirmationKind::SignOut => (
      state.t("account-sign-out"),
      state.format(
        if confirmation.active_profile {
          "account-confirm-signout-active"
        } else {
          "account-confirm-signout"
        },
        &[("account", account.into())],
      ),
    ),
  };
  let mut body = column![
    heading(title, scale),
    text(detail)
      .size(style::BODY * scale)
      .color(style::PALETTE.text.body)
  ]
  .spacing(style::GAP * scale);
  if confirmation.kind == ConfirmationKind::SignOut {
    body = body.push(
      (action(
        state,
        Control::DeleteWatchlist,
        state.t("account-delete-watchlist"),
        confirmation.delete_watchlist,
        scale,
      ))
      .boxed(),
    );
    body = body.push(
      (text(state.t(if confirmation.delete_watchlist {
        "tv-account-watchlist-delete"
      } else {
        "tv-account-watchlist-keep"
      }))
      .size(style::META * scale)
      .color(style::PALETTE.text.metadata))
      .boxed(),
    );
  }
  body
    .push(
      (row![
        action(
          state,
          Control::Cancel,
          state.t("common-cancel"),
          false,
          scale
        ),
        action(
          state,
          Control::Confirm,
          state.t("account-confirm"),
          false,
          scale
        )
      ]
      .spacing(20.0 * scale))
      .boxed(),
    )
    .boxed()
}

pub fn login_view(state: &State) -> Element<'_, AppMessage> {
  responsive(move |bounds| -> Element<'_, AppMessage> {
    let scale = style::scale(bounds.width);
    container(
      scrollable(container(form(state, scale)).width(iced::Length::Fill.max(1120.0 * scale)))
        .smooth_scroll(false)
        .id("tv-account-scroll")
        .on_scroll(|viewport| message(Message::Scrolled(viewport.viewport.absolute_offset().y)))
        .width(Fill)
        .height(Fill)
        .style(jellypilot_ui::theme::scrollable),
    )
    .padding([style::SAFE_Y * scale, style::SAFE_X * scale])
    .width(Fill)
    .height(Fill)
    .center_x(Fill)
    .style(style::canvas)
    .boxed()
  })
  .boxed()
}

pub fn modal_layer(state: &State) -> Element<'_, AppMessage> {
  if !modal_open(state) {
    return space().boxed();
  }
  opaque(responsive(move |bounds| -> Element<'_, AppMessage> {
    let scale = style::scale(bounds.width);
    let content = if accounts::view(state).confirmation.is_some() {
      confirmation(state, scale)
    } else {
      form(state, scale)
    };
    container(
      scrollable(
        container(content)
          .width(iced::Length::Fill.max(1120.0 * scale))
          .padding(36.0 * scale)
          .style(style::panel),
      )
      .smooth_scroll(false)
      .id("tv-account-scroll")
      .on_scroll(|viewport| message(Message::Scrolled(viewport.viewport.absolute_offset().y)))
      .style(jellypilot_ui::theme::scrollable),
    )
    .padding([style::SAFE_Y * scale, style::SAFE_X * scale])
    .width(Fill)
    .height(Fill)
    .center_x(Fill)
    .center_y(Fill)
    .style(style::canvas)
    .boxed()
  }))
  .boxed()
}

fn reveal(state: &State) -> Task<AppMessage> {
  use iced::advanced::widget;
  struct Reveal {
    epoch: u64,
    control: Control,
    offset: f32,
    target: Option<iced::Rectangle>,
    viewport: Option<(iced::Rectangle, iced::Rectangle)>,
  }
  impl widget::Operation<AppMessage> for Reveal {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation<AppMessage>)) {
      visit(self);
    }
    fn container(
      &mut self,
      id: Option<&widget::Id>,
      bounds: iced::Rectangle,
      _viewport: &iced::Rectangle,
    ) {
      if id == Some(&control_id(self.control)) {
        self.target = Some(bounds);
      }
    }
    fn scrollable(
      &mut self,
      id: Option<&widget::Id>,
      bounds: iced::Rectangle,
      content: iced::Size,
      _: iced::Vector,
      _: &mut dyn widget::operation::Scrollable,
    ) {
      let content = iced::Rectangle::new(bounds.position(), content);
      if id == Some(&widget::Id::new("tv-account-scroll")) {
        self.viewport = Some((bounds, content));
      }
    }
    fn finish(&self) -> widget::operation::Outcome<AppMessage> {
      let (Some(target), Some((viewport, content))) = (self.target, self.viewport) else {
        return widget::operation::Outcome::None;
      };
      let top = target.y - content.y;
      let offset = jellypilot_core::tv_navigation::reveal_offset(
        top,
        top + target.height,
        self.offset,
        viewport.height,
      );
      widget::operation::Outcome::Some(message(Message::Revealed {
        epoch: self.epoch,
        control: self.control,
        offset,
      }))
    }
  }
  widget::operate(Reveal {
    epoch: state.tv.account.epoch,
    control: state.tv.account.focus,
    offset: state.tv.account.offset,
    target: None,
    viewport: None,
  })
}
