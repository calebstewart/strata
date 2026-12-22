//! A fake Hyprland for tests: both sockets in a temp directory, a window
//! list the test controls, and a log of every dispatcher it received. Moves
//! and workspace focus are applied to the fake state, so a test sees what a
//! real compositor would report afterwards.
//!
//! It starts with one monitor, `mock-1`. Tests that need more add them
//! ([`MockHyprland::add_monitor`]); the focused monitor's workspace and
//! special workspace are always `active_workspace` and `special`, so tests
//! written for one monitor keep working unchanged.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::sync::broadcast;

#[derive(Default, Clone)]
pub struct MockMonitor {
    pub name: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    /// What it shows while not focused (the focused monitor's is in
    /// `MockState`).
    pub workspace: String,
    pub special: String,
}

#[derive(Default)]
pub struct MockState {
    pub clients: Vec<Value>,
    /// The focused monitor's workspace.
    pub active_workspace: String,
    pub active_window: Option<String>,
    /// The special workspace shown on the focused monitor, `special:x`, or
    /// empty.
    pub special: String,
    pub monitors: Vec<MockMonitor>,
    /// The focused monitor's name.
    pub focused: String,
    /// The monitor each workspace is on, once known. A workspace first seen
    /// is on the focused monitor, as in Hyprland.
    pub ws_monitor: HashMap<String, String>,
    pub dispatches: Vec<String>,
    /// Every request received, queries included.
    pub requests: usize,
}

pub struct MockHyprland {
    pub dir: tempfile::TempDir,
    pub state: Arc<Mutex<MockState>>,
    events: broadcast::Sender<String>,
}

impl MockHyprland {
    pub async fn start() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = Arc::new(Mutex::new(MockState {
            active_workspace: "1".into(),
            monitors: vec![MockMonitor {
                name: "mock-1".into(),
                make: "Mock".into(),
                model: "Panel".into(),
                serial: "1".into(),
                ..Default::default()
            }],
            focused: "mock-1".into(),
            ..Default::default()
        }));
        let (events, _) = broadcast::channel(64);

        let requests = UnixListener::bind(dir.path().join(".socket.sock")).expect("bind");
        let req_state = state.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = requests.accept().await {
                let mut buf = vec![0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let reply = handle(&req_state, &request);
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });

