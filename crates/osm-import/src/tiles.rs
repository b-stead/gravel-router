//! `paths.mbtiles`: gzip'd Mapbox Vector Tiles (layer `paths`, z8–14) of the off-road network,
//! designed for a cyclist planning a route — see `min_zoom` for what appears when.
//!
//! The MVT protobuf is written by hand; the format is a handful of varint fields.

use anyhow::Context;
use flate2::{write::GzEncoder, Compression};
use graph::tags::{EdgeTags, FootwayKind, Highway, ServiceKind};
use rayon::prelude::*;
use routing::Verdict;
use std::{collections::HashMap, io::Write, path::Path};

pub const MIN_ZOOM: u8 = 8;
pub const MAX_ZOOM: u8 = 14;
const EXTENT: i64 = 4096;
/// Geometry is kept this far outside the tile so line joins and caps do not show at tile edges.
const BUFFER: i64 = 64;

pub struct Feature<'a> {
    pub id: u64,
    pub tags: EdgeTags,
    pub name: &'a str,
    pub ref_: &'a str,
    pub verdict: Verdict,
    pub reason: &'a str,
    /// WGS84 `[lon, lat]`.
    pub pts: Vec<[f64; 2]>,
    pub min_zoom: u8,
}

/// The lowest zoom a way is drawn at, or `None` to leave it out of the layer altogether.
///
/// * z8–9: definitely rideable off-road ways — bridleways, byways, cycleways, allowed tracks
/// * z10–11: plus allowed paths and everything of uncertain status
/// * z12+: plus ways you may not ride (grey) and minor service roads
/// * never: roads (the base map draws them), pavements, crossings, driveways, parking aisles
pub fn min_zoom(t: &EdgeTags, verdict: Verdict) -> Option<u8> {
    let hw = t.highway();
    if matches!(t.footway(), FootwayKind::Sidewalk | FootwayKind::Crossing) {
        return None;
    }
    if hw == Highway::Service {
        return match t.service() {
            ServiceKind::Driveway | ServiceKind::ParkingAisle => None,
            _ => Some(12),
        };
    }
    if hw.is_road() {
        return None;
    }
    Some(match verdict {
        Verdict::No if hw == Highway::Steps => 13,
        Verdict::No => 12,
        Verdict::Uncertain => 10,
        Verdict::Allowed | Verdict::Dismount => match hw {
            Highway::Footway => 11,
            Highway::Path | Highway::Steps => 10,
            _ => 8,
        },
    })
}

// ---- projection, simplification, clipping ----------------------------------------------------

