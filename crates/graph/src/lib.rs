//! Routing graph: fixed-width node/edge tables, CSR adjacency, edge geometry and a grid spatial
//! index, all in one file that is memory-mapped and used in place.
//!
//! Layout of `graph.bin` (little-endian, every section 8-byte aligned):
//! `Header` · nodes `[Node]` · edges `[EdgeRec]` · CSR offsets `[u32; nodes+1]` · adjacency `[Adj]` ·
//! geometry blob · string blob · grid offsets `[u32; cells+1]` · grid edge ids `[u32]`.

pub mod tags;

use bytemuck::{Pod, Zeroable};
use memmap2::Mmap;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};
pub use tags::EdgeTags;

pub const MAGIC: [u8; 8] = *b"GRAVELG\0";
pub const VERSION: u32 = 1;
/// Coordinates are stored as degrees × 1e7 in `i32`.
pub const COORD_SCALE: f64 = 1e7;

#[derive(Debug, thiserror::Error)]
pub enum GraphError {
    #[error("{0}: {1}")]
    Io(String, #[source] std::io::Error),
    #[error("{0} is not a graph file (bad magic)")]
    Magic(String),
    #[error("{path} is graph format v{found}, this build reads v{VERSION}; re-run osm-import")]
    Version { path: String, found: u32 },
    #[error("{0} is truncated or corrupt")]
    Corrupt(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Node {
    pub lon: i32,
    pub lat: i32,
}

impl Node {
    pub fn new(lon: f64, lat: f64) -> Self {
        Self {
            lon: (lon * COORD_SCALE).round() as i32,
            lat: (lat * COORD_SCALE).round() as i32,
        }
    }
    pub fn lon_lat(&self) -> [f64; 2] {
        [self.lon as f64 / COORD_SCALE, self.lat as f64 / COORD_SCALE]
    }
}

/// One undirected edge (48 bytes). Direction-dependent values are stored for `from -> to`.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct EdgeRec {
    pub from: u32,
    pub to: u32,
    pub length_m: f32,
    /// Metres climbed travelling `from -> to`.
    pub ascent_m: f32,
    /// Metres descended travelling `from -> to`.
    pub descent_m: f32,
    /// Byte offset of the interior points in the geometry blob; the run ends at the next edge's offset.
    pub geom_off: u32,
    /// Offsets into the string blob; 0 = none.
    pub name: u32,
    pub ref_: u32,
    pub tags: EdgeTags,
}

/// Adjacency entry: the neighbouring node and the edge used to reach it.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Adj {
    pub target: u32,
    /// `edge_id << 1 | reversed`, where `reversed` means the edge is traversed `to -> from`.
    pub edge_dir: u32,
}

impl Adj {
    pub fn edge(&self) -> u32 {
        self.edge_dir >> 1
    }
    pub fn reversed(&self) -> bool {
        self.edge_dir & 1 == 1
    }
}

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
struct Section {
    offset: u64,
    bytes: u64,
}

#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
struct Header {
    magic: [u8; 8],
    version: u32,
    _pad: u32,
    grid: Grid,
    nodes: Section,
    edges: Section,
    csr_offsets: Section,
    adjacency: Section,
    geometry: Section,
    strings: Section,
    grid_offsets: Section,
    grid_edges: Section,
}

/// Regular lon/lat grid; each cell lists the edges whose geometry passes through it.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Grid {
    pub lon0: f64,
    pub lat0: f64,
    pub dlon: f64,
    pub dlat: f64,
    pub cols: u32,
    pub rows: u32,
}

/// ~550 m cells at British latitudes.
const GRID_DLON: f64 = 0.008;
const GRID_DLAT: f64 = 0.005;

impl Grid {
    fn cell(&self, lon: f64, lat: f64) -> Option<(u32, u32)> {
        let c = ((lon - self.lon0) / self.dlon).floor();
        let r = ((lat - self.lat0) / self.dlat).floor();
        (c >= 0.0 && r >= 0.0 && c < self.cols as f64 && r < self.rows as f64).then_some((c as u32, r as u32))
    }
    fn index(&self, col: u32, row: u32) -> usize {
        row as usize * self.cols as usize + col as usize
    }
}

