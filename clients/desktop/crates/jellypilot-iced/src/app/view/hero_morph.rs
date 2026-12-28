//! GPU liquid fBm morph + ambient Gaussian blur backdrop.
//!
//! Mounted as a fixed full-window background layer in `shell.rs` (outside any
//! `Scrollable`, so `bounds.y` is always 0 and never triggers negative Vulkan
//! viewports on scroll). Preserves previous texture state across `None` frames
//! so the 1.05s liquid morph always plays when switching hero items or pages.

use std::time::{Duration, Instant};

use iced::advanced::graphics::Viewport;
use iced::advanced::image as raw_image;
use iced::widget::Widget as _;
use iced::widget::{image, shader};
use iced::{mouse, Element, Event, Fill, Rectangle};
use iced_wgpu::{primitive, wgpu};
use jellypilot_ui::tokens::TOKENS;
use jellypilot_ui::widgets::motion;

use super::super::message::Message;

const MORPH_DURATION: Duration = Duration::from_millis(1050);

/// Renders the fixed full-window backdrop with a GPU liquid fBm melt
/// transition and optional ambient poster blur.
pub(crate) fn backdrop(
  handle: Option<image::Handle>,
  blur_amount: f32,
  home_mode: bool,
) -> Element<'static, Message> {
  shader(HeroMorph {
    handle: handle.filter(|h| matches!(h, image::Handle::Rgba { .. })),
    blur_amount,
    home_mode,
  })
  .width(Fill)
  .height(Fill)
  .boxed()
}

struct HeroMorph {
  handle: Option<image::Handle>,
  blur_amount: f32,
  home_mode: bool,
}

pub(crate) struct State {
  current: Option<image::Handle>,
  next: Option<image::Handle>,
  started: Option<Instant>,
  progress: f32,
  origin: Instant,
}

impl Default for State {
  fn default() -> Self {
    Self {
      current: None,
      next: None,
      started: None,
      progress: 1.0,
      origin: Instant::now(),
    }
  }
}

impl shader::Program<Message> for HeroMorph {
  type State = State;
  type Primitive = MorphPrimitive;

  fn update(
    &self,
    state: &mut State,
    event: &Event,
    _bounds: Rectangle,
    _cursor: mouse::Cursor,
  ) -> Option<shader::Action<Message>> {
    if let Some(incoming) = &self.handle {
      let incoming_id = incoming.id();
      let active_target_id = state
        .next
        .as_ref()
        .or(state.current.as_ref())
        .map(image::Handle::id);

      if active_target_id != Some(incoming_id) {
        if state.current.is_none() || !motion::enabled() {
          state.current = Some(incoming.clone());
          state.next = Some(incoming.clone());
          state.progress = 1.0;
          state.started = None;
        } else {
          if let Some(prev_next) = state.next.take() {
            state.current = Some(prev_next);
          }
          state.next = Some(incoming.clone());
          state.progress = 0.0;
          state.started = Some(Instant::now());
          return Some(shader::Action::request_redraw());
        }
      }
    }

    if let (Some(started), Event::Window(iced::window::Event::RedrawRequested(now))) =
      (state.started, event)
    {
      if !motion::enabled() {
        state.current = state.next.clone();
        state.progress = 1.0;
        state.started = None;
      } else {
        let elapsed =
          now.saturating_duration_since(started).as_secs_f32() / MORPH_DURATION.as_secs_f32();
        state.progress = TOKENS.easings.standard.sample(elapsed);
        if elapsed >= 1.0 {
          state.current = state.next.clone();
          state.progress = 1.0;
          state.started = None;
        } else {
          return Some(shader::Action::request_redraw());
        }
      }
    }

    None
  }

  fn draw(&self, state: &State, _cursor: mouse::Cursor, _bounds: Rectangle) -> MorphPrimitive {
    let current = state.current.clone().or_else(|| self.handle.clone());
    let next = state.next.clone().or_else(|| current.clone());
    MorphPrimitive {
      current,
      next,
      progress: state.progress,
      time: state.origin.elapsed().as_secs_f32(),
      blur_amount: self.blur_amount,
      home_mode: if self.home_mode { 1.0 } else { 0.0 },
    }
  }
}

