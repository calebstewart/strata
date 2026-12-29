//! `org.freedesktop.impl.portal.GlobalShortcuts` (#293): keys that apps
//! ask for, approved on a card, bound in Hyprland at runtime and managed
//! from the palette's Keys list and `strata shortcuts`.
//!
//! **Approval.** `BindShortcuts` binds what the app was given before
//! without asking. For anything new it shows the `shortcuts` card (the
//! Access card, #291, with a row per shortcut): each with its description
//! and the app's preferred key, a key already bound in Hyprland shown as
//! taken and never offered. The user may change a key, or approve one with
//! none. What comes back is checked again here ([`Shortcuts::problem`]):
//! the keymap may have changed while the card was up.
//!
//! **Runtime binds.** An approved shortcut with a key is a Hyprland bind
//! made with `eval` ([`hypr::Hyprland`]), apart from the nix keymap:
//! `hl.bind(combo, hl.dsp.global("strata-apps:<name>"), { description =
//! "strata-apps:<name>:<app>/<id>" })`. A config reload drops runtime
//! binds, so [`Shortcuts::sync`] binds them again on `configreloaded`, when
//! Hyprland's socket comes back and when strata-core starts. A key some
//! other bind took meanwhile is left to it (`taken`).
//!
//! **Keys pressed.** strata-core registers each shortcut with Hyprland's
//! `hyprland_global_shortcuts_v1` ([`wayland`]) under the app id
//! `strata-apps`. Hyprland sends the press on key-down and the release on
//! key-up, which become `Activated` and `Deactivated` to every live session
//! of the app that bound the shortcut, so push-to-talk works.
//!
//! **Stored by app id** in `app_shortcuts`. The frontend refuses an
//! app with no app id (1.22.1: "An app id is required"). From one that
//! lets it through, it can be approved, but only for its session, as there is
//! nothing to store it under.
//!
//! **Managed** through the `appShortcuts` part and `shortcuts.*` ([`rpc`]).
//! Rebinding or removing one changes the bind and sends `ShortcutsChanged`
//! to the app's live sessions. A removed shortcut is asked for again the
//! next time the app binds it.

pub mod dbus;
pub mod hypr;
pub mod keys;
pub mod rpc;
pub mod store;
#[cfg(test)]
mod tests;
pub mod wayland;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{json, Map, Value};
use strata_ipc::{codes, RpcError};
use zbus::zvariant::OwnedObjectPath;

use self::keys::{Invalid, Trigger};
use super::dialog::{Answer, Ask, Dialogs};
use crate::state::StateHub;
use crate::store::Store;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The card's kind in the `portalDialogs` part.
pub const KIND: &str = "shortcuts";
/// The app id strata-core registers every shortcut under, with Hyprland.
pub const APP: &str = "strata-apps";
/// How long Hyprland stays in the capture submap, at most.
pub const CAPTURE_FOR: Duration = Duration::from_secs(10);
/// Session-only shortcuts' names start here, past any rowid.
const SESSION_NAMES: u64 = 1 << 40;

/// One of Hyprland's binds (`hyprctl -j binds`), as far as matters here.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LiveBind {
    pub modmask: u32,
    pub key: String,
    pub description: String,
    pub submap: String,
    pub ignore_mods: bool,
}

impl LiveBind {
    /// The name of the strata-apps shortcut this bind is, if it is one.
    fn ours(&self) -> Option<u64> {
        let rest = self.description.strip_prefix(APP)?.strip_prefix(':')?;
        rest.split(':').next()?.parse().ok()
    }
}

/// The runtime binds, in Hyprland.
pub trait Binder: Send + Sync {
    fn binds(&self) -> BoxFuture<'_, Result<Vec<LiveBind>, String>>;
    fn bind<'a>(
        &'a self,
        name: u64,
        trigger: &'a Trigger,
        description: &'a str,
    ) -> BoxFuture<'a, Result<(), String>>;
    /// Unbinds `trigger` only while the bind there is the shortcut `name`'s.
    fn unbind<'a>(&'a self, name: u64, trigger: &'a Trigger) -> BoxFuture<'a, Result<(), String>>;
    /// Into the capture submap (no binds but Escape) or back out.
    fn capture(&self, on: bool) -> BoxFuture<'_, Result<(), String>>;
}

