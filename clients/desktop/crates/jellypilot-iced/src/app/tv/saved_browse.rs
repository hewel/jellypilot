//! TV presentation for the shared saved-query workflow; persistence and Apply stay in the SDK route.

use iced::widget::Widget as _;
use iced::widget::{
  button, column, container, mouse_area, opaque, responsive, row, scrollable, space, text, Column,
};
use iced::{Alignment, Element, Fill, Length, Size, Task};
use jellypilot_core::tv_navigation::{reveal_offset, Input};
use jellypilot_sdk::saved_browse::{SavedBrowseFilter, SavedBrowseId};
use jellypilot_ui::fonts::HEADING_FONT;
use jellypilot_ui::tv as style;
use jellypilot_ui::widgets::tv_focus::focus;

use super::{text_entry, AppMessage, Focus as TvFocus, State};
use crate::app::{saved_browse as shared, state::Destination};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordAction {
  Apply,
  Rename,
  Delete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
  #[default]
  Back,
  Reload,
  Record(SavedBrowseId, RecordAction),
  Summary(SavedBrowseId, usize),
  Identity(SavedBrowseId),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FormFocus {
  #[default]
  Name,
  Summary(usize),
  Cancel,
  Submit,
  Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditorIdentity {
  Save,
  Rename(SavedBrowseId),
}

#[derive(Default)]
pub struct Surface {
  serial: u64,
  records: Vec<SavedBrowseFilter>,
  presentation: Option<u64>,
  editor: Option<EditorIdentity>,
  keyboard: Option<text_entry::Surface>,
  form_focus: FormFocus,
  origin: Option<TvFocus>,
  conditions: bool,
  condition_focus: usize,
  index: usize,
  last_apply: Option<SavedBrowseId>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Scope {
  target: shared::Target,
  serial: u64,
  pending: bool,
}

#[derive(Clone)]
pub enum Message {
  Activate(Scope, Focus),
  Focus(Scope, Focus),
  Form(Scope, FormAction),
  Entry(Scope, text_entry::Message),
  Condition(Scope, usize),
  CloseConditions(Scope),
  Revealed(Scope, iced::widget::Id, iced::widget::Id, f32),
}

#[derive(Clone, Copy)]
pub enum FormAction {
  Name,
  Summary(usize),
  Cancel,
  Submit,
  Close,
}

fn message(message: Message) -> AppMessage {
  AppMessage::Tv(super::Message::SavedBrowse(message))
}
fn scope(state: &State) -> Scope {
  Scope {
    target: shared::target(state),
    serial: state.tv.saved_browse.serial,
    pending: state.saved_browse.pending.is_some(),
  }
}
fn admitted(state: &State) -> bool {
  state.tv_mode()
    && state.kernel.connection == jellypilot_auth::login::ConnectionPhase::Connected
    && state.shell.window_id.is_some()
    && !state.shell.quit_requested
    && state.shell.pending_close.is_none()
    && !crate::app::accounts::content_mutations_blocked(&state.kernel)
    && !crate::app::accounts::blocking_modal(&state.accounts)
    && !super::account::modal_open(state)
    && !state.tv.settings.open
    && !state.tv.search.open
    && !super::player::active(state)
    && !state.shell.settings_open
    && !state.shell.account_popover_open
    && !super::filters::is_open(state)
    && !super::player::upcoming::is_open(state)
}
fn route(state: &mut State, action: shared::Action) -> Task<AppMessage> {
  let message = shared::message(state, action);
  crate::app::update::route_message(state, message)
}
pub(super) fn tv_records(state: &State) -> Vec<&SavedBrowseFilter> {
  state
    .saved_browse
    .records
    .iter()
    .filter(|record| record.collection_type != jellypilot_media_server::VideoLibraryKind::BoxSets)
    .collect()
}
fn record(state: &State, id: SavedBrowseId) -> Option<&SavedBrowseFilter> {
  tv_records(state).into_iter().find(|record| record.id == id)
}
fn body_focus(state: &State) -> Focus {
  tv_records(state)
    .first()
    .map_or(Focus::Back, |record| Focus::Identity(record.id))
}
fn focused(state: &State) -> Focus {
  match state.tv.focus {
    TvFocus::SavedBrowse(focus) => focus,
    _ => body_focus(state),
  }
}
fn set_focus(state: &mut State, focus: Focus) {
  state.tv.focus = TvFocus::SavedBrowse(focus);
  state.tv.content_focus = state.tv.focus;
  if let Focus::Record(id, _) | Focus::Summary(id, _) | Focus::Identity(id) = focus {
    if let Some(index) = tv_records(state).iter().position(|record| record.id == id) {
      state.tv.saved_browse.index = index;
    }
  }
}

pub fn overlay_open(state: &State) -> bool {
  admitted(state) && (state.saved_browse.editor.is_some() || state.tv.saved_browse.conditions)
}

pub fn leave(state: &mut State) {
  let serial = state.tv.saved_browse.serial.wrapping_add(1);
  state.tv.saved_browse = Surface {
    serial,
    ..Surface::default()
  };
}

pub fn reconcile(state: &mut State) -> Task<AppMessage> {
  if !admitted(state) {
    if state.tv.saved_browse.conditions
      || state.tv.saved_browse.keyboard.is_some()
      || state.saved_browse.editor.is_some()
    {
      state.tv.saved_browse.serial = state.tv.saved_browse.serial.wrapping_add(1);
    }
    state.tv.saved_browse.conditions = false;
    state.tv.saved_browse.keyboard = None;
    return Task::none();
  }
  let editor = state
    .saved_browse
    .editor
    .as_ref()
    .map(|editor| match &editor.kind {
      shared::EditorKind::Save(_) => EditorIdentity::Save,
      shared::EditorKind::Rename(record) => EditorIdentity::Rename(record.id),
    });
  let visible_records: Vec<SavedBrowseFilter> = tv_records(state).into_iter().cloned().collect();
  let records_changed = state.tv.saved_browse.records != visible_records;
  let presentation_changed =
    state.tv.saved_browse.presentation != Some(state.saved_browse.presentation);
  let editor_changed = editor != state.tv.saved_browse.editor;
  if records_changed || presentation_changed || editor_changed {
    let surface = &mut state.tv.saved_browse;
    surface.serial = surface.serial.wrapping_add(1);
    surface.records = visible_records;
    surface.presentation = Some(state.saved_browse.presentation);
    if editor_changed {
      surface.keyboard = None;
      surface.form_focus = FormFocus::Name;
    }
    if editor.is_none() && surface.editor.is_some() {
      if let Some(origin) = surface.origin.take() {
        state.tv.focus = origin;
      }
    }
    surface.editor = editor;
  }
  if !matches!(state.shell.destination, Destination::Library { .. }) {
    state.tv.saved_browse.conditions = false;
  }
  if matches!(state.shell.destination, Destination::SavedBrowse) {
    if let TvFocus::SavedBrowse(
      old @ (Focus::Record(id, _) | Focus::Summary(id, _) | Focus::Identity(id)),
    ) = state.tv.focus
    {
      if record(state, id).is_none() {
        let action = match old {
          Focus::Record(_, action) => action,
          _ => RecordAction::Apply,
        };
        let visible = tv_records(state);
        let next = visible
          .get(
            state
              .tv
              .saved_browse
              .index
              .min(visible.len().saturating_sub(1)),
          )
          .map_or(Focus::Back, |record| Focus::Record(record.id, action));
        set_focus(state, next);
        return reveal(state);
      } else if let Some(index) = tv_records(state).iter().position(|record| record.id == id) {
        state.tv.saved_browse.index = index;
      }
    }
  }
  Task::none()
}

pub fn save_current(state: &mut State) -> Task<AppMessage> {
  if !admitted(state) || shared::current_preferences(state).is_none() {
    return Task::none();
  }
  state.tv.saved_browse.origin = Some(state.tv.focus);
  state.tv.saved_browse.conditions = false;
  state.tv.press = None;
  route(state, shared::Action::SaveCurrent)
}

pub fn open_conditions(state: &mut State) -> Task<AppMessage> {
  if !admitted(state) || shared::current_preferences(state).is_none() {
    return Task::none();
  }
  let surface = &mut state.tv.saved_browse;
  surface.conditions = true;
  surface.serial = surface.serial.wrapping_add(1);
  surface.condition_focus = 0;
  surface.origin = Some(state.tv.focus);
  state.tv.press = None;
  Task::none()
}

fn close_conditions(state: &mut State) {
  let surface = &mut state.tv.saved_browse;
  surface.conditions = false;
  surface.serial = surface.serial.wrapping_add(1);
  if let Some(origin) = surface.origin.take() {
    state.tv.focus = origin;
  }
}

pub fn conditions_label(state: &State) -> String {
  let mut label = state.t("saved-filters-conditions");
  if let Some(saved) = state.full.as_ref().and_then(|full| full.browse.saved()) {
    label.push_str(" · ");
    if saved.deleted {
      label.push_str(&state.format(
        "saved-filters-detached",
        &[("name", saved.filter.name.clone().into())],
      ));
    } else {
      label.push_str(&saved.filter.name);
    }
    if shared::modified(state) {
      label.push_str(" · ");
      label.push_str(&state.t("saved-filters-modified"));
    }
  }
  label
}

pub fn activate(state: &mut State, focus: Focus) -> Task<AppMessage> {
  if !admitted(state) || !matches!(state.shell.destination, Destination::SavedBrowse) {
    return Task::none();
  }
  set_focus(state, focus);
  match focus {
    Focus::Back => route(state, shared::Action::Back),
    Focus::Reload if state.saved_browse.pending.is_none() => route(state, shared::Action::Reload),
    Focus::Record(id, action)
      if state.saved_browse.pending.is_none() && record(state, id).is_some() =>
    {
      let action = match action {
        RecordAction::Apply => {
          state.tv.saved_browse.last_apply = Some(id);
          shared::RecordAction::Apply
        }
        RecordAction::Rename => {
          state.tv.saved_browse.origin = Some(TvFocus::SavedBrowse(focus));
          shared::RecordAction::Rename
        }
        RecordAction::Delete => shared::RecordAction::Delete,
      };
      route(state, shared::Action::Record { id, action })
    }
    _ => Task::none(),
  }
}

fn form(state: &mut State, action: FormAction) -> Task<AppMessage> {
  if state.saved_browse.editor.is_none() {
    return Task::none();
  }
  match action {
    FormAction::Cancel | FormAction::Close => route(state, shared::Action::CloseEditor),
    FormAction::Submit if state.saved_browse.pending.is_none() => {
      state.tv.saved_browse.form_focus = FormFocus::Submit;
      route(state, shared::Action::Submit)
    }
    FormAction::Name if state.saved_browse.pending.is_none() => {
      state.tv.saved_browse.keyboard = Some(text_entry::Surface::default());
      Task::batch([text_entry::unfocus(), reveal(state)])
    }
    FormAction::Summary(index) => {
      state.tv.saved_browse.form_focus = FormFocus::Summary(index);
      reveal(state)
    }
    _ => Task::none(),
  }
}

fn apply_entry(
  state: &mut State,
  action: Option<text_entry::Action>,
  task: Task<text_entry::Message>,
) -> Task<AppMessage> {
  let receipt = scope(state);
  let operation = task.map(move |entry| message(Message::Entry(receipt.clone(), entry)));
  let effect = match action {
    Some(text_entry::Action::Changed(value)) => route(state, shared::Action::NameChanged(value)),
    Some(text_entry::Action::Done) => {
      state.tv.saved_browse.keyboard = None;
      state.tv.saved_browse.form_focus = FormFocus::Submit;
      text_entry::unfocus()
    }
    Some(text_entry::Action::Cancel) => {
      state.tv.saved_browse.keyboard = None;
      state.tv.saved_browse.form_focus = FormFocus::Name;
      text_entry::unfocus()
    }
    None => Task::none(),
  };
  Task::batch([operation, effect, reveal(state)])
}

pub fn update(state: &mut State, event: Message) -> Task<AppMessage> {
  let receipt = match &event {
    Message::Activate(scope, _)
    | Message::Focus(scope, _)
    | Message::Form(scope, _)
    | Message::Entry(scope, _)
    | Message::Condition(scope, _)
    | Message::CloseConditions(scope)
    | Message::Revealed(scope, _, _, _) => scope,
  };
  if !admitted(state) || *receipt != scope(state) {
    return Task::none();
  }
  match event {
    Message::Activate(_, focus) if !overlay_open(state) => activate(state, focus),
    Message::Focus(_, focus) if !overlay_open(state) => {
      set_focus(state, focus);
      Task::none()
    }
    Message::Form(_, action) => form(state, action),
    Message::Entry(_, entry) if state.saved_browse.pending.is_none() => {
      let Some(name) = state
        .saved_browse
        .editor
        .as_ref()
        .map(|editor| editor.name.clone())
      else {
        return Task::none();
      };
      let Some(keyboard) = state.tv.saved_browse.keyboard.as_mut() else {
        return Task::none();
      };
      let (action, task) = text_entry::update(keyboard, &name, entry);
      apply_entry(state, action, task)
    }
    Message::CloseConditions(_) => {
      close_conditions(state);
      Task::none()
    }
    Message::Condition(_, index)
      if state.tv.saved_browse.conditions && state.saved_browse.pending.is_none() =>
    {
      state.tv.saved_browse.condition_focus = index;
      let Some(preferences) = shared::current_preferences(state) else {
        return Task::none();
      };
      let conditions = shared::conditions(state, &preferences);
      if index == conditions.len() {
        return route(state, shared::Action::ClearConditions);
      }
      if let Some((condition, _, true)) = conditions.get(index) {
        return route(state, shared::Action::RemoveCondition(*condition));
      }
      Task::none()
    }
    Message::Revealed(_, id, target, y) if y.is_finite() && target == reveal_target(state).0 => {
      iced::widget::operation::scrollable::scroll_to(
        id,
        iced::widget::operation::scrollable::AbsoluteOffset { x: 0.0, y },
        iced::advanced::widget::operation::Animation::Instant,
      )
    }
    _ => Task::none(),
  }
}

pub fn input(state: &mut State, input: Input) -> Task<AppMessage> {
  if !admitted(state) {
    return Task::none();
  }
  if state.saved_browse.editor.is_some() {
    if state.tv.saved_browse.keyboard.is_some() {
      let name = state.saved_browse.editor.as_ref().unwrap().name.clone();
      let keyboard = state.tv.saved_browse.keyboard.as_mut().unwrap();
      let (action, task) = text_entry::input(keyboard, &name, input);
      return apply_entry(state, action, task);
    }
    let focus = state.tv.saved_browse.form_focus;
    if input == Input::Back {
      return form(state, FormAction::Cancel);
    }
    if input == Input::Confirm {
      return form(
        state,
        match focus {
          FormFocus::Name => FormAction::Name,
          FormFocus::Summary(index) => FormAction::Summary(index),
          FormFocus::Cancel => FormAction::Cancel,
          FormFocus::Submit => FormAction::Submit,
          FormFocus::Close => FormAction::Close,
        },
      );
    }
    state.tv.saved_browse.form_focus = match (focus, input) {
      (FormFocus::Close, Input::Down) => FormFocus::Name,
      (FormFocus::Name, Input::Up) => FormFocus::Close,
      (FormFocus::Name, Input::Down) => FormFocus::Summary(0),
      (FormFocus::Summary(0), Input::Up) => FormFocus::Name,
      (FormFocus::Summary(index), Input::Up) => FormFocus::Summary(index - 1),
      (FormFocus::Summary(index), Input::Down) if index < 6 => FormFocus::Summary(index + 1),
      (FormFocus::Summary(_), Input::Down) => FormFocus::Submit,
      (FormFocus::Submit | FormFocus::Cancel, Input::Up) => FormFocus::Summary(6),
      (FormFocus::Submit, Input::Left) => FormFocus::Cancel,
      (FormFocus::Cancel, Input::Right) => FormFocus::Submit,
      _ => focus,
    };
    return reveal(state);
  }
  if state.tv.saved_browse.conditions {
    let count = shared::current_preferences(state).map_or(0, |preferences| {
      shared::conditions(state, &preferences).len()
    });
    let focused = state.tv.saved_browse.condition_focus;
    match input {
      Input::Back => close_conditions(state),
      Input::Confirm if focused > count => close_conditions(state),
      Input::Confirm => return update(state, Message::Condition(scope(state), focused)),
      Input::Up => state.tv.saved_browse.condition_focus = focused.saturating_sub(1),
      Input::Down => state.tv.saved_browse.condition_focus = (focused + 1).min(count + 1),
      _ => {}
    }
    return reveal(state);
  }
  if !matches!(state.shell.destination, Destination::SavedBrowse) {
    return Task::none();
  }
  let old = focused(state);
  if input == Input::Back {
    return activate(state, Focus::Back);
  }
  if input == Input::Confirm {
    return activate(state, old);
  }
  let records = tv_records(state);
  let next = match (old, input) {
    (Focus::Back, Input::Right) => Focus::Reload,
    (Focus::Reload, Input::Left) => Focus::Back,
    (Focus::Back | Focus::Reload, Input::Down) => body_focus(state),
    (Focus::Record(id, _), Input::Up) => Focus::Summary(id, 6),
    (Focus::Summary(id, index), Input::Down) if index < 6 => Focus::Summary(id, index + 1),
    (Focus::Summary(id, _), Input::Down) => Focus::Record(id, RecordAction::Apply),
    (Focus::Summary(id, index), Input::Up) if index > 0 => Focus::Summary(id, index - 1),
    (Focus::Summary(id, _), Input::Up) => Focus::Identity(id),
    (Focus::Identity(id), Input::Down) => Focus::Summary(id, 0),
    (Focus::Identity(id), Input::Up) => records
      .iter()
      .position(|record| record.id == id)
      .and_then(|index| index.checked_sub(1))
      .and_then(|index| records.get(index))
      .map_or(Focus::Back, |record| {
        Focus::Record(record.id, RecordAction::Apply)
      }),
    (Focus::Record(id, action), Input::Down) => {
      let index = records
        .iter()
        .position(|record| record.id == id)
        .unwrap_or(0);
      records
        .get(index + 1)
        .map_or(Focus::Record(id, action), |record| {
          Focus::Identity(record.id)
        })
    }
    (Focus::Record(id, RecordAction::Apply), Input::Right) => {
      Focus::Record(id, RecordAction::Rename)
    }
    (Focus::Record(id, RecordAction::Rename), Input::Right) => {
      Focus::Record(id, RecordAction::Delete)
    }
    (Focus::Record(id, RecordAction::Delete), Input::Left) => {
      Focus::Record(id, RecordAction::Rename)
    }
    (Focus::Record(id, RecordAction::Rename), Input::Left) => {
      Focus::Record(id, RecordAction::Apply)
    }
    (
      Focus::Record(_, RecordAction::Apply)
      | Focus::Summary(_, _)
      | Focus::Identity(_)
      | Focus::Back,
      Input::Left,
    ) => {
      state.tv.content_focus = state.tv.focus;
      state.tv.focus = TvFocus::Rail(
        super::navigation::rail_actions(state)
          .iter()
          .position(|action| *action == super::navigation::RailAction::SavedBrowse)
          .unwrap_or(0),
      );
      return super::navigation::reveal_rail(state);
    }
    _ => old,
  };
  set_focus(state, next);
  reveal(state)
}

fn control<'a>(
  label: String,
  focused: bool,
  enabled: bool,
  event: Message,
  id: iced::widget::Id,
  scale: f32,
) -> Element<'a, AppMessage> {
  container(focus(focused, move |progress| {
    button(
      text(label.clone())
        .size(style::BODY * scale)
        .color(if enabled || focused {
          style::foreground(style::PALETTE, progress, false)
        } else {
          style::PALETTE.text.muted
        }),
    )
    .padding([12.0 * scale, 20.0 * scale])
    .width(Fill)
    .height(Length::Fit.min(style::CONTROL * scale))
    .style(move |theme, status| {
      style::button_progress(style::PALETTE, progress, false)(
        theme,
        if status == button::Status::Disabled && progress > 0.0 {
          button::Status::Active
        } else {
          status
        },
      )
    })
    .on_press_maybe(enabled.then(|| message(event.clone())))
    .boxed()
  }))
  .width(Fill)
  .id(id)
  .boxed()
}
fn focus_id(focus: Focus) -> iced::widget::Id {
  iced::widget::Id::from(format!("tv-saved-{focus:?}"))
}
fn form_id(focus: FormFocus) -> iced::widget::Id {
  iced::widget::Id::from(format!("tv-saved-form-{focus:?}"))
}
fn condition_id(index: usize) -> iced::widget::Id {
  iced::widget::Id::from(format!("tv-saved-condition-{index}"))
}
fn hint<'a>(state: &State, value: &'a crate::i18n::UiText, scale: f32) -> Element<'a, AppMessage> {
  text(state.kernel.locale.message(value))
    .size(style::META * scale)
    .color(style::PALETTE.colors.error)
    .boxed()
}
fn library(state: &State, name: &str) -> String {
  state.format("saved-filters-library", &[("name", name.to_owned().into())])
}

