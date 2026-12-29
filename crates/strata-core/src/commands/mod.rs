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
//!
//! **Views.** A command that `opens` shows a view of the app's. The user's
//! pick of it (or of an item that `opens`) makes the one token out: single
//! use, good for [`TOKEN_TTL`], bound to the app's connection. The app
//! answers `Invoked` (or `Chosen`) with `OpenView(token, view)`; a view's
//! title, placeholder, empty text, `busy`, and its items ([`ITEMS_MAX`])
//! are plain text, cut to their limits. Views stack at most [`VIEWS_MAX`]
//! deep, one app's in practice, and are in the part's `views` (bottom
//! first) with `waiting` while a token is out. `UpdateView` replaces the
//! keys it names, `CloseView` pops a view and those above it. The palette's
//! pick of an item is `commands.choose` (`Chosen` to the app), Esc is
//! `commands.back` (`Dismissed` "back"), and leaving the palette is
//! `commands.dismiss` ("closed", top first). `Dismissed` "expired" is sent
//! when the user revokes the app. A view whose app left stays, `gone`, until
//! the palette leaves it.
//!
//! **App filtering** (#528). A view opened with `filter: "app"` is filtered
//! by its app: what the user types goes to strata-core as `commands.query`,
//! which holds the last text and sends the owner `Query(view, text, serial)`
//! [`QUERY_DELAY`] after the last key and at least [`QUERY_GAP`] after the
//! query before (at most 8 a second). The text sent last is not sent again.
//! `serial` is per view and only goes up; the items of `OpenView` answer 0.
//! An `UpdateView` with `items` and a `serial` below the last sent has its
//! items dropped (its other keys still apply), one above it was never sent
//! and is refused. A query unanswered for [`QUERY_TIMEOUT`] makes the view
//! `late`. Only the top view of a live app is asked.
//!
//! **Item actions** (#529). An item may have up to [`ITEM_ACTIONS_MAX`]
//! `actions`, each an id (`[a-z0-9-]`, not `-` alone, which `strata command`
//! prints for Enter) and a plain label. The palette lists them on Tab, and
//! `commands.choose` with `action` sends `Chosen(view, item, action, "")`.
//! An action's pick ends the session, even on an item that `opens`.
//!
//! **Share views** (#574). A share target that `opens` (crate::sendto) gets
//! a token from [`Commands::share_token`] when the user picks it: the same
//! single-use token, for the connection that set the targets, but its view
//! needs no approval here (the user's pick of the target is the consent,
//! and Share1 approved the app). The views of that session carry the share's
//! id, and how the session ends goes to [`Commands::watch_shares`]: a leaf
//! picked ([`ShareEnd::Picked`]), the views left first ([`ShareEnd::Dismissed`],
//! also when a command's pick replaces them), or no view in time
//! ([`ShareEnd::NoView`]).

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};
use tokio::task::AbortHandle;
use tokio::time::Instant;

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
/// `Invoked`'s token for a pick that opens nothing.
pub const NO_TOKEN: &str = "";
/// How long a token from the user's pick stays good.
pub const TOKEN_TTL: Duration = Duration::from_secs(3);
/// Views open at once (the stack's depth).
pub const VIEWS_MAX: usize = 4;
/// The serialised `view` of an `OpenView`, or `changes` of an `UpdateView`.
pub const VIEW_MESSAGE_MAX: usize = 32 * 1024;
pub const VIEW_TITLE_MAX: usize = 40;
pub const VIEW_PLACEHOLDER_MAX: usize = 64;
pub const VIEW_EMPTY_MAX: usize = 64;
pub const ITEMS_MAX: usize = 200;
pub const ITEM_ID_MAX: usize = 64;
pub const ITEM_LABEL_MAX: usize = 64;
pub const ITEM_META_MAX: usize = 32;
pub const ITEM_TAG_MAX: usize = 10;
pub const ITEM_KEYWORDS_MAX: usize = 128;
pub const ITEM_SECTION_MAX: usize = 32;
/// An item's actions (#529): at most this many, each an id and a label.
pub const ITEM_ACTIONS_MAX: usize = 3;
pub const ACTION_ID_MAX: usize = 32;
pub const ACTION_LABEL_MAX: usize = 24;
/// strata ranks the view's items by what is typed.
pub const FILTER_STRATA: &str = "strata";
/// The app filters: it hears `Query` for what is typed (#528).
pub const FILTER_APP: &str = "app";
/// A query is sent this long after the last key...
pub const QUERY_DELAY: Duration = Duration::from_millis(120);
/// ...and at least this long after the one before: at most 8 a second.
pub const QUERY_GAP: Duration = Duration::from_millis(125);
/// A query unanswered this long makes the view `late`.
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(3);
/// The characters of a query's text.
pub const QUERY_MAX: usize = 256;
/// `Dismissed`'s reasons.
pub const BACK: &str = "back";
pub const CLOSED: &str = "closed";
pub const EXPIRED: &str = "expired";
pub const CARD_TITLE: &str = crate::grants::COMMANDS_TITLE;
pub const CARD_SUBTITLE: &str = crate::grants::COMMANDS_SUBTITLE;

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
    /// Opens a view of the app's.
    pub opens: bool,
}

