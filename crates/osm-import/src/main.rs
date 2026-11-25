//! `osm-import [PBF] [--out DIR] [--dem FILE] [--countries FILE] [--legal FILE] [--no-tiles] [--no-dem]`

use osm_import::{run, Options};
use std::path::PathBuf;

const USAGE: &str =
    "usage: osm-import [PBF] [--out DIR] [--dem FILE] [--countries FILE] [--legal FILE] [--no-tiles] [--no-dem]

Defaults (relative to the current directory):
  PBF          data/great-britain-latest.osm.pbf
  --out        data
  --dem        data/dem.bin          (see scripts/dem_to_bin.py)
  --countries  data/countries.geojson
  --legal      profiles/legal.toml";

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_target(false).init();

    let mut opts = Options {
        pbf: "data/great-britain-latest.osm.pbf".into(),
        out_dir: "data".into(),
        dem: Some("data/dem.bin".into()),
        countries: "data/countries.geojson".into(),
        legal: "profiles/legal.toml".into(),
        tiles: true,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| -> anyhow::Result<PathBuf> {
            args.next()
                .map(PathBuf::from)
                .ok_or_else(|| anyhow::anyhow!("{name} needs a value\n\n{USAGE}"))
        };
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--out" => opts.out_dir = value("--out")?,
            "--dem" => opts.dem = Some(value("--dem")?),
            "--countries" => opts.countries = value("--countries")?,
            "--legal" => opts.legal = value("--legal")?,
            "--no-tiles" => opts.tiles = false,
            "--no-dem" => opts.dem = None,
            s if s.starts_with('-') => anyhow::bail!("unknown option {s}\n\n{USAGE}"),
            _ => opts.pbf = a.into(),
        }
    }

    let stats = run(&opts)?;
    println!("{}", serde_json::to_string_pretty(&stats)?);
    Ok(())
}
