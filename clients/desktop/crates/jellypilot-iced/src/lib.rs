//! Cross-platform iced application shell for JellyPilot.

mod app;
mod embedded;
mod i18n;
mod instance;
mod preview;
#[cfg(target_os = "linux")]
mod recovery;
mod regression;
mod rendering;
mod runner;
mod tray;

use std::cell::RefCell;

use iced::{window, Size};
use jellypilot_core::startup_capture::emit_startup_stage;

/// Default logical window size at startup.
const DEFAULT_WINDOW_SIZE: Size = Size::new(
  jellypilot_core::window_geometry::FULL_DEFAULT_SIZE.0,
  jellypilot_core::window_geometry::FULL_DEFAULT_SIZE.1,
);
/// Canonical desktop application identifier matching `Packager.toml` and the
/// Linux `.desktop` entry (`top.pigfun.jellypilot.desktop`).
pub(crate) const APPLICATION_ID: &str = "top.pigfun.jellypilot";
/// Bundled 256×256 application icon shown in the window decorations and taskbar.
const WINDOW_ICON_PNG: &[u8] = include_bytes!("../../../../../assets/icons/128x128@2x.png");

/// Bundled 128×128 application icon shown in the system tray.
pub(crate) const TRAY_ICON_PNG: &[u8] = include_bytes!("../../../../../assets/icons/128x128.png");

/// Decodes a bundled PNG into RGBA pixels for window and tray icons.
pub(crate) fn decode_icon(png: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
  let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
    .ok()?
    .to_rgba8();
  let (width, height) = image.dimensions();
  Some((image.into_raw(), width, height))
}

/// Engine construction is supplied only by the thin trusted launcher.
/// The application never exposes the resulting engine or accepts custom widgets.
#[cfg(any(target_os = "linux", target_os = "windows"))]
#[derive(Clone, Copy, Debug)]
pub struct EmbeddedEngineFactory {
  pub create_engine: fn(
    &jellypilot_mpv_host::DeviceContext,
    Option<iced::advanced::graphics::Antialiasing>,
    iced::advanced::graphics::Shell,
  ) -> iced_wgpu::Engine,
  pub configure_surface: fn(
    &jellypilot_mpv_host::DeviceContext,
    &iced_wgpu::wgpu::Surface<'_>,
    &iced_wgpu::wgpu::SurfaceConfiguration,
  ),
}
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub type EmbeddedEngineFactory = ();

/// Win32 message pump installed by the trusted launcher. `tray-icon` creates its
/// hidden window on the tray worker thread, so that thread must pump its own
/// message queue for clicks and menu commands to dispatch. The workspace forbids
/// `unsafe_code`, so the FFI pump lives in the launcher and is injected here.
#[cfg(target_os = "windows")]
static TRAY_MESSAGE_PUMP: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Installs the launcher's Win32 message pump for the tray worker thread.
/// Must be called before [`run`]; without it the tray icon cannot show its menu.
#[cfg(target_os = "windows")]
pub fn set_tray_message_pump(pump: fn()) {
  let _ = TRAY_MESSAGE_PUMP.set(pump);
}

#[cfg(target_os = "windows")]
pub(crate) fn pump_tray_messages() {
  if let Some(pump) = TRAY_MESSAGE_PUMP.get() {
    pump();
  }
}

/// Runs the fixed JellyPilot application and its command-line startup behavior.
pub fn run(factory: EmbeddedEngineFactory) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
  runner::run(factory)
}

/// Parses a `WxH` geometry string (e.g., `"1024x640"`) into an [`iced::Size`].
///
/// Trims surrounding and delimiter-adjacent whitespace. Rejects missing delimiter,
/// non-numeric values, non-positive numbers (<= 0.0), and non-finite floats (NaN, infinity).
pub(crate) fn parse_smoke_size(input: &str) -> Option<Size> {
  let trimmed = input.trim();
  let (width_str, height_str) = trimmed.split_once(['x', 'X'])?;
  let width: f32 = width_str.trim().parse().ok()?;
  let height: f32 = height_str.trim().parse().ok()?;
  if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
    return None;
  }
  Some(Size::new(width, height))
}

