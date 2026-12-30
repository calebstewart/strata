//! Reopening closed sessions (#234).
//!
//! Closing a hosted agent (`agent.forget`, the agent window's `Ctrl+W`)
//! forgets it but keeps its worktree, its brief and its Claude Code
//! transcript. The worktree's row records when it was closed and the model
//! and permission mode its session ran with
//! (`store/migrations/0024_closed_sessions.sql`), so that:
//!
//! - **`agent.closed.list`** lists the closed sessions (worktrees whose
//!   hosted agent the user closed, and those orphaned before strata kept
//!   how), most recently closed first, with what is left of each: its worktree, its branch's commits
//!   that the checkout's branch does not have, and uncommitted work;
//! - **`agent.reopen`** puts the agent back under its own id, idle and
//!   stopped, in its worktree, with its title, model and mode. Its session
//!   resumes from its transcript with the next `agent.prompt`, as a stopped
//!   session does. A worktree whose directory was removed by hand is made
//!   again from its branch first. With the branch gone too, only the
//!   conversation comes back ("transcript only"): prompts are refused.
//!   A session the host may still run (its stop failed when it was
//!   closed) is stopped first.
//!
//! Worktrees orphaned any other way are neither listed nor reopened: a
//! session handed off to a terminal (its `claude --resume` may still run
//! there, and a hand-off is one way), or a spawn that failed (it has no
//! transcript). `agent.worktrees` still lists them, to discard.
//!
//! Discarding one is `agent.discard`, which takes a closed agent's id.
//! Titles come from briefs, which agents wrote: cleaned here, and shown as
//! plain text by clients.

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;
use strata_ipc::{ProjectInfo, RpcError};

use super::host::HOSTED_ADAPTER;
use super::machine::Agent;
use super::worktree::{self, Worktree};
use super::{brief, link, now_ms, review, title, work, AgentService, Transition, MAX_AGENTS};
use strata_base::rpc::Registry;

/// The most closed sessions `agent.closed.list` returns.
pub const MAX_CLOSED: usize = 50;
/// How long a branch name is shown.
const MAX_BRANCH_CHARS: usize = 80;

/// What is left of a closed session's worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Left {
    /// Its directory is there.
    Worktree,
    /// Its directory was removed, but its branch is there: a reopen makes
    /// the worktree again.
    Branch,
    /// Its directory and branch are gone: only the conversation can be
    /// reopened.
    TranscriptOnly,
}

/// One closed session, as `agent.closed.list` lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedSession {
    pub agent: String,
    /// The project its worktree belongs to; `None` outside every project.
    pub project: Option<i64>,
    pub project_name: Option<String>,
    /// Its title (from its brief), else its brief's first line, else its
    /// branch. Cleaned; agents wrote it.
    pub title: String,
    pub branch: String,
    pub worktree: String,
    pub created_at: i64,
    /// When it was closed, unix milliseconds; `None` for one closed before
    /// strata kept it.
    pub closed_at: Option<i64>,
    pub left: Left,
    /// Commits on its branch since its worktree was made; `None` without
    /// the branch.
    pub commits: Option<u64>,
    /// Of those, the ones the checkout's branch does not have (all of them
    /// when the checkout is on no branch). `None` also when git could not
    /// count them.
    pub unmerged: Option<u64>,
    /// Its worktree has uncommitted changes or new files.
    pub uncommitted: bool,
    /// Stands for its branch, for `agent.discard`'s `expect`
    /// ([`super::work`]). `None` while its worktree is there, which
    /// `agent.diff` looks into, or when strata cannot tell.
    pub work: Option<String>,
}

/// What `agent.closed.list` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedList {
    pub sessions: Vec<ClosedSession>,
    /// How many closed sessions there are in all.
    pub total: usize,
}

/// What `agent.reopen` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reopened {
    pub agent: String,
    pub project: Option<i64>,
    pub worktree: String,
    pub branch: String,
    /// The worktree was made again from its branch.
    pub restored: bool,
    /// Only the conversation came back: its worktree and branch are gone.
    pub transcript_only: bool,
}

