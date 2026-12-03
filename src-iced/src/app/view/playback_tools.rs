//! File-scoped subtitle roles and A/B repeat controls above the player surface.

use iced::widget::Widget as _;
use std::collections::HashMap;

use iced::advanced::{layout, mouse, overlay, renderer, widget, Layout, Shell, Widget};
use iced::widget::{column, container, row, scrollable, space, text, Column};
use iced::{Alignment, Element, Event, Fill, Length, Rectangle, Size, Theme, Vector};
use jellypilot_core::request_gate::SessionToken;
use jellypilot_mpv::playback::tools::{PlaybackFileToken, PlaybackToolAction, ToolState};
use jellypilot_mpv::playback::TrackInfo;
use jellypilot_mpv::playback_session::TracksView;
use jellypilot_ui::icons::{icon_with_color, Icon, IconSize};
use jellypilot_ui::overlay::{focus_tooltip, popover, Placement, PopoverOptions, TooltipOptions};
use jellypilot_ui::tokens::TOKENS;
use jellypilot_ui::variants::ButtonVariant;
use jellypilot_ui::widgets::control_button::{control_button, control_button_content};

use crate::app::message::{Message, PlaybackMessage, SettingsMessage};
use crate::app::playback::tools::Message as ToolsMessage;
use crate::app::state::State;

fn close() -> Message {
  Message::Playback(PlaybackMessage::Tools(ToolsMessage::Close))
}

fn execute(state: &State, action: PlaybackToolAction) -> Option<Message> {
  Some(Message::Playback(PlaybackMessage::Tools(
    ToolsMessage::PanelExecute {
      session: state.kernel.request_gate.current_session(),
      file: state.playback.view.tools.file?,
      presentation: state.playback.tools.presentation,
      action,
    },
  )))
}

fn available(state: &State) -> bool {
  let view = &state.playback.view;
  view.tools.file.is_some()
    && view.engine_available
    && !view.busy
    && !view.tools.busy
    && !view.lifecycle.replacing
    && !state.kernel.sdk.content_mutations_blocked()
}

pub(super) fn loop_entry(state: &State) -> Element<'_, Message> {
  control_button(None, Some(state.t("ab-loop-title")), ButtonVariant::Text)
    .id("playback-tools-entry")
    .min_height(40.0)
    .width(Fill)
    .on_press(Message::Playback(PlaybackMessage::Tools(
      ToolsMessage::OpenLoop,
    )))
    .boxed()
}

pub(super) fn layer(state: &State) -> Element<'_, Message> {
  let looping = state.playback.tools.open;
  let options = state.playback.tools.options_open;
  if state.tv_mode() || (!looping && !options && !state.playback.subtitle_menu_open) {
    return space().boxed();
  }
  let width = (state.shell.window_size.width - 32.0).clamp(
    0.0,
    if looping {
      320.0
    } else if options {
      260.0
    } else {
      240.0
    },
  );
  let content = if looping {
    loop_content(state)
  } else if options {
    panel(
      state,
      "player-options",
      column![
        loop_entry(state),
        control_button(
          Some(Icon::Settings),
          Some(state.t("common-settings")),
          ButtonVariant::Text
        )
        .id("playback-tools-app-settings")
        .min_height(40.0)
        .width(Fill)
        .on_press(Message::Settings(SettingsMessage::Open)),
      ]
      .spacing(TOKENS.spacing.s1)
      .boxed(),
      true,
    )
  } else {
    subtitle_content(state, crate::app::embedded_player::active(state))
  };
  container(popover(
    space().width(0).height(0),
    content,
    true,
    PopoverOptions {
      placement: if looping || options {
        Placement::Below
      } else {
        Placement::Above
      },
      alignment: jellypilot_ui::overlay::Alignment::End,
      width: Some(width),
      consume_outside_press: true,
      ..PopoverOptions::default()
    },
    close(),
  ))
  .width(Fill)
  .height(Fill)
  .align_x(Alignment::End)
  .align_y(if looping || options {
    Alignment::Start
  } else {
    Alignment::End
  })
  .padding(TOKENS.spacing.s4)
  .boxed()
}

