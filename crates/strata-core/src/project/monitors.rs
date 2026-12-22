//! More than one monitor (#240): each shows its own project.
//!
//! - Hyprland already puts each workspace on a monitor, and a project is a
//!   workspace, so which project a monitor shows is read from Hyprland
//!   (`j/monitors`, `j/workspaces`) on every refresh, not kept here.
//! - What Hyprland forgets is where a project *belongs*: when a monitor is
//!   unplugged it moves the monitor's workspaces to another one and never
//!   moves them back. So each project remembers its monitor (the `monitor`
//!   column), by [`Screen::key`]: set when the project is opened on a
//!   monitor or moved to one, and kept while that monitor is away. When the
//!   monitor returns, its projects are moved back to it, and it shows again
//!   the project it showed when it went.
//! - Home owns every numbered workspace, and each monitor starts on one, so
//!   Home can be on every monitor. When a monitor goes, the windows on its
//!   numbered workspaces join the remaining monitor's Home workspace instead
//!   of leaving it with two (they stay there when it returns).
//! - Each monitor keeps its own history of the projects it showed, for
//!   `project.previous` (`Mod+Tab`) and for what a monitor shows after its
//!   project is moved or closed.

use std::collections::HashSet;

use serde_json::{json, Value};
use strata_ipc::{ProjectInfo, RpcError};

use super::store::{self, ProjectRow};
use super::{db_err, Inner, OpenResult, ProjectService};
use crate::hypr::{self, Dispatch};

/// How many projects a monitor's history holds.
const HISTORY: usize = 16;

/// A monitor as strata tracks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Screen {
    pub id: i64,
    /// The connector, `DP-2`: what dispatchers select it by.
    pub name: String,
    /// What the project remembers it by: make, model and serial, or the
    /// connector name when those are empty or another attached monitor has
    /// the same ones (two identical panels without serials).
    pub key: String,
    pub focused: bool,
    /// The (regular) workspace it shows.
    pub workspace: String,
}

/// The screens, in Hyprland's id order (which "the other monitor" follows).
pub(super) fn screens(monitors: &[hypr::Monitor]) -> Vec<Screen> {
    let descriptions: Vec<String> = monitors.iter().map(hypr::Monitor::description).collect();
    let mut out: Vec<Screen> = monitors
        .iter()
        .zip(&descriptions)
        .map(|(m, d)| {
            let shared = descriptions.iter().filter(|o| *o == d).count() > 1;
            Screen {
                id: m.id,
                name: m.name.clone(),
                key: if d.is_empty() || shared {
                    m.name.clone()
                } else {
                    d.clone()
                },
                focused: m.focused,
                workspace: m.active_workspace().to_owned(),
            }
        })
        .collect();
    out.sort_by_key(|s| s.id);
    out
}

/// The monitor after `name`, wrapping; None with a single monitor.
pub(super) fn next_screen<'a>(screens: &'a [Screen], name: &str) -> Option<&'a Screen> {
    if screens.len() < 2 {
        return None;
    }
    let i = screens.iter().position(|s| s.name == name).unwrap_or(0);
    screens.get((i + 1) % screens.len())
}

pub(super) fn focused_screen(inner: &Inner) -> Option<&Screen> {
    inner
        .screens
        .iter()
        .find(|s| s.focused)
        .or(inner.screens.first())
}

fn screen_by_name<'a>(inner: &'a Inner, name: &str) -> Option<&'a Screen> {
    inner.screens.iter().find(|s| s.name == name)
}

/// Whether workspace `ws` is on monitor `monitor`. A workspace that does
/// not exist yet would be created on the focused one.
fn on_monitor(inner: &Inner, ws: &str, monitor: &str) -> bool {
    match inner.ws_monitor.get(ws) {
        Some(m) => m == monitor,
        None => focused_screen(inner).is_some_and(|s| s.name == monitor),
    }
}

fn has_windows(inner: &Inner, ws: &str) -> bool {
    inner.windows.values().any(|c| c.workspace.key() == ws)
}

