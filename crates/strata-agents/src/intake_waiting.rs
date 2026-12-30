//! A project's intake conversation that waits for the user to send a
//! message (#642): the orchestrator's `SendMessage` call waits on its card
//! ([`super::intake_message`]), and the turn with it, so the agent needs
//! the user as one with a question does.
//!
//! - **Its state** is `waiting_input` for as long as the card is up,
//!   whatever else the session reports meanwhile ([`message_wait`],
//!   `AgentService::apply_locked`), so everything that counts waiting agents
//!   counts it. Its detail names the recipient. Once the card is answered or
//!   dropped, the agent waits on the requests it still has, or runs on.
//! - **What a notification says** comes from
//!   [`AgentService::waiting_messages`]: who it is for, never the text. A
//!   start of the text would pass for all of it.
//!
//! A GitHub write that waits for approval ([`super::intake_github`]) holds
//! up nothing, so it does not count: the inbox lists it in a group of its
//! own.

use std::collections::BTreeMap;

use super::adapter::util::tool_key;
use super::design::quote;
use super::machine::{Activity, Agent, AgentState};
use super::requests::Request;
use super::{now_ms, AgentService, Inner};

/// A message that waits for the user's Send, for a notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingMessage {
    /// The intake agent, and its title ("strata intake").
    pub agent: String,
    pub agent_name: String,
    /// Its card. Not used again while strata-core runs.
    pub card: u64,
    /// The recipient the orchestrator named, by title.
    pub to: String,
    pub project: Option<String>,
    pub project_name: Option<String>,
}

/// What intake agent `id` waits on the user for, while its message's card
/// is up: the state it is in, and its detail.
pub(super) fn message_wait(inner: &Inner, id: &str) -> Option<(Activity, String)> {
    let project = inner.agents.get(id)?.intake?;
    let intake = inner.intakes.get(&project).filter(|i| i.agent == id)?;
    let card = intake.message.card.as_ref()?;
    let call = intake.message.waiter.as_ref().map(|(_, call)| &call[..]);
    let activity = Activity::WaitingInput {
        tool: Some(tool_key("SendMessage", None, call)),
    };
    Some((activity, format!("Message to {}", quote(&card.to.title))))
}

/// Intake agents stored as waiting on a message: cards are not stored, so
/// after a restart they wait on nothing.
pub(super) fn forget_waits(
    agents: &mut BTreeMap<String, Agent>,
    requests: &BTreeMap<i64, Request>,
) {
    for agent in agents.values_mut() {
        if agent.intake.is_some()
            && agent.state == AgentState::WaitingInput
            && !requests.values().any(|r| r.agent == agent.id && r.waits())
        {
            agent.state = AgentState::Running;
            agent.detail = None;
        }
    }
}

impl AgentService {
    /// Intake agent `id`'s message has its card up: it waits for the user.
    pub(super) fn wait_for_send_locked(&self, inner: &mut Inner, id: &str) {
        if let Some((activity, detail)) = message_wait(inner, id) {
            self.apply_locked(inner, id, &activity, Some(detail), false, now_ms());
        }
    }

    /// Intake agent `id`'s card was answered or dropped.
    pub(super) fn end_wait_for_send_locked(&self, inner: &mut Inner, id: &str) {
        self.settle_locked(inner, id, None, now_ms());
    }

    /// The messages that wait for the user's Send, by project.
    pub fn waiting_messages(&self) -> Vec<WaitingMessage> {
        let mut inner = self.lock();
        let cards: Vec<(String, u64, String)> = inner
            .intakes
            .values()
            .filter_map(|i| {
                let card = i.message.card.as_ref()?;
                Some((i.agent.clone(), card.id, card.to.title.clone()))
            })
            .collect();
        cards
            .into_iter()
            .filter_map(|(id, card, to)| {
                let agent = inner.agents.get(&id)?.clone();
                let info = self.info(&mut inner, &agent);
                Some(WaitingMessage {
                    agent: id,
                    agent_name: info.title,
                    card,
                    to,
                    project: info.project,
                    project_name: info.project_name,
                })
            })
            .collect()
    }
}
