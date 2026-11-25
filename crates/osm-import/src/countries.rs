//! England / Wales / Scotland lookup from `data/countries.geojson`, accelerated by a coarse grid:
//! cells no border passes through are classified once; only points in border cells need a full
//! point-in-polygon test.

use anyhow::{bail, Context};
use graph::tags::Country;
use rayon::prelude::*;
use std::path::Path;

const CELL: f64 = 0.02;
const MIXED: u8 = u8::MAX;

struct Shape {
    country: Country,
    /// Every ring of every polygon; even-odd crossing handles holes and multipolygons alike.
    rings: Vec<Vec<[f64; 2]>>,
    bbox: [f64; 4],
}

impl Shape {
    fn contains(&self, lon: f64, lat: f64) -> bool {
        if lon < self.bbox[0] || lat < self.bbox[1] || lon > self.bbox[2] || lat > self.bbox[3] {
            return false;
        }
        let mut inside = false;
        for ring in &self.rings {
            let mut j = ring.len() - 1;
            for i in 0..ring.len() {
                let (a, b) = (ring[i], ring[j]);
                if (a[1] > lat) != (b[1] > lat) && lon < (b[0] - a[0]) * (lat - a[1]) / (b[1] - a[1]) + a[0] {
                    inside = !inside;
                }
                j = i;
            }
        }
        inside
    }
}

pub struct Countries {
    shapes: Vec<Shape>,
    lon0: f64,
    lat0: f64,
    cols: usize,
    rows: usize,
    grid: Vec<u8>,
}

impl Countries {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let txt = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let gj: serde_json::Value = serde_json::from_str(&txt).with_context(|| path.display().to_string())?;
        let mut shapes = Vec::new();
        for f in gj["features"].as_array().context("countries: no features")? {
            let country = match f["properties"]["country"].as_str() {
                Some("england") => Country::England,
                Some("wales") => Country::Wales,
                Some("scotland") => Country::Scotland,
                other => bail!("countries: unexpected country {other:?}"),
            };
            let polygons: Vec<&serde_json::Value> = match f["geometry"]["type"].as_str() {
                Some("Polygon") => vec![&f["geometry"]["coordinates"]],
                Some("MultiPolygon") => f["geometry"]["coordinates"]
                    .as_array()
                    .context("coordinates")?
                    .iter()
                    .collect(),
                other => bail!("countries: unsupported geometry {other:?}"),
            };
            let mut rings = Vec::new();
            for poly in polygons {
                for ring in poly.as_array().context("polygon rings")? {
                    let pts: Vec<[f64; 2]> = ring
                        .as_array()
                        .context("ring")?
                        .iter()
                        .filter_map(|p| Some([p[0].as_f64()?, p[1].as_f64()?]))
                        .collect();
                    if pts.len() >= 4 {
                        rings.push(pts);
                    }
                }
            }
            let mut bbox = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            for p in rings.iter().flatten() {
                bbox = [
                    bbox[0].min(p[0]),
                    bbox[1].min(p[1]),
                    bbox[2].max(p[0]),
                    bbox[3].max(p[1]),
                ];
            }
            shapes.push(Shape { country, rings, bbox });
        }
        if shapes.is_empty() {
            bail!("countries: {} has no polygons", path.display());
        }

        let lon0 = shapes.iter().map(|s| s.bbox[0]).fold(f64::MAX, f64::min) - CELL;
        let lat0 = shapes.iter().map(|s| s.bbox[1]).fold(f64::MAX, f64::min) - CELL;
        let cols = ((shapes.iter().map(|s| s.bbox[2]).fold(f64::MIN, f64::max) - lon0) / CELL).ceil() as usize + 2;
        let rows = ((shapes.iter().map(|s| s.bbox[3]).fold(f64::MIN, f64::max) - lat0) / CELL).ceil() as usize + 2;
        let mut this = Self {
            shapes,
            lon0,
            lat0,
            cols,
            rows,
            grid: vec![0; cols * rows],
        };

        // cells a border passes through
        let mut mixed = vec![false; cols * rows];
        for ring in this.shapes.iter().flat_map(|s| &s.rings) {
            for w in ring.windows(2) {
                let (a, b) = (w[0], w[1]);
                let steps = (((b[0] - a[0]).abs().max((b[1] - a[1]).abs()) / CELL) * 4.0)
                    .ceil()
                    .max(1.0);
                for i in 0..=steps as usize {
                    let t = i as f64 / steps;
                    if let Some(c) = this.cell(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t) {
                        mixed[c] = true;
                    }
                }
            }
        }
        this.grid = (0..cols * rows)
            .into_par_iter()
            .map(|c| {
                if mixed[c] {
                    return MIXED;
                }
                let lon = lon0 + ((c % cols) as f64 + 0.5) * CELL;
                let lat = lat0 + ((c / cols) as f64 + 0.5) * CELL;
                this.exact(lon, lat) as u8
            })
            .collect();
        Ok(this)
    }

    fn cell(&self, lon: f64, lat: f64) -> Option<usize> {
        let (c, r) = (((lon - self.lon0) / CELL).floor(), ((lat - self.lat0) / CELL).floor());
        (c >= 0.0 && r >= 0.0 && (c as usize) < self.cols && (r as usize) < self.rows)
            .then(|| r as usize * self.cols + c as usize)
    }

    fn exact(&self, lon: f64, lat: f64) -> Country {
        self.shapes
            .iter()
            .find(|s| s.contains(lon, lat))
            .map_or(Country::Unknown, |s| s.country)
    }

    pub fn classify(&self, lon: f64, lat: f64) -> Country {
        match self.cell(lon, lat).map(|c| self.grid[c]) {
            None => Country::Unknown,
            Some(MIXED) => self.exact(lon, lat),
            Some(v) => Country::from_u8(v),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_places() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/countries.geojson");
        let c = Countries::load(&path).unwrap();
        for (name, lon, lat, want) in [
            ("London", -0.1276, 51.5072, Country::England),
            ("Cardiff", -3.1791, 51.4816, Country::Wales),
            ("Edinburgh", -3.1883, 55.9533, Country::Scotland),
            ("Berwick-upon-Tweed", -2.0066, 55.7709, Country::England),
            ("Gretna", -3.0660, 54.9950, Country::Scotland),
            ("Carlisle", -2.9329, 54.8925, Country::England),
            ("Chepstow", -2.6750, 51.6420, Country::Wales),
            ("Chester", -2.8910, 53.1930, Country::England),
            ("Lerwick", -1.1450, 60.1550, Country::Scotland),
            ("Mid-Atlantic", -20.0, 50.0, Country::Unknown),
            ("Paris", 2.35, 48.85, Country::Unknown),
        ] {
            assert_eq!(c.classify(lon, lat), want, "{name}");
        }
    }
}
