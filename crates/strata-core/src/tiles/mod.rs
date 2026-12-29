//! External overlay tiles (#367): a tile in the overlay that an app or a
//! user service asks for over D-Bus, shown once the user approves it.
//!
//! strata-core serves `art.calebstew.Strata.Tiles` ([`dbus`]). An app calls
//! `Register`, `Update` and `Remove` with a small dictionary (kind, label,
//! value, detail, an icon, its state, menu rows), and gets the user's
//! clicks back as `Action` signals, and its approval as `Approval`, both
//! sent to its own connection only. strata never calls the app, so an app
//! that hangs blocks nothing. The shell draws approved tiles from the
//! `tiles` part with the overlay's own Tile, SliderTile and ListPanel: no
//! QML and no pixels come from the app (docs/external-tiles.md).
//!
//! **Identity.** A tile is `<app-id>/<tile-id>`. The app names its app id,
//! and the claim is checked ([`crate::extapp::verify`]): a Flatpak must name its own id
//! (`.flatpak-info`, as the Background portal reads it); a host process
//! must own the claimed well-known name, or run in a systemd unit named for
//! the app (`app-…-<id>-….scope`, [`crate::extapp::portal_unit_id`]). Host
//! processes all run as the user, so the host checks keep honest apps
//! apart; only Flatpaks are separated for real, as with the portals.
//!
//! **Approval** is kept in the XDG permission store, in table [`TABLE`]:
//! id `<app-id>/<tile-id>`, app `<app-id>`, `["yes"]` or `["no"]`, and the
//! label the tile had then as its data, so the palette's Permissions mode
//! lists and revokes tile grants as it does the portals'. A tile named in
//! Nix (`overlay.tiles`, `overlay.sliders`, or `programs.strata.permissions.tiles`)
//! is answered without asking: approved, or, for a `permissions.tiles`
//! `false`, denied even when placed. Nothing is written for it. A tile with
//! no answer is pending: the Access card asks the user (one card per tile,
//! its app's name, label and kind; a later `Register` or `Update` updates it,
//! and it goes when the tile does). Allow and Deny are stored, Esc denies; a
//! card no shell showed is not an answer, and the tile asks again at its next
//! `Register`. A store that does not answer leaves the tile pending, with no
//! card.
//!
//! **Lifecycle.** A tile lives as long as the connection that registered
//! it. When that connection leaves, a pending tile goes at once and an
//! approved one is kept for [`GONE_GRACE`] as `gone` (dimmed in its slot),
//! so an app that restarts takes the same slot back. While its connection
//! lives, no other connection may take the same tile ([`Refused::InUse`]).
//!
//! **Untrusted.** Every string is plain text, cut to its limit; the whole
//! dictionary is at most [`MESSAGE_MAX`] bytes; an app has at most
//! [`PER_APP_MAX`] tiles and there are [`TOTAL_MAX`] in all, besides at
//! most [`PENDING_MAX`] waiting for an answer ([`PENDING_PER_APP_MAX`] an
//! app). The part is
//! published at most once per [`TICK`], so an app sending a flood of
//! updates costs the shell ten redraws a second.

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
use tokio::time::Instant;

use crate::extapp::{
    clip, plain_id, valid_icon, valid_path, want_bool, want_num, want_str, Approval, Invalid, Val,
    GLYPH_MAX, PATH_MAX,
};
pub use crate::extapp::{BoxFuture, Grants, ServerStatus};
use crate::portal::access::{self, Dialog};
use crate::portal::dialog::{Answer, Ask, Dialogs};
use crate::state::StateHub;

pub const NAME: &str = "art.calebstew.Strata.Tiles";
pub const PATH: &str = "/art/calebstew/Strata/Tiles";
pub const INTERFACE: &str = "art.calebstew.Strata.Tiles1";
pub const VERSION: u32 = 1;
/// The permission store table approvals are kept in.
pub const TABLE: &str = "strata-tiles";
/// The state part.
pub const PART: &str = "tiles";

