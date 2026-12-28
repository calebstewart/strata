//! Hyprland IPC: the request socket (`.socket.sock`: queries and
//! dispatchers) and the event socket (`.socket2.sock`, in [`events`]).
//!
//! Everything goes through a socket directory, so tests point it at a mock
//! Hyprland (see `hypr::mock`) and never touch a real compositor.

pub mod events;
#[cfg(test)]
pub mod mock;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use crate::config::DispatchSyntax;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug)]
pub enum HyprError {
    /// No Hyprland instance found, or its socket refused us.
    Unavailable(String),
    /// Hyprland answered with something other than what we asked for.
    Failed(String),
}

impl std::fmt::Display for HyprError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(msg) => write!(f, "Hyprland is unavailable: {msg}"),
            Self::Failed(msg) => write!(f, "Hyprland refused the request: {msg}"),
        }
    }
}

impl std::error::Error for HyprError {}

impl From<HyprError> for strata_ipc::RpcError {
    fn from(err: HyprError) -> Self {
        let code = match err {
            HyprError::Unavailable(_) => strata_ipc::codes::HYPRLAND_UNAVAILABLE,
            HyprError::Failed(_) => strata_ipc::codes::HYPRLAND_FAILED,
        };
        Self::new(code, err.to_string())
    }
}

/// Where the sockets are.
#[derive(Debug, Clone)]
pub enum Locator {
    /// A fixed directory (tests).
    #[cfg_attr(not(test), allow(dead_code))]
    Dir(PathBuf),
    /// `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE`, resolved again
    /// on every connection so a daemon started before Hyprland finds it
    /// later.
    Env,
}

impl Locator {
    pub fn dir(&self) -> Result<PathBuf, HyprError> {
        match self {
            Self::Dir(dir) => Ok(dir.clone()),
            Self::Env => {
                let runtime = std::env::var_os("XDG_RUNTIME_DIR")
                    .ok_or_else(|| HyprError::Unavailable("XDG_RUNTIME_DIR is not set".into()))?;
                let base = Path::new(&runtime).join("hypr");
                if let Some(sig) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") {
                    return Ok(base.join(sig));
                }
                // The user manager may not have the variable (it depends on
                // the session importing it). Fall back to the newest
                // instance, which is the one running in this session.
                newest_instance(&base).ok_or_else(|| {
                    HyprError::Unavailable(
                        "HYPRLAND_INSTANCE_SIGNATURE is not set and no instance was found".into(),
                    )
                })
            }
        }
    }
}

fn newest_instance(base: &Path) -> Option<PathBuf> {
    std::fs::read_dir(base)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|dir| dir.join(".socket.sock").exists())
        .max_by_key(|dir| {
            std::fs::metadata(dir.join(".socket.sock"))
                .and_then(|m| m.modified())
                .ok()
        })
}

/// A window as `j/clients` reports it. Only the fields strata uses; the rest
/// are ignored so new Hyprland fields do not break parsing.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Client {
    pub address: String,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub title: String,
    /// The title the window mapped with.
    #[serde(default, rename = "initialTitle")]
    pub initial_title: String,
    #[serde(default)]
    pub pid: i64,
    /// An X11 window: `pid` is then the one the app gave (`_NET_WM_PID`),
    /// which in a sandbox is its pid there.
    #[serde(default)]
    pub xwayland: bool,
    #[serde(default)]
    pub at: [i32; 2],
    #[serde(default)]
    pub size: [i32; 2],
    #[serde(default = "yes")]
    pub mapped: bool,
    pub workspace: WorkspaceRef,
    /// 0 for the focused window, 1 for the one before, and so on; -1 for
    /// one never focused.
    #[serde(default = "never_focused", rename = "focusHistoryID")]
    pub focus_history: i64,
    /// The window holds idle off now: an idle inhibitor on a visible
    /// surface, or an `idleinhibit` window rule that applies. False on a
    /// Hyprland that does not report it.
    #[serde(default, rename = "inhibitingIdle")]
    pub inhibiting_idle: bool,
}

fn never_focused() -> i64 {
    -1
}

/// A monitor as `j/monitors` reports it (the fields strata uses).
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    #[serde(default)]
    pub id: i64,
    /// The connector (`DP-3`), which changes with the port or dock.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub make: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub serial: String,
    #[serde(default)]
    pub focused: bool,
    /// The mode, in pixels and Hz, and the scale (the About view, #397).
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub refresh_rate: f64,
    #[serde(default)]
    pub scale: f64,
    #[serde(default)]
    pub disabled: bool,
    /// Where it sits in the layout, in logical pixels (#439).
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    /// The monitor it mirrors: `none` (or absent) when it mirrors none.
    #[serde(default)]
    pub mirror_of: String,
    /// The (regular) workspace it shows.
    pub active_workspace: Option<WorkspaceRef>,
    /// The special workspace shown on it; `name` is empty when none is.
    pub special_workspace: Option<WorkspaceRef>,
}

