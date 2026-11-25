//! Data-driven legal model: `profiles/legal.toml` -> a verdict per edge.

use graph::tags::{Access, Bicycle, Country, Designation, EdgeTags, Foot, FootwayKind, Highway, ServiceKind};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum Verdict {
    Allowed = 0,
    Uncertain = 1,
    No = 2,
    /// Legal on foot only; counted as allowed and costed by the profile's `dismount` factor.
    Dismount = 3,
}

impl Verdict {
    /// The three-way class used for map colouring and route breakdowns.
    pub fn rideable(self) -> &'static str {
        match self {
            Verdict::Allowed | Verdict::Dismount => "allowed",
            Verdict::Uncertain => "uncertain",
            Verdict::No => "no",
        }
    }
    pub fn from_u8(v: u8) -> Self {
        [Verdict::Allowed, Verdict::Uncertain, Verdict::No, Verdict::Dismount][(v & 3) as usize]
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LegalError {
    #[error("{0}: {1}")]
    Io(String, #[source] std::io::Error),
    #[error("legal rules: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("legal rule {rule} ({reason:?}): {msg}")]
    Rule { rule: usize, reason: String, msg: String },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    reason: String,
    when: BTreeMap<String, OneOrMany>,
    all: Option<Verdict>,
    england: Option<Verdict>,
    wales: Option<Verdict>,
    scotland: Option<Verdict>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRules {
    rule: Vec<RawRule>,
}

#[derive(Clone, Copy)]
enum Key {
    Highway,
    Bicycle,
    Designation,
    Access,
    Foot,
    Footway,
    Service,
}

/// One compiled condition: the tag's enum value must have its bit set in `mask`.
struct Cond {
    key: Key,
    mask: u64,
}

struct Rule {
    reason: String,
    conds: Vec<Cond>,
    /// Indexed by `Country as usize`.
    verdict: [Verdict; 4],
}

pub struct LegalRules {
    rules: Vec<Rule>,
}

/// Verdict for one edge plus the rule that produced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ruling<'a> {
    pub verdict: Verdict,
    pub reason: &'a str,
}

fn mask_for(key: Key, values: &[String]) -> Result<u64, String> {
    // (canonical string, discriminant) for every value of the tag's enum
    let table: Vec<(&str, u8)> = match key {
        Key::Highway => Highway::ALL.iter().map(|v| (v.as_str(), *v as u8)).collect(),
        Key::Bicycle => Bicycle::ALL.iter().map(|v| (v.as_str(), *v as u8)).collect(),
        Key::Designation => Designation::ALL.iter().map(|v| (v.as_str(), *v as u8)).collect(),
        Key::Access => Access::ALL.iter().map(|v| (v.as_str(), *v as u8)).collect(),
        Key::Foot => Foot::ALL.iter().map(|v| (v.as_str(), *v as u8)).collect(),
        Key::Footway => FootwayKind::ALL.iter().map(|v| (v.as_str(), *v as u8)).collect(),
        Key::Service => ServiceKind::ALL.iter().map(|v| (v.as_str(), *v as u8)).collect(),
    };
    let mut mask = 0u64;
    for v in values {
        if v == "*" {
            // present with any value: everything except the "absent" variant (the empty string)
            mask |= table
                .iter()
                .filter(|(s, _)| !s.is_empty())
                .fold(0, |m, (_, d)| m | 1 << d);
        } else if let Some((_, d)) = table.iter().find(|(s, _)| s == v) {
            mask |= 1 << d;
        } else {
            let known: Vec<_> = table
                .iter()
                .map(|(s, _)| if s.is_empty() { "\"\"" } else { s })
                .collect();
            return Err(format!("unknown value {v:?}; expected one of {}", known.join(", ")));
        }
    }
    Ok(mask)
}

impl LegalRules {
    pub fn load(path: &Path) -> Result<Self, LegalError> {
        let txt = std::fs::read_to_string(path).map_err(|e| LegalError::Io(path.display().to_string(), e))?;
        Self::parse(&txt)
    }

    pub fn parse(toml_text: &str) -> Result<Self, LegalError> {
        let raw: RawRules = toml::from_str(toml_text)?;
        let mut rules = Vec::with_capacity(raw.rule.len());
        for (i, r) in raw.rule.into_iter().enumerate() {
            let err = |msg: String| LegalError::Rule {
                rule: i + 1,
                reason: r.reason.clone(),
                msg,
            };
            let mut conds = Vec::new();
            for (k, v) in &r.when {
                let key = match k.as_str() {
                    "highway" => Key::Highway,
                    "bicycle" => Key::Bicycle,
                    "designation" => Key::Designation,
                    "access" => Key::Access,
                    "foot" => Key::Foot,
                    "footway" => Key::Footway,
                    "service" => Key::Service,
                    other => return Err(err(format!("unknown tag {other:?} in `when`"))),
                };
                let values = match v {
                    OneOrMany::One(s) => std::slice::from_ref(s),
                    OneOrMany::Many(v) => v.as_slice(),
                };
                conds.push(Cond {
                    key,
                    mask: mask_for(key, values).map_err(|m| err(format!("{k}: {m}")))?,
                });
            }
            let pick = |c: Option<Verdict>| {
                c.or(r.all)
                    .ok_or_else(|| err("needs `all` or a verdict for every country".into()))
            };
            let all = pick(None);
            let verdict = [
                // unknown country (offshore, or outside the country polygons): the most cautious of the three
                [pick(r.england)?, pick(r.wales)?, pick(r.scotland)?]
                    .into_iter()
                    .max_by_key(|v| match v {
                        Verdict::Allowed => 0,
                        Verdict::Dismount => 1,
                        Verdict::Uncertain => 2,
                        Verdict::No => 3,
                    })
                    .or(all.ok())
                    .unwrap(),
                pick(r.england)?,
                pick(r.wales)?,
                pick(r.scotland)?,
            ];
            rules.push(Rule {
                reason: r.reason,
                conds,
                verdict,
            });
        }
        Ok(Self { rules })
    }

    /// First matching rule wins; edges no rule covers are `uncertain`.
    pub fn evaluate(&self, t: &EdgeTags) -> Ruling<'_> {
        let country = (t.country as usize).min(Country::Scotland as usize);
        for r in &self.rules {
            let hit = r.conds.iter().all(|c| {
                let v = match c.key {
                    Key::Highway => t.highway,
                    Key::Bicycle => t.bicycle,
                    Key::Designation => t.designation,
                    Key::Access => t.access,
                    Key::Foot => t.foot,
                    Key::Footway => t.footway,
                    Key::Service => t.service,
                };
                c.mask & (1u64 << v) != 0
            });
            if hit {
                return Ruling {
                    verdict: r.verdict[country],
                    reason: &r.reason,
                };
            }
        }
        Ruling {
            verdict: Verdict::Uncertain,
            reason: "no legal rule matched",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use Country::*;
    use Verdict::*;

    fn rules() -> LegalRules {
        LegalRules::parse(include_str!("../../../profiles/legal.toml")).unwrap()
    }

    #[derive(Default)]
    struct T {
        highway: Option<Highway>,
        bicycle: Bicycle,
        designation: Designation,
        access: Access,
        footway: FootwayKind,
        service: ServiceKind,
    }

    fn verdict(r: &LegalRules, t: &T, c: Country) -> Verdict {
        let mut e = EdgeTags::zeroed();
        e.highway = t.highway.unwrap_or(Highway::Track) as u8;
        e.bicycle = t.bicycle as u8;
        e.designation = t.designation as u8;
        e.access = t.access as u8;
        e.footway = t.footway as u8;
        e.service = t.service as u8;
        e.country = c as u8;
        r.evaluate(&e).verdict
    }

    /// (description, tags, England, Wales, Scotland)
    fn table() -> Vec<(&'static str, T, Verdict, Verdict, Verdict)> {
        let h = |h| Some(h);
        vec![
            (
                "plain track",
                T {
                    highway: h(Highway::Track),
                    ..T::default()
                },
                Uncertain,
                Uncertain,
                Allowed,
            ),
            (
                "plain path",
                T {
                    highway: h(Highway::Path),
                    ..T::default()
                },
                Uncertain,
                Uncertain,
                Allowed,
            ),
            (
                "plain footway",
                T {
                    highway: h(Highway::Footway),
                    ..T::default()
                },
                No,
                No,
                Allowed,
            ),
            (
                "bridleway",
                T {
                    highway: h(Highway::Bridleway),
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "cycleway",
                T {
                    highway: h(Highway::Cycleway),
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "steps",
                T {
                    highway: h(Highway::Steps),
                    ..T::default()
                },
                No,
                No,
                No,
            ),
            (
                "steps even with bicycle=yes",
                T {
                    highway: h(Highway::Steps),
                    bicycle: Bicycle::Yes,
                    ..T::default()
                },
                No,
                No,
                No,
            ),
            (
                "tertiary road",
                T {
                    highway: h(Highway::Tertiary),
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "public footpath on a track",
                T {
                    highway: h(Highway::Track),
                    designation: Designation::PublicFootpath,
                    ..T::default()
                },
                No,
                No,
                Allowed,
            ),
            (
                "public bridleway on a path",
                T {
                    highway: h(Highway::Path),
                    designation: Designation::PublicBridleway,
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "restricted byway",
                T {
                    designation: Designation::RestrictedByway,
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "BOAT",
                T {
                    designation: Designation::Boat,
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "core path footway",
                T {
                    highway: h(Highway::Footway),
                    designation: Designation::CorePath,
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "private track",
                T {
                    access: Access::Private,
                    ..T::default()
                },
                No,
                No,
                No,
            ),
            (
                "access=no track",
                T {
                    access: Access::No,
                    ..T::default()
                },
                No,
                No,
                No,
            ),
            (
                "access=no but bicycle=yes",
                T {
                    access: Access::No,
                    bicycle: Bicycle::Yes,
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            // precedence: designation beats access
            (
                "private drive carrying a bridleway",
                T {
                    highway: h(Highway::Service),
                    access: Access::Private,
                    designation: Designation::PublicBridleway,
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            // precedence: bicycle beats designation
            (
                "bridleway with bicycle=no",
                T {
                    designation: Designation::PublicBridleway,
                    bicycle: Bicycle::No,
                    ..T::default()
                },
                No,
                No,
                No,
            ),
            (
                "footpath with bicycle=yes",
                T {
                    highway: h(Highway::Footway),
                    designation: Designation::PublicFootpath,
                    bicycle: Bicycle::Yes,
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "permissive track",
                T {
                    access: Access::Permissive,
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "bicycle=permissive path",
                T {
                    highway: h(Highway::Path),
                    bicycle: Bicycle::Permissive,
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "dismount footway",
                T {
                    highway: h(Highway::Footway),
                    bicycle: Bicycle::Dismount,
                    ..T::default()
                },
                Dismount,
                Dismount,
                Dismount,
            ),
            (
                "bicycle=no road",
                T {
                    highway: h(Highway::Primary),
                    bicycle: Bicycle::No,
                    ..T::default()
                },
                No,
                No,
                No,
            ),
            (
                "sidewalk",
                T {
                    highway: h(Highway::Footway),
                    footway: FootwayKind::Sidewalk,
                    ..T::default()
                },
                No,
                No,
                No,
            ),
            (
                "crossing",
                T {
                    highway: h(Highway::Footway),
                    footway: FootwayKind::Crossing,
                    ..T::default()
                },
                No,
                No,
                No,
            ),
            (
                "shared-use sidewalk",
                T {
                    highway: h(Highway::Footway),
                    footway: FootwayKind::Sidewalk,
                    bicycle: Bicycle::Yes,
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
            (
                "forestry track",
                T {
                    access: Access::Forestry,
                    ..T::default()
                },
                Uncertain,
                Uncertain,
                Allowed,
            ),
            (
                "driveway",
                T {
                    highway: h(Highway::Service),
                    service: ServiceKind::Driveway,
                    ..T::default()
                },
                Uncertain,
                Uncertain,
                Uncertain,
            ),
            (
                "service road",
                T {
                    highway: h(Highway::Service),
                    ..T::default()
                },
                Allowed,
                Allowed,
                Allowed,
            ),
        ]
    }

    #[test]
    fn legal_table_per_country() {
        let r = rules();
        for (what, tags, e, w, s) in table() {
            assert_eq!(verdict(&r, &tags, England), e, "{what} in England");
            assert_eq!(verdict(&r, &tags, Wales), w, "{what} in Wales");
            assert_eq!(verdict(&r, &tags, Scotland), s, "{what} in Scotland");
        }
    }

    #[test]
    fn unknown_country_takes_the_most_cautious_verdict() {
        let r = rules();
        assert_eq!(
            verdict(
                &r,
                &T {
                    highway: Some(Highway::Footway),
                    ..T::default()
                },
                Unknown
            ),
            No
        );
        assert_eq!(
            verdict(
                &r,
                &T {
                    highway: Some(Highway::Track),
                    ..T::default()
                },
                Unknown
            ),
            Uncertain
        );
    }

    #[test]
    fn reasons_and_errors() {
        let r = rules();
        let mut e = EdgeTags::zeroed();
        e.highway = Highway::Footway as u8;
        e.country = England as u8;
        assert!(r.evaluate(&e).reason.contains("footway"));
        let bad = LegalRules::parse("[[rule]]\nreason='x'\nwhen={ highway='motorway' }\nall='no'\n");
        assert!(matches!(bad, Err(LegalError::Rule { .. })));
        let missing = LegalRules::parse("[[rule]]\nreason='x'\nwhen={ highway='track' }\nscotland='no'\n");
        assert!(matches!(missing, Err(LegalError::Rule { .. })));
    }
}
