//! Repeating events: an RRULE expanded into the dates it falls on.
//!
//! What calendar apps write in practice is covered: FREQ DAILY, WEEKLY,
//! MONTHLY or YEARLY, with INTERVAL, COUNT, UNTIL, WKST, BYDAY (with an
//! ordinal, `2MO` or `-1FR`, in a month), BYMONTHDAY, BYMONTH and
//! BYSETPOS. Anything else (BYWEEKNO, BYYEARDAY, BYHOUR..., HOURLY and
//! finer) is [`Unsupported`]: the event is then shown on its first date
//! only, and the agenda counts it as skipped.
//!
//! Expansion works on wall-clock times in the event's own zone, so a
//! 09:00 meeting stays at 09:00 across a DST change, as RFC 5545 wants.

use jiff::civil::{Date, DateTime, Weekday};
use jiff::Span;

/// `n` days or months as a span, or `None` past what a span holds (a
/// huge INTERVAL from a feed must not panic).
fn days(n: i64) -> Option<Span> {
    Span::new().try_days(n).ok()
}

fn months(n: i64) -> Option<Span> {
    Span::new().try_months(n).ok()
}

/// A rule strata does not expand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// Where a rule ends, as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Until {
    Date(Date),
    /// A wall-clock time, in the event's zone.
    Local(DateTime),
    /// An instant (`...Z`), as milliseconds since the epoch.
    Utc(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub freq: Freq,
    pub interval: i64,
    pub count: Option<u32>,
    pub until: Option<Until>,
    /// (ordinal, weekday); 0 for every such weekday.
    pub by_day: Vec<(i8, Weekday)>,
    pub by_month_day: Vec<i8>,
    pub by_month: Vec<i8>,
    pub by_set_pos: Vec<i32>,
    pub week_start: Weekday,
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "MO" => Weekday::Monday,
        "TU" => Weekday::Tuesday,
        "WE" => Weekday::Wednesday,
        "TH" => Weekday::Thursday,
        "FR" => Weekday::Friday,
        "SA" => Weekday::Saturday,
        "SU" => Weekday::Sunday,
        _ => return None,
    })
}

fn list<T: std::str::FromStr>(v: &str) -> Result<Vec<T>, Unsupported> {
    v.split(',')
        .map(|n| n.trim().parse().map_err(|_| Unsupported))
        .collect()
}

impl Rule {
    pub fn parse(text: &str) -> Result<Rule, Unsupported> {
        let mut freq = None;
        let mut rule = Rule {
            freq: Freq::Daily,
            interval: 1,
            count: None,
            until: None,
            by_day: Vec::new(),
            by_month_day: Vec::new(),
            by_month: Vec::new(),
            by_set_pos: Vec::new(),
            week_start: Weekday::Monday,
        };
        for part in text.trim().split(';').filter(|p| !p.is_empty()) {
            let (key, value) = part.split_once('=').ok_or(Unsupported)?;
            let value = value.trim().to_ascii_uppercase();
            match key.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = Some(match value.as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return Err(Unsupported),
                    })
                }
                "INTERVAL" => {
                    rule.interval = value.parse().map_err(|_| Unsupported)?;
                    if !(1..=10_000).contains(&rule.interval) {
                        return Err(Unsupported);
                    }
                }
                "COUNT" => rule.count = Some(value.parse().map_err(|_| Unsupported)?),
                "UNTIL" => {
                    rule.until = Some(match super::ics::parse_when(&value, None) {
                        Some(super::ics::When::Date(d)) => Until::Date(d),
                        Some(super::ics::When::Floating(dt)) => Until::Local(dt),
                        Some(super::ics::When::Utc(ts)) => Until::Utc(ts.as_millisecond()),
                        _ => return Err(Unsupported),
                    })
                }
                "WKST" => rule.week_start = weekday(&value).ok_or(Unsupported)?,
                "BYDAY" => {
                    for d in value.split(',') {
                        let d = d.trim();
                        // Sliced by bytes below, so ASCII only.
                        if d.len() < 2 || !d.is_ascii() {
                            return Err(Unsupported);
                        }
                        let (ord, day) = d.split_at(d.len() - 2);
                        let ord: i8 = if ord.is_empty() || ord == "+" {
                            0
                        } else {
                            ord.trim_start_matches('+')
                                .parse()
                                .map_err(|_| Unsupported)?
                        };
                        if !(-5..=5).contains(&ord) {
                            return Err(Unsupported);
                        }
                        rule.by_day.push((ord, weekday(day).ok_or(Unsupported)?));
                    }
                }
                "BYMONTHDAY" => rule.by_month_day = list(&value)?,
                "BYMONTH" => rule.by_month = list(&value)?,
                "BYSETPOS" => rule.by_set_pos = list(&value)?,
                _ => return Err(Unsupported),
            }
        }
        rule.freq = freq.ok_or(Unsupported)?;
        if rule
            .by_month_day
            .iter()
            .any(|d| *d == 0 || !(-31..=31).contains(d))
            || rule.by_month.iter().any(|m| !(1..=12).contains(m))
            || rule
                .by_set_pos
                .iter()
                .any(|p| *p == 0 || !(-366..=366).contains(p))
        {
            return Err(Unsupported);
        }
        // An ordinal BYDAY only means something within a month here.
        let ordinal = rule.by_day.iter().any(|(o, _)| *o != 0);
        match rule.freq {
            Freq::Daily | Freq::Weekly if ordinal => return Err(Unsupported),
            Freq::Yearly if ordinal && rule.by_month.is_empty() => return Err(Unsupported),
            Freq::Yearly if !rule.by_day.is_empty() && rule.by_month.is_empty() => {
                return Err(Unsupported)
            }
            _ => {}
        }
        Ok(rule)
    }
}

