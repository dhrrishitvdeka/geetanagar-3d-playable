pub mod buildings;
pub mod collider;
pub mod landmarks;
pub mod mesh;
pub mod roads;
pub mod terrain;
pub mod vegetation;

pub use collider::ColliderGrid;

use geet_data::GeoData;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QualityPreset {
    Low,
    Medium,
    High,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct InstanceRaw {
    pub model: [[f32; 4]; 4],
    pub color: [f32; 4],
}

#[derive(Debug, Clone, Copy)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn empty() -> Self {
        Self {
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
        }
    }

    #[inline]
    pub fn expand_point(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    pub fn from_vertices(verts: &[Vertex]) -> Self {
        let mut aabb = Self::empty();
        for v in verts {
            aabb.expand_point(Vec3::from_array(v.pos));
        }
        if verts.is_empty() {
            aabb.min = Vec3::ZERO;
            aabb.max = Vec3::ZERO;
        }
        aabb
    }

    /// Standard positive-vertex frustum plane test. Each plane is `[a, b, c, d]`
    /// representing `a*x + b*y + c*z + d >= 0` for points inside the frustum.
    pub fn intersects_frustum(&self, planes: &[[f32; 4]; 6]) -> bool {
        for p in planes {
            let px = if p[0] >= 0.0 { self.max.x } else { self.min.x };
            let py = if p[1] >= 0.0 { self.max.y } else { self.min.y };
            let pz = if p[2] >= 0.0 { self.max.z } else { self.min.z };
            if p[0] * px + p[1] * py + p[2] * pz + p[3] < 0.0 {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaterialKind {
    Terrain,
    Road,
    Building,
    Foliage,
    Emissive,
}

impl MaterialKind {
    fn sort_order(self) -> u8 {
        match self {
            MaterialKind::Terrain => 0,
            MaterialKind::Road => 1,
            MaterialKind::Building => 2,
            MaterialKind::Foliage => 3,
            MaterialKind::Emissive => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InstanceKind {
    TreeOak,
    TreeBirch,
    Palm,
    GrassBlade,
    FlowerWhite,
    FlowerYellow,
    StreetLight,
    UtilityPole,
}

pub struct SectorChunk {
    pub sector: (i32, i32),
    pub material: MaterialKind,
    pub aabb: Aabb,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

pub struct InstanceBatch {
    pub kind: InstanceKind,
    pub instances: Vec<InstanceRaw>,
}

#[derive(Debug, Clone, Copy)]
pub struct DeckSpec {
    pub cx: f32,
    pub cy: f32,
    pub h: f32,
    pub radius: f32,
}

#[derive(Debug, Clone, Default)]
pub struct WorldStats {
    pub total_vertices: usize,
    pub total_triangles: usize,
    pub total_chunks: usize,
    pub total_instances: usize,
    pub building_count: usize,
    pub collider_segments: usize,
}

pub struct BuiltWorld {
    pub chunks: Vec<SectorChunk>,
    pub instance_batches: Vec<InstanceBatch>,
    pub colliders: ColliderGrid,
    pub deck: DeckSpec,
    pub build_ms: u64,
    pub stats: WorldStats,
}

impl BuiltWorld {
    pub fn build(geo: &GeoData, quality: QualityPreset) -> Self {
        let t0 = Instant::now();
        let deck = landmarks::compute_deck_spec(geo);

        // Run all 5 procedural world builders in parallel via rayon::join
        let (((terrain_acc, bld_res), (road_res, lm_res)), veg_batches) = rayon::join(
            || {
                rayon::join(
                    || {
                        rayon::join(
                            || terrain::build_terrain(geo, quality),
                            || buildings::build_buildings(geo, deck, quality),
                        )
                    },
                    || {
                        rayon::join(
                            || roads::build_roads(geo, quality),
                            || landmarks::build_landmarks(geo, deck, quality),
                        )
                    },
                )
            },
            || vegetation::build_vegetation(geo, deck, quality),
        );

        // Merge static geometry into 100m x 100m (sector_x, sector_y, MaterialKind) SectorChunks
        let mut merged = terrain_acc;
        merged.merge(bld_res.geometry);
        merged.merge(road_res.geometry);
        merged.merge(lm_res.geometry);

        let mut chunks: Vec<SectorChunk> = merged
            .buckets
            .into_iter()
            .filter(|(_, raw)| !raw.indices.is_empty() && !raw.vertices.is_empty())
            .map(|((sector, material), raw)| {
                let aabb = Aabb::from_vertices(&raw.vertices);
                SectorChunk {
                    sector,
                    material,
                    aabb,
                    vertices: raw.vertices,
                    indices: raw.indices,
                }
            })
            .collect();

        chunks.sort_by_key(|c| (c.material.sort_order(), c.sector.0, c.sector.1));

        // Assemble collider grid
        let mut colliders = ColliderGrid::new();
        colliders.extend_segments(bld_res.colliders);
        colliders.extend_segments(road_res.colliders);
        for chunk in chunks.iter().filter(|c| c.material == MaterialKind::Road) {
            colliders.index_road(chunk, geo);
        }
        colliders.extend_segments(lm_res.colliders);

        // Assemble instance batches
        let mut instance_batches = veg_batches;
        instance_batches.push(road_res.street_lights);
        instance_batches.push(road_res.utility_poles);

        let total_vertices: usize = chunks.iter().map(|c| c.vertices.len()).sum();
        let total_triangles: usize = chunks.iter().map(|c| c.indices.len() / 3).sum();
        let total_instances: usize = instance_batches.iter().map(|b| b.instances.len()).sum();

        let stats = WorldStats {
            total_vertices,
            total_triangles,
            total_chunks: chunks.len(),
            total_instances,
            building_count: bld_res.building_count,
            collider_segments: colliders.segment_count(),
        };

        Self {
            chunks,
            instance_batches,
            colliders,
            deck,
            build_ms: t0.elapsed().as_millis() as u64,
            stats,
        }
    }

    /// Ground elevation in meters at map-space `(x, y)`, accounting for the Viewpoint lookout deck.
    pub fn ground_at(&self, geo: &GeoData, x: f32, y: f32) -> f32 {
        let base = geo.h_at(x, y);
        if (x - self.deck.cx).abs() <= 5.0 && (y - self.deck.cy).abs() <= 3.5 {
            base.max(self.deck.h)
        } else {
            base
        }
    }

    /// Returns true if map-space `(x, y)` is within 30m of the Viewpoint lookout deck.
    pub fn near_deck(&self, x: f32, y: f32) -> bool {
        (x - self.deck.cx).hypot(y - self.deck.cy) < 30.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;
    use std::path::PathBuf;

    fn load_geo() -> GeoData {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        GeoData::load_from_dir(&data_dir).expect("load Geetanagar dataset")
    }

    #[test]
    fn builds_full_world_and_verifies_stats_and_normals() {
        let geo = load_geo();
        let world = BuiltWorld::build(&geo, QualityPreset::Medium);

        println!(
            "BuiltWorld (Medium): {} ms | chunks={} | verts={} | tris={} | instances={} | buildings={} | colliders={}",
            world.build_ms,
            world.stats.total_chunks,
            world.stats.total_vertices,
            world.stats.total_triangles,
            world.stats.total_instances,
            world.stats.building_count,
            world.stats.collider_segments
        );

        let expected_valid = geo.buildings.iter().filter(|b| b.p.len() >= 3).count();
        assert_eq!(world.stats.building_count, expected_valid);
        assert!(world.stats.building_count >= 1400);
        assert!(world.stats.total_chunks > 50);
        assert!(world.stats.total_vertices > 50_000);
        assert!(world.stats.total_triangles > 50_000);
        assert!(world.stats.total_instances > 1_000);
        assert!(world.stats.collider_segments > 5_000);

        // Verify all flat building roof triangles (normal.y > 0.99) have upward CCW geometric winding
        let mut flat_roof_tris = 0usize;
        for chunk in world
            .chunks
            .iter()
            .filter(|c| c.material == MaterialKind::Building)
        {
            for tri in chunk.indices.chunks_exact(3) {
                let v0 = chunk.vertices[tri[0] as usize];
                let v1 = chunk.vertices[tri[1] as usize];
                let v2 = chunk.vertices[tri[2] as usize];
                if v0.normal[1] > 0.99 && v1.normal[1] > 0.99 && v2.normal[1] > 0.99 {
                    let a = Vec3::from_array(v0.pos);
                    let b = Vec3::from_array(v1.pos);
                    let c = Vec3::from_array(v2.pos);
                    let cross = (b - a).cross(c - a);
                    assert!(
                        cross.y >= -1e-5,
                        "inverted roof triangle detected: cross.y = {}",
                        cross.y
                    );
                    flat_roof_tris += 1;
                }
            }
        }
        assert!(flat_roof_tris > 1_000, "expected thousands of flat roof triangles");
    }

    #[test]
    fn terrain_and_deck_heights_and_near_deck() {
        let geo = load_geo();
        let world = BuiltWorld::build(&geo, QualityPreset::Low);

        assert!((world.deck.cx - geo.viewpoint[0]).abs() < 1e-3);
        assert!((world.deck.cy - geo.viewpoint[1]).abs() < 1e-3);
        assert!(world.deck.h > 25.0);

        // On deck: ground_at returns at least deck.h
        let g_deck = world.ground_at(&geo, world.deck.cx, world.deck.cy);
        assert!(g_deck >= world.deck.h - 1e-4);
        assert!(world.near_deck(world.deck.cx + 10.0, world.deck.cy - 10.0));
        assert!(!world.near_deck(0.0, 0.0));

        // Away from deck: matches geo.h_at
        let fc = geo.field_center();
        assert!((world.ground_at(&geo, fc.x, fc.y) - geo.h_at(fc.x, fc.y)).abs() < 1e-5);

        // Field gate at x = -26 should be open (not blocked by boundary wall)
        let (mr_y, hw) = geo.main_road_at(-26.0);
        let gate_pos = Vec2::new(-26.0, mr_y + hw + 3.2);
        assert!(
            !world.colliders.blocked_by_seg(gate_pos, 0.35),
            "field gate at x=-26 should be open"
        );
    }

    #[test]
    fn collider_blocks_and_slides_smoothly_without_tunneling() {
        let mut grid = ColliderGrid::new();
        grid.add_collider(Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0));
        assert_eq!(grid.segment_count(), 1);

        // Touching wall is blocked; far from wall is clear
        assert!(grid.blocked_by_seg(Vec2::new(5.0, 0.25), 0.4));
        assert!(!grid.blocked_by_seg(Vec2::new(5.0, 1.0), 0.4));

        // Moving diagonally into the wall should slide along +X without crossing y=0
        let start = Vec2::new(2.0, 1.0);
        let target = Vec2::new(6.0, -2.0);
        let resolved = grid.resolve_move(start, target, 0.4);
        assert!(
            resolved.y >= 0.39,
            "player tunneled through wall: resolved = {:?}",
            resolved
        );
        assert!(
            resolved.x > 5.0,
            "player did not slide along wall: resolved = {:?}",
            resolved
        );
        assert!(!grid.blocked_by_seg(resolved, 0.38));

        // Polygon helper adds all edges
        grid.add_polygon(&[[20.0, 20.0], [25.0, 20.0], [25.0, 25.0], [20.0, 25.0]]);
        assert_eq!(grid.segment_count(), 5);
        assert!(grid.blocked_by_seg(Vec2::new(22.5, 20.1), 0.3));
    }

    #[test]
    fn aabb_frustum_intersection() {
        let aabb = Aabb {
            min: Vec3::new(-1.0, -1.0, -1.0),
            max: Vec3::new(1.0, 1.0, 1.0),
        };
        // Box [-10, 10]^3 planes pointing inward
        let planes = [
            [1.0, 0.0, 0.0, 10.0],
            [-1.0, 0.0, 0.0, 10.0],
            [0.0, 1.0, 0.0, 10.0],
            [0.0, -1.0, 0.0, 10.0],
            [0.0, 0.0, 1.0, 10.0],
            [0.0, 0.0, -1.0, 10.0],
        ];
        assert!(aabb.intersects_frustum(&planes));

        let outside = Aabb {
            min: Vec3::new(15.0, 0.0, 0.0),
            max: Vec3::new(20.0, 5.0, 5.0),
        };
        assert!(!outside.intersects_frustum(&planes));
    }

    #[test]
    fn full_world_zero_nan_inf_and_zero_degenerate_triangles() {
        let geo = load_geo();
        let world = BuiltWorld::build(&geo, QualityPreset::Medium);

        let mut total_verts = 0usize;
        let mut total_tris = 0usize;
        let mut bldg_tris = 0usize;

        for chunk in &world.chunks {
            for (vi, v) in chunk.vertices.iter().enumerate() {
                for &c in &v.pos {
                    assert!(
                        c.is_finite(),
                        "non-finite vertex pos in chunk {:?} ({:?}) vert {}: {:?}",
                        chunk.sector,
                        chunk.material,
                        vi,
                        v.pos
                    );
                }
                for &n in &v.normal {
                    assert!(
                        n.is_finite(),
                        "non-finite vertex normal in chunk {:?} ({:?}) vert {}: {:?}",
                        chunk.sector,
                        chunk.material,
                        vi,
                        v.normal
                    );
                }
                let nlen_sq =
                    v.normal[0] * v.normal[0] + v.normal[1] * v.normal[1] + v.normal[2] * v.normal[2];
                assert!(
                    nlen_sq > 0.5,
                    "zero/unnormalized normal in chunk {:?} ({:?}) vert {}: {:?}",
                    chunk.sector,
                    chunk.material,
                    vi,
                    v.normal
                );
                total_verts += 1;
            }

            assert_eq!(chunk.indices.len() % 3, 0);
            for (ti, tri) in chunk.indices.chunks_exact(3).enumerate() {
                let v0 = chunk.vertices[tri[0] as usize];
                let v1 = chunk.vertices[tri[1] as usize];
                let v2 = chunk.vertices[tri[2] as usize];
                let a = Vec3::from_array(v0.pos);
                let b = Vec3::from_array(v1.pos);
                let c = Vec3::from_array(v2.pos);
                let cross = (b - a).cross(c - a);
                assert!(
                    cross.length_squared() >= 1e-10,
                    "degenerate zero-area triangle in chunk {:?} ({:?}) tri {}: a={:?} b={:?} c={:?}",
                    chunk.sector,
                    chunk.material,
                    ti,
                    a,
                    b,
                    c
                );

                if chunk.material == MaterialKind::Building {
                    let avg_n = Vec3::from_array(v0.normal)
                        + Vec3::from_array(v1.normal)
                        + Vec3::from_array(v2.normal);
                    assert!(
                        cross.dot(avg_n) >= -1e-5,
                        "inverted winding in building chunk {:?} tri {}: dot={}",
                        chunk.sector,
                        ti,
                        cross.dot(avg_n)
                    );
                    bldg_tris += 1;
                }
                total_tris += 1;
            }
        }

        println!(
            "Full-world geometry audit passed: {} verts, {} total tris ({} building tris), 0 NaN/Inf, 0 degenerate",
            total_verts, total_tris, bldg_tris
        );
        assert!(total_verts > 50_000);
        assert!(total_tris > 50_000);
        assert!(bldg_tris > 10_000);
    }

    #[test]
    fn all_buildings_roof_containment_upward_normals_and_grounded_foundations() {
        let geo = load_geo();
        let deck = landmarks::compute_deck_spec(&geo);

        let mut audited = 0usize;
        let mut tin_star_hips = 0usize;
        let mut tin_ear_clipped = 0usize;
        let mut rcc_flat = 0usize;
        let mut total_roof_tris = 0usize;
        let mut arch_counts = buildings::ArchetypeCounts::default();

        for (bi, b) in geo.buildings.iter().enumerate() {
            let Some(audit) = buildings::build_single_building_for_audit(
                &geo,
                deck,
                bi,
                b,
                QualityPreset::Medium,
            ) else {
                continue;
            };
            audited += 1;
            arch_counts.record(audit.archetype, audit.has_compound_wall);
            if audit.is_tin {
                if audit.used_star_hip {
                    tin_star_hips += 1;
                } else {
                    tin_ear_clipped += 1;
                }
            } else {
                rcc_flat += 1;
            }

            // 1. Check all vertices finite, all triangles non-degenerate, and track min Y
            let mut min_vertex_y = f32::INFINITY;
            for mesh in audit.acc.buckets.values() {
                for v in &mesh.vertices {
                    assert!(v.pos.iter().all(|c| c.is_finite()), "building {} has non-finite pos", bi);
                    assert!(v.normal.iter().all(|c| c.is_finite()), "building {} has non-finite normal", bi);
                    min_vertex_y = min_vertex_y.min(v.pos[1]);
                }
                for tri in mesh.indices.chunks_exact(3) {
                    let a = Vec3::from_array(mesh.vertices[tri[0] as usize].pos);
                    let b_v = Vec3::from_array(mesh.vertices[tri[1] as usize].pos);
                    let c_v = Vec3::from_array(mesh.vertices[tri[2] as usize].pos);
                    let cross = (b_v - a).cross(c_v - a);
                    assert!(
                        cross.length_squared() >= 1e-10,
                        "building {} has degenerate triangle",
                        bi
                    );
                }
            }

            // 2. Zero buildings floating above terrain
            assert!(
                min_vertex_y <= audit.min_terrain_y,
                "building {} floats above terrain: min_vertex_y={} > min_terrain_y={}",
                bi,
                min_vertex_y,
                audit.min_terrain_y
            );

            // 3. Every roof triangle has upward normal AND 2D centroid strictly inside footprint
            assert!(
                !audit.roof_tris.is_empty(),
                "building {} produced zero roof triangles",
                bi
            );
            for (ti, &(pts3, nrm)) in audit.roof_tris.iter().enumerate() {
                assert!(
                    nrm.y > 0.0,
                    "building {} roof tri {} has non-upward normal {:?}",
                    bi,
                    ti,
                    nrm
                );
                let cross = (pts3[1] - pts3[0]).cross(pts3[2] - pts3[0]);
                assert!(
                    cross.length_squared() >= 1e-10,
                    "building {} roof tri {} is degenerate",
                    bi,
                    ti
                );
                let cx = (pts3[0].x + pts3[1].x + pts3[2].x) / 3.0;
                let cy = -(pts3[0].z + pts3[1].z + pts3[2].z) / 3.0;
                assert!(
                    buildings::point_in_poly_strict(cx, cy, &audit.footprint),
                    "building {} (is_tin={}, star_hip={}) roof tri {} centroid ({:.3}, {:.3}) lies OUTSIDE footprint!",
                    bi,
                    audit.is_tin,
                    audit.used_star_hip,
                    ti,
                    cx,
                    cy
                );
                total_roof_tris += 1;
            }
        }

        println!(
            "Per-building audit passed: {} buildings (tin_star_hip={}, tin_ear_clipped={}, rcc_flat={}), {} roof tris, 0 overhangs, 0 floating",
            audited, tin_star_hips, tin_ear_clipped, rcc_flat, total_roof_tris
        );
        println!(
            "Archetype distribution: assam_ekra={}, bazaar_mixed={}, zoo_plaza={}, rcc_apartment={}, unfinished_rcc={}, residential_rcc={}, landmark={}, compound_walls={}",
            arch_counts.assam_type_ekra,
            arch_counts.bazaar_mixed_use,
            arch_counts.zoo_road_plaza,
            arch_counts.rcc_apartment,
            arch_counts.unfinished_rcc,
            arch_counts.residential_rcc,
            arch_counts.landmark,
            arch_counts.compound_walls
        );
        let expected_valid = geo.buildings.iter().filter(|b| b.p.len() >= 3).count();
        assert_eq!(audited, expected_valid);
        assert!(tin_star_hips > 0);
        assert!(tin_ear_clipped > 0);
        assert!(rcc_flat > 0);
    }
}
