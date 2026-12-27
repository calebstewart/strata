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
//! and the claim is checked ([`verify`]): a Flatpak must name its own id
//! (`.flatpak-info`, as the Background portal reads it); a host process
//! must own the claimed well-known name, or run in a systemd unit named for
//! the app (`app-…-<id>-….scope`, [`crate::tray::scope_app_id`]). Host
//! processes all run as the user, so the host checks keep honest apps
//! apart; only Flatpaks are separated for real, as with the portals.
//!
//! **Approval** is kept in the XDG permission store, in table [`TABLE`]:
//! id `<app-id>/<tile-id>`, app `<app-id>`, `["yes"]` or `["no"]`, and the
//! label the tile had then as its data, so the palette's Permissions mode
//! lists and revokes tile grants as it does the portals'. A tile named in
//! Nix (`overlay.tiles`, `overlay.sliders`) is approved without asking and
//! nothing is written for it. A tile with no answer is pending: the shell
//! shows a request row for it, never the tile. A store that does not answer
//! leaves the tile pending.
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
//! app). The request rows take one app's at a time, so one app's requests
//! never hide another's. The part is
//! published at most once per [`TICK`], so an app sending a flood of
//! updates costs the shell ten redraws a second.

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};
use tokio::time::Instant;

use crate::state::StateHub;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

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
pub const GLYPH_MAX: usize = 32;
pub const ICON_MAX: usize = 64;
pub const PATH_MAX: usize = 1024;
pub const APP_ID_MAX: usize = 255;
pub const TILE_ID_MAX: usize = 32;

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    Approved,
    Pending,
    Denied,
}

impl Approval {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Pending => "pending",
            Self::Denied => "denied",
        }
    }

    /// From an app's values in the store: `yes`, `no`, or none.
    pub fn from_values(values: Option<&[String]>) -> Self {
        match values.and_then(|v| v.first()).map(String::as_str) {
            Some("yes") => Self::Approved,
            Some("no") => Self::Denied,
            _ => Self::Pending,
        }
    }
}

/// A value from the app's dictionary, out of its D-Bus variant.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Str(String),
    Bool(bool),
    Num(f64),
    /// An array of dictionaries (`aa{sv}`): menu rows.
    Dicts(Vec<BTreeMap<String, Val>>),
    /// Any other type.
    Other,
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

