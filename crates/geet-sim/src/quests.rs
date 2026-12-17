use crate::animals::{set_dog_follow, Animal, PORI_PARK};
use crate::items::{
    discount_for_friend_level, find_item, find_shop, is_bihu_outfit, ShopSession,
};
use crate::npcs::{
    apply_quest_bonds, bond, friend_level, greet_line, likes_for, perk_for, DialogueChoice,
    DialogueContext, DialogueSession, Npc, NpcBehavior,
};
use crate::player::{CameraMode, PlayerState};
use crate::state::{GameState, QuestProgress, QuestStatus};
use crate::world_helpers::{beside_main, find_open, ground_at, nearest_on_main, walkable};
use geet_data::{point_in_poly, GeoData, Rng};
use geet_world::ColliderGrid;
use std::f32::consts::PI;

pub const BIHU_AT: f32 = 16.5;
pub const DANCE_POS: [f32; 2] = [-26.4, -28.7];
pub const DANCE_R: f32 = 4.6;
pub const PITHA_FOR_GUESTS: u32 = 2;
pub const SPOTS_3: &[&str] = &["hatigarh", "field", "park_tank"];
pub const PHOTO_IDS: &[&str] = &["mandir", "viewpoint", "hatigarh", "park", "field", "fss"];

pub const QUEST_ORDER: &[&str] = &[
    "morning_sah",
    "lost_ball",
    "football_match",
    "puja_flowers",
    "pori",
    "eyes_on_city",
    "rongali_bihu",
    "parcel_run",
    "gamosa_trail",
    "photo_walk",
    "scooter_errand",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Good,
    Warn,
    Quest,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub ttl: f32,
}

#[derive(Debug, Clone)]
pub struct Collectible {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub collected: bool,
}

pub const GAMOSA_SPOTS: &[[f32; 2]] = &[
    [-47.0, 6.0],
    [-30.0, -37.0],
    [11.0, -19.0],
    [-122.0, -101.0],
    [-76.0, -92.0],
    [47.5, -37.5],
    [49.5, -14.0],
    [75.5, 200.2],
    [97.1, 214.0],
    [84.0, 234.0],
    [-491.0, -48.0],
    [-490.0, 40.0],
    [-45.0, 29.0],
    [-65.0, 10.0],
    [-78.8, 89.0],
    [119.0, 235.0],
    [-104.4, 116.1],
    [239.0, 88.0],
    [168.9, -166.0],
    [-51.3, -77.3],
    [-309.0, 251.0],
    [-383.0, 40.0],
    [209.0, 130.0],
    [-228.0, 300.0],
];

#[derive(Debug, Clone)]
pub struct PlaceDef {
    pub id: &'static str,
    pub name: &'static str,
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub kind: &'static str,
}

pub const PLACES: &[PlaceDef] = &[
    PlaceDef { id: "field", name: "Geetanagar Field", x: -24.0, y: -22.0, r: 38.0, kind: "landmark" },
    PlaceDef { id: "mandir", name: "Mandir Gate", x: 49.5, y: -33.5, r: 20.0, kind: "temple" },
    PlaceDef { id: "viewpoint", name: "View Point", x: 78.0, y: 201.0, r: 18.0, kind: "view" },
    PlaceDef { id: "park", name: "Children's Park", x: -105.4, y: -93.9, r: 36.0, kind: "landmark" },
    PlaceDef { id: "tea_stall", name: "Park Forecourt Tea Stall", x: -121.0, y: -79.0, r: 14.0, kind: "shop" },
    PlaceDef { id: "hatigarh", name: "Hatigarh Chariali", x: -499.7, y: -78.0, r: 40.0, kind: "travel" },
    PlaceDef { id: "hat_stalls", name: "Hatigarh Stall Row", x: -489.3, y: -50.4, r: 18.0, kind: "shop" },
    PlaceDef { id: "busstand", name: "Geetanagar Bus Stand", x: -57.0, y: -74.0, r: 18.0, kind: "travel" },
    PlaceDef { id: "sbi", name: "SBI Branch Gitanagar", x: 168.9, y: -172.2, r: 24.0, kind: "landmark" },
    PlaceDef { id: "sbi_atm", name: "SBI ATM", x: -340.0, y: -78.0, r: 15.0, kind: "shop" },
    PlaceDef { id: "fss", name: "Faculty Senior Secondary School", x: 119.2, y: 241.2, r: 30.0, kind: "school" },
    PlaceDef { id: "kanya", name: "Kanya Mahavidyalaya", x: -78.9, y: 83.6, r: 30.0, kind: "school" },
    PlaceDef { id: "high_school", name: "Geetanagar High School", x: -45.0, y: 24.4, r: 28.0, kind: "school" },
    PlaceDef { id: "lp_school", name: "Geetanagar LP School", x: -68.0, y: 16.0, r: 20.0, kind: "school" },
    PlaceDef { id: "sparsh", name: "Sparsh High & Day Care", x: 6.0, y: -41.0, r: 16.0, kind: "school" },
    PlaceDef { id: "sarbojonin", name: "Sarbojonin Namghar", x: -100.0, y: 115.0, r: 25.0, kind: "temple" },
    PlaceDef { id: "rajohua", name: "Rajohua Namghar", x: 239.2, y: 83.6, r: 25.0, kind: "temple" },
    PlaceDef { id: "akanir", name: "Akanir Namghar", x: 433.0, y: -125.0, r: 25.0, kind: "temple" },
    PlaceDef { id: "hat_namghar", name: "Hatigarh Sarbojanin Namghar", x: -729.0, y: 93.0, r: 25.0, kind: "temple" },
    PlaceDef { id: "bura_gosai", name: "Sri Sri Bura Gosai Than", x: -746.0, y: 42.0, r: 25.0, kind: "temple" },
    PlaceDef { id: "jagannath", name: "Jagannath Mandir", x: -228.4, y: 300.4, r: 25.0, kind: "temple" },
    PlaceDef { id: "alakh_niranjan", name: "Alakh Niranjan Shiv Mandir", x: -510.0, y: 318.0, r: 25.0, kind: "temple" },
    PlaceDef { id: "shiv_mandir", name: "Shiv Mandir", x: -315.0, y: 251.0, r: 25.0, kind: "temple" },
    PlaceDef { id: "sai_baba", name: "Sai Baba and Shiv Mandir", x: -150.0, y: -321.0, r: 25.0, kind: "temple" },
    PlaceDef { id: "banquet", name: "Jonaki Kareng Banquet Garden", x: -183.4, y: -185.1, r: 30.0, kind: "landmark" },
    PlaceDef { id: "salsa", name: "Shanghai Salsa", x: -512.5, y: -130.8, r: 20.0, kind: "shop" },
    PlaceDef { id: "tennis", name: "Tennis Social", x: 248.2, y: -188.5, r: 25.0, kind: "landmark" },
];

#[derive(Debug, Clone, Copy)]
pub struct FieldAxes {
    pub cx: f32,
    pub cy: f32,
    pub ux: f32,
    pub uy: f32,
    pub lo: f32,
    pub hi: f32,
    pub goal_t: [f32; 2],
    pub goal_inward: [f32; 2],
}

impl FieldAxes {
    pub fn from_geo(geo: &GeoData) -> Self {
        let poly = &geo.field_poly;
        if poly.is_empty() {
            let fc = geo.field_center();
            return Self {
                cx: fc.x,
                cy: fc.y,
                ux: 1.0,
                uy: 0.0,
                lo: -25.0,
                hi: 25.0,
                goal_t: [-20.0, 20.0],
                goal_inward: [1.0, -1.0],
            };
        }
        let n = poly.len() as f32;
        let cx = poly.iter().map(|p| p[0]).sum::<f32>() / n;
        let cy = poly.iter().map(|p| p[1]).sum::<f32>() / n;
        let (mut sxx, mut syy, mut sxy) = (0.0_f32, 0.0_f32, 0.0_f32);
        for p in poly {
            let dx = p[0] - cx;
            let dy = p[1] - cy;
            sxx += dx * dx;
            syy += dy * dy;
            sxy += dx * dy;
        }
        let ang = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        let ux = ang.cos();
        let uy = ang.sin();
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for p in poly {
            let t = (p[0] - cx) * ux + (p[1] - cy) * uy;
            lo = lo.min(t);
            hi = hi.max(t);
        }
        Self {
            cx,
            cy,
            ux,
            uy,
            lo,
            hi,
            goal_t: [lo + 5.0, hi - 5.0],
            goal_inward: [1.0, -1.0],
        }
    }
}

#[derive(Debug, Clone)]
pub struct Football {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub vx: f32,
    pub vy: f32,
    pub vz: f32,
    pub r: f32,
    pub carried: bool,
    pub reset_t: f32,
    pub last_player_t: f32,
    pub last_kid_t: f32,
    pub axes: FieldAxes,
}