pub const PER_APP_MAX: usize = 4;
/// Approved and denied tiles; pending ones have their own limits, so
/// requests nobody answers never keep an approved tile out.
pub const TOTAL_MAX: usize = 32;
pub const PENDING_MAX: usize = 8;
pub const PENDING_PER_APP_MAX: usize = 2;
/// The serialised body of a `Register` or `Update`.
pub const MESSAGE_MAX: usize = 16 * 1024;
pub const LABEL_MAX: usize = 24;
pub const VALUE_MAX: usize = 32;
pub const DETAIL_MAX: usize = 64;
pub const ITEMS_MAX: usize = 12;
pub const ITEM_LABEL_MAX: usize = 48;
pub const ITEM_META_MAX: usize = 24;
pub const ITEMS_TITLE_MAX: usize = 40;
pub const TILE_ID_MAX: usize = 32;
pub const APP_NAME_MAX: usize = 48;
pub const CARD_TITLE: &str = "Add a tile to the overlay?";

/// How often the part is published, and timers checked.
pub const TICK: Duration = Duration::from_millis(100);
/// How long a tile whose app left stays, dimmed.
pub const GONE_GRACE: Duration = Duration::from_secs(10);
/// How long a toggle waits for the app's new `on` before it gives up.
pub const WAIT_MAX: Duration = Duration::from_secs(3);
/// The least time between two `level` actions of one slider.
pub const LEVEL_GAP: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Toggle,
    Menu,
    Button,
    Text,
    Slider,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "toggle" => Self::Toggle,
            "menu" => Self::Menu,
            "button" => Self::Button,
            "text" => Self::Text,
            "slider" => Self::Slider,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Menu => "menu",
            Self::Button => "button",
            Self::Text => "text",
            Self::Slider => "slider",
        }
    }

    fn has_items(self) -> bool {
        matches!(self, Self::Toggle | Self::Menu)
    }

    /// The Access card's line naming the kind.
    pub fn card_words(self, has_items: bool) -> &'static str {
        match self {
            Self::Toggle if has_items => "Toggle with a menu",
            Self::Toggle => "Toggle",
            Self::Menu => "Menu",
            Self::Button => "Button",
            Self::Slider => "Slider",
            Self::Text => "Information only",
        }
    }
}

/// What a card calls a tile: its label, else its id.
pub fn shown_label<'a>(label: &'a str, id: &'a str) -> &'a str {
    if label.is_empty() {
        id
    } else {
        label
    }
}

/// The Access card's body: who wants which tile, and of what kind.
pub fn card_body(name: &str, id: &str, kind: Kind, props: &Props) -> Value {
    let label = shown_label(&props.label, id);
    Dialog {
        title: CARD_TITLE.into(),
        subtitle: format!("{name} wants a tile: \u{201c}{label}\u{201d}"),
        body: kind.card_words(!props.items.is_empty()).into(),
        grant_label: "Allow".into(),
        deny_label: "Deny".into(),
        icon: String::new(),
        modal: true,
        choices: Vec::new(),
        advisory: false,
    }
    .view()
}

/// One menu row.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub meta: String,
    pub current: bool,
    pub glyph: String,
}

/// What the app said about its tile, cleaned.
#[derive(Debug, Clone, PartialEq)]
pub struct Props {
    pub label: String,
    pub value: String,
    pub detail: String,
    pub glyph: String,
    pub glyph_path: String,
    pub icon: String,
    pub on: bool,
    pub enabled: bool,
    /// 0 to 1; below 0, no level (the slider shows "--").
    pub level: f64,
    pub step: f64,
    /// How far along the tile's work is, 0 to 1, shown as a fill across
    /// the tile (#522); below 0, none. Every kind but slider.
    pub progress: f64,
    /// Working, with no figure to show (#532): a band sweeps across the
    /// tile while there is no `progress`. Every kind but slider.
    pub busy: bool,
    pub items: Vec<Item>,
    pub items_title: String,
}

