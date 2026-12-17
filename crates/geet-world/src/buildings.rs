use crate::landmarks::in_view_wedge;
use crate::mesh::{ensure_ccw, hex_rgb, shade_color, triangulate_polygon, SectorAccumulator};
use crate::{DeckSpec, MaterialKind, QualityPreset};
use geet_data::{class_id, hash2, map_to_world, point_in_poly, Building, GeoData};
use glam::{Vec2, Vec3};
use rayon::prelude::*;

const FLOOR_H: f32 = 3.1;
const BAY_W: f32 = 2.6;

/// Rich Guwahati residential & apartment plaster palette:
/// warm terracotta, ochre/mustard, pastel mint, Guwahati sky blue, dusty rose/salmon,
/// off-white limewash, warm sand, pale lavender-grey, and weathered concrete.
const GUWAHATI_WALLS: &[&str] = &[
    // Warm terracotta / burnt sienna plaster
    "#d4896a", "#c97b5d", "#dc9a7c",
    // Ochre / mustard yellow
    "#dfba65", "#d8ab54", "#e5c879",
    // Pastel mint / sage green
    "#a8ccb7", "#9cc1ac", "#bcd5c2",
    // Guwahati sky blue / powder blue
    "#96bcd6", "#88b1ce", "#aecce0",
    // Dusty rose / salmon
    "#d8a29c", "#ce948e", "#e0b5ae",
    // Off-white limewash
    "#efeae0", "#e9e5dc", "#f2eee6",
    // Warm sand / cream
    "#dfd0b4", "#d6c4a4",
    // Pale lavender-grey
    "#c5c0cf", "#b9b4c5",
    // Weathered concrete / monsoon grey
    "#b8b6b0", "#aba9a3",
];

/// Contrasting accent / trim colors paired with Guwahati plaster bodies.
const CONTRAST_TRIMS: &[&str] = &[
    "#f2eee6", "#e6dfd1", "#5c4c42", "#475866", "#7a4d3c", "#d8cfc0", "#3e464e",
];

/// Classic Assam-type / Ekra limewash plaster infill colors.
const ASSAM_WALLS: &[&str] = &[
    "#f1ede3", "#e8e3d6", "#dce8de", "#e1e9ef", "#efe5cb", "#ebe1d8",
];

/// Dark teak timber framing tones for Assam-type houses.
const TEAK_TIMBERS: &[&str] = &["#3f2b1e", "#4b3424", "#362419", "#523a29"];

/// Upper-floor painted plaster tones for Guwahati Bazaar mixed-use buildings.
const BAZAAR_UPPER_WALLS: &[&str] = &[
    "#dfba65", "#96bcd6", "#d4896a", "#a8ccb7", "#d8a29c", "#e8dfc8", "#c5c0cf", "#dfd0b4",
];

/// Corrugated GI tin roof colors (terracotta red, forest green, cobalt blue, weathered silver/rust).
const TIN_ROOFS: &[&str] = &[
    "#9e4232", "#8c3a2b", // Terracotta red
    "#2e5c42", "#3b6b4e", // Forest green
    "#2c588c", "#38699e", // Cobalt blue
    "#898e91", "#767a7d", // Weathered galvanized silver
    "#9a6548", "#7d5642", // Weathered rust-tin
];

/// Flat RCC slab roof tones (weathered concrete, damp limewash, terracotta waterproofing).
const SLAB_ROOFS: &[&str] = &[
    "#c4bfb4", "#b7b1a6", "#cdc8bd", "#aba599", "#beb9af", "#999388", "#a29c91", "#b88a76",
];

/// Vibrant multi-colored Guwahati bazaar shop signboard fascias.
const SIGNBOARD_COLORS: &[&str] = &[
    "#b82424", // Deep red
    "#16549c", // SBI blue
    "#1b7a44", // Pharmacy green
    "#d49b1a", // Mustard yellow
    "#69308a", // Royal purple
    "#d65e1c", // Vibrant orange
    "#177885", // Deep teal
    "#8f2440", // Crimson maroon
];

/// Corrugated metal rolling shutter tones (steel grey, blue, green, teal, maroon).
const SHUTTER_COLORS: &[&str] = &[
    "#6d767c", "#3f5e7a", "#3f6653", "#868e92", "#365c61", "#6e3d3d",
];

/// Slanted shop awning colors (cloth & corrugated tin).
const AWNING_COLORS: &[&str] = &[
    "#2e5b88", "#2f6246", "#994333", "#c26b2a", "#848a8e", "#286872", "#6e4678",
];

/// Zoo Road Commercial Plaza reflective curtain-wall glass tones (alpha 0.60 = glass parallax).
const PLAZA_GLASS: &[[f32; 4]] = &[
    [0.14, 0.34, 0.52, 0.60], // Reflective blue
    [0.12, 0.40, 0.45, 0.60], // Reflective teal
    [0.24, 0.28, 0.33, 0.60], // Smoke grey
    [0.16, 0.30, 0.48, 0.60], // Deep azure
];

/// Zoo Road Commercial Plaza crisp ACP cladding spandrel colors.
const PLAZA_ACP: &[&str] = &["#e6eaee", "#bfc7cf", "#2e343c", "#9c8870", "#243850"];

/// 7 distinct Guwahati building archetypes across all 4,356 buildings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildingArchetype {
    AssamTypeEkra,
    BazaarMixedUse,
    ZooRoadPlaza,
    RccApartment,
    UnfinishedRcc,
    ResidentialRcc,
    Landmark,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ArchetypeCounts {
    pub assam_type_ekra: usize,
    pub bazaar_mixed_use: usize,
    pub zoo_road_plaza: usize,
    pub rcc_apartment: usize,
    pub unfinished_rcc: usize,
    pub residential_rcc: usize,
    pub landmark: usize,
    pub compound_walls: usize,
}

impl ArchetypeCounts {
    pub fn record(&mut self, arch: BuildingArchetype, has_compound_wall: bool) {
        match arch {
            BuildingArchetype::AssamTypeEkra => self.assam_type_ekra += 1,
            BuildingArchetype::BazaarMixedUse => self.bazaar_mixed_use += 1,
            BuildingArchetype::ZooRoadPlaza => self.zoo_road_plaza += 1,
            BuildingArchetype::RccApartment => self.rcc_apartment += 1,
            BuildingArchetype::UnfinishedRcc => self.unfinished_rcc += 1,
            BuildingArchetype::ResidentialRcc => self.residential_rcc += 1,
            BuildingArchetype::Landmark => self.landmark += 1,
        }
        if has_compound_wall {
            self.compound_walls += 1;
        }
    }

    pub fn merge(&mut self, other: ArchetypeCounts) {
        self.assam_type_ekra += other.assam_type_ekra;
        self.bazaar_mixed_use += other.bazaar_mixed_use;
        self.zoo_road_plaza += other.zoo_road_plaza;
        self.rcc_apartment += other.rcc_apartment;
        self.unfinished_rcc += other.unfinished_rcc;
        self.residential_rcc += other.residential_rcc;
        self.landmark += other.landmark;
        self.compound_walls += other.compound_walls;
    }

    pub fn total(&self) -> usize {
        self.assam_type_ekra
            + self.bazaar_mixed_use
            + self.zoo_road_plaza
            + self.rcc_apartment
            + self.unfinished_rcc
            + self.residential_rcc
            + self.landmark
    }
}

