use glam::Vec2;
use rustc_hash::FxHashMap;

const CELL_SIZE: f32 = 10.0;

#[inline]
fn cell_coord(v: f32) -> i32 {
    (v / CELL_SIZE).floor() as i32
}

/// Spatial-hash 2D segment collider grid in map-space `(x, y)`.
/// Matches the 10m cell grid from `src/world/colliders.js`, extended with
/// sub-stepped circle-segment push-out for smooth wall sliding without tunneling.
#[derive(Debug, Clone, Default)]
pub struct ColliderGrid {
    // Index the actual road triangles so gaps at crossings stay at street level.
    surfaces: FxHashMap<(i32, i32), Vec<[[f32; 3]; 3]>>,
    segments: Vec<(Vec2, Vec2)>,
    cells: FxHashMap<(i32, i32), Vec<usize>>,
}

impl ColliderGrid {
    pub fn new() -> Self {
        Self {
            surfaces: FxHashMap::default(),
            segments: Vec::new(),
            cells: FxHashMap::default(),
        }
    }

    pub(crate) fn index_road(&mut self, chunk: &crate::SectorChunk, geo: &geet_data::GeoData) {
        for tri in chunk.indices.chunks_exact(3) {
            let vertex = |i: usize| chunk.vertices[tri[i] as usize];
            if vertex(0).normal[1] < 0.7 {
                continue;
            }
            let points = [0, 1, 2].map(|i| {
                let [x, h, z] = vertex(i).pos;
                [x, -z, h]
            });
            // Exclude flyover decks and structures above pedestrian level.
            if points.iter().any(|&[x, y, h]| (h - geo.h_at(x, y)).abs() > 0.32) {
                continue;
            }
            let [a, b, c] = points.map(|[x, y, _]| Vec2::new(x, y));
            let lo = a.min(b).min(c);
            let hi = a.max(b).max(c);
            for ix in cell_coord(lo.x)..=cell_coord(hi.x) {
                for iy in cell_coord(lo.y)..=cell_coord(hi.y) {
                    self.surfaces.entry((ix, iy)).or_default().push(points);
                }
            }
        }
    }

    pub fn walking_height(&self, x: f32, y: f32, terrain: f32) -> f32 {
        let Some(tris) = self.surfaces.get(&(cell_coord(x), cell_coord(y))) else {
            return terrain;
        };
        let mut height = terrain;
        for &[a, b, c] in tris {
            let origin = Vec2::new(a[0], a[1]);
            let ab = Vec2::new(b[0], b[1]) - origin;
            let ac = Vec2::new(c[0], c[1]) - origin;
            let ap = Vec2::new(x, y) - origin;
            let det = ab.perp_dot(ac);
            if det.abs() < 1e-7 {
                continue;
            }
            let u = ap.perp_dot(ac) / det;
            let v = ab.perp_dot(ap) / det;
            if u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 {
                let surface = a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]);
                if surface <= terrain + 0.45 {
                    height = height.max(surface);
                }
            }
        }
        height
    }

    pub fn add_collider(&mut self, a: Vec2, b: Vec2) {
        if (b - a).length_squared() < 1e-8 {
            return;
        }
        let idx = self.segments.len();
        self.segments.push((a, b));

        let x0 = cell_coord(a.x.min(b.x));
        let x1 = cell_coord(a.x.max(b.x));
        let y0 = cell_coord(a.y.min(b.y));
        let y1 = cell_coord(a.y.max(b.y));
        for ix in x0..=x1 {
            for iy in y0..=y1 {
                self.cells.entry((ix, iy)).or_default().push(idx);
            }
        }
    }

    pub fn add_polygon(&mut self, poly: &[[f32; 2]]) {
        let n = poly.len();
        if n < 2 {
            return;
        }
        for i in 0..n {
            let a = Vec2::from_array(poly[i]);
            let b = Vec2::from_array(poly[(i + 1) % n]);
            self.add_collider(a, b);
        }
    }

    pub fn extend_segments<I: IntoIterator<Item = (Vec2, Vec2)>>(&mut self, iter: I) {
        for (a, b) in iter {
            self.add_collider(a, b);
        }
    }

    pub fn blocked_by_seg(&self, pos: Vec2, radius: f32) -> bool {
        let r2 = radius * radius;
        let x0 = cell_coord(pos.x - radius);
        let x1 = cell_coord(pos.x + radius);
        let y0 = cell_coord(pos.y - radius);
        let y1 = cell_coord(pos.y + radius);

        for ix in x0..=x1 {
            for iy in y0..=y1 {
                let Some(list) = self.cells.get(&(ix, iy)) else {
                    continue;
                };
                for &seg_idx in list {
                    let (a, b) = self.segments[seg_idx];
                    let ab = b - a;
                    let l2 = ab.length_squared().max(1e-12);
                    let t = ((pos - a).dot(ab) / l2).clamp(0.0, 1.0);
                    let closest = a + ab * t;
                    if (pos - closest).length_squared() < r2 {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Sub-stepped circle-segment collision resolution.
    /// Moves a circle of `radius` from `from` to `to`, pushing out smoothly along
    /// any intersected wall segments so entities slide cleanly and never tunnel.
    pub fn resolve_move(&self, from: Vec2, to: Vec2, radius: f32) -> Vec2 {
        let delta = to - from;
        let dist = delta.length();
        if dist < 1e-6 {
            return self.push_out(from, radius);
        }

        let max_step = (radius * 0.45).max(0.08);
        let steps = ((dist / max_step).ceil() as usize).clamp(1, 32);
        let step_delta = delta / steps as f32;

        let mut pos = from;
        for _ in 0..steps {
            pos += step_delta;
            pos = self.push_out(pos, radius);
        }
        pos
    }

    fn push_out(&self, mut pos: Vec2, radius: f32) -> Vec2 {
        let r2 = radius * radius;
        let eps = 1e-4;

        for _ in 0..4 {
            let x0 = cell_coord(pos.x - radius);
            let x1 = cell_coord(pos.x + radius);
            let y0 = cell_coord(pos.y - radius);
            let y1 = cell_coord(pos.y + radius);
            let mut moved = false;

            for ix in x0..=x1 {
                for iy in y0..=y1 {
                    let Some(list) = self.cells.get(&(ix, iy)) else {
                        continue;
                    };
                    for &seg_idx in list {
                        let (a, b) = self.segments[seg_idx];
                        let ab = b - a;
                        let l2 = ab.length_squared().max(1e-12);
                        let t = ((pos - a).dot(ab) / l2).clamp(0.0, 1.0);
                        let closest = a + ab * t;
                        let diff = pos - closest;
                        let d2 = diff.length_squared();
                        if d2 < r2 {
                            let d = d2.sqrt();
                            let push_dir = if d > 1e-6 {
                                diff / d
                            } else {
                                // Center lies directly on segment: push along perpendicular
                                let len = l2.sqrt();
                                Vec2::new(ab.y / len, -ab.x / len)
                            };
                            pos += push_dir * (radius - d + eps);
                            moved = true;
                        }
                    }
                }
            }

            if !moved {
                break;
            }
        }
        pos
    }

    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }
}