pub fn view(state: &State) -> Element<'_, AppMessage> {
  let scale = style::scale(state.shell.window_size.width);
  let receipt = scope(state);
  let pending = state.saved_browse.pending.is_some();
  let active = !matches!(state.tv.focus, TvFocus::Rail(_)) && !overlay_open(state);
  let header = row![
    text(state.t("saved-filters-title"))
      .font(HEADING_FONT)
      .size(style::TITLE * scale),
    space().width(Fill),
    control(
      state.t("common-back"),
      active && focused(state) == Focus::Back,
      true,
      Message::Activate(receipt.clone(), Focus::Back),
      focus_id(Focus::Back),
      scale
    ),
    control(
      state.t("common-retry"),
      active && focused(state) == Focus::Reload,
      !pending,
      Message::Activate(receipt.clone(), Focus::Reload),
      focus_id(Focus::Reload),
      scale
    ),
  ]
  .spacing(16.0 * scale)
  .align_y(Alignment::Center);
  let mut body = column![text(state.t("saved-filters-description")).size(style::META * scale)]
    .spacing(24.0 * scale);
  if let Some(error) = &state.saved_browse.error {
    body = body.push((hint(state, error, scale)).boxed());
  }
  if pending {
    body = body.push((text(state.t("common-loading")).size(style::META * scale)).boxed());
  }
  let visible_records = tv_records(state);
  if state.saved_browse.loaded && visible_records.is_empty() {
    body = body.push((text(state.t("saved-filters-empty")).size(style::BODY * scale)).boxed());
  }
  for record in visible_records {
    let identity = Focus::Identity(record.id);
    let mut item = column![control(
      format!("{}\n{}", record.name, library(state, &record.library_name)),
      active && focused(state) == identity,
      true,
      Message::Focus(receipt.clone(), identity),
      focus_id(identity),
      scale
    )]
    .spacing(12.0 * scale);
    for (index, (_, label, _)) in shared::conditions(state, &record.preferences)
      .into_iter()
      .enumerate()
    {
      let focus = Focus::Summary(record.id, index);
      item = item.push(
        (control(
          label,
          active && focused(state) == focus,
          true,
          Message::Focus(receipt.clone(), focus),
          focus_id(focus),
          scale,
        ))
        .boxed(),
      );
    }
    let mut actions = iced::widget::Row::<Element<'_, AppMessage>>::new().spacing(16.0 * scale);
    for action in [
      RecordAction::Apply,
      RecordAction::Rename,
      RecordAction::Delete,
    ] {
      let focus = Focus::Record(record.id, action);
      let retry = action == RecordAction::Apply
        && state.tv.saved_browse.last_apply == Some(record.id)
        && state
          .saved_browse
          .error
          .as_ref()
          .is_some_and(|error| error.id() == "saved-filters-apply-failed");
      let key = if retry {
        "common-retry"
      } else {
        match action {
          RecordAction::Apply => "saved-filters-apply",
          RecordAction::Rename => "saved-filters-rename",
          RecordAction::Delete => "saved-filters-delete",
        }
      };
      actions = actions.push(
        (mouse_area(control(
          state.t(key),
          active && focused(state) == focus,
          !pending,
          Message::Activate(receipt.clone(), focus),
          focus_id(focus),
          scale,
        ))
        .on_enter(message(Message::Focus(receipt.clone(), focus))))
        .boxed(),
      );
    }
    body = body.push(item.push(actions.boxed()).boxed());
  }
  let body = crate::app::view::playback_tools::guard_scope(receipt, body);
  column![
    header,
    scrollable(body)
      .smooth_scroll(false)
      .id("tv-saved-manager")
      .height(Fill)
  ]
  .spacing(24.0 * scale)
  .height(Fill)
  .boxed()
}

