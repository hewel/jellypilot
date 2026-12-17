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

pub(crate) fn is_starting_playback(state: &State) -> bool {
  state.playback.view.busy
    && (state.playback.view.lifecycle.replacing
      || (state.playback.view.lifecycle.playback_active
        && state.playback.view.now_playing.is_none()))
}

struct LoadingLightSweep<'a> {
  base: Element<'a, Message>,
  lit: Element<'a, Message>,
}

struct SweepState {
  started: std::time::Instant,
  progress: f32,
}

impl Default for SweepState {
  fn default() -> Self {
    Self {
      started: std::time::Instant::now(),
      progress: 0.0,
    }
  }
}

impl iced::advanced::widget::Meta for LoadingLightSweep<'_> {}

impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> for LoadingLightSweep<'_> {
  fn tag(&self) -> iced::advanced::widget::tree::Tag {
    iced::advanced::widget::tree::Tag::of::<SweepState>()
  }

  fn state(&self) -> iced::advanced::widget::tree::State {
    iced::advanced::widget::tree::State::new(SweepState::default())
  }

  fn diff(&mut self, tree: &mut iced::advanced::widget::Tree) {
    tree.diff_children(&mut [&mut self.base, &mut self.lit]);
  }

  fn size(&self) -> iced::Size<Length> {
    iced::Size::new(Length::Shrink, Length::Shrink)
  }

  fn layout(
    &mut self,
    tree: &mut iced::advanced::widget::Tree,
    renderer: &iced::Renderer,
    limits: &iced::advanced::layout::Limits,
  ) {
    self.base.layout(&mut tree.children[0], renderer, limits);
    self.lit.layout(&mut tree.children[1], renderer, limits);
    let size = tree.children[0].size;
    tree.children[0].translation = iced::Vector::ZERO;
    tree.children[1].translation = iced::Vector::ZERO;
    tree.size = size;
  }

  fn update(
    &mut self,
    tree: &mut iced::advanced::widget::Tree,
    event: &iced::Event,
    _layout: iced::advanced::Layout,
    _cursor: iced::mouse::Cursor,
    _renderer: &iced::Renderer,
    shell: &mut iced::advanced::Shell<'_, Message>,
    _viewport: &iced::Rectangle,
  ) {
    let state = tree.state.downcast_mut::<SweepState>();
    if !jellypilot_ui::widgets::motion::enabled() {
      state.progress = 1.0;
      return;
    }
    if let iced::Event::Window(iced::window::Event::RedrawRequested(now)) = event {
      // Smooth 1.8s left-to-right illuminated loading sweep cycle.
      let cycle = (now.saturating_duration_since(state.started).as_secs_f32() % 1.8) / 1.8;
      state.progress = TOKENS.easings.in_out.sample(cycle);
      shell.request_redraw();
    } else {
      shell.request_redraw();
    }
  }

  fn draw(
    &self,
    tree: &iced::advanced::widget::Tree,
    renderer: &mut iced::Renderer,
    theme: &iced::Theme,
    style: &iced::advanced::renderer::Style,
    layout: iced::advanced::Layout,
    cursor: iced::mouse::Cursor,
    viewport: &iced::Rectangle,
  ) {
    use iced::advanced::Renderer as _;
    let state = tree.state.downcast_ref::<SweepState>();
    let bounds = layout.bounds();
    let mut children = layout.iter(&tree.children);
    let Some((base_layout, base_tree)) = children.next() else {
      return;
    };
    let Some((lit_layout, lit_tree)) = children.next() else {
      return;
    };
    self.base.draw(
      base_tree,
      renderer,
      theme,
      style,
      base_layout,
      cursor,
      viewport,
    );
    let lit_w = (bounds.width * state.progress).max(0.0);
    if lit_w > 1.0 {
      let clip = iced::Rectangle {
        x: bounds.x,
        y: bounds.y,
        width: lit_w,
        height: bounds.height,
      };
      if let Some(clip) = clip.intersection(viewport) {
        renderer.with_layer(clip, |renderer| {
          self.lit.draw(
            lit_tree,
            renderer,
            theme,
            style,
            lit_layout,
            cursor,
            &clip,
          );
        });
      }
    }
    // Sleek left-to-right illuminated progress bar directly beneath the title.
    let bar_y = bounds.y + bounds.height + 12.0;
    let track = iced::Rectangle {
      x: bounds.x,
      y: bar_y,
      width: bounds.width,
      height: 3.0,
    };
    renderer.fill_quad(
      iced::advanced::renderer::Quad {
        bounds: track,
        border: iced::Border {
          radius: TOKENS.radii.full.into(),
          ..iced::Border::default()
        },
        ..iced::advanced::renderer::Quad::default()
      },
      iced::Color::WHITE.scale_alpha(0.16),
    );
    if lit_w > 1.0 {
      renderer.fill_quad(
        iced::advanced::renderer::Quad {
          bounds: iced::Rectangle {
            width: lit_w,
            ..track
          },
          border: iced::Border {
            radius: TOKENS.radii.full.into(),
            ..iced::Border::default()
          },
          shadow: iced::Shadow {
            color: iced::Color::WHITE.scale_alpha(0.65),
            offset: iced::Vector::ZERO,
            blur_radius: 12.0,
          },
          ..iced::advanced::renderer::Quad::default()
        },
        iced::Color::WHITE,
      );
    }
  }
}

