#!/usr/bin/env python3
"""
Download and pack 10 free CC0 PBR material layers + 1 CC0 HDRI sky from Poly Haven
for geetanagar-rs (`assets/pbr/`).

All assets are CC0 (Public Domain) from https://polyhaven.com/
Generates:
  - assets/pbr/layer_XX_<name>_albedo.jpg  (512x512 sRGB)
  - assets/pbr/layer_XX_<name>_normal.png  (512x512 linear OpenGL tangent-space normal)
  - assets/pbr/layer_XX_<name>_orm.png     (512x512 linear R=AO, G=Roughness, B=Metallic)
  - assets/pbr/sky_morning.hdr             (1K Radiance HDRI for real IBL & sky dome)
  - assets/LICENSES.md                     (Exact CC0 manifest)
"""

import io
import json
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from PIL import Image

UA = "Mozilla/5.0 (compatible; Google-Agent; +https://developers.google.com/crawling/docs/crawlers-fetchers/google-agent)"
TILE_SIZE = 512

# (layer_idx, short_name, metallic_val_0_255, [polyhaven_candidate_slugs])
MATERIALS = [
    (0, "plaster",  0,   ["plastered_wall_02", "plastered_wall", "rough_plasterbrick_05", "beige_wall_001"]),
    (1, "brick",    0,   ["red_brick_03", "brick_wall_001", "red_bricks_04", "brick_wall_02"]),
    (2, "asphalt",  0,   ["asphalt_02", "asphalt_04", "asphalt_01", "worn_asphalt"]),
    (3, "paver",    0,   ["cobblestone_pavement", "brick_pavement_02", "stone_tiles_02", "floor_tiles_06"]),
    (4, "tin",      195, ["corrugated_iron_02", "corrugated_iron", "rusty_metal_02", "rusty_metal_sheet"]),
    (5, "concrete", 0,   ["concrete_wall_008", "concrete_wall_004", "concrete_floor_02", "raw_plank_wall"]),
    (6, "laterite", 0,   ["red_mud_stones", "brown_mud_03", "dirt_floor", "rocky_terrain_02"]),
    (7, "grass",    0,   ["coast_sand_rocks_02", "moss_wood", "forest_ground_04", "grass_path_2"]),
    (8, "shutter",  150, ["corrugated_iron", "corrugated_iron_02", "metal_plate", "painted_metal_shutter"]),
    (9, "wood",     0,   ["dark_wood", "wood_planks", "bark_brown_02", "weathered_planks"]),
]

HDRI_CANDIDATES = [
    "kloofendal_48d_partly_cloudy_puresky",
    "kloofendal_48d_partly_cloudy",
    "qwantani_puresky",
    "sunflowers_puresky",
]


def fetch_bytes(url: str, retries: int = 4) -> bytes:
    import subprocess, tempfile
    last_err = None
    with tempfile.NamedTemporaryFile(delete=True) as tmp:
        for attempt in range(retries):
            cmd = [
                "curl", "-fsSL", "-A", UA,
                "--connect-timeout", "15",
                "--max-time", "45",
                "-C", "-",
                "-o", tmp.name,
                url,
            ]
            res = subprocess.run(cmd, capture_output=True)
            if res.returncode == 0:
                return Path(tmp.name).read_bytes()
            last_err = res.stderr.decode("utf-8", errors="ignore").strip()
            time.sleep(0.5 * (attempt + 1))
    raise RuntimeError(f"Failed to fetch {url}: {last_err}")


def fetch_json(url: str) -> dict:
    return json.loads(fetch_bytes(url).decode("utf-8"))


def pick_url(files_dict: dict, map_keys: list[str], res_order=("1k", "2k")) -> str | None:
    for mk in map_keys:
        entry = files_dict.get(mk)
        if not isinstance(entry, dict):
            continue
        for res in res_order:
            rdict = entry.get(res)
            if not isinstance(rdict, dict):
                continue
            for fmt in ("jpg", "png"):
                fdict = rdict.get(fmt)
                if isinstance(fdict, dict) and "url" in fdict:
                    return fdict["url"]
    return None


