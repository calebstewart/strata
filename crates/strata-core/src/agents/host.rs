//! Agents strata runs itself, through the agent host.
//!
//! The host is one process (the Agent SDK sidecar, `sidecar/`) that runs
//! every hosted Claude Code session. It connects to strata-core's socket like
//! any client and calls `agent.host.attach`; from then on strata-core sends
//! it requests down the same connection (`agent.host.spawn`, `.prompt`,
//! `.interrupt`, `.stop`) and it reports back with `agent.host.message` (each
//! SDK message, mapped onto the state machine by [`super::sdk`]) and
//! `agent.host.closed`. docs/protocol.md has the methods.
//!
//! A hosted agent's id is `claude-code:<session>`, the same id its hooks
//! would give it: Claude Code's hooks still run inside hosted sessions (the
//! user's settings install them), and the service ignores them for a hosted
//! agent, so no turn is counted twice. A hand-off to a terminal (#67) only
//! has to clear `hosted` for the hooks to take over the same agent.
//!
//! Restarts. Hosted agents are stored like the others, with `hosted` set;
//! whether a session is open in the host (`loaded`) is not, because the host
//! says so itself when it attaches:
//!
//! - **strata-core restarts**: the host keeps running its sessions and
//!   reconnects. Its attach lists each open session, whether a turn is
//!   running and the last turn's result, so the agents catch up on what they
//!   did meanwhile.
//! - **The host restarts**: its sessions died with it (systemd stops the
//!   whole unit). It attaches with none; an agent that was mid-turn fails,
//!   the others stay as they were, and the next prompt resumes the session
//!   from its transcript.
//! - **No host comes back**: after [`HOST_GRACE_MS`] without one, agents
//!   still mid-turn fail (`sweep`).
//! - A session the host reports that strata does not know (forgotten while
//!   the host was away) is stopped, so nothing runs that nobody can see.

use std::sync::{Arc, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};

use super::adapter::util::one_line;
use super::claude_code::DETAIL_MAX;
use super::machine::{Activity, Agent, AgentState};
use super::{now_ms, sdk, store, AgentService, EventResult, Inner, Transition, MAX_AGENTS};
use crate::rpc::{HandlerFuture, Peer};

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
}

/// The host on the other end of a socket connection.
pub struct PeerHost(pub Arc<Peer>);

