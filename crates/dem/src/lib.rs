//! Elevation lookup from a flat binary grid, plus WGS84 <-> British National Grid conversion.
//!
//! The grid is produced once by `scripts/dem_to_bin.py`: little-endian `f32`, row-major, north row
//! first, with a JSON sidecar next to it (`dem.bin` -> `dem.json`).
//! BNG (EPSG:27700) is only ever used inside this crate; everything else speaks WGS84.

pub mod bng;

use memmap2::Mmap;
use serde::Deserialize;
use std::{fs::File, path::Path};

#[derive(Debug, thiserror::Error)]
pub enum DemError {
    #[error("cannot read {0}: {1}")]
    Io(String, #[source] std::io::Error),
    #[error("bad sidecar {0}: {1}")]
    Meta(String, #[source] serde_json::Error),
    #[error("grid is {actual} bytes but the sidecar implies {expected}")]
    Size { expected: u64, actual: u64 },
}

/// Sidecar describing the grid. `x0`/`y0` are the easting of the west edge and the northing of the
/// north edge; cell centres sit half a cell in from those.
#[derive(Debug, Clone, Deserialize)]
pub struct DemMeta {
    pub cols: usize,
    pub rows: usize,
    pub x0: f64,
    pub y0: f64,
    pub cell: f64,
    pub nodata: f32,
}

pub struct Dem {
    map: Mmap,
    meta: DemMeta,
}

impl Dem {
    pub fn open(bin: &Path) -> Result<Self, DemError> {
        let side = bin.with_extension("json");
        let txt = std::fs::read_to_string(&side).map_err(|e| DemError::Io(side.display().to_string(), e))?;
        let meta: DemMeta = serde_json::from_str(&txt).map_err(|e| DemError::Meta(side.display().to_string(), e))?;
        let file = File::open(bin).map_err(|e| DemError::Io(bin.display().to_string(), e))?;
        // SAFETY: the file is opened read-only and is not expected to change while the process runs.
        let map = unsafe { Mmap::map(&file) }.map_err(|e| DemError::Io(bin.display().to_string(), e))?;
        let expected = (meta.cols * meta.rows * 4) as u64;
        if map.len() as u64 != expected {
            return Err(DemError::Size {
                expected,
                actual: map.len() as u64,
            });
        }
        Ok(Self { map, meta })
    }

    pub fn meta(&self) -> &DemMeta {
        &self.meta
    }

    /// Raw cell value; `None` outside the grid or where the source has no data.
    /// Values at or below zero (the source stores sea as small negatives) are clamped to 0.
    fn cell(&self, col: i64, row: i64) -> Option<f32> {
        if col < 0 || row < 0 || col >= self.meta.cols as i64 || row >= self.meta.rows as i64 {
            return None;
        }
        let i = (row as usize * self.meta.cols + col as usize) * 4;
        let v = f32::from_le_bytes(self.map[i..i + 4].try_into().unwrap());
        if v == self.meta.nodata || !v.is_finite() {
            None
        } else {
            Some(v.max(0.0))
        }
    }

    /// Bilinearly interpolated elevation in metres at a BNG easting/northing.
    pub fn elevation(&self, easting: f64, northing: f64) -> Option<f32> {
        let fx = (easting - self.meta.x0) / self.meta.cell - 0.5;
        let fy = (self.meta.y0 - northing) / self.meta.cell - 0.5;
        let (c0, r0) = (fx.floor(), fy.floor());
        let (tx, ty) = ((fx - c0) as f32, (fy - r0) as f32);
        let (c0, r0) = (c0 as i64, r0 as i64);
        let corners = [
            (self.cell(c0, r0), (1.0 - tx) * (1.0 - ty)),
            (self.cell(c0 + 1, r0), tx * (1.0 - ty)),
            (self.cell(c0, r0 + 1), (1.0 - tx) * ty),
            (self.cell(c0 + 1, r0 + 1), tx * ty),
        ];
        // Renormalise over the corners that have data so grid edges and nodata holes degrade gracefully.
        let (mut sum, mut wsum) = (0.0f32, 0.0f32);
        for (v, w) in corners {
            if let Some(v) = v {
                sum += v * w;
                wsum += w;
            }
        }
        (wsum > 1e-6).then(|| sum / wsum)
    }

    /// Elevation at a WGS84 longitude/latitude.
    pub fn elevation_wgs84(&self, lon: f64, lat: f64) -> Option<f32> {
        let (e, n) = bng::wgs84_to_bng(lon, lat);
        self.elevation(e, n)
    }

    /// Walk a WGS84 `[lon, lat]` polyline, calling `f(distance_m, elevation)` at every vertex and at
    /// intermediate points no more than `step_m` apart. Points off the grid are skipped.
    pub fn sample_line(&self, pts: &[[f64; 2]], step_m: f64, mut f: impl FnMut(f64, f32)) {
        let Some(first) = pts.first() else { return };
        let mut prev = bng::wgs84_to_bng(first[0], first[1]);
        let mut dist = 0.0;
        if let Some(z) = self.elevation(prev.0, prev.1) {
            f(0.0, z);
        }
        for p in &pts[1..] {
            let next = bng::wgs84_to_bng(p[0], p[1]);
            // The grid is conformal, so planar distance is within 0.05% of ground distance.
            let len = (next.0 - prev.0).hypot(next.1 - prev.1);
            let n = (len / step_m).ceil().max(1.0) as usize;
            for i in 1..=n {
                let t = i as f64 / n as f64;
                let (e, nn) = (prev.0 + (next.0 - prev.0) * t, prev.1 + (next.1 - prev.1) * t);
                if let Some(z) = self.elevation(e, nn) {
                    f(dist + len * t, z);
                }
            }
            dist += len;
            prev = next;
        }
    }

    /// Total metres climbed and descended along a polyline, sampled every `step_m`.
    /// Rises and falls smaller than `hysteresis_m` are ignored (0 = count everything).
    pub fn climb(&self, pts: &[[f64; 2]], step_m: f64, hysteresis_m: f32) -> (f32, f32) {
        let mut acc = Climb::new(hysteresis_m);
        self.sample_line(pts, step_m, |_, z| acc.push(z));
        acc.totals()
    }
}

/// Running ascent/descent with hysteresis: a reversal only counts once it exceeds the threshold,
/// which stops DEM ripple along a contouring path from accumulating as climb.
pub struct Climb {
    hysteresis: f32,
    anchor: Option<f32>,
    ascent: f32,
    descent: f32,
}

impl Climb {
    pub fn new(hysteresis_m: f32) -> Self {
        Self {
            hysteresis: hysteresis_m,
            anchor: None,
            ascent: 0.0,
            descent: 0.0,
        }
    }
    pub fn push(&mut self, z: f32) {
        match self.anchor {
            None => self.anchor = Some(z),
            Some(a) => {
                let d = z - a;
                if d.abs() >= self.hysteresis {
                    if d > 0.0 {
                        self.ascent += d;
                    } else {
                        self.descent -= d;
                    }
                    self.anchor = Some(z);
                }
            }
        }
    }
    pub fn totals(&self) -> (f32, f32) {
        (self.ascent, self.descent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tiny(dir: &Path) -> Dem {
        // 3 x 2 grid, 50 m cells, top-left corner at (1000, 2000)
        let vals: [f32; 6] = [10.0, 20.0, 30.0, 40.0, -9999.0, -2.0];
        let bin = dir.join("dem.bin");
        let mut f = File::create(&bin).unwrap();
        for v in vals {
            f.write_all(&v.to_le_bytes()).unwrap();
        }
        std::fs::write(
            dir.join("dem.json"),
            r#"{"cols":3,"rows":2,"x0":1000,"y0":2000,"cell":50,"nodata":-9999}"#,
        )
        .unwrap();
        Dem::open(&bin).unwrap()
    }

    #[test]
    fn interpolates_between_cell_centres() {
        let dir = std::env::temp_dir().join(format!("dem-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dem = tiny(&dir);
        assert_eq!(dem.elevation(1025.0, 1975.0), Some(10.0)); // centre of (0,0)
        assert_eq!(dem.elevation(1050.0, 1975.0), Some(15.0)); // halfway to (1,0)
        assert_eq!(dem.elevation(1025.0, 1950.0), Some(25.0)); // halfway to (0,1)
                                                               // nodata corner is ignored, weights renormalised
                                                               // the nodata cell is skipped and the remaining weights renormalised: centre of the hole is undefined,
                                                               // a point just north of it takes its value from the row above
        assert_eq!(dem.elevation(1075.0, 1925.0), None);
        assert_eq!(dem.elevation(1075.0, 1950.0), Some(20.0));
        // sea (small negative) clamps to zero
        assert_eq!(dem.elevation(1125.0, 1925.0), Some(0.0));
        // far outside
        assert_eq!(dem.elevation(0.0, 0.0), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn climb_respects_hysteresis() {
        let series = [100.0, 101.0, 100.0, 101.0, 110.0, 109.5, 120.0, 90.0];
        let total = |h| {
            let mut c = Climb::new(h);
            series.iter().for_each(|&z| c.push(z));
            c.totals()
        };
        assert_eq!(total(0.0), (21.5, 31.5));
        assert_eq!(total(2.0), (20.0, 30.0));
    }
}
