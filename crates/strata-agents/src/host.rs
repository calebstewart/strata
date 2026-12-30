//! Agents strata runs itself, through the agent host.
//!
//! The host is one process (the Agent SDK sidecar, `sidecar/`) that runs
//! every hosted Claude Code session. It connects to strata-core's socket like
//! any client and calls `agent.host.attach`; from then on strata-core sends
//! it requests down the same connection (`agent.host.spawn`, `.prompt`,
//! `.interrupt`, `.stop`, `.answer`) and it reports back with
//! `agent.host.message` (each SDK message, mapped onto the state machine by
//! [`super::sdk`]), `agent.host.closed`, and `agent.host.request` and
//! `.withdraw` for what a session asks the user ([`super::requests`]).
//! docs/protocol.md has the methods.
//!
//! A hosted agent's id is `claude-code:<session>`, the same id its hooks
//! would give it: Claude Code's hooks still run inside hosted sessions (the
//! user's settings install them), and the service ignores them for a hosted
//! agent, so no turn is counted twice. A hand-off to a terminal
//! ([`AgentService::hand_off`]) stops the session and clears `hosted`, and
//! the hooks take over the same agent.
//!
//! Restarts. Hosted agents are stored like the others, with `hosted` set;
//! whether a session is open in the host (`loaded`) is not, because the host
//! says so itself when it attaches:
//!
//! - **strata-core restarts**: the host keeps running its sessions and
//!   reconnects. Its attach lists each open session, whether a turn is
//!   running, the last turn's result and the requests it waits on, so the
//!   agents catch up on what they did meanwhile.
//! - **The host restarts**: its sessions died with it (systemd stops the
//!   whole unit). It attaches with none; an agent that was mid-turn fails,
//!   the others stay as they were, and the next prompt resumes the session
//!   from its transcript.
//! - **No host comes back**: after [`HOST_GRACE_MS`] without one, agents
//!   still mid-turn fail (`sweep`).
//! - A session the host reports that strata does not know (forgotten while
//!   the host was away) is stopped, so nothing runs that nobody can see.
//!
//! Each hosted agent works in a git worktree of its own ([`super::worktree`]):
//! `agent.spawn` creates it, `agent.discard` removes it with its branch.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};

use super::adapter::util::one_line;
use super::attachment::{Sent, Staged};
use super::brief;
use super::claude_code::DETAIL_MAX;
use super::commands::Command;
use super::limits::{self, MAX_RESUME_RETRIES, RESUME_DELAY_MS, RESUME_PROMPT};
use super::link;
use super::live::{HostQueued, RunningTask};
use super::machine::{Activity, Agent, AgentState, Limit};
use super::model::{Start, PLAN};
use super::requests::{Delivery, HostRequest};
use super::worktree::{self, Worktree};
use super::{now_ms, sdk, store, work, AgentService, EventResult, Inner, Transition, MAX_AGENTS};
use strata_base::rpc::{HandlerFuture, Peer};

/// How long [`AgentService::sync_checkout`] goes by a failed fetch of a
/// repository before trying again, so a spawn without network does not
/// wait [`worktree::FETCH_TIMEOUT`] each time.
pub const FETCH_RETRY: Duration = Duration::from_secs(30);

/// The adapter whose CLI the host runs. Hosted agents share its ids and its
/// label.
pub const HOSTED_ADAPTER: &str = "claude-code";
/// How long agents mid-turn wait for a host before they fail.
pub const HOST_GRACE_MS: i64 = 30_000;
/// How long a request to the host may take. Starting a session runs Claude
/// Code, which can take a while; the SDK itself gives up after 60 seconds.
pub const HOST_CALL_TIMEOUT: Duration = Duration::from_secs(90);
/// Longest prompt accepted, in bytes.
const MAX_PROMPT_LEN: usize = 256 * 1024;

/// The connection to the host: a seam so the service can be tested without
/// a socket or a sidecar.
pub trait HostConnection: Send + Sync {
    /// Sends one request to the host and waits for its answer.
    fn call(&self, method: &'static str, params: Value) -> HandlerFuture;

    /// Whether the host is the client on the connection `peer`.
    fn is_peer(&self, _peer: &Arc<Peer>) -> bool {
        false
    }
}

/// Opens a terminal for a hand-off: a seam so tests open none.
pub trait TerminalOpener: Send + Sync {
    /// Opens a terminal in `cwd` running `command`, on `project`'s
    /// workspace if it has one.
    fn open(
        &self,
        project: Option<i64>,
        cwd: PathBuf,
        command: Vec<String>,
    ) -> Pin<Box<dyn Future<Output = Result<(), RpcError>> + Send>>;
}

/// What `agent.handOff` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HandedOff {
    pub agent: String,
    /// The directory the terminal opened in (the agent's worktree).
    pub cwd: String,
    /// What runs in it: `claude --resume <session>`.
    pub command: Vec<String>,
}

/// The host on the other end of a socket connection.
pub struct PeerHost(pub Arc<Peer>);

impl HostConnection for PeerHost {
    fn call(&self, method: &'static str, params: Value) -> HandlerFuture {
        let peer = self.0.clone();
        Box::pin(async move { peer.request(method, params).await })
    }

    fn is_peer(&self, peer: &Arc<Peer>) -> bool {
        Arc::ptr_eq(&self.0, peer)
    }
}

/// Which host is attached.
pub(super) struct HostSlot {
    conn: Option<Arc<dyn HostConnection>>,
    /// Bumped on every attach, so a connection that closes late cannot
    /// detach its successor.
    generation: u64,
    /// When the last host went away (or the daemon started without one).
    detached_since: Option<i64>,
    /// What the attached host says it can do (`ATTACHMENTS_FEATURE`).
    features: Vec<String>,
}

impl HostSlot {
    pub(super) fn detached(now: i64) -> Self {
        Self {
            conn: None,
            generation: 0,
            detached_since: Some(now),
            features: Vec::new(),
        }
    }
}

/// One session the host has open, as `agent.host.attach` reports it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostedSession {
    pub session: String,
    /// A turn is running.
    #[serde(default)]
    pub busy: bool,
    /// The last turn's `result` message, if a turn has finished.
    #[serde(default)]
    pub last_result: Option<Value>,
    /// The permission requests and questions it waits on.
    #[serde(default)]
    pub requests: Vec<HostRequest>,
    /// Its slash commands ([`super::commands`]).
    #[serde(default)]
    pub commands: Option<Vec<Command>>,
    /// Its background tasks and sub-agents still running, which can outlive
    /// a turn ([`super::live`]). `None` from a host older than the field,
    /// which cannot say: what strata-core knows of them is kept.
    #[serde(default)]
    pub tasks: Option<Vec<RunningTask>>,
    /// The prompts it has not finished with ([`super::live`]). `None` from
    /// a host older than the field: what strata-core knows is kept.
    #[serde(default)]
    pub queued: Option<Vec<HostQueued>>,
}

/// What `agent.spawn` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Spawned {
    pub agent: String,
    pub session: String,
    /// The worktree it works in, and its branch.
    pub worktree: String,
    pub branch: String,
}

/// One of the worktrees strata made, as `agent.worktrees` lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    #[serde(flatten)]
    pub worktree: Worktree,
    /// Its agent was forgotten: nothing uses it, and only discarding it
    /// removes it.
    pub orphaned: bool,
    /// Its directory is gone (removed by hand).
    pub missing: bool,
}

/// What a [`Claim`] holds an agent for.
pub(super) enum ClaimKind {
    Prompt,
    HandOff,
    /// A merge or rebase of its branch (`review`).
    Review,
    /// A model or permission-mode switch (`model`); a switch into bypass
    /// restarts the session.
    Mode,
    /// A title asked of the host (`title`).
    Title,
}

/// Review notes on their way with a prompt that has not reached the host
/// yet: put back to wait again if it never does (an error, or the call
/// failing), unless disarmed once the host has it.
struct OnTheWay<'a> {
    service: &'a AgentService,
    id: &'a str,
    uuid: &'a str,
    armed: bool,
}

impl Drop for OnTheWay<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.service.restore_review_notes(self.id, self.uuid);
        }
    }
}

/// A prompt on its way to the host, a permission-mode switch or hand-off
/// under way, or a merge or rebase of its branch, for one
/// agent; released when dropped, however the call returns.
pub(super) struct Claim<'a> {
    pub(super) service: &'a AgentService,
    pub(super) id: String,
    pub(super) kind: ClaimKind,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut inner = self.service.lock();
        match self.kind {
            ClaimKind::HandOff => {
                inner.handing_off.remove(&self.id);
            }
            ClaimKind::Review => {
                inner.reviewing.remove(&self.id);
            }
            ClaimKind::Prompt => release(&mut inner.prompting, &self.id),
            ClaimKind::Mode => release(&mut inner.switching, &self.id),
            ClaimKind::Title => {
                inner.asking_title.remove(&self.id);
            }
        }
    }
}

/// Ends a spawn's hold on the host's close of its session, however the
/// spawn returns.
struct SpawnGuard<'a> {
    service: &'a AgentService,
    id: String,
}

impl Drop for SpawnGuard<'_> {
    fn drop(&mut self) {
        self.service.lock().spawning.remove(&self.id);
    }
}

fn release(counts: &mut std::collections::HashMap<String, usize>, id: &str) {
    if let Some(n) = counts.get_mut(id) {
        *n -= 1;
        if *n == 0 {
            counts.remove(id);
        }
    }
}

fn unavailable() -> RpcError {
    RpcError::new(
        codes::AGENT_HOST_UNAVAILABLE,
        format!(
            "the agent host is not running ({})",
            super::upgrade::SERVICE
        ),
    )
}

pub(super) fn hosted_id(session: &str) -> String {
    format!("{HOSTED_ADAPTER}:{session}")
}

/// A random (version 4) UUID, the form Claude Code's session ids take.
pub(super) fn new_session_id() -> Result<String, RpcError> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|e| RpcError::internal(format!("no randomness for a session id: {e}")))?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

fn check_prompt(prompt: &str) -> Result<(), RpcError> {
    if prompt.trim().is_empty() {
        return Err(RpcError::invalid_params("the prompt is empty"));
    }
    if prompt.len() > MAX_PROMPT_LEN {
        return Err(RpcError::invalid_params(format!(
            "the prompt is over {} KiB",
            MAX_PROMPT_LEN / 1024
        )));
    }
    Ok(())
}

/// A prompt's detail line when it is only attachments: "Attachments (2)".
/// What the host says it can do when it attaches: send attachments
/// (`content` on `agent.host.prompt` and `.spawn`).
pub const ATTACHMENTS_FEATURE: &str = "attachments";
/// What the host says when it can hold queued prompts to be edited
/// (`agent.host.hold`, `agent.host.release`; #388).
pub const HOLD_FEATURE: &str = "hold";
/// What the host says when it can move a queued prompt in the queue
/// (`agent.host.move`; #389).
pub const MOVE_FEATURE: &str = "move";

