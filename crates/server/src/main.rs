//! Gravel Router server: JSON API, tile serving and the static SvelteKit build on one port.

mod api;
mod config;
mod engine;
mod gpx;
mod mbtiles;
mod store;

use anyhow::Context;
use axum::{
    extract::{Path as UrlPath, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use config::Config;
use mbtiles::Mbtiles;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tower_http::{
    compression::CompressionLayer,
    cors::CorsLayer,
    services::{ServeDir, ServeFile},
};

const CACHE_DAY: &str = "max-age=86400";
const NO_CACHE: &str = "no-cache";
const OS_ATTRIBUTION: &str = "Contains OS data © Crown copyright and database right 2026";
const OSM_ATTRIBUTION: &str = "© OpenStreetMap contributors";

pub struct App {
    cfg: Config,
    zoomstack: Option<Mbtiles>,
    paths: Option<Mbtiles>,
    pub(crate) dem: Option<dem::Dem>,
    /// `None` until `osm-import` has produced a graph.
    pub(crate) router: Option<Arc<routing::Router>>,
    pub(crate) live: Option<Arc<engine::Live>>,
    pub(crate) store: store::Store,
}

pub(crate) type AppState = Arc<App>;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();

    let cfg_path = std::env::args().nth(1).unwrap_or_else(|| "config.toml".into());
    let cfg = Config::load(Path::new(&cfg_path))?;

    let open_tiles = |what: &str, p: &Path| match Mbtiles::open(p) {
        Ok(m) => {
            tracing::info!("{what} tiles: {}", p.display());
            Some(m)
        }
        Err(e) => {
            tracing::warn!("{what} tiles unavailable ({}): {e}", p.display());
            None
        }
    };
    let zoomstack = open_tiles("zoomstack", &cfg.paths.zoomstack_mbtiles);
    let paths = open_tiles("paths", &cfg.paths.paths_mbtiles);
    let dem = match dem::Dem::open(&cfg.paths.dem_bin) {
        Ok(d) => {
            tracing::info!(
                "DEM: {} ({}x{})",
                cfg.paths.dem_bin.display(),
                d.meta().cols,
                d.meta().rows
            );
            Some(d)
        }
        Err(e) => {
            tracing::warn!("DEM unavailable, elevations will be null: {e} (run scripts/dem_to_bin.py)");
            None
        }
    };
    if !cfg.paths.web_dir.join("index.html").exists() {
        tracing::warn!(
            "no frontend build at {} (run `npm run build` in web/)",
            cfg.paths.web_dir.display()
        );
    }

    // Routing graph, legal rules and profiles. The server still serves the map without them.
    let (router, live) = match graph::Graph::open(&cfg.paths.graph_bin) {
        Ok(g) => {
            let started = std::time::Instant::now();
            let g = Arc::new(g);
            tracing::info!(
                "graph: {} ({} nodes, {} edges, {:.0} MB)",
                cfg.paths.graph_bin.display(),
                g.num_nodes(),
                g.num_edges(),
                g.file_bytes() as f64 / 1e6
            );
            let built = engine::Engine::build(&g, &cfg.paths.profiles_dir)
                .with_context(|| format!("loading profiles from {}", cfg.paths.profiles_dir.display()))?;
            tracing::info!(
                "profiles ready in {:.2}s: {}",
                started.elapsed().as_secs_f64(),
                built.tables.keys().cloned().collect::<Vec<_>>().join(", ")
            );
            let live = Arc::new(engine::Live {
                engine: std::sync::RwLock::new(Arc::new(built)),
                reload_error: std::sync::RwLock::new(None),
                generation: Default::default(),
            });
            engine::watch(live.clone(), g.clone(), cfg.paths.profiles_dir.clone());
            (Some(Arc::new(routing::Router::new(g))), Some(live))
        }
        Err(e) => {
            tracing::warn!("routing unavailable: {e} (run osm-import)");
            (None, None)
        }
    };
    let store = store::Store::open(&cfg.paths.routes_db)
        .with_context(|| format!("opening {}", cfg.paths.routes_db.display()))?;

    let addr = format!("{}:{}", cfg.host, cfg.port);
    let web = cfg.paths.web_dir.clone();
    let state: AppState = Arc::new(App {
        cfg,
        zoomstack,
        paths,
        dem,
        router,
        live,
        store,
    });

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/elevation", get(elevation))
        .route("/api/elevation/line", post(api::elevation_line))
        .route("/api/profiles", get(api::profiles))
        .route("/api/route", post(api::route))
        .route("/api/snap", get(api::snap))
        .route("/api/routes", get(api::routes_list).post(api::routes_create))
        .route(
            "/api/routes/{id}",
            get(api::routes_get).put(api::routes_update).delete(api::routes_delete),
        )
        .route("/api/gpx", post(api::gpx_export))
        .route("/tiles/{set}", get(tilejson))
        .route("/tiles/{set}/{z}/{x}/{y}", get(tile))
        .route("/assets/styles/{name}", get(style))
        .route("/assets/fonts/{stack}/{range}", get(font))
        .route("/assets/sprites/{name}", get(sprite))
        .route("/data/{name}", get(data))
        .fallback_service(ServeDir::new(&web).fallback(ServeFile::new(web.join("index.html"))))
        .layer(CompressionLayer::new())
        .layer(CorsLayer::permissive())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    tracing::info!("listening on http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}

// ---- helpers -------------------------------------------------------------------------------------

fn error(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({ "error": msg.into() }))).into_response()
}

fn bytes(body: Vec<u8>, ctype: &'static str, cache: &'static str) -> Response {
    ([(header::CONTENT_TYPE, ctype), (header::CACHE_CONTROL, cache)], body).into_response()
}

fn empty(ctype: &'static str) -> Response {
    (
        StatusCode::NO_CONTENT,
        [(header::CONTENT_TYPE, ctype), (header::CACHE_CONTROL, NO_CACHE)],
    )
        .into_response()
}

/// A single path segment that cannot escape its directory.
fn safe_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0']) && !name.contains("..")
}

