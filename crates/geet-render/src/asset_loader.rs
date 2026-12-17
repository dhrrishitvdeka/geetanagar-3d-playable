use std::path::Path;

use anyhow::{bail, Context, Result};
use geet_world::Vertex;
use glam::{Mat3, Mat4, Quat, Vec3};

use crate::mesh_gen::UnitMesh;

/// Options controlling how a `.glb` / `.gltf` mesh is normalized into a `UnitMesh`
/// compatible with `geet-render`'s instanced PBR pipeline.
#[derive(Debug, Clone, Copy)]
pub struct GlbLoadOptions {
    /// If `Some(h)`, uniformly scales the loaded mesh so its Y extent equals `h`.
    pub target_height: Option<f32>,
    /// Centers the mesh in X/Z around `0.0` and shifts its lowest Y vertex to `y_offset`.
    pub ground_base: bool,
    /// Vertical offset applied after grounding (e.g., `-0.02` to seat firmly on sloped terrain).
    pub y_offset: f32,
    /// Optional Y-axis rotation in radians applied before centering (e.g. `PI` to turn `+Z` models to `-Z`).
    pub yaw_rad: f32,
    /// Multiplier / fallback RGBA vertex color (in sRGB).
    /// Convention: `alpha == 0.0` preserves intrinsic vertex color, `alpha == 1.0` allows instance tinting.
    pub default_color: [f32; 4],
    /// If `Some(name)`, primitives whose material name matches `name` receive `[1.0, 1.0, 1.0, 1.0]`
    /// so `inst_color.rgb` dynamically paints only that surface (e.g. car body paint).
    pub tint_material_name: Option<&'static str>,
    /// If `Some(name)`, primitives whose material name matches `name` receive emissive alpha `0.45`
    /// so `world.wgsl` blooms them warmly at dusk and night (e.g. streetlamp globes).
    pub emissive_material_name: Option<&'static str>,
    /// Wind sway factor written to `uv.x` when `preserve_uvs` is `false`.
    pub wind_weight: f32,
    /// If `true`, preserves `TEX_COORD_0` UVs from the glTF primitive instead of writing `[wind_weight, h_t]`.
    pub preserve_uvs: bool,
}

impl Default for GlbLoadOptions {
    fn default() -> Self {
        Self {
            target_height: None,
            ground_base: true,
            y_offset: 0.0,
            yaw_rad: 0.0,
            default_color: [1.0, 1.0, 1.0, 0.0],
            tint_material_name: None,
            emissive_material_name: None,
            wind_weight: 0.0,
            preserve_uvs: false,
        }
    }
}

#[inline]
fn linear_to_srgb_channel(c: f32) -> f32 {
    c.clamp(0.0, 1.0).powf(1.0 / 2.2)
}

/// Loads a `.glb` or `.gltf` file from disk into a merged `UnitMesh`.
pub fn load_glb_file(path: &Path, opts: GlbLoadOptions) -> Result<UnitMesh> {
    let (doc, buffers, _images) =
        gltf::import(path).with_context(|| format!("failed to import glTF/GLB: {}", path.display()))?;
    extract_unit_mesh(&doc, &buffers, opts)
}

/// Loads an in-memory `.glb` byte slice into a merged `UnitMesh`.
pub fn load_glb_bytes(bytes: &[u8], opts: GlbLoadOptions) -> Result<UnitMesh> {
    let (doc, buffers, _images) =
        gltf::import_slice(bytes).context("failed to import glTF/GLB from bytes")?;
    extract_unit_mesh(&doc, &buffers, opts)
}

fn extract_unit_mesh(
    doc: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    opts: GlbLoadOptions,
) -> Result<UnitMesh> {
    let mut positions: Vec<Vec3> = Vec::new();
    let mut normals: Vec<Vec3> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut colors: Vec<[f32; 4]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();

    if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
        for node in scene.nodes() {
            traverse_node(
                &node,
                Mat4::IDENTITY,
                buffers,
                opts,
                &mut positions,
                &mut normals,
                &mut uvs,
                &mut colors,
                &mut indices,
            );
        }
    } else {
        for mesh in doc.meshes() {
            append_mesh(
                &mesh,
                Mat4::IDENTITY,
                buffers,
                opts,
                &mut positions,
                &mut normals,
                &mut uvs,
                &mut colors,
                &mut indices,
            );
        }
    }

    if positions.is_empty() || indices.is_empty() {
        bail!("glTF/GLB asset contained no renderable triangle geometry");
    }

    // Apply optional Y-axis facing alignment (e.g. +Z -> -Z)
    if opts.yaw_rad.abs() > 1e-5 {
        let q = Quat::from_rotation_y(opts.yaw_rad);
        for p in &mut positions {
            *p = q * *p;
        }
        for n in &mut normals {
            *n = (q * *n).normalize_or_zero();
        }
    }

    let mut min_p = Vec3::splat(f32::INFINITY);
    let mut max_p = Vec3::splat(f32::NEG_INFINITY);
    for &p in &positions {
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }

    let size = max_p - min_p;
    let scale = match opts.target_height {
        Some(h) if size.y > 1e-4 => h / size.y,
        _ => 1.0,
    };
    let center_xz = if opts.ground_base {
        Vec3::new((min_p.x + max_p.x) * 0.5, min_p.y, (min_p.z + max_p.z) * 0.5)
    } else {
        Vec3::ZERO
    };

    let mut final_min_y = f32::INFINITY;
    let mut final_max_y = f32::NEG_INFINITY;
    for p in &mut positions {
        *p = (*p - center_xz) * scale;
        p.y += opts.y_offset;
        final_min_y = final_min_y.min(p.y);
        final_max_y = final_max_y.max(p.y);
    }

    let inv_h = 1.0 / (final_max_y - final_min_y).max(1e-4);
    let mut vertices = Vec::with_capacity(positions.len());
    for i in 0..positions.len() {
        let uv = if opts.preserve_uvs {
            uvs[i]
        } else {
            let h_t = ((positions[i].y - final_min_y) * inv_h).clamp(0.0, 1.0);
            [opts.wind_weight, h_t]
        };
        vertices.push(Vertex {
            pos: positions[i].to_array(),
            normal: normals[i].normalize_or_zero().to_array(),
            uv,
            color: colors[i],
        });
    }

    Ok(UnitMesh { vertices, indices })
}

