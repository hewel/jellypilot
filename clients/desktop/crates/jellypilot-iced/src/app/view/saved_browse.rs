//! Saved query management and the current library's complete condition summary.

use iced::widget::Widget as _;
use iced::widget::{
  column, container, modal, row, scrollable, space, text, text_input, Column, Id,
};
use iced::{Alignment, Element, Fill, Pixels};
use jellypilot_core::browse_model::BrowsePreferences;
use jellypilot_sdk::saved_browse::{SavedBrowseFilter, SavedBrowseId};
use jellypilot_ui::fonts::{DISPLAY_FONT, HEADING_FONT};
use jellypilot_ui::icons::{icon_with_color, Icon, IconSize};
use jellypilot_ui::layout::SizeClass;
use jellypilot_ui::overlay::{focus_tooltip, TooltipOptions};
use jellypilot_ui::tokens::TOKENS;
use jellypilot_ui::variants::{ButtonVariant, FieldVariant, SurfaceVariant};
use jellypilot_ui::widgets::control_button::{control_button, control_button_content};

use super::playback_tools::{guard_scope, guarded_rows};
use crate::app::message::Message;
use crate::app::saved_browse::{self, Action, EditorKind, PendingAction, RecordAction};
use crate::app::state::State;

pub(crate) const SAVE_CURRENT_ID: &str = "saved-filters-save-current";
pub(crate) const EDITOR_INPUT_ID: &str = "saved-filters-name-input";
pub(crate) const BACK_ID: &str = "saved-filters-back";

pub(crate) fn record_id(id: SavedBrowseId, action: RecordAction) -> Id {
  let action = match action {
    RecordAction::Apply => "apply",
    RecordAction::Rename => "rename",
    RecordAction::Delete => "delete",
  };
  Id::from(format!("saved-filters-{}-{action}", id.0))
}

fn interactive(state: &State) -> bool {
  state.saved_browse.pending.is_none() && !state.kernel.sdk.content_mutations_blocked()
}

fn copy<'a>(state: &State, value: String) -> Element<'a, Message> {
  text(value)
    .size(TOKENS.font_sizes.s13)
    .color(state.palette().text.secondary)
    .wrapping(text::Wrapping::WordOrGlyph)
    .width(Fill)
    .boxed()
}

fn summary<'a>(state: &State, preferences: &BrowsePreferences) -> Element<'a, Message> {
  Column::with_children(
    saved_browse::conditions(state, preferences)
      .into_iter()
      .map(|(_, label, _)| copy(state, label)),
  )
  .spacing(TOKENS.spacing.s1)
  .width(Fill)
  .boxed()
}