#[derive(Debug)]
pub(crate) struct MorphPrimitive {
  current: Option<image::Handle>,
  next: Option<image::Handle>,
  progress: f32,
  time: f32,
  blur_amount: f32,
  home_mode: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Uniforms {
  resolution: [f32; 2],
  current_size: [f32; 2],
  next_size: [f32; 2],
  progress: f32,
  intensity: f32,
  scale: f32,
  drift: f32,
  time: f32,
  aberration: f32,
  blur_amount: f32,
  home_mode: f32,
}

impl Uniforms {
  fn as_bytes(&self) -> [u8; 56] {
    let values = [
      self.resolution[0],
      self.resolution[1],
      self.current_size[0],
      self.current_size[1],
      self.next_size[0],
      self.next_size[1],
      self.progress,
      self.intensity,
      self.scale,
      self.drift,
      self.time,
      self.aberration,
      self.blur_amount,
      self.home_mode,
    ];
    let mut out = [0u8; 56];
    for (i, v) in values.into_iter().enumerate() {
      out[i * 4..(i + 1) * 4].copy_from_slice(&v.to_ne_bytes());
    }
    out
  }
}

struct CachedTexture {
  id: raw_image::Id,
  size: [f32; 2],
  view: wgpu::TextureView,
  blur_view: wgpu::TextureView,
}

pub(crate) struct Pipeline {
  render: wgpu::RenderPipeline,
  bind_group_layout: wgpu::BindGroupLayout,
  sampler: wgpu::Sampler,
  uniform_buffer: wgpu::Buffer,
  current_tex: Option<CachedTexture>,
  next_tex: Option<CachedTexture>,
  bind_group: Option<wgpu::BindGroup>,
  bound_ids: Option<(raw_image::Id, raw_image::Id)>,
}

impl primitive::Pipeline for Pipeline {
  fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
      label: Some("hero morph bind group layout"),
      entries: &[
        wgpu::BindGroupLayoutEntry {
          binding: 0,
          visibility: wgpu::ShaderStages::FRAGMENT,
          ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
          },
          count: None,
        },
        wgpu::BindGroupLayoutEntry {
          binding: 1,
          visibility: wgpu::ShaderStages::FRAGMENT,
          ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
          count: None,
        },
        wgpu::BindGroupLayoutEntry {
          binding: 2,
          visibility: wgpu::ShaderStages::FRAGMENT,
          ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
          },
          count: None,
        },
        wgpu::BindGroupLayoutEntry {
          binding: 3,
          visibility: wgpu::ShaderStages::FRAGMENT,
          ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
          },
          count: None,
        },
        wgpu::BindGroupLayoutEntry {
          binding: 4,
          visibility: wgpu::ShaderStages::FRAGMENT,
          ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
          },
          count: None,
        },
        wgpu::BindGroupLayoutEntry {
          binding: 5,
          visibility: wgpu::ShaderStages::FRAGMENT,
          ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
          },
          count: None,
        },
      ],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
      label: Some("hero morph pipeline layout"),
      bind_group_layouts: &[Some(&bind_group_layout)],
      immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::include_wgsl!("hero_morph.wgsl"));
    let render = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
      label: Some("hero morph pipeline"),
      layout: Some(&layout),
      vertex: wgpu::VertexState {
        module: &shader,
        entry_point: Some("vertex_main"),
        buffers: &[],
        compilation_options: Default::default(),
      },
      fragment: Some(wgpu::FragmentState {
        module: &shader,
        entry_point: Some("fragment_main"),
        targets: &[Some(wgpu::ColorTargetState {
          format,
          blend: None,
          write_mask: wgpu::ColorWrites::ALL,
        })],
        compilation_options: Default::default(),
      }),
      primitive: Default::default(),
      depth_stencil: None,
      multisample: Default::default(),
      multiview_mask: None,
      cache: None,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
      label: Some("hero morph sampler"),
      address_mode_u: wgpu::AddressMode::ClampToEdge,
      address_mode_v: wgpu::AddressMode::ClampToEdge,
      mag_filter: wgpu::FilterMode::Linear,
      min_filter: wgpu::FilterMode::Linear,
      ..Default::default()
    });
    let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
      label: Some("hero morph uniforms"),
      size: 64,
      usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
      mapped_at_creation: false,
    });
    Self {
      render,
      bind_group_layout,
      sampler,
      uniform_buffer,
      current_tex: None,
      next_tex: None,
      bind_group: None,
      bound_ids: None,
    }
  }
}

