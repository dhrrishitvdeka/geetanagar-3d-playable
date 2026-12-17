use crate::world_helpers::{main_normal, nearest_on_main, walkable};
use geet_data::{GeoData, Rng};
use geet_world::ColliderGrid;
use rustc_hash::{FxHashMap, FxHashSet};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

const STEP: f32 = 5.0;
const CELL: f32 = 10.0;
const WRONG_WAY_MULT: f32 = 1.4;
const LOS_STEP: f32 = 0.5; // <= 0.75m sampling for line-of-sight walkability

#[derive(Debug, Clone, Copy)]
pub struct PathNode {
    pub x: f32,
    pub y: f32,
    pub is_crossing: bool,
}

#[derive(Debug, Clone)]
pub struct NavNode {
    pub x: f32,
    pub y: f32,
    pub is_crossing: bool,
    pub alive: bool,
    pub adj: Vec<(usize, f32)>,
}

#[derive(Debug, Clone)]
pub struct NavGraph {
    pub nodes: Vec<NavNode>,
    grid: FxHashMap<(i32, i32), Vec<usize>>,
    pub main_component_size: usize,
    pub component_count: usize,
    pub lane_count: usize,
}

#[derive(Debug, Default)]
pub struct AStarScratch {
    g_score: Vec<f32>,
    parent: Vec<i32>,
    stamp: Vec<u32>,
    closed: Vec<u32>,
    cur_stamp: u32,
    heap: BinaryHeap<HeapItem>,
}

#[derive(Debug, Clone, Copy)]
struct HeapItem {
    f: f32,
    node: usize,
}

impl PartialEq for HeapItem {
    fn eq(&self, other: &Self) -> bool {
        self.f == other.f && self.node == other.node
    }
}
impl Eq for HeapItem {}
impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f
            .partial_cmp(&self.f)
            .unwrap_or(Ordering::Equal)
            .then_with(|| self.node.cmp(&other.node))
    }
}

impl AStarScratch {
    pub fn ensure_len(&mut self, n: usize) {
        if self.g_score.len() < n {
            self.g_score.resize(n, 0.0);
            self.parent.resize(n, -1);
            self.stamp.resize(n, 0);
            self.closed.resize(n, 0);
        }
    }
}

fn cell_key(x: f32, y: f32, cell_size: f32) -> (i32, i32) {
    ((x / cell_size).floor() as i32, (y / cell_size).floor() as i32)
}

fn evenly(pts: &[[f32; 2]], step: f32) -> Vec<[f32; 2]> {
    if pts.is_empty() {
        return Vec::new();
    }
    let mut out = vec![pts[0]];
    let mut carry = 0.0_f32;
    for i in 1..pts.len() {
        let a = pts[i - 1];
        let b = pts[i];
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        if len < 1e-6 {
            continue;
        }
        let mut d = step - carry;
        while d <= len {
            let t = d / len;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            d += step;
        }
        carry = len - (d - step);
    }
    let last = *pts.last().unwrap();
    let end = *out.last().unwrap();
    if (last[0] - end[0]).hypot(last[1] - end[1]) > 1.5 {
        out.push(last);
    } else if let Some(e) = out.last_mut() {
        *e = last;
    }
    out
}

fn polyline_normals(pts: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let n = pts.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![[0.0, 1.0]];
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let i0 = i.saturating_sub(1);
        let i1 = (i + 1).min(n - 1);
        let tx = pts[i1][0] - pts[i0][0];
        let ty = pts[i1][1] - pts[i0][1];
        let l = tx.hypot(ty).max(1e-6);
        out.push([-ty / l, tx / l]);
    }
    out
}

fn seg_intersect(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let r = (b[0] - a[0]) * (d[1] - c[1]) - (b[1] - a[1]) * (d[0] - c[0]);
    if r.abs() < 1e-9 {
        return false;
    }
    let t = ((c[0] - a[0]) * (d[1] - c[1]) - (c[1] - a[1]) * (d[0] - c[0])) / r;
    let u = ((c[0] - a[0]) * (b[1] - a[1]) - (c[1] - a[1]) * (b[0] - a[0])) / r;
    (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)
}

