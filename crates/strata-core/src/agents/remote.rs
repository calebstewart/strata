//! Remote control (#260, docs/proposals/phone-approvals.md): a hosted
//! agent's permission requests and questions also go to the phone, through
//! `strata-remote`, a bridge to a private Discord server that is a client
//! of this socket like any other.
//!
//! strata-core keeps what the bridge and the shell share:
//!
//! - **Whether the bridge is installed** (`remote.enable` in the config,
//!   which the home-manager module sets with the bridge's service). Until
//!   it is, the shell offers nothing.
//! - **Whether it is configured** (`agent.remote.configure`): the bot's
//!   token goes into the login keyring (the Secret Service), never into a
//!   file, a part or the database; the settings that are not secret go
//!   into the database. `agent.remote.forget` removes the token and turns
//!   every agent off.
//! - **Which agents are on, and at what level** (`agent.remote`), stored
//!   with the agent and off until the user turns it on for that agent (or
//!   the `newLevel` setting does, for a new session). `requests` sends its
//!   requests; `conversation` also relays its prompts and final replies,
//!   and only while the `relay` setting is on. An agent handed off to a
//!   terminal stops being remote: only hosted agents can be answered.
//! - **Which projects' intakes are on the phone**
//!   (`project.intake.remote`), stored by project so it outlasts each
//!   conversation; also only while `relay` is on.
//! - **What the bridge last said** (`agent.remote.status`), and whether the
//!   session is locked (the bridge posts at once then).
//!
//! The bridge reads the token from the keyring itself, reads
//! `agentRequests`, and answers with `agent.request.answer` like any other
//! client: the first answer wins, and a late one changes nothing.

use std::sync::Arc;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use strata_ipc::RpcError;

use super::messages::text::cut_text;
use super::{now_ms, AgentService};

/// The longest status detail kept, in characters.
const MAX_DETAIL_CHARS: usize = 256;
/// The longest token taken. Discord's are about 72 characters.
const MAX_TOKEN_LEN: usize = 256;
/// The longest desk delay, in seconds.
const MAX_DESK_DELAY_SECS: u32 = 600;

/// The `agentRemote` part.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSlot {
    /// The bridge is installed: remote control can be configured.
    pub enabled: bool,
    /// A token is stored and the settings saved: agents can be switched on.
    pub configured: bool,
    pub settings: Settings,
    /// Bumped on every `agent.remote.configure`: the bridge reads the token
    /// again when it changes.
    pub generation: i64,
    /// What the bridge last said: `off` (it has not said anything since
    /// strata-core started), `connecting`, `connected` or `error`.
    pub status: Status,
    /// One line of plain text from the bridge, with `error` why.
    pub detail: Option<String>,
    /// A link the bridge offers with its status: the bot's install link
    /// while it is in no server.
    pub link: Option<String>,
    /// When `status` last changed, unix milliseconds; 0 before it has.
    pub since: i64,
    /// The session is locked (logind's `LockedHint`): nobody is at the
    /// desk, so the bridge posts requests at once. `false` without logind.
    pub locked: bool,
    /// How the last requests ended, newest last: the phone bridge says so on
    /// a card whose request is gone.
    pub closed: std::collections::VecDeque<Closed>,
    /// The projects whose intake is on the phone, in order.
    pub intakes: std::collections::BTreeSet<i64>,
    /// With `error`, when the bot's server has others in it: the server,
    /// for `agent.remote.confirm`.
    pub server: Option<Server>,
    /// With `error`: who else is in the server, as the bridge found them.
    pub others: Vec<Other>,
    /// The others the user confirmed may stay in the server, and which
    /// server that was. Setup refuses anyone else, and any other server.
    pub confirmed: Option<Confirmed>,
    /// Which bridge connection reported last, bumped for each new one: a
    /// connection that closes turns the status off only if it is still
    /// the one that reported.
    #[serde(skip)]
    pub reporter: u64,
}

/// How a request ended, as its conversation's `requestClosed` says.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Closed {
    pub request_id: i64,
    pub outcome: &'static str,
    pub via: Option<&'static str>,
}

/// How many outcomes `closed` keeps.
pub const MAX_CLOSED: usize = 32;

/// The most others the bridge may report (strata-remote's `MAX_LISTED`).
pub const MAX_OTHERS: usize = 50;
/// The longest member or server name kept, in characters.
const MAX_NAME_CHARS: usize = 100;