fn upload_rgba(
  device: &wgpu::Device,
  queue: &wgpu::Queue,
  handle: &image::Handle,
) -> Option<CachedTexture> {
  let image::Handle::Rgba {
    id,
    width,
    height,
    pixels,
  } = handle
  else {
    return None;
  };
  if *width == 0 || *height == 0 {
    return None;
  }
  let texture = device.create_texture(&wgpu::TextureDescriptor {
    label: Some("hero morph backdrop"),
    size: wgpu::Extent3d {
      width: *width,
      height: *height,
      depth_or_array_layers: 1,
    },
    mip_level_count: 1,
    sample_count: 1,
    dimension: wgpu::TextureDimension::D2,
    format: wgpu::TextureFormat::Rgba8Unorm,
    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    view_formats: &[],
  });
  queue.write_texture(
    wgpu::TexelCopyTextureInfo {
      texture: &texture,
      mip_level: 0,
      origin: wgpu::Origin3d::ZERO,
      aspect: wgpu::TextureAspect::All,
    },
    pixels,
    wgpu::TexelCopyBufferLayout {
      offset: 0,
      bytes_per_row: Some(4 * *width),
      rows_per_image: Some(*height),
    },
    wgpu::Extent3d {
      width: *width,
      height: *height,
      depth_or_array_layers: 1,
    },
  );
  let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

  // Build a creamy, artifact-free 48x27 separable-Gaussian-blurred ambient
  // texture once per image change (<0.2ms CPU) so bilinear GPU sampling gives
  // a true frosted-glass color wash with zero ghosting rings.
  const BW: usize = 48;
  const BH: usize = 27;
  let sw = *width as usize;
  let sh = *height as usize;
  let mut grid = vec![[0.0_f32; 3]; BW * BH];
  for by in 0..BH {
    let y0 = by * sh / BH;
    let y1 = ((by + 1) * sh / BH).max(y0 + 1).min(sh);
    for bx in 0..BW {
      let x0 = bx * sw / BW;
      let x1 = ((bx + 1) * sw / BW).max(x0 + 1).min(sw);
      let mut acc = [0.0_f32; 3];
      let mut count = 0.0_f32;
      let step_y = ((y1 - y0) / 4).max(1);
      let step_x = ((x1 - x0) / 4).max(1);
      let mut y = y0;
      while y < y1 {
        let mut x = x0;
        while x < x1 {
          let idx = (y * sw + x) * 4;
          if idx + 2 < pixels.len() {
            acc[0] += f32::from(pixels[idx]);
            acc[1] += f32::from(pixels[idx + 1]);
            acc[2] += f32::from(pixels[idx + 2]);
            count += 1.0;
          }
          x += step_x;
        }
        y += step_y;
      }
      if count > 0.0 {
        grid[by * BW + bx] = [acc[0] / count, acc[1] / count, acc[2] / count];
      }
    }
  }
  // 3 passes of 5-tap separable Gaussian blur -> ultra-smooth, zero ghosting.
  const KERNEL: [f32; 5] = [0.0625, 0.25, 0.375, 0.25, 0.0625];
  let mut tmp = vec![[0.0_f32; 3]; BW * BH];
  for _ in 0..3 {
    for y in 0..BH {
      for x in 0..BW {
        let mut c = [0.0_f32; 3];
        for (k, &w) in KERNEL.iter().enumerate() {
          let sx = (x as isize + k as isize - 2).clamp(0, (BW - 1) as isize) as usize;
          let p = grid[y * BW + sx];
          c[0] += p[0] * w;
          c[1] += p[1] * w;
          c[2] += p[2] * w;
        }
        tmp[y * BW + x] = c;
      }
    }
    for y in 0..BH {
      for x in 0..BW {
        let mut c = [0.0_f32; 3];
        for (k, &w) in KERNEL.iter().enumerate() {
          let sy = (y as isize + k as isize - 2).clamp(0, (BH - 1) as isize) as usize;
          let p = tmp[sy * BW + x];
          c[0] += p[0] * w;
          c[1] += p[1] * w;
          c[2] += p[2] * w;
        }
        grid[y * BW + x] = c;
      }
    }
  }
  let mut blur_bytes = Vec::with_capacity(BW * BH * 4);
  for p in &grid {
    blur_bytes.push(p[0].clamp(0.0, 255.0) as u8);
    blur_bytes.push(p[1].clamp(0.0, 255.0) as u8);
    blur_bytes.push(p[2].clamp(0.0, 255.0) as u8);
    blur_bytes.push(255);
  }
  let blur_texture = device.create_texture(&wgpu::TextureDescriptor {
    label: Some("hero morph ambient blur"),
    size: wgpu::Extent3d {
      width: BW as u32,
      height: BH as u32,
      depth_or_array_layers: 1,
    },
    mip_level_count: 1,
    sample_count: 1,
    dimension: wgpu::TextureDimension::D2,
    format: wgpu::TextureFormat::Rgba8Unorm,
    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    view_formats: &[],
  });
  queue.write_texture(
    wgpu::TexelCopyTextureInfo {
      texture: &blur_texture,
      mip_level: 0,
      origin: wgpu::Origin3d::ZERO,
      aspect: wgpu::TextureAspect::All,
    },
    &blur_bytes,
    wgpu::TexelCopyBufferLayout {
      offset: 0,
      bytes_per_row: Some(4 * BW as u32),
      rows_per_image: Some(BH as u32),
    },
    wgpu::Extent3d {
      width: BW as u32,
      height: BH as u32,
      depth_or_array_layers: 1,
    },
  );
  let blur_view = blur_texture.create_view(&wgpu::TextureViewDescriptor::default());

  Some(CachedTexture {
    id: *id,
    size: [*width as f32, *height as f32],
    view,
    blur_view,
  })
}

