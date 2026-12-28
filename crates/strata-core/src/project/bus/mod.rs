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

use strata_ipc::{codes, RpcError};

use super::terminal::ProcFs;
use super::{Owns, Placed, WindowSpec};
use crate::extapp::{clip, Approval, BoxFuture, CallerOf, Grants, Val};
use crate::notifications::activation::Given;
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
/// The state part with the places apps set.
pub const PLACES_PART: &str = "projectPlaces";
/// Places per app and project.
pub const PLACES_MAX: usize = 16;
pub const PLACE_LABEL_MAX: usize = 32;
/// `OpenTerminal`'s arguments, and their bytes in all.
pub const ARGV_MAX: usize = 64;
pub const ARGV_BYTES_MAX: usize = 16 * 1024;
/// A window's process is the app's within this many generations.
pub const OWN_GENERATIONS: usize = 64;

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

/// An optional string option.
fn opt_str<'a>(map: &'a BTreeMap<String, Val>, key: &str) -> Result<Option<&'a str>, Refused> {
    match map.get(key) {
        None => Ok(None),
        Some(Val::Str(s)) => Ok(Some(s)),
        Some(_) => Err(Refused::Invalid(format!("{key} must be a string"))),
    }
}

/// An optional pid option: a whole number above 1.
fn opt_pid(map: &BTreeMap<String, Val>, key: &str) -> Result<Option<i64>, Refused> {
    match map.get(key) {
        None => Ok(None),
        Some(Val::Num(n)) if n.fract() == 0.0 && *n > 1.0 && *n <= f64::from(u32::MAX) => {
            // Checked to be whole and in range just above.
            #[allow(clippy::cast_possible_truncation)]
            Ok(Some(*n as i64))
        }
        Some(_) => Err(Refused::Invalid(format!("{key} must be a process id"))),
    }
}

/// A place as `SetPlaces` keeps it: an absolute, existing folder (its real
/// path), not `/` and not the home folder itself; the label plain text, by
/// default the folder's name.
pub fn place(path: &str, label: &str, home: Option<&Path>) -> Result<Place, Refused> {
    let raw = Path::new(path);
    if !raw.is_absolute() {
        return Err(Refused::Invalid(format!(
            "{path:?} is not an absolute path"
        )));
    }
    let real = raw
        .canonicalize()
        .ok()
        .filter(|p| p.is_dir())
        .ok_or_else(|| Refused::Invalid(format!("{path:?} is not a folder")))?;
    let home = home.and_then(|h| h.canonicalize().ok());
    if real == Path::new("/") || home.as_deref() == Some(real.as_path()) {
        return Err(Refused::Invalid(format!(
            "{path:?} is too wide to be a project's place"
        )));
    }
    let Some(text) = real.to_str() else {
        return Err(Refused::Invalid(format!("{path:?} is not UTF-8")));
    };
    let label = match clip(label, PLACE_LABEL_MAX) {
        l if l.is_empty() => clip(
            real.file_name().and_then(|n| n.to_str()).unwrap_or(text),
            PLACE_LABEL_MAX,
        ),
        l => l,
    };
    Ok(Place {
        path: text.to_owned(),
        label,
    })
}

/// What the app is told it may not do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    InUse(String),
    NotRegistered(String),
    NotApproved(String),
    TooMany(String),
    NoSuchProject(String),
    NotYours(String),
    NotNow(String),
    Sandboxed(String),
    Invalid(String),
    Unavailable(String),
}

impl Refused {
    /// A desktop error: bad parameters, or anything else that failed.
    fn of(err: RpcError) -> Self {
        if err.code == codes::INVALID_PARAMS {
            Self::Invalid(err.message)
        } else {
            Self::Unavailable(err.message)
        }
    }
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
    /// Who the connection is: its pid, Flatpak and unit.
    ident: Ident,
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
    /// The chooser places apps set (`SetPlaces`), by app and project id.
    places: BTreeMap<(String, i64), Vec<Place>>,
}