/// Home's workspace on `monitor`, if it has one: the numbered one it shows,
/// else the numbered one focused last there that still has windows, else
/// any numbered one there with windows (lowest first), else the one focused
/// last there, else any numbered one there. Never one in `exclude`.
fn home_on(inner: &Inner, monitor: &str, exclude: &[String]) -> Option<String> {
    let ok = |ws: &str| store::is_numbered(ws) && !exclude.iter().any(|e| e == ws);
    if let Some(screen) = screen_by_name(inner, monitor) {
        if ok(&screen.workspace) {
            return Some(screen.workspace.clone());
        }
    }
    let recent = || {
        inner
            .home_recent
            .iter()
            .filter(|ws| ok(ws) && on_monitor(inner, ws, monitor))
    };
    if let Some(ws) = recent().find(|ws| has_windows(inner, ws)) {
        return Some(ws.clone());
    }
    let mut numbered: Vec<&String> = inner
        .ws_monitor
        .iter()
        .filter(|(ws, m)| *m == monitor && ok(ws))
        .map(|(ws, _)| ws)
        .collect();
    numbered.sort_by_key(|ws| ws.parse::<u32>().unwrap_or(u32::MAX));
    if let Some(ws) = numbered.iter().find(|ws| has_windows(inner, ws)) {
        return Some((*ws).clone());
    }
    recent()
        .next()
        .cloned()
        .or_else(|| numbered.first().map(|ws| (*ws).clone()))
}

/// Where opening Home on `monitor` goes: its Home workspace there, else
/// the lowest numbered workspace that exists nowhere (created where focus
/// is).
pub(super) fn home_target(inner: &Inner, monitor: &str) -> String {
    home_on(inner, monitor, &[]).unwrap_or_else(|| {
        (1..)
            .map(|n: u32| n.to_string())
            .find(|ws| !inner.ws_monitor.contains_key(ws))
            .unwrap_or_else(|| store::HOME_WORKSPACE.to_owned())
    })
}

/// Home's workspace on the focused monitor.
pub(super) fn focused_home_target(inner: &Inner) -> String {
    match focused_screen(inner) {
        Some(s) => home_target(inner, &s.name.clone()),
        None => store::HOME_WORKSPACE.to_owned(),
    }
}

/// The project a workspace shows (Home for a numbered one).
fn project_on<'a>(projects: &'a [ProjectRow], ws: &str) -> Option<&'a ProjectRow> {
    projects.iter().find(|p| p.owns(ws))
}

/// The monitor a project is shown on, the focused one first.
pub(super) fn shown_on(inner: &Inner, project: &ProjectRow) -> Option<String> {
    let mut screens: Vec<&Screen> = inner.screens.iter().collect();
    screens.sort_by_key(|s| !s.focused);
    screens
        .into_iter()
        .find(|s| project.owns(&s.workspace))
        .map(|s| s.name.clone())
}

/// The `monitors` list of the `hyprland` part.
pub(super) fn monitors_part(inner: &Inner, projects: &[ProjectRow]) -> Value {
    Value::Array(
        inner
            .screens
            .iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "description": s.key,
                    "focused": s.focused,
                    "workspace": s.workspace,
                    "project": project_on(projects, &s.workspace).map(|p| p.id),
                })
            })
            .collect(),
    )
}

/// The project monitor `screen` showed before the one it shows now that
/// can still be shown there: Home, or an open project on that monitor (or
/// whose workspace is gone, so would be made there). Never one in `skip`.
fn previous_on<'a>(
    inner: &Inner,
    projects: &'a [ProjectRow],
    screen: &Screen,
    skip: &[i64],
) -> Option<&'a ProjectRow> {
    let current = project_on(projects, &screen.workspace).map(|p| p.id);
    inner
        .history
        .get(&screen.key)?
        .iter()
        .filter(|id| Some(**id) != current && !skip.contains(id))
        .filter_map(|id| projects.iter().find(|p| p.id == *id))
        .find(|p| {
            p.is_home()
                || (p.is_open
                    && inner
                        .ws_monitor
                        .get(&p.workspace)
                        .is_none_or(|m| *m == screen.name))
        })
}

/// The workspace that shows project `p` on monitor `monitor`.
fn workspace_for(inner: &Inner, p: &ProjectRow, monitor: &str) -> String {
    if p.is_home() {
        home_target(inner, monitor)
    } else {
        p.workspace.clone()
    }
}

impl ProjectService {
    /// Re-reads the monitors and where each workspace is.
    pub(super) async fn read_screens(&self, inner: &mut Inner) -> Result<(), RpcError> {
        let monitors = self.hypr.monitors().await?;
        let workspaces = self.hypr.workspaces().await?;
        inner.screens = screens(&monitors);
        inner.ws_monitor = workspaces
            .into_iter()
            .map(|w| (w.workspace.key().to_owned(), w.monitor))
            .collect();
        if let Some(s) = focused_screen(inner) {
            inner.active_workspace = s.workspace.clone();
        }
        Ok(())
    }

