//! Parked ideas (#147, part of #143): intake conversations set aside to
//! resume later.
//!
//! - **Parking** ends the project's current intake conversation as
//!   [`Outcome::Parked`]: its session stops, its agent is forgotten and the
//!   tab resets, but the conversation is kept as an idea (`project_ideas`,
//!   `store/migrations/0021_project_ideas.sql`) with a title, a draft brief
//!   and its Claude Code session, whose transcript a resume continues.
//!   `project.idea.park` parks it with the title and brief given; without
//!   both, the orchestrator is asked for them in one turn (it answers with
//!   its `park_idea` tool), and failing that they come from its proposal
//!   card, the idea it was resumed from, or its first prompt.
//! - **The orchestrator's `park_idea(title, brief)`** parks its own
//!   conversation, when its turn ends.
//! - **Idle conversations are parked, never thrown away**: one with nothing
//!   new for [`IDLE_PARK_MS`] (no prompt, no turn running, nothing asked
//!   of the user) is parked as above by [`AgentService::auto_park`], from
//!   the sweep timer.
//! - **Resuming** (`project.idea.resume`) makes the idea's conversation the
//!   project's current one again, parking the one in progress first (a
//!   blank one is just replaced). Its session resumes from its transcript
//!   on the next prompt, which carries a fresh snapshot after its text.
//!   Starting a session from it marks it `started`; closing it, `dropped`.
//! - **Ideas are never deleted** (only with their project):
//!   `project.idea.drop` marks one `dropped`, and it stays stored for
//!   search (#148).
//!
//! Parked ideas are listed in the snapshot (the most recently touched
//! [`MAX_IDEAS`](super::intake::MAX_IDEAS)) and in the `intake` part
//! (`ideas`, the most recently touched [`MAX_PART_IDEAS`]). Titles and
//! briefs were written by agents: they are cleaned as titles and briefs
//! are, and shown as plain text.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use strata_ipc::RpcError;
use tokio::sync::oneshot;

use super::host::hosted_id;
use super::intake::{first_line, Idea, Intake, IntakeInfo, Outcome};
use super::{brief, now_ms, title, AgentService, Inner};
use strata_base::rpc::{Peer, Registry};

/// An intake conversation with nothing new for this long is parked.
pub const IDLE_PARK_MS: i64 = 4 * 60 * 60 * 1000;
/// How long a park waits for the orchestrator's title and brief.
pub const PARK_ASK_TIMEOUT: Duration = Duration::from_secs(120);
/// Parked ideas in the `intake` part: the most recently touched.
pub const MAX_PART_IDEAS: usize = 50;

/// The prompt that asks the orchestrator to park its conversation.
pub const PARK_PROMPT: &str = "[strata] The user is parking this conversation, to come back to \
     it later. Call `park_idea` now with a short title and a brief of the idea as it stands \
     (Goal, Known, Watch, First; what is still open goes under Watch). Do nothing else.";
/// The same, for a conversation parked because it was idle.
pub const IDLE_PARK_PROMPT: &str = "[strata] This conversation has been idle for 4 hours and is \
     being parked, to come back to later. Call `park_idea` now with a short title and a brief \
     of the idea as it stands (Goal, Known, Watch, First; what is still open goes under \
     Watch). Do nothing else.";

/// Where an idea is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Set aside, to resume (or the conversation it is resumed in, while
    /// that is current).
    Parked,
    /// A session was started from it.
    Started,
    /// The user dropped it, or closed its resumed conversation.
    Dropped,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Parked => "parked",
            Self::Started => "started",
            Self::Dropped => "dropped",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "started" => Self::Started,
            "dropped" => Self::Dropped,
            _ => Self::Parked,
        }
    }
}

/// One idea, as `project.idea.*` return it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeaRecord {
    pub id: i64,
    pub project: i64,
    pub title: String,
    pub brief: String,
    /// Its conversation's Claude Code session.
    pub session: String,
    pub status: Status,
    /// Unix milliseconds: first parked; last parked or resumed; started or
    /// dropped (`None` while parked).
    pub created_at: i64,
    pub touched_at: i64,
    pub ended_at: Option<i64>,
}

impl IdeaRecord {
    /// As the snapshot and the part list it.
    fn line(&self) -> Idea {
        Idea {
            id: self.id,
            title: title::clean(&self.title).unwrap_or_default(),
            brief: first_line(&self.brief),
            created_at: self.created_at,
            touched_at: self.touched_at,
        }
    }
}