fn active_playable(state: &State) -> Option<&Playable> {
  state
    .playback
    .pending_playable
    .as_ref()
    .or(state.playback.playable.as_ref())
}

pub(crate) fn starting_logo(state: &State) -> Option<(iced::widget::image::Handle, (f32, f32))> {
  let fit = |dims: Option<(u32, u32)>| -> (f32, f32) {
    const MAX_W: f32 = 420.0;
    const MAX_H: f32 = 170.0;
    let Some((w, h)) = dims.filter(|&(w, h)| w > 0 && h > 0) else {
      return (MAX_W, 110.0);
    };
    let (w, h) = (w as f32, h as f32);
    let scale = (MAX_W / w).min(MAX_H / h).min(1.0);
    ((w * scale).max(80.0), (h * scale).max(40.0))
  };

  // Prefer the player's own persistent logo cache first — Home and Detail
  // artwork collections are cleared when navigating into NowPlaying.
  if let Some(cell) = state
    .playback
    .artwork
    .get(crate::app::playback::PLAYER_LOGO_KEY)
  {
    if let Some(handle) = cell.handle() {
      return Some((handle.clone(), fit(cell.dims())));
    }
  }

  let full = state.full.as_ref()?;

  let playable = active_playable(state);
  let candidate_ids: [Option<&str>; 2] = match playable {
    Some(Playable::Library(item)) => [Some(item.id.as_str()), item.series_id.as_deref()],
    Some(Playable::Detail(item)) => [Some(item.id.as_str()), item.series_id.as_deref()],
    Some(Playable::Media(item)) => [Some(item.id.as_str()), item.series_id.as_deref()],
    None => [None, None],
  };

  // Match the clicked/playing item's logo in Home hero artwork first.
  for id in candidate_ids.into_iter().flatten() {
    let key = crate::app::home::ArtworkPlacement::Hero.key(id);
    if let Some(cell) = full.home.artwork.get(&key) {
      if let Some(handle) = cell.handle() {
        return Some((handle.clone(), fit(cell.dims())));
      }
    }
  }

  // Only use Detail's logo if the Detail page actually matches this item or its series.
  let detail_matches = match (&full.detail.data.content, candidate_ids) {
    (jellypilot_core::LoadState::Ready(content), [Some(id), series_id]) => {
      let detail_id = match content {
        jellypilot_core::detail::DetailContent::Item(item) => item.id.as_str(),
        jellypilot_core::detail::DetailContent::Show(show) => show.id.as_str(),
      };
      detail_id == id || series_id == Some(detail_id)
    }
    (_, [None, None]) => matches!(
      state.shell.destination,
      crate::app::state::Destination::Detail(_)
    ),
    _ => false,
  };
  if detail_matches {
    if let Some(cell) = full.detail.artwork.get(crate::app::detail::DETAIL_LOGO_KEY) {
      if let Some(handle) = cell.handle() {
        return Some((handle.clone(), fit(cell.dims())));
      }
    }
  }

  None
}

