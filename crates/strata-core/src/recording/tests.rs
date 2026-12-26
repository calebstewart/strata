use std::sync::Mutex as StdMutex;

use super::*;
use crate::store::Store;

/// What the fake recorder does when it is interrupted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OnStop {
    /// Writes the file and exits cleanly.
    Write,
    /// Exits cleanly having written nothing.
    Nothing,
}

/// A recorder that exits when told to (or interrupted).
struct FakeRunning {
    path: PathBuf,
    on_stop: OnStop,
    exits: mpsc::UnboundedReceiver<Result<(), String>>,
    exit_tx: mpsc::UnboundedSender<Result<(), String>>,
    exited: Option<Result<(), String>>,
    log: Arc<StdMutex<Vec<&'static str>>>,
}

impl Running for FakeRunning {
    fn pid(&self) -> Option<u32> {
        Some(4242)
    }

    fn interrupt(&mut self) {
        self.log.lock().unwrap().push("interrupt");
        if self.on_stop == OnStop::Write {
            std::fs::write(&self.path, b"\0\0\0\x20ftypisom").unwrap();
        }
        let _ = self.exit_tx.send(Ok(()));
    }

    fn kill(&mut self) {
        self.log.lock().unwrap().push("kill");
        let _ = self.exit_tx.send(Err("killed".into()));
    }

    fn wait(&mut self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            if let Some(done) = &self.exited {
                return done.clone();
            }
            let done = self.exits.recv().await.unwrap_or(Ok(()));
            self.exited = Some(done.clone());
            done
        })
    }
}

struct FakeTools {
    on_stop: OnStop,
    free: Option<u64>,
    start_fails: Option<String>,
    /// To make the running recorder exit by itself.
    exit: StdMutex<Option<mpsc::UnboundedSender<Result<(), String>>>>,
    started: StdMutex<Vec<PathBuf>>,
    log: Arc<StdMutex<Vec<&'static str>>>,
}

impl FakeTools {
    fn new(on_stop: OnStop) -> Self {
        Self {
            on_stop,
            free: None,
            start_fails: None,
            exit: StdMutex::new(None),
            started: StdMutex::new(Vec::new()),
            log: Arc::default(),
        }
    }
}

impl Tools for FakeTools {
    fn start(&self, path: &Path) -> Result<Box<dyn Running>, String> {
        if let Some(err) = &self.start_fails {
            return Err(err.clone());
        }
        self.started.lock().unwrap().push(path.to_owned());
        let (exit_tx, exits) = mpsc::unbounded_channel();
        *self.exit.lock().unwrap() = Some(exit_tx.clone());
        Ok(Box::new(FakeRunning {
            path: path.to_owned(),
            on_stop: self.on_stop,
            exits,
            exit_tx,
            exited: None,
            log: self.log.clone(),
        }))
    }

    fn free(&self, _dir: &Path) -> Option<u64> {
        self.free
    }
}

/// An offered recording: its path, project, summary and body.
type Offered = (PathBuf, Option<String>, String, String);

#[derive(Default)]
struct FakeOffer {
    offered: StdMutex<Vec<Offered>>,
    failed: StdMutex<Vec<(String, String)>>,
}

impl Offer for FakeOffer {
    fn offer(&self, path: PathBuf, project: Option<String>, summary: &str, body: &str) {
        self.offered
            .lock()
            .unwrap()
            .push((path, project, summary.into(), body.into()));
    }

    fn fail(&self, summary: &str, body: &str) {
        self.failed
            .lock()
            .unwrap()
            .push((summary.into(), body.into()));
    }
}

type Pick = Arc<StdMutex<Option<oneshot::Sender<Value>>>>;

struct Fixture {
    _dir: tempfile::TempDir,
    temp: PathBuf,
    hub: Arc<StateHub>,
    tools: Arc<FakeTools>,
    offer: Arc<FakeOffer>,
    pick: Pick,
    captured: Arc<StdMutex<Vec<Option<capture::Recording>>>>,
    recorder: Arc<Recorder>,
}

