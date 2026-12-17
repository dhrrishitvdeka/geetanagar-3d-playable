use crate::{MaterialKind, Vertex};
use geet_data::map_to_world;
use glam::{Vec2, Vec3};
use rustc_hash::FxHashMap;
use std::f32::consts::TAU;

pub const SECTOR_SIZE: f32 = 100.0;

#[inline]
pub fn sector_of(x: f32, y: f32) -> (i32, i32) {
    (
        (x / SECTOR_SIZE).floor() as i32,
        (y / SECTOR_SIZE).floor() as i32,
    )
}

#[derive(Debug, Default, Clone)]
pub struct RawMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl RawMesh {
    pub fn append(&mut self, other: &RawMesh) {
        if other.vertices.is_empty() {
            return;
        }
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&other.vertices);
        self.indices
            .extend(other.indices.iter().map(|&idx| idx + base));
    }
}

/// Accumulates static geometry bucketed directly by `(sector, MaterialKind)`.
#[derive(Debug, Default, Clone)]
pub struct SectorAccumulator {
    pub buckets: FxHashMap<((i32, i32), MaterialKind), RawMesh>,
}

impl SectorAccumulator {
    pub fn new() -> Self {
        Self {
            buckets: FxHashMap::default(),
        }
    }

    pub fn merge(&mut self, other: SectorAccumulator) {
        for (key, mesh) in other.buckets {
            if mesh.vertices.is_empty() {
                continue;
            }
            let entry = self.buckets.entry(key).or_default();
            if entry.vertices.is_empty() {
                *entry = mesh;
            } else {
                entry.append(&mesh);
            }
        }
    }

    #[inline]
    pub fn bucket_for_world(&mut self, world_pos: Vec3, mat: MaterialKind) -> &mut RawMesh {
        let sec = sector_of(world_pos.x, -world_pos.z);
        self.buckets.entry((sec, mat)).or_default()
    }

    /// Push a triangle in 3D world coordinates, automatically verifying CCW winding
    /// relative to `normal` so faces never invert.
    #[allow(clippy::too_many_arguments)]
    pub fn push_tri(
        &mut self,
        mat: MaterialKind,
        a: Vec3,
        b: Vec3,
        c: Vec3,
        normal: Vec3,
        uv_a: [f32; 2],
        uv_b: [f32; 2],
        uv_c: [f32; 2],
        color: [f32; 4],
    ) {
        if !a.is_finite() || !b.is_finite() || !c.is_finite() || !normal.is_finite() {
            return;
        }
        let cross = (b - a).cross(c - a);
        if cross.length_squared() < 1e-10 {
            return;
        }
        let mut n = normal.normalize_or_zero();
        if n.length_squared() < 1e-6 {
            n = cross.normalize();
        }
        let center = (a + b + c) / 3.0;
        let mesh = self.bucket_for_world(center, mat);
        let n_arr = [n.x, n.y, n.z];
        let base = mesh.vertices.len() as u32;

        let flip = cross.dot(n) < 0.0;

        mesh.vertices.push(Vertex {
            pos: a.to_array(),
            normal: n_arr,
            uv: uv_a,
            color,
        });
        mesh.vertices.push(Vertex {
            pos: b.to_array(),
            normal: n_arr,
            uv: uv_b,
            color,
        });
        mesh.vertices.push(Vertex {
            pos: c.to_array(),
            normal: n_arr,
            uv: uv_c,
            color,
        });

        if flip {
            mesh.indices.extend_from_slice(&[base, base + 2, base + 1]);
        } else {
            mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
        }
    }

