//! Cost tables, snapping and A* search over the mmapped graph.

use crate::{LegalRules, Profile, Verdict};
use graph::{haversine_m, Graph};
use rayon::prelude::*;
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashSet},
    sync::{Arc, Mutex},
};

/// Waypoints snap to the nearest usable edge within this distance (SPEC §4.5).
pub const SNAP_RADIUS_M: f64 = 300.0;
/// A connected piece of network smaller than this is treated as an island: snapping prefers
/// something better connected if any is in range, so a click does not land on a stray fragment.
const ISLAND_NODES: u32 = 200;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum RouteError {
    #[error("waypoint {0} is more than 300 m from any way this profile can use")]
    NoSnap(usize),
    #[error("no route between waypoints {0} and {1} with this profile")]
    NoRoute(usize, usize),
    #[error("a route needs two or more waypoints")]
    TooFewWaypoints,
    #[error("unknown profile {0:?}")]
    UnknownProfile(String),
}

/// Per-edge legal verdicts for one set of rules.
pub struct Legal {
    /// `Verdict as u8` per edge.
    pub verdict: Vec<u8>,
}

impl Legal {
    pub fn build(graph: &Graph, rules: &LegalRules) -> Self {
        Self {
            verdict: graph
                .edges()
                .par_iter()
                .map(|e| rules.evaluate(&e.tags).verdict as u8)
                .collect(),
        }
    }
    pub fn of(&self, edge: u32) -> Verdict {
        Verdict::from_u8(self.verdict[edge as usize])
    }
}

/// Everything a search needs for one profile, precomputed so the inner loop is array lookups.
pub struct CostTable {
    pub profile: Profile,
    /// Indexed by `Adj::edge_dir` (`edge << 1 | reversed`); infinite = unusable.
    cost: Vec<f32>,
    /// Smallest cost per metre over all usable edges: the A* lower bound.
    min_ratio: f32,
    /// Connected component of each node over usable edges, and each component's node count.
    component: Vec<u32>,
    component_size: Vec<u32>,
}

impl CostTable {
    pub fn build(graph: &Graph, legal: &Legal, profile: Profile) -> Self {
        let edges = graph.edges();
        let cost: Vec<f32> = (0..edges.len() * 2)
            .into_par_iter()
            .map(|i| profile.edge_cost(&edges[i / 2], Verdict::from_u8(legal.verdict[i / 2]), i % 2 == 1))
            .collect();
        let min_ratio = cost
            .par_iter()
            .enumerate()
            .filter(|(_, c)| c.is_finite())
            .map(|(i, c)| c / edges[i / 2].length_m.max(0.1))
            .reduce(|| f32::INFINITY, f32::min);

        // union-find over edges usable in either direction
        let n = graph.num_nodes();
        let mut parent: Vec<u32> = (0..n as u32).collect();
        fn find(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                parent[x as usize] = parent[parent[x as usize] as usize];
                x = parent[x as usize];
            }
            x
        }
        for (i, e) in edges.iter().enumerate() {
            if cost[i * 2].is_finite() || cost[i * 2 + 1].is_finite() {
                let (a, b) = (find(&mut parent, e.from), find(&mut parent, e.to));
                if a != b {
                    parent[a.max(b) as usize] = a.min(b);
                }
            }
        }
        let mut component_size = vec![0u32; n];
        let component: Vec<u32> = (0..n as u32)
            .map(|v| {
                let r = find(&mut parent, v);
                component_size[r as usize] += 1;
                r
            })
            .collect();
        Self {
            profile,
            cost,
            min_ratio: if min_ratio.is_finite() { min_ratio } else { 1.0 },
            component,
            component_size,
        }
    }

    pub fn cost(&self, edge: u32, reversed: bool) -> f32 {
        self.cost[(edge as usize) << 1 | reversed as usize]
    }
    /// Cost of riding `fraction` of an edge. Zero distance is free even in a forbidden direction
    /// (a waypoint exactly on a junction of a one-way street), where `inf × 0` would be NaN.
    fn partial(&self, edge: u32, reversed: bool, fraction: f32) -> f32 {
        if fraction <= 0.0 {
            0.0
        } else {
            self.cost(edge, reversed) * fraction
        }
    }
    fn usable(&self, edge: u32) -> bool {
        self.cost(edge, false).is_finite() || self.cost(edge, true).is_finite()
    }
}