fn editor_preferences(
  editor: &shared::Editor,
) -> (&str, &jellypilot_core::browse_model::BrowsePreferences) {
  match &editor.kind {
    shared::EditorKind::Save(draft) => (&draft.library_name, &draft.preferences),
    shared::EditorKind::Rename(record) => (&record.library_name, &record.preferences),
  }
}

pub fn overlay(state: &State) -> Option<Element<'_, AppMessage>> {
  if !overlay_open(state) {
    return None;
  }
  Some(
    opaque(responsive(move |bounds| {
      let scale = style::scale(bounds.width);
      if state.saved_browse.editor.is_some() {
        editor_view(state, bounds, scale)
      } else {
        conditions_view(state, bounds, scale)
      }
    }))
    .boxed(),
  )
}

fn editor_view(state: &State, bounds: Size, scale: f32) -> Element<'_, AppMessage> {
  let editor = state.saved_browse.editor.as_ref().expect("editor overlay");
  let receipt = scope(state);
  let pending = state.saved_browse.pending.is_some();
  let keyboard = state.tv.saved_browse.keyboard.as_ref();
  let focus = state.tv.saved_browse.form_focus;
  let header = row![
    text(
      state.t(if matches!(editor.kind, shared::EditorKind::Save(_)) {
        "saved-filters-save-title"
      } else {
        "saved-filters-rename-title"
      })
    )
    .font(HEADING_FONT)
    .size(style::TITLE * scale),
    space().width(Fill),
    container(control(
      state.t("common-close"),
      keyboard.is_none() && focus == FormFocus::Close,
      true,
      Message::Form(receipt.clone(), FormAction::Close),
      form_id(FormFocus::Close),
      scale
    ))
    .width(200.0 * scale)
  ]
  .spacing(16.0 * scale)
  .align_y(Alignment::Center);
  let mut body = Column::<Element<'_, AppMessage>>::new().spacing(20.0 * scale);
  if let Some(keyboard) = keyboard {
    let capture = receipt.clone();
    let keyboard = text_entry::view(
      keyboard,
      state.kernel.locale,
      state.t("saved-filters-name-placeholder"),
      &editor.name,
      false,
      !pending,
      scale,
    )
    .map(move |entry| message(Message::Entry(capture.clone(), entry)))
    .boxed();
    body = body.push(
      (if pending {
        jellypilot_ui::widgets::inert::inert(keyboard)
      } else {
        keyboard
      })
      .boxed(),
    );
  } else {
    body = body.push(
      (control(
        format!(
          "{}: {}",
          state.t("saved-filters-name"),
          if editor.name.is_empty() {
            state.t("saved-filters-name-placeholder")
          } else {
            editor.name.clone()
          }
        ),
        focus == FormFocus::Name,
        !pending,
        Message::Form(receipt.clone(), FormAction::Name),
        form_id(FormFocus::Name),
        scale,
      ))
      .boxed(),
    );
    let (name, preferences) = editor_preferences(editor);
    body = body.push((text(library(state, name)).size(style::BODY * scale)).boxed());
    for (index, (_, label, _)) in shared::conditions(state, preferences)
      .into_iter()
      .enumerate()
    {
      body = body.push(
        (control(
          label,
          focus == FormFocus::Summary(index),
          true,
          Message::Form(receipt.clone(), FormAction::Summary(index)),
          form_id(FormFocus::Summary(index)),
          scale,
        ))
        .boxed(),
      );
    }
  }
  if let Some(error) = &editor.error {
    body = body.push((hint(state, error, scale)).boxed());
  }
  if pending {
    body = body.push((text(state.t("common-loading")).size(style::META * scale)).boxed());
  }
  let body = crate::app::view::playback_tools::guard_scope(receipt.clone(), body);
  let footer = row![
    control(
      state.t("common-cancel"),
      keyboard.is_none() && focus == FormFocus::Cancel,
      true,
      Message::Form(receipt.clone(), FormAction::Cancel),
      form_id(FormFocus::Cancel),
      scale
    ),
    control(
      state.t(if matches!(editor.kind, shared::EditorKind::Save(_)) {
        "saved-filters-save"
      } else {
        "saved-filters-rename"
      }),
      keyboard.is_none() && focus == FormFocus::Submit,
      !pending,
      Message::Form(receipt.clone(), FormAction::Submit),
      form_id(FormFocus::Submit),
      scale
    ),
  ]
  .spacing(20.0 * scale);
  let footer = crate::app::view::playback_tools::guard_scope(receipt, footer);
  modal_frame(
    header.boxed(),
    body,
    Some(footer),
    bounds,
    scale,
    1280.0,
    "tv-saved-editor",
  )
}