impl Football {
    pub fn new(geo: &GeoData) -> Self {
        let axes = FieldAxes::from_geo(geo);
        let z = ground_at(geo, axes.cx, axes.cy) + 0.11;
        Self {
            x: axes.cx,
            y: axes.cy,
            z,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            r: 0.11,
            carried: false,
            reset_t: 0.0,
            last_player_t: -99.0,
            last_kid_t: -99.0,
            axes,
        }
    }

    pub fn in_field(&self, geo: &GeoData) -> bool {
        !self.carried && point_in_poly(self.x, self.y, &geo.field_poly)
    }

    pub fn set_position(&mut self, geo: &GeoData, colliders: &ColliderGrid, x: f32, y: f32) {
        let [ox, oy] = if walkable(geo, colliders, x, y) {
            [x, y]
        } else {
            find_open(geo, colliders, x, y)
        };
        self.x = ox;
        self.y = oy;
        self.vx = 0.0;
        self.vy = 0.0;
        self.vz = 0.0;
        self.z = ground_at(geo, ox, oy) + self.r;
        self.carried = false;
        self.reset_t = 0.0;
    }

    pub fn kick_by_player(&mut self, heading: f32, sim_time: f32) {
        self.vx = heading.cos() * 9.0;
        self.vy = heading.sin() * 9.0;
        self.vz = 2.8;
        self.last_player_t = sim_time;
    }

    pub fn step(
        &mut self,
        dt: f32,
        sim_time: f32,
        player: &PlayerState,
        geo: &GeoData,
        colliders: &ColliderGrid,
    ) -> Option<(bool, usize)> {
        if self.carried {
            let h = player.heading;
            self.x = player.x + h.cos() * 0.32 - h.sin() * 0.18;
            self.y = player.y + h.sin() * 0.32 + h.cos() * 0.18;
            self.z = player.z + 0.95;
            if point_in_poly(player.x, player.y, &geo.field_poly) {
                self.carried = false;
                let mut dx = player.x + h.cos() * 0.7;
                let mut dy = player.y + h.sin() * 0.7;
                if !walkable(geo, colliders, dx, dy) {
                    dx = player.x;
                    dy = player.y;
                }
                self.set_position(geo, colliders, dx, dy);
            }
            return None;
        }

        if self.reset_t > 0.0 {
            self.reset_t -= dt;
            if self.reset_t <= 0.0 {
                self.reset_t = 0.0;
                self.set_position(geo, colliders, self.axes.cx, self.axes.cy);
            }
        }

        // Player dribbling
        if player.riding.is_none() && !player.seated && !player.flying && (self.z - player.z).abs() < 0.9 {
            let dx = self.x - player.x;
            let dy = self.y - player.y;
            let d = dx.hypot(dy);
            if d < 0.52 {
                let nx = if d > 1e-3 { dx / d } else { player.heading.cos() };
                let ny = if d > 1e-3 { dy / d } else { player.heading.sin() };
                let px = player.x + nx * 0.52;
                let py = player.y + ny * 0.52;
                if walkable(geo, colliders, px, py) {
                    self.x = px;
                    self.y = py;
                }
                let sp = player.vx.hypot(player.vy);
                if sp > 0.4 {
                    let want = sp * 1.35 + 0.6;
                    let along = self.vx * nx + self.vy * ny;
                    if along < want {
                        self.vx += nx * (want - along);
                        self.vy += ny * (want - along);
                    }
                    self.last_player_t = sim_time;
                }
            }
        }

        let sp0 = self.vx.hypot(self.vy);
        let gz0 = ground_at(geo, self.x, self.y) + self.r;
        if sp0 < 0.02 && self.vz == 0.0 && self.z <= gz0 + 0.005 {
            self.vx = 0.0;
            self.vy = 0.0;
            self.z = gz0;
            return None;
        }

        let n = ((sp0 * dt / 0.25).ceil() as usize).clamp(1, 4);
        let h = dt / n as f32;
        let mut scored: Option<(bool, usize)> = None;

        for _ in 0..n {
            let ox = self.x;
            let oy = self.y;
            let gz = ground_at(geo, self.x, self.y) + self.r;
            self.vz -= 9.8 * h;
            self.z += self.vz * h;
            if self.z <= gz {
                self.z = gz;
                self.vz = if self.vz < -1.2 {
                    -self.vz * 0.55
                } else {
                    0.0
                };
            }
            let nx = self.x + self.vx * h;
            let ny = self.y + self.vy * h;
            if walkable(geo, colliders, nx, ny) {
                self.x = nx;
                self.y = ny;
            } else if walkable(geo, colliders, nx, self.y) {
                self.x = nx;
                self.vy = -self.vy * 0.5;
            } else if walkable(geo, colliders, self.x, ny) {
                self.y = ny;
                self.vx = -self.vx * 0.5;
            } else {
                self.vx = -self.vx * 0.5;
                self.vy = -self.vy * 0.5;
            }
            if self.z <= ground_at(geo, self.x, self.y) + self.r + 0.01 {
                let s = self.vx.hypot(self.vy);
                if s > 0.0 {
                    let ns = (s - (0.5 + 0.2 * s) * h).max(0.0) / s;
                    self.vx *= ns;
                    self.vy *= ns;
                }
            }
            if self.reset_t <= 0.0 {
                for gi in 0..2 {
                    let gt = self.axes.goal_t[gi];
                    let inward = self.axes.goal_inward[gi];
                    let t0 = (ox - self.axes.cx) * self.axes.ux
                        + (oy - self.axes.cy) * self.axes.uy
                        - gt;
                    let t1 = (self.x - self.axes.cx) * self.axes.ux
                        + (self.y - self.axes.cy) * self.axes.uy
                        - gt;
                    if t0 * inward > 0.0 && t1 * inward <= 0.0 {
                        let lat = -(self.x - self.axes.cx) * self.axes.uy
                            + (self.y - self.axes.cy) * self.axes.ux;
                        if lat.abs() < 3.66
                            && self.z - ground_at(geo, self.x, self.y) < 2.44 + self.r
                        {
                            let by_player = sim_time - self.last_player_t < 8.0;
                            self.reset_t = 2.0;
                            scored = Some((by_player, gi));
                            break;
                        }
                    }
                }
            }
        }
        scored
    }
}

#[derive(Debug, Clone)]
pub struct DeliveryJob {
    pub id: u64,
    pub x: f32,
    pub y: f32,
    pub label: String,
    pub reward: i32,
    pub max_reward: i32,
    pub time_left: f32,
    pub late: bool,
}

#[derive(Debug, Clone)]
pub struct SpotInteractable {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub r: f32,
    pub label: String,
    pub kind: SpotAction,
}

