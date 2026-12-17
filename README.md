# Geetanagar 3D (Native Rust + wgpu)

A native Windows 11 3D open-world game reconstructing the Geetanagar, Narikalbari, Ambikagiri Nagar, Hatigarh, and Zoo Road (RG Baruah Road) corridor in Guwahati, Assam. Built as a 6-crate Rust workspace using `wgpu` (DX12/Vulkan), `winit`, `egui`, `rayon`, and `cpal`.

## World Coverage and Data

- **Corridor**: Unified `2.05 km x 1.70 km` (`3.49 sq km`) terrain spanning Geetanagar, Narikalbari hills, Zoo Road and Mother Teresa Road Flyovers, Bharalu River, Shraddhanjali Kanan, Zoo Road (RG Baruah Road), and the Assam State Zoo edge.
- **Terrain and Urban Ground**: `431 x 361` 5 m Copernicus GLO-30 DEM (`data/terrain.json`) with a 4 m urban proximity field separating weathered concrete/paver commercial aprons and residential yards from protected greens (Geetanagar Field, Shraddhanjali Kanan, Assam State Zoo) and red-ochre laterite hill cuts.
- **Buildings (7 Guwahati Archetypes)**: `4,316` base footprints (`data/geo.json`) merged with `data/footprint_fixes.json` into `4,356` active buildings (regularized for crisp architectural corners, 0 self-intersections, 0 micro-edges, 0 acute spikes, and guaranteed interior roof apexes), classified into 7 regional archetypes: `1,630` Residential RCC, `1,032` Assam-Type Ekra (plinth, dark teak framing, veranda, corrugated GI tin roof), `785` RCC Apartments (3D cantilevered balconies, rooftop mumty rooms, brick-stand Sintex tanks), `607` Bazaar Mixed-Use (multi-bay ribbed rolling shutters, protruding signboard fascias, sloped awnings), `152` Unfinished RCC (exposed running-bond red brick + concrete frame/column stubs), `130` Zoo Road Plazas (curtain-wall glass + ACP spandrels + rooftop HVAC penthouses), and `20` Landmarks, plus `592` detached residential compound walls with open gate pillars.
- **Live OSM Shops and Architectural DNA**: `data/shops.json` (`425` real Guwahati POIs: `411` live OpenStreetMap nodes/ways + `14` landmarks) and `data/building_dna.json` (`415` schema-verified building DNA profiles alongside `data/buildings_overrides.json` and `data/storefront_profiles.json`).
- **Indian/Guwahati Roads, Footpaths, and Street Furniture**: `666` road segments (`data/roads.json`), `16,011` raised interlocking paver-block footpath segments (Guwahati yellow-ochre and charcoal checkered pavers on major corridors, terracotta-and-grey on secondary roads, terracotta curb border, alternating painted kerb stones), `12,020` precast *nalla* drain slab covers with recessed drainage slots, `5,822` GMC blue-and-white tubular steel pedestrian guardrail bays (`7,313` posts), `709` yellow-and-black intersection corner bollards, `179` tarpaulin/umbrella-shaded roadside *sah* (tea) and *tamul-pan* stalls with plastic stools, `346` blue/green GMC dustbins, `14,792` lane markings (white dashed lanes, white edge lines, double-yellow centerlines), `438` deduplicated junctions (`172` major intersections with paved aprons, stop bars, and zebra crossings), battered hillside retaining walls, Zoo Road and Mother Teresa Road flyovers, and detailed landmarks.
- **GPU-Skinned PBR Characters and 19-Clip Skeletal Animation**:
  - Dedicated glTF 2.0 GPU-skinned renderer (`crates/geet-render/src/character.rs`, `crates/geet-render/src/shaders/character.wgsl`) with 65-bone armatures (`assets/characters/bodies/{male,female}.glb`), embedded sRGB albedo and linear normal maps for body, eyes, and eyebrows, plus 6 rigid head-attached hair/beard styles (`assets/characters/hair/hair.glb`).
  - 19-clip skeletal animation state machine (`assets/characters/animations/anims.glb`) with smooth TRS/SLERP crossfading, velocity-synced gait, per-NPC phase offsets, distance-tiered animation LOD (`0-22 m`, `22-60 m`, `60 m+`), instanced draw batching, animated 2-cascade shadow rendering, and skeletally animated scooter/two-wheeler riders.
  - Deterministic FNV-1a `look_seed` appearance diversity across regional Guwahati archetypes (Assamese *mekhela chador* / saree, kurta + *gamosa* scarf, school uniforms, office commuters, Assam Police khaki/reflective vests, football kids, and elders).
- **Living Guwahati Ecosystem and Autonomous AI**:
  - **Bird Ecosystem**: `48` birds on Medium (`24` Low / `80` High) across 4 species (Pigeons, Mynas, House Crows, and thermal-soaring Black Kites) with per-flock Boids steering, ground foraging, proximity scatter-to-flight, banked turns, and animated wing motion.
  - **Street Animals and Wildlife**: `42` animals on Medium (`22` Low / `63` High) including street dogs (with Pori), grazing Indian cows, hillside goat herds, and Assam Rhesus Macaques around Assam State Zoo, Geetanagar Mandir, and hill trees.
  - **Autonomous Footpath and Bazaar NPCs**: `18` named quest/shop NPCs, `15` residents, `22` street/bazaar *adda* chat pairs, and `80` ambient pedestrians on Medium (`42` Low / `136` High) with footpath-preferring steering, oncoming vehicle and personal-space avoidance, bazaar browsing and tea-stall *adda* pauses, and time-of-day activity weighting.
