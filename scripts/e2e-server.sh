#!/usr/bin/env bash
# Start a throwaway server for the end-to-end tests: imports the committed Surrey Hills fixture
# (no DEM, no OS base map) into a temp directory and serves it on port 8788.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
WORK="${E2E_DIR:-$(mktemp -d)}"
mkdir -p "$WORK/data"
trap 'rm -rf "$WORK"' EXIT

cargo build --release -p osm-import -p server
[ -f web/build/index.html ] || (cd web && npm run build)
./target/release/osm-import fixtures/surrey-hills.osm.pbf --out "$WORK/data" --no-dem

cat > "$WORK/config.toml" <<EOF
port = ${E2E_PORT:-8788}
poster_root = "$WORK/no-poster-assets"
[paths]
dem_bin = "$WORK/data/dem.bin"
graph_bin = "$WORK/data/graph.bin"
paths_mbtiles = "$WORK/data/paths.mbtiles"
routes_db = "$WORK/data/routes.sqlite"
profiles_dir = "$ROOT/profiles"
web_dir = "$ROOT/web/build"
EOF
./target/release/server "$WORK/config.toml"
