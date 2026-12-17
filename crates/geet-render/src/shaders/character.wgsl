// Dedicated GPU-Skinned PBR Character Shader (Geetanagar 3D)
// - Full 4-bone linear blend skinning (JOINTS_0 / WEIGHTS_0) + rigid bone attachment for hair/beards
// - Animated 2-cascade shadow casting (vs_shadow_c0 / vs_shadow_c1)
// - Embedded glTF PBR textures (sRGB albedo + linear normal map) + HDRI IBL + Cook-Torrance GGX
// - Culturally authentic Guwahati regional garment shading on CC0 anatomical base bodies
// - Pass-through ExternalPbr mode for drop-in pre-clothed MakeHuman/MPFB2 realistic GLBs
// - NEVER samples world building/brick/grass/asphalt procedural textures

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

struct CharacterInstance {
    model: mat4x4<f32>,
    // xyz = 1.0 / scale (for exact normal transformation under non-uniform body proportions), w = bone_base (u32 as f32)
    inv_scale_and_bone_base: vec4<f32>,
    // rgb = linear skin tone tint, a = height_ref (bind-pose height in meters, e.g. 1.81)
    skin_tint_and_href: vec4<f32>,
    // rgb = linear upper garment color, a = upper_style (0=tshirt, 1=kurta/kameez, 2=formal_shirt, 3=saree/mekhela, 4=vest/sleeveless, 5=jersey)
    upper_color_and_style: vec4<f32>,
    // rgb = linear lower garment color, a = lower_style (0=trousers/jeans, 1=skirt/mekhela/saree, 2=shorts, 3=dhoti/lungi)
    lower_color_and_style: vec4<f32>,
    // rgb = linear accent/gamosa/dupatta/belt color, a = accent_style (0=none, 1=gamosa_scarf, 2=saree_pallu_border, 3=tie/collar_stripe, 4=reflective_vest)
    accent_color_and_style: vec4<f32>,
    // rgb = linear hair/eyebrow color, a = outfit_mode (0=ExternalPbr pass-through, 1=RegionalBaseBody)
    hair_color_and_mode: vec4<f32>,
    // rgb = linear footwear color, a = seed_hash (0..1 for subtle fabric grain variation)
    shoe_color_and_seed: vec4<f32>,
};

struct CharacterMaterialUniform {
    base_color_factor: vec4<f32>,
    // x = metallic, y = roughness, z = normal_scale, w = material_kind (0=body, 1=eyes, 2=eyebrows, 3=hair, 4=external_pbr)
    pbr_params: vec4<f32>,
    // x = alpha_cutoff, y = rigid_joint_index (-1.0 = skinned, >= 0.0 = rigid attach to bone), z = unused, w = unused
    extra: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(1) @binding(0)
var<storage, read> bone_matrices: array<mat4x4<f32>>;

@group(1) @binding(1)
var<storage, read> char_instances: array<CharacterInstance>;

@group(1) @binding(2)
var char_albedo: texture_2d<f32>;

@group(1) @binding(3)
var char_normal: texture_2d<f32>;

@group(1) @binding(4)
var char_sampler: sampler;

@group(1) @binding(5)
var<uniform> mat_params: CharacterMaterialUniform;

@group(2) @binding(0)
var shadow_tex: texture_depth_2d_array;

@group(2) @binding(1)
var shadow_sampler: sampler_comparison;

@group(3) @binding(0)
var pbr_albedo_unused: texture_2d_array<f32>;
@group(3) @binding(1)
var pbr_normal_unused: texture_2d_array<f32>;
@group(3) @binding(2)
var pbr_orm_unused: texture_2d_array<f32>;
@group(3) @binding(3)
var env_spec_tex: texture_2d<f32>;
@group(3) @binding(4)
var env_irr_tex: texture_2d<f32>;
@group(3) @binding(5)
var surface_sampler_unused: sampler;
@group(3) @binding(6)
var env_sampler: sampler;

struct SkinnedVertexInput {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) joints: vec4<u32>,
    @location(4) weights: vec4<f32>,
};

struct SlotInstanceInput {
    @location(5) slot_idx: u32,
};

struct CharVsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) bind_pos: vec3<f32>,
    @location(4) @interpolate(flat) slot_idx: u32,
};

const PI: f32 = 3.14159265;

