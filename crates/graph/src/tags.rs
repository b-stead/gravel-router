//! OSM tags kept per edge, as compact enums. Every enum round-trips through its OSM string so the
//! legal rules, tile properties and API can all speak in tag values.

macro_rules! tag_enum {
    ($(#[$m:meta])* $name:ident { $($var:ident = $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
        #[repr(u8)]
        pub enum $name { #[default] $($var),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub const fn as_str(self) -> &'static str { match self { $($name::$var => $s),+ } }
            /// Exact match on the canonical string only (aliases are handled by `parse`).
            pub fn from_canonical(s: &str) -> Option<Self> { match s { $($s => Some($name::$var),)+ _ => None } }
            pub fn from_u8(v: u8) -> Self { Self::ALL.get(v as usize).copied().unwrap_or_default() }
        }
    };
}

tag_enum!(
    /// `highway=*` after folding `_link` variants into their parent class.
    Highway {
    Track = "track", Path = "path", Bridleway = "bridleway", Cycleway = "cycleway", Footway = "footway",
    Byway = "byway", Unclassified = "unclassified", Tertiary = "tertiary", Secondary = "secondary",
    Primary = "primary", Residential = "residential", LivingStreet = "living_street", Service = "service",
    Road = "road", Steps = "steps", Trunk = "trunk",
});

tag_enum!(Surface {
    None = "", Asphalt = "asphalt", Concrete = "concrete", PavingStones = "paving_stones", Sett = "sett",
    Paved = "paved", Compacted = "compacted", FineGravel = "fine_gravel", Gravel = "gravel",
    Pebblestone = "pebblestone", Unpaved = "unpaved", Ground = "ground", Dirt = "dirt", Earth = "earth",
    Grass = "grass", Mud = "mud", Sand = "sand", Wood = "wood", Metal = "metal", Rock = "rock", Other = "other",
});

tag_enum!(Smoothness {
    None = "", Excellent = "excellent", Good = "good", Intermediate = "intermediate", Bad = "bad",
    VeryBad = "very_bad", Horrible = "horrible", VeryHorrible = "very_horrible", Impassable = "impassable",
});

tag_enum!(Designation {
    None = "", PublicFootpath = "public_footpath", PublicBridleway = "public_bridleway",
    RestrictedByway = "restricted_byway", Boat = "byway_open_to_all_traffic", CorePath = "core_path",
    Other = "other",
});

tag_enum!(Access {
    None = "", Yes = "yes", Permissive = "permissive", Private = "private", No = "no",
    Destination = "destination", Customers = "customers", Agricultural = "agricultural",
    Forestry = "forestry", Designated = "designated", Other = "other",
});

tag_enum!(Bicycle {
    None = "", Yes = "yes", Designated = "designated", Permissive = "permissive", No = "no",
    Dismount = "dismount", Private = "private", Destination = "destination",
    UseSidepath = "use_sidepath", Other = "other",
});

tag_enum!(Foot {
    None = "", Yes = "yes", Designated = "designated", Permissive = "permissive", No = "no",
    Private = "private", Other = "other",
});

tag_enum!(
    /// `footway=*` sub-tag.
    FootwayKind { None = "", Sidewalk = "sidewalk", Crossing = "crossing", Other = "other" });

tag_enum!(
    /// `service=*` sub-tag.
    ServiceKind {
    None = "", Driveway = "driveway", ParkingAisle = "parking_aisle", Alley = "alley", Other = "other",
});

tag_enum!(Country { Unknown = "unknown", England = "england", Wales = "wales", Scotland = "scotland" });

impl Highway {
    pub fn parse(s: &str) -> Option<Self> {
        Self::from_canonical(s.strip_suffix("_link").unwrap_or(s))
    }
    /// Carriageways shared with motor traffic (already drawn by the base map).
    pub fn is_road(self) -> bool {
        use Highway::*;
        matches!(
            self,
            Unclassified | Tertiary | Secondary | Primary | Residential | LivingStreet | Service | Road | Trunk
        )
    }
}

impl Surface {
    pub fn parse(s: &str) -> Self {
        let base = s.split([':', ';']).next().unwrap_or(s).trim();
        Self::from_canonical(base).unwrap_or(match base {
            "" => Surface::None,
            "chipseal" | "tarmac" | "bitumen" => Surface::Asphalt,
            "cobblestone" | "unhewn_cobblestone" | "bricks" | "brick" => Surface::Sett,
            "woodchips" | "soil" | "clay" => Surface::Ground,
            "grass_paver" => Surface::Unpaved,
            "stone" | "rocks" | "bare_rock" | "scree" | "shingle" => Surface::Rock,
            "metal_grid" => Surface::Metal,
            "boardwalk" => Surface::Wood,
            _ => Surface::Other,
        })
    }
}

impl Smoothness {
    pub fn parse(s: &str) -> Self {
        Self::from_canonical(s).unwrap_or_default()
    }
}

impl Designation {
    pub fn parse(s: &str) -> Self {
        Self::from_canonical(s).unwrap_or(match s {
            "" => Designation::None,
            "public_bridleway;public_footpath" | "bridleway" => Designation::PublicBridleway,
            "byway" | "public_byway" => Designation::Boat,
            "footpath" => Designation::PublicFootpath,
            _ => Designation::Other,
        })
    }
}

impl Access {
    pub fn parse(s: &str) -> Self {
        Self::from_canonical(s).unwrap_or(match s {
            "" => Access::None,
            "public" | "permit" => Access::Yes,
            "delivery" | "residents" => Access::Destination,
            "military" | "restricted" | "emergency" | "official" => Access::No,
            _ => Access::Other,
        })
    }
}

impl Bicycle {
    pub fn parse(s: &str) -> Self {
        Self::from_canonical(s).unwrap_or(match s {
            "" => Bicycle::None,
            "official" | "public" => Bicycle::Yes,
            "customers" | "delivery" => Bicycle::Destination,
            _ => Bicycle::Other,
        })
    }
}

impl Foot {
    pub fn parse(s: &str) -> Self {
        Self::from_canonical(s).unwrap_or(if s.is_empty() { Foot::None } else { Foot::Other })
    }
}

impl FootwayKind {
    pub fn parse(s: &str) -> Self {
        Self::from_canonical(s).unwrap_or(if s.is_empty() { Self::None } else { Self::Other })
    }
}

impl ServiceKind {
    pub fn parse(s: &str) -> Self {
        Self::from_canonical(s).unwrap_or(if s.is_empty() { Self::None } else { Self::Other })
    }
}

pub const FLAG_LIT: u8 = 1;
/// Bicycles may travel from -> to.
pub const FLAG_FORWARD: u8 = 2;
/// Bicycles may travel to -> from.
pub const FLAG_BACKWARD: u8 = 4;

/// `mtb:scale` value meaning "not tagged".
pub const MTB_NONE: u8 = 255;

/// Fixed-width tag block stored on every edge (16 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct EdgeTags {
    pub highway: u8,
    pub surface: u8,
    /// 0 = untagged, 1..=5 = grade1..grade5
    pub tracktype: u8,
    pub smoothness: u8,
    pub designation: u8,
    pub access: u8,
    pub bicycle: u8,
    pub foot: u8,
    /// 0 = untagged, 1 = hiking .. 6 = difficult_alpine_hiking
    pub sac_scale: u8,
    /// `MTB_NONE` = untagged, else 0..=6
    pub mtb_scale: u8,
    /// 0 = untagged, 1 = excellent .. 6 = no
    pub trail_visibility: u8,
    /// 0 = unknown
    pub maxspeed_mph: u8,
    pub footway: u8,
    pub service: u8,
    pub country: u8,
    pub flags: u8,
}

