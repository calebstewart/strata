//! The screen-share picker (#289): xdph's picker, answered by the palette.
//!
//! xdg-desktop-portal-hyprland (xdph) does the capture; when an app asks
//! to share, it runs a picker program and reads the choice from its
//! stdout. The home-manager module sets that program
//! (`screencopy:custom_picker_binary`) to `strata share-picker`, which
//! passes xdph's lists here in `share.pick` and prints what it gets back.
//!
//! The contract, from xdph 1.5.0's `src/shared/ScreencopyShared.cpp`:
//!
//! - `--allow-token` on the command line when `allow_token_by_default` is
//!   set: "don't ask again" starts on.
//! - `XDPH_OUTPUT_SHARING_LIST`: `len:NAME:x:y:w:h;` per monitor.
//! - `XDPH_WINDOW_SHARING_LIST`:
//!   `HANDLE[HC>]class[HT>]title[HE>]ADDRESS[HA>]` per window, `ADDRESS`
//!   being Hyprland's window address in decimal (0 when unknown).
//! - `XDPH_WORKSPACE_SHARING_LIST_V3`:
//!   `ID[HN>]len:NAME[HM>]n:len:OUT...[HE>]` per workspace; empty when
//!   Hyprland offers no ext-workspace.
//! - The answer, one line on stdout: `[SELECTION]<flags>/` then
//!   `screen:NAME`, `window:HANDLE`, `workspace-id:ID` or
//!   `region:OUT@x,y,w,h` (x and y relative to the output). The flag `r`
//!   lets xdph give the app a restore token, so the app's next share with
//!   it skips the picker altogether. No `[SELECTION]` cancels the share.
//!
//! `share.pick` is answered only once the user has chosen: the call is
//! held open while the palette is up. strata-core tags each window with
//! its project, announces the `share.pick` event, and waits for the shell
//! to say it is showing it (`share.shown`); no shell within
//! [`SHOWN_TIMEOUT`] fails the call, and the command cancels the share.
//! The palette answers with `share.choose` or `share.cancel`. A region is
//! drawn here, with slurp, once the palette has closed. One share is
//! picked at a time: a second `share.pick` meanwhile is refused. The
//! command going away (xdph gave up) ends the pick, and the `share.closed`
//! event closes the palette.
//!
//! A screen recording (#434, crate::recording) asks through the same
//! portal: strata-core starts gpu-screen-recorder, which asks xdph, which
//! runs the picker. The recorder says so first ([`Shares::expect_recording`]),
//! so the next pick, while the recorder still waits for it, is the
//! recording's: the event says `recording: true` (the palette asks what to
//! record), no restore token is ever given (the next recording asks
//! again), and the choice goes to the recorder instead of the listener.
//! The recorder hears when its pick starts (it gives up if that takes too
//! long: another picker may be xdph's), what was chosen, or why the pick
//! failed; a cancelled pick drops its answer. It can end its pick too
//! ([`Shares::cancel_recording`]), when the recording is stopped first.
//!
//! The picker's Keys chip (#495) asks to show the keys pressed while the
//! share runs. The event says where it starts (`keys`: the recording's or
//! the share's default, null when nothing shows keys); `share.choose`
//! answers with `keys`. A screen, a project or a region chosen with it on
//! goes to the keys service (crate::keys), placed there; a window never
//! does, since the pill is not in a window's capture.
//!
//! xdph does not say which app asks, so an app's share asked for in the
//! moment between the recorder starting and asking is taken for the
//! recording's: the palette asks what to record, and the app gets what is
//! chosen, without a restore token.

use std::future::Future;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};
use tokio::sync::oneshot;

use crate::rpc::Registry;
use crate::state::StateHub;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How long the shell has to say it shows the picker.
pub const SHOWN_TIMEOUT: Duration = Duration::from_secs(2);
/// How long the palette takes to fade out before slurp draws over it.
const PALETTE_FADE: Duration = Duration::from_millis(250);
/// What became of a recording's pick (dropped unsent: cancelled).
#[derive(Debug, Clone, PartialEq)]
pub enum RecordingPick {
    /// What was chosen, as [`Shares::on_pick`]'s listener would hear it.
    Chosen(Value),
    /// The pick failed (no shell showed it): why, for the user.
    Failed(String),
}

