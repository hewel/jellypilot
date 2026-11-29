use iced::widget::Widget as _;
use std::borrow::Cow;
use std::fmt;

use super::image_observer::{observe_image, observe_images, ImageAxis};
use crate::app::artwork::{ArtworkSurface, ImageSpec};
use crate::app::collections::{self, Source};
use crate::app::embedded_player;
use crate::app::message::{Message, PlaybackMessage, SettingsMessage};
use crate::app::playback::{QueueState, PLAYER_IMAGE_KEY, PLAYER_THUMBNAIL_KEY};
use crate::app::shell::SETTINGS_TRIGGER_ID;
use crate::app::state::State;
use crate::i18n::Localizer;
use iced::widget::{
  column, container, mouse_area, opaque, responsive, row, scrollable, slider, space, stack, text,
  themer, Column,
};
use iced::{Alignment, ContentFit, Element, Fill, Length};
use jellypilot_core::config::AppMode;
use jellypilot_media_server::artwork::ArtworkSizeClass;
use jellypilot_media_server::{IntroSkipKind, VideoLibraryItem};
use jellypilot_mpv::playback::{Playable, TrackInfo};
use jellypilot_mpv::playback_session::{
  AdjacentAvailability, AdjacentDirection, IntroPromptView, NowPlayingView, PlaybackIntent,
  TracksView,
};
use jellypilot_mpv::player::format_duration;
use jellypilot_ui::fonts::{
  resolved_bold_mono_font, resolved_mono_font, DISPLAY_FONT, HEADING_FONT,
};
use jellypilot_ui::icons::{icon_with_color, Icon, IconSize};
use jellypilot_ui::overlay::{
  focus_tooltip, popover, tooltip, Placement, PopoverAppearance, PopoverOptions, TooltipOptions,
};
use jellypilot_ui::tokens::{ThemePalette, DARK_PALETTE, TOKENS};
use jellypilot_ui::variants::{ButtonVariant, SurfaceVariant};
use jellypilot_ui::widgets::control_button::{control_button, control_button_content};
use jellypilot_ui::widgets::ellipsis_text::ellipsis_text;
use jellypilot_ui::widgets::embedded_player as cinema;
use jellypilot_ui::widgets::inert::inert;
use jellypilot_ui::widgets::notice_interaction::notice_interaction;
use jellypilot_ui::widgets::tracked_slider::{tracked_slider, Event as SliderEvent};
use jellypilot_ui::{full_radius, rounded_image};

pub(super) fn video_surface<'a>() -> Element<'a, Message> {
  iced::widget::mouse_area(crate::embedded::view())
    .on_press(Message::Playback(PlaybackMessage::Intent(Box::new(
      PlaybackIntent::TogglePaused,
    ))))
    .boxed()
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TrackChoice {
  id: Option<i64>,
  label: String,
}

impl fmt::Display for TrackChoice {
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter.write_str(&self.label)
  }
}

pub fn bar(state: &State) -> Option<Element<'_, Message>> {
  let Some(now_playing) = state.playback.view.now_playing.as_ref() else {
    return (!state.playback.view.upcoming.entries.is_empty()).then(|| {
      container(super::viewing_queue::trigger(state, false))
        .padding([10, 16])
        .width(Fill)
        .align_x(Alignment::End)
        .boxed()
    });
  };
  Some(
    responsive(move |bounds| {
      bar_content(
        state,
        BarView {
          now_playing,
          caption: Cow::Owned(playback_caption(state)),
          artwork: state
            .playback
            .artwork
            .get(PLAYER_IMAGE_KEY)
            .and_then(|cell| cell.handle()),
          intro_prompt: state.playback.view.intro_prompt,
          interactive: true,
        },
        bounds.width,
      )
    })
    .height(Length::Shrink)
    .boxed(),
  )
}

/// The docked bar's exit presentation, drawn from the snapshot captured when
/// `now_playing` cleared. `None` until the first playback stop.
pub(crate) fn retained_bar(state: &State) -> Option<Element<'_, Message>> {
  let retained = state.playback.retained_player_bar.as_ref()?;
  Some(
    responsive(move |bounds| {
      bar_content(
        state,
        BarView {
          now_playing: &retained.now_playing,
          caption: Cow::Borrowed(&retained.caption),
          artwork: retained.artwork.as_ref(),
          intro_prompt: retained.intro_prompt,
          interactive: false,
        },
        bounds.width,
      )
    })
    .height(Length::Shrink)
    .boxed(),
  )
}
/// Snapshots the docked bar's visible content for its exit reveal. Call only
/// when `now_playing` transitions to `None`; the clone happens once per stop,
/// never per position tick. Takes the surface alone so it can run while the
/// surface is mutably borrowed at the view-refresh seam.
pub(crate) fn retained_player_bar_snapshot(
  surface: &crate::app::playback::Surface,
  locale: Localizer,
) -> Option<super::motion::RetainedPlayerBar> {
  Some(super::motion::RetainedPlayerBar {
    now_playing: surface.view.now_playing.clone()?,
    caption: playback_surface_caption(surface, locale),
    artwork: surface
      .artwork
      .get(PLAYER_IMAGE_KEY)
      .and_then(|cell| cell.handle())
      .cloned(),
    intro_prompt: surface.view.intro_prompt,
  })
}

/// Display facts for the docked bar; the live path borrows playback state,
/// the retained exit path borrows the snapshot.
struct BarView<'a> {
  now_playing: &'a NowPlayingView,
  caption: Cow<'a, str>,
  artwork: Option<&'a iced::widget::image::Handle>,
  intro_prompt: Option<IntroPromptView>,
  interactive: bool,
}

fn bar_content<'a>(state: &'a State, view: BarView<'a>, width: f32) -> Element<'a, Message> {
  let now_playing = view.now_playing;
  let collection = collections::controls(state, Source::NowPlaying);
  let favorite = tooltip(
    control_button(
      Some(if collection.favorite == Some(true) {
        Icon::HeartFilled
      } else {
        Icon::Heart
      }),
      None,
      if collection.favorite == Some(true) {
        ButtonVariant::TonalActive
      } else {
        ButtonVariant::Tonal
      },
    )
    .icon_size(IconSize::Sm)
    .width(Length::Fixed(40.0))
    .min_height(40.0)
    .on_press_maybe(collection.favorite_action),
    collection.favorite_label,
    TooltipOptions::default(),
  );
  let identity = row![
    artwork_element(view.artwork, playback_palette(state), 32.0, 48.0),
    column![
      ellipsis_text(&now_playing.item.title)
        .font(HEADING_FONT)
        .size(12)
        .color(state.palette().text.heading),
      ellipsis_text(view.caption)
        .size(11)
        .color(state.palette().text.metadata),
    ]
    .spacing(TOKENS.spacing.s0_5)
    .width(Fill),
    favorite,
  ]
  .spacing(TOKENS.spacing.s3)
  .align_y(Alignment::Center);
  let fullscreen = tooltip(
    control_button(Some(Icon::ArrowsMaximize), None, ButtonVariant::Tonal)
      .icon_size(IconSize::Sm)
      .width(Length::Fixed(40.0))
      .min_height(40.0)
      .on_press_maybe((!state.playback.view.busy).then_some(Message::Playback(
        PlaybackMessage::Intent(Box::new(PlaybackIntent::ToggleFullscreen)),
      ))),
    state.t("player-toggle-fullscreen"),
    TooltipOptions::default(),
  );
  let tools = row![
    super::viewing_queue::trigger(state, true),
    queue_popover(state, true),
    audio_popover(state, true, false),
    subtitle_popover(state, true, false),
    volume_controls(state, now_playing),
    fullscreen,
  ]
  .spacing(TOKENS.spacing.s1_5)
  .align_y(Alignment::Center);
  let position = if view.interactive {
    state
      .playback
      .adjustments
      .view()
      .seek_preview
      .unwrap_or(now_playing.position_seconds)
  } else {
    now_playing.position_seconds
  };
  let duration = now_playing
    .duration_seconds
    .filter(|value| value.is_finite() && *value > 0.0);
  let timeline: Element<'_, Message> = match duration {
    Some(duration) => seek_row(position, duration, true),
    None => text(format_duration(position))
      .size(11)
      .color(state.palette().text.metadata)
      .boxed(),
  };
  let center = row![transport(state, now_playing), timeline]
    .spacing(TOKENS.spacing.s3)
    .align_y(Alignment::Center)
    .width(Fill);
  let mut content = Column::<Element<'_, Message>>::new().spacing(TOKENS.spacing.s2);
  if width >= 1150.0 {
    content = content.push(
      (row![identity.width(280), center, tools]
        .spacing(TOKENS.spacing.s4)
        .align_y(Alignment::Center))
      .boxed(),
    );
  } else if width >= 640.0 {
    content = content
      .push(
        (row![identity.width(Fill), tools]
          .spacing(TOKENS.spacing.s4)
          .align_y(Alignment::Center))
        .boxed(),
      )
      .push((center).boxed());
  } else {
    content = content
      .push((identity.width(Fill)).boxed())
      .push((center).boxed())
      .push(tools.boxed());
  }
  if crate::embedded::enabled() {
    content = content.push(
      (control_button(
        Some(Icon::Movie),
        Some(state.t("player-show-video")),
        ButtonVariant::Tonal,
      )
      .on_press(Message::Home(crate::app::message::HomeMessage::Navigate(
        crate::app::state::Destination::NowPlaying,
      ))))
      .boxed(),
    );
  }
  if let Some(prompt) = view.intro_prompt {
    content = content.push((intro_prompt_element(state, prompt, view.interactive)).boxed());
  }
  container(content)
    .padding([TOKENS.spacing.s2, TOKENS.spacing.s6])
    .width(Fill)
    .style(|theme| jellypilot_ui::theme::surface_variant(theme, SurfaceVariant::Block))
    .boxed()
}

/// Title and series/episode caption shared by the bar and the full-window
/// compact player.
fn now_playing_metadata<'a>(
  state: &State,
  now_playing: &'a NowPlayingView,
  title_size: f32,
  caption_size: f32,
) -> Column<Element<'a, Message>> {
  column![
    ellipsis_text(&now_playing.item.title)
      .font(HEADING_FONT)
      .size(title_size)
      .color(state.palette().text.heading),
    ellipsis_text(playback_caption(state))
      .size(caption_size)
      .color(state.palette().text.metadata),
  ]
  .spacing(TOKENS.spacing.s0_5)
}

/// Prev/play-pause/stop/next transport shared by the bar and the compact
/// full-window player.
fn transport<'a>(state: &'a State, now_playing: &NowPlayingView) -> Element<'a, Message> {
  let is_paused = now_playing.paused;
  let play_pause_icon = if is_paused { Icon::Play } else { Icon::Pause };
  let play_pause_label = state.t(if is_paused {
    "common-play"
  } else {
    "common-pause"
  });
  let play_pause_button = control_button(Some(play_pause_icon), None, ButtonVariant::Primary)
    .icon_size(IconSize::Lg)
    .padding([7, 11])
    .min_height(40.0)
    .on_press(Message::Playback(PlaybackMessage::Intent(Box::new(
      PlaybackIntent::TogglePaused,
    ))));
  let play_pause = tooltip(
    play_pause_button,
    play_pause_label,
    TooltipOptions::default(),
  );

  let stop_button = control_button(Some(Icon::Stop), None, ButtonVariant::Tonal)
    .padding([6, 10])
    .width(Length::Fixed(40.0))
    .min_height(40.0)
    .content_centered(true)
    .on_press(Message::Playback(PlaybackMessage::Intent(Box::new(
      PlaybackIntent::Stop,
    ))));
  let stop = tooltip(
    stop_button,
    state.t("common-stop"),
    TooltipOptions::default(),
  );

  row![
    adjacent_button(
      state,
      AdjacentDirection::Previous,
      &state.t("common-previous")
    ),
    play_pause,
    stop,
    adjacent_button(state, AdjacentDirection::Next, &state.t("common-next")),
  ]
  .spacing(TOKENS.spacing.s1_5)
  .align_y(Alignment::Center)
  .boxed()
}

/// Episode queue and audio/subtitle popover triggers shared by the bar and the
/// compact player.
fn track_selection(state: &State) -> Element<'_, Message> {
  row![
    super::viewing_queue::trigger(state, true),
    queue_popover(state, true),
    audio_popover(state, true, false),
    subtitle_popover(state, true, false)
  ]
  .spacing(TOKENS.spacing.s1_5)
  .align_y(Alignment::Center)
  .boxed()
}

/// Mute toggle and volume slider shared by the bar and the compact player.
fn volume_controls<'a>(state: &'a State, now_playing: &NowPlayingView) -> Element<'a, Message> {
  let volume_slider = slider(
    0.0..=100.0,
    state
      .playback
      .adjustments
      .view()
      .volume_preview
      .unwrap_or(now_playing.volume),
    |value| Message::Playback(PlaybackMessage::VolumeChanged(value)),
  )
  .on_release(Message::Playback(PlaybackMessage::VolumeReleased))
  .step(1.0)
  .height(40)
  .width(100);

  let mute_icon = if now_playing.muted {
    Icon::VolumeMute
  } else {
    Icon::VolumeLow
  };
  let mute_label = state.t(if now_playing.muted {
    "player-unmute"
  } else {
    "player-mute"
  });
  let mute_button = control_button(Some(mute_icon), None, ButtonVariant::Tonal)
    .padding([6, 10])
    .width(Length::Fixed(40.0))
    .min_height(40.0)
    .content_centered(true)
    .on_press(Message::Playback(PlaybackMessage::Intent(Box::new(
      PlaybackIntent::SetMuted(!now_playing.muted),
    ))));
  let mute = tooltip(mute_button, mute_label, TooltipOptions::default());

  row![mute, volume_slider]
    .spacing(TOKENS.spacing.s2)
    .align_y(Alignment::Center)
    .boxed()
}

/// Position/slider/duration seek row shared by the bar and the compact
/// full-window player.
fn seek_row(position: f64, duration: f64, docked: bool) -> Element<'static, Message> {
  let seek = slider(0.0..=duration, position, |value| {
    Message::Playback(PlaybackMessage::SeekChanged(value))
  })
  .on_release(Message::Playback(PlaybackMessage::SeekReleased))
  .step(1.0)
  .height(40)
  .width(Fill);
  let seek = if docked {
    seek.style(jellypilot_ui::widgets::player_bar::timeline)
  } else {
    seek
  };
  row![
    text(format_duration(position)).size(11),
    seek,
    text(format_duration(duration)).size(11),
  ]
  .spacing(TOKENS.spacing.s2)
  .align_y(Alignment::Center)
  .boxed()
}

