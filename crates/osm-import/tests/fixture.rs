//! End-to-end: import the committed Surrey Hills extract, then route over the result.
//! Runs without a DEM (CI has none), so climbs are zero and only geometry/legal behaviour is checked.

use graph::Graph;
use osm_import::{run, Options, Stats};
use routing::{CostTable, Legal, LegalRules, Profile, Route, Router};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Instant,
};

struct World {
    stats: Stats,
    out: PathBuf,
    router: Router,
    legal: Legal,
    gravel: CostTable,
    direct: CostTable,
    road: CostTable,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let out = std::env::temp_dir().join(format!("gravel-fixture-{}", std::process::id()));
        let stats = run(&Options {
            pbf: root().join("fixtures/surrey-hills.osm.pbf"),
            out_dir: out.clone(),
            dem: None,
            countries: root().join("data/countries.geojson"),
            legal: root().join("profiles/legal.toml"),
            tiles: true,
        })
        .expect("import");
        let graph = Arc::new(Graph::open(&out.join("graph.bin")).expect("open graph"));
        let legal = Legal::build(&graph, &LegalRules::load(&root().join("profiles/legal.toml")).unwrap());
        let table = |id: &str| {
            CostTable::build(
                &graph,
                &legal,
                Profile::load(&root().join(format!("profiles/{id}.toml"))).unwrap(),
            )
        };
        let (gravel, direct, road) = (table("gravel"), table("direct"), table("road"));
        World {
            stats,
            out,
            router: Router::new(graph),
            legal,
            gravel,
            direct,
            road,
        }
    })
}

// Village centres inside the extract.
const PEASLAKE: [f64; 2] = [-0.4477, 51.1905];
const SHERE: [f64; 2] = [-0.4640, 51.2190];
const WESTCOTT: [f64; 2] = [-0.3720, 51.2240];
const LEITH_HILL: [f64; 2] = [-0.3712, 51.1762];

fn route(table: &CostTable, pts: &[[f64; 2]]) -> Route {
    let w = world();
    w.router
        .route(table, &w.legal, None, pts, &HashSet::new())
        .expect("route")
}

#[test]
fn import_stats_are_plausible() {
    let s = &world().stats;
    assert!(
        s.ways_kept > 10_000 && s.edges > s.nodes && s.nodes > 15_000,
        "{} ways, {} nodes, {} edges",
        s.ways_kept,
        s.nodes,
        s.edges
    );
    assert!((1500.0..4000.0).contains(&s.total_km), "{} km", s.total_km);
    assert!(
        s.bridleway_km_england_wales > 150.0,
        "the Surrey Hills are dense with bridleways: {}",
        s.bridleway_km_england_wales
    );
    assert_eq!(s.km_by_country.keys().collect::<Vec<_>>(), ["england"]);
    for class in ["allowed", "uncertain", "no"] {
        assert!(s.km_by_rideable[class] > 100.0, "{class}: {}", s.km_by_rideable[class]);
    }
    let total: f64 = s.km_by_rideable.values().sum();
    assert!((total - s.total_km).abs() < 1.0);
    assert!(!s.has_elevation);
}

#[test]
fn outputs_are_written_and_loadable() {
    let w = world();
    for f in ["graph.bin", "paths.mbtiles", "import_stats.json"] {
        assert!(w.out.join(f).exists(), "{f}");
    }
    let tiles = w.stats.tiles.as_ref().unwrap();
    assert!(
        tiles.tiles > 100 && tiles.largest_tile_bytes < 500_000,
        "{} tiles, largest {}",
        tiles.tiles,
        tiles.largest_tile_bytes
    );
    let db = rusqlite::Connection::open(w.out.join("paths.mbtiles")).unwrap();
    let zooms: Vec<u8> = db
        .prepare("SELECT DISTINCT zoom_level FROM tiles ORDER BY 1")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(zooms, (8..=14).collect::<Vec<u8>>());
    // every edge can be decoded and its stored length matches its geometry
    let g = &w.router.graph;
    for e in (0..g.num_edges() as u32).step_by(97) {
        let pts = g.edge_geometry(e);
        let len: f64 = pts.windows(2).map(|p| graph::haversine_m(p[0], p[1])).sum();
        assert!(
            (len - f64::from(g.edges()[e as usize].length_m)).abs() < 0.5 + len * 1e-4,
            "edge {e}"
        );
    }
}

