//! A fake Hyprland for tests: both sockets in a temp directory, a window
//! list the test controls, and a log of every dispatcher it received. Moves
//! and workspace focus are applied to the fake state, so a test sees what a
//! real compositor would report afterwards.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::sync::broadcast;

#[derive(Default)]
pub struct MockState {
    pub clients: Vec<Value>,
    pub active_workspace: String,
    pub active_window: Option<String>,
    /// The special workspace shown on the (one) monitor, `special:x`, or
    /// empty.
    pub special: String,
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
        self.state.lock().unwrap().clients.push(json!({
            "address": address,
            "mapped": true,
            "class": class,
            "title": class,
            "pid": pid,
            "at": [x, 0],
            "workspace": {"address": workspace, "id": -1, "name": workspace},
        }));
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
            let special = state.special.clone();
            json!([{
                "id": 0, "name": "mock-1", "focused": true,
                "activeWorkspace": {"address": state.active_workspace, "name": state.active_workspace},
                "specialWorkspace": {"address": special, "name": special},
            }])
            .to_string()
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
            if dispatch.starts_with("hl.dsp.window.move(") {
                if let (Some(window), Some(workspace)) = (window, workspace) {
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
                if let Some(workspace) = workspace {
                    state.active_workspace = workspace;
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
