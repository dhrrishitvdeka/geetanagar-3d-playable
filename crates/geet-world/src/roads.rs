use crate::mesh::{hex_rgb, polyline_normals, resample_polyline, shade_color, SectorAccumulator};
use crate::{InstanceBatch, InstanceKind, InstanceRaw, MaterialKind, QualityPreset};
use geet_data::{class_id, hash2, map_to_world, GeoData, Rng};
use glam::{Mat4, Quat, Vec2, Vec3};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const MED_H: f32 = 0.30;
const MAIN_ASPHALT_H: f32 = 0.06;
const CURB_STEP_H: f32 = 0.18;
const MAIN_FP_H: f32 = MAIN_ASPHALT_H + CURB_STEP_H; // +0.18 m curb above main asphalt
const MAIN_FP_W: f32 = 1.60;
const SB_HALF: f32 = 1.75;
const SB_H: f32 = 0.08;

/// Raised footpath / curb / precast nalla dimensions for roads with width >= 5.8 m.
const LANE_ASPHALT_H: f32 = 0.065;
const SIDEWALK_H: f32 = LANE_ASPHALT_H + CURB_STEP_H; // 0.245 m above terrain (+0.18 m curb)
const CURB_RISER_W: f32 = 0.06;
const CURB_CAP_W: f32 = 0.10;
const BORDER_STRIP_W: f32 = 0.18;
const DRAIN_LIP_W: f32 = 0.08;
const DRAIN_SLOT_W: f32 = 0.11;
const DRAIN_SLAB_W: f32 = 0.42;

/// Alpha material tag signaling world.wgsl to apply procedural interlocking paver-block shading.
const PAVER_MAT_TAG: f32 = 0.92;

#[inline]
fn with_paver_tag(mut c: [f32; 4]) -> [f32; 4] {
    c[3] = PAVER_MAT_TAG;
    c
}

#[inline]
fn footpath_width_for_road(w: f32) -> f32 {
    let t = ((w - 5.8) / (13.5 - 5.8)).clamp(0.0, 1.0);
    1.25 + t * (1.60 - 1.25)
}

fn is_major_commercial_corridor(road: &geet_data::Road, w: f32) -> bool {
    if w >= 10.0 {
        return true;
    }
    road.name
        .as_deref()
        .map(|n| {
            let l = n.to_ascii_lowercase();
            l.contains("mother teresa")
                || l.contains("zoo")
                || l.contains("baruah")
                || l.contains("hengerabari")
        })
        .unwrap_or(false)
}

#[derive(Clone, Debug)]
struct JunctionArm {
    dir: [f32; 2], // unit direction pointing away from junction center
    width: f32,
}

#[derive(Clone, Debug)]
struct JunctionNode {
    x: f32,
    y: f32,
    max_w: f32,
    radius: f32,
    arms: Vec<JunctionArm>,
}

struct JunctionIndex {
    nodes: Vec<JunctionNode>,
    cell: f32,
    grid: FxHashMap<(i32, i32), Vec<usize>>,
}

impl JunctionIndex {
    fn from_nodes(nodes: Vec<JunctionNode>) -> Self {
        let cell = 24.0f32;
        let mut grid: FxHashMap<(i32, i32), Vec<usize>> = FxHashMap::default();
        for (idx, n) in nodes.iter().enumerate() {
            let cx = (n.x / cell).floor() as i32;
            let cy = (n.y / cell).floor() as i32;
            grid.entry((cx, cy)).or_default().push(idx);
        }
        Self { nodes, cell, grid }
    }