// ---- geometry codec ------------------------------------------------------------------------------

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn get_varint(buf: &[u8], pos: &mut usize) -> u64 {
    let (mut v, mut shift) = (0u64, 0);
    while let Some(&b) = buf.get(*pos) {
        *pos += 1;
        v |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    v
}

fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

fn unzigzag(v: u64) -> i64 {
    (v >> 1) as i64 ^ -((v & 1) as i64)
}

/// Append the interior points of an edge (everything between its end nodes) as zig-zag varint
/// deltas, starting from the `from` node.
pub fn encode_interior(out: &mut Vec<u8>, from: Node, interior: &[Node]) {
    let mut prev = from;
    for p in interior {
        put_varint(out, zigzag(i64::from(p.lon) - i64::from(prev.lon)));
        put_varint(out, zigzag(i64::from(p.lat) - i64::from(prev.lat)));
        prev = *p;
    }
}

fn decode_interior(buf: &[u8], from: Node, out: &mut Vec<Node>) {
    let (mut pos, mut prev) = (0, from);
    while pos < buf.len() {
        let dlon = unzigzag(get_varint(buf, &mut pos));
        let dlat = unzigzag(get_varint(buf, &mut pos));
        prev = Node {
            lon: (i64::from(prev.lon) + dlon) as i32,
            lat: (i64::from(prev.lat) + dlat) as i32,
        };
        out.push(prev);
    }
}

/// Great-circle distance in metres between two `[lon, lat]` points.
pub fn haversine_m(a: [f64; 2], b: [f64; 2]) -> f64 {
    const R: f64 = 6_371_008.8;
    let (la1, la2) = (a[1].to_radians(), b[1].to_radians());
    let (dla, dlo) = (la2 - la1, (b[0] - a[0]).to_radians());
    let h = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
    2.0 * R * h.sqrt().asin()
}

// ---- writer --------------------------------------------------------------------------------------

/// Everything `osm-import` hands over. `edges[i].geom_off` must index into `geometry`, in edge order.
pub struct GraphData<'a> {
    pub nodes: &'a [Node],
    pub edges: &'a [EdgeRec],
    pub geometry: &'a [u8],
    /// Length-prefixed strings; offset 0 must be the empty string.
    pub strings: &'a [u8],
}

/// Interning writer for the string blob (u8 length prefix, UTF-8, truncated at a char boundary).
pub struct StringTable {
    blob: Vec<u8>,
    index: std::collections::HashMap<String, u32>,
}

impl Default for StringTable {
    fn default() -> Self {
        Self {
            blob: vec![0],
            index: Default::default(),
        }
    }
}

impl StringTable {
    pub fn intern(&mut self, s: &str) -> u32 {
        if s.is_empty() {
            return 0;
        }
        if let Some(&off) = self.index.get(s) {
            return off;
        }
        let mut end = s.len().min(255);
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        let off = self.blob.len() as u32;
        self.blob.push(end as u8);
        self.blob.extend_from_slice(&s.as_bytes()[..end]);
        self.index.insert(s.to_owned(), off);
        off
    }
    pub fn into_blob(self) -> Vec<u8> {
        self.blob
    }
}

fn geometry_range(edges: &[EdgeRec], geom_len: usize, e: usize) -> std::ops::Range<usize> {
    let end = edges.get(e + 1).map_or(geom_len, |n| n.geom_off as usize);
    edges[e].geom_off as usize..end
}

fn edge_points(d: &GraphData, e: usize, out: &mut Vec<Node>) {
    let rec = &d.edges[e];
    out.clear();
    out.push(d.nodes[rec.from as usize]);
    decode_interior(&d.geometry[geometry_range(d.edges, d.geometry.len(), e)], out[0], out);
    out.push(d.nodes[rec.to as usize]);
}

