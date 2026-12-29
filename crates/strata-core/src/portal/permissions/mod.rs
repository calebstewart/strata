//! What apps were allowed or refused through the portals (#317): the
//! frontend's permission store (`org.freedesktop.impl.portal.PermissionStore`,
//! served by `xdg-permission-store`), listed and edited for the palette's
//! "Permissions" mode.
//!
//! strata stores nothing of its own here. The frontend writes the answers
//! (the Access card's among them, [`super::access`]); this reads them back,
//! and changes or deletes one when the user says so. The `permissions.*`
//! methods are in [`rpc`]; the store's `Changed` signal becomes the
//! `permissions.changed` event ([`follow`]), so an open list stays current.
//!
//! **External tiles** (#367) are the exception to storing nothing: strata
//! writes the [`crate::tiles::TABLE`] table itself, one id per tile
//! (`<app-id>/<tile-id>`), with the tile's label as its data
//! ([`Grant::label`]). Tiles named in Nix are listed too, as `nix` grants
//! held in memory and never written to the store, and cannot be changed
//! here. **External commands** (#523) are the same in
//! [`crate::commands::TABLE`]: one id per app, the app's name as the label.
//! One answered in Nix (#524) is held in memory too. **App badges' urgent
//! pulse** (#561) is the same in [`crate::badges::TABLE`]: one id,
//! [`crate::badges::URGENT_ID`], an entry per app, with no label (the id is
//! shared, so the app is named from its desktop entry). **Projects1's
//! grant** (#554) is the same in [`crate::project::bus::TABLE`], under the
//! one id [`crate::project::bus::GRANT_ID`], and **Share1's** (#574) in
//! [`crate::sendto::TABLE`], under [`crate::sendto::GRANT_ID`].
//!
//! **Set in Nix** (#521). `programs.strata.permissions` gives explicit
//! answers, `["yes"]` or `["no"]`, for the tables in [`NIX_TABLES`]. A
//! `strata-tiles` answer is held in memory, as a tile named in
//! `overlay.tiles` is. The portals' are written to the store, because
//! xdg-desktop-portal reads them there itself: [`Permissions::sync_nix`]
//! writes each whose stored value differs when strata-core starts, and
//! [`Permissions::nix_changed`] writes one back when the store's `Changed`
//! says it was changed or deleted (by the portal, `flatpak
//! permission-set`, ...). What strata wrote is kept in a ledger
//! (`$XDG_STATE_HOME/strata/nix-permissions.json`): an entry dropped from
//! Nix is deleted at the next start, but only while the store still holds
//! the value strata wrote. A changed one is someone else's now, and is
//! left alone. Every Nix grant is listed as `nix`, in place of the stored
//! entry, and `permissions.set` and `permissions.remove` refuse it.
//!
//! **Whom a denial binds** (#582). Each grant is listed with whether its app
//! runs in a sandbox ([`sandbox`]), so that Permissions mode does not say
//! more than is true of a host app's. docs/permissions.md has the model.
//!
//! **Only [`TABLES`].** The store cannot list its tables, so strata names
//! the ones xdg-desktop-portal 1.22.1 keeps answers in (checked in its
//! source, `src/xdp-types.h` and each portal's `.c`). Left out: the document
//! portal's per-file grants (`documents`) and OpenURI's remembered app
//! choices (`desktop-used-apps`). The methods refuse any other table, so
//! they cannot touch those.
//!
//! **Restore tokens** (#340). A share made with "don't ask again" (#289)
//! leaves a token in `screencast`, `remote-desktop` or `input-capture`
//! (`src/xdp-session-persistence.c`): the id is the token, the app's value
//! `["yes"]`, and the data the backend's restore data, `(suv)`. Deleting
//! the app's entry makes its next share ask again; one already running
//! goes on until it ends. What was shared is read from the data when xdph
//! wrote it ([`detail`]); otherwise a token says only which table it is in.
//!
//! A screen cast's token is saved again, under the same id, when its
//! session closes (`screen_cast_session_close`), so revoking it during
//! the share would last only until the share ends. strata remembers the
//! screen-cast tokens it revoked and deletes one again when the store
//! says it is back ([`Permissions::resaved`]). That is safe: a token the
//! store no longer has is dropped when an app passes it, and its next
//! share gets a new id. Remote desktop and input capture save nothing on
//! close. A share started from its token is not listed while it runs: the
//! frontend takes the token out of the store at the start and puts it back
//! at the end.

