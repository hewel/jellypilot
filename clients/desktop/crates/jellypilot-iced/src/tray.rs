use std::sync::Arc;

use crate::i18n::Localizer;
use jellypilot_mpv::playback_session::{AdjacentAvailability, SessionView};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

const PLAY_PAUSE_ID: &str = "play-pause";
const NEXT_ID: &str = "next";
const PREVIOUS_ID: &str = "previous";
const MUTE_ID: &str = "mute";
const SHOW_ID: &str = "show";
const QUIT_ID: &str = "quit";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayAction {
  PlayPause,
  Next,
  Previous,
  Mute,
  Show,
  Quit,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrayMenuState {
  pub play_pause_label: String,
  pub play_pause_enabled: bool,
  pub next_label: String,
  pub previous_label: String,
  pub show_label: String,
  pub quit_label: String,
  pub next_enabled: bool,
  pub previous_enabled: bool,
  pub mute_label: String,
  pub mute_enabled: bool,
  pub show_enabled: bool,
  pub quit_enabled: bool,
}

enum TrayCommand {
  Sync(TrayMenuState),
  Shutdown,
}

#[derive(Clone, Debug)]
pub struct TrayEventChannel {
  pub receiver: Arc<tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<TrayAction>>>,
}

impl std::hash::Hash for TrayEventChannel {
  fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
    Arc::as_ptr(&self.receiver).hash(state);
  }
}

impl PartialEq for TrayEventChannel {
  fn eq(&self, other: &Self) -> bool {
    Arc::ptr_eq(&self.receiver, &other.receiver)
  }
}

impl Eq for TrayEventChannel {}

pub struct Tray {
  cmd_tx: tokio::sync::mpsc::UnboundedSender<TrayCommand>,
  action_rx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<TrayAction>>>,
  #[cfg(target_os = "linux")]
  glib_context: gtk::glib::MainContext,
  thread: Option<std::thread::JoinHandle<()>>,
}

