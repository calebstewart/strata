//! `art.calebstew.Strata.Projects1` (#554, phase 1): strata's projects for
//! any app, over the session bus (docs/external-projects.md).
//!
//! An app calls `Register(app_id)` once per connection, then `List` and
//! `Active`, and hears `ProjectsChanged` and `ActiveChanged` on its own
//! connection. strata never calls the app.
//!
//! **Identity** is the same as for tiles, commands and badges: the app names
//! its app id, and the claim is checked ([`crate::extapp::check_claim`]).
//! One app id a connection, one connection an app id ([`Refused::InUse`]),
//! until the connection leaves the bus.
//!
//! **Approval.** Reading needs one grant per app, in the XDG permission
//! store: table [`TABLE`], id [`GRANT_ID`], the app id as the app, `["yes"]`
//! or `["no"]`. The id is every app's, so no label is kept (as badges do):
//! Permissions mode names the app from its desktop entry. The first
//! `Register` of an app with no answer puts the Access card up; Allow and
//! Deny are stored, Esc denies, and a card no shell showed is no answer (the
//! app asks again at its next `Register`). A store that does not answer
//! leaves the app pending, with no card. At most [`PENDING_APPS_MAX`] apps
//! wait at once. `programs.strata.permissions.projects."<app-id>"` answers
//! in Nix, held in memory.
//!
//! **What an app reads** is a [`Record`] per project: an opaque id, the
//! name, the path, whether it is open, in front, or Home, its colour as
//! `#rrggbb` and when it was last opened. Workspaces, monitors, window and
//! terminal counts and the agents' per-project settings stay private, so
//! strata can change them.
//!
//! **Where it comes from.** The `projects` and `hyprland` parts
//! ([`Projects::follow`]), and the project hues of theme.json
//! (`projectColours`), read at start and on `theme.reload`.
//!
//! **Signals** go to each registered, approved connection only, at most once
//! per [`TICK`] each, and only when the public record (or the project in
//! front) changed.

pub mod dbus;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use tokio::task::AbortHandle;

use crate::extapp::{clip, Approval, BoxFuture, Grants};
use crate::portal::access::{self, Dialog};
use crate::portal::dialog::{Answer, Ask, Dialogs};
use crate::state::StateHub;

pub const NAME: &str = "art.calebstew.Strata.Projects";
pub const PATH: &str = "/art/calebstew/Strata/Projects";
pub const INTERFACE: &str = "art.calebstew.Strata.Projects1";
pub const VERSION: u32 = 1;
/// The permission store table the grants are kept in.
pub const TABLE: &str = "strata-projects";
/// The one id of [`TABLE`]; each app has its entry under it.
pub const GRANT_ID: &str = "projects";
/// Projects listed at most; the rest are left out.
pub const PROJECTS_MAX: usize = 256;
pub const NAME_MAX: usize = 64;
pub const APP_NAME_MAX: usize = 48;
/// Apps waiting for an answer at once.
pub const PENDING_APPS_MAX: usize = 8;
/// Signals go out at most this often, per kind.
pub const TICK: Duration = Duration::from_millis(100);
pub const CARD_TITLE_PREFIX: &str = "Let ";

/// One project, as an app sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub name: String,
    pub path: String,
    pub open: bool,
    pub active: bool,
    pub home: bool,
    /// `#rrggbb`; `None` while closed, and for Home.
    pub color: Option<String>,
    /// Unix seconds; `None` if never opened.
    pub last_opened: Option<i64>,
}

/// The project in front: the `hyprland` part's `activeProject`, as an id,
/// or `""`.
pub fn active_of(hyprland: &Value) -> String {
    hyprland
        .get("activeProject")
        .and_then(Value::as_i64)
        .map(|id| id.to_string())
        .unwrap_or_default()
}

