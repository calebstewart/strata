//! Session titles (#85): a short name for each hosted agent, shown in place
//! of its worktree's name, which is also its Claude Code session's name.
//!
//! - **After the first reply** (the first `result` that is not an error), an
//!   agent without a title asks the host for one (`agent.host.title`): the
//!   title Claude Code gave the session itself, if its transcript has one,
//!   else one the host asks a model for. Asked once per agent and daemon
//!   run, whatever the answer.
//! - **Spawning with a title** (`agent.spawn`'s `title`, #144) sets it from
//!   the start: none is asked for, and Claude Code gets it after the first
//!   turn, as for a rename made before a transcript exists.
//! - **Renaming** (`agent.rename`) sets it by hand. A rename while a title is
//!   being asked for wins.
//! - **Claude Code gets the same name** (`agent.host.rename`): the running
//!   session through its process (as its own `/rename` does), or a stopped
//!   one in its transcript, which it reads when it next starts. A session
//!   with no transcript yet, or with no host to tell, gets it after its
//!   next turn ends.
//!
//! Titles are the agent's (or the model's) text, so they are cleaned like
//! everything else it writes, and more: one line of plain text, no control,
//! bidirectional or invisible formatting characters, at most
//! [`MAX_TITLE_CHARS`] characters, never empty. Without one, surfaces show
//! the worktree's name (`AgentInfo::title`).

use std::sync::Arc;

use serde::Serialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::host::{hosted_id, Claim, ClaimKind};
use super::{now_ms, AgentService};

/// Longest title kept, in characters.
pub const MAX_TITLE_CHARS: usize = 60;

/// Characters that take no space: they could hide text or make two titles
/// that look the same differ.
pub(super) fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}' | '\u{180E}' | '\u{200B}'..='\u{200D}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}'
    )
}

/// `raw` as a title: plain text on one line (runs of white space, line
/// breaks included, become one space), without control, bidirectional or
/// invisible formatting characters, cut to [`MAX_TITLE_CHARS`]. `None` if
/// nothing is left.
pub fn clean(raw: &str) -> Option<String> {
    let mut out: String = clean_line(raw, usize::MAX)?
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect();
    out.truncate(out.trim_end().len());
    (!out.is_empty()).then_some(out)
}

/// `raw` as one line of plain text, cleaned as a title is, and cut to
/// `max` characters with `…` when longer. `None` if nothing is left. For
/// other short labels the agent writes (`live`).
pub fn clean_line(raw: &str, max: usize) -> Option<String> {
    let text: String = super::messages::text::clean(raw)
        .chars()
        .filter(|&c| !is_invisible(c))
        .collect();
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= max {
        return Some(line);
    }
    let mut out: String = line.chars().take(max).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    Some(out)
}

/// Where Claude Code's session got a title strata sent it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Applied {
    /// The running session took it at once.
    Session,
    /// Written to the stopped session's transcript; it takes it when it
    /// next starts.
    Transcript,
    /// Not yet (no transcript yet, or no host): sent again after the
    /// session's next turn.
    Pending,
}

/// What `agent.rename` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Renamed {
    /// The title as kept (cleaned).
    pub title: String,
    /// Whether Claude Code's session has it yet.
    pub applied: Applied,
}

impl AgentService {
    /// `agent.rename`: gives a hosted agent a title, in strata at once and
    /// in Claude Code's session as soon as it can be.
    pub async fn rename(&self, id: &str, title: &str) -> Result<Renamed, RpcError> {
        let title = clean(title).ok_or_else(|| RpcError::invalid_params("the title is empty"))?;
        {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            agent.title = Some(title.clone());
            let agent = agent.clone();
            self.save(&agent);
            self.save_brief_title(&agent.id, &title);
            self.publish(&mut inner);
        }
        let applied = self.push_title(id).await;
        Ok(Renamed { title, applied })
    }

    /// After a message from a hosted session: the end of its first turn
    /// asks for a title, and the end of any turn sends Claude Code a title
    /// it does not have yet. Runs in the background.
    pub fn after_host_message(self: &Arc<Self>, session: &str, message: &Value) {
        if message.get("type").and_then(Value::as_str) != Some("result") {
            return;
        }
        let id = hosted_id(session);
        let ask = {
            let mut inner = self.lock();
            let Some(agent) = inner.agents.get(&id).filter(|a| a.hosted) else {
                return;
            };
            let untitled = agent.title.is_none();
            let replied = message.get("is_error").and_then(Value::as_bool) != Some(true);
            if untitled {
                if !replied || !inner.titling.insert(id.clone()) {
                    return;
                }
                true
            } else if inner.title_pending.contains(&id) {
                false
            } else {
                return;
            }
        };
        let s = self.clone();
        tokio::spawn(async move {
            if ask {
                s.ask_title(&id).await;
            } else {
                s.push_title(&id).await;
            }
        });
    }

