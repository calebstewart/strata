use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use jiff::civil::{date, Date};
use jiff::tz::TimeZone;
use serde_json::Value;

use super::hyprsunset::{Reply, Sunset};
use super::location::{canonical, lookup};
use super::schedule::{End, Held, Schedule, Switch};
use super::sun::{self, Day, Place};
use super::{NightLight, Parts, PART};
use crate::config::{NightLightConfig, ScheduleConfig};
use crate::state::StateHub;
use crate::store::Store;

const LONDON: Place = Place {
    latitude: 51.5072,
    longitude: -0.1276,
};
const NEW_YORK: Place = Place {
    latitude: 40.7128,
    longitude: -74.0060,
};
const TROMSO: Place = Place {
    latitude: 69.6492,
    longitude: 18.9553,
};

fn london_tz() -> TimeZone {
    TimeZone::posix("GMT0BST,M3.5.0/1,M10.5.0").unwrap()
}

fn new_york_tz() -> TimeZone {
    TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap()
}

/// `d` at `h:m` local time, in unix ms.
fn at(tz: &TimeZone, d: Date, h: i8, m: i8) -> i64 {
    d.at(h, m, 0, 0)
        .to_zoned(tz.clone())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

/// Local "HH:MM" of `ms`.
fn hm(tz: &TimeZone, ms: i64) -> String {
    let z = jiff::Timestamp::from_millisecond(ms)
        .unwrap()
        .to_zoned(tz.clone());
    format!("{:02}:{:02}", z.hour(), z.minute())
}

fn minutes_apart(a: i64, b: i64) -> i64 {
    (a - b).abs() / 60_000
}

// ---- The sun ----

#[test]
fn sun_times_match_the_almanac() {
    // London, 2026-12-22: sunrise 08:04, sunset 15:54 (GMT).
    let tz = london_tz();
    let d = date(2026, 12, 22);
    let Day::Normal { rise, set } = sun::day(d, LONDON) else {
        panic!("the sun rises in London");
    };
    assert!(
        minutes_apart(rise, at(&tz, d, 8, 4)) <= 3,
        "{}",
        hm(&tz, rise)
    );
    assert!(
        minutes_apart(set, at(&tz, d, 15, 54)) <= 3,
        "{}",
        hm(&tz, set)
    );

    // New York, 2026-06-21: sunrise 05:25, sunset 20:31 (EDT).
    let tz = new_york_tz();
    let d = date(2026, 6, 21);
    let Day::Normal { rise, set } = sun::day(d, NEW_YORK) else {
        panic!("the sun rises in New York");
    };
    assert!(
        minutes_apart(rise, at(&tz, d, 5, 25)) <= 3,
        "{}",
        hm(&tz, rise)
    );
    assert!(
        minutes_apart(set, at(&tz, d, 20, 31)) <= 3,
        "{}",
        hm(&tz, set)
    );
}

#[test]
fn the_polar_night_and_the_midnight_sun() {
    assert_eq!(sun::day(date(2026, 12, 21), TROMSO), Day::Dark);
    assert_eq!(sun::day(date(2026, 6, 21), TROMSO), Day::Light);
}

// ---- The time zone's city ----

const TABLE: &str = "# tzdb timezone descriptions\n\
#codes\tcoordinates\tTZ\tcomments\n\
GB,GG,IM,JE\t+513030-0000731\tEurope/London\n\
US\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\n\
AU\t-3352+15113\tAustralia/Sydney\tNew South Wales (most areas)\n";

#[test]
fn a_zone_is_found_in_the_table() {
    let london = lookup(TABLE, "Europe/London").unwrap();
    assert!((london.latitude - 51.508).abs() < 0.01);
    assert!((london.longitude + 0.125).abs() < 0.01);
    let sydney = lookup(TABLE, "Australia/Sydney").unwrap();
    assert!((sydney.latitude + 33.867).abs() < 0.01);
    assert!((sydney.longitude - 151.217).abs() < 0.01);
    assert_eq!(lookup(TABLE, "UTC"), None);
    assert_eq!(lookup(TABLE, "Europe"), None);
    // A broken line is skipped, not a panic.
    for broken in [
        "XX\t\tBad/Empty",
        "XX\t+\tBad/Sign",
        "XX\té+1-1\tBad/Accent",
        "XX\t+51-0\tBad/Short",
    ] {
        let name = broken.rsplit('\t').next().unwrap();
        assert_eq!(lookup(broken, name), None, "{broken}");
    }
}

#[test]
fn a_link_name_finds_its_zone() {
    let links = "# version 2026a\nZ America/New_York -4:56:2 - LMT 1883 N 18 17u\n\
L America/New_York US/Eastern\n\
L Asia/Kolkata Asia/Calcutta\n\
L Etc/GMT GMT\n";
    assert_eq!(canonical(links, "US/Eastern"), "America/New_York");
    assert_eq!(canonical(links, "Asia/Calcutta"), "Asia/Kolkata");
    assert_eq!(canonical(links, "Europe/London"), "Europe/London");
    // A zone named like a link's target is not followed backwards.
    assert_eq!(canonical(links, "America/New_York"), "America/New_York");
    assert_eq!(canonical("", "US/Eastern"), "US/Eastern");
}

// ---- The schedule's ends ----

#[test]
fn ends_parse() {
    assert_eq!(End::parse("sunset"), Ok(End::Sunset));
    assert_eq!(End::parse("sunrise"), Ok(End::Sunrise));
    assert_eq!(
        End::parse("21:00"),
        Ok(End::At {
            hour: 21,
            minute: 0
        })
    );
    assert_eq!(End::parse("7:05"), Ok(End::At { hour: 7, minute: 5 }));
    for bad in [
        "24:00", "21:60", "21", "21:0", "dusk", "", "-1:00", "21:00:00",
    ] {
        assert!(End::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_sun_end_needs_a_place() {
    assert!(Schedule::new(End::Sunset, End::Sunrise, None).is_err());
    assert!(Schedule::new(
        End::Sunset,
        End::At {
            hour: 6,
            minute: 30
        },
        None
    )
    .is_err());
    assert!(Schedule::new(
        End::At {
            hour: 21,
            minute: 0
        },
        End::At { hour: 7, minute: 0 },
        None
    )
    .is_ok());
    let same = End::At { hour: 7, minute: 0 };
    assert!(Schedule::new(same, same, None).is_err());
}

// ---- Windows ----

fn times(from: (i8, i8), to: (i8, i8)) -> Schedule {
    Schedule::new(
        End::At {
            hour: from.0,
            minute: from.1,
        },
        End::At {
            hour: to.0,
            minute: to.1,
        },
        None,
    )
    .unwrap()
}

#[test]
fn fixed_times_across_midnight() {
    let tz = london_tz();
    let s = times((21, 0), (7, 0));
    let d = date(2026, 12, 22);
    assert!(!s.tinted(at(&tz, d, 12, 0), &tz));
    assert!(!s.tinted(at(&tz, d, 20, 59), &tz));
    assert!(s.tinted(at(&tz, d, 21, 0), &tz));
    assert!(s.tinted(at(&tz, d, 23, 30), &tz));
    assert!(s.tinted(at(&tz, d, 6, 59), &tz));
    assert!(!s.tinted(at(&tz, d, 7, 0), &tz));

    assert_eq!(
        s.next_change(at(&tz, d, 12, 0), &tz),
        Some(at(&tz, d, 21, 0))
    );
    let tomorrow = d.tomorrow().unwrap();
    assert_eq!(
        s.next_change(at(&tz, d, 22, 0), &tz),
        Some(at(&tz, tomorrow, 7, 0))
    );
    assert_eq!(s.next_change(at(&tz, d, 3, 0), &tz), Some(at(&tz, d, 7, 0)));
}

#[test]
fn fixed_times_within_a_day() {
    let tz = london_tz();
    // An afternoon nap's worth: 13:00 to 15:00.
    let s = times((13, 0), (15, 0));
    let d = date(2026, 12, 22);
    assert!(s.tinted(at(&tz, d, 14, 0), &tz));
    assert!(!s.tinted(at(&tz, d, 16, 0), &tz));
    assert_eq!(
        s.next_change(at(&tz, d, 16, 0), &tz),
        Some(at(&tz, d.tomorrow().unwrap(), 13, 0))
    );
}

#[test]
fn fixed_times_keep_local_time_over_a_clock_change() {
    // New York's clocks go back at 02:00 on 2026-11-01: 21:00 is 21:00
    // local on both sides of it.
    let tz = new_york_tz();
    let s = times((21, 0), (7, 0));
    let before = date(2026, 10, 31);
    let after = date(2026, 11, 1);
    assert_eq!(
        s.next_change(at(&tz, before, 22, 0), &tz),
        Some(at(&tz, after, 7, 0))
    );
    assert_eq!(
        hm(&tz, s.next_change(at(&tz, after, 12, 0), &tz).unwrap()),
        "21:00"
    );
}

#[test]
fn sunset_to_sunrise() {
    let tz = london_tz();
    let s = Schedule::new(End::Sunset, End::Sunrise, Some(LONDON)).unwrap();
    let d = date(2026, 12, 22);
    assert!(!s.tinted(at(&tz, d, 12, 0), &tz));
    assert!(s.tinted(at(&tz, d, 17, 0), &tz));
    assert!(s.tinted(at(&tz, d, 7, 0), &tz));
    let next = s.next_change(at(&tz, d, 12, 0), &tz).unwrap();
    assert!(
        minutes_apart(next, at(&tz, d, 15, 54)) <= 3,
        "{}",
        hm(&tz, next)
    );
    let next = s.next_change(at(&tz, d, 20, 0), &tz).unwrap();
    let tomorrow = d.tomorrow().unwrap();
    assert!(
        minutes_apart(next, at(&tz, tomorrow, 8, 5)) <= 3,
        "{}",
        hm(&tz, next)
    );
}

#[test]
fn sunset_to_a_fixed_time() {
    let tz = london_tz();
    let s = Schedule::new(
        End::Sunset,
        End::At {
            hour: 6,
            minute: 30,
        },
        Some(LONDON),
    )
    .unwrap();
    let d = date(2026, 12, 22);
    assert!(s.tinted(at(&tz, d, 6, 0), &tz));
    assert!(!s.tinted(at(&tz, d, 6, 30), &tz));
    assert_eq!(
        s.next_change(at(&tz, d, 3, 0), &tz),
        Some(at(&tz, d, 6, 30))
    );
}

#[test]
fn polar_days() {
    let tz = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
    let s = Schedule::new(End::Sunset, End::Sunrise, Some(TROMSO)).unwrap();
    // Polar night: tinted all day, and no end in sight.
    let winter = date(2026, 12, 21);
    assert!(s.tinted(at(&tz, winter, 12, 0), &tz));
    assert_eq!(s.next_change(at(&tz, winter, 12, 0), &tz), None);
    // Midnight sun: never tinted.
    let summer = date(2026, 6, 21);
    assert!(!s.tinted(at(&tz, summer, 0, 0), &tz));
    assert!(!s.tinted(at(&tz, summer, 12, 0), &tz));
    assert_eq!(s.next_change(at(&tz, summer, 12, 0), &tz), None);
}

#[test]
fn sun_times_fall_on_the_local_day_in_a_zone_far_from_its_longitude() {
    // Kiritimati keeps UTC+14 at 157°W: its sunset is a day off the sun's
    // own reckoning.
    let tz = TimeZone::posix("<+14>-14").unwrap();
    let kiritimati = Place {
        latitude: 1.87,
        longitude: -157.4,
    };
    let s = Schedule::new(
        End::Sunset,
        End::At { hour: 7, minute: 0 },
        Some(kiritimati),
    )
    .unwrap();
    let d = date(2026, 12, 22);
    assert!(!s.tinted(at(&tz, d, 12, 0), &tz));
    assert!(s.tinted(at(&tz, d, 22, 0), &tz));
    let sunset = s.next_change(at(&tz, d, 12, 0), &tz).unwrap();
    // Near the equator, a little after 18:00 local.
    let local = hm(&tz, sunset);
    assert!(
        local.as_str() > "17:30" && local.as_str() < "19:30",
        "{local}"
    );
    assert!(sunset < at(&tz, d.tomorrow().unwrap(), 0, 0));
}

#[test]
fn a_fixed_start_and_the_polar_sun() {
    let tz = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
    let s = Schedule::new(
        End::At {
            hour: 21,
            minute: 0,
        },
        End::Sunrise,
        Some(TROMSO),
    )
    .unwrap();
    // No sunrise to wait for: the tint carries on, as with a sunset start.
    let winter = date(2026, 12, 21);
    assert!(s.tinted(at(&tz, winter, 12, 0), &tz));
    assert_eq!(s.next_change(at(&tz, winter, 12, 0), &tz), None);
    // The sun is up all night: nothing to tint from 21:00.
    let summer = date(2026, 6, 21);
    assert!(!s.tinted(at(&tz, summer, 22, 0), &tz));
    assert!(!s.tinted(at(&tz, summer, 3, 0), &tz));
}

// ---- The switch ----

#[test]
fn a_plain_switch_without_a_schedule() {
    let tz = london_tz();
    let now = at(&tz, date(2026, 12, 22), 12, 0);
    let off = Switch::default();
    assert!(!off.on(None, now, &tz));
    let on = off.set(true, None, now, &tz);
    assert!(on.on(None, now, &tz));
    assert_eq!(on.next(None, now, &tz), None);
    assert_eq!(on.held, None);
}

#[test]
fn off_at_night_holds_until_the_morning_then_on_at_the_next_evening() {
    let tz = london_tz();
    let s = times((21, 0), (7, 0));
    let d = date(2026, 12, 22);
    let tomorrow = d.tomorrow().unwrap();
    let ten = at(&tz, d, 22, 0);

    let switch = Switch::default().set(false, Some(&s), ten, &tz);
    assert_eq!(
        switch.held,
        Some(Held {
            on: false,
            until: Some(at(&tz, tomorrow, 7, 0))
        })
    );
    assert!(!switch.on(Some(&s), ten, &tz));
    // It next changes at tomorrow's 21:00: the hold ends at 07:00, when the
    // schedule turns it off anyway.
    assert_eq!(
        switch.next(Some(&s), ten, &tz),
        Some(at(&tz, tomorrow, 21, 0))
    );

    let mut later = switch;
    later.expire(at(&tz, tomorrow, 7, 0));
    assert_eq!(later.held, None);
    assert!(!later.on(Some(&s), at(&tz, tomorrow, 12, 0), &tz));
    assert!(later.on(Some(&s), at(&tz, tomorrow, 21, 0), &tz));
}

#[test]
fn on_by_day_lasts_through_the_night() {
    let tz = london_tz();
    let s = times((21, 0), (7, 0));
    let d = date(2026, 12, 22);
    let two = at(&tz, d, 14, 0);
    let switch = Switch::default().set(true, Some(&s), two, &tz);
    assert!(switch.on(Some(&s), two, &tz));
    assert_eq!(
        switch.next(Some(&s), two, &tz),
        Some(at(&tz, d.tomorrow().unwrap(), 7, 0))
    );
}

#[test]
fn a_hold_with_no_change_in_sight_lasts_a_day() {
    let tz = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
    let s = Schedule::new(End::Sunset, End::Sunrise, Some(TROMSO)).unwrap();
    let noon = at(&tz, date(2026, 12, 21), 12, 0);
    let held = Switch::default().set(false, Some(&s), noon, &tz);
    assert_eq!(
        held.held,
        Some(Held {
            on: false,
            until: Some(noon + 24 * 60 * 60 * 1000)
        })
    );
    let mut later = held;
    later.expire(noon + 24 * 60 * 60 * 1000);
    assert_eq!(later.held, None);
    assert!(later.on(Some(&s), noon + 24 * 60 * 60 * 1000, &tz));
}

#[test]
fn turning_back_ends_the_hold() {
    let tz = london_tz();
    let s = times((21, 0), (7, 0));
    let ten = at(&tz, date(2026, 12, 22), 22, 0);
    let held = Switch::default().set(false, Some(&s), ten, &tz);
    let back = held.set(true, Some(&s), ten + 5 * 60_000, &tz);
    assert_eq!(back.held, None);
    assert!(back.on(Some(&s), ten + 5 * 60_000, &tz));
}

// ---- The service ----

/// hyprsunset: answers `identity get` with its state, takes `temperature`
/// and `identity`, and records every request but the probe. Down while
/// `down` is set.
#[derive(Clone, Default)]
struct FakeSunset {
    identity: Arc<AtomicBool>,
    down: Arc<AtomicBool>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl FakeSunset {
    fn up() -> Self {
        let fake = Self::default();
        fake.identity.store(true, Ordering::SeqCst);
        fake
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.requests.lock().unwrap())
    }
}

impl Sunset for FakeSunset {
    fn request(&self, line: String) -> Reply<'_> {
        let fake = self.clone();
        Box::pin(async move {
            if fake.down.load(Ordering::SeqCst) {
                return Err("hyprsunset is not running".into());
            }
            if line == "identity get" {
                return Ok(fake.identity.load(Ordering::SeqCst).to_string());
            }
            fake.requests.lock().unwrap().push(line.clone());
            if line == "identity" {
                fake.identity.store(true, Ordering::SeqCst);
            } else if line.starts_with("temperature ") {
                fake.identity.store(false, Ordering::SeqCst);
            }
            Ok("ok".into())
        })
    }
}

struct Rig {
    service: Arc<NightLight>,
    sunset: FakeSunset,
    hub: Arc<StateHub>,
    now: Arc<AtomicI64>,
}

impl Rig {
    fn part(&self) -> Value {
        self.hub.snapshot().parts[PART].clone()
    }

    fn at(&self, ms: i64) {
        self.now.store(ms, Ordering::SeqCst);
    }
}

fn rig(schedule: Option<(&str, &str)>, store: Option<Store>, now: i64) -> Rig {
    let sunset = FakeSunset::up();
    let hub = Arc::new(StateHub::new());
    let clock = Arc::new(AtomicI64::new(now));
    let config = NightLightConfig {
        enable: true,
        temperature: 3500,
        schedule: schedule.map(|(from, to)| ScheduleConfig {
            from: from.into(),
            to: to.into(),
        }),
        location: None,
    };
    let c = clock.clone();
    let service = NightLight::new(
        hub.clone(),
        &config,
        Parts {
            sunset: Box::new(sunset.clone()),
            clock: Arc::new(move || c.load(Ordering::SeqCst)),
            zone: Arc::new(london_tz),
            locate: Arc::new(|_| None),
            store,
        },
    );
    Rig {
        service,
        sunset,
        hub,
        now: clock,
    }
}

#[tokio::test]
async fn the_part_follows_the_schedule_and_tints_hyprsunset() {
    let tz = london_tz();
    let d = date(2026, 12, 22);
    let r = rig(Some(("21:00", "07:00")), None, at(&tz, d, 12, 0));
    r.service.look().await;
    let part = r.part();
    assert_eq!(part["available"], true);
    assert_eq!(part["on"], false);
    assert_eq!(part["scheduled"], true);
    assert_eq!(part["schedule"]["from"], "21:00");
    assert_eq!(part["next"], at(&tz, d, 21, 0));
    assert_eq!(part["nextIfToggled"], at(&tz, d.tomorrow().unwrap(), 7, 0));
    assert_eq!(part["temperature"], 3500);
    // Told once that it is untinted, then left alone.
    assert_eq!(r.sunset.take(), ["identity"]);
    r.service.look().await;
    assert!(r.sunset.take().is_empty());

    r.at(at(&tz, d, 21, 0));
    r.service.look().await;
    assert_eq!(r.part()["on"], true);
    assert_eq!(r.sunset.take(), ["temperature 3500"]);
}

#[tokio::test]
async fn set_holds_against_the_schedule() {
    let tz = london_tz();
    let d = date(2026, 12, 22);
    let r = rig(Some(("21:00", "07:00")), None, at(&tz, d, 22, 0));
    r.service.look().await;
    assert_eq!(r.part()["on"], true);
    r.sunset.take();

    let part = r.service.set(false).await.unwrap();
    assert_eq!(part["on"], false);
    assert_eq!(part["held"], true);
    assert_eq!(part["next"], at(&tz, d.tomorrow().unwrap(), 21, 0));
    assert_eq!(r.sunset.take(), ["identity"]);

    // Back on: the schedule again.
    let part = r.service.set(true).await.unwrap();
    assert_eq!(part["held"], false);
    assert_eq!(part["next"], at(&tz, d.tomorrow().unwrap(), 7, 0));
}

#[tokio::test]
async fn a_restarted_hyprsunset_is_tinted_again() {
    let r = rig(None, None, 0);
    r.service.set(true).await.unwrap();
    assert_eq!(r.sunset.take(), ["temperature 3500"]);

    r.sunset.down.store(true, Ordering::SeqCst);
    r.service.look().await;
    let part = r.part();
    assert_eq!(part["available"], false);
    assert_eq!(part["on"], true);
    assert_eq!(part["error"], "hyprsunset is not running");

    // It comes back untinted (started with --identity).
    r.sunset.identity.store(true, Ordering::SeqCst);
    r.sunset.down.store(false, Ordering::SeqCst);
    r.service.look().await;
    assert_eq!(r.part()["available"], true);
    assert_eq!(r.part()["error"], Value::Null);
    assert_eq!(r.sunset.take(), ["temperature 3500"]);
}

#[tokio::test]
async fn a_bad_schedule_is_a_plain_switch_with_an_error() {
    let r = rig(Some(("sunset", "sunrise")), None, 0);
    r.service.look().await;
    let part = r.part();
    assert_eq!(part["scheduled"], false);
    assert_eq!(part["next"], Value::Null);
    assert!(
        part["error"].as_str().unwrap().contains("location"),
        "{part}"
    );
}

#[tokio::test]
async fn the_switch_survives_a_restart() {
    let store = Store::open_in_memory().unwrap();
    let r = rig(None, Some(store.clone()), 0);
    r.service.set(true).await.unwrap();
    drop(r);
    let r = rig(None, Some(store), 0);
    r.service.look().await;
    assert_eq!(r.part()["on"], true);
}
