//! Approving a design (#386): what the agent window's approve bar sends.
//!
//! When a hosted session has a design shown, no unsent notes (design or
//! review), nothing waiting on the user and its turn is over, the agent
//! window offers Approve above the reply box. Approving sends the agent
//! one prompt (`agent.design.approve`) in place of the instruction the
//! user would otherwise type: that the design is approved, and to close it
//! and implement it if there are no more questions, then the follow-ups.
//!
//! The follow-ups are a pull request and code review. Each is on or off,
//! by the first of: the bar's chip for this one approve, the project's own
//! setting (`project.approve`), the daemon's default (`design.approve` in
//! its config), and else whether the project's checkout has its `origin`
//! on github.com (no pull request, or review of one, without GitHub). The
//! config's `message` replaces the whole text, follow-ups and all.
//!
//! strata does not close the design itself: the message asks the agent to
//! (`design_close`) once it has no more questions, so the design is still
//! up if it does. Once the session takes the prompt, the approval is
//! recorded on the design (`approved_at`), so the bar is not offered again
//! until the agent opens it anew, which clears it. Until then it is on its
//! way (the bar waits); a prompt the session never takes (it ended first)
//! leaves the design unapproved, and gives back only the user's own words.
//!
//! After the message, the prompt carries a `<design-approved>` marker
//! naming the design and revision approved ([`marker`]); the conversation
//! reads it back ([`split_marker`]) to show the prompt as an approval, and
//! the agent reads which design it was.
//!
//! An `ExitPlanMode` plan (#378) is approved by answering its request, not
//! by a prompt: while any request waits, the bar is not offered, and this
//! call refuses. Nor is the plan's own page ([`super::plan::PLAN_PATH`]),
//! which stays shown once the plan is approved: it was approved on its
//! card.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::design::{display_title, page_title_text, quote, split_tagged, unquote};
use super::github::Repo;
use super::host::Around;
use super::machine::AgentState;
use super::AgentService;
use crate::config::ApproveConfig;
use crate::rpc::Registry;

/// The approval's own words, before the follow-ups.
const APPROVED: &str = "The design is approved. If there are no more questions, close the design \
                        (design_close) and begin implementation";

/// The message Approve sends, without a custom one: the approval, then
/// a pull request and code review if asked for.
pub fn message(pull_request: bool, code_review: bool) -> String {
    let mut out = APPROVED.to_owned();
    if pull_request {
        out.push_str(", then open a PR");
    }
    out.push('.');
    if code_review {
        out.push_str(" When you're done, start code review.");
    }
    out
}

/// The follow-ups Approve asks for by default: the project's own
/// settings, else the config's, else whether its origin is on GitHub.
pub fn follow_ups(project: ProjectFollowUps, config: &ApproveConfig, github: bool) -> (bool, bool) {
    (
        project.0.or(config.pull_request).unwrap_or(github),
        project.1.or(config.code_review).unwrap_or(github),
    )
}

/// Which design an approval is for: its record, its title, its file
/// (relative to the worktree) and the revision approved.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Approved {
    pub design: i64,
    pub title: String,
    pub file: String,
    pub rev: i64,
}

/// The marker after an approval's message. The title comes from the page:
/// it is quoted like any page text.
pub fn marker(a: &Approved) -> String {
    format!(
        "<design-approved design=\"{}\" title={} file={} rev=\"{}\">\n</design-approved>",
        a.design,
        quote(&a.title),
        quote(&a.file),
        a.rev
    )
}

/// A whole marker, as [`marker`] writes it; `None` for anything else.
fn parse_marker(block: &str) -> Option<Approved> {
    let mut lines = block.lines();
    let head = lines.next()?.strip_prefix("<design-approved design=\"")?;
    if lines.next()? != "</design-approved>" || lines.next().is_some() {
        return None;
    }
    let (id, rest) = head.split_once('"')?;
    if id.is_empty() || id.len() > 18 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (title, rest) = unquote(rest.strip_prefix(" title=")?)?;
    let (file, rest) = unquote(rest.strip_prefix(" file=")?)?;
    let rev = rest.strip_prefix(" rev=\"")?.strip_suffix("\">")?;
    if rev.is_empty() || rev.len() > 18 || !rev.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Approved {
        design: id.parse().ok()?,
        title: page_title_text(&title),
        file,
        rev: rev.parse().ok()?,
    })
}