    /// Focuses `ws` unless it is focused already: with
    /// `binds:workspace_back_and_forth`, focusing the focused workspace
    /// would switch away from it.
    async fn show_workspace(&self, inner: &mut Inner, ws: &str) -> Result<(), RpcError> {
        self.read_screens(inner).await?;
        if inner.active_workspace != ws {
            self.hypr
                .dispatch(&Dispatch::FocusWorkspace {
                    workspace: ws.to_owned(),
                })
                .await?;
            self.read_screens(inner).await?;
        }
        Ok(())
    }

    /// Part of every refresh, after the windows are read: keeps each
    /// monitor's history, merges the Home workspaces of a monitor that went
    /// away, records which monitor projects belong to, and moves projects
    /// back to a monitor that returned. `before` is the previous refresh's
    /// screens, None on the first one since Hyprland (re)connected (which
    /// moves nothing). Returns whether it dispatched anything (the caller
    /// then reads the screens again).
    pub(super) async fn reconcile_monitors(
        &self,
        inner: &mut Inner,
        before: Option<Vec<Screen>>,
        projects: &[ProjectRow],
    ) -> Result<bool, RpcError> {
        let now: HashSet<String> = inner.screens.iter().map(|s| s.key.clone()).collect();
        let mut added: Vec<String> = Vec::new();
        if let Some(before) = &before {
            for s in before {
                if !now.contains(&s.key) {
                    inner
                        .shown_at_removal
                        .insert(s.key.clone(), s.workspace.clone());
                }
            }
            let had: HashSet<&String> = before.iter().map(|s| &s.key).collect();
            added = inner
                .screens
                .iter()
                .filter(|s| !had.contains(&s.key))
                .map(|s| s.key.clone())
                .collect();
        }
        self.record_history(inner, projects);
        let key_of = |inner: &Inner, ws: &str| -> Option<String> {
            let name = inner.ws_monitor.get(ws)?;
            screen_by_name(inner, name).map(|s| s.key.clone())
        };

        let mut dispatched = false;

        // Home: a numbered workspace whose monitor is gone joins Home on
        // the monitor it is on now.
        let mut evacuated: Vec<(String, String)> = Vec::new();
        let numbered: Vec<String> = inner
            .ws_monitor
            .keys()
            .filter(|ws| store::is_numbered(ws))
            .cloned()
            .collect();
        for ws in &numbered {
            let Some(current) = key_of(inner, ws) else {
                continue;
            };
            match inner.home_origin.get(ws) {
                Some(origin) if *origin == current => {}
                Some(origin) if !now.contains(origin) => {
                    evacuated.push((ws.clone(), inner.ws_monitor[ws].clone()));
                }
                _ => {
                    inner.home_origin.insert(ws.clone(), current);
                }
            }
        }
        inner
            .home_origin
            .retain(|ws, _| inner.ws_monitor.contains_key(ws));
        let gone: Vec<String> = evacuated.iter().map(|(ws, _)| ws.clone()).collect();
        for (ws, monitor) in &evacuated {
            let Some(target) = home_on(inner, monitor, &gone) else {
                // Nothing to join: it becomes this monitor's Home.
                let key = key_of(inner, ws).unwrap_or_default();
                inner.home_origin.insert(ws.clone(), key);
                continue;
            };
            let windows: Vec<String> = inner
                .windows
                .iter()
                .filter(|(_, c)| c.workspace.key() == ws)
                .map(|(a, _)| a.clone())
                .collect();
            for address in windows {
                self.hypr
                    .dispatch(&Dispatch::MoveWindowSilent {
                        address: address.clone(),
                        workspace: target.clone(),
                    })
                    .await?;
                if let Some(client) = inner.windows.get_mut(&address) {
                    client.workspace.address = Some(target.clone());
                    client.workspace.name = target.clone();
                }
                dispatched = true;
            }
            inner.home_origin.remove(ws);
            tracing::info!("monitor gone: Home's windows on {ws} joined {target}");
        }

        // Which monitor each open project belongs to.
        {
            let conn = self.store.conn();
            for p in projects.iter().filter(|p| p.is_open && !p.is_home()) {
                let Some(current) = key_of(inner, &p.workspace) else {
                    continue;
                };
                let keep = match &p.monitor {
                    Some(k) if *k == current => true,
                    // Its monitor is away (Hyprland moved it), or just came
                    // back (it is moved there below).
                    Some(k) => !now.contains(k) || added.contains(k),
                    None => false,
                };
                if !keep {
                    store::set_monitor(&conn, p.id, &current).map_err(db_err)?;
                }
            }
        }

        // A monitor came back: its projects go back to it.
        for key in &added {
            let Some(target) = inner.screens.iter().find(|s| s.key == *key).cloned() else {
                continue;
            };
            let returning: Vec<&ProjectRow> = projects
                .iter()
                .filter(|p| p.is_open && !p.is_home() && p.monitor.as_deref() == Some(key))
                .filter(|p| {
                    inner
                        .ws_monitor
                        .get(&p.workspace)
                        .is_some_and(|m| *m != target.name)
                })
                .collect();
            let shown_then = inner.shown_at_removal.remove(key);
            if returning.is_empty() {
                continue;
            }
            let focused = focused_screen(inner).map(|s| s.name.clone());
            let left: Vec<Screen> = inner
                .screens
                .iter()
                .filter(|s| returning.iter().any(|p| p.workspace == s.workspace))
                .cloned()
                .collect();
            for p in &returning {
                tracing::info!("monitor back: {} returns to {}", p.workspace, target.name);
                self.hypr
                    .dispatch(&Dispatch::MoveWorkspaceToMonitor {
                        workspace: p.workspace.clone(),
                        monitor: target.name.clone(),
                    })
                    .await?;
            }
            dispatched = true;
            self.read_screens(inner).await?;
            // The returned monitor shows what it showed when it went.
            if let Some(ws) = shown_then.filter(|ws| returning.iter().any(|p| p.workspace == *ws)) {
                self.show_workspace(inner, &ws).await?;
            }
            // A monitor whose project went back shows its previous one.
            let ids: Vec<i64> = returning.iter().map(|p| p.id).collect();
            for screen in &left {
                let screen = screen_by_name(inner, &screen.name)
                    .cloned()
                    .unwrap_or(screen.clone());
                if let Some(prev) = previous_on(inner, projects, &screen, &ids) {
                    let ws = workspace_for(inner, prev, &screen.name);
                    self.show_workspace(inner, &ws).await?;
                }
            }
            if let Some(name) = focused {
                self.hypr
                    .dispatch(&Dispatch::FocusMonitor { monitor: name })
                    .await?;
            }
        }
        Ok(dispatched)
    }