fn panel<'a>(
  state: &State,
  title: &str,
  body: Element<'a, Message>,
  compact: bool,
) -> Element<'a, Message> {
  let heading = row![
    text(state.t(title)).size(TOKENS.font_sizes.s16).width(Fill),
    focus_tooltip(
      control_button(Some(Icon::Close), None, ButtonVariant::Icon)
        .id("playback-tools-close")
        .icon_size(IconSize::Sm)
        .padding(TOKENS.spacing.s2)
        .width(Length::Fixed(40.0))
        .min_height(40.0)
        .content_centered(true)
        .on_press(close()),
      state.t("common-close"),
      TooltipOptions::default(),
    ),
  ]
  .spacing(TOKENS.spacing.s2)
  .align_y(Alignment::Center);
  // The floating surface contributes padding; the fixed heading stays outside scrolling.
  let height =
    ((state.shell.window_size.height - 64.0).clamp(0.0, 640.0) - 2.0 * TOKENS.spacing.s3).max(0.0);
  let body = scrollable(body)
    .smooth_scroll(false)
    .id("playback-tools-scroll")
    .style(jellypilot_ui::theme::scrollable)
    .height(Length::Fit.max(if compact { height.min(280.0) } else { height }));
  guard(
    state,
    container(
      column![heading, body]
        .spacing(TOKENS.spacing.s2)
        .height(Length::Fit.max(height))
        .width(Fill),
    )
    .id("playback-tools-content"),
  )
}

fn hint<'a>(state: &State, key: &str) -> Element<'a, Message> {
  text(state.t(key))
    .size(TOKENS.font_sizes.s13)
    .color(state.palette().text.metadata)
    .boxed()
}

fn action<'a>(
  state: &State,
  key: &'static str,
  action: PlaybackToolAction,
  enabled: bool,
) -> Element<'a, Message> {
  guard_scope(
    (scope(state), key),
    control_button(None, Some(state.t(key)), ButtonVariant::Tonal)
      .id(key)
      .min_height(40.0)
      .padding([TOKENS.spacing.s2, TOKENS.spacing.s2_5])
      .on_press_maybe(enabled.then(|| execute(state, action)).flatten()),
  )
}

fn feedback<'a>(
  state: &State,
  mut body: Column<Element<'a, Message>>,
  failed: bool,
) -> Column<Element<'a, Message>> {
  if state.playback.view.tools.busy {
    body = body.push((hint(state, "common-loading")).boxed());
  }
  if failed || state.playback.view.tools.error.is_some() {
    body = body.push(
      (text(state.t("playback-tools-failed"))
        .size(TOKENS.font_sizes.s13)
        .color(state.palette().colors.error))
      .boxed(),
    );
  }
  body.push(
    (row![
      space::horizontal(),
      focus_tooltip(
        guard_scope(
          (scope(state), "playback-tools-refresh"),
          control_button(Some(Icon::Refresh), None, ButtonVariant::Icon)
            .id("playback-tools-refresh")
            .icon_size(IconSize::Sm)
            .padding(TOKENS.spacing.s2)
            .width(Length::Fixed(40.0))
            .min_height(40.0)
            .content_centered(true)
            .on_press_maybe(
              available(state)
                .then(|| execute(state, PlaybackToolAction::Refresh))
                .flatten(),
            ),
        ),
        state.t("playback-tools-refresh"),
        TooltipOptions::default(),
      ),
    ])
    .boxed(),
  )
}

