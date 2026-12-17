use base64::Engine;
use glam::{Vec2, Vec3};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DataError {
    #[error("I/O error reading {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("JSON parse error in {path}: {source}")]
    Json {
        path: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("Base64 decode error: {0}")]
    Base64(#[from] base64::DecodeError),
    #[error("Image decode error in {path}: {source}")]
    Image {
        path: String,
        #[source]
        source: image::ImageError,
    },
    #[error("Invalid data: {0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, DataError>;

/// Map-space (x east, y north, h up) -> 3D world-space (x east, h up, -y south/north).
#[inline]
pub fn map_to_world(x: f32, y: f32, h: f32) -> Vec3 {
    Vec3::new(x, h, -y)
}

#[inline]
pub fn world_to_map(p: Vec3) -> Vec2 {
    Vec2::new(p.x, -p.z)
}

/// Deterministic Mulberry32 PRNG matching `src/core/geo.js` `rng(seed)`.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u32,
}

impl Rng {
    pub fn new(seed: i32) -> Self {
        Self { state: seed as u32 }
    }

    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        self.state = self.state.wrapping_add(0x6D2B_79F5);
        let mut t = (self.state ^ (self.state >> 15)).wrapping_mul(1 | self.state);
        t = (t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t))) ^ t;
        ((t ^ (t >> 14)) as f64 / 4294967296.0) as f32
    }

    #[inline]
    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.next_f32()
    }

    #[inline]
    pub fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        ((self.next_f32() * bound as f32) as usize).min(bound - 1)
    }
}

#[inline]
pub fn hash2(x: f32, y: f32) -> f32 {
    let s = (x * 127.1 + y * 311.7).sin() * 43758.5453;
    s - s.floor()
}

