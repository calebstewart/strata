//! App badges (#561): a count, a progress and an urgent flag per app, read
//! from the `com.canonical.Unity.LauncherEntry` signal apps already send for
//! docks (docs/external-badges.md).
//!
//! **The signal.** `Update(s app_uri, a{sv} properties)`, broadcast by
//! Electron, Qt (`setBadgeNumber`), Telegram and Chromium, or sent to
//! `com.canonical.Unity` by Thunderbird and libunity apps, which send
//! nothing until someone owns that name (and send their whole state again
//! when it appears). strata reads `count`, `count-visible`, `progress`,
//! `progress-visible` and `urgent`; the quicklist, `updating` and any other
//! key are ignored, and nothing calls `Query` (no dock does). An update
//! carries only what changed, so each is merged into the app's badge
//! ([`Fields::apply`]); a key of the wrong type is skipped, not the update.
//!
//! **Identity.** The signal names its app in `app_uri`, and anyone may send
//! it. That is a claim, checked as Tiles1 checks one
//! ([`crate::extapp::check_claim`]): the sender must run in that Flatpak,
//! own that well-known name, or run in that app's systemd unit. A claim that
//! fails is dropped, and kept in a short list ([`REFUSED_MAX`]) for
//! `strata badges --refused`. So an app cannot badge another one.
//!
//! For badges only, one more rule ([`webapp`], #564): a browser may badge
//! its own web apps, whose desktop entry's `Exec` runs the sender's own
//! program (`/proc/<pid>/exe`, a browser strata knows), or, for a Flatpak
//! browser, `flatpak run <its id>`. Chromium sends a web app's badge from
//! the browser's process, in the browser's unit. One sender may badge
//! several apps: each claim is checked on its own, and the urgent approval
//! is each web app's, not the browser's.
//!
//! **Lifetime.** A badge is owned by the connection that last updated it,
//! and goes when that connection leaves the bus. Nothing is kept across a
//! restart of strata-core.
//!
//! **Urgent** pulses the status line, which an app could abuse, so it needs
//! a one-time approval per app; count and progress never ask. The answer is
//! in the XDG permission store, table [`TABLE`], id [`URGENT_ID`], the app
//! id as the app (`programs.strata.permissions.attention` in Nix, held in
//! memory). An app with no answer that sends `urgent` gets the Access card
//! once; until it is answered the badge shows, unpulsed.
//!
//! **The `badges` part** lists the badges shown (a count, a progress or
//! urgent), those that pulse first, then by when each appeared. It is
//! published at most once per [`TICK`].

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;
pub mod webapp;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tokio::task::AbortHandle;
use tokio::time::Instant;

use crate::extapp::{clip, valid_app_id, Approval, Val};
pub use crate::extapp::{Grants, ServerStatus};
use crate::portal::access::{self, Dialog};
use crate::portal::dialog::{Answer, Ask, Dialogs};
use crate::state::StateHub;

/// The name libunity and Thunderbird send to, which a dock owns.
pub const NAME: &str = "com.canonical.Unity";
pub const INTERFACE: &str = "com.canonical.Unity.LauncherEntry";
pub const MEMBER: &str = "Update";
/// The permission store table the urgent approvals are kept in.
pub const TABLE: &str = "strata-attention";
/// The id of the urgent approval in [`TABLE`].
pub const URGENT_ID: &str = "urgent";
/// The state part.
pub const PART: &str = "badges";

/// Apps with a badge at once. Updates for more are dropped.
pub const APPS_MAX: usize = 64;
/// Qt clamps a count to this, Telegram too; the shell shows "999+" past
/// 999.
pub const COUNT_MAX: i64 = 9999;
/// The serialised body of an `Update`.
pub const MESSAGE_MAX: usize = 4096;
/// The refused claims kept for `strata badges --refused`.
pub const REFUSED_MAX: usize = 16;
/// The connections remembered as gone.
pub const GONE_MAX: usize = 256;
pub const APP_NAME_MAX: usize = 48;
/// How often the part is published.
pub const TICK: Duration = Duration::from_millis(100);
/// How long a refused (sender, claim) is not checked again.
pub const REFUSED_FOR: Duration = Duration::from_secs(5);
pub const CARD_TITLE_PREFIX: &str = "Let ";

/// The app id an `app_uri` names: `application://<id>.desktop`. `None` for
/// any other form, or an id strata does not take.
pub fn app_of_uri(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("application://")?;
    let id = rest.strip_suffix(".desktop").unwrap_or(rest);
    valid_app_id(id).then(|| id.to_owned())
}

