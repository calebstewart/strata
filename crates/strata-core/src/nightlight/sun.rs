//! Sunrise and sunset for a day and a place, by the sunrise equation (the
//! NOAA approximation: within a minute or two away from the poles, which is
//! as good as a schedule needs).

use jiff::civil::Date;

/// A place, in degrees: north and east positive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
}

/// The sun on one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Day {
    /// It rises and sets (unix ms).
    Normal { rise: i64, set: i64 },
    /// It never rises (polar winter).
    Dark,
    /// It never sets (polar summer).
    Light,
}

/// Julian day 2451545.0 is 2000-01-01 12:00 UTC.
const J2000: f64 = 2_451_545.0;
/// The Julian day of the unix epoch.
const JULIAN_UNIX_EPOCH: f64 = 2_440_587.5;

fn julian_to_unix_ms(j: f64) -> i64 {
    ((j - JULIAN_UNIX_EPOCH) * 86_400_000.0).round() as i64
}

/// The sun on the civil day `date` at `place`: the day whose solar noon
/// falls nearest the place's own noon that day.
pub fn day(date: Date, place: Place) -> Day {
    let epoch = Date::constant(2000, 1, 1);
    let n = (date - epoch).get_days() as f64;
    // Mean solar noon at the place (east longitude comes earlier in UTC).
    let j_star = n + 0.0009 - place.longitude / 360.0;
    let m = (357.5291 + 0.985_600_28 * j_star).rem_euclid(360.0);
    let m_rad = m.to_radians();
    let c = 1.9148 * m_rad.sin() + 0.02 * (2.0 * m_rad).sin() + 0.0003 * (3.0 * m_rad).sin();
    let lambda = (m + c + 180.0 + 102.9372).rem_euclid(360.0).to_radians();
    let transit = J2000 + j_star + 0.0053 * m_rad.sin() - 0.0069 * (2.0 * lambda).sin();
    let sin_d = lambda.sin() * 23.4397_f64.to_radians().sin();
    let cos_d = sin_d.asin().cos();
    let phi = place.latitude.to_radians();
    // -0.833°: refraction and the sun's radius, so "risen" is its top edge.
    let cos_w = ((-0.833_f64).to_radians().sin() - phi.sin() * sin_d) / (phi.cos() * cos_d);
    if cos_w > 1.0 {
        return Day::Dark;
    }
    if cos_w < -1.0 {
        return Day::Light;
    }
    let half = cos_w.acos().to_degrees() / 360.0;
    Day::Normal {
        rise: julian_to_unix_ms(transit - half),
        set: julian_to_unix_ms(transit + half),
    }
}
