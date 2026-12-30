//! Projects on AeroSpace: each on the workspace of its name, one per
//! monitor, and Home on the numbered workspaces. `space` has the workspaces
//! of no project.
//!
//! The rows are every desktop's (`strata_base::store::projects`), and so are
//! the methods and their answers (docs/protocol.md). What differs from
//! Hyprland: a closed project's windows stay on its workspace, which nothing
//! shows, and terminals are not restored.

mod space;

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::json;
use strata_agents::host::TerminalOpener;
use strata_agents::{model, title};
use strata_base::rpc::Registry;
use strata_base::spawn::Spawner;
use strata_base::state::StateHub;
use strata_base::store::projects::{self as store, ProjectRow};
use strata_base::store::Store;
use strata_ipc::{ProjectInfo, RpcError, WindowInfo};

use crate::config::Space;
use crate::wm::{Snapshot, WindowManager};

/// How many projects each monitor remembers having shown.
const HISTORY: usize = 16;

#[derive(Debug, Serialize)]
pub struct OpenResult {
    pub project: ProjectInfo,
    /// Hidden windows brought back.
    pub shown: usize,
    /// Terminals started.
    pub launched: usize,
    /// Always false until there is an agent window to ask for.
    pub agents: bool,
}

#[derive(Default)]
struct Inner {
    snapshot: Snapshot,
    /// Why AeroSpace could not be read, if it could not. The snapshot is
    /// then the last one read.
    error: Option<String>,
    /// The projects each monitor showed, the latest last.
    history: HashMap<u32, Vec<i64>>,
    /// The numbered workspace each monitor showed last.
    home: HashMap<u32, String>,
}

pub struct ProjectService {
    store: Store,
    hub: Arc<StateHub>,
    wm: Box<dyn WindowManager>,
    spawner: Arc<dyn Spawner>,
    terminal: Vec<String>,
    spaces: HashMap<String, Space>,
    inner: Mutex<Inner>,
}

fn db_err(err: impl std::fmt::Display) -> RpcError {
    RpcError::internal(format!("database: {err}"))
}

