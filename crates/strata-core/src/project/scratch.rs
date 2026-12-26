//! The scratch terminal (#258): one floating terminal per project, shown
//! over its workspace and hidden again like the palette.
//!
//! - A scratch is a terminal window of its own class (`scratch.class`,
//!   `strata-scratch`), which the Hyprland rules float, size, round, dim
//!   around and keep focused (nix/hm/scratch.nix). It is never one of the
//!   project's saved terminals: those match `terminal.class`.
//! - Which scratch a window is comes from the title it mapped with,
//!   `strata-scratch:<project workspace>`, or `strata-scratch:` for the one
//!   shared by everything outside a project (it starts in `$HOME`). Like the
//!   agent window's title, it survives a restart of strata-core.
//! - Hidden scratches wait on `special:strata-scratch`, which nothing shows.
//!   Showing one moves it to the focused workspace (or the special workspace
//!   shown over it, comms or research) and focuses it; hiding moves it back.
//!   So a hidden scratch keeps its shell, history and running programs.
//! - A shown scratch hides itself when its workspace stops being the one in
//!   front: a workspace or project switch, a special workspace closing, or
//!   its project closing.
//! - Nothing is saved: after a reboot the first toggle starts a fresh one.
//!
//! With `scratch.backend = "panel"` a scratch is not a window but a panel
//! of the shell's, its shell in a tmux session ([`super::scratch_panel`]).
//! Which scratch a key shows and when a shown one hides are decided here
//! for both.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::store::{self, ProjectRow};
use super::terminal::ProcFs;
use super::{db_err, Inner, ProjectService, LAUNCH_TIMEOUT};
use crate::config::{Config, ScratchBackend};
use crate::hypr::{self, Dispatch};

/// Where hidden scratches wait. Never shown.
pub const SCRATCH_WORKSPACE: &str = "special:strata-scratch";
/// The title a scratch maps with, before its project's workspace.
pub const TITLE_PREFIX: &str = "strata-scratch:";

/// How far up from a process `scratch.reveal` looks for a scratch's
/// terminal.
pub(super) const REVEAL_GENERATIONS: usize = 8;

/// How long a scratch whose process is still running is waited for, past
/// `LAUNCH_TIMEOUT` (a slow launcher, a cold start).
const SLOW_LAUNCH_TIMEOUT: Duration = Duration::from_secs(300);

/// A scratch started and not yet mapped, so a second toggle meanwhile does
/// not start another (two scratches for one key, one of them unreachable).
pub(super) struct ScratchLaunch {
    key: String,
    pid: i64,
    started: Instant,
}

impl ScratchLaunch {
    /// Still on its way: recently started, or started a while ago and its
    /// process still running.
    pub(super) fn pending(&self, proc: &ProcFs) -> bool {
        let age = self.started.elapsed();
        age < LAUNCH_TIMEOUT || (age < SLOW_LAUNCH_TIMEOUT && proc.alive(self.pid))
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToggleResult {
    /// Whether a scratch is shown (or on its way) after the toggle.
    pub shown: bool,
    /// The project whose scratch it is; `None` for the shared one.
    pub project: Option<i64>,
    /// Whether a new terminal was started for it.
    pub started: bool,
}

/// Which scratch `client` is: its project's workspace, or `""` for the one
/// outside any project. `None` when it is not a scratch at all.
pub fn scratch_key<'a>(config: &Config, client: &'a hypr::Client) -> Option<&'a str> {
    if client.class != config.scratch.class {
        return None;
    }
    let title = if client.initial_title.is_empty() {
        &client.title
    } else {
        &client.initial_title
    };
    // A scratch-class window strata did not start (no prefix) is still
    // treated as a scratch, the shared one, so it never lingers in front.
    Some(title.strip_prefix(TITLE_PREFIX).unwrap_or(""))
}

pub fn is_scratch(config: &Config, client: &hypr::Client) -> bool {
    client.class == config.scratch.class
}