#[inline]
fn cross2(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Robust 2D ray-casting point-in-polygon test in map space.
pub(crate) fn point_in_poly_strict(x: f32, y: f32, poly: &[[f32; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        if (a[1] > y) != (b[1] > y) {
            let x_int = (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0];
            if x < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

#[inline]
fn dist_point_to_seg_sq(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-10 {
        let px = p[0] - a[0];
        let py = p[1] - a[1];
        return px * px + py * py;
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len_sq).clamp(0.0, 1.0);
    let qx = a[0] + dx * t - p[0];
    let qy = a[1] + dy * t - p[1];
    qx * qx + qy * qy
}

fn min_dist_to_poly_edges(p: [f32; 2], poly: &[[f32; 2]]) -> f32 {
    let n = poly.len();
    let mut min_sq = f32::INFINITY;
    for i in 0..n {
        let d2 = dist_point_to_seg_sq(p, poly[i], poly[(i + 1) % n]);
        if d2 < min_sq {
            min_sq = d2;
        }
    }
    min_sq.sqrt()
}

#[inline]
fn on_segment_2d(p: [f32; 2], a: [f32; 2], b: [f32; 2], eps: f32) -> bool {
    p[0] >= a[0].min(b[0]) - eps
        && p[0] <= a[0].max(b[0]) + eps
        && p[1] >= a[1].min(b[1]) - eps
        && p[1] <= a[1].max(b[1]) + eps
}

/// Returns true if closed segments `ab` and `cd` intersect or touch.
fn segments_intersect_or_touch(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let eps = 1e-5;
    if a[0].max(b[0]) < c[0].min(d[0]) - eps
        || c[0].max(d[0]) < a[0].min(b[0]) - eps
        || a[1].max(b[1]) < c[1].min(d[1]) - eps
        || c[1].max(d[1]) < a[1].min(b[1]) - eps
    {
        return false;
    }
    let o1 = cross2(a, b, c);
    let o2 = cross2(a, b, d);
    let o3 = cross2(c, d, a);
    let o4 = cross2(c, d, b);

    if ((o1 > eps && o2 < -eps) || (o1 < -eps && o2 > eps))
        && ((o3 > eps && o4 < -eps) || (o3 < -eps && o4 > eps))
    {
        return true;
    }
    if o1.abs() <= eps && on_segment_2d(c, a, b, eps) {
        return true;
    }
    if o2.abs() <= eps && on_segment_2d(d, a, b, eps) {
        return true;
    }
    if o3.abs() <= eps && on_segment_2d(a, c, d, eps) {
        return true;
    }
    if o4.abs() <= eps && on_segment_2d(b, c, d, eps) {
        return true;
    }
    false
}

/// Minimum signed perpendicular distance from `p` to all CCW polygon edges.
/// Strictly positive iff `p` lies in the open star-shaped kernel of `poly`.
fn min_signed_edge_dist(p: [f32; 2], poly: &[[f32; 2]]) -> f32 {
    let n = poly.len();
    let mut min_d = f32::INFINITY;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        if len < 1e-4 {
            continue;
        }
        let d = cross2(a, b, p) / len;
        if d < min_d {
            min_d = d;
        }
    }
    min_d
}

/// Verifies that `poly` (CCW) is strictly star-shaped from `apex`:
/// 1. `apex` lies strictly inside `poly` with boundary clearance.
/// 2. Every edge `(e0, e1)` forms a strictly positive-area triangle with `apex`.
/// 3. No ray `apex -> vertex_k` crosses or touches any non-incident polygon edge.
pub(crate) fn is_star_apex(apex: [f32; 2], poly: &[[f32; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    if !point_in_poly_strict(apex[0], apex[1], poly) {
        return false;
    }
    if min_dist_to_poly_edges(apex, poly) < 1e-2 {
        return false;
    }
    for i in 0..n {
        let e0 = poly[i];
        let e1 = poly[(i + 1) % n];
        let len = (e1[0] - e0[0]).hypot(e1[1] - e0[1]);
        if len < 1e-4 {
            continue;
        }
        if cross2(e0, e1, apex) <= 1e-3 {
            return false;
        }
    }
    for k in 0..n {
        let vk = poly[k];
        for j in 0..n {
            let j1 = (j + 1) % n;
            if j == k || j1 == k {
                continue;
            }
            if segments_intersect_or_touch(apex, vk, poly[j], poly[j1]) {
                return false;
            }
        }
    }
    true
}

/// Computes `(star_apex, best_interior_point)` for a CCW footprint polygon.
pub(crate) fn find_interior_and_star_apex(
    poly: &[[f32; 2]],
    nominal_c: [f32; 2],
) -> (Option<[f32; 2]>, [f32; 2]) {
    if is_star_apex(nominal_c, poly) {
        return (Some(nominal_c), nominal_c);
    }

    let n = poly.len();
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut sum_x = 0.0f32;
    let mut sum_y = 0.0f32;
    for &p in poly {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
        sum_x += p[0];
        sum_y += p[1];
    }
    let avg = [sum_x / n as f32, sum_y / n as f32];

    struct SearchState {
        best_interior: [f32; 2],
        best_interior_dist: f32,
        best_star: Option<[f32; 2]>,
        best_star_dist: f32,
        best_kernel_pt: [f32; 2],
        best_kernel_val: f32,
    }
    impl SearchState {
        fn consider(&mut self, p: [f32; 2], poly: &[[f32; 2]]) {
            let kv = min_signed_edge_dist(p, poly);
            if kv > self.best_kernel_val {
                self.best_kernel_val = kv;
                self.best_kernel_pt = p;
            }
            if point_in_poly_strict(p[0], p[1], poly) {
                let d = min_dist_to_poly_edges(p, poly);
                if d > self.best_interior_dist {
                    self.best_interior_dist = d;
                    self.best_interior = p;
                }
                if d > self.best_star_dist && is_star_apex(p, poly) {
                    self.best_star_dist = d;
                    self.best_star = Some(p);
                }
            }
        }
    }

    let mut st = SearchState {
        best_interior: nominal_c,
        best_interior_dist: if point_in_poly_strict(nominal_c[0], nominal_c[1], poly) {
            min_dist_to_poly_edges(nominal_c, poly)
        } else {
            -1.0
        },
        best_star: None,
        best_star_dist: -1.0,
        best_kernel_pt: avg,
        best_kernel_val: f32::NEG_INFINITY,
    };

    st.consider(avg, poly);

    let tris = triangulate_polygon(poly);
    for [i0, i1, i2] in &tris {
        let c = [
            (poly[*i0][0] + poly[*i1][0] + poly[*i2][0]) / 3.0,
            (poly[*i0][1] + poly[*i1][1] + poly[*i2][1]) / 3.0,
        ];
        st.consider(c, poly);
    }

    let grid_n = 9usize;
    let wx = (max_x - min_x).max(1e-3);
    let wy = (max_y - min_y).max(1e-3);
    for gx in 0..grid_n {
        let fx = (gx as f32 + 0.5) / grid_n as f32;
        let x = min_x + fx * wx;
        for gy in 0..grid_n {
            let fy = (gy as f32 + 0.5) / grid_n as f32;
            let y = min_y + fy * wy;
            st.consider([x, y], poly);
        }
    }

    let mut step_x = wx / grid_n as f32;
    let mut step_y = wy / grid_n as f32;
    for _ in 0..2 {
        let center = st.best_interior;
        for dx in -2..=2 {
            for dy in -2..=2 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                st.consider(
                    [
                        center[0] + dx as f32 * step_x * 0.45,
                        center[1] + dy as f32 * step_y * 0.45,
                    ],
                    poly,
                );
            }
        }
        step_x *= 0.4;
        step_y *= 0.4;
    }

    if st.best_star.is_none() {
        let mut kstep_x = wx / grid_n as f32;
        let mut kstep_y = wy / grid_n as f32;
        for _ in 0..2 {
            let center = st.best_kernel_pt;
            for dx in -2..=2 {
                for dy in -2..=2 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    st.consider(
                        [
                            center[0] + dx as f32 * kstep_x * 0.45,
                            center[1] + dy as f32 * kstep_y * 0.45,
                        ],
                        poly,
                    );
                }
            }
            kstep_x *= 0.4;
            kstep_y *= 0.4;
        }
    }

    (st.best_star, st.best_interior)
}

/// Checks whether a wall-mounted projection (balcony, awning, veranda, canopy, or compound wall)
/// spanning `u0..u1` along edge `edge_idx` and protruding `depth` meters along `n_dir` stays
/// completely clear of the building's own concave walls/courtyard.
fn edge_projection_clear(
    origin: Vec2,
    u_dir: Vec2,
    n_dir: Vec2,
    u0: f32,
    u1: f32,
    depth: f32,
    edge_idx: usize,
    poly: &[[f32; 2]],
) -> bool {
    if u1 - u0 < 0.5 {
        return false;
    }
    let margin = 0.08;
    let d_far = depth + margin;
    let d_near = 0.05;

    let p_n0 = origin + u_dir * u0 + n_dir * d_near;
    let p_n1 = origin + u_dir * u1 + n_dir * d_near;
    let p_f0 = origin + u_dir * u0 + n_dir * d_far;
    let p_f1 = origin + u_dir * u1 + n_dir * d_far;
    let p_fm = origin + u_dir * (0.5 * (u0 + u1)) + n_dir * d_far;
    let p_mm = origin + u_dir * (0.5 * (u0 + u1)) + n_dir * (0.5 * d_far);

    for pt in [p_f0, p_f1, p_fm, p_mm] {
        if point_in_poly_strict(pt.x, pt.y, poly) {
            return false;
        }
    }

    let proj_segs = [
        ([p_n0.x, p_n0.y], [p_f0.x, p_f0.y]),
        ([p_f0.x, p_f0.y], [p_f1.x, p_f1.y]),
        ([p_f1.x, p_f1.y], [p_n1.x, p_n1.y]),
    ];

    let n = poly.len();
    for j in 0..n {
        if j == edge_idx {
            continue;
        }
        let ea = poly[j];
        let eb = poly[(j + 1) % n];
        for &(sa, sb) in &proj_segs {
            if segments_intersect_or_touch(sa, sb, ea, eb) {
                return false;
            }
        }
    }
    true
}

/// Verifies that an oriented rectangle `(cx, cy, wx, wy, angle)` sits completely inside `poly`
/// with at least `margin` meters clearance from every footprint edge.
fn box_fits_in_poly(
    cx: f32,
    cy: f32,
    wx: f32,
    wy: f32,
    angle: f32,
    poly: &[[f32; 2]],
    margin: f32,
) -> bool {
    let ca = angle.cos();
    let sa = angle.sin();
    let hw = wx * 0.5;
    let hd = wy * 0.5;

    let samples = [
        (0.0, 0.0),
        (-hw, -hd),
        (hw, -hd),
        (hw, hd),
        (-hw, hd),
        (0.0, -hd),
        (0.0, hd),
        (-hw, 0.0),
        (hw, 0.0),
    ];
    let mut corners = [[0.0f32; 2]; 4];
    for (idx, &(lu, lv)) in samples.iter().enumerate() {
        let px = cx + ca * lu - sa * lv;
        let py = cy + sa * lu + ca * lv;
        if !point_in_poly_strict(px, py, poly) {
            return false;
        }
        if min_dist_to_poly_edges([px, py], poly) < margin {
            return false;
        }
        if (1..=4).contains(&idx) {
            corners[idx - 1] = [px, py];
        }
    }
    // Also ensure none of the box's 4 edges intersect any polygon edge (handles concave notches)
    let n = poly.len();
    for bi in 0..4 {
        let ba = corners[bi];
        let bb = corners[(bi + 1) % 4];
        for j in 0..n {
            if segments_intersect_or_touch(ba, bb, poly[j], poly[(j + 1) % n]) {
                return false;
            }
        }
    }
    true
}

/// Computes the angle (radians) of the longest edge of `poly`.
fn longest_edge_angle(poly: &[[f32; 2]]) -> f32 {
    let n = poly.len();
    let mut best_len = 0.0f32;
    let mut best_angle = 0.0f32;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let l = dx.hypot(dy);
        if l > best_len {
            best_len = l;
            best_angle = dy.atan2(dx);
        }
    }
    best_angle
}

/// Computes a unit drainage slope direction perpendicular to the longest edge of `poly`.
fn drainage_slope_axis(poly: &[[f32; 2]]) -> Vec2 {
    let ang = longest_edge_angle(poly);
    Vec2::new(-ang.sin(), ang.cos())
}

/// Emits a clean solid sloped awning/lean-to roof along an edge `(origin, u_dir, n_dir)`,
/// sloping downward from `z_back` at `d0` to `z_front` at `d1` with vertical thickness `thick`.
#[allow(clippy::too_many_arguments)]
fn push_sloped_awning(
    acc: &mut SectorAccumulator,
    origin: Vec2,
    u_dir: Vec2,
    n_dir: Vec2,
    u0: f32,
    u1: f32,
    d0: f32,
    d1: f32,
    z_back: f32,
    z_front: f32,
    thick: f32,
    color: [f32; 4],
) {
    if (u1 - u0).abs() < 0.05 || (d1 - d0).abs() < 0.05 || thick < 0.01 {
        return;
    }
    let pt = |al: f32, dn: f32, h: f32| -> Vec3 {
        let m = origin + u_dir * al + n_dir * dn;
        map_to_world(m.x, m.y, h)
    };

    let t_b0 = pt(u0, d0, z_back);
    let t_b1 = pt(u1, d0, z_back);
    let t_f1 = pt(u1, d1, z_front);
    let t_f0 = pt(u0, d1, z_front);

    let b_b0 = pt(u0, d0, z_back - thick);
    let b_b1 = pt(u1, d0, z_back - thick);
    let b_f1 = pt(u1, d1, z_front - thick);
    let b_f0 = pt(u0, d1, z_front - thick);

    let nu = Vec3::new(u_dir.x, 0.0, -u_dir.y);
    let nn = Vec3::new(n_dir.x, 0.0, -n_dir.y);
    let mut top_n = (t_b1 - t_b0).cross(t_f0 - t_b0).normalize_or_zero();
    if top_n.y < 0.0 {
        top_n = -top_n;
    }
    if top_n.length_squared() < 1e-6 {
        top_n = Vec3::Y;
    }

    let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    // Top sloped face
    acc.push_quad(MaterialKind::Building, t_b0, t_b1, t_f1, t_f0, top_n, uvs, color);
    // Underside (slightly shaded)
    let under_col = shade_color(color, 0.78);
    acc.push_quad(MaterialKind::Building, b_b0, b_f0, b_f1, b_b1, -top_n, uvs, under_col);
    // Front fascia lip
    acc.push_quad(MaterialKind::Building, b_f0, b_f1, t_f1, t_f0, nn, uvs, shade_color(color, 0.90));
    // Left & right side edges
    acc.push_quad(MaterialKind::Building, b_b0, b_f0, t_f0, t_b0, -nu, uvs, under_col);
    acc.push_quad(MaterialKind::Building, b_f1, b_b1, t_b1, t_f1, nu, uvs, under_col);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LandmarkKind {
    Temple,
    Namghar,
    School,
    Bank,
}

fn find_landmark_kind(geo: &GeoData, b: &Building) -> Option<LandmarkKind> {
    for l in &geo.labels {
        if l.k != "lm" {
            continue;
        }
        let lower = l.t.to_ascii_lowercase();
        let kind = if lower.contains("mandir") || lower.contains("mondir") {
            LandmarkKind::Temple
        } else if lower.contains("namghar") {
            LandmarkKind::Namghar
        } else if lower.contains("school")
            || lower.contains("vidyalaya")
            || lower.contains("mahavidyalaya")
        {
            LandmarkKind::School
        } else if lower.contains("sbi") || lower.contains("bank") {
            LandmarkKind::Bank
        } else {
            continue;
        };
        if point_in_poly(l.x, l.y, &b.p) || (b.c[0] - l.x).hypot(b.c[1] - l.y) < 12.0 {
            return Some(kind);
        }
    }
    None
}

fn add_shikhara(
    acc: &mut SectorAccumulator,
    cx: f32,
    cy: f32,
    z_base: f32,
    height: f32,
    radius: f32,
) {
    let profile: Vec<(f32, f32)> = [
        (1.0, 0.0),
        (1.0, 0.12),
        (0.96, 0.28),
        (0.88, 0.46),
        (0.74, 0.64),
        (0.56, 0.80),
        (0.36, 0.92),
        (0.18, 0.98),
        (0.03, 1.0),
    ]
    .iter()
    .map(|&(r, h)| (r * radius, h * height))
    .collect();

    acc.push_lathe_map(
        MaterialKind::Building,
        cx,
        cy,
        z_base,
        &profile,
        10,
        hex_rgb("#f6f3ec"),
    );
    // Gold kalash & finial
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        z_base + height,
        z_base + height * 1.12,
        radius * 0.14,
        radius * 0.06,
        8,
        hex_rgb("#d4a438"),
    );
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        z_base + height * 1.12,
        z_base + height * 1.24,
        radius * 0.05,
        0.005,
        6,
        hex_rgb("#d4a438"),
    );
}

fn add_namghar_finial(acc: &mut SectorAccumulator, cx: f32, cy: f32, z_base: f32) {
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        z_base,
        z_base + 0.9,
        0.07,
        0.05,
        6,
        hex_rgb("#8a8c8e"),
    );
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        z_base + 0.9,
        z_base + 1.35,
        0.18,
        0.02,
        8,
        hex_rgb("#d4a438"),
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParapetStyle {
    SolidCoping,
    SteppedCrest,
    TwoToneBanded,
    UnfinishedLow,
}

#[allow(clippy::too_many_arguments)]
fn push_parapet_ring(
    acc: &mut SectorAccumulator,
    pts: &[[f32; 2]],
    is_reflex: &[bool],
    z1: f32,
    ph: f32,
    coping_h: f32,
    parapet_col: [f32; 4],
    trim_col: [f32; 4],
    style: ParapetStyle,
    primary_road_edge: Option<usize>,
) {
    let n = pts.len();
    for i in 0..n {
        let p = pts[i];
        let q = pts[(i + 1) % n];
        let dx = q[0] - p[0];
        let dy = q[1] - p[1];
        let len = dx.hypot(dy);
        if len < 0.2 {
            continue;
        }
        let u_dir = Vec2::new(dx / len, dy / len);
        let n_dir = Vec2::new(dy / len, -dx / len);
        let origin = Vec2::from_array(p);
        let reflex_start = is_reflex[i];
        let reflex_end = is_reflex[(i + 1) % n];
        let z_eps = if i % 2 == 0 { 0.0 } else { 0.002 };

        let a0 = if reflex_start { 0.16f32.min(len * 0.25) } else { 0.0 };
        let a1 = if reflex_end {
            (len - 0.16f32.min(len * 0.25)).max(a0)
        } else {
            len
        };
        if a1 - a0 < 0.15 {
            continue;
        }

        match style {
            ParapetStyle::UnfinishedLow => {
                // Low raw concrete/brick starter parapet
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    a0,
                    a1,
                    -0.18,
                    0.02,
                    z1,
                    z1 + ph + z_eps,
                    parapet_col,
                );
            }
            ParapetStyle::SteppedCrest
                if primary_road_edge == Some(i) && (a1 - a0) >= 4.2 =>
            {
                let span = a1 - a0;
                let mid0 = a0 + span * 0.24;
                let mid1 = a1 - span * 0.24;
                let crest_h = ph + 0.34;
                // Left wing
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    a0,
                    mid0,
                    -0.18,
                    0.02,
                    z1,
                    z1 + ph + z_eps,
                    parapet_col,
                );
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    a0,
                    mid0,
                    -0.21,
                    0.05,
                    z1 + ph + z_eps,
                    z1 + ph + coping_h + z_eps,
                    trim_col,
                );
                // Center raised stepped crest
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    mid0,
                    mid1,
                    -0.19,
                    0.03,
                    z1,
                    z1 + crest_h + z_eps,
                    parapet_col,
                );
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    mid0 - 0.04,
                    mid1 + 0.04,
                    -0.22,
                    0.06,
                    z1 + crest_h + z_eps,
                    z1 + crest_h + coping_h + z_eps,
                    trim_col,
                );
                // Right wing
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    mid1,
                    a1,
                    -0.18,
                    0.02,
                    z1,
                    z1 + ph + z_eps,
                    parapet_col,
                );
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    mid1,
                    a1,
                    -0.21,
                    0.05,
                    z1 + ph + z_eps,
                    z1 + ph + coping_h + z_eps,
                    trim_col,
                );
            }
            ParapetStyle::TwoToneBanded => {
                let split_h = ph * 0.68;
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    a0,
                    a1,
                    -0.18,
                    0.02,
                    z1,
                    z1 + split_h + z_eps,
                    parapet_col,
                );
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    a0,
                    a1,
                    -0.21,
                    0.05,
                    z1 + split_h + z_eps,
                    z1 + ph + coping_h + z_eps,
                    trim_col,
                );
            }
            _ => {
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    a0,
                    a1,
                    -0.18,
                    0.02,
                    z1,
                    z1 + ph + z_eps,
                    parapet_col,
                );
                acc.push_edge_box(
                    MaterialKind::Building,
                    origin,
                    u_dir,
                    n_dir,
                    a0,
                    a1,
                    -0.21,
                    0.05,
                    z1 + ph + z_eps,
                    z1 + ph + coping_h + z_eps,
                    trim_col,
                );
            }
        }
    }
}