impl Fixture {
    fn new(tools: FakeTools, max: Duration) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("runtime/strata/recordings");
        let hub = Arc::new(StateHub::new());
        hub.set("hyprland", json!({"activeProject": 1}));
        let router = Notifications::new(Store::open_in_memory().unwrap(), hub.clone()).unwrap();
        let tools = Arc::new(tools);
        let offer = Arc::new(FakeOffer::default());
        let pick: Pick = Arc::default();
        let expect: Expect = {
            let pick = pick.clone();
            Arc::new(move || {
                let (tx, rx) = oneshot::channel();
                *pick.lock().unwrap() = Some(tx);
                rx
            })
        };
        let recorder = Recorder::new(
            temp.clone(),
            max,
            hub.clone(),
            router,
            tools.clone(),
            expect,
            offer.clone(),
        );
        let captured = Arc::new(StdMutex::new(Vec::new()));
        {
            let captured = captured.clone();
            recorder.on_capture(Arc::new(move |r| captured.lock().unwrap().push(r)));
        }
        Self {
            _dir: dir,
            temp,
            hub,
            tools,
            offer,
            pick,
            captured,
            recorder,
        }
    }

    fn part(&self) -> Value {
        self.hub.snapshot().parts["recording"].clone()
    }

    fn state(&self) -> String {
        self.part()["state"].as_str().unwrap().to_owned()
    }

    async fn until(&self, state: &str) {
        for _ in 0..200 {
            if self.state() == state {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("never {state}: {}", self.part());
    }

    /// Answers the picker with `target`.
    fn choose(&self, target: Value) {
        let tx = self.pick.lock().unwrap().take().expect("no pick expected");
        tx.send(target).unwrap();
    }

    fn files(&self) -> usize {
        std::fs::read_dir(&self.temp).map_or(0, |d| d.count())
    }
}

const LONG: Duration = Duration::from_secs(3600);

#[tokio::test]
async fn a_recording_is_picked_runs_and_is_offered_once_stopped() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), LONG);
    assert_eq!(f.state(), "idle");
    f.recorder.start().unwrap();
    f.until("picking").await;
    // A second start meanwhile is refused.
    assert!(f.recorder.start().is_err());
    for _ in 0..200 {
        if f.pick.lock().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    f.choose(json!({"window": "Notes", "class": "obsidian", "project": 1}));
    f.until("recording").await;
    let part = f.part();
    assert!(part["started"].as_u64().unwrap() > 0);
    assert_eq!(part["target"]["window"], "Notes");
    {
        let captured = f.captured.lock().unwrap();
        let r = captured[0].as_ref().unwrap();
        assert_eq!(r.pid, Some(4242));
        assert_eq!(r.started, part["started"].as_u64().unwrap());
    }

    f.recorder.stop().unwrap();
    f.until("idle").await;
    assert_eq!(*f.tools.log.lock().unwrap(), vec!["interrupt"]);
    let offered = f.offer.offered.lock().unwrap().clone();
    assert_eq!(offered.len(), 1);
    let (path, project, summary, body) = &offered[0];
    assert!(path.exists());
    assert!(path
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("Recording "));
    assert_eq!(project.as_deref(), Some("1"));
    assert_eq!(summary, "Recording, 0:00");
    assert_eq!(body, screenshot::TAKEN_BODY);
    // The capture service is told it ended.
    assert!(f.captured.lock().unwrap().last().unwrap().is_none());
    // Stopped: nothing to stop.
    assert!(f.recorder.stop().is_err());
}

/// Starts a recording and waits for its pick to be expected.
async fn picking(f: &Fixture) {
    f.recorder.start().unwrap();
    for _ in 0..200 {
        if f.pick.lock().unwrap().is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no pick expected");
}

#[tokio::test]
async fn a_cancelled_pick_stops_the_recorder_and_leaves_nothing() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), LONG);
    picking(&f).await;
    // The picker closed: the share service drops the answer.
    f.pick.lock().unwrap().take();
    f.until("idle").await;
    assert_eq!(f.files(), 0);
    assert!(f.offer.offered.lock().unwrap().is_empty());
    assert!(f.offer.failed.lock().unwrap().is_empty());
    assert!(f.captured.lock().unwrap().is_empty());
}

#[tokio::test]
async fn stopping_while_picking_cancels() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), LONG);
    picking(&f).await;
    f.recorder.stop().unwrap();
    f.until("idle").await;
    assert_eq!(*f.tools.log.lock().unwrap(), vec!["kill"]);
    assert_eq!(f.files(), 0);
    assert!(f.offer.offered.lock().unwrap().is_empty());
}

