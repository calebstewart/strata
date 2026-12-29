//! `art.calebstew.Strata.Share1` (#574, part of #554): apps register share
//! targets, places the user can send a capture to (docs/external-share.md).
//!
//! `crate::share` is the screen-share picker (#289); this is the other way
//! round: strata hands something to an app.
//!
//! An app calls `SetTargets(app_id, targets)` with its whole set, and hears
//! `Approval` and `Offered` on its own connection. strata never calls the
//! app. When the user picks one of its targets (a capture toast's Send to…,
//! crate::screenshot), strata sends `Offered(share, target, items, token)`
//! with the items described (type, name, size); the app pulls the items as
//! read-only file descriptors with `Take(share)`, once, within [`TAKE_TTL`],
//! and says how it went with `Done(share, outcome, message)`. A target that
//! `opens` gets a Commands1 token in `Offered`
//! ([`crate::commands::Commands::share_token`]), and shows its own view in
//! the palette for the user to choose inside it.
//!
//! **Identity** is the same as for tiles, commands and projects: the app
//! names its app id, and the claim is checked
//! ([`crate::extapp::check_claim`]). One app id a connection, one
//! connection an app id ([`Refused::InUse`]), until the connection leaves.
//!
//! **Approval.** An app's targets are listed only once the user allows the
//! app, on an Access card, "Let <App> receive what you share?", shown at
//! its first `SetTargets`. The answer is kept in the XDG permission store:
//! table [`TABLE`], id [`GRANT_ID`], the app id as the app, `["yes"]` or
//! `["no"]` (no label: the id is every app's, as Projects1's is). Esc
//! denies, a card no shell showed is no answer, and a store that does not
//! answer leaves the app pending with no card. At most
//! [`PENDING_APPS_MAX`] apps wait at once. `programs.strata.permissions.share`
//! answers in Nix, held in memory.
//!
//! **Lifecycle.** Targets live as long as the connection that set them:
//! they go when it leaves, and its shares end ([`Outcome::Closed`]).
//!
//! **A share** is 1 to [`ITEMS_MAX`] items ([`Item`]): a file strata keeps
//! (handed over as an `O_RDONLY` descriptor of the file itself, never its
//! path) or text (a sealed memfd). Each share ends exactly once, with an
//! [`Outcome`] its producer hears on the channel [`Sharing::offer`]
//! returned:
//!
//! - `Done("sent")`: [`Outcome::Sent`]; taken and no `Done` within
//!   [`DONE_TTL`] (after the pick in the app's view, for a target that
//!   `opens`) counts as sent too.
//! - `Done("cancelled")`, or the share's view left before a pick:
//!   [`Outcome::Cancelled`].
//! - `Done("failed", message)`: [`Outcome::Failed`], the message plain text.
//! - No `Take` within [`TAKE_TTL`], or no view while the token was good:
//!   [`Outcome::NoAnswer`].
//! - The app left the bus, or was denied: [`Outcome::Closed`].
//!
//! At most [`SHARES_PER_APP`] shares are out for an app at once.
//!
//! **The part** [`PART`] lists the approved apps' targets for the palette.

pub mod dbus;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};
use tokio::sync::oneshot;
use tokio::task::AbortHandle;
use tokio::time::Instant;

use crate::commands::ShareEnd;
use crate::extapp::{
    clip, plain_id, valid_icon, valid_path, want_bool, want_str, Approval, BoxFuture, Grants,
    Invalid, ServerStatus, Val, GLYPH_MAX, PATH_MAX,
};
use crate::portal::access::{self, Dialog};
use crate::portal::dialog::{Answer, Ask, Dialogs};
use crate::state::StateHub;

