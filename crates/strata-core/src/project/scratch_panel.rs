//! The scratch terminal as a panel (`scratch.backend = "panel"`): a
//! prototype beside the terminal window of [`super::scratch`], which stays
//! the default.
//!
//! - The shell draws the scratch (shell/scratch/ScratchPanel.qml): a
//!   layer-shell panel with a terminal item in it. Nothing is a window, so
//!   there is no class, no special workspace and no box to cut out.
//! - A scratch's shell lives in a session of strata's own tmux server
//!   (`scratch.tmux`: its own socket and config), one session per scratch:
//!   [`session_name`] of the project's workspace, or of `""` for the one
//!   shared outside projects. The panel's terminal runs a tmux client
//!   attached to it. So a hidden scratch keeps its shell, history and
//!   running programs, through a restart of the shell and of strata-core.
//! - strata-core starts a session before it says the scratch is shown, and
//!   through `terminal.launcher`: the tmux server is then in a scope of its
//!   own, not in the shell's unit or strata-core's.
//! - Which scratch is shown is only in memory ([`PanelScratch`]) and
//!   published in the `scratch` part. After a restart none is shown; the
//!   sessions are still there.
//! - The rules for which scratch a key shows and when a shown one hides are
//!   the window scratch's.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::scratch::{scratch_cwd, ToggleResult, REVEAL_GENERATIONS};
use super::store::{self, ProjectRow};
use super::{db_err, Inner, ProjectService};
use crate::config::Config;
use crate::hypr::Dispatch;

/// How long one tmux command may take. They are quick (a request to a
/// local server), and they run with the project state locked.
const TMUX_TIMEOUT: Duration = Duration::from_secs(5);

/// The scratch the panel shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PanelScratch {
    /// The project's workspace, or `""` for the shared one.
    key: String,
    /// The workspace it is shown over: it hides when another is in front.
    workspace: String,
    /// Its tmux session.
    session: String,
}

/// The tmux session of the scratch `key`. tmux takes no `.` or `:` in a
/// session's name, and a leading `=` or `$` means something to it, so
/// every byte but letters, digits and `-` is written `_xx`: two keys never
/// share a name.
pub fn session_name(key: &str) -> String {
    if key.is_empty() {
        return "shared".into();
    }
    let mut name = String::from("p-");
    for byte in key.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' {
            name.push(byte as char);
        } else {
            name.push_str(&format!("_{byte:02x}"));
        }
    }
    name
}

/// The command line that makes `session`, its shell in `cwd`, without
/// attaching to it. Through the launcher, since the first one starts the
/// tmux server: with `systemd-run --scope` the server gets a scope of its
/// own, named for the scratch.
pub fn new_session_argv(config: &Config, session: &str, cwd: &Path, suffix: &str) -> Vec<String> {
    let mut argv = crate::palette::launch::unit_prefix(
        &config.terminal.launcher,
        &config.scratch.class,
        suffix,
    );
    argv.extend(config.scratch.tmux.iter().cloned());
    argv.extend([
        "new-session".into(),
        "-d".into(),
        "-s".into(),
        session.to_owned(),
        "-c".into(),
        cwd.to_string_lossy().into_owned(),
    ]);
    argv
}

/// Runs `argv` to its end and returns its output.
async fn run(argv: &[String]) -> Result<std::process::Output, String> {
    let (program, args) = argv.split_first().ok_or("scratch.tmux is empty")?;
    let child = tokio::process::Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    match tokio::time::timeout(TMUX_TIMEOUT, child.wait_with_output()).await {
        Ok(output) => output.map_err(|e| format!("cannot run {program}: {e}")),
        Err(_) => Err(format!("{program} did not answer")),
    }
}

impl ProjectService {
    /// A command of strata's tmux server.
    async fn tmux(&self, args: &[&str]) -> Result<std::process::Output, String> {
        let mut argv = self.config.scratch.tmux.clone();
        argv.extend(args.iter().map(|a| (*a).to_owned()));
        run(&argv).await
    }

