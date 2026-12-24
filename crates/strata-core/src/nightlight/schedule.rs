//! When night light is on: the schedule's windows, worked out day by day in
//! the local time zone, and the switch on top of them.
//!
//! A window runs from `from` to `to` on each local day, past midnight when
//! `to` comes first ("21:00" to "07:00"). A sun end on a polar day makes
//! the whole day tinted (the sun never rises) or none of it (never sets).
//! Windows that touch or overlap are one.
//!
//! The switch: with no schedule it is a plain on or off. With one, turning
//! it against the schedule holds that until the schedule's next change, and
//! then the schedule takes over again; turning it back to what the schedule
//! says ends the hold at once.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;

use super::sun::{self, Day, Place};

/// One end of the schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// A local time.
    At {
        hour: i8,
        minute: i8,
    },
    Sunset,
    Sunrise,
}

impl End {
    /// "HH:MM" (or "H:MM"), "sunset" or "sunrise".
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "sunset" => return Ok(Self::Sunset),
            "sunrise" => return Ok(Self::Sunrise),
            _ => {}
        }
        let bad = || format!("`{s}` is not HH:MM, \"sunset\" or \"sunrise\"");
        let (h, m) = s.split_once(':').ok_or_else(bad)?;
        let digits =
            |x: &str| !x.is_empty() && x.len() <= 2 && x.bytes().all(|b| b.is_ascii_digit());
        if !digits(h) || m.len() != 2 || !digits(m) {
            return Err(bad());
        }
        let hour: i8 = h.parse().map_err(|_| bad())?;
        let minute: i8 = m.parse().map_err(|_| bad())?;
        if hour > 23 || minute > 59 {
            return Err(bad());
        }
        Ok(Self::At { hour, minute })
    }

    fn is_sun(self) -> bool {
        !matches!(self, Self::At { .. })
    }
}

/// Where one end falls on a day.
enum Point {
    At(i64),
    /// The sun never rises that day.
    Dark,
    /// It never sets.
    Light,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    from: End,
    to: End,
    /// Only needed with a sun end.
    place: Option<Place>,
}

/// How long a hold lasts when the schedule has no change in sight: a day.
const HOLD_FALLBACK_MS: i64 = 24 * 60 * 60 * 1000;

/// Days either side of today that windows are worked out for.
const BEFORE: i64 = 2;
const AFTER: i64 = 3;

fn ms(ts: Timestamp) -> i64 {
    ts.as_millisecond()
}

fn local_date(at: i64, tz: &TimeZone) -> Option<Date> {
    Some(
        Timestamp::from_millisecond(at)
            .ok()?
            .to_zoned(tz.clone())
            .date(),
    )
}

fn midnight(date: Date, tz: &TimeZone) -> Option<i64> {
    date.to_zoned(tz.clone()).ok().map(|z| ms(z.timestamp()))
}

impl Schedule {
    /// A schedule; one with a sun end needs `place`.
    pub fn new(from: End, to: End, place: Option<Place>) -> Result<Self, String> {
        if (from.is_sun() || to.is_sun()) && place.is_none() {
            return Err("sunset and sunrise need a location: set nightLight.location".into());
        }
        if from == to {
            return Err("the schedule starts and ends at the same time".into());
        }
        Ok(Self { from, to, place })
    }

    fn point(&self, end: End, date: Date, tz: &TimeZone) -> Option<Point> {
        match end {
            End::At { hour, minute } => {
                let z = date.at(hour, minute, 0, 0).to_zoned(tz.clone()).ok()?;
                Some(Point::At(ms(z.timestamp())))
            }
            End::Sunset | End::Sunrise => {
                let place = self.place?;
                // The sun's day is reckoned from the place's longitude, which
                // can be a day off the local date where the zone runs far
                // ahead of or behind it (Kiritimati, UTC+14 at 157°W): take
                // the event that falls on `date` locally.
                let pick = |day: Date| match sun::day(day, place) {
                    Day::Normal { rise, set } => {
                        Some(Point::At(if end == End::Sunset { set } else { rise }))
                    }
                    Day::Dark => Some(Point::Dark),
                    Day::Light => Some(Point::Light),
                };
                let on_date = |p: &Point| match p {
                    Point::At(t) => local_date(*t, tz) == Some(date),
                    _ => true,
                };
                let here = pick(date)?;
                if on_date(&here) {
                    return Some(here);
                }
                [date.yesterday().ok(), date.tomorrow().ok()]
                    .into_iter()
                    .flatten()
                    .filter_map(pick)
                    .find(on_date)
                    .or(Some(here))
            }
        }
    }

