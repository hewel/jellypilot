//! The temporary Up next list; the current-season browser remains in `player`.

use iced::widget::Widget as _;
use iced::widget::{column, container, row, scrollable, space, text, Column};
use iced::{Alignment, Element, Fill, Length};
use jellypilot_core::viewing_queue::{
  QueueEntryId, QueueMove, QueuePlacement, VIEWING_QUEUE_CAPACITY,
};
use jellypilot_mpv::playback::{Playable, PlaybackStartPosition};
use jellypilot_ui::icons::{Icon, IconSize};
use jellypilot_ui::overlay::{focus_tooltip, popover, Placement, PopoverOptions, TooltipOptions};
use jellypilot_ui::tokens::TOKENS;
use jellypilot_ui::variants::ButtonVariant;
use jellypilot_ui::widgets::control_button::control_button;

pub(crate) use super::viewing_queue_rows::guard as queue_guard;
pub(crate) use super::viewing_queue_rows::rows as queue_rows;
use crate::app::message::{Message, PlaybackMessage};
use crate::app::playback::viewing_queue::{Action, Message as QueueMessage};
use crate::app::state::State;

fn entry_id(id: QueueEntryId, action: &str) -> iced::widget::Id {
  iced::widget::Id::from(format!("viewing-queue-{}-{action}", id.0))
}

pub(crate) fn focus_after_edit(
  state: &State,
  message: &PlaybackMessage,
) -> Option<iced::widget::Id> {
  if state.tv_mode() {
    return None;
  }
  let PlaybackMessage::ViewingQueue(QueueMessage::Edit { action, .. }) = message else {
    return None;
  };
  let entries = &state.playback.view.upcoming.entries;
  let target = match action {
    Action::Move(id, direction) => {
      let index = entries.iter().position(|entry| entry.id == *id)?;
      // Repeated keyboard activation must continue editing, never become Play now.
      let key = match direction {
        QueueMove::Up if index > 1 => "viewing-queue-up",
        QueueMove::Down if index + 2 < entries.len() => "viewing-queue-down",
        _ => return Some(iced::widget::Id::new("viewing-queue-close")),
      };
      return Some(entry_id(*id, key));
    }
    Action::Remove(id) => entries
      .iter()
      .position(|entry| entry.id == *id)
      .and_then(|index| {
        entries
          .get(index + 1)
          .or_else(|| index.checked_sub(1).and_then(|index| entries.get(index)))
          .map(|entry| entry.id)
      }),
    Action::Clear => None,
    _ => return None,
  };
  Some(target.map_or_else(
    || iced::widget::Id::new("viewing-queue-close"),
    |id| entry_id(id, "viewing-queue-remove"),
  ))
}

pub(super) fn edit(state: &State, action: Action) -> Message {
  Message::Playback(PlaybackMessage::ViewingQueue(QueueMessage::Edit {
    session: state.kernel.request_gate.current_session(),
    revision: state.playback.view.upcoming.revision,
    action,
  }))
}

pub(super) fn add(
  state: &State,
  item: Playable,
  position: PlaybackStartPosition,
  placement: QueuePlacement,
) -> Message {
  edit(
    state,
    Action::Insert {
      item: Box::new(item),
      position,
      placement,
    },
  )
}

pub(super) fn trigger(state: &State, icon_only: bool) -> Element<'_, Message> {
  let button = control_button(
    Some(Icon::Playlist),
    (!icon_only).then(|| state.t("viewing-queue-open")),
    ButtonVariant::Tonal,
  )
  .icon_size(IconSize::Sm)
  .min_height(40.0)
  .padding([8, 10])
  .on_press(Message::Playback(PlaybackMessage::ViewingQueue(
    QueueMessage::Open,
  )));
  if icon_only {
    focus_tooltip(
      button.width(Length::Fixed(40.0)),
      state.t("viewing-queue-open"),
      TooltipOptions::default(),
    )
  } else {
    button.boxed()
  }
}

/// Kept above video and other content so the opaque floating surface remains sharp.
pub(super) fn layer(state: &State) -> Element<'_, Message> {
  if !state.playback.viewing_queue.open || state.tv_mode() {
    return space().boxed();
  }
  let width = (state.shell.window_size.width - 32.0).clamp(0.0, 520.0);
  container(popover(
    space().width(0).height(0),
    content(state),
    true,
    PopoverOptions {
      placement: Placement::Below,
      alignment: jellypilot_ui::overlay::Alignment::End,
      width: Some(width),
      consume_outside_press: true,
      ..PopoverOptions::default()
    },
    Message::Playback(PlaybackMessage::ViewingQueue(QueueMessage::Close)),
  ))
  .width(Fill)
  .height(Fill)
  .align_x(Alignment::End)
  .padding(16)
  .boxed()
}

