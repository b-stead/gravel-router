//! GPX 1.1 writer: a `<rte>` of the user's waypoints plus a `<trk>` with elevation.

use std::fmt::Write;

pub struct GpxRoute<'a> {
    pub name: &'a str,
    pub description: &'a str,
    /// `[lon, lat]` waypoints the route was built from.
    pub waypoints: &'a [[f64; 2]],
    /// `[lon, lat, elevation_m]` (a missing third ordinate omits `<ele>`).
    pub track: &'a [Vec<f64>],
    /// Seconds since the Unix epoch, for `<metadata><time>`.
    pub time: u64,
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // control characters other than tab/newline are not legal XML 1.0
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// `2026-11-25T22:15:00Z` from Unix seconds (proleptic Gregorian, days-from-civil inverted).
pub fn rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

pub fn write(r: &GpxRoute) -> String {
    let mut x = String::with_capacity(r.track.len() * 70 + 1024);
    x.push_str(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<gpx version=\"1.1\" creator=\"Gravel Router\" xmlns=\"http://www.topografix.com/GPX/1/1\" ",
        "xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" ",
        "xsi:schemaLocation=\"http://www.topografix.com/GPX/1/1 http://www.topografix.com/GPX/1/1/gpx.xsd\">\n"
    ));
    let (name, desc) = (esc(r.name), esc(r.description));
    let _ = writeln!(
        x,
        "  <metadata>\n    <name>{name}</name>\n    <desc>{desc}</desc>\n    <time>{}</time>\n  </metadata>",
        rfc3339(r.time)
    );
    if !r.waypoints.is_empty() {
        let _ = writeln!(x, "  <rte>\n    <name>{name}</name>");
        for (i, w) in r.waypoints.iter().enumerate() {
            let _ = writeln!(
                x,
                "    <rtept lat=\"{:.6}\" lon=\"{:.6}\"><name>WP{}</name></rtept>",
                w[1],
                w[0],
                i + 1
            );
        }
        x.push_str("  </rte>\n");
    }
    let _ = writeln!(
        x,
        "  <trk>\n    <name>{name}</name>\n    <desc>{desc}</desc>\n    <trkseg>"
    );
    for p in r.track.iter().filter(|p| p.len() >= 2) {
        match p.get(2) {
            Some(ele) => {
                let _ = writeln!(
                    x,
                    "      <trkpt lat=\"{:.6}\" lon=\"{:.6}\"><ele>{:.1}</ele></trkpt>",
                    p[1], p[0], ele
                );
            }
            None => {
                let _ = writeln!(x, "      <trkpt lat=\"{:.6}\" lon=\"{:.6}\"/>", p[1], p[0]);
            }
        }
    }
    x.push_str("    </trkseg>\n  </trk>\n</gpx>\n");
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn sample() -> String {
        write(&GpxRoute {
            name: "Leith Hill & <back> \"again\"",
            description: "61.2 km · 812 m ascent · profile: gravel",
            waypoints: &[[-0.3302, 51.4467], [-0.3712, 51.1762]],
            track: &[
                vec![-0.3302, 51.4467, 9.5],
                vec![-0.3312, 51.4401, 11.0],
                vec![-0.3712, 51.1762],
            ],
            time: 1_795_644_900,
        })
    }

    #[test]
    fn timestamps() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_795_644_900), "2026-11-25T22:15:00Z");
    }

    #[test]
    fn structure_and_escaping() {
        let x = sample();
        assert!(x.contains("<name>Leith Hill &amp; &lt;back&gt; &quot;again&quot;</name>"));
        assert!(x.contains("<rtept lat=\"51.446700\" lon=\"-0.330200\"><name>WP1</name></rtept>"));
        assert!(x.contains("<trkpt lat=\"51.446700\" lon=\"-0.330200\"><ele>9.5</ele></trkpt>"));
        assert!(x.contains("<trkpt lat=\"51.176200\" lon=\"-0.371200\"/>"));
        assert_eq!(x.matches("<trkpt").count(), 3);
        assert!(
            x.find("<rte>").unwrap() < x.find("<trk>").unwrap(),
            "schema order: rte before trk"
        );
    }

    /// Validates against the official GPX 1.1 schema with `xmllint` (libxml2; preinstalled on macOS,
    /// `libxml2-utils` on Debian/Ubuntu).
    #[test]
    fn validates_against_the_gpx_1_1_xsd() {
        let xsd = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/gpx-1.1.xsd");
        if Command::new("xmllint").arg("--version").output().is_err() {
            eprintln!("skipping: xmllint is not installed");
            return;
        }
        let file = std::env::temp_dir().join(format!("gravel-router-{}.gpx", std::process::id()));
        std::fs::write(&file, sample()).unwrap();
        let out = Command::new("xmllint")
            .arg("--noout")
            .arg("--schema")
            .arg(&xsd)
            .arg(&file)
            .output()
            .unwrap();
        std::fs::remove_file(&file).ok();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
}
