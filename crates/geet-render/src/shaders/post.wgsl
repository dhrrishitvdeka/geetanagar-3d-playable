// Post-Processing Pipeline:
// 1. fs_bloom_h: High-threshold soft-knee HDR bright-pass extract + bilinear 5-tap (9-tap eq.) horizontal Gaussian blur
// 2. fs_bloom_v: Bilinear 5-tap (9-tap eq.) vertical Gaussian blur
// 3. fs_composite: 12-tap Horizon-Pair Depth-Based GTAO contact shadows (from linear distance in hdr.a),
//    linear HDR scene + bloom, calibrated exposure + subtle midtone contrast + ACES Filmic tone mapping,
//    subtle optical vignette, and optional sRGB encoding.

struct PostUniforms {
    params: vec4<f32>, // x = apply_srgb_encode, y = bloom_strength, z = texel_x, w = texel_y
    grade: vec4<f32>,  // x = exposure, y = bloom_threshold, z = bloom_knee, w = unused
};

@group(0) @binding(0)
var<uniform> post: PostUniforms;

@group(0) @binding(1)
var tex_a: texture_2d<f32>;

@group(0) @binding(2)
var tex_b: texture_2d<f32>;

@group(0) @binding(3)
var lin_sampler: sampler;

struct FullscreenOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> FullscreenOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let xy = pos[vid];
    var out: FullscreenOut;
    out.clip_pos = vec4<f32>(xy, 0.0, 1.0);
    out.uv = vec2<f32>(xy.x * 0.5 + 0.5, 0.5 - xy.y * 0.5);
    return out;
}

// High-threshold soft-knee bright pass so matte sunlit plaster walls never halo,
// while sun corona, glowing lamps, shop signs, and strong specular glints bloom smoothly.
fn bright_extract(c: vec3<f32>) -> vec3<f32> {
    let clamped = min(c, vec3<f32>(8.0));
    let lum = dot(clamped, vec3<f32>(0.2126, 0.7152, 0.0722));
    let threshold = max(post.grade.y, 1.2);
    let knee = max(post.grade.z, 0.25);
    let rq = clamp(lum - threshold + knee, 0.0, 2.0 * knee);
    let soft = (rq * rq) / (4.0 * knee + 1e-4);
    let weight = max(lum - threshold, soft);
    return clamped * (weight / max(lum, 0.001));
}

// Bilinear-optimized 5-tap Gaussian (equivalent to a 9-tap separable Gaussian without ringing)
@fragment
fn fs_bloom_h(in: FullscreenOut) -> @location(0) vec4<f32> {
    let tx = vec2<f32>(post.params.z, 0.0);
    let c0 = bright_extract(textureSample(tex_a, lin_sampler, in.uv).rgb) * 0.227027;
    let c1 = (bright_extract(textureSample(tex_a, lin_sampler, in.uv + tx * 1.384615).rgb)
            + bright_extract(textureSample(tex_a, lin_sampler, in.uv - tx * 1.384615).rgb)) * 0.316216;
    let c2 = (bright_extract(textureSample(tex_a, lin_sampler, in.uv + tx * 3.230769).rgb)
            + bright_extract(textureSample(tex_a, lin_sampler, in.uv - tx * 3.230769).rgb)) * 0.070270;
    return vec4<f32>(c0 + c1 + c2, 1.0);
}

@fragment
fn fs_bloom_v(in: FullscreenOut) -> @location(0) vec4<f32> {
    let ty = vec2<f32>(0.0, post.params.w);
    let c0 = textureSample(tex_a, lin_sampler, in.uv).rgb * 0.227027;
    let c1 = (textureSample(tex_a, lin_sampler, in.uv + ty * 1.384615).rgb
            + textureSample(tex_a, lin_sampler, in.uv - ty * 1.384615).rgb) * 0.316216;
    let c2 = (textureSample(tex_a, lin_sampler, in.uv + ty * 3.230769).rgb
            + textureSample(tex_a, lin_sampler, in.uv - ty * 3.230769).rgb) * 0.070270;
    return vec4<f32>(c0 + c1 + c2, 1.0);
}

// Interleaved Gradient Noise (Jimenez 2014) for banding-free per-pixel GTAO ray rotation
fn interleaved_gradient_noise(pixel: vec2<f32>) -> f32 {
    let magic = vec3<f32>(0.06711056, 0.00583715, 52.9829189);
    return fract(magic.z * fract(dot(pixel, magic.xy)));
}

