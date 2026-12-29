//! Hosted agents' slash commands, for the agent window's `/` popup
//! (`agent.commands`).
//!
//! The agent host reports a session's commands when they change
//! (`agent.host.commands`) and with each attach: built-in commands, skills
//! and plugins' commands, from the SDK's server info and Claude Code's init
//! message, without the ones bound to a terminal (sidecar/strata_sidecar/
//! commands.py). They are kept in memory per agent, until it is forgotten:
//! they outlast a stopped session, which the next prompt resumes with the
//! same commands, but not a restart of strata-core with the session closed.
//!
//! The host is a client like any other, so what it sends is checked: names
//! are 1 to 128 letters, digits, `_`, `-`, `.` or `:` (others are dropped),
//! descriptions and hints are cleaned and cut short, and a list stops at
//! [`MAX_COMMANDS`].

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use strata_ipc::RpcError;

use super::host::hosted_id;
use super::messages::text::cut_text;
use super::{AgentService, Inner};
use strata_base::rpc::Registry;

/// The most commands kept for one agent.
pub const MAX_COMMANDS: usize = 1000;
const MAX_NAME: usize = 128;
const MAX_DESCRIPTION: usize = 512;
const MAX_HINT: usize = 128;

/// Where a command comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Builtin,
    Skill,
    Plugin,
}

/// One slash command, without its `/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// What its arguments look like (`[focus]`), or empty.
    #[serde(default)]
    pub hint: String,
    /// `null` while the session has not said which commands are skills.
    #[serde(default)]
    pub kind: Option<Kind>,
}

/// What `agent.commands` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Commands {
    /// The agent whose list this is: the one asked about, another hosted
    /// agent in its project, or `null` when none has a list yet.
    pub agent: Option<String>,
    pub commands: Vec<Command>,
}

fn valid_name(name: &str) -> bool {
    (1..=MAX_NAME).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

fn one_line(text: &str, max: usize) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    cut_text(&joined, max).0
}

/// `reported` checked and bounded: invalid names dropped, text cleaned and
/// cut, sorted by name without duplicates, at most [`MAX_COMMANDS`].
pub fn bounded(reported: Vec<Command>) -> Vec<Command> {
    let mut out: Vec<Command> = reported
        .into_iter()
        .filter(|c| valid_name(&c.name))
        .map(|c| Command {
            description: one_line(&c.description, MAX_DESCRIPTION),
            hint: one_line(&c.hint, MAX_HINT),
            ..c
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out.truncate(MAX_COMMANDS);
    out
}

impl AgentService {
    /// Keeps `commands` for the hosted session `session`, as the host
    /// reported them.
    pub(super) fn set_commands_locked(&self, inner: &mut Inner, id: &str, commands: Vec<Command>) {
        inner.commands.insert(id.to_owned(), bounded(commands));
    }

    /// `agent.host.commands`: the session's commands changed.
    pub fn host_commands(&self, session: &str, commands: Vec<Command>) -> Result<(), RpcError> {
        let id = hosted_id(session);
        let mut inner = self.lock();
        Self::hosted(&mut inner, &id)?;
        self.set_commands_locked(&mut inner, &id, commands);
        Ok(())
    }

    /// `agent.commands`: the slash commands of agent `id`, or of the newest
    /// hosted agent in its project (or in `project`) that has a list.
    pub fn commands(&self, id: Option<&str>, project: Option<i64>) -> Result<Commands, RpcError> {
        let mut inner = self.lock();
        let project = match (id, project) {
            (Some(id), None) => {
                if let Some(list) = inner.commands.get(id) {
                    return Ok(Commands {
                        agent: Some(id.to_owned()),
                        commands: list.clone(),
                    });
                }
                let agent = inner
                    .agents
                    .get(id)
                    .cloned()
                    .ok_or_else(|| RpcError::not_found(format!("no agent {id}")))?;
                self.info(&mut inner, &agent).project_id
            }
            (None, Some(project)) => Some(project),
            _ => {
                return Err(RpcError::invalid_params(
                    "agent.commands takes an id or a project",
                ))
            }
        };
        let mut candidates: Vec<_> = inner
            .agents
            .values()
            .filter(|a| a.hosted && inner.commands.contains_key(&a.id))
            .cloned()
            .collect();
        candidates.sort_by(|a, b| (b.updated_at, &b.id).cmp(&(a.updated_at, &a.id)));
        for agent in candidates {
            if project.is_some() && self.info(&mut inner, &agent).project_id == project {
                return Ok(Commands {
                    commands: inner.commands[&agent.id].clone(),
                    agent: Some(agent.id),
                });
            }
        }
        Ok(Commands {
            agent: None,
            commands: Vec::new(),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandsParams {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    project: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HostCommandsParams {
    session: String,
    commands: Vec<Command>,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    let s = service.clone();
    registry.register("agent.commands", move |p: CommandsParams| {
        let s = s.clone();
        async move { s.commands(p.id.as_deref(), p.project) }
    });
    let s = service;
    registry.register("agent.host.commands", move |p: HostCommandsParams| {
        let s = s.clone();
        async move {
            s.host_commands(&p.session, p.commands)
                .map(|()| Value::Null)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str, description: &str) -> Command {
        Command {
            name: name.into(),
            description: description.into(),
            hint: String::new(),
            kind: Some(Kind::Builtin),
        }
    }

    #[test]
    fn reports_are_bounded() {
        let out = bounded(vec![
            command("zeta", "last"),
            command(
                "compact",
                "Clear history\n\u{1b}[31mbut keep\u{202e} a summary",
            ),
            command("compact", "a duplicate"),
            command("bad name", ""),
            command("", ""),
            command("plugin:tool", &"x".repeat(2000)),
        ]);
        let names: Vec<_> = out.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["compact", "plugin:tool", "zeta"]);
        assert_eq!(out[0].description, "Clear history but keep a summary");
        assert_eq!(out[1].description.chars().count(), MAX_DESCRIPTION + 1);

        let many = (0..MAX_COMMANDS + 5)
            .map(|i| command(&format!("c{i:05}"), ""))
            .collect();
        assert_eq!(bounded(many).len(), MAX_COMMANDS);
    }
}