fn conditions_view(state: &State, bounds: Size, scale: f32) -> Element<'_, AppMessage> {
  let receipt = scope(state);
  let preferences = shared::current_preferences(state).unwrap_or_default();
  let conditions = shared::conditions(state, &preferences);
  let focused = state.tv.saved_browse.condition_focus;
  let mut body = Column::<Element<'_, AppMessage>>::new().spacing(24.0 * scale);
  if state
    .full
    .as_ref()
    .is_some_and(|full| full.browse.saved().is_some())
  {
    body = body.push((text(conditions_label(state)).size(style::BODY * scale)).boxed());
  }
  for (index, (condition, label, removable)) in conditions.iter().enumerate() {
    let label = if *removable {
      format!(
        "{label}\n{}",
        state.format(
          "saved-filters-remove-condition",
          &[("name", state.t(condition_name(*condition)).into())]
        )
      )
    } else {
      label.clone()
    };
    body = body.push(
      (control(
        label,
        focused == index,
        *removable && state.saved_browse.pending.is_none(),
        Message::Condition(receipt.clone(), index),
        condition_id(index),
        scale,
      ))
      .boxed(),
    );
  }
  let body = crate::app::view::playback_tools::guard_scope(receipt.clone(), body);
  let header = row![
    text(state.t("saved-filters-conditions"))
      .font(HEADING_FONT)
      .size(style::SECTION * scale),
    space().width(Fill),
    container(control(
      state.t("common-close"),
      focused == conditions.len() + 1,
      true,
      Message::CloseConditions(receipt.clone()),
      condition_id(conditions.len() + 1),
      scale
    ))
    .width(180.0 * scale)
  ]
  .spacing(16.0 * scale)
  .align_y(Alignment::Center);
  let footer = control(
    state.t("saved-filters-clear"),
    focused == conditions.len(),
    conditions.iter().any(|(_, _, removable)| *removable),
    Message::Condition(receipt.clone(), conditions.len()),
    condition_id(conditions.len()),
    scale,
  );
  let footer = crate::app::view::playback_tools::guard_scope(receipt, footer);
  modal_frame(
    header.boxed(),
    body,
    Some(footer),
    bounds,
    scale,
    960.0,
    "tv-saved-conditions",
  )
}