/// The shortcuts registered with Hyprland's global shortcuts protocol.
pub trait Keys: Send + Sync {
    fn register(&self, name: u64, description: &str, trigger: &str);
    fn unregister(&self, name: u64);
    /// Whether the shortcuts are registered with Hyprland now: without it,
    /// a bound key reaches no app.
    fn connected(&self) -> bool;
}

/// The interface's signals, to a session.
pub trait Emitter: Send + Sync {
    fn activated<'a>(
        &'a self,
        session: &'a OwnedObjectPath,
        id: &'a str,
        timestamp: u64,
        down: bool,
    ) -> BoxFuture<'a, ()>;
    fn changed<'a>(
        &'a self,
        session: &'a OwnedObjectPath,
        shortcuts: Vec<Bound>,
    ) -> BoxFuture<'a, ()>;
}

/// A shortcut as the app is told it: id, description, trigger
/// description (empty with no key).
#[derive(Debug, Clone, PartialEq)]
pub struct Bound {
    pub id: String,
    pub description: String,
    pub trigger: String,
}

/// A shortcut the app asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Requested {
    pub id: String,
    pub description: String,
    pub preferred: String,
}

/// Where an approved shortcut's key stands.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    NoKey,
    Bound,
    /// Another bind has the key: who.
    Taken(String),
    /// Hyprland refused, or is away.
    Failed,
}

#[derive(Debug, Clone)]
struct Entry {
    name: u64,
    app_id: String,
    id: String,
    description: String,
    trigger: Option<Trigger>,
    /// Session-only (no app id): the session it belongs to.
    session: Option<OwnedObjectPath>,
    state: State,
}

impl Entry {
    fn bind_description(&self) -> String {
        format!("{APP}:{}:{}/{}", self.name, self.app_id, self.id)
    }

    fn bound(&self) -> Bound {
        Bound {
            id: self.id.clone(),
            description: self.description.clone(),
            trigger: self
                .trigger
                .as_ref()
                .map(Trigger::display)
                .unwrap_or_default(),
        }
    }
}

struct Session {
    app_id: String,
    /// The frontend connection that made it.
    owner: Option<String>,
    /// The shortcut ids it bound.
    bound: BTreeSet<String>,
}

#[derive(Default)]
struct Inner {
    entries: BTreeMap<u64, Entry>,
    sessions: HashMap<OwnedObjectPath, Session>,
    next_session_name: u64,
    capture: u64,
}

/// Why a key cannot be given to a shortcut.
#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    Invalid(Invalid),
    Taken(String),
}

impl Problem {
    fn view(&self) -> Value {
        match self {
            Self::Invalid(i) => json!({ "problem": i.as_str() }),
            Self::Taken(by) => json!({ "problem": "taken", "takenBy": by }),
        }
    }
}

pub struct Shortcuts {
    store: Option<Store>,
    hub: Arc<StateHub>,
    binder: Arc<dyn Binder>,
    keys: Arc<dyn Keys>,
    emitter: Mutex<Option<Arc<dyn Emitter>>>,
    inner: Mutex<Inner>,
    /// One sync, rebind or removal at a time, so binds and state agree.
    work: tokio::sync::Mutex<()>,
}

