//! The `project.*`, `window.*` and `scratch.*` methods.

use std::path::PathBuf;
use std::sync::Arc;

use serde::Deserialize;
use strata_ipc::RpcError;

use super::ProjectService;
use crate::rpc::Registry;

/// A project by id, or by path, workspace name or display name.
#[derive(Deserialize)]
#[serde(untagged)]
enum ProjectKey {
    Id(i64),
    Name(String),
}

impl ProjectKey {
    fn as_string(&self) -> String {
        match self {
            Self::Id(id) => id.to_string(),
            Self::Name(name) => name.clone(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenParams {
    /// A directory; the project is the git repository containing it.
    #[serde(default)]
    path: Option<PathBuf>,
    /// An existing project instead of a path.
    #[serde(default)]
    project: Option<ProjectKey>,
    /// False: a project with no terminals is not given one (the agent
    /// window, opening its project to be its only window).
    #[serde(default = "yes")]
    terminal: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseParams {
    /// Defaults to the project on the focused workspace.
    #[serde(default)]
    project: Option<ProjectKey>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DefaultModeParams {
    project: ProjectKey,
    /// A permission mode other than `bypassPermissions`; `null` (or
    /// `none`) clears it.
    mode: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DefaultModelParams {
    project: ProjectKey,
    /// An alias or a full model id; `null` (or `default`, or `none`)
    /// clears it.
    model: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameParams {
    project: ProjectKey,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForgetParams {
    project: ProjectKey,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct FirstOpenParams {
    project: ProjectKey,
    /// What it opens with when it opens with nothing in it; `null` clears
    /// it, so the daemon's default applies.
    first_open: Option<Vec<strata_ipc::Opener>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ApproveParams {
    project: ProjectKey,
    /// Whether a design's Approve asks for a pull request, and for code
    /// review; `null` (or absent) clears it, so the default applies.
    #[serde(default)]
    pull_request: Option<bool>,
    #[serde(default)]
    code_review: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimeParams {
    /// The first day to count, YYYY-MM-DD (local time); default this
    /// week's Monday.
    #[serde(default)]
    since: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FocusParams {
    address: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveProjectParams {
    /// Defaults to the project on the focused workspace.
    #[serde(default)]
    project: Option<ProjectKey>,
    /// A monitor's name (`DP-2`); defaults to the one after the monitor
    /// the project is on.
    #[serde(default)]
    monitor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveWindowParams {
    /// Defaults to the focused window.
    #[serde(default)]
    address: Option<String>,
    /// A monitor's name; defaults to the one after the window's.
    #[serde(default)]
    monitor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowParams {
    /// Defaults to the focused window.
    #[serde(default)]
    address: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevealParams {
    pid: i64,
}

pub fn register(registry: &mut Registry, service: Arc<ProjectService>) {
    let s = service.clone();
    registry.register("project.open", move |p: OpenParams| {
        let s = s.clone();
        async move {
            match (p.path, p.project) {
                (Some(path), None) => {
                    if !path.is_absolute() {
                        return Err(RpcError::invalid_params(
                            "path must be absolute (the daemon has no working directory of yours)",
                        ));
                    }
                    s.open_path_with(&path, p.terminal).await
                }
                (None, Some(key)) => s.open_key_with(&key.as_string(), p.terminal).await,
                _ => Err(RpcError::invalid_params(
                    "give exactly one of path and project",
                )),
            }
        }
    });

    let s = service.clone();
    registry.register("project.close", move |p: CloseParams| {
        let s = s.clone();
        async move { s.close(p.project.map(|k| k.as_string()).as_deref()).await }
    });

    let s = service.clone();
    registry.register("project.previous", move |_: NoParams| {
        let s = s.clone();
        async move { s.previous().await }
    });

    let s = service.clone();
    registry.register("project.moveToMonitor", move |p: MoveProjectParams| {
        let s = s.clone();
        async move {
            s.move_to_monitor(
                p.project.map(|k| k.as_string()).as_deref(),
                p.monitor.as_deref(),
            )
            .await
        }
    });

    let s = service.clone();
    registry.register("project.list", move |_: NoParams| {
        let s = s.clone();
        async move { s.list().await }
    });

    let s = service.clone();
    registry.register("project.time", move |p: TimeParams| {
        let time = s.focus_time();
        async move {
            tokio::task::spawn_blocking(move || {
                time.summary(super::time::now_ms(), p.since.as_deref())
            })
            .await
            .map_err(|e| RpcError::internal(format!("project.time failed: {e}")))?
        }
    });

    let s = service.clone();
    registry.register("project.defaultMode", move |p: DefaultModeParams| {
        let s = s.clone();
        async move {
            s.set_default_mode(&p.project.as_string(), p.mode.as_deref())
                .await
        }
    });

    let s = service.clone();
    registry.register("project.defaultModel", move |p: DefaultModelParams| {
        let s = s.clone();
        async move {
            s.set_default_model(&p.project.as_string(), p.model.as_deref())
                .await
        }
    });

    let s = service.clone();
    registry.register("project.rename", move |p: RenameParams| {
        let s = s.clone();
        async move { s.rename(&p.project.as_string(), &p.name).await }
    });

    let s = service.clone();
    registry.register("project.forget", move |p: ForgetParams| {
        let s = s.clone();
        async move { s.forget(&p.project.as_string()).await }
    });

    let s = service.clone();
    registry.register("project.approve", move |p: ApproveParams| {
        let s = s.clone();
        async move {
            s.set_approve(&p.project.as_string(), p.pull_request, p.code_review)
                .await
        }
    });

    let s = service.clone();
    registry.register("project.firstOpen", move |p: FirstOpenParams| {
        let s = s.clone();
        async move { s.set_first_open(&p.project.as_string(), p.first_open).await }
    });

    let s = service.clone();
    registry.register("window.list", move |_: NoParams| {
        let s = s.clone();
        async move { s.windows().await }
    });

    let s = service.clone();
    registry.register("window.focus", move |p: FocusParams| {
        let s = s.clone();
        async move { s.focus_window(&p.address).await }
    });

    let s = service.clone();
    registry.register("window.moveToMonitor", move |p: MoveWindowParams| {
        let s = s.clone();
        async move {
            s.window_to_monitor(p.address.as_deref(), p.monitor.as_deref())
                .await
                .map(|moved| serde_json::json!({ "moved": moved }))
        }
    });

    let s = service.clone();
    registry.register("window.toPrevious", move |p: WindowParams| {
        let s = s.clone();
        async move {
            s.window_to_previous(p.address.as_deref())
                .await
                .map(|moved| serde_json::json!({ "moved": moved }))
        }
    });

    let s = service.clone();
    registry.register("scratch.toggle", move |_: NoParams| {
        let s = s.clone();
        async move { s.toggle_scratch().await }
    });

    let s = service.clone();
    registry.register("scratch.hide", move |_: NoParams| {
        let s = s.clone();
        async move { s.hide_scratch().await.map(|()| serde_json::Value::Null) }
    });

    let s = service;
    registry.register("scratch.reveal", move |p: RevealParams| {
        let s = s.clone();
        async move {
            s.reveal_scratch(p.pid)
                .await
                .map(|shown| serde_json::json!({ "shown": shown }))
        }
    });
}