/// One row of an app's view, cleaned.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub meta: String,
    pub tag: String,
    pub keywords: String,
    pub section: String,
    pub glyph: String,
    pub glyph_path: String,
    pub icon: String,
    pub current: bool,
    pub enabled: bool,
    pub opens: bool,
    pub confirm: bool,
    /// Its actions, at most [`ITEM_ACTIONS_MAX`]; an action's pick never
    /// opens a view or asks again.
    pub actions: Vec<ItemAction>,
}

/// One of an item's actions (#529), cleaned: what Tab lists under it.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemAction {
    pub id: String,
    pub label: String,
}

/// What an app sets on a view.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewProps {
    pub title: String,
    pub placeholder: String,
    pub empty: String,
    pub busy: bool,
    pub filter: String,
    pub items: Vec<Item>,
}

impl Default for ViewProps {
    fn default() -> Self {
        Self {
            title: String::new(),
            placeholder: String::new(),
            empty: String::new(),
            busy: false,
            filter: FILTER_STRATA.to_owned(),
            items: Vec::new(),
        }
    }
}

struct View {
    id: String,
    /// The connection that opened it.
    owner: String,
    /// The verified app id, from the token.
    app: String,
    app_name: String,
    props: ViewProps,
    /// Its owner left the bus.
    gone: bool,
    query: QueryState,
    /// The share this session is for (#574).
    share: Option<String>,
}

/// What a `filter: "app"` view was asked and answered (#528).
#[derive(Default)]
struct QueryState {
    /// The text typed last and not sent yet, and when it was typed.
    held: Option<(String, Instant)>,
    /// The text of the last query sent; "" before any.
    sent_text: String,
    /// The serial of the last query sent; 0 before any (`OpenView`'s items
    /// answer 0).
    sent: u32,
    /// When it was sent.
    sent_at: Option<Instant>,
    /// The serial the view's items answer.
    answered: u32,
    /// The last query went unanswered for [`QUERY_TIMEOUT`].
    late: bool,
}

/// The text of a query: line breaks and tabs as spaces, other control
/// characters dropped, cut to [`QUERY_MAX`] characters. Not trimmed.
fn query_text(raw: &str) -> String {
    raw.chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .take(QUERY_MAX)
        .collect()
}

/// The `serial` of an `UpdateView`: `None` when absent.
fn serial(raw: &BTreeMap<String, Val>) -> Result<Option<u32>, Invalid> {
    match raw.get("serial") {
        None => Ok(None),
        Some(Val::Num(n))
            if n.is_finite() && *n >= 0.0 && n.fract() == 0.0 && *n <= f64::from(u32::MAX) =>
        {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Ok(Some(*n as u32))
        }
        Some(_) => Err(Invalid(
            "serial must be a whole number from 0 to 4294967295".into(),
        )),
    }
}

/// The one token out: the user's last pick of something that `opens`.
struct Token {
    value: String,
    owner: String,
    app: String,
    app_name: String,
    /// The command's or item's label, for the part's `waiting`.
    label: String,
    /// The view whose item was picked; `None` for a command (a root view).
    parent: Option<String>,
    at: Instant,
    /// The share whose target was picked (#574), for its whole session.
    share: Option<String>,
}

/// How a share's view session ended (#574, [`Commands::watch_shares`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareEnd {
    /// An item was picked that ends the session: the app has its answer.
    Picked,
    /// The views were left (Esc from the first, the palette closed, another
    /// command picked) before such a pick.
    Dismissed,
    /// The app opened no view while its token was good.
    NoView,
}

/// Hears how share sessions end: the share's id and how.
pub type ShareWatch = Arc<dyn Fn(&str, ShareEnd) + Send + Sync>;

/// Why a call was refused, each its own D-Bus error ([`dbus`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    InvalidCommand(String),
    TooMany(String),
    InUse(String),
    InvalidView(String),
    NoSuchView(String),
    Expired(String),
    NotApproved(String),
}

/// What strata-core sends apps: unicast signals, in [`dbus`].
pub trait Signals: Send + Sync {
    fn approval<'a>(&'a self, owner: &'a str, approval: Approval) -> BoxFuture<'a, ()>;
    fn invoked<'a>(&'a self, owner: &'a str, command: &'a str, token: &'a str)
        -> BoxFuture<'a, ()>;
    fn chosen<'a>(
        &'a self,
        owner: &'a str,
        view: &'a str,
        item: &'a str,
        action: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, ()>;
    fn dismissed<'a>(&'a self, owner: &'a str, view: &'a str, reason: &'a str)
        -> BoxFuture<'a, ()>;
    fn query<'a>(
        &'a self,
        owner: &'a str,
        view: &'a str,
        text: &'a str,
        serial: u32,
    ) -> BoxFuture<'a, ()>;
}

/// `g` when it is a glyph name an app may use, else "".
fn clean_glyph(g: &str) -> String {
    if plain_id(g, GLYPH_MAX) && !FORBIDDEN_GLYPHS.contains(&g) {
        g.to_owned()
    } else {
        String::new()
    }
}

