//! AeroSpace, driven through its command line.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::Deserialize;
use strata_agents::title::clean_line;
use strata_ipc::{codes, RpcError};

use crate::wm::{Monitor, Snapshot, Window, WindowManager, Workspace};

/// How long one command may take. They answer in about 50 ms.
const TIMEOUT: Duration = Duration::from_secs(3);
/// How long to watch that the focus stays where it was put. macOS takes it
/// away within a few tens of milliseconds, if at all.
const WATCH: Duration = Duration::from_millis(200);
/// How often to put one move right.
const TRIES: u32 = 3;
/// Longest window title kept, in characters.
const MAX_TITLE: usize = 256;

#[derive(Clone)]
pub struct AeroSpace {
    program: String,
    moves: Arc<Mutex<Moves>>,
}

/// Held while moving the focus, so that only the last move is watched.
#[derive(Default)]
struct Moves {
    count: u64,
    /// How many are being watched.
    watched: usize,
    /// The last snapshot, and the app that had the focus then.
    before: Snapshot,
    app: Option<String>,
}

/// Where the focus was put.
enum Goal {
    Window(u32),
    Workspace(String),
}

/// A move that macOS may undo.
struct Watch {
    count: u64,
    goal: Goal,
    /// The apps that may have come to the front.
    apps: Vec<String>,
    workspace: String,
    before: Snapshot,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Focused {
    window_id: u32,
    app_bundle_id: String,
    workspace: String,
}

impl Goal {
    /// `None` if the move cannot be undone: no other app comes to the front.
    fn watch(self, moves: &Moves) -> Option<Watch> {
        let windows = &moves.before.windows;
        let goal: Vec<_> = windows
            .iter()
            .filter(|w| match &self {
                Self::Window(id) => w.id == *id,
                Self::Workspace(name) => w.workspace == *name,
            })
            .collect();
        let apps: Vec<_> = goal
            .iter()
            .map(|w| w.app.clone())
            .filter(|app| moves.app.as_ref() != Some(app))
            .collect();
        let workspace = goal.first()?.workspace.clone();
        let elsewhere = windows
            .iter()
            .any(|w| w.workspace != workspace && apps.contains(&w.app));
        elsewhere.then(|| Watch {
            count: moves.count,
            goal: self,
            apps,
            workspace,
            before: moves.before.clone(),
        })
    }
}

impl Watch {
    /// Whether macOS took the focus to `at`: a window of the app that came to
    /// the front, there already before the move, and on another workspace.
    fn undone(&self, at: &Focused) -> bool {
        at.workspace != self.workspace
            && self.apps.contains(&at.app_bundle_id)
            && self.before.windows.iter().any(|w| w.id == at.window_id)
    }

