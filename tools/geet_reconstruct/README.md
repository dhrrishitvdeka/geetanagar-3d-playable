# Geetanagar-Narikalbari-Zoo Road Street-Capture Reconstruction Toolkit

This toolkit converts first-party 4K/360 street-level video into `data/building_dna.json` specs aligned directly to the real satellite building footprints inside `geetanagar-rs/data/geo.json`.

## Recommended 200 m Pilot (Mother Teresa Rd: Geetanagar Field to Geeta Mandir Gate)

1. **Capture (10 minutes, Sunday 6:00 AM to 7:30 AM)**:
   - Mount a 360 camera (Insta360 X4) or wide-angle 4K 60fps phone on a scooter or walk along Mother Teresa Road from Geetanagar Field (`-25, -40`) to Geeta Mandir Gate (`50, -35`).
   - Record a GPX track simultaneously (e.g., GeoTracker or OSMTracker).
2. **Extract Keyframes**:
   ```bash
   python3 1_extract_frames.py --video pilot_ride.mp4 --gpx pilot_track.gpx --out capture_work/ --fps 2
   ```
3. **Run GLOMAP / COLMAP Pose Refinement (Optional for cm-level precision)**:
   - Run `colmap feature_extractor`, `colmap sequential_matcher`, and `glomap mapper` on `capture_work/frames/`, then Sim3-align to the GPX/OSM centerline.
4. **Emit `building_dna.json`**:
   ```bash
   python3 2_reconstruct_building_dna.py \
     --geo ../../data/geo.json \
     --manifest capture_work/frames_manifest.json \
     --out ../../data/building_dna.json
   ```
5. **Run `geetanagar-3d.exe`**:
   - The engine automatically loads `data/building_dna.json` on boot and applies exact wall colors, recessed window alcoves, balconies, curtain-wall glazing, and signboard colors to every matched building.
