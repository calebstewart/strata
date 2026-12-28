//! Capture in use (#288): which apps are reading a microphone or a camera,
//! or sharing the screen, published as the `capture` part for the status
//! line's privacy mark and the overlay.
//!
//! These inputs, each its own task, feed [`run`]:
//!
//! - PipeWire's graph, from `pw-dump --monitor` ([`follow_pipewire`],
//!   [`graph`]): mic, PipeWire cameras and screencast consumers.
//! - `/dev/video*` held open, for apps that use V4L2 directly ([`video`]).
//! - The state stream ([`follow_state`]): the `notifications` part's
//!   `sharing` (Hyprland's screencast count, attention::screencast), and
//!   the `projects` part, whose changes may move a window to another
//!   project.
//! - The share picker ([`Input::Picked`]): what was chosen, and the app
//!   that most likely asked.
//! - strata's own screen recording ([`Input::Recording`], #434): the
//!   recorder's pid, what it records and since when. gpu-screen-recorder
//!   has no window (nor has strata-core, its parent), so PipeWire's
//!   consumer would go unnamed: it is named "strata" and carries the
//!   recording's start, for the segment's timer.
//! - The location in use (#431, [`Input::Location`]): GeoClue's `InUse`,
//!   with the ids of the apps crate::location could name.
//!
//! An app is named from the window it belongs to: its process, or the
//! nearest parent with a window (Discord's audio runs in a child of the
//! process that owns its window). See [`name`].

pub mod graph;
pub mod video;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::WindowInfo;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

use crate::state::StateHub;
pub use graph::{Found, Kind, Outputs};
use video::Holder;

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Every window, scratch terminals included, with its project.
pub type Windows = Arc<dyn Fn() -> BoxFuture<Vec<WindowInfo>> + Send + Sync>;

/// A change to one of the inputs.
#[derive(Debug, Clone)]
pub enum Input {
    /// PipeWire's captures; `None` while `pw-dump` is not running.
    Pipewire(Option<Vec<Found>>),
    /// Processes holding a camera open; `None` if they cannot be watched.
    Cameras(Option<Vec<Holder>>),
    /// Whether Hyprland reports a screencast running.
    Sharing(bool),
    /// The share picker's choice: what is shared (see protocol.md's
    /// `capture` part, `target`) and the class of the app most likely
    /// asking.
    Picked {
        target: Value,
        requester: Option<String>,
    },
    /// Windows may have moved: name the apps again.
    Windows,
    /// strata's recording, while one runs.
    Recording(Option<Recording>),
    /// While GeoClue says the location is in use, the ids of the apps
    /// reading it (a Flatpak's app id, a host app's GeoClue desktop id),
    /// empty when none could be named; `None` while it is not in use.
    Location(Option<Vec<String>>),
}

/// strata's own screen recording (crate::recording).
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    /// gpu-screen-recorder's process.
    pub pid: Option<u32>,
    /// What is recorded, as the share picker describes it.
    pub target: Option<Value>,
    /// When it started: Unix time in milliseconds.
    pub started: u64,
}

/// One capture, named, as the `capture` part lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Use {
    pub kind: Kind,
    /// For people: "Discord". `None` when nothing names it (a share whose
    /// app PipeWire does not show).
    pub app: Option<String>,
    /// The class of the app's window, if it has one.
    pub class: Option<String>,
    pub project: Option<i64>,
    pub device: Option<String>,
    pub muted: bool,
    /// What is shared, when the picker knows it (a screen use only).
    pub target: Option<Value>,
    /// strata's own recording: when it started (Unix milliseconds).
    pub recording: Option<u64>,
}

impl Use {
    fn to_json(&self) -> Value {
        json!({
            "kind": self.kind.as_str(),
            "app": self.app,
            "class": self.class,
            "project": self.project,
            "device": self.device,
            "muted": self.muted,
            "target": self.target,
            "recording": self.recording,
        })
    }
}

/// A capture before its app is named: from PipeWire or a held camera.
#[derive(Debug, Clone, PartialEq)]
pub struct Raw {
    pub kind: Kind,
    pub pid: Option<u32>,
    pub app_name: Option<String>,
    pub binary: Option<String>,
    pub device: Option<String>,
    pub muted: bool,
}