    /// Puts each monitor's project at the front of its history.
    pub(super) fn record_history(&self, inner: &mut Inner, projects: &[ProjectRow]) {
        let shown: Vec<(String, i64)> = inner
            .screens
            .iter()
            .filter_map(|s| project_on(projects, &s.workspace).map(|p| (s.key.clone(), p.id)))
            .collect();
        for (key, id) in shown {
            let list = inner.history.entry(key).or_default();
            if list.first() != Some(&id) {
                list.retain(|i| *i != id);
                list.insert(0, id);
                list.truncate(HISTORY);
            }
        }
    }

    /// `project.previous`: back to the project the focused monitor showed
    /// before (`Mod+Tab`). None when it has shown no other.
    pub async fn previous(&self) -> Result<Option<OpenResult>, RpcError> {
        let prev = {
            let mut inner = self.inner.lock().await;
            self.refresh(&mut inner).await?;
            let projects = store::list(&self.store.conn()).map_err(db_err)?;
            let Some(screen) = focused_screen(&inner).cloned() else {
                return Ok(None);
            };
            previous_on(&inner, &projects, &screen, &[]).cloned()
        };
        match prev {
            Some(p) => self.open(p, None, false).await.map(Some),
            None => Ok(None),
        }
    }

    /// `window.toPrevious`: sends a window (the focused one by default) to
    /// the project the focused monitor showed before, and follows it
    /// (`Mod+Shift+Tab`). False when there is none.
    pub async fn window_to_previous(&self, address: Option<&str>) -> Result<bool, RpcError> {
        let (address, prev, target) = {
            let mut inner = self.inner.lock().await;
            self.refresh(&mut inner).await?;
            let Some(address) = address
                .map(hypr::normalize_address)
                .or(inner.active_window.clone())
            else {
                return Err(RpcError::not_found("no window is focused"));
            };
            if !inner.windows.contains_key(&address) {
                return Err(RpcError::not_found(format!("no window {address}")));
            }
            let projects = store::list(&self.store.conn()).map_err(db_err)?;
            let Some(screen) = focused_screen(&inner).cloned() else {
                return Ok(false);
            };
            let Some(prev) = previous_on(&inner, &projects, &screen, &[]).cloned() else {
                return Ok(false);
            };
            let target = workspace_for(&inner, &prev, &screen.name);
            (address, prev, target)
        };
        self.hypr
            .dispatch(&Dispatch::MoveWindowSilent {
                address: address.clone(),
                workspace: target,
            })
            .await?;
        self.open(prev, None, false).await?;
        self.hypr
            .dispatch(&Dispatch::FocusWindow { address })
            .await?;
        Ok(true)
    }

