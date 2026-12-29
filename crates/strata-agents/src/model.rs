//! A hosted agent's model and permission mode (#98).
//!
//! Each hosted agent has a model and a permission mode, stored with it, so a
//! resume keeps them. `None` leaves either to Claude Code's settings (the
//! user's `model`, `permissions.defaultMode`).
//!
//! - **Starting**: `agent.spawn` takes them, and every start of the session
//!   (`agent.host.spawn`, the first one and each resume) passes them on.
//! - **A project's default mode** (#175, `project.defaultMode`): a new
//!   session spawned without a mode starts in it (an explicit mode wins;
//!   without either, Claude Code's settings decide). It is stored as the
//!   agent's own mode at the spawn, so changing the default later leaves
//!   existing agents alone. It is never bypass ([`check_default_mode`]).
//! - **A project's default model** (#257, `project.defaultModel`): the same
//!   for the model. A model picked for the session wins, `default` (Claude
//!   Code's default) included ([`Start::model_picked`]).
//! - **Changing** (`agent.model`, `agent.mode`): stored at once, and sent to
//!   the running session (`agent.host.model`, `agent.host.mode`, the SDK's
//!   `set_model` and `set_permission_mode`); a session that is not running
//!   takes them when it next starts.
//! - **Following the session**: its `init` message (each turn) and `status`
//!   messages say what it runs with. The mode it reports is stored (Claude
//!   Code leaves plan mode by itself, and a resume continues in the mode it
//!   left off in). The model it reports is shown while it runs, but not
//!   stored: it is the resolved id (`claude-opus-5-5`), and keeping it would
//!   pin an agent that follows the default. `/model <name>` typed as a prompt
//!   is stored as the model chosen.
//! - **Leaving plan mode** (`planExitMode`): a session that starts in
//!   plan mode leaves it, when its plan is approved, into the mode it
//!   would have had without plan: the project's default mode, else Claude
//!   Code's settings. Claude Code returns to the mode it was in before
//!   plan, so the host starts the session in that mode and switches it to
//!   plan before its first prompt (a session started in plan would go back
//!   to `default`). A session switched to plan while it runs goes back to
//!   the mode it was switched from, as in a terminal. Never bypass.
//! - **Bypass** (`bypassPermissions`) runs every tool without asking. It is
//!   never set by accident: the methods refuse it without `confirm`, and
//!   Claude Code takes it only in a session started in it, so switching a
//!   running session into it restarts the session (stops it; the next
//!   prompt resumes it in bypass). It is refused while a turn runs, which a
//!   restart would end.
//!
//! What `can_use_tool` (strata's permission requests) sees in each mode:
//! `default`, `acceptEdits` and `plan` ask strata for whatever Claude Code
//! would ask the user about (fewer in `acceptEdits`: edits in the worktree
//! are allowed). In `auto`, Claude Code's classifier approves or denies each
//! call itself; only what it leaves to the user (by default, tools marked
//! destructive) reaches strata. `dontAsk` never asks: anything the user's
//! rules do not allow is denied, so strata hears nothing. `bypassPermissions`
//! allows everything (bar explicit deny rules) without calling it.

use serde::Serialize;
use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};

use super::adapter::util::str_field;
use super::host::{Claim, ClaimKind};
use super::{now_ms, AgentService, Inner};

/// Claude Code's permission modes, as the SDK names them.
pub const MODES: [&str; 6] = [
    "default",
    "acceptEdits",
    "plan",
    "auto",
    "dontAsk",
    "bypassPermissions",
];
/// Plan mode: the session plans, and asks for the plan's approval.
pub const PLAN: &str = "plan";
/// Every tool runs without asking.
pub const BYPASS: &str = "bypassPermissions";
/// Longest model name accepted, in bytes.
pub const MAX_MODEL_LEN: usize = 128;

/// A permission mode, if `mode` is one.
pub fn check_mode(mode: &str) -> Result<&'static str, RpcError> {
    MODES.iter().find(|m| **m == mode).copied().ok_or_else(|| {
        RpcError::invalid_params(format!(
            "unknown permission mode {mode} (one of {})",
            MODES.join(", ")
        ))
    })
}

