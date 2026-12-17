use crate::animals::{animal_blocking, Animal};
use crate::player::PlayerState;
use crate::world_helpers::{beside_main, find_open, ground_at, main_normal, nearest_on_main, walkable, wrap_pi};
use geet_data::{GeoData, Rng};
use geet_world::{ColliderGrid, QualityPreset};
use std::f32::consts::PI;

const WIN: f32 = 350.0;
use geet_world::roads::{asph_half, med_half};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VehicleKind {
    Hatchback,
    Sedan,
    Suv,
    TwoWheeler,
    Auto,
    Toto,
    CityBus,
    TataAce,
    CycleRickshaw,
}

impl VehicleKind {
    pub fn size(self) -> [f32; 2] {
        match self {
            Self::Hatchback => [3.8, 1.7],
            Self::Sedan => [4.3, 1.75],
            Self::Suv => [4.5, 1.85],
            Self::TwoWheeler => [1.8, 0.6],
            Self::Auto => [2.6, 1.3],
            Self::Toto => [2.8, 1.1],
            Self::CityBus => [9.0, 2.3],
            Self::TataAce => [3.2, 1.6],
            Self::CycleRickshaw => [2.0, 1.1],
        }
    }

    pub fn speed_range(self) -> [f32; 2] {
        match self {
            Self::Hatchback | Self::Sedan | Self::Suv => [10.0, 12.0],
            Self::TwoWheeler => [8.0, 10.0],
            Self::Auto => [6.5, 7.5],
            Self::Toto => [4.5, 5.5],
            Self::CityBus | Self::TataAce => [7.5, 8.5],
            Self::CycleRickshaw => [3.0, 4.0],
        }
    }

    pub fn accel(self) -> f32 {
        match self {
            Self::Hatchback | Self::Sedan => 2.6,
            Self::Suv => 2.4,
            Self::TwoWheeler => 3.1,
            Self::Auto => 1.6,
            Self::Toto => 1.2,
            Self::CityBus => 1.3,
            Self::TataAce => 1.5,
            Self::CycleRickshaw => 1.0,
        }
    }