/// Detects raw scene/release filenames (e.g. `Show.S01E01.2160p.WEB-DL...`)
/// and extracts a clean human title instead of displaying raw file metadata.
fn clean_media_name(raw: &str) -> String {
  let trimmed = raw.trim();
  // Strip common video extensions first.
  let no_ext = trimmed
    .strip_suffix(".mkv")
    .or_else(|| trimmed.strip_suffix(".mp4"))
    .or_else(|| trimmed.strip_suffix(".avi"))
    .or_else(|| trimmed.strip_suffix(".m4v"))
    .unwrap_or(trimmed);

  // Only treat as a scene filename if it contains multiple dots with no spaces
  // or common release tags.
  let dot_count = no_ext.bytes().filter(|&b| b == b'.').count();
  let looks_like_filename = (dot_count >= 2 && !no_ext.contains(' '))
    || no_ext.contains("2160p")
    || no_ext.contains("1080p")
    || no_ext.contains("720p")
    || no_ext.contains("WEB-DL")
    || no_ext.contains("WEBRip")
    || no_ext.contains("BluRay")
    || no_ext.contains("HDR10");
  if !looks_like_filename {
    return trimmed.to_owned();
  }

  let normalized = no_ext.replace(['.', '_'], " ");
  let mut kept = Vec::new();
  for token in normalized.split_whitespace() {
    let upper = token.to_ascii_uppercase();
    let is_tag = matches!(
      upper.as_str(),
      "2160P"
        | "1080P"
        | "720P"
        | "480P"
        | "4K"
        | "UHD"
        | "WEB-DL"
        | "WEBDL"
        | "WEBRIP"
        | "BLURAY"
        | "BDRIP"
        | "BRRIP"
        | "DVDRIP"
        | "HDTV"
        | "HDR"
        | "HDR10"
        | "HDR10+"
        | "DV"
        | "DOVI"
        | "HEVC"
        | "X265"
        | "H265"
        | "X264"
        | "H264"
        | "AV1"
        | "DSNP"
        | "NF"
        | "AMZN"
        | "ATVP"
        | "HMAX"
        | "DDP5"
        | "ATMOS"
        | "AAC"
        | "EAC3"
        | "REMUX"
    ) || token.starts_with('[')
      || (upper.starts_with('S')
        && upper.len() >= 5
        && upper[1..].contains('E')
        && upper[1..].bytes().all(|b| b.is_ascii_digit() || b == b'E'));
    if is_tag {
      break;
    }
    kept.push(token);
  }
  kept.join(" ").trim().to_owned()
}

/// Clean media title resolution: for episodes, the primary identity is the
/// series name (`parentBaseModel.name`), with `S01E01 · Episode Name` as the
/// subtitle; for movies, the clean movie name.
pub(crate) fn starting_title(state: &State) -> (String, Option<String>) {
  let resolve_episode =
    |name: &str, series: Option<&str>, season: Option<i32>, episode: Option<i32>| {
      let clean_ep = clean_media_name(name);
      if let Some(series_name) = series.filter(|s| !s.trim().is_empty()) {
        let ep_code = season.zip(episode).map(|(s, e)| format!("S{s:02}E{e:02}"));
        let ep_title = if clean_ep.is_empty() || clean_ep.eq_ignore_ascii_case(series_name.trim()) {
          None
        } else {
          Some(clean_ep)
        };
        let subtitle = match (ep_code, ep_title) {
          (Some(code), Some(title)) => Some(format!("{code} · {title}")),
          (Some(code), None) => Some(code),
          (None, Some(title)) => Some(title),
          (None, None) => None,
        };
        (series_name.trim().to_owned(), subtitle)
      } else {
        let primary = if clean_ep.is_empty() {
          name.trim().to_owned()
        } else {
          clean_ep
        };
        (primary, None)
      }
    };

  match active_playable(state) {
    Some(Playable::Library(item)) => resolve_episode(
      &item.name,
      item.series_name.as_deref(),
      item.season_number,
      item.episode_number,
    ),
    Some(Playable::Detail(item)) => resolve_episode(
      &item.name,
      item.series_name.as_deref(),
      item.season_number,
      item.episode_number,
    ),
    Some(Playable::Media(item)) => resolve_episode(
      &item.name,
      item.series_name.as_deref(),
      item.parent_index_number,
      item.index_number,
    ),
    None => state
      .playback
      .view
      .now_playing
      .as_ref()
      .map(|np| {
        let cleaned = clean_media_name(&np.item.title);
        (
          if cleaned.is_empty() {
            np.item.title.clone()
          } else {
            cleaned
          },
          None,
        )
      })
      .unwrap_or_else(|| (state.t("common-loading"), None)),
  }
}