impl HostConnection for PeerHost {
    fn call(&self, method: &'static str, params: Value) -> HandlerFuture {
        let peer = self.0.clone();
        Box::pin(async move { peer.request(method, params).await })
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
}

impl HostSlot {
    pub(super) fn detached(now: i64) -> Self {
        Self {
            conn: None,
            generation: 0,
            detached_since: Some(now),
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
}

/// What `agent.spawn` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Spawned {
    pub agent: String,
    pub session: String,
}

fn unavailable() -> RpcError {
    RpcError::new(
        codes::AGENT_HOST_UNAVAILABLE,
        "the agent host is not running (strata-sidecar.service)",
    )
}

fn hosted_id(session: &str) -> String {
    format!("{HOSTED_ADAPTER}:{session}")
}

/// A random (version 4) UUID, the form Claude Code's session ids take.
fn new_session_id() -> Result<String, RpcError> {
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

impl AgentService {
    fn host(&self) -> MutexGuard<'_, HostSlot> {
        self.host.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn connection(&self) -> Result<Arc<dyn HostConnection>, RpcError> {
        self.host().conn.clone().ok_or_else(unavailable)
    }

    /// No host has been attached for [`HOST_GRACE_MS`].
    pub(super) fn host_lost(&self, now: i64) -> bool {
        self.host()
            .detached_since
            .is_some_and(|since| now - since >= HOST_GRACE_MS)
    }

    async fn call_host(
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
    fn apply_locked(
        &self,
        inner: &mut Inner,
        id: &str,
        activity: &Activity,
        detail: Option<String>,
        subagent: bool,
        now: i64,
    ) -> Option<AgentState> {
        let agent = inner.agents.get_mut(id)?;
        let from = agent.apply(activity, detail, subagent, now);
        let agent = agent.clone();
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

    fn save(&self, agent: &Agent) {
        if let Err(err) = store::save(&self.store.conn(), agent) {
            tracing::warn!("cannot save agent {}: {err}", agent.id);
        }
    }

    /// The hosted agent `id`, or why there is none.
    fn hosted<'a>(inner: &'a mut Inner, id: &str) -> Result<&'a mut Agent, RpcError> {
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
    /// open. Returns the attachment's generation, for [`host_detach`], and
    /// the sessions strata does not know, which the caller stops.
    ///
    /// [`host_detach`]: Self::host_detach
    pub fn host_attach(
        &self,
        conn: Arc<dyn HostConnection>,
        sessions: Vec<HostedSession>,
        now: i64,
    ) -> Result<(u64, Vec<String>), RpcError> {
        let generation = {
            let mut host = self.host();
            if host.conn.is_some() {
                return Err(RpcError::invalid_params(
                    "another agent host is attached already",
                ));
            }
            host.generation += 1;
            host.conn = Some(conn);
            host.detached_since = None;
            host.generation
        };

        let mut inner = self.lock();
        let mut orphans = Vec::new();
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
                }
                Some(_) => {}
                None => {
                    if let Some(agent) = inner.agents.get_mut(&id) {
                        agent.loaded = false;
                    }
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
        }
        self.publish(&mut inner);
        tracing::info!(
            "agent host attached with {} session(s), {} unknown",
            sessions.len(),
            orphans.len()
        );
        Ok((generation, orphans))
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
    }

    /// One SDK message from a hosted session.
    pub fn host_message(
        &self,
        session: &str,
        message: &Value,
        now: i64,
    ) -> Result<EventResult, RpcError> {
        let id = hosted_id(session);
        let mut inner = self.lock();
        let agent = Self::hosted(&mut inner, &id)?;
        agent.loaded = true;
        if let Some(obs) = sdk::interpret(message) {
            self.apply_locked(
                &mut inner,
                &id,
                &obs.activity,
                obs.detail,
                obs.subagent,
                now,
            );
        }
        let state = inner.agents.get(&id).map(|a| a.state);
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
        let agent = Self::hosted(&mut inner, &id)?;
        agent.loaded = false;
        if agent.state.is_busy() {
            let detail = error
                .as_deref()
                .and_then(|e| one_line(e, DETAIL_MAX))
                .unwrap_or_else(|| "the session ended in the middle of a turn".into());
            self.apply_locked(&mut inner, &id, &Activity::Failed, Some(detail), false, now);
        }
        Ok(())
    }

    // ---- Clients' side: spawn, prompt, interrupt, stop ----

    /// Starts a new hosted agent in `cwd`, with a first prompt if given.
    pub async fn spawn(&self, cwd: String, prompt: Option<String>) -> Result<Spawned, RpcError> {
        if !cwd.starts_with('/') || !std::path::Path::new(&cwd).is_dir() {
            return Err(RpcError::invalid_params(format!(
                "{cwd} is not an absolute directory"
            )));
        }
        if let Some(prompt) = &prompt {
            check_prompt(prompt)?;
        }
        let conn = self.connection()?;
        let session = new_session_id()?;
        let id = hosted_id(&session);
        let now = now_ms();
        {
            let mut inner = self.lock();
            if inner.agents.len() >= MAX_AGENTS {
                return Err(RpcError::invalid_params(format!(
                    "too many agents (at most {MAX_AGENTS})"
                )));
            }
            let mut agent = Agent::new(HOSTED_ADAPTER, &session, now);
            agent.hosted = true;
            agent.cwd = Some(cwd.clone());
            let detail = prompt.as_deref().and_then(|p| one_line(p, DETAIL_MAX));
            if prompt.is_some() {
                agent.apply(&Activity::Working { tool: None }, detail, false, now);
            }
            self.save(&agent);
            inner.agents.insert(id.clone(), agent.clone());
            let info = self.info(&mut inner, &agent);
            let _ = self.transitions.send(Transition {
                agent: info,
                from: None,
                to: Some(agent.state),
            });
            self.publish(&mut inner);
        }

        let params = json!({"session": session, "cwd": cwd, "prompt": prompt, "resume": false});
        match Self::call_host(&conn, "agent.host.spawn", params).await {
            Ok(_) => {
                if let Some(agent) = self.lock().agents.get_mut(&id) {
                    agent.loaded = true;
                }
                tracing::info!("spawned hosted agent {id} in {cwd}");
                Ok(Spawned { agent: id, session })
            }
            Err(err) => {
                // Nothing started: the agent never existed.
                self.forget_locked(&mut self.lock(), &id);
                Err(err)
            }
        }
    }

    /// Sends a hosted agent a prompt: a follow-up, or the first one after
    /// its session was stopped (which resumes it).
    pub async fn prompt(&self, id: &str, prompt: String) -> Result<(), RpcError> {
        check_prompt(&prompt)?;
        let conn = self.connection()?;
        let (session, cwd, loaded) = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            let found = (agent.session.clone(), agent.cwd.clone(), agent.loaded);
            let detail = one_line(&prompt, DETAIL_MAX);
            self.apply_locked(
                &mut inner,
                id,
                &Activity::Working { tool: None },
                detail,
                false,
                now_ms(),
            );
            found
        };

        let resume = json!({"session": session, "cwd": cwd, "prompt": prompt, "resume": true});
        let result = if loaded {
            match Self::call_host(
                &conn,
                "agent.host.prompt",
                json!({"session": session, "prompt": prompt}),
            )
            .await
            {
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
            Ok(_) => {
                if let Some(agent) = inner.agents.get_mut(id) {
                    agent.loaded = true;
                }
                Ok(())
            }
            Err(err) => {
                let detail = one_line(&err.message, DETAIL_MAX);
                self.apply_locked(&mut inner, id, &Activity::Failed, detail, false, now_ms());
                Err(err)
            }
        }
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
        Ok(())
    }

    /// `agent.forget`: a hosted agent's session is stopped first (if the
    /// host is there to do it), so nothing keeps running unseen.
    pub async fn forget_agent(&self, id: &str) -> Result<(), RpcError> {
        let loaded = self
            .lock()
            .agents
            .get(id)
            .is_some_and(|a| a.hosted && a.loaded);
        if loaded {
            if let Err(err) = self.stop(id).await {
                tracing::warn!("cannot stop {id} before forgetting it: {}", err.message);
            }
        }
        self.forget(id)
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
