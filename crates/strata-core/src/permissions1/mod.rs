//! `art.calebstew.Strata.Permissions1`: an app asks for several of strata's
//! permissions at once, on one card (docs/external-permissions.md).
//!
//! An app built on several surfaces (Projects1, the urgent pulse, palette
//! commands) would otherwise see one Access card per surface. `Request`
//! names the permissions by their ids in [`crate::grants`], and strata shows
//! one `permissions` card with a row each.
//!
//! **The same grant.** Each item is the grant its surface's own card gives,
//! with that card's lines ([`crate::grants::Permission::lines`]), kept in the
//! same store entry. The surfaces follow the store's `Changed`, so each sends
//! its own `Approval` to an app that registered, and drops its own card.
//!
//! **Identity** is the same as for the surfaces
//! ([`crate::extapp::claim_caller`]). Item ids name no app: an app can ask
//! for its own permissions only.
//!
//! **What is asked.** An item answered in Nix or in the store is not asked
//! again: an allowed one is listed on the card, locked, and a denied one is
//! left off. An id strata does not know is `unsupported`, never shown. A
//! grant a Flatpak may not have is `unsupported` too, and a line it may not
//! use is left off its row and named in `omitted`. With nothing left to
//! ask, no card goes up.
//!
//! **The portals' own** (#578, [`Permission::portal`]): the camera and
//! screenshots. xdg-desktop-portal reads those answers itself, so an app it
//! would not look up under the claimed id ([`Asker::portal`]) gets
//! `unsupported`, and so does the camera for a Flatpak that has every device
//! without the portal. That is settled before Nix and the store. An `ask` the
//! user set stays: the item is left off the card, and the portal asks each
//! time.
//!
//! **The answer.** Allow selected stores `yes` for the ticked rows and
//! nothing for the others, which stay pending (the surface's own card asks
//! when the app first uses it). Deny all stores `no` for every row. Not now
//! (and Esc) stores nothing, and the app's next `Request` shows no card
//! until strata-core restarts, so an app cannot keep putting it back. A card
//! no shell showed stores nothing either, with no such wait. An item
//! answered elsewhere while the card was up keeps that answer.
//!
//! At most one card an app, and [`PENDING_APPS_MAX`] apps, wait at once. A
//! card goes when its app leaves the bus, and nothing is stored.

pub mod dbus;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};
use tokio::task::AbortHandle;

use crate::extapp::{clip, plain_id, Approval, BoxFuture, Grants};
use crate::grants::{self, Permission};
use crate::portal::dialog::{Answer, Ask, Dialogs};

pub const NAME: &str = "art.calebstew.Strata.Permissions";
pub const PATH: &str = "/art/calebstew/Strata/Permissions";
pub const INTERFACE: &str = "art.calebstew.Strata.Permissions1";
pub const VERSION: u32 = 1;
/// The dialog's kind in the `portalDialogs` part.
pub const KIND: &str = "permissions";
/// Items in one request.
pub const ITEMS_MAX: usize = 16;
pub const ID_MAX: usize = 32;
/// Apps with a card waiting at once.
pub const PENDING_APPS_MAX: usize = 8;
pub const APP_NAME_MAX: usize = 48;
pub const CARD_SUBTITLE: &str =
    "You can change each one later in the palette\u{2019}s Permissions.";

/// What became of one item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Approved,
    Denied,
    Pending,
    Unsupported,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Pending => "pending",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Why, when it says more than the outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Answered in Nix.
    Nix,
    /// Answered before, in the store (or elsewhere while the card was up).
    Stored,
    /// On the card now.
    Asking,
    /// The user chose Not now.
    Dismissed,
    /// No shell showed the card.
    Unshown,
    /// Allow selected, with the row unticked.
    Unticked,
    /// Not an id this strata knows.
    Unknown,
    /// A Flatpak may not have it.
    Sandboxed,
    /// The permission store did not answer.
    Store,
    /// The portal does not know the app by the id it claims, so it would
    /// not read an answer.
    Unidentified,
    /// The app's sandbox gives it the device without the portal.
    Direct,
    /// The user chose to be asked every time.
    Ask,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nix => "nix",
            Self::Stored => "stored",
            Self::Asking => "asking",
            Self::Dismissed => "dismissed",
            Self::Unshown => "unshown",
            Self::Unticked => "unticked",
            Self::Unknown => "unknown",
            Self::Sandboxed => "sandboxed",
            Self::Store => "store",
            Self::Unidentified => "unidentified",
            Self::Direct => "direct",
            Self::Ask => "ask",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub outcome: Outcome,
    pub reason: Option<Reason>,
    /// Keys of the grant's lines this app does not get.
    pub omitted: Vec<&'static str>,
}

