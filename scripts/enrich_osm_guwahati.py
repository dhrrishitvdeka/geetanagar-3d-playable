#!/usr/bin/env python3
"""
Enrich Geetanagar / Narikalbari / Zoo Road (Guwahati) with live OpenStreetMap
Overpass API shops, amenities, landmarks, and architectural BuildingDNA metadata.

Outputs:
  - data/shops.json
  - data/building_dna.json
"""

from __future__ import annotations

import hashlib
import json
import math
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

# Project root relative to this script
ROOT = Path(__file__).resolve().parent.parent
DATA_DIR = ROOT / "data"

# Coordinate projection matching data/landmarks.json:
#   x = (lon - 91.79) * 99910
#   y = (lat - 26.1735) * 110800
ORIGIN_LON = 91.79
ORIGIN_LAT = 26.1735
SCALE_X = 99910.0
SCALE_Y = 110800.0

# Corridor bounding box (2.05 km x 1.70 km + small margin)
BBOX_SOUTH = 26.161
BBOX_WEST = 91.773
BBOX_NORTH = 26.179
BBOX_EAST = 91.796

USER_AGENT = (
    "Mozilla/5.0 (compatible; Google-Agent; "
    "+https://developers.google.com/crawling/docs/crawlers-fetchers/google-agent)"
)

OVERPASS_ENDPOINTS = [
    "https://overpass-api.de/api/interpreter",
    "https://overpass.kumi.systems/api/interpreter",
    "https://maps.mail.ru/osm/tools/overpass/api/interpreter",
]

# Existing hand-seeded BuildingDNA entries to preserve verbatim
SEEDED_DNA_IDS = {"1453", "1451", "1458", "1455", "1608"}

# Allowed fields in crates/geet-data/src/lib.rs -> BuildingDna
ALLOWED_DNA_FIELDS = {
    "name",
    "floors",
    "roof_type",
    "curtain_wall",
    "balconies",
    "recess_depth",
    "wall_color",
    "trim_color",
    "signboard_color",
}


def lonlat_to_local(lon: float, lat: float) -> tuple[float, float]:
    return (lon - ORIGIN_LON) * SCALE_X, (lat - ORIGIN_LAT) * SCALE_Y


def local_to_lonlat(x: float, y: float) -> tuple[float, float]:
    return ORIGIN_LON + x / SCALE_X, ORIGIN_LAT + y / SCALE_Y


def point_in_poly(x: float, y: float, poly: list[list[float]]) -> bool:
    n = len(poly)
    if n < 3:
        return False
    inside = False
    j = n - 1
    for i in range(n):
        ax, ay = poly[i][0], poly[i][1]
        bx, by = poly[j][0], poly[j][1]
        if (ay > y) != (by > y) and x < (bx - ax) * (y - ay) / (by - ay + 1e-9) + ax:
            inside = not inside
        j = i
    return inside


def point_to_segment_dist(
    px: float, py: float, ax: float, ay: float, bx: float, by: float
) -> float:
    dx = bx - ax
    dy = by - ay
    denom = dx * dx + dy * dy
    if denom <= 1e-12:
        return math.hypot(px - ax, py - ay)
    t = max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / denom))
    return math.hypot(px - (ax + t * dx), py - (ay + t * dy))


def point_to_poly_dist(x: float, y: float, poly: list[list[float]]) -> float:
    if point_in_poly(x, y, poly):
        return 0.0
    n = len(poly)
    best = float("inf")
    for i in range(n):
        a = poly[i]
        b = poly[(i + 1) % n]
        d = point_to_segment_dist(x, y, a[0], a[1], b[0], b[1])
        if d < best:
            best = d
    return best


def det_hash(key: str) -> float:
    digest = hashlib.sha256(key.encode("utf-8")).digest()
    val = int.from_bytes(digest[:4], "big")
    return val / 4294967296.0


def det_pick(key: str, items: list[Any]) -> Any:
    idx = int(det_hash(key) * len(items)) % len(items)
    return items[idx]


def load_buildings_with_fixes() -> tuple[dict[str, Any], list[dict[str, Any]]]:
    """Replicate GeoData::load_from_dir building indexing exactly."""
    with open(DATA_DIR / "geo.json", "r", encoding="utf-8") as f:
        geo = json.load(f)
    with open(DATA_DIR / "footprint_fixes.json", "r", encoding="utf-8") as f:
        fixes = json.load(f)

    buildings = geo["buildings"]

    for idx_str, rep in fixes.get("replace", {}).items():
        if idx_str.isdigit():
            idx = int(idx_str)
            if 0 <= idx < len(buildings):
                buildings[idx]["p"] = rep["p"]
                buildings[idx]["a"] = rep.get("a", 0.0)
                buildings[idx]["c"] = rep.get("c", [0.0, 0.0])
                buildings[idx]["k"] = rep.get("k", 0)
                buildings[idx]["d"] = rep.get("d", 0.0)

    for app in fixes.get("append", []):
        buildings.append(
            {
                "p": app["p"],
                "a": app.get("a", 0.0),
                "c": app.get("c", [0.0, 0.0]),
                "k": app.get("k", 0),
                "d": app.get("d", 0.0),
                "ar": 1.0,
                "o": 0.0,
            }
        )

    for idx_str in fixes.get("skip", {}).keys():
        if idx_str.isdigit():
            idx = int(idx_str)
            if 0 <= idx < len(buildings):
                buildings[idx]["p"] = []

    return geo, buildings


