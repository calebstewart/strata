//! Focused time, against an in-memory database and a made-up clock.

use std::sync::Arc;

use serde_json::Value;

use super::*;
use crate::state::StateHub;

const S: i64 = 1000;
const MIN: i64 = 60 * S;

struct F {
    time: Arc<FocusTime>,
    hub: Arc<StateHub>,
    store: Store,
}

fn f() -> F {
    let store = Store::open_in_memory().unwrap();
    let hub = Arc::new(StateHub::new());
    F {
        time: FocusTime::new(store.clone(), hub.clone()),
        hub,
        store,
    }
}

fn project(id: i64, name: &str) -> Option<Target> {
    Some(Target {
        project: Some(id),
        name: Some(name.into()),
    })
}

fn nowhere() -> Option<Target> {
    Some(Target {
        project: None,
        name: None,
    })
}

/// Noon today, local time, in Unix milliseconds: far from midnight.
fn noon(f: &F) -> i64 {
    f.store
        .conn()
        .query_row(
            "SELECT CAST(strftime('%s', date('now', 'localtime') || ' 12:00:00', 'utc') AS INTEGER) * 1000",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

/// Seconds a project has on the day `at` is in.
fn seconds(f: &F, project: i64, at: i64) -> i64 {
    f.store
        .conn()
        .query_row(
            "SELECT coalesce(sum(ms), 0) / 1000 FROM project_time
             WHERE project = ?1 AND day = date(?2 / 1000, 'unixepoch', 'localtime')",
            [project, at],
            |r| r.get(0),
        )
        .unwrap()
}

fn part(f: &F) -> Value {
    f.hub.snapshot().to_json(None)["state"]["projectTime"].clone()
}

#[test]
fn counts_the_focused_project_until_focus_moves() {
    let f = f();
    let t = noon(&f);
    f.time.focus(project(1, "strata"), t);
    f.time.tick(t + 30 * S);
    f.time.focus(project(2, "site"), t + 50 * S);
    f.time.tick(t + 80 * S);
    assert_eq!(seconds(&f, 1, t), 50);
    assert_eq!(seconds(&f, 2, t), 30);
}

#[test]
fn nothing_counts_while_hyprland_is_away() {
    let f = f();
    let t = noon(&f);
    f.time.focus(project(1, "strata"), t);
    f.time.focus(None, t + 10 * S);
    f.time.tick(t + 50 * S);
    f.time.focus(project(1, "strata"), t + 60 * S);
    f.time.tick(t + 65 * S);
    assert_eq!(seconds(&f, 1, t), 15);
}

#[test]
fn the_lock_stops_the_clock_at_once() {
    let f = f();
    let t = noon(&f);
    f.time.focus(project(1, "strata"), t);
    f.time.set_locked(true, t + 40 * S);
    f.time.tick(t + 100 * S);
    f.time.focus(project(2, "site"), t + 110 * S);
    f.time.set_locked(false, t + 200 * S);
    f.time.tick(t + 230 * S);
    assert_eq!(seconds(&f, 1, t), 40);
    assert_eq!(seconds(&f, 2, t), 30);
}

#[test]
fn idle_takes_back_the_minutes_since_the_last_input() {
    let f = f();
    let t = noon(&f);
    f.time.focus(project(1, "strata"), t);
    for m in 1..=5 {
        f.time.tick(t + m * MIN);
    }
    // No input since t + 3 min.
    f.time.set_idle(true, t + 5 * MIN);
    assert_eq!(seconds(&f, 1, t), 180);
    f.time.tick(t + 6 * MIN);
    assert_eq!(seconds(&f, 1, t), 180);
    f.time.set_idle(false, t + 7 * MIN);
    f.time.tick(t + 7 * MIN + 30 * S);
    assert_eq!(seconds(&f, 1, t), 210);
}

#[test]
fn idle_takes_back_across_a_focus_change_but_not_before_it() {
    let f = f();
    let t = noon(&f);
    // The last input was at t; a window closing then moved focus at
    // t + 90 s without any.
    f.time.focus(project(2, "site"), t - 30 * S);
    f.time.focus(project(1, "strata"), t + 90 * S);
    f.time.set_idle(true, t + 120 * S);
    assert_eq!(seconds(&f, 2, t), 30);
    assert_eq!(seconds(&f, 1, t), 0);
}

#[test]
fn a_gap_with_no_tick_counts_nothing() {
    let f = f();
    let t = noon(&f);
    f.time.focus(project(1, "strata"), t);
    f.time.tick(t + MIN);
    // Asleep for an hour without a lock.
    f.time.tick(t + 61 * MIN);
    f.time.tick(t + 62 * MIN);
    assert_eq!(seconds(&f, 1, t), 120);
}

#[test]
fn summary_by_project_and_day() {
    let f = f();
    let t = noon(&f);
    let day = 24 * 60 * MIN;
    f.time.focus(project(1, "strata"), t - day);
    f.time.tick(t - day + MIN);
    f.time.focus(nowhere(), t - day + MIN);
    f.time.tick(t - day + MIN + 20 * S);
    f.time.focus(None, t - day + MIN + 20 * S);
    f.time.focus(project(2, "site"), t);
    f.time.tick(t + MIN);
    f.time.focus(project(1, "strata"), t + MIN);
    f.time.tick(t + 2 * MIN);
    f.time.focus(None, t + 2 * MIN);

    let since: String = f
        .store
        .conn()
        .query_row(
            "SELECT date(?1 / 1000, 'unixepoch', 'localtime', '-1 day')",
            [t],
            |r| r.get(0),
        )
        .unwrap();
    let today: String = f
        .store
        .conn()
        .query_row(
            "SELECT date(?1 / 1000, 'unixepoch', 'localtime')",
            [t],
            |r| r.get(0),
        )
        .unwrap();
    let s = f.time.summary(t + 3 * MIN, Some(&since)).unwrap();
    assert_eq!(s.since, since);
    assert_eq!(s.dates, vec![since.clone(), today.clone()]);
    assert_eq!(s.seconds, 200);
    let rows: Vec<_> = s
        .projects
        .iter()
        .map(|p| (p.project, p.project_name.as_deref(), p.seconds))
        .collect();
    assert_eq!(
        rows,
        vec![
            (Some(1), Some("strata"), 120),
            (Some(2), Some("site"), 60),
            (None, None, 20),
        ]
    );
    assert_eq!(
        s.projects[0].days,
        BTreeMap::from([(since.clone(), 60), (today.clone(), 60)])
    );

    // Today only leaves yesterday out.
    let s = f.time.summary(t + 3 * MIN, Some(&today)).unwrap();
    assert_eq!(s.seconds, 120);
    assert_eq!(s.dates, vec![today]);
}

#[test]
fn summary_defaults_to_this_weeks_monday() {
    let f = f();
    let t = noon(&f);
    let s = f.time.summary(t, None).unwrap();
    let (monday, weekday): (String, i64) = f
        .store
        .conn()
        .query_row(
            "SELECT date(?1 / 1000, 'unixepoch', 'localtime', '-6 days', 'weekday 1'),
                    CAST(strftime('%w', ?1 / 1000, 'unixepoch', 'localtime') AS INTEGER)",
            [t],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(s.since, monday);
    // Monday is 1; Sunday (0) is the week's seventh day.
    let days = if weekday == 0 { 7 } else { weekday };
    assert_eq!(s.dates.len() as i64, days);
    assert!(s.projects.is_empty());
}

#[test]
fn summary_counts_the_running_stretch() {
    let f = f();
    let t = noon(&f);
    f.time.focus(project(1, "strata"), t);
    let s = f.time.summary(t + 42 * S, None).unwrap();
    assert_eq!(s.seconds, 42);
}

#[test]
fn since_must_be_a_real_date() {
    let f = f();
    for bad in [
        "2026-12",
        "yesterday",
        "2026-13-45",
        "2026-02-30",
        "26-12-21xx",
    ] {
        assert!(f.time.summary(noon(&f), Some(bad)).is_err(), "{bad}");
    }
    assert!(f.time.summary(noon(&f), Some("2026-02-28")).is_ok());
}

#[test]
fn the_part_has_todays_seconds_by_project() {
    let f = f();
    let t = noon(&f);
    f.time.focus(project(7, "strata"), t);
    f.time.tick(t + 90 * S);
    f.time.focus(nowhere(), t + 90 * S);
    f.time.tick(t + 100 * S);
    let p = part(&f);
    assert_eq!(p["seconds"], serde_json::json!({ "7": 90 }));
    assert!(p["day"].is_string());
}
