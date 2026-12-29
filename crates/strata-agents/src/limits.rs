//! Usage limits (#241): the account's limit windows, for the overlay's
//! Spend tile (the `limits` part), and what a limit does to an agent.
//!
//! The Agent SDK sends a `rate_limit_event` during hosted turns
//! ([`super::sdk::rate_limit`]): one window (the 5-hour one, the weekly
//! one, ...), how much of it is used, when it resets, and whether requests
//! are still allowed. The windows are the account's, not an agent's, so the
//! last report of each is kept here, in memory and in `usage_limits`
//! (migration `0028_usage_limits.sql`), and published:
//!
//! ```json
//! {"windows": [{"type": "five_hour", "status": "allowed_warning",
//!               "utilization": 0.86, "resetsAt": 1797650000000,
//!               "seenAt": 1797641000000, "stale": false}, ...],
//!  "limited": {"type": "five_hour", "resetsAt": 1797650000000}}
//! ```
//!
//! Only hosted sessions report them: with no hosted agent running, the
//! figures are as old as `seenAt`. A window past its reset is published
//! empty (`utilization: 0`, `stale: true`) until the next report.
//!
//! An agent whose turn fails on a limit (`Agent::limit`) is given the
//! window in force ([`Limits::binding`]), so it can be set to resume when
//! that window resets ([`RESUME_DELAY_MS`] after).

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::{json, Value};

use super::machine::Limit;
use super::sdk::RateLimit;
use strata_base::store::Store;

/// A resumed agent is prompted this long after its window resets, so the
/// prompt does not race the reset.
pub const RESUME_DELAY_MS: i64 = 60 * 1000;

/// How often a resume the host refuses is tried again (after 1, 2, 4 and
/// 8 minutes); then the agent waits for the user to set it again.
pub const MAX_RESUME_RETRIES: u32 = 4;

/// What strata sends an agent it resumes after a limit.
pub const RESUME_PROMPT: &str =
    "Continue where you left off. Your last turn was stopped by a usage limit.";

/// The windows that hold every model.
const ACCOUNT_WIDE: [&str; 2] = ["five_hour", "seven_day"];

/// The order windows are published in: the 5-hour and weekly ones first.
const ORDER: [&str; 5] = [
    "five_hour",
    "seven_day",
    "seven_day_opus",
    "seven_day_sonnet",
    "overage",
];

/// One window, as last reported.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    #[serde(rename = "type")]
    pub kind: String,
    pub status: String,
    pub utilization: Option<f64>,
    pub resets_at: Option<i64>,
    pub seen_at: i64,
    /// Past its reset since it was reported: shown empty.
    pub stale: bool,
}

impl Window {
    /// The window as it stands at `now`.
    fn at(&self, now: i64) -> Window {
        if self.resets_at.is_some_and(|at| at <= now) {
            return Window {
                status: "allowed".into(),
                utilization: Some(0.0),
                stale: true,
                ..self.clone()
            };
        }
        self.clone()
    }
}

/// "5-hour", "weekly": a window's name in prose.
pub fn window_name(kind: &str) -> &str {
    match kind {
        "five_hour" => "5-hour",
        "seven_day" => "weekly",
        "seven_day_opus" => "weekly Opus",
        "seven_day_sonnet" => "weekly Sonnet",
        "overage" => "extra usage",
        other => other,
    }
}

/// An agent's detail line while it is limited: "5-hour limit reached".
pub fn describe(limit: &Limit) -> String {
    match limit.kind.as_deref() {
        Some(kind) => format!("{} limit reached", window_name(kind)),
        None => "Usage limit reached".into(),
    }
}

pub struct Limits {
    store: Store,
    windows: Mutex<BTreeMap<String, Window>>,
}