    /// `project.moveToMonitor`: moves a project (the focused one by
    /// default) to a monitor (by default the one after the monitor it is
    /// on), shows it there with focus, and makes that its monitor. The
    /// monitor it leaves shows its previous project. Home is never moved.
    pub async fn move_to_monitor(
        &self,
        key: Option<&str>,
        monitor: Option<&str>,
    ) -> Result<ProjectInfo, RpcError> {
        let project = self.resolve(key).await?;
        if project.is_home() {
            return Err(RpcError::invalid_params(
                "Home is not moved: every monitor has its own",
            ));
        }
        let mut inner = self.inner.lock().await;
        self.refresh(&mut inner).await?;
        let focused = focused_screen(&inner)
            .cloned()
            .ok_or_else(|| RpcError::not_found("no monitor"))?;
        let from = inner.ws_monitor.get(&project.workspace).cloned();
        let target = match monitor {
            Some(name) => screen_by_name(&inner, name)
                .cloned()
                .ok_or_else(|| RpcError::not_found(format!("no monitor {name}")))?,
            None => match next_screen(&inner.screens, from.as_deref().unwrap_or(&focused.name)) {
                Some(s) => s.clone(),
                // One monitor: nowhere to go.
                None => return self.info(&inner, project.id),
            },
        };

        let closed = !project.is_open || from.is_none();
        if closed || from.as_deref() == Some(target.name.as_str()) {
            // Not on any monitor (closed, or open with no windows): opened
            // where focus is, so focus the target first.
            if target.name != focused.name {
                self.hypr
                    .dispatch(&Dispatch::FocusMonitor {
                        monitor: target.name.clone(),
                    })
                    .await?;
            }
            drop(inner);
            let id = project.id;
            self.open(project, None, false).await?;
            store::set_monitor(&self.store.conn(), id, &target.key).map_err(db_err)?;
            let inner = self.inner.lock().await;
            return self.info(&inner, id);
        }

        let from = from.unwrap_or_default();
        let left = screen_by_name(&inner, &from)
            .cloned()
            .filter(|s| s.workspace == project.workspace);
        self.hypr
            .dispatch(&Dispatch::MoveWorkspaceToMonitor {
                workspace: project.workspace.clone(),
                monitor: target.name.clone(),
            })
            .await?;
        store::set_monitor(&self.store.conn(), project.id, &target.key).map_err(db_err)?;
        self.read_screens(&mut inner).await?;
        // The monitor it left shows its previous project...
        if let Some(left) = left {
            let projects = store::list(&self.store.conn()).map_err(db_err)?;
            let left = screen_by_name(&inner, &left.name).cloned().unwrap_or(left);
            if let Some(prev) = previous_on(&inner, &projects, &left, &[project.id]) {
                let ws = workspace_for(&inner, prev, &left.name);
                self.show_workspace(&mut inner, &ws).await?;
            }
        }
        // ...and it is shown, with focus, where it went.
        self.show_workspace(&mut inner, &project.workspace).await?;
        self.refresh(&mut inner).await?;
        self.info(&inner, project.id)
    }

    /// `window.moveToMonitor`: sends a window (the focused one by default)
    /// to the project shown on a monitor (by default the one after its
    /// own). Focus stays where it is. False with one monitor.
    pub async fn window_to_monitor(
        &self,
        address: Option<&str>,
        monitor: Option<&str>,
    ) -> Result<bool, RpcError> {
        let mut inner = self.inner.lock().await;
        self.refresh(&mut inner).await?;
        let Some(address) = address
            .map(hypr::normalize_address)
            .or(inner.active_window.clone())
        else {
            return Err(RpcError::not_found("no window is focused"));
        };
        let Some(client) = inner.windows.get(&address) else {
            return Err(RpcError::not_found(format!("no window {address}")));
        };
        let from = inner
            .ws_monitor
            .get(client.workspace.key())
            .cloned()
            .or_else(|| focused_screen(&inner).map(|s| s.name.clone()))
            .unwrap_or_default();
        let target = match monitor {
            Some(name) => screen_by_name(&inner, name)
                .cloned()
                .ok_or_else(|| RpcError::not_found(format!("no monitor {name}")))?,
            None => match next_screen(&inner.screens, &from) {
                Some(s) => s.clone(),
                None => return Ok(false),
            },
        };
        if target.name == from || target.workspace.is_empty() {
            return Ok(false);
        }
        self.hypr
            .dispatch(&Dispatch::MoveWindowSilent {
                address,
                workspace: target.workspace.clone(),
            })
            .await?;
        self.refresh(&mut inner).await?;
        Ok(true)
    }

