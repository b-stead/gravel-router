//! JSON API: routing, snapping, elevation, saved routes and GPX export.

use crate::{
    gpx,
    store::{RouteInput, SavedRoute},
    AppState,
};
use axum::{
    extract::{Path as UrlPath, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use routing::{route::elevation_profile, RouteError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const MAX_WAYPOINTS: usize = 200;
const MAX_LINE_POINTS: usize = 200_000;

pub struct ApiError(StatusCode, Value);

impl ApiError {
    pub fn new(code: StatusCode, msg: impl Into<String>) -> Self {
        Self(code, json!({ "error": msg.into() }))
    }
    fn bad(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }
    fn not_found(what: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, format!("{what} not found"))
    }
    fn internal(e: impl std::fmt::Display) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

impl From<RouteError> for ApiError {
    fn from(e: RouteError) -> Self {
        let (status, code, waypoint) = match e {
            RouteError::NoSnap(i) => (StatusCode::UNPROCESSABLE_ENTITY, "no_snap", Some(i)),
            RouteError::NoRoute(i, _) => (StatusCode::UNPROCESSABLE_ENTITY, "no_route", Some(i)),
            RouteError::TooFewWaypoints => (StatusCode::BAD_REQUEST, "too_few_waypoints", None),
            RouteError::UnknownProfile(_) => (StatusCode::NOT_FOUND, "unknown_profile", None),
        };
        Self(
            status,
            json!({ "error": e.to_string(), "code": code, "waypoint": waypoint }),
        )
    }
}

type Api<T = Response> = Result<T, ApiError>;

fn valid_lon_lat(p: &[f64; 2]) -> bool {
    p[0].is_finite() && p[1].is_finite() && (-180.0..=180.0).contains(&p[0]) && (-90.0..=90.0).contains(&p[1])
}

/// Run blocking work (search, SQLite) off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Api<T> + Send + 'static) -> Api<T> {
    tokio::task::spawn_blocking(f).await.map_err(ApiError::internal)?
}

fn routing(app: &AppState) -> Api<(Arc<routing::Router>, Arc<crate::engine::Engine>)> {
    match (&app.router, &app.live) {
        (Some(r), Some(l)) => Ok((r.clone(), l.current())),
        _ => Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "no routing graph: run osm-import, then restart the server",
        )),
    }
}

// ---- profiles ----------------------------------------------------------------------------------

pub async fn profiles(State(app): State<AppState>) -> Api<Json<Value>> {
    let (_, engine) = routing(&app)?;
    // the default profile first, then alphabetical
    let mut list: Vec<_> = engine.tables.values().map(|t| &t.profile).collect();
    list.sort_by_key(|p| (p.id != "gravel", p.id.clone()));
    Ok(Json(json!(list
        .iter()
        .map(|p| json!({ "id": p.id, "name": p.name, "description": p.description }))
        .collect::<Vec<_>>())))
}

// ---- route -------------------------------------------------------------------------------------

fn default_profile() -> String {
    "gravel".into()
}

#[derive(Deserialize)]
pub struct RouteRequest {
    waypoints: Vec<[f64; 2]>,
    #[serde(default = "default_profile")]
    profile: String,
    #[serde(default)]
    avoid_edges: Vec<u32>,
}

/// `POST /api/route` -> GeoJSON Feature: LineString `[lon, lat, elevation]` plus stats as properties.
pub async fn route(State(app): State<AppState>, Json(req): Json<RouteRequest>) -> Api<Json<Value>> {
    if req.waypoints.len() > MAX_WAYPOINTS {
        return Err(ApiError::bad(format!("at most {MAX_WAYPOINTS} waypoints")));
    }
    if !req.waypoints.iter().all(valid_lon_lat) {
        return Err(ApiError::bad("waypoints must be [lon, lat] in degrees"));
    }
    let (router, engine) = routing(&app)?;
    let table = engine
        .tables
        .get(&req.profile)
        .cloned()
        .ok_or_else(|| RouteError::UnknownProfile(req.profile.clone()))?;
    blocking(move || {
        let started = Instant::now();
        let avoid: HashSet<u32> = req.avoid_edges.into_iter().collect();
        let r = router.route(&table, &engine.legal, app.dem.as_ref(), &req.waypoints, &avoid)?;
        // timings only: coordinates never go to the log
        tracing::info!(
            "route {}: {} waypoints, {:.1} km, {} nodes settled, {:.0} ms",
            r.profile,
            req.waypoints.len(),
            r.distance_m / 1000.0,
            r.settled_nodes,
            started.elapsed().as_secs_f64() * 1000.0
        );
        let mut props = serde_json::to_value(&r).map_err(ApiError::internal)?;
        let coordinates = props
            .as_object_mut()
            .and_then(|o| o.remove("coordinates"))
            .unwrap_or(Value::Null);
        Ok(Json(json!({
            "type": "Feature",
            "geometry": { "type": "LineString", "coordinates": coordinates },
            "properties": props,
        })))
    })
    .await
}