async fn read_file(path: PathBuf) -> Option<Vec<u8>> {
    tokio::fs::read(path).await.ok()
}

async fn serve_named(dir: &Path, name: &str, ctype: &'static str, cache: &'static str) -> Response {
    if !safe_name(name) {
        return error(StatusCode::BAD_REQUEST, "bad file name");
    }
    match read_file(dir.join(name)).await {
        Some(b) => bytes(b, ctype, cache),
        None => error(StatusCode::NOT_FOUND, format!("{name} not found")),
    }
}

// ---- API -----------------------------------------------------------------------------------------

async fn health(State(app): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "zoomstack": app.zoomstack.is_some(),
        "paths": app.paths.is_some(),
        "dem": app.dem.is_some(),
        "graph": app.router.is_some(),
        "profile_error": app.live.as_ref().and_then(|l| l.reload_error.read().ok()?.clone()),
        "profiles_generation": app.live.as_ref().map(|l| l.generation.load(std::sync::atomic::Ordering::Relaxed)),
    }))
}

#[derive(Deserialize)]
struct LonLat {
    lon: f64,
    lat: f64,
}

async fn elevation(State(app): State<AppState>, Query(q): Query<LonLat>) -> Response {
    if !(-180.0..=180.0).contains(&q.lon) || !(-90.0..=90.0).contains(&q.lat) {
        return error(StatusCode::BAD_REQUEST, "lon/lat out of range");
    }
    let elev = app.dem.as_ref().and_then(|d| d.elevation_wgs84(q.lon, q.lat));
    Json(json!({ "elevation_m": elev.map(|v| (f64::from(v) * 10.0).round() / 10.0) })).into_response()
}

// ---- tiles ---------------------------------------------------------------------------------------

fn origin(headers: &HeaderMap) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("localhost:8787");
    format!("http://{host}")
}

/// `GET /tiles/zoomstack.json` and `/tiles/paths.json`.
async fn tilejson(State(app): State<AppState>, UrlPath(set): UrlPath<String>, headers: HeaderMap) -> Response {
    let Some(name) = set.strip_suffix(".json") else {
        return error(StatusCode::NOT_FOUND, "not found");
    };
    let (mb, title, attribution) = match name {
        "zoomstack" => (&app.zoomstack, "OS Open Zoomstack", OS_ATTRIBUTION),
        "paths" => (&app.paths, "Gravel Router paths", OSM_ATTRIBUTION),
        _ => return error(StatusCode::NOT_FOUND, "unknown tileset"),
    };
    let Some(mb) = mb else {
        return error(StatusCode::NOT_FOUND, format!("{name} tiles are not available"));
    };
    let md = &mb.metadata;
    let int = |k: &str, d: u64| md.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let mut tj = json!({
        "tilejson": "2.2.0",
        "name": md.get("name").map(String::as_str).unwrap_or(title),
        "scheme": "xyz",
        "tiles": [format!("{}/tiles/{name}/{{z}}/{{x}}/{{y}}.pbf", origin(&headers))],
        "minzoom": int("minzoom", 0),
        "maxzoom": int("maxzoom", 14),
        "attribution": attribution,
    });
    if let Some(b) = md.get("bounds") {
        let v: Vec<f64> = b.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        if v.len() == 4 {
            tj["bounds"] = json!(v);
        }
    }
    if let Some(layers) = md
        .get("json")
        .and_then(|j| serde_json::from_str::<Value>(j).ok())
        .and_then(|mut j| j.get_mut("vector_layers").map(Value::take))
    {
        tj["vector_layers"] = layers;
    }
    ([(header::CACHE_CONTROL, NO_CACHE)], Json(tj)).into_response()
}

