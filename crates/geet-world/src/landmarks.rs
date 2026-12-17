use crate::mesh::{hex_rgb, resample_polyline, SectorAccumulator};
use crate::{DeckSpec, MaterialKind, QualityPreset};
use geet_data::{class_id, hash2, point_in_poly, GeoData, Rng, MANDIR};
use glam::Vec2;

const DECK_W: f32 = 10.0;
const DECK_D: f32 = 7.0;
const FIELD_GATE_X: f32 = -26.0;
const FIELD_GATE_W: f32 = 3.8;

/// Sample the minimum terrain elevation under a rectangular footprint so foundations stay strictly grounded (`<= terrain_h`).
#[inline]
fn grounded_base_h(geo: &GeoData, cx: f32, cy: f32, hw: f32, hd: f32, sink: f32) -> f32 {
    let h = geo
        .h_at(cx, cy)
        .min(geo.h_at(cx - hw, cy - hd))
        .min(geo.h_at(cx + hw, cy - hd))
        .min(geo.h_at(cx - hw, cy + hd))
        .min(geo.h_at(cx + hw, cy + hd));
    h - sink
}

/// Compute the Viewpoint lookout deck specification at `geo.viewpoint`.
pub fn compute_deck_spec(geo: &GeoData) -> DeckSpec {
    let cx = geo.viewpoint[0];
    let cy = geo.viewpoint[1];
    let mut max_g = f32::NEG_INFINITY;
    let hw = DECK_W * 0.5;
    let hd = DECK_D * 0.5;
    let mut x = cx - hw;
    while x <= cx + hw + 0.01 {
        let mut y = cy - hd;
        while y <= cy + hd + 0.01 {
            max_g = max_g.max(geo.h_at(x, y));
            y += 1.0;
        }
        x += 1.0;
    }
    DeckSpec {
        cx,
        cy,
        h: max_g + 0.2,
        radius: 6.5,
    }
}

/// Southern sightline wedge from the Viewpoint deck (matches `deck.js` `inViewWedge`).
pub fn in_view_wedge(deck: DeckSpec, x: f32, y: f32) -> Option<f32> {
    let dx = x - deck.cx;
    let dy = y - deck.cy;
    let dist = dx.hypot(dy);
    if dy > 2.0 || dist > 320.0 {
        return None;
    }
    let ang = dx.atan2(-dy);
    if ang.abs() < 1.35 {
        Some(dist)
    } else {
        None
    }
}

/// Layered Assamese temple shikhara with stepped bhumi tiers, red/white/saffron banding,
/// vertical corner ribs, amalaka disk, golden kalash finial, and saffron dhwaja flag.
fn push_shikhara(
    acc: &mut SectorAccumulator,
    cx: f32,
    cy: f32,
    z_base: f32,
    height: f32,
    radius: f32,
) {
    let temple_white = hex_rgb("#f7f4ec");
    let red_band = hex_rgb("#c44432");
    let saffron_band = hex_rgb("#e07b24");
    let gold = hex_rgb("#d9a734");
    let flag_saffron = hex_rgb("#eb6e1f");

    // Curvilinear stepped Rekha-Deul / Assamese shikhara profile
    let profile: Vec<(f32, f32)> = [
        (1.00, 0.00),
        (1.00, 0.10),
        (0.95, 0.16),
        (0.93, 0.28),
        (0.86, 0.34),
        (0.84, 0.48),
        (0.75, 0.56),
        (0.70, 0.68),
        (0.56, 0.78),
        (0.42, 0.88),
        (0.24, 0.96),
        (0.12, 1.00),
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
        12,
        temple_white,
    );

    // 3 sculpted horizontal Assamese temple bands (red, saffron, white/red upper tier)
    let bands: [(f32, f32, f32, f32, [f32; 4]); 4] = [
        (0.11, 0.18, 1.03, 0.99, red_band),
        (0.30, 0.36, 0.96, 0.90, saffron_band),
        (0.50, 0.57, 0.86, 0.80, red_band),
        (0.71, 0.76, 0.69, 0.61, saffron_band),
    ];
    for (h0, h1, r0, r1, col) in bands {
        acc.push_cylinder_map(
            MaterialKind::Building,
            cx,
            cy,
            z_base + height * h0,
            z_base + height * h1,
            (radius * r0).max(0.06),
            (radius * r1).max(0.05),
            12,
            col,
        );
    }

    // 4 vertical urushringa / corner pilasters for richer temple silhouette
    let rib_w = (radius * 0.22).max(0.12);
    for (dx, dy) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let off = radius * 0.78;
        acc.push_box_map(
            MaterialKind::Building,
            cx + dx * off,
            cy + dy * off,
            z_base + height * 0.04,
            z_base + height * 0.54,
            rib_w,
            rib_w,
            temple_white,
        );
        acc.push_box_map(
            MaterialKind::Building,
            cx + dx * off,
            cy + dy * off,
            z_base + height * 0.54,
            z_base + height * 0.62,
            rib_w * 0.85,
            rib_w * 0.85,
            red_band,
        );
    }

    // Neck (beki) + ribbed Amalaka disc + golden Kalash finial
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        z_base + height * 0.97,
        z_base + height * 1.03,
        (radius * 0.16).max(0.05),
        (radius * 0.16).max(0.05),
        10,
        saffron_band,
    );
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        z_base + height * 1.03,
        z_base + height * 1.11,
        (radius * 0.34).max(0.10),
        (radius * 0.26).max(0.08),
        12,
        temple_white,
    );
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        z_base + height * 1.11,
        z_base + height * 1.24,
        (radius * 0.16).max(0.05),
        0.03,
        10,
        gold,
    );

    // Slender brass flagpole & saffron dhwaja flag
    let staff_z0 = z_base + height * 1.22;
    let staff_z1 = z_base + height * 1.54;
    acc.push_cylinder_map(
        MaterialKind::Building,
        cx,
        cy,
        staff_z0,
        staff_z1,
        0.025,
        0.02,
        6,
        gold,
    );
    let flag_w = (radius * 0.45).clamp(0.38, 0.95);
    acc.push_box_map(
        MaterialKind::Building,
        cx + flag_w * 0.52,
        cy,
        staff_z1 - (staff_z1 - staff_z0) * 0.55,
        staff_z1 - 0.02,
        flag_w,
        0.04,
        flag_saffron,
    );
}

