//! Timers and alarms (#436): `timer 10m tea` and `alarm 07:30` from the
//! palette, kept here so they ring with the shell down.
//!
//! A timer runs for a while from now; an alarm rings at a time of day the
//! palette picked (the next 07:30). Both are a wall-clock deadline (unix
//! ms) with an optional label, kept in the store (`timers`), so they come
//! back after a restart of strata-core and after a reboot.
//!
//! **Ringing** is one critical notification through the attention router
//! (app "Timers"), with the freedesktop `alarm-clock-elapsed` sound: a
//! sticky toast until dismissed, through focus mode as any critical one.
//! While locked the sound plays and the notification waits in the history,
//! unread; while the screen is shared it goes to the history only (the
//! router's rules, unchanged). It offers **Snooze 5 min**, which sets the
//! same timer again for five minutes, and **Dismiss**. A rung timer leaves
//! the part and the store; its notification is what is left.
//!
//! **Late.** tokio's clock stops while the machine is suspended, so the
//! task sleeps until the nearest deadline but never more than a minute at
//! a time, and wakes at once when logind says the machine woke
//! ([`Timers::wake`]). A timer that came due meanwhile rings then, and one
//! that came due while strata-core was not running rings when it starts.
//! More than a minute late, the body says so ("Late by 12 min: the machine
//! was asleep"). An alarm does not wake a sleeping machine.
//!
//! Publishes the `timers` part; `timer.start` and `timer.cancel`
//! (docs/protocol.md).

pub mod rpc;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{params, Connection};
use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::{mpsc, Notify};

use crate::notifications::sound::Hint;
use crate::notifications::{
    Action, Incoming, Notifications, Outcome, Sink, Source, Timeout, Urgency,
};
use crate::state::StateHub;
use crate::store::Store;

/// The part's name.
pub const PART: &str = "timers";

/// The longest a timer may run, and the furthest an alarm may be: a week,
/// as keep awake's and focus mode's.
pub const MAX_SECONDS: i64 = 7 * 24 * 60 * 60;

/// The most timers running at once.
pub const MAX_TIMERS: usize = 50;

/// The longest label, in characters.
pub const LABEL_MAX: usize = 80;

/// How long Snooze sets a rung timer again for.
pub const SNOOZE_SECONDS: i64 = 5 * 60;

/// How often the task looks at the wall clock, at most.
const TICK_MS: i64 = 60_000;

/// Later than this, the notification says how late.
const LATE_MS: i64 = 60_000;

/// The notifications' app.
const APP: &str = "Timers";

/// The freedesktop sound theme's name for it (sound-theme-freedesktop has
/// it, so the bundled fallback does too).
const SOUND: &str = "alarm-clock-elapsed";

const SNOOZE: &str = "snooze";
const DISMISS: &str = "dismiss";

/// The wall clock in unix ms (a fake in tests).
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// For a while from when it was started.
    Timer,
    /// At a time of day.
    Alarm,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Timer => "timer",
            Self::Alarm => "alarm",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "timer" => Some(Self::Timer),
            "alarm" => Some(Self::Alarm),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timer {
    pub id: i64,
    pub kind: Kind,
    pub label: Option<String>,
    /// How long a timer was set for; `None` for an alarm.
    pub seconds: Option<i64>,
    /// When it rings (unix ms).
    pub until: i64,
    /// When it was set (unix ms).
    pub started: i64,
    /// Set again by Snooze.
    pub snoozed: bool,
}

impl Timer {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind.as_str(),
            "label": self.label,
            "seconds": self.seconds,
            "until": self.until,
            "started": self.started,
            "snoozed": self.snoozed,
        })
    }
}

/// What `timer.start` asks for: `seconds` from now (a timer) or `at` (an
/// alarm, unix ms), one of them.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    #[serde(default)]
    pub seconds: Option<i64>,
    #[serde(default)]
    pub at: Option<i64>,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Default)]
struct Inner {
    /// Running, soonest first.
    running: Vec<Timer>,
    /// Rung ones whose notification is still open, by its id: what Snooze
    /// sets again.
    rung: HashMap<u32, Timer>,
}