/// An item id: `[A-Za-z0-9_.:-]`, 1 to [`ITEM_ID_MAX`].
pub fn valid_item_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= ITEM_ID_MAX
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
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
            "glyph" => c.glyph = clean_glyph(want_str(k, v).map_err(at)?),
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

/// An item's actions (#529): at most [`ITEM_ACTIONS_MAX`], ids unique.
fn actions(v: &Val) -> Result<Vec<ItemAction>, Invalid> {
    let Val::Dicts(rows) = v else {
        return Err(Invalid("actions must be an array of dictionaries".into()));
    };
    if rows.len() > ITEM_ACTIONS_MAX {
        return Err(Invalid(format!("at most {ITEM_ACTIONS_MAX} actions")));
    }
    let mut out: Vec<ItemAction> = Vec::with_capacity(rows.len());
    for r in rows {
        let a = action(r)?;
        if out.iter().any(|o| o.id == a.id) {
            return Err(Invalid(format!("action id {} is there twice", a.id)));
        }
        out.push(a);
    }
    Ok(out)
}

/// One action of an item. Unknown keys are ignored: an action never opens a
/// view or asks again (v1), so `opens` and `confirm` mean nothing on it.
fn action(raw: &BTreeMap<String, Val>) -> Result<ItemAction, Invalid> {
    let id = match raw.get("id") {
        // `-` alone is Enter on `strata command`'s `chosen` line.
        Some(Val::Str(s)) if plain_id(s, ACTION_ID_MAX) && s != "-" => s.clone(),
        _ => {
            return Err(Invalid(format!(
            "each action needs an id of a-z, 0-9 and -, at most {ACTION_ID_MAX}, and not - alone"
        )))
        }
    };
    let at = |Invalid(m): Invalid| Invalid(format!("action {id}: {m}"));
    let mut label = String::new();
    for (k, v) in raw {
        if k == "label" {
            label = clip(want_str(k, v).map_err(at)?, ACTION_LABEL_MAX);
        }
    }
    if label.is_empty() {
        return Err(at(Invalid("label is missing".into())));
    }
    Ok(ItemAction { id, label })
}

/// One item of a view. Unknown keys are ignored.
fn item(raw: &BTreeMap<String, Val>) -> Result<Item, Invalid> {
    let id = match raw.get("id") {
        Some(Val::Str(s)) if valid_item_id(s) => s.clone(),
        _ => {
            return Err(Invalid(format!(
                "each item needs an id of A-Z, a-z, 0-9, _, ., : and -, at most {ITEM_ID_MAX}"
            )))
        }
    };
    let at = |Invalid(m): Invalid| Invalid(format!("item {id}: {m}"));
    let mut i = Item {
        id: id.clone(),
        label: String::new(),
        meta: String::new(),
        tag: String::new(),
        keywords: String::new(),
        section: String::new(),
        glyph: String::new(),
        glyph_path: String::new(),
        icon: String::new(),
        current: false,
        enabled: true,
        opens: false,
        confirm: false,
        actions: Vec::new(),
    };
    for (k, v) in raw {
        match k.as_str() {
            "label" => i.label = clip(want_str(k, v).map_err(at)?, ITEM_LABEL_MAX),
            "meta" => i.meta = clip(want_str(k, v).map_err(at)?, ITEM_META_MAX),
            "tag" => i.tag = clip(want_str(k, v).map_err(at)?, ITEM_TAG_MAX),
            "keywords" => i.keywords = clip(want_str(k, v).map_err(at)?, ITEM_KEYWORDS_MAX),
            "section" => i.section = clip(want_str(k, v).map_err(at)?, ITEM_SECTION_MAX),
            "glyph" => i.glyph = clean_glyph(want_str(k, v).map_err(at)?),
            "glyph-path" => {
                let p = want_str(k, v).map_err(at)?;
                if !valid_path(p) {
                    return Err(at(Invalid(format!(
                        "glyph-path must be SVG path data of at most {PATH_MAX} bytes"
                    ))));
                }
                i.glyph_path = p.trim().to_owned();
            }
            "icon" => {
                let ic = want_str(k, v).map_err(at)?;
                i.icon = if valid_icon(ic) {
                    ic.to_owned()
                } else {
                    String::new()
                };
            }
            "current" => i.current = want_bool(k, v).map_err(at)?,
            "enabled" => i.enabled = want_bool(k, v).map_err(at)?,
            "opens" => i.opens = want_bool(k, v).map_err(at)?,
            "confirm" => i.confirm = want_bool(k, v).map_err(at)?,
            "actions" => i.actions = actions(v).map_err(at)?,
            _ => {}
        }
    }
    if i.label.is_empty() {
        return Err(at(Invalid("label is missing".into())));
    }
    Ok(i)
}

