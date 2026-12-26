//! Reading an iCalendar feed (RFC 5545): the calendar's name and its
//! events, as written. Nothing is resolved here: times keep their time
//! zone's name, and repeats stay rules ([`super::repeat`] expands them).
//!
//! Only what the agenda shows is kept: VEVENTs (not to-dos or journals),
//! their title, location, start, end, repeats and overrides, and what a
//! row opens (#376): a meeting link, the event's page and a cut-down
//! description ([`super::links`] checks and cleans them). VTIMEZONEs
//! give a fixed offset for a zone the system database does not know, from
//! their STANDARD part, which is right half the year at worst.

use std::collections::HashMap;

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::Offset;
use jiff::Timestamp;

use super::links;

/// The longest title or location kept, in characters.
const MAX_TEXT_CHARS: usize = 200;
/// The longest event taken, in days (ten years): a longer DURATION is
/// ignored, so a hostile feed cannot overflow the date arithmetic.
pub const MAX_LENGTH_DAYS: i64 = 3660;
/// The longest calendar name kept, in characters.
const MAX_NAME_CHARS: usize = 80;

/// A time as the feed wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum When {
    /// A whole day (`VALUE=DATE`): all-day events.
    Date(Date),
    /// A wall-clock time in no zone: the viewer's own.
    Floating(DateTime),
    /// An instant (`...Z`).
    Utc(Timestamp),
    /// A wall-clock time in the named zone (`TZID=`).
    Zoned(DateTime, String),
}

impl When {
    pub fn is_date(&self) -> bool {
        matches!(self, When::Date(_))
    }

    /// The date as written, ignoring zones: for rough pruning only.
    pub fn rough_date(&self) -> Date {
        match self {
            When::Date(d) => *d,
            When::Floating(dt) | When::Zoned(dt, _) => dt.date(),
            When::Utc(ts) => ts.to_zoned(jiff::tz::TimeZone::UTC).date(),
        }
    }
}

/// How long an event lasts, from DURATION.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Length {
    pub days: i64,
    pub seconds: i64,
}

/// One VEVENT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub uid: String,
    pub title: String,
    pub location: Option<String>,
    /// A Meet, Zoom or Teams link ([`links::is_meeting`]).
    pub meeting: Option<String>,
    /// The event's own page: its https URL, or Google's event link.
    pub url: Option<String>,
    /// Plain text, at most [`links::MAX_DESCRIPTION_CHARS`].
    pub description: Option<String>,
    pub start: When,
    pub end: Option<When>,
    pub length: Option<Length>,
    /// The RRULE's value, parsed by [`super::repeat::Rule::parse`].
    pub rule: Option<String>,
    pub exdates: Vec<When>,
    /// Set on an override of one occurrence of a repeating event.
    pub recurrence_id: Option<When>,
    pub cancelled: bool,
    /// It has RDATEs, which strata does not add.
    pub has_rdate: bool,
}

/// A whole feed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feed {
    /// X-WR-CALNAME, the name Google and others give the calendar.
    pub name: Option<String>,
    pub events: Vec<Event>,
    /// Each VTIMEZONE's standard offset, by TZID.
    pub zones: HashMap<String, Offset>,
}

/// Why a feed could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotACalendar;

impl std::fmt::Display for NotACalendar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not an iCalendar feed")
    }
}

/// One content line: `NAME;PARAM=VALUE:value`.
struct Line<'a> {
    name: String,
    params: Vec<(String, String)>,
    value: &'a str,
}

impl Line<'_> {
    fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Joins folded lines (a line break followed by a space or tab).
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        match raw.as_bytes().first() {
            Some(b' ' | b'\t') if !lines.is_empty() => {
                lines.last_mut().unwrap().push_str(&raw[1..]);
            }
            _ if raw.is_empty() => {}
            _ => lines.push(raw.to_owned()),
        }
    }
    lines
}

fn parse_line(line: &str) -> Option<Line<'_>> {
    // The value starts at the first colon outside quotes.
    let mut quoted = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = split_unquoted(head, ';').into_iter();
    let name = parts.next()?.to_ascii_uppercase();
    let params = parts
        .filter_map(|p| {
            let (n, v) = p.split_once('=')?;
            Some((n.to_ascii_uppercase(), v.trim_matches('"').to_owned()))
        })
        .collect();
    Some(Line {
        name,
        params,
        value,
    })
}

fn split_unquoted(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut quoted = false;
    let mut from = 0;
    for (i, c) in s.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c == sep && !quoted {
            out.push(&s[from..i]);
            from = i + c.len_utf8();
        }
    }
    out.push(&s[from..]);
    out
}

/// TEXT values: `\n`, `\,`, `\;` and `\\` escapes, a line break read as
/// a space.
fn unescape(s: &str) -> String {
    unescape_with(s, ' ')
}

