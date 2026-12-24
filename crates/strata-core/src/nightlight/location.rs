//! Where the sun is reckoned for when `nightLight.location` is not set: the
//! time zone's main city, from tzdata's `zone1970.tab` (`zone.tab` on an
//! older tzdata). In a wide zone that can be an hour of sun time out; the
//! option fixes it.

use std::path::PathBuf;

use super::sun::Place;

/// The zoneinfo directories, in the order jiff looks in them.
fn zoneinfo_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("TZDIR") {
        dirs.push(PathBuf::from(dir));
    }
    dirs.push("/usr/share/zoneinfo".into());
    dirs.push("/etc/zoneinfo".into());
    dirs
}

/// The main city of the IANA zone `name` ("Europe/London", or a link to
/// one such as "US/Eastern"), or none when the tables are missing or do not
/// list it (UTC, a fixed offset).
pub fn from_zone(name: &str) -> Option<Place> {
    for dir in zoneinfo_dirs() {
        let links = std::fs::read_to_string(dir.join("tzdata.zi")).unwrap_or_default();
        let zone = canonical(&links, name);
        for table in ["zone1970.tab", "zone.tab"] {
            if let Ok(text) = std::fs::read_to_string(dir.join(table)) {
                if let Some(place) = lookup(&text, &zone) {
                    return Some(place);
                }
            }
        }
    }
    None
}

/// The zone a link name stands for, from tzdata.zi's `L <zone> <link>`
/// lines (a few links in a row at most); the name itself when it is no
/// link.
pub fn canonical(links: &str, name: &str) -> String {
    let mut zone = name.to_owned();
    for _ in 0..4 {
        let target = links.lines().find_map(|line| {
            let mut fields = line.split_whitespace();
            (fields.next() == Some("L"))
                .then(|| fields.next())
                .flatten()
                .filter(|_| fields.next() == Some(zone.as_str()))
        });
        match target {
            Some(t) => zone = t.to_owned(),
            None => break,
        }
    }
    zone
}

/// The coordinates `name` has in a zone table's text: lines of country
/// codes, ISO 6709 coordinates and the zone, tab-separated, `#` for
/// comments.
pub fn lookup(table: &str, name: &str) -> Option<Place> {
    table
        .lines()
        .filter(|l| !l.starts_with('#'))
        .find_map(|line| {
            let mut fields = line.split('\t');
            let _countries = fields.next()?;
            let coords = fields.next()?;
            (fields.next()? == name).then(|| parse_iso6709(coords))?
        })
}

/// `+5130-00007` or `+404251-0740023`: latitude ±DDMM[SS], then longitude
/// ±DDDMM[SS].
fn parse_iso6709(coords: &str) -> Option<Place> {
    let split = coords.get(1..)?.find(['+', '-'])? + 1;
    let (lat, lon) = coords.split_at(split);
    Some(Place {
        latitude: angle(lat, 2)?,
        longitude: angle(lon, 3)?,
    })
}

fn angle(s: &str, degree_digits: usize) -> Option<f64> {
    let (sign, digits) = match s.as_bytes().first()? {
        b'+' => (1.0, &s[1..]),
        b'-' => (-1.0, &s[1..]),
        _ => return None,
    };
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let part = |from: usize, len: usize| -> Option<f64> {
        digits
            .get(from..from + len)
            .and_then(|d| d.parse::<f64>().ok())
    };
    let degrees = part(0, degree_digits)?;
    let minutes = part(degree_digits, 2)?;
    let seconds = match digits.len() - degree_digits {
        2 => 0.0,
        4 => part(degree_digits + 2, 2)?,
        _ => return None,
    };
    Some(sign * (degrees + minutes / 60.0 + seconds / 3600.0))
}