impl Tray {
  pub fn new(locale: Localizer) -> Result<Self, String> {
    let (init_tx, init_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<TrayCommand>();
    let (action_tx, action_rx) = tokio::sync::mpsc::unbounded_channel::<TrayAction>();

    #[cfg(target_os = "linux")]
    let glib_context = gtk::glib::MainContext::default();

    let thread = std::thread::Builder::new()
      .name("tray".to_owned())
      .spawn(move || {
        #[cfg(target_os = "linux")]
        {
          // GTK's default setlocale(LC_ALL, "") changes process-wide numeric
          // parsing and makes libmpv reject startup. UI language is owned by
          // Localizer; keep Rust's initial C locale instead of mutating it here.
          gtk::disable_setlocale();
          jellypilot_core::startup_capture::emit_startup_stage("gtk-init-enter");
          if let Err(error) = gtk::init() {
            let _ = init_tx.send(Err(error.to_string()));
            return;
          }
          jellypilot_core::startup_capture::emit_startup_stage("gtk-init-exit");
        }

        let play_pause = MenuItem::with_id(PLAY_PAUSE_ID, locale.text("common-play"), false, None);
        let next = MenuItem::with_id(NEXT_ID, locale.text("common-next"), false, None);
        let previous = MenuItem::with_id(PREVIOUS_ID, locale.text("common-previous"), false, None);
        let mute = MenuItem::with_id(MUTE_ID, locale.text("player-mute"), false, None);
        let show = MenuItem::with_id(SHOW_ID, locale.text("tray-show"), true, None);
        let quit = MenuItem::with_id(QUIT_ID, locale.text("tray-quit"), true, None);
        let separator = PredefinedMenuItem::separator();
        let menu = match Menu::with_items(&[
          &play_pause,
          &next,
          &previous,
          &mute,
          &separator,
          &show,
          &quit,
        ]) {
          Ok(menu) => menu,
          Err(error) => {
            let _ = init_tx.send(Err(error.to_string()));
            return;
          }
        };

        let icon = match tray_icon_image() {
          Ok(icon) => icon,
          Err(error) => {
            let _ = init_tx.send(Err(error));
            return;
          }
        };

        let _icon = match TrayIconBuilder::new()
          .with_tooltip("JellyPilot")
          .with_icon(icon)
          .with_menu(Box::new(menu))
          .with_menu_on_left_click(false)
          .build()
        {
          Ok(icon) => icon,
          Err(error) => {
            let _ = init_tx.send(Err(error.to_string()));
            return;
          }
        };

        if init_tx.send(Ok(())).is_err() {
          return;
        }

        loop {
          while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
              TrayCommand::Sync(menu_state) => {
                play_pause.set_text(menu_state.play_pause_label);
                play_pause.set_enabled(menu_state.play_pause_enabled);
                next.set_text(menu_state.next_label);
                previous.set_text(menu_state.previous_label);
                show.set_text(menu_state.show_label);
                quit.set_text(menu_state.quit_label);
                next.set_enabled(menu_state.next_enabled);
                previous.set_enabled(menu_state.previous_enabled);
                mute.set_text(menu_state.mute_label);
                mute.set_enabled(menu_state.mute_enabled);
                show.set_enabled(menu_state.show_enabled);
                quit.set_enabled(menu_state.quit_enabled);
              }
              TrayCommand::Shutdown => return,
            }
          }

          #[cfg(target_os = "linux")]
          {
            let context = gtk::glib::MainContext::default();
            while context.pending() {
              context.iteration(false);
            }
          }

          while let Ok(event) = MenuEvent::receiver().try_recv() {
            let action = match event.id.as_ref() {
              PLAY_PAUSE_ID => Some(TrayAction::PlayPause),
              NEXT_ID => Some(TrayAction::Next),
              PREVIOUS_ID => Some(TrayAction::Previous),
              MUTE_ID => Some(TrayAction::Mute),
              SHOW_ID => Some(TrayAction::Show),
              QUIT_ID => Some(TrayAction::Quit),
              _ => None,
            };
            if let Some(action) = action {
              if action_tx.send(action).is_err() {
                return;
              }
            }
          }
          while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            let is_click = matches!(
              event,
              TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
              }
            );
            if is_click && action_tx.send(TrayAction::Show).is_err() {
              return;
            }
          }
          #[cfg(target_os = "linux")]
          {
            let context = gtk::glib::MainContext::default();
            context.iteration(true);
          }
          #[cfg(target_os = "windows")]
          {
            // The tray icon's hidden window lives on this thread; pump its
            // queue so clicks dispatch and the context menu can open, then
            // poll briefly since no blocking wait covers both Win32 messages
            // and the command channel.
            crate::pump_tray_messages();
            std::thread::sleep(std::time::Duration::from_millis(10));
          }
          #[cfg(not(any(target_os = "linux", target_os = "windows")))]
          {
            match cmd_rx.blocking_recv() {
              Some(TrayCommand::Sync(menu_state)) => {
                play_pause.set_text(menu_state.play_pause_label);
                play_pause.set_enabled(menu_state.play_pause_enabled);
                next.set_text(menu_state.next_label);
                previous.set_text(menu_state.previous_label);
                show.set_text(menu_state.show_label);
                quit.set_text(menu_state.quit_label);
                next.set_enabled(menu_state.next_enabled);
                previous.set_enabled(menu_state.previous_enabled);
                mute.set_text(menu_state.mute_label);
                mute.set_enabled(menu_state.mute_enabled);
                show.set_enabled(menu_state.show_enabled);
                quit.set_enabled(menu_state.quit_enabled);
              }
              Some(TrayCommand::Shutdown) | None => return,
            }
          }
        }
      })
      .map_err(|error| error.to_string())?;

    match init_rx.recv() {
      Ok(Ok(())) => Ok(Self {
        cmd_tx,
        action_rx: Arc::new(tokio::sync::Mutex::new(action_rx)),
        #[cfg(target_os = "linux")]
        glib_context,
        thread: Some(thread),
      }),
      Ok(Err(error)) => {
        let _ = thread.join();
        Err(error)
      }
      Err(_) => {
        let _ = thread.join();
        Err("Tray thread initialization disconnected".to_owned())
      }
    }
  }

  pub fn sync(&self, view: &SessionView, quitting: bool, locale: Localizer) {
    let menu = tray_menu_state(view, quitting, locale);
    let _ = self.cmd_tx.send(TrayCommand::Sync(menu));
    #[cfg(target_os = "linux")]
    self.glib_context.wakeup();
  }

  pub fn channel(&self) -> TrayEventChannel {
    TrayEventChannel {
      receiver: Arc::clone(&self.action_rx),
    }
  }
}

#[cfg(test)]
impl Tray {
  /// A tray handle whose channels are live but whose menu thread never ran;
  /// enough for window-lifecycle tests that only need `kernel.tray.is_some()`.
  pub(crate) fn stub() -> Self {
    let (cmd_tx, _cmd_rx) = tokio::sync::mpsc::unbounded_channel::<TrayCommand>();
    let (_action_tx, action_rx) = tokio::sync::mpsc::unbounded_channel::<TrayAction>();
    Self {
      cmd_tx,
      action_rx: Arc::new(tokio::sync::Mutex::new(action_rx)),
      #[cfg(target_os = "linux")]
      glib_context: gtk::glib::MainContext::default(),
      thread: None,
    }
  }
}