pub mod dbus;
pub mod rpc;
pub mod sandbox;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};
use tokio::sync::OnceCell;
use zbus::zvariant::Value as Variant;

use self::sandbox::{Sandbox, SandboxOf};
use super::dialog::BoxFuture;
use crate::state::StateHub;

/// A table strata lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Table {
    pub name: &'static str,
    /// Its values are one of `yes`, `no` and `ask` (the frontend's
    /// tristate), so it can be set to `no`.
    pub tristate: bool,
    /// The frontend asks the app's question again on `ask`. Elsewhere it
    /// treats `ask` as allowed (notifications) or as unset.
    pub ask: bool,
    /// What `strata permissions` calls its entries ([`Table::short`]).
    pub names: Names,
}

/// How a table's entries are named on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Names {
    /// The table's one id, and its name.
    One(&'static str, &'static str),
    /// The id is the app's own: one entry per app.
    App(&'static str),
    /// `<app-id>/<rest>` ids: the name, `/` and the rest.
    AppPart(&'static str),
    /// The name alone for the id of that name, else the name, `/` and the id.
    Each(&'static str),
    /// Restore tokens: the name, `/` and the token's first [`TOKEN_SHOWN`]
    /// characters.
    Token(&'static str),
}

/// How much of a restore token its name holds: enough to tell an app's
/// apart.
const TOKEN_SHOWN: usize = 8;

const fn table(name: &'static str, tristate: bool, ask: bool, names: Names) -> Table {
    Table {
        name,
        tristate,
        ask,
        names,
    }
}

impl Table {
    /// The short name of `app`'s entry under `id`: `camera`, `tile/mug`,
    /// `screen-share/3f2a91c0`. `None` for an id strata has no name for.
    fn short(&self, id: &str, app: &str) -> Option<String> {
        match self.names {
            Names::One(only, name) => (id == only).then(|| name.to_owned()),
            Names::App(name) => (id == app).then(|| name.to_owned()),
            Names::AppPart(name) => id
                .strip_prefix(app)
                .and_then(|rest| rest.strip_prefix('/'))
                .map(|rest| format!("{name}/{rest}")),
            Names::Each(name) if id == name => Some(name.to_owned()),
            Names::Each(name) => Some(format!("{name}/{id}")),
            Names::Token(name) => {
                let start: String = id.chars().take(TOKEN_SHOWN).collect();
                Some(format!("{name}/{start}"))
            }
        }
    }
}

/// The tables whose tokens the frontend saves again when the session
/// closes.
const RESAVED: [&str; 1] = ["screencast"];

/// The tables the frontend keeps answers in. `location` holds an accuracy
/// and a time, `inhibit` the kinds allowed (written by GNOME Settings):
/// they can be revoked but not set, as can the restore tokens.
pub const TABLES: [Table; 18] = [
    table("devices", true, true, Names::One("camera", "camera")),
    table(
        "screenshot",
        true,
        true,
        Names::One("screenshot", "screenshot"),
    ),
    table(
        "background",
        true,
        true,
        Names::One("background", "background"),
    ),
    table(
        "wallpaper",
        true,
        true,
        Names::One("wallpaper", "wallpaper"),
    ),
    table(
        "notifications",
        true,
        false,
        Names::One("notification", "notifications"),
    ),
    table("usb", true, false, Names::Each("usb")),
    table("gamemode", true, false, Names::One("gamemode", "gamemode")),
    table("realtime", true, false, Names::One("realtime", "realtime")),
    table("location", false, false, Names::One("location", "location")),
    table("inhibit", false, false, Names::One("inhibit", "inhibit")),
    table("screencast", false, false, Names::Token("screen-share")),
    table(
        "remote-desktop",
        false,
        false,
        Names::Token("remote-desktop"),
    ),
    table("input-capture", false, false, Names::Token("input-capture")),
    table(crate::tiles::TABLE, true, false, Names::AppPart("tile")),
    table(crate::commands::TABLE, true, false, Names::App("commands")),
    table(
        crate::badges::TABLE,
        true,
        false,
        Names::One(crate::badges::URGENT_ID, "attention"),
    ),
    table(
        crate::project::bus::TABLE,
        true,
        false,
        Names::One(crate::project::bus::GRANT_ID, "projects"),
    ),
    table(
        crate::sendto::TABLE,
        true,
        false,
        Names::One(crate::sendto::GRANT_ID, "share-targets"),
    ),
];

/// The tables `programs.strata.permissions` sets. Not `location`, `inhibit`,
/// `usb` or the restore tokens, whose values are not yes or no. The tiles
/// and commands ones are held in memory ([`NixGrant::portal`]).
pub const NIX_TABLES: [&str; 12] = [
    "devices",
    "screenshot",
    "background",
    "wallpaper",
    "notifications",
    "gamemode",
    "realtime",
    crate::tiles::TABLE,
    crate::commands::TABLE,
    crate::badges::TABLE,
    crate::project::bus::TABLE,
    crate::sendto::TABLE,
];

pub fn known(name: &str) -> Option<Table> {
    TABLES.iter().copied().find(|t| t.name == name)
}

/// One app's entry under one id of one table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub table: &'static str,
    pub id: String,
    /// `""` is every host app the frontend cannot identify: it stores their
    /// answers, all together, under the empty id.
    pub app: String,
    pub values: Vec<String>,
    /// What a restore token shares, when its data says.
    pub detail: Option<Detail>,
    /// An external tile's label, from its data.
    pub label: Option<String>,
    /// Set in Nix (#521): fixed, and listed in place of the stored entry.
    pub nix: bool,
}

/// What a restore token shares: `kind` is `screen`, `window`, `workspace`
/// or `region`, `name` the output, window class or workspace (a region's
/// output).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub kind: &'static str,
    pub name: String,
}

/// Reads a restore token's data, best effort: xdph 1.5.0 writes
/// `("hyprland", 3, {"output" | "windowClass" | "workspace", "geometry"?,
/// ...})` (`src/portals/Screencopy.cpp`, `getFullRestoreStruct`). Anything
/// else (another backend, an older version, no data) is `None`.
pub fn detail(data: &Variant<'_>) -> Option<Detail> {
    let Variant::Structure(s) = unwrapped(data) else {
        return None;
    };
    let [Variant::Str(backend), Variant::U32(_), inner] = s.fields() else {
        return None;
    };
    if backend.as_str() != "hyprland" {
        return None;
    }
    let Variant::Dict(d) = unwrapped(inner) else {
        return None;
    };
    let get = |key: &str| {
        d.iter()
            .find(|(k, _)| matches!(unwrapped(k), Variant::Str(s) if s.as_str() == key))
            .map(|(_, v)| unwrapped(v))
    };
    let string = |key: &str| match get(key)? {
        Variant::Str(s) if !s.is_empty() => Some(s.to_string()),
        _ => None,
    };
    // A window with no class is still a window share; xdph writes no
    // output with it.
    let (kind, name) = if let Some(c) = string("windowClass") {
        ("window", c)
    } else if get("windowHandle").is_some() {
        ("window", String::new())
    } else if let Some(w) = string("workspace") {
        ("workspace", w)
    } else {
        let o = string("output")?;
        let kind = if get("geometry").is_some() {
            "region"
        } else {
            "screen"
        };
        (kind, o)
    };
    Some(Detail { kind, name })
}

/// An external tile's or app's label: its data is `a{sv}` with `label`. A
/// tile's is clipped to [`crate::tiles::LABEL_MAX`], an app's commands' (the
/// app's name) to [`crate::commands::APP_NAME_MAX`].
pub fn label(table: &str, data: &Variant<'_>) -> Option<String> {
    let max = if table == crate::commands::TABLE {
        crate::commands::APP_NAME_MAX
    } else {
        crate::tiles::LABEL_MAX
    };
    let Variant::Dict(d) = unwrapped(data) else {
        return None;
    };
    d.iter()
        .find_map(|(k, v)| match (unwrapped(k), unwrapped(v)) {
            (Variant::Str(k), Variant::Str(v)) if k.as_str() == "label" && !v.is_empty() => {
                Some(crate::extapp::clip(v.as_str(), max))
            }
            _ => None,
        })
}

fn unwrapped<'a, 'v>(mut v: &'a Variant<'v>) -> &'a Variant<'v> {
    while let Variant::Value(inner) = v {
        v = inner;
    }
    v
}

impl Grant {
    pub fn json(&self, sandbox: Sandbox) -> Value {
        let t = known(self.table);
        let name = t
            .and_then(|t| t.short(&self.id, &self.app))
            .unwrap_or_else(|| format!("{}/{}", self.table, self.id));
        let mut v = json!({
            "name": name,
            "table": self.table,
            "id": self.id,
            "app": self.app,
            "values": self.values,
            "settable": !self.nix && t.is_some_and(|t| t.tristate),
            "ask": t.is_some_and(|t| t.ask),
            "sandbox": sandbox.as_str(),
        });
        if let Some(d) = &self.detail {
            v["detail"] = json!({ "kind": d.kind, "name": d.name });
        }
        if let Some(l) = &self.label {
            v["label"] = json!(l);
        }
        if self.nix {
            v["nix"] = json!(true);
        }
        v
    }
}

/// One answer set in Nix: `values` (`["yes"]` or `["no"]`) for `app` under
/// `id` of `table`. Also the ledger's entry for what strata wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NixGrant {
    pub table: String,
    pub id: String,
    pub app: String,
    pub values: Vec<String>,
}

