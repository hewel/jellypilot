//! TV presentation: one focus owner, shared browse/detail/playback services.

pub(crate) mod account;
mod detail;
pub(crate) mod filters;
mod input;
pub(crate) mod lists;
mod navigation;
pub(crate) mod player;
#[cfg(target_os = "linux")]
pub(crate) mod recovery;
pub(crate) mod saved_browse;
pub(crate) mod search;
pub(crate) mod settings;
pub(crate) mod text_entry;
mod view;

pub use input::keyboard;
pub use view::view;

use iced::{Subscription, Task};
use jellypilot_core::config::UiMode;
use jellypilot_core::tv_navigation::Input;

use super::message::Message as AppMessage;
use super::state::{Destination, State};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Focus {
  Rail(usize),
  #[default]
  HeroPlay,
  HeroDetail,
  HeroWatchlist,
  Shelf {
    row: usize,
    item: usize,
  },
  Header(usize),
  Grid(u32),
  DetailBack,
  DetailPlay,
  DetailWatchlist,
  DetailFavorite,
  DetailMenu,
  DetailOverview,
  DetailEpisodesMore,
  DetailEpisodesRetry,
  Lists(lists::Focus),
  SavedBrowse(saved_browse::Focus),
  Season(usize),
  Episode(usize),
  Retry,
}

#[derive(Clone)]
pub enum Message {
  Input(Input),
  Player(player::Message),
  Account(account::Message),
  Lists(lists::Message),
  Settings(settings::Message),
  Search(search::Message),
  Filters(filters::Message),
  SavedBrowse(saved_browse::Message),
  #[cfg(target_os = "linux")]
  RecoveryActivate(recovery::Action),
  ConfirmPressed,
  ConfirmReleased,
  ConfirmHeld(u64),
  CancelPress,
  OpenMenu,
  ClockTick,
  Focus(Focus),
  Activate(Focus),
  Scrolled {
    offset: f32,
    browse: Option<(u64, u64)>,
  },
  Revealed {
    focus: Focus,
    destination: Destination,
    session: jellypilot_core::request_gate::SessionToken,
    browse: Option<(u64, u64)>,
    y: f32,
    horizontal: Option<(iced::widget::Id, f32)>,
  },
  HorizontalScrolled(iced::widget::Id, f32),
  OverviewMoved {
    destination: Destination,
    session: jellypilot_core::request_gate::SessionToken,
    direction: Input,
    offset: Option<f32>,
  },
}

#[derive(Default)]
pub struct Surface {
  pub player: player::Surface,
  pub account: account::Surface,
  pub lists: lists::Surface,
  pub settings: settings::Surface,
  pub search: search::Surface,
  pub filters: filters::Surface,
  pub saved_browse: saved_browse::Surface,
  #[cfg(target_os = "linux")]
  pub recovery: recovery::Surface,
  pub focus: Focus,
  content_focus: Focus,
  pub offset: f32,
  destination: Option<Destination>,
  memory: Vec<Memory>,
  horizontal: Vec<(iced::widget::Id, f32)>,
  was_playing: bool,
  focused_item: Option<String>,
  press: Option<ConfirmPress>,
  next_press: u64,
  detail_page: Option<(String, Option<String>, usize)>,
  detail_overview_expanded: bool,
  browse_currency: Option<(u64, u64)>,
}

pub(super) fn browse_currency(state: &State) -> Option<(u64, u64)> {
  if !matches!(
    state.shell.destination,
    Destination::Library { .. } | Destination::Search(_)
  ) {
    return None;
  }
  let browse = &state.full.as_ref()?.browse;
  Some((
    browse.session.as_ref()?.id(),
    browse.projection.as_ref()?.viewport_revision,
  ))
}

fn current_browse_currency(state: &State, receipt: Option<(u64, u64)>) -> bool {
  if receipt != browse_currency(state) {
    return false;
  }
  receipt.is_none_or(|(_, revision)| {
    state
      .full
      .as_ref()
      .and_then(|full| full.browse.session.as_ref())
      .is_some_and(|session| session.viewport_revision().ok() == Some(revision))
  })
}

struct ConfirmPress {
  token: u64,
  focus: Focus,
  destination: Destination,
  session: jellypilot_core::request_gate::SessionToken,
}

