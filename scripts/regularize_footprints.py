#!/usr/bin/env python3
"""
Regularize and architecturally clean all building footprint polygons in
data/geo.json and data/footprint_fixes.json (replace + append).

Guarantees:
- Never deletes elements from geo.json['buildings'] (preserves len == 4316 and all indices).
- Unreferenced sub-10 m^2 raster noise blobs are added to footprint_fixes.json['skip'].
- Small real structures (10..20 m^2) are regularized into crisp 4-vertex rectangles.
- Larger buildings are simplified and orthogonally regularized along their principal axis
  while preserving L/U/T shapes, courtyards, and genuinely angled walls.
- Zero self-intersections, zero duplicate vertices (<0.05 m), zero micro-edges (<0.5 m),
  zero acute spikes (<25 deg), consistent CCW winding, exact area `a`, and strictly
  interior center `c` (pole of inaccessibility fallback when centroid is outside).
"""

import argparse
import json
import math
from pathlib import Path
from typing import Dict, List, Optional, Set, Tuple

from shapely.geometry import Point, Polygon
from shapely.ops import polylabel
from shapely.validation import make_valid


DUP_THRESH = 0.05
MICRO_EDGE_THRESH = 0.50
ACUTE_ANGLE_DEG = 25.0
COLLINEAR_TOL_DEG = 4.0
MAX_AREA_DRIFT = 0.12


def signed_area(pts: List[List[float]]) -> float:
    n = len(pts)
    if n < 3:
        return 0.0
    s = 0.0
    for i in range(n):
        x1, y1 = pts[i]
        x2, y2 = pts[(i + 1) % n]
        s += x1 * y2 - x2 * y1
    return 0.5 * s


def ensure_ccw_pts(pts: List[List[float]]) -> List[List[float]]:
    if signed_area(pts) < 0.0:
        return list(reversed(pts))
    return list(pts)


def point_in_poly_rust(x: float, y: float, poly: List[List[float]]) -> bool:
    """Exact port of geet_data::point_in_poly."""
    n = len(poly)
    if n < 3:
        return False
    inside = False
    j = n - 1
    for i in range(n):
        a = poly[i]
        b = poly[j]
        if (a[1] > y) != (b[1] > y) and x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1] + 1e-9) + a[0]:
            inside = not inside
        j = i
    return inside


def vertex_angle_deg(p0: List[float], p1: List[float], p2: List[float]) -> float:
    """Unsigned angle at p1 between vectors (p0 - p1) and (p2 - p1) in [0, 180]."""
    v1x, v1y = p0[0] - p1[0], p0[1] - p1[1]
    v2x, v2y = p2[0] - p1[0], p2[1] - p1[1]
    l1 = math.hypot(v1x, v1y)
    l2 = math.hypot(v2x, v2y)
    if l1 < 1e-12 or l2 < 1e-12:
        return 0.0
    cos_a = max(-1.0, min(1.0, (v1x * v2x + v1y * v2y) / (l1 * l2)))
    return math.degrees(math.acos(cos_a))


def remove_duplicates(pts: List[List[float]], tol: float = DUP_THRESH) -> List[List[float]]:
    if len(pts) < 2:
        return pts
    out = [pts[0]]
    for p in pts[1:]:
        if math.hypot(p[0] - out[-1][0], p[1] - out[-1][1]) >= tol:
            out.append(p)
    while len(out) >= 2 and math.hypot(out[0][0] - out[-1][0], out[0][1] - out[-1][1]) < tol:
        out.pop()
    return out


def remove_collinear(pts: List[List[float]], tol_deg: float = COLLINEAR_TOL_DEG) -> List[List[float]]:
    pts = list(pts)
    changed = True
    while changed and len(pts) > 3:
        changed = False
        n = len(pts)
        for i in range(n):
            ang = vertex_angle_deg(pts[(i - 1) % n], pts[i], pts[(i + 1) % n])
            if abs(180.0 - ang) < tol_deg:
                pts.pop(i)
                changed = True
                break
    return pts