impl Default for Props {
    fn default() -> Self {
        Self {
            label: String::new(),
            value: String::new(),
            detail: String::new(),
            glyph: String::new(),
            glyph_path: String::new(),
            icon: String::new(),
            on: false,
            enabled: true,
            level: -1.0,
            step: 0.05,
            progress: -1.0,
            busy: false,
            items: Vec::new(),
            items_title: String::new(),
        }
    }
}

pub fn valid_tile_id(s: &str) -> bool {
    plain_id(s, TILE_ID_MAX)
}

fn item(row: &BTreeMap<String, Val>) -> Result<Item, Invalid> {
    let mut it = Item::default();
    for (k, v) in row {
        match k.as_str() {
            "id" => it.id = want_str("items.id", v)?.to_owned(),
            "label" => it.label = clip(want_str("items.label", v)?, ITEM_LABEL_MAX),
            "meta" => it.meta = clip(want_str("items.meta", v)?, ITEM_META_MAX),
            "current" => it.current = want_bool("items.current", v)?,
            "glyph" => {
                let g = want_str("items.glyph", v)?;
                it.glyph = if plain_id(g, GLYPH_MAX) {
                    g.to_owned()
                } else {
                    String::new()
                };
            }
            _ => {}
        }
    }
    if !plain_id(&it.id, TILE_ID_MAX) {
        return Err(Invalid(
            "each item needs an id of a-z, 0-9 and -, at most 32".into(),
        ));
    }
    Ok(it)
}

impl Props {
    /// Applies `changes`: unknown keys are ignored, a known key of the
    /// wrong type fails the whole change (nothing is applied).
    pub fn apply(&mut self, kind: Kind, changes: &BTreeMap<String, Val>) -> Result<(), Invalid> {
        let mut next = self.clone();
        for (k, v) in changes {
            match k.as_str() {
                "label" => next.label = clip(want_str(k, v)?, LABEL_MAX),
                "value" => next.value = clip(want_str(k, v)?, VALUE_MAX),
                "detail" => next.detail = clip(want_str(k, v)?, DETAIL_MAX),
                "glyph" => {
                    let g = want_str(k, v)?;
                    // A name the shell may not know draws nothing: the next
                    // icon is used.
                    next.glyph = if plain_id(g, GLYPH_MAX) {
                        g.to_owned()
                    } else {
                        String::new()
                    };
                }
                "glyph-path" => {
                    let p = want_str(k, v)?;
                    if !valid_path(p) {
                        return Err(Invalid(format!(
                            "glyph-path must be SVG path data of at most {PATH_MAX} bytes"
                        )));
                    }
                    next.glyph_path = p.trim().to_owned();
                }
                "icon" => {
                    let i = want_str(k, v)?;
                    next.icon = if valid_icon(i) {
                        i.to_owned()
                    } else {
                        String::new()
                    };
                }
                "on" => next.on = want_bool(k, v)?,
                "enabled" => next.enabled = want_bool(k, v)?,
                "level" => {
                    let l = want_num(k, v)?;
                    next.level = if l < 0.0 { -1.0 } else { l.min(1.0) };
                }
                "step" => next.step = want_num(k, v)?.clamp(0.01, 0.5),
                // A slider's level is its fill already.
                "progress" if kind != Kind::Slider => {
                    let p = want_num(k, v)?;
                    next.progress = if p < 0.0 { -1.0 } else { p.min(1.0) };
                }
                "busy" if kind != Kind::Slider => next.busy = want_bool(k, v)?,
                "items" if kind.has_items() => {
                    let Val::Dicts(rows) = v else {
                        return Err(Invalid("items must be an array of dictionaries".into()));
                    };
                    if rows.len() > ITEMS_MAX {
                        return Err(Invalid(format!("at most {ITEMS_MAX} items")));
                    }
                    let mut items = Vec::with_capacity(rows.len());
                    for row in rows {
                        let it = item(row)?;
                        if items.iter().any(|i: &Item| i.id == it.id) {
                            return Err(Invalid(format!("item id {} is there twice", it.id)));
                        }
                        items.push(it);
                    }
                    next.items = items;
                }
                "items-title" if kind.has_items() => {
                    next.items_title = clip(want_str(k, v)?, ITEMS_TITLE_MAX)
                }
                _ => {}
            }
        }
        *self = next;
        Ok(())
    }
}

