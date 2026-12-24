//! The bridge: follows strata-core's parts, keeps one Discord channel per
//! remote session, posts each waiting request there as a card (at once
//! while the session is locked, after the desk delay otherwise), settles
//! cards whose request is gone, and turns clicks into answers.
//!
//! What to do is decided by [`plan`], from the state alone, so it is tested
//! without Discord. Clicks go through `click::check`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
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
use crate::discord::{self, Discord};
use crate::policy;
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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            allow_oversized: false,
            free_text: false,
            desk_delay_secs: 30,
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
    pub ended: bool,
    pub since: i64,
    pub live: Option<Value>,
}

/// How long to wait before setting Discord up again after it failed: the
/// keyring unlocked, the bot added to a server, Discord back.
const RETRY: Duration = Duration::from_secs(60);

/// What the bridge knows of strata-core's state.
#[derive(Debug, Clone, Default)]
pub struct World {
    /// The first snapshot has arrived: until then nothing is known.
    pub ready: bool,
    pub agents: Vec<Agent>,
    pub requests: Vec<Request>,
    pub remote: Remote,
}

impl World {
    pub fn apply(&mut self, update: Update) {
        let mut set = |part: &str, value: Value| match part {
            "agents" => self.agents = serde_json::from_value(value).unwrap_or_default(),
            "agentRequests" => {
                // One request this build cannot read must not hide the rest.
                self.requests = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|r| serde_json::from_value(r.clone()).ok())
                    .collect();
            }
            "agentRemote" => self.remote = serde_json::from_value(value).unwrap_or_default(),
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
        }
    }

    fn agent(&self, id: &str) -> Option<&Agent> {
        self.agents.iter().find(|a| a.id == id)
    }

    /// The agents whose requests go to the phone.
    fn remote_agents(&self) -> impl Iterator<Item = &Agent> {
        self.agents
            .iter()
            .filter(|a| a.remote && a.hosted && !a.ended)
    }
}

/// What to do now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Agents that need a channel.
    pub open: Vec<String>,
    /// Agents whose channel goes.
    pub close: Vec<String>,
    /// Requests to post, oldest first.
    pub post: Vec<i64>,
    /// Posted requests that are gone.
    pub settle: Vec<i64>,
}

/// What to do, given the state, the channels and cards there are, and the
/// time (unix milliseconds).
pub fn plan(world: &World, channels: &HashSet<String>, posted: &HashSet<i64>, now: i64) -> Plan {
    let remote: HashSet<&str> = world.remote_agents().map(|a| a.id.as_str()).collect();
    let mut p = Plan::default();
    for agent in world.remote_agents() {
        if !channels.contains(&agent.id) {
            p.open.push(agent.id.clone());
        }
    }
    let mut close: Vec<String> = channels
        .iter()
        .filter(|a| !remote.contains(a.as_str()))
        .cloned()
        .collect();
    close.sort();
    p.close = close;
    let delay = i64::from(world.remote.settings.desk_delay_secs) * 1000;
    for r in &world.requests {
        let due = world.remote.locked || now - r.asked_at >= delay;
        if remote.contains(r.agent.as_str()) && !posted.contains(&r.id) && due {
            p.post.push(r.id);
        }
    }
    let waiting: HashSet<i64> = world
        .requests
        .iter()
        .filter(|r| remote.contains(r.agent.as_str()))
        .map(|r| r.id)
        .collect();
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
    /// Kept: one per agent still remote, by the agent its topic names.
    pub keep: Vec<(String, Id<ChannelMarker>)>,
    /// Deleted: the rest.
    pub delete: Vec<Id<ChannelMarker>>,
}

/// Which existing channels to keep and which to delete.
pub fn adopt(
    existing: &[(Id<ChannelMarker>, Option<String>)],
    remote: &HashSet<String>,
) -> Adopted {
    let mut a = Adopted::default();
    for (channel, topic) in existing {
        match topic {
            Some(agent) if remote.contains(agent) && !a.keep.iter().any(|(k, _)| k == agent) => {
                a.keep.push((agent.clone(), *channel));
            }
            _ => a.delete.push(*channel),
        }
    }
    a
}

/// A channel's name for an agent: its title, as Discord takes channel
/// names (lowercase, dashes, up to 100 characters).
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

