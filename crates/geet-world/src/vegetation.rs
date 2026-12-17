use crate::landmarks::in_view_wedge;
use crate::mesh::{hex_rgb, resample_polyline, shade_color};
use crate::terrain::forest_amt;
use crate::{DeckSpec, InstanceBatch, InstanceKind, InstanceRaw, QualityPreset};
use geet_data::{class_id, map_to_world, point_in_poly, GeoData, Rng, MANDIR};
use glam::{Mat4, Quat, Vec3};
use rayon::prelude::*;
use std::f32::consts::TAU;

/// Bharalu River centerline matching `landmarks.rs` so riparian palm/tree groves hug both banks.
const BHARALU_RIVER_PTS: &[[f32; 2]] = &[
    [-1480.0, -560.0],
    [-1435.0, -640.0],
    [-1385.0, -730.0],
    [-1340.0, -815.0],
    [-1310.0, -880.0],
    [-1270.0, -960.0],
    [-1225.0, -1040.0],
    [-1175.0, -1120.0],
    [-1130.0, -1210.0],
];

fn in_mandir_clear(x: f32, y: f32) -> bool {
    let m = MANDIR;
    (x > m.x0 - 3.0 && x < m.x1 + 3.0 && y > m.stair_foot - 2.0 && y < m.stair_top + 4.0)
        || ((x - m.gx).abs() < 3.5 && y > m.stair_top && y < m.back + 6.0)
        || ((x - m.gx).abs() < 9.5 && (y - (m.back - 1.0)).abs() < 8.5)
}

fn on_untraced_road(x: f32, y: f32) -> bool {
    x > -500.0 && x < -488.0 && y > -60.0 && y < -26.0
}

/// Assam State Zoo cum Botanical Garden forested reserve east of RG Baruah Rd.
#[inline]
fn in_zoo_forest(x: f32, y: f32) -> bool {
    x > -920.0 && x < -380.0 && y > -1245.0 && y < -760.0
}

/// Shraddhanjali Kanan botanical park grounds around (-1085.1, -1005.1).
#[inline]
fn in_shraddhanjali_kanan(x: f32, y: f32) -> bool {
    let d = (x + 1085.1).hypot(y + 1005.1);
    d >= 12.5 && d <= 68.0
}

/// Residential Narikalbari & Ambikagiri Nagar compound zone rich in betel-nut palms (tamul gach).
#[inline]
fn in_narikalbari_zone(x: f32, y: f32) -> bool {
    x > -1220.0 && x < -550.0 && y > -720.0 && y < 40.0
}

/// Distance from `(x, y)` to the Bharalu River centerline.
fn dist_to_bharalu(x: f32, y: f32) -> f32 {
    let mut best = f32::INFINITY;
    for i in 0..BHARALU_RIVER_PTS.len() - 1 {
        let a = BHARALU_RIVER_PTS[i];
        let b = BHARALU_RIVER_PTS[i + 1];
        let abx = b[0] - a[0];
        let aby = b[1] - a[1];
        let len_sq = abx * abx + aby * aby;
        if len_sq < 1e-4 {
            continue;
        }
        let t = (((x - a[0]) * abx + (y - a[1]) * aby) / len_sq).clamp(0.0, 1.0);
        let px = a[0] + abx * t;
        let py = a[1] + aby * t;
        best = best.min((x - px).hypot(y - py));
    }
    best
}