pub(super) fn page(state: &State) -> Element<'_, Message> {
  let surface = &state.saved_browse;
  let back = control_button(
    Some(Icon::ChevronLeft),
    Some(state.t("common-back")),
    ButtonVariant::Text,
  )
  .id(BACK_ID)
  .min_height(40.0)
  .on_press(saved_browse::message(state, Action::Back));
  let mut body = column![
    back,
    text(state.t("saved-filters-title"))
      .font(DISPLAY_FONT)
      .size(36)
      .line_height(Pixels(40.0))
      .color(state.palette().text.heading)
      .wrapping(text::Wrapping::WordOrGlyph)
      .width(Fill),
    copy(state, state.t("saved-filters-description")),
  ]
  .spacing(TOKENS.spacing.s4)
  .width(Fill);
  if let Some(error) = &surface.error {
    body = body.push(
      (text(state.kernel.locale.message(error))
        .size(TOKENS.font_sizes.s13)
        .color(state.palette().colors.error)
        .wrapping(text::Wrapping::WordOrGlyph)
        .width(Fill))
      .boxed(),
    );
    if !surface.loaded
      || matches!(
        error.id(),
        "saved-filters-load-failed" | "saved-filters-stale"
      )
    {
      body = body.push(
        (control_button(None, Some(state.t("common-retry")), ButtonVariant::Tonal)
          .id("saved-filters-retry")
          .min_height(40.0)
          .on_press_maybe(
            interactive(state).then(|| saved_browse::message(state, Action::Reload)),
          ))
        .boxed(),
      );
    }
  }
  if surface.pending.is_some() {
    body = body.push(
      (copy(
        state,
        state.t(
          if matches!(surface.pending, Some(PendingAction::Apply(_))) {
            "saved-filters-applying"
          } else {
            "common-loading"
          },
        ),
      ))
      .boxed(),
    );
  } else if surface.loaded && surface.records.is_empty() {
    body = body.push((copy(state, state.t("saved-filters-empty"))).boxed());
  }
  let records = guarded_rows(
    saved_browse::target(state),
    surface
      .records
      .iter()
      .map(|record| (record.id.0.to_string(), record_row(state, record)))
      .collect(),
    TOKENS.spacing.s7,
  );
  body = body.push((records).boxed());
  let inset = super::browse::page_padding(SizeClass::from_width(state.shell.window_size.width));
  guard_scope(
    (
      saved_browse::target(state),
      surface
        .records
        .iter()
        .map(|record| record.id)
        .collect::<Vec<_>>(),
    ),
    scrollable(body.padding(iced::Padding {
      top: 76.0,
      right: inset,
      bottom: TOKENS.spacing.s10,
      left: inset,
    }))
      .smooth_scroll(false)
      .id("saved-filters-list")
      .height(Fill)
      .width(Fill)
      .style(jellypilot_ui::theme::scrollable),
  )
}

fn record_row<'a>(state: &'a State, record: &'a SavedBrowseFilter) -> Element<'a, Message> {
  let action = |action, key, variant| {
    guard_scope((saved_browse::target(state), record.id, key), {
      let delete = action == RecordAction::Delete;
      let control = control_button(
        delete.then_some(Icon::Trash),
        (!delete).then(|| state.t(key)),
        variant,
      )
      .id(record_id(record.id, action))
      .min_height(40.0)
      .on_press_maybe(interactive(state).then(|| {
        saved_browse::message(
          state,
          Action::Record {
            id: record.id,
            action,
          },
        )
      }));
      if delete {
        focus_tooltip(
          control
            .icon_size(IconSize::Sm)
            .width(iced::Length::Fixed(40.0))
            .padding(TOKENS.spacing.s2)
            .content_centered(true),
          state.t(key),
          TooltipOptions::default(),
        )
      } else {
        control.boxed()
      }
    })
  };
  column![
    text(&record.name)
      .font(HEADING_FONT)
      .size(TOKENS.font_sizes.s20)
      .color(state.palette().text.heading)
      .wrapping(text::Wrapping::WordOrGlyph)
      .width(Fill),
    copy(
      state,
      state.format(
        "saved-filters-library",
        &[("name", record.library_name.as_str().into())]
      )
    ),
    summary(state, &record.preferences),
    row![
      action(
        RecordAction::Apply,
        "saved-filters-apply",
        ButtonVariant::Tonal
      ),
      action(
        RecordAction::Rename,
        "saved-filters-rename",
        ButtonVariant::Text
      ),
      action(
        RecordAction::Delete,
        "saved-filters-delete",
        ButtonVariant::Icon
      ),
    ]
    .spacing(TOKENS.spacing.s2)
    .wrap()
    .vertical_spacing(TOKENS.spacing.s2),
  ]
  .spacing(TOKENS.spacing.s2)
  .width(Fill)
  .boxed()
}

pub(super) fn save_button(state: &State) -> Element<'_, Message> {
  guard_scope(
    saved_browse::target(state),
    control_button(
      Some(Icon::Bookmark),
      Some(state.t("saved-filters-save-current")),
      ButtonVariant::Text,
    )
    .id(SAVE_CURRENT_ID)
    .min_height(40.0)
    .on_press_maybe(
      (interactive(state) && saved_browse::current_preferences(state).is_some())
        .then(|| saved_browse::message(state, Action::SaveCurrent)),
    ),
  )
}