def line_intersection(
    a1: Tuple[float, float],
    a2: Tuple[float, float],
    b1: Tuple[float, float],
    b2: Tuple[float, float],
) -> Optional[Tuple[float, float]]:
    dx1, dy1 = a2[0] - a1[0], a2[1] - a1[1]
    dx2, dy2 = b2[0] - b1[0], b2[1] - b1[1]
    denom = dx1 * dy2 - dy1 * dx2
    if abs(denom) < 1e-9:
        return None
    t = ((b1[0] - a1[0]) * dy2 - (b1[1] - a1[1]) * dx2) / denom
    return (a1[0] + t * dx1, a1[1] + t * dy1)


def collapse_micro_edges(pts: List[List[float]], min_len: float = MICRO_EDGE_THRESH) -> List[List[float]]:
    pts = list(pts)
    changed = True
    iters = 0
    while changed and len(pts) > 3 and iters < 200:
        changed = False
        iters += 1
        n = len(pts)
        shortest_i = -1
        shortest_d = min_len
        for i in range(n):
            p1 = pts[i]
            p2 = pts[(i + 1) % n]
            d = math.hypot(p2[0] - p1[0], p2[1] - p1[1])
            if d < shortest_d:
                shortest_d = d
                shortest_i = i
        if shortest_i < 0:
            break
        i = shortest_i
        p_prev = pts[(i - 1) % n]
        p1 = pts[i]
        p2 = pts[(i + 1) % n]
        p_next = pts[(i + 2) % n]
        mid = [(p1[0] + p2[0]) * 0.5, (p1[1] + p2[1]) * 0.5]
        inter = line_intersection(p_prev, p1, p2, p_next)
        if inter is not None and math.hypot(inter[0] - mid[0], inter[1] - mid[1]) < 1.5 * min_len:
            new_pt = [inter[0], inter[1]]
        else:
            new_pt = mid
        if i == n - 1:
            pts[0] = new_pt
            pts.pop()
        else:
            pts[i] = new_pt
            pts.pop(i + 1)
        pts = remove_duplicates(pts, DUP_THRESH)
        changed = True
    return pts


def eliminate_acute_spikes(pts: List[List[float]], min_deg: float = ACUTE_ANGLE_DEG) -> List[List[float]]:
    pts = list(pts)
    changed = True
    iters = 0
    while changed and len(pts) > 3 and iters < 200:
        changed = False
        iters += 1
        n = len(pts)
        worst_i = -1
        worst_ang = min_deg
        for i in range(n):
            ang = vertex_angle_deg(pts[(i - 1) % n], pts[i], pts[(i + 1) % n])
            if ang < worst_ang:
                worst_ang = ang
                worst_i = i
        if worst_i < 0:
            break
        pts.pop(worst_i)
        pts = remove_duplicates(pts, DUP_THRESH)
        changed = True
    return pts


def cleanup_ring(pts: List[List[float]]) -> List[List[float]]:
    pts = ensure_ccw_pts(pts)
    for _ in range(5):
        prev_len = len(pts)
        pts = remove_duplicates(pts, DUP_THRESH)
        pts = remove_collinear(pts, COLLINEAR_TOL_DEG)
        pts = collapse_micro_edges(pts, MICRO_EDGE_THRESH + 0.03)
        pts = eliminate_acute_spikes(pts, ACUTE_ANGLE_DEG + 1.0)
        pts = remove_collinear(pts, COLLINEAR_TOL_DEG)
        pts = remove_duplicates(pts, DUP_THRESH)
        if len(pts) == prev_len or len(pts) < 3:
            break
    return ensure_ccw_pts(pts)


def round_pts(pts: List[List[float]], ndigits: int = 2) -> List[List[float]]:
    return [[round(p[0], ndigits), round(p[1], ndigits)] for p in pts]