/// Web-Mercator world coordinates in [0, 1).
fn world(p: [f64; 2]) -> [f64; 2] {
    let lat = p[1].clamp(-85.0511, 85.0511).to_radians();
    [
        (p[0] + 180.0) / 360.0,
        (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0,
    ]
}

fn simplify(pts: &[[i64; 2]], tol: f64, out: &mut Vec<[i64; 2]>) {
    out.clear();
    if pts.len() <= 2 || tol <= 0.0 {
        out.extend_from_slice(pts);
        return;
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (pa, pb) = (pts[a], pts[b]);
        let (dx, dy) = ((pb[0] - pa[0]) as f64, (pb[1] - pa[1]) as f64);
        let len2 = dx * dx + dy * dy;
        let (mut worst, mut at) = (0.0f64, a);
        for (i, p) in pts.iter().enumerate().take(b).skip(a + 1) {
            let (px, py) = ((p[0] - pa[0]) as f64, (p[1] - pa[1]) as f64);
            let d2 = if len2 == 0.0 {
                px * px + py * py
            } else {
                let t = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
                (px - t * dx).powi(2) + (py - t * dy).powi(2)
            };
            if d2 > worst {
                (worst, at) = (d2, i);
            }
        }
        if worst > tol * tol {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
    out.extend(pts.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| *p));
}

/// Liang–Barsky: the parameter range of segment a→b inside the rectangle, if any.
fn clip_segment(a: [f64; 2], b: [f64; 2], lo: [f64; 2], hi: [f64; 2]) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for axis in 0..2 {
        let d = b[axis] - a[axis];
        for (p, q) in [(-d, a[axis] - lo[axis]), (d, hi[axis] - a[axis])] {
            if p == 0.0 {
                if q < 0.0 {
                    return None;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
            }
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// Clip a polyline (global tile-extent units) to one tile plus buffer; returns the surviving parts
/// in tile-local coordinates.
fn clip_line(pts: &[[i64; 2]], tx: i64, ty: i64) -> Vec<Vec<[i32; 2]>> {
    let origin = [tx * EXTENT, ty * EXTENT];
    let lo = [(origin[0] - BUFFER) as f64, (origin[1] - BUFFER) as f64];
    let hi = [
        (origin[0] + EXTENT + BUFFER) as f64,
        (origin[1] + EXTENT + BUFFER) as f64,
    ];
    let local = |p: [f64; 2]| {
        [
            (p[0] - origin[0] as f64).round() as i32,
            (p[1] - origin[1] as f64).round() as i32,
        ]
    };
    let mut parts: Vec<Vec<[i32; 2]>> = Vec::new();
    let mut open = false;
    for w in pts.windows(2) {
        let (a, b) = ([w[0][0] as f64, w[0][1] as f64], [w[1][0] as f64, w[1][1] as f64]);
        let Some((t0, t1)) = clip_segment(a, b, lo, hi) else {
            open = false;
            continue;
        };
        let at = |t: f64| local([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        if !open || t0 > 0.0 {
            parts.push(vec![at(t0)]);
        }
        let part = parts.last_mut().unwrap();
        let end = at(t1);
        if part.last() != Some(&end) {
            part.push(end);
        }
        open = t1 >= 1.0;
    }
    parts.retain(|p| p.len() >= 2);
    parts
}

// ---- protobuf ------------------------------------------------------------------------------------

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn field_varint(out: &mut Vec<u8>, field: u32, v: u64) {
    varint(out, u64::from(field << 3));
    varint(out, v);
}

fn field_bytes(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    varint(out, u64::from(field << 3 | 2));
    varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn packed(values: &[u32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(values.len() * 2);
    for &v in values {
        varint(&mut b, u64::from(v));
    }
    b
}

fn zigzag(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

/// MVT geometry commands for a multi-linestring.
fn geometry_commands(parts: &[Vec<[i32; 2]>]) -> Vec<u32> {
    let mut cmds = Vec::new();
    let mut cursor = [0i32; 2];
    for part in parts {
        cmds.push(1 << 3 | 1); // MoveTo ×1
        cmds.push(zigzag(part[0][0] - cursor[0]));
        cmds.push(zigzag(part[0][1] - cursor[1]));
        cmds.push(((part.len() - 1) as u32) << 3 | 2); // LineTo ×(n-1)
        for w in part.windows(2) {
            cmds.push(zigzag(w[1][0] - w[0][0]));
            cmds.push(zigzag(w[1][1] - w[0][1]));
        }
        cursor = *part.last().unwrap();
    }
    cmds
}

const KEYS: [&str; 9] = [
    "highway",
    "surface",
    "tracktype",
    "designation",
    "rideable",
    "surface_class",
    "name",
    "ref",
    "reason",
];
const TRACKTYPES: [&str; 6] = ["", "grade1", "grade2", "grade3", "grade4", "grade5"];

fn encode_tile(entries: &[Entry], features: &[Feature]) -> Vec<u8> {
    let mut layer = Vec::new();
    field_bytes(&mut layer, 1, b"paths");
    let mut values: Vec<&str> = Vec::new();
    let mut index: HashMap<&str, u32> = HashMap::new();
    for e in entries {
        let f = &features[e.feature as usize];
        let props: [&str; 9] = [
            f.tags.highway().as_str(),
            f.tags.surface().as_str(),
            TRACKTYPES[f.tags.tracktype.min(5) as usize],
            f.tags.designation().as_str(),
            f.verdict.rideable(),
            f.tags.surface_class().as_str(),
            f.name,
            f.ref_,
            f.reason,
        ];
        let mut tags = Vec::with_capacity(18);
        for (k, v) in props.into_iter().enumerate().filter(|(_, v)| !v.is_empty()) {
            let vi = *index.entry(v).or_insert_with(|| {
                values.push(v);
                values.len() as u32 - 1
            });
            tags.extend([k as u32, vi]);
        }
        let mut feat = Vec::new();
        field_varint(&mut feat, 1, f.id);
        field_bytes(&mut feat, 2, &packed(&tags));
        field_varint(&mut feat, 3, 2); // LINESTRING
        field_bytes(&mut feat, 4, &packed(&e.geometry));
        field_bytes(&mut layer, 2, &feat);
    }
    for k in KEYS {
        field_bytes(&mut layer, 3, k.as_bytes());
    }
    for v in values {
        let mut val = Vec::with_capacity(v.len() + 2);
        field_bytes(&mut val, 1, v.as_bytes());
        field_bytes(&mut layer, 4, &val);
    }
    field_varint(&mut layer, 5, EXTENT as u64);
    field_varint(&mut layer, 15, 2);
    let mut tile = Vec::with_capacity(layer.len() + 8);
    field_bytes(&mut tile, 3, &layer);
    let mut gz = GzEncoder::new(Vec::with_capacity(tile.len() / 2), Compression::default());
    gz.write_all(&tile).expect("writing to a Vec cannot fail");
    gz.finish().expect("writing to a Vec cannot fail")
}

struct Entry {
    /// `x << 32 | y`
    tile: u64,
    feature: u32,
    geometry: Vec<u32>,
}

#[derive(Default, serde::Serialize)]
pub struct TileStats {
    pub tiles: u64,
    pub bytes: u64,
    pub largest_tile_bytes: u64,
    pub features_in_layer: u64,
}

/// Clip one feature into every tile it touches at zoom `z`.
fn tile_feature(idx: u32, world_pts: &[[f64; 2]], z: u8, out: &mut Vec<Entry>) {
    let scale = (1u64 << z) as f64 * EXTENT as f64;
    let mut pts: Vec<[i64; 2]> = Vec::with_capacity(world_pts.len());
    for p in world_pts {
        let q = [(p[0] * scale).round() as i64, (p[1] * scale).round() as i64];
        if pts.last() != Some(&q) {
            pts.push(q);
        }
    }
    if pts.len() < 2 {
        return;
    }
    if z < 12 {
        // drop specks shorter than ~1.5 screen pixels at low zoom
        let len: f64 = pts
            .windows(2)
            .map(|w| ((w[1][0] - w[0][0]) as f64).hypot((w[1][1] - w[0][1]) as f64))
            .sum();
        if len < 24.0 {
            return;
        }
    }
    let tol = match z {
        MAX_ZOOM => 0.0, // overzoomed to z18 on screen: keep full detail
        13 => 2.0,
        _ => 4.0,
    };
    let mut simple = Vec::new();
    simplify(&pts, tol, &mut simple);

    let (mut lo, mut hi) = ([i64::MAX; 2], [i64::MIN; 2]);
    for p in &simple {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    let max = (1i64 << z) - 1;
    let range = |a: i64, b: i64| {
        (
            (a - BUFFER).div_euclid(EXTENT).max(0),
            (b + BUFFER).div_euclid(EXTENT).min(max),
        )
    };
    let ((x0, x1), (y0, y1)) = (range(lo[0], hi[0]), range(lo[1], hi[1]));
    for tx in x0..=x1 {
        for ty in y0..=y1 {
            let parts = clip_line(&simple, tx, ty);
            if !parts.is_empty() {
                out.push(Entry {
                    tile: (tx as u64) << 32 | ty as u64,
                    feature: idx,
                    geometry: geometry_commands(&parts),
                });
            }
        }
    }
}

pub fn write_mbtiles(path: &Path, features: &[Feature]) -> anyhow::Result<TileStats> {
    let tmp = path.with_extension("mbtiles.tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut db = rusqlite::Connection::open(&tmp).with_context(|| tmp.display().to_string())?;
    db.execute_batch(
        "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA page_size=4096;
         CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )?;

    let world_pts: Vec<Vec<[f64; 2]>> = features
        .par_iter()
        .map(|f| f.pts.iter().map(|p| world(*p)).collect())
        .collect();
    let mut stats = TileStats {
        features_in_layer: features.len() as u64,
        ..Default::default()
    };

    for z in MIN_ZOOM..=MAX_ZOOM {
        let mut entries: Vec<Entry> = features
            .par_iter()
            .enumerate()
            .filter(|(_, f)| f.min_zoom <= z)
            .fold(Vec::new, |mut acc, (i, _)| {
                tile_feature(i as u32, &world_pts[i], z, &mut acc);
                acc
            })
            .reduce(Vec::new, |mut a, mut b| {
                if a.len() < b.len() {
                    std::mem::swap(&mut a, &mut b);
                }
                a.append(&mut b);
                a
            });
        // feature order inside a tile is draw order: keep it deterministic
        entries.par_sort_unstable_by_key(|e| (e.tile, e.feature));
        let groups: Vec<&[Entry]> = entries.chunk_by(|a, b| a.tile == b.tile).collect();
        let encoded: Vec<(u64, Vec<u8>)> = groups
            .par_iter()
            .map(|g| (g[0].tile, encode_tile(g, features)))
            .collect();

        let tx = db.transaction()?;
        {
            let mut ins = tx.prepare("INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)")?;
            for (tile, data) in &encoded {
                let (x, y) = ((tile >> 32) as u32, *tile as u32);
                ins.execute((z, x, (1u32 << z) - 1 - y, data))?;
                stats.tiles += 1;
                stats.bytes += data.len() as u64;
                stats.largest_tile_bytes = stats.largest_tile_bytes.max(data.len() as u64);
            }
        }
        tx.commit()?;
        tracing::info!("tiles z{z}: {} tiles, {} features placed", encoded.len(), entries.len());
    }

    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in features.iter().flat_map(|f| &f.pts) {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    if features.is_empty() {
        (lo, hi) = ([-8.7, 49.8], [1.8, 60.9]);
    }
    let fields: serde_json::Map<String, serde_json::Value> =
        KEYS.iter().map(|k| (k.to_string(), "String".into())).collect();
    let layers = serde_json::json!({ "vector_layers": [{
        "id": "paths", "description": "Off-road ways with legal status for cycling",
        "minzoom": MIN_ZOOM, "maxzoom": MAX_ZOOM, "fields": fields }] });
    let meta = [
        ("name", "Gravel Router paths".to_string()),
        ("format", "pbf".to_string()),
        ("type", "overlay".to_string()),
        ("version", "1".to_string()),
        ("minzoom", MIN_ZOOM.to_string()),
        ("maxzoom", MAX_ZOOM.to_string()),
        ("bounds", format!("{:.5},{:.5},{:.5},{:.5}", lo[0], lo[1], hi[0], hi[1])),
        ("attribution", "© OpenStreetMap contributors".to_string()),
        ("json", layers.to_string()),
    ];
    for (k, v) in meta {
        db.execute("INSERT INTO metadata VALUES (?1, ?2)", (k, v))?;
    }
    db.execute_batch("CREATE UNIQUE INDEX tile_index ON tiles (zoom_level, tile_column, tile_row);")?;
    db.close().map_err(|(_, e)| e)?;
    std::fs::rename(&tmp, path).with_context(|| path.display().to_string())?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    fn tags(hw: Highway) -> EdgeTags {
        EdgeTags {
            highway: hw as u8,
            ..EdgeTags::zeroed()
        }
    }

    #[test]
    fn zoom_tiers_follow_usefulness_to_a_cyclist() {
        use Verdict::*;
        assert_eq!(min_zoom(&tags(Highway::Bridleway), Allowed), Some(8));
        assert_eq!(min_zoom(&tags(Highway::Track), Allowed), Some(8));
        assert_eq!(min_zoom(&tags(Highway::Track), Uncertain), Some(10));
        assert_eq!(min_zoom(&tags(Highway::Path), Allowed), Some(10));
        assert_eq!(min_zoom(&tags(Highway::Footway), No), Some(12));
        assert_eq!(min_zoom(&tags(Highway::Steps), No), Some(13));
        assert_eq!(min_zoom(&tags(Highway::Tertiary), Allowed), None);
        assert_eq!(min_zoom(&tags(Highway::Service), Allowed), Some(12));
        let mut drive = tags(Highway::Service);
        drive.service = ServiceKind::Driveway as u8;
        assert_eq!(min_zoom(&drive, Uncertain), None);
        let mut pavement = tags(Highway::Footway);
        pavement.footway = FootwayKind::Sidewalk as u8;
        assert_eq!(min_zoom(&pavement, No), None);
    }

    #[test]
    fn clipping_splits_a_line_that_leaves_and_re_enters() {
        // a "V" dipping out of the bottom of tile (0,0) and coming back
        let pts = [[1000, 3000], [2000, 6000], [3000, 3000]];
        let parts = clip_line(&pts, 0, 0);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0][0], [1000, 3000]);
        assert_eq!(parts[0][1][1], 4096 + 64);
        assert_eq!(parts[1][1], [3000, 3000]);
        // the neighbouring tile below sees the tip as one part, in its own coordinates
        let below = clip_line(&pts, 0, 1);
        assert_eq!(below.len(), 1);
        assert_eq!(below[0][1], [2000, 6000 - 4096]);
        assert!(clip_line(&pts, 5, 5).is_empty());
    }

    #[test]
    fn simplify_keeps_corners_and_drops_collinear_points() {
        let pts = [[0, 0], [10, 1], [20, 0], [20, 50], [20, 100]];
        let mut out = Vec::new();
        simplify(&pts, 4.0, &mut out);
        assert_eq!(out, vec![[0, 0], [20, 0], [20, 100]]);
    }

    #[test]
    fn geometry_commands_match_the_spec_example() {
        // MVT spec 4.3.5.3: MoveTo(2,2) LineTo(2,10) LineTo(10,10)
        assert_eq!(
            geometry_commands(&[vec![[2, 2], [2, 10], [10, 10]]]),
            vec![9, 4, 4, 18, 0, 16, 16, 0]
        );
    }

    #[test]
    fn mbtiles_round_trip() {
        let pts = vec![[-0.3800, 51.2200], [-0.3700, 51.2250], [-0.3600, 51.2300]];
        let f = Feature {
            id: 42,
            tags: tags(Highway::Bridleway),
            name: "Test Lane",
            ref_: "",
            verdict: Verdict::Allowed,
            reason: "bridleway or cycleway",
            pts,
            min_zoom: 8,
        };
        let dir = std::env::temp_dir().join(format!("tiles-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("paths.mbtiles");
        let stats = write_mbtiles(&path, &[f]).unwrap();
        assert!(stats.tiles >= 7, "one or more tiles per zoom, got {}", stats.tiles);
        let db = rusqlite::Connection::open(&path).unwrap();
        // z14 tile containing the middle point: x = 8174, y = 5469 -> TMS row
        let (x, y) = (8174u32, 5469u32);
        let data: Vec<u8> = db
            .query_row(
                "SELECT tile_data FROM tiles WHERE zoom_level=14 AND tile_column=?1 AND tile_row=?2",
                (x, (1u32 << 14) - 1 - y),
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(&data[..2], &[0x1f, 0x8b], "tiles are gzip'd");
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&data[..]), &mut raw).unwrap();
        let text = String::from_utf8_lossy(&raw);
        for needle in ["paths", "Test Lane", "bridleway", "allowed", "rideable"] {
            assert!(text.contains(needle), "tile should mention {needle}");
        }
        let maxzoom: String = db
            .query_row("SELECT value FROM metadata WHERE name='maxzoom'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(maxzoom, "14");
        std::fs::remove_dir_all(&dir).ok();
    }
}