/// The records of the `projects` part, with `colours` (theme.json's
/// `projectColours`) for the colour indexes: open first, then the most
/// recently opened, then by id; at most [`PROJECTS_MAX`].
pub fn records_of(projects: &Value, colours: &[String]) -> Vec<Record> {
    let Some(list) = projects.as_array() else {
        return Vec::new();
    };
    let mut out: Vec<Record> = list
        .iter()
        .filter_map(|p| {
            let id = p.get("id")?.as_i64()?;
            let home = p.get("home").and_then(Value::as_bool).unwrap_or(false);
            let open = p.get("open").and_then(Value::as_bool).unwrap_or(false);
            let color = if home {
                None
            } else {
                p.get("color")
                    .and_then(Value::as_i64)
                    .and_then(|i| colour(colours, i))
            };
            Some(Record {
                id: id.to_string(),
                name: clip(
                    p.get("name").and_then(Value::as_str).unwrap_or(""),
                    NAME_MAX,
                ),
                path: p.get("path").and_then(Value::as_str)?.to_owned(),
                open,
                active: p.get("active").and_then(Value::as_bool).unwrap_or(false),
                home,
                color,
                last_opened: p.get("lastOpenedAt").and_then(Value::as_i64),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.open
            .cmp(&a.open)
            .then(b.last_opened.cmp(&a.last_opened))
            .then(
                a.id.parse::<i64>()
                    .unwrap_or(0)
                    .cmp(&b.id.parse::<i64>().unwrap_or(0)),
            )
    });
    out.truncate(PROJECTS_MAX);
    out
}

/// A colour index as the shell's `Theme.projectColor` takes it: modulo the
/// number of hues.
fn colour(colours: &[String], index: i64) -> Option<String> {
    let n = i64::try_from(colours.len()).ok().filter(|n| *n > 0)?;
    let i = usize::try_from(index.rem_euclid(n)).ok()?;
    colours.get(i).cloned()
}

fn is_hex_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// theme.json's `projectColours`, as `#rrggbb` in lower case. None when the
/// file cannot be read or holds none (the colours are then left out).
pub fn read_colours(path: &Path) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ThemeFile {
        #[serde(default)]
        project_colours: Vec<String>,
    }
    let text = std::fs::read_to_string(path)
        .inspect_err(|err| tracing::debug!("projects bus: {}: {err}", path.display()))
        .ok()?;
    let file: ThemeFile = serde_json::from_str(&text)
        .inspect_err(|err| tracing::warn!("projects bus: {}: {err}", path.display()))
        .ok()?;
    Some(
        file.project_colours
            .into_iter()
            .filter(|c| is_hex_colour(c))
            .map(|c| c.to_ascii_lowercase())
            .collect(),
    )
}

/// What the app is told it may not do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    InUse(String),
    NotRegistered(String),
    NotApproved(String),
    TooMany(String),
}

/// The signals, each to one connection.
pub trait Signals: Send + Sync {
    fn approval<'a>(&'a self, owner: &'a str, approval: Approval) -> BoxFuture<'a, ()>;
    fn projects_changed<'a>(&'a self, owner: &'a str, records: &'a [Record]) -> BoxFuture<'a, ()>;
    fn active_changed<'a>(&'a self, owner: &'a str, project: &'a str) -> BoxFuture<'a, ()>;
}

/// The Access card's body for `name`. A sandboxed app is not told it may
/// open terminals: it may not (Projects1's `OpenTerminal`).
pub fn card_body(name: &str, sandboxed: bool) -> Value {
    let mut lines = vec![
        "Names and folders of your projects, and which one is in front".to_owned(),
        format!("Bring a project to the front when you click something of {name}’s"),
        "Put its own windows in a project, and add its folders to the file chooser".to_owned(),
    ];
    if !sandboxed {
        lines.push("Open a terminal in a project".to_owned());
    }
    Dialog {
        title: format!("{CARD_TITLE_PREFIX}{name} see your projects?"),
        subtitle: String::new(),
        body: lines.join("\n"),
        grant_label: "Allow".into(),
        deny_label: "Deny".into(),
        icon: String::new(),
        modal: true,
        choices: Vec::new(),
    }
    .view()
}

struct App {
    owner: String,
    name: String,
    approval: Approval,
    /// Named in Nix: approved or denied, and the store is not asked.
    nix: bool,
    /// Whether the store answered, so an answer can be kept.
    asks: bool,
    sandboxed: bool,
    /// The Access card, while it is up.
    card: Option<AbortHandle>,
}

impl App {
    fn drop_card(&mut self) {
        if let Some(card) = self.card.take() {
            card.abort();
        }
    }
}

#[derive(Default)]
struct Inner {
    apps: BTreeMap<String, App>,
    /// The `projects` part as last seen, kept for a colour change.
    projects: Value,
    records: Vec<Record>,
    active: String,
    /// What the last signals said.
    sent_records: Vec<Record>,
    sent_active: String,
    /// Bumped by every store change of [`GRANT_ID`], so a `Register` that
    /// read the store while one came in reads it again.
    store_changes: u64,
}