#[tokio::test]
async fn toggling_starts_then_stops() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), LONG);
    assert_eq!(f.recorder.toggle().unwrap(), json!({"recording": true}));
    for _ in 0..200 {
        if f.pick.lock().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    f.choose(json!({"screen": "DP-1"}));
    f.until("recording").await;
    assert_eq!(f.recorder.toggle().unwrap(), json!({"recording": false}));
    f.until("idle").await;
    assert_eq!(f.offer.offered.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_recorder_that_fails_before_the_pick_says_why() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), LONG);
    picking(&f).await;
    let exit = f.tools.exit.lock().unwrap().clone().unwrap();
    exit.send(Err("gpu-screen-recorder: no portal".into()))
        .unwrap();
    f.until("idle").await;
    assert_eq!(
        *f.offer.failed.lock().unwrap(),
        vec![(
            "Recording failed".to_owned(),
            "gpu-screen-recorder: no portal".to_owned()
        )]
    );
}

#[tokio::test]
async fn a_recorder_that_cannot_start_says_why() {
    let mut tools = FakeTools::new(OnStop::Write);
    tools.start_fails = Some("Cannot run gpu-screen-recorder: not found".into());
    let f = Fixture::new(tools, LONG);
    f.recorder.start().unwrap();
    f.until("idle").await;
    for _ in 0..200 {
        if !f.offer.failed.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(f.offer.failed.lock().unwrap().len(), 1);
    assert_eq!(f.files(), 0);
}

#[tokio::test]
async fn the_time_limit_stops_it_and_says_so() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), Duration::ZERO);
    picking(&f).await;
    f.choose(json!({"screen": "DP-1"}));
    for _ in 0..400 {
        if !f.offer.offered.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let offered = f.offer.offered.lock().unwrap().clone();
    assert_eq!(offered.len(), 1);
    assert!(
        offered[0].3.starts_with("Stopped at the 0-second limit."),
        "{}",
        offered[0].3
    );
}

#[tokio::test]
async fn a_nearly_full_temporary_folder_stops_it() {
    let mut tools = FakeTools::new(OnStop::Write);
    tools.free = Some(MIN_FREE - 1);
    let f = Fixture::new(tools, LONG);
    picking(&f).await;
    f.choose(json!({"screen": "DP-1"}));
    for _ in 0..400 {
        if !f.offer.offered.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let offered = f.offer.offered.lock().unwrap().clone();
    assert!(offered[0].3.contains("nearly full"), "{}", offered[0].3);
}

#[tokio::test]
async fn a_recording_with_nothing_written_is_a_failure() {
    let f = Fixture::new(FakeTools::new(OnStop::Nothing), LONG);
    picking(&f).await;
    f.choose(json!({"screen": "DP-1"}));
    f.until("recording").await;
    f.recorder.stop().unwrap();
    f.until("idle").await;
    assert!(f.offer.offered.lock().unwrap().is_empty());
    assert_eq!(
        f.offer.failed.lock().unwrap()[0],
        (
            "Recording failed".to_owned(),
            "gpu-screen-recorder wrote nothing.".to_owned()
        )
    );
}

#[tokio::test]
async fn a_recorder_that_dies_mid_recording_still_offers_what_it_wrote() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), LONG);
    picking(&f).await;
    f.choose(json!({"screen": "DP-1"}));
    f.until("recording").await;
    let path = f.tools.started.lock().unwrap()[0].clone();
    std::fs::write(&path, b"some frames").unwrap();
    let exit = f.tools.exit.lock().unwrap().clone().unwrap();
    exit.send(Err("gpu-screen-recorder: GPU reset".into()))
        .unwrap();
    f.until("idle").await;
    let offered = f.offer.offered.lock().unwrap().clone();
    assert_eq!(offered.len(), 1);
    assert!(
        offered[0]
            .3
            .starts_with("It stopped badly (gpu-screen-recorder: GPU reset)."),
        "{}",
        offered[0].3
    );
}

#[test]
fn durations_read_as_a_clock() {
    assert_eq!(duration_text(Duration::from_secs(0)), "0:00");
    assert_eq!(duration_text(Duration::from_secs(42)), "0:42");
    assert_eq!(duration_text(Duration::from_secs(725)), "12:05");
    assert_eq!(duration_text(Duration::from_secs(3723)), "1:02:03");
    assert_eq!(limit_text(Duration::from_secs(30 * 60)), "30-minute");
    assert_eq!(limit_text(Duration::from_secs(60 * 60)), "1-hour");
    assert_eq!(limit_text(Duration::from_secs(90 * 60)), "90-minute");
}
