use std::sync::Mutex as StdMutex;

use serde_json::{json, Value};

use super::*;
use crate::state::StateHub;
use crate::store::Store;

/// Tools that write a PNG instead of capturing, and record the rest.
#[derive(Default)]
struct Fake {
    /// What `capture` does: `None` writes a PNG.
    capture: StdMutex<Option<Result<Captured, String>>>,
    copy_fails: StdMutex<Option<String>>,
    copied: StdMutex<Vec<Vec<u8>>>,
    copied_files: StdMutex<Vec<PathBuf>>,
    opened: StdMutex<Vec<PathBuf>>,
    shown: StdMutex<Vec<PathBuf>>,
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n not really the rest of one";

impl Tools for Fake {
    fn capture<'a>(
        &'a self,
        _target: Target,
        path: &'a Path,
    ) -> BoxFuture<'a, Result<Captured, String>> {
        Box::pin(async move {
            match self.capture.lock().unwrap().clone() {
                Some(result) => result,
                None => {
                    std::fs::write(path, PNG).unwrap();
                    Ok(Captured::Taken)
                }
            }
        })
    }

    fn copy<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if let Some(err) = self.copy_fails.lock().unwrap().clone() {
                return Err(err);
            }
            self.copied
                .lock()
                .unwrap()
                .push(std::fs::read(path).unwrap());
            Ok(())
        })
    }

    fn copy_file<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if let Some(err) = self.copy_fails.lock().unwrap().clone() {
                return Err(err);
            }
            self.copied_files.lock().unwrap().push(path.to_owned());
            Ok(())
        })
    }

    fn open(&self, path: &Path) -> Result<(), String> {
        self.opened.lock().unwrap().push(path.to_owned());
        Ok(())
    }

    fn show_in_folder<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.shown.lock().unwrap().push(path.to_owned());
            Ok(())
        })
    }
}

#[derive(Default)]
struct FakeAgents {
    refuse: StdMutex<Option<String>>,
    sent: StdMutex<Vec<(SendTo, Vec<u8>)>>,
    media: StdMutex<Vec<Media>>,
}

impl Agents for FakeAgents {
    fn send(&self, to: &SendTo, path: &Path, media: Media) -> Result<(), String> {
        self.media.lock().unwrap().push(media);
        if let Some(err) = self.refuse.lock().unwrap().clone() {
            return Err(err);
        }
        self.sent
            .lock()
            .unwrap()
            .push((to.clone(), std::fs::read(path).unwrap()));
        Ok(())
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    temp: PathBuf,
    saves: PathBuf,
    hub: Arc<StateHub>,
    router: Arc<Notifications>,
    tools: Arc<Fake>,
    agents: Arc<FakeAgents>,
    service: Arc<Screenshots>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("runtime/strata/screenshots");
        let saves = dir.path().join("Pictures/Screenshots");
        let hub = Arc::new(StateHub::new());
        hub.set(
            "projects",
            json!([{"id": 1, "name": "strata", "workspace": "strata", "path": "/src/strata"}]),
        );
        let router = Notifications::new(Store::open_in_memory().unwrap(), hub.clone()).unwrap();
        let tools = Arc::new(Fake::default());
        let agents = Arc::new(FakeAgents::default());
        let (service, outcomes) = Screenshots::new(
            temp.clone(),
            saves.clone(),
            router.clone(),
            hub.clone(),
            tools.clone(),
            agents.clone(),
        );
        tokio::spawn(service.clone().run(outcomes));
        Self {
            _dir: dir,
            temp,
            saves,
            hub,
            router,
            tools,
            agents,
            service,
        }
    }

    fn focus_project(&self, id: Option<i64>) {
        self.hub
            .set("hyprland", json!({"connected": true, "activeProject": id}));
    }