#[derive(Debug, Clone)]
pub enum SpotAction {
    Atm(&'static str),
    Pump(usize),
    Bench { x: f32, y: f32, z: f32, heading: f32 },
    Bell,
    Binoculars,
    Prayer { id: &'static str, name: &'static str },
    JobBoard,
    TravelBus,
    TravelToto,
    Shop(&'static str),
}

#[derive(Debug, Clone)]
pub struct FastTravelStop {
    pub id: &'static str,
    pub name: &'static str,
    pub x: f32,
    pub y: f32,
    pub heading: f32,
}

pub struct QuestEngine {
    pub delivery: Option<DeliveryJob>,
    pub delivery_seq: u64,
    pub spots: Vec<SpotInteractable>,
    pub stops_bus: Vec<FastTravelStop>,
    pub stops_hill: Vec<FastTravelStop>,
    pub bino_cur: Option<&'static str>,
    pub bino_t: f32,
    pub u_seq: u64,
    pub dhol_t: f32,
    pub dhol_k: usize,
    tick_acc: f32,
}

impl QuestEngine {
    pub fn new(geo: &GeoData, colliders: &ColliderGrid) -> Self {
        let mut spots = Vec::new();
        // ATMs
        for (id, x, y, h) in [
            ("sbi_main", -340.0_f32, -78.6_f32, PI * 0.5),
            ("sbi_branch", 164.4, -172.0, 0.0),
        ] {
            let ix = x + h.cos() * 1.9;
            let iy = y + h.sin() * 1.9;
            spots.push(SpotInteractable {
                id: format!("atm:{}", id),
                x: ix,
                y: iy,
                z: ground_at(geo, ix, iy),
                r: 2.2,
                label: "Use the ATM".to_string(),
                kind: SpotAction::Atm(id),
            });
        }
        // Pumps
        for (i, [px, py]) in [
            [-58.8_f32, -40.9_f32],
            [-165.2, 90.5],
            [133.1, 139.0],
            [-460.8, 134.8],
        ]
        .iter()
        .enumerate()
        {
            let [ox, oy] = find_open(geo, colliders, *px, *py);
            spots.push(SpotInteractable {
                id: format!("pump:{}", i),
                x: ox,
                y: oy,
                z: ground_at(geo, ox, oy),
                r: 1.9,
                label: "Pump some water".to_string(),
                kind: SpotAction::Pump(i),
            });
        }
        // Benches
        for (id, bx, by, h) in [
            ("terrace1", 75.0_f32, 197.2_f32, -PI * 0.5),
            ("terrace2", 81.0, 197.2, -PI * 0.5),
            ("park1", -129.5, -99.4, PI * 0.5),
            ("park2", -124.1, -94.2, PI),
            ("park3", -110.0, -104.0, PI * 0.5),
            ("field1", -30.0, -39.8, PI * 0.5),
            ("field2", -53.0, -21.0, 0.0),
        ] {
            let [ox, oy] = find_open(geo, colliders, bx, by);
            let oz = ground_at(geo, ox, oy);
            spots.push(SpotInteractable {
                id: format!("bench:{}", id),
                x: ox,
                y: oy,
                z: oz,
                r: 1.5,
                label: "Sit down".to_string(),
                kind: SpotAction::Bench {
                    x: ox,
                    y: oy,
                    z: oz,
                    heading: h,
                },
            });
        }
        // Mandir bell
        spots.push(SpotInteractable {
            id: "bell".to_string(),
            x: 52.2,
            y: -31.2,
            z: ground_at(geo, 52.2, -31.2),
            r: 2.8,
            label: "Ring the bell".to_string(),
            kind: SpotAction::Bell,
        });
        // Binoculars
        spots.push(SpotInteractable {
            id: "binoculars".to_string(),
            x: geo.viewpoint[0],
            y: geo.viewpoint[1] - 3.4,
            z: ground_at(geo, geo.viewpoint[0], geo.viewpoint[1] - 3.4),
            r: 1.9,
            label: "Look through the binoculars".to_string(),
            kind: SpotAction::Binoculars,
        });
        // Prayer lamps
        for (id, name, x0, y0) in [
            ("sarbojonin", "Sarbojonin Namghar", -100.0_f32, 115.0_f32),
            ("rajohua", "Rajohua Namghar", 239.2, 83.6),
            ("shiv", "Shiv Mandir", -315.0, 251.0),
        ] {
            let [ox, oy] = find_open(geo, colliders, x0, y0);
            spots.push(SpotInteractable {
                id: format!("prayer:{}", id),
                x: ox,
                y: oy,
                z: ground_at(geo, ox, oy),
                r: 3.4,
                label: "Offer a prayer".to_string(),
                kind: SpotAction::Prayer { id, name },
            });
        }
        // Job board
        spots.push(SpotInteractable {
            id: "jobboard".to_string(),
            x: -490.9,
            y: -38.2,
            z: ground_at(geo, -490.9, -38.2),
            r: 2.4,
            label: "Check the job board".to_string(),
            kind: SpotAction::JobBoard,
        });
        // Travel
        let (_, bi) = nearest_on_main(geo, -57.0, -74.0);
        let (bus_p, _) = beside_main(geo, -57.0, -1.0, geo.main_road[bi][2] + 3.4);
        spots.push(SpotInteractable {
            id: "travel:bus".to_string(),
            x: bus_p[0],
            y: bus_p[1],
            z: ground_at(geo, bus_p[0], bus_p[1]),
            r: 2.4,
            label: "Wait for the bus (Rs 10)".to_string(),
            kind: SpotAction::TravelBus,
        });
        let (_, ti) = nearest_on_main(geo, -462.0, -70.0);
        let (toto_p, _) = beside_main(geo, -462.0, -1.0, geo.main_road[ti][2] + 2.0);
        spots.push(SpotInteractable {
            id: "travel:toto".to_string(),
            x: toto_p[0],
            y: toto_p[1],
            z: ground_at(geo, toto_p[0], toto_p[1]),
            r: 2.6,
            label: "Hire a toto".to_string(),
            kind: SpotAction::TravelToto,
        });
        // Direct shop counters
        for (sid, label, sx, sy, sr) in [
            ("hatigarh_kiosk", "Buy from the kiosk", -500.0_f32, -62.6_f32, 2.6_f32),
            ("sweets", "Buy from the sweet stall", -490.8, -60.2, 2.4),
        ] {
            spots.push(SpotInteractable {
                id: format!("shop:{}", sid),
                x: sx,
                y: sy,
                z: ground_at(geo, sx, sy),
                r: sr,
                label: label.to_string(),
                kind: SpotAction::Shop(sid),
            });
        }

        // Fast travel stops
        let (hat, _) = beside_main(geo, -470.0, -1.0, 5.5);
        let (park, _) = beside_main(geo, -116.0, -1.0, 5.5);
        let (east, _) = beside_main(geo, 250.0, -1.0, 5.5);
        let stops_bus = vec![
            FastTravelStop { id: "hatigarh", name: "Hatigarh Chariali", x: hat[0], y: hat[1], heading: PI * 0.5 },
            FastTravelStop { id: "park", name: "Children's Park", x: park[0], y: park[1], heading: -PI * 0.5 },
            FastTravelStop { id: "field", name: "Geetanagar Field", x: -20.0, y: -38.5, heading: PI * 0.5 },
            FastTravelStop { id: "mandir", name: "Mandir gate", x: 49.5, y: -44.5, heading: PI * 0.5 },
            FastTravelStop { id: "east", name: "Chinaki Path (east end)", x: east[0], y: east[1], heading: 0.0 },
        ];
        let stops_hill = vec![
            FastTravelStop { id: "viewpoint", name: "View point", x: geo.viewpoint[0], y: geo.viewpoint[1] + 0.2, heading: -PI * 0.5 },
            FastTravelStop { id: "fss", name: "Faculty School", x: 111.0, y: 216.0, heading: 1.2 },
            FastTravelStop { id: "sbi", name: "SBI Branch", x: 154.9, y: -164.2, heading: -0.5 },
            FastTravelStop { id: "kanya", name: "Kanya Mahavidyalaya", x: -78.8, y: 89.0, heading: -PI * 0.5 },
        ];

        Self {
            delivery: None,
            delivery_seq: 0,
            spots,
            stops_bus,
            stops_hill,
            bino_cur: None,
            bino_t: 0.0,
            u_seq: 0,
            dhol_t: 0.0,
            dhol_k: 0,
            tick_acc: 0.0,
        }
    }

    pub fn spawn_collectibles(&self, geo: &GeoData, colliders: &ColliderGrid, state: &GameState) -> Vec<Collectible> {
        GAMOSA_SPOTS
            .iter()
            .enumerate()
            .map(|(i, [x0, y0])| {
                let [x, y] = find_open(geo, colliders, *x0, *y0);
                let id = format!("gamosa_{}", i + 1);
                Collectible {
                    collected: state.is_collected(&id),
                    id,
                    x,
                    y,
                    z: ground_at(geo, x, y),
                }
            })
            .collect()
    }

    /// Idempotent initialization on new game or save load.
    /// Fixes JS parcel_run reload exploit by canceling any transient delivery job,
    /// removing orphan `parcel` items, and finalizing any stale Active `parcel_run` quest.
    pub fn on_start(
        &mut self,
        state: &mut GameState,
        geo: &GeoData,
        colliders: &ColliderGrid,
        animals: &mut [Animal],
        ball: &mut Football,
        collectibles: &mut [Collectible],
        npcs: &mut [Npc],
    ) {
        // Fix parcel_run reload exploit: cancel any active delivery & strip orphan parcels
        self.delivery = None;
        let orphan_parcels = state.item_count("parcel");
        if orphan_parcels > 0 {
            state.remove_item("parcel", orphan_parcels);
        }
        if let Some(pq) = state.quests.get_mut("parcel_run") {
            if pq.status == QuestStatus::Active {
                pq.status = QuestStatus::Done;
                pq.step = 2;
                pq.job_id = None;
            }
        }

        // Sync collectibles
        for c in collectibles.iter_mut() {
            c.collected = state.is_collected(&c.id);
        }

        // Sync u_seq
        self.u_seq = state
            .quests
            .values()
            .map(|q| q.updated_seq)
            .max()
            .unwrap_or(0);

        // Auto-start morning_sah
        if !state.quests.contains_key("morning_sah") {
            self.start_quest(state, "morning_sah", geo, colliders, ball, npcs);
        }
        // Auto-start gamosa_trail if any already collected
        let gam_count = state
            .collected
            .iter()
            .filter(|id| id.starts_with("gamosa_"))
            .count() as u32;
        if !state.quests.contains_key("gamosa_trail") && gam_count > 0 {
            self.start_quest(state, "gamosa_trail", geo, colliders, ball, npcs);
            if let Some(q) = state.quests.get_mut("gamosa_trail") {
                q.counter = gam_count;
            }
        }

        // Restore active quests
        if let Some(q) = state.quests.get_mut("lost_ball") {
            if q.status == QuestStatus::Active {
                let spot = q.spot.unwrap_or_else(|| ball_spot(geo, colliders));
                q.spot = Some(spot);
                if q.step > 1 {
                    q.step = 1;
                }
                ball.set_position(geo, colliders, spot[0], spot[1]);
                set_kids_playing(npcs, false);
            } else {
                set_kids_playing(npcs, true);
            }
        } else {
            ball.set_position(geo, colliders, ball.axes.cx, ball.axes.cy);
            set_kids_playing(npcs, true);
        }

        // Pori state (with immutable orig_home reset!)
        if is_done(state, "pori") {
            set_dog_follow(animals, "pori", false, Some(PORI_PARK), true, geo);
        } else {
            let following = is_active(state, "pori")
                && state.quests.get("pori").is_some_and(|q| q.step >= 3);
            set_dog_follow(animals, "pori", following, None, false, geo);
        }

        self.settle_all(state, geo, animals, ball, npcs, &mut Vec::new(), &mut Vec::new());
    }

    pub fn start_quest(
        &mut self,
        state: &mut GameState,
        id: &str,
        geo: &GeoData,
        colliders: &ColliderGrid,
        ball: &mut Football,
        npcs: &mut [Npc],
    ) -> bool {
        let repeatable = id == "parcel_run";
        if let Some(cur) = state.quests.get(id) {
            if cur.status == QuestStatus::Active || (cur.status == QuestStatus::Done && !repeatable) {
                return false;
            }
        }
        let prev_counter = state.quests.get(id).map(|q| q.counter).unwrap_or(0);
        self.u_seq += 1;
        let mut q = QuestProgress {
            status: QuestStatus::Active,
            step: 0,
            updated_seq: self.u_seq,
            ..Default::default()
        };
        match id {
            "lost_ball" => {
                let spot = ball_spot(geo, colliders);
                q.spot = Some(spot);
                ball.set_position(geo, colliders, spot[0], spot[1]);
                set_kids_playing(npcs, false);
            }
            "eyes_on_city" => {
                let seen: Vec<String> = SPOTS_3
                    .iter()
                    .filter(|s| state.get_flag(&format!("binocular_spotted_{}", s)))
                    .map(|s| s.to_string())
                    .collect();
                q.tags = seen;
            }
            "parcel_run" => {
                q.counter = prev_counter;
            }
            "gamosa_trail" => {
                q.counter = state
                    .collected
                    .iter()
                    .filter(|c| c.starts_with("gamosa_"))
                    .count() as u32;
            }
            "scooter_errand" => {
                q.timer = 120.0;
                state.set_flag("scooter_unlocked", true);
                state.add_item("cash_bag", 1);
            }
            _ => {}
        }
        state.quests.insert(id.to_string(), q);
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        dt: f32,
        sim_time: f32,
        player: &PlayerState,
        state: &mut GameState,
        geo: &GeoData,
        colliders: &ColliderGrid,
        animals: &mut [Animal],
        ball: &mut Football,
        collectibles: &mut [Collectible],
        npcs: &mut [Npc],
        toasts: &mut Vec<Toast>,
        pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
    ) {
        // Place discovery
        for p in PLACES {
            if state.is_discovered(p.id) {
                continue;
            }
            let d2 = (player.x - p.x).powi(2) + (player.y - p.y).powi(2);
            if d2 <= p.r * p.r && state.discover(p.id) {
                state.add_money(5);
                toasts.push(Toast {
                    text: format!("Discovered: {}", p.name),
                    kind: ToastKind::Good,
                    ttl: 4.0,
                });
                pending_sfx.push(("pickup".to_string(), None, 0.8));
            }
        }

        // Collectibles (Gamosas)
        for c in collectibles.iter_mut() {
            if c.collected {
                continue;
            }
            let d2 = (c.x - player.x).powi(2) + (c.y - player.y).powi(2);
            if d2 < 1.0 && (player.z - c.z).abs() < 1.8 && state.mark_collected(&c.id) {
                c.collected = true;
                state.add_money(5);
                pending_sfx.push(("pickup".to_string(), Some([c.x, c.y]), 0.9));
                let count = state
                    .collected
                    .iter()
                    .filter(|s| s.starts_with("gamosa_"))
                    .count() as u32;
                if !state.quests.contains_key("gamosa_trail") {
                    self.start_quest(state, "gamosa_trail", geo, colliders, ball, npcs);
                }
                if let Some(q) = state.quests.get_mut("gamosa_trail") {
                    q.counter = count;
                }
                toasts.push(Toast {
                    text: format!("Gamosa found ({}/24)", count),
                    kind: ToastKind::Good,
                    ttl: 3.5,
                });
            }
        }

        // Football physics & goals
        if let Some((by_player, _gi)) = ball.step(dt, sim_time, player, geo, colliders) {
            if by_player {
                state.stats.goals += 1;
                pending_sfx.push(("goal".to_string(), None, 1.0));
                if let Some(q) = state.quests.get_mut("football_match") {
                    if q.status == QuestStatus::Active && q.step == 1 {
                        q.counter += 1;
                        toasts.push(Toast {
                            text: format!("Goal! {}/3", q.counter.min(3)),
                            kind: ToastKind::Quest,
                            ttl: 3.0,
                        });
                    }
                }
            } else {
                pending_sfx.push(("goal".to_string(), None, 0.4));
                toasts.push(Toast {
                    text: "The kids score a goal!".to_string(),
                    kind: ToastKind::Info,
                    ttl: 3.0,
                });
            }
        }

        // Delivery job countdown
        if let Some(job) = &mut self.delivery {
            job.time_left = (job.time_left - dt).max(0.0);
            if job.time_left == 0.0 && !job.late {
                job.late = true;
                toasts.push(Toast {
                    text: "You are running late. The parcel is still waiting.".to_string(),
                    kind: ToastKind::Warn,
                    ttl: 4.0,
                });
            }
        }

        // Scooter errand countdown
        if let Some(q) = state.quests.get_mut("scooter_errand") {
            if q.status == QuestStatus::Active && q.timer > 0.0 {
                q.timer -= dt;
                if q.timer <= 0.0 {
                    q.timer = 0.0;
                    toasts.push(Toast {
                        text: "Time's up! Bahadur is still waiting for the bag".to_string(),
                        kind: ToastKind::Warn,
                        ttl: 4.0,
                    });
                }
            }
        }

        // Binocular spotting
        if player.camera_mode == CameraMode::Binocular {
            self.step_binoculars(dt, player, state, geo, toasts);
        } else {
            self.bino_cur = None;
            self.bino_t = 0.0;
        }

        // Bihu dhol beat SFX
        if dance_on(state) && (player.x - DANCE_POS[0]).hypot(player.y - DANCE_POS[1]) < 60.0 {
            self.dhol_t -= dt;
            if self.dhol_t <= 0.0 {
                let pat = [1.0_f32, 0.75, 1.0, 1.0, 0.75, 0.5];
                let vol = pat[self.dhol_k % pat.len()];
                pending_sfx.push(("dhol".to_string(), Some(DANCE_POS), vol));
                self.dhol_t = if self.dhol_k % 3 == 2 { 0.48 } else { 0.24 };
                self.dhol_k += 1;
            }
        }

        // Settle quest steps at ~3Hz
        self.tick_acc += dt;
        if self.tick_acc >= 0.3 {
            self.tick_acc = 0.0;
            self.settle_all(state, geo, animals, ball, npcs, toasts, pending_sfx);
        }
    }

    fn step_binoculars(
        &mut self,
        dt: f32,
        player: &PlayerState,
        state: &mut GameState,
        geo: &GeoData,
        toasts: &mut Vec<Toast>,
    ) {
        let fx = player.heading.cos() * player.pitch.cos();
        let fy = player.heading.sin() * player.pitch.cos();
        let fz = player.pitch.sin();
        let px = player.x;
        let py = player.y;
        let pz = player.z + 1.6;

        let targets: &[(&str, &str, f32, f32, f32)] = &[
            ("hatigarh", "Hatigarh Chariali", -499.7, -78.0, 6.0),
            ("field", "Geetanagar Field", -2.5, -16.7, 6.0),
            ("park_tank", "the park water tank", -105.4, -100.0, 12.0),
            ("mandir", "the Mandir gate", 49.5, -33.5, 6.0),
            ("sbi", "SBI Branch Gitanagar", 168.9, -172.2, 6.0),
            ("kanya", "Kanya Mahavidyalaya", -78.9, 83.6, 6.0),
        ];

        let mut best: Option<(&'static str, &'static str)> = None;
        let mut best_dot = 0.99756_f32; // cos(4 deg)
        for &(id, name, tx, ty, dz) in targets {
            let tz = ground_at(geo, tx, ty) + dz;
            let dx = tx - px;
            let dy = ty - py;
            let dzv = tz - pz;
            let len = (dx * dx + dy * dy + dzv * dzv).sqrt();
            if len < 1.0 {
                continue;
            }
            let dot = (dx * fx + dy * fy + dzv * fz) / len;
            if dot > best_dot {
                best_dot = dot;
                best = Some((id, name));
            }
        }

        let Some((id, name)) = best else {
            self.bino_cur = None;
            self.bino_t = 0.0;
            return;
        };
        if state.get_flag(&format!("binocular_spotted_{}", id)) {
            return;
        }
        if self.bino_cur != Some(id) {
            self.bino_cur = Some(id);
            self.bino_t = 0.0;
        }
        self.bino_t += dt;
        if self.bino_t >= 1.0 {
            state.set_flag(&format!("binocular_spotted_{}", id), true);
            toasts.push(Toast {
                text: format!("Spotted: {}", name),
                kind: ToastKind::Good,
                ttl: 3.5,
            });
            if let Some(q) = state.quests.get_mut("eyes_on_city") {
                if q.status == QuestStatus::Active
                    && q.step == 1
                    && SPOTS_3.contains(&id)
                    && !q.tags.iter().any(|s| s == id)
                {
                    q.tags.push(id.to_string());
                }
            }
        }
    }

    pub fn take_photo(
        &self,
        player: &PlayerState,
        state: &mut GameState,
        toasts: &mut Vec<Toast>,
        pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
    ) {
        state.stats.photos += 1;
        pending_sfx.push(("shutter".to_string(), None, 0.9));
        // In third person the camera can orbit independently of the avatar.
        let (fx, fy) = player.yaw.sin_cos();
        let mut best: Option<&PlaceDef> = None;
        let mut best_dot = 0.7_f32;
        for p in PLACES {
            let dx = p.x - player.x;
            let dy = p.y - player.y;
            let d = dx.hypot(dy);
            if d > 150.0 || d < 1.0 {
                continue;
            }
            let dot = (dx * fx + dy * fy) / d;
            if dot > best_dot {
                best_dot = dot;
                best = Some(p);
            }
        }
        if let Some(p) = best {
            toasts.push(Toast {
                text: format!("Photo: {}", p.name),
                kind: ToastKind::Info,
                ttl: 3.0,
            });
            if let Some(q) = state.quests.get_mut("photo_walk") {
                if q.status == QuestStatus::Active
                    && q.step == 1
                    && PHOTO_IDS.contains(&p.id)
                    && !q.tags.iter().any(|s| s == p.id)
                {
                    q.tags.push(p.id.to_string());
                    toasts.push(Toast {
                        text: format!("Photo of {} ({}/5)", p.name, q.tags.len()),
                        kind: ToastKind::Quest,
                        ttl: 3.5,
                    });
                }
            }
        } else {
            toasts.push(Toast {
                text: "Nice shot".to_string(),
                kind: ToastKind::Info,
                ttl: 2.5,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn settle_all(
        &mut self,
        state: &mut GameState,
        geo: &GeoData,
        animals: &mut [Animal],
        ball: &mut Football,
        npcs: &mut [Npc],
        toasts: &mut Vec<Toast>,
        pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
    ) {
        for &id in QUEST_ORDER {
            for _ in 0..6 {
                let Some(q) = state.quests.get(id).cloned() else {
                    break;
                };
                if q.status != QuestStatus::Active {
                    break;
                }
                match id {
                    "morning_sah" => {
                        if q.step == 1 && state.has_item("lal_sah", 1) {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step == 2 && !state.has_item("lal_sah", 1) {
                            self.to_step(state, id, 1, toasts);
                            continue;
                        }
                    }
                    "lost_ball" => {
                        if q.step == 0 {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step == 1 {
                            let spot = q.spot.unwrap_or([ball.x, ball.y]);
                            let d_pl = (state.player_pos[0] - ball.x).hypot(state.player_pos[1] - ball.y);
                            let d_spot = (ball.x - spot[0]).hypot(ball.y - spot[1]);
                            if d_pl < 6.0 || d_spot > 3.0 {
                                self.advance(state, id, toasts, pending_sfx);
                                continue;
                            }
                        }
                        if q.step == 2 && ball.in_field(geo) {
                            self.complete(state, id, None, animals, npcs, toasts, pending_sfx);
                            continue;
                        }
                    }
                    "football_match" => {
                        if q.step == 0 {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step == 1 && q.counter >= 3 {
                            self.complete(state, id, None, animals, npcs, toasts, pending_sfx);
                            continue;
                        }
                    }
                    "puja_flowers" => {
                        if q.step == 0 {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step == 1 && state.has_item("marigold", 1) {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step == 2 && !state.has_item("marigold", 1) {
                            self.to_step(state, id, 1, toasts);
                            continue;
                        }
                    }
                    "pori" => {
                        if q.step == 0 {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step == 1 && (q.flag || state.has_item("biscuits", 1)) {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step == 2 {
                            if q.flag {
                                self.advance(state, id, toasts, pending_sfx);
                                set_dog_follow(animals, "pori", true, None, false, geo);
                                continue;
                            } else if !state.has_item("biscuits", 1) {
                                self.to_step(state, id, 1, toasts);
                                continue;
                            }
                        }
                        if q.step == 3 {
                            let in_park = point_in_poly(
                                state.player_pos[0],
                                state.player_pos[1],
                                &geo.park_poly,
                            );
                            let pori_near = animals
                                .iter()
                                .find(|a| a.id == "pori")
                                .is_some_and(|a| {
                                    (a.x - state.player_pos[0]).hypot(a.y - state.player_pos[1])
                                        < 20.0
                                });
                            if in_park && pori_near {
                                self.complete(state, id, None, animals, npcs, toasts, pending_sfx);
                                continue;
                            }
                        }
                    }
                    "eyes_on_city" => {
                        if q.step == 0 {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step == 1 && q.tags.len() >= 3 {
                            self.complete(state, id, None, animals, npcs, toasts, pending_sfx);
                            continue;
                        }
                    }
                    "rongali_bihu" => {
                        if q.step == 0 {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        let ready = bihu_dressed(state) && state.item_count("pitha") >= PITHA_FOR_GUESTS;
                        if q.step == 1 && ready {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step == 2 && !ready {
                            self.to_step(state, id, 1, toasts);
                            continue;
                        }
                        if q.step == 3
                            && dance_on(state)
                            && (state.player_pos[0] - DANCE_POS[0])
                                .hypot(state.player_pos[1] - DANCE_POS[1])
                                < DANCE_R + 3.0
                        {
                            self.complete(state, id, None, animals, npcs, toasts, pending_sfx);
                            continue;
                        }
                    }
                    "parcel_run" => {
                        if q.step == 0 {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step >= 1 && self.delivery.is_none() {
                            self.complete(state, id, Some(0), animals, npcs, toasts, pending_sfx);
                            continue;
                        }
                    }
                    "gamosa_trail" => {
                        if q.counter >= 24 {
                            self.complete(state, id, None, animals, npcs, toasts, pending_sfx);
                            continue;
                        }
                    }
                    "photo_walk" => {
                        if q.step == 0 {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                        if q.step == 1 && q.tags.len() >= 5 {
                            self.complete(state, id, None, animals, npcs, toasts, pending_sfx);
                            continue;
                        }
                    }
                    "scooter_errand" => {
                        if q.step == 0 {
                            self.advance(state, id, toasts, pending_sfx);
                            continue;
                        }
                    }
                    _ => {}
                }
                break;
            }
        }
    }

    pub fn advance(
        &mut self,
        state: &mut GameState,
        id: &str,
        toasts: &mut Vec<Toast>,
        pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
    ) {
        self.u_seq += 1;
        let Some(q) = state.quests.get_mut(id) else {
            return;
        };
        q.step += 1;
        q.updated_seq = self.u_seq;
        pending_sfx.push(("quest".to_string(), None, 0.8));
        toasts.push(Toast {
            text: format!("Quest updated: {}", quest_title(id)),
            kind: ToastKind::Quest,
            ttl: 3.5,
        });
    }

    fn to_step(&mut self, state: &mut GameState, id: &str, step: usize, toasts: &mut Vec<Toast>) {
        self.u_seq += 1;
        if let Some(q) = state.quests.get_mut(id) {
            q.step = step;
            q.updated_seq = self.u_seq;
        }
        toasts.push(Toast {
            text: format!("Check objective: {}", quest_title(id)),
            kind: ToastKind::Warn,
            ttl: 3.5,
        });
    }

    pub fn complete(
        &mut self,
        state: &mut GameState,
        id: &str,
        reward_override: Option<i32>,
        animals: &mut [Animal],
        npcs: &mut [Npc],
        toasts: &mut Vec<Toast>,
        pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
    ) {
        self.u_seq += 1;
        let reward = reward_override.unwrap_or_else(|| default_reward(id));
        if let Some(q) = state.quests.get_mut(id) {
            q.status = QuestStatus::Done;
            q.step = 99;
            q.updated_seq = self.u_seq;
        }
        if reward > 0 {
            state.add_money(reward);
        }
        match id {
            "lost_ball" => {
                set_kids_playing(npcs, true);
            }
            "puja_flowers" => {
                state.add_buff("stamina", 300.0);
                toasts.push(Toast {
                    text: "Blessing: your stamina lasts longer for five minutes".to_string(),
                    kind: ToastKind::Good,
                    ttl: 4.5,
                });
            }
            "pori" => {
                if let Some(a) = animals.iter_mut().find(|a| a.id == "pori") {
                    a.home = PORI_PARK;
                    a.x = PORI_PARK[0];
                    a.y = PORI_PARK[1];
                    a.following = false;
                    a.go_home = true;
                    a.sit_t = 0.0;
                }
                toasts.push(Toast {
                    text: "Pori settles down on the park lawn".to_string(),
                    kind: ToastKind::Good,
                    ttl: 4.0,
                });
            }
            "eyes_on_city" => {
                state.set_flag("gamosa_map", true);
                toasts.push(Toast {
                    text: "Now you know where to look: gamosa markers show on your map".to_string(),
                    kind: ToastKind::Good,
                    ttl: 4.5,
                });
            }
            "gamosa_trail" => {
                state.set_flag("title_geetanagar_guide", true);
            }
            _ => {}
        }
        for msg in apply_quest_bonds(state, id, npcs) {
            toasts.push(Toast {
                text: msg,
                kind: ToastKind::Good,
                ttl: 4.0,
            });
        }
        pending_sfx.push(("quest".to_string(), None, 1.0));
        if reward > 0 {
            toasts.push(Toast {
                text: format!("Quest complete: {} (+Rs {})", quest_title(id), reward),
                kind: ToastKind::Good,
                ttl: 4.5,
            });
        }
    }

    pub fn start_delivery(
        &mut self,
        player: &PlayerState,
        state: &mut GameState,
        geo: &GeoData,
        colliders: &ColliderGrid,
        rng: &mut Rng,
        toasts: &mut Vec<Toast>,
    ) -> Option<&DeliveryJob> {
        if self.delivery.is_some() {
            return self.delivery.as_ref();
        }
        let blds = &geo.buildings;
        if blds.is_empty() {
            return None;
        }
        let mut found: Option<([f32; 2], f32)> = None;
        for _ in 0..500 {
            let idx = (rng.next_f32() * blds.len() as f32) as usize % blds.len();
            let b = &blds[idx];
            if b.p.len() < 3 {
                continue;
            }
            let cx = b.p.iter().map(|p| p[0]).sum::<f32>() / b.p.len() as f32;
            let cy = b.p.iter().map(|p| p[1]).sum::<f32>() / b.p.len() as f32;
            let d = (cx - player.x).hypot(cy - player.y);
            if !(120.0..=450.0).contains(&d) {
                continue;
            }
            let [ox, oy] = find_open(geo, colliders, cx, cy);
            if walkable(geo, colliders, ox, oy) {
                found = Some(([ox, oy], (ox - player.x).hypot(oy - player.y)));
                break;
            }
        }
        let Some(([x, y], d)) = found else {
            toasts.push(Toast {
                text: "No parcel jobs right now. Check again in a while.".to_string(),
                kind: ToastKind::Info,
                ttl: 3.0,
            });
            return None;
        };
        self.delivery_seq += 1;
        let base = (25.0 + d / 8.0).round() as i32;
        let max_reward = (base as f32 * 1.5).round() as i32;
        let house_num = 1 + ((rng.next_f32() * 80.0) as u32 % 80);
        let label = format!("House {}, Geetanagar", house_num);
        self.delivery = Some(DeliveryJob {
            id: self.delivery_seq,
            x,
            y,
            label: label.clone(),
            reward: base,
            max_reward,
            time_left: d / 3.0 + 40.0,
            late: false,
        });
        state.add_item("parcel", 1);
        toasts.push(Toast {
            text: format!("Parcel job: {}. Rs {} if you are on time.", label, max_reward),
            kind: ToastKind::Quest,
            ttl: 5.0,
        });
        self.delivery.as_ref()
    }

    pub fn hand_over_delivery(
        &mut self,
        state: &mut GameState,
        animals: &mut [Animal],
        npcs: &mut [Npc],
        toasts: &mut Vec<Toast>,
        pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
    ) -> bool {
        let Some(job) = self.delivery.take() else {
            return false;
        };
        if !state.remove_item("parcel", 1) {
            self.delivery = Some(job);
            return false;
        }
        let on_time = job.time_left > 0.0;
        let reward = ((job.reward as f32) * if on_time { 1.5 } else { 1.0 }).round() as i32;
        state.stats.deliveries += 1;
        state.add_money(reward);
        pending_sfx.push(("coin".to_string(), None, 0.9));
        if let Some(q) = state.quests.get_mut("parcel_run") {
            q.counter += 1;
        }
        self.complete(
            state,
            "parcel_run",
            Some(0),
            animals,
            npcs,
            toasts,
            pending_sfx,
        );
        toasts.push(Toast {
            text: if on_time {
                format!("Delivered on time. Rs {}.", reward)
            } else {
                format!("Delivered, but late. Rs {}.", reward)
            },
            kind: ToastKind::Good,
            ttl: 4.0,
        });
        true
    }
}

pub fn quest_title(id: &str) -> &'static str {
    match id {
        "morning_sah" => "Dadu's morning tea",
        "lost_ball" => "The lost ball",
        "football_match" => "Match on the field",
        "puja_flowers" => "Flowers for the puja",
        "pori" => "A friend for Pori",
        "eyes_on_city" => "Eyes on the city",
        "rongali_bihu" => "Rongali Bihu",
        "parcel_run" => "Parcel run",
        "gamosa_trail" => "The gamosa trail",
        "photo_walk" => "Photo walk",
        "scooter_errand" => "Scooter errand",
        _ => "Quest",
    }
}

pub fn default_reward(id: &str) -> i32 {
    match id {
        "morning_sah" => 30,
        "lost_ball" => 40,
        "football_match" => 60,
        "puja_flowers" => 25,
        "pori" => 20,
        "eyes_on_city" => 50,
        "rongali_bihu" => 120,
        "gamosa_trail" => 500,
        "photo_walk" => 80,
        "scooter_errand" => 70,
        _ => 0,
    }
}

pub fn is_active(state: &GameState, id: &str) -> bool {
    state
        .quests
        .get(id)
        .is_some_and(|q| q.status == QuestStatus::Active)
}

pub fn is_done(state: &GameState, id: &str) -> bool {
    state
        .quests
        .get(id)
        .is_some_and(|q| q.status == QuestStatus::Done)
}

pub fn bihu_dressed(state: &GameState) -> bool {
    state.wear.as_deref().is_some_and(is_bihu_outfit)
}

pub fn dance_on(state: &GameState) -> bool {
    state.time >= BIHU_AT
        && (is_done(state, "rongali_bihu")
            || state
                .quests
                .get("rongali_bihu")
                .is_some_and(|q| q.status == QuestStatus::Active && q.step >= 3))
}

fn set_kids_playing(npcs: &mut [Npc], playing: bool) {
    for n in npcs.iter_mut() {
        if matches!(n.id.as_str(), "rinku" | "moni" | "bablu") {
            n.behavior = if playing {
                NpcBehavior::Play
            } else {
                NpcBehavior::Idle
            };
        }
    }
}

pub fn ball_spot(geo: &GeoData, colliders: &ColliderGrid) -> [f32; 2] {
    let fc = geo.field_center();
    let cx = fc.x;
    let cy = fc.y + 90.0;
    let mut best: Option<[f32; 2]> = None;
    let mut best_d = f32::INFINITY;
    let ok = |x: f32, y: f32| {
        walkable(geo, colliders, x, y)
            && walkable(geo, colliders, x + 1.5, y)
            && walkable(geo, colliders, x - 1.5, y)
            && walkable(geo, colliders, x, y + 1.5)
            && walkable(geo, colliders, x, y - 1.5)
    };
    for r in &geo.roads {
        for k in 1..r.p.len() {
            let a = r.p[k - 1];
            let b = r.p[k];
            let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 4.0).ceil().max(1.0) as usize;
            for j in 0..=n {
                let t = j as f32 / n as f32;
                let x = a[0] + (b[0] - a[0]) * t;
                let y = a[1] + (b[1] - a[1]) * t;
                if y < fc.y + 60.0 || y > fc.y + 120.0 {
                    continue;
                }
                let d = (x - cx).hypot(y - cy);
                if d < best_d && ok(x, y) {
                    best_d = d;
                    best = Some([x, y]);
                }
            }
        }
    }
    best.unwrap_or_else(|| find_open(geo, colliders, cx, cy))
}

/// Starts a dialogue session with an NPC, recording daily talk and friendship perks.
pub fn begin_npc_dialogue(
    npc: &mut Npc,
    state: &mut GameState,
    toasts: &mut Vec<Toast>,
    pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
) -> DialogueSession {
    npc.talking = true;
    state.stats.talks += 1;
    let today = state.day;
    let mut prefix_lines = Vec::new();
    let first_today = state
        .friends
        .get(&npc.id)
        .is_none_or(|f| f.last_talk_day != today);

    if first_today {
        let lvl0 = friend_level(state, &npc.id);
        let (lvl, level_msg) = bond(state, &npc.id, &npc.name, &npc.title, 3);
        if let Some(rec) = state.friends.get_mut(&npc.id) {
            rec.last_talk_day = today;
        }
        if let Some(m) = level_msg {
            toasts.push(Toast {
                text: m,
                kind: ToastKind::Good,
                ttl: 3.5,
            });
            pending_sfx.push(("pickup".to_string(), None, 0.5));
        }
        if lvl0 >= 1 {
            if let Some(g) = greet_line(state, &npc.id, &npc.role) {
                prefix_lines.push(g);
            }
        }
        if lvl >= 3 {
            let perk_given = state
                .friends
                .get(&npc.id)
                .is_some_and(|f| f.last_perk_day == today);
            if !perk_given {
                if let Some(perk_id) = perk_for(&npc.id) {
                    if let Some(it) = find_item(perk_id) {
                        state.add_item(perk_id, 1);
                        if let Some(rec) = state.friends.get_mut(&npc.id) {
                            rec.last_perk_day = today;
                        }
                        prefix_lines.push(format!(
                            "Here, take a {}. No, no, keep your money. For you, today it is free.",
                            it.name.to_lowercase()
                        ));
                    }
                }
            }
        }
    }

    // Check if we can offer a liked gift
    let can_gift = state
        .friends
        .get(&npc.id)
        .is_none_or(|f| f.last_gift_day != today);
    if can_gift {
        let likes = likes_for(&npc.id, &npc.role);
        let quest_reserved = |item_id: &str| {
            (item_id == "lal_sah" && is_active(state, "morning_sah"))
                || (item_id == "marigold" && is_active(state, "puja_flowers"))
                || (item_id == "pitha" && is_active(state, "rongali_bihu"))
        };
        if let Some(&held) = likes
            .iter()
            .find(|&&it| state.has_item(it, 1) && !quest_reserved(it))
        {
            if let Some(it) = find_item(held) {
                let first_name = npc.name.split(' ').next().unwrap_or(&npc.name);
                prefix_lines.push(format!(
                    "{} looks at the {} in your bag.",
                    first_name,
                    it.name.to_lowercase()
                ));
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines: prefix_lines,
                    line_idx: 0,
                    choices: vec![
                        DialogueChoice {
                            text: format!("Give the {}", it.name.to_lowercase()),
                            value: "give".to_string(),
                            disabled: false,
                        },
                        DialogueChoice {
                            text: "Not now".to_string(),
                            value: "no".to_string(),
                            disabled: false,
                        },
                    ],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::GiftOffer {
                        npc_id: npc.id.clone(),
                        item_id: held.to_string(),
                    },
                };
            }
        }
    }

    build_npc_main_dialogue(npc, state, prefix_lines)
}

pub fn build_npc_main_dialogue(
    npc: &mut Npc,
    state: &GameState,
    mut lines: Vec<String>,
) -> DialogueSession {
    // Quest-specific dialogue
    match npc.id.as_str() {
        "dadu" => {
            if let Some(q) = state.quests.get("morning_sah") {
                if q.status == QuestStatus::Active && q.step == 0 {
                    lines.push("Ah, there you are! Kene aso, beta? I am Hemanta Bora, but all of Geetanagar just says Dadu.".to_string());
                    lines.push("Now, a small favour. A morning is not a morning without a glass of lal sah, red tea. Bina Baideu keeps a stall by the Children's Park, west along Mother Teresa Road.".to_string());
                    return DialogueSession {
                        speaker: npc.name.clone(),
                        role: npc.title.clone(),
                        lines,
                        line_idx: 0,
                        choices: vec![
                            DialogueChoice { text: "Of course, Dadu".to_string(), value: "ok".to_string(), disabled: false },
                            DialogueChoice { text: "Maybe later".to_string(), value: "later".to_string(), disabled: false },
                        ],
                        npc_id: Some(npc.id.clone()),
                        context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 0 },
                    };
                }
                if q.status == QuestStatus::Active && q.step == 2 {
                    if state.has_item("lal_sah", 1) {
                        lines.push("Ahhh, lal sah. Still hot. You are a good child.".to_string());
                        return DialogueSession {
                            speaker: npc.name.clone(),
                            role: npc.title.clone(),
                            lines,
                            line_idx: 0,
                            choices: vec![DialogueChoice {
                                text: "Here you go, Dadu".to_string(),
                                value: "deliver_tea".to_string(),
                                disabled: false,
                            }],
                            npc_id: Some(npc.id.clone()),
                            context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 2 },
                        };
                    } else {
                        lines.push("Where is my tea? Did you drink it on the way?".to_string());
                        return DialogueSession {
                            speaker: npc.name.clone(),
                            role: npc.title.clone(),
                            lines,
                            line_idx: 0,
                            choices: Vec::new(),
                            npc_id: Some(npc.id.clone()),
                            context: DialogueContext::None,
                        };
                    }
                }
            }
        }
        "rinku" => {
            if !state.quests.contains_key("lost_ball") {
                lines.push("Our ball flew over the wall into some lane up north. Will you find it?".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![
                        DialogueChoice { text: "I'll find it".to_string(), value: "start_lost_ball".to_string(), disabled: false },
                        DialogueChoice { text: "Not now".to_string(), value: "no".to_string(), disabled: false },
                    ],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 0 },
                };
            } else if is_done(state, "lost_ball") && !state.quests.contains_key("football_match") {
                lines.push("You found the ball! Want a proper game? Score three goals past Bablu and the field is yours.".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![
                        DialogueChoice { text: "Sure".to_string(), value: "start_match".to_string(), disabled: false },
                        DialogueChoice { text: "Not now".to_string(), value: "no".to_string(), disabled: false },
                    ],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 1 },
                };
            }
        }
        "purohit" => {
            if !state.quests.contains_key("puja_flowers") {
                lines.push("Hari Om. The morning puja needs fresh marigolds from Jonali's cart down by the stairs. Bring them to me, and ring the bell at the gate after.".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![
                        DialogueChoice { text: "Sure".to_string(), value: "start_puja".to_string(), disabled: false },
                        DialogueChoice { text: "Not now".to_string(), value: "no".to_string(), disabled: false },
                    ],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 0 },
                };
            } else if is_active(state, "puja_flowers")
                && state.quests.get("puja_flowers").is_some_and(|q| q.step == 2)
                && state.has_item("marigold", 1)
            {
                lines.push("Marigolds! Fresh as the morning. Dhonyobaad. Now ring the bell at the gate, once.".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![DialogueChoice {
                        text: "Offer the marigolds".to_string(),
                        value: "offer_marigold".to_string(),
                        disabled: false,
                    }],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 2 },
                };
            }
        }
        "raju" => {
            if !state.quests.contains_key("pori") {
                lines.push("Pori is the dog by the stalls. Thin as a bamboo stick, and sweeter than anyone you will meet. Will you buy her biscuits and walk her to the Children's Park?".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![
                        DialogueChoice { text: "Sure".to_string(), value: "start_pori".to_string(), disabled: false },
                        DialogueChoice { text: "Not now".to_string(), value: "no".to_string(), disabled: false },
                    ],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 0 },
                };
            }
        }
        "kakati" => {
            if !state.quests.contains_key("eyes_on_city") {
                lines.push("Want to learn to read the city? Look through the binoculars on the terrace and find Hatigarh, the field and the water tank in the Children's Park.".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![
                        DialogueChoice { text: "Sure".to_string(), value: "start_eyes".to_string(), disabled: false },
                        DialogueChoice { text: "Not now".to_string(), value: "no".to_string(), disabled: false },
                    ],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 0 },
                };
            }
        }
        "anjali" => {
            if !state.quests.contains_key("photo_walk") {
                lines.push("I need five good photographs of Geetanagar: the mandir, the View point, Hatigarh, the Children's Park, the field or the FSS school.".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![
                        DialogueChoice { text: "Sure".to_string(), value: "start_photo".to_string(), disabled: false },
                        DialogueChoice { text: "Not now".to_string(), value: "no".to_string(), disabled: false },
                    ],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 0 },
                };
            }
        }
        "dipen" => {
            lines.push("Parcels! Anything that goes anywhere in Geetanagar goes through me. Want some work?".to_string());
            return DialogueSession {
                speaker: npc.name.clone(),
                role: npc.title.clone(),
                lines,
                line_idx: 0,
                choices: vec![
                    DialogueChoice { text: "Give me a parcel".to_string(), value: "start_parcel".to_string(), disabled: false },
                    DialogueChoice { text: "Bye".to_string(), value: "no".to_string(), disabled: false },
                ],
                npc_id: Some(npc.id.clone()),
                context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 0 },
            };
        }
        "khagen" => {
            if is_done(state, "morning_sah") && !state.quests.contains_key("scooter_errand") {
                lines.push("I have a bag of cash for Bahadur at the SBI branch. Two minutes. My scooter is parked right by the kiosk. Will you do it?".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![
                        DialogueChoice { text: "I'll do it".to_string(), value: "start_scooter".to_string(), disabled: false },
                        DialogueChoice { text: "Buy something".to_string(), value: "buy".to_string(), disabled: false },
                        DialogueChoice { text: "Not now".to_string(), value: "no".to_string(), disabled: false },
                    ],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 0 },
                };
            }
        }
        "bahadur" => {
            if is_active(state, "scooter_errand") && state.has_item("cash_bag", 1) {
                lines.push("Cash bag from Khagen Da? Very good.".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![DialogueChoice {
                        text: "Hand over the cash bag".to_string(),
                        value: "deliver_cash".to_string(),
                        disabled: false,
                    }],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 1 },
                };
            }
        }
        "nabin" => {
            if !state.quests.contains_key("rongali_bihu") && is_done(state, "morning_sah") {
                lines.push("Tonight is the Bihu on this field! Bring two til pitha, and come dressed for Bihu: a mekhela sador, or a dhoti and kurta.".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![
                        DialogueChoice { text: "I will be there".to_string(), value: "start_bihu".to_string(), disabled: false },
                        DialogueChoice { text: "Not now".to_string(), value: "no".to_string(), disabled: false },
                    ],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 0 },
                };
            } else if is_active(state, "rongali_bihu")
                && state.quests.get("rongali_bihu").is_some_and(|q| q.step == 2)
                && bihu_dressed(state)
                && state.item_count("pitha") >= PITHA_FOR_GUESTS
            {
                lines.push("Ahh, til pitha, still soft. And look at you! Ekdom Bihu-r saaj, proper Bihu clothes. We start at half past four!".to_string());
                return DialogueSession {
                    speaker: npc.name.clone(),
                    role: npc.title.clone(),
                    lines,
                    line_idx: 0,
                    choices: vec![DialogueChoice {
                        text: "Hand over the til pitha".to_string(),
                        value: "offer_pitha".to_string(),
                        disabled: false,
                    }],
                    npc_id: Some(npc.id.clone()),
                    context: DialogueContext::QuestTalk { npc_id: npc.id.clone(), stage: 2 },
                };
            }
        }
        _ => {}
    }

    // Shopkeeper fallback
    if let Some(ref shop_id) = npc.shop {
        let greet = npc
            .greet
            .clone()
            .unwrap_or_else(|| "Ki khobor? What can I do for you?".to_string());
        lines.push(greet);
        return DialogueSession {
            speaker: npc.name.clone(),
            role: npc.title.clone(),
            lines,
            line_idx: 0,
            choices: vec![
                DialogueChoice { text: "Buy something".to_string(), value: "buy".to_string(), disabled: false },
                DialogueChoice { text: "Chat".to_string(), value: "chat".to_string(), disabled: false },
                DialogueChoice { text: "Bye".to_string(), value: "bye".to_string(), disabled: false },
            ],
            npc_id: Some(npc.id.clone()),
            context: DialogueContext::ShopMenu {
                npc_id: npc.id.clone(),
                shop_id: shop_id.clone(),
            },
        };
    }

    // General chat fallback
    if !npc.chat.is_empty() {
        let k = npc.chat_turn % npc.chat.len();
        npc.chat_turn += 1;
        for l in &npc.chat[k] {
            lines.push(l.clone());
        }
    } else if !npc.lines.is_empty() {
        lines.push(npc.lines[0].clone());
    } else {
        lines.push("Nomoskar!".to_string());
    }

    DialogueSession {
        speaker: npc.name.clone(),
        role: npc.title.clone(),
        lines,
        line_idx: 0,
        choices: Vec::new(),
        npc_id: Some(npc.id.clone()),
        context: DialogueContext::None,
    }
}

pub fn open_shop_for(
    shop_id: &str,
    npc_id: Option<&str>,
    state: &GameState,
) -> Option<ShopSession> {
    let disc = npc_id
        .map(|id| discount_for_friend_level(friend_level(state, id)))
        .unwrap_or(0.0);
    let _ = find_shop(shop_id)?;
    ShopSession::open(shop_id, None, None, disc)
}

pub fn step_football_match(
    dt: f32,
    sim_time: f32,
    ball: &mut Football,
    geo: &GeoData,
    npcs: &mut [Npc],
    rng: &mut Rng,
) {
    if ball.carried || ball.reset_t > 0.0 || !ball.in_field(geo) {
        return;
    }
    let ax = &ball.axes;
    let mut best_idx = [None::<usize>; 2];
    let mut best_d = [f32::INFINITY; 2];

    for (i, n) in npcs.iter().enumerate() {
        if n.dead || n.talking || n.behavior != NpcBehavior::Football {
            continue;
        }
        let Some(team) = n.team else { continue };
        let t = team as usize;
        if t > 1 {
            continue;
        }
        let d = (ball.x - n.x).hypot(ball.y - n.y);
        if d < best_d[t] {
            best_d[t] = d;
            best_idx[t] = Some(i);
        }
    }

    for (i, n) in npcs.iter_mut().enumerate() {
        if n.dead || n.talking || n.behavior != NpcBehavior::Football {
            continue;
        }
        let Some(team) = n.team else { continue };
        let t = team as usize;
        if best_idx[t] == Some(i) {
            n.wp_x = ball.x;
            n.wp_y = ball.y;
            n.has_w = true;
            let d = (ball.x - n.x).hypot(ball.y - n.y);
            if d < 0.7 && sim_time - ball.last_kid_t > 0.3 {
                let opp_t = ax.goal_t[1 - t];
                let gx = ax.cx + ax.ux * opp_t;
                let gy = ax.cy + ax.uy * opp_t;
                let ang = (gy - ball.y).atan2(gx - ball.x) + (rng.next_f32() - 0.5) * 0.3;
                let speed = 6.0 + rng.next_f32() * 4.0;
                ball.vx = ang.cos() * speed;
                ball.vy = ang.sin() * speed;
                ball.vz = 1.2;
                ball.last_kid_t = sim_time;
                ball.last_player_t = -99.0;
            }
        } else {
            let own_t = ax.goal_t[t];
            let dir = if t == 0 { 1.0 } else { -1.0 };
            let bt = (ball.x - ax.cx) * ax.ux + (ball.y - ax.cy) * ax.uy;
            let bl = -(ball.x - ax.cx) * ax.uy + (ball.y - ax.cy) * ax.ux;
            let (ft, fl) = match n.fpos {
                0 => (own_t + ax.goal_inward[t] * 1.2, (bl * 0.3).clamp(-3.0, 3.0)),
                1 => (bt - dir * 8.0, (bl * 0.5 + n.fside * 5.0).clamp(-10.0, 10.0)),
                _ => ((bt + dir * 7.0).clamp(ax.lo + 4.0, ax.hi - 4.0), n.fside * 6.0),
            };
            n.wp_x = ax.cx + ax.ux * ft - ax.uy * fl;
            n.wp_y = ax.cy + ax.uy * ft + ax.ux * fl;
            n.has_w = true;
        }
        let _ = dt;
    }
}