fn loop_content(state: &State) -> Element<'_, Message> {
  let tools = &state.playback.view.tools;
  let mut body = Column::<Element<'_, Message>>::new()
    .width(Fill)
    .spacing(TOKENS.spacing.s3);
  let failed = matches!(tools.ab_loop, ToolState::Failed);
  match &tools.ab_loop {
    ToolState::Loading => body = body.push((hint(state, "common-loading")).boxed()),
    ToolState::Unavailable => body = body.push((hint(state, "ab-loop-unavailable")).boxed()),
    ToolState::Failed => {}
    ToolState::Ready(looping) => {
      let duration = state
        .playback
        .view
        .now_playing
        .as_ref()
        .and_then(|playing| playing.duration_seconds)
        .filter(|duration| duration.is_finite() && *duration > 0.0);
      let position = state
        .playback
        .view
        .now_playing
        .as_ref()
        .map(|playing| playing.position_seconds)
        .filter(|position| position.is_finite() && *position >= 0.0)
        .filter(|position| duration.is_some_and(|duration| *position <= duration));
      let can_clear = available(state);
      let enabled = can_clear && tools.error.is_none() && looping.editable && duration.is_some();
      let point = |label, seconds: Option<f64>| {
        column![
          text(state.t(label))
            .size(TOKENS.font_sizes.s13)
            .color(state.palette().text.metadata),
          text(seconds.map_or_else(
            || "—".to_owned(),
            |seconds| state.kernel.locale.duration(seconds)
          ))
          .size(TOKENS.font_sizes.s16)
        ]
        .spacing(TOKENS.spacing.s1)
        .width(Fill)
      };
      body = body.push(
        (row![
          point("ab-loop-a", looping.a_seconds),
          point("ab-loop-b", looping.b_seconds)
        ]
        .spacing(TOKENS.spacing.s3))
        .boxed(),
      );
      let mark_a = position.map(PlaybackToolAction::MarkA);
      let mark_b = position
        .filter(|position| {
          looping
            .a_seconds
            .is_some_and(|a| a.is_finite() && a >= 0.0 && *position > a)
        })
        .map(PlaybackToolAction::MarkB);
      let mark = |key: &'static str, command: Option<PlaybackToolAction>| {
        guard_scope(
          (scope(state), key),
          control_button(None, Some(state.t(key)), ButtonVariant::Tonal)
            .id(key)
            .min_height(40.0)
            .padding([TOKENS.spacing.s2, TOKENS.spacing.s2_5])
            .on_press_maybe(
              command
                .filter(|_| enabled)
                .and_then(|command| execute(state, command)),
            ),
        )
      };
      body = body.push(
        (row![
          mark("ab-loop-mark-a", mark_a),
          mark("ab-loop-mark-b", mark_b)
        ]
        .spacing(TOKENS.spacing.s2)
        .wrap())
        .boxed(),
      );
      let interval = looping
        .a_seconds
        .zip(looping.b_seconds)
        .is_some_and(|(a, b)| {
          a.is_finite()
            && b.is_finite()
            && a >= 0.0
            && a < b
            && duration.is_some_and(|duration| b <= duration)
        });
      body = body.push(
        (hint(
          state,
          if looping.enabled {
            "ab-loop-configured"
          } else {
            "ab-loop-disabled"
          },
        ))
        .boxed(),
      );
      body = body.push(
        (row![
          action(
            state,
            if looping.enabled {
              "ab-loop-disable"
            } else {
              "ab-loop-enable"
            },
            PlaybackToolAction::SetLoopEnabled(!looping.enabled),
            if looping.enabled {
              can_clear
            } else {
              enabled && interval
            }
          ),
          action(
            state,
            "ab-loop-restart",
            PlaybackToolAction::RestartFromA,
            enabled
              && looping.a_seconds.is_some_and(|a| a.is_finite()
                && a >= 0.0
                && duration.is_some_and(|duration| a <= duration))
          ),
          action(
            state,
            "ab-loop-clear",
            PlaybackToolAction::ClearLoop,
            can_clear && (looping.a_seconds.is_some() || looping.b_seconds.is_some())
          ),
        ]
        .spacing(TOKENS.spacing.s2)
        .wrap())
        .boxed(),
      );
      if !looping.editable || duration.is_none() {
        body = body.push((hint(state, "ab-loop-unavailable")).boxed());
      } else if !interval {
        body = body.push((hint(state, "ab-loop-mark-b-help")).boxed());
      }
      body = body.push((hint(state, "ab-loop-help")).boxed());
    }
  }
  panel(
    state,
    "ab-loop-title",
    feedback(state, body, failed).boxed(),
    false,
  )
}

