use std::sync::Arc;

use iced::advanced::graphics::{self, compositor, Shell, Viewport};
use iced::advanced::renderer;
use iced::{Color, Renderer};
use iced_wgpu::{wgpu, Engine, QueueGuard};
use jellypilot_core::startup_capture::emit_startup_stage;
use jellypilot_mpv_host::{DeviceContext, Host, HostOptions, TargetColor};

use super::presentation::{self, PresentationStatus};
use super::video::{self, FRAME};

// Field order destroys mpv before its borrowed device and retained feature chain.
pub(crate) struct Compositor {
  host: Host,
  context: Arc<DeviceContext>,
  engine: Engine,
  composite: video::Composite,
  instance: wgpu::Instance,
  binding_layout: wgpu::BindGroupLayout,
  generation: u64,
  integration: crate::EmbeddedEngineFactory,
  /// Last target color applied to the retained host; surfaces come and go
  /// (background residency) while the host persists.
  target_hdr: bool,
  probe: Option<crate::regression::Probe>,
}

pub(crate) struct Surface {
  native: Option<wgpu::Surface<'static>>,
  synchronization: Arc<jellypilot_mpv_host::QueueLock>,
  regression: bool,
  /// Registration token for this surface's idle-inhibit binding; lets a stale
  /// drop (the compositor creates the replacement before dropping the old
  /// surface) leave the newer registration untouched.
  idle_token: u64,
  /// Cached once at `create_surface`; Mesa's Wayland WSI evaluates global
  /// `wp_color_manager_v1` capabilities and creates 4 `wl_registry` objects per
  /// WSI query, so redraws and resizes must never re-query surface capabilities.
  pq_capable: bool,
  hdr: bool,
  size: (u32, u32),
  ui_target: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

impl Drop for Surface {
  fn drop(&mut self) {
    presentation::dropped(self.idle_token);
    crate::embedded::idle::surface_dropped(self.idle_token);
    if let Some(native) = self.native.take() {
      let _guard = QueueGuard::acquire(self.synchronization.as_ref());
      drop(native);
    }
    if self.regression {
      crate::regression::surface_dropped();
    }
  }
}

impl Surface {
  /// Retain the float scene and its sampling binding until the window resizes.
  fn ui_view(
    &mut self,
    context: &DeviceContext,
    composite: &video::Composite,
  ) -> &(wgpu::TextureView, wgpu::BindGroup) {
    let size = (self.size.0.max(1), self.size.1.max(1));
    let recreate = match &self.ui_target {
      Some((view, _)) => view.texture().width() != size.0 || view.texture().height() != size.1,
      None => true,
    };
    if recreate {
      let texture = context.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("Embedded extended-sRGB scene"),
        size: wgpu::Extent3d {
          width: size.0,
          height: size.1,
          depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: context.render_format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
      });
      let view = texture.create_view(&Default::default());
      let binding = composite.bind_scene(context.device(), &view);
      self.ui_target = Some((view, binding));
    }
    self.ui_target.as_ref().expect("created above")
  }
}

struct AcquiredFrame {
  frame: Option<wgpu::SurfaceTexture>,
  synchronization: Arc<jellypilot_mpv_host::QueueLock>,
}

impl Drop for AcquiredFrame {
  fn drop(&mut self) {
    if let Some(frame) = self.frame.take() {
      let _guard = QueueGuard::acquire(self.synchronization.as_ref());
      drop(frame);
    }
  }
}

fn graphics_unavailable(
  reason: impl std::fmt::Display,
) -> iced::advanced::graphics::core::backend::Error {
  let reason =
    format!("Embedded MPV unavailable: {reason}. Start with --external to use external MPV.");
  if crate::regression::active() {
    crate::regression::unavailable(reason.clone());
  }
  iced::advanced::graphics::core::backend::Error::GraphicsAdapterNotFound {
    backend: "JellyPilot embedded MPV",
    reason: iced::advanced::graphics::core::backend::Reason::RequestFailed(reason),
  }
}