/// The approval a sent prompt carried, read back from its marker, and the
/// prompt without it.
pub fn split_marker(text: &str) -> Option<(String, Approved)> {
    split_tagged(
        text,
        "<design-approved ",
        "\n</design-approved>",
        parse_marker,
    )
}

/// A project's own follow-ups (`project.approve`): a pull request, code
/// review; `None` where it has no setting.
type ProjectFollowUps = (Option<bool>, Option<bool>);

/// What the approve bar starts from (`agent.design.approval`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    /// The follow-ups on by default, for the bar's chips.
    pub pull_request: bool,
    pub code_review: bool,
    /// The config sets the whole message: the follow-ups do not change it
    /// (the bar shows no chips).
    pub custom: bool,
    /// The message for each choice of the chips: index `2 * pullRequest +
    /// codeReview` (all four the same when `custom`).
    pub messages: Vec<String>,
}

impl AgentService {
    /// Approves with `config` instead of the defaults (`design.approve` in
    /// the daemon's config). Only the first call counts.
    pub fn use_approve(&self, config: ApproveConfig) {
        let _ = self.approve.set(config);
    }

    fn approve_config(&self) -> ApproveConfig {
        self.approve.get().cloned().unwrap_or_default()
    }

    /// The message Approve sends with these follow-ups.
    fn approve_message(&self, pull_request: bool, code_review: bool) -> String {
        match self.approve_config().message {
            Some(m) if !m.trim().is_empty() => m.trim().to_owned(),
            _ => message(pull_request, code_review),
        }
    }

    /// The project settings and the checkout of hosted agent `id`, for
    /// [`follow_ups`].
    fn approve_context(&self, id: &str) -> Result<(ProjectFollowUps, Option<PathBuf>), RpcError> {
        let mut inner = self.lock();
        let agent = Self::hosted(&mut inner, id)?.clone();
        let info = self.info(&mut inner, &agent);
        let project = info
            .project_id
            .and_then(|p| inner.projects.iter().find(|x| x.id == p))
            .map(|p| (p.approve_pull_request, p.approve_code_review))
            .unwrap_or_default();
        let repo = inner
            .worktrees
            .get(id)
            .map(|w| PathBuf::from(&w.repo))
            .or_else(|| agent.cwd.as_ref().map(PathBuf::from));
        Ok((project, repo))
    }

    /// The follow-ups on by default for hosted agent `id`.
    async fn default_follow_ups(&self, id: &str) -> Result<(bool, bool), RpcError> {
        let (project, repo) = self.approve_context(id)?;
        let config = self.approve_config();
        // Only asked when neither the project nor the config settles both.
        let settled = project.0.or(config.pull_request).is_some()
            && project.1.or(config.code_review).is_some();
        let github = match repo {
            Some(repo) if !settled => {
                let git = self.git();
                tokio::task::spawn_blocking(move || Repo::of_checkout(&git, &repo).is_ok())
                    .await
                    .unwrap_or(false)
            }
            _ => false,
        };
        Ok(follow_ups(project, &config, github))
    }

    /// `agent.design.approval`: what the approve bar of hosted agent `id`
    /// starts from.
    pub async fn approval(&self, id: &str) -> Result<Approval, RpcError> {
        let (pull_request, code_review) = self.default_follow_ups(id).await?;
        let custom = self
            .approve_config()
            .message
            .is_some_and(|m| !m.trim().is_empty());
        let messages = [(false, false), (false, true), (true, false), (true, true)]
            .into_iter()
            .map(|(p, r)| self.approve_message(p, r))
            .collect();
        Ok(Approval {
            pull_request,
            code_review,
            custom,
            messages,
        })
    }