    /// Push a quad `(a, b, c, d)` in 3D world coordinates with winding verified against `normal`.
    #[allow(clippy::too_many_arguments)]
    pub fn push_quad(
        &mut self,
        mat: MaterialKind,
        a: Vec3,
        b: Vec3,
        c: Vec3,
        d: Vec3,
        normal: Vec3,
        uvs: [[f32; 2]; 4],
        color: [f32; 4],
    ) {
        if !a.is_finite()
            || !b.is_finite()
            || !c.is_finite()
            || !d.is_finite()
            || !normal.is_finite()
        {
            return;
        }
        let cross1 = (b - a).cross(c - a);
        let cross2 = (c - a).cross(d - a);
        let ok1 = cross1.length_squared() >= 1e-10;
        let ok2 = cross2.length_squared() >= 1e-10;
        if !ok1 && !ok2 {
            return;
        }
        let mut n = normal.normalize_or_zero();
        if n.length_squared() < 1e-6 {
            let ref_cross = if ok1 { cross1 } else { cross2 };
            n = ref_cross.normalize();
        }
        let center = (a + b + c + d) * 0.25;
        let mesh = self.bucket_for_world(center, mat);
        let n_arr = [n.x, n.y, n.z];
        let base = mesh.vertices.len() as u32;

        let pts = [a, b, c, d];
        for i in 0..4 {
            mesh.vertices.push(Vertex {
                pos: pts[i].to_array(),
                normal: n_arr,
                uv: uvs[i],
                color,
            });
        }

        if ok1 {
            if cross1.dot(n) < 0.0 {
                mesh.indices.extend_from_slice(&[base, base + 2, base + 1]);
            } else {
                mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
            }
        }
        if ok2 {
            if cross2.dot(n) < 0.0 {
                mesh.indices.extend_from_slice(&[base, base + 3, base + 2]);
            } else {
                mesh.indices.extend_from_slice(&[base, base + 2, base + 3]);
            }
        }
    }

    /// Axis-aligned box in map space: center `(cx, cy)`, base height `z0`, top height `z1`,
    /// width `wx` (along map X), depth `wy` (along map Y).
    #[allow(clippy::too_many_arguments)]
    pub fn push_box_map(
        &mut self,
        mat: MaterialKind,
        cx: f32,
        cy: f32,
        z0: f32,
        z1: f32,
        wx: f32,
        wy: f32,
        color: [f32; 4],
    ) {
        self.push_oriented_box_map(mat, cx, cy, z0, z1, wx, wy, 0.0, color);
    }

    /// Oriented box in map space: center `(cx, cy)`, rotated by `angle` radians in map XY
    /// (0 = +X east), half-extents `wx/2` along local U and `wy/2` along local V, vertical `[z0, z1]`.
    #[allow(clippy::too_many_arguments)]
    pub fn push_oriented_box_map(
        &mut self,
        mat: MaterialKind,
        cx: f32,
        cy: f32,
        z0: f32,
        z1: f32,
        wx: f32,
        wy: f32,
        angle: f32,
        color: [f32; 4],
    ) {
        let ca = angle.cos();
        let sa = angle.sin();
        let u = Vec2::new(ca, sa);
        let v = Vec2::new(-sa, ca);
        let hw = wx * 0.5;
        let hd = wy * 0.5;

        let p = |lu: f32, lv: f32, h: f32| -> Vec3 {
            let mx = cx + u.x * lu + v.x * lv;
            let my = cy + u.y * lu + v.y * lv;
            map_to_world(mx, my, h)
        };

        let b0 = p(-hw, -hd, z0);
        let b1 = p(hw, -hd, z0);
        let b2 = p(hw, hd, z0);
        let b3 = p(-hw, hd, z0);

        let t0 = p(-hw, -hd, z1);
        let t1 = p(hw, -hd, z1);
        let t2 = p(hw, hd, z1);
        let t3 = p(-hw, hd, z1);

        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

        let n_u = Vec3::new(u.x, 0.0, -u.y);
        let n_v = Vec3::new(v.x, 0.0, -v.y);

        // Top (+Y)
        self.push_quad(mat, t0, t1, t2, t3, Vec3::Y, uvs, color);
        // Bottom (-Y)
        self.push_quad(mat, b0, b3, b2, b1, Vec3::NEG_Y, uvs, color);
        // -V face
        self.push_quad(mat, b0, b1, t1, t0, -n_v, uvs, color);
        // +V face
        self.push_quad(mat, b2, b3, t3, t2, n_v, uvs, color);
        // +U face
        self.push_quad(mat, b1, b2, t2, t1, n_u, uvs, color);
        // -U face
        self.push_quad(mat, b3, b0, t0, t3, -n_u, uvs, color);
    }

