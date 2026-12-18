struct Uniforms {
  resolution: vec2<f32>,
  current_size: vec2<f32>,
  next_size: vec2<f32>,
  progress: f32,
  intensity: f32,
  scale: f32,
  drift: f32,
  time: f32,
  aberration: f32,
  blur_amount: f32,
  home_mode: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var tex_sampler: sampler;
@group(0) @binding(2) var t_current: texture_2d<f32>;
@group(0) @binding(3) var t_next: texture_2d<f32>;
@group(0) @binding(4) var t_current_blur: texture_2d<f32>;
@group(0) @binding(5) var t_next_blur: texture_2d<f32>;

struct VertexOutput {
  @builtin(position) position: vec4<f32>,
  @location(0) uv: vec2<f32>,
};

const PI: f32 = 3.14159265359;

@vertex
fn vertex_main(@builtin(vertex_index) index: u32) -> VertexOutput {
  let positions = array<vec2<f32>, 3>(
    vec2<f32>(-1.0, -1.0),
    vec2<f32>(3.0, -1.0),
    vec2<f32>(-1.0, 3.0),
  );
  let pos = positions[index];
  var out: VertexOutput;
  out.position = vec4<f32>(pos, 0.0, 1.0);
  out.uv = vec2<f32>(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
  return out;
}

fn hash21(p_in: vec2<f32>) -> f32 {
  var p3 = fract(vec3<f32>(p_in.x, p_in.y, p_in.x) * 0.1031);
  p3 = p3 + vec3<f32>(dot(p3, vec3<f32>(p3.y, p3.z, p3.x) + vec3<f32>(33.33)));
  return fract((p3.x + p3.y) * p3.z);
}

fn noise(p: vec2<f32>) -> f32 {
  let i = floor(p);
  let f = fract(p);
  let u_f = f * f * (3.0 - 2.0 * f);
  let a = hash21(i);
  let b = hash21(i + vec2<f32>(1.0, 0.0));
  let c = hash21(i + vec2<f32>(0.0, 1.0));
  let d = hash21(i + vec2<f32>(1.0, 1.0));
  return mix(mix(a, b, u_f.x), mix(c, d, u_f.x), u_f.y);
}

fn fbm(p_in: vec2<f32>) -> f32 {
  var p = p_in;
  var v: f32 = 0.0;
  var a: f32 = 0.5;
  for (var i: i32 = 0; i < 4; i = i + 1) {
    v = v + a * noise(p);
    p = p * 2.0;
    a = a * 0.5;
  }
  return v;
}

fn cover_uv(uv: vec2<f32>, res: vec2<f32>, img: vec2<f32>) -> vec2<f32> {
  let r_a = res.x / max(res.y, 1.0);
  let i_a = img.x / max(img.y, 1.0);
  var s = vec2<f32>(1.0, 1.0);
  let ratio = r_a / max(i_a, 0.0001);
  if ratio > 1.0 {
    s.y = 1.0 / ratio;
  } else {
    s.x = ratio;
  }
  return clamp((uv - vec2<f32>(0.5)) * s + vec2<f32>(0.5), vec2<f32>(0.0), vec2<f32>(1.0));
}

fn saturate_color(c: vec3<f32>, amount: f32) -> vec3<f32> {
  let luma = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
  return clamp(mix(vec3<f32>(luma), c, amount), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fragment_main(input: VertexOutput) -> @location(0) vec4<f32> {
  let p = clamp(u.progress, 0.0, 1.0);
  var uv = input.uv;

  // On Home, keep the top ~55% sharp and smoothly melt into the true Gaussian-
  // blurred ambient backdrop from 54% to 80% with zero hard seam.
  let vertical_blur = smoothstep(0.54, 0.80, input.uv.y);
  let blur_mix = clamp(max(u.blur_amount, u.home_mode * vertical_blur), 0.0, 1.0);

  var col_sharp: vec3<f32>;
  var col_blur: vec3<f32>;

  if p <= 0.0001 {
    let sc = cover_uv(uv, u.resolution, u.current_size);
    col_sharp = textureSample(t_current, tex_sampler, sc).rgb;
    col_blur = textureSample(t_current_blur, tex_sampler, sc).rgb;
  } else if p >= 0.9999 {
    let sn = cover_uv(uv, u.resolution, u.next_size);
    col_sharp = textureSample(t_next, tex_sampler, sn).rgb;
    col_blur = textureSample(t_next_blur, tex_sampler, sn).rgb;
  } else {
    let env = sin(p * PI);
    uv = uv + vec2<f32>(
      sin(u.time * 0.25 + uv.y * 4.0),
      cos(u.time * 0.22 + uv.x * 4.0),
    ) * u.drift * 0.008;
    uv = (uv - vec2<f32>(0.5)) * (1.0 - u.drift * 0.02 * sin(u.time * 0.4)) + vec2<f32>(0.5);

    // Liquid melt transition: 4-octave fBm noise warp + smoothstep mask.
    let nn = fbm(uv * u.scale + vec2<f32>(u.time * 0.03));
    let warp = fbm(uv * u.scale * 1.7 - vec2<f32>(u.time * 0.02));
    let g = vec2<f32>(nn, warp) - vec2<f32>(0.5);
    let uv_c = uv + g * u.intensity * 0.5 * p;
    let uv_n = uv - g * u.intensity * 0.5 * (1.0 - p);
    let m = smoothstep(nn - 0.15, nn + 0.15, p);

    let sc = cover_uv(uv_c, u.resolution, u.current_size);
    let sn = cover_uv(uv_n, u.resolution, u.next_size);

    let ca = u.aberration * env * 0.02;
    let col_c = vec3<f32>(
      textureSample(t_current, tex_sampler, clamp(sc + vec2<f32>(ca, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).r,
      textureSample(t_current, tex_sampler, sc).g,
      textureSample(t_current, tex_sampler, clamp(sc - vec2<f32>(ca, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).b,
    );
    let col_n = vec3<f32>(
      textureSample(t_next, tex_sampler, clamp(sn + vec2<f32>(ca, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).r,
      textureSample(t_next, tex_sampler, sn).g,
      textureSample(t_next, tex_sampler, clamp(sn - vec2<f32>(ca, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).b,
    );
    col_sharp = mix(col_c, col_n, m);
    col_blur = mix(
      textureSample(t_current_blur, tex_sampler, sc).rgb,
      textureSample(t_next_blur, tex_sampler, sn).rgb,
      m,
    );
  }

  // Subtle saturation boost on the smooth blurred ambient wash (like CSS blur + saturate).
  let ambient = saturate_color(col_blur, 1.25) * 0.42;
  var col = mix(col_sharp, ambient, blur_mix);

  // Subtle left-side readability gradient on Home so left-aligned Hero controls
  // remain legible over bright scenes without adding any hard edges.
  let left_scrim = u.home_mode * (1.0 - smoothstep(0.0, 0.52, input.uv.x)) * smoothstep(0.28, 0.68, input.uv.y);
  col = col * (1.0 - left_scrim * 0.42);

  let vig = smoothstep(1.38, 0.35, length(input.uv - vec2<f32>(0.5)));
  col = mix(col, vec3<f32>(0.0), (1.0 - vig) * 0.16);
  return vec4<f32>(col, 1.0);
}
