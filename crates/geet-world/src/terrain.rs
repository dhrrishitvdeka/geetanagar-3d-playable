use crate::mesh::{hex_rgb, lerp_color, shade_color, SectorAccumulator};
use crate::{MaterialKind, QualityPreset, Vertex};
use geet_data::{class_id, hash2, map_to_world, point_in_poly, GeoData};
use glam::Vec3;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::f32::consts::FRAC_PI_2;

/// Forest polygon on the ridge north of Mother Teresa Rd (from `src/veg/zones.js`).
pub const FOREST_POLY: &[[f32; 2]] = &[
    [16.0, -36.0],
    [200.0, -34.0],
    [232.0, 100.0],
    [205.0, 214.0],
    [-62.0, 214.0],
    [-62.0, 24.0],
    [16.0, 24.0],
];

/// Forest floor blend factor in `0..=1` (matching `veg/zones.js` `forestAmt`).
pub fn forest_amt(x: f32, y: f32, h: f32) -> f32 {
    let jx = (hash2((x / 120.0).floor(), (y / 120.0).floor()) - 0.5) * 8.0;
    let jy = (hash2((x / 120.0).floor() + 7.3, (y / 120.0).floor() + 3.1) - 0.5) * 8.0;
    if point_in_poly(x + jx, y + jy, FOREST_POLY) {
        return 1.0;
    }
    let t = ((h - 2.5) / 3.0).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn fbm(x: f32, y: f32) -> f32 {
    let mut v = 0.0;
    let mut a = 1.0;
    let mut f = 1.0;
    for o in 0..4 {
        let sx = x * f;
        let sy = y * f;
        let ix = sx.floor();
        let iy = sy.floor();
        let fx = sx - ix;
        let fy = sy - iy;
        let u = fx * fx * (3.0 - 2.0 * fx);
        let w = fy * fy * (3.0 - 2.0 * fy);
        let ox = o as f32 * 17.0;
        let oy = o as f32 * 31.0;
        let n00 = hash2(ix + ox, iy - oy);
        let n10 = hash2(ix + 1.0 + ox, iy - oy);
        let n01 = hash2(ix + ox, iy + 1.0 - oy);
        let n11 = hash2(ix + 1.0 + ox, iy + 1.0 - oy);
        v += a * ((n00 * (1.0 - u) + n10 * u) * (1.0 - w) + (n01 * (1.0 - u) + n11 * u) * w);
        a *= 0.5;
        f *= 2.1;
    }
    v / 1.875
}

#[inline]
fn rect_dist(bounds: [f32; 4], x: f32, y: f32) -> f32 {
    let dx = (bounds[0] - x).max(0.0).max(x - bounds[1]);
    let dy = (bounds[2] - y).max(0.0).max(y - bounds[3]);
    dx.hypot(dy)
}

/// Outer terrain elevation smoothly blended to inner DEM at `geo.bounds`.
pub fn outer_h(geo: &GeoData, x: f32, y: f32) -> f32 {
    let b = geo.bounds;
    let cx = x.clamp(b[0], b[1]);
    let cy = y.clamp(b[2], b[3]);
    let d = rect_dist(b, x, y);
    let t = (d / 250.0).min(1.0);
    let k = t * t * (3.0 - 2.0 * t);
    let inner = geo.h_at(cx, cy);
    let outer = geo.outer_h_at(x, y).max(-6.0);
    inner * (1.0 - k) + outer * k
}

#[inline]
fn urban_density(x: f32, y: f32) -> f32 {
    let rr = x.hypot(y);
    ((fbm(x / 420.0 + 7.0, y / 420.0 - 4.0) - 0.47) * 3.5).clamp(0.0, 1.0) * (-rr / 2600.0).exp()
}

/// Precomputed 2D chamfer distance fields (4 m grid) for fast, smooth urban-ground
/// proximity queries across the entire inner terrain mesh.
struct UrbanField {
    x0: f32,
    y0: f32,
    cell: f32,
    nx: usize,
    ny: usize,
    dist_commercial: Vec<f32>,
    dist_urban: Vec<f32>,
}

impl UrbanField {
    fn build(geo: &GeoData) -> Self {
        let [x0, x1, y0, y1] = geo.bounds;
        let cell = 4.0f32;
        let nx = (((x1 - x0) / cell).ceil() as usize + 1).max(2);
        let ny = (((y1 - y0) / cell).ceil() as usize + 1).max(2);
        let total = nx * ny;
        let mut dist_commercial = vec![1e6f32; total];
        let mut dist_urban = vec![1e6f32; total];

        let stamp = |grid: &mut [f32], x: f32, y: f32, radius_m: f32| {
            let ci = ((x - x0) / cell).round() as isize;
            let cj = ((y - y0) / cell).round() as isize;
            let r_cells = (radius_m / cell).ceil() as isize;
            let r2 = radius_m * radius_m;
            for dj in -r_cells..=r_cells {
                let jj = cj + dj;
                if jj < 0 || jj >= ny as isize {
                    continue;
                }
                for di in -r_cells..=r_cells {
                    let ii = ci + di;
                    if ii < 0 || ii >= nx as isize {
                        continue;
                    }
                    let d2 = (di as f32 * cell).powi(2) + (dj as f32 * cell).powi(2);
                    if d2 <= r2 {
                        grid[jj as usize * nx + ii as usize] = 0.0;
                    }
                }
            }
        };

        // 1. Seed from cls raster (SHOP -> commercial, BUILDING/SHOP/ROAD -> urban)
        for j in 0..ny {
            let y = y0 + j as f32 * cell;
            for i in 0..nx {
                let x = x0 + i as f32 * cell;
                let c = geo.cls_at(x, y);
                let idx = j * nx + i;
                if c == class_id::SHOP {
                    dist_commercial[idx] = 0.0;
                    dist_urban[idx] = 0.0;
                } else if c == class_id::BUILDING || c == class_id::ROAD {
                    dist_urban[idx] = 0.0;
                }
            }
        }

        // 2. Seed Mother Teresa Rd corridor as major commercial arterial
        for seg in geo.main_road.windows(2) {
            let a = seg[0];
            let b = seg[1];
            let d = (b[0] - a[0]).hypot(b[1] - a[1]);
            let steps = ((d / cell).ceil() as usize).max(1);
            for k in 0..=steps {
                let t = k as f32 / steps as f32;
                let px = a[0] + (b[0] - a[0]) * t;
                let py = a[1] + (b[1] - a[1]) * t;
                let hw = (a[2] * 0.5).clamp(6.0, 12.0);
                stamp(&mut dist_commercial, px, py, hw);
                stamp(&mut dist_urban, px, py, hw);
            }
        }

        // 3. Seed all roads (major commercial arterials into commercial + urban; lanes into urban)
        for road in &geo.roads {
            if road.p.len() < 2 {
                continue;
            }
            let name_lc = road
                .name
                .as_deref()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let is_commercial_road = road.w >= 8.5
                || name_lc.contains("baruah")
                || name_lc.contains("zoo")
                || name_lc.contains("mother teresa")
                || name_lc.contains("hengerabari")
                || name_lc.contains("flyover")
                || name_lc.contains("narikalbari")
                || name_lc.contains("railway colony");
            let r_stamp = (road.w * 0.5).clamp(2.5, 9.0);
            for seg in road.p.windows(2) {
                let a = seg[0];
                let b = seg[1];
                let d = (b[0] - a[0]).hypot(b[1] - a[1]);
                let steps = ((d / cell).ceil() as usize).max(1);
                for k in 0..=steps {
                    let t = k as f32 / steps as f32;
                    let px = a[0] + (b[0] - a[0]) * t;
                    let py = a[1] + (b[1] - a[1]) * t;
                    stamp(&mut dist_urban, px, py, r_stamp);
                    if is_commercial_road {
                        stamp(&mut dist_commercial, px, py, r_stamp + 2.0);
                    }
                }
            }
        }

        // 4. Seed all buildings (shops/storefronts into commercial + urban; residential into urban)
        for (idx, b) in geo.buildings.iter().enumerate() {
            if b.p.len() < 3 {
                continue;
            }
            let is_shop = b.k == class_id::SHOP
                || geo.storefront_profiles.contains_key(&idx)
                || geo
                    .building_overrides
                    .get(&idx)
                    .and_then(|ov| ov.shops)
                    .unwrap_or(false);
            stamp(&mut dist_urban, b.c[0], b.c[1], 4.0);
            if is_shop {
                stamp(&mut dist_commercial, b.c[0], b.c[1], 6.0);
            }
            for &pt in &b.p {
                stamp(&mut dist_urban, pt[0], pt[1], 2.0);
                if is_shop {
                    stamp(&mut dist_commercial, pt[0], pt[1], 4.0);
                }
            }
        }

        // 5. Seed known commercial plazas/hubs (Central Mall, Zoo Road Tiniali, Narikalbari)
        stamp(&mut dist_commercial, -1058.3, -893.3, 38.0); // Central Mall apron
        stamp(&mut dist_commercial, -1253.7, 209.1, 28.0); // Zoo Road Tiniali
        stamp(&mut dist_commercial, -960.0, -320.0, 20.0); // Narikalbari market node

        // 2-pass 3x3 chamfer Euclidean distance transform
        Self::chamfer_transform(&mut dist_commercial, nx, ny, cell);
        Self::chamfer_transform(&mut dist_urban, nx, ny, cell);

        Self {
            x0,
            y0,
            cell,
            nx,
            ny,
            dist_commercial,
            dist_urban,
        }
    }

    fn chamfer_transform(grid: &mut [f32], nx: usize, ny: usize, step: f32) {
        let diag = step * std::f32::consts::SQRT_2;
        // Forward sweep
        for j in 0..ny {
            let row = j * nx;
            for i in 0..nx {
                let mut d = grid[row + i];
                if i > 0 {
                    d = d.min(grid[row + i - 1] + step);
                }
                if j > 0 {
                    let prev = (j - 1) * nx;
                    d = d.min(grid[prev + i] + step);
                    if i > 0 {
                        d = d.min(grid[prev + i - 1] + diag);
                    }
                    if i + 1 < nx {
                        d = d.min(grid[prev + i + 1] + diag);
                    }
                }
                grid[row + i] = d;
            }
        }
        // Backward sweep
        for j in (0..ny).rev() {
            let row = j * nx;
            for i in (0..nx).rev() {
                let mut d = grid[row + i];
                if i + 1 < nx {
                    d = d.min(grid[row + i + 1] + step);
                }
                if j + 1 < ny {
                    let next = (j + 1) * nx;
                    d = d.min(grid[next + i] + step);
                    if i > 0 {
                        d = d.min(grid[next + i - 1] + diag);
                    }
                    if i + 1 < nx {
                        d = d.min(grid[next + i + 1] + diag);
                    }
                }
                grid[row + i] = d;
            }
        }
    }

    #[inline]
    fn sample_grid(&self, grid: &[f32], x: f32, y: f32) -> f32 {
        let fx = ((x - self.x0) / self.cell).clamp(0.0, self.nx as f32 - 1.001);
        let fy = ((y - self.y0) / self.cell).clamp(0.0, self.ny as f32 - 1.001);
        let i = fx.floor() as usize;
        let j = fy.floor() as usize;
        let u = fx - i as f32;
        let v = fy - j as f32;
        let n = self.nx;
        let a = grid[j * n + i];
        let b = grid[j * n + i + 1];
        let c = grid[(j + 1) * n + i];
        let d = grid[(j + 1) * n + i + 1];
        (a * (1.0 - u) + b * u) * (1.0 - v) + (c * (1.0 - u) + d * u) * v
    }

    #[inline]
    fn dist_commercial(&self, x: f32, y: f32) -> f32 {
        self.sample_grid(&self.dist_commercial, x, y)
    }

    #[inline]
    fn dist_urban(&self, x: f32, y: f32) -> f32 {
        self.sample_grid(&self.dist_urban, x, y)
    }
}

fn terrain_color(geo: &GeoData, urban: &UrbanField, x: f32, y: f32, h: f32) -> [f32; 4] {
    let c = geo.cls_at(x, y);

    // Local terrain slope for distinguishing flat urban ground vs steep Guwahati hills
    let sx = (geo.h_at(x + 2.5, y) - geo.h_at(x - 2.5, y)) / 5.0;
    let sy = (geo.h_at(x, y + 2.5) - geo.h_at(x, y - 2.5)) / 5.0;
    let slope = sx.hypot(sy);

    // Authentic Guwahati palette
    let tropical_grass = [0.24, 0.34, 0.17, 1.0];
    let lush_park = [0.26, 0.42, 0.19, 1.0];
    let hill_green = [0.27, 0.38, 0.18, 1.0];
    let forest_floor = [0.22, 0.31, 0.15, 1.0];
    let field_clay = [0.65, 0.45, 0.31, 1.0];
    let laterite_cut = [0.64, 0.38, 0.24, 1.0];

    let paver_light = [0.52, 0.50, 0.47, 1.0];
    let paver_dark = [0.46, 0.44, 0.42, 1.0];
    let laterite_earth = [0.48, 0.39, 0.31, 1.0];
    let courtyard_conc = [0.50, 0.48, 0.44, 1.0];

    // Geetanagar Field: preserve iconic red-ochre clay pitch
    if c == class_id::FIELD {
        let wear = fbm(x / 18.0, y / 18.0);
        let col = lerp_color(field_clay, [0.58, 0.41, 0.28, 1.0], wear * 0.45);
        let n = (hash2((x * 0.4).floor(), (y * 0.4).floor()) - 0.5) * 0.06;
        return shade_color(col, 1.0 + n);
    }

    // Protected green civic parks & Assam State Zoo forest
    let near_shraddhanjali = (x + 1085.1).hypot(y + 1005.1) < 74.0;
    let near_zoo_forest = (x + 927.8).hypot(y + 1138.2) < 195.0;
    let is_built_cls = c == class_id::ROAD || c == class_id::BUILDING || c == class_id::SHOP;
    let is_protected_green = c == class_id::PARK
        || (!is_built_cls && (near_shraddhanjali || near_zoo_forest || point_in_poly(x, y, &geo.park_poly)));

    if is_protected_green {
        let foliage_n = fbm(x / 26.0 + 1.3, y / 26.0 - 2.7);
        let mut col = lerp_color(forest_floor, lush_park, 0.35 + foliage_n * 0.65);
        if slope > 0.26 {
            let cut_k = smoothstep(0.26, 0.62, slope) * (0.45 + 0.40 * fbm(x / 14.0, y / 14.0));
            col = lerp_color(col, laterite_cut, cut_k.clamp(0.0, 0.72));
        }
        let n = (hash2((x * 0.4).floor(), (y * 0.4).floor()) - 0.5) * 0.08
            + (hash2((x / 11.0).floor(), (y / 11.0).floor()) - 0.5) * 0.08;
        return shade_color(col, 1.0 + n);
    }

    // Natural tropical hillside / forest baseline (subdued deep Assam green, never neon lawn)
    let fa = if c == class_id::YARD || c == class_id::OUTSIDE {
        forest_amt(x, y, h)
    } else {
        0.0
    };
    let hill_var = fbm(x / 32.0, y / 32.0);
    let mut col = lerp_color(tropical_grass, hill_green, hill_var);
    if fa > 0.0 {
        col = lerp_color(col, forest_floor, fa * 0.85);
    }

    // Urban proximity blending on flat / gentle slopes (keep steep hills slope > 0.24 green + laterite)
    let flat_weight = 1.0 - smoothstep(0.16, 0.26, slope);
    let forest_damp = 1.0 - smoothstep(0.38, 0.82, fa);
    let urban_mask = flat_weight * forest_damp;

    if urban_mask > 0.01 {
        let d_urb = urban.dist_urban(x, y);
        let d_comm = urban.dist_commercial(x, y);

        // Residential yards: warm Guwahati laterite earth, packed gravel & concrete courtyards
        // mixed with subtle organic patches of tropical grass
        let mut res_prox = (1.0 - smoothstep(2.0, 26.0, d_urb)) * urban_mask;
        if c == class_id::BUILDING {
            res_prox = res_prox.max(0.88 * flat_weight);
        }
        if res_prox > 0.01 {
            let yard_n = fbm(x / 20.0 + 3.1, y / 20.0 - 1.7);
            let close_bldg = 1.0 - smoothstep(1.5, 9.5, d_urb);
            let conc_mix = (yard_n * 0.55 + close_bldg * 0.45).clamp(0.0, 0.85);
            let mut res_ground = lerp_color(laterite_earth, courtyard_conc, conc_mix);

            // Subtle patches of tropical grass in residential yards (never uniform lawn)
            let grass_patch =
                smoothstep(0.56, 0.78, fbm(x / 18.0 - 5.4, y / 18.0 + 2.9)) * (1.0 - close_bldg * 0.75);
            res_ground = lerp_color(res_ground, tropical_grass, grass_patch * 0.55);

            col = lerp_color(col, res_ground, res_prox);
        }

        // Commercial corridors (Zoo Rd / RG Baruah Rd, Mother Teresa Rd, Central Mall, Narikalbari):
        // weathered grey concrete & interlocking paver aprons ([0.52, 0.50, 0.47] to [0.46, 0.44, 0.42])
        let mut comm_prox = (1.0 - smoothstep(3.0, 30.0, d_comm)) * urban_mask;
        if c == class_id::SHOP || c == class_id::ROAD {
            comm_prox = comm_prox.max(0.90 * flat_weight);
        }
        if comm_prox > 0.01 {
            let paver_macro = fbm(x / 16.0 - 2.3, y / 16.0 + 4.1);
            let paver_tile = hash2((x / 3.2).floor(), (y / 3.2).floor());
            let paver_t = (paver_macro * 0.65 + paver_tile * 0.35).clamp(0.0, 1.0);
            let paver_col = lerp_color(paver_dark, paver_light, paver_t);
            col = lerp_color(col, paver_col, comm_prox);
        }
    }

    // Expose authentic Guwahati red-ochre laterite soil on steep hillside cuts (slope > 0.24)
    if slope > 0.24 {
        let cut_noise = 0.55 + 0.45 * fbm(x / 15.0 + 4.2, y / 15.0 - 3.6);
        let k = (smoothstep(0.24, 0.58, slope) * cut_noise).clamp(0.0, 0.76);
        col = lerp_color(col, laterite_cut, k);
    }

    let n = (hash2((x * 0.4).floor(), (y * 0.4).floor()) - 0.5) * 0.07
        + (hash2((x / 11.0).floor(), (y / 11.0).floor()) - 0.5) * 0.08;
    shade_color(col, 1.0 + n)
}

#[inline]
fn terrain_normal(geo: &GeoData, x: f32, y: f32, eps: f32) -> [f32; 3] {
    let dh_dx = (geo.h_at(x + eps, y) - geo.h_at(x - eps, y)) / (2.0 * eps);
    let dh_dy = (geo.h_at(x, y + eps) - geo.h_at(x, y - eps)) / (2.0 * eps);
    let n = Vec3::new(-dh_dx, 1.0, dh_dy).normalize_or_zero();
    [n.x, n.y, n.z]
}

#[inline]
fn outer_normal(geo: &GeoData, x: f32, y: f32, eps: f32) -> [f32; 3] {
    let dh_dx = (outer_h(geo, x + eps, y) - outer_h(geo, x - eps, y)) / (2.0 * eps);
    let dh_dy = (outer_h(geo, x, y + eps) - outer_h(geo, x, y - eps)) / (2.0 * eps);
    let n = Vec3::new(-dh_dx, 1.0, dh_dy).normalize_or_zero();
    [n.x, n.y, n.z]
}

fn build_inner_terrain(geo: &GeoData, quality: QualityPreset) -> SectorAccumulator {
    let step = match quality {
        QualityPreset::High => 3.0,
        QualityPreset::Medium => 4.5,
        QualityPreset::Low => 6.0,
    };
    let urban = UrbanField::build(geo);

    let [x0, x1, y0, y1] = geo.bounds;
    let nx = (((x1 - x0) / step).ceil() as usize).max(2);
    let ny = (((y1 - y0) / step).ceil() as usize).max(2);
    let dx = (x1 - x0) / nx as f32;
    let dy = (y1 - y0) / ny as f32;

    // Precompute grid vertices in parallel rows
    let grid: Vec<Vec<Vertex>> = (0..=ny)
        .into_par_iter()
        .map(|j| {
            let y = y0 + j as f32 * dy;
            let mut row = Vec::with_capacity(nx + 1);
            for i in 0..=nx {
                let x = x0 + i as f32 * dx;
                let h = geo.h_at(x, y);
                let p = map_to_world(x, y, h);
                let normal = terrain_normal(geo, x, y, dx.min(2.5));
                let color = terrain_color(geo, &urban, x, y, h);
                row.push(Vertex {
                    pos: p.to_array(),
                    normal,
                    uv: [(x - x0) / 16.0, (y - y0) / 16.0],
                    color,
                });
            }
            row
        })
        .collect();

    // Emit quads in parallel row bands into SectorAccumulators
    let band_size = 16usize;
    let num_bands = ny.div_ceil(band_size);
    (0..num_bands)
        .into_par_iter()
        .map(|band| {
            let j_start = band * band_size;
            let j_end = (j_start + band_size).min(ny);
            let mut acc = SectorAccumulator::new();
            for j in j_start..j_end {
                let r0 = &grid[j];
                let r1 = &grid[j + 1];
                for i in 0..nx {
                    let v00 = r0[i];
                    let v10 = r0[i + 1];
                    let v11 = r1[i + 1];
                    let v01 = r1[i];

                    let cx = 0.25 * (v00.pos[0] + v10.pos[0] + v11.pos[0] + v01.pos[0]);
                    let cz = 0.25 * (v00.pos[2] + v10.pos[2] + v11.pos[2] + v01.pos[2]);
                    let macro_sec = (
                        (cx / 1000.0).floor() as i32 * 10,
                        (-cz / 1000.0).floor() as i32 * 10,
                    );
                    let mesh = acc
                        .buckets
                        .entry((macro_sec, MaterialKind::Terrain))
                        .or_default();
                    let base = mesh.vertices.len() as u32;
                    mesh.vertices.extend_from_slice(&[v00, v10, v11, v01]);
                    // In world space: v00=(x,h,-y), v10=(x+dx,h,-y), v11=(x+dx,h,-(y+dy)), v01=(x,h,-(y+dy))
                    // (v10 - v00) = (+dx, 0, 0), (v11 - v00) = (+dx, 0, -dy) -> cross = (0, +dx*dy, 0) = +Y (CCW up!)
                    mesh.indices.extend_from_slice(&[
                        base,
                        base + 1,
                        base + 2,
                        base,
                        base + 2,
                        base + 3,
                    ]);
                }
            }
            acc
        })
        .reduce(SectorAccumulator::new, |mut a, b| {
            a.merge(b);
            a
        })
}

fn build_outer_hills(geo: &GeoData, quality: QualityPreset) -> SectorAccumulator {
    let n = match quality {
        QualityPreset::High => 160usize,
        QualityPreset::Medium => 120usize,
        QualityPreset::Low => 84usize,
    };
    let span = 8400.0f32;
    let half = span * 0.5;
    let step = span / n as f32;
    let b = geo.bounds;

    let forest = hex_rgb("#354d2a");
    let forest2 = hex_rgb("#425c31");
    let green = hex_rgb("#4a6234");
    let dusty = hex_rgb("#7e7462");
    let roofy = hex_rgb("#888278");

    let inside_inner =
        |x: f32, y: f32| x > b[0] + 2.0 && x < b[1] - 2.0 && y > b[2] + 2.0 && y < b[3] - 2.0;

    let grid: Vec<Vec<(Vertex, bool)>> = (0..=n)
        .into_par_iter()
        .map(|j| {
            let y = -half + j as f32 * step;
            let mut row = Vec::with_capacity(n + 1);
            for i in 0..=n {
                let x = -half + i as f32 * step;
                let ins = inside_inner(x, y);
                let h = if ins {
                    geo.h_at(x, y) - 0.5
                } else {
                    outer_h(geo, x, y)
                };
                let r = x.hypot(y);
                let col = if h > 12.0 || r > 2600.0 {
                    lerp_color(forest, forest2, fbm(x / 300.0, y / 300.0))
                } else {
                    let u = urban_density(x, y);
                    let c0 = lerp_color(green, forest, fbm(x / 140.0, y / 140.0) * 0.55);
                    let c1 = lerp_color(c0, dusty, (0.25 + u * 0.55).min(0.82));
                    lerp_color(c1, roofy, u * u * 0.35)
                };
                let crown = 0.85 + 0.3 * hash2((x / 31.0).floor(), (y / 31.0).floor());
                let v = Vertex {
                    pos: map_to_world(x, y, h).to_array(),
                    normal: outer_normal(geo, x, y, step * 0.5),
                    uv: [x / 120.0, y / 120.0],
                    color: shade_color(col, crown),
                };
                row.push((v, ins));
            }
            row
        })
        .collect();

    let mut acc = SectorAccumulator::new();
    for j in 0..n {
        for i in 0..n {
            let (v00, i00) = grid[j][i];
            let (v10, i10) = grid[j][i + 1];
            let (v11, i11) = grid[j + 1][i + 1];
            let (v01, i01) = grid[j + 1][i];
            if i00 && i10 && i11 && i01 {
                continue;
            }
            let cx = 0.25 * (v00.pos[0] + v10.pos[0] + v11.pos[0] + v01.pos[0]);
            let cz = 0.25 * (v00.pos[2] + v10.pos[2] + v11.pos[2] + v01.pos[2]);
            let macro_sec = (
                (cx / 1000.0).floor() as i32 * 10,
                (-cz / 1000.0).floor() as i32 * 10,
            );
            let mesh = acc
                .buckets
                .entry((macro_sec, MaterialKind::Terrain))
                .or_default();
            let base = mesh.vertices.len() as u32;
            mesh.vertices.extend_from_slice(&[v00, v10, v11, v01]);
            mesh.indices.extend_from_slice(&[
                base,
                base + 1,
                base + 2,
                base,
                base + 2,
                base + 3,
            ]);
        }
    }
    acc
}

#[inline]
fn outer_plan_hash(x: f32, y: f32, salt: f32) -> f32 {
    let n = (x * 127.1 + y * 311.7 + salt * 74.7).sin() * 43758.5453;
    n - n.floor()
}

struct OuterHouse {
    x: f32,
    y: f32,
    ground: f32,
    width: f32,
    depth: f32,
    angle: f32,
    floors: u8,
    pitched: bool,
    palette: usize,
    variation: f32,
}

fn build_peripheral_houses(geo: &GeoData, quality: QualityPreset) -> SectorAccumulator {
    let keep = match quality {
        QualityPreset::Low => 0.20,
        QualityPreset::Medium => 0.45,
        QualityPreset::High => 0.75,
    };
    let tile = 144.0f32;
    let cell = 48.0f32;
    let b = geo.bounds;
    let mut occupied: FxHashMap<(i32, i32), Vec<(f32, f32, f32)>> = FxHashMap::default();
    let mut houses: Vec<OuterHouse> = Vec::with_capacity(2000);

    for ty in -14..=13 {
        for tx in -14..=13 {
            let cluster = outer_plan_hash(tx as f32, ty as f32, 1.0);
            let angle = (if cluster > 0.5 { FRAC_PI_2 } else { 0.0 })
                + (outer_plan_hash(tx as f32, ty as f32, 2.0) - 0.5) * 0.22;
            let c = angle.cos();
            let s = angle.sin();

            for lane in 0..2 {
                for plot in 0..5 {
                    for side in [-1.0f32, 1.0f32] {
                        let seed = (tx * 31 + plot * 3 + side as i32 + lane * 19) as f32;
                        let rnd = |salt: f32| outer_plan_hash(seed, ty as f32, salt);
                        let rank = rnd(14.0);
                        if rank >= keep {
                            continue;
                        }
                        let width = 9.0 + rnd(3.0) * 7.0;
                        let depth = 8.0 + rnd(4.0) * 9.0;
                        let along = (plot as f32 - 2.0) * 23.0 + (rnd(5.0) - 0.5) * 1.8;
                        let across =
                            (lane as f32 - 0.5) * 68.0 + side * (6.0 + depth * 0.5 + rnd(6.0) * 1.5);
                        let x = tx as f32 * tile + along * c - across * s;
                        let y = ty as f32 * tile + along * s + across * c;
                        let radius = (width + 1.2).hypot(depth + 1.2) * 0.5;
                        let dist = rect_dist(b, x, y);
                        if x.hypot(y) + radius > 2000.0 || dist < radius + 12.0 {
                            continue;
                        }
                        let ground = outer_h(geo, x, y);
                        let density = urban_density(x, y);
                        if !ground.is_finite() || ground > 10.0 || rnd(7.0) > 0.10 + 0.90 * density
                        {
                            continue;
                        }
                        let steep = [
                            (radius, 0.0),
                            (-radius, 0.0),
                            (0.0, radius),
                            (0.0, -radius),
                        ]
                        .iter()
                        .any(|&(dx, dy)| (outer_h(geo, x + dx, y + dy) - ground).abs() > 2.4);
                        if steep {
                            continue;
                        }
                        let cx = (x / cell).floor() as i32;
                        let cy = (y / cell).floor() as i32;
                        let mut overlap = false;
                        'check: for dx in -1..=1 {
                            for dy in -1..=1 {
                                if let Some(list) = occupied.get(&(cx + dx, cy + dy)) {
                                    for &(ox, oy, orad) in list {
                                        if (x - ox).hypot(y - oy) < radius + orad + 1.5 {
                                            overlap = true;
                                            break 'check;
                                        }
                                    }
                                }
                            }
                        }
                        if overlap {
                            continue;
                        }
                        let floors = if rnd(8.0) < 0.27 {
                            1
                        } else if rnd(9.0) < 0.87 {
                            2 + (rnd(10.0) * 3.0) as u8
                        } else {
                            5
                        };
                        let pitched = floors == 1 && rnd(11.0) < 0.85;
                        houses.push(OuterHouse {
                            x,
                            y,
                            ground,
                            width,
                            depth,
                            angle,
                            floors,
                            pitched,
                            palette: ((cluster * 5.0) as usize).min(4),
                            variation: rnd(13.0),
                        });
                        occupied.entry((cx, cy)).or_default().push((x, y, radius));
                        if houses.len() >= 2500 {
                            break;
                        }
                    }
                }
            }
        }
    }

    let wall_pal = [
        hex_rgb("#d9d0bb"),
        hex_rgb("#c3cfc5"),
        hex_rgb("#d9c0ac"),
        hex_rgb("#d6d4c9"),
        hex_rgb("#cec49d"),
    ];
    let tin_pal = [
        hex_rgb("#8b5444"),
        hex_rgb("#657b88"),
        hex_rgb("#657b60"),
        hex_rgb("#9b5747"),
    ];
    let flat_roof = hex_rgb("#949188");

    houses
        .par_chunks(64)
        .map(|chunk| {
            let mut acc = SectorAccumulator::new();
            for h in chunk {
                let wc = wall_pal[h.palette];
                let rc = if h.pitched {
                    tin_pal[((h.variation * tin_pal.len() as f32) as usize).min(tin_pal.len() - 1)]
                } else {
                    flat_roof
                };
                let height = h.floors as f32 * 3.1 + 0.45;
                acc.push_oriented_box_map(
                    MaterialKind::Building,
                    h.x,
                    h.y,
                    h.ground - 0.5,
                    h.ground + height,
                    h.width,
                    h.depth,
                    h.angle,
                    wc,
                );
                acc.push_oriented_box_map(
                    MaterialKind::Building,
                    h.x,
                    h.y,
                    h.ground + height,
                    h.ground + height + if h.pitched { 0.8 } else { 0.25 },
                    h.width + 0.5,
                    h.depth + 0.5,
                    h.angle,
                    rc,
                );
            }
            acc
        })
        .reduce(SectorAccumulator::new, |mut a, b| {
            a.merge(b);
            a
        })
}

