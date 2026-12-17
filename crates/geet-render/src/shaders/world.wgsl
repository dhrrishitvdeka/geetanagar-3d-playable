// Linear HDR World Shader:
// - 2-Cascade Shadow Maps (CSM) with normal-offset bias, UV-edge cascade blending, and early-out 3x3 PCF
// - Cook-Torrance GGX microfacet specular + calibrated Assam material roughness/metallic response
// - True 3D Interior Room Parallax Mapping with mullions, security grills & Fresnel sky reflection
// - Corrugated GI Tin Roof slope-aligned normal-mapping & two-scale rust/zinc mottling
// - Weathered Assam plaster stucco, monsoon damp streaks, running-bond red brick, corrugated shutters & glossy signboards
// - Animated Reflective Water (Bharalu River & Shraddhanjali Kanan fountain) with physical F0 = 0.02
// - Weathered Guwahati asphalt aggregate/tire-track roughness & concrete/laterite ground grit
// - Overhang/contact AO, crisp sunlit-vs-shadow contrast, and warm Assam laterite bounce vs cool sky fill
// - Distance-LOD mipmapped grass.jpg / dirt_color.jpg sampling (ground-only) & animated walking limbs

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    light_view_proj_0: mat4x4<f32>,
    light_view_proj_1: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,     // xyz = pos
    sun_dir: vec4<f32>,        // xyz = normalized direction toward sun
    sun_color: vec4<f32>,      // rgb = color, a = intensity
    ambient_color: vec4<f32>,  // rgb = sky ambient
    fog_color: vec4<f32>,      // rgb = horizon/fog color
    params: vec4<f32>,         // x = fog_density, y = time_sec, z = hour, w = shadow_enabled
    render_flags: vec4<f32>,   // x = apply_srgb_encode
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(1) @binding(0)
var shadow_tex: texture_depth_2d_array;

@group(1) @binding(1)
var shadow_sampler: sampler_comparison;

@group(2) @binding(0)
var pbr_albedo: texture_2d_array<f32>;

@group(2) @binding(1)
var pbr_normal: texture_2d_array<f32>;

@group(2) @binding(2)
var pbr_orm: texture_2d_array<f32>;

@group(2) @binding(3)
var env_spec_tex: texture_2d<f32>;

@group(2) @binding(4)
var env_irr_tex: texture_2d<f32>;

@group(2) @binding(5)
var surface_sampler: sampler;

@group(2) @binding(6)
var env_sampler: sampler;

struct VertexInput {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
};

struct InstanceInput {
    @location(4) model_0: vec4<f32>,
    @location(5) model_1: vec4<f32>,
    @location(6) model_2: vec4<f32>,
    @location(7) model_3: vec4<f32>,
    @location(8) inst_color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) foliage_flag: f32,
    @location(5) mat_tag: f32,
};

const PI: f32 = 3.14159265;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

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

fn fbm2(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var amp = 0.5;
    var freq = 1.0;
    for (var i = 0; i < 3; i = i + 1) {
        v += amp * noise2(p * freq);
        freq *= 2.07;
        amp *= 0.5;
    }
    return v;
}

@vertex
fn vs_static(in: VertexInput) -> VsOut {
    var out: VsOut;
    out.world_pos = in.pos;
    out.world_normal = normalize(in.normal);
    out.color = vec4<f32>(srgb_to_linear(in.color.rgb), 1.0);
    out.uv = in.uv;
    out.foliage_flag = 0.0;
    out.mat_tag = in.color.a;
    out.clip_pos = frame.view_proj * vec4<f32>(in.pos, 1.0);
    return out;
}

// Humanoid instances carry signed swing in radians, or 2 for a mounted pose.
fn limb_angle(uv: vec2<f32>, swing: f32) -> f32 {
    if (swing > 1.5) {
        return select(0.48, 1.05, uv.y > 1.0);
    }
    return select(-swing, swing, uv.x > -1.5);
}

fn pose_limb(p: vec3<f32>, pivot: f32, angle: f32) -> vec3<f32> {
    let y = p.y - pivot;
    let c = cos(angle);
    let s = sin(angle);
    return vec3<f32>(p.x, pivot + y*c - p.z*s, y*s + p.z*c);
}

fn shadow_position(v: VertexInput, inst: InstanceInput) -> vec3<f32> {
    if (v.uv.x < -0.5) {
        return pose_limb(v.pos, v.uv.y, limb_angle(v.uv, inst.inst_color.a));
    }
    return v.pos;
}

@vertex
fn vs_instanced(in: VertexInput, inst: InstanceInput) -> VsOut {
    let model = mat4x4<f32>(
        inst.model_0,
        inst.model_1,
        inst.model_2,
        inst.model_3,
    );

    var local_pos = in.pos;
    var local_n = in.normal;
    let world_base = (model * vec4<f32>(0.0, 0.0, 0.0, 1.0)).xyz;
    let t = frame.params.y;
    var foliage = 0.0;

    if (in.uv.x < -0.5) {
        let swing = limb_angle(in.uv, inst.inst_color.a);
        local_pos = pose_limb(in.pos, in.uv.y, swing);
        local_n = pose_limb(in.normal, 0.0, swing);
    } else if (in.uv.x >= 1.95) {
        // Botanical alpha-cutout leaf cluster card: uv.x in [2.0, 3.0], uv.y in [0.0, 1.0]
        foliage = 1.0;
        let wind_weight = clamp(local_pos.y * 0.24, 0.25, 1.0);
        let phase = world_base.x * 0.35 + world_base.z * 0.48 + t * 2.1 + local_pos.x * 1.35;
        let gust = sin(phase) * 0.65 + cos(phase * 1.7 + 1.3) * 0.35;
        local_pos.x += gust * 0.052 * wind_weight;
        local_pos.z += cos(phase * 0.85) * 0.040 * wind_weight;
    } else {
        let wind_weight = clamp(in.uv.x, 0.0, 1.0) * max(local_pos.y, 0.0);
        if (wind_weight > 0.05) {
            foliage = clamp(in.uv.x * 1.4, 0.0, 1.0);
            let phase = world_base.x * 0.35 + world_base.z * 0.48 + t * 2.0;
            let gust = sin(phase) * 0.65 + cos(phase * 1.7 + 1.3) * 0.35;
            local_pos.x += gust * 0.045 * wind_weight;
            local_pos.z += cos(phase * 0.85) * 0.035 * wind_weight;
        }
    }

    let world_p = (model * vec4<f32>(local_pos, 1.0)).xyz;
    let normal_mat = mat3x3<f32>(
        inst.model_0.xyz,
        inst.model_1.xyz,
        inst.model_2.xyz,
    );

    let is_inst_emissive = in.color.a > 0.38 && in.color.a < 0.52;
    let tint_k = select(clamp(in.color.a, 0.0, 1.0), 0.0, is_inst_emissive);
    let tinted = mix(in.color.rgb, in.color.rgb * inst.inst_color.rgb, tint_k);

    var out: VsOut;
    out.world_pos = world_p;
    out.world_normal = normalize(normal_mat * local_n);
    out.color = vec4<f32>(srgb_to_linear(tinted), 1.0);
    out.uv = in.uv;
    out.foliage_flag = foliage;
    out.mat_tag = select(-1.0, 0.45, is_inst_emissive);
    out.clip_pos = frame.view_proj * vec4<f32>(world_p, 1.0);
    return out;
}

