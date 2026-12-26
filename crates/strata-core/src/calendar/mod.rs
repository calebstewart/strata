//! The agenda under the overlay's clock (#261): today's and tomorrow's
//! events from calendar feeds, read by their secret iCal address (Google
//! Calendar's "Secret address in iCal format", or any https `.ics` feed).
//!
//! The user adds a calendar from strata (`calendar.add`): its address goes
//! into the login keyring ([`secret`]) and nowhere else; the database keeps
//! its name, colour and place. strata-core downloads each feed
//! ([`fetch`]) every [`ROUND`], at once on unlock, and when the shade opens
//! if the last round is [`FRESH`] old (`calendar.refresh`). Events are kept
//! in memory only, so their titles never reach the disk; a failed fetch
//! keeps the last good copy.
//!
//! [`ics`] reads a feed, [`repeat`] expands repeats, and [`agenda`] places
//! occurrences on today and tomorrow, which the `calendar` part carries
//! (docs/protocol.md). The part is rebuilt every minute too, which carries
//! it over midnight and a time-zone change without the network.
//!
//! The lock screen gets none of the part. With `programs.strata.lock.agenda`
//! on (#377) it calls `calendar.lock` ([`Calendar::lock_view`]), which sends
//! the next few events cut down to the chosen level here, so a title never
//! leaves the daemon at the busy level.

pub mod agenda;
pub mod fetch;
pub mod ics;
pub mod links;
pub mod repeat;
pub mod rpc;
pub mod secret;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use jiff::tz::TimeZone;
use rusqlite::params;
use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::{Mutex, Notify};

use crate::config::LockAgenda;
use crate::state::StateHub;
use crate::store::Store;
use fetch::{Fetched, Fetcher, Validators};
use secret::{Secrets, Unreadable};

/// The part's name.
pub const PART: &str = "calendar";
/// How often every feed is downloaded, in milliseconds.
pub const ROUND: i64 = 15 * 60 * 1000;
/// A shade opening fetches again past this age, in milliseconds.
pub const FRESH: i64 = 5 * 60 * 1000;
/// How often the part is rebuilt (and the round's time checked): a
/// suspend stops tokio's timers, so wall-clock age is what counts.
const TICK: Duration = Duration::from_secs(60);
/// The longest address taken.
const MAX_URL_LEN: usize = 2048;
/// How many calendars at most.
const MAX_CALENDARS: usize = 16;
/// How many colours calendars take turns with: the project hues
/// (`Theme.projectColor`), which no signal uses.
const COLORS: u32 = 5;
/// The most events `calendar.lock` sends.
pub const LOCK_EVENTS: usize = 3;
/// The most of them that are all-day events, so a day of birthdays and
/// holidays cannot push the next meeting off the lock screen.
pub const LOCK_ALL_DAY: usize = 1;

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type Zone = Arc<dyn Fn() -> TimeZone + Send + Sync>;
pub type ResolveZone = Arc<dyn Fn(&str) -> Option<TimeZone> + Send + Sync>;

/// What the calendar needs from the outside, faked in tests.
pub struct Parts {
    pub secrets: Box<dyn Secrets>,
    pub fetcher: Box<dyn Fetcher>,
    pub store: Option<Store>,
    pub clock: Clock,
    pub zone: Zone,
    pub resolve: ResolveZone,
    /// Takes `http://` addresses too: tests only.
    pub allow_http: bool,
}

impl Parts {
    pub fn system(store: Store) -> Self {
        Self {
            secrets: Box::new(secret::Keyring),
            fetcher: Box::new(fetch::Http::new(true)),
            store: Some(store),
            clock: Arc::new(|| jiff::Timestamp::now().as_millisecond()),
            zone: Arc::new(|| TimeZone::try_system().unwrap_or(TimeZone::UTC)),
            resolve: Arc::new(|name| jiff::tz::db().get(name).ok()),
            allow_http: false,
        }
    }
}

struct Feed {
    id: String,
    name: String,
    color: u32,
    position: i64,
    events: Option<ics::Feed>,
    /// When it was last read (or found unchanged), in ms.
    fetched: Option<i64>,
    error: Option<String>,
    validators: Validators,
}