/// TEXT values, a line break read as `newline`.
fn unescape_with(s: &str, newline: char) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push(newline),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// One line of text, cut to `max` characters.
fn one_line(s: &str, max: usize) -> String {
    let flat: String = unescape(s)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        let mut cut: String = flat.chars().take(max - 1).collect();
        cut.push('…');
        cut
    }
}

fn parse_date(s: &str) -> Option<Date> {
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let y = s[0..4].parse().ok()?;
    let m = s[4..6].parse().ok()?;
    let d = s[6..8].parse().ok()?;
    Date::new(y, m, d).ok()
}

/// `20261224T140000`, without the `Z`.
fn parse_datetime(s: &str) -> Option<DateTime> {
    let (date, time) = s.split_once(['T', 't'])?;
    let date = parse_date(date)?;
    if time.len() != 6 || !time.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let h = time[0..2].parse().ok()?;
    let m = time[2..4].parse().ok()?;
    // A leap second (60) is read as 59.
    let sec: i8 = time[4..6].parse().ok()?;
    Some(date.to_datetime(Time::new(h, m, sec.min(59), 0).ok()?))
}

/// A DATE or DATE-TIME value, with the line's TZID.
pub fn parse_when(value: &str, tzid: Option<&str>) -> Option<When> {
    let value = value.trim();
    if let Some(d) = parse_date(value) {
        return Some(When::Date(d));
    }
    if let Some(utc) = value.strip_suffix(['Z', 'z']) {
        let dt = parse_datetime(utc)?;
        return dt
            .to_zoned(jiff::tz::TimeZone::UTC)
            .ok()
            .map(|z| When::Utc(z.timestamp()));
    }
    let dt = parse_datetime(value)?;
    Some(match tzid {
        Some(tz) if !tz.is_empty() => When::Zoned(dt, tz.to_owned()),
        _ => When::Floating(dt),
    })
}

/// A DURATION value: `P1D`, `PT1H30M`, `P2W`, `-PT15M`.
pub fn parse_duration(s: &str) -> Option<Length> {
    let s = s.trim();
    let (sign, s) = match s.as_bytes().first()? {
        b'-' => (-1, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, s),
    };
    let s = s.strip_prefix(['P', 'p'])?;
    let (mut days, mut seconds) = (0i64, 0i64);
    let mut in_time = false;
    let mut num = String::new();
    for c in s.chars() {
        match c.to_ascii_uppercase() {
            'T' => in_time = true,
            d if d.is_ascii_digit() => num.push(d),
            unit => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                let (into, by) = match (unit, in_time) {
                    ('W', false) => (&mut days, 7),
                    ('D', false) => (&mut days, 1),
                    ('H', true) => (&mut seconds, 3600),
                    ('M', true) => (&mut seconds, 60),
                    ('S', true) => (&mut seconds, 1),
                    _ => return None,
                };
                *into = into.checked_add(n.checked_mul(by)?)?;
            }
        }
    }
    if !num.is_empty() || days.checked_add(seconds / 86_400)? > MAX_LENGTH_DAYS {
        return None;
    }
    Some(Length {
        days: sign * days,
        seconds: sign * seconds,
    })
}

/// A UTC offset: `+0100`, `-0530`, `+013000`.
fn parse_offset(s: &str) -> Option<Offset> {
    let s = s.trim();
    let (sign, digits) = match s.as_bytes().first()? {
        b'+' => (1, &s[1..]),
        b'-' => (-1, &s[1..]),
        _ => return None,
    };
    if !(digits.len() == 4 || digits.len() == 6) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let h: i32 = digits[0..2].parse().ok()?;
    let m: i32 = digits[2..4].parse().ok()?;
    let sec: i32 = if digits.len() == 6 {
        digits[4..6].parse().ok()?
    } else {
        0
    };
    Offset::from_seconds(sign * (h * 3600 + m * 60 + sec)).ok()
}

#[derive(Default)]
struct Draft {
    uid: Option<String>,
    title: Option<String>,
    location: Option<String>,
    /// The first meeting link from each source, best first: the
    /// providers' own properties, LOCATION, URL, DESCRIPTION.
    meetings: [Option<String>; 4],
    url: Option<String>,
    /// Google's event page, found in the description.
    page: Option<String>,
    description: Option<String>,
    start: Option<When>,
    end: Option<When>,
    length: Option<Length>,
    rule: Option<String>,
    exdates: Vec<When>,
    recurrence_id: Option<When>,
    cancelled: bool,
    has_rdate: bool,
}