/// Full-window Now Playing view for Control-Only mode: a large poster,
/// metadata, seek, transport, volume, and track menus, with a gear button to
/// Settings. Without an active playback session it shows an honest idle
/// state — never fake media.
pub fn full(state: &State) -> Element<'_, Message> {
  // The first load needs its video surface before the controller settles a snapshot.
  if crate::embedded::enabled() && state.playback.view.lifecycle.playback_active {
    return embedded(state);
  }
  let palette = state.palette();
  let playing = state.playback.view.now_playing.is_some();
  let settings_button = control_button(Some(Icon::Settings), None, ButtonVariant::Tonal)
    .id(SETTINGS_TRIGGER_ID)
    .padding([6, 10])
    .min_height(40.0)
    .on_press(if playing {
      Message::Playback(PlaybackMessage::Tools(
        crate::app::playback::tools::Message::OptionsToggled,
      ))
    } else {
      Message::Settings(SettingsMessage::Open)
    });
  let header = row![
    space::horizontal(),
    tooltip(
      control_button(Some(Icon::ArrowsMaximize), None, ButtonVariant::Tonal,)
        .padding([6, 10])
        .min_height(40.0)
        .on_press(Message::Settings(SettingsMessage::AppModeSelected(
          AppMode::Full
        ))),
      state.t("player-full-library"),
      TooltipOptions::default(),
    ),
    tooltip(
      settings_button,
      state.t(if playing {
        "player-options"
      } else {
        "common-settings"
      }),
      TooltipOptions::default()
    ),
  ]
  .width(Fill)
  .spacing(TOKENS.spacing.s2)
  .align_y(Alignment::Center);

  let header = if state.playback.view.now_playing.is_none() {
    header.push((super::viewing_queue::trigger(state, false)).boxed())
  } else {
    header
  };

  let body: Element<'_, Message> = match state.playback.view.now_playing.as_ref() {
    Some(now_playing) => {
      let duration = now_playing
        .duration_seconds
        .filter(|duration| duration.is_finite() && *duration > 0.0);
      let position = state
        .playback
        .adjustments
        .view()
        .seek_preview
        .unwrap_or(now_playing.position_seconds);
      let mut content = Column::<Element<'_, Message>>::new()
        .spacing(TOKENS.spacing.s3)
        .align_x(Alignment::Center)
        .width(Fill)
        .push((playback_artwork(state, 200.0, 300.0)).boxed())
        .push(
          (now_playing_metadata(state, now_playing, 22.0, 13.0)
            .align_x(Alignment::Center)
            .width(Fill))
          .boxed(),
        );
      if let Some(duration) = duration {
        content = content.push((seek_row(position, duration, false)).boxed());
      }
      if let Some(prompt) = intro_prompt(state) {
        content = content.push((prompt).boxed());
      }
      content
        .push((transport(state, now_playing)).boxed())
        .push(
          (row![track_selection(state), volume_controls(state, now_playing)]
            .spacing(TOKENS.spacing.s3)
            .align_y(Alignment::Center))
          .boxed(),
        )
        .boxed()
    }
    None => column![
      icon_with_color(
        Icon::Movie,
        IconSize::Custom(40.0),
        palette.colors.onSurfaceVariant,
      ),
      text("JellyPilot")
        .font(DISPLAY_FONT)
        .size(26)
        .color(palette.text.heading),
      text(state.t("player-waiting"))
        .size(13)
        .color(palette.text.metadata),
    ]
    .spacing(TOKENS.spacing.s2)
    .align_x(Alignment::Center)
    .boxed(),
  };

  container(
    column![
      header,
      container(body)
        .width(Fill)
        .height(Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center),
    ]
    .width(Fill)
    .height(Fill),
  )
  .padding(TOKENS.spacing.s3)
  .width(Fill)
  .height(Fill)
  .boxed()
}

pub(super) fn guard_activation<'a>(
  content: impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> + 'a,
  state: &'a State,
) -> Element<'a, Message> {
  // The picture toggles on press; explicit buttons commit on release.
  // All other messages, including slider previews, retain their receipts.
  super::activation_guard::activation_guard(content, move |message, position| match message {
    Message::Playback(PlaybackMessage::Intent(intent))
      if matches!(*intent, PlaybackIntent::TogglePaused) =>
    {
      Message::EmbeddedPlayer(embedded_player::Message::PointerMoved {
        position,
        bounds: state.shell.window_size,
        controls_height: controls_reveal_height(state.shell.window_size.width),
      })
    }
    message => message,
  })
}

/// Shared embedded composition for normal, fullscreen, and Control-Only playback.
pub fn embedded(state: &State) -> Element<'_, Message> {
  if crate::app::pip::active(state) {
    return super::pip::placeholder(state);
  }
  responsive(move |bounds| -> Element<'_, Message> {
    let visible = embedded_player::controls_visible(state);
    let back_visible = embedded_player::back_visible(state);
    let minimal = embedded_player::minimal_visible(state);
    let mut layers = stack![
      if state.playback.view.busy || embedded_player::input_blocked(state) {
        inert(video_surface())
      } else {
        video_surface()
      }
    ]
    .width(Fill)
    .height(Fill);
    // Keep the scrim below every control when their regions overlap in short windows.
    layers = layers.push(
      (reveal_player_chrome(
        container(cinema::full_backdrop())
          .width(Fill)
          .height(Fill)
          .align_y(Alignment::End),
        visible,
      ))
      .boxed(),
    );
    // Keep widget state mounted, but switch drawing and hit targets together
    // so no outgoing control remains visible after it becomes inert.
    layers = layers.push(
      (reveal_player_chrome(
        container(space::horizontal())
          .width(Fill)
          .height(160)
          .style(|_| cinema::scrim(true)),
        back_visible,
      ))
      .boxed(),
    );
    let back = embedded_action(
      Icon::ChevronLeft,
      state.t("player-back"),
      ButtonVariant::Tonal,
      back_visible.then_some(Message::EmbeddedPlayer(embedded_player::Message::Back)),
    );
    layers = layers.push(
      (reveal_player_chrome(
        container(observe_chrome_focus(
          back,
          embedded_player::FocusRegion::Back,
        ))
        .padding([TOKENS.spacing.s6, embedded_inset(bounds.width)])
        .width(Fill),
        back_visible,
      ))
      .boxed(),
    );
    // Live information remains anchored above the video after chrome auto-hides.
    let info_visible = back_visible || embedded_player::information_open(state);
    layers = layers.push(
      (reveal_player_chrome(
        container(observe_chrome_focus(
          super::player_info::layer(state),
          embedded_player::FocusRegion::Tools,
        ))
        .padding(iced::Padding {
          top: TOKENS.spacing.s6,
          right: embedded_inset(bounds.width),
          bottom: 0.0,
          left: 0.0,
        })
        .width(Fill)
        .align_x(Alignment::End),
        info_visible,
      ))
      .boxed(),
    );
    if let Some(now_playing) = state.playback.view.now_playing.as_ref() {
      layers = layers.push(
        (reveal_player_chrome(
          container(observe_chrome_focus(
            embedded_bar(
              state,
              now_playing,
              bounds.width - 2.0 * embedded_inset(bounds.width),
            ),
            embedded_player::FocusRegion::Transport,
          ))
          .padding(iced::Padding {
            top: 0.0,
            right: embedded_inset(bounds.width),
            bottom: TOKENS.spacing.s4,
            left: embedded_inset(bounds.width),
          })
          .width(Fill)
          .height(Fill)
          .align_y(Alignment::End),
          visible,
        ))
        .boxed(),
      );
      // Minimal presentation: the shallow scrim, the read-only edge line,
      // and — while paused — the center indicator. None of them hold the
      // complete controls open.
      layers = layers.push(
        (reveal_player_chrome(
          container(
            container(space::horizontal())
              .width(Fill)
              .height(80)
              .style(cinema::minimal_scrim),
          )
          .width(Fill)
          .height(Fill)
          .align_y(Alignment::End),
          minimal,
        ))
        .boxed(),
      );
      if let Some(duration) = now_playing
        .duration_seconds
        .filter(|duration| duration.is_finite() && *duration > 0.0)
      {
        let position = state
          .playback
          .adjustments
          .view()
          .seek_preview
          .unwrap_or(now_playing.position_seconds);
        layers = layers.push(
          (reveal_player_chrome(
            container(
              container(cinema::minimal_track(
                position.clamp(0.0, duration),
                duration,
                embedded_player::chapter_times(state),
                embedded_player::intro_ranges(state),
              ))
              .width(Fill)
              .height(4),
            )
            .width(Fill)
            .height(Fill)
            .align_y(Alignment::End),
            minimal,
          ))
          .boxed(),
        );
      }
      let pause_indicator: Element<'_, Message> = if !visible && now_playing.paused {
        container(icon_with_color(
          Icon::Pause,
          IconSize::Custom(28.0),
          DARK_PALETTE.text.heading,
        ))
        .width(72)
        .height(72)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(cinema::pause_chip)
        .boxed()
      } else {
        space::horizontal().boxed()
      };
      layers = layers.push((container(pause_indicator).center(Fill)).boxed());
    }
    // The skip prompt floats independently of the transport: it stays
    // available in the minimal presentation without holding controls open.
    if let Some(prompt) = embedded_intro_prompt(state) {
      layers = layers.push(
        (reveal_player_chrome(
          container(prompt)
            .padding(iced::Padding {
              top: 0.0,
              right: embedded_inset(bounds.width),
              bottom: 20.0,
              left: 0.0,
            })
            .width(Fill)
            .height(Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::End),
          !visible,
        ))
        .boxed(),
      );
    }
    if let Some(feedback) = embedded_player::feedback(state) {
      layers = layers.push(
        (container(
          container(text(feedback).size(TOKENS.font_sizes.s16))
            .padding([TOKENS.spacing.s3, TOKENS.spacing.s5])
            .style(cinema::popover),
        )
        .center(Fill))
        .boxed(),
      );
    }
    if let Some(notice) = crate::app::pip::notice(state) {
      layers = layers.push(
        container(
          container(text(state.kernel.locale.message(notice)).size(14))
            .padding(TOKENS.spacing.s3)
            .style(cinema::prompt),
        )
        .padding(TOKENS.spacing.s4)
        .center(Fill)
        .boxed(),
      );
    }
    themer(
      Some(cinema::theme()),
      mouse_area(layers)
        .on_move(move |position| {
          Message::EmbeddedPlayer(embedded_player::Message::PointerMoved {
            position,
            bounds,
            controls_height: controls_reveal_height(bounds.width),
          })
        })
        .on_exit(Message::EmbeddedPlayer(
          embedded_player::Message::PointerLeft,
        ))
        .interaction(if embedded_player::cursor_visible(state) {
          iced::mouse::Interaction::Idle
        } else {
          iced::mouse::Interaction::Hidden
        }),
    )
    .boxed()
  })
  .boxed()
}

fn reveal_player_chrome<'a>(
  content: impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> + 'a,
  visible: bool,
) -> Element<'a, Message> {
  jellypilot_ui::widgets::motion::reveal(content, visible, false, TOKENS.durations.none)
}

fn observe_chrome_focus<'a>(
  content: impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> + 'a,
  region: embedded_player::FocusRegion,
) -> Element<'a, Message> {
  notice_interaction(content, move |interaction| {
    Message::EmbeddedPlayer(embedded_player::Message::FocusChanged(
      region,
      interaction.focused,
    ))
  })
}

fn embedded_volume_icon(muted: bool, volume: f64) -> Icon {
  if muted || volume <= 0.0 {
    Icon::VolumeMuted
  } else if volume <= 33.0 {
    Icon::VolumeLow
  } else if volume <= 66.0 {
    Icon::VolumeMedium
  } else {
    Icon::VolumeLoud
  }
}

fn embedded_more(state: &State) -> Element<'_, Message> {
  let open = embedded_player::options_open(state) || state.playback.audio_menu_open;
  let trigger = focus_tooltip(
    control_button(Some(Icon::More), None, ButtonVariant::Tonal)
      .id("playback-options-trigger")
      .style(cinema::control)
      .icon_size(IconSize::Custom(16.0))
      .padding(0)
      .width(Length::Fixed(40.0))
      .min_height(40.0)
      .content_centered(true)
      .on_press_maybe(
        (!state.playback.view.busy).then_some(Message::EmbeddedPlayer(
          embedded_player::Message::OptionsToggled,
        )),
      ),
    state.t("player-more"),
    TooltipOptions::default(),
  );
  let content = if !open {
    space().boxed()
  } else if state.playback.audio_menu_open {
    audio_content(state, true)
  } else {
    embedded_more_content(state)
  };
  popover(
    trigger,
    content,
    open,
    PopoverOptions {
      placement: Placement::Above,
      alignment: jellypilot_ui::overlay::Alignment::End,
      width: Some(300.0_f32.min((state.shell.window_size.width - 24.0).max(1.0))),
      appearance: PopoverAppearance::PlaybackMenu,
      consume_outside_press: true,
      ..PopoverOptions::default()
    },
    Message::EmbeddedPlayer(embedded_player::Message::OptionsDismissed),
  )
}

fn embedded_menu_row<'a>(
  state: &State,
  id: &'static str,
  icon: Icon,
  label: &'static str,
  status: String,
  action: Option<Message>,
) -> Element<'a, Message> {
  let label = state.t(label);
  control_button_content(
    move |control| {
      let color = if control == jellypilot_ui::icons::IconControlState::Disabled {
        DARK_PALETTE.text.muted
      } else {
        DARK_PALETTE.text.heading
      };
      row![
        icon_with_color(icon, IconSize::Custom(16.0), color),
        container(ellipsis_text(label.clone()).size(14).color(color)).width(Fill),
        container(
          ellipsis_text(status.clone())
            .size(12)
            .color(DARK_PALETTE.text.metadata)
        )
        .width(Length::Fit.max(100.0)),
      ]
      .spacing(12)
      .align_y(Alignment::Center)
      .boxed()
    },
    ButtonVariant::Text,
  )
  .id(id)
  .style(cinema::control)
  .radius(8.0)
  .padding([0, 12])
  .min_height(44.0)
  .width(Fill)
  .on_press_maybe(action)
  .boxed()
}

fn embedded_more_content(state: &State) -> Element<'_, Message> {
  use jellypilot_mpv::playback::tools::ToolState;
  let ready = !state.playback.view.busy && !state.playback.view.lifecycle.replacing;
  let (audio, audio_available) = match &state.playback.view.tracks {
    TracksView::Ready { tracks, audio, .. } => {
      let mut available = false;
      let mut selected = None;
      for track in tracks.iter().filter(|track| track.track_type == "audio") {
        available = true;
        if Some(track.id) == *audio {
          selected = Some(track);
        }
      }
      (
        selected.map_or_else(
          || state.t("common-unavailable"),
          |track| track_label(state.kernel.locale, track),
        ),
        available,
      )
    }
    TracksView::Loading => (state.t("common-loading"), false),
    TracksView::Unavailable => (state.t("common-unavailable"), false),
  };
  let looping = match &state.playback.view.tools.ab_loop {
    ToolState::Loading => state.t("common-loading"),
    ToolState::Unavailable | ToolState::Failed => state.t("common-unavailable"),
    ToolState::Ready(looping) if looping.enabled => state.t("ab-loop-configured"),
    ToolState::Ready(looping) if looping.a_seconds.is_some() || looping.b_seconds.is_some() => {
      state.t("ab-loop-disabled")
    }
    ToolState::Ready(_) => state.t("player-loop-unset"),
  };
  let mut content = column![
    embedded_menu_row(
      state,
      "player-more-audio",
      Icon::AudioTrack,
      "player-audio",
      audio,
      (ready && audio_available).then_some(Message::Playback(PlaybackMessage::AudioMenuToggled))
    ),
    embedded_menu_row(
      state,
      "player-more-queue",
      Icon::Playlist,
      "viewing-queue-title",
      state.playback.view.upcoming.entries.len().to_string(),
      ready.then_some(Message::Playback(PlaybackMessage::ViewingQueue(
        crate::app::playback::viewing_queue::Message::Open
      )))
    ),
    embedded_menu_row(
      state,
      "player-more-loop",
      Icon::Repeat,
      "ab-loop-title",
      looping,
      ready.then_some(Message::Playback(PlaybackMessage::Tools(
        crate::app::playback::tools::Message::OpenLoop
      )))
    ),
    embedded_menu_row(
      state,
      "player-more-information",
      Icon::Info,
      "player-information",
      String::new(),
      ready.then_some(Message::EmbeddedPlayer(
        embedded_player::Message::InformationToggled
      ))
    ),
  ]
  .spacing(4);
  if crate::app::pip::available(state) {
    content = content.push(embedded_menu_row(
      state,
      "player-more-pip",
      Icon::PictureInPicture,
      "player-pip",
      String::new(),
      ready.then_some(Message::Pip(crate::app::pip::Message::Enter)),
    ));
  }
  if let Some(mode) = crate::app::playback::series_intro_mode(&state.playback, &state.kernel) {
    content = content
      .push(
        container(
          container(space::horizontal())
            .width(Fill)
            .height(1)
            .style(cinema::separator),
        )
        .padding([0, 12])
        .boxed(),
      )
      .push(embedded_skip_toggle(state, mode));
  }
  container(
    scrollable(content)
      .smooth_scroll(false)
      .style(jellypilot_ui::theme::scrollable),
  )
  .height(Length::Fit.max((state.shell.window_size.height - 120.0).max(40.0)))
  .boxed()
}