impl Monitor {
    /// What identifies the screen itself, whatever it is plugged into:
    /// make, model and serial, as Hyprland's `monitoraddedv2` event and its
    /// `desc:` selector put them. Empty when the EDID has none of them.
    pub fn description(&self) -> String {
        [&self.make, &self.model, &self.serial]
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
            .replace(',', "")
    }

    pub fn active_workspace(&self) -> &str {
        self.active_workspace.as_ref().map_or("", |w| w.key())
    }

    /// The monitor it mirrors, if any.
    pub fn mirroring(&self) -> Option<&str> {
        let m = self.mirror_of.trim();
        (!m.is_empty() && m != "none").then_some(m)
    }
}

/// A keyboard as `j/devices` reports it (#439): its layouts, as the
/// comma-separated lists of the config, and which one is active.
#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
pub struct Keyboard {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub layout: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub active_layout_index: usize,
    /// The active layout's name (`English (US)`).
    #[serde(default)]
    pub active_keymap: String,
    #[serde(default)]
    pub main: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Devices {
    #[serde(default)]
    pub(crate) keyboards: Vec<Keyboard>,
}

/// A workspace as `j/workspaces` reports it: which monitor it is on.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Workspace {
    #[serde(flatten)]
    pub workspace: WorkspaceRef,
    #[serde(default)]
    pub monitor: String,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct WorkspaceRef {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: String,
    /// Hyprland 0.57+: the name used in selectors and events (`strata`,
    /// `special:foo`, `3`). Older releases only have `name`, which then
    /// holds the same thing.
    #[serde(default)]
    pub address: Option<String>,
}

impl WorkspaceRef {
    pub fn key(&self) -> &str {
        self.address.as_deref().unwrap_or(&self.name)
    }
}

/// The selector for a named workspace (`name:strata`). Special workspace
/// names (`special:x`) are already selectors, and a numbered workspace
/// (Home's) is selected by its id: `name:1` would be another, named
/// workspace if workspace 1 did not exist yet.
pub fn workspace_selector(name: &str) -> String {
    if name.starts_with("special:") || name.parse::<u32>().is_ok_and(|n| n > 0) {
        name.to_owned()
    } else {
        format!("name:{name}")
    }
}

/// Hyprland prints addresses as `0x...` in JSON but without the prefix in
/// events. strata uses the `0x` form everywhere.
pub fn normalize_address(address: &str) -> String {
    let bare = address.trim().trim_start_matches("0x");
    format!("0x{bare}")
}

/// The dispatchers strata sends. Rendered per config syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dispatch {
    FocusWorkspace {
        /// A workspace name; see [`workspace_selector`].
        workspace: String,
    },
    /// Moves a window to a workspace without following it.
    MoveWindowSilent {
        address: String,
        workspace: String,
    },
    FocusWindow {
        address: String,
    },
    /// Shows or hides a special workspace (`special:<name>`) on the focused
    /// monitor.
    ToggleSpecial {
        name: String,
    },
    /// Focuses a monitor (by name), and with it the workspace it shows.
    FocusMonitor {
        monitor: String,
    },
    /// Moves a workspace, and its windows, to a monitor. If it was shown and
    /// focused it stays so there, and the monitor it left shows another.
    MoveWorkspaceToMonitor {
        workspace: String,
        monitor: String,
    },
    /// Starts `argv` (through Hyprland's shell, each argument quoted) with
    /// a rule that maps its windows on `workspace` without showing it or
    /// taking focus.
    ExecSilent {
        argv: Vec<String>,
        workspace: String,
    },
}

/// `argv` as one `sh` command line: each argument single-quoted.
pub fn shell_line(argv: &[String]) -> String {
    argv.iter()
        .map(|a| format!("'{}'", a.replace('\'', r"'\''")))
        .collect::<Vec<_>>()
        .join(" ")
}