/// A prompt's attachments, resolved: what they are, and their content
/// blocks for the host.
#[derive(Default)]
struct Attached {
    staged: Vec<Staged>,
    blocks: Value,
}

impl Attached {
    /// Adds them to the host's `params`: `content`, the blocks it sends
    /// after `prompt` (the text, which stays where it was), and
    /// `attachments`, what the host keeps of them for its queue.
    fn add_to(&self, params: &mut Value) {
        if self.staged.is_empty() {
            return;
        }
        let sent: Vec<Sent> = self.staged.iter().map(Sent::from).collect();
        params["content"] = self.blocks.clone();
        params["attachments"] = json!(sent);
    }
}

/// The renames in a host's `agent.host.hold` or `.release` answer: `(old,
/// new)` uuids.
fn renames(reply: &Value) -> Vec<(String, String)> {
    reply
        .get("renamed")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let old = r.get("old").and_then(Value::as_str)?;
            let new = r.get("new").and_then(Value::as_str)?;
            Some((old.to_owned(), new.to_owned()))
        })
        .collect()
}

fn attachments_line(staged: &[Staged]) -> Option<String> {
    match staged.len() {
        0 => None,
        1 => Some(format!("Attached {}", staged[0].name)),
        n => Some(format!("Attachments ({n})")),
    }
}

impl AgentService {
    /// The staged attachments `ids` names, checked ([`super::attachment`]).
    /// The staged attachments `ids` names, checked, and their content
    /// blocks for the host ([`super::attachment`]). Done before anything
    /// changes, so a prompt they fail leaves nothing behind. Refused while
    /// the attached host is one that cannot send them (it would send the
    /// text alone): it is restarted on the new build once no agent is busy.
    fn resolve_attachments(&self, ids: &[String]) -> Result<Attached, RpcError> {
        if ids.is_empty() {
            return Ok(Attached::default());
        }
        {
            let host = self.host();
            if host.conn.is_some() && !host.features.iter().any(|f| f == ATTACHMENTS_FEATURE) {
                return Err(RpcError::invalid_params(
                    "the agent host is an older build that cannot send attachments; \
                     it is restarted once no agent is busy: send them again then",
                ));
            }
        }
        let stage = self.attachments()?;
        let staged = stage.resolve(ids)?;
        let blocks = stage.blocks(&staged);
        Ok(Attached { staged, blocks })
    }

    /// The features the attached host `generation` says it has
    /// (`agent.host.attach`'s `features`).
    pub fn set_host_features(&self, generation: u64, features: Vec<String>) {
        let mut host = self.host();
        if host.generation == generation {
            host.features = features;
        }
    }

    fn host(&self) -> MutexGuard<'_, HostSlot> {
        self.host.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn connection(&self) -> Result<Arc<dyn HostConnection>, RpcError> {
        self.host().conn.clone().ok_or_else(unavailable)
    }

    /// Whether `peer` is the attached agent host's connection: what its
    /// sessions' agents can reach, and so not the user.
    pub(super) fn is_host(&self, peer: &Arc<Peer>) -> bool {
        self.host().conn.as_ref().is_some_and(|c| c.is_peer(peer))
    }

    /// No host has been attached for [`HOST_GRACE_MS`].
    pub(super) fn host_lost(&self, now: i64) -> bool {
        self.host()
            .detached_since
            .is_some_and(|since| now - since >= HOST_GRACE_MS)
    }

    pub(super) async fn call_host(
        conn: &Arc<dyn HostConnection>,
        method: &'static str,
        params: Value,
    ) -> Result<Value, RpcError> {
        match tokio::time::timeout(HOST_CALL_TIMEOUT, conn.call(method, params)).await {
            Ok(result) => result,
            Err(_) => Err(RpcError::internal(format!(
                "the agent host did not answer {method}"
            ))),
        }
    }

    /// Applies `activity` to the agent `id` and records the change: the
    /// database (when the state changed), the attention router and the
    /// `agents` part. Returns the previous state if it changed.
    pub(super) fn apply_locked(
        &self,
        inner: &mut Inner,
        id: &str,
        activity: &Activity,
        detail: Option<String>,
        subagent: bool,
        now: i64,
    ) -> Option<AgentState> {
        let agent = inner.agents.get_mut(id)?;
        let was_busy = agent.state.is_busy();
        let from = agent.apply(activity, detail, subagent, now);
        let agent = agent.clone();
        // A hosted agent's turn is the time it is busy (`live`).
        if agent.hosted && was_busy != agent.state.is_busy() {
            let live = inner.live.entry(id.to_owned()).or_default();
            if was_busy {
                live.end_turn(now);
            } else {
                live.begin_turn(now);
            }
        }
        if from.is_some() {
            self.save(&agent);
            let info = self.info(inner, &agent);
            let _ = self.transitions.send(Transition {
                agent: info,
                from,
                to: Some(agent.state),
            });
        }
        self.publish(inner);
        from
    }

    /// The failed agent `id`'s turn ran into a usage limit: it is given the
    /// window its session reported refusing the turn, else the one in force
    /// for every model, which says when it may go on.
    fn mark_limited_locked(&self, inner: &mut Inner, id: &str, now: i64) {
        let reported = inner.turn_limits.get(id).cloned();
        let Some(agent) = inner
            .agents
            .get_mut(id)
            .filter(|a| a.state == AgentState::Failed)
        else {
            return;
        };
        let limit = reported
            .or_else(|| self.limits.binding(now))
            .unwrap_or(Limit {
                kind: None,
                resets_at: None,
            });
        agent.detail = Some(limits::describe(&limit));
        agent.limit = Some(limit);
        agent.updated_at = now;
        let agent = agent.clone();
        self.save(&agent);
        self.publish(inner);
    }

    /// `agent.resumeAtReset`: prompts the hosted agent `id` to go on
    /// [`RESUME_DELAY_MS`] after the usage limit that stopped it resets
    /// (`on`), or no longer (`!on`). Returns when it will, if it will.
    pub fn resume_at_reset(&self, id: &str, on: bool, now: i64) -> Result<Option<i64>, RpcError> {
        let binding = self.limits.binding(now);
        let mut inner = self.lock();
        // Set (or cancelled) by hand: the retries start over.
        inner.resume_attempts.remove(id);
        let agent = Self::hosted(&mut inner, id)?;
        if on {
            let Some(limit) = &agent.limit else {
                return Err(RpcError::invalid_params(format!(
                    "{id} was not stopped by a usage limit"
                )));
            };
            // Only a limit whose window is unknown waits for the one in
            // force; a known window (a model's own weekly one) is not held
            // by the 5-hour or weekly reset.
            let fallback = binding
                .filter(|_| limit.kind.is_none())
                .and_then(|l| l.resets_at);
            let Some(at) = limit.resets_at.or(fallback) else {
                return Err(RpcError::invalid_params(format!(
                    "when {id}'s usage limit resets is unknown; prompt it once it has"
                )));
            };
            agent.resume_at = Some(at.max(now) + RESUME_DELAY_MS);
        } else {
            agent.resume_at = None;
        }
        let agent = agent.clone();
        self.save(&agent);
        self.publish(&mut inner);
        Ok(agent.resume_at)
    }

    /// Prompts the hosted agents whose resume at reset is due (from the
    /// sweep). One the prompt cannot reach (the host is away, or refused
    /// it) is tried again a little later.
    pub(super) fn resume_due(self: Arc<Self>, now: i64) {
        let due: Vec<(String, Limit)> = {
            let mut inner = self.lock();
            let due: Vec<(String, Limit)> = inner
                .agents
                .values()
                .filter(|a| a.hosted && a.resume_at.is_some_and(|at| at <= now))
                .filter_map(|a| Some((a.id.clone(), a.limit.clone()?)))
                .collect();
            for (id, _) in &due {
                if let Some(agent) = inner.agents.get_mut(id) {
                    agent.resume_at = None;
                    let agent = agent.clone();
                    self.save(&agent);
                }
            }
            if !due.is_empty() {
                self.publish(&mut inner);
            }
            due
        };
        for (id, limit) in due {
            let service = self.clone();
            tokio::spawn(async move {
                tracing::info!("resuming {id}: its usage limit has reset");
                match service.prompt(&id, RESUME_PROMPT.into()).await {
                    Ok(()) => {
                        service.lock().resume_attempts.remove(&id);
                    }
                    Err(err) => {
                        tracing::warn!("cannot resume {id} after its usage limit: {}", err.message);
                        service.rearm_resume(&id, limit);
                    }
                }
            });
        }
    }

    /// After a resume the host refused. The prompt may have begun the turn
    /// before the refusal (which cleared the limit, and failed the agent
    /// with the host's error): the agent waits on `limit` again, as long as
    /// it is still hosted and failed. It is tried again after 1, 2, 4 and 8
    /// minutes, then left for the user to resume (the button is back).
    fn rearm_resume(&self, id: &str, limit: Limit) {
        let mut inner = self.lock();
        let attempts = {
            let n = inner.resume_attempts.entry(id.to_owned()).or_default();
            *n += 1;
            *n
        };
        let Some(agent) = inner
            .agents
            .get_mut(id)
            .filter(|a| a.hosted && a.state == AgentState::Failed)
        else {
            inner.resume_attempts.remove(id);
            return;
        };
        agent.detail = Some(limits::describe(&limit));
        agent.limit = Some(limit);
        agent.resume_at = (attempts <= MAX_RESUME_RETRIES)
            .then(|| now_ms() + (RESUME_DELAY_MS << (attempts - 1)));
        let agent = agent.clone();
        if agent.resume_at.is_none() {
            tracing::warn!("gave up resuming {id} after {MAX_RESUME_RETRIES} retries");
            inner.resume_attempts.remove(id);
        }
        self.save(&agent);
        self.publish(&mut inner);
    }

    pub(super) fn save(&self, agent: &Agent) {
        if let Err(err) = store::save(&self.store.conn(), agent) {
            tracing::warn!("cannot save agent {}: {err}", agent.id);
        }
    }

