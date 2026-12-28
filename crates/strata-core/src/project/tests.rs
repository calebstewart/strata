//! Projects against a mock Hyprland, a fake `/proc` and a recording
//! spawner: nothing here touches the real compositor or starts a process.

use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;

use super::*;
use crate::config::{Config, DispatchSyntax};
use crate::hypr::mock::{fake_terminal_proc, MockHyprland};
use crate::hypr::Locator;

#[derive(Default)]
struct Recorder {
    launches: StdMutex<Vec<(Vec<String>, PathBuf)>>,
}

impl Spawner for Recorder {
    fn spawn(&self, argv: &[String], cwd: &Path) -> std::io::Result<i64> {
        if argv.iter().any(|a| a == "strata-test-fail") {
            return Err(std::io::Error::other("no such program"));
        }
        let mut launches = self.launches.lock().unwrap();
        launches.push((argv.to_vec(), cwd.to_owned()));
        Ok(1000 + 10 * launches.len() as i64)
    }
}

impl Recorder {
    fn take(&self) -> Vec<(Vec<String>, PathBuf)> {
        std::mem::take(&mut *self.launches.lock().unwrap())
    }
}

struct Fixture {
    hypr: MockHyprland,
    proc_root: tempfile::TempDir,
    repo: tempfile::TempDir,
    db: tempfile::TempDir,
    spawner: Arc<Recorder>,
    hub: Arc<StateHub>,
}

impl Fixture {
    async fn new() -> Self {
        let repo = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(repo.path().join(".git")).unwrap();
        std::fs::create_dir_all(repo.path().join("src/deep")).unwrap();
        Self {
            hypr: MockHyprland::start().await,
            proc_root: tempfile::tempdir().unwrap(),
            repo,
            db: tempfile::tempdir().unwrap(),
            spawner: Arc::new(Recorder::default()),
            hub: Arc::new(StateHub::new()),
        }
    }

    /// A service as the daemon would build it. Calling this again is a
    /// daemon restart (same database).
    fn service(&self) -> Arc<ProjectService> {
        self.service_with(None)
    }

    /// The same, with a Home project at `home`. A project with nothing in
    /// it opens with a terminal, as every project did before #365 and as
    /// the tests here expect; [`Fixture::service_opening`] takes the
    /// daemon's default or another list.
    fn service_with(&self, home: Option<&Path>) -> Arc<ProjectService> {
        self.service_opening(home, Some(vec![Opener::TERMINAL]))
    }

    /// The same, with the scratch as a panel (`scratch.backend`), its
    /// sessions kept by the stand-in `tmux`. No launcher: the session is
    /// made by running the command, not through the recording spawner.
    fn service_panel(&self, tmux: &Path) -> Arc<ProjectService> {
        let mut config = Config::default();
        config.projects.first_open = vec![Opener::TERMINAL];
        config.terminal.command = vec!["alacritty".into()];
        // Not the default, systemd-run: the tests run what they are given.
        config.terminal.launcher = Vec::new();
        config.scratch.backend = crate::config::ScratchBackend::Panel;
        config.scratch.tmux = vec![
            tmux.to_string_lossy().into_owned(),
            "-L".into(),
            "strata-scratch".into(),
        ];
        ProjectService::new(
            config,
            crate::store::Store::open(&self.db.path().join("core.sqlite")).unwrap(),
            Hypr::new(Locator::Dir(self.hypr.path()), DispatchSyntax::Lua),
            self.hub.clone(),
            self.spawner.clone(),
            ProcFs::new(self.proc_root.path()),
        )
    }

    /// The same, with a project with nothing in it opening with
    /// `first_open` (`None`: the daemon's default, the agent window).
    fn service_opening(
        &self,
        home: Option<&Path>,
        first_open: Option<Vec<Opener>>,
    ) -> Arc<ProjectService> {
        let mut config = Config {
            home: home.map(|h| h.to_string_lossy().into_owned()),
            ..Config::default()
        };
        if let Some(first_open) = first_open {
            config.projects.first_open = first_open;
        }
        config.terminal.command = vec!["alacritty".into()];
        config.terminal.launcher = vec!["systemd-run".into(), "--user".into(), "--scope".into()];
        config.terminal.restore_commands = vec!["nvim".into()];
        ProjectService::new(
            config,
            crate::store::Store::open(&self.db.path().join("core.sqlite")).unwrap(),
            Hypr::new(Locator::Dir(self.hypr.path()), DispatchSyntax::Lua),
            self.hub.clone(),
            self.spawner.clone(),
            ProcFs::new(self.proc_root.path()),
        )
    }

    fn repo_path(&self) -> PathBuf {
        self.repo.path().canonicalize().unwrap()
    }

    /// The terminal a launch produced appears, with a shell in `cwd`.
    fn appear(&self, address: &str, pid: i64, workspace: &str, cwd: &Path, x: i32) {
        fake_terminal_proc(self.proc_root.path(), pid, pid + 1, cwd, None);
        self.hypr
            .add_client(address, "Alacritty", pid, workspace, x);
    }
}

#[tokio::test]
async fn new_project_gets_a_workspace_and_a_terminal() {
    let f = Fixture::new().await;
    let service = f.service();

    // Opening from a subdirectory finds the repository root.
    let result = service
        .open_path(&f.repo_path().join("src/deep"))
        .await
        .unwrap();
    let ws = result.project.workspace.clone();
    assert_eq!(result.project.path, f.repo_path().to_string_lossy());
    assert_eq!(result.launched, 1);
    assert_eq!(f.hypr.active_workspace(), ws);
    assert!(result.project.open);

    // Opening again before the terminal maps: no second terminal, and no
    // focus dispatch for the already-focused workspace (which
    // `binds:workspace_back_and_forth` would turn into a switch away).
    let before = f.hypr.dispatches().len();
    let again = service.open_path(&f.repo_path()).await.unwrap();
    assert_eq!(again.launched, 0);
    assert_eq!(f.hypr.dispatches().len(), before);

    let launches = f.spawner.take();
    assert_eq!(launches.len(), 1);
    let (argv, cwd) = &launches[0];
    assert_eq!(cwd, &f.repo_path());
    assert_eq!(argv[..3], ["systemd-run", "--user", "--scope"]);
    // In a scope named for the terminal's desktop id (palette/launch.rs).
    assert!(
        argv[3].starts_with("--unit=app-strata-Alacritty-"),
        "{argv:?}"
    );
    assert_eq!(argv[4..6], ["--", "alacritty"]);
    assert_eq!(
        argv[6..],
        [
            "--working-directory".to_owned(),
            f.repo_path().to_string_lossy().into_owned()
        ]
    );

    // Its window shows up and is saved for the project.
    f.appear("0xa1", 1010, &ws, &f.repo_path().join("src"), 0);
    service.refresh_logged().await;
    let rows = store::terminals(&service.store.conn()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].window_address.as_deref(), Some("0xa1"));
    assert_eq!(rows[0].cwd, f.repo_path().join("src").to_string_lossy());

    // Opening again only focuses: no second terminal.
    f.hypr.state.lock().unwrap().active_workspace = "1".into();
    let again = service.open_path(&f.repo_path()).await.unwrap();
    assert_eq!(again.launched, 0);
    assert_eq!(f.hypr.active_workspace(), ws);
}