fn build_mandir(geo: &GeoData, acc: &mut SectorAccumulator, colliders: &mut Vec<(Vec2, Vec2)>) {
    let m = MANDIR;
    let base_foot = geo.h_at_base(m.gx, m.stair_foot);
    let base_top = geo.h_at_base(m.gx, m.stair_top);
    let top = base_top + m.plat;

    let stone = hex_rgb("#c7c1b4");
    let temple = hex_rgb("#f6f2e8");
    let red_trim = hex_rgb("#c44432");
    let saffron = hex_rgb("#df7b24");
    let niche = hex_rgb("#4a3a35");
    let steel = hex_rgb("#8b9094");
    let lion_col = hex_rgb("#d67428");
    let gold = hex_rgb("#d9a734");

    // 20 wide stone steps from footpath up to mandir gate + central divider & handrail
    let steps = 20usize;
    let run = (m.stair_top - m.stair_foot) / steps as f32;
    for i in 0..steps {
        let h = m.plat * (i + 1) as f32 / steps as f32;
        let y = m.stair_foot + run * (i as f32 + 0.5);
        let step_g = grounded_base_h(geo, m.gx, y, 4.1, run * 0.5, 0.35);
        acc.push_box_map(
            MaterialKind::Building,
            m.gx,
            y,
            step_g,
            base_foot + h,
            8.2,
            run + 0.04,
            stone,
        );
        acc.push_box_map(
            MaterialKind::Building,
            m.gx,
            y,
            base_foot + h,
            base_foot + h + 0.22,
            0.32,
            run + 0.04,
            temple,
        );
        if i % 4 == 0 {
            acc.push_cylinder_map(
                MaterialKind::Building,
                m.gx,
                y,
                base_foot + h + 0.22,
                base_foot + h + 1.10,
                0.035,
                0.035,
                6,
                steel,
            );
        }
    }

    // Paved apron at stair foot and cheek walls with red/saffron temple banding
    let apron_g = grounded_base_h(geo, m.gx, m.stair_foot - 0.6, 4.5, 1.1, 0.45);
    acc.push_box_map(
        MaterialKind::Building,
        m.gx,
        m.stair_foot - 0.6,
        apron_g,
        base_foot + 0.24,
        9.0,
        2.2,
        stone,
    );
    for sx in [-4.3f32, 4.3f32] {
        let cy = 0.5 * (m.stair_foot + m.stair_top);
        let cheek_g = grounded_base_h(geo, m.gx + sx, cy, 0.25, 0.5 * (m.stair_top - m.stair_foot), 0.45);
        acc.push_box_map(
            MaterialKind::Building,
            m.gx + sx,
            cy,
            cheek_g,
            base_foot + m.plat + 0.35,
            0.44,
            m.stair_top - m.stair_foot,
            temple,
        );
        acc.push_box_map(
            MaterialKind::Building,
            m.gx + sx,
            cy,
            base_foot + m.plat + 0.35,
            base_foot + m.plat + 0.52,
            0.52,
            m.stair_top - m.stair_foot + 0.06,
            red_trim,
        );
        colliders.push((
            Vec2::new(m.gx + sx, m.stair_foot),
            Vec2::new(m.gx + sx, m.stair_top),
        ));
    }

    // Elevated platform slab grounded well into hillslope
    let plat_cx = 0.5 * (m.x0 + m.x1);
    let plat_cy = 0.5 * (m.stair_top + m.back);
    let plat_g = grounded_base_h(
        geo,
        plat_cx,
        plat_cy,
        0.5 * (m.x1 - m.x0),
        0.5 * (m.back - m.stair_top),
        0.5,
    )
    .min(top - 0.8);
    acc.push_box_map(
        MaterialKind::Building,
        plat_cx,
        plat_cy,
        plat_g,
        top,
        m.x1 - m.x0,
        m.back - m.stair_top,
        stone,
    );

    // West & east flanking boundary walls with red/white/saffron Assamese banding + corner piers
    for (a, b, h_wall) in [(m.x0, m.gx - 4.5, 2.0f32), (m.gx + 4.5, m.x1, 1.35f32)] {
        let wall_cx = 0.5 * (a + b);
        let wall_w = b - a;
        acc.push_box_map(
            MaterialKind::Building,
            wall_cx,
            m.stair_top + 0.1,
            top - 0.15,
            top + h_wall,
            wall_w,
            0.30,
            temple,
        );
        acc.push_box_map(
            MaterialKind::Building,
            wall_cx,
            m.stair_top + 0.1,
            top + h_wall * 0.48,
            top + h_wall * 0.60,
            wall_w + 0.04,
            0.34,
            saffron,
        );
        acc.push_box_map(
            MaterialKind::Building,
            wall_cx,
            m.stair_top + 0.1,
            top + h_wall,
            top + h_wall + 0.16,
            wall_w + 0.06,
            0.38,
            red_trim,
        );
        // Decorative pier posts every ~4m along boundary wall
        let n_piers = ((wall_w / 4.2).round() as usize).max(1);
        for k in 0..=n_piers {
            let px = a + wall_w * (k as f32 / n_piers as f32);
            acc.push_box_map(
                MaterialKind::Building,
                px,
                m.stair_top + 0.1,
                top - 0.15,
                top + h_wall + 0.34,
                0.44,
                0.44,
                temple,
            );
            acc.push_box_map(
                MaterialKind::Building,
                px,
                m.stair_top + 0.1,
                top + h_wall + 0.34,
                top + h_wall + 0.46,
                0.52,
                0.52,
                red_trim,
            );
        }
        colliders.push((Vec2::new(a, m.stair_top + 0.1), Vec2::new(b, m.stair_top + 0.1)));
    }

    // Grand entrance gate (Torana): two tiered pillars with deity niches, red/saffron/white bands, shikharas
    let gy = m.stair_top + 0.6;
    let pw = 1.8;
    let inner = 3.1;
    let gate_h = 4.9;
    for s in [-1.0f32, 1.0f32] {
        let px = m.gx + s * (inner + pw * 0.5);
        // Stepped plinth base
        acc.push_box_map(
            MaterialKind::Building,
            px,
            gy,
            top - 0.2,
            top + 0.42,
            pw + 0.24,
            2.04,
            red_trim,
        );
        acc.push_box_map(
            MaterialKind::Building,
            px,
            gy,
            top + 0.42,
            top + 0.62,
            pw + 0.12,
            1.92,
            saffron,
        );
        // Main pillar shaft
        acc.push_box_map(
            MaterialKind::Building,
            px,
            gy,
            top + 0.62,
            top + gate_h,
            pw,
            1.8,
            temple,
        );
        // Upper capital bands
        acc.push_box_map(
            MaterialKind::Building,
            px,
            gy,
            top + gate_h - 0.55,
            top + gate_h - 0.30,
            pw + 0.14,
            1.94,
            saffron,
        );
        acc.push_box_map(
            MaterialKind::Building,
            px,
            gy,
            top + gate_h - 0.30,
            top + gate_h,
            pw + 0.22,
            2.02,
            red_trim,
        );
        // Recessed deity niche & saffron pediment
        acc.push_box_map(
            MaterialKind::Building,
            px,
            gy - 0.84,
            top + 1.0,
            top + 2.65,
            0.98,
            0.26,
            niche,
        );
        acc.push_box_map(
            MaterialKind::Building,
            px,
            gy - 0.86,
            top + 2.65,
            top + 2.86,
            1.22,
            0.36,
            saffron,
        );
        acc.push_box_map(
            MaterialKind::Building,
            px,
            gy - 0.86,
            top + 2.86,
            top + 3.04,
            0.88,
            0.32,
            red_trim,
        );
        push_shikhara(acc, px, gy, top + gate_h + 1.45, 2.5, 0.82);
    }

    let lintel_w = 2.0 * inner + 2.0 * pw + 0.4;
    acc.push_box_map(
        MaterialKind::Building,
        m.gx,
        gy,
        top + gate_h,
        top + gate_h + 1.45,
        lintel_w,
        2.0,
        temple,
    );
    acc.push_box_map(
        MaterialKind::Building,
        m.gx,
        gy,
        top + gate_h + 0.14,
        top + gate_h + 0.48,
        lintel_w + 0.08,
        2.08,
        red_trim,
    );
    acc.push_box_map(
        MaterialKind::Building,
        m.gx,
        gy,
        top + gate_h + 0.72,
        top + gate_h + 0.94,
        lintel_w + 0.06,
        2.06,
        saffron,
    );
    acc.push_box_map(
        MaterialKind::Building,
        m.gx,
        gy,
        top + gate_h + 1.24,
        top + gate_h + 1.44,
        lintel_w + 0.12,
        2.12,
        red_trim,
    );

    // Central gate pavilion, main gate shikhara & guardian lions
    let ptop = top + gate_h + 1.45;
    acc.push_box_map(MaterialKind::Building, m.gx, gy, ptop, ptop + 0.28, 3.6, 2.1, temple);
    acc.push_box_map(MaterialKind::Building, m.gx, gy, ptop + 1.58, ptop + 1.88, 3.85, 2.3, red_trim);
    acc.push_box_map(MaterialKind::Building, m.gx, gy, ptop + 1.88, ptop + 2.06, 3.45, 2.05, saffron);
    for sx in [-1.45f32, 1.45f32] {
        for sy in [-0.75f32, 0.75f32] {
            acc.push_cylinder_map(
                MaterialKind::Building,
                m.gx + sx,
                gy + sy,
                ptop + 0.28,
                ptop + 1.58,
                0.12,
                0.12,
                8,
                temple,
            );
        }
    }
    push_shikhara(acc, m.gx, gy, ptop + 2.06, 4.0, 1.32);
    for sx in [-2.55f32, 2.55f32] {
        acc.push_box_map(MaterialKind::Building, m.gx + sx, gy - 0.3, ptop, ptop + 0.75, 0.92, 0.48, lion_col);
        acc.push_box_map(MaterialKind::Building, m.gx + sx, gy - 0.3, ptop + 0.75, ptop + 0.98, 0.46, 0.42, saffron);
    }

    // Main Sanctum Shrine (Garbhagriha) + Ornate Entrance Mandapa on the plateau
    let sx = m.gx;
    let sy = m.back - 1.0;
    let sh = geo.h_at(sx, sy);
    let sanctum_g = grounded_base_h(geo, sx, sy, 4.6, 4.8, 0.55);

    // Two-tier stepped stone Adhishthana platform
    acc.push_box_map(MaterialKind::Building, sx, sy, sanctum_g, sh + 0.55, 9.2, 9.4, stone);
    acc.push_box_map(MaterialKind::Building, sx, sy, sh + 0.55, sh + 0.90, 8.4, 8.6, temple);
    acc.push_box_map(MaterialKind::Building, sx, sy, sh + 0.80, sh + 0.94, 8.5, 8.7, red_trim);

    // Garbhagriha body with crisp red/white/saffron Assamese horizontal banding
    let gy_s = sy + 1.1;
    acc.push_box_map(MaterialKind::Building, sx, gy_s, sh + 0.90, sh + 1.30, 5.2, 5.2, red_trim);
    acc.push_box_map(MaterialKind::Building, sx, gy_s, sh + 1.30, sh + 1.56, 5.05, 5.05, saffron);
    acc.push_box_map(MaterialKind::Building, sx, gy_s, sh + 1.56, sh + 4.35, 4.85, 4.85, temple);
    // Mid-wall saffron & upper cornice red/saffron moldings
    acc.push_box_map(MaterialKind::Building, sx, gy_s, sh + 2.85, sh + 3.08, 4.98, 4.98, saffron);
    acc.push_box_map(MaterialKind::Building, sx, gy_s, sh + 4.18, sh + 4.46, 5.15, 5.15, red_trim);
    acc.push_box_map(MaterialKind::Building, sx, gy_s, sh + 4.46, sh + 4.72, 4.75, 4.75, saffron);
    // Corner pilasters on sanctum
    for px in [-2.38f32, 2.38f32] {
        for py in [-2.38f32, 2.38f32] {
            acc.push_box_map(
                MaterialKind::Building,
                sx + px,
                gy_s + py,
                sh + 0.90,
                sh + 4.46,
                0.38,
                0.38,
                temple,
            );
        }
    }
    // Sanctum doorway frame (south-facing)
    acc.push_box_map(MaterialKind::Building, sx, gy_s - 2.44, sh + 0.90, sh + 3.25, 1.85, 0.22, saffron);
    acc.push_box_map(MaterialKind::Building, sx, gy_s - 2.46, sh + 0.90, sh + 3.05, 1.42, 0.24, niche);

    // Entrance Mandapa (Natamandapa) with ornate base-plinth + cylindrical columns + bracket capitals + tiered roof
    let mand_y = sy - 2.65;
    for px in [-2.1f32, -0.85f32, 0.85f32, 2.1f32] {
        for py in [-3.65f32, -1.65f32] {
            // Skip inner rear pair so central doorway stays wide open
            if py > -2.0 && px.abs() < 1.2 {
                continue;
            }
            // Square red/white base plinth
            acc.push_box_map(
                MaterialKind::Building,
                sx + px,
                sy + py,
                sh + 0.90,
                sh + 1.32,
                0.44,
                0.44,
                red_trim,
            );
            // Cylindrical white column shaft
            acc.push_cylinder_map(
                MaterialKind::Building,
                sx + px,
                sy + py,
                sh + 1.32,
                sh + 3.45,
                0.15,
                0.135,
                10,
                temple,
            );
            // Flared saffron & red bracket capital
            acc.push_cylinder_map(
                MaterialKind::Building,
                sx + px,
                sy + py,
                sh + 3.45,
                sh + 3.68,
                0.15,
                0.24,
                10,
                saffron,
            );
            acc.push_box_map(
                MaterialKind::Building,
                sx + px,
                sy + py,
                sh + 3.68,
                sh + 3.84,
                0.46,
                0.46,
                red_trim,
            );
        }
    }
    // Tiered pyramidal Assamese Mandapa roof with red eaves & mini-kalash
    acc.push_box_map(MaterialKind::Building, sx, mand_y, sh + 3.84, sh + 4.10, 4.9, 3.1, red_trim);
    acc.push_box_map(MaterialKind::Building, sx, mand_y, sh + 4.10, sh + 4.55, 4.3, 2.6, temple);
    acc.push_box_map(MaterialKind::Building, sx, mand_y, sh + 4.55, sh + 4.82, 3.6, 2.1, saffron);
    acc.push_box_map(MaterialKind::Building, sx, mand_y, sh + 4.82, sh + 5.20, 2.6, 1.5, temple);
    acc.push_cylinder_map(
        MaterialKind::Building,
        sx,
        mand_y,
        sh + 5.20,
        sh + 5.75,
        0.22,
        0.04,
        8,
        gold,
    );

    // Tall layered Main Shikhara crowning the Garbhagriha
    push_shikhara(acc, sx, gy_s, sh + 4.72, 7.2, 2.45);

    // Forecourt Dhwajastambha / Tulsi Mancha lamp pillar in front of mandapa
    let ty = sy - 5.6;
    let th = geo.h_at(sx, ty);
    acc.push_box_map(MaterialKind::Building, sx, ty, th - 0.3, th + 0.55, 1.3, 1.3, red_trim);
    acc.push_box_map(MaterialKind::Building, sx, ty, th + 0.55, th + 1.05, 0.95, 0.95, temple);
    acc.push_cylinder_map(MaterialKind::Building, sx, ty, th + 1.05, th + 3.2, 0.08, 0.06, 8, gold);
    acc.push_cylinder_map(
        MaterialKind::Emissive,
        sx,
        ty,
        th + 3.2,
        th + 3.45,
        0.18,
        0.12,
        8,
        hex_rgb("#ffdf88"),
    );

    // Sanctum colliders (3 closed sides, open south doorway)
    colliders.push((Vec2::new(sx - 2.45, gy_s + 2.45), Vec2::new(sx + 2.45, gy_s + 2.45)));
    colliders.push((Vec2::new(sx - 2.45, gy_s - 2.45), Vec2::new(sx - 2.45, gy_s + 2.45)));
    colliders.push((Vec2::new(sx + 2.45, gy_s - 2.45), Vec2::new(sx + 2.45, gy_s + 2.45)));
}

