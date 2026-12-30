//! What an intake conversation had not taken when it ended (#638).
//!
//! A session that ends leaves the prompts it never took in its agent's
//! `live.unsent` ([`super::live`]), for a client to put back in the reply
//! box (`agent.prompt.unsent`). An intake conversation's agent is forgotten
//! as it ends (closed, parked, started from, or replaced by a resumed
//! idea), so they pass to the project instead, and from there to its next
//! conversation, in whose `live.unsent` clients find them as any agent's.
//!
//! They wait with the project only until that conversation opens: usually
//! at once, but opening it can fail. Not stored, as no agent's unsent
//! prompts are; they go for good with their project.

use super::live::{Queued, MAX_QUEUED};
use super::{now_ms, AgentService, Inner};

impl AgentService {
    /// The session of the agent `id` ended ([`super::live::Live::end_session`]).
    pub(super) fn end_live_locked(&self, inner: &mut Inner, id: &str, now: i64) {
        if let Some(live) = inner.live.get_mut(id) {
            let dropped = live.end_session(now);
            self.discard_prompts(&dropped);
        }
    }

    /// The intake agent `id` of `project` is being forgotten: what it never
    /// took is the project's.
    pub(super) fn keep_unsent_locked(&self, inner: &mut Inner, project: i64, id: &str) {
        // Its session may have gone without a stop.
        self.end_live_locked(inner, id, now_ms());
        let Some(live) = inner.live.get_mut(id) else {
            return;
        };
        let left = live.take_unsent();
        if left.is_empty() {
            return;
        }
        if !inner.projects.iter().any(|p| p.id == project) {
            return self.discard_prompts(&left);
        }
        let kept = inner.intake_unsent.entry(project).or_default();
        kept.extend(left);
        let over = kept.len().saturating_sub(MAX_QUEUED);
        let dropped: Vec<Queued> = kept.drain(..over).collect();
        self.discard_prompts(&dropped);
    }

    /// `project`'s new conversation is the agent `id`: it gives back what
    /// the ones before it never took.
    pub(super) fn hand_on_unsent_locked(&self, inner: &mut Inner, project: i64, id: &str) {
        if let Some(kept) = inner.intake_unsent.remove(&project) {
            inner.live.entry(id.to_owned()).or_default().unsent = kept;
        }
    }

    /// `project` was removed from strata: nobody can be given its intake's
    /// prompts any more.
    pub(super) fn drop_unsent_locked(&self, inner: &mut Inner, project: i64) {
        let mut dropped = inner.intake_unsent.remove(&project).unwrap_or_default();
        for agent in inner.agents.values().filter(|a| a.intake == Some(project)) {
            if let Some(live) = inner.live.get_mut(&agent.id) {
                dropped.extend(live.take_unsent());
            }
        }
        self.discard_prompts(&dropped);
    }

    /// Deletes what is still staged for prompts nobody gets back.
    fn discard_prompts(&self, prompts: &[Queued]) {
        let Some(stage) = self.attachments.get() else {
            return;
        };
        for id in prompts
            .iter()
            .flat_map(|q| &q.attachments)
            .filter_map(|a| a.id.as_deref())
        {
            if let Err(err) = stage.remove(id) {
                tracing::warn!("cannot remove the attachment {id}: {}", err.message);
            }
        }
    }
}
