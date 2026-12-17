# Geetanagar 3D - Realistic Character System Implementation Plan

- [x] Phase 1: Core architecture audit (`dynamic.rs`, `lib.rs`, `world.wgsl`, `npcs.rs`, `player.rs`, `capture_shots.rs`)
- [x] Phase 1b: Inspect `assets/chars/*.glb` rigs, bone hierarchies, root motion, textures, and hair attachments
- [x] Phase 2: Organize `assets/characters/{bodies,heads,hair,clothing,footwear,accessories,animations,textures}` and write `assets/licenses/CHARACTER_LICENSES.md`
- [x] Phase 3: Implement dedicated GPU-skinned PBR character renderer (`crates/geet-render/src/character.rs`, `crates/geet-render/src/shaders/character.wgsl`) with animated 2-cascade shadows, embedded albedo/normal maps, HDRI IBL, rigid hair/beard attachment, and `+Z`-forward orientation fix
- [x] Phase 4: Fix `look_seed` deterministic FNV-1a initialization for all named NPCs in `crates/geet-sim/src/npcs.rs` and implement procedural diversity (`CharacterAppearance`)
- [x] Phase 5: Implement culturally authentic Guwahati population archetypes (Assamese Mekhela Chador/Saree, Kurta + Gamosa scarf, school uniforms, office commuters, Assam Police khaki/reflective vests, football kids, elders)
- [x] Phase 6: Implement 19-clip skeletal animation state machine with smooth TRS/SLERP crossfading, velocity-synced playback, and per-NPC phase offsets
- [x] Phase 9: Render visible skeletally animated riders (`Driving_Loop`) on player scooter and traffic two-wheelers
- [x] Phase 10: Implement instanced draw-call batching, distance-based animation update throttling (0-22m / 22-60m / 60m+), and frustum/shadow-range culling
- [x] Phase 11: Local build (`cargo check --workspace`, `cargo build --release -p geet-app`), full workspace & character unit tests (`40` passed across 6 crates, including all `4` `character::tests::*`), and visual inspection of `capture_shots` verification PNGs (`shot_7_character_closeup.png`, `shot_5_bazaar_intersection_street.png`)
- [ ] Phase 12: Visual polish & optional upgrade pass:
  - Follow-ups observed in `shot_7_character_closeup.png`: ensure character ground shadow projection renders clearly onto terrain/aprons, refine foot-to-ground contact offset, ensure seated NPC animations align with benches/ground props, and optionally replace body-shaded clothing with pre-clothed 20k-40k tri MakeHuman/MPFB2 regional GLBs via `ExternalPbr` mode.
