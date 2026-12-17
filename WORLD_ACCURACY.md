# World reconstruction and detail pass

Updated for the native Rust (`geet-data` / `geet-world`) corridor build.

## Reference and limits

The model uses the traced footprint/terrain/road data, OpenStreetMap POI metadata (`data/shops.json`), architectural DNA profiles (`data/building_dna.json`), and recorded street surveys. During the original Hatigarh Chariali detail pass, street-level references were inspected directly at the tower building, neighbouring shopfronts, corrugated awnings, projecting boards, utility wires, traffic island, and roadside parking:

- [Hatigarh junction, southwest view](https://www.google.com/maps/@?api=1&map_action=pano&pano=9Yn0U7qxM9dqWNLUej2-3g&heading=215&pitch=0)
- [Hatigarh shopfront detail](https://www.google.com/maps/@?api=1&map_action=pano&pano=9Yn0U7qxM9dqWNLUej2-3g&heading=225&pitch=0&fov=40)
- Position and profile records: `data/road_features.json`, `data/buildings_overrides.json`, `data/landmarks.json`, `data/storefront_profiles.json`, and `data/building_dna.json`.

This is a detailed neighbourhood reconstruction, not a surveyed digital twin. No third-party street photos are copied into game textures. Unreadable business names are not invented or marked verified; generic shop labels and procedural stock remain part of the game.

## Implemented

- **Regularized building footprints (`data/geo.json` + `data/footprint_fixes.json`)**: `4,356` active buildings across 7 Guwahati architectural archetypes (Residential RCC, Assam-Type Ekra, RCC Apartments, Bazaar Mixed-Use, Unfinished RCC, Zoo Road Plazas, and Landmarks) with verified roof containment, upward roof normals, and grounded foundations.
- **Surveyed overrides & building DNA**: Explicit color/material overrides (`data/buildings_overrides.json`), storefront signboard/awning profiles (`data/storefront_profiles.json`), and `415` schema-verified building DNA profiles (`data/building_dna.json`) aligned to building IDs.
- **Streetscape & corridor details**: Raised interlocking paver-block footpaths (`16,011` segments), precast *nalla* drain slab covers (`12,020`), GMC blue-and-white guardrails (`5,822` bays), yellow-and-black intersection corner bollards (`709`), roadside *sah* and *tamul-pan* stalls (`179`), GMC dustbins (`346`), lane markings (`14,792`), `438` deduplicated junctions, retaining walls, and the Zoo Road and Mother Teresa Road flyovers.
- **Wider Geetanagar references**: Railway Colony Road (`pano=g05NzMkFPBU4xEBxv5OuGg`) and Shraddhanjali Kanan / Park forecourt (`pano=3_qRnWZanWudTCw74Lodrw`) inform concrete-roofed shelters, boundary walls, drain edges, and residential compound gates.

## What remains estimated

Exact shop identities, opening states, sign typography, bay dimensions, most interiors, individual pavement joint positions, drain-cover positions, and surface wear patterns remain procedural estimates. Peripheral hillside alignments outside the traced road corridor are procedural scenery rather than individually surveyed Guwahati structures.

See [CREDITS.md](CREDITS.md) for asset and geospatial data provenance.
