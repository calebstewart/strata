//! GitHub writes from a project's intake conversation: the orchestrator
//! proposes, the user approves.
//!
//! Three writes, to the repository the checkout's `origin` names and no
//! other ([`super::github`]): filing an issue (`github_create_issue`),
//! editing an issue's title, body or labels (`github_update_issue`; never a
//! pull request's), and closing an issue or pull request as a duplicate of
//! another with a `Duplicate of #N` comment (`github_close_duplicate`).
//! Nothing deletes, merges, reopens or comments otherwise.
//!
//! - **The orchestrator's tool only reads and shows a card.** It checks the
//!   write against GitHub as it is now (the issue to edit is an issue and
//!   something would change; both numbers of a duplicate exist and differ,
//!   and the one to close is open; every label is the repository's own),
//!   then publishes it as the conversation's pending write ([`GithubWrite`],
//!   the `intake` part's `githubWrite`). One at a time: a second replaces
//!   the first. While one waits, the session proposal card is closed, and
//!   `propose_session` is refused until it is approved or declined.
//! - **Only the user's Approve writes.** `project.intake.github.approve`
//!   (the card's button) takes the card as the user edited it, checks it
//!   again, against GitHub too (an edit whose issue changed on GitHub
//!   since, or a close whose target closed meanwhile, is refused), and
//!   writes. Like `project.intake.start`, it is refused for the agent
//!   host's connection, through which every hosted agent's tool calls come,
//!   so nothing an agent says can approve a write. The permission mode
//!   (Bypass included) has no part in it. It is not offered to the phone
//!   (remote control) nor the `strata` command.
//! - **The outcome** is a receipt on the card (`githubReceipt`) until the
//!   user's next prompt, which carries it to the orchestrator as a
//!   `<strata-github-write>` block ([`receipts`],
//!   [`AgentService::intake_launch`]), shown in the conversation as a
//!   receipt line under the prompt. A decline
//!   (`project.intake.github.decline`) is carried the same way.
//! - **Not stored.** A pending write, a receipt and the lines still to tell
//!   the orchestrator live in memory: a restart of strata-core, or the
//!   conversation's end, drops them, so nothing outward is revived from
//!   disk. The orchestrator can propose again.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::design::quote;
use super::github::{self, Closed, IssueFields, IssueNow, ItemRef};
use super::intake::HostIntakeParams;
use super::messages::text;
use super::receipts;
use super::{now_ms, AgentService};
use strata_base::rpc::{Peer, Registry};

/// Pending writes' ids: a card can only approve the write it shows.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// What a pending write would do, as checked.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// File a new issue.
    Create {
        title: String,
        body: String,
        labels: Vec<String>,
    },
    /// Edit issue `issue` (as GitHub had it when the card was made): each
    /// field set is the new value, and differs from the current one.
    Update {
        issue: IssueNow,
        title: Option<String>,
        body: Option<String>,
        labels: Option<Vec<String>>,
    },
    /// Close `target` as a duplicate of `original`, posting `comment`.
    #[serde(rename_all = "camelCase")]
    CloseDuplicate {
        target: ItemRef,
        original: ItemRef,
        comment: String,
    },
}

/// The conversation's pending write: the card.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubWrite {
    /// What approve and decline name.
    pub id: u64,
    /// `owner/name`: where it would write.
    pub repo: String,
    #[serde(flatten)]
    pub action: Action,
    /// How many characters that cannot be seen were taken out of the title
    /// and body it has: the card says so.
    pub hidden: usize,
    /// Unix milliseconds.
    pub proposed_at: i64,
}

/// How the last write the user answered ended, until their next prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    /// Everything was written.
    pub ok: bool,
    /// One line for the card, e.g. `Filed #352 "Drawer: group rows"`.
    pub text: String,
    /// The issue's or pull request's page.
    pub url: Option<String>,
    pub number: Option<u64>,
    /// `number` is an issue this write filed (not one edited or closed):
    /// the card offers to start a session for it (#383).
    pub created: bool,
    /// `owner/name`: where it was written.
    pub repo: String,
}