/// `project`'s parked ideas in `ideas` but `except` (the current
/// conversation's own), at most `max`, and how many there are.
pub(super) fn lines(
    ideas: &BTreeMap<i64, Vec<IdeaRecord>>,
    project: i64,
    except: Option<i64>,
    max: usize,
) -> (Vec<Idea>, usize) {
    let parked: Vec<&IdeaRecord> = ideas
        .get(&project)
        .into_iter()
        .flatten()
        .filter(|i| Some(i.id) != except)
        .collect();
    let total = parked.len();
    (
        parked.into_iter().take(max).map(IdeaRecord::line).collect(),
        total,
    )
}

// ---- The table ----

const COLUMNS: &str =
    "id, project, title, brief, session, status, created_at, touched_at, ended_at";

fn from_row(r: &Row<'_>) -> rusqlite::Result<IdeaRecord> {
    let status: String = r.get(5)?;
    Ok(IdeaRecord {
        id: r.get(0)?,
        project: r.get(1)?,
        title: r.get(2)?,
        brief: r.get(3)?,
        session: r.get(4)?,
        status: Status::parse(&status),
        created_at: r.get(6)?,
        touched_at: r.get(7)?,
        ended_at: r.get(8)?,
    })
}

/// Every parked idea, by project, most recently touched first.
pub(super) fn load_parked(conn: &Connection) -> rusqlite::Result<BTreeMap<i64, Vec<IdeaRecord>>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM project_ideas WHERE status = 'parked'
         ORDER BY touched_at DESC, id DESC"
    ))?;
    let mut out: BTreeMap<i64, Vec<IdeaRecord>> = BTreeMap::new();
    for row in stmt.query_map([], from_row)? {
        let idea = row?;
        out.entry(idea.project).or_default().push(idea);
    }
    Ok(out)
}

fn parked_of(conn: &Connection, project: i64) -> rusqlite::Result<Vec<IdeaRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM project_ideas WHERE project = ?1 AND status = 'parked'
         ORDER BY touched_at DESC, id DESC"
    ))?;
    let rows = stmt.query_map([project], from_row)?;
    rows.collect()
}

/// Every idea of `project`, most recently touched first.
pub fn list(conn: &Connection, project: i64) -> rusqlite::Result<Vec<IdeaRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM project_ideas WHERE project = ?1
         ORDER BY touched_at DESC, id DESC"
    ))?;
    let rows = stmt.query_map([project], from_row)?;
    rows.collect()
}

pub fn get(conn: &Connection, id: i64) -> rusqlite::Result<Option<IdeaRecord>> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM project_ideas WHERE id = ?1"),
        [id],
        from_row,
    )
    .optional()
}

/// Parks a conversation: a new idea, or (`existing`) the idea it was
/// resumed from, with its new title and brief. Returns the idea's id.
fn store_parked(
    conn: &Connection,
    existing: Option<i64>,
    project: i64,
    session: &str,
    title: &str,
    brief: &str,
    now: i64,
) -> rusqlite::Result<i64> {
    if let Some(id) = existing {
        let changed = conn.execute(
            "UPDATE project_ideas
             SET title = ?2, brief = ?3, status = 'parked', touched_at = ?4, ended_at = NULL
             WHERE id = ?1",
            params![id, title, brief, now],
        )?;
        if changed == 1 {
            return Ok(id);
        }
    }
    conn.execute(
        "INSERT INTO project_ideas
             (project, title, brief, session, status, created_at, touched_at)
         VALUES (?1, ?2, ?3, ?4, 'parked', ?5, ?5)",
        params![project, title, brief, session, now],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Marks an idea `status`: touched now, and ended now unless parked.
fn set_status(conn: &Connection, id: i64, status: Status, now: i64) -> rusqlite::Result<()> {
    let ended = (status != Status::Parked).then_some(now);
    conn.execute(
        "UPDATE project_ideas SET status = ?2, touched_at = ?3, ended_at = ?4 WHERE id = ?1",
        params![id, status.as_str(), now, ended],
    )?;
    Ok(())
}

/// What `project.idea.park` returns: the idea, and the project's new
/// conversation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Parked {
    pub idea: IdeaRecord,
    pub intake: IntakeInfo,
}

/// What `project.idea.resume` returns: the conversation, now the idea's,
/// and the idea the conversation it replaced was parked as (`None` if it
/// was blank).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Resumed {
    pub intake: IntakeInfo,
    pub parked: Option<IdeaRecord>,
}

