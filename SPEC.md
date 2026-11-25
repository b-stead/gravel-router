# Gravel Router — project spec

A local, self-hosted route-building and exploring tool for gravel riding in Great Britain.
Rust backend, Svelte frontend, OpenStreetMap path data, OS Open Zoomstack basemap, OS Terrain 50 elevation.
Runs entirely on the user's machine; no accounts, no external APIs at runtime.

This document is the brief for an AI coding agent. Work through the milestones in order; each has acceptance
criteria. Ask before deviating from a stated decision; otherwise make reasonable choices and note them in `DECISIONS.md`.

---

## 1. Why this exists

Strava's route builder (and most others) is road-first and ignores legal status, so it is poor at finding
off-road, unpaved, *legally rideable* routes. The goal is a map on which the user can **see** the rideable
off-road network (tracks, bridleways, byways, with surface where known) and **build** routes that prefer it,
with an elevation profile, a surface breakdown, and GPX export for a head unit / Strava upload.

## 2. Existing assets to reuse (do not re-download or regenerate)

All under `~/development/uk-map-poster/` (the earlier poster project). Reference these by path; copy nothing.

| Asset | Path | Notes |
|---|---|---|
| OS Open Zoomstack vector tiles | `data/OS_Open_Zoomstack.mbtiles` | 2.85 GB, z0–14, gzip MVT, EPSG:3857, TMS row order |
| OS GL styles, fonts, sprites | `viewer/styles/*.json`, `viewer/fonts/`, `viewer/sprites/` | Outdoor/Road/Light/Night; see `viewer/index.html` for how sources/glyphs/sprite are repointed and font-stack requests handled |
| Relief raster tiles | `viewer/tiles/{z}/{x}/{y}.png` | z5–11, hillshade + hypsometric tints; sea tiles absent (serve 204) |
| DEM | `data/dem_gb_50m.tif` | EPSG:27700, 50 m, float32, nodata −9999, sea stored as small negatives (treat ≤0 as sea); 13200×24600 |
| Poster vector layers | `data/poster.gpkg` | national_parks, nnr, boundaries, names, airports … (EPSG:27700) |
| Viewer GeoJSON layers | `viewer/data/*.geojson` | WGS84 copies of the above plus `poi_*.geojson` |
| POI layers | `data/poi/*.csv`, `data/poi/layers.json` | people, surf spots, MTB centres, seal colonies; `layers.json` holds colours/symbols |
| Reference server | `scripts/serve.py` | stdlib Python; shows the MBTiles tile query, TileJSON, font-stack fallback, 204-for-missing-tile behaviour to replicate |

## 3. New data