        let event_listener = UnixListener::bind(dir.path().join(".socket2.sock")).expect("bind");
        let tx = events.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = event_listener.accept().await {
                let mut rx = tx.subscribe();
                tokio::spawn(async move {
                    while let Ok(line) = rx.recv().await {
                        if stream
                            .write_all(format!("{line}\n").as_bytes())
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                });
            }
        });

        Self { dir, state, events }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.path().to_owned()
    }

    pub fn emit(&self, line: &str) {
        let _ = self.events.send(line.to_owned());
    }

    /// Whether the daemon's event connection is up yet.
    pub fn has_event_listener(&self) -> bool {
        self.events.receiver_count() > 0
    }

    pub fn add_client(&self, address: &str, class: &str, pid: i64, workspace: &str, x: i32) {
        let mut state = self.state.lock().unwrap();
        state.place(workspace);
        state.clients.push(json!({
            "address": address,
            "mapped": true,
            "class": class,
            "title": class,
            "pid": pid,
            "at": [x, 0],
            "workspace": {"address": workspace, "id": -1, "name": workspace},
        }));
    }

    /// Plugs in a monitor showing `workspace` (unfocused).
    pub fn add_monitor(&self, name: &str, serial: &str, workspace: &str) {
        let mut state = self.state.lock().unwrap();
        state.monitors.push(MockMonitor {
            name: name.into(),
            make: "Mock".into(),
            model: "Panel".into(),
            serial: serial.into(),
            workspace: workspace.into(),
            special: String::new(),
        });
        state.ws_monitor.insert(workspace.into(), name.into());
    }

    /// Unplugs a monitor. As Hyprland does, its workspaces go to the first
    /// remaining monitor, which takes focus if the removed one had it.
    pub fn remove_monitor(&self, name: &str) {
        let mut state = self.state.lock().unwrap();
        if state.focused == name {
            let next = state
                .monitors
                .iter()
                .find(|m| m.name != name)
                .map(|m| m.name.clone())
                .expect("a monitor left");
            state.focus_monitor(&next);
        }
        let shown = state.shown(name);
        state.monitors.retain(|m| m.name != name);
        let to = state.monitors[0].name.clone();
        state.ws_monitor.insert(shown, to.clone());
        for m in state.ws_monitor.values_mut() {
            if m == name {
                *m = to.clone();
            }
        }
    }

    /// Focuses a monitor, as the pointer moving onto it would.
    pub fn focus_monitor(&self, name: &str) {
        self.state.lock().unwrap().focus_monitor(name);
    }

    /// The workspace a monitor shows.
    pub fn shown(&self, monitor: &str) -> String {
        self.state.lock().unwrap().shown(monitor)
    }

    /// The monitor a workspace is on.
    pub fn monitor_of(&self, workspace: &str) -> String {
        self.state.lock().unwrap().monitor_of(workspace)
    }

    pub fn focused_monitor(&self) -> String {
        self.state.lock().unwrap().focused.clone()
    }

    pub fn remove_client(&self, address: &str) {
        self.state
            .lock()
            .unwrap()
            .clients
            .retain(|c| c["address"] != json!(address));
    }

    pub fn workspace_of(&self, address: &str) -> Option<String> {
        self.state
            .lock()
            .unwrap()
            .clients
            .iter()
            .find(|c| c["address"] == json!(address))
            .and_then(|c| c["workspace"]["address"].as_str().map(String::from))
    }

    pub fn requests(&self) -> usize {
        self.state.lock().unwrap().requests
    }

    pub fn dispatches(&self) -> Vec<String> {
        self.state.lock().unwrap().dispatches.clone()
    }

    pub fn active_workspace(&self) -> String {
        self.state.lock().unwrap().active_workspace.clone()
    }
}

impl MockState {
    pub fn shown(&self, monitor: &str) -> String {
        if monitor == self.focused {
            return self.active_workspace.clone();
        }
        self.monitors
            .iter()
            .find(|m| m.name == monitor)
            .map(|m| m.workspace.clone())
            .unwrap_or_default()
    }

    pub fn monitor_of(&self, workspace: &str) -> String {
        if workspace == self.active_workspace {
            return self.focused.clone();
        }
        if let Some(m) = self
            .monitors
            .iter()
            .find(|m| m.name != self.focused && m.workspace == workspace)
        {
            return m.name.clone();
        }
        self.ws_monitor
            .get(workspace)
            .cloned()
            .unwrap_or_else(|| self.focused.clone())
    }

    /// Records where a workspace is when it first appears.
    fn place(&mut self, workspace: &str) {
        if !self.ws_monitor.contains_key(workspace) {
            let monitor = self.monitor_of(workspace);
            self.ws_monitor.insert(workspace.to_owned(), monitor);
        }
    }

    fn focus_monitor(&mut self, name: &str) {
        if name == self.focused || !self.monitors.iter().any(|m| m.name == name) {
            return;
        }
        let (ws, special) = (self.active_workspace.clone(), self.special.clone());
        let old = self.focused.clone();
        if let Some(m) = self.monitors.iter_mut().find(|m| m.name == old) {
            m.workspace = ws;
            m.special = special;
        }
        let new = self
            .monitors
            .iter()
            .find(|m| m.name == name)
            .unwrap()
            .clone();
        self.active_workspace = new.workspace;
        self.special = new.special;
        self.focused = name.to_owned();
    }