    fn history(&self) -> Vec<Value> {
        self.hub.snapshot().parts["notifications"]["history"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn newest(&self) -> Value {
        self.history().first().cloned().expect("a notification")
    }

    fn action_keys(n: &Value) -> Vec<String> {
        n["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["key"].as_str().unwrap().to_owned())
            .collect()
    }

    fn temp_files(&self) -> Vec<PathBuf> {
        files(&self.temp)
    }

    /// Takes a shot and waits for its toast.
    async fn take(&self) -> Value {
        let before = self.history().len();
        self.service.take(Target::Region).unwrap();
        settle().await;
        assert_eq!(self.history().len(), before + 1, "a toast");
        self.newest()
    }

    async fn invoke(&self, n: &Value, key: &str) {
        let id = n["id"].as_u64().unwrap() as u32;
        self.router.invoke(id, key).unwrap();
        settle().await;
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

/// Lets the spawned tasks (and their blocking parts) run.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn a_capture_goes_to_a_private_temp_file_with_four_actions() {
    let f = Fixture::new();
    f.focus_project(Some(1));
    let n = f.take().await;
    assert_eq!(n["summary"], "Screenshot taken");
    assert_eq!(n["app"], "Screenshots");
    assert_eq!(Fixture::action_keys(&n), ["agent", "pick", "save", "copy"]);
    let files = f.temp_files();
    assert_eq!(files.len(), 1);
    let name = files[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("Screenshot ") && name.ends_with(".png"),
        "{name}"
    );
    let mode = std::fs::metadata(&f.temp).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    assert!(n["image"].as_str().unwrap().starts_with("file://"));
}

#[tokio::test]
async fn no_send_to_agent_outside_a_project_but_send_to() {
    let f = Fixture::new();
    let n = f.take().await;
    assert_eq!(Fixture::action_keys(&n), ["pick", "save", "copy"]);
}

#[tokio::test]
async fn a_cancelled_pick_shows_nothing_and_leaves_nothing() {
    let f = Fixture::new();
    *f.tools.capture.lock().unwrap() = Some(Ok(Captured::Cancelled));
    f.service.take(Target::Region).unwrap();
    settle().await;
    assert!(f.history().is_empty());
    assert!(f.temp_files().is_empty());
    // And the next one may start.
    f.service.take(Target::Screen).unwrap();
}

#[tokio::test]
async fn a_failed_capture_says_why() {
    let f = Fixture::new();
    *f.tools.capture.lock().unwrap() = Some(Err("grimblast: Could not take screenshot".into()));
    f.service.take(Target::Window).unwrap();
    settle().await;
    let n = f.newest();
    assert_eq!(n["summary"], "Screenshot failed");
    assert_eq!(n["body"], "grimblast: Could not take screenshot");
    assert!(Fixture::action_keys(&n).is_empty());
    assert!(f.temp_files().is_empty());
}

#[tokio::test]
async fn one_capture_at_a_time() {
    let f = Fixture::new();
    f.service.take(Target::Region).unwrap();
    assert!(f.service.take(Target::Region).is_err());
    settle().await;
    f.service.take(Target::Region).unwrap();
}

#[tokio::test]
async fn copy_leaves_only_the_clipboard() {
    let f = Fixture::new();
    let n = f.take().await;
    f.invoke(&n, "copy").await;
    assert_eq!(*f.tools.copied.lock().unwrap(), vec![PNG.to_vec()]);
    assert!(f.temp_files().is_empty());
    // The toast is done with; nothing new.
    assert!(f.history().is_empty());
}

#[tokio::test]
async fn a_failed_copy_keeps_the_file_and_offers_again() {
    let f = Fixture::new();
    *f.tools.copy_fails.lock().unwrap() = Some("wl-copy: no seat".into());
    let n = f.take().await;
    f.invoke(&n, "copy").await;
    let again = f.newest();
    assert_eq!(again["summary"], "Screenshot not copied");
    assert_eq!(
        again["body"],
        "wl-copy: no seat. It is kept until you log out."
    );
    assert_eq!(Fixture::action_keys(&again), ["pick", "save", "copy"]);
    assert_eq!(f.temp_files().len(), 1);
    // The offer still works.
    *f.tools.copy_fails.lock().unwrap() = None;
    f.invoke(&again, "copy").await;
    assert!(f.temp_files().is_empty());
}

#[tokio::test]
async fn save_moves_it_into_the_folder_and_says_where() {
    let f = Fixture::new();
    let n = f.take().await;
    f.invoke(&n, "save").await;
    assert!(f.temp_files().is_empty());
    let saved = files(&f.saves);
    assert_eq!(saved.len(), 1, "made the folder and saved into it");
    assert_eq!(std::fs::read(&saved[0]).unwrap(), PNG);
    let toast = f.newest();
    assert_eq!(toast["summary"], "Screenshot saved");
    assert_eq!(toast["body"], saved[0].display().to_string());
    assert_eq!(Fixture::action_keys(&toast), ["open", "folder"]);

    f.invoke(&toast, "open").await;
    assert_eq!(*f.tools.opened.lock().unwrap(), vec![saved[0].clone()]);
}

#[tokio::test]
async fn show_in_folder_names_the_saved_file() {
    let f = Fixture::new();
    let n = f.take().await;
    f.invoke(&n, "save").await;
    let toast = f.newest();
    f.invoke(&toast, "folder").await;
    assert_eq!(*f.tools.shown.lock().unwrap(), files(&f.saves));
}

#[tokio::test]
async fn save_never_overwrites() {
    let f = Fixture::new();
    let n = f.take().await;
    let name = f.temp_files()[0].file_name().unwrap().to_owned();
    std::fs::create_dir_all(&f.saves).unwrap();
    std::fs::write(f.saves.join(&name), b"precious").unwrap();
    f.invoke(&n, "save").await;
    assert_eq!(std::fs::read(f.saves.join(&name)).unwrap(), b"precious");
    let saved = files(&f.saves);
    assert_eq!(saved.len(), 2);
    let other = saved.iter().find(|p| p.file_name() != Some(&name)).unwrap();
    assert!(other.to_string_lossy().ends_with(" (2).png"), "{other:?}");
    assert_eq!(std::fs::read(other).unwrap(), PNG);
}

#[tokio::test]
async fn a_failed_save_keeps_the_file() {
    let f = Fixture::new();
    let n = f.take().await;
    // A file where the folder should be.
    std::fs::create_dir_all(f.saves.parent().unwrap()).unwrap();
    std::fs::write(&f.saves, b"").unwrap();
    f.invoke(&n, "save").await;
    let again = f.newest();
    assert_eq!(again["summary"], "Screenshot not saved");
    assert!(again["body"].as_str().unwrap().contains("Cannot make"));
    assert_eq!(f.temp_files().len(), 1);
}

#[tokio::test]
async fn send_to_agent_goes_to_the_focused_project() {
    let f = Fixture::new();
    f.focus_project(Some(1));
    let n = f.take().await;
    f.invoke(&n, "agent").await;
    assert_eq!(
        *f.agents.sent.lock().unwrap(),
        vec![(SendTo::Project(1), PNG.to_vec())]
    );
    // Kept until logout: the staged copy alone could still be lost.
    assert_eq!(f.temp_files().len(), 1);
}

#[tokio::test]
async fn send_to_agent_falls_back_to_the_project_it_was_taken_in() {
    let f = Fixture::new();
    f.focus_project(Some(1));
    let n = f.take().await;
    f.focus_project(None);
    f.invoke(&n, "agent").await;
    assert_eq!(f.agents.sent.lock().unwrap()[0].0, SendTo::Project(1));
}

#[tokio::test]
async fn a_refused_send_says_why_and_still_offers_save_and_copy() {
    let f = Fixture::new();
    f.focus_project(Some(1));
    *f.agents.refuse.lock().unwrap() =
        Some("Screenshot x.png is 6.1 MiB: images over 3.7 MiB are not sent".into());
    let n = f.take().await;
    f.invoke(&n, "agent").await;
    let again = f.newest();
    assert_eq!(again["summary"], "Screenshot not sent");
    assert_eq!(
        again["body"],
        "Screenshot x.png is 6.1 MiB: images over 3.7 MiB are not sent. It is kept until you log out."
    );
    assert_eq!(Fixture::action_keys(&again), ["pick", "save", "copy"]);
    assert_eq!(f.temp_files().len(), 1);
}

/// The `screenshot.pick` events announced so far.
fn picks(events: &mut tokio::sync::broadcast::Receiver<crate::state::Event>) -> Vec<Value> {
    let mut found = Vec::new();
    while let Ok(e) = events.try_recv() {
        if e.method == "screenshot.pick" {
            found.push(e.params);
        }
    }
    found
}

fn id_of(n: &Value) -> u32 {
    n["id"].as_u64().unwrap() as u32
}

#[tokio::test]
async fn send_to_waits_for_the_picker_then_sends_to_the_agent_chosen() {
    let f = Fixture::new();
    f.focus_project(Some(1));
    let mut events = f.hub.events();
    let n = f.take().await;
    f.invoke(&n, "pick").await;
    // The toast is closed; the shot waits under its id.
    assert!(f.history().is_empty());
    assert_eq!(
        picks(&mut events),
        vec![
            json!({"shot": n["id"], "project": 1, "image": n["image"], "recording": false, "mimes": ["image/png"]})
        ]
    );
    f.service
        .send(id_of(&n), SendTo::Agent("claude-code:a".into()))
        .await
        .unwrap();
    assert_eq!(
        *f.agents.sent.lock().unwrap(),
        vec![(SendTo::Agent("claude-code:a".into()), PNG.to_vec())]
    );
    // Used: neither a second send nor a cancel finds it.
    let err = f
        .service
        .send(id_of(&n), SendTo::Project(1))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::NOT_FOUND);
    assert!(f.service.cancel(id_of(&n)).is_err());
    assert!(f.history().is_empty());
    assert_eq!(f.temp_files().len(), 1);
}

#[tokio::test]
async fn send_to_is_offered_outside_a_project_and_can_name_one() {
    let f = Fixture::new();
    let mut events = f.hub.events();
    let n = f.take().await;
    f.invoke(&n, "pick").await;
    assert_eq!(
        picks(&mut events),
        vec![
            json!({"shot": n["id"], "project": null, "image": n["image"], "recording": false, "mimes": ["image/png"]})
        ]
    );
    f.service.send(id_of(&n), SendTo::Project(1)).await.unwrap();
    assert_eq!(f.agents.sent.lock().unwrap()[0].0, SendTo::Project(1));
}

#[tokio::test]
async fn only_a_shot_waiting_for_a_pick_can_be_sent_or_cancelled() {
    let f = Fixture::new();
    let n = f.take().await;
    // Its toast is up, but Send to… was not chosen.
    let err = f
        .service
        .send(id_of(&n), SendTo::Project(1))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::NOT_FOUND);
    assert!(f.service.cancel(id_of(&n)).is_err());
    assert!(f.service.cancel(999).is_err());
    assert!(f.agents.sent.lock().unwrap().is_empty());
    assert_eq!(f.history().len(), 1, "the toast is untouched");
}

#[tokio::test]
async fn a_cancelled_pick_offers_the_same_file_again() {
    let f = Fixture::new();
    f.focus_project(Some(1));
    let n = f.take().await;
    f.invoke(&n, "pick").await;
    f.service.cancel(id_of(&n)).unwrap();
    let again = f.newest();
    assert_ne!(again["id"], n["id"]);
    assert_eq!(again["summary"], "Screenshot taken");
    assert_eq!(again["image"], n["image"]);
    assert_eq!(
        Fixture::action_keys(&again),
        ["agent", "pick", "save", "copy"]
    );
    assert_eq!(f.temp_files().len(), 1);
    // And it still works.
    f.invoke(&again, "copy").await;
    assert!(f.temp_files().is_empty());
}

#[tokio::test]
async fn a_refused_pick_says_why_and_offers_the_file_again() {
    let f = Fixture::new();
    *f.agents.refuse.lock().unwrap() = Some("no agent claude-code:gone".into());
    let n = f.take().await;
    f.invoke(&n, "pick").await;
    let err = f
        .service
        .send(id_of(&n), SendTo::Agent("claude-code:gone".into()))
        .await
        .unwrap_err();
    assert_eq!(err.message, "no agent claude-code:gone");
    let again = f.newest();
    assert_eq!(again["summary"], "Screenshot not sent");
    assert_eq!(
        again["body"],
        "no agent claude-code:gone. It is kept until you log out."
    );
    assert_eq!(Fixture::action_keys(&again), ["pick", "save", "copy"]);
}

#[tokio::test]
async fn a_second_pick_offers_the_first_shot_again() {
    let f = Fixture::new();
    let mut events = f.hub.events();
    let first = f.take().await;
    f.invoke(&first, "pick").await;
    let second = f.take().await;
    f.invoke(&second, "pick").await;
    assert_eq!(picks(&mut events).len(), 2);
    // The first is back in a toast; the picker has the second.
    let back = f.newest();
    assert_eq!(back["summary"], "Screenshot taken");
    assert_eq!(back["image"], first["image"]);
    assert!(f.service.cancel(id_of(&first)).is_err());
    f.service
        .send(id_of(&second), SendTo::Project(1))
        .await
        .unwrap();
    assert_eq!(f.agents.sent.lock().unwrap().len(), 1);
    assert_eq!(f.temp_files().len(), 2);
}

#[tokio::test]
async fn the_rpc_takes_exactly_one_target_and_never_a_path() {
    let f = Fixture::new();
    let mut registry = Registry::new();
    register(&mut registry, f.service.clone());
    let n = f.take().await;
    f.invoke(&n, "pick").await;
    let shot = n["id"].clone();
    for params in [
        json!({"shot": shot}),
        json!({"shot": shot, "agent": "claude-code:a", "project": 1}),
        json!({"shot": shot, "project": 1, "path": "/etc/passwd"}),
    ] {
        let err = registry
            .call("screenshot.send", params.clone())
            .await
            .unwrap_err();
        assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS, "{params}");
    }
    assert!(f.agents.sent.lock().unwrap().is_empty());
    let reply = registry
        .call(
            "screenshot.send",
            json!({"shot": shot, "agent": "claude-code:a"}),
        )
        .await
        .unwrap();
    assert_eq!(reply, Value::Null);
    assert_eq!(f.agents.sent.lock().unwrap().len(), 1);

    let n = f.take().await;
    f.invoke(&n, "pick").await;
    registry
        .call("screenshot.cancel", json!({"shot": n["id"]}))
        .await
        .unwrap();
    assert_eq!(f.newest()["summary"], "Screenshot taken");
}

#[tokio::test]
async fn an_ignored_toast_leaves_the_file() {
    let f = Fixture::new();
    let n = f.take().await;
    f.router.dismiss(n["id"].as_u64().unwrap() as u32).unwrap();
    settle().await;
    assert_eq!(f.temp_files().len(), 1);
    assert!(f.service.shots().is_empty());
}

#[tokio::test]
async fn focus_mode_still_shows_the_toast() {
    let f = Fixture::new();
    f.focus_project(Some(1));
    f.router.set_focus(Some("1"), Some(true), None).unwrap();
    let n = f.take().await;
    assert_eq!(n["project"], "1");
    let toasts = f.hub.snapshot().parts["notifications"]["toasts"].clone();
    assert!(toasts.as_array().unwrap().contains(&n["id"]), "{toasts}");
}

#[test]
fn an_escaped_pick_is_a_cancel_not_a_failure() {
    assert!(cancelled(b""));
    assert!(cancelled(b"  \n"));
    assert!(cancelled(b"selection cancelled\n"));
    assert!(!cancelled(
        b"Error: HYPRLAND_INSTANCE_SIGNATURE not set! (is hyprland running?)\n"
    ));
}

#[test]
fn save_dir_expands_home_and_defaults_to_pictures() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    assert_eq!(save_dir(None), home.join("Pictures/Screenshots"));
    assert_eq!(save_dir(Some("~/Shots")), home.join("Shots"));
    assert_eq!(save_dir(Some("/data/shots")), PathBuf::from("/data/shots"));
}

