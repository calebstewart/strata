//! Screen recordings (#434): a screen, a window, a project or a region,
//! recorded to a temporary file and offered, once stopped, in the
//! screenshot toast (Send to agent, Send to…, Save, Copy).
//!
//! `recording.start` (the palette's "Record the screen…", `strata
//! record`) starts gpu-screen-recorder with `-w portal`. It asks
//! xdg-desktop-portal for a screencast; xdph serves it and runs its picker,
//! which is strata's (crate::share). The recorder tells the share service
//! first ([`crate::share::Shares::expect_recording`]), so that pick asks what to
//! record, never gives a restore token, and tells the recorder what was
//! chosen. Closing the picker cancels the recording: gpu-screen-recorder
//! is stopped and its file removed. Stopping the recording while its
//! picker is up closes the picker. A pick that does not start within
//! [`PICK_WAIT`] (xdph runs its own picker: `sharePicker.enable` is off,
//! or xdph has not read strata's config since login) fails the recording,
//! as does a picker no shell shows. A recording is not started when the
//! temporary directory already has less than [`MIN_FREE`] left.
//!
//! While it records, the `recording` part says so, with when it started
//! and what it records, and the capture service (crate::capture) names
//! its screencast "strata" with the same start: the red segment counts
//! up. `recording.stop` (the palette's "Stop recording", the overlay's
//! Stop, `strata record`) sends gpu-screen-recorder SIGINT, which finishes
//! the file. It is stopped for the user, too, at `recordings.maxMinutes`,
//! or when the temporary directory's filesystem (a tmpfs, often a tenth of
//! the memory) has less than [`MIN_FREE`] left: the toast says why.
//!
//! A portal recording is a screencast to Hyprland, so toasts are held
//! while it runs (attention::screencast). The recording's own toast waits,
//! once it has stopped, for Hyprland to say the screencast ended (at most
//! [`SHARE_END_WAIT`]); otherwise it would go straight to the history.
//!
//! The file lives in `$XDG_RUNTIME_DIR/strata/recordings` (mode 0700),
//! which goes at logout, as the screenshots' does.
//!
//! Sound (#494): none, the microphone, the system's output, or both mixed
//! into one track ([`Audio`]). It is given to gpu-screen-recorder when it
//! starts, before the picker, so `recording.start` takes it (the palette
//! asks first), else `recordings.audio`. A muted mic records silence: an
//! unmute during the recording is heard. The mic's read shows in the
//! capture segment, named "strata" (crate::capture).

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::{mpsc, oneshot};

use crate::capture;
use crate::notifications::Notifications;
use crate::rpc::Registry;
use crate::screenshot::{self, Media, Screenshots};
use crate::share::{ExpectedPick, RecordingPick};
use crate::state::StateHub;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Stopped when the temporary directory has less than this left.
pub const MIN_FREE: u64 = 256 * 1024 * 1024;
/// The longest a recording's toast waits for Hyprland to say the
/// screencast ended.
pub const SHARE_END_WAIT: Duration = Duration::from_secs(2);
/// How long gpu-screen-recorder may take to finish the file after SIGINT
/// before it is killed.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the limits are checked while recording.
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// How long gpu-screen-recorder may take to ask the portal (setting up
/// its GPU first) before the recording is given up.
pub const PICK_WAIT: Duration = Duration::from_secs(20);
/// Why a pick that never started failed, for the user.
const NO_PICK: &str = "The share picker never asked what to record: xdph may be running its own. \
Is programs.strata.sharePicker.enable on? xdph reads it at login.";

/// What a recording hears (#494).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audio {
    /// Video only.
    #[default]
    None,
    /// The default input.
    Mic,
    /// What plays through the default output.
    System,
    /// Both, mixed into one track: most players play only an mp4's first.
    Both,
}

impl Audio {
    pub fn name(self) -> &'static str {
        match self {
            Audio::None => "none",
            Audio::Mic => "mic",
            Audio::System => "system",
            Audio::Both => "both",
        }
    }

    /// gpu-screen-recorder's arguments for it.
    pub fn args(self) -> &'static [&'static str] {
        match self {
            Audio::None => &[],
            Audio::Mic => &["-a", "default_input"],
            Audio::System => &["-a", "default_output"],
            // `|` merges the sources into one track.
            Audio::Both => &["-a", "default_output|default_input"],
        }
    }
}

