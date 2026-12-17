//! GPU-Skinned PBR Character Rendering & Skeletal Animation System for Geetanagar 3D.
//!
//! Features:
//! - Full glTF 2.0 skeletal loader (indexed meshes, multi-primitive bodies, 65-bone armatures,
//!   inverse bind matrices, JOINTS_0/WEIGHTS_0, embedded sRGB albedo + linear normal textures)
//! - Rigid head-bone attachment for hairstyles and beards from `hair.glb`
//! - 19-clip skeletal animation state machine with smooth TRS/SLERP crossfading, speed-synced gait,
//!   independent per-NPC phase offsets, and distance-based LOD animation throttling
//! - Culturally authentic Guwahati population diversity (age, height, skin tone, hairstyles,
//!   Assamese traditional & everyday garments, named NPC signatures, scooter/two-wheeler riders)
//! - Batched instanced draw calls (~12 main pass, ~8 shadow pass) for stable 60+ FPS on RTX 4060

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI};
use std::path::Path;

use bytemuck::{Pod, Zeroable};
use geet_data::map_to_world;
use geet_sim::npcs::{Npc, NpcBehavior, NpcIdleState, NpcKind};
use geet_sim::{CameraMode, Simulation, VehicleKind};
use geet_world::{Aabb, QualityPreset};
use glam::{Mat4, Quat, Vec3};
use wgpu::util::DeviceExt;

