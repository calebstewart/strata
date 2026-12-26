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
    /// What `free` says, call by call; the last repeats. Empty: unknown.
    free: StdMutex<std::collections::VecDeque<u64>>,
    start_fails: Option<String>,
    /// To make the running recorder exit by itself.
    exit: StdMutex<Option<mpsc::UnboundedSender<Result<(), String>>>>,
    started: StdMutex<Vec<(PathBuf, Audio)>>,
    log: Arc<StdMutex<Vec<&'static str>>>,
}

impl FakeTools {
    fn new(on_stop: OnStop) -> Self {
        Self {
            on_stop,
            free: StdMutex::new(Default::default()),
            start_fails: None,
            exit: StdMutex::new(None),
            started: StdMutex::new(Vec::new()),
            log: Arc::default(),
        }
    }
}

impl Tools for FakeTools {
    fn start(&self, path: &Path, audio: Audio) -> Result<Box<dyn Running>, String> {
        if let Some(err) = &self.start_fails {
            return Err(err.clone());
        }
        self.started.lock().unwrap().push((path.to_owned(), audio));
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
        let mut free = self.free.lock().unwrap();
        if free.len() > 1 {
            free.pop_front()
        } else {
            free.front().copied()
        }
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

/// The share service's side: the pick expected, and how often it was
/// cancelled.
#[derive(Default)]
struct FakePicks {
    /// The pick does not start by itself (xdph runs its own picker).
    silent: bool,
    slot: StdMutex<Option<(oneshot::Sender<()>, oneshot::Sender<RecordingPick>)>>,
    cancels: std::sync::atomic::AtomicUsize,
}

impl Picks for FakePicks {
    fn expect(&self) -> ExpectedPick {
        let (started_tx, started) = oneshot::channel();
        let (chosen_tx, chosen) = oneshot::channel();
        if !self.silent {
            let _ = started_tx.send(());
            *self.slot.lock().unwrap() = Some((oneshot::channel().0, chosen_tx));
        } else {
            *self.slot.lock().unwrap() = Some((started_tx, chosen_tx));
        }
        ExpectedPick { started, chosen }
    }

    fn cancel(&self) {
        self.cancels
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.slot.lock().unwrap().take();
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    temp: PathBuf,
    hub: Arc<StateHub>,
    tools: Arc<FakeTools>,
    offer: Arc<FakeOffer>,
    picks: Arc<FakePicks>,
    captured: Arc<StdMutex<Vec<Option<capture::Recording>>>>,
    recorder: Arc<Recorder>,
}

impl Fixture {
    fn new(tools: FakeTools, max: Duration) -> Self {
        Self::with(tools, max, FakePicks::default())
    }

    fn with(tools: FakeTools, max: Duration, picks: FakePicks) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("runtime/strata/recordings");
        let hub = Arc::new(StateHub::new());
        hub.set("hyprland", json!({"activeProject": 1}));
        let router = Notifications::new(Store::open_in_memory().unwrap(), hub.clone()).unwrap();
        let tools = Arc::new(tools);
        let offer = Arc::new(FakeOffer::default());
        let picks = Arc::new(picks);
        let recorder = Recorder::new(
            temp.clone(),
            max,
            // `recordings.audio`, for a start that does not say.
            Audio::Mic,
            hub.clone(),
            router,
            tools.clone(),
            picks.clone(),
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
            picks,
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
        self.answer(RecordingPick::Chosen(target));
    }

    fn answer(&self, pick: RecordingPick) {
        let (_, tx) = self
            .picks
            .slot
            .lock()
            .unwrap()
            .take()
            .expect("no pick expected");
        tx.send(pick).unwrap();
    }

    fn expected(&self) -> bool {
        self.picks.slot.lock().unwrap().is_some()
    }

    fn cancels(&self) -> usize {
        self.picks.cancels.load(std::sync::atomic::Ordering::SeqCst)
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
    f.recorder.start(None).unwrap();
    f.until("picking").await;
    // A second start meanwhile is refused.
    assert!(f.recorder.start(None).is_err());
    for _ in 0..200 {
        if f.expected() {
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
    f.recorder.start(None).unwrap();
    for _ in 0..200 {
        if f.expected() {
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
    f.picks.slot.lock().unwrap().take();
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
    // Its picker is closed too.
    assert_eq!(f.cancels(), 1);
    assert!(!f.expected());
}

#[tokio::test]
async fn toggling_starts_then_stops() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), LONG);
    assert_eq!(f.recorder.toggle(None).unwrap(), json!({"recording": true}));
    for _ in 0..200 {
        if f.expected() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    f.choose(json!({"screen": "DP-1"}));
    f.until("recording").await;
    assert_eq!(
        f.recorder.toggle(None).unwrap(),
        json!({"recording": false})
    );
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
    f.recorder.start(None).unwrap();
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
    let tools = FakeTools::new(OnStop::Write);
    // Room when it starts; then it fills.
    *tools.free.lock().unwrap() = [MIN_FREE * 4, MIN_FREE - 1].into();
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
    let path = f.tools.started.lock().unwrap()[0].0.clone();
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

#[tokio::test(start_paused = true)]
async fn a_pick_that_never_starts_fails_the_recording() {
    let picks = FakePicks {
        silent: true,
        ..FakePicks::default()
    };
    let f = Fixture::with(FakeTools::new(OnStop::Write), LONG, picks);
    f.recorder.start(None).unwrap();
    f.until("picking").await;
    // xdph runs its own picker: strata's never asks.
    tokio::time::sleep(PICK_WAIT + Duration::from_secs(1)).await;
    f.until("idle").await;
    assert_eq!(*f.tools.log.lock().unwrap(), vec!["kill"]);
    assert_eq!(f.files(), 0);
    let failed = f.offer.failed.lock().unwrap().clone();
    assert_eq!(failed.len(), 1);
    assert!(failed[0].1.contains("sharePicker"), "{}", failed[0].1);
}

#[tokio::test]
async fn a_failed_pick_says_why() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), LONG);
    picking(&f).await;
    f.answer(RecordingPick::Failed(
        "the strata shell did not show the share picker".into(),
    ));
    f.until("idle").await;
    assert_eq!(
        *f.offer.failed.lock().unwrap(),
        vec![(
            "Recording failed".to_owned(),
            "the strata shell did not show the share picker".to_owned()
        )]
    );
    assert_eq!(f.files(), 0);
}

#[tokio::test]
async fn a_nearly_full_temporary_folder_starts_nothing() {
    let tools = FakeTools::new(OnStop::Write);
    *tools.free.lock().unwrap() = [MIN_FREE - 1].into();
    let f = Fixture::new(tools, LONG);
    f.recorder.start(None).unwrap();
    f.until("idle").await;
    for _ in 0..200 {
        if !f.offer.failed.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(f.offer.failed.lock().unwrap()[0].0, "Recording not started");
    // Nothing ran, and no pick was expected.
    assert!(f.tools.started.lock().unwrap().is_empty());
    assert!(!f.expected());
}

/// Waits for the recording's pick to be expected.
async fn expected(f: &Fixture) {
    for _ in 0..200 {
        if f.expected() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no pick expected");
}

#[tokio::test]
async fn a_start_right_after_a_recording_ends_is_published() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), LONG);
    f.recorder.start(None).unwrap();
    for _ in 0..20 {
        expected(&f).await;
        f.choose(json!({"screen": "DP-1"}));
        f.until("recording").await;
        f.recorder.stop().unwrap();
        // Started again the moment the last one lets it.
        while f.recorder.start(None).is_err() {
            tokio::task::yield_now().await;
        }
        // The ending recording's idle never lands over it.
        tokio::time::sleep(Duration::from_millis(5)).await;
        assert_eq!(f.state(), "picking");
    }
    f.recorder.stop().unwrap();
    f.until("idle").await;
}

#[tokio::test]
async fn a_recording_hears_what_start_says_else_the_setting() {
    let f = Fixture::new(FakeTools::new(OnStop::Write), LONG);
    // Idle, the part offers the setting.
    assert_eq!(f.part()["audio"], "mic");

    f.recorder.start(Some(Audio::Both)).unwrap();
    f.until("picking").await;
    assert_eq!(f.part()["audio"], "both");
    for _ in 0..200 {
        if f.expected() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    f.choose(json!({"output": "DP-1"}));
    f.until("recording").await;
    assert_eq!(f.part()["audio"], "both");
    f.recorder.stop().unwrap();
    f.until("idle").await;
    assert_eq!(f.part()["audio"], "mic");

    f.recorder.start(None).unwrap();
    f.until("picking").await;
    assert_eq!(f.part()["audio"], "mic");
    for _ in 0..200 {
        if f.tools.started.lock().unwrap().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    f.recorder.stop().unwrap();
    f.until("idle").await;
    let heard: Vec<Audio> = f
        .tools
        .started
        .lock()
        .unwrap()
        .iter()
        .map(|(_, a)| *a)
        .collect();
    assert_eq!(heard, vec![Audio::Both, Audio::Mic]);
}

#[test]
fn audio_is_given_to_gpu_screen_recorder_as_one_track() {
    assert!(Audio::None.args().is_empty());
    assert_eq!(Audio::Mic.args(), ["-a", "default_input"]);
    assert_eq!(Audio::System.args(), ["-a", "default_output"]);
    assert_eq!(Audio::Both.args(), ["-a", "default_output|default_input"]);
}

#[test]
fn start_params_take_an_audio() {
    let p: StartParams = serde_json::from_value(json!({"audio": "system"})).unwrap();
    assert_eq!(p.audio, Some(Audio::System));
    let p: StartParams = serde_json::from_value(json!({})).unwrap();
    assert_eq!(p.audio, None);
    assert!(serde_json::from_value::<StartParams>(json!({"audio": "loud"})).is_err());
}