impl ProjectService {
    /// `home` is the Home project's directory.
    pub fn new(
        store: Store,
        hub: Arc<StateHub>,
        wm: Box<dyn WindowManager>,
        spawner: Arc<dyn Spawner>,
        terminal: Vec<String>,
        spaces: HashMap<String, Space>,
        home: &Path,
    ) -> Result<Arc<Self>, String> {
        let home = home.to_str().ok_or("the home directory is not UTF-8")?;
        store::ensure_home(&store.conn(), home).map_err(|e| format!("cannot set up Home: {e}"))?;
        store::reconcile_colors(&store.conn()).map_err(|e| format!("project colours: {e}"))?;
        Ok(Arc::new(Self {
            store,
            hub,
            wm,
            spawner,
            terminal,
            spaces,
            inner: Mutex::new(Inner::default()),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn rows(&self) -> Result<Vec<ProjectRow>, RpcError> {
        store::list(&self.store.conn()).map_err(db_err)
    }

    /// Reads AeroSpace again and publishes what it says. That it could not be
    /// read is state too: projects still list.
    pub fn refresh(&self) {
        let mut inner = self.lock();
        if let Err(err) = self.read(&mut inner) {
            if inner.error.as_ref() != Some(&err.message) {
                tracing::warn!("{}", err.message);
            }
            inner.error = Some(err.message);
        }
        self.publish(&inner);
    }

    fn read(&self, inner: &mut Inner) -> Result<(), RpcError> {
        inner.snapshot = self.wm.snapshot()?;
        inner.error = None;
        // What shows for good is there the next time, which is before the
        // next move at the latest.
        if self.wm.settling() {
            return Ok(());
        }
        let rows = self.rows()?;
        for ws in inner.snapshot.workspaces.iter().filter(|w| w.visible) {
            if store::is_numbered(&ws.name) {
                inner.home.insert(ws.monitor, ws.name.clone());
            }
            let Some(project) = rows.iter().find(|p| p.owns(&ws.name)) else {
                continue;
            };
            let history = inner.history.entry(ws.monitor).or_default();
            if history.last() != Some(&project.id) {
                history.retain(|id| *id != project.id);
                history.push(project.id);
                if history.len() > HISTORY {
                    history.remove(0);
                }
            }
        }
        Ok(())
    }

    fn infos(&self, inner: &Inner) -> Result<Vec<ProjectInfo>, RpcError> {
        let s = &inner.snapshot;
        // The focused monitor first: Home can be on every one.
        let mut shown: Vec<_> = s.workspaces.iter().filter(|w| w.visible).collect();
        shown.sort_by_key(|w| !w.focused);
        Ok(self
            .rows()?
            .into_iter()
            .map(|p| {
                let windows = s.windows.iter().filter(|w| p.owns(&w.workspace)).count();
                ProjectInfo {
                    // Home is never closed; it shows while it has windows.
                    open: if p.is_home() { windows > 0 } else { p.is_open },
                    active: s.focused().is_some_and(|w| p.owns(&w.name)),
                    monitor: shown
                        .iter()
                        .find(|w| p.owns(&w.name))
                        .and_then(|w| s.monitor_name(w.monitor))
                        .map(str::to_owned),
                    windows,
                    terminals: 0,
                    home: p.is_home(),
                    id: p.id,
                    name: p.name,
                    path: p.path,
                    workspace: p.workspace,
                    last_opened_at: p.last_opened_at,
                    color: p.color,
                    default_permission_mode: p.default_permission_mode,
                    default_model: p.default_model,
                    first_open: p.first_open,
                    approve_pull_request: p.approve_pull_request,
                    approve_code_review: p.approve_code_review,
                }
            })
            .collect())
    }

    fn info(&self, inner: &Inner, id: i64) -> Result<ProjectInfo, RpcError> {
        self.infos(inner)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| RpcError::internal("project vanished"))
    }

    fn publish(&self, inner: &Inner) {
        let rows = match self.rows() {
            Ok(rows) => rows,
            Err(err) => return tracing::warn!("cannot read projects: {}", err.message),
        };
        let infos = match self.infos(inner) {
            Ok(infos) => infos,
            Err(err) => return tracing::warn!("cannot read projects: {}", err.message),
        };
        let s = &inner.snapshot;
        self.hub.set(
            "aerospace",
            json!({
                "connected": inner.error.is_none(),
                "error": inner.error,
                "activeWorkspace": s.focused().map(|w| &w.name),
                "activeProject": infos.iter().find(|p| p.active).map(|p| p.id),
                "monitors": s.monitors.iter().map(|m| {
                    let shown = s.shown_on(m.id);
                    json!({
                        "id": m.id,
                        "name": m.name,
                        "workspace": shown.map(|w| &w.name),
                        "focused": shown.is_some_and(|w| w.focused),
                        "project": shown
                            .and_then(|w| rows.iter().find(|p| p.owns(&w.name)))
                            .map(|p| p.id),
                    })
                }).collect::<Vec<_>>(),
            }),
        );
        self.hub
            .set("projects", serde_json::to_value(infos).unwrap_or_default());
    }

    /// `key` is an id, path, workspace or name; without one, the project on
    /// the focused workspace.
    fn resolve(&self, inner: &Inner, key: Option<&str>) -> Result<ProjectRow, RpcError> {
        let Some(key) = key else {
            let focused = inner.snapshot.focused();
            return self
                .rows()?
                .into_iter()
                .find(|p| focused.is_some_and(|w| p.owns(&w.name)))
                .ok_or_else(|| RpcError::not_found("the focused workspace is not a project's"));
        };
        let conn = self.store.conn();
        let by_id = match key.parse::<i64>() {
            Ok(id) => store::get(&conn, id).map_err(db_err)?,
            Err(_) => None,
        };
        match by_id {
            Some(project) => Ok(project),
            None => store::find(&conn, key)
                .map_err(db_err)?
                .ok_or_else(|| RpcError::not_found(format!("no project {key}"))),
        }
    }

    /// The numbered workspace Home takes on `monitor`: the one there now,
    /// else the last one there, else the first that AeroSpace has there. If
    /// it has none there, a number nothing uses.
    fn home_on(inner: &Inner, monitor: u32) -> String {
        let s = &inner.snapshot;
        let here = |name: &str| {
            s.workspaces
                .iter()
                .any(|w| w.name == name && w.monitor == monitor)
        };
        if let Some(shown) = s.shown_on(monitor).filter(|w| store::is_numbered(&w.name)) {
            return shown.name.clone();
        }
        if let Some(last) = inner.home.get(&monitor).filter(|name| here(name)) {
            return last.clone();
        }
        let numbers = |only_here: bool| {
            s.workspaces
                .iter()
                .filter(move |w| !only_here || w.monitor == monitor)
                .filter_map(|w| w.name.parse::<u32>().ok())
                .filter(|n| *n > 0)
                .collect::<Vec<_>>()
        };
        let used = numbers(false);
        numbers(true)
            .into_iter()
            .min()
            .or_else(|| (1..).find(|n| !used.contains(n)))
            .unwrap_or(1)
            .to_string()
    }

    /// A project's workspace. Home's is the focused monitor's.
    fn workspace_here(inner: &Inner, project: &ProjectRow) -> Result<String, RpcError> {
        if !project.is_home() {
            return Ok(project.workspace.clone());
        }
        let focused = inner
            .snapshot
            .focused()
            .ok_or_else(|| RpcError::internal("no monitor has focus"))?;
        Ok(Self::home_on(inner, focused.monitor))
    }

    /// Shows a project on the focused monitor. One on another monitor is
    /// focused there, never pulled across.
    fn show(&self, inner: &Inner, project: &ProjectRow) -> Result<(), RpcError> {
        self.show_workspace(inner, &Self::workspace_here(inner, project)?)
    }

    fn show_workspace(&self, inner: &Inner, workspace: &str) -> Result<(), RpcError> {
        if inner.snapshot.monitor_showing(workspace).is_some() {
            self.wm.focus(workspace)
        } else {
            self.wm.summon(workspace)
        }
    }

    /// Opens the project containing `path`, with a terminal if it has no
    /// window and `terminal` is set.
    pub fn open_path(&self, path: &Path, terminal: bool) -> Result<OpenResult, RpcError> {
        let root = store::project_root(path)?;
        let text = root
            .to_str()
            .ok_or_else(|| RpcError::invalid_params("the path is not UTF-8"))?;
        let name = root.file_name().and_then(|n| n.to_str()).unwrap_or(text);
        let project = store::upsert(&self.store.conn(), text, name).map_err(db_err)?;
        self.open(project, terminal)
    }

    pub fn open_key(&self, key: &str, terminal: bool) -> Result<OpenResult, RpcError> {
        let project = self.resolve(&self.lock(), Some(key))?;
        self.open(project, terminal)
    }

    /// Goes to `monitor` first, so that a project shows there. One on show
    /// elsewhere stays where it is.
    pub fn open_on(
        &self,
        monitor: &str,
        key: &str,
        terminal: bool,
    ) -> Result<OpenResult, RpcError> {
        let project = {
            let mut inner = self.lock();
            self.read(&mut inner)?;
            let project = self.resolve(&inner, Some(key))?;
            let s = &inner.snapshot;
            let there = s
                .monitors
                .iter()
                .find(|m| m.name == monitor)
                .and_then(|m| s.shown_on(m.id))
                .ok_or_else(|| RpcError::not_found(format!("no monitor {monitor}")))?;
            // Home has a workspace on every monitor.
            let stays = !project.is_home() && s.monitor_showing(&project.workspace).is_some();
            if !there.focused && !stays {
                self.wm.focus(&there.name)?;
            }
            project
        };
        self.open(project, terminal)
    }

    fn open(&self, project: ProjectRow, terminal: bool) -> Result<OpenResult, RpcError> {
        let mut inner = self.lock();
        self.read(&mut inner)?;
        self.show(&inner, &project)?;
        let windows = inner
            .snapshot
            .windows
            .iter()
            .filter(|w| project.owns(&w.workspace))
            .count();
        let mut launched = 0;
        if !project.is_home() {
            store::set_open(&self.store.conn(), project.id, true).map_err(db_err)?;
            if windows == 0 && terminal {
                self.open_terminal(Path::new(&project.path), &[])?;
                launched = 1;
            }
        }
        self.read(&mut inner)?;
        self.publish(&inner);
        Ok(OpenResult {
            project: self.info(&inner, project.id)?,
            shown: if project.is_open || project.is_home() {
                0
            } else {
                windows
            },
            launched,
            agents: false,
        })
    }

    /// Opens a terminal in the directory of the project that has the focus,
    /// else in Home's.
    pub fn open_terminal_here(&self) -> Result<(), RpcError> {
        let project = {
            let mut inner = self.lock();
            // Also without AeroSpace: in the last project known.
            let _ = self.read(&mut inner);
            self.resolve(&inner, None).ok()
        };
        let there = project.filter(|p| Path::new(&p.path).is_dir());
        let project = match there {
            Some(project) => project,
            None => self
                .rows()?
                .into_iter()
                .find(ProjectRow::is_home)
                .ok_or_else(|| RpcError::internal("there is no Home"))?,
        };
        self.open_terminal(Path::new(&project.path), &[])
    }

    /// Opens a terminal in `dir`, running `command` if there is one.
    fn open_terminal(&self, dir: &Path, command: &[String]) -> Result<(), RpcError> {
        let text = dir.to_string_lossy();
        let mut argv: Vec<String> = self
            .terminal
            .iter()
            .map(|a| a.replace("{dir}", &text))
            .collect();
        if !command.is_empty() {
            argv.push("-e".into());
            // A terminal runs a program with the PATH apps have, which lacks
            // whatever the user's shell adds.
            argv.extend(["/bin/zsh", "-lc", "exec \"$0\" \"$@\""].map(String::from));
            argv.extend_from_slice(command);
        }
        self.spawner
            .spawn(&argv, dir)
            .map(drop)
            .map_err(|e| RpcError::internal(format!("cannot open a terminal: {e}")))
    }

    /// Hides a project. Its windows stay on its workspace. A monitor that
    /// showed it goes to the project it showed before, else the most recently
    /// opened one not on show, else Home. Focus stays where it was.
    pub fn close(&self, key: Option<&str>) -> Result<ProjectInfo, RpcError> {
        let mut inner = self.lock();
        self.read(&mut inner)?;
        let project = self.resolve(&inner, key)?;
        if project.is_home() {
            return Err(RpcError::invalid_params("Home cannot be closed"));
        }
        if let Some(monitor) = inner.snapshot.monitor_showing(&project.workspace) {
            let focused = inner.snapshot.focused().cloned();
            let next = self
                .before(&inner, monitor, project.id, true)?
                .map_or_else(|| Self::home_on(&inner, monitor), |p| p.workspace);
            // Only the focused monitor can be given a workspace, so go there
            // and come back.
            let elsewhere = focused.filter(|w| w.monitor != monitor);
            if elsewhere.is_some() {
                self.wm.focus(&project.workspace)?;
            }
            let summoned = self.wm.summon(&next);
            if let Some(back) = elsewhere {
                self.wm.focus(&back.name)?;
            }
            summoned?;
        }
        store::set_open(&self.store.conn(), project.id, false).map_err(db_err)?;
        self.read(&mut inner)?;
        self.publish(&inner);
        self.info(&inner, project.id)
    }

    /// The open project `monitor` showed before `current`, not on show
    /// anywhere. With `any`, else the most recently opened such project.
    fn before(
        &self,
        inner: &Inner,
        monitor: u32,
        current: i64,
        any: bool,
    ) -> Result<Option<ProjectRow>, RpcError> {
        let rows: Vec<_> = self
            .rows()?
            .into_iter()
            .filter(|p| {
                p.is_open
                    && p.id != current
                    && inner.snapshot.monitor_showing(&p.workspace).is_none()
            })
            .collect();
        let history = inner.history.get(&monitor);
        let last = history
            .into_iter()
            .flatten()
            .rev()
            .find_map(|id| rows.iter().find(|p| p.id == *id));
        Ok(last.or(rows.first().filter(|_| any)).cloned())
    }

    /// The project the focused monitor showed before, Home included. From a
    /// space there always is one: Home, if no other is known.
    fn previous_here(&self, inner: &Inner) -> Result<Option<ProjectRow>, RpcError> {
        let Some(focused) = inner.snapshot.focused() else {
            return Ok(None);
        };
        let rows = self.rows()?;
        let current = rows.iter().find(|p| p.owns(&focused.name)).map(|p| p.id);
        let history = inner.history.get(&focused.monitor);
        let last = history
            .into_iter()
            .flatten()
            .rev()
            .filter(|id| Some(**id) != current)
            .find_map(|id| {
                rows.iter().find(|p| {
                    p.id == *id
                        && (p.is_home()
                            || p.is_open && inner.snapshot.monitor_showing(&p.workspace).is_none())
                })
            });
        let home = || {
            rows.iter()
                .find(|p| p.is_home() && space::is_space(&focused.name))
        };
        Ok(last.or_else(home).cloned())
    }

    /// Goes back to the project the focused monitor showed before. `None`
    /// when there is none.
    pub fn previous(&self) -> Result<Option<OpenResult>, RpcError> {
        let project = {
            let mut inner = self.lock();
            self.read(&mut inner)?;
            self.previous_here(&inner)?
        };
        project.map(|p| self.open(p, false)).transpose()
    }

    /// Sends a window (the focused one by default) to the project
    /// [`Self::previous`] goes to, and follows it. False when there is none.
    pub fn window_to_previous(&self, address: Option<&str>) -> Result<bool, RpcError> {
        let (id, project) = {
            let mut inner = self.lock();
            self.read(&mut inner)?;
            let s = &inner.snapshot;
            let id = match address {
                Some(address) => s
                    .windows
                    .iter()
                    .find(|w| w.id.to_string() == address)
                    .map(|w| w.id)
                    .ok_or_else(|| RpcError::not_found(format!("no window {address}")))?,
                None => s
                    .focused_window
                    .ok_or_else(|| RpcError::not_found("no window is focused"))?,
            };
            let Some(project) = self.previous_here(&inner)? else {
                return Ok(false);
            };
            self.wm
                .send_window(id, &Self::workspace_here(&inner, &project)?)?;
            (id, project)
        };
        self.open(project, false)?;
        self.wm.focus_window(id)?;
        self.refresh();
        Ok(true)
    }

    /// Moves a window to a project's workspace, without following it. False
    /// when it is there already.
    pub fn window_to_project(&self, address: &str, key: &str) -> Result<bool, RpcError> {
        let mut inner = self.lock();
        self.read(&mut inner)?;
        let project = self.resolve(&inner, Some(key))?;
        let window = inner
            .snapshot
            .windows
            .iter()
            .find(|w| w.id.to_string() == address)
            .ok_or_else(|| RpcError::not_found(format!("no window {address}")))?;
        if project.owns(&window.workspace) {
            return Ok(false);
        }
        let workspace = Self::workspace_here(&inner, &project)?;
        self.wm.send_window(window.id, &workspace)?;
        self.read(&mut inner)?;
        self.publish(&inner);
        Ok(true)
    }

    /// Gives a project a new display name. Only the name changes. The rules
    /// are strata-core's: names are how projects are looked up.
    pub fn rename(&self, key: &str, name: &str) -> Result<ProjectInfo, RpcError> {
        let inner = self.lock();
        let project = self.resolve(&inner, Some(key))?;
        if project.is_home() {
            return Err(RpcError::invalid_params("Home cannot be renamed"));
        }
        let name =
            title::clean(name).ok_or_else(|| RpcError::invalid_params("the name is empty"))?;
        if name.parse::<i64>().is_ok() {
            return Err(RpcError::invalid_params(
                "a project's name cannot be a number (it would read as an id)",
            ));
        }
        if self.rows()?.iter().any(|p| {
            p.id != project.id && (p.name == name || p.workspace == name || p.path == name)
        }) {
            return Err(RpcError::invalid_params(format!(
                "another project is already called {name}"
            )));
        }
        store::rename(&self.store.conn(), project.id, &name).map_err(db_err)?;
        self.publish(&inner);
        self.info(&inner, project.id)
    }

    /// Deletes a closed project with no windows from strata. Nothing on disk
    /// is touched. Returns the project as it was.
    pub fn forget(&self, key: &str) -> Result<ProjectInfo, RpcError> {
        let mut inner = self.lock();
        self.read(&mut inner)?;
        let project = self.resolve(&inner, Some(key))?;
        let info = self.info(&inner, project.id)?;
        let refused = if info.home {
            Some("Home cannot be forgotten".to_owned())
        } else if info.open {
            Some(format!("{} is open: close it first", info.name))
        } else if info.windows > 0 {
            Some(format!(
                "{} still has {} window(s): close or move them first",
                info.name, info.windows
            ))
        } else {
            None
        };
        if let Some(reason) = refused {
            return Err(RpcError::invalid_params(reason));
        }
        store::forget(&self.store.conn(), project.id).map_err(db_err)?;
        self.publish(&inner);
        Ok(info)
    }

    pub fn set_default_mode(&self, key: &str, mode: Option<&str>) -> Result<ProjectInfo, RpcError> {
        let mode = model::check_default_mode(mode)?;
        let inner = self.lock();
        let project = self.resolve(&inner, Some(key))?;
        store::set_default_mode(&self.store.conn(), project.id, mode).map_err(db_err)?;
        self.publish(&inner);
        self.info(&inner, project.id)
    }

    pub fn set_default_model(
        &self,
        key: &str,
        model: Option<&str>,
    ) -> Result<ProjectInfo, RpcError> {
        let model = model::check_default_model(model)?;
        let inner = self.lock();
        let project = self.resolve(&inner, Some(key))?;
        store::set_default_model(&self.store.conn(), project.id, model.as_deref())
            .map_err(db_err)?;
        self.publish(&inner);
        self.info(&inner, project.id)
    }

    pub fn list(&self) -> Result<Vec<ProjectInfo>, RpcError> {
        self.infos(&self.lock())
    }

    pub fn windows(&self) -> Result<Vec<WindowInfo>, RpcError> {
        let mut inner = self.lock();
        self.read(&mut inner)?;
        let rows = self.rows()?;
        Ok(inner
            .snapshot
            .windows
            .iter()
            .map(|w| WindowInfo {
                address: w.id.to_string(),
                class: w.app.clone(),
                title: w.title.clone(),
                workspace: w.workspace.clone(),
                pid: w.pid,
                project: rows.iter().find(|p| p.owns(&w.workspace)).map(|p| p.id),
            })
            .collect())
    }

    /// Focuses a window, first opening its project if that is closed.
    pub fn focus_window(&self, address: &str) -> Result<(), RpcError> {
        let (id, closed) = {
            let mut inner = self.lock();
            self.read(&mut inner)?;
            let window = inner
                .snapshot
                .windows
                .iter()
                .find(|w| w.id.to_string() == address)
                .ok_or_else(|| RpcError::not_found(format!("no window {address}")))?;
            let closed = self
                .rows()?
                .into_iter()
                .find(|p| !p.is_home() && !p.is_open && p.owns(&window.workspace));
            (window.id, closed)
        };
        if let Some(project) = closed {
            self.open(project, false)?;
        }
        self.wm.focus_window(id)?;
        self.refresh();
        Ok(())
    }
}

/// Opens a hand-off's terminal, on its project's workspace.
pub struct HandOffTerminals(pub Arc<ProjectService>);

impl TerminalOpener for HandOffTerminals {
    fn open(
        &self,
        project: Option<i64>,
        cwd: PathBuf,
        command: Vec<String>,
    ) -> Pin<Box<dyn Future<Output = Result<(), RpcError>> + Send>> {
        let projects = self.0.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                if let Some(id) = project {
                    projects.open_key(&id.to_string(), false)?;
                }
                projects.open_terminal(&cwd, &command)
            })
            .await
            .map_err(|e| RpcError::internal(e.to_string()))?
        })
    }
}