/// The bot's Discord server. Ids are strings: snowflakes don't fit in a
/// JavaScript number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub id: String,
    pub name: String,
}

/// Someone else in the bot's server: another bot, or a person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Other {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub bot: bool,
    /// Their roles grant Administrator: they can read every channel.
    #[serde(default)]
    pub admin: bool,
    /// The user confirmed them before.
    #[serde(default)]
    pub confirmed: bool,
}

/// Who the user confirmed, in which server.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Confirmed {
    pub server: String,
    pub members: Vec<ConfirmedMember>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmedMember {
    pub id: String,
    pub name: String,
    pub bot: bool,
}

/// What the bridge found in a server with others in it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub server: Option<Server>,
    #[serde(default)]
    pub others: Vec<Other>,
}

/// A Discord snowflake, as text.
fn snowflake(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.chars().all(|c| c.is_ascii_digit())
}

fn name(n: &str) -> String {
    cut_text(n.lines().next().unwrap_or("").trim(), MAX_NAME_CHARS).0
}

impl RemoteSlot {
    pub fn note_closed(
        &mut self,
        request_id: i64,
        outcome: &'static str,
        via: Option<&'static str>,
    ) {
        if self.closed.len() == MAX_CLOSED {
            self.closed.pop_front();
        }
        self.closed.push_back(Closed {
            request_id,
            outcome,
            via,
        });
    }
}

/// How much of an agent goes to the phone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// Nothing: no channel.
    #[default]
    Off,
    /// Its permission requests and questions.
    Requests,
    /// Those, and its prompts and each turn's final reply.
    Conversation,
}

impl Level {
    fn as_str(self) -> &'static str {
        match self {
            Level::Off => "off",
            Level::Requests => "requests",
            Level::Conversation => "conversation",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "requests" => Level::Requests,
            "conversation" => Level::Conversation,
            _ => Level::Off,
        }
    }
}

/// What remote control does, besides the token. Not secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    /// Offer "Allow (see file)" for input too long for the card.
    pub allow_oversized: bool,
    /// Text typed on the phone may reach an agent: "Other…" answers, Deny
    /// with a reason, `/prompt`.
    pub free_text: bool,
    /// While the session is unlocked, how long a request waits before it
    /// is posted, in seconds.
    pub desk_delay_secs: u32,
    /// Conversations may be relayed: agents at the Conversation level and
    /// intakes on the phone. Off turns them all down.
    #[serde(default)]
    pub relay: bool,
    /// Relay only while nobody is at the desk (the session is locked); the
    /// bridge catches up on the last reply when the desk is left.
    #[serde(default = "yes")]
    pub relay_away: bool,
    /// The level a new hosted session starts at (not an intake's).
    #[serde(default)]
    pub new_level: Level,
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            allow_oversized: false,
            free_text: false,
            desk_delay_secs: 30,
            relay: false,
            relay_away: true,
            new_level: Level::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Off,
    Connecting,
    Connected,
    Error,
}

/// What `agent.remote` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RemoteSet {
    pub remote: bool,
    pub level: Level,
}

/// Where the bot's token is kept: the login keyring, or a fake in tests.
pub trait TokenStore: Send + Sync {
    fn store(
        &self,
        token: String,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>>;
    fn delete(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>>;
}

/// The keyring item's attributes. strata-remote looks the token up by them.
pub const TOKEN_ATTRIBUTES: [(&str, &str); 2] =
    [("application", "strata"), ("kind", "remote-discord-token")];

/// The login keyring, through the Secret Service.
pub struct Keyring;

impl TokenStore for Keyring {
    fn store(
        &self,
        token: String,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            let collection = default_collection().await?;
            collection
                .create_item(
                    "strata remote access: Discord bot token",
                    &TOKEN_ATTRIBUTES.to_vec(),
                    token.as_str(),
                    true,
                    None,
                )
                .await
                .map_err(|e| format!("cannot store the token in the keyring: {e}"))?;
            Ok(())
        })
    }

    fn delete(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            let collection = default_collection().await?;
            let items = collection
                .search_items(&TOKEN_ATTRIBUTES.to_vec())
                .await
                .map_err(|e| format!("cannot search the keyring: {e}"))?;
            for item in items {
                item.delete(None)
                    .await
                    .map_err(|e| format!("cannot delete the token from the keyring: {e}"))?;
            }
            Ok(())
        })
    }
}

