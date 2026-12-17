use crate::asset_loader::{load_glb_file, GlbLoadOptions};
use crate::camera::{aabb_in_frustum, CameraData};
use crate::mesh_gen::{push_angled_segment, push_box, push_box_uv, push_prism};
use geet_data::map_to_world;
use geet_sim::{AnimalKind, BirdKind, BirdState, CameraMode, Simulation, VehicleKind};
use geet_world::{Aabb, InstanceRaw, Vertex};
use glam::{Mat4, Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};
use std::path::Path;
use wgpu::util::DeviceExt;

const MAX_DYNAMIC_INSTANCES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum DynamicArchetype {
    Humanoid = 0,
    Car = 1,
    AutoRickshaw = 2,
    Toto = 3,
    Bus = 4,
    Bike = 5,
    Dog = 6,
    Cow = 7,
    Goat = 8,
    Football = 9,
    Gamosa = 10,
    Monkey = 11,
    Bird = 12,
    MiniTruck = 13,
}

impl DynamicArchetype {
    pub const COUNT: usize = 14;
}

pub struct GpuMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_count: u32,
}

impl GpuMesh {
    fn from_verts(device: &wgpu::Device, label: &str, verts: &[Vertex], indices: &[u32]) -> Self {
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
        }
    }
}

pub struct DynamicRenderer {
    pub meshes: [GpuMesh; DynamicArchetype::COUNT],
    pub instance_buffer: wgpu::Buffer,
    staging: Vec<InstanceRaw>,
    pub ranges: [(u32, u32); DynamicArchetype::COUNT],
}

fn load_glb_or_fallback<F>(
    device: &wgpu::Device,
    assets_dir: &Path,
    rel_glb: &str,
    label: &str,
    opts: GlbLoadOptions,
    fallback: F,
) -> GpuMesh
where
    F: FnOnce(&wgpu::Device) -> GpuMesh,
{
    let path = assets_dir.join(rel_glb);
    if path.exists() {
        match load_glb_file(&path, opts) {
            Ok(unit) => {
                log::info!(
                    "Loaded CC0 GLB {} ({} verts, {} tris)",
                    rel_glb,
                    unit.vertices.len(),
                    unit.indices.len() / 3
                );
                return GpuMesh::from_verts(device, label, &unit.vertices, &unit.indices);
            }
            Err(err) => {
                log::warn!("Failed to load GLB {} ({err:#}); using procedural fallback", rel_glb);
            }
        }
    }
    fallback(device)
}

impl DynamicRenderer {
    pub fn new(device: &wgpu::Device, assets_dir: &Path) -> Self {
        let car_mesh = load_glb_or_fallback(
            device,
            assets_dir,
            "models/car.glb",
            "CarGlbMesh",
            GlbLoadOptions {
                target_height: Some(1.48),
                ground_base: true,
                y_offset: 0.0,
                yaw_rad: PI,
                default_color: [1.0, 1.0, 1.0, 0.0],
                tint_material_name: Some("Blue"),
                ..Default::default()
            },
            build_car_mesh,
        );
        let bus_mesh = build_bus_mesh(device);
        let bike_mesh = load_glb_or_fallback(
            device,
            assets_dir,
            "models/bike.glb",
            "BikeGlbMesh",
            GlbLoadOptions {
                target_height: Some(1.06),
                ground_base: true,
                y_offset: 0.0,
                yaw_rad: 0.0,
                default_color: [0.46, 0.50, 0.56, 0.0],
                ..Default::default()
            },
            build_bike_mesh,
        );
        let dog_mesh = load_glb_or_fallback(
            device,
            assets_dir,
            "models/dog.glb",
            "DogGlbMesh",
            GlbLoadOptions {
                target_height: Some(0.58),
                ground_base: true,
                y_offset: 0.0,
                yaw_rad: PI,
                ..Default::default()
            },
            |d| build_quadruped_mesh(d, "DogMesh", 0.42, 0.24, 0.72, [0.64, 0.46, 0.28, 0.0]),
        );
        let cow_mesh = load_glb_or_fallback(
            device,
            assets_dir,
            "models/cow.glb",
            "CowGlbMesh",
            GlbLoadOptions {
                target_height: Some(1.38),
                ground_base: true,
                y_offset: 0.0,
                yaw_rad: PI,
                ..Default::default()
            },
            |d| build_quadruped_mesh(d, "CowMesh", 1.05, 0.60, 1.85, [0.92, 0.89, 0.84, 0.0]),
        );
        let goat_mesh = load_glb_or_fallback(
            device,
            assets_dir,
            "models/goat.glb",
            "GoatGlbMesh",
            GlbLoadOptions {
                target_height: Some(0.72),
                ground_base: true,
                y_offset: 0.0,
                yaw_rad: PI,
                ..Default::default()
            },
            |d| build_quadruped_mesh(d, "GoatMesh", 0.56, 0.30, 0.90, [0.80, 0.75, 0.68, 0.0]),
        );

        let meshes = [
            build_humanoid_mesh(device),
            car_mesh,
            build_auto_mesh(device),
            build_toto_mesh(device),
            bus_mesh,
            bike_mesh,
            dog_mesh,
            cow_mesh,
            goat_mesh,
            build_football_mesh(device),
            build_gamosa_mesh(device),
            build_monkey_mesh(device),
            build_bird_mesh(device),
            build_mini_truck_mesh(device),
        ];

        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("DynamicInstanceStagingBuffer"),
            size: (MAX_DYNAMIC_INSTANCES * std::mem::size_of::<InstanceRaw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            meshes,
            instance_buffer,
            staging: Vec::with_capacity(MAX_DYNAMIC_INSTANCES),
            ranges: [(0, 0); DynamicArchetype::COUNT],
        }
    }