fn unavailable(reason: impl std::fmt::Display) -> iced::advanced::graphics::core::backend::Error {
  let mut error = graphics_unavailable(reason);
  // Host/IPC/configuration errors are not a graphics-capability recovery route.
  if let iced::advanced::graphics::core::backend::Error::GraphicsAdapterNotFound {
    backend, ..
  } = &mut error
  {
    *backend = "JellyPilot MPV host";
  }
  error
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SurfaceSupport {
  format_supported: bool,
  pq_capable: bool,
}

/// Checks whether a newly created surface supports the retained device's
/// presentation format and, on Linux Wayland, 10-bit PQ signaling.
fn evaluate_surface_support(
  is_wayland: bool,
  required_format: wgpu::TextureFormat,
  capabilities: &wgpu::SurfaceCapabilities,
) -> SurfaceSupport {
  let format_supported = capabilities.formats.contains(&required_format);
  let pq_capable = cfg!(target_os = "linux")
    && is_wayland
    && format_supported
    && required_format == wgpu::TextureFormat::Rgb10a2Unorm
    && capabilities.format_capabilities.iter().any(|capability| {
      capability.format == required_format
        && capability
          .color_spaces
          .contains(wgpu::SurfaceColorSpaces::BT2100_PQ)
    });
  SurfaceSupport {
    format_supported,
    pq_capable,
  }
}

fn is_wayland_window(
  window: &(impl iced::window::raw_window_handle::HasWindowHandle + ?Sized),
) -> bool {
  matches!(
    window.window_handle().map(|handle| handle.as_raw()),
    Ok(iced::window::raw_window_handle::RawWindowHandle::Wayland(_))
  )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct HdrDecision {
  surface_hdr: bool,
  published_state: Option<crate::embedded::HdrState>,
  reconfigure: bool,
}

/// Pure display-free HDR target policy evaluated against cached surface PQ support.
fn resolve_hdr(
  selected: bool,
  host_abi: u32,
  pq_capable: bool,
  preference: jellypilot_core::config::HdrOutput,
  hdr_content: bool,
  current_surface_hdr: bool,
) -> HdrDecision {
  // ABI v1 libmpv cannot describe a dynamic target: HDR stays off.
  let chain_hdr10 = host_abi >= 2 && pq_capable;
  let surface_hdr = selected && preference.active(chain_hdr10, hdr_content);
  let published_state = selected.then(|| {
    if surface_hdr {
      crate::embedded::HdrState::Active
    } else if preference.active(true, hdr_content) {
      // Both manual and content-driven requests report an unsupported chain.
      crate::embedded::HdrState::Unavailable
    } else {
      crate::embedded::HdrState::Sdr
    }
  });
  HdrDecision {
    surface_hdr,
    published_state,
    reconfigure: surface_hdr != current_surface_hdr,
  }
}

impl Compositor {
  fn apply_surface_configuration(
    &mut self,
    surface: &mut Surface,
    width: u32,
    height: u32,
    hdr: bool,
  ) {
    let Some(native) = &surface.native else {
      return;
    };
    if width == 0 || height == 0 {
      return;
    }
    surface.size = (width, height);
    (self.integration.configure_surface)(
      &self.context,
      native,
      &wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format: self.context.surface_format(),
        color_space: if hdr {
          wgpu::SurfaceColorSpace::Bt2100Pq
        } else {
          wgpu::SurfaceColorSpace::Auto
        },
        width,
        height,
        present_mode: wgpu::PresentMode::AutoVsync,
        alpha_mode: wgpu::CompositeAlphaMode::Opaque,
        view_formats: Vec::new(),
        desired_maximum_frame_latency: 1,
      },
    );
    surface.hdr = hdr;
  }

  /// Syncs HDR presentation with the setting and cached surface PQ capability.
  /// Updates the observed status for the selected surface even when no swapchain
  /// transition is needed, without reconfiguring unchanged surfaces.
  fn sync_hdr(&mut self, surface: &mut Surface, selected: bool) {
    if surface.size.0 == 0 || surface.size.1 == 0 || surface.native.is_none() {
      return;
    }
    let decision = resolve_hdr(
      selected,
      self.host.abi_version(),
      surface.pq_capable,
      crate::embedded::hdr_output(),
      crate::embedded::hdr_content(),
      surface.hdr,
    );
    if let Some(state) = decision.published_state {
      crate::embedded::set_hdr_state(state);
    }
    if decision.reconfigure {
      crate::embedded::record_hdr_reconfiguration();
      self.apply_surface_configuration(
        surface,
        surface.size.0,
        surface.size.1,
        decision.surface_hdr,
      );
    }
  }
}
impl graphics::Compositor for Compositor {
  type Renderer = Renderer;
  type Surface = Surface;

  async fn new(
    settings: iced::advanced::graphics::core::backend::Settings,
    display: impl compositor::Display + Clone,
    compatible_window: impl compositor::Window + Clone,
    shell: Shell,
  ) -> Result<Self, iced::advanced::graphics::core::backend::Error> {
    emit_startup_stage("compositor-init-enter");
    let options = super::options().ok_or_else(|| unavailable("not selected"))?;
    emit_startup_stage("gpu-instance-enter");
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
      backends: wgpu::Backends::VULKAN,
      ..wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display.clone()))
    });
    let surface = instance
      .create_surface(wgpu::SurfaceTarget::Window(Box::new(compatible_window)))
      .map_err(graphics_unavailable)?;
    emit_startup_stage("gpu-instance-exit");
    emit_startup_stage("gpu-device-enter");
    let context = Arc::new(
      DeviceContext::new(&instance, &surface)
        .await
        .map_err(graphics_unavailable)?,
    );
    emit_startup_stage("gpu-device-exit");
    let surface_format = context.surface_format();
    tracing::info!(?surface_format, "Embedded MPV presentation format selected");
    if surface_format != wgpu::TextureFormat::Rgb10a2Unorm {
      tracing::warn!(
        ?surface_format,
        available_formats = ?context.available_formats(),
        "Embedded MPV uses 8-bit SDR presentation; internal video textures remain 10-bit"
      );
    }
    emit_startup_stage("embedded-engine-enter");
    let engine = (options.engine_factory.create_engine)(
      &context,
      settings
        .antialiasing
        .then_some(graphics::Antialiasing::MSAAx4),
      shell.clone(),
    );
    emit_startup_stage("embedded-engine-exit");
    let wake = shell.clone();
    emit_startup_stage("embedded-host-enter");
    let host = Host::new(
      context.clone(),
      HostOptions {
        libmpv: options.libmpv.clone(),
        baseline: options.baseline.clone(),
        ipc: options.ipc.clone(),
        demuxer_cache_dir: options.demuxer_cache_dir.clone(),
        width: 1,
        height: 1,
        host_abi: options.host_abi,
        extra_args: crate::regression::host_extra_args(),
      },
      move || wake.request_redraw(),
    )
    .map_err(unavailable)?;
    emit_startup_stage("embedded-host-exit");
    if crate::regression::active() {
      crate::regression::host_created(context.adapter().get_info().name, host.abi_version());
    }
    let binding_layout = context.create_bind_group_layout(&video::layout_descriptor());
    let composite = video::Composite::new(context.device(), surface_format);
    let generation = host.frame_generation();
    let binding = host.bind_group(&binding_layout);
    let retired = {
      let mut frame = FRAME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
      (
        frame.binding.replace(binding),
        frame.layout.replace(binding_layout.clone()),
        frame.shell.replace(shell),
      )
    };
    drop(retired);
    // The display owner is transferred once here; surfaces register per window
    // so a rebound inhibitor always targets a live presentation surface.
    crate::embedded::idle::display_changed(display);
    emit_startup_stage("compositor-init-exit");
    Ok(Self {
      host,
      context,
      engine,
      composite,
      instance,
      binding_layout,
      generation,
      integration: options.engine_factory,
      probe: None,
      target_hdr: false,
    })
  }

  fn create_renderer(&self, settings: renderer::Settings) -> Renderer {
    if crate::regression::active() {
      crate::regression::renderer_created();
    }
    Renderer::Primary(iced_wgpu::Renderer::new(self.engine.clone(), settings))
  }

  fn create_surface(&mut self, window: impl compositor::Window + Clone) -> Surface {
    let is_wayland = is_wayland_window(&window);
    let (native, pq_capable) = match self
      .instance
      .create_surface(wgpu::SurfaceTarget::Window(Box::new(window.clone())))
    {
      Ok(surface) => {
        let capabilities = self.context.surface_capabilities(&surface);
        let support =
          evaluate_surface_support(is_wayland, self.context.surface_format(), &capabilities);
        if support.format_supported {
          (Some(surface), support.pq_capable)
        } else {
          tracing::error!(
            required_format = ?self.context.surface_format(),
            available_formats = ?capabilities.formats,
            "Embedded MPV window does not support the renderer's selected presentation format"
          );
          (None, false)
        }
      }
      Err(error) => {
        tracing::error!(%error, "Embedded MPV surface unavailable");
        (None, false)
      }
    };
    let idle_token = crate::embedded::idle::register_surface(window.clone());
    presentation::register(&window, idle_token, native.is_some());
    let surface = Surface {
      native,
      synchronization: self.context.queue_lock(),
      regression: crate::regression::active(),
      idle_token,
      pq_capable,
      hdr: false,
      size: (0, 0),
      ui_target: None,
    };
    if surface.regression {
      crate::regression::surface_created(is_wayland);
    }
    surface
  }

  fn configure_surface(&mut self, surface: &mut Surface, width: u32, height: u32) {
    if surface.native.is_none() || width == 0 || height == 0 {
      return;
    }
    let selected = presentation::selection(surface.idle_token).0;
    let decision = resolve_hdr(
      selected,
      self.host.abi_version(),
      surface.pq_capable,
      crate::embedded::hdr_output(),
      crate::embedded::hdr_content(),
      surface.hdr,
    );
    self.apply_surface_configuration(surface, width, height, decision.surface_hdr);
  }

  fn information(&self) -> compositor::Information {
    compositor::Information {
      adapter: self.context.adapter().get_info().name,
      backend: format!(
        "Vulkan · embedded MPV ABI {} · {:?} {}",
        self.host.abi_version(),
        self.context.surface_format(),
        match crate::embedded::hdr_state() {
          crate::embedded::HdrState::Active => "HDR10 PQ",
          crate::embedded::HdrState::Unavailable => "SDR · HDR10 unavailable",
          crate::embedded::HdrState::Sdr => "SDR",
        }
      ),
    }
  }

  fn present(
    &mut self,
    renderer: &mut Renderer,
    surface: &mut Surface,
    viewport: &Viewport,
    background: Color,
    on_pre_present: impl FnOnce(),
  ) -> Result<(), compositor::SurfaceError> {
    let Renderer::Primary(renderer) = renderer else {
      tracing::error!("Embedded MPV refuses a software fallback renderer");
      return Err(compositor::SurfaceError::Other);
    };
    if surface.native.is_none() {
      presentation::status(surface.idle_token, PresentationStatus::Failed);
      return Err(compositor::SurfaceError::Other);
    }
    let (selected, epoch) = presentation::selection(surface.idle_token);
    self.sync_hdr(surface, selected);
    let size = {
      let mut frame = FRAME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
      frame.select(epoch);
      frame.presenting = selected;
      frame.size
    };
    let mut copied = false;
    if selected {
      // Only the selected surface can change the retained host's target.
      // Surface configuration alone (including a browse-window resize) cannot.
      if self.target_hdr != surface.hdr {
        self.target_hdr = surface.hdr;
        self.host.set_target_color(if surface.hdr {
          TargetColor::HDR10
        } else {
          TargetColor::SDR
        });
        self.host.request_redraw().map_err(|error| {
          presentation::status(surface.idle_token, PresentationStatus::Failed);
          tracing::error!(%error, "Embedded MPV target redraw failed");
          compositor::SurfaceError::Other
        })?;
        tracing::info!(
          hdr = surface.hdr,
          "Embedded MPV presentation color space switched"
        );
      }
      // Bounds are published only by a current-epoch video widget on this
      // surface; stale main-window primitives cannot resize the PiP host.
      if let Some(size) = size {
        self.host.resize(size.0, size.1).map_err(|error| {
          presentation::status(surface.idle_token, PresentationStatus::Failed);
          tracing::error!(%error, "Embedded MPV resize failed");
          compositor::SurfaceError::Other
        })?;
      }
      self.host.retry_if_capacity().map_err(|error| {
        presentation::status(surface.idle_token, PresentationStatus::Failed);
        tracing::error!(%error, "Embedded MPV redraw failed");
        compositor::SurfaceError::Other
      })?;
      copied = self
        .host
        .copy_ready()
        .map_err(|error| {
          presentation::status(surface.idle_token, PresentationStatus::Failed);
          tracing::error!(%error, "Embedded MPV frame synchronization failed");
          compositor::SurfaceError::Other
        })?
        .is_some();
      if self.host.frame_generation() != self.generation {
        self.generation = self.host.frame_generation();
        let binding = self.host.bind_group(&self.binding_layout);
        let retired = FRAME
          .lock()
          .unwrap_or_else(std::sync::PoisonError::into_inner)
          .binding
          .replace(binding);
        drop(retired);
      }
    }
    let lock = self.context.queue_lock();
    // Native Vulkan swapchain acquisition synchronizes on this exclusively-owned
    // surface's swapchain, semaphore, and fence without touching VkQueue. Keep it
    // outside QueueLock so blocking WSI waits never starve mpv queue submissions.
    let mut acquired = {
      let Some(native) = surface.native.as_mut() else {
        return Err(compositor::SurfaceError::Other);
      };
      match native.get_current_texture() {
        // A supported 10-bit swapchain can remain suboptimal on an 8-bit desktop.
        // Its image is valid; rejecting it forever prevents any video presentation.
        wgpu::CurrentSurfaceTexture::Success(frame)
        | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => AcquiredFrame {
          frame: Some(frame),
          synchronization: lock.clone(),
        },
        wgpu::CurrentSurfaceTexture::Outdated => return Err(compositor::SurfaceError::Outdated),
        wgpu::CurrentSurfaceTexture::Timeout => return Err(compositor::SurfaceError::Timeout),
        wgpu::CurrentSurfaceTexture::Occluded => return Err(compositor::SurfaceError::Occluded),
        wgpu::CurrentSurfaceTexture::Lost => {
          presentation::status(surface.idle_token, PresentationStatus::Preparing);
          return Err(compositor::SurfaceError::Lost);
        }
        wgpu::CurrentSurfaceTexture::Validation => {
          presentation::status(surface.idle_token, PresentationStatus::Failed);
          return Err(compositor::SurfaceError::Other);
        }
      }
    };
    if selected {
      let mut shared = FRAME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
      shared.hdr = surface.hdr;
      shared.valid = self.host.has_current_frame();
    }
    let mut scene_binding = None;
    if let Some(frame) = &acquired.frame {
      if self.context.render_format() != self.context.surface_format() {
        let (view, binding) = surface.ui_view(&self.context, &self.composite);
        // The float scene preserves video headroom through iced's ordinary
        // stacking, gamma-domain blending and backdrop effects.
        renderer.present(
          Some(background),
          self.context.render_format(),
          view,
          viewport,
        );
        scene_binding = Some(binding.clone());
      } else {
        let view = frame.texture.create_view(&Default::default());
        // Renderer owns the submit guard; an outer guard here would deadlock.
        renderer.present(
          Some(background),
          self.context.surface_format(),
          &view,
          viewport,
        );
      }
    }
    let composite_commands = match (&acquired.frame, &scene_binding) {
      (Some(frame), Some(binding)) => {
        let view = frame.texture.create_view(&Default::default());
        Some(
          self
            .composite
            .encode(&self.context, &view, binding, surface.hdr),
        )
      }
      _ => None,
    };
    on_pre_present();
    if let Some(frame) = acquired.frame.take() {
      self.context.submit_and_present(composite_commands, frame);
    }
    if selected {
      presentation::status(
        surface.idle_token,
        if size.is_some() && self.host.has_current_frame() {
          PresentationStatus::Ready
        } else {
          PresentationStatus::Preparing
        },
      );
    }
    if crate::regression::active() {
      crate::regression::tray_presented();
      if selected && crate::regression::gpu() {
        if self.probe.is_none() {
          match crate::regression::Probe::new() {
            Ok(probe) => self.probe = Some(probe),
            Err(error) => crate::regression::fail(error),
          }
        }
        if let Some(probe) = self.probe.as_mut() {
          if let Err(error) = probe.present(renderer, viewport, background, copied, self.generation)
          {
            crate::regression::fail(error);
          }
        }
      }
    }
    Ok(())
  }

  fn screenshot(
    &mut self,
    renderer: &mut Renderer,
    viewport: &Viewport,
    background: Color,
  ) -> Vec<u8> {
    match renderer {
      Renderer::Primary(renderer) => renderer.screenshot(viewport, background),
      Renderer::Secondary(_) => unreachable!("embedded compositor only creates GPU renderers"),
    }
  }
}