#[tokio::test]
async fn launched_terminal_is_pulled_onto_its_workspace() {
    let f = Fixture::new().await;
    let service = f.service();
    let ws = service
        .open_path(&f.repo_path())
        .await
        .unwrap()
        .project
        .workspace;
    // The user switched away before the window mapped.
    f.appear("0xa1", 1010, "3", &f.repo_path(), 0);
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xa1").as_deref(), Some(ws.as_str()));
    assert!(f
        .hypr
        .dispatches()
        .iter()
        .any(|d| d.contains(r#"window = "address:0xa1""#) && d.contains("follow = false")));
}

#[tokio::test]
async fn close_hides_and_open_shows() {
    let f = Fixture::new().await;
    let service = f.service();
    let ws = service
        .open_path(&f.repo_path())
        .await
        .unwrap()
        .project
        .workspace;
    f.appear("0xa1", 1010, &ws, &f.repo_path(), 0);
    f.hypr
        .add_client("0xb1", "chromium-browser", 2000, &ws, 900);
    service.refresh_logged().await;

    let closed = service.close(None).await.unwrap();
    assert!(!closed.open);
    assert_eq!(closed.windows, 2, "parked windows still count");
    let park = format!("special:strata-hidden-{ws}");
    assert_eq!(f.hypr.workspace_of("0xa1").as_deref(), Some(park.as_str()));
    assert_eq!(f.hypr.workspace_of("0xb1").as_deref(), Some(park.as_str()));
    // Hiding is not closing: the terminal is still saved and live.
    let rows = store::terminals(&service.store.conn()).unwrap();
    assert_eq!(rows[0].window_address.as_deref(), Some("0xa1"));

    let opened = service.open_key(&ws).await.unwrap();
    assert_eq!((opened.shown, opened.launched), (2, 0));
    assert_eq!(f.hypr.workspace_of("0xa1").as_deref(), Some(ws.as_str()));
    assert_eq!(f.hypr.workspace_of("0xb1").as_deref(), Some(ws.as_str()));
    assert_eq!(f.hypr.active_workspace(), ws);
}

#[tokio::test]
async fn terminals_are_restored_after_a_reboot() {
    let f = Fixture::new().await;
    let ws = {
        let service = f.service();
        let ws = service
            .open_path(&f.repo_path())
            .await
            .unwrap()
            .project
            .workspace;
        f.spawner.take();
        // Two terminals: the right-hand one in src/ running nvim.
        f.appear("0xa1", 1010, &ws, &f.repo_path(), 0);
        let src = f.repo_path().join("src");
        std::fs::write(src.join("main.rs"), "").unwrap();
        fake_terminal_proc(
            f.proc_root.path(),
            1020,
            1021,
            &src,
            Some((1022, &["nvim", "main.rs"])),
        );
        f.hypr.add_client("0xa2", "Alacritty", 1020, &ws, 900);
        service.refresh_logged().await;
        ws
    };

    // Reboot: the daemon starts afresh and the old windows are gone. An
    // unrelated terminal elsewhere happens to get a saved address back.
    f.hypr.remove_client("0xa1");
    f.hypr.remove_client("0xa2");
    f.hypr.add_client("0xa1", "Alacritty", 5000, "1", 0);
    let service = f.service();
    let result = service.open_key(&ws).await.unwrap();
    assert_eq!(result.launched, 2);
    let launches = f.spawner.take();
    let repo = f.repo_path().to_string_lossy().into_owned();
    let src = f.repo_path().join("src").to_string_lossy().into_owned();
    // In column order, the second with its command.
    assert_eq!(launches[0].0[6..], ["--working-directory".to_owned(), repo]);
    assert_eq!(
        launches[1].0[6..8],
        ["--working-directory".to_owned(), src.clone()]
    );
    assert_eq!(
        launches[1].0[launches[1].0.len() - 2..],
        ["nvim".to_owned(), format!("{src}/main.rs")]
    );

    // The restored windows claim the saved rows rather than adding new ones.
    f.appear("0xc1", 1010, &ws, &f.repo_path(), 0);
    f.appear("0xc2", 1020, &ws, &f.repo_path().join("src"), 900);
    service.refresh_logged().await;
    let rows = store::terminals(&service.store.conn()).unwrap();
    let addresses: Vec<_> = rows.iter().map(|r| r.window_address.clone()).collect();
    assert_eq!(
        addresses,
        [Some("0xc1".to_owned()), Some("0xc2".to_owned())]
    );

    // Opening once more restores nothing.
    assert_eq!(service.open_key(&ws).await.unwrap().launched, 0);
}

#[tokio::test]
async fn closed_terminals_are_forgotten_unless_hyprland_goes_away() {
    let f = Fixture::new().await;
    let service = f.service();
    let ws = service
        .open_path(&f.repo_path())
        .await
        .unwrap()
        .project
        .workspace;
    f.appear("0xa1", 1010, &ws, &f.repo_path(), 0);
    f.appear("0xa2", 1020, &ws, &f.repo_path(), 900);
    service.refresh_logged().await;

    let past = |inner: &mut Inner| {
        for at in inner.removals.values_mut() {
            *at = Instant::now().checked_sub(REMOVAL_GRACE * 2).unwrap();
        }
    };

    // The user closes one terminal: forgotten after the grace period.
    f.hypr.remove_client("0xa1");
    service.refresh_logged().await;
    past(&mut *service.inner.lock().await);
    service.housekeeping().await;
    assert_eq!(store::terminals(&service.store.conn()).unwrap().len(), 1);

    // The compositor exits: windows close, then the socket drops. Kept.
    f.hypr.remove_client("0xa2");
    service.refresh_logged().await;
    {
        let mut inner = service.inner.lock().await;
        inner.connected = false;
        inner.removals.clear();
    }
    service.housekeeping().await;
    assert_eq!(store::terminals(&service.store.conn()).unwrap().len(), 1);
}

#[tokio::test]
async fn the_agent_window_opens_an_empty_project_without_a_terminal() {
    let f = Fixture::new().await;
    let service = f.service();
    let ws = service
        .open_path(&f.repo_path())
        .await
        .unwrap()
        .project
        .workspace;
    f.appear("0xa1", 1010, &ws, &f.repo_path(), 0);
    service.refresh_logged().await;
    f.spawner.take();

    // The user closes the project's last terminal and it is forgotten: the
    // workspace is empty and nothing is saved.
    f.hypr.remove_client("0xa1");
    service.refresh_logged().await;
    for at in service.inner.lock().await.removals.values_mut() {
        *at = Instant::now().checked_sub(REMOVAL_GRACE * 2).unwrap();
    }
    service.housekeeping().await;
    assert!(store::terminals(&service.store.conn()).unwrap().is_empty());

    // The agent window opens the project (`"terminal": false`): no terminal
    // beside it.
    let opened = service.open_key_with(&ws, false).await.unwrap();
    assert_eq!(opened.launched, 0);
    assert!(f.spawner.take().is_empty());
    assert_eq!(f.hypr.active_workspace(), ws);

    // Opening it any other way still starts one at its root.
    let opened = service.open_key(&ws).await.unwrap();
    assert_eq!(opened.launched, 1);
    let launches = f.spawner.take();
    assert_eq!(launches.len(), 1);
    assert_eq!(launches[0].1, f.repo_path());
}

#[tokio::test]
async fn events_drive_refreshes_and_state() {
    let f = Fixture::new().await;
    let service = f.service();
    let ws = service
        .open_path(&f.repo_path())
        .await
        .unwrap()
        .project
        .workspace;

    let (tx, rx) = mpsc::channel(16);
    tokio::spawn(crate::hypr::events::run(Locator::Dir(f.hypr.path()), tx));
    tokio::spawn(service.clone().run(rx));
    for _ in 0..100 {
        if f.hypr.has_event_listener() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let (mut updates, _) = f.hub.subscribe();
    f.appear("0xa1", 1010, &ws, &f.repo_path(), 0);
    f.hypr
        .emit(&format!("openwindow>>a1,{ws},Alacritty,Alacritty"));
    let projects = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let update = updates.recv().await.unwrap();
            if update.part == "projects" && update.value[0]["terminals"] == json!(1) {
                return update.value;
            }
        }
    })
    .await
    .expect("no state update after openwindow");
    assert_eq!(projects[0]["windows"], json!(1));
    assert_eq!(projects[0]["active"], json!(true));

    let hypr_part = f.hub.snapshot().parts["hyprland"].clone();
    assert_eq!(hypr_part["connected"], json!(true));
    assert_eq!(hypr_part["activeWorkspace"], json!(ws));
}

/// Polls the `hyprland` state part until `pred` holds.
async fn wait_for_hyprland(
    hub: &StateHub,
    pred: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let hyprland = hub.snapshot().parts["hyprland"].clone();
            if pred(&hyprland) {
                return hyprland;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the hyprland part never matched")
}

#[tokio::test]
async fn title_and_focus_events_update_state_without_a_refresh() {
    let f = Fixture::new().await;
    let service = f.service();
    let ws = service
        .open_path(&f.repo_path())
        .await
        .unwrap()
        .project
        .workspace;
    f.appear("0xa1", 1010, &ws, &f.repo_path(), 0);
    f.hypr
        .add_client("0xb1", "chromium-browser", 2000, &ws, 900);
    f.hypr.state.lock().unwrap().active_window = Some("0xa1".into());

    let (tx, rx) = mpsc::channel(16);
    tokio::spawn(crate::hypr::events::run(Locator::Dir(f.hypr.path()), tx));
    tokio::spawn(service.clone().run(rx));
    for _ in 0..100 {
        if f.hypr.has_event_listener() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Let the start-up refreshes settle, then count requests from here.
    wait_for_hyprland(&f.hub, |h| h["activeWindow"]["address"] == json!("0xa1")).await;
    tokio::time::sleep(DEBOUNCE * 3).await;
    let baseline = f.hypr.requests();

    // A shell retitles its window on every prompt: applied from the event.
    f.hypr.emit("windowtitlev2>>a1,~/src, with a comma");
    let h = wait_for_hyprland(&f.hub, |h| {
        h["activeWindow"]["title"] == json!("~/src, with a comma")
    })
    .await;
    let project_id = service.list().await.unwrap()[0].id;
    assert_eq!(h["activeProject"], json!(project_id));
    // Project time follows the same project (#247).
    let focused = service.focus_time().focused().unwrap();
    assert_eq!(focused.project, Some(project_id));
    assert!(focused.name.is_some());

    // Focus moves within the workspace, a background window retitles, then
    // nothing is focused.
    f.hypr.emit("activewindowv2>>b1");
    wait_for_hyprland(&f.hub, |h| {
        h["activeWindow"]["class"] == json!("chromium-browser")
    })
    .await;
    f.hypr.emit("windowtitlev2>>a1,nvim");
    f.hypr.emit("activewindowv2>>");
    wait_for_hyprland(&f.hub, |h| h["activeWindow"].is_null()).await;
    let windows = service.windows().await.unwrap();
    let a1 = windows.iter().find(|w| w.address == "0xa1").unwrap();
    assert_eq!(a1.title, "nvim");

    tokio::time::sleep(DEBOUNCE * 3).await;
    assert_eq!(
        f.hypr.requests(),
        baseline,
        "title/focus events queried Hyprland"
    );

    // A new window is focused as it opens: the focus event comes before the
    // refresh has read the window, and must not publish it as null.
    f.hypr.emit("activewindowv2>>a1");
    wait_for_hyprland(&f.hub, |h| h["activeWindow"]["address"] == json!("0xa1")).await;
    f.hypr.add_client("0xc1", "Alacritty", 3000, &ws, 1800);
    f.hypr.state.lock().unwrap().active_window = Some("0xc1".into());
    let (mut updates, _) = f.hub.subscribe();
    f.hypr
        .emit(&format!("openwindow>>c1,{ws},Alacritty,Alacritty"));
    f.hypr.emit("activewindowv2>>c1");
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let update = updates.recv().await.unwrap();
            if update.part != "hyprland" {
                continue;
            }
            let window = &update.value["activeWindow"];
            assert!(!window.is_null(), "a known window was published as null");
            if window["address"] == json!("0xc1") {
                break;
            }
        }
    })
    .await
    .expect("the new window never became active");
    let baseline = f.hypr.requests();

    // Structural events still refresh.
    f.hypr.emit(&format!("movewindowv2>>a1,{ws},{ws}"));
    tokio::time::timeout(Duration::from_secs(5), async {
        while f.hypr.requests() == baseline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("movewindowv2 did not refresh");
}

/// Three git repositories: the fixture's own and two more.
fn three_repos(f: &Fixture) -> (Vec<tempfile::TempDir>, Vec<PathBuf>) {
    let others: Vec<tempfile::TempDir> = (0..2)
        .map(|_| {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(dir.path().join(".git")).unwrap();
            dir
        })
        .collect();
    let paths = std::iter::once(f.repo_path())
        .chain(others.iter().map(|d| d.path().canonicalize().unwrap()))
        .collect();
    (others, paths)
}

async fn colours(service: &ProjectService) -> BTreeMap<i64, Option<u32>> {
    service
        .list()
        .await
        .unwrap()
        .iter()
        .map(|p| (p.id, p.color))
        .collect()
}

#[tokio::test]
async fn open_projects_keep_their_colour_across_restarts() {
    let f = Fixture::new().await;
    let (_keep, paths) = three_repos(&f);

    // Colours follow the order projects are opened in.
    let service = f.service();
    let mut ids = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        let project = service.open_path(path).await.unwrap().project;
        assert_eq!(project.color, Some(i as u32));
        ids.push(project.id);
    }
    // The state stream carries them, whatever order it lists projects in.
    let part = f.hub.snapshot().parts["projects"].clone();
    for (i, id) in ids.iter().enumerate() {
        let entry = part
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == json!(id))
            .unwrap();
        assert_eq!(entry["color"], json!(i));
    }

    // Close the middle one, then restart: the two open projects keep their
    // colours and the closed one has none.
    service.close(Some(&ids[1].to_string())).await.unwrap();
    drop(service);
    let service = f.service();
    assert_eq!(
        colours(&service).await,
        BTreeMap::from([(ids[0], Some(0)), (ids[1], None), (ids[2], Some(2))])
    );
    // Reopening it takes the lowest free colour, and the others stay.
    let reopened = service.open_key(&ids[1].to_string()).await.unwrap();
    assert_eq!(reopened.project.color, Some(1));
    assert_eq!(
        colours(&service).await,
        BTreeMap::from([(ids[0], Some(0)), (ids[1], Some(1)), (ids[2], Some(2))])
    );
}

#[tokio::test]
async fn closing_frees_a_colour_and_reopening_takes_the_lowest_free_one() {
    let f = Fixture::new().await;
    let (_keep, paths) = three_repos(&f);
    let service = f.service();
    let mut ids = Vec::new();
    for path in &paths {
        ids.push(service.open_path(path).await.unwrap().project.id);
    }

    // Close the first two: colours 0 and 1 are free, 2 stays held.
    let a = service.close(Some(&ids[0].to_string())).await.unwrap();
    service.close(Some(&ids[1].to_string())).await.unwrap();
    assert_eq!(a.color, None, "a closed project has no colour");
    assert_eq!(
        colours(&service).await,
        BTreeMap::from([(ids[0], None), (ids[1], None), (ids[2], Some(2))])
    );
    // The closed project's entry in the state stream says null too.
    let part = f.hub.snapshot().parts["projects"].clone();
    let entry = part
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == json!(ids[0]))
        .unwrap();
    assert_eq!(entry["color"], json!(null));

    // They reopen in the other order and take the lowest free colours, so
    // the second project now holds 0.
    let b = service.open_key(&ids[1].to_string()).await.unwrap().project;
    let a = service.open_key(&ids[0].to_string()).await.unwrap().project;
    assert_eq!((b.color, a.color), (Some(0), Some(1)));

    // No two open projects share a colour.
    let mut open: Vec<u32> = colours(&service).await.into_values().flatten().collect();
    open.sort();
    open.dedup();
    assert_eq!(open.len(), 3);
}

#[tokio::test]
async fn colours_of_closed_projects_are_freed_at_startup() {
    let f = Fixture::new().await;
    let (_keep, paths) = three_repos(&f);
    let service = f.service();
    let a = service.open_path(&paths[0]).await.unwrap().project;
    let b = service.open_path(&paths[1]).await.unwrap().project;
    // Simulate a database from before colours were freed on close: the
    // closed project still holds one.
    service.close(Some(&b.id.to_string())).await.unwrap();
    service
        .store
        .conn()
        .execute("UPDATE projects SET color = 5 WHERE id = ?1", [b.id])
        .unwrap();
    drop(service);

    let service = f.service();
    assert_eq!(
        colours(&service).await,
        BTreeMap::from([(a.id, Some(0)), (b.id, None)])
    );
}

#[tokio::test]
async fn hyprland_missing_is_a_clean_error() {
    let f = Fixture::new().await;
    let service = ProjectService::new(
        Config::default(),
        crate::store::Store::open_in_memory().unwrap(),
        Hypr::new(
            Locator::Dir(f.db.path().join("nowhere")),
            DispatchSyntax::Lua,
        ),
        f.hub.clone(),
        f.spawner.clone(),
        ProcFs::new(f.proc_root.path()),
    );
    let err = service.open_path(&f.repo_path()).await.unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::HYPRLAND_UNAVAILABLE);
    assert!(f.spawner.take().is_empty());
}

#[test]
fn project_root_rejects_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("f");
    std::fs::write(&file, "").unwrap();
    assert!(project_root(&file).is_err());
    assert!(project_root(&dir.path().join("missing")).is_err());
    assert_eq!(
        project_root(dir.path()).unwrap(),
        dir.path().canonicalize().unwrap()
    );
}

#[tokio::test]
async fn a_command_terminal_opens_on_its_project_workspace() {
    let f = Fixture::new().await;
    let service = f.service();
    let root = f.repo_path();
    let project = service.open_path(&root).await.unwrap().project;
    f.spawner.take();
    let ws = project.workspace.clone();
    f.hypr.state.lock().unwrap().active_workspace = "1".into();

    // The project is focused and the terminal starts in `cwd`, running the
    // command and then a shell. It is the project's only launch: no fresh
    // terminal beside it.
    let cwd = root.join("src");
    let command = vec!["claude".to_owned(), "--resume".to_owned(), "abc".to_owned()];
    service
        .open_terminal(Some(project.id), &cwd, &command)
        .await
        .unwrap();
    assert_eq!(f.hypr.active_workspace(), ws);
    let launches = f.spawner.take();
    assert_eq!(launches.len(), 1);
    let (argv, at) = &launches[0];
    assert_eq!(at, &cwd);
    assert_eq!(
        argv[5..],
        [
            "alacritty",
            "--working-directory",
            &cwd.to_string_lossy(),
            "-e",
            "sh",
            "-c",
            r#""$@"; exec "${SHELL:-/bin/sh}""#,
            "strata-command",
            "claude",
            "--resume",
            "abc",
        ]
    );

    // Its window lands on the project's workspace even if it maps
    // elsewhere.
    f.appear("0xb1", 1010, "1", &cwd, 0);
    service.refresh_logged().await;
    let rows = store::terminals(&service.store.conn()).unwrap();
    assert!(rows
        .iter()
        .any(|r| r.window_address.as_deref() == Some("0xb1") && r.project_id == project.id));

    // Outside every project, it just starts.
    service.open_terminal(None, &root, &command).await.unwrap();
    assert_eq!(f.spawner.take().len(), 1);
}