pub(super) fn browse_focus_visible(state: &State) -> bool {
  !player::upcoming::is_open(state)
    && !saved_browse::overlay_open(state)
    && !filters::is_open(state)
    && !state.tv.settings.open
    && !state.tv.search.open
    && !account::modal_open(state)
    && !lists::menu_open(state)
}

fn context_target(state: &State) -> bool {
  matches!(state.tv.focus, Focus::Lists(lists::Focus::Card(_)))
    || (matches!(
      state.tv.focus,
      Focus::Grid(_) | Focus::Shelf { .. } | Focus::Episode(_)
    ) && navigation::focused_item(state)
      .is_some_and(|item| !item.item_type.eq_ignore_ascii_case("BoxSet")))
}

fn open_menu(state: &mut State) -> Task<AppMessage> {
  if matches!(state.shell.destination, Destination::PersonalLists(_)) {
    lists::open_focused_menu(state)
  } else if let Some(item) = navigation::focused_item(state).cloned() {
    lists::open_menu(state, item)
  } else {
    Task::none()
  }
}

fn route_input(state: &mut State, input: Input) -> Task<AppMessage> {
  if saved_browse::overlay_open(state) {
    return saved_browse::input(state, input);
  }
  if player::upcoming::is_open(state) {
    return player::upcoming::input(state, input);
  }
  if filters::is_open(state) {
    return filters::input(state, input);
  }
  if state.tv.search.open {
    return search::input(state, input);
  }
  if state.tv.settings.open {
    return settings::input(state, input);
  }
  if lists::menu_open(state) {
    return lists::input(state, input);
  }
  if player::active(state) {
    return player::input(state, input);
  }
  if matches!(state.tv.focus, Focus::Lists(_)) {
    return lists::input(state, input);
  }
  if matches!(state.shell.destination, Destination::SavedBrowse)
    && !matches!(state.tv.focus, Focus::Rail(_))
  {
    return saved_browse::input(state, input);
  }
  if input == Input::Down && lists::focus_feedback(state) {
    return Task::none();
  }
  navigation::input(state, input)
}

struct Memory {
  destination: Destination,
  focus: Focus,
  offset: f32,
  horizontal: Vec<(iced::widget::Id, f32)>,
  focused_item: Option<String>,
  browse: Option<(u64, u64)>,
}

fn remember_horizontal(state: &mut State, id: iced::widget::Id, offset: f32) {
  if let Some((_, saved)) = state
    .tv
    .horizontal
    .iter_mut()
    .find(|(saved, _)| saved == &id)
  {
    *saved = offset;
  } else {
    state.tv.horizontal.push((id, offset));
  }
}