fn build_field(geo: &GeoData, acc: &mut SectorAccumulator, colliders: &mut Vec<(Vec2, Vec2)>) {
    let fpoly = &geo.field_poly;
    if fpoly.len() < 3 {
        return;
    }
    let fc = geo.field_center();
    let f_h = geo.h_at(fc.x, fc.y);
    // Earth turf cap
    acc.push_polygon_cap(
        MaterialKind::Terrain,
        fpoly,
        f_h + 0.05,
        6.0,
        hex_rgb("#a87b5a"),
    );

    // PCA long axis for football goalposts
    let n = fpoly.len() as f32;
    let cx = fpoly.iter().map(|p| p[0]).sum::<f32>() / n;
    let cy = fpoly.iter().map(|p| p[1]).sum::<f32>() / n;
    let mut sxx = 0.0f32;
    let mut syy = 0.0f32;
    let mut sxy = 0.0f32;
    for p in fpoly {
        let dx = p[0] - cx;
        let dy = p[1] - cy;
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    let ang = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let ux = ang.cos();
    let uy = ang.sin();
    let vx = -uy;
    let vy = ux;
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for p in fpoly {
        let t = (p[0] - cx) * ux + (p[1] - cy) * uy;
        lo = lo.min(t);
        hi = hi.max(t);
    }

    let white = hex_rgb("#f4f3ee");
    let net_bar = hex_rgb("#cfd4d8");
    for (idx, t) in [lo + 6.0, hi - 6.0].into_iter().enumerate() {
        let gx = cx + ux * t;
        let gy = cy + uy * t;
        let gh = geo.h_at(gx, gy);
        let back_dir = if idx == 0 { -1.0f32 } else { 1.0f32 };
        let back_d = 1.65f32;

        // Front uprights + rear stanchions
        for d in [-3.66f32, 3.66f32] {
            let fx = gx + vx * d;
            let fy = gy + vy * d;
            let bx = fx + ux * back_dir * back_d;
            let by = fy + uy * back_dir * back_d;
            acc.push_cylinder_map(
                MaterialKind::Building,
                fx,
                fy,
                gh - 0.15,
                gh + 2.46,
                0.065,
                0.065,
                8,
                white,
            );
            // Rear vertical net post
            acc.push_cylinder_map(
                MaterialKind::Building,
                bx,
                by,
                gh - 0.15,
                gh + 1.85,
                0.045,
                0.045,
                6,
                net_bar,
            );
            // Top side bar connecting upright to rear stanchion
            acc.push_oriented_box_map(
                MaterialKind::Building,
                0.5 * (fx + bx),
                0.5 * (fy + by),
                gh + 2.15,
                gh + 2.25,
                back_d,
                0.06,
                ang,
                net_bar,
            );
            // Ground side bar
            acc.push_oriented_box_map(
                MaterialKind::Building,
                0.5 * (fx + bx),
                0.5 * (fy + by),
                gh + 0.04,
                gh + 0.12,
                back_d,
                0.06,
                ang,
                net_bar,
            );
        }
        // Main crossbar
        acc.push_oriented_box_map(
            MaterialKind::Building,
            gx,
            gy,
            gh + 2.38,
            gh + 2.52,
            0.13,
            7.46,
            ang,
            white,
        );
        // Rear ground & top net frame bars
        let bgx = gx + ux * back_dir * back_d;
        let bgy = gy + uy * back_dir * back_d;
        acc.push_oriented_box_map(
            MaterialKind::Building,
            bgx,
            bgy,
            gh + 1.80,
            gh + 1.88,
            0.08,
            7.40,
            ang,
            net_bar,
        );
        acc.push_oriented_box_map(
            MaterialKind::Building,
            bgx,
            bgy,
            gh + 0.04,
            gh + 0.12,
            0.08,
            7.40,
            ang,
            net_bar,
        );
    }

    // Crisp brick boundary wall with white pillars along Mother Teresa Rd (x from -58 to 18)
    // Keeping OPEN GATE at x = -26 strictly unblocked
    let brick = hex_rgb("#a34936");
    let pillar_white = hex_rgb("#f0ede4");
    let conc = hex_rgb("#c9c4b8");
    let iron = hex_rgb("#22262b");
    let mut x = -58.0f32;
    let step = 2.0f32;
    let mut seg_idx = 0usize;
    while x < 18.0 {
        let x_next = (x + step).min(18.0);
        let mid_x = 0.5 * (x + x_next);
        if (mid_x - FIELD_GATE_X).abs() >= FIELD_GATE_W * 0.5 {
            let (my0, hw0) = geo.main_road_at(x);
            let (my1, hw1) = geo.main_road_at(x_next);
            let y0 = my0 + hw0 + 3.2;
            let y1 = my1 + hw1 + 3.2;
            let mid_y = 0.5 * (y0 + y1);
            let seg_len = (x_next - x).hypot(y1 - y0);
            let seg_ang = (y1 - y0).atan2(x_next - x);
            let h0 = geo.h_at(mid_x, mid_y) - 0.30;

            acc.push_oriented_box_map(
                MaterialKind::Building,
                mid_x,
                mid_y,
                h0,
                h0 + 1.55,
                seg_len + 0.04,
                0.24,
                seg_ang,
                brick,
            );
            acc.push_oriented_box_map(
                MaterialKind::Building,
                mid_x,
                mid_y,
                h0 + 1.55,
                h0 + 1.66,
                seg_len + 0.06,
                0.34,
                seg_ang,
                pillar_white,
            );
            // Crisp white plastered boundary pillars every 6m
            if seg_idx % 3 == 0 && (x - FIELD_GATE_X).abs() > FIELD_GATE_W * 0.5 + 0.8 {
                let ph = geo.h_at(x, y0) - 0.30;
                acc.push_box_map(
                    MaterialKind::Building,
                    x,
                    y0,
                    ph,
                    ph + 1.88,
                    0.42,
                    0.42,
                    pillar_white,
                );
                acc.push_box_map(
                    MaterialKind::Building,
                    x,
                    y0,
                    ph + 1.88,
                    ph + 2.00,
                    0.50,
                    0.50,
                    brick,
                );
            }
            colliders.push((Vec2::new(x, y0), Vec2::new(x_next, y1)));
        }
        x = x_next;
        seg_idx += 1;
    }

    // Grand white & brick gate pillars flanking the open gate at x = -26 + overhead welcome arch
    let (gmy, ghw) = geo.main_road_at(FIELD_GATE_X);
    let gy = gmy + ghw + 3.2;
    let gh = geo.h_at(FIELD_GATE_X, gy);
    for side in [-1.0f32, 1.0f32] {
        let px = FIELD_GATE_X + side * (FIELD_GATE_W * 0.5 + 0.32);
        let pg = grounded_base_h(geo, px, gy, 0.35, 0.35, 0.35);
        acc.push_box_map(MaterialKind::Building, px, gy, pg, gh + 0.45, 0.68, 0.68, brick);
        acc.push_box_map(MaterialKind::Building, px, gy, gh + 0.45, gh + 3.25, 0.58, 0.58, pillar_white);
        acc.push_box_map(MaterialKind::Building, px, gy, gh + 3.25, gh + 3.45, 0.72, 0.72, brick);
        acc.push_box_map(MaterialKind::Building, px, gy, gh + 3.45, gh + 3.65, 0.42, 0.42, pillar_white);
    }
    // Overhead steel & white gate sign beam (high clearance so gate remains completely open)
    acc.push_box_map(
        MaterialKind::Building,
        FIELD_GATE_X,
        gy,
        gh + 3.15,
        gh + 3.72,
        FIELD_GATE_W + 0.90,
        0.36,
        hex_rgb("#1e5b3a"),
    );
    acc.push_box_map(
        MaterialKind::Building,
        FIELD_GATE_X,
        gy,
        gh + 3.72,
        gh + 3.88,
        FIELD_GATE_W + 1.05,
        0.44,
        pillar_white,
    );

    // West terracotta-red boundary wall along Baikuntha Rd with white coping & pillars
    let west: &[[f32; 2]] = &[
        [-60.2, -44.0],
        [-59.3, -33.0],
        [-61.3, -21.0],
        [-66.9, -7.9],
        [-74.8, -1.0],
        [-75.4, 10.0],
    ];
    for i in 1..west.len() {
        let a = west[i - 1];
        let b = west[i];
        let mid_x = 0.5 * (a[0] + b[0]);
        let mid_y = 0.5 * (a[1] + b[1]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let seg_ang = (b[1] - a[1]).atan2(b[0] - a[0]);
        let h0 = geo.h_at(mid_x, mid_y) - 0.30;
        acc.push_oriented_box_map(
            MaterialKind::Building,
            mid_x,
            mid_y,
            h0,
            h0 + 1.35,
            len + 0.04,
            0.24,
            seg_ang,
            brick,
        );
        acc.push_oriented_box_map(
            MaterialKind::Building,
            mid_x,
            mid_y,
            h0 + 1.35,
            h0 + 1.45,
            len + 0.06,
            0.32,
            seg_ang,
            pillar_white,
        );
        let ph = geo.h_at(a[0], a[1]) - 0.30;
        acc.push_box_map(MaterialKind::Building, a[0], a[1], ph, ph + 1.72, 0.40, 0.40, pillar_white);
        colliders.push((Vec2::from_array(a), Vec2::from_array(b)));
    }

    // Geetanagar Field Pavilion / Community Bihu Stage along north edge (-24.0, 11.2)
    {
        let px = -24.0f32;
        let py = 11.2f32;
        let g = geo.h_at(px, py);
        let base_g = grounded_base_h(geo, px, py, 5.8, 2.4, 0.45);
        let pw = 11.2f32;
        let pd = 4.4f32;
        let stage_h = 0.95f32;
        let roof_z = g + stage_h + 3.45;
        let stage_cream = hex_rgb("#efeae0");
        let stage_red = hex_rgb("#b33d2e");
        let tin_roof = hex_rgb("#2e5f48");

        // Raised concrete stage plinth
        acc.push_box_map(MaterialKind::Building, px, py, base_g, g + stage_h, pw, pd, conc);
        acc.push_box_map(MaterialKind::Building, px, py, g + stage_h - 0.14, g + stage_h, pw + 0.12, pd + 0.12, stage_red);

        // Front central steps facing south onto the field
        for s in 0..3 {
            let sy = py - pd * 0.5 - 0.35 - s as f32 * 0.35;
            let sz = g + stage_h * (1.0 - (s as f32 + 1.0) * 0.28);
            acc.push_box_map(MaterialKind::Building, px, sy, base_g, sz, 3.6, 0.36, conc);
        }

        // Backstage cream wall + Assamese red frieze band
        acc.push_box_map(
            MaterialKind::Building,
            px,
            py + pd * 0.44,
            g + stage_h,
            roof_z,
            pw - 0.2,
            0.28,
            stage_cream,
        );
        acc.push_box_map(
            MaterialKind::Building,
            px,
            py + pd * 0.42,
            roof_z - 0.55,
            roof_z - 0.12,
            pw - 0.1,
            0.34,
            stage_red,
        );

        // 4 crisp white front pavilion columns
        for cx_off in [-4.8f32, -1.6f32, 1.6f32, 4.8f32] {
            acc.push_box_map(
                MaterialKind::Building,
                px + cx_off,
                py - pd * 0.42,
                g + stage_h,
                roof_z,
                0.32,
                0.32,
                pillar_white,
            );
            acc.push_box_map(
                MaterialKind::Building,
                px + cx_off,
                py - pd * 0.42,
                g + stage_h,
                g + stage_h + 0.35,
                0.42,
                0.42,
                stage_red,
            );
        }

        // Overhanging stepped pavilion roof (Assamese green tin + cream fascia)
        acc.push_box_map(MaterialKind::Building, px, py, roof_z, roof_z + 0.24, pw + 1.0, pd + 1.0, stage_cream);
        acc.push_box_map(MaterialKind::Building, px, py, roof_z + 0.24, roof_z + 0.62, pw + 0.7, pd + 0.7, tin_roof);
        acc.push_box_map(MaterialKind::Building, px, py, roof_z + 0.62, roof_z + 0.95, pw - 0.8, pd - 1.2, tin_roof);

        // Stage perimeter colliders
        colliders.push((Vec2::new(px - pw * 0.5, py + pd * 0.5), Vec2::new(px + pw * 0.5, py + pd * 0.5)));
        colliders.push((Vec2::new(px - pw * 0.5, py - pd * 0.5), Vec2::new(px - pw * 0.5, py + pd * 0.5)));
        colliders.push((Vec2::new(px + pw * 0.5, py - pd * 0.5), Vec2::new(px + pw * 0.5, py + pd * 0.5)));
    }

    // High-mast floodlight tower at NE corner of Geetanagar Field
    let mx = 14.5;
    let my = 12.0;
    let mh = geo.h_at(mx, my);
    acc.push_cylinder_map(MaterialKind::Building, mx, my, mh - 0.35, mh + 18.0, 0.34, 0.14, 8, iron);
    acc.push_box_map(MaterialKind::Building, mx, my, mh + 17.8, mh + 18.4, 1.8, 1.8, conc);
    acc.push_box_map(
        MaterialKind::Emissive,
        mx,
        my,
        mh + 18.0,
        mh + 18.7,
        2.1,
        2.1,
        hex_rgb("#fff6d4"),
    );
}

fn build_park(geo: &GeoData, acc: &mut SectorAccumulator, colliders: &mut Vec<(Vec2, Vec2)>) {
    let pk = &geo.park_poly;
    if pk.len() < 3 {
        return;
    }
    let pcx = pk.iter().map(|p| p[0]).sum::<f32>() / pk.len() as f32;
    let pcy = pk.iter().map(|p| p[1]).sum::<f32>() / pk.len() as f32;
    let ph = geo.h_at(pcx, pcy);
    acc.push_polygon_cap(
        MaterialKind::Terrain,
        pk,
        ph + 0.06,
        4.0,
        hex_rgb("#5e8f44"),
    );

    let white = hex_rgb("#f0eee8");
    let black = hex_rgb("#222528");
    let red_roof = hex_rgb("#a8432f");
    let park_green = hex_rgb("#28693b");
    let conc = hex_rgb("#b8b2a6");
    let wood = hex_rgb("#7a5c42");
    let blue_kiosk = hex_rgb("#28649e");
    let play_yellow = hex_rgb("#e8b828");
    let play_red = hex_rgb("#d44634");
    let play_blue = hex_rgb("#2e72b8");

    // White picket fence on dark plinth all around, open at north gate (x = -116, w = 2.4)
    let mut ring_src = pk.clone();
    ring_src.push(pk[0]);
    let ring = resample_polyline(&ring_src, 1.5);
    for i in 1..ring.len() {
        let a = ring[i - 1];
        let b = ring[i];
        let mx = 0.5 * (a[0] + b[0]);
        let my = 0.5 * (a[1] + b[1]);
        if (mx + 116.0).abs() < 1.3 && my > -88.0 {
            continue;
        }
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let ang = (b[1] - a[1]).atan2(b[0] - a[0]);
        let h = geo.h_at(mx, my);
        acc.push_oriented_box_map(MaterialKind::Building, mx, my, h - 0.25, h + 0.35, len + 0.02, 0.22, ang, black);
        acc.push_oriented_box_map(
            MaterialKind::Building,
            mx,
            my,
            h + 0.35,
            h + 1.05,
            len,
            0.08,
            ang,
            white,
        );
        colliders.push((Vec2::from_array(a), Vec2::from_array(b)));
    }
    // Park entrance gate pillars + cheerful green-and-cream welcome arch
    let gate_y = -85.4f32;
    let gate_h = geo.h_at(-116.0, gate_y);
    for s in [-1.0f32, 1.0f32] {
        let gx = -116.0 + s * 1.45;
        let gh = geo.h_at(gx, gate_y);
        acc.push_box_map(MaterialKind::Building, gx, gate_y, gh - 0.25, gh + 2.55, 0.44, 0.44, white);
        acc.push_box_map(MaterialKind::Building, gx, gate_y, gh + 2.55, gh + 2.74, 0.54, 0.54, park_green);
    }
    acc.push_box_map(MaterialKind::Building, -116.0, gate_y, gate_h + 2.55, gate_h + 3.05, 3.6, 0.34, park_green);
    acc.push_box_map(MaterialKind::Building, -116.0, gate_y, gate_h + 3.05, gate_h + 3.22, 3.8, 0.42, white);

    // Round flower bed at (-129.5, -94.2), radius 3.0m with stepped brick/white curb
    let rh = geo.h_at(-129.5, -94.2);
    acc.push_cylinder_map(
        MaterialKind::Terrain,
        -129.5,
        -94.2,
        rh - 0.2,
        rh + 0.16,
        3.0,
        3.0,
        16,
        hex_rgb("#6e4a34"),
    );
    acc.push_cylinder_map(
        MaterialKind::Building,
        -129.5,
        -94.2,
        rh + 0.12,
        rh + 0.28,
        3.18,
        3.18,
        16,
        white,
    );
    acc.push_cylinder_map(
        MaterialKind::Building,
        -129.5,
        -94.2,
        rh + 0.28,
        rh + 0.36,
        3.24,
        3.24,
        16,
        red_roof,
    );

    // Two red-roofed park sheds with stepped pitched roof & benches inside
    for &(sx, sy) in &[(-132.0f32, -89.3f32), (-100.0f32, -89.3f32)] {
        let g = geo.h_at(sx, sy);
        let bg = grounded_base_h(geo, sx, sy, 3.9, 1.8, 0.3);
        let w = 7.5;
        let d = 3.2;
        acc.push_box_map(MaterialKind::Building, sx, sy, bg, g + 0.22, w + 0.3, d + 0.3, white);
        for dx in [-w * 0.46, 0.0, w * 0.46] {
            for dy in [-d * 0.42, d * 0.42] {
                acc.push_box_map(MaterialKind::Building, sx + dx, sy + dy, g + 0.22, g + 2.6, 0.24, 0.24, white);
            }
        }
        acc.push_box_map(MaterialKind::Building, sx, sy + d * 0.44, g + 0.22, g + 1.0, w, 0.15, white);
        acc.push_box_map(MaterialKind::Building, sx, sy + d * 0.25, g + 0.42, g + 0.52, w - 0.8, 0.45, wood);
        acc.push_box_map(MaterialKind::Building, sx, sy, g + 2.6, g + 2.95, w + 0.85, d + 0.85, red_roof);
        acc.push_box_map(MaterialKind::Building, sx, sy, g + 2.95, g + 3.25, w + 0.15, d - 0.35, red_roof);
        colliders.push((Vec2::new(sx - w * 0.5, sy + d * 0.5), Vec2::new(sx + w * 0.5, sy + d * 0.5)));
    }

    // Playground equipment on open Children's Park lawn:
    // 1. Swing set at (-102.0, -102.5)
    {
        let sx = -102.0f32;
        let sy = -102.5f32;
        let g = geo.h_at(sx, sy);
        for dx in [-1.8f32, 1.8f32] {
            for dy in [-0.65f32, 0.65f32] {
                acc.push_cylinder_map(MaterialKind::Building, sx + dx, sy + dy, g - 0.2, g + 2.45, 0.055, 0.045, 6, play_blue);
            }
        }
        acc.push_box_map(MaterialKind::Building, sx, sy, g + 2.40, g + 2.52, 3.85, 0.12, play_yellow);
        for seat_x in [-0.72f32, 0.72f32] {
            for chain_x in [-0.24f32, 0.24f32] {
                acc.push_cylinder_map(MaterialKind::Building, sx + seat_x + chain_x, sy, g + 0.58, g + 2.42, 0.02, 0.02, 5, black);
            }
            acc.push_box_map(MaterialKind::Building, sx + seat_x, sy, g + 0.52, g + 0.60, 0.58, 0.24, play_red);
        }
    }

    // 2. Children's slide at (-124.5, -102.0)
    {
        let sx = -124.5f32;
        let sy = -102.0f32;
        let g = geo.h_at(sx, sy);
        for dx in [-0.45f32, 0.45f32] {
            for dy in [-0.45f32, 0.45f32] {
                acc.push_cylinder_map(MaterialKind::Building, sx + dx, sy + dy, g - 0.2, g + 2.15, 0.045, 0.045, 6, play_blue);
            }
        }
        // Top platform & safety rail
        acc.push_box_map(MaterialKind::Building, sx, sy, g + 1.55, g + 1.68, 1.05, 1.05, play_yellow);
        acc.push_box_map(MaterialKind::Building, sx, sy + 0.48, g + 1.68, g + 2.15, 1.05, 0.08, play_red);
        // Stepped slide chute descending eastward
        for step in 0..5 {
            let t = step as f32 / 4.0;
            let cx = sx + 0.65 + t * 1.95;
            let cz = g + 1.48 - t * 1.18;
            acc.push_box_map(MaterialKind::Building, cx, sy, cz, cz + 0.14, 0.56, 0.68, play_red);
        }
    }

    // 3. Seesaw at (-112.0, -108.5)
    {
        let sx = -112.0f32;
        let sy = -108.5f32;
        let g = geo.h_at(sx, sy);
        acc.push_box_map(MaterialKind::Building, sx, sy, g - 0.15, g + 0.58, 0.28, 0.45, play_blue);
        acc.push_box_map(MaterialKind::Building, sx, sy, g + 0.56, g + 0.68, 3.2, 0.28, play_yellow);
        for dx in [-1.35f32, 1.35f32] {
            acc.push_box_map(MaterialKind::Building, sx + dx, sy, g + 0.68, g + 0.80, 0.38, 0.34, play_red);
        }
    }

    // Park benches along interior walkways
    for &(bx, by) in &[(-120.0f32, -96.0f32), (-108.0f32, -98.0f32), (-115.0f32, -104.0f32)] {
        let g = geo.h_at(bx, by);
        acc.push_box_map(MaterialKind::Building, bx, by, g + 0.42, g + 0.50, 1.8, 0.5, wood);
        acc.push_box_map(MaterialKind::Building, bx, by - 0.22, g + 0.50, g + 0.92, 1.8, 0.08, wood);
        for lx in [-0.75f32, 0.75f32] {
            acc.push_box_map(MaterialKind::Building, bx + lx, by, g - 0.15, g + 0.42, 0.1, 0.45, black);
        }
    }

    // Elevated concrete water tank in park forecourt (-108.6, -82.4)
    {
        let tx = -108.6;
        let ty = -82.4;
        let g = geo.h_at(tx, ty);
        let bg = grounded_base_h(geo, tx, ty, 1.8, 1.8, 0.35);
        let s = 1.6;
        for sx in [-s, s] {
            for sy in [-s, s] {
                acc.push_box_map(MaterialKind::Building, tx + sx, ty + sy, bg, g + 10.5, 0.35, 0.35, conc);
            }
        }
        acc.push_box_map(MaterialKind::Building, tx, ty, g + 10.35, g + 10.65, 2.0 * s + 0.8, 2.0 * s + 0.8, conc);
        acc.push_cylinder_map(MaterialKind::Building, tx, ty, g + 10.65, g + 13.05, 1.9, 1.9, 12, conc);
        colliders.push((Vec2::new(tx - s, ty - s), Vec2::new(tx + s, ty - s)));
        colliders.push((Vec2::new(tx + s, ty - s), Vec2::new(tx + s, ty + s)));
        colliders.push((Vec2::new(tx + s, ty + s), Vec2::new(tx - s, ty + s)));
        colliders.push((Vec2::new(tx - s, ty + s), Vec2::new(tx - s, ty - s)));
    }

    // Concrete-roofed tea pavilion / Bina Baideu's stall in park forecourt (-124.0, -82.5)
    {
        let tx = -124.0;
        let ty = -82.5;
        let g = geo.h_at(tx, ty);
        let bg = grounded_base_h(geo, tx, ty, 2.1, 1.4, 0.3);
        let w = 4.2;
        let d = 2.8;
        let h = 2.48;
        let plaster = hex_rgb("#b9b4a3");
        let coping = hex_rgb("#8d9081");
        let counter = hex_rgb("#77766a");

        acc.push_box_map(MaterialKind::Building, tx, ty, bg, g + 0.06, w, d, coping);
        for dx in [-w * 0.46, w * 0.46] {
            for dy in [-d * 0.44, d * 0.44] {
                acc.push_box_map(MaterialKind::Building, tx + dx, ty + dy, g, g + h, 0.28, 0.28, plaster);
            }
        }
        // Concrete roof slab + low parapet
        acc.push_box_map(MaterialKind::Building, tx, ty, g + h, g + h + 0.22, w + 0.55, d + 0.55, plaster);
        acc.push_box_map(MaterialKind::Building, tx, ty, g + h + 0.22, g + h + 0.48, w + 0.60, d + 0.60, coping);
        // Tea counter & back bench
        acc.push_box_map(MaterialKind::Building, tx, ty, g + 0.06, g + 0.90, 1.5, 0.48, counter);
        acc.push_box_map(MaterialKind::Building, tx, ty - 0.95, g + 0.42, g + 0.50, 3.0, 0.4, hex_rgb("#767b66"));
    }

    // Two blue kiosks beside the tea pavilion
    for &(kx, ky) in &[(-119.5f32, -82.5f32), (-128.5f32, -82.5f32)] {
        let g = geo.h_at(kx, ky);
        let bg = grounded_base_h(geo, kx, ky, 1.1, 0.9, 0.25);
        acc.push_box_map(MaterialKind::Building, kx, ky, bg, g + 2.25, 2.1, 1.8, blue_kiosk);
        acc.push_box_map(MaterialKind::Building, kx, ky, g + 2.25, g + 2.42, 2.4, 2.1, hex_rgb("#1c4a76"));
        colliders.push((Vec2::new(kx - 1.05, ky - 0.9), Vec2::new(kx + 1.05, ky - 0.9)));
        colliders.push((Vec2::new(kx + 1.05, ky - 0.9), Vec2::new(kx + 1.05, ky + 0.9)));
        colliders.push((Vec2::new(kx + 1.05, ky + 0.9), Vec2::new(kx - 1.05, ky + 0.9)));
        colliders.push((Vec2::new(kx - 1.05, ky + 0.9), Vec2::new(kx - 1.05, ky - 0.9)));
    }
}

fn build_deck(
    geo: &GeoData,
    deck: DeckSpec,
    acc: &mut SectorAccumulator,
    colliders: &mut Vec<(Vec2, Vec2)>,
) {
    let hw = DECK_W * 0.5;
    let hd = DECK_D * 0.5;
    let low = geo
        .h_at(deck.cx - hw, deck.cy - hd)
        .min(geo.h_at(deck.cx + hw, deck.cy - hd))
        .min(geo.h_at(deck.cx, deck.cy - hd))
        - 0.5;

    let tile_col = hex_rgb("#b8b2a6");
    let iron = hex_rgb("#1a1c20");
    let gold = hex_rgb("#c9a03a");

    // Levelled terrace + retaining wall down to hillslope
    acc.push_box_map(
        MaterialKind::Building,
        deck.cx,
        deck.cy,
        low,
        deck.h,
        DECK_W,
        DECK_D,
        tile_col,
    );

    // Black iron railing with gold spear finials on the 3 open sides (west, south, east); open north
    let corners = [
        [deck.cx - hw, deck.cy + hd],
        [deck.cx - hw, deck.cy - hd],
        [deck.cx + hw, deck.cy - hd],
        [deck.cx + hw, deck.cy + hd],
    ];
    for i in 1..corners.len() {
        let a = corners[i - 1];
        let b = corners[i];
        let mx = 0.5 * (a[0] + b[0]);
        let my = 0.5 * (a[1] + b[1]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let ang = (b[1] - a[1]).atan2(b[0] - a[0]);

        for rail_h in [0.15f32, 0.98f32] {
            acc.push_oriented_box_map(
                MaterialKind::Building,
                mx,
                my,
                deck.h + rail_h,
                deck.h + rail_h + 0.05,
                len,
                0.05,
                ang,
                iron,
            );
        }
        let posts = (len / 1.8).round().max(1.0) as usize;
        for k in 0..=posts {
            let t = k as f32 / posts as f32;
            let px = a[0] + (b[0] - a[0]) * t;
            let py = a[1] + (b[1] - a[1]) * t;
            acc.push_box_map(MaterialKind::Building, px, py, deck.h, deck.h + 1.15, 0.08, 0.08, iron);
            acc.push_cylinder_map(
                MaterialKind::Building,
                px,
                py,
                deck.h + 1.15,
                deck.h + 1.35,
                0.055,
                0.01,
                6,
                gold,
            );
        }
        colliders.push((Vec2::from_array(a), Vec2::from_array(b)));
    }
}

fn build_compound_walls(
    geo: &GeoData,
    quality: QualityPreset,
    acc: &mut SectorAccumulator,
    colliders: &mut Vec<(Vec2, Vec2)>,
) {
    let stride = match quality {
        QualityPreset::High => 1usize,
        QualityPreset::Medium => 2,
        QualityPreset::Low => 3,
    };
    let mut r = Rng::new(505);
    let wall_pal = [
        hex_rgb("#d4ccb8"),
        hex_rgb("#c4beb0"),
        hex_rgb("#ccb9a6"),
        hex_rgb("#b8b2a5"),
    ];
    let coping = hex_rgb("#9e998c");

    // Place deterministic residential compound walls along lane edges adjacent to yards/houses
    for (ri, road) in geo.roads.iter().enumerate() {
        if ri % stride != 0 || road.p.len() < 2 {
            continue;
        }
        let hw = road.w.clamp(2.4, 7.0) * 0.5;
        for i in 0..road.p.len() - 1 {
            let a = road.p[i];
            let b = road.p[i + 1];
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = dx.hypot(dy);
            if !(5.5..=24.0).contains(&len) {
                continue;
            }
            let nx = -dy / len;
            let ny = dx / len;
            let ang = dy.atan2(dx);

            for side in [-1.0f32, 1.0f32] {
                if r.next_f32() > 0.32 {
                    continue;
                }
                let off = hw + 1.6;
                let wa = [a[0] + nx * side * off, a[1] + ny * side * off];
                let wb = [b[0] + nx * side * off, b[1] + ny * side * off];
                let mx = 0.5 * (wa[0] + wb[0]);
                let my = 0.5 * (wa[1] + wb[1]);

                // Only place in residential yards, never inside field/park/mandir/buildings/roads
                if geo.cls_at(mx, my) != class_id::YARD {
                    continue;
                }
                if point_in_poly(mx, my, &geo.field_poly) || point_in_poly(mx, my, &geo.park_poly) {
                    continue;
                }
                if (mx - MANDIR.gx).abs() < 22.0 && my > MANDIR.stair_foot - 5.0 && my < MANDIR.back + 8.0 {
                    continue;
                }
                if geo.h_at(mx, my) > 12.0 {
                    continue;
                }

                // Leave a 2.6m gate opening in the middle of longer walls
                let wall_h = 1.25 + hash2(mx, my) * 0.35;
                let col = wall_pal[r.next_usize(wall_pal.len())];
                let seg_a = Vec2::from_array(wa);
                let seg_b = Vec2::from_array(wb);
                let h = geo.h_at(mx, my) - 0.15;

                if len > 9.0 {
                    let t_l = 0.36;
                    let t_r = 0.64;
                    let p_l = seg_a.lerp(seg_b, t_l);
                    let p_r = seg_a.lerp(seg_b, t_r);
                    for (s0, s1) in [(seg_a, p_l), (p_r, seg_b)] {
                        let sm = 0.5 * (s0 + s1);
                        let sl = (s1 - s0).length();
                        acc.push_oriented_box_map(
                            MaterialKind::Building,
                            sm.x,
                            sm.y,
                            h,
                            h + wall_h,
                            sl,
                            0.22,
                            ang,
                            col,
                        );
                        acc.push_oriented_box_map(
                            MaterialKind::Building,
                            sm.x,
                            sm.y,
                            h + wall_h,
                            h + wall_h + 0.06,
                            sl + 0.04,
                            0.28,
                            ang,
                            coping,
                        );
                        colliders.push((s0, s1));
                    }
                    // Gate pillars
                    for gp in [p_l, p_r] {
                        acc.push_box_map(
                            MaterialKind::Building,
                            gp.x,
                            gp.y,
                            h,
                            h + wall_h + 0.35,
                            0.38,
                            0.38,
                            col,
                        );
                    }
                } else {
                    acc.push_oriented_box_map(
                        MaterialKind::Building,
                        mx,
                        my,
                        h,
                        h + wall_h,
                        len * 0.85,
                        0.22,
                        ang,
                        col,
                    );
                    colliders.push((seg_a, seg_b));
                }
            }
        }
    }
}

fn build_zoo_road_and_narikalbari_landmarks(
    geo: &GeoData,
    acc: &mut SectorAccumulator,
    colliders: &mut Vec<(Vec2, Vec2)>,
) {
    let cream = hex_rgb("#f0e8d6");
    let zoo_green = hex_rgb("#245c34");
    let roof_green = hex_rgb("#1c4a2a");
    let terracotta = hex_rgb("#b84b36");
    let gold = hex_rgb("#d9a432");
    let stone = hex_rgb("#aba69c");
    let water_blue = [0.16, 0.44, 0.62, 0.25];
    let white = hex_rgb("#f2f0e8");
    let dark_metal = hex_rgb("#353940");
    let wood = hex_rgb("#7a5c42");
    let lamp_glow = [1.0, 0.94, 0.75, 0.45];

    // 1. Assam State Zoo cum Botanical Garden Main Gate on RG Baruah Rd (-927.8, -1138.2)
    {
        let cx = -927.8f32;
        let cy = -1138.2f32;
        let g = geo.h_at(cx, cy);
        let bg = grounded_base_h(geo, cx, cy, 4.0, 10.0, 0.55);

        // Two monumental gateway pillars + flanking pedestrian side-arch piers
        for dy in [-6.8f32, 6.8f32] {
            // Stepped stone plinth
            acc.push_box_map(MaterialKind::Building, cx, cy + dy, bg, g + 0.85, 2.5, 2.5, stone);
            acc.push_box_map(MaterialKind::Building, cx, cy + dy, g + 0.85, g + 1.15, 2.2, 2.2, zoo_green);
            // Main cream column
            acc.push_box_map(MaterialKind::Building, cx, cy + dy, g + 1.15, g + 6.9, 1.85, 1.85, cream);
            // Decorative mid-shaft green & gold bands
            acc.push_box_map(MaterialKind::Building, cx, cy + dy, g + 3.6, g + 3.9, 1.98, 1.98, zoo_green);
            acc.push_box_map(MaterialKind::Building, cx, cy + dy, g + 6.9, g + 7.5, 2.35, 2.35, zoo_green);
            acc.push_box_map(MaterialKind::Building, cx, cy + dy, g + 7.5, g + 7.85, 2.0, 2.0, cream);
            acc.push_cylinder_map(MaterialKind::Building, cx, cy + dy, g + 7.85, g + 8.55, 0.48, 0.08, 8, gold);
        }
        // Flanking pedestrian side-arch piers
        for dy in [-11.2f32, 11.2f32] {
            acc.push_box_map(MaterialKind::Building, cx, cy + dy, bg, g + 4.4, 1.15, 1.15, cream);
            acc.push_box_map(MaterialKind::Building, cx, cy + dy, g + 4.4, g + 4.85, 1.45, 1.45, zoo_green);
            let mid_side = if dy < 0.0 { -9.0 } else { 9.0 };
            acc.push_box_map(MaterialKind::Building, cx, cy + mid_side, g + 3.6, g + 4.45, 1.0, 3.6, zoo_green);
            acc.push_box_map(MaterialKind::Building, cx, cy + mid_side, g + 4.45, g + 4.72, 1.3, 4.0, cream);
        }

        // Overhead entrance arch beam + green sign fascia + gold rhino-motif emblem plaque
        acc.push_box_map(MaterialKind::Building, cx, cy, g + 5.25, g + 7.05, 1.65, 15.8, zoo_green);
        acc.push_box_map(MaterialKind::Building, cx, cy, g + 7.05, g + 7.45, 2.15, 16.4, cream);
        // Double-tiered Assamese canopy roof crowning the Zoo arch
        acc.push_box_map(MaterialKind::Building, cx, cy, g + 7.45, g + 8.05, 2.6, 15.2, roof_green);
        acc.push_box_map(MaterialKind::Building, cx, cy, g + 8.05, g + 8.55, 1.8, 12.2, roof_green);
        // Central gold Assam rhino emblem plaque on west-facing fascia
        acc.push_box_map(MaterialKind::Building, cx - 0.88, cy, g + 5.55, g + 6.75, 0.16, 3.4, gold);
        acc.push_box_map(MaterialKind::Building, cx - 0.96, cy, g + 5.75, g + 6.55, 0.12, 2.4, terracotta);

        // Ticket kiosk pavilion next to entrance with shaded counter verandah
        let kx = cx + 4.8;
        let ky = cy - 9.8;
        let kg = grounded_base_h(geo, kx, ky, 2.5, 2.2, 0.45);
        acc.push_box_map(MaterialKind::Building, kx, ky, kg, g + 0.35, 5.2, 4.6, stone);
        acc.push_box_map(MaterialKind::Building, kx, ky, g + 0.35, g + 3.3, 4.4, 3.8, cream);
        acc.push_box_map(MaterialKind::Building, kx - 2.28, ky, g + 1.15, g + 1.32, 0.48, 3.2, stone);
        acc.push_box_map(MaterialKind::Building, kx, ky, g + 3.3, g + 3.72, 5.4, 4.8, roof_green);
        acc.push_box_map(MaterialKind::Building, kx, ky, g + 3.72, g + 4.10, 4.2, 3.6, roof_green);

        // Boundary wall extending north & south along Zoo perimeter with white interval pillars
        for (y0, y1) in [(-1126.0f32, -1092.0f32), (-1182.0f32, -1150.0f32)] {
            let my = 0.5 * (y0 + y1);
            let len = (y1 - y0).abs();
            let hg = grounded_base_h(geo, cx, my, 0.4, len * 0.5, 0.45);
            let top_w = geo.h_at(cx, my) + 2.45;
            acc.push_box_map(MaterialKind::Building, cx, my, hg, top_w, 0.46, len, zoo_green);
            acc.push_box_map(MaterialKind::Building, cx, my, top_w, top_w + 0.14, 0.58, len + 0.1, cream);
            let n_p = ((len / 7.5).round() as usize).max(1);
            for k in 0..=n_p {
                let py = y0 + (y1 - y0) * (k as f32 / n_p as f32);
                let ph = geo.h_at(cx, py);
                acc.push_box_map(MaterialKind::Building, cx, py, ph - 0.35, ph + 2.75, 0.68, 0.68, cream);
                acc.push_box_map(MaterialKind::Building, cx, py, ph + 2.75, ph + 2.95, 0.78, 0.78, zoo_green);
            }
            colliders.push((Vec2::new(cx, y0), Vec2::new(cx, y1)));
        }
    }

    // 2. Shraddhanjali Kanan Park Entrance Gate Arch & 3-Tier Central Fountain (-1085.1, -1005.1)
    {
        let fx = -1085.1f32;
        let fy = -1005.1f32;
        let g = geo.h_at(fx, fy);
        let bg = grounded_base_h(geo, fx, fy, 8.5, 8.5, 0.55);

        // Circular stone plaza
        acc.push_cylinder_map(MaterialKind::Building, fx, fy, bg, g + 0.38, 8.8, 8.8, 22, stone);
        // Outer fountain rim + reflective water basin
        acc.push_cylinder_map(MaterialKind::Building, fx, fy, g + 0.38, g + 1.12, 5.1, 5.1, 20, cream);
        acc.push_cylinder_map(MaterialKind::Building, fx, fy, g + 0.90, g + 1.04, 4.6, 4.6, 20, water_blue);
        // 3 cascading sculpted fountain tiers
        acc.push_cylinder_map(MaterialKind::Building, fx, fy, g + 1.0, g + 2.15, 0.72, 0.52, 12, cream);
        acc.push_cylinder_map(MaterialKind::Building, fx, fy, g + 2.0, g + 2.38, 2.35, 1.35, 14, stone);
        acc.push_cylinder_map(MaterialKind::Building, fx, fy, g + 2.32, g + 2.44, 2.10, 2.10, 14, water_blue);
        acc.push_cylinder_map(MaterialKind::Building, fx, fy, g + 2.38, g + 3.45, 0.42, 0.28, 10, cream);
        acc.push_cylinder_map(MaterialKind::Building, fx, fy, g + 3.30, g + 3.62, 1.30, 0.52, 12, stone);
        acc.push_cylinder_map(MaterialKind::Building, fx, fy, g + 3.62, g + 4.35, 0.18, 0.05, 8, gold);

        // 4 radial stone/wood park benches around the fountain plaza
        for &(dx, dy, ang) in &[
            (0.0f32, 7.2f32, 0.0f32),
            (0.0, -7.2, 0.0),
            (-7.2, 0.0, std::f32::consts::FRAC_PI_2),
            (5.1, 5.1, -std::f32::consts::FRAC_PI_4),
        ] {
            acc.push_oriented_box_map(
                MaterialKind::Building,
                fx + dx,
                fy + dy,
                g + 0.38,
                g + 0.86,
                2.2,
                0.55,
                ang,
                wood,
            );
        }

        // Paved stone walkway connecting east Entrance Gate Arch (-1062.0, -1005.1) to plaza
        let gx = -1062.0f32;
        let gy = fy;
        let gg = geo.h_at(gx, gy);
        let walk_cx = 0.5 * (fx + 8.5 + gx);
        let walk_len = (gx - (fx + 8.5)).abs().max(2.0);
        let walk_bg = grounded_base_h(geo, walk_cx, fy, walk_len * 0.5, 1.8, 0.35);
        acc.push_box_map(MaterialKind::Building, walk_cx, fy, walk_bg, 0.5 * (g + gg) + 0.16, walk_len, 3.6, stone);

        // Shraddhanjali Kanan Ornate Entrance Gate Arch facing RG Baruah Rd
        let gate_bg = grounded_base_h(geo, gx, gy, 1.5, 4.5, 0.50);
        for dy in [-3.4f32, 3.4f32] {
            acc.push_box_map(MaterialKind::Building, gx, gy + dy, gate_bg, gg + 0.65, 1.45, 1.45, stone);
            acc.push_box_map(MaterialKind::Building, gx, gy + dy, gg + 0.65, gg + 4.85, 1.15, 1.15, cream);
            acc.push_box_map(MaterialKind::Building, gx, gy + dy, gg + 4.85, gg + 5.25, 1.45, 1.45, zoo_green);
            acc.push_cylinder_map(MaterialKind::Emissive, gx, gy + dy, gg + 5.25, gg + 5.75, 0.28, 0.28, 8, lamp_glow);
        }
        acc.push_box_map(MaterialKind::Building, gx, gy, gg + 4.25, gg + 5.45, 1.05, 8.2, zoo_green);
        acc.push_box_map(MaterialKind::Building, gx, gy, gg + 5.45, gg + 5.75, 1.35, 8.6, cream);
        acc.push_box_map(MaterialKind::Building, gx + 0.56, gy, gg + 4.50, gg + 5.20, 0.12, 5.4, gold);
    }

    // 3. Zoo Road Tiniali Junction Traffic Island & High-Mast Lamp (-1253.7, 209.1)
    // 4. Hatigarh Chariali Junction Traffic Island (-860.0, -105.0)
    for (jx, jy, rad, mast_h) in [
        (-1253.7f32, 209.1f32, 4.2f32, 16.0f32),
        (-860.0f32, -105.0f32, 3.2f32, 12.5f32),
    ] {
        let g = geo.h_at(jx, jy);
        let bg = grounded_base_h(geo, jx, jy, rad, rad, 0.35);
        acc.push_cylinder_map(
            MaterialKind::Road,
            jx,
            jy,
            bg,
            g + 0.42,
            rad,
            rad * 0.96,
            16,
            white,
        );
        acc.push_cylinder_map(
            MaterialKind::Building,
            jx,
            jy,
            g + 0.42,
            g + 0.65,
            rad * 0.78,
            rad * 0.78,
            14,
            zoo_green,
        );
        acc.push_cylinder_map(
            MaterialKind::Building,
            jx,
            jy,
            g + 0.65,
            g + mast_h,
            0.22,
            0.12,
            8,
            dark_metal,
        );
        // Emissive high-mast luminaire ring
        acc.push_cylinder_map(
            MaterialKind::Emissive,
            jx,
            jy,
            g + mast_h - 0.3,
            g + mast_h + 0.25,
            0.95,
            0.85,
            10,
            lamp_glow,
        );
    }

    // 5. Bharalu River Channel & Concrete Embankments along Zoo Road / Jonali
    {
        let river_pts: &[[f32; 2]] = &[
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
        let bank_col = hex_rgb("#8e8a80");
        let river_water = [0.14, 0.36, 0.48, 0.25]; // alpha 0.25 => animated reflective water
        let half_w = 5.5f32;
        for i in 0..river_pts.len() - 1 {
            let a = river_pts[i];
            let b = river_pts[i + 1];
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = dx.hypot(dy);
            if len < 1.0 {
                continue;
            }
            let nx = -dy / len;
            let ny = dx / len;
            let mx = 0.5 * (a[0] + b[0]);
            let my = 0.5 * (a[1] + b[1]);
            let ang = dy.atan2(dx);
            let g = geo.h_at(mx, my);
            // Water ribbon
            acc.push_oriented_box_map(
                MaterialKind::Road,
                mx,
                my,
                g - 0.25,
                g + 0.10,
                len + 2.0,
                half_w * 2.0,
                ang,
                river_water,
            );
            // Concrete embankments along both banks
            for side in [-1.0f32, 1.0f32] {
                acc.push_oriented_box_map(
                    MaterialKind::Building,
                    mx + nx * side * (half_w + 0.45),
                    my + ny * side * (half_w + 0.45),
                    g - 0.45,
                    g + 0.65,
                    len + 1.5,
                    0.85,
                    ang,
                    bank_col,
                );
            }
        }
    }
}

pub struct LandmarksBuildResult {
    pub geometry: SectorAccumulator,
    pub colliders: Vec<(Vec2, Vec2)>,
}

/// Build Geetanagar Mandir, Geetanagar Field, Children's Park, Viewpoint lookout deck, and compound walls.
pub fn build_landmarks(
    geo: &GeoData,
    deck: DeckSpec,
    quality: QualityPreset,
) -> LandmarksBuildResult {
    let mut acc = SectorAccumulator::new();
    let mut colliders = Vec::new();

    build_mandir(geo, &mut acc, &mut colliders);
    build_field(geo, &mut acc, &mut colliders);
    build_park(geo, &mut acc, &mut colliders);
    build_deck(geo, deck, &mut acc, &mut colliders);
    build_compound_walls(geo, quality, &mut acc, &mut colliders);
    build_zoo_road_and_narikalbari_landmarks(geo, &mut acc, &mut colliders);

    LandmarksBuildResult {
        geometry: acc,
        colliders,
    }
}