fn clear_los(
    geo: &GeoData,
    colliders: &ColliderGrid,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
) -> bool {
    let d = (bx - ax).hypot(by - ay);
    if d < 1e-4 {
        return walkable(geo, colliders, ax, ay);
    }
    let steps = (d / LOS_STEP).ceil() as usize;
    for s in 1..steps {
        let t = s as f32 / steps as f32;
        if !walkable(geo, colliders, ax + (bx - ax) * t, ay + (by - ay) * t) {
            return false;
        }
    }
    true
}

struct LaneTrack {
    pts: Vec<[f32; 2]>,
    w: f32,
    pos_nodes: Vec<i32>,
    neg_nodes: Vec<i32>,
}

impl NavGraph {
    pub fn build(geo: &GeoData, colliders: &ColliderGrid) -> Self {
        let mut nodes: Vec<NavNode> = Vec::new();
        let mut lanes: Vec<LaneTrack> = Vec::new();

        let add_node = |nodes: &mut Vec<NavNode>, x: f32, y: f32, is_crossing: bool| -> usize {
            let idx = nodes.len();
            nodes.push(NavNode {
                x,
                y,
                is_crossing,
                alive: false,
                adj: Vec::new(),
            });
            idx
        };

        let link = |nodes: &mut Vec<NavNode>, a: usize, b: usize, mab: f32, mba: f32| {
            if a == b || nodes[a].adj.iter().any(|&(nb, _)| nb == b) {
                return;
            }
            let d = (nodes[a].x - nodes[b].x).hypot(nodes[a].y - nodes[b].y) + 0.01;
            nodes[a].adj.push((b, d * mab));
            nodes[b].adj.push((a, d * mba));
        };

        let mut mn_y = f32::INFINITY;
        let mut mx_y = f32::NEG_INFINITY;
        for p in &geo.main_road {
            mn_y = mn_y.min(p[1]);
            mx_y = mx_y.max(p[1]);
        }

        let on_carriageway = |x: f32, y: f32| -> bool {
            if geo.main_road.is_empty() || y < mn_y - 25.0 || y > mx_y + 25.0 {
                return false;
            }
            let (d, i) = nearest_on_main(geo, x, y);
            let hw = geo.main_road[i][2] * 0.5;
            d < hw + 0.3
        };

        // 1. Lane side tracks
        for r in &geo.roads {
            if r.p.len() < 2 {
                continue;
            }
            let mut len = 0.0_f32;
            for i in 1..r.p.len() {
                len += (r.p[i][0] - r.p[i - 1][0]).hypot(r.p[i][1] - r.p[i - 1][1]);
            }
            if len < 4.0 {
                continue;
            }
            let pts = evenly(&r.p, STEP);
            let nrm = polyline_normals(&pts);
            let o = (r.w * 0.5 - 0.7).max(0.6);
            let mut pos_nodes = vec![-1i32; pts.length_or_len()];
            let mut neg_nodes = vec![-1i32; pts.len()];

            for i in 0..pts.len() {
                let [x, y] = pts[i];
                if on_carriageway(x, y) {
                    continue;
                }
                for (side_idx, s) in [1.0_f32, -1.0].iter().enumerate() {
                    for f in [1.0_f32, 0.5, 0.0] {
                        let off = if f == 0.0 { 0.0 } else { (o * f).max(0.5) };
                        let px = x + nrm[i][0] * s * off;
                        let py = y + nrm[i][1] * s * off;
                        if !on_carriageway(px, py) && walkable(geo, colliders, px, py) {
                            let id = add_node(&mut nodes, px, py, false) as i32;
                            if side_idx == 0 {
                                pos_nodes[i] = id;
                            } else {
                                neg_nodes[i] = id;
                            }
                            break;
                        }
                    }
                }
            }

            for (side_idx, arr) in [&pos_nodes, &neg_nodes].iter().enumerate() {
                let s = if side_idx == 0 { 1.0 } else { WRONG_WAY_MULT };
                let s_rev = if side_idx == 0 { WRONG_WAY_MULT } else { 1.0 };
                for i in 1..pts.len() {
                    let mut pa = arr[i - 1];
                    let b = arr[i];
                    if pa < 0 && i >= 2 {
                        pa = arr[i - 2];
                    }
                    if pa >= 0 && b >= 0 {
                        let ua = pa as usize;
                        let ub = b as usize;
                        let d = (nodes[ua].x - nodes[ub].x).hypot(nodes[ua].y - nodes[ub].y);
                        if d < 12.0 && clear_los(geo, colliders, nodes[ua].x, nodes[ua].y, nodes[ub].x, nodes[ub].y) {
                            link(&mut nodes, ua, ub, s, s_rev);
                        }
                    }
                }
            }

            if r.w <= 9.0 {
                for i in (0..pts.len()).step_by(3) {
                    if pos_nodes[i] >= 0 && neg_nodes[i] >= 0 {
                        link(&mut nodes, pos_nodes[i] as usize, neg_nodes[i] as usize, 1.6, 1.6);
                    }
                }
            }

            lanes.push(LaneTrack {
                pts,
                w: r.w,
                pos_nodes,
                neg_nodes,
            });
        }

        // 2. Mother Teresa Rd shoulders + crossings
        let mut sh_pos: Vec<(usize, usize)> = Vec::new();
        let mut sh_neg: Vec<(usize, usize)> = Vec::new();
        for (side_idx, s) in [1.0_f32, -1.0].iter().enumerate() {
            let mut prev: Option<usize> = None;
            let mut prev_i = 0usize;
            for i in (0..geo.main_road.len()).step_by(2) {
                let p = geo.main_road[i];
                let n = main_normal(geo, i);
                let off = p[2] * 0.5 + 1.3;
                let x = p[0] + n[0] * s * off;
                let y = p[1] + n[1] * s * off;
                if !walkable(geo, colliders, x, y) {
                    continue;
                }
                let node_idx = add_node(&mut nodes, x, y, false);
                if side_idx == 0 {
                    sh_pos.push((i, node_idx));
                } else {
                    sh_neg.push((i, node_idx));
                }
                if let Some(pv) = prev {
                    if i - prev_i <= 4 {
                        link(&mut nodes, pv, node_idx, 1.0, 1.0);
                    }
                }
                prev = Some(node_idx);
                prev_i = i;
            }
        }

        let shoulder_near = |nodes: &[NavNode], side: i32, x: f32, y: f32, max_d: f32| -> Option<usize> {
            let list = if side > 0 { &sh_pos } else { &sh_neg };
            let mut best = None;
            let mut bd = max_d;
            for &(_, n) in list {
                let d = (nodes[n].x - x).hypot(nodes[n].y - y);
                if d < bd {
                    bd = d;
                    best = Some(n);
                }
            }
            best
        };

        for crossing in &geo.road_features.crossings {
            if geo.main_road.is_empty() {
                continue;
            }
            let mut bi = 0;
            let mut bd = f32::INFINITY;
            for (i, p) in geo.main_road.iter().enumerate() {
                let d = (p[0] - crossing.x).abs();
                if d < bd {
                    bd = d;
                    bi = i;
                }
            }
            let p = geo.main_road[bi];
            let nrm = main_normal(geo, bi);
            let off = p[2] * 0.5 + 1.3;

            let mut make_end = |side: i32| -> Option<usize> {
                let s = side as f32;
                let x = p[0] + nrm[0] * s * off;
                let y = p[1] + nrm[1] * s * off;
                if !walkable(geo, colliders, x, y) {
                    return None;
                }
                let n = add_node(&mut nodes, x, y, false);
                if let Some(m) = shoulder_near(&nodes, side, x, y, 7.0) {
                    link(&mut nodes, n, m, 1.0, 1.0);
                }
                Some(n)
            };

            if let (Some(a), Some(b)) = (make_end(1), make_end(-1)) {
                let len = (nodes[a].x - nodes[b].x).hypot(nodes[a].y - nodes[b].y);
                let steps = ((len / 3.0).round() as usize).max(2);
                let mut prev = a;
                let ax = nodes[a].x;
                let ay = nodes[a].y;
                let bx = nodes[b].x;
                let by = nodes[b].y;
                for k in 1..steps {
                    let t = k as f32 / steps as f32;
                    let m = add_node(&mut nodes, ax + (bx - ax) * t, ay + (by - ay) * t, true);
                    link(&mut nodes, prev, m, 1.1, 1.1);
                    prev = m;
                }
                link(&mut nodes, prev, b, 1.1, 1.1);
            }
        }

        // 3. Junctions: lane endpoints & interior intersections
        let mut cg: FxHashMap<(i32, i32), Vec<(usize, usize)>> = FxHashMap::default();
        for (li, ln) in lanes.iter().enumerate() {
            for (i, p) in ln.pts.iter().enumerate() {
                cg.entry(cell_key(p[0], p[1], 12.0)).or_default().push((li, i));
            }
        }

        let side_nodes = |ln: &LaneTrack, i: usize| -> Vec<usize> {
            let mut out = Vec::new();
            let lo = i.saturating_sub(1);
            let hi = (i + 1).min(ln.pts.len().saturating_sub(1));
            for j in lo..=hi {
                if ln.pos_nodes[j] >= 0 {
                    out.push(ln.pos_nodes[j] as usize);
                }
                if ln.neg_nodes[j] >= 0 {
                    out.push(ln.neg_nodes[j] as usize);
                }
            }
            out
        };

        let join_lanes = |nodes: &mut Vec<NavNode>, la: usize, ia: usize, lb: usize, ib: usize| {
            let bn = side_nodes(&lanes[lb], ib);
            let an = side_nodes(&lanes[la], ia);
            for &n in &[lanes[la].pos_nodes[ia], lanes[la].neg_nodes[ia]] {
                if n < 0 {
                    continue;
                }
                let nu = n as usize;
                let mut best = None;
                let mut bd = f32::INFINITY;
                for &m in &bn {
                    let d = (nodes[nu].x - nodes[m].x).hypot(nodes[nu].y - nodes[m].y);
                    if d < bd {
                        bd = d;
                        best = Some(m);
                    }
                }
                if let Some(m) = best {
                    if clear_los(geo, colliders, nodes[nu].x, nodes[nu].y, nodes[m].x, nodes[m].y) {
                        link(nodes, nu, m, 1.0, 1.0);
                    }
                }
            }
            for &n in &[lanes[lb].pos_nodes[ib], lanes[lb].neg_nodes[ib]] {
                if n < 0 {
                    continue;
                }
                let nu = n as usize;
                let mut best = None;
                let mut bd = f32::INFINITY;
                for &m in &an {
                    let d = (nodes[nu].x - nodes[m].x).hypot(nodes[nu].y - nodes[m].y);
                    if d < bd {
                        bd = d;
                        best = Some(m);
                    }
                }
                if let Some(m) = best {
                    if clear_los(geo, colliders, nodes[nu].x, nodes[nu].y, nodes[m].x, nodes[m].y) {
                        link(nodes, nu, m, 1.0, 1.0);
                    }
                }
            }
        };

        for li in 0..lanes.len() {
            if lanes[li].pts.is_empty() {
                continue;
            }
            let last_idx = lanes[li].pts.len() - 1;
            for e in [0, last_idx] {
                let [x, y] = lanes[li].pts[e];
                let (cx, cy) = cell_key(x, y, 12.0);
                let mut best: FxHashMap<usize, (f32, usize)> = FxHashMap::default();
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        if let Some(list) = cg.get(&(cx + dx, cy + dy)) {
                            for &(lj, j) in list {
                                if lj == li {
                                    continue;
                                }
                                let p = lanes[lj].pts[j];
                                let d = (p[0] - x).hypot(p[1] - y);
                                if d <= (lanes[li].w + lanes[lj].w) * 0.5 + 2.5 {
                                    best.entry(lj)
                                        .and_modify(|cur| {
                                            if d < cur.0 {
                                                *cur = (d, j);
                                            }
                                        })
                                        .or_insert((d, j));
                                }
                            }
                        }
                    }
                }
                let mut sorted: Vec<(usize, (f32, usize))> = best.into_iter().collect();
                sorted.sort_by(|a, b| a.1 .0.partial_cmp(&b.1 .0).unwrap_or(Ordering::Equal));
                for (lj, (_, j)) in sorted.into_iter().take(3) {
                    join_lanes(&mut nodes, li, e, lj, j);
                }

                // Meeting main road
                if !geo.main_road.is_empty() {
                    let (d, mi) = nearest_on_main(geo, x, y);
                    let hw = geo.main_road[mi][2] * 0.5;
                    if d < hw + 6.0 {
                        let nrm = main_normal(geo, mi);
                        let side_dot = (x - geo.main_road[mi][0]) * nrm[0]
                            + (y - geo.main_road[mi][1]) * nrm[1];
                        let s = if side_dot >= 0.0 { 1 } else { -1 };
                        if let Some(sn) = shoulder_near(&nodes, s, x, y, 22.0) {
                            for &kn in &[lanes[li].pos_nodes[e], lanes[li].neg_nodes[e]] {
                                if kn >= 0 {
                                    let ku = kn as usize;
                                    if clear_los(
                                        geo,
                                        colliders,
                                        nodes[ku].x,
                                        nodes[ku].y,
                                        nodes[sn].x,
                                        nodes[sn].y,
                                    ) {
                                        link(&mut nodes, ku, sn, 1.0, 1.0);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Interior crossings with exact tuple key (fixing JS `jj & 7` hash collision bug)
        let mut seen_crossings: FxHashSet<(usize, usize, usize, usize)> = FxHashSet::default();
        for li in 0..lanes.len() {
            for i in 0..lanes[li].pts.len().saturating_sub(1) {
                let a = lanes[li].pts[i];
                let b = lanes[li].pts[i + 1];
                let (x0, y0) = cell_key(a[0].min(b[0]), a[1].min(b[1]), 12.0);
                let (x1, y1) = cell_key(a[0].max(b[0]), a[1].max(b[1]), 12.0);
                for cx in x0..=x1 {
                    for cy in y0..=y1 {
                        let Some(list) = cg.get(&(cx, cy)) else {
                            continue;
                        };
                        for &(lj, j) in list {
                            if lj <= li {
                                continue;
                            }
                            let b_len = lanes[lj].pts.len();
                            for jj in [j.saturating_sub(1), j] {
                                if jj + 1 >= b_len {
                                    continue;
                                }
                                if !seen_crossings.insert((li, i, lj, jj)) {
                                    continue;
                                }
                                let c = lanes[lj].pts[jj];
                                let d = lanes[lj].pts[jj + 1];
                                if seg_intersect(a, b, c, d) {
                                    let ia = if (a[0] - c[0]).hypot(a[1] - c[1])
                                        < (b[0] - c[0]).hypot(b[1] - c[1])
                                    {
                                        i
                                    } else {
                                        i + 1
                                    };
                                    join_lanes(&mut nodes, li, ia, lj, jj);
                                    join_lanes(&mut nodes, li, i + 1 - (ia - i), lj, jj + 1);
                                }
                            }
                        }
                    }
                }
            }
        }

        // 4. Connected components + bridge isolated pieces <= 45m
        let n = nodes.len();
        let mut comp = vec![-1i32; n];
        let mut sizes: Vec<usize> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();

        let label_comps =
            |nodes: &[NavNode], comp: &mut [i32], sizes: &mut Vec<usize>, stack: &mut Vec<usize>| {
                comp.fill(-1);
                sizes.clear();
                for s in 0..nodes.len() {
                    if comp[s] >= 0 {
                        continue;
                    }
                    let id = sizes.len() as i32;
                    let mut count = 0usize;
                    stack.push(s);
                    comp[s] = id;
                    while let Some(u) = stack.pop() {
                        count += 1;
                        for &(v, _) in &nodes[u].adj {
                            if comp[v] < 0 {
                                comp[v] = id;
                                stack.push(v);
                            }
                        }
                    }
                    sizes.push(count);
                }
            };

        label_comps(&nodes, &mut comp, &mut sizes, &mut stack);

        let mut all_grid: FxHashMap<(i32, i32), Vec<usize>> = FxHashMap::default();
        for (i, nd) in nodes.iter().enumerate() {
            all_grid.entry(cell_key(nd.x, nd.y, CELL)).or_default().push(i);
        }

        for _ in 0..3 {
            let mut best: FxHashMap<i32, (f32, usize, usize)> = FxHashMap::default();
            for a in 0..n {
                let c = comp[a];
                if sizes[c as usize] < 6 {
                    continue;
                }
                let (cx, cy) = cell_key(nodes[a].x, nodes[a].y, CELL);
                for ix in (cx - 4)..=(cx + 4) {
                    for iy in (cy - 4)..=(cy + 4) {
                        let Some(list) = all_grid.get(&(ix, iy)) else {
                            continue;
                        };
                        for &b in list {
                            if comp[b] == c {
                                continue;
                            }
                            let d = (nodes[a].x - nodes[b].x).hypot(nodes[a].y - nodes[b].y);
                            if d <= 45.0 {
                                best.entry(c)
                                    .and_modify(|cur| {
                                        if d < cur.0 {
                                            *cur = (d, a, b);
                                        }
                                    })
                                    .or_insert((d, a, b));
                            }
                        }
                    }
                }
            }
            let mut joined = 0usize;
            for (_, (_, a, b)) in best {
                if clear_los(geo, colliders, nodes[a].x, nodes[a].y, nodes[b].x, nodes[b].y) {
                    link(&mut nodes, a, b, 1.3, 1.3);
                    joined += 1;
                }
            }
            if joined == 0 {
                break;
            }
            label_comps(&nodes, &mut comp, &mut sizes, &mut stack);
        }

        let main_comp = sizes
            .iter()
            .enumerate()
            .max_by_key(|&(_, &sz)| sz)
            .map(|(idx, _)| idx as i32)
            .unwrap_or(-1);
        let main_component_size = if main_comp >= 0 {
            sizes[main_comp as usize]
        } else {
            0
        };

        let mut grid: FxHashMap<(i32, i32), Vec<usize>> = FxHashMap::default();
        for (i, nd) in nodes.iter_mut().enumerate() {
            if comp[i] == main_comp {
                nd.alive = true;
                grid.entry(cell_key(nd.x, nd.y, CELL)).or_default().push(i);
            }
        }

        Self {
            nodes,
            grid,
            main_component_size,
            component_count: sizes.len(),
            lane_count: lanes.len(),
        }
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn nearest_node<F>(&self, x: f32, y: f32, filter: F) -> Option<usize>
    where
        F: Fn(usize, &NavNode) -> bool,
    {
        if self.nodes.is_empty() {
            return None;
        }
        let (cx, cy) = cell_key(x, y, CELL);
        let mut best: Option<usize> = None;
        let mut bd = f32::INFINITY;

        for r in 0..=6 {
            for ix in (cx - r)..=(cx + r) {
                for iy in (cy - r)..=(cy + r) {
                    if (ix - cx).abs().max((iy - cy).abs()) != r {
                        continue;
                    }
                    let Some(list) = self.grid.get(&(ix, iy)) else {
                        continue;
                    };
                    for &n in list {
                        let nd = &self.nodes[n];
                        if !nd.alive || !filter(n, nd) {
                            continue;
                        }
                        let d = (nd.x - x).hypot(nd.y - y);
                        if d < bd {
                            bd = d;
                            best = Some(n);
                        }
                    }
                }
            }
            if best.is_some() && bd <= r as f32 * CELL {
                return best;
            }
        }

        for (n, nd) in self.nodes.iter().enumerate() {
            if nd.alive && filter(n, nd) {
                let d = (nd.x - x).hypot(nd.y - y);
                if d < bd {
                    bd = d;
                    best = Some(n);
                }
            }
        }
        best
    }

    pub fn start_node(
        &self,
        x: f32,
        y: f32,
        heading: Option<f32>,
        geo: &GeoData,
        colliders: &ColliderGrid,
    ) -> Option<usize> {
        let (cx, cy) = cell_key(x, y, CELL);
        let hdg = heading.unwrap_or(0.0);
        let hx = hdg.cos();
        let hy = hdg.sin();
        let mut cand: Vec<(f32, usize)> = Vec::new();

        for ix in (cx - 1)..=(cx + 1) {
            for iy in (cy - 1)..=(cy + 1) {
                let Some(list) = self.grid.get(&(ix, iy)) else {
                    continue;
                };
                for &n in list {
                    let nd = &self.nodes[n];
                    let dx = nd.x - x;
                    let dy = nd.y - y;
                    let d = dx.hypot(dy);
                    if d > 14.0 {
                        continue;
                    }
                    let back_penalty = if heading.is_some() && d > 1.0 && (dx * hx + dy * hy) / d < -0.2 {
                        6.0
                    } else {
                        0.0
                    };
                    cand.push((d + back_penalty, n));
                }
            }
        }
        if cand.is_empty() {
            return self.nearest_node(x, y, |_, _| true);
        }
        cand.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
        for &(_, n) in cand.iter().take(6) {
            if clear_los(geo, colliders, x, y, self.nodes[n].x, self.nodes[n].y) {
                return Some(n);
            }
        }
        Some(cand[0].1)
    }

    pub fn random_point(&self, rng: &mut Rng, ox: f32, oy: f32, min_d: f32, max_d: f32) -> Option<(f32, f32, usize)> {
        if self.nodes.is_empty() {
            return None;
        }
        for _ in 0..24 {
            let a = rng.range(0.0, std::f32::consts::TAU);
            let d = rng.range(min_d, max_d);
            if let Some(n) = self.nearest_node(ox + a.cos() * d, oy + a.sin() * d, |_, _| true) {
                let nd = &self.nodes[n];
                let dd = (nd.x - ox).hypot(nd.y - oy);
                if dd >= min_d * 0.8 && dd <= max_d * 1.2 {
                    return Some((nd.x, nd.y, n));
                }
            }
        }
        let mid = (min_d + max_d) * 0.5;
        let mut best = None;
        let mut bd = f32::INFINITY;
        for (i, nd) in self.nodes.iter().enumerate().step_by(3) {
            if !nd.alive {
                continue;
            }
            let d = ((nd.x - ox).hypot(nd.y - oy) - mid).abs() + rng.range(0.0, 20.0);
            if d < bd {
                bd = d;
                best = Some(i);
            }
        }
        best.map(|n| (self.nodes[n].x, self.nodes[n].y, n))
    }

    pub fn random_point_dir(
        &self,
        rng: &mut Rng,
        ox: f32,
        oy: f32,
        min_d: f32,
        max_d: f32,
        ang: f32,
        spread: f32,
    ) -> Option<(f32, f32, usize)> {
        for _ in 0..14 {
            let a = ang + rng.range(-spread, spread);
            let d = rng.range(min_d, max_d);
            if let Some(n) = self.nearest_node(ox + a.cos() * d, oy + a.sin() * d, |_, _| true) {
                let nd = &self.nodes[n];
                let dd = (nd.x - ox).hypot(nd.y - oy);
                if dd >= min_d * 0.85 && dd <= max_d * 1.15 {
                    return Some((nd.x, nd.y, n));
                }
            }
        }
        self.random_point(rng, ox, oy, min_d, max_d)
    }

    pub fn find_path(
        &self,
        scratch: &mut AStarScratch,
        ax: f32,
        ay: f32,
        bx: f32,
        by: f32,
        heading: Option<f32>,
        geo: &GeoData,
        colliders: &ColliderGrid,
    ) -> Option<Vec<PathNode>> {
        let s = self.start_node(ax, ay, heading, geo, colliders)?;
        let e = self.nearest_node(bx, by, |_, _| true)?;
        let n = self.nodes.len();
        scratch.ensure_len(n);
        scratch.cur_stamp = scratch.cur_stamp.wrapping_add(1).max(1);
        let stamp = scratch.cur_stamp;
        scratch.heap.clear();

        let ex = self.nodes[e].x;
        let ey = self.nodes[e].y;
        scratch.stamp[s] = stamp;
        scratch.g_score[s] = 0.0;
        scratch.parent[s] = -1;
        scratch.heap.push(HeapItem {
            f: (self.nodes[s].x - ex).hypot(self.nodes[s].y - ey),
            node: s,
        });

        let mut expanded = 0usize;
        let mut found = false;
        while let Some(HeapItem { node: u, .. }) = scratch.heap.pop() {
            if scratch.closed[u] == stamp {
                continue;
            }
            scratch.closed[u] = stamp;
            expanded += 1;
            if u == e {
                found = true;
                break;
            }
            if expanded >= 30_000 {
                break;
            }
            let gu = scratch.g_score[u];
            for &(v, cost) in &self.nodes[u].adj {
                if !self.nodes[v].alive || scratch.closed[v] == stamp {
                    continue;
                }
                let ng = gu + cost;
                if scratch.stamp[v] != stamp || ng < scratch.g_score[v] {
                    scratch.stamp[v] = stamp;
                    scratch.g_score[v] = ng;
                    scratch.parent[v] = u as i32;
                    let h = (self.nodes[v].x - ex).hypot(self.nodes[v].y - ey);
                    scratch.heap.push(HeapItem { f: ng + h, node: v });
                }
            }
        }

        if !found {
            return None;
        }

        let mut rev = Vec::new();
        let mut cur = e as i32;
        while cur >= 0 {
            rev.push(cur as usize);
            cur = scratch.parent[cur as usize];
        }
        let mut out: Vec<PathNode> = rev
            .into_iter()
            .rev()
            .map(|idx| PathNode {
                x: self.nodes[idx].x,
                y: self.nodes[idx].y,
                is_crossing: self.nodes[idx].is_crossing,
            })
            .collect();

        if out.len() > 1 {
            let d_next_from_pos = (out[1].x - ax).hypot(out[1].y - ay);
            let d_next_from_first = (out[1].x - out[0].x).hypot(out[1].y - out[0].y);
            if d_next_from_pos < d_next_from_first {
                out.remove(0);
            }
        }
        if (bx - ex).hypot(by - ey) <= 25.0 {
            out.push(PathNode {
                x: bx,
                y: by,
                is_crossing: false,
            });
        }
        Some(out)
    }
}

trait VecLenExt {
    fn length_or_len(&self) -> usize;
}
impl<T> VecLenExt for Vec<T> {
    fn length_or_len(&self) -> usize {
        self.len()
    }
}