@vertex
fn vs_shadow_static_c0(in: VertexInput) -> @builtin(position) vec4<f32> {
    return frame.light_view_proj_0 * vec4<f32>(in.pos, 1.0);
}

@vertex
fn vs_shadow_instanced_c0(in: VertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    return frame.light_view_proj_0 * (model * vec4<f32>(shadow_position(in, inst), 1.0));
}

@vertex
fn vs_shadow_static_c1(in: VertexInput) -> @builtin(position) vec4<f32> {
    return frame.light_view_proj_1 * vec4<f32>(in.pos, 1.0);
}

@vertex
fn vs_shadow_instanced_c1(in: VertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    return frame.light_view_proj_1 * (model * vec4<f32>(shadow_position(in, inst), 1.0));
}

// 3x3 PCF lookup using textureSampleCompareLevel (explicit mip 0, safe in dynamic branches).
fn pcf_cascade(uv: vec2<f32>, ref_depth: f32, layer: i32, texel: vec2<f32>) -> f32 {
    var sum = 0.0;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let offset = vec2<f32>(f32(dx), f32(dy)) * texel;
            sum += textureSampleCompareLevel(shadow_tex, shadow_sampler, uv + offset, layer, ref_depth);
        }
    }
    return sum * (1.0 / 9.0);
}

fn project_cascade(world_pos: vec3<f32>, light_vp: mat4x4<f32>) -> vec4<f32> {
    let light_clip = light_vp * vec4<f32>(world_pos, 1.0);
    let safe_w = max(light_clip.w, 0.0001);
    let ndc = light_clip.xyz / safe_w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, -ndc.y * 0.5 + 0.5);
    return vec4<f32>(uv, ndc.z, light_clip.w);
}

fn sample_shadow_csm(world_pos: vec3<f32>, N: vec3<f32>, n_dot_l: f32) -> f32 {
    if (frame.params.w < 0.5 || n_dot_l <= 0.001) {
        return 1.0;
    }

    let dims = vec2<f32>(textureDimensions(shadow_tex));
    let texel = 1.05 / max(dims, vec2<f32>(1.0));
    let slope = clamp(1.0 - n_dot_l, 0.0, 1.0);

    // Normal-offset bias prevents both shadow acne on grazing plaster walls and peter-panning at bases
    let wp_c0 = world_pos + N * (0.045 + 0.085 * slope);
    let p0 = project_cascade(wp_c0, frame.light_view_proj_0);
    let edge0 = max(abs(p0.x - 0.5), abs(p0.y - 0.5)) * 2.0;
    let in_c0 = p0.w > 0.0001 && edge0 < 0.97 && p0.z > 0.0 && p0.z < 1.0;

    let bias0 = 0.00018 + 0.00032 * slope;
    let bias1 = 0.00036 + 0.00062 * slope;

    // Fast path: firmly inside Cascade 0 (48m sharp cascade) -> only 9 taps instead of 18!
    if (in_c0 && edge0 < 0.78) {
        return pcf_cascade(p0.xy, clamp(p0.z - bias0, 0.0, 1.0), 0, texel);
    }

    let wp_c1 = world_pos + N * (0.16 + 0.28 * slope);
    let p1 = project_cascade(wp_c1, frame.light_view_proj_1);
    let edge1 = max(abs(p1.x - 0.5), abs(p1.y - 0.5)) * 2.0;
    let in_c1 = p1.w > 0.0001 && edge1 < 0.97 && p1.z > 0.0 && p1.z < 1.0;

    var s1 = 1.0;
    if (in_c1) {
        let raw_s1 = pcf_cascade(p1.xy, clamp(p1.z - bias1, 0.0, 1.0), 1, texel);
        // Smooth fade-out at outer Cascade 1 boundary so distant shadows never hard-clip
        let fade_out = 1.0 - smoothstep(0.84, 0.97, edge1);
        s1 = mix(1.0, raw_s1, fade_out);
    }

    if (in_c0) {
        let s0 = pcf_cascade(p0.xy, clamp(p0.z - bias0, 0.0, 1.0), 0, texel);
        let blend = smoothstep(0.78, 0.97, edge0);
        return mix(s0, s1, blend);
    }
    return s1;
}

