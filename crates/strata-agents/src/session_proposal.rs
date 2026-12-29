//! Session proposals: a regular hosted session proposes another session,
//! as a project's intake orchestrator does ([`super::intake`]), so a
//! long-running session can act as the orchestrator for a group of issues
//! and split work off into sessions of their own.
//!
//! - **The tools** reach strata-core as `agent.host.session {session,
//!   action, ...}`, from the sidecar's `strata` MCP server, which every
//!   regular hosted session has (beside the design tools). Only a regular
//!   session in a project may call it: an intake conversation has its own
//!   (`agent.host.intake`, which in turn refuses every other session). None
//!   creates, starts or removes anything: `get_snapshot` (the project's
//!   snapshot, [`super::intake::Snapshot`], with the caller and the
//!   sessions its cards started marked), `get_brief` and `search_history`
//!   read, and `propose_session` only publishes a [`Proposal`] on the
//!   caller's own card, which a second proposal replaces.
//! - **One card per session** ([`Card`], `session_proposals`,
//!   `store/migrations/0050_session_proposals.sql`), published as the
//!   agent's `proposal` in the `agents` part, so two sessions never
//!   overwrite each other's. It goes with its agent (forgotten or handed
//!   off).
//! - **Start** is the user's: `agent.proposal.start` spawns the session as
//!   `agent.spawn` does in the project's main checkout, with the card as the
//!   user edited it, records the proposer in the new brief, and spends the
//!   card. The proposing session goes on: unlike an intake conversation it
//!   does not end. `agent.proposal.dismiss` closes the card. The agent
//!   host's connection can call neither, so nothing an agent says starts a
//!   session.
//! - **Notes**: how a card ended (started, with the new session's branch,
//!   or closed) is told to the proposing session with its next prompt, as a
//!   tagged block ([`super::receipts`]), and stored until then.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::design::quote;
use super::host::{hosted_id, Spawned};
use super::intake::Proposal;
use super::model::Start;
use super::{archive, brief, now_ms, receipts, worktree, AgentService, Inner};
use strata_base::rpc::{Peer, Registry};

/// One session's card and what its next prompt is to tell it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Card {
    /// The proposal shown, until it is started or closed.
    pub proposal: Option<Proposal>,
    /// Blocks for the next prompt ([`receipts::started_block`],
    /// [`receipts::proposal_block`]), oldest first.
    pub notes: Vec<String>,
}

impl Card {
    fn is_empty(&self) -> bool {
        self.proposal.is_none() && self.notes.is_empty()
    }
}

// ---- The store ----

pub(super) fn load(conn: &Connection) -> rusqlite::Result<BTreeMap<String, Card>> {
    let mut out = BTreeMap::new();
    let mut stmt = conn.prepare("SELECT agent, proposal, notes FROM session_proposals")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (agent, proposal, notes) = row?;
        let card = Card {
            proposal: proposal.and_then(|p| serde_json::from_str(&p).ok()),
            notes: serde_json::from_str(&notes).unwrap_or_default(),
        };
        if !card.is_empty() {
            out.insert(agent, card);
        }
    }
    Ok(out)
}

fn save(conn: &Connection, agent: &str, card: &Card) -> rusqlite::Result<()> {
    if card.is_empty() {
        return delete(conn, agent);
    }
    let proposal = card
        .proposal
        .as_ref()
        .and_then(|p| serde_json::to_string(p).ok());
    let notes = serde_json::to_string(&card.notes).unwrap_or_else(|_| "[]".into());
    conn.execute(
        "INSERT OR REPLACE INTO session_proposals (agent, proposal, notes) VALUES (?1, ?2, ?3)",
        params![agent, proposal, notes],
    )?;
    Ok(())
}

pub(super) fn delete(conn: &Connection, agent: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM session_proposals WHERE agent = ?1", [agent])?;
    Ok(())
}

/// What a regular session's prompt carries of its card's notes, and how
/// many, to drop once the host has it.
pub(super) struct CardNotes {
    pub append: Option<String>,
    pub count: usize,
}