/// `GET /tiles/{zoomstack|paths}/{z}/{x}/{y}.pbf` and `/tiles/relief/{z}/{x}/{y}.png`.
async fn tile(State(app): State<AppState>, UrlPath((set, z, x, y)): UrlPath<(String, u8, u32, String)>) -> Response {
    let Some((y, ext)) = y.split_once('.').and_then(|(n, e)| Some((n.parse::<u32>().ok()?, e))) else {
        return error(StatusCode::BAD_REQUEST, "bad tile path");
    };
    match (set.as_str(), ext) {
        ("relief", "png") => {
            // Sea tiles are absent by design: answer 204 so the map does not log errors.
            let p = app.cfg.paths.relief_dir.join(format!("{z}/{x}/{y}.png"));
            match read_file(p).await {
                Some(b) => bytes(b, "image/png", CACHE_DAY),
                None => empty("image/png"),
            }
        }
        ("zoomstack" | "paths", "pbf") => {
            let app2 = app.clone();
            let zoomstack = set == "zoomstack";
            let res = tokio::task::spawn_blocking(move || {
                let mb = if zoomstack { &app2.zoomstack } else { &app2.paths };
                mb.as_ref().map(|m| m.tile(z, x, y))
            })
            .await;
            match res {
                Ok(Some(Ok(Some(data)))) => {
                    let gz = data.starts_with(&[0x1f, 0x8b]);
                    // Path tiles change on every import; Zoomstack never does.
                    let cache = if zoomstack { CACHE_DAY } else { NO_CACHE };
                    let mut r = bytes(data, "application/x-protobuf", cache);
                    if gz {
                        r.headers_mut()
                            .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
                    }
                    r
                }
                Ok(Some(Ok(None))) => empty("application/x-protobuf"),
                Ok(None) => error(StatusCode::NOT_FOUND, format!("{set} tiles are not available")),
                Ok(Some(Err(e))) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
                Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
            }
        }
        _ => error(StatusCode::NOT_FOUND, "unknown tileset"),
    }
}

// ---- style assets and data -------------------------------------------------------------------

async fn style(State(app): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    if !name.ends_with(".json") {
        return error(StatusCode::NOT_FOUND, "not found");
    }
    serve_named(&app.cfg.paths.styles_dir, &name, "application/json", NO_CACHE).await
}

/// MapLibre asks for a whole font stack ("Font A,Font B"); serve the first one we have.
async fn font(State(app): State<AppState>, UrlPath((stack, range)): UrlPath<(String, String)>) -> Response {
    let ok_range = range
        .strip_suffix(".pbf")
        .and_then(|r| r.split_once('-'))
        .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit()));
    if !ok_range {
        return error(StatusCode::BAD_REQUEST, "bad glyph range");
    }
    for name in stack.split(',').map(str::trim).filter(|n| safe_name(n)) {
        if let Some(b) = read_file(app.cfg.paths.fonts_dir.join(name).join(&range)).await {
            return bytes(b, "application/x-protobuf", CACHE_DAY);
        }
    }
    error(StatusCode::NOT_FOUND, "no such font")
}

async fn sprite(State(app): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    let ctype = match name.rsplit_once('.').map(|(_, e)| e) {
        Some("json") => "application/json",
        Some("png") => "image/png",
        _ => return error(StatusCode::NOT_FOUND, "not found"),
    };
    serve_named(&app.cfg.paths.sprites_dir, &name, ctype, CACHE_DAY).await
}

/// `GET /data/*.geojson` (poster layers and POIs) plus `/data/poi_layers.json` (POI symbol config).
async fn data(State(app): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    if name == "poi_layers.json" {
        return match read_file(app.cfg.paths.poi_layers.clone()).await {
            Some(b) => bytes(b, "application/json", NO_CACHE),
            None => error(StatusCode::NOT_FOUND, "poi layer config not found"),
        };
    }
    if !name.ends_with(".geojson") {
        return error(StatusCode::NOT_FOUND, "not found");
    }
    serve_named(&app.cfg.paths.geojson_dir, &name, "application/geo+json", NO_CACHE).await
}