/// The `claude-code:<session>` id's session, for an id of the adapter
/// hosted agents use.
fn session_of(id: &str) -> Option<&str> {
    id.strip_prefix(HOSTED_ADAPTER)?
        .strip_prefix(':')
        .filter(|s| !s.is_empty())
}

/// The project `w` belongs to. A worktree that is gone no longer says which
/// repository it was of: then the deeper of what its path and its
/// repository are in.
fn project_of(w: &Worktree, projects: &[ProjectInfo]) -> Option<i64> {
    let of = |path: &str| link::project_for(Path::new(path), projects);
    if Path::new(&w.path).is_dir() {
        return of(&w.path);
    }
    let depth = |id: &i64| {
        projects
            .iter()
            .find(|p| p.id == *id)
            .map_or(0, |p| p.path.len())
    };
    [of(&w.path), of(&w.repo)]
        .into_iter()
        .flatten()
        .max_by_key(depth)
}

/// Counts the commits in `range`, run in `dir`.
fn count(git: &str, dir: &Path, range: &str) -> Option<u64> {
    worktree::git(
        git,
        dir,
        &["rev-list", "--count", "--end-of-options", range, "--"],
    )
    .ok()?
    .trim()
    .parse()
    .ok()
}

/// What is left of `w`, asked of git.
fn left_of(git: &str, w: &Worktree) -> (Left, Option<u64>, Option<u64>, bool) {
    let repo = Path::new(&w.repo);
    let dir = Path::new(&w.path);
    let present = dir.is_dir();
    let branch = format!("refs/heads/{}", w.branch);
    let has_branch = worktree::branch_exists(git, repo, &w.branch);
    let left = match (present, has_branch) {
        (true, _) => Left::Worktree,
        (false, true) => Left::Branch,
        (false, false) => Left::TranscriptOnly,
    };
    if !has_branch {
        return (left, None, None, false);
    }
    let commits = count(git, repo, &format!("{}..{branch}", w.base));
    let target = review::target_ref(git, repo).filter(|r| *r != branch);
    let unmerged = match target {
        Some(t) => count(git, repo, &format!("{t}..{branch}")),
        None => commits,
    };
    let uncommitted = present
        && worktree::git(
            git,
            dir,
            &["status", "--porcelain", "--untracked-files=normal"],
        )
        .is_ok_and(|o| !o.trim().is_empty());
    (left, commits, unmerged, uncommitted)
}