/// Returns true when `(x, y)` is clear of buildings, shops, roads, field, mandir, deck, and landmark plazas.
fn is_tree_clear(geo: &GeoData, deck: DeckSpec, x: f32, y: f32, clearance: f32) -> bool {
    let [x0, x1, y0, y1] = geo.bounds;
    if x < x0 + 2.0 || x > x1 - 2.0 || y < y0 + 2.0 || y > y1 - 2.0 {
        return false;
    }
    let cls = geo.cls_at(x, y);
    if cls == class_id::ROAD
        || cls == class_id::BUILDING
        || cls == class_id::SHOP
        || cls == class_id::FIELD
    {
        return false;
    }
    if on_untraced_road(x, y) || in_mandir_clear(x, y) {
        return false;
    }
    if (x - deck.cx).hypot(y - deck.cy) < deck.radius + 3.0 {
        return false;
    }
    // Keep Shraddhanjali Kanan central fountain plaza & entrance walkway clear
    if (x + 1085.1).hypot(y + 1005.1) < 12.5 {
        return false;
    }
    if x > -1085.0 && x < -1052.0 && (y + 1005.1).abs() < 4.5 {
        return false;
    }
    // Keep Assam State Zoo main entrance archway & ticket kiosk forecourt clear
    if (x + 927.8).abs() < 9.5 && (y + 1138.2).abs() < 14.0 {
        return false;
    }
    // Keep Bharalu River water channel itself clear (trees belong on banks, >= 7.2m from center)
    if dist_to_bharalu(x, y) < 7.2 {
        return false;
    }

    // Ensure trunk & lower canopy stay outside adjacent buildings, shops, and roads
    let diag = clearance * 0.72;
    for [dx, dy] in [
        [clearance, 0.0],
        [-clearance, 0.0],
        [0.0, clearance],
        [0.0, -clearance],
        [diag, diag],
        [-diag, diag],
        [diag, -diag],
        [-diag, -diag],
    ] {
        let nc = geo.cls_at(x + dx, y + dy);
        if nc == class_id::BUILDING || nc == class_id::SHOP || nc == class_id::ROAD {
            return false;
        }
    }
    true
}

/// Apply the Viewpoint southern sightline wedge clamp; returns `None` if a tree here would block the view.
fn clamp_for_view_wedge(deck: DeckSpec, x: f32, y: f32, h: f32, scale_h: f32) -> Option<f32> {
    if let Some(dist) = in_view_wedge(deck, x, y) {
        let sight_top = (deck.h + 1.62) - 1.6 - dist * 0.085;
        let max_tree_h = sight_top - h;
        if max_tree_h < 3.0 {
            return None;
        }
        Some(scale_h.min(max_tree_h / 6.2).max(0.75))
    } else {
        Some(scale_h)
    }
}

fn make_instance(x: f32, y: f32, h: f32, yaw: f32, scale: Vec3, color: [f32; 4]) -> InstanceRaw {
    let model = Mat4::from_scale_rotation_translation(
        scale,
        Quat::from_rotation_y(yaw),
        map_to_world(x, y, h),
    );
    InstanceRaw {
        model: model.to_cols_array_2d(),
        color,
    }
}

