//! WGS84 <-> OSGB36 British National Grid, implemented directly: a 7-parameter Helmert datum shift
//! followed by the Ordnance Survey Transverse Mercator series ("A guide to coordinate systems in
//! Great Britain", annexes B and C). Accurate to a few metres, which is ample for a 50 m DEM.

struct Ellipsoid {
    a: f64,
    b: f64,
}
const WGS84: Ellipsoid = Ellipsoid {
    a: 6_378_137.0,
    b: 6_356_752.314_245,
};
const AIRY: Ellipsoid = Ellipsoid {
    a: 6_377_563.396,
    b: 6_356_256.909,
};

const F0: f64 = 0.999_601_271_7;
const LAT0: f64 = 49.0;
const LON0: f64 = -2.0;
const E0: f64 = 400_000.0;
const N0: f64 = -100_000.0;

// WGS84 -> OSGB36 Helmert parameters (metres, ppm, arc-seconds).
const TX: f64 = -446.448;
const TY: f64 = 125.157;
const TZ: f64 = -542.060;
const S_PPM: f64 = 20.4894;
const RX_SEC: f64 = -0.1502;
const RY_SEC: f64 = -0.2470;
const RZ_SEC: f64 = -0.8421;

fn to_cartesian(lat: f64, lon: f64, el: &Ellipsoid) -> [f64; 3] {
    let e2 = 1.0 - (el.b * el.b) / (el.a * el.a);
    let nu = el.a / (1.0 - e2 * lat.sin().powi(2)).sqrt();
    [
        nu * lat.cos() * lon.cos(),
        nu * lat.cos() * lon.sin(),
        (1.0 - e2) * nu * lat.sin(),
    ]
}

fn from_cartesian(p: [f64; 3], el: &Ellipsoid) -> (f64, f64) {
    let e2 = 1.0 - (el.b * el.b) / (el.a * el.a);
    let lon = p[1].atan2(p[0]);
    let r = p[0].hypot(p[1]);
    let mut lat = (p[2] / (r * (1.0 - e2))).atan();
    for _ in 0..8 {
        let nu = el.a / (1.0 - e2 * lat.sin().powi(2)).sqrt();
        let next = ((p[2] + e2 * nu * lat.sin()) / r).atan();
        let done = (next - lat).abs() < 1e-13;
        lat = next;
        if done {
            break;
        }
    }
    (lat, lon)
}

/// `sign` = 1.0 for WGS84 -> OSGB36, -1.0 for the (first-order) reverse.
fn helmert(p: [f64; 3], sign: f64) -> [f64; 3] {
    let sec = std::f64::consts::PI / 648_000.0;
    let (rx, ry, rz) = (
        sign * RX_SEC * sec,
        sign * RY_SEC * sec,
        sign * RZ_SEC * sec,
    );
    let s = 1.0 + sign * S_PPM * 1e-6;
    [
        sign * TX + s * p[0] - rz * p[1] + ry * p[2],
        sign * TY + rz * p[0] + s * p[1] - rx * p[2],
        sign * TZ - ry * p[0] + rx * p[1] + s * p[2],
    ]
}

fn meridional_arc(lat: f64) -> f64 {
    let n = (AIRY.a - AIRY.b) / (AIRY.a + AIRY.b);
    let (n2, n3) = (n * n, n * n * n);
    let lat0 = LAT0.to_radians();
    let (d, s) = (lat - lat0, lat + lat0);
    AIRY.b
        * F0
        * ((1.0 + n + 1.25 * n2 + 1.25 * n3) * d
            - (3.0 * n + 3.0 * n2 + 2.625 * n3) * d.sin() * s.cos()
            + (1.875 * n2 + 1.875 * n3) * (2.0 * d).sin() * (2.0 * s).cos()
            - (35.0 / 24.0) * n3 * (3.0 * d).sin() * (3.0 * s).cos())
}

/// WGS84 longitude/latitude in degrees -> (easting, northing) in metres.
pub fn wgs84_to_bng(lon: f64, lat: f64) -> (f64, f64) {
    let p = helmert(
        to_cartesian(lat.to_radians(), lon.to_radians(), &WGS84),
        1.0,
    );
    let (lat, lon) = from_cartesian(p, &AIRY);

    let e2 = 1.0 - (AIRY.b * AIRY.b) / (AIRY.a * AIRY.a);
    let (sin, cos, tan) = (lat.sin(), lat.cos(), lat.tan());
    let nu = AIRY.a * F0 / (1.0 - e2 * sin * sin).sqrt();
    let rho = AIRY.a * F0 * (1.0 - e2) / (1.0 - e2 * sin * sin).powf(1.5);
    let eta2 = nu / rho - 1.0;
    let (t2, t4) = (tan * tan, tan.powi(4));

    let i = meridional_arc(lat) + N0;
    let ii = nu / 2.0 * sin * cos;
    let iii = nu / 24.0 * sin * cos.powi(3) * (5.0 - t2 + 9.0 * eta2);
    let iiia = nu / 720.0 * sin * cos.powi(5) * (61.0 - 58.0 * t2 + t4);
    let iv = nu * cos;
    let v = nu / 6.0 * cos.powi(3) * (nu / rho - t2);
    let vi = nu / 120.0 * cos.powi(5) * (5.0 - 18.0 * t2 + t4 + 14.0 * eta2 - 58.0 * t2 * eta2);

    let dl = lon - LON0.to_radians();
    (
        E0 + iv * dl + v * dl.powi(3) + vi * dl.powi(5),
        i + ii * dl.powi(2) + iii * dl.powi(4) + iiia * dl.powi(6),
    )
}