impl AgentService {
    /// `agent.closed.list`: closed sessions (worktrees whose agent is
    /// gone), of `project` or of every project, most recently closed first,
    /// at most [`MAX_CLOSED`].
    pub async fn closed_sessions(&self, project: Option<i64>) -> Result<ClosedList, RpcError> {
        let (mut trees, projects) = {
            let inner = self.lock();
            let trees: Vec<(Worktree, Option<i64>)> = inner
                .worktrees
                .values()
                .filter(|w| !inner.agents.contains_key(&w.agent))
                .filter(|w| w.closed_with.reopenable != Some(false))
                .map(|w| (w.clone(), project_of(w, &inner.projects)))
                .filter(|(_, p)| project.is_none() || *p == project)
                .collect();
            (trees, inner.projects.clone())
        };
        let total = trees.len();
        trees.sort_by(|(a, _), (b, _)| {
            let key = |w: &Worktree| (w.closed_at.unwrap_or(w.created_at), w.created_at);
            key(b).cmp(&key(a)).then_with(|| a.agent.cmp(&b.agent))
        });
        trees.truncate(MAX_CLOSED);

        let git = self.git();
        let hashes = self.hashes.clone();
        let store = self.store.clone();
        let sessions = tokio::task::spawn_blocking(move || {
            // The briefs first: git runs without the database held.
            let briefs: Vec<Option<brief::Brief>> = {
                let conn = store.conn();
                trees
                    .iter()
                    .map(|(w, _)| brief::get(&conn, &w.agent).ok().flatten())
                    .collect()
            };
            trees
                .into_iter()
                .zip(briefs)
                .map(|((w, project), brief)| {
                    let branch = title::clean_line(&w.branch, MAX_BRANCH_CHARS).unwrap_or_default();
                    let title = brief
                        .as_ref()
                        .and_then(|b| b.title.as_deref().and_then(title::clean))
                        .or_else(|| {
                            brief
                                .as_ref()
                                .and_then(|b| b.brief.lines().find_map(title::clean))
                        })
                        .unwrap_or_else(|| branch.clone());
                    let work = (!Path::new(&w.path).is_dir())
                        .then(|| work::value(&git, &w, &hashes))
                        .flatten();
                    let (left, commits, unmerged, uncommitted) = left_of(&git, &w);
                    ClosedSession {
                        project_name: project.and_then(|p| {
                            projects
                                .iter()
                                .find(|i| i.id == p)
                                .and_then(|i| title::clean(&i.name))
                        }),
                        agent: w.agent,
                        project,
                        title,
                        branch,
                        worktree: w.path,
                        created_at: w.created_at,
                        closed_at: w.closed_at,
                        left,
                        commits,
                        unmerged,
                        uncommitted,
                        work,
                    }
                })
                .collect()
        })
        .await
        .map_err(|e| RpcError::internal(format!("agent.closed.list failed: {e}")))?;
        Ok(ClosedList { sessions, total })
    }

    /// `agent.reopen`: puts a closed agent back, stopped, in its worktree.
    /// Its next prompt resumes its session from the transcript. -32001 for
    /// an id with no kept worktree, -32602 for one that is open already or
    /// was not closed by the user (handed off, or a failed spawn).
    pub async fn reopen(&self, id: &str) -> Result<Reopened, RpcError> {
        let tree = {
            let inner = self.lock();
            if inner.agents.contains_key(id) {
                return Err(RpcError::invalid_params(format!("{id} is open already")));
            }
            inner
                .worktrees
                .get(id)
                .cloned()
                .ok_or_else(|| RpcError::not_found(format!("no closed session {id}")))?
        };
        if tree.closed_with.reopenable == Some(false) {
            return Err(RpcError::invalid_params(format!(
                "{id} was not closed from strata (it was handed off to a terminal, or never \
                 started), so it cannot be reopened; `strata agent discard {id}` removes it"
            )));
        }
        let session = session_of(id)
            .ok_or_else(|| RpcError::invalid_params(format!("{id} is not a hosted session")))?
            .to_owned();
        // Closing stops the session, but not when the host was away or the
        // stop failed: an attached host is told again (it ignores a
        // session it does not have). A host attaching later reports any
        // session it still runs, which then counts as loaded.
        if let Ok(conn) = self.connection() {
            Self::call_host(&conn, "agent.host.stop", json!({"session": session}))
                .await
                .map_err(|e| {
                    RpcError::internal(format!(
                        "cannot make sure {id}'s old session is stopped: {}",
                        e.message
                    ))
                })?;
        }

        // A directory removed by hand comes back from its branch.
        let (restored, transcript_only) = if Path::new(&tree.path).is_dir() {
            (false, false)
        } else {
            let _making = self.worktree_lock.lock().await;
            let git = self.git();
            let w = tree.clone();
            tokio::task::spawn_blocking(move || restore(&git, &w))
                .await
                .map_err(|e| RpcError::internal(format!("agent.reopen failed: {e}")))??
        };

        let title = brief::get(&self.store.conn(), id)
            .ok()
            .flatten()
            .and_then(|b| b.title)
            .and_then(|t| title::clean(&t));
        let now = now_ms();
        let mut inner = self.lock();
        if inner.agents.contains_key(id) {
            return Err(RpcError::invalid_params(format!("{id} is open already")));
        }
        if inner.agents.len() >= MAX_AGENTS {
            return Err(RpcError::invalid_params(format!(
                "too many agents (at most {MAX_AGENTS})"
            )));
        }
        let Some(stored) = inner.worktrees.get_mut(id) else {
            return Err(RpcError::not_found(format!(
                "{id}'s worktree was discarded meanwhile"
            )));
        };
        let closed = std::mem::take(&mut stored.closed_with);
        stored.closed_at = None;
        if let Err(err) = worktree::save(&self.store.conn(), stored) {
            tracing::warn!("cannot save the worktree {}: {err}", stored.path);
        }
        let mut agent = Agent::new(HOSTED_ADAPTER, &session, now);
        agent.hosted = true;
        agent.cwd = Some(tree.path.clone());
        agent.title = title;
        agent.model = closed.model;
        agent.start_mode = closed.permission_mode.clone();
        agent.permission_mode = closed.permission_mode;
        self.save(&agent);
        inner.agents.insert(agent.id.clone(), agent.clone());
        let info = self.info(&mut inner, &agent);
        let project = info.project_id;
        let _ = self.transitions.send(Transition {
            agent: info,
            from: None,
            to: Some(agent.state),
        });
        self.publish(&mut inner);
        tracing::info!(
            "reopened {id} in {}{}",
            tree.path,
            if transcript_only {
                " (transcript only)"
            } else if restored {
                " (worktree made again from its branch)"
            } else {
                ""
            }
        );
        Ok(Reopened {
            agent: agent.id,
            project,
            worktree: tree.path,
            branch: tree.branch,
            restored,
            transcript_only,
        })
    }