/// The recorder, behind a trait so tests need no compositor.
pub trait Tools: Send + Sync {
    /// Starts recording `audio` with the video to `path`. Errors are said
    /// for the user.
    fn start(&self, path: &Path, audio: Audio) -> Result<Box<dyn Running>, String>;
    /// The bytes free on `dir`'s filesystem, if they can be told.
    fn free(&self, dir: &Path) -> Option<u64>;
}

/// A recorder started by [`Tools::start`].
pub trait Running: Send {
    fn pid(&self) -> Option<u32>;
    /// Asks it to stop and finish the file.
    fn interrupt(&mut self);
    /// Kills it: the file is not wanted.
    fn kill(&mut self);
    /// Until it exits. `Err` says why it failed, for the user.
    fn wait(&mut self) -> BoxFuture<'_, Result<(), String>>;
}

/// Where a stopped recording is offered (the screenshot toast).
pub trait Offer: Send + Sync {
    fn offer(&self, path: PathBuf, project: Option<String>, summary: &str, body: &str);
    fn fail(&self, summary: &str, body: &str);
}

impl Offer for Screenshots {
    fn offer(&self, path: PathBuf, project: Option<String>, summary: &str, body: &str) {
        self.offer_recording(path, project, summary, body);
    }

    fn fail(&self, summary: &str, body: &str) {
        self.fail_recording(summary, body);
    }
}

/// The share service's side of a recording's pick (crate::share::Shares).
pub trait Picks: Send + Sync {
    /// The next pick is the recording's.
    fn expect(&self) -> ExpectedPick;
    /// The recording stopped before its pick was answered.
    fn cancel(&self);
}

impl Picks for crate::share::Shares {
    fn expect(&self) -> ExpectedPick {
        self.expect_recording()
    }

    fn cancel(&self) {
        self.cancel_recording();
    }
}
/// Tells the capture service of the recording.
pub type CaptureSink = Arc<dyn Fn(Option<capture::Recording>) + Send + Sync>;

/// Why a recording stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// The user stopped it.
    Asked,
    /// `recordings.maxMinutes`.
    Limit,
    /// The temporary directory is nearly full.
    Space,
}

#[derive(Debug, Clone, PartialEq)]
enum Phase {
    Idle,
    /// The picker is up.
    Picking,
    Recording {
        started: u64,
        target: Value,
    },
    /// Finishing the file.
    Stopping,
}

pub struct Recorder {
    temp: PathBuf,
    max: Duration,
    /// `recordings.audio`: when `recording.start` does not say.
    audio: Audio,
    hub: Arc<StateHub>,
    router: Arc<Notifications>,
    tools: Arc<dyn Tools>,
    picks: Arc<dyn Picks>,
    offer: Arc<dyn Offer>,
    capture: OnceLock<CaptureSink>,
    /// What runs now, and how to stop it.
    state: Mutex<State>,
}

struct State {
    phase: Phase,
    stop: Option<mpsc::UnboundedSender<Why>>,
    /// What the running recording hears; idle, `recordings.audio` (what
    /// the palette offers first).
    audio: Audio,
}