    /// A project's info, as published.
    fn info(&self, inner: &Inner, id: i64) -> Result<ProjectInfo, RpcError> {
        self.infos(inner)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| RpcError::internal("project vanished"))
    }

    /// Where a project being opened goes: on the focused monitor, unless it
    /// is open there already. A closed project's windows, just brought
    /// back, may have landed on another monitor; they are moved to the
    /// focused one, and it becomes the project's monitor.
    pub(super) async fn place_opened(
        &self,
        inner: &mut Inner,
        project: &ProjectRow,
        was_closed: bool,
    ) -> Result<(), RpcError> {
        if !was_closed || project.is_home() {
            return Ok(());
        }
        self.read_screens(inner).await?;
        let Some(focused) = focused_screen(inner).cloned() else {
            return Ok(());
        };
        if let Some(on) = inner.ws_monitor.get(&project.workspace) {
            if *on != focused.name {
                self.hypr
                    .dispatch(&Dispatch::MoveWorkspaceToMonitor {
                        workspace: project.workspace.clone(),
                        monitor: focused.name.clone(),
                    })
                    .await?;
                self.read_screens(inner).await?;
            }
        }
        store::set_monitor(&self.store.conn(), project.id, &focused.key).map_err(db_err)?;
        Ok(())
    }

    /// Where focus goes after the focused project closes: the focused
    /// monitor's previous project, else the most recently opened project
    /// still open on it, else Home there.
    pub(super) fn after_close(
        &self,
        inner: &Inner,
        projects: &[ProjectRow],
        closed: i64,
    ) -> Option<String> {
        let screen = focused_screen(inner)?;
        if let Some(prev) = previous_on(inner, projects, screen, &[closed]) {
            return Some(workspace_for(inner, prev, &screen.name));
        }
        let open_here = projects.iter().find(|p| {
            p.is_open
                && p.id != closed
                && !p.is_home()
                && inner
                    .ws_monitor
                    .get(&p.workspace)
                    .is_none_or(|m| *m == screen.name)
        });
        if let Some(p) = open_here {
            return Some(p.workspace.clone());
        }
        projects
            .iter()
            .any(|p| p.is_home())
            .then(|| home_target(inner, &screen.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(id: i64, name: &str, serial: &str, ws: &str, focused: bool) -> hypr::Monitor {
        serde_json::from_value(json!({
            "id": id, "name": name, "make": "Dell", "model": "U2723QE", "serial": serial,
            "focused": focused, "activeWorkspace": {"name": ws},
        }))
        .unwrap()
    }

    #[test]
    fn screens_are_known_by_their_serial_unless_two_share_it() {
        let s = screens(&[
            monitor(1, "DP-2", "A1", "strata", false),
            monitor(0, "eDP-1", "", "1", true),
        ]);
        assert_eq!(s[0].name, "eDP-1");
        assert_eq!(s[0].key, "Dell U2723QE");
        assert_eq!(s[1].key, "Dell U2723QE A1");
        // Two identical panels with no serial: told apart by connector.
        let s = screens(&[
            monitor(0, "DP-1", "", "1", true),
            monitor(1, "DP-2", "", "2", false),
        ]);
        assert_eq!(s[0].key, "DP-1");
        assert_eq!(s[1].key, "DP-2");
    }

    #[test]
    fn the_next_screen_wraps() {
        let s = screens(&[
            monitor(0, "eDP-1", "1", "1", true),
            monitor(1, "DP-2", "2", "2", false),
            monitor(2, "DP-3", "3", "3", false),
        ]);
        assert_eq!(next_screen(&s, "eDP-1").unwrap().name, "DP-2");
        assert_eq!(next_screen(&s, "DP-3").unwrap().name, "eDP-1");
        assert!(next_screen(&s[..1], "eDP-1").is_none());
    }
}