impl Item {
    fn new(outcome: Outcome, reason: Reason) -> Self {
        Self {
            outcome,
            reason: Some(reason),
            omitted: Vec::new(),
        }
    }
}

/// Every item asked for, by id.
pub type Results = BTreeMap<String, Item>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Invalid(String),
    InUse(String),
    TooMany(String),
    Unavailable(String),
}

/// Who asks: checked by the bus side.
#[derive(Debug, Clone)]
pub struct Asker {
    /// The connection's unique name.
    pub owner: String,
    pub app: String,
    /// From its desktop entry, else its id.
    pub name: String,
    pub sandboxed: bool,
    /// xdg-desktop-portal looks it up as `app`
    /// ([`crate::extapp::Caller::portal_knows`]).
    pub portal: bool,
    /// A Flatpak with `--device=all`.
    pub all_devices: bool,
}

impl Asker {
    /// Why the app cannot be given `p` at all, if it cannot.
    fn unsupported(&self, p: &Permission) -> Option<Reason> {
        if p.host_only && self.sandboxed {
            Some(Reason::Sandboxed)
        } else if p.portal && !self.portal {
            Some(Reason::Unidentified)
        } else if p.id == grants::CAMERA.id && self.all_devices {
            Some(Reason::Direct)
        } else {
            None
        }
    }
}

/// An item's answer in the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Approved,
    Denied,
    /// The portals' `ask`: ask each time, and keep no answer.
    Ask,
    None,
}

impl Held {
    /// A portal's values as the portal reads them: exactly one of `yes`,
    /// `no` and `ask`, and anything else is no answer.
    fn of(p: &Permission, values: Option<&[String]>) -> Self {
        if p.portal {
            return match values {
                Some([v]) if v == "yes" => Self::Approved,
                Some([v]) if v == "no" => Self::Denied,
                Some([v]) if v == "ask" => Self::Ask,
                _ => Self::None,
            };
        }
        match Approval::from_values(values) {
            Approval::Approved => Self::Approved,
            Approval::Denied => Self::Denied,
            Approval::Pending => Self::None,
        }
    }
}

/// The portals' permissions Nix answers, for [`Batch::new`]: (permission id,
/// app id, allowed), from the checked entries
/// ([`crate::portal::permissions::nix_grants`]).
pub fn nix_portal(
    nix: &[crate::portal::permissions::NixGrant],
) -> impl Iterator<Item = (String, String, bool)> + '_ {
    nix.iter().filter_map(|n| {
        let p = grants::ALL
            .iter()
            .find(|p| p.portal && p.table == n.table && p.store_id(&n.app) == n.id)?;
        Some((p.id.to_owned(), n.app.clone(), n.values == ["yes"]))
    })
}

/// The signal, to one connection.
pub trait Signals: Send + Sync {
    fn answered<'a>(
        &'a self,
        owner: &'a str,
        request: u32,
        results: &'a Results,
    ) -> BoxFuture<'a, ()>;
}

/// The labels of the commands `app` has set, if any (the commands card
/// lists them; so does the batch card's row).
pub type CommandLabels = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

struct Card {
    owner: String,
    request: u32,
    task: Option<AbortHandle>,
}

#[derive(Default)]
struct Inner {
    next: u32,
    /// By app id.
    cards: BTreeMap<String, Card>,
    /// Apps whose card was put off with Not now.
    dismissed: HashSet<String>,
}

pub struct Batch {
    dialogs: Arc<Dialogs>,
    /// (permission id, app id): `true` allowed, `false` denied.
    nix: HashMap<(String, String), bool>,
    inner: Mutex<Inner>,
    /// A store table for each permission, by its id.
    grants: OnceLock<HashMap<&'static str, Arc<dyn Grants>>>,
    signals: OnceLock<Arc<dyn Signals>>,
    labels: OnceLock<CommandLabels>,
    share_labels: OnceLock<CommandLabels>,
}