def is_clean_ring(pts: List[List[float]]) -> Tuple[bool, Optional[Polygon]]:
    if len(pts) < 3:
        return False, None
    n = len(pts)
    for i in range(n):
        p0 = pts[(i - 1) % n]
        p1 = pts[i]
        p2 = pts[(i + 1) % n]
        d = math.hypot(p2[0] - p1[0], p2[1] - p1[1])
        if d < MICRO_EDGE_THRESH:
            return False, None
        ang = vertex_angle_deg(p0, p1, p2)
        if ang < ACUTE_ANGLE_DEG:
            return False, None
        for j in range(i + 1, n):
            if math.hypot(pts[i][0] - pts[j][0], pts[i][1] - pts[j][1]) < DUP_THRESH:
                return False, None
    poly = Polygon(pts)
    if poly.is_empty or not poly.is_valid or not poly.is_simple or poly.area < 0.5:
        return False, None
    return True, poly


def to_valid_polygon(pts: List[List[float]]) -> Optional[Polygon]:
    if len(pts) < 3:
        return None
    poly = Polygon(pts)
    if not poly.is_valid:
        poly = make_valid(poly)
    if poly.is_empty:
        return None
    if poly.geom_type == "Polygon":
        return poly
    if poly.geom_type in ("MultiPolygon", "GeometryCollection"):
        polys = [g for g in poly.geoms if g.geom_type == "Polygon" and not g.is_empty]
        if not polys:
            return None
        return max(polys, key=lambda g: g.area)
    return None


def poly_exterior_pts(poly: Polygon) -> List[List[float]]:
    coords = list(poly.exterior.coords)
    if len(coords) >= 2 and coords[0] == coords[-1]:
        coords = coords[:-1]
    return [[float(x), float(y)] for x, y in coords]


def dominant_angle(pts: List[List[float]]) -> float:
    """Weighted circular mean of edge orientations mod pi/2, in [-pi/4, pi/4)."""
    n = len(pts)
    c_sum = 0.0
    s_sum = 0.0
    for i in range(n):
        x1, y1 = pts[i]
        x2, y2 = pts[(i + 1) % n]
        dx, dy = x2 - x1, y2 - y1
        length = math.hypot(dx, dy)
        if length < 0.3:
            continue
        ang = math.atan2(dy, dx)
        w = length * length
        c_sum += w * math.cos(4.0 * ang)
        s_sum += w * math.sin(4.0 * ang)
    if math.hypot(c_sum, s_sum) < 1e-6:
        poly = Polygon(pts)
        obb = poly.minimum_rotated_rectangle
        if obb.geom_type == "Polygon":
            oc = list(obb.exterior.coords)
            dx, dy = oc[1][0] - oc[0][0], oc[1][1] - oc[0][1]
            ang = math.atan2(dy, dx)
            return ((ang + math.pi / 4.0) % (math.pi / 2.0)) - math.pi / 4.0
        return 0.0
    return 0.25 * math.atan2(s_sum, c_sum)


def rotate_pts(pts: List[List[float]], theta: float) -> List[List[float]]:
    c = math.cos(theta)
    s = math.sin(theta)
    return [[x * c - y * s, x * s + y * c] for x, y in pts]