/// Rooftop mumty (staircase headroom box) placed cleanly inside an RCC roof footprint.
#[allow(clippy::too_many_arguments)]
fn try_add_rooftop_mumty(
    acc: &mut SectorAccumulator,
    pts: &[[f32; 2]],
    anchor: [f32; 2],
    angle: f32,
    z1: f32,
    wall_col: [f32; 4],
    trim_col: [f32; 4],
    s: f32,
    s2: f32,
) -> Option<[f32; 2]> {
    let ca = angle.cos();
    let sa = angle.sin();
    let mw = 2.6;
    let md = 2.1;
    let mh = 2.35;

    // Try a slight offset from center first (realistic staircase corner), then center fallback
    let off_u = (s - 0.5) * 2.4;
    let off_v = (s2 - 0.5) * 2.0;
    let candidates = [
        [
            anchor[0] + ca * off_u - sa * off_v,
            anchor[1] + sa * off_u + ca * off_v,
        ],
        anchor,
    ];

    for cand in candidates {
        if !box_fits_in_poly(cand[0], cand[1], mw, md, angle, pts, 0.45) {
            continue;
        }
        // Main mumty box
        acc.push_oriented_box_map(
            MaterialKind::Building,
            cand[0],
            cand[1],
            z1 + 0.01,
            z1 + mh,
            mw,
            md,
            angle,
            shade_color(wall_col, 0.96),
        );
        // Overhanging concrete slab roof cap on mumty
        acc.push_oriented_box_map(
            MaterialKind::Building,
            cand[0],
            cand[1],
            z1 + mh,
            z1 + mh + 0.14,
            mw + 0.24,
            md + 0.24,
            angle,
            trim_col,
        );
        // Tiny door on one side + tiny ventilator window on adjacent side
        let u_dir = Vec2::new(ca, sa);
        let v_dir = Vec2::new(-sa, ca);
        let door_origin = Vec2::new(cand[0], cand[1]) + v_dir * (md * 0.5) - u_dir * 0.42;
        acc.push_edge_box(
            MaterialKind::Building,
            door_origin,
            u_dir,
            v_dir,
            0.0,
            0.84,
            0.01,
            0.06,
            z1 + 0.04,
            z1 + 1.92,
            hex_rgb("#48382c"),
        );
        let vent_origin = Vec2::new(cand[0], cand[1]) + u_dir * (mw * 0.5) - v_dir * 0.35;
        acc.push_edge_box(
            MaterialKind::Building,
            vent_origin,
            v_dir,
            u_dir,
            0.0,
            0.70,
            0.01,
            0.05,
            z1 + 1.35,
            z1 + 1.85,
            [0.20, 0.28, 0.34, 0.60],
        );
        return Some(cand);
    }
    None
}

/// Rooftop mechanical penthouse box for Zoo Road Commercial Plazas.
fn try_add_mechanical_penthouse(
    acc: &mut SectorAccumulator,
    pts: &[[f32; 2]],
    anchor: [f32; 2],
    angle: f32,
    z1: f32,
    acp_col: [f32; 4],
) {
    let sizes = [(4.6, 3.2), (3.4, 2.4)];
    for (pw, pd) in sizes {
        if !box_fits_in_poly(anchor[0], anchor[1], pw, pd, angle, pts, 0.65) {
            continue;
        }
        let ph = 2.65;
        let body_col = shade_color(acp_col, 0.86);
        let louver_col = hex_rgb("#262c34");
        acc.push_oriented_box_map(
            MaterialKind::Building,
            anchor[0],
            anchor[1],
            z1 + 0.01,
            z1 + ph,
            pw,
            pd,
            angle,
            body_col,
        );
        // Dark metallic HVAC louver band wrapping upper mechanical penthouse
        acc.push_oriented_box_map(
            MaterialKind::Building,
            anchor[0],
            anchor[1],
            z1 + 1.45,
            z1 + 2.25,
            pw + 0.06,
            pd + 0.06,
            angle,
            louver_col,
        );
        // Coping cap
        acc.push_oriented_box_map(
            MaterialKind::Building,
            anchor[0],
            anchor[1],
            z1 + ph,
            z1 + ph + 0.16,
            pw + 0.20,
            pd + 0.20,
            angle,
            acp_col,
        );
        return;
    }
}

/// Occasional rooftop terrace corrugated GI tin shed on a corner/side of an RCC apartment slab.
#[allow(clippy::too_many_arguments)]
fn try_add_terrace_tin_shed(
    acc: &mut SectorAccumulator,
    pts: &[[f32; 2]],
    anchor: [f32; 2],
    avoid_pt: Option<[f32; 2]>,
    angle: f32,
    z1: f32,
    s: f32,
    s2: f32,
) {
    let ca = angle.cos();
    let sa = angle.sin();
    let sw = 3.2;
    let sd = 2.4;
    let offsets = [
        (2.8, 2.2),
        (-2.8, 2.2),
        (2.8, -2.2),
        (-2.8, -2.2),
        (2.2, 0.0),
        (-2.2, 0.0),
    ];
    let start_idx = ((s * 17.0 + s2 * 13.0) as usize) % offsets.len();

    for k in 0..offsets.len() {
        let (ou, ov) = offsets[(start_idx + k) % offsets.len()];
        let cx = anchor[0] + ca * ou - sa * ov;
        let cy = anchor[1] + sa * ou + ca * ov;
        if let Some(av) = avoid_pt {
            if (cx - av[0]).hypot(cy - av[1]) < 3.1 {
                continue;
            }
        }
        if !box_fits_in_poly(cx, cy, sw, sd, angle, pts, 0.45) {
            continue;
        }
        let u_dir = Vec2::new(ca, sa);
        let v_dir = Vec2::new(-sa, ca);
        let post_col = hex_rgb("#3e444a");
        let mut shed_tin = hex_rgb(TIN_ROOFS[((s2 * 37.0) as usize) % TIN_ROOFS.len()]);
        // Corrugated GI sheet shader tag
        shed_tin[3] = 0.80;

        // 4 slim steel support posts
        let hw = sw * 0.44;
        let hd = sd * 0.44;
        for &(pu, pv) in &[(-hw, -hd), (hw, -hd), (hw, hd), (-hw, hd)] {
            let px = cx + ca * pu - sa * pv;
            let py = cy + sa * pu + ca * pv;
            let top_h = if pv < 0.0 { z1 + 2.38 } else { z1 + 2.08 };
            acc.push_box_map(
                MaterialKind::Building,
                px,
                py,
                z1 + 0.01,
                top_h,
                0.10,
                0.10,
                post_col,
            );
        }
        // Sloped corrugated tin roof panel
        let back_origin = Vec2::new(cx, cy) - v_dir * (sd * 0.5) - u_dir * (sw * 0.5);
        push_sloped_awning(
            acc,
            back_origin,
            u_dir,
            v_dir,
            0.0,
            sw,
            0.0,
            sd,
            z1 + 2.42,
            z1 + 2.10,
            0.06,
            shed_tin,
        );
        return;
    }
}

/// Grouped blue/black Sintex water tanks sitting on a raised red-brick masonry stand.
#[allow(clippy::too_many_arguments)]
fn try_add_sintex_tanks_on_stand(
    acc: &mut SectorAccumulator,
    pts: &[[f32; 2]],
    anchor: [f32; 2],
    avoid_pt: Option<[f32; 2]>,
    angle: f32,
    z1: f32,
    count: usize,
    s: f32,
    s2: f32,
    s3: f32,
) {
    let ca = angle.cos();
    let sa = angle.sin();
    let count = count.clamp(1, 3);
    let stand_w = match count {
        1 => 1.35,
        2 => 2.45,
        _ => 3.50,
    };
    let stand_d = 1.35;

    let candidates = [
        [
            anchor[0] + (s - 0.5) * 2.2,
            anchor[1] + (s2 - 0.5) * 2.2,
        ],
        [
            anchor[0] - (s - 0.5) * 2.2,
            anchor[1] - (s2 - 0.5) * 2.2,
        ],
        anchor,
    ];

    for cand in candidates {
        if let Some(av) = avoid_pt {
            if (cand[0] - av[0]).hypot(cand[1] - av[1]) < 2.2 {
                continue;
            }
        }
        if !box_fits_in_poly(cand[0], cand[1], stand_w, stand_d, angle, pts, 0.35) {
            continue;
        }
        // Raised brick stand (red-orange brick triggers world.wgsl mortar bump!)
        let brick_stand_col = [0.62, 0.29, 0.19, 1.0];
        let slab_top_col = hex_rgb("#9c9a94");
        acc.push_oriented_box_map(
            MaterialKind::Building,
            cand[0],
            cand[1],
            z1 + 0.01,
            z1 + 0.50,
            stand_w,
            stand_d,
            angle,
            brick_stand_col,
        );
        acc.push_oriented_box_map(
            MaterialKind::Building,
            cand[0],
            cand[1],
            z1 + 0.50,
            z1 + 0.58,
            stand_w + 0.08,
            stand_d + 0.08,
            angle,
            slab_top_col,
        );

        let spacing = 1.08;
        let start_u = -0.5 * (count as f32 - 1.0) * spacing;
        for ti in 0..count {
            let lu = start_u + ti as f32 * spacing;
            let tx = cand[0] + ca * lu;
            let ty = cand[1] + sa * lu;
            let th = hash2(s3 * 13.0 + ti as f32 * 5.3, s * 7.1);
            let tank_col = if th < 0.52 {
                hex_rgb("#1662b4") // Classic Guwahati blue Sintex
            } else if th < 0.90 {
                hex_rgb("#1c2024") // Black Sintex
            } else {
                hex_rgb("#dedad0") // White/cream tank
            };
            acc.push_cylinder_map(
                MaterialKind::Building,
                tx,
                ty,
                z1 + 0.58,
                z1 + 1.72,
                0.48,
                0.48,
                8,
                tank_col,
            );
        }
        return;
    }
}

