//! The feeds' events on today and tomorrow: repeats expanded, times read
//! in their zones, and each occurrence placed on the local days it covers.

use std::collections::{HashMap, HashSet};

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Span, ToSpan};

use super::ics::MAX_LENGTH_DAYS;

use super::ics::{Event, Feed, When};
use super::repeat::{self, Rule};

/// How to find a time zone by its IANA name: the system's database, or a
/// fixed set in tests.
pub type Resolve<'a> = &'a dyn Fn(&str) -> Option<TimeZone>;

/// One occurrence on one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    pub location: Option<String>,
    pub meeting: Option<String>,
    pub url: Option<String>,
    pub description: Option<String>,
    pub all_day: bool,
    /// Milliseconds since the epoch; `None` for all-day events.
    pub start: Option<i64>,
    pub end: Option<i64>,
    /// It began on an earlier day.
    pub continues: bool,
    /// Which feed: an index into what [`days`] was given.
    pub feed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Day {
    pub date: Date,
    pub items: Vec<Item>,
}

/// What [`days`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agenda {
    pub days: Vec<Day>,
    /// Repeating events strata could not expand (shown on their first date
    /// at most).
    pub skipped: usize,
}

/// Exchange's Windows zone names that feeds carry most often.
const WINDOWS_ZONES: &[(&str, &str)] = &[
    ("UTC", "UTC"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Romance Standard Time", "Europe/Paris"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("FLE Standard Time", "Europe/Kyiv"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("India Standard Time", "Asia/Kolkata"),
    ("China Standard Time", "Asia/Shanghai"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("Korea Standard Time", "Asia/Seoul"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
    ("Hawaiian Standard Time", "Pacific/Honolulu"),
    ("Alaskan Standard Time", "America/Anchorage"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Mountain Standard Time", "America/Denver"),
    ("Central Standard Time", "America/Chicago"),
    ("Eastern Standard Time", "America/New_York"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
];

/// The zone a TZID names: an IANA name, a Windows one, a path ending in
/// an IANA name (`/mozilla.org/.../Europe/London`), the feed's VTIMEZONE,
/// or else the viewer's own.
fn zone_of(tzid: &str, feed: &Feed, local: &TimeZone, resolve: Resolve<'_>) -> TimeZone {
    if let Some(tz) = resolve(tzid) {
        return tz;
    }
    if let Some((_, iana)) = WINDOWS_ZONES.iter().find(|(w, _)| *w == tzid) {
        if let Some(tz) = resolve(iana) {
            return tz;
        }
    }
    let parts: Vec<&str> = tzid.split('/').filter(|p| !p.is_empty()).collect();
    for n in [3, 2] {
        if parts.len() > n {
            if let Some(tz) = resolve(&parts[parts.len() - n..].join("/")) {
                return tz;
            }
        }
    }
    if let Some(offset) = feed.zones.get(tzid) {
        return TimeZone::fixed(*offset);
    }
    local.clone()
}

/// Where an occurrence is, for matching EXDATEs and overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Day(Date),
    Instant(i64),
}

fn instant(dt: DateTime, tz: &TimeZone) -> i64 {
    dt.to_zoned(tz.clone())
        .map(|z| z.timestamp().as_millisecond())
        .unwrap_or(0)
}

/// A time as a wall clock in its zone, and that zone.
fn wall(when: &When, feed: &Feed, local: &TimeZone, resolve: Resolve<'_>) -> (DateTime, TimeZone) {
    match when {
        When::Date(d) => (d.to_datetime(jiff::civil::Time::midnight()), local.clone()),
        When::Floating(dt) => (*dt, local.clone()),
        When::Utc(ts) => (ts.to_zoned(TimeZone::UTC).datetime(), TimeZone::UTC),
        When::Zoned(dt, id) => (*dt, zone_of(id, feed, local, resolve)),
    }
}

fn key(when: &When, feed: &Feed, local: &TimeZone, resolve: Resolve<'_>) -> Key {
    match when {
        When::Date(d) => Key::Day(*d),
        other => {
            let (dt, tz) = wall(other, feed, local, resolve);
            Key::Instant(instant(dt, &tz))
        }
    }
}

/// An event's length: whole days for an all-day one (at least one),
/// milliseconds otherwise.
fn length(event: &Event, feed: &Feed, local: &TimeZone, resolve: Resolve<'_>) -> i64 {
    if let When::Date(start) = event.start {
        let days = match (&event.end, event.length) {
            (Some(When::Date(end)), _) => (*end - start).get_days() as i64,
            (_, Some(l)) => l.days + l.seconds / 86_400,
            _ => 1,
        };
        return days.clamp(1, MAX_LENGTH_DAYS);
    }
    let (sdt, stz) = wall(&event.start, feed, local, resolve);
    let start = instant(sdt, &stz);
    let ms = match (&event.end, event.length) {
        (Some(end), _) => {
            let (edt, etz) = wall(end, feed, local, resolve);
            instant(edt, &etz) - start
        }
        (None, Some(l)) => (l.days * 86_400 + l.seconds) * 1000,
        (None, None) => 0,
    };
    ms.clamp(0, MAX_LENGTH_DAYS * 86_400_000)
}

/// Today's and tomorrow's events in `feeds`, each day sorted: all-day
/// events first, then by start.
pub fn days(feeds: &[&Feed], today: Date, local: &TimeZone, resolve: Resolve<'_>) -> Agenda {
    let dates = [today, today.tomorrow().unwrap_or(today)];
    let bounds: Vec<(i64, i64)> = dates
        .iter()
        .map(|d| {
            let start = d.to_datetime(jiff::civil::Time::midnight());
            let next = d
                .tomorrow()
                .unwrap_or(*d)
                .to_datetime(jiff::civil::Time::midnight());
            (instant(start, local), instant(next, local))
        })
        .collect();
    let mut days: Vec<Day> = dates
        .iter()
        .map(|d| Day {
            date: *d,
            items: Vec::new(),
        })
        .collect();
    let mut skipped = 0;
    for (index, feed) in feeds.iter().enumerate() {
        // The occurrences overrides replace (or cancel), by UID.
        let mut overridden: HashMap<&str, HashSet<Key>> = HashMap::new();
        for e in &feed.events {
            if let Some(rid) = &e.recurrence_id {
                overridden
                    .entry(e.uid.as_str())
                    .or_default()
                    .insert(key(rid, feed, local, resolve));
            }
        }
        for event in &feed.events {
            if event.cancelled {
                continue;
            }
            let all_day = event.start.is_date();
            let len = length(event, feed, local, resolve);
            let (start, tz) = wall(&event.start, feed, local, resolve);
            let mut starts = vec![start];
            if let (Some(text), None) = (&event.rule, &event.recurrence_id) {
                match Rule::parse(text) {
                    Ok(rule) => {
                        // Back far enough to catch one that began earlier
                        // and still runs, with a day's slack for zones.
                        let back = if all_day { len } else { len / 86_400_000 } + 2;
                        let from = Span::new()
                            .try_days(back)
                            .ok()
                            .and_then(|s| today.checked_sub(s).ok())
                            .unwrap_or(today);
                        let to = dates[1].checked_add(2.days()).unwrap_or(dates[1]);
                        let until =
                            |at: DateTime| repeat::within(&rule.until, at, &|dt| instant(dt, &tz));
                        starts = repeat::expand(&rule, start, from, to, &until);
                        let skip: HashSet<Key> = event
                            .exdates
                            .iter()
                            .map(|w| key(w, feed, local, resolve))
                            .chain(
                                overridden
                                    .get(event.uid.as_str())
                                    .into_iter()
                                    .flatten()
                                    .copied(),
                            )
                            .collect();
                        starts.retain(|at| {
                            let k = if all_day {
                                Key::Day(at.date())
                            } else {
                                Key::Instant(instant(*at, &tz))
                            };
                            // An EXDATE written as a date drops that day.
                            !skip.contains(&k) && !skip.contains(&Key::Day(at.date()))
                        });
                        if event.has_rdate {
                            skipped += 1;
                        }
                    }
                    Err(repeat::Unsupported) => skipped += 1,
                }
            }
            for at in starts {
                for (i, day) in days.iter_mut().enumerate() {
                    let item = if all_day {
                        let first = at.date();
                        let last = Span::new()
                            .try_days(len - 1)
                            .ok()
                            .and_then(|s| first.checked_add(s).ok())
                            .unwrap_or(first);
                        (first <= day.date && day.date <= last).then(|| Item {
                            title: event.title.clone(),
                            location: event.location.clone(),
                            meeting: event.meeting.clone(),
                            url: event.url.clone(),
                            description: event.description.clone(),
                            all_day: true,
                            start: None,
                            end: None,
                            continues: first < day.date,
                            feed: index,
                        })
                    } else {
                        let s = instant(at, &tz);
                        let e = s + len;
                        let (lo, hi) = bounds[i];
                        let overlaps = if e > s {
                            s < hi && e > lo
                        } else {
                            lo <= s && s < hi
                        };
                        overlaps.then(|| Item {
                            title: event.title.clone(),
                            location: event.location.clone(),
                            meeting: event.meeting.clone(),
                            url: event.url.clone(),
                            description: event.description.clone(),
                            all_day: false,
                            start: Some(s),
                            end: Some(e),
                            continues: s < lo,
                            feed: index,
                        })
                    };
                    day.items.extend(item);
                }
            }
        }
    }
    for day in &mut days {
        day.items.sort_by(|a, b| {
            b.all_day
                .cmp(&a.all_day)
                .then(a.start.cmp(&b.start))
                .then_with(|| a.title.cmp(&b.title))
        });
        day.items.dedup();
    }
    Agenda { days, skipped }
}

/// Drops what can never reach today again: one-off events that ended
/// before `today` (with two days' slack for zones). Repeating events and
/// overrides stay.
pub fn prune(feed: &mut Feed, today: Date) {
    let cut = today.checked_sub(2.days()).unwrap_or(today);
    feed.events.retain(|e| {
        e.rule.is_some()
            || e.recurrence_id.is_some()
            || e.end.as_ref().unwrap_or(&e.start).rough_date() >= cut
            || e.length.is_some_and(|l| {
                let days = l.days + l.seconds / 86_400 + 1;
                Span::new()
                    .try_days(days)
                    .ok()
                    .and_then(|s| e.start.rough_date().checked_add(s).ok())
                    .is_some_and(|end| end >= cut)
            })
    });
}