// 1-Ray 3D Interior Room Parallax Shader with mullions, subtle Indian window grills, and curtain/room warmth.
// Returns rgb = shaded glass/frame color, a = glass_mask (1.0 on glass pane, 0.0 on mullion/grill bar).
fn shade_interior_window(wp: vec3<f32>, N: vec3<f32>, V: vec3<f32>, base_glass: vec3<f32>, hour: f32, detail_fade: f32) -> vec4<f32> {
    let horiz_len = length(vec2<f32>(N.x, N.z));
    let tangent = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(-N.z, 0.0, N.x) / max(horiz_len, 0.001), horiz_len > 0.01);
    let bitangent = vec3<f32>(0.0, 1.0, 0.0);

    let room_u = dot(wp, tangent) * 0.56;
    let room_v = wp.y * 0.36;
    let cell = floor(vec2<f32>(room_u, room_v));
    let f = fract(vec2<f32>(room_u, room_v));
    let seed = hash21(cell + vec2<f32>(floor(wp.x * 0.13), floor(wp.z * 0.13)));
    let seed2 = hash21(cell * 1.73 + vec2<f32>(17.1, 9.7));

    // Project view ray into virtual room box [-1..1]^2 x depth 0.92
    let v_tan = vec3<f32>(dot(-V, tangent), dot(-V, bitangent), max(dot(-V, -N), 0.18));
    let uv_c = f * 2.0 - 1.0;
    let depth = 0.92;
    let hit_back = uv_c + (v_tan.xy / v_tan.z) * depth;

    // Room surfaces: ceiling, floor, back wall, side wall shade, and pleated curtains
    let is_ceil = smoothstep(0.62, 0.92, hit_back.y);
    let is_floor = smoothstep(-0.62, -0.92, hit_back.y);
    let back_depth_shade = mix(0.65, 1.0, clamp(1.0 - length(hit_back) * 0.38, 0.0, 1.0));

    let curtain_w = mix(0.46, 0.78, seed2);
    let curtain_fold = 0.86 + 0.14 * sin(f.x * 38.0 + seed * 6.28);
    let curtain_mask = smoothstep(curtain_w, curtain_w + 0.12, abs(uv_c.x)) * step(0.28, seed);

    let wall_a = vec3<f32>(0.38, 0.33, 0.25); // warm cream/ochre interior
    let wall_b = vec3<f32>(0.24, 0.30, 0.34); // cool pale mint/slate room
    let wall_c = vec3<f32>(0.42, 0.28, 0.22); // warm terracotta/wood tint
    var wall_tint = mix(wall_a, wall_b, fract(seed * 7.3));
    wall_tint = mix(wall_tint, wall_c, step(0.72, seed2) * 0.55);

    let curtain_col = mix(
        vec3<f32>(0.52, 0.42, 0.30),
        vec3<f32>(0.34, 0.40, 0.46),
        step(0.55, seed2)
    ) * curtain_fold;

    let ceil_tint = vec3<f32>(0.58, 0.54, 0.46);
    let floor_tint = vec3<f32>(0.13, 0.11, 0.09);
    var room_col = mix(wall_tint, ceil_tint, is_ceil);
    room_col = mix(room_col, floor_tint, is_floor) * back_depth_shade;
    room_col = mix(room_col, curtain_col, curtain_mask * 0.74);

    // Daytime subtle warm room presence + dusk/night warm interior lamps
    let night_k = max(smoothstep(17.2, 19.0, hour), 1.0 - smoothstep(5.2, 6.8, hour));
    let room_lit = step(0.38, seed) * night_k;
    let day_warmth = mix(0.26, 0.48, seed2);
    let warm_lamp = mix(vec3<f32>(1.12, 0.78, 0.36), vec3<f32>(0.90, 0.96, 1.10), step(0.78, seed));
    let interior = room_col * mix(day_warmth, 2.45, room_lit) * mix(vec3<f32>(1.04, 0.98, 0.92), warm_lamp, room_lit);

    // Outer mullion frame + vertical center mullion + subtle security grill bars
    let outer_frame = step(0.055, f.x) * step(f.x, 0.945) * step(0.055, f.y) * step(f.y, 0.945);
    let center_mullion = 1.0 - (1.0 - smoothstep(0.020, 0.036, abs(f.x - 0.5))) * 0.85;
    let transom_bar = 1.0 - (1.0 - smoothstep(0.018, 0.032, abs(f.y - 0.68))) * 0.75;
    let grill_v = smoothstep(0.04, 0.10, abs(fract(f.x * 4.0) - 0.5));
    let grill_h = smoothstep(0.035, 0.09, abs(fract(f.y * 3.0) - 0.5));
    let grill_mask = mix(1.0, min(grill_v, grill_h), detail_fade * 0.55);

    let glass_mask = outer_frame * center_mullion * transom_bar;
    let pane_col = mix(base_glass * 0.42, interior, 0.72) * mix(0.68, 1.0, grill_mask);
    let frame_col = vec3<f32>(0.055, 0.062, 0.070);
    let final_col = mix(frame_col, pane_col, glass_mask);
    return vec4<f32>(final_col, glass_mask);
}

// Cook-Torrance GGX microfacet specular BRDF
fn eval_ggx_specular(N: vec3<f32>, V: vec3<f32>, L: vec3<f32>, roughness: f32, f0: vec3<f32>) -> vec3<f32> {
    let n_dot_l = max(dot(N, L), 0.0);
    let n_dot_v = max(dot(N, V), 0.001);
    if (n_dot_l <= 0.0) {
        return vec3<f32>(0.0);
    }
    let H = normalize(L + V);
    let n_dot_h = max(dot(N, H), 0.0);
    let v_dot_h = max(dot(V, H), 0.0);

    let a = max(roughness * roughness, 0.004);
    let a2 = a * a;
    let denom = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    let d_term = a2 / (PI * denom * denom + 1e-5);

    // Schlick-GGX geometry visibility
    let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
    let g_v = n_dot_v / (n_dot_v * (1.0 - k) + k);
    let g_l = n_dot_l / (n_dot_l * (1.0 - k) + k);
    let g_term = g_v * g_l;

    let f_term = f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - v_dot_h, 0.0, 1.0), 5.0);
    return (d_term * g_term * f_term) / (4.0 * n_dot_v * n_dot_l + 0.001);
}


fn dir_to_equirect_uv(d: vec3<f32>) -> vec2<f32> {
    let u = atan2(d.z, d.x) / (2.0 * PI) + 0.5;
    let v = acos(clamp(d.y, -1.0, 1.0)) / PI;
    return vec2<f32>(u, v);
}

fn perturb_normal_from_layer(
    N_base: vec3<f32>,
    T: vec3<f32>,
    B: vec3<f32>,
    uv: vec2<f32>,
    layer: i32,
    lod: f32,
    strength: f32,
) -> vec3<f32> {
    let n_ts = textureSampleLevel(pbr_normal, surface_sampler, uv, layer, lod).xyz * 2.0 - 1.0;
    return normalize(N_base + (T * n_ts.x + B * n_ts.y) * strength);
}

// Pointed oval tropical leaflet signed coverage (>0 inside leaf) + midrib vein signal
fn leaflet_sdf(p: vec2<f32>, center: vec2<f32>, ang: f32, rx: f32, ry: f32) -> vec2<f32> {
    let d = p - center;
    let c = cos(ang);
    let s = sin(ang);
    let q = vec2<f32>(d.x * c - d.y * s, d.x * s + d.y * c);
    // Pointed tip taper toward +y and gently rounded base toward -y
    let y_norm = clamp(q.y / max(ry, 0.01), -1.0, 1.0);
    let taper = clamp(1.0 - 0.36 * max(y_norm, 0.0) - 0.14 * max(-y_norm, 0.0), 0.32, 1.05);
    let nx = q.x / max(rx * taper, 0.005);
    let ny = q.y / max(ry, 0.005);
    let r = sqrt(nx * nx + ny * ny);
    let cov = 1.0 - r;
    let vein = exp(-abs(nx) * 14.0) * smoothstep(1.0, 0.15, abs(ny));
    return vec2<f32>(cov, vein);
}

