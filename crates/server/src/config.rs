//! `config.toml` — every data path is configurable; defaults point at the poster project.

use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub host: String,
    pub port: u16,
    /// Root of the earlier poster project whose assets are reused in place.
    pub poster_root: PathBuf,
    pub paths: Paths,
}

/// Each path may be absolute, `~`-prefixed, or relative. Relative poster assets resolve against
/// `poster_root`; relative project files resolve against the directory holding `config.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Paths {
    // poster project (read-only)
    pub zoomstack_mbtiles: PathBuf,
    pub styles_dir: PathBuf,
    pub fonts_dir: PathBuf,
    pub sprites_dir: PathBuf,
    pub relief_dir: PathBuf,
    pub geojson_dir: PathBuf,
    pub poi_layers: PathBuf,
    // this project
    pub dem_bin: PathBuf,
    pub graph_bin: PathBuf,
    pub paths_mbtiles: PathBuf,
    pub routes_db: PathBuf,
    pub profiles_dir: PathBuf,
    pub web_dir: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 8787,
            poster_root: "~/development/uk-map-poster".into(),
            paths: Paths::default(),
        }
    }
}

impl Default for Paths {
    fn default() -> Self {
        Self {
            zoomstack_mbtiles: "data/OS_Open_Zoomstack.mbtiles".into(),
            styles_dir: "viewer/styles".into(),
            fonts_dir: "viewer/fonts".into(),
            sprites_dir: "viewer/sprites".into(),
            relief_dir: "viewer/tiles".into(),
            geojson_dir: "viewer/data".into(),
            poi_layers: "data/poi/layers.json".into(),
            dem_bin: "data/dem.bin".into(),
            graph_bin: "data/graph.bin".into(),
            paths_mbtiles: "data/paths.mbtiles".into(),
            routes_db: "data/routes.sqlite".into(),
            profiles_dir: "profiles".into(),
            web_dir: "web/build".into(),
        }
    }
}

fn expand(p: &Path, base: &Path) -> PathBuf {
    if let Ok(rest) = p.strip_prefix("~") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

impl Config {
    /// Load `path` if it exists (otherwise use defaults) and resolve every path to an absolute one.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let mut cfg: Config = match std::fs::read_to_string(path) {
            Ok(txt) => {
                toml::from_str(&txt).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => anyhow::bail!("{}: {e}", path.display()),
        };
        let project = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let project = std::fs::canonicalize(&project).unwrap_or(project);
        cfg.poster_root = expand(&cfg.poster_root, &project);
        let poster = cfg.poster_root.clone();
        let p = &mut cfg.paths;
        for f in [
            &mut p.zoomstack_mbtiles,
            &mut p.styles_dir,
            &mut p.fonts_dir,
            &mut p.sprites_dir,
            &mut p.relief_dir,
            &mut p.geojson_dir,
            &mut p.poi_layers,
        ] {
            *f = expand(f, &poster);
        }
        for f in [
            &mut p.dem_bin,
            &mut p.graph_bin,
            &mut p.paths_mbtiles,
            &mut p.routes_db,
            &mut p.profiles_dir,
            &mut p.web_dir,
        ] {
            *f = expand(f, &project);
        }
        Ok(cfg)
    }
}