fn condition_name(condition: shared::Condition) -> &'static str {
  match condition {
    shared::Condition::Sort => "saved-filters-sort",
    shared::Condition::Direction => "saved-filters-direction",
    shared::Condition::Played => "saved-filters-played",
    shared::Condition::Favorites => "saved-filters-favorites",
    shared::Condition::Quality => "saved-filters-quality",
    shared::Condition::Country => "saved-filters-country",
    shared::Condition::Genre => "saved-filters-genre",
  }
}

fn modal_frame<'a>(
  header: Element<'a, AppMessage>,
  body: Element<'a, AppMessage>,
  footer: Option<Element<'a, AppMessage>>,
  bounds: Size,
  scale: f32,
  width: f32,
  id: &'static str,
) -> Element<'a, AppMessage> {
  let gap = if bounds.height < 384.0 * scale {
    4.0
  } else if bounds.height < 480.0 * scale {
    12.0
  } else {
    24.0
  } * scale;
  let mut content = column![
    header,
    container(
      scrollable(body)
        .smooth_scroll(false)
        .id("tv-saved-modal-body")
        .height(Fill)
    )
    .id("tv-saved-modal-viewport")
    .height(Fill)
  ];
  if let Some(footer) = footer {
    content = content.push((footer).boxed());
  }
  let content = content.spacing(gap).width(Fill).height(Fill);
  container(
    container(content)
      .width(Length::Fill.max(width * scale))
      .height(Fill)
      .id(id),
  )
  .width(Fill)
  .height(Fill)
  .center_x(Fill)
  .padding([style::SAFE_Y * scale, style::SAFE_X * scale])
  .style(style::canvas)
  .boxed()
}

