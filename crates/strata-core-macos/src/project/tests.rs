use std::sync::atomic::{AtomicBool, Ordering};

use super::space::Toggled;
use super::*;
use crate::wm::{Monitor, Window, Workspace};

/// Two monitors that behave as AeroSpace's do. Workspaces 1 to 3 belong to
/// the first and 6 to the second, as with
/// `workspace-to-monitor-force-assignment`.
#[derive(Clone)]
struct Fake(Arc<Mutex<Snapshot>>, Arc<AtomicBool>);

/// A window that cannot be moved, as one that just closed.
const STUCK: u32 = 99;

impl WindowManager for Fake {
    fn settling(&self) -> bool {
        self.1.load(Ordering::Relaxed)
    }
    fn snapshot(&self) -> Result<Snapshot, RpcError> {
        let mut s = self.0.lock().unwrap().clone();
        // An empty workspace nothing shows does not exist, unless assigned.
        let used: Vec<_> = s.windows.iter().map(|w| w.workspace.clone()).collect();
        s.workspaces
            .retain(|w| w.visible || store::is_numbered(&w.name) || used.contains(&w.name));
        Ok(s)
    }
    fn focus(&self, workspace: &str) -> Result<(), RpcError> {
        let mut s = self.0.lock().unwrap();
        assert!(s.monitor_showing(workspace).is_some(), "not visible");
        for w in &mut s.workspaces {
            w.focused = w.name == workspace;
        }
        Ok(())
    }
    fn summon(&self, workspace: &str) -> Result<(), RpcError> {
        let mut s = self.0.lock().unwrap();
        assert!(s.monitor_showing(workspace).is_none(), "pulled across");
        let monitor = s.focused().unwrap().monitor;
        for w in s.workspaces.iter_mut().filter(|w| w.focused) {
            (w.visible, w.focused) = (false, false);
        }
        s.workspaces.retain(|w| w.name != workspace);
        s.workspaces.push(Workspace {
            name: workspace.into(),
            monitor,
            visible: true,
            focused: true,
        });
        Ok(())
    }
    fn focus_window(&self, id: u32) -> Result<(), RpcError> {
        let workspace = {
            let s = self.0.lock().unwrap();
            let window = s.windows.iter().find(|w| w.id == id).unwrap();
            window.workspace.clone()
        };
        self.focus(&workspace)?;
        self.0.lock().unwrap().focused_window = Some(id);
        Ok(())
    }
    fn send_window(&self, id: u32, workspace: &str) -> Result<(), RpcError> {
        let mut s = self.0.lock().unwrap();
        s.focused_window = None;
        if id == STUCK {
            return Err(RpcError::internal("stuck"));
        }
        let window = s.windows.iter_mut().find(|w| w.id == id).unwrap();
        window.workspace = workspace.into();
        Ok(())
    }
}

#[derive(Default)]
struct Terminals(Mutex<Vec<(Vec<String>, PathBuf)>>);

impl Spawner for Terminals {
    fn spawn(&self, argv: &[String], cwd: &Path) -> std::io::Result<i64> {
        self.0.lock().unwrap().push((argv.to_vec(), cwd.into()));
        Ok(1)
    }
}

struct Setup {
    dir: tempfile::TempDir,
    wm: Fake,
    terminals: Arc<Terminals>,
    hub: Arc<StateHub>,
    s: Arc<ProjectService>,
}

fn setup() -> Setup {
    let workspace = |name: &str, monitor, visible, focused| Workspace {
        name: name.into(),
        monitor,
        visible,
        focused,
    };
    let monitor = |id| Monitor {
        id,
        name: format!("M{id}"),
    };
    let wm = Fake(
        Arc::new(Mutex::new(Snapshot {
            monitors: vec![monitor(1), monitor(2)],
            workspaces: vec![
                workspace("1", 1, false, false),
                workspace("2", 1, true, true),
                workspace("6", 2, true, false),
            ],
            windows: vec![],
            focused_window: None,
        })),
        Arc::default(),
    );
    let dir = tempfile::tempdir().unwrap();
    let terminals = Arc::new(Terminals::default());
    let hub = Arc::new(StateHub::new());
    let s = ProjectService::new(
        Store::open_in_memory().unwrap(),
        hub.clone(),
        Box::new(wm.clone()),
        terminals.clone(),
        vec!["term".into(), "--dir={dir}".into()],
        [("comms", &["slack", "signal"][..]), ("web", &["chrome"])]
            .map(|(name, apps)| {
                let apps = apps.iter().map(|a| a.to_string()).collect();
                (name.to_owned(), Space { apps })
            })
            .into(),
        dir.path(),
    )
    .unwrap();
    s.refresh();
    Setup {
        dir,
        wm,
        terminals,
        hub,
        s,
    }
}