/// Generates a low 1.3m plastered/brick compound boundary wall along the road-facing yard setback
/// of a detached residential building, with a clean 3m entrance gate gap and two gate pillars.
#[allow(clippy::too_many_arguments)]
fn try_add_compound_wall(
    acc: &mut SectorAccumulator,
    segs: &mut Vec<(Vec2, Vec2)>,
    geo: &GeoData,
    pts: &[[f32; 2]],
    edge_idx: usize,
    wall_col: [f32; 4],
    trim_col: [f32; 4],
    is_brick_wall: bool,
) -> bool {
    let n = pts.len();
    let p = pts[edge_idx];
    let q = pts[(edge_idx + 1) % n];
    let dx = q[0] - p[0];
    let dy = q[1] - p[1];
    let len = dx.hypot(dy);
    if len < 4.5 {
        return false;
    }
    let u_dir = Vec2::new(dx / len, dy / len);
    let n_dir = Vec2::new(dy / len, -dx / len);
    let origin = Vec2::from_array(p);

    // Try 2.1m setback first, then 1.6m setback
    let mut chosen_setback = None;
    let mut wh_min = f32::INFINITY;
    let mut wh_max = f32::NEG_INFINITY;

    for setback in [2.1f32, 1.6f32] {
        if !edge_projection_clear(origin, u_dir, n_dir, 0.0, len, setback + 0.35, edge_idx, pts) {
            continue;
        }
        let mut ok = true;
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for step in 0..=5 {
            let t = step as f32 / 5.0;
            let wp = origin + u_dir * (t * len) + n_dir * setback;
            if geo.cls_at(wp.x, wp.y) != class_id::YARD {
                ok = false;
                break;
            }
            let h = geo.h_at(wp.x, wp.y);
            if !h.is_finite() {
                ok = false;
                break;
            }
            lo = lo.min(h);
            hi = hi.max(h);
        }
        if ok && (hi - lo) < 2.2 {
            chosen_setback = Some(setback);
            wh_min = lo;
            wh_max = hi;
            break;
        }
    }

    let Some(setback) = chosen_setback else {
        return false;
    };

    let w_bot = wh_min - 0.55;
    let w_top = wh_max + 1.30;
    let p_top = wh_max + 1.62;
    let d0 = setback - 0.11;
    let d1 = setback + 0.11;

    let body_col = if is_brick_wall {
        [0.64, 0.30, 0.20, 1.0]
    } else {
        shade_color(wall_col, 0.90)
    };
    let cap_col = if is_brick_wall {
        hex_rgb("#8f8d88")
    } else {
        trim_col
    };

    // Clean 3.0m entrance gate gap (or 2.6m on compact 4.5..5.2m lots)
    let gate_w: f32 = if len >= 5.2 { 3.0 } else { 2.6 };
    let pillar_w: f32 = 0.36;
    let gate_center = if len >= 6.4 {
        len * 0.5
    } else {
        // Place gate toward one end so the remaining wall segment is meaningful
        (gate_w * 0.5 + pillar_w + 0.35).min(len - gate_w * 0.5 - pillar_w)
    };
    let g0 = (gate_center - gate_w * 0.5).clamp(pillar_w, len - gate_w - pillar_w);
    let g1 = g0 + gate_w;

    // Left wall segment (if long enough)
    let left_end = g0 - pillar_w;
    if left_end >= 0.40 {
        acc.push_edge_box(
            MaterialKind::Building,
            origin,
            u_dir,
            n_dir,
            0.0,
            left_end,
            d0,
            d1,
            w_bot,
            w_top,
            body_col,
        );
        acc.push_edge_box(
            MaterialKind::Building,
            origin,
            u_dir,
            n_dir,
            0.0,
            left_end,
            d0 - 0.04,
            d1 + 0.04,
            w_top,
            w_top + 0.08,
            cap_col,
        );
        let sa = origin + n_dir * setback;
        let sb = origin + u_dir * left_end + n_dir * setback;
        segs.push((sa, sb));
    }

    // Left gate pillar + cap
    acc.push_edge_box(
        MaterialKind::Building,
        origin,
        u_dir,
        n_dir,
        (g0 - pillar_w).max(0.0),
        g0,
        d0 - 0.07,
        d1 + 0.07,
        w_bot,
        p_top,
        shade_color(body_col, 0.94),
    );
    acc.push_edge_box(
        MaterialKind::Building,
        origin,
        u_dir,
        n_dir,
        (g0 - pillar_w - 0.04).max(0.0),
        g0 + 0.04,
        d0 - 0.11,
        d1 + 0.11,
        p_top,
        p_top + 0.09,
        cap_col,
    );

    // Right gate pillar + cap
    acc.push_edge_box(
        MaterialKind::Building,
        origin,
        u_dir,
        n_dir,
        g1,
        (g1 + pillar_w).min(len),
        d0 - 0.07,
        d1 + 0.07,
        w_bot,
        p_top,
        shade_color(body_col, 0.94),
    );
    acc.push_edge_box(
        MaterialKind::Building,
        origin,
        u_dir,
        n_dir,
        g1 - 0.04,
        (g1 + pillar_w + 0.04).min(len),
        d0 - 0.11,
        d1 + 0.11,
        p_top,
        p_top + 0.09,
        cap_col,
    );

    // Right wall segment (if long enough)
    let right_start = g1 + pillar_w;
    if len - right_start >= 0.40 {
        acc.push_edge_box(
            MaterialKind::Building,
            origin,
            u_dir,
            n_dir,
            right_start,
            len,
            d0,
            d1,
            w_bot,
            w_top,
            body_col,
        );
        acc.push_edge_box(
            MaterialKind::Building,
            origin,
            u_dir,
            n_dir,
            right_start,
            len,
            d0 - 0.04,
            d1 + 0.04,
            w_top,
            w_top + 0.08,
            cap_col,
        );
        let sa = origin + u_dir * right_start + n_dir * setback;
        let sb = origin + u_dir * len + n_dir * setback;
        segs.push((sa, sb));
    }

    true
}

pub struct BuildingsBuildResult {
    pub geometry: SectorAccumulator,
    pub colliders: Vec<(Vec2, Vec2)>,
    pub building_count: usize,
    pub archetype_counts: ArchetypeCounts,
}

/// Optional per-building diagnostic record used by geometric regression tests.
#[cfg(test)]
pub(crate) struct SingleBuildingAudit {
    pub acc: SectorAccumulator,
    pub footprint: Vec<[f32; 2]>,
    pub min_terrain_y: f32,
    pub roof_tris: Vec<([Vec3; 3], Vec3)>,
    pub is_tin: bool,
    pub used_star_hip: bool,
    pub archetype: BuildingArchetype,
    pub has_compound_wall: bool,
}

struct EdgeFlags {
    len: f32,
    main_facing: bool,
    road_facing: bool,
}