use crate::camera::{aabb_in_frustum, CameraData};
use crate::pbr_assets::PbrAssetBundle;
use crate::shadow::ShadowSystem;

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// 65 skeletal skinning joints + 1 extra slot (index 65) storing the raw Head global transform
/// (without inverse bind matrix) for rigid hair & beard attachment.
pub const MAX_SKIN_JOINTS: usize = 65;
pub const HEAD_ATTACH_BONE_SLOT: usize = 65;
pub const BONES_PER_CHARACTER: usize = 66;
pub const MAX_ACTIVE_CHARACTERS: usize = 160;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct SkinnedVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub joints: [u32; 4],
    pub weights: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SlotInstanceRaw {
    slot_idx: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CharacterInstanceGpu {
    model: [[f32; 4]; 4],
    inv_scale_and_bone_base: [f32; 4],
    skin_tint_and_href: [f32; 4],
    upper_color_and_style: [f32; 4],
    lower_color_and_style: [f32; 4],
    accent_color_and_style: [f32; 4],
    hair_color_and_mode: [f32; 4],
    shoe_color_and_seed: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CharacterMaterialUniform {
    base_color_factor: [f32; 4],
    pbr_params: [f32; 4], // metallic, roughness, normal_scale, material_kind
    extra: [f32; 4],      // alpha_cutoff, rigid_joint_index, 0, 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnimClipId {
    Idle,
    Walk,
    WalkFormal,
    Jog,
    Sprint,
    SitIdle,
    SitTalk,
    IdleTalk,
    CrouchIdle,
    CrouchWalk,
    JumpStart,
    JumpLoop,
    JumpLand,
    SitEnter,
    SitExit,
    Driving,
    Interact,
    HitChest,
    HitHead,
}

impl AnimClipId {
    fn from_gltf_name(name: &str) -> Option<Self> {
        match name {
            "Idle_Loop" => Some(Self::Idle),
            "Walk_Loop" => Some(Self::Walk),
            "Walk_Formal_Loop" => Some(Self::WalkFormal),
            "Jog_Fwd_Loop" => Some(Self::Jog),
            "Sprint_Loop" => Some(Self::Sprint),
            "Sitting_Idle_Loop" => Some(Self::SitIdle),
            "Sitting_Talking_Loop" => Some(Self::SitTalk),
            "Idle_Talking_Loop" => Some(Self::IdleTalk),
            "Crouch_Idle_Loop" => Some(Self::CrouchIdle),
            "Crouch_Fwd_Loop" => Some(Self::CrouchWalk),
            "Jump_Start" => Some(Self::JumpStart),
            "Jump_Loop" => Some(Self::JumpLoop),
            "Jump_Land" => Some(Self::JumpLand),
            "Sitting_Enter" => Some(Self::SitEnter),
            "Sitting_Exit" => Some(Self::SitExit),
            "Driving_Loop" => Some(Self::Driving),
            "Interact" => Some(Self::Interact),
            "Hit_Chest" => Some(Self::HitChest),
            "Hit_Head" => Some(Self::HitHead),
            _ => None,
        }
    }

    pub fn is_looping(self) -> bool {
        !matches!(
            self,
            Self::JumpStart
                | Self::JumpLand
                | Self::SitEnter
                | Self::SitExit
                | Self::Interact
                | Self::HitChest
                | Self::HitHead
        )
    }
}

#[derive(Clone)]
struct KeyTrackVec3 {
    times: Vec<f32>,
    values: Vec<Vec3>,
    step: bool,
}

impl KeyTrackVec3 {
    fn sample(&self, t: f32) -> Vec3 {
        if self.values.is_empty() {
            return Vec3::ZERO;
        }
        if self.values.len() == 1 || t <= self.times[0] {
            return self.values[0];
        }
        let last = self.times.len() - 1;
        if t >= self.times[last] {
            return self.values[last];
        }
        let idx = self.times.partition_point(|&kt| kt <= t).saturating_sub(1).min(last - 1);
        if self.step {
            return self.values[idx];
        }
        let t0 = self.times[idx];
        let t1 = self.times[idx + 1];
        let alpha = if t1 > t0 { ((t - t0) / (t1 - t0)).clamp(0.0, 1.0) } else { 0.0 };
        self.values[idx].lerp(self.values[idx + 1], alpha)
    }
}

#[derive(Clone)]
struct KeyTrackQuat {
    times: Vec<f32>,
    values: Vec<Quat>,
    step: bool,
}

impl KeyTrackQuat {
    fn sample(&self, t: f32) -> Quat {
        if self.values.is_empty() {
            return Quat::IDENTITY;
        }
        if self.values.len() == 1 || t <= self.times[0] {
            return self.values[0];
        }
        let last = self.times.len() - 1;
        if t >= self.times[last] {
            return self.values[last];
        }
        let idx = self.times.partition_point(|&kt| kt <= t).saturating_sub(1).min(last - 1);
        if self.step {
            return self.values[idx];
        }
        let t0 = self.times[idx];
        let t1 = self.times[idx + 1];
        let alpha = if t1 > t0 { ((t - t0) / (t1 - t0)).clamp(0.0, 1.0) } else { 0.0 };
        slerp_shortest(self.values[idx], self.values[idx + 1], alpha)
    }
}

#[inline]
pub fn slerp_shortest(a: Quat, b: Quat, t: f32) -> Quat {
    let b_aligned = if a.dot(b) < 0.0 { -b } else { b };
    a.slerp(b_aligned, t.clamp(0.0, 1.0)).normalize()
}

#[derive(Clone)]
struct JointChannel {
    joint_idx: usize,
    translation: Option<KeyTrackVec3>,
    rotation: Option<KeyTrackQuat>,
    scale: Option<KeyTrackVec3>,
}

#[derive(Clone)]
pub struct AnimClip {
    pub duration: f32,
    channels: Vec<JointChannel>,
}

#[derive(Clone, Copy)]
struct JointPose {
    t: Vec3,
    r: Quat,
    s: Vec3,
}

#[derive(Clone)]
pub struct SkeletonData {
    pub joint_names: Vec<String>,
    pub parents: Vec<Option<usize>>,
    pub rest_t: Vec<Vec3>,
    pub rest_r: Vec<Quat>,
    pub rest_s: Vec<Vec3>,
    pub inv_bind_matrices: Vec<Mat4>,
    pub head_joint_idx: usize,
    pub eval_order: Vec<usize>,
}

impl SkeletonData {
    fn sample_clip_local(&self, clip: &AnimClip, time: f32, out: &mut [JointPose]) {
        for i in 0..self.joint_names.len() {
            out[i] = JointPose {
                t: self.rest_t[i],
                r: self.rest_r[i],
                s: self.rest_s[i],
            };
        }
        let t = if clip.duration > 1e-5 {
            time.rem_euclid(clip.duration)
        } else {
            0.0
        };
        for ch in &clip.channels {
            if ch.joint_idx >= out.len() {
                continue;
            }
            if let Some(ref tr) = ch.translation {
                out[ch.joint_idx].t = tr.sample(t);
            }
            if let Some(ref rot) = ch.rotation {
                out[ch.joint_idx].r = rot.sample(t);
            }
            if let Some(ref sc) = ch.scale {
                out[ch.joint_idx].s = sc.sample(t);
            }
        }
    }

    fn compute_skin_matrices(&self, local: &[JointPose], out_skin: &mut [Mat4]) {
        let n = self.joint_names.len().min(MAX_SKIN_JOINTS);
        let mut globals = [Mat4::IDENTITY; MAX_SKIN_JOINTS];
        for &j in &self.eval_order {
            if j >= n {
                continue;
            }
            let p = local[j];
            let local_m = Mat4::from_scale_rotation_translation(p.s, p.r, p.t);
            globals[j] = match self.parents[j] {
                Some(parent) if parent < n => globals[parent] * local_m,
                _ => local_m,
            };
        }
        for j in 0..n {
            out_skin[j] = globals[j] * self.inv_bind_matrices[j];
        }
        // Extra slot 65: raw global transform of Head joint for rigid hair/beard attachment
        out_skin[HEAD_ATTACH_BONE_SLOT] = globals[self.head_joint_idx.min(n.saturating_sub(1))];
    }
}

struct AnimController {
    clip: AnimClipId,
    time: f32,
    prev_clip: Option<AnimClipId>,
    prev_time: f32,
    blend_t: f32,
    blend_dur: f32,
    last_eval_frame: u64,
    cached_bones: [Mat4; BONES_PER_CHARACTER],
}

impl AnimController {
    fn new(clip: AnimClipId, phase_offset: f32) -> Self {
        Self {
            clip,
            time: phase_offset,
            prev_clip: None,
            prev_time: 0.0,
            blend_t: 1.0,
            blend_dur: 0.22,
            last_eval_frame: u64::MAX,
            cached_bones: [Mat4::IDENTITY; BONES_PER_CHARACTER],
        }
    }

    fn set_clip(&mut self, next: AnimClipId, blend_dur: f32) {
        if self.clip != next {
            self.prev_clip = Some(self.clip);
            self.prev_time = self.time;
            self.clip = next;
            if !next.is_looping() {
                self.time = 0.0;
            }
            self.blend_t = 0.0;
            self.blend_dur = blend_dur.max(0.05);
        }
    }

    fn advance(&mut self, dt: f32, rate: f32, clip_dur: f32) {
        let step = dt * rate;
        if self.clip.is_looping() && clip_dur > 1e-4 {
            self.time = (self.time + step).rem_euclid(clip_dur);
        } else {
            self.time = (self.time + step).min(clip_dur.max(0.01));
        }
        if self.prev_clip.is_some() {
            self.prev_time += dt;
            self.blend_t += dt / self.blend_dur;
            if self.blend_t >= 1.0 {
                self.prev_clip = None;
                self.blend_t = 1.0;
            }
        }
    }
}

/// Hair style indices matching the 6 meshes in `assets/characters/hair/hair.glb`.
pub const HAIR_SIMPLE_PARTED: usize = 0;
pub const HAIR_LONG: usize = 1;
pub const HAIR_BUNS: usize = 2;
pub const HAIR_BUZZED: usize = 3;
pub const HAIR_BUZZED_FEMALE: usize = 4;
pub const HAIR_BEARD: usize = 5;

#[derive(Debug, Clone)]
pub struct CharacterAppearance {
    pub female: bool,
    pub scale: Vec3,
    pub skin_linear: [f32; 3],
    pub upper_linear: [f32; 3],
    pub upper_style: u8, // 0=tshirt, 1=kurta/kameez, 2=formal, 3=saree/blouse, 4=vest, 5=jersey
    pub lower_linear: [f32; 3],
    pub lower_style: u8, // 0=trousers/jeans, 1=saree/mekhela/skirt, 2=shorts, 3=dhoti/lungi
    pub accent_linear: [f32; 3],
    pub accent_style: u8, // 0=none, 1=gamosa, 2=saree_pallu, 3=tie/placket, 4=reflective_vest
    pub hair_linear: [f32; 3],
    pub shoe_linear: [f32; 3],
    pub hair_idx: Option<usize>,
    pub has_beard: bool,
    pub seed_f: f32,
}

#[inline]
fn srgb_u8_to_linear(r: u8, g: u8, b: u8) -> [f32; 3] {
    [
        (r as f32 / 255.0).powf(2.2),
        (g as f32 / 255.0).powf(2.2),
        (b as f32 / 255.0).powf(2.2),
    ]
}

#[inline]
pub fn fnv1a_hash(s: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    if h == 0 { 1 } else { h }
}

#[inline]
fn mix_seed(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

impl CharacterAppearance {
    /// Authentic South Asian / Assamese skin tone palette (fair-wheatish to deep warm brown).
    const SKIN_PALETTE: [(u8, u8, u8); 8] = [
        (216, 174, 142), // Fair Assamese
        (206, 160, 126), // Light warm wheatish
        (194, 146, 110), // Classic wheatish
        (182, 132, 98),  // Medium golden-brown
        (168, 118, 86),  // Warm bronze
        (152, 104, 74),  // Rich South Asian brown
        (138, 92, 64),   // Deep warm brown
        (198, 154, 122), // Soft olive-wheatish
    ];

    const UPPER_MALE: [(u8, u8, u8); 12] = [
        (238, 234, 224), // Crisp off-white cotton kurta/shirt
        (46, 98, 158),   // Guwahati commuter blue shirt
        (186, 62, 54),   // Brick crimson polo
        (218, 174, 68),  // Assamese Muga mustard kurta
        (42, 118, 96),   // Deep teal shirt
        (196, 108, 56),  // Terracotta casual shirt
        (82, 94, 114),   // Slate grey office shirt
        (68, 112, 62),   // Olive cotton shirt
        (156, 186, 214), // Sky blue formal shirt
        (114, 58, 72),   // Maroon kurta
        (214, 198, 162), // Sand linen kurta
        (44, 52, 74),    // Navy polo
    ];

    const UPPER_FEMALE: [(u8, u8, u8); 10] = [
        (214, 176, 86),  // Muga silk gold mekhela chador
        (188, 44, 58),   // Festive crimson saree / kurti
        (42, 134, 118),  // Peacock teal salwar kameez
        (236, 228, 210), // Off-white Pat silk mekhela
        (146, 62, 132),  // Deep magenta kurti
        (218, 112, 64),  // Marigold orange saree
        (62, 104, 168),  // Royal indigo kurti
        (188, 88, 124),  // Rose pink kameez
        (72, 128, 76),   // Parrot-leaf green saree
        (168, 52, 66),   // Assamese maroon silk
    ];

    const LOWER_DARK: [(u8, u8, u8); 6] = [
        (38, 46, 62),    // Dark indigo denim
        (48, 48, 52),    // Charcoal trousers
        (64, 56, 48),    // Warm khaki-brown pants
        (34, 42, 52),    // Navy formal trousers
        (78, 74, 66),    // Stone chinos
        (28, 30, 36),    // Black pants
    ];

    pub fn for_player(look_seed: u32) -> Self {
        let s = mix_seed(look_seed.wrapping_add(0x9E37_79B9));
        let skin = Self::SKIN_PALETTE[(s as usize) % Self::SKIN_PALETTE.len()];
        Self {
            female: false,
            scale: Vec3::new(1.0, 1.0, 1.0),
            skin_linear: srgb_u8_to_linear(skin.0, skin.1, skin.2),
            upper_linear: srgb_u8_to_linear(44, 112, 164), // Signature Guwahati indigo-teal casual shirt
            upper_style: 2,
            lower_linear: srgb_u8_to_linear(36, 44, 58),   // Dark denim jeans
            lower_style: 0,
            accent_linear: srgb_u8_to_linear(212, 198, 174),
            accent_style: 0,
            hair_linear: srgb_u8_to_linear(22, 18, 16),
            shoe_linear: srgb_u8_to_linear(42, 40, 38),
            hair_idx: Some(HAIR_SIMPLE_PARTED),
            has_beard: false,
            seed_f: ((s & 0xFFFF) as f32) / 65535.0,
        }
    }

    pub fn for_rider(seed: u32) -> Self {
        let s1 = mix_seed(seed);
        let s2 = mix_seed(s1.wrapping_add(17));
        let female = (s1 % 5) == 0;
        let skin = Self::SKIN_PALETTE[(s1 as usize) % Self::SKIN_PALETTE.len()];
        let upper = if female {
            Self::UPPER_FEMALE[(s2 as usize) % Self::UPPER_FEMALE.len()]
        } else {
            Self::UPPER_MALE[(s2 as usize) % Self::UPPER_MALE.len()]
        };
        let lower = Self::LOWER_DARK[((s2 >> 4) as usize) % Self::LOWER_DARK.len()];
        Self {
            female,
            scale: if female {
                Vec3::new(0.95, 0.96, 0.95)
            } else {
                Vec3::new(0.98, 0.99, 0.98)
            },
            skin_linear: srgb_u8_to_linear(skin.0, skin.1, skin.2),
            upper_linear: srgb_u8_to_linear(upper.0, upper.1, upper.2),
            upper_style: if female { 1 } else { 2 },
            lower_linear: srgb_u8_to_linear(lower.0, lower.1, lower.2),
            lower_style: 0,
            accent_linear: srgb_u8_to_linear(210, 62, 54),
            accent_style: 0,
            hair_linear: srgb_u8_to_linear(24, 20, 18),
            shoe_linear: srgb_u8_to_linear(36, 32, 30),
            hair_idx: Some(if female { HAIR_BUNS } else { HAIR_BUZZED }),
            has_beard: !female && (s2 % 3 == 0),
            seed_f: ((s1 & 0xFFFF) as f32) / 65535.0,
        }
    }

    pub fn from_npc(npc: &Npc) -> Self {
        let raw_seed = if npc.look_seed != 0 {
            npc.look_seed
        } else {
            fnv1a_hash(&npc.id)
        };
        let s1 = mix_seed(raw_seed);
        let s2 = mix_seed(s1.wrapping_add(0x517C_C1B7));
        let s3 = mix_seed(s2.wrapping_add(0x27D4_EB2D));

        let role_l = npc.role.to_ascii_lowercase();
        let title_l = npc.title.to_ascii_lowercase();
        let name_l = npc.name.to_ascii_lowercase();

        let is_elder = role_l.contains("elder")
            || role_l.contains("pujari")
            || role_l.contains("priest")
            || title_l.contains("kaka")
            || title_l.contains("dadu")
            || title_l.contains("aaita")
            || title_l.contains("pujari")
            || name_l.contains("kaka")
            || name_l.contains("aaita")
            || (npc.kind == NpcKind::Ambient && !npc.kid && (s1 % 9 == 0));

        let is_vendor = npc.behavior == NpcBehavior::Vendor
            || role_l.contains("vendor")
            || role_l.contains("tea")
            || role_l.contains("shop")
            || title_l.contains("tea")
            || title_l.contains("shop")
            || title_l.contains("stall")
            || title_l.contains("grocer")
            || title_l.contains("sweet");

        let is_police = role_l.contains("police")
            || role_l.contains("traffic")
            || title_l.contains("police")
            || title_l.contains("guard");

        let is_student = role_l.contains("student")
            || title_l.contains("student")
            || title_l.contains("school")
            || (npc.kid && npc.behavior != NpcBehavior::Football && (s2 % 3 == 0));

        let is_football = npc.behavior == NpcBehavior::Football || npc.team.is_some();

        let is_office = role_l.contains("office")
            || role_l.contains("teacher")
            || role_l.contains("doctor")
            || role_l.contains("engineer")
            || (!npc.kid && !is_vendor && !is_elder && (s2 % 5 == 0));

        let skin = Self::SKIN_PALETTE[(s1 as usize) % Self::SKIN_PALETTE.len()];
        let hair_rgb = if is_elder {
            if s3 % 2 == 0 {
                (148, 146, 142) // Silver grey
            } else {
                (68, 66, 64) // Salt-and-pepper
            }
        } else if s3 % 7 == 0 {
            (46, 34, 26) // Warm dark brown
        } else {
            (20, 17, 15) // Natural jet black
        };

        // Natural height & build variation
        let h_jitter = (((s3 & 0xFF) as f32) / 255.0 - 0.5) * 0.08;
        let w_jitter = ((((s3 >> 8) & 0xFF) as f32) / 255.0 - 0.5) * 0.10;
        let scale = if npc.kid {
            let k = 0.74 + (((s1 & 0xFF) as f32) / 255.0) * 0.10;
            Vec3::new(k * 0.96, k, k * 0.96)
        } else if npc.female {
            Vec3::new(0.94 + w_jitter * 0.6, 0.94 + h_jitter, 0.94 + w_jitter * 0.6)
        } else {
            Vec3::new(1.0 + w_jitter, 1.0 + h_jitter, 1.0 + w_jitter)
        };

        let hair_idx = if npc.female {
            match s2 % 3 {
                0 => Some(HAIR_LONG),
                1 => Some(HAIR_BUNS),
                _ => Some(HAIR_BUZZED_FEMALE),
            }
        } else if is_elder && (s2 % 4 == 0) {
            Some(HAIR_BUZZED)
        } else {
            match s2 % 2 {
                0 => Some(HAIR_SIMPLE_PARTED),
                _ => Some(HAIR_BUZZED),
            }
        };

        let has_beard = !npc.female && !npc.kid && (is_elder || is_vendor || (s3 % 3 == 0));

        // Choose culturally authentic Guwahati outfit
        let (upper_rgb, upper_style, lower_rgb, lower_style, accent_rgb, accent_style, shoe_rgb) =
            if is_police {
                (
                    (178, 154, 108), // Assam Police khaki shirt
                    2,
                    (148, 126, 86),  // Khaki trousers
                    0,
                    (220, 232, 42),  // Reflective vest stripes
                    4,
                    (32, 28, 24),
                )
            } else if is_football {
                let team_a = npc.team.unwrap_or(0) == 0;
                let jersey = if team_a { (208, 46, 46) } else { (42, 108, 212) };
                (
                    jersey,
                    5,
                    (28, 32, 40),
                    2, // Football shorts
                    (240, 240, 240),
                    3,
                    (46, 46, 50),
                )
            } else if is_student {
                (
                    (232, 238, 246), // Crisp school uniform shirt
                    2,
                    (36, 48, 76),    // Navy school trousers/skirt
                    if npc.female { 1 } else if npc.kid { 2 } else { 0 },
                    (164, 34, 42),   // School tie
                    3,
                    (26, 26, 28),
                )
            } else if npc.female {
                let u = Self::UPPER_FEMALE[(s2 as usize) % Self::UPPER_FEMALE.len()];
                let traditional = is_elder || npc.kind == NpcKind::Named || (s3 % 3 != 0);
                if traditional {
                    // Assamese Mekhela Chador or Saree with woven pallu & border
                    let accent = if s3 % 2 == 0 {
                        (182, 34, 46) // Traditional Assamese red motif
                    } else {
                        (212, 168, 56) // Muga gold border
                    };
                    (u, 3, u, 1, accent, 2, (74, 48, 36))
                } else {
                    // Salwar Kameez / Kurti + Leggings
                    let l = Self::LOWER_DARK[(s3 as usize) % Self::LOWER_DARK.len()];
                    (u, 1, l, 0, (226, 188, 92), 3, (68, 46, 38))
                }
            } else if is_vendor || is_elder {
                // Kurta / everyday shirt + authentic Assamese red-and-white Gamosa scarf
                let u = if is_elder {
                    (236, 230, 214) // Off-white/cream kurta
                } else {
                    Self::UPPER_MALE[(s2 as usize) % Self::UPPER_MALE.len()]
                };
                let l = if is_elder && (s3 % 2 == 0) {
                    (224, 218, 204) // Traditional white dhoti
                } else {
                    Self::LOWER_DARK[(s3 as usize) % Self::LOWER_DARK.len()]
                };
                (
                    u,
                    1,
                    l,
                    if is_elder { 3 } else { 0 },
                    (196, 32, 38),
                    1, // Gamosa scarf
                    (72, 52, 38),
                )
            } else if is_office {
                let u = Self::UPPER_MALE[(s2 as usize) % Self::UPPER_MALE.len()];
                let l = Self::LOWER_DARK[(s3 as usize) % Self::LOWER_DARK.len()];
                (u, 2, l, 0, (48, 64, 108), 3, (34, 28, 24))
            } else {
                let u = Self::UPPER_MALE[(s2 as usize) % Self::UPPER_MALE.len()];
                let l = Self::LOWER_DARK[(s3 as usize) % Self::LOWER_DARK.len()];
                let style = if s3 % 3 == 0 { 1 } else { 0 };
                (u, style, l, 0, (200, 180, 140), 0, (44, 42, 40))
            };

        Self {
            female: npc.female,
            scale,
            skin_linear: srgb_u8_to_linear(skin.0, skin.1, skin.2),
            upper_linear: srgb_u8_to_linear(upper_rgb.0, upper_rgb.1, upper_rgb.2),
            upper_style,
            lower_linear: srgb_u8_to_linear(lower_rgb.0, lower_rgb.1, lower_rgb.2),
            lower_style,
            accent_linear: srgb_u8_to_linear(accent_rgb.0, accent_rgb.1, accent_rgb.2),
            accent_style,
            hair_linear: srgb_u8_to_linear(hair_rgb.0, hair_rgb.1, hair_rgb.2),
            shoe_linear: srgb_u8_to_linear(shoe_rgb.0, shoe_rgb.1, shoe_rgb.2),
            hair_idx,
            has_beard,
            seed_f: ((s1 & 0xFFFF) as f32) / 65535.0,
        }
    }
}

struct GpuCharPrimitive {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    bind_group: wgpu::BindGroup,
    _albedo_tex: wgpu::Texture,
    _normal_tex: wgpu::Texture,
    _mat_buf: wgpu::Buffer,
    casts_shadow: bool,
}

struct GpuCharacterRig {
    skeleton: SkeletonData,
    primitives: Vec<GpuCharPrimitive>,
    height_ref: f32,
    foot_y_offset: f32,
}

pub struct CharacterRenderer {
    main_pipeline: wgpu::RenderPipeline,
    shadow_c0_pipeline: wgpu::RenderPipeline,
    shadow_c1_pipeline: wgpu::RenderPipeline,
    _char_bind_group_layout: wgpu::BindGroupLayout,
    _sampler: wgpu::Sampler,

    bone_buffer: wgpu::Buffer,
    instance_buffer: wgpu::Buffer,
    slot_buffer: wgpu::Buffer,

    male_rig: GpuCharacterRig,
    female_rig: GpuCharacterRig,
    hair_meshes: Vec<GpuCharPrimitive>,
    clips: HashMap<AnimClipId, AnimClip>,

    controllers: HashMap<u64, AnimController>,
    frame_index: u64,

    // CPU staging buffers reused every frame (zero per-frame heap churn)
    bone_staging: Vec<[[f32; 4]; 4]>,
    instance_staging: Vec<CharacterInstanceGpu>,
    slot_staging: Vec<SlotInstanceRaw>,

    // Draw ranges into slot_staging for main pass and shadow pass
    male_main_range: (u32, u32),
    female_main_range: (u32, u32),
    hair_main_ranges: Vec<(u32, u32)>,
    male_shadow_range: (u32, u32),
    female_shadow_range: (u32, u32),
    hair_shadow_ranges: Vec<(u32, u32)>,

    pub active_characters: usize,
}

/// Convert map-space heading (0 = +X East, PI/2 = +Y North -> -Z world) to world Y rotation
/// for `+Z`-forward glTF character meshes.
#[inline]
pub fn heading_to_gltf_rot_y(heading: f32) -> f32 {
    heading + FRAC_PI_2
}

impl CharacterRenderer {
    pub fn try_new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets_dir: &Path,
        frame_bgl: &wgpu::BindGroupLayout,
        shadow: &ShadowSystem,
        pbr_assets: &PbrAssetBundle,
        msaa_samples: u32,
    ) -> anyhow::Result<Self> {
        let char_dir = assets_dir.join("characters");
        let legacy_dir = assets_dir.join("chars");

        let male_path = first_existing(&[
            char_dir.join("bodies/male.glb"),
            legacy_dir.join("male.glb"),
        ])?;
        let female_path = first_existing(&[
            char_dir.join("bodies/female.glb"),
            legacy_dir.join("female.glb"),
        ])?;
        let hair_path = first_existing(&[
            char_dir.join("hair/hair.glb"),
            legacy_dir.join("hair.glb"),
        ])?;
        let anims_path = first_existing(&[
            char_dir.join("animations/anims.glb"),
            legacy_dir.join("anims.glb"),
        ])?;

        let bone_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("CharBoneMatrixBuffer"),
            size: (MAX_ACTIVE_CHARACTERS * BONES_PER_CHARACTER * std::mem::size_of::<[[f32; 4]; 4]>())
                as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("CharInstanceBuffer"),
            size: (MAX_ACTIVE_CHARACTERS * std::mem::size_of::<CharacterInstanceGpu>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Enough slots for main + shadow + hair passes (up to 6x MAX_ACTIVE_CHARACTERS)
        let slot_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("CharSlotIndexBuffer"),
            size: (MAX_ACTIVE_CHARACTERS * 8 * std::mem::size_of::<SlotInstanceRaw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let char_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("CharacterBindGroupLayout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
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
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("CharacterSampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            anisotropy_clamp: 4,
            ..Default::default()
        });

        let male_rig = load_rigged_body_glb(
            device,
            queue,
            &male_path,
            &char_bind_group_layout,
            &bone_buffer,
            &instance_buffer,
            &sampler,
        )?;
        let female_rig = load_rigged_body_glb(
            device,
            queue,
            &female_path,
            &char_bind_group_layout,
            &bone_buffer,
            &instance_buffer,
            &sampler,
        )?;
        let hair_meshes = load_hair_glb(
            device,
            queue,
            &hair_path,
            &char_bind_group_layout,
            &bone_buffer,
            &instance_buffer,
            &sampler,
        )?;
        let clips = load_animations_glb(&anims_path, &male_rig.skeleton)?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("CharacterShader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/character.wgsl").into()),
        });

        let skinned_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinnedVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Uint32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let slot_instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SlotInstanceRaw>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[wgpu::VertexAttribute {
                offset: 0,
                shader_location: 5,
                format: wgpu::VertexFormat::Uint32,
            }],
        };

        let main_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("CharacterMainPipelineLayout"),
            bind_group_layouts: &[
                frame_bgl,
                &char_bind_group_layout,
                &shadow.bind_group_layout,
                &pbr_assets.bind_group_layout,
            ],
            push_constant_ranges: &[],
        });

        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("CharacterShadowPipelineLayout"),
                bind_group_layouts: &[frame_bgl, &char_bind_group_layout],
                push_constant_ranges: &[],
            });

        let main_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("CharacterMainPipeline"),
            layout: Some(&main_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_char"),
                buffers: &[skinned_vertex_layout.clone(), slot_instance_layout.clone()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_char"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: msaa_samples,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let make_shadow_pipe = |label: &str, entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&shadow_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry),
                    buffers: &[skinned_vertex_layout.clone(), slot_instance_layout.clone()],
                    compilation_options: Default::default(),
                },
                fragment: None,
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 2.0,
                        clamp: 0.0,
                    },
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };

        let shadow_c0_pipeline = make_shadow_pipe("CharacterShadowC0", "vs_char_shadow_c0");
        let shadow_c1_pipeline = make_shadow_pipe("CharacterShadowC1", "vs_char_shadow_c1");

        let hair_count = hair_meshes.len();
        log::info!(
            "CharacterRenderer initialized: male={} prims, female={} prims, hair={} styles, anims={} clips",
            male_rig.primitives.len(),
            female_rig.primitives.len(),
            hair_count,
            clips.len(),
        );

        Ok(Self {
            main_pipeline,
            shadow_c0_pipeline,
            shadow_c1_pipeline,
            _char_bind_group_layout: char_bind_group_layout,
            _sampler: sampler,
            bone_buffer,
            instance_buffer,
            slot_buffer,
            male_rig,
            female_rig,
            hair_meshes,
            clips,
            controllers: HashMap::with_capacity(256),
            frame_index: 0,
            bone_staging: Vec::with_capacity(MAX_ACTIVE_CHARACTERS * BONES_PER_CHARACTER),
            instance_staging: Vec::with_capacity(MAX_ACTIVE_CHARACTERS),
            slot_staging: Vec::with_capacity(MAX_ACTIVE_CHARACTERS * 4),
            male_main_range: (0, 0),
            female_main_range: (0, 0),
            hair_main_ranges: vec![(0, 0); hair_count],
            male_shadow_range: (0, 0),
            female_shadow_range: (0, 0),
            hair_shadow_ranges: vec![(0, 0); hair_count],
            active_characters: 0,
        })
    }

    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        sim: &Simulation,
        camera: &CameraData,
        quality: QualityPreset,
        dt: f32,
    ) -> usize {
        self.frame_index = self.frame_index.wrapping_add(1);
        self.bone_staging.clear();
        self.instance_staging.clear();
        self.slot_staging.clear();

        let max_draw_dist: f32 = match quality {
            QualityPreset::High => 135.0,
            QualityPreset::Medium => 110.0,
            QualityPreset::Low => 85.0,
        };
        let max_draw_dist_sq = max_draw_dist * max_draw_dist;
        let shadow_keep_dist_sq = 52.0 * 52.0; // keep behind-camera shadow casters inside Cascade 0
        let player_world = map_to_world(sim.player.x, sim.player.y, sim.player.z);

        let mut male_main = Vec::new();
        let mut female_main = Vec::new();
        let mut hair_main: Vec<Vec<u32>> = vec![Vec::new(); self.hair_meshes.len()];

        let mut male_shadow = Vec::new();
        let mut female_shadow = Vec::new();
        let mut hair_shadow: Vec<Vec<u32>> = vec![Vec::new(); self.hair_meshes.len()];

        let mut local_a = [JointPose {
            t: Vec3::ZERO,
            r: Quat::IDENTITY,
            s: Vec3::ONE,
        }; MAX_SKIN_JOINTS];
        let mut local_b = local_a;
        let mut local_out = local_a;

        // Helper closure to evaluate and enqueue one character actor
        let mut push_actor = |actor_key: u64,
                              pos: Vec3,
                              heading: f32,
                              appearance: CharacterAppearance,
                              desired_clip: AnimClipId,
                              playback_rate: f32,
                              in_main_view: bool,
                              in_shadow_range: bool,
                              dist_sq: f32| {
            if self.instance_staging.len() >= MAX_ACTIVE_CHARACTERS {
                return;
            }
            let slot_idx = self.instance_staging.len() as u32;
            let bone_base = (slot_idx as usize) * BONES_PER_CHARACTER;

            // LOD animation update interval: 0-22m every frame, 22-60m every 2nd, 60m+ every 4th
            let update_stride: u64 = if dist_sq < 22.0 * 22.0 {
                1
            } else if dist_sq < 60.0 * 60.0 {
                2
            } else {
                4
            };

            let phase_offset = appearance.seed_f * 2.5;
            let ctrl = self
                .controllers
                .entry(actor_key)
                .or_insert_with(|| AnimController::new(desired_clip, phase_offset));

            let clip_changed = ctrl.clip != desired_clip;
            ctrl.set_clip(desired_clip, 0.20);
            let cur_dur = self
                .clips
                .get(&ctrl.clip)
                .map(|c| c.duration)
                .unwrap_or(1.0);
            ctrl.advance(dt, playback_rate, cur_dur);

            let needs_eval = clip_changed
                || ctrl.last_eval_frame == u64::MAX
                || (self.frame_index.wrapping_add(actor_key)) % update_stride == 0;

            let rig = if appearance.female {
                &self.female_rig
            } else {
                &self.male_rig
            };

            if needs_eval {
                let skel = &rig.skeleton;
                if let Some(clip) = self.clips.get(&ctrl.clip) {
                    skel.sample_clip_local(clip, ctrl.time, &mut local_a);
                } else {
                    for i in 0..skel.joint_names.len() {
                        local_a[i] = JointPose {
                            t: skel.rest_t[i],
                            r: skel.rest_r[i],
                            s: skel.rest_s[i],
                        };
                    }
                }
                if let Some(prev_id) = ctrl.prev_clip {
                    if let Some(prev_clip) = self.clips.get(&prev_id) {
                        skel.sample_clip_local(prev_clip, ctrl.prev_time, &mut local_b);
                        let alpha = ctrl.blend_t.clamp(0.0, 1.0);
                        for i in 0..skel.joint_names.len() {
                            local_out[i] = JointPose {
                                t: local_b[i].t.lerp(local_a[i].t, alpha),
                                r: slerp_shortest(local_b[i].r, local_a[i].r, alpha),
                                s: local_b[i].s.lerp(local_a[i].s, alpha),
                            };
                        }
                        skel.compute_skin_matrices(&local_out, &mut ctrl.cached_bones);
                    } else {
                        skel.compute_skin_matrices(&local_a, &mut ctrl.cached_bones);
                    }
                } else {
                    skel.compute_skin_matrices(&local_a, &mut ctrl.cached_bones);
                }
                ctrl.last_eval_frame = self.frame_index;
            }

            for m in &ctrl.cached_bones {
                self.bone_staging.push(m.to_cols_array_2d());
            }

            let grounded_pos = Vec3::new(pos.x, pos.y + rig.foot_y_offset * appearance.scale.y, pos.z);
            let rot_y = heading_to_gltf_rot_y(heading);
            let model = Mat4::from_scale_rotation_translation(
                appearance.scale,
                Quat::from_rotation_y(rot_y),
                grounded_pos,
            );
            let inv_s = Vec3::new(
                1.0 / appearance.scale.x.max(0.01),
                1.0 / appearance.scale.y.max(0.01),
                1.0 / appearance.scale.z.max(0.01),
            );

            self.instance_staging.push(CharacterInstanceGpu {
                model: model.to_cols_array_2d(),
                inv_scale_and_bone_base: [inv_s.x, inv_s.y, inv_s.z, bone_base as f32],
                skin_tint_and_href: [
                    appearance.skin_linear[0],
                    appearance.skin_linear[1],
                    appearance.skin_linear[2],
                    rig.height_ref,
                ],
                upper_color_and_style: [
                    appearance.upper_linear[0],
                    appearance.upper_linear[1],
                    appearance.upper_linear[2],
                    appearance.upper_style as f32,
                ],
                lower_color_and_style: [
                    appearance.lower_linear[0],
                    appearance.lower_linear[1],
                    appearance.lower_linear[2],
                    appearance.lower_style as f32,
                ],
                accent_color_and_style: [
                    appearance.accent_linear[0],
                    appearance.accent_linear[1],
                    appearance.accent_linear[2],
                    appearance.accent_style as f32,
                ],
                hair_color_and_mode: [
                    appearance.hair_linear[0],
                    appearance.hair_linear[1],
                    appearance.hair_linear[2],
                    1.0, // RegionalBaseBody mode
                ],
                shoe_color_and_seed: [
                    appearance.shoe_linear[0],
                    appearance.shoe_linear[1],
                    appearance.shoe_linear[2],
                    appearance.seed_f,
                ],
            });

            if in_main_view {
                if appearance.female {
                    female_main.push(slot_idx);
                } else {
                    male_main.push(slot_idx);
                }
                if let Some(hi) = appearance.hair_idx {
                    if hi < hair_main.len() {
                        hair_main[hi].push(slot_idx);
                    }
                }
                if appearance.has_beard && HAIR_BEARD < hair_main.len() {
                    hair_main[HAIR_BEARD].push(slot_idx);
                }
            }
            if in_shadow_range {
                if appearance.female {
                    female_shadow.push(slot_idx);
                } else {
                    male_shadow.push(slot_idx);
                }
                if let Some(hi) = appearance.hair_idx {
                    if hi < hair_shadow.len() {
                        hair_shadow[hi].push(slot_idx);
                    }
                }
            }
        };

        // 1. Player (rendered in ThirdPerson; also casts shadow in FirstPerson if desired, kept to ThirdPerson for clean view)
        if sim.player.camera_mode == CameraMode::ThirdPerson {
            let p = &sim.player;
            let (clip, rate) = select_player_anim(p);
            let mut pos = player_world;
            if p.riding.is_some() {
                // Seat player naturally on scooter saddle
                pos.y += 0.14;
            }
            push_actor(
                0,
                pos,
                p.heading,
                CharacterAppearance::for_player(sim.state.look_seed),
                clip,
                rate,
                true,
                true,
                0.0,
            );
        }

        // 2. NPCs (all living pedestrians, named characters, vendors, kids, football players)
        for npc in sim.npcs.iter().filter(|n| !n.dead) {
            let n_world = map_to_world(npc.x, npc.y, npc.z);
            let dist_sq = (n_world - camera.pos).length_squared();
            let p_dist_sq = (n_world - player_world).length_squared();
            let in_shadow = p_dist_sq <= shadow_keep_dist_sq;
            let in_main = if dist_sq <= max_draw_dist_sq {
                let aabb = Aabb {
                    min: n_world - Vec3::new(0.8, 0.2, 0.8),
                    max: n_world + Vec3::new(0.8, 2.0, 0.8),
                };
                aabb_in_frustum(&camera.frustum_planes, &aabb)
            } else {
                false
            };
            if !in_main && !in_shadow {
                continue;
            }

            let actor_key = 0x1000_0000_0000_0000u64
                | ((npc.look_seed as u64 & 0x0FFF_FFFF) << 32)
                | (fnv1a_hash(&npc.id) as u64);
            let (clip, rate) = select_npc_anim(npc);
            push_actor(
                actor_key,
                n_world,
                npc.heading,
                CharacterAppearance::from_npc(npc),
                clip,
                rate,
                in_main,
                in_shadow,
                dist_sq,
            );
        }

        // 3. Visible Riders on moving TwoWheeler traffic (Phase 9)
        for (vi, v) in sim.vehicles.iter().enumerate() {
            if v.kind != VehicleKind::TwoWheeler {
                continue;
            }
            let v_world = map_to_world(v.x, v.y, v.z);
            let dist_sq = (v_world - camera.pos).length_squared();
            let p_dist_sq = (v_world - player_world).length_squared();
            let in_shadow = p_dist_sq <= shadow_keep_dist_sq;
            let in_main = if dist_sq <= max_draw_dist_sq {
                let aabb = Aabb {
                    min: v_world - Vec3::new(1.0, 0.2, 1.0),
                    max: v_world + Vec3::new(1.0, 2.0, 1.0),
                };
                aabb_in_frustum(&camera.frustum_planes, &aabb)
            } else {
                false
            };
            if !in_main && !in_shadow {
                continue;
            }

            let rider_pos = Vec3::new(v_world.x, v_world.y + 0.16, v_world.z);
            let actor_key = 0x2000_0000u64 | (vi as u64);
            push_actor(
                actor_key,
                rider_pos,
                v.heading,
                CharacterAppearance::for_rider((vi as u32).wrapping_mul(2654435761) ^ (v.color_idx as u32)),
                AnimClipId::Driving,
                1.0,
                in_main,
                in_shadow,
                dist_sq,
            );
        }

        // Pack slot index ranges into slot_staging
        let mut pack = |list: &[u32]| -> (u32, u32) {
            let start = self.slot_staging.len() as u32;
            for &s in list {
                self.slot_staging.push(SlotInstanceRaw { slot_idx: s });
            }
            (start, list.len() as u32)
        };

        self.male_main_range = pack(&male_main);
        self.female_main_range = pack(&female_main);
        for (i, list) in hair_main.iter().enumerate() {
            self.hair_main_ranges[i] = pack(list);
        }

        self.male_shadow_range = pack(&male_shadow);
        self.female_shadow_range = pack(&female_shadow);
        for (i, list) in hair_shadow.iter().enumerate() {
            self.hair_shadow_ranges[i] = pack(list);
        }

        self.active_characters = self.instance_staging.len();

        if !self.bone_staging.is_empty() {
            queue.write_buffer(&self.bone_buffer, 0, bytemuck::cast_slice(&self.bone_staging));
        }
        if !self.instance_staging.is_empty() {
            queue.write_buffer(
                &self.instance_buffer,
                0,
                bytemuck::cast_slice(&self.instance_staging),
            );
        }
        if !self.slot_staging.is_empty() {
            queue.write_buffer(&self.slot_buffer, 0, bytemuck::cast_slice(&self.slot_staging));
        }

        self.active_characters
    }

    pub fn draw_shadow<'a>(
        &'a self,
        spass: &mut wgpu::RenderPass<'a>,
        frame_bg: &'a wgpu::BindGroup,
        is_far_cascade: bool,
    ) -> usize {
        if self.active_characters == 0 {
            return 0;
        }
        let mut draws = 0usize;
        spass.set_pipeline(if is_far_cascade {
            &self.shadow_c1_pipeline
        } else {
            &self.shadow_c0_pipeline
        });
        spass.set_bind_group(0, frame_bg, &[]);

        let mut draw_prims = |prims: &'a [GpuCharPrimitive], range: (u32, u32)| {
            if range.1 == 0 {
                return;
            }
            for prim in prims {
                if !prim.casts_shadow {
                    continue;
                }
                spass.set_bind_group(1, &prim.bind_group, &[]);
                spass.set_vertex_buffer(0, prim.vertex_buffer.slice(..));
                spass.set_vertex_buffer(1, self.slot_buffer.slice(..));
                spass.set_index_buffer(prim.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                spass.draw_indexed(0..prim.index_count, 0, range.0..(range.0 + range.1));
                draws += 1;
            }
        };

        draw_prims(&self.male_rig.primitives, self.male_shadow_range);
        draw_prims(&self.female_rig.primitives, self.female_shadow_range);

        if !is_far_cascade {
            for (i, prim) in self.hair_meshes.iter().enumerate() {
                let range = self.hair_shadow_ranges[i];
                if range.1 == 0 {
                    continue;
                }
                spass.set_bind_group(1, &prim.bind_group, &[]);
                spass.set_vertex_buffer(0, prim.vertex_buffer.slice(..));
                spass.set_vertex_buffer(1, self.slot_buffer.slice(..));
                spass.set_index_buffer(prim.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                spass.draw_indexed(0..prim.index_count, 0, range.0..(range.0 + range.1));
                draws += 1;
            }
        }
        draws
    }

    pub fn draw_main<'a>(
        &'a self,
        rpass: &mut wgpu::RenderPass<'a>,
        frame_bg: &'a wgpu::BindGroup,
        shadow_bg: &'a wgpu::BindGroup,
        pbr_bg: &'a wgpu::BindGroup,
    ) -> usize {
        if self.active_characters == 0 {
            return 0;
        }
        let mut draws = 0usize;
        rpass.set_pipeline(&self.main_pipeline);
        rpass.set_bind_group(0, frame_bg, &[]);
        rpass.set_bind_group(2, shadow_bg, &[]);
        rpass.set_bind_group(3, pbr_bg, &[]);

        let mut draw_prims = |prims: &'a [GpuCharPrimitive], range: (u32, u32)| {
            if range.1 == 0 {
                return;
            }
            for prim in prims {
                rpass.set_bind_group(1, &prim.bind_group, &[]);
                rpass.set_vertex_buffer(0, prim.vertex_buffer.slice(..));
                rpass.set_vertex_buffer(1, self.slot_buffer.slice(..));
                rpass.set_index_buffer(prim.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..prim.index_count, 0, range.0..(range.0 + range.1));
                draws += 1;
            }
        };

        draw_prims(&self.male_rig.primitives, self.male_main_range);
        draw_prims(&self.female_rig.primitives, self.female_main_range);

        for (i, prim) in self.hair_meshes.iter().enumerate() {
            let range = self.hair_main_ranges[i];
            if range.1 == 0 {
                continue;
            }
            rpass.set_bind_group(1, &prim.bind_group, &[]);
            rpass.set_vertex_buffer(0, prim.vertex_buffer.slice(..));
            rpass.set_vertex_buffer(1, self.slot_buffer.slice(..));
            rpass.set_index_buffer(prim.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            rpass.draw_indexed(0..prim.index_count, 0, range.0..(range.0 + range.1));
            draws += 1;
        }

        draws
    }
}