pub(super) fn active_summary(state: &State) -> Element<'_, Message> {
  let Some(applied) = state.full.as_ref().and_then(|full| full.browse.saved()) else {
    return space().boxed();
  };
  let Some(preferences) = saved_browse::current_preferences(state) else {
    return space().boxed();
  };
  let mut heading = column![copy(
    state,
    state.format(
      if applied.deleted {
        "saved-filters-detached"
      } else {
        "saved-filters-applied"
      },
      &[("name", applied.filter.name.as_str().into())],
    ),
  )]
  .spacing(TOKENS.spacing.s1)
  .width(Fill);
  if saved_browse::modified(state) {
    heading = heading.push((copy(state, state.t("saved-filters-modified"))).boxed());
  }
  let mut any_removable = false;
  let mut conditions = Column::<Element<'_, Message>>::new()
    .spacing(TOKENS.spacing.s1)
    .width(Fill);
  for (condition, label, removable) in saved_browse::conditions(state, &preferences) {
    any_removable |= removable;
    if removable {
      let tooltip = state.format(
        "saved-filters-remove-condition",
        &[("name", label.as_str().into())],
      );
      let control = control_button_content(
        move |control| {
          let color = match control {
            jellypilot_ui::icons::IconControlState::Disabled => state.palette().text.muted,
            jellypilot_ui::icons::IconControlState::Hovered => state.palette().text.heading,
            jellypilot_ui::icons::IconControlState::Rest => state.palette().text.body,
          };
          row![
            text(label.clone())
              .size(TOKENS.font_sizes.s13)
              .color(color)
              .wrapping(text::Wrapping::WordOrGlyph)
              .width(Fill),
            icon_with_color(Icon::Close, IconSize::Xs, color),
          ]
          .spacing(TOKENS.spacing.s2)
          .align_y(Alignment::Center)
          .boxed()
        },
        ButtonVariant::Text,
      )
      .id(Id::from(format!("saved-filters-condition-{condition:?}")))
      .width(Fill)
      .min_height(40.0)
      .padding(TOKENS.spacing.s2)
      .on_press_maybe(
        interactive(state)
          .then(|| saved_browse::message(state, Action::RemoveCondition(condition))),
      );
      conditions = conditions.push(
        (guard_scope(
          saved_browse::target(state),
          focus_tooltip(control, tooltip, TooltipOptions::default()),
        ))
        .boxed(),
      );
    } else {
      conditions =
        conditions.push((container(copy(state, label)).padding(TOKENS.spacing.s2)).boxed());
    }
  }
  let clear = control_button(
    None,
    Some(state.t("saved-filters-clear")),
    ButtonVariant::Text,
  )
  .id("saved-filters-clear")
  .min_height(40.0)
  .on_press_maybe(
    (interactive(state) && any_removable)
      .then(|| saved_browse::message(state, Action::ClearConditions)),
  );
  guard_scope(
    saved_browse::target(state),
    column![
      heading,
      scrollable(conditions.push((clear).boxed()))
        .smooth_scroll(false)
        .id("saved-filters-active-conditions")
        .height(Fill)
        .style(jellypilot_ui::theme::scrollable),
    ]
    .height(180)
    .width(Fill)
    .spacing(TOKENS.spacing.s1),
  )
}

