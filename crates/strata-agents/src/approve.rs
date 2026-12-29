//! Approving a design: what goes with an approved plan (#386, #378).
//!
//! Design mode runs in plan mode. The agent ends each round by asking to
//! leave it (`ExitPlanMode`), and the user answers on the plan's request
//! card: Keep designing, with their notes, or **Approve** (`approvePlan`,
//! [`super::requests`]). Claude Code leaves plan mode only once a plan is
//! approved, so the approval is a tool call's answer, not a prompt the
//! agent may read as it likes.
//!
//! The approval allows `ExitPlanMode` with an addition to the plan, which
//! the agent reads in the tool's result as the plan the user edited
//! ([`AgentService::plan_approval_locked`]): the approval's message, the
//! user's own words, the design's unsent notes (a `<design-notes>` block,
//! to make while implementing) and a `<design-approved>` marker naming the
//! design and revision ([`marker`]), which the conversation reads back
//! ([`split_marker`]). The notes go only as the user saw them: the card
//! sends their ids, and a note pinned or removed meanwhile refuses the
//! answer.
//!
//! The message asks for the follow-ups: a pull request and code review.
//! Each is on or off, by the first of: the card's chip for this one
//! approve, the project's own setting (`project.approve`), the daemon's
//! default (`design.approve` in its config), and else whether the
//! project's checkout has its `origin` on github.com (no pull request, or
//! review of one, without GitHub). The config's `message` replaces the
//! whole text, follow-ups and all. `agent.design.approval` gives the card
//! what its chips start from.
//!
//! strata does not close the design itself: the message asks the agent to
//! (`design_close`). Approving records it on the design (`approved_at`),
//! until the agent opens it anew.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use strata_ipc::RpcError;

use super::design::{display_title, page_title_text, quote, split_tagged, unquote};
use super::github::Repo;
use super::{AgentService, Inner};
use strata_base::config::ApproveConfig;
use strata_base::rpc::Registry;

/// The message an approved plan carries, without a custom one: the
/// approval (of `design` when one is shown), then a pull request and code
/// review if asked for, then, with `notes`, what to do with them.
pub fn message(
    pull_request: bool,
    code_review: bool,
    design: Option<&Approved>,
    notes: bool,
) -> String {
    let mut out = match design {
        Some(d) => format!(
            "The user approved the design ({}, rev {}) with your plan. Close the design \
             (design_close) and begin implementation",
            d.file, d.rev
        ),
        None => "The user approved your plan. Begin implementation".to_owned(),
    };
    if pull_request {
        out.push_str(", then open a PR");
    }
    out.push('.');
    if code_review {
        out.push_str(" When you're done, start code review.");
    }
    if notes {
        out.push_str(
            " The user's last notes on the design are below: make them as you implement; \
             there is no need to revise the design first.",
        );
    }
    out
}

/// The config's own message, which replaces [`message`], trimmed; `None`
/// without one.
pub fn custom_message(config: &ApproveConfig) -> Option<&str> {
    config
        .message
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
}

