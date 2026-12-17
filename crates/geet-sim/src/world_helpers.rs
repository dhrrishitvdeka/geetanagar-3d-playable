use geet_data::{class_id, GeoData};
use geet_world::ColliderGrid;
use glam::Vec2;

/// Ground elevation at map `(x, y)` (includes Mandir platform/stairs from `GeoData::h_at`).
#[inline]
pub fn ground_at(geo: &GeoData, x: f32, y: f32) -> f32 {
    geo.h_at(x, y)
}

/// True if map `(x, y)` is a walkable terrain class and clear of static wall colliders.
#[inline]
pub fn walkable(geo: &GeoData, colliders: &ColliderGrid, x: f32, y: f32) -> bool {
    let c = geo.cls_at(x, y);
    if c == class_id::BUILDING || c == class_id::SHOP || c == class_id::OUTSIDE {
        return false;
    }
    !colliders.blocked_by_seg(Vec2::new(x, y), crate::player::PLAYER_RADIUS)
}

/// Spiral search for the nearest walkable `(x, y)` around a point.
pub fn find_open(geo: &GeoData, colliders: &ColliderGrid, x: f32, y: f32) -> [f32; 2] {
    if walkable(geo, colliders, x, y) {
        return [x, y];
    }
    let mut r = 1.0_f32;
    while r <= 30.0 {
        let mut a = 0.0_f32;
        while a < std::f32::consts::TAU {
            let px = x + a.cos() * r;
            let py = y + a.sin() * r;
            if walkable(geo, colliders, px, py) {
                return [px, py];
            }
            a += 0.45;
        }
        r += 1.2;
    }
    [x, y]
}

#[inline]
pub fn walking_height(geo: &GeoData, colliders: &ColliderGrid, x: f32, y: f32) -> f32 {
    colliders.walking_height(x, y, ground_at(geo, x, y))
}

/// Nearest point & index on `geo.main_road` to `(x, y)`.
pub fn nearest_on_main(geo: &GeoData, x: f32, y: f32) -> (f32, usize) {
    let mut best_d2 = f32::INFINITY;
    let mut best_i = 0;
    for (i, p) in geo.main_road.iter().enumerate() {
        let dx = p[0] - x;
        let dy = p[1] - y;
        let d2 = dx * dx + dy * dy;
        if d2 < best_d2 {
            best_d2 = d2;
            best_i = i;
        }
    }
    (best_d2.sqrt(), best_i)
}

/// Unit normal `(nx, ny)` of `geo.main_road` at vertex `i` pointing roughly north (+y).
pub fn main_normal(geo: &GeoData, i: usize) -> [f32; 2] {
    let n = geo.main_road.len();
    if n < 2 {
        return [0.0, 1.0];
    }
    let i0 = i.saturating_sub(1);
    let i1 = (i + 1).min(n - 1);
    let tx = geo.main_road[i1][0] - geo.main_road[i0][0];
    let ty = geo.main_road[i1][1] - geo.main_road[i0][1];
    let len = tx.hypot(ty).max(1e-5);
    let mut nx = -ty / len;
    let mut ny = tx / len;
    if ny < 0.0 {
        nx = -nx;
        ny = -ny;
    }
    [nx, ny]
}

/// Point beside Mother Teresa Rd at `x`, `side` (+1 north, -1 south), `extra` metres past asphalt edge.
pub fn beside_main(geo: &GeoData, x: f32, side: f32, extra: f32) -> ([f32; 2], f32) {
    let (ry, _) = geo.main_road_at(x);
    let (_, i) = nearest_on_main(geo, x, ry);
    let p = geo.main_road.get(i).copied().unwrap_or([x, ry, 14.0]);
    let n = main_normal(geo, i);
    let off = p[2] * 0.5 + extra;
    let px = p[0] + n[0] * side * off;
    let py = p[1] + n[1] * side * off;
    let i0 = i.saturating_sub(1);
    let i1 = (i + 1).min(geo.main_road.len().saturating_sub(1));
    let heading = if geo.main_road.len() >= 2 {
        (geo.main_road[i1][1] - geo.main_road[i0][1])
            .atan2(geo.main_road[i1][0] - geo.main_road[i0][0])
    } else {
        0.0
    };
    ([px, py], heading)
}

#[inline]
pub fn wrap_pi(mut a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    a = (a + PI) % TAU;
    if a < 0.0 {
        a += TAU;
    }
    a - PI
}

pub fn street_name_at(geo: &GeoData, x: f32, y: f32) -> String {
    let mut bd = 3600.0_f32;
    let mut best: Option<&str> = None;
    for r in &geo.roads {
        if let Some(ref name) = r.name {
            for p in &r.p {
                let d2 = (p[0] - x).powi(2) + (p[1] - y).powi(2);
                if d2 < bd {
                    bd = d2;
                    best = Some(name.as_str());
                }
            }
        }
    }
    if let Some(n) = best {
        return n.to_string();
    }
    let mut bd_lbl = 8100.0_f32;
    for l in &geo.labels {
        if l.k == "road" {
            let d2 = (l.x - x).powi(2) + (l.y - y).powi(2);
            if d2 < bd_lbl {
                bd_lbl = d2;
                best = Some(l.t.as_str());
            }
        }
    }
    if let Some(n) = best {
        return n.to_string();
    }
    if nearest_on_main(geo, x, y).0 < 45.0 {
        "Mother Teresa Rd".to_string()
    } else {
        "a lane off Mother Teresa Rd".to_string()
    }
}