// 12-tap (6 symmetric horizon pairs) Depth-Based GTAO contact shadows.
// Uses linear metric camera distance stored in hdr.a (MSAA-resolved, zero extra depth pass).
// Symmetric pair averaging cancels linear depth gradients on flat roads/walls, while
// range clamping eliminates dark halos around foreground poles/trees against distant skies.
fn compute_gtao_contact(uv: vec2<f32>, clip_xy: vec2<f32>, d_center: f32) -> f32 {
    if (d_center < 0.25 || d_center > 165.0) {
        return 1.0;
    }

    let dims = vec2<f32>(textureDimensions(tex_a));
    let aspect = dims.x / max(dims.y, 1.0);
    let px_y = 1.0 / max(dims.y, 1.0);

    // Metric contact radius in meters: captures wall-to-footpath plinths, curbs, tires, cows, NPCs
    let world_radius = 1.55;
    let max_range = world_radius * 1.35;
    let screen_r = clamp((world_radius / max(d_center, 1.8)) * 0.58, 2.5 * px_y, 0.036);

    let rot = interleaved_gradient_noise(clip_xy) * 3.14159265;
    let bias = 0.045 + d_center * 0.0028;

    var occ_sum = 0.0;
    for (var i = 0; i < 6; i = i + 1) {
        let ang = rot + f32(i) * 0.52359878; // PI / 6
        let ring = select(0.52, 1.0, (i & 1) == 1);
        let r = screen_r * ring;
        let step_uv = vec2<f32>(cos(ang) / aspect, sin(ang)) * r;

        let uv_p = clamp(uv + step_uv, vec2<f32>(0.001), vec2<f32>(0.999));
        let uv_n = clamp(uv - step_uv, vec2<f32>(0.001), vec2<f32>(0.999));

        var d_p = textureSampleLevel(tex_a, lin_sampler, uv_p, 0.0).a;
        var d_n = textureSampleLevel(tex_a, lin_sampler, uv_n, 0.0).a;

        // Silhouette discontinuity guard: clamp extreme foreground/background jumps to d_center
        let valid_p = select(0.0, 1.0, abs(d_center - d_p) < max_range);
        let valid_n = select(0.0, 1.0, abs(d_center - d_n) < max_range);
        d_p = mix(d_center, d_p, valid_p);
        d_n = mix(d_center, d_n, valid_n);

        // Second-order concavity: zero on flat receding roads/walls, positive in concave corners
        let concavity = d_center - 0.5 * (d_p + d_n);
        let pair_occ = smoothstep(bias, bias + world_radius * 0.48, concavity);
        occ_sum += pair_occ * max(valid_p, valid_n);
    }

    let ao_raw = 1.0 - (occ_sum / 6.0) * 0.56;
    let dist_fade = 1.0 - smoothstep(95.0, 165.0, d_center);
    return mix(1.0, clamp(ao_raw, 0.46, 1.0), dist_fade);
}

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
}

@fragment
fn fs_composite(in: FullscreenOut) -> @location(0) vec4<f32> {
    let hdr_sample = textureSample(tex_a, lin_sampler, in.uv);
    let hdr = hdr_sample.rgb;
    let gtao = compute_gtao_contact(in.uv, in.clip_pos.xy, hdr_sample.a);
    let bloom = textureSample(tex_b, lin_sampler, in.uv).rgb;
    let exposure = max(post.grade.x, 0.2);
    var color = (hdr * gtao + bloom * post.params.y) * exposure;

    // Gentle optical vignette
    let v_uv = in.uv * 2.0 - 1.0;
    let vig = 1.0 - dot(v_uv, v_uv) * 0.08;
    color *= clamp(vig, 0.84, 1.0);

    // Subtle mid-grey pivoted contrast lift so midday sunlight pops without crushing shadow detail
    let safe_c = max(color, vec3<f32>(0.0));
    color = pow(safe_c / 0.18, vec3<f32>(1.05)) * 0.18;

    var mapped = aces_filmic(color);
    if (post.params.x > 0.5) {
        mapped = linear_to_srgb(mapped);
    }
    return vec4<f32>(mapped, 1.0);
}