async fn default_collection() -> Result<oo7::dbus::Collection, String> {
    let service = oo7::dbus::Service::new()
        .await
        .map_err(|e| format!("cannot reach the keyring (Secret Service): {e}"))?;
    let collection = service
        .default_collection()
        .await
        .map_err(|e| format!("cannot open the default keyring: {e}"))?;
    if collection.is_locked().await.unwrap_or(false) {
        collection
            .unlock(None)
            .await
            .map_err(|e| format!("the keyring is locked: {e}"))?;
    }
    Ok(collection)
}

fn load_settings(conn: &Connection) -> rusqlite::Result<Option<(bool, Settings, i64)>> {
    conn.query_row(
        "SELECT configured, allow_oversized, free_text, desk_delay_secs, generation,
                relay, relay_away, new_level
         FROM remote_settings WHERE id = 1",
        [],
        |row| {
            Ok((
                row.get(0)?,
                Settings {
                    allow_oversized: row.get(1)?,
                    free_text: row.get(2)?,
                    desk_delay_secs: row.get(3)?,
                    relay: row.get(5)?,
                    relay_away: row.get(6)?,
                    new_level: Level::parse(&row.get::<_, String>(7)?),
                },
                row.get(4)?,
            ))
        },
    )
    .optional()
}

fn save_settings(
    conn: &Connection,
    configured: bool,
    s: Settings,
    generation: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO remote_settings
         (id, configured, allow_oversized, free_text, desk_delay_secs, generation,
          relay, relay_away, new_level)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            configured,
            s.allow_oversized,
            s.free_text,
            s.desk_delay_secs,
            generation,
            s.relay,
            s.relay_away,
            s.new_level.as_str()
        ],
    )?;
    Ok(())
}

