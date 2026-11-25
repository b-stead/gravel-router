# Decisions

Format: `date — decision — why — alternatives considered`.

## Agreed with the user before starting

- 2026-11-25 — Country polygons come from the OSM `admin_level=4` relations (England, Wales, Scotland) at import, cached to `data/countries.geojson` — the `boundaries` layer in `poster.gpkg` is 29 unnamed linestrings and `land` is 47,527 unnamed polygons, so neither can label a point with a country — alternatives: hand-drawn border lines; a separate ONS download.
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