pub const NAME: &str = "art.calebstew.Strata.Share";
pub const PATH: &str = "/art/calebstew/Strata/Share";
pub const INTERFACE: &str = "art.calebstew.Strata.Share1";
pub const VERSION: u32 = 1;
/// The permission store table the grants are kept in.
pub const TABLE: &str = "strata-share";
/// The one id of [`TABLE`]; each app has its entry under it.
pub const GRANT_ID: &str = "share";
/// The state part the palette lists targets from.
pub const PART: &str = "sendto";
/// Targets an app sets at most.
pub const PER_APP_MAX: usize = 8;
/// Targets of approved and denied apps, in all.
pub const TOTAL_MAX: usize = 48;
pub const PENDING_APPS_MAX: usize = 8;
/// A `SetTargets` call's targets, in bytes.
pub const MESSAGE_MAX: usize = 16 * 1024;
pub const TARGET_ID_MAX: usize = 32;
pub const LABEL_MAX: usize = 32;
pub const HINT_MAX: usize = 32;
pub const ACCEPTS_MAX: usize = 16;
pub const MIME_MAX: usize = 127;
pub const APP_NAME_MAX: usize = 48;
/// Items in one share.
pub const ITEMS_MAX: usize = 16;
pub const ITEM_NAME_MAX: usize = 128;
/// `Done`'s message, as the toast shows it.
pub const MESSAGE_TEXT_MAX: usize = 96;
/// Shares out for one app at once.
pub const SHARES_PER_APP: usize = 4;
/// How long an app has to `Take` what it was offered.
pub const TAKE_TTL: Duration = Duration::from_secs(5);
/// How long after the handover (or the pick in its view) a share with no
/// `Done` counts as sent.
pub const DONE_TTL: Duration = Duration::from_secs(60);
/// The part is published at most this often, and shares run out on it.
pub const TICK: Duration = Duration::from_millis(100);
pub const CARD_TITLE_PREFIX: &str = "Let ";
/// What a text item's type is.
#[allow(dead_code)] // No producer shares text yet (clipboard history, later).
pub const TEXT_MIME: &str = "text/plain;charset=utf-8";

/// A target an app offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub id: String,
    pub label: String,
    /// MIME types, `type/subtype` or `type/*`, in lower case.
    pub accepts: Vec<String>,
    pub multiple: bool,
    pub opens: bool,
    pub hint: String,
    pub glyph: String,
    pub glyph_path: String,
    pub icon: String,
    pub enabled: bool,
}

/// Why a call was refused, each its own D-Bus error ([`dbus`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    InUse(String),
    Invalid(String),
    TooMany(String),
    Expired(String),
    Unavailable(String),
}

/// What strata-core sends apps: unicast signals, in [`dbus`].
pub trait Signals: Send + Sync {
    fn approval<'a>(&'a self, owner: &'a str, approval: Approval) -> BoxFuture<'a, ()>;
    fn offered<'a>(
        &'a self,
        owner: &'a str,
        share: &'a str,
        target: &'a str,
        items: &'a [Item],
        token: &'a str,
    ) -> BoxFuture<'a, ()>;
}

/// Where the tokens of targets that `opens` come from: Commands1.
pub trait Tokens: Send + Sync {
    fn share_token(
        &self,
        owner: &str,
        app: &str,
        app_name: &str,
        label: &str,
        share: &str,
    ) -> Result<String, RpcError>;
    /// `app` is no longer allowed: its share views end.
    fn end_shares_of(&self, app: &str);
}

impl Tokens for crate::commands::Commands {
    fn share_token(
        &self,
        owner: &str,
        app: &str,
        app_name: &str,
        label: &str,
        share: &str,
    ) -> Result<String, RpcError> {
        crate::commands::Commands::share_token(self, owner, app, app_name, label, share)
    }

    fn end_shares_of(&self, app: &str) {
        crate::commands::Commands::end_shares_of(self, app);
    }
}

/// What an item is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A file strata keeps: the app gets a read-only descriptor of it.
    File(PathBuf),
    /// Text: the app gets a sealed memfd holding it.
    #[allow(dead_code)] // No producer shares text yet (clipboard history, later).
    Text(String),
}

/// One thing in a share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Its type, as `accepts` is matched against it.
    pub mime: String,
    /// A file name to suggest, without a folder.
    pub name: String,
    pub size: u64,
    pub source: Source,
}

