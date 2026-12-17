use geet_world::{InstanceKind, Vertex};
use glam::Vec3;
use std::f32::consts::{PI, TAU};

pub struct UnitMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// Convention for instanced unit meshes:
/// - `color.a == 0.0`: preserve intrinsic vertex color (bark, poles, stems, skin, hair, tires)
/// - `color.a == 1.0`: tint by `inst_color.rgb` (foliage leaves, blossoms, shirts, car paint)
/// - `uv.x >= 2.0`: botanical alpha-cutout leaf-sprig card (`local_u = uv.x - 2.0`, `local_v = uv.y`)
/// - `0.0 <= uv.x < 1.95`: wind sway weight (`0.0` rigid, `0.3..1.0` foliage sway)
/// - `uv.x < 0.0`: humanoid limb-swing channel (`-1.0` phase A, `-2.0` phase B) with `uv.y = pivot_y`

pub fn push_prism(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    cx: f32,
    cz: f32,
    y0: f32,
    y1: f32,
    r0: f32,
    r1: f32,
    sides: usize,
    color: [f32; 4],
    wind: f32,
) {
    push_angled_segment(
        verts,
        indices,
        Vec3::new(cx, y0, cz),
        Vec3::new(cx, y1, cz),
        r0,
        r1,
        sides,
        color,
        wind,
    );
}

pub fn push_angled_segment(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    p0: Vec3,
    p1: Vec3,
    r0: f32,
    r1: f32,
    sides: usize,
    color: [f32; 4],
    wind: f32,
) {
    let axis = (p1 - p0).normalize_or_zero();
    if axis.length_squared() < 1e-6 {
        return;
    }
    let up_ref = if axis.y.abs() > 0.92 { Vec3::X } else { Vec3::Y };
    let u = axis.cross(up_ref).normalize();
    let v = axis.cross(u).normalize();

    for i in 0..sides {
        let a0 = (i as f32 / sides as f32) * TAU;
        let a1 = ((i + 1) as f32 / sides as f32) * TAU;
        let d0 = u * a0.cos() + v * a0.sin();
        let d1 = u * a1.cos() + v * a1.sin();

        let v00 = p0 + d0 * r0;
        let v10 = p0 + d1 * r0;
        let v11 = p1 + d1 * r1;
        let v01 = p1 + d0 * r1;

        let n0 = d0.normalize_or_zero().to_array();
        let n1 = d1.normalize_or_zero().to_array();
        let idx = verts.len() as u32;
        verts.push(Vertex { pos: v00.to_array(), normal: n0, uv: [wind, 0.0], color });
        verts.push(Vertex { pos: v10.to_array(), normal: n1, uv: [wind, 0.0], color });
        verts.push(Vertex { pos: v11.to_array(), normal: n1, uv: [wind, 1.0], color });
        verts.push(Vertex { pos: v01.to_array(), normal: n0, uv: [wind, 1.0], color });
        indices.extend_from_slice(&[idx, idx + 1, idx + 2, idx, idx + 2, idx + 3]);
    }
}