impl primitive::Primitive for MorphPrimitive {
  type Pipeline = Pipeline;

  fn prepare(
    &self,
    pipeline: &mut Pipeline,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bounds: &Rectangle,
    viewport: &Viewport,
  ) {
    let (Some(curr_handle), Some(next_handle)) = (&self.current, &self.next) else {
      pipeline.bind_group = None;
      return;
    };
    let curr_id = curr_handle.id();
    let next_id = next_handle.id();

    if pipeline.current_tex.as_ref().map(|t| t.id) != Some(curr_id) {
      if pipeline.next_tex.as_ref().map(|t| t.id) == Some(curr_id) {
        pipeline.current_tex = pipeline.next_tex.take();
      } else {
        pipeline.current_tex = upload_rgba(device, queue, curr_handle);
      }
    }
    if curr_id == next_id {
      // Morph at rest: free the second texture slot instead of uploading a
      // duplicate full-resolution GPU texture and running a second blur pass.
      pipeline.next_tex = None;
    } else if pipeline.next_tex.as_ref().map(|t| t.id) != Some(next_id) {
      pipeline.next_tex = upload_rgba(device, queue, next_handle);
    }

    let Some(curr) = &pipeline.current_tex else {
      pipeline.bind_group = None;
      return;
    };
    let next = if curr_id == next_id {
      curr
    } else {
      let Some(next) = &pipeline.next_tex else {
        pipeline.bind_group = None;
        return;
      };
      next
    };

    if pipeline.bound_ids != Some((curr.id, next.id)) {
      pipeline.bind_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("hero morph bind group"),
        layout: &pipeline.bind_group_layout,
        entries: &[
          wgpu::BindGroupEntry {
            binding: 0,
            resource: pipeline.uniform_buffer.as_entire_binding(),
          },
          wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
          },
          wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::TextureView(&curr.view),
          },
          wgpu::BindGroupEntry {
            binding: 3,
            resource: wgpu::BindingResource::TextureView(&next.view),
          },
          wgpu::BindGroupEntry {
            binding: 4,
            resource: wgpu::BindingResource::TextureView(&curr.blur_view),
          },
          wgpu::BindGroupEntry {
            binding: 5,
            resource: wgpu::BindingResource::TextureView(&next.blur_view),
          },
        ],
      }));
      pipeline.bound_ids = Some((curr.id, next.id));
    }

    let scale = viewport.scale_factor();
    let uniforms = Uniforms {
      resolution: [
        (bounds.width * scale).max(1.0),
        (bounds.height * scale).max(1.0),
      ],
      current_size: curr.size,
      next_size: next.size,
      progress: self.progress,
      intensity: 1.0,
      scale: 2.4,
      drift: 0.6,
      time: self.time,
      aberration: 0.25,
      blur_amount: self.blur_amount,
      home_mode: self.home_mode,
    };
    queue.write_buffer(&pipeline.uniform_buffer, 0, &uniforms.as_bytes());
  }

  fn draw(&self, pipeline: &Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
    let Some(bind_group) = &pipeline.bind_group else {
      return false;
    };
    pass.set_pipeline(&pipeline.render);
    pass.set_bind_group(0, bind_group, &[]);
    pass.draw(0..3, 0..1);
    true
  }
}