impl EdgeTags {
    pub fn highway(&self) -> Highway {
        Highway::from_u8(self.highway)
    }
    pub fn surface(&self) -> Surface {
        Surface::from_u8(self.surface)
    }
    pub fn smoothness(&self) -> Smoothness {
        Smoothness::from_u8(self.smoothness)
    }
    pub fn designation(&self) -> Designation {
        Designation::from_u8(self.designation)
    }
    pub fn access(&self) -> Access {
        Access::from_u8(self.access)
    }
    pub fn bicycle(&self) -> Bicycle {
        Bicycle::from_u8(self.bicycle)
    }
    pub fn foot(&self) -> Foot {
        Foot::from_u8(self.foot)
    }
    pub fn footway(&self) -> FootwayKind {
        FootwayKind::from_u8(self.footway)
    }
    pub fn service(&self) -> ServiceKind {
        ServiceKind::from_u8(self.service)
    }
    pub fn country(&self) -> Country {
        Country::from_u8(self.country)
    }
    pub fn lit(&self) -> bool {
        self.flags & FLAG_LIT != 0
    }

    /// Whether a bicycle may traverse the edge in the given direction (one-way rules only).
    pub fn direction_open(&self, reversed: bool) -> bool {
        self.flags & if reversed { FLAG_BACKWARD } else { FLAG_FORWARD } != 0
    }