impl From<Found> for Raw {
    fn from(f: Found) -> Self {
        Self {
            kind: f.kind,
            pid: f.pid,
            app_name: f.app_name,
            binary: f.binary,
            device: f.device,
            muted: f.muted,
        }
    }
}

impl From<Holder> for Raw {
    fn from(h: Holder) -> Self {
        Self {
            kind: Kind::Camera,
            pid: Some(h.pid),
            app_name: None,
            binary: Some(h.comm),
            device: h.device,
            muted: false,
        }
    }
}

/// `application.name`s that name a library or a stream, not the app.
fn generic_app_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("webrtc")
        || lower.starts_with("alsa plug-in")
        || lower.starts_with("pulseaudio")
        || lower == "pipewire"
        || lower.is_empty()
}

/// The first letter upper case: "discord" → "Discord".
fn capitalised(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A process's binary for people: Nix's `.discord-wrapped` → "Discord".
fn binary_name(binary: &str) -> Option<String> {
    let base = binary.rsplit('/').next().unwrap_or(binary);
    let base = base.trim_start_matches('.');
    let base = base.strip_suffix("-wrapped").unwrap_or(base);
    // The kernel's comm is cut to 15 bytes: "-wrapped" may be "-wrappe".
    let base = base.split("-wrap").next().unwrap_or(base);
    // One word reads as a name ("Discord"); "pw-record" is left as it is.
    let word = base.chars().all(char::is_alphanumeric);
    (!base.is_empty()).then(|| {
        if word {
            capitalised(base)
        } else {
            base.to_owned()
        }
    })
}

/// A window class for people. A reverse-DNS one (`org.mozilla.firefox`)
/// by its last part.
fn class_name(class: &str) -> Option<String> {
    let last = class.rsplit('.').next().unwrap_or(class);
    (!last.is_empty()).then(|| capitalised(last))
}

/// Names one capture. `terminals` are window classes that hold whatever
/// runs in them (a terminal): a process there is named by its binary.
///
/// In order: the class of the window the process (or its nearest parent)
/// owns; for a reverse-DNS class, a useful `application.name` first. With
/// no window: the `application.name`, then the binary.
pub fn name(raw: &Raw, windows: &[WindowInfo], ancestry: &[u32], terminals: &[String]) -> Use {
    let window = ancestry
        .iter()
        .find_map(|&pid| windows.iter().find(|w| w.pid == i64::from(pid)));
    let good_name = raw
        .app_name
        .as_deref()
        .filter(|n| !generic_app_name(n))
        .map(str::to_owned);
    let binary = raw.binary.as_deref().and_then(binary_name);
    let app = match window {
        Some(w) if terminals.contains(&w.class) => binary.clone().or(good_name.clone()),
        Some(w) if w.class.contains('.') => good_name.clone().or_else(|| class_name(&w.class)),
        Some(w) => class_name(&w.class),
        None => None,
    }
    .or(good_name)
    .or(binary);
    Use {
        kind: raw.kind,
        app,
        class: window.map(|w| w.class.clone()).filter(|c| !c.is_empty()),
        project: window.and_then(|w| w.project),
        device: raw.device.clone(),
        muted: raw.muted,
        target: None,
        recording: None,
    }
}

/// The name strata's own captures go by.
const STRATA: &str = "strata";

/// The recording's use: a screen capture by strata, timed.
fn recording_use(r: &Recording) -> Use {
    Use {
        kind: Kind::Screen,
        app: Some(STRATA.into()),
        class: None,
        project: None,
        device: None,
        muted: false,
        target: r.target.clone(),
        recording: Some(r.started),
    }
}

/// What the inputs add up to, before naming.
#[derive(Debug, Default)]
struct Inputs {
    pipewire: Option<Vec<Found>>,
    cameras: Option<Vec<Holder>>,
    sharing: bool,
    /// The picker's choices since sharing last stopped.
    picks: Vec<(Value, Option<String>)>,
    recording: Option<Recording>,
    location: Option<Vec<String>>,
}

impl Inputs {
    /// Takes in `input`; whether anything changed.
    fn take(&mut self, input: Input) -> bool {
        match input {
            Input::Pipewire(found) => {
                let changed = self.pipewire != found;
                self.pipewire = found;
                changed
            }
            Input::Cameras(holders) => {
                let changed = self.cameras != holders;
                self.cameras = holders;
                changed
            }
            Input::Sharing(sharing) => {
                // Only a share that stopped forgets its picks: every
                // `notifications` update repeats the count, and the pick
                // comes before Hyprland says the share started.
                if self.sharing && !sharing {
                    self.picks.clear();
                }
                let changed = self.sharing != sharing;
                self.sharing = sharing;
                changed
            }
            Input::Picked { target, requester } => {
                // Picked while nothing is shared: an earlier pick that
                // never became a share is stale.
                if !self.sharing {
                    self.picks.clear();
                }
                self.picks.push((target, requester));
                true
            }
            Input::Windows => true,
            Input::Recording(recording) => {
                let changed = self.recording != recording;
                self.recording = recording;
                changed
            }
            Input::Location(apps) => {
                let changed = self.location != apps;
                self.location = apps;
                changed
            }
        }
    }

    fn raw(&self) -> Vec<Raw> {
        let pipewire = self.pipewire.iter().flatten().cloned().map(Raw::from);
        let cameras = self.cameras.iter().flatten().cloned().map(Raw::from);
        pipewire.chain(cameras).collect()
    }
}

/// Names every capture and merges those of one kind by the same app,
/// then adds what PipeWire cannot tell about screen sharing.
fn uses(
    inputs: &Inputs,
    windows: &[WindowInfo],
    ancestry: &dyn Fn(u32) -> Vec<u32>,
    terminals: &[String],
) -> Vec<Use> {
    let mut uses: Vec<Use> = Vec::new();
    let recorder = inputs.recording.as_ref().and_then(|r| r.pid);
    for raw in inputs.raw() {
        let chain = raw.pid.map(ancestry).unwrap_or_default();
        let ours = recorder.is_some_and(|pid| chain.contains(&pid));
        let named = match &inputs.recording {
            Some(r) if ours && raw.kind == Kind::Screen => recording_use(r),
            _ if ours => Use {
                app: Some(STRATA.into()),
                class: None,
                project: None,
                ..name(&raw, windows, &chain, terminals)
            },
            _ => name(&raw, windows, &chain, terminals),
        };
        match uses
            .iter_mut()
            .find(|u| u.kind == named.kind && u.app == named.app && u.project == named.project)
        {
            Some(same) => {
                same.muted &= named.muted;
                if same.device.is_none() {
                    same.device = named.device;
                }
            }
            None => uses.push(named),
        }
    }
    // Recording, though PipeWire does not show it (yet, or pw-dump is not
    // running): the recorder knows.
    if let Some(r) = &inputs.recording {
        if !uses.iter().any(|u| u.recording.is_some()) {
            uses.push(recording_use(r));
        }
    }
    // While strata records, a share Hyprland counts but PipeWire does not
    // name is taken to be the recording.
    let screens = uses.iter().filter(|u| u.kind == Kind::Screen).count();
    if inputs.sharing && screens == 0 {
        // Hyprland says the screen is shared, PipeWire does not say by
        // whom: the picker's guess, if it was asked.
        let requester = match inputs.picks.as_slice() {
            [(_, Some(class))] => Some(class.as_str()),
            _ => None,
        };
        uses.push(Use {
            kind: Kind::Screen,
            app: requester.and_then(class_name),
            class: requester.map(str::to_owned),
            project: None,
            device: None,
            muted: false,
            target: None,
            recording: None,
        });
    }
    // What is shared is known for one share picked once. The recording
    // knows its own, and is not counted.
    let shares = uses
        .iter()
        .filter(|u| u.kind == Kind::Screen && u.recording.is_none())
        .count();
    let unseen = inputs.sharing && inputs.recording.is_none();
    if let ([(target, _)], 1) = (inputs.picks.as_slice(), shares.max(unseen as usize)) {
        if let Some(screen) = uses
            .iter_mut()
            .find(|u| u.kind == Kind::Screen && u.recording.is_none())
        {
            screen.target = Some(target.clone());
        }
    }
    uses.extend(location_uses(inputs.location.as_deref()));
    uses.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.app.cmp(&b.app)));
    uses
}

