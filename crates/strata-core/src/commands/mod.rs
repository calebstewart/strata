//! Palette commands apps register over D-Bus (#523): a command in the
//! palette that an app asks for, shown once the user allows the app.
//!
//! strata-core serves `art.calebstew.Strata.Commands` ([`dbus`]). An app
//! calls `SetCommands` with its whole set (an id, a label, keywords, a hint,
//! a glyph, whether it is enabled), and gets the user's picks back as
//! `Invoked` signals, and its approval as `Approval`, both sent to its own
//! connection only. strata never calls the app. The shell reads approved
//! commands from the `commands` part (docs/external-commands.md).
//!
//! **Identity** is the same as for the overlay tiles: the app names its app
//! id, and the claim is checked ([`crate::extapp::verify`]).
//!
//! **Approval** is kept in the XDG permission store, in table [`TABLE`]:
//! id and app `<app-id>`, `["yes"]` or `["no"]`, and the app's name as the
//! data's label, so the palette's Permissions mode lists and revokes it as
//! it does the portals'. An app with no answer is pending: its commands
//! never show, and the Access card asks the user (one card an app, its
//! labels listed; a later `SetCommands` updates it, and it goes when the app
//! leaves). Allow and Deny are stored, Esc denies; a card no shell showed is
//! not an answer, and the app asks again at its next `SetCommands`. A store
//! that does not answer leaves the app pending, with no card.
//!
//! **Nix** (#524). `programs.strata.permissions.commands."<app-id>"` answers
//! for an app: `true` approves it with no card, `false` denies it. The
//! answer is held in memory and never written to the store, and the store
//! cannot override it.
//!
//! **Lifecycle.** An app's commands live as long as the connection that set
//! them, and go at the next tick when it leaves: no grace, since an app that
//! restarts sets them again. After strata-core restarts, apps do the same.
//! One connection has one app id, and no other connection may take an app
//! that has commands ([`Refused::InUse`]).
//!
//! **Untrusted.** Every string is plain text, cut to its limit; the commands
//! of a call are at most [`MESSAGE_MAX`] bytes; an app has at most
//! [`PER_APP_MAX`] commands, there are [`TOTAL_MAX`] of approved and denied
//! apps in all, and at most [`PENDING_APPS_MAX`] apps wait for an answer.
//! The part is published at most once per [`TICK`].

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};
use tokio::task::AbortHandle;

use crate::extapp::{
    clip, plain_id, valid_icon, valid_path, want_bool, want_str, Approval, BoxFuture, Grants,
    Invalid, ServerStatus, Val, GLYPH_MAX, PATH_MAX,
};
use crate::portal::access::{self, Dialog};
use crate::portal::dialog::{Answer, Ask, Dialogs};
use crate::state::StateHub;

pub const NAME: &str = "art.calebstew.Strata.Commands";
pub const PATH: &str = "/art/calebstew/Strata/Commands";
pub const INTERFACE: &str = "art.calebstew.Strata.Commands1";
pub const VERSION: u32 = 1;
/// The permission store table approvals are kept in.
pub const TABLE: &str = "strata-commands";
/// The state part.
pub const PART: &str = "commands";

pub const PER_APP_MAX: usize = 16;
/// Commands of apps that are not pending; pending apps have their own
/// limit, so requests nobody answers never keep an approved command out.
pub const TOTAL_MAX: usize = 64;
pub const PENDING_APPS_MAX: usize = 8;
/// The serialised `commands` of a `SetCommands`.
pub const MESSAGE_MAX: usize = 16 * 1024;
pub const COMMAND_ID_MAX: usize = 32;
pub const LABEL_MAX: usize = 48;
pub const KEYWORDS_MAX: usize = 128;
pub const HINT_MAX: usize = 32;
pub const APP_NAME_MAX: usize = 48;
/// Glyph names an app may not use: the palette's power actions must not be
/// imitated.
pub const FORBIDDEN_GLYPHS: [&str; 1] = ["power"];

