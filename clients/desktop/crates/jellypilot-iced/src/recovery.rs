//! One-launch software shell after a typed, initial embedded graphics failure.

use std::ffi::{OsStr, OsString};
use std::io::Write as _;
use std::os::unix::process::CommandExt as _;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

use iced::widget::Widget as _;
use jellypilot_core::startup_capture::emit_startup_stage;

type Error = Box<dyn std::error::Error + Send + Sync>;
const RECOVERY_ARGUMENT: &str = "--graphics-recovery";
static OPEN_EXTERNAL: AtomicBool = AtomicBool::new(false);
static RECOVERY_SHELL: LazyLock<bool> =
  LazyLock::new(|| std::env::args_os().nth(1).as_deref() == Some(OsStr::new(RECOVERY_ARGUMENT)));

fn initial_graphics_failure(
  error: &(dyn std::error::Error + Send + Sync + 'static),
  embedded: bool,
  smoke: bool,
  compositor_initialized: bool,
) -> bool {
  embedded
    && !smoke
    && !compositor_initialized
    && matches!(
      error.downcast_ref::<iced::Error>(),
      Some(iced::Error::GraphicsCreationFailed(
        iced::advanced::graphics::core::backend::Error::GraphicsAdapterNotFound {
          backend: "JellyPilot embedded MPV",
          ..
        }
      ))
    )
}

/// Runs only after iced, the tray worker, preview worker and IPC owner have dropped.
pub(crate) fn recover(error: &Error, smoke: bool) -> Result<(), Error> {
  if !initial_graphics_failure(
    error.as_ref(),
    crate::embedded::enabled(),
    smoke || crate::regression::active(),
    crate::rendering::actual_backend().is_some(),
  ) {
    return Ok(());
  }
  // Preserve the actual error, not iced's payload-free Display wrapper.
  let _ = writeln!(
    std::io::stderr().lock(),
    "Startup graphics failure: {error:#?}"
  );
  emit_startup_stage("graphics-recovery-enter");
  // Exec resets iced/GTK's thread affinity and renderer singletons. Retaining the
  // PID keeps AppImage's waiting wrapper and extracted mount alive through both
  // execs; never spawn from an extracted path after letting that wrapper exit.
  let mut command = Command::new(std::env::current_exe()?);
  command.arg(RECOVERY_ARGUMENT);
  command.args(presentation_arguments(std::env::args_os().skip(1)));
  command.args(["--renderer", "software"]);
  Err(command.exec().into())
}

pub(crate) fn active() -> bool {
  *RECOVERY_SHELL
}

fn presentation_arguments(arguments: impl Iterator<Item = OsString>) -> Vec<OsString> {
  // Replay only known presentation flags, never a media/probe/future action.
  arguments.filter(|arg| arg == "--tv").take(1).collect()
}

fn external_arguments(arguments: Vec<OsString>) -> Vec<OsString> {
  let mut safe = vec!["--external".into(), "--renderer".into(), "software".into()];
  safe.extend(presentation_arguments(arguments.into_iter()));
  safe
}

pub(crate) fn request_external() {
  if active() {
    OPEN_EXTERNAL.store(true, Ordering::Relaxed);
  }
}

/// The explicit action uses the ordinary quit handshake before replacing the shell.
pub(crate) fn finish() -> Result<(), Error> {
  if active() && OPEN_EXTERNAL.load(Ordering::Relaxed) {
    let error = Command::new(std::env::current_exe()?)
      .args(external_arguments(std::env::args_os().skip(1).collect()))
      .exec();
    return Err(error.into());
  }
  Ok(())
}

/// A persistent application-owned notice, outside both logged-out and browser roots.
pub(crate) fn view<'a>(
  state: &'a crate::app::State,
  content: iced::Element<'a, crate::app::Message>,
) -> iced::Element<'a, crate::app::Message> {
  use crate::app::Message;
  use iced::widget::{column, container, row, text};
  use iced::Fill;
  use jellypilot_ui::tokens::TOKENS;
  use jellypilot_ui::variants::{ButtonVariant, SurfaceVariant};
  use jellypilot_ui::widgets::control_button::control_button;

  if !active() {
    return content;
  }
  let palette = state.palette();
  let tv_scale = jellypilot_ui::tv::scale(state.shell.window_size.width);
  let actions = if state.tv_mode() {
    crate::app::tv::recovery::actions(state)
  } else {
    row![
      control_button(
        None,
        Some(state.t("recovery-open-external")),
        ButtonVariant::Primary
      )
      .on_press(Message::GraphicsRecoveryOpenExternal),
      control_button(
        None,
        Some(state.t("recovery-quit")),
        ButtonVariant::Secondary
      )
      .on_press(Message::Tray(crate::tray::TrayAction::Quit)),
    ]
    .spacing(TOKENS.spacing.s3)
    .wrap()
    .boxed()
  };
  let mut notice = column![
    text(state.t("recovery-heading"))
      .size(if state.tv_mode() {
        jellypilot_ui::tv::BODY * tv_scale
      } else {
        TOKENS.font_sizes.s14
      })
      .color(palette.text.heading),
    text(state.t("recovery-explanation"))
      .size(if state.tv_mode() {
        jellypilot_ui::tv::META * tv_scale
      } else {
        TOKENS.font_sizes.s12
      })
      .color(palette.text.secondary),
    actions
  ]
  .spacing(TOKENS.spacing.s2);
  if state.tv_mode() {
    notice = notice.push(
      text(state.t("recovery-tv-navigation"))
        .size(jellypilot_ui::tv::META * tv_scale)
        .color(palette.text.secondary)
        .boxed(),
    );
  }
  let content = if state.tv_mode() && crate::app::tv::recovery::focused(state) {
    jellypilot_ui::widgets::inert::inert(content)
  } else {
    content
  };
  column![
    container(notice)
      .padding([TOKENS.spacing.s3, TOKENS.spacing.s5])
      .width(Fill)
      .style(|theme| jellypilot_ui::theme::surface_variant(theme, SurfaceVariant::Block)),
    container(content).width(Fill).height(Fill),
  ]
  .width(Fill)
  .height(Fill)
  .boxed()
}