/// The bridge's running state.
pub struct Bridge {
    core: Core,
    world: World,
    discord: Option<Arc<Discord>>,
    /// The configuration `discord` was set up from.
    generation: i64,
    gateway: Option<JoinHandle<()>>,
    interactions_tx: mpsc::Sender<Interaction>,
    /// Agent id -> its channel.
    channels: HashMap<String, Id<ChannelMarker>>,
    cards: HashMap<i64, Card>,
    /// When to try setting Discord up again after it failed (a locked
    /// keyring, Discord down).
    retry_at: Option<tokio::time::Instant>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Bridge {
    /// Runs until strata-core goes away.
    pub async fn run(core: Core, mut updates: mpsc::Receiver<Update>) {
        let (interactions_tx, mut interactions) = mpsc::channel(64);
        let mut bridge = Bridge {
            core,
            world: World::default(),
            discord: None,
            generation: -1,
            gateway: None,
            interactions_tx,
            channels: HashMap::new(),
            cards: HashMap::new(),
            retry_at: None,
        };
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                // Clicks first: Discord wants an answer within 3 seconds.
                biased;
                Some(interaction) = interactions.recv() => bridge.interaction(interaction).await,
                update = updates.recv() => match update {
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
        let discord = match Discord::set_up(&token).await {
            Ok(discord) => Arc::new(discord),
            Err(err) => {
                self.status("error", Some(&err.message), err.link.as_deref())
                    .await;
                self.retry_at = Some(tokio::time::Instant::now() + RETRY);
                return;
            }
        };
        // The channels a bridge before this one made: a session that is
        // still remote keeps its channel and its history, without the cards
        // nobody tracks any more (what still waits is posted again).
        // Channels of sessions that are gone or not remote go.
        if let Ok(existing) = discord.channels().await {
            let remote: HashSet<String> =
                self.world.remote_agents().map(|a| a.id.clone()).collect();
            let Adopted { keep, delete } = adopt(&existing, &remote);
            for channel in delete {
                let _ = discord.delete_channel(channel).await;
            }
            for (agent, channel) in keep {
                match discord.unsettled_cards(channel).await {
                    Ok(stale) => {
                        for message in stale {
                            let _ = discord.delete_message(channel, message).await;
                        }
                    }
                    Err(err) => tracing::warn!("cannot read the channel of {agent}: {err}"),
                }
                self.channels.insert(agent, channel);
            }
        }
        let out = self.interactions_tx.clone();
        let core = self.core.clone();
        self.gateway = Some(tokio::spawn(async move {
            if let Err(err) = discord::gateway(token, out).await {
                let params = json!({ "status": "error", "detail": err });
                let _ = core.call("agent.remote.status", params).await;
            }
        }));
        self.status("connected", Some(&discord.summary), None).await;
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
        for agent in p.close {
            if let Some(channel) = self.channels.remove(&agent) {
                self.cards.retain(|_, c| c.channel != channel);
                if let Err(err) = discord.delete_channel(channel).await {
                    tracing::warn!("cannot delete the channel of {agent}: {err}");
                }
            }
        }
        for agent in p.open {
            let title = self
                .world
                .agent(&agent)
                .map(|a| a.title.clone())
                .unwrap_or_default();
            match discord.create_channel(&channel_name(&title), &agent).await {
                Ok(channel) => {
                    self.channels.insert(agent, channel);
                }
                Err(err) => tracing::warn!("cannot make a channel for {agent}: {err}"),
            }
        }
        for id in p.post {
            let Some(r) = self.world.requests.iter().find(|r| r.id == id).cloned() else {
                continue;
            };
            let Some(&channel) = self.channels.get(&r.agent) else {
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
                let agent = interaction.channel.as_ref().and_then(|c| {
                    self.channels
                        .iter()
                        .find(|(_, id)| **id == c.id)
                        .map(|(agent, _)| agent.clone())
                });
                match (from_owner, agent, command.name.as_str()) {
                    (false, _, _) => Some(reply("Not yours to use.")),
                    (true, None, _) => Some(reply("Use it in a session's channel.")),
                    (true, Some(agent), "status") => {
                        Some(discord::ephemeral(self.status_card(&agent)))
                    }
                    (true, Some(agent), "prompt") => {
                        let text = command.options.iter().find_map(|o| match &o.value {
                            CommandOptionValue::String(s) => Some(s.clone()),
                            _ => None,
                        });
                        Some(reply(&self.prompt(&agent, text).await))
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
    async fn prompt(&self, agent: &str, text: Option<String>) -> String {
        if !self.world.remote.settings.free_text {
            return "Typing to agents from the phone is off.".into();
        }
        let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
            return "Nothing to send.".into();
        };
        match self
            .core
            .call("agent.prompt", json!({ "id": agent, "prompt": text }))
            .await
        {
            Ok(_) => "Sent.".into(),
            Err(err) => format!("strata refused it: {err}"),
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
        assert_eq!(p.open, ["a"]);
        assert!(p.post.is_empty(), "still within the desk delay");
        let p = plan(&world(false), &none, &HashSet::new(), 1000 + 30_000);
        assert_eq!(p.post, [1]);
        // Locked: at once.
        let p = plan(&world(true), &none, &HashSet::new(), 1000);
        assert_eq!(p.post, [1]);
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
}