pub struct Timers {
    hub: Arc<StateHub>,
    router: Arc<Notifications>,
    store: Store,
    clock: Clock,
    /// When this strata-core started (unix ms): a timer due before then came
    /// due while it was not running.
    since: i64,
    inner: Mutex<Inner>,
    /// Wakes the task: a new timer, a cancel, the machine waking.
    wakeup: Notify,
    sink: Sink,
    outcomes: Mutex<Option<mpsc::UnboundedReceiver<(u32, Outcome)>>>,
}

fn wall_clock() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

impl Timers {
    /// The timers kept in `store`, published at once; none rings before
    /// [`Timers::run`].
    pub fn new(
        hub: Arc<StateHub>,
        router: Arc<Notifications>,
        store: Store,
    ) -> Result<Arc<Self>, String> {
        Self::with_clock(hub, router, store, Arc::new(wall_clock))
    }

    pub fn with_clock(
        hub: Arc<StateHub>,
        router: Arc<Notifications>,
        store: Store,
        clock: Clock,
    ) -> Result<Arc<Self>, String> {
        let running = load(&store.conn()).map_err(|e| format!("cannot read timers: {e}"))?;
        let (sink, outcomes) = mpsc::unbounded_channel();
        let since = clock();
        let this = Arc::new(Self {
            hub,
            router,
            store,
            clock,
            since,
            inner: Mutex::new(Inner {
                running,
                rung: HashMap::new(),
            }),
            wakeup: Notify::new(),
            sink,
            outcomes: Mutex::new(Some(outcomes)),
        });
        this.publish(&this.lock());
        Ok(this)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The running timers, soonest first.
    #[cfg(test)]
    pub fn list(&self) -> Vec<Timer> {
        self.lock().running.clone()
    }

    /// Starts a timer (`seconds`) or sets an alarm (`at`).
    pub fn start(&self, start: Start) -> Result<Value, RpcError> {
        let now = (self.clock)();
        let (kind, seconds, until) = match (start.seconds, start.at) {
            (Some(s), None) => {
                if !(1..=MAX_SECONDS).contains(&s) {
                    return Err(RpcError::invalid_params(format!(
                        "`seconds` must be 1 to {MAX_SECONDS}"
                    )));
                }
                (Kind::Timer, Some(s), now + s * 1000)
            }
            (None, Some(at)) => {
                if at <= now {
                    return Err(RpcError::invalid_params("`at` is not in the future"));
                }
                if at - now > MAX_SECONDS * 1000 {
                    return Err(RpcError::invalid_params("`at` is more than a week away"));
                }
                (Kind::Alarm, None, at)
            }
            _ => return Err(RpcError::invalid_params("give one of `seconds` and `at`")),
        };
        let label = start.label.as_deref().and_then(clean_label);
        let timer = self.add(kind, label, seconds, until, now, false)?;
        tracing::info!(
            "{} {} set, rings in {}",
            kind.as_str(),
            timer.id,
            span(until - now)
        );
        Ok(timer.to_json())
    }

    fn add(
        &self,
        kind: Kind,
        label: Option<String>,
        seconds: Option<i64>,
        until: i64,
        now: i64,
        snoozed: bool,
    ) -> Result<Timer, RpcError> {
        let mut inner = self.lock();
        if inner.running.len() >= MAX_TIMERS {
            return Err(RpcError::invalid_params(format!(
                "{MAX_TIMERS} timers are running already"
            )));
        }
        let mut timer = Timer {
            id: 0,
            kind,
            label,
            seconds,
            until,
            started: now,
            snoozed,
        };
        timer.id = insert(&self.store.conn(), &timer).map_err(db_err)?;
        inner.running.push(timer.clone());
        inner.running.sort_by_key(|t| (t.until, t.id));
        self.publish(&inner);
        drop(inner);
        self.wakeup.notify_one();
        Ok(timer)
    }

    /// Cancels a running timer.
    pub fn cancel(&self, id: i64) -> Result<(), RpcError> {
        let mut inner = self.lock();
        let Some(at) = inner.running.iter().position(|t| t.id == id) else {
            return Err(RpcError::not_found(format!("no timer {id}")));
        };
        remove(&self.store.conn(), id).map_err(db_err)?;
        let timer = inner.running.remove(at);
        tracing::info!("{} {id} cancelled", timer.kind.as_str());
        self.publish(&inner);
        drop(inner);
        self.wakeup.notify_one();
        Ok(())
    }

    /// Looks at the clock again now: the machine woke (logind).
    pub fn wake(&self) {
        self.wakeup.notify_one();
    }

    /// Rings every timer that is due; returns their notifications' ids.
    pub fn ring_due(&self) -> Vec<u32> {
        let now = (self.clock)();
        let due: Vec<Timer> = {
            let mut inner = self.lock();
            let (due, running): (Vec<Timer>, Vec<Timer>) =
                inner.running.drain(..).partition(|t| t.until <= now);
            inner.running = running;
            if due.is_empty() {
                return Vec::new();
            }
            let conn = self.store.conn();
            for t in &due {
                if let Err(err) = remove(&conn, t.id) {
                    tracing::warn!("cannot forget timer {}: {err}", t.id);
                }
            }
            drop(conn);
            self.publish(&inner);
            due
        };
        let mut ids = Vec::new();
        for timer in due {
            let late = now - timer.until;
            tracing::info!(
                "{} {} rings{}",
                timer.kind.as_str(),
                timer.id,
                if late > LATE_MS {
                    format!(", {} late", span(late))
                } else {
                    String::new()
                }
            );
            match self
                .router
                .notify(self.notification(&timer, now), Some(self.sink.clone()))
            {
                Ok(id) => {
                    self.lock().rung.insert(id, timer);
                    ids.push(id);
                }
                Err(err) => tracing::warn!(
                    "cannot ring {} {}: {}",
                    timer.kind.as_str(),
                    timer.id,
                    err.message
                ),
            }
        }
        ids
    }

    fn notification(&self, timer: &Timer, now: i64) -> Incoming {
        let summary = timer.label.clone().unwrap_or_else(|| {
            match timer.kind {
                Kind::Timer => "Timer",
                Kind::Alarm => "Alarm",
            }
            .to_owned()
        });
        let mut lines = vec![match (timer.kind, timer.snoozed) {
            (_, true) => format!("Snoozed for {}", span(SNOOZE_SECONDS * 1000)),
            (Kind::Timer, false) => format!("{} timer", span(timer.seconds.unwrap_or(0) * 1000)),
            (Kind::Alarm, false) => match local_time(timer.until) {
                Some(at) => format!("Alarm for {at}"),
                None => "Alarm".to_owned(),
            },
        }];
        let late = now - timer.until;
        if late > LATE_MS {
            let why = if timer.until < self.since {
                "strata-core was not running"
            } else {
                "the machine was asleep"
            };
            lines.push(format!("Late by {}: {why}", span(late)));
        }
        Incoming {
            app: APP.to_owned(),
            summary,
            body: lines.join("\n"),
            urgency: Urgency::Critical,
            source: Source::System,
            actions: vec![
                Action {
                    key: SNOOZE.to_owned(),
                    label: format!("Snooze {}", span(SNOOZE_SECONDS * 1000)),
                },
                Action {
                    key: DISMISS.to_owned(),
                    label: "Dismiss".to_owned(),
                },
            ],
            timeout: Timeout::Never,
            sound: Hint::Named {
                file: None,
                name: Some(SOUND.to_owned()),
            },
            ..Default::default()
        }
    }

    /// What the user did with a rung timer's notification.
    pub fn on_outcome(&self, id: u32, outcome: Outcome) {
        let timer = {
            let mut inner = self.lock();
            match &outcome {
                Outcome::Action(key) if key == SNOOZE => inner.rung.remove(&id),
                Outcome::Action(_) | Outcome::Closed(_) => {
                    inner.rung.remove(&id);
                    None
                }
                Outcome::Replied(_) => None,
            }
        };
        let Some(timer) = timer else { return };
        let now = (self.clock)();
        match self.add(
            timer.kind,
            timer.label,
            timer.seconds,
            now + SNOOZE_SECONDS * 1000,
            now,
            true,
        ) {
            Ok(t) => tracing::info!("{} {} snoozed as {}", timer.kind.as_str(), timer.id, t.id),
            Err(err) => tracing::warn!("cannot snooze timer {}: {}", timer.id, err.message),
        }
    }

    /// How long to sleep before looking again: until the nearest deadline,
    /// a minute at most; `None` with nothing running.
    fn next_wait(&self) -> Option<Duration> {
        let now = (self.clock)();
        let inner = self.lock();
        let next = inner.running.first()?;
        Some(Duration::from_millis(
            (next.until - now).clamp(0, TICK_MS) as u64
        ))
    }

    /// Rings timers as they come due, for the daemon's lifetime. Starts
    /// with those that came due while strata-core was not running.
    pub async fn run(self: Arc<Self>) {
        let Some(mut outcomes) = self
            .outcomes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        else {
            return;
        };
        loop {
            self.ring_due();
            let wait = self.next_wait();
            let sleep = async {
                match wait {
                    Some(d) => tokio::time::sleep(d).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = sleep => {}
                () = self.wakeup.notified() => {}
                Some((id, outcome)) = outcomes.recv() => self.on_outcome(id, outcome),
            }
        }
    }

    fn publish(&self, inner: &Inner) {
        self.hub.set(
            PART,
            Value::Array(inner.running.iter().map(Timer::to_json).collect()),
        );
    }
}

/// A label as kept: trimmed, without control characters, at most
/// [`LABEL_MAX`] characters; `None` for nothing.
fn clean_label(text: &str) -> Option<String> {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(LABEL_MAX)
        .collect();
    let clean = clean.trim().to_owned();
    (!clean.is_empty()).then_some(clean)
}

/// A span of ms in words, rounded to the second: "10 min", "1 h 30 min",
/// "45 s", "2 min 5 s".
pub(crate) fn span(ms: i64) -> String {
    let total = (ms.max(0) + 500) / 1000;
    let (d, h, m, s) = (
        total / 86_400,
        total % 86_400 / 3600,
        total % 3600 / 60,
        total % 60,
    );
    let mut parts = Vec::new();
    if d > 0 {
        parts.push(format!("{d} d"));
    }
    if h > 0 {
        parts.push(format!("{h} h"));
    }
    if m > 0 {
        parts.push(format!("{m} min"));
    }
    // Seconds only under an hour: "late by 3 h 2 min", not "... 7 s".
    if s > 0 && d == 0 && h == 0 {
        parts.push(format!("{s} s"));
    }
    if parts.is_empty() {
        return "0 s".to_owned();
    }
    parts.join(" ")
}

/// A unix ms as the local time of day, "07:30".
fn local_time(ms: i64) -> Option<String> {
    let at = jiff::Timestamp::from_millisecond(ms).ok()?;
    Some(
        at.to_zoned(jiff::tz::TimeZone::system())
            .strftime("%H:%M")
            .to_string(),
    )
}

fn db_err(err: rusqlite::Error) -> RpcError {
    RpcError::internal(format!("database error: {err}"))
}

fn load(conn: &Connection) -> rusqlite::Result<Vec<Timer>> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, label, seconds, until_ms, started_ms, snoozed
         FROM timers ORDER BY until_ms, id",
    )?;
    let rows = stmt.query_map([], |row| {
        let kind: String = row.get(1)?;
        Ok((
            kind,
            Timer {
                id: row.get(0)?,
                kind: Kind::Timer,
                label: row.get(2)?,
                seconds: row.get(3)?,
                until: row.get(4)?,
                started: row.get(5)?,
                snoozed: row.get(6)?,
            },
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (kind, mut timer) = row?;
        let Some(kind) = Kind::parse(&kind) else {
            tracing::warn!("timer {} has an unknown kind {kind:?}; skipped", timer.id);
            continue;
        };
        timer.kind = kind;
        out.push(timer);
    }
    Ok(out)
}

fn insert(conn: &Connection, t: &Timer) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO timers (kind, label, seconds, until_ms, started_ms, snoozed)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            t.kind.as_str(),
            t.label,
            t.seconds,
            t.until,
            t.started,
            t.snoozed
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

fn remove(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM timers WHERE id = ?1", [id])?;
    Ok(())
}
