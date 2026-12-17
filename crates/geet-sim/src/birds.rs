use crate::player::PlayerState;
use crate::traffic::Vehicle;
use crate::world_helpers::wrap_pi;
use geet_data::{GeoData, Rng, MANDIR};
use geet_world::QualityPreset;
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BirdKind {
    Pigeon,
    Crow,
    Myna,
    BlackKite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BirdState {
    Forage,
    Fly,
    Soar,
    Perch,
    Scatter,
}

#[derive(Debug, Clone)]
pub struct Bird {
    pub id: u32,
    pub kind: BirdKind,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub vx: f32,
    pub vy: f32,
    pub vz: f32,
    pub heading: f32,
    pub pitch: f32,
    pub wing_phase: f32,
    pub state: BirdState,
    pub flock_id: u8,
    pub scale: f32,
    pub timer: f32,
    pub home: [f32; 2],
}

#[derive(Debug, Clone)]
struct FlockSpec {
    flock_id: u8,
    roam_radius: f32,
    min_alt: f32,
    max_alt: f32,
    orbit_dir: f32,
}

#[derive(Debug, Clone)]
pub struct BirdWorld {
    flocks: Vec<FlockSpec>,
    initial_birds: Vec<Bird>,
    pub sim_time: f32,
}

/// Exact bird counts `(pigeons, mynas, crows, black_kites)` for each quality preset.
/// Totals: Low = 24, Medium = 48, High = 80.
pub fn bird_counts_for_quality(quality: QualityPreset) -> (usize, usize, usize, usize) {
    match quality {
        QualityPreset::Low => (8, 6, 6, 4),
        QualityPreset::Medium => (16, 12, 12, 8),
        QualityPreset::High => (28, 20, 20, 12),
    }
}

impl BirdWorld {
    pub fn spawn_all(
        geo: &GeoData,
        quality: QualityPreset,
        rng: &mut Rng,
    ) -> (Vec<Bird>, Self) {
        let (n_pigeon, n_myna, n_crow, n_kite) = bird_counts_for_quality(quality);

        let fc = geo.field_center();
        let pigeon_spots: [[f32; 2]; 5] = [
            [fc.x - 4.0, fc.y - 2.0],              // Geetanagar Field
            [MANDIR.gx, MANDIR.stair_top + 6.5],   // Geetanagar Mandir courtyard
            [-121.0, -76.0],                       // Mother Teresa Rd bazaar apron (Park forecourt)
            [-489.0, -54.0],                       // Hatigarh Stall Row bazaar apron
            [-1085.1, -1005.1],                    // Shraddhanjali Kanan plaza
        ];
        let myna_spots: [[f32; 2]; 4] = [
            [fc.x + 12.0, fc.y + 6.0],             // Geetanagar Field edge
            [MANDIR.gx - 8.0, MANDIR.stair_top + 4.0], // Geetanagar Mandir courtyard
            [-57.0, -72.0],                        // Mother Teresa Rd / Bus Stand apron
            [-1072.0, -996.0],                     // Shraddhanjali Kanan lawns
        ];
        let crow_spots: [[f32; 2]; 5] = [
            [-70.0, -68.0],                        // Mother Teresa Rd bazaar rooftops
            [18.0, -56.0],                         // Geetanagar Rd footpaths & trees
            [-495.0, -70.0],                       // Hatigarh Chariali bazaar
            [-95.0, -135.0],                       // Narikalbari roadside trees
            [-1055.0, -1040.0],                    // Zoo Road / Shraddhanjali trees
        ];
        let kite_spots: [[f32; 2]; 4] = [
            [78.0, 201.0],                         // Geetanagar Hills / View Point
            [-1310.0, -880.0],                     // Bharalu River channel
            [-1020.0, -1070.0],                    // Zoo Road / Assam State Zoo
            [-1253.7, 209.1],                      // Zoo Road Tiniali
        ];

        let mut flocks = Vec::new();
        let mut birds = Vec::new();
        let mut next_id = 1u32;
        let mut next_flock = 0u8;

        // Spawn Pigeons
        let mut spawn_group = |kind: BirdKind,
                               total: usize,
                               spots: &[[f32; 2]],
                               roam_radius: f32,
                               min_alt: f32,
                               max_alt: f32| {
            if total == 0 || spots.is_empty() {
                return;
            }
            let num_flocks = spots.len().min(total);
            for (fi, &spot) in spots.iter().take(num_flocks).enumerate() {
                let count = total / num_flocks + usize::from(fi < total % num_flocks);
                let flock_id = next_flock;
                next_flock = next_flock.wrapping_add(1);
                let orbit_dir = if fi % 2 == 0 { 1.0 } else { -1.0 };
                flocks.push(FlockSpec {
                    flock_id,
                    roam_radius,
                    min_alt,
                    max_alt,
                    orbit_dir,
                });

                for i in 0..count {
                    let ang = rng.range(0.0, TAU);
                    let (x, y, z, vx, vy, vz, state, scale, timer) = match kind {
                        BirdKind::Pigeon => {
                            let r = rng.range(0.8, 7.5);
                            let bx = spot[0] + ang.cos() * r;
                            let by = spot[1] + ang.sin() * r;
                            let g = geo.h_at(bx, by);
                            let st = if i % 5 == 4 {
                                BirdState::Perch
                            } else {
                                BirdState::Forage
                            };
                            let bz = if st == BirdState::Perch {
                                g + rng.range(4.5, 8.5)
                            } else {
                                g
                            };
                            (
                                bx,
                                by,
                                bz,
                                0.0,
                                0.0,
                                0.0,
                                st,
                                rng.range(0.92, 1.12),
                                rng.range(1.5, 6.0),
                            )
                        }
                        BirdKind::Myna => {
                            let r = rng.range(0.8, 8.5);
                            let bx = spot[0] + ang.cos() * r;
                            let by = spot[1] + ang.sin() * r;
                            let g = geo.h_at(bx, by);
                            let st = if i % 4 == 3 {
                                BirdState::Perch
                            } else {
                                BirdState::Forage
                            };
                            let bz = if st == BirdState::Perch {
                                g + rng.range(4.0, 9.0)
                            } else {
                                g
                            };
                            (
                                bx,
                                by,
                                bz,
                                0.0,
                                0.0,
                                0.0,
                                st,
                                rng.range(0.88, 1.08),
                                rng.range(1.2, 5.0),
                            )
                        }
                        BirdKind::Crow => {
                            let r = rng.range(2.0, 18.0);
                            let bx = spot[0] + ang.cos() * r;
                            let by = spot[1] + ang.sin() * r;
                            let g = geo.h_at(bx, by);
                            let st = match i % 3 {
                                0 => BirdState::Fly,
                                1 => BirdState::Perch,
                                _ => BirdState::Forage,
                            };
                            let (bz, bvx, bvy) = match st {
                                BirdState::Fly => {
                                    let spd = rng.range(6.0, 8.5);
                                    let h = ang + orbit_dir * std::f32::consts::FRAC_PI_2;
                                    (g + rng.range(9.0, 18.0), h.cos() * spd, h.sin() * spd)
                                }
                                BirdState::Perch => (g + rng.range(5.5, 11.5), 0.0, 0.0),
                                _ => (g, 0.0, 0.0),
                            };
                            (
                                bx,
                                by,
                                bz,
                                bvx,
                                bvy,
                                0.0,
                                st,
                                rng.range(0.95, 1.15),
                                rng.range(2.0, 7.5),
                            )
                        }
                        BirdKind::BlackKite => {
                            let r = rng.range(24.0, roam_radius);
                            let bx = spot[0] + ang.cos() * r;
                            let by = spot[1] + ang.sin() * r;
                            let g = geo.h_at(bx, by);
                            let agl = rng.range(min_alt + 2.0, max_alt - 2.0);
                            let spd = rng.range(8.0, 10.5);
                            let tangent = ang + orbit_dir * std::f32::consts::FRAC_PI_2;
                            (
                                bx,
                                by,
                                g + agl,
                                tangent.cos() * spd,
                                tangent.sin() * spd,
                                0.0,
                                BirdState::Soar,
                                rng.range(1.15, 1.38),
                                rng.range(6.0, 14.0),
                            )
                        }
                    };

                    let heading = if vx.hypot(vy) > 0.1 {
                        vy.atan2(vx)
                    } else {
                        rng.range(0.0, TAU)
                    };

                    birds.push(Bird {
                        id: next_id,
                        kind,
                            x,
                        y,
                        z,
                        vx,
                        vy,
                        vz,
                        heading,
                        pitch: 0.0,
                        wing_phase: rng.range(0.0, TAU),
                        state,
                        flock_id,
                        scale,
                        timer,
                        home: spot,
                    });
                    next_id += 1;
                }
            }
        };

        spawn_group(BirdKind::Pigeon, n_pigeon, &pigeon_spots, 24.0, 6.0, 16.0);
        spawn_group(BirdKind::Myna, n_myna, &myna_spots, 26.0, 5.5, 15.0);
        spawn_group(BirdKind::Crow, n_crow, &crow_spots, 42.0, 9.0, 22.0);
        spawn_group(BirdKind::BlackKite, n_kite, &kite_spots, 68.0, 28.0, 55.0);

        let initial_birds = birds.clone();
        let world = Self {
            flocks,
            initial_birds,
            sim_time: 0.0,
        };
        (birds, world)
    }

    pub fn reset(&mut self, birds: &mut Vec<Bird>, geo: &GeoData) {
        self.sim_time = 0.0;
        *birds = self.initial_birds.clone();
        for b in birds.iter_mut() {
            let g = geo.h_at(b.x, b.y);
            match b.state {
                BirdState::Forage => b.z = g,
                BirdState::Soar => b.z = b.z.clamp(g + 28.0, g + 55.0),
                _ => b.z = b.z.max(g + 1.5),
            }
        }
    }

    pub fn step(
        &mut self,
        dt: f32,
        birds: &mut [Bird],
        player: &PlayerState,
        vehicles: &[Vehicle],
        geo: &GeoData,
        rng: &mut Rng,
    ) {
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 || birds.is_empty() {
            return;
        }
        self.sim_time += dt;

        // Snapshot positions & velocities for clean Boids neighbor queries
        let snap: Vec<([f32; 3], [f32; 3], u8, BirdState)> = birds
            .iter()
            .map(|b| ([b.x, b.y, b.z], [b.vx, b.vy, b.vz], b.flock_id, b.state))
            .collect();

        let min_x = geo.bounds[0] + 15.0;
        let max_x = geo.bounds[1] - 15.0;
        let min_y = geo.bounds[2] + 15.0;
        let max_y = geo.bounds[3] - 15.0;

        for (idx, b) in birds.iter_mut().enumerate() {
            let spec = self.flocks.iter().find(|f| f.flock_id == b.flock_id);
            let roam = spec.map_or(28.0, |f| f.roam_radius);
            let min_alt = spec.map_or(6.0, |f| f.min_alt);
            let max_alt = spec.map_or(18.0, |f| f.max_alt);
            let orbit_dir = spec.map_or(1.0, |f| f.orbit_dir);

            let ground_z = geo.h_at(b.x, b.y);
            let agl = b.z - ground_z;

            // Proximity scatter check (player or vehicle within 8.0m) for grounded / low birds
            if b.kind != BirdKind::BlackKite
                && matches!(b.state, BirdState::Forage | BirdState::Perch)
                && agl < 4.5
            {
                if let Some(threat) = nearest_threat_within(b.x, b.y, b.z, player, vehicles, 8.0) {
                    let mut ex = b.x - threat[0];
                    let mut ey = b.y - threat[1];
                    let d = ex.hypot(ey);
                    if d < 1e-3 {
                        let ang = rng.range(0.0, TAU);
                        ex = ang.cos();
                        ey = ang.sin();
                    } else {
                        ex /= d;
                        ey /= d;
                    }
                    let jitter = rng.range(-0.45, 0.45);
                    let esc_ang = ey.atan2(ex) + jitter;
                    let burst = match b.kind {
                        BirdKind::Pigeon => rng.range(8.5, 11.0),
                        BirdKind::Myna => rng.range(7.5, 10.0),
                        BirdKind::Crow => rng.range(7.0, 9.5),
                        BirdKind::BlackKite => 9.0,
                    };
                    b.vx = esc_ang.cos() * burst;
                    b.vy = esc_ang.sin() * burst;
                    b.vz = rng.range(3.8, 5.8);
                    b.heading = esc_ang;
                    b.pitch = 0.45;
                    b.state = BirdState::Scatter;
                    b.timer = rng.range(3.5, 6.0);
                }
            }

            b.timer -= dt;

            match b.state {
                BirdState::Forage => {
                    step_forage(b, idx, &snap, dt, self.sim_time, roam, ground_z, rng);
                }
                BirdState::Perch => {
                    step_perch(b, dt, self.sim_time, ground_z, rng);
                }
                BirdState::Scatter => {
                    step_airborne(
                        b,
                        idx,
                        &snap,
                        dt,
                        roam,
                        min_alt + 2.0,
                        max_alt + 4.0,
                        ground_z,
                        true,
                        rng,
                    );
                    if b.timer <= 0.0 {
                        b.state = BirdState::Fly;
                        b.timer = rng.range(5.0, 11.0);
                    }
                }
                BirdState::Fly => {
                    step_airborne(
                        b,
                        idx,
                        &snap,
                        dt,
                        roam,
                        min_alt,
                        max_alt,
                        ground_z,
                        false,
                        rng,
                    );
                    if b.timer <= 0.0 {
                        let dist_home = (b.x - b.home[0]).hypot(b.y - b.home[1]);
                        if dist_home < roam * 0.85 {
                            if b.kind == BirdKind::Crow && rng.next_f32() < 0.55 {
                                b.state = BirdState::Perch;
                                b.vx = 0.0;
                                b.vy = 0.0;
                                b.vz = 0.0;
                                b.pitch = 0.0;
                                b.z = ground_z + rng.range(5.0, 10.5);
                                b.timer = rng.range(4.0, 10.0);
                            } else {
                                b.state = BirdState::Forage;
                                b.vx = 0.0;
                                b.vy = 0.0;
                                b.vz = 0.0;
                                b.pitch = 0.0;
                                b.z = ground_z;
                                b.timer = rng.range(3.0, 8.0);
                            }
                        } else {
                            b.timer = rng.range(3.0, 6.0);
                        }
                    }
                }
                BirdState::Soar => {
                    step_soar(
                        b,
                        idx,
                        &snap,
                        dt,
                        self.sim_time,
                        roam,
                        min_alt,
                        max_alt,
                        orbit_dir,
                        ground_z,
                    );
                }
            }

            // Soft bounds clamp
            b.x = b.x.clamp(min_x, max_x);
            b.y = b.y.clamp(min_y, max_y);

            // Safe altitude clamping above terrain
            let g_now = geo.h_at(b.x, b.y);
            match b.state {
                BirdState::Forage => {
                    b.z = g_now;
                    b.vz = 0.0;
                }
                BirdState::Perch => {
                    b.z = b.z.clamp(g_now + 2.5, g_now + 18.0);
                    b.vz = 0.0;
                }
                BirdState::Soar => {
                    b.z = b.z.clamp(g_now + 28.0, g_now + 55.0);
                }
                BirdState::Fly | BirdState::Scatter => {
                    b.z = b.z.clamp(g_now + 1.5, g_now + 65.0);
                }
            }

            // Wrap wing_phase & heading and guarantee all floats are finite
            b.wing_phase = b.wing_phase.rem_euclid(TAU);
            b.heading = wrap_pi(b.heading);
            b.pitch = b.pitch.clamp(-0.75, 0.75);
            sanitize_bird(b, geo);
        }
    }
}

fn nearest_threat_within(
    bx: f32,
    by: f32,
    bz: f32,
    player: &PlayerState,
    vehicles: &[Vehicle],
    radius: f32,
) -> Option<[f32; 2]> {
    let r2 = radius * radius;
    let mut best_d2 = r2;
    let mut best: Option<[f32; 2]> = None;

    let pdx = bx - player.x;
    let pdy = by - player.y;
    let pd2 = pdx * pdx + pdy * pdy;
    if pd2 < best_d2 && (bz - player.z).abs() < 6.0 {
        best_d2 = pd2;
        best = Some([player.x, player.y]);
    }

    for v in vehicles {
        let vdx = bx - v.x;
        let vdy = by - v.y;
        let vd2 = vdx * vdx + vdy * vdy;
        if vd2 < best_d2 && (bz - v.z).abs() < 6.0 {
            best_d2 = vd2;
            best = Some([v.x, v.y]);
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn step_forage(
    b: &mut Bird,
    idx: usize,
    snap: &[([f32; 3], [f32; 3], u8, BirdState)],
    dt: f32,
    sim_time: f32,
    roam: f32,
    ground_z: f32,
    rng: &mut Rng,
) {
    // Ground Boids separation so foraging flockmates don't overlap
    let mut sep_x = 0.0f32;
    let mut sep_y = 0.0f32;
    for (j, &(pos, _, fid, st)) in snap.iter().enumerate() {
        if j == idx || fid != b.flock_id || st != BirdState::Forage {
            continue;
        }
        let dx = b.x - pos[0];
        let dy = b.y - pos[1];
        let d2 = dx * dx + dy * dy;
        if d2 > 1e-4 && d2 < 1.2 * 1.2 {
            let d = d2.sqrt();
            sep_x += (dx / d) * (1.2 - d);
            sep_y += (dy / d) * (1.2 - d);
        }
    }

    // Alternate pecking pause vs short hop/walk
    let pecking = ((sim_time * 0.7 + b.id as f32 * 1.37).sin()) > -0.15;
    if pecking {
        b.vx *= (1.0 - 6.0 * dt).max(0.0);
        b.vy *= (1.0 - 6.0 * dt).max(0.0);
        // Gentle pecking bob in pitch
        b.pitch = -0.35 * (sim_time * 7.5 + b.id as f32).sin().abs();
        b.wing_phase += dt * 1.2;
    } else {
        let hx = b.home[0] - b.x;
        let hy = b.home[1] - b.y;
        let hd = hx.hypot(hy);
        let desired_ang = if hd > roam * 0.45 {
            hy.atan2(hx)
        } else {
            b.heading + (sim_time * 0.5 + b.id as f32 * 2.1).sin() * 0.6 * dt
        };
        let walk_spd = match b.kind {
            BirdKind::Myna => 1.05,
            BirdKind::Crow => 0.95,
            _ => 0.65,
        };
        let tx = desired_ang.cos() * walk_spd + sep_x * 1.4;
        let ty = desired_ang.sin() * walk_spd + sep_y * 1.4;
        let blend = (dt * 4.0).min(1.0);
        b.vx += (tx - b.vx) * blend;
        b.vy += (ty - b.vy) * blend;
        let spd = b.vx.hypot(b.vy);
        if spd > 0.08 {
            let d = wrap_pi(b.vy.atan2(b.vx) - b.heading);
            b.heading += d.clamp(-4.0 * dt, 4.0 * dt);
        }
        b.pitch = -0.08;
        b.wing_phase += dt * 3.0;
    }

    b.x += b.vx * dt;
    b.y += b.vy * dt;
    b.z = ground_z;
    b.vz = 0.0;

    if b.timer <= 0.0 {
        let r = rng.next_f32();
        if r < 0.35 {
            // Take off for a short flock flight
            let ang = rng.range(0.0, TAU);
            let spd = rng.range(6.0, 8.5);
            b.vx = ang.cos() * spd;
            b.vy = ang.sin() * spd;
            b.vz = rng.range(2.2, 3.6);
            b.heading = ang;
            b.state = BirdState::Fly;
            b.timer = rng.range(4.5, 9.5);
        } else {
            // Continue foraging with a new heading
            b.heading = wrap_pi(b.heading + rng.range(-1.6, 1.6));
            b.timer = rng.range(2.0, 6.0);
        }
    }
}

fn step_perch(b: &mut Bird, dt: f32, sim_time: f32, ground_z: f32, rng: &mut Rng) {
    b.vx = 0.0;
    b.vy = 0.0;
    b.vz = 0.0;
    b.pitch = (sim_time * 1.3 + b.id as f32).sin() * 0.08;
    b.wing_phase += dt * 0.8;
    b.z = b.z.max(ground_z + 3.0);

    if b.timer <= 0.0 {
        let ang = rng.range(0.0, TAU);
        let spd = rng.range(6.5, 9.0);
        b.vx = ang.cos() * spd;
        b.vy = ang.sin() * spd;
        b.vz = rng.range(1.0, 2.5);
        b.heading = ang;
        b.state = BirdState::Fly;
        b.timer = rng.range(5.0, 11.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn step_airborne(
    b: &mut Bird,
    idx: usize,
    snap: &[([f32; 3], [f32; 3], u8, BirdState)],
    dt: f32,
    roam: f32,
    min_alt: f32,
    max_alt: f32,
    ground_z: f32,
    is_scatter: bool,
    rng: &mut Rng,
) {
    // Boids separation, alignment, cohesion within flock
    let sep_r = 3.0f32;
    let neigh_r = 18.0f32;
    let mut sep = [0.0f32; 3];
    let mut ali = [0.0f32; 3];
    let mut coh = [0.0f32; 3];
    let mut n_count = 0.0f32;

    for (j, &(pos, vel, fid, st)) in snap.iter().enumerate() {
        if j == idx || fid != b.flock_id {
            continue;
        }
        if !matches!(st, BirdState::Fly | BirdState::Scatter) {
            continue;
        }
        let dx = b.x - pos[0];
        let dy = b.y - pos[1];
        let dz = b.z - pos[2];
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 > 1e-4 && d2 < neigh_r * neigh_r {
            let d = d2.sqrt();
            if d < sep_r {
                let w = (sep_r - d) / sep_r;
                sep[0] += (dx / d) * w;
                sep[1] += (dy / d) * w;
                sep[2] += (dz / d) * w;
            }
            ali[0] += vel[0];
            ali[1] += vel[1];
            ali[2] += vel[2];
            coh[0] += pos[0];
            coh[1] += pos[1];
            coh[2] += pos[2];
            n_count += 1.0;
        }
    }

    let mut ax = sep[0] * 14.0;
    let mut ay = sep[1] * 14.0;
    let mut az = sep[2] * 8.0;

    if n_count > 0.0 {
        ali[0] /= n_count;
        ali[1] /= n_count;
        ali[2] /= n_count;
        coh[0] = coh[0] / n_count - b.x;
        coh[1] = coh[1] / n_count - b.y;
        coh[2] = coh[2] / n_count - b.z;

        ax += (ali[0] - b.vx) * 1.6 + coh[0] * 0.55;
        ay += (ali[1] - b.vy) * 1.6 + coh[1] * 0.55;
        az += (ali[2] - b.vz) * 1.0 + coh[2] * 0.35;
    }

    // Home tether (weaker while actively scattering so birds flee cleanly)
    let hx = b.home[0] - b.x;
    let hy = b.home[1] - b.y;
    let hd = hx.hypot(hy);
    if !is_scatter && hd > roam {
        let pull = ((hd - roam) * 0.45).min(12.0);
        ax += (hx / hd) * pull;
        ay += (hy / hd) * pull;
    } else if !is_scatter {
        // Gentle circling swirl around home
        let tang_x = -hy / hd.max(1.0);
        let tang_y = hx / hd.max(1.0);
        ax += tang_x * 2.2;
        ay += tang_y * 2.2;
    }

    // Target altitude hold
    let target_z = ground_z + 0.5 * (min_alt + max_alt);
    az += (target_z - b.z) * 1.4 - b.vz * 1.2;

    // Slight natural wander
    if rng.next_f32() < dt * 1.5 {
        let w = rng.range(-2.0, 2.0);
        ax += -b.heading.sin() * w;
        ay += b.heading.cos() * w;
    }

    let cur_spd = b.vx.hypot(b.vy).max(1.0);
    let desired_vx = b.vx + ax * dt;
    let desired_vy = b.vy + ay * dt;
    let target_heading = desired_vy.atan2(desired_vx);

    // Smooth banked turn rate
    let max_turn = if is_scatter { 3.4 } else { 2.2 };
    let d_head = wrap_pi(target_heading - b.heading);
    b.heading = wrap_pi(b.heading + d_head.clamp(-max_turn * dt, max_turn * dt));

    let (min_spd, max_spd) = match (b.kind, is_scatter) {
        (BirdKind::Pigeon, true) => (8.0, 12.0),
        (BirdKind::Pigeon, false) => (6.5, 9.5),
        (BirdKind::Myna, true) => (7.5, 11.0),
        (BirdKind::Myna, false) => (5.8, 8.8),
        (BirdKind::Crow, true) => (7.5, 10.8),
        (BirdKind::Crow, false) => (6.0, 9.0),
        (BirdKind::BlackKite, _) => (7.5, 11.5),
    };
    let next_spd = desired_vx
        .hypot(desired_vy)
        .clamp(min_spd, max_spd)
        .max(cur_spd * 0.85);

    b.vx = b.heading.cos() * next_spd;
    b.vy = b.heading.sin() * next_spd;
    b.vz = (b.vz + az * dt).clamp(-4.0, 6.0);

    b.x += b.vx * dt;
    b.y += b.vy * dt;
    b.z += b.vz * dt;

    b.pitch = (b.vz / next_spd.max(1.0)).atan().clamp(-0.6, 0.6);
    let flap_rate = if is_scatter { 22.0 } else { 15.0 };
    b.wing_phase += dt * flap_rate;
}

#[allow(clippy::too_many_arguments)]
fn step_soar(
    b: &mut Bird,
    idx: usize,
    snap: &[([f32; 3], [f32; 3], u8, BirdState)],
    dt: f32,
    sim_time: f32,
    roam: f32,
    min_alt: f32,
    max_alt: f32,
    orbit_dir: f32,
    ground_z: f32,
) {
    // Wide thermal circling around home
    let rx = b.x - b.home[0];
    let ry = b.y - b.home[1];
    let r = rx.hypot(ry).max(1.0);
    let desired_r = roam * (0.68 + 0.18 * (sim_time * 0.12 + b.id as f32).sin());

    // Tangent + radial correction
    let tx = -ry / r * orbit_dir;
    let ty = rx / r * orbit_dir;
    let radial_corr = ((desired_r - r) * 0.12).clamp(-0.6, 0.6);
    let mut dir_x = tx + (rx / r) * radial_corr;
    let mut dir_y = ty + (ry / r) * radial_corr;

    // Gentle separation from nearby soaring kites
    for (j, &(pos, _, fid, st)) in snap.iter().enumerate() {
        if j == idx || fid != b.flock_id || st != BirdState::Soar {
            continue;
        }
        let dx = b.x - pos[0];
        let dy = b.y - pos[1];
        let d2 = dx * dx + dy * dy;
        if d2 > 1e-4 && d2 < 9.0 * 9.0 {
            let d = d2.sqrt();
            let w = (9.0 - d) / 9.0;
            dir_x += (dx / d) * w * 0.8;
            dir_y += (dy / d) * w * 0.8;
        }
    }

    let target_heading = dir_y.atan2(dir_x);
    let d_head = wrap_pi(target_heading - b.heading);
    b.heading = wrap_pi(b.heading + d_head.clamp(-1.1 * dt, 1.1 * dt));

    let spd = 8.5 + 1.5 * (sim_time * 0.25 + b.id as f32).sin();
    b.vx = b.heading.cos() * spd;
    b.vy = b.heading.sin() * spd;

    // Smooth thermal lift/sink between min_alt (28m) and max_alt (55m) above ground
    let mid_alt = 0.5 * (min_alt + max_alt);
    let amp = 0.42 * (max_alt - min_alt);
    let desired_z = ground_z + mid_alt + amp * (sim_time * 0.18 + b.id as f32 * 1.1).sin();
    let az = (desired_z - b.z) * 0.6 - b.vz * 0.9;
    b.vz = (b.vz + az * dt).clamp(-2.5, 2.5);

    b.x += b.vx * dt;
    b.y += b.vy * dt;
    b.z += b.vz * dt;

    b.pitch = (b.vz / spd.max(1.0)).atan().clamp(-0.3, 0.3);
    // Slow glide with occasional wingbeats
    let gliding = (sim_time * 0.4 + b.id as f32).sin() > -0.4;
    b.wing_phase += dt * if gliding { 1.4 } else { 7.5 };
}

fn sanitize_bird(b: &mut Bird, geo: &GeoData) {
    if !b.x.is_finite() || !b.y.is_finite() {
        b.x = b.home[0];
        b.y = b.home[1];
    }
    let g = geo.h_at(b.x, b.y);
    if !b.z.is_finite() {
        b.z = match b.state {
            BirdState::Soar => g + 38.0,
            BirdState::Forage => g,
            _ => g + 8.0,
        };
    }
    if !b.vx.is_finite() {
        b.vx = 0.0;
    }
    if !b.vy.is_finite() {
        b.vy = 0.0;
    }
    if !b.vz.is_finite() {
        b.vz = 0.0;
    }
    if !b.heading.is_finite() {
        b.heading = 0.0;
    }
    if !b.pitch.is_finite() {
        b.pitch = 0.0;
    }
    if !b.wing_phase.is_finite() {
        b.wing_phase = 0.0;
    }
}
