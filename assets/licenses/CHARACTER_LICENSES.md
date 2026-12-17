# Geetanagar 3D - Character Asset License & Provenance Manifest

All 3D character meshes, skeletons, hairstyles, textures, and skeletal animation clips bundled under `assets/characters/` are verified open-licensed assets permitted for commercial and non-commercial game redistribution.

## Bundled Character Assets

| Asset Path | Source Pack | Author | License | Geometry / Clips | Notes |
| --- | --- | --- | --- | --- | --- |
| `assets/characters/bodies/male.glb` | Universal Base Characters | Quaternius (`https://quaternius.com/packs/universalbasecharacters.html`) | CC0 1.0 Universal (Public Domain) | 8,483 verts / 14,318 tris, 65-bone armature, 3 PBR materials (Body 1024x1024 albedo + normal, Eyes 256x256, Eyebrows) | Real anatomical proportions, faces `+Z` in glTF space. |
| `assets/characters/bodies/female.glb` | Universal Base Characters | Quaternius (`https://quaternius.com/packs/universalbasecharacters.html`) | CC0 1.0 Universal (Public Domain) | 8,844 verts / 15,060 tris, 65-bone armature, 3 PBR materials (Body 1024x1024 albedo + normal, Eyes 256x256, Eyebrows) | Real anatomical proportions, faces `+Z` in glTF space. |
| `assets/characters/hair/hair.glb` | Universal Base Characters | Quaternius (`https://quaternius.com/packs/universalbasecharacters.html`) | CC0 1.0 Universal (Public Domain) | 6 head-local meshes (10,185 tris total): `Hair_SimpleParted`, `Hair_Long`, `Hair_Buns`, `Hair_Buzzed`, `Hair_BuzzedFemale`, `Hair_Beard` | Rigidly attached to `Head` joint (index 6) with embedded 512x512 hair textures. |
| `assets/characters/animations/anims.glb` | Universal Animation Library | Quaternius (`https://quaternius.com/packs/universalanimationlibrary.html`) | CC0 1.0 Universal (Public Domain) | 19 skeletal clips on matching 65-bone armature (`Idle_Loop`, `Walk_Loop`, `Walk_Formal_Loop`, `Jog_Fwd_Loop`, `Sprint_Loop`, `Sitting_Idle_Loop`, `Sitting_Talking_Loop`, `Idle_Talking_Loop`, `Crouch_Idle_Loop`, `Crouch_Fwd_Loop`, `Jump_Start`, `Jump_Loop`, `Jump_Land`, `Sitting_Enter`, `Sitting_Exit`, `Driving_Loop`, `Interact`, `Hit_Chest`, `Hit_Head`) | In-place animations (zero horizontal root drift). |
| `assets/characters/textures/male_body_albedo.jpg`, `female_body_albedo.jpg` | Extracted from `male.glb` / `female.glb` | Quaternius | CC0 1.0 Universal (Public Domain) | 1024x1024 sRGB skin albedo | Reference extraction for shader and texture inspection. |

## Drop-In Realistic Character Pipeline (20k-40k Tris)

The `CharacterRenderer` glTF 2.0 loader in `crates/geet-render/src/character.rs` supports dropping in higher-detail 20k-40k triangle clothed human GLBs exported from **MakeHuman / MPFB2** (tool: GPL-3.0, bundled assets and generated meshes: CC0 1.0 Universal, `https://github.com/makehumancommunity/mpfb2`) rigged to the standard humanoid skeleton. Any pre-clothed GLB placed under `assets/characters/bodies/` with its own PBR garment materials can be loaded directly with `ExternalPbr` shading mode (using embedded albedo, normal, metallic, roughness, and alpha-cutout maps verbatim).
