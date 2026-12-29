//! The desktop's issues card (#407): a project's open pull requests with
//! their checks, and the open counts on Home's Projects rows. The issues
//! themselves are `project.issues` ([`super::issues`]), whose cache the
//! project tab shares.
//!
//! - **`project.pulls`** lists the open pull requests ([`Client::pulls`]:
//!   one GraphQL query, at most [`LIST_LEN`]), each with its head commit's
//!   check state. Cached per project and repository for [`FRESH_MS`]; a
//!   failed fetch with a cached list answers with it, marked `stale`, as
//!   `project.issues` does.
//! - **`projects.githubCounts`** gives how many issues and pull requests
//!   each project's repository has open: from fresh `project.issues` and
//!   `project.pulls` lists when there are both, else one small query per
//!   repository ([`Client::counts`]), cached for [`FRESH_MS`]. A project
//!   without a GitHub origin, or whose repository cannot be read and has
//!   no count from before, is left out.
//!
//! The shell asks only while a card that shows them is on screen. Nothing
//! here writes to GitHub.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use strata_ipc::{codes, RpcError};

use super::github::{Client, Counts, PullPage, PullRow, Repo};
use super::issues::{fresh_total, moved, no_github, Stale, FRESH_MS};
use super::{now_ms, AgentService};
use strata_base::rpc::Registry;

/// The most open pull requests listed.
pub const LIST_LEN: usize = 20;
/// The most projects one `projects.githubCounts` call asks for.
pub const MAX_COUNTED: usize = 20;

/// A fetched list of pull requests, for [`FRESH_MS`].
#[derive(Debug, Clone)]
pub(super) struct Cached {
    fetched_at: i64,
    page: PullPage,
}

/// A repository's counts, as last fetched.
#[derive(Debug, Clone, Copy)]
pub(super) struct CachedCounts {
    fetched_at: i64,
    counts: Counts,
}

/// `project.pulls`' answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PullList {
    /// `owner/name`.
    pub repo: String,
    pub pulls: Vec<PullRow>,
    /// How many pull requests are open, listed or not.
    pub total: u64,
    /// When GitHub was read, in Unix milliseconds.
    pub fetched_at: i64,
    /// Set when GitHub could not be read just now and this is the list
    /// from `fetchedAt`.
    pub stale: Option<Stale>,
}

fn listing(repo: &str, cached: &Cached, stale: Option<Stale>) -> PullList {
    PullList {
        repo: repo.to_owned(),
        pulls: cached.page.pulls.clone(),
        total: cached.page.total,
        fetched_at: cached.fetched_at,
        stale,
    }
}

impl AgentService {
    /// `project.pulls`: the open pull requests, from the cache while it is
    /// fresh (unless `refresh`), else from GitHub.
    pub async fn list_pulls(&self, project: i64, refresh: bool) -> Result<PullList, RpcError> {
        // The repository first, as for issues: a list is only ever the
        // one `origin` names now.
        let repo = self.github_repo(project).await?.to_string();
        let key = (project, repo.clone());
        let now = now_ms();
        let cached = self.lock().pull_cache.get(&key).cloned();
        if let Some(c) = cached
            .as_ref()
            .filter(|c| !refresh && now - c.fetched_at < FRESH_MS)
        {
            return Ok(listing(&repo, c, None));
        }
        let want = repo.clone();
        let fetched = self
            .with_github(project, move |client| {
                if client.repo().to_string() != want {
                    return Err(moved(client.repo()));
                }
                client.pulls(LIST_LEN)
            })
            .await;
        match fetched {
            Ok(page) => {
                let fresh = Cached {
                    fetched_at: now_ms(),
                    page,
                };
                self.lock().pull_cache.insert(key, fresh.clone());
                Ok(listing(&repo, &fresh, None))
            }
            Err(err)
                if err.code == codes::GITHUB_UNAVAILABLE
                    && cached.is_some()
                    && !no_github(&err) =>
            {
                let data = err.data.clone().unwrap_or(Value::Null);
                let stale = Stale {
                    reason: data["reason"].as_str().unwrap_or("other").to_owned(),
                    message: err.message,
                    until: data["until"].as_i64(),
                };
                Ok(listing(&repo, &cached.expect("checked"), Some(stale)))
            }
            Err(err) => Err(err),
        }
    }