/// How often the part is published.
pub const TICK: Duration = Duration::from_millis(100);
/// `Invoked`'s token until app views (#526) give one.
pub const NO_TOKEN: &str = "";
pub const CARD_TITLE: &str = "Add commands to the palette?";
pub const CARD_SUBTITLE: &str = "They show in the palette while the app runs.";

/// One command, cleaned.
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub id: String,
    pub label: String,
    pub keywords: String,
    pub hint: String,
    pub glyph: String,
    pub glyph_path: String,
    pub icon: String,
    pub enabled: bool,
    /// Opens a view of the app's (app views, #526).
    pub opens: bool,
}

/// Why a call was refused, each its own D-Bus error ([`dbus`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    InvalidCommand(String),
    TooMany(String),
    InUse(String),
}

/// What strata-core sends apps: unicast signals, in [`dbus`].
pub trait Signals: Send + Sync {
    fn approval<'a>(&'a self, owner: &'a str, approval: Approval) -> BoxFuture<'a, ()>;
    fn invoked<'a>(&'a self, owner: &'a str, command: &'a str, token: &'a str)
        -> BoxFuture<'a, ()>;
}

/// Unknown keys are ignored; a known key of the wrong type fails.
pub fn parse(raw: &BTreeMap<String, Val>) -> Result<Command, Invalid> {
    let id = match raw.get("id") {
        Some(Val::Str(s)) if plain_id(s, COMMAND_ID_MAX) => s.clone(),
        _ => {
            return Err(Invalid(format!(
                "each command needs an id of a-z, 0-9 and -, at most {COMMAND_ID_MAX}"
            )))
        }
    };
    let at = |Invalid(m): Invalid| Invalid(format!("command {id}: {m}"));
    let mut c = Command {
        id: id.clone(),
        label: String::new(),
        keywords: String::new(),
        hint: String::new(),
        glyph: String::new(),
        glyph_path: String::new(),
        icon: String::new(),
        enabled: true,
        opens: false,
    };
    for (k, v) in raw {
        match k.as_str() {
            "label" => c.label = clip(want_str(k, v).map_err(at)?, LABEL_MAX),
            "keywords" => c.keywords = clip(want_str(k, v).map_err(at)?, KEYWORDS_MAX),
            "hint" => c.hint = clip(want_str(k, v).map_err(at)?, HINT_MAX),
            "glyph" => {
                let g = want_str(k, v).map_err(at)?;
                c.glyph = if plain_id(g, GLYPH_MAX) && !FORBIDDEN_GLYPHS.contains(&g) {
                    g.to_owned()
                } else {
                    String::new()
                };
            }
            "glyph-path" => {
                let p = want_str(k, v).map_err(at)?;
                if !valid_path(p) {
                    return Err(at(Invalid(format!(
                        "glyph-path must be SVG path data of at most {PATH_MAX} bytes"
                    ))));
                }
                c.glyph_path = p.trim().to_owned();
            }
            "icon" => {
                let i = want_str(k, v).map_err(at)?;
                c.icon = if valid_icon(i) {
                    i.to_owned()
                } else {
                    String::new()
                };
            }
            "enabled" => c.enabled = want_bool(k, v).map_err(at)?,
            "opens" => c.opens = want_bool(k, v).map_err(at)?,
            _ => {}
        }
    }
    if c.label.is_empty() {
        return Err(at(Invalid("label is missing".into())));
    }
    Ok(c)
}

/// A whole set; nothing is applied on any error.
pub fn parse_all(raw: &[BTreeMap<String, Val>]) -> Result<Vec<Command>, Refused> {
    if raw.len() > PER_APP_MAX {
        return Err(Refused::TooMany(format!(
            "an app has at most {PER_APP_MAX} commands"
        )));
    }
    let mut out: Vec<Command> = Vec::with_capacity(raw.len());
    for r in raw {
        let c = parse(r).map_err(|Invalid(m)| Refused::InvalidCommand(m))?;
        if out.iter().any(|o| o.id == c.id) {
            return Err(Refused::InvalidCommand(format!(
                "command id {} is there twice",
                c.id
            )));
        }
        out.push(c);
    }
    Ok(out)
}

pub fn key(app: &str, id: &str) -> String {
    format!("{app}/{id}")
}

