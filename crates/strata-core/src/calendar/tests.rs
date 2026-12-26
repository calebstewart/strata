use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use jiff::civil::{date, Date};
use jiff::tz::TimeZone;
use serde_json::Value;

use super::agenda::{self, Agenda};
use super::fetch::{Fetched, Fetcher, Validators};
use super::ics::{self, When};
use super::links;
use super::repeat::{Rule, Unsupported};
use super::secret::{Secrets, Unreadable};
use super::*;

fn london() -> TimeZone {
    TimeZone::posix("GMT0BST,M3.5.0/1,M10.5.0").unwrap()
}

fn new_york() -> TimeZone {
    TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap()
}

fn resolve(name: &str) -> Option<TimeZone> {
    match name {
        "Europe/London" => Some(london()),
        "America/New_York" => Some(new_york()),
        "UTC" => Some(TimeZone::UTC),
        _ => None,
    }
}

fn feed(events: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Work\r\n{}END:VCALENDAR\r\n",
        events.replace('\n', "\r\n")
    )
}

fn event(lines: &str) -> String {
    format!("BEGIN:VEVENT\n{}\nEND:VEVENT\n", lines.trim())
}

fn agenda_of(text: &str, today: Date) -> Agenda {
    let parsed = ics::parse(text).unwrap();
    agenda::days(&[&parsed], today, &london(), &resolve)
}

/// Titles per day, with the local start time ("all day" for all-day).
fn titles(a: &Agenda) -> Vec<Vec<String>> {
    a.days
        .iter()
        .map(|d| {
            d.items
                .iter()
                .map(|i| match i.start {
                    None => format!("all day {}", i.title),
                    Some(ms) => {
                        let z = jiff::Timestamp::from_millisecond(ms)
                            .unwrap()
                            .to_zoned(london());
                        format!("{} {}", z.strftime("%H:%M"), i.title)
                    }
                })
                .collect()
        })
        .collect()
}

// ---- Reading feeds ----

#[test]
fn reads_names_folding_escapes_and_times() {
    let text = feed(&event(
        "UID:1\nSUMMARY:Plan the\n  quarter\\, then lunch\\; maybe\nLOCATION:Room 2\nDTSTART;TZID=\"Europe/London\":20261224T140000\nDTEND:20261224T150000Z",
    ));
    let parsed = ics::parse(&text).unwrap();
    assert_eq!(parsed.name.as_deref(), Some("Work"));
    let e = &parsed.events[0];
    assert_eq!(e.title, "Plan the quarter, then lunch; maybe");
    assert_eq!(e.location.as_deref(), Some("Room 2"));
    assert_eq!(
        e.start,
        When::Zoned(date(2026, 12, 24).at(14, 0, 0, 0), "Europe/London".into())
    );
    assert!(matches!(e.end, Some(When::Utc(_))));
}

#[test]
fn refuses_what_is_not_a_calendar() {
    assert!(ics::parse("<html>Sign in</html>").is_err());
    assert!(ics::parse("").is_err());
}

#[test]
fn reads_durations() {
    let l = ics::parse_duration("P1DT2H30M").unwrap();
    assert_eq!((l.days, l.seconds), (1, 9000));
    assert_eq!(ics::parse_duration("P2W").unwrap().days, 14);
    assert_eq!(ics::parse_duration("-PT15M").unwrap().seconds, -900);
    assert!(ics::parse_duration("1H").is_none());
}

#[test]
fn cuts_long_titles_and_skips_events_without_a_start() {
    let long = "x".repeat(500);
    let text = feed(&format!(
        "{}{}",
        event(&format!(
            "UID:1\nSUMMARY:{long}\nDTSTART;VALUE=DATE:20261224"
        )),
        event("UID:2\nSUMMARY:no start")
    ));
    let parsed = ics::parse(&text).unwrap();
    assert_eq!(parsed.events.len(), 1);
    assert_eq!(parsed.events[0].title.chars().count(), 200);
}

// ---- Repeats ----

fn rule(s: &str) -> Rule {
    Rule::parse(s).unwrap()
}

fn dates(r: &str, start: Date, from: Date, to: Date) -> Vec<Date> {
    let r = rule(r);
    repeat::expand(&r, start.at(9, 0, 0, 0), from, to, &|at| {
        repeat::within(&r.until, at, &|dt| {
            dt.to_zoned(TimeZone::UTC)
                .unwrap()
                .timestamp()
                .as_millisecond()
        })
    })
    .into_iter()
    .map(|d| d.date())
    .collect()
}

#[test]
fn weekly_on_days() {
    // Mondays and Wednesdays from Monday 7 December 2026.
    let got = dates(
        "FREQ=WEEKLY;BYDAY=MO,WE",
        date(2026, 12, 7),
        date(2026, 12, 14),
        date(2026, 12, 20),
    );
    assert_eq!(got, vec![date(2026, 12, 14), date(2026, 12, 16)]);
}

#[test]
fn every_other_week() {
    let got = dates(
        "FREQ=WEEKLY;INTERVAL=2",
        date(2026, 12, 3),
        date(2026, 12, 1),
        date(2027, 1, 10),
    );
    assert_eq!(
        got,
        vec![date(2026, 12, 3), date(2026, 12, 17), date(2026, 12, 31)]
    );
}

#[test]
fn monthly_by_ordinal_weekday_and_setpos() {
    // The second Tuesday, the last Friday, the last weekday.
    let second = dates(
        "FREQ=MONTHLY;BYDAY=2TU",
        date(2026, 1, 13),
        date(2026, 12, 1),
        date(2026, 12, 31),
    );
    assert_eq!(second, vec![date(2026, 12, 8)]);
    let last = dates(
        "FREQ=MONTHLY;BYDAY=-1FR",
        date(2026, 1, 30),
        date(2026, 12, 1),
        date(2026, 12, 31),
    );
    assert_eq!(last, vec![date(2026, 12, 25)]);
    let weekday = dates(
        "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
        date(2026, 1, 30),
        date(2027, 1, 1),
        date(2027, 1, 31),
    );
    assert_eq!(weekday, vec![date(2027, 1, 29)]);
}