#[tokio::test]
async fn a_design_window_is_moved_to_its_agents_project_once() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    f.spawner.take();
    let agent = "claude-code:s1";
    f.hub.set(
        "designs",
        json!({ agent: {"agent": agent, "project": project.id, "path": "a.html"} }),
    );
    let viewer = |address: &str, title: &str| {
        f.hypr.state.lock().unwrap().clients.push(json!({
            "address": address, "mapped": true, "class": "org.quickshell", "pid": 77,
            "title": "Settings", "initialTitle": title, "at": [0, 0],
            "workspace": {"address": "1", "id": 1, "name": "1"},
        }));
    };

    // One open before strata-core (restarting) saw the window list stays
    // where it is.
    viewer("0xd0", &format!("strata-design:{agent}"));
    let service = f.service();
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xd0").as_deref(), Some("1"));

    // One that maps later goes to the project's workspace, without focus;
    // a window with another title, or for an agent with no design, stays.
    let dispatches = f.hypr.dispatches().len();
    viewer("0xd1", &format!("strata-design:{agent}"));
    viewer("0xd2", "strata-design:claude-code:other");
    viewer("0xd3", "Settings");
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0xd1").as_deref(),
        Some(project.workspace.as_str())
    );
    for stays in ["0xd2", "0xd3"] {
        assert_eq!(f.hypr.workspace_of(stays).as_deref(), Some("1"), "{stays}");
    }
    let sent = &f.hypr.dispatches()[dispatches..];
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("follow = false"));

    // Moved by the user afterwards, it stays where they put it.
    f.hypr.state.lock().unwrap().clients[1]["workspace"] =
        json!({"address": "1", "id": 1, "name": "1"});
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xd1").as_deref(), Some("1"));

    // A project that is closed gets it with its other hidden windows.
    service.close(Some(&project.id.to_string())).await.unwrap();
    viewer("0xd4", &format!("strata-design:{agent}"));
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0xd4"),
        Some(format!("special:strata-hidden-{}", project.workspace))
    );
}

#[tokio::test]
async fn an_agent_window_is_moved_to_its_project_once() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    f.spawner.take();
    service.refresh_logged().await;
    let title = format!("Agents · {}", project.workspace);
    let window = |address: &str, title: &str, workspace: &str| {
        f.hypr.state.lock().unwrap().clients.push(json!({
            "address": address, "mapped": true, "class": "org.quickshell", "pid": 77,
            "title": title, "initialTitle": title, "at": [0, 0],
            "workspace": {"address": workspace, "id": -98, "name": workspace},
        }));
    };

    // The bind pressed while comms is shown over the project: the window
    // maps in comms, with focus. It goes to the project's workspace and
    // keeps focus there, which hides comms.
    let dispatches = f.hypr.dispatches().len();
    window("0xa1", &title, "special:comms");
    f.hypr.state.lock().unwrap().active_window = Some("0xa1".into());
    // Another project's title, or none, stays where it maps.
    window("0xa2", "Agents · elsewhere", "special:comms");
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0xa1").as_deref(),
        Some(project.workspace.as_str())
    );
    assert_eq!(
        f.hypr.workspace_of("0xa2").as_deref(),
        Some("special:comms")
    );
    let sent = &f.hypr.dispatches()[dispatches..];
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[0].contains("follow = false"), "{sent:?}");
    assert_eq!(sent[1], r#"hl.dsp.focus({ window = "address:0xa1" })"#);

    // Moved by the user afterwards, it stays where they put it.
    f.hypr.state.lock().unwrap().clients[0]["workspace"] =
        json!({"address": "1", "id": 1, "name": "1"});
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xa1").as_deref(), Some("1"));

    // One that maps without focus is moved, and focus stays where it is.
    let dispatches = f.hypr.dispatches().len();
    window("0xa3", &title, "special:research");
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0xa3").as_deref(),
        Some(project.workspace.as_str())
    );
    assert_eq!(f.hypr.dispatches().len(), dispatches + 1);

    // A project that is closed gets it with its other hidden windows,
    // without focus.
    service.close(Some(&project.id.to_string())).await.unwrap();
    let dispatches = f.hypr.dispatches().len();
    window("0xa4", &title, "1");
    f.hypr.state.lock().unwrap().active_window = Some("0xa4".into());
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0xa4"),
        Some(format!("special:strata-hidden-{}", project.workspace))
    );
    assert_eq!(f.hypr.dispatches().len(), dispatches + 1);
}

#[tokio::test]
async fn a_project_has_a_default_mode_but_never_bypass() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    assert_eq!(project.default_permission_mode, None);
    let key = project.workspace.clone();

    let set = service.set_default_mode(&key, Some("auto")).await.unwrap();
    assert_eq!(set.default_permission_mode.as_deref(), Some("auto"));
    // Published, and kept across a restart.
    let part = &f.hub.snapshot().parts["projects"];
    assert_eq!(part[0]["defaultPermissionMode"], "auto");
    let service = f.service();
    let listed = service.list().await.unwrap();
    assert_eq!(listed[0].default_permission_mode.as_deref(), Some("auto"));

    // Bypass is refused, and leaves the default as it was.
    let err = service
        .set_default_mode(&project.id.to_string(), Some("bypassPermissions"))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    assert!(
        err.message.contains("cannot be a project's default"),
        "{}",
        err.message
    );
    let err = service
        .set_default_mode(&key, Some("sideways"))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    let err = service
        .set_default_mode("nope", Some("plan"))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::NOT_FOUND);
    let listed = service.list().await.unwrap();
    assert_eq!(listed[0].default_permission_mode.as_deref(), Some("auto"));

    // Cleared, by null or `none`.
    service.set_default_mode(&key, Some("plan")).await.unwrap();
    let cleared = service.set_default_mode(&key, Some("none")).await.unwrap();
    assert_eq!(cleared.default_permission_mode, None);
    service.set_default_mode(&key, Some("plan")).await.unwrap();
    let cleared = service.set_default_mode(&key, None).await.unwrap();
    assert_eq!(cleared.default_permission_mode, None);
}

/// A scratch terminal window (#258), as strata starts it: its own class and
/// the title naming whose it is (`key`: a project's workspace, or "").
fn add_scratch(f: &Fixture, address: &str, key: &str, workspace: &str) {
    f.hypr.state.lock().unwrap().clients.push(json!({
        "address": address, "mapped": true, "class": "strata-scratch", "pid": 4242,
        "title": "~/src", "initialTitle": format!("strata-scratch:{key}"),
        "at": [100, 50], "size": [800, 400],
        "workspace": {"address": workspace, "id": -1, "name": workspace},
    }));
}

#[tokio::test]
async fn a_scratch_starts_in_the_project_and_toggles_in_and_out_of_hiding() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    let ws = project.workspace.clone();
    f.spawner.take();

    // The first toggle starts it at the project's root, with its class and
    // title; a second one before it maps starts nothing more.
    let result = service.toggle_scratch().await.unwrap();
    assert_eq!(
        result,
        scratch::ToggleResult {
            shown: true,
            project: Some(project.id),
            started: true
        }
    );
    assert!(service.toggle_scratch().await.unwrap().shown);
    let launches = f.spawner.take();
    assert_eq!(launches.len(), 1);
    let (argv, cwd) = &launches[0];
    assert_eq!(cwd, &f.repo_path());
    assert!(
        argv[3].starts_with("--unit=app-strata-Alacritty-"),
        "{argv:?}"
    );
    let root = f.repo_path().to_string_lossy().into_owned();
    assert_eq!(
        argv[5..],
        [
            "alacritty",
            "--class",
            "strata-scratch",
            "-T",
            &format!("strata-scratch:{ws}"),
            "--working-directory",
            &root,
        ]
    );

    // It maps on the workspace and is published with its box; it is not
    // one of the project's terminals, windows, or listed windows.
    add_scratch(&f, "0x5c", &ws, &ws);
    service.refresh_logged().await;
    let part = f.hub.snapshot().parts["scratch"].clone();
    assert_eq!(part["shown"], json!(true));
    assert_eq!(part["project"], json!(project.id));
    assert_eq!(
        part["box"],
        json!({"x": 100, "y": 50, "width": 800, "height": 400})
    );
    assert!(service
        .windows()
        .await
        .unwrap()
        .iter()
        .all(|w| w.address != "0x5c"));
    assert!(store::terminals(&service.store.conn())
        .unwrap()
        .iter()
        .all(|r| r.window_address.as_deref() != Some("0x5c")));
    let info = service.list().await.unwrap();
    assert_eq!(info.iter().find(|p| p.id == project.id).unwrap().windows, 0);

    // Toggling hides it; toggling again brings it back and focuses it.
    assert!(!service.toggle_scratch().await.unwrap().shown);
    assert_eq!(
        f.hypr.workspace_of("0x5c").as_deref(),
        Some(scratch::SCRATCH_WORKSPACE)
    );
    assert_eq!(f.hub.snapshot().parts["scratch"], json!({"shown": false}));
    let result = service.toggle_scratch().await.unwrap();
    assert!(result.shown && !result.started);
    assert_eq!(f.hypr.workspace_of("0x5c").as_deref(), Some(ws.as_str()));
    assert_eq!(
        f.hypr.state.lock().unwrap().active_window.as_deref(),
        Some("0x5c")
    );
    assert!(f.spawner.take().is_empty());

    // Switching workspace hides it.
    f.hypr.state.lock().unwrap().active_workspace = "1".into();
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0x5c").as_deref(),
        Some(scratch::SCRATCH_WORKSPACE)
    );

    // `scratch.hide` with nothing shown does nothing.
    let before = f.hypr.dispatches().len();
    service.hide_scratch().await.unwrap();
    assert_eq!(f.hypr.dispatches().len(), before);
}

#[tokio::test]
async fn outside_a_project_and_over_a_space_the_shared_scratch_shows() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    f.spawner.take();

    // Over comms, even with a project behind it: the shared one, in $HOME.
    f.hypr.state.lock().unwrap().special = "special:comms".into();
    let result = service.toggle_scratch().await.unwrap();
    assert_eq!(result.project, None);
    let launches = f.spawner.take();
    assert!(launches[0].0.contains(&"strata-scratch:".to_owned()));
    let home = std::env::var("HOME").unwrap();
    assert_eq!(launches[0].1, PathBuf::from(&home));

    // Once it exists it is shown over the space, and stays while it is.
    add_scratch(&f, "0x5d", "", scratch::SCRATCH_WORKSPACE);
    service.refresh_logged().await;
    service.toggle_scratch().await.unwrap();
    assert_eq!(
        f.hypr.workspace_of("0x5d").as_deref(),
        Some("special:comms")
    );
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0x5d").as_deref(),
        Some("special:comms")
    );

    // Closing comms hides it.
    f.hypr.state.lock().unwrap().special = String::new();
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0x5d").as_deref(),
        Some(scratch::SCRATCH_WORKSPACE)
    );

    // The project's own scratch, shown, hides when comms opens over it.
    add_scratch(&f, "0x5e", &project.workspace, &project.workspace);
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0x5e").as_deref(),
        Some(project.workspace.as_str())
    );
    f.hypr.state.lock().unwrap().special = "special:comms".into();
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0x5e").as_deref(),
        Some(scratch::SCRATCH_WORKSPACE)
    );
}

#[tokio::test]
async fn closing_a_project_hides_its_scratch_and_focusing_one_shows_it() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    let ws = project.workspace.clone();
    f.appear("0xa1", 1010, &ws, &f.repo_path(), 0);
    add_scratch(&f, "0x5c", &ws, &ws);
    service.refresh_logged().await;

    // The terminal is parked with the project; the scratch is hidden with
    // the scratches, so reopening the project does not bring it back.
    service.close(Some(&ws)).await.unwrap();
    assert_eq!(
        f.hypr.workspace_of("0xa1"),
        Some(format!("special:strata-hidden-{ws}"))
    );
    assert_eq!(
        f.hypr.workspace_of("0x5c").as_deref(),
        Some(scratch::SCRATCH_WORKSPACE)
    );
    f.hypr.state.lock().unwrap().active_workspace = "1".into();
    service.open_key(&ws).await.unwrap();
    assert_eq!(
        f.hypr.workspace_of("0x5c").as_deref(),
        Some(scratch::SCRATCH_WORKSPACE)
    );

    // `window.focus` on it (an agent in it wants attention) opens its
    // project and shows it there.
    service.close(Some(&ws)).await.unwrap();
    f.hypr.state.lock().unwrap().active_workspace = "1".into();
    service.focus_window("0x5c").await.unwrap();
    assert_eq!(f.hypr.active_workspace(), ws);
    assert_eq!(f.hypr.workspace_of("0x5c").as_deref(), Some(ws.as_str()));
    assert_eq!(
        f.hypr.state.lock().unwrap().active_window.as_deref(),
        Some("0x5c")
    );
}

#[tokio::test]
async fn a_scratch_that_maps_after_a_switch_does_not_stay_on_another_project() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    service.toggle_scratch().await.unwrap();

    // The user switched away before it mapped: it maps on workspace 1,
    // which is in front, but it is the project's, so it hides.
    f.hypr.state.lock().unwrap().active_workspace = "1".into();
    add_scratch(&f, "0x5c", &project.workspace, "1");
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0x5c").as_deref(),
        Some(scratch::SCRATCH_WORKSPACE)
    );

    // The shared one may be in front anywhere.
    add_scratch(&f, "0x5d", "", "1");
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0x5d").as_deref(), Some("1"));
}

