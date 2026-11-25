//! Multi-waypoint routing and the route description returned by the API.

use crate::{
    router::{CostTable, Legal, Piece, RouteError, Router, Snap},
    Verdict,
};
use graph::haversine_m;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

/// DEM sampling interval for route profiles and climb totals.
pub const PROFILE_STEP_M: f64 = 25.0;
/// Rises and falls smaller than this are treated as DEM ripple, not climbing.
pub const CLIMB_HYSTERESIS_M: f32 = 2.0;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct LegSummary {
    pub distance_m: f64,
    pub ascent_m: f64,
    pub descent_m: f64,
    /// Index range of this leg in the route's coordinates (inclusive; legs share their join point).
    pub start_idx: usize,
    pub end_idx: usize,
}

#[derive(Serialize, Debug, Clone, Default, PartialEq)]
pub struct Breakdown {
    pub by_rideable: BTreeMap<&'static str, f64>,
    pub by_surface_class: BTreeMap<&'static str, f64>,
    pub by_highway: BTreeMap<&'static str, f64>,
}

/// A run of consecutive coordinates with constant attributes, for colouring the drawn route.
/// Serialised as `[start_idx, end_idx, highway, surface_class, rideable, name]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub start_idx: usize,
    pub end_idx: usize,
    pub highway: &'static str,
    pub surface_class: &'static str,
    pub rideable: &'static str,
    pub name: String,
}

impl Serialize for Segment {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (
            self.start_idx,
            self.end_idx,
            self.highway,
            self.surface_class,
            self.rideable,
            &self.name,
        )
            .serialize(s)
    }
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct SnappedWaypoint {
    pub lon: f64,
    pub lat: f64,
    pub edge_id: u32,
    /// How far the waypoint was moved to reach the network.
    pub snap_m: f64,
}

#[derive(Serialize, Debug, Clone)]
pub struct Route {
    /// `[lon, lat, elevation_m]`; elevation is 0 where the DEM has no data.
    pub coordinates: Vec<[f64; 3]>,
    pub distance_m: f64,
    pub ascent_m: f64,
    pub descent_m: f64,
    pub legs: Vec<LegSummary>,
    pub breakdown: Breakdown,
    pub segments: Vec<Segment>,
    pub warnings: Vec<String>,
    pub waypoints: Vec<SnappedWaypoint>,
    /// Graph edges used, in order (ids are only meaningful until the next import).
    pub edge_ids: Vec<u32>,
    pub profile: String,
    #[serde(skip)]
    pub settled_nodes: usize,
}

fn km(m: f64) -> String {
    if m >= 1000.0 {
        format!("{:.1} km", m / 1000.0)
    } else {
        format!("{:.0} m", (m / 10.0).round() * 10.0)
    }
}

/// Elevation samples along a line: `(distance_m, elevation_m)` plus hysteresis-filtered totals.
pub fn elevation_profile(dem: &dem::Dem, pts: &[[f64; 2]]) -> (Vec<(f64, f32)>, f32, f32) {
    let mut samples = Vec::new();
    let mut climb = dem::Climb::new(CLIMB_HYSTERESIS_M);
    dem.sample_line(pts, PROFILE_STEP_M, |d, z| {
        samples.push((d, z));
        climb.push(z);
    });
    let (up, down) = climb.totals();
    (samples, up, down)
}