    #[inline]
    fn is_visible(camera: &CameraData, pos: Vec3, radius: f32, max_dist_sq: f32) -> bool {
        if (pos - camera.pos).length_squared() > max_dist_sq {
            return false;
        }
        let aabb = Aabb {
            min: pos - Vec3::splat(radius),
            max: pos + Vec3::splat(radius),
        };
        aabb_in_frustum(&camera.frustum_planes, &aabb)
    }

    /// Push a dynamic instance whose mesh front is `-Z`.
    /// Converts map-space `heading` (0 = +X East, PI/2 = +Y North) to world Y rotation `heading - FRAC_PI_2`.
    #[inline]
    fn push_instance(&mut self, pos: Vec3, heading: f32, scale: Vec3, color: [f32; 4]) {
        if self.staging.len() >= MAX_DYNAMIC_INSTANCES {
            return;
        }
        let rot_y = heading - FRAC_PI_2;
        let model = Mat4::from_scale_rotation_translation(scale, Quat::from_rotation_y(rot_y), pos);
        self.staging.push(InstanceRaw {
            model: model.to_cols_array_2d(),
            color,
        });
    }

    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        sim: &Simulation,
        camera: &CameraData,
        time_sec: f32,
        render_box_humanoids: bool,
    ) -> usize {
        self.staging.clear();
        self.ranges = [(0, 0); DynamicArchetype::COUNT];

        const SHIRT_PALETTE: [[f32; 3]; 12] = [
            [0.20, 0.44, 0.78], // Cobalt blue
            [0.82, 0.24, 0.24], // Crimson red
            [0.92, 0.76, 0.28], // Muga gold / mustard
            [0.18, 0.56, 0.44], // Emerald teal
            [0.86, 0.46, 0.22], // Terracotta orange
            [0.92, 0.90, 0.86], // Crisp off-white kurta
            [0.58, 0.28, 0.64], // Plum violet
            [0.26, 0.58, 0.74], // Sky denim
            [0.78, 0.34, 0.52], // Rose pink
            [0.36, 0.56, 0.28], // Olive green
            [0.84, 0.62, 0.38], // Warm ochre
            [0.28, 0.34, 0.48], // Slate navy
        ];

        const CAR_PALETTE: [[f32; 3]; 7] = [
            [0.92, 0.92, 0.90], // White
            [0.72, 0.75, 0.78], // Silver
            [0.76, 0.18, 0.18], // Maruti red
            [0.18, 0.34, 0.62], // Deep blue
            [0.32, 0.34, 0.38], // Charcoal grey
            [0.84, 0.68, 0.28], // Champagne gold
            [0.22, 0.46, 0.36], // Forest green
        ];

        // 1. Humanoids: fallback box humanoids only when GPU-skinned CharacterRenderer is unavailable
        let h_start = self.staging.len() as u32;
        if render_box_humanoids {
            if sim.player.camera_mode == CameraMode::ThirdPerson {
                let p_world = map_to_world(sim.player.x, sim.player.y, sim.player.z);
                let p = &sim.player;
                let swing = if p.riding.is_some() {
                    2.0
                } else if p.on_ground && !p.seated && p.fall_t <= 0.0 {
                    p.gait_phase.sin() * (p.speed * 0.14).min(0.65)
                } else {
                    0.0
                };
                let crouch_sy = 1.0 - sim.player.crouch_k * 0.24;
                self.push_instance(
                    p_world,
                    sim.player.heading,
                    Vec3::new(1.0, crouch_sy, 1.0),
                    [0.20, 0.48, 0.86, swing],
                );
            }
            for npc in sim.npcs.iter().filter(|n| !n.dead) {
                let n_world = map_to_world(npc.x, npc.y, npc.z);
                if Self::is_visible(camera, n_world, 1.3, 220.0 * 220.0) {
                    let s = npc.look_seed as usize;
                    let base_col = SHIRT_PALETTE[s % SHIRT_PALETTE.len()];
                    let scale = if npc.kid {
                        Vec3::splat(0.76)
                    } else if npc.female {
                        Vec3::new(0.92, 0.95, 0.92)
                    } else {
                        Vec3::ONE
                    };
                    let npc_walk = npc.gait_phase.sin() * (npc.speed * 0.30).min(0.55);
                    self.push_instance(
                        n_world,
                        npc.heading,
                        scale,
                        [base_col[0], base_col[1], base_col[2], npc_walk],
                    );
                }
            }
        }
        self.ranges[DynamicArchetype::Humanoid as usize] =
            (h_start, self.staging.len() as u32 - h_start);

        // 2. Vehicles grouped by VehicleKind -> DynamicArchetype
        let vehicle_groups: [(DynamicArchetype, fn(VehicleKind) -> bool); 6] = [
            (DynamicArchetype::Car, |k| {
                matches!(k, VehicleKind::Hatchback | VehicleKind::Sedan | VehicleKind::Suv)
            }),
            (DynamicArchetype::AutoRickshaw, |k| matches!(k, VehicleKind::Auto)),
            (DynamicArchetype::Toto, |k| {
                matches!(k, VehicleKind::Toto | VehicleKind::CycleRickshaw)
            }),
            (DynamicArchetype::Bus, |k| k == VehicleKind::CityBus),
            (DynamicArchetype::MiniTruck, |k| k == VehicleKind::TataAce),
            (DynamicArchetype::Bike, |k| matches!(k, VehicleKind::TwoWheeler)),
        ];
        for (arch, pred) in vehicle_groups {
            let start = self.staging.len() as u32;
            for v in &sim.vehicles {
                if pred(v.kind) {
                    let v_world = map_to_world(v.x, v.y, v.z);
                    if Self::is_visible(camera, v_world, 4.5, 280.0 * 280.0) {
                        let c = CAR_PALETTE[v.color_idx % CAR_PALETTE.len()];
                        self.push_instance(v_world, v.heading, Vec3::ONE, [c[0], c[1], c[2], 1.0]);
                    }
                }
            }
            if arch == DynamicArchetype::Bike {
                for sc in sim.parked_scooters.iter().filter(|sc| !sc.riding) {
                    let pos = map_to_world(sc.x, sc.y, sc.z);
                    if Self::is_visible(camera, pos, 1.5, 220.0 * 220.0) {
                        self.push_instance(pos, sc.heading, Vec3::ONE, [1.0; 4]);
                    }
                }
                let p = &sim.player;
                if p.riding.is_some() {
                    self.push_instance(map_to_world(p.x, p.y, p.z), p.heading, Vec3::ONE, [1.0; 4]);
                }
            }
            self.ranges[arch as usize] = (start, self.staging.len() as u32 - start);
        }

        // 3. Animals grouped by AnimalKind (Dog, Cow, Goat, Monkey)
        let animal_kinds = [
            (AnimalKind::Dog, DynamicArchetype::Dog),
            (AnimalKind::Cow, DynamicArchetype::Cow),
            (AnimalKind::Goat, DynamicArchetype::Goat),
            (AnimalKind::Monkey, DynamicArchetype::Monkey),
        ];
        for (akind, arch) in animal_kinds {
            let start = self.staging.len() as u32;
            for a in &sim.animals {
                if !a.hidden && a.kind == akind {
                    let a_world = map_to_world(a.x, a.y, a.z);
                    if Self::is_visible(camera, a_world, 1.6, 200.0 * 200.0) {
                        self.push_instance(
                            a_world,
                            a.heading,
                            Vec3::splat(a.scale),
                            [1.0, 1.0, 1.0, 1.0],
                        );
                    }
                }
            }
            self.ranges[arch as usize] = (start, self.staging.len() as u32 - start);
        }

        // 3b. Guwahati Bird Ecosystem (Pigeon, Crow, Myna, soaring BlackKite)
        let b_start = self.staging.len() as u32;
        for b in &sim.birds {
            let b_world = map_to_world(b.x, b.y, b.z);
            let max_d = if b.kind == BirdKind::BlackKite { 420.0 } else { 240.0 };
            if Self::is_visible(camera, b_world, 1.4, max_d * max_d) {
                let col = match b.kind {
                    BirdKind::Pigeon => [0.56, 0.60, 0.66, 1.0],
                    BirdKind::Crow => [0.14, 0.15, 0.18, 1.0],
                    BirdKind::Myna => [0.46, 0.30, 0.20, 1.0],
                    BirdKind::BlackKite => [0.34, 0.24, 0.18, 1.0],
                };
                let flap = match b.state {
                    BirdState::Fly | BirdState::Scatter => 1.0 + 0.28 * b.wing_phase.sin(),
                    BirdState::Soar => 1.0 + 0.06 * b.wing_phase.sin(),
                    BirdState::Forage | BirdState::Perch => 0.42,
                };
                let span = if b.kind == BirdKind::BlackKite { 1.55 } else { 1.0 };
                let rot_y = b.heading - FRAC_PI_2;
                let rot = Quat::from_rotation_y(rot_y) * Quat::from_rotation_x(b.pitch.clamp(-0.6, 0.6));
                let scale = Vec3::new(b.scale * span * flap, b.scale, b.scale);
                if self.staging.len() < MAX_DYNAMIC_INSTANCES {
                    let model = Mat4::from_scale_rotation_translation(scale, rot, b_world);
                    self.staging.push(InstanceRaw {
                        model: model.to_cols_array_2d(),
                        color: col,
                    });
                }
            }
        }
        self.ranges[DynamicArchetype::Bird as usize] =
            (b_start, self.staging.len() as u32 - b_start);

        // 4. Football
        let fb_start = self.staging.len() as u32;
        let fb_world = map_to_world(sim.ball.x, sim.ball.y, sim.ball.z);
        if Self::is_visible(camera, fb_world, 0.5, 200.0 * 200.0) {
            self.push_instance(fb_world, 0.0, Vec3::ONE, [1.0, 1.0, 1.0, 1.0]);
        }
        self.ranges[DynamicArchetype::Football as usize] =
            (fb_start, self.staging.len() as u32 - fb_start);

        // 5. Collectibles (Gamosa pickups)
        let g_start = self.staging.len() as u32;
        for col in &sim.collectibles {
            if !col.collected {
                let c_world = map_to_world(col.x, col.y, col.z);
                if Self::is_visible(camera, c_world, 0.8, 180.0 * 180.0) {
                    let bob = (time_sec * 2.5 + col.x).sin() * 0.12;
                    let spin = time_sec * 1.8 + col.y * 0.3;
                    self.push_instance(
                        c_world + Vec3::new(0.0, 0.48 + bob, 0.0),
                        spin,
                        Vec3::ONE,
                        [1.0, 1.0, 1.0, 1.0],
                    );
                }
            }
        }
        self.ranges[DynamicArchetype::Gamosa as usize] =
            (g_start, self.staging.len() as u32 - g_start);

        if !self.staging.is_empty() {
            queue.write_buffer(
                &self.instance_buffer,
                0,
                bytemuck::cast_slice(&self.staging),
            );
        }

        self.staging.len()
    }
}