#[test]
fn file_uris_are_percent_encoded() {
    assert_eq!(
        file_uri(Path::new("/home/u/Screenshot 2026-12-22 14.02.33.png")),
        "file:///home/u/Screenshot%202026-12-22%2014.02.33.png"
    );
    assert_eq!(file_uri(Path::new("/a/b#c")), "file:///a/b%23c");
}

#[test]
fn stamps_have_no_colons() {
    let s = stamp();
    assert!(!s.contains(':') && !s.contains('/'), "{s}");
}

// For the Screenshot portal (#292).

#[tokio::test]
async fn an_apps_capture_is_handed_over_without_a_toast() {
    let f = Fixture::new();
    let path = f
        .service
        .capture_for_app(Target::Window)
        .await
        .unwrap()
        .unwrap();
    settle().await;
    assert!(f.history().is_empty(), "no toast");
    assert_eq!(f.temp_files(), vec![path.clone()]);
    assert_eq!(std::fs::read(&path).unwrap(), PNG);
    let mode = std::fs::metadata(&f.temp).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    assert!(file_uri(&path).starts_with("file:///"));
    // Not busy afterwards: a key's shot can follow.
    f.take().await;
}

#[tokio::test]
async fn an_apps_cancelled_or_failed_capture_leaves_nothing() {
    let f = Fixture::new();
    *f.tools.capture.lock().unwrap() = Some(Ok(Captured::Cancelled));
    assert_eq!(f.service.capture_for_app(Target::Region).await, Ok(None));
    assert!(f.temp_files().is_empty());

    // grimblast said it took one, but wrote nothing.
    *f.tools.capture.lock().unwrap() = Some(Ok(Captured::Taken));
    assert!(f.service.capture_for_app(Target::Screen).await.is_err());
    assert!(f.temp_files().is_empty());

    *f.tools.capture.lock().unwrap() = Some(Err("grimblast: no output".into()));
    assert_eq!(
        f.service.capture_for_app(Target::Screen).await,
        Err("grimblast: no output".into())
    );
    assert!(f.temp_files().is_empty());
    settle().await;
    assert!(f.history().is_empty(), "no toast for an app's failure");
}