    /// Why hosted agent `id`'s design cannot be approved now, if it
    /// cannot; else which design it is, and when it was last opened.
    fn approvable(&self, id: &str) -> Result<(Approved, i64), RpcError> {
        let mut inner = self.lock();
        let agent = Self::hosted(&mut inner, id)?;
        if !matches!(agent.state, AgentState::Idle | AgentState::Done) {
            return Err(RpcError::invalid_params(format!(
                "{id} is still working: approve its design once its turn is over"
            )));
        }
        if inner
            .requests
            .values()
            .any(|r| r.agent == id && r.answer.is_none())
        {
            return Err(RpcError::invalid_params(format!(
                "{id} is waiting on a request: answer it first"
            )));
        }
        let Some(design) = inner.designs.get(id) else {
            return Err(RpcError::invalid_params(format!("{id} has no design open")));
        };
        if design.path == super::plan::PLAN_PATH {
            return Err(RpcError::invalid_params(
                "a plan is approved on its request card, not with the approve bar",
            ));
        }
        if design.unsent().next().is_some() {
            return Err(RpcError::invalid_params(
                "the design has unsent notes: send them, or clear them, before approving",
            ));
        }
        if inner.review_notes.get(id).is_some_and(|n| !n.is_empty()) {
            return Err(RpcError::invalid_params(
                "there are unsent review notes: send them, or clear them, before approving",
            ));
        }
        if design.approved() {
            return Err(RpcError::invalid_params(
                "this revision of the design is approved already",
            ));
        }
        let approved = Approved {
            design: design.id,
            title: display_title(&design.title, &design.path),
            file: design.path.clone(),
            rev: design.rev,
        };
        Ok((approved, design.last_opened_at))
    }

    /// `agent.design.approve`: approves hosted agent `id`'s shown design.
    /// Sends the approval message (with `text`, the user's own words, after
    /// it, and staged `attachments`, as `agent.prompt` takes them) and the
    /// marker, and records the approval. `follow_ups` are the bar's chips
    /// (pull request, code review); absent, the defaults apply.
    pub async fn approve_design(
        &self,
        id: &str,
        text: Option<&str>,
        follow_ups: (Option<bool>, Option<bool>),
        attachments: &[String],
    ) -> Result<Approved, RpcError> {
        let (pull_request, code_review) = follow_ups;
        let (approved, opened_at) = self.approvable(id)?;
        let (pr, review) = match (pull_request, code_review) {
            (Some(p), Some(r)) => (p, r),
            (p, r) => {
                let (dp, dr) = self.default_follow_ups(id).await?;
                (p.unwrap_or(dp), r.unwrap_or(dr))
            }
        };
        let message = self.approve_message(pr, review);
        let marked = marker(&approved);
        // The user's own words, all that comes back if the session never
        // takes the prompt: the message and the marker are strata's.
        let text = text.map(str::trim).unwrap_or_default().to_owned();
        // Checked again: a note pinned meanwhile would go with the prompt
        // unseen, as an approval.
        let again = self.approvable(id)?;
        if again != (approved.clone(), opened_at) {
            return Err(RpcError::invalid_params(
                "the design changed meanwhile: look at it again before approving",
            ));
        }
        let around = Around {
            before: &message,
            after: &marked,
            line: "Approved the design",
        };
        let uuid = self
            .prompt_around(id, text, attachments, Some(around), false)
            .await?;
        let mut inner = self.lock();
        if let Some(design) = inner
            .designs
            .get_mut(id)
            // Not a revision the agent opened meanwhile.
            .filter(|d| d.id == approved.design && d.last_opened_at == opened_at)
        {
            // Recorded once the session takes it ([`Self::settle_approvals`]).
            design.approving = Some(uuid);
        }
        tracing::info!(
            "{id}'s design {} (rev {}) approved",
            approved.file,
            approved.rev
        );
        self.publish(&mut inner);
        Ok(approved)
    }
}