impl AgentService {
    /// The regular hosted session `session`: its agent id, project and the
    /// project's main checkout. Refused for an intake conversation and for
    /// a session in no project.
    fn proposing(&self, session: &str) -> Result<(String, i64, String), RpcError> {
        let id = hosted_id(session);
        let mut inner = self.lock();
        let agent = Self::hosted(&mut inner, &id)?.clone();
        if agent.intake.is_some() {
            return Err(RpcError::invalid_params(format!(
                "{id} is a project's intake conversation: it has the intake tools"
            )));
        }
        let project = self.info(&mut inner, &agent).project_id.ok_or_else(|| {
            RpcError::invalid_params(format!(
                "{id} is not in a strata project: there is nowhere to start a session"
            ))
        })?;
        let repo = inner
            .projects
            .iter()
            .find(|p| p.id == project)
            .map(|p| p.path.clone())
            .ok_or_else(|| RpcError::not_found(format!("no project {project}")))?;
        Ok((id, project, repo))
    }

    /// `agent.host.session`: a regular session's agent calls one of its
    /// proposal tools (the sidecar's `strata` MCP server). Each reads, or
    /// (`propose_session`) only publishes the session's own card; none
    /// spawns.
    pub async fn host_session(&self, p: HostSessionParams) -> Result<Value, RpcError> {
        let (id, project, repo) = self.proposing(&p.session)?;
        match p.action.as_str() {
            "get_snapshot" => {
                // No fetch: a read the agent may call often should not wait
                // on the network (spawns and intake fetch).
                let mut snapshot = self
                    .build_snapshot(project, Path::new(&repo), false)
                    .await?;
                {
                    let inner = self.lock();
                    self.settle_snapshot_locked(&inner, project, &mut snapshot);
                }
                Ok(json!({"snapshot": snapshot.render_for(Some(&id))}))
            }
            "get_brief" => {
                let key = p
                    .agent
                    .as_deref()
                    .map(str::trim)
                    .filter(|k| !k.is_empty())
                    .ok_or_else(|| RpcError::invalid_params("get_brief needs an agent"))?;
                let b = self.project_brief(project, key)?;
                Ok(json!({
                    "agent": b.agent,
                    "title": b.title,
                    "branch": b.branch,
                    "brief": b.brief,
                    "createdAt": b.created_at,
                    "proposedBy": b.proposer,
                }))
            }
            "search_history" => {
                let search = archive::Search {
                    query: p.query.clone().unwrap_or_default(),
                    since: p.since.clone().filter(|d| !d.trim().is_empty()),
                    until: p.until.clone().filter(|d| !d.trim().is_empty()),
                    kind: p.kind.clone(),
                };
                let (hits, text) = self.search_history(project, search).await?;
                Ok(json!({"hits": hits, "text": text}))
            }
            "propose_session" => {
                let field = |v: &Option<String>, name: &str| {
                    v.clone()
                        .ok_or_else(|| RpcError::invalid_params(format!("{name} is missing")))
                };
                let proposal = Proposal::checked(
                    &field(&p.title, "title")?,
                    &field(&p.branch, "branch")?,
                    &field(&p.brief, "brief")?,
                    p.model.as_deref(),
                    p.plan.unwrap_or(false).then_some("plan"),
                    now_ms(),
                )?;
                self.check_branch_free(repo, &proposal.branch).await?;
                let mut inner = self.lock();
                if inner.card_starting.contains(&id) {
                    return Err(RpcError::invalid_params(
                        "the user is starting your last proposal: propose again once it has started",
                    ));
                }
                Self::hosted(&mut inner, &id)?;
                inner.cards.entry(id.clone()).or_default().proposal = Some(proposal.clone());
                self.save_card_locked(&inner, &id);
                self.publish(&mut inner);
                tracing::info!("{id} proposed a session on {}", proposal.branch);
                Ok(serde_json::to_value(proposal).unwrap_or_default())
            }
            other => Err(RpcError::invalid_params(format!(
                "unknown session action {other:?}"
            ))),
        }
    }