/// The location's uses: one per app named, or one unnamed when GeoClue
/// says it is in use and nothing said by whom. An id is named as a class
/// is (`org.gnome.Maps` → "Maps"), strata's own as "strata".
fn location_uses(apps: Option<&[String]>) -> Vec<Use> {
    let Some(apps) = apps else {
        return Vec::new();
    };
    let one = |id: Option<&String>| Use {
        kind: Kind::Location,
        app: id.and_then(|id| {
            if id == STRATA {
                Some(STRATA.to_owned())
            } else {
                class_name(id)
            }
        }),
        class: id.filter(|id| *id != STRATA).cloned(),
        project: None,
        device: None,
        muted: false,
        target: None,
        recording: None,
    };
    if apps.is_empty() {
        return vec![one(None)];
    }
    let mut seen = Vec::new();
    apps.iter()
        .filter(|id| {
            let new = !seen.contains(id);
            seen.push(*id);
            new
        })
        .map(|id| one(Some(id)))
        .collect()
}

fn part(inputs: &Inputs, uses: &[Use]) -> Value {
    json!({
        "uses": uses.iter().map(Use::to_json).collect::<Vec<_>>(),
        "sources": {
            "pipewire": inputs.pipewire.is_some(),
            "cameras": inputs.cameras.is_some(),
        },
    })
}

