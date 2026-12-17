#!/usr/bin/env python3
"""
Step 1 of the Geetanagar-Narikalbari-Zoo Road Capture-to-Parametric-BIM Pipeline.
Extracts GPS-tagged keyframes from a 4K phone or 360-degree scooter/walk video
and writes a normalized manifest (frames_manifest.json) in local Geetanagar meters.

Usage:
  python3 1_extract_frames.py --video sunday_ride.mp4 --gpx ride_track.gpx --out capture_work/ --fps 2
"""

import argparse
import json
import math
import subprocess
import xml.etree.ElementTree as ET
from pathlib import Path

ORIGIN_LAT = 26.1735
ORIGIN_LON = 91.7900


def to_local(lat: float, lon: float):
    return ((lon - ORIGIN_LON) * 99910.0, (lat - ORIGIN_LAT) * 110800.0)


def parse_gpx(gpx_path: Path):
    tree = ET.parse(gpx_path)
    root = tree.getroot()
    pts = []
    for trkpt in root.iter():
        if trkpt.tag.endswith("trkpt"):
            lat = float(trkpt.attrib["lat"])
            lon = float(trkpt.attrib["lon"])
            x, y = to_local(lat, lon)
            pts.append((x, y, lat, lon))
    return pts


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--video", required=True, help="Input 4K/360 MP4 video")
    ap.add_argument("--gpx", required=False, help="Optional GPX track for coarse prior alignment")
    ap.add_argument("--out", required=True, help="Output working directory")
    ap.add_argument("--fps", type=float, default=2.0, help="Keyframe extraction rate (default 2 fps)")
    args = ap.parse_args()

    out_dir = Path(args.out)
    frames_dir = out_dir / "frames"
    frames_dir.mkdir(parents=True, exist_ok=True)

    cmd = [
        "ffmpeg", "-y", "-i", args.video,
        "-vf", f"fps={args.fps},scale=1920:-2",
        "-q:v", "2",
        str(frames_dir / "frame_%06d.jpg"),
    ]
    print("Extracting keyframes:", " ".join(cmd))
    subprocess.run(cmd, check=True)

    frames = sorted(frames_dir.glob("frame_*.jpg"))
    gpx_pts = parse_gpx(Path(args.gpx)) if args.gpx else []

    manifest = []
    for idx, fp in enumerate(frames):
        entry = {"index": idx, "file": str(fp.relative_to(out_dir)), "t_sec": idx / args.fps}
        if gpx_pts:
            gi = min(len(gpx_pts) - 1, int(idx / max(1, len(frames) - 1) * (len(gpx_pts) - 1)))
            x, y, lat, lon = gpx_pts[gi]
            entry["gps_prior_local"] = [round(x, 2), round(y, 2)]
            entry["gps_latlon"] = [lat, lon]
        manifest.append(entry)

    out_json = out_dir / "frames_manifest.json"
    with open(out_json, "w") as f:
        json.dump({"origin": [ORIGIN_LAT, ORIGIN_LON], "fps": args.fps, "frames": manifest}, f, indent=2)
    print(f"Wrote {len(manifest)} keyframes to {out_json}")


if __name__ == "__main__":
    main()
