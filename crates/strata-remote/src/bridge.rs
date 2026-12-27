//! The bridge: follows strata-core's parts, keeps one Discord channel per
//! remote session and one per project whose intake is on the phone, posts
//! each waiting request there as a card (at once while the session is
//! locked, after the desk delay otherwise), settles cards whose request is
//! gone, and turns clicks into answers.
//!
//! With the relay on (docs/proposals/phone-approvals.md, "Conversation
//! relay"), it also follows the conversations of agents at the
//! Conversation level and of intakes on the phone, and posts their prompts
//! and each turn's final reply (`relay`, `posts`); and, with typing on, it
//! takes what the owner types in a channel as a prompt for its agent.
//!
//! What to do is decided by [`plan`], from the state alone, so it is tested
//! without Discord. Clicks go through `click::check`.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use twilight_model::application::interaction::application_command::CommandOptionValue;
use twilight_model::application::interaction::modal::ModalInteractionComponent;
use twilight_model::application::interaction::{Interaction, InteractionData};
use twilight_model::channel::message::component::TextDisplay;
use twilight_model::channel::message::Component;
use twilight_model::id::marker::{ChannelMarker, MessageMarker};
use twilight_model::id::Id;

use crate::card::{self, Options};
use crate::click::{self, Action, Click, Verdict};
use crate::core::{Core, Update};
use crate::discord::{self, Discord, Incoming};
use crate::policy;
use crate::posts::{self, Proposal};
use crate::relay::{self, Item, Out, Turn};
use crate::request::{Full, Request};

/// The `agentRemote` part, as far as the bridge reads it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Remote {
    pub configured: bool,
    pub generation: i64,
    pub settings: Settings,
    pub locked: bool,
    /// How the last requests ended (strata-core's `requestClosed`
    /// outcomes), newest last.
    pub closed: Vec<Closed>,
    /// The projects whose intake is on the phone.
    pub intakes: Vec<i64>,
    /// Who the owner confirmed may stay in the server, and which server.
    pub confirmed: Option<ConfirmedPart>,
}

/// The `confirmed` of the `agentRemote` part. Ids are strings there.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfirmedPart {
    pub server: String,
    pub members: Vec<ConfirmedMember>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfirmedMember {
    pub id: String,
}

impl ConfirmedPart {
    /// As the member check takes it; `None` when the server's id is not one.
    pub fn parse(&self) -> Option<crate::members::Confirmed> {
        Some(crate::members::Confirmed {
            server: self.server.parse().ok()?,
            members: self
                .members
                .iter()
                .filter_map(|m| m.id.parse().ok())
                .collect(),
        })
    }
}

/// `agent.remote.status`'s `server` and `others`, from what setup found.
pub fn found_params(found: &discord::Found) -> (Value, Value) {
    let others: Vec<Value> = found
        .others
        .iter()
        .take(crate::members::MAX_LISTED)
        .map(|o| {
            json!({
                "id": o.id.to_string(),
                "name": o.name,
                "bot": o.bot,
                "admin": o.admin,
                "confirmed": o.confirmed,
            })
        })
        .collect();
    (
        json!({ "id": found.server.to_string(), "name": found.name }),
        Value::Array(others),
    )
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Closed {
    pub request_id: i64,
    pub outcome: String,
}

/// The settled line for a request that went while its card was up, from
/// how it ended. `None`: not known (it ended before strata-core said, or
/// too long ago).
pub fn ended(outcome: &str) -> Option<&'static str> {
    Some(match outcome {
        "allowed" => "allowed at the desk",
        "denied" => "denied at the desk",
        "answered" => "answered at the desk",
        "approved" => "plan approved at the desk",
        "keptPlanning" => "kept planning at the desk",
        "withdrawn" => "withdrawn: the agent stopped waiting",
        "stopped" => "stopped with the turn",
        "dropped" => "session ended",
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub allow_oversized: bool,
    pub free_text: bool,
    pub desk_delay_secs: u32,
    /// Conversations may be relayed.
    pub relay: bool,
    /// Relay only while nobody is at the desk.
    pub relay_away: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            allow_oversized: false,
            free_text: false,
            desk_delay_secs: 30,
            relay: false,
            relay_away: true,
        }
    }
}

/// One agent, as far as the bridge reads the `agents` part.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Agent {
    pub id: String,
    pub title: String,
    pub state: String,
    pub hosted: bool,
    pub remote: bool,
    /// At the Conversation level: its conversation is relayed too.
    pub relay: bool,
    pub intake: bool,
    pub ended: bool,
    pub since: i64,
    pub live: Option<Value>,
}

impl Agent {
    /// At a turn (or waiting on the user in one).
    pub fn busy(&self) -> bool {
        matches!(
            self.state.as_str(),
            "running" | "needs_permission" | "waiting_input"
        )
    }
}

/// A project's current intake conversation, as far as the bridge reads
/// the `intake` part.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Intake {
    pub project: i64,
    pub agent: String,
    pub proposal: Option<Proposal>,
    pub github_write: Option<Value>,
}

/// A project, as far as the bridge reads the `projects` part.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Project {
    pub id: i64,
    pub name: String,
}

/// How long to wait before setting Discord up again after it failed: the
/// keyring unlocked, the bot added to a server, Discord back.
const RETRY: Duration = Duration::from_secs(60);
/// The working line is edited at most this often.
const WORKING_EVERY: Duration = Duration::from_secs(15);
/// Messages typed within this long of each other are one prompt: Discord
/// splits a long paste.
const JOIN: Duration = Duration::from_secs(2);
/// A catch-up posts at most this many replies.
const CATCH_UP: usize = 3;
/// "Typing is off" is said at most this often in a channel.
const OFF_NOTE_EVERY: Duration = Duration::from_secs(3600);

/// What the bridge knows of strata-core's state.
#[derive(Debug, Clone, Default)]
pub struct World {
    /// The first snapshot has arrived: until then nothing is known.
    pub ready: bool,
    pub agents: Vec<Agent>,
    pub requests: Vec<Request>,
    pub remote: Remote,
    pub intakes: Vec<Intake>,
    pub projects: Vec<Project>,
}

fn list<T: for<'de> Deserialize<'de>>(value: &Value) -> Vec<T> {
    // One entry this build cannot read must not hide the rest.
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| serde_json::from_value(r.clone()).ok())
        .collect()
}

/// A channel's key, which is also its topic: a session's agent id, or
/// `intake:<project>`.
pub fn intake_key(project: i64) -> String {
    format!("intake:{project}")
}

pub fn intake_of(key: &str) -> Option<i64> {
    key.strip_prefix("intake:")?.parse().ok()
}

impl World {
    pub fn apply(&mut self, update: Update) {
        let mut set = |part: &str, value: Value| match part {
            "agents" => self.agents = serde_json::from_value(value).unwrap_or_default(),
            "agentRequests" => self.requests = list(&value),
            "agentRemote" => self.remote = serde_json::from_value(value).unwrap_or_default(),
            "intake" => self.intakes = list(&value),
            "projects" => self.projects = list(&value),
            _ => {}
        };
        match update {
            Update::All(parts) => {
                for (part, value) in parts {
                    set(&part, value);
                }
                self.ready = true;
            }
            Update::Part(part, value) => set(&part, value),
            Update::History(..) | Update::Message(..) | Update::Ended(..) => {}
        }
    }

    fn agent(&self, id: &str) -> Option<&Agent> {
        self.agents.iter().find(|a| a.id == id)
    }

    /// The sessions whose requests go to the phone.
    fn remote_agents(&self) -> impl Iterator<Item = &Agent> {
        self.agents
            .iter()
            .filter(|a| a.remote && a.hosted && !a.ended && !a.intake)
    }

    /// The projects whose intake has a channel: on the phone, with the
    /// relay on, and still a project.
    fn intake_projects(&self) -> impl Iterator<Item = &Project> {
        let on = self.remote.configured && self.remote.settings.relay;
        self.projects
            .iter()
            .filter(move |p| on && self.remote.intakes.contains(&p.id))
    }

    fn intake(&self, project: i64) -> Option<&Intake> {
        self.intakes.iter().find(|i| i.project == project)
    }

    /// The channels there should be: key, name, and whether it is an
    /// intake's.
    pub fn wanted(&self) -> Vec<(String, String, bool)> {
        let mut out: Vec<(String, String, bool)> = self
            .intake_projects()
            .map(|p| (intake_key(p.id), channel_name(&p.name), true))
            .collect();
        out.extend(
            self.remote_agents()
                .map(|a| (a.id.clone(), channel_name(&a.title), false)),
        );
        out
    }