    /// The hosted agent `id`, or why there is none.
    pub(super) fn hosted<'a>(inner: &'a mut Inner, id: &str) -> Result<&'a mut Agent, RpcError> {
        let agent = inner
            .agents
            .get_mut(id)
            .ok_or_else(|| RpcError::not_found(format!("no agent {id}")))?;
        if !agent.hosted {
            return Err(RpcError::invalid_params(format!(
                "{id} runs in a terminal; strata only watches it"
            )));
        }
        Ok(agent)
    }

    // ---- The host's side: attach, report, go away ----

    /// The host attached (or came back): `sessions` are the ones it has
    /// open, `build` the build it says it is ([`super::upgrade`]). Returns
    /// the attachment's generation, for [`host_detach`], the sessions
    /// strata does not know, which the caller stops, and the answers the
    /// host is waiting for, which the caller delivers.
    ///
    /// [`host_detach`]: Self::host_detach
    pub fn host_attach(
        &self,
        conn: Arc<dyn HostConnection>,
        sessions: Vec<HostedSession>,
        build: Option<String>,
        now: i64,
    ) -> Result<(u64, Vec<String>, Vec<Delivery>), RpcError> {
        let generation = {
            let mut host = self.host();
            if host.conn.is_some() {
                return Err(RpcError::invalid_params(
                    "another agent host is attached already",
                ));
            }
            host.generation += 1;
            host.conn = Some(conn);
            // Until it says otherwise (`set_host_features`).
            host.features.clear();
            host.detached_since = None;
            host.generation
        };

        let mut inner = self.lock();
        self.note_host_build_locked(&mut inner, build, now);
        let mut orphans = Vec::new();
        let mut deliveries = Vec::new();
        for reported in &sessions {
            let id = hosted_id(&reported.session);
            match inner.agents.get_mut(&id) {
                Some(agent) if agent.hosted => agent.loaded = true,
                _ => orphans.push(reported.session.clone()),
            }
        }
        let hosted: Vec<String> = inner
            .agents
            .values()
            .filter(|a| a.hosted)
            .map(|a| a.id.clone())
            .collect();
        for id in hosted {
            let report = sessions.iter().find(|s| hosted_id(&s.session) == id);
            let state = inner.agents[&id].state;
            match report {
                // Still mid-turn, or a new one began while strata-core was
                // away.
                Some(s) if s.busy => {
                    if !state.is_busy() {
                        self.apply_locked(
                            &mut inner,
                            &id,
                            &Activity::Working { tool: None },
                            None,
                            false,
                            now,
                        );
                    }
                }
                // The turn ended while strata-core was away: its result says
                // how.
                Some(s) if state.is_busy() => {
                    let obs = s.last_result.as_ref().and_then(sdk::interpret);
                    let (activity, detail) = match obs {
                        Some(o) => (o.activity, o.detail),
                        None => (Activity::Interrupted, None),
                    };
                    self.apply_locked(&mut inner, &id, &activity, detail, false, now);
                    // A usage limit ended it, as a live result would say.
                    if s.last_result.as_ref().is_some_and(sdk::limited_result) {
                        self.mark_limited_locked(&mut inner, &id, now);
                    }
                }
                Some(_) => {}
                None => {
                    if let Some(agent) = inner.agents.get_mut(&id) {
                        agent.loaded = false;
                    }
                    // What it asked went with the session.
                    self.drop_requests_locked(&mut inner, &id);
                    self.end_live_locked(&mut inner, &id, now);
                    if state.is_busy() {
                        self.apply_locked(
                            &mut inner,
                            &id,
                            &Activity::Failed,
                            Some("the agent host lost this session in the middle of a turn".into()),
                            false,
                            now,
                        );
                    }
                }
            }
            if let Some(commands) = report.and_then(|s| s.commands.clone()) {
                self.set_commands_locked(&mut inner, &id, commands);
            }
            // What still runs in it: after a restart of strata-core, the
            // only way to know (a stale host must not be restarted under
            // it, `upgrade`).
            if let Some(tasks) = report.and_then(|s| s.tasks.as_ref()) {
                inner
                    .live
                    .entry(id.clone())
                    .or_default()
                    .sync_running(tasks, now);
            }
            if let Some(queued) = report.and_then(|s| s.queued.as_ref()) {
                inner
                    .live
                    .entry(id.clone())
                    .or_default()
                    .sync_queued(queued, now);
            }
            // What it waits on now: matched up with what strata has stored.
            if let Some(s) = report {
                deliveries.extend(self.reconcile_requests_locked(
                    &mut inner,
                    &id,
                    &s.session,
                    &s.requests,
                    now,
                ));
            }
        }
        // Results of turns that ended while strata-core was away. One it
        // saw already counts once: results are recorded by id.
        let mut spent = false;
        for reported in &sessions {
            let id = hosted_id(&reported.session);
            let (Some(result), Some(agent)) = (
                reported.last_result.as_ref(),
                inner.agents.get(&id).filter(|a| a.hosted).cloned(),
            ) else {
                continue;
            };
            let owner = self.spend_owner(&mut inner, &agent);
            spent |= self.spend.record_result(&owner, result, now);
        }
        self.publish(&mut inner);
        drop(inner);
        if spent {
            self.publish_spend(now_ms());
        }
        tracing::info!(
            "agent host attached with {} session(s), {} unknown",
            sessions.len(),
            orphans.len()
        );
        Ok((generation, orphans, deliveries))
    }

    /// The host's connection closed. Its sessions may still be running (it
    /// will reconnect) or gone (it died); agents mid-turn wait
    /// [`HOST_GRACE_MS`] for it to say which.
    pub fn host_detach(&self, generation: u64, now: i64) {
        {
            let mut host = self.host();
            if host.generation != generation || host.conn.is_none() {
                return;
            }
            host.conn = None;
            host.detached_since = Some(now);
        }
        tracing::info!("agent host detached");
        let mut inner = self.lock();
        for agent in inner.agents.values_mut().filter(|a| a.hosted) {
            agent.loaded = false;
        }
        Self::note_host_detached_locked(&mut inner);
        // Intake's waiting SendMessage calls came through it.
        Self::drop_all_intake_messages_locked(&mut inner);
        self.publish(&mut inner);
    }

    /// One SDK message from a hosted session.
    #[cfg(any(test, feature = "test-support"))]
    pub fn host_message(
        &self,
        session: &str,
        message: &Value,
        now: i64,
    ) -> Result<EventResult, RpcError> {
        self.host_message_cut(session, message, false, now)
    }

    /// One SDK message from a hosted session; `cut`: the host cut it short.
    pub fn host_message_cut(
        &self,
        session: &str,
        message: &Value,
        cut: bool,
        now: i64,
    ) -> Result<EventResult, RpcError> {
        let id = hosted_id(session);
        let mut inner = self.lock();
        let agent = Self::hosted(&mut inner, &id)?;
        agent.loaded = true;
        inner.upgrade.last_activity = now;
        if let Some(obs) = sdk::interpret(message) {
            // The host forwards messages and permission requests on separate
            // paths, so the message announcing a tool call can arrive after
            // the request about it. It must not end the dialog it began.
            let asked = match &obs.activity {
                Activity::Working { tool: Some(key) } => key.id.as_ref().is_some_and(|call| {
                    inner
                        .requests
                        .values()
                        .any(|r| r.agent == id && r.answer.is_none() && &r.tool_use_id == call)
                }),
                _ => false,
            };
            if !asked {
                self.apply_locked(
                    &mut inner,
                    &id,
                    &obs.activity,
                    obs.detail,
                    obs.subagent,
                    now,
                );
            }
        }
        // The account's usage limits, and a turn one of them ended.
        let report = sdk::rate_limit(message);
        let limits_changed = report.is_some();
        if let Some(report) = report {
            // The window this session's turn was refused by is the one it
            // waits for, whatever else is in force.
            if report.status == "rejected" {
                inner.turn_limits.insert(
                    id.clone(),
                    Limit {
                        kind: Some(report.kind.clone()),
                        resets_at: report.resets_at,
                    },
                );
            }
            self.limits.observe(report, now);
        }
        if sdk::limited_result(message) {
            self.mark_limited_locked(&mut inner, &id, now);
        }
        if message.get("type").and_then(Value::as_str) == Some("result") {
            inner.turn_limits.remove(&id);
        }
        // After the state: a message that begins a turn begins it first.
        let hold = super::live::HoldFrame::read(message);
        // Who sent it, as its hold said: a later frame may not.
        let was_held = hold.as_ref().and_then(|f| {
            inner
                .live
                .get(&id)
                .and_then(|live| live.held.iter().find(|h| h.key == f.key))
                .map(|h| h.from.clone())
        });
        if inner
            .live
            .entry(id.clone())
            .or_default()
            .observe(message, now)
        {
            self.publish(&mut inner);
        }
        // The SendMessage the user sent from intake's card: its receipt
        // ([`super::intake_message`]).
        if Self::observe_intake_send_locked(&mut inner, &id, message) {
            self.publish(&mut inner);
        }
        // A message held from another session waits in the conversation,
        // as a request does, until it is delivered or dropped.
        if let Some(frame) = hold {
            let item = if frame.state == "held" {
                inner
                    .live
                    .get(&id)
                    .and_then(|live| live.held.iter().find(|h| h.key == frame.key))
                    .filter(|_| was_held.is_none())
                    .cloned()
                    .map(|h| super::messages::Item::held(h, now))
            } else {
                let outcome = match frame.state.as_str() {
                    "released" => "delivered",
                    _ => frame.outcome.as_deref().unwrap_or("dropped"),
                };
                let from = was_held.as_deref().unwrap_or(&frame.from);
                Some(super::messages::Item::held_closed(
                    &frame.key, from, outcome, now,
                ))
            };
            if let Some(item) = item {
                self.messages.push(&id, item);
            }
        }
        if self.observe_model_locked(&mut inner, &id, message) {
            self.publish(&mut inner);
        }
        if let Some(text) = super::suggestion::from_message(message) {
            self.set_suggestion_locked(&mut inner, &id, text);
            self.publish(&mut inner);
        }
        // A result carries what the session has spent so far.
        let mut spent = false;
        if let Some(agent) = inner.agents.get(&id).cloned() {
            let owner = self.spend_owner(&mut inner, &agent);
            spent = self.spend.record_result(&owner, message, now);
        }
        // And ends the turn in the agent's conversation.
        if let Some(item) = super::messages::Item::result(message, cut, now) {
            self.messages.push(&id, item);
        }
        if message.get("type").and_then(Value::as_str) == Some("result") {
            self.touch_intake_locked(&mut inner, &id, now);
        }
        let state = inner.agents.get(&id).map(|a| a.state);
        drop(inner);
        if spent {
            self.publish_spend(now_ms());
        }
        if limits_changed {
            self.publish_limits(now);
        }
        Ok(EventResult {
            agent: Some(id),
            state,
        })
    }

    /// A hosted session ended without being asked to: Claude Code exited
    /// or the SDK gave up on it. `error` says why, if the host knows.
    pub fn host_closed(
        &self,
        session: &str,
        error: Option<String>,
        now: i64,
    ) -> Result<(), RpcError> {
        let id = hosted_id(session);
        let mut inner = self.lock();
        // Still being spawned: the spawn fails with this error.
        if let Some(closed) = inner.spawning.get_mut(&id) {
            let held = closed.get_or_insert(None);
            if held.is_none() {
                *held = error;
            }
            return Ok(());
        }
        let agent = Self::hosted(&mut inner, &id)?;
        agent.loaded = false;
        let busy = agent.state.is_busy();
        // Nothing waits on its requests any more, nor on its message's card.
        self.drop_requests_locked(&mut inner, &id);
        Self::drop_intake_message_locked(&mut inner, &id, "the orchestrator's session closed");
        // Nor does anything in it run.
        self.end_live_locked(&mut inner, &id, now);
        if !busy {
            self.publish(&mut inner);
        } else {
            let detail = error
                .as_deref()
                .and_then(|e| one_line(e, DETAIL_MAX))
                .unwrap_or_else(|| "the session ended in the middle of a turn".into());
            self.apply_locked(&mut inner, &id, &Activity::Failed, Some(detail), false, now);
        }
        Ok(())
    }

    // ---- Clients' side: spawn, prompt, interrupt, stop ----

    /// [`spawn_with`](Self::spawn_with) with Claude Code's own model and
    /// mode: the tests' shorthand.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn spawn(
        &self,
        cwd: String,
        prompt: Option<String>,
        name: Option<String>,
    ) -> Result<Spawned, RpcError> {
        self.spawn_with(cwd, prompt, name, None, Start::default(), &[])
            .await
    }

    /// Starts a new hosted agent, with a first prompt if given, in a new
    /// worktree of the git repository `cwd` is in (see [`worktree`]).
    /// `name` names the worktree and its branch; without one, the prompt's
    /// first words do. `title` is its title from the start (cleaned as
    /// `agent.rename` cleans one), so none is asked for; Claude Code gets it
    /// after the first turn. `start` is the model and permission mode its
    /// session starts with ([`super::model`]); without a mode of its own, it
    /// starts in its project's default mode, if the project has one
    /// (`project.defaultMode`), and without a model picked for it (Claude
    /// Code's `default` counts as picked), on the project's default model
    /// (`project.defaultModel`). The prompt is kept as its brief ([`brief`]).
    /// `attachments` are staged attachments' ids ([`super::attachment`]),
    /// sent with the first prompt; with them, its text may be empty.
    pub async fn spawn_with(
        &self,
        cwd: String,
        prompt: Option<String>,
        name: Option<String>,
        title: Option<String>,
        start: Start,
        attachments: &[String],
    ) -> Result<Spawned, RpcError> {
        self.spawn_from(cwd, prompt, name, title, start, None, attachments)
            .await
    }

    /// [`spawn_with`](Self::spawn_with), for a session started from the
    /// intake conversation `intake` (its agent id), which its brief
    /// records.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn spawn_from(
        &self,
        cwd: String,
        prompt: Option<String>,
        name: Option<String>,
        title: Option<String>,
        mut start: Start,
        intake: Option<String>,
        attachments: &[String],
    ) -> Result<Spawned, RpcError> {
        if !cwd.starts_with('/') || !std::path::Path::new(&cwd).is_dir() {
            return Err(RpcError::invalid_params(format!(
                "{cwd} is not an absolute directory"
            )));
        }
        let attached = self.resolve_attachments(attachments)?;
        let staged = &attached.staged;
        // Attachments alone are a prompt, with no text.
        let prompt = match prompt {
            None if !staged.is_empty() => Some(String::new()),
            p => p,
        };
        if let Some(prompt) = &prompt {
            if staged.is_empty() || !prompt.trim().is_empty() {
                check_prompt(prompt)?;
            }
        }
        if let Some(name) = &name {
            worktree::check_name(name)?;
        }
        let title = match title {
            Some(raw) => Some(
                super::title::clean(&raw)
                    .ok_or_else(|| RpcError::invalid_params("the title is empty"))?,
            ),
            None => None,
        };
        let conn = self.connection()?;
        if self.lock().agents.len() >= MAX_AGENTS {
            return Err(RpcError::invalid_params(format!(
                "too many agents (at most {MAX_AGENTS})"
            )));
        }
        let session = new_session_id()?;
        let id = hosted_id(&session);
        // From here the host is not idle: a restart to update it waits
        // (`upgrade`), and one under way refuses the spawn. Its session
        // starts in the host below, which a hand-off meanwhile would find
        // nothing to stop: it waits, as for a prompt.
        let _claim;
        {
            let mut inner = self.lock();
            Self::check_not_restarting(&inner, now_ms())?;
            *inner.prompting.entry(id.clone()).or_default() += 1;
            _claim = Claim {
                service: self,
                id: id.clone(),
                kind: ClaimKind::Prompt,
            };
        }

        // Until the spawn is over, the host's close of the session is held
        // for it.
        self.lock().spawning.insert(id.clone(), None);
        let _spawning = SpawnGuard {
            service: self,
            id: id.clone(),
        };

        // The new worktree starts from current code: the checkout is
        // fast-forwarded to origin's default branch first, when it safely
        // can be. One that is not a repository is refused below.
        {
            let (git, dir) = (self.git(), PathBuf::from(&cwd));
            let located = tokio::task::spawn_blocking(move || worktree::locate(&git, &dir)).await;
            if let Ok(Ok(origin)) = located {
                self.sync_checkout(&origin.repo, true).await;
            }
        }

        let creating = self.worktree_lock.lock().await;
        let taken: Vec<PathBuf> = self
            .lock()
            .worktrees
            .values()
            .map(|w| PathBuf::from(&w.path))
            .collect();
        let git = self.git();
        let exact = name.is_some();
        let name = name.unwrap_or_else(|| worktree::slug(prompt.as_deref()));
        let dir = PathBuf::from(&cwd);
        let (origin, path, branch) = tokio::task::spawn_blocking(move || {
            let origin = worktree::locate(&git, &dir)?;
            let (path, branch) = worktree::create(&git, &origin, &name, exact, &taken)?;
            // Design files never show in diff review or commits.
            if let Err(err) = worktree::exclude_strata(&git, &path) {
                tracing::warn!("cannot exclude .strata/ in {}: {err}", path.display());
            }
            Ok::<_, RpcError>((origin, path, branch))
        })
        .await
        .map_err(|e| RpcError::internal(format!("agent.spawn failed: {e}")))??;

        let project;
        let now = now_ms();
        let tree = Worktree {
            agent: id.clone(),
            repo: origin.repo.to_string_lossy().into_owned(),
            path: path.to_string_lossy().into_owned(),
            branch,
            base: origin.base,
            created_at: now,
            reviewed_at: None,
            closed_at: None,
            closed_with: Default::default(),
            pull_request: None,
        };
        {
            let mut inner = self.lock();
            if let Err(err) = worktree::save(&self.store.conn(), &tree) {
                tracing::warn!("cannot save the worktree {}: {err}", tree.path);
            }
            // The project's default mode and model, unless they were
            // picked: read from the store, so a default set a moment ago
            // counts.
            if let Some(p) = link::project_for(Path::new(&tree.path), &inner.projects) {
                let default_mode = self.project_default_mode(p);
                if start.mode.is_none() {
                    start = start.or_default_mode(default_mode.clone());
                }
                start = start.with_plan_exit(default_mode);
                if !start.model_picked && start.model.is_none() {
                    start = start.or_default_model(self.project_default_model(p));
                }
            }
            inner.worktrees.insert(id.clone(), tree.clone());
            let mut agent = Agent::new(HOSTED_ADAPTER, &session, now);
            agent.hosted = true;
            agent.cwd = Some(tree.path.clone());
            agent.model = start.model.clone();
            agent.permission_mode = start.mode.clone();
            agent.start_mode = start.mode.clone();
            agent.title = title.clone();
            let detail = prompt
                .as_deref()
                .and_then(|p| one_line(p, DETAIL_MAX))
                .or_else(|| attachments_line(staged));
            if prompt.is_some() {
                agent.apply(&Activity::Working { tool: None }, detail, false, now);
                inner.live.entry(id.clone()).or_default().begin_turn(now);
            }
            self.save(&agent);
            inner.agents.insert(id.clone(), agent.clone());
            let info = self.info(&mut inner, &agent);
            project = info.project_id;
            if title.is_some() {
                // Claude Code has no transcript to take it yet: it goes
                // after the first turn (`title::after_host_message`).
                inner.title_pending.insert(id.clone());
            }
            let _ = self.transitions.send(Transition {
                agent: info,
                from: None,
                to: Some(agent.state),
            });
            self.publish(&mut inner);
        }
        drop(creating);

        // What each `@session:` reference in it names
        // ([`super::session_refs`]), after the text; the brief keeps the
        // text alone.
        let sent = prompt.as_ref().map(|text| {
            let blocks = self.session_ref_blocks(&id, text);
            if blocks.is_empty() {
                return text.clone();
            }
            let mut sent = text.trim_end().to_owned();
            for block in blocks {
                if !sent.trim().is_empty() {
                    sent.push_str("\n\n");
                }
                sent.push_str(&block);
            }
            sent
        });
        let mut params =
            json!({"session": session, "cwd": tree.path, "prompt": sent, "resume": false});
        // With blocks added, `text` is the user's own: what the host gives
        // back if it is never taken.
        if sent != prompt {
            params["text"] = json!(prompt);
        }
        attached.add_to(&mut params);
        start.add_to(&mut params);
        let started = Self::call_host(&conn, "agent.host.spawn", params).await;
        // The session may have ended already (Claude Code exited, or the
        // sidecar's own error): then nothing started, whatever the call said.
        // Checked and settled under one lock: a close from here on finds the
        // agent loaded, not a spawn that has stopped listening.
        let closed = {
            let mut inner = self.lock();
            let closed = inner.spawning.get(&id).cloned().flatten();
            if started.is_ok() && closed.is_none() {
                inner.spawning.remove(&id);
                if let Some(agent) = inner.agents.get_mut(&id) {
                    agent.loaded = true;
                }
            }
            closed
        };
        let started = match (started, closed) {
            (_, Some(Some(error))) => Err(RpcError::internal(format!(
                "the session ended as it started: {error}"
            ))),
            (Ok(_), Some(None)) => Err(RpcError::internal("the session ended as it started")),
            (started, _) => started,
        };
        match started {
            Ok(_) => {
                tracing::info!("spawned hosted agent {id} in {}", tree.path);
                // A rename while it started is its title now. Saved under
                // the lock, so a title set meanwhile (whose update of the
                // brief found no row yet) cannot be overwritten.
                let inner = self.lock();
                let brief = brief::Brief {
                    agent: id.clone(),
                    project,
                    branch: tree.branch.clone(),
                    title: inner.agents.get(&id).and_then(|a| a.title.clone()),
                    brief: prompt.as_deref().map(brief::clean).unwrap_or_default(),
                    intake,
                    created_at: now,
                    proposer: None,
                };
                if let Err(err) = brief::save(&self.store.conn(), &brief) {
                    tracing::warn!("cannot save {id}'s brief: {err}");
                }
                drop(inner);
                // At the level new sessions start at (`newLevel`).
                self.start_remote(&id, None);
                Ok(Spawned {
                    agent: id,
                    session,
                    worktree: tree.path,
                    branch: tree.branch,
                })
            }
            Err(err) => {
                // Nothing started: the agent never existed, and its worktree
                // has nothing in it. One that cannot be removed stays
                // recorded, so it is reported as orphaned rather than lost.
                match self.remove_worktree(&tree).await {
                    Ok(()) => self.drop_worktree(&id),
                    Err(e) => tracing::warn!("cannot remove {}: {}", tree.path, e.message),
                }
                self.forget_locked(&mut self.lock(), &id);
                Err(err)
            }
        }
    }

    /// Discards a hosted agent's work: stops its session, removes its
    /// worktree and branch, and forgets it. Takes the id of an agent that
    /// was already forgotten too, whose worktree was kept.
    ///
    /// With `expect`, only the work that stands for ([`work`]). It is
    /// compared before the session is stopped, so that nothing stops for
    /// work that has changed already; and after, right before the removal,
    /// while no prompt and none of strata's git operations can change it.
    pub async fn discard(&self, id: &str, expect: Option<String>) -> Result<(), RpcError> {
        let (tree, loaded) = {
            let inner = self.lock();
            let tree = inner
                .worktrees
                .get(id)
                .cloned()
                .ok_or_else(|| RpcError::not_found(format!("{id} has no worktree")))?;
            let loaded = inner.agents.get(id).is_some_and(|a| a.loaded);
            (tree, loaded)
        };
        // Not after its session was stopped for nothing.
        let (git, w) = (self.git(), tree.clone());
        tokio::task::spawn_blocking(move || worktree::check_removable(&git, &w))
            .await
            .map_err(|e| RpcError::internal(format!("agent.discard failed: {e}")))??;
        let _claim = match &expect {
            Some(expect) => {
                let claim = self.claim_discard(id, &tree)?;
                self.expect_work(&tree, expect, loaded).await?;
                Some(claim)
            }
            None => None,
        };
        if loaded {
            self.stop(id).await?;
        }
        match expect {
            Some(expect) => self.remove_expected(&tree, expect, loaded).await?,
            None => self.remove_worktree(&tree).await?,
        }
        self.drop_worktree(id);
        let mut inner = self.lock();
        self.forget_locked(&mut inner, id);
        self.publish(&mut inner);
        tracing::info!("discarded {id} and its worktree {}", tree.path);
        Ok(())
    }

    /// The worktrees strata made, with whether their agent still exists.
    pub fn worktrees(&self) -> Vec<WorktreeInfo> {
        let inner = self.lock();
        let mut list: Vec<WorktreeInfo> = inner
            .worktrees
            .values()
            .map(|w| WorktreeInfo {
                worktree: w.clone(),
                orphaned: !inner.agents.contains_key(&w.agent),
                missing: std::path::Path::new(&w.path).symlink_metadata().is_err(),
            })
            .collect();
        list.sort_by(|a, b| {
            (a.worktree.created_at, &a.worktree.agent)
                .cmp(&(b.worktree.created_at, &b.worktree.agent))
        });
        list
    }

    /// How much `id` changed in its worktree, against the commit the
    /// worktree was made from.
    pub async fn diff_stat(&self, id: &str) -> Result<worktree::DiffStat, RpcError> {
        Ok(self.diff_stat_and_work(id).await?.0)
    }

    /// [`Self::diff_stat`], and what stands for the work it counts
    /// ([`work`]).
    pub(super) async fn diff_stat_and_work(
        &self,
        id: &str,
    ) -> Result<(worktree::DiffStat, Option<String>), RpcError> {
        let tree = self.tree(id)?;
        let (git, hashes) = (self.git(), self.hashes.clone());
        tokio::task::spawn_blocking(move || {
            // First, as in `agent.diff`.
            let present = Path::new(&tree.path).is_dir();
            let work = present.then(|| work::value(&git, &tree, &hashes)).flatten();
            Ok((worktree::diff_stat(&git, &tree)?, work))
        })
        .await
        .map_err(|e| RpcError::internal(format!("agent.diffStat failed: {e}")))?
    }

    /// Forgets the record of `id`'s worktree (not the worktree itself).
    /// Drops the record of `id`'s worktree, and with it the agent's
    /// designs: it can no longer be reopened.
    fn drop_worktree(&self, id: &str) {
        self.lock().worktrees.remove(id);
        self.hashes.forget(id);
        if let Err(err) = worktree::delete(&self.store.conn(), id) {
            tracing::warn!("cannot delete the worktree of {id}: {err}");
        }
        self.delete_designs(id);
    }

    /// Brings `repo`'s main checkout up to `origin`'s default branch
    /// ([`worktree::fast_forward`]), so new worktrees and intake start from
    /// current code. With `fetch`, `origin` is fetched first, one fetch at a
    /// time, off the async loop and outside `worktree_lock` (a fetch that
    /// failed less than [`FETCH_RETRY`] ago is not tried again: its error
    /// is reported again); the fast-forward itself runs under the lock. Never fails: what could not
    /// be done is in the outcome, and in the log.
    pub(super) async fn sync_checkout(&self, repo: &Path, fetch: bool) -> worktree::CheckoutSync {
        let git = self.git();
        let mut fetch_error = None;
        if fetch {
            let mut fetched = self.fetched.lock().await;
            match fetched.get(repo) {
                Some((at, Some(err))) if at.elapsed() < FETCH_RETRY => {
                    fetch_error = Some(err.clone())
                }
                _ => {
                    let (g, r) = (git.clone(), repo.to_owned());
                    fetch_error = tokio::task::spawn_blocking(move || {
                        worktree::fetch_origin(&g, &r, worktree::FETCH_TIMEOUT)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("fetch failed: {e}")))
                    .err();
                    fetched.insert(
                        repo.to_owned(),
                        (std::time::Instant::now(), fetch_error.clone()),
                    );
                }
            }
        }
        let (default, outcome) = {
            let _git = self.worktree_lock.lock().await;
            let r = repo.to_owned();
            tokio::task::spawn_blocking(move || worktree::fast_forward(&git, &r))
                .await
                .unwrap_or_else(|e| {
                    (
                        None,
                        worktree::SyncOutcome::Skipped {
                            reason: worktree::SkipReason::Failed {
                                error: e.to_string(),
                            },
                            behind: None,
                        },
                    )
                })
        };
        let sync = worktree::CheckoutSync {
            default,
            outcome,
            fetch_error,
        };
        let repo = repo.display();
        match &sync.outcome {
            worktree::SyncOutcome::Updated { commits } => {
                tracing::info!("fast-forwarded {repo} by {commits} commits")
            }
            worktree::SyncOutcome::Skipped { reason, behind } if sync.stale() => {
                tracing::info!(
                    "left {repo} {} commits behind: {reason:?}",
                    behind.unwrap_or(0)
                )
            }
            _ => {}
        }
        if let Some(err) = &sync.fetch_error {
            tracing::debug!("cannot fetch origin in {repo}: {err}");
        }
        sync
    }

    /// [`Self::sync_checkout`] with a fetch, in the background: after a
    /// session's branch is merged or its worktree closed or discarded.
    pub(super) fn sync_checkout_later(self: &Arc<Self>, repo: PathBuf) {
        let service = self.clone();
        tokio::spawn(async move {
            service.sync_checkout(&repo, true).await;
        });
    }

    /// The main checkout `id`'s worktree was made from.
    pub(super) fn repo_of(&self, id: &str) -> Option<PathBuf> {
        self.lock()
            .worktrees
            .get(id)
            .map(|w| PathBuf::from(&w.repo))
    }

    /// Refuses a discard of other work than `expect`, before anything is
    /// stopped.
    async fn expect_work(
        &self,
        tree: &Worktree,
        expect: &str,
        loaded: bool,
    ) -> Result<(), RpcError> {
        let (git, hashes) = (self.git(), self.hashes.clone());
        let (w, expect) = (tree.clone(), expect.to_owned());
        tokio::task::spawn_blocking(move || work::check(&git, &w, &hashes, &expect, false))
            .await
            .map_err(|e| RpcError::internal(format!("agent.discard failed: {e}")))?
            .map(drop)
            .map_err(|why| {
                work::changed(if loaded {
                    format!(
                        "{why}: nothing was deleted and its session was not stopped (stop it \
                         first if it keeps changing)"
                    )
                } else {
                    format!("{why}: nothing was deleted")
                })
            })
    }

    /// Removes the worktree and branch of `tree`, whose session is stopped,
    /// if its work is still `expect`.
    async fn remove_expected(
        &self,
        tree: &Worktree,
        expect: String,
        stopped: bool,
    ) -> Result<(), RpcError> {
        let _removing = self.worktree_lock.lock().await;
        // It went on without strata having prompted it.
        let resumed = self
            .lock()
            .agents
            .get(&tree.agent)
            .is_some_and(|a| a.loaded);
        let kept = if stopped {
            "nothing was deleted. Its session was stopped; the next prompt resumes it"
        } else {
            "nothing was deleted"
        };
        if resumed {
            return Err(work::changed(format!(
                "the session of {} started again: nothing was deleted",
                tree.branch
            )));
        }
        let (git, hashes, tree) = (self.git(), self.hashes.clone(), tree.clone());
        tokio::task::spawn_blocking(move || {
            // Every file, which can take a while; then what changed in that
            // while, which does not.
            let shown = work::check(&git, &tree, &hashes, &expect, true)
                .and_then(|_| work::check(&git, &tree, &hashes, &expect, false))
                .map_err(|why| work::changed(format!("{why}: {kept}")))?;
            worktree::remove_at(&git, &tree, shown.tip.as_deref())
        })
        .await
        .map_err(|e| RpcError::internal(format!("removing the worktree failed: {e}")))?
    }

    async fn remove_worktree(&self, tree: &Worktree) -> Result<(), RpcError> {
        let _removing = self.worktree_lock.lock().await;
        let git = self.git();
        let tree = tree.clone();
        tokio::task::spawn_blocking(move || worktree::remove(&git, &tree))
            .await
            .map_err(|e| RpcError::internal(format!("removing the worktree failed: {e}")))?
    }

    /// Sends a hosted agent a prompt: a follow-up, or the first one after
    /// its session was stopped (which resumes it). The unsent notes of its
    /// open design go with it, as a `<design-notes>` block after the text
    /// ([`super::design`]), and its unsent review notes as a
    /// `<review-notes>` block after that ([`super::review_notes`]); both
    /// are marked sent once the host has it. With notes, the text may be
    /// empty.
    pub async fn prompt(&self, id: &str, text: String) -> Result<(), RpcError> {
        self.prompt_with(id, text, &[]).await
    }

    /// [`prompt`](Self::prompt) with staged attachments
    /// ([`super::attachment`]): each goes after the text (and notes); with
    /// them, the text may be empty.
    pub async fn prompt_with(
        &self,
        id: &str,
        text: String,
        attachments: &[String],
    ) -> Result<(), RpcError> {
        self.prompt_from(id, text, attachments, false)
            .await
            .map(|_| ())
    }

    /// [`prompt_with`](Self::prompt_with), from the phone when `phone`:
    /// marked so ([`super::phone`]), and without the desk's unsent notes,
    /// which the phone never showed. Returns the prompt's uuid.
    pub async fn prompt_from(
        &self,
        id: &str,
        text: String,
        attachments: &[String],
        phone: bool,
    ) -> Result<String, RpcError> {
        self.send_prompt(id, text, attachments, phone).await
    }

    /// [`prompt_from`](Self::prompt_from)'s work. Returns the prompt's
    /// uuid.
    async fn send_prompt(
        &self,
        id: &str,
        text: String,
        attachments: &[String],
        phone: bool,
    ) -> Result<String, RpcError> {
        let attached = self.resolve_attachments(attachments)?;
        let staged = &attached.staged;
        if phone && (!staged.is_empty() || text.trim().is_empty()) {
            return Err(RpcError::invalid_params(
                "a prompt from the phone is text alone",
            ));
        }
        // Claude Code reports what becomes of the prompt under this id
        // (`command_lifecycle`) and keeps it in the transcript.
        let uuid = new_session_id()?;
        let notes = if phone {
            None
        } else {
            self.design_notes_block(id)
        };
        // Review notes are on their way from here: they come back if the
        // prompt does not reach the host.
        let reviewed = if phone {
            None
        } else {
            self.take_review_notes_block(id, &uuid).await
        };
        let mut on_the_way = OnTheWay {
            service: self,
            id,
            uuid: &uuid,
            armed: reviewed.is_some(),
        };
        if (notes.is_none() && reviewed.is_none() && staged.is_empty()) || !text.trim().is_empty() {
            check_prompt(&text)?;
        }
        // The user's text, then each block, a blank line between.
        let mut prompt = text.trim_end().to_owned();
        let mut add = |block: &str| {
            if !prompt.is_empty() {
                prompt.push_str("\n\n");
            }
            prompt.push_str(block);
        };
        let sent = match notes {
            Some((block, ids)) => {
                add(&block);
                ids
            }
            None => Vec::new(),
        };
        let reviewed_sent = match reviewed {
            Some((block, ids)) => {
                add(&block);
                ids
            }
            None => Vec::new(),
        };
        if sent.is_empty() && reviewed_sent.is_empty() {
            prompt = text.clone();
        }
        // What each `@session:` reference names ([`super::session_refs`]),
        // after the notes. Not from the phone, which sends text alone.
        if !phone {
            for block in self.session_ref_blocks(id, &text) {
                prompt = if prompt.trim().is_empty() {
                    block
                } else {
                    format!("{}\n\n{block}", prompt.trim_end())
                };
            }
        }
        if phone {
            // The phone's marker after the text: it reads back as `via`.
            check_prompt(&text)?;
            if let Some(why) = super::phone::refused(&text) {
                return Err(RpcError::invalid_params(why));
            }
            prompt = super::phone::mark(&text);
        }
        // What stands for notes sent without text, in the queue and the
        // agent's detail line.
        let notes_line = match (sent.len(), reviewed_sent.len()) {
            (0, 0) => None,
            (d, 0) => Some(format!("Design notes ({d})")),
            (0, r) => Some(format!("Review notes ({r})")),
            (d, r) => Some(format!("Notes ({})", d + r)),
        };
        // A session reopened as transcript only has nowhere to work.
        if let Some(err) = self.worktree_gone(id) {
            return Err(err);
        }
        let conn = self.connection()?;
        // An intake conversation's session starts (or resumes) with its
        // snapshot and read-only tools.
        let intake = self.intake_launch(id).await?;
        // A resumed idea's first new prompt carries a fresh snapshot, and
        // a prompt after a GitHub write was answered says how it ended.
        if let Some(append) = intake.as_ref().and_then(|l| l.append.as_deref()) {
            prompt = format!("{}\n\n{append}", prompt.trim_end());
        }
        // A regular session is told how its proposal cards ended
        // ([`super::session_proposal`]).
        let cards = self.card_notes(id);
        if let Some(append) = cards.append.as_deref() {
            prompt = format!("{}\n\n{append}", prompt.trim_end());
        }
        let _claim;
        let (session, cwd, loaded, start) = {
            let mut inner = self.lock();
            let behind_held = inner
                .live
                .get(id)
                .is_some_and(|live| live.queued.iter().any(|q| q.held));
            let project = inner
                .agents
                .get(id)
                .and_then(|a| a.cwd.as_deref())
                .and_then(|cwd| link::project_for(Path::new(cwd), &inner.projects));
            let agent = Self::hosted(&mut inner, id)?;
            let mut start = Start {
                model: agent.model.clone(),
                mode: agent.permission_mode.clone(),
                model_picked: true,
                plan_exit: None,
            };
            // Resumed in plan mode, it leaves plan as a new session would.
            if start.mode.as_deref() == Some(PLAN) {
                start = start.with_plan_exit(project.and_then(|p| self.project_default_mode(p)));
            }
            // Sent while a turn runs, it waits behind it; sent to an idle
            // agent, it is taken at once and never shown as waiting. Sent
            // while replies are held (#388), it waits behind them, and an
            // idle agent stays idle until they go.
            let busy = agent.state.is_busy();
            let mid_turn = busy || behind_held;
            let found = (
                agent.session.clone(),
                agent.cwd.clone(),
                agent.loaded,
                start,
            );
            // A hand-off under way has stopped the session, or is about to:
            // a prompt now would start it again.
            if inner.handing_off.contains(id) {
                return Err(RpcError::invalid_params(format!(
                    "{id} is being handed off to a terminal"
                )));
            }
            // Its worktree is being rebased (or its branch merged): the agent
            // must not work in it meanwhile.
            if inner.reviewing.contains(id) {
                return Err(RpcError::invalid_params(format!(
                    "{id}'s branch is being merged, rebased or discarded; prompt it once that is done"
                )));
            }
            Self::check_not_restarting(&inner, now_ms())?;
            *inner.prompting.entry(id.to_owned()).or_default() += 1;
            _claim = Claim {
                service: self,
                id: id.to_owned(),
                kind: ClaimKind::Prompt,
            };
            let detail = one_line(&text, DETAIL_MAX)
                .or_else(|| notes_line.clone())
                .or_else(|| attachments_line(staged));
            // Queued before the host has it: Claude Code can report it
            // taken before the call returns.
            let shown = match &notes_line {
                Some(line) if text.trim().is_empty() => line.clone(),
                _ if text.trim().is_empty() => String::new(),
                _ => text.clone(),
            };
            let live = inner.live.entry(id.to_owned()).or_default();
            live.queue(&uuid, &shown, &text, mid_turn, now_ms());
            live.attach(&uuid, staged.iter().map(Sent::from).collect());
            if busy || !behind_held {
                self.apply_locked(
                    &mut inner,
                    id,
                    &Activity::Working { tool: None },
                    detail,
                    false,
                    now_ms(),
                );
            }
            found
        };

        // A start resumes it with its model and mode.
        // `text` is what the host keeps of it, to give back: the user's
        // own, without the notes or snapshot added to it.
        let mut resume = json!({"session": session, "cwd": cwd, "prompt": prompt,
            "resume": true, "uuid": uuid, "text": text});
        attached.add_to(&mut resume);
        let mut follow_up =
            json!({"session": session, "prompt": prompt, "uuid": uuid, "text": text});
        attached.add_to(&mut follow_up);
        start.add_to(&mut resume);
        if let Some(launch) = &intake {
            launch.add_to(&mut resume);
        }
        let result = if loaded {
            match Self::call_host(&conn, "agent.host.prompt", follow_up).await {
                // The session closed meanwhile: start it again.
                Err(err) if err.code == codes::NOT_FOUND => {
                    Self::call_host(&conn, "agent.host.spawn", resume).await
                }
                other => other,
            }
        } else {
            Self::call_host(&conn, "agent.host.spawn", resume).await
        };

        let mut inner = self.lock();
        match result {
            Ok(reply) => {
                if let Some(agent) = inner.agents.get_mut(id) {
                    agent.loaded = true;
                }
                if let Some(live) = inner.live.get_mut(id) {
                    live.sent(&uuid);
                    // Prompts are held to be edited: it waits behind them.
                    if reply.get("held").and_then(Value::as_bool) == Some(true) {
                        live.mark_held(&uuid);
                        self.publish(&mut inner);
                    }
                }
                drop(inner);
                if !sent.is_empty() {
                    self.mark_notes_sent(id, &sent, now_ms());
                }
                if !reviewed_sent.is_empty() {
                    on_the_way.armed = false;
                    self.handed_review_notes(id, &uuid);
                }
                if let Some(launch) = &intake {
                    self.note_intake_prompt(id, &text, launch, now_ms());
                }
                self.card_notes_sent(id, cards.count);
                self.note_prompt_model(id, &text);
                Ok(uuid.clone())
            }
            Err(err) => {
                if let Some(live) = inner.live.get_mut(id) {
                    live.unqueue(&uuid);
                }
                let detail = one_line(&err.message, DETAIL_MAX);
                self.apply_locked(&mut inner, id, &Activity::Failed, detail, false, now_ms());
                Err(err)
            }
        }
    }

    /// Takes back the prompts the agent's session ended without taking
    /// (`agent.prompt.unsent`): `{"prompts": [{"uuid", "text", "truncated",
    /// "attachments", "lost"}]}`, oldest first, each the whole text the
    /// user wrote (`truncated` when only its start was kept), the
    /// attachments still staged (as `agent.attachment.add` returns them),
    /// and the names of those that are not. They are no longer kept: whoever asks
    /// puts them back in a reply box.
    pub fn take_unsent(&self, id: &str) -> Result<Value, RpcError> {
        let mut inner = self.lock();
        Self::hosted(&mut inner, id)?;
        let unsent = inner
            .live
            .get_mut(id)
            .map(super::live::Live::take_unsent)
            .unwrap_or_default();
        if !unsent.is_empty() {
            self.publish(&mut inner);
        }
        drop(inner);
        // Its attachments go back to the reply box while still staged; the
        // others are named, as lost.
        let stage = self.attachments.get();
        let prompts: Vec<Value> = unsent
            .iter()
            .map(|q| {
                let (kept, lost): (Vec<_>, Vec<_>) = q
                    .attachments
                    .iter()
                    .map(|a| {
                        (
                            a,
                            a.id.as_deref().zip(stage).and_then(|(id, st)| st.get(id)),
                        )
                    })
                    .partition(|(_, staged)| staged.is_some());
                let kept: Vec<Staged> = kept.into_iter().filter_map(|(_, s)| s).collect();
                let lost: Vec<&str> = lost.into_iter().map(|(a, _)| a.name.as_str()).collect();
                json!({"uuid": q.uuid, "text": q.whole, "truncated": q.whole_truncated,
                    "attachments": kept, "lost": lost})
            })
            .collect();
        Ok(json!({ "prompts": prompts }))
    }

    /// Withdraws a prompt the agent has queued and not taken yet
    /// (`agent.prompt.cancel`). Returns whether it was withdrawn: false
    /// when the session had already taken it, or does not know it.
    pub async fn cancel_prompt(&self, id: &str, uuid: &str) -> Result<bool, RpcError> {
        let conn = self.connection()?;
        let (session, loaded) = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            (agent.session.clone(), agent.loaded)
        };
        if !loaded {
            return Err(RpcError::invalid_params(format!(
                "{id}'s session is not running: nothing waits in it"
            )));
        }
        let reply = Self::call_host(
            &conn,
            "agent.host.cancel",
            json!({"session": session, "uuid": uuid}),
        )
        .await?;
        let cancelled = reply.get("cancelled").and_then(Value::as_bool) == Some(true);
        if cancelled {
            let mut inner = self.lock();
            if inner
                .live
                .get_mut(id)
                .is_some_and(|live| live.withdraw(uuid))
            {
                self.publish(&mut inner);
            }
        }
        Ok(cancelled)
    }

    /// Holds a queued prompt the agent has not taken yet, to be edited
    /// (`agent.prompt.hold`, #388): it and every one after it are withdrawn
    /// from Claude Code and wait in the host, in their places, until
    /// [`Self::release_prompt`]. Returns `{"held": true, "text",
    /// "truncated"}` with what the user wrote of it, whole (`truncated`
    /// when only its start is known), or `{"held": false}` when the session
    /// had already taken it.
    pub async fn hold_prompt(&self, id: &str, uuid: &str) -> Result<Value, RpcError> {
        let conn = self.connection()?;
        if !self.host().features.iter().any(|f| f == HOLD_FEATURE) {
            return Err(RpcError::invalid_params(
                "the agent host is an older build that cannot edit a queued reply; \
                 it is restarted once no agent is busy",
            ));
        }
        let session = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            if !agent.loaded {
                return Err(RpcError::invalid_params(format!(
                    "{id}'s session is not running: nothing waits in it"
                )));
            }
            let session = agent.session.clone();
            // Before the host is asked: their `cancelled` may come first.
            let waits = inner
                .live
                .get_mut(id)
                .is_some_and(|live| live.hold_from(uuid));
            if !waits {
                return Ok(json!({ "held": false }));
            }
            self.publish(&mut inner);
            session
        };
        let reply = Self::call_host(
            &conn,
            "agent.host.hold",
            json!({"session": session, "uuid": uuid}),
        )
        .await;
        let mut inner = self.lock();
        let held = match &reply {
            Ok(r) => r.get("held").and_then(Value::as_bool) == Some(true),
            Err(_) => false,
        };
        let uuids: Vec<String> = reply
            .as_ref()
            .ok()
            .and_then(|r| r.get("uuids"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let renamed = reply.as_ref().ok().map(renames).unwrap_or_default();
        if let Some(live) = inner.live.get_mut(id) {
            // What the host still holds, whatever its answer; unknown when
            // the call failed.
            match &reply {
                Ok(_) => live.set_held(&uuids),
                Err(_) => live.hold_unknown(),
            }
            for (old, new) in &renamed {
                live.rename(old, new, None);
            }
        }
        for (old, new) in &renamed {
            Self::rename_review_notes(&mut inner, id, old, new);
        }
        let whole = inner.live.get(id).and_then(|live| live.whole(uuid));
        self.publish(&mut inner);
        drop(inner);
        reply?;
        match (held, whole) {
            (true, Some((text, truncated))) => {
                Ok(json!({"held": true, "text": text, "truncated": truncated}))
            }
            _ => Ok(json!({ "held": false })),
        }
    }

    /// Sends the agent's held prompts again, in order, in their places
    /// (`agent.prompt.release`, #388): the one `uuid` with `text`, the
    /// user's own, in place of what they wrote, when given (the notes,
    /// snapshot and attachments it carried stay). Each goes under a new
    /// uuid, which takes the old one's place in `live.queued`.
    pub async fn release_prompt(
        &self,
        id: &str,
        uuid: &str,
        text: Option<String>,
    ) -> Result<(), RpcError> {
        let conn = self.connection()?;
        if let Some(text) = text.as_deref().filter(|t| !t.trim().is_empty()) {
            check_prompt(text)?;
        }
        let session = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            let session = agent.session.clone();
            if !inner.live.get(id).is_some_and(|live| live.is_held(uuid)) {
                return Err(RpcError::not_found(format!("{id} holds no reply {uuid}")));
            }
            session
        };
        let mut params = json!({"session": session, "uuid": uuid});
        if let Some(text) = &text {
            params["text"] = json!(text);
            // The references the edited text makes, in place of the ones
            // the old text made ([`super::session_refs`]).
            params["refs"] = json!(self.session_ref_blocks(id, text).join("\n\n"));
        }
        let reply = Self::call_host(&conn, "agent.host.release", params).await?;
        let renamed = renames(&reply);
        let mut inner = self.lock();
        if let Some(live) = inner.live.get_mut(id) {
            for (old, new) in &renamed {
                let edited = text.as_deref().filter(|_| old == uuid).map(|t| {
                    let shown = if !t.trim().is_empty() {
                        t
                    } else if live.attachments_of(old) {
                        ""
                    } else {
                        "Notes"
                    };
                    (t, shown)
                });
                live.rename(old, new, edited);
            }
        }
        for (old, new) in &renamed {
            Self::rename_review_notes(&mut inner, id, old, new);
        }
        self.publish(&mut inner);
        drop(inner);
        match reply.get("error").and_then(Value::as_str) {
            Some(err) => Err(RpcError::internal(err.to_owned())),
            None => Ok(()),
        }
    }

    /// Moves a queued prompt the agent has not taken yet to place `to`
    /// among those not taken, oldest 0 (`agent.prompt.move`, #389). Claude
    /// Code cannot reorder its queue: the host withdraws every prompt from
    /// the earlier of the two places on and sends them again in the new
    /// order, each under a new uuid in its row; held ones (being edited)
    /// stay held, in the new order. Returns `{"moved": bool}`: false when
    /// the session had taken it, or one it would pass.
    pub async fn move_prompt(&self, id: &str, uuid: &str, to: usize) -> Result<Value, RpcError> {
        let conn = self.connection()?;
        if !self.host().features.iter().any(|f| f == MOVE_FEATURE) {
            return Err(RpcError::invalid_params(
                "the agent host is an older build that cannot move a queued reply; \
                 it is restarted once no agent is busy",
            ));
        }
        let session = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            if !agent.loaded {
                return Err(RpcError::invalid_params(format!(
                    "{id}'s session is not running: nothing waits in it"
                )));
            }
            let session = agent.session.clone();
            let Some(live) = inner.live.get_mut(id) else {
                return Ok(json!({ "moved": false }));
            };
            match live.move_from(uuid, to) {
                None => return Ok(json!({ "moved": false })),
                Some(None) => return Ok(json!({ "moved": true })),
                // Before the host is asked: their `cancelled` may come
                // first.
                Some(Some(from)) => {
                    live.hold_from(&from);
                }
            }
            self.publish(&mut inner);
            session
        };
        let reply = Self::call_host(
            &conn,
            "agent.host.move",
            json!({"session": session, "uuid": uuid, "to": to}),
        )
        .await;
        let mut inner = self.lock();
        let strings = |key: &str| -> Vec<String> {
            reply
                .as_ref()
                .ok()
                .and_then(|r| r.get(key))
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        let moved = reply
            .as_ref()
            .is_ok_and(|r| r.get("moved").and_then(Value::as_bool) == Some(true));
        let (order, held) = (strings("order"), strings("uuids"));
        let renamed = reply.as_ref().ok().map(renames).unwrap_or_default();
        if let Some(live) = inner.live.get_mut(id) {
            match &reply {
                Ok(_) => live.set_held(&held),
                Err(_) => live.hold_unknown(),
            }
            if moved {
                live.reorder(&order);
            }
            // Sent again: in its place, whatever that is now. A rename
            // clears its held mark, which `set_held` gave it.
            for (old, new) in &renamed {
                live.rename(old, new, None);
            }
        }
        for (old, new) in &renamed {
            Self::rename_review_notes(&mut inner, id, old, new);
        }
        self.publish(&mut inner);
        drop(inner);
        let reply = reply?;
        match reply.get("error").and_then(Value::as_str) {
            Some(err) if moved => Err(RpcError::internal(err.to_owned())),
            _ => Ok(json!({ "moved": moved })),
        }
    }

    /// Delivers a message the agent holds from another session
    /// (`agent.held.deliver`): the person's own answer to its hold. Returns
    /// what Claude Code says became of it (`delivered`, `waiting`,
    /// `not-decidable`, `gone`, ...); the hold's own news follows as a
    /// `peer_message_hold` message.
    pub async fn deliver_held(&self, id: &str, key: &str) -> Result<String, RpcError> {
        let conn = self.connection()?;
        let (session, held) = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            if !agent.loaded {
                return Err(RpcError::invalid_params(format!(
                    "{id}'s session is not running: it holds nothing"
                )));
            }
            let session = agent.session.clone();
            let held = inner
                .live
                .get(id)
                .and_then(|live| live.held.iter().find(|h| h.key == key))
                .cloned()
                .ok_or_else(|| RpcError::not_found(format!("{id} holds no message {key}")))?;
            (session, held)
        };
        if !held.can_deliver {
            return Err(RpcError::invalid_params(format!(
                "a setting holds the message from {}: change crossSessionInbound to let it in",
                held.from
            )));
        }
        let reply = Self::call_host(
            &conn,
            "agent.host.deliver",
            json!({"session": session, "holdId": held.hold_id}),
        )
        .await?;
        Ok(reply
            .get("outcome")
            .and_then(Value::as_str)
            .unwrap_or("delivered")
            .to_owned())
    }

    /// Stops a hosted agent's turn. The session stays open for the next
    /// prompt.
    pub async fn interrupt(&self, id: &str) -> Result<(), RpcError> {
        // Without a host, strata cannot know whether a turn still runs.
        let conn = self.connection()?;
        let (session, loaded) = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            (agent.session.clone(), agent.loaded)
        };
        if loaded {
            Self::call_host(&conn, "agent.host.interrupt", json!({"session": session})).await?;
            // Whatever the turn was waiting on is denied with it.
            self.deny_all(id, "The user interrupted the turn.").await;
        }
        let mut inner = self.lock();
        if inner.agents.get(id).is_some_and(|a| a.state.is_busy()) {
            self.apply_locked(
                &mut inner,
                id,
                &Activity::Interrupted,
                None,
                false,
                now_ms(),
            );
        }
        Ok(())
    }

    /// Closes a hosted agent's session in the host, interrupting a turn
    /// that is running. The agent stays, with its conversation: the next
    /// prompt resumes it.
    pub async fn stop(&self, id: &str) -> Result<(), RpcError> {
        // Without a host, strata cannot tell whether the session is still
        // open. (`agent.forget` works without one: a forgotten session the
        // host still has is stopped when it attaches.)
        let conn = self.connection()?;
        let (session, loaded) = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            (agent.session.clone(), agent.loaded)
        };
        if loaded {
            Self::call_host(&conn, "agent.host.stop", json!({"session": session})).await?;
        }
        let mut inner = self.lock();
        self.drop_requests_locked(&mut inner, id);
        self.end_live_locked(&mut inner, id, now_ms());
        if let Some(agent) = inner.agents.get_mut(id) {
            agent.loaded = false;
            if agent.state.is_busy() {
                self.apply_locked(
                    &mut inner,
                    id,
                    &Activity::Interrupted,
                    None,
                    false,
                    now_ms(),
                );
            }
        }
        self.publish(&mut inner);
        Ok(())
    }

    /// Hands a hosted agent's session over to a terminal: stops it in the
    /// host, makes it a terminal agent (watched through its hooks from now
    /// on, under the same id) and opens a terminal in its worktree running
    /// `claude --resume <session>`.
    ///
    /// The session is stopped before anything else, so two processes never
    /// drive it. That needs the host, unless it has been gone for
    /// [`HOST_GRACE_MS`]: then its sessions went with it, and one it still
    /// reports when it comes back is stopped, as it belongs to no hosted
    /// agent. If the terminal cannot be opened, the agent stays hosted
    /// (stopped: the next prompt resumes it).
    ///
    /// The hand-off is one change to the agent: `hosted` cleared and
    /// `handed_off_at` set, together. It is one way: nothing makes the agent
    /// hosted again, and if the terminal fails to open after the session
    /// has reported through hooks, the hand-off stands.
    pub async fn hand_off(&self, id: &str) -> Result<HandedOff, RpcError> {
        let opener = self
            .terminals
            .get()
            .cloned()
            .ok_or_else(|| RpcError::internal("strata-core cannot open terminals"))?;
        let _claim;
        let (session, cwd) = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            let cwd = agent
                .cwd
                .clone()
                .ok_or_else(|| RpcError::internal(format!("{id} has no directory")))?;
            if agent.intake.is_some() {
                return Err(RpcError::invalid_params(format!(
                    "{id} is a project's intake conversation, which stays in strata"
                )));
            }
            let session = agent.session.clone();
            // A prompt (or the spawn) on its way could start the session
            // again after the stop below.
            if inner.prompting.contains_key(id) {
                return Err(RpcError::invalid_params(format!(
                    "a prompt is on its way to {id}; hand it off once it is sent"
                )));
            }
            // Claude Code keeps no queued reply across the stop below: it
            // would be lost, and a terminal tab has no reply box to put it
            // back in.
            if inner.live.get(id).is_some_and(super::live::Live::waiting) {
                return Err(RpcError::invalid_params(format!(
                    "{id} has replies waiting for it; cancel them, or hand it off once it has taken them"
                )));
            }
            if inner.reviewing.contains(id) {
                return Err(RpcError::invalid_params(format!(
                    "{id}'s branch is being merged, rebased or discarded; hand it off once that is done"
                )));
            }
            if !inner.handing_off.insert(id.to_owned()) {
                return Err(RpcError::invalid_params(format!(
                    "{id} is being handed off already"
                )));
            }
            _claim = Claim {
                service: self,
                id: id.to_owned(),
                kind: ClaimKind::HandOff,
            };
            (session, cwd)
        };
        match self.connection() {
            Ok(_) => self.stop(id).await?,
            Err(err) if !self.host_lost(now_ms()) => return Err(err),
            Err(_) => {}
        }

        let now = now_ms();
        let project = {
            let mut inner = self.lock();
            // Gone or handed off meanwhile.
            if Self::hosted(&mut inner, id)?.state.is_busy() {
                self.apply_locked(&mut inner, id, &Activity::Interrupted, None, false, now);
            }
            let Some(agent) = inner.agents.get_mut(id) else {
                return Err(RpcError::not_found(format!("no agent {id}")));
            };
            agent.hosted = false;
            agent.loaded = false;
            agent.handed_off_at = Some(now);
            // strata cannot prompt it in a terminal: no resume at reset.
            agent.resume_at = None;
            agent.seen_at = now;
            let agent = agent.clone();
            self.save(&agent);
            // Nothing it asked may wait on a session the host no longer
            // runs. The stop dropped its requests, unless the host was gone
            // (its sessions, and what they asked, went with it).
            self.drop_requests_locked(&mut inner, id);
            let project = self.info(&mut inner, &agent).project_id;
            self.publish(&mut inner);
            project
        };

        let command = vec![self.claude(), "--resume".to_owned(), session];
        let opened = opener
            .open(project, PathBuf::from(&cwd), command.clone())
            .await;
        if let Err(err) = opened {
            // Undone only if nothing has reported since: a hook after the
            // flip means a terminal (or the closing hosted process) has
            // written to the session, and the hand-off stands. A handed-off
            // agent never becomes hosted again.
            let mut inner = self.lock();
            let undone = match inner
                .agents
                .get_mut(id)
                .filter(|a| a.handed_off_at == Some(now) && a.seen_at <= now)
            {
                Some(agent) => {
                    agent.hosted = true;
                    agent.handed_off_at = None;
                    let agent = agent.clone();
                    self.save(&agent);
                    self.publish(&mut inner);
                    true
                }
                None => false,
            };
            if !undone {
                // Handed off all the same: its design and review notes go
                // with the hosting.
                self.close_design_locked(&mut inner, id);
                self.drop_review_notes_locked(&mut inner, id);
                self.drop_card_locked(&mut inner, id);
                self.publish(&mut inner);
            }
            let outcome = if undone {
                "stays hosted, stopped"
            } else {
                "is handed off already"
            };
            return Err(RpcError::new(
                err.code,
                format!("cannot open a terminal ({}); {id} {outcome}", err.message),
            ));
        }
        // Notes go to the agent with a prompt, which a terminal agent
        // never gets from strata: its design closes, and its review notes
        // go.
        {
            let mut inner = self.lock();
            let design = self.close_design_locked(&mut inner, id);
            let card = self.drop_card_locked(&mut inner, id);
            if self.drop_review_notes_locked(&mut inner, id) || design || card {
                self.publish(&mut inner);
            }
        }
        tracing::info!("handed {id} off to a terminal in {cwd}");
        Ok(HandedOff {
            agent: id.to_owned(),
            cwd,
            command,
        })
    }

    /// Opens hand-offs' terminals with `opener`. Only the first call counts.
    pub fn use_terminals(&self, opener: Arc<dyn TerminalOpener>) {
        let _ = self.terminals.set(opener);
    }

    /// Runs `program` for Claude Code in a hand-off's terminal instead of
    /// `claude` on `PATH`. Only the first call counts.
    pub fn use_claude(&self, program: String) {
        let _ = self.claude.set(program);
    }

    fn claude(&self) -> String {
        self.claude
            .get()
            .cloned()
            .unwrap_or_else(|| "claude".into())
    }

    /// `agent.forget`: a hosted agent's session is stopped first (if the
    /// host is there to do it), so nothing keeps running unseen.
    ///
    /// A hosted session the user closes this way, with its worktree kept,
    /// can be reopened (`agent.reopen`); one handed off to a terminal
    /// cannot: its `claude --resume` may still run there.
    pub async fn forget_agent(&self, id: &str) -> Result<(), RpcError> {
        let (loaded, reopenable, transcript) = {
            let inner = self.lock();
            inner.agents.get(id).map_or((false, false, None), |a| {
                (
                    a.hosted && a.loaded,
                    a.hosted && a.handed_off_at.is_none() && a.intake.is_none(),
                    (a.hosted && a.intake.is_none())
                        .then(|| self.messages.locator(id, &a.session, a.cwd.as_deref())),
                )
            })
        };
        if loaded {
            if let Err(err) = self.stop(id).await {
                tracing::warn!("cannot stop {id} before forgetting it: {}", err.message);
            }
        }
        // What it said last, for search (`conversations`).
        if let Some(locator) = transcript {
            self.index_in_background(id.to_owned(), locator);
        }
        let mut inner = self.lock();
        if !self.forget_locked(&mut inner, id) {
            return Err(RpcError::not_found(format!("no agent {id}")));
        }
        if reopenable {
            if let Some(w) = inner.worktrees.get_mut(id) {
                w.closed_with.reopenable = Some(true);
                if let Err(err) = worktree::save(&self.store.conn(), w) {
                    tracing::warn!("cannot save the worktree {}: {err}", w.path);
                }
            }
        }
        Ok(())
    }

    /// Stops sessions the host runs that strata does not know.
    pub async fn stop_orphans(&self, sessions: Vec<String>) {
        let Ok(conn) = self.connection() else {
            return;
        };
        for session in sessions {
            tracing::info!("stopping unknown hosted session {session}");
            if let Err(err) =
                Self::call_host(&conn, "agent.host.stop", json!({"session": session})).await
            {
                tracing::warn!("cannot stop hosted session {session}: {}", err.message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_ids_are_v4_uuids() {
        let id = new_session_id().unwrap();
        let parts: Vec<&str> = id.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12]
        );
        assert!(parts[2].starts_with('4'));
        assert!(matches!(&parts[3][..1], "8" | "9" | "a" | "b"));
        assert_ne!(id, new_session_id().unwrap());
    }
}