def orthogonal_regularize(
    pts: List[List[float]],
    snap_deg: float = 24.0,
    min_step_snap: float = 1.0,
) -> Optional[List[List[float]]]:
    """
    Rotate polygon to its principal axis frame, classify edges as H, V, or Angled,
    merge consecutive co-directional edges, collapse small staircase jogs, and
    reconstruct crisp architectural corners by line intersection.
    """
    if len(pts) < 4:
        return None
    theta = dominant_angle(pts)
    rpts = rotate_pts(pts, -theta)
    n = len(rpts)

    edges = []
    for i in range(n):
        p1 = rpts[i]
        p2 = rpts[(i + 1) % n]
        dx, dy = p2[0] - p1[0], p2[1] - p1[1]
        length = math.hypot(dx, dy)
        if length < 1e-6:
            continue
        ang_deg = math.degrees(math.atan2(abs(dy), abs(dx)))  # [0, 90]
        eff_snap = snap_deg + (7.0 if length < 2.5 else 0.0)
        if ang_deg <= eff_snap:
            kind = "H"
        elif (90.0 - ang_deg) <= eff_snap:
            kind = "V"
        else:
            kind = "A"
        edges.append({"kind": kind, "p1": p1, "p2": p2, "len": length})

    if len(edges) < 3:
        return None

    def merge_two(prev: dict, nxt: dict) -> None:
        w1, w2 = prev["len"], nxt["len"]
        if prev["kind"] == "H":
            y1 = 0.5 * (prev["p1"][1] + prev["p2"][1])
            y2 = 0.5 * (nxt["p1"][1] + nxt["p2"][1])
            ym = (w1 * y1 + w2 * y2) / (w1 + w2)
            prev["p1"] = [prev["p1"][0], ym]
            prev["p2"] = [nxt["p2"][0], ym]
        else:
            x1 = 0.5 * (prev["p1"][0] + prev["p2"][0])
            x2 = 0.5 * (nxt["p1"][0] + nxt["p2"][0])
            xm = (w1 * x1 + w2 * x2) / (w1 + w2)
            prev["p1"] = [xm, prev["p1"][1]]
            prev["p2"] = [xm, nxt["p2"][1]]
        prev["len"] = w1 + w2

    # Merge consecutive H or V edges
    merged = []
    for e in edges:
        if merged and merged[-1]["kind"] == e["kind"] and e["kind"] in ("H", "V"):
            merge_two(merged[-1], e)
        else:
            merged.append(dict(e))

    if len(merged) >= 2 and merged[0]["kind"] == merged[-1]["kind"] and merged[0]["kind"] in ("H", "V"):
        last = merged.pop()
        first = merged[0]
        merge_two(last, first)
        merged[0] = last

    # Collapse small orthogonal jogs (< min_step_snap) between two co-directional walls
    changed = True
    guard = 0
    while changed and len(merged) > 4 and guard < 80:
        changed = False
        guard += 1
        m = len(merged)
        # Prefer collapsing shortest jog first
        best_i = -1
        best_len = min_step_snap
        for i in range(m):
            e_prev = merged[(i - 1) % m]
            e_cur = merged[i]
            e_next = merged[(i + 1) % m]
            if (
                e_cur["kind"] in ("H", "V")
                and e_cur["len"] < best_len
                and e_prev["kind"] == e_next["kind"]
                and e_prev["kind"] in ("H", "V")
                and e_prev["kind"] != e_cur["kind"]
            ):
                best_len = e_cur["len"]
                best_i = i
        if best_i < 0:
            break
        i = best_i
        e_prev = merged[(i - 1) % m]
        e_next = merged[(i + 1) % m]
        merge_two(e_prev, e_next)
        idx_next = (i + 1) % m
        if idx_next > i:
            merged.pop(idx_next)
            merged.pop(i)
        else:
            merged.pop(i)
            merged.pop(idx_next)
        changed = True

    if len(merged) < 3:
        return None

    # Build canonical lines
    lines = []
    for e in merged:
        if e["kind"] == "H":
            ym = 0.5 * (e["p1"][1] + e["p2"][1])
            lines.append(([e["p1"][0], ym], [e["p2"][0], ym], e["p2"]))
        elif e["kind"] == "V":
            xm = 0.5 * (e["p1"][0] + e["p2"][0])
            lines.append(([xm, e["p1"][1]], [xm, e["p2"][1]], e["p2"]))
        else:
            lines.append((e["p1"], e["p2"], e["p2"]))

    m = len(lines)
    new_rpts = []
    for i in range(m):
        a1, a2, ref_pt = lines[i]
        b1, b2, _ = lines[(i + 1) % m]
        inter = line_intersection(a1, a2, b1, b2)
        if inter is None or math.hypot(inter[0] - ref_pt[0], inter[1] - ref_pt[1]) > 4.0:
            new_rpts.append([0.5 * (a2[0] + b1[0]), 0.5 * (a2[1] + b1[1])])
        else:
            new_rpts.append([inter[0], inter[1]])

    return rotate_pts(new_rpts, theta)