impl Shortcuts {
    /// Loads what was approved (`store` is None in tests that need no
    /// database) and registers it; [`Self::sync`] binds it.
    pub fn new(
        store: Option<Store>,
        hub: Arc<StateHub>,
        binder: Arc<dyn Binder>,
        keys: Arc<dyn Keys>,
    ) -> Arc<Self> {
        let rows = match &store {
            Some(s) => store::load(&s.conn()).unwrap_or_else(|err| {
                tracing::warn!("shortcuts: cannot read app_shortcuts: {err}");
                Vec::new()
            }),
            None => Vec::new(),
        };
        let mut inner = Inner {
            next_session_name: SESSION_NAMES,
            ..Default::default()
        };
        for row in rows {
            let state = if row.trigger.is_some() {
                State::Failed
            } else {
                State::NoKey
            };
            inner.entries.insert(
                row.name,
                Entry {
                    name: row.name,
                    app_id: row.app_id,
                    id: row.shortcut_id,
                    description: row.description,
                    trigger: row.trigger,
                    session: None,
                    state,
                },
            );
        }
        let this = Arc::new(Self {
            store,
            hub,
            binder,
            keys,
            emitter: Mutex::new(None),
            inner: Mutex::new(inner),
            work: tokio::sync::Mutex::new(()),
        });
        for e in this.lock().entries.values() {
            this.register(e);
        }
        this.publish();
        this
    }

    pub fn attach(&self, emitter: Arc<dyn Emitter>) {
        *self.emitter.lock().unwrap_or_else(|e| e.into_inner()) = Some(emitter);
    }