/// A project's default permission mode (`project.defaultMode`): a known
/// mode other than bypass, or `None` (empty, or `none`) to clear it.
/// Bypass stays a choice made, and confirmed, for one agent at a time.
pub fn check_default_mode(mode: Option<&str>) -> Result<Option<&'static str>, RpcError> {
    let Some(mode) = mode
        .map(str::trim)
        .filter(|m| !m.is_empty() && *m != "none")
    else {
        return Ok(None);
    };
    let mode = check_mode(mode)?;
    if mode == BYPASS {
        return Err(RpcError::invalid_params(
            "bypassPermissions cannot be a project's default: it runs every tool without asking, \
             so it is confirmed for each agent (strata agent spawn --mode bypassPermissions --yes)",
        ));
    }
    Ok(Some(mode))
}

/// A model name as Claude Code takes it: an alias (`sonnet`, `opus[1m]`) or
/// a full id (`claude-opus-5-5`, a Bedrock or Vertex id). `default` (or
/// nothing) is `None`: Claude Code's default.
pub fn check_model(model: &str) -> Result<Option<String>, RpcError> {
    let model = model.trim();
    if model.is_empty() || model == "default" {
        return Ok(None);
    }
    let ok = model.len() <= MAX_MODEL_LEN
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/@[]".contains(c));
    if !ok {
        return Err(RpcError::invalid_params(format!(
            "not a model name: {model:?}"
        )));
    }
    Ok(Some(model.to_owned()))
}

/// A project's default model (`project.defaultModel`): a model name, or
/// `None` (empty, `default` or `none`) to clear it.
pub fn check_default_model(model: Option<&str>) -> Result<Option<String>, RpcError> {
    match model.map(str::trim) {
        None | Some("none") => Ok(None),
        Some(model) => check_model(model),
    }
}

/// What a hosted agent starts with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Start {
    pub model: Option<String>,
    pub mode: Option<String>,
    /// A model was picked for it, `default` included (so `model` may be
    /// `None`): the project's default model does not apply.
    pub model_picked: bool,
    /// Starting in plan mode, the mode it leaves plan into
    /// ([`Start::with_plan_exit`]); `None`: Claude Code's settings.
    pub plan_exit: Option<String>,
}

impl Start {
    /// Checked: a known mode, a model name, and bypass only with `confirm`.
    pub fn new(model: Option<&str>, mode: Option<&str>, confirm: bool) -> Result<Self, RpcError> {
        let model_picked = model_picked(model);
        let model = match model {
            Some(m) => check_model(m)?,
            None => None,
        };
        let mode = match mode {
            Some(m) => Some(check_mode(m)?.to_owned()),
            None => None,
        };
        if mode.as_deref() == Some(BYPASS) && !confirm {
            return Err(bypass_unconfirmed());
        }
        Ok(Self {
            model,
            mode,
            model_picked,
            plan_exit: None,
        })
    }

    /// Without a mode of its own, the project's default (`default`, as
    /// stored; checked again, so a bypass that reached the column some
    /// other way is still never used).
    pub(super) fn or_default_mode(mut self, default: Option<String>) -> Self {
        if self.mode.is_none() {
            self.mode = check_default_mode(default.as_deref())
                .ok()
                .flatten()
                .map(str::to_owned);
        }
        self
    }

    /// Without a model picked for it, the project's default (`default`, as
    /// stored; checked again).
    pub(super) fn or_default_model(mut self, default: Option<String>) -> Self {
        if !self.model_picked && self.model.is_none() {
            self.model = check_default_model(default.as_deref()).ok().flatten();
        }
        self
    }

    /// Starting in plan mode, it leaves plan into the project's default
    /// mode (`default`, as stored; checked again, so never bypass), unless
    /// that is plan itself: then, and without one, Claude Code's settings.
    pub(super) fn with_plan_exit(mut self, default: Option<String>) -> Self {
        self.plan_exit = None;
        if self.mode.as_deref() == Some(PLAN) {
            self.plan_exit = check_default_mode(default.as_deref())
                .ok()
                .flatten()
                .filter(|m| *m != PLAN)
                .map(str::to_owned);
        }
        self
    }