impl Setup {
    fn repo(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(path.join(".git")).unwrap();
        std::fs::create_dir_all(path.join("src")).unwrap();
        path.canonicalize().unwrap()
    }
    fn open(&self, path: &Path) -> OpenResult {
        self.s.open_path(path, true).unwrap()
    }
    /// What each monitor shows, the focused one starred.
    fn shown(&self) -> Vec<String> {
        let s = self.wm.0.lock().unwrap();
        [1, 2]
            .map(|id| {
                let w = s.shown_on(id).unwrap();
                format!("{}{}", if w.focused { "*" } else { "" }, w.name)
            })
            .to_vec()
    }
    fn focus_monitor(&self, id: u32) {
        let mut s = self.wm.0.lock().unwrap();
        for w in &mut s.workspaces {
            w.focused = w.visible && w.monitor == id;
        }
    }
    fn window(&self, id: u32, workspace: &str) {
        self.app_window(id, "com.mitchellh.ghostty", workspace);
    }
    fn app_window(&self, id: u32, app: &str, workspace: &str) {
        self.wm.0.lock().unwrap().windows.push(Window {
            id,
            pid: 1,
            app: app.into(),
            title: "zsh".into(),
            workspace: workspace.into(),
        });
    }
}

#[test]
fn opens_the_repository_around_a_path_once() {
    let t = setup();
    let repo = t.repo("Alpha");
    let first = t.open(&repo.join("src"));
    assert_eq!((first.launched, first.shown), (1, 0));
    t.window(7, "alpha");
    let again = t.open(&repo);
    assert_eq!((again.launched, again.shown), (0, 0));
    assert_eq!(again.project.id, first.project.id);
    let p = again.project;
    assert_eq!(
        (p.name.as_str(), p.monitor.as_deref()),
        ("Alpha", Some("M1"))
    );
    assert!(p.open && p.active);
    assert_eq!(p.windows, 1);
    let started = t.terminals.0.lock().unwrap();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].0[1], format!("--dir={}", repo.display()));
    assert_eq!(started[0].1, repo);
}

#[tokio::test]
async fn a_hand_off_runs_on_its_projects_workspace() {
    let t = setup();
    let a = t.s.open_path(&t.repo("a"), false).unwrap().project;
    t.s.open_key("1", false).unwrap();
    let worktree = t.dir.path().join("work tree");
    let command = vec!["claude".to_owned(), "--resume".to_owned()];
    HandOffTerminals(t.s.clone())
        .open(Some(a.id), worktree.clone(), command)
        .await
        .unwrap();
    assert_eq!(t.shown(), ["*a", "6"]);
    let started = t.terminals.0.lock().unwrap();
    let (argv, cwd) = &started[0];
    assert_eq!(cwd, &worktree);
    assert_eq!(argv[1], format!("--dir={}", worktree.display()));
    assert_eq!(argv[2..5], ["-e", "/bin/zsh", "-lc"]);
    assert_eq!(argv[6..], ["claude", "--resume"]);
}

#[test]
fn opens_no_terminal_unless_asked() {
    let t = setup();
    let a = t.repo("a");
    assert_eq!(t.s.open_path(&a, false).unwrap().launched, 0);
    assert!(t.terminals.0.lock().unwrap().is_empty());
}

#[test]
fn switching_changes_one_monitor_and_never_pulls_a_project_across() {
    let t = setup();
    let (a, b, c) = (t.repo("a"), t.repo("b"), t.repo("c"));
    t.open(&a);
    t.focus_monitor(2);
    t.open(&b);
    assert_eq!(t.shown(), ["a", "*b"]);
    t.s.open_key("a", true).unwrap();
    assert_eq!(t.shown(), ["*a", "b"]);
    t.open(&c);
    assert_eq!(t.shown(), ["*c", "b"]);
}

#[test]
fn home_returns_to_the_number_the_monitor_showed_last() {
    let t = setup();
    let (a, b) = (t.repo("a"), t.repo("b"));
    t.open(&a);
    let home = t.s.open_key("1", true).unwrap();
    assert!(home.project.home && home.project.active);
    assert_eq!(t.shown(), ["*2", "6"]);
    // Already there: nothing moves, and no terminal opens on Home.
    assert_eq!(t.s.open_key("1", true).unwrap().launched, 0);
    assert_eq!(t.shown(), ["*2", "6"]);
    t.focus_monitor(2);
    t.open(&b);
    t.s.open_key("1", true).unwrap();
    assert_eq!(t.shown(), ["2", "*6"]);
}

