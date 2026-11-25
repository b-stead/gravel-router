# Gravel Router

A local route builder for legally rideable gravel in Great Britain. It shows the off-road network
coloured by whether you may cycle on it, and builds routes that prefer it: bridleways, byways and
tracks, linked by quiet lanes, never footpaths in England and Wales.

Everything runs on your machine: a Rust server, a Svelte map, OpenStreetMap path data, the
OS Open Zoomstack base map and OS Terrain 50 elevation. No accounts and no external services at runtime.

## Run it

```sh
scripts/get_osm.sh        # once: download the Great Britain extract (~2 GB) into data/
scripts/dev.sh            # build, import if needed, serve http://localhost:8787
```

`scripts/dev.sh --watch` adds the Vite dev server with hot reload on port 5173.
`scripts/dev.sh --import` rebuilds the graph and path tiles (do this after a new OSM download, or after
changing `profiles/legal.toml` if you want the map colours to follow). Restart the server after an import.

The base map, relief tiles, fonts and DEM come from the earlier poster project at
`~/development/uk-map-poster`, read in place. To point elsewhere, copy `config.example.toml` to
`config.toml`. Without those assets the app still works on a plain background.

Requirements: stable Rust, Node 22+, and for the one-off data steps the poster project's Python
virtualenv (rasterio) and, to regenerate `data/countries.geojson` or the test fixture, `osmium-tool`.

## Using it

**Build** mode

| Action | How |
|---|---|
| Add a waypoint | click the map (it snaps to the nearest way the profile can use, within 300 m) |
| Move a waypoint | drag it |
| Remove a waypoint | click it, or `Backspace` for the last one |
| Add a via point | drag the route line |
| Avoid a section | right-click the route line |
| Undo / redo | `⌘Z` / `⇧⌘Z` |
| Reverse, save | `R`, `S` |

The panel shows distance, climb, time at your average speed, how much of the route is on each surface,
how much is of *uncertain* legal status, and an elevation profile that tracks a marker on the map.
Routes save to `data/routes.sqlite`, export as GPX 1.1 (track with elevation plus the waypoints as a
route) and copy as GeoJSON. A GPX or GeoJSON file can be shown alongside for reference.

**Explore** mode hides the builder and explains the path colours:

- green: you may ride it (bridleway, byway, cycleway, or cycling explicitly permitted)
- amber: uncertain (a track or path with no recorded status, which may be private)
- grey dashed: you may not (public footpath, private, cycling prohibited)

The edge of the line shows the surface: solid for paved, dotted for gravel, none for unpaved, and a
fainter line where the surface is not recorded.

## Tuning

Everything in `profiles/` is re-read while the server runs; a route on screen updates within a couple of seconds.

- `gravel.toml`, `road.toml`, `direct.toml` are routing profiles. Each multiplier makes a kind of way
  more or less attractive; any other `*.toml` you add becomes a new profile.
- `legal.toml` holds the legal rules as an ordered list; the first rule that matches a way decides.
  The model is deliberately cautious and is not legal advice: OpenStreetMap tagging is incomplete, and
  an untagged track is "uncertain", not "allowed".

A file with a mistake in it is ignored (the last good version stays in use) and the error is shown in the panel.

## Layout

```
crates/graph        graph.bin format: tags, CSR adjacency, geometry, spatial grid (mmapped)
crates/dem          elevation grid lookup and WGS84 <-> British National Grid
crates/routing      legal rules, cost profiles, A* search, route assembly
crates/osm-import   .osm.pbf -> graph.bin + paths.mbtiles + import_stats.json
crates/server       HTTP API, tiles, static frontend
web                 SvelteKit + MapLibre frontend
profiles            routing profiles and legal rules
fixtures            Surrey Hills extract and GPX schema for tests
```

## Tests

```sh
cargo test --workspace            # units, plus import + routing on the Surrey Hills fixture
(cd web && npm run check)         # types
(cd web && npx playwright test)   # end-to-end in a headless browser, against the fixture
```

Design choices and their reasons are in [DECISIONS.md](DECISIONS.md); the original brief is [SPEC.md](SPEC.md).

## Data and licences

Path data © OpenStreetMap contributors (ODbL). Base map and terrain contain OS data © Crown copyright
and database right (Open Government Licence v3).