/// Emits a double-sided botanical alpha-cutout leaf-sprig quad (`uv.x = 2.0 + local_u`)
/// with spherical crown-radial bent normals so crossed leaf cards never exhibit harsh X-seams.
fn push_leaf_card_quad(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    center: Vec3,
    crown_center: Vec3,
    axis_u: Vec3,
    axis_v: Vec3,
    half_w: f32,
    half_h: f32,
    shade_mult: f32,
) {
    let corners = [
        (center - axis_u * half_w - axis_v * half_h, [2.0, 0.0]),
        (center + axis_u * half_w - axis_v * half_h, [3.0, 0.0]),
        (center + axis_u * half_w + axis_v * half_h, [3.0, 1.0]),
        (center - axis_u * half_w + axis_v * half_h, [2.0, 1.0]),
    ];

    let mut bent_normals = [[0.0f32; 3]; 4];
    let mut colors = [[1.0f32; 4]; 4];
    for i in 0..4 {
        let rel = corners[i].0 - crown_center;
        let n = Vec3::new(rel.x, rel.y + 0.55, rel.z).normalize_or_zero();
        bent_normals[i] = n.to_array();
        // Vertical crown AO: deeper shaded interior/underside, sunlit bright outer crown tips
        let top_t = ((rel.y + 1.6) / 3.2).clamp(0.0, 1.0);
        let rad_t = (rel.length() / 2.2).clamp(0.0, 1.0);
        let lum = shade_mult * (0.62 + 0.34 * top_t + 0.16 * rad_t);
        colors[i] = [lum, lum, lum, 1.0];
    }

    // Front face
    let b0 = verts.len() as u32;
    for i in 0..4 {
        verts.push(Vertex {
            pos: corners[i].0.to_array(),
            normal: bent_normals[i],
            uv: corners[i].1,
            color: colors[i],
        });
    }
    indices.extend_from_slice(&[b0, b0 + 1, b0 + 2, b0, b0 + 2, b0 + 3]);

    // Back face (reversed winding, same crown-radial bent normal for seamless canopy lighting)
    let b1 = verts.len() as u32;
    for i in 0..4 {
        verts.push(Vertex {
            pos: corners[i].0.to_array(),
            normal: bent_normals[i],
            uv: corners[i].1,
            color: colors[i],
        });
    }
    indices.extend_from_slice(&[b1, b1 + 2, b1 + 1, b1, b1 + 3, b1 + 2]);
}

/// Crossed 3-plane botanical alpha-cutout leaf cluster (2 pitched vertical sprigs + 1 canopy cap)
/// giving crisp silhouetted tropical foliage from street level AND aerial views at ~12 tris/cluster.
pub fn push_leaf_cluster_cards(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    center: Vec3,
    crown_center: Vec3,
    radius_xz: f32,
    radius_y: f32,
    shade_mult: f32,
    seed: f32,
) {
    let base_ang = seed * 2.399_963; // golden-angle rotation per cluster

    // Card 1 & 2: Two intersecting pitched upright botanical sprigs (~60 deg apart)
    for k in 0..2 {
        let ang = base_ang + (k as f32) * 1.12;
        let tilt = if k == 0 { 0.24 } else { -0.22 };
        let horiz = Vec3::new(ang.cos(), 0.0, ang.sin());
        let depth = Vec3::new(-ang.sin(), 0.0, ang.cos());
        let up_tilted = (Vec3::Y + depth * tilt).normalize();
        push_leaf_card_quad(
            verts,
            indices,
            center,
            crown_center,
            horiz,
            up_tilted,
            radius_xz * 0.96,
            radius_y * 0.96,
            shade_mult,
        );
    }

    // Card 3: Tilted canopy-cap sprig so aerial/overhead views stay lush and full
    let cap_ang = base_ang + 2.24;
    let u_cap = Vec3::new(cap_ang.cos(), 0.26, cap_ang.sin()).normalize();
    let v_cap = Vec3::new(-cap_ang.sin(), -0.18, cap_ang.cos()).normalize();
    push_leaf_card_quad(
        verts,
        indices,
        center + Vec3::Y * (radius_y * 0.14),
        crown_center,
        u_cap,
        v_cap,
        radius_xz * 0.94,
        radius_xz * 0.88,
        shade_mult * 1.04,
    );
}