class BuildingSpatialIndex:
    """Simple uniform grid spatial index for fast nearest-building lookup."""

    def __init__(self, buildings: list[dict[str, Any]], cell_size: float = 40.0):
        self.buildings = buildings
        self.cell_size = cell_size
        self.grid: dict[tuple[int, int], list[int]] = {}
        self.bboxes: dict[int, tuple[float, float, float, float]] = {}

        for idx, b in enumerate(buildings):
            poly = b.get("p") or []
            if len(poly) < 3:
                continue
            xs = [pt[0] for pt in poly]
            ys = [pt[1] for pt in poly]
            minx, maxx = min(xs), max(xs)
            miny, maxy = min(ys), max(ys)
            self.bboxes[idx] = (minx, miny, maxx, maxy)
            gx0 = int(math.floor(minx / cell_size))
            gx1 = int(math.floor(maxx / cell_size))
            gy0 = int(math.floor(miny / cell_size))
            gy1 = int(math.floor(maxy / cell_size))
            for gx in range(gx0, gx1 + 1):
                for gy in range(gy0, gy1 + 1):
                    self.grid.setdefault((gx, gy), []).append(idx)

    def find_nearest(
        self, x: float, y: float, max_dist: float = 55.0
    ) -> tuple[int | None, float]:
        r_cells = int(math.ceil(max_dist / self.cell_size)) + 1
        cx = int(math.floor(x / self.cell_size))
        cy = int(math.floor(y / self.cell_size))

        seen: set[int] = set()
        best_idx: int | None = None
        best_dist = max_dist

        for gx in range(cx - r_cells, cx + r_cells + 1):
            for gy in range(cy - r_cells, cy + r_cells + 1):
                for idx in self.grid.get((gx, gy), ()):
                    if idx in seen:
                        continue
                    seen.add(idx)
                    minx, miny, maxx, maxy = self.bboxes[idx]
                    dx = max(minx - x, 0.0, x - maxx)
                    dy = max(miny - y, 0.0, y - maxy)
                    if math.hypot(dx, dy) > best_dist:
                        continue
                    d = point_to_poly_dist(x, y, self.buildings[idx]["p"])
                    if d < best_dist:
                        best_dist = d
                        best_idx = idx
                        if d == 0.0:
                            return best_idx, 0.0
        return best_idx, best_dist


def query_overpass() -> tuple[list[dict[str, Any]], str]:
    bbox = f"{BBOX_SOUTH},{BBOX_WEST},{BBOX_NORTH},{BBOX_EAST}"
    ql = f"""
[out:json][timeout:60];
(
  nwr["shop"]({bbox});
  nwr["amenity"]({bbox});
  nwr["office"]({bbox});
  nwr["healthcare"]({bbox});
  nwr["tourism"]({bbox});
  nwr["brand"]({bbox});
  nwr["building"]["building:levels"]({bbox});
  nwr["building"]["height"]({bbox});
  nwr["building"]["roof:shape"]({bbox});
  nwr["building"]["name"]({bbox});
);
out center tags;
""".strip()

    encoded = urllib.parse.urlencode({"data": ql}).encode("utf-8")
    last_err = None
    for attempt in range(2):
        for endpoint in OVERPASS_ENDPOINTS:
            req = urllib.request.Request(
                endpoint,
                data=encoded,
                headers={
                    "User-Agent": USER_AGENT,
                    "Content-Type": "application/x-www-form-urlencoded; charset=utf-8",
                    "Accept": "*/*",
                },
                method="POST",
            )
            try:
                print(f"[overpass] Querying {endpoint} (attempt {attempt + 1}) ...", flush=True)
                with urllib.request.urlopen(req, timeout=75) as resp:
                    raw = resp.read().decode("utf-8")
                    payload = json.loads(raw)
                    elements = payload.get("elements", [])
                    print(
                        f"[overpass] Received {len(elements)} elements from {endpoint}",
                        flush=True,
                    )
                    return elements, endpoint
            except (urllib.error.URLError, TimeoutError, json.JSONDecodeError, OSError) as exc:
                print(f"[overpass] Failed on {endpoint}: {exc}", flush=True)
                last_err = exc
        if attempt == 0:
            time.sleep(3)

    print(
        f"[overpass] WARNING: All Overpass mirrors failed ({last_err}); continuing with local data fusion.",
        file=sys.stderr,
    )
    return [], "offline_fallback"


def parse_float_meters(val: str | None) -> float | None:
    if not val:
        return None
    m = re.search(r"(\d+(?:\.\d+)?)", str(val))
    if not m:
        return None
    num = float(m.group(1))
    if "ft" in str(val).lower() or "'" in str(val):
        num *= 0.3048
    return num


def parse_levels(tags: dict[str, str]) -> int | None:
    lv = tags.get("building:levels")
    if lv:
        m = re.search(r"(\d+(?:\.\d+)?)", lv)
        if m:
            val = int(round(float(m.group(1))))
            if 1 <= val <= 12:
                return min(val, 8)
    h = parse_float_meters(tags.get("height"))
    if h and h >= 2.5:
        return max(1, min(8, int(round(h / 3.2))))
    return None


def classify_osm_category(tags: dict[str, str]) -> tuple[str, str] | None:
    """Return (primary_group, sub_category) for shop/amenity/office/healthcare/tourism."""
    for key in ("shop", "healthcare", "amenity", "office", "tourism"):
        val = tags.get(key)
        if val and val not in ("yes", "no"):
            return key, val
    for key in ("shop", "healthcare", "amenity", "office", "tourism"):
        if tags.get(key) == "yes":
            return key, "general"
    if tags.get("building") in (
        "commercial",
        "retail",
        "hospital",
        "school",
        "college",
        "university",
        "hotel",
        "apartments",
        "office",
        "temple",
        "religious",
        "public",
        "civic",
        "supermarket",
    ):
        return "building", tags["building"]
    return None