/// The ids strata can ask for ahead.
pub fn known() -> Vec<String> {
    grants::ALL.iter().map(|p| p.id.to_owned()).collect()
}

/// The ids, checked: 1 to [`ITEMS_MAX`] of them, each plain and given once.
pub fn check_items(items: &[String]) -> Result<(), Refused> {
    if items.is_empty() {
        return Err(Refused::Invalid("ask for at least one permission".into()));
    }
    if items.len() > ITEMS_MAX {
        return Err(Refused::Invalid(format!(
            "at most {ITEMS_MAX} permissions a request"
        )));
    }
    let mut seen = HashSet::new();
    for id in items {
        if !plain_id(id, ID_MAX) {
            return Err(Refused::Invalid(format!("{id:?} is not a permission id")));
        }
        if !seen.insert(id.as_str()) {
            return Err(Refused::Invalid(format!("{id} is asked for twice")));
        }
    }
    Ok(())
}

impl Batch {
    /// `nix`: (permission id, app id, allowed), from
    /// `programs.strata.permissions`.
    pub fn new(
        dialogs: Arc<Dialogs>,
        nix: impl IntoIterator<Item = (String, String, bool)>,
    ) -> Arc<Self> {
        Arc::new(Self {
            dialogs,
            nix: nix.into_iter().map(|(p, a, b)| ((p, a), b)).collect(),
            inner: Mutex::new(Inner::default()),
            grants: OnceLock::new(),
            signals: OnceLock::new(),
            labels: OnceLock::new(),
            share_labels: OnceLock::new(),
        })
    }

    pub fn attach(
        &self,
        grants: HashMap<&'static str, Arc<dyn Grants>>,
        signals: Arc<dyn Signals>,
    ) {
        let _ = self.grants.set(grants);
        let _ = self.signals.set(signals);
    }

    pub fn use_command_labels(&self, labels: CommandLabels) {
        let _ = self.labels.set(labels);
    }