    fn set_shown(&mut self, monitor: &str, workspace: &str) {
        self.ws_monitor
            .insert(workspace.to_owned(), monitor.to_owned());
        if monitor == self.focused {
            self.active_workspace = workspace.to_owned();
        } else if let Some(m) = self.monitors.iter_mut().find(|m| m.name == monitor) {
            m.workspace = workspace.to_owned();
        }
    }

    /// The workspaces that exist: those with windows and those shown.
    fn workspaces(&self) -> Vec<String> {
        let mut out: Vec<String> = self.monitors.iter().map(|m| self.shown(&m.name)).collect();
        for c in &self.clients {
            if let Some(ws) = c["workspace"]["address"].as_str() {
                out.push(ws.to_owned());
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// `workspace.move`: as Hyprland's, the monitor it leaves shows another
    /// of its workspaces (or a new numbered one), and if it was the focused
    /// one, focus goes with it.
    fn move_workspace(&mut self, workspace: &str, to: &str) {
        let from = self.monitor_of(workspace);
        if from == to || !self.monitors.iter().any(|m| m.name == to) {
            return;
        }
        let was_shown = self.shown(&from) == workspace;
        self.ws_monitor.insert(workspace.to_owned(), to.to_owned());
        if !was_shown {
            return;
        }
        let next = self
            .workspaces()
            .into_iter()
            .find(|w| w != workspace && !w.starts_with("special:") && self.monitor_of(w) == from)
            .unwrap_or_else(|| {
                (1..)
                    .map(|n: u32| n.to_string())
                    .find(|n| !self.workspaces().contains(n))
                    .unwrap()
            });
        let focused = from == self.focused;
        self.set_shown(&from, &next);
        if focused {
            self.focus_monitor(to);
            self.set_shown(to, workspace);
        }
    }
}

/// The value of `key = "..."` in a rendered Lua dispatcher.
fn lua_field(dispatch: &str, key: &str) -> Option<String> {
    let start = dispatch.find(&format!("{key} = \""))? + key.len() + 4;
    let end = dispatch[start..].find('"')? + start;
    Some(dispatch[start..end].to_owned())
}

fn strip_name(selector: &str) -> String {
    selector
        .strip_prefix("name:")
        .unwrap_or(selector)
        .to_owned()
}

fn handle(state: &Mutex<MockState>, request: &str) -> String {
    let mut state = state.lock().unwrap();
    state.requests += 1;
    match request {
        "j/clients" => Value::Array(state.clients.clone()).to_string(),
        "j/activeworkspace" => {
            let ws = state.active_workspace.clone();
            json!({"address": ws, "id": -1, "name": ws}).to_string()
        }
        "j/monitors" => {
            let monitors: Vec<Value> = state
                .monitors
                .iter()
                .enumerate()
                .map(|(id, m)| {
                    let focused = m.name == state.focused;
                    let ws = state.shown(&m.name);
                    let special = if focused {
                        state.special.clone()
                    } else {
                        m.special.clone()
                    };
                    json!({
                        "id": id, "name": m.name, "focused": focused,
                        "make": m.make, "model": m.model, "serial": m.serial,
                        "activeWorkspace": {"address": ws, "name": ws},
                        "specialWorkspace": {"address": special, "name": special},
                    })
                })
                .collect();
            Value::Array(monitors).to_string()
        }
        "j/workspaces" => {
            let workspaces: Vec<Value> = state
                .workspaces()
                .into_iter()
                .map(|ws| json!({"address": ws, "name": ws, "monitor": state.monitor_of(&ws)}))
                .collect();
            Value::Array(workspaces).to_string()
        }
        "j/activewindow" => {
            let active = state.active_window.clone();
            state
                .clients
                .iter()
                .find(|c| Some(c["address"].as_str().unwrap_or_default()) == active.as_deref())
                .cloned()
                .unwrap_or_else(|| json!({}))
                .to_string()
        }
        _ => {
            let Some(dispatch) = request.strip_prefix("dispatch ") else {
                return "unknown request".into();
            };
            state.dispatches.push(dispatch.to_owned());
            let window = lua_field(dispatch, "window")
                .and_then(|w| w.strip_prefix("address:").map(String::from));
            let workspace = lua_field(dispatch, "workspace").map(|w| strip_name(&w));
            if dispatch.starts_with("hl.dsp.workspace.move(") {
                if let (Some(workspace), Some(monitor)) =
                    (workspace, lua_field(dispatch, "monitor"))
                {
                    state.move_workspace(&workspace, &monitor);
                }
            } else if dispatch.starts_with("hl.dsp.window.move(") {
                if let (Some(window), Some(workspace)) = (window, workspace) {
                    state.place(&workspace);
                    for client in &mut state.clients {
                        if client["address"] == json!(window) {
                            client["workspace"] =
                                json!({"address": workspace, "id": -1, "name": workspace});
                        }
                    }
                }
            } else if let Some(rest) = dispatch.strip_prefix("hl.dsp.workspace.toggle_special(\"") {
                let name = format!("special:{}", rest.trim_end_matches("\")"));
                state.special = if state.special == name {
                    String::new()
                } else {
                    name
                };
            } else if dispatch.starts_with("hl.dsp.focus(") {
                if let Some(monitor) = lua_field(dispatch, "monitor") {
                    state.focus_monitor(&monitor);
                } else if let Some(workspace) = workspace {
                    // On the monitor it is on, which takes focus; one that
                    // does not exist is created on the focused monitor.
                    let monitor = if state.workspaces().contains(&workspace) {
                        state.monitor_of(&workspace)
                    } else {
                        state.focused.clone()
                    };
                    state.focus_monitor(&monitor);
                    state.set_shown(&monitor, &workspace);
                } else if let Some(window) = window {
                    state.active_window = Some(window);
                }
            }
            "ok".into()
        }
    }
}

/// Builds a fake `/proc` for terminal tests: an Alacritty process with a
/// shell child in `cwd`, optionally running `foreground` in the foreground.
pub fn fake_terminal_proc(
    root: &Path,
    terminal_pid: i64,
    shell_pid: i64,
    cwd: &Path,
    foreground: Option<(i64, &[&str])>,
) {
    let write = |pid: i64, file: &str, contents: &[u8]| {
        let path = root.join(pid.to_string()).join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    };
    write(
        terminal_pid,
        &format!("task/{terminal_pid}/children"),
        format!("{shell_pid} ").as_bytes(),
    );
    write(
        terminal_pid,
        "stat",
        stat(terminal_pid, 1, terminal_pid, 0).as_bytes(),
    );
    write(terminal_pid, "cmdline", b"alacritty\0");
    let tpgid = foreground.map(|(pid, _)| pid).unwrap_or(shell_pid);
    write(
        shell_pid,
        "stat",
        stat(shell_pid, terminal_pid, shell_pid, tpgid).as_bytes(),
    );
    write(shell_pid, "cmdline", b"-zsh\0");
    let link = root.join(shell_pid.to_string()).join("cwd");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(cwd, link).unwrap();
    if let Some((pid, argv)) = foreground {
        write(pid, "stat", stat(pid, shell_pid, pid, pid).as_bytes());
        let mut cmdline = Vec::new();
        for arg in argv {
            cmdline.extend_from_slice(arg.as_bytes());
            cmdline.push(0);
        }
        write(pid, "cmdline", &cmdline);
    }
}

/// A `/proc/<pid>/stat` line with the fields strata reads (ppid, pgrp,
/// tpgid); the command name contains a space and a paren on purpose.
fn stat(pid: i64, ppid: i64, pgrp: i64, tpgid: i64) -> String {
    format!(
        "{pid} (we (ird) S {ppid} {pgrp} {pgrp} 34816 {tpgid} 4194560 0 0 0 0 0 0 0 0 20 0 1 0\n"
    )
}