fn embedded_volume<'a>(state: &'a State, now_playing: &NowPlayingView) -> Element<'a, Message> {
  let ready = !state.playback.view.busy;
  let intent =
    |intent| ready.then_some(Message::Playback(PlaybackMessage::Intent(Box::new(intent))));
  let volume: Element<'_, Message> = tracked_slider(
    slider(
      0.0..=100.0,
      state
        .playback
        .adjustments
        .view()
        .volume_preview
        .unwrap_or(now_playing.volume),
      SliderEvent::Changed,
    )
    .step(1.0)
    .on_release(SliderEvent::DragEnded)
    .height(40)
    .width(84.0)
    .style(if ready {
      cinema::volume
    } else {
      cinema::unavailable_slider
    }),
    embedded_player::is_volume_dragging(state),
    |event| {
      Message::Playback(match event {
        SliderEvent::DragStarted => PlaybackMessage::VolumeDragStarted,
        SliderEvent::Changed(value) => PlaybackMessage::VolumeChanged(value),
        SliderEvent::DragEnded => PlaybackMessage::VolumeReleased,
        SliderEvent::Adjusted(value) => PlaybackMessage::VolumeAdjusted(value),
      })
    },
  );
  let volume = if ready || embedded_player::is_volume_dragging(state) {
    volume
  } else {
    inert(volume)
  };
  let output = row![
    embedded_action(
      embedded_volume_icon(
        now_playing.muted,
        state
          .playback
          .adjustments
          .view()
          .volume_preview
          .unwrap_or(now_playing.volume),
      ),
      state.t(if now_playing.muted {
        "player-unmute"
      } else {
        "player-mute"
      }),
      ButtonVariant::Tonal,
      intent(PlaybackIntent::SetMuted(!now_playing.muted)),
    ),
    volume,
  ]
  .align_y(Alignment::Center);
  let trigger = focus_tooltip(
    control_button(
      Some(embedded_volume_icon(now_playing.muted, now_playing.volume)),
      None,
      ButtonVariant::Tonal,
    )
    .id("player-volume-trigger")
    .style(cinema::control)
    .icon_size(IconSize::Custom(16.0))
    .padding(0)
    .width(Length::Fixed(40.0))
    .min_height(40.0)
    .content_centered(true)
    .on_press_maybe(ready.then_some(Message::EmbeddedPlayer(
      embedded_player::Message::VolumeToggled,
    ))),
    state.t("player-volume"),
    TooltipOptions::default(),
  );
  popover(
    trigger,
    output,
    embedded_player::volume_open(state),
    PopoverOptions {
      placement: Placement::Above,
      appearance: PopoverAppearance::PlaybackMenu,
      width: Some(144.0),
      consume_outside_press: true,
      ..PopoverOptions::default()
    },
    Message::EmbeddedPlayer(embedded_player::Message::VolumeDismissed),
  )
}

fn embedded_action<'a>(
  icon: Icon,
  label: String,
  variant: ButtonVariant,
  action: Option<Message>,
) -> Element<'a, Message> {
  let volume_icon = matches!(
    icon,
    Icon::VolumeLow | Icon::VolumeMedium | Icon::VolumeLoud | Icon::VolumeMuted
  );
  let size = if variant == ButtonVariant::Primary {
    44.0
  } else {
    40.0
  };
  focus_tooltip(
    control_button(Some(icon), None, variant)
      .style(match icon {
        Icon::ChevronLeft => cinema::top_control,
        _ if volume_icon => cinema::volume_control,
        _ => cinema::control,
      })
      .icon_size(IconSize::Custom(match icon {
        Icon::Previous | Icon::Next => 22.0,
        Icon::ChevronLeft | Icon::ArrowsMaximize | Icon::ArrowsMinimize => 16.0,
        _ => 18.0,
      }))
      .padding(0)
      .width(Length::Fixed(size))
      .min_height(size)
      .content_centered(true)
      .on_press_maybe(action),
    label,
    TooltipOptions::default(),
  )
}

fn embedded_bar<'a>(
  state: &'a State,
  now_playing: &'a NowPlayingView,
  width: f32,
) -> Element<'a, Message> {
  let ready = !state.playback.view.busy;
  let intent =
    |intent| ready.then_some(Message::Playback(PlaybackMessage::Intent(Box::new(intent))));
  let identity = embedded_identity(state, now_playing, width > 900.0 - 2.0 * TOKENS.spacing.s9);
  let adjacent = |direction, icon, label| {
    let availability = match direction {
      AdjacentDirection::Previous => &state.playback.view.adjacent.previous,
      AdjacentDirection::Next => &state.playback.view.adjacent.next,
    };
    embedded_action(
      icon,
      state.t(label),
      ButtonVariant::Tonal,
      matches!(availability, AdjacentAvailability::Available { .. })
        .then(|| intent(PlaybackIntent::PlayAdjacent(direction)))
        .flatten(),
    )
  };
  let transport = row![
    adjacent(
      AdjacentDirection::Previous,
      Icon::Previous,
      "common-previous"
    ),
    embedded_action(
      if now_playing.paused {
        Icon::Play
      } else {
        Icon::Pause
      },
      state.t(if now_playing.paused {
        "common-play"
      } else {
        "common-pause"
      }),
      ButtonVariant::Primary,
      intent(PlaybackIntent::TogglePaused),
    ),
    adjacent(AdjacentDirection::Next, Icon::Next, "common-next"),
  ]
  .spacing(TOKENS.spacing.s4)
  .align_y(Alignment::Center);
  let tools = row![
    subtitle_popover(state, true, true),
    embedded_volume(state, now_playing),
    embedded_more(state),
    embedded_action(
      if state.shell.player_fullscreen {
        Icon::ArrowsMinimize
      } else {
        Icon::ArrowsMaximize
      },
      state.t("player-fullscreen-shortcut"),
      ButtonVariant::Tonal,
      intent(PlaybackIntent::ToggleFullscreen)
    ),
  ]
  .spacing(TOKENS.spacing.s2)
  .align_y(Alignment::Center)
  .boxed();
  let controls = embedded_controls(
    identity,
    transport.boxed(),
    tools,
    width,
    EMBEDDED_TOOLS_WIDTH,
  );
  // The controls float on the scrim without a card; `opaque` keeps the strip
  // from leaking presses into the pause-toggle surface behind it.
  let panel = opaque(
    container(column![embedded_timeline(state, now_playing), controls].spacing(TOKENS.spacing.s4))
      .padding([TOKENS.spacing.s3, TOKENS.spacing.s0])
      .width(Fill),
  )
  .boxed();
  let mut content = Column::<Element<'_, Message>>::new().spacing(TOKENS.spacing.s4);
  if let Some(prompt) = embedded_intro_prompt(state) {
    content = content.push((container(prompt).width(Fill).align_x(Alignment::End)).boxed());
  }
  content.push((panel).boxed()).boxed()
}

const EMBEDDED_TRANSPORT_WIDTH: f32 = 156.0;
const EMBEDDED_TOOLS_WIDTH: f32 = 4.0 * 40.0 + 3.0 * TOKENS.spacing.s2;

fn embedded_inset(width: f32) -> f32 {
  if width < 600.0 {
    TOKENS.spacing.s3
  } else {
    TOKENS.spacing.s9
  }
}

fn embedded_controls_height(width: f32, tools_width: f32) -> f32 {
  if width >= EMBEDDED_TRANSPORT_WIDTH + 2.0 * tools_width {
    56.0
  } else if width >= EMBEDDED_TRANSPORT_WIDTH + tools_width + TOKENS.spacing.s4 {
    56.0 + TOKENS.spacing.s3 + 44.0
  } else {
    56.0 + TOKENS.spacing.s3 + 44.0 + TOKENS.spacing.s3 + 40.0
  }
}

fn controls_reveal_height(width: f32) -> f32 {
  let inset = embedded_inset(width);
  let tools_width = EMBEDDED_TOOLS_WIDTH;
  // Timeline, inner padding, controls, bottom inset, and the prompt allowance.
  40.0
    + 2.0 * TOKENS.spacing.s3
    + TOKENS.spacing.s4
    + embedded_controls_height(width - 2.0 * inset, tools_width)
    + TOKENS.spacing.s4
    + inset
    + 48.0
}

fn embedded_controls<'a>(
  identity: Element<'a, Message>,
  transport: Element<'a, Message>,
  tools: Element<'a, Message>,
  width: f32,
  tools_width: f32,
) -> Element<'a, Message> {
  if width >= EMBEDDED_TRANSPORT_WIDTH + 2.0 * tools_width {
    // Fixed equal side slots prevent intrinsic metadata width from moving play.
    let side = (width - EMBEDDED_TRANSPORT_WIDTH) / 2.0;
    row![
      container(identity).width(side),
      transport,
      container(tools).width(side).align_x(Alignment::End),
    ]
    .align_y(Alignment::Center)
    .width(Fill)
    .boxed()
  } else if width >= EMBEDDED_TRANSPORT_WIDTH + tools_width + TOKENS.spacing.s4 {
    column![
      identity,
      row![transport, space::horizontal(), tools].align_y(Alignment::Center),
    ]
    .spacing(TOKENS.spacing.s3)
    .width(Fill)
    .boxed()
  } else {
    column![identity, transport, tools]
      .spacing(TOKENS.spacing.s3)
      .align_x(Alignment::Center)
      .width(Fill)
      .boxed()
  }
}

fn embedded_identity<'a>(
  state: &'a State,
  now_playing: &'a NowPlayingView,
  show_thumbnail: bool,
) -> Element<'a, Message> {
  let palette = &jellypilot_ui::tokens::DARK_PALETTE;
  let title = match state.playback.playable.as_ref() {
    Some(Playable::Library(item)) => item.name.as_str(),
    Some(Playable::Detail(item)) => item.name.as_str(),
    Some(Playable::Media(item)) => item.name.as_str(),
    None => now_playing.item.title.as_str(),
  };
  let caption = embedded_caption(state, now_playing);
  let has_queue = !matches!(state.playback.queue, QueueState::Unavailable);
  let title = control_button_content(
    move |_| {
      let content = row![ellipsis_text(title)
        .font(iced::Font {
          weight: iced::font::Weight::Semibold,
          ..HEADING_FONT
        })
        .size(14)
        .line_height(iced::Pixels(20.0))
        .color(palette.text.heading),];
      content
        .spacing(TOKENS.spacing.s1_5)
        .align_y(Alignment::Center)
        .boxed()
    },
    if state.playback.queue_menu_open {
      ButtonVariant::TonalActive
    } else {
      ButtonVariant::Tonal
    },
  )
  .style(cinema::control)
  .padding([TOKENS.spacing.s1, TOKENS.spacing.s1_5])
  .width(Length::Shrink)
  .min_height(40.0)
  .on_press_maybe(
    (!state.playback.view.busy && has_queue)
      .then_some(Message::Playback(PlaybackMessage::QueueMenuToggled)),
  );
  let identity = column![
    title,
    container(
      ellipsis_text(caption)
        .size(12)
        .line_height(iced::Pixels(16.0))
        .color(palette.text.metadata)
    )
    .padding([0.0, TOKENS.spacing.s1_5]),
  ];
  let identity = if show_thumbnail {
    row![embedded_thumbnail(state), identity]
      .spacing(TOKENS.spacing.s3)
      .align_y(Alignment::Center)
      .width(Fill)
  } else {
    row![identity].width(Fill)
  };
  popover(
    identity,
    if state.playback.queue_menu_open {
      queue_content(state)
    } else {
      iced::widget::Column::<Element<'_, Message>>::new().boxed()
    },
    state.playback.queue_menu_open,
    PopoverOptions {
      placement: Placement::Above,
      width: Some(320.0),
      appearance: PopoverAppearance::EmbeddedQueue,
      ..PopoverOptions::default()
    },
    Message::Playback(PlaybackMessage::QueueMenuDismissed),
  )
}

fn embedded_caption(state: &State, now_playing: &NowPlayingView) -> String {
  let episode = match state.playback.playable.as_ref() {
    Some(Playable::Library(item)) => (
      item.series_name.as_deref(),
      item.season_number,
      item.episode_number,
    ),
    Some(Playable::Detail(item)) => (
      item.series_name.as_deref(),
      item.season_number,
      item.episode_number,
    ),
    Some(Playable::Media(item)) => (
      item.series_name.as_deref(),
      item.parent_index_number,
      item.index_number,
    ),
    None => (None, None, None),
  };
  let mut caption = match episode {
    (Some(series), Some(season), Some(episode)) => format!("{series} · S{season}:E{episode}"),
    (Some(series), _, _) => series.to_owned(),
    _ => media_type(state.kernel.locale, &now_playing.item.item_type),
  };
  if let Some(duration) = now_playing
    .duration_seconds
    .filter(|duration| duration.is_finite() && *duration > 0.0)
  {
    let minutes = ((duration - now_playing.position_seconds).max(0.0) / 60.0).ceil() as i64;
    caption.push_str(" · ");
    caption.push_str(&state.format("player-remaining-minutes", &[("minutes", minutes.into())]));
  }
  caption
}

fn embedded_thumbnail(state: &State) -> Element<'_, Message> {
  if let Some(handle) = state
    .playback
    .artwork
    .get(PLAYER_THUMBNAIL_KEY)
    .and_then(|cell| cell.handle())
  {
    return rounded_image(handle.clone(), full_radius(TOKENS.radii.lg))
      .content_fit(ContentFit::Cover)
      .width(85)
      .height(48)
      .boxed();
  }
  container(icon_with_color(
    Icon::Movie,
    IconSize::Custom(22.0),
    jellypilot_ui::tokens::DARK_PALETTE.text.metadata,
  ))
  .width(85)
  .height(48)
  .align_x(Alignment::Center)
  .align_y(Alignment::Center)
  .boxed()
}
fn embedded_intro_prompt(state: &State) -> Option<Element<'_, Message>> {
  let prompt = state.playback.view.intro_prompt?;
  let ready = !state.playback.view.busy;
  let skip = control_button(
    None,
    Some(state.t(match prompt.kind {
      IntroSkipKind::Introduction => "player-skip-intro",
      IntroSkipKind::Credits => "player-skip-credits",
    })),
    ButtonVariant::Text,
  )
  .style(cinema::control)
  .label_size(13.0)
  .padding([TOKENS.spacing.s1_5, TOKENS.spacing.s2])
  .min_height(40.0)
  .on_press_maybe(
    ready.then_some(Message::Playback(PlaybackMessage::Intent(Box::new(
      PlaybackIntent::SkipIntro,
    )))),
  );
  let dismiss = focus_tooltip(
    control_button(Some(Icon::Close), None, ButtonVariant::Text)
      .style(cinema::control)
      .icon_size(IconSize::Custom(14.0))
      .padding(0)
      .width(Length::Fixed(40.0))
      .min_height(40.0)
      .content_centered(true)
      .on_press_maybe(
        ready.then_some(Message::Playback(PlaybackMessage::Intent(Box::new(
          PlaybackIntent::DismissIntro,
        )))),
      ),
    state.t("common-dismiss"),
    TooltipOptions::default(),
  );
  Some(
    opaque(
      container(
        row![skip, dismiss]
          .spacing(TOKENS.spacing.s1)
          .align_y(Alignment::Center),
      )
      .padding([TOKENS.spacing.s1, TOKENS.spacing.s2])
      .style(cinema::prompt),
    )
    .boxed(),
  )
}