/// The days of `year`-`month` a BYDAY or BYMONTHDAY picks, in order.
fn month_days(rule: &Rule, year: i16, month: i8, start: Date) -> Vec<Date> {
    let Ok(first) = Date::new(year, month, 1) else {
        return Vec::new();
    };
    let len = first.days_in_month();
    let by_md: Vec<i8> = rule
        .by_month_day
        .iter()
        .filter_map(|&d| {
            let d = if d < 0 { len + 1 + d } else { d };
            (1..=len).contains(&d).then_some(d)
        })
        .collect();
    let by_d: Vec<i8> = rule
        .by_day
        .iter()
        .flat_map(|&(ord, wd)| {
            let all: Vec<i8> = (1..=len)
                .filter(|&d| Date::new(year, month, d).is_ok_and(|x| x.weekday() == wd))
                .collect();
            match ord {
                0 => all,
                o if o > 0 => all.get(o as usize - 1).copied().into_iter().collect(),
                o => all
                    .len()
                    .checked_sub((-o) as usize)
                    .and_then(|i| all.get(i).copied())
                    .into_iter()
                    .collect(),
            }
        })
        .collect();
    let mut days: Vec<i8> = match (rule.by_month_day.is_empty(), rule.by_day.is_empty()) {
        (true, true) => vec![start.day()]
            .into_iter()
            .filter(|d| *d <= len)
            .collect(),
        (false, true) => by_md,
        (true, false) => by_d,
        (false, false) => by_md.into_iter().filter(|d| by_d.contains(d)).collect(),
    };
    days.sort_unstable();
    days.dedup();
    days.into_iter()
        .filter_map(|d| Date::new(year, month, d).ok())
        .collect()
}

fn set_pos(rule: &Rule, dates: Vec<Date>) -> Vec<Date> {
    if rule.by_set_pos.is_empty() {
        return dates;
    }
    let n = dates.len() as i32;
    let mut picked: Vec<Date> = rule
        .by_set_pos
        .iter()
        .filter_map(|&p| {
            let i = if p > 0 { p - 1 } else { n + p };
            (0..n).contains(&i).then(|| dates[i as usize])
        })
        .collect();
    picked.sort_unstable();
    picked.dedup();
    picked
}