impl Item {
    /// A file strata keeps, as `mime`. Its size is read now (blocking).
    pub fn file(path: PathBuf, mime: &str) -> std::io::Result<Self> {
        let size = std::fs::metadata(&path)?.len();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| clip(n, ITEM_NAME_MAX))
            .unwrap_or_default();
        Ok(Self {
            mime: mime.to_owned(),
            name,
            size,
            source: Source::File(path),
        })
    }

    /// Text, as `text/plain;charset=utf-8`.
    #[allow(dead_code)] // No producer shares text yet (clipboard history, later).
    pub fn text(text: String, name: &str) -> Self {
        Self {
            mime: TEXT_MIME.to_owned(),
            name: clip(name, ITEM_NAME_MAX),
            size: text.len() as u64,
            source: Source::Text(text),
        }
    }

    /// The descriptor the app reads: the file opened read-only, or a memfd
    /// with the text, sealed against change. Blocking.
    pub fn open(&self) -> std::io::Result<OwnedFd> {
        match &self.source {
            // std opens with O_CLOEXEC; read-only is the default.
            Source::File(path) => Ok(std::fs::File::open(path)?.into()),
            Source::Text(text) => {
                use rustix::fs::{MemfdFlags, SealFlags};
                let fd = rustix::fs::memfd_create(
                    "strata-share",
                    MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
                )?;
                let mut written = 0;
                while written < text.len() {
                    written += rustix::io::write(&fd, &text.as_bytes()[written..])?;
                }
                rustix::fs::seek(&fd, rustix::fs::SeekFrom::Start(0))?;
                rustix::fs::fcntl_add_seals(
                    &fd,
                    SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::SEAL,
                )?;
                Ok(fd)
            }
        }
    }
}

/// How a share ended, for its producer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Sent,
    Cancelled,
    /// The app's message, plain text.
    Failed(String),
    NoAnswer,
    Closed,
}

/// A target the user may pick now ([`Sharing::available`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Available {
    pub app_name: String,
    pub label: String,
    pub opens: bool,
}

/// What [`Sharing::offer`] started.
#[derive(Debug)]
pub struct Offer {
    pub share: String,
    pub app_name: String,
    pub label: String,
    /// The app shows a view of its own (the palette waits for it).
    pub opens: bool,
    pub ended: oneshot::Receiver<Outcome>,
}

/// A MIME type an app may name: `type/subtype` or `type/*`, of the
/// characters RFC 6838 allows, not `*/*`. Lower-cased.
pub fn mime_pattern(raw: &str) -> Option<String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() || s.len() > MIME_MAX {
        return None;
    }
    let (ty, sub) = s.split_once('/')?;
    let token = |t: &str| {
        !t.is_empty()
            && t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b))
    };
    if !token(ty) || !(sub == "*" || token(sub)) {
        return None;
    }
    Some(s)
}

