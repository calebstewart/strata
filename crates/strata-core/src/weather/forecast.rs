//! What is asked of Open-Meteo, what is kept of its answer (a [`Reading`]),
//! and the `weather` part made from a reading at a given time.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::Units;

const HOUR: i64 = 60 * 60 * 1000;
const DAY: i64 = 24 * HOUR;
/// How far ahead `rainFrom` looks, from the current hour.
pub const RAIN_AHEAD: i64 = 12 * HOUR;
/// An hour this likely to have precipitation, in percent, counts as rainy.
const RAIN_LIKELY: f64 = 50.0;
/// At most this many hours and days are kept from an answer.
const MAX_HOURS: usize = 72;
const MAX_DAYS: usize = 3;

/// Coordinates rounded to 0.1° (about 11 km), the only place a request
/// names. `None` for ones out of range or not numbers.
pub fn round(latitude: f64, longitude: f64) -> Option<(f64, f64)> {
    let r = |v: f64| {
        let v = (v * 10.0).round() / 10.0;
        // Never "-0.0" in an address.
        if v == 0.0 {
            0.0
        } else {
            v
        }
    };
    ((-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude))
        .then(|| (r(latitude), r(longitude)))
}

/// The request, whole: the rounded coordinates, the fields wanted, and the
/// unit for anything but °C. `timezone=auto` has Open-Meteo place the days
/// in the coordinates' own zone, so the system's is not sent.
pub fn url(place: (f64, f64), units: Units) -> String {
    let mut url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.1}&longitude={:.1}\
         &current=temperature_2m,weather_code,is_day\
         &hourly=temperature_2m,weather_code,precipitation_probability,is_day\
         &daily=temperature_2m_max,temperature_2m_min\
         &forecast_days=2&timezone=auto&timeformat=unixtime",
        place.0, place.1
    );
    if units == Units::Imperial {
        url.push_str("&temperature_unit=fahrenheit");
    }
    url
}