    /// Wall-aligned box in local edge frame `(origin, u_dir, n_dir)` where
    /// `a0..a1` is along `u_dir`, `d0..d1` is along `n_dir` (outward), `z0..z1` is vertical.
    #[allow(clippy::too_many_arguments)]
    pub fn push_edge_box(
        &mut self,
        mat: MaterialKind,
        origin: Vec2,
        u: Vec2,
        n: Vec2,
        a0: f32,
        a1: f32,
        d0: f32,
        d1: f32,
        z0: f32,
        z1: f32,
        color: [f32; 4],
    ) {
        if (a1 - a0).abs() < 1e-4 || (d1 - d0).abs() < 1e-4 || (z1 - z0).abs() < 1e-4 {
            return;
        }
        let pt = |al: f32, dn: f32, h: f32| -> Vec3 {
            let m = origin + u * al + n * dn;
            map_to_world(m.x, m.y, h)
        };

        let b0 = pt(a0, d0, z0);
        let b1 = pt(a1, d0, z0);
        let b2 = pt(a1, d1, z0);
        let b3 = pt(a0, d1, z0);

        let t0 = pt(a0, d0, z1);
        let t1 = pt(a1, d0, z1);
        let t2 = pt(a1, d1, z1);
        let t3 = pt(a0, d1, z1);

        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let nu = Vec3::new(u.x, 0.0, -u.y);
        let nn = Vec3::new(n.x, 0.0, -n.y);

        // Front (+n)
        self.push_quad(mat, b3, b2, t2, t3, nn, uvs, color);
        // Back (-n)
        self.push_quad(mat, b0, b1, t1, t0, -nn, uvs, color);
        // Top (+Y)
        self.push_quad(mat, t0, t1, t2, t3, Vec3::Y, uvs, color);
        // Bottom (-Y)
        self.push_quad(mat, b0, b3, b2, b1, Vec3::NEG_Y, uvs, color);
        // Right (+u)
        self.push_quad(mat, b1, b2, t2, t1, nu, uvs, color);
        // Left (-u)
        self.push_quad(mat, b3, b0, t0, t3, -nu, uvs, color);
    }

