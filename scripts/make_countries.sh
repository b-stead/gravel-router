#!/usr/bin/env bash
# Build data/countries.geojson (England / Wales / Scotland) from the OSM admin_level=4 boundary
# relations. Only needed when the boundaries change; the result is committed.
# Needs osmium-tool and a Python with shapely (the poster project's virtualenv has it).
set -euo pipefail
cd "$(dirname "$0")/.."
PBF="${1:-data/great-britain-latest.osm.pbf}"
PY="${PYTHON:-$HOME/development/uk-map-poster/.venv/bin/python}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

osmium tags-filter "$PBF" r/admin_level=4 -o "$TMP/admin4.osm.pbf" --overwrite
osmium export "$TMP/admin4.osm.pbf" --geometry-types=polygon -f geojson -o "$TMP/admin4.geojson" --overwrite

"$PY" - "$TMP/admin4.geojson" data/countries.geojson <<'PY'
import json, sys
from shapely.geometry import shape, mapping
src, out = sys.argv[1:3]
want = {"GB-ENG": ("england", "England"), "GB-WLS": ("wales", "Wales"), "GB-SCT": ("scotland", "Scotland")}
feats = []
for f in json.load(open(src))["features"]:
    p = f["properties"]
    if p.get("boundary") != "administrative" or p.get("admin_level") != "4" or p.get("ISO3166-2") not in want:
        continue
    key, name = want[p["ISO3166-2"]]
    g = shape(f["geometry"]).simplify(0.0005, preserve_topology=True)   # ~40 m
    n = sum(len(poly.exterior.coords) + sum(len(r.coords) for r in poly.interiors)
            for poly in (g.geoms if g.geom_type == "MultiPolygon" else [g]))
    geom = json.loads(json.dumps(mapping(g)), parse_float=lambda s: round(float(s), 5))
    feats.append({"type": "Feature", "properties": {"country": key, "name": name}, "geometry": geom})
    print(f"{name}: {g.geom_type}, {n} vertices")
assert len(feats) == 3, f"expected England, Wales and Scotland, found {[f['properties']['name'] for f in feats]}"
feats.sort(key=lambda f: f["properties"]["country"])
json.dump({"type": "FeatureCollection", "features": feats}, open(out, "w"), separators=(",", ":"))
PY
ls -lh data/countries.geojson | awk '{print "data/countries.geojson: " $5}'