/// What strata knows of a registered connection's process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ident {
    pub pid: u32,
    pub flatpak: Option<String>,
    pub unit: Option<String>,
}

/// A folder an app added to a project's chooser places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub path: String,
    pub label: String,
}

/// What the actions (`Show`, `PlaceWindow`, `OpenTerminal`) need of the
/// desktop: the project service, in strata-core.
pub trait Desk: Send + Sync {
    /// Opens (shows and focuses) the project.
    fn show(&self, project: i64) -> BoxFuture<'_, Result<(), RpcError>>;
    /// Shows the scratch terminal `pid` runs in; false when it is in none.
    fn reveal_scratch(&self, pid: i64) -> BoxFuture<'_, Result<bool, RpcError>>;
    fn focused_pid(&self) -> BoxFuture<'_, Option<i64>>;
    /// `None`: the app already waits for as many windows as it may.
    fn place_window<'a>(
        &'a self,
        app: &'a str,
        project: i64,
        spec: WindowSpec,
        owns: Owns,
    ) -> BoxFuture<'a, Result<Option<Placed>, RpcError>>;
    fn forget_expected<'a>(&'a self, app: &'a str) -> BoxFuture<'a, ()>;
    /// With `switch`, the project is opened first, as for its own
    /// terminals; without, the terminal maps there without switching.
    fn open_terminal<'a>(
        &'a self,
        project: i64,
        cwd: &'a Path,
        argv: &'a [String],
        switch: bool,
    ) -> BoxFuture<'a, Result<(), RpcError>>;
}

impl Desk for crate::project::ProjectService {
    fn show(&self, project: i64) -> BoxFuture<'_, Result<(), RpcError>> {
        Box::pin(async move { self.open_key(&project.to_string()).await.map(|_| ()) })
    }

    fn reveal_scratch(&self, pid: i64) -> BoxFuture<'_, Result<bool, RpcError>> {
        Box::pin(self.reveal_scratch(pid))
    }

    fn focused_pid(&self) -> BoxFuture<'_, Option<i64>> {
        Box::pin(self.focused_pid())
    }

    fn place_window<'a>(
        &'a self,
        app: &'a str,
        project: i64,
        spec: WindowSpec,
        owns: Owns,
    ) -> BoxFuture<'a, Result<Option<Placed>, RpcError>> {
        Box::pin(self.place_window(app, project, spec, owns))
    }

    fn forget_expected<'a>(&'a self, app: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(self.forget_expected(app))
    }

    fn open_terminal<'a>(
        &'a self,
        project: i64,
        cwd: &'a Path,
        argv: &'a [String],
        switch: bool,
    ) -> BoxFuture<'a, Result<(), RpcError>> {
        Box::pin(async move {
            if switch {
                self.open_terminal(Some(project), cwd, argv).await
            } else {
                self.open_terminal_quietly(project, cwd, argv).await
            }
        })
    }
}

/// What the actions use, attached once the project service exists.
pub struct Actions {
    pub desk: Arc<dyn Desk>,
    /// The activation tokens handed to apps (notification clicks).
    pub given: Arc<Given>,
    pub proc: ProcFs,
    pub caller_of: CallerOf,
    /// Where the `projectPlaces` part goes.
    pub hub: Arc<StateHub>,
}