// ---- snap --------------------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct SnapQuery {
    lon: f64,
    lat: f64,
    #[serde(default = "default_profile")]
    profile: String,
}

pub async fn snap(State(app): State<AppState>, Query(q): Query<SnapQuery>) -> Api<Json<Value>> {
    if !valid_lon_lat(&[q.lon, q.lat]) {
        return Err(ApiError::bad("lon/lat out of range"));
    }
    let (router, engine) = routing(&app)?;
    let table = engine
        .tables
        .get(&q.profile)
        .cloned()
        .ok_or_else(|| RouteError::UnknownProfile(q.profile.clone()))?;
    let s = router.snap(&table, q.lon, q.lat, &HashSet::new()).ok_or_else(|| {
        ApiError(
            StatusCode::NOT_FOUND,
            json!({ "error": "nothing rideable within 300 m", "code": "no_snap" }),
        )
    })?;
    let tags = router.graph.edges()[s.edge as usize].tags;
    let ruling = engine.rules.evaluate(&tags);
    Ok(Json(json!({
        "lon": s.lon, "lat": s.lat, "edge_id": s.edge,
        "name": router.graph.name(s.edge), "ref": router.graph.ref_(s.edge),
        "highway": tags.highway().as_str(), "surface_class": tags.surface_class().as_str(),
        "rideable": ruling.verdict.rideable(), "reason": ruling.reason,
        "distance_m": (s.dist_m * 10.0).round() / 10.0,
    })))
}

// ---- elevation along a line --------------------------------------------------------------------

#[derive(Deserialize)]
pub struct LineRequest {
    coords: Vec<[f64; 2]>,
}

pub async fn elevation_line(State(app): State<AppState>, Json(req): Json<LineRequest>) -> Api<Json<Value>> {
    if req.coords.len() > MAX_LINE_POINTS || !req.coords.iter().all(valid_lon_lat) {
        return Err(ApiError::bad("coords must be up to 200,000 [lon, lat] pairs"));
    }
    blocking(move || {
        let Some(dem) = app.dem.as_ref() else {
            return Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "no DEM: run scripts/dem_to_bin.py",
            ));
        };
        let (samples, up, down) = elevation_profile(dem, &req.coords);
        let samples: Vec<Value> = samples
            .iter()
            .map(|(d, z)| json!({ "d_m": (d * 10.0).round() / 10.0, "elev_m": (f64::from(*z) * 10.0).round() / 10.0 }))
            .collect();
        Ok(Json(
            json!({ "samples": samples, "ascent_m": up.round(), "descent_m": down.round() }),
        ))
    })
    .await
}

// ---- saved routes ------------------------------------------------------------------------------

pub async fn routes_list(State(app): State<AppState>) -> Api<Json<Value>> {
    blocking(move || Ok(Json(json!(app.store.list().map_err(ApiError::internal)?)))).await
}

pub async fn routes_create(State(app): State<AppState>, Json(input): Json<RouteInput>) -> Api {
    blocking(move || {
        let id = app.store.create(input).map_err(ApiError::internal)?;
        let saved = app
            .store
            .get(id)
            .map_err(ApiError::internal)?
            .ok_or_else(|| ApiError::not_found("route"))?;
        tracing::info!("saved route {id}");
        Ok((StatusCode::CREATED, Json(saved)).into_response())
    })
    .await
}