    /// Adds them to `agent.host.spawn`'s params, where set.
    pub(super) fn add_to(&self, params: &mut Value) {
        if let Some(model) = &self.model {
            params["model"] = json!(model);
        }
        if let Some(mode) = &self.mode {
            params["permissionMode"] = json!(mode);
            if let Some(exit) = self.plan_exit.as_ref().filter(|_| mode == PLAN) {
                params["planExitMode"] = json!(exit);
            }
        }
    }
}

/// Whether `model`, as `agent.spawn` was given it, picks one: any value,
/// `default` included, but not an empty one.
fn model_picked(model: Option<&str>) -> bool {
    model.is_some_and(|m| !m.trim().is_empty())
}

fn bypass_unconfirmed() -> RpcError {
    RpcError::invalid_params(
        "bypassPermissions runs every tool without asking: confirm it (confirm: true; strata agent mode --yes)",
    )
}

/// Whether the session has the change yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Applied {
    /// The running session took it.
    Session,
    /// The session is not running (or was restarted for it): it takes it
    /// when it next starts.
    NextStart,
}

/// What `agent.model` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelSet {
    /// The model as kept; `null`: Claude Code's default.
    pub model: Option<String>,
    pub applied: Applied,
}

/// What `agent.mode` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModeSet {
    pub mode: String,
    pub applied: Applied,
}

/// The model and permission mode a session's message reports: its `init`,
/// or a `status` (sent when the mode changes). Each at the message's top
/// level or in its raw `data`.
pub fn reported(message: &Value) -> (Option<String>, Option<&'static str>) {
    if str_field(message, "type") != Some("system")
        || !matches!(str_field(message, "subtype"), Some("init" | "status"))
    {
        return (None, None);
    }
    let field = |name: &str| {
        str_field(message, name).or_else(|| message.get("data").and_then(|d| str_field(d, name)))
    };
    let model = field("model").and_then(|m| check_model(m).ok().flatten());
    let mode = field("permissionMode").and_then(|m| check_mode(m).ok());
    (model, mode)
}

/// The model a prompt switches to, if it is `/model <name>`: `Some(None)`
/// for `default`. `None` for any other prompt (`/model` alone included,
/// which only shows the model).
pub fn from_prompt(prompt: &str) -> Option<Option<String>> {
    let rest = prompt.trim().strip_prefix("/model")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut words = rest.split_whitespace();
    let name = words.next()?;
    if words.next().is_some() {
        return None;
    }
    check_model(name).ok()
}

impl AgentService {
    /// The permission mode new sessions in `project` start in, if it has
    /// one (`projects.default_permission_mode`).
    pub(super) fn project_default_mode(&self, project: i64) -> Option<String> {
        strata_base::store::projects::default_mode(&self.store.conn(), project).unwrap_or_else(
            |err| {
                tracing::warn!("cannot read project {project}'s default mode: {err}");
                None
            },
        )
    }

    /// The model new sessions in `project` start on, if it has one
    /// (`projects.default_model`).
    pub(super) fn project_default_model(&self, project: i64) -> Option<String> {
        strata_base::store::projects::default_model(&self.store.conn(), project).unwrap_or_else(
            |err| {
                tracing::warn!("cannot read project {project}'s default model: {err}");
                None
            },
        )
    }