pub fn update(state: &mut State, message: Message) -> Task<AppMessage> {
  #[cfg(target_os = "linux")]
  if let Some(task) = recovery::update(state, &message) {
    state.tv.press = None;
    return task;
  }
  if let Message::Account(message) = message {
    return account::update(state, message);
  }
  if state.tv_mode()
    && (account::modal_open(state)
      || state.kernel.connection != jellypilot_auth::login::ConnectionPhase::Connected)
  {
    state.tv.press = None;
    return match message {
      Message::Input(input) => account::input(state, input),
      Message::ConfirmPressed => account::input(state, Input::Confirm),
      _ => Task::none(),
    };
  }
  if let Message::Player(message) = message {
    return player::update(state, message);
  }
  if !state.tv_mode()
    || state.kernel.connection != jellypilot_auth::login::ConnectionPhase::Connected
    || state.shell.quit_requested
    || super::accounts::content_mutations_blocked(&state.kernel)
    || super::accounts::blocking_modal(&state.accounts)
    || state.shell.pending_close.is_some()
    || state.shell.settings_open
    || state.shell.account_popover_open
  {
    return Task::none();
  }
  match message {
    Message::Player(_) | Message::Account(_) => Task::none(),
    #[cfg(target_os = "linux")]
    Message::RecoveryActivate(_) => Task::none(),
    Message::ClockTick => Task::none(),
    Message::Lists(message) => lists::update(state, message),
    Message::Settings(message) => settings::update(state, message),
    Message::Search(message) => search::update(state, message),
    Message::Filters(message) => filters::update(state, message),
    Message::SavedBrowse(message) => saved_browse::update(state, message),
    Message::Input(input) => {
      state.tv.press = None;
      route_input(state, input)
    }
    Message::CancelPress => {
      state.tv.press = None;
      Task::none()
    }
    Message::ConfirmPressed => {
      if state.tv.press.is_some() {
        return Task::none();
      }
      if !browse_focus_visible(state) || player::active(state) || !context_target(state) {
        return route_input(state, Input::Confirm);
      }
      state.tv.next_press = state.tv.next_press.wrapping_add(1);
      let token = state.tv.next_press;
      state.tv.press = Some(ConfirmPress {
        token,
        focus: state.tv.focus,
        destination: state.shell.destination.clone(),
        session: state.kernel.request_gate.current_session(),
      });
      Task::perform(
        async move {
          tokio::time::sleep(std::time::Duration::from_millis(650)).await;
          token
        },
        |token| AppMessage::Tv(Message::ConfirmHeld(token)),
      )
    }
    Message::ConfirmReleased => {
      let Some(press) = state.tv.press.take() else {
        return Task::none();
      };
      if browse_focus_visible(state)
        && !player::active(state)
        && press.focus == state.tv.focus
        && press.destination == state.shell.destination
        && press.session == state.kernel.request_gate.current_session()
      {
        route_input(state, Input::Confirm)
      } else {
        Task::none()
      }
    }
    Message::ConfirmHeld(token) => {
      let current = state.tv.press.as_ref().is_some_and(|press| {
        press.token == token
          && press.focus == state.tv.focus
          && press.destination == state.shell.destination
          && press.session == state.kernel.request_gate.current_session()
      });
      if current && browse_focus_visible(state) && !player::active(state) {
        state.tv.press = None;
        open_menu(state)
      } else {
        Task::none()
      }
    }
    Message::OpenMenu => {
      state.tv.press = None;
      if browse_focus_visible(state) && !player::active(state) {
        open_menu(state)
      } else {
        Task::none()
      }
    }
    Message::Focus(focus) => {
      if !browse_focus_visible(state) {
        return Task::none();
      }
      state.tv.focus = focus;
      state.tv.focused_item = None;
      Task::none()
    }
    Message::Activate(focus) => {
      if !browse_focus_visible(state) {
        return Task::none();
      }
      state.tv.focus = focus;
      state.tv.focused_item = None;
      navigation::activate(state, focus)
    }
    Message::Scrolled { offset, browse } => {
      if !current_browse_currency(state, browse) {
        return Task::none();
      }
      state.tv.offset = offset;
      Task::none()
    }
    Message::Revealed {
      focus,
      destination,
      session,
      browse,
      y,
      horizontal,
    } => {
      if focus != state.tv.focus
        || destination != state.shell.destination
        || session != state.kernel.request_gate.current_session()
        || !current_browse_currency(state, browse)
      {
        return Task::none();
      }
      state.tv.offset = y;
      if let Some((id, offset)) = &horizontal {
        remember_horizontal(state, id.clone(), *offset);
      }
      let horizontal = horizontal.map_or_else(Task::none, |(id, x)| {
        iced::widget::operation::scrollable::scroll_to(
          id,
          iced::widget::operation::scrollable::AbsoluteOffset { x, y: 0.0 },
          iced::advanced::widget::operation::Animation::Instant,
        )
      });
      Task::batch([navigation::restore_scroll(state), horizontal])
    }
    Message::HorizontalScrolled(id, offset) => {
      remember_horizontal(state, id, offset);
      Task::none()
    }
    Message::OverviewMoved {
      destination,
      session,
      direction,
      offset,
    } => {
      if destination != state.shell.destination
        || session != state.kernel.request_gate.current_session()
        || state.tv.focus != Focus::DetailOverview
        || !detail::overview_expanded(state)
      {
        return Task::none();
      }
      if let Some(offset) = offset {
        state.tv.offset = offset;
        navigation::restore_scroll(state)
      } else {
        state.tv.focus = if direction == Input::Down {
          detail::after_overview(state)
        } else {
          Focus::DetailBack
        };
        navigation::reveal_measured(state)
      }
    }
  }
}