fn run_application(
  options: runner::RunOptions,
  factory: EmbeddedEngineFactory,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
  let runner::RunOptions {
    smoke,
    tv,
    renderer,
  } = options;
  tracing::debug!(smoke, "daemon booting");
  let instance = if smoke {
    emit_startup_stage("instance-skipped");
    None
  } else {
    emit_startup_stage("instance-enter");
    let activation = if tv {
      instance::Activation::ShowTv
    } else {
      instance::Activation::Show
    };
    match instance::acquire(activation) {
      instance::Startup::Existing => {
        emit_startup_stage("existing-instance");
        return Ok(());
      }
      instance::Startup::Primary(guard) => {
        emit_startup_stage("instance-primary");
        Some(guard)
      }
      instance::Startup::Unavailable => {
        emit_startup_stage("instance-unavailable");
        None
      }
    }
  };
  emit_startup_stage("backend-init-enter");
  embedded::initialize(smoke, factory)?;
  emit_startup_stage("backend-init-exit");
  emit_startup_stage("renderer-init-enter");
  rendering::initialize(renderer, embedded::enabled())?;
  emit_startup_stage("renderer-init-exit");
  emit_startup_stage("fonts-init-enter");
  jellypilot_ui::fonts::initialize()?;
  emit_startup_stage("fonts-init-exit");
  // Keep the final decoder owner outside iced: its Drop joins the native worker.
  emit_startup_stage("preview-init-enter");
  let preview_owner = preview::Runtime::start();
  emit_startup_stage("preview-init-exit");
  let preview = preview_owner.clone();
  let instance = RefCell::new(instance);
  let daemon = iced::daemon(
    move || {
      let (mut state, task) = app::boot(smoke, tv, instance.borrow_mut().take());
      state.preview = preview.clone();
      (state, task)
    },
    app::update,
    app::view,
  )
  .settings(iced::Settings {
    id: Some(APPLICATION_ID.to_owned()),
    line_height: jellypilot_ui::fonts::DEFAULT_LINE_HEIGHT,
    // iced 0.14 measured text without the new metrics-hinting quantization.
    metrics_hinting: false,
    ..iced::Settings::default()
  })
  .title(|state: &app::State, id| {
    if app::pip::window_id(state) == Some(id) {
      "JellyPilot — Picture-in-Picture".to_owned()
    } else {
      "JellyPilot".to_owned()
    }
  })
  .subscription(app::subscription)
  .theme(app::theme)
  .default_font(jellypilot_ui::fonts::BODY_FONT)
  .fonts(jellypilot_ui::fonts::fonts());

  emit_startup_stage("event-loop-enter");
  #[cfg(any(target_os = "linux", target_os = "windows"))]
  if embedded::enabled() {
    use embedded::retained::RetainedCompositor;
    use iced::advanced::graphics::Compositor;
    let retained = std::rc::Rc::new(RefCell::new(None::<RetainedCompositor>));
    let result = daemon
      .run_with_compositor(move |settings, display, window, shell| {
        let retained = retained.clone();
        async move {
          if let Some(compositor) = retained.borrow().as_ref() {
            return Ok(compositor.clone());
          }
          let compositor = RetainedCompositor::new(settings, display, window, shell).await?;
          rendering::observe(compositor.information());
          *retained.borrow_mut() = Some(compositor.clone());
          Ok(compositor)
        }
      })
      .map_err(Into::into);
    emit_startup_stage("event-loop-returned");
    return result;
  }

  let result = daemon
    .run_with_compositor(rendering::create_compositor)
    .map_err(Into::into);
  emit_startup_stage("event-loop-returned");
  result
}

/// Returns base window settings with Linux desktop identity populated.
///
/// `iced_winit` ignores `iced::Settings::id` on Linux and passes
/// `platform_specific.application_id` directly to Wayland `set_app_id` and X11
/// `WM_CLASS`, so every opened window must start from these settings.
pub(crate) fn window_settings() -> window::Settings {
  #[cfg(target_os = "linux")]
  let platform_specific = window::settings::PlatformSpecific {
    application_id: APPLICATION_ID.to_owned(),
    ..window::settings::PlatformSpecific::default()
  };
  #[cfg(not(target_os = "linux"))]
  let platform_specific = window::settings::PlatformSpecific::default();

  window::Settings {
    platform_specific,
    ..window::Settings::default()
  }
}

pub(crate) fn window_icon() -> Option<window::Icon> {
  let (pixels, width, height) = decode_icon(WINDOW_ICON_PNG)?;
  window::icon::from_rgba(pixels, width, height).ok()
}

pub(crate) fn smoke_window_size() -> Size {
  match std::env::var("JELLYPILOT_SMOKE_SIZE") {
    Ok(raw) => match parse_smoke_size(&raw) {
      Some(size) => size,
      None => {
        eprintln!(
          "Warning: invalid JELLYPILOT_SMOKE_SIZE {raw:?}; using default {}x{} window size.",
          DEFAULT_WINDOW_SIZE.width, DEFAULT_WINDOW_SIZE.height
        );
        DEFAULT_WINDOW_SIZE
      }
    },
    Err(_) => DEFAULT_WINDOW_SIZE,
  }
}

pub(crate) const fn should_start_hidden(
  start_minimized: bool,
  tray_initialized: bool,
  smoke: bool,
) -> bool {
  !smoke && start_minimized && tray_initialized
}

#[cfg(test)]
mod tests {
  use super::{decode_icon, TRAY_ICON_PNG, WINDOW_ICON_PNG};

  #[test]
  fn bundled_icons_decode_to_rgba() {
    for bytes in [WINDOW_ICON_PNG, TRAY_ICON_PNG] {
      let (rgba, width, height) = decode_icon(bytes).expect("bundled icon decodes");
      assert_eq!(rgba.len(), (width * height * 4) as usize);
    }
  }
}