fn compute_skin_matrix(in: SkinnedVertexInput, bone_base: u32) -> mat4x4<f32> {
    if (mat_params.extra.y >= -0.5) {
        let j = u32(mat_params.extra.y + 0.5);
        return bone_matrices[bone_base + j];
    }
    let w = in.weights;
    let w_sum = w.x + w.y + w.z + w.w;
    if (w_sum < 1e-5) {
        return mat4x4<f32>(
            vec4<f32>(1.0, 0.0, 0.0, 0.0),
            vec4<f32>(0.0, 1.0, 0.0, 0.0),
            vec4<f32>(0.0, 0.0, 1.0, 0.0),
            vec4<f32>(0.0, 0.0, 0.0, 1.0),
        );
    }
    let inv_w = 1.0 / w_sum;
    let m0 = bone_matrices[bone_base + in.joints.x] * (w.x * inv_w);
    let m1 = bone_matrices[bone_base + in.joints.y] * (w.y * inv_w);
    let m2 = bone_matrices[bone_base + in.joints.z] * (w.z * inv_w);
    let m3 = bone_matrices[bone_base + in.joints.w] * (w.w * inv_w);
    return m0 + m1 + m2 + m3;
}

@vertex
fn vs_char(in: SkinnedVertexInput, slot: SlotInstanceInput) -> CharVsOut {
    let inst = char_instances[slot.slot_idx];
    let bone_base = u32(inst.inv_scale_and_bone_base.w + 0.5);
    let skin_mat = compute_skin_matrix(in, bone_base);

    let skinned_pos = (skin_mat * vec4<f32>(in.pos, 1.0)).xyz;
    let skin_rot = mat3x3<f32>(skin_mat[0].xyz, skin_mat[1].xyz, skin_mat[2].xyz);
    let skinned_n = normalize(skin_rot * in.normal);

    let world_p = (inst.model * vec4<f32>(skinned_pos, 1.0)).xyz;
    // Exact normal transformation for (potentially non-uniform) character scale
    let model_rot_scale = mat3x3<f32>(
        inst.model[0].xyz * inst.inv_scale_and_bone_base.x * inst.inv_scale_and_bone_base.x,
        inst.model[1].xyz * inst.inv_scale_and_bone_base.y * inst.inv_scale_and_bone_base.y,
        inst.model[2].xyz * inst.inv_scale_and_bone_base.z * inst.inv_scale_and_bone_base.z,
    );
    let world_n = normalize(model_rot_scale * skinned_n);

    var out: CharVsOut;
    out.clip_pos = frame.view_proj * vec4<f32>(world_p, 1.0);
    out.world_pos = world_p;
    out.world_normal = world_n;
    out.uv = in.uv;
    out.bind_pos = in.pos;
    out.slot_idx = slot.slot_idx;
    return out;
}

@vertex
fn vs_char_shadow_c0(in: SkinnedVertexInput, slot: SlotInstanceInput) -> @builtin(position) vec4<f32> {
    let inst = char_instances[slot.slot_idx];
    let bone_base = u32(inst.inv_scale_and_bone_base.w + 0.5);
    let skin_mat = compute_skin_matrix(in, bone_base);
    let skinned_pos = (skin_mat * vec4<f32>(in.pos, 1.0)).xyz;
    let world_p = (inst.model * vec4<f32>(skinned_pos, 1.0)).xyz;
    return frame.light_view_proj_0 * vec4<f32>(world_p, 1.0);
}

@vertex
fn vs_char_shadow_c1(in: SkinnedVertexInput, slot: SlotInstanceInput) -> @builtin(position) vec4<f32> {
    let inst = char_instances[slot.slot_idx];
    let bone_base = u32(inst.inv_scale_and_bone_base.w + 0.5);
    let skin_mat = compute_skin_matrix(in, bone_base);
    let skinned_pos = (skin_mat * vec4<f32>(in.pos, 1.0)).xyz;
    let world_p = (inst.model * vec4<f32>(skinned_pos, 1.0)).xyz;
    return frame.light_view_proj_1 * vec4<f32>(world_p, 1.0);
}