/// Keeps the `capture` part up to date from `inputs`. `terminals` are the
/// window classes of terminals (see [`name`]).
pub async fn run(
    hub: Arc<StateHub>,
    mut inputs: mpsc::UnboundedReceiver<Input>,
    windows: Windows,
    terminals: Vec<String>,
) {
    let mut state = Inputs::default();
    hub.set("capture", part(&state, &[]));
    while let Some(input) = inputs.recv().await {
        let mut changed = state.take(input);
        // Take in whatever else is waiting before naming once.
        while let Ok(more) = inputs.try_recv() {
            changed |= state.take(more);
        }
        if !changed {
            continue;
        }
        let raw = state.raw();
        let list = if raw.is_empty()
            && !state.sharing
            && state.recording.is_none()
            && state.location.is_none()
        {
            Vec::new()
        } else {
            let all = windows().await;
            let pids: Vec<u32> = raw.iter().filter_map(|r| r.pid).collect();
            // Reading /proc is blocking file I/O: keep it off the executor.
            let chains = tokio::task::spawn_blocking(move || {
                pids.into_iter()
                    .map(|p| (p, crate::notifications::dbus::ancestry(p)))
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();
            let ancestry = |pid: u32| {
                chains
                    .iter()
                    .find(|(p, _)| *p == pid)
                    .map(|(_, c)| c.clone())
                    .unwrap_or_else(|| vec![pid])
            };
            uses(&state, &all, &ancestry, &terminals)
        };
        hub.set("capture", part(&state, &list));
    }
}

/// Follows the state stream for the share count and window moves.
pub async fn follow_state(hub: Arc<StateHub>, tx: mpsc::UnboundedSender<Input>) {
    let (mut updates, snapshot) = hub.subscribe();
    let sharing = |v: &Value| v.get("sharing").and_then(Value::as_bool).unwrap_or(false);
    if let Some(n) = snapshot.parts.get("notifications") {
        let _ = tx.send(Input::Sharing(sharing(n)));
    }
    loop {
        let update = match updates.recv().await {
            Ok(u) => u,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                // Missed some: read the share count afresh.
                let snapshot = hub.snapshot();
                let shared = snapshot.parts.get("notifications").is_some_and(sharing);
                if tx.send(Input::Sharing(shared)).is_err() || tx.send(Input::Windows).is_err() {
                    return;
                }
                continue;
            }
            Err(_) => return,
        };
        let sent = match update.part.as_str() {
            "notifications" => tx.send(Input::Sharing(sharing(&update.value))),
            "projects" => tx.send(Input::Windows),
            _ => Ok(()),
        };
        if sent.is_err() {
            return;
        }
    }
}

/// Follows `/dev/video*` ([`video::run`]).
pub async fn follow_cameras(tx: mpsc::UnboundedSender<Input>) {
    let (cams_tx, mut cams_rx) = mpsc::channel(4);
    let watch = tokio::spawn(video::run(cams_tx));
    while let Some(holders) = cams_rx.recv().await {
        if tx.send(Input::Cameras(Some(holders))).is_err() {
            watch.abort();
            return;
        }
    }
    // The watch could not start, or stopped.
    let _ = tx.send(Input::Cameras(None));
}

/// The longest wait before starting `pw-dump` again.
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// Where the outputs go (crate::media, #567): each change, and `None`
/// while `pw-dump` is not running.
pub type OutputsTx = mpsc::UnboundedSender<Option<Outputs>>;

/// Runs `program --monitor` (`pw-dump`) for as long as strata-core runs,
/// starting it again with a growing wait whenever it exits (PipeWire
/// restarted, or is not there yet). The same graph gives the outputs to
/// `outputs`, if given.
pub async fn follow_pipewire(
    program: String,
    tx: mpsc::UnboundedSender<Input>,
    outputs: Option<OutputsTx>,
) {
    let mut backoff = Duration::from_secs(1);
    loop {
        let started = tokio::time::Instant::now();
        let result = monitor(&program, &tx, outputs.as_ref()).await;
        if tx.send(Input::Pipewire(None)).is_err() {
            return;
        }
        if let Some(outputs) = &outputs {
            let _ = outputs.send(None);
        }
        match result {
            Ok(()) => tracing::info!("capture: {program} exited"),
            Err(err) => tracing::warn!("capture: {program}: {err}"),
        }
        if started.elapsed() > MAX_BACKOFF {
            backoff = Duration::from_secs(1);
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

/// One run of `pw-dump --monitor`, folding its output into a graph and
/// sending what is captured, and the outputs, whenever they change.
async fn monitor(
    program: &str,
    tx: &mpsc::UnboundedSender<Input>,
    outputs_tx: Option<&OutputsTx>,
) -> std::io::Result<()> {
    let mut child = tokio::process::Command::new(program)
        .args(["--monitor", "--no-colors"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stream = Stream::default();
    let mut last: Option<Vec<Found>> = None;
    let mut last_outputs: Option<Outputs> = None;
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = stdout.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        // Output that cannot be read leaves the graph unknown from there
        // on (the next read starts mid-array): start again for a whole
        // dump.
        let folded = stream.feed(&chunk[..n]).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("unreadable output ({e}); restarting"),
            )
        })?;
        if folded {
            let found = stream.graph.uses();
            if last.as_ref() != Some(&found) {
                if tx.send(Input::Pipewire(Some(found.clone()))).is_err() {
                    return Ok(());
                }
                last = Some(found);
            }
            if let Some(outputs_tx) = outputs_tx {
                let outputs = stream.graph.outputs();
                if last_outputs.as_ref() != Some(&outputs) {
                    // The watch stopping is no reason to stop capture.
                    let _ = outputs_tx.send(Some(outputs.clone()));
                    last_outputs = Some(outputs);
                }
            }
        }
    }
    child.wait().await?;
    Ok(())
}

/// `pw-dump --monitor`'s output, read a piece at a time: JSON arrays one
/// after another, any of them possibly split across reads.
#[derive(Default)]
struct Stream {
    buf: Vec<u8>,
    graph: graph::Graph,
}

impl Stream {
    /// Takes in `bytes`; whether any whole array was folded in. An error
    /// if they are not JSON: what follows cannot be trusted.
    fn feed(&mut self, bytes: &[u8]) -> Result<bool, serde_json::Error> {
        self.buf.extend_from_slice(bytes);
        let mut used = 0;
        let mut folded = false;
        loop {
            let mut values =
                serde_json::Deserializer::from_slice(&self.buf[used..]).into_iter::<Value>();
            match values.next() {
                Some(Ok(value)) => {
                    used += values.byte_offset();
                    self.graph.apply(&value);
                    folded = true;
                }
                // The rest has not come yet.
                Some(Err(e)) if e.is_eof() => break,
                Some(Err(e)) => return Err(e),
                None => {
                    used = self.buf.len();
                    break;
                }
            }
        }
        self.buf.drain(..used);
        Ok(folded)
    }
}

#[cfg(test)]
mod tests;