def readable_category_name(group: str, sub: str) -> str:
    label = sub.replace("_", " ").title()
    if group == "shop":
        return f"{label} Shop" if not label.endswith("Shop") else label
    return label


def is_poi_worthy(tags: dict[str, str]) -> bool:
    """Filter out non-shop street furniture like benches/waste_baskets/parking_space."""
    ignore_amenities = {
        "bench",
        "waste_basket",
        "waste_disposal",
        "recycling",
        "toilets",
        "drinking_water",
        "parking",
        "parking_space",
        "parking_entrance",
        "bicycle_parking",
        "motorcycle_parking",
        "post_box",
        "telephone",
        "shelter",
        "fountain",
        "vending_machine",
        "charging_station",
    }
    if "shop" in tags or "healthcare" in tags or "office" in tags or "tourism" in tags:
        return True
    am = tags.get("amenity")
    if am and am not in ignore_amenities:
        return True
    if "brand" in tags:
        return True
    return False


def main_road_y_at(main_road: list[list[float]], x: float) -> float:
    if not main_road:
        return -65.0
    if x <= main_road[0][0]:
        return main_road[0][1]
    if x >= main_road[-1][0]:
        return main_road[-1][1]
    for i in range(len(main_road) - 1):
        a = main_road[i]
        b = main_road[i + 1]
        if a[0] <= x <= b[0]:
            span = max(b[0] - a[0], 1e-5)
            t = (x - a[0]) / span
            return a[1] + (b[1] - a[1]) * t
    return main_road[-1][1]


def corridor_zone(x: float, y: float, d_main: float, mr_y: float) -> str:
    """Classify local Guwahati urban corridor for architectural DNA styling."""
    if math.hypot(x - (-855.4), y - (-172.0)) < 110.0 or math.hypot(
        x - (-1118.4), y - (-650.3)
    ) < 95.0:
        return "hospital_zone"
    if -1290.0 <= x <= -950.0 and -1220.0 <= y <= 230.0:
        return "zoo_road_plaza"
    if abs(y - mr_y) < 55.0 or d_main < 28.0:
        return "mother_teresa_bazaar"
    if x < -450.0 and y < -120.0:
        return "narikalbari_residential"
    return "geetanagar_residential"


def sanitize_hex(val: str | None) -> str | None:
    if not val:
        return None
    s = val.strip()
    if re.fullmatch(r"#[0-9a-fA-F]{6}", s):
        return s.lower()
    return None