impl AgentService {
    /// Settles the approvals on their way against what the session did
    /// with their prompt (`live`): taken, the approval is recorded; left
    /// untaken (the session ended first), it is dropped, so the bar offers
    /// it again. Called as the `designs` part is published.
    pub(super) fn settle_approvals(&self, inner: &mut super::Inner) {
        let ids: Vec<String> = inner
            .designs
            .iter()
            .filter(|(_, d)| d.approving.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let Some(uuid) = inner.designs[&id].approving.clone() else {
                continue;
            };
            let mut live = inner.live.get_mut(&id);
            let untaken = live.as_mut().is_some_and(|l| l.was_untaken(&uuid));
            let taken = !untaken && live.as_ref().is_none_or(|l| l.taken(&uuid));
            if !untaken && !taken {
                continue;
            }
            let Some(design) = inner.designs.get_mut(&id) else {
                continue;
            };
            design.approving = None;
            if untaken {
                tracing::info!("{id} did not take the approval of its design: it is dropped");
                continue;
            }
            let now = super::now_ms();
            design.approved_at = Some(now);
            if let Err(err) = super::design::set_approved(&self.store.conn(), design.id, now) {
                tracing::warn!("cannot record the approval of {id}'s design: {err}");
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentParams {
    agent: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ApproveParams {
    agent: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    pull_request: Option<bool>,
    #[serde(default)]
    code_review: Option<bool>,
    #[serde(default)]
    attachments: Vec<String>,
}

pub fn register(registry: &mut Registry, service: std::sync::Arc<AgentService>) {
    let s = service.clone();
    registry.register("agent.design.approval", move |p: AgentParams| {
        let s = s.clone();
        async move { s.approval(&p.agent).await }
    });
    let s = service;
    registry.register("agent.design.approve", move |p: ApproveParams| {
        let s = s.clone();
        async move {
            let approved = s
                .approve_design(
                    &p.agent,
                    p.text.as_deref(),
                    (p.pull_request, p.code_review),
                    &p.attachments,
                )
                .await?;
            Ok::<Value, RpcError>(json!({ "approved": approved }))
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_names_the_follow_ups_asked_for() {
        assert_eq!(
            message(true, true),
            "The design is approved. If there are no more questions, close the design \
             (design_close) and begin implementation, then open a PR. When you're done, \
             start code review."
        );
        assert_eq!(
            message(true, false),
            "The design is approved. If there are no more questions, close the design \
             (design_close) and begin implementation, then open a PR."
        );
        assert_eq!(
            message(false, true),
            "The design is approved. If there are no more questions, close the design \
             (design_close) and begin implementation. When you're done, start code review."
        );
        assert_eq!(
            message(false, false),
            "The design is approved. If there are no more questions, close the design \
             (design_close) and begin implementation."
        );
    }

    #[test]
    fn follow_ups_come_from_the_project_then_the_config_then_github() {
        let none = ApproveConfig::default();
        assert_eq!(follow_ups((None, None), &none, true), (true, true));
        assert_eq!(follow_ups((None, None), &none, false), (false, false));
        let config = ApproveConfig {
            pull_request: Some(false),
            code_review: Some(true),
            message: None,
        };
        assert_eq!(follow_ups((None, None), &config, true), (false, true));
        assert_eq!(follow_ups((None, None), &config, false), (false, true));
        assert_eq!(
            follow_ups((Some(true), Some(false)), &config, false),
            (true, false)
        );
        assert_eq!(follow_ups((Some(true), None), &none, false), (true, false));
    }

    #[test]
    fn a_marker_reads_back() {
        let a = Approved {
            design: 36,
            title: "Settings \"v2\"".into(),
            file: ".strata/design/settings.html".into(),
            rev: 3,
        };
        let m = marker(&a);
        assert_eq!(
            m,
            "<design-approved design=\"36\" title=\"Settings \\\"v2\\\"\" \
             file=\".strata/design/settings.html\" rev=\"3\">\n</design-approved>"
        );
        let text = format!("{}\n\nUse the Toggle.\n\n{m}", message(true, false));
        let (rest, back) = split_marker(&text).unwrap();
        assert_eq!(back, a);
        assert_eq!(rest, format!("{}\n\nUse the Toggle.", message(true, false)));
    }

    #[test]
    fn a_marker_that_does_not_read_back_stays_text() {
        for bad in [
            "<design-approved design=\"x\" title=\"A\" file=\"a.html\" rev=\"1\">\n</design-approved>",
            "<design-approved design=\"1\" title=\"A\" file=\"a.html\" rev=\"\">\n</design-approved>",
            "<design-approved design=\"1\" title=\"A\" file=\"a.html\" rev=\"1\">\nmore\n</design-approved>",
            "<design-approved design=\"1\" file=\"a.html\" rev=\"1\">\n</design-approved>",
            "Go <design-approved design=\"1\" title=\"A\" file=\"a.html\" rev=\"1\">\n</design-approved>",
        ] {
            assert_eq!(split_marker(bad), None, "{bad}");
        }
    }
}