- **Tropical Vegetation**: `28,500` instances on Medium (`14,546` Low / `51,931` High) covering dense Assam State Zoo and hillside canopy, flowering Krishnachura/Gulmohar and Sonaru trees, residential areca/betel-nut palms (*tamul gach*), Bharalu River riparian groves, and avenue shade trees.

## Workspace Crates

- `crates/geet-data`: Loads `geo.json`, `footprint_fixes.json`, `terrain.json`, `roads.json`, `landmarks.json`, `shops.json`, `buildings_overrides.json`, `building_dna.json`, `storefront_profiles.json`, `road_features.json`, and `cls.png`.
- `crates/geet-world`: Parallel (`rayon`) `100 m x 100 m` sector-chunked mesh builder for terrain, 7-archetype buildings, compound walls, interlocking-paver footpaths, precast drains, GMC guardrails, roadside stalls, intersections, retaining walls, flyovers, waterways, landmarks, vegetation, and `ColliderGrid` spatial hashing.
- `crates/geet-sim`: Player movement and collision (walk + 3D fly mode + coyote-time jump), A* navigation graph, autonomous footpath/bazaar NPC AI with deterministic `look_seed` traits, 9-class Guwahati traffic with two-wheeler riders, Boids bird ecosystem (`birds.rs`), street animals and macaques (`animals.rs`), football, collectibles, and 11 quests.
- `crates/geet-audio`: Lock-free 48 kHz procedural DSP audio engine (time-of-day Guwahati ambience and 18 spatialized SFX voices).
- `crates/geet-render`: `wgpu` DX12/Vulkan renderer with Cook-Torrance GGX PBR, procedural surface shaders (interlocking beveled paver blocks, weathered Assam plaster + monsoon damp streaks, running-bond red brick + mortar, corrugated rolling shutters, eave-aligned rusted GI tin, multi-pane 3D parallax windows, dappled leaf-cluster foliage normals, aggregate asphalt), GPU-skinned PBR character rendering (`character.rs`, `shaders/character.wgsl`), dynamic instancing (`dynamic.rs` for vehicles, animals, macaques, animated birds, and fallback props), 2-cascade normal-offset shadow maps with 6-plane light-frustum culling, `96 m x 96 m` spatial cell instance culling, linear `Rgba16Float` HDR, dual-pass Gaussian bloom, and ACES Filmic tone mapping.
- `crates/geet-app`: `winit` + `egui` desktop entrypoint with title screen, HUD, minimap, quest journal, inventory, dialogue, graphics quality selector, and pause menu.

## Controls

| Input | Action |
| :--- | :--- |
| `W A S D` / Arrow keys | Move |
| `Mouse` | Look around |
| `Shift` | Sprint (or fast fly in Fly mode) |
| `Space` | Jump (or ascend in Fly mode) |
| `C` / `Ctrl` | Crouch (or descend in Fly mode) |
| `F2` | Toggle Fly / Walk mode |
| `V` | Toggle First-person / Third-person camera |
| `E` / `F` | Interact / talk / pick up / mount or dismount vehicle |
| `M` | Map |
| `J` | Quest journal |
| `I` | Inventory |
| `H` | Help |
| `P` | Photo capture |
| `F3` | Toggle performance HUD |
| `Esc` | Pause / settings / graphics quality |

## Running and Building

### Prebuilt Windows 11 Binary
Extract the release archive so `geetanagar-3d.exe`, `data/`, `assets/`, and `run.bat` sit in the same folder, then double-click `run.bat` or `geetanagar-3d.exe`.

### Build From Source
Requires Rust stable (`1.80+`) and the MSVC Build Tools (`link.exe`) on Windows:

```bash
cargo run --release -p geet-app
```

### Render Verification Screenshots
Generates 7 headless verification PNGs (including street views and a character close-up) into `target/capture_shots/` (override with `GEET_SHOT_DIR`):

```bash
cargo run --release -p geet-render --example capture_shots
```

### Run Full Test Suite
```bash
cargo test --workspace
```

The test suite (`40` unit tests across the workspace: `13` in `geet-world`, `10` in `geet-sim`, `11` in `geet-render`, `5` in `geet-audio`, `1` in `geet-data`) verifies dataset loading, WGSL shader validation via `naga`, glTF 2.0 skeleton/animation loading, SLERP shortest-path and `+Z` orientation math, deterministic character appearance diversity, navigation/traffic/quest simulation, bird flocking and wildlife AI, footpath/bazaar NPC crowd AI, procedural audio DSP, urban ground and intersection invariants, vegetation finiteness, and full-world geometric integrity (0 NaN/Inf vertices, 0 degenerate triangles, 0 overhanging roof triangles, 100% upward roof normals, and 0 floating buildings across all 4,356 buildings).

## Documentation, Reconstruction Tools, and Licensing

- [LICENSE](LICENSE): MIT License for the Rust source code.
- [CREDITS.md](CREDITS.md): Third-party libraries, CC0 asset manifests, and OpenStreetMap / Copernicus DEM attributions.
- [WORLD_ACCURACY.md](WORLD_ACCURACY.md): Survey references, reconstruction scope, and accuracy limits for `data/`.
- [assets/LICENSES.md](assets/LICENSES.md) & [assets/licenses/CHARACTER_LICENSES.md](assets/licenses/CHARACTER_LICENSES.md): Full Poly Haven and Quaternius CC0 1.0 asset provenance.
- [tools/geet_reconstruct/README.md](tools/geet_reconstruct/README.md): Street-level video/GPX reconstruction toolkit for `data/building_dna.json`.