impl Drop for Tray {
  fn drop(&mut self) {
    let _ = self.cmd_tx.send(TrayCommand::Shutdown);
    #[cfg(target_os = "linux")]
    self.glib_context.wakeup();
    if let Some(thread) = self.thread.take() {
      let _ = thread.join();
    }
  }
}

pub(crate) fn tray_menu_state(
  view: &SessionView,
  quitting: bool,
  locale: Localizer,
) -> TrayMenuState {
  let active = view.now_playing.as_ref();
  let controls_enabled = active.is_some() && view.engine_available && !quitting;
  TrayMenuState {
    play_pause_label: locale.text(if active.is_some_and(|playing| !playing.paused) {
      "common-pause"
    } else {
      "common-play"
    }),
    next_label: locale.text("common-next"),
    previous_label: locale.text("common-previous"),
    show_label: locale.text("tray-show"),
    quit_label: locale.text("tray-quit"),
    play_pause_enabled: controls_enabled,
    next_enabled: controls_enabled
      && matches!(view.adjacent.next, AdjacentAvailability::Available { .. }),
    previous_enabled: controls_enabled
      && matches!(
        view.adjacent.previous,
        AdjacentAvailability::Available { .. }
      ),
    mute_label: locale.text(if active.is_some_and(|playing| playing.muted) {
      "player-unmute"
    } else {
      "player-mute"
    }),
    mute_enabled: controls_enabled,
    show_enabled: true,
    quit_enabled: !quitting,
  }
}

fn tray_icon_image() -> Result<Icon, String> {
  let (rgba, width, height) = crate::decode_icon(crate::TRAY_ICON_PNG)
    .ok_or_else(|| "bundled tray icon failed to decode".to_owned())?;
  Icon::from_rgba(rgba, width, height).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
  use super::*;
  use jellypilot_core::locale::UiLanguage::{English, SimplifiedChinese};
  use jellypilot_mpv::playback_session::{NowPlayingView, PlaybackSession, SessionView};

  fn view(paused: bool, muted: bool, busy: bool, engine: bool) -> SessionView {
    let mut v = PlaybackSession::default().view();
    let snap = crate::app::test_support::test_playback_snapshot;
    let item = snap("ep-1", "Pilot", "s-1", 120.0, 75.0, paused)
      .now_playing
      .unwrap();
    let np = NowPlayingView {
      item,
      paused,
      position_seconds: 120.0,
      duration_seconds: Some(1_800.0),
      volume: 75.0,
      muted,
    };
    v.now_playing = Some(np);
    v.adjacent.next = AdjacentAvailability::Available {
      title: "Next".into(),
    };
    (v.engine_available, v.busy) = (engine, busy);
    v
  }

  #[test]
  fn tray_menu_projection_reflects_transport_availability_quit_and_locale() {
    let (en, zh) = (Localizer::new(English), Localizer::new(SimplifiedChinese));
    let idle = PlaybackSession::default().view();
    let playing = view(false, false, false, true);
    let paused = view(true, true, true, true);
    let no_eng = view(false, false, false, false);
    for (v, q, exp) in [
      (&idle, false, (false, false, false, false, true, true)),
      (&playing, false, (true, true, false, true, true, true)),
      (&paused, false, (true, true, false, true, true, true)),
      (&no_eng, false, (false, false, false, false, true, true)),
      (&playing, true, (false, false, false, false, true, false)),
    ] {
      let m = tray_menu_state(v, q, en);
      let got = (
        m.play_pause_enabled,
        m.next_enabled,
        m.previous_enabled,
        m.mute_enabled,
        m.show_enabled,
        m.quit_enabled,
      );
      assert_eq!(got, exp);
    }
    let ep = tray_menu_state(&playing, false, en);
    let ea = tray_menu_state(&paused, false, en);
    let zp = tray_menu_state(&playing, false, zh);
    assert!(ep.play_pause_label != ea.play_pause_label && ep.mute_label != ea.mute_label);
    assert!(ep.next_label == ea.next_label && ep.next_enabled == zp.next_enabled);
    assert!(ep.play_pause_label != zp.play_pause_label && ep.quit_label != zp.quit_label);
  }
}