pub(super) fn subtitle_content(state: &State, embedded: bool) -> Element<'_, Message> {
  let tools = &state.playback.view.tools;
  let enabled = available(state) && tools.error.is_none();
  let mut body = Column::<Element<'_, Message>>::new()
    .width(Fill)
    .spacing(TOKENS.spacing.s3);
  body = body.push((text(state.t("subtitle-primary")).size(TOKENS.font_sizes.s14)).boxed());
  match &state.playback.view.tracks {
    TracksView::Loading => body = body.push((hint(state, "player-loading-subtitles")).boxed()),
    TracksView::Unavailable => {
      body = body.push((hint(state, "player-unavailable-subtitles")).boxed())
    }
    TracksView::Ready {
      tracks, subtitle, ..
    } => {
      let mut rows = vec![(
        "primary-off".to_owned(),
        choice(
          state,
          "primary-off",
          state.t("common-off"),
          subtitle.is_none(),
          enabled,
          PlaybackToolAction::SelectPrimarySubtitle(None),
          embedded,
        ),
      )];
      for track in tracks.iter().filter(|track| track.track_type == "sub") {
        let id = format!("primary-{}", track.id);
        rows.push((
          id.clone(),
          choice(
            state,
            &id,
            track_label(state, track),
            *subtitle == Some(track.id),
            enabled,
            PlaybackToolAction::SelectPrimarySubtitle(Some(track.id)),
            embedded,
          ),
        ));
      }
      body = body.push((stable_rows(state, rows)).boxed());
    }
  }
  body = body
    .push((text(state.t("subtitle-secondary")).size(TOKENS.font_sizes.s14)).boxed())
    .push((hint(state, "subtitle-secondary-help")).boxed());
  match &tools.secondary {
    ToolState::Loading => body = body.push((hint(state, "common-loading")).boxed()),
    ToolState::Unavailable => body = body.push((hint(state, "playback-tools-unavailable")).boxed()),
    ToolState::Failed => {}
    ToolState::Ready(secondary) => {
      if let TracksView::Ready {
        tracks, subtitle, ..
      } = &state.playback.view.tracks
      {
        let primary_is_text = tracks
          .iter()
          .any(|track| Some(track.id) == *subtitle && track.is_text_subtitle());
        let eligible: Vec<_> = tracks
          .iter()
          .filter(|track| track.is_text_subtitle() && Some(track.id) != *subtitle)
          .collect();
        let mut rows = vec![(
          "secondary-off".to_owned(),
          choice(
            state,
            "secondary-off",
            state.t("common-off"),
            secondary.selected.is_none(),
            enabled,
            PlaybackToolAction::SelectSecondarySubtitle(None),
            embedded,
          ),
        )];
        if primary_is_text && secondary.eligible {
          for track in &eligible {
            let id = format!("secondary-{}", track.id);
            rows.push((
              id.clone(),
              choice(
                state,
                &id,
                track_label(state, track),
                secondary.selected == Some(track.id),
                enabled,
                PlaybackToolAction::SelectSecondarySubtitle(Some(track.id)),
                embedded,
              ),
            ));
          }
        }
        body = body.push((stable_rows(state, rows)).boxed());
        if !primary_is_text || !secondary.eligible {
          body = body.push((hint(state, "subtitle-secondary-requires-primary")).boxed());
        } else if eligible.is_empty() {
          body = body.push((hint(state, "subtitle-secondary-empty")).boxed());
        }
        if secondary
          .selected
          .is_some_and(|selected| !eligible.iter().any(|track| track.id == selected))
        {
          body = body.push((hint(state, "playback-tools-unavailable")).boxed());
        }
      } else {
        body = body.push((hint(state, "player-unavailable-subtitles")).boxed());
      }
    }
  }
  panel(
    state,
    "player-subtitles",
    feedback(state, body, matches!(tools.secondary, ToolState::Failed)).boxed(),
    true,
  )
}

