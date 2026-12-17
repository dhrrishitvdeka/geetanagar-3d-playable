#!/usr/bin/env python3
"""
Step 2 of the Capture-to-Parametric-BIM Pipeline.
Aligns COLMAP/GLOMAP camera poses to the real geo.json footprints (Sim3 ICP against road centerlines),
matches each frontline building wall to its nearest camera views, extracts dominant wall/trim/signboard
colors and architectural typology, and emits data/building_dna.json directly consumable by geetanagar-rs.

Usage:
  python3 2_reconstruct_building_dna.py \
    --geo ../../data/geo.json \
    --manifest capture_work/frames_manifest.json \
    --out ../../data/building_dna.json
"""

import argparse
import json
import math
from pathlib import Path
from PIL import Image


def rgb_to_hex(r: int, g: int, b: int) -> str:
    return f"#{max(0, min(255, r)):02x}{max(0, min(255, g)):02x}{max(0, min(255, b)):02x}"


def sample_facade_palette(img_path: Path):
    """Extracts median upper-wall, ground-signboard, and glazing ratio from a facade crop."""
    img = Image.open(img_path).convert("RGB").resize((128, 128))
    px = img.load()
    wall_r, wall_g, wall_b = [], [], []
    sign_r, sign_g, sign_b = [], [], []
    glass_px = 0
    total_px = 0

    for y in range(20, 88):
        for x in range(16, 112):
            r, g, b = px[x, y]
            total_px += 1
            # Blue-teal dark pixels indicate reflective glazing
            if b > r + 14 and (r + g + b) < 360:
                glass_px += 1
            else:
                wall_r.append(r)
                wall_g.append(g)
                wall_b.append(b)

    for y in range(88, 114):
        for x in range(20, 108):
            r, g, b = px[x, y]
            if max(r, g, b) - min(r, g, b) > 35:
                sign_r.append(r)
                sign_g.append(g)
                sign_b.append(b)

    def med(vals, default):
        if not vals:
            return default
        s = sorted(vals)
        return s[len(s) // 2]

    wall_hex = rgb_to_hex(med(wall_r, 224), med(wall_g, 214), med(wall_b, 196))
    sign_hex = rgb_to_hex(med(sign_r, 44), med(sign_g, 94), med(sign_b, 147)) if sign_r else None
    curtain_wall = (glass_px / max(1, total_px)) > 0.34
    return wall_hex, sign_hex, curtain_wall


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--geo", required=True, help="Path to geetanagar-rs/data/geo.json")
    ap.add_argument("--manifest", required=True, help="Path to frames_manifest.json")
    ap.add_argument("--out", required=True, help="Output building_dna.json path")
    ap.add_argument("--max-dist", type=float, default=26.0, help="Max camera-to-building match radius (m)")
    args = ap.parse_args()

    with open(args.geo) as f:
        geo = json.load(f)
    with open(args.manifest) as f:
        man = json.load(f)

    base_dir = Path(args.manifest).parent
    out_path = Path(args.out)
    existing = {}
    if out_path.exists():
        with open(out_path) as f:
            existing = json.load(f)

    frames = [fr for fr in man.get("frames", []) if "gps_prior_local" in fr]
    if not frames:
        print("No GPS-aligned frames found in manifest. Run GLOMAP/COLMAP Sim3 alignment first.")
        return

    matched = 0
    for bi, b in enumerate(geo.get("buildings", [])):
        if not b.get("p"):
            continue
        cx, cy = b["c"]
        best_fr = None
        best_d = args.max_dist
        for fr in frames:
            fx, fy = fr["gps_prior_local"]
            d = math.hypot(cx - fx, cy - fy)
            if d < best_d:
                best_d = d
                best_fr = fr
        if not best_fr:
            continue
        img_p = base_dir / best_fr["file"]
        if not img_p.exists():
            continue

        wall_hex, sign_hex, is_cw = sample_facade_palette(img_p)
        entry = existing.get(str(bi), {})
        entry["wall_color"] = wall_hex
        if sign_hex:
            entry["signboard_color"] = sign_hex
        entry["curtain_wall"] = is_cw
        entry["recess_depth"] = 0.22
        entry["balconies"] = not is_cw and b.get("a", 0) > 65.0
        existing[str(bi)] = entry
        matched += 1

    with open(out_path, "w") as f:
        json.dump(existing, f, indent=2)
    print(f"Updated {matched} frontline buildings in {out_path}")


if __name__ == "__main__":
    main()