pub struct Projects {
    dialogs: Arc<Dialogs>,
    /// The app ids named in Nix: `true` approved, `false` denied.
    nix: HashMap<String, bool>,
    /// theme.json, for the project hues.
    theme: Option<PathBuf>,
    colours: Mutex<Vec<String>>,
    inner: Mutex<Inner>,
    grants: OnceLock<Arc<dyn Grants>>,
    signals: OnceLock<Arc<dyn Signals>>,
}

impl Projects {
    pub fn new(
        dialogs: Arc<Dialogs>,
        nix: impl IntoIterator<Item = (String, bool)>,
        theme: Option<PathBuf>,
    ) -> Arc<Self> {
        let colours = theme.as_deref().and_then(read_colours).unwrap_or_default();
        Arc::new(Self {
            dialogs,
            nix: nix.into_iter().collect(),
            theme,
            colours: Mutex::new(colours),
            inner: Mutex::new(Inner::default()),
            grants: OnceLock::new(),
            signals: OnceLock::new(),
        })
    }

    pub fn attach(&self, grants: Arc<dyn Grants>, signals: Arc<dyn Signals>) {
        let _ = self.grants.set(grants);
        let _ = self.signals.set(signals);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The `projects` part is now `projects`.
    pub fn set_projects(&self, projects: &Value) {
        let colours = self
            .colours
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let records = records_of(projects, &colours);
        let mut inner = self.lock();
        inner.projects = projects.clone();
        inner.records = records;
    }

    /// The `hyprland` part is now `hyprland`.
    pub fn set_hyprland(&self, hyprland: &Value) {
        self.lock().active = active_of(hyprland);
    }

    /// The project hues are now `colours`.
    pub fn set_colours(&self, colours: Vec<String>) {
        *self.colours.lock().unwrap_or_else(|e| e.into_inner()) = colours.clone();
        let mut inner = self.lock();
        inner.records = records_of(&inner.projects, &colours);
    }

    /// Reads theme.json's hues again (after `theme.reload`). A file that
    /// cannot be read keeps the hues as they were.
    pub async fn reload_colours(&self) {
        let Some(path) = self.theme.clone() else {
            return;
        };
        if let Ok(Some(colours)) = tokio::task::spawn_blocking(move || read_colours(&path)).await {
            self.set_colours(colours);
        }
    }

    /// Follows the `projects` and `hyprland` parts for as long as strata-core
    /// runs.
    pub async fn follow(self: Arc<Self>, hub: Arc<StateHub>) {
        loop {
            let (mut rx, snapshot) = hub.subscribe();
            if let Some(p) = snapshot.parts.get("projects") {
                self.set_projects(p);
            }
            if let Some(h) = snapshot.parts.get("hyprland") {
                self.set_hyprland(h);
            }
            let mut seq = snapshot.seq;
            loop {
                match rx.recv().await {
                    Ok(u) if u.seq <= seq => {}
                    Ok(u) => {
                        seq = u.seq;
                        match u.part.as_str() {
                            "projects" => self.set_projects(&u.value),
                            "hyprland" => self.set_hyprland(&u.value),
                            _ => {}
                        }
                    }
                    // Behind: start again from a fresh snapshot.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => break,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                }
            }
        }
    }

    /// One app id a connection, one connection an app.
    fn check_owner(inner: &Inner, owner: &str, app: &str) -> Result<(), Refused> {
        if let Some((other, _)) = inner
            .apps
            .iter()
            .find(|(a, x)| a.as_str() != app && x.owner == owner)
        {
            return Err(Refused::InUse(format!(
                "this connection is registered as {other}"
            )));
        }
        if inner.apps.get(app).is_some_and(|a| a.owner != owner) {
            return Err(Refused::InUse(format!(
                "{app} is registered by another connection"
            )));
        }
        Ok(())
    }

    /// Registers `owner` as `app` (whose name is `name`); returns its
    /// approval. Asks the user when the app has no answer yet.
    pub async fn register(
        self: &Arc<Self>,
        owner: &str,
        app: &str,
        name: &str,
        sandboxed: bool,
    ) -> Result<Approval, Refused> {
        let nix = self.nix.get(app).copied();
        let mut tries = 0;
        let (approval, asks, mut inner) = loop {
            let (known, changes) = {
                let inner = self.lock();
                Self::check_owner(&inner, owner, app)?;
                (
                    inner.apps.get(app).map(|a| (a.approval, a.asks)),
                    inner.store_changes,
                )
            };
            let (approval, asks) = match known {
                // Asked again only when the store did not answer before.
                Some((approval, true)) => (approval, true),
                _ => match nix {
                    Some(true) => (Approval::Approved, false),
                    Some(false) => (Approval::Denied, false),
                    None => self.lookup(app).await,
                },
            };
            let inner = self.lock();
            // The store changed meanwhile (a revoke, say), and what was
            // read may be stale: read it again.
            if nix.is_none() && inner.store_changes != changes && tries < 3 {
                tries += 1;
                drop(inner);
                continue;
            }
            break (approval, asks, inner);
        };
        // Checked again: another connection may have come in meanwhile.
        Self::check_owner(&inner, owner, app)?;
        if approval == Approval::Pending && !inner.apps.contains_key(app) {
            // Only cards that are up count: an app whose card no shell
            // showed waits for its next `Register`, and holds no room.
            let waiting = inner
                .apps
                .values()
                .filter(|a| a.approval == Approval::Pending && a.card.is_some())
                .count();
            if waiting >= PENDING_APPS_MAX {
                return Err(Refused::TooMany(format!(
                    "at most {PENDING_APPS_MAX} apps wait for an answer"
                )));
            }
        }
        let name = match clip(name, APP_NAME_MAX) {
            n if n.is_empty() => app.to_owned(),
            n => n,
        };
        let card = inner.apps.remove(app).and_then(|a| a.card);
        inner.apps.insert(
            app.to_owned(),
            App {
                owner: owner.to_owned(),
                name,
                approval,
                nix: nix.is_some(),
                asks,
                sandboxed,
                card,
            },
        );
        if approval == Approval::Pending && asks && inner.apps[app].card.is_none() {
            self.ask(&mut inner, app);
        }
        drop(inner);
        tracing::info!(
            "projects bus: {owner} registered as {app} ({})",
            approval.as_str()
        );
        Ok(approval)
    }

    /// The store's answer for `app`, and whether it answered.
    async fn lookup(&self, app: &str) -> (Approval, bool) {
        let Some(grants) = self.grants.get() else {
            return (Approval::Pending, false);
        };
        match grants.lookup(GRANT_ID, app).await {
            Ok(values) => (Approval::from_values(values.as_deref()), true),
            Err(err) => {
                tracing::warn!(
                    "projects bus: the permission store did not answer for {app} ({err})"
                );
                (Approval::Pending, false)
            }
        }
    }

    /// Puts the Access card up for `app`, which is in `inner`.
    fn ask(self: &Arc<Self>, inner: &mut Inner, app: &str) {
        let Some(a) = inner.apps.get_mut(app) else {
            return;
        };
        let ask = Ask {
            kind: access::KIND.into(),
            app_id: app.to_owned(),
            parent: String::new(),
            body: card_body(&a.name, a.sandboxed),
        };
        let me = self.clone();
        let id = app.to_owned();
        let task = tokio::spawn(async move {
            let answer = me.dialogs.ask(ask).await;
            me.answered(&id, answer).await;
        });
        a.card = Some(task.abort_handle());
    }

    async fn answered(self: &Arc<Self>, app: &str, answer: Answer) {
        // 0 is Allow; Deny and Esc are 1. Anything else is no answer: no
        // shell showed the card, and that must not deny the app for good.
        let allow = match answer.response {
            0 => true,
            1 => false,
            _ => {
                if let Some(a) = self.lock().apps.get_mut(app) {
                    a.card = None;
                }
                return;
            }
        };
        let stored = match self.grants.get() {
            // No label: the id is every app's (see the module's notes).
            Some(g) => g.answer(GRANT_ID, app, allow, "").await,
            None => Err(zbus::Error::Failure("no permission store".into())),
        };
        let note = {
            let mut inner = self.lock();
            let Some(a) = inner.apps.get_mut(app) else {
                return;
            };
            // The card's entry stays until now, so a `Register` meanwhile
            // does not ask again.
            a.card = None;
            if let Err(err) = stored {
                tracing::warn!(
                    "projects bus: the permission store did not keep {app}'s answer ({err})"
                );
                return;
            }
            let now = if allow {
                Approval::Approved
            } else {
                Approval::Denied
            };
            self.set_approval(&mut inner, app, now)
        };
        self.notify(note).await;
    }

    /// `app`'s approval is `now` (not for an app Nix answers). Returns who
    /// to tell, and what.
    fn set_approval(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: &str,
        now: Approval,
    ) -> Option<(String, Approval)> {
        let a = inner.apps.get_mut(app)?;
        if a.nix || (a.approval == now && a.asks) {
            return None;
        }
        tracing::info!("projects bus: {app} is now {}", now.as_str());
        let changed = a.approval != now;
        a.approval = now;
        a.asks = true;
        let owner = a.owner.clone();
        if now == Approval::Pending {
            if a.card.is_none() {
                self.ask(inner, app);
            }
        } else {
            a.drop_card();
        }
        changed.then_some((owner, now))
    }

    async fn notify(&self, note: Option<(String, Approval)>) {
        if let (Some((owner, approval)), Some(s)) = (note, self.signals.get()) {
            s.approval(&owner, approval).await;
        }
    }

    /// The store changed `id` of [`TABLE`]: `apps` is its entries now
    /// (every app's), `None` when the id was deleted.
    pub async fn store_changed(
        self: &Arc<Self>,
        id: &str,
        apps: Option<&HashMap<String, Vec<String>>>,
    ) {
        if id != GRANT_ID {
            return;
        }
        let notes: Vec<_> = {
            let mut inner = self.lock();
            inner.store_changes = inner.store_changes.wrapping_add(1);
            let known: Vec<String> = inner.apps.keys().cloned().collect();
            known
                .into_iter()
                .filter_map(|app| {
                    let now =
                        Approval::from_values(apps.and_then(|a| a.get(&app)).map(Vec::as_slice));
                    self.set_approval(&mut inner, &app, now)
                })
                .collect()
        };
        for note in notes {
            self.notify(Some(note)).await;
        }
    }

    /// The connection `owner` left the bus: its registration goes, and its
    /// card with it.
    pub fn owner_gone(&self, owner: &str) {
        let mut inner = self.lock();
        let gone: Vec<String> = inner
            .apps
            .iter()
            .filter(|(_, a)| a.owner == owner)
            .map(|(k, _)| k.clone())
            .collect();
        for k in &gone {
            if let Some(mut a) = inner.apps.remove(k) {
                a.drop_card();
                tracing::info!("projects bus: {k} ({owner}) left");
            }
        }
    }

    /// `owner`'s app, if it is registered and approved.
    fn approved(inner: &Inner, owner: &str) -> Result<(), Refused> {
        match inner.apps.values().find(|a| a.owner == owner) {
            None => Err(Refused::NotRegistered(
                "call Register with the app id first".into(),
            )),
            Some(a) if a.approval != Approval::Approved => Err(Refused::NotApproved(format!(
                "{} may not see the projects ({})",
                a.name,
                a.approval.as_str()
            ))),
            Some(_) => Ok(()),
        }
    }

    pub fn list(&self, owner: &str) -> Result<Vec<Record>, Refused> {
        let inner = self.lock();
        Self::approved(&inner, owner)?;
        Ok(inner.records.clone())
    }

    pub fn active(&self, owner: &str) -> Result<String, Refused> {
        let inner = self.lock();
        Self::approved(&inner, owner)?;
        Ok(inner.active.clone())
    }

    /// Sends what changed since the last tick to every approved app.
    pub async fn tick(&self) {
        let (owners, records, active) = {
            let mut inner = self.lock();
            let records = (inner.records != inner.sent_records).then(|| inner.records.clone());
            let active = (inner.active != inner.sent_active).then(|| inner.active.clone());
            if records.is_none() && active.is_none() {
                return;
            }
            if let Some(r) = &records {
                inner.sent_records.clone_from(r);
            }
            if let Some(a) = &active {
                inner.sent_active.clone_from(a);
            }
            let owners: Vec<String> = inner
                .apps
                .values()
                .filter(|a| a.approval == Approval::Approved)
                .map(|a| a.owner.clone())
                .collect();
            (owners, records, active)
        };
        let Some(s) = self.signals.get() else {
            return;
        };
        for owner in &owners {
            if let Some(r) = &records {
                s.projects_changed(owner, r).await;
            }
            if let Some(a) = &active {
                s.active_changed(owner, a).await;
            }
        }
    }

    /// Ticks for as long as strata-core runs.
    pub async fn run(self: Arc<Self>) {
        let mut every = tokio::time::interval(TICK);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            self.tick().await;
        }
    }
}