/// Per-series Automatic/Manual preference (ADR 0045), independent of global settings.
fn embedded_skip_toggle<'a>(
  state: &'a State,
  mode: jellypilot_core::config::IntroMode,
) -> Element<'a, Message> {
  let automatic = mode == jellypilot_core::config::IntroMode::Automatic;
  let enabled = !state.playback.view.busy && !embedded_player::controls_blocked(state);
  let label = state.t("player-auto-skip-intro-credits");
  focus_tooltip(
    control_button_content(
      move |control_state| {
        row![
          container(ellipsis_text(label.clone()).size(14).color(if enabled {
            DARK_PALETTE.text.heading
          } else {
            DARK_PALETTE.text.muted
          }))
          .width(Fill),
          cinema::mini_switch(automatic, control_state),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .boxed()
      },
      ButtonVariant::Text,
    )
    .on_press_maybe(
      enabled.then_some(Message::Playback(PlaybackMessage::IntroModeChanged(
        !automatic,
      ))),
    )
    .id("player-more-auto-skip")
    .style(cinema::control)
    .radius(8.0)
    .padding([0, 12])
    .min_height(48.0)
    .width(Fill),
    state.t("player-auto-skip-intro-credits"),
    TooltipOptions::default(),
  )
}

fn embedded_seek_rail<'a>(
  state: &'a State,
  position: f64,
  duration: f64,
  preview: Element<'a, Message>,
) -> Element<'a, Message> {
  let enabled = !state.playback.view.busy || embedded_player::is_seek_dragging(state);
  let generation = embedded_player::timeline_generation(state);
  let rail = iced::widget::timeline(
    0.0..=duration,
    position.clamp(0.0, duration),
    move |action| {
      Message::EmbeddedPlayer(embedded_player::Message::Timeline { generation, action })
    },
  )
  .generation(generation)
  .step(1.0)
  .shift_step(10.0)
  .height(40)
  .width(Fill)
  .enabled(enabled)
  .style(cinema::timeline_input)
  .track(cinema::timeline_track(
    position.clamp(0.0, duration),
    duration,
    embedded_player::buffered_ranges(state),
    embedded_player::chapter_times(state),
    embedded_player::intro_ranges(state),
    embedded_player::seek_hover(state),
    enabled && state.playback.view.tools.seekable,
  ));
  // The shared widget measures from the 40px hit region's top, 20px above
  // the visible rail center. Paper's 24px offset from the 4px rail's bottom
  // therefore leaves a 22px center gap, or 2px above the hit region.
  rail.preview(preview).preview_gap(2.0).boxed()
}

fn embedded_seek_preview<'a>(
  frame: Option<embedded_player::ImagePreview<'_>>,
  tooltip_text: String,
  available_width: f32,
) -> Element<'a, Message> {
  let label = container(
    ellipsis_text(tooltip_text)
      .font(resolved_bold_mono_font())
      .size(14)
      .line_height(iced::Pixels(20.0))
      .color(DARK_PALETTE.text.heading),
  )
  .height(20)
  .center_x(Fill)
  .padding([0, 4]);
  let preview: Element<'_, Message> = if let Some(frame) = frame {
    let width = (available_width - 16.0).clamp(1.0, 240.0);
    let height = width * 9.0 / 16.0;
    let mut image = rounded_image(frame.image.clone(), full_radius(8.0))
      .content_fit(ContentFit::Contain)
      .width(width)
      .height(height);
    if let Some(tile) = frame.crop {
      image = image.crop(iced::Rectangle {
        x: tile.x,
        y: tile.y,
        width: tile.width,
        height: tile.height,
      });
    }
    column![image, label]
      .spacing(TOKENS.spacing.s2)
      .width(width)
      .boxed()
  } else {
    container(label)
      .width(Length::Fit.max(available_width.clamp(1.0, 280.0)))
      .boxed()
  };
  container(preview)
    .padding(TOKENS.spacing.s2)
    .style(cinema::seek_preview)
    .boxed()
}

fn embedded_timeline<'a>(state: &'a State, now_playing: &NowPlayingView) -> Element<'a, Message> {
  let position = state
    .playback
    .adjustments
    .view()
    .seek_preview
    .unwrap_or(now_playing.position_seconds);
  let mono_font = resolved_mono_font();
  let Some(duration) = now_playing
    .duration_seconds
    .filter(|v| v.is_finite() && *v > 0.0)
  else {
    return text(format_duration(position))
      .font(mono_font)
      .size(12)
      .line_height(iced::Pixels(12.0))
      .color(DARK_PALETTE.text.heading)
      .boxed();
  };
  let timeline = responsive(move |bounds| {
    let target = state
      .playback
      .adjustments
      .view()
      .seek_preview
      .or(embedded_player::seek_hover(state))
      .unwrap_or(position);
    let chapter_label = embedded_player::chapters(state).and_then(|chapters| {
      chapters
        .iter()
        .take_while(|chapter| chapter.time_seconds <= target)
        .last()
        .and_then(|chapter| chapter.title.as_deref())
    });
    let mut tooltip_text = format_duration(target);
    if let Some(label) = chapter_label {
      tooltip_text.push_str(" · ");
      tooltip_text.push_str(label);
    }
    if let Some(range) = state
      .playback
      .view
      .intro_ranges
      .iter()
      .find(|range| range.start_seconds <= target && target < range.end_seconds)
    {
      tooltip_text.push_str(" · ");
      tooltip_text.push_str(&state.t(match range.kind {
        IntroSkipKind::Introduction => "player-range-intro",
        IntroSkipKind::Credits => "player-range-credits",
      }));
    }
    embedded_seek_rail(
      state,
      position.clamp(0.0, duration),
      duration,
      embedded_seek_preview(
        embedded_player::seek_preview_frame(state),
        tooltip_text,
        bounds.width,
      ),
    )
  })
  .height(40);
  let remaining = (duration - position).max(0.0);
  row![
    text(format_duration(position))
      .font(mono_font)
      .size(12)
      .line_height(iced::Pixels(12.0))
      .color(DARK_PALETTE.text.heading),
    timeline,
    row![
      text(format!("-{}", format_duration(remaining)))
        .font(mono_font)
        .size(12)
        .line_height(iced::Pixels(12.0))
        .color(DARK_PALETTE.text.heading),
      text(format!("/ {}", format_duration(duration)))
        .font(mono_font)
        .size(10)
        .line_height(iced::Pixels(12.0))
        .color(DARK_PALETTE.text.muted),
    ]
    .spacing(TOKENS.spacing.s1)
    .align_y(Alignment::End),
  ]
  .spacing(TOKENS.spacing.s3)
  .align_y(Alignment::Center)
  .boxed()
}

fn intro_prompt(state: &State) -> Option<Element<'_, Message>> {
  let prompt = state.playback.view.intro_prompt?;
  Some(intro_prompt_element(state, prompt, true))
}

/// The intro-skip banner; `interactive` is false for the retained exit
/// presentation so its buttons publish nothing while the bar animates out.
fn intro_prompt_element<'a>(
  state: &'a State,
  prompt: IntroPromptView,
  interactive: bool,
) -> Element<'a, Message> {
  let palette = playback_palette(state);
  let label = state.t(match prompt.kind {
    IntroSkipKind::Introduction => "player-skip-intro",
    IntroSkipKind::Credits => "player-skip-credits",
  });
  let actions = row![
    control_button(
      Some(Icon::Next),
      Some(state.t("player-skip")),
      ButtonVariant::Primary,
    )
    .icon_size(IconSize::Sm)
    .spacing(TOKENS.spacing.s1_5)
    .padding([6, 12])
    .min_height(40.0)
    .on_press_maybe(
      interactive.then_some(Message::Playback(PlaybackMessage::Intent(Box::new(
        PlaybackIntent::SkipIntro
      ),)))
    ),
    control_button(
      Some(Icon::Close),
      Some(state.t("common-dismiss")),
      ButtonVariant::Tonal,
    )
    .icon_size(IconSize::Xs)
    .spacing(TOKENS.spacing.s1_5)
    .min_height(40.0)
    .on_press_maybe(
      interactive.then_some(Message::Playback(PlaybackMessage::Intent(Box::new(
        PlaybackIntent::DismissIntro
      ),)))
    ),
  ]
  .spacing(TOKENS.spacing.s2);
  container(row![
    row![
      icon_with_color(Icon::IntroSkip, IconSize::Md, palette.colors.primary),
      text(label)
        .font(HEADING_FONT)
        .size(16)
        .color(palette.text.secondary),
    ]
    .spacing(TOKENS.spacing.s2)
    .align_y(Alignment::Center),
    space::horizontal(),
    actions,
  ])
  .padding([TOKENS.spacing.s2, TOKENS.spacing.s3])
  .width(Fill)
  .style(|theme| jellypilot_ui::theme::surface_variant(theme, SurfaceVariant::Floating))
  .boxed()
}

fn adjacent_button<'a>(
  state: &State,
  direction: AdjacentDirection,
  label: &str,
) -> Element<'a, Message> {
  let availability = match direction {
    AdjacentDirection::Previous => &state.playback.view.adjacent.previous,
    AdjacentDirection::Next => &state.playback.view.adjacent.next,
  };
  let icon_variant = match direction {
    AdjacentDirection::Previous => Icon::Previous,
    AdjacentDirection::Next => Icon::Next,
  };
  let available = matches!(availability, AdjacentAvailability::Available { .. });
  let btn = control_button(Some(icon_variant), None, ButtonVariant::Tonal)
    .padding([6, 10])
    .width(Length::Fixed(40.0))
    .min_height(40.0)
    .content_centered(true)
    .on_press_maybe(
      available.then_some(Message::Playback(PlaybackMessage::Intent(Box::new(
        PlaybackIntent::PlayAdjacent(direction),
      )))),
    );
  tooltip(btn, label.to_owned(), TooltipOptions::default())
}

fn audio_popover(state: &State, icon_only: bool, embedded: bool) -> Element<'_, Message> {
  let has_audio_choices = match &state.playback.view.tracks {
    TracksView::Ready { tracks, .. } => tracks.iter().any(|track| track.track_type == "audio"),
    TracksView::Loading | TracksView::Unavailable => false,
  };
  let audio_btn_variant = if state.playback.audio_menu_open {
    ButtonVariant::TonalActive
  } else {
    ButtonVariant::Tonal
  };
  let trigger = control_button(
    Some(if embedded {
      Icon::HeadphonesSquare
    } else {
      Icon::AudioTrack
    }),
    (!icon_only).then(|| state.t("player-audio")),
    audio_btn_variant,
  )
  .style(if embedded {
    cinema::framed_control
  } else {
    jellypilot_ui::widgets::button::style
  })
  .icon_size(IconSize::Sm)
  .spacing(TOKENS.spacing.s1_5)
  .padding([6, 10])
  .min_height(40.0)
  .on_press_maybe(
    (has_audio_choices && (!embedded || !state.playback.view.busy))
      .then_some(Message::Playback(PlaybackMessage::AudioMenuToggled)),
  );
  let trigger = if icon_only {
    trigger
      .width(Length::Fixed(40.0))
      .padding(if embedded { [0, 0] } else { [6, 10] })
      .content_centered(embedded)
  } else {
    trigger
  };
  let trigger = menu_hint(trigger.boxed(), state.t("player-audio"), icon_only);

  popover(
    trigger,
    audio_content(state, embedded),
    state.playback.audio_menu_open,
    PopoverOptions {
      placement: Placement::Above,
      width: Some(240.0),
      appearance: if embedded {
        PopoverAppearance::EmbeddedPlayer
      } else {
        PopoverAppearance::Default
      },
      ..PopoverOptions::default()
    },
    Message::Playback(PlaybackMessage::AudioMenuDismissed),
  )
}

fn audio_content(state: &State, embedded: bool) -> Element<'_, Message> {
  let palette = playback_palette(state);
  let menu = match &state.playback.view.tracks {
    TracksView::Ready { tracks, audio, .. } => {
      let choices = track_choices(state.kernel.locale, tracks, "audio", false);
      let original_language = state
        .playback
        .view
        .now_playing
        .as_ref()
        .and_then(|view| view.item.original_language.as_deref());
      if choices.is_empty() {
        column![text(state.t("player-no-audio"))
          .size(12)
          .color(palette.text.metadata)]
        .spacing(TOKENS.spacing.s1)
        .width(Fill)
      } else {
        let mut col = Column::<Element<'_, Message>>::new()
          .spacing(TOKENS.spacing.s1)
          .width(Fill);
        for choice in choices {
          let active = choice.id == *audio;
          let id = choice.id.unwrap_or_default();
          let is_original = original_language.is_some_and(|original| {
            choice
              .id
              .and_then(|id| tracks.iter().find(|track| track.id == id))
              .and_then(|track| track.language.as_deref())
              .is_some_and(|language| jellypilot_media_server::languages_match(language, original))
          });
          col = col.push(
            (control_button_content(
              move |_| {
                let active_marker: Element<'_, Message> = if active {
                  icon_with_color(Icon::Check, IconSize::Xs, palette.colors.primary).boxed()
                } else {
                  space::horizontal().width(14).boxed()
                };
                let mut row = row![text(choice.label.clone()).width(Fill).size(13)];
                if is_original {
                  row = row
                    .push((space::horizontal().width(TOKENS.spacing.s2)).boxed())
                    .push(
                      (text(state.t("player-original-track"))
                        .size(11)
                        .color(palette.text.metadata))
                      .boxed(),
                    );
                }
                row
                  .push((active_marker).boxed())
                  .align_y(Alignment::Center)
                  .boxed()
              },
              if embedded && active {
                ButtonVariant::PillActive
              } else {
                ButtonVariant::Text
              },
            )
            .padding(if embedded {
              [TOKENS.spacing.s2, TOKENS.spacing.s2_5]
            } else {
              [6.0, 10.0]
            })
            .min_height(40.0)
            .width(Fill)
            .on_press_maybe(
              (!embedded || !state.playback.view.busy)
                .then_some(Message::Playback(PlaybackMessage::AudioTrackSelected(id))),
            ))
            .boxed(),
          );
        }
        col
      }
    }
    TracksView::Loading => column![text(state.t("player-loading-audio"))
      .size(12)
      .color(palette.text.metadata)]
    .spacing(TOKENS.spacing.s1)
    .width(Fill),
    TracksView::Unavailable => column![text(state.t("player-unavailable-audio"))
      .size(12)
      .color(palette.text.metadata)]
    .spacing(TOKENS.spacing.s1)
    .width(Fill),
  };
  let menu: Element<'_, Message> = if embedded {
    container(
      scrollable(menu)
        .smooth_scroll(false)
        .style(jellypilot_ui::theme::scrollable),
    )
    .height(Length::Fit.max(QUEUE_MENU_MAX_HEIGHT))
    .boxed()
  } else {
    menu.boxed()
  };
  menu
}

fn subtitle_popover(state: &State, icon_only: bool, embedded: bool) -> Element<'_, Message> {
  let sub_btn_variant = if state.playback.subtitle_menu_open {
    ButtonVariant::TonalActive
  } else {
    ButtonVariant::Tonal
  };
  let trigger = control_button(
    Some(Icon::Subtitles),
    (!icon_only).then(|| state.t("player-subtitles")),
    sub_btn_variant,
  )
  .style(if embedded {
    cinema::control
  } else {
    jellypilot_ui::widgets::button::style
  })
  .icon_size(IconSize::Sm)
  .spacing(TOKENS.spacing.s1_5)
  .padding([6, 10])
  .min_height(40.0)
  .on_press_maybe(
    (state.playback.view.now_playing.is_some() && (!embedded || !state.playback.view.busy))
      .then_some(Message::Playback(PlaybackMessage::SubtitleMenuToggled)),
  );
  let trigger = if icon_only {
    trigger
      .width(Length::Fixed(40.0))
      .padding(if embedded { [0, 0] } else { [6, 10] })
      .content_centered(embedded)
  } else {
    trigger
  };
  menu_hint(
    trigger.id("playback-subtitles-trigger").boxed(),
    state.t("player-subtitles"),
    icon_only,
  )
}