#[tokio::test]
async fn an_agent_in_a_hidden_scratch_is_revealed_and_notifies_as_its_project() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    let ws = project.workspace.clone();
    // The scratch's Alacritty (4242), its shell (4243) and an agent in it.
    fake_terminal_proc(
        f.proc_root.path(),
        4242,
        4243,
        &f.repo_path(),
        Some((4300, &["claude"])),
    );
    add_scratch(&f, "0x5c", &ws, scratch::SCRATCH_WORKSPACE);
    f.hypr.state.lock().unwrap().active_workspace = "1".into();
    service.refresh_logged().await;

    // The public list leaves it out; the full one has it, as its project's,
    // although it is hidden.
    assert!(service
        .windows()
        .await
        .unwrap()
        .iter()
        .all(|w| w.address != "0x5c"));
    let all = service.all_windows().await.unwrap();
    let scratch = all.iter().find(|w| w.address == "0x5c").unwrap();
    assert_eq!(scratch.project, Some(project.id));

    // A process in no scratch reveals nothing.
    assert!(!service.reveal_scratch(9999).await.unwrap());
    assert_eq!(
        f.hypr.workspace_of("0x5c").as_deref(),
        Some(scratch::SCRATCH_WORKSPACE)
    );

    // The agent's pid brings its project to front and the scratch over it.
    assert!(service.reveal_scratch(4300).await.unwrap());
    assert_eq!(f.hypr.active_workspace(), ws);
    assert_eq!(f.hypr.workspace_of("0x5c").as_deref(), Some(ws.as_str()));
    assert_eq!(
        f.hypr.state.lock().unwrap().active_window.as_deref(),
        Some("0x5c")
    );
}