/// Helper for cylindrical wheels oriented along the X axle.
fn push_wheel(
    v: &mut Vec<Vertex>,
    i: &mut Vec<u32>,
    cx: f32,
    cy: f32,
    cz: f32,
    half_w: f32,
    radius: f32,
) {
    let tire = [0.10, 0.10, 0.11, 0.0];
    let rim = [0.62, 0.64, 0.68, 0.0];
    push_angled_segment(
        v,
        i,
        Vec3::new(cx - half_w, cy, cz),
        Vec3::new(cx + half_w, cy, cz),
        radius,
        radius,
        10,
        tire,
        0.0,
    );
    push_angled_segment(
        v,
        i,
        Vec3::new(cx - half_w * 1.05, cy, cz),
        Vec3::new(cx + half_w * 1.05, cy, cz),
        radius * 0.52,
        radius * 0.52,
        8,
        rim,
        0.0,
    );
}

fn build_humanoid_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();

    let skin = [0.76, 0.56, 0.42, 0.0];
    let hair = [0.10, 0.09, 0.08, 0.0];
    let pants = [0.20, 0.23, 0.30, 0.0];
    let shoe = [0.14, 0.13, 0.13, 0.0];
    let shirt = [1.0, 1.0, 1.0, 1.0];
    let sleeve = [0.95, 0.95, 0.95, 1.0];

    // Left leg + shoe (phase A, hip pivot y=0.78)
    push_box_uv(&mut v, &mut i, Vec3::new(-0.145, 0.08, -0.075), Vec3::new(-0.025, 0.78, 0.075), pants, -1.0, Some(0.78));
    push_box_uv(&mut v, &mut i, Vec3::new(-0.15, 0.0, -0.12), Vec3::new(-0.02, 0.09, 0.08), shoe, -1.0, Some(0.78));

    // Right leg + shoe (phase B, hip pivot y=0.78)
    push_box_uv(&mut v, &mut i, Vec3::new(0.025, 0.08, -0.075), Vec3::new(0.145, 0.78, 0.075), pants, -2.0, Some(0.78));
    push_box_uv(&mut v, &mut i, Vec3::new(0.02, 0.0, -0.12), Vec3::new(0.15, 0.09, 0.08), shoe, -2.0, Some(0.78));

    // Torso / kurta / shirt
    push_box(&mut v, &mut i, Vec3::new(-0.185, 0.76, -0.10), Vec3::new(0.185, 1.38, 0.10), shirt, 0.0);

    // Left arm (phase B, shoulder pivot y=1.32)
    push_box_uv(&mut v, &mut i, Vec3::new(-0.275, 1.05, -0.065), Vec3::new(-0.185, 1.35, 0.065), sleeve, -2.0, Some(1.32));
    push_box_uv(&mut v, &mut i, Vec3::new(-0.265, 0.78, -0.055), Vec3::new(-0.195, 1.06, 0.055), skin, -2.0, Some(1.32));

    // Right arm (phase A, shoulder pivot y=1.32)
    push_box_uv(&mut v, &mut i, Vec3::new(0.185, 1.05, -0.065), Vec3::new(0.275, 1.35, 0.065), sleeve, -1.0, Some(1.32));
    push_box_uv(&mut v, &mut i, Vec3::new(0.195, 0.78, -0.055), Vec3::new(0.265, 1.06, 0.055), skin, -1.0, Some(1.32));

    // Neck + sculpted head + hair (facing -Z)
    push_prism(&mut v, &mut i, 0.0, 0.0, 1.36, 1.44, 0.055, 0.052, 6, skin, 0.0);
    push_prism(&mut v, &mut i, 0.0, 0.0, 1.43, 1.66, 0.105, 0.098, 8, skin, 0.0);
    push_prism(&mut v, &mut i, 0.0, 0.008, 1.59, 1.69, 0.112, 0.092, 8, hair, 0.0);

    GpuMesh::from_verts(device, "HumanoidMesh", &v, &i)
}