impl ViewProps {
    /// Sets the keys of `changes`; nothing is applied on any error. Unknown
    /// keys are ignored, a known key of the wrong type fails. `opening` is
    /// the `OpenView` call, the only one that may set `filter`.
    pub fn apply(&mut self, changes: &BTreeMap<String, Val>, opening: bool) -> Result<(), Invalid> {
        let mut next = self.clone();
        for (k, v) in changes {
            match k.as_str() {
                "title" => next.title = clip(want_str(k, v)?, VIEW_TITLE_MAX),
                "placeholder" => next.placeholder = clip(want_str(k, v)?, VIEW_PLACEHOLDER_MAX),
                "empty" => next.empty = clip(want_str(k, v)?, VIEW_EMPTY_MAX),
                "busy" => next.busy = want_bool(k, v)?,
                "filter" => {
                    let f = want_str(k, v)?;
                    if f != FILTER_STRATA && f != FILTER_APP {
                        return Err(Invalid(format!(
                            "filter must be {FILTER_STRATA} or {FILTER_APP}"
                        )));
                    }
                    if !opening && f != self.filter {
                        return Err(Invalid("filter is fixed when the view opens".into()));
                    }
                    next.filter = f.to_owned();
                }
                "items" => {
                    let Val::Dicts(rows) = v else {
                        return Err(Invalid("items must be an array of dictionaries".into()));
                    };
                    if rows.len() > ITEMS_MAX {
                        return Err(Invalid(format!("at most {ITEMS_MAX} items")));
                    }
                    let mut items: Vec<Item> = Vec::with_capacity(rows.len());
                    for r in rows {
                        let i = item(r)?;
                        if items.iter().any(|o| o.id == i.id) {
                            return Err(Invalid(format!("item id {} is there twice", i.id)));
                        }
                        items.push(i);
                    }
                    next.items = items;
                }
                _ => {}
            }
        }
        *self = next;
        Ok(())
    }
}