#[test]
fn monthly_skips_months_without_the_day() {
    let got = dates(
        "FREQ=MONTHLY",
        date(2026, 1, 31),
        date(2026, 2, 1),
        date(2026, 4, 30),
    );
    assert_eq!(got, vec![date(2026, 3, 31)]);
}

#[test]
fn yearly_on_leap_day_only_in_leap_years() {
    let got = dates(
        "FREQ=YEARLY",
        date(2024, 2, 29),
        date(2025, 1, 1),
        date(2028, 12, 31),
    );
    assert_eq!(got, vec![date(2028, 2, 29)]);
}

#[test]
fn count_and_until_end_a_rule() {
    let counted = dates(
        "FREQ=DAILY;COUNT=3",
        date(2026, 12, 20),
        date(2026, 12, 1),
        date(2026, 12, 31),
    );
    assert_eq!(counted.len(), 3);
    let until = dates(
        "FREQ=DAILY;UNTIL=20261222T090000Z",
        date(2026, 12, 20),
        date(2026, 12, 1),
        date(2026, 12, 31),
    );
    assert_eq!(
        until,
        vec![date(2026, 12, 20), date(2026, 12, 21), date(2026, 12, 22)]
    );
}

#[test]
fn unsupported_rules_are_refused() {
    for r in [
        "FREQ=HOURLY",
        "FREQ=WEEKLY;BYWEEKNO=2",
        "FREQ=DAILY;BYHOUR=9",
        "FREQ=WEEKLY;BYDAY=2MO",
        "FREQ=YEARLY;BYDAY=1MO",
        "BYDAY=MO",
    ] {
        assert_eq!(Rule::parse(r), Err(Unsupported), "{r}");
    }
}

#[test]
fn an_old_daily_event_stops_at_the_cap_quietly() {
    // Decades of daily periods are cut off rather than stalling.
    let got = dates(
        "FREQ=DAILY",
        date(1800, 1, 1),
        date(2026, 12, 24),
        date(2026, 12, 25),
    );
    assert!(got.is_empty());
}

// ---- The agenda ----

#[test]
fn today_and_tomorrow_sorted_all_day_first() {
    let text = feed(&[
        event("UID:a\nSUMMARY:Dentist\nDTSTART;TZID=Europe/London:20261224T163000\nDTEND;TZID=Europe/London:20261224T170000"),
        event("UID:b\nSUMMARY:Standup\nDTSTART:20261224T140000Z\nDURATION:PT30M"),
        event("UID:c\nSUMMARY:Christmas Eve\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261225"),
        event("UID:d\nSUMMARY:Christmas Day\nDTSTART;VALUE=DATE:20261225"),
        event("UID:e\nSUMMARY:Last week\nDTSTART;VALUE=DATE:20261217"),
    ].concat());
    let a = agenda_of(&text, date(2026, 12, 24));
    assert_eq!(
        titles(&a),
        vec![
            vec!["all day Christmas Eve", "14:00 Standup", "16:30 Dentist"],
            vec!["all day Christmas Day"],
        ]
    );
}

#[test]
fn zones_are_read_and_floating_times_are_local() {
    let text = feed(&[
        event("UID:a\nSUMMARY:NY call\nDTSTART;TZID=America/New_York:20261224T090000\nDTEND;TZID=America/New_York:20261224T100000"),
        event("UID:b\nSUMMARY:Exchange\nDTSTART;TZID=Eastern Standard Time:20261224T100000\nDTEND;TZID=Eastern Standard Time:20261224T103000"),
        event("UID:c\nSUMMARY:Floating\nDTSTART:20261224T080000\nDTEND:20261224T083000"),
    ].concat());
    let a = agenda_of(&text, date(2026, 12, 24));
    assert_eq!(
        titles(&a)[0],
        vec!["08:00 Floating", "14:00 NY call", "15:00 Exchange"]
    );
}

#[test]
fn an_unknown_zone_uses_the_feeds_vtimezone() {
    let text = feed(
        "BEGIN:VTIMEZONE\nTZID:Custom Zone\nBEGIN:STANDARD\nDTSTART:19701025T030000\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0100\nEND:STANDARD\nEND:VTIMEZONE\n\
         BEGIN:VEVENT\nUID:a\nSUMMARY:Berlin\nDTSTART;TZID=Custom Zone:20261224T100000\nEND:VEVENT\n",
    );
    let a = agenda_of(&text, date(2026, 12, 24));
    assert_eq!(titles(&a)[0], vec!["09:00 Berlin"]);
}

#[test]
fn repeats_with_exdates_and_overrides() {
    let text = feed(&[
        event("UID:s\nSUMMARY:Standup\nDTSTART;TZID=Europe/London:20261201T093000\nDTEND;TZID=Europe/London:20261201T094500\nRRULE:FREQ=DAILY\nEXDATE;TZID=Europe/London:20261225T093000"),
        // Today's is moved to 11:00 and renamed.
        event("UID:s\nRECURRENCE-ID;TZID=Europe/London:20261224T093000\nSUMMARY:Standup (late)\nDTSTART;TZID=Europe/London:20261224T110000\nDTEND;TZID=Europe/London:20261224T111500"),
    ].concat());
    let a = agenda_of(&text, date(2026, 12, 24));
    assert_eq!(
        titles(&a),
        vec![vec!["11:00 Standup (late)"], Vec::<&str>::new()]
    );
}

#[test]
fn a_cancelled_override_drops_its_occurrence() {
    let text = feed(&[
        event("UID:s\nSUMMARY:Gym\nDTSTART;TZID=Europe/London:20261201T070000\nRRULE:FREQ=DAILY"),
        event("UID:s\nRECURRENCE-ID;TZID=Europe/London:20261225T070000\nSTATUS:CANCELLED\nSUMMARY:Gym\nDTSTART;TZID=Europe/London:20261225T070000"),
    ].concat());
    let a = agenda_of(&text, date(2026, 12, 24));
    assert_eq!(titles(&a), vec![vec!["07:00 Gym"], Vec::<&str>::new()]);
}