/// An intake conversation's GitHub writes. Not stored.
#[derive(Debug, Clone, Default)]
pub(super) struct GithubState {
    pub write: Option<GithubWrite>,
    pub receipt: Option<Receipt>,
    /// Outcomes the orchestrator has not been told yet, oldest first: its
    /// next prompt carries them.
    pub notes: Vec<String>,
    /// An approve is writing.
    pub approving: bool,
}

/// What the orchestrator is told of a pending write it proposed.
const SHOWN: &str = "The card is shown to the user, who can edit it and approve or decline it. \
                     Nothing is posted to GitHub until they approve; you will be told how it \
                     ended with their next message. Do not say it was posted.";

impl Action {
    /// What it would do, in a few words, for the orchestrator's notes.
    fn describe(&self) -> String {
        match self {
            Action::Create { title, .. } => format!("filing an issue {}", quote(title)),
            Action::Update { issue, .. } => format!("editing issue #{}", issue.item.number),
            Action::CloseDuplicate {
                target, original, ..
            } => format!(
                "closing #{} as a duplicate of #{}",
                target.number, original.number
            ),
        }
    }
}

/// `labels` and `now` name the same labels, by case.
fn same_labels(labels: &[String], now: &[String]) -> bool {
    labels.len() == now.len()
        && labels
            .iter()
            .all(|l| now.iter().any(|n| n.eq_ignore_ascii_case(l)))
}

/// The edit of `issue` that sets `title`, `body` and `labels` (each `None`:
/// left), with only what differs from it kept; refused if nothing does.
fn edit_of(
    issue: IssueNow,
    title: Option<String>,
    body: Option<String>,
    labels: Option<Vec<String>>,
) -> Result<Action, RpcError> {
    let title = title.filter(|t| *t != issue.item.title);
    let body = body.filter(|b| *b != issue.body);
    let labels = labels.filter(|l| !same_labels(l, &issue.labels));
    if labels.is_some() && issue.hidden_labels {
        return Err(RpcError::invalid_params(format!(
            "issue #{} has labels strata cannot show as they are (invisible characters or odd \
             spacing in their names): setting its labels would drop them unseen. Edit its \
             labels on GitHub, or leave them out of this edit",
            issue.item.number
        )));
    }
    if title.is_none() && body.is_none() && labels.is_none() {
        return Err(RpcError::invalid_params(format!(
            "nothing would change: issue #{} already has that title, body and labels",
            issue.item.number
        )));
    }
    Ok(Action::Update {
        issue,
        title,
        body,
        labels,
    })
}

/// The labels given (`None`: none given), checked as a write sets them.
fn labels_of(raw: Option<&[String]>) -> Result<Option<Vec<String>>, RpcError> {
    raw.map(github::label_list).transpose()
}