#[derive(Default)]
struct Inner {
    feeds: Vec<Feed>,
    keyring_locked: bool,
    /// When the last round started, in ms (wall clock).
    last_round: Option<i64>,
}

pub struct Calendar {
    hub: Arc<StateHub>,
    parts: Parts,
    inner: Mutex<Inner>,
    /// One round at a time.
    round: Mutex<()>,
    /// One add at a time: an add drops `inner` while the keyring asks to
    /// be unlocked, and two in flight must not take the same id, colour
    /// or place.
    adding: Mutex<()>,
    force: AtomicBool,
    wake: Notify,
}

/// `webcal://` read as `https://`; anything but https refused.
fn normalise(url: &str, allow_http: bool) -> Result<String, RpcError> {
    let url = url.trim();
    let url = match url.get(..9) {
        Some(p) if p.eq_ignore_ascii_case("webcal://") => format!("https://{}", &url[9..]),
        _ => url.to_owned(),
    };
    let lower = url.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let (true, Some(r)) = (allow_http, lower.strip_prefix("http://")) {
        r
    } else {
        return Err(RpcError::invalid_params(
            "that is not an https address: copy the secret address in iCal format",
        ));
    };
    if url.len() > MAX_URL_LEN
        || rest.split(['/', '?', '#']).next().is_none_or(str::is_empty)
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(RpcError::invalid_params(
            "that does not look like an address",
        ));
    }
    Ok(url)
}

impl Calendar {
    pub fn new(hub: Arc<StateHub>, parts: Parts) -> Arc<Self> {
        let feeds = parts.store.as_ref().map(load).unwrap_or_default();
        let service = Arc::new(Self {
            hub,
            parts,
            inner: Mutex::new(Inner {
                feeds,
                ..Inner::default()
            }),
            round: Mutex::new(()),
            adding: Mutex::new(()),
            force: AtomicBool::new(true),
            wake: Notify::new(),
        });
        let value = service.render(&service.inner.try_lock().expect("new"));
        service.hub.set(PART, value);
        service
    }

    /// Fetches when due, and rebuilds the part every [`TICK`].
    pub async fn run(self: Arc<Self>) {
        loop {
            let now = (self.parts.clock)();
            let due = {
                let inner = self.inner.lock().await;
                !inner.feeds.is_empty()
                    && inner.last_round.is_none_or(|t| now - t >= ROUND || now < t)
            };
            if self.force.swap(false, Ordering::SeqCst) || due {
                self.fetch_all().await;
            }
            self.publish().await;
            tokio::select! {
                _ = tokio::time::sleep(TICK) => {}
                _ = self.wake.notified() => {}
            }
        }
    }

    /// The session was locked or unlocked: an unlock may have opened the
    /// keyring, so fetch again.
    pub fn set_locked(&self, locked: bool) {
        if !locked {
            self.force.store(true, Ordering::SeqCst);
            self.wake.notify_one();
        }
    }

    pub fn lock_sink(self: &Arc<Self>) -> crate::logind::LockSink {
        let me = self.clone();
        Box::new(move |locked| me.set_locked(locked))
    }