// 9-leaflet Assamese compound tropical leaf sprig (Neem / Rain-tree / Mango canopy cluster)
// Returns vec2(alpha_coverage, vein_highlight) for uv in [0, 1] x [0, 1].
fn eval_botanical_leaf_sprig(luv: vec2<f32>) -> vec2<f32> {
    let l0 = leaflet_sdf(luv, vec2<f32>(0.50, 0.74), 0.04, 0.15, 0.18);
    let l1 = leaflet_sdf(luv, vec2<f32>(0.30, 0.62), 0.62, 0.145, 0.19);
    let l2 = leaflet_sdf(luv, vec2<f32>(0.70, 0.61), -0.60, 0.145, 0.19);
    let l3 = leaflet_sdf(luv, vec2<f32>(0.25, 0.44), 0.92, 0.15, 0.20);
    let l4 = leaflet_sdf(luv, vec2<f32>(0.75, 0.43), -0.90, 0.15, 0.20);
    let l5 = leaflet_sdf(luv, vec2<f32>(0.32, 0.26), 1.12, 0.135, 0.175);
    let l6 = leaflet_sdf(luv, vec2<f32>(0.68, 0.25), -1.10, 0.135, 0.175);
    let l7 = leaflet_sdf(luv, vec2<f32>(0.46, 0.52), 0.22, 0.145, 0.175);
    let l8 = leaflet_sdf(luv, vec2<f32>(0.55, 0.36), -0.25, 0.145, 0.170);

    var best = l0;
    if (l1.x > best.x) { best = l1; }
    if (l2.x > best.x) { best = l2; }
    if (l3.x > best.x) { best = l3; }
    if (l4.x > best.x) { best = l4; }
    if (l5.x > best.x) { best = l5; }
    if (l6.x > best.x) { best = l6; }
    if (l7.x > best.x) { best = l7; }
    if (l8.x > best.x) { best = l8; }

    // Subtle organic serrated leaf-margin micro-variation + clean quad-border margin so no leaf ever clips flat
    let edge_n = (noise2(luv * 24.0) - 0.5) * 0.10;
    let stem = select(-1.0, 0.14, abs(luv.x - 0.50) < 0.022 && luv.y > 0.10 && luv.y < 0.68);
    let border = min(min(luv.x, 1.0 - luv.x), min(luv.y, 1.0 - luv.y));
    let border_guard = smoothstep(0.015, 0.065, border);
    let cov = max(best.x + edge_n, stem) * border_guard - (1.0 - border_guard) * 0.30;
    return vec2<f32>(cov, best.y);
}