def style_dna_for_category(
    b_idx: int,
    b: dict[str, Any],
    name: str,
    group: str,
    sub: str,
    zone: str,
    osm_levels: int | None = None,
    osm_roof_shape: str | None = None,
) -> dict[str, Any]:
    """Generate authentic Guwahati architectural DNA using only BuildingDna schema fields."""
    area = float(b.get("a", 80.0))
    d_main = float(b.get("d", 100.0))
    key = f"dna:{b_idx}:{name}"
    sub_l = sub.lower()
    name_l = name.lower()

    wall_commercial = ["#e5dfd3", "#dce2e6", "#e8dec8", "#d6dce0", "#ebe3d5", "#d9e1dc"]
    wall_residential = ["#ede3d2", "#e8d6c3", "#e2d9cb", "#dfceb9", "#f0e7d8", "#d9d4c7", "#e6cfc0"]
    wall_assam = ["#ece6d8", "#e5dfd0", "#f0eadc", "#dde2d8", "#e8decb"]
    trim_modern = ["#4f5d6b", "#6e7b85", "#8a7968", "#5b695e", "#7a6a5d"]
    trim_warm = ["#a67c5b", "#9c6d56", "#8c7a6b", "#b08b6a", "#7f685a"]
    sign_retail = ["#1e4b8a", "#9e2a2b", "#1f6f4a", "#b85d19", "#2c5e93", "#6d2e46", "#235789"]

    floors = osm_levels
    roof_type = "rcc"
    curtain_wall = False
    balconies = False
    recess_depth = round(0.18 + det_hash(key + ":rec") * 0.08, 2)
    wall_color = det_pick(key + ":w", wall_residential)
    trim_color: str | None = det_pick(key + ":t", trim_warm)
    signboard_color: str | None = None

    pitched_shapes = {"gabled", "hipped", "pitched", "pyramidal", "half-hipped", "skillion"}
    osm_is_tin = osm_roof_shape in pitched_shapes if osm_roof_shape else False

    # 1. Pharmacies / Chemists (checked BEFORE general healthcare so pharmacies don't look like glass hospitals)
    if sub_l in ("pharmacy", "chemist") or any(
        k in name_l for k in ("pharmacy", "medicos", "chemist", "medical store", "medical hall")
    ):
        floors = floors or (3 if (d_main < 30 or zone == "zoo_road_plaza") and area >= 100 else 2 if area >= 60 else 1)
        roof_type = "tin" if (osm_is_tin or floors == 1) else "rcc"
        curtain_wall = False
        balconies = roof_type == "rcc" and floors >= 2
        wall_color = det_pick(key + ":pw", ["#eaf0ec", "#e6ebe8", "#ebe7dc"])
        trim_color = "#5f7d6e"
        signboard_color = "#1f6f4a"

    # 2. Hospitals / Clinics / Diagnostics
    elif (
        group == "healthcare"
        or sub_l in ("hospital", "clinic", "doctors", "dentist", "nursing_home", "laboratory")
        or any(k in name_l for k in ("hospital", "clinic", "diagnostic", "nursing home", "health"))
    ):
        is_big = ("hospital" in sub_l or "hospital" in name_l) and area >= 180.0
        floors = floors or (5 if is_big and area >= 360 else 4 if is_big else 3 if area >= 120 else 2)
        roof_type = "rcc"
        curtain_wall = is_big and floors >= 4
        balconies = not curtain_wall and floors >= 2
        wall_color = det_pick(key + ":hw", ["#eef2f5", "#e6eef2", "#edf3f0"])
        trim_color = "#5c7a8c"
        signboard_color = "#1b5e9c"

    # 3. Banks & ATMs
    elif sub_l in ("bank", "atm") or any(
        k in name_l for k in ("bank", "sbi", "hdfc", "icici", "axis", "pnb", "canara", "uco", "atm")
    ):
        is_atm_only = sub_l == "atm" and area < 85.0
        floors = floors or (1 if is_atm_only else (4 if area >= 220 else 3))
        roof_type = "rcc"
        curtain_wall = not is_atm_only and floors >= 3 and area >= 150.0
        balconies = not curtain_wall and floors >= 2
        wall_color = det_pick(key + ":bw", ["#e2e7ec", "#dce3ea", "#e8e6df"])
        trim_color = "#4a6178"
        if "hdfc" in name_l or "icici" in name_l or "axis" in name_l:
            signboard_color = "#8c1d40"
        elif "canara" in name_l or "pnb" in name_l:
            signboard_color = "#b87414"
        else:
            signboard_color = "#1b4d89"

    # 4. Schools / Colleges / Education
    elif sub_l in ("school", "college", "university", "kindergarten", "coaching", "training") or any(
        k in name_l for k in ("school", "vidyalaya", "college", "academy", "institute", "day care")
    ):
        floors = floors or (4 if "college" in name_l or area >= 400 else (3 if area >= 180 else 2))
        roof_type = "tin" if (osm_is_tin or (floors == 1 and area < 160)) else "rcc"
        curtain_wall = False
        balconies = floors >= 2 and roof_type == "rcc"
        wall_color = det_pick(key + ":sw", ["#eadbc2", "#e6d4b8", "#e8dfc9", "#e5cbb4"])
        trim_color = "#9e6b4f"
        signboard_color = "#234e70"

    # 5. Temples / Namghars / Places of Worship
    elif sub_l in ("place_of_worship", "temple", "religious") or any(
        k in name_l for k in ("mandir", "namghar", "temple", "masjid", "mosque", "church", "gurudwara", "than")
    ):
        is_namghar = "namghar" in name_l or "than" in name_l
        floors = floors or (1 if is_namghar or area < 180 else 2)
        roof_type = "tin" if (is_namghar or floors == 1) else "rcc"
        curtain_wall = False
        balconies = False
        wall_color = "#f2e5cf" if not is_namghar else "#f0e8d8"
        trim_color = "#c4622d" if not is_namghar else "#8c4a2f"
        signboard_color = "#b5481e"

    # 6. Hotels / Guest Houses / Hostels
    elif group == "tourism" or sub_l in ("hotel", "guest_house", "hostel", "motel") or any(
        k in name_l for k in ("hotel", "residency", "inn", "lodge", "guest house", "palace")
    ):
        floors = floors or (5 if area >= 280 or zone == "zoo_road_plaza" else 4 if area >= 140 else 3)
        roof_type = "rcc"
        curtain_wall = floors >= 4 and area >= 220 and zone == "zoo_road_plaza"
        balconies = not curtain_wall
        wall_color = det_pick(key + ":htw", ["#e8dfd0", "#e2d8c8", "#dfe3e6", "#ebe1d3"])
        trim_color = "#7a6352"
        signboard_color = det_pick(key + ":hts", ["#7d2e3a", "#1e4b8a", "#8a5a2b"])

    # 7. Malls / Showrooms / Commercial Plazas / Offices / Police
    elif (
        group == "office"
        or sub_l in (
            "mall",
            "department_store",
            "supermarket",
            "electronics",
            "mobile_phone",
            "car",
            "motorcycle",
            "furniture",
            "jewelry",
            "jewellery",
            "clothes",
            "shoes",
            "commercial",
            "office",
            "company",
            "government",
            "police",
        )
        or any(
            k in name_l
            for k in ("mall", "plaza", "tower", "centre", "center", "complex", "arcade", "showroom", "mart", "police")
        )
    ):
        if "police" in name_l or sub_l == "police":
            floors = floors or 3
            roof_type = "rcc"
            curtain_wall = False
            balconies = True
            wall_color = "#e5dcc8"
            trim_color = "#8c3b2b"
            signboard_color = "#1f3a60"
        else:
            floors = floors or (
                6 if area >= 480 and zone == "zoo_road_plaza"
                else 5 if area >= 300 and zone == "zoo_road_plaza"
                else 4 if area >= 190 or zone == "zoo_road_plaza"
                else 3 if area >= 95
                else 2
            )
            roof_type = "rcc"
            curtain_wall = (
                floors >= 4
                and area >= 200.0
                and (zone == "zoo_road_plaza" or sub_l in ("mall", "department_store", "car", "office", "company"))
            )
            balconies = not curtain_wall and floors >= 2
            wall_color = det_pick(key + ":cw", wall_commercial)
            trim_color = det_pick(key + ":ct", trim_modern)
            signboard_color = det_pick(key + ":cs", sign_retail)

    # 8. Restaurants / Cafes / Bakeries / Fast Food
    elif sub_l in ("restaurant", "cafe", "fast_food", "bakery", "confectionery", "ice_cream", "bar", "pub"):
        floors = floors or (4 if zone == "zoo_road_plaza" and area >= 180 else (3 if area >= 120 else 2 if area >= 65 else 1))
        roof_type = "tin" if (osm_is_tin or floors == 1) else "rcc"
        curtain_wall = floors >= 4 and zone == "zoo_road_plaza" and area >= 200
        balconies = not curtain_wall and floors >= 2 and roof_type == "rcc"
        wall_color = det_pick(key + ":fw", ["#ebe0cd", "#e8d5bd", "#e5dcd0", "#e3cfc0"])
        trim_color = "#8c583a"
        signboard_color = det_pick(key + ":fs", ["#a63429", "#b85d19", "#6e3b2e", "#2d6a4f"])

    # 9. General Shops & Mother Teresa Rd Bazaar Blocks
    elif group == "shop" or sub_l in ("fuel", "marketplace", "post_office", "community_centre"):
        floors = floors or (
            4 if (zone == "zoo_road_plaza" and area >= 180) or (area >= 260)
            else 3 if area >= 125 or (d_main < 25 and area >= 85)
            else 2 if area >= 60
            else 1
        )
        roof_type = "tin" if (osm_is_tin or floors == 1) else "rcc"
        curtain_wall = False
        balconies = roof_type == "rcc" and floors >= 2
        wall_color = det_pick(key + ":gw", wall_commercial if floors >= 3 else wall_assam)
        trim_color = det_pick(key + ":gt", trim_warm)
        signboard_color = det_pick(key + ":gs", sign_retail)

    # 10. Assam-type houses explicitly tagged
    elif sub_l in ("assam_house", "house"):
        floors = floors or (1 if area < 95 else 2)
        roof_type = "tin"
        curtain_wall = False
        balconies = False
        wall_color = det_pick(key + ":atw", wall_assam)
        trim_color = det_pick(key + ":att", ["#6b5344", "#5c6b5e", "#87503d", "#4f5e6e"])

    # 11. Apartments / Residential
    else:
        if zone == "zoo_road_plaza":
            floors = floors or (6 if area >= 400 else 5 if area >= 240 else 4 if area >= 140 else 3)
            roof_type = "rcc"
            curtain_wall = area >= 280 and det_hash(key + ":zrcw") < 0.45
            balconies = not curtain_wall
            wall_color = det_pick(key + ":zrw", wall_commercial)
            trim_color = det_pick(key + ":zrt", trim_modern)
            if area >= 200:
                signboard_color = det_pick(key + ":zrs", sign_retail)
        elif zone == "mother_teresa_bazaar":
            floors = floors or (4 if area >= 220 else 3 if area >= 110 else 2)
            roof_type = "tin" if (osm_is_tin or floors == 1) else "rcc"
            curtain_wall = False
            balconies = roof_type == "rcc" and floors >= 2
            wall_color = det_pick(key + ":mtw", wall_commercial + wall_residential)
            trim_color = det_pick(key + ":mtt", trim_warm)
            signboard_color = det_pick(key + ":mts", sign_retail)
        else:
            if osm_is_tin or (floors is None and area < 120.0 and det_hash(key + ":at") < 0.65):
                floors = floors or (1 if area < 90 else 2)
                roof_type = "tin"
                curtain_wall = False
                balconies = False
                wall_color = det_pick(key + ":atw", wall_assam)
                trim_color = det_pick(key + ":att", ["#6b5344", "#5c6b5e", "#87503d", "#4f5e6e"])
            else:
                floors = floors or (5 if area >= 360 else 4 if area >= 200 else 3 if area >= 120 else 2)
                roof_type = "rcc"
                curtain_wall = False
                balconies = floors >= 2
                wall_color = det_pick(key + ":rw", wall_residential)
                trim_color = det_pick(key + ":rt", trim_warm)

    floors = max(1, min(8, int(floors)))
    entry: dict[str, Any] = {
        "name": name,
        "floors": floors,
        "roof_type": roof_type,
        "curtain_wall": bool(curtain_wall),
        "balconies": bool(balconies),
        "recess_depth": recess_depth,
        "wall_color": wall_color,
    }
    if trim_color:
        entry["trim_color"] = trim_color
    if signboard_color:
        entry["signboard_color"] = signboard_color
    return entry


