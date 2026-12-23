//! Focused time per project (#247): how long each project's workspace had
//! focus while someone was at the keyboard, by local day, for `strata
//! project time` and the hover peek.
//!
//! - **Which project.** The one on the focused workspace, as the status
//!   line shows it (`hyprland.activeProject`): [`ProjectService`] tells
//!   [`FocusTime::focus`] whenever it publishes. A workspace no project owns
//!   counts as no project (stored as project 0). While Hyprland is away
//!   nothing counts.
//! - **Deleted projects.** SQLite may give a deleted project's id to a new
//!   one, so a deleted project's rows move to a negative id of their own
//!   (a trigger in migration 0036), keeping its name; they show with
//!   `project: null`. The old Home, deleted when the home directory moves,
//!   hands its time to the new Home first ([`merge`]).
//! - **Idle.** Hyprland's `ext_idle_notifier_v1` input-only notification
//!   ([`idle`](super::idle)) says when there has been no input for
//!   [`IDLE_AFTER_MS`]. Idle inhibitors are ignored: a video playing with
//!   nobody at the keyboard is idle. Those last minutes were idle too, so
//!   the time written for them is taken back.
//! - **Locked.** The lock stops the clock at once (logind's `LockedHint`).
//! - **Pieces.** Time is written in pieces of at most a minute (every focus
//!   change, idle, lock, and a tick each [`TICK_MS`]), each to the local day
//!   it ends on. A crash loses at most a minute; at midnight up to a minute
//!   lands on the wrong day. A gap longer than [`MAX_GAP_MS`] between pieces
//!   (a suspend the daemon never heard of, a clock change) counts nothing.
//!
//! [`ProjectService`]: super::ProjectService

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::mpsc;

use crate::state::StateHub;
use crate::store::Store;

/// No input for this long is idle; the time since the last input is then
/// taken back. Below `idle.lockAfter` (3 minutes by default), or it would
/// never come before the lock.
pub const IDLE_AFTER_MS: i64 = 2 * 60 * 1000;
/// How often the running stretch is written.
pub const TICK_MS: i64 = 60 * 1000;
/// A longer gap between pieces is not counted: the daemon was asleep.
pub const MAX_GAP_MS: i64 = 2 * TICK_MS + 30 * 1000;

/// What has focus: a project (its id and name), or `project: None` for a
/// workspace no project owns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub project: Option<i64>,
    pub name: Option<String>,
}

/// A piece written lately, which an idle may take back.
#[derive(Debug, Clone)]
struct Piece {
    target: Target,
    start: i64,
    end: i64,
}

#[derive(Default)]
struct State {
    focus: Option<Target>,
    idle: bool,
    locked: bool,
    /// Counted up to here; `Some` exactly while counting.
    last: Option<i64>,
    /// Pieces that ended within the last [`IDLE_AFTER_MS`].
    recent: Vec<Piece>,
}

impl State {
    fn counting(&self) -> bool {
        self.focus.is_some() && !self.idle && !self.locked
    }
}

/// One project's time.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    /// `null`: time on a workspace no project owns.
    pub project: Option<i64>,
    pub project_name: Option<String>,
    pub seconds: i64,
    /// Local day (YYYY-MM-DD) -> seconds, for days with any.
    pub days: BTreeMap<String, i64>,
}

/// What `project.time` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// The first day counted (local time, YYYY-MM-DD): this week's Monday
    /// unless asked otherwise.
    pub since: String,
    /// Every day from `since` to today, in order.
    pub dates: Vec<String>,
    pub seconds: i64,
    /// Most time first.
    pub projects: Vec<Share>,
}

pub struct FocusTime {
    store: Store,
    hub: Arc<StateHub>,
    state: Mutex<State>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now_ms() -> i64 {
    crate::agents::now_ms()
}

/// Adds `ms` (negative to take time back, never below 0) to the target's
/// row for the day `at` is in.
fn add(conn: &Connection, target: &Target, at: i64, ms: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO project_time (project, day, project_name, ms)
         VALUES (?1, date(?2 / 1000, 'unixepoch', 'localtime'), ?3, max(0, ?4))
         ON CONFLICT (project, day) DO UPDATE SET
             project_name = coalesce(excluded.project_name, project_name),
             ms = max(0, ms + ?4)",
        params![target.project.unwrap_or(0), at, target.name, ms],
    )?;
    Ok(())
}

impl FocusTime {
    pub fn new(store: Store, hub: Arc<StateHub>) -> Arc<Self> {
        let time = Arc::new(Self {
            store,
            hub,
            state: Mutex::new(State::default()),
        });
        time.publish(now_ms());
        time
    }