    /// `projects.githubCounts`: each of `projects`' open issue and pull
    /// request counts, by project id, for those that have them.
    pub async fn github_counts(
        &self,
        projects: Vec<i64>,
    ) -> Result<BTreeMap<String, Counts>, RpcError> {
        if projects.len() > MAX_COUNTED {
            return Err(RpcError::invalid_params(format!(
                "at most {MAX_COUNTED} projects at a time"
            )));
        }
        // Each project's repository; those without a GitHub origin (or
        // gone) are left out.
        let mut repos: BTreeMap<String, (Repo, Vec<i64>)> = BTreeMap::new();
        for project in projects {
            if let Ok(repo) = self.github_repo(project).await {
                repos
                    .entry(repo.to_string())
                    .or_insert_with(|| (repo, Vec::new()))
                    .1
                    .push(project);
            }
        }
        let now = now_ms();
        let mut counts: BTreeMap<String, Counts> = BTreeMap::new();
        let mut asks = Vec::new();
        let mut owners: Vec<(String, Vec<i64>)> = Vec::new();
        for (name, (repo, ids)) in repos {
            if let Some(c) = self.fresh_counts(&name, &ids, now) {
                counts.insert(name.clone(), c);
            } else {
                // Every repository is asked at once: an unreachable GitHub
                // costs one timeout, not one per project.
                let github = self.github();
                asks.push((
                    name.clone(),
                    tokio::task::spawn_blocking(move || Client::new(&github, repo)?.counts()),
                ));
            }
            owners.push((name, ids));
        }
        for (name, ask) in asks {
            let fetched = ask
                .await
                .map_err(|e| RpcError::internal(format!("cannot read GitHub: {e}")))?;
            let mut inner = self.lock();
            match fetched {
                Ok(c) => {
                    inner.count_cache.insert(
                        name.clone(),
                        CachedCounts {
                            fetched_at: now_ms(),
                            counts: c,
                        },
                    );
                    counts.insert(name, c);
                }
                // A count from before, however old, beats none.
                Err(_) => {
                    if let Some(c) = inner.count_cache.get(&name) {
                        counts.insert(name, c.counts);
                    }
                }
            }
        }
        // The repositories' counts, by the projects that have them.
        let mut out = BTreeMap::new();
        for (name, ids) in owners {
            if let Some(c) = counts.get(&name) {
                for id in ids {
                    out.insert(id.to_string(), *c);
                }
            }
        }
        Ok(out)
    }

    /// `name`'s counts without asking GitHub: a fresh count, or the totals
    /// of fresh issue and pull request lists of one of `projects`.
    fn fresh_counts(&self, name: &str, projects: &[i64], now: i64) -> Option<Counts> {
        if let Some(c) = self
            .lock()
            .count_cache
            .get(name)
            .filter(|c| now - c.fetched_at < FRESH_MS)
        {
            return Some(c.counts);
        }
        projects.iter().find_map(|&project| {
            let pulls = self
                .lock()
                .pull_cache
                .get(&(project, name.to_owned()))
                .filter(|c| now - c.fetched_at < FRESH_MS)
                .map(|c| c.page.total)?;
            let issues = fresh_total(self, project, name, now)?;
            Some(Counts { issues, pulls })
        })
    }
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    let s = service.clone();
    registry.register("project.pulls", move |p: PullParams| {
        let s = s.clone();
        async move { s.list_pulls(p.project, p.refresh).await }
    });
    let s = service;
    registry.register("projects.githubCounts", move |p: CountParams| {
        let s = s.clone();
        async move { s.github_counts(p.projects).await }
    });
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PullParams {
    project: i64,
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CountParams {
    projects: Vec<i64>,
}