/// Build geometry for a single building footprint.
#[allow(clippy::too_many_arguments)]
fn build_single_building_inner(
    geo: &GeoData,
    deck: DeckSpec,
    bi: usize,
    b: &Building,
    detailed_windows: bool,
    detailed_tanks: bool,
    mut roof_audit: Option<&mut Vec<([Vec3; 3], Vec3)>>,
) -> Option<(
    SectorAccumulator,
    Vec<(Vec2, Vec2)>,
    Vec<[f32; 2]>,
    f32,
    bool,
    bool,
    BuildingArchetype,
    bool,
)> {
    if b.p.len() < 3 {
        return None;
    }
    let pts = ensure_ccw(&b.p);
    if pts.len() < 3 {
        return None;
    }

    let ov = geo.building_overrides.get(&bi);
    let dna = geo.building_dna.get(&bi);
    let sf = geo.storefront_profiles.get(&bi);
    let lm = find_landmark_kind(geo, b);

    let (star_apex, interior_pt) = find_interior_and_star_apex(&pts, b.c);

    // Sample terrain height across all vertices, edge subdivisions, and interior point
    // so foundations on steep Narikalbari / Geetanagar hills never float or gap.
    let mut base = f32::INFINITY;
    let mut top = f32::NEG_INFINITY;
    let mut sample_h = |x: f32, y: f32| {
        let h = geo.h_at(x, y);
        if h.is_finite() {
            base = base.min(h);
            top = top.max(h);
        }
    };
    let n = pts.len();
    for i in 0..n {
        let p = pts[i];
        let q = pts[(i + 1) % n];
        sample_h(p[0], p[1]);
        let edge_len = (q[0] - p[0]).hypot(q[1] - p[1]);
        let steps = ((edge_len / 3.0).ceil() as usize).max(2);
        for s_idx in 1..steps {
            let t = s_idx as f32 / steps as f32;
            sample_h(p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t);
        }
    }
    sample_h(interior_pt[0], interior_pt[1]);
    if point_in_poly_strict(b.c[0], b.c[1], &pts) {
        sample_h(b.c[0], b.c[1]);
    }
    if !base.is_finite() || !top.is_finite() {
        return None;
    }

    let s = hash2(b.c[0] * 0.37, b.c[1] * 0.71);
    let s2 = hash2(b.c[1] * 1.3, b.c[0] * 0.9);
    let s3 = hash2(b.c[0] * 2.1 + 5.0, b.c[1] * 0.3);
    let s4 = hash2(b.c[0] * 1.73 + 11.0, b.c[1] * 2.41 + 3.0);
    let a = b.a.max(10.0);

    let mut floors: u8 = if a < 45.0 {
        1
    } else if a < 100.0 {
        if s < 0.45 { 1 } else { 2 }
    } else if a < 220.0 {
        if s < 0.2 {
            1
        } else if s < 0.75 {
            2
        } else {
            3
        }
    } else if a < 600.0 {
        if s < 0.35 {
            2
        } else if s < 0.8 {
            3
        } else {
            4
        }
    } else if s < 0.55 {
        2
    } else {
        3
    };

    if b.d < 30.0 && a > 120.0 {
        floors = floors.max(3 + (s2 * 4.0) as u8);
    } else if b.d < 22.0 && a > 80.0 && s2 < 0.55 {
        floors += if s2 < 0.2 { 2 } else { 1 };
    }
    if b.k != 0 {
        floors = floors.max(2);
    }
    if let Some(dna_f) = dna.and_then(|d| d.floors) {
        floors = dna_f;
    } else if let Some(ov_f) = ov.and_then(|o| o.floors) {
        floors = ov_f;
    } else if let Some(kind) = lm {
        match kind {
            LandmarkKind::Temple | LandmarkKind::Namghar => floors = 1,
            LandmarkKind::School => floors = floors.clamp(2, 3),
            LandmarkKind::Bank => floors = floors.max(2),
        }
    }

    // Cap height inside southern sightline wedge from the Viewpoint deck
    let mut low_sight = false;
    if let Some(dist) = in_view_wedge(deck, b.c[0], b.c[1]) {
        let sight_top = (deck.h + 1.62) - 1.6 - dist * 0.085;
        let allowed = ((sight_top - top - 0.9) / FLOOR_H).floor() as i32;
        low_sight = allowed < 1;
        floors = (floors as i32).min(allowed).max(1) as u8;
    }
    floors = floors.clamp(1, 8);

    // Extend foundation skirt cleanly below minimum terrain height plus slope margin
    let slope_margin = 2.0 + (top - base).max(0.0) * 0.12;
    let z0 = base - slope_margin;
    let z1 = top + floors as f32 * FLOOR_H;

    let is_tin = if let Some(r) = dna.and_then(|d| d.roof_type.as_deref()) {
        r == "tin"
    } else if let Some(r) = ov.and_then(|o| o.roof.as_deref()) {
        r == "tin"
    } else if let Some(LandmarkKind::Namghar) = lm {
        true
    } else {
        floors == 1 || (floors == 2 && a < 140.0 && s2 < 0.4)
    };

    // Precompute edge road-facing metadata so archetype classification is building-wide
    let (mr_y, _) = geo.main_road_at(b.c[0]);
    let mut edge_flags: Vec<EdgeFlags> = Vec::with_capacity(n);
    let mut primary_road_edge: Option<usize> = None;
    let mut primary_road_len = 0.0f32;
    for i in 0..n {
        let p = pts[i];
        let q = pts[(i + 1) % n];
        let dx = q[0] - p[0];
        let dy = q[1] - p[1];
        let len = dx.hypot(dy);
        if len < 0.15 {
            edge_flags.push(EdgeFlags {
                len,
                main_facing: false,
                road_facing: false,
            });
            continue;
        }
        let nx = dy / len;
        let ny = -dx / len;
        let mx = 0.5 * (p[0] + q[0]);
        let my = 0.5 * (p[1] + q[1]);
        let main_facing = b.d < 36.0
            && len >= 2.8
            && ((my - mr_y) * ny < -0.25 || (mx + nx * 4.0 - b.c[0]).abs() > 0.1)
            && ((my + ny * 4.0 - mr_y).abs() < (my - mr_y).abs() - 1.5);
        let road_facing = geo.cls_at(mx + nx * 4.5, my + ny * 4.5) == class_id::ROAD
            || geo.cls_at(mx + nx * 7.5, my + ny * 7.5) == class_id::ROAD;
        if (road_facing || main_facing) && len > primary_road_len {
            primary_road_len = len;
            primary_road_edge = Some(i);
        }
        edge_flags.push(EdgeFlags {
            len,
            main_facing,
            road_facing,
        });
    }

    let shop_eligible = ov
        .and_then(|o| o.shops)
        .unwrap_or(b.d < 24.0 || b.k == 3 || sf.is_some());
    let any_shop_edge = shop_eligible
        && edge_flags
            .iter()
            .any(|ef| (ef.main_facing || ef.road_facing) && ef.len >= 3.0);

    let is_curtain_wall = dna.and_then(|d| d.curtain_wall).unwrap_or(
        (b.k == 3 && floors >= 3 && a >= 130.0 && !is_tin)
            || (b.d < 32.0 && floors >= 4 && a >= 220.0 && !is_tin && s3 > 0.62),
    );

    // Deterministic 7-archetype Guwahati classification
    let archetype = if lm.is_some() {
        BuildingArchetype::Landmark
    } else if is_curtain_wall {
        BuildingArchetype::ZooRoadPlaza
    } else if any_shop_edge {
        BuildingArchetype::BazaarMixedUse
    } else if is_tin {
        BuildingArchetype::AssamTypeEkra
    } else if dna.is_none() && ov.is_none() && floors >= 2 && s4 < 0.068 {
        BuildingArchetype::UnfinishedRcc
    } else if floors >= 3 {
        BuildingArchetype::RccApartment
    } else {
        BuildingArchetype::ResidentialRcc
    };

    let style = ov
        .and_then(|o| o.style.as_deref())
        .unwrap_or(if is_tin {
            "assam"
        } else {
            match lm {
                Some(LandmarkKind::School) => "rcc",
                Some(LandmarkKind::Bank) => "slide",
                Some(LandmarkKind::Temple) => "blank",
                _ => {
                    if s3 < 0.55 {
                        "rcc"
                    } else {
                        "slide"
                    }
                }
            }
        });

    // Rich Guwahati color & material palette per archetype
    let wall_col = if let Some(w) = dna.and_then(|d| d.wall_color.as_deref()) {
        hex_rgb(w)
    } else if let Some(w) = ov.and_then(|o| o.wall.as_deref()) {
        hex_rgb(w)
    } else {
        match archetype {
            BuildingArchetype::Landmark => hex_rgb(match lm.unwrap() {
                LandmarkKind::School => "#e8d8a8",
                LandmarkKind::Temple => "#f4efe6",
                LandmarkKind::Namghar => "#efebe2",
                LandmarkKind::Bank => "#d6dde2",
            }),
            BuildingArchetype::AssamTypeEkra => {
                hex_rgb(ASSAM_WALLS[(s * 997.0) as usize % ASSAM_WALLS.len()])
            }
            BuildingArchetype::BazaarMixedUse => {
                hex_rgb(BAZAAR_UPPER_WALLS[(s2 * 991.0) as usize % BAZAAR_UPPER_WALLS.len()])
            }
            BuildingArchetype::ZooRoadPlaza => {
                hex_rgb(PLAZA_ACP[(s * 733.0) as usize % PLAZA_ACP.len()])
            }
            BuildingArchetype::UnfinishedRcc => {
                // Exposed red-orange brick (triggers world.wgsl mortar bump!)
                let tint = 0.94 + s3 * 0.12;
                [
                    (0.64 * tint).clamp(0.0, 1.0),
                    (0.30 * tint).clamp(0.0, 1.0),
                    (0.20 * tint).clamp(0.0, 1.0),
                    1.0,
                ]
            }
            BuildingArchetype::RccApartment | BuildingArchetype::ResidentialRcc => {
                hex_rgb(GUWAHATI_WALLS[(s * 997.0) as usize % GUWAHATI_WALLS.len()])
            }
        }
    };

    let raw_concrete_col = [0.56, 0.56, 0.54, 1.0];
    let tv = hash2(s2 * 9.0, s * 7.0);
    let trim_col = if let Some(t) = dna.and_then(|d| d.trim_color.as_deref()) {
        hex_rgb(t)
    } else if let Some(t) = ov.and_then(|o| o.trim.as_deref()) {
        hex_rgb(t)
    } else {
        match archetype {
            BuildingArchetype::UnfinishedRcc => raw_concrete_col,
            BuildingArchetype::ZooRoadPlaza => {
                hex_rgb(PLAZA_ACP[((s2 * 13.0) as usize) % PLAZA_ACP.len()])
            }
            _ => {
                if tv < 0.45 {
                    hex_rgb("#f0ece2")
                } else if tv < 0.78 {
                    hex_rgb(CONTRAST_TRIMS[(s3 * 97.0) as usize % CONTRAST_TRIMS.len()])
                } else {
                    shade_color(wall_col, 0.76)
                }
            }
        }
    };

    let parapet_col = if let Some(p) = ov.and_then(|o| o.parapet.as_deref()) {
        hex_rgb(p)
    } else if archetype == BuildingArchetype::UnfinishedRcc {
        raw_concrete_col
    } else if tv > 0.65 {
        shade_color(wall_col, 0.88)
    } else {
        shade_color(wall_col, 0.95)
    };

    let mut win_col = if style == "slide" {
        hex_rgb("#2a4a5e")
    } else {
        hex_rgb("#34454f")
    };
    // alpha 0.60 signals world.wgsl to run 3D interior room parallax + glass Fresnel
    win_col[3] = 0.60;

    let plinth_col = match archetype {
        BuildingArchetype::AssamTypeEkra => {
            if s3 < 0.45 {
                hex_rgb("#785143") // Brick-red Assam plinth
            } else {
                hex_rgb("#6e6c66") // Weathered stone/cement plinth
            }
        }
        BuildingArchetype::UnfinishedRcc => shade_color(raw_concrete_col, 0.85),
        BuildingArchetype::ZooRoadPlaza => hex_rgb("#30363e"),
        _ => shade_color(wall_col, 0.78),
    };

    let mut tin_roof_col = if let Some(rcol) = ov.and_then(|o| o.roof_col.as_deref()) {
        hex_rgb(rcol)
    } else {
        hex_rgb(TIN_ROOFS[(s2 * 991.0) as usize % TIN_ROOFS.len()])
    };
    // alpha 0.80 signals world.wgsl corrugated GI sheet metallic normal-map
    tin_roof_col[3] = 0.80;

    let plaza_glass_col = PLAZA_GLASS[((s3 * 19.0) as usize) % PLAZA_GLASS.len()];
    let teak_col = hex_rgb(TEAK_TIMBERS[((s3 * 17.0) as usize) % TEAK_TIMBERS.len()]);

    // Precompute reflex (concave) corners to prevent balcony/awning/trim wall clipping
    let is_reflex: Vec<bool> = (0..n)
        .map(|i| {
            let prev = pts[(i + n - 1) % n];
            let curr = pts[i];
            let next = pts[(i + 1) % n];
            cross2(prev, curr, next) < -1e-3
        })
        .collect();

    let mut acc = SectorAccumulator::new();
    let mut segs = Vec::with_capacity(n + 2);
    let force_balcony = dna.and_then(|d| d.balconies);
    let mut veranda_placed = false;
    let mut canopy_placed = false;

    for i in 0..n {
        let p = pts[i];
        let q = pts[(i + 1) % n];
        let dx = q[0] - p[0];
        let dy = q[1] - p[1];
        let len = edge_flags[i].len;
        if len < 0.15 {
            continue;
        }
        segs.push((Vec2::from_array(p), Vec2::from_array(q)));

        let nx = dy / len;
        let ny = -dx / len;
        let u_dir = Vec2::new(dx / len, dy / len);
        let n_dir = Vec2::new(nx, ny);
        let out_world = Vec3::new(nx, 0.0, -ny);
        let origin = Vec2::from_array(p);
        let reflex_start = is_reflex[i];
        let reflex_end = is_reflex[(i + 1) % n];
        let main_facing = edge_flags[i].main_facing;
        let road_facing = edge_flags[i].road_facing;

        // Raised plinth band (Assam-type gets 0.50m plinth; RCC gets 0.30m plinth)
        let plinth_h = if archetype == BuildingArchetype::AssamTypeEkra || is_tin {
            0.50
        } else {
            0.30
        };
        let plinth_top = top + plinth_h;
        let u_rep = (len / BAY_W).max(1.0);
        acc.push_quad(
            MaterialKind::Building,
            map_to_world(p[0], p[1], z0),
            map_to_world(q[0], q[1], z0),
            map_to_world(q[0], q[1], plinth_top),
            map_to_world(p[0], p[1], plinth_top),
            out_world,
            [[0.0, 0.0], [u_rep, 0.0], [u_rep, 0.3], [0.0, 0.3]],
            plinth_col,
        );

        // Main wall face
        let face_shade = 0.96 + 0.04 * (nx * 0.6 + ny * 0.8);
        let w_col = shade_color(wall_col, face_shade);
        acc.push_quad(
            MaterialKind::Building,
            map_to_world(p[0], p[1], plinth_top),
            map_to_world(q[0], q[1], plinth_top),
            map_to_world(q[0], q[1], z1),
            map_to_world(p[0], p[1], z1),
            out_world,
            [
                [0.0, 0.0],
                [u_rep, 0.0],
                [u_rep, floors as f32],
                [0.0, floors as f32],
            ],
            w_col,
        );

        let has_shop = archetype == BuildingArchetype::BazaarMixedUse
            && (main_facing || road_facing)
            && len >= 3.0;

        // =========================================================================
        // ARCHETYPE 2: GUWAHATI BAZAAR MIXED-USE GROUND-FLOOR SHOPFRONTS
        // =========================================================================
        if has_shop {
            let sh_u0 = if reflex_start { 0.35 } else { 0.20 };
            let sh_u1 = len - if reflex_end { 0.35 } else { 0.20 };
            let avail = sh_u1 - sh_u0;
            if avail >= 1.4 {
                let n_bays = ((avail / 3.2).round() as usize).clamp(1, 5);
                let bay_w = avail / n_bays as f32;
                let pier_col = shade_color(trim_col, 0.92);

                for bk in 0..n_bays {
                    let b0 = sh_u0 + bk as f32 * bay_w;
                    let b1 = b0 + bay_w;
                    let bh = hash2(b.c[0] * 1.1 + i as f32 * 3.7 + bk as f32 * 7.3, b.c[1] * 0.9);
                    let bh2 = hash2(b.c[1] * 2.3 + bk as f32 * 5.1, i as f32 * 4.1 + s);

                    // Painted structural pier on left of each bay
                    let pier_w = 0.18;
                    if bk > 0 {
                        acc.push_edge_box(
                            MaterialKind::Building,
                            origin,
                            u_dir,
                            n_dir,
                            b0 - pier_w * 0.5,
                            b0 + pier_w * 0.5,
                            0.01,
                            0.09,
                            top + 0.05,
                            top + 2.32,
                            pier_col,
                        );
                    }

                    let in0 = b0 + 0.10;
                    let in1 = b1 - 0.10;
                    if in1 - in0 >= 0.85 {
                        // Alternate between open dark glass shop bay and closed ribbed rolling shutter
                        let is_open_bay = bh < 0.52;
                        if is_open_bay {
                            // Recessed dark interior backing + reflective shop display glass
                            let shop_glass = [0.22, 0.32, 0.38, 0.60];
                            acc.push_edge_box(
                                MaterialKind::Building,
                                origin,
                                u_dir,
                                n_dir,
                                in0,
                                in1,
                                0.01,
                                0.055,
                                top + 0.12,
                                top + 2.26,
                                shop_glass,
                            );
                            // Low shop counter sill
                            acc.push_edge_box(
                                MaterialKind::Building,
                                origin,
                                u_dir,
                                n_dir,
                                in0,
                                in1,
                                0.055,
                                0.10,
                                top + 0.10,
                                top + 0.52,
                                shade_color(pier_col, 0.82),
                            );
                        } else {
                            // Closed ribbed metal rolling shutter
                            let shutter_col = sf
                                .map(|p| hex_rgb(&p.shutter))
                                .unwrap_or_else(|| {
                                    hex_rgb(
                                        SHUTTER_COLORS
                                            [((bh2 * 97.0) as usize) % SHUTTER_COLORS.len()],
                                    )
                                });
                            acc.push_edge_box(
                                MaterialKind::Building,
                                origin,
                                u_dir,
                                n_dir,
                                in0,
                                in1,
                                0.01,
                                0.075,
                                top + 0.10,
                                top + 2.26,
                                shutter_col,
                            );
                            // Shutter drum header box + 2 horizontal corrugation rib accents
                            let rib_col = shade_color(shutter_col, 0.72);
                            acc.push_edge_box(
                                MaterialKind::Building,
                                origin,
                                u_dir,
                                n_dir,
                                in0,
                                in1,
                                0.075,
                                0.13,
                                top + 2.08,
                                top + 2.26,
                                rib_col,
                            );
                            for &rh in &[top + 1.12] {
                                acc.push_edge_box(
                                    MaterialKind::Building,
                                    origin,
                                    u_dir,
                                    n_dir,
                                    in0 + 0.02,
                                    in1 - 0.02,
                                    0.075,
                                    0.098,
                                    rh,
                                    rh + 0.05,
                                    rib_col,
                                );
                            }
                        }

                        // Vibrant multi-colored shop signboard fascia above each bay
                        let mut sign_col = if bk == 0 {
                            dna.and_then(|d| d.signboard_color.as_deref())
                                .map(hex_rgb)
                                .or_else(|| sf.map(|p| hex_rgb(&p.board)))
                                .unwrap_or_else(|| {
                                    hex_rgb(
                                        SIGNBOARD_COLORS
                                            [((bh * 131.0) as usize) % SIGNBOARD_COLORS.len()],
                                    )
                                })
                        } else {
                            hex_rgb(
                                SIGNBOARD_COLORS
                                    [((bh * 131.0 + bk as f32 * 3.0) as usize)
                                        % SIGNBOARD_COLORS.len()],
                            )
                        };
                        // alpha 0.45 triggers world.wgsl signboard dusk/night emissive glow
                        sign_col[3] = 0.45;
                        let sb0 = (b0 + 0.04).max(0.10);
                        let sb1 = (b1 - 0.04).min(len - 0.10);
                        if sb1 - sb0 >= 0.6 {
                            acc.push_edge_box(
                                MaterialKind::Building,
                                origin,
                                u_dir,
                                n_dir,
                                sb0,
                                sb1,
                                0.02,
                                0.27,
                                top + 2.32,
                                top + 2.96,
                                sign_col,
                            );
                            // Crisp top signboard fascia trim bar
                            acc.push_edge_box(
                                MaterialKind::Building,
                                origin,
                                u_dir,
                                n_dir,
                                sb0,
                                sb1,
                                0.02,
                                0.29,
                                top + 2.96,
                                top + 3.03,
                                hex_rgb("#f0ece4"),
                            );
                        }
                    }
                }
            }

            // Slanted tin/cloth shop awning protruding cleanly above shopfront
            let awn_u0 = if reflex_start { 1.05 } else { 0.12 };
            let awn_u1 = len - if reflex_end { 1.05 } else { 0.12 };
            if awn_u1 - awn_u0 >= 1.2
                && edge_projection_clear(origin, u_dir, n_dir, awn_u0, awn_u1, 1.05, i, &pts)
            {
                let mut awning_col = sf
                    .map(|p| hex_rgb(&p.awning))
                    .unwrap_or_else(|| {
                        hex_rgb(AWNING_COLORS[((s2 * 71.0 + i as f32) as usize) % AWNING_COLORS.len()])
                    });
                // Half of bazaar awnings are corrugated tin (alpha 0.80), half are matte cloth (1.0)
                if hash2(s * 11.0, i as f32) < 0.50 {
                    awning_col[3] = 0.80;
                }
                push_sloped_awning(
                    &mut acc,
                    origin,
                    u_dir,
                    n_dir,
                    awn_u0,
                    awn_u1,
                    0.03,
                    1.05,
                    top + 2.26,
                    top + 1.92,
                    0.06,
                    awning_col,
                );
            }
        }

        // =========================================================================
        // ARCHETYPE 1: ASSAM-TYPE / EKRA TIMBER HOUSES
        // =========================================================================
        if is_tin && detailed_windows && len >= 2.4 {
            let tb_u0 = if reflex_start { 0.10 } else { 0.0 };
            let tb_u1 = len - if reflex_end { 0.10 } else { 0.0 };
            // Horizontal sill and lintel teak timber bands
            for &(hz0, hz1) in &[
                (top + 0.92, top + 1.04),
                (top + 2.16, top + 2.28),
            ] {
                if hz1 <= z1 + 0.01 && hz0 > plinth_top {
                    acc.push_edge_box(
                        MaterialKind::Building,
                        origin,
                        u_dir,
                        n_dir,
                        tb_u0,
                        tb_u1,
                        0.01,
                        0.075,
                        hz0,
                        hz1,
                        teak_col,
                    );
                }
            }
            let bays = ((len / 2.6).round() as usize).clamp(1, 6);
            let span = len / bays as f32;
            for bk in 0..bays {
                let px = bk as f32 * span;
                let post_a0 = (px - 0.055).max(0.04);
                let post_a1 = (px + 0.055).min(len - 0.04);
                if post_a1 - post_a0 >= 0.02 {
                    acc.push_edge_box(
                        MaterialKind::Building,
                        origin,
                        u_dir,
                        n_dir,
                        post_a0,
                        post_a1,
                        0.01,
                        0.085,
                        plinth_top,
                        z1,
                        teak_col,
                    );
                }
                if bk < bays && !has_shop {
                    let wa = origin + u_dir * (px + span * 0.24) + n_dir * 0.04;
                    let wb = origin + u_dir * (px + span * 0.76) + n_dir * 0.04;
                    acc.push_quad(
                        MaterialKind::Building,
                        map_to_world(wa.x, wa.y, top + 1.04),
                        map_to_world(wb.x, wb.y, top + 1.04),
                        map_to_world(wb.x, wb.y, top + 2.14),
                        map_to_world(wa.x, wa.y, top + 2.14),
                        out_world,
                        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                        win_col,
                    );
                }
            }

            // Road-facing recessed/covered Assam veranda with wooden posts & sloped tin lean-to
            if archetype == BuildingArchetype::AssamTypeEkra
                && !veranda_placed
                && !has_shop
                && (road_facing || primary_road_edge == Some(i))
                && len >= 3.6
            {
                let v_u0 = if reflex_start { 1.10 } else { 0.25 };
                let v_u1 = len - if reflex_end { 1.10 } else { 0.25 };
                if v_u1 - v_u0 >= 2.2
                    && edge_projection_clear(origin, u_dir, n_dir, v_u0, v_u1, 1.18, i, &pts)
                {
                    veranda_placed = true;
                    // Raised veranda plinth deck
                    acc.push_edge_box(
                        MaterialKind::Building,
                        origin,
                        u_dir,
                        n_dir,
                        v_u0,
                        v_u1,
                        0.01,
                        1.10,
                        z0.max(top - 0.8),
                        plinth_top,
                        plinth_col,
                    );
                    // Wooden veranda posts along outer veranda edge
                    let v_posts = (((v_u1 - v_u0) / 1.9).round() as usize).clamp(2, 5);
                    for vp in 0..=v_posts {
                        let pu = v_u0 + (v_u1 - v_u0) * (vp as f32 / v_posts as f32);
                        acc.push_edge_box(
                            MaterialKind::Building,
                            origin,
                            u_dir,
                            n_dir,
                            pu - 0.055,
                            pu + 0.055,
                            0.96,
                            1.07,
                            plinth_top,
                            top + 2.38,
                            teak_col,
                        );
                    }
                    // Timber veranda handrail (leaving center entrance opening if wide)
                    let v_span = v_u1 - v_u0;
                    if v_span >= 3.6 {
                        let mid0 = v_u0 + v_span * 0.36;
                        let mid1 = v_u1 - v_span * 0.36;
                        for &(r0, r1) in &[(v_u0, mid0), (mid1, v_u1)] {
                            acc.push_edge_box(
                                MaterialKind::Building,
                                origin,
                                u_dir,
                                n_dir,
                                r0,
                                r1,
                                0.98,
                                1.06,
                                plinth_top + 0.65,
                                plinth_top + 0.73,
                                teak_col,
                            );
                        }
                    }
                    // Sloped corrugated GI tin veranda roof lean-to
                    push_sloped_awning(
                        &mut acc,
                        origin,
                        u_dir,
                        n_dir,
                        v_u0 - 0.06,
                        v_u1 + 0.06,
                        0.02,
                        1.18,
                        top + 2.68,
                        top + 2.32,
                        0.05,
                        tin_roof_col,
                    );
                }
            }
        }

        // =========================================================================
        // ARCHETYPE 5: UNFINISHED / UNDER-CONSTRUCTION RCC
        // =========================================================================
        if archetype == BuildingArchetype::UnfinishedRcc && len >= 1.6 {
            let trim_u0 = if reflex_start { 0.12 } else { 0.0 };
            let trim_u1 = len - if reflex_end { 0.12 } else { 0.0 };

            // Exposed raw grey concrete columns at corners & structural bays
            let col_bays = ((len / 3.8).round() as usize).clamp(1, 5);
            for cb in 0..=col_bays {
                let cu = (cb as f32 / col_bays as f32) * len;
                let ca0 = (cu - 0.14).max(0.0);
                let ca1 = (cu + 0.14).min(len);
                if ca1 - ca0 >= 0.06 {
                    acc.push_edge_box(
                        MaterialKind::Building,
                        origin,
                        u_dir,
                        n_dir,
                        ca0,
                        ca1,
                        0.01,
                        0.085,
                        plinth_top,
                        z1,
                        raw_concrete_col,
                    );
                }
            }

            // Raw grey concrete floor slab edges + unglazed dark window cutouts
            let dark_opening = [0.13, 0.13, 0.14, 1.0];
            for fl in 0..floors {
                let fb = top + fl as f32 * FLOOR_H;
                if trim_u1 - trim_u0 >= 0.5 {
                    acc.push_edge_box(
                        MaterialKind::Building,
                        origin,
                        u_dir,
                        n_dir,
                        trim_u0,
                        trim_u1,
                        0.01,
                        0.095,
                        fb + FLOOR_H - 0.22,
                        fb + FLOOR_H,
                        raw_concrete_col,
                    );
                }
                if detailed_windows && len >= 2.6 {
                    let bays = ((len / 3.2).round() as usize).clamp(1, 6);
                    let bay_span = len / bays as f32;
                    for bk in 0..bays {
                        let wc0 = bk as f32 * bay_span + bay_span * 0.28;
                        let wc1 = (bk + 1) as f32 * bay_span - bay_span * 0.28;
                        if wc1 - wc0 > 0.45 {
                            let wa = origin + u_dir * wc0 + n_dir * 0.04;
                            let wb = origin + u_dir * wc1 + n_dir * 0.04;
                            acc.push_quad(
                                MaterialKind::Building,
                                map_to_world(wa.x, wa.y, fb + 0.95),
                                map_to_world(wb.x, wb.y, fb + 0.95),
                                map_to_world(wb.x, wb.y, fb + 2.05),
                                map_to_world(wa.x, wa.y, fb + 2.05),
                                out_world,
                                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                                dark_opening,
                            );
                        }
                    }
                }
            }
        }

        // =========================================================================
        // ARCHETYPE 3, 4, 6, 7 & UPPER BAZAAR FLOORS: RCC FACADES
        // =========================================================================
        if !is_tin && archetype != BuildingArchetype::UnfinishedRcc && len >= 1.8 {
            let trim_u0 = if reflex_start { 0.12 } else { 0.0 };
            let trim_u1 = len - if reflex_end { 0.12 } else { 0.0 };

            // Zoo Road Commercial Plaza sleek entrance canopy on primary road-facing edge
            if archetype == BuildingArchetype::ZooRoadPlaza
                && !canopy_placed
                && (primary_road_edge == Some(i) || road_facing)
                && len >= 4.2
            {
                let c_u0 = (len * 0.22).max(if reflex_start { 1.35 } else { 0.35 });
                let c_u1 = (len * 0.78).min(len - if reflex_end { 1.35 } else { 0.35 });
                if c_u1 - c_u0 >= 2.4
                    && edge_projection_clear(origin, u_dir, n_dir, c_u0, c_u1, 1.50, i, &pts)
                {
                    canopy_placed = true;
                    let canopy_col = hex_rgb("#262d36");
                    let canopy_trim = hex_rgb("#d4dce3");
                    acc.push_edge_box(
                        MaterialKind::Building,
                        origin,
                        u_dir,
                        n_dir,
                        c_u0,
                        c_u1,
                        0.02,
                        1.48,
                        top + 2.82,
                        top + 3.06,
                        canopy_col,
                    );
                    acc.push_edge_box(
                        MaterialKind::Building,
                        origin,
                        u_dir,
                        n_dir,
                        c_u0,
                        c_u1,
                        1.44,
                        1.52,
                        top + 2.82,
                        top + 3.08,
                        canopy_trim,
                    );
                    // Slim steel canopy support columns
                    for &cu in &[c_u0 + 0.18, c_u1 - 0.18] {
                        acc.push_edge_box(
                            MaterialKind::Building,
                            origin,
                            u_dir,
                            n_dir,
                            cu - 0.07,
                            cu + 0.07,
                            1.28,
                            1.42,
                            plinth_top,
                            top + 2.82,
                            canopy_trim,
                        );
                    }
                }
            }

            for fl in 0..floors {
                let fb = top + fl as f32 * FLOOR_H;

                if archetype == BuildingArchetype::ZooRoadPlaza {
                    // Crisp metallic/white/anthracite ACP cladding spandrel bands + reflective curtain glass
                    if trim_u1 - trim_u0 >= 0.5 {
                        acc.push_edge_box(
                            MaterialKind::Building,
                            origin,
                            u_dir,
                            n_dir,
                            trim_u0,
                            trim_u1,
                            0.015,
                            0.13,
                            fb + FLOOR_H - 0.42,
                            fb + FLOOR_H + 0.08,
                            trim_col,
                        );
                    }
                    if len >= 2.8 {
                        let mullion = hex_rgb("#262c34");
                        let g_u0 = if reflex_start { 0.30 } else { 0.22 };
                        let g_u1 = len - if reflex_end { 0.30 } else { 0.22 };
                        if g_u1 - g_u0 >= 1.0 {
                            let wa = origin + u_dir * g_u0 + n_dir * 0.05;
                            let wb = origin + u_dir * g_u1 + n_dir * 0.05;
                            acc.push_quad(
                                MaterialKind::Building,
                                map_to_world(wa.x, wa.y, fb + 0.38),
                                map_to_world(wb.x, wb.y, fb + 0.38),
                                map_to_world(wb.x, wb.y, fb + FLOOR_H - 0.42),
                                map_to_world(wa.x, wa.y, fb + FLOOR_H - 0.42),
                                out_world,
                                [[0.0, 0.0], [u_rep, 0.0], [u_rep, 1.0], [0.0, 1.0]],
                                plaza_glass_col,
                            );
                            let mullions = (((g_u1 - g_u0) / 2.4).round() as usize).clamp(2, 10);
                            for m in 0..=mullions {
                                let mu = g_u0 + (g_u1 - g_u0) * (m as f32 / mullions as f32);
                                acc.push_edge_box(
                                    MaterialKind::Building,
                                    origin,
                                    u_dir,
                                    n_dir,
                                    mu - 0.04,
                                    mu + 0.04,
                                    0.02,
                                    0.12,
                                    fb + 0.34,
                                    fb + FLOOR_H - 0.40,
                                    mullion,
                                );
                            }
                        }
                    }
                    continue;
                }

                // Floor slab trim band (inset at reflex corners to prevent corner Z-fighting)
                if trim_u1 - trim_u0 >= 0.5 {
                    acc.push_edge_box(
                        MaterialKind::Building,
                        origin,
                        u_dir,
                        n_dir,
                        trim_u0,
                        trim_u1,
                        0.01,
                        0.10,
                        fb + FLOOR_H - 0.20,
                        fb + FLOOR_H,
                        trim_col,
                    );
                }

                if detailed_windows
                    && style != "blank"
                    && !(has_shop && fl == 0)
                    && len >= 2.2
                {
                    // 3D Cantilevered Guwahati RCC balconies with iron railing posts & top rails
                    let want_balcony = fl >= 1
                        && len >= 4.4
                        && force_balcony.unwrap_or(match archetype {
                            BuildingArchetype::RccApartment => {
                                (road_facing || primary_road_edge == Some(i) || s2 > 0.72)
                                    && (i + fl as usize) % 2 == 0
                            }
                            BuildingArchetype::BazaarMixedUse => {
                                (road_facing || main_facing) && (i + fl as usize) % 2 == 0
                            }
                            BuildingArchetype::ResidentialRcc => {
                                road_facing && s2 > 0.42 && i == primary_road_edge.unwrap_or(i)
                            }
                            _ => false,
                        });

                    if want_balcony {
                        let balc_u0 = (len * 0.16).max(if reflex_start { 1.25 } else { 0.0 });
                        let balc_u1 = (len * 0.84).min(len - if reflex_end { 1.25 } else { 0.0 });
                        if balc_u1 - balc_u0 >= 2.0
                            && edge_projection_clear(
                                origin, u_dir, n_dir, balc_u0, balc_u1, 0.96, i, &pts,
                            )
                        {
                            let rail_col = hex_rgb("#262b31");
                            // Balcony floor slab
                            acc.push_edge_box(
                                MaterialKind::Building,
                                origin,
                                u_dir,
                                n_dir,
                                balc_u0,
                                balc_u1,
                                0.01,
                                0.95,
                                fb - 0.05,
                                fb + 0.14,
                                trim_col,
                            );
                            // Low solid balcony half-parapet
                            acc.push_edge_box(
                                MaterialKind::Building,
                                origin,
                                u_dir,
                                n_dir,
                                balc_u0,
                                balc_u1,
                                0.82,
                                0.95,
                                fb + 0.14,
                                fb + 0.58,
                                parapet_col,
                            );
                            // Iron top rail
                            acc.push_edge_box(
                                MaterialKind::Building,
                                origin,
                                u_dir,
                                n_dir,
                                balc_u0,
                                balc_u1,
                                0.85,
                                0.93,
                                fb + 0.98,
                                fb + 1.04,
                                rail_col,
                            );
                            // Vertical iron railing posts between half-parapet and top rail
                            let n_posts =
                                (((balc_u1 - balc_u0) / 1.45).round() as usize).clamp(2, 3);
                            for rp in 0..=n_posts {
                                let ru = balc_u0
                                    + (balc_u1 - balc_u0) * (rp as f32 / n_posts as f32);
                                acc.push_edge_box(
                                    MaterialKind::Building,
                                    origin,
                                    u_dir,
                                    n_dir,
                                    ru - 0.025,
                                    ru + 0.025,
                                    0.86,
                                    0.92,
                                    fb + 0.58,
                                    fb + 0.98,
                                    rail_col,
                                );
                            }
                            // Balcony glass sliding doorway behind balcony
                            let mid_u = 0.5 * (balc_u0 + balc_u1);
                            let dw = ((balc_u1 - balc_u0) * 0.42).clamp(0.95, 1.85);
                            let da = origin + u_dir * (mid_u - dw * 0.5) + n_dir * 0.045;
                            let db = origin + u_dir * (mid_u + dw * 0.5) + n_dir * 0.045;
                            acc.push_quad(
                                MaterialKind::Building,
                                map_to_world(da.x, da.y, fb + 0.14),
                                map_to_world(db.x, db.y, fb + 0.14),
                                map_to_world(db.x, db.y, fb + 2.08),
                                map_to_world(da.x, da.y, fb + 2.08),
                                out_world,
                                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                                win_col,
                            );
                        }
                    }

                    let bays = ((len / BAY_W).round() as usize).clamp(1, 10);
                    let bay_span = len / bays as f32;
                    for bk in 0..bays {
                        let wc0 = bk as f32 * bay_span + bay_span * 0.22;
                        let wc1 = (bk + 1) as f32 * bay_span - bay_span * 0.22;
                        if wc1 - wc0 > 0.35 {
                            let wa = origin + u_dir * wc0 + n_dir * 0.04;
                            let wb = origin + u_dir * wc1 + n_dir * 0.04;
                            acc.push_quad(
                                MaterialKind::Building,
                                map_to_world(wa.x, wa.y, fb + 0.95),
                                map_to_world(wb.x, wb.y, fb + 0.95),
                                map_to_world(wb.x, wb.y, fb + 2.05),
                                map_to_world(wa.x, wa.y, fb + 2.05),
                                out_world,
                                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                                win_col,
                            );
                        }
                    }

                    // Chajja sunshade over window row (inset from reflex corners)
                    let ch_u0 = if reflex_start { 0.45 } else { 0.15 };
                    let ch_u1 = len - if reflex_end { 0.45 } else { 0.15 };
                    if ch_u1 - ch_u0 >= 0.8 {
                        acc.push_edge_box(
                            MaterialKind::Building,
                            origin,
                            u_dir,
                            n_dir,
                            ch_u0,
                            ch_u1,
                            0.01,
                            0.38,
                            fb + 2.12,
                            fb + 2.22,
                            trim_col,
                        );
                    }
                }
            }
        }
    }

    // =========================================================================
    // ROOF GEOMETRY (100% strictly contained inside footprint, ny > 0.0)
    // =========================================================================
    let mut used_star_hip = false;
    let building_angle = longest_edge_angle(&pts);
    let roof_anchor = if point_in_poly_strict(b.c[0], b.c[1], &pts)
        && min_dist_to_poly_edges(b.c, &pts) >= min_dist_to_poly_edges(interior_pt, &pts) * 0.65
    {
        b.c
    } else {
        interior_pt
    };

    if is_tin {
        if let Some(apex_2d) = star_apex {
            used_star_hip = true;
            let rise = if matches!(lm, Some(LandmarkKind::Namghar)) {
                (a.sqrt() * 0.35).min(5.0)
            } else {
                (a.sqrt() * 0.22).min(2.4)
            };
            let apex = map_to_world(apex_2d[0], apex_2d[1], z1 + rise);

            for i in 0..n {
                let p0 = pts[i];
                let p1 = pts[(i + 1) % n];
                if cross2(p0, p1, apex_2d) <= 1e-5 {
                    continue;
                }
                let e0 = map_to_world(p0[0], p0[1], z1);
                let e1 = map_to_world(p1[0], p1[1], z1);
                let mut nrm = (e1 - e0).cross(apex - e0).normalize_or_zero();
                if nrm.y < 0.0 {
                    nrm = -nrm;
                }
                if nrm.length_squared() < 1e-6 || nrm.y <= 0.0 {
                    nrm = Vec3::Y;
                }
                let shade = 0.88 + hash2(i as f32, s) * 0.20;
                let cc = shade_color(tin_roof_col, shade);
                acc.push_tri(
                    MaterialKind::Building,
                    e0,
                    e1,
                    apex,
                    nrm,
                    [0.0, 0.0],
                    [1.0, 0.0],
                    [0.5, 1.0],
                    cc,
                );
                if let Some(audit) = roof_audit.as_deref_mut() {
                    audit.push(([e0, e1, apex], nrm));
                }
            }

            if matches!(lm, Some(LandmarkKind::Namghar)) {
                add_namghar_finial(&mut acc, apex_2d[0], apex_2d[1], z1 + rise - 0.1);
            }
        } else {
            push_parapet_ring(
                &mut acc,
                &pts,
                &is_reflex,
                z1,
                0.48,
                0.06,
                parapet_col,
                trim_col,
                ParapetStyle::SolidCoping,
                primary_road_edge,
            );

            let slope_axis = drainage_slope_axis(&pts);
            let mut proj_min = f32::INFINITY;
            let mut proj_max = f32::NEG_INFINITY;
            for &p in &pts {
                let proj = p[0] * slope_axis.x + p[1] * slope_axis.y;
                proj_min = proj_min.min(proj);
                proj_max = proj_max.max(proj);
            }
            let span = (proj_max - proj_min).max(1e-3);
            let pitch = (span * 0.045).clamp(0.10, 0.36);

            let tris = triangulate_polygon(&pts);
            for (ti, &[i0, i1, i2]) in tris.iter().enumerate() {
                let p0 = pts[i0];
                let p1 = pts[i1];
                let p2 = pts[i2];
                if cross2(p0, p1, p2) <= 1e-6 {
                    continue;
                }
                let cx = (p0[0] + p1[0] + p2[0]) / 3.0;
                let cy = (p0[1] + p1[1] + p2[1]) / 3.0;
                if !point_in_poly_strict(cx, cy, &pts) {
                    continue;
                }
                let h_at_pt = |p: [f32; 2]| {
                    let t = ((p[0] * slope_axis.x + p[1] * slope_axis.y) - proj_min) / span;
                    z1 + 0.04 + t * pitch
                };
                let v0 = map_to_world(p0[0], p0[1], h_at_pt(p0));
                let v1 = map_to_world(p1[0], p1[1], h_at_pt(p1));
                let v2 = map_to_world(p2[0], p2[1], h_at_pt(p2));
                let mut nrm = (v1 - v0).cross(v2 - v0).normalize_or_zero();
                if nrm.y < 0.0 {
                    nrm = -nrm;
                }
                if nrm.length_squared() < 1e-6 || nrm.y <= 0.0 {
                    nrm = Vec3::Y;
                }
                let shade = 0.92 + hash2(ti as f32, s) * 0.12;
                let cc = shade_color(tin_roof_col, shade);
                acc.push_tri(
                    MaterialKind::Building,
                    v0,
                    v1,
                    v2,
                    nrm,
                    [p0[0] / 4.0, p0[1] / 4.0],
                    [p1[0] / 4.0, p1[1] / 4.0],
                    [p2[0] / 4.0, p2[1] / 4.0],
                    cc,
                );
                if let Some(audit) = roof_audit.as_deref_mut() {
                    audit.push(([v0, v1, v2], nrm));
                }
            }

            if matches!(lm, Some(LandmarkKind::Namghar)) {
                add_namghar_finial(&mut acc, interior_pt[0], interior_pt[1], z1 + 0.35);
            }
        }
    } else {
        // Flat RCC roof with guaranteed upward normal (0, 1, 0) via ear-clipping
        let slab_col = if archetype == BuildingArchetype::UnfinishedRcc {
            shade_color(raw_concrete_col, 0.95)
        } else {
            hex_rgb(
                SLAB_ROOFS[((hash2(s * 31.0, s2 * 7.0) * SLAB_ROOFS.len() as f32) as usize)
                    % SLAB_ROOFS.len()],
            )
        };
        let tris = triangulate_polygon(&pts);
        for [i0, i1, i2] in tris {
            let p0 = pts[i0];
            let p1 = pts[i1];
            let p2 = pts[i2];
            if cross2(p0, p1, p2) <= 1e-6 {
                continue;
            }
            let cx = (p0[0] + p1[0] + p2[0]) / 3.0;
            let cy = (p0[1] + p1[1] + p2[1]) / 3.0;
            if !point_in_poly_strict(cx, cy, &pts) {
                continue;
            }
            let v0 = map_to_world(p0[0], p0[1], z1);
            let v1 = map_to_world(p1[0], p1[1], z1);
            let v2 = map_to_world(p2[0], p2[1], z1);
            acc.push_tri(
                MaterialKind::Building,
                v0,
                v1,
                v2,
                Vec3::Y,
                [p0[0] / 7.0, p0[1] / 7.0],
                [p1[0] / 7.0, p1[1] / 7.0],
                [p2[0] / 7.0, p2[1] / 7.0],
                slab_col,
            );
            if let Some(audit) = roof_audit.as_deref_mut() {
                audit.push(([v0, v1, v2], Vec3::Y));
            }
        }

        // Varied parapet styles per archetype
        let (parapet_h, parapet_style) = match archetype {
            BuildingArchetype::UnfinishedRcc => (0.42, ParapetStyle::UnfinishedLow),
            BuildingArchetype::ZooRoadPlaza => (1.05, ParapetStyle::SolidCoping),
            BuildingArchetype::RccApartment | BuildingArchetype::BazaarMixedUse => {
                if s3 < 0.36 {
                    (0.92, ParapetStyle::SteppedCrest)
                } else if s3 < 0.68 {
                    (0.95, ParapetStyle::TwoToneBanded)
                } else {
                    (0.90, ParapetStyle::SolidCoping)
                }
            }
            _ => {
                if s3 < 0.45 {
                    (0.88, ParapetStyle::TwoToneBanded)
                } else {
                    (0.88, ParapetStyle::SolidCoping)
                }
            }
        };

        push_parapet_ring(
            &mut acc,
            &pts,
            &is_reflex,
            z1,
            parapet_h,
            0.07,
            parapet_col,
            trim_col,
            parapet_style,
            primary_road_edge,
        );

        // Archetype 5: Unfinished RCC short protruding concrete column stubs on the roof
        if archetype == BuildingArchetype::UnfinishedRcc {
            for i in 0..n {
                let p = pts[i];
                let q = pts[(i + 1) % n];
                let dx = q[0] - p[0];
                let dy = q[1] - p[1];
                let len = dx.hypot(dy);
                if len < 0.5 {
                    continue;
                }
                let u_dir = Vec2::new(dx / len, dy / len);
                let n_dir = Vec2::new(dy / len, -dx / len);
                let origin = Vec2::from_array(p);
                let stubs = ((len / 4.2).round() as usize).clamp(1, 4);
                for st in 0..stubs {
                    let su = (st as f32 + 0.5) / stubs as f32 * len;
                    acc.push_edge_box(
                        MaterialKind::Building,
                        origin,
                        u_dir,
                        n_dir,
                        su - 0.13,
                        su + 0.13,
                        -0.24,
                        0.02,
                        z1 + parapet_h,
                        z1 + parapet_h + 0.78,
                        raw_concrete_col,
                    );
                }
            }
        }

        // Rooftop structures (strictly inside footprint, omitted inside low sightline wedge)
        if detailed_tanks && !low_sight {
            match archetype {
                BuildingArchetype::ZooRoadPlaza => {
                    try_add_mechanical_penthouse(
                        &mut acc,
                        &pts,
                        roof_anchor,
                        building_angle,
                        z1,
                        trim_col,
                    );
                }
                BuildingArchetype::RccApartment | BuildingArchetype::BazaarMixedUse
                    if floors >= 3 =>
                {
                    let mumty_pt = if a > 75.0 {
                        try_add_rooftop_mumty(
                            &mut acc,
                            &pts,
                            roof_anchor,
                            building_angle,
                            z1,
                            wall_col,
                            trim_col,
                            s,
                            s2,
                        )
                    } else {
                        None
                    };
                    // Occasional rooftop terrace corrugated tin shed (~30% of apartments)
                    if archetype == BuildingArchetype::RccApartment && a > 120.0 && s4 > 0.70 {
                        try_add_terrace_tin_shed(
                            &mut acc,
                            &pts,
                            roof_anchor,
                            mumty_pt,
                            building_angle,
                            z1,
                            s,
                            s2,
                        );
                    }
                    // Grouped blue/black Sintex tanks on raised brick stand
                    if a > 45.0 && hash2(s * 19.0, s3 * 11.0) < 0.78 {
                        let tank_count = if a > 160.0 { 3 } else { 2 };
                        try_add_sintex_tanks_on_stand(
                            &mut acc,
                            &pts,
                            roof_anchor,
                            mumty_pt,
                            building_angle,
                            z1,
                            tank_count,
                            s,
                            s2,
                            s3,
                        );
                    }
                }
                BuildingArchetype::ResidentialRcc | BuildingArchetype::BazaarMixedUse => {
                    let mumty_pt = if a > 115.0 && s2 > 0.55 {
                        try_add_rooftop_mumty(
                            &mut acc,
                            &pts,
                            roof_anchor,
                            building_angle,
                            z1,
                            wall_col,
                            trim_col,
                            s,
                            s2,
                        )
                    } else {
                        None
                    };
                    if a > 35.0 && hash2(s * 19.0, s3 * 11.0) < 0.65 {
                        let tank_count = if a > 120.0 && s3 > 0.5 { 2 } else { 1 };
                        try_add_sintex_tanks_on_stand(
                            &mut acc,
                            &pts,
                            roof_anchor,
                            mumty_pt,
                            building_angle,
                            z1,
                            tank_count,
                            s,
                            s2,
                            s3,
                        );
                    }
                }
                _ => {}
            }
        }

        if matches!(lm, Some(LandmarkKind::Temple)) {
            let sh = (2.5 + a.sqrt() * 0.3).min(7.0);
            let sr = (a.sqrt() * 0.13).min(2.6);
            add_shikhara(&mut acc, roof_anchor[0], roof_anchor[1], z1, sh, sr);
        }
    }

    // =========================================================================
    // COMPOUND BOUNDARY WALLS (detached residential, area 45..320 m², non-commercial)
    // =========================================================================
    let mut has_compound_wall = false;
    if detailed_windows
        && matches!(
            archetype,
            BuildingArchetype::AssamTypeEkra
                | BuildingArchetype::ResidentialRcc
                | BuildingArchetype::RccApartment
                | BuildingArchetype::UnfinishedRcc
        )
        && (45.0..=320.0).contains(&a)
    {
        if let Some(re) = primary_road_edge {
            if edge_flags[re].road_facing {
                let is_brick_wall = archetype == BuildingArchetype::UnfinishedRcc
                    || (archetype == BuildingArchetype::AssamTypeEkra && s4 < 0.45);
                has_compound_wall = try_add_compound_wall(
                    &mut acc,
                    &mut segs,
                    geo,
                    &pts,
                    re,
                    wall_col,
                    trim_col,
                    is_brick_wall,
                );
            }
        }
    }

    Some((
        acc,
        segs,
        pts,
        base,
        is_tin,
        used_star_hip,
        archetype,
        has_compound_wall,
    ))
}