/// Plain text: control characters and bidi overrides dropped, line breaks
/// and tabs as spaces, trimmed, and cut to `max` characters with "…".
pub fn clip(raw: &str, max: usize) -> String {
    let cleaned: String = raw
        .chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' => None,
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.chars().count() <= max {
        return cleaned.to_owned();
    }
    let mut out: String = cleaned.chars().take(max.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

/// `[a-z0-9-]`, 1 to `max`.
fn plain_id(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn valid_tile_id(s: &str) -> bool {
    plain_id(s, TILE_ID_MAX)
}

/// `[A-Za-z0-9_.-]`, 1 to 255, as Flatpak ids and bus names have.
pub fn valid_app_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= APP_ID_MAX
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// A theme icon name: `[A-Za-z0-9_.-]`, 1 to [`ICON_MAX`].
fn valid_icon(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= ICON_MAX
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// SVG path data: the path commands, numbers, and separators only.
fn valid_path(s: &str) -> bool {
    s.len() <= PATH_MAX
        && s.bytes().all(|b| {
            b.is_ascii_digit()
                || b" \t\n,.-+eE".contains(&b)
                || b"MmLlHhVvCcSsQqTtAaZz".contains(&b)
        })
}

/// What the dictionary got wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid(pub String);

fn want_str<'a>(key: &str, v: &'a Val) -> Result<&'a str, Invalid> {
    match v {
        Val::Str(s) => Ok(s),
        _ => Err(Invalid(format!("{key} must be a string"))),
    }
}

fn want_bool(key: &str, v: &Val) -> Result<bool, Invalid> {
    match v {
        Val::Bool(b) => Ok(*b),
        _ => Err(Invalid(format!("{key} must be a boolean"))),
    }
}

fn want_num(key: &str, v: &Val) -> Result<f64, Invalid> {
    match v {
        Val::Num(n) if n.is_finite() => Ok(*n),
        _ => Err(Invalid(format!("{key} must be a number"))),
    }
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

/// Whether `claim` is the caller's app id (see the module docs): `flatpak`
/// is the Flatpak the caller runs in, `owns_claim` whether it owns the
/// well-known name `claim`, `unit` the app id of its systemd unit.
pub fn verify(
    claim: &str,
    flatpak: Option<&str>,
    owns_claim: bool,
    unit: Option<&str>,
) -> Result<(), String> {
    if !valid_app_id(claim) {
        return Err("the app id must be 1 to 255 of A-Z, a-z, 0-9, _, . and -".into());
    }
    if let Some(f) = flatpak {
        return if f == claim {
            Ok(())
        } else {
            Err(format!("a Flatpak registers as its own app id, {f}"))
        };
    }
    if owns_claim || unit == Some(claim) {
        Ok(())
    } else {
        Err(format!(
            "{claim} is not the caller's: own the bus name {claim}, or run in its app unit"
        ))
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

/// The permission store's [`TABLE`], as tiles use it.
pub trait Grants: Send + Sync {
    /// The app's values for `key`, `None` when it has none.
    fn lookup<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<Option<Vec<String>>>>;
    /// Stores `yes` or `no` for the app, and the tile's label.
    fn answer<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
        allow: bool,
        label: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>>;
}

/// Whether the service has its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStatus {
    Starting,
    Owned,
    Taken,
    Unavailable,
}

impl ServerStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Owned => "owned",
            Self::Taken => "taken",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone)]
struct Tile {
    app: String,
    id: String,
    owner: String,
    kind: Kind,
    props: Props,
    approval: Approval,
    /// Named in Nix: approved, and the store is not asked.
    nix: bool,
    /// Registration order, for the request rows.
    seq: u64,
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
}

pub fn key(app: &str, id: &str) -> String {
    format!("{app}/{id}")
}

struct Inner {
    tiles: BTreeMap<String, Tile>,
    seq: u64,
    dirty: bool,
    status: ServerStatus,
}

pub struct Tiles {
    hub: Arc<StateHub>,
    /// The `<app-id>/<tile-id>` keys named in Nix.
    nix: HashSet<String>,
    inner: Mutex<Inner>,
    grants: OnceLock<Arc<dyn Grants>>,
    signals: OnceLock<Arc<dyn Signals>>,
}

impl Tiles {
    pub fn new(hub: Arc<StateHub>, nix: impl IntoIterator<Item = String>) -> Arc<Self> {
        let tiles = Arc::new(Self {
            hub,
            nix: nix.into_iter().collect(),
            inner: Mutex::new(Inner {
                tiles: BTreeMap::new(),
                seq: 0,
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

    /// Adds or takes over a tile; returns its approval.
    pub async fn register(
        &self,
        owner: &str,
        app: &str,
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

        let nix = self.nix.contains(&k);
        let approval = if nix {
            Approval::Approved
        } else {
            match self.grants.get() {
                Some(g) => match g.lookup(&k, app).await {
                    Ok(values) => Approval::from_values(values.as_deref()),
                    Err(err) => {
                        tracing::warn!(
                            "tiles: the permission store did not answer for {k} ({err})"
                        );
                        Approval::Pending
                    }
                },
                None => Approval::Pending,
            }
        };

        let mut inner = self.lock();
        // Checked again, now with its approval: another registration may
        // have come in meanwhile.
        Self::check_room(&inner, owner, app, &k, Some(approval))?;
        inner.seq += 1;
        let seq = inner.seq;
        inner.tiles.insert(
            k.clone(),
            Tile {
                app: app.to_owned(),
                id: id.to_owned(),
                owner: owner.to_owned(),
                kind,
                props,
                approval,
                nix,
                seq,
                gone: None,
                waiting: None,
                last_level: None,
                held_level: None,
            },
        );
        inner.dirty = true;
        drop(inner);
        tracing::info!("tiles: {k} registered by {owner} ({})", approval.as_str());
        Ok(approval)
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
        inner.dirty = true;
        Ok(())
    }

    pub fn remove(&self, owner: &str, id: &str) -> Result<(), Refused> {
        let mut inner = self.lock();
        let k = Self::owned_key(&inner, owner, id)
            .ok_or_else(|| Refused::NoSuchTile(format!("no tile {id} of yours")))?;
        inner.tiles.remove(&k);
        inner.dirty = true;
        tracing::info!("tiles: {k} removed");
        Ok(())
    }

    /// The connection `owner` left the bus.
    pub fn owner_gone(&self, owner: &str) {
        let now = Instant::now();
        let mut inner = self.lock();
        let before = inner.tiles.len();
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
    pub async fn store_changed(&self, key: &str, apps: Option<&HashMap<String, Vec<String>>>) {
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
            t.waiting = None;
            let note = (t.gone.is_none()).then(|| (t.owner.clone(), t.id.clone()));
            // A pending tile whose app left is not kept.
            if now != Approval::Approved && t.gone.is_some() {
                inner.tiles.remove(key);
            }
            inner.dirty = true;
            note.map(|(o, i)| (o, i, now))
        };
        if let (Some((owner, id, approval)), Some(s)) = (note, self.signals.get()) {
            s.approval(&owner, &id, approval).await;
        }
    }

    /// The user answered a request row.
    pub async fn approve(&self, k: &str, allow: bool) -> Result<(), RpcError> {
        let (app, label) = {
            let inner = self.lock();
            let t = inner
                .tiles
                .get(k)
                .ok_or_else(|| RpcError::new(codes::NOT_FOUND, format!("no tile {k}")))?;
            if t.approval != Approval::Pending {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{k} is not waiting for an answer"),
                ));
            }
            (t.app.clone(), t.props.label.clone())
        };
        let grants = self.grants.get().ok_or_else(|| {
            RpcError::new(
                codes::INTERNAL_ERROR,
                "the permission store cannot be reached",
            )
        })?;
        grants.answer(k, &app, allow, &label).await.map_err(|err| {
            RpcError::new(
                codes::INTERNAL_ERROR,
                format!("the permission store did not answer: {err}"),
            )
        })?;
        let mut values = HashMap::new();
        values.insert(app, vec![if allow { "yes" } else { "no" }.to_owned()]);
        // The store's own Changed says the same, later; this is not left
        // waiting for it.
        self.store_changed(k, Some(&values)).await;
        Ok(())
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
        let mut pending: Vec<&Tile> = inner
            .tiles
            .values()
            .filter(|t| t.approval == Approval::Pending && t.gone.is_none())
            .collect();
        // Each app's first, then each app's second: one app's requests
        // never fill the rows the shell shows.
        pending.sort_by_key(|t| t.seq);
        let mut nth: HashMap<&str, usize> = HashMap::new();
        let mut ranked: Vec<(usize, &Tile)> = pending
            .into_iter()
            .map(|t| {
                let n = nth.entry(t.app.as_str()).or_default();
                *n += 1;
                (*n, t)
            })
            .collect();
        ranked.sort_by_key(|(n, t)| (*n, t.seq));
        let pending: Vec<&Tile> = ranked.into_iter().map(|(_, t)| t).collect();
        let requests: Vec<Value> = pending
            .iter()
            .map(|t| {
                json!({
                    "key": t.key(),
                    "app": t.app,
                    "id": t.id,
                    "kind": t.kind.as_str(),
                    "label": t.props.label,
                    "glyph": t.props.glyph,
                    "glyphPath": t.props.glyph_path,
                    "icon": t.props.icon,
                    "items": !t.props.items.is_empty(),
                })
            })
            .collect();
        json!({
            "server": inner.status.as_str(),
            "tiles": tiles,
            "requests": requests,
        })
    }

    fn publish(&self) {
        let part = self.part();
        self.hub.set(PART, part);
    }
}