/// A stand-in tmux for the panel scratch: its sessions are files in `s/`
/// beside it, each holding the directory it was made in; `pids/<session>`
/// is the pid `list-panes` gives its shell.
fn fake_tmux(dir: &Path) -> PathBuf {
    let path = dir.join("tmux");
    crate::test_support::write_executable(
        &path,
        r#"#!/bin/sh
dir=$(dirname "$0")
while [ $# -gt 0 ]; do
  case "$1" in
    -L|-f) shift 2 ;;
    *) break ;;
  esac
done
command=$1
shift
case "$command" in
  has-session)
    [ -e "$dir/s/${2#=}" ]
    ;;
  new-session)
    # -d -s <session> -c <cwd>
    mkdir -p "$dir/s"
    printf '%s' "$5" > "$dir/s/$3"
    ;;
  list-panes)
    for session in "$dir"/s/*; do
      [ -e "$session" ] || continue
      name=$(basename "$session")
      echo "$name $(cat "$dir/pids/$name" 2>/dev/null || echo 0)"
    done
    ;;
  *)
    exit 2
    ;;
esac
"#,
    );
    path
}

#[tokio::test]
async fn a_panel_scratch_is_a_tmux_session_the_shell_is_told_to_show() {
    let f = Fixture::new().await;
    let tools = tempfile::tempdir().unwrap();
    let service = f.service_panel(&fake_tmux(tools.path()));
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    let ws = project.workspace.clone();
    let session = scratch_panel::session_name(&ws);
    f.spawner.take();
    assert_eq!(f.hub.snapshot().parts["scratch"], json!({"shown": false}));

    // The first toggle makes the session at the project's root, and the
    // part tells the shell to show it. No window is started or moved.
    let dispatches = f.hypr.dispatches().len();
    let result = service.toggle_scratch().await.unwrap();
    assert_eq!(
        result,
        scratch::ToggleResult {
            shown: true,
            project: Some(project.id),
            started: true
        }
    );
    let made_in = |session: &str| std::fs::read_to_string(tools.path().join("s").join(session));
    assert_eq!(made_in(&session).unwrap(), f.repo_path().to_string_lossy());
    assert_eq!(
        f.hub.snapshot().parts["scratch"],
        json!({
            "shown": true, "panel": true, "session": session,
            "project": project.id, "workspace": ws,
        })
    );
    assert!(f.spawner.take().is_empty());
    assert_eq!(f.hypr.dispatches().len(), dispatches);

    // Toggling hides it and leaves the session; toggling again shows the
    // same one.
    let result = service.toggle_scratch().await.unwrap();
    assert!(!result.shown && result.project == Some(project.id));
    assert_eq!(f.hub.snapshot().parts["scratch"], json!({"shown": false}));
    assert!(service.panel_has_scratch(&ws).await.unwrap());
    std::fs::write(tools.path().join("s").join(&session), "kept").unwrap();
    let result = service.toggle_scratch().await.unwrap();
    assert!(result.shown && !result.started);
    assert_eq!(made_in(&session).unwrap(), "kept");

    // Switching workspace hides it.
    f.hypr.state.lock().unwrap().active_workspace = "1".into();
    service.refresh_logged().await;
    assert_eq!(f.hub.snapshot().parts["scratch"], json!({"shown": false}));

    // Outside a project the shared one shows, in $HOME; `scratch.hide`
    // hides it.
    let result = service.toggle_scratch().await.unwrap();
    assert!(result.shown && result.started && result.project.is_none());
    assert!(made_in("shared").is_ok());
    let part = f.hub.snapshot().parts["scratch"].clone();
    assert_eq!(part["session"], json!("shared"));
    assert_eq!(part["workspace"], json!("1"));
    service.hide_scratch().await.unwrap();
    assert_eq!(f.hub.snapshot().parts["scratch"], json!({"shown": false}));

    // Its session keeps the project from being forgotten, as a scratch
    // window does.
    let id = project.id.to_string();
    service.close(Some(&id)).await.unwrap();
    let err = service.forget(&id).await.unwrap_err();
    assert!(
        err.message.contains("still has its scratch terminal"),
        "{}",
        err.message
    );

    // A tmux that cannot say is not "no session": the project is kept, and
    // the key says why instead of starting a second session.
    crate::test_support::write_executable(&tools.path().join("tmux"), "#!/bin/sh\nexit 3\n");
    let err = service.forget(&id).await.unwrap_err();
    assert!(err.message.contains("cannot ask tmux"), "{}", err.message);
    let err = service.toggle_scratch().await.unwrap_err();
    assert!(err.message.contains("cannot ask tmux"), "{}", err.message);
    assert_eq!(f.hub.snapshot().parts["scratch"], json!({"shown": false}));
}

#[tokio::test]
async fn an_agent_in_a_panel_scratch_is_revealed_over_its_project() {
    let f = Fixture::new().await;
    let tools = tempfile::tempdir().unwrap();
    let service = f.service_panel(&fake_tmux(tools.path()));
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    let ws = project.workspace.clone();
    let session = scratch_panel::session_name(&ws);
    service.toggle_scratch().await.unwrap();
    service.toggle_scratch().await.unwrap();
    // tmux's server (4242), the session's shell (4243) and an agent in it.
    fake_terminal_proc(
        f.proc_root.path(),
        4242,
        4243,
        &f.repo_path(),
        Some((4300, &["claude"])),
    );
    std::fs::create_dir_all(tools.path().join("pids")).unwrap();
    std::fs::write(tools.path().join("pids").join(&session), "4243").unwrap();
    f.hypr.state.lock().unwrap().active_workspace = "1".into();
    service.refresh_logged().await;

    // A process in no scratch reveals nothing.
    assert!(!service.reveal_scratch(9999).await.unwrap());
    assert_eq!(f.hub.snapshot().parts["scratch"], json!({"shown": false}));

    // The agent's pid brings its project to front and the scratch over it.
    assert!(service.reveal_scratch(4300).await.unwrap());
    assert_eq!(f.hypr.active_workspace(), ws);
    let part = f.hub.snapshot().parts["scratch"].clone();
    assert_eq!(part["session"], json!(session));
    assert_eq!(part["project"], json!(project.id));
    assert_eq!(part["workspace"], json!(ws));
}

#[tokio::test]
async fn revealing_a_project_scratch_over_a_space_closes_the_space() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    let ws = project.workspace.clone();
    fake_terminal_proc(
        f.proc_root.path(),
        4242,
        4243,
        &f.repo_path(),
        Some((4300, &["claude"])),
    );
    add_scratch(&f, "0x5c", &ws, scratch::SCRATCH_WORKSPACE);
    f.hypr.state.lock().unwrap().special = "special:comms".into();
    service.refresh_logged().await;

    // It goes on its project's workspace, not into comms (where it would be
    // hidden again as a stray), and comms closes.
    assert!(service.reveal_scratch(4300).await.unwrap());
    assert_eq!(f.hypr.state.lock().unwrap().special, "");
    assert_eq!(f.hypr.workspace_of("0x5c").as_deref(), Some(ws.as_str()));
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0x5c").as_deref(), Some(ws.as_str()));
}

// The Home project: the home directory on every numbered workspace.

/// A fixture's service with Home at a directory of its own, and Home's row.
fn with_home(f: &Fixture) -> (Arc<ProjectService>, tempfile::TempDir, ProjectRow) {
    let home = tempfile::tempdir().unwrap();
    let service = f.service_with(Some(home.path()));
    let row = store::list(&service.store.conn())
        .unwrap()
        .into_iter()
        .find(|p| p.is_home())
        .expect("Home was made");
    (service, home, row)
}

fn project_info(f: &Fixture, id: i64) -> serde_json::Value {
    let part = f.hub.snapshot().parts["projects"].clone();
    part.as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == json!(id))
        .cloned()
        .unwrap()
}

#[tokio::test]
async fn home_owns_every_numbered_workspace() {
    let f = Fixture::new().await;
    let (service, home_dir, home) = with_home(&f);
    assert_eq!(home.name, "Home");
    assert_eq!(
        home.path,
        home_dir.path().canonicalize().unwrap().to_string_lossy()
    );
    let repo = service.open_path(&f.repo_path()).await.unwrap().project;

    for ws in ["1", "2", "10"] {
        f.hypr.state.lock().unwrap().active_workspace = ws.into();
        service.refresh_logged().await;
        assert_eq!(
            f.hub.snapshot().parts["hyprland"]["activeProject"],
            json!(home.id),
            "{ws}"
        );
        assert_eq!(project_info(&f, home.id)["active"], json!(true));
        assert_eq!(project_info(&f, repo.id)["active"], json!(false));
    }
    // A named workspace that is no project's is still in none.
    f.hypr.state.lock().unwrap().active_workspace = "scratch".into();
    service.refresh_logged().await;
    assert_eq!(
        f.hub.snapshot().parts["hyprland"]["activeProject"],
        json!(null)
    );

    // Home is in the projects part, flagged, never coloured, and open only
    // while it has windows (on any numbered workspace).
    let info = project_info(&f, home.id);
    assert_eq!(info["home"], json!(true));
    assert_eq!(info["open"], json!(false));
    assert_eq!(info["color"], json!(null));
    assert_eq!(project_info(&f, repo.id)["home"], json!(false));
    f.hypr.add_client("0xb1", "firefox", 4000, "3", 0);
    service.refresh_logged().await;
    let info = project_info(&f, home.id);
    assert_eq!(info["open"], json!(true));
    assert_eq!(info["windows"], json!(1));
    f.hypr.remove_client("0xb1");
    service.refresh_logged().await;
    assert_eq!(project_info(&f, home.id)["open"], json!(false));
}

#[tokio::test]
async fn opening_home_goes_where_its_windows_are() {
    let f = Fixture::new().await;
    let (service, _home_dir, home) = with_home(&f);
    let id = home.id.to_string();

    // Used workspace 3 (a window there), then 2 (empty), then a project.
    f.hypr.add_client("0xb1", "firefox", 4000, "3", 0);
    for ws in ["3", "2"] {
        f.hypr.state.lock().unwrap().active_workspace = ws.into();
        service.refresh_logged().await;
    }
    service.open_path(&f.repo_path()).await.unwrap();
    f.spawner.take();

    // Back to Home: workspace 3, which has windows, by its id. Home starts
    // no terminal of its own and takes no colour.
    let result = service.open_key(&id).await.unwrap();
    assert_eq!(f.hypr.active_workspace(), "3");
    assert!(f
        .hypr
        .dispatches()
        .last()
        .unwrap()
        .contains(r#"workspace = "3""#));
    assert_eq!(result.launched, 0);
    assert!(f.spawner.take().is_empty());
    assert!(result.project.home);
    assert_eq!(result.project.color, None);
    assert!(
        !store::get(&service.store.conn(), home.id)
            .unwrap()
            .unwrap()
            .is_open
    );

    // Already on a numbered workspace: no focus dispatch at all, which
    // `binds:workspace_back_and_forth` would turn into a switch away.
    f.hypr.state.lock().unwrap().active_workspace = "2".into();
    service.refresh_logged().await;
    let before = f.hypr.dispatches().len();
    service.open_key(&id).await.unwrap();
    assert_eq!(f.hypr.dispatches().len(), before);
    assert_eq!(f.hypr.active_workspace(), "2");

    // With no windows anywhere, the numbered workspace used last.
    f.hypr.remove_client("0xb1");
    service.open_path(&f.repo_path()).await.unwrap();
    service.open_key(&id).await.unwrap();
    assert_eq!(f.hypr.active_workspace(), "2");

    // Windows only on a numbered workspace never focused (another
    // monitor's): that one, over the empty one used last.
    f.hypr.add_client("0xb2", "firefox", 4001, "5", 0);
    service.open_path(&f.repo_path()).await.unwrap();
    service.open_key(&id).await.unwrap();
    assert_eq!(f.hypr.active_workspace(), "5");
}

#[tokio::test]
async fn home_cannot_be_closed_and_closing_the_last_project_goes_home() {
    let f = Fixture::new().await;
    let (service, _home_dir, home) = with_home(&f);
    let err = service.close(Some(&home.id.to_string())).await.unwrap_err();
    assert_eq!(err.message, "Home cannot be closed");
    // Nor from a numbered workspace, with no key.
    assert!(service.close(None).await.is_err());

    let repo = service.open_path(&f.repo_path()).await.unwrap().project;
    service.close(Some(&repo.workspace)).await.unwrap();
    assert_eq!(f.hypr.active_workspace(), "1");
}

#[tokio::test]
async fn home_terminals_come_back_at_login_but_not_twice_on_a_daemon_restart() {
    let f = Fixture::new().await;
    let (service, home_dir, home) = with_home(&f);
    let home_path = home_dir.path().canonicalize().unwrap();

    // A terminal on workspace 2 is saved as Home's.
    f.appear("0xc1", 5000, "2", &home_path, 0);
    service.refresh_logged().await;
    let rows = store::terminals(&service.store.conn()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].project_id, home.id);

    // A daemon restart mid-session: windows exist, nothing is started.
    let restarted = f.service_with(Some(home_dir.path()));
    restarted.refresh_logged().await;
    restarted.restore_home().await;
    assert!(f.spawner.take().is_empty());

    // A login: on workspace 1, where a browser from `exec-once` and a
    // comms app started before the daemon connected.
    f.hypr.remove_client("0xc1");
    f.hypr
        .add_client("0xd1", "signal", 6000, "special:comms", 0);
    f.hypr.add_client("0xd2", "firefox", 6001, "1", 0);
    let login = f.service_with(Some(home_dir.path()));
    login.refresh_logged().await;
    login.restore_home().await;
    let launches = f.spawner.take();
    assert_eq!(launches.len(), 1);
    assert_eq!(launches[0].1, home_path);
    // Once per daemon start.
    login.restore_home().await;
    assert!(f.spawner.take().is_empty());
}

#[tokio::test]
async fn a_restored_home_terminal_stays_on_its_numbered_workspace() {
    let f = Fixture::new().await;
    let (service, home_dir, home) = with_home(&f);
    let home_path = home_dir.path().canonicalize().unwrap();
    store::insert_terminal(
        &service.store.conn(),
        home.id,
        None,
        &home_path.to_string_lossy(),
        None,
        0,
    )
    .unwrap();

    // Opened from workspace 2; the terminal maps on a project's workspace
    // after the user moved on, and is pulled back to 2, not to 1.
    f.hypr.state.lock().unwrap().active_workspace = "2".into();
    let result = service.open_key(&home.id.to_string()).await.unwrap();
    assert_eq!(result.launched, 1);
    f.appear("0xc2", 1010, "elsewhere", &home_path, 0);
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xc2").as_deref(), Some("2"));
}

#[tokio::test]
async fn a_project_at_home_becomes_home_with_its_windows() {
    let f = Fixture::new().await;
    let home_dir = tempfile::tempdir().unwrap();
    let home_path = home_dir.path().canonicalize().unwrap();

    // Before Home existed, `project open ~` made a project there, with a
    // terminal on its workspace and another parked.
    let service = f.service();
    let old = service.open_path(&home_path).await.unwrap().project;
    let ws = old.workspace.clone();
    f.appear("0xe1", 1010, &ws, &home_path, 0);
    service.refresh_logged().await;
    f.appear(
        "0xe2",
        7000,
        &format!("special:strata-hidden-{ws}"),
        &home_path,
        0,
    );
    store::insert_terminal(
        &service.store.conn(),
        old.id,
        Some("0xe2"),
        &home_path.to_string_lossy(),
        None,
        1,
    )
    .unwrap();
    f.spawner.take();

    // A daemon with Home, mid-session: the project becomes Home and both
    // windows come along to a numbered workspace, keeping their rows.
    let service = f.service_with(Some(home_dir.path()));
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xe1").as_deref(), Some("1"));
    assert_eq!(f.hypr.workspace_of("0xe2").as_deref(), Some("1"));
    let rows = store::terminals(&service.store.conn()).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .all(|r| r.project_id == old.id && r.window_address.is_some()));
    // So nothing is started again.
    service.restore_home().await;
    assert!(f.spawner.take().is_empty());
    assert_eq!(project_info(&f, old.id)["home"], json!(true));
}

#[tokio::test]
async fn home_uses_the_shared_scratch() {
    let f = Fixture::new().await;
    let (service, _home_dir, _home) = with_home(&f);
    // On workspace 1 as on 2: the shared scratch, as outside every project,
    // not one keyed to Home's workspace (which would be hidden as a stray
    // on every numbered workspace but 1).
    for ws in ["1", "2"] {
        f.hypr.state.lock().unwrap().active_workspace = ws.into();
        let result = service.toggle_scratch().await.unwrap();
        assert_eq!(result.project, None, "{ws}");
    }
}

// More than one monitor (#240). The mock starts with `mock-1` (focused);
// these add `DP-2`.

/// Keys the mock's monitors are known by (make, model, serial).
const MOCK_1: &str = "Mock Panel 1";
const DP_2: &str = "Mock Panel 2";

fn monitor_of_project(service: &ProjectService, id: i64) -> Option<String> {
    store::get(&service.store.conn(), id)
        .unwrap()
        .unwrap()
        .monitor
}

fn monitors_part(f: &Fixture) -> Vec<serde_json::Value> {
    f.hub.snapshot().parts["hyprland"]["monitors"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// Three projects' paths, a service, and a second monitor showing `2`.
async fn two_monitors(f: &Fixture) -> (Arc<ProjectService>, Vec<tempfile::TempDir>, Vec<PathBuf>) {
    let (dirs, paths) = three_repos(f);
    f.hypr.add_monitor("DP-2", "2", "2");
    let service = f.service();
    service.refresh_logged().await;
    (service, dirs, paths)
}

#[tokio::test]
async fn each_monitor_shows_its_own_project_and_switching_acts_on_the_focused_one() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;

    let a = service.open_path(&paths[0]).await.unwrap().project;
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    let b = service.open_path(&paths[1]).await.unwrap().project;

    // Each opened where focus was, which became its monitor; the other
    // monitor kept its project.
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
    assert_eq!(f.hypr.shown("DP-2"), b.workspace);
    assert_eq!(monitor_of_project(&service, a.id).as_deref(), Some(MOCK_1));
    assert_eq!(monitor_of_project(&service, b.id).as_deref(), Some(DP_2));

    // The state says which project each monitor shows.
    let monitors = monitors_part(&f);
    assert_eq!(monitors.len(), 2);
    assert_eq!(monitors[0]["name"], json!("mock-1"));
    assert_eq!(monitors[0]["project"], json!(a.id));
    assert_eq!(monitors[0]["focused"], json!(false));
    assert_eq!(monitors[1]["project"], json!(b.id));
    assert_eq!(monitors[1]["focused"], json!(true));
    assert_eq!(monitors[1]["description"], json!(DP_2));
    assert_eq!(project_info(&f, a.id)["monitor"], json!("mock-1"));
    assert_eq!(project_info(&f, a.id)["active"], json!(false));
    assert_eq!(project_info(&f, b.id)["monitor"], json!("DP-2"));
    assert_eq!(project_info(&f, b.id)["active"], json!(true));

    // Switching to the project on the other monitor focuses it there: it
    // is not pulled across, and neither screen changes.
    service.open_key(&a.id.to_string()).await.unwrap();
    assert_eq!(f.hypr.focused_monitor(), "mock-1");
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
    assert_eq!(f.hypr.shown("DP-2"), b.workspace);
    assert_eq!(f.hypr.monitor_of(&b.workspace), "DP-2");

    // A third project opens on the focused monitor only.
    let c = service.open_path(&paths[2]).await.unwrap().project;
    assert_eq!(f.hypr.shown("mock-1"), c.workspace);
    assert_eq!(f.hypr.shown("DP-2"), b.workspace);
    assert_eq!(monitor_of_project(&service, c.id).as_deref(), Some(MOCK_1));
}

#[tokio::test]
async fn an_open_project_comes_up_on_its_own_monitor() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    f.hypr.add_client("0xa1", "firefox", 4000, &a.workspace, 0);
    // A second project in front of it on mock-1.
    let c = service.open_path(&paths[2]).await.unwrap().project;
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;

    // Opened from DP-2, it comes up where it is, behind c, and focus
    // follows it there.
    service.open_key(&a.id.to_string()).await.unwrap();
    assert_eq!(f.hypr.focused_monitor(), "mock-1");
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
    assert_eq!(f.hypr.shown("DP-2"), "2");
    assert_eq!(monitor_of_project(&service, a.id).as_deref(), Some(MOCK_1));
    let _ = c;
}

#[tokio::test]
async fn previous_project_is_per_monitor() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    let c = service.open_path(&paths[2]).await.unwrap().project;
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    let b = service.open_path(&paths[1]).await.unwrap().project;

    // DP-2 showed only b since: nothing to go back to.
    assert!(service.previous().await.unwrap().is_none());
    assert_eq!(f.hypr.shown("DP-2"), b.workspace);

    // On mock-1, back from c to a, and back again; DP-2 is untouched.
    f.hypr.focus_monitor("mock-1");
    service.refresh_logged().await;
    let back = service.previous().await.unwrap().unwrap();
    assert_eq!(back.project.id, a.id);
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
    service.previous().await.unwrap();
    assert_eq!(f.hypr.shown("mock-1"), c.workspace);
    assert_eq!(f.hypr.shown("DP-2"), b.workspace);

    // A window sent to the previous project goes with focus to a.
    f.hypr.add_client("0xw", "firefox", 4000, &c.workspace, 0);
    f.hypr.state.lock().unwrap().active_window = Some("0xw".into());
    assert!(service.window_to_previous(None).await.unwrap());
    assert_eq!(f.hypr.workspace_of("0xw").unwrap(), a.workspace);
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
}

#[tokio::test]
async fn previous_leaves_a_space_shown_over_the_project() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    let c = service.open_path(&paths[2]).await.unwrap().project;

    // Comms over c: Mod+Tab hides it and stays on c.
    f.hypr.state.lock().unwrap().special = "special:comms".into();
    service.refresh_logged().await;
    let back = service.previous().await.unwrap().unwrap();
    assert_eq!(back.project.id, c.id);
    assert_eq!(back.hidden.as_deref(), Some("special:comms"));
    assert_eq!(f.hypr.state.lock().unwrap().special, "");
    assert_eq!(f.hypr.shown("mock-1"), c.workspace);

    // In a project it goes to the previous project, never back to comms.
    let back = service.previous().await.unwrap().unwrap();
    assert_eq!(back.project.id, a.id);
    assert_eq!(back.hidden, None);
    assert_eq!(f.hypr.state.lock().unwrap().special, "");
    service.previous().await.unwrap();
    assert_eq!(f.hypr.shown("mock-1"), c.workspace);
    assert_eq!(f.hypr.state.lock().unwrap().special, "");

    // Research too.
    f.hypr.state.lock().unwrap().special = "special:research".into();
    service.refresh_logged().await;
    let back = service.previous().await.unwrap().unwrap();
    assert_eq!(back.project.id, c.id);
    assert_eq!(f.hypr.state.lock().unwrap().special, "");

    // Mod+Shift+Tab from comms still sends the window to the previous
    // project, not into comms.
    f.hypr.add_client("0xw", "signal", 4000, "special:comms", 0);
    f.hypr.state.lock().unwrap().special = "special:comms".into();
    f.hypr.state.lock().unwrap().active_window = Some("0xw".into());
    service.refresh_logged().await;
    assert!(service.window_to_previous(None).await.unwrap());
    assert_eq!(f.hypr.workspace_of("0xw").unwrap(), a.workspace);
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
}

#[tokio::test]
async fn moving_a_project_shows_the_previous_one_where_it_was() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    let c = service.open_path(&paths[2]).await.unwrap().project;
    f.hypr.add_client("0xc1", "firefox", 4000, &c.workspace, 0);

    // The focused project, to the other monitor (Mod+O).
    let info = service.move_to_monitor(None, None).await.unwrap();
    assert_eq!(info.id, c.id);
    assert_eq!(info.monitor.as_deref(), Some("DP-2"));
    assert_eq!(f.hypr.monitor_of(&c.workspace), "DP-2");
    assert_eq!(f.hypr.shown("DP-2"), c.workspace);
    assert_eq!(f.hypr.focused_monitor(), "DP-2");
    // The monitor it left shows its previous project.
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
    assert_eq!(monitor_of_project(&service, c.id).as_deref(), Some(DP_2));
    // Its window went with it.
    assert_eq!(f.hypr.workspace_of("0xc1").unwrap(), c.workspace);

    // Bring it here (Shift+Enter): back to mock-1, from DP-2.
    f.hypr.focus_monitor("mock-1");
    service.refresh_logged().await;
    service
        .move_to_monitor(Some(&c.id.to_string()), Some("mock-1"))
        .await
        .unwrap();
    assert_eq!(f.hypr.shown("mock-1"), c.workspace);
    assert_eq!(f.hypr.focused_monitor(), "mock-1");
    assert_eq!(monitor_of_project(&service, c.id).as_deref(), Some(MOCK_1));

    // Home is never moved, and with one monitor there is nowhere to go.
    let (home_service, _home, home) = with_home(&f);
    assert!(home_service
        .move_to_monitor(Some(&home.id.to_string()), None)
        .await
        .is_err());
}

#[tokio::test]
async fn a_closed_project_brought_here_opens_on_the_focused_monitor() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    f.hypr.add_client("0xa1", "firefox", 4000, &a.workspace, 0);
    service.close(Some(&a.id.to_string())).await.unwrap();
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;

    // Its windows come back on DP-2, which becomes its monitor.
    service
        .move_to_monitor(Some(&a.id.to_string()), Some("DP-2"))
        .await
        .unwrap();
    assert_eq!(f.hypr.shown("DP-2"), a.workspace);
    assert_eq!(f.hypr.monitor_of(&a.workspace), "DP-2");
    assert_eq!(f.hypr.workspace_of("0xa1").unwrap(), a.workspace);
    assert_eq!(monitor_of_project(&service, a.id).as_deref(), Some(DP_2));
}

#[tokio::test]
async fn moving_a_window_to_the_other_monitor_leaves_focus_alone() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    let b = service.open_path(&paths[1]).await.unwrap().project;
    f.hypr.focus_monitor("mock-1");
    service.refresh_logged().await;
    f.hypr.add_client("0xw", "firefox", 4000, &a.workspace, 0);
    f.hypr.state.lock().unwrap().active_window = Some("0xw".into());

    assert!(service.window_to_monitor(None, None).await.unwrap());
    assert_eq!(f.hypr.workspace_of("0xw").unwrap(), b.workspace);
    assert_eq!(f.hypr.focused_monitor(), "mock-1");
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
}

#[tokio::test]
async fn unplugging_and_replugging_puts_projects_back() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    f.hypr.add_client("0xa1", "firefox", 4000, &a.workspace, 0);
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    let b = service.open_path(&paths[1]).await.unwrap().project;
    f.hypr.add_client("0xb1", "firefox", 4001, &b.workspace, 0);
    f.hypr.focus_monitor("mock-1");
    service.refresh_logged().await;

    // Unplugged: Hyprland moves b onto mock-1, but b still belongs to DP-2,
    // even after it is used there.
    f.hypr.remove_monitor("DP-2");
    service.refresh_logged().await;
    assert_eq!(f.hypr.monitor_of(&b.workspace), "mock-1");
    assert_eq!(monitors_part(&f).len(), 1);
    service.open_key(&b.id.to_string()).await.unwrap();
    assert_eq!(f.hypr.shown("mock-1"), b.workspace);
    assert_eq!(monitor_of_project(&service, b.id).as_deref(), Some(DP_2));

    // Back (on another connector, as through a dock): b returns to it and
    // shows there, mock-1 goes back to a, and focus stays on mock-1.
    f.hypr.add_monitor("DP-5", "2", "3");
    service.refresh_logged().await;
    assert_eq!(f.hypr.monitor_of(&b.workspace), "DP-5");
    assert_eq!(f.hypr.shown("DP-5"), b.workspace);
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
    assert_eq!(f.hypr.focused_monitor(), "mock-1");
    assert_eq!(monitor_of_project(&service, b.id).as_deref(), Some(DP_2));
    assert_eq!(monitor_of_project(&service, a.id).as_deref(), Some(MOCK_1));
}

#[tokio::test]
async fn a_project_opened_while_its_monitor_is_away_stays_where_it_opened() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    let b = service.open_path(&paths[1]).await.unwrap().project;
    f.hypr.add_client("0xb1", "firefox", 4001, &b.workspace, 0);
    service.refresh_logged().await;
    f.hypr.remove_monitor("DP-2");
    service.refresh_logged().await;

    // Closed and opened again while DP-2 is away: it is mock-1's now.
    service.close(Some(&b.id.to_string())).await.unwrap();
    service.open_key(&b.id.to_string()).await.unwrap();
    assert_eq!(monitor_of_project(&service, b.id).as_deref(), Some(MOCK_1));
    f.hypr.add_monitor("DP-2", "2", "3");
    service.refresh_logged().await;
    assert_eq!(f.hypr.monitor_of(&b.workspace), "mock-1");
}

#[tokio::test]
async fn home_windows_on_an_unplugged_monitor_join_the_remaining_home() {
    let f = Fixture::new().await;
    f.hypr.add_monitor("DP-2", "2", "2");
    let (service, _home_dir, home) = with_home(&f);
    f.hypr.add_client("0xh1", "firefox", 4000, "1", 0);
    f.hypr.add_client("0xh2", "firefox", 4001, "2", 0);
    service.refresh_logged().await;
    // Home is on both monitors.
    let monitors = monitors_part(&f);
    assert_eq!(monitors[0]["project"], json!(home.id));
    assert_eq!(monitors[1]["project"], json!(home.id));

    // Unplugged: DP-2's Home windows join mock-1's Home (1), so mock-1
    // does not end up with two.
    f.hypr.remove_monitor("DP-2");
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xh2").unwrap(), "1");
    assert_eq!(f.hypr.workspace_of("0xh1").unwrap(), "1");

    // They stay merged when it comes back.
    f.hypr.add_monitor("DP-2", "2", "4");
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xh2").unwrap(), "1");
    assert_eq!(f.hypr.shown("DP-2"), "4");

    // Opening Home goes to the focused monitor's own numbered workspace.
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    service.open_key(&home.id.to_string()).await.unwrap();
    assert_eq!(f.hypr.focused_monitor(), "DP-2");
    assert_eq!(f.hypr.shown("DP-2"), "4");
    assert_eq!(f.hypr.shown("mock-1"), "1");
}

#[tokio::test]
async fn closing_goes_back_to_this_monitors_previous_project() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    let b = service.open_path(&paths[1]).await.unwrap().project;
    f.hypr.focus_monitor("mock-1");
    service.refresh_logged().await;
    let c = service.open_path(&paths[2]).await.unwrap().project;

    // b was opened more recently than a, but it is on DP-2.
    service.close(Some(&c.id.to_string())).await.unwrap();
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
    assert_eq!(f.hypr.focused_monitor(), "mock-1");
    assert_eq!(f.hypr.shown("DP-2"), b.workspace);
}

/// b open on DP-2 and a on mock-1 (focused), each with a window.
async fn a_and_b(
    f: &Fixture,
) -> (
    Arc<ProjectService>,
    Vec<tempfile::TempDir>,
    ProjectInfo,
    ProjectInfo,
) {
    let (service, dirs, paths) = two_monitors(f).await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    f.hypr.add_client("0xa1", "firefox", 4000, &a.workspace, 0);
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    let b = service.open_path(&paths[1]).await.unwrap().project;
    f.hypr.add_client("0xb1", "firefox", 4001, &b.workspace, 0);
    f.hypr.focus_monitor("mock-1");
    service.refresh_logged().await;
    (service, dirs, a, b)
}

#[tokio::test]
async fn an_unplug_seen_outside_a_refresh_still_counts() {
    let f = Fixture::new().await;
    let (service, _dirs, _a, b) = a_and_b(&f).await;

    // Opening or moving a project re-reads the monitors without
    // reconciling them: that must not hide the unplug from the next
    // refresh, or b would be taken as moved on purpose.
    f.hypr.remove_monitor("DP-2");
    {
        let mut inner = service.inner.lock().await;
        service.read_screens(&mut inner).await.unwrap();
    }
    service.refresh_logged().await;
    assert_eq!(monitor_of_project(&service, b.id).as_deref(), Some(DP_2));

    // Nor the replug.
    f.hypr.add_monitor("DP-2", "2", "3");
    {
        let mut inner = service.inner.lock().await;
        service.read_screens(&mut inner).await.unwrap();
    }
    service.refresh_logged().await;
    assert_eq!(f.hypr.shown("DP-2"), b.workspace);
}

#[tokio::test]
async fn a_monitor_that_goes_and_comes_back_between_refreshes_gets_its_projects_back() {
    let f = Fixture::new().await;
    let (service, _dirs, a, b) = a_and_b(&f).await;
    let (tx, rx) = mpsc::channel(16);
    tokio::spawn(crate::hypr::events::run(Locator::Dir(f.hypr.path()), tx));
    tokio::spawn(service.clone().run(rx));
    for _ in 0..100 {
        if f.hypr.has_event_listener() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // A dock that drops and reconnects: both happen before strata-core
    // refreshes, so only the event tells it the monitor went.
    f.hypr.remove_monitor("DP-2");
    f.hypr.add_monitor("DP-2", "2", "3");
    f.hypr.emit("monitorremovedv2>>1,DP-2,Mock Panel 2");
    f.hypr.emit("monitoraddedv2>>1,DP-2,Mock Panel 2");
    tokio::time::timeout(Duration::from_secs(5), async {
        while f.hypr.shown("DP-2") != b.workspace {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("b never went back to DP-2");
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
    assert_eq!(monitor_of_project(&service, b.id).as_deref(), Some(DP_2));
}

#[tokio::test]
async fn identical_panels_without_serials_keep_their_keys() {
    let f = Fixture::new().await;
    f.hypr.state.lock().unwrap().monitors[0].serial = String::new();
    f.hypr.add_monitor("DP-2", "", "2");
    let (_dirs, paths) = three_repos(&f);
    let service = f.service();
    service.refresh_logged().await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    f.hypr.add_client("0xa1", "firefox", 4000, &a.workspace, 0);
    f.hypr.add_client("0xh1", "firefox", 4002, "1", 0);
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    let b = service.open_path(&paths[1]).await.unwrap().project;
    f.hypr.add_client("0xb1", "firefox", 4001, &b.workspace, 0);
    f.hypr.focus_monitor("mock-1");
    service.refresh_logged().await;
    assert_eq!(
        monitor_of_project(&service, a.id).as_deref(),
        Some("Mock Panel (mock-1)")
    );
    assert_eq!(
        monitor_of_project(&service, b.id).as_deref(),
        Some("Mock Panel (DP-2)")
    );

    // Unplugging one does not change the other's key: mock-1 keeps its
    // project, and nothing is moved off its numbered workspace.
    f.hypr.remove_monitor("DP-2");
    service.refresh_logged().await;
    assert_eq!(
        monitor_of_project(&service, a.id).as_deref(),
        Some("Mock Panel (mock-1)")
    );
    assert_eq!(f.hypr.workspace_of("0xh1").unwrap(), "1");
    assert_eq!(
        f.hub.snapshot().parts["hyprland"]["monitors"][0]["description"],
        json!("Mock Panel (mock-1)")
    );

    // Back on the same connector: b returns.
    f.hypr.add_monitor("DP-2", "", "3");
    service.refresh_logged().await;
    assert_eq!(f.hypr.shown("DP-2"), b.workspace);
}

#[tokio::test]
async fn a_monitor_gone_for_good_lets_go_of_its_projects() {
    let f = Fixture::new().await;
    let (service, _dirs, _a, b) = a_and_b(&f).await;
    f.hypr.remove_monitor("DP-2");
    service.refresh_logged().await;
    // Away for a moment: b still belongs to it.
    assert_eq!(monitor_of_project(&service, b.id).as_deref(), Some(DP_2));

    // Last seen longer ago than the limit: b is mock-1's now, and DP-2
    // appearing again does not take it.
    let old = store::now() - monitors::AWAY_LIMIT - 60;
    store::set_monitor_seen(&service.store.conn(), DP_2, old).unwrap();
    service.refresh_logged().await;
    assert_eq!(monitor_of_project(&service, b.id).as_deref(), Some(MOCK_1));
    f.hypr.add_monitor("DP-2", "2", "3");
    service.refresh_logged().await;
    assert_eq!(f.hypr.monitor_of(&b.workspace), "mock-1");

    // A monitor never seen at all holds nothing either.
    service
        .store
        .conn()
        .execute(
            "UPDATE projects SET monitor = 'Gone Panel' WHERE id = ?1",
            [b.id],
        )
        .unwrap();
    service.refresh_logged().await;
    assert_eq!(monitor_of_project(&service, b.id).as_deref(), Some(MOCK_1));
}

#[tokio::test]
async fn closing_the_other_monitors_project_shows_its_previous_one_there() {
    let f = Fixture::new().await;
    let (service, _dirs, paths) = two_monitors(&f).await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    let c = service.open_path(&paths[2]).await.unwrap().project;
    f.hypr.add_client("0xc1", "firefox", 4002, &c.workspace, 0);
    let b = service.open_path(&paths[1]).await.unwrap().project;
    f.hypr.focus_monitor("mock-1");
    service.refresh_logged().await;

    // Closed from mock-1 (the palette, the CLI): DP-2 goes back to c, and
    // focus stays on mock-1.
    service.close(Some(&b.id.to_string())).await.unwrap();
    assert_eq!(f.hypr.shown("DP-2"), c.workspace);
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
    assert_eq!(f.hypr.focused_monitor(), "mock-1");
}

#[tokio::test]
async fn home_opens_on_the_monitor_it_is_for() {
    let f = Fixture::new().await;
    f.hypr.add_monitor("DP-2", "2", "2");
    let (_dirs, paths) = three_repos(&f);
    let (service, _home_dir, _home) = with_home(&f);
    f.hypr.add_client("0xh1", "firefox", 4000, "1", 0);
    service.refresh_logged().await;
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    // DP-2 leaves its (empty) numbered workspace for b, so Home has none
    // there any more.
    let b = service.open_path(&paths[1]).await.unwrap().project;
    f.hypr.focus_monitor("mock-1");
    service.refresh_logged().await;

    // Closing b from mock-1: DP-2 goes back to Home, whose new numbered
    // workspace is made on DP-2, not where focus is.
    service.close(Some(&b.id.to_string())).await.unwrap();
    let ws = f.hypr.shown("DP-2");
    assert!(store::is_numbered(&ws), "{ws}");
    assert_ne!(ws, "1");
    assert_eq!(f.hypr.monitor_of(&ws), "DP-2");
    assert_eq!(f.hypr.shown("mock-1"), "1");
    assert_eq!(f.hypr.focused_monitor(), "mock-1");
}

#[tokio::test]
async fn several_home_workspaces_from_an_unplugged_monitor_become_one_home() {
    let f = Fixture::new().await;
    f.hypr.add_monitor("DP-2", "2", "2");
    // mock-1 has never had a numbered workspace: it shows a project. DP-2
    // has Home windows on two numbered workspaces.
    f.hypr.state.lock().unwrap().active_workspace = "elsewhere".into();
    let (_dirs, paths) = three_repos(&f);
    let (service, _home_dir, _home) = with_home(&f);
    service.open_path(&paths[0]).await.unwrap();
    f.hypr.add_client("0xh2", "firefox", 4000, "2", 0);
    f.hypr
        .state
        .lock()
        .unwrap()
        .ws_monitor
        .insert("4".into(), "DP-2".into());
    f.hypr.add_client("0xh4", "firefox", 4001, "4", 0);
    service.refresh_logged().await;

    // Both land on mock-1: the first becomes its Home and the other joins
    // it, rather than mock-1 having two.
    f.hypr.remove_monitor("DP-2");
    service.refresh_logged().await;
    let ws = f.hypr.workspace_of("0xh2").unwrap();
    assert_eq!(ws, "2");
    assert_eq!(f.hypr.workspace_of("0xh4").unwrap(), ws);
}

#[tokio::test]
async fn panels_with_a_placeholder_serial_are_told_apart() {
    let f = Fixture::new().await;
    f.hypr.state.lock().unwrap().monitors[0].serial = "0".into();
    f.hypr.add_monitor("DP-2", "0", "2");
    let (_dirs, paths) = three_repos(&f);
    let service = f.service();
    service.refresh_logged().await;
    let a = service.open_path(&paths[0]).await.unwrap().project;
    f.hypr.add_client("0xa1", "firefox", 4000, &a.workspace, 0);
    f.hypr.focus_monitor("DP-2");
    service.refresh_logged().await;
    let b = service.open_path(&paths[1]).await.unwrap().project;
    f.hypr.add_client("0xb1", "firefox", 4001, &b.workspace, 0);
    f.hypr.focus_monitor("mock-1");
    service.refresh_logged().await;
    assert_eq!(
        monitor_of_project(&service, b.id).as_deref(),
        Some("Mock Panel 0 (DP-2)")
    );

    // The unplug is seen, and the replug sends b back.
    f.hypr.remove_monitor("DP-2");
    service.refresh_logged().await;
    assert_eq!(f.hypr.monitor_of(&b.workspace), "mock-1");
    f.hypr.add_monitor("DP-2", "0", "3");
    service.refresh_logged().await;
    assert_eq!(f.hypr.shown("DP-2"), b.workspace);
    assert_eq!(f.hypr.shown("mock-1"), a.workspace);
}

#[tokio::test]
async fn a_project_has_a_default_model() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    assert_eq!(project.default_model, None);
    let key = project.workspace.clone();

    let set = service
        .set_default_model(&key, Some("opus[1m]"))
        .await
        .unwrap();
    assert_eq!(set.default_model.as_deref(), Some("opus[1m]"));
    // Published, and kept across a restart.
    let part = &f.hub.snapshot().parts["projects"];
    assert_eq!(part[0]["defaultModel"], "opus[1m]");
    let service = f.service();
    let listed = service.list().await.unwrap();
    assert_eq!(listed[0].default_model.as_deref(), Some("opus[1m]"));

    // Not a model name, or no such project: refused, and left as it was.
    let err = service
        .set_default_model(&key, Some("two words"))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    let err = service
        .set_default_model("nope", Some("sonnet"))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::NOT_FOUND);
    let listed = service.list().await.unwrap();
    assert_eq!(listed[0].default_model.as_deref(), Some("opus[1m]"));

    // Cleared, by null, `none` or `default`.
    for clear in [None, Some("none"), Some("default")] {
        service
            .set_default_model(&key, Some("sonnet"))
            .await
            .unwrap();
        let cleared = service.set_default_model(&key, clear).await.unwrap();
        assert_eq!(cleared.default_model, None);
    }
}

#[tokio::test]
async fn a_project_sets_what_approving_a_design_asks_for() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    assert_eq!(
        (project.approve_pull_request, project.approve_code_review),
        (None, None)
    );
    let key = project.workspace.clone();

    let set = service
        .set_approve(&key, Some(false), Some(true))
        .await
        .unwrap();
    assert_eq!(
        (set.approve_pull_request, set.approve_code_review),
        (Some(false), Some(true))
    );
    // Published, and kept across a restart.
    let part = &f.hub.snapshot().parts["projects"];
    assert_eq!(part[0]["approvePullRequest"], false);
    assert_eq!(part[0]["approveCodeReview"], true);
    let service = f.service();
    let listed = service.list().await.unwrap();
    assert_eq!(listed[0].approve_pull_request, Some(false));

    // No such project: refused. Cleared, both at once.
    let err = service
        .set_approve("nope", Some(true), None)
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::NOT_FOUND);
    let cleared = service.set_approve(&key, None, None).await.unwrap();
    assert_eq!(
        (cleared.approve_pull_request, cleared.approve_code_review),
        (None, None)
    );
}

#[tokio::test]
async fn rename_changes_only_the_name() {
    let f = Fixture::new().await;
    let service = f.service_with(Some(&f.db.path().canonicalize().unwrap()));
    let opened = service.open_path(&f.repo_path()).await.unwrap().project;
    let ws = opened.workspace.clone();

    let renamed = service
        .rename(&opened.id.to_string(), "  My\nRepo\u{200B} ")
        .await
        .unwrap();
    assert_eq!(renamed.name, "My Repo", "cleaned as a title");
    assert_eq!(renamed.workspace, ws, "the workspace stays");
    assert!(renamed.open);
    // Found by its new name, and published.
    assert_eq!(
        service.resolve(Some("My Repo")).await.unwrap().id,
        opened.id
    );
    let part = f.hub.snapshot().parts["projects"].clone();
    assert!(part
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == "My Repo"));

    for bad in ["", " \n ", "42", "Home"] {
        let err = service.rename(&ws, bad).await.unwrap_err();
        assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS, "{bad:?}");
    }
    // Home keeps its name.
    let err = service.rename("Home", "Elsewhere").await.unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    assert!(service.rename("nope", "x").await.is_err());
}

#[tokio::test]
async fn forget_deletes_a_closed_project_with_nothing_left() {
    let f = Fixture::new().await;
    let service = f.service_with(Some(&f.db.path().canonicalize().unwrap()));
    let opened = service.open_path(&f.repo_path()).await.unwrap().project;
    let ws = opened.workspace.clone();
    f.appear("0xa1", 1010, &ws, &f.repo_path(), 0);
    service.refresh_logged().await;

    let invalid = |err: RpcError| assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    // Open: refused.
    invalid(service.forget(&ws).await.unwrap_err());
    // Closed, with its terminal parked: refused.
    service.close(Some(&ws)).await.unwrap();
    invalid(service.forget(&ws).await.unwrap_err());
    // The window is gone, but an agent is still listed in it: refused.
    f.hypr.remove_client("0xa1");
    service.refresh_logged().await;
    f.hub.set(
        "agents",
        serde_json::json!([{ "id": "claude-code:x", "projectId": opened.id }]),
    );
    invalid(service.forget(&ws).await.unwrap_err());
    f.hub.set("agents", serde_json::json!([]));
    // Home never.
    invalid(service.forget("Home").await.unwrap_err());
    // Its scratch terminal is still running, hidden: refused, so the next
    // project on this workspace does not take it.
    add_scratch(&f, "0x5c", &ws, scratch::SCRATCH_WORKSPACE);
    service.refresh_logged().await;
    let err = service.forget(&ws).await.unwrap_err();
    assert!(err.message.contains("scratch"), "{}", err.message);
    f.hypr.remove_client("0x5c");
    service.refresh_logged().await;
    // A monitor unplugged while showing it remembers its workspace; that
    // goes with the project.
    service
        .inner
        .lock()
        .await
        .shown_at_removal
        .insert("mock-gone".into(), ws.clone());

    let forgotten = service.forget(&ws).await.unwrap();
    assert_eq!(forgotten.id, opened.id);
    assert!(service.inner.lock().await.shown_at_removal.is_empty());
    {
        let conn = service.store.conn();
        assert_eq!(store::get(&conn, opened.id).unwrap(), None);
        assert!(store::terminals(&conn)
            .unwrap()
            .iter()
            .all(|r| r.project_id != opened.id));
    }
    let part = f.hub.snapshot().parts["projects"].clone();
    assert!(part
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["id"] != opened.id));
    assert_eq!(
        service.forget(&ws).await.unwrap_err().code,
        strata_ipc::codes::NOT_FOUND
    );

    // Opening the directory again makes a new project.
    let again = service.open_path(&f.repo_path()).await.unwrap().project;
    assert_ne!(again.id, opened.id);
}

/// The `agent.window.open` events announced since `events` subscribed.
fn agent_window_asks(
    events: &mut tokio::sync::broadcast::Receiver<crate::state::Event>,
) -> Vec<serde_json::Value> {
    let mut asks = Vec::new();
    while let Ok(event) = events.try_recv() {
        if event.method == "agent.window.open" {
            asks.push(event.params);
        }
    }
    asks
}

/// The shell's agent window for `workspace`'s project, mapped there.
fn map_agent_window(f: &Fixture, address: &str, workspace: &str) {
    let title = format!("{AGENT_WINDOW_TITLE_PREFIX}{workspace}");
    f.hypr.state.lock().unwrap().clients.push(json!({
        "address": address, "mapped": true, "class": "org.quickshell", "pid": 77,
        "title": title, "initialTitle": title, "at": [0, 0],
        "workspace": {"address": workspace, "id": -98, "name": workspace},
    }));
}

#[tokio::test]
async fn an_empty_project_opens_its_agent_window_by_default() {
    let f = Fixture::new().await;
    let service = f.service_opening(None, None);
    let mut events = f.hub.events();

    // No terminal: the shell is asked for the agent window, once the
    // project is published.
    let opened = service.open_path(&f.repo_path()).await.unwrap();
    let project = opened.project;
    assert_eq!(opened.launched, 0);
    assert!(opened.agents);
    assert!(f.spawner.take().is_empty());
    assert_eq!(
        agent_window_asks(&mut events),
        vec![json!({"project": project.id, "agent": null})]
    );
    assert_eq!(project_info(&f, project.id)["firstOpen"], json!(null));
    assert_eq!(f.hypr.active_workspace(), project.workspace);

    // Opened again before the window maps, from the CLI or by the shell
    // itself (`"terminal": false`): it is not asked for twice.
    let again = service.open_path(&f.repo_path()).await.unwrap();
    assert!(!again.agents);
    let shell = service
        .open_key_with(&project.workspace, false)
        .await
        .unwrap();
    assert!(!shell.agents);
    assert!(agent_window_asks(&mut events).is_empty());
    assert!(f.spawner.take().is_empty());

    // Once it maps the project has a window: opening only focuses.
    map_agent_window(&f, "0xa1", &project.workspace);
    service.refresh_logged().await;
    assert!(service.inner.lock().await.agent_window_asks.is_empty());
    assert!(!service.open_path(&f.repo_path()).await.unwrap().agents);
    assert!(agent_window_asks(&mut events).is_empty());

    // Closed, the project is empty again, and it opens with it again.
    f.hypr.remove_client("0xa1");
    service.refresh_logged().await;
    assert!(service.open_path(&f.repo_path()).await.unwrap().agents);
    assert_eq!(agent_window_asks(&mut events).len(), 1);

    // An ask whose window never maps lapses, as a launch does.
    for at in service.inner.lock().await.agent_window_asks.values_mut() {
        *at = Instant::now().checked_sub(LAUNCH_TIMEOUT * 2).unwrap();
    }
    service.housekeeping().await;
    assert!(service.open_path(&f.repo_path()).await.unwrap().agents);
    assert_eq!(agent_window_asks(&mut events).len(), 1);
}

#[tokio::test]
async fn saved_terminals_restore_as_before_with_the_agent_window_default() {
    let f = Fixture::new().await;
    let service = f.service_opening(None, None);
    let ws = service
        .open_path(&f.repo_path())
        .await
        .unwrap()
        .project
        .workspace;
    // A terminal the user started is saved for the project.
    f.appear("0xa1", 5000, &ws, &f.repo_path().join("src"), 0);
    service.refresh_logged().await;
    assert_eq!(store::terminals(&service.store.conn()).unwrap().len(), 1);

    // After a reboot: the terminal comes back, and nothing else does.
    f.hypr.remove_client("0xa1");
    f.hypr.state.lock().unwrap().clients.clear();
    f.hypr.state.lock().unwrap().active_workspace = "1".into();
    let rebooted = f.service_opening(None, None);
    let mut events = f.hub.events();
    let opened = rebooted.open_key(&ws).await.unwrap();
    assert_eq!(opened.launched, 1);
    assert!(!opened.agents);
    assert!(agent_window_asks(&mut events).is_empty());
    let launches = f.spawner.take();
    assert_eq!(launches.len(), 1);
    assert_eq!(launches[0].1, f.repo_path().join("src"));
}

#[tokio::test]
async fn an_empty_project_can_open_a_terminal_and_commands_instead() {
    let f = Fixture::new().await;
    let service = f.service_opening(
        None,
        Some(vec![
            Opener::TERMINAL,
            Opener::command(vec!["firefox".into(), "--new-window".into()]),
        ]),
    );
    let mut events = f.hub.events();
    let opened = service.open_path(&f.repo_path()).await.unwrap();
    assert_eq!(opened.launched, 2);
    assert!(!opened.agents);
    assert!(agent_window_asks(&mut events).is_empty());

    let launches = f.spawner.take();
    assert_eq!(launches.len(), 2);
    // Today's terminal at the root, then the command there, in its own
    // scope but not in a terminal.
    assert!(launches[0].0.contains(&"alacritty".to_owned()));
    assert_eq!(launches[0].1, f.repo_path());
    let (argv, cwd) = &launches[1];
    assert_eq!(cwd, &f.repo_path());
    assert_eq!(argv[..3], ["systemd-run", "--user", "--scope"]);
    assert!(
        argv[3].starts_with("--unit=app-strata-firefox-"),
        "{argv:?}"
    );
    assert_eq!(argv[4..], ["--", "firefox", "--new-window"]);

    // Opened again before either maps: nothing more.
    let again = service.open_path(&f.repo_path()).await.unwrap();
    assert_eq!(again.launched, 0);
    assert!(f.spawner.take().is_empty());
}

#[tokio::test]
async fn a_project_can_open_with_its_own_list() {
    let f = Fixture::new().await;
    let service = f.service_opening(None, None);
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    let key = project.workspace.clone();
    // Nothing mapped: drop the pending ask so the next open is a first one.
    service.inner.lock().await.agent_window_asks.clear();

    let set = service
        .set_first_open(&key, Some(vec![Opener::TERMINAL]))
        .await
        .unwrap();
    assert_eq!(set.first_open, Some(vec![Opener::TERMINAL]));
    assert_eq!(
        project_info(&f, project.id)["firstOpen"],
        json!(["terminal"])
    );
    // Kept across a restart, and used instead of the default.
    let service = f.service_opening(None, None);
    let mut events = f.hub.events();
    let opened = service.open_key(&key).await.unwrap();
    assert_eq!(opened.launched, 1);
    assert!(!opened.agents);
    assert!(agent_window_asks(&mut events).is_empty());
    assert_eq!(f.spawner.take().len(), 1);
    service.inner.lock().await.launches.clear();

    // Refused, and left as it was: a bad list, or no such project.
    let err = service
        .set_first_open(&key, Some(vec![Opener::TERMINAL, Opener::TERMINAL]))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    let err = service
        .set_first_open("nope", Some(vec![]))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::NOT_FOUND);
    assert_eq!(
        service.list().await.unwrap()[0].first_open,
        Some(vec![Opener::TERMINAL])
    );

    // A custom command is the daemon config's alone.
    let err = service
        .set_first_open(&key, Some(vec![Opener::command(vec!["code".into()])]))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    // An app is taken, by its desktop id; one that is not installed is
    // skipped when the project opens.
    let set = service
        .set_first_open(&key, Some(vec![Opener::app("strata-test-not-installed")]))
        .await
        .unwrap();
    assert_eq!(
        set.first_open,
        Some(vec![Opener::app("strata-test-not-installed")])
    );
    let opened = service.open_key(&key).await.unwrap();
    assert_eq!(opened.launched, 0);
    assert!(f.spawner.take().is_empty());

    // An empty list opens nothing at all.
    service.set_first_open(&key, Some(vec![])).await.unwrap();
    let opened = service.open_key(&key).await.unwrap();
    assert_eq!(opened.launched, 0);
    assert!(!opened.agents);
    assert!(f.spawner.take().is_empty());

    // Cleared: the default again.
    let cleared = service.set_first_open(&key, None).await.unwrap();
    assert_eq!(cleared.first_open, None);
    assert!(service.open_key(&key).await.unwrap().agents);
    assert_eq!(agent_window_asks(&mut events).len(), 1);
}

#[tokio::test]
async fn home_opens_with_nothing_whatever_the_default() {
    let f = Fixture::new().await;
    let home = tempfile::tempdir().unwrap();
    for first_open in [
        None,
        Some(vec![Opener::TERMINAL, Opener::command(vec!["x".into()])]),
    ] {
        let service = f.service_opening(Some(home.path()), first_open);
        let mut events = f.hub.events();
        let opened = service.open_key("Home").await.unwrap();
        assert!(opened.project.home);
        assert_eq!(opened.launched, 0);
        assert!(!opened.agents);
        assert!(f.spawner.take().is_empty());
        assert!(agent_window_asks(&mut events).is_empty());

        // Nor can it be given a list of its own.
        let err = service
            .set_first_open("Home", Some(vec![Opener::TERMINAL]))
            .await
            .unwrap_err();
        assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    }
}

#[tokio::test]
async fn an_app_a_project_opens_with_is_put_on_it_as_it_maps() {
    let f = Fixture::new().await;
    let service = f.service_opening(None, Some(vec![Opener::command(vec!["firefox".into()])]));
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    service.refresh_logged().await;
    assert_eq!(f.spawner.take().len(), 1);
    assert_eq!(service.inner.lock().await.launches.len(), 1);

    // The user switched to another workspace before it mapped: it goes to
    // its project, and is no longer pending.
    f.hypr.add_client("0xb1", "firefox", 1010, "3", 0);
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0xb1").as_deref(),
        Some(project.workspace.as_str())
    );
    assert!(service.inner.lock().await.launches.is_empty());

    // Closed, the project opens with it again at once.
    f.hypr.remove_client("0xb1");
    service.refresh_logged().await;
    assert_eq!(service.open_path(&f.repo_path()).await.unwrap().launched, 1);
}

#[tokio::test]
async fn an_opener_that_fails_to_start_is_skipped() {
    let f = Fixture::new().await;
    let service = f.service_opening(
        None,
        Some(vec![
            Opener::command(vec!["strata-test-fail".into()]),
            Opener::TERMINAL,
            Opener::AGENTS,
        ]),
    );
    let mut events = f.hub.events();
    let opened = service.open_path(&f.repo_path()).await.unwrap();
    // The rest still open, and so does the project.
    assert_eq!(opened.launched, 1);
    assert!(opened.agents);
    assert!(opened.project.open);
    assert_eq!(agent_window_asks(&mut events).len(), 1);
}

#[tokio::test]
async fn windows_holding_idle_off_are_told_on_each_refresh() {
    let f = Fixture::new().await;
    let service = f.service();
    type Told = Arc<std::sync::Mutex<Vec<Vec<String>>>>;
    let sink = |told: &Told| {
        let told = told.clone();
        Box::new(move |classes| told.lock().unwrap().push(classes)) as super::IdleWindows
    };
    let told: Told = Arc::default();
    service.on_idle_windows(sink(&told)).await;
    // Told at once, before any refresh: none yet.
    assert_eq!(told.lock().unwrap().as_slice(), &[Vec::<String>::new()]);
    let window = |address: &str, class: &str, inhibiting: bool| {
        f.hypr.state.lock().unwrap().clients.push(json!({
            "address": address, "mapped": true, "class": class, "pid": 90,
            "title": "t", "at": [0, 0], "inhibitingIdle": inhibiting,
            "workspace": {"address": "1", "id": 1, "name": "1"},
        }));
    };
    window("0xa1", "firefox", true);
    window("0xa2", "Alacritty", false);
    service.refresh_logged().await;
    let firefox = vec!["firefox".to_owned()];
    assert_eq!(told.lock().unwrap().last().unwrap(), &firefox);

    // A sink set after a refresh (strata-core starting) is told what it
    // read.
    let late: Told = Arc::default();
    service.on_idle_windows(sink(&late)).await;
    assert_eq!(late.lock().unwrap().as_slice(), &[firefox]);

    f.hypr.state.lock().unwrap().clients[0]["inhibitingIdle"] = json!(false);
    service.refresh_logged().await;
    assert!(late.lock().unwrap().last().unwrap().is_empty());
}

// Projects1's PlaceWindow and quiet terminals (#554).

/// A window an app maps, by title and pid, on `workspace`.
fn map_app_window(f: &Fixture, address: &str, title: &str, pid: i64, workspace: &str) {
    f.hypr.state.lock().unwrap().clients.push(json!({
        "address": address, "mapped": true, "class": "dev.zed.Zed", "pid": pid,
        "title": title, "initialTitle": title, "at": [0, 0],
        "workspace": {"address": workspace, "id": 1, "name": workspace},
    }));
}

fn zed_spec(title: &str) -> WindowSpec {
    WindowSpec {
        title: Some(title.to_owned()),
        class: None,
        pid: None,
    }
}

#[tokio::test]
async fn place_window_moves_only_the_apps_own_windows() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    service.refresh_logged().await;
    map_app_window(&f, "0xb1", "notes", 500, "1");
    map_app_window(&f, "0xb2", "notes", 600, "1");
    // The app is pid 500; 600 is someone else's window of the same title.
    let owns: Owns = Arc::new(|pid| pid == 500);
    let placed = service
        .place_window("dev.zed.Zed", project.id, zed_spec("notes"), owns.clone())
        .await
        .unwrap();
    assert_eq!(placed, Some(Placed::Placed));
    assert_eq!(
        f.hypr.workspace_of("0xb1").as_deref(),
        Some(project.workspace.as_str())
    );
    assert_eq!(f.hypr.workspace_of("0xb2").as_deref(), Some("1"));
    let sent = f.hypr.dispatches();
    assert!(sent.last().unwrap().contains("follow = false"), "{sent:?}");
}

#[tokio::test]
async fn place_window_waits_for_the_window_to_map() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    service.refresh_logged().await;
    let owns: Owns = Arc::new(|pid| pid == 500);
    let placed = service
        .place_window("dev.zed.Zed", project.id, zed_spec("later"), owns.clone())
        .await
        .unwrap();
    assert_eq!(placed, Some(Placed::Waiting));
    // Another app's window of that title is not it.
    map_app_window(&f, "0xc0", "later", 600, "1");
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xc0").as_deref(), Some("1"));
    // The app's: moved once, as it maps.
    map_app_window(&f, "0xc1", "later", 500, "1");
    service.refresh_logged().await;
    assert_eq!(
        f.hypr.workspace_of("0xc1").as_deref(),
        Some(project.workspace.as_str())
    );
    // The request is spent: a second one stays.
    map_app_window(&f, "0xc2", "later", 500, "1");
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xc2").as_deref(), Some("1"));

    // At most EXPECT_MAX waits, and they go with the app.
    for i in 0..EXPECT_MAX {
        let spec = zed_spec(&format!("w{i}"));
        assert_eq!(
            service
                .place_window("dev.zed.Zed", project.id, spec, owns.clone())
                .await
                .unwrap(),
            Some(Placed::Waiting)
        );
    }
    assert_eq!(
        service
            .place_window("dev.zed.Zed", project.id, zed_spec("more"), owns.clone())
            .await
            .unwrap(),
        None
    );
    service.forget_expected("dev.zed.Zed").await;
    assert!(service.inner.lock().await.expected.is_empty());

    // Past EXPECT_FOR, a request is dropped.
    service
        .place_window("dev.zed.Zed", project.id, zed_spec("late"), owns)
        .await
        .unwrap();
    for e in &mut service.inner.lock().await.expected {
        e.until = Instant::now() - Duration::from_secs(1);
    }
    map_app_window(&f, "0xc3", "late", 500, "1");
    service.refresh_logged().await;
    assert_eq!(f.hypr.workspace_of("0xc3").as_deref(), Some("1"));
}

#[tokio::test]
async fn place_window_refuses_home() {
    let f = Fixture::new().await;
    let service = f.service();
    let home = service.list().await.unwrap().into_iter().find(|p| p.home);
    let Some(home) = home else {
        return;
    };
    let err = service
        .place_window("dev.zed.Zed", home.id, zed_spec("x"), Arc::new(|_| true))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
}

#[tokio::test]
async fn a_quiet_terminal_opens_in_its_project_without_switching() {
    let f = Fixture::new().await;
    let service = f.service();
    let project = service.open_path(&f.repo_path()).await.unwrap().project;
    service.close(Some(&project.id.to_string())).await.unwrap();
    f.spawner.take();
    let dispatches = f.hypr.dispatches().len();
    service
        .open_terminal_quietly(project.id, &f.repo_path(), &["make".to_owned()])
        .await
        .unwrap();
    let launched = f.spawner.take();
    assert_eq!(launched.len(), 1);
    assert!(
        launched[0].0.iter().any(|a| a.contains("make")),
        "{launched:?}"
    );
    // Nothing focused, nothing moved yet.
    assert_eq!(f.hypr.dispatches().len(), dispatches);
    // Its window goes where the closed project's windows wait.
    let pending = service
        .inner
        .lock()
        .await
        .launches
        .last()
        .unwrap()
        .workspace
        .clone();
    assert_eq!(
        pending,
        format!("special:strata-hidden-{}", project.workspace)
    );
}