fn build_car_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let body = [1.0, 1.0, 1.0, 1.0];
    let glass = [0.16, 0.22, 0.28, 0.0];
    let bumper = [0.18, 0.19, 0.21, 0.0];
    let headlight = [1.0, 0.96, 0.80, 0.0];
    let taillight = [0.88, 0.14, 0.12, 0.0];

    push_box(&mut v, &mut i, Vec3::new(-0.90, 0.28, -2.02), Vec3::new(0.90, 0.86, 2.02), body, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.92, 0.22, -2.10), Vec3::new(0.92, 0.40, -1.96), bumper, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.92, 0.22, 1.96), Vec3::new(0.92, 0.40, 2.10), bumper, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.78, 0.86, -0.95), Vec3::new(0.78, 1.40, 1.02), glass, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.76, 1.38, -0.82), Vec3::new(0.76, 1.46, 0.90), body, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.78, 0.56, -2.05), Vec3::new(-0.48, 0.74, -2.00), headlight, 0.0);
    push_box(&mut v, &mut i, Vec3::new(0.48, 0.56, -2.05), Vec3::new(0.78, 0.74, -2.00), headlight, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.78, 0.56, 2.00), Vec3::new(-0.48, 0.74, 2.05), taillight, 0.0);
    push_box(&mut v, &mut i, Vec3::new(0.48, 0.56, 2.00), Vec3::new(0.78, 0.74, 2.05), taillight, 0.0);
    for &(wx, wz) in &[(-0.88, -1.30), (0.88, -1.30), (-0.88, 1.30), (0.88, 1.30)] {
        push_wheel(&mut v, &mut i, wx, 0.28, wz, 0.11, 0.28);
    }
    GpuMesh::from_verts(device, "CarMesh", &v, &i)
}