#[test]
fn repeats_keep_their_wall_clock_across_dst() {
    // A 09:00 New York meeting is 14:00 in London in winter, 13:00 in the
    // weeks where only America has moved its clocks.
    let text = feed(&event(
        "UID:w\nSUMMARY:Weekly\nDTSTART;TZID=America/New_York:20260105T090000\nRRULE:FREQ=WEEKLY",
    ));
    let a = agenda_of(&text, date(2026, 3, 16));
    assert_eq!(titles(&a)[0], vec!["13:00 Weekly"]);
    let a = agenda_of(&text, date(2026, 12, 14));
    assert_eq!(titles(&a)[0], vec!["14:00 Weekly"]);
}

#[test]
fn multi_day_and_overnight_events_show_on_each_day() {
    let text = feed(
        &[
            event("UID:t\nSUMMARY:Trip\nDTSTART;VALUE=DATE:20261223\nDTEND;VALUE=DATE:20261226"),
            event("UID:n\nSUMMARY:Night shift\nDTSTART:20261224T220000Z\nDTEND:20261225T060000Z"),
        ]
        .concat(),
    );
    let a = agenda_of(&text, date(2026, 12, 24));
    assert_eq!(
        titles(&a),
        vec![
            vec!["all day Trip", "22:00 Night shift"],
            vec!["all day Trip", "22:00 Night shift"],
        ]
    );
    assert!(a.days[0].items[0].continues);
    assert!(a.days[1].items[1].continues);
    assert!(!a.days[0].items[1].continues);
}

#[test]
fn an_unexpandable_repeat_is_counted_and_shown_on_its_first_date() {
    let text = feed(&event(
        "UID:h\nSUMMARY:Hourly\nDTSTART:20261224T100000Z\nRRULE:FREQ=HOURLY",
    ));
    let a = agenda_of(&text, date(2026, 12, 24));
    assert_eq!(a.skipped, 1);
    assert_eq!(titles(&a)[0], vec!["10:00 Hourly"]);
}

#[test]
fn pruning_keeps_repeats_and_what_is_still_to_come() {
    let text = feed(
        &[
            event("UID:old\nSUMMARY:Old\nDTSTART;VALUE=DATE:20200101"),
            event("UID:rep\nSUMMARY:Old repeat\nDTSTART;VALUE=DATE:20200101\nRRULE:FREQ=YEARLY"),
            event("UID:new\nSUMMARY:New\nDTSTART;VALUE=DATE:20261230"),
        ]
        .concat(),
    );
    let mut parsed = ics::parse(&text).unwrap();
    agenda::prune(&mut parsed, date(2026, 12, 24));
    let left: Vec<_> = parsed.events.iter().map(|e| e.uid.as_str()).collect();
    assert_eq!(left, vec!["rep", "new"]);
}

// ---- The service ----

#[derive(Default)]
struct FakeSecrets {
    items: StdMutex<HashMap<String, String>>,
    locked: std::sync::atomic::AtomicBool,
    /// Deleting fails, as with the keyring unreachable.
    refuse_delete: std::sync::atomic::AtomicBool,
}

type Boxed<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

impl Secrets for Arc<FakeSecrets> {
    fn store<'a>(&'a self, id: &'a str, url: &'a str) -> Boxed<'a, Result<(), String>> {
        Box::pin(async move {
            // As the keyring's unlock prompt would: let another add run.
            for _ in 0..5 {
                tokio::task::yield_now().await;
            }
            self.items.lock().unwrap().insert(id.into(), url.into());
            Ok(())
        })
    }
    fn load<'a>(&'a self, id: &'a str) -> Boxed<'a, Result<String, Unreadable>> {
        Box::pin(async move {
            if self.locked.load(Ordering::SeqCst) {
                return Err(Unreadable::Locked);
            }
            self.items
                .lock()
                .unwrap()
                .get(id)
                .cloned()
                .ok_or(Unreadable::Missing)
        })
    }
    fn delete<'a>(&'a self, id: Option<&'a str>) -> Boxed<'a, Result<(), String>> {
        Box::pin(async move {
            if self.refuse_delete.load(Ordering::SeqCst) {
                return Err("cannot reach the keyring: no Secret Service".into());
            }
            let mut items = self.items.lock().unwrap();
            match id {
                Some(id) => {
                    items.remove(id);
                }
                None => items.clear(),
            }
            Ok(())
        })
    }
}

/// Serves feeds by URL; counts requests; answers 304 to a matching etag.
#[derive(Default)]
struct FakeFetcher {
    feeds: StdMutex<HashMap<String, Result<String, String>>>,
    requests: AtomicI64,
}

impl Fetcher for Arc<FakeFetcher> {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        last: &'a Validators,
    ) -> Boxed<'a, Result<Fetched, String>> {
        Box::pin(async move {
            self.requests.fetch_add(1, Ordering::SeqCst);
            let body = self
                .feeds
                .lock()
                .unwrap()
                .get(url)
                .cloned()
                .unwrap_or(Err("not found (the address may have been reset)".into()))?;
            let etag = format!("\"{}\"", body.len());
            if last.etag.as_deref() == Some(etag.as_str()) {
                return Ok(Fetched::NotModified);
            }
            Ok(Fetched::Body(
                body,
                Validators {
                    etag: Some(etag),
                    last_modified: None,
                },
            ))
        })
    }
}

struct Rig {
    service: Arc<Calendar>,
    secrets: Arc<FakeSecrets>,
    fetcher: Arc<FakeFetcher>,
    now: Arc<AtomicI64>,
    store: Store,
    hub: Arc<StateHub>,
}

const URL: &str =
    "https://calendar.google.com/calendar/ical/me%40example.com/private-s3cr3t/basic.ics";