    /// The channel an agent's requests and conversation go to.
    pub fn key_of(&self, agent: &str) -> Option<String> {
        if self.remote_agents().any(|a| a.id == agent) {
            return Some(agent.to_owned());
        }
        self.intake_projects()
            .find(|p| self.intake(p.id).is_some_and(|i| i.agent == agent))
            .map(|p| intake_key(p.id))
    }

    /// The agent a channel's key stands for now.
    pub fn agent_of(&self, key: &str) -> Option<String> {
        match intake_of(key) {
            Some(project) => self.intake(project).map(|i| i.agent.clone()),
            None => Some(key.to_owned()),
        }
    }

    /// The agents whose conversation is relayed, with their channel's key.
    pub fn relayed(&self) -> Vec<(String, String)> {
        if !self.remote.configured || !self.remote.settings.relay {
            return Vec::new();
        }
        let mut out: Vec<(String, String)> = self
            .remote_agents()
            .filter(|a| a.relay)
            .map(|a| (a.id.clone(), a.id.clone()))
            .collect();
        for p in self.intake_projects() {
            if let Some(i) = self.intake(p.id) {
                out.push((i.agent.clone(), intake_key(p.id)));
            }
        }
        out
    }

    /// The conversation may be posted now: relaying is not limited to
    /// while away, or nobody is at the desk.
    pub fn relay_now(&self) -> bool {
        !self.remote.settings.relay_away || self.remote.locked
    }
}

/// What to do now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Channels to make: key, name, and whether it is an intake's.
    pub open: Vec<(String, String, bool)>,
    /// Channels that go, by key.
    pub close: Vec<String>,
    /// Requests to post, oldest first.
    pub post: Vec<i64>,
    /// Posted requests that are gone.
    pub settle: Vec<i64>,
}

/// What to do, given the state, the channels and cards there are, and the
/// time (unix milliseconds).
pub fn plan(world: &World, channels: &HashSet<String>, posted: &HashSet<i64>, now: i64) -> Plan {
    let wanted = world.wanted();
    let keys: HashSet<&str> = wanted.iter().map(|(k, _, _)| k.as_str()).collect();
    let mut p = Plan::default();
    for w in &wanted {
        if !channels.contains(&w.0) {
            p.open.push(w.clone());
        }
    }
    let mut close: Vec<String> = channels
        .iter()
        .filter(|k| !keys.contains(k.as_str()))
        .cloned()
        .collect();
    close.sort();
    p.close = close;
    let delay = i64::from(world.remote.settings.desk_delay_secs) * 1000;
    // A design request is not posted: an agent opens a design only in plan
    // mode, and its plan's card stands for it (one card a round).
    let waiting: HashSet<i64> = world
        .requests
        .iter()
        .filter(|r| r.kind != "design" && world.key_of(&r.agent).is_some())
        .map(|r| r.id)
        .collect();
    for r in &world.requests {
        let due = world.remote.locked || now - r.asked_at >= delay;
        if waiting.contains(&r.id) && !posted.contains(&r.id) && due {
            p.post.push(r.id);
        }
    }
    let mut settle: Vec<i64> = posted
        .iter()
        .filter(|id| !waiting.contains(id))
        .copied()
        .collect();
    settle.sort();
    p.settle = settle;
    p
}

/// What to do with the channels a bridge before this one made.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Adopted {
    /// Kept: one per key still wanted, by the key its topic names.
    pub keep: Vec<(String, Id<ChannelMarker>)>,
    /// Deleted: the rest.
    pub delete: Vec<Id<ChannelMarker>>,
}

/// Which existing channels to keep and which to delete.
pub fn adopt(
    existing: &[(Id<ChannelMarker>, Option<String>)],
    wanted: &HashSet<String>,
) -> Adopted {
    let mut a = Adopted::default();
    for (channel, topic) in existing {
        match topic {
            Some(key) if wanted.contains(key) && !a.keep.iter().any(|(k, _)| k == key) => {
                a.keep.push((key.clone(), *channel));
            }
            _ => a.delete.push(*channel),
        }
    }
    a
}

/// A channel's name for a session's title or a project's name, as Discord
/// takes channel names (lowercase, dashes, up to 100 characters).
pub fn channel_name(title: &str) -> String {
    let mut name = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            name.push(c);
        } else if !name.ends_with('-') && !name.is_empty() {
            name.push('-');
        }
        if name.chars().count() >= 90 {
            break;
        }
    }
    let name = name.trim_end_matches('-').to_owned();
    if name.is_empty() {
        "agent".into()
    } else {
        name
    }
}

/// What to do with a message the owner typed in a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    /// Not for the agent: nothing happens (`//`, or nothing in it).
    Ignore,
    /// Not sent, and why (said in a quiet reply).
    Refuse(&'static str),
    /// Sent, with how many attachments were left out.
    Send(usize),
}

/// The rules for a typed message (docs/proposals/phone-approvals.md,
/// "Typing to an agent").
pub fn typed(content: &str, attachments: usize, free_text: bool) -> Typed {
    let text = content.trim();
    if text.starts_with("//") {
        return Typed::Ignore;
    }
    if text.is_empty() {
        return if attachments > 0 {
            Typed::Refuse("Not sent: attachments don't reach the agent from the phone.")
        } else {
            Typed::Ignore
        };
    }
    if !free_text {
        return Typed::Refuse(
            "Not sent: typing to agents from the phone is off (strata's remote access settings).",
        );
    }
    Typed::Send(attachments)
}

/// A card strata posted, and what settling it needs.
struct Card {
    request: Request,
    channel: Id<ChannelMarker>,
    message: Id<MessageMarker>,
    fingerprint: String,
    allows: bool,
    had_file: bool,
    /// Answered from the phone, and edited to its settled line already.
    /// Kept until strata-core's part says the request is gone, so the
    /// request is not posted again meanwhile; it takes no more clicks.
    settled: bool,
}

/// A proposal card in an intake channel.
struct ProposalCard {
    proposal: Proposal,
    channel: Id<ChannelMarker>,
    message: Id<MessageMarker>,
    fingerprint: String,
    starts: bool,
    had_file: bool,
    /// Started from the phone: it takes no more clicks.
    settled: bool,
}

/// A GitHub write's notice in an intake channel.
struct Notice {
    id: i64,
    channel: Id<ChannelMarker>,
    message: Id<MessageMarker>,
}

/// One agent's conversation, followed.
struct Relay {
    key: String,
    turn: Turn,
    /// Its history has come: items after it are new.
    ready: bool,
    /// The turn under way began with a prompt from the phone: it is
    /// relayed even while someone is at the desk.
    phone_turn: bool,
}

/// An agent's working line, where the poster keeps it.
#[derive(Default)]
struct Working {
    message: Option<(Id<ChannelMarker>, Id<MessageMarker>)>,
    edited: Option<tokio::time::Instant>,
}

/// A Discord call the poster makes, in order, away from the loop that
/// answers clicks (which Discord wants answered within 3 seconds).
type Job = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Messages the owner typed in a channel, joined into one prompt once no
/// more come for a moment.
struct Typing {
    channel: Id<ChannelMarker>,
    messages: Vec<Id<MessageMarker>>,
    text: Vec<String>,
    attachments: usize,
    due: tokio::time::Instant,
}

