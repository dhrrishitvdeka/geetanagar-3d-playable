// Linear HDR atmospheric sky dome with Rayleigh-Mie scattering,
// sunlit drifting clouds with base-to-crest shading, vivid Assamese daylight/golden-hour palette, and night stars.
// Rendered AFTER opaque geometry at depth = 1.0 (LessEqual) so Early-Z skips occluded sky pixels.

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    light_view_proj_0: mat4x4<f32>,
    light_view_proj_1: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    ambient_color: vec4<f32>,
    fog_color: vec4<f32>,
    params: vec4<f32>,       // x = fog_density, y = time_sec, z = hour, w = shadow_enabled
    render_flags: vec4<f32>, // x = apply_srgb_encode
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

struct SkyOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm_cloud(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var amp = 0.52;
    var freq = 1.0;
    for (var i = 0; i < 4; i = i + 1) {
        v += amp * noise2(p * freq);
        freq *= 2.05;
        amp *= 0.48;
    }
    return v;
}

@vertex
fn vs_sky(@builtin(vertex_index) vid: u32) -> SkyOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let xy = pos[vid];
    var out: SkyOut;
    out.clip_pos = vec4<f32>(xy, 1.0, 1.0);
    out.ndc = xy;
    return out;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let far_world = frame.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let world_p = far_world.xyz / max(far_world.w, 0.0001);
    let dir = normalize(world_p - frame.camera_pos.xyz);

    let sun_dir = normalize(frame.sun_dir.xyz);
    let elev = clamp(dir.y, -0.2, 1.0);
    let hour = frame.params.z;

    let day_factor = smoothstep(5.4, 7.2, hour) * (1.0 - smoothstep(17.4, 19.6, hour));
    let golden_factor = max(
        smoothstep(5.2, 6.4, hour) * (1.0 - smoothstep(7.2, 8.8, hour)),
        smoothstep(16.2, 17.6, hour) * (1.0 - smoothstep(18.2, 19.6, hour))
    );

    let day_zenith = vec3<f32>(0.06, 0.25, 0.76);
    let day_mid = vec3<f32>(0.20, 0.49, 0.90);
    let golden_zenith = vec3<f32>(0.11, 0.22, 0.56);
    let golden_horizon = vec3<f32>(1.14, 0.70, 0.38);
    let night_zenith = vec3<f32>(0.010, 0.018, 0.052);

    var zenith = mix(night_zenith, day_zenith, day_factor);
    zenith = mix(zenith, golden_zenith, golden_factor * 0.55);

    let mid_sky = mix(night_zenith * 1.4, day_mid, day_factor);
    let base_horizon = frame.fog_color.rgb;
    let sun_cos = max(dot(dir, sun_dir), 0.0);
    let horizon = mix(base_horizon, golden_horizon, golden_factor * 0.42 * (0.4 + 0.6 * sun_cos));

    let h_up = clamp(elev, 0.0, 1.0);
    let band_low = mix(horizon, mid_sky, smoothstep(0.0, 0.24, h_up));
    var sky = mix(band_low, zenith, smoothstep(0.16, 0.76, h_up));

    // Sun disc + HDR Mie scattering corona (blooms naturally in post.wgsl)
    let halo = pow(sun_cos, 10.0) * 0.28 + pow(sun_cos, 96.0) * 0.92;
    let disc = smoothstep(0.99925, 0.99972, sun_cos) * 7.5;
    let sun_vis = smoothstep(-0.08, 0.08, sun_dir.y);
    sky += frame.sun_color.rgb * (halo + disc) * sun_vis;

    // Soft sunlit clouds with directional crest-vs-underside shading
    if (dir.y > 0.03) {
        let cloud_uv = dir.xz / (dir.y + 0.16) * 0.85 + vec2<f32>(frame.params.y * 0.0045, frame.params.y * 0.0018);
        let c = fbm_cloud(cloud_uv);
        let c_sun = fbm_cloud(cloud_uv + sun_dir.xz * 0.12);
        let cloud_mask = smoothstep(0.50, 0.78, c) * smoothstep(0.03, 0.24, dir.y);
        let cloud_lit = clamp(0.55 + (c - c_sun) * 2.4, 0.25, 1.0);

        let cloud_shadow = mix(vec3<f32>(0.08, 0.11, 0.18), vec3<f32>(0.68, 0.76, 0.88), day_factor);
        let cloud_bright = mix(vec3<f32>(0.12, 0.15, 0.22), vec3<f32>(1.16, 1.13, 1.08), day_factor);
        var cloud_col = mix(cloud_shadow, cloud_bright, cloud_lit);
        cloud_col = mix(cloud_col, vec3<f32>(1.24, 0.84, 0.56) * mix(0.65, 1.0, cloud_lit), golden_factor * 0.65);
        let silver_lining = pow(sun_cos, 6.0) * 0.32 * sun_vis;
        sky = mix(sky, cloud_col + frame.sun_color.rgb * silver_lining, cloud_mask * 0.68);
    }

    // Subtle stars at night
    let night_vis = 1.0 - smoothstep(5.0, 6.2, hour) * (1.0 - smoothstep(18.2, 19.6, hour));
    if (night_vis > 0.05 && dir.y > 0.05) {
        let star_uv = floor(dir.xz / (dir.y + 0.25) * 190.0);
        let h = hash21(star_uv);
        if (h > 0.9965) {
            sky += vec3<f32>(1.3, 1.35, 1.5) * night_vis * smoothstep(0.05, 0.30, dir.y);
        }
    }

    // Linear HDR output
    return vec4<f32>(max(sky, vec3<f32>(0.0)), 5000.0);
}