    /// `agent.model`: sets a hosted agent's model.
    pub async fn set_model(&self, id: &str, model: &str) -> Result<ModelSet, RpcError> {
        let model = check_model(model)?;
        // As for a mode switch: none reaches a host being restarted, and
        // the host is not idle while one is on its way (`upgrade`).
        let _claim;
        let (session, loaded) = {
            let mut inner = self.lock();
            if Self::hosted(&mut inner, id)?.loaded {
                Self::check_not_restarting(&inner, now_ms())?;
            }
            *inner.switching.entry(id.to_owned()).or_default() += 1;
            _claim = Claim {
                service: self,
                id: id.to_owned(),
                kind: ClaimKind::Mode,
            };
            let agent = Self::hosted(&mut inner, id)?;
            agent.model = model.clone();
            let found = (agent.session.clone(), agent.loaded);
            let agent = agent.clone();
            self.save(&agent);
            // What it ran on before no longer says what it runs on.
            inner.models.remove(id);
            self.publish(&mut inner);
            found
        };
        let applied = if !loaded {
            Applied::NextStart
        } else {
            let conn = self.connection()?;
            let params = json!({"session": session, "model": model});
            match Self::call_host(&conn, "agent.host.model", params).await {
                Ok(_) => Applied::Session,
                Err(err) if err.code == codes::NOT_FOUND => Applied::NextStart,
                Err(err) => return Err(err),
            }
        };
        Ok(ModelSet { model, applied })
    }