    /// `branch` is free in the repository `repo`: no branch, worktree or
    /// directory has its name, so a Start with it will not fail on it.
    pub(super) async fn check_branch_free(
        &self,
        repo: String,
        branch: &str,
    ) -> Result<(), RpcError> {
        let taken: Vec<PathBuf> = {
            let inner = self.lock();
            inner
                .worktrees
                .values()
                .map(|w| PathBuf::from(&w.path))
                .collect()
        };
        let git = self.git();
        let name = branch.to_owned();
        let free = tokio::task::spawn_blocking(move || {
            worktree::name_free(&git, Path::new(&repo), &name, &taken)
        })
        .await
        .map_err(|e| RpcError::internal(format!("propose_session failed: {e}")))?;
        if !free {
            return Err(RpcError::invalid_params(format!(
                "the branch {branch:?} is taken in this repository (a branch, a worktree or a \
                 directory); propose another"
            )));
        }
        Ok(())
    }

    /// `agent.proposal.start`: the user pressed Start on agent `id`'s card,
    /// whose values (as they edited them) are `card`. Spawns the session in
    /// the project's main checkout as `agent.spawn` does, records `id` as
    /// its proposer, spends the card and tells `id` with its next prompt. A
    /// failed spawn changes nothing: the card stays.
    pub async fn start_card(&self, id: &str, card: Proposal) -> Result<Spawned, RpcError> {
        let session = id.strip_prefix("claude-code:").unwrap_or(id);
        let (_, _, repo) = self.proposing(session)?;
        let proposed_at = {
            let mut inner = self.lock();
            let inner = &mut *inner;
            let proposed_at = inner
                .cards
                .get(id)
                .and_then(|c| c.proposal.as_ref())
                .map(|p| p.proposed_at)
                .ok_or_else(|| RpcError::invalid_params(format!("{id} has no proposal card")))?;
            if !inner.card_starting.insert(id.to_owned()) {
                return Err(RpcError::invalid_params(format!(
                    "{id}'s proposal is being started already"
                )));
            }
            proposed_at
        };
        let _starting = CardStarting { service: self, id };
        let start = Start::new(card.model.as_deref(), card.mode.as_deref(), false)?;
        let spawned = self
            .spawn_from(
                repo,
                Some(card.brief),
                Some(card.branch.clone()),
                Some(card.title.clone()),
                start,
                None,
                &[],
            )
            .await?;
        if let Err(err) = brief::set_proposer(&self.store.conn(), &spawned.agent, id) {
            tracing::warn!("cannot record {}'s proposer: {err}", spawned.agent);
        }
        tracing::info!("{id}'s proposal started {}", spawned.agent);
        let mut inner = self.lock();
        if inner.agents.contains_key(id) {
            let c = inner.cards.entry(id.to_owned()).or_default();
            // Spent, unless a new proposal came while it started.
            c.proposal.take_if(|p| p.proposed_at == proposed_at);
            c.notes.push(receipts::started_block(
                &card.title,
                &spawned.branch,
                &spawned.agent,
                &format!(
                    "The user started your proposed session {} on branch {} (agent {}). It \
                     runs on its own; you cannot message it.",
                    quote(&card.title),
                    quote(&spawned.branch),
                    quote(&spawned.agent)
                ),
            ));
            self.save_card_locked(&inner, id);
            self.publish(&mut inner);
        }
        Ok(spawned)
    }

    /// `agent.proposal.dismiss`: the user closed agent `id`'s card (the one
    /// proposed at `proposed_at`) without starting it. The session is told
    /// with its next prompt.
    pub fn dismiss_card(&self, id: &str, proposed_at: i64) -> Result<(), RpcError> {
        let mut inner = self.lock();
        if inner.card_starting.contains(id) {
            return Err(RpcError::invalid_params(
                "a Start of this proposal is under way",
            ));
        }
        let card = inner
            .cards
            .get_mut(id)
            .ok_or_else(|| RpcError::not_found(format!("{id} has no proposal card")))?;
        let proposal = card
            .proposal
            .take_if(|p| p.proposed_at == proposed_at)
            .ok_or_else(|| {
                RpcError::invalid_params(
                    "this proposal is not the one shown: it was replaced, started or closed",
                )
            })?;
        card.notes.push(receipts::proposal_block(
            &proposal.title,
            &proposal.branch,
            &format!(
                "The user closed your proposed session {} (branch {}) without starting it. \
                 Propose it again only if they ask.",
                quote(&proposal.title),
                quote(&proposal.branch)
            ),
        ));
        self.save_card_locked(&inner, id);
        self.publish(&mut inner);
        tracing::info!("{id}'s proposal on {} closed", proposal.branch);
        Ok(())
    }