fn select_player_anim(p: &geet_sim::PlayerState) -> (AnimClipId, f32) {
    if p.riding.is_some() {
        return (AnimClipId::Driving, 1.0);
    }
    if p.fall_t > 0.0 || p.knock_t > 0.05 {
        return (AnimClipId::HitChest, 1.0);
    }
    if p.seated {
        return (AnimClipId::SitIdle, 1.0);
    }
    if !p.on_ground && !p.flying {
        return if p.vz > 0.8 {
            (AnimClipId::JumpStart, 1.2)
        } else {
            (AnimClipId::JumpLoop, 1.0)
        };
    }
    if p.crouching {
        return if p.speed > 0.25 {
            (AnimClipId::CrouchWalk, (p.speed / 1.6).clamp(0.7, 1.5))
        } else {
            (AnimClipId::CrouchIdle, 1.0)
        };
    }
    if p.speed > 5.2 {
        (AnimClipId::Sprint, (p.speed / 6.2).clamp(0.85, 1.35))
    } else if p.speed > 3.2 {
        (AnimClipId::Jog, (p.speed / 3.8).clamp(0.85, 1.35))
    } else if p.speed > 0.22 {
        (AnimClipId::Walk, (p.speed / 1.85).clamp(0.75, 1.6))
    } else {
        (AnimClipId::Idle, 1.0)
    }
}