/// Sculpted Indian Bajaj-style green & yellow Guwahati auto-rickshaw with rounded wheels,
/// tapered front mudguard cowl, windshield pillars, passenger bench, and arched canvas canopy.
fn build_auto_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let yellow = [0.96, 0.78, 0.12, 0.0];
    let green = [0.10, 0.44, 0.22, 0.0];
    let canopy = [0.15, 0.15, 0.16, 0.0];
    let seat = [0.24, 0.18, 0.14, 0.0];
    let chrome = [0.68, 0.70, 0.74, 0.0];
    let glass = [0.22, 0.30, 0.36, 0.0];
    let lamp = [1.0, 0.96, 0.80, 0.0];
    let tail = [0.88, 0.14, 0.12, 0.0];

    // Lower green chassis + tapered nose cowl (-Z)
    push_box(&mut v, &mut i, Vec3::new(-0.66, 0.24, -0.78), Vec3::new(0.66, 0.64, 1.18), green, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.56, 0.26, -1.24), Vec3::new(0.56, 0.68, -0.76), green, 0.0);
    // Signature Guwahati yellow upper belt + front cowl hood
    push_box(&mut v, &mut i, Vec3::new(-0.66, 0.64, -0.78), Vec3::new(0.66, 0.98, 1.18), yellow, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.54, 0.68, -1.22), Vec3::new(0.54, 0.98, -0.76), yellow, 0.0);
    // Interior passenger bench + driver seat
    push_box(&mut v, &mut i, Vec3::new(-0.56, 0.56, 0.45), Vec3::new(0.56, 0.96, 0.98), seat, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.22, 0.56, -0.58), Vec3::new(0.22, 0.92, -0.20), seat, 0.0);
    // Windshield glass + tubular A-pillars & rear canopy supports
    push_box(&mut v, &mut i, Vec3::new(-0.50, 0.98, -1.16), Vec3::new(0.50, 1.54, -1.08), glass, 0.0);
    for sx in [-0.54f32, 0.54f32] {
        push_angled_segment(&mut v, &mut i, Vec3::new(sx, 0.96, -1.14), Vec3::new(sx, 1.56, -0.96), 0.028, 0.025, 6, yellow, 0.0);
        push_angled_segment(&mut v, &mut i, Vec3::new(sx, 0.96, 0.12), Vec3::new(sx, 1.58, 0.12), 0.024, 0.022, 6, chrome, 0.0);
    }
    // Arched dark canvas canopy + rear canvas panel
    push_box(&mut v, &mut i, Vec3::new(-0.64, 1.54, -1.04), Vec3::new(0.64, 1.66, 1.10), canopy, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.54, 1.66, -0.92), Vec3::new(0.54, 1.74, 1.02), canopy, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.64, 0.98, 0.92), Vec3::new(0.64, 1.56, 1.14), canopy, 0.0);
    // Round front headlight + chrome bumper + taillights
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.64, -1.22), Vec3::new(0.0, 0.64, -1.30), 0.11, 0.10, 8, lamp, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.58, 0.24, -1.30), Vec3::new(0.58, 0.30, -1.24), chrome, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.58, 0.56, 1.17), Vec3::new(-0.40, 0.68, 1.22), tail, 0.0);
    push_box(&mut v, &mut i, Vec3::new(0.40, 0.56, 1.17), Vec3::new(0.58, 0.68, 1.22), tail, 0.0);
    // 3 cylindrical wheels (1 front, 2 rear)
    push_wheel(&mut v, &mut i, 0.0, 0.22, -0.92, 0.08, 0.22);
    push_wheel(&mut v, &mut i, -0.56, 0.22, 0.84, 0.08, 0.22);
    push_wheel(&mut v, &mut i, 0.56, 0.22, 0.84, 0.08, 0.22);
    GpuMesh::from_verts(device, "AutoMesh", &v, &i)
}