/// Maximum height of the episode queue list before it scrolls.
const QUEUE_MENU_MAX_HEIGHT: f32 = 280.0;
const QUEUE_SCROLL_ID: &str = "player-queue";
const QUEUE_CURRENT_ID: &str = "player-queue-current";

/// Reveal the active row after the popover is laid out. Measure the row instead
/// of multiplying an index by a fixed height: localized titles can wrap.
pub(crate) fn reveal_current_queue_item() -> iced::Task<Message> {
  use iced::advanced::widget;

  struct Reveal {
    queue_id: widget::Id,
    current_id: widget::Id,
    viewport: Option<(iced::Rectangle, iced::Rectangle)>,
    current: Option<iced::Rectangle>,
  }
  impl<T: 'static> widget::Operation<T> for Reveal {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation<T>)) {
      visit(self);
    }

    fn scrollable(
      &mut self,
      id: Option<&widget::Id>,
      bounds: iced::Rectangle,
      content: iced::Size,
      _translation: iced::Vector,
      _state: &mut dyn widget::operation::Scrollable,
    ) {
      let content = iced::Rectangle::new(bounds.position(), content);
      if id == Some(&self.queue_id) {
        self.viewport = Some((bounds, content));
      }
    }

    fn container(
      &mut self,
      id: Option<&widget::Id>,
      bounds: iced::Rectangle,
      _viewport: &iced::Rectangle,
    ) {
      if id == Some(&self.current_id) {
        self.current = Some(bounds);
      }
    }

    fn finish(&self) -> widget::operation::Outcome<T> {
      let (Some((viewport, content)), Some(current)) = (self.viewport, self.current) else {
        return widget::operation::Outcome::None;
      };
      let inset = ((viewport.height - current.height) / 2.0).max(0.0);
      widget::operation::Outcome::Chain(Box::new(widget::operation::scrollable::scroll_to(
        self.queue_id.clone(),
        scrollable::AbsoluteOffset {
          x: None,
          y: Some((current.y - content.y - inset).max(0.0)),
        },
        iced::advanced::widget::operation::Animation::Instant,
      )))
    }
  }
  widget::operate(Reveal {
    queue_id: widget::Id::new(QUEUE_SCROLL_ID),
    current_id: widget::Id::new(QUEUE_CURRENT_ID),
    viewport: None,
    current: None,
  })
}

/// Current-season episode queue popover shared by the bar and the compact
/// player. Rows follow season episode order; the actively playing episode is
/// marked and not selectable.
fn queue_popover(state: &State, icon_only: bool) -> Element<'_, Message> {
  let available = !matches!(state.playback.queue, QueueState::Unavailable);
  let queue_btn_variant = if state.playback.queue_menu_open {
    ButtonVariant::TonalActive
  } else {
    ButtonVariant::Tonal
  };
  let trigger = control_button(
    Some(Icon::Playlist),
    (!icon_only).then(|| state.t("player-queue")),
    queue_btn_variant,
  )
  .icon_size(IconSize::Sm)
  .spacing(TOKENS.spacing.s1_5)
  .padding([6, 10])
  .min_height(40.0)
  .on_press_maybe(available.then_some(Message::Playback(PlaybackMessage::QueueMenuToggled)));
  let trigger = if icon_only {
    trigger.width(Length::Fixed(40.0))
  } else {
    trigger
  };
  let trigger = menu_hint(trigger.boxed(), state.t("player-queue"), icon_only);
  let menu = queue_content(state);

  popover(
    trigger,
    menu,
    state.playback.queue_menu_open,
    PopoverOptions {
      placement: Placement::Above,
      width: Some(320.0),
      ..PopoverOptions::default()
    },
    Message::Playback(PlaybackMessage::QueueMenuDismissed),
  )
}

fn playback_palette(state: &State) -> &'static jellypilot_ui::tokens::ThemePalette {
  if embedded_player::active(state) {
    &jellypilot_ui::tokens::DARK_PALETTE
  } else {
    state.palette()
  }
}

fn queue_content(state: &State) -> Element<'_, Message> {
  let palette = playback_palette(state);
  let embedded = embedded_player::active(state);
  let menu: Element<'_, Message> = match &state.playback.queue {
    QueueState::Ready(items) => {
      if items.is_empty() {
        column![text(state.t("player-no-episodes"))
          .size(12)
          .color(palette.text.metadata)]
        .spacing(TOKENS.spacing.s1)
        .width(Fill)
        .boxed()
      } else {
        let current_id = state
          .playback
          .view
          .now_playing
          .as_ref()
          .map(|view| view.item.item_id.as_str());
        let mut rows = Column::<Element<'_, Message>>::new()
          .spacing(TOKENS.spacing.s1)
          .width(Fill);
        for item in items {
          let is_current = current_id == Some(item.id.as_str());
          let row: Element<'_, Message> = if embedded {
            embedded_queue_row(state, item, is_current)
          } else {
            let row_variant = if is_current {
              ButtonVariant::Secondary
            } else {
              ButtonVariant::Text
            };
            control_button_content(
              move |_| {
                let mut label = iced::widget::Row::<Element<'_, Message>>::new()
                  .spacing(TOKENS.spacing.s2)
                  .align_y(Alignment::Center)
                  .width(Fill);
                if let (Some(season), Some(episode)) = (item.season_number, item.episode_number) {
                  label = label.push(
                    (text(format!("S{season:02}E{episode:02}"))
                      .size(11)
                      .color(palette.text.metadata))
                    .boxed(),
                  );
                }
                label = label.push((text(item.name.clone()).width(Fill).size(13)).boxed());
                let marker: Element<'_, Message> = if is_current {
                  icon_with_color(Icon::Check, IconSize::Xs, palette.colors.primary).boxed()
                } else {
                  space::horizontal().width(14).boxed()
                };
                row![label, marker].align_y(Alignment::Center).boxed()
              },
              row_variant,
            )
            .padding([6, 10])
            .min_height(40.0)
            .width(Fill)
            .on_press_maybe((!is_current).then_some(Message::Playback(
              PlaybackMessage::QueueItemSelected(Box::new(item.clone())),
            )))
            .boxed()
          };
          rows = rows.push(
            (if is_current {
              container(row).id(QUEUE_CURRENT_ID).width(Fill).boxed()
            } else {
              row
            })
            .boxed(),
          );
        }
        let mut list = scrollable(rows)
          .smooth_scroll(false)
          .id(QUEUE_SCROLL_ID)
          .width(Fill)
          .style(jellypilot_ui::theme::scrollable);
        if embedded {
          let epoch = embedded_player::queue_artwork(state).epoch();
          list = list.on_scroll(move |viewport| {
            let viewport = viewport.viewport;
            let offset = viewport.absolute_offset().y;
            Message::EmbeddedPlayer(embedded_player::Message::QueueScrolled {
              epoch,
              item_count: items.len(),
              top: offset > 0.5,
              bottom: offset + viewport.bounds.height < viewport.content.height - 0.5,
            })
          });
        }
        let list = container(list).height(Length::Fit.max(if embedded {
          EMBEDDED_QUEUE_MENU_MAX_HEIGHT
        } else {
          QUEUE_MENU_MAX_HEIGHT
        }));
        if embedded {
          let (top, bottom) = embedded_player::queue_scroll_edges(state);
          let mut layers = stack![list];
          for (edge, visible) in [(true, top), (false, bottom)] {
            if visible {
              layers = layers.push(
                (container(
                  container(space::horizontal())
                    .width(Fill)
                    .height(16)
                    .style(move |_| cinema::queue_fade(edge)),
                )
                .width(Fill)
                .height(Fill)
                .padding(iced::Padding {
                  right: 8.0,
                  ..iced::Padding::ZERO
                })
                .align_y(if edge {
                  Alignment::Start
                } else {
                  Alignment::End
                }))
                .boxed(),
              );
            }
          }
          iced::widget::keyed::Column::with_children([(items.len(), layers.boxed())])
            .width(Fill)
            .boxed()
        } else {
          list.boxed()
        }
      }
    }
    QueueState::Loading => column![text(state.t("player-loading-episodes"))
      .size(12)
      .color(palette.text.metadata)]
    .spacing(TOKENS.spacing.s1)
    .width(Fill)
    .boxed(),
    QueueState::Unavailable | QueueState::Failed => {
      column![text(state.t("player-unavailable-queue"))
        .size(12)
        .color(palette.text.metadata)]
      .spacing(TOKENS.spacing.s1)
      .width(Fill)
      .boxed()
    }
  };
  if embedded {
    observe_images(menu)
  } else {
    menu
  }
}

/// Maximum height of the embedded episode queue before it scrolls.
const EMBEDDED_QUEUE_MENU_MAX_HEIGHT: f32 = 186.0;

/// One embedded queue row: 56×32 landscape thumbnail, episode code and title,
/// and a series/runtime caption. The playing episode keeps its highlight.
fn embedded_queue_row<'a>(
  state: &'a State,
  item: &'a VideoLibraryItem,
  is_current: bool,
) -> Element<'a, Message> {
  control_button_content(
    move |_| {
      row![
        queue_thumbnail(state, item),
        queue_row_label(state, item, is_current)
      ]
      .spacing(TOKENS.spacing.s2_5)
      .align_y(Alignment::Center)
      .boxed()
    },
    ButtonVariant::Text,
  )
  .padding([TOKENS.spacing.s2, TOKENS.spacing.s2_5])
  .width(Fill)
  .on_press_maybe(
    (!is_current && !state.playback.view.busy)
      .then(|| Message::Playback(PlaybackMessage::QueueItemSelected(Box::new(item.clone())))),
  )
  .style(if is_current {
    queue_row_current
  } else {
    queue_row_idle
  })
  .boxed()
}

fn queue_row_label<'a>(
  state: &'a State,
  item: &'a VideoLibraryItem,
  is_current: bool,
) -> Column<Element<'a, Message>> {
  let title = queue_item_title(item);
  let mut label = column![ellipsis_text(title)
    .size(13)
    .line_height(iced::Pixels(16.0))
    .color(if is_current {
      DARK_PALETTE.text.heading
    } else {
      DARK_PALETTE.text.secondary
    }),]
  .spacing(TOKENS.spacing.s0_5)
  .width(Fill);
  let subtitle = if is_current {
    Some(state.t("player-queue-now-playing"))
  } else {
    queue_item_subtitle(state, item)
  };
  if let Some(subtitle) = subtitle {
    label = label.push(
      (ellipsis_text(subtitle)
        .size(12)
        .line_height(iced::Pixels(14.0))
        .color(if is_current {
          DARK_PALETTE.colors.secondary
        } else {
          DARK_PALETTE.text.metadata
        }))
      .boxed(),
    );
  }
  label
}

/// `ControlButton` styles are plain functions; these adapt the cinema queue
/// row treatment for the current and idle states.
fn queue_row_current(
  theme: &iced::Theme,
  _variant: ButtonVariant,
  status: iced::widget::button::Status,
) -> iced::widget::button::Style {
  cinema::queue_row(true)(theme, status)
}

fn queue_row_idle(
  theme: &iced::Theme,
  _variant: ButtonVariant,
  status: iced::widget::button::Status,
) -> iced::widget::button::Style {
  cinema::queue_row(false)(theme, status)
}

fn queue_item_title(item: &VideoLibraryItem) -> String {
  match (item.season_number, item.episode_number) {
    (Some(season), Some(episode)) => format!("S{season:02}E{episode:02} · {}", item.name),
    _ => item.name.clone(),
  }
}

fn queue_item_subtitle(state: &State, item: &VideoLibraryItem) -> Option<String> {
  let mut parts: Vec<String> = Vec::new();
  if let Some(series) = item.series_name.as_deref() {
    parts.push(series.to_owned());
  }
  if let Some(runtime) = item
    .runtime_seconds
    .filter(|runtime| runtime.is_finite() && *runtime > 0.0)
  {
    parts.push(state.format(
      "player-queue-runtime-minutes",
      &[("minutes", ((runtime / 60.0).round() as i64).into())],
    ));
  }
  if parts.is_empty() {
    None
  } else {
    Some(parts.join(" · "))
  }
}

fn queue_thumbnail<'a>(state: &'a State, item: &'a VideoLibraryItem) -> Element<'a, Message> {
  let thumbnail: Element<'a, Message> = if let Some(handle) = embedded_player::queue_artwork(state)
    .get(&item.id)
    .and_then(|cell| cell.handle())
  {
    rounded_image(handle.clone(), full_radius(TOKENS.radii.none))
      .content_fit(ContentFit::Cover)
      .width(56)
      .height(32)
      .boxed()
  } else {
    container(icon_with_color(
      Icon::Movie,
      IconSize::Custom(16.0),
      DARK_PALETTE.text.metadata,
    ))
    .width(56)
    .height(32)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .boxed()
  };
  if let Some(image_id) = crate::app::home::landscape_image_id(item) {
    observe_image(
      thumbnail,
      ArtworkSurface::PlayerQueue,
      embedded_player::queue_artwork(state).epoch(),
      ImageSpec {
        key: item.id.clone(),
        image_id: image_id.to_owned(),
        size_class: ArtworkSizeClass::Card,
        derived: Default::default(),
      },
      ImageAxis::Vertical,
    )
  } else {
    thumbnail
  }
}

fn menu_hint(
  trigger: Element<'_, Message>,
  label: String,
  icon_only: bool,
) -> Element<'_, Message> {
  if !icon_only {
    return trigger;
  }
  tooltip(trigger, label, TooltipOptions::default())
}

fn track_choices(
  locale: Localizer,
  tracks: &[TrackInfo],
  track_type: &str,
  include_off: bool,
) -> Vec<TrackChoice> {
  let mut choices = Vec::with_capacity(tracks.len() + usize::from(include_off));
  if include_off {
    choices.push(TrackChoice {
      id: None,
      label: locale.text("common-off"),
    });
  }
  choices.extend(
    tracks
      .iter()
      .filter(|track| track.track_type == track_type)
      .map(|track| TrackChoice {
        id: Some(track.id),
        label: track_label(locale, track),
      }),
  );
  choices
}

fn track_label(locale: Localizer, track: &TrackInfo) -> String {
  match (track.title.as_deref(), track.language.as_deref()) {
    (Some(title), Some(language)) => format!("{title} · {language}"),
    (Some(title), None) => title.to_owned(),
    (None, Some(language)) => language.to_owned(),
    (None, None) => locale.format("player-track", &[("number", track.id.into())]),
  }
}

fn playback_caption(state: &State) -> String {
  playback_surface_caption(&state.playback, state.kernel.locale)
}

/// Caption for a playback surface; the retained-bar snapshot calls this with
/// the surface alone so it can run while the surface is mutably borrowed.
pub(crate) fn playback_surface_caption(
  surface: &crate::app::playback::Surface,
  locale: Localizer,
) -> String {
  let Some(playable) = surface.playable.as_ref() else {
    return surface
      .view
      .now_playing
      .as_ref()
      .map(|view| media_type(locale, &view.item.item_type))
      .unwrap_or_default();
  };
  match playable {
    Playable::Library(item) => media_caption(
      locale,
      &item.item_type,
      item.series_name.as_deref(),
      item.season_number,
      item.episode_number,
    ),
    Playable::Detail(item) => media_caption(
      locale,
      &item.item_type,
      item.series_name.as_deref(),
      item.season_number,
      item.episode_number,
    ),
    Playable::Media(item) => media_caption(
      locale,
      &item.item_type,
      item.series_name.as_deref(),
      item.parent_index_number,
      item.index_number,
    ),
  }
}

fn media_caption(
  locale: Localizer,
  item_type: &str,
  series_name: Option<&str>,
  season: Option<i32>,
  episode: Option<i32>,
) -> String {
  let item_type = media_type(locale, item_type);
  match (series_name, season, episode) {
    (Some(series), Some(season), Some(episode)) => {
      format!("{series} · S{season:02}E{episode:02}")
    }
    (Some(series), _, _) => format!("{series} · {item_type}"),
    _ => item_type,
  }
}