fn load(app: &AppState, id: i64) -> Api<SavedRoute> {
    app.store
        .get(id)
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::not_found("route"))
}

/// `GET /api/routes/:id` (JSON) and `GET /api/routes/:id.gpx`.
pub async fn routes_get(State(app): State<AppState>, UrlPath(id): UrlPath<String>) -> Api {
    let (id, as_gpx) = match id.strip_suffix(".gpx") {
        Some(n) => (n, true),
        None => (id.as_str(), false),
    };
    let id: i64 = id.parse().map_err(|_| ApiError::not_found("route"))?;
    blocking(move || {
        let r = load(&app, id)?;
        if !as_gpx {
            return Ok(Json(r).into_response());
        }
        let export = GpxRequest {
            name: Some(r.summary.name.clone()),
            profile: Some(r.summary.profile.clone()),
            waypoints: serde_json::from_value(r.waypoints).unwrap_or_default(),
            geometry: r.geometry,
            stats: Some(r.stats),
        };
        gpx_response(export, r.summary.updated.max(0) as u64)
    })
    .await
}

pub async fn routes_update(
    State(app): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(input): Json<RouteInput>,
) -> Api {
    blocking(move || {
        if !app.store.update(id, input).map_err(ApiError::internal)? {
            return Err(ApiError::not_found("route"));
        }
        Ok(Json(load(&app, id)?).into_response())
    })
    .await
}

pub async fn routes_delete(State(app): State<AppState>, UrlPath(id): UrlPath<i64>) -> Api {
    blocking(move || match app.store.delete(id).map_err(ApiError::internal)? {
        true => Ok(StatusCode::NO_CONTENT.into_response()),
        false => Err(ApiError::not_found("route")),
    })
    .await
}

// ---- GPX ---------------------------------------------------------------------------------------

/// Body of `POST /api/gpx`: an unsaved route as the frontend holds it.
#[derive(Deserialize)]
pub struct GpxRequest {
    name: Option<String>,
    profile: Option<String>,
    #[serde(default)]
    waypoints: Vec<[f64; 2]>,
    /// GeoJSON LineString
    geometry: Value,
    stats: Option<Value>,
}

fn file_name(name: &str) -> String {
    let mut slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while slug.contains("--") {
        slug = slug.replace("--", "-");
    }
    let slug = slug.trim_matches('-');
    format!("{}.gpx", if slug.is_empty() { "route" } else { slug })
}

fn gpx_response(req: GpxRequest, time: u64) -> Api {
    let track: Vec<Vec<f64>> = serde_json::from_value(req.geometry.get("coordinates").cloned().unwrap_or(Value::Null))
        .map_err(|_| ApiError::bad("geometry must be a GeoJSON LineString"))?;
    if track.len() < 2 {
        return Err(ApiError::bad("the route has no geometry to export"));
    }
    let name = req
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Gravel Router route".into());
    let num = |k: &str| req.stats.as_ref().and_then(|s| s.get(k)).and_then(Value::as_f64);
    let mut parts = Vec::new();
    if let Some(d) = num("distance_m") {
        parts.push(format!("{:.1} km", d / 1000.0));
    }
    if let (Some(up), Some(down)) = (num("ascent_m"), num("descent_m")) {
        parts.push(format!("{up:.0} m ascent, {down:.0} m descent"));
    }
    if let Some(p) = &req.profile {
        parts.push(format!("profile: {p}"));
    }
    let body = gpx::write(&gpx::GpxRoute {
        name: &name,
        description: &parts.join(" · "),
        waypoints: &req.waypoints,
        track: &track,
        time,
    });
    Ok((
        [
            (header::CONTENT_TYPE, "application/gpx+xml".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{}\"", file_name(&name)),
            ),
        ],
        body,
    )
        .into_response())
}

pub async fn gpx_export(Json(req): Json<GpxRequest>) -> Api {
    gpx_response(
        req,
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn gpx_file_names_are_safe() {
        assert_eq!(super::file_name("Leith Hill & back!"), "leith-hill-back.gpx");
        assert_eq!(super::file_name("../../etc/passwd"), "etc-passwd.gpx");
        assert_eq!(super::file_name("…"), "route.gpx");
    }
}
