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
    sent: StdMutex<Vec<(i64, Vec<u8>)>>,
}

impl Agents for FakeAgents {
    fn send(&self, project: i64, path: &Path) -> Result<(), String> {
        if let Some(err) = self.refuse.lock().unwrap().clone() {
            return Err(err);
        }
        self.sent
            .lock()
            .unwrap()
            .push((project, std::fs::read(path).unwrap()));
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
async fn a_capture_goes_to_a_private_temp_file_with_three_actions() {
    let f = Fixture::new();
    f.focus_project(Some(1));
    let n = f.take().await;
    assert_eq!(n["summary"], "Screenshot taken");
    assert_eq!(n["app"], "Screenshots");
    assert_eq!(Fixture::action_keys(&n), ["agent", "save", "copy"]);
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
async fn no_send_to_agent_outside_a_project() {
    let f = Fixture::new();
    let n = f.take().await;
    assert_eq!(Fixture::action_keys(&n), ["save", "copy"]);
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
    assert_eq!(Fixture::action_keys(&again), ["save", "copy"]);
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
    assert_eq!(*f.agents.sent.lock().unwrap(), vec![(1, PNG.to_vec())]);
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
    assert_eq!(f.agents.sent.lock().unwrap()[0].0, 1);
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
    assert_eq!(Fixture::action_keys(&again), ["save", "copy"]);
    assert_eq!(f.temp_files().len(), 1);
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
    f.router.set_focus(Some("1"), Some(true)).unwrap();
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