/// Holds a project's park; ends with the guard.
struct Parking<'a> {
    service: &'a AgentService,
    project: i64,
}

impl Drop for Parking<'_> {
    fn drop(&mut self) {
        let mut inner = self.service.lock();
        inner.parking.remove(&self.project);
        inner.park_waiters.remove(&self.project);
    }
}

impl AgentService {
    /// Reads `project`'s parked ideas again (after a change), for the
    /// part and the snapshot.
    fn reload_ideas_locked(&self, inner: &mut Inner, project: i64) {
        match parked_of(&self.store.conn(), project) {
            Ok(ideas) if ideas.is_empty() => {
                inner.ideas.remove(&project);
            }
            Ok(ideas) => {
                inner.ideas.insert(project, ideas);
            }
            Err(err) => tracing::warn!("cannot read project {project}'s ideas: {err}"),
        }
    }

    /// Marks `idea` (of `project`) started or dropped.
    pub(super) fn end_idea(&self, project: i64, idea: i64, status: Status) {
        if let Err(err) = set_status(&self.store.conn(), idea, status, now_ms()) {
            tracing::warn!("cannot mark idea {idea} {}: {err}", status.as_str());
        }
        let mut inner = self.lock();
        self.reload_ideas_locked(&mut inner, project);
        self.publish(&mut inner);
        tracing::info!("idea {idea} of project {project} {}", status.as_str());
    }

    /// `project.idea.list`: every idea of the project, whatever its status,
    /// most recently touched first.
    pub fn list_ideas(&self, project: i64) -> Result<Vec<IdeaRecord>, RpcError> {
        list(&self.store.conn(), project)
            .map_err(|e| RpcError::internal(format!("cannot read the ideas: {e}")))
    }

    /// `park_idea`: the orchestrator of `project`'s conversation `id` parks
    /// it with `title` and `brief` (cleaned), once its turn ends
    /// ([`after_intake_turn`](Self::after_intake_turn)).
    pub(super) fn request_park(
        &self,
        project: i64,
        id: &str,
        title: String,
        brief: String,
    ) -> Result<(), RpcError> {
        let mut inner = self.lock();
        let intake = inner
            .intakes
            .get_mut(&project)
            .filter(|i| i.agent == id)
            .ok_or_else(|| RpcError::invalid_params(format!("{id}'s intake ended")))?;
        intake.park = Some((title, brief));
        Ok(())
    }

    /// A hosted session's turn ended: if it is an intake conversation, a
    /// park waiting on the turn gets what `park_idea` gave (if anything),
    /// and a `park_idea` nobody waits on parks it now, in the background.
    pub fn after_intake_turn(self: &Arc<Self>, session: &str) {
        let id = hosted_id(session);
        let mut inner = self.lock();
        let Some(project) = inner.agents.get(&id).and_then(|a| a.intake) else {
            return;
        };
        let Some(park) = inner
            .intakes
            .get_mut(&project)
            .filter(|i| i.agent == id)
            .map(|i| i.park.take())
        else {
            return;
        };
        if let Some(waiter) = inner.park_waiters.remove(&project) {
            let _ = waiter.send(park);
            return;
        }
        let Some((title, brief)) = park else {
            return;
        };
        if inner.parking.contains(&project) {
            // A park under way takes it from here.
            if let Some(i) = inner.intakes.get_mut(&project) {
                i.park = Some((title, brief));
            }
            return;
        }
        drop(inner);
        let s = self.clone();
        tokio::spawn(async move {
            if let Err(err) = s.park(project, Some(title), Some(brief), PARK_PROMPT).await {
                tracing::warn!("cannot park project {project}'s intake: {}", err.message);
            }
        });
    }

    /// `project.idea.park`: parks the project's current conversation as an
    /// idea and opens a blank one. `title` and `brief` are cleaned; without
    /// both, the orchestrator is asked for them with `ask` (one turn, while
    /// its session is idle and the host is there), and failing that they
    /// come from its proposal card, the idea it was resumed from, or its
    /// first prompt. -32602 for a conversation that has not started (there
    /// is nothing to park) or is being parked already.
    pub async fn park(
        &self,
        project: i64,
        title: Option<String>,
        brief: Option<String>,
        ask: &str,
    ) -> Result<Parked, RpcError> {
        let (idea, _) = self.park_current(project, title, brief, ask).await?;
        let intake = self.open_intake(project).await?;
        Ok(Parked { idea, intake })
    }