    /// What has focus now: `None` while Hyprland is away.
    pub fn focus(&self, focus: Option<Target>, now: i64) {
        self.update(now, |s| {
            if s.focus == focus {
                return false;
            }
            s.focus = focus;
            true
        });
    }

    /// What has focus, as last told.
    #[cfg(test)]
    pub fn focused(&self) -> Option<Target> {
        lock(&self.state).focus.clone()
    }

    /// Hyprland says there has been no input for [`IDLE_AFTER_MS`]
    /// (`true`), or there is input again.
    pub fn set_idle(&self, idle: bool, now: i64) {
        self.update(now, |s| {
            if s.idle == idle {
                return false;
            }
            s.idle = idle;
            true
        });
    }

    pub fn set_locked(&self, locked: bool, now: i64) {
        self.update(now, |s| {
            if s.locked == locked {
                return false;
            }
            s.locked = locked;
            true
        });
    }

    /// Writes the running stretch so far.
    pub fn tick(&self, now: i64) {
        self.update(now, |_| true);
    }

    /// Settles the stretch up to `now`, applies `change`, and starts or
    /// stops the clock to match. `change` returns whether anything changed.
    fn update(&self, now: i64, change: impl FnOnce(&mut State) -> bool) {
        let mut s = lock(&self.state);
        let was_idle = s.idle;
        self.settle(&mut s, now);
        if !change(&mut s) {
            return;
        }
        if s.idle && !was_idle {
            self.take_back(&mut s, now);
        }
        s.last = s.counting().then_some(now);
        s.recent.retain(|p| p.end > now - IDLE_AFTER_MS);
        drop(s);
        self.publish(now);
    }

    /// Writes the time since `last`, if counting and the gap is plausible.
    fn settle(&self, s: &mut State, now: i64) {
        let (Some(last), Some(target)) = (s.last, s.focus.clone()) else {
            return;
        };
        s.last = Some(now);
        let gap = now - last;
        if gap <= 0 {
            return;
        }
        if gap > MAX_GAP_MS {
            tracing::debug!("project time: {gap} ms without a tick, not counted");
            return;
        }
        if let Err(err) = add(&self.store.conn(), &target, now, gap) {
            tracing::warn!("cannot record project time: {err}");
            return;
        }
        s.recent.push(Piece {
            target,
            start: last,
            end: now,
        });
    }

    /// Takes back what was written for the idle minutes before `now`.
    fn take_back(&self, s: &mut State, now: i64) {
        let cutoff = now - IDLE_AFTER_MS;
        let conn = self.store.conn();
        for p in s.recent.drain(..) {
            let back = p.end - p.start.max(cutoff);
            if back > 0 {
                if let Err(err) = add(&conn, &p.target, p.end, -back) {
                    tracing::warn!("cannot take back idle project time: {err}");
                }
            }
        }
    }

    /// The `projectTime` part: today's seconds by project id.
    fn publish(&self, now: i64) {
        match self.today(now) {
            Ok(part) => self.hub.set("projectTime", part),
            Err(err) => tracing::warn!("cannot read today's project time: {err}"),
        }
    }

    fn today(&self, now: i64) -> rusqlite::Result<Value> {
        let conn = self.store.conn();
        let day: String = conn.query_row(
            "SELECT date(?1 / 1000, 'unixepoch', 'localtime')",
            [now],
            |r| r.get(0),
        )?;
        let mut stmt =
            conn.prepare("SELECT project, ms FROM project_time WHERE day = ?1 AND project != 0")?;
        let seconds = stmt
            .query_map([&day], |r| {
                Ok((
                    r.get::<_, i64>(0)?.to_string(),
                    Value::from(r.get::<_, i64>(1)? / 1000),
                ))
            })?
            .collect::<rusqlite::Result<serde_json::Map<_, _>>>()?;
        Ok(json!({ "day": day, "seconds": seconds }))
    }

    /// Focused time from `since` (YYYY-MM-DD, local time; default this
    /// week's Monday) up to now, by project and day.
    pub fn summary(&self, now: i64, since: Option<&str>) -> Result<Summary, RpcError> {
        if let Some(day) = since {
            let real = || -> rusqlite::Result<bool> {
                self.store
                    .conn()
                    .query_row("SELECT date(?1) = ?1", [day], |r| {
                        r.get::<_, Option<bool>>(0)
                    })
                    .map(|v| v == Some(true))
            };
            if !is_date(day) || !real().unwrap_or(false) {
                return Err(RpcError::invalid_params(format!(
                    "since must be a date, YYYY-MM-DD: {day}"
                )));
            }
        }
        // The running stretch, so the answer is up to the second.
        self.tick(now);
        self.query(now, since)
            .map_err(|e| RpcError::internal(format!("cannot sum project time: {e}")))
    }