/// What the app said, merged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fields {
    pub count: i64,
    pub count_visible: bool,
    pub progress: f64,
    pub progress_visible: bool,
    pub urgent: bool,
}

impl Fields {
    /// Merges an update: each key present replaces its field, the rest stay.
    /// A key of the wrong type, and any unknown key, is skipped. Returns
    /// whether anything changed.
    pub fn apply(&mut self, props: &BTreeMap<String, Val>) -> bool {
        let before = self.clone();
        for (k, v) in props {
            match (k.as_str(), v) {
                ("count", Val::Num(n)) if n.is_finite() => {
                    // Whole numbers only; f64 holds every count up to the
                    // limit exactly.
                    #[allow(clippy::cast_possible_truncation)]
                    let n = n.round().clamp(0.0, COUNT_MAX as f64) as i64;
                    self.count = n;
                }
                ("count-visible", Val::Bool(b)) => self.count_visible = *b,
                ("progress", Val::Num(p)) if p.is_finite() => self.progress = p.clamp(0.0, 1.0),
                ("progress-visible", Val::Bool(b)) => self.progress_visible = *b,
                ("urgent", Val::Bool(b)) => self.urgent = *b,
                _ => {}
            }
        }
        *self != before
    }

    /// The count shown, if any: a visible count of 0 shows nothing.
    pub fn shown_count(&self) -> Option<i64> {
        (self.count_visible && self.count > 0).then_some(self.count)
    }

    pub fn shown_progress(&self) -> Option<f64> {
        self.progress_visible.then_some(self.progress)
    }

    /// Whether the badge shows at all.
    pub fn active(&self) -> bool {
        self.shown_count().is_some() || self.shown_progress().is_some() || self.urgent
    }
}

/// An update whose claim was not accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub claim: String,
    pub sender: String,
    pub reason: String,
    /// Milliseconds since the epoch.
    pub at: u64,
}

#[derive(Debug)]
struct Badge {
    app: String,
    name: String,
    owner: String,
    fields: Fields,
    /// When it last became shown, ms since the epoch.
    since: u64,
    /// When `urgent` last became true.
    urgent_since: Option<u64>,
}

#[derive(Debug)]
struct Card {
    task: AbortHandle,
}

/// An app's urgent approval as known: from Nix, from the store, or not
/// asked yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Urgent {
    approval: Approval,
    /// The store answered, so an answer can be kept (and a card shown).
    asks: bool,
}

struct Inner {
    badges: BTreeMap<String, Badge>,
    /// Looked up once per app, followed through the store's `Changed`.
    urgent: HashMap<String, Urgent>,
    cards: HashMap<String, Card>,
    /// The (sender, app) pairs whose claim was checked and accepted.
    verified: HashMap<(String, String), ()>,
    /// The (sender, app) pairs refused lately, not checked again until then.
    denied: HashMap<(String, String), Instant>,
    refused: VecDeque<Refusal>,
    /// The connections seen leaving, newest first: an update read after
    /// its sender's exit (the two arrive on separate streams) is dropped.
    /// Unique names are never reused.
    gone: VecDeque<String>,
    dirty: bool,
    status: ServerStatus,
}

pub struct Badges {
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    /// The apps whose urgent pulse Nix answers: `true` approved.
    nix: HashMap<String, bool>,
    inner: Mutex<Inner>,
    grants: OnceLock<Arc<dyn Grants>>,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The Access card's body for `name`'s urgent pulse.
pub fn card_body(name: &str) -> Value {
    Dialog {
        title: format!("{CARD_TITLE_PREFIX}{name} ask for your attention?"),
        subtitle: String::new(),
        body: format!(
            "When {name} marks something urgent, the status line pulses and the lock \
             counts it as needing you. Its count shows either way."
        ),
        grant_label: "Allow".into(),
        deny_label: "Deny".into(),
        icon: String::new(),
        modal: true,
        choices: Vec::new(),
    }
    .view()
}

impl Badges {
    pub fn new(
        hub: Arc<StateHub>,
        dialogs: Arc<Dialogs>,
        nix: impl IntoIterator<Item = (String, bool)>,
    ) -> Arc<Self> {
        let badges = Arc::new(Self {
            hub,
            dialogs,
            nix: nix.into_iter().collect(),
            inner: Mutex::new(Inner {
                badges: BTreeMap::new(),
                urgent: HashMap::new(),
                cards: HashMap::new(),
                verified: HashMap::new(),
                denied: HashMap::new(),
                refused: VecDeque::new(),
                gone: VecDeque::new(),
                dirty: true,
                status: ServerStatus::Starting,
            }),
            grants: OnceLock::new(),
        });
        badges.publish();
        badges
    }