impl Dispatch {
    pub fn render(&self, syntax: DispatchSyntax) -> String {
        match (syntax, self) {
            (DispatchSyntax::Lua, Self::FocusWorkspace { workspace }) => format!(
                "hl.dsp.focus({{ workspace = {} }})",
                lua_str(&workspace_selector(workspace))
            ),
            (DispatchSyntax::Lua, Self::MoveWindowSilent { address, workspace }) => format!(
                "hl.dsp.window.move({{ window = {}, workspace = {}, follow = false }})",
                lua_str(&format!("address:{address}")),
                lua_str(&workspace_selector(workspace))
            ),
            (DispatchSyntax::Lua, Self::FocusWindow { address }) => format!(
                "hl.dsp.focus({{ window = {} }})",
                lua_str(&format!("address:{address}"))
            ),
            (DispatchSyntax::Hyprlang, Self::FocusWorkspace { workspace }) => {
                format!("workspace {}", workspace_selector(workspace))
            }
            (DispatchSyntax::Hyprlang, Self::MoveWindowSilent { address, workspace }) => format!(
                "movetoworkspacesilent {},address:{address}",
                workspace_selector(workspace)
            ),
            (DispatchSyntax::Hyprlang, Self::FocusWindow { address }) => {
                format!("focuswindow address:{address}")
            }
            (DispatchSyntax::Lua, Self::ToggleSpecial { name }) => {
                format!("hl.dsp.workspace.toggle_special({})", lua_str(name))
            }
            (DispatchSyntax::Hyprlang, Self::ToggleSpecial { name }) => {
                format!("togglespecialworkspace {name}")
            }
            (DispatchSyntax::Lua, Self::FocusMonitor { monitor }) => {
                format!("hl.dsp.focus({{ monitor = {} }})", lua_str(monitor))
            }
            (DispatchSyntax::Hyprlang, Self::FocusMonitor { monitor }) => {
                format!("focusmonitor {monitor}")
            }
            (DispatchSyntax::Lua, Self::MoveWorkspaceToMonitor { workspace, monitor }) => format!(
                "hl.dsp.workspace.move({{ workspace = {}, monitor = {} }})",
                lua_str(&workspace_selector(workspace)),
                lua_str(monitor)
            ),
            (DispatchSyntax::Hyprlang, Self::MoveWorkspaceToMonitor { workspace, monitor }) => {
                format!(
                    "moveworkspacetomonitor {} {monitor}",
                    workspace_selector(workspace)
                )
            }
            (DispatchSyntax::Lua, Self::ExecSilent { argv, workspace }) => format!(
                "hl.dsp.exec_cmd({}, {{ workspace = {} }})",
                lua_str(&shell_line(argv)),
                lua_str(&format!("{} silent", workspace_selector(workspace)))
            ),
            (DispatchSyntax::Hyprlang, Self::ExecSilent { argv, workspace }) => format!(
                "exec [workspace {} silent] {}",
                workspace_selector(workspace),
                shell_line(argv)
            ),
        }
    }
}

/// A Lua string literal. strata's names are slugs, but quoting properly
/// costs nothing and keeps a bad name from becoming code.
pub(crate) fn lua_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The request-socket client. Cheap to clone.
#[derive(Clone)]
pub struct Hypr {
    locator: Arc<Locator>,
    syntax: DispatchSyntax,
}

impl Hypr {
    pub fn new(locator: Locator, syntax: DispatchSyntax) -> Self {
        Self {
            locator: Arc::new(locator),
            syntax,
        }
    }

    pub fn locator(&self) -> &Locator {
        &self.locator
    }

    /// One request, one connection: that is how Hyprland's socket works.
    pub async fn request(&self, command: &str) -> Result<String, HyprError> {
        let path = self.locator.dir()?.join(".socket.sock");
        let exchange = async {
            let mut stream = UnixStream::connect(&path).await?;
            stream.write_all(command.as_bytes()).await?;
            let mut reply = Vec::new();
            stream.read_to_end(&mut reply).await?;
            Ok::<_, std::io::Error>(reply)
        };
        let reply = tokio::time::timeout(REQUEST_TIMEOUT, exchange)
            .await
            .map_err(|_| HyprError::Unavailable(format!("{} timed out", path.display())))?
            .map_err(|e| HyprError::Unavailable(format!("{}: {e}", path.display())))?;
        Ok(String::from_utf8_lossy(&reply).into_owned())
    }

    async fn json<T: serde::de::DeserializeOwned>(&self, what: &str) -> Result<T, HyprError> {
        let reply = self.request(&format!("j/{what}")).await?;
        serde_json::from_str(&reply)
            .map_err(|e| HyprError::Failed(format!("unexpected {what} reply: {e}")))
    }

    pub async fn clients(&self) -> Result<Vec<Client>, HyprError> {
        self.json("clients").await
    }