fn media_type(locale: Localizer, item_type: &str) -> String {
  locale.text(match item_type {
    "Movie" => "player-movie",
    "Episode" => "player-episode",
    "Series" => "player-series",
    "Season" => "player-season",
    "Video" => "player-video",
    "Audio" => "player-audio",
    "MusicVideo" => "player-music-video",
    _ => "player-media",
  })
}

fn playback_artwork(state: &State, width: f32, height: f32) -> Element<'_, Message> {
  let handle = state
    .playback
    .artwork
    .get(PLAYER_IMAGE_KEY)
    .and_then(|cell| cell.handle());
  artwork_element(handle, playback_palette(state), width, height)
}

/// Artwork for the bar and compact player; the retained exit presentation
/// passes its captured handle so the thumbnail survives playback teardown.
fn artwork_element<'a>(
  handle: Option<&iced::widget::image::Handle>,
  palette: &'static ThemePalette,
  width: f32,
  height: f32,
) -> Element<'a, Message> {
  if let Some(handle) = handle {
    return rounded_image(handle.clone(), full_radius(TOKENS.radii.lg))
      .content_fit(ContentFit::Cover)
      .width(width)
      .height(height)
      .boxed();
  }
  container(icon_with_color(
    Icon::Movie,
    IconSize::Custom(26.0),
    palette.colors.onSurfaceVariant,
  ))
  .width(width)
  .height(height)
  .align_x(Alignment::Center)
  .align_y(Alignment::Center)
  .style(|_theme| container::Style {
    background: Some(iced::Background::Color(
      palette.colors.surfaceContainerLowest,
    )),
    border: iced::Border {
      smoothing: jellypilot_ui::widgets::container::SURFACE_SMOOTHING,
      radius: full_radius(TOKENS.radii.lg),
      width: 0.0,
      color: iced::Color::TRANSPARENT,
    },
    ..container::Style::default()
  })
  .boxed()
}
#[cfg(test)]
mod tests {
  use super::*;
  use crate::app::message::{Message, PlaybackMessage};
  use iced::advanced::Widget as _;
  use jellypilot_core::intro_skipper::IntroSkipMode;
  use jellypilot_core::now_playing_adjustments::{Control, Input as AdjustmentInput};
  use jellypilot_media_server::VideoLibraryItem;
  use jellypilot_mpv::playback::{
    NowPlayingItem, Playable, PlaybackError, PlaybackOutcome, PlaybackRefreshOutcome,
    PlaybackRefreshState, PlaybackSnapshot, PlaybackStartOutcome, PlaybackStartPosition,
  };
  use jellypilot_mpv::playback_session::{
    ControllerSettlement, IntroAvailability, IntroPromptView, NowPlayingView, PlaybackEffect,
    PlaybackEvent, PlaybackInput, PlaybackIntent,
  };
  use jellypilot_mpv::PlayerState;
  use std::time::Instant;