    /// Why `id` cannot be prompted: its worktree's directory is gone (a
    /// session reopened as transcript only, or one whose directory was
    /// removed since). `None` when it can be.
    pub(super) fn worktree_gone(&self, id: &str) -> Option<RpcError> {
        let inner = self.lock();
        let tree = inner.worktrees.get(id)?;
        (!Path::new(&tree.path).is_dir()).then(|| {
            RpcError::invalid_params(format!(
                "{id}'s worktree {} is gone, so its session cannot continue; \
                 its conversation can still be read",
                tree.path
            ))
        })
    }
}

/// Makes `w`'s worktree again from its branch, if the branch is there.
/// Returns `(restored, transcript_only)`.
fn restore(git: &str, w: &Worktree) -> Result<(bool, bool), RpcError> {
    let repo = Path::new(&w.repo);
    if !worktree::branch_exists(git, repo, &w.branch) {
        return Ok((false, true));
    }
    if Path::new(&w.path).symlink_metadata().is_ok() {
        return Err(RpcError::invalid_params(format!(
            "{} is in the way of the worktree; move it aside to reopen",
            w.path
        )));
    }
    // Git still lists the removed directory as a worktree: forget it first.
    let _ = worktree::git(git, repo, &["worktree", "prune"]);
    worktree::git(
        git,
        repo,
        &["worktree", "add", "--end-of-options", &w.path, &w.branch],
    )
    .map_err(|e| RpcError::internal(format!("cannot make {} again: {e}", w.path)))?;
    if let Err(err) = worktree::exclude_strata(git, Path::new(&w.path)) {
        tracing::warn!("cannot exclude .strata/ in {}: {err}", w.path);
    }
    Ok((true, false))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListParams {
    #[serde(default)]
    project: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: String,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    let s = service.clone();
    registry.register("agent.closed.list", move |p: ListParams| {
        let s = s.clone();
        async move { s.closed_sessions(p.project).await }
    });
    let s = service;
    registry.register("agent.reopen", move |p: IdParams| {
        let s = s.clone();
        async move { s.reopen(&p.id).await }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_come_from_hosted_ids() {
        assert_eq!(session_of("claude-code:abc"), Some("abc"));
        assert_eq!(session_of("claude-code:"), None);
        assert_eq!(session_of("other:abc"), None);
    }
}