    /// The labels of the share targets an app set (#574), listed under the
    /// share row as on Share1's own card.
    pub fn use_share_labels(&self, labels: CommandLabels) {
        let _ = self.share_labels.set(labels);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn grants_for(&self, p: &Permission) -> Option<Arc<dyn Grants>> {
        self.grants.get()?.get(p.id).cloned()
    }

    /// The store's answer for `app`: `None` when it did not answer.
    async fn lookup(&self, p: &Permission, app: &str) -> Option<Held> {
        let grants = self.grants_for(p)?;
        match grants.lookup(&p.store_id(app), app).await {
            Ok(values) => Some(Held::of(p, values.as_deref())),
            Err(err) => {
                tracing::warn!(
                    "permissions1: the permission store did not answer for {app}'s {} ({err})",
                    p.id
                );
                None
            }
        }
    }

    /// Asks for `items` (checked with [`check_items`]) for `asker`. Returns
    /// the card's request number (0 with no card) and each item as it is
    /// now; the card's answer comes as `Answered`.
    pub async fn request(
        self: &Arc<Self>,
        asker: &Asker,
        items: &[String],
    ) -> Result<(u32, Results), Refused> {
        check_items(items)?;
        if self.grants.get().is_none() {
            return Err(Refused::Unavailable("no permission store".into()));
        }
        let app = asker.app.as_str();
        let name = match clip(&asker.name, APP_NAME_MAX) {
            n if n.is_empty() => app.to_owned(),
            n => n,
        };
        let mut results = Results::new();
        // In the registry's order, as the card lists them.
        let mut ask: Vec<&'static Permission> = Vec::new();
        let mut granted: Vec<(&'static Permission, Reason)> = Vec::new();
        for id in items {
            let Some(p) = grants::get(id) else {
                results.insert(id.clone(), Item::new(Outcome::Unsupported, Reason::Unknown));
                continue;
            };
            if let Some(why) = asker.unsupported(p) {
                results.insert(id.clone(), Item::new(Outcome::Unsupported, why));
                continue;
            }
            let (_, omitted) = p.lines(&name, asker.sandboxed);
            let mut item = match self.nix.get(&(p.id.to_owned(), app.to_owned())) {
                Some(true) => {
                    granted.push((p, Reason::Nix));
                    Item::new(Outcome::Approved, Reason::Nix)
                }
                Some(false) => Item::new(Outcome::Denied, Reason::Nix),
                None => match self.lookup(p, app).await {
                    Some(Held::Approved) => {
                        granted.push((p, Reason::Stored));
                        Item::new(Outcome::Approved, Reason::Stored)
                    }
                    Some(Held::Denied) => Item::new(Outcome::Denied, Reason::Stored),
                    Some(Held::Ask) => Item::new(Outcome::Pending, Reason::Ask),
                    Some(Held::None) => {
                        ask.push(p);
                        Item::new(Outcome::Pending, Reason::Asking)
                    }
                    None => Item::new(Outcome::Pending, Reason::Store),
                },
            };
            item.omitted = omitted;
            results.insert(id.clone(), item);
        }
        let order = |p: &&Permission| grants::ALL.iter().position(|q| q.id == p.id);
        ask.sort_by_key(order);
        granted.sort_by_key(|(p, _)| order(p));
        if ask.is_empty() {
            return Ok((0, results));
        }
        let mut inner = self.lock();
        if inner.dismissed.contains(app) {
            for p in &ask {
                results.insert(
                    p.id.to_owned(),
                    Item {
                        reason: Some(Reason::Dismissed),
                        ..results[p.id].clone()
                    },
                );
            }
            return Ok((0, results));
        }
        if inner.cards.contains_key(app) {
            return Err(Refused::InUse(format!("{app} already has a card up")));
        }
        if inner.cards.len() >= PENDING_APPS_MAX {
            return Err(Refused::TooMany(format!(
                "at most {PENDING_APPS_MAX} apps wait for an answer"
            )));
        }
        inner.next = inner.next.wrapping_add(1).max(1);
        let request = inner.next;
        let body = self.card_body(&name, asker.sandboxed, app, &ask, &granted);
        let dialog = Ask {
            kind: KIND.into(),
            app_id: app.to_owned(),
            parent: String::new(),
            body,
        };
        inner.cards.insert(
            app.to_owned(),
            Card {
                owner: asker.owner.clone(),
                request,
                task: None,
            },
        );
        let me = self.clone();
        let id = app.to_owned();
        let label = name.clone();
        let asked: Vec<&'static Permission> = ask.clone();
        let mut so_far = results.clone();
        let task = tokio::spawn(async move {
            let answer = me.dialogs.ask(dialog).await;
            // Not aborted from here on: the answer is stored whole, even if
            // the app leaves meanwhile.
            me.answering(&id, request);
            me.answered(&id, &label, request, &asked, answer, &mut so_far)
                .await;
        });
        if let Some(card) = inner.cards.get_mut(app) {
            if card.request == request {
                card.task = Some(task.abort_handle());
            }
        }
        drop(inner);
        tracing::info!(
            "permissions1: asking for {app}: {}",
            ask.iter().map(|p| p.id).collect::<Vec<_>>().join(", ")
        );
        Ok((request, results))
    }

    /// The `permissions` dialog's body (docs/protocol.md).
    fn card_body(
        &self,
        name: &str,
        sandboxed: bool,
        app: &str,
        ask: &[&'static Permission],
        granted: &[(&'static Permission, Reason)],
    ) -> Value {
        let rows: Vec<Value> = ask
            .iter()
            .map(|p| {
                let mut lines = p.lines(name, sandboxed).0;
                if p.id == grants::COMMANDS.id {
                    let labels = self.labels.get().map(|l| l(app)).unwrap_or_default();
                    if !labels.is_empty() {
                        lines = labels;
                    }
                }
                if p.id == grants::SHARE.id {
                    let labels = self.share_labels.get().map(|l| l(app)).unwrap_or_default();
                    lines.extend(labels.iter().map(|l| crate::sendto::listed(l)));
                }
                json!({ "id": p.id, "name": p.name, "lines": lines })
            })
            .collect();
        let locked: Vec<Value> = granted
            .iter()
            .map(|(p, why)| json!({ "id": p.id, "name": p.name, "by": why.as_str() }))
            .collect();
        json!({
            "title": format!("Let {name} use these?"),
            "subtitle": CARD_SUBTITLE,
            "items": rows,
            "granted": locked,
        })
    }

    /// The shell answered request `request` of `app`, which asked `asked`.
    async fn answered(
        self: &Arc<Self>,
        app: &str,
        name: &str,
        request: u32,
        asked: &[&'static Permission],
        answer: Answer,
        results: &mut Results,
    ) {
        // 0 is an answer: `answer` "allow" with the ticked ids in
        // `allowed`, or "deny". 1 is Not now, anything else no shell. An
        // answer of another shape stores nothing.
        let choice: Option<HashMap<&'static str, bool>> = match answer.response {
            0 => match answer.results.get("answer").and_then(Value::as_str) {
                Some("deny") => Some(asked.iter().map(|p| (p.id, false)).collect()),
                Some("allow") => {
                    let ticked: HashSet<&str> = answer
                        .results
                        .get("allowed")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).collect())
                        .unwrap_or_default();
                    Some(
                        asked
                            .iter()
                            .filter(|p| ticked.contains(p.id))
                            .map(|p| (p.id, true))
                            .collect(),
                    )
                }
                _ => None,
            },
            _ => None,
        };
        let unanswered = match (&choice, answer.response) {
            (Some(_), _) => Reason::Unticked,
            (None, 2) => Reason::Unshown,
            (None, _) => Reason::Dismissed,
        };
        for p in asked {
            let item = results
                .get_mut(p.id)
                .expect("every asked item has a result");
            let Some(&allow) = choice.as_ref().and_then(|c| c.get(p.id)) else {
                item.reason = Some(unanswered);
                continue;
            };
            // Answered elsewhere meanwhile (its own card, Permissions
            // mode): that answer stands.
            match self.lookup(p, app).await {
                Some(Held::Approved) => {
                    item.outcome = Outcome::Approved;
                    item.reason = Some(Reason::Stored);
                    continue;
                }
                Some(Held::Denied) => {
                    item.outcome = Outcome::Denied;
                    item.reason = Some(Reason::Stored);
                    continue;
                }
                Some(Held::Ask) => {
                    item.reason = Some(Reason::Ask);
                    continue;
                }
                Some(Held::None) => {}
                None => {
                    item.reason = Some(Reason::Store);
                    continue;
                }
            }
            let label = if p.labelled { name } else { "" };
            let stored = match self.grants_for(p) {
                Some(g) => g.answer(&p.store_id(app), app, allow, label).await,
                None => Err(zbus::Error::Failure("no permission store".into())),
            };
            let item = results.get_mut(p.id).expect("asked");
            match stored {
                Ok(()) => {
                    item.outcome = if allow {
                        Outcome::Approved
                    } else {
                        Outcome::Denied
                    };
                    item.reason = None;
                }
                Err(err) => {
                    tracing::warn!(
                        "permissions1: the permission store did not keep {app}'s {} ({err})",
                        p.id
                    );
                    item.reason = Some(Reason::Store);
                }
            }
        }
        let owner = {
            let mut inner = self.lock();
            if unanswered == Reason::Dismissed && choice.is_none() {
                inner.dismissed.insert(app.to_owned());
            }
            match inner.cards.get(app) {
                Some(c) if c.request == request => inner.cards.remove(app).map(|c| c.owner),
                _ => None,
            }
        };
        tracing::info!("permissions1: {app} answered ({})", unanswered.as_str());
        if let (Some(owner), Some(s)) = (owner, self.signals.get()) {
            s.answered(&owner, request, results).await;
        }
    }

    /// Request `request` of `app` has its answer: its task may no longer
    /// be aborted.
    fn answering(&self, app: &str, request: u32) {
        if let Some(card) = self.lock().cards.get_mut(app) {
            if card.request == request {
                card.task = None;
            }
        }
    }

    /// The connection `owner` left the bus: its card goes, and nothing is
    /// stored.
    pub fn owner_gone(&self, owner: &str) {
        let mut inner = self.lock();
        let gone: Vec<String> = inner
            .cards
            .iter()
            .filter(|(_, c)| c.owner == owner)
            .map(|(k, _)| k.clone())
            .collect();
        for app in gone {
            if let Some(task) = inner.cards.remove(&app).and_then(|c| c.task) {
                task.abort();
            }
            tracing::info!("permissions1: {app} ({owner}) left; its card goes");
        }
    }
}