/// The dates in period `p` (the `p`-th step of the rule from `start`).
fn period(rule: &Rule, start: Date, p: i64) -> Option<(Date, Vec<Date>)> {
    let step = p.checked_mul(rule.interval)?;
    let in_months = |d: &Date| rule.by_month.is_empty() || rule.by_month.contains(&d.month());
    Some(match rule.freq {
        Freq::Daily => {
            let day = start.checked_add(days(step)?).ok()?;
            let ok = in_months(&day)
                && (rule.by_day.is_empty() || rule.by_day.iter().any(|(_, w)| *w == day.weekday()))
                && (rule.by_month_day.is_empty()
                    || rule.by_month_day.iter().any(|&d| {
                        let len = day.days_in_month();
                        (if d < 0 { len + 1 + d } else { d }) == day.day()
                    }));
            (day, if ok { vec![day] } else { Vec::new() })
        }
        Freq::Weekly => {
            let back = (7 + start.weekday().to_monday_zero_offset()
                - rule.week_start.to_monday_zero_offset())
                % 7;
            let week = start
                .checked_sub(days(back as i64)?)
                .ok()?
                .checked_add(days(step.checked_mul(7)?)?)
                .ok()?;
            let days: Vec<Date> = (0..7)
                .filter_map(|i| days(i as i64).and_then(|s| week.checked_add(s).ok()))
                .filter(|d| {
                    if rule.by_day.is_empty() {
                        d.weekday() == start.weekday()
                    } else {
                        rule.by_day.iter().any(|(_, w)| *w == d.weekday())
                    }
                })
                .filter(in_months)
                .collect();
            (week, set_pos(rule, days))
        }
        Freq::Monthly => {
            let first = start.first_of_month().checked_add(months(step)?).ok()?;
            let days = if in_months(&first) {
                month_days(rule, first.year(), first.month(), start)
            } else {
                Vec::new()
            };
            (first, set_pos(rule, days))
        }
        Freq::Yearly => {
            let year = start.year() as i64 + step;
            let year: i16 = year.try_into().ok()?;
            // BYMONTHDAY alone falls in every month (RFC 5545); with
            // neither, only DTSTART's month.
            let in_year: Vec<i8> = if !rule.by_month.is_empty() {
                rule.by_month.clone()
            } else if !rule.by_month_day.is_empty() {
                (1..=12).collect()
            } else {
                vec![start.month()]
            };
            let mut found: Vec<Date> = in_year
                .iter()
                .flat_map(|&m| month_days(rule, year, m, start))
                .collect();
            found.sort_unstable();
            (Date::new(year, 1, 1).ok()?, set_pos(rule, found))
        }
    })
}

/// The most periods looked at for one event, so a daily event from decades
/// ago or a hostile feed cannot stall the daemon.
const MAX_PERIODS: i64 = 50_000;

/// The starts of `rule`'s occurrences from `start` (the DTSTART, as a wall
/// clock in the event's zone) that fall on `from` .. `to` (inclusive
/// dates). `is_before_until` says whether a start is within UNTIL, which
/// needs the event's zone for an instant.
pub fn expand(
    rule: &Rule,
    start: DateTime,
    from: Date,
    to: Date,
    is_before_until: &dyn Fn(DateTime) -> bool,
) -> Vec<DateTime> {
    let mut out = Vec::new();
    let mut count = 0u32;
    for p in 0..MAX_PERIODS {
        let Some((anchor, days)) = period(rule, start.date(), p) else {
            break;
        };
        // A period starting after the window has nothing in it (a weekly
        // period starts on its week's first day, at most 6 days early).
        if anchor > to {
            break;
        }
        for day in days {
            let at = day.to_datetime(start.time());
            if at < start {
                continue;
            }
            count += 1;
            if rule.count.is_some_and(|c| count > c) || !is_before_until(at) {
                return out;
            }
            if day > to {
                return out;
            }
            if day >= from {
                out.push(at);
            }
        }
    }
    out
}

/// Whether `at` is within `until`, given how to read a wall-clock time in
/// the event's zone as an instant.
pub fn within(until: &Option<Until>, at: DateTime, instant: &dyn Fn(DateTime) -> i64) -> bool {
    match until {
        None => true,
        Some(Until::Date(d)) => at.date() <= *d,
        Some(Until::Local(dt)) => at <= *dt,
        Some(Until::Utc(ms)) => instant(at) <= *ms,
    }
}