fn track_label(state: &State, track: &TrackInfo) -> String {
  match (track.title.as_deref(), track.language.as_deref()) {
    (Some(title), Some(language)) => format!("{title} · {language}"),
    (Some(title), None) => title.to_owned(),
    (None, Some(language)) => language.to_owned(),
    (None, None) => state
      .kernel
      .locale
      .format("player-track", &[("number", track.id.into())]),
  }
}

fn choice<'a>(
  state: &State,
  id: &str,
  label: String,
  selected: bool,
  enabled: bool,
  command: PlaybackToolAction,
  embedded: bool,
) -> Element<'a, Message> {
  let accent = state.palette().colors.secondary;
  control_button_content(
    move |_| {
      let marker: Element<'_, Message> = if selected {
        icon_with_color(Icon::Check, IconSize::Xs, accent).boxed()
      } else {
        space().width(14).boxed()
      };
      row![
        text(label.clone()).size(TOKENS.font_sizes.s13).width(Fill),
        marker
      ]
      .spacing(TOKENS.spacing.s2)
      .align_y(Alignment::Center)
      .boxed()
    },
    if embedded && selected {
      ButtonVariant::PillActive
    } else {
      ButtonVariant::Text
    },
  )
  .id(format!("playback-tools-{id}"))
  .width(Fill)
  .min_height(40.0)
  .padding([TOKENS.spacing.s2, TOKENS.spacing.s2_5])
  .on_press_maybe(enabled.then(|| execute(state, command)).flatten())
  .boxed()
}

type Scope = (SessionToken, Option<PlaybackFileToken>, u64);

fn scope(state: &State) -> Scope {
  (
    state.kernel.request_gate.current_session(),
    state.playback.view.tools.file,
    state.playback.tools.presentation,
  )
}

pub(super) fn guard<'a>(
  state: &State,
  content: impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> + 'a,
) -> Element<'a, Message> {
  guard_scope(scope(state), content)
}

pub(crate) fn guard_scope<'a, S: Clone + Eq + 'static>(
  scope: S,
  content: impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> + 'a,
) -> Element<'a, Message> {
  iced::advanced::Widget::_boxed(Guard {
    scope,
    keys: Vec::new(),
    content: content.boxed(),
  })
}

fn stable_rows<'a>(
  state: &State,
  entries: Vec<(String, Element<'a, Message>)>,
) -> Element<'a, Message> {
  guarded_rows(scope(state), entries, TOKENS.spacing.s1)
}

pub(crate) fn guarded_rows<'a, S: Clone + Eq + 'static>(
  scope: S,
  entries: Vec<(String, Element<'a, Message>)>,
  spacing: f32,
) -> Element<'a, Message> {
  let (keys, children): (Vec<String>, Vec<Element<'a, Message>>) = entries.into_iter().unzip();
  iced::advanced::Widget::_boxed(Guard {
    scope,
    keys,
    content: Column::with_children(children)
      .width(Fill)
      .spacing(spacing)
      .boxed(),
  })
}

struct Guard<'a, S> {
  scope: S,
  keys: Vec<String>,
  content: Element<'a, Message>,
}
struct GuardState<S> {
  keys: Vec<String>,
  pressed: Option<(S, Vec<String>)>,
}

impl<S> widget::Meta for Guard<'_, S> {}

