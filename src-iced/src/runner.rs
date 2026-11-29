use jellypilot_core::startup_capture::emit_startup_stage;

#[derive(Clone, Copy)]
pub(crate) struct RunOptions {
  pub smoke: bool,
  /// One-launch TV override; persisted presentation is changed only by the UI.
  pub tv: bool,
  pub renderer: Option<jellypilot_core::rendering::RenderBackend>,
}

/// Tees tracing output into the process-wide support-log buffer (Settings →
/// Diagnostics exports it) while preserving the existing stderr stream.
struct LogTee;

impl<'a> tracing_subscriber::fmt::writer::MakeWriter<'a> for LogTee {
  type Writer = LogTeeWriter;

  fn make_writer(&'a self) -> Self::Writer {
    LogTeeWriter
  }
}

struct LogTeeWriter;

impl std::io::Write for LogTeeWriter {
  fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
    let _ = std::io::Write::write(&mut std::io::stderr(), buffer);
    jellypilot_core::logs::global().append(buffer);
    Ok(buffer.len())
  }

  fn flush(&mut self) -> std::io::Result<()> {
    Ok(())
  }
}

pub(super) fn run(
  factory: crate::EmbeddedEngineFactory,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
  emit_startup_stage("tracing-init-enter");
  let filter = std::env::var("JELLYPILOT_LOG").unwrap_or_else(|_| "warn".to_owned());
  tracing_subscriber::fmt()
    .with_env_filter(filter)
    .with_ansi(
      std::env::var_os("JELLYPILOT_STARTUP_CAPTURE").as_deref() != Some(std::ffi::OsStr::new("1")),
    )
    .with_writer(LogTee)
    .init();
  emit_startup_stage("tracing-init-exit");
  let arguments: Vec<_> = std::env::args().collect();
  crate::regression::initialize(&arguments)?;
  let result = crate::run_application(
    RunOptions {
      smoke: arguments.iter().any(|argument| argument == "--smoke-test"),
      tv: arguments.iter().any(|argument| argument == "--tv"),
      renderer: jellypilot_core::rendering::parse_renderer_override(&arguments)?,
    },
    factory,
  );
  crate::embedded::cleanup();
  #[cfg(target_os = "linux")]
  if result.is_ok() {
    crate::recovery::finish()?;
  }
  #[cfg(target_os = "linux")]
  if let Err(error) = &result {
    crate::recovery::recover(
      error,
      arguments.iter().any(|argument| argument == "--smoke-test"),
    )?;
  }
  crate::regression::finish(result)
}