/// A point on an edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    pub edge: u32,
    /// Fraction of the edge's length from its `from` node, 0..=1.
    pub t: f32,
    pub lon: f64,
    pub lat: f64,
    /// Distance from the requested point to the snapped point.
    pub dist_m: f64,
}

/// A stretch of one edge travelled from fraction `t0` to `t1` (`t0 > t1` means against its direction).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub edge: u32,
    pub t0: f32,
    pub t1: f32,
}

impl Piece {
    pub fn reversed(&self) -> bool {
        self.t0 > self.t1
    }
}

/// Nearest point on a polyline: (fraction of length, point, distance in metres).
fn project(line: &[[f64; 2]], p: [f64; 2]) -> (f32, [f64; 2], f64) {
    let kx = p[1].to_radians().cos() * 111_320.0;
    let ky = 110_574.0;
    let local = |q: [f64; 2]| [(q[0] - p[0]) * kx, (q[1] - p[1]) * ky];
    let (mut best, mut best_d2, mut best_along) = (line[0], f64::MAX, 0.0);
    let (mut walked, mut total) = (0.0, 0.0);
    for w in line.windows(2) {
        let (a, b) = (local(w[0]), local(w[1]));
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (-(a[0] * dx + a[1] * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (cx, cy) = (a[0] + dx * t, a[1] + dy * t);
        let d2 = cx * cx + cy * cy;
        let len = len2.sqrt();
        if d2 < best_d2 {
            best_d2 = d2;
            best = [w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t];
            best_along = walked + len * t;
        }
        walked += len;
        total = walked;
    }
    let t = if total > 0.0 { (best_along / total) as f32 } else { 0.0 };
    (t, best, best_d2.sqrt())
}

const NO_PARENT: u32 = u32::MAX;

/// Reusable scratch space: arrays sized to the graph, lazily reset with a generation stamp.
struct Scratch {
    dist: Vec<f32>,
    parent: Vec<u32>,
    stamp: Vec<u32>,
    generation: u32,
    heap: BinaryHeap<Queued>,
}

#[derive(PartialEq)]
struct Queued {
    f: f32,
    g: f32,
    node: u32,
}
impl Eq for Queued {}
impl Ord for Queued {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f.total_cmp(&self.f).then_with(|| other.node.cmp(&self.node))
    }
}
impl PartialOrd for Queued {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub struct Router {
    pub graph: Arc<Graph>,
    scratch: Mutex<Vec<Scratch>>,
}

/// Outcome of one leg search.
pub struct Leg {
    pub pieces: Vec<Piece>,
    pub cost: f32,
    /// Nodes settled, for timing logs.
    pub settled: usize,
}

impl Router {
    pub fn new(graph: Arc<Graph>) -> Self {
        Self {
            graph,
            scratch: Mutex::new(Vec::new()),
        }
    }

    /// Nearest usable edge within `SNAP_RADIUS_M`, preferring well-connected network over islands.
    pub fn snap(&self, table: &CostTable, lon: f64, lat: f64, avoid: &HashSet<u32>) -> Option<Snap> {
        let mut ids: Vec<u32> = self.graph.edges_near(lon, lat, SNAP_RADIUS_M).collect();
        ids.sort_unstable();
        ids.dedup();
        let (mut best, mut best_island): (Option<Snap>, Option<Snap>) = (None, None);
        for edge in ids {
            if !table.usable(edge) || avoid.contains(&edge) {
                continue;
            }
            let (t, pt, dist_m) = project(&self.graph.edge_geometry(edge), [lon, lat]);
            if dist_m > SNAP_RADIUS_M {
                continue;
            }
            let from = self.graph.edges()[edge as usize].from;
            let island = table.component_size[table.component[from as usize] as usize] < ISLAND_NODES;
            let slot = if island { &mut best_island } else { &mut best };
            if slot.is_none_or(|s| dist_m < s.dist_m) {
                *slot = Some(Snap {
                    edge,
                    t,
                    lon: pt[0],
                    lat: pt[1],
                    dist_m,
                });
            }
        }
        best.or(best_island)
    }

    /// Whether two snapped points can possibly be joined (same connected component).
    pub fn connected(&self, table: &CostTable, a: &Snap, b: &Snap) -> bool {
        let comp = |s: &Snap| table.component[self.graph.edges()[s.edge as usize].from as usize];
        comp(a) == comp(b)
    }

    /// Cheapest path between two snapped points, or `None` if there is none.
    pub fn leg(&self, table: &CostTable, a: &Snap, b: &Snap, avoid: &HashSet<u32>) -> Option<Leg> {
        if !self.connected(table, a, b) {
            return None;
        }
        let g = &*self.graph;
        let edges = g.edges();
        let nodes = g.nodes();
        let (ea, eb) = (&edges[a.edge as usize], &edges[b.edge as usize]);

        // Along a single edge, without touching a node.
        let mut best_cost = f32::INFINITY;
        let mut best_end = NO_PARENT; // node the best path arrives at B's edge through
        if a.edge == b.edge {
            let c = table.partial(a.edge, a.t > b.t, (a.t - b.t).abs());
            if c.is_finite() {
                best_cost = c;
            }
        }

        // Lower bound on remaining cost: straight-line distance × cheapest cost per metre.
        // Equirectangular distance slightly under-estimates the great circle at this scale; the
        // 0.999 keeps it admissible regardless.
        let kx = b.lat.to_radians().cos() * 111_195.0;
        let ratio = f64::from(table.min_ratio) * 0.999;
        let h = |n: u32| {
            let p = nodes[n as usize];
            let dx = (f64::from(p.lon) / graph::COORD_SCALE - b.lon) * kx;
            let dy = (f64::from(p.lat) / graph::COORD_SCALE - b.lat) * 111_195.0;
            (dx.hypot(dy) * ratio) as f32
        };

        let mut s = self
            .scratch
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop()
            .unwrap_or_else(|| Scratch {
                dist: vec![0.0; g.num_nodes()],
                parent: vec![NO_PARENT; g.num_nodes()],
                stamp: vec![0; g.num_nodes()],
                generation: 0,
                heap: BinaryHeap::new(),
            });
        s.generation = s.generation.wrapping_add(1);
        if s.generation == 0 {
            s.stamp.fill(0);
            s.generation = 1;
        }
        s.heap.clear();
        let generation = s.generation;

        // Seeds: leave A's edge through either end.
        for (node, c) in [
            (ea.to, table.partial(a.edge, false, 1.0 - a.t)),
            (ea.from, table.partial(a.edge, true, a.t)),
        ] {
            if c.is_finite() && (s.stamp[node as usize] != generation || c < s.dist[node as usize]) {
                s.stamp[node as usize] = generation;
                s.dist[node as usize] = c;
                s.parent[node as usize] = NO_PARENT;
                s.heap.push(Queued {
                    f: c + h(node),
                    g: c,
                    node,
                });
            }
        }
        // Goals: arrive at B's edge through either end and ride the remaining part of it.
        let goal_from = table.partial(b.edge, false, b.t); // from `from`, forwards
        let goal_to = table.partial(b.edge, true, 1.0 - b.t); // from `to`, backwards

        let mut settled = 0usize;
        while let Some(Queued { f, g: gcost, node }) = s.heap.pop() {
            if f >= best_cost {
                break;
            }
            if gcost > s.dist[node as usize] {
                continue; // superseded entry
            }
            settled += 1;
            if node == eb.from && gcost + goal_from < best_cost {
                best_cost = gcost + goal_from;
                best_end = node;
            }
            if node == eb.to && gcost + goal_to < best_cost {
                best_cost = gcost + goal_to;
                best_end = node;
            }
            for adj in g.neighbours(node) {
                let c = table.cost[adj.edge_dir as usize];
                if !c.is_finite() || (!avoid.is_empty() && avoid.contains(&adj.edge())) {
                    continue;
                }
                let ng = gcost + c;
                let t = adj.target as usize;
                if s.stamp[t] != generation || ng < s.dist[t] {
                    s.stamp[t] = generation;
                    s.dist[t] = ng;
                    s.parent[t] = adj.edge_dir;
                    s.heap.push(Queued {
                        f: ng + h(adj.target),
                        g: ng,
                        node: adj.target,
                    });
                }
            }
        }

        let result = if !best_cost.is_finite() {
            None
        } else if best_end == NO_PARENT {
            Some(Leg {
                pieces: vec![Piece {
                    edge: a.edge,
                    t0: a.t,
                    t1: b.t,
                }],
                cost: best_cost,
                settled,
            })
        } else {
            // walk parents back from the node we arrived through
            let mut pieces = vec![if best_end == eb.from && (eb.from != eb.to || goal_from <= goal_to) {
                Piece {
                    edge: b.edge,
                    t0: 0.0,
                    t1: b.t,
                }
            } else {
                Piece {
                    edge: b.edge,
                    t0: 1.0,
                    t1: b.t,
                }
            }];
            let mut node = best_end;
            loop {
                let via = s.parent[node as usize];
                if via == NO_PARENT {
                    break;
                }
                let (edge, reversed) = (via >> 1, via & 1 == 1);
                pieces.push(if reversed {
                    Piece { edge, t0: 1.0, t1: 0.0 }
                } else {
                    Piece { edge, t0: 0.0, t1: 1.0 }
                });
                let e = &edges[edge as usize];
                node = if reversed { e.to } else { e.from };
            }
            // which end of A's edge did we leave through?
            let via_to = table.partial(a.edge, false, 1.0 - a.t);
            let via_from = table.partial(a.edge, true, a.t);
            let left_by_to = if ea.from == ea.to {
                via_to <= via_from
            } else {
                node == ea.to
            };
            pieces.push(Piece {
                edge: a.edge,
                t0: a.t,
                t1: if left_by_to { 1.0 } else { 0.0 },
            });
            pieces.reverse();
            pieces.retain(|p| p.t0 != p.t1);
            Some(Leg {
                pieces,
                cost: best_cost,
                settled,
            })
        };
        self.scratch.lock().unwrap_or_else(|e| e.into_inner()).push(s);
        result
    }

    /// `[lon, lat]` points of a piece, in travel order.
    pub fn piece_geometry(&self, p: &Piece) -> Vec<[f64; 2]> {
        let line = self.graph.edge_geometry(p.edge);
        let (lo, hi) = (p.t0.min(p.t1), p.t0.max(p.t1));
        let mut out = if lo <= 0.0 && hi >= 1.0 {
            line
        } else {
            let seg: Vec<f64> = line.windows(2).map(|w| haversine_m(w[0], w[1])).collect();
            let total: f64 = seg.iter().sum();
            let (a, b) = (f64::from(lo) * total, f64::from(hi) * total);
            let at = |i: usize, d: f64| {
                let t = if seg[i] > 0.0 { d / seg[i] } else { 0.0 };
                [
                    line[i][0] + (line[i + 1][0] - line[i][0]) * t,
                    line[i][1] + (line[i + 1][1] - line[i][1]) * t,
                ]
            };
            let mut out = Vec::new();
            let mut walked = 0.0;
            for (i, &len) in seg.iter().enumerate() {
                let end = walked + len;
                if out.is_empty() && a <= end {
                    out.push(at(i, a - walked));
                }
                if !out.is_empty() {
                    if b <= end {
                        out.push(at(i, b - walked));
                        break;
                    }
                    out.push(line[i + 1]);
                }
                walked = end;
            }
            if out.len() < 2 {
                out = vec![at(0, a.min(seg.first().copied().unwrap_or(0.0))); 2];
            }
            out
        };
        if p.reversed() {
            out.reverse();
        }
        out
    }
}