// 3x3 PCF shadow cascade lookup (matches world.wgsl)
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

    let wp_c0 = world_pos + N * (0.025 + 0.055 * slope);
    let p0 = project_cascade(wp_c0, frame.light_view_proj_0);
    let edge0 = max(abs(p0.x - 0.5), abs(p0.y - 0.5)) * 2.0;
    let in_c0 = p0.w > 0.0001 && edge0 < 0.97 && p0.z > 0.0 && p0.z < 1.0;

    let bias0 = 0.00016 + 0.00028 * slope;
    let bias1 = 0.00034 + 0.00058 * slope;

    if (in_c0 && edge0 < 0.78) {
        return pcf_cascade(p0.xy, clamp(p0.z - bias0, 0.0, 1.0), 0, texel);
    }

    let wp_c1 = world_pos + N * (0.10 + 0.20 * slope);
    let p1 = project_cascade(wp_c1, frame.light_view_proj_1);
    let edge1 = max(abs(p1.x - 0.5), abs(p1.y - 0.5)) * 2.0;
    let in_c1 = p1.w > 0.0001 && edge1 < 0.97 && p1.z > 0.0 && p1.z < 1.0;

    var s1 = 1.0;
    if (in_c1) {
        let raw_s1 = pcf_cascade(p1.xy, clamp(p1.z - bias1, 0.0, 1.0), 1, texel);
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

fn dir_to_equirect_uv(d: vec3<f32>) -> vec2<f32> {
    let u = atan2(d.z, d.x) / (2.0 * PI) + 0.5;
    let v = acos(clamp(d.y, -1.0, 1.0)) / PI;
    return vec2<f32>(u, v);
}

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

    let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
    let g_v = n_dot_v / (n_dot_v * (1.0 - k) + k);
    let g_l = n_dot_l / (n_dot_l * (1.0 - k) + k);
    let g_term = g_v * g_l;

    let f_term = f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - v_dot_h, 0.0, 1.0), 5.0);
    return (d_term * g_term * f_term) / (4.0 * n_dot_v * n_dot_l + 0.001);
}

// Screen-space cotangent frame for normal mapping without requiring TANGENT vertex attribute.
// Derivatives (dp1, dp2, duv1, duv2) MUST be evaluated in uniform control flow at the top of fs_char.
fn perturb_normal_cotangent(
    N: vec3<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    map_n: vec3<f32>,
    strength: f32,
) -> vec3<f32> {
    if (strength <= 0.001) {
        return N;
    }
    let dp2perp = cross(dp2, N);
    let dp1perp = cross(N, dp1);
    let T = dp2perp * duv1.x + dp1perp * duv2.x;
    let B = dp2perp * duv1.y + dp1perp * duv2.y;
    let invmax = inverseSqrt(max(dot(T, T), dot(B, B)) + 1e-8);
    let T_n = T * invmax;
    let B_n = B * invmax;

    let n_ts = vec3<f32>((map_n.xy * 2.0 - 1.0) * strength, max(map_n.z * 2.0 - 1.0, 0.05));
    return normalize(T_n * n_ts.x + B_n * n_ts.y + N * n_ts.z);
}