fn select_npc_anim(npc: &Npc) -> (AnimClipId, f32) {
    if npc.flinch_t > 0.05 {
        return (AnimClipId::HitChest, 1.0);
    }
    match npc.idle_state {
        NpcIdleState::Sit | NpcIdleState::Floor => {
            if npc.speech_t > 0.0 {
                (AnimClipId::SitTalk, 1.0)
            } else {
                (AnimClipId::SitIdle, 1.0)
            }
        }
        NpcIdleState::Talk | NpcIdleState::Wave => (AnimClipId::IdleTalk, 1.0),
        NpcIdleState::Pickup | NpcIdleState::Kick => (AnimClipId::Interact, 1.35),
        NpcIdleState::Dance => (AnimClipId::IdleTalk, 1.45),
        NpcIdleState::Run => (AnimClipId::Jog, (npc.speed / 3.4).clamp(0.8, 1.45)),
        NpcIdleState::Walk => {
            if npc.speed > 3.2 {
                (AnimClipId::Jog, (npc.speed / 3.5).clamp(0.85, 1.4))
            } else if npc.speed > 0.18 {
                let clip = if npc.female {
                    AnimClipId::WalkFormal
                } else {
                    AnimClipId::Walk
                };
                (clip, (npc.speed / 1.55).clamp(0.7, 1.55))
            } else {
                (AnimClipId::Idle, 1.0)
            }
        }
        NpcIdleState::Idle => {
            if npc.speed > 0.25 {
                (AnimClipId::Walk, (npc.speed / 1.55).clamp(0.7, 1.5))
            } else if npc.speech_t > 0.0 || npc.behavior == NpcBehavior::Chat {
                (AnimClipId::IdleTalk, 1.0)
            } else {
                (AnimClipId::Idle, 1.0)
            }
        }
    }
}

