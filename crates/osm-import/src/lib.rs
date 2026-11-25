//! `.osm.pbf` -> `graph.bin` + `paths.mbtiles` + `import_stats.json`.

pub mod countries;
pub mod parse;
pub mod tiles;

use anyhow::Context;
use countries::Countries;
use graph::{
    tags::{Country, Designation, Highway},
    EdgeRec, GraphData, Node, StringTable,
};
use osmpbf::{Element, ElementReader};
use parse::RawWay;
use rayon::prelude::*;
use routing::LegalRules;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

/// Spacing of DEM samples along an edge when computing its climb (SPEC §4.2 step 3).
pub const DEM_STEP_M: f64 = 25.0;

pub struct Options {
    pub pbf: PathBuf,
    pub out_dir: PathBuf,
    /// `None` (or a missing file) imports without elevation: ascent and descent are zero.
    pub dem: Option<PathBuf>,
    pub countries: PathBuf,
    pub legal: PathBuf,
    pub tiles: bool,
}

#[derive(Serialize, Default)]
pub struct Stats {
    pub source: String,
    pub ways_kept: usize,
    pub nodes: usize,
    pub edges: usize,
    pub total_km: f64,
    pub km_by_rideable: BTreeMap<String, f64>,
    pub km_by_surface_class: BTreeMap<String, f64>,
    pub km_by_country: BTreeMap<String, f64>,
    pub km_by_highway: BTreeMap<String, f64>,
    /// `highway=bridleway` or `designation=public_bridleway` in England and Wales.
    pub bridleway_km_england_wales: f64,
    pub byway_km_england_wales: f64,
    pub has_elevation: bool,
    pub graph_bytes: u64,
    pub tiles: Option<tiles::TileStats>,
    pub seconds: f64,
}

/// Concatenate per-thread batches, keeping the larger allocation.
fn merge<T>(mut a: Vec<T>, mut b: Vec<T>) -> Vec<T> {
    if a.len() < b.len() {
        std::mem::swap(&mut a, &mut b);
    }
    a.append(&mut b);
    a
}

fn read_ways(pbf: &Path) -> anyhow::Result<Vec<RawWay>> {
    let mut ways = ElementReader::from_path(pbf)
        .with_context(|| pbf.display().to_string())?
        .par_map_reduce(
            |el| match el {
                Element::Way(w) => parse::parse_way(w.id(), w.tags(), w.refs()).into_iter().collect(),
                _ => Vec::new(),
            },
            Vec::new,
            merge,
        )?;
    ways.par_sort_unstable_by_key(|w| w.id); // the parallel read returns blocks in any order
    Ok(ways)
}

/// Coordinates of every node referenced by a kept way, sorted by OSM id.
fn read_nodes(pbf: &Path, ways: &[RawWay]) -> anyhow::Result<Vec<(i64, Node)>> {
    let max_id = ways.iter().flat_map(|w| &w.refs).copied().max().unwrap_or(0).max(0) as usize;
    let mut wanted = vec![0u64; max_id / 64 + 1];
    for &r in ways.iter().flat_map(|w| &w.refs) {
        if r >= 0 {
            wanted[r as usize / 64] |= 1 << (r as usize % 64);
        }
    }
    let wanted = &wanted;
    let hit = |id: i64| {
        id >= 0
            && wanted
                .get(id as usize / 64)
                .is_some_and(|w| w >> (id as usize % 64) & 1 == 1)
    };
    let mut nodes = ElementReader::from_path(pbf)?.par_map_reduce(
        |el| match el {
            Element::DenseNode(n) if hit(n.id()) => {
                vec![(
                    n.id(),
                    Node {
                        lon: n.decimicro_lon(),
                        lat: n.decimicro_lat(),
                    },
                )]
            }
            Element::Node(n) if hit(n.id()) => {
                vec![(
                    n.id(),
                    Node {
                        lon: n.decimicro_lon(),
                        lat: n.decimicro_lat(),
                    },
                )]
            }
            _ => Vec::new(),
        },
        Vec::new,
        merge,
    )?;
    nodes.par_sort_unstable_by_key(|n| n.0);
    nodes.dedup_by_key(|n| n.0);
    Ok(nodes)
}

/// Interleave the bits of a normalised lon/lat so that sorting by the result keeps neighbours in
/// space close together in memory (far fewer cache misses during a search).
fn morton(n: Node) -> u64 {
    fn spread(v: u32) -> u64 {
        let mut x = u64::from(v);
        x = (x | x << 16) & 0x0000_ffff_0000_ffff;
        x = (x | x << 8) & 0x00ff_00ff_00ff_00ff;
        x = (x | x << 4) & 0x0f0f_0f0f_0f0f_0f0f;
        x = (x | x << 2) & 0x3333_3333_3333_3333;
        (x | x << 1) & 0x5555_5555_5555_5555
    }
    let x = (i64::from(n.lon) + 1_800_000_000) as u32;
    let y = (i64::from(n.lat) + 900_000_000) as u32;
    spread(x) | spread(y) << 1
}