/// A recording's pick, as [`Shares::expect_recording`] gives it.
pub struct ExpectedPick {
    /// Sent when the pick starts (the picker is offered).
    pub started: oneshot::Receiver<()>,
    pub chosen: oneshot::Receiver<RecordingPick>,
}

/// A monitor xdph offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Screen {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// A window xdph offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedWindow {
    /// xdph's handle for it: what `window:` answers with.
    pub handle: u32,
    pub class: String,
    pub title: String,
    /// Hyprland's address, `0x`-prefixed as `hyprctl` prints it; `None`
    /// when xdph could not map the window.
    pub address: Option<String>,
}

/// A workspace xdph offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedWorkspace {
    /// xdph's id for it: what `workspace-id:` answers with.
    pub id: u64,
    pub name: String,
}

/// Takes `value` up to the first `sep`, and the rest after it.
fn split_once<'a>(value: &'a str, sep: &str) -> Option<(&'a str, &'a str)> {
    let at = value.find(sep)?;
    Some((&value[..at], &value[at + sep.len()..]))
}

/// Takes a `len:` prefixed string (the length in bytes) off `value`.
fn take_sized(value: &str) -> Option<(&str, &str)> {
    let (len, rest) = split_once(value, ":")?;
    let len: usize = len.parse().ok()?;
    let text = rest.get(..len)?;
    Some((text, &rest[len..]))
}

/// `XDPH_OUTPUT_SHARING_LIST`. A malformed record ends the list.
pub fn parse_screens(list: &str) -> Vec<Screen> {
    let mut out = Vec::new();
    let mut rest = list;
    while !rest.is_empty() {
        let Some((name, after)) = take_sized(rest) else {
            break;
        };
        let Some(after) = after.strip_prefix(':') else {
            break;
        };
        let Some((geometry, after)) = split_once(after, ";") else {
            break;
        };
        let nums: Vec<i32> = geometry.split(':').filter_map(|n| n.parse().ok()).collect();
        rest = after;
        if let [x, y, width, height] = nums[..] {
            if !name.is_empty() && width > 0 && height > 0 {
                out.push(Screen {
                    name: name.to_owned(),
                    x,
                    y,
                    width,
                    height,
                });
            }
        }
    }
    out
}

/// `XDPH_WINDOW_SHARING_LIST`. A malformed record ends the list.
pub fn parse_windows(list: &str) -> Vec<OfferedWindow> {
    let mut out = Vec::new();
    let mut rest = list;
    while !rest.is_empty() {
        let Some((handle, after)) = split_once(rest, "[HC>]") else {
            break;
        };
        let Some((class, after)) = split_once(after, "[HT>]") else {
            break;
        };
        let Some((title, after)) = split_once(after, "[HE>]") else {
            break;
        };
        let Some((address, after)) = split_once(after, "[HA>]") else {
            break;
        };
        rest = after;
        let Ok(handle) = handle.parse::<u32>() else {
            continue;
        };
        let address = address
            .parse::<u64>()
            .ok()
            .filter(|a| *a != 0)
            .map(|a| format!("0x{a:x}"));
        out.push(OfferedWindow {
            handle,
            class: class.to_owned(),
            title: title.to_owned(),
            address,
        });
    }
    out
}