#[test]
fn gravel_route_prefers_bridleways_and_never_uses_footpaths() {
    let w = world();
    let pts = [SHERE, PEASLAKE, LEITH_HILL, WESTCOTT];
    let started = Instant::now();
    let gravel = route(&w.gravel, &pts);
    let elapsed = started.elapsed();
    let direct = route(&w.direct, &pts);
    let road = route(&w.road, &pts);

    assert_eq!(gravel.legs.len(), 3);
    assert!(
        (15_000.0..45_000.0).contains(&gravel.distance_m),
        "{} m",
        gravel.distance_m
    );
    assert!(
        direct.distance_m <= gravel.distance_m + 1.0,
        "direct is the shortest by construction"
    );
    assert!(elapsed.as_secs_f64() < 2.0, "took {elapsed:?}");

    // legality: nothing forbidden, in any profile
    for r in [&gravel, &direct, &road] {
        assert_eq!(r.breakdown.by_rideable["no"], 0.0, "{}", r.profile);
        assert!(r.segments.iter().all(|s| s.rideable != "no"));
        for &e in &r.edge_ids {
            assert_ne!(w.legal.of(e), routing::Verdict::No, "edge {e} in {}", r.profile);
        }
    }

    // preference: gravel is mostly off-road, the road profile mostly sealed
    let share = |r: &Route, classes: &[&str]| {
        classes
            .iter()
            .map(|c| r.breakdown.by_highway.get(c).copied().unwrap_or(0.0))
            .sum::<f64>()
            / r.distance_m
    };
    let offroad = ["bridleway", "track", "byway", "path", "cycleway"];
    assert!(
        share(&gravel, &offroad) > 0.5,
        "gravel off-road share {:.2}",
        share(&gravel, &offroad)
    );
    assert!(share(&gravel, &offroad) > share(&road, &offroad) + 0.2);
    let paved = road.breakdown.by_surface_class.get("paved").copied().unwrap_or(0.0) / road.distance_m;
    assert!(paved > 0.8, "road profile paved share {paved:.2}");

    // geometry is continuous: no jumps between consecutive coordinates
    for pair in gravel.coordinates.windows(2) {
        let d = graph::haversine_m([pair[0][0], pair[0][1]], [pair[1][0], pair[1][1]]);
        assert!(d < 1500.0, "gap of {d:.0} m in the route line");
    }
    // segments tile the coordinate range exactly
    assert_eq!(gravel.segments[0].start_idx, 0);
    assert_eq!(gravel.segments.last().unwrap().end_idx, gravel.coordinates.len() - 1);
    for pair in gravel.segments.windows(2) {
        assert_eq!(pair[0].end_idx, pair[1].start_idx);
    }
    let by_class: f64 = gravel.breakdown.by_rideable.values().sum();
    assert!((by_class - gravel.distance_m).abs() < 5.0);
}

#[test]
fn snapping_and_avoidance() {
    let w = world();
    let none = HashSet::new();
    let s = w
        .router
        .snap(&w.gravel, PEASLAKE[0], PEASLAKE[1], &none)
        .expect("village centre snaps");
    assert!(s.dist_m < 100.0);
    assert_ne!(
        w.legal.of(s.edge),
        routing::Verdict::No,
        "never snap to a forbidden way"
    );
    assert!(
        w.router.snap(&w.gravel, -0.40, 51.60, &none).is_none(),
        "far outside the extract"
    );

    // blacklist an edge from the middle of a route: the detour must not use it
    let base = route(&w.gravel, &[SHERE, PEASLAKE]);
    let victim = base.edge_ids[base.edge_ids.len() / 2];
    let detour = w
        .router
        .route(&w.gravel, &w.legal, None, &[SHERE, PEASLAKE], &HashSet::from([victim]))
        .expect("detour");
    assert!(!detour.edge_ids.contains(&victim));
    assert_ne!(detour.edge_ids, base.edge_ids);
}

#[test]
fn route_reverses_cleanly() {
    let w = world();
    let out = route(&w.direct, &[SHERE, LEITH_HILL]);
    let back = route(&w.direct, &[LEITH_HILL, SHERE]);
    // one-way streets can make the two differ slightly, but not by much in the countryside
    assert!(
        (out.distance_m - back.distance_m).abs() < out.distance_m * 0.1,
        "{} vs {}",
        out.distance_m,
        back.distance_m
    );
}