    fn emitter(&self) -> Option<Arc<dyn Emitter>> {
        self.emitter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn register(&self, e: &Entry) {
        let trigger = e.trigger.as_ref().map(Trigger::display).unwrap_or_default();
        let description = if e.app_id.is_empty() {
            e.description.clone()
        } else {
            format!("{}: {}", e.app_id, e.description)
        };
        self.keys.register(e.name, &description, &trigger);
    }

    // --- sessions --------------------------------------------------------

    pub fn create_session(&self, path: OwnedObjectPath, app_id: String, owner: Option<String>) {
        self.lock().sessions.insert(
            path,
            Session {
                app_id,
                owner,
                bound: BTreeSet::new(),
            },
        );
        self.publish();
    }

    /// The session's app id, if `sender` may use it.
    fn session_app(&self, path: &OwnedObjectPath, sender: Option<&str>) -> Option<String> {
        let inner = self.lock();
        let s = inner.sessions.get(path)?;
        match (&s.owner, sender) {
            (Some(owner), Some(sender)) if owner != sender => None,
            _ => Some(s.app_id.clone()),
        }
    }

    /// The session ended: its session-only shortcuts go.
    pub async fn end_session(&self, path: &OwnedObjectPath) {
        let _work = self.work.lock().await;
        let gone: Vec<Entry> = {
            let mut inner = self.lock();
            inner.sessions.remove(path);
            let names: Vec<u64> = inner
                .entries
                .values()
                .filter(|e| e.session.as_ref() == Some(path))
                .map(|e| e.name)
                .collect();
            names
                .into_iter()
                .filter_map(|n| inner.entries.remove(&n))
                .collect()
        };
        for e in &gone {
            self.drop_bind(e).await;
        }
        self.publish();
    }

    // --- BindShortcuts ---------------------------------------------------

    /// What `BindShortcuts` does: binds the app's known shortcuts, asks for
    /// the new ones, and returns what the session has bound. `None` when
    /// the user denied (1); `Err` for anything else (2).
    pub async fn bind_shortcuts(
        self: &Arc<Self>,
        dialogs: &Dialogs,
        session: &OwnedObjectPath,
        sender: Option<&str>,
        requested: Vec<Requested>,
        parent: String,
    ) -> Result<Option<Vec<Bound>>, ()> {
        let app_id = self.session_app(session, sender).ok_or(())?;
        let mut seen = BTreeSet::new();
        let requested: Vec<Requested> = requested
            .into_iter()
            .filter(|r| !r.id.is_empty() && seen.insert(r.id.clone()))
            .collect();
        let new: Vec<Requested> = {
            let mut inner = self.lock();
            let mut new = Vec::new();
            for r in &requested {
                match find_mut(&mut inner, &app_id, session, &r.id) {
                    Some(e) => {
                        // The app may describe it anew.
                        if !r.description.is_empty() && e.description != r.description {
                            e.description = r.description.clone();
                            if e.session.is_none() {
                                if let Some(s) = &self.store {
                                    let _ =
                                        store::set_description(&s.conn(), e.name, &e.description);
                                }
                            }
                        }
                    }
                    None => new.push(r.clone()),
                }
            }
            new
        };

        if !new.is_empty() {
            let live = self.binder.binds().await.map_err(|err| {
                tracing::warn!("shortcuts: cannot read Hyprland's binds: {err}");
            })?;
            let body = self.card(&new, &live, &app_id);
            let answer = dialogs
                .ask(Ask {
                    kind: KIND.into(),
                    app_id: app_id.clone(),
                    parent,
                    body,
                })
                .await;
            match answer.response {
                0 => {
                    // In a task of its own: a Close from the frontend drops
                    // this call, and an approval cut off between the store
                    // and memory would leave a row nothing knows about.
                    let this = self.clone();
                    let (app, path) = (app_id.clone(), session.clone());
                    let approve =
                        tokio::spawn(async move { this.approve(&app, &path, &new, &answer).await });
                    let _ = approve.await;
                }
                1 => return Ok(None),
                _ => return Err(()),
            }
        }

        let bound = {
            let mut inner = self.lock();
            let mut out = Vec::new();
            let mut ids = Vec::new();
            for r in &requested {
                if let Some(e) = find_mut(&mut inner, &app_id, session, &r.id) {
                    out.push(e.bound());
                    ids.push(r.id.clone());
                }
            }
            if let Some(s) = inner.sessions.get_mut(session) {
                s.bound.extend(ids);
            }
            out
        };
        self.publish();
        Ok(Some(bound))
    }

    /// The card's body: one row per new shortcut, its preferred key and
    /// whether it can have it.
    fn card(&self, new: &[Requested], live: &[LiveBind], app_id: &str) -> Value {
        let inner = self.lock();
        let rows: Vec<Value> = new
            .iter()
            .map(|r| {
                let mut row = json!({
                    "id": r.id,
                    "description": if r.description.is_empty() { &r.id } else { &r.description },
                    "preferred": r.preferred,
                    "key": "",
                    "display": "",
                });
                if !r.preferred.is_empty() {
                    match Trigger::parse(&r.preferred) {
                        Ok(t) => {
                            row["key"] = json!(t.combo());
                            row["display"] = json!(t.display());
                            if let Some(p) = problem(&inner, live, &t, None) {
                                merge(&mut row, p.view());
                            }
                        }
                        Err(i) => merge(&mut row, Problem::Invalid(i).view()),
                    }
                }
                row
            })
            .collect();
        json!({ "persistent": !app_id.is_empty(), "shortcuts": rows })
    }

    /// Stores and binds what the card approved: `results.shortcuts`, an
    /// object of id to Hyprland combo (`""`: approved with no key). Ids not
    /// asked for are ignored; a key that is unreadable or taken by now
    /// leaves that shortcut approved with no key.
    async fn approve(
        &self,
        app_id: &str,
        session: &OwnedObjectPath,
        new: &[Requested],
        answer: &Answer,
    ) {
        let _work = self.work.lock().await;
        // 3: an app with no id whose session ended while the card was up
        // has nothing left to bind for.
        if app_id.is_empty() && !self.lock().sessions.contains_key(session) {
            return;
        }
        let approved = answer
            .results
            .get("shortcuts")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let live = self.binder.binds().await.unwrap_or_default();
        for r in new {
            let Some(key) = approved.get(&r.id) else {
                continue;
            };
            let key = key.as_str().unwrap_or("");
            let trigger = if key.is_empty() {
                None
            } else {
                match Trigger::parse(key) {
                    Ok(t) => match self.problem(&live, &t, None) {
                        None => Some(t),
                        Some(p) => {
                            tracing::warn!(
                                "shortcuts: {app_id}/{}: {} cannot be had ({p:?}); approved with no key",
                                r.id,
                                t.display()
                            );
                            None
                        }
                    },
                    Err(_) => None,
                }
            };
            let description = if r.description.is_empty() {
                r.id.clone()
            } else {
                r.description.clone()
            };
            let name = if app_id.is_empty() {
                let mut inner = self.lock();
                let n = inner.next_session_name;
                inner.next_session_name += 1;
                n
            } else {
                let Some(s) = &self.store else {
                    continue;
                };
                match store::insert(&s.conn(), app_id, &r.id, &description, trigger.as_ref()) {
                    Ok(n) => n,
                    Err(err) => {
                        tracing::warn!("shortcuts: cannot store {app_id}/{}: {err}", r.id);
                        continue;
                    }
                }
            };
            let mut entry = Entry {
                name,
                app_id: app_id.to_owned(),
                id: r.id.clone(),
                description,
                trigger,
                session: app_id.is_empty().then(|| session.clone()),
                state: State::NoKey,
            };
            self.register(&entry);
            entry.state = self.make_bind(&entry).await;
            self.lock().entries.insert(name, entry);
        }
    }

    async fn make_bind(&self, e: &Entry) -> State {
        let Some(t) = &e.trigger else {
            return State::NoKey;
        };
        match self.binder.bind(e.name, t, &e.bind_description()).await {
            Ok(()) => State::Bound,
            Err(err) => {
                tracing::warn!("shortcuts: cannot bind {}: {err}", t.display());
                State::Failed
            }
        }
    }

    /// Unbinds (only if the bind is still this shortcut's: whatever its
    /// state says, a bind from before a restart may be there) and
    /// unregisters.
    async fn drop_bind(&self, e: &Entry) {
        if let Some(t) = &e.trigger {
            if let Err(err) = self.binder.unbind(e.name, t).await {
                tracing::warn!("shortcuts: cannot unbind {}: {err}", t.display());
            }
        }
        self.keys.unregister(e.name);
    }

    // --- Hyprland ----------------------------------------------------------

    /// Brings Hyprland in line with what is approved: binds what is
    /// missing, unless another bind has taken its key since.
    pub async fn sync(&self) {
        let _work = self.work.lock().await;
        let live = match self.binder.binds().await {
            Ok(live) => live,
            Err(err) => {
                tracing::debug!("shortcuts: no sync, Hyprland is away: {err}");
                return;
            }
        };
        let ours: BTreeSet<u64> = live.iter().filter_map(LiveBind::ours).collect();
        // Binds of shortcuts that are gone (removed while Hyprland was away,
        // or left by an earlier run): unbound, so they hold no key.
        let orphans: Vec<(u64, Trigger)> = {
            let inner = self.lock();
            live.iter()
                .filter(|b| b.submap.is_empty())
                .filter_map(|b| b.ours().map(|n| (n, b)))
                .filter(|(n, _)| !inner.entries.contains_key(n))
                .map(|(n, b)| {
                    (
                        n,
                        Trigger {
                            mods: b.modmask & !(2 | 16),
                            key: b.key.clone(),
                        },
                    )
                })
                .collect()
        };
        for (n, t) in orphans {
            if let Err(err) = self.binder.unbind(n, &t).await {
                tracing::warn!("shortcuts: cannot unbind {}: {err}", t.display());
            }
        }
        let todo: Vec<Entry> = self.lock().entries.values().cloned().collect();
        for e in todo {
            let state = match &e.trigger {
                None => State::NoKey,
                Some(_) if ours.contains(&e.name) => State::Bound,
                Some(t) => match self.problem(&live, t, Some(e.name)) {
                    Some(Problem::Taken(by)) => State::Taken(by),
                    Some(Problem::Invalid(_)) => State::Failed,
                    None => self.make_bind(&e).await,
                },
            };
            if let Some(entry) = self.lock().entries.get_mut(&e.name) {
                entry.state = state;
            }
        }
        self.publish();
    }

    /// A key went down or up (Hyprland's protocol, in [`wayland`]).
    pub async fn key(&self, name: u64, down: bool, timestamp: u64) {
        let targets: Vec<(OwnedObjectPath, String)> = {
            let inner = self.lock();
            let Some(e) = inner.entries.get(&name) else {
                return;
            };
            inner
                .sessions
                .iter()
                .filter(|(path, s)| match &e.session {
                    Some(own) => own == *path,
                    None => s.app_id == e.app_id,
                } && s.bound.contains(&e.id))
                .map(|(path, _)| (path.clone(), e.id.clone()))
                .collect()
        };
        let Some(emitter) = self.emitter() else {
            return;
        };
        for (path, id) in targets {
            emitter.activated(&path, &id, timestamp, down).await;
        }
    }

    // --- management --------------------------------------------------------

    /// Whether `key` could be given to the shortcut `name` (or a new one).
    pub async fn check(&self, key: &str, name: Option<u64>) -> Value {
        let trigger = match Trigger::parse(key) {
            Ok(t) => t,
            Err(i) => return Problem::Invalid(i).view(),
        };
        let live = self.binder.binds().await.unwrap_or_default();
        let mut out = json!({ "key": trigger.combo(), "display": trigger.display() });
        if let Some(p) = self.problem(&live, &trigger, name) {
            merge(&mut out, p.view());
        }
        out
    }

    /// Gives the shortcut `name` another key, or none.
    pub async fn rebind(&self, name: u64, key: Option<&str>) -> Result<Value, RpcError> {
        let _work = self.work.lock().await;
        let trigger = match key.filter(|k| !k.is_empty()) {
            None => None,
            Some(k) => Some(Trigger::parse(k).map_err(|i| {
                RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{k} cannot be a shortcut ({})", i.as_str()),
                )
            })?),
        };
        let old = self
            .lock()
            .entries
            .get(&name)
            .cloned()
            .ok_or_else(|| not_found(name))?;
        if let Some(t) = &trigger {
            let live = self.binder.binds().await.map_err(hyprland_away)?;
            if let Some(Problem::Taken(by)) = self.problem(&live, t, Some(name)) {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{} is taken by {by}", t.display()),
                ));
            }
        }
        // The store first: if it fails, the old key is still bound and
        // registered, as the entry says.
        if old.session.is_none() {
            if let Some(s) = &self.store {
                store::set_trigger(&s.conn(), name, trigger.as_ref())
                    .map_err(|err| RpcError::new(codes::INTERNAL_ERROR, err.to_string()))?;
            }
        }
        self.drop_bind(&old).await;
        let mut e = old;
        e.trigger = trigger;
        self.register(&e);
        e.state = self.make_bind(&e).await;
        let view = view(&e, &self.lock(), self.keys.connected());
        self.lock().entries.insert(name, e.clone());
        self.changed(&e.app_id, e.session.as_ref()).await;
        self.publish();
        Ok(view)
    }

    /// Removes shortcuts: unbinds them, forgets the approval, and tells
    /// the app's sessions. Returns how many went.
    pub async fn remove(&self, names: &[u64]) -> usize {
        let _work = self.work.lock().await;
        let gone: Vec<Entry> = {
            let mut inner = self.lock();
            let gone: Vec<Entry> = names
                .iter()
                .filter_map(|n| inner.entries.remove(n))
                .collect();
            for e in &gone {
                for (path, s) in inner.sessions.iter_mut() {
                    let theirs = match &e.session {
                        Some(own) => own == path,
                        None => s.app_id == e.app_id,
                    };
                    if theirs {
                        s.bound.remove(&e.id);
                    }
                }
            }
            gone
        };
        let mut apps: Vec<(String, Option<OwnedObjectPath>)> = Vec::new();
        for e in &gone {
            self.drop_bind(e).await;
            if e.session.is_none() {
                if let Some(s) = &self.store {
                    if let Err(err) = store::delete(&s.conn(), e.name) {
                        tracing::warn!("shortcuts: cannot forget {}/{}: {err}", e.app_id, e.id);
                    }
                }
            }
            let app = (e.app_id.clone(), e.session.clone());
            if !apps.contains(&app) {
                apps.push(app);
            }
        }
        for (app, session) in apps {
            self.changed(&app, session.as_ref()).await;
        }
        self.publish();
        gone.len()
    }

    /// Names by app id and shortcut id (`id` None: all of the app's).
    pub fn find(&self, app_id: &str, id: Option<&str>) -> Vec<u64> {
        self.lock()
            .entries
            .values()
            .filter(|e| e.app_id == app_id && id.is_none_or(|id| e.id == id))
            .map(|e| e.name)
            .collect()
    }

    /// `ShortcutsChanged` to the app's live sessions, each with what it
    /// has bound.
    async fn changed(&self, app_id: &str, only: Option<&OwnedObjectPath>) {
        let Some(emitter) = self.emitter() else {
            return;
        };
        let sends: Vec<(OwnedObjectPath, Vec<Bound>)> = {
            let inner = self.lock();
            inner
                .sessions
                .iter()
                .filter(|(path, s)| match only {
                    Some(own) => own == *path,
                    None => s.app_id == app_id,
                })
                .map(|(path, s)| {
                    let list = s
                        .bound
                        .iter()
                        .filter_map(|id| {
                            inner.entries.values().find(|e| {
                                e.id == *id
                                    && e.app_id == s.app_id
                                    && e.session.as_ref().is_none_or(|own| own == path)
                            })
                        })
                        .map(Entry::bound)
                        .collect();
                    (path.clone(), list)
                })
                .collect()
        };
        for (path, list) in sends {
            emitter.changed(&path, list).await;
        }
    }

    /// The shortcuts a session has bound (`ListShortcuts`).
    pub fn list_session(
        &self,
        session: &OwnedObjectPath,
        sender: Option<&str>,
    ) -> Option<Vec<Bound>> {
        let app_id = self.session_app(session, sender)?;
        let mut inner = self.lock();
        let ids: Vec<String> = inner.sessions.get(session)?.bound.iter().cloned().collect();
        Some(
            ids.iter()
                .filter_map(|id| find_mut(&mut inner, &app_id, session, id).map(|e| e.bound()))
                .collect(),
        )
    }

    /// `ConfigureShortcuts`: the palette's Keys list, for the app.
    pub fn configure(&self, session: &OwnedObjectPath, sender: Option<&str>) {
        if let Some(app_id) = self.session_app(session, sender) {
            self.hub
                .emit("shortcuts.configure", json!({ "appId": app_id }));
        }
    }

    /// Into the capture submap, or out; out on its own after
    /// [`CAPTURE_FOR`].
    pub async fn capture(self: &Arc<Self>, on: bool) -> Result<(), RpcError> {
        let generation = {
            let mut inner = self.lock();
            inner.capture += 1;
            inner.capture
        };
        self.binder
            .capture(on)
            .await
            .map_err(|err| RpcError::new(codes::HYPRLAND_FAILED, err))?;
        if on {
            let this = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(CAPTURE_FOR).await;
                if this.lock().capture == generation {
                    if let Err(err) = this.binder.capture(false).await {
                        tracing::warn!("shortcuts: cannot leave the capture submap: {err}");
                    }
                    // The shell stops waiting for a key: the next one goes
                    // to the keymap again.
                    this.hub.emit("shortcuts.captureEnded", json!({}));
                }
            });
        }
        Ok(())
    }

    // --- the part ----------------------------------------------------------

    pub fn list(&self) -> Value {
        let connected = self.keys.connected();
        let inner = self.lock();
        Value::Array(
            inner
                .entries
                .values()
                .map(|e| view(e, &inner, connected))
                .collect(),
        )
    }

    /// Publishes the part again (also when the registration with Hyprland
    /// comes or goes).
    pub fn publish(&self) {
        self.hub.set("appShortcuts", self.list());
    }

    /// [`problem`], with the lock taken and let go before anything awaits.
    fn problem(
        &self,
        live: &[LiveBind],
        trigger: &Trigger,
        except: Option<u64>,
    ) -> Option<Problem> {
        problem(&self.lock(), live, trigger, except)
    }
}