/// The bridge's running state.
pub struct Bridge {
    core: Core,
    world: World,
    discord: Option<Arc<Discord>>,
    /// The configuration `discord` was set up from.
    generation: i64,
    gateway: Option<JoinHandle<()>>,
    incoming_tx: mpsc::Sender<Incoming>,
    /// Channel key (an agent id, or `intake:<project>`) -> its channel.
    channels: HashMap<String, Id<ChannelMarker>>,
    cards: HashMap<i64, Card>,
    /// When to try setting Discord up again after it failed (a locked
    /// keyring, Discord down).
    retry_at: Option<tokio::time::Instant>,
    jobs: mpsc::UnboundedSender<Job>,
    /// Followed conversations, by agent.
    relays: HashMap<String, Relay>,
    /// Channel key -> the last item a posted reply covered.
    markers: HashMap<String, String>,
    working: Arc<Mutex<HashMap<String, Working>>>,
    /// Proposal cards and GitHub notices, by project.
    proposals: HashMap<i64, ProposalCard>,
    notices: HashMap<i64, Notice>,
    /// The intake agent last seen per project: a new one is a new
    /// conversation, and gets a divider.
    intake_agents: HashMap<i64, String>,
    /// By channel key.
    typing: HashMap<String, Typing>,
    /// Prompts sent from typed messages, by uuid, until the session takes
    /// them: the messages, to react on.
    sent: HashMap<String, (Id<ChannelMarker>, Vec<Id<MessageMarker>>)>,
    /// Every message sent as a prompt, to tell an edit of one.
    sent_messages: HashSet<Id<MessageMarker>>,
    /// When "typing is off" was last said, by channel key.
    off_noted: HashMap<String, tokio::time::Instant>,
    /// The session was locked at the last look: unlocked to locked is the
    /// desk left, which catches up.
    was_locked: bool,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

const SENT: &str = "📨";
const TAKEN: &str = "✅";
const REFUSED: &str = "❌";
const EDITED: &str = "⚠️";

impl Bridge {
    /// Runs until strata-core goes away.
    pub async fn run(core: Core, mut updates: mpsc::UnboundedReceiver<Update>) {
        let (incoming_tx, mut incoming) = mpsc::channel(64);
        let (jobs, mut queue) = mpsc::unbounded_channel::<Job>();
        let poster = tokio::spawn(async move {
            while let Some(job) = queue.recv().await {
                job.await;
            }
        });
        let mut bridge = Bridge {
            core,
            world: World::default(),
            discord: None,
            generation: -1,
            gateway: None,
            incoming_tx,
            channels: HashMap::new(),
            cards: HashMap::new(),
            retry_at: None,
            jobs,
            relays: HashMap::new(),
            markers: HashMap::new(),
            working: Arc::default(),
            proposals: HashMap::new(),
            notices: HashMap::new(),
            intake_agents: HashMap::new(),
            typing: HashMap::new(),
            sent: HashMap::new(),
            sent_messages: HashSet::new(),
            off_noted: HashMap::new(),
            was_locked: false,
        };
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                // Clicks first: Discord wants an answer within 3 seconds.
                biased;
                Some(incoming) = incoming.recv() => bridge.incoming(incoming).await,
                update = updates.recv() => match update {
                    Some(Update::History(agent, items)) => bridge.history(&agent, items).await,
                    Some(Update::Message(agent, item)) => bridge.message(&agent, item),
                    Some(Update::Ended(agent)) => {
                        bridge.relays.remove(&agent);
                    }
                    Some(update) => {
                        bridge.world.apply(update);
                        bridge.configure().await;
                        bridge.reconcile().await;
                    }
                    None => break,
                },
                _ = tick.tick() => {
                    bridge.configure().await;
                    bridge.reconcile().await;
                }
            }
        }
        if let Some(gateway) = bridge.gateway.take() {
            gateway.abort();
        }
        drop(bridge);
        let _ = poster.await;
    }

    async fn status(&self, status: &str, detail: Option<&str>, link: Option<&str>) {
        match status {
            "error" => tracing::warn!("{}", detail.unwrap_or("error")),
            _ => tracing::info!(
                "{status}{}",
                detail.map(|d| format!(": {d}")).unwrap_or_default()
            ),
        }
        let params = json!({ "status": status, "detail": detail, "link": link });
        if let Err(err) = self.core.call("agent.remote.status", params).await {
            tracing::warn!("cannot report the status: {err}");
        }
    }

    /// Queues a Discord call for the poster.
    fn job(&self, job: impl Future<Output = ()> + Send + 'static) {
        let _ = self.jobs.send(Box::pin(job));
    }

    /// Posts `message` in the channel of `key`, in order with the rest.
    fn post(&self, key: &str, message: posts::Message) {
        let (Some(discord), Some(&channel)) = (self.discord.clone(), self.channels.get(key)) else {
            return;
        };
        self.job(async move {
            if let Err(err) = discord.send(channel, &message, None).await {
                tracing::warn!("cannot post in a channel: {err}");
            }
        });
    }

    /// Sets Discord up again when the configuration changed, or tears it
    /// down when remote access was forgotten.
    async fn configure(&mut self) {
        if !self.world.ready {
            return;
        }
        let remote = self.world.remote.clone();
        let changed = remote.generation != self.generation;
        let retry = remote.configured
            && self.discord.is_none()
            && self
                .retry_at
                .is_some_and(|at| tokio::time::Instant::now() >= at);
        if !changed && !retry {
            return;
        }
        self.generation = remote.generation;
        self.retry_at = None;
        if let Some(gateway) = self.gateway.take() {
            gateway.abort();
        }
        let old = self.discord.take();
        self.channels.clear();
        self.cards.clear();
        self.proposals.clear();
        self.notices.clear();
        self.markers.clear();
        self.typing.clear();
        self.working.lock().unwrap().clear();
        for agent in std::mem::take(&mut self.relays).into_keys() {
            let _ = self
                .core
                .call("agent.messages.unsubscribe", json!({ "id": agent }))
                .await;
        }
        if !remote.configured {
            // Forgotten: the channels go, cards and all.
            if let Some(old) = old {
                for (channel, _) in old.channels().await.unwrap_or_default() {
                    let _ = old.delete_channel(channel).await;
                }
            }
            return;
        }
        self.status("connecting", None, None).await;
        let token = match crate::secret::token().await {
            Ok(token) => token,
            Err(err) => {
                // Read again with the next configure, or the next start.
                self.status("error", Some(&err), None).await;
                self.retry_at = Some(tokio::time::Instant::now() + RETRY);
                return;
            }
        };
        let confirmed = remote.confirmed.as_ref().and_then(ConfirmedPart::parse);
        let discord = match Discord::set_up(&token, confirmed.as_ref()).await {
            Ok(discord) => Arc::new(discord),
            Err(err) => {
                match &err.found {
                    Some(found) => {
                        let (server, others) = found_params(found);
                        tracing::warn!("{}", err.message);
                        let params = json!({
                            "status": "error",
                            "detail": err.message,
                            "link": err.link,
                            "server": server,
                            "others": others,
                        });
                        if let Err(e) = self.core.call("agent.remote.status", params).await {
                            tracing::warn!("cannot report the status: {e}");
                        }
                    }
                    None => {
                        self.status("error", Some(&err.message), err.link.as_deref())
                            .await
                    }
                }
                self.retry_at = Some(tokio::time::Instant::now() + RETRY);
                return;
            }
        };
        // The channels a bridge before this one made: a session (or an
        // intake) still on the phone keeps its channel and its history,
        // without the cards nobody tracks any more (what still waits is
        // posted again), and with the last reply it relayed, where a
        // catch-up starts. The rest go.
        if let Ok(existing) = discord.channels().await {
            let wanted: HashSet<String> =
                self.world.wanted().into_iter().map(|(k, _, _)| k).collect();
            let Adopted { keep, delete } = adopt(&existing, &wanted);
            for channel in delete {
                let _ = discord.delete_channel(channel).await;
            }
            for (key, channel) in keep {
                match discord.unsettled_cards(channel).await {
                    Ok(stale) => {
                        for message in stale {
                            let _ = discord.delete_message(channel, message).await;
                        }
                    }
                    Err(err) => tracing::warn!("cannot read the channel of {key}: {err}"),
                }
                if let Ok(Some(marker)) = discord.last_marker(channel).await {
                    self.markers.insert(key.clone(), marker);
                }
                self.channels.insert(key, channel);
            }
        }
        let out = self.incoming_tx.clone();
        let core = self.core.clone();
        let messages = remote.settings.free_text;
        let gateway_token = token.clone();
        self.gateway = Some(tokio::spawn(async move {
            if let Err(err) = discord::gateway(gateway_token, messages, out).await {
                let params = json!({ "status": "error", "detail": err });
                let _ = core.call("agent.remote.status", params).await;
            }
        }));
        if discord.no_reactions {
            let link = discord::install_link(discord.app.get());
            let detail = format!(
                "{}. It can't add reactions: add it again with the link to let it.",
                discord.summary
            );
            self.status("connected", Some(&detail), Some(&link)).await;
        } else {
            self.status("connected", Some(&discord.summary), None).await;
        }
        self.discord = Some(discord);
    }

    /// Brings Discord in line with the state.
    async fn reconcile(&mut self) {
        let Some(discord) = self.discord.clone() else {
            return;
        };
        let channels: HashSet<String> = self.channels.keys().cloned().collect();
        let posted: HashSet<i64> = self.cards.keys().copied().collect();
        let p = plan(&self.world, &channels, &posted, now_ms());

        for id in p.settle {
            let Some(card) = self.cards.remove(&id) else {
                continue;
            };
            if card.settled {
                // The phone answered it, and its line is up.
                continue;
            }
            let said = self
                .world
                .remote
                .closed
                .iter()
                .rev()
                .find(|c| c.request_id == id)
                .and_then(|c| ended(&c.outcome));
            let outcome = said.unwrap_or_else(|| {
                if self
                    .world
                    .agent(&card.request.agent)
                    .is_some_and(|a| !a.ended)
                {
                    "no longer waiting"
                } else {
                    "session ended"
                }
            });
            let line = card::settled(&card.request, outcome, now_ms());
            if let Err(err) = discord
                .settle(card.channel, card.message, card.had_file, &line)
                .await
            {
                tracing::warn!("cannot settle the card for request {id}: {err}");
            }
        }
        for key in p.close {
            if let Some(channel) = self.channels.remove(&key) {
                self.cards.retain(|_, c| c.channel != channel);
                self.proposals.retain(|_, c| c.channel != channel);
                self.notices.retain(|_, c| c.channel != channel);
                self.markers.remove(&key);
                if let Err(err) = discord.delete_channel(channel).await {
                    tracing::warn!("cannot delete the channel of {key}: {err}");
                }
            }
        }
        for (key, name, intake) in p.open {
            match discord.create_channel(&name, &key, intake).await {
                Ok(channel) => {
                    self.channels.insert(key, channel);
                }
                Err(err) => tracing::warn!("cannot make a channel for {key}: {err}"),
            }
        }
        for id in p.post {
            let Some(r) = self.world.requests.iter().find(|r| r.id == id).cloned() else {
                continue;
            };
            let Some(channel) = self
                .world
                .key_of(&r.agent)
                .and_then(|k| self.channels.get(&k).copied())
            else {
                continue;
            };
            let card = self.card_for(&r).await;
            match discord.post(channel, &card).await {
                Ok((message, fingerprint)) => {
                    self.cards.insert(
                        id,
                        Card {
                            request: r,
                            channel,
                            message,
                            fingerprint,
                            allows: card.allows,
                            had_file: card.file.is_some(),
                            settled: false,
                        },
                    );
                }
                Err(err) => tracing::warn!("cannot post request {id}: {err}"),
            }
        }
        self.follow().await;
        self.intakes(&discord).await;
        self.flush_typing().await;
    }

    async fn card_for(&self, r: &Request) -> card::Card {
        let settings = self.world.remote.settings;
        let opts = Options {
            free_text: settings.free_text,
        };
        if r.is_question() {
            return card::question(r, opts);
        }
        // The input in full, when the part's is cut short and it might go
        // whole in a file.
        let full = if r.truncated && settings.allow_oversized {
            let params = json!({ "id": r.agent, "toolUseId": r.tool_use_id });
            match self.core.call("agent.messages.full", params).await {
                Ok(v) => serde_json::from_value::<Full>(v).ok(),
                Err(_) => None,
            }
        } else {
            None
        };
        let allow = policy::allow(r, settings.allow_oversized, full.as_ref());
        card::permission(r, &allow, opts)
    }

    // ---- The relay ----

    /// Follows the conversations that are relayed, and only those; and
    /// catches up when the desk is left.
    async fn follow(&mut self) {
        let wanted = self.world.relayed();
        let gone: Vec<String> = self
            .relays
            .iter()
            .filter(|(agent, r)| !wanted.iter().any(|(a, k)| a == *agent && *k == r.key))
            .map(|(agent, _)| agent.clone())
            .collect();
        for agent in gone {
            self.relays.remove(&agent);
            self.end_working(&agent);
            let _ = self
                .core
                .call("agent.messages.unsubscribe", json!({ "id": agent }))
                .await;
        }
        for (agent, key) in wanted {
            if self.relays.contains_key(&agent) || !self.channels.contains_key(&key) {
                continue;
            }
            self.relays.insert(
                agent.clone(),
                Relay {
                    key,
                    turn: Turn::default(),
                    ready: false,
                    phone_turn: false,
                },
            );
            let params = json!({ "id": agent, "limit": 200 });
            if let Err(err) = self.core.call("agent.messages.subscribe", params).await {
                tracing::warn!("cannot follow {agent}'s conversation: {err}");
                self.relays.remove(&agent);
            }
        }
        // The desk left: catch up on the last reply of each.
        let locked = self.world.remote.locked;
        let left = locked && !self.was_locked;
        self.was_locked = locked;
        if left && self.world.remote.settings.relay_away {
            let agents: Vec<String> = self
                .relays
                .iter()
                .filter(|(_, r)| r.ready)
                .map(|(a, _)| a.clone())
                .collect();
            for agent in agents {
                let params = json!({ "id": agent, "limit": 200 });
                if let Ok(v) = self.core.call("agent.messages.get", params).await {
                    let items: Vec<Item> = list(&v["items"]);
                    self.catch_up(&agent, &items, 1);
                }
            }
        }
    }

    /// Who a reply is from, as its header says.
    fn who(&self, agent: &str, key: &str) -> String {
        if intake_of(key).is_some() {
            return "intake".into();
        }
        self.world
            .agent(agent)
            .map(|a| a.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "agent".into())
    }

    /// Posts the replies missed since the channel's last one, at most
    /// `cap`, with a line for the rest.
    fn catch_up(&mut self, agent: &str, items: &[Item], cap: usize) {
        let Some(key) = self.relays.get(agent).map(|r| r.key.clone()) else {
            return;
        };
        let busy = self.world.agent(agent).is_some_and(Agent::busy);
        let marker = self.markers.get(&key).cloned();
        let (finals, skipped) = relay::catch_up(items, marker.as_deref(), busy, cap);
        if skipped > 0 {
            let s = if skipped == 1 { "" } else { "s" };
            self.post(
                &key,
                posts::line(&format!("{skipped} earlier turn{s} happened at the desk")),
            );
        }
        let who = self.who(agent, &key);
        for f in finals {
            self.markers.insert(key.clone(), f.last.clone());
            self.post(&key, posts::reply(&who, &f));
        }
    }

    /// A followed conversation so far: on subscribing, or after falling
    /// behind.
    async fn history(&mut self, agent: &str, items: Vec<Value>) {
        if !self.relays.contains_key(agent) {
            return;
        }
        let items: Vec<Item> = items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect();
        if self.world.relay_now() {
            self.catch_up(agent, &items, CATCH_UP);
        }
        let busy = self.world.agent(agent).is_some_and(Agent::busy);
        if let Some(r) = self.relays.get_mut(agent) {
            r.turn = Turn::resume(&items, busy);
            r.ready = true;
        }
    }

    /// One new item of a followed conversation.
    fn message(&mut self, agent: &str, item: Value) {
        let Ok(item) = serde_json::from_value::<Item>(item) else {
            return;
        };
        let now = self.world.relay_now();
        let Some(r) = self.relays.get_mut(agent).filter(|r| r.ready) else {
            return;
        };
        let key = r.key.clone();
        let outs = r.turn.push(&item);
        for out in outs {
            let phone_turn = self.relays.get(agent).is_some_and(|r| r.phone_turn);
            match out {
                Out::Prompt(p) => {
                    if p.via_phone() {
                        if let Some(r) = self.relays.get_mut(agent) {
                            r.phone_turn = true;
                        }
                    }
                    match p.uuid.as_ref().and_then(|u| self.sent.remove(u)) {
                        // Typed in the channel: it is there already.
                        Some((channel, messages)) => {
                            self.react_all(channel, &messages, TAKEN, Some(SENT));
                        }
                        None if now || p.via_phone() => self.post(&key, posts::prompt(&p)),
                        None => {}
                    }
                }
                Out::Working {
                    tools,
                    now: tool,
                    since,
                } => {
                    if now || phone_turn {
                        let line = posts::working(&tools, &tool, since, item.at);
                        self.working_line(agent, &key, line);
                    }
                }
                Out::Final(f) => {
                    if let Some(r) = self.relays.get_mut(agent) {
                        r.phone_turn = false;
                    }
                    self.end_working(agent);
                    if now || phone_turn {
                        self.markers.insert(key.clone(), f.last.clone());
                        let who = self.who(agent, &key);
                        self.post(&key, posts::reply(&who, &f));
                    }
                }
            }
        }
    }

    /// Posts or edits `agent`'s working line, at most every
    /// [`WORKING_EVERY`].
    fn working_line(&self, agent: &str, key: &str, line: posts::Message) {
        let (Some(discord), Some(&channel)) = (self.discord.clone(), self.channels.get(key)) else {
            return;
        };
        let working = self.working.clone();
        let agent = agent.to_owned();
        self.job(async move {
            let (message, edited) = {
                let map = working.lock().unwrap();
                map.get(&agent)
                    .map(|w| (w.message, w.edited))
                    .unwrap_or((None, None))
            };
            let now = tokio::time::Instant::now();
            match message {
                Some((channel, message)) => {
                    if edited.is_some_and(|at| now - at < WORKING_EVERY) {
                        return;
                    }
                    if discord
                        .edit(channel, message, &line.components)
                        .await
                        .is_ok()
                    {
                        working.lock().unwrap().entry(agent).or_default().edited = Some(now);
                    }
                }
                None => match discord.send(channel, &line, None).await {
                    Ok(message) => {
                        let mut map = working.lock().unwrap();
                        let w = map.entry(agent).or_default();
                        w.message = Some((channel, message));
                        w.edited = Some(now);
                    }
                    Err(err) => tracing::warn!("cannot post the working line: {err}"),
                },
            }
        });
    }

    /// The turn ended: its working line goes.
    fn end_working(&self, agent: &str) {
        let Some(discord) = self.discord.clone() else {
            return;
        };
        let working = self.working.clone();
        let agent = agent.to_owned();
        self.job(async move {
            let gone = working.lock().unwrap().remove(&agent);
            if let Some((channel, message)) = gone.and_then(|w| w.message) {
                let _ = discord.delete_message(channel, message).await;
            }
        });
    }

    fn react_all(
        &self,
        channel: Id<ChannelMarker>,
        messages: &[Id<MessageMarker>],
        emoji: &'static str,
        instead_of: Option<&'static str>,
    ) {
        let Some(discord) = self.discord.clone() else {
            return;
        };
        let messages = messages.to_vec();
        self.job(async move {
            for message in messages {
                if let Some(old) = instead_of {
                    let _ = discord.unreact(channel, message, old).await;
                }
                if let Err(err) = discord.react(channel, message, emoji).await {
                    tracing::warn!("cannot react to a message: {err}");
                }
            }
        });
    }

    /// A quiet reply to one of the owner's messages.
    fn answer(&self, channel: Id<ChannelMarker>, to: Id<MessageMarker>, words: &str) {
        let Some(discord) = self.discord.clone() else {
            return;
        };
        let line = posts::line(words);
        self.job(async move {
            if let Err(err) = discord.send(channel, &line, Some(to)).await {
                tracing::warn!("cannot answer a message: {err}");
            }
        });
    }

    // ---- The intake channels ----

    /// Each intake channel: a divider for a new conversation, the
    /// proposal card, the GitHub notice.
    async fn intakes(&mut self, discord: &Arc<Discord>) {
        let now = self.world.relay_now();
        let projects: Vec<i64> = self.channels.keys().filter_map(|k| intake_of(k)).collect();
        for project in projects {
            let key = intake_key(project);
            let Some(&channel) = self.channels.get(&key) else {
                continue;
            };
            let intake = self.world.intake(project).cloned();
            // A new conversation.
            let agent = intake.as_ref().map(|i| i.agent.clone());
            match (self.intake_agents.get(&project), &agent) {
                (Some(old), Some(new)) if old != new => {
                    let started = self.proposals.get(&project).and_then(|c| {
                        self.world
                            .agents
                            .iter()
                            .any(|a| !a.intake && a.title == c.proposal.title)
                            .then(|| c.proposal.title.clone())
                    });
                    let words = match started {
                        Some(title) => format!(
                            "──── started a session: {} · new conversation ────",
                            card::escape(&title, 120)
                        ),
                        None => "──── new conversation ────".to_owned(),
                    };
                    self.post(&key, posts::line(&words));
                }
                _ => {}
            }
            if let Some(agent) = agent {
                self.intake_agents.insert(project, agent);
            }
            // The proposal card.
            let current = intake.as_ref().and_then(|i| i.proposal.clone());
            let stale = self.proposals.get(&project).is_some_and(|c| {
                current
                    .as_ref()
                    .is_none_or(|p| p.proposed_at != c.proposal.proposed_at)
            });
            if stale {
                let c = self.proposals.remove(&project).expect("there");
                if !c.settled {
                    let words = match &current {
                        Some(_) => "Proposal · replaced by a new one".to_owned(),
                        None if self
                            .world
                            .agents
                            .iter()
                            .any(|a| !a.intake && a.title == c.proposal.title) =>
                        {
                            format!(
                                "Proposal · started at the desk: {}",
                                card::escape(&c.proposal.title, 120)
                            )
                        }
                        None => "Proposal · closed at the desk".to_owned(),
                    };
                    let line = posts::settled(&words);
                    let _ = discord
                        .settle(c.channel, c.message, c.had_file, &line)
                        .await;
                }
            }
            if let Some(p) = current.filter(|_| now && !self.proposals.contains_key(&project)) {
                let start = posts::start_policy(&p, self.world.remote.settings.allow_oversized);
                let (message, starts) = posts::proposal(project, &p, &start);
                match discord.send_card(channel, &message).await {
                    Ok((id, fingerprint)) => {
                        self.proposals.insert(
                            project,
                            ProposalCard {
                                proposal: p,
                                channel,
                                message: id,
                                fingerprint,
                                starts,
                                had_file: message.file.is_some(),
                                settled: false,
                            },
                        );
                    }
                    Err(err) => tracing::warn!("cannot post the proposal: {err}"),
                }
            }
            // The GitHub notice.
            let write = intake.as_ref().and_then(|i| i.github_write.clone());
            let write_id = write.as_ref().and_then(|w| w["id"].as_i64());
            if let Some(n) = self.notices.get(&project) {
                if write_id != Some(n.id) {
                    let n = self.notices.remove(&project).expect("there");
                    let line = posts::settled("GitHub write · answered at the desk");
                    let _ = discord.settle(n.channel, n.message, false, &line).await;
                }
            }
            if let (Some(write), Some(id)) = (write, write_id) {
                if now && !self.notices.contains_key(&project) {
                    match discord
                        .send(channel, &posts::github(project, &write), None)
                        .await
                    {
                        Ok(message) => {
                            self.notices.insert(
                                project,
                                Notice {
                                    id,
                                    channel,
                                    message,
                                },
                            );
                        }
                        Err(err) => tracing::warn!("cannot post the GitHub notice: {err}"),
                    }
                }
            }
        }
    }

    // ---- What comes in from Discord ----

    async fn incoming(&mut self, incoming: Incoming) {
        match incoming {
            Incoming::Interaction(i) => self.interaction(*i).await,
            Incoming::Message(m) => self.typed(*m),
            Incoming::Edited(m) => {
                if m.edited_timestamp.is_some() && self.sent_messages.contains(&m.id) {
                    self.react_all(m.channel_id, &[m.id], EDITED, None);
                    self.answer(
                        m.channel_id,
                        m.id,
                        "Edits don't reach the agent: it has what you typed first.",
                    );
                }
            }
            Incoming::NoMessages => {
                let detail = "Turn on Message Content Intent in the Developer Portal (Bot tab): \
                              until then, messages typed on the phone don't reach agents.";
                self.status("error", Some(detail), None).await;
            }
        }
    }

    /// The key of the channel `channel`, if it is one of the bridge's.
    fn key_at(&self, channel: Id<ChannelMarker>) -> Option<String> {
        self.channels
            .iter()
            .find(|(_, id)| **id == channel)
            .map(|(key, _)| key.clone())
    }

    /// A message typed in the server: a prompt, if it is the owner's, in
    /// one of the bridge's channels, and typing is on.
    fn typed(&mut self, m: twilight_model::channel::Message) {
        let Some(discord) = self.discord.clone() else {
            return;
        };
        let owner = discord.owner;
        if m.author.bot
            || m.webhook_id.is_some()
            || m.author.id.get() != owner.user
            || m.guild_id.map(Id::get) != Some(owner.guild)
        {
            return;
        }
        let Some(key) = self.key_at(m.channel_id) else {
            return;
        };
        match typed(
            &m.content,
            m.attachments.len(),
            self.world.remote.settings.free_text,
        ) {
            Typed::Ignore => {}
            Typed::Refuse(why) => {
                let off = !self.world.remote.settings.free_text;
                let now = tokio::time::Instant::now();
                let recent = self
                    .off_noted
                    .get(&key)
                    .is_some_and(|at| now - *at < OFF_NOTE_EVERY);
                if !(off && recent) {
                    if off {
                        self.off_noted.insert(key, now);
                    }
                    self.answer(m.channel_id, m.id, why);
                }
            }
            Typed::Send(attachments) => {
                let due = tokio::time::Instant::now() + JOIN;
                let t = self.typing.entry(key).or_insert_with(|| Typing {
                    channel: m.channel_id,
                    messages: Vec::new(),
                    text: Vec::new(),
                    attachments: 0,
                    due,
                });
                t.messages.push(m.id);
                t.text.push(m.content.trim().to_owned());
                t.attachments += attachments;
                t.due = due;
            }
        }
    }

    /// Sends what was typed, once no more came for a moment.
    async fn flush_typing(&mut self) {
        let now = tokio::time::Instant::now();
        let due: Vec<String> = self
            .typing
            .iter()
            .filter(|(_, t)| t.due <= now)
            .map(|(k, _)| k.clone())
            .collect();
        for key in due {
            let Some(t) = self.typing.remove(&key) else {
                continue;
            };
            let last = *t.messages.last().expect("one at least");
            let text = t.text.join("\n\n");
            match self.send_prompt(&key, text).await {
                Ok(uuid) => {
                    self.sent_messages.extend(t.messages.iter().copied());
                    self.react_all(t.channel, &t.messages, SENT, None);
                    self.sent.insert(uuid, (t.channel, t.messages));
                    if t.attachments > 0 {
                        let s = if t.attachments == 1 { "" } else { "s" };
                        self.answer(
                            t.channel,
                            last,
                            &format!(
                                "+ {} attachment{s} not sent: text only from the phone.",
                                t.attachments
                            ),
                        );
                    }
                }
                Err(err) => {
                    self.react_all(t.channel, &t.messages, REFUSED, None);
                    self.answer(
                        t.channel,
                        last,
                        &format!("Not sent: {}", card::escape(&err, 300)),
                    );
                }
            }
        }
    }

    /// Sends `text` to the agent of channel `key`, from the phone; an
    /// intake with no conversation open gets one. Returns the prompt's
    /// uuid.
    async fn send_prompt(&self, key: &str, text: String) -> Result<String, String> {
        if !self.world.remote.settings.free_text {
            return Err("typing to agents from the phone is off".into());
        }
        // strata-core refuses commands too; checked here first so an
        // intake isn't opened for one.
        match text.trim_start().chars().next() {
            Some('/') => return Err("commands can't be sent from the phone".into()),
            Some('!') => return Err("shell commands can't be sent from the phone".into()),
            _ => {}
        }
        let agent = match (intake_of(key), self.world.agent_of(key)) {
            (_, Some(agent)) => agent,
            (Some(project), None) => {
                let opened = self
                    .core
                    .call("project.intake.open", json!({ "project": project }))
                    .await?;
                opened["agent"]
                    .as_str()
                    .ok_or("strata opened no conversation")?
                    .to_owned()
            }
            (None, None) => return Err("that session is gone".into()),
        };
        let sent = self
            .core
            .call(
                "agent.prompt",
                json!({ "id": agent, "prompt": text, "via": "phone" }),
            )
            .await?;
        Ok(sent["uuid"].as_str().unwrap_or_default().to_owned())
    }

    async fn interaction(&mut self, interaction: Interaction) {
        let Some(discord) = self.discord.clone() else {
            return;
        };
        let reply = |text: &str| {
            discord::ephemeral(vec![Component::TextDisplay(TextDisplay {
                content: text.into(),
                id: None,
            })])
        };
        let response = match &interaction.data {
            Some(InteractionData::MessageComponent(data)) => {
                self.click(&discord, &interaction, &data.custom_id, None)
                    .await
            }
            Some(InteractionData::ModalSubmit(data)) => {
                // `mr:7` and `mx:7` come from the buttons `r:7` and `x:7`.
                let custom_id = data.custom_id.strip_prefix('m').unwrap_or("").to_owned();
                let text = modal_text(&data.components);
                self.click(&discord, &interaction, &custom_id, Some(text))
                    .await
            }
            Some(InteractionData::ApplicationCommand(command)) => {
                let owner = discord.owner;
                let from_owner = interaction.guild_id.map(Id::get) == Some(owner.guild)
                    && interaction.author_id().map(Id::get) == Some(owner.user);
                let key = interaction.channel.as_ref().and_then(|c| self.key_at(c.id));
                match (from_owner, key, command.name.as_str()) {
                    (false, _, _) => Some(reply("Not yours to use.")),
                    (true, None, _) => Some(reply("Use it in one of this bot's session channels.")),
                    (true, Some(key), "status") => match self.world.agent_of(&key) {
                        Some(agent) => Some(discord::ephemeral(self.status_card(&agent))),
                        None => Some(reply("No conversation is open: type to start one.")),
                    },
                    (true, Some(key), "prompt") => {
                        let text = command.options.iter().find_map(|o| match &o.value {
                            CommandOptionValue::String(s) => Some(s.clone()),
                            _ => None,
                        });
                        Some(reply(&self.prompt(&key, text).await))
                    }
                    _ => Some(reply("Unknown command.")),
                }
            }
            _ => None,
        };
        if let Some(response) = response {
            if let Err(err) = discord.respond(&interaction, &response).await {
                tracing::warn!("cannot reply to a click: {err}");
            }
        }
    }

    /// A click on a card, or a modal opened from one (`text` is what was
    /// typed). Returns the reply.
    async fn click(
        &mut self,
        discord: &Discord,
        interaction: &Interaction,
        custom_id: &str,
        text: Option<String>,
    ) -> Option<twilight_model::http::interaction::InteractionResponse> {
        let reply = |text: &str| {
            discord::ephemeral(vec![Component::TextDisplay(TextDisplay {
                content: text.into(),
                id: None,
            })])
        };
        let owner = discord.owner;
        let from_owner = interaction.guild_id.map(Id::get) == Some(owner.guild)
            && interaction.author_id().map(Id::get) == Some(owner.user);
        // The relay's and the intake's buttons.
        if posts::marker_of(custom_id).is_some() || custom_id.starts_with("oi:") {
            if !from_owner {
                return Some(reply("Not yours to use."));
            }
            let key = interaction.channel.as_ref().and_then(|c| self.key_at(c.id));
            // An intake channel opens its project's intake; any other
            // channel its agent. agent.window.open takes exactly one.
            let params = match key.as_deref() {
                Some(k) => match intake_of(k) {
                    Some(project) => json!({ "project": project }),
                    None => json!({ "agent": self.world.agent_of(k) }),
                },
                None => json!({ "agent": null }),
            };
            return Some(match self.core.call("agent.window.open", params).await {
                Ok(_) => reply("Opened at your desk."),
                Err(err) => reply(&format!("Could not open it: {err}")),
            });
        }
        if let Some((project, proposed_at)) = posts::start_of(custom_id) {
            return Some(self.start(interaction, from_owner, project, proposed_at));
        }
        let message = interaction.message.as_ref()?;
        let attachments: Vec<u64> = message.attachments.iter().map(|a| a.id.get()).collect();
        let c = Click {
            guild: interaction.guild_id.map(Id::get),
            user: interaction.author_id().map(Id::get).unwrap_or(0),
            message: message.id.get(),
            fingerprint: card::fingerprint(&message.components, &attachments),
            custom_id: custom_id.to_owned(),
        };
        let free_text = self.world.remote.settings.free_text;
        let cards = &self.cards;
        let verdict = click::check(
            discord.owner,
            &c,
            |id| {
                cards
                    .get(&id)
                    .filter(|card| !card.settled)
                    .map(|card| click::Posted {
                        message: card.message.get(),
                        fingerprint: card.fingerprint.clone(),
                        allows: card.allows,
                    })
            },
            free_text,
        );
        let action = match verdict {
            Verdict::Refuse(why) => return Some(reply(why)),
            Verdict::Apply(action) => action,
        };
        let id = action.request();
        let card = self.cards.get(&id)?;
        let (params, outcome) = match (action, text) {
            (Action::Open(_), _) => {
                let params = json!({ "agent": card.request.agent });
                return Some(match self.core.call("agent.window.open", params).await {
                    Ok(_) => reply("Opened at your desk."),
                    Err(err) => reply(&format!("Could not open it: {err}")),
                });
            }
            // A button that types: the modal first.
            (Action::DenyWithReason(_), None) => {
                return Some(discord::modal(
                    format!("mr:{id}"),
                    "Deny",
                    "Why (sent to the agent)",
                ));
            }
            (Action::Other(_), None) => {
                return Some(discord::modal(
                    format!("mx:{id}"),
                    "Answer",
                    "Your answer (sent to the agent)",
                ));
            }
            (Action::Allow(_), _) => (
                json!({ "decision": "allow" }),
                "allowed from the phone".to_owned(),
            ),
            (Action::Deny(_), _) => (
                json!({ "decision": "deny" }),
                "denied from the phone".to_owned(),
            ),
            (Action::DenyWithReason(_), Some(reason)) => (
                json!({ "decision": "deny", "reason": reason }),
                "denied from the phone, with a reason".to_owned(),
            ),
            (Action::Pick(_, i), _) => {
                let label = card
                    .request
                    .questions
                    .first()
                    .and_then(|q| q.options.get(i))
                    .map(|o| o.label.clone())?;
                let outcome = format!("answered from the phone: {}", card::escape(&label, 100));
                (json!({ "text": label }), outcome)
            }
            (Action::Other(_), Some(answer)) => (
                json!({ "text": answer }),
                "answered from the phone, in your words".to_owned(),
            ),
        };
        let mut params = params;
        params["id"] = json!(id);
        params["via"] = json!("phone");
        match self.core.call("agent.request.answer", params).await {
            Ok(v) if v["answered"] == true => {
                let card = self.cards.get_mut(&id)?;
                card.settled = true;
                let line = card::settled(&card.request, &outcome, now_ms());
                let (channel, message) = (card.channel, card.message);
                if card.had_file {
                    // Deleted and posted again, without the file: after the
                    // reply, which Discord wants within 3 seconds.
                    if let Some(discord) = self.discord.clone() {
                        tokio::spawn(async move {
                            if let Err(err) = discord.settle(channel, message, true, &line).await {
                                tracing::warn!("cannot settle request {id}'s card: {err}");
                            }
                        });
                    }
                    Some(discord::deferred_update())
                } else {
                    Some(discord::update(line))
                }
            }
            Ok(_) => Some(reply("Already answered.")),
            Err(err) => Some(reply(&format!("strata refused it: {err}"))),
        }
    }

    /// Start on a proposal card. Checked as a click on a request card is:
    /// the owner's, on the card strata posted, as strata posted it, while
    /// the proposal is still the current one and the card offers Start.
    /// The session takes a while to make, so the click is acknowledged
    /// first and the card settled after.
    fn start(
        &mut self,
        interaction: &Interaction,
        from_owner: bool,
        project: i64,
        proposed_at: i64,
    ) -> twilight_model::http::interaction::InteractionResponse {
        let reply = |text: &str| {
            discord::ephemeral(vec![Component::TextDisplay(TextDisplay {
                content: text.into(),
                id: None,
            })])
        };
        if !from_owner {
            return reply("Not yours to start.");
        }
        let Some(message) = interaction.message.as_ref() else {
            return reply("That isn't the card strata posted.");
        };
        let attachments: Vec<u64> = message.attachments.iter().map(|a| a.id.get()).collect();
        let fingerprint = card::fingerprint(&message.components, &attachments);
        let current = self.world.intake(project).and_then(|i| i.proposal.clone());
        let Some(c) = self
            .proposals
            .get_mut(&project)
            .filter(|c| !c.settled && c.proposal.proposed_at == proposed_at)
        else {
            return reply("Already started, or no longer proposed.");
        };
        if c.message != message.id {
            return reply("That isn't the card strata posted for this proposal.");
        }
        if c.fingerprint != fingerprint {
            return reply("This card was changed after strata posted it. Start it at your desk.");
        }
        if !c.starts {
            return reply("This one can't be started from the phone.");
        }
        if current.as_ref() != Some(&c.proposal) {
            return reply("The proposal changed. Look at the new card.");
        }
        c.settled = true;
        let p = c.proposal.clone();
        let (channel, card_message, had_file) = (c.channel, c.message, c.had_file);
        let core = self.core.clone();
        let Some(discord) = self.discord.clone() else {
            return reply("Not connected.");
        };
        tokio::spawn(async move {
            let params = json!({
                "project": project, "title": p.title, "branch": p.branch, "brief": p.brief,
                "model": p.model, "mode": p.mode, "via": "phone", "proposedAt": p.proposed_at,
            });
            let words = match core.call("project.intake.start", params).await {
                Ok(_) => format!(
                    "Proposal · started from the phone: {} · <t:{}:t>",
                    card::escape(&p.title, 120),
                    now_ms() / 1000
                ),
                Err(err) => format!(
                    "Proposal · could not start: {} · open it at your desk",
                    card::escape(&err, 200)
                ),
            };
            let line = posts::settled(&words);
            if let Err(err) = discord.settle(channel, card_message, had_file, &line).await {
                tracing::warn!("cannot settle the proposal card: {err}");
            }
        });
        discord::deferred_update()
    }

    /// `/status`: what the channel's agent is doing, from strata's own
    /// state. Nothing goes to the agent.
    fn status_card(&self, agent: &str) -> Vec<Component> {
        let Some(a) = self.world.agent(agent) else {
            return vec![text("That session is gone.".into())];
        };
        let live = a.live.clone().unwrap_or(Value::Null);
        // The tool by name only: its input may be a command.
        let tool = live["tool"]
            .as_str()
            .map(|t| t.split(':').next().unwrap_or(t).trim().to_owned());
        let waiting = self
            .world
            .requests
            .iter()
            .filter(|r| r.agent == agent)
            .count();
        let queued = live["queued"].as_array().map_or(0, Vec::len);
        let mut lines = vec![format!(
            "### {}: {}\n-# since <t:{}:R>",
            card::escape(&a.title, 300),
            a.state.replace('_', " "),
            a.since / 1000
        )];
        if let Some(tool) = tool {
            lines.push(format!("Now: **{}**", card::escape(&tool, 100)));
        }
        if let Some(cost) = live["costUsd"].as_f64() {
            lines.push(format!("This turn: ${cost:.2}"));
        }
        lines.push(format!(
            "Waiting on you: **{waiting}** · Queued prompts: **{queued}**"
        ));
        vec![text(lines.join("\n"))]
    }

    /// `/prompt`: queues a prompt, if typing to agents is on.
    async fn prompt(&self, key: &str, text: Option<String>) -> String {
        let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
            return "Nothing to send.".into();
        };
        match self.send_prompt(key, text).await {
            Ok(_) => "Sent.".into(),
            Err(err) => format!("Not sent: {err}"),
        }
    }
}