  #[tokio::test]
  async fn revealed_chrome_reports_keyboard_focus_and_releases_on_picture_press() {
    use iced::advanced::{renderer::Headless, widget};
    use iced::{keyboard, window, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};
    use jellypilot_ui::widgets::control_button::FocusVisibility;
    use jellypilot_ui::widgets::focus_scope::focus_scope;

    let visibility = FocusVisibility::default();
    let view = |visible| {
      focus_scope(
        reveal_player_chrome(
          observe_chrome_focus(
            control_button(Some(Icon::ChevronLeft), None, ButtonVariant::Tonal)
              .id("player-focus-back")
              .width(Length::Fixed(40.0))
              .min_height(40.0)
              .on_press(Message::EmbeddedPlayer(embedded_player::Message::Back)),
            embedded_player::FocusRegion::Back,
          ),
          visible,
        ),
        visibility.clone(),
      )
    };
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let size = Size::new(600.0, 300.0);
    let picture = Point::new(400.0, 200.0);
    let redraw = Event::Window(window::Event::RedrawRequested(Instant::now()));
    let mut ui = UserInterface::build(view(false), size, Cache::new(), &mut renderer);
    dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(keyboard::key::Named::Tab),
        modified_key: keyboard::Key::Named(keyboard::key::Named::Tab),
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Tab),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::NONE,
        text: None,
        repeat: false,
      })],
      picture,
    );
    ui.operate(
      &renderer,
      &mut widget::operation::focusable::focus::<()>(widget::Id::new("player-focus-back")),
    );
    assert!(dispatch_embedded(
      &mut ui,
      &mut renderer,
      std::slice::from_ref(&redraw),
      picture
    )
    .is_empty());

    let mut ui = UserInterface::build(view(true), size, ui.into_cache(), &mut renderer);
    ui.operate(
      &renderer,
      &mut widget::operation::focusable::focus::<()>(widget::Id::new("player-focus-back")),
    );
    let messages = dispatch_embedded(&mut ui, &mut renderer, &[redraw], picture);
    assert!(messages.iter().any(|message| matches!(
      message,
      Message::EmbeddedPlayer(embedded_player::Message::FocusChanged(
        embedded_player::FocusRegion::Back,
        true
      ))
    )));
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[Event::Mouse(iced::mouse::Event::ButtonPressed(
        iced::mouse::Button::Left,
      ))],
      picture,
    );
    assert!(messages.iter().any(|message| matches!(
      message,
      Message::EmbeddedPlayer(embedded_player::Message::FocusChanged(
        embedded_player::FocusRegion::Back,
        false
      ))
    )));
  }

  #[cfg(target_os = "linux")]
  #[test]
  fn video_surface_toggles_only_on_left_press_inside_picture() {
    use iced::advanced::{layout, renderer, renderer::Headless, widget::Tree, Shell};
    use iced::{mouse, Event, Point, Rectangle, Size};

    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
      renderer::Settings {
        font: iced::Font::DEFAULT,
        text_size: 16.0.into(),
        line_height: jellypilot_ui::fonts::DEFAULT_LINE_HEIGHT,
        metrics_hinting: false,
      },
      Some("tiny-skia"),
    ))
    .expect("headless renderer");
    let bounds = Rectangle::with_size(Size::new(320.0, 180.0));
    let mut content = video_surface();
    let mut tree = Tree::empty();
    tree.diff(&mut content);
    let node = crate::app::test_support::layout_widget(
      &mut content,
      &mut tree,
      &renderer,
      &layout::Limits::new(bounds.size(), bounds.size()),
    );
    for (event, cursor, toggles) in [
      (
        mouse::Event::ButtonPressed(mouse::Button::Left),
        Point::new(160.0, 90.0),
        true,
      ),
      (
        mouse::Event::ButtonReleased(mouse::Button::Left),
        Point::new(160.0, 90.0),
        false,
      ),
      (
        mouse::Event::ButtonPressed(mouse::Button::Right),
        Point::new(160.0, 90.0),
        false,
      ),
      (
        mouse::Event::ButtonPressed(mouse::Button::Left),
        Point::new(350.0, 90.0),
        false,
      ),
      (
        mouse::Event::ButtonPressed(mouse::Button::Left),
        Point::new(160.0, 90.0),
        true,
      ),
    ] {
      let mut messages = iced::advanced::shell::Bus::new();
      content.update(
        &mut tree,
        &Event::Mouse(event),
        node.layout(),
        mouse::Cursor::Available(cursor),
        &renderer,
        &mut Shell::new(
          &iced::window::Headless,
          iced::advanced::shell::Waker::noop(),
          &mut messages,
        ),
        &bounds,
      );
      let toggles_emitted = messages
        .drain()
        .filter(|(message, _)| {
          matches!(
            message,
            Message::Playback(PlaybackMessage::Intent(intent))
              if matches!(**intent, PlaybackIntent::TogglePaused)
          )
        })
        .count();
      assert_eq!(toggles_emitted, usize::from(toggles));
    }
  }

  fn dispatch_embedded(
    ui: &mut iced_runtime::user_interface::UserInterface<'_, Message, iced::Theme, iced::Renderer>,
    renderer: &mut iced::Renderer,
    events: &[iced::Event],
    cursor: iced::Point,
  ) -> Vec<Message> {
    let mut bus = iced::advanced::shell::Bus::new();
    let _ = ui.update(
      &iced::window::Headless,
      &iced::advanced::shell::Waker::noop(),
      events,
      iced::mouse::Cursor::Available(cursor),
      renderer,
      &mut bus,
    );
    bus.drain().map(|(message, _)| message).collect()
  }

  fn pause_toggles(messages: &[Message]) -> usize {
    messages
      .iter()
      .filter(|message| {
        matches!(
          message,
          Message::Playback(PlaybackMessage::Intent(intent))
            if matches!(**intent, PlaybackIntent::TogglePaused)
        )
      })
      .count()
  }

  #[tokio::test]
  async fn inactive_window_retains_activation_guard_when_player_mounts() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, window, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};
    let mut state = State::boot(false);
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let size = Size::new(1100.0, 700.0);
    let picture = Point::new(550.0, 200.0);
    let mut ui = UserInterface::build(
      super::super::view(&state),
      size,
      Cache::new(),
      &mut renderer,
    );
    dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[Event::Window(window::Event::Unfocused)],
      picture,
    );
    let cache = ui.into_cache();
    state.playback.view.now_playing = Some(test_now_playing());
    state.shell.player_fullscreen = true;
    let mut ui = UserInterface::build(super::super::view(&state), size, cache, &mut renderer);
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Focused),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 0);
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
      ))],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 1);
  }

  #[tokio::test]
  async fn captured_overlay_selection_consumes_activation_before_picture_click() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, window, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};
    let state = State::boot(false);
    let composition = |open| {
      guard_activation(
        stack![
          video_surface(),
          popover(
            space().width(100).height(40),
            iced::widget::button("Audio")
              .width(100)
              .height(40)
              .on_press(Message::Playback(PlaybackMessage::AudioTrackSelected(1))),
            open,
            PopoverOptions {
              placement: Placement::Below,
              width: Some(140.0),
              ..PopoverOptions::default()
            },
            Message::Playback(PlaybackMessage::AudioMenuDismissed),
          ),
        ]
        .width(Fill)
        .height(Fill),
        &state,
      )
    };
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let size = Size::new(600.0, 400.0);
    let mut ui = UserInterface::build(composition(true), size, Cache::new(), &mut renderer);
    let point = Point::new(50.0, 70.0);
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Unfocused),
        Event::Window(window::Event::Focused),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      point,
    );
    assert!(messages.iter().any(|message| matches!(
      message,
      Message::Playback(PlaybackMessage::AudioTrackSelected(1))
    )));
    let cache = ui.into_cache();
    let mut ui = UserInterface::build(composition(false), size, cache, &mut renderer);
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
      ))],
      point,
    );
    assert_eq!(pause_toggles(&messages), 1);
  }

  #[tokio::test]
  async fn activation_click_into_picture_does_not_toggle_playback() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, window, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut state = State::boot(false);
    state.playback.view.now_playing = Some(test_now_playing());
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let picture = Point::new(550.0, 200.0);
    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      Size::new(1100.0, 700.0),
      Cache::new(),
      &mut renderer,
    );

    // Focus-before-press ordering (Wayland/X11): the activating click is
    // swallowed and republished through the pointer-reveal route.
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Unfocused),
        Event::Window(window::Event::Focused),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
      ],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 0);
    assert!(messages.iter().any(|message| matches!(
      message,
      Message::EmbeddedPlayer(embedded_player::Message::PointerMoved { .. })
    )));

    // Releasing the swallowed press must not toggle afterwards.
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
      ))],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 0);

    // Focus state survives a view rebuild while unfocused: losing it would
    // reset to the focused default and let this activation click toggle.
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[Event::Window(window::Event::Unfocused)],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 0);
    let cache = ui.into_cache();
    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      Size::new(1100.0, 700.0),
      cache,
      &mut renderer,
    );
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Focused),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 0);

    // A deliberate click on the focused picture toggles exactly once, and a
    // repeated loss/regain cycle suppresses exactly one press again.
    for expected in [1, 0, 1] {
      let events = if expected == 0 {
        vec![
          Event::Window(window::Event::Unfocused),
          Event::Window(window::Event::Focused),
          Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
          Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]
      } else {
        vec![
          Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
          Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]
      };
      let messages = dispatch_embedded(&mut ui, &mut renderer, &events, picture);
      assert_eq!(pause_toggles(&messages), expected);
    }
  }

  #[tokio::test]
  async fn activation_click_press_before_focus_does_not_rearm() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, window, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut state = State::boot(false);
    state.playback.view.now_playing = Some(test_now_playing());
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let picture = Point::new(550.0, 200.0);
    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      Size::new(1100.0, 700.0),
      Cache::new(),
      &mut renderer,
    );

    // Press-before-focus ordering (Windows): the press arrives while the
    // window is still unfocused and is swallowed.
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Unfocused),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
      ],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 0);

    // The following Focused must not arm suppression: the activation press
    // already happened, so the next deliberate click toggles once.
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Focused),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 1);
  }

  #[tokio::test]
  async fn deliberate_input_after_focus_restores_first_click() {
    use iced::advanced::renderer::Headless;
    use iced::{keyboard, mouse, window, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut state = State::boot(false);
    state.playback.view.now_playing = Some(test_now_playing());
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let picture = Point::new(550.0, 200.0);
    let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      Size::new(1100.0, 700.0),
      Cache::new(),
      &mut renderer,
    );

    // A synthetic move reporting the current position is focus bookkeeping,
    // not a gesture: the activation click is still suppressed.
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Unfocused),
        Event::Window(window::Event::Focused),
        Event::Mouse(mouse::Event::CursorMoved { position: picture }),
        press.clone(),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 0);

    // Focus bookkeeping that is not a deliberate gesture must not disarm.
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Unfocused),
        Event::Window(window::Event::Focused),
        Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::ALT)),
        press.clone(),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 0);

    // Real pointer movement between Focused and the click proves a new
    // gesture, so the click toggles.
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Unfocused),
        Event::Window(window::Event::Focused),
        Event::Mouse(mouse::Event::CursorMoved {
          position: Point::new(540.0, 200.0),
        }),
        press.clone(),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 1);

    // A key release (e.g. Alt released after Alt-Tab) is deliberate input and
    // restores normal first-click behavior.
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Unfocused),
        Event::Window(window::Event::Focused),
        Event::Keyboard(keyboard::Event::KeyReleased {
          key: keyboard::Key::Named(keyboard::key::Named::Alt),
          modified_key: keyboard::Key::Named(keyboard::key::Named::Alt),
          physical_key: keyboard::key::Physical::Code(keyboard::key::Code::AltLeft),
          location: keyboard::Location::Standard,
          modifiers: keyboard::Modifiers::NONE,
        }),
        press.clone(),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 1);
  }

  #[tokio::test]
  async fn activation_click_on_play_control_still_toggles() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, window, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut state = State::boot(false);
    state.playback.view.now_playing = Some(test_now_playing());
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      Size::new(1100.0, 700.0),
      Cache::new(),
      &mut renderer,
    );

    // Explicit controls retain their activation press and release, and consume
    // the activation guard so the following picture click works normally.
    let play_button = Point::new(550.0, 648.0);
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Unfocused),
        Event::Window(window::Event::Focused),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      play_button,
    );
    assert_eq!(pause_toggles(&messages), 1);
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
      ))],
      Point::new(550.0, 200.0),
    );
    assert_eq!(pause_toggles(&messages), 1);
  }

  #[tokio::test]
  async fn activation_click_on_cold_timeline_commits_seek_without_toggling() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, window, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut state = State::boot(false);
    state.playback.view.now_playing = Some(test_now_playing());
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      Size::new(1100.0, 700.0),
      Cache::new(),
      &mut renderer,
    );
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Unfocused),
        Event::Window(window::Event::Focused),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      Point::new(550.0, 596.0),
    );
    assert_eq!(pause_toggles(&messages), 0);
    let mut commits = messages.iter().filter_map(|message| match message {
      Message::EmbeddedPlayer(embedded_player::Message::Timeline {
        action: iced::widget::timeline::Action::Commit(position),
        ..
      }) => Some(*position),
      _ => None,
    });
    assert!(commits.next().is_some_and(|position| position > 120.0));
    assert!(
      commits.next().is_none(),
      "one activation click commits once"
    );
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
      ))],
      Point::new(550.0, 200.0),
    );
    assert_eq!(pause_toggles(&messages), 1);
  }

  #[tokio::test]
  async fn activation_click_dismisses_queue_menu_without_toggling() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, window, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut state = State::boot(false);
    state.playback.view.now_playing = Some(test_now_playing());
    state.playback.queue = QueueState::Ready(Vec::new());
    state.playback.queue_menu_open = true;
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let picture = Point::new(550.0, 200.0);
    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      Size::new(1100.0, 700.0),
      Cache::new(),
      &mut renderer,
    );

    // The activating click still reaches the popover overlay and dismisses
    // the menu, but must not toggle playback through the inert surface.
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[
        Event::Window(window::Event::Unfocused),
        Event::Window(window::Event::Focused),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
      ],
      picture,
    );
    assert!(messages.iter().any(|message| matches!(
      message,
      Message::Playback(PlaybackMessage::QueueMenuDismissed)
    )));
    assert_eq!(pause_toggles(&messages), 0);

    // Once the menu is closed, a deliberate picture click toggles again.
    let cache = ui.into_cache();
    state.playback.queue_menu_open = false;
    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      Size::new(1100.0, 700.0),
      cache,
      &mut renderer,
    );
    let messages = dispatch_embedded(
      &mut ui,
      &mut renderer,
      &[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
      ))],
      picture,
    );
    assert_eq!(pause_toggles(&messages), 1);
  }

  #[tokio::test]
  async fn picture_click_dismisses_queue_without_toggling_playback() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, Event, Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut state = State::boot(false);
    state.playback.view.now_playing = Some(test_now_playing());
    state.playback.queue = QueueState::Ready(Vec::new());
    state.playback.queue_menu_open = true;
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let mut cache = Cache::new();
    for menu_open in [true, false] {
      state.playback.queue_menu_open = menu_open;
      let mut ui = UserInterface::build(
        guard_activation(embedded(&state), &state),
        Size::new(1100.0, 700.0),
        cache,
        &mut renderer,
      );
      let mut bus = iced::advanced::shell::Bus::new();
      let _ = ui.update(
        &iced::window::Headless,
        &iced::advanced::shell::Waker::noop(),
        &[Event::Mouse(mouse::Event::ButtonPressed(
          mouse::Button::Left,
        ))],
        mouse::Cursor::Available(Point::new(550.0, 200.0)),
        &mut renderer,
        &mut bus,
      );
      let messages: Vec<_> = bus.drain().map(|(message, _)| message).collect();
      assert_eq!(
        messages.iter().any(|message| matches!(
          message,
          Message::Playback(PlaybackMessage::QueueMenuDismissed)
        )),
        menu_open,
      );
      assert_eq!(
        messages.iter().any(|message| matches!(
          message, Message::Playback(PlaybackMessage::Intent(intent))
            if matches!(**intent, PlaybackIntent::TogglePaused)
        )),
        !menu_open,
      );
      cache = ui.into_cache();
    }
  }

  #[tokio::test]
  async fn closing_an_icon_menu_preserves_keyboard_activation_of_its_trigger() {
    use iced::advanced::{renderer::Headless, widget};
    use iced_runtime::user_interface::{Cache, UserInterface};
    struct Focus;
    impl widget::Operation for Focus {
      fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
      }
      fn focusable(
        &mut self,
        _: Option<&widget::Id>,
        _: iced::Rectangle,
        state: &mut dyn widget::operation::Focusable,
      ) {
        state.focus();
      }
    }
    let mut state = State::boot(false);
    state.playback.view.tracks = TracksView::Ready {
      tracks: vec![TrackInfo {
        codec: None,
        subtitle_role: None,
        id: 1,
        track_type: "audio".to_owned(),
        title: Some("Audio".to_owned()),
        language: None,
        selected: true,
        provider_index: None,
      }],
      audio: Some(1),
      subtitle: None,
    };
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let bounds = iced::Size::new(400.0, 400.0);
    let mut ui = UserInterface::build(
      audio_popover(&state, true, false),
      bounds,
      Cache::new(),
      &mut renderer,
    );
    ui.operate(&renderer, &mut Focus);
    let mut cache = ui.into_cache();
    for open in [true, false] {
      state.playback.audio_menu_open = open;
      cache = UserInterface::build(
        audio_popover(&state, true, false),
        bounds,
        cache,
        &mut renderer,
      )
      .into_cache();
    }
    let mut ui = UserInterface::build(
      audio_popover(&state, true, false),
      bounds,
      cache,
      &mut renderer,
    );
    let enter = iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
      key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter),
      modified_key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter),
      physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Enter),
      location: iced::keyboard::Location::Standard,
      modifiers: iced::keyboard::Modifiers::NONE,
      text: None,
      repeat: false,
    });
    let mut bus = iced::advanced::shell::Bus::new();
    let _ = ui.update(
      &iced::window::Headless,
      &iced::advanced::shell::Waker::noop(),
      &[enter],
      iced::mouse::Cursor::Unavailable,
      &mut renderer,
      &mut bus,
    );
    assert!(bus.drain().any(|(message, _)| matches!(
      message,
      Message::Playback(PlaybackMessage::AudioMenuToggled)
    )));
  }

  #[tokio::test]
  async fn queue_trigger_includes_padding_but_excludes_caption_and_unused_width() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, Event, Point};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut state = State::boot(false);
    state.playback.queue = QueueState::Ready(Vec::new());
    let mut playing = test_now_playing();
    playing.item.title = "Pilot".to_owned();
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let mut ui = UserInterface::build(
      embedded_identity(&state, &playing, false),
      iced::Size::new(500.0, 56.0),
      Cache::new(),
      &mut renderer,
    );
    for (position, opens_queue) in [
      (Point::new(2.0, 2.0), true),
      (Point::new(6.0, 10.0), true),
      (Point::new(400.0, 10.0), false),
      (Point::new(6.0, 36.0), true),
      (Point::new(6.0, 48.0), false),
    ] {
      let mut bus = iced::advanced::shell::Bus::new();
      let _ = ui.update(
        &iced::window::Headless,
        &iced::advanced::shell::Waker::noop(),
        &[
          Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
          Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ],
        mouse::Cursor::Available(position),
        &mut renderer,
        &mut bus,
      );
      assert_eq!(
        bus
          .drain()
          .filter(|(message, _)| matches!(
            message,
            Message::Playback(PlaybackMessage::QueueMenuToggled)
          ))
          .count(),
        usize::from(opens_queue),
        "queue activation at {position:?}",
      );
    }
  }

  #[tokio::test]
  async fn volume_entry_captures_padding_without_muting_or_activating_neighbors() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, Event, Point};
    use iced_runtime::user_interface::{Cache, UserInterface};

    #[derive(Default)]
    struct Targets(Vec<iced::Rectangle>);
    impl iced::advanced::widget::Operation for Targets {
      fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        visit(self);
      }
      fn focusable(
        &mut self,
        _: Option<&iced::advanced::widget::Id>,
        bounds: iced::Rectangle,
        _: &mut dyn iced::advanced::widget::operation::Focusable,
      ) {
        self.0.push(bounds);
      }
    }

    let state = State::boot(false);
    let mut playing = test_now_playing();
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    for (volume, muted) in [
      (0.0, false),
      (33.0, false),
      (66.0, false),
      (67.0, false),
      (67.0, true),
    ] {
      playing.volume = volume;
      playing.muted = muted;
      let mut ui = UserInterface::build(
        embedded_bar(&state, &playing, 900.0),
        iced::Size::new(900.0, 136.0),
        Cache::new(),
        &mut renderer,
      );
      let mut targets = Targets::default();
      ui.operate(&renderer, &mut targets);
      let mut click = |point| {
        let mut bus = iced::advanced::shell::Bus::new();
        let _ = ui.update(
          &iced::window::Headless,
          &iced::advanced::shell::Waker::noop(),
          &[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
          ],
          mouse::Cursor::Available(point),
          &mut renderer,
          &mut bus,
        );
        bus
          .drain()
          .filter(|(message, _)| {
            matches!(
              message,
              Message::EmbeddedPlayer(embedded_player::Message::VolumeToggled)
            )
          })
          .count()
      };
      let target = targets
        .0
        .into_iter()
        .find(|bounds| click(bounds.center()) == 1)
        .expect("volume exposes an interactive target");
      assert!(target.width >= 40.0 && target.height >= 40.0);
      for (x, mutes) in [
        (target.x + 1.0, true),
        (target.x + target.width - 1.0, true),
        (target.x - 1.0, false),
        (target.x + target.width + 1.0, false),
      ] {
        assert_eq!(
          click(Point::new(x, target.center().y)),
          usize::from(mutes),
          "mute boundary at x={x}, target={target:?}"
        );
      }
    }
  }

  #[tokio::test]
  async fn embedded_controls_keep_transport_centered_and_reflow_only_when_tools_need_space() {
    use iced::advanced::{layout, renderer::Headless, widget::Tree};
    use iced::{Point, Size};

    let mut state = State::boot(false);
    let mut now_playing = test_now_playing();
    now_playing.item.title =
      "An unusually long episode title that must truncate, not move play ".repeat(8);
    now_playing.duration_seconds = Some(360_000.0);
    now_playing.position_seconds = 36_000.0;
    state.playback.view.now_playing = Some(now_playing.clone());
    let client = jellypilot_media_server::JellyfinClient::new();
    client
      .login()
      .adopt_validated_session(&jellypilot_media_server::SavedSession {
        provider: jellypilot_media_server::MediaServerProvider::Jellyfin,
        server_url: "https://media.example.com".to_owned(),
        user_id: "user-1".to_owned(),
        user_name: "User".to_owned(),
        access_token: "token".to_owned(),
        server_name: None,
        device_id: None,
      });
    let client = std::sync::Arc::new(client);
    let renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    for (language, has_skip_toggle) in [
      (jellypilot_core::locale::UiLanguage::English, false),
      (jellypilot_core::locale::UiLanguage::English, true),
      (jellypilot_core::locale::UiLanguage::SimplifiedChinese, true),
    ] {
      state.kernel.locale = Localizer::new(language);
      state.kernel.client = has_skip_toggle.then(|| client.clone());
      for window_width in [
        1920.0, 1600.0, 1440.0, 1280.0, 1172.0, 1024.0, 901.0, 900.0, 768.0, 600.0, 599.0, 548.0,
        547.0, 480.0, 400.0,
      ] {
        let card_width = window_width - 2.0 * embedded_inset(window_width);
        let mut content = embedded_bar(&state, &now_playing, card_width);
        let mut tree = Tree::new(&content);
        tree.diff(&mut content);
        let node = crate::app::test_support::layout_widget(
          &mut content,
          &mut tree,
          &renderer,
          &layout::Limits::new(Size::new(card_width, 0.0), Size::new(card_width, 900.0)),
        );
        let measured = node.absolute_bounds();
        assert!(
          measured
            .iter()
            .all(|bounds| bounds.x >= -0.5 && bounds.x + bounds.width <= card_width + 0.5),
          "controls and long timestamps must not overflow at {window_width}: {measured:?}"
        );
        let primary = measured
          .iter()
          .find(|bounds| bounds.size() == Size::new(44.0, 44.0))
          .expect("primary play control remains full size");
        if window_width >= 600.0 {
          assert!(
            (primary.center().x - Point::new(card_width / 2.0, 0.0).x).abs() < 0.5,
            "play must stay centered despite long metadata at {window_width}: {primary:?}"
          );
        }
        assert!(
          controls_reveal_height(window_width) >= node.size().height + embedded_inset(window_width),
          "pointer reveal region must contain the entire responsive controls"
        );
        assert_eq!(
          measured
            .iter()
            .any(|bounds| bounds.size() == Size::new(85.0, 48.0)),
          window_width > 900.0,
          "thumbnail visibility at {window_width}",
        );
      }
    }
  }

  #[tokio::test]
  async fn compact_track_tools_fit_the_control_only_window() {
    use iced::advanced::{layout, renderer::Headless, widget::Tree};
    use iced::Size;

    let state = State::boot(false);
    let now_playing = test_now_playing();
    let renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let mut tools = row![
      track_selection(&state),
      volume_controls(&state, &now_playing)
    ]
    .spacing(TOKENS.spacing.s3)
    .align_y(Alignment::Center);
    let mut tree = Tree::new(&tools);
    tree.diff(&mut tools);
    let node = crate::app::test_support::layout_widget(
      &mut tools,
      &mut tree,
      &renderer,
      &layout::Limits::new(Size::ZERO, Size::new(1000.0, 200.0)),
    );
    let available = jellypilot_core::window_geometry::CONTROL_ONLY_SIZE.0 - 2.0 * TOKENS.spacing.s3;
    assert!(
      node.size().width <= available,
      "compact track and volume controls exceed the fixed window: {} > {available}",
      node.size().width
    );
  }

  #[tokio::test]
  async fn compact_metadata_keeps_long_titles_on_one_line() {
    use iced::advanced::{layout, renderer::Headless, widget::Tree};
    use iced::Size;

    let state = State::boot(false);
    let renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    let mut now_playing = test_now_playing();
    let mut heights = Vec::new();
    for title in [
      "Episode".to_owned(),
      "A long episode title that must remain on one line ".repeat(12),
    ] {
      now_playing.item.title = title;
      let mut metadata = now_playing_metadata(&state, &now_playing, 22.0, 13.0).width(Fill);
      let mut tree = Tree::new(&metadata);
      tree.diff(&mut metadata);
      let node = crate::app::test_support::layout_widget(
        &mut metadata,
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(200.0, 500.0)),
      );
      heights.push(node.size().height);
    }
    assert!(
      (heights[0] - heights[1]).abs() < 0.01,
      "long metadata changed the two-line compact layout: {heights:?}"
    );
  }

  fn test_now_playing() -> NowPlayingView {
    NowPlayingView {
      item: NowPlayingItem {
        item_id: "episode-1".to_owned(),
        title: "Pilot Episode".to_owned(),
        item_type: "Episode".to_owned(),
        series_id: Some("series-1".to_owned()),
        runtime_seconds: Some(2_400.0),
        start_position_seconds: 0.0,
        play_method: "DirectPlay".to_owned(),
        original_language: None,
      },
      paused: false,
      position_seconds: 120.0,
      duration_seconds: Some(2_400.0),
      volume: 85.0,
      muted: false,
    }
  }

  #[tokio::test]
  async fn preview_overlay_keeps_its_vertical_anchor_across_pointer_motion_and_frames() {
    use iced::advanced::{layout, renderer, renderer::Headless, widget, Layout, Shell, Widget};
    use iced::{mouse, Event, Point, Rectangle, Size, Vector};
    use std::cell::Cell;

    // Record the actual overlay draw position, not the card's unpositioned layout.
    // The shared timeline overlay deliberately does not expose a widget operation.
    struct Probe<'a> {
      content: Element<'a, Message>,
      drawn: &'a Cell<Option<Rectangle>>,
    }
    impl widget::Meta for Probe<'_> {}
    impl Widget<Message, iced::Theme, iced::Renderer> for Probe<'_> {
      fn diff(&mut self, tree: &mut widget::Tree) {
        tree.diff_children(&mut [&mut self.content]);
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
        tree.children[0].translation = Vector::ZERO;
      }
      fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
      ) {
        self.drawn.set(Some(layout.bounds()));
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
    }
    let state = State::boot(false);
    let mut renderer = iced::Renderer::new(renderer::Settings::default(), Some("tiny-skia"))
      .await
      .expect("software renderer");
    for window in [
      Size::new(1440.0, 900.0),
      Size::new(480.0, 760.0),
      Size::new(1920.0, 1080.0),
    ] {
      let viewport = Rectangle::with_size(window);
      let drawn = Cell::new(None);
      let mut tree = None;
      let mut frames = Vec::new();
      for (width, height) in [(480, 270), (480, 180), (270, 480), (640, 480)] {
        let image = iced::widget::image::Handle::from_rgba(
          width,
          height,
          vec![255; (width * height * 4) as usize],
        );
        let preview = embedded_seek_preview(
          Some(embedded_player::ImagePreview {
            image: &image,
            crop: None,
          }),
          "34:20".into(),
          window.width - 100.0,
        );
        let mut rail = embedded_seek_rail(
          &state,
          120.0,
          2400.0,
          Probe {
            content: preview,
            drawn: &drawn,
          }
          .boxed(),
        );
        let tree = tree.get_or_insert_with(|| widget::Tree::new(&rail));
        tree.diff(&mut rail);
        rail.layout(
          tree,
          &renderer,
          &layout::Limits::new(Size::ZERO, Size::new(window.width - 100.0, 40.0)),
        );
        let layout = Layout::new(tree.size).move_to(Point::new(50.0, window.height - 160.0));
        let mut positions = Vec::new();
        for anchor in [0.0, 0.5, 1.0] {
          for dy in [1.0, 20.0, 39.0] {
            let cursor = Point::new(
              layout.bounds().x + 0.5 + (tree.size.width - 1.0) * anchor,
              layout.bounds().y + dy,
            );
            let mut bus = iced::advanced::shell::Bus::new();
            rail.update(
              tree,
              &Event::Mouse(mouse::Event::CursorMoved { position: cursor }),
              layout,
              mouse::Cursor::Available(cursor),
              &renderer,
              &mut Shell::new(
                &iced::window::Headless,
                iced::advanced::shell::Waker::noop(),
                &mut bus,
              ),
              &viewport,
            );
            assert!(
              bus.drain().all(|(message, _)| matches!(
                message,
                Message::EmbeddedPlayer(embedded_player::Message::Timeline {
                  action: iced::widget::timeline::Action::Hover(_),
                  ..
                })
              )),
              "hover must not seek"
            );
            drawn.set(None);
            for mut overlay in
              rail.overlay(tree, layout, &renderer, &viewport, Vector::ZERO, window)
            {
              overlay.as_overlay_mut().draw(
                &mut renderer,
                &cinema::theme(),
                &renderer::Style {
                  text_color: iced::Color::WHITE,
                },
                mouse::Cursor::Unavailable,
              );
            }
            let bounds = drawn.get().expect("a real preview overlay is drawn");
            assert!(bounds.x >= 0.0 && bounds.x + bounds.width <= window.width);
            positions.push(bounds);
          }
        }
        frames.push(positions);
      }
      let first = frames[0][0];
      assert!(
        frames
          .iter()
          .flatten()
          .all(|bounds| bounds.y == first.y && bounds.height == first.height),
        "pointer Y and newly decoded aspect ratios must not move the card vertically: {frames:?}"
      );
      assert_eq!(first.size(), Size::new(256.0, 179.0));
      assert!(
        (first.y + first.height - (window.height - 140.0 - 22.0)).abs() < 0.01,
        "the card bottom is 22px above the visual rail center"
      );
      assert!(frames[0][0].x < frames[0][3].x && frames[0][3].x < frames[0][6].x);
    }
  }

  #[tokio::test]
  async fn embedded_timeline_previews_without_seeking_until_release_and_blocks_busy_input() {
    use iced::advanced::renderer::Headless;
    use iced::{mouse, Event, Point};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut state = State::boot(false);
    let now_playing = test_now_playing();
    state.playback.view.now_playing = Some(test_now_playing());
    let mut renderer = iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("tiny-skia"),
    )
    .await
    .expect("software renderer");
    for busy in [false, true] {
      state.playback.view.busy = busy;
      let _ = crate::app::playback::adjust(&mut state.playback, AdjustmentInput::Replace);
      let mut ui = UserInterface::build(
        embedded_timeline(&state, &now_playing),
        iced::Size::new(600.0, 40.0),
        Cache::new(),
        &mut renderer,
      );
      let mut bus = iced::advanced::shell::Bus::new();
      let hover = Point::new(300.0, 32.0);
      let _ = ui.update(
        &iced::window::Headless,
        &iced::advanced::shell::Waker::noop(),
        &[Event::Mouse(mouse::Event::CursorMoved { position: hover })],
        mouse::Cursor::Available(hover),
        &mut renderer,
        &mut bus,
      );
      let hover_messages: Vec<_> = bus.drain().map(|(message, _)| message).collect();
      assert!(
        !hover_messages
          .iter()
          .any(|message| matches!(message, Message::Playback(_))),
        "hovering must not alter playback"
      );
      assert_eq!(
        hover_messages.iter().any(|message| matches!(
          message,
          Message::EmbeddedPlayer(embedded_player::Message::Timeline {
            action: iced::widget::timeline::Action::Hover(Some(_)),
            ..
          })
        )),
        !busy
      );

      for (event, cursor) in [
        (mouse::Event::ButtonPressed(mouse::Button::Left), hover),
        (
          mouse::Event::CursorMoved {
            position: Point::new(450.0, 32.0),
          },
          Point::new(450.0, 32.0),
        ),
      ] {
        let _ = ui.update(
          &iced::window::Headless,
          &iced::advanced::shell::Waker::noop(),
          &[Event::Mouse(event)],
          mouse::Cursor::Available(cursor),
          &mut renderer,
          &mut bus,
        );
      }
      let drag_messages: Vec<_> = bus.drain().map(|(message, _)| message).collect();
      assert!(
        !drag_messages.iter().any(|message| matches!(
          message,
          Message::EmbeddedPlayer(embedded_player::Message::Timeline {
            action: iced::widget::timeline::Action::Commit(_),
            ..
          })
        )),
        "dragging is a preview, not an immediate seek"
      );
      assert_eq!(
        drag_messages.iter().any(|message| matches!(
          message, Message::EmbeddedPlayer(embedded_player::Message::Timeline { action: iced::widget::timeline::Action::Preview(value), .. }) if *value > 120.0
        )),
        !busy
      );

      // A remote command can make playback busy while the pointer is still held.
      // The existing drag must retain its widget state and deliver its release.
      let cache = ui.into_cache();
      if !busy {
        let _ = crate::app::playback::adjust(
          &mut state.playback,
          AdjustmentInput::DragStarted(Control::Seek),
        );
        for message in &drag_messages {
          if let Message::EmbeddedPlayer(embedded_player::Message::Timeline {
            action: iced::widget::timeline::Action::Preview(position),
            ..
          }) = message
          {
            let _ = crate::app::playback::adjust(
              &mut state.playback,
              AdjustmentInput::Preview(Control::Seek, *position),
            );
          }
        }
      }
      state.playback.view.busy = true;
      let mut ui = UserInterface::build(
        embedded_timeline(&state, &now_playing),
        iced::Size::new(600.0, 40.0),
        cache,
        &mut renderer,
      );

      let _ = ui.update(
        &iced::window::Headless,
        &iced::advanced::shell::Waker::noop(),
        &[Event::Mouse(mouse::Event::ButtonReleased(
          mouse::Button::Left,
        ))],
        mouse::Cursor::Available(Point::new(450.0, 32.0)),
        &mut renderer,
        &mut bus,
      );
      assert_eq!(
        bus
          .drain()
          .filter(|(message, _)| matches!(
            message,
            Message::EmbeddedPlayer(embedded_player::Message::Timeline {
              action: iced::widget::timeline::Action::Commit(_),
              ..
            })
          ))
          .count(),
        usize::from(!busy)
      );
    }
  }

  #[test]
  fn bar_returns_none_when_no_active_playback() {
    let state = State::boot(false);
    assert!(bar(&state).is_none());
  }

  #[test]
  fn bar_keeps_playing_across_position_settlement() {
    let mut state = State::boot(false);
    let now = Instant::now();
    state.playback.session.handle(
      PlaybackInput::Event(Box::new(PlaybackEvent::EngineAvailability(true))),
      now,
    );
    let start_effects = state.playback.session.handle(
      PlaybackInput::Intent(Box::new(PlaybackIntent::Start {
        item: Playable::Library(VideoLibraryItem {
          community_rating: None,
          episode_count: None,
          last_played_date: None,
          premiere_date: None,
          logo_image_id: None,
          id: "episode-1".to_owned(),
          name: "Pilot Episode".to_owned(),
          item_type: "Episode".to_owned(),
          production_year: None,
          runtime_seconds: Some(2_400.0),
          played: false,
          favorite: false,
          artwork_image_id: None,
          backdrop_image_id: None,
          series_poster_image_id: Some("test-artwork-image".to_owned()),
          episode_thumb_image_id: None,
          series_thumb_image_id: None,
          series_backdrop_image_id: None,
          season_number: Some(1),
          episode_number: Some(1),
          series_id: Some("series-1".to_owned()),
          series_name: Some("Series".to_owned()),
          resume_position_seconds: None,
          played_percentage: None,
          overview: None,
          index_number_end: None,
          season_poster_image_id: None,
          end_year: None,
          series_continuing: false,
          unplayed_item_count: None,
        }),
        position: PlaybackStartPosition::Beginning,
        intro: IntroAvailability {
          mode: IntroSkipMode::Off,
          skipper_available: false,
        },
        selection: Box::default(),
      })),
      now,
    );
    let [PlaybackEffect::Controller(start_id, _)] = start_effects.effects.as_slice() else {
      panic!("expected start controller effect");
    };
    state.playback.session.handle(
      PlaybackInput::Event(Box::new(PlaybackEvent::ControllerSettled {
        id: *start_id,
        settlement: ControllerSettlement::Started(Ok(PlaybackStartOutcome {
          playback: PlaybackOutcome {
            snapshot: PlaybackSnapshot {
              tools: Default::default(),
              now_playing: Some(NowPlayingItem {
                item_id: "episode-1".to_owned(),
                title: "Pilot Episode".to_owned(),
                item_type: "Episode".to_owned(),
                series_id: Some("series-1".to_owned()),
                runtime_seconds: Some(2_400.0),
                start_position_seconds: 0.0,
                play_method: "DirectPlay".to_owned(),
                original_language: None,
              }),
              transport: PlayerState {
                connected: true,
                paused: false,
                muted: false,
                time_pos: 120.0,
                duration: 2_400.0,
                volume: 85.0,
              },
            },
            warnings: Vec::new(),
          },
          tracks: Err(PlaybackError::TrackUnavailable),
        })),
      })),
      now,
    );
    state.playback.view = state.playback.session.view();

    assert!(bar(&state).is_some());

    // Issue tick intent to trigger refresh
    let tick_effects = state
      .playback
      .session
      .handle(PlaybackInput::Intent(Box::new(PlaybackIntent::Tick)), now);
    let [PlaybackEffect::Controller(refresh_id, _)] = tick_effects.effects.as_slice() else {
      panic!("expected refresh controller effect");
    };

    // Drive a real refreshed controller settlement through the update harness
    drop(crate::app::update::update(
      &mut state,
      Message::Playback(PlaybackMessage::Event(Box::new(
        PlaybackEvent::ControllerSettled {
          id: *refresh_id,
          settlement: ControllerSettlement::Refreshed {
            outcome: PlaybackRefreshOutcome {
              snapshot: PlaybackSnapshot {
                tools: Default::default(),
                now_playing: Some(NowPlayingItem {
                  item_id: "episode-1".to_owned(),
                  title: "Pilot Episode".to_owned(),
                  item_type: "Episode".to_owned(),
                  series_id: Some("series-1".to_owned()),
                  runtime_seconds: Some(2_400.0),
                  start_position_seconds: 0.0,
                  play_method: "DirectPlay".to_owned(),
                  original_language: None,
                }),
                transport: PlayerState {
                  connected: true,
                  paused: false,
                  muted: false,
                  time_pos: 121.0,
                  duration: 2_400.0,
                  volume: 85.0,
                },
              },
              state: PlaybackRefreshState::Active,
              warnings: Vec::new(),
            },
            client_messages: Vec::new(),
          },
        },
      ))),
    ));

    // Verify position advanced via real settlement
    assert_eq!(
      state
        .playback
        .view
        .now_playing
        .as_ref()
        .map(|np| np.position_seconds),
      Some(121.0)
    );

    assert!(bar(&state).is_some());
  }

  #[test]
  fn track_choices_includes_off_for_subtitles_and_excludes_for_audio() {
    let tracks = vec![
      TrackInfo {
        codec: None,
        subtitle_role: None,
        id: 1,
        track_type: "audio".to_owned(),
        title: Some("English Stereo".to_owned()),
        language: Some("eng".to_owned()),
        selected: true,
        provider_index: None,
      },
      TrackInfo {
        codec: None,
        subtitle_role: None,
        id: 2,
        track_type: "audio".to_owned(),
        title: Some("Spanish".to_owned()),
        language: Some("spa".to_owned()),
        selected: false,
        provider_index: None,
      },
      TrackInfo {
        codec: None,
        subtitle_role: None,
        id: 3,
        track_type: "sub".to_owned(),
        title: Some("English SDH".to_owned()),
        language: Some("eng".to_owned()),
        selected: false,
        provider_index: None,
      },
    ];
    let audio_choices = track_choices(Localizer::default(), &tracks, "audio", false);
    assert_eq!(audio_choices.len(), 2);
    assert_eq!(audio_choices[0].id, Some(1));
    assert_eq!(audio_choices[0].label, "English Stereo · eng");
    assert_eq!(audio_choices[1].id, Some(2));
    assert_eq!(audio_choices[1].label, "Spanish · spa");

    let sub_choices = track_choices(Localizer::default(), &tracks, "sub", true);
    assert_eq!(sub_choices.len(), 2);
    assert_eq!(sub_choices[0].id, None);
    assert_eq!(sub_choices[1].id, Some(3));
    assert_eq!(sub_choices[1].label, "English SDH · eng");
  }

  #[test]
  fn intro_prompt_rendered_on_bar_when_active() {
    let mut state = State::boot(false);
    state.playback.view.now_playing = Some(test_now_playing());
    assert!(intro_prompt(&state).is_none());

    state.playback.view.intro_prompt = Some(IntroPromptView {
      kind: IntroSkipKind::Introduction,
    });
    assert!(intro_prompt(&state).is_some());

    state.playback.view.intro_prompt = Some(IntroPromptView {
      kind: IntroSkipKind::Credits,
    });
    assert!(intro_prompt(&state).is_some());
  }

  #[test]
  fn locale_changes_track_fallbacks_without_changing_media_data_or_selection() {
    use jellypilot_core::locale::UiLanguage;
    let tracks = vec![
      TrackInfo {
        codec: None,
        subtitle_role: None,
        id: 7,
        track_type: "sub".to_owned(),
        title: Some("字幕 · English SDH".to_owned()),
        language: Some("eng".to_owned()),
        selected: true,
        provider_index: Some(4),
      },
      TrackInfo {
        codec: None,
        subtitle_role: None,
        id: 8,
        track_type: "sub".to_owned(),
        title: None,
        language: None,
        selected: false,
        provider_index: Some(5),
      },
    ];
    let english = track_choices(Localizer::new(UiLanguage::English), &tracks, "sub", true);
    let chinese = track_choices(
      Localizer::new(UiLanguage::SimplifiedChinese),
      &tracks,
      "sub",
      true,
    );
    assert_eq!(
      english.iter().map(|choice| choice.id).collect::<Vec<_>>(),
      chinese.iter().map(|choice| choice.id).collect::<Vec<_>>()
    );
    assert_eq!(english[1].label, chinese[1].label);
    assert_ne!(english[0].label, chinese[0].label);
    assert_ne!(english[2].label, chinese[2].label);
  }
}