- **OpenStreetMap, Great Britain extract**: `https://download.geofabrik.de/europe/great-britain-latest.osm.pbf` (~1.9 GB).
  Provide `scripts/get_osm.sh` (curl, resumable, prints size). The user runs downloads themselves (the agent's shell may not reach that host).
- Country polygons for legal rules: derive from `data/poster.gpkg` layer `boundaries` (type = National) or ship a small simplified GeoJSON of England / Wales / Scotland in `data/countries.geojson`.

## 4. Architecture

```
gravel-router/
├── Cargo.toml                 # workspace
├── crates/
│   ├── osm-import/            # bin: .osm.pbf -> graph + path tiles + metadata
│   ├── graph/                 # lib: graph types, serialisation (mmap), spatial index
│   ├── routing/               # lib: cost model, profiles, A* / bidirectional Dijkstra
│   ├── dem/                   # lib: elevation lookup from a flat binary grid
│   └── server/                # bin: axum HTTP API + static file + tile serving
├── web/                       # SvelteKit (static adapter) frontend
├── profiles/                  # *.toml routing profiles (gravel.toml, road.toml, …)
├── data/                      # generated: graph.bin, paths.mbtiles, dem.bin, routes.sqlite
├── scripts/                   # get_osm.sh, dem_to_bin.py, dev.sh
├── SPEC.md                    # this file
└── DECISIONS.md               # agent's log of choices made
```

### 4.1 Rust backend

- Edition 2021, stable toolchain. Crates (suggested): `osmpbf` (PBF parsing), `rstar` (spatial index), `geo` / `geo-types`,
  `axum` + `tokio` (HTTP), `rusqlite` (MBTiles + routes DB, bundled feature), `serde`/`serde_json`, `toml`,
  `memmap2` (graph + DEM), `flate2` (gzip), `geozero` (MVT encoding), `rayon` (import parallelism), `tracing`.
- **No GDAL dependency.** The DEM is converted once by `scripts/dem_to_bin.py` (rasterio, which the poster project already has) into
  `data/dem.bin`: little-endian `f32` row-major grid + a JSON sidecar `{cols, rows, x0, y0, cell, nodata}` in EPSG:27700.
  The `dem` crate mmaps it and exposes `elevation(easting, northing) -> Option<f32>` with bilinear interpolation,
  plus WGS84 → OSGB36 conversion (implement the Helmert + Transverse Mercator maths directly, or use the `proj4rs` crate; accuracy of ~5 m is fine).

### 4.2 `osm-import`

Input: `great-britain-latest.osm.pbf`. Output: `data/graph.bin`, `data/paths.mbtiles`, `data/import_stats.json`.

1. **Way filter** — keep ways with `highway` in:
   `track, path, bridleway, cycleway, footway, byway, unclassified, tertiary, secondary, primary, residential, living_street, service, road, steps`
   (keep `primary`/`secondary` so routes can cross or briefly use them; cost model penalises). Drop `motorway*`, `trunk*` (except `trunk` with `bicycle=yes`), `construction`, `proposed`, `abandoned`.
2. **Tags to retain per edge** (as compact enums/bitflags, not strings): `highway`, `surface`, `tracktype`, `smoothness`, `designation`
   (`public_footpath`, `public_bridleway`, `restricted_byway`, `byway_open_to_all_traffic`, `core_path`), `access`, `bicycle`,
   `foot`, `sac_scale`, `mtb:scale`, `trail_visibility`, `name`, `ref`, `lit`, `maxspeed` (for road comfort), `oneway` (ignore for bicycles off-road; respect on roads unless `oneway:bicycle=no`).
3. **Graph** — nodes at way intersections and endpoints only (edge-contract intermediate nodes but keep their geometry on the edge);
   edges bidirectional unless one-way applies. Store: `from, to, length_m, attrs, geometry (delta-encoded i32 lon/lat ×1e7), ascent_m, descent_m, country`.
   Ascent/descent computed at import by sampling the DEM every 25 m along the edge.
   Country = England / Wales / Scotland by point-in-polygon of the edge midpoint.
4. **Serialisation** — a single `graph.bin` with CSR adjacency (`offsets: Vec<u32>`, `targets: Vec<u32>`, `edge_ids: Vec<u32>`) and
   edge/node tables, mmap-friendly (fixed-width records, geometry in a separate blob with offsets). Target: whole GB filtered graph
   < 1.5 GB on disk, loads in < 2 s via mmap, routes with ≤ 8 GB RAM.
5. **Path tiles** — write `paths.mbtiles` (MVT, z8–14, layer `paths`) containing every kept non-road way with properties:
   `highway, surface, tracktype, designation, rideable (allowed|uncertain|no), surface_class (paved|gravel|unpaved|unknown), name`.
   Simplify geometry per zoom. Roads are already in Zoomstack, so omit them from this layer.
6. Print stats: ways kept, nodes, edges, km by `rideable` and by `surface_class`, time taken. Target import time < 30 min on an M-series Mac.

### 4.3 Legal / rideability model (the core of the product)

Compute `rideable` per edge at import; the cost model and the map colouring both use it.

| Rule | England & Wales | Scotland |
|---|---|---|
| `access=private` / `access=no` (without `bicycle=yes`) | **no** | **no** |
| `bicycle=no` / `bicycle=dismount` | **no** | **no** (dismount: allowed, cost ×3) |
| `designation=public_footpath` (or `highway=footway` with no bicycle tag) | **no** | allowed (right of responsible access) |
| `designation=public_bridleway`, `restricted_byway`, `byway_open_to_all_traffic` | allowed | allowed |
| `highway=bridleway` / `cycleway` / `bicycle=yes|designated` | allowed | allowed |
| `highway=track` with no designation and no access tag | **uncertain** (private farm tracks are common) | allowed |
| `highway=path` with no designation | **uncertain** | allowed |
| `highway=steps` | no | no |
| public roads (`unclassified … primary`) | allowed | allowed |

Default profile treats *uncertain* as usable but with a cost penalty and a visual flag, so the user can see where a route depends on a
track of unknown status. Make the table data-driven (`profiles/legal.toml`) so the user can tune it.

### 4.4 Cost model and profiles

`profiles/*.toml`. Cost per edge = `length_m × f_highway × f_surface × f_legal × f_hills(+ascent)`; forbidden = infinite.

`gravel.toml` (default) — intent: *prefer unpaved tracks and bridleways, use lanes to link them, avoid busy roads, never footpaths in E&W.*

```toml
name = "Gravel"
[highway]      # multipliers
track = 0.8
bridleway = 0.85
byway = 0.85
path = 1.1
cycleway = 0.9
unclassified = 1.2
tertiary = 1.6
secondary = 2.5
primary = 4.0
residential = 1.3
service = 1.2
[surface]
gravel = 0.85      # gravel, fine_gravel, compacted
unpaved = 1.0      # ground, dirt, earth, unknown-on-track
paved = 1.15       # asphalt, concrete, paving_stones
rough = 1.6        # mud, sand, grass with tracktype grade4/5
[legal]
uncertain = 1.4
dismount = 3.0
[hills]
ascent_m_cost = 6.0        # extra metres of "length" per metre climbed
max_gradient_pct = 18      # edges steeper than this ×2
[misc]
sac_scale_hiking_or_worse = 2.5
mtb_scale_2_plus = 2.0
```

Also provide `road.toml` (classic road bike) and `direct.toml` (shortest). Profiles are hot-reloadable (watch the directory).

### 4.5 Routing

- Bidirectional Dijkstra with the profile cost; A* with a straight-line lower bound is acceptable. Contraction hierarchies are **out of scope** for v1.
- Multi-waypoint: route each leg independently and concatenate; support "via" points and "avoid this edge" (per-request edge blacklist for drag-to-reroute).
- Snap: nearest edge within 300 m using the rstar index; project onto the edge; split virtually at the projection point.
- Output: GeoJSON `LineString` (WGS84) with per-coordinate elevation (3rd ordinate), plus:
  `distance_m, ascent_m, descent_m, legs[], breakdown { by_rideable: {allowed, uncertain, no}, by_surface_class: {...}, by_highway: {...} } (all in metres)`,
  `segments[]` — runs of constant attributes with `[start_idx, end_idx, highway, surface_class, rideable, name]` for colouring the drawn route,
  `warnings[]` (e.g. "2.4 km on tracks of uncertain legal status", "uses primary road for 600 m").
- Performance target: a 100 km leg across the Chilterns < 2 s warm; first request may build caches.

### 4.6 HTTP API (axum, `http://localhost:8787`)

```
GET  /api/health
GET  /api/profiles                          -> [{id, name, description}]
POST /api/route   {waypoints:[[lon,lat],…], profile:"gravel", avoid_edges?:[u32]}  -> route (above)
GET  /api/snap?lon=&lat=                    -> {lon, lat, edge_id, name, highway, rideable}
GET  /api/elevation?lon=&lat=               -> {elevation_m}
POST /api/elevation/line  {coords:[[lon,lat],…]}  -> {samples:[{d_m, elev_m}], ascent_m, descent_m}
GET  /api/routes            list saved routes (id, name, distance_m, ascent_m, created, updated)
POST /api/routes            save {name, waypoints, profile, geometry, stats}
GET  /api/routes/:id        PUT /api/routes/:id   DELETE /api/routes/:id
GET  /api/routes/:id.gpx    GPX 1.1: <trk> with <ele>, <rtept> waypoints, name, desc (stats + profile); also /api/gpx (POST, unsaved)
GET  /tiles/zoomstack.json  TileJSON          GET /tiles/zoomstack/{z}/{x}/{y}.pbf   (from OS_Open_Zoomstack.mbtiles; gzip header; 204 if absent)
GET  /tiles/paths.json      TileJSON          GET /tiles/paths/{z}/{x}/{y}.pbf       (from paths.mbtiles)
GET  /tiles/relief/{z}/{x}/{y}.png            (poster relief PNGs; 204 if absent)
GET  /assets/styles/*.json  /assets/fonts/{stack}/{range}.pbf  /assets/sprites/*   (font-stack fallback: first font in the comma list that exists)
GET  /data/*.geojson        (poster layers + POIs)
GET  /                      SvelteKit static build
```

Routes DB: `data/routes.sqlite` (rusqlite). CORS open for localhost dev. All responses JSON except tiles/GPX.

### 4.7 Svelte frontend (`web/`)

SvelteKit + static adapter, TypeScript, MapLibre GL JS (v4+), no UI framework required (plain CSS, CSS variables, dark/light aware).

**Map**
- Base: OS Zoomstack styles (Outdoor default; Road/Light/Night switch) loaded from `/assets/styles/`, sources repointed to `/tiles/…`,
  `glyphs` → `/assets/fonts/{fontstack}/{range}.pbf?v=1`, `sprite` → `/assets/sprites/sprites`. Replace font `Arial Unicode MS Regular` with `Open Sans Regular`.
- Relief raster layer above the OS sea/land fills, opacity fading from 0.9 (z≤10) to 0 (z13).
- **Paths layer** (from `/tiles/paths`): line colour by `rideable`: allowed = green `#2e7d32`, uncertain = amber `#d98e04`, no = grey `#8a8a8a` dashed;
  line width by zoom; `surface_class` shown as line pattern/casing (paved solid, gravel dotted casing, unpaved plain, unknown lighter). Visible from z10.
  Hover shows a tooltip: name, highway, surface, designation, rideable with reason.
- Overlays (toggle panel): national parks, NNRs, POI layers from `/data/*.geojson` using the symbol/colour config in `data/poi/layers.json`
  (pins, wave, bike badges drawn to canvas as in the existing viewer).
- Controls: navigation, scale bar, coordinate readout (lat/lon, BNG easting/northing, grid ref), spot elevation on hover (debounced `/api/elevation`), URL hash for view state.

**Route builder** (left panel + map interaction)
- Click on map adds a waypoint (snapped; shows snap target); drag waypoint to move; click a waypoint to delete; drag the route line to insert a via point (reroute that leg only).
- Profile selector (from `/api/profiles`); changing it re-routes.
- Live stats: distance, ascent/descent, estimated time (user-set average speed), **surface breakdown bar** and **legal breakdown bar** (allowed / uncertain / not-rideable in metres and %), warnings list.
- **Elevation profile** chart (SVG, no heavy charting lib; d3-scale is fine): distance vs height; hover syncs a marker on the map; segments coloured by surface class under the curve.
- Route line on map coloured by segment (`rideable`), with a thin dark casing; waypoint markers numbered.
- Undo/redo for waypoint edits; keyboard: `Esc` cancel, `Backspace` remove last waypoint, `R` reverse route, `S` save.
- Save/load/rename/delete routes (sidebar list), duplicate, reverse. Export **GPX** (download) and copy-as-GeoJSON. Import a GPX/GeoJSON to display (not editable in v1).
- "Explore" mode toggle: hides the builder, maximises the path layer legend, adds a "show only unpaved + rideable" filter.

**Design** — compact, map-first, one accent colour for the route (`#ff5a1f`), waypoint pins in the same colour, panel widths 340 px, mobile not required in v1 but nothing should break at 1024 px wide.

## 5. Milestones and acceptance criteria

**M0 — Skeleton (½ day)**: workspace builds; `server` serves the SvelteKit shell, Zoomstack tiles, relief tiles, fonts/sprites/styles, `/data/*.geojson`; the map renders the OS Outdoor style with relief and POI layers at `localhost:8787`. *Accept:* visually matches the existing `viewer/index.html`.

**M1 — Import (1–2 days)**: `osm-import` produces `graph.bin` + `paths.mbtiles` + stats from the GB pbf in < 30 min; paths layer renders in the UI with the rideable colouring. *Accept:* Ridgeway (Oxfordshire) shows as allowed/byway; a known public footpath shows grey dashed; stats JSON totals plausible (E&W bridleway km in the tens of thousands).

**M2 — Routing (2–3 days)**: `/api/route` works with `gravel`, `road`, `direct`; snapping; multi-waypoint; breakdown + segments + warnings; `/api/elevation/line`. *Accept:* a 60 km loop from Twickenham to the Surrey Hills and back prefers bridleways/byways over roads, uses no footpaths, computes in < 2 s warm, and ascent agrees with the DEM within 5%.

**M3 — Route builder UI (2–3 days)**: waypoints, drag-to-reroute, stats, elevation profile, segment colouring, save/load, GPX export. *Accept:* exported GPX opens in Garmin Connect / Strava with correct distance and elevation; a saved route survives server restart.

**M4 — Explore & polish (1–2 days)**: explore mode, hover tooltips, legend, profile hot-reload, `legal.toml` tuning, dark mode, DECISIONS.md complete, `scripts/dev.sh` one-command start.

**Out of scope for v1**: turn-by-turn, contraction hierarchies, multi-user/auth, mobile layout, editing imported GPX, live Strava sync, offline PWA.

## 6. Testing

- Unit: cost model (table-driven), legal rules per country, GPX writer (validate against the GPX 1.1 XSD), BNG conversion (known points: Ben Nevis summit, Greenwich).
- Integration: import a small fixture extract (e.g. a `.osm.pbf` clipped to the Surrey Hills with `osmium extract`) committed under `fixtures/` (< 20 MB); route tests run against it in CI.
- Frontend: Playwright smoke test — load map, add two waypoints, assert a route line and non-zero stats.

## 7. Conventions

- `cargo fmt`, `cargo clippy -D warnings`; `npm run check` clean.
- Log at `info` for imports and route timings; never log coordinates of saved routes at `info`.
- All geodata in WGS84 over the API; BNG only inside the DEM crate.
- Keep every data path configurable via `config.toml` (defaults point at the poster project paths above).
- Write `DECISIONS.md` entries as `date — decision — why — alternatives considered`.

## 8. Reference: how the existing viewer does things

Read `~/development/uk-map-poster/viewer/index.html` and `~/development/uk-map-poster/scripts/serve.py` before starting M0 — they contain the solved details (style repointing, font-stack fallback, 204 for missing relief tiles, TMS row flip `row = (1<<z) - 1 - y`, gzip `Content-Encoding` on MVT, relief fade with zoom, POI badge drawing, BNG grid-reference maths).
