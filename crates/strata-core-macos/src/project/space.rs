//! Spaces: workspaces that belong to no project, as comms and research. One
//! takes the place of the project on a monitor, and gives it back.

use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use strata_ipc::RpcError;

use super::ProjectService;

/// No project's workspace: `store`'s slugs have no colon.
const PREFIX: &str = "special:";
/// How long an app may take to show its first window, to be given the focus.
const START: Duration = Duration::from_secs(20);
/// How often to look for it.
const LOOK: Duration = Duration::from_millis(400);

pub fn is_space(workspace: &str) -> bool {
    workspace.starts_with(PREFIX)
}

/// What a space's key did.
#[derive(Debug, PartialEq)]
pub enum Toggled {
    Left,
    Shown,
    /// Shown empty, with an app on its way.
    Opening,
}

impl ProjectService {
    /// [`Self::toggle_space`], and later gives the focus to the first app it
    /// had to open. Returns whether the space shows now.
    pub fn press_space(self: &Arc<Self>, name: &str) -> Result<bool, RpcError> {
        let toggled = self.toggle_space(name)?;
        if toggled == Toggled::Opening {
            let (service, name) = (self.clone(), name.to_owned());
            thread::spawn(move || {
                let end = Instant::now() + START;
                while Instant::now() < end {
                    thread::sleep(LOOK);
                    match service.focus_opened(&name) {
                        Ok(false) => {}
                        Ok(true) => return,
                        Err(e) => return tracing::warn!("cannot focus {name}: {}", e.message),
                    }
                }
            });
        }
        Ok(toggled != Toggled::Left)
    }

    /// Focuses a window of the space, unless the user went elsewhere. False
    /// while there is none.
    pub(super) fn focus_opened(&self, name: &str) -> Result<bool, RpcError> {
        let workspace = format!("{PREFIX}{name}");
        let mut inner = self.lock();
        self.read(&mut inner)?;
        let s = &inner.snapshot;
        if s.focused().is_none_or(|w| w.name != workspace) {
            return Ok(true);
        }
        let mut windows = s.windows.iter().filter(|w| w.workspace == workspace);
        let Some(first) = windows.next().map(|w| w.id) else {
            return Ok(false);
        };
        // AeroSpace may call a window focused while its app is not in front.
        self.wm.focus_window(s.focused_window.unwrap_or(first))?;
        self.read(&mut inner)?;
        self.publish(&inner);
        Ok(true)
    }

    /// Shows the space `name` with its apps, on the monitor that shows it
    /// already or else the focused one. If it has the focus, goes back to the
    /// project before it instead.
    pub(super) fn toggle_space(&self, name: &str) -> Result<Toggled, RpcError> {
        let apps = self
            .spaces
            .get(name)
            .map(|space| &space.apps)
            .ok_or_else(|| RpcError::not_found(format!("no space {name}")))?;
        let workspace = format!("{PREFIX}{name}");
        let mut inner = self.lock();
        self.read(&mut inner)?;
        if inner
            .snapshot
            .focused()
            .is_some_and(|w| w.name == workspace)
        {
            drop(inner);
            self.previous()?;
            return Ok(Toggled::Left);
        }

        // An app's windows from before it was the space's, or sent elsewhere:
        // the key is to show the app. Not if the space has one of its windows.
        let windows = &inner.snapshot.windows;
        let here = |app: &str| {
            windows
                .iter()
                .any(|w| w.app == app && w.workspace == workspace)
        };
        let astray: Vec<_> = windows
            .iter()
            .filter(|w| apps.contains(&w.app) && !here(&w.app))
            .map(|w| w.id)
            .collect();
        for id in &astray {
            // It may have closed since.
            if let Err(e) = self.wm.send_window(*id, &workspace) {
                tracing::warn!("cannot move window {id} to {name}: {}", e.message);
            }
        }
        if !astray.is_empty() {
            self.read(&mut inner)?;
        }
        self.show_workspace(&inner, &workspace)?;

        let windows = &inner.snapshot.windows;
        let empty = !windows.iter().any(|w| w.workspace == workspace);
        let missing: Vec<_> = apps
            .iter()
            .filter(|app| !windows.iter().any(|w| w.app == **app))
            .collect();
        for app in &missing {
            // In the background: it may take a while, and the user may be
            // elsewhere by then.
            let argv = ["/usr/bin/open", "-g", "-b", app].map(String::from);
            self.spawner
                .spawn(&argv, Path::new("/"))
                .map_err(|e| RpcError::internal(format!("cannot open {app}: {e}")))?;
        }
        let opening = empty && !missing.is_empty();
        self.read(&mut inner)?;
        self.publish(&inner);
        Ok(if opening {
            Toggled::Opening
        } else {
            Toggled::Shown
        })
    }
}