    fn query(&self, now: i64, since: Option<&str>) -> rusqlite::Result<Summary> {
        let conn = self.store.conn();
        let monday: String = conn.query_row(
            "SELECT date(?1 / 1000, 'unixepoch', 'localtime', '-6 days', 'weekday 1')",
            [now],
            |r| r.get(0),
        )?;
        let since = since.map_or_else(|| monday.clone(), str::to_owned);
        // `dates` starts no earlier than the first day anything was
        // recorded (or this week's Monday, if that is earlier), so a far-off
        // `since` lists no empty years of days.
        let first: String = conn.query_row(
            "SELECT max(?1, min(coalesce((SELECT min(day) FROM project_time), ?2), ?2))",
            [&since, &monday],
            |r| r.get(0),
        )?;
        let mut stmt = conn.prepare(
            "WITH RECURSIVE d(day) AS (
                 SELECT ?1 WHERE ?1 <= date(?2 / 1000, 'unixepoch', 'localtime')
                 UNION ALL
                 SELECT date(day, '+1 day') FROM d
                 WHERE day < date(?2 / 1000, 'unixepoch', 'localtime')
             )
             SELECT day FROM d",
        )?;
        let dates = stmt
            .query_map(params![first, now], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        let mut stmt = conn.prepare(
            "SELECT project, day, project_name, ms FROM project_time
             WHERE day >= ?1 AND ms >= 1000 ORDER BY day",
        )?;
        let rows = stmt
            .query_map([&since], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // Project -> its share, and its milliseconds (summed before
        // rounding to seconds).
        let mut by_project: BTreeMap<i64, (Share, i64)> = BTreeMap::new();
        let mut total_ms = 0;
        for (project, day, name, ms) in rows {
            let (share, sum) = by_project.entry(project).or_insert_with(|| {
                let share = Share {
                    // 0 is no project; below 0, a deleted one.
                    project: (project > 0).then_some(project),
                    project_name: None,
                    seconds: 0,
                    days: BTreeMap::new(),
                };
                (share, 0)
            });
            // Days come in order: the latest name wins.
            if name.is_some() {
                share.project_name = name;
            }
            share.days.insert(day, ms / 1000);
            *sum += ms;
            total_ms += ms;
        }
        let mut projects: Vec<Share> = by_project
            .into_values()
            .map(|(share, ms)| Share {
                seconds: ms / 1000,
                ..share
            })
            .collect();
        projects.sort_by(|a, b| {
            b.seconds
                .cmp(&a.seconds)
                .then(a.project.is_none().cmp(&b.project.is_none()))
                .then(a.project.cmp(&b.project))
        });
        Ok(Summary {
            since,
            dates,
            seconds: total_ms / 1000,
            projects,
        })
    }

    /// The lock state, as a logind sink.
    pub fn lock_sink(self: &Arc<Self>) -> crate::logind::LockSink {
        let time = self.clone();
        Box::new(move |locked| time.set_locked(locked, now_ms()))
    }

    /// Ticks, and follows the idle notifications, for the daemon's
    /// lifetime. Without them ([`idle`](super::idle) cannot connect, or
    /// Hyprland has no input-only notifier) idle time counts until the lock.
    pub async fn run(self: Arc<Self>, mut idle: mpsc::UnboundedReceiver<bool>) {
        let mut tick = tokio::time::interval(Duration::from_millis(TICK_MS as u64));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut idle_open = true;
        loop {
            tokio::select! {
                _ = tick.tick() => self.tick(now_ms()),
                event = idle.recv(), if idle_open => match event {
                    Some(idle) => self.set_idle(idle, now_ms()),
                    None => {
                        idle_open = false;
                        self.set_idle(false, now_ms());
                    }
                },
            }
        }
    }
}

/// Hands project `from`'s time to project `into`, adding day by day, before
/// `from` is deleted (the old Home, by [`super::store::ensure_home`]).
pub fn merge(conn: &Connection, from: i64, into: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO project_time (project, day, project_name, ms)
         SELECT ?2, day, project_name, ms FROM project_time WHERE project = ?1
         ON CONFLICT (project, day) DO UPDATE SET ms = ms + excluded.ms",
        [from, into],
    )?;
    conn.execute("DELETE FROM project_time WHERE project = ?1", [from])?;
    Ok(())
}

/// YYYY-MM-DD, digits where they should be.
fn is_date(day: &str) -> bool {
    let b = day.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

#[cfg(test)]
mod tests;