impl AgentService {
    /// `github_create_issue`, `github_update_issue` and
    /// `github_close_duplicate`: checks the write and shows it as the card.
    /// Writes nothing.
    pub(super) async fn propose_github_write(
        &self,
        project: i64,
        id: &str,
        p: &HostIntakeParams,
    ) -> Result<Value, RpcError> {
        let number = |name: &str| {
            p.number
                .filter(|&n| n > 0)
                .ok_or_else(|| RpcError::invalid_params(format!("{name} needs a number")))
        };
        // Checked before GitHub is asked anything.
        enum Ask {
            Create(String, String, Vec<String>),
            Update(u64, Option<String>, Option<String>, Option<Vec<String>>),
            Close(u64, u64),
        }
        let ask = match p.action.as_str() {
            "github_create_issue" => Ask::Create(
                github::issue_title(p.title.as_deref().unwrap_or_default())?,
                github::issue_body(p.body.as_deref().unwrap_or_default())?,
                labels_of(p.labels.as_deref())?.unwrap_or_default(),
            ),
            "github_update_issue" => {
                let n = number("github_update_issue")?;
                let title = p.title.as_deref().map(github::issue_title).transpose()?;
                let body = p.body.as_deref().map(github::issue_body).transpose()?;
                let labels = labels_of(p.labels.as_deref())?;
                if title.is_none() && body.is_none() && labels.is_none() {
                    return Err(RpcError::invalid_params(
                        "github_update_issue needs a title, a body or labels to set",
                    ));
                }
                Ask::Update(n, title, body, labels)
            }
            "github_close_duplicate" => {
                let n = number("github_close_duplicate")?;
                let of = p.duplicate_of.filter(|&n| n > 0).ok_or_else(|| {
                    RpcError::invalid_params("github_close_duplicate needs duplicate_of")
                })?;
                if n == of {
                    return Err(RpcError::invalid_params(format!(
                        "#{n} cannot be a duplicate of itself"
                    )));
                }
                Ask::Close(n, of)
            }
            other => {
                return Err(RpcError::invalid_params(format!(
                    "unknown GitHub write {other:?}"
                )))
            }
        };
        let (repo, action) = self
            .with_github(project, move |c| {
                let action = match ask {
                    Ask::Create(title, body, labels) => Action::Create {
                        title,
                        body,
                        labels: c.known_labels(&labels)?,
                    },
                    Ask::Update(n, title, body, labels) => {
                        let issue = c.issue_now(n)?;
                        let labels = labels.map(|l| c.known_labels(&l)).transpose()?;
                        edit_of(issue, title, body, labels)?
                    }
                    Ask::Close(n, of) => {
                        let target = c.item_ref(n)?;
                        if !target.open {
                            return Err(RpcError::invalid_params(format!(
                                "#{n} is {} already: only an open issue or pull request can \
                                 be closed as a duplicate",
                                target.state
                            )));
                        }
                        let original = c.item_ref(of)?;
                        Action::CloseDuplicate {
                            target,
                            original,
                            comment: github::duplicate_comment(of),
                        }
                    }
                };
                Ok((c.repo().to_string(), action))
            })
            .await?;
        // Of what the card shows: a field that would not change is not on it.
        let (title, body) = match &action {
            Action::Create { .. } => (true, true),
            Action::Update { title, body, .. } => (title.is_some(), body.is_some()),
            Action::CloseDuplicate { .. } => (false, false),
        };
        let hidden = [(title, &p.title), (body, &p.body)]
            .into_iter()
            .filter(|(shown, _)| *shown)
            .filter_map(|(_, raw)| raw.as_deref())
            .map(|raw| text::visible(raw).hidden)
            .sum();
        let write = GithubWrite {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            repo,
            action,
            hidden,
            proposed_at: now_ms(),
        };
        let mut inner = self.lock();
        let intake = inner
            .intakes
            .get_mut(&project)
            .filter(|i| i.agent == id)
            .ok_or_else(|| RpcError::invalid_params(format!("{id}'s intake ended")))?;
        if intake.github.approving {
            return Err(RpcError::invalid_params(
                "the user is approving the GitHub write shown: wait for how it ends (you are \
                 told with their next message)",
            ));
        }
        if intake.message.card.is_some() {
            return Err(RpcError::invalid_params(
                "a message to a session waits for the user's Send: propose the write once it \
                 is answered",
            ));
        }
        // One card at a time: the session proposal is closed.
        let closed_proposal = intake.proposal.take().is_some();
        intake.github.write = Some(write.clone());
        intake.github.receipt = None;
        self.save_intake_locked(&mut inner, id);
        self.publish(&mut inner);
        tracing::info!(
            "intake {id} proposed a GitHub write: {}",
            write.action.describe()
        );
        let mut text = SHOWN.to_owned();
        if closed_proposal {
            text.push_str(
                " The session proposal card was closed: propose the session again once this \
                 write is approved or declined.",
            );
        }
        Ok(json!({"text": text, "write": write}))
    }