/// Deterministic parallel placement of tropical Guwahati trees, betel-nut/areca palm clusters,
/// roadside avenue trees, grass tufts, and wildflowers.
pub fn build_vegetation(
    geo: &GeoData,
    deck: DeckSpec,
    quality: QualityPreset,
) -> Vec<InstanceBatch> {
    let (tree_step, grass_step, flower_chance, avenue_step) = match quality {
        QualityPreset::High => (6.6f32, 6.8f32, 0.24f32, 17.0f32),
        QualityPreset::Medium => (8.4f32, 9.2f32, 0.16f32, 20.0f32),
        QualityPreset::Low => (11.2f32, 13.0f32, 0.09f32, 26.0f32),
    };

    let [x0, x1, y0, y1] = geo.bounds;

    // Rich Assamese tropical greenery: deep emerald, monsoon olive, neem/banyan green, sunlit canopy
    let banyan_neem_pal = [
        hex_rgb("#1f5027"), // deep emerald
        hex_rgb("#285d2d"), // lush banyan green
        hex_rgb("#35682c"), // monsoon olive
        hex_rgb("#2e6b32"), // neem foliage
        hex_rgb("#467a32"), // sunlit tropical green
        hex_rgb("#3e6e2a"), // rich hill canopy
    ];
    let sal_teak_pal = [
        hex_rgb("#3a6e2e"), // tropical sal
        hex_rgb("#4e8234"), // warm sunlit leaf
        hex_rgb("#5e903a"), // bright young foliage
        hex_rgb("#2d612a"), // shaded hillside green
        hex_rgb("#487730"), // monsoon olive-green
    ];
    // Iconic Guwahati flowering trees: Krishnachura / Gulmohar (crimson-orange) & Sonaru (golden)
    let gulmohar_pal = [
        hex_rgb("#d93c26"), // fiery krishnachura crimson
        hex_rgb("#e65328"), // bright gulmohar flame orange
        hex_rgb("#cc3224"), // deep vermilion blossom
        hex_rgb("#eb6928"), // sunlit coral-orange
    ];
    let sonaru_pal = [
        hex_rgb("#ddb028"), // golden sonaru (Assam laburnum)
        hex_rgb("#e8be32"), // warm sunlit yellow blossom
    ];
    let palm_pal = [
        hex_rgb("#3d752a"), // vibrant areca/betel-nut frond
        hex_rgb("#4a8232"), // sunlit tamul gach
        hex_rgb("#2f6324"), // deep monsoon palm
        hex_rgb("#558c38"), // warm tropical frond
    ];
    let grass_pal = [
        hex_rgb("#5d8438"),
        hex_rgb("#6e9440"),
        hex_rgb("#4d7330"),
        hex_rgb("#7c9c46"),
    ];
    let flower_white = hex_rgb("#f5f4ec");
    let flower_yellow = hex_rgb("#e8c838");

    // 1. Dense hillside forest, Assam State Zoo, Shraddhanjali Kanan & residential compound groves
    let rows_t = (((y1 - y0) / tree_step).ceil() as usize).max(1);
    let cols_t = (((x1 - x0) / tree_step).ceil() as usize).max(1);

    let (mut oaks, mut birches, mut palms) = (0..rows_t)
        .into_par_iter()
        .map(|row| {
            let mut r = Rng::new(7100 + row as i32 * 97);
            let mut lo = Vec::new();
            let mut lb = Vec::new();
            let mut lp = Vec::new();
            let base_y = y0 + row as f32 * tree_step;

            for col in 0..cols_t {
                let x = x0 + col as f32 * tree_step + r.next_f32() * tree_step;
                let y = base_y + r.next_f32() * tree_step;

                if !is_tree_clear(geo, deck, x, y, 2.3) {
                    continue;
                }

                let cls = geo.cls_at(x, y);
                let h = geo.h_at(x, y);
                let fa = forest_amt(x, y, h);
                let in_park = cls == class_id::PARK;
                let in_zoo = in_zoo_forest(x, y);
                let in_kanan = in_shraddhanjali_kanan(x, y);
                let in_hill = fa > 0.45 || h > 4.5;
                let in_narikal = in_narikalbari_zone(x, y);

                let spawn_prob = if in_park {
                    // Children's Park: lush perimeter shade, keep central playground lawn open
                    let d_center = (x + 114.0).hypot(y + 101.0);
                    if d_center < 11.5 { 0.04 } else { 0.52 }
                } else if in_zoo {
                    // Assam State Zoo & Botanical Garden: dense tropical jungle canopy
                    0.88
                } else if in_kanan {
                    // Shraddhanjali Kanan botanical gardens
                    0.66
                } else if fa > 0.65 || h > 9.0 {
                    // Steep Geetanagar & Narikalbari hill slopes: thick unbroken canopy
                    0.86
                } else if in_hill {
                    // Mid-elevation foothills & forest fringes
                    0.72
                } else if in_narikal {
                    // Narikalbari & Ambikagiri residential yards: rich tropical greenery
                    0.34
                } else {
                    0.28
                };

                if r.next_f32() > spawn_prob {
                    continue;
                }

                // Natural tropical canopy scale variation (1.0x..2.2x on hills/zoo/forest)
                let raw_scale_h = if in_zoo || fa > 0.65 || h > 9.0 {
                    r.range(1.15, 2.20)
                } else if in_hill || in_kanan {
                    r.range(1.05, 1.95)
                } else if in_park {
                    r.range(1.05, 1.65)
                } else {
                    r.range(0.95, 1.60)
                };

                let Some(scale_h) = clamp_for_view_wedge(deck, x, y, h, raw_scale_h) else {
                    continue;
                };

                let yaw = r.next_f32() * TAU;
                let roll = r.next_f32();

                // Higher chance of betel-nut/areca palm (tamul gach) clusters in residential yards
                let palm_chance = if !in_park && !in_zoo && fa < 0.48 {
                    if in_narikal { 0.42 } else { 0.34 }
                } else if in_kanan {
                    0.18
                } else {
                    0.05
                };

                if roll < palm_chance {
                    // Spawn a tight cluster of 1..4 tall slender betel-nut/areca palms (tamul gach)
                    let cluster_n = match quality {
                        QualityPreset::High => 1 + r.next_usize(4),   // 1..=4
                        QualityPreset::Medium => 1 + r.next_usize(3), // 1..=3
                        QualityPreset::Low => 1 + r.next_usize(2),    // 1..=2
                    };
                    for ci in 0..cluster_n {
                        let (px, py) = if ci == 0 {
                            (x, y)
                        } else {
                            let ang = r.next_f32() * TAU;
                            let dist = r.range(1.3, 3.0);
                            (x + ang.cos() * dist, y + ang.sin() * dist)
                        };
                        if ci > 0 && !is_tree_clear(geo, deck, px, py, 1.8) {
                            continue;
                        }
                        let ph = geo.h_at(px, py);
                        let raw_py = r.range(1.25, 2.05);
                        let Some(sy) = clamp_for_view_wedge(deck, px, py, ph, raw_py) else {
                            continue;
                        };
                        // Slender tamul gach proportions: narrow crown/trunk, tall graceful height
                        let sxz = r.range(0.76, 1.06) * (sy / 1.55).clamp(0.85, 1.15);
                        let col_c = shade_color(
                            palm_pal[r.next_usize(palm_pal.len())],
                            r.range(0.88, 1.12),
                        );
                        lp.push(make_instance(
                            px,
                            py,
                            ph - 0.18,
                            r.next_f32() * TAU,
                            Vec3::new(sxz, sy, sxz),
                            col_c,
                        ));
                    }
                } else if roll < 0.72 {
                    // Broadleaf tropical banyan / neem / gulmohar / krishnachura canopy
                    let sw = scale_h * r.range(0.95, 1.32);
                    let flower_roll = r.next_f32();
                    let base_col = if flower_roll < 0.075 {
                        gulmohar_pal[r.next_usize(gulmohar_pal.len())]
                    } else if flower_roll < 0.10 {
                        sonaru_pal[r.next_usize(sonaru_pal.len())]
                    } else {
                        banyan_neem_pal[r.next_usize(banyan_neem_pal.len())]
                    };
                    let col_c = shade_color(base_col, r.range(0.86, 1.14));
                    lo.push(make_instance(
                        x,
                        y,
                        h - 0.22,
                        yaw,
                        Vec3::new(sw, scale_h, sw),
                        col_c,
                    ));
                } else {
                    // Tall Assamese sal / teak / ash hillside canopy
                    let sw = scale_h * r.range(0.88, 1.18);
                    let flower_roll = r.next_f32();
                    let base_col = if flower_roll < 0.045 {
                        gulmohar_pal[r.next_usize(gulmohar_pal.len())]
                    } else if flower_roll < 0.075 {
                        sonaru_pal[r.next_usize(sonaru_pal.len())]
                    } else {
                        sal_teak_pal[r.next_usize(sal_teak_pal.len())]
                    };
                    let col_c = shade_color(base_col, r.range(0.88, 1.14));
                    lb.push(make_instance(
                        x,
                        y,
                        h - 0.22,
                        yaw,
                        Vec3::new(sw, scale_h, sw),
                        col_c,
                    ));
                }
            }
            (lo, lb, lp)
        })
        .reduce(
            || (Vec::new(), Vec::new(), Vec::new()),
            |(mut o1, mut b1, mut p1), (o2, b2, p2)| {
                o1.extend(o2);
                b1.extend(b2);
                p1.extend(p2);
                (o1, b1, p1)
            },
        );

    // 2. Avenue shade trees naturally spaced along Mother Teresa Road & Zoo Road (RG Baruah Rd)
    {
        let mut ar = Rng::new(31415);

        // 2a. Mother Teresa Road (`geo.main_road`)
        if geo.main_road.len() >= 2 {
            let mut accum_dist = 0.0f32;
            let mut next_spawn = 8.0f32;
            for i in 1..geo.main_road.len() {
                let a = geo.main_road[i - 1];
                let b = geo.main_road[i];
                let dx = b[0] - a[0];
                let dy = b[1] - a[1];
                let seg_len = dx.hypot(dy);
                if seg_len < 0.2 {
                    continue;
                }
                let nx = -dy / seg_len;
                let ny = dx / seg_len;
                let hw = 0.5 * (a[2] + b[2]);

                while accum_dist + seg_len >= next_spawn {
                    let t = ((next_spawn - accum_dist) / seg_len).clamp(0.0, 1.0);
                    let rx = a[0] + dx * t;
                    let ry = a[1] + dy * t;
                    for side in [-1.0f32, 1.0f32] {
                        let off = hw + ar.range(3.0, 4.4);
                        let tx = rx + nx * side * off;
                        let ty = ry + ny * side * off;
                        if !is_tree_clear(geo, deck, tx, ty, 2.2) {
                            continue;
                        }
                        let h = geo.h_at(tx, ty);
                        let raw_s = ar.range(1.15, 1.72);
                        let Some(scale_h) = clamp_for_view_wedge(deck, tx, ty, h, raw_s) else {
                            continue;
                        };
                        let yaw = ar.next_f32() * TAU;
                        let fr = ar.next_f32();
                        let col = if fr < 0.14 {
                            shade_color(
                                gulmohar_pal[ar.next_usize(gulmohar_pal.len())],
                                ar.range(0.92, 1.10),
                            )
                        } else if fr < 0.20 {
                            shade_color(
                                sonaru_pal[ar.next_usize(sonaru_pal.len())],
                                ar.range(0.92, 1.08),
                            )
                        } else {
                            shade_color(
                                banyan_neem_pal[ar.next_usize(banyan_neem_pal.len())],
                                ar.range(0.90, 1.12),
                            )
                        };
                        let sw = scale_h * ar.range(0.96, 1.24);
                        oaks.push(make_instance(
                            tx,
                            ty,
                            h - 0.18,
                            yaw,
                            Vec3::new(sw, scale_h, sw),
                            col,
                        ));
                    }
                    next_spawn += avenue_step * ar.range(0.82, 1.22);
                }
                accum_dist += seg_len;
            }
        }

        // 2b. Zoo Road (RG Baruah Rd) avenue shade trees
        for road in &geo.roads {
            let is_zoo_rd = road.name.as_deref().is_some_and(|n| {
                n.contains("Radha Gobinda") || n.contains("Zoo Road")
            });
            if !is_zoo_rd || road.p.len() < 2 {
                continue;
            }
            let pts = resample_polyline(&road.p, avenue_step);
            let hw = road.w.clamp(6.0, 14.0) * 0.5;
            for i in 1..pts.len() {
                let a = pts[i - 1];
                let b = pts[i];
                let dx = b[0] - a[0];
                let dy = b[1] - a[1];
                let len = dx.hypot(dy);
                if len < 0.5 {
                    continue;
                }
                let nx = -dy / len;
                let ny = dx / len;
                let rx = 0.5 * (a[0] + b[0]);
                let ry = 0.5 * (a[1] + b[1]);

                for side in [-1.0f32, 1.0f32] {
                    if ar.next_f32() > 0.78 {
                        continue;
                    }
                    let off = hw + ar.range(3.2, 4.8);
                    let tx = rx + nx * side * off;
                    let ty = ry + ny * side * off;
                    if !is_tree_clear(geo, deck, tx, ty, 2.3) {
                        continue;
                    }
                    let h = geo.h_at(tx, ty);
                    let raw_s = ar.range(1.20, 1.85);
                    let Some(scale_h) = clamp_for_view_wedge(deck, tx, ty, h, raw_s) else {
                        continue;
                    };
                    let yaw = ar.next_f32() * TAU;
                    let fr = ar.next_f32();
                    let col = if fr < 0.16 {
                        shade_color(
                            gulmohar_pal[ar.next_usize(gulmohar_pal.len())],
                            ar.range(0.92, 1.10),
                        )
                    } else if fr < 0.22 {
                        shade_color(
                            sonaru_pal[ar.next_usize(sonaru_pal.len())],
                            ar.range(0.92, 1.08),
                        )
                    } else {
                        shade_color(
                            banyan_neem_pal[ar.next_usize(banyan_neem_pal.len())],
                            ar.range(0.88, 1.12),
                        )
                    };
                    let sw = scale_h * ar.range(0.95, 1.25);
                    if ar.next_f32() < 0.70 {
                        oaks.push(make_instance(
                            tx,
                            ty,
                            h - 0.18,
                            yaw,
                            Vec3::new(sw, scale_h, sw),
                            col,
                        ));
                    } else {
                        birches.push(make_instance(
                            tx,
                            ty,
                            h - 0.18,
                            yaw,
                            Vec3::new(sw * 0.9, scale_h, sw * 0.9),
                            col,
                        ));
                    }
                }
            }
        }
    }

    // 3. Riparian betel-nut / areca palm groves & lush trees along both banks of Bharalu River
    {
        let mut br = Rng::new(27182);
        let bank_step = match quality {
            QualityPreset::High => 9.5f32,
            QualityPreset::Medium => 12.5f32,
            QualityPreset::Low => 17.0f32,
        };
        let river_pts = resample_polyline(BHARALU_RIVER_PTS, bank_step);
        for i in 1..river_pts.len() {
            let a = river_pts[i - 1];
            let b = river_pts[i];
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = dx.hypot(dy);
            if len < 0.5 {
                continue;
            }
            let nx = -dy / len;
            let ny = dx / len;
            let mx = 0.5 * (a[0] + b[0]);
            let my = 0.5 * (a[1] + b[1]);

            for side in [-1.0f32, 1.0f32] {
                let off = br.range(7.8, 13.5);
                let px = mx + nx * side * off;
                let py = my + ny * side * off;
                if !is_tree_clear(geo, deck, px, py, 2.0) {
                    continue;
                }
                let h = geo.h_at(px, py);
                if br.next_f32() < 0.62 {
                    // Cluster of 2..3 tall slender areca palms along the river bank
                    let n_palms = if quality == QualityPreset::Low { 1 } else { 2 + br.next_usize(2) };
                    for ci in 0..n_palms {
                        let cx = if ci == 0 { px } else { px + br.range(-2.2, 2.2) };
                        let cy = if ci == 0 { py } else { py + br.range(-2.2, 2.2) };
                        if ci > 0 && !is_tree_clear(geo, deck, cx, cy, 1.7) {
                            continue;
                        }
                        let ch = geo.h_at(cx, cy);
                        let sy = br.range(1.30, 2.10);
                        let sxz = br.range(0.78, 1.05);
                        let col = shade_color(
                            palm_pal[br.next_usize(palm_pal.len())],
                            br.range(0.88, 1.12),
                        );
                        palms.push(make_instance(
                            cx,
                            cy,
                            ch - 0.18,
                            br.next_f32() * TAU,
                            Vec3::new(sxz, sy, sxz),
                            col,
                        ));
                    }
                } else {
                    let sy = br.range(1.10, 1.75);
                    let sw = sy * br.range(0.95, 1.25);
                    let col = shade_color(
                        banyan_neem_pal[br.next_usize(banyan_neem_pal.len())],
                        br.range(0.88, 1.12),
                    );
                    oaks.push(make_instance(
                        px,
                        py,
                        h - 0.20,
                        br.next_f32() * TAU,
                        Vec3::new(sw, sy, sw),
                        col,
                    ));
                }
            }
        }
    }

    // 4. Grass clusters & wildflowers in parallel rows
    let rows_g = (((y1 - y0) / grass_step).ceil() as usize).max(1);
    let cols_g = (((x1 - x0) / grass_step).ceil() as usize).max(1);

    let (mut grass, mut f_white, mut f_yellow) = (0..rows_g)
        .into_par_iter()
        .map(|row| {
            let mut r = Rng::new(14200 + row as i32 * 131);
            let mut lg = Vec::new();
            let mut lfw = Vec::new();
            let mut lfy = Vec::new();
            let base_y = y0 + row as f32 * grass_step;

            for col in 0..cols_g {
                let x = x0 + col as f32 * grass_step + r.next_f32() * grass_step;
                let y = base_y + r.next_f32() * grass_step;

                let cls = geo.cls_at(x, y);
                if cls != class_id::YARD && cls != class_id::PARK && cls != class_id::OUTSIDE {
                    continue;
                }
                let mut near_road = false;
                for [dx, dy] in [[2.2, 0.0], [-2.2, 0.0], [0.0, 2.2], [0.0, -2.2]] {
                    let nc = geo.cls_at(x + dx, y + dy);
                    if nc == class_id::ROAD || nc == class_id::BUILDING || nc == class_id::SHOP {
                        near_road = true;
                        break;
                    }
                }
                if near_road {
                    continue;
                }
                if on_untraced_road(x, y) || in_mandir_clear(x, y) {
                    continue;
                }
                if (x - deck.cx).hypot(y - deck.cy) < deck.radius + 1.0 {
                    continue;
                }
                if dist_to_bharalu(x, y) < 6.5 {
                    continue;
                }

                let h = geo.h_at(x, y);
                let prob = if cls == class_id::PARK || in_shraddhanjali_kanan(x, y) {
                    0.68
                } else {
                    0.42
                };
                if r.next_f32() > prob {
                    continue;
                }

                let yaw = r.next_f32() * TAU;
                let s = r.range(0.75, 1.50);
                let gcol = shade_color(
                    grass_pal[r.next_usize(grass_pal.len())],
                    r.range(0.85, 1.15),
                );
                lg.push(make_instance(
                    x,
                    y,
                    h,
                    yaw,
                    Vec3::new(s, s * r.range(0.80, 1.30), s),
                    gcol,
                ));

                if r.next_f32() < flower_chance {
                    let fs = r.range(0.65, 1.25);
                    let fx = x + r.range(-0.8, 0.8);
                    let fy = y + r.range(-0.8, 0.8);
                    let fh = geo.h_at(fx, fy);
                    if r.next_f32() < 0.55 {
                        lfw.push(make_instance(
                            fx,
                            fy,
                            fh,
                            r.next_f32() * TAU,
                            Vec3::splat(fs),
                            flower_white,
                        ));
                    } else {
                        lfy.push(make_instance(
                            fx,
                            fy,
                            fh,
                            r.next_f32() * TAU,
                            Vec3::splat(fs),
                            flower_yellow,
                        ));
                    }
                }
            }
            (lg, lfw, lfy)
        })
        .reduce(
            || (Vec::new(), Vec::new(), Vec::new()),
            |(mut g1, mut w1, mut y1), (g2, w2, y2)| {
                g1.extend(g2);
                w1.extend(w2);
                y1.extend(y2);
                (g1, w1, y1)
            },
        );

    // Extra dense flower clusters in Children's Park round flower bed (-129.5, -94.2)
    // and Shraddhanjali Kanan fountain ring (-1085.1, -1005.1)
    let mut pr = Rng::new(909);
    let park_bed_count = match quality {
        QualityPreset::High => 56,
        QualityPreset::Medium => 36,
        QualityPreset::Low => 18,
    };
    for _ in 0..park_bed_count {
        let ang = pr.next_f32() * TAU;
        let rad = pr.next_f32().sqrt() * 2.6;
        let fx = -129.5 + ang.cos() * rad;
        let fy = -94.2 + ang.sin() * rad;
        let fh = geo.h_at(fx, fy) + 0.14;
        let fs = pr.range(0.8, 1.35);
        if pr.next_f32() < 0.5 {
            f_white.push(make_instance(
                fx,
                fy,
                fh,
                pr.next_f32() * TAU,
                Vec3::splat(fs),
                flower_white,
            ));
        } else {
            f_yellow.push(make_instance(
                fx,
                fy,
                fh,
                pr.next_f32() * TAU,
                Vec3::splat(fs),
                flower_yellow,
            ));
        }
    }

    // Shraddhanjali Kanan landscaped flower beds encircling the central stone plaza
    let kanan_bed_count = match quality {
        QualityPreset::High => 72,
        QualityPreset::Medium => 48,
        QualityPreset::Low => 24,
    };
    for _ in 0..kanan_bed_count {
        let ang = pr.next_f32() * TAU;
        let rad = pr.range(9.2, 12.2);
        let fx = -1085.1 + ang.cos() * rad;
        let fy = -1005.1 + ang.sin() * rad;
        if (fy + 1005.1).abs() < 2.2 && fx > -1085.1 {
            continue; // keep east entrance path clear
        }
        let fh = geo.h_at(fx, fy);
        let fs = pr.range(0.85, 1.40);
        if pr.next_f32() < 0.5 {
            f_white.push(make_instance(
                fx,
                fy,
                fh,
                pr.next_f32() * TAU,
                Vec3::splat(fs),
                flower_white,
            ));
        } else {
            f_yellow.push(make_instance(
                fx,
                fy,
                fh,
                pr.next_f32() * TAU,
                Vec3::splat(fs),
                flower_yellow,
            ));
        }
    }

    // Ensure grass avoids the field polygon explicitly
    grass.retain(|inst| {
        let x = inst.model[3][0];
        let y = -inst.model[3][2];
        !point_in_poly(x, y, &geo.field_poly)
    });

    vec![
        InstanceBatch {
            kind: InstanceKind::TreeOak,
            instances: oaks,
        },
        InstanceBatch {
            kind: InstanceKind::TreeBirch,
            instances: birches,
        },
        InstanceBatch {
            kind: InstanceKind::Palm,
            instances: palms,
        },
        InstanceBatch {
            kind: InstanceKind::GrassBlade,
            instances: grass,
        },
        InstanceBatch {
            kind: InstanceKind::FlowerWhite,
            instances: f_white,
        },
        InstanceBatch {
            kind: InstanceKind::FlowerYellow,
            instances: f_yellow,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::landmarks::compute_deck_spec;
    use std::path::PathBuf;

    #[test]
    fn vegetation_instance_counts_and_finiteness() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let geo = GeoData::load_from_dir(&data_dir).expect("load Geetanagar dataset");
        let deck = compute_deck_spec(&geo);

        for preset in [QualityPreset::Low, QualityPreset::Medium, QualityPreset::High] {
            let batches = build_vegetation(&geo, deck, preset);
            let mut summary = Vec::new();
            let mut total = 0usize;
            for b in &batches {
                for inst in &b.instances {
                    for col in &inst.model {
                        for &v in col {
                            assert!(v.is_finite(), "non-finite instance matrix value");
                        }
                    }
                    for &c in &inst.color {
                        assert!(c.is_finite(), "non-finite instance color value");
                    }
                }
                total += b.instances.len();
                summary.push(format!("{:?}={}", b.kind, b.instances.len()));
            }
            println!(
                "Vegetation {:?}: total={} ({})",
                preset,
                total,
                summary.join(", ")
            );
            assert!(total > 5_000);
        }
    }
}
