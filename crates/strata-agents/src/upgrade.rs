//! A stale agent host (#99): restarting the sidecar onto the build
//! strata-core expects, once no hosted agent is busy.
//!
//! A home-manager switch restarts strata-core but not `strata-sidecar.service`
//! (`X-RestartIfChanged=false`: that would stop every hosted agent mid-turn),
//! so the two can run different builds. The sidecar says which build it is
//! when it attaches (`agent.host.attach`'s `build`: the Nix store path it runs
//! from), and strata-core compares that with the one it was configured with
//! (`agentHost.build`, the home-manager module's `sidecarPackage`). A host
//! that reports another build, or none (one older than the handshake), is
//! stale.
//!
//! While it is stale, strata-core waits until no hosted agent is busy
//! ([`AgentService::host_busy_locked`]), then restarts it with
//! `agentHost.restart` (`systemctl --user restart strata-sidecar.service`).
//! systemd stops the old process, which closes its sessions, and starts the
//! new build, which attaches; the sessions resume on their next prompt, as
//! after any restart of the host. Idleness is checked twice: when the host
//! seems idle, then again [`SETTLE`] later, under the same lock that shuts
//! the gate: from then until the new host attaches (or
//! [`RESTART_GATE_MS`] pass), prompts, spawns and model and mode switches
//! are refused rather than sent to a host about to go.
//!
//! Background tasks and sub-agents can outlive a turn, so the host lists
//! the ones still running when it attaches: right after a switch restarted
//! strata-core, that is the only way to know of them. A host older than the
//! handshake (no `build`) cannot, so its open sessions keep it until they
//! close or have been quiet for [`LEGACY_QUIET_MS`].
//!
//! It restarts once. A host that still reports the wrong build after that
//! (or a restart command that fails) is left alone, with a warning, until
//! strata-core itself restarts: a broken new build must not be restarted in
//! a loop. Every restart, and why, is logged.
//!
//! The `agentHost` part says where this stands, with the notice the agent
//! window and the inbox show.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use strata_ipc::{codes, RpcError};

use super::live::TaskStatus;
use super::{now_ms, AgentService, Inner};

/// How long the host has to stay idle before it is restarted, so a prompt
/// sent just after a turn ends is not cut off.
pub const SETTLE: Duration = Duration::from_secs(2);
/// How long prompts are refused after a restart begins, at most (the new
/// host's attach ends it sooner).
pub const RESTART_GATE_MS: i64 = 60_000;
/// How long the open sessions of a host that reports no build (one older
/// than the handshake, which cannot list its background tasks either) must
/// have sent nothing before it is restarted with them open.
pub const LEGACY_QUIET_MS: i64 = 30 * 60_000;
/// How long the restart command may take.
const RESTART_TIMEOUT: Duration = Duration::from_secs(120);

/// What the agent window and the inbox show while the host is stale.
pub const NOTICE_STALE: &str = "Agent host is out of date: restarts when agents are idle";
/// And once restarting it did not help.
#[cfg(not(target_os = "macos"))]
pub const NOTICE_GAVE_UP: &str =
    "Agent host is out of date, and restarting it did not update it: see journalctl --user -u strata-sidecar";
#[cfg(target_os = "macos")]
pub const NOTICE_GAVE_UP: &str =
    "Agent host is out of date, and restarting it did not update it: see ~/Library/Logs/strata-sidecar.log";

/// What the host is called where it is run: systemd, or launchd on macOS.
pub(super) const SERVICE: &str = if cfg!(target_os = "macos") {
    "strata-sidecar"
} else {
    "strata-sidecar.service"
};

/// Restarts the host: a seam so tests restart nothing.
pub trait HostRestarter: Send + Sync {
    fn restart(&self) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;
}

/// Restarts the host by running a command (`agentHost.restart`).
pub struct CommandRestarter(pub Vec<String>);

impl HostRestarter for CommandRestarter {
    fn restart(&self) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> {
        let argv = self.0.clone();
        Box::pin(async move {
            let (program, args) = argv
                .split_first()
                .ok_or_else(|| "no restart command is configured".to_owned())?;
            let child = tokio::process::Command::new(program)
                .args(args)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true)
                .output();
            let out = tokio::time::timeout(RESTART_TIMEOUT, child)
                .await
                .map_err(|_| format!("{program} did not finish"))?
                .map_err(|e| format!("cannot run {program}: {e}"))?;
            if out.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "{program} failed ({}): {}",
                    out.status,
                    String::from_utf8_lossy(&out.stderr).trim()
                ))
            }
        })
    }
}