#[allow(clippy::too_many_arguments)]
fn traverse_node(
    node: &gltf::Node,
    parent_transform: Mat4,
    buffers: &[gltf::buffer::Data],
    opts: GlbLoadOptions,
    positions: &mut Vec<Vec3>,
    normals: &mut Vec<Vec3>,
    uvs: &mut Vec<[f32; 2]>,
    colors: &mut Vec<[f32; 4]>,
    indices: &mut Vec<u32>,
) {
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    let world = parent_transform * local;

    if let Some(mesh) = node.mesh() {
        append_mesh(
            &mesh,
            world,
            buffers,
            opts,
            positions,
            normals,
            uvs,
            colors,
            indices,
        );
    }

    for child in node.children() {
        traverse_node(
            &child,
            world,
            buffers,
            opts,
            positions,
            normals,
            uvs,
            colors,
            indices,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn append_mesh(
    mesh: &gltf::Mesh,
    transform: Mat4,
    buffers: &[gltf::buffer::Data],
    opts: GlbLoadOptions,
    positions: &mut Vec<Vec3>,
    normals: &mut Vec<Vec3>,
    uvs: &mut Vec<[f32; 2]>,
    colors: &mut Vec<[f32; 4]>,
    indices: &mut Vec<u32>,
) {
    let normal_mat = Mat3::from_mat4(transform).inverse().transpose();

    for primitive in mesh.primitives() {
        if primitive.mode() != gltf::mesh::Mode::Triangles {
            continue;
        }
        let reader = primitive.reader(|buf| buffers.get(buf.index()).map(|d| d.0.as_slice()));
        let Some(pos_iter) = reader.read_positions() else {
            continue;
        };

        let base_vertex = positions.len() as u32;
        let prim_positions: Vec<Vec3> = pos_iter
            .map(|p| transform.transform_point3(Vec3::from_array(p)))
            .collect();
        let vert_count = prim_positions.len();
        if vert_count == 0 {
            continue;
        }

        let prim_normals: Vec<Vec3> = match reader.read_normals() {
            Some(iter) => iter
                .map(|n| (normal_mat * Vec3::from_array(n)).normalize_or_zero())
                .collect(),
            None => vec![Vec3::Y; vert_count],
        };

        let prim_uvs: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
            Some(tc) => tc.into_f32().collect(),
            None => vec![[0.0, 0.0]; vert_count],
        };

        let mat = primitive.material();
        let is_tinted_mat = opts
            .tint_material_name
            .zip(mat.name())
            .is_some_and(|(target, name)| name == target);
        let is_emissive_mat = opts
            .emissive_material_name
            .zip(mat.name())
            .is_some_and(|(target, name)| name == target);

        // glTF 2.0 baseColorFactor is linear RGB; convert to sRGB for world.wgsl's srgb_to_linear()
        let mat_base = mat.pbr_metallic_roughness().base_color_factor();
        let fallback_col = if is_tinted_mat {
            [1.0, 1.0, 1.0, 1.0]
        } else if is_emissive_mat {
            [1.0, 0.92, 0.62, 0.45]
        } else {
            [
                linear_to_srgb_channel(mat_base[0]) * opts.default_color[0],
                linear_to_srgb_channel(mat_base[1]) * opts.default_color[1],
                linear_to_srgb_channel(mat_base[2]) * opts.default_color[2],
                opts.default_color[3],
            ]
        };

        let prim_colors: Vec<[f32; 4]> = if is_tinted_mat {
            vec![fallback_col; vert_count]
        } else {
            match reader.read_colors(0) {
                Some(c) => c
                    .into_rgba_f32()
                    .map(|rgba| {
                        [
                            linear_to_srgb_channel(rgba[0]) * fallback_col[0],
                            linear_to_srgb_channel(rgba[1]) * fallback_col[1],
                            linear_to_srgb_channel(rgba[2]) * fallback_col[2],
                            opts.default_color[3],
                        ]
                    })
                    .collect(),
                None => vec![fallback_col; vert_count],
            }
        };

        let prim_indices: Vec<u32> = match reader.read_indices() {
            Some(idx) => idx.into_u32().map(|i| base_vertex + i).collect(),
            None => (0..vert_count as u32).map(|i| base_vertex + i).collect(),
        };

        let had_normals = reader.read_normals().is_some();
        positions.extend_from_slice(&prim_positions);
        normals.extend_from_slice(&prim_normals);
        uvs.extend_from_slice(&prim_uvs);
        colors.extend_from_slice(&prim_colors);
        indices.extend_from_slice(&prim_indices);

        if !had_normals {
            for i in base_vertex as usize..normals.len() {
                normals[i] = Vec3::ZERO;
            }
            for tri in prim_indices.chunks_exact(3) {
                let a = positions[tri[0] as usize];
                let b = positions[tri[1] as usize];
                let c = positions[tri[2] as usize];
                let fn_vec = (b - a).cross(c - a);
                normals[tri[0] as usize] += fn_vec;
                normals[tri[1] as usize] += fn_vec;
                normals[tri[2] as usize] += fn_vec;
            }
            for i in base_vertex as usize..normals.len() {
                let n = normals[i];
                normals[i] = if n.length_squared() > 1e-8 {
                    n.normalize()
                } else {
                    Vec3::Y
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn build_minimal_test_glb() -> Vec<u8> {
        let mut bin = Vec::new();
        let verts: [[f32; 3]; 3] = [
            [-0.5, 0.2, 0.0],
            [0.5, 0.2, 0.0],
            [0.0, 1.2, 0.0],
        ];
        for v in verts {
            for c in v {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        for idx in [0u16, 1u16, 2u16] {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
        while bin.len() % 4 != 0 {
            bin.push(0);
        }

        let json_str = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":6}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-0.5,0.2,0.0],"max":[0.5,1.2,0.0]}},{{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}]}}"#,
            bin.len()
        );
        let mut json_bytes = json_str.into_bytes();
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }

        let total_len = (12 + 8 + json_bytes.len() + 8 + bin.len()) as u32;
        let mut glb = Vec::with_capacity(total_len as usize);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&total_len.to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
        glb.extend_from_slice(&bin);
        glb
    }

    #[test]
    fn loads_embedded_glb_triangle_into_unit_mesh() {
        let glb = build_minimal_test_glb();
        let mesh = load_glb_bytes(
            &glb,
            GlbLoadOptions {
                target_height: Some(2.0),
                ground_base: true,
                y_offset: 0.0,
                ..Default::default()
            },
        )
        .expect("embedded GLB should load");

        assert_eq!(mesh.vertices.len(), 3);
        assert_eq!(mesh.indices, vec![0, 1, 2]);
        let min_y = mesh.vertices.iter().map(|v| v.pos[1]).fold(f32::INFINITY, f32::min);
        let max_y = mesh.vertices.iter().map(|v| v.pos[1]).fold(f32::NEG_INFINITY, f32::max);
        assert!((min_y - 0.0).abs() < 1e-4, "expected grounded min_y=0, got {min_y}");
        assert!((max_y - 2.0).abs() < 1e-4, "expected scaled max_y=2, got {max_y}");
        assert!(mesh.vertices[0].normal[2] > 0.99);
    }

    #[test]
    fn loads_all_bundled_cc0_models() {
        let models_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
        let specs = [
            ("cow.glb", 1.38, PI, None),
            ("dog.glb", 0.58, PI, None),
            ("goat.glb", 0.72, PI, None),
            ("car.glb", 1.48, PI, Some("Blue")),
            ("bus.glb", 2.95, -FRAC_PI_2, None),
            ("bike.glb", 1.05, 0.0, None),
            ("streetlight.glb", 5.60, 0.0, None),
        ];
        for (name, h, yaw, tint_mat) in specs {
            let p = models_dir.join(name);
            assert!(p.exists(), "missing bundled CC0 model {}", p.display());
            let mesh = load_glb_file(
                &p,
                GlbLoadOptions {
                    target_height: Some(h),
                    ground_base: true,
                    y_offset: 0.0,
                    yaw_rad: yaw,
                    tint_material_name: tint_mat,
                    ..Default::default()
                },
            )
            .unwrap_or_else(|e| panic!("failed to load {name}: {e}"));
            assert!(mesh.vertices.len() > 30, "{name} too few vertices");
            assert!(mesh.indices.len() >= 30, "{name} too few indices");
            let min_y = mesh.vertices.iter().map(|v| v.pos[1]).fold(f32::INFINITY, f32::min);
            let max_y = mesh.vertices.iter().map(|v| v.pos[1]).fold(f32::NEG_INFINITY, f32::max);
            assert!(min_y.abs() < 1e-3, "{name} min_y={min_y}");
            assert!((max_y - h).abs() < 1e-2, "{name} max_y={max_y} expected {h}");
        }
    }
}
