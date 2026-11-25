# Decisions

Format: `date — decision — why — alternatives considered`.

## Agreed with the user before starting

- 2026-11-25 — Country polygons come from the OSM `admin_level=4` relations (England, Wales, Scotland), extracted once by `scripts/make_countries.sh` (osmium + shapely, simplified to ~40 m, 109 KB) and committed as `data/countries.geojson` — the `boundaries` layer in `poster.gpkg` is 29 unnamed linestrings and `land` is 47,527 unnamed polygons, so neither can label a point with a country — alternatives: hand-drawn border lines; a separate ONS download; assembling the relations inside `osm-import` on every run (a third pass over the PBF and a multipolygon assembler for a file that changes once a decade).
- 2026-11-25 — `bicycle=dismount` is *allowed* at the profile's `dismount` multiplier (×3) in every country, with a warning; `bicycle=no` is forbidden — SPEC §4.3 contradicted itself between the two country columns and `gravel.toml` — alternative: forbid dismount sections outright.
- 2026-11-25 — Rule precedence when tags conflict: explicit `bicycle=*`, then `designation`, then `access`, then the `highway` default; `permissive` counts as allowed — a private drive carrying a public bridleway is common and must stay rideable — alternative: most-restrictive-wins.
- 2026-11-25 — `footway=sidewalk` and `footway=crossing` are "no" in every country, including Scotland — the Scottish access right does not cover roadside pavements — alternative: follow the table literally and allow every Scottish footway.
- 2026-11-25 — The graph stores raw tags; `legal.toml` is evaluated when the server loads the graph and on hot-reload. Path-tile colours are baked at import and need a re-import to change — otherwise every legal tweak costs a ~30 min import — alternative: bake `rideable` into the graph as the spec literally says.
- 2026-11-25 — Path tiles are built for a cyclist planning a route: z8–9 definitely-rideable off-road ways only; z10–11 add uncertain tracks and paths; z12+ add "no" footpaths (grey) and other service ways. Sidewalks, driveways and parking aisles are never included — the user asked for the layer to be designed around route creation; everything-at-z8 would be unreadable and enormous — alternative: every kept non-road way at every zoom.
- 2026-11-25 — The agent downloads the OSM extract and installs `osmium-tool`; work runs M0–M4 without stopping, then the user reviews — user instruction.

## M0

- 2026-11-25 — `scripts/get_osm.sh` uses `curl -L` — the URL in the spec now answers with a 301 to `/europe/great-britain/…` — alternative: hard-code the new URL.
- 2026-11-25 — DEM sidecar is `data/dem.json` beside `dem.bin`; `x0`/`y0` are the west and north *edges*, samples sit at cell centres — matches the GeoTIFF's geotransform exactly — alternative: store cell-centre origins.
- 2026-11-25 — Elevations at or below 0 are clamped to 0 m rather than treated as missing — the source stores sea as small negatives and cannot distinguish it from land below sea level (the Fens); clamping is harmless for both — alternative: return null for ≤ 0, which would punch holes in profiles across the Fens.
- 2026-11-25 — WGS84 ↔ BNG is implemented directly (Helmert + OS Transverse Mercator series) in Rust and again in TypeScript for the coordinate readout — a few dozen lines, no `proj4rs`/`proj4js` dependency, agrees with pyproj to < 1 m at the test points — alternative: `proj4rs` and `proj4` from npm.
- 2026-11-25 — `scripts/dem_to_bin.py` is run with the poster project's virtualenv (`~/development/uk-map-poster/.venv/bin/python`) — the system Python has no rasterio.
- 2026-11-25 — MBTiles are read through a pool of 8 read-only SQLite connections inside `spawn_blocking` — simple, and tile reads are sub-millisecond — alternative: `r2d2`/`deadpool`.
- 2026-11-25 — The POI symbol config is served at `/data/poi_layers.json` straight from the poster project's `data/poi/layers.json` — the spec lists only `/data/*.geojson` but the frontend needs the config — alternative: a separate `/api/poi-layers` endpoint.
- 2026-11-25 — Zoomstack tiles are cached by the browser for a day; path tiles are `no-cache` — Zoomstack never changes, path tiles change on every import.
- 2026-11-25 — Frontend is SvelteKit 3 / Svelte 5 (runes) with MapLibre GL JS 6, client-rendered only (`ssr = false`, static adapter with an `index.html` fallback) — current versions at project start; the spec asks for MapLibre "v4+".
- 2026-11-25 — MapLibre's worker is bundled explicitly (`?worker&url` + `setWorkerUrl`) — v6 locates its worker relative to its own module URL, which a Vite build does not preserve, so the map failed to start in production builds.
- 2026-11-25 — In dev, Vite proxies `/api`, `/tiles`, `/assets` and `/data` to the Rust server on 8787 — one origin either way, so no CORS configuration is needed in the frontend.