#[cfg(test)]
mod tests {
  use super::*;
  use iced::advanced::graphics::core::backend;

  #[test]
  fn recovery_requires_the_typed_initial_embedded_graphics_error() {
    let graphics = iced::Error::GraphicsCreationFailed(backend::Error::GraphicsAdapterNotFound {
      backend: "JellyPilot embedded MPV",
      reason: backend::Reason::RequestFailed("Vulkan adapter unavailable".into()),
    });
    assert!(initial_graphics_failure(&graphics, true, false, false));
    for (embedded, smoke, presented) in [
      (false, false, false),
      (true, true, false),
      (true, false, true),
    ] {
      assert!(!initial_graphics_failure(
        &graphics, embedded, smoke, presented
      ));
    }
    let host = iced::Error::GraphicsCreationFailed(backend::Error::GraphicsAdapterNotFound {
      backend: "JellyPilot MPV host",
      reason: backend::Reason::RequestFailed("mpv initialization failed".into()),
    });
    assert!(!initial_graphics_failure(&host, true, false, false));
    let unrelated =
      iced::Error::GraphicsCreationFailed(backend::Error::BackendError("device lost".into()));
    assert!(!initial_graphics_failure(&unrelated, true, false, false));
    let window = iced::Error::WindowCreationFailed("Vulkan adapter unavailable".into());
    assert!(!initial_graphics_failure(&window, true, false, false));
  }

  #[test]
  fn external_launch_replaces_backend_renderer_and_drops_unsafe_arguments() {
    let arguments = [
      "--embedded",
      "--renderer=vulkan",
      "--tv",
      "--smoke-test",
      "--native-regression=gpu",
      "private-media-path",
    ]
    .map(OsString::from)
    .to_vec();
    assert_eq!(
      external_arguments(arguments),
      ["--external", "--renderer", "software", "--tv"].map(OsString::from)
    );
  }
}