/// An approved shortcut of `app_id` (stored), or of `session` (no app id).
fn find_mut<'a>(
    inner: &'a mut Inner,
    app_id: &str,
    session: &OwnedObjectPath,
    id: &str,
) -> Option<&'a mut Entry> {
    inner.entries.values_mut().find(|e| {
        e.id == id
            && e.app_id == app_id
            && match &e.session {
                Some(own) => own == session,
                None => !app_id.is_empty(),
            }
    })
}

/// Who has `trigger`, if anyone but the shortcut `except`: a Hyprland bind
/// in the main keymap, or another approved shortcut.
fn problem(
    inner: &Inner,
    live: &[LiveBind],
    trigger: &Trigger,
    except: Option<u64>,
) -> Option<Problem> {
    for b in live.iter().filter(|b| b.submap.is_empty()) {
        if !trigger.taken_by(b.modmask, &b.key, b.ignore_mods) {
            continue;
        }
        if let Some(n) = b.ours() {
            if Some(n) == except {
                continue;
            }
            return Some(Problem::Taken(match inner.entries.get(&n) {
                Some(e) => owner_label(e),
                None => "another app".into(),
            }));
        }
        let by = match b.description.strip_prefix("strata:") {
            Some(name) => name.to_owned(),
            None if !b.description.is_empty() => b.description.clone(),
            None => "a Hyprland bind".to_owned(),
        };
        return Some(Problem::Taken(by));
    }
    inner
        .entries
        .values()
        .find(|e| {
            Some(e.name) != except
                && e.trigger
                    .as_ref()
                    .is_some_and(|t| trigger.taken_by(t.mods, &t.key, false))
        })
        .map(|e| Problem::Taken(owner_label(e)))
}

