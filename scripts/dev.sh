#!/usr/bin/env bash
# One command to run Gravel Router.
#
#   scripts/dev.sh            build everything that is stale, then serve on http://localhost:8787
#   scripts/dev.sh --watch    same, plus the Vite dev server with hot reload on http://localhost:5173
#   scripts/dev.sh --import   (re)build graph.bin and paths.mbtiles from the OSM extract first
#
# First run on a new machine: downloads nothing by itself. It tells you which step is missing.
set -euo pipefail
cd "$(dirname "$0")/.."

WATCH=0; IMPORT=0
for a in "$@"; do
  case "$a" in
    --watch) WATCH=1 ;;
    --import) IMPORT=1 ;;
    -h|--help) sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $a" >&2; exit 2 ;;
  esac
done

POSTER="${POSTER_ROOT:-$HOME/development/uk-map-poster}"
PBF=data/great-britain-latest.osm.pbf
say() { printf '\033[1m==> %s\033[0m\n' "$*"; }

[ -d web/node_modules ] || { say "Installing frontend dependencies"; (cd web && npm install); }

if [ ! -f data/dem.bin ]; then
  if [ -f "$POSTER/data/dem_gb_50m.tif" ] && [ -x "$POSTER/.venv/bin/python" ]; then
    say "Converting the DEM (once, ~1.3 GB)"
    "$POSTER/.venv/bin/python" scripts/dem_to_bin.py
  else
    echo "note: no data/dem.bin and no source DEM at $POSTER; elevations will be missing" >&2
  fi
fi

say "Building (release)"
cargo build --release -p server -p osm-import

if [ "$IMPORT" = 1 ] || [ ! -f data/graph.bin ] || [ ! -f data/paths.mbtiles ]; then
  if [ -f "$PBF" ]; then
    say "Importing OpenStreetMap (about 20 s for Great Britain)"
    ./target/release/osm-import "$PBF"
  else
    echo "note: $PBF not found; run scripts/get_osm.sh. Starting without routing." >&2
  fi
fi

if [ "$WATCH" = 1 ]; then
  say "Rust server on :8787, Vite on :5173 (open this one)"
  ./target/release/server &
  SERVER=$!
  trap 'kill $SERVER 2>/dev/null || true' EXIT INT TERM
  (cd web && npm run dev)
else
  # rebuild the frontend when any source file is newer than the last build
  if [ ! -f web/build/index.html ] || [ -n "$(find web/src web/static web/package.json web/vite.config.ts -newer web/build/index.html -print -quit)" ]; then
    say "Building the frontend"
    (cd web && npm run build)
  fi
  say "http://localhost:8787"
  exec ./target/release/server
fi