impl NixGrant {
    fn key(&self) -> (&str, &str, &str) {
        (&self.table, &self.id, &self.app)
    }

    fn portal(&self) -> bool {
        self.table != crate::tiles::TABLE
            && self.table != crate::commands::TABLE
            && self.table != crate::badges::TABLE
            && self.table != crate::project::bus::TABLE
            && self.table != crate::sendto::TABLE
    }
}

fn yes_or_no(values: &[String]) -> bool {
    matches!(values, [v] if v == "yes" || v == "no")
}

/// The grants Nix sets: `tiles` (`<app-id>/<tile-id>`, approved or not, from
/// [`crate::config::Config::nix_tiles`]) and the valid entries of `config`.
/// An entry for a table strata does not set, a bad app id or values other
/// than `["yes"]` or `["no"]` is dropped. The last of any duplicates wins.
pub fn nix_grants(
    config: &[crate::config::PermissionConfig],
    tiles: &BTreeMap<String, bool>,
) -> Vec<NixGrant> {
    let mut out: Vec<NixGrant> = Vec::new();
    let mut put = |g: NixGrant| {
        out.retain(|o| o.key() != g.key());
        out.push(g);
    };
    for (k, allow) in tiles {
        let Some((app, _)) = k.split_once('/') else {
            continue;
        };
        put(NixGrant {
            table: crate::tiles::TABLE.to_owned(),
            id: k.clone(),
            app: app.to_owned(),
            values: vec![if *allow { "yes" } else { "no" }.to_owned()],
        });
    }
    for p in config.iter().filter(|p| p.table != crate::tiles::TABLE) {
        if !NIX_TABLES.contains(&p.table.as_str())
            || !crate::extapp::valid_app_id(&p.app)
            || !yes_or_no(&p.values)
            || (p.table == crate::commands::TABLE && p.id != p.app)
            || (p.table == crate::badges::TABLE && p.id != crate::badges::URGENT_ID)
            || (p.table == crate::project::bus::TABLE && p.id != crate::project::bus::GRANT_ID)
            || (p.table == crate::sendto::TABLE && p.id != crate::sendto::GRANT_ID)
        {
            tracing::warn!(
                "permissions: ignoring {}/{} for {:?} ({:?}) set in Nix",
                p.table,
                p.id,
                p.app,
                p.values
            );
            continue;
        }
        put(NixGrant {
            table: p.table.clone(),
            id: p.id.clone(),
            app: p.app.clone(),
            values: p.values.clone(),
        });
    }
    out
}