    /// [`park`](Self::park) without opening a new conversation; also
    /// returns the agent it ended.
    async fn park_current(
        &self,
        project: i64,
        title: Option<String>,
        brief: Option<String>,
        ask: &str,
    ) -> Result<(IdeaRecord, String), RpcError> {
        let (id, ask_it) = {
            let mut inner = self.lock();
            let intake = inner.intakes.get(&project).ok_or_else(|| {
                RpcError::not_found(format!("project {project} has no intake conversation"))
            })?;
            if intake.started_at.is_none() {
                return Err(RpcError::invalid_params(
                    "nothing to park: the conversation has not started",
                ));
            }
            let id = intake.agent.clone();
            // Resumed and untouched since: nothing new to ask about.
            let quiet = intake.snapshot_due;
            if inner.prompting.contains_key(&id) {
                return Err(RpcError::invalid_params(format!(
                    "a prompt is on its way to {id}; try again once it is sent"
                )));
            }
            let busy = inner.agents.get(&id).is_some_and(|a| a.state.is_busy());
            if !inner.parking.insert(project) {
                return Err(RpcError::invalid_params(format!(
                    "project {project}'s intake is being parked already"
                )));
            }
            (id, !quiet && !busy)
        };
        let _parking = Parking {
            service: self,
            project,
        };

        let mut title = title.as_deref().and_then(title::clean);
        let mut brief = brief.as_deref().map(brief::clean).filter(|b| !b.is_empty());
        if (title.is_none() || brief.is_none()) && ask_it && self.connection().is_ok() {
            if let Some((t, b)) = self.ask_to_park(project, &id, ask).await {
                title = title.or(Some(t));
                brief = brief.or(Some(b));
            }
        }
        let (title, brief) = {
            let inner = self.lock();
            let intake = inner
                .intakes
                .get(&project)
                .filter(|i| i.agent == id)
                .ok_or_else(|| RpcError::invalid_params(format!("{id}'s intake ended")))?;
            let resumed = intake.idea.and_then(|idea| {
                get(&self.store.conn(), idea)
                    .ok()
                    .flatten()
                    .map(|r| (r.title, r.brief))
            });
            let first = intake.first_prompt.clone();
            let mut candidates = [
                intake.park.clone(),
                intake
                    .proposal
                    .as_ref()
                    .map(|p| (p.title.clone(), p.brief.clone())),
                resumed,
            ]
            .into_iter()
            .flatten();
            let fallback = candidates.next();
            let title = title
                .or_else(|| fallback.as_ref().and_then(|(t, _)| title::clean(t)))
                .or_else(|| first.as_deref().and_then(title::clean))
                .unwrap_or_else(|| "Parked idea".to_owned());
            let brief = brief
                .or_else(|| {
                    fallback
                        .map(|(_, b)| brief::clean(&b))
                        .filter(|b| !b.is_empty())
                })
                .or(first)
                .unwrap_or_else(|| title.clone());
            (title, brief)
        };
        let idea = self.park_now(project, &id, &title, &brief)?;
        self.end_intake(project, Outcome::Parked).await?;
        Ok((idea, id))
    }

    /// Asks the orchestrator of `project`'s conversation `id` to park it
    /// (`prompt`), and waits for its turn to end: what its `park_idea`
    /// gave, or `None`.
    async fn ask_to_park(&self, project: i64, id: &str, prompt: &str) -> Option<(String, String)> {
        let (tx, rx) = oneshot::channel();
        self.lock().park_waiters.insert(project, tx);
        if let Err(err) = self.prompt(id, prompt.to_owned()).await {
            tracing::warn!("cannot ask {id} to park itself: {}", err.message);
            self.lock().park_waiters.remove(&project);
            return None;
        }
        match tokio::time::timeout(PARK_ASK_TIMEOUT, rx).await {
            Ok(Ok(answer)) => answer,
            _ => {
                tracing::warn!("{id} did not park itself in time");
                let mut inner = self.lock();
                inner.park_waiters.remove(&project);
                inner
                    .intakes
                    .get_mut(&project)
                    .filter(|i| i.agent == id)
                    .and_then(|i| i.park.take())
            }
        }
    }