    /// Downloads every feed. Their addresses are read one by one, as they
    /// are needed, and dropped after.
    pub async fn fetch_all(&self) {
        let _one = self.round.lock().await;
        let jobs: Vec<(String, Validators)> = {
            let mut inner = self.inner.lock().await;
            inner.last_round = Some((self.parts.clock)());
            inner
                .feeds
                .iter()
                .map(|f| (f.id.clone(), f.validators.clone()))
                .collect()
        };
        let mut locked = false;
        for (id, last) in jobs {
            let result = match self.parts.secrets.load(&id).await {
                Ok(url) => Some(self.parts.fetcher.fetch(&url, &last).await),
                Err(Unreadable::Locked) => {
                    locked = true;
                    None
                }
                Err(Unreadable::Missing) => Some(Err(
                    "the address is missing from the keyring: remove this calendar and add it again"
                        .to_owned(),
                )),
                Err(Unreadable::Failed(m)) => Some(Err(m)),
            };
            let Some(result) = result else {
                continue;
            };
            let today = self.today();
            let now = (self.parts.clock)();
            let mut inner = self.inner.lock().await;
            let Some(feed) = inner.feeds.iter_mut().find(|f| f.id == id) else {
                continue;
            };
            match result.and_then(|f| match f {
                Fetched::NotModified => Ok(None),
                Fetched::Body(text, v) => ics::parse(&text)
                    .map(|p| Some((p, v)))
                    .map_err(|e| e.to_string()),
            }) {
                Ok(None) => {
                    feed.fetched = Some(now);
                    feed.error = None;
                }
                Ok(Some((mut parsed, v))) => {
                    agenda::prune(&mut parsed, today);
                    feed.events = Some(parsed);
                    feed.validators = v;
                    feed.fetched = Some(now);
                    feed.error = None;
                }
                Err(err) => {
                    tracing::warn!("calendar {}: {err}", feed.name);
                    feed.error = Some(err);
                }
            }
        }
        self.inner.lock().await.keyring_locked = locked;
    }

    /// `calendar.refresh`: the shade opened. Fetches unless the last round
    /// is under [`FRESH`] old.
    pub async fn refresh(&self) -> Value {
        let now = (self.parts.clock)();
        let stale = {
            let inner = self.inner.lock().await;
            !inner.feeds.is_empty() && inner.last_round.is_none_or(|t| now - t >= FRESH || now < t)
        };
        if stale {
            self.force.store(true, Ordering::SeqCst);
            self.wake.notify_one();
        }
        self.get().await
    }

    /// `calendar.add`: reads the feed once, so a wrong address is refused
    /// at once, then stores the address in the keyring.
    pub async fn add(&self, url: &str) -> Result<Value, RpcError> {
        let url = normalise(url, self.parts.allow_http)?;
        let _one = self.adding.lock().await;
        if self.inner.lock().await.feeds.len() >= MAX_CALENDARS {
            return Err(RpcError::invalid_params(format!(
                "at most {MAX_CALENDARS} calendars"
            )));
        }
        let fetched = self
            .parts
            .fetcher
            .fetch(&url, &Validators::default())
            .await
            .map_err(|e| RpcError::invalid_params(format!("cannot read that calendar: {e}")))?;
        let Fetched::Body(text, validators) = fetched else {
            return Err(RpcError::invalid_params("cannot read that calendar"));
        };
        let mut parsed = ics::parse(&text).map_err(|_| {
            RpcError::invalid_params(
                "that address is not a calendar feed: copy the secret address in iCal format",
            )
        })?;
        agenda::prune(&mut parsed, self.today());
        let now = (self.parts.clock)();
        let inner = self.inner.lock().await;
        let mut id = format!("c{now:x}");
        while inner.feeds.iter().any(|f| f.id == id) {
            id.push('x');
        }
        let color = (0..COLORS)
            .find(|c| inner.feeds.iter().all(|f| f.color != *c))
            .unwrap_or(inner.feeds.len() as u32 % COLORS);
        let position = inner
            .feeds
            .iter()
            .map(|f| f.position + 1)
            .max()
            .unwrap_or(0);
        let name = parsed.name.clone().unwrap_or_else(|| "Calendar".to_owned());
        // Not held while the keyring may be asking to be unlocked.
        drop(inner);
        self.parts
            .secrets
            .store(&id, &url)
            .await
            .map_err(RpcError::internal)?;
        let saved = self.parts.store.as_ref().map(|store| {
            store.conn().execute(
                "INSERT INTO calendars (id, name, color, position) VALUES (?1, ?2, ?3, ?4)",
                params![id, name, color, position],
            )
        });
        if let Some(Err(err)) = saved {
            let _ = self.parts.secrets.delete(Some(&id)).await;
            return Err(RpcError::internal(format!(
                "cannot save the calendar: {err}"
            )));
        }
        tracing::info!("calendar {name} added");
        let mut inner = self.inner.lock().await;
        inner.feeds.push(Feed {
            id,
            name,
            color,
            position,
            events: Some(parsed),
            fetched: Some(now),
            error: None,
            validators,
        });
        let value = self.render(&inner);
        self.hub.set(PART, value.clone());
        Ok(value)
    }