/// What is kept of one answer, also in the store. Times are unix
/// milliseconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    /// When it was fetched.
    pub at: i64,
    /// The rounded coordinates and units it was asked for: a reading for
    /// another place or unit is not shown.
    pub place: (f64, f64),
    pub units: String,
    /// The place's offset from UTC then, in seconds.
    pub offset: i32,
    pub now: Now,
    pub days: Vec<Day>,
    pub hours: Vec<Hour>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Now {
    pub temp: f64,
    pub code: u8,
    pub is_day: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Day {
    /// Its local midnight.
    pub start: i64,
    pub date: String,
    pub high: f64,
    pub low: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hour {
    /// When it starts.
    pub at: i64,
    pub temp: f64,
    pub code: u8,
    pub is_day: bool,
    pub rain: bool,
}

#[derive(Deserialize)]
struct Answer {
    utc_offset_seconds: i32,
    current: Current,
    hourly: Hourly,
    daily: Daily,
}

#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    weather_code: f64,
    is_day: f64,
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<i64>,
    temperature_2m: Vec<Option<f64>>,
    weather_code: Vec<Option<f64>>,
    precipitation_probability: Vec<Option<f64>>,
    is_day: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct Daily {
    time: Vec<i64>,
    temperature_2m_max: Vec<Option<f64>>,
    temperature_2m_min: Vec<Option<f64>>,
}

/// A WMO weather code, if it is one.
fn code(v: f64) -> Option<u8> {
    (v.is_finite() && (0.0..=99.0).contains(&v) && v.fract() == 0.0).then_some(v as u8)
}

/// A temperature, to a tenth of a degree.
fn temp(v: f64) -> Option<f64> {
    (v.is_finite() && v.abs() < 200.0).then(|| (v * 10.0).round() / 10.0)
}

/// Rain, snow, showers or a storm: drizzle (51 to 57) alone is not.
fn wet(code: u8) -> bool {
    matches!(code, 61..=67 | 71..=77 | 80..=86 | 95..=99)
}

fn date(start_ms: i64, offset: i32) -> Option<String> {
    jiff::Timestamp::from_millisecond(start_ms + i64::from(offset) * 1000)
        .ok()
        .map(|t| t.to_zoned(jiff::tz::TimeZone::UTC).date().to_string())
}

/// Reads Open-Meteo's answer (`timeformat=unixtime`). Hours or days with a
/// value missing are left out.
pub fn parse(text: &str, at: i64, place: (f64, f64), units: Units) -> Result<Reading, String> {
    let a: Answer =
        serde_json::from_str(text).map_err(|_| "Open-Meteo's answer is not a forecast")?;
    if a.utc_offset_seconds.abs() > 18 * 3600 {
        return Err("Open-Meteo's answer is not a forecast".into());
    }
    let now = Now {
        temp: temp(a.current.temperature_2m).ok_or("Open-Meteo's answer has no temperature")?,
        code: code(a.current.weather_code).ok_or("Open-Meteo's answer has no conditions")?,
        is_day: a.current.is_day != 0.0,
    };
    let h = &a.hourly;
    let hours = h
        .time
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let code = code(h.weather_code.get(i).copied().flatten()?)?;
            let likely = h
                .precipitation_probability
                .get(i)
                .copied()
                .flatten()
                .is_some_and(|p| p >= RAIN_LIKELY);
            Some(Hour {
                at: t.checked_mul(1000)?,
                temp: temp(h.temperature_2m.get(i).copied().flatten()?)?,
                code,
                is_day: h.is_day.get(i).copied().flatten().is_none_or(|d| d != 0.0),
                rain: likely || wet(code),
            })
        })
        .take(MAX_HOURS)
        .collect();
    let d = &a.daily;
    let days = d
        .time
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let start = t.checked_mul(1000)?;
            Some(Day {
                start,
                date: date(start, a.utc_offset_seconds)?,
                high: temp(d.temperature_2m_max.get(i).copied().flatten()?)?,
                low: temp(d.temperature_2m_min.get(i).copied().flatten()?)?,
            })
        })
        .take(MAX_DAYS)
        .collect();
    Ok(Reading {
        at,
        place,
        units: units.as_str().to_owned(),
        offset: a.utc_offset_seconds,
        now,
        days,
        hours,
    })
}

/// The `weather` part at `now` (ms), with a location set. `reading` is the
/// last good one for that place and unit, if any; `error` what went wrong
/// since it.
pub fn render(reading: Option<&Reading>, units: Units, error: Option<&str>, now: i64) -> Value {
    let Some(r) = reading else {
        return json!({
            "at": null,
            "units": units.as_str(),
            "offset": null,
            "now": null,
            "today": null,
            "rainFrom": null,
            "hours": [],
            "error": error,
        });
    };
    // From the hour now is in.
    let hours: Vec<&Hour> = r.hours.iter().filter(|h| h.at + HOUR > now).collect();
    let today = r.days.iter().enumerate().find(|(i, d)| {
        let end = r.days.get(i + 1).map_or(d.start + DAY, |n| n.start);
        d.start <= now && now < end
    });
    let rain_from = hours
        .iter()
        .take_while(|h| h.at < now + RAIN_AHEAD)
        .find(|h| h.rain)
        .map(|h| h.at);
    json!({
        "at": r.at,
        "units": r.units,
        "offset": r.offset,
        "now": {"temp": r.now.temp, "code": r.now.code, "isDay": r.now.is_day},
        "today": today.map(|(_, d)| json!({"date": d.date, "high": d.high, "low": d.low})),
        "rainFrom": rain_from,
        "hours": hours
            .iter()
            .map(|h| json!({"at": h.at, "temp": h.temp, "code": h.code, "isDay": h.is_day, "rain": h.rain}))
            .collect::<Vec<_>>(),
        "error": error,
    })
}