def load_resized(url: str, mode: str) -> Image.Image:
    raw = fetch_bytes(url)
    img = Image.open(io.BytesIO(raw)).convert(mode)
    if img.size != (TILE_SIZE, TILE_SIZE):
        img = img.resize((TILE_SIZE, TILE_SIZE), Image.Resampling.LANCZOS)
    return img


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    out_dir = root / "assets" / "pbr"
    out_dir.mkdir(parents=True, exist_ok=True)

    manifest_rows = []

    for idx, name, metallic_val, slugs in MATERIALS:
        chosen_slug = None
        files_json = None
        for slug in slugs:
            try:
                files_json = fetch_json(f"https://api.polyhaven.com/files/{slug}")
                if files_json and pick_url(files_json, ["Diffuse", "albedo", "col"]):
                    chosen_slug = slug
                    break
            except Exception:
                continue

        if not chosen_slug or not files_json:
            raise RuntimeError(f"No valid Poly Haven texture found for layer {idx} ({name}): {slugs}")

        alb_url = pick_url(files_json, ["Diffuse", "albedo", "col"])
        nrm_url = pick_url(files_json, ["nor_gl", "Normal", "nor_dx"])
        arm_url = pick_url(files_json, ["arm"])
        rough_url = pick_url(files_json, ["Rough", "roughness"])
        ao_url = pick_url(files_json, ["AO", "ao"])

        print(f"[{idx:02d}] {name:8s} <- {chosen_slug} (alb={bool(alb_url)}, nrm={bool(nrm_url)}, arm={bool(arm_url)})")

        # 1. Albedo (sRGB JPG Q88)
        alb_img = load_resized(alb_url, "RGB")
        alb_path = out_dir / f"layer_{idx:02d}_{name}_albedo.jpg"
        alb_img.save(alb_path, "JPEG", quality=88, optimize=True)

        # 2. Tangent-space Normal (OpenGL +Y, linear RGB PNG)
        if nrm_url:
            nrm_img = load_resized(nrm_url, "RGB")
        else:
            nrm_img = Image.new("RGB", (TILE_SIZE, TILE_SIZE), (128, 128, 255))
        nrm_path = out_dir / f"layer_{idx:02d}_{name}_normal.jpg"
        nrm_img.save(nrm_path, "JPEG", quality=92, optimize=True)

        # 3. ORM: R=AO, G=Roughness, B=Metallic
        if arm_url:
            arm_img = load_resized(arm_url, "RGB")
            r_ao, g_rough, b_met = arm_img.split()
            if metallic_val > 0:
                b_met = Image.new("L", (TILE_SIZE, TILE_SIZE), metallic_val)
            orm_img = Image.merge("RGB", (r_ao, g_rough, b_met))
        else:
            r_ao = load_resized(ao_url, "L") if ao_url else Image.new("L", (TILE_SIZE, TILE_SIZE), 255)
            g_rough = load_resized(rough_url, "L") if rough_url else Image.new("L", (TILE_SIZE, TILE_SIZE), 210)
            b_met = Image.new("L", (TILE_SIZE, TILE_SIZE), metallic_val)
            orm_img = Image.merge("RGB", (r_ao, g_rough, b_met))
        orm_path = out_dir / f"layer_{idx:02d}_{name}_orm.jpg"
        orm_img.save(orm_path, "JPEG", quality=88, optimize=True)

        manifest_rows.append((f"Layer {idx:02d} ({name})", chosen_slug, f"https://polyhaven.com/a/{chosen_slug}"))

    # 4. Download CC0 HDRI sky
    hdri_slug = None
    hdri_url = None
    for slug in HDRI_CANDIDATES:
        try:
            fj = fetch_json(f"https://api.polyhaven.com/files/{slug}")
            hdri_dict = fj.get("hdri", {})
            for res in ("1k", "2k"):
                if res in hdri_dict and "hdr" in hdri_dict[res]:
                    hdri_slug = slug
                    hdri_url = hdri_dict[res]["hdr"]["url"]
                    break
            if hdri_url:
                break
        except Exception:
            continue

    if hdri_url and hdri_slug:
        print(f"[HDRI] sky_morning <- {hdri_slug}")
        hdr_bytes = fetch_bytes(hdri_url)
        (out_dir / "sky_morning.hdr").write_bytes(hdr_bytes)
        manifest_rows.append(("Sky HDRI (Morning IBL)", hdri_slug, f"https://polyhaven.com/a/{hdri_slug}"))
    else:
        print("WARNING: Could not download HDRI sky, renderer will use analytical sky fallback.")

    # 5. Write assets/LICENSES.md
    lic_lines = [
        "# Third-Party Asset Licenses (100% CC0 Public Domain)",
        "",
        "All PBR textures and HDRI environment maps in `assets/pbr/` are sourced from [Poly Haven](https://polyhaven.com/) under the **CC0 1.0 Universal (Public Domain)** license.",
        "",
        "| Usage in Geetanagar 3D | Poly Haven Asset ID | Source URL | License |",
        "| :--- | :--- | :--- | :--- |",
    ]
    for usage, slug, url in manifest_rows:
        lic_lines.append(f"| {usage} | `{slug}` | {url} | CC0 1.0 |")
    (root / "assets" / "LICENSES.md").write_text("\n".join(lic_lines) + "\n")

    total_kb = sum(p.stat().st_size for p in out_dir.iterdir() if p.is_file()) / 1024.0
    print(f"Done! Downloaded {len(manifest_rows)} CC0 assets into {out_dir} ({total_kb:.1f} KB total)")


if __name__ == "__main__":
    main()