    /// `calendar.remove`: forgets one calendar and its address. The
    /// calendar goes even when the keyring cannot delete the address
    /// (unreachable, or the unlock dismissed): the error then says so, and
    /// `calendar.forget` deletes it later.
    pub async fn remove(&self, id: &str) -> Result<Value, RpcError> {
        if !self.inner.lock().await.feeds.iter().any(|f| f.id == id) {
            return Err(RpcError::invalid_params(format!("no calendar {id}")));
        }
        let kept = self.parts.secrets.delete(Some(id)).await.err();
        if let Some(store) = &self.parts.store {
            store
                .conn()
                .execute("DELETE FROM calendars WHERE id = ?1", params![id])
                .map_err(|e| RpcError::internal(format!("cannot remove the calendar: {e}")))?;
        }
        let mut inner = self.inner.lock().await;
        inner.feeds.retain(|f| f.id != id);
        let value = self.render(&inner);
        self.hub.set(PART, value.clone());
        drop(inner);
        match kept {
            None => Ok(value),
            Some(err) => Err(left_in_keyring(err)),
        }
    }

    /// `calendar.forget`: every calendar and every address, including any
    /// the database lost track of. As `remove`, the calendars go even when
    /// the keyring refuses.
    pub async fn forget(&self) -> Result<Value, RpcError> {
        let kept = self.parts.secrets.delete(None).await.err();
        if let Some(store) = &self.parts.store {
            store
                .conn()
                .execute("DELETE FROM calendars", [])
                .map_err(|e| RpcError::internal(format!("cannot remove the calendars: {e}")))?;
        }
        let mut inner = self.inner.lock().await;
        inner.feeds.clear();
        inner.keyring_locked = false;
        let value = self.render(&inner);
        self.hub.set(PART, value.clone());
        drop(inner);
        match kept {
            None => Ok(value),
            Some(err) => Err(left_in_keyring(err)),
        }
    }

    /// The part's current value.
    pub async fn get(&self) -> Value {
        let inner = self.inner.lock().await;
        self.render(&inner)
    }

    /// `calendar.lock`: what the lock screen shows (#377). The next
    /// [`LOCK_EVENTS`] events that have not ended, today's then
    /// tomorrow's, with only what `level` shows: at `Busy`, times and the
    /// calendar's name and no all-day events; at `Titles`, times and the
    /// title, all-day events first (at most [`LOCK_ALL_DAY`] of them). Never a location, an error or anything
    /// else in the part. `Off` sends nothing (it is not registered then).
    pub async fn lock_view(&self, level: LockAgenda) -> Value {
        if level == LockAgenda::Off {
            return json!({ "events": [] });
        }
        let inner = self.inner.lock().await;
        let (read, found) = self.agenda(&inner);
        let now = (self.parts.clock)();
        let mut events = Vec::new();
        let mut all_day = 0;
        for (index, day) in found.days.iter().enumerate() {
            let label = if index == 0 { "today" } else { "tomorrow" };
            for item in &day.items {
                // Tomorrow's part of an event that began earlier is already
                // there under today: it overlaps today too.
                if index > 0 && item.continues {
                    continue;
                }
                let mut e = match (item.all_day, item.start, item.end) {
                    (true, _, _) if level == LockAgenda::Busy => continue,
                    (true, _, _) if all_day >= LOCK_ALL_DAY => continue,
                    (true, _, _) => {
                        all_day += 1;
                        json!({ "day": label, "allDay": true })
                    }
                    (false, Some(start), Some(end)) => {
                        let ended = if end > start { end <= now } else { start < now };
                        if ended {
                            continue;
                        }
                        json!({ "day": label, "allDay": false, "start": start, "end": end })
                    }
                    _ => continue,
                };
                let feed = read[item.feed];
                e["color"] = json!(feed.color);
                match level {
                    LockAgenda::Titles => e["title"] = json!(item.title),
                    _ => e["calendar"] = json!(feed.name),
                }
                events.push(e);
                if events.len() == LOCK_EVENTS {
                    return json!({ "events": events });
                }
            }
        }
        json!({ "events": events })
    }