/// Sculpted low-poly organic foliage cluster (used for tiny ground blossom heads).
pub fn push_foliage_puff(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    center: Vec3,
    radius_xz: f32,
    radius_y: f32,
    shade_mult: f32,
    wind: f32,
    seed: f32,
) {
    let rings = 5usize;
    let segs = 9usize;
    let base = verts.len() as u32;

    for r in 0..=rings {
        let phi = (r as f32 / rings as f32) * PI;
        let sin_p = phi.sin();
        let cos_p = phi.cos();
        for s in 0..=segs {
            let theta = (s as f32 / segs as f32) * TAU;
            let (sin_t, cos_t) = theta.sin_cos();

            let bump = 1.0
                + 0.19 * (theta * 3.0 + seed).sin() * sin_p
                + 0.13 * (phi * 4.0 + seed * 1.7).cos()
                + 0.08 * (theta * 5.0 - phi * 3.0 + seed * 2.3).sin() * sin_p;

            let lx = cos_t * sin_p * radius_xz * bump;
            let ly = cos_p * radius_y * bump;
            let lz = sin_t * sin_p * radius_xz * bump;
            let pos = center + Vec3::new(lx, ly, lz);

            let n = Vec3::new(lx / radius_xz.max(0.1), ly / radius_y.max(0.1) + 0.25, lz / radius_xz.max(0.1))
                .normalize_or_zero();

            let top_t = (cos_p * 0.5 + 0.5).clamp(0.0, 1.0);
            let lum = shade_mult * (0.64 + 0.48 * top_t);
            verts.push(Vertex {
                pos: pos.to_array(),
                normal: n.to_array(),
                uv: [wind, top_t],
                color: [lum, lum, lum, 1.0],
            });
        }
    }

    let stride = (segs + 1) as u32;
    for r in 0..rings as u32 {
        for s in 0..segs as u32 {
            let i00 = base + r * stride + s;
            let i10 = i00 + 1;
            let i01 = i00 + stride;
            let i11 = i01 + 1;
            indices.extend_from_slice(&[i00, i01, i10, i10, i01, i11]);
        }
    }
}

pub fn push_box(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    min: Vec3,
    max: Vec3,
    color: [f32; 4],
    wind: f32,
) {
    push_box_uv(verts, indices, min, max, color, wind, None);
}