/// The command line that starts the scratch `key` in `cwd`.
pub fn scratch_argv(config: &Config, key: &str, cwd: &Path) -> Vec<String> {
    let mut argv = super::terminal::launch_prefix(&config.terminal);
    argv.extend(config.terminal.command.iter().cloned());
    argv.extend([
        "--class".into(),
        config.scratch.class.clone(),
        "-T".into(),
        format!("{TITLE_PREFIX}{key}"),
        "--working-directory".into(),
        cwd.to_string_lossy().into_owned(),
    ]);
    argv.extend(config.scratch.args.iter().cloned());
    argv
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Where a scratch's shell starts: its project's directory, or `$HOME` for
/// the shared one and for a project whose directory is gone.
pub(super) fn scratch_cwd(project: Option<&ProjectRow>) -> PathBuf {
    let cwd = project.map(|p| PathBuf::from(&p.path)).unwrap_or_else(home);
    if cwd.is_dir() {
        cwd
    } else {
        home()
    }
}

impl ProjectService {
    /// `scratch.toggle`: hides the shown scratch, or shows the one for
    /// where the user is (the focused project's, or the shared one when no
    /// project is in front), starting it if it does not exist.
    pub async fn toggle_scratch(&self) -> Result<ToggleResult, RpcError> {
        let mut inner = self.inner.lock().await;
        self.refresh(&mut inner).await?;
        let projects = store::list(&self.store.conn()).map_err(db_err)?;
        if self.panel() {
            return self.toggle_panel(&mut inner, &projects).await;
        }

        if let Some(project) = self.shown_scratch(&inner, &projects) {
            self.hide_shown(&mut inner).await?;
            self.publish(&inner);
            return Ok(ToggleResult {
                shown: false,
                project,
                started: false,
            });
        }

        let (project, target) = self.scratch_place(&inner, &projects).await?;
        let key = project.map(|p| p.workspace.as_str()).unwrap_or("");

        let existing = inner
            .windows
            .iter()
            .find(|(_, c)| scratch_key(&self.config, c) == Some(key))
            .map(|(a, _)| a.clone());
        let mut started = false;
        if let Some(address) = existing {
            self.show(&mut inner, &address, &target).await?;
        } else if !inner
            .scratch_launches
            .iter()
            .any(|l| l.key == key && l.pending(&self.proc))
        {
            // A new window maps on the focused workspace (the special one,
            // if shown) and takes focus: nothing to move.
            let cwd = scratch_cwd(project);
            let argv = scratch_argv(&self.config, key, &cwd);
            let pid = self.spawner.spawn(&argv, &cwd).map_err(|e| {
                RpcError::internal(format!("cannot start the scratch terminal: {e}"))
            })?;
            inner.scratch_launches.push(ScratchLaunch {
                key: key.to_owned(),
                pid,
                started: Instant::now(),
            });
            started = true;
        }
        self.publish(&inner);
        Ok(ToggleResult {
            shown: true,
            project: project.map(|p| p.id),
            started,
        })
    }

    /// Whether scratches are panels of the shell's, not windows.
    pub(super) fn panel(&self) -> bool {
        self.config.scratch.backend == ScratchBackend::Panel
    }

    /// Whose scratch the key shows where the user is, and the workspace it
    /// shows over: the focused project's on its workspace, or the shared
    /// one (`None`).
    pub(super) async fn scratch_place<'a>(
        &self,
        inner: &Inner,
        projects: &'a [ProjectRow],
    ) -> Result<(Option<&'a ProjectRow>, String), RpcError> {
        let special = self.focused_special().await?;
        // Over comms or research, outside any project, and in Home (on any
        // numbered workspace; its directory is the shared one's): the
        // shared one.
        let project = if special.is_some() {
            None
        } else {
            projects
                .iter()
                .find(|p| !p.is_home() && p.workspace == inner.active_workspace)
        };
        let target = special.unwrap_or_else(|| inner.active_workspace.clone());
        Ok((project, target))
    }

    /// Whether the scratch `key` (a project's workspace) has a window, or
    /// one on its way: `project.forget` must not leave it behind, for the
    /// next project to take that workspace would take the scratch too.
    pub(super) fn has_scratch(&self, inner: &Inner, key: &str) -> bool {
        inner
            .windows
            .values()
            .any(|c| scratch_key(&self.config, c) == Some(key))
            || inner
                .scratch_launches
                .iter()
                .any(|l| l.key == key && l.pending(&self.proc))
    }

    /// `scratch.hide`: hides the shown scratch, if any (the shell's
    /// click-outside, and the palette opening).
    pub async fn hide_scratch(&self) -> Result<(), RpcError> {
        let mut inner = self.inner.lock().await;
        self.refresh(&mut inner).await?;
        if self.hide_panel(&mut inner) | self.hide_shown(&mut inner).await? {
            self.publish(&inner);
        }
        Ok(())
    }

    /// Shows the scratch at `address` (`window.focus` on one: an agent in a
    /// scratch asking for attention). A project's scratch opens its project
    /// first.
    pub(super) async fn focus_scratch(&self, address: &str) -> Result<(), RpcError> {
        let project = {
            let inner = self.inner.lock().await;
            let client = inner
                .windows
                .get(address)
                .ok_or_else(|| RpcError::not_found(format!("no window {address}")))?;
            let key = scratch_key(&self.config, client).unwrap_or("").to_owned();
            let projects = store::list(&self.store.conn()).map_err(db_err)?;
            projects
                .into_iter()
                .find(|p| !key.is_empty() && p.workspace == key)
        };
        let project_workspace = project.as_ref().map(|p| p.workspace.clone());
        if let Some(project) = project {
            self.open(project, None, false).await?;
        }
        let mut inner = self.inner.lock().await;
        self.refresh(&mut inner).await?;
        let special = self.focused_special().await?;
        if let Some(shown) = inner
            .windows
            .iter()
            .find(|(a, c)| {
                a.as_str() != address
                    && is_scratch(&self.config, c)
                    && c.workspace.key() != SCRATCH_WORKSPACE
            })
            .map(|(a, _)| a.clone())
        {
            self.move_to(&mut inner, &shown, SCRATCH_WORKSPACE).await?;
        }
        // A project's scratch belongs on its project's workspace (anywhere
        // else it would be hidden again as a stray): a space shown over the
        // project is closed first. The shared one shows over the space.
        let target = match (project_workspace, special) {
            (Some(workspace), Some(special)) => {
                let name = special.strip_prefix("special:").unwrap_or(&special);
                self.hypr
                    .dispatch(&Dispatch::ToggleSpecial {
                        name: name.to_owned(),
                    })
                    .await?;
                workspace
            }
            (Some(workspace), None) => workspace,
            (None, Some(special)) => special,
            (None, None) => inner.active_workspace.clone(),
        };
        self.show(&mut inner, address, &target).await?;
        self.publish(&inner);
        Ok(())
    }

    /// `scratch.reveal`: shows the scratch terminal `pid` runs in (an
    /// agent's process, when the user jumps to it), opening its project.
    /// Returns false when `pid` is in no scratch.
    pub async fn reveal_scratch(&self, pid: i64) -> Result<bool, RpcError> {
        if self.panel() {
            return self.reveal_panel(pid).await;
        }
        let scratches: Vec<(String, i64)> = {
            let mut inner = self.inner.lock().await;
            self.refresh(&mut inner).await?;
            inner
                .windows
                .iter()
                .filter(|(_, c)| is_scratch(&self.config, c) && c.pid > 1)
                .map(|(a, c)| (a.clone(), c.pid))
                .collect()
        };
        // An agent is the terminal's grandchild or further down (terminal,
        // shell, maybe a wrapper or two): /proc reads, off the executor.
        let proc = self.proc.clone();
        let found = tokio::task::spawn_blocking(move || {
            scratches
                .into_iter()
                .find(|(_, terminal)| proc.descends_within(pid, *terminal, REVEAL_GENERATIONS))
                .map(|(address, _)| address)
        })
        .await
        .map_err(|e| RpcError::internal(format!("cannot read processes: {e}")))?;
        match found {
            Some(address) => {
                self.focus_scratch(&address).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// The project of the scratch that is shown, if one is: `Some(None)` for
    /// the shared one.
    fn shown_scratch(&self, inner: &Inner, projects: &[ProjectRow]) -> Option<Option<i64>> {
        inner.windows.values().find_map(|c| {
            let key = scratch_key(&self.config, c)?;
            (c.workspace.key() != SCRATCH_WORKSPACE).then(|| {
                projects
                    .iter()
                    .find(|p| !key.is_empty() && p.workspace == key)
                    .map(|p| p.id)
            })
        })
    }

    /// Hides every shown scratch. Returns whether there was one.
    async fn hide_shown(&self, inner: &mut Inner) -> Result<bool, RpcError> {
        let shown: Vec<String> = inner
            .windows
            .iter()
            .filter(|(_, c)| is_scratch(&self.config, c) && c.workspace.key() != SCRATCH_WORKSPACE)
            .map(|(a, _)| a.clone())
            .collect();
        for address in &shown {
            self.move_to(inner, address, SCRATCH_WORKSPACE).await?;
        }
        Ok(!shown.is_empty())
    }

    async fn show(&self, inner: &mut Inner, address: &str, target: &str) -> Result<(), RpcError> {
        if inner.windows.get(address).map(|c| c.workspace.key()) != Some(target) {
            self.move_to(inner, address, target).await?;
        }
        self.hypr
            .dispatch(&Dispatch::FocusWindow {
                address: address.to_owned(),
            })
            .await?;
        inner.active_window = Some(address.to_owned());
        Ok(())
    }

    /// Moves a window and records the move, so the state published next
    /// does not wait for Hyprland's event.
    async fn move_to(
        &self,
        inner: &mut Inner,
        address: &str,
        workspace: &str,
    ) -> Result<(), RpcError> {
        self.hypr
            .dispatch(&Dispatch::MoveWindowSilent {
                address: address.to_owned(),
                workspace: workspace.to_owned(),
            })
            .await?;
        if let Some(client) = inner.windows.get_mut(address) {
            client.workspace.address = Some(workspace.to_owned());
            client.workspace.name = workspace.to_owned();
        }
        Ok(())
    }

    /// The special workspace shown on the focused monitor, if any.
    pub(super) async fn focused_special(&self) -> Result<Option<String>, RpcError> {
        let monitors = self.hypr.monitors().await?;
        Ok(monitors
            .iter()
            .find(|m| m.focused)
            .and_then(|m| m.special_workspace.as_ref())
            .map(|ws| ws.key().to_owned())
            .filter(|name| !name.is_empty()))
    }

    /// During a refresh: scratches shown on a workspace that is no longer in
    /// front (the user switched workspace or project, a special workspace
    /// opened over it, or the one it was shown over closed) go back into
    /// hiding. Also forgets launches whose window has mapped.
    pub(super) async fn stray_scratches(
        &self,
        inner: &mut Inner,
    ) -> Result<Vec<Dispatch>, RpcError> {
        let config = &self.config;
        let windows = &inner.windows;
        let proc = &self.proc;
        inner.scratch_launches.retain(|l| {
            l.pending(proc)
                && !windows
                    .values()
                    .any(|c| scratch_key(config, c) == Some(l.key.as_str()))
        });
        if inner.panel_scratch.is_some() {
            let front = match self.focused_special().await? {
                Some(special) => special,
                None => inner.active_workspace.clone(),
            };
            self.stray_panel(inner, &front);
        }
        let shown: Vec<(&String, &hypr::Client)> = inner
            .windows
            .iter()
            .filter(|(_, c)| is_scratch(&self.config, c) && c.workspace.key() != SCRATCH_WORKSPACE)
            .collect();
        if shown.is_empty() {
            return Ok(Vec::new());
        }
        // In front: the special workspace shown on the focused monitor, or
        // else its workspace. A scratch left behind a special workspace
        // opened over it would still hold the keyboard (`stay_focused`).
        let front = match self.focused_special().await? {
            Some(special) => special,
            None => inner.active_workspace.clone(),
        };
        // A project's scratch belongs on its project's workspace: one that
        // mapped after the user switched away (a slow launcher) is hidden,
        // not left in front of another project.
        let config = &self.config;
        Ok(shown
            .into_iter()
            .filter(|(_, c)| {
                let ws = c.workspace.key();
                let key = scratch_key(config, c).unwrap_or("");
                ws != front || (!key.is_empty() && ws != key)
            })
            .map(|(address, _)| Dispatch::MoveWindowSilent {
                address: address.clone(),
                workspace: SCRATCH_WORKSPACE.to_owned(),
            })
            .collect())
    }

    /// The `scratch` part: whether one is shown, whose, and its box in
    /// layout coordinates (what the shell's click-outside layer cuts out).
    pub(super) fn scratch_part(&self, inner: &Inner, projects: &[ProjectRow]) -> Value {
        if self.panel() {
            return self.panel_part(inner, projects);
        }
        let shown = inner
            .windows
            .iter()
            .find(|(_, c)| is_scratch(&self.config, c) && c.workspace.key() != SCRATCH_WORKSPACE);
        match shown {
            Some((address, c)) => {
                let key = scratch_key(&self.config, c).unwrap_or("");
                let project = projects
                    .iter()
                    .find(|p| !key.is_empty() && p.workspace == key)
                    .map(|p| p.id);
                json!({
                    "shown": true,
                    "address": address,
                    "project": project,
                    "workspace": c.workspace.key(),
                    "box": {
                        "x": c.at[0],
                        "y": c.at[1],
                        "width": c.size[0],
                        "height": c.size[1],
                    },
                })
            }
            None => json!({ "shown": false }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_scratch_stays_pending_while_its_process_runs() {
        let root = tempfile::tempdir().unwrap();
        let proc = ProcFs::new(root.path());
        let launch = |pid, age| ScratchLaunch {
            key: "strata".into(),
            pid,
            started: Instant::now() - age,
        };
        std::fs::create_dir_all(root.path().join("77")).unwrap();
        // Recent: pending whether or not its process is seen.
        assert!(launch(76, Duration::from_secs(1)).pending(&proc));
        // Past the launch timeout: only while its process still runs.
        assert!(launch(77, LAUNCH_TIMEOUT * 2).pending(&proc));
        assert!(!launch(76, LAUNCH_TIMEOUT * 2).pending(&proc));
        // And never forever.
        assert!(!launch(77, SLOW_LAUNCH_TIMEOUT * 2).pending(&proc));
    }
}
