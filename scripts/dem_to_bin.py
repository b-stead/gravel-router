#!/usr/bin/env python3
"""Convert the poster project's DEM GeoTIFF into the flat grid the `dem` crate mmaps.

  ~/development/uk-map-poster/.venv/bin/python scripts/dem_to_bin.py [src.tif] [out.bin]

Writes little-endian float32, row-major, north row first, plus `<out>.json`
{cols, rows, x0, y0, cell, nodata} where x0/y0 are the west and north edges in EPSG:27700.
Needs rasterio (the poster project's virtualenv has it).
"""
import json, os, sys
import numpy as np
import rasterio

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
src_path = sys.argv[1] if len(sys.argv) > 1 else os.path.expanduser("~/development/uk-map-poster/data/dem_gb_50m.tif")
out_path = sys.argv[2] if len(sys.argv) > 2 else os.path.join(ROOT, "data", "dem.bin")

with rasterio.open(src_path) as src:
    t = src.transform
    assert src.crs and src.crs.to_epsg() == 27700, f"expected EPSG:27700, got {src.crs}"
    assert abs(t.a + t.e) < 1e-9 and t.b == 0 and t.d == 0, "expected square, north-up cells"
    nodata = src.nodata if src.nodata is not None else -9999.0
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    with open(out_path, "wb") as out:
        step = 512
        for row in range(0, src.height, step):
            h = min(step, src.height - row)
            band = src.read(1, window=rasterio.windows.Window(0, row, src.width, h)).astype("<f4")
            band[~np.isfinite(band)] = nodata
            out.write(band.tobytes())
    meta = {"cols": src.width, "rows": src.height, "x0": t.c, "y0": t.f, "cell": t.a, "nodata": nodata}

with open(os.path.splitext(out_path)[0] + ".json", "w") as f:
    json.dump(meta, f)
print(f"{out_path}: {os.path.getsize(out_path) / 1e6:.0f} MB", meta)