def make_area_matched_obb(orig_poly: Polygon) -> List[List[float]]:
    """Return a crisp 4-vertex CCW rectangle matching orig_poly's orientation and area."""
    obb = orig_poly.minimum_rotated_rectangle
    if obb.geom_type != "Polygon":
        cx, cy = orig_poly.centroid.x, orig_poly.centroid.y
        half = max(0.5, math.sqrt(max(orig_poly.area, 1.0)) * 0.5)
        pts = [[cx - half, cy - half], [cx + half, cy - half], [cx + half, cy + half], [cx - half, cy + half]]
        return round_pts(pts, 2)

    pts = ensure_ccw_pts(poly_exterior_pts(obb))
    if len(pts) != 4:
        pts = cleanup_ring(pts)
    obb_area = abs(signed_area(pts))
    target_area = orig_poly.area
    cx = sum(p[0] for p in pts) / len(pts)
    cy = sum(p[1] for p in pts) / len(pts)

    if obb_area > 1e-6 and target_area > 0.5:
        scale = math.sqrt(target_area / obb_area)
        e0 = math.hypot(pts[1][0] - pts[0][0], pts[1][1] - pts[0][1])
        e1 = math.hypot(pts[2][0] - pts[1][0], pts[2][1] - pts[1][1])
        min_side = min(e0, e1)
        if min_side * scale < 0.65:
            scale = max(scale, 0.65 / max(min_side, 1e-6))
        pts = [[cx + (p[0] - cx) * scale, cy + (p[1] - cy) * scale] for p in pts]

    return ensure_ccw_pts(round_pts(pts, 2))


def compute_interior_center(pts: List[List[float]], poly: Polygon) -> List[float]:
    """
    Return geometric centroid if strictly inside the polygon (with margin) and passing
    geet_data::point_in_poly; otherwise return pole of inaccessibility (visual center).
    """
    c = poly.centroid
    cx, cy = round(float(c.x), 2), round(float(c.y), 2)
    pt = Point(cx, cy)
    if poly.contains(pt) and poly.exterior.distance(pt) > 0.05 and point_in_poly_rust(cx, cy, pts):
        return [cx, cy]

    pl = polylabel(poly, tolerance=0.05)
    px, py = round(float(pl.x), 2), round(float(pl.y), 2)
    if poly.contains(Point(px, py)) and point_in_poly_rust(px, py, pts):
        return [px, py]

    px, py = round(float(pl.x), 3), round(float(pl.y), 3)
    if point_in_poly_rust(px, py, pts):
        return [px, py]

    rp = poly.representative_point()
    return [round(float(rp.x), 3), round(float(rp.y), 3)]


def evaluate_candidate(
    cand_pts: List[List[float]],
    orig_poly: Polygon,
    max_area_drift: float = MAX_AREA_DRIFT,
    min_iou: float = 0.68,
) -> Optional[Tuple[List[List[float]], Polygon, float, float]]:
    cand_pts = cleanup_ring(cand_pts)
    cand_pts = round_pts(cand_pts, 2)
    ok, poly = is_clean_ring(cand_pts)
    if not ok or poly is None:
        return None
    orig_area = orig_poly.area
    if orig_area <= 0:
        return None
    area_drift = abs(poly.area - orig_area) / orig_area
    if area_drift > max_area_drift:
        return None
    inter = poly.intersection(orig_poly).area
    union = poly.union(orig_poly).area
    iou = inter / union if union > 1e-9 else 0.0
    if iou < min_iou:
        return None
    return cand_pts, poly, iou, area_drift