    /// Whether the scratch `key` has a session. An error when tmux could
    /// not say (it cannot be run, or did not answer): that is not "none",
    /// and a caller that would then forget or replace a session must not.
    pub(super) async fn panel_has_scratch(&self, key: &str) -> Result<bool, RpcError> {
        let target = format!("={}", session_name(key));
        let unknown = |why: String| {
            RpcError::internal(format!("cannot ask tmux for the scratch terminal: {why}"))
        };
        let output = self
            .tmux(&["has-session", "-t", &target])
            .await
            .map_err(unknown)?;
        match output.status.code() {
            Some(0) => Ok(true),
            // No such session, or no server running: tmux exits 1 for both.
            Some(1) => Ok(false),
            _ => Err(unknown(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            )),
        }
    }

    /// Makes the session of the scratch `key` unless it exists. Returns
    /// whether it made one.
    async fn panel_ensure(&self, key: &str, cwd: &Path) -> Result<bool, RpcError> {
        if self.panel_has_scratch(key).await? {
            return Ok(false);
        }
        let argv = new_session_argv(
            &self.config,
            &session_name(key),
            cwd,
            &crate::palette::random_suffix(),
        );
        let failed =
            |why: String| RpcError::internal(format!("cannot start the scratch terminal: {why}"));
        let output = run(&argv).await.map_err(failed)?;
        if !output.status.success() {
            return Err(failed(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        Ok(true)
    }

    /// Every session's name and the pid of its shell.
    async fn panel_shells(&self) -> Vec<(String, i64)> {
        let Ok(output) = self
            .tmux(&["list-panes", "-a", "-F", "#{session_name} #{pane_pid}"])
            .await
        else {
            return Vec::new();
        };
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let (session, pid) = line.rsplit_once(' ')?;
                Some((session.to_owned(), pid.parse().ok()?))
            })
            .collect()
    }

    /// `scratch.toggle` with the panel backend.
    pub(super) async fn toggle_panel(
        &self,
        inner: &mut Inner,
        projects: &[ProjectRow],
    ) -> Result<ToggleResult, RpcError> {
        if let Some(shown) = inner.panel_scratch.take() {
            self.publish(inner);
            return Ok(ToggleResult {
                shown: false,
                project: project_of(projects, &shown.key),
                started: false,
            });
        }
        let (project, target) = self.scratch_place(inner, projects).await?;
        let key = project.map(|p| p.workspace.as_str()).unwrap_or("");
        let started = self.panel_ensure(key, &scratch_cwd(project)).await?;
        inner.panel_scratch = Some(PanelScratch {
            key: key.to_owned(),
            workspace: target,
            session: session_name(key),
        });
        self.publish(inner);
        Ok(ToggleResult {
            shown: true,
            project: project.map(|p| p.id),
            started,
        })
    }

    /// Hides the panel. Returns whether a scratch was shown.
    pub(super) fn hide_panel(&self, inner: &mut Inner) -> bool {
        inner.panel_scratch.take().is_some()
    }

    /// Hides the panel if it shows the scratch `key` (its project closing).
    pub(super) fn hide_panel_of(&self, inner: &mut Inner, key: &str) {
        if inner.panel_scratch.as_ref().is_some_and(|p| p.key == key) {
            inner.panel_scratch = None;
        }
    }

    /// During a refresh: the panel hides when the workspace it was shown
    /// over is no longer the one in front (`front`).
    pub(super) fn stray_panel(&self, inner: &mut Inner, front: &str) {
        if inner
            .panel_scratch
            .as_ref()
            .is_some_and(|p| p.workspace != front)
        {
            inner.panel_scratch = None;
        }
    }

    /// `scratch.reveal` with the panel backend: shows the scratch whose
    /// shell `pid` descends from, opening its project.
    pub(super) async fn reveal_panel(&self, pid: i64) -> Result<bool, RpcError> {
        let shells = self.panel_shells().await;
        let proc = self.proc.clone();
        let found = tokio::task::spawn_blocking(move || {
            shells
                .into_iter()
                .find(|(_, shell)| proc.descends_within(pid, *shell, REVEAL_GENERATIONS))
                .map(|(session, _)| session)
        })
        .await
        .map_err(|e| RpcError::internal(format!("cannot read processes: {e}")))?;
        let Some(session) = found else {
            return Ok(false);
        };
        let projects = store::list(&self.store.conn()).map_err(db_err)?;
        let project = projects
            .into_iter()
            .find(|p| !p.is_home() && session_name(&p.workspace) == session);
        // A session no scratch has (its project was forgotten some other
        // way): nothing to show.
        if project.is_none() && session != session_name("") {
            return Ok(false);
        }
        let key = project
            .as_ref()
            .map(|p| p.workspace.clone())
            .unwrap_or_default();
        if let Some(project) = project {
            self.open(project, None, false).await?;
        }
        let mut inner = self.inner.lock().await;
        self.refresh(&mut inner).await?;
        // As for a window scratch (`focus_scratch`): a project's shows on
        // its project's workspace, so a space over it is closed first; the
        // shared one shows over the space.
        let special = self.focused_special().await?;
        let workspace = match (key.is_empty(), special) {
            (false, Some(special)) => {
                let name = special.strip_prefix("special:").unwrap_or(&special);
                self.hypr
                    .dispatch(&Dispatch::ToggleSpecial {
                        name: name.to_owned(),
                    })
                    .await?;
                key.clone()
            }
            (false, None) => key.clone(),
            (true, Some(special)) => special,
            (true, None) => inner.active_workspace.clone(),
        };
        inner.panel_scratch = Some(PanelScratch {
            key,
            workspace,
            session,
        });
        self.publish(&inner);
        Ok(true)
    }

    /// The `scratch` part with the panel backend: `panel` tells the shell
    /// to draw it, attached to `session`.
    pub(super) fn panel_part(&self, inner: &Inner, projects: &[ProjectRow]) -> Value {
        match &inner.panel_scratch {
            Some(shown) => json!({
                "shown": true,
                "panel": true,
                "session": shown.session,
                "project": project_of(projects, &shown.key),
                "workspace": shown.workspace,
            }),
            None => json!({ "shown": false }),
        }
    }
}

/// The project whose scratch `key` is; `None` for the shared one.
fn project_of(projects: &[ProjectRow], key: &str) -> Option<i64> {
    projects
        .iter()
        .find(|p| !key.is_empty() && p.workspace == key)
        .map(|p| p.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_names_are_tmux_safe_and_distinct() {
        assert_eq!(session_name(""), "shared");
        assert_eq!(session_name("strata"), "p-strata");
        assert_eq!(session_name("my-app"), "p-my-app");
        // tmux would turn both `.` and `:` into `_`.
        assert_eq!(session_name("a.b"), "p-a_2eb");
        assert_eq!(session_name("a:b"), "p-a_3ab");
        assert_eq!(session_name("a_b"), "p-a_5fb");
        // A project named "shared" is not the shared scratch.
        assert_ne!(session_name("shared"), session_name(""));
    }

    #[test]
    fn a_session_starts_through_the_launcher_in_its_own_scope() {
        let mut config = Config::default();
        config.terminal.launcher = vec!["systemd-run".into(), "--user".into(), "--scope".into()];
        config.scratch.tmux = vec!["/bin/tmux".into(), "-L".into(), "strata-scratch".into()];
        assert_eq!(
            new_session_argv(&config, "p-strata", Path::new("/src/strata"), "abc"),
            [
                "systemd-run",
                "--user",
                "--scope",
                "--unit=app-strata-strata\\x2dscratch-abc",
                "--",
                "/bin/tmux",
                "-L",
                "strata-scratch",
                "new-session",
                "-d",
                "-s",
                "p-strata",
                "-c",
                "/src/strata",
            ]
        );
    }
}