    /// Vertical cylinder in map space centered at `(cx, cy)` from `z0` to `z1`.
    #[allow(clippy::too_many_arguments)]
    pub fn push_cylinder_map(
        &mut self,
        mat: MaterialKind,
        cx: f32,
        cy: f32,
        z0: f32,
        z1: f32,
        r_bot: f32,
        r_top: f32,
        segs: usize,
        color: [f32; 4],
    ) {
        let segs = segs.max(4);
        let center_top = map_to_world(cx, cy, z1);
        let center_bot = map_to_world(cx, cy, z0);
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * TAU;
            let c0 = a0.cos();
            let s0 = a0.sin();
            let c1 = a1.cos();
            let s1 = a1.sin();

            let p0b = map_to_world(cx + c0 * r_bot, cy + s0 * r_bot, z0);
            let p1b = map_to_world(cx + c1 * r_bot, cy + s1 * r_bot, z0);
            let p1t = map_to_world(cx + c1 * r_top, cy + s1 * r_top, z1);
            let p0t = map_to_world(cx + c0 * r_top, cy + s0 * r_top, z1);

            let mid_a = (a0 + a1) * 0.5;
            let out_n = Vec3::new(mid_a.cos(), 0.0, -mid_a.sin());

            if r_bot > 1e-4 && r_top > 1e-4 {
                self.push_quad(mat, p0b, p1b, p1t, p0t, out_n, uvs, color);
            } else if r_bot > 1e-4 {
                let n = (p1b - p0b).cross(center_top - p0b).normalize_or_zero();
                let n = if n.dot(out_n + Vec3::Y * 0.25) < 0.0 {
                    -n
                } else {
                    n
                };
                self.push_tri(
                    mat,
                    p0b,
                    p1b,
                    center_top,
                    n,
                    [0.0, 0.0],
                    [1.0, 0.0],
                    [0.5, 1.0],
                    color,
                );
            }

            if r_top > 1e-4 {
                self.push_tri(
                    mat,
                    center_top,
                    p0t,
                    p1t,
                    Vec3::Y,
                    [0.5, 0.5],
                    [0.0, 0.0],
                    [1.0, 0.0],
                    color,
                );
            }
            if r_bot > 1e-4 {
                self.push_tri(
                    mat,
                    center_bot,
                    p1b,
                    p0b,
                    Vec3::NEG_Y,
                    [0.5, 0.5],
                    [1.0, 0.0],
                    [0.0, 0.0],
                    color,
                );
            }
        }
    }

    /// Revolved lathe profile around vertical axis at `(cx, cy, z_base)`.
    /// Each profile point is `(radius, height_offset)`.
    #[allow(clippy::too_many_arguments)]
    pub fn push_lathe_map(
        &mut self,
        mat: MaterialKind,
        cx: f32,
        cy: f32,
        z_base: f32,
        profile: &[(f32, f32)],
        segs: usize,
        color: [f32; 4],
    ) {
        if profile.len() < 2 {
            return;
        }
        let segs = segs.max(5);
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

        for s in 0..profile.len() - 1 {
            let (r0, h0) = profile[s];
            let (r1, h1) = profile[s + 1];
            for i in 0..segs {
                let a0 = (i as f32 / segs as f32) * TAU;
                let a1 = ((i + 1) as f32 / segs as f32) * TAU;
                let p00 = map_to_world(cx + a0.cos() * r0, cy + a0.sin() * r0, z_base + h0);
                let p10 = map_to_world(cx + a1.cos() * r0, cy + a1.sin() * r0, z_base + h0);
                let p11 = map_to_world(cx + a1.cos() * r1, cy + a1.sin() * r1, z_base + h1);
                let p01 = map_to_world(cx + a0.cos() * r1, cy + a0.sin() * r1, z_base + h1);

                let mid_a = (a0 + a1) * 0.5;
                let radial = Vec3::new(mid_a.cos(), 0.0, -mid_a.sin());
                let dr = r1 - r0;
                let dh = h1 - h0;
                let n = (radial * dh - Vec3::Y * dr).normalize_or_zero();
                let n = if n.length_squared() < 1e-6 {
                    Vec3::Y
                } else {
                    n
                };
                self.push_quad(mat, p00, p10, p11, p01, n, uvs, color);
            }
        }
    }

    /// Flat horizontal polygon cap at height `z` (upward normal `Vec3::Y`),
    /// using ear-clipping triangulation so arbitrary non-convex building roofs
    /// and ground polygons triangulate cleanly and never invert.
    pub fn push_polygon_cap(
        &mut self,
        mat: MaterialKind,
        poly: &[[f32; 2]],
        z: f32,
        uv_scale: f32,
        color: [f32; 4],
    ) {
        let tris = triangulate_polygon(poly);
        for [i0, i1, i2] in tris {
            let p0 = poly[i0];
            let p1 = poly[i1];
            let p2 = poly[i2];
            self.push_tri(
                mat,
                map_to_world(p0[0], p0[1], z),
                map_to_world(p1[0], p1[1], z),
                map_to_world(p2[0], p2[1], z),
                Vec3::Y,
                [p0[0] / uv_scale, p0[1] / uv_scale],
                [p1[0] / uv_scale, p1[1] / uv_scale],
                [p2[0] / uv_scale, p2[1] / uv_scale],
                color,
            );
        }
    }
}

/// Signed area of a 2D polygon ring in map space `(x, y)`. Positive = CCW.
pub fn signed_area(poly: &[[f32; 2]]) -> f32 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum * 0.5
}

/// Ensure a 2D polygon ring is counter-clockwise in map space `(x, y)` and remove
/// consecutive duplicate vertices.
pub fn ensure_ccw(poly: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut cleaned: Vec<[f32; 2]> = Vec::with_capacity(poly.len());
    for &p in poly {
        if let Some(&last) = cleaned.last() {
            if (p[0] - last[0]).hypot(p[1] - last[1]) < 1e-3 {
                continue;
            }
        }
        cleaned.push(p);
    }
    if cleaned.len() >= 2 {
        let first = cleaned[0];
        let last = *cleaned.last().unwrap();
        if (first[0] - last[0]).hypot(first[1] - last[1]) < 1e-3 {
            cleaned.pop();
        }
    }
    if signed_area(&cleaned) < 0.0 {
        cleaned.reverse();
    }
    cleaned
}