/// Sculpted Guwahati blue/white E-Rickshaw (Toto) with cylindrical wheels and tubular canopy.
fn build_toto_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let body = [0.14, 0.50, 0.78, 0.0];
    let roof = [0.94, 0.94, 0.92, 0.0];
    let post = [0.62, 0.64, 0.68, 0.0];
    let seat = [0.22, 0.18, 0.16, 0.0];
    let glass = [0.24, 0.34, 0.42, 0.0];
    let lamp = [1.0, 0.96, 0.82, 0.0];

    push_box(&mut v, &mut i, Vec3::new(-0.62, 0.24, -1.24), Vec3::new(0.62, 0.82, 1.24), body, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.52, 0.56, 0.20), Vec3::new(0.52, 0.94, 1.06), seat, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.52, 0.84, -1.22), Vec3::new(0.52, 1.50, -1.16), glass, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.64, 1.58, -1.24), Vec3::new(0.64, 1.69, 1.24), roof, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.56, 1.69, -1.14), Vec3::new(0.56, 1.75, 1.14), roof, 0.0);
    for &(px, pz) in &[(-0.56, -1.14), (0.56, -1.14), (-0.56, 0.0), (0.56, 0.0), (-0.56, 1.14), (0.56, 1.14)] {
        push_prism(&mut v, &mut i, px, pz, 0.82, 1.58, 0.025, 0.025, 6, post, 0.0);
    }
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.64, -1.24), Vec3::new(0.0, 0.64, -1.32), 0.09, 0.08, 8, lamp, 0.0);
    push_wheel(&mut v, &mut i, 0.0, 0.22, -0.94, 0.075, 0.22);
    push_wheel(&mut v, &mut i, -0.54, 0.22, 0.86, 0.075, 0.22);
    push_wheel(&mut v, &mut i, 0.54, 0.22, 0.86, 0.075, 0.22);
    GpuMesh::from_verts(device, "TotoMesh", &v, &i)
}