@fragment
fn fs_world(in: VsOut) -> @location(0) vec4<f32> {
    let N_geom = normalize(in.world_normal);
    var N = N_geom;
    let L = normalize(frame.sun_dir.xyz);
    let to_cam = in.world_pos - frame.camera_pos.xyz;
    let dist = length(to_cam);
    let V = -to_cam / max(dist, 0.0001);
    let wp = in.world_pos;
    let t = frame.params.y;
    let hour = frame.params.z;

    let detail_fade = 1.0 - smoothstep(32.0, 210.0, dist);
    let is_up = smoothstep(0.50, 0.84, N_geom.y);
    let tag = in.mat_tag;

    let is_water = tag > 0.18 && tag < 0.32;
    let is_emissive = tag > 0.38 && tag < 0.52;
    let is_window = tag > 0.54 && tag < 0.66;
    let is_tin_roof = tag > 0.74 && tag < 0.86;

    // Recover approximate sRGB for material classification (vertex shader converts sRGB -> linear)
    let srgb_col = pow(max(in.color.rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    let c_max = max(srgb_col.r, max(srgb_col.g, srgb_col.b));
    let c_min = min(srgb_col.r, min(srgb_col.g, srgb_col.b));
    let sat = (c_max - c_min) / max(c_max, 0.001);
    let srgb_lum = dot(srgb_col, vec3<f32>(0.299, 0.587, 0.114));

    var albedo = in.color.rgb;
    var roughness = 0.86;
    var metallic = 0.0;
    var f0_dielectric = 0.035;
    var emissive_add = vec3<f32>(0.0);
    var detail_ao = 1.0;
    var env_scale = 0.26;

    if (is_water) {
        // Animated dual-layer water waves for Bharalu River & Shraddhanjali Kanan fountain
        let w1 = sin(wp.x * 1.8 + t * 2.0 + wp.z * 0.9) * cos(wp.z * 1.6 - t * 1.6);
        let w2 = sin(wp.x * 3.7 - t * 2.7 - wp.z * 2.4) * 0.5;
        let w3 = cos(wp.x * 6.1 + wp.z * 5.3 + t * 3.2) * 0.22;
        let bump = vec3<f32>((w1 + w2 + w3) * 0.075, 0.0, (w1 - w2 + w3) * 0.075);
        N = normalize(N + bump * detail_fade);
        albedo = mix(albedo, vec3<f32>(0.025, 0.12, 0.16), 0.54);
        roughness = 0.055;
        f0_dielectric = 0.02; // Physical water IOR 1.33
        env_scale = 0.96;
    } else if (is_emissive) {
        // HDR streetlamps & glossy illuminated shop signboards (glows cleanly at dusk/night for Bloom)
        let night_boost = max(smoothstep(16.8, 18.8, hour), 1.0 - smoothstep(5.4, 7.2, hour));
        emissive_add = albedo * mix(0.35, 3.2, night_boost);
        roughness = 0.26;
        f0_dielectric = 0.055;
        env_scale = 0.42;
    } else if (is_window) {
        // 3D Interior Room Parallax + mullions/grills + crisp Fresnel sky reflection
        let win_res = shade_interior_window(wp, N_geom, V, albedo, hour, detail_fade);
        let glass_mask = win_res.a;
        let night_k = max(smoothstep(17.2, 19.0, hour), 1.0 - smoothstep(5.2, 6.8, hour));
        albedo = win_res.rgb;
        emissive_add = max(win_res.rgb - vec3<f32>(0.30), vec3<f32>(0.0)) * night_k * 1.95 * glass_mask;
        roughness = mix(0.42, 0.055, glass_mask);
        metallic = mix(0.35, 0.0, glass_mask);
        f0_dielectric = mix(0.04, 0.075, glass_mask);
        env_scale = mix(0.28, 1.08, glass_mask);
    } else if (is_tin_roof) {
        // Slope-aligned corrugated GI tin roof normal waves + two-scale rust/oxidation mottling
        let slope_xz = vec2<f32>(N_geom.x, N_geom.z);
        let slope_len = length(slope_xz);
        let eave_dir = select(vec3<f32>(0.72, 0.0, 0.69), vec3<f32>(-N_geom.z, 0.0, N_geom.x) / max(slope_len, 0.001), slope_len > 0.04);
        let down_dir = select(vec3<f32>(-0.69, 0.0, 0.72), vec3<f32>(N_geom.x, 0.0, N_geom.z) / max(slope_len, 0.001), slope_len > 0.04);

        let ridge_coord = dot(wp, eave_dir) * 36.0;
        let ridge_wave = cos(ridge_coord) + 0.24 * cos(ridge_coord * 2.0);
        let ridge_valley = 0.5 + 0.5 * sin(ridge_coord);
        // Subtle horizontal GI sheet overlap seam every ~2.2m down the slope
        let seam_f = fract(dot(wp, down_dir) * 0.45);
        let seam_ao = mix(0.76, 1.0, smoothstep(0.0, 0.045, seam_f));

        let tin_uv = vec2<f32>(dot(wp, eave_dir), dot(wp, down_dir)) * 0.45;
        let tin_lod = clamp(log2(max(dist * 0.08, 1.0)), 0.0, 5.0);
        let tin_alb = textureSampleLevel(pbr_albedo, surface_sampler, tin_uv, 4, tin_lod).rgb;
        let tin_orm = textureSampleLevel(pbr_orm, surface_sampler, tin_uv, 4, tin_lod).rgb;
        let tin_n_ws = perturb_normal_from_layer(N, eave_dir, down_dir, tin_uv, 4, tin_lod, 0.55 * detail_fade);
        N = normalize(tin_n_ws + eave_dir * (ridge_wave * 0.22 * detail_fade));
        detail_ao = mix(1.0, (0.86 + 0.14 * ridge_valley) * seam_ao * mix(0.72, 1.0, tin_orm.r), detail_fade);

        let rust_macro = fbm2(wp.xz * 0.36);
        let rust_k = smoothstep(0.46, 0.78, rust_macro * 0.72 + noise2(wp.xz * 2.4) * 0.28);
        albedo = mix(albedo * mix(vec3<f32>(1.0), tin_alb * 1.45, detail_fade * 0.52), vec3<f32>(0.22, 0.088, 0.042), rust_k * 0.36);
        roughness = mix(clamp(tin_orm.g * 0.75, 0.22, 0.65), 0.74, rust_k);
        metallic = mix(0.74, 0.16, rust_k);
        env_scale = mix(0.65, 0.24, rust_k);
    } else if (in.foliage_flag > 0.15) {
        // Botanical alpha-cutout leaf-sprig cards (uv.x in [2.0, 3.0]):
        // real serrated leaf silhouettes with sky peeking through branches + backlit vein translucency
        if (in.uv.x >= 1.95) {
            let luv = clamp(vec2<f32>(in.uv.x - 2.0, in.uv.y), vec2<f32>(0.0), vec2<f32>(1.0));
            let sprig = eval_botanical_leaf_sprig(luv);
            if (sprig.x < 0.02) {
                discard;
            }
            // Rich sunlit leaf veins and slightly darker petiole/base self-occlusion
            let vein_k = sprig.y * smoothstep(0.02, 0.35, sprig.x);
            let sprig_ao = mix(0.76, 1.08, smoothstep(0.08, 0.85, luv.y));
            albedo *= mix(vec3<f32>(1.0), vec3<f32>(1.16, 1.18, 0.92), vein_k * 0.45) * sprig_ao;
        }
        // Organic tropical leaf-cluster normal breakup + dappled canopy pocket AO
        let leaf_fade = 1.0 - smoothstep(45.0, 260.0, dist);
        if (leaf_fade > 0.02) {
            let p_macro = wp.xz * 1.85 + vec2<f32>(wp.y * 1.35, -wp.y * 0.95);
            let p_micro = wp.xz * 6.4 + vec2<f32>(wp.y * 5.2, wp.y * 3.7);
            let clump = fbm2(p_macro);
            let leaf_c = noise2(p_micro);
            let leaf_dx = noise2(p_micro + vec2<f32>(0.35, 0.0)) - leaf_c;
            let leaf_dz = noise2(p_micro + vec2<f32>(0.0, 0.35)) - leaf_c;
            let leaf_dy = noise2(wp.xy * 6.0 + vec2<f32>(wp.z * 3.1, 0.35)) - leaf_c;

            // Break up smooth low-poly sphere normals into faceted leafy clusters
            N = normalize(N + vec3<f32>(leaf_dx, leaf_dy * 0.85, leaf_dz) * (0.95 * leaf_fade));

            // Deep interior canopy pocket darkening + warm sun-bleached leaf tips
            let pocket = clamp(clump * 0.62 + leaf_c * 0.38, 0.0, 1.0);
            detail_ao = mix(1.0, mix(0.56, 1.16, pocket), leaf_fade);
            let tip_tint = mix(vec3<f32>(0.84, 0.96, 0.88), vec3<f32>(1.14, 1.10, 0.88), smoothstep(0.45, 0.88, pocket));
            albedo *= mix(vec3<f32>(1.0), tip_tint, leaf_fade * 0.78);
        }
        roughness = 0.78;
        f0_dielectric = 0.032;
    } else if (tag < 0.0) {
        // Instanced meshes already have their own colors. Only static geometry
        // should be classified as brick, plaster, asphalt or terrain.
        roughness = 0.62;
    } else if (is_up > 0.45) {
        let is_paver = tag > 0.88 && tag < 0.96;
        let is_asphalt = !is_paver && srgb_lum < 0.34 && sat < 0.16;
        if (is_paver) {
            if (detail_fade > 0.01) {
                // Procedural Indian interlocking concrete paver-block pattern:
                // staggered zig-zag beveled tiles with sand joints and subtle monsoon weathering
                let p_scale = 4.2;
                let row_f = wp.z * p_scale;
                let row_id = floor(row_f);
                let fy = fract(row_f);
                let row_parity = row_id - floor(row_id * 0.5) * 2.0;
                let interlock = 0.08 * sin(fy * PI * 2.0);
                let col_f = wp.x * p_scale + row_parity * 0.5 + interlock;
                let col_id = floor(col_f);
                let fx = fract(col_f);

                // Sand joint mask and chamfered block bevels
                let joint_x = smoothstep(0.032, 0.078, fx) * smoothstep(0.032, 0.078, 1.0 - fx);
                let joint_y = smoothstep(0.032, 0.078, fy) * smoothstep(0.032, 0.078, 1.0 - fy);
                let block_mask = joint_x * joint_y;

                // Subtle hexagonal/bevel edge shoulder highlight
                let bevel_x = smoothstep(0.14, 0.04, fx) - smoothstep(0.86, 0.96, fx);
                let bevel_z = smoothstep(0.14, 0.04, fy) - smoothstep(0.86, 0.96, fy);
                let pv_uv = wp.xz * 0.48;
                let pv_lod = clamp(log2(max(dist * 0.08, 1.0)), 0.0, 5.0);
                let pv_orm = textureSampleLevel(pbr_orm, surface_sampler, pv_uv, 3, pv_lod).rgb;
                N = perturb_normal_from_layer(N, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), pv_uv, 3, pv_lod, 0.38 * detail_fade);
                N = normalize(N + vec3<f32>(bevel_x, 0.0, bevel_z) * (0.22 * detail_fade));
                detail_ao *= mix(1.0, mix(0.78, 1.0, pv_orm.r), detail_fade);

                let tile_seed = hash21(vec2<f32>(col_id, row_id));
                let macro_w = fbm2(wp.xz * 0.38);
                let grit = noise2(wp.xz * 15.0);
                let tile_var = mix(0.90, 1.10, tile_seed) * (0.93 + 0.14 * macro_w) * (0.95 + 0.10 * grit);

                let sand_col = vec3<f32>(0.24, 0.22, 0.185) * (0.90 + 0.20 * grit);
                let paver_col = albedo * tile_var;
                albedo = mix(albedo, mix(sand_col, paver_col, block_mask), detail_fade);

                detail_ao = mix(1.0, mix(0.74, 1.0, block_mask), detail_fade);
                roughness = mix(0.94, 0.78, block_mask) * mix(0.92, 1.04, macro_w);
                f0_dielectric = 0.036;
                env_scale = 0.22;
            } else {
                roughness = 0.84;
                f0_dielectric = 0.036;
            }
        } else if (detail_fade > 0.01) {
            // Mipmapped ground textures sampled ONLY on upward-facing ground pixels
            let uv_near = wp.xz * 0.14;
            let uv_far = wp.xz * 0.037 + vec2<f32>(0.37, 0.61);
            let lod_near = clamp(log2(max(dist * 0.09, 1.0)), 0.0, 5.0);
            let lod_far = clamp(log2(max(dist * 0.03, 1.0)), 0.0, 5.0);

            let is_grass = smoothstep(0.015, 0.08, albedo.g - max(albedo.r, albedo.b));
            let is_dirt = smoothstep(0.03, 0.14, albedo.r - albedo.b) * (1.0 - is_grass);

            let T_up = vec3<f32>(1.0, 0.0, 0.0);
            let B_up = vec3<f32>(0.0, 0.0, 1.0);
            let macro_n = fbm2(wp.xz * 0.26);

            if (is_asphalt) {
                // Layer 2: Real CC0 Poly Haven asphalt_02 (albedo + normal + ORM) + tire-track polish
                let asp_uv = wp.xz * 0.28;
                let asp_alb = textureSampleLevel(pbr_albedo, surface_sampler, asp_uv, 2, lod_near).rgb;
                let asp_orm = textureSampleLevel(pbr_orm, surface_sampler, asp_uv, 2, lod_near).rgb;
                let tire_wear = smoothstep(0.32, 0.72, fbm2(wp.xz * vec2<f32>(0.18, 0.42)));
                let tar_patch = smoothstep(0.62, 0.82, macro_n);
                let asp_mod = mix(vec3<f32>(1.0), asp_alb * 2.15, detail_fade * 0.62);
                albedo *= asp_mod * mix(1.0, 0.86, tar_patch * detail_fade * 0.5);
                N = perturb_normal_from_layer(N, T_up, B_up, asp_uv, 2, lod_near, 0.55 * detail_fade);
                detail_ao = mix(1.0, mix(0.76, 1.0, asp_orm.r), detail_fade);
                roughness = mix(clamp(asp_orm.g, 0.42, 0.88), 0.36, tire_wear * 0.65 + tar_patch * 0.20);
                f0_dielectric = 0.044;
                env_scale = mix(0.30, 0.58, tire_wear);
            } else if (is_grass > 0.08) {
                // Layer 7: Real CC0 aerial_grass_rock
                let g_alb = mix(
                    textureSampleLevel(pbr_albedo, surface_sampler, uv_near, 7, lod_near).rgb,
                    textureSampleLevel(pbr_albedo, surface_sampler, uv_far, 7, lod_far).rgb,
                    0.38
                );
                let g_orm = textureSampleLevel(pbr_orm, surface_sampler, uv_near, 7, lod_near).rgb;
                albedo *= mix(vec3<f32>(1.0), g_alb * 1.65, is_grass * is_up * detail_fade * 0.72);
                N = perturb_normal_from_layer(N, T_up, B_up, uv_near, 7, lod_near, 0.42 * detail_fade * is_grass);
                detail_ao = mix(1.0, mix(0.75, 1.0, g_orm.r), detail_fade * is_grass);
                roughness = clamp(g_orm.g, 0.76, 0.96);
            } else if (is_dirt > 0.08) {
                // Layer 6: Real CC0 red_mud_stones (Assam laterite)
                let d_alb = mix(
                    textureSampleLevel(pbr_albedo, surface_sampler, uv_near * 1.2, 6, lod_near).rgb,
                    textureSampleLevel(pbr_albedo, surface_sampler, uv_far * 1.2, 6, lod_far).rgb,
                    0.38
                );
                let d_orm = textureSampleLevel(pbr_orm, surface_sampler, uv_near * 1.2, 6, lod_near).rgb;
                albedo *= mix(vec3<f32>(1.0), d_alb * 1.55, is_dirt * is_up * detail_fade * 0.76);
                N = perturb_normal_from_layer(N, T_up, B_up, uv_near * 1.2, 6, lod_near, 0.52 * detail_fade * is_dirt);
                detail_ao = mix(1.0, mix(0.72, 1.0, d_orm.r), detail_fade * is_dirt);
                roughness = clamp(d_orm.g, 0.74, 0.96);
            } else {
                // Layer 5: Real CC0 concrete_wall_008 (concrete rooftops, urban aprons, curbs, flyover decks)
                let c_uv = wp.xz * 0.26;
                let c_alb = textureSampleLevel(pbr_albedo, surface_sampler, c_uv, 5, lod_near).rgb;
                let c_orm = textureSampleLevel(pbr_orm, surface_sampler, c_uv, 5, lod_near).rgb;
                albedo *= mix(vec3<f32>(1.0), c_alb * 1.38, detail_fade * 0.60);
                N = perturb_normal_from_layer(N, T_up, B_up, c_uv, 5, lod_near, 0.45 * detail_fade);
                detail_ao = mix(1.0, mix(0.76, 1.0, c_orm.r), detail_fade);
                if (sat < 0.18) {
                    let gx = smoothstep(0.02, 0.055, abs(fract(wp.x * 0.45) - 0.5));
                    let gz = smoothstep(0.02, 0.055, abs(fract(wp.z * 0.45) - 0.5));
                    albedo *= mix(0.86, 1.0, mix(1.0, min(gx, gz), detail_fade * 0.55));
                }
                roughness = clamp(c_orm.g, 0.70, 0.94);
            }
        } else if (is_asphalt) {
            roughness = 0.60;
            f0_dielectric = 0.042;
        }
    } else {
        // Vertical architectural surfaces: Assam stucco plaster, monsoon damp streaks,
        // exposed running-bond red brick, corrugated metal rolling shutters, and glossy signboards.
        let horiz_len = length(vec2<f32>(N_geom.x, N_geom.z));
        let wall_t = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(-N_geom.z, 0.0, N_geom.x) / max(horiz_len, 0.001), horiz_len > 0.01);
        let wall_u = dot(wp, wall_t);
        let wall_uv = vec2<f32>(wall_u, wp.y);

        let is_brick = srgb_col.r > 0.52 && srgb_col.g < 0.36 && srgb_col.b < 0.28;
        let is_shutter = !is_brick && srgb_lum < 0.42 && sat < 0.28;
        let is_signboard = !is_brick && sat > 0.48 && c_max > 0.38;

        if (is_signboard) {
            // Vivid saturated shop signboard fascia: taut semi-glossy vinyl/acrylic specular
            roughness = 0.28;
            f0_dielectric = 0.055;
            env_scale = 0.46;
            if (detail_fade > 0.02) {
                let sheen_var = (noise2(wall_uv * 2.5) - 0.5) * 0.05;
                albedo *= 1.0 + sheen_var * detail_fade;
            }
        } else if (is_shutter) {
            // Corrugated steel ground-floor rolling shutter: crisp horizontal slat ribbing
            let slat_phase = wp.y * 58.0;
            let slat_wave = cos(slat_phase);
            let slat_ridge = 0.5 + 0.5 * sin(slat_phase);
            if (detail_fade > 0.02) {
                N = normalize(N + vec3<f32>(0.0, slat_wave * 0.34 * detail_fade, 0.0));
                let wear = fbm2(wall_uv * 1.8);
                albedo *= mix(1.0, mix(0.78, 1.12, slat_ridge) * (0.90 + 0.20 * wear), detail_fade);
                detail_ao = mix(1.0, 0.78 + 0.22 * slat_ridge, detail_fade);
            }
            roughness = mix(0.48, 0.32, slat_ridge);
            metallic = 0.55;
            f0_dielectric = 0.05;
            env_scale = 0.48;
        } else {
            // Weathered Assam plaster / exposed red brick walls
            roughness = 0.88;
            f0_dielectric = 0.03;

            // Periodic floor-slab / chajja / parapet height cue (~3.1m per floor)
            let floor_f = fract(wp.y / 3.1);
            let under_ledge = smoothstep(0.62, 0.98, floor_f);
            let base_damp = smoothstep(0.30, 0.0, floor_f) * 0.45 + (1.0 - smoothstep(0.0, 2.4, wp.y)) * 0.55;

            if (detail_fade > 0.02) {
                let wall_lod = clamp(log2(max(dist * 0.08, 1.0)), 0.0, 5.0);
                let wall_b = vec3<f32>(0.0, 1.0, 0.0);
                let is_wood_trim = !is_brick && srgb_lum < 0.34 && srgb_col.r > srgb_col.b * 1.18;

                if (is_brick) {
                    // Layer 1: Real CC0 Poly Haven red_brick_03 (albedo + normal + ORM)
                    let b_uv = wall_uv * 0.42;
                    let b_alb = textureSampleLevel(pbr_albedo, surface_sampler, b_uv, 1, wall_lod).rgb;
                    let b_orm = textureSampleLevel(pbr_orm, surface_sampler, b_uv, 1, wall_lod).rgb;
                    albedo = mix(albedo, b_alb * 1.18, detail_fade * 0.82);
                    N = perturb_normal_from_layer(N, wall_t, wall_b, b_uv, 1, wall_lod, 0.72 * detail_fade);
                    roughness = clamp(b_orm.g, 0.72, 0.96);
                    detail_ao = mix(1.0, mix(0.68, 1.0, b_orm.r), detail_fade);
                } else if (is_wood_trim) {
                    // Layer 9: Real CC0 Poly Haven dark_wood (Assam-type ekra teak framing)
                    let w_uv = wall_uv * 0.55;
                    let w_alb = textureSampleLevel(pbr_albedo, surface_sampler, w_uv, 9, wall_lod).rgb;
                    let w_orm = textureSampleLevel(pbr_orm, surface_sampler, w_uv, 9, wall_lod).rgb;
                    albedo = mix(albedo, albedo * w_alb * 2.1, detail_fade * 0.65);
                    N = perturb_normal_from_layer(N, wall_t, wall_b, w_uv, 9, wall_lod, 0.55 * detail_fade);
                    roughness = clamp(w_orm.g, 0.58, 0.92);
                    detail_ao = mix(1.0, mix(0.74, 1.0, w_orm.r), detail_fade);
                } else {
                    // Layer 0: Real CC0 Poly Haven plastered_wall_02 + monsoon rainwater/algae streaks
                    let p_uv = wall_uv * 0.32;
                    let p_alb = textureSampleLevel(pbr_albedo, surface_sampler, p_uv, 0, wall_lod).rgb;
                    let p_orm = textureSampleLevel(pbr_orm, surface_sampler, p_uv, 0, wall_lod).rgb;
                    let p_lum = dot(p_alb, vec3<f32>(0.299, 0.587, 0.114));
                    let p_micro = clamp(p_lum * 1.45, 0.72, 1.24);

                    let drip_macro = fbm2(vec2<f32>(wall_u * 2.2, wp.y * 0.14));
                    let drip_fine = noise2(vec2<f32>(wall_u * 6.4, wp.y * 0.26));
                    let streak_raw = smoothstep(0.42, 0.84, drip_macro * 0.65 + drip_fine * 0.35);
                    let damp_zone = clamp(0.38 + 0.62 * max(under_ledge, base_damp), 0.0, 1.0);
                    let damp_mask = streak_raw * damp_zone * detail_fade;

                    let damp_tint = mix(vec3<f32>(1.0), vec3<f32>(0.76, 0.74, 0.67), damp_mask * 0.70);
                    albedo = albedo * mix(1.0, p_micro, detail_fade * 0.72) * damp_tint;
                    N = perturb_normal_from_layer(N, wall_t, wall_b, p_uv, 0, wall_lod, 0.50 * detail_fade);
                    roughness = mix(clamp(p_orm.g, 0.72, 0.95), 0.62, damp_mask);
                    detail_ao = mix(1.0, mix(0.78, 1.0, p_orm.r), detail_fade);
                }

                // Subtle crevice darkening directly beneath chajjas / floor ledges
                detail_ao *= 1.0 - under_ledge * 0.18 * detail_fade;
            }
        }
    }

    let n_dot_l = max(dot(N, L), 0.0);
    let shadow = sample_shadow_csm(wp, N_geom, max(dot(N_geom, L), 0.0));

    // Architectural Contact & Overhang AO:
    // Deepens balcony/chajja undersides (N.y < 0) and ground plinth contact so architectural depth pops
    let overhang_ao = mix(0.42, 1.0, smoothstep(-0.72, 0.18, N_geom.y));
    let ground_plinth_ao = mix(0.84, 1.0, smoothstep(0.0, 1.4, wp.y));
    let contact_ao = overhang_ao * select(1.0, ground_plinth_ao, is_up < 0.45 && !is_water) * detail_ao;

    // Calibrated Hemisphere Ambient: cool Assam sky dome vs warm laterite earth bounce
    // Tighter fill ratio prevents midday washout while preserving open, readable shadow tones
    // Real Poly Haven HDRI Diffuse Irradiance IBL blended with warm Assam laterite bounce
    let hemi = 0.5 + 0.5 * N.y;
    let day_sun_k = clamp(frame.sun_dir.y * 2.2, 0.0, 1.0);
    let irr_uv = dir_to_equirect_uv(N);
    let hdri_irr = textureSampleLevel(env_irr_tex, env_sampler, irr_uv, 0.0).rgb * (0.30 + 0.70 * day_sun_k);
    let laterite_bounce = vec3<f32>(0.18, 0.11, 0.07) * frame.sun_color.rgb * (0.24 + 0.76 * day_sun_k)
        + frame.ambient_color.rgb * vec3<f32>(0.16, 0.13, 0.11);
    let sky_ambient = mix(frame.ambient_color.rgb * vec3<f32>(0.76, 0.85, 0.98), hdri_irr * 1.15, 0.55);
    let ambient = mix(laterite_bounce, sky_ambient, hemi) * contact_ao;

    // Direct sun radiance with crisp sunlit-vs-shadow separation
    let sun_radiance = frame.sun_color.rgb * frame.sun_color.a * 1.14;
    let wrap_ndl = select(n_dot_l, clamp((dot(N, L) + 0.30) / 1.30, 0.0, 1.0), in.foliage_flag > 0.15);
    let shadow_term = mix(0.015, 1.0, shadow);
    let diffuse = sun_radiance * wrap_ndl * shadow_term;

    // Sunlit subsurface scatter through foliage leaves
    let back_scatter = pow(max(dot(-V, L), 0.0), 4.0) * in.foliage_flag * 0.38 * shadow;
    let sss = albedo * sun_radiance * back_scatter;

    // Physically based Cook-Torrance GGX specular + Schlick Fresnel environment reflection
    let f0 = mix(vec3<f32>(f0_dielectric), albedo, metallic);
    let spec_brdf = eval_ggx_specular(N, V, L, roughness, f0);
    let specular = sun_radiance * spec_brdf * n_dot_l * shadow;

    let n_dot_v = max(dot(N, V), 0.0);
    let fresnel_env = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - n_dot_v, 5.0);
    // Real Poly Haven HDRI Specular IBL Reflection with roughness-driven mip lookup
    let refl_dir = reflect(-V, N);
    let refl_uv = dir_to_equirect_uv(refl_dir);
    let refl_mip = clamp(roughness * 6.0, 0.0, 6.0);
    let hdri_spec = textureSampleLevel(env_spec_tex, env_sampler, refl_uv, refl_mip).rgb * (0.25 + 0.85 * day_sun_k);
    let refl_sky_t = clamp(refl_dir.y * 0.85 + 0.22, 0.0, 1.0);
    let fallback_sky = mix(frame.fog_color.rgb, frame.ambient_color.rgb * vec3<f32>(0.90, 1.26, 1.82), refl_sky_t);
    let refl_sky = mix(fallback_sky, hdri_spec * 1.45, 0.78);
    let sky_refl = refl_sky * fresnel_env * (1.0 - roughness * 0.72) * env_scale * contact_ao;

    // Dusk/Night warm sodium-vapor streetlamp pools & Guwahati bazaar glow + Golden-hour warm rim
    let night_glow = max(smoothstep(16.8, 19.2, hour), 1.0 - smoothstep(5.0, 7.0, hour));
    let golden_k = max(
        smoothstep(5.3, 6.4, hour) * (1.0 - smoothstep(7.2, 8.6, hour)),
        smoothstep(16.2, 17.6, hour) * (1.0 - smoothstep(18.4, 19.8, hour))
    );
    var night_street_add = vec3<f32>(0.0);
    if (night_glow > 0.02 && !is_water && !is_emissive) {
        let cell = fract(wp.xz / 18.0) - vec2<f32>(0.5);
        let lamp_pool = exp(-dot(cell, cell) * 7.2);
        let street_mask = is_up * smoothstep(12.0, 1.0, wp.y);
        let bazaar_spill = smoothstep(5.5, 0.2, wp.y) * 0.14;
        night_street_add = albedo * vec3<f32>(1.0, 0.72, 0.34) * (lamp_pool * 0.44 * street_mask + bazaar_spill) * night_glow * detail_fade;
    }
    let golden_rim = vec3<f32>(1.15, 0.60, 0.24)
        * pow(1.0 - n_dot_v, 3.0)
        * clamp(dot(N, L) * 0.5 + 0.5, 0.0, 1.0)
        * (0.24 * golden_k * shadow_term)
        * contact_ao;

    let k_d = (vec3<f32>(1.0) - f0) * (1.0 - metallic);
    var lit = albedo * k_d * (ambient + diffuse) + sss + specular + sky_refl + emissive_add + night_street_add + golden_rim;

    // Height-aware atmospheric perspective (keeps midday foreground/midground crisp while blending distant hills)
    let fog_density = frame.params.x;
    let fog_dist = max(dist - 46.0, 0.0);
    let height_atten = exp(-max(wp.y - 8.0, 0.0) * 0.0095);
    let eff_density = fog_density * mix(0.50, 0.92, height_atten);
    let fog_factor = clamp(1.0 - exp(-pow(fog_dist * eff_density, 1.42)), 0.0, 0.985);

    let view_dir = to_cam / max(dist, 0.0001);
    let sun_align = max(dot(view_dir, L), 0.0);
    let haze_col = mix(frame.fog_color.rgb, frame.sun_color.rgb * 1.08, pow(sun_align, 6.0) * 0.25);

    lit = mix(lit, haze_col, fog_factor);

    // Output linear HDR (tone mapping & bloom happen in post.wgsl)
    return vec4<f32>(max(lit, vec3<f32>(0.0)), clamp(dist, 0.1, 4000.0));
}