    /// Stores `project`'s conversation `id` as a parked idea, before it is
    /// ended: if ending it fails, it is still the idea's.
    fn park_now(
        &self,
        project: i64,
        id: &str,
        title: &str,
        brief: &str,
    ) -> Result<IdeaRecord, RpcError> {
        let now = now_ms();
        let mut inner = self.lock();
        let session = inner
            .agents
            .get(id)
            .map(|a| a.session.clone())
            .ok_or_else(|| RpcError::invalid_params(format!("{id}'s intake ended")))?;
        let existing = inner
            .intakes
            .get(&project)
            .filter(|i| i.agent == id)
            .ok_or_else(|| RpcError::invalid_params(format!("{id}'s intake ended")))?
            .idea;
        let stored = {
            let conn = self.store.conn();
            store_parked(&conn, existing, project, &session, title, brief, now)
                .and_then(|idea| get(&conn, idea))
        };
        let record = stored
            .map_err(|e| RpcError::internal(format!("cannot park the idea: {e}")))?
            .ok_or_else(|| RpcError::internal("the parked idea is gone"))?;
        if let Some(intake) = inner.intakes.get_mut(&project) {
            intake.idea = Some(record.id);
            intake.park = None;
        }
        self.save_intake_locked(&mut inner, id);
        self.reload_ideas_locked(&mut inner, project);
        self.publish(&mut inner);
        tracing::info!("parked {id} as idea {} of project {project}", record.id);
        Ok(record)
    }

    /// `project.idea.resume`: makes the idea's conversation its project's
    /// current one. The conversation in progress is parked first (a blank
    /// one is replaced); resuming the current one returns it. Its session
    /// resumes from its transcript with the next prompt, which carries a
    /// fresh snapshot. -32001 for an unknown idea, -32602 for one started
    /// as a session already.
    pub async fn resume_idea(&self, id: i64) -> Result<Resumed, RpcError> {
        let record = get(&self.store.conn(), id)
            .map_err(|e| RpcError::internal(format!("cannot read idea {id}: {e}")))?
            .ok_or_else(|| RpcError::not_found(format!("no idea {id}")))?;
        if record.status == Status::Started {
            return Err(RpcError::invalid_params(format!(
                "idea {id} was started as a session already"
            )));
        }
        let project = record.project;
        let current = {
            let inner = self.lock();
            inner
                .intakes
                .get(&project)
                .map(|i| (i.agent.clone(), i.started_at.is_some(), i.idea == Some(id)))
        };
        let parked = match current {
            Some((_, _, true)) => {
                let intake = self.open_intake(project).await?;
                return Ok(Resumed {
                    intake,
                    parked: None,
                });
            }
            // Never dropped silently.
            Some((_, true, false)) => {
                Some(self.park_current(project, None, None, PARK_PROMPT).await?.0)
            }
            // Blank: nothing is lost.
            Some((_, false, false)) => {
                self.end_intake(project, Outcome::Closed).await?;
                None
            }
            None => None,
        };

        let (repo, _) = self.project_repo(project).await?;
        let now = now_ms();
        {
            let mut inner = self.lock();
            // A blank conversation opened meanwhile gives way; one that
            // has started does not.
            if let Some(other) = inner.intakes.get(&project) {
                if other.started_at.is_some() {
                    return Err(RpcError::invalid_params(format!(
                        "project {project}'s intake conversation was started meanwhile; \
                         park it first"
                    )));
                }
                let other = other.agent.clone();
                self.forget_locked(&mut inner, &other);
            }
            set_status(&self.store.conn(), id, Status::Parked, now)
                .map_err(|e| RpcError::internal(format!("cannot resume idea {id}: {e}")))?;
            self.reload_ideas_locked(&mut inner, project);
            let intake = Intake {
                project,
                agent: hosted_id(&record.session),
                // It has a transcript: the next prompt resumes it.
                started_at: Some(record.created_at),
                last_activity: now,
                snapshot: None,
                proposal: None,
                idea: Some(id),
                closed_notes: Vec::new(),
                snapshot_due: true,
                first_prompt: None,
                park: None,
                github: Default::default(),
                message: Default::default(),
                prompts: 0,
            };
            self.install_intake_locked(
                &mut inner,
                intake,
                &record.session,
                &repo,
                title::clean(&record.title),
                now,
            )?;
        }
        tracing::info!("resumed idea {id} of project {project}");
        let intake = self.open_intake(project).await?;
        Ok(Resumed { intake, parked })
    }