fn content(state: &State) -> Element<'_, Message> {
  let palette = state.palette();
  let view = &state.playback.view;
  let upcoming = &view.upcoming;
  let busy = upcoming.pending.is_some() || view.lifecycle.replacing;
  let controls_enabled = !busy && !state.kernel.sdk.content_mutations_blocked();
  let close = focus_tooltip(
    control_button(Some(Icon::Close), None, ButtonVariant::Icon)
      .id("viewing-queue-close")
      .icon_size(IconSize::Sm)
      .width(Length::Fixed(40.0))
      .min_height(40.0)
      .padding(8)
      .content_centered(true)
      .on_press(Message::Playback(PlaybackMessage::ViewingQueue(
        QueueMessage::Close,
      ))),
    state.t("viewing-queue-close"),
    TooltipOptions::default(),
  );
  let heading = row![
    text(state.t("viewing-queue-title")).size(20).width(Fill),
    close
  ]
  .align_y(Alignment::Center)
  .spacing(8);
  let mut rows = Column::<Element<'_, Message>>::new()
    .spacing(12)
    .width(Fill);
  if let Some(current) = &view.now_playing {
    rows = rows.push(
      (column![
        text(state.t("viewing-queue-current"))
          .size(12)
          .color(palette.text.metadata),
        text(current.item.title.clone()).size(15)
      ]
      .spacing(4))
      .boxed(),
    );
  }
  if let Some(error) = state
    .playback
    .viewing_queue
    .error
    .as_ref()
    .or(state.playback.notice.as_ref())
  {
    rows = rows.push(
      (text(state.kernel.locale.message(error))
        .size(13)
        .color(palette.colors.error))
      .boxed(),
    );
  }
  if busy {
    rows = rows.push(
      (text(state.t("viewing-queue-starting"))
        .size(13)
        .color(palette.text.metadata))
      .boxed(),
    );
  }
  if upcoming.entries.is_empty() {
    rows = rows.push(
      (text(state.t("viewing-queue-empty"))
        .size(14)
        .color(palette.text.metadata))
      .boxed(),
    );
  }
  let mut entries = Vec::new();
  for (index, entry) in upcoming.entries.iter().enumerate() {
    let enabled = controls_enabled;
    let position = match entry.position {
      PlaybackStartPosition::Resume => state.t("viewing-queue-resume"),
      PlaybackStartPosition::Beginning => state.t("viewing-queue-beginning"),
      PlaybackStartPosition::At(seconds) => format!(
        "{} · {}",
        state.t("viewing-queue-resume"),
        state.kernel.locale.duration(seconds)
      ),
    };
    let action = |icon, key, action, enabled: bool| {
      let play = matches!(action, Action::PlayNow(_));
      let control = control_button(
        Some(icon),
        play.then(|| state.t(key)),
        if play {
          ButtonVariant::Tonal
        } else {
          ButtonVariant::Icon
        },
      )
      .id(entry_id(entry.id, key))
      .icon_size(IconSize::Sm)
      .min_height(40.0)
      .padding([8, 10])
      .on_press_maybe(enabled.then(|| edit(state, action)));
      let control = if play {
        control
      } else {
        control.width(Length::Fixed(40.0)).content_centered(true)
      };
      focus_tooltip(control, state.t(key), TooltipOptions::default())
    };
    let buttons = row![
      action(
        Icon::Play,
        "viewing-queue-play",
        Action::PlayNow(entry.id),
        enabled && view.engine_available
      ),
      action(
        Icon::ArrowUp,
        "viewing-queue-up",
        Action::Move(entry.id, QueueMove::Up),
        enabled && index > 0
      ),
      action(
        Icon::ArrowDown,
        "viewing-queue-down",
        Action::Move(entry.id, QueueMove::Down),
        enabled && index + 1 < upcoming.entries.len()
      ),
      action(
        Icon::Trash,
        "viewing-queue-remove",
        Action::Remove(entry.id),
        enabled
      ),
    ]
    .spacing(4)
    .wrap();
    entries.push((
      entry.id,
      container(
        column![
          text(entry.title.clone()).size(15),
          text(position).size(12).color(palette.text.metadata),
          buttons
        ]
        .spacing(4),
      )
      .width(Fill)
      .padding([8, 0])
      .boxed(),
    ));
  }
  rows = rows.push((queue_rows(state, entries, 0.0)).boxed());
  if upcoming.entries.len() >= VIEWING_QUEUE_CAPACITY {
    rows = rows.push(
      (text(state.t("viewing-queue-full"))
        .size(13)
        .color(palette.text.metadata))
      .boxed(),
    );
  }
  let clear = queue_guard(
    state,
    control_button(
      Some(Icon::Trash),
      Some(state.t("viewing-queue-clear")),
      ButtonVariant::Text,
    )
    .id("viewing-queue-clear")
    .min_height(40.0)
    .on_press_maybe(
      (controls_enabled && !upcoming.entries.is_empty()).then(|| edit(state, Action::Clear)),
    ),
  );
  // Popover supplies its own padding; include that in the panel height budget.
  let height =
    ((state.shell.window_size.height - 64.0).clamp(0.0, 640.0) - 2.0 * TOKENS.spacing.s3).max(0.0);
  container(
    column![
      heading,
      scrollable(rows)
        .smooth_scroll(false)
        .id("viewing-queue-list")
        .height(Length::Fill)
        .direction(iced::widget::scrollable::Direction::Vertical(
          iced::widget::scrollable::Scrollbar::new()
        )),
      clear
    ]
    .spacing(TOKENS.spacing.s2)
    .height(height)
    .width(Fill),
  )
  .id("viewing-queue-content")
  .boxed()
}