/// Where the host's build stands. Kept in [`Inner`], so the idle check and
/// the gate are one step.
#[derive(Debug, Default)]
pub(super) struct Upgrade {
    /// A host is attached.
    pub(super) attached: bool,
    /// The build the attached (or last) host reported.
    reported: Option<String>,
    /// It is not the build strata-core expects.
    stale: bool,
    /// strata-core restarted it once already.
    tried: bool,
    /// Restarting did not help (or could not run): no more tries.
    gave_up: bool,
    /// A restart began then: prompts are refused until the new host attaches.
    restarting_since: Option<i64>,
    /// When a hosted session last sent a message (or the host attached):
    /// how long a host too old to report its tasks has been quiet.
    pub(super) last_activity: i64,
}

impl Upgrade {
    /// Waiting to restart the host.
    pub(super) fn due(&self) -> bool {
        self.attached && self.stale && !self.tried && !self.gave_up
    }
}

/// The `agentHost` part.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInfo {
    /// A host is attached.
    pub attached: bool,
    /// The build it reported: its store path, or `null`.
    pub build: Option<String>,
    /// The build strata-core expects, or `null` when it was not told one
    /// (then no host is ever stale).
    pub expected: Option<String>,
    /// The host runs another build than `expected`.
    pub stale: bool,
    /// It is stale, and restarting it did not help: strata will not try
    /// again, so it is up to the user (`notice` says where to look).
    pub gave_up: bool,
    /// What to show about it, or `null`.
    pub notice: Option<String>,
}

impl AgentService {
    /// Expects the host to report `build` (its store path) and restarts it
    /// with `restarter` when it does not. Without this, no host is stale.
    /// Only the first call counts.
    pub fn use_host_build(&self, build: String, restarter: Arc<dyn HostRestarter>) {
        let _ = self.host_build.set((build, restarter));
        self.publish(&mut self.lock());
    }

    fn expected_build(&self) -> Option<&str> {
        self.host_build.get().map(|(build, _)| build.as_str())
    }

    /// A host attached, reporting `build`.
    pub(super) fn note_host_build_locked(
        &self,
        inner: &mut Inner,
        build: Option<String>,
        now: i64,
    ) {
        let expected = self.expected_build();
        let up = &mut inner.upgrade;
        up.attached = true;
        up.last_activity = now;
        up.restarting_since = None;
        up.stale = expected.is_some_and(|e| build.as_deref() != Some(e));
        let shown = build.as_deref().unwrap_or("an unknown build").to_owned();
        up.reported = build;
        let Some(expected) = expected else {
            return;
        };
        if !up.stale {
            if up.tried {
                tracing::info!("the agent host restarted on {expected}");
                up.tried = false;
            }
        } else if up.gave_up {
            // Warned already.
        } else if up.tried {
            up.gave_up = true;
            tracing::warn!(
                "the agent host still runs {shown} after a restart, not {expected}; \
                 not restarting it again (restart {SERVICE} by hand)"
            );
        } else {
            tracing::info!(
                "the agent host runs {shown}, not {expected}; \
                 restarting it once no hosted agent is busy"
            );
        }
    }

    pub(super) fn note_host_detached_locked(inner: &mut Inner) {
        inner.upgrade.attached = false;
    }

    /// The `agentHost` part's value.
    pub(super) fn host_info(&self, inner: &Inner) -> HostInfo {
        let up = &inner.upgrade;
        let notice = match (up.stale, up.gave_up) {
            (false, _) => None,
            (true, false) => Some(NOTICE_STALE.to_owned()),
            (true, true) => Some(NOTICE_GAVE_UP.to_owned()),
        };
        HostInfo {
            attached: up.attached,
            build: up.reported.clone(),
            expected: self.expected_build().map(str::to_owned),
            stale: up.stale,
            gave_up: up.stale && up.gave_up,
            notice,
        }
    }

    /// Whether the host waits to be restarted: worth a look at idleness.
    pub(super) fn host_restart_due(&self) -> bool {
        self.lock().upgrade.due()
    }

    /// Refuses what would reach a host that is being restarted. Called
    /// under the lock that takes the caller's claim, so a restart cannot
    /// begin between the two.
    pub(super) fn check_not_restarting(inner: &Inner, now: i64) -> Result<(), RpcError> {
        match inner.upgrade.restarting_since {
            Some(since) if now - since < RESTART_GATE_MS => Err(RpcError::new(
                codes::AGENT_HOST_UNAVAILABLE,
                "the agent host is restarting to update; try again in a moment",
            )),
            _ => Ok(()),
        }
    }