/// What start-up does to the store.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reconcile {
    pub writes: Vec<NixGrant>,
    pub deletes: Vec<NixGrant>,
}

/// What start-up does to the store: `nix` the grants set in Nix, `ledger`
/// what strata wrote before, `stored` the store's grants now. A portal
/// grant whose stored value is missing or different is written; a ledger
/// entry no longer in `nix` is deleted only when the store still holds the
/// value strata wrote. `strata-tiles` and `strata-commands` entries are never written or
/// deleted.
pub fn reconcile(nix: &[NixGrant], ledger: &[NixGrant], stored: &[Grant]) -> Reconcile {
    let held = |table: &str, id: &str, app: &str| {
        stored
            .iter()
            .find(|g| g.table == table && g.id == id && g.app == app)
            .map(|g| &g.values)
    };
    let writes = nix
        .iter()
        .filter(|n| n.portal())
        .filter(|n| held(&n.table, &n.id, &n.app) != Some(&n.values))
        .cloned()
        .collect();
    let deletes = ledger
        .iter()
        .filter(|e| e.portal())
        .filter(|e| !nix.iter().any(|n| n.key() == e.key()))
        .filter(|e| held(&e.table, &e.id, &e.app) == Some(&e.values))
        .cloned()
        .collect();
    Reconcile { writes, deletes }
}

