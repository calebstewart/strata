//! AeroSpace, driven through its command line.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::Deserialize;
use strata_agents::title::clean_line;
use strata_ipc::{codes, RpcError};

use crate::wm::{Monitor, Snapshot, Window, WindowManager, Workspace};

/// How long one command may take. They answer in about 50 ms.
const TIMEOUT: Duration = Duration::from_secs(3);
/// Longest window title kept, in characters.
const MAX_TITLE: usize = 256;

pub struct AeroSpace {
    program: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawMonitor {
    monitor_id: u32,
    monitor_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawWorkspace {
    workspace: String,
    monitor_id: u32,
    workspace_is_visible: bool,
    workspace_is_focused: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawWindow {
    window_id: u32,
    app_pid: i64,
    app_bundle_id: String,
    window_title: String,
    workspace: String,
}

fn unavailable(message: String) -> RpcError {
    RpcError::new(codes::HYPRLAND_UNAVAILABLE, message)
}

impl AeroSpace {
    pub fn new(program: String) -> Self {
        Self { program }
    }

    fn run(&self, args: &[&str]) -> Result<Vec<u8>, RpcError> {
        let name = args[0];
        let mut child = Command::new(&self.program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| unavailable(format!("cannot run {}: {e}", self.program)))?;
        // Read while it runs, so a long list cannot fill the pipe and stall
        // it.
        let mut out = child.stdout.take().expect("piped");
        let mut err = child.stderr.take().expect("piped");
        let out = thread::spawn(move || {
            let mut buf = Vec::new();
            out.read_to_end(&mut buf).map(|_| buf)
        });
        let err = thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).trim().to_owned()
        });
        let deadline = Instant::now() + TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(2)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(unavailable(format!("aerospace {name} did not answer")));
                }
            }
        };
        let out = out.join().ok().and_then(Result::ok).unwrap_or_default();
        if !status.success() {
            let err = err.join().unwrap_or_default();
            return Err(unavailable(format!("aerospace {name} failed: {err}")));
        }
        Ok(out)
    }

    fn list<T: DeserializeOwned>(&self, args: &[&str]) -> Result<Vec<T>, RpcError> {
        serde_json::from_slice(&self.run(args)?)
            .map_err(|e| unavailable(format!("unexpected output from aerospace {}: {e}", args[0])))
    }
}

impl WindowManager for AeroSpace {
    fn snapshot(&self) -> Result<Snapshot, RpcError> {
        // At the same time: each is a process, and every switch waits for
        // them.
        let (monitors, workspaces, windows) = thread::scope(|s| {
            let monitors = s.spawn(|| {
                self.list::<RawMonitor>(&[
                    "list-monitors",
                    "--json",
                    "--format",
                    "%{monitor-id} %{monitor-name}",
                ])
            });
            let workspaces = s.spawn(|| {
                self.list::<RawWorkspace>(&[
                    "list-workspaces",
                    "--all",
                    "--json",
                    "--format",
                    "%{workspace} %{monitor-id} %{workspace-is-visible} %{workspace-is-focused}",
                ])
            });
            let windows = self.list::<RawWindow>(&[
                "list-windows",
                "--all",
                "--json",
                "--format",
                "%{window-id} %{app-pid} %{app-bundle-id} %{window-title} %{workspace}",
            ]);
            (monitors.join(), workspaces.join(), windows)
        });
        let panicked = |_| unavailable("reading AeroSpace failed".into());
        Ok(Snapshot {
            monitors: monitors
                .map_err(panicked)??
                .into_iter()
                .map(|m| Monitor {
                    id: m.monitor_id,
                    name: m.monitor_name,
                })
                .collect(),
            workspaces: workspaces
                .map_err(panicked)??
                .into_iter()
                .map(|w| Workspace {
                    name: w.workspace,
                    monitor: w.monitor_id,
                    visible: w.workspace_is_visible,
                    focused: w.workspace_is_focused,
                })
                .collect(),
            windows: windows?
                .into_iter()
                .map(|w| Window {
                    id: w.window_id,
                    pid: w.app_pid,
                    app: w.app_bundle_id,
                    // Written by whatever runs in the window.
                    title: clean_line(&w.window_title, MAX_TITLE).unwrap_or_default(),
                    workspace: w.workspace,
                })
                .collect(),
        })
    }

    fn focus(&self, workspace: &str) -> Result<(), RpcError> {
        self.run(&["workspace", workspace]).map(drop)
    }

    fn summon(&self, workspace: &str) -> Result<(), RpcError> {
        self.run(&["summon-workspace", workspace]).map(drop)
    }

    fn focus_window(&self, id: u32) -> Result<(), RpcError> {
        self.run(&["focus", "--window-id", &id.to_string()])
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strata_base::test_support::write_executable;

    fn script(body: &str) -> (tempfile::TempDir, AeroSpace) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("aerospace");
        write_executable(&path, format!("#!/bin/sh\n{body}\n"));
        let program = path.to_str().unwrap().to_owned();
        (dir, AeroSpace::new(program))
    }

    #[test]
    fn reads_a_snapshot() {
        let (_dir, wm) = script(
            r#"case $1 in
list-monitors) echo '[{"monitor-id":1,"monitor-name":"A"},{"monitor-id":2,"monitor-name":"B"}]';;
list-workspaces) echo '[{"workspace":"x","monitor-id":2,"workspace-is-visible":true,"workspace-is-focused":true},{"workspace":"y","monitor-id":1,"workspace-is-visible":true,"workspace-is-focused":false},{"workspace":"z","monitor-id":1,"workspace-is-visible":false,"workspace-is-focused":false}]';;
list-windows) echo '[{"window-id":7,"app-pid":9,"app-bundle-id":"com.mitchellh.ghostty","window-title":"a\u001b\u202eb","workspace":"x"}]';;
esac"#,
        );
        let snapshot = wm.snapshot().unwrap();
        assert_eq!(snapshot.focused().unwrap().name, "x");
        assert_eq!(snapshot.monitor_showing("y"), Some(1));
        assert_eq!(snapshot.monitor_showing("z"), None);
        assert_eq!(snapshot.shown_on(1).unwrap().name, "y");
        assert_eq!(snapshot.windows[0].title, "ab");
    }

    #[test]
    fn reports_what_aerospace_said() {
        let (_dir, wm) = script("echo 'server is not running' >&2; exit 1");
        let error = wm.focus("x").unwrap_err();
        assert_eq!(error.code, codes::HYPRLAND_UNAVAILABLE);
        assert!(error.message.contains("server is not running"), "{error}");
    }
}