fn reveal_target(state: &State) -> (iced::widget::Id, &'static str) {
  if state.saved_browse.editor.is_some() {
    let target = state
      .tv
      .saved_browse
      .keyboard
      .as_ref()
      .map(text_entry::focused_id)
      .unwrap_or_else(|| form_id(state.tv.saved_browse.form_focus));
    (target, "tv-saved-modal-body")
  } else if state.tv.saved_browse.conditions {
    (
      condition_id(state.tv.saved_browse.condition_focus),
      "tv-saved-modal-body",
    )
  } else {
    (focus_id(focused(state)), "tv-saved-manager")
  }
}

fn reveal(state: &State) -> Task<AppMessage> {
  use iced::advanced::widget;
  let (target, scroll) = reveal_target(state);
  struct Reveal {
    scope: Scope,
    target_id: widget::Id,
    scroll_id: widget::Id,
    target: Option<iced::Rectangle>,
    viewport: Option<(iced::Rectangle, iced::Rectangle, iced::Vector)>,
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
      if id == Some(&self.target_id) {
        self.target = Some(bounds);
      }
    }
    fn scrollable(
      &mut self,
      id: Option<&widget::Id>,
      bounds: iced::Rectangle,
      content: iced::Size,
      translation: iced::Vector,
      _state: &mut dyn widget::operation::Scrollable,
    ) {
      let content = iced::Rectangle::new(bounds.position(), content);
      if id == Some(&self.scroll_id) {
        self.viewport = Some((bounds, content, translation));
      }
    }
    fn finish(&self) -> widget::operation::Outcome<AppMessage> {
      let (Some(target), Some((viewport, content, translation))) = (self.target, self.viewport)
      else {
        return widget::operation::Outcome::None;
      };
      let top = target.y - content.y;
      widget::operation::Outcome::Some(message(Message::Revealed(
        self.scope.clone(),
        self.scroll_id.clone(),
        self.target_id.clone(),
        reveal_offset(top, top + target.height, translation.y, viewport.height),
      )))
    }
  }
  widget::operate(Reveal {
    scope: scope(state),
    target_id: target,
    scroll_id: iced::widget::Id::new(scroll),
    target: None,
    viewport: None,
  })
}
