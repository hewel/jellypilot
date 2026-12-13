//!PARAM jp_panel_mode
//!TYPE ENUM int
OFF
PANEL
PREVIEW

//!PARAM side_fade
//!TYPE DYNAMIC float
//!MINIMUM -65536
//!MAXIMUM 65536
0

//!PARAM blur_px
//!TYPE DYNAMIC float
//!MINIMUM 1
//!MAXIMUM 1024
16

//!PARAM disc0_x
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc0_y
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc0_r
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc1_x
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc1_y
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc1_r
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc2_x
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc2_y
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc2_r
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc3_x
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc3_y
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc3_r
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc4_x
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc4_y
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!PARAM disc4_r
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 65536
0

//!HOOK OUTPUT
//!BIND HOOKED
//!SAVE JP_SMALL
//!WIDTH HOOKED.w 4 / 0.5 +
//!HEIGHT HOOKED.h 4 / 0.5 +
//!DESC JellyPilot panel prefilter
vec4 hook() {
    // Four bilinear taps integrate a 4x4 block, including thin subtitle strokes.
    vec2 d = HOOKED_pt;
    vec2 p = HOOKED_pos;
    return 0.25 * (HOOKED_tex(p + d) + HOOKED_tex(p - d)
                 + HOOKED_tex(p + vec2(d.x, -d.y)) + HOOKED_tex(p - vec2(d.x, -d.y)));
}

//!HOOK OUTPUT
//!BIND JP_SMALL
//!SAVE JP_NEAR
//!WIDTH HOOKED.w 4 * blur_px / 0.5 +
//!HEIGHT HOOKED.h 4 * blur_px / 0.5 +
//!DESC JellyPilot panel near field
vec4 hook() {
    // Tie the pyramid spacing to the requested radius, not the source resolution.
    vec2 d = JP_SMALL_pt * (blur_px / 24.0);
    vec2 p = JP_SMALL_pos;
    vec4 sum = vec4(0.0);
    for (int y = -1; y <= 1; ++y)
        for (int x = -1; x <= 1; ++x)
            sum += JP_SMALL_tex(p + vec2(x, y) * d);
    return sum / 9.0;
}

//!HOOK OUTPUT
//!BIND JP_NEAR
//!SAVE JP_MID
//!WIDTH JP_NEAR.w 2 / 0.5 +
//!HEIGHT JP_NEAR.h 2 / 0.5 +
//!DESC JellyPilot panel middle field
vec4 hook() {
    vec2 p = JP_NEAR_pos;
    vec2 d = JP_NEAR_pt * 1.5;
    vec4 axes = JP_NEAR_tex(p + vec2(d.x, 0.0)) + JP_NEAR_tex(p - vec2(d.x, 0.0))
              + JP_NEAR_tex(p + vec2(0.0, d.y)) + JP_NEAR_tex(p - vec2(0.0, d.y));
    return (4.0 * JP_NEAR_tex(p) + 2.0 * axes + JP_NEAR_tex(p + d) + JP_NEAR_tex(p - d)
          + JP_NEAR_tex(p + vec2(d.x, -d.y)) + JP_NEAR_tex(p - vec2(d.x, -d.y))) / 16.0;
}

//!HOOK OUTPUT
//!BIND JP_MID
//!SAVE JP_WIDE_X
//!WIDTH JP_MID.w
//!HEIGHT JP_MID.h
//!DESC JellyPilot panel horizontal Gaussian
vec4 hook() {
    vec2 p = JP_MID_pos;
    vec2 d = vec2(JP_MID_pt.x * 0.94, 0.0);
    return 0.19648255 * JP_MID_tex(p)
         + 0.29690696 * (JP_MID_tex(p + 1.411765 * d) + JP_MID_tex(p - 1.411765 * d))
         + 0.09447040 * (JP_MID_tex(p + 3.294118 * d) + JP_MID_tex(p - 3.294118 * d))
         + 0.01038136 * (JP_MID_tex(p + 5.176471 * d) + JP_MID_tex(p - 5.176471 * d));
}

//!HOOK OUTPUT
//!BIND JP_WIDE_X
//!SAVE JP_WIDE
//!WIDTH JP_MID.w
//!HEIGHT JP_MID.h
//!DESC JellyPilot panel vertical Gaussian
vec4 hook() {
    vec2 p = JP_WIDE_X_pos;
    vec2 d = vec2(0.0, JP_WIDE_X_pt.y * 0.94);
    return 0.19648255 * JP_WIDE_X_tex(p)
         + 0.29690696 * (JP_WIDE_X_tex(p + 1.411765 * d) + JP_WIDE_X_tex(p - 1.411765 * d))
         + 0.09447040 * (JP_WIDE_X_tex(p + 3.294118 * d) + JP_WIDE_X_tex(p - 3.294118 * d))
         + 0.01038136 * (JP_WIDE_X_tex(p + 5.176471 * d) + JP_WIDE_X_tex(p - 5.176471 * d));
}

//!HOOK OUTPUT
//!BIND HOOKED
//!BIND JP_NEAR
//!BIND JP_MID
//!BIND JP_WIDE
//!DESC JellyPilot panel and disc backdrop
float disc_mask(vec2 px, float cx, float cy, float r) {
    if (r <= 0.5) return 0.0;
    float d = length(px - vec2(cx, cy));
    return 1.0 - smoothstep(r - 0.75, r + 0.75, d);
}

vec4 hook() {
    vec4 color = HOOKED_tex(HOOKED_pos);
    vec2 px = HOOKED_pos * HOOKED_size;
    float edge = side_fade < 0.0 ? px.x : HOOKED_size.x - px.x;
    if (abs(side_fade) > 0.5 && edge < abs(side_fade)) {
        float t = 1.0 - edge / abs(side_fade);
        float radius = t * (2.0 - t);
        vec3 mid = JP_MID_tex(JP_MID_pos).rgb;
        vec3 soft = radius < 0.4
            ? mix(JP_NEAR_tex(JP_NEAR_pos).rgb, mid, clamp((radius - 0.2) / 0.2, 0.0, 1.0))
            : mix(mid, JP_WIDE_tex(JP_WIDE_pos).rgb, (radius - 0.4) / 0.6);
        color.rgb = mix(color.rgb, soft, smoothstep(0.0, 0.32, t));
    }
    float dm = disc_mask(px, disc0_x, disc0_y, disc0_r);
    dm = max(dm, disc_mask(px, disc1_x, disc1_y, disc1_r));
    dm = max(dm, disc_mask(px, disc2_x, disc2_y, disc2_r));
    dm = max(dm, disc_mask(px, disc3_x, disc3_y, disc3_r));
    dm = max(dm, disc_mask(px, disc4_x, disc4_y, disc4_r));
    if (dm > 0.0) color.rgb = mix(color.rgb, JP_WIDE_tex(JP_WIDE_pos).rgb, dm);
    return color;
}