#[cfg(test)]
pub(crate) fn build_single_building_for_audit(
    geo: &GeoData,
    deck: DeckSpec,
    bi: usize,
    b: &Building,
    quality: QualityPreset,
) -> Option<SingleBuildingAudit> {
    let detailed_windows = quality != QualityPreset::Low;
    let detailed_tanks = quality != QualityPreset::Low;
    let mut roof_tris = Vec::new();
    let (acc, _segs, footprint, min_terrain_y, is_tin, used_star_hip, archetype, has_compound_wall) =
        build_single_building_inner(
            geo,
            deck,
            bi,
            b,
            detailed_windows,
            detailed_tanks,
            Some(&mut roof_tris),
        )?;
    Some(SingleBuildingAudit {
        acc,
        footprint,
        min_terrain_y,
        roof_tris,
        is_tin,
        used_star_hip,
        archetype,
        has_compound_wall,
    })
}

/// Build all valid footprints in `geo.buildings` in parallel using `rayon`.
pub fn build_buildings(
    geo: &GeoData,
    deck: DeckSpec,
    quality: QualityPreset,
) -> BuildingsBuildResult {
    let detailed_windows = quality != QualityPreset::Low;
    let detailed_tanks = quality != QualityPreset::Low;

    let per_bldg: Vec<(SectorAccumulator, Vec<(Vec2, Vec2)>, BuildingArchetype, bool)> = geo
        .buildings
        .par_iter()
        .enumerate()
        .filter_map(|(bi, b)| {
            let (acc, segs, _, _, _, _, arch, has_cw) = build_single_building_inner(
                geo,
                deck,
                bi,
                b,
                detailed_windows,
                detailed_tanks,
                None,
            )?;
            Some((acc, segs, arch, has_cw))
        })
        .collect();

    let mut geometry = SectorAccumulator::new();
    let mut colliders = Vec::with_capacity(per_bldg.len() * 5);
    let mut building_count = 0usize;
    let mut archetype_counts = ArchetypeCounts::default();
    for (acc, segs, arch, has_cw) in per_bldg {
        geometry.merge(acc);
        colliders.extend(segs);
        building_count += 1;
        archetype_counts.record(arch, has_cw);
    }

    BuildingsBuildResult {
        geometry,
        colliders,
        building_count,
        archetype_counts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn star_apex_accepts_convex_rectangle() {
        let rect = [[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]];
        assert!(is_star_apex([5.0, 3.0], &rect));
        let (star, interior) = find_interior_and_star_apex(&rect, [5.0, 3.0]);
        assert_eq!(star, Some([5.0, 3.0]));
        assert!(point_in_poly_strict(interior[0], interior[1], &rect));
    }

    #[test]
    fn star_apex_handles_concave_l_shape() {
        let l_poly = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 4.0],
            [4.0, 4.0],
            [4.0, 10.0],
            [0.0, 10.0],
        ];
        assert!(!is_star_apex([7.0, 7.0], &l_poly));
        assert!(is_star_apex([2.0, 2.0], &l_poly));

        let (star, interior) = find_interior_and_star_apex(&l_poly, [7.0, 7.0]);
        assert!(point_in_poly_strict(interior[0], interior[1], &l_poly));
        let apex = star.expect("L-shape has a non-empty star kernel near [2, 2]");
        assert!(is_star_apex(apex, &l_poly));
    }

    #[test]
    fn u_shape_courtyard_is_not_star_shaped_and_finds_interior_point() {
        let u_poly = [
            [0.0, 0.0],
            [12.0, 0.0],
            [12.0, 10.0],
            [9.0, 10.0],
            [9.0, 3.0],
            [3.0, 3.0],
            [3.0, 10.0],
            [0.0, 10.0],
        ];
        assert!(!point_in_poly_strict(6.0, 5.0, &u_poly));
        let (star, interior) = find_interior_and_star_apex(&u_poly, [6.0, 5.0]);
        assert!(star.is_none(), "deep U-shape should not be star-shaped");
        assert!(
            point_in_poly_strict(interior[0], interior[1], &u_poly),
            "interior point {:?} must lie strictly inside U-shape",
            interior
        );
    }

    #[test]
    fn balcony_projection_rejected_in_narrow_u_courtyard() {
        let u_poly = [
            [0.0, 0.0],
            [7.5, 0.0],
            [7.5, 10.0],
            [4.5, 10.0],
            [4.5, 3.0],
            [3.0, 3.0],
            [3.0, 10.0],
            [0.0, 10.0],
        ];
        let origin = Vec2::new(4.5, 10.0);
        let u_dir = Vec2::new(0.0, -1.0);
        let n_dir = Vec2::new(-1.0, 0.0);
        assert!(!edge_projection_clear(
            origin, u_dir, n_dir, 1.0, 6.0, 1.6, 3, &u_poly
        ));
        assert!(edge_projection_clear(
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, -1.0),
            1.0,
            6.5,
            0.95,
            0,
            &u_poly
        ));
    }
}