/// `bytes` random bytes from the kernel, as lowercase hex.
fn random_hex(bytes: usize) -> std::io::Result<String> {
    let mut buf = vec![0u8; bytes];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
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
        advisory: false,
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
    /// Bottom first.
    views: Vec<View>,
    token: Option<Token>,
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
    /// Wakes [`Commands::run`] when a query is held.
    wake: tokio::sync::Notify,
    shares: OnceLock<ShareWatch>,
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
                views: Vec::new(),
                token: None,
            }),
            grants: OnceLock::new(),
            signals: OnceLock::new(),
            wake: tokio::sync::Notify::new(),
            shares: OnceLock::new(),
        });
        commands.publish();
        commands
    }

    pub fn attach(&self, grants: Arc<dyn Grants>, signals: Arc<dyn Signals>) {
        let _ = self.grants.set(grants);
        let _ = self.signals.set(signals);
    }

    /// The labels of the commands `app` set, in its order (none when it
    /// set none, or is not here).
    pub fn labels(&self, app: &str) -> Vec<String> {
        self.lock()
            .apps
            .get(app)
            .map(|a| a.commands.iter().map(|c| c.label.clone()).collect())
            .unwrap_or_default()
    }

    /// Where the ends of share sessions go (crate::sendto).
    pub fn watch_shares(&self, watch: ShareWatch) {
        let _ = self.shares.set(watch);
    }

    fn report(&self, ends: Vec<(String, ShareEnd)>) {
        if let Some(watch) = self.shares.get() {
            for (share, end) in ends {
                watch(&share, end);
            }
        }
    }

    /// The share of a token that is being replaced or dropped, if it was a
    /// share's: its session ends unpicked.
    fn dropped_share(token: Option<&Token>, views: &[View]) -> Option<(String, ShareEnd)> {
        let t = token?;
        let share = t.share.clone()?;
        // A child token's session is its views': reported with them.
        if t.parent.is_some() && views.iter().any(|v| v.share.as_deref() == Some(&share)) {
            return None;
        }
        Some((share, ShareEnd::Dismissed))
    }

    /// The share of the views in `views`, if they were a share's session.
    fn views_share(views: &[View]) -> Option<String> {
        views.iter().find_map(|v| v.share.clone())
    }

    /// A token for the pick of share target `label` of `app` (#574): the
    /// app answers `Offered` with `OpenView(token, view)`. `owner` is the
    /// connection that set the targets. Replaces any token out.
    pub fn share_token(
        &self,
        owner: &str,
        app: &str,
        app_name: &str,
        label: &str,
        share: &str,
    ) -> Result<String, RpcError> {
        let value = random_hex(16)
            .map_err(|e| RpcError::internal(format!("no randomness for a token: {e}")))?;
        let ends = {
            let mut inner = self.lock();
            let mut ends: Vec<_> = Self::dropped_share(inner.token.as_ref(), &[])
                .into_iter()
                .collect();
            // The session before this one is over.
            if let Some(s) = Self::views_share(&inner.views) {
                ends.push((s, ShareEnd::Dismissed));
            }
            inner.token = Some(Token {
                value: value.clone(),
                owner: owner.to_owned(),
                app: app.to_owned(),
                app_name: app_name.to_owned(),
                label: label.to_owned(),
                parent: None,
                at: Instant::now(),
                share: Some(share.to_owned()),
            });
            inner.dirty = true;
            ends
        };
        self.report(ends);
        Ok(value)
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
    /// tick, and its card with them. Its views stay, `gone`, until the
    /// palette leaves them.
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
        let mut changed = !gone.is_empty();
        for v in inner.views.iter_mut().filter(|v| v.owner == owner) {
            if !v.gone {
                v.gone = true;
                changed = true;
            }
        }
        if inner.token.as_ref().is_some_and(|t| t.owner == owner) {
            inner.token = None;
            changed = true;
        }
        if changed {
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
            let revoked = now != Approval::Approved;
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
            // No longer approved: its views end, and a pick of its is void.
            let mut ended = Vec::new();
            if revoked {
                // A share's views (#574) are Share1's grant, not this one's.
                if let Some(at) = inner
                    .views
                    .iter()
                    .position(|v| v.app == id && v.share.is_none())
                {
                    ended = inner.views.split_off(at);
                    ended.reverse();
                    ended.retain(|v| !v.gone);
                }
                if inner
                    .token
                    .as_ref()
                    .is_some_and(|t| t.app == id && t.share.is_none())
                {
                    inner.token = None;
                }
            }
            inner.dirty = true;
            (owner, now, ended)
        };
        if let Some(s) = self.signals.get() {
            for v in &note.2 {
                s.dismissed(&v.owner, &v.id, EXPIRED).await;
            }
            s.approval(&note.0, note.1).await;
        }
    }

    /// The user picked command `key`; returns whether it opens a view.
    pub async fn invoke(&self, key: &str) -> Result<bool, RpcError> {
        let not_found = || RpcError::new(codes::NOT_FOUND, format!("no command {key}"));
        let (app, id) = key.rsplit_once('/').ok_or_else(not_found)?;
        // Before the lock: a command that opens gets a token.
        let value = random_hex(16)
            .map_err(|e| RpcError::internal(format!("no randomness for a token: {e}")))?;
        let mut ends = Vec::new();
        let (owner, opens, token) = {
            let mut inner = self.lock();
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
            let (owner, opens) = (a.owner.clone(), c.opens);
            let name = a.name.clone();
            let label = c.label.clone();
            let token = if opens {
                if let Some(end) = Self::dropped_share(inner.token.as_ref(), &inner.views) {
                    ends.push(end);
                }
                let token = Token {
                    value: value.clone(),
                    owner: owner.clone(),
                    app: app.to_owned(),
                    app_name: name,
                    label,
                    parent: None,
                    at: Instant::now(),
                    share: None,
                };
                inner.token = Some(token);
                inner.dirty = true;
                value
            } else {
                NO_TOKEN.to_owned()
            };
            (owner, opens, token)
        };
        self.report(ends);
        if let Some(s) = self.signals.get() {
            s.invoked(&owner, id, &token).await;
        }
        Ok(opens)
    }

    /// Opens a view for the user's pick `token`, as `owner`; returns its id.
    pub async fn open_view(
        &self,
        owner: &str,
        token: &str,
        raw: &BTreeMap<String, Val>,
    ) -> Result<String, Refused> {
        // Parsed first: a bad view does not spend the token.
        let mut props = ViewProps::default();
        props
            .apply(raw, true)
            .map_err(|Invalid(m)| Refused::InvalidView(m))?;
        let id = random_hex(8)
            .map(|h| format!("v{h}"))
            .map_err(|e| Refused::InvalidView(format!("no randomness for a view id: {e}")))?;
        let mut ends = Vec::new();
        let mut late = None;
        let replaced = {
            let mut inner = self.lock();
            let bad =
                || Refused::Expired("the token is not good: it is unknown, used or late".into());
            let Some(t) = inner.token.as_ref() else {
                return Err(bad());
            };
            if t.value != token || t.owner != owner {
                return Err(bad());
            }
            if Instant::now() - t.at >= TOKEN_TTL {
                if let Some(t) = inner.token.take() {
                    if let (Some(share), None) = (t.share, t.parent) {
                        late = Some(share);
                    }
                }
                inner.dirty = true;
                drop(inner);
                if let Some(share) = late {
                    self.report(vec![(share, ShareEnd::NoView)]);
                }
                return Err(bad());
            }
            // Good: spent, whatever comes of the view.
            let Some(t) = inner.token.take() else {
                return Err(bad());
            };
            inner.dirty = true;
            // A share's view needs no approval here: the user picked the
            // target, and Share1 approved the app (#574).
            let approved = t.share.is_some()
                || inner
                    .apps
                    .get(&t.app)
                    .is_some_and(|a| a.owner == owner && a.approval == Approval::Approved);
            if !approved {
                return Err(Refused::NotApproved(format!(
                    "{} has no approved commands",
                    t.app
                )));
            }
            let mut replaced = Vec::new();
            if let Some(parent) = &t.parent {
                if !inner
                    .views
                    .last()
                    .is_some_and(|v| v.id == *parent && !v.gone)
                {
                    return Err(Refused::Expired(
                        "the token is not good: its view is not open".into(),
                    ));
                }
                if inner.views.len() >= VIEWS_MAX {
                    return Err(Refused::TooMany(format!(
                        "at most {VIEWS_MAX} views are open at once"
                    )));
                }
            } else {
                // The palette left them, or a new command's view replaces them.
                replaced = std::mem::take(&mut inner.views);
                replaced.reverse();
                if let Some(s) = Self::views_share(&replaced) {
                    ends.push((s, ShareEnd::Dismissed));
                }
                replaced.retain(|v| !v.gone);
            }
            inner.views.push(View {
                id: id.clone(),
                owner: owner.to_owned(),
                app: t.app,
                app_name: t.app_name,
                props,
                gone: false,
                query: QueryState::default(),
                share: t.share,
            });
            replaced
        };
        self.report(ends);
        if let Some(s) = self.signals.get() {
            for v in &replaced {
                s.dismissed(&v.owner, &v.id, CLOSED).await;
            }
        }
        Ok(id)
    }

    /// Sets keys of `view_id`, a view of `owner`'s.
    pub fn update_view(
        &self,
        owner: &str,
        view_id: &str,
        raw: &BTreeMap<String, Val>,
    ) -> Result<(), Refused> {
        let mut inner = self.lock();
        let v = inner
            .views
            .iter_mut()
            .find(|v| v.id == view_id && v.owner == owner && !v.gone)
            .ok_or_else(|| Refused::NoSuchView(format!("no view {view_id}")))?;
        let bad = |Invalid(m): Invalid| Refused::InvalidView(m);
        let serial = serial(raw).map_err(bad)?;
        // All of it is checked first, the items too, even when they are
        // then dropped as stale.
        let mut next = v.props.clone();
        next.apply(raw, false).map_err(bad)?;
        if v.props.filter == FILTER_APP && raw.contains_key("items") {
            let s = serial.unwrap_or(0);
            if s > v.query.sent {
                return Err(Refused::InvalidView(format!("serial {s} was never sent")));
            }
            if s < v.query.sent {
                // An answer to an older query: its items are not shown.
                let mut rest = raw.clone();
                rest.remove("items");
                v.props.apply(&rest, false).map_err(bad)?;
            } else {
                v.props = next;
                v.query.answered = s;
                v.query.late = false;
            }
        } else {
            v.props = next;
        }
        inner.dirty = true;
        Ok(())
    }

    /// Closes `view_id`, a view of `owner`'s, and those above it. The app
    /// closed it itself, so it is not told.
    pub fn close_view(&self, owner: &str, view_id: &str) -> Result<(), Refused> {
        let mut inner = self.lock();
        let at = inner
            .views
            .iter()
            .position(|v| v.id == view_id && v.owner == owner)
            .ok_or_else(|| Refused::NoSuchView(format!("no view {view_id}")))?;
        let removed = inner.views.split_off(at);
        if inner
            .token
            .as_ref()
            .and_then(|t| t.parent.as_ref())
            .is_some_and(|p| removed.iter().any(|v| v.id == *p))
        {
            inner.token = None;
        }
        inner.dirty = true;
        // The app closed a share's first view: the share was not answered.
        let ended = if inner.views.is_empty() {
            Self::views_share(&removed)
        } else {
            None
        };
        drop(inner);
        if let Some(share) = ended {
            self.report(vec![(share, ShareEnd::Dismissed)]);
        }
        Ok(())
    }

    /// Share1 no longer allows `app` (#574): its share views and the token
    /// of its share end, as a revoked app's do here (`Dismissed` with
    /// [`EXPIRED`]). Its shares are over already, so nothing is reported.
    pub fn end_shares_of(&self, app: &str) {
        let ended = {
            let mut inner = self.lock();
            let mut ended = Vec::new();
            if let Some(at) = inner
                .views
                .iter()
                .position(|v| v.app == app && v.share.is_some())
            {
                ended = inner.views.split_off(at);
                ended.reverse();
                ended.retain(|v| !v.gone);
                inner.dirty = true;
            }
            if inner
                .token
                .as_ref()
                .is_some_and(|t| t.app == app && t.share.is_some())
            {
                inner.token = None;
                inner.dirty = true;
            }
            ended
        };
        if ended.is_empty() {
            return;
        }
        if let Some(signals) = self.signals.get().cloned() {
            tokio::spawn(async move {
                for v in &ended {
                    signals.dismissed(&v.owner, &v.id, EXPIRED).await;
                }
            });
        }
    }

    /// The user chose `item` of the open view `view`; returns whether it
    /// opens a view. `action` is "" for Enter, else one of the item's
    /// actions, whose pick never opens a view.
    pub async fn choose(&self, view: &str, item: &str, action: &str) -> Result<bool, RpcError> {
        let value = random_hex(16)
            .map_err(|e| RpcError::internal(format!("no randomness for a token: {e}")))?;
        let mut ends = Vec::new();
        let (owner, opens, token) =
            {
                let mut inner = self.lock();
                let top = inner.views.last().map(|v| v.id.clone());
                let session = Self::views_share(&inner.views);
                let v = inner
                    .views
                    .iter_mut()
                    .find(|v| v.id == view)
                    .ok_or_else(|| RpcError::new(codes::NOT_FOUND, format!("no view {view}")))?;
                if top.as_deref() != Some(view) {
                    return Err(RpcError::new(
                        codes::INVALID_PARAMS,
                        format!("{view} is not the open view"),
                    ));
                }
                if v.gone {
                    return Err(RpcError::new(
                        codes::INVALID_PARAMS,
                        format!("{} closed", v.app_name),
                    ));
                }
                let i =
                    v.props.items.iter().find(|i| i.id == item).ok_or_else(|| {
                        RpcError::new(codes::NOT_FOUND, format!("no item {item}"))
                    })?;
                if !i.enabled {
                    return Err(RpcError::new(
                        codes::INVALID_PARAMS,
                        format!("{item} takes no input now"),
                    ));
                }
                // An item action (#529): one the item has; its pick ends the
                // session.
                let acting = !action.is_empty();
                if acting && !i.actions.iter().any(|a| a.id == action) {
                    return Err(RpcError::new(
                        codes::INVALID_PARAMS,
                        format!("{item} has no action {action}"),
                    ));
                }
                let (owner, opens) = (v.owner.clone(), i.opens && !acting);
                // The pick moved on: what was typed is not asked any more.
                v.query.held = None;
                let token = if opens {
                    let token = Token {
                        value: value.clone(),
                        owner: owner.clone(),
                        app: v.app.clone(),
                        app_name: v.app_name.clone(),
                        label: i.label.clone(),
                        parent: Some(view.to_owned()),
                        at: Instant::now(),
                        share: session,
                    };
                    inner.token = Some(token);
                    value
                } else {
                    // The pick ends the session: `Chosen` tells the app.
                    inner.views.clear();
                    inner.token = None;
                    if let Some(s) = session {
                        ends.push((s, ShareEnd::Picked));
                    }
                    String::new()
                };
                inner.dirty = true;
                (owner, opens, token)
            };
        self.report(ends);
        if let Some(s) = self.signals.get() {
            s.chosen(&owner, view, item, action, &token).await;
        }
        Ok(opens)
    }

    /// The user went back from the open view `view` (Esc).
    pub async fn back(&self, view: &str) -> Result<(), RpcError> {
        let mut ends = Vec::new();
        let popped = {
            let mut inner = self.lock();
            if !inner.views.iter().any(|v| v.id == view) {
                return Err(RpcError::new(codes::NOT_FOUND, format!("no view {view}")));
            }
            if inner.views.last().is_none_or(|v| v.id != view) {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{view} is not the open view"),
                ));
            }
            let v = inner.views.pop();
            inner.token = None;
            inner.dirty = true;
            // Back from a share's first view: the share was not answered.
            if inner.views.is_empty() {
                if let Some(s) = v.as_ref().and_then(|v| v.share.clone()) {
                    ends.push((s, ShareEnd::Dismissed));
                }
            }
            // The view below shows again with an empty input, but its rows
            // answer the text typed there before: ask for "" again.
            if let Some(below) = inner.views.last_mut() {
                if !below.gone
                    && below.props.filter == FILTER_APP
                    && !below.query.sent_text.is_empty()
                {
                    below.query.held = Some((String::new(), Instant::now()));
                }
            }
            v.filter(|v| !v.gone)
        };
        self.report(ends);
        if let (Some(v), Some(s)) = (popped, self.signals.get()) {
            s.dismissed(&v.owner, &v.id, BACK).await;
        }
        Ok(())
    }

    /// The palette closed: every view ends, top first.
    pub async fn dismiss(&self) {
        let ended = {
            let mut inner = self.lock();
            let mut ended = std::mem::take(&mut inner.views);
            if !ended.is_empty() || inner.token.is_some() {
                inner.dirty = true;
            }
            let mut ends: Vec<_> = Self::dropped_share(inner.token.as_ref(), &ended)
                .into_iter()
                .collect();
            if let Some(s) = Self::views_share(&ended) {
                ends.push((s, ShareEnd::Dismissed));
            }
            inner.token = None;
            ended.reverse();
            drop(inner);
            self.report(ends);
            ended
        };
        if let Some(s) = self.signals.get() {
            for v in ended.iter().filter(|v| !v.gone) {
                s.dismissed(&v.owner, &v.id, CLOSED).await;
            }
        }
    }

    /// The user typed `text` in the open view `view`, which the app filters.
    /// The last text is held and sent as `Query` when it is due ([`tick`]).
    ///
    /// [`tick`]: Commands::tick
    pub fn query(&self, view: &str, text: &str) -> Result<(), RpcError> {
        {
            let mut inner = self.lock();
            let top = inner.views.last().map(|v| v.id.clone());
            let v = inner
                .views
                .iter_mut()
                .find(|v| v.id == view)
                .ok_or_else(|| RpcError::new(codes::NOT_FOUND, format!("no view {view}")))?;
            if top.as_deref() != Some(view) {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{view} is not the open view"),
                ));
            }
            if v.gone {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{} closed", v.app_name),
                ));
            }
            if v.props.filter != FILTER_APP {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{view} is filtered by strata"),
                ));
            }
            v.query.held = Some((query_text(text), Instant::now()));
            inner.dirty = false;
        }
        // The part says `pending` before this call answers, not at the next
        // tick: the palette must not act on the rows of the old text.
        self.publish();
        self.wake.notify_one();
        Ok(())
    }

    /// When the open view's held query is due, if it has one.
    fn next_query(&self) -> Option<Instant> {
        let inner = self.lock();
        let v = inner.views.last()?;
        if v.gone || v.props.filter != FILTER_APP {
            return None;
        }
        let (_, typed) = v.query.held.as_ref()?;
        Some(Self::due(*typed, v.query.sent_at))
    }

    /// A query typed at `typed` is sent at this time, `sent_at` being when
    /// the one before went.
    fn due(typed: Instant, sent_at: Option<Instant>) -> Instant {
        let after_keys = typed + QUERY_DELAY;
        sent_at.map_or(after_keys, |s| after_keys.max(s + QUERY_GAP))
    }

    /// Ends a token that ran out, sends a query that is due, marks a view
    /// late, and publishes if anything changed. Called every [`TICK`], and
    /// when a held query is due.
    pub async fn tick(&self) {
        let mut ends = Vec::new();
        let (dirty, query) = {
            let mut inner = self.lock();
            let now = Instant::now();
            if inner
                .token
                .as_ref()
                .is_some_and(|t| now - t.at >= TOKEN_TTL)
            {
                if let Some(t) = inner.token.take() {
                    if let (Some(s), None) = (t.share, t.parent) {
                        ends.push((s, ShareEnd::NoView));
                    }
                }
                inner.dirty = true;
            }
            let mut changed = false;
            for v in inner
                .views
                .iter_mut()
                .filter(|v| v.props.filter == FILTER_APP)
            {
                let q = &mut v.query;
                if q.sent > q.answered
                    && !q.late
                    && q.sent_at.is_some_and(|at| now - at >= QUERY_TIMEOUT)
                {
                    q.late = true;
                    changed = true;
                }
            }
            let mut query = None;
            if let Some(v) = inner.views.last_mut() {
                let q = &mut v.query;
                if !v.gone
                    && v.props.filter == FILTER_APP
                    && q.held
                        .as_ref()
                        .is_some_and(|(_, typed)| now >= Self::due(*typed, q.sent_at))
                {
                    if let Some((text, _)) = q.held.take() {
                        if text != q.sent_text {
                            q.sent = q.sent.saturating_add(1);
                            q.sent_text.clone_from(&text);
                            q.sent_at = Some(now);
                            q.late = false;
                            query = Some((v.owner.clone(), v.id.clone(), text, q.sent));
                        }
                        changed = true;
                    }
                }
            }
            if changed {
                inner.dirty = true;
            }
            (std::mem::take(&mut inner.dirty), query)
        };
        self.report(ends);
        if dirty {
            self.publish();
        }
        if let (Some((owner, view, text, serial)), Some(s)) = (query, self.signals.get()) {
            s.query(&owner, &view, &text, serial).await;
        }
    }

    /// Ticks for as long as strata-core runs, and also when a held query is
    /// due, so `tick` may run more often than [`TICK`]; the part is still
    /// published only on a change.
    pub async fn run(self: Arc<Self>) {
        let mut every = tokio::time::interval(TICK);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let next = self.next_query();
            tokio::select! {
                _ = every.tick() => self.tick().await,
                () = self.wake.notified() => {}
                () = async {
                    match next {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => self.tick().await,
            }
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
        let views: Vec<Value> = inner.views.iter().map(view_json).collect();
        let waiting = inner.token.as_ref().map_or(
            Value::Null,
            |t| json!({"app": t.app, "appName": t.app_name, "label": t.label}),
        );
        json!({
            "server": inner.status.as_str(),
            "commands": commands,
            "views": views,
            "waiting": waiting,
        })
    }

    fn publish(&self) {
        let part = self.part();
        self.hub.set(PART, part);
    }
}

fn view_json(v: &View) -> Value {
    let app = v.props.filter == FILTER_APP;
    let items: Vec<Value> = v
        .props
        .items
        .iter()
        .map(|i| {
            json!({
                "id": i.id,
                "label": i.label,
                "meta": i.meta,
                "tag": i.tag,
                "keywords": i.keywords,
                "section": i.section,
                "glyph": i.glyph,
                "glyphPath": i.glyph_path,
                "icon": i.icon,
                "current": i.current,
                "enabled": i.enabled,
                "opens": i.opens,
                "confirm": i.confirm,
                "actions": i.actions.iter().map(|a| json!({"id": a.id, "label": a.label})).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "id": v.id,
        "app": v.app,
        "appName": v.app_name,
        "title": v.props.title,
        "placeholder": v.props.placeholder,
        "empty": v.props.empty,
        "busy": v.props.busy,
        "filter": v.props.filter,
        "pending": app && (v.query.held.is_some() || v.query.sent > v.query.answered),
        "late": app && v.query.late,
        "gone": v.gone,
        "items": items,
    })
}