    /// The focused workspace's name (selector form, see [`WorkspaceRef::key`]).
    pub async fn active_workspace(&self) -> Result<String, HyprError> {
        let ws: WorkspaceRef = self.json("activeworkspace").await?;
        Ok(ws.key().to_owned())
    }

    /// The focused window, if any. Hyprland answers `{}` when there is none.
    pub async fn active_window(&self) -> Result<Option<Client>, HyprError> {
        let value: serde_json::Value = self.json("activewindow").await?;
        if value.get("address").is_none() {
            return Ok(None);
        }
        serde_json::from_value(value)
            .map(Some)
            .map_err(|e| HyprError::Failed(format!("unexpected activewindow reply: {e}")))
    }

    /// The monitors, with the workspace and special workspace each shows.
    pub async fn monitors(&self) -> Result<Vec<Monitor>, HyprError> {
        self.json("monitors").await
    }

    /// Every monitor plugged in, those turned off (`disabled`) included.
    pub async fn monitors_all(&self) -> Result<Vec<Monitor>, HyprError> {
        self.json("monitors all").await
    }

    /// The keyboards.
    pub async fn keyboards(&self) -> Result<Vec<Keyboard>, HyprError> {
        let devices: Devices = self.json("devices").await?;
        Ok(devices.keyboards)
    }

    /// A request that answers `ok` when it worked (a keyword, an eval,
    /// `switchxkblayout`).
    pub async fn command(&self, command: &str) -> Result<(), HyprError> {
        tracing::debug!("request {command}");
        let reply = self.request(command).await?;
        if reply.trim() == "ok" {
            Ok(())
        } else {
            Err(HyprError::Failed(format!("{command}: {}", reply.trim())))
        }
    }

    pub fn syntax(&self) -> DispatchSyntax {
        self.syntax
    }

    /// `j/version`, as Hyprland answers it.
    pub async fn version(&self) -> Result<serde_json::Value, HyprError> {
        self.json("version").await
    }

    /// The workspaces that exist, special ones included, with their monitor.
    pub async fn workspaces(&self) -> Result<Vec<Workspace>, HyprError> {
        self.json("workspaces").await
    }