impl Router {
    /// Route through `waypoints` (`[lon, lat]`) in order; each leg is searched independently.
    pub fn route(
        &self,
        table: &CostTable,
        legal: &Legal,
        dem: Option<&dem::Dem>,
        waypoints: &[[f64; 2]],
        avoid: &HashSet<u32>,
    ) -> Result<Route, RouteError> {
        if waypoints.len() < 2 {
            return Err(RouteError::TooFewWaypoints);
        }
        let snaps: Vec<Snap> = waypoints
            .iter()
            .enumerate()
            .map(|(i, w)| self.snap(table, w[0], w[1], avoid).ok_or(RouteError::NoSnap(i + 1)))
            .collect::<Result<_, _>>()?;

        let edges = self.graph.edges();
        let mut coords: Vec<[f64; 2]> = Vec::new();
        let mut segments: Vec<Segment> = Vec::new();
        let mut breakdown = Breakdown::default();
        let mut legs = Vec::new();
        let mut edge_ids: Vec<u32> = Vec::new();
        let mut settled_nodes = 0;
        let (mut dismount_m, mut technical_m, mut steep_m) = (0.0f64, 0.0f64, 0.0f64);

        for (i, pair) in snaps.windows(2).enumerate() {
            let leg = self
                .leg(table, &pair[0], &pair[1], avoid)
                .ok_or(RouteError::NoRoute(i + 1, i + 2))?;
            settled_nodes += leg.settled;
            let leg_start = coords.len().saturating_sub(1);
            let mut leg_m = 0.0;
            for piece in &leg.pieces {
                let pts = self.piece_geometry(piece);
                let len: f64 = pts.windows(2).map(|w| haversine_m(w[0], w[1])).sum();
                let start_idx = coords.len().saturating_sub(1);
                // pieces join end to start: drop the duplicated point
                let skip = usize::from(coords.last().is_some_and(|l| haversine_m(*l, pts[0]) < 0.01));
                coords.extend_from_slice(&pts[skip..]);
                if coords.len() < 2 {
                    continue;
                }
                let end_idx = coords.len() - 1;
                leg_m += len;
                self.account(
                    table,
                    legal,
                    piece,
                    len,
                    &mut breakdown,
                    &mut dismount_m,
                    &mut technical_m,
                    &mut steep_m,
                );

                let e = &edges[piece.edge as usize];
                let seg = Segment {
                    start_idx,
                    end_idx,
                    highway: e.tags.highway().as_str(),
                    surface_class: e.tags.surface_class().as_str(),
                    rideable: legal.of(piece.edge).rideable(),
                    name: self.graph.name(piece.edge).to_owned(),
                };
                match segments.last_mut() {
                    Some(last)
                        if (last.highway, last.surface_class, last.rideable, last.name.as_str())
                            == (seg.highway, seg.surface_class, seg.rideable, seg.name.as_str()) =>
                    {
                        last.end_idx = end_idx
                    }
                    _ => segments.push(seg),
                }
                if edge_ids.last() != Some(&piece.edge) {
                    edge_ids.push(piece.edge);
                }
            }
            if coords.is_empty() {
                // both waypoints snapped to the very same point
                coords.push([pair[0].lon, pair[0].lat]);
            }
            legs.push(LegSummary {
                distance_m: leg_m,
                ascent_m: 0.0,
                descent_m: 0.0,
                start_idx: leg_start,
                end_idx: coords.len() - 1,
            });
        }

        // elevation: per-vertex heights for the geometry, sampled totals per leg
        let mut coordinates: Vec<[f64; 3]> = coords.iter().map(|c| [c[0], c[1], 0.0]).collect();
        if let Some(dem) = dem {
            for c in &mut coordinates {
                c[2] = dem
                    .elevation_wgs84(c[0], c[1])
                    .map_or(0.0, |z| (f64::from(z) * 10.0).round() / 10.0);
            }
            for leg in &mut legs {
                let (up, down) = dem.climb(&coords[leg.start_idx..=leg.end_idx], PROFILE_STEP_M, CLIMB_HYSTERESIS_M);
                (leg.ascent_m, leg.descent_m) = (f64::from(up).round(), f64::from(down).round());
            }
        }

        let total = |f: fn(&LegSummary) -> f64| legs.iter().map(f).sum::<f64>();
        let mut warnings = Vec::new();
        let get = |m: &BTreeMap<&'static str, f64>, k: &str| m.get(k).copied().unwrap_or(0.0);
        let uncertain = get(&breakdown.by_rideable, "uncertain");
        if uncertain >= 50.0 {
            warnings.push(format!(
                "{} on tracks or paths of uncertain legal status",
                km(uncertain)
            ));
        }
        if dismount_m >= 10.0 {
            warnings.push(format!("{} where cyclists must dismount", km(dismount_m)));
        }
        for (class, label) in [("trunk", "trunk road"), ("primary", "primary road")] {
            let m = get(&breakdown.by_highway, class);
            if m >= 100.0 {
                warnings.push(format!("uses {label} for {}", km(m)));
            }
        }
        if technical_m >= 100.0 {
            warnings.push(format!(
                "{} on technical trail (mtb:scale 2+ or sac_scale)",
                km(technical_m)
            ));
        }
        if steep_m >= 100.0 {
            warnings.push(format!(
                "{} steeper than {:.0}%",
                km(steep_m),
                table.profile.hills.max_gradient_pct
            ));
        }
        for (i, s) in snaps.iter().enumerate() {
            if s.dist_m > 75.0 {
                warnings.push(format!(
                    "waypoint {} is {} from the nearest usable way",
                    i + 1,
                    km(s.dist_m)
                ));
            }
        }
        for m in [
            &mut breakdown.by_rideable,
            &mut breakdown.by_surface_class,
            &mut breakdown.by_highway,
        ] {
            m.values_mut().for_each(|v| *v = v.round());
        }
        for k in ["allowed", "uncertain", "no"] {
            breakdown.by_rideable.entry(k).or_insert(0.0);
        }

        Ok(Route {
            coordinates,
            distance_m: total(|l| l.distance_m).round(),
            ascent_m: total(|l| l.ascent_m),
            descent_m: total(|l| l.descent_m),
            legs: legs
                .into_iter()
                .map(|mut l| {
                    l.distance_m = l.distance_m.round();
                    l
                })
                .collect(),
            breakdown,
            segments,
            warnings,
            waypoints: snaps
                .iter()
                .map(|s| SnappedWaypoint {
                    lon: s.lon,
                    lat: s.lat,
                    edge_id: s.edge,
                    snap_m: (s.dist_m * 10.0).round() / 10.0,
                })
                .collect(),
            edge_ids,
            profile: table.profile.id.clone(),
            settled_nodes,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn account(
        &self,
        table: &CostTable,
        legal: &Legal,
        piece: &Piece,
        len: f64,
        breakdown: &mut Breakdown,
        dismount_m: &mut f64,
        technical_m: &mut f64,
        steep_m: &mut f64,
    ) {
        let e = &self.graph.edges()[piece.edge as usize];
        let verdict = legal.of(piece.edge);
        *breakdown.by_rideable.entry(verdict.rideable()).or_default() += len;
        *breakdown
            .by_surface_class
            .entry(e.tags.surface_class().as_str())
            .or_default() += len;
        *breakdown.by_highway.entry(e.tags.highway().as_str()).or_default() += len;
        if verdict == Verdict::Dismount {
            *dismount_m += len;
        }
        if e.tags.sac_scale >= 2 || (e.tags.mtb_scale != graph::tags::MTB_NONE && e.tags.mtb_scale >= 2) {
            *technical_m += len;
        }
        let climb = if piece.reversed() { e.descent_m } else { e.ascent_m };
        if e.length_m >= 30.0 && climb / e.length_m * 100.0 > table.profile.hills.max_gradient_pct {
            *steep_m += len;
        }
    }
}