fn owner_label(e: &Entry) -> String {
    let app = if e.app_id.is_empty() {
        "an app"
    } else {
        &e.app_id
    };
    format!("{app}: {}", e.description)
}

fn merge(into: &mut Value, from: Value) {
    if let (Some(a), Value::Object(b)) = (into.as_object_mut(), from) {
        a.extend(b);
    }
}

fn view(e: &Entry, inner: &Inner, connected: bool) -> Value {
    let (state, taken_by) = match &e.state {
        State::NoKey => ("nokey", None),
        // Bound, but Hyprland would tell no one: not working.
        State::Bound if !connected => ("unregistered", None),
        State::Bound => ("bound", None),
        State::Taken(by) => ("taken", Some(by.clone())),
        State::Failed => ("failed", None),
    };
    let live = inner.sessions.iter().any(|(path, s)| {
        s.bound.contains(&e.id)
            && match &e.session {
                Some(own) => own == path,
                None => s.app_id == e.app_id,
            }
    });
    let mut v = Map::new();
    v.insert("name".into(), json!(e.name));
    v.insert("appId".into(), json!(e.app_id));
    v.insert("id".into(), json!(e.id));
    v.insert("description".into(), json!(e.description));
    v.insert("key".into(), json!(e.trigger.as_ref().map(Trigger::combo)));
    v.insert(
        "display".into(),
        json!(e.trigger.as_ref().map(Trigger::display)),
    );
    v.insert("state".into(), json!(state));
    if let Some(by) = taken_by {
        v.insert("takenBy".into(), json!(by));
    }
    v.insert("stored".into(), json!(e.session.is_none()));
    v.insert("live".into(), json!(live));
    Value::Object(v)
}

fn not_found(name: u64) -> RpcError {
    RpcError::new(codes::NOT_FOUND, format!("no app shortcut {name}"))
}

fn hyprland_away(err: String) -> RpcError {
    RpcError::new(codes::HYPRLAND_UNAVAILABLE, err)
}