/// Build inner high-res DEM terrain, outer Guwahati hills, and peripheral distant houses.
pub fn build_terrain(geo: &GeoData, quality: QualityPreset) -> SectorAccumulator {
    let ((mut inner, outer), houses) = rayon::join(
        || {
            rayon::join(
                || build_inner_terrain(geo, quality),
                || build_outer_hills(geo, quality),
            )
        },
        || build_peripheral_houses(geo, quality),
    );
    inner.merge(outer);
    inner.merge(houses);
    inner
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
    fn urban_ground_colors_and_protected_greens() {
        let geo = load_geo();
        let urban = UrbanField::build(&geo);

        let sample = |x: f32, y: f32| {
            let h = geo.h_at(x, y);
            terrain_color(&geo, &urban, x, y, h)
        };

        // Central Mall & RG Baruah Rd: neutral weathered concrete/paver (not green)
        let mall = sample(-1058.3, -893.3);
        let rg = sample(-1135.0, -440.0);
        assert!(
            (mall[0] - mall[1]).abs() < 0.08 && mall[0] > 0.40 && mall[0] < 0.60,
            "Central Mall ground should be weathered concrete/paver, got {:?}",
            mall
        );
        assert!(
            (rg[0] - rg[1]).abs() < 0.08 && rg[0] > 0.40 && rg[0] < 0.60,
            "RG Baruah Rd ground should be weathered concrete/paver, got {:?}",
            rg
        );

        // Geetanagar Field: red-ochre clay pitch (R > G > B)
        let fc = geo.field_center();
        let field = sample(fc.x, fc.y);
        assert!(
            field[0] > field[1] && field[1] > field[2],
            "Geetanagar Field should be red-ochre clay, got {:?}",
            field
        );

        // Shraddhanjali Kanan & Assam State Zoo: lush green (G > R and G > B)
        let kanan = sample(-1085.1, -1005.1);
        let zoo = sample(-900.0, -1160.0);
        assert!(
            kanan[1] > kanan[0] + 0.06 && kanan[1] > kanan[2] + 0.06,
            "Shraddhanjali Kanan should remain lush green, got {:?}",
            kanan
        );
        assert!(
            zoo[1] > zoo[0] + 0.06 && zoo[1] > zoo[2] + 0.06,
            "Assam State Zoo should remain lush green, got {:?}",
            zoo
        );

        let res = sample(-100.0, -150.0);
        println!(
            "Terrain color audit | Central Mall={:?} | RG Baruah={:?} | Res Yard={:?} | Field={:?} | Kanan={:?} | Zoo={:?}",
            mall, rg, res, field, kanan, zoo
        );
    }
}