impl Draft {
    fn take(&mut self, line: &Line<'_>) {
        let tzid = line.param("TZID");
        match line.name.as_str() {
            "UID" => self.uid = Some(line.value.trim().to_owned()),
            "SUMMARY" => self.title = Some(one_line(line.value, MAX_TEXT_CHARS)),
            "LOCATION" => {
                let l = one_line(line.value, MAX_TEXT_CHARS);
                self.location = (!l.is_empty()).then_some(l);
                self.meetings[1] = links::meeting_in(&unescape(line.value));
            }
            "X-GOOGLE-CONFERENCE"
            | "X-MICROSOFT-SKYPETEAMSMEETINGURL"
            | "X-MICROSOFT-ONLINEMEETINGCONFLINK" => {
                let url = line.value.trim();
                if self.meetings[0].is_none() && links::is_meeting(url) {
                    self.meetings[0] = Some(url.to_owned());
                }
            }
            "URL" => {
                let url = line.value.trim();
                if links::is_meeting(url) {
                    self.meetings[2] = Some(url.to_owned());
                } else {
                    self.url = links::https(url);
                }
            }
            "DESCRIPTION" => {
                let text = unescape_with(line.value, '\n');
                self.meetings[3] = links::meeting_in(&text);
                self.page = links::event_page_in(&text);
                self.description = links::description(&text);
            }
            "DTSTART" => self.start = parse_when(line.value, tzid),
            "DTEND" => self.end = parse_when(line.value, tzid),
            "DURATION" => self.length = parse_duration(line.value),
            "RRULE" => self.rule = Some(line.value.trim().to_owned()),
            "RDATE" => self.has_rdate = true,
            "EXDATE" => self
                .exdates
                .extend(line.value.split(',').filter_map(|v| parse_when(v, tzid))),
            "RECURRENCE-ID" => self.recurrence_id = parse_when(line.value, tzid),
            "STATUS" => self.cancelled = line.value.trim().eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }

    fn finish(self) -> Option<Event> {
        let start = self.start?;
        Some(Event {
            uid: self.uid.unwrap_or_default(),
            title: self
                .title
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "(no title)".to_owned()),
            location: self.location,
            meeting: self.meetings.into_iter().flatten().next(),
            url: self.url.or(self.page),
            description: self.description,
            start,
            end: self.end,
            length: self.length,
            rule: self.rule,
            exdates: self.exdates,
            recurrence_id: self.recurrence_id,
            cancelled: self.cancelled,
            has_rdate: self.has_rdate,
        })
    }
}

/// A feed's bytes as text. Folds are joined before decoding, so a line
/// folded inside a multibyte character (RFC 5545 only says SHOULD NOT)
/// comes back whole; what still is not UTF-8 (a Latin-1 feed) becomes
/// U+FFFD rather than failing the whole feed.
pub fn decode(bytes: &[u8]) -> String {
    let mut joined = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let fold = match bytes[i..] {
            [b'\r', b'\n', b' ' | b'\t', ..] => 3,
            [b'\n', b' ' | b'\t', ..] => 2,
            _ => 0,
        };
        if fold > 0 {
            i += fold;
            continue;
        }
        joined.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&joined).into_owned()
}

/// Reads a feed. Events without a start, and lines strata cannot read, are
/// left out; only a body that is not iCalendar at all is an error.
pub fn parse(text: &str) -> Result<Feed, NotACalendar> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines = unfold(text);
    let first = lines.first().and_then(|l| parse_line(l));
    if !first.is_some_and(|l| l.name == "BEGIN" && l.value.trim().eq_ignore_ascii_case("VCALENDAR"))
    {
        return Err(NotACalendar);
    }
    let mut feed = Feed::default();
    // The components open around the current line, innermost last.
    let mut stack: Vec<String> = Vec::new();
    let mut event: Option<Draft> = None;
    let mut zone_id: Option<String> = None;
    let mut standard: Option<Offset> = None;
    for raw in &lines {
        let Some(line) = parse_line(raw) else {
            continue;
        };
        let value = line.value.trim().to_ascii_uppercase();
        match line.name.as_str() {
            "BEGIN" => {
                if value == "VEVENT" && stack.last().map(String::as_str) == Some("VCALENDAR") {
                    event = Some(Draft::default());
                }
                stack.push(value);
                continue;
            }
            "END" => {
                if stack.last() == Some(&value) {
                    stack.pop();
                }
                match value.as_str() {
                    "VEVENT" => {
                        if let Some(e) = event.take().and_then(Draft::finish) {
                            feed.events.push(e);
                        }
                    }
                    "VTIMEZONE" => {
                        if let (Some(id), Some(off)) = (zone_id.take(), standard.take()) {
                            feed.zones.insert(id, off);
                        }
                    }
                    _ => {}
                }
                continue;
            }
            _ => {}
        }
        match stack.last().map(String::as_str) {
            Some("VCALENDAR") if line.name == "X-WR-CALNAME" => {
                let name = one_line(line.value, MAX_NAME_CHARS);
                feed.name = (!name.is_empty()).then_some(name);
            }
            Some("VEVENT") => {
                if let Some(e) = &mut event {
                    e.take(&line);
                }
            }
            Some("VTIMEZONE") if line.name == "TZID" => {
                zone_id = Some(line.value.trim().to_owned())
            }
            Some("STANDARD") if line.name == "TZOFFSETTO" => standard = parse_offset(line.value),
            _ => {}
        }
    }
    Ok(feed)
}