    /// `project.idea.drop`: marks a parked idea dropped. It stays stored.
    /// Dropping one dropped already returns it. -32001 for an unknown idea;
    /// -32602 for one started, or one that is the current conversation
    /// (close it instead).
    pub fn drop_idea(&self, id: i64) -> Result<IdeaRecord, RpcError> {
        let read = |id| {
            get(&self.store.conn(), id)
                .map_err(|e| RpcError::internal(format!("cannot read idea {id}: {e}")))?
                .ok_or_else(|| RpcError::not_found(format!("no idea {id}")))
        };
        let record = read(id)?;
        match record.status {
            Status::Dropped => return Ok(record),
            Status::Started => {
                return Err(RpcError::invalid_params(format!(
                    "idea {id} was started as a session"
                )))
            }
            Status::Parked => {}
        }
        let current = self
            .lock()
            .intakes
            .get(&record.project)
            .is_some_and(|i| i.idea == Some(id));
        if current {
            return Err(RpcError::invalid_params(format!(
                "idea {id} is the project's current intake conversation: close it instead"
            )));
        }
        self.end_idea(record.project, id, Status::Dropped);
        read(id)
    }

    /// Parks every intake conversation with nothing new for
    /// [`IDLE_PARK_MS`] at `now`: started, no turn running, nothing asked
    /// of the user, no prompt on its way, not being parked or started
    /// from. From the sweep timer.
    pub async fn auto_park(&self, now: i64) {
        let idle: Vec<i64> = {
            let inner = self.lock();
            inner
                .intakes
                .values()
                .filter(|i| i.started_at.is_some() && now - i.last_activity >= IDLE_PARK_MS)
                .filter(|i| {
                    inner
                        .agents
                        .get(&i.agent)
                        .is_some_and(|a| !a.state.is_busy())
                })
                .filter(|i| {
                    !inner
                        .requests
                        .values()
                        .any(|r| r.agent == i.agent && r.answer.is_none())
                })
                .filter(|i| {
                    !inner.prompting.contains_key(&i.agent)
                        && !inner.parking.contains(&i.project)
                        && !inner.intake_starting.contains(&i.project)
                })
                .map(|i| i.project)
                .collect()
        };
        for project in idle {
            match self.park(project, None, None, IDLE_PARK_PROMPT).await {
                Ok(parked) => tracing::info!(
                    "parked project {project}'s idle intake as idea {}",
                    parked.idea.id
                ),
                Err(err) => tracing::warn!(
                    "cannot park project {project}'s idle intake: {}",
                    err.message
                ),
            }
        }
    }

    async fn park_from(&self, peer: &Arc<Peer>, p: ParkParams) -> Result<Parked, RpcError> {
        self.user_only(peer, "project.idea.park")?;
        self.park(p.project, p.title, p.brief, PARK_PROMPT).await
    }

    pub(super) fn user_only(&self, peer: &Arc<Peer>, method: &str) -> Result<(), RpcError> {
        if self.is_host(peer) {
            return Err(RpcError::invalid_params(format!(
                "{method} is the user's: the agent host cannot call it"
            )));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectParams {
    project: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParkParams {
    project: i64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    brief: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdeaParams {
    id: i64,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    let s = service.clone();
    registry.register("project.idea.list", move |p: ProjectParams| {
        let s = s.clone();
        async move { s.list_ideas(p.project) }
    });
    // The user's alone, as Start is: the agent host's connection is
    // refused. The orchestrator parks with its `park_idea` tool.
    let s = service.clone();
    registry.register_peer("project.idea.park", move |p: ParkParams, peer| {
        let s = s.clone();
        async move { s.park_from(&peer, p).await }
    });
    let s = service.clone();
    registry.register_peer("project.idea.resume", move |p: IdeaParams, peer| {
        let s = s.clone();
        async move {
            s.user_only(&peer, "project.idea.resume")?;
            s.resume_idea(p.id).await
        }
    });
    let s = service;
    registry.register_peer("project.idea.drop", move |p: IdeaParams, peer| {
        let s = s.clone();
        async move {
            s.user_only(&peer, "project.idea.drop")?;
            s.drop_idea(p.id)
        }
    });
}