/// An item's type without its parameters, lower-cased.
fn essence(mime: &str) -> String {
    mime.split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// Whether a target with `accepts` takes an item of type `mime`.
pub fn accepts(accepts: &[String], mime: &str) -> bool {
    let m = essence(mime);
    let Some((ty, _)) = m.split_once('/') else {
        return false;
    };
    accepts.iter().any(|a| match a.split_once('/') {
        Some((t, "*")) => t == ty,
        _ => *a == m,
    })
}

/// Whether a target takes all of `mimes`: each accepted, and more than one
/// only if it takes `multiple`.
pub fn takes(target: &Target, mimes: &[&str]) -> bool {
    !mimes.is_empty()
        && (mimes.len() == 1 || target.multiple)
        && mimes.iter().all(|m| accepts(&target.accepts, m))
}

fn clean_glyph(g: &str) -> String {
    if plain_id(g, GLYPH_MAX) && !crate::commands::FORBIDDEN_GLYPHS.contains(&g) {
        g.to_owned()
    } else {
        String::new()
    }
}

/// One target from the app's dictionary. Unknown keys are ignored; a known
/// key of the wrong type fails.
pub fn parse(raw: &BTreeMap<String, Val>) -> Result<Target, Invalid> {
    let id = match raw.get("id") {
        Some(Val::Str(s)) if plain_id(s, TARGET_ID_MAX) => s.clone(),
        _ => {
            return Err(Invalid(format!(
                "each target needs an id of a-z, 0-9 and -, at most {TARGET_ID_MAX}"
            )))
        }
    };
    let at = |Invalid(m): Invalid| Invalid(format!("target {id}: {m}"));
    let mut t = Target {
        id: id.clone(),
        label: String::new(),
        accepts: Vec::new(),
        multiple: false,
        opens: false,
        hint: String::new(),
        glyph: String::new(),
        glyph_path: String::new(),
        icon: String::new(),
        enabled: true,
    };
    let mut accepts_given = false;
    for (k, v) in raw {
        match k.as_str() {
            "label" => t.label = clip(want_str(k, v).map_err(at)?, LABEL_MAX),
            "hint" => t.hint = clip(want_str(k, v).map_err(at)?, HINT_MAX),
            "glyph" => t.glyph = clean_glyph(want_str(k, v).map_err(at)?),
            "glyph-path" => {
                let p = want_str(k, v).map_err(at)?;
                if !valid_path(p) {
                    return Err(at(Invalid(format!(
                        "glyph-path must be SVG path data of at most {PATH_MAX} bytes"
                    ))));
                }
                p.clone_into(&mut t.glyph_path);
            }
            "icon" => {
                let i = want_str(k, v).map_err(at)?;
                if !i.is_empty() && !valid_icon(i) {
                    return Err(at(Invalid("icon must be a theme icon name".into())));
                }
                i.clone_into(&mut t.icon);
            }
            "enabled" => t.enabled = want_bool(k, v).map_err(at)?,
            "multiple" => t.multiple = want_bool(k, v).map_err(at)?,
            "opens" => t.opens = want_bool(k, v).map_err(at)?,
            "accepts" => {
                accepts_given = true;
                let list = match v {
                    Val::Strs(list) => list.as_slice(),
                    Val::Dicts(d) if d.is_empty() => &[],
                    _ => return Err(at(Invalid("accepts must be an array of strings".into()))),
                };
                if list.len() > ACCEPTS_MAX {
                    return Err(at(Invalid(format!(
                        "accepts has at most {ACCEPTS_MAX} types"
                    ))));
                }
                for m in list {
                    let p = mime_pattern(m).ok_or_else(|| {
                        at(Invalid(format!(
                            "{m:?} is not a MIME type (type/subtype or type/*; not */*)"
                        )))
                    })?;
                    if !t.accepts.contains(&p) {
                        t.accepts.push(p);
                    }
                }
            }
            _ => {}
        }
    }
    if t.label.is_empty() {
        return Err(at(Invalid("a target needs a label".into())));
    }
    if !accepts_given || t.accepts.is_empty() {
        return Err(at(Invalid("a target needs the types it accepts".into())));
    }
    Ok(t)
}

/// A whole set; nothing is applied on any error.
pub fn parse_all(raw: &[BTreeMap<String, Val>]) -> Result<Vec<Target>, Refused> {
    if raw.len() > PER_APP_MAX {
        return Err(Refused::TooMany(format!(
            "an app has at most {PER_APP_MAX} targets"
        )));
    }
    let mut out: Vec<Target> = Vec::with_capacity(raw.len());
    for r in raw {
        let t = parse(r).map_err(|Invalid(m)| Refused::Invalid(m))?;
        if out.iter().any(|o| o.id == t.id) {
            return Err(Refused::Invalid(format!(
                "target id {} is there twice",
                t.id
            )));
        }
        out.push(t);
    }
    Ok(out)
}

/// The Access card's body for `name` and its targets.
pub fn card_body(name: &str, targets: &[Target]) -> Value {
    // The registry's line, the same on Permissions1's card (crate::grants).
    let mut lines = crate::grants::SHARE.lines(name, false).0;
    lines.extend(targets.iter().map(|t| listed(&t.label)));
    Dialog {
        title: format!("{CARD_TITLE_PREFIX}{name} receive what you share?"),
        subtitle: String::new(),
        body: lines.join("\n"),
        grant_label: "Allow".into(),
        deny_label: "Deny".into(),
        icon: String::new(),
        modal: true,
        choices: Vec::new(),
        advisory: false,
    }
    .view()
}

/// A target's line under the card's sentence.
pub fn listed(label: &str) -> String {
    format!("\u{2022} {label}")
}

/// `bytes` random bytes from the kernel, as lowercase hex.
fn random_hex(bytes: usize) -> std::io::Result<String> {
    let mut buf = vec![0u8; bytes];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

struct App {
    owner: String,
    name: String,
    targets: Vec<Target>,
    approval: Approval,
    /// Named in Nix: approved or denied, and the store is not asked.
    nix: bool,
    /// Whether the store answered, so an answer can be kept.
    asks: bool,
    card: Option<AbortHandle>,
}

impl App {
    fn drop_card(&mut self) {
        if let Some(card) = self.card.take() {
            card.abort();
        }
    }
}

struct Share {
    app: String,
    owner: String,
    target: String,
    items: Vec<Item>,
    opens: bool,
    /// When it was offered; then when it was taken; then when the pick in
    /// its view was made.
    at: Instant,
    taken: bool,
    /// For a target that `opens`: the user picked in the app's view.
    picked: bool,
    ended: oneshot::Sender<Outcome>,
}

impl Share {
    /// Whether [`DONE_TTL`] runs: handed over, and nothing more to wait
    /// for in the palette.
    fn awaits_done(&self) -> bool {
        self.taken && (!self.opens || self.picked)
    }
}

struct Inner {
    apps: BTreeMap<String, App>,
    shares: HashMap<String, Share>,
    status: ServerStatus,
    dirty: bool,
    /// Bumped by every store change of [`GRANT_ID`], so a `SetTargets`
    /// that read the store while one came in reads it again.
    store_changes: u64,
}

pub struct Sharing {
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    /// The app ids named in Nix: `true` approved, `false` denied.
    nix: HashMap<String, bool>,
    inner: Mutex<Inner>,
    grants: OnceLock<Arc<dyn Grants>>,
    signals: OnceLock<Arc<dyn Signals>>,
    tokens: OnceLock<Arc<dyn Tokens>>,
}

impl Sharing {
    pub fn new(
        hub: Arc<StateHub>,
        dialogs: Arc<Dialogs>,
        nix: impl IntoIterator<Item = (String, bool)>,
    ) -> Arc<Self> {
        let this = Arc::new(Self {
            hub,
            dialogs,
            nix: nix.into_iter().collect(),
            inner: Mutex::new(Inner {
                apps: BTreeMap::new(),
                shares: HashMap::new(),
                status: ServerStatus::Starting,
                dirty: true,
                store_changes: 0,
            }),
            grants: OnceLock::new(),
            signals: OnceLock::new(),
            tokens: OnceLock::new(),
        });
        this.publish();
        this
    }

    pub fn attach(&self, grants: Arc<dyn Grants>, signals: Arc<dyn Signals>) {
        let _ = self.grants.set(grants);
        let _ = self.signals.set(signals);
    }

    /// Where the tokens of targets that `opens` come from.
    pub fn use_tokens(&self, tokens: Arc<dyn Tokens>) {
        let _ = self.tokens.set(tokens);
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
                "this connection already has targets as {other}"
            )));
        }
        if inner.apps.get(app).is_some_and(|a| a.owner != owner) {
            return Err(Refused::InUse(format!(
                "{app} has targets from another connection"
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
                .filter(|(_, x)| x.card.is_some())
                .count();
            if waiting >= PENDING_APPS_MAX && !inner.apps.contains_key(app) {
                return Err(Refused::TooMany(format!(
                    "at most {PENDING_APPS_MAX} apps wait for an answer"
                )));
            }
        } else {
            let others: usize = inner
                .apps
                .iter()
                .filter(|(a, x)| a.as_str() != app && x.approval != Approval::Pending)
                .map(|(_, x)| x.targets.len())
                .sum();
            if others + count > TOTAL_MAX {
                return Err(Refused::TooMany(format!(
                    "at most {TOTAL_MAX} targets in all"
                )));
            }
        }
        Ok(())
    }

    /// The store's answer for `app`, and whether it answered.
    async fn lookup(&self, app: &str) -> (Approval, bool) {
        let Some(grants) = self.grants.get() else {
            return (Approval::Pending, false);
        };
        match grants.lookup(GRANT_ID, app).await {
            Ok(values) => (Approval::from_values(values.as_deref()), true),
            Err(err) => {
                tracing::warn!("sendto: the permission store did not answer for {app} ({err})");
                (Approval::Pending, false)
            }
        }
    }

    /// Replaces `app`'s targets with `raw`, as `owner` (whose name is
    /// `name`); returns its approval. An empty set removes them, and the
    /// app with them. Asks the user when the app has no answer yet.
    pub async fn set(
        self: &Arc<Self>,
        owner: &str,
        app: &str,
        name: &str,
        raw: &[BTreeMap<String, Val>],
    ) -> Result<Approval, Refused> {
        let targets = parse_all(raw)?;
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
                Some((approval, true)) => (approval, true),
                _ => match nix {
                    Some(true) => (Approval::Approved, false),
                    Some(false) => (Approval::Denied, false),
                    None => self.lookup(app).await,
                },
            };
            let inner = self.lock();
            if nix.is_none() && inner.store_changes != changes && tries < 3 {
                tries += 1;
                drop(inner);
                continue;
            }
            break (approval, asks, inner);
        };
        Self::check_owner(&inner, owner, app)?;
        if targets.is_empty() {
            // Unregistered: the app goes, and its card. Its shares out stay
            // until they end: the user already picked them.
            if let Some(mut a) = inner.apps.remove(app) {
                a.drop_card();
                inner.dirty = true;
            }
            return Ok(approval);
        }
        Self::check_room(&inner, app, targets.len(), approval)?;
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
                targets,
                approval,
                nix: nix.is_some(),
                asks,
                card,
            },
        );
        if approval == Approval::Pending && asks && inner.apps[app].card.is_none() {
            self.ask(&mut inner, app);
        }
        inner.dirty = true;
        drop(inner);
        tracing::info!(
            "sendto: {owner} set targets as {app} ({})",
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
            body: card_body(&a.name, &a.targets),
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
            Some(g) => g.answer(GRANT_ID, app, allow, "").await,
            None => Err(zbus::Error::Failure("no permission store".into())),
        };
        let note = {
            let mut inner = self.lock();
            let Some(a) = inner.apps.get_mut(app) else {
                return;
            };
            a.card = None;
            if let Err(err) = stored {
                tracing::warn!("sendto: the permission store did not keep {app}'s answer ({err})");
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
        tracing::info!("sendto: {app} is now {}", now.as_str());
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
            Self::end_app(inner, app, &Outcome::Closed);
            // Commands never holds its lock while it calls in here, so
            // taking it under this one cannot deadlock.
            if let Some(tokens) = self.tokens.get() {
                tokens.end_shares_of(app);
            }
        }
        inner.dirty = true;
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

    /// Ends every share of `app` with `outcome`.
    fn end_app(inner: &mut Inner, app: &str, outcome: &Outcome) {
        let ids: Vec<String> = inner
            .shares
            .iter()
            .filter(|(_, s)| s.app == app)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            Self::end(inner, &id, outcome.clone());
        }
    }

    /// Ends share `id` with `outcome`, if it is still out.
    fn end(inner: &mut Inner, id: &str, outcome: Outcome) {
        if let Some(s) = inner.shares.remove(id) {
            tracing::info!(
                "sendto: share {id} to {}/{} ended: {outcome:?}",
                s.app,
                s.target
            );
            let _ = s.ended.send(outcome);
        }
    }

    /// The connection `owner` left the bus: its targets go, its card with
    /// them, and its shares end.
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
                tracing::info!("sendto: {k} ({owner}) left");
            }
        }
        let ids: Vec<String> = inner
            .shares
            .iter()
            .filter(|(_, s)| s.owner == owner)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            Self::end(&mut inner, &id, Outcome::Closed);
        }
        if !gone.is_empty() {
            inner.dirty = true;
        }
    }

    /// The labels of the targets `app` set, in its order (none when it set
    /// none, or is not here): what Permissions1's card lists under it.
    pub fn labels(&self, app: &str) -> Vec<String> {
        self.lock()
            .apps
            .get(app)
            .map(|a| a.targets.iter().map(|t| t.label.clone()).collect())
            .unwrap_or_default()
    }

    /// The approved target `app`/`target`'s app name and label, if it takes
    /// items of `mimes`: what the palette and the toast's quick button may
    /// offer.
    pub fn available(&self, app: &str, target: &str, mimes: &[&str]) -> Option<Available> {
        let inner = self.lock();
        let a = inner.apps.get(app)?;
        if a.approval != Approval::Approved {
            return None;
        }
        let t = a.targets.iter().find(|t| t.id == target)?;
        (t.enabled && takes(t, mimes)).then(|| Available {
            app_name: a.name.clone(),
            label: t.label.clone(),
            opens: t.opens,
        })
    }

    /// The user picked `app`'s target `target` for `items`: the app is
    /// offered them. Refused (for the user: the palette or a toast says it)
    /// when the target is gone, disabled, does not take the items, or the
    /// app has as many shares out as it may.
    pub async fn offer(
        &self,
        app: &str,
        target: &str,
        items: Vec<Item>,
    ) -> Result<Offer, RpcError> {
        if items.is_empty() || items.len() > ITEMS_MAX {
            return Err(RpcError::invalid_params(format!(
                "a share has 1 to {ITEMS_MAX} items"
            )));
        }
        let id = random_hex(16)
            .map_err(|e| RpcError::internal(format!("no randomness for a share: {e}")))?;
        let (owner, name, label, opens) = {
            let inner = self.lock();
            let not_found = || RpcError::not_found(format!("no target {app}/{target}"));
            let a = inner.apps.get(app).ok_or_else(not_found)?;
            if a.approval != Approval::Approved {
                return Err(not_found());
            }
            let t = a
                .targets
                .iter()
                .find(|t| t.id == target)
                .ok_or_else(not_found)?;
            if !t.enabled {
                return Err(RpcError::invalid_params(format!(
                    "{}: {} is not available now",
                    a.name, t.label
                )));
            }
            let mimes: Vec<&str> = items.iter().map(|i| i.mime.as_str()).collect();
            if !takes(t, &mimes) {
                return Err(RpcError::invalid_params(format!(
                    "{}: {} does not take this",
                    a.name, t.label
                )));
            }
            if inner.shares.values().filter(|s| s.app == app).count() >= SHARES_PER_APP {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{} is busy", a.name),
                ));
            }
            (a.owner.clone(), a.name.clone(), t.label.clone(), t.opens)
        };
        let token = if opens {
            let tokens = self
                .tokens
                .get()
                .ok_or_else(|| RpcError::internal("no palette views to choose in"))?;
            tokens.share_token(&owner, app, &name, &label, &id)?
        } else {
            String::new()
        };
        let (tx, rx) = oneshot::channel();
        let described = items.clone();
        {
            let mut inner = self.lock();
            // Gone or revoked while the token was made: nothing is offered.
            if !inner
                .apps
                .get(app)
                .is_some_and(|a| a.owner == owner && a.approval == Approval::Approved)
            {
                return Err(RpcError::not_found(format!("{name} closed")));
            }
            inner.shares.insert(
                id.clone(),
                Share {
                    app: app.to_owned(),
                    owner: owner.clone(),
                    target: target.to_owned(),
                    items,
                    opens,
                    at: Instant::now(),
                    taken: false,
                    picked: false,
                    ended: tx,
                },
            );
        }
        tracing::info!("sendto: offered share {id} to {app}/{target}");
        if let Some(s) = self.signals.get() {
            s.offered(&owner, &id, target, &described, &token).await;
        }
        Ok(Offer {
            share: id,
            app_name: name,
            label,
            opens,
            ended: rx,
        })
    }

    /// `Take`: the items of share `id` for `owner`, each with the
    /// descriptor it reads. Once, within [`TAKE_TTL`] of the offer.
    pub async fn take(&self, owner: &str, id: &str) -> Result<Vec<(Item, OwnedFd)>, Refused> {
        let bad = || Refused::Expired("the share is unknown, taken already, or late".into());
        let items = {
            let mut inner = self.lock();
            let Some(s) = inner.shares.get_mut(id) else {
                return Err(bad());
            };
            if s.owner != owner || s.taken {
                return Err(bad());
            }
            if Instant::now() - s.at >= TAKE_TTL {
                Self::end(&mut inner, id, Outcome::NoAnswer);
                return Err(bad());
            }
            s.taken = true;
            s.at = Instant::now();
            s.items.clone()
        };
        let opened = tokio::task::spawn_blocking(move || {
            items
                .into_iter()
                .map(|i| i.open().map(|fd| (i, fd)))
                .collect::<std::io::Result<Vec<_>>>()
        })
        .await
        .map_err(|e| Refused::Unavailable(e.to_string()))?;
        match opened {
            Ok(handed) => Ok(handed),
            Err(err) => {
                let mut inner = self.lock();
                Self::end(
                    &mut inner,
                    id,
                    Outcome::Failed(format!("strata could not open it: {err}")),
                );
                Err(Refused::Unavailable(format!(
                    "cannot open the items: {err}"
                )))
            }
        }
    }

    /// `Done`: how share `id` went, from `owner`. `outcome` is `sent`,
    /// `cancelled` or `failed`, with `message` for the toast.
    pub fn done(&self, owner: &str, id: &str, outcome: &str, message: &str) -> Result<(), Refused> {
        let outcome = match outcome {
            "sent" => Outcome::Sent,
            "cancelled" => Outcome::Cancelled,
            "failed" => Outcome::Failed(clip(message, MESSAGE_TEXT_MAX)),
            other => {
                return Err(Refused::Invalid(format!(
                    "{other:?} is not sent, cancelled or failed"
                )))
            }
        };
        let mut inner = self.lock();
        if !inner.shares.get(id).is_some_and(|s| s.owner == owner) {
            return Err(Refused::Expired("the share is unknown or over".into()));
        }
        Self::end(&mut inner, id, outcome);
        Ok(())
    }

    /// The palette session of share `id` (a target that `opens`) ended:
    /// what Commands1 saw ([`crate::commands::Commands::watch_shares`]).
    pub fn view_ended(&self, id: &str, end: ShareEnd) {
        let mut inner = self.lock();
        match end {
            ShareEnd::Picked => {
                if let Some(s) = inner.shares.get_mut(id) {
                    s.picked = true;
                    s.at = Instant::now();
                }
            }
            ShareEnd::Dismissed => Self::end(&mut inner, id, Outcome::Cancelled),
            ShareEnd::NoView => Self::end(&mut inner, id, Outcome::NoAnswer),
        }
    }

    /// Ends the shares that ran out, and publishes if anything changed.
    pub fn tick(&self) {
        let dirty = {
            let mut inner = self.lock();
            let now = Instant::now();
            let late: Vec<(String, Outcome)> = inner
                .shares
                .iter()
                .filter_map(|(id, s)| {
                    if !s.taken && now - s.at >= TAKE_TTL {
                        Some((id.clone(), Outcome::NoAnswer))
                    } else if s.awaits_done() && now - s.at >= DONE_TTL {
                        Some((id.clone(), Outcome::Sent))
                    } else {
                        None
                    }
                })
                .collect();
            for (id, outcome) in late {
                Self::end(&mut inner, &id, outcome);
            }
            std::mem::take(&mut inner.dirty)
        };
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

    /// The `sendto` part: the approved apps' targets.
    pub fn part(&self) -> Value {
        let inner = self.lock();
        let targets: Vec<Value> = inner
            .apps
            .iter()
            .filter(|(_, a)| a.approval == Approval::Approved)
            .flat_map(|(app, a)| {
                a.targets.iter().map(move |t| {
                    json!({
                        "key": format!("{app}/{}", t.id),
                        "app": app,
                        "appName": a.name,
                        "id": t.id,
                        "label": t.label,
                        "accepts": t.accepts,
                        "multiple": t.multiple,
                        "opens": t.opens,
                        "hint": t.hint,
                        "glyph": t.glyph,
                        "glyphPath": t.glyph_path,
                        "icon": t.icon,
                        "enabled": t.enabled,
                    })
                })
            })
            .collect();
        json!({
            "server": inner.status.as_str(),
            "targets": targets,
        })
    }

    fn publish(&self) {
        let part = self.part();
        self.hub.set(PART, part);
    }
}