impl Drop for Compositor {
  fn drop(&mut self) {
    presentation::shutdown();
    crate::embedded::idle::shutdown();
    let retired = {
      let mut frame = FRAME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
      (
        frame.binding.take(),
        frame.layout.take(),
        frame.shell.take(),
      )
    };
    drop(retired);
    if crate::regression::active() {
      crate::regression::compositor_dropped();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::{evaluate_surface_support, resolve_hdr, HdrDecision, SurfaceSupport};
  use crate::embedded::HdrState;
  use iced_wgpu::wgpu::{
    CompositeAlphaMode, PresentMode, SurfaceCapabilities, SurfaceColorSpaces,
    SurfaceFormatCapabilities, TextureFormat, TextureUsages,
  };
  use jellypilot_core::config::HdrOutput;

  fn capabilities(
    formats: &[TextureFormat],
    pq_format: Option<TextureFormat>,
  ) -> SurfaceCapabilities {
    SurfaceCapabilities {
      formats: formats.to_vec(),
      present_modes: vec![PresentMode::Fifo],
      alpha_modes: vec![CompositeAlphaMode::Opaque],
      usages: TextureUsages::RENDER_ATTACHMENT,
      format_capabilities: formats
        .iter()
        .copied()
        .map(|format| SurfaceFormatCapabilities {
          format,
          color_spaces: if pq_format == Some(format) {
            SurfaceColorSpaces::SRGB | SurfaceColorSpaces::BT2100_PQ
          } else {
            SurfaceColorSpaces::SRGB
          },
        })
        .collect(),
    }
  }

  #[test]
  fn surface_support_requires_wayland_ten_bit_and_pq_color_space() {
    let pq_caps = capabilities(
      &[TextureFormat::Rgb10a2Unorm, TextureFormat::Bgra8Unorm],
      Some(TextureFormat::Rgb10a2Unorm),
    );
    assert_eq!(
      evaluate_surface_support(true, TextureFormat::Rgb10a2Unorm, &pq_caps),
      SurfaceSupport {
        format_supported: true,
        pq_capable: cfg!(target_os = "linux"),
      }
    );
    assert_eq!(
      evaluate_surface_support(false, TextureFormat::Rgb10a2Unorm, &pq_caps),
      SurfaceSupport {
        format_supported: true,
        pq_capable: false,
      }
    );
    assert_eq!(
      evaluate_surface_support(true, TextureFormat::Bgra8Unorm, &pq_caps),
      SurfaceSupport {
        format_supported: true,
        pq_capable: false,
      }
    );

    let sdr_only = capabilities(&[TextureFormat::Bgra8Unorm], None);
    assert_eq!(
      evaluate_surface_support(true, TextureFormat::Rgb10a2Unorm, &sdr_only),
      SurfaceSupport {
        format_supported: false,
        pq_capable: false,
      }
    );
  }

  #[test]
  fn steady_redraws_do_not_reconfigure_unchanged_sdr_or_hdr_surfaces() {
    assert_eq!(
      resolve_hdr(true, 2, true, HdrOutput::Auto, false, false),
      HdrDecision {
        surface_hdr: false,
        published_state: Some(HdrState::Sdr),
        reconfigure: false,
      }
    );
    assert_eq!(
      resolve_hdr(true, 2, true, HdrOutput::Auto, true, true),
      HdrDecision {
        surface_hdr: true,
        published_state: Some(HdrState::Active),
        reconfigure: false,
      }
    );
    assert_eq!(
      resolve_hdr(true, 2, false, HdrOutput::On, false, false),
      HdrDecision {
        surface_hdr: false,
        published_state: Some(HdrState::Unavailable),
        reconfigure: false,
      }
    );
  }

  #[test]
  fn content_setting_abi_and_selection_transitions_reconfigure_once_and_protect_pip_status() {
    // Auto enters HDR when PQ/HLG content starts and returns to SDR when content stops.
    assert_eq!(
      resolve_hdr(true, 2, true, HdrOutput::Auto, true, false),
      HdrDecision {
        surface_hdr: true,
        published_state: Some(HdrState::Active),
        reconfigure: true,
      }
    );
    assert_eq!(
      resolve_hdr(true, 2, true, HdrOutput::Auto, false, true),
      HdrDecision {
        surface_hdr: false,
        published_state: Some(HdrState::Sdr),
        reconfigure: true,
      }
    );
    // ABI v1 cannot signal dynamic target color even on a PQ-capable surface.
    assert_eq!(
      resolve_hdr(true, 1, true, HdrOutput::On, true, false),
      HdrDecision {
        surface_hdr: false,
        published_state: Some(HdrState::Unavailable),
        reconfigure: false,
      }
    );
    // Unselected browse window drops back to SDR on PiP handoff without overwriting HDR_STATE.
    assert_eq!(
      resolve_hdr(false, 2, true, HdrOutput::On, true, true),
      HdrDecision {
        surface_hdr: false,
        published_state: None,
        reconfigure: true,
      }
    );
  }
}