#[tokio::test]
async fn an_apps_capture_waits_for_none_already_under_way() {
    let f = Fixture::new();
    f.service.busy.store(true, Ordering::SeqCst);
    assert!(f.service.capture_for_app(Target::Screen).await.is_err());
    // It did not take the flag from the capture under way.
    assert!(f.service.busy.load(Ordering::SeqCst));
}

#[tokio::test]
async fn a_dropped_capture_stops_grimblasts_children() {
    // A grimblast whose pick (here a sleep) runs as a child, as slurp and
    // the freeze do.
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("child.pid");
    let script = dir.path().join("grimblast");
    crate::test_support::write_executable(
        &script,
        format!(
            "#!/bin/sh\nsleep 30 &\necho $! > '{}'\nwait\n",
            pidfile.display()
        ),
    );
    let programs = Programs {
        grimblast: script.to_string_lossy().into_owned(),
        copy: "true".into(),
        open: "true".into(),
        launcher: Vec::new(),
        hypr: crate::hypr::Locator::Dir("/nonexistent".into()),
    };
    let out = dir.path().join("shot.png");
    let capture = programs.capture(Target::Region, &out);
    let started = async {
        for _ in 0..200 {
            if let Ok(pid) = std::fs::read_to_string(&pidfile) {
                if !pid.trim().is_empty() {
                    return pid.trim().to_owned();
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the fake grimblast never started its child");
    };
    let pid = tokio::select! {
        _ = capture => panic!("the capture ended by itself"),
        pid = started => pid,
    };
    // The capture is dropped: the child goes with it.
    let alive = || {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|stat| !stat.contains(") Z "))
    };
    for _ in 0..200 {
        if !alive() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("grimblast's child outlived the dropped capture");
}

// --- recordings (#434) ---------------------------------------------------------

impl Fixture {
    /// A stopped recording at a temporary path, offered.
    fn offer_recording(&self) -> (PathBuf, Value) {
        let dir = self._dir.path().join("runtime/strata/recordings");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Recording 2026-12-26 14.02.11.mp4");
        std::fs::write(&path, b"\0\0\0\x20ftypisom").unwrap();
        let before = self.history().len();
        self.service.offer_recording(
            path.clone(),
            Some("1".into()),
            "Recording, 0:42",
            TAKEN_BODY,
        );
        assert_eq!(self.history().len(), before + 1, "a toast");
        (path, self.newest())
    }
}

#[tokio::test]
async fn a_recording_is_offered_as_a_screenshot_is_without_a_preview() {
    let f = Fixture::new();
    f.focus_project(Some(1));
    let (_path, n) = f.offer_recording();
    assert_eq!(n["app"], "Recordings");
    assert_eq!(n["summary"], "Recording, 0:42");
    assert_eq!(Fixture::action_keys(&n), ["agent", "pick", "save", "copy"]);
    assert_eq!(n["image"], Value::Null);
}

#[tokio::test]
async fn a_recordings_copy_names_the_file_which_stays() {
    let f = Fixture::new();
    let (path, n) = f.offer_recording();
    f.invoke(&n, "copy").await;
    assert_eq!(*f.tools.copied_files.lock().unwrap(), vec![path.clone()]);
    assert!(f.tools.copied.lock().unwrap().is_empty());
    assert!(path.exists());
}

#[tokio::test]
async fn a_recording_is_saved_to_the_recordings_folder() {
    let f = Fixture::new();
    let videos = f._dir.path().join("Videos/Clips");
    f.service.set_recordings_dir(videos.clone());
    let (path, n) = f.offer_recording();
    f.invoke(&n, "save").await;
    assert!(!path.exists());
    assert_eq!(
        files(&videos),
        vec![videos.join("Recording 2026-12-26 14.02.11.mp4")]
    );
    assert!(files(&f.saves).is_empty());
    let saved = f.newest();
    assert_eq!(saved["summary"], "Recording saved");
    assert_eq!(saved["app"], "Recordings");
    // Saved again under the same stamp: a number, never an overwrite.
    let (_, n) = f.offer_recording();
    f.invoke(&n, "save").await;
    assert_eq!(files(&videos).len(), 2);
    assert!(videos
        .join("Recording 2026-12-26 14.02.11 (2).mp4")
        .exists());
}

#[tokio::test]
async fn a_recording_goes_to_the_agent_as_a_recording() {
    let f = Fixture::new();
    f.focus_project(Some(1));
    let mut events = f.hub.events();
    let (path, n) = f.offer_recording();
    f.invoke(&n, "pick").await;
    assert_eq!(
        picks(&mut events),
        vec![
            json!({"shot": n["id"], "project": 1, "image": null, "recording": true, "mimes": ["video/mp4"]})
        ]
    );
    f.service.send(id_of(&n), SendTo::Project(1)).await.unwrap();
    assert_eq!(*f.agents.media.lock().unwrap(), vec![Media::Recording]);
    // Sent as its path: the file stays.
    assert!(path.exists());
}

#[test]
fn recordings_dir_defaults_to_videos() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    assert_eq!(recordings_dir(None), home.join("Videos/Recordings"));
    assert_eq!(recordings_dir(Some("~/Clips")), home.join("Clips"));
}

// Share targets (#574).

mod sharing {
    use std::sync::{Arc, Mutex as StdMutex};

    use serde_json::Value;

    use super::*;
    use crate::extapp::{Approval, BoxFuture as ExtFuture, Grants, Val};
    use crate::portal::dialog::{BoxFuture as DialogFuture, Dialogs, Placer};
    use crate::sendto::{Item, Sharing, Signals};

    const APP: &str = "org.example.Chat";
    const OWNER: &str = ":1.10";

    struct NoGrants;

    impl Grants for NoGrants {
        fn lookup<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
        ) -> ExtFuture<'a, zbus::Result<Option<Vec<String>>>> {
            Box::pin(async { Ok(None) })
        }

        fn answer<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: bool,
            _: &'a str,
        ) -> ExtFuture<'a, zbus::Result<()>> {
            Box::pin(async { Ok(()) })
        }
    }

    /// The share ids offered to the app.
    #[derive(Default)]
    struct Offers(StdMutex<Vec<String>>);

    impl Signals for Offers {
        fn approval<'a>(&'a self, _: &'a str, _: Approval) -> ExtFuture<'a, ()> {
            Box::pin(async {})
        }

        fn offered<'a>(
            &'a self,
            _: &'a str,
            share: &'a str,
            _: &'a str,
            _: &'a [Item],
            _: &'a str,
        ) -> ExtFuture<'a, ()> {
            Box::pin(async move { self.0.lock().unwrap().push(share.to_owned()) })
        }
    }

    struct NoPlace;

    impl Placer for NoPlace {
        fn monitor<'a>(&'a self, _: &'a str) -> DialogFuture<'a, Option<String>> {
            Box::pin(async { None })
        }
    }

    struct Rig {
        f: Fixture,
        sharing: Arc<Sharing>,
        offers: Arc<Offers>,
    }

    /// A fixture whose screenshots can go to Chat's `image` target, which
    /// Nix approved.
    async fn rig() -> Rig {
        let f = Fixture::new();
        let dialogs = Dialogs::new(f.hub.clone(), Arc::new(NoPlace));
        let sharing = Sharing::new(f.hub.clone(), dialogs, [(APP.to_owned(), true)]);
        let offers = Arc::new(Offers::default());
        sharing.attach(Arc::new(NoGrants), offers.clone());
        let target = [
            ("id", Val::Str("image".into())),
            ("label", Val::Str("Send to a chat".into())),
            ("accepts", Val::Strs(vec!["image/*".into()])),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        sharing.set(OWNER, APP, "Chat", &[target]).await.unwrap();
        f.service.use_sharing(sharing.clone());
        Rig { f, sharing, offers }
    }

    impl Rig {
        /// Takes a shot, picks Send to…, and sends it to Chat; returns the
        /// share and the shot's first toast.
        async fn shared(&self) -> (String, Value) {
            let n = self.f.take().await;
            self.f.invoke(&n, "pick").await;
            let reply = self.f.service.share(id_of(&n), APP, "image").await.unwrap();
            assert_eq!(reply["opens"], false);
            assert_eq!(reply["appName"], "Chat");
            let share = self.offers.0.lock().unwrap().last().cloned().unwrap();
            (share, n)
        }
    }

    #[tokio::test]
    async fn a_shot_sent_is_done_with_and_its_target_gets_the_quick_button() {
        let r = rig().await;
        r.f.focus_project(Some(1));
        let (share, _) = r.shared().await;
        let handed = r.sharing.take(OWNER, &share).await.unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut std::fs::File::from(handed.into_iter().next().unwrap().1),
            &mut bytes,
        )
        .unwrap();
        assert_eq!(bytes, PNG);
        r.sharing.done(OWNER, &share, "sent", "").unwrap();
        settle().await;
        assert!(r.f.history().is_empty(), "no toast again");
        // The next shot offers Chat first, in place of Send to agent.
        let n = r.f.take().await;
        assert_eq!(
            Fixture::action_keys(&n),
            ["share-last", "pick", "save", "copy"]
        );
        assert_eq!(n["actions"][0]["label"], "Send to Chat");
        r.f.invoke(&n, "share-last").await;
        assert_eq!(r.offers.0.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn the_quick_button_falls_back_when_the_app_has_gone() {
        let r = rig().await;
        r.f.focus_project(Some(1));
        let (share, _) = r.shared().await;
        r.sharing.done(OWNER, &share, "sent", "").unwrap();
        settle().await;
        r.sharing.owner_gone(OWNER);
        let n = r.f.take().await;
        assert_eq!(Fixture::action_keys(&n), ["agent", "pick", "save", "copy"]);
    }

    #[tokio::test]
    async fn cancelled_failed_or_unanswered_offers_the_toast_again() {
        for (outcome, message, body) in [
            ("cancelled", "", crate::screenshot::TAKEN_BODY.to_owned()),
            (
                "failed",
                "Not signed in",
                "Chat: Not signed in. It is kept until you log out.".to_owned(),
            ),
        ] {
            let r = rig().await;
            let (share, _) = r.shared().await;
            r.sharing.done(OWNER, &share, outcome, message).unwrap();
            settle().await;
            let n = r.f.newest();
            assert_eq!(n["body"], body, "{outcome}");
            assert!(Fixture::action_keys(&n).contains(&"pick".to_owned()));
            assert_eq!(r.f.temp_files().len(), 1, "the file stays");
        }
        let r = rig().await;
        let (_, _) = r.shared().await;
        r.sharing.owner_gone(OWNER);
        settle().await;
        assert_eq!(
            r.f.newest()["body"],
            "Chat closed. It is kept until you log out."
        );
    }

    #[tokio::test]
    async fn a_target_that_does_not_take_it_says_so_in_a_toast() {
        let r = rig().await;
        let (_, n) = r.f.offer_recording();
        r.f.invoke(&n, "pick").await;
        let err =
            r.f.service
                .share(id_of(&n), APP, "image")
                .await
                .unwrap_err();
        assert_eq!(err.message, "Chat: Send to a chat does not take this");
        settle().await;
        assert_eq!(r.f.newest()["summary"], "Recording not sent");
        assert!(r.offers.0.lock().unwrap().is_empty());
    }
}