    /// `project.intake.github.approve`: the user approved `project`'s
    /// pending write `p.id`, with the card as they edited it. Checks it
    /// again and writes. A failure that wrote nothing leaves the card, with
    /// the error, to try again; one GitHub may have taken without saying
    /// (its answer lost) ends it, with a receipt that says to check.
    pub async fn approve_github_write(&self, p: ApproveParams) -> Result<Receipt, RpcError> {
        let project = p.project;
        let (agent, write) = {
            let mut inner = self.lock();
            let intake = inner.intakes.get_mut(&project).ok_or_else(|| {
                RpcError::not_found(format!("project {project} has no intake conversation"))
            })?;
            let write = intake
                .github
                .write
                .clone()
                .filter(|w| w.id == p.id)
                .ok_or_else(|| {
                    RpcError::invalid_params(
                        "this GitHub write is not the one waiting: it was replaced, answered \
                         or dropped",
                    )
                })?;
            if intake.github.approving {
                return Err(RpcError::invalid_params(
                    "this GitHub write is being approved already",
                ));
            }
            intake.github.approving = true;
            (intake.agent.clone(), write)
        };
        let _approving = Approving {
            service: self,
            project,
            agent: agent.clone(),
        };
        // What cannot be seen is not dropped unsaid either: the user looks
        // at what is left first.
        let mut hidden = 0;
        let mut cleaned = serde_json::Map::new();
        for (name, raw) in [("title", &p.title), ("body", &p.body)] {
            if let Some(raw) = raw {
                let seen = text::visible(raw);
                hidden += seen.hidden;
                cleaned.insert(name.into(), seen.text.into());
            }
        }
        if hidden > 0 {
            return Err(text::hidden_error(hidden, cleaned));
        }
        // The card as edited, checked as the orchestrator's was.
        let title = p.title.as_deref().map(github::issue_title).transpose()?;
        let body = p.body.as_deref().map(github::issue_body).transpose()?;
        let labels = labels_of(p.labels.as_deref())?;
        let action = match write.action.clone() {
            Action::Create {
                title: t,
                body: b,
                labels: l,
            } => Action::Create {
                title: title.unwrap_or(t),
                body: body.unwrap_or(b),
                labels: labels.unwrap_or(l),
            },
            Action::Update {
                issue,
                title: t,
                body: b,
                labels: l,
            } => edit_of(issue, title.or(t), body.or(b), labels.or(l))?,
            close @ Action::CloseDuplicate { .. } => {
                if title.is_some() || body.is_some() || labels.is_some() {
                    return Err(RpcError::invalid_params(
                        "a duplicate's close has nothing to edit",
                    ));
                }
                close
            }
        };
        let repo = write.repo.clone();
        let done = self
            .with_github(project, move |c| {
                if c.repo().to_string() != repo {
                    return Err(RpcError::invalid_params(format!(
                        "origin is {} now, not {repo}: nothing was written",
                        c.repo()
                    )));
                }
                perform(c, action)
            })
            .await;
        // A write GitHub may have taken without saying: the card goes, so
        // it is not approved again blindly, and the receipt says to look.
        let mut status = match write.action {
            Action::Create { .. } => "filed",
            Action::Update { .. } => "edited",
            Action::CloseDuplicate { .. } => "closed",
        };
        let receipt = match done {
            Ok(receipt) => receipt,
            Err(err) if github::written_unknown(&err) => {
                status = "unknown";
                Receipt {
                    ok: false,
                    text: format!("Unknown whether it was written: {}", err.message),
                    url: None,
                    number: None,
                    created: false,
                    repo: write.repo.clone(),
                }
            }
            Err(err) => return Err(err),
        };
        let note = receipts::github_block(
            status,
            receipt.ok,
            receipt.created,
            &receipt.text,
            &receipt.repo,
            receipt.number,
            receipt.url.as_deref(),
            &format!(
                "The user approved your GitHub write ({}): {}.",
                write.action.describe(),
                receipt_note(&receipt)
            ),
        );
        let mut inner = self.lock();
        let current = inner.intakes.get_mut(&project).filter(|i| i.agent == agent);
        match current {
            Some(intake) => {
                if intake.github.write.as_ref().is_some_and(|w| w.id == p.id) {
                    intake.github.write = None;
                }
                intake.github.receipt = Some(receipt.clone());
                intake.github.notes.push(note);
                self.publish(&mut inner);
            }
            None => tracing::info!("project {project}'s intake ended while it wrote to GitHub"),
        }
        tracing::info!("intake {agent}'s GitHub write: {}", receipt.text);
        Ok(receipt)
    }