    async fn publish(&self) {
        let value = self.get().await;
        self.hub.set(PART, value);
    }

    fn today(&self) -> jiff::civil::Date {
        jiff::Timestamp::from_millisecond((self.parts.clock)())
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
            .to_zoned((self.parts.zone)())
            .date()
    }

    /// The feeds that have been read, in their order, and their events on
    /// today and tomorrow. An item's `feed` indexes the first.
    fn agenda<'a>(&self, inner: &'a Inner) -> (Vec<&'a Feed>, agenda::Agenda) {
        let zone = (self.parts.zone)();
        let resolve = |name: &str| (self.parts.resolve)(name);
        let mut order: Vec<&Feed> = inner.feeds.iter().collect();
        order.sort_by_key(|f| f.position);
        let read: Vec<&Feed> = order.into_iter().filter(|f| f.events.is_some()).collect();
        let feeds: Vec<&ics::Feed> = read.iter().filter_map(|f| f.events.as_ref()).collect();
        let found = agenda::days(&feeds, self.today(), &zone, &resolve);
        (read, found)
    }

    fn render(&self, inner: &Inner) -> Value {
        let mut order: Vec<&Feed> = inner.feeds.iter().collect();
        order.sort_by_key(|f| f.position);
        let (read, found) = self.agenda(inner);
        let days: Vec<Value> = found
            .days
            .iter()
            .map(|d| {
                let events: Vec<Value> = d
                    .items
                    .iter()
                    .map(|i| {
                        let feed = read[i.feed];
                        let mut e = json!({
                            "title": i.title,
                            "allDay": i.all_day,
                            "continues": i.continues,
                            "calendar": feed.name,
                            "color": feed.color,
                        });
                        if let (Some(s), Some(end)) = (i.start, i.end) {
                            e["start"] = json!(s);
                            e["end"] = json!(end);
                        }
                        for (key, value) in [
                            ("location", &i.location),
                            ("meeting", &i.meeting),
                            ("url", &i.url),
                            ("description", &i.description),
                        ] {
                            if let Some(v) = value {
                                e[key] = json!(v);
                            }
                        }
                        e
                    })
                    .collect();
                json!({ "date": d.date.to_string(), "events": events })
            })
            .collect();
        let calendars: Vec<Value> = order
            .iter()
            .map(|f| {
                json!({
                    "id": f.id,
                    "name": f.name,
                    "color": f.color,
                    "fetched": f.fetched,
                    "error": f.error,
                })
            })
            .collect();
        json!({
            "configured": !inner.feeds.is_empty(),
            "days": if inner.feeds.is_empty() { Vec::new() } else { days },
            "calendars": calendars,
            "skipped": found.skipped,
            "keyringLocked": inner.keyring_locked,
        })
    }
}

/// The calendar is gone, but its address is still in the keyring.
fn left_in_keyring(err: String) -> RpcError {
    tracing::warn!("calendar removed, its address left in the keyring: {err}");
    RpcError::internal(format!(
        "removed, but its address is still in the keyring ({err}). \
         \"Calendar: forget all\" deletes it once the keyring works, or delete \
         \"strata calendar address\" in Seahorse"
    ))
}

fn load(store: &Store) -> Vec<Feed> {
    let conn = store.conn();
    let rows = conn
        .prepare("SELECT id, name, color, position FROM calendars ORDER BY position")
        .and_then(|mut stmt| {
            stmt.query_map([], |row| {
                Ok(Feed {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    color: row.get(2)?,
                    position: row.get(3)?,
                    events: None,
                    fetched: None,
                    error: None,
                    validators: Validators::default(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        });
    rows.unwrap_or_else(|err| {
        tracing::warn!("cannot load the calendars: {err}");
        Vec::new()
    })
}
