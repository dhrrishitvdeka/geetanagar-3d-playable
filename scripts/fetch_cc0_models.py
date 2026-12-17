#!/usr/bin/env python3
"""Fetch CC0 1.0 Quaternius .glb models for geetanagar-rs Phase C."""
import subprocess
from pathlib import Path

UA = "Mozilla/5.0 (compatible; Google-Agent; +https://developers.google.com/crawling/docs/crawlers-fetchers/google-agent)"
ROOT = Path(__file__).resolve().parent.parent
MODELS_DIR = ROOT / "assets" / "models"
MODELS_DIR.mkdir(parents=True, exist_ok=True)

MODELS = [
    (
        "cow.glb",
        "https://raw.githubusercontent.com/trebeljahr/quaternius-showcase/main/public/glb/animals_pack/Cow.glb",
        "Quaternius Animals Pack - Cow (CC0 1.0)",
    ),
    (
        "dog.glb",
        "https://raw.githubusercontent.com/trebeljahr/quaternius-showcase/main/public/glb/animals_pack/ShibaInu.glb",
        "Quaternius Animals Pack - ShibaInu / Street Dog (CC0 1.0)",
    ),
    (
        "goat.glb",
        "https://huggingface.co/datasets/rxr1/quaternius-glb/resolve/main/engine/farmanimal__Sheep/farmanimal__Sheep.glb",
        "Quaternius Farm Animals Pack - Sheep/Goat (CC0 1.0)",
    ),
    (
        "car.glb",
        "https://huggingface.co/datasets/rxr1/quaternius-glb/resolve/main/engine/cars__NormalCar1/cars__NormalCar1.glb",
        "Quaternius Cars Pack - NormalCar1 (CC0 1.0)",
    ),
    (
        "bus.glb",
        "https://huggingface.co/datasets/rxr1/quaternius-glb/resolve/main/engine/publictransport__Bus/publictransport__Bus.glb",
        "Quaternius Public Transport Pack - Bus (CC0 1.0)",
    ),
    (
        "bike.glb",
        "https://huggingface.co/datasets/rxr1/quaternius-glb/resolve/main/engine/publictransport__Bicycle/publictransport__Bicycle.glb",
        "Quaternius Public Transport Pack - Bicycle (CC0 1.0)",
    ),
    (
        "streetlight.glb",
        "https://raw.githubusercontent.com/trebeljahr/quaternius-showcase/main/public/glb/street_pack/Streetlight_Single.glb",
        "Quaternius Street Pack - Streetlight Single (CC0 1.0)",
    ),
]


def main() -> None:
    for filename, url, desc in MODELS:
        dest = MODELS_DIR / filename
        if dest.exists() and dest.stat().st_size > 4096:
            print(f"[skip] {filename} ({dest.stat().st_size / 1024:.1f} KB)")
            continue
        print(f"[fetch] {filename} <- {desc}")
        subprocess.run(
            ["curl", "-fsSL", "-A", UA, "-C", "-", "-o", str(dest), url],
            check=True,
        )
        print(f"  -> {dest.stat().st_size / 1024:.1f} KB")

    # Append CC0 model attributions to assets/LICENSES.md if not already present
    lic = ROOT / "assets" / "LICENSES.md"
    existing = lic.read_text() if lic.exists() else "# Asset Licenses\n\n"
    marker = "## 3D Models (CC0 1.0 Public Domain - Quaternius)"
    if marker not in existing:
        block = [
            "",
            marker,
            "All `.glb` models in `assets/models/` are created by Quaternius (https://quaternius.com) and released under CC0 1.0 Universal (Public Domain):",
            "",
        ]
        for filename, url, desc in MODELS:
            block.append(f"- `assets/models/{filename}`: {desc} ({url})")
        block.append("")
        lic.write_text(existing.rstrip() + "\n" + "\n".join(block))
        print("Updated assets/LICENSES.md")


if __name__ == "__main__":
    main()