fn first_existing(paths: &[std::path::PathBuf]) -> anyhow::Result<std::path::PathBuf> {
    for p in paths {
        if p.exists() {
            return Ok(p.clone());
        }
    }
    anyhow::bail!("Missing required character GLB asset (checked {:?})", paths)
}

fn gltf_image_to_rgba8(img: &gltf::image::Data) -> Vec<u8> {
    let pixel_count = (img.width * img.height) as usize;
    let mut out = Vec::with_capacity(pixel_count * 4);
    match img.format {
        gltf::image::Format::R8G8B8A8 => out.extend_from_slice(&img.pixels),
        gltf::image::Format::R8G8B8 => {
            for chunk in img.pixels.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
        }
        gltf::image::Format::R8G8 => {
            for chunk in img.pixels.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[1], 0, 255]);
            }
        }
        gltf::image::Format::R8 => {
            for &v in &img.pixels {
                out.extend_from_slice(&[v, v, v, 255]);
            }
        }
        _ => {
            out.resize(pixel_count * 4, 255);
        }
    }
    if out.len() < pixel_count * 4 {
        out.resize(pixel_count * 4, 255);
    }
    out
}

fn downsample_rgba_2x(src: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let nw = (w / 2).max(1);
    let nh = (h / 2).max(1);
    let mut dst = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let sy0 = (y * 2).min(h - 1);
        let sy1 = (y * 2 + 1).min(h - 1);
        for x in 0..nw {
            let sx0 = (x * 2).min(w - 1);
            let sx1 = (x * 2 + 1).min(w - 1);
            let i00 = ((sy0 * w + sx0) * 4) as usize;
            let i10 = ((sy0 * w + sx1) * 4) as usize;
            let i01 = ((sy1 * w + sx0) * 4) as usize;
            let i11 = ((sy1 * w + sx1) * 4) as usize;
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                let sum = src[i00 + c] as u32
                    + src[i10 + c] as u32
                    + src[i01 + c] as u32
                    + src[i11 + c] as u32;
                dst[o + c] = (sum / 4) as u8;
            }
        }
    }
    (dst, nw, nh)
}

