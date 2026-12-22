//! Remote control (#260, docs/proposals/phone-approvals.md): a hosted
//! agent's permission requests and questions also go to the phone, through
//! `strata-remote`, a bridge to a private Discord server that is a client
//! of this socket like any other.
//!
//! strata-core keeps only what the bridge and the shell share:
//!
//! - **Whether it is set up** (`remote.enable` in the config). Until it is,
//!   no agent can be switched on and the shell offers no toggle.
//! - **Which agents are on** (`agent.remote`), stored with the agent and off
//!   until the user turns it on for that agent. An agent handed off to a
//!   terminal stops being remote: only hosted agents can be answered.
//! - **What the bridge last said** (`agent.remote.status`): connecting,
//!   connected, or an error, shown beside the toggle.
//!
//! The bridge reads `agentRequests` and answers with `agent.request.answer`
//! like any other client: the first answer wins, and a late one changes
//! nothing. Everything about Discord (the token, who may answer, what is
//! shown, when Allow is offered) lives in the bridge.

use serde::Serialize;
use strata_ipc::RpcError;

use super::messages::text::cut_text;
use super::{now_ms, AgentService};

/// The longest status detail kept, in characters.
const MAX_DETAIL_CHARS: usize = 256;

/// The `agentRemote` part.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSlot {
    /// Remote control is set up: agents can be switched on.
    pub enabled: bool,
    /// What the bridge last said: `off` (it has not said anything since
    /// strata-core started), `connecting`, `connected` or `error`.
    pub status: Status,
    /// One line of plain text from the bridge, with `error` why.
    pub detail: Option<String>,
    /// When `status` last changed, unix milliseconds; 0 before it has.
    pub since: i64,
    /// The session is locked (logind's `LockedHint`): nobody is at the
    /// desk, so the bridge posts requests at once. `false` without logind.
    pub locked: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Off,
    Connecting,
    Connected,
    Error,
}

/// What `agent.remote` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RemoteSet {
    pub remote: bool,
}

impl AgentService {
    /// Remote control is set up (`remote.enable`).
    pub fn use_remote(&self) {
        let mut inner = self.lock();
        inner.remote.enabled = true;
        self.publish(&mut inner);
    }

    /// The session was locked or unlocked.
    pub fn set_desk_locked(&self, locked: bool) {
        let mut inner = self.lock();
        if inner.remote.locked != locked {
            inner.remote.locked = locked;
            self.publish(&mut inner);
        }
    }

    /// `agent.remote`: switches remote control on or off for a hosted agent.
    pub fn set_remote(&self, id: &str, on: bool) -> Result<RemoteSet, RpcError> {
        let mut inner = self.lock();
        if on && !inner.remote.enabled {
            return Err(RpcError::invalid_params(
                "remote control is not set up (the config's `remote.enable`)",
            ));
        }
        let agent = Self::hosted(&mut inner, id)?;
        if agent.remote != on {
            agent.remote = on;
            let agent = agent.clone();
            self.save(&agent);
            self.publish(&mut inner);
        }
        Ok(RemoteSet { remote: on })
    }

    /// `agent.remote.status`: the bridge says how it is doing.
    pub fn remote_status(&self, status: Status, detail: Option<&str>) -> Result<(), RpcError> {
        let mut inner = self.lock();
        if !inner.remote.enabled {
            return Err(RpcError::invalid_params("remote control is not set up"));
        }
        let detail = detail
            .map(|d| cut_text(d.lines().next().unwrap_or("").trim(), MAX_DETAIL_CHARS).0)
            .filter(|d| !d.is_empty());
        let slot = &mut inner.remote;
        if slot.status != status {
            slot.since = now_ms();
        }
        slot.status = status;
        slot.detail = detail;
        self.publish(&mut inner);
        Ok(())
    }
}