impl Limits {
    pub fn new(store: Store) -> Self {
        let windows = load(&store.conn()).unwrap_or_else(|err| {
            tracing::warn!("cannot load usage limits: {err}");
            BTreeMap::new()
        });
        Self {
            store,
            windows: Mutex::new(windows),
        }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Window>> {
        self.windows.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Records a report.
    pub fn observe(&self, report: RateLimit, now: i64) {
        let window = Window {
            kind: report.kind,
            status: report.status,
            utilization: report.utilization,
            resets_at: report.resets_at,
            seen_at: now,
            stale: false,
        };
        if let Err(err) = save(&self.store.conn(), &window) {
            tracing::warn!("cannot save usage limit {}: {err}", window.kind);
        }
        self.lock().insert(window.kind.clone(), window);
    }

    /// The windows as they stand at `now`, in [`ORDER`].
    pub fn windows(&self, now: i64) -> Vec<Window> {
        let windows = self.lock();
        let mut out: Vec<Window> = windows.values().map(|w| w.at(now)).collect();
        let rank = |k: &str| ORDER.iter().position(|o| *o == k).unwrap_or(ORDER.len());
        out.sort_by(|a, b| (rank(&a.kind), &a.kind).cmp(&(rank(&b.kind), &b.kind)));
        out
    }

    /// The limit in force at `now` for every model: of the 5-hour and
    /// weekly windows that refuse requests, the one that resets last (with
    /// both, an agent waits for both). The per-model weekly windows
    /// (`seven_day_opus`, ...) and overage are left out: an agent on
    /// another model is not held by them, so they are only an agent's
    /// limit when its own session reported them.
    pub fn binding(&self, now: i64) -> Option<Limit> {
        self.windows(now)
            .into_iter()
            .filter(|w| w.status == "rejected" && ACCOUNT_WIDE.contains(&w.kind.as_str()))
            .max_by_key(|w| w.resets_at.unwrap_or(i64::MAX))
            .map(|w| Limit {
                kind: Some(w.kind),
                resets_at: w.resets_at,
            })
    }

    /// The `limits` part.
    pub fn part(&self, now: i64) -> Value {
        json!({
            "windows": self.windows(now),
            "limited": self.binding(now).map(|l| json!({
                "type": l.kind,
                "resetsAt": l.resets_at,
            })),
        })
    }
}

fn load(conn: &Connection) -> rusqlite::Result<BTreeMap<String, Window>> {
    let mut stmt =
        conn.prepare("SELECT kind, status, utilization, resets_at, seen_at FROM usage_limits")?;
    let rows = stmt.query_map([], |row| {
        Ok(Window {
            kind: row.get(0)?,
            status: row.get(1)?,
            utilization: row.get(2)?,
            resets_at: row.get(3)?,
            seen_at: row.get(4)?,
            stale: false,
        })
    })?;
    rows.map(|w| w.map(|w| (w.kind.clone(), w))).collect()
}

fn save(conn: &Connection, w: &Window) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO usage_limits (kind, status, utilization, resets_at, seen_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![w.kind, w.status, w.utilization, w.resets_at, w.seen_at],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(kind: &str, status: &str, utilization: f64, resets_at: i64) -> RateLimit {
        RateLimit {
            kind: kind.into(),
            status: status.into(),
            utilization: Some(utilization),
            resets_at: Some(resets_at),
        }
    }

    #[test]
    fn windows_are_kept_ordered_and_go_stale() {
        let store = Store::open_in_memory().unwrap();
        let limits = Limits::new(store.clone());
        limits.observe(report("seven_day", "allowed", 0.4, 5_000), 1);
        limits.observe(report("five_hour", "allowed", 0.2, 1_000), 2);
        limits.observe(report("five_hour", "allowed_warning", 0.86, 1_000), 3);
        let windows = limits.windows(500);
        assert_eq!(
            windows
                .iter()
                .map(|w| (w.kind.as_str(), w.status.as_str(), w.utilization))
                .collect::<Vec<_>>(),
            [
                ("five_hour", "allowed_warning", Some(0.86)),
                ("seven_day", "allowed", Some(0.4))
            ]
        );
        assert_eq!(windows[0].seen_at, 3);
        // Past its reset, a window reads empty.
        let later = limits.windows(1_000);
        assert!(later[0].stale);
        assert_eq!(later[0].utilization, Some(0.0));
        assert_eq!(later[0].status, "allowed");
        assert!(!later[1].stale);
        // And a restart keeps them.
        assert_eq!(Limits::new(store).windows(500), windows);
    }

    #[test]
    fn the_binding_limit_resets_last() {
        let limits = Limits::new(Store::open_in_memory().unwrap());
        assert_eq!(limits.binding(0), None);
        assert_eq!(limits.part(0), json!({"windows": [], "limited": null}));
        limits.observe(report("five_hour", "rejected", 1.0, 1_000), 1);
        limits.observe(report("seven_day", "allowed", 0.5, 9_000), 1);
        let five = Limit {
            kind: Some("five_hour".into()),
            resets_at: Some(1_000),
        };
        assert_eq!(limits.binding(10), Some(five.clone()));
        limits.observe(report("seven_day", "rejected", 1.0, 9_000), 2);
        assert_eq!(
            limits.binding(10).unwrap().kind.as_deref(),
            Some("seven_day")
        );
        // The 5-hour one reset: only the weekly one is in force.
        limits.observe(report("seven_day", "allowed", 0.9, 9_000), 3);
        assert_eq!(limits.binding(2_000), None);
        assert_eq!(
            limits.part(10)["limited"],
            json!({"type": "five_hour", "resetsAt": 1000})
        );
        assert_eq!(describe(&five), "5-hour limit reached");
        // A model's own weekly window holds only that model's agents.
        limits.observe(report("seven_day_opus", "rejected", 1.0, 99_000), 4);
        assert_eq!(limits.binding(10), Some(five.clone()));
        assert_eq!(
            describe(&Limit {
                kind: None,
                resets_at: None
            }),
            "Usage limit reached"
        );
    }
}
