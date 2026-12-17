use crate::player::PlayerState;
use crate::world_helpers::{beside_main, ground_at, walkable, wrap_pi};
use geet_data::{GeoData, Rng};
use geet_world::{ColliderGrid, QualityPreset};
use std::f32::consts::TAU;

pub const PORI_PARK: [f32; 2] = [-118.0, -97.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimalKind {
    Dog,
    Cow,
    Goat,
    Monkey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimalAiState {
    Idle,
    Walk,
    Run,
    Lie,
    Sit,
    Approach,
    Sniff,
    Bark,
    Petted,
    Graze,
    Flee,
}

#[derive(Debug, Clone)]
pub struct Animal {
    pub id: String,
    pub kind: AnimalKind,
    pub name: Option<String>,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: f32,
    pub speed: f32,
    pub ai_state: AnimalAiState,
    pub phase: f32,
    /// Immutable spawn home so `new_game()` resets Pori and others cleanly.
    pub orig_home: [f32; 2],
    /// Current home (Pori's moves to PORI_PARK after completing her quest).
    pub home: [f32; 2],
    pub roam: f32,
    pub target: [f32; 2],
    pub timer: f32,
    pub lie: f32,
    pub sit: f32,
    pub head_pitch: f32,
    pub head_target: f32,
    pub wag: f32,
    pub wag_target: f32,
    pub pet_t: f32,
    pub follow_t: f32,
    pub bark_cd: f32,
    pub sniff_cd: f32,
    pub blocked_t: f32,
    pub sit_t: f32,
    pub following: bool,
    pub go_home: bool,
    pub lift: f32,
    pub scale: f32,
    pub radius: f32,
    pub herd_idx: Option<usize>,
    pub coat_idx: usize,
    pub hidden: bool,
}

#[derive(Debug, Clone)]
pub struct GoatHerd {
    pub hx: f32,
    pub hy: f32,
    pub cx: f32,
    pub cy: f32,
    pub timer: f32,
}

pub struct AnimalWorld {
    pub herds: Vec<GoatHerd>,
    pub sample_pts: Vec<[f32; 2]>,
    pub sim_time: f32,
    prev_px: f32,
    prev_py: f32,
}

impl AnimalWorld {
    pub fn spawn_all(
        geo: &GeoData,
        colliders: &ColliderGrid,
        quality: QualityPreset,
        rng: &mut Rng,
    ) -> (Vec<Animal>, Self) {
        let (n_dogs, n_cows, herd_sizes, n_monkeys): (usize, usize, &[usize], usize) = match quality
        {
            QualityPreset::Low => (6, 5, &[3, 3], 4),
            QualityPreset::Medium => (12, 9, &[3, 3, 3, 3], 8),
            QualityPreset::High => (18, 14, &[4, 4, 4, 3, 3], 12),
        };

        let sample_pts = build_samples(geo, colliders);
        let mut animals = Vec::new();
        let mut herds = Vec::new();

        // Pori at Hatigarh (immutable orig_home!)
        let pori_home = open_near(geo, colliders, -470.0, -70.0, 30.0);
        animals.push(new_animal(
            "pori",
            AnimalKind::Dog,
            Some("Pori".to_string()),
            pori_home,
            28.0,
            1.0,
            None,
            0,
            geo,
            rng,
        ));

        // Street dogs near bazaars, Mother Teresa Rd footpaths, and residential lanes
        let dog_spots: [(f32, f32, bool); 18] = [
            // (x, y_or_side, is_main_road_offset)
            (-135.0, -1.0, true),   // Park forecourt / tea stall bazaar
            (-20.0, 1.0, true),     // Geetanagar Field footpath
            (60.0, -1.0, true),     // Mandir gate footpath
            (-300.0, 1.0, true),    // Mother Teresa Rd mid-bazaar
            (-380.0, -1.0, true),   // West Mother Teresa Rd
            (-490.0, -52.0, false), // Hatigarh Stall Row bazaar
            (-57.0, -76.0, false),  // Geetanagar Bus Stand
            (-165.0, 20.0, false),  // Baikuntha Rd residential lane
            (-191.0, -42.0, false), // Ananda Path residential lane
            (-28.0, -113.0, false), // Narikalbari 3rd Bye Ln
            (-105.0, -188.0, false),// Narikalbari 2nd Bye Ln
            (168.0, -170.0, false), // SBI Branch Gitanagar lane
            (212.0, -12.0, false),  // Giri Path residential lane
            (250.0, -79.0, false),  // Chinaki Path footpath
            (-337.0, -145.0, false),// Neelam Path residential lane
            (-518.0, 24.0, false),  // Asomi Path / Hatigarh lane
            (-611.0, -82.0, false), // West Mother Teresa Rd bazaar
            (-1080.0, -1000.0, false), // Shraddhanjali Kanan / Zoo Rd footpath
        ];
        for (k, &(sx, sy, on_main)) in dog_spots.iter().take(n_dogs).enumerate() {
            let [bx, by] = if on_main {
                beside_main(geo, sx, sy, 3.0).0
            } else {
                [sx, sy]
            };
            let pos = open_near(geo, colliders, bx, by, 30.0);
            let mut a = new_animal(
                format!("dog{}", k + 1),
                AnimalKind::Dog,
                None,
                pos,
                55.0,
                rng.range(0.9, 1.1),
                None,
                k + 1,
                geo,
                rng,
            );
            a.timer = rng.range(1.0, 6.0);
            animals.push(a);
        }

        // Cows near Geetanagar Field, Mother Teresa Rd shoulders, and Narikalbari lanes
        let cow_spots: [(f32, f32, bool); 14] = [
            (-60.0, -4.0, false),   // Geetanagar Field west
            (19.0, -23.0, false),   // Geetanagar Field east
            (-19.0, 21.0, false),   // Geetanagar Field north
            (-150.0, -1.0, true),   // Mother Teresa Rd shoulder (park)
            (-28.0, -116.0, false), // Narikalbari 3rd Bye Ln
            (-42.0, -38.0, false),  // Geetanagar Field south apron
            (-250.0, 1.0, true),    // Mother Teresa Rd shoulder (mid)
            (-105.0, -184.0, false),// Narikalbari 2nd Bye Ln
            (120.0, -1.0, true),    // Geeta Nagar Rd / Mother Teresa shoulder
            (-410.0, 1.0, true),    // Mother Teresa Rd shoulder (west)
            (-68.0, -148.0, false), // Narikalbari residential lane
            (24.0, -198.0, false),  // 4th Bye Ln / Narikalbari
            (235.0, -1.0, true),    // East Mother Teresa Rd shoulder
            (-330.0, -140.0, false),// Neelam Path / Narikalbari edge
        ];
        for (k, &(cx, cy, on_main)) in cow_spots.iter().take(n_cows).enumerate() {
            let [bx, by] = if on_main {
                beside_main(geo, cx, cy, 3.2).0
            } else {
                [cx, cy]
            };
            let pos = open_near(geo, colliders, bx, by, 30.0);
            animals.push(new_animal(
                format!("cow{}", k + 1),
                AnimalKind::Cow,
                None,
                pos,
                22.0,
                rng.range(0.93, 1.05),
                None,
                k,
                geo,
                rng,
            ));
        }

        // Goat herds on Narikalbari hillsides and neighborhood slopes
        let herd_at = [
            [-120.0_f32, -128.0], // Narikalbari west hillside
            [-50.0, -162.0],      // Narikalbari central slope
            [-105.0, -195.0],     // Narikalbari 2nd Bye Ln hillside
            [18.0, -185.0],       // Narikalbari east slope
            [-50.0, 22.0],        // Geetanagar school hillside
        ];
        let mut goat_seq = 1usize;
        for (h_idx, &count) in herd_sizes.iter().enumerate() {
            let [hx, hy] = herd_at[h_idx % herd_at.len()];
            let center = open_near(geo, colliders, hx, hy, 30.0);
            herds.push(GoatHerd {
                hx: center[0],
                hy: center[1],
                cx: center[0],
                cy: center[1],
                timer: rng.range(5.0, 20.0),
            });
            for _ in 0..count {
                let gx = center[0] + rng.range(-2.5, 2.5);
                let gy = center[1] + rng.range(-2.5, 2.5);
                let pos = open_near(geo, colliders, gx, gy, 10.0);
                animals.push(new_animal(
                    format!("goat{}", goat_seq),
                    AnimalKind::Goat,
                    None,
                    pos,
                    30.0,
                    rng.range(0.85, 1.05),
                    Some(h_idx),
                    goat_seq,
                    geo,
                    rng,
                ));
                goat_seq += 1;
            }
        }

        // Assam Rhesus Macaques near Assam State Zoo edge, Geetanagar Mandir, and hill trees
        let monkey_spots: [[f32; 2]; 12] = [
            [-928.0, -1134.0], // Assam State Zoo main gate edge
            [49.5, -28.0],     // Geetanagar Mandir courtyard steps
            [78.0, 196.0],     // Geetanagar Hill / View Point trees
            [-945.0, -1108.0], // Assam State Zoo perimeter trees
            [38.0, -16.0],     // Geetanagar Mandir west slope trees
            [64.0, 172.0],     // Hill road trees below View Point
            [-916.0, -1158.0], // Assam State Zoo south wall edge
            [58.0, -10.0],     // Geetanagar Mandir east trees
            [-78.0, 92.0],     // Kanya Mahavidyalaya hill trees
            [-960.0, -1082.0], // Zoo Road / Botanical Garden edge
            [52.0, 6.0],       // Behind Geetanagar Mandir trees
            [102.0, 224.0],    // Upper hill trees near FSS
        ];
        for (k, &[mx, my]) in monkey_spots.iter().take(n_monkeys).enumerate() {
            let pos = open_near(geo, colliders, mx, my, 30.0);
            let mut a = new_animal(
                format!("monkey{}", k + 1),
                AnimalKind::Monkey,
                None,
                pos,
                32.0,
                rng.range(0.88, 1.08),
                None,
                k,
                geo,
                rng,
            );
            a.timer = rng.range(1.0, 4.5);
            animals.push(a);
        }

        let world = Self {
            herds,
            sample_pts,
            sim_time: 0.0,
            prev_px: 0.0,
            prev_py: 0.0,
        };
        (animals, world)
    }

    pub fn step(
        &mut self,
        dt: f32,
        animals: &mut [Animal],
        player: &PlayerState,
        geo: &GeoData,
        colliders: &ColliderGrid,
        rng: &mut Rng,
        pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
    ) {
        let dt = dt.min(0.05);
        if dt <= 0.0 {
            return;
        }
        self.sim_time += dt;
        let mv = (player.x - self.prev_px).hypot(player.y - self.prev_py) / dt;
        let pv = if mv > 40.0 { 0.0 } else { mv.max(0.0) };
        self.prev_px = player.x;
        self.prev_py = player.y;

        for h in &mut self.herds {
            h.timer -= dt;
            if h.timer <= 0.0 {
                h.timer = rng.range(25.0, 45.0);
                for _ in 0..6 {
                    let ang = rng.range(0.0, TAU);
                    let d = rng.range(3.0, 14.0);
                    let nx = h.hx + ang.cos() * d;
                    let ny = h.hy + ang.sin() * d;
                    if animal_ok(geo, colliders, nx, ny) {
                        h.cx = nx;
                        h.cy = ny;
                        break;
                    }
                }
            }
        }

        for a in animals.iter_mut() {
            let dx = a.x - player.x;
            let dy = a.y - player.y;
            let d2 = dx * dx + dy * dy;
            if !a.following && d2 > 200.0 * 200.0 {
                a.hidden = true;
                continue;
            }
            a.hidden = false;
            let awake = a.following || d2 < 150.0 * 150.0;
            if !awake {
                continue;
            }
            let pd = d2.sqrt();
            match a.kind {
                AnimalKind::Dog => {
                    step_dog(
                        a,
                        dt,
                        player,
                        pd,
                        pv,
                        self.sim_time,
                        &self.sample_pts,
                        geo,
                        colliders,
                        rng,
                        pending_sfx,
                    );
                }
                AnimalKind::Cow => {
                    step_cow(a, dt, player, pd, geo, colliders, rng);
                }
                AnimalKind::Goat => {
                    if let Some(h_idx) = a.herd_idx {
                        step_goat(
                            a,
                            dt,
                            player,
                            pd,
                            pv,
                            self.sim_time,
                            &mut self.herds[h_idx],
                            geo,
                            colliders,
                            rng,
                        );
                    }
                }
                AnimalKind::Monkey => {
                    step_monkey(
                        a,
                        dt,
                        player,
                        pd,
                        pv,
                        self.sim_time,
                        geo,
                        colliders,
                        rng,
                    );
                }
            }
            let rate = match a.kind {
                AnimalKind::Cow => 3.0,
                AnimalKind::Monkey => 6.0,
                _ => 5.0,
            };
            a.phase += a.speed * rate * dt;
            a.z = ground_at(geo, a.x, a.y);
            let target_lie = if a.ai_state == AnimalAiState::Lie { 1.0 } else { 0.0 };
            let target_sit = if a.ai_state == AnimalAiState::Sit { 1.0 } else { 0.0 };
            a.lie += (target_lie - a.lie) * (dt * 2.0).min(1.0);
            a.sit += (target_sit - a.sit) * (dt * 3.0).min(1.0);
            a.head_pitch += (a.head_target - a.head_pitch) * (dt * 6.0).min(1.0);
            a.wag += (a.wag_target - a.wag) * (dt * 5.0).min(1.0);
        }
    }
}

pub fn reset_animals_for_new_game(animals: &mut [Animal], geo: &GeoData) {
    for a in animals.iter_mut() {
        a.home = a.orig_home;
        a.following = false;
        a.go_home = false;
        a.follow_t = 0.0;
        a.pet_t = 0.0;
        a.x = a.orig_home[0];
        a.y = a.orig_home[1];
        a.z = ground_at(geo, a.x, a.y);
        a.ai_state = AnimalAiState::Idle;
        a.timer = 2.0;
        a.speed = 0.0;
        a.lift = 0.0;
    }
}

pub fn set_dog_follow(
    animals: &mut [Animal],
    id: &str,
    follow: bool,
    new_home: Option<[f32; 2]>,
    snap: bool,
    geo: &GeoData,
) {
    let Some(a) = animals
        .iter_mut()
        .find(|a| a.kind == AnimalKind::Dog && a.id == id)
    else {
        return;
    };
    if let Some(h) = new_home {
        a.home = h;
        if snap {
            a.x = h[0];
            a.y = h[1];
            a.z = ground_at(geo, a.x, a.y);
        }
    }
    a.following = follow;
    a.go_home = !follow;
    a.sit_t = 0.0;
    if follow {
        a.pet_t = 0.0;
        a.ai_state = AnimalAiState::Idle;
        a.timer = 1.0;
    } else {
        a.ai_state = AnimalAiState::Walk;
        a.timer = 1.0;
    }
}

pub fn feed_nearest_dog(animals: &mut [Animal], px: f32, py: f32) -> Option<String> {
    let mut best_idx = None;
    let mut best_d = 2.6_f32;
    for (i, a) in animals.iter().enumerate() {
        if a.hidden || a.kind != AnimalKind::Dog {
            continue;
        }
        let d = (a.x - px).hypot(a.y - py);
        if d < best_d {
            best_d = d;
            best_idx = Some(i);
        }
    }
    if let Some(i) = best_idx {
        let a = &mut animals[i];
        a.pet_t = 3.0;
        a.wag_target = 1.0;
        a.follow_t = 120.0;
        Some(a.id.clone())
    } else {
        None
    }
}

pub fn animal_blocking(animals: &[Animal], x: f32, y: f32, r: f32) -> Option<[f32; 2]> {
    for a in animals {
        if a.hidden || a.kind != AnimalKind::Cow {
            continue;
        }
        let rr = a.radius + r;
        if (a.x - x).powi(2) + (a.y - y).powi(2) < rr * rr {
            return Some([a.x, a.y]);
        }
    }
    None
}

fn animal_ok(geo: &GeoData, colliders: &ColliderGrid, x: f32, y: f32) -> bool {
    walkable(geo, colliders, x, y)
}

fn open_near(geo: &GeoData, colliders: &ColliderGrid, x: f32, y: f32, rmax: f32) -> [f32; 2] {
    if animal_ok(geo, colliders, x, y) {
        return [x, y];
    }
    let mut r = 1.5_f32;
    while r <= rmax {
        let mut a = 0.0_f32;
        while a < TAU {
            let px = x + a.cos() * r;
            let py = y + a.sin() * r;
            if animal_ok(geo, colliders, px, py) {
                return [px, py];
            }
            a += 0.5;
        }
        r += 1.5;
    }
    [x, y]
}

fn new_animal(
    id: impl Into<String>,
    kind: AnimalKind,
    name: Option<String>,
    pos: [f32; 2],
    roam: f32,
    scale: f32,
    herd_idx: Option<usize>,
    coat_idx: usize,
    geo: &GeoData,
    rng: &mut Rng,
) -> Animal {
    let radius = match kind {
        AnimalKind::Dog => 0.4,
        AnimalKind::Cow => 0.9,
        AnimalKind::Goat => 0.4,
        AnimalKind::Monkey => 0.35,
    };
    Animal {
        id: id.into(),
        kind,
        name,
        x: pos[0],
        y: pos[1],
        z: ground_at(geo, pos[0], pos[1]),
        heading: rng.range(0.0, TAU),
        speed: 0.0,
        ai_state: AnimalAiState::Idle,
        phase: rng.range(0.0, TAU),
        orig_home: pos,
        home: pos,
        roam,
        target: pos,
        timer: rng.range(1.0, 4.0),
        lie: 0.0,
        sit: 0.0,
        head_pitch: 0.0,
        head_target: 0.0,
        wag: 0.0,
        wag_target: 0.05,
        pet_t: 0.0,
        follow_t: 0.0,
        bark_cd: rng.range(0.0, 5.0),
        sniff_cd: rng.range(5.0, 25.0),
        blocked_t: 0.0,
        sit_t: 0.0,
        following: false,
        go_home: false,
        lift: 0.0,
        scale,
        radius,
        herd_idx,
        coat_idx,
        hidden: true,
    }
}

fn build_samples(geo: &GeoData, colliders: &ColliderGrid) -> Vec<[f32; 2]> {
    let mut pts = Vec::new();
    let mut add = |x: f32, y: f32| {
        if animal_ok(geo, colliders, x, y) {
            pts.push([x, y]);
        }
    };
    for rd in &geo.roads {
        if rd.w < 3.0 || rd.p.len() < 2 {
            continue;
        }
        let o = rd.w * 0.5 + 0.8;
        for i in 0..rd.p.len() {
            let p = rd.p[i];
            let i0 = i.saturating_sub(1);
            let i1 = (i + 1).min(rd.p.len() - 1);
            let tx = rd.p[i1][0] - rd.p[i0][0];
            let ty = rd.p[i1][1] - rd.p[i0][1];
            let l = tx.hypot(ty).max(1e-5);
            let nx = -ty / l;
            let ny = tx / l;
            add(p[0], p[1]);
            add(p[0] + nx * o, p[1] + ny * o);
            add(p[0] - nx * o, p[1] - ny * o);
        }
    }
    pts
}

fn pick_sample(a: &mut Animal, pts: &[[f32; 2]], dmin: f32, dmax: f32, rng: &mut Rng) -> bool {
    let lo = dmin * dmin;
    let hi = dmax * dmax;
    let r2 = a.roam * a.roam;
    let mut n = 0usize;
    let mut pick = None;
    for (i, p) in pts.iter().enumerate() {
        let d2 = (p[0] - a.x).powi(2) + (p[1] - a.y).powi(2);
        if d2 < lo || d2 > hi {
            continue;
        }
        let h2 = (p[0] - a.home[0]).powi(2) + (p[1] - a.home[1]).powi(2);
        if h2 > r2 {
            continue;
        }
        n += 1;
        if rng.next_f32() * (n as f32) < 1.0 {
            pick = Some(i);
        }
    }
    if let Some(idx) = pick {
        a.target = pts[idx];
        true
    } else {
        false
    }
}

fn face_to(a: &mut Animal, x: f32, y: f32, dt: f32, rate: f32) {
    let d = wrap_pi((y - a.y).atan2(x - a.x) - a.heading);
    a.heading += d.clamp(-rate * dt, rate * dt);
}

fn step_to(
    a: &mut Animal,
    tx: f32,
    ty: f32,
    spd: f32,
    dt: f32,
    turn: f32,
    geo: &GeoData,
    colliders: &ColliderGrid,
) -> u8 {
    let dx = tx - a.x;
    let dy = ty - a.y;
    let d = dx.hypot(dy);
    if d < 0.35 {
        return 1;
    }
    let df = wrap_pi(dy.atan2(dx) - a.heading);
    a.heading += df.clamp(-turn * dt, turn * dt);
    let f = if df.abs() < 1.0 { 1.0 } else { 0.15 };
    let st = (spd * f * dt).min(d);
    let nx = a.x + a.heading.cos() * st;
    let ny = a.y + a.heading.sin() * st;
    if animal_ok(geo, colliders, nx, ny) {
        a.x = nx;
        a.y = ny;
        a.speed = spd * f;
        a.blocked_t = 0.0;
        return 0;
    }
    if animal_ok(geo, colliders, nx, a.y) {
        a.x = nx;
        a.speed = spd * f * 0.6;
        a.blocked_t += dt * 0.6;
        return 0;
    }
    if animal_ok(geo, colliders, a.x, ny) {
        a.y = ny;
        a.speed = spd * f * 0.6;
        a.blocked_t += dt * 0.6;
        return 0;
    }
    a.speed = 0.0;
    a.blocked_t += dt;
    2
}

#[allow(clippy::too_many_arguments)]
fn step_dog(
    a: &mut Animal,
    dt: f32,
    player: &PlayerState,
    mut pd: f32,
    pv: f32,
    sim_t: f32,
    samples: &[[f32; 2]],
    geo: &GeoData,
    colliders: &ColliderGrid,
    rng: &mut Rng,
    pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
) {
    a.timer -= dt;
    a.bark_cd -= dt;
    a.sniff_cd -= dt;
    a.pet_t -= dt;
    a.speed = 0.0;
    a.head_target = 0.0;
    a.wag_target = 0.05;

    if a.following {
        if player.riding.is_some() {
            a.ai_state = AnimalAiState::Sit;
            a.sit_t = 9.0;
            return;
        }
        let hx = player.heading.cos();
        let hy = player.heading.sin();
        let gx = player.x - hx * 2.0 - hy * 0.7;
        let gy = player.y - hy * 2.0 + hx * 0.7;
        if pd > 70.0 {
            let o = open_near(geo, colliders, gx, gy, 8.0);
            a.x = o[0];
            a.y = o[1];
            a.blocked_t = 0.0;
            pd = (player.x - a.x).hypot(player.y - a.y);
        }
        a.wag_target = 0.45;
        if pd > 2.8 || (gx - a.x).hypot(gy - a.y) > 3.5 {
            let spd = (1.0 + (pd - 2.8) * 0.9).clamp(1.1, 5.5);
            step_to(a, gx, gy, spd, dt, 6.0, geo, colliders);
            a.ai_state = if a.speed > 2.2 {
                AnimalAiState::Run
            } else {
                AnimalAiState::Walk
            };
            a.sit_t = 0.0;
            if a.blocked_t > 1.5 && pd > 5.0 {
                let o = open_near(geo, colliders, gx, gy, 4.0);
                a.x = o[0];
                a.y = o[1];
                a.blocked_t = 0.0;
            }
        } else {
            face_to(a, player.x, player.y, dt, 5.0);
            a.sit_t = if pv < 0.4 { a.sit_t + dt } else { 0.0 };
            a.ai_state = if a.sit_t > 1.2 {
                AnimalAiState::Sit
            } else {
                AnimalAiState::Idle
            };
        }
        return;
    }

    if a.go_home {
        a.wag_target = 0.2;
        if step_to(a, a.home[0], a.home[1], 2.2, dt, 6.0, geo, colliders) != 0 || a.blocked_t > 2.0 {
            a.go_home = false;
            a.ai_state = AnimalAiState::Idle;
            a.timer = 2.0;
        } else {
            a.ai_state = AnimalAiState::Walk;
        }
        return;
    }

    if a.pet_t > 0.0 {
        face_to(a, player.x, player.y, dt, 5.0);
        a.ai_state = AnimalAiState::Petted;
        a.wag_target = 0.9;
        a.head_target = 0.1;
        return;
    }

    if pv > 6.0 && pd < 9.0 && a.bark_cd <= 0.0 && (a.ai_state != AnimalAiState::Lie || pd < 5.0) && rng.next_f32() < 0.7 {
        a.ai_state = AnimalAiState::Bark;
        a.timer = 1.1;
        a.bark_cd = rng.range(9.0, 14.0);
        pending_sfx.push(("bark".to_string(), Some([a.x, a.y]), 1.0));
    }

    match a.ai_state {
        AnimalAiState::Idle | AnimalAiState::Petted => {
            a.head_target = (sim_t * 0.8 + a.phase).sin() * 0.15;
            if pd < 16.0 && pd > 3.0 && a.sniff_cd <= 0.0 && pv < 5.0 && rng.next_f32() < dt * 0.1 {
                a.ai_state = AnimalAiState::Approach;
                a.timer = 12.0;
                return;
            }
            if a.timer <= 0.0 {
                let r = rng.next_f32();
                if r < 0.3 {
                    a.ai_state = AnimalAiState::Lie;
                    a.timer = rng.range(12.0, 35.0);
                } else if pick_sample(a, samples, 6.0, 28.0, rng) {
                    a.ai_state = AnimalAiState::Walk;
                    a.timer = rng.range(8.0, 16.0);
                } else {
                    a.ai_state = AnimalAiState::Idle;
                    a.timer = rng.range(2.0, 5.0);
                }
            }
        }
        AnimalAiState::Walk => {
            if step_to(a, a.target[0], a.target[1], 1.0, dt, 4.0, geo, colliders) != 0
                || a.blocked_t > 1.2
                || a.timer <= 0.0
            {
                a.ai_state = AnimalAiState::Idle;
                a.timer = rng.range(1.5, 5.0);
            }
            a.head_target = -0.1;
        }
        AnimalAiState::Lie => {
            if a.timer <= 0.0 || (pd < 2.2 && rng.next_f32() < dt * 0.5) {
                a.ai_state = AnimalAiState::Idle;
                a.timer = 2.0;
            }
        }
        AnimalAiState::Approach => {
            a.wag_target = 0.4;
            face_to(a, player.x, player.y, dt, 6.0);
            if pd < 1.7 {
                a.ai_state = AnimalAiState::Sniff;
                a.timer = 2.5;
                return;
            }
            step_to(a, player.x, player.y, 2.4, dt, 6.0, geo, colliders);
            if pv > 5.0 || a.timer <= 0.0 || pd > 22.0 {
                a.ai_state = AnimalAiState::Idle;
                a.timer = 3.0;
                a.sniff_cd = 20.0;
            }
        }
        AnimalAiState::Sniff => {
            face_to(a, player.x, player.y, dt, 5.0);
            a.head_target = -0.6;
            a.wag_target = 0.3;
            if a.timer <= 0.0 {
                a.ai_state = AnimalAiState::Idle;
                a.timer = 2.0;
                a.sniff_cd = rng.range(40.0, 60.0);
            }
        }
        AnimalAiState::Bark => {
            face_to(a, player.x, player.y, dt, 8.0);
            a.head_target = 0.3 + (sim_t * 18.0).sin() * 0.08;
            a.wag_target = 0.2;
            if a.timer <= 0.0 {
                a.ai_state = AnimalAiState::Idle;
                a.timer = 2.0;
            }
        }
        _ => {
            a.ai_state = AnimalAiState::Idle;
            a.timer = 2.0;
        }
    }
}

fn step_cow(
    a: &mut Animal,
    dt: f32,
    player: &PlayerState,
    pd: f32,
    geo: &GeoData,
    colliders: &ColliderGrid,
    rng: &mut Rng,
) {
    a.timer -= dt;
    a.pet_t -= dt;
    a.speed = 0.0;
    a.head_target = -0.2;

    if a.follow_t > 0.0 {
        a.follow_t -= dt;
        if pd > 2.6 {
            step_to(a, player.x, player.y, 1.4, dt, 2.5, geo, colliders);
            a.ai_state = AnimalAiState::Walk;
        } else {
            a.ai_state = AnimalAiState::Idle;
            face_to(a, player.x, player.y, dt, 2.0);
        }
        if a.follow_t <= 0.0 {
            a.ai_state = AnimalAiState::Graze;
            a.timer = rng.range(6.0, 14.0);
        }
        return;
    }
    if a.pet_t > 0.0 {
        face_to(a, player.x, player.y, dt, 2.0);
        a.ai_state = AnimalAiState::Idle;
        return;
    }

    match a.ai_state {
        AnimalAiState::Graze | AnimalAiState::Idle => {
            a.head_target = -0.9;
            if a.timer <= 0.0 {
                let r = rng.next_f32();
                if r < 0.25 {
                    a.ai_state = AnimalAiState::Lie;
                    a.timer = rng.range(25.0, 60.0);
                } else if r < 0.65 {
                    let ang = rng.range(0.0, TAU);
                    let d = rng.range(3.0, 9.0);
                    let nx = a.x + ang.cos() * d;
                    let ny = a.y + ang.sin() * d;
                    if (nx - a.home[0]).hypot(ny - a.home[1]) < a.roam && animal_ok(geo, colliders, nx, ny) {
                        a.target = [nx, ny];
                        a.ai_state = AnimalAiState::Walk;
                        a.timer = 25.0;
                    } else {
                        a.ai_state = AnimalAiState::Graze;
                        a.timer = rng.range(4.0, 8.0);
                    }
                } else {
                    a.ai_state = AnimalAiState::Graze;
                    a.timer = rng.range(6.0, 14.0);
                }
            }
        }
        AnimalAiState::Walk => {
            if step_to(a, a.target[0], a.target[1], 0.5, dt, 1.5, geo, colliders) != 0
                || a.blocked_t > 1.5
                || a.timer <= 0.0
            {
                a.ai_state = AnimalAiState::Graze;
                a.timer = rng.range(6.0, 14.0);
            }
            a.head_target = -0.5;
        }
        AnimalAiState::Lie => {
            if a.timer <= 0.0 {
                a.ai_state = AnimalAiState::Graze;
                a.timer = rng.range(6.0, 14.0);
            }
        }
        _ => {
            a.ai_state = AnimalAiState::Graze;
            a.timer = 5.0;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn step_goat(
    a: &mut Animal,
    dt: f32,
    player: &PlayerState,
    pd: f32,
    pv: f32,
    sim_t: f32,
    herd: &mut GoatHerd,
    geo: &GeoData,
    colliders: &ColliderGrid,
    rng: &mut Rng,
) {
    a.timer -= dt;
    a.speed = 0.0;
    a.lift *= 0.8;
    a.head_target = -0.2;

    if a.ai_state == AnimalAiState::Flee {
        let r = step_to(a, a.target[0], a.target[1], 4.8, dt, 8.0, geo, colliders);
        a.lift = (sim_t * 12.0 + a.phase).sin().abs() * 0.3;
        a.speed = 4.8;
        if r != 0 || a.timer <= 0.0 {
            a.ai_state = AnimalAiState::Graze;
            a.timer = rng.range(3.0, 6.0);
        }
        return;
    }

    if (pd < 7.0 && pv > 4.5) || pd < 1.6 {
        for _ in 0..6 {
            let away = (a.y - player.y).atan2(a.x - player.x) + rng.range(-0.8, 0.8);
            let nx = a.x + away.cos() * 9.0;
            let ny = a.y + away.sin() * 9.0;
            if animal_ok(geo, colliders, nx, ny) {
                a.target = [nx, ny];
                herd.cx = nx;
                herd.cy = ny;
                a.ai_state = AnimalAiState::Flee;
                a.timer = 1.8;
                return;
            }
        }
    }

    match a.ai_state {
        AnimalAiState::Graze | AnimalAiState::Idle => {
            a.head_target = -0.7;
            if a.timer <= 0.0 {
                let ang = rng.range(0.0, TAU);
                let d = rng.range(0.5, 4.0);
                let nx = herd.cx + ang.cos() * d;
                let ny = herd.cy + ang.sin() * d;
                if animal_ok(geo, colliders, nx, ny) {
                    a.target = [nx, ny];
                    a.ai_state = AnimalAiState::Walk;
                    a.timer = 15.0;
                } else {
                    a.ai_state = AnimalAiState::Graze;
                    a.timer = rng.range(3.0, 7.0);
                }
            }
        }
        AnimalAiState::Walk => {
            if step_to(a, a.target[0], a.target[1], 0.7, dt, 4.0, geo, colliders) != 0
                || a.blocked_t > 1.0
                || a.timer <= 0.0
            {
                a.ai_state = AnimalAiState::Graze;
                a.timer = rng.range(4.0, 10.0);
            }
            a.head_target = -0.2;
        }
        _ => {
            a.ai_state = AnimalAiState::Graze;
            a.timer = 3.0;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn step_monkey(
    a: &mut Animal,
    dt: f32,
    player: &PlayerState,
    pd: f32,
    pv: f32,
    sim_t: f32,
    geo: &GeoData,
    colliders: &ColliderGrid,
    rng: &mut Rng,
) {
    a.timer -= dt;
    a.speed = 0.0;
    a.lift *= (1.0 - 8.0 * dt).max(0.0);
    a.head_target = (sim_t * 1.4 + a.phase).sin() * 0.2;

    if a.ai_state == AnimalAiState::Flee {
        let r = step_to(a, a.target[0], a.target[1], 5.2, dt, 9.0, geo, colliders);
        a.lift = (sim_t * 13.0 + a.phase).sin().abs() * 0.42;
        if r != 0 || a.blocked_t > 0.9 || a.timer <= 0.0 {
            a.ai_state = AnimalAiState::Sit;
            a.timer = rng.range(2.0, 4.5);
        }
        return;
    }

    // Flee quickly when player gets too close or sprints nearby
    if (pd < 6.5 && pv > 2.5) || pd < 3.2 {
        for _ in 0..8 {
            let away = (a.y - player.y).atan2(a.x - player.x) + rng.range(-0.9, 0.9);
            let dist = rng.range(7.0, 14.0);
            let nx = a.x + away.cos() * dist;
            let ny = a.y + away.sin() * dist;
            if (nx - a.home[0]).hypot(ny - a.home[1]) < a.roam * 1.4
                && animal_ok(geo, colliders, nx, ny)
            {
                a.target = [nx, ny];
                a.ai_state = AnimalAiState::Flee;
                a.timer = rng.range(1.6, 2.8);
                return;
            }
        }
    }

    match a.ai_state {
        AnimalAiState::Graze | AnimalAiState::Idle | AnimalAiState::Sit => {
            if a.ai_state == AnimalAiState::Graze {
                a.head_target = -0.65 + (sim_t * 4.5 + a.phase).sin() * 0.12;
            } else if pd < 10.0 {
                face_to(a, player.x, player.y, dt, 4.0);
            }
            if a.timer <= 0.0 {
                let r = rng.next_f32();
                if r < 0.55 {
                    // Hop/forage to a nearby spot within home roam radius
                    let mut picked = false;
                    for _ in 0..6 {
                        let ang = rng.range(0.0, TAU);
                        let d = rng.range(2.5, 10.0);
                        let nx = a.home[0] + ang.cos() * d;
                        let ny = a.home[1] + ang.sin() * d;
                        if animal_ok(geo, colliders, nx, ny) {
                            a.target = [nx, ny];
                            a.ai_state = AnimalAiState::Walk;
                            a.timer = rng.range(4.0, 9.0);
                            picked = true;
                            break;
                        }
                    }
                    if !picked {
                        a.ai_state = AnimalAiState::Graze;
                        a.timer = rng.range(2.5, 5.5);
                    }
                } else if r < 0.8 {
                    a.ai_state = AnimalAiState::Graze;
                    a.timer = rng.range(3.0, 7.0);
                } else {
                    a.ai_state = AnimalAiState::Sit;
                    a.timer = rng.range(3.0, 6.5);
                }
            }
        }
        AnimalAiState::Walk => {
            let r = step_to(a, a.target[0], a.target[1], 2.1, dt, 6.5, geo, colliders);
            a.lift = (sim_t * 9.5 + a.phase).sin().abs() * 0.28;
            if r != 0 || a.blocked_t > 1.0 || a.timer <= 0.0 {
                a.ai_state = AnimalAiState::Graze;
                a.timer = rng.range(2.5, 6.0);
            }
        }
        _ => {
            a.ai_state = AnimalAiState::Graze;
            a.timer = 2.5;
        }
    }
}