/// (easting, northing) in metres -> WGS84 (longitude, latitude) in degrees.
pub fn bng_to_wgs84(easting: f64, northing: f64) -> (f64, f64) {
    let e2 = 1.0 - (AIRY.b * AIRY.b) / (AIRY.a * AIRY.a);
    let mut lat = LAT0.to_radians();
    loop {
        lat += (northing - N0 - meridional_arc(lat)) / (AIRY.a * F0);
        if (northing - N0 - meridional_arc(lat)).abs() < 1e-5 {
            break;
        }
    }
    let (sin, cos, tan) = (lat.sin(), lat.cos(), lat.tan());
    let nu = AIRY.a * F0 / (1.0 - e2 * sin * sin).sqrt();
    let rho = AIRY.a * F0 * (1.0 - e2) / (1.0 - e2 * sin * sin).powf(1.5);
    let eta2 = nu / rho - 1.0;
    let (t2, t4, t6) = (tan * tan, tan.powi(4), tan.powi(6));

    let vii = tan / (2.0 * rho * nu);
    let viii = tan / (24.0 * rho * nu.powi(3)) * (5.0 + 3.0 * t2 + eta2 - 9.0 * t2 * eta2);
    let ix = tan / (720.0 * rho * nu.powi(5)) * (61.0 + 90.0 * t2 + 45.0 * t4);
    let x = 1.0 / (cos * nu);
    let xi = 1.0 / (cos * 6.0 * nu.powi(3)) * (nu / rho + 2.0 * t2);
    let xii = 1.0 / (cos * 120.0 * nu.powi(5)) * (5.0 + 28.0 * t2 + 24.0 * t4);
    let xiia = 1.0 / (cos * 5040.0 * nu.powi(7)) * (61.0 + 662.0 * t2 + 1320.0 * t4 + 720.0 * t6);

    let de = easting - E0;
    let lat_airy = lat - vii * de.powi(2) + viii * de.powi(4) - ix * de.powi(6);
    let lon_airy =
        LON0.to_radians() + x * de - xi * de.powi(3) + xii * de.powi(5) - xiia * de.powi(7);

    let p = helmert(to_cartesian(lat_airy, lon_airy, &AIRY), -1.0);
    let (lat, lon) = from_cartesian(p, &WGS84);
    (lon.to_degrees(), lat.to_degrees())
}

/// Two-letter OS grid reference with 10 m precision, e.g. `NN 1667 7128`; empty outside the grid.
pub fn grid_ref(easting: f64, northing: f64) -> String {
    if !(0.0..700_000.0).contains(&easting) || !(0.0..1_300_000.0).contains(&northing) {
        return String::new();
    }
    const L: &[u8] = b"ABCDEFGHJKLMNOPQRSTUVWXYZ";
    let (e100, n100) = (
        (easting / 100_000.0) as usize,
        (northing / 100_000.0) as usize,
    );
    let l1 = (19 - n100) - (19 - n100) % 5 + (e100 + 10) / 5;
    let l2 = (19 - n100) * 5 % 25 + e100 % 5;
    format!(
        "{}{} {:04} {:04}",
        L[l1] as char,
        L[l2] as char,
        (easting % 100_000.0 / 10.0) as u32,
        (northing % 100_000.0 / 10.0) as u32
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference values from pyproj (EPSG:4326 -> EPSG:27700, Helmert/towgs84 path differs from
    // OSTN15 by a few metres, hence the tolerance).
    const POINTS: &[(&str, f64, f64, f64, f64)] = &[
        (
            "Ben Nevis summit",
            -5.003_508,
            56.796_849,
            216_677.2,
            771_281.4,
        ),
        (
            "Greenwich observatory",
            -0.001_475,
            51.477_928,
            538_884.5,
            177_334.6,
        ),
    ];

    #[test]
    fn known_points_forward() {
        for &(name, lon, lat, e, n) in POINTS {
            let (ge, gn) = wgs84_to_bng(lon, lat);
            assert!(
                (ge - e).abs() < 6.0 && (gn - n).abs() < 6.0,
                "{name}: got {ge:.1}, {gn:.1}"
            );
        }
    }

    #[test]
    fn round_trip() {
        for &(name, lon, lat, _, _) in POINTS {
            let (e, n) = wgs84_to_bng(lon, lat);
            let (lon2, lat2) = bng_to_wgs84(e, n);
            assert!(
                (lon - lon2).abs() < 2e-6 && (lat - lat2).abs() < 2e-6,
                "{name}: {lon2}, {lat2}"
            );
        }
    }

    #[test]
    fn grid_refs() {
        assert_eq!(grid_ref(216_677.2, 771_281.4), "NN 1667 7128");
        assert_eq!(grid_ref(538_884.5, 177_334.6), "TQ 3888 7733");
        assert_eq!(grid_ref(-1.0, 0.0), "");
    }
}