fn build_grid(d: &GraphData) -> (Grid, Vec<u32>, Vec<u32>) {
    let (mut lo, mut hi) = ([i32::MAX; 2], [i32::MIN; 2]);
    for n in d.nodes {
        lo = [lo[0].min(n.lon), lo[1].min(n.lat)];
        hi = [hi[0].max(n.lon), hi[1].max(n.lat)];
    }
    if d.nodes.is_empty() {
        (lo, hi) = ([0; 2], [0; 2]);
    }
    // Interior points can poke slightly outside the node bounding box; pad by one cell.
    let lon0 = lo[0] as f64 / COORD_SCALE - GRID_DLON;
    let lat0 = lo[1] as f64 / COORD_SCALE - GRID_DLAT;
    let grid = Grid {
        lon0,
        lat0,
        dlon: GRID_DLON,
        dlat: GRID_DLAT,
        cols: ((hi[0] as f64 / COORD_SCALE - lon0) / GRID_DLON).ceil() as u32 + 2,
        rows: ((hi[1] as f64 / COORD_SCALE - lat0) / GRID_DLAT).ceil() as u32 + 2,
    };

    // (cell, edge) pairs: every cell touched by a densely sampled walk along the edge.
    let mut pairs: Vec<(u32, u32)> = Vec::with_capacity(d.edges.len() * 2);
    let mut pts = Vec::new();
    for e in 0..d.edges.len() {
        edge_points(d, e, &mut pts);
        let first = pairs.len();
        for w in pts.windows(2) {
            let (a, b) = (w[0].lon_lat(), w[1].lon_lat());
            let steps = (((b[0] - a[0]).abs() / grid.dlon).max((b[1] - a[1]).abs() / grid.dlat) * 2.0)
                .ceil()
                .max(1.0);
            for i in 0..=steps as u32 {
                let t = f64::from(i) / steps;
                if let Some((c, r)) = grid.cell(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t) {
                    let cell = grid.index(c, r) as u32;
                    if !pairs[first..].iter().rev().take(4).any(|p| p.0 == cell) {
                        pairs.push((cell, e as u32));
                    }
                }
            }
        }
    }
    pairs.sort_unstable();
    pairs.dedup();
    let cells = grid.cols as usize * grid.rows as usize;
    let mut offsets = vec![0u32; cells + 1];
    for &(c, _) in &pairs {
        offsets[c as usize + 1] += 1;
    }
    for i in 0..cells {
        offsets[i + 1] += offsets[i];
    }
    (grid, offsets, pairs.into_iter().map(|p| p.1).collect())
}

fn build_csr(d: &GraphData) -> (Vec<u32>, Vec<Adj>) {
    let n = d.nodes.len();
    let mut offsets = vec![0u32; n + 1];
    for e in d.edges {
        offsets[e.from as usize + 1] += 1;
        offsets[e.to as usize + 1] += 1;
    }
    for i in 0..n {
        offsets[i + 1] += offsets[i];
    }
    let mut cursor: Vec<u32> = offsets[..n].to_vec();
    let mut adj = vec![Adj::zeroed(); d.edges.len() * 2];
    for (i, e) in d.edges.iter().enumerate() {
        let id = (i as u32) << 1;
        adj[cursor[e.from as usize] as usize] = Adj {
            target: e.to,
            edge_dir: id,
        };
        cursor[e.from as usize] += 1;
        adj[cursor[e.to as usize] as usize] = Adj {
            target: e.from,
            edge_dir: id | 1,
        };
        cursor[e.to as usize] += 1;
    }
    (offsets, adj)
}

/// Write `graph.bin`, deriving the CSR adjacency and the spatial grid.
pub fn write(path: &Path, d: &GraphData) -> Result<(), GraphError> {
    assert!(d.edges.len() < (1 << 31), "edge ids must fit in 31 bits");
    let io = |e| GraphError::Io(path.display().to_string(), e);
    let (csr_offsets, adjacency) = build_csr(d);
    let (grid, grid_offsets, grid_edges) = build_grid(d);

    let sections: [&[u8]; 8] = [
        bytemuck::cast_slice(d.nodes),
        bytemuck::cast_slice(d.edges),
        bytemuck::cast_slice(&csr_offsets),
        bytemuck::cast_slice(&adjacency),
        d.geometry,
        d.strings,
        bytemuck::cast_slice(&grid_offsets),
        bytemuck::cast_slice(&grid_edges),
    ];
    let pad = |n: u64| (8 - n % 8) % 8;
    let mut at = std::mem::size_of::<Header>() as u64;
    let mut table = [Section::zeroed(); 8];
    for (t, s) in table.iter_mut().zip(sections) {
        *t = Section {
            offset: at,
            bytes: s.len() as u64,
        };
        at += s.len() as u64 + pad(s.len() as u64);
    }
    let header = Header {
        magic: MAGIC,
        version: VERSION,
        _pad: 0,
        grid,
        nodes: table[0],
        edges: table[1],
        csr_offsets: table[2],
        adjacency: table[3],
        geometry: table[4],
        strings: table[5],
        grid_offsets: table[6],
        grid_edges: table[7],
    };
    let tmp = path.with_extension("bin.tmp");
    let mut w = BufWriter::with_capacity(1 << 20, File::create(&tmp).map_err(io)?);
    w.write_all(bytemuck::bytes_of(&header)).map_err(io)?;
    for s in sections {
        w.write_all(s).map_err(io)?;
        w.write_all(&[0u8; 8][..pad(s.len() as u64) as usize]).map_err(io)?;
    }
    w.into_inner().map_err(|e| io(e.into_error()))?.sync_all().map_err(io)?;
    std::fs::rename(&tmp, path).map_err(io)
}