def main() -> None:
    geo, buildings = load_buildings_with_fixes()
    bounds = geo["bounds"]
    main_road = geo.get("main", [])
    spatial = BuildingSpatialIndex(buildings, cell_size=40.0)

    with open(DATA_DIR / "landmarks.json", "r", encoding="utf-8") as f:
        landmarks_data = json.load(f)
    with open(DATA_DIR / "buildings_overrides.json", "r", encoding="utf-8") as f:
        overrides_data = json.load(f)
    with open(DATA_DIR / "building_dna.json", "r", encoding="utf-8") as f:
        existing_dna = json.load(f)

    # 1. Query live OSM Overpass API
    elements, source_endpoint = query_overpass()

    shops: list[dict[str, Any]] = []
    osm_building_candidates: dict[int, tuple[float, float, dict[str, Any]]] = {}
    seen_osm_keys: set[tuple[str, int]] = set()

    for el in elements:
        el_type = el.get("type", "node")
        el_id = el.get("id", 0)
        if (el_type, el_id) in seen_osm_keys:
            continue
        seen_osm_keys.add((el_type, el_id))

        tags: dict[str, str] = el.get("tags") or {}
        if not tags:
            continue

        if "lat" in el and "lon" in el:
            lat, lon = float(el["lat"]), float(el["lon"])
        elif "center" in el:
            lat, lon = float(el["center"]["lat"]), float(el["center"]["lon"])
        else:
            continue

        x, y = lonlat_to_local(lon, lat)
        if not (bounds[0] - 35 <= x <= bounds[1] + 35 and bounds[2] - 35 <= y <= bounds[3] + 35):
            continue

        cat = classify_osm_category(tags)
        raw_name = (
            tags.get("name")
            or tags.get("name:en")
            or tags.get("brand")
            or tags.get("operator")
            or ""
        ).strip()
        levels = parse_levels(tags)
        height_m = parse_float_meters(tags.get("height"))
        roof_shape = tags.get("roof:shape")

        b_idx, b_dist = spatial.find_nearest(x, y, max_dist=55.0)

        if is_poi_worthy(tags) and cat is not None:
            group, sub = cat
            display_name = raw_name if raw_name else readable_category_name(group, sub)
            shop_entry: dict[str, Any] = {
                "name": display_name,
                "category": f"{group}:{sub}",
                "group": group,
                "sub_category": sub,
                "x": round(x, 2),
                "y": round(y, 2),
                "lon": round(lon, 6),
                "lat": round(lat, 6),
                "building_idx": b_idx,
                "distance_m": round(b_dist, 2) if b_idx is not None else None,
                "source": "osm",
                "osm_ref": f"{el_type}/{el_id}",
            }
            if tags.get("brand"):
                shop_entry["brand"] = tags["brand"]
            if levels is not None:
                shop_entry["levels"] = levels
            if height_m is not None:
                shop_entry["height_m"] = round(height_m, 2)
            shops.append(shop_entry)

        if b_idx is not None and b_dist <= 32.0:
            group, sub = cat if cat is not None else ("building", tags.get("building", "yes"))
            score = 0.0
            if raw_name:
                score += 100.0
            if levels is not None:
                score += 35.0
            if group in ("healthcare", "amenity", "shop", "office", "tourism"):
                score += 25.0
            if tags.get("brand"):
                score += 15.0
            if roof_shape:
                score += 10.0
            score -= b_dist * 1.5

            if raw_name or levels is not None or roof_shape or group in ("healthcare", "shop", "office", "tourism", "amenity"):
                prev = osm_building_candidates.get(b_idx)
                if prev is None or score > prev[0]:
                    osm_building_candidates[b_idx] = (
                        score,
                        b_dist,
                        {
                            "name": raw_name or readable_category_name(group, sub),
                            "has_real_name": bool(raw_name),
                            "group": group,
                            "sub": sub,
                            "levels": levels,
                            "roof_shape": roof_shape,
                            "osm_ref": f"{el_type}/{el_id}",
                        },
                    )

    # 2. Fuse named POIs from data/landmarks.json into shops.json
    landmark_pois_added = 0
    for item in landmarks_data.get("items", []):
        if item.get("k", "") != "lm":
            continue
        t = item["t"].strip()
        if any(skip in t.lower() for skip in ("river", "zoo & botanical", "shraddhanjali kanan")):
            continue
        lx, ly = float(item["x"]), float(item["y"])
        t_low = t.lower()
        dup = False
        for s in shops:
            if math.hypot(s["x"] - lx, s["y"] - ly) < 65.0 and (
                t_low in s["name"].lower() or s["name"].lower() in t_low
            ):
                dup = True
                break
        if dup:
            continue

        b_idx, b_dist = spatial.find_nearest(lx, ly, max_dist=55.0)
        lon, lat = local_to_lonlat(lx, ly)
        if any(w in t_low for w in ("mandir", "namghar", "than")):
            grp, sub = "amenity", "place_of_worship"
        elif any(w in t_low for w in ("hospital", "clinic")):
            grp, sub = "healthcare", "hospital"
        elif any(w in t_low for w in ("school", "vidyalaya", "college", "day care")):
            grp, sub = "amenity", "school"
        elif "police" in t_low:
            grp, sub = "amenity", "police"
        elif "atm" in t_low or "bank" in t_low:
            grp, sub = "amenity", "atm"
        elif "mall" in t_low:
            grp, sub = "shop", "mall"
        else:
            grp, sub = "building", "landmark"

        shops.append(
            {
                "name": t,
                "category": f"{grp}:{sub}",
                "group": grp,
                "sub_category": sub,
                "x": round(lx, 2),
                "y": round(ly, 2),
                "lon": round(lon, 6),
                "lat": round(lat, 6),
                "building_idx": b_idx,
                "distance_m": round(b_dist, 2) if b_idx is not None else None,
                "source": "landmarks",
            }
        )
        landmark_pois_added += 1

        if b_idx is not None and b_dist <= 35.0 and b_idx not in osm_building_candidates:
            osm_building_candidates[b_idx] = (
                95.0 - b_dist,
                b_dist,
                {
                    "name": t,
                    "has_real_name": True,
                    "group": grp,
                    "sub": sub,
                    "levels": None,
                    "roof_shape": None,
                    "osm_ref": "landmarks.json",
                },
            )

    shops.sort(key=lambda s: (s["source"], s["group"], s["name"].lower(), s["x"], s["y"]))
    osm_shops_count = sum(1 for s in shops if s["source"] == "osm")

    shops_payload = {
        "_about": (
            "Real Guwahati shops, amenities, offices, healthcare, and landmarks "
            "extracted from OpenStreetMap Overpass API and fused with landmarks.json."
        ),
        "origin": {
            "lon": ORIGIN_LON,
            "lat": ORIGIN_LAT,
            "scale_x": SCALE_X,
            "scale_y": SCALE_Y,
        },
        "bbox": {
            "south": BBOX_SOUTH,
            "west": BBOX_WEST,
            "north": BBOX_NORTH,
            "east": BBOX_EAST,
        },
        "overpass_endpoint": source_endpoint,
        "osm_count": osm_shops_count,
        "landmarks_fused_count": landmark_pois_added,
        "total_count": len(shops),
        "items": shops,
    }

    with open(DATA_DIR / "shops.json", "w", encoding="utf-8") as f:
        json.dump(shops_payload, f, indent=2, ensure_ascii=False)
        f.write("\n")

    # 3. Build enriched data/building_dna.json
    dna_out: dict[str, dict[str, Any]] = {}

    # 3a. Preserve the 5 seeded entries verbatim
    for sid in SEEDED_DNA_IDS:
        if sid in existing_dna:
            dna_out[sid] = dict(existing_dna[sid])

    # 3b. Add all OSM & Landmark matched buildings
    osm_dna_added = 0
    for b_idx, (_score, _dist, info) in sorted(
        osm_building_candidates.items(), key=lambda kv: -kv[1][0]
    ):
        sid = str(b_idx)
        if sid in dna_out:
            continue
        b = buildings[b_idx]
        if len(b.get("p") or []) < 3:
            continue
        cx, cy = float(b["c"][0]), float(b["c"][1])
        mr_y = main_road_y_at(main_road, cx)
        zone = corridor_zone(cx, cy, float(b.get("d", 100.0)), mr_y)
        dna_out[sid] = style_dna_for_category(
            b_idx=b_idx,
            b=b,
            name=info["name"],
            group=info["group"],
            sub=info["sub"],
            zone=zone,
            osm_levels=info["levels"],
            osm_roof_shape=info["roof_shape"],
        )
        osm_dna_added += 1

    # 3c. Fuse verified buildings from data/buildings_overrides.json
    overrides_dna_added = 0
    for idx_str, ov in overrides_data.items():
        if not idx_str.isdigit() or idx_str in dna_out:
            continue
        b_idx = int(idx_str)
        if b_idx >= len(buildings) or len(buildings[b_idx].get("p") or []) < 3:
            continue
        b = buildings[b_idx]
        cx, cy = float(b["c"][0]), float(b["c"][1])
        mr_y = main_road_y_at(main_road, cx)
        zone = corridor_zone(cx, cy, float(b.get("d", 100.0)), mr_y)

        note = str(ov.get("note", "")).strip()
        is_shop = bool(ov.get("shops", False))
        ov_floors = ov.get("floors")
        ov_roof = ov.get("roof")
        roof_type = "tin" if ov_roof == "tin" else "rcc"

        if "hatigarh" in note.lower():
            label = "Hatigarh Chariali Commercial Block" if is_shop else "Hatigarh Chariali Residence"
        elif "apartment" in note.lower():
            label = "Mother Teresa Rd Apartment Block"
        elif "gatehouse" in note.lower():
            label = "Apartment Compound Gatehouse"
        elif is_shop:
            label = "Mother Teresa Rd Shopfront Block"
        else:
            label = "Geetanagar Surveyed Residence"

        base_dna = style_dna_for_category(
            b_idx=b_idx,
            b=b,
            name=label,
            group="shop" if is_shop else "building",
            sub="general" if is_shop else ("assam_house" if roof_type == "tin" else "apartments"),
            zone=zone,
            osm_levels=int(ov_floors) if ov_floors is not None else None,
            osm_roof_shape="gabled" if roof_type == "tin" else None,
        )
        wall_hex = sanitize_hex(ov.get("wall"))
        trim_hex = sanitize_hex(ov.get("trim"))
        if wall_hex:
            base_dna["wall_color"] = wall_hex
        if trim_hex:
            base_dna["trim_color"] = trim_hex
        if not is_shop:
            base_dna.pop("signboard_color", None)
        dna_out[idx_str] = base_dna
        overrides_dna_added += 1

    # 3d. Enrich corridor-anchored Guwahati buildings across all urban archetypes
    corridor_quotas = {
        "zoo_road_plaza": 40,
        "mother_teresa_bazaar": 40,
        "hospital_zone": 16,
        "narikalbari_apartments": 18,
        "narikalbari_assam": 24,
        "geetanagar_apartments": 20,
        "geetanagar_assam": 28,
    }
    corridor_buckets: dict[str, list[tuple[float, int]]] = {k: [] for k in corridor_quotas}

    for b_idx, b in enumerate(buildings):
        sid = str(b_idx)
        if sid in dna_out:
            continue
        if len(b.get("p") or []) < 3:
            continue
        area = float(b.get("a", 0.0))
        if area < 42.0:
            continue
        cx, cy = float(b["c"][0]), float(b["c"][1])
        d_main = float(b.get("d", 999.0))
        mr_y = main_road_y_at(main_road, cx)
        zone = corridor_zone(cx, cy, d_main, mr_y)

        if zone == "zoo_road_plaza":
            prom = area + (120.0 if b.get("k") == 3 else 0.0)
            corridor_buckets["zoo_road_plaza"].append((prom, b_idx))
        elif zone == "mother_teresa_bazaar":
            prom = (250.0 - min(d_main, 60.0) * 3.0) + area * 0.5
            corridor_buckets["mother_teresa_bazaar"].append((prom, b_idx))
        elif zone == "hospital_zone":
            prom = area * 0.8 + (80.0 if d_main < 40 else 0.0)
            corridor_buckets["hospital_zone"].append((prom, b_idx))
        elif zone == "narikalbari_residential":
            if area >= 150.0:
                corridor_buckets["narikalbari_apartments"].append((area + det_hash(f"na:{b_idx}") * 80.0, b_idx))
            elif area <= 115.0:
                corridor_buckets["narikalbari_assam"].append((det_hash(f"nt:{b_idx}") * 100.0 + area * 0.3, b_idx))
        else:
            if area >= 150.0:
                corridor_buckets["geetanagar_apartments"].append((area + det_hash(f"ga:{b_idx}") * 80.0, b_idx))
            elif area <= 115.0:
                corridor_buckets["geetanagar_assam"].append((det_hash(f"gt:{b_idx}") * 100.0 + area * 0.3, b_idx))

    corridor_added = 0
    zone_counters: dict[str, int] = {}

    for bucket_name, quota in corridor_quotas.items():
        candidates = sorted(corridor_buckets[bucket_name], key=lambda item: -item[0])
        picked_coords: list[tuple[float, float]] = []
        count = 0
        for _prom, b_idx in candidates:
            if count >= quota:
                break
            b = buildings[b_idx]
            cx, cy = float(b["c"][0]), float(b["c"][1])
            min_spacing = 26.0 if bucket_name in ("zoo_road_plaza", "mother_teresa_bazaar") else 38.0
            if any(math.hypot(cx - px, cy - py) < min_spacing for px, py in picked_coords):
                continue
            picked_coords.append((cx, cy))
            zone_counters[bucket_name] = zone_counters.get(bucket_name, 0) + 1
            num = zone_counters[bucket_name]
            area = float(b.get("a", 80.0))

            if bucket_name == "zoo_road_plaza":
                label = (
                    f"RG Baruah Rd Commercial Plaza #{num}"
                    if area >= 220
                    else f"Zoo Road Showroom Block #{num}"
                )
                grp, sub, zone = "shop", "commercial", "zoo_road_plaza"
            elif bucket_name == "mother_teresa_bazaar":
                label = f"Mother Teresa Rd Bazaar Block #{num}"
                grp, sub, zone = "shop", "general", "mother_teresa_bazaar"
            elif bucket_name == "hospital_zone":
                label = (
                    f"KGMT Medical Complex Block #{num}"
                    if area >= 180
                    else f"Hospital Rd Clinic & Pharmacy #{num}"
                )
                grp, sub, zone = "healthcare", "clinic", "hospital_zone"
            elif bucket_name == "narikalbari_apartments":
                label = f"Narikalbari Residency #{num}"
                grp, sub, zone = "building", "apartments", "narikalbari_residential"
            elif bucket_name == "narikalbari_assam":
                label = f"Narikalbari Assam-Type House #{num}"
                grp, sub, zone = "building", "assam_house", "narikalbari_residential"
            elif bucket_name == "geetanagar_apartments":
                label = f"Geetanagar Apartment #{num}"
                grp, sub, zone = "building", "apartments", "geetanagar_residential"
            else:
                label = f"Geetanagar Assam-Type House #{num}"
                grp, sub, zone = "building", "assam_house", "geetanagar_residential"

            dna_out[str(b_idx)] = style_dna_for_category(
                b_idx=b_idx,
                b=b,
                name=label,
                group=grp,
                sub=sub,
                zone=zone,
            )
            count += 1
            corridor_added += 1

    # Strict schema validation before writing
    validated_dna: dict[str, dict[str, Any]] = {}
    for sid in sorted(dna_out.keys(), key=lambda s: int(s)):
        entry = dna_out[sid]
        clean = {k: v for k, v in entry.items() if k in ALLOWED_DNA_FIELDS and v is not None}
        assert isinstance(int(sid), int)
        if "floors" in clean:
            clean["floors"] = max(1, min(8, int(clean["floors"])))
        if "roof_type" in clean:
            assert clean["roof_type"] in ("rcc", "tin")
        for color_key in ("wall_color", "trim_color", "signboard_color"):
            if color_key in clean:
                assert sanitize_hex(clean[color_key]) is not None, f"Bad hex in {sid}.{color_key}"
        validated_dna[sid] = clean

    with open(DATA_DIR / "building_dna.json", "w", encoding="utf-8") as f:
        json.dump(validated_dna, f, indent=2, ensure_ascii=False)
        f.write("\n")

    rcc_count = sum(1 for v in validated_dna.values() if v.get("roof_type") == "rcc")
    tin_count = sum(1 for v in validated_dna.values() if v.get("roof_type") == "tin")
    cw_count = sum(1 for v in validated_dna.values() if v.get("curtain_wall"))
    balc_count = sum(1 for v in validated_dna.values() if v.get("balconies"))
    sign_count = sum(1 for v in validated_dna.values() if v.get("signboard_color"))

    print("=== Enrichment Summary ===")
    print(f"Overpass endpoint: {source_endpoint}")
    print(f"OSM shops/POIs extracted: {osm_shops_count}")
    print(f"Landmarks fused into shops.json: {landmark_pois_added}")
    print(f"Total entries in data/shops.json: {len(shops)}")
    print(
        f"Total buildings in data/building_dna.json: {len(validated_dna)} "
        f"(seeded={len(SEEDED_DNA_IDS)}, osm/landmarks={osm_dna_added}, "
        f"overrides={overrides_dna_added}, corridor={corridor_added})"
    )
    print(
        f"DNA breakdown: rcc={rcc_count}, tin={tin_count}, "
        f"curtain_wall={cw_count}, balconies={balc_count}, signboards={sign_count}"
    )


if __name__ == "__main__":
    main()