## M1 — import

- 2026-11-25 — `graph.bin` stores raw tags as a 16-byte block of enums per edge (48-byte edge records), CSR adjacency, zig-zag varint geometry deltas for interior points only, and a length-prefixed string table. GB comes to 1.32 GB (12.1 M nodes, 14.9 M edges) and opens instantly by mmap — fixed-width records that `bytemuck` casts in place; no parsing at start-up — alternatives: fixed `i32` deltas as the spec literally says (about 200 MB larger); `rkyv`/`bincode` (a load step or a heavier dependency).
- 2026-11-25 — The spatial index is a lon/lat grid (0.008° × 0.005°, ~550 m cells) stored inside `graph.bin`, not an `rstar` R-tree — an R-tree over 15 M edges has to be rebuilt on every server start (seconds, ~1 GB); the grid is built once at import and mmapped. A 300 m snap reads at most 9 cells — alternative: `rstar` as the spec suggests, serialised or rebuilt.
- 2026-11-25 — Graph nodes are numbered along a Z-order (Morton) curve and edges sorted by `from` — neighbours in space are neighbours in memory, which matters for a search that touches hundreds of thousands of nodes — alternative: OSM id order.
- 2026-11-25 — Node coordinates are gathered with a bitset over the OSM id space (one bit per possible id, ~1.7 GB of lazily-touched virtual memory for GB) then sorted by id — membership tests during the parallel node pass must be O(1); peak RSS for the GB import is 8.3 GB — alternative: a hash set (slower and larger), or a sorted array with binary search per node.
- 2026-11-25 — Country is decided per way (midpoint) rather than per edge — a way's tags, and therefore its tile feature and its colour, are per way; ways that straddle the border are a handful — alternative: per-edge midpoints as the spec says, at the cost of map colour and routing disagreeing on those ways.
- 2026-11-25 — Per-edge ascent/descent uses raw 25 m DEM samples with no smoothing; route totals use a 2 m hysteresis — edges are short, so a threshold there would erase real gradient from the cost; over a whole route the unfiltered sum over-reads because a 50 m DEM ripples along contouring paths — alternative: one rule for both.
- 2026-11-25 — `trunk` is kept only with `bicycle=yes|designated`; `area=yes` and `motorroad=yes` ways are dropped; `*_link` folds into its parent class; `highway=pedestrian` is not imported (not in the spec's list).
- 2026-11-25 — One-way tags bind cyclists on roads and cycleways and are ignored on track/path/bridleway/footway/byway/steps; `oneway:bicycle=no` or `cycleway=opposite*` reopens the reverse direction; roundabouts are one-way unless tagged otherwise.
- 2026-11-25 — `footway=crossing` is "no" along with sidewalks, as agreed — note this can cut a cycle route where a mapper has drawn the crossing as an untagged footway; change the one rule in `legal.toml` to `"dismount"` if that bites.
- 2026-11-25 — Extra legal rules beyond the spec's table, all in `legal.toml`: `bicycle=use_sidepath|private` → no; `access=yes|permissive|designated` on a track/path → allowed; `access=customers|agricultural|forestry` → uncertain (allowed in Scotland); `service=driveway` → uncertain; unknown country (offshore) → the most cautious of the three verdicts.
- 2026-11-25 — MVT tiles are encoded by hand (a dozen varint fields) instead of with `geozero` — less code than adapting geometry into geozero's processor traits, and no extra dependency — alternative: `geozero` as suggested.
- 2026-11-25 — Tile features are whole ways with the OSM way id as the feature id; geometry is simplified per zoom (none at z14, which the client overzooms) and specks under ~1.5 px are dropped below z12. Largest GB tile: 282 KB gzip'd; whole set 406 MB.
- 2026-11-25 — The paths layer is drawn from z8, not z10 as the spec says — the z8–9 tier (definitely-rideable ways only) exists precisely to give an overview of where the riding is when planning — alternative: hide it until z10.
- 2026-11-25 — Surface on the map: paved = solid dark casing, gravel = dotted casing, unpaved = plain, unknown = lighter. Unknown-surface *roads* and cycleways count as paved; an untagged track is "unknown" on the map but costed as unpaved.
- 2026-11-25 — Import measured on an M4 Pro: 20.5 s for all of Great Britain (target 30 min), peak 8.3 GB RSS.

## M2 — routing

- 2026-11-25 — Search is unidirectional A* over a per-profile cost array (one `f32` per edge direction, precomputed in parallel at load) with the bound `straight-line distance × cheapest cost-per-metre in the table` — every relaxation is two array reads; a 100 km Chilterns leg takes ~40 ms warm and ~150 ms cold, Land's End–John o' Groats 2.6 s — alternatives: bidirectional Dijkstra (more code, no need at these timings); contraction hierarchies (out of scope).
- 2026-11-25 — Cost = `(length + ascent_m_cost × ascent in the direction of travel) × highway × surface × legal × misc`, times `steep_factor` when the edge's average gradient exceeds `max_gradient_pct` (edges ≥ 30 m only, so DEM noise on stubs is not read as a wall) — the spec's `f_hills(+ascent)` was ambiguous; additive metres is what "extra metres of length per metre climbed" describes.
- 2026-11-25 — `bridleway` / `byway` multipliers apply to ways carrying that *designation* whatever their `highway=*` value — in OSM most byways are `highway=track` + `designation=…`.
- 2026-11-25 — Cost surface classes: unknown surface falls back to tracktype (grade1 paved, 2 gravel, 3–4 unpaved, 5 rough), then to highway type; `grass` is rough only with grade4/5; `smoothness=horrible` or worse is rough.
- 2026-11-25 — Snapping prefers the nearest way that belongs to a connected component of ≥ 200 nodes (components are computed per profile over usable edges), falling back to islands only when nothing better is within 300 m; legs between different components fail immediately — otherwise a click beside a stray fragment gives "no route" after searching the whole country.
- 2026-11-25 — `POST /api/route` returns a GeoJSON Feature: LineString `[lon, lat, elevation]` with the stats as `properties` (plus `waypoints` as snapped, and `edge_ids` for drag-to-reroute) — the response is directly usable as GeoJSON for copy/export.
- 2026-11-25 — Profiles and `legal.toml` are hot-reloaded by polling the directory once a second (mtime + size) and rebuilding off-thread (~0.7 s for GB); a file that fails to parse keeps the previous set and is reported by `/api/health` — alternative: the `notify` crate (another dependency for one directory).
- 2026-11-25 — GPX contains a `<rte>` of the clicked waypoints and a `<trk>` with `<ele>`; validated against the GPX 1.1 XSD in tests via `xmllint`.

## M3 — route builder

- 2026-11-25 — Every edit re-sends the whole waypoint list to `/api/route` rather than re-routing one leg and stitching on the client — a full multi-leg route costs a few milliseconds per leg, and one authoritative response keeps stats, segments and warnings consistent. Legs are still searched independently, so untouched legs come back identical — alternative: per-leg requests with a client-side merge of breakdowns and warnings.
- 2026-11-25 — While dragging, one preview request is in flight at a time and the latest pointer position always wins; the elevation profile is only fetched when the drag ends.
- 2026-11-25 — An edit that cannot be routed (a click more than 300 m from anything usable, or onto a disconnected fragment) is rolled back with a message instead of leaving a broken route on screen.
- 2026-11-25 — Route line colours: allowed = the accent orange `#ff5a1f`, uncertain = yellow `#f5c400`, not rideable = grey — the paths layer's amber for "uncertain" is too close to the accent to read on a line that is itself orange.
- 2026-11-25 — "Avoid this edge" is exposed as right-click on the route line; the blacklist lasts for the editing session and is not stored with a saved route (edge ids change on every import).
- 2026-11-25 — A saved route opens exactly as saved (stored geometry and stats) and is only re-routed once edited — so it survives restarts, re-imports and profile changes unchanged.
- 2026-11-25 — Feature popups (reserves, POIs) open in Explore mode only; in Build mode a click always places a waypoint — otherwise POI-dense areas make it impossible to click a start point.
- 2026-11-25 — The elevation chart uses `/api/elevation/line` (25 m samples) rather than the route's own vertices — long straight edges have few vertices and would flatten the profile. It always shows at least 60 m of vertical range so flat routes do not look alpine.
- 2026-11-25 — Estimated time is distance ÷ the user's average speed (remembered in the browser), with no climbing model — the spec asks for a user-set average, and a rider's own average already reflects their terrain.
- 2026-11-25 — When the OS Zoomstack assets are missing the map falls back to a plain background and says so — this is what lets the end-to-end tests run in CI, which has neither the base map nor the DEM.
- 2026-11-25 — `window.__gravel` exposes the map and the builder store — used by the Playwright tests to assert on map state; harmless in a local single-user app.

## M4 — explore and polish

- 2026-11-25 — Explore mode keeps the Layers control floating on the map and puts the large legend and the "only unpaved + rideable" filter in the side panel; that filter also hides ways you may not ride.
- 2026-11-25 — The UI follows the system light/dark setting through CSS variables; the base map starts as Night in dark mode and Outdoor otherwise, and an explicit choice in the Layers panel is remembered.
- 2026-11-25 — The frontend polls `/api/health` every 2 s for a profiles generation counter and re-routes when it changes, so editing a profile or `legal.toml` visibly updates the route on screen.
- 2026-11-25 — `scripts/dev.sh` builds what is stale (DEM grid, binaries, import, frontend) and serves; `--watch` adds Vite, `--import` forces a re-import. The server must be restarted after an import to pick up the new graph and tiles.
- 2026-11-25 — CI runs the Rust tests (including import + routing on the committed 5 MB Surrey Hills fixture) and the Playwright suite against a server started on that fixture.

## Measured against the spec's targets (M4 Pro, 48 GB)

| Target | Result |
|---|---|
| GB import < 30 min | 20.5 s, peak 8.3 GB RSS |
| `graph.bin` < 1.5 GB | 1.32 GB |
| Graph loads < 2 s | mmap is instant; legal verdicts + three cost tables build in 0.45–0.7 s |
| Routing ≤ 8 GB RAM | cost tables ~360 MB, ~145 MB of scratch per concurrent search |
| 100 km Chilterns leg < 2 s warm | ~40 ms warm, ~150 ms cold |
| Route ascent within 5% of the DEM | identical (both use the same sampler) |
| E&W bridleway km "tens of thousands" | 38,400 km |

## Not verified by the agent

- Opening an exported GPX in Garmin Connect and Strava (the file validates against the GPX 1.1 schema, and distance/elevation match the app, but the upload itself needs a person).
- The visual match with the old poster viewer was checked from side-by-side screenshots at three zooms, not by eye on a real display.
