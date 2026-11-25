//! Way filter and tag extraction (SPEC §4.2 steps 1–2).

use graph::tags::{self, EdgeTags, Highway, FLAG_BACKWARD, FLAG_FORWARD, FLAG_LIT};

/// A kept way, before node resolution.
pub struct RawWay {
    pub id: i64,
    pub tags: EdgeTags,
    pub name: String,
    pub ref_: String,
    pub refs: Vec<i64>,
}

/// Apply the way filter and pack the retained tags. `None` = not part of the cycling network.
pub fn parse_way<'a>(
    id: i64,
    way_tags: impl Iterator<Item = (&'a str, &'a str)>,
    refs: impl Iterator<Item = i64>,
) -> Option<RawWay> {
    let mut t: EdgeTags = bytemuck::Zeroable::zeroed();
    t.mtb_scale = tags::MTB_NONE;
    let (mut highway, mut name, mut ref_, mut prow_ref) = ("", "", "", "");
    let (mut oneway, mut oneway_bicycle, mut junction) = ("", "", "");
    let (mut contraflow, mut area, mut motorroad) = (false, false, false);

    for (k, v) in way_tags {
        match k {
            "highway" => highway = v,
            "surface" => t.surface = tags::Surface::parse(v) as u8,
            "tracktype" => t.tracktype = tags::parse_tracktype(v),
            "smoothness" => t.smoothness = tags::Smoothness::parse(v) as u8,
            "designation" => t.designation = tags::Designation::parse(v) as u8,
            "access" => t.access = tags::Access::parse(v) as u8,
            "bicycle" => t.bicycle = tags::Bicycle::parse(v) as u8,
            "foot" => t.foot = tags::Foot::parse(v) as u8,
            "sac_scale" => t.sac_scale = tags::parse_sac_scale(v),
            "mtb:scale" => t.mtb_scale = tags::parse_mtb_scale(v),
            "trail_visibility" => t.trail_visibility = tags::parse_trail_visibility(v),
            "maxspeed" => t.maxspeed_mph = tags::parse_maxspeed_mph(v),
            "footway" => t.footway = tags::FootwayKind::parse(v) as u8,
            "service" => t.service = tags::ServiceKind::parse(v) as u8,
            "lit" => {
                if !matches!(v, "no" | "disused") {
                    t.flags |= FLAG_LIT;
                }
            }
            "name" => name = v,
            "ref" => ref_ = v,
            "prow_ref" => prow_ref = v,
            "oneway" => oneway = v,
            "oneway:bicycle" => oneway_bicycle = v,
            "junction" => junction = v,
            "area" => area = v == "yes",
            "motorroad" => motorroad = v == "yes",
            "cycleway" | "cycleway:left" | "cycleway:right" | "cycleway:both" => {
                contraflow |= v.starts_with("opposite");
            }
            _ => {}
        }
    }

    // motorway*, construction, proposed, abandoned and everything else unlisted fail to parse
    let hw = Highway::parse(highway)?;
    if area || motorroad {
        return None;
    }
    if hw == Highway::Trunk && !matches!(t.bicycle(), tags::Bicycle::Yes | tags::Bicycle::Designated) {
        return None;
    }
    t.highway = hw as u8;

    // One-way streets bind cyclists on roads and cycleways; off-road they are ignored, and
    // `oneway:bicycle=no` or a contraflow lane opens the reverse direction.
    let offroad = matches!(
        hw,
        Highway::Track | Highway::Path | Highway::Bridleway | Highway::Footway | Highway::Byway | Highway::Steps
    );
    let both = FLAG_FORWARD | FLAG_BACKWARD;
    let dir = match oneway {
        "yes" | "1" | "true" => FLAG_FORWARD,
        "-1" | "reverse" => FLAG_BACKWARD,
        "no" | "0" | "false" => both,
        _ if matches!(junction, "roundabout" | "circular") => FLAG_FORWARD,
        _ => both,
    };
    t.flags |= if offroad || oneway_bicycle == "no" || contraflow {
        both
    } else {
        dir
    };

    let refs: Vec<i64> = refs.collect();
    if refs.len() < 2 {
        return None;
    }
    Some(RawWay {
        id,
        tags: t,
        name: name.to_owned(),
        ref_: if ref_.is_empty() { prow_ref } else { ref_ }.to_owned(),
        refs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use graph::tags::{Bicycle, Designation, Surface};

    fn parse(tags: &[(&str, &str)]) -> Option<RawWay> {
        parse_way(1, tags.iter().copied(), [1, 2, 3].into_iter())
    }

    #[test]
    fn filter() {
        assert!(parse(&[("highway", "track")]).is_some());
        assert!(parse(&[("highway", "motorway")]).is_none());
        assert!(parse(&[("highway", "motorway_link")]).is_none());
        assert!(parse(&[("highway", "construction")]).is_none());
        assert!(parse(&[("highway", "trunk")]).is_none());
        assert!(parse(&[("highway", "trunk"), ("bicycle", "yes")]).is_some());
        assert!(parse(&[("highway", "pedestrian"), ("area", "yes")]).is_none());
        assert!(parse(&[("highway", "footway"), ("area", "yes")]).is_none());
        assert!(parse(&[("building", "yes")]).is_none());
        assert!(parse_way(1, [("highway", "track")].into_iter(), [1].into_iter()).is_none());
    }

    #[test]
    fn tags_are_packed() {
        let w = parse(&[
            ("highway", "track"),
            ("surface", "fine_gravel"),
            ("tracktype", "grade2"),
            ("designation", "public_bridleway"),
            ("bicycle", "designated"),
            ("name", "Ridgeway"),
            ("prow_ref", "Uffington BW 12"),
        ])
        .unwrap();
        assert_eq!(w.tags.surface(), Surface::FineGravel);
        assert_eq!(w.tags.tracktype, 2);
        assert_eq!(w.tags.designation(), Designation::PublicBridleway);
        assert_eq!(w.tags.bicycle(), Bicycle::Designated);
        assert_eq!((w.name.as_str(), w.ref_.as_str()), ("Ridgeway", "Uffington BW 12"));
    }

    #[test]
    fn oneway_rules() {
        let open = |tags: &[(&str, &str)]| {
            let t = parse(tags).unwrap().tags;
            (t.direction_open(false), t.direction_open(true))
        };
        assert_eq!(open(&[("highway", "residential")]), (true, true));
        assert_eq!(open(&[("highway", "residential"), ("oneway", "yes")]), (true, false));
        assert_eq!(open(&[("highway", "residential"), ("oneway", "-1")]), (false, true));
        assert_eq!(
            open(&[("highway", "residential"), ("oneway", "yes"), ("oneway:bicycle", "no")]),
            (true, true)
        );
        assert_eq!(
            open(&[
                ("highway", "residential"),
                ("oneway", "yes"),
                ("cycleway", "opposite_lane")
            ]),
            (true, true)
        );
        assert_eq!(
            open(&[("highway", "tertiary"), ("junction", "roundabout")]),
            (true, false)
        );
        assert_eq!(open(&[("highway", "cycleway"), ("oneway", "yes")]), (true, false));
        // off-road one-ways are ignored
        assert_eq!(open(&[("highway", "track"), ("oneway", "yes")]), (true, true));
    }
}