/// The Access card's body: the labels, one a line.
pub fn card_body(commands: &[Command]) -> Value {
    Dialog {
        title: CARD_TITLE.into(),
        subtitle: CARD_SUBTITLE.into(),
        body: commands
            .iter()
            .map(|c| c.label.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        grant_label: "Allow".into(),
        deny_label: "Deny".into(),
        icon: String::new(),
        modal: true,
        choices: Vec::new(),
    }
    .view()
}

struct Card {
    task: AbortHandle,
    /// The dialog's id, once it is in the part.
    dialog: Option<u64>,
}

struct App {
    owner: String,
    name: String,
    commands: Vec<Command>,
    approval: Approval,
    /// Named in Nix: approved or denied, and the store is not asked.
    nix: bool,
    /// Whether the store answered, so an answer can be kept.
    asks: bool,
    card: Option<Card>,
}

impl App {
    fn drop_card(&mut self) {
        if let Some(card) = self.card.take() {
            card.task.abort();
        }
    }
}

struct Inner {
    apps: BTreeMap<String, App>,
    dirty: bool,
    status: ServerStatus,
}

pub struct Commands {
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    /// The app ids named in Nix: `true` approved, `false` denied. The store
    /// is not asked for either.
    nix: HashMap<String, bool>,
    inner: Mutex<Inner>,
    grants: OnceLock<Arc<dyn Grants>>,
    signals: OnceLock<Arc<dyn Signals>>,
}

impl Commands {
    pub fn new(
        hub: Arc<StateHub>,
        dialogs: Arc<Dialogs>,
        nix: impl IntoIterator<Item = (String, bool)>,
    ) -> Arc<Self> {
        let commands = Arc::new(Self {
            hub,
            dialogs,
            nix: nix.into_iter().collect(),
            inner: Mutex::new(Inner {
                apps: BTreeMap::new(),
                dirty: true,
                status: ServerStatus::Starting,
            }),
            grants: OnceLock::new(),
            signals: OnceLock::new(),
        });
        commands.publish();
        commands
    }

    pub fn attach(&self, grants: Arc<dyn Grants>, signals: Arc<dyn Signals>) {
        let _ = self.grants.set(grants);
        let _ = self.signals.set(signals);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_status(&self, status: ServerStatus) {
        self.lock().status = status;
        self.publish();
    }

    /// One app id a connection, one connection an app.
    fn check_owner(inner: &Inner, owner: &str, app: &str) -> Result<(), Refused> {
        if let Some((other, _)) = inner
            .apps
            .iter()
            .find(|(a, x)| a.as_str() != app && x.owner == owner)
        {
            return Err(Refused::InUse(format!(
                "this connection already has commands as {other}"
            )));
        }
        if inner.apps.get(app).is_some_and(|a| a.owner != owner) {
            return Err(Refused::InUse(format!(
                "{app} has commands from another connection"
            )));
        }
        Ok(())
    }

    fn check_room(
        inner: &Inner,
        app: &str,
        count: usize,
        approval: Approval,
    ) -> Result<(), Refused> {
        if approval == Approval::Pending {
            let waiting = inner
                .apps
                .iter()
                .filter(|(a, x)| a.as_str() != app && x.approval == Approval::Pending)
                .count();
            if waiting >= PENDING_APPS_MAX {
                return Err(Refused::TooMany(format!(
                    "at most {PENDING_APPS_MAX} apps wait for an answer"
                )));
            }
        } else {
            let others: usize = inner
                .apps
                .iter()
                .filter(|(a, x)| a.as_str() != app && x.approval != Approval::Pending)
                .map(|(_, x)| x.commands.len())
                .sum();
            if others + count > TOTAL_MAX {
                return Err(Refused::TooMany(format!(
                    "at most {TOTAL_MAX} commands in all"
                )));
            }
        }
        Ok(())
    }

    /// Replaces `app`'s commands with `raw`, as `owner`; returns its
    /// approval. An empty set removes them. Asks the user when the app has
    /// no answer yet.
    pub async fn set(
        self: &Arc<Self>,
        owner: &str,
        app: &str,
        name: &str,
        raw: &[BTreeMap<String, Val>],
    ) -> Result<Approval, Refused> {
        let commands = parse_all(raw)?;
        let known = {
            let inner = self.lock();
            Self::check_owner(&inner, owner, app)?;
            inner.apps.get(app).map(|a| (a.approval, a.asks))
        };
        let nix = self.nix.get(app).copied();
        let (approval, asks) = match known {
            Some(k) => k,
            None => match nix {
                Some(true) => (Approval::Approved, false),
                Some(false) => (Approval::Denied, false),
                None => match self.grants.get() {
                    Some(g) => match g.lookup(app, app).await {
                        Ok(values) => (Approval::from_values(values.as_deref()), true),
                        Err(err) => {
                            tracing::warn!(
                                "commands: the permission store did not answer for {app} ({err})"
                            );
                            (Approval::Pending, false)
                        }
                    },
                    None => (Approval::Pending, false),
                },
            },
        };

        let mut inner = self.lock();
        // Checked again: another connection may have come in meanwhile.
        Self::check_owner(&inner, owner, app)?;
        if commands.is_empty() {
            if let Some(mut gone) = inner.apps.remove(app) {
                gone.drop_card();
                inner.dirty = true;
            }
            drop(inner);
            tracing::info!(
                "commands: {app} set none by {owner} ({})",
                approval.as_str()
            );
            return Ok(approval);
        }
        Self::check_room(&inner, app, commands.len(), approval)?;
        let count = commands.len();
        let name = match clip(name, APP_NAME_MAX) {
            n if n.is_empty() => app.to_owned(),
            n => n,
        };
        let card = inner.apps.remove(app).and_then(|a| a.card);
        let body = card_body(&commands);
        inner.apps.insert(
            app.to_owned(),
            App {
                owner: owner.to_owned(),
                name,
                commands,
                approval,
                nix: nix.is_some(),
                asks,
                card,
            },
        );
        inner.dirty = true;
        let mut update = None;
        if approval == Approval::Pending && asks {
            match inner.apps.get(app).and_then(|a| a.card.as_ref()) {
                Some(card) => update = card.dialog,
                None => self.ask(&mut inner, app),
            }
        }
        drop(inner);
        if let Some(id) = update {
            self.dialogs.update(id, body);
        }
        tracing::info!(
            "commands: {app} set {count} by {owner} ({})",
            approval.as_str()
        );
        Ok(approval)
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
            body: card_body(&a.commands),
        };
        let me = self.clone();
        let id = app.to_owned();
        let task = tokio::spawn(async move {
            let listed = me.clone();
            let listed_app = id.clone();
            let answer = me
                .dialogs
                .ask_with(ask, move |dialog| listed.listed(&listed_app, dialog))
                .await;
            me.answered(&id, answer).await;
        });
        a.card = Some(Card {
            task: task.abort_handle(),
            dialog: None,
        });
    }

    /// The card is in the part as dialog `dialog`; the app's commands may
    /// have changed since it was asked.
    fn listed(&self, app: &str, dialog: u64) {
        let body = {
            let mut inner = self.lock();
            let Some(a) = inner.apps.get_mut(app) else {
                return;
            };
            let Some(card) = a.card.as_mut() else {
                return;
            };
            card.dialog = Some(dialog);
            card_body(&a.commands)
        };
        self.dialogs.update(dialog, body);
    }

    async fn answered(self: &Arc<Self>, app: &str, answer: Answer) {
        let name = {
            let mut inner = self.lock();
            let Some(a) = inner.apps.get_mut(app) else {
                return;
            };
            // Not aborted from here on: the answer is stored whole.
            a.card = None;
            a.name.clone()
        };
        // 0 is Allow; Deny and Esc are 1. Anything else is no answer: no
        // shell showed the card, and that must not deny the app for good.
        let allow = match answer.response {
            0 => true,
            1 => false,
            _ => return,
        };
        let Some(grants) = self.grants.get() else {
            return;
        };
        if let Err(err) = grants.answer(app, app, allow, &name).await {
            tracing::warn!("commands: the permission store did not keep {app}'s answer ({err})");
            return;
        }
        let mut values = HashMap::new();
        values.insert(
            app.to_owned(),
            vec![if allow { "yes" } else { "no" }.to_owned()],
        );
        // The store's own Changed says the same, later.
        self.store_changed(app, Some(&values)).await;
    }

    /// The connection `owner` left the bus: its commands go at the next
    /// tick, and its card with them.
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
            }
        }
        if !gone.is_empty() {
            inner.dirty = true;
            tracing::info!("commands: {owner} left");
        }
    }

    /// The store changed `id` (an app id): `apps` is its entries now, `None`
    /// when the id was deleted.
    pub async fn store_changed(
        self: &Arc<Self>,
        id: &str,
        apps: Option<&HashMap<String, Vec<String>>>,
    ) {
        let note = {
            let mut inner = self.lock();
            let Some(a) = inner.apps.get_mut(id) else {
                return;
            };
            if a.nix {
                return;
            }
            let now = Approval::from_values(apps.and_then(|m| m.get(id)).map(Vec::as_slice));
            if now == a.approval {
                return;
            }
            tracing::info!("commands: {id} is now {}", now.as_str());
            a.approval = now;
            a.asks = true;
            let owner = a.owner.clone();
            if now != Approval::Pending {
                a.drop_card();
                // Pending sets are not counted, so the total is applied
                // as the app leaves that state: what does not fit is cut,
                // and the app learns on its next `SetCommands`.
                let others: usize = inner
                    .apps
                    .iter()
                    .filter(|(k, x)| k.as_str() != id && x.approval != Approval::Pending)
                    .map(|(_, x)| x.commands.len())
                    .sum();
                if let Some(a) = inner.apps.get_mut(id) {
                    let room = TOTAL_MAX.saturating_sub(others);
                    if a.commands.len() > room {
                        tracing::warn!(
                            "commands: {id} keeps {room} of {} commands: at most {TOTAL_MAX} in all",
                            a.commands.len()
                        );
                        a.commands.truncate(room);
                    }
                }
            } else if a.card.is_none() {
                self.ask(&mut inner, id);
            }
            inner.dirty = true;
            (owner, now)
        };
        if let Some(s) = self.signals.get() {
            s.approval(&note.0, note.1).await;
        }
    }

    /// The user picked command `key`; returns whether it opens a view.
    pub async fn invoke(&self, key: &str) -> Result<bool, RpcError> {
        let not_found = || RpcError::new(codes::NOT_FOUND, format!("no command {key}"));
        let (app, id) = key.rsplit_once('/').ok_or_else(not_found)?;
        let (owner, opens) = {
            let inner = self.lock();
            let a = inner.apps.get(app).ok_or_else(not_found)?;
            let c = a
                .commands
                .iter()
                .find(|c| c.id == id)
                .ok_or_else(not_found)?;
            if a.approval != Approval::Approved || !c.enabled {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{key} takes no input now"),
                ));
            }
            (a.owner.clone(), c.opens)
        };
        if let Some(s) = self.signals.get() {
            s.invoked(&owner, id, NO_TOKEN).await;
        }
        Ok(opens)
    }

    /// Publishes if anything changed. Called every [`TICK`].
    pub async fn tick(&self) {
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
            self.tick().await;
        }
    }

    pub fn part(&self) -> Value {
        let inner = self.lock();
        let commands: Vec<Value> = inner
            .apps
            .iter()
            .filter(|(_, a)| a.approval == Approval::Approved)
            .flat_map(|(app, a)| {
                a.commands.iter().map(move |c| {
                    json!({
                        "key": key(app, &c.id),
                        "app": app,
                        "appName": a.name,
                        "id": c.id,
                        "label": c.label,
                        "keywords": c.keywords,
                        "hint": c.hint,
                        "glyph": c.glyph,
                        "glyphPath": c.glyph_path,
                        "icon": c.icon,
                        "enabled": c.enabled,
                        "opens": c.opens,
                        "nix": a.nix,
                    })
                })
            })
            .collect();
        json!({
            "server": inner.status.as_str(),
            "commands": commands,
        })
    }

    fn publish(&self) {
        let part = self.part();
        self.hub.set(PART, part);
    }
}