pub fn reconcile(state: &mut State) -> Task<AppMessage> {
  if !state.tv_mode() {
    filters::close(state);
    saved_browse::leave(state);
    return Task::none();
  }
  if state.shell.pending_close.is_some()
    || state.shell.quit_requested
    || super::accounts::content_mutations_blocked(&state.kernel)
  {
    state.tv.press = None;
  }
  let account = account::reconcile(state);
  let settings = settings::reconcile(state);
  filters::reconcile(state);
  let destination = state.shell.destination.clone();
  let mut restore = false;
  let currency = browse_currency(state);
  let previous_currency = state.tv.browse_currency;
  if state.tv.destination.as_ref() == Some(&destination)
    && currency.is_some()
    && state.tv.browse_currency != currency
  {
    state.tv.offset = 0.0;
    state.tv.focused_item = None;
    if matches!(state.tv.focus, Focus::Grid(_)) {
      state.tv.focus = Focus::Header(0);
    }
    restore = true;
  }
  state.tv.browse_currency = currency;
  if state.tv.destination.as_ref() != Some(&destination) {
    if let Some(previous) = state.tv.destination.take() {
      state
        .tv
        .memory
        .retain(|saved| saved.destination != previous);
      state.tv.memory.push(Memory {
        destination: previous,
        focus: state.tv.focus,
        offset: state.tv.offset,
        horizontal: std::mem::take(&mut state.tv.horizontal),
        focused_item: state.tv.focused_item.take(),
        browse: previous_currency,
      });
      if state.tv.memory.len() > 32 {
        state.tv.memory.remove(0);
      }
    }
    let saved = state
      .tv
      .memory
      .iter()
      .find(|saved| saved.destination == destination && saved.browse == currency);
    state.tv.horizontal = saved
      .map(|saved| saved.horizontal.clone())
      .unwrap_or_default();
    state.tv.focused_item = saved.and_then(|saved| saved.focused_item.clone());
    let (focus, offset) = saved
      .map(|saved| (saved.focus, saved.offset))
      .unwrap_or_else(|| {
        (
          match destination {
            Destination::Detail(_) => Focus::DetailPlay,
            Destination::Library { .. } | Destination::Search(_) => Focus::Header(0),
            Destination::PersonalLists(_) => Focus::Lists(lists::Focus::Card(0)),
            Destination::SavedBrowse => Focus::SavedBrowse(saved_browse::Focus::Back),
            _ => Focus::HeroPlay,
          },
          0.0,
        )
      });
    state.tv.focus = focus;
    state.tv.content_focus = focus;
    state.tv.offset = offset;
    state.tv.destination = Some(destination);
    restore = true;
  }
  let playing = player::active(state);
  restore |= state.tv.was_playing && !playing;
  state.tv.was_playing = playing;
  let previous_focus = state.tv.focus;
  restore |= detail::reconcile_page(state);
  navigation::reconcile_focus(state);
  restore |= previous_focus != state.tv.focus;
  let lists = lists::reconcile(state);
  let saved_browse = saved_browse::reconcile(state);
  let player = player::reconcile(state);
  let browse = navigation::sync_browse(state);
  Task::batch([
    account,
    settings,
    lists,
    saved_browse,
    player,
    browse,
    if restore {
      navigation::restore_scroll(state).chain(navigation::reveal_measured(state))
    } else {
      Task::none()
    },
  ])
}

pub fn subscription(state: &State) -> Subscription<AppMessage> {
  let clock = if state.shell.window_id.is_some()
    && state.shell.images_visible
    && (!player::active(state) || state.tv.settings.open)
  {
    iced::time::every(std::time::Duration::from_secs(30))
      .map(|_| AppMessage::Tv(Message::ClockTick))
  } else {
    Subscription::none()
  };
  Subscription::batch([player::subscription(state), clock])
}

/// Removes presentation geometry before desktop browse resumes.
pub fn leave(state: &mut State) -> Task<AppMessage> {
  state.tv.press = None;
  #[cfg(target_os = "linux")]
  {
    state.tv.recovery = recovery::Surface::default();
  }
  lists::leave(state);
  settings::close(state);
  filters::close(state);
  saved_browse::leave(state);
  let search = search::close(state);
  let player = player::leave(state);
  if let Some(full) = state.full.as_mut() {
    full.browse.presentation_grid = None;
    full.browse.grid_viewport = None;
    full.browse.viewport.offset_y = 0.0;
    return Task::batch([
      player,
      search,
      super::browse::sync_scroll_window(
        &mut full.browse,
        &mut state.kernel,
        state.shell.window_size,
      ),
    ]);
  }
  Task::batch([player, search])
}

fn exit() -> AppMessage {
  AppMessage::UiModeSelected(UiMode::Desktop)
}

#[cfg(test)]
mod e2e_tests;
