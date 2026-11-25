#!/usr/bin/env bash
# Download (or resume) the Geofabrik Great Britain extract into data/.
set -euo pipefail
cd "$(dirname "$0")/.."
URL="${OSM_URL:-https://download.geofabrik.de/europe/great-britain-latest.osm.pbf}"
OUT="${1:-data/great-britain-latest.osm.pbf}"
mkdir -p "$(dirname "$OUT")"
echo "Fetching $URL -> $OUT"
curl -L --fail --retry 5 --retry-delay 5 -C - -o "$OUT" "$URL"
ls -lh "$OUT" | awk '{print "Size: " $5}'