    pub fn is_two_wheeler(self) -> bool {
        matches!(self, Self::TwoWheeler)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hatchback => "hatch",
            Self::Sedan => "sedan",
            Self::Suv => "suv",
            Self::TwoWheeler => "scooter",
            Self::Auto => "auto",
            Self::Toto => "toto",
            Self::CityBus => "bus",
            Self::TataAce => "truck",
            Self::CycleRickshaw => "cyclerick",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrafficRoute {
    pub is_main: bool,
    pub pts: Vec<[f32; 2]>,
    pub nrm: Vec<[f32; 2]>,
    pub s_cum: Vec<f32>,
    pub half_w: Vec<f32>,
    pub total_len: f32,
    pub mid: [f32; 2],
}

impl TrafficRoute {
    fn from_pts(pts: Vec<[f32; 2]>, half_w: Vec<f32>, is_main: bool) -> Self {
        let n = pts.len();
        let mut s_cum = vec![0.0_f32; n];
        for i in 1..n {
            s_cum[i] = s_cum[i - 1] + (pts[i][0] - pts[i - 1][0]).hypot(pts[i][1] - pts[i - 1][1]);
        }
        let mut nrm = Vec::with_capacity(n);
        for i in 0..n {
            let i0 = i.saturating_sub(1);
            let i1 = (i + 1).min(n.saturating_sub(1));
            let tx = pts[i1][0] - pts[i0][0];
            let ty = pts[i1][1] - pts[i0][1];
            let l = tx.hypot(ty).max(1e-5);
            nrm.push([-ty / l, tx / l]);
        }
        let mid = if n > 0 { pts[n / 2] } else { [0.0, 0.0] };
        let total_len = *s_cum.last().unwrap_or(&0.0);
        Self {
            is_main,
            pts,
            nrm,
            s_cum,
            half_w,
            total_len,
            mid,
        }
    }

    pub fn index_at(&self, s: f32) -> usize {
        if self.s_cum.len() < 2 {
            return 0;
        }
        let mut lo = 0usize;
        let mut hi = self.s_cum.len() - 2;
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            if self.s_cum[mid] <= s {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo
    }
}

#[derive(Debug, Clone)]
pub struct Vehicle {
    pub kind: VehicleKind,
    pub route_idx: usize, // 0 = main, 1.. = lanes
    pub dir: f32,         // 1.0 or -1.0
    pub s: f32,
    pub seg_i: usize,
    pub lat: f32,
    pub lane: u8, // 0 = fast, 1 = slow
    pub lat_off: f32,
    pub speed: f32,
    pub vmax: f32,
    pub acc: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: f32,
    pub cs: f32,
    pub sn: f32,
    pub tx: f32,
    pub ty: f32,
    pub hl: f32,
    pub hw: f32,
    pub color_idx: usize,
    pub phase: f32,
    pub wob: f32,
    pub hold: f32,
    pub honk_cd: f32,
    pub brake: f32,
    pub lane_cd: f32,
    pub per_t: f32,
    pub obs_gap: f32,
    pub turn_t: f32,
    pub dh: f32,
    pub dwell: f32,
    pub stop_cd: f32,
}

#[derive(Debug, Clone)]
pub struct ParkedScooter {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: f32,
    pub orig_x: f32,
    pub orig_y: f32,
    pub orig_heading: f32,
    pub owner: String, // "rent" or "khagen"
    pub riding: bool,
    pub color_hex: &'static str,
}

#[derive(Debug, Clone)]
pub struct BusStopPoint {
    pub x: f32,
    pub y: f32,
    pub name: String,
}

pub struct TrafficHit {
    pub dx: f32,
    pub dy: f32,
    pub speed: f32,
}

pub struct TrafficWorld {
    pub routes: Vec<TrafficRoute>, // routes[0] is main road
    pub fast_lat: Vec<f32>,
    pub slow_lat: Vec<f32>,
    pub bus_stops: Vec<BusStopPoint>,
    pub target_count: usize,
    pub sim_time: f32,
    spawn_t: f32,
    hit_cd: f32,
    bus_due: f32,
    proj_t: f32,
    player_s: f32,
    player_d: f32,
    near_lanes: Vec<usize>,
}

impl TrafficWorld {
    pub fn build(geo: &GeoData, quality: QualityPreset) -> Self {
        let target_count = match quality {
            QualityPreset::Low => 10,
            QualityPreset::Medium => 18,
            QualityPreset::High => 26,
        };

        let mut routes = Vec::new();
        let main_pts: Vec<[f32; 2]> = geo.main_road.iter().map(|p| [p[0], p[1]]).collect();
        let main_hw: Vec<f32> = geo.main_road.iter().map(|p| asph_half(geo, *p)).collect();
        let main_route = TrafficRoute::from_pts(main_pts, main_hw, true);

        let mut fast_lat = vec![0.0_f32; geo.main_road.len()];
        let mut slow_lat = vec![0.0_f32; geo.main_road.len()];
        for (i, p) in geo.main_road.iter().enumerate() {
            let inner = med_half(geo, p[0]);
            let width = asph_half(geo, *p) - inner;
            fast_lat[i] = inner + width * 0.25;
            slow_lat[i] = inner + width * 0.75;
        }
        routes.push(main_route);

        for rd in &geo.roads {
            if rd.w < 6.0 || rd.p.len() < 2 {
                continue;
            }
            let hw = vec![rd.w * 0.5; rd.p.len()];
            let r = TrafficRoute::from_pts(rd.p.clone(), hw, false);
            if r.total_len >= 40.0 {
                routes.push(r);
            }
        }

        let mut bus_stops = Vec::new();
        for bs in &geo.road_features.bus_stops {
            let (_, i) = nearest_on_main(geo, bs.x, bs.y);
            if let Some(p) = geo.main_road.get(i) {
                let n = main_normal(geo, i);
                let s = if bs.side == "N" { 1.0 } else { -1.0 };
                let off = slow_lat[i];
                bus_stops.push(BusStopPoint {
                    x: p[0] + n[0] * s * off,
                    y: p[1] + n[1] * s * off,
                    name: bs.name.clone(),
                });
            }
        }

        Self {
            routes,
            fast_lat,
            slow_lat,
            bus_stops,
            target_count,
            sim_time: 0.0,
            spawn_t: 0.0,
            hit_cd: 0.0,
            bus_due: 20.0,
            proj_t: 0.0,
            player_s: 0.0,
            player_d: 0.0,
            near_lanes: Vec::new(),
        }
    }

    pub fn build_parked_scooters(geo: &GeoData, colliders: &ColliderGrid) -> Vec<ParkedScooter> {
        let mut out = Vec::new();
        let mut add = |id: &str, x0: f32, y0: f32, h0: f32, color: &'static str, owner: &str| {
            let [x, y] = find_open(geo, colliders, x0, y0);
            let mut h = h0;
            if !walkable(geo, colliders, x + h.cos() * 1.2, y + h.sin() * 1.2)
                && walkable(geo, colliders, x - h.cos() * 1.2, y - h.sin() * 1.2)
            {
                h += PI;
            }
            let z = crate::world_helpers::walking_height(geo, colliders, x, y);
            out.push(ParkedScooter {
                id: id.to_string(),
                x,
                y,
                z,
                heading: h,
                orig_x: x,
                orig_y: y,
                orig_heading: h,
                owner: owner.to_string(),
                riding: false,
                color_hex: color,
            });
        };

        let ([ax, ay], ah) = beside_main(geo, -482.0, 1.0, 3.8);
        add("rent1", ax, ay, ah, "#d6402c", "rent");
        let ([bx, by], bh) = beside_main(geo, -479.2, 1.0, 3.8);
        add("rent2", bx, by, bh, "#2a6fbd", "rent");

        // Khagen Da's scooter by his kiosk at x = 24
        let ([kx, ky], kh) = beside_main(geo, 24.0, 1.0, 2.5);
        add(
            "khagen",
            kx - kh.cos() * 3.5,
            ky - kh.sin() * 3.5,
            kh,
            "#2f8f4e",
            "khagen",
        );

        out
    }

    pub fn lane_target(&self, route_idx: usize, seg_i: usize, dir: f32, lane: u8, lat_off: f32) -> f32 {
        if route_idx != 0 || self.fast_lat.is_empty() {
            return dir * lat_off;
        }
        let i = seg_i.min(self.fast_lat.len() - 1);
        let off = if lane == 0 {
            self.fast_lat[i]
        } else {
            self.slow_lat[i]
        };
        dir * off.max(1.0)
    }

    pub fn locate(&self, v: &mut Vehicle) {
        let r = &self.routes[v.route_idx];
        if r.pts.len() < 2 {
            return;
        }
        let mut i = v.seg_i.min(r.pts.len() - 2);
        while i > 0 && r.s_cum[i] > v.s {
            i -= 1;
        }
        while i < r.pts.len() - 2 && r.s_cum[i + 1] < v.s {
            i += 1;
        }
        v.seg_i = i;
        let len = (r.s_cum[i + 1] - r.s_cum[i]).max(1e-4);
        let f = ((v.s - r.s_cum[i]) / len).clamp(0.0, 1.0);
        let a = r.pts[i];
        let b = r.pts[i + 1];
        let n0 = r.nrm[i];
        let n1 = r.nrm[i + 1];
        let mut nx = n0[0] + (n1[0] - n0[0]) * f;
        let mut ny = n0[1] + (n1[1] - n0[1]) * f;
        let l = nx.hypot(ny).max(1e-5);
        nx /= l;
        ny /= l;
        v.x = a[0] + (b[0] - a[0]) * f + nx * v.lat;
        v.y = a[1] + (b[1] - a[1]) * f + ny * v.lat;
        v.tx = ny;
        v.ty = -nx;
    }

    fn space_free(&self, vehicles: &[Vehicle], route_idx: usize, dir: f32, s: f32, lat_t: f32) -> bool {
        for o in vehicles {
            if o.route_idx != route_idx || o.dir != dir {
                continue;
            }
            if (o.s - s).abs() < 22.0 && (o.lat - lat_t).abs() < 2.2 {
                return false;
            }
        }
        true
    }

    fn pick_kind(&mut self, is_lane: bool, rng: &mut Rng) -> VehicleKind {
        if is_lane {
            let r = rng.next_f32();
            if r < 0.72 {
                VehicleKind::TwoWheeler
            } else if r < 0.88 {
                VehicleKind::Toto
            } else {
                VehicleKind::CycleRickshaw
            }
        } else {
            if self.bus_due <= 0.0 {
                self.bus_due = rng.range(35.0, 60.0);
                return VehicleKind::CityBus;
            }
            let mut r = rng.next_f32();
            let weights = [
                (VehicleKind::Hatchback, 0.18),
                (VehicleKind::Sedan, 0.14),
                (VehicleKind::Suv, 0.13),
                (VehicleKind::TwoWheeler, 0.23),
                (VehicleKind::Toto, 0.14),
                (VehicleKind::Auto, 0.07),
                (VehicleKind::CityBus, 0.04),
                (VehicleKind::TataAce, 0.04),
                (VehicleKind::CycleRickshaw, 0.03),
            ];
            for &(k, w) in &weights {
                r -= w;
                if r <= 0.0 {
                    return k;
                }
            }
            VehicleKind::Hatchback
        }
    }

    pub fn try_spawn(
        &mut self,
        vehicles: &mut Vec<Vehicle>,
        player: &PlayerState,
        geo: &GeoData,
        fill: bool,
        rng: &mut Rng,
    ) -> bool {
        let main_len = self.routes[0].total_len;
        if main_len < 20.0 {
            return false;
        }
        let lane_n = vehicles.iter().filter(|v| v.route_idx != 0).count();
        let main_n = vehicles.len() - lane_n;
        let lane_target = if self.near_lanes.is_empty() {
            0
        } else {
            (self.target_count as f32 * 0.2).round() as usize
        };
        let main_target = if self.player_d > 320.0 {
            0
        } else {
            self.target_count.saturating_sub(lane_target)
        };

        if lane_n < lane_target && !self.near_lanes.is_empty() {
            let r_idx = self.near_lanes[rng.next_usize(self.near_lanes.len())];
            let r = &self.routes[r_idx];
            if r.total_len > 16.0 {
                let s = rng.range(8.0, r.total_len - 8.0);
                let j = r.index_at(s);
                if (r.pts[j][0] - player.x).hypot(r.pts[j][1] - player.y) > 110.0 {
                    let dir = if rng.next_f32() < 0.5 { 1.0 } else { -1.0 };
                    let kind = self.pick_kind(true, rng);
                    if self.spawn_on(vehicles, r_idx, dir, s, kind, geo, rng) {
                        return true;
                    }
                }
            }
        }

        if main_n < main_target {
            let dir = if rng.next_f32() < 0.5 { 1.0 } else { -1.0 };
            let s = if fill {
                let mut cand = self.player_s + rng.range(-WIN + 10.0, WIN - 10.0);
                if (cand - self.player_s).abs() < 140.0 {
                    let sign = if cand < self.player_s { -1.0 } else { 1.0 };
                    cand = self.player_s + sign * rng.range(140.0, WIN - 10.0);
                }
                cand
            } else {
                self.player_s - dir * rng.range(325.0, 345.0)
            };
            if s > 6.0 && s < main_len - 6.0 {
                let kind = self.pick_kind(false, rng);
                return self.spawn_on(vehicles, 0, dir, s, kind, geo, rng);
            }
        }
        false
    }

    pub fn spawn_on(
        &mut self,
        vehicles: &mut Vec<Vehicle>,
        route_idx: usize,
        dir: f32,
        s: f32,
        kind: VehicleKind,
        geo: &GeoData,
        rng: &mut Rng,
    ) -> bool {
        let r_len = self.routes[route_idx].total_len;
        if r_len < 4.0 {
            return false;
        }
        let s = s.clamp(1.0, r_len - 1.0);
        let seg_i = self.routes[route_idx].index_at(s);
        let is_main = self.routes[route_idx].is_main;
        let lane = if is_main {
            match kind {
                VehicleKind::Hatchback | VehicleKind::Sedan | VehicleKind::Suv => {
                    if rng.next_f32() < 0.65 { 0 } else { 1 }
                }
                VehicleKind::TwoWheeler => {
                    if rng.next_f32() < 0.15 { 0 } else { 1 }
                }
                _ => 1,
            }
        } else {
            0
        };
        let lat_off = self.routes[route_idx].half_w[seg_i] * 0.5;
        let lat = self.lane_target(route_idx, seg_i, dir, lane, lat_off);
        if !self.space_free(vehicles, route_idx, dir, s, lat) {
            return false;
        }
        let vr = kind.speed_range();
        let vmax = if is_main {
            rng.range(vr[0], vr[1])
        } else if kind.is_two_wheeler() {
            rng.range(6.0, 8.0)
        } else {
            rng.range(4.0, 5.5)
        };
        let sz = kind.size();
        let mut v = Vehicle {
            kind,
            route_idx,
            dir,
            s,
            seg_i,
            lat,
            lane,
            lat_off,
            speed: vmax * 0.8,
            vmax,
            acc: kind.accel(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            heading: 0.0,
            cs: 1.0,
            sn: 0.0,
            tx: 1.0,
            ty: 0.0,
            hl: sz[0] * 0.5,
            hw: sz[1] * 0.5,
            color_idx: rng.next_usize(16),
            phase: rng.range(0.0, std::f32::consts::TAU),
            wob: if kind.is_two_wheeler() { 0.15 } else { 0.0 },
            hold: 0.0,
            honk_cd: rng.range(0.0, 2.0),
            brake: 0.0,
            lane_cd: rng.range(2.0, 6.0),
            per_t: rng.range(0.0, 0.15),
            obs_gap: 1e9,
            turn_t: 0.0,
            dh: 0.0,
            dwell: 0.0,
            stop_cd: 0.0,
        };
        self.locate(&mut v);
        v.heading = (v.ty * dir).atan2(v.tx * dir);
        v.cs = v.heading.cos();
        v.sn = v.heading.sin();
        v.z = ground_at(geo, v.x, v.y) + 0.06;
        vehicles.push(v);
        true
    }

    pub fn step(
        &mut self,
        dt: f32,
        vehicles: &mut Vec<Vehicle>,
        player: &PlayerState,
        animals: &[Animal],
        npc_positions: &[[f32; 2]],
        geo: &GeoData,
        rng: &mut Rng,
        pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
    ) -> (Option<TrafficHit>, Option<[f32; 2]>) {
        let dt = dt.min(0.05);
        if dt <= 0.0 || self.routes.is_empty() {
            return (None, None);
        }
        self.sim_time += dt;
        self.hit_cd -= dt;
        self.bus_due -= dt;

        self.proj_t -= dt;
        if self.proj_t <= 0.0 {
            self.proj_t = 0.25;
            let (d, bi) = nearest_on_main(geo, player.x, player.y);
            self.player_d = d;
            self.player_s = self.routes[0].s_cum.get(bi).copied().unwrap_or(0.0);
            self.near_lanes.clear();
            for (idx, r) in self.routes.iter().enumerate().skip(1) {
                if (r.mid[0] - player.x).hypot(r.mid[1] - player.y) < 300.0 + r.total_len * 0.5 {
                    self.near_lanes.push(idx);
                }
            }
        }

        let want = if self.player_d > 320.0 {
            (self.target_count as f32 * 0.2).round() as usize
        } else {
            self.target_count
        };
        self.spawn_t -= dt;
        if self.spawn_t <= 0.0 {
            let fill = (vehicles.len() as f32) < (want as f32 * 0.6);
            for _ in 0..if fill { 3 } else { 1 } {
                self.try_spawn(vehicles, player, geo, fill, rng);
            }
            self.spawn_t = if fill { 0.05 } else { 0.35 };
        }

        let mut bus_stopped_at = None;
        // Snapshot positions/speeds for lead-vehicle checks without borrow conflicts
        let snap: Vec<(usize, f32, f32, f32, f32, f32, f32, f32, f32)> = vehicles
            .iter()
            .map(|v| (v.route_idx, v.dir, v.s, v.lat, v.hl, v.hw, v.speed, v.vmax, v.z))
            .collect();

        for idx in 0..vehicles.len() {
            let mut v = vehicles[idx].clone();
            if self.step_single_vehicle(
                idx,
                &mut v,
                &snap,
                dt,
                player,
                animals,
                npc_positions,
                geo,
                pending_sfx,
            ) {
                bus_stopped_at = Some([v.x, v.y]);
            }
            vehicles[idx] = v;
        }

        let main_len = self.routes[0].total_len;
        let mut k = vehicles.len();
        while k > 0 {
            k -= 1;
            let v = &vehicles[k];
            let far = if v.route_idx == 0 {
                (v.s - self.player_s).abs() > WIN + 15.0 || v.s <= 0.5 || v.s >= main_len - 0.5
            } else {
                (v.x - player.x).hypot(v.y - player.y) > WIN + 40.0
            };
            if far {
                vehicles.swap_remove(k);
            }
        }

        let mut player_hit = None;
        if self.hit_cd <= 0.0 && !player.seated && !player.flying {
            for v in vehicles.iter_mut() {
                if v.speed <= 2.0 {
                    continue;
                }
                if let Some(hit) = check_player_hit(v, player) {
                    self.hit_cd = 1.5;
                    v.brake = 1.2;
                    player_hit = Some(hit);
                    break;
                }
            }
        }

        (player_hit, bus_stopped_at)
    }

    #[allow(clippy::too_many_arguments)]
    fn step_single_vehicle(
        &self,
        self_idx: usize,
        v: &mut Vehicle,
        snap: &[(usize, f32, f32, f32, f32, f32, f32, f32, f32)],
        dt: f32,
        player: &PlayerState,
        animals: &[Animal],
        npc_positions: &[[f32; 2]],
        geo: &GeoData,
        pending_sfx: &mut Vec<(String, Option<[f32; 2]>, f32)>,
    ) -> bool {
        let is_main = v.route_idx == 0;
        let r_len = self.routes[v.route_idx].total_len;
        let dir = v.dir;

        v.honk_cd -= dt;
        v.lane_cd -= dt;
        v.brake -= dt;
        v.per_t -= dt;
        if v.turn_t > 0.0 {
            v.turn_t -= dt;
        }

        let mut tgt = v.vmax;
        if is_main {
            let ax = (v.x + 499.7).abs(); // Hatigarh ~ -499.7
            if ax < 35.0 {
                let factor = if ax < 15.0 {
                    0.4
                } else {
                    0.4 + 0.6 * (ax - 15.0) / 20.0
                };
                tgt *= factor;
            }
            for b in &geo.road_features.speed_breakers {
                let factor = (((v.x - b.x).abs() - 10.0) / 10.0).clamp(0.0, 1.0);
                tgt = tgt.min(3.5 + (v.vmax - 3.5) * factor);
            }
        }
        tgt = tgt.min((v.vmax * (1.0 - (v.dh.abs() / 1.1).min(1.0))).max(2.5));
        if v.turn_t > 0.0 {
            tgt = tgt.min(2.5);
        }

        let mut stopped_at_bus_stand = false;
        if v.kind == VehicleKind::CityBus && is_main {
            if v.dwell > 0.0 {
                v.dwell -= dt;
                tgt = 0.0;
            } else {
                v.stop_cd -= dt;
                if v.stop_cd <= 0.0 {
                    for st in &self.bus_stops {
                        let dx = st.x - v.x;
                        let dy = st.y - v.y;
                        let d = dx * v.cs + dy * v.sn;
                        let lat = (-dx * v.sn + dy * v.cs).abs();
                        if d < -1.0 || d > 30.0 || lat > 2.2 {
                            continue;
                        }
                        tgt = tgt.min((2.0 * 2.2 * (d - 0.5).max(0.0)).sqrt() + 0.3);
                        if d < 1.2 {
                            v.dwell = 7.0;
                            v.stop_cd = 45.0;
                            stopped_at_bus_stand = true;
                            pending_sfx.push(("airbrake".to_string(), Some([v.x, v.y]), 0.8));
                            break;
                        }
                    }
                }
            }
        }

        // Lead vehicle gap + overtake logic (fixing JS bus-stop gridlock bug!)
        let mut gap = 1e9_f32;
        let mut lead: Option<(f32, f32)> = None; // (speed, vmax)
        for (j, &(o_route, o_dir, o_s, o_lat, o_hl, o_hw, o_speed, o_vmax, _)) in snap.iter().enumerate() {
            if j == self_idx || o_route != v.route_idx || o_dir != dir {
                continue;
            }
            let d = (o_s - v.s) * dir;
            if d <= 0.0 || d > 70.0 {
                continue;
            }
            if (o_lat - v.lat).abs() > v.hw + o_hw + 0.35 {
                continue;
            }
            let g = d - v.hl - o_hl;
            if g < gap {
                gap = g;
                lead = Some((o_speed, o_vmax));
            }
        }

        if let Some((lead_speed, lead_vmax)) = lead {
            tgt = tgt.min(((gap - 2.0) / 1.2).max(0.0));
            // Fix bus-stop gridlock: overtake if lead is slower OR stopped/crawling (< 40% of its vmax)
            if is_main
                && v.lane_cd <= 0.0
                && gap < 20.0
                && (lead_vmax < v.vmax - 1.2 || lead_speed < lead_vmax * 0.4)
            {
                v.lane_cd = 8.0;
                let was = v.lane;
                let cand_lane = 1 - was;
                let nt = self.lane_target(v.route_idx, v.seg_i, dir, cand_lane, v.lat_off);
                let mut free = true;
                for (j, &(o_route, o_dir, o_s, o_lat, o_hl, o_hw, _, _, _)) in snap.iter().enumerate() {
                    if j == self_idx || o_route != v.route_idx || o_dir != dir {
                        continue;
                    }
                    let d = (o_s - v.s) * dir;
                    if (o_lat - nt).abs() < v.hw + o_hw + 0.6
                        && d > -(10.0 + v.hl + o_hl)
                        && d < 18.0 + v.hl + o_hl
                    {
                        free = false;
                        break;
                    }
                }
                if free {
                    v.lane = cand_lane;
                }
            }
        }

        // Player, NPCs, and cows in lane ahead
        let mut og = 1e9_f32;
        if !player.flying && (player.z - v.z).abs() < 1.8 {
            let dxp = player.x - v.x;
            let dyp = player.y - v.y;
            let ahead = dxp * v.cs + dyp * v.sn;
            let lim = (v.hw + 0.6).max(1.3);
            if ahead > 0.0 && ahead < v.hl + 14.0 && (-dxp * v.sn + dyp * v.cs).abs() < lim {
                og = ahead - v.hl - 0.4;
            }
        }
        if v.per_t <= 0.0 {
            v.per_t = 0.15;
            v.obs_gap = 1e9;
            let mut d = v.hl + 2.5;
            while d < v.hl + 13.0 {
                let px = v.x + v.cs * d;
                let py = v.y + v.sn * d;
                let npc_hit = npc_positions
                    .iter()
                    .any(|p| (p[0] - px).powi(2) + (p[1] - py).powi(2) < 1.3 * 1.3);
                if npc_hit || animal_blocking(animals, px, py, 0.4).is_some() {
                    v.obs_gap = d - v.hl - 1.0;
                    break;
                }
                d += 3.0;
            }
        }
        og = og.min(v.obs_gap);
        let blocked = og < 1e8;
        if blocked {
            tgt = tgt.min((2.0 * 4.5 * (og - 1.2).max(0.0)).sqrt());
        }
        if v.brake > 0.0 {
            tgt = 0.0;
        }
        if blocked && v.speed < 0.6 {
            v.hold += dt;
            if v.hold > 1.2 && v.honk_cd <= 0.0 {
                v.honk_cd = 4.0;
                if (v.x - player.x).hypot(v.y - player.y) < 100.0 {
                    pending_sfx.push(("horn".to_string(), Some([v.x, v.y]), 0.8));
                }
            }
        } else {
            v.hold = (v.hold - dt * 2.0).max(0.0);
        }

        let dv = tgt - v.speed;
        let decel = if v.brake > 0.0 { 12.0 } else { 7.5 };
        v.speed += if dv > 0.0 {
            dv.min(v.acc * dt)
        } else {
            dv.max(-decel * dt)
        };

        v.s += dir * v.speed * dt;
        if !is_main && (v.s < 0.0 || v.s > r_len) {
            v.s = v.s.clamp(0.0, r_len);
            v.dir = -dir;
            v.turn_t = 1.8;
            v.speed = v.speed.min(2.5);
        }

        let lat_old = v.lat;
        let lat_t = self.lane_target(v.route_idx, v.seg_i, v.dir, v.lane, v.lat_off)
            + if v.wob > 0.0 {
                (self.sim_time * 1.7 + v.phase).sin() * v.wob
            } else {
                0.0
            };
        let stp = 1.6 * dt;
        v.lat += (lat_t - v.lat).clamp(-stp, stp);
        self.locate(v);

        let vl = (v.lat - lat_old) / dt.max(1e-4);
        let want_h = (v.ty * v.dir).atan2(v.tx * v.dir) + v.dir * vl.atan2(v.speed.max(2.0));
        v.dh = wrap_pi(want_h - v.heading);
        v.heading += v.dh.clamp(-3.2 * dt, 3.2 * dt);
        v.cs = v.heading.cos();
        v.sn = v.heading.sin();
        v.z = ground_at(geo, v.x, v.y) + 0.06;

        stopped_at_bus_stand
    }
}

fn check_player_hit(v: &Vehicle, player: &PlayerState) -> Option<TrafficHit> {
    // Vertical z check: never hit a player on an elevated bridge/terrace or mid-high-jump
    if (player.z - v.z).abs() >= 1.8 {
        return None;
    }
    let dx = player.x - v.x;
    let dy = player.y - v.y;
    let r = v.hl + v.hw + 0.5;
    if dx * dx + dy * dy > r * r {
        return None;
    }
    let u = dx * v.cs + dy * v.sn;
    let w = -dx * v.sn + dy * v.cs;
    let cu = u.clamp(-v.hl, v.hl);
    let cw = w.clamp(-v.hw, v.hw);
    let ex = u - cu;
    let ew = w - cw;
    if ex * ex + ew * ew > 0.35 * 0.35 {
        return None;
    }
    let mut px = ex * v.cs - ew * v.sn;
    let mut py = ex * v.sn + ew * v.cs;
    let l = px.hypot(py);
    if l < 0.001 {
        let sign = if w >= 0.0 { 1.0 } else { -1.0 };
        px = -v.sn * sign;
        py = v.cs * sign;
    } else {
        px /= l;
        py /= l;
    }
    px += v.cs * 0.5;
    py += v.sn * 0.5;
    let k = px.hypot(py).max(1e-4);
    Some(TrafficHit {
        dx: px / k,
        dy: py / k,
        speed: v.speed,
    })
}