#[test]
fn home_takes_an_unused_number_where_there_is_none() {
    let t = setup();
    let a = t.repo("a");
    t.focus_monitor(2);
    t.open(&a);
    // The number is given to the other monitor.
    t.wm.0
        .lock()
        .unwrap()
        .workspaces
        .iter_mut()
        .find(|w| w.name == "6")
        .unwrap()
        .monitor = 1;
    t.s.open_key("1", true).unwrap();
    assert_eq!(t.shown(), ["2", "*3"]);
}

#[test]
fn closing_shows_the_last_hidden_project_then_home() {
    let t = setup();
    let (a, b) = (t.repo("a"), t.repo("b"));
    t.open(&a);
    t.open(&b);
    assert!(!t.s.close(None).unwrap().open);
    assert_eq!(t.shown(), ["*a", "6"]);
    t.s.close(Some("a")).unwrap();
    assert_eq!(t.shown(), ["*2", "6"]);
    assert!(t.s.close(None).is_err(), "Home cannot be closed");
}

#[test]
fn closing_on_the_other_monitor_keeps_focus_here() {
    let t = setup();
    let a = t.repo("a");
    t.open(&a);
    t.focus_monitor(2);
    t.s.close(Some("a")).unwrap();
    assert_eq!(t.shown(), ["2", "*6"]);
}

#[test]
fn reopening_a_closed_project_brings_its_windows_back() {
    let t = setup();
    let a = t.repo("a");
    t.open(&a);
    t.window(7, "a");
    t.s.close(Some("a")).unwrap();
    let again = t.open(&a);
    assert_eq!((again.shown, again.launched), (1, 0));
}

#[test]
fn previous_goes_back_and_forth_on_the_focused_monitor() {
    let t = setup();
    let (a, b) = (t.repo("a"), t.repo("b"));
    assert!(t.s.previous().unwrap().is_none());
    t.open(&a);
    t.open(&b);
    t.s.previous().unwrap().unwrap();
    assert_eq!(t.shown(), ["*a", "6"]);
    t.s.previous().unwrap().unwrap();
    assert_eq!(t.shown(), ["*b", "6"]);
    t.s.close(Some("a")).unwrap();
    // What is left before b is Home.
    assert!(t.s.previous().unwrap().unwrap().project.home);
    assert_eq!(t.shown(), ["*2", "6"]);
    t.focus_monitor(2);
    assert!(t.s.previous().unwrap().is_none());
}

#[test]
fn a_window_goes_to_the_previous_project_and_is_followed() {
    let t = setup();
    let on = |id: &str| {
        let windows = t.s.windows().unwrap();
        let window = windows.into_iter().find(|w| w.address == id);
        window.unwrap().workspace
    };
    assert!(t.s.window_to_previous(None).is_err());
    t.window(7, "2");
    t.s.focus_window("7").unwrap();
    // Nothing showed here before.
    assert!(!t.s.window_to_previous(None).unwrap());
    t.open(&t.repo("a"));
    t.open(&t.repo("b"));
    t.window(8, "b");
    t.s.focus_window("8").unwrap();

    assert!(t.s.window_to_previous(None).unwrap());
    assert_eq!(
        (on("8"), t.shown()),
        ("a".into(), vec!["*a".into(), "6".into()])
    );
    assert_eq!(t.wm.0.lock().unwrap().focused_window, Some(8));
    assert!(t.s.window_to_previous(None).unwrap());
    assert_eq!(on("8"), "b");

    // To Home, on this monitor's workspace.
    t.s.close(Some("a")).unwrap();
    assert!(t.s.window_to_previous(Some("8")).unwrap());
    assert_eq!(
        (on("8"), t.shown()),
        ("2".into(), vec!["*2".into(), "6".into()])
    );
    assert!(t.s.window_to_previous(Some("9")).is_err());
}

#[test]
fn a_window_goes_to_a_project_without_being_followed() {
    let t = setup();
    t.open(&t.repo("a"));
    t.open(&t.repo("b"));
    t.window(8, "b");
    let shown = t.shown();
    assert!(t.s.window_to_project("8", "a").unwrap());
    assert_eq!(t.s.windows().unwrap()[0].workspace, "a");
    assert_eq!(t.shown(), shown);
    assert!(!t.s.window_to_project("8", "a").unwrap());
    let unknown = strata_ipc::codes::NOT_FOUND;
    assert_eq!(t.s.window_to_project("9", "a").unwrap_err().code, unknown);
    assert_eq!(t.s.window_to_project("8", "c").unwrap_err().code, unknown);
}