pub(crate) fn starting_indicator(state: &State) -> Option<Element<'_, Message>> {
  if !is_starting_playback(state) {
    return None;
  }
  let (title, subtitle) = starting_title(state);
  let (base_el, lit_el): (Element<'_, Message>, Element<'_, Message>) =
    if let Some((logo, (w, h))) = starting_logo(state) {
      let base = iced::widget::Image::new(logo.clone())
        .content_fit(ContentFit::Contain)
        .width(w)
        .height(h)
        .opacity(0.24_f32)
        .boxed();
      let lit = iced::widget::Image::new(logo)
        .content_fit(ContentFit::Contain)
        .width(w)
        .height(h)
        .opacity(1.0_f32)
        .boxed();
      (base, lit)
    } else {
      let base = text(title.clone())
        .font(jellypilot_ui::fonts::DISPLAY_FONT)
        .size(42)
        .color(DARK_PALETTE.text.heading.scale_alpha(0.28))
        .wrapping(iced::widget::text::Wrapping::None)
        .boxed();
      let lit = text(title.clone())
        .font(jellypilot_ui::fonts::DISPLAY_FONT)
        .size(42)
        .color(DARK_PALETTE.text.heading)
        .wrapping(iced::widget::text::Wrapping::None)
        .boxed();
      (base, lit)
    };
  let sweep = iced::advanced::Widget::_boxed(LoadingLightSweep {
    base: base_el,
    lit: lit_el,
  });
  let mut content = Column::<Element<'_, Message>>::new()
    .spacing(TOKENS.spacing.s4)
    .align_x(Alignment::Center)
    .push(sweep);
  if let Some(sub) = subtitle {
    content = content.push(
      text(sub)
        .font(HEADING_FONT)
        .size(TOKENS.font_sizes.s16)
        .color(DARK_PALETTE.text.secondary)
        .boxed(),
    );
  } else if starting_logo(state).is_some() {
    content = content.push(
      text(title)
        .font(HEADING_FONT)
        .size(TOKENS.font_sizes.s16)
        .color(DARK_PALETTE.text.secondary)
        .boxed(),
    );
  }
  content = content.push(
    text(state.t("common-loading"))
      .size(TOKENS.font_sizes.s13)
      .color(DARK_PALETTE.text.metadata)
      .boxed(),
  );
  Some(
    container(content)
      .width(Fill)
      .height(Fill)
      .center_x(Fill)
      .center_y(Fill)
      .style(|_| container::Style {
        background: Some(iced::Background::Color(iced::Color::BLACK.scale_alpha(0.76))),
        ..container::Style::default()
      })
      .boxed(),
  )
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
    let overlay_identity_visible = visible || minimal;
    let top_left: Element<'_, Message> =
      if state.playback.view.now_playing.is_some() || active_playable(state).is_some() {
        let (title, subtitle) = starting_title(state);
      let brand: Element<'_, Message> = if let Some((logo, (w, h))) = starting_logo(state) {
        let scale = (280.0 / w).min(84.0 / h).min(1.0);
        iced::widget::Image::new(logo)
          .content_fit(ContentFit::Contain)
          .width((w * scale).max(64.0))
          .height((h * scale).max(28.0))
          .boxed()
      } else {
        text(title)
          .font(jellypilot_ui::fonts::DISPLAY_FONT)
          .size(26)
          .color(DARK_PALETTE.text.heading)
          .wrapping(iced::widget::text::Wrapping::None)
          .boxed()
      };
      let mut header = Column::<Element<'_, Message>>::new()
        .spacing(TOKENS.spacing.s1)
        .align_x(Alignment::Start)
        .push(brand);
      if let Some(sub) = subtitle {
        header = header.push(
          text(sub)
            .font(HEADING_FONT)
            .size(13)
            .color(DARK_PALETTE.text.secondary)
            .boxed(),
        );
      }
      // Top-left header: Back button beside Logo/Series title + episode subtitle.
      row![
        observe_chrome_focus(back, embedded_player::FocusRegion::Back),
        header,
      ]
      .spacing(TOKENS.spacing.s4)
      .align_y(Alignment::Center)
      .boxed()
    } else {
      observe_chrome_focus(back, embedded_player::FocusRegion::Back)
    };
    layers = layers.push(
      (reveal_player_chrome(
        container(top_left)
          .padding([TOKENS.spacing.s6, embedded_inset(bounds.width)])
          .width(Fill),
        back_visible || overlay_identity_visible,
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
                embedded_player::buffered_ranges(state),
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
    if let Some(loading) = starting_indicator(state) {
      layers = layers.push(loading);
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
  // Keep the panel in its own tree slot: otherwise it inherits the removed
  // prompt's right-aligned child translation through `opaque`.
  let prompt = embedded_intro_prompt(state);
  let gap = if prompt.is_some() {
    TOKENS.spacing.s4
  } else {
    0.0
  };
  column![
    container(prompt.unwrap_or_else(|| space::horizontal().boxed()))
      .width(Fill)
      .align_x(Alignment::End),
    panel,
  ]
  .spacing(gap)
  .boxed()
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
  let (resolved_title, resolved_subtitle) = starting_title(state);
  let caption = resolved_subtitle.unwrap_or_else(|| embedded_caption(state, now_playing));
  let has_queue = !matches!(state.playback.queue, QueueState::Unavailable);
  let episodes_open = state.playback.queue_menu_open;
  let title = control_button_content(
    move |_| {
      let mut content = row![ellipsis_text(resolved_title.clone())
        .font(iced::Font {
          weight: iced::font::Weight::Semibold,
          ..HEADING_FONT
        })
        .size(14)
        .line_height(iced::Pixels(20.0))
        .color(palette.text.heading),];
      if has_queue {
        content = content
          .push(
            icon_with_color(
              Icon::Playlist,
              IconSize::Xs,
              palette.text.secondary,
            )
            .boxed(),
          )
          .push(
            icon_with_color(
              if episodes_open {
                Icon::ChevronDown
              } else {
                Icon::ChevronUp
              },
              IconSize::Xs,
              palette.text.secondary,
            )
            .boxed(),
          );
      }
      content
        .spacing(TOKENS.spacing.s1_5)
        .align_y(Alignment::Center)
        .boxed()
    },
    if episodes_open {
      ButtonVariant::TonalActive
    } else {
      ButtonVariant::Tonal
    },
  )
  .style(cinema::control)
  .padding([TOKENS.spacing.s1, TOKENS.spacing.s2])
  .width(Length::Shrink)
  .min_height(40.0)
  .on_press_maybe(
    (!state.playback.view.busy && has_queue)
      .then_some(Message::Playback(PlaybackMessage::QueueMenuToggled)),
  );
  let title: Element<'_, Message> = if has_queue {
    let episodes_btn = focus_tooltip(
      control_button(
        Some(Icon::Playlist),
        Some(state.t("detail-episodes")),
        if episodes_open {
          ButtonVariant::TonalActive
        } else {
          ButtonVariant::Tonal
        },
      )
      .style(cinema::control)
      .icon_size(IconSize::Xs)
      .label_size(12.0)
      .padding([TOKENS.spacing.s1, TOKENS.spacing.s2_5])
      .min_height(34.0)
      .on_press_maybe(
        (!state.playback.view.busy)
          .then_some(Message::Playback(PlaybackMessage::QueueMenuToggled)),
      ),
      state.t("detail-episodes"),
      TooltipOptions::default(),
    );
    row![title, episodes_btn]
      .spacing(TOKENS.spacing.s2)
      .align_y(Alignment::Center)
      .boxed()
  } else {
    title.boxed()
  };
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
    observe_images(menu, state.images_active())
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
  use iced::advanced::{renderer::Headless, widget};
  use iced::{keyboard, mouse, window, Event, Point, Size};
  use iced_runtime::user_interface::{Cache, UserInterface};
  use jellypilot_core::now_playing_adjustments::{Control, Input as AdjustmentInput};
  use jellypilot_mpv::playback::NowPlayingItem;
  use jellypilot_mpv::playback_session::{NowPlayingView, PlaybackIntent};
  use std::time::Instant;

  async fn renderer() -> iced::Renderer {
    iced::Renderer::new(
      iced::advanced::renderer::Settings::default(),
      Some("software"),
    )
    .await
    .expect("renderer")
  }

  fn dispatch(
    ui: &mut UserInterface<'_, Message, iced::Theme, iced::Renderer>,
    r: &mut iced::Renderer,
    events: &[Event],
    cursor: Point,
  ) -> Vec<Message> {
    let mut bus = iced::advanced::shell::Bus::new();
    let _ = ui.update(
      &iced::window::Headless,
      &iced::advanced::shell::Waker::noop(),
      events,
      mouse::Cursor::Available(cursor),
      r,
      &mut bus,
    );
    bus.drain().map(|(m, _)| m).collect()
  }

  fn toggles(msgs: &[Message]) -> usize {
    msgs.iter().filter(|m| matches!(m, Message::Playback(PlaybackMessage::Intent(i)) if matches!(**i, PlaybackIntent::TogglePaused))).count()
  }

  fn now_playing() -> NowPlayingView {
    NowPlayingView {
      item: NowPlayingItem {
        item_id: "episode-1".into(),
        title: "Pilot Episode".into(),
        item_type: "Episode".into(),
        series_id: Some("series-1".into()),
        runtime_seconds: Some(2_400.0),
        start_position_seconds: 0.0,
        play_method: "DirectPlay".into(),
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
  async fn revealed_chrome_reports_keyboard_focus_and_releases_on_picture_press() {
    use jellypilot_ui::widgets::{control_button::FocusVisibility, focus_scope::focus_scope};
    let vis = FocusVisibility::default();
    let build = |visible| {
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
        vis.clone(),
      )
    };
    let (mut r, size, pic) = (
      renderer().await,
      Size::new(600.0, 300.0),
      Point::new(400.0, 200.0),
    );
    let redraw = Event::Window(window::Event::RedrawRequested(Instant::now()));
    let tab = Event::Keyboard(keyboard::Event::KeyPressed {
      key: keyboard::Key::Named(keyboard::key::Named::Tab),
      modified_key: keyboard::Key::Named(keyboard::key::Named::Tab),
      physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Tab),
      location: keyboard::Location::Standard,
      modifiers: keyboard::Modifiers::NONE,
      text: None,
      repeat: false,
    });
    let focus_back = |ui: &mut UserInterface<'_, Message, iced::Theme, iced::Renderer>,
                      r: &iced::Renderer| {
      ui.operate(
        r,
        &mut widget::operation::focusable::focus::<()>(widget::Id::new("player-focus-back")),
      );
    };
    let mut ui = UserInterface::build(build(false), size, Cache::new(), &mut r);
    dispatch(&mut ui, &mut r, &[tab], pic);
    focus_back(&mut ui, &r);
    assert!(dispatch(&mut ui, &mut r, std::slice::from_ref(&redraw), pic).is_empty());

    let mut ui = UserInterface::build(build(true), size, ui.into_cache(), &mut r);
    focus_back(&mut ui, &r);
    let has_focus = |msgs: Vec<Message>, expected| {
      msgs.iter().any(|m| matches!(m, Message::EmbeddedPlayer(embedded_player::Message::FocusChanged(embedded_player::FocusRegion::Back, f)) if *f == expected))
    };
    assert!(has_focus(dispatch(&mut ui, &mut r, &[redraw], pic), true));
    let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    assert!(has_focus(dispatch(&mut ui, &mut r, &[press], pic), false));
  }

  #[tokio::test]
  async fn activation_click_on_picture_activates_without_toggling_and_deliberate_click_toggles() {
    let (mut state, mut r) = (State::boot(false), renderer().await);
    let (size, pic) = (Size::new(1100.0, 700.0), Point::new(550.0, 200.0));
    let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    let (unfocus, focus) = (
      Event::Window(window::Event::Unfocused),
      Event::Window(window::Event::Focused),
    );

    let mut ui = UserInterface::build(super::super::view(&state), size, Cache::new(), &mut r);
    dispatch(&mut ui, &mut r, std::slice::from_ref(&unfocus), pic);
    let cache = ui.into_cache();
    state.playback.view.now_playing = Some(now_playing());
    state.shell.player_fullscreen = true;
    let mut ui = UserInterface::build(super::super::view(&state), size, cache, &mut r);

    // Focus-before-press (Wayland/X11) swallows pause toggle and reveals controls; next click toggles.
    let msgs = dispatch(
      &mut ui,
      &mut r,
      &[focus.clone(), press.clone(), release.clone()],
      pic,
    );
    assert_eq!(toggles(&msgs), 0);
    assert!(msgs.iter().any(|m| matches!(
      m,
      Message::EmbeddedPlayer(embedded_player::Message::PointerMoved { .. })
    )));
    assert_eq!(
      toggles(&dispatch(
        &mut ui,
        &mut r,
        &[press.clone(), release.clone()],
        pic
      )),
      1
    );

    // Press-before-focus (Windows) swallows press and does not re-arm on Focused.
    assert_eq!(
      toggles(&dispatch(
        &mut ui,
        &mut r,
        &[unfocus.clone(), press.clone()],
        pic
      )),
      0
    );
    assert_eq!(
      toggles(&dispatch(
        &mut ui,
        &mut r,
        &[
          focus.clone(),
          release.clone(),
          press.clone(),
          release.clone()
        ],
        pic
      )),
      1
    );

    // Same-point bookkeeping move keeps guard armed; real cursor movement disarms it.
    assert_eq!(
      toggles(&dispatch(
        &mut ui,
        &mut r,
        &[
          unfocus.clone(),
          focus.clone(),
          Event::Mouse(mouse::Event::CursorMoved { position: pic }),
          Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::ALT)),
          press.clone(),
          release.clone()
        ],
        pic
      )),
      0
    );
    assert_eq!(
      toggles(&dispatch(
        &mut ui,
        &mut r,
        &[
          unfocus,
          focus,
          Event::Mouse(mouse::Event::CursorMoved {
            position: Point::new(540.0, 200.0)
          }),
          press,
          release
        ],
        pic
      )),
      1
    );
  }

  #[tokio::test]
  async fn activation_click_on_controls_and_overlays_acts_normally_and_disarms_guard() {
    let (mut state, mut r) = (State::boot(false), renderer().await);
    state.playback.view.now_playing = Some(now_playing());
    state.playback.queue = QueueState::Ready(Vec::new());
    let (size, pic) = (Size::new(1100.0, 700.0), Point::new(550.0, 200.0));
    let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    let (unfocus, focus) = (
      Event::Window(window::Event::Unfocused),
      Event::Window(window::Event::Focused),
    );

    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      size,
      Cache::new(),
      &mut r,
    );
    assert_eq!(
      toggles(&dispatch(
        &mut ui,
        &mut r,
        &[
          unfocus.clone(),
          focus.clone(),
          press.clone(),
          release.clone()
        ],
        Point::new(550.0, 648.0)
      )),
      1
    );
    assert_eq!(
      toggles(&dispatch(
        &mut ui,
        &mut r,
        &[press.clone(), release.clone()],
        pic
      )),
      1
    );

    let cache = ui.into_cache();
    state.playback.queue_menu_open = true;
    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      size,
      cache,
      &mut r,
    );
    let msgs = dispatch(
      &mut ui,
      &mut r,
      &[unfocus, focus, press.clone(), release],
      pic,
    );
    assert!(msgs
      .iter()
      .any(|m| matches!(m, Message::Playback(PlaybackMessage::QueueMenuDismissed))));
    assert_eq!(toggles(&msgs), 0);

    let cache = ui.into_cache();
    state.playback.queue_menu_open = false;
    let mut ui = UserInterface::build(
      guard_activation(embedded(&state), &state),
      size,
      cache,
      &mut r,
    );
    assert_eq!(toggles(&dispatch(&mut ui, &mut r, &[press], pic)), 1);
  }

  #[tokio::test]
  async fn manual_skip_keeps_the_embedded_timeline_under_the_cursor() {
    use iced::widget::timeline::Action;
    let (mut state, mut r) = (State::boot(false), renderer().await);
    state.playback.view.now_playing = Some(now_playing());
    state.playback.view.intro_prompt = Some(IntroPromptView {
      kind: IntroSkipKind::Introduction,
    });
    let size = Size::new(1100.0, 700.0);
    let mut ui = UserInterface::build(embedded(&state), size, Cache::new(), &mut r);
    let click = [
      Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
      Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ];
    let messages = dispatch(&mut ui, &mut r, &click, Point::new(982.0, 508.0));
    assert!(messages.iter().any(|message| matches!(
      message,
      Message::Playback(PlaybackMessage::Intent(intent)) if matches!(**intent, PlaybackIntent::SkipIntro)
    )));

    let cache = ui.into_cache();
    state.playback.view.intro_prompt = None;
    let mut ui = UserInterface::build(embedded(&state), size, cache, &mut r);
    let position = Point::new(260.0, 580.0);
    let hover = Event::Mouse(mouse::Event::CursorMoved { position });
    let messages = dispatch(&mut ui, &mut r, &[hover], position);
    assert!(messages.iter().any(|message| matches!(
      message,
      Message::EmbeddedPlayer(embedded_player::Message::Timeline {
        action: Action::Hover(Some(_)),
        ..
      })
    )));
  }

  #[tokio::test]
  async fn embedded_timeline_previews_without_seeking_until_release_and_blocks_busy_input() {
    use iced::widget::timeline::Action;
    let (mut state, mut r) = (State::boot(false), renderer().await);
    let playing = now_playing();
    state.playback.view.now_playing = Some(now_playing());
    for busy in [false, true] {
      state.playback.view.busy = busy;
      let _ = crate::app::playback::adjust(&mut state.playback, AdjustmentInput::Replace);
      let mut ui = UserInterface::build(
        embedded_timeline(&state, &playing),
        Size::new(600.0, 40.0),
        Cache::new(),
        &mut r,
      );
      // Keep both drag points inside the 600px rail even on fontless hosts where
      // `.notdef` fallback glyphs expand timestamp labels to 1.0em width.
      let (hover, drag_end) = (Point::new(260.0, 32.0), Point::new(380.0, 32.0));
      let hover_msgs = dispatch(
        &mut ui,
        &mut r,
        &[Event::Mouse(mouse::Event::CursorMoved { position: hover })],
        hover,
      );
      assert!(!hover_msgs.iter().any(|m| matches!(m, Message::Playback(_))));
      assert_eq!(
        hover_msgs.iter().any(|m| matches!(
          m,
          Message::EmbeddedPlayer(embedded_player::Message::Timeline {
            action: Action::Hover(Some(_)),
            ..
          })
        )),
        !busy
      );

      let mut drag = dispatch(
        &mut ui,
        &mut r,
        &[Event::Mouse(mouse::Event::ButtonPressed(
          mouse::Button::Left,
        ))],
        hover,
      );
      drag.extend(dispatch(
        &mut ui,
        &mut r,
        &[Event::Mouse(mouse::Event::CursorMoved {
          position: drag_end,
        })],
        drag_end,
      ));
      assert!(!drag.iter().any(|m| matches!(
        m,
        Message::EmbeddedPlayer(embedded_player::Message::Timeline {
          action: Action::Commit(_),
          ..
        })
      )));
      assert_eq!(drag.iter().any(|m| matches!(m, Message::EmbeddedPlayer(embedded_player::Message::Timeline { action: Action::Preview(v), .. }) if *v > 120.0)), !busy);

      let cache = ui.into_cache();
      if !busy {
        let _ = crate::app::playback::adjust(
          &mut state.playback,
          AdjustmentInput::DragStarted(Control::Seek),
        );
        for m in &drag {
          if let Message::EmbeddedPlayer(embedded_player::Message::Timeline {
            action: Action::Preview(p),
            ..
          }) = m
          {
            let _ = crate::app::playback::adjust(
              &mut state.playback,
              AdjustmentInput::Preview(Control::Seek, *p),
            );
          }
        }
      }
      state.playback.view.busy = true;
      let mut ui = UserInterface::build(
        embedded_timeline(&state, &playing),
        Size::new(600.0, 40.0),
        cache,
        &mut r,
      );
      let rel = dispatch(
        &mut ui,
        &mut r,
        &[Event::Mouse(mouse::Event::ButtonReleased(
          mouse::Button::Left,
        ))],
        drag_end,
      );
      assert_eq!(
        rel
          .iter()
          .filter(|m| matches!(
            m,
            Message::EmbeddedPlayer(embedded_player::Message::Timeline {
              action: Action::Commit(_),
              ..
            })
          ))
          .count(),
        usize::from(!busy)
      );
    }
  }
}