    /// The notes agent `id`'s next prompt carries.
    pub(super) fn card_notes(&self, id: &str) -> CardNotes {
        let inner = self.lock();
        let notes = inner
            .cards
            .get(id)
            .map(|c| c.notes.as_slice())
            .unwrap_or(&[]);
        CardNotes {
            append: (!notes.is_empty()).then(|| notes.join("\n\n")),
            count: notes.len(),
        }
    }

    /// The host has the prompt that carried `count` of agent `id`'s notes:
    /// they are told (one that came meanwhile stays).
    pub(super) fn card_notes_sent(&self, id: &str, count: usize) {
        if count == 0 {
            return;
        }
        let mut inner = self.lock();
        let Some(card) = inner.cards.get_mut(id) else {
            return;
        };
        let count = count.min(card.notes.len());
        card.notes.drain(..count);
        self.save_card_locked(&inner, id);
    }

    /// Agent `id` is forgotten or handed off: its card goes. True if it had
    /// one.
    pub(super) fn drop_card_locked(&self, inner: &mut Inner, id: &str) -> bool {
        let had = inner.cards.remove(id).is_some();
        if had {
            if let Err(err) = delete(&self.store.conn(), id) {
                tracing::warn!("cannot delete {id}'s proposal card: {err}");
            }
        }
        had
    }

    fn save_card_locked(&self, inner: &Inner, id: &str) {
        let card = inner.cards.get(id).cloned().unwrap_or_default();
        if let Err(err) = save(&self.store.conn(), id, &card) {
            tracing::warn!("cannot save {id}'s proposal card: {err}");
        }
    }

    /// Agent `id`'s card as the `agents` part shows it.
    pub(super) fn card_of(inner: &Inner, id: &str) -> Option<Proposal> {
        inner.cards.get(id).and_then(|c| c.proposal.clone())
    }
}

/// A Start of one session's card in progress; ends with the guard.
struct CardStarting<'a> {
    service: &'a AgentService,
    id: &'a str,
}

impl Drop for CardStarting<'_> {
    fn drop(&mut self) {
        self.service.lock().card_starting.remove(self.id);
    }
}

/// `agent.host.session`'s params: the session, the tool, and its
/// arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostSessionParams {
    pub session: String,
    /// `get_snapshot`, `get_brief`, `search_history` or `propose_session`.
    pub action: String,
    /// `get_brief`'s: an agent id or a branch.
    #[serde(default)]
    pub agent: Option<String>,
    /// `propose_session`'s.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub brief: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub plan: Option<bool>,
    /// `search_history`'s.
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub since: Option<String>,
    #[serde(default)]
    pub until: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct StartParams {
    agent: String,
    title: String,
    branch: String,
    brief: String,
    #[serde(default)]
    model: Option<String>,
    /// `plan`, or absent for the project's default ([`Proposal::mode`]).
    #[serde(default)]
    mode: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct DismissParams {
    agent: String,
    proposed_at: i64,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    // The user's alone: the agent host's connection, which every hosted
    // agent's tool calls come through, is refused.
    let s = service.clone();
    registry.register_peer(
        "agent.proposal.start",
        move |p: StartParams, peer: Arc<Peer>| {
            let s = s.clone();
            async move {
                s.user_only(&peer, "agent.proposal.start")?;
                let card = Proposal::checked(
                    &p.title,
                    &p.branch,
                    &p.brief,
                    p.model.as_deref(),
                    p.mode.as_deref(),
                    now_ms(),
                )?;
                // The new agent, as `agent.spawn` returns it.
                s.start_card(&p.agent, card).await
            }
        },
    );
    let s = service.clone();
    registry.register_peer(
        "agent.proposal.dismiss",
        move |p: DismissParams, peer: Arc<Peer>| {
            let s = s.clone();
            async move {
                s.user_only(&peer, "agent.proposal.dismiss")?;
                s.dismiss_card(&p.agent, p.proposed_at)
                    .map(|()| Value::Null)
            }
        },
    );
    let s = service;
    registry.register("agent.host.session", move |p: HostSessionParams| {
        let s = s.clone();
        async move { s.host_session(p).await }
    });
}