    /// `project.intake.github.decline`: the user declined `project`'s
    /// pending write `id`. Nothing is written; the orchestrator is told
    /// with the next prompt.
    pub fn decline_github_write(&self, project: i64, id: u64) -> Result<(), RpcError> {
        let mut inner = self.lock();
        let intake = inner.intakes.get_mut(&project).ok_or_else(|| {
            RpcError::not_found(format!("project {project} has no intake conversation"))
        })?;
        if intake.github.approving {
            return Err(RpcError::invalid_params(
                "this GitHub write is being approved already",
            ));
        }
        let write = intake.github.write.take_if(|w| w.id == id).ok_or_else(|| {
            RpcError::invalid_params(
                "this GitHub write is not the one waiting: it was replaced, answered or \
                     dropped",
            )
        })?;
        let action = write.action.describe();
        intake.github.notes.push(receipts::github_block(
            "declined",
            true,
            false,
            &receipts::declined_text(&action),
            &write.repo,
            None,
            None,
            &format!("The user declined your GitHub write ({action}): nothing was posted."),
        ));
        self.publish(&mut inner);
        Ok(())
    }
}

/// Writes `action` with `c`, after checking GitHub has not moved since the
/// card was made. An error only if nothing was written.
fn perform(c: &github::Client, action: Action) -> Result<Receipt, RpcError> {
    let repo = c.repo().to_string();
    let labelled = |w: &github::Written, did: &str| {
        let mut text = format!("{did} #{} {}", w.number, quote(&w.title));
        if !w.dropped.is_empty() {
            text.push_str(&format!(
                "; GitHub dropped the labels {} (strata's token cannot set labels: it needs \
                 push access)",
                w.dropped
                    .iter()
                    .map(|l| quote(l))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        Receipt {
            ok: w.dropped.is_empty(),
            text,
            url: Some(w.url.clone()),
            number: Some(w.number),
            created: false,
            repo: repo.clone(),
        }
    };
    match action {
        Action::Create {
            title,
            body,
            labels,
        } => {
            let labels = c.known_labels(&labels)?;
            let fields = IssueFields {
                title: Some(title),
                body: Some(body),
                labels: Some(labels),
            };
            let mut receipt = labelled(&c.create_issue(&fields)?, "Filed");
            receipt.created = true;
            Ok(receipt)
        }
        Action::Update {
            issue,
            title,
            body,
            labels,
        } => {
            let n = issue.item.number;
            let now = c.issue_now(n)?;
            if now.item.updated_at != issue.item.updated_at {
                return Err(RpcError::invalid_params(format!(
                    "#{n} changed on GitHub since this card was made: nothing was written. \
                     Ask for the edit again."
                )));
            }
            let labels = labels.map(|l| c.known_labels(&l)).transpose()?;
            let fields = IssueFields {
                title,
                body,
                labels,
            };
            Ok(labelled(&c.update_issue(n, &fields)?, "Edited"))
        }
        Action::CloseDuplicate {
            target, original, ..
        } => {
            let n = target.number;
            let target = c.item_ref(n)?;
            if !target.open {
                return Err(RpcError::invalid_params(format!(
                    "#{n} is {} already: nothing was written",
                    target.state
                )));
            }
            let original = c.item_ref(original.number)?;
            let of = original.number;
            let (ok, text) = match c.close_duplicate(&target, &original)? {
                Closed::Done => (true, format!("Closed #{n} as a duplicate of #{of}")),
                Closed::NotPlanned => (
                    true,
                    format!(
                        "Closed #{n} as not planned, with \"Duplicate of #{of}\" (GitHub would \
                         not take duplicate as the reason)"
                    ),
                ),
                Closed::Failed(why) => (
                    false,
                    format!(
                        "Commented \"Duplicate of #{of}\" on #{n}, but did not close it: {why}"
                    ),
                ),
            };
            Ok(Receipt {
                ok,
                text,
                url: Some(target.url),
                number: Some(n),
                created: false,
                repo,
            })
        }
    }
}

/// A receipt as the orchestrator is told it.
fn receipt_note(r: &Receipt) -> String {
    match &r.url {
        Some(url) => format!("{} ({url})", r.text),
        None => r.text.clone(),
    }
}

/// An approve under way; ends with the guard.
struct Approving<'a> {
    service: &'a AgentService,
    project: i64,
    agent: String,
}

impl Drop for Approving<'_> {
    fn drop(&mut self) {
        let mut inner = self.service.lock();
        if let Some(intake) = inner
            .intakes
            .get_mut(&self.project)
            .filter(|i| i.agent == self.agent)
        {
            intake.github.approving = false;
        }
    }
}

/// `project.intake.github.approve`'s params: the write, and the card's
/// fields as the user edited them (absent: as proposed).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApproveParams {
    pub project: i64,
    pub id: u64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub labels: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclineParams {
    project: i64,
    id: u64,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    // The user's alone, as project.intake.start is: the agent host's
    // connection is refused.
    let s = service.clone();
    registry.register_peer(
        "project.intake.github.approve",
        move |p: ApproveParams, peer: Arc<Peer>| {
            let s = s.clone();
            async move {
                s.user_only(&peer, "project.intake.github.approve")?;
                s.approve_github_write(p).await
            }
        },
    );
    let s = service;
    registry.register_peer(
        "project.intake.github.decline",
        move |p: DeclineParams, peer: Arc<Peer>| {
            let s = s.clone();
            async move {
                s.user_only(&peer, "project.intake.github.decline")?;
                s.decline_github_write(p.project, p.id)
                    .map(|()| Value::Null)
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue() -> IssueNow {
        IssueNow {
            item: ItemRef {
                number: 7,
                title: "Old".into(),
                state: "open".into(),
                open: true,
                pull: false,
                url: "https://github.com/o/r/issues/7".into(),
                id: Some(70),
                updated_at: "2026-12-01T00:00:00Z".into(),
                comments: 0,
            },
            body: "Body.".into(),
            labels: vec!["ui".into(), "size: S".into()],
            hidden_labels: false,
        }
    }

    #[test]
    fn an_edit_keeps_only_what_changes() {
        let Action::Update {
            title,
            body,
            labels,
            ..
        } = edit_of(
            issue(),
            Some("New".into()),
            Some("Body.".into()),
            Some(vec!["Size: s".into(), "UI".into()]),
        )
        .unwrap()
        else {
            panic!()
        };
        assert_eq!(title.as_deref(), Some("New"));
        assert_eq!(body, None);
        assert_eq!(labels, None);
        let err = edit_of(issue(), Some("Old".into()), None, None).unwrap_err();
        assert!(
            err.message.contains("nothing would change"),
            "{}",
            err.message
        );
        // Labels it cannot show would be dropped unseen by a labels edit.
        let hidden = IssueNow {
            hidden_labels: true,
            ..issue()
        };
        let err = edit_of(hidden.clone(), None, None, Some(vec!["ui".into()])).unwrap_err();
        assert!(err.message.contains("drop them unseen"), "{}", err.message);
        assert!(edit_of(hidden, Some("New".into()), None, None).is_ok());
    }

    #[test]
    fn cards_serialize_as_the_part_shows_them() {
        let write = GithubWrite {
            id: 3,
            repo: "o/r".into(),
            hidden: 0,
            action: Action::CloseDuplicate {
                target: issue().item,
                original: ItemRef {
                    number: 5,
                    pull: true,
                    ..issue().item
                },
                comment: "Duplicate of #5".into(),
            },
            proposed_at: 9,
        };
        let v = serde_json::to_value(&write).unwrap();
        assert_eq!(v["kind"], "close_duplicate");
        assert_eq!(v["target"]["number"], 7);
        assert_eq!(v["original"]["pull"], true);
        assert_eq!(v["comment"], "Duplicate of #5");
        assert_eq!(v["proposedAt"], 9);
        // GitHub's ids and dates stay strata-core's.
        assert!(v["target"].get("id").is_none());
        assert!(v["target"].get("updatedAt").is_none());
        let v = serde_json::to_value(Action::Update {
            issue: issue(),
            title: Some("New".into()),
            body: None,
            labels: None,
        })
        .unwrap();
        assert_eq!(v["kind"], "update");
        assert_eq!(v["issue"]["number"], 7);
        assert_eq!(v["issue"]["body"], "Body.");
        assert_eq!(v["title"], "New");
        assert_eq!(v["body"], Value::Null);
    }
}