/// `XDPH_WORKSPACE_SHARING_LIST_V3`. A malformed record ends the list.
pub fn parse_workspaces(list: &str) -> Vec<OfferedWorkspace> {
    let mut out = Vec::new();
    let mut rest = list;
    while !rest.is_empty() {
        let Some((id, after)) = split_once(rest, "[HN>]") else {
            break;
        };
        let Some((name, after)) = take_sized(after) else {
            break;
        };
        let Some(after) = after.strip_prefix("[HM>]") else {
            break;
        };
        // The outputs it is on: counted, each `len:NAME`. Not used.
        let Some((count, mut after)) = split_once(after, ":") else {
            break;
        };
        let Ok(count) = count.parse::<usize>() else {
            break;
        };
        let mut ok = true;
        for _ in 0..count {
            match take_sized(after) {
                Some((_, next)) => after = next,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        let Some(after) = after.strip_prefix("[HE>]").filter(|_| ok) else {
            break;
        };
        rest = after;
        if let Ok(id) = id.parse::<u64>() {
            if id != 0 {
                out.push(OfferedWorkspace {
                    id,
                    name: name.to_owned(),
                });
            }
        }
    }
    out
}

/// What the user chose, as xdph reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Screen(String),
    Window(u32),
    Workspace(u64),
    Region {
        output: String,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
}

/// The line `strata share-picker` prints for xdph.
pub fn selection(target: &Target, remember: bool) -> String {
    let flags = if remember { "r" } else { "" };
    let what = match target {
        Target::Screen(name) => format!("screen:{name}"),
        Target::Window(handle) => format!("window:{handle}"),
        Target::Workspace(id) => format!("workspace-id:{id}"),
        Target::Region {
            output,
            x,
            y,
            width,
            height,
        } => format!("region:{output}@{x},{y},{width},{height}"),
    };
    format!("[SELECTION]{flags}/{what}")
}

/// slurp's `%o %X %Y %W %H`: the output and the box relative to it.
pub fn parse_region(line: &str) -> Option<Target> {
    let mut parts = line.split_whitespace();
    let output = parts.next()?.to_owned();
    let mut num = || parts.next()?.parse::<u32>().ok();
    let (x, y, width, height) = (num()?, num()?, num()?, num()?);
    if parts.next().is_some() || width == 0 || height == 0 {
        return None;
    }
    Some(Target::Region {
        output,
        x,
        y,
        width,
        height,
    })
}

/// What strata knows of the desktop when a share is asked for.
#[derive(Debug, Clone, Default)]
pub struct Context {
    /// Window addresses (`0x...`), most recently focused first, with the
    /// project each is in.
    pub windows: Vec<(String, Option<i64>)>,
    /// Each project's id and workspace name: the projects that can be
    /// shared whole. Not Home, which spans every numbered workspace.
    pub projects: Vec<(i64, String)>,
    /// The focused window when the share was asked for: most likely the
    /// app asking. Its class and address.
    pub focused: Option<(String, String)>,
}

/// `share.pick`'s params: xdph's environment and arguments, as given.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub outputs: String,
    pub windows: String,
    pub workspaces: String,
    pub allow_token: bool,
}

/// Classes of strata's own windows, never named as the app asking.
const OWN_CLASSES: &[&str] = &["org.quickshell", "quickshell", "strata"];

/// The pick waiting for the palette.
struct Pending {
    id: u64,
    screens: Vec<Screen>,
    windows: Vec<OfferedWindow>,
    workspaces: Vec<OfferedWorkspace>,
    /// Each offered window's project, by handle, and each project's
    /// workspace, by xdph's id: to say what was shared.
    window_projects: Vec<(u32, Option<i64>)>,
    workspace_projects: Vec<(u64, i64)>,
    /// The class of the app most likely asking (the focused window).
    requester: Option<String>,
    /// Taken by `share.shown`.
    shown: Option<oneshot::Sender<()>>,
    /// Taken by the answer. A region being drawn has taken it.
    answer: Option<oneshot::Sender<Option<String>>>,
    /// A recording's pick: told what was chosen instead of the listener.
    /// Dropped unanswered when the pick is cancelled or goes away.
    recording: Option<oneshot::Sender<RecordingPick>>,
}

/// Draws a region, for "A region…".
pub trait Regions: Send + Sync {
    /// The region drawn, `None` when the drawing was cancelled.
    fn draw(&self) -> BoxFuture<'_, Result<Option<Target>, String>>;
}

/// Told of each choice: what is shared (see [`Shares::on_pick`]) and the
/// class of the app most likely asking.
pub type PickListener = Arc<dyn Fn(Value, Option<String>) + Send + Sync>;

pub struct Shares {
    hub: Arc<StateHub>,
    regions: Arc<dyn Regions>,
    inner: Mutex<Inner>,
    listener: Mutex<Option<PickListener>>,
    keys: Mutex<Option<KeysHook>>,
}

/// Told where a pick chose to show the keys (crate::keys::Place), and
/// whether it is a recording's.
pub type KeysSink = Arc<dyn Fn(Value, bool) + Send + Sync>;

/// The keys service, with where the picker's Keys chip starts.
#[derive(Clone)]
struct KeysHook {
    sink: KeysSink,
    recording: bool,
    share: bool,
}

#[derive(Default)]
struct Inner {
    next: u64,
    pending: Option<Pending>,
    /// A recording waiting for its pick.
    recording: Option<(oneshot::Sender<()>, oneshot::Sender<RecordingPick>)>,
}

/// Ends the pick `id` if the call goes away before it is answered.
struct Ending<'a> {
    shares: &'a Shares,
    id: u64,
}

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        self.shares.end(self.id);
    }
}