pub fn push_box_uv(
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    min: Vec3,
    max: Vec3,
    color: [f32; 4],
    uv_x: f32,
    fixed_uv_y: Option<f32>,
) {
    let corners = [
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, min.y, min.z),
        Vec3::new(max.x, max.y, min.z),
        Vec3::new(min.x, max.y, min.z),
        Vec3::new(min.x, min.y, max.z),
        Vec3::new(max.x, min.y, max.z),
        Vec3::new(max.x, max.y, max.z),
        Vec3::new(min.x, max.y, max.z),
    ];

    let faces: [([usize; 4], [f32; 3]); 6] = [
        ([4, 5, 6, 7], [0.0, 0.0, 1.0]),
        ([1, 0, 3, 2], [0.0, 0.0, -1.0]),
        ([5, 1, 2, 6], [1.0, 0.0, 0.0]),
        ([0, 4, 7, 3], [-1.0, 0.0, 0.0]),
        ([3, 7, 6, 2], [0.0, 1.0, 0.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
    ];

    for (quad, n) in faces {
        let base = verts.len() as u32;
        for &ci in &quad {
            let p = corners[ci];
            let h_t = fixed_uv_y.unwrap_or_else(|| {
                if (max.y - min.y).abs() > 1e-4 {
                    ((p.y - min.y) / (max.y - min.y)).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            });
            verts.push(Vertex {
                pos: p.to_array(),
                normal: n,
                uv: [uv_x, h_t],
                color,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

pub fn build_instance_unit_mesh(kind: InstanceKind) -> UnitMesh {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    match kind {
        InstanceKind::TreeOak => {
            // Warm Assamese rain-tree / banyan / mango bark (alpha = 0.0 -> never tinted)
            let bark = [0.42, 0.30, 0.21, 0.0];
            let bark_dark = [0.34, 0.24, 0.16, 0.0];
            push_angled_segment(&mut vertices, &mut indices, Vec3::new(0.0, -0.35, 0.0), Vec3::new(0.02, 0.65, -0.01), 0.30, 0.21, 7, bark_dark, 0.0);
            push_angled_segment(&mut vertices, &mut indices, Vec3::new(0.02, 0.62, -0.01), Vec3::new(-0.03, 2.35, 0.02), 0.21, 0.15, 7, bark, 0.02);

            // 5 spreading boughs visible through the alpha-cutout canopy
            let limbs = [
                (Vec3::new(-0.02, 2.00, 0.01), Vec3::new(0.95, 3.05, 0.50)),
                (Vec3::new(-0.02, 2.10, 0.01), Vec3::new(-0.96, 3.12, 0.35)),
                (Vec3::new(-0.02, 2.18, 0.01), Vec3::new(0.20, 3.18, -1.02)),
                (Vec3::new(-0.02, 2.22, 0.01), Vec3::new(-0.62, 3.10, -0.78)),
                (Vec3::new(-0.02, 2.25, 0.01), Vec3::new(-0.18, 3.65, 0.12)),
            ];
            for (a, b) in limbs {
                push_angled_segment(&mut vertices, &mut indices, a, b, 0.11, 0.052, 5, bark, 0.08);
            }

            // 11 crossed botanical alpha-cutout leaf-sprig clusters (132 tris vs 720 tris before!)
            let crown_center = Vec3::new(0.0, 3.35, 0.0);
            let clusters = [
                (Vec3::new(0.0, 3.40, 0.0), 1.48, 1.15, 0.90, 0.3),
                (Vec3::new(1.05, 3.05, 0.58), 1.24, 0.95, 0.98, 1.1),
                (Vec3::new(-1.05, 3.12, 0.42), 1.26, 0.96, 0.96, 2.2),
                (Vec3::new(0.24, 3.15, -1.08), 1.22, 0.94, 0.94, 3.4),
                (Vec3::new(-0.64, 3.22, -0.84), 1.15, 0.90, 0.92, 4.1),
                (Vec3::new(0.84, 3.42, -0.48), 1.16, 0.92, 1.02, 5.0),
                (Vec3::new(-0.22, 4.22, 0.14), 1.24, 0.98, 1.12, 6.2),
                (Vec3::new(0.42, 3.96, 0.56), 1.06, 0.86, 1.08, 7.1),
                (Vec3::new(-0.78, 3.82, 0.72), 1.02, 0.84, 1.04, 8.3),
                (Vec3::new(0.14, 3.88, -0.68), 1.05, 0.86, 1.04, 9.2),
                (Vec3::new(0.95, 3.68, 0.08), 0.98, 0.82, 1.06, 10.4),
            ];
            for (c, rxz, ry, shade, seed) in clusters {
                push_leaf_cluster_cards(&mut vertices, &mut indices, c, crown_center, rxz, ry, shade, seed);
            }
        }
        InstanceKind::TreeBirch => {
            // Tall slender Assamese sal / teak / krishnachura tree with pale-brown bark
            let bark = [0.58, 0.52, 0.44, 0.0];
            push_angled_segment(&mut vertices, &mut indices, Vec3::new(0.0, -0.35, 0.0), Vec3::new(0.03, 1.60, 0.0), 0.18, 0.13, 6, bark, 0.0);
            push_angled_segment(&mut vertices, &mut indices, Vec3::new(0.03, 1.58, 0.0), Vec3::new(-0.02, 3.40, 0.02), 0.13, 0.07, 6, bark, 0.05);
            push_angled_segment(&mut vertices, &mut indices, Vec3::new(0.0, 2.55, 0.0), Vec3::new(0.62, 3.25, 0.32), 0.07, 0.035, 4, bark, 0.08);
            push_angled_segment(&mut vertices, &mut indices, Vec3::new(0.0, 2.70, 0.0), Vec3::new(-0.58, 3.38, -0.28), 0.07, 0.035, 4, bark, 0.08);

            // 8 crossed botanical alpha-cutout leaf-sprig clusters (96 tris vs 540 tris before!)
            let crown_center = Vec3::new(0.0, 3.55, 0.0);
            let clusters = [
                (Vec3::new(0.0, 2.95, 0.0), 1.14, 0.96, 0.88, 0.8),
                (Vec3::new(0.72, 3.20, 0.38), 0.98, 0.86, 0.96, 1.9),
                (Vec3::new(-0.70, 3.28, -0.32), 1.00, 0.88, 0.94, 2.7),
                (Vec3::new(0.16, 3.62, -0.68), 0.96, 0.86, 0.98, 3.6),
                (Vec3::new(-0.26, 3.74, 0.62), 0.94, 0.86, 1.02, 4.5),
                (Vec3::new(0.56, 3.88, -0.22), 0.90, 0.84, 1.04, 5.4),
                (Vec3::new(-0.48, 4.02, 0.18), 0.88, 0.84, 1.06, 6.3),
                (Vec3::new(0.04, 4.48, 0.02), 0.98, 0.98, 1.12, 7.2),
            ];
            for (c, rxz, ry, shade, seed) in clusters {
                push_leaf_cluster_cards(&mut vertices, &mut indices, c, crown_center, rxz, ry, shade, seed);
            }
        }
        InstanceKind::Palm => {
            // Graceful curved Assamese betel-nut / coconut palm
            let bark = [0.52, 0.43, 0.33, 0.0];
            let pts = [
                Vec3::new(0.0, -0.35, 0.0),
                Vec3::new(0.08, 1.15, 0.04),
                Vec3::new(0.20, 2.60, 0.09),
                Vec3::new(0.26, 4.05, 0.11),
                Vec3::new(0.24, 5.20, 0.10),
            ];
            let radii = [0.22, 0.16, 0.13, 0.11, 0.095];
            for w in 0..4 {
                push_angled_segment(
                    &mut vertices,
                    &mut indices,
                    pts[w],
                    pts[w + 1],
                    radii[w],
                    radii[w + 1],
                    6,
                    bark,
                    w as f32 * 0.04,
                );
            }
            let crown = pts[4];
            let nut_col = [0.46, 0.34, 0.18, 0.0];
            for i in 0..3 {
                let a = (i as f32 / 3.0) * TAU;
                let nc = crown + Vec3::new(a.cos() * 0.14, -0.18, a.sin() * 0.14);
                push_box(&mut vertices, &mut indices, nc - Vec3::splat(0.09), nc + Vec3::splat(0.09), nut_col, 0.12);
            }
            for tier in 0..2 {
                let count = if tier == 0 { 6 } else { 4 };
                let lift = if tier == 0 { 0.32 } else { 0.68 };
                let droop = if tier == 0 { -0.58 } else { 0.05 };
                let reach = if tier == 0 { 1.75 } else { 1.25 };
                for i in 0..count {
                    let ang = (i as f32 / count as f32) * TAU + tier as f32 * 0.52;
                    let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
                    let side = Vec3::new(-ang.sin(), 0.0, ang.cos());
                    let p0 = crown;
                    let p1 = crown + dir * (reach * 0.55) + Vec3::Y * lift;
                    let p2 = crown + dir * reach + Vec3::Y * droop;

                    let c_mid = [0.95, 0.98, 0.92, 1.0];
                    let c_tip = [1.08, 1.10, 0.98, 1.0];
                    let w1 = 0.28;
                    let w2 = 0.18;
                    for &(a, b, wa, wb, col_a, col_b, wind_a, wind_b) in &[
                        (p0, p1, 0.08, w1, c_mid, c_mid, 0.35, 0.72),
                        (p1, p2, w1, w2, c_mid, c_tip, 0.72, 1.0),
                    ] {
                        let base = vertices.len() as u32;
                        let n_up = [0.0, 0.92, 0.0];
                        let n_dn = [0.0, -0.92, 0.0];
                        let va_l = (a - side * wa).to_array();
                        let va_r = (a + side * wa).to_array();
                        let vb_l = (b - side * wb - Vec3::Y * 0.08).to_array();
                        let vb_r = (b + side * wb - Vec3::Y * 0.08).to_array();
                        vertices.push(Vertex { pos: va_l, normal: n_up, uv: [wind_a, 0.5], color: col_a });
                        vertices.push(Vertex { pos: va_r, normal: n_up, uv: [wind_a, 0.5], color: col_a });
                        vertices.push(Vertex { pos: vb_r, normal: n_up, uv: [wind_b, 1.0], color: col_b });
                        vertices.push(Vertex { pos: vb_l, normal: n_up, uv: [wind_b, 1.0], color: col_b });
                        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
                        let b2 = vertices.len() as u32;
                        vertices.push(Vertex { pos: va_l, normal: n_dn, uv: [wind_a, 0.5], color: col_a });
                        vertices.push(Vertex { pos: va_r, normal: n_dn, uv: [wind_a, 0.5], color: col_a });
                        vertices.push(Vertex { pos: vb_r, normal: n_dn, uv: [wind_b, 1.0], color: col_b });
                        vertices.push(Vertex { pos: vb_l, normal: n_dn, uv: [wind_b, 1.0], color: col_b });
                        indices.extend_from_slice(&[b2, b2 + 2, b2 + 1, b2, b2 + 3, b2 + 2]);
                    }
                }
            }
        }
        InstanceKind::GrassBlade => {
            for i in 0..5 {
                let ang = (i as f32 / 5.0) * TAU + 0.25;
                let lean = 0.08 + (i % 2) as f32 * 0.05;
                let h = 0.28 + ((i * 37) % 10) as f32 * 0.016;
                let ox = ang.cos() * 0.06;
                let oz = ang.sin() * 0.06;
                let sx = -ang.sin() * 0.032;
                let sz = ang.cos() * 0.032;
                let tip_x = ox + ang.cos() * lean;
                let tip_z = oz + ang.sin() * lean;

                let n = [ang.cos() * 0.35, 0.93, ang.sin() * 0.35];
                let c0 = [0.70, 0.78, 0.65, 1.0];
                let c1 = [1.05, 1.08, 0.96, 1.0];
                let base = vertices.len() as u32;
                vertices.push(Vertex { pos: [ox - sx, -0.02, oz - sz], normal: n, uv: [0.95, 0.0], color: c0 });
                vertices.push(Vertex { pos: [ox + sx, -0.02, oz + sz], normal: n, uv: [0.95, 0.0], color: c0 });
                vertices.push(Vertex { pos: [tip_x, h, tip_z], normal: [0.0, 1.0, 0.0], uv: [1.0, 1.0], color: c1 });
                indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 1]);
            }
        }
        InstanceKind::FlowerWhite | InstanceKind::FlowerYellow => {
            push_prism(&mut vertices, &mut indices, 0.0, 0.0, -0.02, 0.24, 0.018, 0.012, 4, [0.28, 0.56, 0.22, 0.0], 0.85);
            push_foliage_puff(&mut vertices, &mut indices, Vec3::new(0.0, 0.27, 0.0), 0.075, 0.045, 1.0, 0.95, 0.5);
        }
        InstanceKind::StreetLight => {
            let steel = [0.48, 0.51, 0.54, 0.0];
            let lamp = [1.0, 0.95, 0.78, 0.0];
            push_prism(&mut vertices, &mut indices, 0.0, 0.0, -0.25, 5.5, 0.10, 0.065, 8, steel, 0.0);
            push_box(&mut vertices, &mut indices, Vec3::new(0.0, 5.32, -0.05), Vec3::new(1.18, 5.44, 0.05), steel, 0.0);
            push_box(&mut vertices, &mut indices, Vec3::new(0.84, 5.20, -0.14), Vec3::new(1.28, 5.33, 0.14), lamp, 0.0);
        }
        InstanceKind::UtilityPole => {
            let concrete = [0.56, 0.55, 0.53, 0.0];
            let cross = [0.38, 0.36, 0.34, 0.0];
            push_prism(&mut vertices, &mut indices, 0.0, 0.0, -0.25, 7.6, 0.14, 0.095, 6, concrete, 0.0);
            push_box(&mut vertices, &mut indices, Vec3::new(-0.92, 6.92, -0.06), Vec3::new(0.92, 7.05, 0.06), cross, 0.0);
            push_box(&mut vertices, &mut indices, Vec3::new(-0.92, 6.20, -0.06), Vec3::new(0.92, 6.32, 0.06), cross, 0.0);
        }
    }

    UnitMesh { vertices, indices }
}

/// Builds an instanced unit mesh, preferring bundled CC0 `.glb` assets when available.
pub fn build_instance_unit_mesh_with_assets(
    kind: InstanceKind,
    assets_dir: &std::path::Path,
) -> UnitMesh {
    if kind == InstanceKind::StreetLight {
        let p = assets_dir.join("models/streetlight.glb");
        if p.exists() {
            if let Ok(unit) = crate::asset_loader::load_glb_file(
                &p,
                crate::asset_loader::GlbLoadOptions {
                    target_height: Some(5.6),
                    ground_base: true,
                    y_offset: -0.15,
                    emissive_material_name: Some("Light"),
                    ..Default::default()
                },
            ) {
                return unit;
            }
        }
    }
    build_instance_unit_mesh(kind)
}