/// A project by id, or by path, workspace name or display name.
#[derive(Deserialize)]
#[serde(untagged)]
enum Key {
    Id(i64),
    Name(String),
}

impl Key {
    fn text(self) -> String {
        match self {
            Self::Id(id) => id.to_string(),
            Self::Name(name) => name,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenParams {
    path: Option<PathBuf>,
    project: Option<Key>,
    /// Where to show `project`, instead of the focused monitor.
    monitor: Option<String>,
    #[serde(default = "yes")]
    terminal: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseParams {
    project: Option<Key>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForgetParams {
    project: Key,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameParams {
    project: Key,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModeParams {
    project: Key,
    mode: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelParams {
    project: Key,
    model: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FocusParams {
    address: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpaceParams {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowParams {
    address: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendParams {
    address: String,
    project: Key,
}

/// Registers a method whose work blocks (AeroSpace, the database), off the
/// async thread.
fn method<P, R>(
    registry: &mut Registry,
    service: &Arc<ProjectService>,
    name: &str,
    run: fn(&Arc<ProjectService>, P) -> Result<R, RpcError>,
) where
    P: serde::de::DeserializeOwned + Send + 'static,
    R: Serialize + Send + 'static,
{
    let service = service.clone();
    registry.register(name, move |params: P| {
        let service = service.clone();
        async move {
            tokio::task::spawn_blocking(move || run(&service, params))
                .await
                .map_err(|e| RpcError::internal(e.to_string()))?
        }
    });
}

pub fn register(registry: &mut Registry, s: &Arc<ProjectService>) {
    method(registry, s, "project.open", |s, p: OpenParams| {
        if let Some(monitor) = p.monitor {
            return match (p.path, p.project) {
                (None, Some(key)) => s.open_on(&monitor, &key.text(), p.terminal),
                _ => Err(RpcError::invalid_params("monitor needs a project")),
            };
        }
        match (p.path, p.project) {
            (Some(path), None) if path.is_absolute() => s.open_path(&path, p.terminal),
            (Some(_), None) => Err(RpcError::invalid_params(
                "path must be absolute (the daemon has no working directory of yours)",
            )),
            (None, Some(key)) => s.open_key(&key.text(), p.terminal),
            _ => Err(RpcError::invalid_params(
                "give exactly one of path and project",
            )),
        }
    });
    method(registry, s, "project.close", |s, p: CloseParams| {
        s.close(p.project.map(Key::text).as_deref())
    });
    method(registry, s, "project.previous", |s, _: NoParams| {
        s.previous()
    });
    method(registry, s, "project.list", |s, _: NoParams| s.list());
    method(registry, s, "project.rename", |s, p: RenameParams| {
        s.rename(&p.project.text(), &p.name)
    });
    method(registry, s, "project.forget", |s, p: ForgetParams| {
        s.forget(&p.project.text())
    });
    method(registry, s, "project.defaultMode", |s, p: ModeParams| {
        s.set_default_mode(&p.project.text(), p.mode.as_deref())
    });
    method(registry, s, "project.defaultModel", |s, p: ModelParams| {
        s.set_default_model(&p.project.text(), p.model.as_deref())
    });
    method(registry, s, "window.list", |s, _: NoParams| s.windows());
    method(registry, s, "window.focus", |s, p: FocusParams| {
        s.focus_window(&p.address)
    });
    method(registry, s, "window.toPrevious", |s, p: WindowParams| {
        s.window_to_previous(p.address.as_deref())
            .map(|moved| json!({ "moved": moved }))
    });
    method(registry, s, "window.toProject", |s, p: SendParams| {
        s.window_to_project(&p.address, &p.project.text())
            .map(|moved| json!({ "moved": moved }))
    });
    method(registry, s, "space.toggle", |s, p: SpaceParams| {
        s.press_space(&p.name)
            .map(|shown| json!({ "shown": shown }))
    });
    method(registry, s, "terminal.open", |s, _: NoParams| {
        s.open_terminal_here()
    });
    // For AeroSpace's callbacks: something changed, read it again.
    method(registry, s, "wm.changed", |s, _: NoParams| {
        s.refresh();
        Ok(())
    });
}

#[cfg(test)]
mod tests;