fn upload_rgba_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    rgba: &[u8],
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::TextureView) {
    let max_dim = width.max(height).max(1);
    let mip_levels = max_dim.ilog2() + 1;
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: mip_levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    let mut cur = rgba.to_vec();
    let mut cw = width.max(1);
    let mut ch = height.max(1);
    for mip in 0..mip_levels {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: mip,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &cur,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(cw * 4),
                rows_per_image: Some(ch),
            },
            wgpu::Extent3d {
                width: cw,
                height: ch,
                depth_or_array_layers: 1,
            },
        );
        if mip + 1 < mip_levels {
            let (next, nw, nh) = downsample_rgba_2x(&cur, cw, ch);
            cur = next;
            cw = nw;
            ch = nh;
        }
    }
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn parse_skeleton(
    doc: &gltf::Document,
    buffers: &[gltf::buffer::Data],
) -> anyhow::Result<SkeletonData> {
    let skin = doc
        .skins()
        .next()
        .ok_or_else(|| anyhow::anyhow!("Character GLB has no skin"))?;
    let joint_nodes: Vec<gltf::Node> = skin.joints().collect();
    let count = joint_nodes.len();
    let mut node_to_joint: HashMap<usize, usize> = HashMap::with_capacity(count);
    let mut joint_names = Vec::with_capacity(count);
    let mut rest_t = Vec::with_capacity(count);
    let mut rest_r = Vec::with_capacity(count);
    let mut rest_s = Vec::with_capacity(count);

    for (j, node) in joint_nodes.iter().enumerate() {
        node_to_joint.insert(node.index(), j);
        joint_names.push(node.name().unwrap_or("").to_string());
        let (t, r, s) = node.transform().decomposed();
        rest_t.push(Vec3::from(t));
        rest_r.push(Quat::from_array(r).normalize());
        rest_s.push(Vec3::from(s));
    }

    let mut parents = vec![None; count];
    for (j, node) in joint_nodes.iter().enumerate() {
        for child in node.children() {
            if let Some(&cj) = node_to_joint.get(&child.index()) {
                parents[cj] = Some(j);
            }
        }
    }

    let mut inv_bind_matrices = vec![Mat4::IDENTITY; count];
    if let Some(ibms) = skin
        .reader(|b| Some(&buffers[b.index()]))
        .read_inverse_bind_matrices()
    {
        for (i, m) in ibms.enumerate() {
            if i < count {
                inv_bind_matrices[i] = Mat4::from_cols_array_2d(&m);
            }
        }
    }

    // Topological order so parents are always evaluated before children
    let mut eval_order = Vec::with_capacity(count);
    let mut visited = vec![false; count];
    fn visit(
        j: usize,
        parents: &[Option<usize>],
        visited: &mut [bool],
        order: &mut Vec<usize>,
    ) {
        if visited[j] {
            return;
        }
        if let Some(p) = parents[j] {
            visit(p, parents, visited, order);
        }
        visited[j] = true;
        order.push(j);
    }
    for j in 0..count {
        visit(j, &parents, &mut visited, &mut eval_order);
    }

    let head_joint_idx = joint_names
        .iter()
        .position(|n| n.eq_ignore_ascii_case("Head"))
        .unwrap_or(6.min(count.saturating_sub(1)));

    Ok(SkeletonData {
        joint_names,
        parents,
        rest_t,
        rest_r,
        rest_s,
        inv_bind_matrices,
        head_joint_idx,
        eval_order,
    })
}