fn noon_24th() -> i64 {
    date(2026, 12, 24)
        .at(12, 0, 0, 0)
        .to_zoned(london())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn rig_with(store: Store, secrets: Arc<FakeSecrets>, fetcher: Arc<FakeFetcher>) -> Rig {
    let now = Arc::new(AtomicI64::new(noon_24th()));
    let hub = Arc::new(StateHub::new());
    let clock = now.clone();
    let service = Calendar::new(
        hub.clone(),
        Parts {
            secrets: Box::new(secrets.clone()),
            fetcher: Box::new(fetcher.clone()),
            store: Some(store.clone()),
            clock: Arc::new(move || clock.load(Ordering::SeqCst)),
            zone: Arc::new(london),
            resolve: Arc::new(resolve),
            allow_http: false,
        },
    );
    Rig {
        service,
        secrets,
        fetcher,
        now,
        store,
        hub,
    }
}

fn rig() -> Rig {
    let fetcher = Arc::new(FakeFetcher::default());
    fetcher.feeds.lock().unwrap().insert(
        URL.into(),
        Ok(feed(&event(
            "UID:a\nSUMMARY:Standup\nDTSTART:20261224T140000Z\nDTEND:20261224T143000Z",
        ))),
    );
    rig_with(
        Store::open_in_memory().unwrap(),
        Arc::new(FakeSecrets::default()),
        fetcher,
    )
}

fn events(part: &Value, day: usize) -> Vec<String> {
    part["days"][day]["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn nothing_configured_is_said_so() {
    let r = rig();
    let part = r.hub.snapshot().parts[PART].clone();
    assert_eq!(part["configured"], false);
    assert_eq!(part["days"], serde_json::json!([]));
}

#[tokio::test]
async fn adding_reads_the_feed_and_keeps_the_address_in_the_keyring_only() {
    let r = rig();
    let part = r
        .service
        .add(&URL.replace("https://", "webcal://"))
        .await
        .unwrap();
    assert_eq!(part["configured"], true);
    assert_eq!(part["calendars"][0]["name"], "Work");
    assert_eq!(events(&part, 0), vec!["Standup"]);
    assert_eq!(part["days"][0]["date"], "2026-12-24");
    // The address is in the keyring, and nowhere in the part or database.
    assert_eq!(
        r.secrets.items.lock().unwrap().values().next().unwrap(),
        URL
    );
    assert!(!part.to_string().contains("s3cr3t"));
    let rows: String = r
        .store
        .conn()
        .query_row(
            "SELECT group_concat(id || name || color || position) FROM calendars",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!rows.contains("s3cr3t"));
}

#[tokio::test]
async fn a_wrong_address_is_refused_before_anything_is_stored() {
    let r = rig();
    for bad in [
        "http://example.com/x.ics",
        "ftp://x",
        "https://",
        "not a url",
    ] {
        assert!(r.service.add(bad).await.is_err(), "{bad}");
    }
    let err = r
        .service
        .add("https://calendar.google.com/other-s3cr3t.ics")
        .await
        .unwrap_err();
    assert!(!err.message.contains("s3cr3t"), "{}", err.message);
    r.fetcher.feeds.lock().unwrap().insert(
        "https://example.com/page".into(),
        Ok("<html></html>".into()),
    );
    assert!(r.service.add("https://example.com/page").await.is_err());
    assert!(r.secrets.items.lock().unwrap().is_empty());
}

#[tokio::test]
async fn rounds_keep_the_last_good_copy_and_say_what_failed() {
    let r = rig();
    r.service.add(URL).await.unwrap();
    r.fetcher
        .feeds
        .lock()
        .unwrap()
        .insert(URL.into(), Err("cannot connect (offline?)".into()));
    r.service.fetch_all().await;
    let part = r.service.get().await;
    assert_eq!(events(&part, 0), vec!["Standup"]);
    assert_eq!(part["calendars"][0]["error"], "cannot connect (offline?)");
}

#[tokio::test]
async fn an_unchanged_feed_is_a_304_and_counts_as_fresh() {
    let r = rig();
    r.service.add(URL).await.unwrap();
    r.now.fetch_add(ROUND, Ordering::SeqCst);
    r.service.fetch_all().await;
    let part = r.service.get().await;
    assert_eq!(part["calendars"][0]["fetched"], noon_24th() + ROUND);
    assert_eq!(events(&part, 0), vec!["Standup"]);
}

#[tokio::test]
async fn a_locked_keyring_keeps_the_events_and_says_so() {
    let r = rig();
    r.service.add(URL).await.unwrap();
    r.secrets.locked.store(true, Ordering::SeqCst);
    let before = r.fetcher.requests.load(Ordering::SeqCst);
    r.service.fetch_all().await;
    let part = r.service.get().await;
    assert_eq!(part["keyringLocked"], true);
    assert_eq!(events(&part, 0), vec!["Standup"]);
    assert_eq!(r.fetcher.requests.load(Ordering::SeqCst), before);
    r.secrets.locked.store(false, Ordering::SeqCst);
    r.service.fetch_all().await;
    assert_eq!(r.service.get().await["keyringLocked"], false);
}

#[tokio::test]
async fn refresh_fetches_only_when_stale() {
    let r = rig();
    r.service.add(URL).await.unwrap();
    r.service.fetch_all().await;
    r.service
        .force
        .store(false, std::sync::atomic::Ordering::SeqCst);
    r.service.refresh().await;
    assert!(!r.service.force.load(std::sync::atomic::Ordering::SeqCst));
    r.now.fetch_add(FRESH, Ordering::SeqCst);
    r.service.refresh().await;
    assert!(r.service.force.load(std::sync::atomic::Ordering::SeqCst));
}

#[tokio::test]
async fn calendars_survive_a_restart_and_fetch_again() {
    let r = rig();
    r.service.add(URL).await.unwrap();
    let again = rig_with(r.store.clone(), r.secrets.clone(), r.fetcher.clone());
    let part = again.service.get().await;
    assert_eq!(part["calendars"][0]["name"], "Work");
    assert_eq!(part["days"][0]["events"], serde_json::json!([]));
    again.service.fetch_all().await;
    assert_eq!(events(&again.service.get().await, 0), vec!["Standup"]);
}

#[tokio::test]
async fn remove_and_forget_clear_the_keyring() {
    let r = rig();
    let part = r.service.add(URL).await.unwrap();
    let id = part["calendars"][0]["id"].as_str().unwrap().to_owned();
    let second = "https://calendar.google.com/calendar/ical/family/private-x/basic.ics";
    r.fetcher
        .feeds
        .lock()
        .unwrap()
        .insert(second.into(), Ok(feed("")));
    let part = r.service.add(second).await.unwrap();
    assert_eq!(part["calendars"][1]["color"], 1);
    let part = r.service.remove(&id).await.unwrap();
    assert_eq!(part["calendars"].as_array().unwrap().len(), 1);
    assert_eq!(r.secrets.items.lock().unwrap().len(), 1);
    let part = r.service.forget().await.unwrap();
    assert_eq!(part["configured"], false);
    assert!(r.secrets.items.lock().unwrap().is_empty());
    let n: i64 = r
        .store
        .conn()
        .query_row("SELECT count(*) FROM calendars", [], |row| row.get(0))
        .unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn the_part_moves_to_the_next_day_at_midnight() {
    let r = rig();
    r.service.add(URL).await.unwrap();
    r.now.fetch_add(12 * 3600 * 1000, Ordering::SeqCst);
    let part = r.service.get().await;
    assert_eq!(part["days"][0]["date"], "2026-12-25");
    assert!(events(&part, 0).is_empty());
}

// ---- The real fetcher, against a local server ----

/// Answers each connection in turn: 304 when the request carries the
/// etag, else 200 with it; 404 for any path but /feed.ics.
fn serve(answers: usize) -> String {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(answers) {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = Vec::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                head.push(line.to_ascii_lowercase());
            }
            let body = feed("");
            let reply = if !head[0].starts_with("get /feed.ics ") {
                "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    .to_owned()
            } else if head.iter().any(|h| h.starts_with("if-none-match: \"v1\"")) {
                "HTTP/1.1 304 Not Modified\r\netag: \"v1\"\r\nconnection: close\r\n\r\n".to_owned()
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\netag: \"v1\"\r\ncontent-type: text/calendar\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                )
            };
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    format!("http://{addr}")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_http_fetcher_uses_etags_and_never_quotes_the_address() {
    let base = serve(3);
    let http = fetch::Http::new(false);
    let first = http
        .fetch(&format!("{base}/feed.ics"), &Validators::default())
        .await
        .unwrap();
    let Fetched::Body(text, v) = first else {
        panic!("expected a body");
    };
    assert!(text.starts_with("BEGIN:VCALENDAR"));
    assert_eq!(v.etag.as_deref(), Some("\"v1\""));
    let again = http.fetch(&format!("{base}/feed.ics"), &v).await.unwrap();
    assert_eq!(again, Fetched::NotModified);
    let err = http
        .fetch(
            &format!("{base}/private-s3cr3t.ics"),
            &Validators::default(),
        )
        .await
        .unwrap_err();
    assert_eq!(err, "not found (the address may have been reset)");
    // https only, outside tests.
    let err = fetch::Http::new(true)
        .fetch(
            &format!("{base}/private-s3cr3t.ics"),
            &Validators::default(),
        )
        .await
        .unwrap_err();
    assert!(!err.contains("s3cr3t"), "{err}");
}

// ---- Review fixes ----

#[test]
fn a_non_ascii_byday_is_refused_not_a_panic() {
    assert_eq!(Rule::parse("FREQ=MONTHLY;BYDAY=éA"), Err(Unsupported));
    assert_eq!(Rule::parse("FREQ=WEEKLY;BYDAY=MO,€"), Err(Unsupported));
    let text = feed(&event(
        "UID:x\nSUMMARY:Odd\nDTSTART:20261224T100000Z\nRRULE:FREQ=MONTHLY;BYDAY=éA",
    ));
    let a = agenda_of(&text, date(2026, 12, 24));
    assert_eq!(
        (a.skipped, titles(&a)[0].clone()),
        (1, vec!["10:00 Odd".to_owned()])
    );
}

#[test]
fn huge_durations_and_intervals_do_not_panic() {
    assert!(ics::parse_duration("P99999999D").is_none());
    assert!(ics::parse_duration("P9999999999999999999W").is_none());
    assert!(ics::parse_duration("PT9223372036854775807H").is_none());
    let text = feed(&[
        event("UID:a\nSUMMARY:Long\nDTSTART;VALUE=DATE:20261224\nDURATION:P99999999D"),
        event("UID:b\nSUMMARY:Far end\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:99991231"),
        event("UID:c\nSUMMARY:Sparse\nDTSTART;VALUE=DATE:18000101\nRRULE:FREQ=DAILY;INTERVAL=10000"),
        event("UID:d\nSUMMARY:Sparse months\nDTSTART;VALUE=DATE:18000101\nRRULE:FREQ=MONTHLY;INTERVAL=10000"),
        event("UID:e\nSUMMARY:Sparse weeks\nDTSTART;VALUE=DATE:18000101\nRRULE:FREQ=WEEKLY;INTERVAL=10000"),
    ].concat());
    let mut parsed = ics::parse(&text).unwrap();
    agenda::prune(&mut parsed, date(2026, 12, 24));
    let a = agenda::days(&[&parsed], date(2026, 12, 24), &london(), &resolve);
    // The bad DURATION is ignored (a one-day event); the far DTEND is cut
    // to ten years.
    assert_eq!(titles(&a)[0], vec!["all day Far end", "all day Long"]);
    assert_eq!(titles(&a)[1], vec!["all day Far end"]);
}

#[test]
fn yearly_by_month_day_falls_in_every_month() {
    let got = dates(
        "FREQ=YEARLY;BYMONTHDAY=1",
        date(2026, 1, 1),
        date(2026, 3, 1),
        date(2026, 4, 30),
    );
    assert_eq!(got, vec![date(2026, 3, 1), date(2026, 4, 1)]);
    let last = dates(
        "FREQ=YEARLY;BYMONTHDAY=-1",
        date(2026, 1, 31),
        date(2026, 2, 1),
        date(2026, 2, 28),
    );
    assert_eq!(last, vec![date(2026, 2, 28)]);
}

#[test]
fn bytes_are_unfolded_before_decoding() {
    // "Café", folded between the two bytes of é, then a Latin-1 byte.
    let raw = b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nSUMMARY:Caf\xc3\r\n \xa9 \xe9t\xe9\r\nDTSTART;VALUE=DATE:20261224\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let parsed = ics::parse(&ics::decode(raw)).unwrap();
    assert_eq!(parsed.events[0].title, "Café \u{fffd}t\u{fffd}");
}

#[tokio::test]
async fn two_adds_at_once_get_their_own_id_colour_and_place() {
    let r = rig();
    let second = "https://calendar.google.com/calendar/ical/family/private-x/basic.ics";
    r.fetcher
        .feeds
        .lock()
        .unwrap()
        .insert(second.into(), Ok(feed("")));
    let (a, b) = tokio::join!(r.service.add(URL), r.service.add(second));
    a.unwrap();
    let part = b.unwrap();
    let cals = part["calendars"].as_array().unwrap();
    assert_eq!(cals.len(), 2);
    assert_ne!(cals[0]["id"], cals[1]["id"]);
    assert_ne!(cals[0]["color"], cals[1]["color"]);
    let places: i64 = r
        .store
        .conn()
        .query_row(
            "SELECT count(DISTINCT position) FROM calendars",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(places, 2);
    assert_eq!(r.secrets.items.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn remove_and_forget_go_through_when_the_keyring_refuses() {
    let r = rig();
    let part = r.service.add(URL).await.unwrap();
    let id = part["calendars"][0]["id"].as_str().unwrap().to_owned();
    r.secrets.refuse_delete.store(true, Ordering::SeqCst);
    let err = r.service.remove(&id).await.unwrap_err();
    assert!(
        err.message.contains("still in the keyring"),
        "{}",
        err.message
    );
    assert_eq!(r.service.get().await["configured"], false);
    assert_eq!(r.hub.snapshot().parts[PART]["configured"], false);
    let n: i64 = r
        .store
        .conn()
        .query_row("SELECT count(*) FROM calendars", [], |row| row.get(0))
        .unwrap();
    assert_eq!(n, 0);
    // Forget, once the keyring works, takes the leftover address.
    r.secrets.refuse_delete.store(false, Ordering::SeqCst);
    r.service.forget().await.unwrap();
    assert!(r.secrets.items.lock().unwrap().is_empty());
}

// ---- The lock screen's view (#377) ----

/// Noon on the 24th in London (UTC in December): a morning event that has
/// ended, one under way, three still to come, an all-day one, and
/// tomorrow's first, each with a location the lock must never see.
fn lock_rig() -> Rig {
    let fetcher = Arc::new(FakeFetcher::default());
    let lines = [
        "UID:allday\nSUMMARY:Christmas Eve\nLOCATION:Home\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261225",
        "UID:past\nSUMMARY:Breakfast\nLOCATION:Cafe\nDTSTART:20261224T080000Z\nDTEND:20261224T090000Z",
        "UID:now\nSUMMARY:Standup\nLOCATION:Room 2\nDTSTART:20261224T113000Z\nDTEND:20261224T123000Z",
        "UID:a\nSUMMARY:Dentist\nLOCATION:Clinic\nDTSTART:20261224T140000Z\nDTEND:20261224T143000Z",
        "UID:b\nSUMMARY:Dinner with Sam\nLOCATION:Sam's\nDTSTART:20261224T180000Z\nDTEND:20261224T200000Z",
        "UID:night\nSUMMARY:Night shift\nLOCATION:Ward\nDTSTART:20261224T220000Z\nDTEND:20261225T020000Z",
        "UID:c\nSUMMARY:Planning\nLOCATION:Room 3\nDTSTART:20261225T090000Z\nDTEND:20261225T100000Z",
    ];
    let body: String = lines.iter().map(|l| event(l)).collect();
    fetcher
        .feeds
        .lock()
        .unwrap()
        .insert(URL.into(), Ok(feed(&body)));
    rig_with(
        Store::open_in_memory().unwrap(),
        Arc::new(FakeSecrets::default()),
        fetcher,
    )
}

fn at_utc(day: i8, hour: i8, minute: i8) -> i64 {
    date(2026, 12, day)
        .at(hour, minute, 0, 0)
        .to_zoned(TimeZone::UTC)
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn lock_events(view: &Value) -> Vec<Value> {
    view["events"].as_array().unwrap().clone()
}

#[tokio::test]
async fn the_busy_lock_view_has_times_and_calendars_and_never_a_title() {
    let r = lock_rig();
    r.service.add(URL).await.unwrap();
    let view = r.service.lock_view(LockAgenda::Busy).await;
    let events = lock_events(&view);
    // The one under way, then the next two; no all-day event, none ended.
    let starts: Vec<i64> = events
        .iter()
        .map(|e| e["start"].as_i64().unwrap())
        .collect();
    assert_eq!(
        starts,
        vec![at_utc(24, 11, 30), at_utc(24, 14, 0), at_utc(24, 18, 0)]
    );
    assert_eq!(events[0]["end"], at_utc(24, 12, 30));
    for e in &events {
        assert_eq!(e["calendar"], "Work");
        assert_eq!(e["day"], "today");
        assert_eq!(e["allDay"], false);
        let keys: Vec<&str> = e.as_object().unwrap().keys().map(String::as_str).collect();
        let mut keys = keys;
        keys.sort_unstable();
        assert_eq!(keys, ["allDay", "calendar", "color", "day", "end", "start"]);
    }
    let text = view.to_string();
    for private in [
        "Standup",
        "Dentist",
        "Dinner",
        "Christmas",
        "Room",
        "Clinic",
        "Cafe",
        "Home",
    ] {
        assert!(!text.contains(private), "{private} in {text}");
    }
}

#[tokio::test]
async fn the_titles_lock_view_has_titles_all_day_first_and_no_locations() {
    let r = lock_rig();
    r.service.add(URL).await.unwrap();
    let view = r.service.lock_view(LockAgenda::Titles).await;
    let events = lock_events(&view);
    let titles: Vec<&str> = events
        .iter()
        .map(|e| e["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Christmas Eve", "Standup", "Dentist"]);
    assert_eq!(events[0]["allDay"], true);
    assert!(events[0].get("start").is_none());
    assert!(events.iter().all(|e| e.get("calendar").is_none()));
    let text = view.to_string();
    for private in ["Room", "Clinic", "Home", "Breakfast"] {
        assert!(!text.contains(private), "{private} in {text}");
    }
}

#[tokio::test]
async fn all_day_events_cannot_push_the_next_meeting_off_the_lock() {
    let fetcher = Arc::new(FakeFetcher::default());
    let mut body: String = (0..3)
        .map(|i| {
            event(&format!(
                "UID:d{i}\nSUMMARY:Birthday {i}\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261225"
            ))
        })
        .collect();
    body.push_str(&event(
        "UID:m\nSUMMARY:Meeting\nDTSTART:20261224T140000Z\nDTEND:20261224T150000Z",
    ));
    fetcher
        .feeds
        .lock()
        .unwrap()
        .insert(URL.into(), Ok(feed(&body)));
    let r = rig_with(
        Store::open_in_memory().unwrap(),
        Arc::new(FakeSecrets::default()),
        fetcher,
    );
    r.service.add(URL).await.unwrap();
    let events = lock_events(&r.service.lock_view(LockAgenda::Titles).await);
    let titles: Vec<&str> = events
        .iter()
        .map(|e| e["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Birthday 0", "Meeting"]);
}

#[tokio::test]
async fn late_in_the_day_the_lock_view_goes_on_to_tomorrow_once_per_event() {
    let r = lock_rig();
    r.service.add(URL).await.unwrap();
    r.now.store(at_utc(24, 23, 0), Ordering::SeqCst);
    let events = lock_events(&r.service.lock_view(LockAgenda::Busy).await);
    // The night shift under way, once (not again as tomorrow's), then
    // tomorrow's first.
    let seen: Vec<(String, i64)> = events
        .iter()
        .map(|e| {
            (
                e["day"].as_str().unwrap().to_owned(),
                e["start"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        vec![
            ("today".to_owned(), at_utc(24, 22, 0)),
            ("tomorrow".to_owned(), at_utc(25, 9, 0)),
        ]
    );
}

#[tokio::test]
async fn the_lock_view_is_empty_with_nothing_read_or_with_it_off() {
    let r = lock_rig();
    assert_eq!(
        r.service.lock_view(LockAgenda::Titles).await,
        serde_json::json!({"events": []})
    );
    r.service.add(URL).await.unwrap();
    assert_eq!(
        r.service.lock_view(LockAgenda::Off).await,
        serde_json::json!({"events": []})
    );
}

#[tokio::test]
async fn calendar_lock_exists_only_when_the_option_is_on() {
    use crate::rpc::Registry;
    for (level, there) in [
        (LockAgenda::Off, false),
        (LockAgenda::Busy, true),
        (LockAgenda::Titles, true),
    ] {
        let r = lock_rig();
        let mut registry = Registry::new();
        rpc::register(&mut registry, r.service.clone(), level);
        let reply = registry.call("calendar.lock", serde_json::json!({})).await;
        assert_eq!(reply.is_ok(), there, "{level:?}");
    }
}

// ---- What a row opens (#376) ----

#[test]
fn recognises_meet_zoom_and_teams_links() {
    for url in [
        "https://meet.google.com/abc-defg-hij",
        "https://meet.google.com/abc-defg-hij?authuser=0",
        "https://zoom.us/j/123456789",
        "https://us02web.zoom.us/j/85512345678?pwd=abcDEF.1",
        "https://example.zoom.us/my/dana.s",
        "https://acme.zoomgov.com/j/1612345678",
        "https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0?context=%7b%7d",
        "https://teams.microsoft.com/meet/2345678901234?p=abc",
        "https://teams.live.com/meet/9876543210",
        "HTTPS://MEET.GOOGLE.COM/abc-defg-hij",
    ] {
        assert!(links::is_meeting(url), "{url}");
    }
}

#[test]
fn refuses_look_alike_and_unsafe_meeting_links() {
    for url in [
        "http://meet.google.com/abc-defg-hij",
        "https://meet.google.com.evil.example/abc-defg-hij",
        "https://evilmeet.google.com/abc-defg-hij",
        "https://meet.google.com/landing",
        "https://meet.google.com/abc-defg-hij/extra",
        "https://user@meet.google.com/abc-defg-hij",
        "https://meet.google.com:8443/abc-defg-hij",
        "https://notzoom.us/j/123",
        "https://zoom.us.evil.example/j/123",
        "https://zoom.us/j/12a3",
        "https://zoom.us/signin",
        "https://teams.microsoft.com/",
        "https://teams.microsoft.com/l/meetup-join/",
        "https://teams.microsoft.com.evil.example/l/meetup-join/x",
        "javascript:alert(1)//meet.google.com/abc-defg-hij",
        "https://meet.google.com/abc-defg-hij\"onclick",
        "https://meet.google.com\\@evil.example/abc-defg-hij",
    ] {
        assert!(!links::is_meeting(url), "{url}");
    }
    let long = format!(
        "https://zoom.us/j/1?pwd={}",
        "a".repeat(links::MAX_LINK_LEN)
    );
    assert!(!links::is_meeting(&long));
}

#[test]
fn finds_a_meeting_link_in_free_text_only_on_a_known_service() {
    assert_eq!(
        links::meeting_in("Join: <https://teams.microsoft.com/l/meetup-join/19%3a1/0>."),
        Some("https://teams.microsoft.com/l/meetup-join/19%3a1/0".into())
    );
    assert_eq!(
        links::meeting_in("Room 4B (https://meet.google.com/abc-defg-hij)."),
        Some("https://meet.google.com/abc-defg-hij".into())
    );
    // A booking page or a map is not a meeting, and is not guessed at.
    assert_eq!(
        links::meeting_in("https://rooms.example.com/4b https://maps.example/x"),
        None
    );
    // Not run on from a word.
    assert_eq!(
        links::meeting_in("xhttps://meet.google.com/abc-defg-hij"),
        None
    );
}

#[test]
fn takes_the_meeting_from_the_best_source_and_keeps_https_pages() {
    let text = feed(&event(concat!(
        "UID:1\nSUMMARY:Review\nDTSTART:20261224T140000Z\n",
        "DESCRIPTION:Fallback https://zoom.us/j/111\n",
        "LOCATION:https://zoom.us/j/222\n",
        "X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\n",
        "URL:https://calendar.example.com/e/1",
    )));
    let e = &ics::parse(&text).unwrap().events[0];
    assert_eq!(
        e.meeting.as_deref(),
        Some("https://meet.google.com/abc-defg-hij")
    );
    assert_eq!(e.url.as_deref(), Some("https://calendar.example.com/e/1"));

    let text = feed(&event(concat!(
        "UID:2\nSUMMARY:Lunch\nDTSTART:20261224T120000Z\n",
        "DESCRIPTION:Call in at https://zoom.us/j/333\n",
        "URL:http://calendar.example.com/e/2\n",
        "X-MICROSOFT-ONLINEMEETINGCONFLINK:conf:sip:someone@example.com",
    )));
    let e = &ics::parse(&text).unwrap().events[0];
    assert_eq!(e.meeting.as_deref(), Some("https://zoom.us/j/333"));
    // http is never kept.
    assert_eq!(e.url, None);
}

#[test]
fn a_google_description_gives_the_event_page_and_loses_its_boilerplate() {
    let description = concat!(
        "Agenda:\\n- the card\\n\\n\\n\\n- the chip<br>Thanks &amp; see you\\n\\n",
        "-::~:~::~:~:~:~:~:~::~:~::-\\n",
        "Join with Google Meet: https://meet.google.com/abc-defg-hij\\n",
        "View your event at https://calendar.google.com/calendar/event?action=VIEW&eid=abc123\\n",
        "-::~:~::~:~:~:~:~:~::~:~::-"
    );
    let text = feed(&event(&format!(
        "UID:1\nSUMMARY:Review\nDTSTART:20261224T140000Z\nDESCRIPTION:{description}"
    )));
    let e = &ics::parse(&text).unwrap().events[0];
    assert_eq!(
        e.meeting.as_deref(),
        Some("https://meet.google.com/abc-defg-hij")
    );
    assert_eq!(
        e.url.as_deref(),
        Some("https://calendar.google.com/calendar/event?action=VIEW&eid=abc123")
    );
    assert_eq!(
        e.description.as_deref(),
        Some("Agenda:\n- the card\n\n- the chip\nThanks & see you")
    );
}

#[test]
fn a_description_is_cut_and_nothing_but_breaks_is_none() {
    let long = "word ".repeat(400);
    let d = links::description(&long).unwrap();
    assert!(d.chars().count() <= links::MAX_DESCRIPTION_CHARS);
    assert!(d.ends_with('…'));
    assert_eq!(links::description("\n \n<br>\u{7}\n"), None);
    // Control characters other than line breaks are spaces.
    assert_eq!(
        links::description("a\u{1b}[31mb").as_deref(),
        Some("a [31mb")
    );
    // A `<…>` that is not a known tag stays.
    assert_eq!(
        links::description("see <https://e.org/x> <script>").as_deref(),
        Some("see <https://e.org/x> <script>")
    );
}

#[tokio::test]
async fn the_part_carries_the_links_and_the_lock_view_never_does() {
    let fetcher = Arc::new(FakeFetcher::default());
    let body = event(concat!(
        "UID:m\nSUMMARY:Standup\nDTSTART:20261224T140000Z\nDTEND:20261224T143000Z\n",
        "LOCATION:Room 2\nURL:https://calendar.example.com/e/1\n",
        "DESCRIPTION:Notes for https://zoom.us/j/123456"
    ));
    fetcher
        .feeds
        .lock()
        .unwrap()
        .insert(URL.into(), Ok(feed(&body)));
    let r = rig_with(
        Store::open_in_memory().unwrap(),
        Arc::new(FakeSecrets::default()),
        fetcher,
    );
    let part = r.service.add(URL).await.unwrap();
    let e = &part["days"][0]["events"][0];
    assert_eq!(e["meeting"], "https://zoom.us/j/123456");
    assert_eq!(e["url"], "https://calendar.example.com/e/1");
    assert_eq!(e["description"], "Notes for https://zoom.us/j/123456");
    for level in [LockAgenda::Busy, LockAgenda::Titles] {
        let text = r.service.lock_view(level).await.to_string();
        for private in ["zoom", "calendar.example", "Notes"] {
            assert!(!text.contains(private), "{private} in {text}");
        }
    }
}

/// A hostile feed's text cannot make reading it slow: '<' with no '>'
/// (each once rescanned the rest) and an address of trailing ')' (each
/// once recounted the address). Quadratic, these took hours.
#[test]
fn hostile_descriptions_and_locations_are_quick() {
    let started = std::time::Instant::now();
    let angles = "<".repeat(2_000_000);
    assert!(links::description(&angles).is_some());
    let tags = "<x".repeat(500_000) + ">";
    assert!(links::description(&tags).is_some());
    let parens = format!("https://zoom.us/j/1{}", ")".repeat(2_000_000));
    assert_eq!(links::meeting_in(&parens), None);
    let text = feed(&event(&format!(
        "UID:1\nSUMMARY:x\nDTSTART:20261224T140000Z\nLOCATION:{parens}\nDESCRIPTION:{angles}"
    )));
    assert!(ics::parse(&text).is_ok());
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}