@fragment
fn fs_char(in: CharVsOut) -> @location(0) vec4<f32> {
    // Evaluate all implicit-derivative operations in uniform control flow before any branch or discard
    let tex_albedo = textureSample(char_albedo, char_sampler, in.uv);
    let tex_normal = textureSample(char_normal, char_sampler, in.uv).xyz;
    let dp1 = dpdx(in.world_pos);
    let dp2 = dpdy(in.world_pos);
    let duv1 = dpdx(in.uv);
    let duv2 = dpdy(in.uv);

    let inst = char_instances[in.slot_idx];

    let alpha = tex_albedo.a * mat_params.base_color_factor.a;
    if (mat_params.extra.x > 0.0 && alpha < mat_params.extra.x) {
        discard;
    }

    let mat_kind = i32(mat_params.pbr_params.w + 0.5);
    let outfit_mode = i32(inst.hair_color_and_mode.w + 0.5);

    var albedo = tex_albedo.rgb * mat_params.base_color_factor.rgb;
    var roughness = clamp(mat_params.pbr_params.y, 0.08, 0.98);
    var metallic = clamp(mat_params.pbr_params.x, 0.0, 1.0);
    var normal_strength = mat_params.pbr_params.z;
    var sss_amount = 0.0; // subtle subsurface wrap lighting for realistic skin

    if (mat_kind == 1) {
        // Eyes: glossy realistic cornea with crisp specular highlight
        roughness = 0.12;
        metallic = 0.0;
        normal_strength = 0.0;
    } else if (mat_kind == 2) {
        // Eyebrows: hair-matched natural dark tone
        albedo = inst.hair_color_and_mode.rgb * 0.72;
        roughness = 0.84;
        normal_strength = 0.0;
    } else if (mat_kind == 3) {
        // Hair & Beard: embedded hair texture tinted with natural South Asian hair tone + soft sheen
        let tex_lum = clamp(dot(tex_albedo.rgb, vec3<f32>(0.299, 0.587, 0.114)), 0.35, 1.25);
        albedo = inst.hair_color_and_mode.rgb * mix(0.65, 1.35, tex_lum);
        roughness = 0.48;
        normal_strength = 0.35;
    } else if (mat_kind == 0 && outfit_mode == 1) {
        // CC0 anatomical base body: apply realistic South Asian skin tone + woven regional Guwahati garments
        let h_ref = max(inst.skin_tint_and_href.w, 1.5);
        let yn = clamp(in.bind_pos.y / h_ref, 0.0, 1.0);
        let ax = abs(in.bind_pos.x);
        let upper_style = i32(inst.upper_color_and_style.w + 0.5);
        let lower_style = i32(inst.lower_color_and_style.w + 0.5);
        let accent_style = i32(inst.accent_color_and_style.w + 0.5);

        // Preserve subtle anatomical shading from the embedded 1024x1024 skin texture
        let base_lum = clamp(dot(tex_albedo.rgb, vec3<f32>(0.299, 0.587, 0.114)) / 0.22, 0.72, 1.22);
        let skin_col = inst.skin_tint_and_href.rgb * base_lum;

        // Subtle woven cloth micro-texture (cotton/silk weave in bind space)
        let weave_u = sin(in.bind_pos.x * 165.0 + in.bind_pos.z * 95.0) * 0.5 + 0.5;
        let weave_v = sin(in.bind_pos.y * 165.0) * 0.5 + 0.5;
        let fabric_grain = 0.95 + 0.08 * (weave_u * 0.5 + weave_v * 0.5);

        // Neckline shape (slight V/round dip in front +Z)
        let is_front = smoothstep(-0.04, 0.08, in.bind_pos.z);
        let neck_dip = is_front * (1.0 - smoothstep(0.0, 0.11, ax)) * 0.038;
        let collar_y = 0.795 - neck_dip;

        // Sleeve reach along extended T-pose arms (|x| from ~0.22 shoulder to ~0.88 hand)
        let sleeve_limit = select(
            select(0.42, 0.74, upper_style == 1 || upper_style == 2), // kurta/formal = long sleeve
            select(0.24, 0.36, upper_style == 3),                     // vest/sleeveless vs saree blouse
            upper_style == 3 || upper_style == 4
        );

        // Upper garment bottom hem (kurta/kameez reaches mid-thigh; shirt/tshirt stops at waist)
        let upper_hem = select(0.515, 0.365, upper_style == 1);
        let in_arm = ax > 0.21;
        let in_upper = (yn <= collar_y && yn >= upper_hem && (!in_arm || ax <= sleeve_limit));

        // Lower garment zone (waist down to ankle or knee for shorts)
        let lower_hem = select(0.068, 0.265, lower_style == 2); // shorts stop at knee
        let in_lower = (yn < upper_hem && yn >= lower_hem && !in_arm);

        // Footwear (shoes / sandals on feet below ankle)
        let in_shoe = (yn < 0.056 && !in_arm);

        // Start with realistic skin
        albedo = skin_col;
        roughness = 0.56;
        sss_amount = 0.22;

        if (in_shoe) {
            albedo = inst.shoe_color_and_seed.rgb * (0.92 + 0.10 * weave_u);
            roughness = 0.52;
            sss_amount = 0.0;
            normal_strength = 0.25;
        } else if (in_lower) {
            var lc = inst.lower_color_and_style.rgb * fabric_grain;
            // Subtle saree / mekhela chador woven gold/crimson hem border
            if (lower_style == 1 && yn < lower_hem + 0.055) {
                lc = mix(lc, inst.accent_color_and_style.rgb, 0.78);
            }
            // Waistband / belt line
            if (yn > upper_hem - 0.025 && upper_style != 1) {
                lc = mix(lc, vec3<f32>(0.06, 0.045, 0.035), 0.75);
            }
            albedo = lc;
            roughness = 0.84;
            sss_amount = 0.0;
            normal_strength = 0.32;
        } else if (in_upper) {
            var uc = inst.upper_color_and_style.rgb * fabric_grain;

            // Regional Guwahati accents:
            // 1 = Assamese Gamosa scarf draped around neck/chest (white cotton + red border)
            if (accent_style == 1 && ax < 0.15 && ax > 0.035 && yn > 0.54 && yn < collar_y + 0.01) {
                let gamosa_stripe = smoothstep(0.038, 0.052, ax) * (1.0 - smoothstep(0.115, 0.132, ax));
                let gamosa_red = vec3<f32>(0.72, 0.05, 0.06);
                let gamosa_white = vec3<f32>(0.88, 0.85, 0.80);
                uc = mix(gamosa_red, gamosa_white, gamosa_stripe);
            }
            // 2 = Saree pallu / Mekhela Chador diagonal drape across torso
            if (accent_style == 2 && !in_arm) {
                let diag = (yn - 0.52) * 1.15 - in.bind_pos.x * 1.45;
                if (abs(diag) < 0.13) {
                    let border = smoothstep(0.095, 0.115, abs(diag));
                    uc = mix(inst.accent_color_and_style.rgb * fabric_grain, vec3<f32>(0.76, 0.56, 0.14), border * 0.75);
                }
            }
            // 3 = Formal tie / school collar stripe / kurta placket
            if (accent_style == 3 && is_front > 0.5 && ax < 0.032 && yn > 0.55 && yn < collar_y) {
                uc = inst.accent_color_and_style.rgb;
            }
            // 4 = Traffic police / construction hi-vis reflective vest stripes
            if (accent_style == 4 && !in_arm) {
                let h_stripe = abs(yn - 0.60) < 0.022 || abs(yn - 0.69) < 0.022;
                let v_stripe = abs(ax - 0.085) < 0.022 && yn > 0.54;
                if (h_stripe || v_stripe) {
                    uc = vec3<f32>(0.85, 0.90, 0.16);
                }
            }

            albedo = uc;
            roughness = 0.82;
            sss_amount = 0.0;
            normal_strength = 0.35;
        }
    }

    let N_geom = normalize(in.world_normal);
    let N = perturb_normal_cotangent(N_geom, dp1, dp2, duv1, duv2, tex_normal, normal_strength);
    let L = normalize(frame.sun_dir.xyz);
    let to_cam = in.world_pos - frame.camera_pos.xyz;
    let dist = length(to_cam);
    let V = -to_cam / max(dist, 0.0001);

    let n_dot_l_raw = dot(N, L);
    let n_dot_l = max(n_dot_l_raw, 0.0);
    // Soft wrap diffuse for human skin so shadows on faces look natural and warm rather than harsh plastic
    let wrap_diffuse = clamp((n_dot_l_raw + sss_amount) / (1.0 + sss_amount), 0.0, 1.0);
    let shadow = sample_shadow_csm(in.world_pos, N_geom, n_dot_l);

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let sun_radiance = frame.sun_color.rgb * frame.sun_color.a;
    let k_s = f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - max(dot(N, V), 0.0), 0.0, 1.0), 5.0);
    let k_d = (vec3<f32>(1.0) - k_s) * (1.0 - metallic);

    let spec = eval_ggx_specular(N, V, L, roughness, f0);
    let sss_tint = vec3<f32>(1.0, 0.84, 0.74);
    let diffuse_term = mix(vec3<f32>(n_dot_l), vec3<f32>(wrap_diffuse) * sss_tint, step(0.01, sss_amount));
    let direct = (k_d * albedo / PI * diffuse_term + spec * n_dot_l) * sun_radiance * shadow;

    // Physically consistent HDRI IBL from PbrAssetBundle (never world wall/road textures)
    let irr_uv = dir_to_equirect_uv(N);
    let env_irr = textureSampleLevel(env_irr_tex, env_sampler, irr_uv, 0.0).rgb;
    let R = reflect(-V, N);
    let spec_uv = dir_to_equirect_uv(R);
    let spec_lod = clamp(roughness * 4.0, 0.0, 4.0);
    let env_spec = textureSampleLevel(env_spec_tex, env_sampler, spec_uv, spec_lod).rgb;

    let hemi = clamp(N.y * 0.5 + 0.5, 0.0, 1.0);
    let ground_bounce = vec3<f32>(0.16, 0.13, 0.10) * frame.ambient_color.rgb;
    let amb_light = mix(ground_bounce, frame.ambient_color.rgb * 1.15, hemi) + env_irr * 0.28;
    let ambient = k_d * albedo * amb_light + k_s * env_spec * (1.0 - roughness * 0.75) * 0.35;

    var color = direct + ambient;

    // Match world exponential atmospheric fog
    let fog_density = frame.params.x;
    let fog_k = 1.0 - exp(-pow(dist * fog_density, 1.65));
    color = mix(color, frame.fog_color.rgb, clamp(fog_k, 0.0, 0.92));

    return vec4<f32>(color, 1.0);
}