    /// Why restarting the host now would interrupt something, if it would:
    /// a hosted agent that is working, waiting on the user (a permission
    /// request or question) or starting a turn; a prompt or spawn on its way;
    /// a mode switch (a bypass restart) or hand-off under way; an answer not
    /// yet delivered; a background task still running in an open session
    /// (the host lists them when it attaches, so they are known after a
    /// restart of strata-core too); a title being asked for; or, for a host
    /// too old to list its tasks, an open session that has not been quiet
    /// for [`LEGACY_QUIET_MS`].
    pub(super) fn host_busy_locked(inner: &Inner, now: i64) -> Option<String> {
        if let Some(id) = inner.prompting.keys().next() {
            return Some(format!("a prompt is on its way to {id}"));
        }
        if let Some(id) = inner.switching.keys().next() {
            return Some(format!("{id} is switching its model or permission mode"));
        }
        if let Some(id) = inner.handing_off.iter().next() {
            return Some(format!("{id} is being handed off"));
        }
        if let Some(a) = inner
            .agents
            .values()
            .find(|a| a.hosted && a.state.is_busy())
        {
            return Some(format!("{} is {}", a.id, a.state.as_str()));
        }
        // A design request waits on the user, not the host.
        if let Some(r) = inner.requests.values().find(|r| !r.is_design()) {
            return Some(format!("{} has a request open", r.agent));
        }
        for (id, live) in &inner.live {
            let open = inner.agents.get(id).is_some_and(|a| a.hosted && a.loaded);
            if open && live.tasks.iter().any(|t| t.status == TaskStatus::Running) {
                return Some(format!("{id} has a background task running"));
            }
        }
        if let Some(id) = inner.asking_title.iter().next() {
            return Some(format!("the host is asked for {id}'s title"));
        }
        // A host older than the build handshake does not report its tasks
        // either: after a restart of strata-core, a background task in one
        // of its sessions would be invisible. Its open sessions keep it
        // until they close or have been quiet for LEGACY_QUIET_MS.
        if inner.upgrade.reported.is_none() {
            let quiet = now - inner.upgrade.last_activity;
            if quiet < LEGACY_QUIET_MS {
                if let Some(a) = inner.agents.values().find(|a| a.hosted && a.loaded) {
                    return Some(format!(
                        "{} is open in a host too old to report its background tasks \
                         (quiet for {}s of {}s)",
                        a.id,
                        quiet / 1000,
                        LEGACY_QUIET_MS / 1000
                    ));
                }
            }
        }
        None
    }

    /// Restarts the host if it is stale, has not been restarted yet, and no
    /// hosted agent is busy. Returns whether it did (or tried).
    pub async fn restart_host_if_idle(&self) -> bool {
        let Some((expected, restarter)) = self.host_build.get().cloned() else {
            return false;
        };
        let reported = {
            let mut inner = self.lock();
            if !inner.upgrade.due() {
                return false;
            }
            if let Some(why) = Self::host_busy_locked(&inner, now_ms()) {
                tracing::debug!("not restarting the stale agent host yet: {why}");
                return false;
            }
            inner.upgrade.tried = true;
            inner.upgrade.restarting_since = Some(now_ms());
            self.publish(&mut inner);
            inner.upgrade.reported.clone()
        };
        tracing::info!(
            "restarting the agent host: it runs {}, strata-core expects {expected}, \
             and no hosted agent is busy",
            reported.as_deref().unwrap_or("an unknown build")
        );
        if let Err(err) = restarter.restart().await {
            tracing::warn!("cannot restart the agent host: {err}; not trying again");
            let mut inner = self.lock();
            inner.upgrade.gave_up = true;
            inner.upgrade.restarting_since = None;
            self.publish(&mut inner);
        }
        true
    }

    /// Restarts the host once it has been idle for [`SETTLE`]: the run
    /// loop's part. One at a time.
    pub(super) fn schedule_host_restart(self: &Arc<Self>) {
        use std::sync::atomic::Ordering;
        if !self.host_restart_due() || Self::host_busy_locked(&self.lock(), now_ms()).is_some() {
            return;
        }
        if self.upgrade_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let s = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(SETTLE).await;
            s.restart_host_if_idle().await;
            s.upgrade_pending.store(false, Ordering::Release);
        });
    }
}
