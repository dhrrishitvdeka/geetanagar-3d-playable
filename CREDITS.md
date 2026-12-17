# Credits

Source code in this repository is licensed under the [MIT License](LICENSE). Bundled textures, 3D models, character rigs, animations, and geospatial data keep their respective open licenses and attributions below.

## Rust Crates & Runtime Libraries

Key workspace dependencies from `Cargo.toml`:
- `wgpu` (`24.0`), `winit` (`0.30`), `egui` / `egui-wgpu` / `egui-winit` (`0.31`) — MIT / Apache-2.0
- `glam` (`0.29`), `bytemuck` (`1.19`), `rayon` (`1.10`), `serde` / `serde_json` (`1.0`), `gltf` (`1.4`), `image` (`0.25`), `cpal` (`0.15`), `anyhow` (`1.0`), `thiserror` (`2.0`) — MIT / Apache-2.0

## Bundled 3D Assets & Textures (100% CC0 1.0 Public Domain)

- **PBR Surface Textures & Sky HDRI (`assets/pbr/`)**: Sourced from [Poly Haven](https://polyhaven.com/) under **CC0 1.0 Universal** (`plastered_wall_02`, `red_brick_03`, `asphalt_02`, `cobblestone_pavement`, `corrugated_iron_02`, `concrete_wall_008`, `red_mud_stones`, `aerial_grass_rock`, `corrugated_iron`, `dark_wood`, and `kloofendal_48d_partly_cloudy_puresky`). See [assets/LICENSES.md](assets/LICENSES.md).
- **Vehicles, Animals & Street Props (`assets/models/`)**: Created by [Quaternius](https://quaternius.com/) under **CC0 1.0 Universal** (`cow.glb`, `dog.glb`, `goat.glb`, `car.glb`, `bus.glb`, `bike.glb`, `streetlight.glb`). See [assets/LICENSES.md](assets/LICENSES.md).
- **Rigged Characters, Hairstyles & Skeletal Animations (`assets/characters/`, `assets/chars/`)**: Created by [Quaternius](https://quaternius.com/) (Universal Base Characters & Universal Animation Library) under **CC0 1.0 Universal**. See [assets/licenses/CHARACTER_LICENSES.md](assets/licenses/CHARACTER_LICENSES.md).

## Geospatial & Reconstruction Data (`data/`)

| Data | Source & Attribution |
| :--- | :--- |
| Building footprints, roads, class raster, field/park outlines, labels (`data/geo.json`, `data/roads.json`, `data/cls.png`, `data/footprint_fixes.json`) | Traced and regularized for this neighbourhood reconstruction; road and POI metadata enriched from OpenStreetMap. |
| Road names and Guwahati POI shops (`data/roads.json`, `data/shops.json`) | © OpenStreetMap contributors, **ODbL 1.0** (`openstreetmap.org/copyright`). |
| Terrain heights (`data/terrain.json`) | Copernicus GLO-30 DEM: © DLR e.V. 2010–2014 and © Airbus Defence and Space GmbH 2014–2018, provided under COPERNICUS by the European Union and ESA; all rights reserved. Free to use with attribution. |
| Street-level storefront & building DNA profiles (`data/road_features.json`, `data/buildings_overrides.json`, `data/storefront_profiles.json`, `data/building_dna.json`) | Local survey metadata and architectural DNA profiles (see [WORLD_ACCURACY.md](WORLD_ACCURACY.md) and [tools/geet_reconstruct/README.md](tools/geet_reconstruct/README.md)). |