/// Why a call was refused, each its own D-Bus error ([`dbus`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    InvalidTile(String),
    TooMany(String),
    InUse(String),
    NoSuchTile(String),
}

/// A value sent with an action.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionValue {
    Bool(bool),
    Str(String),
    Num(f64),
}

/// What strata-core sends apps: unicast signals, in [`dbus`].
pub trait Signals: Send + Sync {
    fn action<'a>(
        &'a self,
        owner: &'a str,
        tile: &'a str,
        action: &'a str,
        value: ActionValue,
    ) -> BoxFuture<'a, ()>;
    fn approval<'a>(
        &'a self,
        owner: &'a str,
        tile: &'a str,
        approval: Approval,
    ) -> BoxFuture<'a, ()>;
}

#[derive(Debug)]
struct Card {
    task: AbortHandle,
    /// The dialog's id, once it is in the part.
    dialog: Option<u64>,
}

#[derive(Debug)]
struct Tile {
    app: String,
    /// The app's name, for the Access card.
    name: String,
    id: String,
    owner: String,
    kind: Kind,
    props: Props,
    approval: Approval,
    /// Named in Nix: approved or denied as Nix says, and the store is not
    /// asked.
    nix: bool,
    /// Whether the store answered, so an answer can be kept.
    asks: bool,
    card: Option<Card>,
    gone: Option<Instant>,
    waiting: Option<Instant>,
    last_level: Option<Instant>,
    /// A level held back by [`LEVEL_GAP`], sent on a tick.
    held_level: Option<f64>,
}

impl Tile {
    fn key(&self) -> String {
        key(&self.app, &self.id)
    }

    fn drop_card(&mut self) {
        if let Some(card) = self.card.take() {
            card.task.abort();
        }
    }
}

pub fn key(app: &str, id: &str) -> String {
    format!("{app}/{id}")
}

struct Inner {
    tiles: BTreeMap<String, Tile>,
    dirty: bool,
    status: ServerStatus,
}

pub struct Tiles {
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    /// The `<app-id>/<tile-id>` keys named in Nix: `true` is approved,
    /// `false` denied. The store is not asked for either.
    nix: HashMap<String, bool>,
    inner: Mutex<Inner>,
    grants: OnceLock<Arc<dyn Grants>>,
    signals: OnceLock<Arc<dyn Signals>>,
}