/// Where the user's own words start in an approved plan's tool result
/// (`text`), after the approval's message (`custom`, the config's, else
/// [`message`]'s); `None` if no message is found. The message is the last
/// one in `text`: the plan comes before it.
pub fn after_message(text: &str, custom: Option<&str>) -> Option<usize> {
    if let Some(m) = custom {
        if let Some(at) = text.rfind(&format!("\n\n{m}")) {
            return Some(at + 2 + m.len());
        }
    }
    // [`message`] is one paragraph.
    let at = [
        "\n\nThe user approved your plan. Begin implementation",
        "\n\nThe user approved the design (",
    ]
    .iter()
    .filter_map(|opening| text.rfind(opening))
    .max()?
        + 2;
    Some(text[at..].find("\n\n").map_or(text.len(), |end| at + end))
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

/// What approving a plan sends and settles (`plan_approval_locked`).
pub(super) struct PlanApproval {
    /// What goes after the plan in the tool's result.
    pub append: String,
    /// The design notes it carries, marked sent once the host has it.
    pub notes: Option<Vec<i64>>,
    /// The shown design's id and revision, recorded approved then.
    pub design: Option<(i64, i64)>,
}

impl AgentService {
    /// Approves with `config` instead of the defaults (`design.approve` in
    /// the daemon's config). Only the first call counts.
    pub fn use_approve(&self, config: ApproveConfig) {
        let message = custom_message(&config).map(str::to_owned);
        if self.approve.set(config).is_ok() {
            // The conversation finds the user's words after it (#530).
            self.messages.use_approve_message(message);
        }
    }

    fn approve_config(&self) -> ApproveConfig {
        self.approve.get().cloned().unwrap_or_default()
    }

    /// The message an approved plan carries with these follow-ups.
    fn approve_message(
        &self,
        pull_request: bool,
        code_review: bool,
        design: Option<&Approved>,
        notes: bool,
    ) -> String {
        match custom_message(&self.approve_config()) {
            Some(m) => m.to_owned(),
            None => message(pull_request, code_review, design, notes),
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
    pub(super) async fn default_follow_ups(&self, id: &str) -> Result<(bool, bool), RpcError> {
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

    /// `agent.design.approval`: what the plan card of hosted agent `id`
    /// starts its chips from.
    pub async fn approval(&self, id: &str) -> Result<Approval, RpcError> {
        let (pull_request, code_review) = self.default_follow_ups(id).await?;
        let custom = custom_message(&self.approve_config()).is_some();
        let shown = {
            let inner = self.lock();
            shown_design(&inner, id)
        };
        let messages = [(false, false), (false, true), (true, false), (true, true)]
            .into_iter()
            .map(|(p, r)| self.approve_message(p, r, shown.as_ref(), false))
            .collect();
        Ok(Approval {
            pull_request,
            code_review,
            custom,
            messages,
        })
    }

    /// What approving `agent`'s plan adds to it (`approvePlan`), and the
    /// ids of the design notes that go with it: the message, the user's
    /// `text`, the notes the user saw (`seen`) and the marker. Refused if
    /// the notes are not those (pinned or removed meanwhile, or unsent
    /// without `seen`) or review notes are unsent. Records the approval on
    /// the shown design.
    pub(super) fn plan_approval_locked(
        &self,
        inner: &mut Inner,
        agent: &str,
        text: Option<&str>,
        seen: Option<&[i64]>,
        follow_ups: (bool, bool),
    ) -> Result<PlanApproval, RpcError> {
        if inner
            .review_notes
            .get(agent)
            .is_some_and(|n| n.iter().any(|n| n.unsent()))
        {
            return Err(RpcError::invalid_params(
                "there are unsent review notes: send them, or clear them, before approving",
            ));
        }
        let mut unsent: Vec<i64> = inner
            .designs
            .get(agent)
            .map(|d| d.unsent().map(|n| n.id).collect())
            .unwrap_or_default();
        unsent.sort_unstable();
        match seen {
            Some(seen) => {
                let mut seen = seen.to_vec();
                seen.sort_unstable();
                seen.dedup();
                if seen != unsent {
                    return Err(RpcError::invalid_params(
                        "the design's notes changed meanwhile: look at them again before approving",
                    ));
                }
            }
            None if !unsent.is_empty() => {
                return Err(RpcError::invalid_params(
                    "the design has unsent notes: approve with them, or clear them first",
                ));
            }
            None => {}
        }
        let notes = self.design_notes_block_locked(inner, agent);
        let shown = shown_design(inner, agent);
        let (pull_request, code_review) = follow_ups;
        let mut out =
            self.approve_message(pull_request, code_review, shown.as_ref(), notes.is_some());
        if let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) {
            out.push_str("\n\n");
            out.push_str(text);
        }
        if let Some((block, _)) = &notes {
            out.push_str("\n\n");
            out.push_str(block);
        }
        if let Some(approved) = &shown {
            out.push_str("\n\n");
            out.push_str(&marker(approved));
        }
        Ok(PlanApproval {
            append: out,
            notes: notes.map(|(_, ids)| ids),
            design: inner.designs.get(agent).map(|d| (d.id, d.rev)),
        })
    }

    /// Records `agent`'s design approved, once the host has the approval:
    /// only if it is still revision `rev` of design `design` (not opened
    /// again meanwhile).
    pub(super) fn record_approval(&self, agent: &str, design: i64, rev: i64) {
        let mut inner = self.lock();
        let Some(shown) = inner
            .designs
            .get_mut(agent)
            .filter(|d| d.id == design && d.rev == rev)
        else {
            return;
        };
        let now = super::now_ms();
        shown.approved_at = Some(now);
        let path = shown.path.clone();
        if let Err(err) = super::design::set_approved(&self.store.conn(), design, now) {
            tracing::warn!("cannot record the approval of {agent}'s design: {err}");
        }
        tracing::info!("{agent}'s design {path} (rev {rev}) approved");
        self.publish(&mut inner);
    }
}

/// `agent`'s shown design, as an approval names it. A plan's own page is not one: approving it is the plan's alone.
fn shown_design(inner: &Inner, agent: &str) -> Option<Approved> {
    let design = inner
        .designs
        .get(agent)
        .filter(|d| d.path != super::plan::PLAN_PATH);
    design.map(|d| Approved {
        design: d.id,
        title: display_title(&d.title, &d.path),
        file: d.path.clone(),
        rev: d.rev,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentParams {
    agent: String,
}

pub fn register(registry: &mut Registry, service: std::sync::Arc<AgentService>) {
    let s = service;
    registry.register("agent.design.approval", move |p: AgentParams| {
        let s = s.clone();
        async move { s.approval(&p.agent).await }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_names_the_design_the_follow_ups_and_the_notes() {
        let d = Approved {
            design: 4,
            title: "Settings".into(),
            file: ".strata/design/settings.html".into(),
            rev: 3,
        };
        assert_eq!(
            message(true, true, Some(&d), false),
            "The user approved the design (.strata/design/settings.html, rev 3) with your plan. \
             Close the design (design_close) and begin implementation, then open a PR. When \
             you're done, start code review."
        );
        assert_eq!(
            message(false, false, None, false),
            "The user approved your plan. Begin implementation."
        );
        assert_eq!(
            message(true, false, None, false),
            "The user approved your plan. Begin implementation, then open a PR."
        );
        assert!(message(false, true, Some(&d), true).ends_with(
            "begin implementation. When you're done, start code review. The user's last notes \
             on the design are below: make them as you implement; there is no need to revise \
             the design first."
        ));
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
        let said = message(true, false, Some(&a), false);
        let text = format!("{said}\n\nUse the Toggle.\n\n{m}");
        let (rest, back) = split_marker(&text).unwrap();
        assert_eq!(back, a);
        assert_eq!(rest, format!("{said}\n\nUse the Toggle."));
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