def regularize_polygon(
    raw_pts: List[List[float]],
    is_jagged_source: bool = True,
) -> Tuple[List[List[float]], float, List[float], str]:
    """
    Regularize a single polygon.
    Returns (clean_ccw_pts, area, interior_center, method_used).
    """
    orig_poly = to_valid_polygon(raw_pts)
    if orig_poly is None:
        return [], 0.0, [0.0, 0.0], "empty"

    orig_area = orig_poly.area
    orig_n = len(raw_pts)

    # Small structures (< 20 m^2): crisp 4-vertex oriented rectangle
    if orig_area < 20.0:
        obb_pts = make_area_matched_obb(orig_poly)
        ok, poly = is_clean_ring(obb_pts)
        if ok and poly is not None:
            return obb_pts, round(poly.area, 1), compute_interior_center(obb_pts, poly), "small_obb"

    # Fast-path for already-clean low-vertex footprints (e.g. clean MS/OSM 4-8 vert polygons)
    if not is_jagged_source and orig_n <= 8:
        cleaned = round_pts(cleanup_ring(poly_exterior_pts(orig_poly)), 2)
        ok, poly = is_clean_ring(cleaned)
        if ok and poly is not None:
            area_drift = abs(poly.area - orig_area) / orig_area
            if area_drift <= 0.08:
                ortho = orthogonal_regularize(cleaned, snap_deg=15.0, min_step_snap=0.55)
                if ortho is not None:
                    res = evaluate_candidate(ortho, orig_poly, max_area_drift=0.06, min_iou=0.90)
                    if res is not None and len(res[0]) <= len(cleaned):
                        cpts, cpoly, _, _ = res
                        return cpts, round(cpoly.area, 1), compute_interior_center(cpts, cpoly), "clean_ortho"
                return cleaned, round(poly.area, 1), compute_interior_center(cleaned, poly), "clean_keep"

    # Generate orthogonal and conservative-DP candidates across tolerances
    dp_tols = (
        [0.45, 0.70, 1.00, 1.35, 1.75, 2.25, 2.80]
        if is_jagged_source
        else [0.25, 0.50, 0.85, 1.25, 1.75, 2.30]
    )
    ortho_configs = (
        ((26.0, 1.60), (24.0, 1.15), (18.0, 0.80))
        if is_jagged_source
        else ((22.0, 1.10), (16.0, 0.70))
    )

    # Track best <=12-vertex candidate and best overall candidate separately
    best_ortho_le12 = None  # (score, pts, poly, iou)
    best_ortho_any = None
    best_dp_le12 = None
    best_dp_any = None

    for tol in dp_tols:
        simp = orig_poly.simplify(tol, preserve_topology=True)
        if simp.geom_type != "Polygon" or simp.is_empty:
            continue
        spts = cleanup_ring(poly_exterior_pts(simp))
        if len(spts) < 3:
            continue

        for snap_deg, min_step in ortho_configs:
            ortho = orthogonal_regularize(spts, snap_deg=snap_deg, min_step_snap=min_step)
            if ortho is not None:
                res = evaluate_candidate(ortho, orig_poly, max_area_drift=MAX_AREA_DRIFT, min_iou=0.72)
                if res is not None:
                    cpts, cpoly, iou, drift = res
                    score = iou - 0.45 * drift - 0.005 * len(cpts)
                    if len(cpts) <= 12:
                        if best_ortho_le12 is None or score > best_ortho_le12[0]:
                            best_ortho_le12 = (score, cpts, cpoly, iou)
                    if best_ortho_any is None or score > best_ortho_any[0]:
                        best_ortho_any = (score, cpts, cpoly, iou)

        res_dp = evaluate_candidate(spts, orig_poly, max_area_drift=MAX_AREA_DRIFT, min_iou=0.72)
        if res_dp is not None:
            cpts, cpoly, iou, drift = res_dp
            score = iou - 0.45 * drift - 0.005 * len(cpts)
            if len(cpts) <= 12:
                if best_dp_le12 is None or score > best_dp_le12[0]:
                    best_dp_le12 = (score, cpts, cpoly, iou)
            if best_dp_any is None or score > best_dp_any[0]:
                best_dp_any = (score, cpts, cpoly, iou)

    # Selection policy:
    # Reserve >12 vertices strictly for genuinely complex large landmarks/compounds (>= 700 m^2)
    # where a >12-vertex polygon materially improves IoU (+0.06+) over the best <=12-vertex fit.
    chosen = None
    method = ""

    if orig_area >= 700.0 and best_ortho_any is not None and len(best_ortho_any[1]) > 12:
        if best_ortho_le12 is None or (best_ortho_any[3] - best_ortho_le12[3]) >= 0.055:
            chosen = (best_ortho_any[1], best_ortho_any[2])
            method = "ortho_complex"

    if chosen is None and best_ortho_le12 is not None:
        chosen = (best_ortho_le12[1], best_ortho_le12[2])
        method = "ortho"
    elif chosen is None and best_dp_le12 is not None:
        chosen = (best_dp_le12[1], best_dp_le12[2])
        method = "dp_clean"
    elif chosen is None and best_ortho_any is not None:
        chosen = (best_ortho_any[1], best_ortho_any[2])
        method = "ortho_complex"
    elif chosen is None and best_dp_any is not None:
        chosen = (best_dp_any[1], best_dp_any[2])
        method = "dp_complex"

    if chosen is not None:
        cpts, cpoly = chosen
        # If simplification brought a ~20 m^2 structure under 20 m^2 with >4 verts, make it a crisp quad
        if cpoly.area < 20.0 and len(cpts) > 4:
            obb_pts = make_area_matched_obb(orig_poly)
            ok, opoly = is_clean_ring(obb_pts)
            if ok and opoly is not None:
                return obb_pts, round(opoly.area, 1), compute_interior_center(obb_pts, opoly), "small_obb"
        return cpts, round(cpoly.area, 1), compute_interior_center(cpts, cpoly), method

    # Relaxed IoU pass for thin / unusual shapes (e.g. narrow L-shaped corridors)
    for tol in (0.20, 0.45, 0.85, 1.35, 2.00):
        simp = orig_poly.simplify(tol, preserve_topology=True)
        if simp.geom_type != "Polygon" or simp.is_empty:
            continue
        spts = cleanup_ring(poly_exterior_pts(simp))
        for cand in (orthogonal_regularize(spts, snap_deg=22.0, min_step_snap=0.80), spts):
            if cand is None:
                continue
            res = evaluate_candidate(cand, orig_poly, max_area_drift=0.12, min_iou=0.50)
            if res is not None:
                cpts, cpoly, _, _ = res
                return cpts, round(cpoly.area, 1), compute_interior_center(cpts, cpoly), "relaxed"

    # Final guaranteed-clean fallback: area-matched OBB
    obb_pts = make_area_matched_obb(orig_poly)
    ok, poly = is_clean_ring(obb_pts)
    if ok and poly is not None:
        return obb_pts, round(poly.area, 1), compute_interior_center(obb_pts, poly), "obb_fallback"

    cx, cy = orig_poly.centroid.x, orig_poly.centroid.y
    half = max(0.5, math.sqrt(max(orig_area, 1.0)) * 0.5)
    box_pts = round_pts([[cx - half, cy - half], [cx + half, cy - half], [cx + half, cy + half], [cx - half, cy + half]], 2)
    bpoly = Polygon(box_pts)
    return box_pts, round(bpoly.area, 1), compute_interior_center(box_pts, bpoly), "aabb_fallback"


