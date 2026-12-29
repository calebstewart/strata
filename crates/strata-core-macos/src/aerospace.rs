//! AeroSpace, driven through its command line.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::Deserialize;
use strata_agents::title::clean_line;
use strata_ipc::{codes, RpcError};

use crate::wm::{Monitor, Snapshot, Window, WindowManager, Workspace};

/// How long one command may take. They answer in about 50 ms.
const TIMEOUT: Duration = Duration::from_secs(3);
/// How long to watch that the focus stays where it was put.
const WATCH: Duration = Duration::from_millis(400);
/// Longest window title kept, in characters.
const MAX_TITLE: usize = 256;

#[derive(Clone)]
pub struct AeroSpace {
    program: String,
    /// How often the focus was moved. Held while moving it, so that only the
    /// last move is watched.
    moves: Arc<Mutex<u64>>,
}

/// Where the focus was put.
enum Goal {
    Window(u32),
    Workspace(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Focused {
    window_id: u32,
    app_bundle_id: String,
    workspace: String,
}

impl Goal {
    fn reached(&self, at: &Focused) -> bool {
        match self {
            Self::Window(id) => at.window_id == *id,
            Self::Workspace(name) => at.workspace == *name,
        }
    }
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
        Self {
            program,
            moves: Arc::default(),
        }
    }

    /// Moves the focus with `args`, and keeps it there.
    ///
    /// When that brings another app to the front, macOS first gives it the
    /// window it used last. AeroSpace can take that for the user's doing, and
    /// follows it to that window's workspace a moment after it did as asked.
    /// By then the app is in front, so asking again works.
    fn go(&self, args: &[&str], goal: Goal) -> Result<(), RpcError> {
        let mut moves = self.moves.lock().unwrap_or_else(PoisonError::into_inner);
        *moves += 1;
        let this = *moves;
        self.run(args)?;
        drop(moves);
        let aerospace = self.clone();
        thread::spawn(move || aerospace.watch(this, &goal));
        Ok(())
    }

    fn watch(&self, this: u64, goal: &Goal) {
        let id;
        let again: &[&str] = match goal {
            Goal::Window(window) => {
                id = window.to_string();
                &["focus", "--window-id", &id]
            }
            // Also after `summon-workspace`: it is on its monitor by now.
            Goal::Workspace(name) => &["workspace", name],
        };
        let mut tries = 0;
        let mut app = None;
        let end = Instant::now() + WATCH;
        while Instant::now() < end {
            // An error is a workspace without windows: no app came to the
            // front.
            let Ok(Some(at)) = self.focused() else { return };
            if goal.reached(&at) {
                app = Some(at.app_bundle_id);
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            // Another app has the focus: the user moved on.
            if app.as_ref().is_some_and(|app| *app != at.app_bundle_id) {
                return;
            }
            let moves = self.moves.lock().unwrap_or_else(PoisonError::into_inner);
            if *moves != this || tries == 3 {
                return;
            }
            tracing::debug!("the focus went to window {}: again {again:?}", at.window_id);
            tries += 1;
            if self.run(again).is_err() {
                return;
            }
        }
    }

    fn focused(&self) -> Result<Option<Focused>, RpcError> {
        let windows = self.list(&[
            "list-windows",
            "--focused",
            "--json",
            "--format",
            "%{window-id} %{app-bundle-id} %{workspace}",
        ])?;
        Ok(windows.into_iter().next())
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
        self.go(&["workspace", workspace], Goal::Workspace(workspace.into()))
    }

    fn summon(&self, workspace: &str) -> Result<(), RpcError> {
        self.go(
            &["summon-workspace", workspace],
            Goal::Workspace(workspace.into()),
        )
    }

    fn focus_window(&self, id: u32) -> Result<(), RpcError> {
        self.go(&["focus", "--window-id", &id.to_string()], Goal::Window(id))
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

    /// An AeroSpace whose focus goes from window 7 on x to window 9 on y
    /// once, right after it was put on x and read there. Window 9 is of
    /// `app`.
    fn bouncing(app: &str) -> (tempfile::TempDir, AeroSpace) {
        script(&format!(
            r#"cd "$(dirname "$0")"
x='[{{"window-id":7,"app-bundle-id":"term","workspace":"x"}}]'
y='[{{"window-id":9,"app-bundle-id":"{app}","workspace":"y"}}]'
case $1 in
list-windows)
  if [ -e steady ]; then echo "$x"; elif [ -e read ]; then echo "$y"; else : > read; echo "$x"; fi;;
*)
  echo "$*" >> calls; if [ -e read ]; then : > steady; fi;;
esac"#
        ))
    }

    fn calls(dir: &tempfile::TempDir) -> String {
        // Longer than it watches.
        thread::sleep(WATCH + Duration::from_millis(300));
        std::fs::read_to_string(dir.path().join("calls")).unwrap()
    }

    #[test]
    fn the_focus_is_put_back_when_the_app_takes_it_elsewhere() {
        let (dir, wm) = bouncing("term");
        wm.focus_window(7).unwrap();
        assert_eq!(calls(&dir), "focus --window-id 7\nfocus --window-id 7\n");

        let (dir, wm) = bouncing("term");
        wm.summon("x").unwrap();
        assert_eq!(calls(&dir), "summon-workspace x\nworkspace x\n");
    }

    #[test]
    fn the_focus_is_left_where_the_user_took_it() {
        let (dir, wm) = bouncing("browser");
        wm.focus_window(7).unwrap();
        assert_eq!(calls(&dir), "focus --window-id 7\n");
    }

    #[test]
    fn only_the_last_move_is_kept() {
        let (dir, wm) = bouncing("term");
        wm.focus_window(7).unwrap();
        wm.focus("y").unwrap();
        let calls = calls(&dir);
        assert!(!calls[20..].contains("focus --window-id 7"), "{calls}");
    }

    #[test]
    fn reports_what_aerospace_said() {
        let (_dir, wm) = script("echo 'server is not running' >&2; exit 1");
        let error = wm.focus("x").unwrap_err();
        assert_eq!(error.code, codes::HYPRLAND_UNAVAILABLE);
        assert!(error.message.contains("server is not running"), "{error}");
    }
}
