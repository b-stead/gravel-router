//! Route search on small hand-built graphs.

use bytemuck::Zeroable;
use graph::{
    tags::{Highway, FLAG_BACKWARD, FLAG_FORWARD, MTB_NONE},
    EdgeRec, Graph, GraphData, Node, StringTable,
};
use routing::{CostTable, Legal, LegalRules, Profile, RouteError, Router};
use std::{collections::HashSet, path::PathBuf, sync::Arc};

const LEGAL: &str = include_str!("../../../profiles/legal.toml");
const GRAVEL: &str = include_str!("../../../profiles/gravel.toml");
const DIRECT: &str = include_str!("../../../profiles/direct.toml");

struct World {
    router: Router,
    legal: Legal,
    _dir: TempDir,
}

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// (from, to, highway, one-way?)
type E = (u32, u32, Highway, bool);

fn world(name: &str, nodes: &[[f64; 2]], edges: &[E]) -> World {
    let nodes: Vec<Node> = nodes.iter().map(|p| Node::new(p[0], p[1])).collect();
    let mut strings = StringTable::default();
    let mut recs: Vec<EdgeRec> = edges
        .iter()
        .map(|&(from, to, hw, oneway)| {
            let mut e = EdgeRec::zeroed();
            (e.from, e.to) = (from, to);
            e.length_m = graph::haversine_m(nodes[from as usize].lon_lat(), nodes[to as usize].lon_lat()) as f32;
            e.tags.highway = hw as u8;
            e.tags.mtb_scale = MTB_NONE;
            e.tags.country = graph::tags::Country::England as u8;
            e.tags.flags = if oneway {
                FLAG_FORWARD
            } else {
                FLAG_FORWARD | FLAG_BACKWARD
            };
            e.name = strings.intern(&format!("{}-{}", from, to));
            e
        })
        .collect();
    recs.iter_mut().for_each(|e| e.geom_off = 0);
    let dir = std::env::temp_dir().join(format!("routing-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("graph.bin");
    graph::write(
        &path,
        &GraphData {
            nodes: &nodes,
            edges: &recs,
            geometry: &[],
            strings: &strings.into_blob(),
        },
    )
    .unwrap();
    let graph = Arc::new(Graph::open(&path).unwrap());
    let legal = Legal::build(&graph, &LegalRules::parse(LEGAL).unwrap());
    World {
        router: Router::new(graph),
        legal,
        _dir: TempDir(dir),
    }
}

impl World {
    fn table(&self, id: &str, toml: &str) -> CostTable {
        CostTable::build(&self.router.graph, &self.legal, Profile::parse(id, toml).unwrap())
    }
    fn route(&self, table: &CostTable, pts: &[[f64; 2]], avoid: &[u32]) -> Result<routing::Route, RouteError> {
        self.router
            .route(table, &self.legal, None, pts, &avoid.iter().copied().collect())
    }
}

/// A square about 1.1 km on a side: 0 SW, 1 SE, 2 NE, 3 NW.
const SQUARE: [[f64; 2]; 4] = [[-1.00, 51.00], [-0.984, 51.00], [-0.984, 51.01], [-1.00, 51.01]];

#[test]
fn gravel_prefers_the_bridleway_and_direct_takes_the_short_road() {
    // 0 -> 2 either by primary road along the bottom and right (via 1), or by bridleway (via 3);
    // both are the same length.
    let w = world(
        "prefer",
        &SQUARE,
        &[
            (0, 1, Highway::Primary, false),
            (1, 2, Highway::Primary, false),
            (0, 3, Highway::Bridleway, false),
            (3, 2, Highway::Bridleway, false),
        ],
    );
    let gravel = w
        .route(&w.table("gravel", GRAVEL), &[SQUARE[0], SQUARE[2]], &[])
        .unwrap();
    assert_eq!(gravel.edge_ids, vec![2, 3]);
    assert!(gravel.breakdown.by_highway["bridleway"] > 2000.0);
    assert!(gravel.warnings.is_empty(), "{:?}", gravel.warnings);
    assert_eq!(gravel.segments.len(), 2, "one segment per named way");
    assert_eq!(gravel.segments[0].rideable, "allowed");
    assert_eq!(gravel.segments.last().unwrap().end_idx, gravel.coordinates.len() - 1);

    // blacklisting a bridleway edge (drag-to-reroute) pushes the route onto the road, with a warning
    let avoided = w
        .route(&w.table("gravel", GRAVEL), &[SQUARE[0], SQUARE[2]], &[3])
        .unwrap();
    assert_eq!(avoided.edge_ids, vec![0, 1]);
    assert!(
        avoided.warnings.iter().any(|m| m.contains("primary road")),
        "{:?}",
        avoided.warnings
    );
}

#[test]
fn footpaths_are_never_used_in_england() {
    // the only short way is a footway; the legal way round is three sides of the square
    let w = world(
        "footpath",
        &SQUARE,
        &[
            (0, 1, Highway::Footway, false),
            (0, 3, Highway::Unclassified, false),
            (3, 2, Highway::Unclassified, false),
            (2, 1, Highway::Unclassified, false),
        ],
    );
    for (id, toml) in [("gravel", GRAVEL), ("direct", DIRECT)] {
        let r = w.route(&w.table(id, toml), &[SQUARE[0], SQUARE[1]], &[]).unwrap();
        assert_eq!(r.edge_ids, vec![1, 2, 3], "{id}");
        assert_eq!(r.breakdown.by_rideable["no"], 0.0);
        assert!(r.distance_m > 3000.0);
    }
}

#[test]
fn one_way_streets_are_respected_and_uncertain_tracks_are_flagged() {
    let w = world(
        "oneway",
        &SQUARE,
        &[
            (0, 1, Highway::Residential, true), // one-way west -> east
            (0, 3, Highway::Track, false),      // plain tracks: uncertain in England
            (3, 2, Highway::Track, false),
            (2, 1, Highway::Track, false),
        ],
    );
    let t = w.table("direct", DIRECT);
    assert_eq!(w.route(&t, &[SQUARE[0], SQUARE[1]], &[]).unwrap().edge_ids, vec![0]);
    let back = w.route(&t, &[SQUARE[1], SQUARE[0]], &[]).unwrap();
    assert_eq!(back.edge_ids, vec![3, 2, 1]);
    assert!(back.breakdown.by_rideable["uncertain"] > 3000.0);
    assert!(
        back.warnings.iter().any(|m| m.contains("uncertain legal status")),
        "{:?}",
        back.warnings
    );
    assert!(back.segments.iter().all(|s| s.rideable == "uncertain"));
}

#[test]
fn waypoints_split_edges_virtually() {
    let w = world(
        "split",
        &SQUARE,
        &[
            (0, 1, Highway::Unclassified, false),
            (1, 2, Highway::Unclassified, false),
        ],
    );
    let t = w.table("direct", DIRECT);
    // both on edge 0, a quarter and three quarters of the way along, clicked 50 m off the road
    let (a, b) = ([-0.996, 51.0005], [-0.988, 51.0005]);
    let r = w.route(&t, &[a, b], &[]).unwrap();
    assert_eq!(r.edge_ids, vec![0]);
    let full = graph::haversine_m(SQUARE[0], SQUARE[1]);
    assert!(
        (r.distance_m - full / 2.0).abs() < 5.0,
        "{} vs {}",
        r.distance_m,
        full / 2.0
    );
    assert!((r.waypoints[0].snap_m - 55.6).abs() < 2.0, "{}", r.waypoints[0].snap_m);
    assert!((r.coordinates[0][1] - 51.0).abs() < 1e-6, "snapped onto the road");
    // and the same backwards
    let rev = w.route(&t, &[b, a], &[]).unwrap();
    assert!((rev.distance_m - r.distance_m).abs() < 1.0);
    assert!(rev.coordinates[0][0] > rev.coordinates.last().unwrap()[0]);

    // three waypoints: two legs that share their join point
    let c = [-0.984, 51.005];
    let multi = w.route(&t, &[a, b, c], &[]).unwrap();
    assert_eq!(multi.legs.len(), 2);
    assert_eq!(multi.legs[0].end_idx, multi.legs[1].start_idx);
    assert_eq!(multi.legs[1].end_idx, multi.coordinates.len() - 1);
    let sum: f64 = multi.legs.iter().map(|l| l.distance_m).sum();
    assert!((sum - multi.distance_m).abs() <= 1.0);
    assert_eq!(multi.edge_ids, vec![0, 1]);
}

#[test]
fn errors_are_specific() {
    let mut nodes = SQUARE.to_vec();
    nodes.extend([[-0.90, 51.0], [-0.89, 51.0]]); // a separate road 6 km east
    let w = world(
        "errors",
        &nodes,
        &[
            (0, 1, Highway::Unclassified, false),
            (4, 5, Highway::Unclassified, false),
        ],
    );
    let t = w.table("gravel", GRAVEL);
    assert_eq!(w.route(&t, &[SQUARE[0]], &[]).unwrap_err(), RouteError::TooFewWaypoints);
    assert_eq!(
        w.route(&t, &[SQUARE[0], [-0.95, 51.05]], &[]).unwrap_err(),
        RouteError::NoSnap(2)
    );
    assert_eq!(
        w.route(&t, &[SQUARE[0], nodes[4]], &[]).unwrap_err(),
        RouteError::NoRoute(1, 2)
    );
}

/// A* must return exactly the optimal cost: compare with a plain Bellman-Ford on random graphs.
#[test]
fn search_is_optimal_on_random_graphs() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let classes = [
        Highway::Track,
        Highway::Bridleway,
        Highway::Unclassified,
        Highway::Primary,
        Highway::Footway,
        Highway::Cycleway,
        Highway::Residential,
    ];
    for round in 0..6 {
        let n = 120;
        let nodes: Vec<[f64; 2]> = (0..n)
            .map(|_| [-1.0 + rnd(1000) as f64 * 1e-4, 51.0 + rnd(1000) as f64 * 1e-4])
            .collect();
        let mut edges: Vec<E> = Vec::new();
        for _ in 0..360 {
            let (a, b) = (rnd(n) as u32, rnd(n) as u32);
            if a != b {
                edges.push((a, b, classes[rnd(classes.len() as u64) as usize], rnd(5) == 0));
            }
        }
        let w = world(&format!("random{round}"), &nodes, &edges);
        let table = w.table("gravel", GRAVEL);
        let g = &w.router.graph;

        // reference: all-pairs-from-source by relaxation until stable
        let reference = |src: u32| {
            let mut d = vec![f32::INFINITY; n as usize];
            d[src as usize] = 0.0;
            loop {
                let mut changed = false;
                for (i, e) in g.edges().iter().enumerate() {
                    for (a, b, rev) in [(e.from, e.to, false), (e.to, e.from, true)] {
                        let c = d[a as usize] + table.cost(i as u32, rev);
                        if c < d[b as usize] {
                            d[b as usize] = c;
                            changed = true;
                        }
                    }
                }
                if !changed {
                    return d;
                }
            }
        };

        let none = HashSet::new();
        let mut checked = 0;
        for _ in 0..40 {
            // snap exactly onto two edges' `from` ends so the reference is node-to-node
            let (ea, eb) = (rnd(edges.len() as u64) as u32, rnd(edges.len() as u64) as u32);
            let (na, nb) = (g.edges()[ea as usize].from, g.edges()[eb as usize].from);
            let snap = |edge: u32| {
                let p = g.nodes()[g.edges()[edge as usize].from as usize].lon_lat();
                routing::Snap {
                    edge,
                    t: 0.0,
                    lon: p[0],
                    lat: p[1],
                    dist_m: 0.0,
                }
            };
            let want = reference(na)[nb as usize];
            match w.router.leg(&table, &snap(ea), &snap(eb), &none) {
                Some(leg) => {
                    assert!(
                        (leg.cost - want).abs() <= want.abs() * 1e-4 + 0.01,
                        "round {round}: A* {} vs reference {want}",
                        leg.cost
                    );
                    // the pieces must form a connected chain from na to nb
                    let mut at = na;
                    for p in &leg.pieces {
                        let e = &g.edges()[p.edge as usize];
                        let (start, end) = if p.reversed() { (e.to, e.from) } else { (e.from, e.to) };
                        if p.t0 == 0.0 || p.t0 == 1.0 {
                            assert_eq!(start, at, "piece does not start where the last ended");
                        }
                        if (p.t1 == 0.0 || p.t1 == 1.0) && p.t0 != p.t1 {
                            at = end;
                        }
                    }
                    assert_eq!(at, nb);
                    checked += 1;
                }
                None => assert!(
                    want.is_infinite(),
                    "round {round}: A* found nothing but reference cost is {want}"
                ),
            }
        }
        assert!(
            checked > 5,
            "round {round}: too few routable pairs ({checked}) to be a meaningful test"
        );
    }
}