/// What strata wrote to the store for Nix, kept between runs.
#[derive(Default, Serialize, Deserialize)]
struct Ledger {
    #[serde(default)]
    written: Vec<NixGrant>,
}

/// The store, as strata uses it. [`dbus::Store`] is the real one.
pub trait Store: Send + Sync {
    fn list(&self) -> BoxFuture<'_, zbus::Result<Vec<Grant>>>;
    fn set<'a>(
        &'a self,
        table: &'a str,
        id: &'a str,
        app: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>>;
    /// Sets the app's value under `table/id`, creating the table and id if
    /// needed (Nix grants only; `set` never creates).
    fn create<'a>(
        &'a self,
        table: &'a str,
        id: &'a str,
        app: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>>;
    fn remove<'a>(
        &'a self,
        table: &'a str,
        id: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>>;
}

/// The store once strata-core has a session bus; the methods wait for it
/// briefly at startup rather than fail.
pub struct Permissions {
    store: OnceCell<Arc<dyn Store>>,
    /// The `(table, id, app)` of each screen-cast token revoked while
    /// strata-core runs. Tokens are random, so these stay small and are
    /// never handed out again.
    revoked: Mutex<HashSet<(String, String, String)>>,
    /// The answers set in Nix (#521).
    nix: Mutex<Vec<NixGrant>>,
    /// Where the ledger is kept; none keeps it in memory only.
    ledger: Mutex<Option<PathBuf>>,
    /// What strata has written to the store for Nix: the ledger.
    written: Mutex<Vec<NixGrant>>,
    sandbox_of: SandboxOf,
}

impl Permissions {
    pub fn new(sandbox_of: SandboxOf) -> Arc<Self> {
        Arc::new(Self {
            sandbox_of,
            store: OnceCell::new(),
            revoked: Mutex::new(HashSet::new()),
            nix: Mutex::new(Vec::new()),
            ledger: Mutex::new(None),
            written: Mutex::new(Vec::new()),
        })
    }

    /// The answers Nix sets ([`nix_grants`]), and where to keep the ledger of
    /// what is written for them.
    pub fn set_nix(&self, grants: Vec<NixGrant>, ledger: Option<PathBuf>) {
        *self.nix.lock().unwrap() = grants;
        *self.ledger.lock().unwrap() = ledger;
    }

    fn is_nix(&self, table: &str, id: &str, app: &str) -> bool {
        self.nix
            .lock()
            .unwrap()
            .iter()
            .any(|n| n.key() == (table, id, app))
    }

    fn refuse_nix(&self, table: &str, id: &str, app: &str) -> Result<(), RpcError> {
        if self.is_nix(table, id, app) {
            return Err(RpcError::new(
                codes::INVALID_PARAMS,
                format!("{table}/{id} for {app:?} is set in Nix; change it there"),
            ));
        }
        Ok(())
    }

    /// A grant for each answer set in Nix, in place of any the store has
    /// (its label and detail kept).
    fn with_nix(&self, grants: &mut Vec<Grant>) {
        let nix = self.nix.lock().unwrap().clone();
        for n in nix {
            let Some(t) = known(&n.table) else { continue };
            let stored = grants
                .iter()
                .position(|g| g.table == n.table && g.id == n.id && g.app == n.app)
                .map(|i| grants.remove(i));
            let (label, detail) = stored.map_or((None, None), |g| (g.label, g.detail));
            grants.push(Grant {
                table: t.name,
                id: n.id,
                app: n.app,
                values: n.values,
                detail,
                label,
                nix: true,
            });
        }
    }

    pub fn attach(&self, store: Arc<dyn Store>) {
        let _ = self.store.set(store);
    }

    fn store(&self) -> Result<&Arc<dyn Store>, RpcError> {
        self.store.get().ok_or_else(|| {
            RpcError::new(
                codes::INTERNAL_ERROR,
                "no session bus: the permission store cannot be reached",
            )
        })
    }