#[inline]
fn cross2(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

#[inline]
fn point_in_tri(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    let c1 = cross2(a, b, p);
    let c2 = cross2(b, c, p);
    let c3 = cross2(c, a, p);
    c1 >= -1e-5 && c2 >= -1e-5 && c3 >= -1e-5
}

/// Ear-clipping triangulation of a simple 2D polygon. Returns triangle index triples
/// referencing `poly`. Handles both CW and CCW inputs cleanly, with fan fallback if degenerate.
pub fn triangulate_polygon(poly: &[[f32; 2]]) -> Vec<[usize; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[0, 1, 2]];
    }

    let ccw = signed_area(poly) >= 0.0;
    let mut indices: Vec<usize> = if ccw {
        (0..n).collect()
    } else {
        (0..n).rev().collect()
    };

    // Prune nearly-collinear vertices so ear clipping does not emit zero-area slivers
    let mut pruned = true;
    while pruned && indices.len() > 3 {
        pruned = false;
        let m = indices.len();
        for i in 0..m {
            let prev = indices[(i + m - 1) % m];
            let curr = indices[i];
            let next = indices[(i + 1) % m];
            if cross2(poly[prev], poly[curr], poly[next]).abs() < 1e-5 {
                indices.remove(i);
                pruned = true;
                break;
            }
        }
    }

    let mut tris = Vec::with_capacity(indices.len().saturating_sub(2));
    let mut guard = 0usize;
    let max_guard = indices.len() * indices.len() + 8;

    while indices.len() > 3 && guard < max_guard {
        guard += 1;
        let m = indices.len();
        let mut ear_found = false;

        for i in 0..m {
            let prev = indices[(i + m - 1) % m];
            let curr = indices[i];
            let next = indices[(i + 1) % m];
            let a = poly[prev];
            let b = poly[curr];
            let c = poly[next];

            if cross2(a, b, c) <= 1e-6 {
                continue;
            }

            let mut contains = false;
            for &other in &indices {
                if other == prev || other == curr || other == next {
                    continue;
                }
                if point_in_tri(poly[other], a, b, c) {
                    contains = true;
                    break;
                }
            }

            if !contains {
                tris.push([prev, curr, next]);
                indices.remove(i);
                ear_found = true;
                break;
            }
        }

        if !ear_found {
            // Fallback: pick vertex with largest positive cross product (strictly convex ear)
            let m = indices.len();
            let mut best = None;
            let mut best_area = 1e-6f32;
            for i in 0..m {
                let prev = indices[(i + m - 1) % m];
                let curr = indices[i];
                let next = indices[(i + 1) % m];
                let area = cross2(poly[prev], poly[curr], poly[next]);
                if area > best_area {
                    best_area = area;
                    best = Some(i);
                }
            }
            if let Some(best_i) = best {
                let prev = indices[(best_i + m - 1) % m];
                let curr = indices[best_i];
                let next = indices[(best_i + 1) % m];
                tris.push([prev, curr, next]);
                indices.remove(best_i);
            } else {
                break;
            }
        }
    }

    if indices.len() == 3 {
        let a = poly[indices[0]];
        let b = poly[indices[1]];
        let c = poly[indices[2]];
        if cross2(a, b, c) > 1e-6 {
            tris.push([indices[0], indices[1], indices[2]]);
        }
    }

    tris
}

/// Resample a 2D polyline at approximately `step` meter intervals.
pub fn resample_polyline(pts: &[[f32; 2]], step: f32) -> Vec<[f32; 2]> {
    if pts.len() < 2 || step <= 1e-3 {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    for i in 1..pts.len() {
        let a = pts[i - 1];
        let b = pts[i];
        let d = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = ((d / step).round() as usize).max(1);
        for k in 1..=n {
            let t = k as f32 / n as f32;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    out
}

/// Left-hand unit normals for a 2D polyline in map space (points north for eastbound polyline).
pub fn polyline_normals(pts: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let n = pts.len();
    if n == 0 {
        return Vec::new();
    }
    (0..n)
        .map(|i| {
            let a = pts[i.saturating_sub(1)];
            let b = pts[(i + 1).min(n - 1)];
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let l = dx.hypot(dy).max(1e-5);
            [-dy / l, dx / l]
        })
        .collect()
}

/// Multiply RGB channels of a color by `factor`, clamping to `[0, 1]`.
#[inline]
pub fn shade_color(c: [f32; 4], factor: f32) -> [f32; 4] {
    [
        (c[0] * factor).clamp(0.0, 1.0),
        (c[1] * factor).clamp(0.0, 1.0),
        (c[2] * factor).clamp(0.0, 1.0),
        c[3],
    ]
}

/// Linearly interpolate two RGBA colors.
#[inline]
pub fn lerp_color(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

/// Parse `#rrggbb` with fallback.
#[inline]
pub fn hex_rgb(hex: &str) -> [f32; 4] {
    geet_data::parse_hex_color(hex).unwrap_or([0.8, 0.8, 0.78, 1.0])
}