impl Recorder {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        temp: PathBuf,
        max: Duration,
        audio: Audio,
        hub: Arc<StateHub>,
        router: Arc<Notifications>,
        tools: Arc<dyn Tools>,
        picks: Arc<dyn Picks>,
        offer: Arc<dyn Offer>,
    ) -> Arc<Self> {
        let this = Arc::new(Self {
            temp,
            max,
            audio,
            hub,
            router,
            tools,
            picks,
            offer,
            capture: OnceLock::new(),
            state: Mutex::new(State {
                phase: Phase::Idle,
                stop: None,
                audio,
            }),
        });
        this.set_phase(Phase::Idle);
        this
    }

    /// `$XDG_RUNTIME_DIR/strata/recordings`.
    pub fn default_temp() -> Option<PathBuf> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty())?;
        Some(PathBuf::from(runtime).join("strata").join("recordings"))
    }

    /// Tells the capture service of each recording from now on.
    pub fn on_capture(&self, sink: CaptureSink) {
        let _ = self.capture.set(sink);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The `recording` part: `{"state", "started", "target", "audio"}`.
    /// `audio` is the recording's, or idle, `recordings.audio`.
    fn publish(&self, phase: &Phase, audio: Audio) {
        let (state, started, target) = match phase {
            Phase::Idle => ("idle", None, Value::Null),
            Phase::Picking => ("picking", None, Value::Null),
            Phase::Recording { started, target } => ("recording", Some(*started), target.clone()),
            Phase::Stopping => ("stopping", None, Value::Null),
        };
        self.hub.set(
            "recording",
            json!({"state": state, "started": started, "target": target, "audio": audio.name()}),
        );
    }

    /// Sets the phase and publishes it, under the lock: a `start` racing
    /// the end of the last recording cannot be published over.
    fn set_phase(&self, phase: Phase) {
        let mut state = self.state();
        self.publish(&phase, state.audio);
        state.phase = phase;
    }

    fn tell_capture(&self, recording: Option<capture::Recording>) {
        if let Some(sink) = self.capture.get() {
            sink(recording);
        }
    }

    /// `recording.start`: starts the recorder, hearing `audio` (else
    /// `recordings.audio`), whose picker follows. Returns at once.
    pub fn start(self: &Arc<Self>, audio: Option<Audio>) -> Result<(), RpcError> {
        let audio = audio.unwrap_or(self.audio);
        let (tx, rx) = mpsc::unbounded_channel();
        {
            let mut state = self.state();
            if state.phase != Phase::Idle {
                return Err(RpcError::invalid_params("a recording is already running"));
            }
            state.phase = Phase::Picking;
            state.stop = Some(tx);
            state.audio = audio;
            self.publish(&Phase::Picking, audio);
        }
        let this = self.clone();
        tokio::spawn(async move {
            this.session(rx, audio).await;
            let mut state = this.state();
            state.phase = Phase::Idle;
            state.stop = None;
            state.audio = this.audio;
            this.publish(&Phase::Idle, state.audio);
        });
        Ok(())
    }

    /// `recording.stop`: stops the recording (or cancels the one being
    /// picked for). Its toast follows.
    pub fn stop(&self) -> Result<(), RpcError> {
        self.stop_for(Why::Asked)
    }

    fn stop_for(&self, why: Why) -> Result<(), RpcError> {
        let state = self.state();
        match (&state.phase, &state.stop) {
            (Phase::Picking | Phase::Recording { .. }, Some(stop)) => {
                let _ = stop.send(why);
                Ok(())
            }
            (Phase::Stopping, _) => Ok(()),
            _ => Err(RpcError::not_found("no recording is running")),
        }
    }

    /// `recording.toggle`: starts one, or stops the one running.
    pub fn toggle(self: &Arc<Self>, audio: Option<Audio>) -> Result<Value, RpcError> {
        let idle = self.state().phase == Phase::Idle;
        if idle {
            self.start(audio)?;
            Ok(json!({"recording": true}))
        } else {
            self.stop()?;
            Ok(json!({"recording": false}))
        }
    }

    async fn session(&self, mut stop: mpsc::UnboundedReceiver<Why>, audio: Audio) {
        let project = self.router.current_project();
        let path = match screenshot::prepare_temp(&self.temp).and_then(|()| {
            screenshot::free_name(&self.temp, Media::Recording, &screenshot::stamp())
        }) {
            Ok(path) => path,
            Err(err) => {
                let body = format!("{}: {err}", self.temp.display());
                self.offer.fail("Recording failed", &body);
                return;
            }
        };
        if self
            .tools
            .free(&self.temp)
            .is_some_and(|free| free < MIN_FREE)
        {
            self.offer.fail(
                "Recording not started",
                "The temporary folder is nearly full. Save the recordings waiting in \
their toasts (Save moves them out), or log out.",
            );
            return;
        }
        // Expected before the recorder can ask, so its pick is known.
        let ExpectedPick {
            mut started,
            mut chosen,
        } = self.picks.expect();
        let mut running = match self.tools.start(&path, audio) {
            Ok(running) => running,
            Err(err) => {
                self.picks.cancel();
                remove(&path);
                self.offer.fail("Recording failed", &err);
                return;
            }
        };

        // The pick: it starts, then what to record is chosen; or the
        // recorder exits first, or the user stops it.
        let waited = tokio::time::sleep(PICK_WAIT);
        tokio::pin!(waited);
        let mut asked = false;
        let failed: Option<String> = loop {
            tokio::select! {
                begun = &mut started, if !asked => {
                    if begun.is_err() {
                        break Some(NO_PICK.into());
                    }
                    asked = true;
                }
                () = &mut waited, if !asked => break Some(NO_PICK.into()),
                picked = &mut chosen => match picked {
                    Ok(RecordingPick::Chosen(target)) => {
                        return self.recording(running, path, project, target, stop).await;
                    }
                    Ok(RecordingPick::Failed(why)) => break Some(why),
                    // Cancelled in the picker.
                    Err(_) => break None,
                },
                exited = running.wait() => {
                    // The picker closing cancels the portal request, and
                    // the recorder exits: a cancel is no failure.
                    let why = match chosen.try_recv() {
                        Ok(RecordingPick::Failed(why)) => Some(why),
                        Err(oneshot::error::TryRecvError::Closed) => None,
                        _ => exited.err(),
                    };
                    self.picks.cancel();
                    remove(&path);
                    if let Some(why) = why {
                        self.offer.fail("Recording failed", &why);
                    }
                    return;
                }
                _ = stop.recv() => break None,
            }
        };
        self.picks.cancel();
        running.kill();
        let _ = running.wait().await;
        remove(&path);
        if let Some(why) = failed {
            self.offer.fail("Recording failed", &why);
        }
    }

    /// Records `target` until it is stopped, then offers the file.
    async fn recording(
        &self,
        mut running: Box<dyn Running>,
        path: PathBuf,
        project: Option<String>,
        target: Value,
        mut stop: mpsc::UnboundedReceiver<Why>,
    ) {
        let started_at = Instant::now();
        let started = unix_ms();
        self.set_phase(Phase::Recording {
            started,
            target: target.clone(),
        });
        self.tell_capture(Some(capture::Recording {
            pid: running.pid(),
            target: Some(target),
            started,
        }));
        tracing::info!("recording to {}", path.display());

        let mut ticks = tokio::time::interval(CHECK_EVERY);
        let ended: Result<Option<Why>, String> = loop {
            tokio::select! {
                exited = running.wait() => break exited.map(|()| None),
                why = stop.recv() => break Ok(Some(why.unwrap_or(Why::Asked))),
                _ = ticks.tick() => {
                    if started_at.elapsed() >= self.max {
                        break Ok(Some(Why::Limit));
                    }
                    if self.tools.free(&self.temp).is_some_and(|free| free < MIN_FREE) {
                        break Ok(Some(Why::Space));
                    }
                }
            }
        };
        let ran = started_at.elapsed();
        self.set_phase(Phase::Stopping);
        let outcome = match ended {
            Ok(Some(why)) => {
                running.interrupt();
                match tokio::time::timeout(STOP_TIMEOUT, running.wait()).await {
                    Ok(Ok(())) => Ok(why),
                    Ok(Err(err)) => Err(err),
                    Err(_) => {
                        running.kill();
                        let _ = running.wait().await;
                        Err("gpu-screen-recorder did not finish the file in time".into())
                    }
                }
            }
            // Exited by itself, cleanly: the portal ended the stream (the
            // window it recorded closed, say).
            Ok(None) => Ok(Why::Asked),
            Err(err) => Err(err),
        };
        self.tell_capture(None);
        self.wait_for_share_end().await;

        let summary = format!("Recording, {}", duration_text(ran));
        if !screenshot::is_capture(&path) {
            remove(&path);
            let body = match outcome {
                Err(err) => err,
                Ok(_) => "gpu-screen-recorder wrote nothing.".into(),
            };
            self.offer.fail("Recording failed", &body);
            return;
        }
        tracing::info!("recording stopped after {ran:?}: {}", path.display());
        let body = match outcome {
            Ok(Why::Asked) => screenshot::TAKEN_BODY.to_owned(),
            Ok(Why::Limit) => format!(
                "Stopped at the {} limit. {}",
                limit_text(self.max),
                screenshot::TAKEN_BODY
            ),
            Ok(Why::Space) => format!(
                "Stopped: the temporary folder is nearly full. {}",
                screenshot::TAKEN_BODY
            ),
            Err(err) => format!(
                "It stopped badly ({}). {}",
                err.trim_end_matches('.'),
                screenshot::TAKEN_BODY
            ),
        };
        self.offer.offer(path, project, &summary, &body);
    }

    /// Waits, a little, for Hyprland to say the screencast ended: a toast
    /// posted while it is counted goes straight to the history.
    async fn wait_for_share_end(&self) {
        let until = Instant::now() + SHARE_END_WAIT;
        while self.router.sharing() && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

fn remove(path: &Path) {
    if let Err(err) = std::fs::remove_file(path) {
        if err.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!("cannot remove {}: {err}", path.display());
        }
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// `0:42`, `12:05`, `1:02:03`.
pub fn duration_text(d: Duration) -> String {
    let secs = d.as_secs();
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// `30-minute`, `1-hour`, `90-minute`.
fn limit_text(d: Duration) -> String {
    let minutes = d.as_secs() / 60;
    if minutes == 60 {
        "1-hour".into()
    } else if minutes > 0 {
        format!("{minutes}-minute")
    } else {
        format!("{}-second", d.as_secs())
    }
}

/// The real recorder: gpu-screen-recorder.
pub struct Programs {
    pub recorder: String,
    pub hypr: crate::hypr::Locator,
}

/// The most of gpu-screen-recorder's stderr kept, for its last line.
const STDERR_KEEP: usize = 64 * 1024;

struct Gsr {
    child: tokio::process::Child,
    stderr: Arc<Mutex<Vec<u8>>>,
    reader: Option<tokio::task::JoinHandle<()>>,
}

impl Tools for Programs {
    fn start(&self, path: &Path, audio: Audio) -> Result<Box<dyn Running>, String> {
        let mut cmd = tokio::process::Command::new(&self.recorder);
        cmd.args([
            "-w",
            "portal",
            "-c",
            "mp4",
            "-f",
            "60",
            "-cursor",
            "yes",
            // Every recording asks: never the last one's target.
            "-restore-portal-session",
            "no",
            // No VA-API or NVENC: H.264 on the CPU, slower.
            "-fallback-cpu-encoding",
            "yes",
        ])
        .args(audio.args())
        .arg("-o")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
        screenshot::session_env(&mut cmd, &self.hypr);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Cannot run gpu-screen-recorder: {e}"))?;
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let reader = child.stderr.take().map(|mut pipe| {
            let kept = stderr.clone();
            tokio::spawn(async move {
                use tokio::io::AsyncReadExt;
                let mut buf = [0u8; 4096];
                while let Ok(n) = pipe.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
                    kept.extend_from_slice(&buf[..n]);
                    if kept.len() > STDERR_KEEP {
                        let cut = kept.len() - STDERR_KEEP;
                        kept.drain(..cut);
                    }
                }
            })
        });
        Ok(Box::new(Gsr {
            child,
            stderr,
            reader,
        }))
    }

    fn free(&self, dir: &Path) -> Option<u64> {
        let s = rustix::fs::statvfs(dir).ok()?;
        Some(s.f_bavail * s.f_frsize.max(1))
    }
}

impl Gsr {
    fn signal(&self, signal: rustix::process::Signal) {
        let Some(pid) = self
            .child
            .id()
            .and_then(|id| rustix::process::Pid::from_raw(id as i32))
        else {
            return;
        };
        if let Err(err) = rustix::process::kill_process(pid, signal) {
            tracing::debug!("cannot signal gpu-screen-recorder {pid:?}: {err}");
        }
    }
}

impl Running for Gsr {
    fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    fn interrupt(&mut self) {
        self.signal(rustix::process::Signal::INT);
    }

    fn kill(&mut self) {
        let _ = self.child.start_kill();
    }

    fn wait(&mut self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let status = self
                .child
                .wait()
                .await
                .map_err(|e| format!("gpu-screen-recorder: {e}"))?;
            // Its last words are read once the pipe closes.
            if let Some(reader) = self.reader.take() {
                let _ = tokio::time::timeout(Duration::from_secs(1), reader).await;
            }
            use std::os::unix::process::ExitStatusExt;
            if status.success() || status.signal() == Some(libc::SIGINT) {
                return Ok(());
            }
            let stderr = self
                .stderr
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            Err(screenshot::failure("gpu-screen-recorder", status, &stderr))
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

/// `recording.start` and `recording.toggle`: `{"audio"?}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartParams {
    #[serde(default)]
    audio: Option<Audio>,
}

pub fn register(registry: &mut Registry, service: Arc<Recorder>) {
    let s = service.clone();
    registry.register("recording.start", move |p: StartParams| {
        let s = s.clone();
        async move {
            s.start(p.audio)?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
    let s = service.clone();
    registry.register("recording.stop", move |_: NoParams| {
        let s = s.clone();
        async move {
            s.stop()?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
    registry.register("recording.toggle", move |p: StartParams| {
        let s = service.clone();
        async move { s.toggle(p.audio) }
    });
}

#[cfg(test)]
mod tests;