/// An edge before serialisation.
struct Built {
    from: u32,
    to: u32,
    interior: Vec<Node>,
    length_m: f32,
    ascent_m: f32,
    descent_m: f32,
    way: u32,
}

pub fn run(opts: &Options) -> anyhow::Result<Stats> {
    let started = Instant::now();
    let lap = |what: &str, since: Instant| tracing::info!("{what} in {:.1}s", since.elapsed().as_secs_f64());

    let legal = LegalRules::load(&opts.legal)?;
    let countries = Countries::load(&opts.countries)?;
    let dem = match &opts.dem {
        Some(p) if p.exists() => Some(dem::Dem::open(p)?),
        Some(p) => {
            tracing::warn!("no DEM at {}: importing without elevation", p.display());
            None
        }
        None => None,
    };
    std::fs::create_dir_all(&opts.out_dir)?;

    // ---- pass 1: ways ---------------------------------------------------------------------------
    let t = Instant::now();
    let mut ways = read_ways(&opts.pbf)?;
    lap(&format!("read {} ways", ways.len()), t);

    // ---- pass 2: node coordinates ---------------------------------------------------------------
    let t = Instant::now();
    let nodes = read_nodes(&opts.pbf, &ways)?;
    lap(&format!("read {} nodes", nodes.len()), t);

    // ---- resolve refs; a way whose nodes are partly outside the extract splits into runs --------
    let t = Instant::now();
    let lookup = |id: i64| nodes.binary_search_by_key(&id, |n| n.0).ok().map(|i| i as u32);
    let runs: Vec<(u32, Vec<u32>)> = ways
        .par_iter()
        .enumerate()
        .flat_map_iter(|(wi, w)| {
            let mut out: Vec<(u32, Vec<u32>)> = Vec::new();
            let mut cur: Vec<u32> = Vec::with_capacity(w.refs.len());
            for &r in &w.refs {
                match lookup(r) {
                    Some(i) if cur.last() != Some(&i) => cur.push(i),
                    Some(_) => {}
                    None => {
                        if cur.len() >= 2 {
                            out.push((wi as u32, std::mem::take(&mut cur)));
                        }
                        cur.clear();
                    }
                }
            }
            if cur.len() >= 2 {
                out.push((wi as u32, cur));
            }
            out
        })
        .collect();
    for w in &mut ways {
        w.refs = Vec::new(); // no longer needed; frees ~half a gigabyte on a GB import
    }

    // Country of each way, from the midpoint of its first run.
    let mut way_mid: Vec<Option<Node>> = vec![None; ways.len()];
    for (wi, run) in &runs {
        way_mid[*wi as usize].get_or_insert(nodes[run[run.len() / 2] as usize].1);
    }
    ways.par_iter_mut().zip(&way_mid).for_each(|(w, mid)| {
        if let Some(m) = mid {
            let [lon, lat] = m.lon_lat();
            w.tags.country = countries.classify(lon, lat) as u8;
        }
    });

    // ---- graph vertices: way ends and every node used more than once ----------------------------
    let mut uses = vec![0u8; nodes.len()];
    for (_, run) in &runs {
        for (i, &n) in run.iter().enumerate() {
            let add = if i == 0 || i == run.len() - 1 { 2 } else { 1 };
            uses[n as usize] = uses[n as usize].saturating_add(add);
        }
    }
    let mut order: Vec<u32> = (0..nodes.len() as u32).filter(|&i| uses[i as usize] >= 2).collect();
    order.par_sort_unstable_by_key(|&i| morton(nodes[i as usize].1));
    let mut vertex = vec![u32::MAX; nodes.len()];
    for (v, &i) in order.iter().enumerate() {
        vertex[i as usize] = v as u32;
    }
    let graph_nodes: Vec<Node> = order.iter().map(|&i| nodes[i as usize].1).collect();
    drop(uses);

    // ---- edges ----------------------------------------------------------------------------------
    let mut built: Vec<Built> = runs
        .par_iter()
        .flat_map_iter(|(wi, run)| {
            let mut out = Vec::new();
            let mut start = 0;
            for i in 1..run.len() {
                if vertex[run[i] as usize] == u32::MAX {
                    continue;
                }
                let pts: Vec<[f64; 2]> = run[start..=i].iter().map(|&n| nodes[n as usize].1.lon_lat()).collect();
                let length: f64 = pts.windows(2).map(|w| graph::haversine_m(w[0], w[1])).sum();
                let (ascent_m, descent_m) = dem.as_ref().map_or((0.0, 0.0), |d| d.climb(&pts, DEM_STEP_M, 0.0));
                out.push(Built {
                    from: vertex[run[start] as usize],
                    to: vertex[run[i] as usize],
                    interior: run[start + 1..i].iter().map(|&n| nodes[n as usize].1).collect(),
                    length_m: length as f32,
                    ascent_m,
                    descent_m,
                    way: *wi,
                });
                start = i;
            }
            out
        })
        .collect();
    built.par_sort_unstable_by_key(|b| (b.from, b.to, b.way));
    lap(&format!("built {} nodes, {} edges", graph_nodes.len(), built.len()), t);

    // ---- serialise ------------------------------------------------------------------------------
    let t = Instant::now();
    let mut strings = StringTable::default();
    let way_strings: Vec<(u32, u32)> = ways
        .iter()
        .map(|w| (strings.intern(&w.name), strings.intern(&w.ref_)))
        .collect();
    let mut geometry: Vec<u8> = Vec::with_capacity(built.len() * 8);
    let mut edges: Vec<EdgeRec> = Vec::with_capacity(built.len());
    for b in &built {
        let geom_off = u32::try_from(geometry.len()).context("geometry blob exceeds 4 GiB")?;
        graph::encode_interior(&mut geometry, graph_nodes[b.from as usize], &b.interior);
        let (name, ref_) = way_strings[b.way as usize];
        edges.push(EdgeRec {
            from: b.from,
            to: b.to,
            length_m: b.length_m,
            ascent_m: b.ascent_m,
            descent_m: b.descent_m,
            geom_off,
            name,
            ref_,
            tags: ways[b.way as usize].tags,
        });
    }
    drop(built);
    let strings = strings.into_blob();
    let graph_path = opts.out_dir.join("graph.bin");
    graph::write(
        &graph_path,
        &GraphData {
            nodes: &graph_nodes,
            edges: &edges,
            geometry: &geometry,
            strings: &strings,
        },
    )?;
    let graph_bytes = std::fs::metadata(&graph_path)?.len();
    lap(
        &format!("wrote {} ({:.0} MB)", graph_path.display(), graph_bytes as f64 / 1e6),
        t,
    );

    // ---- stats ----------------------------------------------------------------------------------
    let mut stats = Stats {
        source: opts
            .pbf
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        ways_kept: ways.len(),
        nodes: graph_nodes.len(),
        edges: edges.len(),
        has_elevation: dem.is_some(),
        graph_bytes,
        ..Default::default()
    };
    let rulings: Vec<routing::Ruling> = ways.par_iter().map(|w| legal.evaluate(&w.tags)).collect();
    {
        let add = |map: &mut BTreeMap<String, f64>, key: &str, km: f64| *map.entry(key.to_owned()).or_default() += km;
        for e in &edges {
            let km = f64::from(e.length_m) / 1000.0;
            let t = &e.tags;
            stats.total_km += km;
            add(&mut stats.km_by_rideable, legal.evaluate(t).verdict.rideable(), km);
            add(&mut stats.km_by_surface_class, t.surface_class().as_str(), km);
            add(&mut stats.km_by_country, t.country().as_str(), km);
            add(&mut stats.km_by_highway, t.highway().as_str(), km);
            if matches!(t.country(), Country::England | Country::Wales) {
                if t.highway() == Highway::Bridleway || t.designation() == Designation::PublicBridleway {
                    stats.bridleway_km_england_wales += km;
                }
                if matches!(t.designation(), Designation::RestrictedByway | Designation::Boat)
                    || t.highway() == Highway::Byway
                {
                    stats.byway_km_england_wales += km;
                }
            }
        }
    }
    drop((edges, geometry));

    // ---- path tiles -----------------------------------------------------------------------------
    if opts.tiles {
        let t = Instant::now();
        let features: Vec<tiles::Feature> = runs
            .par_iter()
            .filter_map(|(wi, run)| {
                let w = &ways[*wi as usize];
                let ruling = rulings[*wi as usize];
                Some(tiles::Feature {
                    id: w.id.max(0) as u64,
                    tags: w.tags,
                    name: &w.name,
                    ref_: &w.ref_,
                    verdict: ruling.verdict,
                    reason: ruling.reason,
                    min_zoom: tiles::min_zoom(&w.tags, ruling.verdict)?,
                    pts: run.iter().map(|&n| nodes[n as usize].1.lon_lat()).collect(),
                })
            })
            .collect();
        let tile_path = opts.out_dir.join("paths.mbtiles");
        let ts = tiles::write_mbtiles(&tile_path, &features)?;
        lap(
            &format!(
                "wrote {} ({} tiles, {:.0} MB)",
                tile_path.display(),
                ts.tiles,
                ts.bytes as f64 / 1e6
            ),
            t,
        );
        stats.tiles = Some(ts);
    }

    stats.seconds = started.elapsed().as_secs_f64();
    let round = |m: &mut BTreeMap<String, f64>| m.values_mut().for_each(|v| *v = (*v * 10.0).round() / 10.0);
    round(&mut stats.km_by_rideable);
    round(&mut stats.km_by_surface_class);
    round(&mut stats.km_by_country);
    round(&mut stats.km_by_highway);
    for v in [
        &mut stats.total_km,
        &mut stats.bridleway_km_england_wales,
        &mut stats.byway_km_england_wales,
        &mut stats.seconds,
    ] {
        *v = (*v * 10.0).round() / 10.0;
    }
    std::fs::write(
        opts.out_dir.join("import_stats.json"),
        serde_json::to_string_pretty(&stats)?,
    )?;
    Ok(stats)
}
