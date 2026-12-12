//!PARAM gain
//!TYPE DYNAMIC float
//!MINIMUM 0.2
//!MAXIMUM 1.0
1.0

//!PARAM view_w
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM view_h
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM top_fade
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM bottom_fade
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM side_fade
//!TYPE DYNAMIC float
//!MINIMUM -65536
//!MAXIMUM 65536
0

//!HOOK OUTPUT
//!BIND HOOKED
//!WHEN view_w !
//!DESC JellyPilot picture dim
vec4 hook() {
    vec4 color = HOOKED_tex(HOOKED_pos);
    color.rgb *= gain;
    return color;
}

//!HOOK OUTPUT
//!BIND HOOKED
//!SAVE JP_SMALL
//!WIDTH HOOKED.w 4 / 0.5 +
//!HEIGHT HOOKED.h 4 / 0.5 +
//!WHEN view_w
//!DESC JellyPilot backdrop prefilter
vec4 hook() {
    // Four bilinear taps cover a 4x4 area before the wider low-resolution passes.
    vec2 d = HOOKED_pt;
    vec2 p = HOOKED_pos;
    return 0.25 * (HOOKED_tex(p + d) + HOOKED_tex(p - d)
                 + HOOKED_tex(p + vec2(d.x, -d.y)) + HOOKED_tex(p - vec2(d.x, -d.y)));
}

//!HOOK OUTPUT
//!BIND JP_SMALL
//!SAVE JP_SOFT
//!WIDTH JP_SMALL.w 2 / 0.5 +
//!HEIGHT JP_SMALL.h 2 / 0.5 +
//!WHEN view_w
//!DESC JellyPilot near backdrop
vec4 hook() {
    vec2 d = JP_SMALL_pt * 2.0;
    vec2 p = JP_SMALL_pos;
    return (4.0 * JP_SMALL_tex(p) + JP_SMALL_tex(p + d) + JP_SMALL_tex(p - d)
          + JP_SMALL_tex(p + vec2(d.x, -d.y)) + JP_SMALL_tex(p - vec2(d.x, -d.y))) * 0.125;
}

//!HOOK OUTPUT
//!BIND JP_SOFT
//!SAVE JP_WIDE
//!WIDTH JP_SOFT.w 2 / 0.5 +
//!HEIGHT JP_SOFT.h 2 / 0.5 +
//!WHEN view_w
//!DESC JellyPilot far backdrop
vec4 hook() {
    // Widen the kernel at 1/16 resolution. The axial taps soften the gaps
    // between diagonal samples without another full-size pass.
    vec2 d = JP_SOFT_pt * 2.5;
    vec2 p = JP_SOFT_pos;
    vec4 axes = JP_SOFT_tex(p + vec2(d.x, 0.0)) + JP_SOFT_tex(p - vec2(d.x, 0.0))
              + JP_SOFT_tex(p + vec2(0.0, d.y)) + JP_SOFT_tex(p - vec2(0.0, d.y));
    return (4.0 * JP_SOFT_tex(p) + 2.0 * axes + JP_SOFT_tex(p + d) + JP_SOFT_tex(p - d)
          + JP_SOFT_tex(p + vec2(d.x, -d.y)) + JP_SOFT_tex(p - vec2(d.x, -d.y))) * 0.0625;
}

//!HOOK OUTPUT
//!BIND HOOKED
//!BIND JP_SOFT
//!BIND JP_WIDE
//!WHEN view_w
//!DESC JellyPilot progressive player backdrop and picture dim
vec4 hook() {
    // OUTPUT covers the visible video rectangle, not mpv's surrounding black margins.
    vec2 pos = vec2(view_w, view_h) * 0.5 + (HOOKED_pos - 0.5) * HOOKED_size;
    float edge = side_fade < 0.0 ? pos.x : view_w - pos.x;
    float amount = max(1.0 - pos.y / max(top_fade, 1.0),
                       1.0 - (view_h - pos.y) / max(bottom_fade, 1.0));
    if (side_fade != 0.0)
        amount = 1.0 - edge / abs(side_fade);
    vec4 color = HOOKED_tex(HOOKED_pos);
    if (amount > 0.0) {
        vec3 soft = mix(JP_SOFT_tex(JP_SOFT_pos).rgb, JP_WIDE_tex(JP_WIDE_pos).rgb,
                        smoothstep(0.10, 0.72, amount));
        color.rgb = mix(color.rgb, soft, smoothstep(0.0, 0.46, amount));
    }
    color.rgb *= gain;
    return color;
}