    /// The window starting on `date`, if any.
    fn window(&self, date: Date, tz: &TimeZone) -> Option<(i64, i64)> {
        let start = match self.point(self.from, date, tz)? {
            Point::At(t) => t,
            // The sun never rises: the whole day.
            Point::Dark => {
                return Some((midnight(date, tz)?, midnight(date.tomorrow().ok()?, tz)?));
            }
            // It never sets: no evening to start from.
            Point::Light => return None,
        };
        // The first `to` after the start, on this day or a later one. A day
        // with no sunrise (polar night) carries the tint on through it; a day
        // with no sunset or sunrise to wait for (the sun is up all day) ends
        // it at that day's start.
        let mut day = date;
        for _ in 0..=AFTER + 1 {
            match self.point(self.to, day, tz)? {
                Point::At(t) if t > start => return Some((start, t)),
                Point::At(_) => {}
                Point::Dark => {}
                Point::Light => {
                    let end = midnight(day, tz)?;
                    return (end > start).then_some((start, end));
                }
            }
            day = day.tomorrow().ok()?;
        }
        // Still dark: as far as is worked out.
        Some((start, midnight(day, tz)?))
    }

    /// The windows around `now`, merged, and the time past which they are
    /// not known (the last day worked out).
    fn windows(&self, now: i64, tz: &TimeZone) -> (Vec<(i64, i64)>, i64) {
        let Some(today) = local_date(now, tz) else {
            return (Vec::new(), now);
        };
        let mut all = Vec::new();
        let mut horizon = now;
        for offset in -BEFORE..=AFTER {
            let Ok(date) = today.checked_add(jiff::Span::new().days(offset)) else {
                continue;
            };
            if offset == AFTER {
                horizon = midnight(date, tz).unwrap_or(now);
            }
            if let Some(w) = self.window(date, tz) {
                all.push(w);
            }
        }
        all.sort();
        let mut merged: Vec<(i64, i64)> = Vec::new();
        for (start, end) in all {
            match merged.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        (merged, horizon)
    }

    /// Whether the schedule has night light on at `now`.
    pub fn tinted(&self, now: i64, tz: &TimeZone) -> bool {
        let (windows, _) = self.windows(now, tz);
        windows.iter().any(|&(s, e)| s <= now && now < e)
    }

    /// When the schedule next turns it on or off after `now`; none when
    /// that is beyond the days worked out (a polar night or day).
    pub fn next_change(&self, now: i64, tz: &TimeZone) -> Option<i64> {
        let (windows, horizon) = self.windows(now, tz);
        let next = windows.iter().find_map(|&(s, e)| {
            if s <= now && now < e {
                Some(e)
            } else if s > now {
                Some(s)
            } else {
                None
            }
        })?;
        (next < horizon).then_some(next)
    }
}

/// Turned against the schedule: `on` until `until` (the schedule's next
/// change at the time), or for good when that was not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub on: bool,
    pub until: Option<i64>,
}

/// The user's side: a plain switch without a schedule, a hold with one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Switch {
    /// The plain switch, with no schedule.
    pub manual: bool,
    pub held: Option<Held>,
}

impl Switch {
    /// Ends a hold whose time has come.
    pub fn expire(&mut self, now: i64) {
        if self.held.is_some_and(|h| h.until.is_some_and(|u| now >= u)) {
            self.held = None;
        }
    }

    /// Whether night light is on at `now` (after `expire`).
    pub fn on(&self, schedule: Option<&Schedule>, now: i64, tz: &TimeZone) -> bool {
        match (schedule, self.held) {
            (None, _) => self.manual,
            (Some(_), Some(h)) => h.on,
            (Some(s), None) => s.tinted(now, tz),
        }
    }

    /// When it next turns on or off by itself; none without a schedule.
    pub fn next(&self, schedule: Option<&Schedule>, now: i64, tz: &TimeZone) -> Option<i64> {
        let s = schedule?;
        match self.held {
            None => s.next_change(now, tz),
            Some(Held { until: None, .. }) => None,
            // At the hold's end the schedule says what the hold did (it
            // was the schedule's next change), so the state changes at the
            // schedule's change after that.
            Some(Held { on, until: Some(u) }) => {
                if s.tinted(u, tz) == on {
                    s.next_change(u, tz)
                } else {
                    Some(u)
                }
            }
        }
    }

    /// The switch after turning night light `on` at `now`.
    pub fn set(&self, on: bool, schedule: Option<&Schedule>, now: i64, tz: &TimeZone) -> Self {
        match schedule {
            None => Self {
                manual: on,
                held: None,
            },
            Some(s) if s.tinted(now, tz) == on => Self {
                held: None,
                ..*self
            },
            // Until the schedule's next change; where none is in sight (a
            // polar night or day), a day, so a hold never outlives the
            // season.
            Some(s) => Self {
                held: Some(Held {
                    on,
                    until: Some(s.next_change(now, tz).unwrap_or(now + HOLD_FALLBACK_MS)),
                }),
                ..*self
            },
        }
    }
}