fn unavailable(message: impl Into<String>) -> RpcError {
    RpcError::new(codes::SHELL_UNAVAILABLE, message)
}

impl Shares {
    pub fn new(hub: Arc<StateHub>, regions: Arc<dyn Regions>) -> Arc<Self> {
        Arc::new(Self {
            hub,
            regions,
            inner: Mutex::new(Inner::default()),
            listener: Mutex::new(None),
            keys: Mutex::new(None),
        })
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A recording is starting: the next pick, while `chosen` is held, is
    /// its own. `started` hears when it starts; `chosen` what was chosen,
    /// or why it failed, and is dropped unanswered if the pick is
    /// cancelled. One expected already is dropped.
    pub fn expect_recording(&self) -> ExpectedPick {
        let (started_tx, started) = oneshot::channel();
        let (chosen_tx, chosen) = oneshot::channel();
        self.inner().recording = Some((started_tx, chosen_tx));
        ExpectedPick { started, chosen }
    }

    /// The recording stopped before its pick was answered: forgets the
    /// pick expected, and ends the one offered (the palette closes; xdph
    /// hears it was cancelled).
    pub fn cancel_recording(&self) {
        let answer = {
            let mut inner = self.inner();
            inner.recording = None;
            match inner.pending.as_mut() {
                Some(p) if p.recording.is_some() => {
                    p.recording = None;
                    p.answer.take()
                }
                _ => None,
            }
        };
        if let Some(answer) = answer {
            let _ = answer.send(None);
        }
    }

    /// Drops the pick `id`, if it still waits, and closes the palette's.
    fn end(&self, id: u64) {
        let ended = {
            let mut inner = self.inner();
            match &inner.pending {
                Some(p) if p.id == id => {
                    inner.pending = None;
                    true
                }
                _ => false,
            }
        };
        if ended {
            self.hub.emit("share.closed", json!({ "id": id }));
        }
    }

    /// `share.pick`: offers xdph's lists in the palette and waits for the
    /// choice. Returns the line for xdph, `None` for a cancelled share.
    /// `gone` resolves if the caller goes away first.
    pub async fn pick(
        &self,
        request: Request,
        context: Context,
        gone: impl Future<Output = ()>,
    ) -> Result<Option<String>, RpcError> {
        let screens = parse_screens(&request.outputs);
        let mut windows = parse_windows(&request.windows);
        let workspaces = parse_workspaces(&request.workspaces);
        // Most recently focused first; windows strata does not know after,
        // in xdph's order.
        let rank = |w: &OfferedWindow| {
            w.address
                .as_ref()
                .and_then(|a| context.windows.iter().position(|(addr, _)| addr == a))
                .unwrap_or(usize::MAX)
        };
        windows.sort_by_key(rank);
        let project_of = |w: &OfferedWindow| {
            w.address.as_ref().and_then(|a| {
                context
                    .windows
                    .iter()
                    .find(|(addr, _)| addr == a)
                    .and_then(|(_, p)| *p)
            })
        };
        let focused = context
            .focused
            .as_ref()
            .filter(|(class, _)| !class.is_empty() && !OWN_CLASSES.contains(&class.as_str()));

        let window_projects = windows.iter().map(|w| (w.handle, project_of(w))).collect();
        let workspace_projects = workspaces
            .iter()
            .filter_map(|ws| {
                let (project, _) = context.projects.iter().find(|(_, name)| *name == ws.name)?;
                Some((ws.id, *project))
            })
            .collect();

        let (shown_tx, shown_rx) = oneshot::channel();
        let (answer_tx, answer_rx) = oneshot::channel();
        let id = {
            let mut inner = self.inner();
            if inner.pending.is_some() {
                return Err(unavailable("another screen share is being picked"));
            }
            inner.next += 1;
            let id = inner.next;
            // The recorder gone (it failed, or gave up): an app's.
            let recording = inner
                .recording
                .take()
                .filter(|(_, chosen)| !chosen.is_closed())
                .map(|(started, chosen)| {
                    let _ = started.send(());
                    chosen
                });
            inner.pending = Some(Pending {
                id,
                screens: screens.clone(),
                windows: windows.clone(),
                workspaces: workspaces.clone(),
                window_projects,
                workspace_projects,
                requester: focused.map(|(class, _)| class.clone()),
                shown: Some(shown_tx),
                answer: Some(answer_tx),
                recording,
            });
            id
        };
        let recording = self
            .inner()
            .pending
            .as_ref()
            .is_some_and(|p| p.recording.is_some());
        // strata asks for its own recording: no app to name, and nothing
        // to remember.
        let focused = focused.filter(|_| !recording);
        let _ending = Ending { shares: self, id };

        let window_rows: Vec<Value> = windows
            .iter()
            .map(|w| {
                json!({
                    "handle": w.handle,
                    "class": w.class,
                    "title": w.title,
                    "address": w.address,
                    "project": project_of(w),
                    "requester": focused.is_some_and(|(_, a)| w.address.as_deref() == Some(a.as_str())),
                })
            })
            .collect();
        // Only a project's workspace is offered: sharing a project.
        let project_rows: Vec<Value> = workspaces
            .iter()
            .filter_map(|ws| {
                let (project, _) = context.projects.iter().find(|(_, name)| *name == ws.name)?;
                Some(json!({ "workspace": ws.id, "name": ws.name, "project": project }))
            })
            .collect();
        self.hub.emit(
            "share.pick",
            json!({
                "id": id,
                "recording": recording,
                "allowToken": request.allow_token && !recording,
                // Where the Keys chip starts; null: no chip.
                "keys": self.keys_hook().map(|k| if recording { k.recording } else { k.share }),
                "requester": focused.map(|(class, _)| json!({ "class": class })),
                "screens": screens,
                "projects": project_rows,
                "windows": window_rows,
            }),
        );

        tokio::pin!(gone);
        tokio::select! {
            shown = tokio::time::timeout(SHOWN_TIMEOUT, shown_rx) => {
                if !matches!(shown, Ok(Ok(()))) {
                    let why = "the strata shell did not show the share picker";
                    self.fail_recording(id, why);
                    return Err(unavailable(why));
                }
            }
            () = &mut gone => return Ok(None),
        }
        tokio::select! {
            answer = answer_rx => Ok(answer.ok().flatten()),
            () = &mut gone => Ok(None),
        }
    }

    /// Tells the recorder its pick `id` failed, if it is a recording's.
    fn fail_recording(&self, id: u64, why: &str) {
        let recording = {
            let mut inner = self.inner();
            inner
                .pending
                .as_mut()
                .filter(|p| p.id == id)
                .and_then(|p| p.recording.take())
        };
        if let Some(recording) = recording {
            let _ = recording.send(RecordingPick::Failed(why.into()));
        }
    }

    /// `share.shown`: the palette shows pick `id`.
    pub fn shown(&self, id: u64) -> Result<(), RpcError> {
        let mut inner = self.inner();
        match &mut inner.pending {
            Some(p) if p.id == id => {
                if let Some(tx) = p.shown.take() {
                    let _ = tx.send(());
                }
                Ok(())
            }
            _ => Err(RpcError::not_found(format!(
                "no share {id} is being picked"
            ))),
        }
    }

    /// Takes the answer of pick `id`, checking `target` against what it
    /// offered (a region is checked once drawn).
    fn answer_for(
        &self,
        id: u64,
        target: Option<&Target>,
    ) -> Result<oneshot::Sender<Option<String>>, RpcError> {
        let mut inner = self.inner();
        let Some(p) = inner.pending.as_mut().filter(|p| p.id == id) else {
            return Err(RpcError::not_found(format!(
                "no share {id} is being picked"
            )));
        };
        if let Some(target) = target {
            let offered = match target {
                Target::Screen(name) => p.screens.iter().any(|s| &s.name == name),
                Target::Window(handle) => p.windows.iter().any(|w| w.handle == *handle),
                Target::Workspace(ws) => p.workspaces.iter().any(|w| w.id == *ws),
                Target::Region { output, .. } => p.screens.iter().any(|s| &s.name == output),
            };
            if !offered {
                return Err(RpcError::invalid_params("that was not offered for sharing"));
            }
        }
        p.answer
            .take()
            .ok_or_else(|| RpcError::not_found(format!("share {id} has been answered")))
    }

    /// `share.choose`: the user chose `target` (a screen, window or
    /// project; `None` for a region, drawn now).
    pub fn choose(
        self: &Arc<Self>,
        id: u64,
        target: Option<Target>,
        remember: bool,
        keys: bool,
    ) -> Result<(), RpcError> {
        // A recording's pick never gives a restore token: the next
        // recording asks again.
        let remember = remember && !self.recording(id);
        match target {
            Some(target) => {
                let answer = self.answer_for(id, Some(&target))?;
                self.picked(id, &target, keys);
                let _ = answer.send(Some(selection(&target, remember)));
            }
            None => {
                let answer = self.answer_for(id, None)?;
                let shares = self.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(PALETTE_FADE).await;
                    let line = match shares.regions.draw().await {
                        Ok(Some(region)) => shares.region_offered(id, &region).then(|| {
                            shares.picked(id, &region, keys);
                            selection(&region, remember)
                        }),
                        Ok(None) => None,
                        Err(err) => {
                            tracing::warn!("cannot draw a region to share: {err}");
                            None
                        }
                    };
                    let _ = answer.send(line);
                });
            }
        }
        Ok(())
    }

    /// Offers the Keys chip from now on, starting on as `recording` says
    /// for a recording's pick and `share` for an app's, and tells `sink`
    /// where a pick chose to show them.
    pub fn on_keys(&self, sink: KeysSink, recording: bool, share: bool) {
        *self.keys.lock().unwrap_or_else(|e| e.into_inner()) = Some(KeysHook {
            sink,
            recording,
            share,
        });
    }

    fn keys_hook(&self) -> Option<KeysHook> {
        self.keys.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Tells `listener` of each choice from now on (crate::capture names
    /// the share with it).
    pub fn on_pick(&self, listener: PickListener) {
        *self.listener.lock().unwrap_or_else(|e| e.into_inner()) = Some(listener);
    }

    /// What `target` of pick `id` shares, for people: `{"screen": NAME}`,
    /// `{"window": TITLE, "class": CLASS, "project": ID|null}`,
    /// `{"project": ID}` or `{"region": OUTPUT}`; and the requester.
    fn describe(p: &Pending, target: &Target) -> Option<(Value, Option<String>)> {
        let what = match target {
            Target::Screen(name) => json!({ "screen": name }),
            Target::Window(handle) => {
                let w = p.windows.iter().find(|w| w.handle == *handle)?;
                let project = p
                    .window_projects
                    .iter()
                    .find(|(h, _)| h == handle)
                    .and_then(|(_, project)| *project);
                json!({ "window": w.title, "class": w.class, "project": project })
            }
            Target::Workspace(ws) => {
                let (_, project) = p.workspace_projects.iter().find(|(w, _)| w == ws)?;
                json!({ "project": project })
            }
            Target::Region { output, .. } => json!({ "region": output }),
        };
        Some((what, p.requester.clone()))
    }

    /// Whether pick `id` is a recording's.
    fn recording(&self, id: u64) -> bool {
        self.inner()
            .pending
            .as_ref()
            .is_some_and(|p| p.id == id && p.recording.is_some())
    }

    /// Where `target` of pick `id` shows the keys (crate::keys::Place):
    /// nowhere for a window, whose capture has no pill.
    fn keys_place(p: &Pending, target: &Target) -> Option<Value> {
        match target {
            Target::Screen(name) => Some(json!({ "screen": name })),
            Target::Window(_) => None,
            Target::Workspace(ws) => {
                let (_, project) = p.workspace_projects.iter().find(|(w, _)| w == ws)?;
                Some(json!({ "project": project }))
            }
            Target::Region {
                output,
                x,
                y,
                width,
                height,
            } => Some(json!({
                "screen": output, "x": x, "y": y, "width": width, "height": height,
            })),
        }
    }

    /// Tells the listener what pick `id` chose, or the recorder for a
    /// recording's; with `keys`, the keys service where to show them.
    fn picked(&self, id: u64, target: &Target, keys: bool) {
        let (described, recording, place) = {
            let mut inner = self.inner();
            let Some(p) = inner.pending.as_mut().filter(|p| p.id == id) else {
                return;
            };
            let place = Self::keys_place(p, target).filter(|_| keys);
            (Self::describe(p, target), p.recording.take(), place)
        };
        if let (Some(place), Some(hook)) = (place, self.keys_hook()) {
            (hook.sink)(place, recording.is_some());
        }
        let Some((what, requester)) = described else {
            return;
        };
        if let Some(recording) = recording {
            let _ = recording.send(RecordingPick::Chosen(what));
            return;
        }
        let listener = self
            .listener
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(listener) = listener {
            listener(what, requester);
        }
    }

    /// Whether a drawn region is on a monitor pick `id` offered.
    fn region_offered(&self, id: u64, region: &Target) -> bool {
        let Target::Region { output, .. } = region else {
            return false;
        };
        let inner = self.inner();
        let offered = inner
            .pending
            .as_ref()
            .filter(|p| p.id == id)
            .is_some_and(|p| p.screens.iter().any(|s| &s.name == output));
        if !offered {
            tracing::warn!("region drawn on {output}, which xdph did not offer");
        }
        offered
    }

    /// `share.cancel`: the palette closed without a choice.
    pub fn cancel(&self, id: u64) -> Result<(), RpcError> {
        let answer = self.answer_for(id, None)?;
        let _ = answer.send(None);
        Ok(())
    }
}

/// slurp, for the region.
pub struct Slurp {
    pub program: String,
    pub hypr: crate::hypr::Locator,
}

impl Regions for Slurp {
    fn draw(&self) -> BoxFuture<'_, Result<Option<Target>, String>> {
        Box::pin(async move {
            let mut cmd = tokio::process::Command::new(&self.program);
            cmd.args(["-f", "%o %X %Y %W %H"])
                .stdin(Stdio::null())
                .kill_on_drop(true);
            crate::screenshot::session_env(&mut cmd, &self.hypr);
            let out = cmd
                .output()
                .await
                .map_err(|e| format!("cannot run slurp: {e}"))?;
            // slurp exits 1 when the drawing is cancelled (Esc).
            if !out.status.success() {
                return Ok(None);
            }
            let text = String::from_utf8_lossy(&out.stdout);
            parse_region(text.trim())
                .map(Some)
                .ok_or_else(|| format!("unexpected slurp output {:?}", text.trim()))
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChooseParams {
    id: u64,
    screen: Option<String>,
    window: Option<u32>,
    workspace: Option<u64>,
    #[serde(default)]
    region: bool,
    #[serde(default)]
    remember: bool,
    /// The Keys chip (#495): show the keys pressed while it runs.
    #[serde(default)]
    keys: bool,
}

impl ChooseParams {
    /// The target: `Ok(None)` for a region still to be drawn.
    fn target(&self) -> Result<Option<Target>, RpcError> {
        let given = [
            self.screen.is_some(),
            self.window.is_some(),
            self.workspace.is_some(),
            self.region,
        ];
        if given.iter().filter(|g| **g).count() != 1 {
            return Err(RpcError::invalid_params(
                "give exactly one of screen, window, workspace and region",
            ));
        }
        Ok(if let Some(name) = &self.screen {
            Some(Target::Screen(name.clone()))
        } else if let Some(handle) = self.window {
            Some(Target::Window(handle))
        } else {
            self.workspace.map(Target::Workspace)
        })
    }
}

/// Builds a pick's [`Context`] from what strata-core knows now.
pub trait Desktop: Send + Sync {
    fn context(&self) -> BoxFuture<'_, Context>;
}

pub fn register(registry: &mut Registry, service: Arc<Shares>, desktop: Arc<dyn Desktop>) {
    let s = service.clone();
    registry.register_peer("share.pick", move |p: Request, peer| {
        let s = s.clone();
        let desktop = desktop.clone();
        async move {
            let context = desktop.context().await;
            let line = s
                .pick(p, context, async move { peer.closed().await })
                .await?;
            Ok::<Value, RpcError>(json!({ "selection": line }))
        }
    });
    let s = service.clone();
    registry.register("share.shown", move |p: IdParams| {
        let s = s.clone();
        async move {
            s.shown(p.id)?;
            Ok::<Value, RpcError>(Value::Null)
        }
    });
    let s = service.clone();
    registry.register("share.choose", move |p: ChooseParams| {
        let s = s.clone();
        async move {
            let target = p.target()?;
            s.choose(p.id, target, p.remember, p.keys)?;
            Ok::<Value, RpcError>(Value::Null)
        }
    });
    registry.register("share.cancel", move |p: IdParams| {
        let s = service.clone();
        async move {
            s.cancel(p.id)?;
            Ok::<Value, RpcError>(Value::Null)
        }
    });
}

#[cfg(test)]
mod tests;