    /// Asks the host for the session's title and keeps it, unless the agent
    /// was renamed meanwhile.
    async fn ask_title(&self, id: &str) {
        let Ok(conn) = self.connection() else {
            return;
        };
        // A restart of the host would lose the answer (`upgrade`).
        let _claim;
        let (session, cwd) = {
            let mut inner = self.lock();
            let Ok(agent) = Self::hosted(&mut inner, id) else {
                return;
            };
            let found = (agent.session.clone(), agent.cwd.clone());
            if Self::check_not_restarting(&inner, now_ms()).is_err() {
                // Asked once per run: the next run asks again.
                return;
            }
            inner.asking_title.insert(id.to_owned());
            _claim = Claim {
                service: self,
                id: id.to_owned(),
                kind: ClaimKind::Title,
            };
            found
        };
        let reply = Self::call_host(
            &conn,
            "agent.host.title",
            json!({"session": session, "cwd": cwd}),
        )
        .await;
        let title = match reply {
            Ok(v) => v.get("title").and_then(Value::as_str).and_then(clean),
            Err(err) => {
                tracing::warn!("no title for {id}: {}", err.message);
                None
            }
        };
        let Some(title) = title else {
            return;
        };
        {
            let mut inner = self.lock();
            let Some(agent) = inner.agents.get_mut(id).filter(|a| a.title.is_none()) else {
                return;
            };
            agent.title = Some(title.clone());
            let agent = agent.clone();
            self.save(&agent);
            self.save_brief_title(id, &title);
            self.publish(&mut inner);
        }
        self.push_title(id).await;
    }

    /// Keeps the agent's title with its brief, which outlives it.
    fn save_brief_title(&self, id: &str, title: &str) {
        if let Err(err) = super::brief::set_title(&self.store.conn(), id, title) {
            tracing::warn!("cannot keep {id}'s title with its brief: {err}");
        }
    }

    /// Sends the agent's title to its Claude Code session.
    async fn push_title(&self, id: &str) -> Applied {
        let found = {
            let mut inner = self.lock();
            inner.title_pending.insert(id.to_owned());
            inner
                .agents
                .get(id)
                .filter(|a| a.hosted)
                .and_then(|a| Some((a.session.clone(), a.cwd.clone(), a.title.clone()?)))
        };
        let Some((session, cwd, title)) = found else {
            self.lock().title_pending.remove(id);
            return Applied::Pending;
        };
        let Ok(conn) = self.connection() else {
            return Applied::Pending;
        };
        let reply = Self::call_host(
            &conn,
            "agent.host.rename",
            json!({"session": session, "cwd": cwd, "title": title}),
        )
        .await;
        let applied = match reply {
            Ok(v) => match v.get("renamed").and_then(Value::as_str) {
                Some("session") => Applied::Session,
                Some("transcript") => Applied::Transcript,
                _ => Applied::Pending,
            },
            Err(err) => {
                tracing::warn!("cannot rename {id}'s session: {}", err.message);
                Applied::Pending
            }
        };
        let mut inner = self.lock();
        // A later rename is still on its way: it says where things stand.
        let current = inner.agents.get(id).and_then(|a| a.title.as_deref()) == Some(&*title);
        if applied != Applied::Pending && current {
            inner.title_pending.remove(id);
        }
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_one_clean_bounded_line() {
        assert_eq!(
            clean("  Fix the\n flaky\ttest  "),
            Some("Fix the flaky test".into())
        );
        assert_eq!(
            clean("Fix \u{202E}tset\u{202C} the \u{200B}bug\u{1b}[31m!"),
            Some("Fix tset the bug!".into())
        );
        assert_eq!(clean(" \n\u{200B}\t"), None);
        assert_eq!(clean(""), None);
        let long = "word ".repeat(30);
        let cut = clean(&long).unwrap();
        assert!(cut.chars().count() <= MAX_TITLE_CHARS);
        assert!(!cut.ends_with(' '));
        assert_eq!(clean("é".repeat(80).as_str()).unwrap().chars().count(), 60);
    }
}