fn load_rigged_body_glb(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    path: &Path,
    bgl: &wgpu::BindGroupLayout,
    bone_buffer: &wgpu::Buffer,
    instance_buffer: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
) -> anyhow::Result<GpuCharacterRig> {
    let (doc, buffers, images) = gltf::import(path)?;
    let skeleton = parse_skeleton(&doc, &buffers)?;

    let mut primitives = Vec::new();
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for mesh in doc.meshes() {
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let positions: Vec<[f32; 3]> = match reader.read_positions() {
                Some(it) => it.collect(),
                None => continue,
            };
            let normals: Vec<[f32; 3]> = reader
                .read_normals()
                .map(|it| it.collect())
                .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
            let uvs: Vec<[f32; 2]> = reader
                .read_tex_coords(0)
                .map(|tc| tc.into_f32().collect())
                .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
            let joints: Vec<[u32; 4]> = reader
                .read_joints(0)
                .map(|j| {
                    j.into_u16()
                        .map(|a| [a[0] as u32, a[1] as u32, a[2] as u32, a[3] as u32])
                        .collect()
                })
                .unwrap_or_else(|| vec![[0, 0, 0, 0]; positions.len()]);
            let weights: Vec<[f32; 4]> = reader
                .read_weights(0)
                .map(|w| w.into_f32().collect())
                .unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 0.0]; positions.len()]);
            let indices: Vec<u32> = reader
                .read_indices()
                .map(|idx| idx.into_u32().collect())
                .unwrap_or_else(|| (0..positions.len() as u32).collect());

            let mut vertices = Vec::with_capacity(positions.len());
            for i in 0..positions.len() {
                min_y = min_y.min(positions[i][1]);
                max_y = max_y.max(positions[i][1]);
                vertices.push(SkinnedVertex {
                    pos: positions[i],
                    normal: normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]),
                    uv: uvs.get(i).copied().unwrap_or([0.0, 0.0]),
                    joints: joints.get(i).copied().unwrap_or([0, 0, 0, 0]),
                    weights: weights.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]),
                });
            }

            let mat = prim.material();
            let mat_name = mat.name().unwrap_or("").to_ascii_lowercase();
            let pbr = mat.pbr_metallic_roughness();
            let base_color_factor = pbr.base_color_factor();
            let metallic = pbr.metallic_factor();
            let roughness = pbr.roughness_factor();

            let (albedo_tex, albedo_view) = if let Some(info) = pbr.base_color_texture() {
                let img = &images[info.texture().source().index()];
                let rgba = gltf_image_to_rgba8(img);
                upload_rgba_texture(
                    device,
                    queue,
                    "CharAlbedoTex",
                    &rgba,
                    img.width,
                    img.height,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                )
            } else {
                upload_rgba_texture(
                    device,
                    queue,
                    "CharAlbedoFallback",
                    &[255, 255, 255, 255],
                    1,
                    1,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                )
            };

            let (normal_tex, normal_view, normal_scale) = if let Some(nt) = mat.normal_texture() {
                let img = &images[nt.texture().source().index()];
                let rgba = gltf_image_to_rgba8(img);
                let (t, v) = upload_rgba_texture(
                    device,
                    queue,
                    "CharNormalTex",
                    &rgba,
                    img.width,
                    img.height,
                    wgpu::TextureFormat::Rgba8Unorm,
                );
                (t, v, nt.scale())
            } else {
                let (t, v) = upload_rgba_texture(
                    device,
                    queue,
                    "CharNormalFlat",
                    &[128, 128, 255, 255],
                    1,
                    1,
                    wgpu::TextureFormat::Rgba8Unorm,
                );
                (t, v, 0.0)
            };

            let material_kind: f32 = if mat_name.contains("eye") && !mat_name.contains("brow") {
                1.0
            } else if mat_name.contains("brow") {
                2.0
            } else {
                0.0
            };
            let casts_shadow = material_kind < 0.5;
            let alpha_cutoff = match mat.alpha_mode() {
                gltf::material::AlphaMode::Mask => mat.alpha_cutoff().unwrap_or(0.5),
                _ => 0.0,
            };

            let mat_uniform = CharacterMaterialUniform {
                base_color_factor,
                pbr_params: [metallic, roughness, normal_scale, material_kind],
                extra: [alpha_cutoff, -1.0, 0.0, 0.0],
            };
            let mat_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("CharMaterialUniform"),
                contents: bytemuck::bytes_of(&mat_uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            });

            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("CharPrimBindGroup"),
                layout: bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: bone_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: instance_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&albedo_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&normal_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: mat_buf.as_entire_binding(),
                    },
                ],
            });

            let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("CharVertexBuffer"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("CharIndexBuffer"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            });

            primitives.push(GpuCharPrimitive {
                vertex_buffer,
                index_buffer,
                index_count: indices.len() as u32,
                bind_group,
                _albedo_tex: albedo_tex,
                _normal_tex: normal_tex,
                _mat_buf: mat_buf,
                casts_shadow,
            });
        }
    }

    let height_ref = if max_y > min_y { max_y - min_y } else { 1.78 };
    let foot_y_offset = if min_y.is_finite() { -min_y } else { 0.0 };

    Ok(GpuCharacterRig {
        skeleton,
        primitives,
        height_ref,
        foot_y_offset,
    })
}