fn load_intakes(conn: &Connection) -> rusqlite::Result<std::collections::BTreeSet<i64>> {
    let mut stmt = conn.prepare("SELECT project FROM intake_remote")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

fn save_intake(conn: &Connection, project: i64, on: bool) -> rusqlite::Result<()> {
    if on {
        conn.execute(
            "INSERT OR IGNORE INTO intake_remote (project) VALUES (?1)",
            [project],
        )?;
    } else {
        conn.execute("DELETE FROM intake_remote WHERE project = ?1", [project])?;
    }
    Ok(())
}

fn load_confirmed(conn: &Connection) -> rusqlite::Result<Option<Confirmed>> {
    let mut stmt =
        conn.prepare("SELECT guild, user, name, bot FROM remote_confirmed ORDER BY rowid")?;
    let rows: Vec<(String, ConfirmedMember)> = stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                ConfirmedMember {
                    id: r.get(1)?,
                    name: r.get(2)?,
                    bot: r.get(3)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let Some(server) = rows.first().map(|(g, _)| g.clone()) else {
        return Ok(None);
    };
    Ok(Some(Confirmed {
        members: rows
            .into_iter()
            .filter(|(g, _)| *g == server)
            .map(|(_, m)| m)
            .collect(),
        server,
    }))
}

/// Replaces who is confirmed (`None`: nobody).
fn save_confirmed(conn: &Connection, confirmed: Option<&Confirmed>) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM remote_confirmed", [])?;
    if let Some(c) = confirmed {
        for m in &c.members {
            tx.execute(
                "INSERT OR REPLACE INTO remote_confirmed (guild, user, name, bot) VALUES (?1, ?2, ?3, ?4)",
                params![c.server, m.id, m.name, m.bot],
            )?;
        }
    }
    tx.commit()
}

impl AgentService {
    /// The bridge is installed (`remote.enable`); `tokens` keeps the bot's
    /// token.
    pub fn use_remote(&self, tokens: Arc<dyn TokenStore>) {
        let _ = self.remote_tokens.set(tokens);
        let stored = load_settings(&self.store.conn()).unwrap_or_else(|err| {
            tracing::warn!("cannot load the remote settings: {err}");
            None
        });
        let intakes = load_intakes(&self.store.conn()).unwrap_or_else(|err| {
            tracing::warn!("cannot load which intakes are on the phone: {err}");
            Default::default()
        });
        let confirmed = load_confirmed(&self.store.conn()).unwrap_or_else(|err| {
            tracing::warn!("cannot load who is confirmed in the remote server: {err}");
            None
        });
        let mut inner = self.lock();
        inner.remote.enabled = true;
        inner.remote.intakes = intakes;
        inner.remote.confirmed = confirmed;
        if let Some((configured, settings, generation)) = stored {
            inner.remote.configured = configured;
            inner.remote.settings = settings;
            inner.remote.generation = generation;
        }
        self.publish(&mut inner);
    }

    /// `agent.remote.configure`: stores the token (when given) in the
    /// keyring and the settings in the database. The first configure needs
    /// a token; later ones keep the stored token without one.
    pub async fn configure_remote(
        &self,
        token: Option<&str>,
        settings: Settings,
    ) -> Result<(), RpcError> {
        let tokens = self
            .remote_tokens
            .get()
            .ok_or_else(|| RpcError::invalid_params("remote access is not installed"))?
            .clone();
        if settings.desk_delay_secs > MAX_DESK_DELAY_SECS {
            return Err(RpcError::invalid_params(format!(
                "the desk delay is at most {MAX_DESK_DELAY_SECS} seconds"
            )));
        }
        let token = token.map(str::trim).filter(|t| !t.is_empty());
        if let Some(t) = token {
            let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
            if t.len() > MAX_TOKEN_LEN || !t.chars().all(plain) {
                return Err(RpcError::invalid_params(
                    "that does not look like a bot token: copy it from the Bot tab",
                ));
            }
        } else if !self.lock().remote.configured {
            return Err(RpcError::invalid_params(
                "a bot token is needed to set it up",
            ));
        }
        if let Some(t) = token {
            tokens
                .store(t.to_owned())
                .await
                .map_err(RpcError::internal)?;
        }
        let mut inner = self.lock();
        let generation = inner.remote.generation + 1;
        save_settings(&self.store.conn(), true, settings, generation)
            .map_err(|e| RpcError::internal(format!("cannot save the remote settings: {e}")))?;
        if !settings.relay {
            self.turn_relay_down(&mut inner);
        }
        let slot = &mut inner.remote;
        slot.configured = true;
        slot.settings = settings;
        slot.generation = generation;
        // What the bridge said was about the old configuration.
        slot.status = Status::Connecting;
        slot.detail = None;
        slot.link = None;
        slot.server = None;
        slot.others.clear();
        slot.since = now_ms();
        self.publish(&mut inner);
        Ok(())
    }

    /// `agent.remote.forget`: removes the token from the keyring and turns
    /// remote control off for every agent. The bridge then deletes its
    /// channels.
    pub async fn forget_remote(&self) -> Result<(), RpcError> {
        let tokens = self
            .remote_tokens
            .get()
            .ok_or_else(|| RpcError::invalid_params("remote access is not installed"))?
            .clone();
        tokens.delete().await.map_err(RpcError::internal)?;
        let mut inner = self.lock();
        let generation = inner.remote.generation + 1;
        let settings = inner.remote.settings;
        save_settings(&self.store.conn(), false, settings, generation)
            .map_err(|e| RpcError::internal(format!("cannot save the remote settings: {e}")))?;
        let on: Vec<_> = inner
            .agents
            .values()
            .filter(|a| a.remote)
            .cloned()
            .collect();
        for mut agent in on {
            agent.remote = false;
            agent.relay = false;
            self.save(&agent);
            inner.agents.insert(agent.id.clone(), agent);
        }
        self.turn_relay_down(&mut inner);
        if let Err(err) = save_confirmed(&self.store.conn(), None) {
            tracing::warn!("cannot forget who is confirmed in the remote server: {err}");
        }
        let slot = &mut inner.remote;
        slot.configured = false;
        slot.generation = generation;
        slot.status = Status::Off;
        slot.detail = None;
        slot.link = None;
        slot.server = None;
        slot.others.clear();
        slot.confirmed = None;
        slot.since = now_ms();
        self.publish(&mut inner);
        Ok(())
    }

    /// The session was locked or unlocked.
    pub fn set_desk_locked(&self, locked: bool) {
        let mut inner = self.lock();
        if inner.remote.locked != locked {
            inner.remote.locked = locked;
            self.publish(&mut inner);
        }
    }

    /// The `relay` setting went off (or remote access was forgotten): every
    /// agent at the Conversation level goes down to Requests, and every
    /// intake leaves the phone.
    fn turn_relay_down(&self, inner: &mut super::Inner) {
        let relayed: Vec<_> = inner.agents.values().filter(|a| a.relay).cloned().collect();
        for mut agent in relayed {
            agent.relay = false;
            self.save(&agent);
            inner.agents.insert(agent.id.clone(), agent);
        }
        for project in std::mem::take(&mut inner.remote.intakes) {
            if let Err(err) = save_intake(&self.store.conn(), project, false) {
                tracing::warn!("cannot take project {project}'s intake off the phone: {err}");
            }
        }
    }

    /// `agent.remote`: sets how much of a hosted agent goes to the phone.
    pub fn set_remote(&self, id: &str, level: Level) -> Result<RemoteSet, RpcError> {
        let mut inner = self.lock();
        Self::check_level(&inner.remote, level)?;
        let agent = Self::hosted(&mut inner, id)?;
        if agent.intake.is_some() && level != Level::Off {
            return Err(RpcError::invalid_params(
                "an intake goes to the phone by its project: project.intake.remote",
            ));
        }
        let (remote, relay) = (level != Level::Off, level == Level::Conversation);
        if (agent.remote, agent.relay) != (remote, relay) {
            agent.remote = remote;
            agent.relay = relay;
            let agent = agent.clone();
            self.save(&agent);
            self.publish(&mut inner);
        }
        Ok(RemoteSet { remote, level })
    }

    fn check_level(slot: &RemoteSlot, level: Level) -> Result<(), RpcError> {
        if level != Level::Off && !slot.configured {
            return Err(RpcError::invalid_params(
                "remote access is not set up: configure it first (agent.remote.configure)",
            ));
        }
        if level == Level::Conversation && !slot.settings.relay {
            return Err(RpcError::invalid_params(
                "relaying conversations is off in the remote access settings",
            ));
        }
        Ok(())
    }

    /// A hosted session was just made: it starts at `level`, or at the
    /// `newLevel` setting's without one (as far as the settings allow:
    /// Conversation comes down to Requests while relaying is off).
    pub(super) fn start_remote(&self, id: &str, level: Option<Level>) {
        let mut inner = self.lock();
        let slot = &inner.remote;
        if !slot.configured {
            return;
        }
        let mut level = level.unwrap_or(slot.settings.new_level);
        if level == Level::Conversation && !slot.settings.relay {
            level = Level::Requests;
        }
        if level == Level::Off {
            return;
        }
        let Some(agent) = inner
            .agents
            .get_mut(id)
            .filter(|a| a.hosted && a.intake.is_none())
        else {
            return;
        };
        agent.remote = true;
        agent.relay = level == Level::Conversation;
        let agent = agent.clone();
        self.save(&agent);
        self.publish(&mut inner);
    }

    /// `project.intake.remote`: puts a project's intake on the phone, or
    /// takes it off. It stays with the project, whichever conversation is
    /// current.
    pub fn set_intake_remote(&self, project: i64, on: bool) -> Result<bool, RpcError> {
        let mut inner = self.lock();
        if on {
            Self::check_level(&inner.remote, Level::Conversation)?;
        }
        if !inner.projects.iter().any(|p| p.id == project) {
            return Err(RpcError::not_found(format!("no project {project}")));
        }
        if inner.remote.intakes.contains(&project) != on {
            save_intake(&self.store.conn(), project, on).map_err(|e| {
                RpcError::internal(format!("cannot save the intake's remote setting: {e}"))
            })?;
            if on {
                inner.remote.intakes.insert(project);
            } else {
                inner.remote.intakes.remove(&project);
            }
            self.publish(&mut inner);
        }
        Ok(on)
    }

    /// A new connection reports the bridge's status: its token, for
    /// [`AgentService::remote_bridge_gone`] when it closes.
    pub fn remote_reporter(&self) -> u64 {
        let mut inner = self.lock();
        inner.remote.reporter += 1;
        inner.remote.reporter
    }

    /// The connection `reporter` closed: unless another has reported since,
    /// the bridge is gone, and the status says so.
    pub fn remote_bridge_gone(&self, reporter: u64) {
        let mut inner = self.lock();
        if inner.remote.reporter != reporter || inner.remote.status == Status::Off {
            return;
        }
        let slot = &mut inner.remote;
        slot.status = Status::Off;
        slot.detail = Some("The bridge stopped (strata-remote.service).".into());
        slot.link = None;
        slot.server = None;
        slot.others.clear();
        slot.since = now_ms();
        self.publish(&mut inner);
    }

    /// `agent.remote.status`: the bridge says how it is doing.
    #[cfg(test)]
    pub fn remote_status(
        &self,
        status: Status,
        detail: Option<&str>,
        link: Option<&str>,
    ) -> Result<(), RpcError> {
        self.remote_status_found(status, detail, link, Found::default())
    }

    /// `agent.remote.status`, with who else the bridge found in the server
    /// (set with `error`, kept through `connecting`, cleared by the rest).
    pub fn remote_status_found(
        &self,
        status: Status,
        detail: Option<&str>,
        link: Option<&str>,
        found: Found,
    ) -> Result<(), RpcError> {
        let mut inner = self.lock();
        if !inner.remote.enabled {
            return Err(RpcError::invalid_params("remote access is not installed"));
        }
        let detail = detail
            .map(|d| cut_text(d.lines().next().unwrap_or("").trim(), MAX_DETAIL_CHARS).0)
            .filter(|d| !d.is_empty());
        // Only Discord's own links: the shell opens it on a click.
        let link = link
            .filter(|l| l.starts_with("https://discord.com/") && l.len() <= 512)
            .filter(|l| !l.chars().any(|c| c.is_whitespace() || c.is_control()))
            .map(str::to_owned);
        let slot = &mut inner.remote;
        if slot.status != status {
            slot.since = now_ms();
        }
        slot.status = status;
        slot.detail = detail;
        slot.link = link;
        // A retry says `connecting` first: what was found stays until the
        // bridge says something else, so the list doesn't blink.
        if status == Status::Connecting {
            self.publish(&mut inner);
            return Ok(());
        }
        let server = found
            .server
            .filter(|_| status == Status::Error)
            .filter(|s| snowflake(&s.id))
            .map(|s| Server {
                id: s.id,
                name: name(&s.name),
            });
        slot.others = match &server {
            Some(_) => found
                .others
                .into_iter()
                .filter(|o| snowflake(&o.id))
                .take(MAX_OTHERS)
                .map(|o| Other {
                    name: name(&o.name),
                    ..o
                })
                .collect(),
            None => Vec::new(),
        };
        slot.server = server.filter(|_| !slot.others.is_empty());
        self.publish(&mut inner);
        Ok(())
    }

    /// `agent.remote.confirm`: the user saw who else is in the bot's
    /// server and lets setup go on with them there. `members` must be
    /// exactly whom the bridge last reported for `server`, so only what was
    /// shown can be confirmed. Anyone who joins later, or another server,
    /// is refused again.
    pub fn confirm_remote(&self, server: &str, members: &[String]) -> Result<(), RpcError> {
        let mut inner = self.lock();
        let slot = &inner.remote;
        if !slot.configured {
            return Err(RpcError::invalid_params("remote access is not set up"));
        }
        let shown = match &slot.server {
            Some(s) if s.id == server => &slot.others,
            _ => {
                return Err(RpcError::invalid_params(
                    "the bridge has not asked about that server: set it up again",
                ))
            }
        };
        let asked: std::collections::BTreeSet<&str> = members.iter().map(String::as_str).collect();
        let found: std::collections::BTreeSet<&str> = shown.iter().map(|o| o.id.as_str()).collect();
        if asked != found || asked.len() != members.len() {
            return Err(RpcError::invalid_params(
                "who is in the server changed: look again before confirming",
            ));
        }
        let confirmed = Confirmed {
            server: server.to_owned(),
            members: shown
                .iter()
                .map(|o| ConfirmedMember {
                    id: o.id.clone(),
                    name: o.name.clone(),
                    bot: o.bot,
                })
                .collect(),
        };
        save_confirmed(&self.store.conn(), Some(&confirmed))
            .map_err(|e| RpcError::internal(format!("cannot save who is confirmed: {e}")))?;
        let generation = slot.generation + 1;
        let settings = slot.settings;
        save_settings(&self.store.conn(), true, settings, generation)
            .map_err(|e| RpcError::internal(format!("cannot save the remote settings: {e}")))?;
        let slot = &mut inner.remote;
        slot.confirmed = Some(confirmed);
        // The bridge sets up again, with them.
        slot.generation = generation;
        slot.status = Status::Connecting;
        slot.detail = None;
        slot.link = None;
        slot.server = None;
        slot.others.clear();
        slot.since = now_ms();
        self.publish(&mut inner);
        Ok(())
    }
}