fn text(content: String) -> Component {
    Component::TextDisplay(TextDisplay { content, id: None })
}

/// The text typed in a modal's one field.
fn modal_text(components: &[ModalInteractionComponent]) -> String {
    fn find(c: &ModalInteractionComponent) -> Option<String> {
        match c {
            ModalInteractionComponent::TextInput(t) => Some(t.value.clone()),
            ModalInteractionComponent::Label(l) => find(&l.component),
            ModalInteractionComponent::ActionRow(r) => r.components.iter().find_map(find),
            _ => None,
        }
    }
    components.iter().find_map(find).unwrap_or_default()
}

/// The parts in `state`, for tests.
#[cfg(test)]
fn parts(state: Value) -> serde_json::Map<String, Value> {
    state.as_object().cloned().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(locked: bool) -> World {
        let mut w = World::default();
        w.apply(Update::All(parts(json!({
            "agents": [
                {"id": "a", "title": "Fix the flaky test", "state": "running", "hosted": true, "remote": true},
                {"id": "b", "title": "Other", "state": "running", "hosted": true, "remote": false},
                {"id": "t", "title": "Terminal", "state": "running", "hosted": false, "remote": true}
            ],
            "agentRequests": [
                {"id": 1, "agent": "a", "agentName": "x", "toolUseId": "t1", "kind": "permission",
                 "tool": "Bash", "input": {"command": "ls"}, "summary": "Bash: ls", "target": "ls",
                 "askedAt": 1000},
                {"id": 2, "agent": "b", "agentName": "y", "toolUseId": "t2", "kind": "permission",
                 "tool": "Bash", "input": {"command": "ls"}, "summary": "Bash: ls", "target": "ls",
                 "askedAt": 1000},
                {"unreadable": true}
            ],
            "agentRemote": {"enabled": true, "configured": true, "generation": 3,
                            "settings": {"allowOversized": false, "freeText": false, "deskDelaySecs": 30},
                            "locked": locked}
        }))));
        w
    }

    #[test]
    fn who_was_confirmed_comes_from_the_part_with_string_ids() {
        let mut w = World::default();
        w.apply(Update::All(parts(json!({
            "agentRemote": {"configured": true,
                            "confirmed": {"server": "1234567890123456789",
                                          "members": [{"id": "987654321098765432", "name": "strata-desk", "bot": true},
                                                      {"id": "junk"}]}}
        }))));
        let c = w
            .remote
            .confirmed
            .as_ref()
            .and_then(ConfirmedPart::parse)
            .unwrap();
        assert_eq!(c.server, 1234567890123456789);
        assert_eq!(c.members.len(), 1);
        assert!(c.members.contains(&987654321098765432));
        // None confirmed: none.
        assert_eq!(world(false).remote.confirmed, None);

        let found = discord::Found {
            server: Id::new(1234567890123456789),
            name: "Mine".into(),
            others: vec![crate::members::Other {
                id: 987654321098765432,
                name: "strata-desk".into(),
                bot: true,
                admin: false,
                confirmed: true,
            }],
        };
        let (server, others) = found_params(&found);
        assert_eq!(server["id"], "1234567890123456789");
        assert_eq!(others[0]["id"], "987654321098765432");
        assert_eq!(others[0]["confirmed"], true);
    }

    #[test]
    fn reads_the_parts() {
        let w = world(false);
        assert_eq!(w.agents.len(), 3);
        assert_eq!(w.requests.len(), 2, "the unreadable one is skipped");
        assert_eq!(w.remote.generation, 3);
        assert!(w.ready);
        assert!(!World::default().ready);
        let mut w = w;
        w.apply(Update::Part("agentRequests".into(), json!([])));
        assert!(w.requests.is_empty());
        assert_eq!(w.agents.len(), 3);
    }

    #[test]
    fn remote_hosted_agents_get_a_channel_and_their_requests_wait_for_the_desk() {
        let none = HashSet::new();
        let p = plan(&world(false), &none, &HashSet::new(), 1000 + 29_999);
        assert_eq!(
            p.open,
            [("a".to_owned(), "fix-the-flaky-test".to_owned(), false)]
        );
        assert!(p.post.is_empty(), "still within the desk delay");
        let p = plan(&world(false), &none, &HashSet::new(), 1000 + 30_000);
        assert_eq!(p.post, [1]);
        // Locked: at once.
        let p = plan(&world(true), &none, &HashSet::new(), 1000);
        assert_eq!(p.post, [1]);
    }

    #[test]
    fn a_design_request_is_left_to_its_plans_card() {
        let mut w = world(true);
        let mut design = w.requests[0].clone();
        design.id = 3;
        design.kind = "design".into();
        design.tool = "mcp__strata__design_open".into();
        w.requests.push(design);
        let p = plan(&w, &HashSet::new(), &HashSet::new(), 2000);
        assert_eq!(p.post, [1]);
        // One posted by a bridge before this one settles.
        let p = plan(&w, &["a".to_owned()].into(), &[1, 3].into(), 2000);
        assert_eq!(p.settle, [3]);
    }

    #[test]
    fn gone_requests_settle_and_gone_agents_lose_their_channel() {
        let mut w = world(true);
        let channels: HashSet<String> = ["a".to_owned(), "b".to_owned()].into();
        let posted: HashSet<i64> = [1, 9].into();
        let p = plan(&w, &channels, &posted, 2000);
        assert_eq!(p.close, ["b"]);
        assert_eq!(p.settle, [9]);
        assert!(p.post.is_empty());
        // Remote switched off: the channel goes, and its card settles.
        w.agents[0].remote = false;
        let p = plan(&w, &channels, &posted, 2000);
        assert_eq!(p.close, ["a", "b"]);
        assert_eq!(p.settle, [1, 9]);
    }

    #[test]
    fn a_card_answered_from_the_phone_is_not_posted_again_while_the_request_lingers() {
        // The click settled request 1's card, but strata-core's part still
        // lists the request until its update arrives: nothing to post, and
        // nothing to settle (the card stays until the request is gone).
        let channels: HashSet<String> = ["a".to_owned()].into();
        let p = plan(&world(true), &channels, &[1].into(), 2000);
        assert_eq!(p, Plan::default());
    }

    #[test]
    fn a_restart_keeps_the_channels_of_sessions_still_remote() {
        let id = |n: u64| Id::<ChannelMarker>::new(n);
        let existing = vec![
            (id(1), Some("a".to_owned())),
            (id(2), Some("gone".to_owned())),
            (id(3), None),
            (id(4), Some("a".to_owned())),
            (id(5), Some("b".to_owned())),
        ];
        let remote: HashSet<String> = ["a".to_owned(), "b".to_owned()].into();
        let a = adopt(&existing, &remote);
        assert_eq!(a.keep, [("a".to_owned(), id(1)), ("b".to_owned(), id(5))]);
        // Another session's, a stray, and a second one for the same session.
        assert_eq!(a.delete, [id(2), id(3), id(4)]);
    }

    #[test]
    fn how_a_request_ended_reads_on_its_card() {
        let mut w = world(false);
        w.apply(Update::Part(
            "agentRemote".into(),
            json!({"configured": true, "closed": [
                {"requestId": 1, "outcome": "stopped", "via": null},
                {"requestId": 2, "outcome": "allowed", "via": "phone"}
            ]}),
        ));
        assert_eq!(w.remote.closed[0].outcome, "stopped");
        assert_eq!(ended("stopped"), Some("stopped with the turn"));
        assert_eq!(ended("denied"), Some("denied at the desk"));
        assert_eq!(ended("dropped"), Some("session ended"));
        assert_eq!(ended("opened"), None);
    }

    #[test]
    fn channel_names() {
        assert_eq!(channel_name("Fix the flaky test!"), "fix-the-flaky-test");
        assert_eq!(
            channel_name("Phone approvals (#260)"),
            "phone-approvals-260"
        );
        assert_eq!(channel_name("—"), "agent");
        assert!(channel_name(&"x".repeat(300)).len() <= 90);
    }

    fn relayed_world(relay: bool) -> World {
        let mut w = world(true);
        w.apply(Update::Part(
            "agents".into(),
            json!([
                {"id": "a", "title": "Fix the flaky test", "state": "running", "hosted": true,
                 "remote": true, "relay": true},
                {"id": "b", "title": "Requests only", "state": "idle", "hosted": true, "remote": true},
                {"id": "i", "title": "", "state": "idle", "hosted": true, "remote": false, "intake": true}
            ]),
        ));
        w.apply(Update::Part(
            "intake".into(),
            json!([{"project": 1, "agent": "i", "proposal": null, "githubWrite": null},
                   {"project": 2, "agent": "j"}]),
        ));
        w.apply(Update::Part(
            "projects".into(),
            json!([{"id": 1, "name": "strata"}, {"id": 2, "name": "stewos"}]),
        ));
        w.apply(Update::Part(
            "agentRemote".into(),
            json!({"configured": true, "generation": 3, "locked": false, "intakes": [1],
                   "settings": {"freeText": true, "deskDelaySecs": 30, "relay": relay, "relayAway": true}}),
        ));
        w
    }

    #[test]
    fn intakes_on_the_phone_get_a_channel_by_project() {
        let w = relayed_world(true);
        let keys: Vec<(String, String, bool)> = w.wanted();
        assert_eq!(
            keys,
            [
                ("intake:1".to_owned(), "strata".to_owned(), true),
                ("a".to_owned(), "fix-the-flaky-test".to_owned(), false),
                ("b".to_owned(), "requests-only".to_owned(), false),
            ]
        );
        // The intake's requests go to its project's channel.
        assert_eq!(w.key_of("i").as_deref(), Some("intake:1"));
        assert_eq!(w.key_of("j"), None, "project 2 is not on the phone");
        assert_eq!(w.agent_of("intake:1").as_deref(), Some("i"));
        assert_eq!(intake_of("intake:1"), Some(1));
        assert_eq!(intake_of("claude-code:1"), None);
        // Relaying off: no intake channel, and nothing is followed.
        let off = relayed_world(false);
        assert!(off.wanted().iter().all(|(_, _, intake)| !intake));
        assert!(off.relayed().is_empty());
    }

    #[test]
    fn only_the_conversation_level_and_intakes_are_followed() {
        let w = relayed_world(true);
        assert_eq!(
            w.relayed(),
            [
                ("a".to_owned(), "a".to_owned()),
                ("i".to_owned(), "intake:1".to_owned())
            ]
        );
        // Relayed only while away, unless set to always.
        assert!(!w.relay_now());
        let mut locked = w.clone();
        locked.remote.locked = true;
        assert!(locked.relay_now());
        let mut always = w;
        always.remote.settings.relay_away = false;
        assert!(always.relay_now());
    }

    #[test]
    fn what_is_typed_and_what_is_sent() {
        assert_eq!(typed("look at the tests", 0, true), Typed::Send(0));
        assert_eq!(typed("and this", 2, true), Typed::Send(2));
        assert_eq!(typed("// note to self", 0, true), Typed::Ignore);
        assert_eq!(typed("  ", 0, true), Typed::Ignore);
        assert!(matches!(typed("", 1, true), Typed::Refuse(_)));
        assert!(matches!(typed("hi", 0, false), Typed::Refuse(_)));
    }
}