    /// The workspace that `at` took the place of, unless that is the goal's.
    fn replaced(&self, at: &Focused) -> Option<&str> {
        let monitor = self
            .before
            .workspaces
            .iter()
            .find(|w| w.name == at.workspace)?
            .monitor;
        let shown = &self.before.shown_on(monitor)?.name;
        (*shown != at.workspace && *shown != self.workspace).then_some(shown)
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

    fn moves(&self) -> MutexGuard<'_, Moves> {
        self.moves.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves the focus with `args`, and keeps it there.
    ///
    /// When that brings another app to the front, macOS first gives it the
    /// window it used last. AeroSpace can take that for the user's doing, and
    /// follows it to that window's workspace a moment after it did as asked.
    /// By then the app is in front, so asking again works.
    fn go(&self, args: &[&str], goal: Goal) -> Result<(), RpcError> {
        let mut moves = self.moves();
        moves.count += 1;
        self.run(args)?;
        let Some(watch) = goal.watch(&moves) else {
            return Ok(());
        };
        moves.watched += 1;
        drop(moves);
        let aerospace = self.clone();
        thread::spawn(move || {
            aerospace.watch(&watch);
            aerospace.moves().watched -= 1;
        });
        Ok(())
    }

    fn watch(&self, watch: &Watch) {
        let mut end = Instant::now() + WATCH;
        // The workspace shown again on the other monitor. Its app came to the
        // front for that, and can take the focus late too.
        let mut shown = None;
        let mut tries = 0;
        while Instant::now() < end {
            if let Ok(Some(at)) = self.focused() {
                if watch.undone(&at) || shown.as_ref() == Some(&at.workspace) {
                    tries += 1;
                    match self.redo(watch, &at) {
                        Ok(Some(other)) => shown = other.or(shown),
                        // The focus was moved again.
                        Ok(None) => return,
                        Err(e) => {
                            tracing::warn!("cannot put the focus back: {}", e.message);
                            return;
                        }
                    }
                    if tries == TRIES {
                        return;
                    }
                    end = Instant::now() + WATCH;
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Repeats a move, unless there was a later one (`None`). Returns the
    /// workspace it had to show again on the other monitor.
    fn redo(&self, watch: &Watch, at: &Focused) -> Result<Option<Option<String>>, RpcError> {
        let moves = self.moves();
        if moves.count != watch.count {
            return Ok(None);
        }
        tracing::debug!("the focus went to window {}: putting it back", at.window_id);
        let id;
        let again: &[&str] = match &watch.goal {
            Goal::Window(window) => {
                id = window.to_string();
                &["focus", "--window-id", &id]
            }
            // Also after `summon-workspace`: it is on its monitor by now.
            Goal::Workspace(name) => &["workspace", name],
        };
        self.run(again)?;
        let shown = watch.replaced(at);
        if let Some(shown) = shown {
            self.run(&["workspace", shown])?;
            self.run(again)?;
        }
        Ok(Some(shown.map(str::to_owned)))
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
        let (monitors, workspaces, windows, focused) = thread::scope(|s| {
            let focused = s.spawn(|| self.focused());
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
            (monitors.join(), workspaces.join(), windows, focused.join())
        });
        let panicked = |_| unavailable("reading AeroSpace failed".into());
        // None is an empty workspace.
        let focused = focused.ok().and_then(Result::ok).flatten();
        let snapshot = Snapshot {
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
            focused_window: focused.as_ref().map(|w| w.window_id),
        };
        let mut moves = self.moves();
        moves.before = snapshot.clone();
        moves.app = focused.map(|w| w.app_bundle_id);
        Ok(snapshot)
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

    fn send_window(&self, id: u32, workspace: &str) -> Result<(), RpcError> {
        let mut moves = self.moves();
        // The focus may go elsewhere for this: put no earlier move right.
        moves.count += 1;
        let id = id.to_string();
        self.run(&["move-node-to-workspace", "--window-id", &id, workspace])
            .map(drop)
    }

    fn settling(&self) -> bool {
        self.moves().watched > 0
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

    fn window(id: u32, app: &str, workspace: &str) -> Window {
        Window {
            id,
            pid: 1,
            app: app.into(),
            title: String::new(),
            workspace: workspace.into(),
        }
    }

    fn workspace(name: &str, monitor: u32, visible: bool) -> Workspace {
        Workspace {
            name: name.into(),
            monitor,
            visible,
            focused: name == "web",
        }
    }

    /// The browser has the focus on monitor 2, where the terminal has a
    /// hidden window (9). The terminal's window 7 shows on monitor 1. The
    /// focus is on 9 until it was moved `terminal` times, then on the browser
    /// until `browser` times, and then on 7.
    fn desk(terminal: usize, browser: usize) -> (tempfile::TempDir, AeroSpace) {
        let (dir, wm) = script(&format!(
            r#"cd "$(dirname "$0")"
touch calls
at() {{ echo "[{{\"window-id\":$1,\"app-bundle-id\":\"$2\",\"workspace\":\"$3\"}}]"; }}
n=$(wc -l < calls)
case $1 in
list-windows)
  if [ "$n" -lt {terminal} ]; then at 9 term y
  elif [ "$n" -lt {browser} ]; then at 3 browser web
  else at 7 term x; fi;;
*) echo "$*" >> calls;;
esac"#
        ));
        *wm.moves() = Moves {
            count: 0,
            watched: 0,
            before: Snapshot {
                focused_window: None,
                monitors: Vec::new(),
                workspaces: vec![
                    workspace("x", 1, true),
                    workspace("y", 2, false),
                    workspace("web", 2, true),
                ],
                windows: vec![
                    window(7, "term", "x"),
                    window(9, "term", "y"),
                    window(3, "browser", "web"),
                ],
            },
            app: Some("browser".into()),
        };
        (dir, wm)
    }

    fn calls(dir: &tempfile::TempDir) -> Vec<String> {
        let calls = std::fs::read_to_string(dir.path().join("calls")).unwrap_or_default();
        calls.lines().map(str::to_owned).collect()
    }

    fn watch(wm: &AeroSpace, goal: Goal) -> Watch {
        goal.watch(&wm.moves()).unwrap()
    }

    #[test]
    fn the_focus_and_the_other_monitor_are_put_back() {
        let focus = "focus --window-id 7";
        let (dir, wm) = desk(3, 3);
        wm.watch(&watch(&wm, Goal::Window(7)));
        assert_eq!(calls(&dir), [focus, "workspace web", focus]);

        let (dir, wm) = desk(3, 3);
        wm.watch(&watch(&wm, Goal::Workspace("x".into())));
        assert_eq!(calls(&dir), ["workspace x", "workspace web", "workspace x"]);

        // The browser takes the focus for having been shown again.
        let (dir, wm) = desk(3, 4);
        wm.watch(&watch(&wm, Goal::Window(7)));
        assert_eq!(calls(&dir), [focus, "workspace web", focus, focus]);
    }

    #[test]
    fn it_gives_up() {
        let (dir, wm) = desk(100, 100);
        wm.watch(&watch(&wm, Goal::Window(7)));
        assert_eq!(calls(&dir).len(), 3 * TRIES as usize);
    }

    #[test]
    fn a_watched_move_settles() {
        let (dir, wm) = desk(4, 4);
        wm.focus_window(7).unwrap();
        while wm.settling() {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(calls(&dir).len(), 4);
        // Nothing to watch.
        wm.focus_window(3).unwrap();
        assert!(!wm.settling());
    }

    #[test]
    fn a_focus_that_stays_is_left_alone() {
        let (dir, wm) = desk(0, 0);
        wm.watch(&watch(&wm, Goal::Window(7)));
        assert!(calls(&dir).is_empty());
    }

    #[test]
    fn only_the_last_move_is_kept() {
        let (dir, wm) = desk(100, 100);
        let watch = watch(&wm, Goal::Window(7));
        wm.moves().count += 1;
        wm.watch(&watch);
        assert!(calls(&dir).is_empty());
    }

    #[test]
    fn what_the_user_does_is_not_undone() {
        let (_dir, wm) = desk(0, 0);
        let watch = watch(&wm, Goal::Window(7));
        let undone = |id, app: &str, workspace: &str| {
            watch.undone(&Focused {
                window_id: id,
                app_bundle_id: app.into(),
                workspace: workspace.into(),
            })
        };
        assert!(undone(9, "term", "y"));
        assert!(!undone(3, "browser", "web"));
        // A new window, and one beside the goal.
        assert!(!undone(10, "term", "y"));
        assert!(!undone(8, "term", "x"));
    }

    #[test]
    fn a_move_no_app_comes_to_the_front_for_is_not_watched() {
        let (_dir, wm) = desk(0, 0);
        let watched = |goal: Goal| goal.watch(&wm.moves()).is_some();
        assert!(watched(Goal::Window(7)));
        assert!(!watched(Goal::Window(3)), "it is in front");
        assert!(!watched(Goal::Workspace("empty".into())));
        wm.moves().app = Some("term".into());
        assert!(!watched(Goal::Window(7)), "it is in front");
    }

    #[test]
    fn reports_what_aerospace_said() {
        let (_dir, wm) = script("echo 'server is not running' >&2; exit 1");
        let error = wm.focus("x").unwrap_err();
        assert_eq!(error.code, codes::HYPRLAND_UNAVAILABLE);
        assert!(error.message.contains("server is not running"), "{error}");
    }
}