    /// Display surface class used for map styling and breakdowns.
    pub fn surface_class(&self) -> SurfaceClass {
        use Surface::*;
        match self.surface() {
            Asphalt | Concrete | PavingStones | Sett | Paved | Wood | Metal => SurfaceClass::Paved,
            Compacted | FineGravel | Gravel | Pebblestone => SurfaceClass::Gravel,
            Unpaved | Ground | Dirt | Earth | Grass | Mud | Sand | Rock => SurfaceClass::Unpaved,
            None | Other => match self.tracktype {
                1 => SurfaceClass::Paved,
                2 => SurfaceClass::Gravel,
                3..=5 => SurfaceClass::Unpaved,
                _ if self.highway().is_road() || self.highway() == Highway::Cycleway => SurfaceClass::Paved,
                _ => SurfaceClass::Unknown,
            },
        }
    }
}

tag_enum!(SurfaceClass { Unknown = "unknown", Paved = "paved", Gravel = "gravel", Unpaved = "unpaved" });

pub fn parse_tracktype(s: &str) -> u8 {
    match s {
        "grade1" => 1,
        "grade2" => 2,
        "grade3" => 3,
        "grade4" => 4,
        "grade5" => 5,
        _ => 0,
    }
}

pub fn parse_sac_scale(s: &str) -> u8 {
    match s {
        "hiking" => 1,
        "mountain_hiking" => 2,
        "demanding_mountain_hiking" => 3,
        "alpine_hiking" => 4,
        "demanding_alpine_hiking" => 5,
        "difficult_alpine_hiking" => 6,
        _ => 0,
    }
}

pub fn parse_mtb_scale(s: &str) -> u8 {
    match s.trim_end_matches(['+', '-']).parse::<u8>() {
        Ok(v) if v <= 6 => v,
        _ => MTB_NONE,
    }
}

pub fn parse_trail_visibility(s: &str) -> u8 {
    match s {
        "excellent" => 1,
        "good" => 2,
        "intermediate" => 3,
        "bad" => 4,
        "horrible" => 5,
        "no" => 6,
        _ => 0,
    }
}

/// `maxspeed=*` in mph (UK default unit is mph only when suffixed; bare numbers are km/h).
pub fn parse_maxspeed_mph(s: &str) -> u8 {
    let s = s.trim();
    let mph = if let Some(v) = s.strip_suffix("mph") {
        v.trim().parse::<f32>().ok()
    } else {
        s.parse::<f32>().ok().map(|kmh| kmh / 1.609_344)
    };
    mph.map(|v| v.round().clamp(0.0, 255.0) as u8).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums_round_trip() {
        for &h in Highway::ALL {
            assert_eq!(Highway::parse(h.as_str()), Some(h));
            assert_eq!(Highway::from_u8(h as u8), h);
        }
        assert_eq!(Highway::parse("primary_link"), Some(Highway::Primary));
        assert_eq!(Highway::parse("motorway"), None);
        assert_eq!(Surface::parse("concrete:plates"), Surface::Concrete);
        assert_eq!(Surface::parse("tarmac"), Surface::Asphalt);
        assert_eq!(Surface::parse("weird"), Surface::Other);
        assert_eq!(Designation::parse("byway_open_to_all_traffic"), Designation::Boat);
        assert_eq!(parse_maxspeed_mph("30 mph"), 30);
        assert_eq!(parse_maxspeed_mph("48"), 30);
        assert_eq!(parse_mtb_scale("2+"), 2);
        assert_eq!(parse_mtb_scale(""), MTB_NONE);
    }

    #[test]
    fn surface_class_falls_back_to_tracktype_then_highway() {
        let mut t: EdgeTags = bytemuck::Zeroable::zeroed();
        t.highway = Highway::Track as u8;
        assert_eq!(t.surface_class(), SurfaceClass::Unknown);
        t.tracktype = 2;
        assert_eq!(t.surface_class(), SurfaceClass::Gravel);
        t.surface = Surface::Grass as u8;
        assert_eq!(t.surface_class(), SurfaceClass::Unpaved);
        let mut r: EdgeTags = bytemuck::Zeroable::zeroed();
        r.highway = Highway::Tertiary as u8;
        assert_eq!(r.surface_class(), SurfaceClass::Paved);
    }
}