    #[inline]
    fn inside_junction_pad(&self, x: f32, y: f32, margin: f32) -> bool {
        let cx = (x / self.cell).floor() as i32;
        let cy = (y / self.cell).floor() as i32;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(list) = self.grid.get(&(cx + dx, cy + dy)) {
                    for &idx in list {
                        let n = &self.nodes[idx];
                        let r = n.radius + margin;
                        let ddx = x - n.x;
                        let ddy = y - n.y;
                        if ddx * ddx + ddy * ddy <= r * r {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    #[inline]
    fn near_junction_center(&self, x: f32, y: f32, dist: f32) -> bool {
        let cx = (x / self.cell).floor() as i32;
        let cy = (y / self.cell).floor() as i32;
        let d2 = dist * dist;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(list) = self.grid.get(&(cx + dx, cy + dy)) {
                    for &idx in list {
                        let n = &self.nodes[idx];
                        let ddx = x - n.x;
                        let ddy = y - n.y;
                        if ddx * ddx + ddy * ddy < d2 {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

fn road_effective_width(road: &geet_data::Road) -> f32 {
    let is_rc = road.name.as_deref() == Some("Railway Colony Road");
    let is_flyover = road
        .name
        .as_deref()
        .map(|n| n.to_ascii_lowercase().contains("flyover"))
        .unwrap_or(false);
    if is_rc {
        7.0
    } else if is_flyover {
        12.5
    } else {
        road.w.clamp(2.4, 15.0)
    }
}

/// Detect road-graph junction nodes where 3+ road segments meet (snapped within ~4 m).
fn detect_junctions(geo: &GeoData) -> JunctionIndex {
    struct VertexSample {
        road_id: usize,
        x: f32,
        y: f32,
        width: f32,
        dirs: Vec<[f32; 2]>,
    }

    let mut samples: Vec<VertexSample> = Vec::with_capacity(geo.main_road.len() + geo.roads.len() * 6);

    let push_poly = |samples: &mut Vec<VertexSample>, road_id: usize, width: f32, pts: &[[f32; 2]]| {
        if pts.len() < 2 {
            return;
        }
        for i in 0..pts.len() {
            let p = pts[i];
            let mut dirs = Vec::with_capacity(2);
            if i > 0 {
                let dx = pts[i - 1][0] - p[0];
                let dy = pts[i - 1][1] - p[1];
                let l = dx.hypot(dy);
                if l > 0.2 {
                    dirs.push([dx / l, dy / l]);
                }
            }
            if i + 1 < pts.len() {
                let dx = pts[i + 1][0] - p[0];
                let dy = pts[i + 1][1] - p[1];
                let l = dx.hypot(dy);
                if l > 0.2 {
                    dirs.push([dx / l, dy / l]);
                }
            }
            if !dirs.is_empty() {
                samples.push(VertexSample {
                    road_id,
                    x: p[0],
                    y: p[1],
                    width,
                    dirs,
                });
            }
        }
    };

    // Main road (Mother Teresa Rd) as road_id 0
    let main_pts: Vec<[f32; 2]> = geo.main_road.iter().map(|p| [p[0], p[1]]).collect();
    push_poly(&mut samples, 0, 14.5, &main_pts);

    // All non-flyover roads in geo.roads
    for (idx, road) in geo.roads.iter().enumerate() {
        let is_flyover = road
            .name
            .as_deref()
            .map(|n| n.to_ascii_lowercase().contains("flyover"))
            .unwrap_or(false);
        if is_flyover || road.p.len() < 2 {
            continue;
        }
        let w = road_effective_width(road);
        push_poly(&mut samples, idx + 1, w, &road.p);
    }

    // Spatial hash grid with 4.0 m snap radius
    let snap = 4.0f32;
    let snap2 = snap * snap;
    let mut grid: FxHashMap<(i32, i32), Vec<usize>> = FxHashMap::default();
    for (i, s) in samples.iter().enumerate() {
        let gx = (s.x / snap).floor() as i32;
        let gy = (s.y / snap).floor() as i32;
        grid.entry((gx, gy)).or_default().push(i);
    }

    let mut visited = vec![false; samples.len()];
    let mut candidates: Vec<JunctionNode> = Vec::new();
    let cos_merge = (28.0f32).to_radians().cos();

    for i in 0..samples.len() {
        if visited[i] {
            continue;
        }
        visited[i] = true;
        let s0 = &samples[i];
        let gx = (s0.x / snap).floor() as i32;
        let gy = (s0.y / snap).floor() as i32;

        let mut cluster = vec![i];
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(bucket) = grid.get(&(gx + dx, gy + dy)) {
                    for &j in bucket {
                        if visited[j] {
                            continue;
                        }
                        let sj = &samples[j];
                        let ddx = sj.x - s0.x;
                        let ddy = sj.y - s0.y;
                        if ddx * ddx + ddy * ddy <= snap2 {
                            visited[j] = true;
                            cluster.push(j);
                        }
                    }
                }
            }
        }

        if cluster.len() < 2 {
            continue;
        }

        let mut roads_seen: FxHashSet<usize> = FxHashSet::default();
        let mut sx = 0.0f32;
        let mut sy = 0.0f32;
        let mut max_w = 0.0f32;
        let mut merged_arms: Vec<JunctionArm> = Vec::new();

        for &idx in &cluster {
            let s = &samples[idx];
            roads_seen.insert(s.road_id);
            sx += s.x;
            sy += s.y;
            max_w = max_w.max(s.width);
            for &dir in &s.dirs {
                let mut found = false;
                for arm in &mut merged_arms {
                    let dot = arm.dir[0] * dir[0] + arm.dir[1] * dir[1];
                    if dot >= cos_merge {
                        if s.width > arm.width {
                            arm.width = s.width;
                            arm.dir = dir;
                        }
                        found = true;
                        break;
                    }
                }
                if !found {
                    merged_arms.push(JunctionArm {
                        dir,
                        width: s.width,
                    });
                }
            }
        }

        if merged_arms.len() >= 3 && roads_seen.len() >= 2 {
            let inv = 1.0 / cluster.len() as f32;
            let cx = sx * inv;
            let cy = sy * inv;
            let radius = (max_w * 0.55 + 1.1).clamp(3.2, 9.2);
            candidates.push(JunctionNode {
                x: cx,
                y: cy,
                max_w,
                radius,
                arms: merged_arms,
            });
        }
    }

    // Prioritize wider major junctions and deduplicate overlapping pads
    candidates.sort_by(|a, b| {
        b.max_w
            .partial_cmp(&a.max_w)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.arms.len().cmp(&a.arms.len()))
    });

    let mut kept: Vec<JunctionNode> = Vec::new();
    for cand in candidates {
        let too_close = kept.iter().any(|k| {
            let min_sep = ((k.radius + cand.radius) * 0.92).max(9.5);
            (k.x - cand.x).hypot(k.y - cand.y) < min_sep
        });
        if !too_close {
            kept.push(cand);
        }
    }

    JunctionIndex::from_nodes(kept)
}

/// Push a flat terrain-conforming oriented quad in map space at height offset `h_off`.
#[allow(clippy::too_many_arguments)]
fn push_ground_quad(
    acc: &mut SectorAccumulator,
    geo: &GeoData,
    mat: MaterialKind,
    cx: f32,
    cy: f32,
    dir: [f32; 2],
    half_len: f32,
    half_wid: f32,
    h_off: f32,
    color: [f32; 4],
) {
    let perp = [-dir[1], dir[0]];
    let pt = |al: f32, lat: f32| -> Vec3 {
        let mx = cx + dir[0] * al + perp[0] * lat;
        let my = cy + dir[1] * al + perp[1] * lat;
        map_to_world(mx, my, geo.h_at(mx, my) + h_off)
    };
    let v0 = pt(-half_len, -half_wid);
    let v1 = pt(half_len, -half_wid);
    let v2 = pt(half_len, half_wid);
    let v3 = pt(-half_len, half_wid);
    let mut n = (v1 - v0).cross(v3 - v0).normalize_or_zero();
    if n.length_squared() < 1e-6 {
        n = Vec3::Y;
    } else if n.y < 0.0 {
        n = -n;
    }
    acc.push_quad(
        mat,
        v0,
        v1,
        v2,
        v3,
        n,
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        color,
    );
}

/// Build clean paved intersection apron pads, bevel skirts, white stop bars, zebra crosswalks,
/// and yellow-and-black striped concrete corner bollards near major intersections.
fn build_intersections(
    geo: &GeoData,
    junctions: &JunctionIndex,
    quality: QualityPreset,
) -> (SectorAccumulator, RoadStreetStats) {
    let mut acc = SectorAccumulator::new();
    let mut stats = RoadStreetStats::default();
    let segs = match quality {
        QualityPreset::High => 16usize,
        QualityPreset::Medium => 12usize,
        QualityPreset::Low => 10usize,
    };

    let major_asphalt = hex_rgb("#3e4147");
    let minor_asphalt = hex_rgb("#4f5257");
    let skirt_asphalt = hex_rgb("#45484d");
    let stripe_white = hex_rgb("#eceae2");

    for (ji, node) in junctions.nodes.iter().enumerate() {
        let is_major = node.max_w >= 7.0;
        let pad_h = if is_major { 0.082 } else { 0.078 };
        let skirt_h = 0.052;
        let pad_col = shade_color(
            if is_major { major_asphalt } else { minor_asphalt },
            0.96 + 0.06 * hash2(ji as f32, node.x * 0.1),
        );

        let center = map_to_world(node.x, node.y, geo.h_at(node.x, node.y) + pad_h);
        let r = node.radius;
        let r_out = r + 0.45;

        let mut inner_ring = Vec::with_capacity(segs);
        let mut outer_ring = Vec::with_capacity(segs);
        for k in 0..segs {
            let a = (k as f32 / segs as f32) * TAU;
            let ca = a.cos();
            let sa = a.sin();
            let ix = node.x + ca * r;
            let iy = node.y + sa * r;
            let ox = node.x + ca * r_out;
            let oy = node.y + sa * r_out;
            inner_ring.push(map_to_world(ix, iy, geo.h_at(ix, iy) + pad_h));
            outer_ring.push(map_to_world(ox, oy, geo.h_at(ox, oy) + skirt_h));
        }

        for k in 0..segs {
            let kn = (k + 1) % segs;
            let p0 = inner_ring[k];
            let p1 = inner_ring[kn];
            let mut n = (p0 - center).cross(p1 - center).normalize_or_zero();
            if n.length_squared() < 1e-6 {
                n = Vec3::Y;
            } else if n.y < 0.0 {
                n = -n;
            }
            acc.push_tri(
                MaterialKind::Road,
                center,
                p0,
                p1,
                n,
                [0.5, 0.5],
                [0.0, 0.0],
                [1.0, 0.0],
                pad_col,
            );

            // Subtle perimeter bevel skirt to blend cleanly into incoming road ribbons
            let q0 = outer_ring[k];
            let q1 = outer_ring[kn];
            let mut sn = (p1 - p0).cross(q0 - p0).normalize_or_zero();
            if sn.length_squared() < 1e-6 {
                sn = Vec3::Y;
            } else if sn.y < 0.0 {
                sn = -sn;
            }
            acc.push_quad(
                MaterialKind::Road,
                p0,
                p1,
                q1,
                q0,
                sn,
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                skirt_asphalt,
            );
        }

        // Subtle white stop bars & zebra crosswalk stripes on major junctions (width >= 7.0 m)
        if is_major {
            for arm in &node.arms {
                if arm.width < 5.0 {
                    continue;
                }
                let d = arm.dir;
                let perp = [-d[1], d[0]];
                let arm_hw = (arm.width * 0.5).clamp(2.5, 7.2);
                let span = (arm_hw - 0.55).max(1.2);

                // Zebra crosswalk set back just outside the apron pad
                let cross_dist = r + 1.35;
                let cx = node.x + d[0] * cross_dist;
                let cy = node.y + d[1] * cross_dist;
                let stripe_pitch = 0.92f32;
                let half_count = ((span / stripe_pitch).floor() as i32).clamp(1, 6);
                for s in -half_count..=half_count {
                    let lat = s as f32 * stripe_pitch;
                    let sx = cx + perp[0] * lat;
                    let sy = cy + perp[1] * lat;
                    push_ground_quad(
                        &mut acc,
                        geo,
                        MaterialKind::Road,
                        sx,
                        sy,
                        d,
                        1.15,
                        0.21,
                        0.096,
                        stripe_white,
                    );
                }

                // Subtle white stop bar behind the zebra crosswalk
                let stop_dist = r + 3.05;
                let bx = node.x + d[0] * stop_dist;
                let by = node.y + d[1] * stop_dist;
                push_ground_quad(
                    &mut acc,
                    geo,
                    MaterialKind::Road,
                    bx,
                    by,
                    d,
                    0.20,
                    span,
                    0.095,
                    stripe_white,
                );
            }

            // Yellow-and-black striped concrete corner bollards flanking major intersection corners
            let bollard_yellow = hex_rgb("#e8b824");
            let bollard_black = hex_rgb("#202328");
            let mut placed_bollards: Vec<[f32; 2]> = Vec::new();
            for (ai, arm) in node.arms.iter().enumerate() {
                if arm.width < 5.8 {
                    continue;
                }
                let d = arm.dir;
                let perp = [-d[1], d[0]];
                let arm_hw = (arm.width * 0.5).clamp(2.9, 7.2);
                let dist_out = r + 0.85;
                for side in [-1.0f32, 1.0f32] {
                    let bx = node.x + d[0] * dist_out + perp[0] * side * (arm_hw + 0.45);
                    let by = node.y + d[1] * dist_out + perp[1] * side * (arm_hw + 0.45);
                    let cls = geo.cls_at(bx, by);
                    if cls == class_id::BUILDING || cls == class_id::SHOP || cls == class_id::FIELD
                    {
                        continue;
                    }
                    // Ensure bollard does not encroach on any other arm's carriageway
                    let mut in_other_lane = false;
                    for (oj, other) in node.arms.iter().enumerate() {
                        if oj == ai {
                            continue;
                        }
                        let rx = bx - node.x;
                        let ry = by - node.y;
                        let proj = rx * other.dir[0] + ry * other.dir[1];
                        let lat = (rx * (-other.dir[1]) + ry * other.dir[0]).abs();
                        let other_hw = (other.width * 0.5).clamp(2.0, 7.2);
                        if proj > -0.5 && proj < r + 4.5 && lat < other_hw + 0.25 {
                            in_other_lane = true;
                            break;
                        }
                    }
                    if in_other_lane {
                        continue;
                    }
                    if placed_bollards
                        .iter()
                        .any(|p| (p[0] - bx).hypot(p[1] - by) < 1.35)
                    {
                        continue;
                    }
                    placed_bollards.push([bx, by]);
                    let g = geo.h_at(bx, by) + 0.08;
                    let band_h = 0.21f32;
                    for b in 0..4usize {
                        let z0 = g + b as f32 * band_h;
                        let z1 = z0 + band_h;
                        let col = if b % 2 == 0 {
                            bollard_yellow
                        } else {
                            bollard_black
                        };
                        acc.push_cylinder_map(
                            MaterialKind::Building,
                            bx,
                            by,
                            z0,
                            z1,
                            0.105,
                            0.105,
                            8,
                            col,
                        );
                    }
                    acc.push_cylinder_map(
                        MaterialKind::Building,
                        bx,
                        by,
                        g + 4.0 * band_h,
                        g + 4.0 * band_h + 0.05,
                        0.105,
                        0.072,
                        8,
                        bollard_black,
                    );
                    stats.corner_bollards += 1;
                }
            }
        }
    }

    (acc, stats)
}

fn resample_main_road(geo: &GeoData, step: f32) -> Vec<[f32; 3]> {
    let pts = &geo.main_road;
    if pts.len() < 2 {
        return pts.clone();
    }
    let mut out = vec![pts[0]];
    for i in 1..pts.len() {
        let a = pts[i - 1];
        let b = pts[i];
        let d = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = ((d / step).round() as usize).max(1);
        for k in 1..=n {
            let t = k as f32 / n as f32;
            out.push([
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]);
        }
    }
    out
}

pub fn med_half(geo: &GeoData, x: f32) -> f32 {
    let rm = &geo.road_features.median;
    if x < rm.start_x || x > rm.end_x {
        return 0.0;
    }
    if x < rm.start_x + 5.0 {
        let t = ((x - rm.start_x) / 5.0).clamp(0.0, 1.0);
        return 0.45 + (rm.wide_half_m - 0.45) * t;
    }
    if x < rm.wide_to_x {
        return rm.wide_half_m;
    }
    let t = ((x - rm.wide_to_x) / 40.0).clamp(0.0, 1.0);
    rm.wide_half_m + (rm.narrow_half_m - rm.wide_half_m) * t
}

fn in_med_gap(geo: &GeoData, x: f32) -> bool {
    geo.road_features
        .crossings
        .iter()
        .any(|c| (x - c.x).abs() < 1.6)
}

pub fn asph_half(geo: &GeoData, p: [f32; 3]) -> f32 {
    let hw = (p[2] * 0.5).clamp(9.0, 13.5);
    let m = med_half(geo, p[0]);
    if m <= 0.0 {
        (hw - 1.2).min(5.8) + (1.6 - (p[0] + 497.0).abs() / 12.0).max(0.0)
    } else {
        (m + 8.5).min(hw - 2.0)
    }
}

fn push_road_strip(
    acc: &mut SectorAccumulator,
    geo: &GeoData,
    mat: MaterialKind,
    pts: &[[f32; 2]],
    nrm: &[[f32; 2]],
    off_a: impl Fn(usize) -> f32,
    off_b: impl Fn(usize) -> f32,
    h_a: impl Fn(usize) -> f32,
    h_b: impl Fn(usize) -> f32,
    uv_scale: f32,
    color_fn: impl Fn(usize) -> [f32; 4],
) {
    if pts.len() < 2 {
        return;
    }
    let mut dist = 0.0f32;
    for i in 0..pts.len() - 1 {
        let p0 = pts[i];
        let p1 = pts[i + 1];
        let n0 = nrm[i];
        let n1 = nrm[i + 1];
        let seg_len = (p1[0] - p0[0]).hypot(p1[1] - p0[1]);
        if seg_len < 1e-4 {
            continue;
        }

        let oa0 = off_a(i);
        let ob0 = off_b(i);
        let oa1 = off_a(i + 1);
        let ob1 = off_b(i + 1);

        let a0x = p0[0] + n0[0] * oa0;
        let a0y = p0[1] + n0[1] * oa0;
        let b0x = p0[0] + n0[0] * ob0;
        let b0y = p0[1] + n0[1] * ob0;

        let a1x = p1[0] + n1[0] * oa1;
        let a1y = p1[1] + n1[1] * oa1;
        let b1x = p1[0] + n1[0] * ob1;
        let b1y = p1[1] + n1[1] * ob1;

        let za0 = geo.h_at(a0x, a0y) + h_a(i);
        let zb0 = geo.h_at(b0x, b0y) + h_b(i);
        let za1 = geo.h_at(a1x, a1y) + h_a(i + 1);
        let zb1 = geo.h_at(b1x, b1y) + h_b(i + 1);

        let v0 = map_to_world(a0x, a0y, za0);
        let v1 = map_to_world(b0x, b0y, zb0);
        let v2 = map_to_world(b1x, b1y, zb1);
        let v3 = map_to_world(a1x, a1y, za1);

        let mut normal = (v1 - v0).cross(v3 - v0).normalize_or_zero();
        if normal.length_squared() < 1e-6 {
            normal = Vec3::Y;
        } else if (oa0 - ob0).abs() > 0.05 && normal.y < 0.0 {
            normal = -normal;
        }

        let u0 = dist / uv_scale;
        let u1 = (dist + seg_len) / uv_scale;
        dist += seg_len;
        let col = color_fn(i);
        acc.push_quad(
            mat,
            v0,
            v1,
            v2,
            v3,
            normal,
            [[u0, 0.0], [u0, 1.0], [u1, 1.0], [u1, 0.0]],
            col,
        );
    }
}

/// Push a precast concrete roadside stormwater drain (`nalla`) cover slab with a recessed
/// dark drainage slot strip along `[p0, p1]` starting at lateral offset `side * base_off`.
#[allow(clippy::too_many_arguments)]
fn push_nalla_segment(
    acc: &mut SectorAccumulator,
    geo: &GeoData,
    sub2: &[[f32; 2]],
    subn: &[[f32; 2]],
    side: f32,
    base_off0: f32,
    base_off1: f32,
    seg_idx: usize,
) -> bool {
    let mid_off = 0.5 * (base_off0 + base_off1) + DRAIN_LIP_W + DRAIN_SLOT_W + DRAIN_SLAB_W * 0.5;
    let mx = 0.5 * (sub2[0][0] + sub2[1][0]) + 0.5 * (subn[0][0] + subn[1][0]) * side * mid_off;
    let my = 0.5 * (sub2[0][1] + sub2[1][1]) + 0.5 * (subn[0][1] + subn[1][1]) * side * mid_off;
    let c = geo.cls_at(mx, my);
    if c == class_id::BUILDING || c == class_id::SHOP || c == class_id::FIELD {
        return false;
    }

    let lip_col = hex_rgb("#969187");
    let slot_col = hex_rgb("#1e2126");
    let slab_col = shade_color(
        hex_rgb("#a5a096"),
        0.94 + 0.10 * hash2(seg_idx as f32, side * 3.1),
    );
    let skirt_col = hex_rgb("#7e796f");

    let o = |k: usize, add: f32| side * (if k == 0 { base_off0 } else { base_off1 } + add);

    // Inner concrete drain wall lip
    push_road_strip(
        acc,
        geo,
        MaterialKind::Road,
        sub2,
        subn,
        |k| o(k, 0.0),
        |k| o(k, DRAIN_LIP_W),
        |_| 0.13,
        |_| 0.13,
        2.0,
        |_| lip_col,
    );
    // Recessed dark drainage slot strip between footpath and precast cover slab
    push_road_strip(
        acc,
        geo,
        MaterialKind::Road,
        sub2,
        subn,
        |k| o(k, DRAIN_LIP_W),
        |k| o(k, DRAIN_LIP_W + DRAIN_SLOT_W),
        |_| 0.035,
        |_| 0.035,
        2.0,
        |_| slot_col,
    );
    // Precast concrete nalla cover slab
    push_road_strip(
        acc,
        geo,
        MaterialKind::Road,
        sub2,
        subn,
        |k| o(k, DRAIN_LIP_W + DRAIN_SLOT_W),
        |k| o(k, DRAIN_LIP_W + DRAIN_SLOT_W + DRAIN_SLAB_W),
        |_| 0.13,
        |_| 0.13,
        2.0,
        |_| slab_col,
    );
    // Outer coping skirt down to terrain
    push_road_strip(
        acc,
        geo,
        MaterialKind::Road,
        sub2,
        subn,
        |k| o(k, DRAIN_LIP_W + DRAIN_SLOT_W + DRAIN_SLAB_W),
        |k| o(k, DRAIN_LIP_W + DRAIN_SLOT_W + DRAIN_SLAB_W + 0.08),
        |_| 0.13,
        |_| 0.015,
        2.0,
        |_| skirt_col,
    );
    true
}

/// Push an Indian / Guwahati raised interlocking paver footpath segment (+0.18 m curb)
/// with alternating painted kerb stones, a terracotta border strip, and checkered paver bands.
#[allow(clippy::too_many_arguments)]
fn push_footpath_segment(
    acc: &mut SectorAccumulator,
    geo: &GeoData,
    sub2: &[[f32; 2]],
    subn: &[[f32; 2]],
    side: f32,
    o0: f32,
    o1: f32,
    fp_w: f32,
    asphalt_h: f32,
    fp_h: f32,
    seg_idx: usize,
    road_seed: f32,
    is_major_corridor: bool,
    black_white_kerb: bool,
) {
    let kerb_col = if black_white_kerb {
        if seg_idx % 2 == 0 {
            hex_rgb("#eceae2")
        } else {
            hex_rgb("#222528")
        }
    } else if seg_idx % 2 == 0 {
        hex_rgb("#e6b622")
    } else {
        hex_rgb("#23262a")
    };

    let border_col = with_paver_tag(shade_color(
        hex_rgb("#a84c38"),
        0.96 + 0.07 * hash2(seg_idx as f32, road_seed),
    ));

    let (paver_a, paver_b) = if is_major_corridor {
        // Guwahati commercial corridor signature: yellow-ochre and charcoal-grey checkered blocks
        (hex_rgb("#d8a838"), hex_rgb("#4a4d52"))
    } else {
        // Secondary roads: terracotta-red and concrete-grey interlocking pavers
        (hex_rgb("#b55942"), hex_rgb("#9e9a91"))
    };

    let shade = 0.96 + 0.07 * hash2(seg_idx as f32 * 1.3, road_seed);
    let band1_col = with_paver_tag(shade_color(
        if seg_idx % 2 == 0 { paver_a } else { paver_b },
        shade,
    ));
    let band2_col = with_paver_tag(shade_color(
        if seg_idx % 2 == 0 { paver_b } else { paver_a },
        shade,
    ));
    let foot_outer = hex_rgb("#8f8a80");

    let off = |k: usize, add: f32| side * (if k == 0 { o0 } else { o1 } + add);
    let inner_start = CURB_RISER_W + CURB_CAP_W + BORDER_STRIP_W;
    let outer_end = CURB_RISER_W + fp_w;
    let mid_band = 0.5 * (inner_start + outer_end);

    // 1. Road-facing vertical painted kerb riser (+0.18 m step)
    push_road_strip(
        acc,
        geo,
        MaterialKind::Road,
        sub2,
        subn,
        |k| off(k, 0.0),
        |k| off(k, CURB_RISER_W),
        |_| asphalt_h - 0.01,
        |_| fp_h,
        2.0,
        |_| kerb_col,
    );
    // 2. Painted kerb top cap stone
    push_road_strip(
        acc,
        geo,
        MaterialKind::Road,
        sub2,
        subn,
        |k| off(k, CURB_RISER_W),
        |k| off(k, CURB_RISER_W + CURB_CAP_W),
        |_| fp_h,
        |_| fp_h,
        2.0,
        |_| kerb_col,
    );
    // 3. Subtle terracotta/red border strip along the outer curb edge
    push_road_strip(
        acc,
        geo,
        MaterialKind::Road,
        sub2,
        subn,
        |k| off(k, CURB_RISER_W + CURB_CAP_W),
        |k| off(k, inner_start),
        |_| fp_h,
        |_| fp_h,
        2.0,
        |_| border_col,
    );
    // 4. Checkered interlocking paver block bands (inner & outer half of footpath)
    push_road_strip(
        acc,
        geo,
        MaterialKind::Road,
        sub2,
        subn,
        |k| off(k, inner_start),
        |k| off(k, mid_band),
        |_| fp_h,
        |_| fp_h,
        2.0,
        |_| band1_col,
    );
    push_road_strip(
        acc,
        geo,
        MaterialKind::Road,
        sub2,
        subn,
        |k| off(k, mid_band),
        |k| off(k, outer_end),
        |_| fp_h,
        |_| fp_h,
        2.0,
        |_| band2_col,
    );
    // 5. Outer footpath vertical skirt down to ground / nalla lip
    push_road_strip(
        acc,
        geo,
        MaterialKind::Road,
        sub2,
        subn,
        |k| off(k, outer_end),
        |k| off(k, outer_end + 0.06),
        |_| fp_h,
        |_| 0.03,
        2.0,
        |_| foot_outer,
    );
}

/// Push GMC-style painted tubular steel pedestrian guardrails (posts every 2.4 m, dual rails at
/// 0.45 m & 0.95 m), automatically gapped within 10 m of any junction and every ~18 m for entryways.
#[allow(clippy::too_many_arguments)]
fn push_guardrails_for_side(
    acc: &mut SectorAccumulator,
    geo: &GeoData,
    junctions: &JunctionIndex,
    pts: &[[f32; 2]],
    nrm: &[[f32; 2]],
    side: f32,
    fp_h: f32,
    rail_offset: impl Fn(usize, f32) -> f32,
    segment_allowed: impl Fn(usize, f32, f32) -> bool,
    stats: &mut RoadStreetStats,
) {
    if pts.len() < 2 {
        return;
    }
    let gmc_blue = hex_rgb("#1d5ea8");
    let gmc_white = hex_rgb("#e4e8ee");
    let gmc_silver = hex_rgb("#cfd6de");
    let post_pitch = 2.4f32;

    let mut samples: Vec<([f32; 2], f32, bool)> = Vec::new();
    let mut arc = 0.0f32;
    let mut next_sample = 1.2f32;

    for i in 0..pts.len() - 1 {
        let a = pts[i];
        let b = pts[i + 1];
        let seg_len = (b[0] - a[0]).hypot(b[1] - a[1]);
        if seg_len < 1e-4 {
            continue;
        }
        while next_sample <= arc + seg_len {
            let t = ((next_sample - arc) / seg_len).clamp(0.0, 1.0);
            let cx = a[0] + (b[0] - a[0]) * t;
            let cy = a[1] + (b[1] - a[1]) * t;
            let nx = nrm[i][0] + (nrm[i + 1][0] - nrm[i][0]) * t;
            let ny = nrm[i][1] + (nrm[i + 1][1] - nrm[i][1]) * t;
            let nl = nx.hypot(ny).max(1e-4);
            let off = rail_offset(i, t);
            let px = cx + (nx / nl) * side * off;
            let py = cy + (ny / nl) * side * off;

            let in_entry_gap = (next_sample % 18.0) >= 15.2;
            let cls = geo.cls_at(px, py);
            let ok = !in_entry_gap
                && segment_allowed(i, px, py)
                && cls != class_id::BUILDING
                && cls != class_id::SHOP
                && cls != class_id::FIELD
                && !junctions.near_junction_center(px, py, 10.0)
                && !junctions.inside_junction_pad(px, py, 1.8);

            samples.push(([px, py], next_sample, ok));
            next_sample += post_pitch;
        }
        arc += seg_len;
    }

    for k in 0..samples.len() {
        let (p, _, ok) = samples[k];
        if !ok {
            continue;
        }
        let g = geo.h_at(p[0], p[1]) + fp_h;
        // GMC blue lower post + crisp white/silver upper band
        acc.push_box_map(
            MaterialKind::Building,
            p[0],
            p[1],
            g,
            g + 0.72,
            0.055,
            0.055,
            gmc_blue,
        );
        acc.push_box_map(
            MaterialKind::Building,
            p[0],
            p[1],
            g + 0.72,
            g + 1.02,
            0.055,
            0.055,
            gmc_white,
        );
        stats.guardrail_posts += 1;

        if k > 0 && samples[k - 1].2 {
            let prev = samples[k - 1].0;
            let dx = p[0] - prev[0];
            let dy = p[1] - prev[1];
            let span = dx.hypot(dy);
            if span >= 0.4 && span <= 3.2 {
                let mx = 0.5 * (prev[0] + p[0]);
                let my = 0.5 * (prev[1] + p[1]);
                if !junctions.near_junction_center(mx, my, 10.0) {
                    let mg = geo.h_at(mx, my) + fp_h;
                    let ang = dy.atan2(dx);
                    // Lower horizontal rail at 0.45 m
                    acc.push_oriented_box_map(
                        MaterialKind::Building,
                        mx,
                        my,
                        mg + 0.43,
                        mg + 0.475,
                        span,
                        0.045,
                        ang,
                        gmc_silver,
                    );
                    // Upper horizontal rail at 0.95 m
                    acc.push_oriented_box_map(
                        MaterialKind::Building,
                        mx,
                        my,
                        mg + 0.93,
                        mg + 0.975,
                        span,
                        0.048,
                        ang,
                        gmc_blue,
                    );
                    stats.guardrail_bays += 1;
                }
            }
        }
    }
}

/// Push a small roadside Indian sah (tea) / tamul-pan stall with tarpaulin or umbrella shade
/// and tiny colored plastic stools.
fn push_street_stall(
    acc: &mut SectorAccumulator,
    geo: &GeoData,
    cx: f32,
    cy: f32,
    ang: f32,
    variant: usize,
) {
    let g = geo.h_at(cx, cy);
    let ca = ang.cos();
    let sa = ang.sin();
    let tx = ca;
    let ty = sa;
    let nx = -sa;
    let ny = ca;

    let counter_col = match variant % 3 {
        0 => hex_rgb("#7c5234"),
        1 => hex_rgb("#2e6e72"),
        _ => hex_rgb("#8a5e3c"),
    };
    let top_col = hex_rgb("#b89c78");
    let glass_col = [0.22, 0.32, 0.38, 0.60];
    let pole_col = hex_rgb("#545a62");
    let kettle_col = hex_rgb("#c2c8ce");

    // Main counter / table
    acc.push_oriented_box_map(
        MaterialKind::Building,
        cx,
        cy,
        g,
        g + 0.84,
        1.28,
        0.66,
        ang,
        counter_col,
    );
    acc.push_oriented_box_map(
        MaterialKind::Building,
        cx,
        cy,
        g + 0.84,
        g + 0.89,
        1.34,
        0.72,
        ang,
        top_col,
    );

    // Small glass tamul-pan / biscuit display case on one end of the counter
    let dx_case = cx + tx * 0.32;
    let dy_case = cy + ty * 0.32;
    acc.push_oriented_box_map(
        MaterialKind::Building,
        dx_case,
        dy_case,
        g + 0.89,
        g + 1.24,
        0.50,
        0.34,
        ang,
        glass_col,
    );
    acc.push_oriented_box_map(
        MaterialKind::Building,
        dx_case,
        dy_case,
        g + 1.24,
        g + 1.28,
        0.52,
        0.36,
        ang,
        counter_col,
    );

    // Small steel sah kettle on the other end
    let kx = cx - tx * 0.34;
    let ky = cy - ty * 0.34;
    acc.push_cylinder_map(
        MaterialKind::Building,
        kx,
        ky,
        g + 0.89,
        g + 1.09,
        0.095,
        0.075,
        6,
        kettle_col,
    );

    // Overhead tarpaulin canopy or colorful roadside umbrella
    if variant % 2 == 0 {
        let tarp_col = if (variant / 2) % 2 == 0 {
            hex_rgb("#1e5fa8") // classic blue Indian roadside tarpaulin
        } else {
            hex_rgb("#d66a22") // saffron-orange tarpaulin
        };
        for &lu in &[-0.78f32, 0.78f32] {
            for &lv in &[-0.52f32, 0.52f32] {
                let px = cx + tx * lu + nx * lv;
                let py = cy + ty * lu + ny * lv;
                let pg = geo.h_at(px, py);
                acc.push_box_map(
                    MaterialKind::Building,
                    px,
                    py,
                    pg,
                    g + 2.15,
                    0.045,
                    0.045,
                    pole_col,
                );
            }
        }
        acc.push_oriented_box_map(
            MaterialKind::Building,
            cx,
            cy,
            g + 2.12,
            g + 2.20,
            1.85,
            1.32,
            ang,
            tarp_col,
        );
    } else {
        let umb_col = match (variant / 2) % 3 {
            0 => hex_rgb("#c4322b"),
            1 => hex_rgb("#e0a424"),
            _ => hex_rgb("#2362a8"),
        };
        let ux = cx - nx * 0.12;
        let uy = cy - ny * 0.12;
        acc.push_cylinder_map(
            MaterialKind::Building,
            ux,
            uy,
            g,
            g + 2.22,
            0.032,
            0.028,
            6,
            pole_col,
        );
        acc.push_cylinder_map(
            MaterialKind::Building,
            ux,
            uy,
            g + 1.94,
            g + 2.30,
            1.05,
            0.08,
            8,
            umb_col,
        );
    }

    // 2-3 tiny colored plastic stools beside the stall
    let stool_cols = [hex_rgb("#cc2e2e"), hex_rgb("#2464b8"), hex_rgb("#2d8a4e")];
    let stool_offsets: &[(f32, f32)] = if variant % 3 == 0 {
        &[(-0.92, 0.12), (-0.96, -0.34), (0.94, 0.05)]
    } else {
        &[(-0.90, 0.08), (0.92, -0.06)]
    };
    for (si, &(lu, lv)) in stool_offsets.iter().enumerate() {
        let sx = cx + tx * lu + nx * lv;
        let sy = cy + ty * lu + ny * lv;
        let sg = geo.h_at(sx, sy);
        let col = stool_cols[(variant + si) % stool_cols.len()];
        acc.push_box_map(
            MaterialKind::Building,
            sx,
            sy,
            sg + 0.34,
            sg + 0.40,
            0.29,
            0.29,
            col,
        );
        acc.push_box_map(
            MaterialKind::Building,
            sx,
            sy,
            sg,
            sg + 0.34,
            0.23,
            0.23,
            shade_color(col, 0.86),
        );
    }
}

/// Push a blue or green GMC municipal roadside dustbin on a short steel stand.
fn push_gmc_dustbin(acc: &mut SectorAccumulator, geo: &GeoData, cx: f32, cy: f32, is_green: bool) {
    let g = geo.h_at(cx, cy);
    let bin_col = if is_green {
        hex_rgb("#2b8a42")
    } else {
        hex_rgb("#1f66b2")
    };
    let lid_col = shade_color(bin_col, 0.82);
    let stand_col = hex_rgb("#3a3e44");
    let hole_col = hex_rgb("#1c1f24");

    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        g,
        g + 0.22,
        0.045,
        0.045,
        6,
        stand_col,
    );
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        g + 0.16,
        g + 0.78,
        0.16,
        0.20,
        8,
        bin_col,
    );
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        g + 0.78,
        g + 0.86,
        0.21,
        0.19,
        8,
        lid_col,
    );
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        g + 0.86,
        g + 0.88,
        0.12,
        0.12,
        6,
        hole_col,
    );
}

/// Push dashed white lane divider stripes along a polyline at lateral offset `offset_fn`.
#[allow(clippy::too_many_arguments)]
fn push_dashed_lane_line(
    acc: &mut SectorAccumulator,
    geo: &GeoData,
    junctions: &JunctionIndex,
    pts: &[[f32; 2]],
    nrm: &[[f32; 2]],
    h_off: f32,
    offset_fn: impl Fn(usize, f32) -> f32,
    allow_fn: impl Fn(usize, f32, f32) -> bool,
    stats: &mut RoadStreetStats,
) {
    if pts.len() < 2 {
        return;
    }
    let white = hex_rgb("#eceae2");
    let dash_len = 3.0f32;
    let cycle = 7.5f32;
    let mut arc = 0.0f32;
    let mut cursor = 1.5f32;

    for i in 0..pts.len() - 1 {
        let a = pts[i];
        let b = pts[i + 1];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let seg_len = dx.hypot(dy);
        if seg_len < 1e-4 {
            continue;
        }
        let dir = [dx / seg_len, dy / seg_len];
        while cursor <= arc + seg_len {
            let t = ((cursor - arc) / seg_len).clamp(0.0, 1.0);
            let cx = a[0] + dx * t;
            let cy = a[1] + dy * t;
            let nx = nrm[i][0] + (nrm[i + 1][0] - nrm[i][0]) * t;
            let ny = nrm[i][1] + (nrm[i + 1][1] - nrm[i][1]) * t;
            let nl = nx.hypot(ny).max(1e-4);
            let off = offset_fn(i, t);
            let sx = cx + (nx / nl) * off;
            let sy = cy + (ny / nl) * off;
            if allow_fn(i, sx, sy) && !junctions.inside_junction_pad(sx, sy, 1.5) {
                push_ground_quad(
                    acc,
                    geo,
                    MaterialKind::Road,
                    sx,
                    sy,
                    dir,
                    dash_len * 0.5,
                    0.06,
                    h_off,
                    white,
                );
                stats.lane_marking_segments += 1;
            }
            cursor += cycle;
        }
        arc += seg_len;
    }
}

/// Push a solid 3D stone/concrete hillside retaining wall segment along `[p0, p1]`
/// between lateral offsets `side * inner_off` and `side * (inner_off + thickness)`,
/// spanning from `z_bot` up to `z_top` at both endpoints.
#[allow(clippy::too_many_arguments)]
fn push_retaining_wall_segment(
    acc: &mut SectorAccumulator,
    p0: [f32; 2],
    p1: [f32; 2],
    n0: [f32; 2],
    n1: [f32; 2],
    side: f32,
    inner_off: f32,
    thickness: f32,
    z_bot0: f32,
    z_top0: f32,
    z_bot1: f32,
    z_top1: f32,
    wall_col: [f32; 4],
    cap_col: [f32; 4],
) {
    if (z_top0 - z_bot0) < 0.25 && (z_top1 - z_bot1) < 0.25 {
        return;
    }
    let outer_off = inner_off + thickness;
    let i0x = p0[0] + n0[0] * side * inner_off;
    let i0y = p0[1] + n0[1] * side * inner_off;
    let o0x = p0[0] + n0[0] * side * outer_off;
    let o0y = p0[1] + n0[1] * side * outer_off;

    let i1x = p1[0] + n1[0] * side * inner_off;
    let i1y = p1[1] + n1[1] * side * inner_off;
    let o1x = p1[0] + n1[0] * side * outer_off;
    let o1y = p1[1] + n1[1] * side * outer_off;

    // Slight batter (outward flare at base) for realistic masonry retaining wall
    let batter = 0.22;
    let ob0x = p0[0] + n0[0] * side * (outer_off + batter);
    let ob0y = p0[1] + n0[1] * side * (outer_off + batter);
    let ob1x = p1[0] + n1[0] * side * (outer_off + batter);
    let ob1y = p1[1] + n1[1] * side * (outer_off + batter);

    let it0 = map_to_world(i0x, i0y, z_top0);
    let it1 = map_to_world(i1x, i1y, z_top1);
    let ot0 = map_to_world(o0x, o0y, z_top0);
    let ot1 = map_to_world(o1x, o1y, z_top1);

    let ib0 = map_to_world(i0x, i0y, z_bot0);
    let ib1 = map_to_world(i1x, i1y, z_bot1);
    let ob0 = map_to_world(ob0x, ob0y, z_bot0);
    let ob1 = map_to_world(ob1x, ob1y, z_bot1);

    let avg_nx = 0.5 * (n0[0] + n1[0]) * side;
    let avg_ny = 0.5 * (n0[1] + n1[1]) * side;
    let out_n = Vec3::new(avg_nx, 0.12, -avg_ny).normalize_or_zero();
    let out_n = if out_n.length_squared() < 1e-6 {
        Vec3::X
    } else {
        out_n
    };
    let in_n = Vec3::new(-avg_nx, 0.0, avg_ny).normalize_or_zero();
    let in_n = if in_n.length_squared() < 1e-6 {
        Vec3::NEG_X
    } else {
        in_n
    };

    let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

    // Outer battered stone/concrete face
    acc.push_quad(
        MaterialKind::Building,
        ob0,
        ob1,
        ot1,
        ot0,
        out_n,
        uvs,
        wall_col,
    );
    // Inner road-facing parapet / wall face
    acc.push_quad(
        MaterialKind::Building,
        ib0,
        it0,
        it1,
        ib1,
        in_n,
        uvs,
        wall_col,
    );
    // Top concrete coping cap
    acc.push_quad(
        MaterialKind::Building,
        it0,
        ot0,
        ot1,
        it1,
        Vec3::Y,
        uvs,
        cap_col,
    );
}

#[derive(Debug, Default, Clone, Copy)]
pub struct RoadStreetStats {
    pub footpath_segments: usize,
    pub nalla_segments: usize,
    pub guardrail_bays: usize,
    pub guardrail_posts: usize,
    pub corner_bollards: usize,
    pub street_stalls: usize,
    pub dustbins: usize,
    pub lane_marking_segments: usize,
}

impl RoadStreetStats {
    fn merge(&mut self, other: Self) {
        self.footpath_segments += other.footpath_segments;
        self.nalla_segments += other.nalla_segments;
        self.guardrail_bays += other.guardrail_bays;
        self.guardrail_posts += other.guardrail_posts;
        self.corner_bollards += other.corner_bollards;
        self.street_stalls += other.street_stalls;
        self.dustbins += other.dustbins;
        self.lane_marking_segments += other.lane_marking_segments;
    }
}

pub struct RoadsBuildResult {
    pub geometry: SectorAccumulator,
    pub street_lights: InstanceBatch,
    pub utility_poles: InstanceBatch,
    pub colliders: Vec<(Vec2, Vec2)>,
    pub stats: RoadStreetStats,
}

fn build_main_road(
    geo: &GeoData,
    junctions: &JunctionIndex,
    quality: QualityPreset,
) -> (
    SectorAccumulator,
    Vec<InstanceRaw>,
    Vec<(Vec2, Vec2)>,
    RoadStreetStats,
) {
    let mut acc = SectorAccumulator::new();
    let mut lights = Vec::new();
    let mut colliders = Vec::new();
    let mut stats = RoadStreetStats::default();

    let main3 = resample_main_road(geo, 2.5);
    if main3.len() < 2 {
        return (acc, lights, colliders, stats);
    }
    let main2: Vec<[f32; 2]> = main3.iter().map(|p| [p[0], p[1]]).collect();
    let nrm = polyline_normals(&main2);

    let asphalt = hex_rgb("#3d4044");
    let shoulder = hex_rgb("#968870");
    let foot_slab = hex_rgb("#b9b4a8");
    let white = hex_rgb("#eceae2");
    let black = hex_rgb("#222528");
    let green_kerb = hex_rgb("#2d6b3c");
    let yellow = hex_rgb("#e8b824");
    let median_soil = hex_rgb("#5e503d");
    let shrub_green = hex_rgb("#487330");
    let bougainvillea = hex_rgb("#bc5885");
    let lamp_glow = hex_rgb("#fff1c4");

    // Dual carriageway asphalt ribbons + dusty outer shoulders
    for side in [1.0f32, -1.0f32] {
        push_road_strip(
            &mut acc,
            geo,
            MaterialKind::Road,
            &main2,
            &nrm,
            |i| side * med_half(geo, main3[i][0]),
            |i| side * asph_half(geo, main3[i]),
            |_| 0.06,
            |_| 0.06,
            6.0,
            |i| shade_color(asphalt, 0.96 + 0.08 * hash2(i as f32, side)),
        );

        // Dusty shoulder outside carriageway
        push_road_strip(
            &mut acc,
            geo,
            MaterialKind::Road,
            &main2,
            &nrm,
            |i| side * asph_half(geo, main3[i]),
            |i| side * ((main3[i][2] * 0.5).clamp(9.0, 13.5) + 0.6),
            |_| 0.04,
            |_| 0.03,
            4.0,
            |_| shoulder,
        );

        // Solid white shoulder edge line along carriageway
        for i in 0..main2.len() - 1 {
            let x = main3[i][0];
            if geo.road_features.crossings.iter().any(|c| (x - c.x).abs() < 2.4) {
                continue;
            }
            let midx = 0.5 * (main2[i][0] + main2[i + 1][0]);
            let midy = 0.5 * (main2[i][1] + main2[i + 1][1]);
            if junctions.inside_junction_pad(midx, midy, 1.0) {
                continue;
            }
            let sub2 = &main2[i..=i + 1];
            let subn = &nrm[i..=i + 1];
            let o0 = asph_half(geo, main3[i]);
            let o1 = asph_half(geo, main3[i + 1]);
            push_road_strip(
                &mut acc,
                geo,
                MaterialKind::Road,
                sub2,
                subn,
                |k| side * (if k == 0 { o0 } else { o1 } - 0.18),
                |k| side * (if k == 0 { o0 } else { o1 } - 0.06),
                |_| MAIN_ASPHALT_H + 0.014,
                |_| MAIN_ASPHALT_H + 0.014,
                4.0,
                |_| white,
            );
            stats.lane_marking_segments += 1;
        }

        // Crisp white dashed lane divider down the center of each carriageway
        push_dashed_lane_line(
            &mut acc,
            geo,
            junctions,
            &main2,
            &nrm,
            MAIN_ASPHALT_H + 0.015,
            |i, t| {
                let p0 = main3[i];
                let p1 = main3[i + 1];
                let p = [
                    p0[0] + (p1[0] - p0[0]) * t,
                    p0[1] + (p1[1] - p0[1]) * t,
                    p0[2] + (p1[2] - p0[2]) * t,
                ];
                let m = med_half(geo, p[0]);
                let ah = asph_half(geo, p);
                side * (m + (ah - m) * 0.5)
            },
            |i, _, _| {
                let x = main3[i][0];
                let span = asph_half(geo, main3[i]) - med_half(geo, x);
                span >= 4.0 && !geo.road_features.crossings.iter().any(|c| (x - c.x).abs() < 3.0)
            },
            &mut stats,
        );

        // Raised Guwahati interlocking paver footpath (+0.18 m curb, 1.60 m wide)
        // with black-and-white kerbs, terracotta border strip, and precast concrete nalla cover slabs
        for i in 0..main2.len() - 1 {
            let x = main3[i][0];
            if x < -465.0 {
                continue;
            }
            if side > 0.0 && (-60.0..=22.0).contains(&x) {
                continue; // Geetanagar Field has its own frontage wall & shoulder
            }
            if geo.road_features.crossings.iter().any(|c| (x - c.x).abs() < 2.2) {
                continue;
            }
            let midx = 0.5 * (main2[i][0] + main2[i + 1][0]);
            let midy = 0.5 * (main2[i][1] + main2[i + 1][1]);
            if junctions.inside_junction_pad(midx, midy, 0.8) {
                continue;
            }
            let sub2 = &main2[i..=i + 1];
            let subn = &nrm[i..=i + 1];
            let o0 = asph_half(geo, main3[i]);
            let o1 = asph_half(geo, main3[i + 1]);

            push_footpath_segment(
                &mut acc,
                geo,
                sub2,
                subn,
                side,
                o0,
                o1,
                MAIN_FP_W,
                MAIN_ASPHALT_H,
                MAIN_FP_H,
                i,
                side * 11.0,
                true,
                true,
            );
            stats.footpath_segments += 1;

            // Precast concrete nalla cover slabs with recessed dark drainage slot strip
            if quality != QualityPreset::Low {
                let nalla0 = o0 + CURB_RISER_W + MAIN_FP_W + 0.06;
                let nalla1 = o1 + CURB_RISER_W + MAIN_FP_W + 0.06;
                if push_nalla_segment(&mut acc, geo, sub2, subn, side, nalla0, nalla1, i) {
                    stats.nalla_segments += 1;
                }
            }
        }

        // GMC blue-and-white painted tubular steel pedestrian guardrails along Mother Teresa Road
        push_guardrails_for_side(
            &mut acc,
            geo,
            junctions,
            &main2,
            &nrm,
            side,
            MAIN_FP_H,
            |i, t| {
                let o0 = asph_half(geo, main3[i]);
                let o1 = asph_half(geo, main3[i + 1]);
                o0 + (o1 - o0) * t + CURB_RISER_W + CURB_CAP_W + 0.08
            },
            |i, _, _| {
                let x = main3[i][0];
                if x < -465.0 {
                    return false;
                }
                if side > 0.0 && (-60.0..=22.0).contains(&x) {
                    return false;
                }
                !geo.road_features.crossings.iter().any(|c| (x - c.x).abs() < 3.0)
            },
            &mut stats,
        );

        // Roadside GMC blue/green dustbins & sah/tamul-pan stalls along Mother Teresa Road
        let mut bin_acc = if side > 0.0 { 18.0f32 } else { 42.0f32 };
        let mut stall_acc = if side > 0.0 { 28.0f32 } else { 62.0f32 };
        for i in 1..main2.len() {
            let d = (main2[i][0] - main2[i - 1][0]).hypot(main2[i][1] - main2[i - 1][1]);
            bin_acc += d;
            stall_acc += d;
            let x = main3[i][0];
            if x < -455.0 || (side > 0.0 && (-64.0..=26.0).contains(&x)) {
                continue;
            }
            if geo.road_features.crossings.iter().any(|c| (x - c.x).abs() < 6.0) {
                continue;
            }
            let ah = asph_half(geo, main3[i]);
            let near_bus_stop = geo
                .road_features
                .bus_stops
                .iter()
                .any(|bs| (bs.x - main2[i][0]).hypot(bs.y - main2[i][1]) < 8.0);
            if near_bus_stop {
                continue;
            }

            if bin_acc >= 54.0 {
                bin_acc = 0.0;
                let off = ah + CURB_RISER_W + MAIN_FP_W - 0.24;
                let bx = main2[i][0] + nrm[i][0] * side * off;
                let by = main2[i][1] + nrm[i][1] * side * off;
                let c = geo.cls_at(bx, by);
                if c != class_id::BUILDING
                    && c != class_id::SHOP
                    && c != class_id::FIELD
                    && !junctions.near_junction_center(bx, by, 12.0)
                {
                    push_gmc_dustbin(&mut acc, geo, bx, by, (i + if side > 0.0 { 0 } else { 1 }) % 2 == 0);
                    stats.dustbins += 1;
                }
            }

            if quality != QualityPreset::Low && stall_acc >= 86.0 {
                stall_acc = 0.0;
                let off = ah + CURB_RISER_W + MAIN_FP_W + 0.72;
                let sx = main2[i][0] + nrm[i][0] * side * off;
                let sy = main2[i][1] + nrm[i][1] * side * off;
                let c = geo.cls_at(sx, sy);
                if c != class_id::BUILDING
                    && c != class_id::SHOP
                    && c != class_id::FIELD
                    && !junctions.near_junction_center(sx, sy, 15.0)
                {
                    let ang = (main2[i][1] - main2[i - 1][1]).atan2(main2[i][0] - main2[i - 1][0]);
                    push_street_stall(&mut acc, geo, sx, sy, ang, i + if side > 0.0 { 0 } else { 3 });
                    stats.street_stalls += 1;
                }
            }
        }
    }

    // Crisp double-yellow centerline on Mother Teresa Road where median is absent
    for i in 0..main2.len() - 1 {
        let x0 = main3[i][0];
        let x1 = main3[i + 1][0];
        if med_half(geo, x0) > 0.0 || med_half(geo, x1) > 0.0 {
            continue;
        }
        if geo.road_features.crossings.iter().any(|c| (x0 - c.x).abs() < 2.4) {
            continue;
        }
        let midx = 0.5 * (main2[i][0] + main2[i + 1][0]);
        let midy = 0.5 * (main2[i][1] + main2[i + 1][1]);
        if junctions.inside_junction_pad(midx, midy, 1.0) {
            continue;
        }
        let sub2 = &main2[i..=i + 1];
        let subn = &nrm[i..=i + 1];
        for s in [-1.0f32, 1.0f32] {
            push_road_strip(
                &mut acc,
                geo,
                MaterialKind::Road,
                sub2,
                subn,
                |_| s * 0.09,
                |_| s * 0.20,
                |_| MAIN_ASPHALT_H + 0.016,
                |_| MAIN_ASPHALT_H + 0.016,
                4.0,
                |_| yellow,
            );
        }
        stats.lane_marking_segments += 2;
    }

    // Central median: soil bed, alternating black-white / black-green kerb, railing, shrubs
    let mut r = Rng::new(31);
    for i in 0..main2.len() - 1 {
        let x0 = main3[i][0];
        let x1 = main3[i + 1][0];
        let m0 = med_half(geo, x0);
        let m1 = med_half(geo, x1);
        if m0 <= 0.0 || m1 <= 0.0 || in_med_gap(geo, x0) || in_med_gap(geo, x1) {
            continue;
        }
        let sub2 = &main2[i..=i + 1];
        let subn = &nrm[i..=i + 1];
        let light_kerb = if x0 > -60.0 { white } else { green_kerb };
        let kerb_col = if i % 2 == 0 { light_kerb } else { black };

        // Top soil bed
        push_road_strip(
            &mut acc,
            geo,
            MaterialKind::Road,
            sub2,
            subn,
            |k| if k == 0 { -m0 } else { -m1 },
            |k| if k == 0 { m0 } else { m1 },
            |_| MED_H,
            |_| MED_H,
            3.0,
            |_| median_soil,
        );
        // Side kerbs
        for side in [1.0f32, -1.0f32] {
            push_road_strip(
                &mut acc,
                geo,
                MaterialKind::Road,
                sub2,
                subn,
                |k| side * if k == 0 { m0 } else { m1 },
                |k| side * (if k == 0 { m0 } else { m1 } - 0.05),
                |_| 0.04,
                |_| MED_H,
                2.0,
                |_| kerb_col,
            );
        }

        // Low median railing post & bar every segment
        let midx = 0.5 * (main2[i][0] + main2[i + 1][0]);
        let midy = 0.5 * (main2[i][1] + main2[i + 1][1]);
        let base_h = geo.h_at(midx, midy) + MED_H;
        let ang = (main2[i + 1][1] - main2[i][1]).atan2(main2[i + 1][0] - main2[i][0]);
        let seg_len = (main2[i + 1][0] - main2[i][0]).hypot(main2[i + 1][1] - main2[i][1]);
        acc.push_oriented_box_map(
            MaterialKind::Building,
            midx,
            midy,
            base_h + 0.85,
            base_h + 0.93,
            seg_len,
            0.06,
            ang,
            black,
        );
        if i % 2 == 0 {
            acc.push_box_map(
                MaterialKind::Building,
                main2[i][0],
                main2[i][1],
                base_h,
                base_h + 0.95,
                0.08,
                0.08,
                hex_rgb("#5e2428"),
            );
        }

        // Median shrubs & bougainvillea clumps
        if r.next_f32() < 0.72 {
            let is_pink = r.next_f32() < 0.30;
            let sz = 0.35 + r.next_f32() * 0.25;
            let sx = midx + nrm[i][0] * (r.next_f32() - 0.5) * m0 * 0.8;
            let sy = midy + nrm[i][1] * (r.next_f32() - 0.5) * m0 * 0.8;
            let sh = geo.h_at(sx, sy) + MED_H;
            acc.push_box_map(
                MaterialKind::Foliage,
                sx,
                sy,
                sh,
                sh + sz * 1.1,
                sz * 1.3,
                sz * 1.1,
                if is_pink { bougainvillea } else { shrub_green },
            );
        }
    }

    // Zebra crossings
    for cr in &geo.road_features.crossings {
        let mut bi = 0usize;
        let mut bd = f32::INFINITY;
        for (i, p) in main3.iter().enumerate() {
            let d = (p[0] - cr.x).abs();
            if d < bd {
                bd = d;
                bi = i;
            }
        }
        let p = main3[bi];
        let n = nrm[bi];
        let ang = (-n[0]).atan2(n[1]);
        let ah = asph_half(geo, p);
        let stripes = 9i32;
        for k in -stripes..=stripes {
            let lat = (k as f32 / (stripes as f32 + 0.5)) * (ah - 0.6);
            let sx = p[0] + n[0] * lat;
            let sy = p[1] + n[1] * lat;
            let sh = geo.h_at(sx, sy);
            acc.push_oriented_box_map(
                MaterialKind::Road,
                sx,
                sy,
                sh + 0.065,
                sh + 0.085,
                2.8,
                0.45,
                ang,
                white,
            );
        }
    }

    // Yellow-and-black speed breakers
    for sb in &geo.road_features.speed_breakers {
        let mut bi = 0usize;
        let mut bd = f32::INFINITY;
        for (i, p) in main3.iter().enumerate() {
            let d = (p[0] - sb.x).abs();
            if d < bd {
                bd = d;
                bi = i;
            }
        }
        let p = main3[bi];
        let n = nrm[bi];
        let tx = n[1];
        let ty = -n[0];
        let ang = ty.atan2(tx);
        let ah = asph_half(geo, p);
        let mh = med_half(geo, p[0]);

        for side in [1.0f32, -1.0f32] {
            let segs = 7usize;
            let span = (ah - mh).max(1.0);
            let seg_w = span / segs as f32;
            for k in 0..segs {
                let lat = side * (mh + (k as f32 + 0.5) * seg_w);
                let col = if k % 2 == 0 { yellow } else { black };
                // 3-slice cosine hump profile along the road
                for slice in [-1i32, 0, 1] {
                    let along = slice as f32 * (SB_HALF * 0.62);
                    let h_off = 0.065 + SB_H * (along / SB_HALF * FRAC_PI_2).cos().max(0.0);
                    let sx = p[0] + n[0] * lat + tx * along;
                    let sy = p[1] + n[1] * lat + ty * along;
                    let sh = geo.h_at(sx, sy);
                    acc.push_oriented_box_map(
                        MaterialKind::Road,
                        sx,
                        sy,
                        sh + 0.05,
                        sh + h_off,
                        SB_HALF * 0.68,
                        seg_w,
                        ang,
                        col,
                    );
                }
            }
        }
    }

    // Bus stop shelters (e.g. Geetanagar Bus Stand)
    for bs in &geo.road_features.bus_stops {
        let side_sign = if bs.side == "N" { 1.0f32 } else { -1.0f32 };
        let g = geo.h_at(bs.x, bs.y);
        let w = 5.4;
        let d = 2.2;
        let h = 2.75;
        let steel_col = hex_rgb("#3e4852");
        let roof_col = hex_rgb("#2c5a8c");
        let back_col = hex_rgb("#d6d2c6");
        let bench_col = hex_rgb("#6c523e");

        // Concrete base slab
        acc.push_box_map(
            MaterialKind::Building,
            bs.x,
            bs.y,
            g - 0.1,
            g + 0.18,
            w + 0.4,
            d + 0.4,
            foot_slab,
        );
        // Four steel posts
        for dx in [-w * 0.45, w * 0.45] {
            for dy in [-d * 0.42, d * 0.42] {
                acc.push_box_map(
                    MaterialKind::Building,
                    bs.x + dx,
                    bs.y + dy,
                    g + 0.18,
                    g + h,
                    0.12,
                    0.12,
                    steel_col,
                );
            }
        }
        // Back wall (away from road)
        let back_y = bs.y + side_sign * (d * 0.42);
        acc.push_box_map(
            MaterialKind::Building,
            bs.x,
            back_y,
            g + 0.18,
            g + h - 0.25,
            w - 0.2,
            0.14,
            back_col,
        );
        // Bench
        let bench_y = bs.y + side_sign * (d * 0.18);
        acc.push_box_map(
            MaterialKind::Building,
            bs.x,
            bench_y,
            g + 0.55,
            g + 0.65,
            w - 0.8,
            0.45,
            bench_col,
        );
        // Roof canopy + signboard strip
        acc.push_box_map(
            MaterialKind::Building,
            bs.x,
            bs.y,
            g + h,
            g + h + 0.18,
            w + 0.6,
            d + 0.6,
            roof_col,
        );
        acc.push_box_map(
            MaterialKind::Building,
            bs.x,
            bs.y - side_sign * (d * 0.52),
            g + h - 0.22,
            g + h + 0.22,
            w + 0.4,
            0.12,
            hex_rgb("#1f4d7a"),
        );
        // Collider on back wall
        colliders.push((
            Vec2::new(bs.x - w * 0.5, back_y),
            Vec2::new(bs.x + w * 0.5, back_y),
        ));
    }

    // Median & roadside street lights (surveyed + regular spacing along median)
    let mut lamp_xs: Vec<f32> = geo
        .road_features
        .street_lights
        .iter()
        .map(|l| l.x)
        .collect();
    let mut x_cursor = geo.road_features.median.start_x + 15.0;
    while x_cursor < geo.road_features.median.end_x - 10.0 {
        if !lamp_xs.iter().any(|&lx| (lx - x_cursor).abs() < 18.0) {
            lamp_xs.push(x_cursor);
        }
        x_cursor += 34.0;
    }

    for lx in lamp_xs {
        let mut bi = 0usize;
        let mut bd = f32::INFINITY;
        for (i, p) in main3.iter().enumerate() {
            let d = (p[0] - lx).abs();
            if d < bd {
                bd = d;
                bi = i;
            }
        }
        let p = main3[bi];
        let n = nrm[bi];
        let g = geo.h_at(p[0], p[1]) + if med_half(geo, p[0]) > 0.0 { MED_H } else { 0.0 };
        let yaw = n[0].atan2(-n[1]);
        let model = Mat4::from_scale_rotation_translation(
            Vec3::ONE,
            Quat::from_rotation_y(yaw),
            map_to_world(p[0], p[1], g),
        );
        lights.push(InstanceRaw {
            model: model.to_cols_array_2d(),
            color: hex_rgb("#9ca3a8"),
        });
        // Lamp head is already part of InstanceKind::StreetLight at y=5.20..5.33m;
        // place a single grounded emissive diffuser directly underneath the actual arm tip
        let arm_dir_x = yaw.cos();
        let arm_dir_y = yaw.sin();
        let hx = p[0] + arm_dir_x * 1.06;
        let hy = p[1] + arm_dir_y * 1.06;
        acc.push_box_map(
            MaterialKind::Emissive,
            hx,
            hy,
            g + 5.14,
            g + 5.22,
            0.36,
            0.22,
            lamp_glow,
        );
    }

    (acc, lights, colliders, stats)
}

fn build_lanes(
    geo: &GeoData,
    junctions: &JunctionIndex,
    quality: QualityPreset,
) -> (SectorAccumulator, Vec<InstanceRaw>, RoadStreetStats) {
    let resample_step = match quality {
        QualityPreset::High => 2.5,
        QualityPreset::Medium => 3.5,
        QualityPreset::Low => 5.0,
    };
    let lane_asphalt = hex_rgb("#545659");
    let lane_concrete = hex_rgb("#b8b4a8");
    let verge_col = hex_rgb("#9e7e60");
    let pole_col = hex_rgb("#7e7a72");
    let retain_stone = hex_rgb("#7c766b");
    let retain_cap = hex_rgb("#aba599");
    let laterite_wall = hex_rgb("#8b6148");
    let line_white = hex_rgb("#eceae2");
    let line_yellow = hex_rgb("#e8b824");

    let per_road: Vec<(SectorAccumulator, Vec<InstanceRaw>, RoadStreetStats)> = geo
        .roads
        .par_iter()
        .enumerate()
        .map(|(idx, road)| {
            let mut acc = SectorAccumulator::new();
            let mut poles = Vec::new();
            let mut stats = RoadStreetStats::default();
            if road.p.len() < 2 {
                return (acc, poles, stats);
            }
            let pts = resample_polyline(&road.p, resample_step);
            if pts.len() < 2 {
                return (acc, poles, stats);
            }
            let nrm = polyline_normals(&pts);
            let is_flyover = road
                .name
                .as_deref()
                .map(|n| n.to_ascii_lowercase().contains("flyover"))
                .unwrap_or(false);
            let w = road_effective_width(road);
            let hw = w * 0.5;
            let is_arterial = w >= 11.0;
            let is_wide = w >= 8.0;
            let is_commercial = is_major_commercial_corridor(road, w);
            let has_footpath = w >= 5.8;
            let fp_w = footpath_width_for_road(w);

            if is_flyover {
                // True elevated concrete flyover deck with smooth entry/exit ramps,
                // jersey barriers, box girder underside, and concrete support piers
                let n_pts = pts.len();
                let fly_lift = |i: usize| -> f32 {
                    let t = i as f32 / (n_pts.saturating_sub(1).max(1) as f32);
                    let ramp = (t / 0.22).min(1.0).min(((1.0 - t) / 0.22).min(1.0));
                    let smooth = ramp * ramp * (3.0 - 2.0 * ramp);
                    0.12 + smooth * 5.6
                };
                let deck_asphalt = hex_rgb("#393c42");
                let conc = hex_rgb("#c4c0b6");
                let barrier_col = hex_rgb("#dad6cc");
                let yellow_line = hex_rgb("#e4b82c");

                // Elevated asphalt deck
                push_road_strip(
                    &mut acc,
                    geo,
                    MaterialKind::Road,
                    &pts,
                    &nrm,
                    |_| -hw,
                    |_| hw,
                    fly_lift,
                    fly_lift,
                    6.0,
                    |_| deck_asphalt,
                );
                // Crisp double-yellow center divider
                for s in [-1.0f32, 1.0f32] {
                    push_road_strip(
                        &mut acc,
                        geo,
                        MaterialKind::Road,
                        &pts,
                        &nrm,
                        |_| s * 0.09,
                        |_| s * 0.20,
                        |i| fly_lift(i) + 0.03,
                        |i| fly_lift(i) + 0.03,
                        4.0,
                        |_| yellow_line,
                    );
                }
                // Concrete side jersey crash barriers + box-girder beam segments (closed 3D boxes)
                for i in 0..pts.len() - 1 {
                    let a = pts[i];
                    let b = pts[i + 1];
                    let dx = b[0] - a[0];
                    let dy = b[1] - a[1];
                    let seg_len = dx.hypot(dy);
                    if seg_len < 0.2 {
                        continue;
                    }
                    let ang = dy.atan2(dx);
                    let mx = 0.5 * (a[0] + b[0]);
                    let my = 0.5 * (a[1] + b[1]);
                    let g = geo.h_at(mx, my);
                    let lift = 0.5 * (fly_lift(i) + fly_lift(i + 1));
                    let n_seg = [
                        0.5 * (nrm[i][0] + nrm[i + 1][0]),
                        0.5 * (nrm[i][1] + nrm[i + 1][1]),
                    ];
                    // Box-girder underside beam
                    if lift > 0.7 {
                        acc.push_oriented_box_map(
                            MaterialKind::Building,
                            mx,
                            my,
                            g + (lift - 0.85).max(0.0),
                            g + lift - 0.04,
                            seg_len + 0.3,
                            hw * 1.92,
                            ang,
                            conc,
                        );
                    }
                    // Left & right jersey crash barriers
                    for side in [-1.0f32, 1.0f32] {
                        let bx = mx + n_seg[0] * side * (hw + 0.18);
                        let by = my + n_seg[1] * side * (hw + 0.18);
                        acc.push_oriented_box_map(
                            MaterialKind::Building,
                            bx,
                            by,
                            g + (lift - 0.15).max(0.0),
                            g + lift + 0.92,
                            seg_len + 0.2,
                            0.36,
                            ang,
                            barrier_col,
                        );
                    }
                }
                // Concrete support piers every ~22m
                let mut pier_acc = 10.0f32;
                for i in 1..pts.len() {
                    let d = (pts[i][0] - pts[i - 1][0]).hypot(pts[i][1] - pts[i - 1][1]);
                    pier_acc += d;
                    let lift = fly_lift(i);
                    if pier_acc >= 22.0 && lift > 1.8 {
                        pier_acc = 0.0;
                        let px = pts[i][0];
                        let py = pts[i][1];
                        let g = geo.h_at(px, py);
                        acc.push_cylinder_map(
                            MaterialKind::Building,
                            px,
                            py,
                            g - 0.5,
                            g + lift - 0.75,
                            0.95,
                            0.85,
                            12,
                            conc,
                        );
                        // Pier cap beam
                        acc.push_box_map(
                            MaterialKind::Building,
                            px,
                            py,
                            g + lift - 0.85,
                            g + lift - 0.15,
                            2.4,
                            hw * 1.65,
                            conc,
                        );
                    }
                }
                return (acc, poles, stats);
            }

            let on_hill = |p: [f32; 2]| p[0] > 40.0 && p[0] < 175.0 && p[1] > 70.0 && p[1] < 262.0;
            let arterial_asphalt = hex_rgb("#3c3f44");
            let surf_col = if on_hill(pts[0]) {
                lane_concrete
            } else if is_arterial {
                shade_color(arterial_asphalt, 0.96 + 0.08 * hash2(idx as f32, w))
            } else {
                shade_color(lane_asphalt, 0.94 + 0.12 * hash2(idx as f32, w))
            };

            // Precompute lateral terrain elevations for hillside retaining-wall detection
            let edge_probe = if has_footpath {
                hw + CURB_RISER_W + fp_w
            } else {
                hw + 0.35
            };
            let mut h_left = Vec::with_capacity(pts.len());
            let mut h_right = Vec::with_capacity(pts.len());
            let mut h_mid = Vec::with_capacity(pts.len());
            for i in 0..pts.len() {
                let p = pts[i];
                let n = nrm[i];
                h_mid.push(geo.h_at(p[0], p[1]));
                h_left.push(geo.h_at(p[0] + n[0] * edge_probe, p[1] + n[1] * edge_probe));
                h_right.push(geo.h_at(p[0] - n[0] * edge_probe, p[1] - n[1] * edge_probe));
            }

            push_road_strip(
                &mut acc,
                geo,
                MaterialKind::Road,
                &pts,
                &nrm,
                |_| -hw,
                |_| hw,
                |_| LANE_ASPHALT_H,
                |_| LANE_ASPHALT_H,
                6.0,
                |_| surf_col,
            );

            // Road markings on wide roads (w >= 8.0 m) and arterial corridors (w >= 11.0 m)
            if is_wide {
                // Solid white shoulder edge lines + crisp double-yellow centerline on arterial roads
                for i in 0..pts.len() - 1 {
                    let midx = 0.5 * (pts[i][0] + pts[i + 1][0]);
                    let midy = 0.5 * (pts[i][1] + pts[i + 1][1]);
                    if junctions.inside_junction_pad(midx, midy, 1.2) {
                        continue;
                    }
                    let sub2 = &pts[i..=i + 1];
                    let subn = &nrm[i..=i + 1];
                    for side in [-1.0f32, 1.0f32] {
                        push_road_strip(
                            &mut acc,
                            geo,
                            MaterialKind::Road,
                            sub2,
                            subn,
                            |_| side * (hw - 0.19),
                            |_| side * (hw - 0.07),
                            |_| LANE_ASPHALT_H + 0.014,
                            |_| LANE_ASPHALT_H + 0.014,
                            4.0,
                            |_| line_white,
                        );
                        stats.lane_marking_segments += 1;
                    }
                    if is_arterial {
                        // Crisp double-yellow centerline (two parallel stripes with dark gap)
                        for s in [-1.0f32, 1.0f32] {
                            push_road_strip(
                                &mut acc,
                                geo,
                                MaterialKind::Road,
                                sub2,
                                subn,
                                |_| s * 0.09,
                                |_| s * 0.20,
                                |_| LANE_ASPHALT_H + 0.018,
                                |_| LANE_ASPHALT_H + 0.018,
                                4.0,
                                |_| line_yellow,
                            );
                        }
                        stats.lane_marking_segments += 2;
                    }
                }

                // Crisp white dashed lane dividers on wide roads (w >= 8.0 m)
                if is_arterial {
                    for side in [-1.0f32, 1.0f32] {
                        let lane_off = side * (hw * 0.5);
                        push_dashed_lane_line(
                            &mut acc,
                            geo,
                            junctions,
                            &pts,
                            &nrm,
                            LANE_ASPHALT_H + 0.016,
                            |_, _| lane_off,
                            |_, _, _| true,
                            &mut stats,
                        );
                    }
                } else {
                    push_dashed_lane_line(
                        &mut acc,
                        geo,
                        junctions,
                        &pts,
                        &nrm,
                        LANE_ASPHALT_H + 0.016,
                        |_, _| 0.0,
                        |_, _, _| true,
                        &mut stats,
                    );
                }
            }

            // Road Cross-Sections for roads with width >= 5.8 m:
            // raised Guwahati interlocking paver footpath (+0.18 m curb, 1.25-1.60 m wide),
            // painted yellow-and-black kerb stones, terracotta border strip, and precast nalla cover slabs
            if has_footpath {
                for i in 0..pts.len() - 1 {
                    let midx = 0.5 * (pts[i][0] + pts[i + 1][0]);
                    let midy = 0.5 * (pts[i][1] + pts[i + 1][1]);
                    if junctions.inside_junction_pad(midx, midy, 1.2) {
                        continue;
                    }
                    if geo.cls_at(midx, midy) == class_id::FIELD {
                        continue;
                    }
                    let sub2 = &pts[i..=i + 1];
                    let subn = &nrm[i..=i + 1];
                    let lat_diff = (h_left[i] - h_right[i])
                        .abs()
                        .max((h_left[i + 1] - h_right[i + 1]).abs());

                    for side in [-1.0f32, 1.0f32] {
                        push_footpath_segment(
                            &mut acc,
                            geo,
                            sub2,
                            subn,
                            side,
                            hw,
                            hw,
                            fp_w,
                            LANE_ASPHALT_H,
                            SIDEWALK_H,
                            i,
                            idx as f32 + side * 0.37,
                            is_commercial,
                            false,
                        );
                        stats.footpath_segments += 1;

                        // Precast concrete nalla cover slabs with recessed dark drainage slot strip
                        if quality != QualityPreset::Low && lat_diff <= 1.2 {
                            let drain_start = hw + CURB_RISER_W + fp_w + 0.06;
                            if push_nalla_segment(
                                &mut acc,
                                geo,
                                sub2,
                                subn,
                                side,
                                drain_start,
                                drain_start,
                                i,
                            ) {
                                stats.nalla_segments += 1;
                            }
                        }
                    }
                }

                // GMC painted tubular steel pedestrian guardrails + street furniture on wide roads (w >= 8.0 m)
                if is_wide {
                    for side in [-1.0f32, 1.0f32] {
                        let rail_off = hw + CURB_RISER_W + CURB_CAP_W + 0.08;
                        push_guardrails_for_side(
                            &mut acc,
                            geo,
                            junctions,
                            &pts,
                            &nrm,
                            side,
                            SIDEWALK_H,
                            |_, _| rail_off,
                            |i, _, _| {
                                let ld = (h_left[i] - h_right[i])
                                    .abs()
                                    .max((h_left[i + 1] - h_right[i + 1]).abs());
                                ld <= 1.2
                            },
                            &mut stats,
                        );

                        // Sparse GMC blue/green dustbins & sah/tamul-pan stalls along busy footpaths
                        let mut bin_acc = 20.0 + hash2(idx as f32, side * 5.7) * 26.0;
                        let mut stall_acc = 32.0 + hash2(idx as f32, side * 13.3) * 40.0;
                        for i in 1..pts.len() {
                            let d = (pts[i][0] - pts[i - 1][0]).hypot(pts[i][1] - pts[i - 1][1]);
                            bin_acc += d;
                            stall_acc += d;
                            let ld = (h_left[i] - h_right[i]).abs();
                            if ld > 0.85 {
                                continue;
                            }

                            if bin_acc >= 56.0 {
                                bin_acc = 0.0;
                                let off = hw + CURB_RISER_W + fp_w - 0.24;
                                let bx = pts[i][0] + nrm[i][0] * side * off;
                                let by = pts[i][1] + nrm[i][1] * side * off;
                                let c = geo.cls_at(bx, by);
                                if c != class_id::BUILDING
                                    && c != class_id::SHOP
                                    && c != class_id::FIELD
                                    && !junctions.near_junction_center(bx, by, 12.0)
                                {
                                    push_gmc_dustbin(&mut acc, geo, bx, by, (idx + i) % 2 == 0);
                                    stats.dustbins += 1;
                                }
                            }

                            if quality != QualityPreset::Low && stall_acc >= 92.0 {
                                stall_acc = 0.0;
                                let off = hw + CURB_RISER_W + fp_w + 0.72;
                                let sx = pts[i][0] + nrm[i][0] * side * off;
                                let sy = pts[i][1] + nrm[i][1] * side * off;
                                let c = geo.cls_at(sx, sy);
                                if c != class_id::BUILDING
                                    && c != class_id::SHOP
                                    && c != class_id::FIELD
                                    && !junctions.near_junction_center(sx, sy, 15.0)
                                {
                                    let ang = (pts[i][1] - pts[i - 1][1])
                                        .atan2(pts[i][0] - pts[i - 1][0]);
                                    push_street_stall(&mut acc, geo, sx, sy, ang, idx + i);
                                    stats.street_stalls += 1;
                                }
                            }
                        }
                    }
                }
            } else if quality != QualityPreset::Low {
                // Narrow residential lanes: earth verges along both sides
                for side in [-1.0f32, 1.0f32] {
                    push_road_strip(
                        &mut acc,
                        geo,
                        MaterialKind::Road,
                        &pts,
                        &nrm,
                        |_| side * hw,
                        |_| side * (hw + 0.85),
                        |_| 0.04,
                        |_| 0.02,
                        4.0,
                        |_| verge_col,
                    );
                }
            }

            // Hillside Retaining Walls where road crosses steep lateral slope (|h_left - h_right| > 1.2 m)
            for i in 0..pts.len() - 1 {
                let d0 = (h_left[i] - h_right[i]).abs();
                let d1 = (h_left[i + 1] - h_right[i + 1]).abs();
                if d0 <= 1.2 && d1 <= 1.2 {
                    continue;
                }
                let p0 = pts[i];
                let p1 = pts[i + 1];
                let n0 = nrm[i];
                let n1 = nrm[i + 1];
                let seg_len = (p1[0] - p0[0]).hypot(p1[1] - p0[1]);
                if seg_len < 0.15 {
                    continue;
                }

                // Determine downhill side (+1 = left, -1 = right)
                let avg_left = 0.5 * (h_left[i] + h_left[i + 1]);
                let avg_right = 0.5 * (h_right[i] + h_right[i + 1]);
                let down_side = if avg_left < avg_right { 1.0f32 } else { -1.0f32 };
                let up_side = -down_side;

                let (hd0, hd1) = if down_side > 0.0 {
                    (h_left[i], h_left[i + 1])
                } else {
                    (h_right[i], h_right[i + 1])
                };
                let (hu0, hu1) = if up_side > 0.0 {
                    (h_left[i], h_left[i + 1])
                } else {
                    (h_right[i], h_right[i + 1])
                };

                // Sample downhill foot 1.4 m further downslope so wall anchors deeply into hill
                let foot_off = edge_probe + 1.4;
                let foot0 = geo
                    .h_at(
                        p0[0] + n0[0] * down_side * foot_off,
                        p0[1] + n0[1] * down_side * foot_off,
                    )
                    .min(hd0);
                let foot1 = geo
                    .h_at(
                        p1[0] + n1[0] * down_side * foot_off,
                        p1[1] + n1[1] * down_side * foot_off,
                    )
                    .min(hd1);

                let road_top_off = if has_footpath { SIDEWALK_H } else { LANE_ASPHALT_H };
                let z_top0 = hd0.max(h_mid[i] - 0.35) + road_top_off + 0.34;
                let z_top1 = hd1.max(h_mid[i + 1] - 0.35) + road_top_off + 0.34;
                let z_bot0 = foot0 - 1.5;
                let z_bot1 = foot1 - 1.5;

                let w_col = shade_color(
                    retain_stone,
                    0.92 + 0.14 * hash2(i as f32 * 0.7, idx as f32),
                );
                push_retaining_wall_segment(
                    &mut acc,
                    p0,
                    p1,
                    n0,
                    n1,
                    down_side,
                    edge_probe - 0.05,
                    0.42,
                    z_bot0,
                    z_top0,
                    z_bot1,
                    z_top1,
                    w_col,
                    retain_cap,
                );

                // Uphill cut-bank toe retaining wall where hillside rises sharply above road
                let cut0 = hu0 - h_mid[i];
                let cut1 = hu1 - h_mid[i + 1];
                if cut0 > 0.85 || cut1 > 0.85 {
                    let ub0 = h_mid[i] - 0.4;
                    let ub1 = h_mid[i + 1] - 0.4;
                    let ut0 = h_mid[i] + cut0.clamp(0.85, 2.6);
                    let ut1 = h_mid[i + 1] + cut1.clamp(0.85, 2.6);
                    let cut_col = shade_color(
                        laterite_wall,
                        0.92 + 0.14 * hash2(idx as f32, i as f32 * 0.5),
                    );
                    push_retaining_wall_segment(
                        &mut acc,
                        p0,
                        p1,
                        n0,
                        n1,
                        up_side,
                        edge_probe + 0.05,
                        0.38,
                        ub0,
                        ut0,
                        ub1,
                        ut1,
                        cut_col,
                        retain_cap,
                    );
                }
            }

            // Utility poles spaced ~34m along lanes
            let mut accum = 12.0 + hash2(idx as f32, 9.1) * 14.0;
            let side = if idx % 2 == 0 { 1.0f32 } else { -1.0f32 };
            let pole_off = if has_footpath {
                hw + CURB_RISER_W + fp_w - 0.25
            } else {
                hw + 0.75
            };
            for i in 1..pts.len() {
                let d = (pts[i][0] - pts[i - 1][0]).hypot(pts[i][1] - pts[i - 1][1]);
                accum += d;
                if accum >= 34.0 {
                    accum = 0.0;
                    let px = pts[i][0] + nrm[i][0] * side * pole_off;
                    let py = pts[i][1] + nrm[i][1] * side * pole_off;
                    if junctions.inside_junction_pad(px, py, 2.0) {
                        continue;
                    }
                    let c = geo.cls_at(px, py);
                    if c != class_id::BUILDING && c != class_id::FIELD {
                        let g = geo.h_at(px, py);
                        let yaw = nrm[i][0].atan2(-nrm[i][1]) + PI * 0.5;
                        let model = Mat4::from_scale_rotation_translation(
                            Vec3::ONE,
                            Quat::from_rotation_y(yaw),
                            map_to_world(px, py, g),
                        );
                        poles.push(InstanceRaw {
                            model: model.to_cols_array_2d(),
                            color: pole_col,
                        });
                    }
                }
            }

            (acc, poles, stats)
        })
        .collect();

    let mut acc = SectorAccumulator::new();
    let mut poles = Vec::new();
    let mut stats = RoadStreetStats::default();
    for (a, p, s) in per_road {
        acc.merge(a);
        poles.extend(p);
        stats.merge(s);
    }
    (acc, poles, stats)
}

/// Build Mother Teresa Rd, all lane roads, true intersections, street lights, and utility poles.
pub fn build_roads(geo: &GeoData, quality: QualityPreset) -> RoadsBuildResult {
    let junctions = detect_junctions(geo);
    let (((mut main_acc, lights, colliders, mut stats), (lane_acc, poles, lane_stats)), (inter_acc, inter_stats)) =
        rayon::join(
            || {
                rayon::join(
                    || build_main_road(geo, &junctions, quality),
                    || build_lanes(geo, &junctions, quality),
                )
            },
            || build_intersections(geo, &junctions, quality),
        );
    main_acc.merge(lane_acc);
    main_acc.merge(inter_acc);
    stats.merge(lane_stats);
    stats.merge(inter_stats);
    RoadsBuildResult {
        geometry: main_acc,
        street_lights: InstanceBatch {
            kind: InstanceKind::StreetLight,
            instances: lights,
        },
        utility_poles: InstanceBatch {
            kind: InstanceKind::UtilityPole,
            instances: poles,
        },
        colliders,
        stats,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn load_geo() -> GeoData {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        GeoData::load_from_dir(&data_dir).expect("load Geetanagar dataset")
    }

    #[test]
    fn junction_detection_and_road_geometry_invariants() {
        let geo = load_geo();
        let junctions = detect_junctions(&geo);
        let total_junctions = junctions.nodes.len();
        let major_junctions = junctions.nodes.iter().filter(|n| n.max_w >= 7.0).count();

        assert!(total_junctions >= 50, "expected >=50 deduplicated 3+ arm junctions, got {}", total_junctions);
        assert!(major_junctions >= 20, "expected >=20 major junctions (w>=7m), got {}", major_junctions);

        let res = build_roads(&geo, QualityPreset::Medium);
        let mut road_tris = 0usize;
        let mut masonry_tris = 0usize;
        for ((_, mat), mesh) in &res.geometry.buckets {
            for v in &mesh.vertices {
                assert!(v.pos.iter().all(|c| c.is_finite()));
                assert!(v.normal.iter().all(|c| c.is_finite()));
            }
            for tri in mesh.indices.chunks_exact(3) {
                let a = Vec3::from_array(mesh.vertices[tri[0] as usize].pos);
                let b = Vec3::from_array(mesh.vertices[tri[1] as usize].pos);
                let c = Vec3::from_array(mesh.vertices[tri[2] as usize].pos);
                assert!((b - a).cross(c - a).length_squared() >= 1e-10);
            }
            match mat {
                MaterialKind::Road => road_tris += mesh.indices.len() / 3,
                MaterialKind::Building => masonry_tris += mesh.indices.len() / 3,
                _ => {}
            }
        }

        println!(
            "Roads audit | junctions={} (major_w>=7m={}) | road_tris={} | structures_tris={} | lights={} | poles={} | footpaths={} | nallas={} | guardrail_bays={} | guardrail_posts={} | bollards={} | stalls={} | dustbins={} | markings={}",
            total_junctions,
            major_junctions,
            road_tris,
            masonry_tris,
            res.street_lights.instances.len(),
            res.utility_poles.instances.len(),
            res.stats.footpath_segments,
            res.stats.nalla_segments,
            res.stats.guardrail_bays,
            res.stats.guardrail_posts,
            res.stats.corner_bollards,
            res.stats.street_stalls,
            res.stats.dustbins,
            res.stats.lane_marking_segments,
        );
        assert!(road_tris > 10_000);
        assert!(masonry_tris > 1_000);
        assert!(res.stats.footpath_segments > 500, "expected interlocking paver footpath segments");
        assert!(res.stats.nalla_segments > 100, "expected precast nalla cover segments");
        assert!(res.stats.guardrail_bays > 50, "expected GMC pedestrian guardrail bays");
        assert!(res.stats.corner_bollards > 20, "expected intersection corner bollards");
        assert!(res.stats.street_stalls > 5, "expected roadside sah/tamul-pan stalls");
        assert!(res.stats.dustbins > 10, "expected GMC roadside dustbins");
        assert!(res.stats.lane_marking_segments > 100, "expected road lane markings");
    }
}