// ---- reader --------------------------------------------------------------------------------------

/// A memory-mapped graph. All accessors borrow straight from the mapping.
pub struct Graph {
    map: Mmap,
    header: Header,
}

impl Graph {
    pub fn open(path: &Path) -> Result<Self, GraphError> {
        let name = path.display().to_string();
        let file = File::open(path).map_err(|e| GraphError::Io(name.clone(), e))?;
        // SAFETY: opened read-only; the importer replaces the file atomically by rename, so an
        // existing mapping keeps seeing the old inode.
        let map = unsafe { Mmap::map(&file) }.map_err(|e| GraphError::Io(name.clone(), e))?;
        let hsize = std::mem::size_of::<Header>();
        if map.len() < hsize || map[..8] != MAGIC {
            return Err(GraphError::Magic(name));
        }
        let header: Header = bytemuck::pod_read_unaligned(&map[..hsize]);
        if header.version != VERSION {
            return Err(GraphError::Version {
                path: name,
                found: header.version,
            });
        }
        let g = Self { map, header };
        let h = &g.header;
        let ok = [
            (h.nodes, 8),
            (h.edges, 48),
            (h.csr_offsets, 4),
            (h.adjacency, 8),
            (h.geometry, 1),
            (h.strings, 1),
            (h.grid_offsets, 4),
            (h.grid_edges, 4),
        ]
        .iter()
        .all(|(s, width)| s.offset % 8 == 0 && s.bytes % width == 0 && s.offset + s.bytes <= g.map.len() as u64);
        if !ok || g.csr_offsets().len() != g.num_nodes() + 1 {
            return Err(GraphError::Corrupt(name));
        }
        Ok(g)
    }

    fn section<T: Pod>(&self, s: Section) -> &[T] {
        bytemuck::cast_slice(&self.map[s.offset as usize..(s.offset + s.bytes) as usize])
    }

    pub fn nodes(&self) -> &[Node] {
        self.section(self.header.nodes)
    }
    pub fn edges(&self) -> &[EdgeRec] {
        self.section(self.header.edges)
    }
    fn csr_offsets(&self) -> &[u32] {
        self.section(self.header.csr_offsets)
    }
    fn adjacency(&self) -> &[Adj] {
        self.section(self.header.adjacency)
    }
    fn geometry(&self) -> &[u8] {
        self.section(self.header.geometry)
    }
    fn strings(&self) -> &[u8] {
        self.section(self.header.strings)
    }
    pub fn num_nodes(&self) -> usize {
        self.nodes().len()
    }
    pub fn num_edges(&self) -> usize {
        self.edges().len()
    }
    pub fn file_bytes(&self) -> usize {
        self.map.len()
    }

    /// Edges incident to `node`, in both directions regardless of one-way rules.
    pub fn neighbours(&self, node: u32) -> &[Adj] {
        let o = self.csr_offsets();
        &self.adjacency()[o[node as usize] as usize..o[node as usize + 1] as usize]
    }

    fn string(&self, off: u32) -> &str {
        let s = self.strings();
        let Some(&len) = s.get(off as usize) else { return "" };
        s.get(off as usize + 1..off as usize + 1 + len as usize)
            .and_then(|b| std::str::from_utf8(b).ok())
            .unwrap_or("")
    }
    pub fn name(&self, edge: u32) -> &str {
        self.string(self.edges()[edge as usize].name)
    }
    pub fn ref_(&self, edge: u32) -> &str {
        self.string(self.edges()[edge as usize].ref_)
    }