#[test]
fn what_shows_while_the_focus_settles_is_not_remembered() {
    let t = setup();
    let (a, b, c) = (t.repo("a"), t.repo("b"), t.repo("c"));
    for path in [&b, &a, &c] {
        t.open(path);
    }
    t.window(7, "b");
    // macOS goes to b for a moment.
    t.wm.1.store(true, Ordering::Relaxed);
    t.wm.summon("b").unwrap();
    t.s.refresh();
    t.wm.summon("c").unwrap();
    t.wm.1.store(false, Ordering::Relaxed);
    t.s.refresh();
    assert_eq!(t.s.previous().unwrap().unwrap().project.name, "a");
}

#[test]
fn focusing_a_window_opens_its_closed_project() {
    let t = setup();
    let a = t.repo("a");
    t.open(&a);
    t.window(7, "a");
    t.s.close(Some("a")).unwrap();
    t.s.focus_window("7").unwrap();
    assert_eq!(t.shown(), ["*a", "6"]);
    let project = t.s.list().unwrap().into_iter().find(|p| p.name == "a");
    assert!(project.unwrap().open);
    let windows = t.s.windows().unwrap();
    assert!(windows[0].project.is_some());
    assert!(t.s.focus_window("8").is_err());
}

#[test]
fn forgets_only_a_closed_project_without_windows() {
    let t = setup();
    let a = t.repo("a");
    t.open(&a);
    assert!(t.s.forget("a").is_err());
    t.window(7, "a");
    t.s.close(Some("a")).unwrap();
    assert!(t.s.forget("a").is_err());
    t.wm.0.lock().unwrap().windows.clear();
    t.s.forget("a").unwrap();
    assert!(t.s.list().unwrap().iter().all(|p| p.home));
    assert!(a.exists());
    assert!(t.s.forget("1").is_err(), "Home cannot be forgotten");
}

#[test]
fn renaming_keeps_the_workspace_and_refuses_ambiguous_names() {
    let t = setup();
    let (a, b) = (t.repo("a"), t.repo("b"));
    t.open(&a);
    t.open(&b);
    let renamed = t.s.rename("b", "  Bee ").unwrap();
    assert_eq!(
        (renamed.name.as_str(), renamed.workspace.as_str()),
        ("Bee", "b")
    );
    for bad in ["a", "7", " \n"] {
        assert!(t.s.rename("Bee", bad).is_err(), "{bad:?}");
    }
    assert!(t.s.rename("1", "x").is_err(), "Home cannot be renamed");
}

#[test]
fn publishes_what_the_agents_and_the_shell_read() {
    let t = setup();
    let a = t.repo("a");
    let id = t.open(&a).project.id;
    let state = t.hub.snapshot().to_json(None);
    let projects = state["state"]["projects"].as_array().unwrap();
    assert!(projects
        .iter()
        .any(|p| p["id"] == id && p["active"] == true));
    let aerospace = &state["state"]["aerospace"];
    assert_eq!(aerospace["activeWorkspace"], "a");
    assert_eq!(aerospace["activeProject"], id);
    assert_eq!(aerospace["monitors"][0]["focused"], true);
    assert_eq!(aerospace["monitors"][0]["project"], id);
    // Home, as every numbered workspace is.
    let home = projects.iter().find(|p| p["home"] == true).unwrap();
    assert_eq!(aerospace["monitors"][1]["project"], home["id"]);
    assert_eq!(aerospace["connected"], true);
}

#[test]
fn opens_on_the_monitor_asked_for() {
    let t = setup();
    t.open(&t.repo("a"));
    t.open(&t.repo("b"));
    // Not on show: it goes there, and the focused monitor keeps its own.
    t.s.open_on("M2", "a", false).unwrap();
    assert_eq!(t.shown(), ["b", "*a"]);
    t.s.open_on("M1", "1", false).unwrap();
    assert_eq!(t.shown(), ["*2", "a"]);
    // On show on the other: focused there, not pulled across.
    t.s.open_on("M1", "a", false).unwrap();
    assert_eq!(t.shown(), ["2", "*a"]);
    assert!(t.s.open_on("M3", "a", false).is_err());
}

#[test]
fn a_terminal_opens_where_the_focus_is() {
    let t = setup();
    let a = t.repo("a");
    t.s.open_terminal_here().unwrap();
    t.s.open_path(&a, false).unwrap();
    t.s.open_terminal_here().unwrap();
    std::fs::remove_dir_all(&a).unwrap();
    t.s.open_terminal_here().unwrap();
    let started = t.terminals.0.lock().unwrap();
    let dirs: Vec<_> = started.iter().map(|(_, dir)| dir.as_path()).collect();
    assert_eq!(dirs, [t.dir.path(), a.as_path(), t.dir.path()]);
}