    pub async fn list(&self) -> Result<Value, RpcError> {
        let mut grants = self.store()?.list().await.map_err(unreachable)?;
        self.with_nix(&mut grants);
        grants.sort_by(|a, b| {
            (a.app.is_empty(), &a.app, a.table, &a.id).cmp(&(
                b.app.is_empty(),
                &b.app,
                b.table,
                &b.id,
            ))
        });
        let sandbox_of = self.sandbox_of.clone();
        // It reads the installed apps.
        let grants = tokio::task::spawn_blocking(move || {
            let mut known: HashMap<&str, Sandbox> = HashMap::new();
            grants
                .iter()
                .map(|g| {
                    let sandbox = *known.entry(&g.app).or_insert_with(|| sandbox_of(&g.app));
                    g.json(sandbox)
                })
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|err| RpcError::new(codes::INTERNAL_ERROR, err.to_string()))?;
        Ok(json!({ "grants": grants }))
    }

    /// Sets one app's answer to `no` or `ask`. Never `yes`: allowing is the
    /// app's question to ask, on the Access card.
    pub async fn set(&self, table: &str, id: &str, app: &str, value: &str) -> Result<(), RpcError> {
        let t = checked(table)?;
        match value {
            "no" if t.tristate => {}
            "ask" if t.ask => {}
            "no" | "ask" => {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{table} cannot be set to {value}; it can only be revoked"),
                ))
            }
            _ => {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    "value must be \"no\" or \"ask\"",
                ))
            }
        }
        self.refuse_nix(table, id, app)?;
        let store = self.store()?;
        present(store, table, id, app).await?;
        store.set(table, id, app, value).await.map_err(unreachable)
    }

    /// Deletes one app's answer: it is asked again (or, where the portal
    /// asks nobody, gets the portal's default) on its next request.
    pub async fn remove(&self, table: &str, id: &str, app: &str) -> Result<(), RpcError> {
        checked(table)?;
        self.refuse_nix(table, id, app)?;
        let store = self.store()?;
        present(store, table, id, app).await?;
        if RESAVED.contains(&table) {
            // Before the delete, so its `Changed` cannot overtake it.
            self.revoked
                .lock()
                .unwrap()
                .insert((table.to_owned(), id.to_owned(), app.to_owned()));
        }
        store.remove(table, id, app).await.map_err(unreachable)
    }

    /// The store changed `table/id`, which now has entries for `apps`.
    /// Deletes again each one strata revoked: the frontend saved it back
    /// as the share that was running when it was revoked ended.
    pub async fn resaved<'a>(&self, table: &str, id: &str, apps: impl Iterator<Item = &'a str>) {
        let again: Vec<String> = {
            let revoked = self.revoked.lock().unwrap();
            apps.filter(|app| {
                revoked.contains(&(table.to_owned(), id.to_owned(), (*app).to_owned()))
            })
            .map(str::to_owned)
            .collect()
        };
        let Ok(store) = self.store() else { return };
        for app in again {
            tracing::info!(
                "permissions: {table}/{id} was saved again for {app:?}; revoking it again"
            );
            if let Err(err) = store.remove(table, id, &app).await {
                tracing::warn!("permissions: cannot revoke {table}/{id} again ({err})");
            }
        }
    }
}

impl Permissions {
    /// Brings the store to what Nix says, once as strata-core starts
    /// ([`reconcile`]), and records what it wrote in the ledger.
    pub async fn sync_nix(&self) {
        let Ok(store) = self.store() else { return };
        let path = self.ledger.lock().unwrap().clone();
        let old: Vec<NixGrant> = path
            .as_deref()
            .and_then(crate::portal::inhibit::recover::load::<Ledger>)
            .map(|l| l.written)
            .unwrap_or_default();
        let stored = match store.list().await {
            Ok(g) => g,
            Err(err) => {
                tracing::warn!("permissions: cannot read the store to apply Nix ({err})");
                return;
            }
        };
        let nix: Vec<NixGrant> = self
            .nix
            .lock()
            .unwrap()
            .iter()
            .filter(|n| n.portal())
            .cloned()
            .collect();
        let r = reconcile(&nix, &old, &stored);

        let mut failed_deletes = Vec::new();
        for e in &r.deletes {
            tracing::info!(
                "permissions: {}/{} for {:?} is no longer set in Nix; deleting it",
                e.table,
                e.id,
                e.app
            );
            if let Err(err) = store.remove(&e.table, &e.id, &e.app).await {
                tracing::warn!(
                    "permissions: cannot delete {}/{} for {:?} ({err})",
                    e.table,
                    e.id,
                    e.app
                );
                failed_deletes.push(e.clone());
            }
        }
        let mut written = Vec::new();
        for n in &nix {
            let old_entry = old.iter().find(|o| o.key() == n.key());
            if r.writes.contains(n) {
                tracing::info!(
                    "permissions: {}/{} for {:?} set to {:?} by Nix",
                    n.table,
                    n.id,
                    n.app,
                    n.values
                );
                match store.create(&n.table, &n.id, &n.app, &n.values[0]).await {
                    Ok(()) => written.push(n.clone()),
                    Err(err) => {
                        tracing::warn!(
                            "permissions: cannot write {}/{} for {:?} ({err})",
                            n.table,
                            n.id,
                            n.app
                        );
                        written.extend(old_entry.cloned());
                    }
                }
            } else if old_entry.is_some() {
                // Already as Nix says, and strata put it there.
                written.push(n.clone());
            }
        }
        written.extend(failed_deletes);
        self.record(written);
    }