fn load_hair_glb(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    path: &Path,
    bgl: &wgpu::BindGroupLayout,
    bone_buffer: &wgpu::Buffer,
    instance_buffer: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
) -> anyhow::Result<Vec<GpuCharPrimitive>> {
    let (doc, buffers, images) = gltf::import(path)?;
    let mut out = Vec::new();

    for mesh in doc.meshes() {
        let Some(prim) = mesh.primitives().next() else {
            continue;
        };
        let reader = prim.reader(|b| Some(&buffers[b.index()]));
        let Some(positions) = reader.read_positions().map(|it| it.collect::<Vec<_>>()) else {
            continue;
        };
        let normals: Vec<[f32; 3]> = reader
            .read_normals()
            .map(|it| it.collect())
            .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
        let uvs: Vec<[f32; 2]> = reader
            .read_tex_coords(0)
            .map(|tc| tc.into_f32().collect())
            .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
        let indices: Vec<u32> = reader
            .read_indices()
            .map(|idx| idx.into_u32().collect())
            .unwrap_or_else(|| (0..positions.len() as u32).collect());

        let vertices: Vec<SkinnedVertex> = (0..positions.len())
            .map(|i| SkinnedVertex {
                pos: positions[i],
                normal: normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]),
                uv: uvs.get(i).copied().unwrap_or([0.0, 0.0]),
                joints: [HEAD_ATTACH_BONE_SLOT as u32, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            })
            .collect();

        let mat = prim.material();
        let pbr = mat.pbr_metallic_roughness();
        let (albedo_tex, albedo_view) = if let Some(info) = pbr.base_color_texture() {
            let img = &images[info.texture().source().index()];
            let rgba = gltf_image_to_rgba8(img);
            upload_rgba_texture(
                device,
                queue,
                "HairAlbedoTex",
                &rgba,
                img.width,
                img.height,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            )
        } else {
            upload_rgba_texture(
                device,
                queue,
                "HairAlbedoFallback",
                &[255, 255, 255, 255],
                1,
                1,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            )
        };
        let (normal_tex, normal_view) = upload_rgba_texture(
            device,
            queue,
            "HairNormalFlat",
            &[128, 128, 255, 255],
            1,
            1,
            wgpu::TextureFormat::Rgba8Unorm,
        );

        let mat_uniform = CharacterMaterialUniform {
            base_color_factor: pbr.base_color_factor(),
            pbr_params: [0.0, pbr.roughness_factor(), 0.0, 3.0], // material_kind = 3 (hair/beard)
            extra: [0.0, HEAD_ATTACH_BONE_SLOT as f32, 0.0, 0.0],
        };
        let mat_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("HairMaterialUniform"),
            contents: bytemuck::bytes_of(&mat_uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("HairPrimBindGroup"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: bone_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: instance_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: mat_buf.as_entire_binding(),
                },
            ],
        });

        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("HairVertexBuffer"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("HairIndexBuffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        out.push(GpuCharPrimitive {
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
            bind_group,
            _albedo_tex: albedo_tex,
            _normal_tex: normal_tex,
            _mat_buf: mat_buf,
            casts_shadow: true,
        });
    }

    Ok(out)
}

pub fn load_animations_glb(
    path: &Path,
    skeleton: &SkeletonData,
) -> anyhow::Result<HashMap<AnimClipId, AnimClip>> {
    let (doc, buffers, _) = gltf::import(path)?;
    let mut name_to_joint: HashMap<&str, usize> = HashMap::new();
    for (i, name) in skeleton.joint_names.iter().enumerate() {
        name_to_joint.insert(name.as_str(), i);
    }

    let mut clips = HashMap::new();
    for anim in doc.animations() {
        let Some(clip_id) = anim.name().and_then(AnimClipId::from_gltf_name) else {
            continue;
        };
        let mut by_joint: HashMap<usize, JointChannel> = HashMap::new();
        let mut max_time = 0.0f32;

        for ch in anim.channels() {
            let Some(node_name) = ch.target().node().name() else {
                continue;
            };
            let Some(&joint_idx) = name_to_joint.get(node_name) else {
                continue;
            };
            let reader = ch.reader(|b| Some(&buffers[b.index()]));
            let Some(times) = reader.read_inputs().map(|it| it.collect::<Vec<f32>>()) else {
                continue;
            };
            if let Some(&last_t) = times.last() {
                max_time = max_time.max(last_t);
            }
            let step = ch.sampler().interpolation() == gltf::animation::Interpolation::Step;
            let entry = by_joint.entry(joint_idx).or_insert_with(|| JointChannel {
                joint_idx,
                translation: None,
                rotation: None,
                scale: None,
            });
            if let Some(outputs) = reader.read_outputs() {
                match outputs {
                    gltf::animation::util::ReadOutputs::Translations(it) => {
                        let values = it.map(Vec3::from).collect();
                        entry.translation = Some(KeyTrackVec3 { times, values, step });
                    }
                    gltf::animation::util::ReadOutputs::Rotations(rot) => {
                        let values = rot
                            .into_f32()
                            .map(|q| Quat::from_array(q).normalize())
                            .collect();
                        entry.rotation = Some(KeyTrackQuat { times, values, step });
                    }
                    gltf::animation::util::ReadOutputs::Scales(it) => {
                        let values = it.map(Vec3::from).collect();
                        entry.scale = Some(KeyTrackVec3 { times, values, step });
                    }
                    _ => {}
                }
            }
        }

        clips.insert(
            clip_id,
            AnimClip {
                duration: max_time,
                channels: by_joint.into_values().collect(),
            },
        );
    }

    Ok(clips)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repo_assets_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("assets")
    }

    #[test]
    fn test_slerp_shortest_path() {
        let q0 = Quat::from_rotation_y(0.1);
        let q1 = -Quat::from_rotation_y(0.3); // opposite hemisphere
        let mid = slerp_shortest(q0, q1, 0.5);
        let expected = Quat::from_rotation_y(0.2);
        assert!(mid.dot(expected).abs() > 0.9999);
    }

    #[test]
    fn test_gltf_facing_orientation() {
        // +Z forward character rotated by heading_to_gltf_rot_y(heading)
        let east = Quat::from_rotation_y(heading_to_gltf_rot_y(0.0)) * Vec3::Z;
        assert!((east - Vec3::X).length() < 1e-4, "East should face +X, got {east:?}");

        let north = Quat::from_rotation_y(heading_to_gltf_rot_y(FRAC_PI_2)) * Vec3::Z;
        assert!((north - Vec3::NEG_Z).length() < 1e-4, "North should face -Z, got {north:?}");

        let west = Quat::from_rotation_y(heading_to_gltf_rot_y(PI)) * Vec3::Z;
        assert!((west - Vec3::NEG_X).length() < 1e-4, "West should face -X, got {west:?}");
    }

    #[test]
    fn test_load_character_skeleton_and_animations() {
        let assets = repo_assets_dir();
        let male_path = assets.join("characters/bodies/male.glb");
        let anims_path = assets.join("characters/animations/anims.glb");
        if !male_path.exists() || !anims_path.exists() {
            return;
        }
        let (doc, buffers, _) = gltf::import(&male_path).expect("male.glb should parse");
        let skel = parse_skeleton(&doc, &buffers).expect("male.glb should have 65-bone skeleton");
        assert_eq!(skel.joint_names.len(), 65);
        assert_eq!(skel.joint_names[skel.head_joint_idx], "Head");

        let clips = load_animations_glb(&anims_path, &skel).expect("anims.glb should parse");
        assert!(clips.len() >= 19, "Expected 19 clips, got {}", clips.len());
        assert!(clips.contains_key(&AnimClipId::Idle));
        assert!(clips.contains_key(&AnimClipId::Walk));
        assert!(clips.contains_key(&AnimClipId::Driving));
    }

    #[test]
    fn test_deterministic_appearance_diversity() {
        let a1 = CharacterAppearance::for_rider(101);
        let a2 = CharacterAppearance::for_rider(101);
        let a3 = CharacterAppearance::for_rider(202);
        assert_eq!(a1.upper_linear, a2.upper_linear);
        assert_ne!(a1.upper_linear, a3.upper_linear);
    }
}