#[test]
fn a_space_takes_a_projects_place_and_gives_it_back() {
    let t = setup();
    t.open(&t.repo("a"));
    t.app_window(7, "slack", "special:comms");
    t.app_window(8, "signal", "special:comms");
    t.app_window(9, "chrome", "special:web");
    assert_eq!(t.s.toggle_space("comms").unwrap(), Toggled::Shown);
    assert_eq!(t.shown(), ["*special:comms", "6"]);
    // From one to the other, and back to the project, not to the first.
    assert_eq!(t.s.toggle_space("web").unwrap(), Toggled::Shown);
    assert_eq!(t.s.toggle_space("web").unwrap(), Toggled::Left);
    assert_eq!(t.shown(), ["*a", "6"]);
    // Going back only leaves a space, and never opens one.
    t.s.toggle_space("comms").unwrap();
    t.s.previous().unwrap().unwrap();
    assert_eq!(t.shown(), ["*a", "6"]);
    assert!(t.s.previous().unwrap().unwrap().project.home);

    // On show on the other monitor: focused there.
    t.s.toggle_space("comms").unwrap();
    t.focus_monitor(2);
    assert_eq!(t.s.toggle_space("comms").unwrap(), Toggled::Shown);
    assert_eq!(t.shown(), ["*special:comms", "6"]);
    // The project under it was closed.
    t.s.open_key("a", false).unwrap();
    t.s.toggle_space("comms").unwrap();
    t.s.close(Some("a")).unwrap();
    t.s.toggle_space("comms").unwrap();
    assert_eq!(t.shown(), ["*2", "6"]);
    assert!(t.s.toggle_space("nope").is_err());
}

#[test]
fn a_space_nothing_is_known_under_gives_way_to_home() {
    let t = setup();
    // As after a restart of the daemon.
    t.s.lock().history.clear();
    t.wm.summon("special:comms").unwrap();
    assert_eq!(t.s.toggle_space("comms").unwrap(), Toggled::Left);
    assert_eq!(t.shown(), ["*2", "6"]);
}

#[test]
fn a_space_opens_or_fetches_the_apps_it_lacks() {
    let t = setup();
    let opened = || -> Vec<String> {
        let started = std::mem::take(&mut *t.terminals.0.lock().unwrap());
        started
            .iter()
            .map(|(argv, _)| argv[1..].join(" "))
            .collect()
    };
    t.s.toggle_space("comms").unwrap();
    assert_eq!(opened(), ["-g -b slack", "-g -b signal"]);
    t.s.toggle_space("comms").unwrap();

    t.app_window(7, "slack", "2");
    t.app_window(8, "chrome", "special:web");
    t.app_window(9, "chrome", "2");
    t.s.toggle_space("comms").unwrap();
    assert_eq!(opened(), ["-g -b signal"]);
    // This one has a window already, so the other stays.
    t.s.toggle_space("web").unwrap();
    assert!(opened().is_empty());
    let on: Vec<_> =
        t.s.windows()
            .unwrap()
            .into_iter()
            .map(|w| w.workspace)
            .collect();
    assert_eq!(on, ["special:comms", "special:web", "2"]);
}

#[test]
fn a_window_that_cannot_be_moved_does_not_stop_a_space() {
    let t = setup();
    t.app_window(STUCK, "slack", "2");
    t.app_window(7, "signal", "2");
    assert_eq!(t.s.toggle_space("comms").unwrap(), Toggled::Shown);
    assert_eq!(t.shown(), ["*special:comms", "6"]);
    assert_eq!(t.s.windows().unwrap()[1].workspace, "special:comms");
}

#[test]
fn an_opened_app_gets_the_focus_only_while_its_space_has_it() {
    let t = setup();
    let focus = || t.wm.0.lock().unwrap().focused_window;
    assert_eq!(t.s.toggle_space("web").unwrap(), Toggled::Opening);
    assert!(!t.s.focus_opened("web").unwrap());
    // Back to the project before it is there.
    t.s.toggle_space("web").unwrap();
    t.app_window(7, "chrome", "special:web");
    assert!(t.s.focus_opened("web").unwrap());
    assert_eq!((focus(), t.shown()), (None, vec!["*2".into(), "6".into()]));
    t.s.toggle_space("web").unwrap();
    assert!(t.s.focus_opened("web").unwrap());
    assert_eq!(focus(), Some(7));
}
