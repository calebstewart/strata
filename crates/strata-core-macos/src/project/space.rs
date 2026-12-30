//! Spaces: workspaces that belong to no project, as comms and research. One
//! takes the place of the project on a monitor, and gives it back.

use std::path::Path;

use strata_ipc::RpcError;

use super::ProjectService;

/// No project's workspace: `store`'s slugs have no colon.
const PREFIX: &str = "special:";

pub fn is_space(workspace: &str) -> bool {
    workspace.starts_with(PREFIX)
}

impl ProjectService {
    /// Shows the space `name` with its apps, on the monitor that shows it
    /// already or else the focused one. If it has the focus, goes back to the
    /// project before it instead. Returns whether the space shows now.
    pub fn toggle_space(&self, name: &str) -> Result<bool, RpcError> {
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
            return Ok(false);
        }

        // An app's windows from before it was the space's, or sent elsewhere:
        // the key is to show the app. Not if the space has one of its windows.
        let windows = &inner.snapshot.windows;
        let missing: Vec<_> = apps
            .iter()
            .filter(|app| {
                !windows
                    .iter()
                    .any(|w| w.app == **app && w.workspace == workspace)
            })
            .collect();
        let astray: Vec<_> = windows
            .iter()
            .filter(|w| missing.contains(&&w.app))
            .map(|w| (w.id, w.app.clone()))
            .collect();
        for (id, _) in &astray {
            self.wm.send_window(*id, &workspace)?;
        }
        if !astray.is_empty() {
            self.read(&mut inner)?;
        }
        self.show_workspace(&inner, &workspace)?;

        let mut empty = !inner
            .snapshot
            .windows
            .iter()
            .any(|w| w.workspace == workspace);
        for app in missing {
            if astray.iter().any(|(_, a)| a == app) {
                continue;
            }
            // Only into an empty space does an app come to the front: it may
            // take a while, and would take the focus from what is there.
            let mut argv = vec!["/usr/bin/open".to_owned()];
            if !std::mem::take(&mut empty) {
                argv.push("-g".into());
            }
            argv.extend(["-b".into(), app.clone()]);
            self.spawner
                .spawn(&argv, Path::new("/"))
                .map_err(|e| RpcError::internal(format!("cannot open {app}: {e}")))?;
        }
        self.read(&mut inner)?;
        self.publish(&inner);
        Ok(true)
    }
}