    pub fn attach(&self, grants: Arc<dyn Grants>) {
        let _ = self.grants.set(grants);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_status(&self, status: ServerStatus) {
        let mut inner = self.lock();
        inner.status = status;
        inner.dirty = true;
        drop(inner);
        self.publish();
    }

    /// Whether `sender`'s claim to `app` was accepted before.
    pub fn verified(&self, sender: &str, app: &str) -> bool {
        self.lock()
            .verified
            .contains_key(&(sender.to_owned(), app.to_owned()))
    }

    /// Whether `sender`'s claim to `app` was refused within [`REFUSED_FOR`]:
    /// not checked again (a flood costs no bus calls).
    pub fn recently_refused(&self, sender: &str, app: &str) -> bool {
        let now = Instant::now();
        let mut inner = self.lock();
        inner.denied.retain(|_, at| now - *at < REFUSED_FOR);
        inner
            .denied
            .contains_key(&(sender.to_owned(), app.to_owned()))
    }

    pub fn mark_verified(&self, sender: &str, app: &str) {
        let mut inner = self.lock();
        if inner.gone.iter().any(|g| g == sender) {
            return;
        }
        inner
            .verified
            .insert((sender.to_owned(), app.to_owned()), ());
    }

    /// An update was not accepted: kept for `strata badges --refused`.
    pub fn refuse(&self, claim: &str, sender: &str, reason: &str) {
        tracing::info!("badges: refused {claim:?} from {sender}: {reason}");
        let mut inner = self.lock();
        if valid_app_id(claim) {
            inner
                .denied
                .insert((sender.to_owned(), claim.to_owned()), Instant::now());
        }
        inner.refused.push_front(Refusal {
            claim: clip(claim, 255),
            sender: sender.to_owned(),
            reason: reason.to_owned(),
            at: now_ms(),
        });
        inner.refused.truncate(REFUSED_MAX);
    }

    /// Merges a verified update from `owner` into `app`'s badge. `name` is
    /// the app's name, asked for only when the badge is new.
    pub async fn update(
        self: &Arc<Self>,
        owner: &str,
        app: &str,
        name: impl FnOnce() -> String,
        props: &BTreeMap<String, Val>,
    ) {
        let wants_urgent = {
            let mut inner = self.lock();
            if inner.gone.iter().any(|g| g == owner) {
                return;
            }
            if !inner.badges.contains_key(app) && inner.badges.len() >= APPS_MAX {
                // A badge that shows nothing makes room; the oldest first.
                let idle = inner
                    .badges
                    .values()
                    .filter(|b| !b.fields.active())
                    .min_by_key(|b| b.since)
                    .map(|b| b.app.clone());
                match idle {
                    Some(idle) => {
                        inner.badges.remove(&idle);
                        if let Some(card) = inner.cards.remove(&idle) {
                            card.task.abort();
                        }
                    }
                    None => {
                        // Said once per REFUSED_FOR, not at every update.
                        let key = (owner.to_owned(), app.to_owned());
                        let now = Instant::now();
                        if inner
                            .denied
                            .get(&key)
                            .is_some_and(|at| now - *at < REFUSED_FOR)
                        {
                            return;
                        }
                        drop(inner);
                        self.refuse(app, owner, &format!("at most {APPS_MAX} apps have badges"));
                        return;
                    }
                }
            }
            if !inner.badges.contains_key(app) {
                let name = match clip(&name(), APP_NAME_MAX) {
                    n if n.is_empty() => app.to_owned(),
                    n => n,
                };
                inner.badges.insert(
                    app.to_owned(),
                    Badge {
                        app: app.to_owned(),
                        name,
                        owner: owner.to_owned(),
                        fields: Fields::default(),
                        since: 0,
                        urgent_since: None,
                    },
                );
            }
            let b = inner.badges.get_mut(app).expect("inserted above");
            b.owner = owner.to_owned();
            let was_active = b.fields.active();
            let was_urgent = b.fields.urgent;
            if b.fields.apply(props) {
                let now = now_ms();
                if b.fields.active() && !was_active {
                    b.since = now;
                }
                if b.fields.urgent && !was_urgent {
                    b.urgent_since = Some(now);
                } else if !b.fields.urgent {
                    b.urgent_since = None;
                }
                inner.dirty = true;
            }
            inner.badges[app].fields.urgent
        };
        if wants_urgent {
            self.urgent_wanted(app).await;
        }
    }

    /// `app` sends urgent: look its approval up once, and ask when there is
    /// none.
    async fn urgent_wanted(self: &Arc<Self>, app: &str) {
        let known = self.lock().urgent.get(app).copied();
        let urgent = match known {
            Some(u) => u,
            None => {
                let u = self.lookup(app).await;
                let mut inner = self.lock();
                // A store that did not answer is asked again at the next
                // urgent update, not taken as an answer for good.
                if u.asks || self.nix.contains_key(app) {
                    let u = *inner.urgent.entry(app.to_owned()).or_insert(u);
                    inner.dirty = true;
                    u
                } else {
                    u
                }
            }
        };
        if urgent.approval == Approval::Pending && urgent.asks {
            let mut inner = self.lock();
            let still = inner.badges.get(app).is_some_and(|b| b.fields.urgent);
            if still && !inner.cards.contains_key(app) {
                self.ask(&mut inner, app);
            }
        }
    }

    async fn lookup(&self, app: &str) -> Urgent {
        if let Some(allowed) = self.nix.get(app) {
            return Urgent {
                approval: if *allowed {
                    Approval::Approved
                } else {
                    Approval::Denied
                },
                asks: false,
            };
        }
        let Some(g) = self.grants.get() else {
            return Urgent {
                approval: Approval::Pending,
                asks: false,
            };
        };
        match g.lookup(URGENT_ID, app).await {
            Ok(values) => Urgent {
                approval: Approval::from_values(values.as_deref()),
                asks: true,
            },
            Err(err) => {
                tracing::warn!("badges: the permission store did not answer for {app} ({err})");
                Urgent {
                    approval: Approval::Pending,
                    asks: false,
                }
            }
        }
    }

    /// Puts the Access card up for `app`, which has a badge in `inner`.
    fn ask(self: &Arc<Self>, inner: &mut Inner, app: &str) {
        let Some(b) = inner.badges.get(app) else {
            return;
        };
        let ask = Ask {
            kind: access::KIND.into(),
            app_id: app.to_owned(),
            parent: String::new(),
            body: card_body(&b.name),
        };
        let me = self.clone();
        let key = app.to_owned();
        let task = tokio::spawn(async move {
            let answer = me.dialogs.ask(ask).await;
            me.answered(&key, answer).await;
        });
        inner.cards.insert(
            app.to_owned(),
            Card {
                task: task.abort_handle(),
            },
        );
    }

    async fn answered(self: &Arc<Self>, app: &str, answer: Answer) {
        // 0 is Allow; Deny and Esc are 1. Anything else is no answer: no
        // shell showed the card, and that must not deny the app for good.
        let allow = match answer.response {
            0 => true,
            1 => false,
            _ => {
                self.lock().cards.remove(app);
                return;
            }
        };
        let Some(grants) = self.grants.get() else {
            self.lock().cards.remove(app);
            return;
        };
        // No label: every app shares the one id, and its data is the id's,
        // so a name there would be the last app's. Permissions mode names
        // the app from its desktop entry.
        if let Err(err) = grants.answer(URGENT_ID, app, allow, "").await {
            tracing::warn!("badges: the permission store did not keep {app}'s answer ({err})");
            self.lock().cards.remove(app);
            return;
        }
        // The card's entry stays until the answer is in memory, so an
        // urgent update meanwhile does not ask again. The store's own
        // Changed says the same, later.
        let mut inner = self.lock();
        inner.cards.remove(app);
        inner.urgent.entry(app.to_owned()).or_insert(Urgent {
            approval: Approval::Pending,
            asks: true,
        });
        let now = if allow {
            Approval::Approved
        } else {
            Approval::Denied
        };
        self.set_urgent(&mut inner, app, now);
    }

    /// The store changed `id` of [`TABLE`]: `apps` is its entries now
    /// (every app's), `None` when the id was deleted.
    pub fn store_changed(self: &Arc<Self>, id: &str, apps: Option<&HashMap<String, Vec<String>>>) {
        if id != URGENT_ID {
            return;
        }
        let mut inner = self.lock();
        let known: Vec<String> = inner.urgent.keys().cloned().collect();
        for app in known {
            let now = Approval::from_values(apps.and_then(|a| a.get(&app)).map(Vec::as_slice));
            self.set_urgent(&mut inner, &app, now);
        }
    }

    /// `app`'s urgent approval is `now` (not for an app Nix answers).
    fn set_urgent(self: &Arc<Self>, inner: &mut Inner, app: &str, now: Approval) {
        if self.nix.contains_key(app) {
            return;
        }
        let Some(u) = inner.urgent.get_mut(app) else {
            return;
        };
        if u.approval == now && u.asks {
            return;
        }
        tracing::info!("badges: {app}'s urgent pulse is now {}", now.as_str());
        u.approval = now;
        u.asks = true;
        inner.dirty = true;
        if now == Approval::Pending {
            // Forgotten: asked again while it is urgent.
            let urgent = inner.badges.get(app).is_some_and(|b| b.fields.urgent);
            if urgent && !inner.cards.contains_key(app) {
                self.ask(inner, app);
            }
        } else if let Some(card) = inner.cards.remove(app) {
            card.task.abort();
        }
    }

    /// The connection `owner` left the bus: its badges and cards go.
    pub fn owner_gone(&self, owner: &str) {
        let mut inner = self.lock();
        inner.gone.push_front(owner.to_owned());
        inner.gone.truncate(GONE_MAX);
        inner.verified.retain(|(s, _), _| s != owner);
        inner.denied.retain(|(s, _), _| s != owner);
        let gone: Vec<String> = inner
            .badges
            .values()
            .filter(|b| b.owner == owner)
            .map(|b| b.app.clone())
            .collect();
        for app in &gone {
            inner.badges.remove(app);
            if let Some(card) = inner.cards.remove(app) {
                card.task.abort();
            }
        }
        if !gone.is_empty() {
            inner.dirty = true;
            tracing::info!("badges: {owner} left, clearing {}", gone.join(", "));
        }
    }

    fn pulses(inner: &Inner, b: &Badge) -> bool {
        b.fields.urgent
            && inner
                .urgent
                .get(&b.app)
                .is_some_and(|u| u.approval == Approval::Approved)
    }

    fn badge_json(inner: &Inner, b: &Badge) -> Value {
        let approval = inner.urgent.get(&b.app).map(|u| u.approval);
        json!({
            "app": b.app,
            "name": b.name,
            "count": b.fields.shown_count(),
            "progress": b.fields.shown_progress(),
            "urgent": b.fields.urgent,
            "urgentApproval": approval.map(Approval::as_str),
            "pulse": Self::pulses(inner, b),
            "since": b.since,
            "urgentSince": b.urgent_since,
        })
    }

    /// The badges shown, those that pulse first (the oldest urgent first),
    /// then by when each appeared.
    fn shown(inner: &Inner) -> Vec<&Badge> {
        let mut shown: Vec<&Badge> = inner
            .badges
            .values()
            .filter(|b| b.fields.active())
            .collect();
        shown.sort_by_key(|b| {
            let pulse = Self::pulses(inner, b);
            (
                !pulse,
                if pulse {
                    b.urgent_since.unwrap_or(0)
                } else {
                    0
                },
                b.since,
                b.app.clone(),
            )
        });
        shown
    }

    pub fn part(&self) -> Value {
        let inner = self.lock();
        let badges: Vec<Value> = Self::shown(&inner)
            .into_iter()
            .map(|b| Self::badge_json(&inner, b))
            .collect();
        json!({
            "server": inner.status.as_str(),
            "badges": badges,
        })
    }

    /// `badges.list`: every badge, shown or not, with its owner, and the
    /// refused claims.
    pub fn list(&self) -> Value {
        let inner = self.lock();
        let badges: Vec<Value> = inner
            .badges
            .values()
            .map(|b| {
                let mut v = Self::badge_json(&inner, b);
                v["active"] = json!(b.fields.active());
                v["owner"] = json!(b.owner);
                v["fields"] = json!({
                    "count": b.fields.count,
                    "countVisible": b.fields.count_visible,
                    "progress": b.fields.progress,
                    "progressVisible": b.fields.progress_visible,
                });
                v
            })
            .collect();
        let refused: Vec<Value> = inner
            .refused
            .iter()
            .map(|r| {
                json!({
                    "claim": r.claim,
                    "sender": r.sender,
                    "reason": r.reason,
                    "at": r.at,
                })
            })
            .collect();
        json!({
            "server": inner.status.as_str(),
            "badges": badges,
            "refused": refused,
        })
    }

    fn publish(&self) {
        let part = self.part();
        self.hub.set(PART, part);
    }

    /// Publishes if anything changed. Called every [`TICK`].
    pub fn tick(&self) {
        let dirty = std::mem::take(&mut self.lock().dirty);
        if dirty {
            self.publish();
        }
    }

    /// Ticks for as long as strata-core runs.
    pub async fn run(self: Arc<Self>) {
        let mut every = tokio::time::interval(TICK);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            self.tick();
        }
    }
}