    /// `agent.mode`: sets a hosted agent's permission mode. Bypass needs
    /// `confirm`.
    pub async fn set_mode(&self, id: &str, mode: &str, confirm: bool) -> Result<ModeSet, RpcError> {
        let mode = check_mode(mode)?;
        if mode == BYPASS && !confirm {
            return Err(bypass_unconfirmed());
        }
        // The host is not idle while a switch is on its way: a bypass
        // restart stops the session and expects the next prompt to resume
        // it (`upgrade`).
        let _claim;
        let (session, loaded, busy) = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            let found = (agent.session.clone(), agent.loaded, agent.state.is_busy());
            if found.1 {
                Self::check_not_restarting(&inner, now_ms())?;
            }
            *inner.switching.entry(id.to_owned()).or_default() += 1;
            _claim = Claim {
                service: self,
                id: id.to_owned(),
                kind: ClaimKind::Mode,
            };
            found
        };
        let mut applied = Applied::NextStart;
        if loaded {
            let conn = self.connection()?;
            let params = json!({"session": session, "mode": mode});
            match Self::call_host(&conn, "agent.host.mode", params).await {
                Ok(reply) if reply.get("applied") == Some(&Value::Bool(false)) => {
                    // Bypass, in a session not started in it: a restart.
                    if busy {
                        return Err(RpcError::invalid_params(format!(
                            "{id} has to restart for bypassPermissions, which would end its turn; \
                             set it once the turn is over (or stopped)"
                        )));
                    }
                    self.store_mode(id, mode)?;
                    self.stop(id).await?;
                    tracing::info!("{id} restarts in bypassPermissions at its next prompt");
                    return Ok(ModeSet {
                        mode: mode.to_owned(),
                        applied: Applied::NextStart,
                    });
                }
                Ok(_) => applied = Applied::Session,
                Err(err) if err.code == codes::NOT_FOUND => {}
                Err(err) => return Err(err),
            }
        }
        self.store_mode(id, mode)?;
        if mode == BYPASS {
            tracing::warn!("{id} is in bypassPermissions: every tool runs without asking");
        }
        Ok(ModeSet {
            mode: mode.to_owned(),
            applied,
        })
    }

    fn store_mode(&self, id: &str, mode: &str) -> Result<(), RpcError> {
        let mut inner = self.lock();
        let agent = Self::hosted(&mut inner, id)?;
        agent.permission_mode = Some(mode.to_owned());
        // Switched by hand: no longer the plan's exit.
        agent.plan_approved = false;
        agent.approved_mode = None;
        let agent = agent.clone();
        self.save(&agent);
        self.publish(&mut inner);
        Ok(())
    }

    /// A message from the hosted session `id`: the model and mode it
    /// reports. Returns whether anything shown changed.
    pub(super) fn observe_model_locked(
        &self,
        inner: &mut Inner,
        id: &str,
        message: &Value,
    ) -> bool {
        let (model, mode) = reported(message);
        let mut changed = false;
        if let Some(model) = model {
            changed |= inner.models.get(id) != Some(&model);
            inner.models.insert(id.to_owned(), model);
        }
        if let Some(mode) = mode {
            if let Some(agent) = inner
                .agents
                .get_mut(id)
                .filter(|a| a.permission_mode.as_deref() != Some(mode))
            {
                // Nothing chose a mode for it (a pick or a switch would have
                // set one): the first it reports is the one it started in.
                if agent.permission_mode.is_none() {
                    agent.start_mode = Some(mode.to_owned());
                }
                // Out of plan after the user approved the plan: the plan's
                // exit, which the user just chose. Never bypass.
                let from_plan = agent.permission_mode.as_deref() == Some(PLAN);
                agent.approved_mode =
                    (agent.plan_approved && from_plan && mode != BYPASS).then(|| mode.to_owned());
                agent.plan_approved = false;
                agent.permission_mode = Some(mode.to_owned());
                let agent = agent.clone();
                self.save(&agent);
                changed = true;
            }
        }
        changed
    }

    /// A prompt is on its way to `id`'s session: `/model <name>` changes
    /// the model it will be resumed with too.
    pub(super) fn note_prompt_model(&self, id: &str, prompt: &str) {
        let Some(model) = from_prompt(prompt) else {
            return;
        };
        let mut inner = self.lock();
        let Some(agent) = inner.agents.get_mut(id).filter(|a| a.hosted) else {
            return;
        };
        if agent.model == model {
            return;
        }
        agent.model = model;
        let agent = agent.clone();
        self.save(&agent);
        inner.models.remove(id);
        self.publish(&mut inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_and_models_are_checked() {
        assert_eq!(check_mode("plan").unwrap(), "plan");
        assert!(check_mode("yolo").is_err());
        assert!(check_mode("").is_err());
        assert_eq!(check_model("opus[1m]").unwrap(), Some("opus[1m]".into()));
        assert_eq!(
            check_model("us.anthropic.claude-opus-5-5:0").unwrap(),
            Some("us.anthropic.claude-opus-5-5:0".into())
        );
        assert_eq!(check_model("default").unwrap(), None);
        assert_eq!(check_model("  ").unwrap(), None);
        assert!(check_model("opus; rm -rf ~").is_err());
        assert!(check_model(&"x".repeat(200)).is_err());
    }

    #[test]
    fn bypass_needs_a_confirm() {
        assert!(Start::new(None, Some(BYPASS), false).is_err());
        let start = Start::new(Some("sonnet"), Some(BYPASS), true).unwrap();
        let mut params = json!({"session": "s"});
        start.add_to(&mut params);
        assert_eq!(
            params,
            json!({"session": "s", "model": "sonnet", "permissionMode": BYPASS})
        );
        let mut params = json!({});
        Start::default().add_to(&mut params);
        assert_eq!(params, json!({}));
    }

    #[test]
    fn a_project_default_is_any_mode_but_bypass() {
        assert_eq!(check_default_mode(Some("auto")).unwrap(), Some("auto"));
        assert_eq!(check_default_mode(Some("plan")).unwrap(), Some("plan"));
        assert_eq!(check_default_mode(None).unwrap(), None);
        assert_eq!(check_default_mode(Some("none")).unwrap(), None);
        assert_eq!(check_default_mode(Some(" ")).unwrap(), None);
        let err = check_default_mode(Some(BYPASS)).unwrap_err();
        assert!(err.message.contains("cannot be a project's default"));
        assert!(check_default_mode(Some("sideways")).is_err());

        // An explicit mode wins; without one, the default; never bypass.
        let start = Start::new(None, Some("plan"), false).unwrap();
        assert_eq!(
            start.or_default_mode(Some("auto".into())).mode.as_deref(),
            Some("plan")
        );
        let start = Start::default().or_default_mode(Some("auto".into()));
        assert_eq!(start.mode.as_deref(), Some("auto"));
        assert_eq!(Start::default().or_default_mode(None).mode, None);
        let start = Start::default().or_default_mode(Some(BYPASS.into()));
        assert_eq!(start.mode, None);
    }

    #[test]
    fn plan_mode_leaves_for_the_projects_default() {
        let plan = || Start::new(None, Some(PLAN), false).unwrap();
        let start = plan().with_plan_exit(Some("auto".into()));
        assert_eq!(start.plan_exit.as_deref(), Some("auto"));
        let mut params = json!({});
        start.add_to(&mut params);
        assert_eq!(
            params,
            json!({"permissionMode": "plan", "planExitMode": "auto"})
        );
        // Never bypass; plan itself or none leaves it to Claude Code.
        for default in [
            Some(BYPASS.into()),
            Some(PLAN.into()),
            Some("none".into()),
            None,
        ] {
            assert_eq!(
                plan().with_plan_exit(default.clone()).plan_exit,
                None,
                "{default:?}"
            );
        }
        // Only a session starting in plan has one.
        let start = Start::new(None, Some("default"), false)
            .unwrap()
            .with_plan_exit(Some("auto".into()));
        assert_eq!(start.plan_exit, None);
        let mut params = json!({});
        Start {
            plan_exit: Some("auto".into()),
            ..Start::new(None, Some("acceptEdits"), false).unwrap()
        }
        .add_to(&mut params);
        assert_eq!(params, json!({"permissionMode": "acceptEdits"}));
    }

    #[test]
    fn a_project_default_model_is_any_model_name() {
        assert_eq!(
            check_default_model(Some("sonnet")).unwrap().as_deref(),
            Some("sonnet")
        );
        assert_eq!(check_default_model(None).unwrap(), None);
        assert_eq!(check_default_model(Some("none")).unwrap(), None);
        assert_eq!(check_default_model(Some("default")).unwrap(), None);
        assert_eq!(check_default_model(Some(" ")).unwrap(), None);
        assert!(check_default_model(Some("not a model")).is_err());

        // A model picked wins, Claude Code's default included; without
        // one, the project's default.
        let sonnet = || Some("sonnet".to_owned());
        let start = Start::new(Some("opus"), None, false).unwrap();
        assert_eq!(
            start.or_default_model(sonnet()).model.as_deref(),
            Some("opus")
        );
        let start = Start::new(Some("default"), None, false).unwrap();
        assert_eq!(start.model, None);
        assert_eq!(start.or_default_model(sonnet()).model, None);
        let start = Start::new(None, None, false).unwrap();
        assert_eq!(
            start.or_default_model(sonnet()).model.as_deref(),
            Some("sonnet")
        );
        let start = Start::new(Some(""), None, false).unwrap();
        assert_eq!(
            start.or_default_model(sonnet()).model.as_deref(),
            Some("sonnet")
        );
        assert_eq!(Start::default().or_default_model(None).model, None);
        // A stored value that is not a model name is not used.
        let start = Start::default().or_default_model(Some("rm -rf".into()));
        assert_eq!(start.model, None);
    }

    #[test]
    fn sessions_report_their_model_and_mode() {
        let init = json!({"type": "system", "subtype": "init",
            "data": {"model": "claude-opus-5-5", "permissionMode": "plan"}});
        assert_eq!(
            reported(&init),
            (Some("claude-opus-5-5".into()), Some("plan"))
        );
        let status =
            json!({"type": "system", "subtype": "status", "permissionMode": "acceptEdits"});
        assert_eq!(reported(&status), (None, Some("acceptEdits")));
        let odd =
            json!({"type": "system", "subtype": "status", "data": {"permissionMode": "sideways"}});
        assert_eq!(reported(&odd), (None, None));
        let other = json!({"type": "assistant", "model": "claude-opus-5-5"});
        assert_eq!(reported(&other), (None, None));
    }

    #[test]
    fn model_prompts_are_read() {
        assert_eq!(from_prompt("/model sonnet"), Some(Some("sonnet".into())));
        assert_eq!(
            from_prompt("  /model   opus[1m] \n"),
            Some(Some("opus[1m]".into()))
        );
        assert_eq!(from_prompt("/model default"), Some(None));
        assert_eq!(from_prompt("/model"), None);
        assert_eq!(from_prompt("/modelx sonnet"), None);
        assert_eq!(from_prompt("/model sonnet please"), None);
        assert_eq!(from_prompt("use /model sonnet"), None);
    }
}