    /// Full polyline of an edge as `[lon, lat]`, ordered `from -> to`.
    pub fn edge_geometry(&self, edge: u32) -> Vec<[f64; 2]> {
        let edges = self.edges();
        let rec = &edges[edge as usize];
        let from = self.nodes()[rec.from as usize];
        let mut pts = vec![from];
        let geom = self.geometry();
        decode_interior(&geom[geometry_range(edges, geom.len(), edge as usize)], from, &mut pts);
        pts.push(self.nodes()[rec.to as usize]);
        pts.iter().map(Node::lon_lat).collect()
    }

    /// Candidate edges within roughly `radius_m` of a point (a superset; callers measure exactly).
    /// Ids may repeat when an edge spans several cells.
    pub fn edges_near(&self, lon: f64, lat: f64, radius_m: f64) -> impl Iterator<Item = u32> + '_ {
        let g = self.header.grid;
        let dlat = radius_m / 111_320.0;
        let dlon = dlat / lat.to_radians().cos().max(0.2);
        let clamp = |v: f64, n: u32| v.floor().clamp(0.0, f64::from(n.max(1) - 1)) as u32;
        let (c0, c1) = (
            clamp((lon - dlon - g.lon0) / g.dlon, g.cols),
            clamp((lon + dlon - g.lon0) / g.dlon, g.cols),
        );
        let (r0, r1) = (
            clamp((lat - dlat - g.lat0) / g.dlat, g.rows),
            clamp((lat + dlat - g.lat0) / g.dlat, g.rows),
        );
        let offsets: &[u32] = self.section(self.header.grid_offsets);
        let ids: &[u32] = self.section(self.header.grid_edges);
        (r0..=r1).flat_map(move |r| {
            (c0..=c1).flat_map(move |c| {
                let i = g.index(c, r);
                ids[offsets[i] as usize..offsets[i + 1] as usize].iter().copied()
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(from: u32, to: u32, geom_off: u32, name: u32) -> EdgeRec {
        EdgeRec {
            from,
            to,
            geom_off,
            name,
            ..Zeroable::zeroed()
        }
    }

    #[test]
    fn write_then_read_round_trips() {
        let nodes = [
            Node::new(-0.30, 51.20),
            Node::new(-0.29, 51.21),
            Node::new(-0.25, 51.25),
        ];
        let mut strings = StringTable::default();
        let ridge = strings.intern("Ridge Way");
        assert_eq!(strings.intern("Ridge Way"), ridge);
        let interior = [Node::new(-0.296, 51.203), Node::new(-0.293, 51.208)];
        let mut geometry = Vec::new();
        encode_interior(&mut geometry, nodes[0], &interior);
        let second = geometry.len() as u32;
        let edges = [rec(0, 1, 0, ridge), rec(1, 2, second, 0)];
        let blob = strings.into_blob();

        let dir = std::env::temp_dir().join(format!("graph-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("graph.bin");
        write(
            &path,
            &GraphData {
                nodes: &nodes,
                edges: &edges,
                geometry: &geometry,
                strings: &blob,
            },
        )
        .unwrap();

        let g = Graph::open(&path).unwrap();
        assert_eq!((g.num_nodes(), g.num_edges()), (3, 2));
        assert_eq!(g.name(0), "Ridge Way");
        assert_eq!(g.name(1), "");
        let geom = g.edge_geometry(0);
        assert_eq!(geom.len(), 4);
        assert!((geom[1][0] + 0.296).abs() < 1e-9 && (geom[2][1] - 51.208).abs() < 1e-9);
        assert_eq!(g.edge_geometry(1).len(), 2);

        let n1: Vec<_> = g
            .neighbours(1)
            .iter()
            .map(|a| (a.target, a.edge(), a.reversed()))
            .collect();
        assert_eq!(n1, vec![(0, 0, true), (2, 1, false)]);

        let near: Vec<u32> = g.edges_near(-0.2945, 51.2055, 300.0).collect();
        assert!(near.contains(&0) && !near.contains(&1));
        let far: Vec<u32> = g.edges_near(-0.27, 51.23, 300.0).collect();
        assert!(far.contains(&1), "long straight edge must be found mid-span");
        assert_eq!(g.edges_near(10.0, 10.0, 300.0).count(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn haversine_is_sane() {
        let d = haversine_m([-0.1, 51.5], [-0.1, 51.6]);
        assert!((d - 11_119.5).abs() < 5.0, "{d}");
    }
}