    /// The store changed `table/id`: `apps` is its entries now, `None` when
    /// the id was deleted. Writes back each portal grant Nix sets there that
    /// is now different or gone.
    pub async fn nix_changed(
        &self,
        table: &str,
        id: &str,
        apps: Option<&HashMap<String, Vec<String>>>,
    ) {
        let undone: Vec<NixGrant> = self
            .nix
            .lock()
            .unwrap()
            .iter()
            .filter(|n| n.portal() && n.table == table && n.id == id)
            .filter(|n| apps.and_then(|a| a.get(&n.app)) != Some(&n.values))
            .cloned()
            .collect();
        let Ok(store) = self.store() else { return };
        for n in undone {
            tracing::info!(
                "permissions: {table}/{id} for {:?} was changed; writing back what Nix says",
                n.app
            );
            match store.create(table, id, &n.app, &n.values[0]).await {
                Ok(()) => {
                    let mut written = self.written.lock().unwrap().clone();
                    written.retain(|w| w.key() != n.key());
                    written.push(n);
                    self.record(written);
                }
                Err(err) => tracing::warn!(
                    "permissions: cannot write back {table}/{id} for {:?} ({err})",
                    n.app
                ),
            }
        }
    }

    /// Keeps `written` as the ledger, in memory and on disk.
    fn record(&self, written: Vec<NixGrant>) {
        *self.written.lock().unwrap() = written.clone();
        let Some(path) = self.ledger.lock().unwrap().clone() else {
            return;
        };
        if let Err(err) = crate::portal::inhibit::recover::save(&path, &Ledger { written }) {
            tracing::warn!("permissions: cannot save {} ({err})", path.display());
        }
    }
}

fn checked(table: &str) -> Result<Table, RpcError> {
    known(table).ok_or_else(|| {
        RpcError::new(
            codes::INVALID_PARAMS,
            format!("{table} is not a table strata lists"),
        )
    })
}

/// -32001 for an app the table has no entry for, so a stale row does not
/// create one.
async fn present(store: &Arc<dyn Store>, table: &str, id: &str, app: &str) -> Result<(), RpcError> {
    let grants = store.list().await.map_err(unreachable)?;
    if grants
        .iter()
        .any(|g| g.table == table && g.id == id && g.app == app)
    {
        Ok(())
    } else {
        Err(RpcError::new(
            codes::NOT_FOUND,
            format!("{table}/{id} has no entry for {app:?}"),
        ))
    }
}

fn unreachable(err: zbus::Error) -> RpcError {
    RpcError::new(
        codes::INTERNAL_ERROR,
        format!("the permission store did not answer: {err}"),
    )
}

/// Announces a change to a listed table as `permissions.changed`.
pub fn changed(hub: &StateHub, table: &str, id: &str) {
    if known(table).is_some() {
        hub.emit("permissions.changed", json!({ "table": table, "id": id }));
    }
}

/// Connects the store on `connection` and follows its `Changed` signal for
/// as long as strata-core runs.
pub async fn follow(
    permissions: Arc<Permissions>,
    hub: Arc<StateHub>,
    connection: zbus::Connection,
) {
    let store = match dbus::Store::new(&connection).await {
        Ok(s) => Arc::new(s),
        Err(err) => {
            tracing::warn!("permissions: cannot reach the permission store ({err})");
            return;
        }
    };
    permissions.attach(store.clone());
    store.follow(&hub, &permissions).await;
}