impl Tiles {
    pub fn new(
        hub: Arc<StateHub>,
        dialogs: Arc<Dialogs>,
        nix: impl IntoIterator<Item = (String, bool)>,
    ) -> Arc<Self> {
        let tiles = Arc::new(Self {
            hub,
            dialogs,
            nix: nix.into_iter().collect(),
            inner: Mutex::new(Inner {
                tiles: BTreeMap::new(),
                dirty: true,
                status: ServerStatus::Starting,
            }),
            grants: OnceLock::new(),
            signals: OnceLock::new(),
        });
        tiles.publish();
        tiles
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

    /// Adds or takes over a tile; returns its approval. Asks the user when
    /// the tile has no answer yet.
    pub async fn register(
        self: &Arc<Self>,
        owner: &str,
        app: &str,
        name: &str,
        id: &str,
        changes: &BTreeMap<String, Val>,
    ) -> Result<Approval, Refused> {
        if !valid_tile_id(id) {
            return Err(Refused::InvalidTile(format!(
                "the tile id must be 1 to {TILE_ID_MAX} of a-z, 0-9 and -"
            )));
        }
        let kind = match changes.get("kind") {
            Some(Val::Str(k)) => {
                Kind::parse(k).ok_or_else(|| Refused::InvalidTile(format!("unknown kind {k:?}")))?
            }
            Some(_) => return Err(Refused::InvalidTile("kind must be a string".into())),
            None => return Err(Refused::InvalidTile("kind is missing".into())),
        };
        let mut props = Props::default();
        props
            .apply(kind, changes)
            .map_err(|Invalid(m)| Refused::InvalidTile(m))?;
        let k = key(app, id);
        Self::check_room(&self.lock(), owner, app, &k, None)?;

        let nix = self.nix.get(&k).copied();
        let (approval, asks) = if let Some(allowed) = nix {
            let a = if allowed {
                Approval::Approved
            } else {
                Approval::Denied
            };
            (a, false)
        } else {
            match self.grants.get() {
                Some(g) => match g.lookup(&k, app).await {
                    Ok(values) => (Approval::from_values(values.as_deref()), true),
                    Err(err) => {
                        tracing::warn!(
                            "tiles: the permission store did not answer for {k} ({err})"
                        );
                        (Approval::Pending, false)
                    }
                },
                None => (Approval::Pending, false),
            }
        };

        let mut inner = self.lock();
        // Checked again, now with its approval: another registration may
        // have come in meanwhile.
        Self::check_room(&inner, owner, app, &k, Some(approval))?;
        let name = match clip(name, APP_NAME_MAX) {
            n if n.is_empty() => app.to_owned(),
            n => n,
        };
        let card = inner.tiles.remove(&k).and_then(|mut t| t.card.take());
        let card = match card {
            Some(old) if approval != Approval::Pending => {
                old.task.abort();
                None
            }
            card => card,
        };
        inner.tiles.insert(
            k.clone(),
            Tile {
                app: app.to_owned(),
                name,
                id: id.to_owned(),
                owner: owner.to_owned(),
                kind,
                props,
                approval,
                nix: nix.is_some(),
                asks,
                card,
                gone: None,
                waiting: None,
                last_level: None,
                held_level: None,
            },
        );
        inner.dirty = true;
        let mut update = None;
        if approval == Approval::Pending && asks {
            match inner.tiles.get(&k).and_then(|t| t.card.as_ref()) {
                Some(card) => update = card.dialog,
                None => self.ask(&mut inner, &k),
            }
        }
        let body = update.and_then(|_| inner.tiles.get(&k).map(Self::body_of));
        drop(inner);
        if let (Some(id), Some(body)) = (update, body) {
            self.dialogs.update(id, body);
        }
        tracing::info!("tiles: {k} registered by {owner} ({})", approval.as_str());
        Ok(approval)
    }

    fn body_of(t: &Tile) -> Value {
        card_body(&t.name, &t.id, t.kind, &t.props)
    }

    /// Puts the Access card up for tile `k`, which is in `inner`.
    fn ask(self: &Arc<Self>, inner: &mut Inner, k: &str) {
        let Some(t) = inner.tiles.get_mut(k) else {
            return;
        };
        let ask = Ask {
            kind: access::KIND.into(),
            app_id: t.app.clone(),
            parent: String::new(),
            body: Self::body_of(t),
        };
        let me = self.clone();
        let key = k.to_owned();
        let task = tokio::spawn(async move {
            let listed = me.clone();
            let listed_key = key.clone();
            let answer = me
                .dialogs
                .ask_with(ask, move |dialog| listed.listed(&listed_key, dialog))
                .await;
            me.answered(&key, answer).await;
        });
        t.card = Some(Card {
            task: task.abort_handle(),
            dialog: None,
        });
    }

    /// The card is in the part as dialog `dialog`; the tile may have
    /// changed since it was asked.
    fn listed(&self, k: &str, dialog: u64) {
        let body = {
            let mut inner = self.lock();
            let Some(t) = inner.tiles.get_mut(k) else {
                return;
            };
            let Some(card) = t.card.as_mut() else {
                return;
            };
            card.dialog = Some(dialog);
            Self::body_of(t)
        };
        self.dialogs.update(dialog, body);
    }

    async fn answered(self: &Arc<Self>, k: &str, answer: Answer) {
        let (app, label) = {
            let mut inner = self.lock();
            let Some(t) = inner.tiles.get_mut(k) else {
                return;
            };
            // Not aborted from here on: the answer is stored whole.
            t.card = None;
            (t.app.clone(), t.props.label.clone())
        };
        // 0 is Allow; Deny and Esc are 1. Anything else is no answer: no
        // shell showed the card, and that must not deny the tile for good.
        let allow = match answer.response {
            0 => true,
            1 => false,
            _ => return,
        };
        let Some(grants) = self.grants.get() else {
            return;
        };
        if let Err(err) = grants.answer(k, &app, allow, &label).await {
            tracing::warn!("tiles: the permission store did not keep {k}'s answer ({err})");
            return;
        }
        let mut values = HashMap::new();
        values.insert(app, vec![if allow { "yes" } else { "no" }.to_owned()]);
        // The store's own Changed says the same, later.
        self.store_changed(k, Some(&values)).await;
    }

    /// Whether `owner` may register `k`; the limits by approval only once
    /// it is known.
    fn check_room(
        inner: &Inner,
        owner: &str,
        app: &str,
        k: &str,
        approval: Option<Approval>,
    ) -> Result<(), Refused> {
        // `Update` and `Remove` name a tile by its id alone: one id per
        // connection, whatever app ids it owns.
        if let Some((other, _)) = inner.tiles.iter().find(|(key, t)| {
            *key != k
                && t.owner == owner
                && t.gone.is_none()
                && Some(t.id.as_str()) == k.rsplit('/').next()
        }) {
            return Err(Refused::InUse(format!(
                "this connection already has a tile with that id, {other}"
            )));
        }
        if let Some(t) = inner.tiles.get(k) {
            if t.gone.is_none() && t.owner != owner {
                return Err(Refused::InUse(format!(
                    "{k} is registered by another connection"
                )));
            }
            // Taking over its own tile, or one whose app left: no new room.
            return Ok(());
        }
        if inner.tiles.values().filter(|t| t.app == app).count() >= PER_APP_MAX {
            return Err(Refused::TooMany(format!(
                "an app has at most {PER_APP_MAX} tiles"
            )));
        }
        let pending = |t: &&Tile| t.approval == Approval::Pending;
        match approval {
            None => {}
            Some(Approval::Pending) => {
                if inner.tiles.values().filter(pending).count() >= PENDING_MAX {
                    return Err(Refused::TooMany(format!(
                        "at most {PENDING_MAX} tiles wait for an answer"
                    )));
                }
                let mine = inner
                    .tiles
                    .values()
                    .filter(pending)
                    .filter(|t| t.app == app);
                if mine.count() >= PENDING_PER_APP_MAX {
                    return Err(Refused::TooMany(format!(
                        "an app has at most {PENDING_PER_APP_MAX} tiles waiting for an answer"
                    )));
                }
            }
            Some(_) if inner.tiles.values().filter(|t| !pending(t)).count() >= TOTAL_MAX => {
                return Err(Refused::TooMany(format!("at most {TOTAL_MAX} tiles")));
            }
            Some(_) => {}
        }
        Ok(())
    }

    fn owned_key(inner: &Inner, owner: &str, id: &str) -> Option<String> {
        inner
            .tiles
            .iter()
            .find(|(_, t)| t.owner == owner && t.id == id && t.gone.is_none())
            .map(|(k, _)| k.clone())
    }

    pub fn update(
        &self,
        owner: &str,
        id: &str,
        changes: &BTreeMap<String, Val>,
    ) -> Result<(), Refused> {
        let mut inner = self.lock();
        let k = Self::owned_key(&inner, owner, id)
            .ok_or_else(|| Refused::NoSuchTile(format!("no tile {id} of yours")))?;
        let t = inner.tiles.get_mut(&k).expect("found above");
        if let Some(Val::Str(kind)) = changes.get("kind") {
            if Kind::parse(kind) != Some(t.kind) {
                return Err(Refused::InvalidTile("the kind is fixed at Register".into()));
            }
        }
        t.props
            .apply(t.kind, changes)
            .map_err(|Invalid(m)| Refused::InvalidTile(m))?;
        if changes.contains_key("on") {
            t.waiting = None;
        }
        let card = t
            .card
            .as_ref()
            .and_then(|c| c.dialog)
            .filter(|_| t.approval == Approval::Pending)
            .map(|dialog| (dialog, Self::body_of(t)));
        inner.dirty = true;
        drop(inner);
        if let Some((dialog, body)) = card {
            self.dialogs.update(dialog, body);
        }
        Ok(())
    }

    pub fn remove(&self, owner: &str, id: &str) -> Result<(), Refused> {
        let mut inner = self.lock();
        let k = Self::owned_key(&inner, owner, id)
            .ok_or_else(|| Refused::NoSuchTile(format!("no tile {id} of yours")))?;
        if let Some(mut t) = inner.tiles.remove(&k) {
            t.drop_card();
        }
        inner.dirty = true;
        tracing::info!("tiles: {k} removed");
        Ok(())
    }

    /// The connection `owner` left the bus.
    pub fn owner_gone(&self, owner: &str) {
        let now = Instant::now();
        let mut inner = self.lock();
        let before = inner.tiles.len();
        // The tiles that go take their cards with them.
        for t in inner.tiles.values_mut() {
            if t.owner == owner && t.approval != Approval::Approved {
                t.drop_card();
            }
        }
        inner
            .tiles
            .retain(|_, t| t.owner != owner || t.approval == Approval::Approved);
        let mut changed = inner.tiles.len() != before;
        for t in inner.tiles.values_mut() {
            if t.owner == owner && t.gone.is_none() {
                t.gone = Some(now);
                t.waiting = None;
                t.held_level = None;
                changed = true;
            }
        }
        if changed {
            inner.dirty = true;
            tracing::info!("tiles: {owner} left");
        }
    }

    /// The store changed `key`: `apps` is its entries now, `None` when the
    /// id was deleted.
    pub async fn store_changed(
        self: &Arc<Self>,
        key: &str,
        apps: Option<&HashMap<String, Vec<String>>>,
    ) {
        let note = {
            let mut inner = self.lock();
            let Some(t) = inner.tiles.get_mut(key) else {
                return;
            };
            if t.nix {
                return;
            }
            let now = Approval::from_values(apps.and_then(|a| a.get(&t.app)).map(Vec::as_slice));
            if now == t.approval {
                return;
            }
            tracing::info!("tiles: {key} is now {}", now.as_str());
            t.approval = now;
            t.asks = true;
            t.waiting = None;
            let note = (t.gone.is_none()).then(|| (t.owner.clone(), t.id.clone()));
            if now != Approval::Pending {
                t.drop_card();
            }
            let asks_again = now == Approval::Pending && t.gone.is_none() && t.card.is_none();
            // A pending tile whose app left is not kept.
            if now != Approval::Approved && t.gone.is_some() {
                inner.tiles.remove(key);
            } else if asks_again {
                self.ask(&mut inner, key);
            }
            inner.dirty = true;
            note.map(|(o, i)| (o, i, now))
        };
        if let (Some((owner, id, approval)), Some(s)) = (note, self.signals.get()) {
            s.approval(&owner, &id, approval).await;
        }
    }

    /// The user acted on an approved tile.
    pub async fn action(&self, k: &str, action: &str, value: &Value) -> Result<(), RpcError> {
        let bad = |m: String| RpcError::new(codes::INVALID_PARAMS, m);
        let (owner, id, send) = {
            let mut inner = self.lock();
            let t = inner
                .tiles
                .get_mut(k)
                .ok_or_else(|| RpcError::new(codes::NOT_FOUND, format!("no tile {k}")))?;
            if t.approval != Approval::Approved || t.gone.is_some() || !t.props.enabled {
                return Err(bad(format!("{k} takes no input now")));
            }
            let send = match (t.kind, action) {
                (Kind::Toggle, "toggle") => {
                    t.waiting = Some(Instant::now());
                    Some(ActionValue::Bool(!t.props.on))
                }
                (Kind::Button, "press") => Some(ActionValue::Str(String::new())),
                (Kind::Toggle | Kind::Menu, "select") => {
                    let row = value.as_str().unwrap_or_default();
                    if !t.props.items.iter().any(|i| i.id == row) {
                        return Err(bad(format!("{k} has no item {row:?}")));
                    }
                    Some(ActionValue::Str(row.to_owned()))
                }
                (Kind::Toggle | Kind::Menu, "open") => {
                    Some(ActionValue::Bool(value.as_bool().unwrap_or(false)))
                }
                (Kind::Slider, "level") => {
                    let l = value
                        .as_f64()
                        .filter(|l| l.is_finite())
                        .ok_or_else(|| bad("level must be a number".into()))?
                        .clamp(0.0, 1.0);
                    let now = Instant::now();
                    if t.last_level.is_some_and(|at| now - at < LEVEL_GAP) {
                        t.held_level = Some(l);
                        None
                    } else {
                        t.last_level = Some(now);
                        t.held_level = None;
                        Some(ActionValue::Num(l))
                    }
                }
                (kind, _) => {
                    return Err(bad(format!("a {} tile takes no {action:?}", kind.as_str())))
                }
            };
            let out = (t.owner.clone(), t.id.clone(), send);
            if action == "toggle" {
                inner.dirty = true;
            }
            out
        };
        if let (Some(v), Some(s)) = (send, self.signals.get()) {
            s.action(&owner, &id, action, v).await;
        }
        Ok(())
    }

    /// Ends what has run out (gone tiles, waits), sends held levels, and
    /// publishes if anything changed. Called every [`TICK`].
    pub async fn tick(&self) {
        let now = Instant::now();
        let mut levels = Vec::new();
        let dirty = {
            let mut inner = self.lock();
            let before = inner.tiles.len();
            inner
                .tiles
                .retain(|_, t| t.gone.is_none_or(|at| now - at < GONE_GRACE));
            let mut dirty = inner.tiles.len() != before;
            for t in inner.tiles.values_mut() {
                if t.waiting.is_some_and(|at| now - at >= WAIT_MAX) {
                    t.waiting = None;
                    dirty = true;
                }
                if t.last_level.is_none_or(|at| now - at >= LEVEL_GAP) {
                    if let Some(l) = t.held_level.take() {
                        t.last_level = Some(now);
                        levels.push((t.owner.clone(), t.id.clone(), l));
                    }
                }
            }
            dirty || std::mem::take(&mut inner.dirty)
        };
        if dirty {
            self.publish();
        }
        if let Some(s) = self.signals.get() {
            for (owner, id, l) in levels {
                s.action(&owner, &id, "level", ActionValue::Num(l)).await;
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

    pub fn part(&self) -> Value {
        let inner = self.lock();
        let tiles: Vec<Value> = inner
            .tiles
            .values()
            .filter(|t| t.approval == Approval::Approved)
            .map(|t| {
                let p = &t.props;
                json!({
                    "key": t.key(),
                    "app": t.app,
                    "id": t.id,
                    "kind": t.kind.as_str(),
                    "label": p.label,
                    "value": p.value,
                    "detail": p.detail,
                    "glyph": p.glyph,
                    "glyphPath": p.glyph_path,
                    "icon": p.icon,
                    "on": p.on,
                    "enabled": p.enabled,
                    "level": p.level,
                    "step": p.step,
                    "progress": p.progress,
                    "busy": p.busy,
                    "items": p.items.iter().map(|i| json!({
                        "id": i.id,
                        "label": i.label,
                        "meta": i.meta,
                        "current": i.current,
                        "glyph": i.glyph,
                    })).collect::<Vec<_>>(),
                    "itemsTitle": p.items_title,
                    "nix": t.nix,
                    "gone": t.gone.is_some(),
                    "waiting": t.waiting.is_some(),
                })
            })
            .collect();
        json!({
            "server": inner.status.as_str(),
            "tiles": tiles,
        })
    }

    fn publish(&self) {
        let part = self.part();
        self.hub.set(PART, part);
    }
}
