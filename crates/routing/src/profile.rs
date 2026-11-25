//! Routing profiles (`profiles/*.toml`) and the per-edge cost function.

use crate::Verdict;
use graph::{
    tags::{Designation, EdgeTags, Highway, Smoothness, Surface, MTB_NONE},
    EdgeRec,
};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("{0}: {1}")]
    Io(String, #[source] std::io::Error),
    #[error("{0}: {1}")]
    Parse(String, #[source] toml::de::Error),
    #[error("{0}: {1}")]
    Invalid(String, String),
}

fn one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceFactors {
    #[serde(default = "one")]
    pub gravel: f32,
    #[serde(default = "one")]
    pub unpaved: f32,
    #[serde(default = "one")]
    pub paved: f32,
    #[serde(default = "one")]
    pub rough: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegalFactors {
    #[serde(default = "one")]
    pub uncertain: f32,
    #[serde(default = "one")]
    pub dismount: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hills {
    /// Extra metres of "length" per metre climbed.
    #[serde(default)]
    pub ascent_m_cost: f32,
    #[serde(default = "Hills::default_gradient")]
    pub max_gradient_pct: f32,
    #[serde(default = "one")]
    pub steep_factor: f32,
}

impl Hills {
    fn default_gradient() -> f32 {
        100.0
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Misc {
    #[serde(default = "one")]
    pub sac_scale_hiking_or_worse: f32,
    #[serde(default = "one")]
    pub mtb_scale_2_plus: f32,
}

macro_rules! all_default {
    ($($t:ty),*) => {$(
        impl Default for $t {
            fn default() -> Self {
                toml::from_str("").expect("every field has a default")
            }
        }
    )*};
}
all_default!(SurfaceFactors, LegalFactors, Hills, Misc);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProfile {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    highway: BTreeMap<String, f32>,
    #[serde(default)]
    surface: SurfaceFactors,
    #[serde(default)]
    legal: LegalFactors,
    #[serde(default)]
    hills: Hills,
    #[serde(default)]
    misc: Misc,
}

#[derive(Debug, Clone)]
pub struct Profile {
    /// File stem, e.g. `gravel`.
    pub id: String,
    pub name: String,
    pub description: String,
    /// Indexed by `Highway as usize`.
    pub highway: [f32; Highway::ALL.len()],
    pub surface: SurfaceFactors,
    pub legal: LegalFactors,
    pub hills: Hills,
    pub misc: Misc,
}

/// Surface as the cost model sees it (the map's display classes are coarser).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceCost {
    Gravel,
    Unpaved,
    Paved,
    Rough,
}

pub fn surface_cost(t: &EdgeTags) -> SurfaceCost {
    use Surface::*;
    if matches!(
        t.smoothness(),
        Smoothness::Horrible | Smoothness::VeryHorrible | Smoothness::Impassable
    ) {
        return SurfaceCost::Rough;
    }
    match t.surface() {
        Mud | Sand | Rock => SurfaceCost::Rough,
        Grass if t.tracktype >= 4 => SurfaceCost::Rough,
        Unpaved | Ground | Dirt | Earth if t.tracktype == 5 => SurfaceCost::Rough,
        Grass | Unpaved | Ground | Dirt | Earth => SurfaceCost::Unpaved,
        Compacted | FineGravel | Gravel | Pebblestone => SurfaceCost::Gravel,
        Asphalt | Concrete | PavingStones | Sett | Paved | Wood | Metal => SurfaceCost::Paved,
        None | Other => match t.tracktype {
            1 => SurfaceCost::Paved,
            2 => SurfaceCost::Gravel,
            3 | 4 => SurfaceCost::Unpaved,
            5 => SurfaceCost::Rough,
            _ => match t.highway() {
                Highway::Track | Highway::Path | Highway::Bridleway | Highway::Byway => SurfaceCost::Unpaved,
                _ => SurfaceCost::Paved,
            },
        },
    }
}

/// The highway class a profile prices: a recorded bridleway or byway counts as such whatever the
/// physical `highway=*` value is.
pub fn effective_highway(t: &EdgeTags) -> Highway {
    match t.designation() {
        Designation::PublicBridleway => Highway::Bridleway,
        Designation::RestrictedByway | Designation::Boat => Highway::Byway,
        _ => t.highway(),
    }
}

impl Profile {
    pub fn load(path: &Path) -> Result<Self, ProfileError> {
        let name = path.display().to_string();
        let txt = std::fs::read_to_string(path).map_err(|e| ProfileError::Io(name.clone(), e))?;
        let id = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self::parse(&id, &txt).map_err(|e| match e {
            ProfileError::Parse(_, e) => ProfileError::Parse(name, e),
            ProfileError::Invalid(_, m) => ProfileError::Invalid(name, m),
            other => other,
        })
    }

    pub fn parse(id: &str, toml_text: &str) -> Result<Self, ProfileError> {
        let raw: RawProfile = toml::from_str(toml_text).map_err(|e| ProfileError::Parse(id.to_owned(), e))?;
        let bad = |m: String| ProfileError::Invalid(id.to_owned(), m);
        let mut highway = [1.0f32; Highway::ALL.len()];
        for (k, v) in &raw.highway {
            let h = Highway::from_canonical(k).ok_or_else(|| bad(format!("unknown highway class {k:?}")))?;
            highway[h as usize] = *v;
        }
        let p = Profile {
            id: id.to_owned(),
            name: raw.name,
            description: raw.description,
            highway,
            surface: raw.surface,
            legal: raw.legal,
            hills: raw.hills,
            misc: raw.misc,
        };
        // A* needs every multiplier to be positive; zero or negative would break the lower bound.
        let s = &p.surface;
        let factors = p.highway.iter().copied().chain([
            s.gravel,
            s.unpaved,
            s.paved,
            s.rough,
            p.legal.uncertain,
            p.legal.dismount,
            p.hills.steep_factor,
            p.misc.sac_scale_hiking_or_worse,
            p.misc.mtb_scale_2_plus,
        ]);
        for f in factors {
            if f.is_nan() || f <= 0.0 {
                return Err(bad(format!("multipliers must be greater than zero (found {f})")));
            }
        }
        if p.hills.ascent_m_cost.is_nan() || p.hills.ascent_m_cost < 0.0 {
            return Err(bad("ascent_m_cost must not be negative".into()));
        }
        Ok(p)
    }

    /// Cost of traversing an edge in one direction; `f32::INFINITY` when it may not be used.
    pub fn edge_cost(&self, e: &EdgeRec, verdict: Verdict, reversed: bool) -> f32 {
        let t = &e.tags;
        if verdict == Verdict::No || !t.direction_open(reversed) {
            return f32::INFINITY;
        }
        let length = e.length_m.max(0.1);
        let ascent = if reversed { e.descent_m } else { e.ascent_m }.max(0.0);
        let mut f = self.highway[effective_highway(t) as usize];
        f *= match surface_cost(t) {
            SurfaceCost::Gravel => self.surface.gravel,
            SurfaceCost::Unpaved => self.surface.unpaved,
            SurfaceCost::Paved => self.surface.paved,
            SurfaceCost::Rough => self.surface.rough,
        };
        f *= match verdict {
            Verdict::Uncertain => self.legal.uncertain,
            Verdict::Dismount => self.legal.dismount,
            _ => 1.0,
        };
        if t.sac_scale >= 1 {
            f *= self.misc.sac_scale_hiking_or_worse;
        }
        if t.mtb_scale != MTB_NONE && t.mtb_scale >= 2 {
            f *= self.misc.mtb_scale_2_plus;
        }
        // Gradient over very short edges is DEM noise, not a hill.
        if length >= 30.0 && ascent / length * 100.0 > self.hills.max_gradient_pct {
            f *= self.hills.steep_factor;
        }
        (length + self.hills.ascent_m_cost * ascent) * f
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use graph::tags::{FLAG_BACKWARD, FLAG_FORWARD};

    fn gravel() -> Profile {
        Profile::parse("gravel", include_str!("../../../profiles/gravel.toml")).unwrap()
    }

    fn edge(f: impl FnOnce(&mut EdgeRec)) -> EdgeRec {
        let mut e = EdgeRec::zeroed();
        e.length_m = 1000.0;
        e.tags.flags = FLAG_FORWARD | FLAG_BACKWARD;
        e.tags.mtb_scale = MTB_NONE;
        f(&mut e);
        e
    }

    #[test]
    fn shipped_profiles_parse() {
        for (id, txt) in [
            ("gravel", include_str!("../../../profiles/gravel.toml")),
            ("road", include_str!("../../../profiles/road.toml")),
            ("direct", include_str!("../../../profiles/direct.toml")),
        ] {
            let p = Profile::parse(id, txt).unwrap();
            assert!(!p.name.is_empty(), "{id}");
        }
    }

    #[test]
    fn cost_table() {
        use Highway as H;
        use Surface as S;
        use Verdict::*;
        let p = gravel();
        // (what, edge, verdict, reversed, expected cost)
        let cases: Vec<(&str, EdgeRec, Verdict, bool, f32)> = vec![
            (
                "gravel track",
                edge(|e| {
                    e.tags.highway = H::Track as u8;
                    e.tags.surface = S::Gravel as u8
                }),
                Allowed,
                false,
                1000.0 * 0.8 * 0.85,
            ),
            (
                "unsurveyed track",
                edge(|e| e.tags.highway = H::Track as u8),
                Allowed,
                false,
                1000.0 * 0.8,
            ),
            (
                "uncertain track",
                edge(|e| e.tags.highway = H::Track as u8),
                Uncertain,
                false,
                1000.0 * 0.8 * 1.4,
            ),
            (
                "grade2 track without surface",
                edge(|e| {
                    e.tags.highway = H::Track as u8;
                    e.tags.tracktype = 2
                }),
                Allowed,
                false,
                1000.0 * 0.8 * 0.85,
            ),
            (
                "muddy bridleway",
                edge(|e| {
                    e.tags.highway = H::Bridleway as u8;
                    e.tags.surface = S::Mud as u8
                }),
                Allowed,
                false,
                1000.0 * 0.85 * 1.6,
            ),
            (
                "grass grade4",
                edge(|e| {
                    e.tags.highway = H::Track as u8;
                    e.tags.surface = S::Grass as u8;
                    e.tags.tracktype = 4
                }),
                Allowed,
                false,
                1000.0 * 0.8 * 1.6,
            ),
            (
                "grass ungraded",
                edge(|e| {
                    e.tags.highway = H::Track as u8;
                    e.tags.surface = S::Grass as u8
                }),
                Allowed,
                false,
                1000.0 * 0.8,
            ),
            (
                "bridleway designation on a path",
                edge(|e| {
                    e.tags.highway = H::Path as u8;
                    e.tags.designation = Designation::PublicBridleway as u8
                }),
                Allowed,
                false,
                1000.0 * 0.85,
            ),
            (
                "byway designation on a track",
                edge(|e| {
                    e.tags.highway = H::Track as u8;
                    e.tags.designation = Designation::Boat as u8
                }),
                Allowed,
                false,
                1000.0 * 0.85,
            ),
            (
                "lane",
                edge(|e| e.tags.highway = H::Unclassified as u8),
                Allowed,
                false,
                1000.0 * 1.2 * 1.15,
            ),
            (
                "primary road",
                edge(|e| e.tags.highway = H::Primary as u8),
                Allowed,
                false,
                1000.0 * 4.0 * 1.15,
            ),
            (
                "dismount footway",
                edge(|e| e.tags.highway = H::Footway as u8),
                Dismount,
                false,
                1000.0 * 1.3 * 1.15 * 3.0,
            ),
            (
                "technical path",
                edge(|e| {
                    e.tags.highway = H::Path as u8;
                    e.tags.mtb_scale = 2;
                    e.tags.sac_scale = 2
                }),
                Allowed,
                false,
                1000.0 * 1.1 * 2.5 * 2.0,
            ),
            (
                "mtb:scale 1 is fine",
                edge(|e| {
                    e.tags.highway = H::Path as u8;
                    e.tags.mtb_scale = 1
                }),
                Allowed,
                false,
                1000.0 * 1.1,
            ),
            (
                "climb forwards",
                edge(|e| {
                    e.tags.highway = H::Track as u8;
                    e.ascent_m = 50.0;
                    e.descent_m = 10.0
                }),
                Allowed,
                false,
                (1000.0 + 6.0 * 50.0) * 0.8,
            ),
            (
                "same edge backwards climbs its descent",
                edge(|e| {
                    e.tags.highway = H::Track as u8;
                    e.ascent_m = 50.0;
                    e.descent_m = 10.0
                }),
                Allowed,
                true,
                (1000.0 + 6.0 * 10.0) * 0.8,
            ),
            (
                "steeper than 18%",
                edge(|e| {
                    e.tags.highway = H::Track as u8;
                    e.ascent_m = 200.0
                }),
                Allowed,
                false,
                (1000.0 + 6.0 * 200.0) * 0.8 * 2.0,
            ),
            (
                "steep only uphill",
                edge(|e| {
                    e.tags.highway = H::Track as u8;
                    e.ascent_m = 200.0
                }),
                Allowed,
                true,
                1000.0 * 0.8,
            ),
            (
                "forbidden",
                edge(|e| e.tags.highway = H::Footway as u8),
                No,
                false,
                f32::INFINITY,
            ),
            (
                "one-way against the flow",
                edge(|e| {
                    e.tags.highway = H::Residential as u8;
                    e.tags.flags = FLAG_FORWARD
                }),
                Allowed,
                true,
                f32::INFINITY,
            ),
            (
                "one-way with the flow",
                edge(|e| {
                    e.tags.highway = H::Residential as u8;
                    e.tags.flags = FLAG_FORWARD
                }),
                Allowed,
                false,
                1000.0 * 1.3 * 1.15,
            ),
        ];
        for (what, e, verdict, reversed, want) in cases {
            let got = p.edge_cost(&e, verdict, reversed);
            assert!(
                got == want || (got - want).abs() < want.abs() * 1e-5,
                "{what}: got {got}, want {want}"
            );
        }
    }

    #[test]
    fn direct_profile_is_pure_distance() {
        let p = Profile::parse("direct", include_str!("../../../profiles/direct.toml")).unwrap();
        let e = edge(|e| {
            e.tags.highway = Highway::Primary as u8;
            e.ascent_m = 80.0
        });
        assert_eq!(p.edge_cost(&e, Verdict::Allowed, false), 1000.0);
        assert_eq!(p.edge_cost(&e, Verdict::Uncertain, true), 1000.0);
        assert_eq!(p.edge_cost(&e, Verdict::No, false), f32::INFINITY);
    }

    #[test]
    fn bad_profiles_are_rejected() {
        assert!(matches!(
            Profile::parse("x", "name='x'\n[highway]\nmotorway=1.0"),
            Err(ProfileError::Invalid(..))
        ));
        assert!(matches!(
            Profile::parse("x", "name='x'\n[highway]\ntrack=0.0"),
            Err(ProfileError::Invalid(..))
        ));
        assert!(matches!(
            Profile::parse("x", "name='x'\n[surface]\nsmooth=1.0"),
            Err(ProfileError::Parse(..))
        ));
        assert!(matches!(
            Profile::parse("x", "[highway]\ntrack=1.0"),
            Err(ProfileError::Parse(..))
        ));
    }
}