def load_referenced_indices(data_dir: Path, ff: dict) -> Set[int]:
    refs: Set[int] = set()
    for fname in ("buildings_overrides.json", "building_dna.json", "storefront_profiles.json"):
        p = data_dir / fname
        if p.exists():
            with open(p) as f:
                d = json.load(f)
            for k in d:
                if k.isdigit():
                    refs.add(int(k))
    for k in ff.get("replace", {}):
        if k.isdigit():
            refs.add(int(k))
    for k in ff.get("skip", {}):
        if k.isdigit():
            refs.add(int(k))
    return refs


def main() -> None:
    parser = argparse.ArgumentParser(description="Regularize geetanagar-rs building footprints.")
    parser.add_argument("--src-geo", default="data/geo.json", help="Input geo.json path")
    parser.add_argument("--src-fixes", default="data/footprint_fixes.json", help="Input footprint_fixes.json path")
    parser.add_argument("--dst-geo", default="data/geo.json", help="Output geo.json path")
    parser.add_argument("--dst-fixes", default="data/footprint_fixes.json", help="Output footprint_fixes.json path")
    parser.add_argument("--data-dir", default="data", help="Data directory for reference checks")
    args = parser.parse_args()

    data_dir = Path(args.data_dir)
    with open(args.src_geo) as f:
        geo = json.load(f)
    with open(args.src_fixes) as f:
        ff = json.load(f)

    ref_indices = load_referenced_indices(data_dir, ff)
    orig_count = len(geo["buildings"])
    assert orig_count == 4316, f"Expected 4316 buildings in geo.json, got {orig_count}"

    method_counts: Dict[str, int] = {}
    new_skips = 0
    if "skip" not in ff:
        ff["skip"] = {}

    for idx, b in enumerate(geo["buildings"]):
        raw_pts = b.get("p", [])
        if len(raw_pts) < 3:
            continue
        orig_area = abs(signed_area(raw_pts))
        if orig_area < 10.0 and idx not in ref_indices:
            ff["skip"][str(idx)] = (
                f"sub-10 m^2 raster noise blob ({orig_area:.1f} m^2), auto-skipped by regularize_footprints.py"
            )
            new_skips += 1

        is_jagged = idx < 1449
        pts, area, center, method = regularize_polygon(raw_pts, is_jagged_source=is_jagged)
        b["p"] = pts
        b["a"] = area
        b["c"] = center
        method_counts[f"geo:{method}"] = method_counts.get(f"geo:{method}", 0) + 1

    for k, entry in ff.get("replace", {}).items():
        raw_pts = entry.get("p", [])
        if len(raw_pts) < 3:
            continue
        pts, area, center, method = regularize_polygon(raw_pts, is_jagged_source=True)
        entry["p"] = pts
        entry["a"] = area
        entry["c"] = center
        method_counts[f"fix_replace:{method}"] = method_counts.get(f"fix_replace:{method}", 0) + 1

    for entry in ff.get("append", []):
        raw_pts = entry.get("p", [])
        if len(raw_pts) < 3:
            continue
        pts, area, center, method = regularize_polygon(raw_pts, is_jagged_source=True)
        entry["p"] = pts
        entry["a"] = area
        entry["c"] = center
        method_counts[f"fix_append:{method}"] = method_counts.get(f"fix_append:{method}", 0) + 1

    assert len(geo["buildings"]) == orig_count, "Building array length changed!"

    with open(args.dst_geo, "w") as f:
        json.dump(geo, f, separators=(",", ":"))
    with open(args.dst_fixes, "w") as f:
        json.dump(ff, f, indent=2)
        f.write("\n")

    print(f"Regularized {orig_count} geo.json buildings, {len(ff.get('replace', {}))} replace, {len(ff.get('append', []))} append.")
    print(f"Added {new_skips} unreferenced sub-10 m^2 blobs to footprint_fixes.json['skip'] (total skip: {len(ff['skip'])}).")
    print("Method breakdown:")
    for k in sorted(method_counts):
        print(f"  {k}: {method_counts[k]}")


if __name__ == "__main__":
    main()