fn build_bus_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let body = [0.84, 0.24, 0.20, 0.0];
    let stripe = [0.95, 0.86, 0.34, 0.0];
    let glass = [0.16, 0.22, 0.28, 0.0];
    let lamp = [1.0, 0.96, 0.80, 0.0];

    push_box(&mut v, &mut i, Vec3::new(-1.24, 0.38, -4.35), Vec3::new(1.24, 2.95, 4.35), body, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-1.25, 1.15, -4.36), Vec3::new(1.25, 1.42, 4.36), stripe, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-1.26, 1.68, -4.25), Vec3::new(1.26, 2.42, 4.25), glass, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-1.05, 0.68, -4.40), Vec3::new(-0.65, 0.92, -4.34), lamp, 0.0);
    push_box(&mut v, &mut i, Vec3::new(0.65, 0.68, -4.40), Vec3::new(1.05, 0.92, -4.34), lamp, 0.0);
    for &(wx, wz) in &[(-1.18, -2.85), (1.18, -2.85), (-1.18, 2.65), (1.18, 2.65)] {
        push_wheel(&mut v, &mut i, wx, 0.42, wz, 0.15, 0.42);
    }
    // Windshield, rear window, pillars, roof cap and paired tail lamps.
    push_box(&mut v, &mut i, Vec3::new(-1.10, 1.48, -4.38), Vec3::new(1.10, 2.62, -4.34), glass, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-1.02, 1.62, 4.34), Vec3::new(1.02, 2.46, 4.38), glass, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-1.24, 2.84, -4.36), Vec3::new(1.24, 2.98, 4.36), [0.92, 0.89, 0.79, 0.0], 0.0);
    for j in -3..=3 {
        let z = j as f32 * 1.12;
        push_box(&mut v, &mut i, Vec3::new(-1.27, 1.65, z-0.05), Vec3::new(1.27, 2.45, z+0.05), body, 0.0);
    }
    for x in [-1.0, 1.0] {
        push_box(&mut v, &mut i, Vec3::new(x-0.10, 0.64, 4.34), Vec3::new(x+0.10, 1.04, 4.40), [0.98, 0.05, 0.03, 0.0], 0.0);
    }
    for vertex in &mut v {
        vertex.pos[0] *= 2.3 / 2.66;
        vertex.pos[2] *= 9.0 / 8.8;
    }
    GpuMesh::from_verts(device, "BusMesh", &v, &i)
}

fn build_mini_truck_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let paint = [1.0; 4];
    let glass = [0.16, 0.22, 0.28, 0.0];
    let bed = [0.58, 0.60, 0.62, 0.0];
    push_box(&mut v, &mut i, Vec3::new(-0.76, 0.28, -1.6), Vec3::new(0.76, 0.70, 1.6), paint, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.75, 0.70, -1.58), Vec3::new(0.75, 1.74, -0.36), paint, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.76, 1.04, -1.59), Vec3::new(0.76, 1.60, -0.50), glass, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.76, 0.70, 1.52), Vec3::new(0.76, 1.16, 1.6), bed, 0.0);
    for x in [-0.72, 0.72] {
        push_box(&mut v, &mut i, Vec3::new(x-0.04, 0.70, -0.34), Vec3::new(x+0.04, 1.16, 1.52), bed, 0.0);
        for z in [-1.05, 1.05] {
            push_wheel(&mut v, &mut i, x, 0.30, z, 0.08, 0.30);
        }
    }
    GpuMesh::from_verts(device, "MiniTruckMesh", &v, &i)
}

fn build_bike_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let frame = [0.22, 0.26, 0.32, 0.0];
    let tank = [0.80, 0.22, 0.18, 0.0];
    let lamp = [1.0, 0.96, 0.80, 0.0];

    push_box(&mut v, &mut i, Vec3::new(-0.16, 0.36, -0.78), Vec3::new(0.16, 0.84, 0.78), frame, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.18, 0.76, -0.45), Vec3::new(0.18, 0.96, 0.05), tank, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.34, 0.96, -0.58), Vec3::new(0.34, 1.02, -0.48), frame, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.08, 0.82, -0.78), Vec3::new(0.08, 0.96, -0.68), lamp, 0.0);
    push_wheel(&mut v, &mut i, 0.0, 0.28, -0.59, 0.06, 0.28);
    push_wheel(&mut v, &mut i, 0.0, 0.28, 0.59, 0.06, 0.28);
    GpuMesh::from_verts(device, "BikeMesh", &v, &i)
}

fn build_quadruped_mesh(
    device: &wgpu::Device,
    label: &str,
    h: f32,
    w: f32,
    l: f32,
    col: [f32; 4],
) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let leg_h = h * 0.48;
    let hw = w * 0.5;
    let hl = l * 0.5;
    let dark = [col[0] * 0.72, col[1] * 0.72, col[2] * 0.72, 0.0];
    push_box(&mut v, &mut i, Vec3::new(-hw, leg_h, -hl), Vec3::new(hw, h, hl), col, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-hw * 0.62, h * 0.66, -hl - l * 0.26), Vec3::new(hw * 0.62, h * 1.12, -hl + 0.04), col, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-hw * 0.66, h * 1.08, -hl - l * 0.14), Vec3::new(-hw * 0.34, h * 1.24, -hl - l * 0.04), dark, 0.0);
    push_box(&mut v, &mut i, Vec3::new(hw * 0.34, h * 1.08, -hl - l * 0.14), Vec3::new(hw * 0.66, h * 1.24, -hl - l * 0.04), dark, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-hw * 0.12, h * 0.68, hl), Vec3::new(hw * 0.12, h * 0.88, hl + l * 0.18), dark, 0.0);
    let lw = (hw * 0.30).max(0.04);
    for &(lx, lz) in &[(-hw + lw, -hl + lw), (hw - lw, -hl + lw), (-hw + lw, hl - lw), (hw - lw, hl - lw)] {
        push_box(&mut v, &mut i, Vec3::new(lx - lw, 0.0, lz - lw), Vec3::new(lx + lw, leg_h, lz + lw), dark, 0.0);
    }
    GpuMesh::from_verts(device, label, &v, &i)
}