pub fn point_in_poly(x: f32, y: f32, poly: &[[f32; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        if (a[1] > y) != (b[1] > y)
            && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1] + 1e-9) + a[0]
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Parse a `#rrggbb` hex string into linear-ish RGBA `[f32; 4]` (sRGB normalized 0..1).
pub fn parse_hex_color(hex: &str) -> Option<[f32; 4]> {
    let h = hex.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()? as f32 / 255.0;
    let g = u8::from_str_radix(&h[2..4], 16).ok()? as f32 / 255.0;
    let b = u8::from_str_radix(&h[4..6], 16).ok()? as f32 / 255.0;
    Some([r, g, b, 1.0])
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Building {
    pub p: Vec<[f32; 2]>,
    #[serde(default)]
    pub a: f32,
    #[serde(default)]
    pub c: [f32; 2],
    #[serde(default)]
    pub k: u8,
    #[serde(default)]
    pub d: f32,
    #[serde(default)]
    pub ar: f32,
    #[serde(default)]
    pub o: f32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Label {
    pub t: String,
    pub x: f32,
    pub y: f32,
    pub k: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Road {
    pub p: Vec<[f32; 2]>,
    #[serde(default = "default_road_w")]
    pub w: f32,
    #[serde(default)]
    pub name: Option<String>,
}

fn default_road_w() -> f32 {
    4.0
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawHeightGrid {
    pub x0: f32,
    pub y0: f32,
    pub step: f32,
    pub nx: usize,
    pub ny: usize,
    pub b64: String,
    #[serde(default)]
    pub enc: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HeightGrid {
    pub x0: f32,
    pub y0: f32,
    pub step: f32,
    pub nx: usize,
    pub ny: usize,
    pub values: Vec<f32>,
}

impl HeightGrid {
    pub fn from_raw(raw: &RawHeightGrid) -> Result<Self> {
        let bytes = base64::engine::general_purpose::STANDARD.decode(&raw.b64)?;
        let expected = raw.nx * raw.ny;
        let values = match raw.enc.as_deref() {
            Some(enc) if enc.contains("m + 50") => {
                if bytes.len() < expected * 2 {
                    return Err(DataError::Invalid("outer height grid truncated".into()));
                }
                bytes
                    .chunks_exact(2)
                    .take(expected)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]) as f32 / 10.0 - 50.0)
                    .collect()
            }
            Some(_) => {
                if bytes.len() < expected * 2 {
                    return Err(DataError::Invalid("dem height grid truncated".into()));
                }
                bytes
                    .chunks_exact(2)
                    .take(expected)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]) as f32 / 10.0)
                    .collect()
            }
            None => bytes.iter().take(expected).map(|&b| b as f32 / 4.0).collect(),
        };
        Ok(Self {
            x0: raw.x0,
            y0: raw.y0,
            step: raw.step,
            nx: raw.nx,
            ny: raw.ny,
            values,
        })
    }

    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let fx = ((x - self.x0) / self.step).clamp(0.0, self.nx as f32 - 1.001);
        let fy = ((y - self.y0) / self.step).clamp(0.0, self.ny as f32 - 1.001);
        let i = fx.floor() as usize;
        let j = fy.floor() as usize;
        let u = fx - i as f32;
        let v = fy - j as f32;
        let n = self.nx;
        let a = self.values[j * n + i];
        let b = self.values[j * n + i + 1];
        let c = self.values[(j + 1) * n + i];
        let d = self.values[(j + 1) * n + i + 1];
        (a * (1.0 - u) + b * u) * (1.0 - v) + (c * (1.0 - u) + d * u) * v
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BuildingDna {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub floors: Option<u8>,
    #[serde(default)]
    pub roof_type: Option<String>,
    #[serde(default)]
    pub curtain_wall: Option<bool>,
    #[serde(default)]
    pub balconies: Option<bool>,
    #[serde(default)]
    pub recess_depth: Option<f32>,
    #[serde(default)]
    pub wall_color: Option<String>,
    #[serde(default)]
    pub trim_color: Option<String>,
    #[serde(default)]
    pub signboard_color: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BuildingOverride {
    #[serde(default)]
    pub floors: Option<u8>,
    #[serde(default)]
    pub wall: Option<String>,
    #[serde(default)]
    pub trim: Option<String>,
    #[serde(default)]
    pub parapet: Option<String>,
    #[serde(default)]
    pub roof: Option<String>,
    #[serde(rename = "roofCol", default)]
    pub roof_col: Option<String>,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub shops: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StorefrontProfile {
    pub board: String,
    pub ink: String,
    pub label: String,
    pub awning: String,
    pub shutter: String,
    #[serde(rename = "smallBoards", default)]
    pub small_boards: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RoadMedian {
    pub start_x: f32,
    pub end_x: f32,
    pub wide_from_x: f32,
    pub wide_to_x: f32,
    pub wide_half_m: f32,
    pub narrow_half_m: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RoadCrossing {
    pub x: f32,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpeedBreaker {
    pub x: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BusStop {
    pub x: f32,
    pub y: f32,
    pub side: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ParkedVehicleSpec {
    pub kind: String,
    pub x: f32,
    pub side: String,
    pub offset: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StallRowSpec {
    pub kind: String,
    #[serde(default)]
    pub x0: f32,
    #[serde(default)]
    pub y0: f32,
    #[serde(default)]
    pub x: Option<f32>,
    #[serde(default)]
    pub y: Option<f32>,
    #[serde(default)]
    pub dy: f32,
    #[serde(default = "default_one")]
    pub n: usize,
    #[serde(default)]
    pub facing: Option<String>,
}

fn default_one() -> usize {
    1
}

#[derive(Debug, Clone, Deserialize)]
pub struct StreetLightSpec {
    pub x: f32,
    pub side: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RoadFeatures {
    pub median: RoadMedian,
    #[serde(default)]
    pub crossings: Vec<RoadCrossing>,
    #[serde(default)]
    pub speed_breakers: Vec<SpeedBreaker>,
    #[serde(default)]
    pub bus_stops: Vec<BusStop>,
    #[serde(default)]
    pub parked: Vec<ParkedVehicleSpec>,
    #[serde(default)]
    pub stalls: Vec<StallRowSpec>,
    #[serde(default)]
    pub street_lights: Vec<StreetLightSpec>,
}

#[derive(Debug, Clone, Copy)]
pub struct MandirSpec {
    pub gx: f32,
    pub stair_foot: f32,
    pub stair_top: f32,
    pub plat: f32,
    pub x0: f32,
    pub x1: f32,
    pub back: f32,
}

pub const MANDIR: MandirSpec = MandirSpec {
    gx: 49.5,
    stair_foot: -41.3,
    stair_top: -34.4,
    plat: 3.6,
    x0: 34.0,
    x1: 66.0,
    back: 14.0,
};

/// Terrain class constants from `cls.png` red channel.
pub mod class_id {
    pub const YARD: u8 = 0;
    pub const ROAD: u8 = 1;
    pub const BUILDING: u8 = 2;
    pub const SHOP: u8 = 3;
    pub const PARK: u8 = 4;
    pub const FIELD: u8 = 5;
    pub const OUTSIDE: u8 = 9;
}

#[derive(Debug, Clone)]
pub struct GeoData {
    pub bounds: [f32; 4],
    pub res: f32,
    pub w: usize,
    pub h: usize,
    pub field: [f32; 4],
    pub field_poly: Vec<[f32; 2]>,
    pub park_poly: Vec<[f32; 2]>,
    pub fss: [f32; 2],
    pub viewpoint: [f32; 2],
    pub main_road: Vec<[f32; 3]>,
    pub roads: Vec<Road>,
    pub buildings: Vec<Building>,
    pub labels: Vec<Label>,
    pub hgrid: HeightGrid,
    pub outer_hgrid: Option<HeightGrid>,
    pub cls: Vec<u8>,
    pub building_overrides: FxHashMap<usize, BuildingOverride>,
    pub building_dna: FxHashMap<usize, BuildingDna>,
    pub storefront_profiles: FxHashMap<usize, StorefrontProfile>,
    pub road_features: RoadFeatures,
}

#[derive(Deserialize)]
struct RawGeoJson {
    bounds: [f32; 4],
    res: f32,
    w: usize,
    h: usize,
    hgrid: RawHeightGrid,
    field: [f32; 4],
    buildings: Vec<Building>,
    labels: Vec<Label>,
    fss: [f32; 2],
    main: Vec<[f32; 3]>,
    #[serde(rename = "fieldPoly")]
    field_poly: Vec<[f32; 2]>,
    #[serde(rename = "parkPoly")]
    park_poly: Vec<[f32; 2]>,
    viewpoint: [f32; 2],
}

#[derive(Deserialize)]
struct RawRoadsJson {
    roads: Vec<Road>,
}

#[derive(Deserialize)]
struct RawLandmarkItem {
    t: String,
    x: f32,
    y: f32,
    k: String,
}

#[derive(Deserialize)]
struct RawCorrection {
    x: f32,
    y: f32,
}

#[derive(Deserialize)]
struct RawLandmarksJson {
    items: Vec<RawLandmarkItem>,
    #[serde(rename = "_corrections", default)]
    corrections: HashMap<String, RawCorrection>,
}

#[derive(Deserialize)]
struct RawFixEntry {
    p: Vec<[f32; 2]>,
    #[serde(default)]
    a: f32,
    #[serde(default)]
    c: [f32; 2],
    #[serde(default)]
    k: u8,
    #[serde(default)]
    d: f32,
}

#[derive(Deserialize)]
struct RawFootprintFixesJson {
    #[serde(default)]
    replace: HashMap<String, RawFixEntry>,
    #[serde(default)]
    append: Vec<RawFixEntry>,
    #[serde(default)]
    skip: HashMap<String, serde_json::Value>,
}

#[derive(Deserialize)]
struct RawTerrainJson {
    hgrid: RawHeightGrid,
    #[serde(default)]
    outer: Option<RawHeightGrid>,
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let text = fs::read_to_string(path).map_err(|source| DataError::Io {
        path: path.display().to_string(),
        source,
    })?;
    serde_json::from_str(&text).map_err(|source| DataError::Json {
        path: path.display().to_string(),
        source,
    })
}

impl GeoData {
    pub fn load_from_dir(dir: &Path) -> Result<Self> {
        let mut geo: RawGeoJson = read_json(&dir.join("geo.json"))?;
        let roads_json: RawRoadsJson = read_json(&dir.join("roads.json"))?;
        let lm_json: RawLandmarksJson = read_json(&dir.join("landmarks.json"))?;
        let fixes: RawFootprintFixesJson = read_json(&dir.join("footprint_fixes.json"))?;
        let terrain: Option<RawTerrainJson> = read_json(&dir.join("terrain.json")).ok();
        let road_features: RoadFeatures = read_json(&dir.join("road_features.json"))?;

        // Apply landmark additions & corrections
        for it in lm_json.items {
            if !geo.labels.iter().any(|l| l.t == it.t) {
                geo.labels.push(Label {
                    t: it.t,
                    x: it.x,
                    y: it.y,
                    k: it.k,
                });
            }
        }
        for (title, corr) in lm_json.corrections {
            if let Some(l) = geo.labels.iter_mut().find(|l| l.t == title) {
                l.x = corr.x;
                l.y = corr.y;
            }
        }
        geo.labels.push(Label {
            t: "Mandir gate".to_string(),
            x: 49.5,
            y: -33.5,
            k: "lm".to_string(),
        });

        // Apply footprint fixes (indices never shift; skipped become empty polygons)
        for (idx_str, f) in fixes.replace {
            if let Ok(idx) = idx_str.parse::<usize>() {
                if let Some(b) = geo.buildings.get_mut(idx) {
                    b.p = f.p;
                    b.a = f.a;
                    b.c = f.c;
                    b.k = f.k;
                    b.d = f.d;
                }
            }
        }
        for f in fixes.append {
            geo.buildings.push(Building {
                p: f.p,
                a: f.a,
                c: f.c,
                k: f.k,
                d: f.d,
                ar: 1.0,
                o: 0.0,
            });
        }
        for idx_str in fixes.skip.keys() {
            if let Ok(idx) = idx_str.parse::<usize>() {
                if let Some(b) = geo.buildings.get_mut(idx) {
                    b.p.clear();
                }
            }
        }

        // Parse building overrides (ignoring `_readme`, `_survey`, etc.)
        let overrides_val: serde_json::Map<String, serde_json::Value> =
            read_json(&dir.join("buildings_overrides.json"))?;
        let mut building_overrides = FxHashMap::default();
        for (k, v) in overrides_val {
            if let Ok(idx) = k.parse::<usize>() {
                if let Ok(ov) = serde_json::from_value::<BuildingOverride>(v) {
                    building_overrides.insert(idx, ov);
                }
            }
        }

        // Parse optional street-captured BuildingDNA specs
        let mut building_dna = FxHashMap::default();
        if let Ok(dna_val) = read_json::<serde_json::Map<String, serde_json::Value>>(&dir.join("building_dna.json")) {
            for (k, v) in dna_val {
                if let Ok(idx) = k.parse::<usize>() {
                    if let Ok(entry) = serde_json::from_value::<BuildingDna>(v) {
                        building_dna.insert(idx, entry);
                    }
                }
            }
        }

        // Parse storefront profiles
        let sf_val: serde_json::Map<String, serde_json::Value> =
            read_json(&dir.join("storefront_profiles.json"))?;
        let mut storefront_profiles = FxHashMap::default();
        for (k, v) in sf_val {
            if let Ok(idx) = k.parse::<usize>() {
                if let Ok(sf) = serde_json::from_value::<StorefrontProfile>(v) {
                    storefront_profiles.insert(idx, sf);
                }
            }
        }

        // Decode height grids
        let (hgrid, outer_hgrid) = if let Some(t) = terrain {
            (
                HeightGrid::from_raw(&t.hgrid)?,
                t.outer.as_ref().map(HeightGrid::from_raw).transpose()?,
            )
        } else {
            (HeightGrid::from_raw(&geo.hgrid)?, None)
        };

        // Decode class raster PNG (red channel)
        let cls_path = dir.join("cls.png");
        let img = image::open(&cls_path).map_err(|source| DataError::Image {
            path: cls_path.display().to_string(),
            source,
        })?;
        let rgb = img.to_rgb8();
        let expected_px = geo.w * geo.h;
        let mut cls = Vec::with_capacity(expected_px);
        for px in rgb.pixels().take(expected_px) {
            cls.push(px[0]);
        }

        Ok(Self {
            bounds: geo.bounds,
            res: geo.res,
            w: geo.w,
            h: geo.h,
            field: geo.field,
            field_poly: geo.field_poly,
            park_poly: geo.park_poly,
            fss: geo.fss,
            viewpoint: geo.viewpoint,
            main_road: geo.main,
            roads: roads_json.roads,
            buildings: geo.buildings,
            labels: geo.labels,
            hgrid,
            outer_hgrid,
            cls,
            building_overrides,
            building_dna,
            storefront_profiles,
            road_features,
        })
    }

    #[inline]
    pub fn mandir_bump(x: f32, y: f32) -> f32 {
        let m = MANDIR;
        if y < m.stair_foot || y > m.back + 8.0 || x < m.x0 - 7.0 || x > m.x1 + 7.0 {
            return 0.0;
        }
        if (x - m.gx).abs() <= 4.1 && y < m.stair_top {
            return m.plat * (y - m.stair_foot) / (m.stair_top - m.stair_foot);
        }
        if y < m.stair_top - 0.6 {
            return 0.0;
        }
        let dx = (m.x0 - x).max(0.0).max(x - m.x1);
        let dn = (y - m.back).max(0.0);
        let ramp = if y < m.stair_top {
            (y - (m.stair_top - 0.6)) / 0.6
        } else {
            1.0
        };
        m.plat * (1.0 - dx.max(dn) / 7.0).max(0.0) * ramp
    }

    #[inline]
    pub fn h_at_base(&self, x: f32, y: f32) -> f32 {
        self.hgrid.sample(x, y)
    }

    #[inline]
    pub fn h_at(&self, x: f32, y: f32) -> f32 {
        self.h_at_base(x, y).max(Self::mandir_bump(x, y))
    }

    #[inline]
    pub fn outer_h_at(&self, x: f32, y: f32) -> f32 {
        if let Some(ref og) = self.outer_hgrid {
            og.sample(x, y)
        } else {
            self.h_at_base(x, y)
        }
    }

    #[inline]
    pub fn cls_at(&self, x: f32, y: f32) -> u8 {
        let i = ((x - self.bounds[0]) / self.res).floor() as isize;
        let j = ((self.bounds[3] - y) / self.res).floor() as isize;
        if i < 0 || j < 0 || i >= self.w as isize || j >= self.h as isize {
            return class_id::OUTSIDE;
        }
        self.cls[j as usize * self.w + i as usize]
    }

    /// Interpolate Mother Teresa Rd centerline (y, half_width) for a given x.
    pub fn main_road_at(&self, x: f32) -> (f32, f32) {
        let pts = &self.main_road;
        if pts.is_empty() {
            return (-65.0, 7.0);
        }
        if x <= pts[0][0] {
            return (pts[0][1], pts[0][2] * 0.5);
        }
        let last = pts.len() - 1;
        if x >= pts[last][0] {
            return (pts[last][1], pts[last][2] * 0.5);
        }
        let idx = pts.partition_point(|p| p[0] < x).saturating_sub(1);
        let a = pts[idx];
        let b = pts[(idx + 1).min(last)];
        let span = (b[0] - a[0]).max(1e-5);
        let t = ((x - a[0]) / span).clamp(0.0, 1.0);
        let y = a[1] + (b[1] - a[1]) * t;
        let w = a[2] + (b[2] - a[2]) * t;
        (y, w * 0.5)
    }

    pub fn field_center(&self) -> Vec2 {
        Vec2::new(
            (self.field[0] + self.field[2]) * 0.5,
            (self.field[1] + self.field[3]) * 0.5,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn loads_full_geetanagar_dataset() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let geo = GeoData::load_from_dir(&data_dir).expect("load data dir");
        assert!(geo.buildings.len() >= 4200, "expanded real 2026 satellite buildings count");
        assert!(!geo.building_dna.is_empty(), "seeded building_dna loaded");
        assert_eq!(geo.buildings[803].p.len(), 0, "skipped building 803");
        assert!(geo.roads.len() >= 600, "expanded roads count");
        assert!(geo.labels.iter().any(|l| l.t.contains("Zoo Road Tiniali")));
        assert!(geo.labels.iter().any(|l| l.t.contains("Assam State Zoo")));
        assert!(geo.labels.iter().any(|l| l.t.contains("Narikalbari")));
        assert!(geo.building_overrides.contains_key(&905));
        assert!(geo.storefront_profiles.contains_key(&905));
        assert_eq!(geo.cls.len(), geo.w * geo.h);
        // Field should be class 5 (FIELD)
        let fc = geo.field_center();
        assert_eq!(geo.cls_at(fc.x, fc.y), class_id::FIELD);
        // Mandir platform bump should elevate above base
        assert!(geo.h_at(49.5, -20.0) >= 3.5);
        // Viewpoint hill should be elevated
        assert!(geo.h_at(geo.viewpoint[0], geo.viewpoint[1]) > 25.0);
    }
}
