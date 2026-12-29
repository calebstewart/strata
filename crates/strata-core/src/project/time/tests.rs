//! Focused time, against an in-memory database and a made-up clock.

use std::sync::Arc;

use serde_json::Value;

use super::*;
use crate::state::StateHub;
use crate::store::projects::merge_time;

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

#[test]
fn a_far_off_since_lists_days_only_from_the_first_recorded() {
    let f = f();
    let t = noon(&f);
    // Nothing recorded: from this week's Monday, not from year 1.
    let s = f.time.summary(t, Some("0001-01-01")).unwrap();
    assert_eq!(s.since, "0001-01-01");
    let monday = f.time.summary(t, None).unwrap().since;
    assert_eq!(s.dates.first(), Some(&monday));
    assert!(s.dates.len() <= 7);
    // Time recorded 20 days ago: the days start there.
    let day = 24 * 60 * MIN;
    f.time.focus(project(1, "strata"), t - 20 * day);
    f.time.tick(t - 20 * day + MIN);
    f.time.focus(None, t - 20 * day + MIN);
    let s = f.time.summary(t, Some("0001-01-01")).unwrap();
    assert_eq!(s.dates.len(), 21);
    assert_eq!(s.seconds, 60);
}

#[test]
fn a_deleted_projects_time_is_not_inherited_by_its_id() {
    let f = f();
    let t = noon(&f);
    let day = 24 * 60 * MIN;
    let old = super::super::store::upsert(&f.store.conn(), "/src/old", "old").unwrap();
    let other = super::super::store::upsert(&f.store.conn(), "/src/other", "other").unwrap();
    for (at, target) in [(t - day, &old), (t, &old), (t + MIN, &other)] {
        f.time.focus(project(target.id, &target.name), at);
        f.time.tick(at + MIN);
        f.time.focus(None, at + MIN);
    }
    f.store
        .conn()
        .execute("DELETE FROM projects WHERE id = ?1", [old.id])
        .unwrap();
    // Every row of the deleted project moved to one id, below 0.
    let ids: Vec<i64> = f
        .store
        .conn()
        .prepare("SELECT DISTINCT project FROM project_time WHERE project_name = 'old'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(ids, vec![-1]);
    // A new project with the old id starts from nothing.
    let new = super::super::store::upsert(&f.store.conn(), "/src/new", "new").unwrap();
    assert_eq!(seconds(&f, new.id, t), 0);
    let s = f.time.summary(t + 3 * MIN, Some("2000-01-01")).unwrap();
    let rows: Vec<_> = s
        .projects
        .iter()
        .map(|p| (p.project, p.project_name.as_deref(), p.seconds))
        .collect();
    assert_eq!(
        rows,
        vec![
            (None, Some("old"), 120),
            (Some(other.id), Some("other"), 60)
        ]
    );
    // A second deletion gets an id of its own.
    f.store
        .conn()
        .execute("DELETE FROM projects WHERE id = ?1", [other.id])
        .unwrap();
    assert_eq!(seconds(&f, -2, t), 60);
    assert_eq!(seconds(&f, -1, t), 60);
}

#[test]
fn merge_adds_day_by_day() {
    let f = f();
    let t = noon(&f);
    f.time.focus(project(1, "Home"), t);
    f.time.tick(t + MIN);
    f.time.focus(project(2, "Home"), t + MIN);
    f.time.tick(t + 3 * MIN);
    f.time.focus(None, t + 3 * MIN);
    merge_time(&f.store.conn(), 1, 2).unwrap();
    assert_eq!(seconds(&f, 1, t), 0);
    assert_eq!(seconds(&f, 2, t), 180);
}

#[test]
fn an_idle_watcher_reconnecting_counts_nothing_while_still_away() {
    let f = f();
    let t = noon(&f);
    f.time.focus(project(1, "strata"), t);
    for m in 1..=3 {
        f.time.tick(t + m * MIN);
    }
    f.time.set_idle(true, t + 3 * MIN);
    assert_eq!(seconds(&f, 1, t), 60);
    // The connection goes, and is back ten minutes on: a new notification
    // starts from "there", and nobody is, so "idled" follows after the
    // timeout and takes those minutes back.
    f.time.set_idle(false, t + 13 * MIN);
    f.time.tick(t + 14 * MIN);
    f.time.set_idle(true, t + 15 * MIN);
    assert_eq!(seconds(&f, 1, t), 60);
}