pub(super) fn layer(state: &State) -> Element<'_, Message> {
  let Some(editor) = state
    .saved_browse
    .editor
    .as_ref()
    .filter(|_| !state.tv_mode())
  else {
    return space().boxed();
  };
  let (title, library, preferences) = match &editor.kind {
    EditorKind::Save(draft) => (
      "saved-filters-save-title",
      &draft.library_name,
      &draft.preferences,
    ),
    EditorKind::Rename(record) => (
      "saved-filters-rename-title",
      &record.library_name,
      &record.preferences,
    ),
  };
  let target = saved_browse::target(state);
  let enabled = interactive(state);
  let dismiss = saved_browse::message(state, Action::CloseEditor);
  let field = text_input(state.t("saved-filters-name-placeholder"), &editor.name)
    .id(EDITOR_INPUT_ID)
    .size(TOKENS.font_sizes.s14)
    .padding([TOKENS.spacing.s2_5, TOKENS.spacing.s3])
    .on_input_maybe(enabled.then_some(move |name| {
      Message::SavedBrowse(saved_browse::Message::Action {
        target: target.clone(),
        action: Action::NameChanged(name),
      })
    }))
    .on_submit_maybe(enabled.then(|| saved_browse::message(state, Action::Submit)))
    .style(|theme, status| {
      jellypilot_ui::theme::field_variant(theme, status, FieldVariant::Filled)
    });
  let close = focus_tooltip(
    control_button(Some(Icon::Close), None, ButtonVariant::Text)
      .id("saved-filters-editor-close")
      .width(iced::Length::Fixed(40.0))
      .min_height(40.0)
      .on_press(dismiss.clone()),
    state.t("common-close"),
    TooltipOptions::default(),
  );
  let heading = row![
    text(state.t(title))
      .font(HEADING_FONT)
      .size(TOKENS.font_sizes.s20)
      .wrapping(text::Wrapping::WordOrGlyph)
      .width(Fill),
    close,
  ]
  .spacing(TOKENS.spacing.s2)
  .align_y(Alignment::Center);
  let mut body = column![
    copy(state, state.t("saved-filters-name")),
    field,
    copy(
      state,
      state.format(
        "saved-filters-library",
        &[("name", library.as_str().into())]
      )
    ),
    summary(state, preferences),
  ]
  .spacing(TOKENS.spacing.s2)
  .width(Fill);
  if let Some(error) = &editor.error {
    body = body.push(
      (text(state.kernel.locale.message(error))
        .size(TOKENS.font_sizes.s13)
        .color(state.palette().colors.error)
        .wrapping(text::Wrapping::WordOrGlyph)
        .width(Fill))
      .boxed(),
    );
  }
  if state.saved_browse.pending.is_some() {
    body = body.push((copy(state, state.t("common-loading"))).boxed());
  }
  let footer = row![
    control_button(None, Some(state.t("common-cancel")), ButtonVariant::Text)
      .id("saved-filters-editor-cancel")
      .min_height(40.0)
      .width(Fill)
      .on_press(dismiss.clone()),
    control_button(None, Some(state.t("common-save")), ButtonVariant::Primary)
      .id("saved-filters-editor-save")
      .min_height(40.0)
      .width(Fill)
      .on_press_maybe(enabled.then(|| saved_browse::message(state, Action::Submit))),
  ]
  .spacing(TOKENS.spacing.s2);
  let panel = guard_scope(
    saved_browse::target(state),
    container(
      column![
        heading,
        scrollable(body)
          .smooth_scroll(false)
          .id("saved-filters-editor-body")
          .height(Fill)
          .style(jellypilot_ui::theme::scrollable),
        footer,
      ]
      .height(Fill)
      .width(Fill)
      .spacing(TOKENS.spacing.s3),
    )
    .id("saved-filters-editor-panel")
    .width((state.shell.window_size.width - 32.0).clamp(0.0, 520.0))
    .height((state.shell.window_size.height - 64.0).clamp(0.0, 560.0))
    .padding(TOKENS.spacing.s4)
    .style(|theme| jellypilot_ui::theme::surface_variant(theme, SurfaceVariant::Floating)),
  );
  modal(
    TOKENS.modal.backdrop_blur_sigma,
    container(super::modal_dismiss::dismissible(panel, dismiss))
      .center_x(Fill)
      .center_y(Fill)
      .style(move |_theme| container::Style {
        background: Some(state.palette().colors.surface.scale_alpha(0.6).into()),
        ..container::Style::default()
      }),
  )
  .boxed()
}