fn build_football_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let white = [0.96, 0.96, 0.94, 0.0];
    let black = [0.12, 0.12, 0.14, 0.0];
    push_prism(&mut v, &mut i, 0.0, 0.0, 0.0, 0.28, 0.11, 0.11, 8, white, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.14, 0.08, -0.05), Vec3::new(0.14, 0.20, 0.05), black, 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.05, 0.08, -0.14), Vec3::new(0.05, 0.20, 0.14), black, 0.0);
    GpuMesh::from_verts(device, "FootballMesh", &v, &i)
}

fn build_gamosa_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    push_box(&mut v, &mut i, Vec3::new(-0.32, -0.02, -0.18), Vec3::new(0.32, 0.04, 0.18), [0.97, 0.96, 0.93, 0.0], 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.32, -0.025, 0.10), Vec3::new(0.32, 0.045, 0.18), [0.84, 0.10, 0.12, 0.0], 0.0);
    push_box(&mut v, &mut i, Vec3::new(-0.32, -0.025, -0.18), Vec3::new(0.32, 0.045, -0.10), [0.84, 0.10, 0.12, 0.0], 0.0);
    GpuMesh::from_verts(device, "GamosaMesh", &v, &i)
}

/// Sculpted Assam Rhesus Macaque: tapered cylindrical torso & limbs, rounded head + muzzle, S-curved tail.
fn build_monkey_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let fur = [0.60, 0.45, 0.30, 0.0];
    let dark = [0.42, 0.31, 0.21, 0.0];
    let face = [0.82, 0.56, 0.46, 0.0];

    // Sculpted arched back/torso
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.30, 0.20), Vec3::new(0.0, 0.38, -0.18), 0.11, 0.125, 8, fur, 0.0);
    // Neck + rounded head + pale pink-tan muzzle (-Z)
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.38, -0.16), Vec3::new(0.0, 0.49, -0.25), 0.065, 0.088, 8, fur, 0.0);
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.48, -0.24), Vec3::new(0.0, 0.47, -0.36), 0.068, 0.045, 7, face, 0.0);
    // 4 tapered cylindrical limbs
    for &(lx, lz) in &[(-0.085, -0.14), (0.085, -0.14), (-0.085, 0.15), (0.085, 0.15)] {
        push_angled_segment(&mut v, &mut i, Vec3::new(lx, 0.0, lz), Vec3::new(lx, 0.30, lz), 0.028, 0.038, 6, dark, 0.0);
    }
    // Curled S-shaped tail (+Z)
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.32, 0.20), Vec3::new(0.0, 0.52, 0.28), 0.026, 0.022, 6, dark, 0.0);
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.52, 0.28), Vec3::new(0.0, 0.58, 0.38), 0.022, 0.015, 6, dark, 0.0);
    GpuMesh::from_verts(device, "MonkeyMesh", &v, &i)
}

/// Sculpted aerodynamic Guwahati bird (Pigeon/Crow/Myna/BlackKite) facing `-Z`:
/// tapered spindle body, rounded head + pointed beak, swept tapered wings, feathered fan tail.
fn build_bird_mesh(device: &wgpu::Device) -> GpuMesh {
    let mut v = Vec::new();
    let mut i = Vec::new();
    let plum = [1.0, 1.0, 1.0, 1.0];
    let wing = [0.84, 0.84, 0.86, 1.0];
    let beak = [0.92, 0.72, 0.18, 0.0];

    // Aerodynamic spindle torso
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.10, 0.16), Vec3::new(0.0, 0.13, -0.14), 0.045, 0.085, 8, plum, 0.0);
    // Rounded head + pointed yellow-ochre beak (-Z)
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.14, -0.12), Vec3::new(0.0, 0.19, -0.22), 0.062, 0.048, 8, plum, 0.0);
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.185, -0.21), Vec3::new(0.0, 0.175, -0.31), 0.024, 0.004, 6, beak, 0.0);
    // Swept tapered primary wings (left & right, slightly arched)
    for sign in [-1.0f32, 1.0f32] {
        push_angled_segment(
            &mut v,
            &mut i,
            Vec3::new(sign * 0.05, 0.14, -0.04),
            Vec3::new(sign * 0.28, 0.17, 0.02),
            0.055,
            0.036,
            5,
            wing,
            0.0,
        );
        push_angled_segment(
            &mut v,
            &mut i,
            Vec3::new(sign * 0.28, 0.17, 0.02),
            Vec3::new(sign * 0.50, 0.13, 0.10),
            0.036,
            0.012,
            5,
            wing,
            0.0,
        );
    }
    // Feathered fan tail (+Z)
    push_angled_segment(&mut v, &mut i, Vec3::new(0.0, 0.10, 0.14), Vec3::new(0.0, 0.09, 0.32), 0.042, 0.072, 5, wing, 0.0);
    GpuMesh::from_verts(device, "BirdMesh", &v, &i)
}