/// Whether `pid` is the app `ident`'s: the app's own process or one of its
/// descendants, or in its Flatpak, or in its systemd unit.
pub fn owns(ident: &Ident, proc: &ProcFs, caller_of: &CallerOf, pid: i64) -> bool {
    if pid <= 1 {
        return false;
    }
    if ident.pid > 1 && proc.descends_within(pid, i64::from(ident.pid), OWN_GENERATIONS) {
        return true;
    }
    let Ok(pid) = u32::try_from(pid) else {
        return false;
    };
    let window = caller_of(pid);
    (ident.flatpak.is_some() && window.flatpak == ident.flatpak)
        || (ident.flatpak.is_none() && ident.unit.is_some() && window.unit == ident.unit)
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
    actions: OnceLock<Actions>,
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
            actions: OnceLock::new(),
        })
    }

    pub fn attach(&self, grants: Arc<dyn Grants>, signals: Arc<dyn Signals>) {
        let _ = self.grants.set(grants);
        let _ = self.signals.set(signals);
    }

    pub fn use_actions(&self, actions: Actions) {
        let _ = self.actions.set(actions);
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
        ident: Ident,
    ) -> Result<Approval, Refused> {
        // The unit counts only when it is the app's own: a host app that
        // owns its bus name may run in another's unit (a terminal's), whose
        // other windows are not its.
        let ident = Ident {
            unit: ident.unit.filter(|u| u == app),
            ..ident
        };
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
                ident,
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
            body: card_body(&a.name, a.ident.flatpak.is_some()),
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
        if now != Approval::Approved {
            self.release(inner, app);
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
            self.release(&mut inner, k);
        }
    }

    /// What `app` set goes: its places, and the windows it waits for.
    fn release(&self, inner: &mut Inner, app: &str) {
        let before = inner.places.len();
        inner.places.retain(|(a, _), _| a != app);
        if inner.places.len() != before {
            self.publish_places(inner);
        }
        if let Some(actions) = self.actions.get() {
            let desk = actions.desk.clone();
            let app = app.to_owned();
            tokio::spawn(async move { desk.forget_expected(&app).await });
        }
    }

    /// The `projectPlaces` part: `[{app, appName, project, path, label}]`.
    fn publish_places(&self, inner: &Inner) {
        let Some(actions) = self.actions.get() else {
            return;
        };
        let list: Vec<Value> = inner
            .places
            .iter()
            .flat_map(|((app, project), places)| {
                let name = inner
                    .apps
                    .get(app)
                    .map_or_else(|| app.clone(), |a| a.name.clone());
                places.iter().map(move |p| {
                    serde_json::json!({
                        "app": app,
                        "appName": name,
                        "project": project,
                        "path": p.path,
                        "label": p.label,
                    })
                })
            })
            .collect();
        actions.hub.set(PLACES_PART, Value::Array(list));
    }

    /// `owner`'s app, if it is registered and approved.
    /// `owner`'s app id and who it is, if it is registered and approved.
    fn approved(inner: &Inner, owner: &str) -> Result<(String, Ident), Refused> {
        match inner.apps.iter().find(|(_, a)| a.owner == owner) {
            None => Err(Refused::NotRegistered(
                "call Register with the app id first".into(),
            )),
            Some((_, a)) if a.approval != Approval::Approved => Err(Refused::NotApproved(format!(
                "{} may not see the projects ({})",
                a.name,
                a.approval.as_str()
            ))),
            Some((app, a)) => Ok((app.clone(), a.ident.clone())),
        }
    }

    /// `owner`'s app and who it is, and `project` as a public record.
    fn approved_in(&self, owner: &str, project: &str) -> Result<(String, Ident, Record), Refused> {
        let inner = self.lock();
        let (app, ident) = Self::approved(&inner, owner)?;
        let record = inner
            .records
            .iter()
            .find(|r| r.id == project)
            .cloned()
            .ok_or_else(|| Refused::NoSuchProject(format!("no project {project:?}")))?;
        Ok((app, ident, record))
    }

    fn actions(&self) -> Result<&Actions, Refused> {
        self.actions
            .get()
            .ok_or_else(|| Refused::Unavailable("the projects are not running yet".into()))
    }

    fn owns_fn(actions: &Actions, ident: &Ident) -> Owns {
        let (ident, proc, caller_of) = (
            ident.clone(),
            actions.proc.clone(),
            actions.caller_of.clone(),
        );
        Arc::new(move |pid| owns(&ident, &proc, &caller_of, pid))
    }

    /// Whether the user just asked for what `app` does: it shows a token
    /// strata handed it for a click (spent here), or its own window has
    /// focus.
    async fn intended(
        &self,
        actions: &Actions,
        app: &str,
        ident: &Ident,
        token: Option<&str>,
    ) -> bool {
        if token.is_some_and(|t| !t.is_empty() && actions.given.take(t, app)) {
            return true;
        }
        let Some(pid) = actions.desk.focused_pid().await else {
            return false;
        };
        let owns = Self::owns_fn(actions, ident);
        tokio::task::spawn_blocking(move || owns(pid))
            .await
            .unwrap_or(false)
    }

    /// `Show`: brings `project` to the front, or the scratch terminal its
    /// `pid` option runs in.
    pub async fn show(
        &self,
        owner: &str,
        project: &str,
        options: &BTreeMap<String, Val>,
    ) -> Result<(), Refused> {
        let (app, ident, record) = self.approved_in(owner, project)?;
        let token = opt_str(options, "activation-token")?;
        let pid = opt_pid(options, "pid")?;
        let actions = self.actions()?;
        if !self.intended(actions, &app, &ident, token).await {
            return Err(Refused::NotNow(
                "Show needs the user's click: an activation-token strata gave the app, or its window focused".into(),
            ));
        }
        if let Some(pid) = pid {
            if actions
                .desk
                .reveal_scratch(pid)
                .await
                .map_err(Refused::of)?
            {
                return Ok(());
            }
        }
        let id = record
            .id
            .parse()
            .map_err(|_| Refused::NoSuchProject(project.to_owned()))?;
        actions.desk.show(id).await.map_err(Refused::of)?;
        tracing::info!("projects bus: {app} showed {}", record.name);
        Ok(())
    }

    /// `PlaceWindow`: puts the app's own window in `project`. Returns
    /// whether it was placed or is waited for.
    pub async fn place_window(
        &self,
        owner: &str,
        project: &str,
        window: &BTreeMap<String, Val>,
    ) -> Result<Placed, Refused> {
        let (app, ident, record) = self.approved_in(owner, project)?;
        if record.home {
            return Err(Refused::Invalid(
                "Home has no workspace of its own: its windows stay where they open".into(),
            ));
        }
        for key in window.keys() {
            if !matches!(key.as_str(), "title" | "app-id" | "pid") {
                return Err(Refused::Invalid(format!("unknown key {key:?}")));
            }
        }
        let spec = WindowSpec {
            title: opt_str(window, "title")?.map(str::to_owned),
            class: opt_str(window, "app-id")?.map(str::to_owned),
            pid: opt_pid(window, "pid")?,
        };
        if spec.title.is_none() && spec.class.is_none() {
            return Err(Refused::Invalid(
                "name the window by its title or app-id".into(),
            ));
        }
        let actions = self.actions()?;
        let owns = Self::owns_fn(actions, &ident);
        if let Some(pid) = spec.pid {
            let check = owns.clone();
            let mine = tokio::task::spawn_blocking(move || check(pid))
                .await
                .unwrap_or(false);
            if !mine {
                return Err(Refused::NotYours(format!("process {pid} is not {app}'s")));
            }
        }
        let id = record
            .id
            .parse()
            .map_err(|_| Refused::NoSuchProject(project.to_owned()))?;
        match actions.desk.place_window(&app, id, spec, owns).await {
            Ok(Some(placed)) => Ok(placed),
            Ok(None) => Err(Refused::TooMany(format!(
                "at most {} windows are waited for at once",
                super::EXPECT_MAX
            ))),
            Err(err) => Err(Refused::of(err)),
        }
    }

    /// `OpenTerminal`: a terminal in `project`, in `cwd` (`""`: the
    /// project's folder), running `argv` (`[]`: the shell). It switches to
    /// the project only on the user's click; else it opens there quietly.
    pub async fn open_terminal(
        &self,
        owner: &str,
        project: &str,
        cwd: &str,
        argv: &[String],
        options: &BTreeMap<String, Val>,
    ) -> Result<(), Refused> {
        let (app, ident, record) = self.approved_in(owner, project)?;
        if ident.flatpak.is_some() {
            return Err(Refused::Sandboxed(
                "a sandboxed app may not run commands outside it".into(),
            ));
        }
        let token = opt_str(options, "activation-token")?;
        if std::iter::once(cwd)
            .chain(argv.iter().map(String::as_str))
            .any(|a| a.chars().any(char::is_control))
        {
            return Err(Refused::Invalid(
                "the folder and arguments may not hold control characters".into(),
            ));
        }
        if argv.len() > ARGV_MAX || argv.iter().map(String::len).sum::<usize>() > ARGV_BYTES_MAX {
            return Err(Refused::Invalid(format!(
                "at most {ARGV_MAX} arguments and {ARGV_BYTES_MAX} bytes"
            )));
        }
        let cwd = PathBuf::from(if cwd.is_empty() { &record.path } else { cwd });
        let dir = cwd.clone();
        let is_dir = tokio::task::spawn_blocking(move || dir.is_dir())
            .await
            .unwrap_or(false);
        if !cwd.is_absolute() || !is_dir {
            return Err(Refused::Invalid(format!(
                "{} is not a folder",
                cwd.display()
            )));
        }
        let actions = self.actions()?;
        let switch = self.intended(actions, &app, &ident, token).await;
        let id = record
            .id
            .parse()
            .map_err(|_| Refused::NoSuchProject(project.to_owned()))?;
        actions
            .desk
            .open_terminal(id, &cwd, argv, switch)
            .await
            .map_err(Refused::of)?;
        tracing::info!(
            "projects bus: {app} opened a terminal in {}{}",
            record.name,
            if switch { "" } else { " (not switched to)" }
        );
        Ok(())
    }

    /// `SetPlaces`: the app's folders for `project`'s chooser places, the
    /// whole set; `[]` clears them.
    pub async fn set_places(
        &self,
        owner: &str,
        project: &str,
        raw: &[BTreeMap<String, Val>],
    ) -> Result<(), Refused> {
        let (app, _, record) = self.approved_in(owner, project)?;
        self.actions()?;
        if raw.len() > PLACES_MAX {
            return Err(Refused::TooMany(format!(
                "at most {PLACES_MAX} places a project"
            )));
        }
        let mut places = Vec::new();
        for p in raw {
            for key in p.keys() {
                if !matches!(key.as_str(), "path" | "label") {
                    return Err(Refused::Invalid(format!("unknown key {key:?}")));
                }
            }
            let path = opt_str(p, "path")?
                .ok_or_else(|| Refused::Invalid("a place needs its path".into()))?
                .to_owned();
            let label = opt_str(p, "label")?.unwrap_or("").to_owned();
            places.push((path, label));
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let checked = tokio::task::spawn_blocking(move || {
            places
                .into_iter()
                .map(|(path, label)| place(&path, &label, home.as_deref()))
                .collect::<Result<Vec<Place>, Refused>>()
        })
        .await
        .map_err(|e| Refused::Unavailable(e.to_string()))??;
        let id: i64 = record
            .id
            .parse()
            .map_err(|_| Refused::NoSuchProject(project.to_owned()))?;
        let mut inner = self.lock();
        // Revoked or gone while the paths were checked: nothing is kept.
        Self::approved(&inner, owner)?;
        let changed = if checked.is_empty() {
            inner.places.remove(&(app.clone(), id)).is_some()
        } else {
            inner.places.insert((app.clone(), id), checked.clone()) != Some(checked)
        };
        if changed {
            self.publish_places(&inner);
        }
        Ok(())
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