    pub async fn dispatch(&self, dispatch: &Dispatch) -> Result<(), HyprError> {
        let rendered = dispatch.render(self.syntax);
        tracing::debug!("dispatch {rendered}");
        let reply = self.request(&format!("dispatch {rendered}")).await?;
        if reply.trim() == "ok" {
            Ok(())
        } else {
            Err(HyprError::Failed(format!("{rendered}: {}", reply.trim())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_silent_quotes_every_argument() {
        let exec = Dispatch::ExecSilent {
            argv: vec!["alacritty".into(), "it's; rm -rf ~".into(), "a\nb".into()],
            workspace: "strata".into(),
        };
        assert_eq!(
            exec.render(DispatchSyntax::Hyprlang),
            r#"exec [workspace name:strata silent] 'alacritty' 'it'\''s; rm -rf ~' 'a
b'"#
        );
        assert_eq!(
            exec.render(DispatchSyntax::Lua),
            r#"hl.dsp.exec_cmd("'alacritty' 'it'\\''s; rm -rf ~' 'a\nb'", { workspace = "name:strata silent" })"#
        );
    }

    #[test]
    fn lua_dispatchers() {
        let focus = Dispatch::FocusWorkspace {
            workspace: "strata".into(),
        };
        assert_eq!(
            focus.render(DispatchSyntax::Lua),
            r#"hl.dsp.focus({ workspace = "name:strata" })"#
        );
        let park = Dispatch::MoveWindowSilent {
            address: "0xabc".into(),
            workspace: "special:strata-hidden-strata".into(),
        };
        assert_eq!(
            park.render(DispatchSyntax::Lua),
            r#"hl.dsp.window.move({ window = "address:0xabc", workspace = "special:strata-hidden-strata", follow = false })"#
        );
    }

    #[test]
    fn hyprlang_dispatchers() {
        let park = Dispatch::MoveWindowSilent {
            address: "0xabc".into(),
            workspace: "strata".into(),
        };
        assert_eq!(
            park.render(DispatchSyntax::Hyprlang),
            "movetoworkspacesilent name:strata,address:0xabc"
        );
    }

    #[test]
    fn numbered_workspaces_are_selected_by_id() {
        let focus = Dispatch::FocusWorkspace {
            workspace: "2".into(),
        };
        assert_eq!(
            focus.render(DispatchSyntax::Lua),
            r#"hl.dsp.focus({ workspace = "2" })"#
        );
        assert_eq!(focus.render(DispatchSyntax::Hyprlang), "workspace 2");
        // Not a positive number: a name like any other.
        assert_eq!(workspace_selector("0"), "name:0");
        assert_eq!(workspace_selector("p-2026"), "name:p-2026");
    }

    #[test]
    fn monitor_dispatchers() {
        let focus = Dispatch::FocusMonitor {
            monitor: "DP-2".into(),
        };
        assert_eq!(
            focus.render(DispatchSyntax::Lua),
            r#"hl.dsp.focus({ monitor = "DP-2" })"#
        );
        assert_eq!(focus.render(DispatchSyntax::Hyprlang), "focusmonitor DP-2");
        let mv = Dispatch::MoveWorkspaceToMonitor {
            workspace: "strata".into(),
            monitor: "DP-2".into(),
        };
        assert_eq!(
            mv.render(DispatchSyntax::Lua),
            r#"hl.dsp.workspace.move({ workspace = "name:strata", monitor = "DP-2" })"#
        );
        assert_eq!(
            mv.render(DispatchSyntax::Hyprlang),
            "moveworkspacetomonitor name:strata DP-2"
        );
    }

    #[test]
    fn parses_hyprland_057_monitors() {
        // Trimmed from `hyprctl -j monitors` on Hyprland 0.57.2.
        let json = r#"[{
            "id": 1, "name": "DP-2", "description": "Dell Inc. DELL U2723QE 8XK2 (DP-2)",
            "make": "Dell Inc.", "model": "DELL U2723QE", "serial": "8XK2",
            "activeWorkspace": {"address": "strata", "type": "named", "name": "strata"},
            "specialWorkspace": {"address": "", "type": "special", "name": ""},
            "focused": false
        }]"#;
        let monitors: Vec<Monitor> = serde_json::from_str(json).unwrap();
        assert_eq!(monitors[0].description(), "Dell Inc. DELL U2723QE 8XK2");
        assert_eq!(monitors[0].active_workspace(), "strata");
        assert_eq!(monitors[0].mirroring(), None);
        let mirrored: Vec<Monitor> = serde_json::from_str(
            r#"[{"name": "HDMI-A-1", "x": 2560, "y": 0, "mirrorOf": "eDP-1", "disabled": false}]"#,
        )
        .unwrap();
        assert_eq!(mirrored[0].mirroring(), Some("eDP-1"));
        assert_eq!(mirrored[0].x, 2560);
        let ws: Vec<Workspace> = serde_json::from_str(
            r#"[{"address": "2", "id": 2, "name": "2", "monitor": "eDP-1", "monitorID": 0}]"#,
        )
        .unwrap();
        assert_eq!(ws[0].workspace.key(), "2");
        assert_eq!(ws[0].monitor, "eDP-1");
    }

    #[test]
    fn lua_strings_cannot_escape() {
        assert_eq!(lua_str(r#"a"b\c"#), r#""a\"b\\c""#);
    }

    #[test]
    fn addresses_normalize() {
        assert_eq!(normalize_address("5c2e12c94360"), "0x5c2e12c94360");
        assert_eq!(normalize_address("0x5c2e12c94360"), "0x5c2e12c94360");
    }

    #[test]
    fn parses_hyprland_057_clients() {
        // Trimmed from `hyprctl -j clients` on Hyprland 0.57.2.
        let json = r#"[{
            "address": "0x5c2e12c94360", "mapped": true, "hidden": false,
            "at": [60, 10], "size": [1730, 1180],
            "workspace": {"address": "2", "id": 2, "type": "normal", "name": "2"},
            "floating": false, "monitor": 0, "class": "Alacritty", "title": "Alacritty",
            "pid": 33558, "stableId": "1800000b"
        }]"#;
        let clients: Vec<Client> = serde_json::from_str(json).unwrap();
        assert_eq!(clients[0].workspace.key(), "2");
        assert_eq!(clients[0].pid, 33558);
        assert_eq!(clients[0].at, [60, 10]);
        // Not in this trim: an older Hyprland, or none reported.
        assert!(!clients[0].inhibiting_idle);
    }

    #[test]
    fn reads_inhibiting_idle() {
        let json = r#"[{
            "address": "0x1", "class": "firefox", "pid": 7,
            "workspace": {"id": 1, "name": "1"}, "inhibitingIdle": true
        }]"#;
        let clients: Vec<Client> = serde_json::from_str(json).unwrap();
        assert!(clients[0].inhibiting_idle);
    }
}