impl<S: Clone + Eq + 'static> Widget<Message, Theme, iced::Renderer> for Guard<'_, S> {
  fn tag(&self) -> widget::tree::Tag {
    widget::tree::Tag::of::<GuardState<S>>()
  }
  fn state(&self) -> widget::tree::State {
    widget::tree::State::new(GuardState::<S> {
      keys: self.keys.clone(),
      pressed: None,
    })
  }
  fn diff(&mut self, tree: &mut widget::Tree) {
    if tree.children.is_empty() {
      tree.children.push(widget::Tree::new(&self.content));
    }
    let state = tree.state.downcast_mut::<GuardState<S>>();
    if state.keys != self.keys {
      // Preserve keyboard focus by identity, including equal-length replacements/reorders.
      let mut previous: HashMap<_, _> = state
        .keys
        .iter()
        .cloned()
        .zip(std::mem::take(&mut tree.children[0].children))
        .collect();
      tree.children[0].children = self
        .keys
        .iter()
        .map(|key| previous.remove(key).unwrap_or_else(widget::Tree::empty))
        .collect();
      state.keys.clone_from(&self.keys);
    }
    self.content.diff(&mut tree.children[0]);
  }
  fn size(&self) -> Size<Length> {
    self.content.size()
  }
  fn layout(
    &mut self,
    tree: &mut widget::Tree,
    renderer: &iced::Renderer,
    limits: &layout::Limits,
  ) {
    self.content.layout(&mut tree.children[0], renderer, limits);
    tree.size = tree.children[0].size;
    tree.children[0].translation = iced::Vector::ZERO;
  }
  fn operate(
    &mut self,
    tree: &mut widget::Tree,
    layout: Layout,
    viewport: &Rectangle,
    renderer: &iced::Renderer,
    operation: &mut dyn widget::Operation,
  ) {
    self
      .content
      .operate(&mut tree.children[0], layout, viewport, renderer, operation);
  }
  fn update(
    &mut self,
    tree: &mut widget::Tree,
    event: &Event,
    layout: Layout,
    cursor: mouse::Cursor,
    renderer: &iced::Renderer,
    shell: &mut Shell<'_, Message>,
    viewport: &Rectangle,
  ) {
    let state = tree.state.downcast_mut::<GuardState<S>>();
    if matches!(
      event,
      Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        | Event::Touch(iced::touch::Event::FingerPressed { .. })
    ) {
      state.pressed = Some((self.scope.clone(), self.keys.clone()));
    }
    let retired = matches!(
      event,
      Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        | Event::Touch(iced::touch::Event::FingerLifted { .. })
    ) && state
      .pressed
      .take()
      .is_some_and(|(scope, keys)| scope != self.scope || keys != self.keys);
    // A release with no hit clears the child's pressed state while retaining keyboard focus.
    self.content.update(
      &mut tree.children[0],
      event,
      layout,
      if retired {
        mouse::Cursor::Unavailable
      } else {
        cursor
      },
      renderer,
      shell,
      viewport,
    );
  }
  fn draw(
    &self,
    tree: &widget::Tree,
    renderer: &mut iced::Renderer,
    theme: &Theme,
    style: &renderer::Style,
    layout: Layout,
    cursor: mouse::Cursor,
    viewport: &Rectangle,
  ) {
    self.content.draw(
      &tree.children[0],
      renderer,
      theme,
      style,
      layout,
      cursor,
      viewport,
    );
  }
  fn mouse_interaction(
    &self,
    tree: &widget::Tree,
    layout: Layout,
    cursor: mouse::Cursor,
    viewport: &Rectangle,
    renderer: &iced::Renderer,
  ) -> mouse::Interaction {
    self
      .content
      .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
  }
  fn overlay<'a>(
    &'a mut self,
    tree: &'a mut widget::Tree,
    layout: Layout,
    renderer: &iced::Renderer,
    viewport: &Rectangle,
    translation: Vector,
    window: iced::Size,
  ) -> Vec<overlay::Element<'a, Message, Theme, iced::Renderer>> {
    self.content.overlay(
      &mut tree.children[0],
      layout,
      renderer,
      viewport,
      translation,
      window,
    )
  }
}
