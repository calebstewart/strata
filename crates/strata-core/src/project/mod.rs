//! Projects: a repository, its Hyprland workspace, and its terminals.
//!
//! - Each project has a named workspace (its slug, e.g. `strata`). Opening a
//!   project focuses it, creating it if needed.
//! - Closing a project moves every window on its workspace to a per-project
//!   special workspace, `special:strata-hidden-<slug>`, which nothing shows.
//!   Opening it again moves them back, so the windows (and the processes in
//!   them) survive untouched and reopening is instant.
//! - Terminal windows (by class, Alacritty) on a project's workspace are
//!   saved in `project_terminals` with their working directory, order, and
//!   (allowlisted) foreground program. When the project opens, every saved
//!   terminal without a live window is started again; after a reboot that is
//!   all of them.
//! - The Home project is the home directory (`Config::home`), and it owns
//!   every numbered workspace (`1`, `2`, …), so every monitor starts in it
//!   and no workspace strata knows of is in no project. It is never closed
//!   and holds no colour: it shows as open while it has windows. Opening it
//!   goes to the numbered workspace used last that still has windows. It
//!   has no agents (`agents` leaves it out).
//!
//! - Each project also has a scratch terminal, shown over its workspace on a
//!   key and hidden again (see [`scratch`]).
//! - With more than one monitor, each shows its own project, and a project
//!   keeps its monitor across unplugging it (see [`monitors`]).
//!
//! The service keeps a copy of Hyprland's window list, refreshed from
//! `j/clients` after any window or workspace event (debounced) and every
//! `snapshotIntervalSecs`. Diffing the list is simpler and more robust than
//! interpreting each event.

pub mod bus;
pub mod first_open;
pub mod idle;
mod monitors;
pub mod rpc;
pub mod scratch;
pub mod scratch_panel;
pub mod store;
pub mod terminal;
pub mod time;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;
use strata_ipc::{Opener, OpenerName, ProjectInfo, RpcError, WindowInfo};
use tokio::sync::{mpsc, Mutex};

use crate::config::Config;
use crate::hypr::events::Signal;
use crate::hypr::{self, Dispatch, Hypr};
use crate::spawn::Spawner;
use crate::state::StateHub;
use crate::store::Store;
use store::{ProjectRow, TerminalRow};
use terminal::ProcFs;

/// How long a closed terminal's row is kept before it is forgotten. When the
/// compositor exits, windows close just before the event socket does; rows
/// still pending then are kept, so a logout does not wipe every project's
/// terminals.
const REMOVAL_GRACE: Duration = Duration::from_secs(5);
/// How long a launched terminal is waited for.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(30);
/// Events are coalesced for this long before the window list is refreshed.
const DEBOUNCE: Duration = Duration::from_millis(40);
/// The title of a project's agent window, before the project's workspace
/// (`AgentWindows.title` in the shell: "Agents · strata").
pub const AGENT_WINDOW_TITLE_PREFIX: &str = "Agents · ";

/// The workspace named in an agent window's title ("Agents · strata"), or
/// None for any other window. Its first title, since a window may retitle
/// itself.
fn agent_window_workspace(client: &hypr::Client) -> Option<&str> {
    let title = if client.initial_title.is_empty() {
        &client.title
    } else {
        &client.initial_title
    };
    title.strip_prefix(AGENT_WINDOW_TITLE_PREFIX)
}

/// Events after which the window list or workspaces may have changed: these
/// re-read `j/clients` (debounced). Title and focus changes, which shells
/// cause on every prompt, are applied from the event payload instead (see
/// `ProjectService::apply_event`).
const REFRESH_EVENTS: &[&str] = &[
    "openwindow",
    "closewindow",
    "movewindow",
    "movewindowv2",
    "workspace",
    "workspacev2",
    "focusedmonv2",
    "activespecialv2",
    "renameworkspace",
    "destroyworkspacev2",
    "moveworkspacev2",
    "monitoraddedv2",
    "monitorremovedv2",
];

struct PendingLaunch {
    pid: i64,
    project_id: i64,
    /// The saved terminal being restored, or None for a fresh one.
    terminal_id: Option<i64>,
    /// Where its window goes if it maps elsewhere: the project's workspace,
    /// or for Home the numbered one it was started for.
    workspace: String,
    started: Instant,
}

#[derive(Default)]
struct Inner {
    connected: bool,
    windows: BTreeMap<String, hypr::Client>,
    active_workspace: String,
    active_window: Option<String>,
    /// The project on the focused workspace, as of the last full publish.
    active_project: Option<i64>,
    launches: Vec<PendingLaunch>,
    /// Project id -> when its agent window was asked for as what it opens
    /// with, until the window maps (or [`LAUNCH_TIMEOUT`]): like a pending
    /// launch, it keeps a second open from asking again.
    agent_window_asks: HashMap<i64, Instant>,
    /// Terminal row id -> when its window closed.
    removals: HashMap<i64, Instant>,
    /// Scratch terminals started and not yet mapped.
    scratch_launches: Vec<scratch::ScratchLaunch>,
    /// The scratch the shell's panel shows (`scratch.backend = "panel"`).
    panel_scratch: Option<scratch_panel::PanelScratch>,
    /// `windows` has been listed since Hyprland (re)connected: a window not
    /// in it is one that just mapped.
    listed: bool,
    /// Numbered (Home) workspaces, most recently focused first.
    home_recent: Vec<String>,
    /// Home's terminals have been restored since the daemon started, or
    /// there was no numbered workspace to restore them onto.
    home_checked: bool,
    /// The workspace of a project that just became Home (it was opened at
    /// the home directory before Home existed): its windows, live or
    /// parked, are moved onto a numbered workspace by the next refresh.
    adopt_from: Option<String>,
    /// The monitors, in id order (see [`monitors`]).
    screens: Vec<monitors::Screen>,
    /// The screens as the last monitor reconciliation saw them, which is
    /// what hotplug is found against (`screens` is also re-read outside a
    /// refresh, by opening and moving projects). None since Hyprland
    /// (re)connected.
    reconciled: Option<Vec<monitors::Screen>>,
    /// Monitors (by name) Hyprland reported removed since the last
    /// reconciliation: one removed and added back in between is otherwise
    /// invisible to it.
    removed_monitors: Vec<String>,
    /// Monitor key -> when this daemon last recorded it as attached, so
    /// `monitors_seen` is written at most hourly per monitor.
    seen_written: HashMap<String, Instant>,
    /// Workspace -> the monitor (name) it is on, for those that exist.
    ws_monitor: HashMap<String, String>,
    /// Numbered (Home) workspace -> the monitor (key) it belongs to: kept
    /// when Hyprland moves it off an unplugged monitor, which is how such a
    /// workspace is recognised and merged.
    home_origin: HashMap<String, String>,
    /// Monitor key -> the projects it showed, most recent first.
    history: HashMap<String, Vec<i64>>,
    /// Monitor key -> the workspace it showed when it was unplugged.
    shown_at_removal: HashMap<String, String>,
    /// The `monitors` list of the `hyprland` part, as of the last refresh.
    monitors_part: serde_json::Value,
    /// Windows apps asked to have placed in a project before they mapped
    /// (Projects1's `PlaceWindow`, [`bus`]).
    expected: Vec<Expected>,
}

/// How long a window asked to be placed is waited for.
pub const EXPECT_FOR: Duration = Duration::from_secs(10);
/// Windows one app may have waited for at once.
pub const EXPECT_MAX: usize = 8;

/// Which window an app means: by its first title or its class, and
/// perhaps its pid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowSpec {
    pub title: Option<String>,
    pub class: Option<String>,
    pub pid: Option<i64>,
}

impl WindowSpec {
    fn matches(&self, client: &hypr::Client) -> bool {
        let title = if client.initial_title.is_empty() {
            &client.title
        } else {
            &client.initial_title
        };
        self.title.as_ref().is_none_or(|t| t == title)
            && self.class.as_ref().is_none_or(|c| *c == client.class)
            && self.pid.is_none_or(|p| p == client.pid)
            && (self.title.is_some() || self.class.is_some())
    }
}

/// Whether a window's pid is the asking app's (see [`bus`]).
pub type Owns = Arc<dyn Fn(i64) -> bool + Send + Sync>;

/// Where `PlaceWindow` left a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    /// Moved now (or already there).
    Placed,
    /// Not mapped yet: it is moved when it maps, within [`EXPECT_FOR`].
    Waiting,
}

struct Expected {
    /// The app that asked.
    tag: String,
    project_id: i64,
    spec: WindowSpec,
    owns: Owns,
    until: Instant,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenResult {
    pub project: ProjectInfo,
    /// Hidden windows brought back.
    pub shown: usize,
    /// Terminals and programs started: restored terminals, or what a
    /// project with nothing in it opens with (see [`first_open`]).
    pub launched: usize,
    /// The project opened with nothing in it and its agent window was asked
    /// for (the `agent.window.open` event).
    pub agents: bool,
    /// `project.previous` only hid this special workspace (`special:comms`)
    /// shown over the project, which it went back to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<String>,
}

/// A terminal start, ready to hand to the spawner.
struct Launch {
    argv: Vec<String>,
    cwd: PathBuf,
}

/// What `open` may start, worked out before it takes the lock.
struct Prepared {
    /// By terminal row id.
    saved: HashMap<i64, Launch>,
    /// What a project with nothing in it starts (its first terminal, its
    /// commands), in order (see [`first_open`]).
    first: Vec<Launch>,
    /// It asks for its agent window as well.
    first_agents: bool,
}

pub struct ProjectService {
    config: Config,
    store: Store,
    hypr: Hypr,
    hub: Arc<StateHub>,
    spawner: Arc<dyn Spawner>,
    proc: ProcFs,
    inner: Mutex<Inner>,
    /// Focused time per project, told the focus on every publish.
    time: Arc<time::FocusTime>,
    /// Told the classes of the windows holding idle off (#433) after every
    /// refresh, and none when Hyprland goes away.
    idle_windows: std::sync::Mutex<Option<IdleWindows>>,
}

/// Takes the classes of the windows that hold idle off now, one per window.
pub type IdleWindows = Box<dyn Fn(Vec<String>) + Send + Sync>;

fn db_err(err: rusqlite::Error) -> RpcError {
    RpcError::internal(format!("database error: {err}"))
}

impl ProjectService {
    pub fn new(
        config: Config,
        store: Store,
        hypr: Hypr,
        hub: Arc<StateHub>,
        spawner: Arc<dyn Spawner>,
        proc: ProcFs,
    ) -> Arc<Self> {
        let mut inner = Inner::default();
        if let Some(home) = &config.home {
            // Canonical, as every other project's path is, so agents and
            // `project open ~` find it.
            let path = Path::new(home)
                .canonicalize()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| home.clone());
            match store::ensure_home(&store.conn(), &path) {
                Ok((_, adopted)) => inner.adopt_from = adopted,
                Err(err) => tracing::warn!("cannot make the Home project: {err}"),
            }
        }
        let time = time::FocusTime::new(store.clone(), hub.clone());
        let service = Arc::new(Self {
            config,
            store,
            hypr,
            hub,
            spawner,
            proc,
            inner: Mutex::new(inner),
            time,
            idle_windows: std::sync::Mutex::new(None),
        });
        if let Err(err) = store::reconcile_colors(&service.store.conn()) {
            tracing::warn!("cannot reconcile project colours: {err}");
        }
        // Subscribers see both parts from the start, before Hyprland answers.
        service.publish(&Inner::default());
        service
    }

    /// Where the windows holding idle off go (keep awake's holders, #433).
    /// Hyprland sends no event when a window's inhibitor starts or stops,
    /// so they are read on every refresh: window events and the snapshot
    /// tick. The sink is told the windows read so far at once: a refresh
    /// that ran before it was set told nobody.
    pub async fn on_idle_windows(&self, sink: IdleWindows) {
        // Under `inner`, as refreshes tell it: none can slip between.
        let inner = self.inner.lock().await;
        *self.idle_windows.lock().unwrap_or_else(|e| e.into_inner()) = Some(sink);
        self.tell_idle_windows(&inner.windows);
    }

    fn tell_idle_windows(&self, windows: &BTreeMap<String, hypr::Client>) {
        let guard = self.idle_windows.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sink) = guard.as_ref() {
            sink(
                windows
                    .values()
                    .filter(|c| c.inhibiting_idle)
                    .map(|c| c.class.clone())
                    .collect(),
            );
        }
    }

    /// Focused time per project (`project.time`, and its lock sink and
    /// idle feed).
    pub fn focus_time(&self) -> Arc<time::FocusTime> {
        self.time.clone()
    }

    /// Consumes Hyprland events for the daemon's lifetime.
    pub async fn run(self: Arc<Self>, mut signals: mpsc::Receiver<Signal>) {
        let interval = Duration::from_secs(self.config.snapshot_interval_secs.max(1));
        let mut snapshot = tokio::time::interval(interval);
        let mut housekeeping = tokio::time::interval(Duration::from_secs(1));
        let mut deadline: Option<tokio::time::Instant> = None;
        loop {
            let sleep = async {
                match deadline {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                signal = signals.recv() => match signal {
                    None => return,
                    Some(Signal::Connected) => {
                        self.inner.lock().await.connected = true;
                        self.refresh_logged().await;
                        self.restore_home().await;
                    }
                    Some(Signal::Disconnected) => {
                        let mut inner = self.inner.lock().await;
                        inner.connected = false;
                        inner.listed = false;
                        inner.reconciled = None;
                        inner.removed_monitors.clear();
                        // The compositor is going away (or crashed): keep the
                        // rows of terminals that just closed.
                        inner.removals.clear();
                        inner.windows.clear();
                        self.tell_idle_windows(&inner.windows);
                        self.publish(&inner);
                    }
                    Some(Signal::Event(event)) => {
                        // While a refresh is pending (workspacev2 or
                        // openwindow came first), publishing from memory would
                        // pair the new window with the old workspace and
                        // project, or show a new window as null; the refresh
                        // publishes the consistent picture instead.
                        if event.name == "monitorremovedv2" {
                            // ID,NAME,DESCRIPTION
                            if let Some(name) = event.data.split(',').nth(1) {
                                self.inner.lock().await.removed_monitors.push(name.to_owned());
                            }
                        }
                        if self.apply_event(&event, deadline.is_none()).await {
                            continue;
                        }
                        if REFRESH_EVENTS.contains(&event.name.as_str()) && deadline.is_none() {
                            deadline = Some(tokio::time::Instant::now() + DEBOUNCE);
                        }
                    }
                },
                _ = sleep => {
                    deadline = None;
                    self.refresh_logged().await;
                }
                _ = snapshot.tick() => self.refresh_logged().await,
                _ = housekeeping.tick() => self.housekeeping().await,
            }
        }
    }

    /// Applies a title or focus change straight from the event, without a
    /// refresh: no compositor requests, no `/proc` or database reads.
    /// Publishes the `hyprland` part only if `publish`. Returns whether the
    /// event was one of those.
    async fn apply_event(&self, event: &crate::hypr::events::Event, publish: bool) -> bool {
        match event.name.as_str() {
            "windowtitlev2" => {
                // ADDRESS,TITLE; the title may itself contain commas.
                let Some((address, title)) = event.data.split_once(',') else {
                    return true;
                };
                let address = hypr::normalize_address(address);
                let mut inner = self.inner.lock().await;
                let Some(client) = inner.windows.get_mut(&address) else {
                    // Not seen yet: the openwindow refresh reads its title.
                    return true;
                };
                client.title = title.to_owned();
                if publish && inner.active_window.as_deref() == Some(address.as_str()) {
                    self.publish_hyprland(&inner);
                }
                true
            }
            "activewindowv2" => {
                // ADDRESS, or empty when nothing is focused. Focus moving to
                // another workspace also sends workspacev2, which refreshes.
                let data = event.data.trim();
                let mut inner = self.inner.lock().await;
                inner.active_window = (!data.is_empty()).then(|| hypr::normalize_address(data));
                if publish {
                    self.publish_hyprland(&inner);
                }
                true
            }
            _ => false,
        }
    }

    /// Once per daemon start, while a numbered workspace is focused (as
    /// after a login), opens Home so its saved terminals come back, as
    /// opening any project restores its own. Only terminals with no live
    /// window are started: after a daemon restart in the middle of a
    /// session the first refresh has matched every live one to its row
    /// again, so nothing is started twice. Other windows (an `exec-once`
    /// browser) do not stop it.
    async fn restore_home(&self) {
        let home = {
            let mut inner = self.inner.lock().await;
            if inner.home_checked || !inner.listed {
                return;
            }
            inner.home_checked = true;
            if !store::is_numbered(&inner.active_workspace) {
                return;
            }
            match store::list(&self.store.conn()) {
                Ok(projects) => projects.into_iter().find(|p| p.is_home()),
                Err(err) => {
                    tracing::warn!("cannot read projects: {err}");
                    None
                }
            }
        };
        let Some(home) = home else {
            return;
        };
        // (`fresh` makes no difference: Home never starts a terminal of
        // its own.)
        match self.open(home, None, false).await {
            Ok(r) if r.launched > 0 => tracing::info!("restored {} Home terminals", r.launched),
            Ok(_) => {}
            Err(err) => tracing::warn!("cannot restore Home: {err}"),
        }
    }

    async fn refresh_logged(&self) {
        let mut inner = self.inner.lock().await;
        if let Err(err) = self.refresh(&mut inner).await {
            tracing::debug!("refresh failed: {err}");
        }
    }

    /// Forgets terminals closed more than the grace period ago, and launches
    /// that never produced a window.
    async fn housekeeping(&self) {
        let mut inner = self.inner.lock().await;
        inner
            .launches
            .retain(|l| l.started.elapsed() < LAUNCH_TIMEOUT);
        inner
            .agent_window_asks
            .retain(|_, at| at.elapsed() < LAUNCH_TIMEOUT);
        let proc = &self.proc;
        inner.scratch_launches.retain(|l| l.pending(proc));
        if !inner.connected {
            return;
        }
        // Hyprland sends no event when a floating window is dragged or
        // resized, so while a scratch is shown its box (the hole in the
        // shell's click-outside layer) is re-read every second.
        let scratch_shown = inner.windows.values().any(|c| {
            scratch::is_scratch(&self.config, c) && c.workspace.key() != scratch::SCRATCH_WORKSPACE
        });
        if scratch_shown {
            if let Err(err) = self.refresh(&mut inner).await {
                tracing::debug!("refresh failed: {err}");
            }
        }
        let expired: Vec<i64> = inner
            .removals
            .iter()
            .filter(|(_, at)| at.elapsed() >= REMOVAL_GRACE)
            .map(|(id, _)| *id)
            .collect();
        if expired.is_empty() {
            return;
        }
        {
            let conn = self.store.conn();
            for id in &expired {
                if let Err(err) = store::delete_terminal(&conn, *id) {
                    tracing::warn!("cannot forget terminal {id}: {err}");
                }
            }
        }
        for id in expired {
            inner.removals.remove(&id);
        }
        self.publish(&inner);
    }

    /// Re-reads Hyprland's windows and reconciles them with the saved
    /// terminals.
    async fn refresh(&self, inner: &mut Inner) -> Result<(), RpcError> {
        let clients = self.hypr.clients().await?;
        let before = inner.reconciled.clone();
        self.read_screens(inner).await?;
        if inner.screens.is_empty() {
            inner.active_workspace = self.hypr.active_workspace().await?;
        }
        inner.active_window = self
            .hypr
            .active_window()
            .await?
            .map(|c| hypr::normalize_address(&c.address));
        inner.connected = true;
        if store::is_numbered(&inner.active_workspace) {
            let ws = inner.active_workspace.clone();
            inner.home_recent.retain(|w| *w != ws);
            inner.home_recent.insert(0, ws);
            inner.home_recent.truncate(16);
        }

        let mut windows: BTreeMap<String, hypr::Client> = clients
            .into_iter()
            .filter(|c| c.mapped)
            .map(|c| (hypr::normalize_address(&c.address), c))
            .collect();

        self.adopt_windows(inner, &mut windows).await;

        let projects = store::list(&self.store.conn()).map_err(db_err)?;
        let mut rows = store::terminals(&self.store.conn()).map_err(db_err)?;
        let mut moves = Vec::new();

        let mut changed: Vec<TerminalRow> = Vec::new();

        // Terminals whose window is gone: forget them after the grace
        // period. Hyprland addresses are pointers and get reused, so a
        // different pid at the same address also means the window is gone.
        let pid_at = |map: &BTreeMap<String, hypr::Client>, a: &str| map.get(a).map(|c| c.pid);
        for row in rows.iter_mut() {
            let Some(address) = row.window_address.clone() else {
                continue;
            };
            let before = pid_at(&inner.windows, &address);
            if before.is_some() && before != pid_at(&windows, &address) {
                inner.removals.insert(row.id, Instant::now());
                row.window_address = None;
                changed.push(row.clone());
            }
        }

        let mut created: Vec<(i64, String)> = Vec::new();
        let mut detached: Vec<i64> = Vec::new();
        for (address, client) in &windows {
            if client.class != self.config.terminal.class {
                // An app or command a project opened with (first_open), as
                // it maps: put on its project even if the user switched
                // workspace meanwhile, and no longer pending (so the
                // project can open with it again once it is closed).
                // Only new windows: one already listed is the user's.
                if inner.listed && !inner.windows.contains_key(address) {
                    if let Some(i) = inner.launches.iter().position(|l| {
                        l.terminal_id.is_none() && self.proc.descends_from(client.pid, l.pid)
                    }) {
                        let launch = inner.launches.remove(i);
                        let on_it = projects
                            .iter()
                            .find(|p| p.id == launch.project_id)
                            .is_some_and(|p| p.owns(client.workspace.key()));
                        if !on_it {
                            moves.push(Dispatch::MoveWindowSilent {
                                address: address.clone(),
                                workspace: launch.workspace.clone(),
                            });
                        }
                    }
                }
                continue;
            }
            let ws = client.workspace.key();
            let mut project = project_for_workspace(&projects, ws);

            // A terminal strata launched: claim it for its project and put
            // it there even if the user switched workspace meanwhile.
            if let Some(i) = inner
                .launches
                .iter()
                .position(|l| self.proc.descends_from(client.pid, l.pid))
            {
                let launch = inner.launches.remove(i);
                if let Some(target) = projects.iter().find(|p| p.id == launch.project_id) {
                    if project.map(|p| p.id) != Some(target.id) {
                        moves.push(Dispatch::MoveWindowSilent {
                            address: address.clone(),
                            workspace: launch.workspace.clone(),
                        });
                    }
                    project = Some(target);
                }
                if let Some(row) = launch
                    .terminal_id
                    .and_then(|id| rows.iter_mut().find(|r| r.id == id))
                {
                    row.window_address = Some(address.clone());
                    row.project_id = launch.project_id;
                    changed.push(row.clone());
                    continue;
                }
            }

            let mut existing = rows
                .iter_mut()
                .find(|r| r.window_address.as_deref() == Some(address.as_str()));
            // A window this daemon has not seen before (first refresh after
            // a start) that matches a saved address but sits outside that
            // row's project is a reused address from an earlier session,
            // not the saved terminal: detach the row so it is restored.
            let seen = inner.windows.get(address).map(|c| c.pid) == Some(client.pid);
            if let Some(row) = existing.as_deref_mut() {
                if !seen && project.map(|p| p.id) != Some(row.project_id) {
                    row.window_address = None;
                    changed.push(row.clone());
                    existing = None;
                }
            }
            match (existing, project) {
                (Some(row), Some(project)) => {
                    if row.project_id != project.id {
                        row.project_id = project.id;
                        changed.push(row.clone());
                    }
                }
                (Some(row), None) => {
                    // Moved off every project's workspace: no longer the
                    // project's terminal.
                    detached.push(row.id);
                }
                (None, Some(project)) => created.push((project.id, address.clone())),
                (None, None) => {}
            }
        }
        // An agent window asked for has mapped: its project is no longer
        // waiting for it.
        if !inner.agent_window_asks.is_empty() {
            let mapped: Vec<i64> = windows
                .values()
                .filter_map(agent_window_workspace)
                .filter_map(|ws| projects.iter().find(|p| p.workspace == ws))
                .map(|p| p.id)
                .collect();
            inner.agent_window_asks.retain(|id, _| !mapped.contains(id));
        }
        if inner.listed {
            moves.extend(self.place_design_windows(&inner.windows, &windows, &projects));
            moves.extend(Self::place_agent_windows(
                &inner.windows,
                &windows,
                &projects,
                inner.active_window.as_deref(),
            ));
            let mut expected = std::mem::take(&mut inner.expected);
            moves.extend(Self::place_expected(
                &mut expected,
                &inner.windows,
                &windows,
                &projects,
                inner.active_window.as_deref(),
            ));
            inner.expected = expected;
        }
        inner.windows = windows;
        inner.listed = true;
        self.tell_idle_windows(&inner.windows);
        // Logged, not returned: an error here must not stop the terminal
        // rows below from being saved.
        match self.stray_scratches(inner).await {
            Ok(dispatches) => moves.extend(dispatches),
            Err(err) => tracing::debug!("cannot check the scratch terminal: {}", err.message),
        }

        // New terminals, then the live state of every live terminal.
        {
            let conn = self.store.conn();
            for id in detached {
                if let Err(err) = store::delete_terminal(&conn, id) {
                    tracing::warn!("cannot forget terminal {id}: {err}");
                }
                rows.retain(|r| r.id != id);
            }
            for (project_id, address) in created {
                let project_path = projects
                    .iter()
                    .find(|p| p.id == project_id)
                    .map(|p| p.path.clone())
                    .unwrap_or_default();
                match store::insert_terminal(
                    &conn,
                    project_id,
                    Some(&address),
                    &project_path,
                    None,
                    0,
                ) {
                    Ok(id) => rows.push(TerminalRow {
                        id,
                        project_id,
                        window_address: Some(address),
                        cwd: project_path,
                        command: None,
                        position: 0,
                    }),
                    Err(err) => tracing::warn!("cannot save terminal {address}: {err}"),
                }
            }
        }
        changed.extend(self.sample_terminals(inner, &projects, &mut rows).await);
        {
            let conn = self.store.conn();
            changed.sort_by_key(|r| r.id);
            changed.dedup_by_key(|r| r.id);
            for row in &changed {
                let current = rows.iter().find(|r| r.id == row.id).unwrap_or(row);
                if let Err(err) = store::update_terminal(&conn, current) {
                    tracing::warn!("cannot save terminal {}: {err}", row.id);
                }
            }
        }

        for dispatch in moves {
            self.hypr.dispatch(&dispatch).await?;
            if let Dispatch::MoveWindowSilent { address, workspace } = &dispatch {
                if let Some(client) = inner.windows.get_mut(address) {
                    client.workspace.address = Some(workspace.clone());
                    client.workspace.name = workspace.clone();
                }
            }
        }
        // Logged, not returned, as above: the windows are read either way.
        // On an error the next refresh tries again from the same `before`.
        match self.reconcile_monitors(inner, before, &projects).await {
            Ok(dispatched) => {
                if dispatched {
                    if let Err(err) = self.read_screens(inner).await {
                        tracing::debug!("cannot read the monitors: {}", err.message);
                    }
                }
                inner.reconciled = Some(inner.screens.clone());
                inner.removed_monitors.clear();
            }
            Err(err) => tracing::warn!("cannot place projects on monitors: {}", err.message),
        }
        let projects = store::list(&self.store.conn()).map_err(db_err)?;
        self.record_history(inner, &projects);
        inner.monitors_part = monitors::monitors_part(inner, &projects);
        inner.active_project = projects
            .iter()
            .find(|p| p.owns(&inner.active_workspace))
            .map(|p| p.id);
        self.publish(inner);
        Ok(())
    }

    /// Moves the windows of a project that became Home off its old
    /// workspace (and its old parking place) onto a numbered one, before
    /// they are matched to projects: left there they would be in no
    /// project, and their saved terminals would be started a second time.
    /// Done once; a window that cannot be moved stays where it is.
    async fn adopt_windows(&self, inner: &mut Inner, windows: &mut BTreeMap<String, hypr::Client>) {
        let Some(old) = inner.adopt_from.take() else {
            return;
        };
        let park = format!("special:strata-hidden-{old}");
        let target = if store::is_numbered(&inner.active_workspace) {
            inner.active_workspace.clone()
        } else {
            store::HOME_WORKSPACE.to_owned()
        };
        for (address, client) in windows.iter_mut() {
            let ws = client.workspace.key();
            if ws != old && ws != park {
                continue;
            }
            let dispatch = Dispatch::MoveWindowSilent {
                address: address.clone(),
                workspace: target.clone(),
            };
            match self.hypr.dispatch(&dispatch).await {
                Ok(()) => {
                    client.workspace.address = Some(target.clone());
                    client.workspace.name = target.clone();
                }
                Err(err) => tracing::warn!("cannot move {address} to Home: {err}"),
            }
        }
    }

    /// Design viewer windows that just mapped (in `windows`, not in
    /// `before`), moved to their agent's project: its workspace, or where
    /// its hidden windows wait while it is closed. A viewer window maps with
    /// the title `strata-design:<agent>` (`agents::design`); the agent's
    /// project comes from the `designs` part. Moved silently, once: the
    /// user may move it elsewhere afterwards, and focus never follows.
    fn place_design_windows(
        &self,
        before: &BTreeMap<String, hypr::Client>,
        windows: &BTreeMap<String, hypr::Client>,
        projects: &[ProjectRow],
    ) -> Vec<Dispatch> {
        let prefix = crate::agents::design::VIEWER_TITLE_PREFIX;
        let new: Vec<(&String, &hypr::Client, &str)> = windows
            .iter()
            .filter(|(address, _)| !before.contains_key(*address))
            .filter_map(|(address, client)| {
                let title = if client.initial_title.is_empty() {
                    &client.title
                } else {
                    &client.initial_title
                };
                Some((address, client, title.strip_prefix(prefix)?))
            })
            .collect();
        if new.is_empty() {
            return Vec::new();
        }
        let snapshot = self.hub.snapshot();
        let designs = snapshot.parts.get("designs");
        new.into_iter()
            .filter_map(|(address, client, agent)| {
                let project = designs?.get(agent)?.get("project")?.as_i64()?;
                let project = projects.iter().find(|p| p.id == project)?;
                let target = if project.is_open {
                    project.workspace.clone()
                } else {
                    project.park_workspace()
                };
                (client.workspace.key() != target).then(|| Dispatch::MoveWindowSilent {
                    address: address.clone(),
                    workspace: target,
                })
            })
            .collect()
    }

    /// Agent windows that just mapped (in `windows`, not in `before`), moved to
    /// their project: its workspace, or where its hidden windows wait while it is
    /// closed. A new window maps on the focused workspace, which is a special
    /// workspace (comms, research) while one is shown over the project; there
    /// the window would hide with it and never follow the project. Moved once,
    /// as design windows are, so the user may move it elsewhere afterwards. One
    /// that took focus as it mapped keeps it: focusing it again on the project's
    /// workspace hides the special workspace over it.
    fn place_agent_windows(
        before: &BTreeMap<String, hypr::Client>,
        windows: &BTreeMap<String, hypr::Client>,
        projects: &[ProjectRow],
        active_window: Option<&str>,
    ) -> Vec<Dispatch> {
        let mut dispatches = Vec::new();
        for (address, client) in windows {
            if before.contains_key(address) {
                continue;
            }
            let Some(workspace) = agent_window_workspace(client) else {
                continue;
            };
            let Some(project) = projects.iter().find(|p| p.workspace == workspace) else {
                continue;
            };
            let target = if project.is_open {
                project.workspace.clone()
            } else {
                project.park_workspace()
            };
            if client.workspace.key() == target {
                continue;
            }
            dispatches.push(Dispatch::MoveWindowSilent {
                address: address.clone(),
                workspace: target,
            });
            if project.is_open && active_window == Some(address.as_str()) {
                dispatches.push(Dispatch::FocusWindow {
                    address: address.clone(),
                });
            }
        }
        dispatches
    }

    /// Windows apps asked for (`expected`) that just mapped (in `windows`,
    /// not in `before`), moved to their project as agent windows are: once,
    /// silently. Each request places one window, the first to map; those
    /// past [`EXPECT_FOR`] are dropped.
    fn place_expected(
        expected: &mut Vec<Expected>,
        before: &BTreeMap<String, hypr::Client>,
        windows: &BTreeMap<String, hypr::Client>,
        projects: &[ProjectRow],
        active_window: Option<&str>,
    ) -> Vec<Dispatch> {
        let now = Instant::now();
        expected.retain(|e| e.until > now);
        if expected.is_empty() {
            return Vec::new();
        }
        let mut dispatches = Vec::new();
        for (address, client) in windows {
            if before.contains_key(address) {
                continue;
            }
            let Some(at) = expected
                .iter()
                .position(|e| e.spec.matches(client) && (e.owns)(client.pid))
            else {
                continue;
            };
            let e = expected.remove(at);
            let Some(project) = projects.iter().find(|p| p.id == e.project_id) else {
                continue;
            };
            dispatches.extend(Self::place_one(address, client, project, active_window));
        }
        dispatches
    }

    /// Moves `client` to `project`'s workspace, or where its windows wait
    /// while it is closed. A window that has focus keeps it.
    fn place_one(
        address: &str,
        client: &hypr::Client,
        project: &ProjectRow,
        active_window: Option<&str>,
    ) -> Vec<Dispatch> {
        let target = if project.is_open {
            project.workspace.clone()
        } else {
            project.park_workspace()
        };
        if client.workspace.key() == target {
            return Vec::new();
        }
        let mut out = vec![Dispatch::MoveWindowSilent {
            address: address.to_owned(),
            workspace: target,
        }];
        if project.is_open && active_window == Some(address) {
            out.push(Dispatch::FocusWindow {
                address: address.to_owned(),
            });
        }
        out
    }

    /// Projects1's `PlaceWindow`: moves the windows matching `spec` whose
    /// pid `owns` says is the app's to `project_id`, once and silently; with
    /// none mapped yet, waits [`EXPECT_FOR`] for the first. `tag` is the app,
    /// which may wait for [`EXPECT_MAX`] windows at once (`None` past that).
    pub async fn place_window(
        &self,
        tag: &str,
        project_id: i64,
        spec: WindowSpec,
        owns: Owns,
    ) -> Result<Option<Placed>, RpcError> {
        let project = store::get(&self.store.conn(), project_id)
            .map_err(db_err)?
            .ok_or_else(|| RpcError::invalid_params(format!("no project {project_id}")))?;
        if project.is_home() {
            return Err(RpcError::invalid_params(
                "Home has no workspace of its own: its windows stay where they open",
            ));
        }
        let mut inner = self.inner.lock().await;
        self.refresh(&mut inner).await?;
        let mine: Vec<(String, hypr::Client)> = inner
            .windows
            .iter()
            .filter(|(_, c)| spec.matches(c) && owns(c.pid))
            .map(|(a, c)| (a.clone(), c.clone()))
            .collect();
        if mine.is_empty() {
            let now = Instant::now();
            inner.expected.retain(|e| e.until > now);
            if inner.expected.iter().filter(|e| e.tag == tag).count() >= EXPECT_MAX {
                return Ok(None);
            }
            inner.expected.push(Expected {
                tag: tag.to_owned(),
                project_id,
                spec,
                owns,
                until: now + EXPECT_FOR,
            });
            return Ok(Some(Placed::Waiting));
        }
        let active = inner.active_window.clone();
        for (address, client) in &mine {
            for d in Self::place_one(address, client, &project, active.as_deref()) {
                self.hypr.dispatch(&d).await?;
            }
        }
        self.refresh(&mut inner).await?;
        Ok(Some(Placed::Placed))
    }

    /// The windows app `tag` waits for are no longer waited for.
    pub async fn forget_expected(&self, tag: &str) {
        self.inner.lock().await.expected.retain(|e| e.tag != tag);
    }

    /// The pid of the focused window, if any.
    pub async fn focused_pid(&self) -> Option<i64> {
        let mut inner = self.inner.lock().await;
        if let Err(err) = self.refresh(&mut inner).await {
            tracing::debug!("cannot read the focused window: {}", err.message);
        }
        let address = inner.active_window.clone()?;
        inner
            .windows
            .get(&address)
            .map(|c| c.pid)
            .filter(|p| *p > 0)
    }

    /// As [`Self::open_terminal`] in a project, without switching to it: the
    /// terminal maps on the project's workspace, or where its windows wait
    /// while it is closed (for Home, the numbered workspace in front).
    /// Hyprland starts it, with a rule that maps it there silently, so it
    /// never shows over what the user is doing or takes their keys first.
    pub async fn open_terminal_quietly(
        &self,
        project_id: i64,
        cwd: &Path,
        command: &[String],
    ) -> Result<(), RpcError> {
        let project = store::get(&self.store.conn(), project_id)
            .map_err(db_err)?
            .ok_or_else(|| RpcError::invalid_params(format!("no project {project_id}")))?;
        let argv = terminal::command_argv(&self.config.terminal, cwd, command);
        let inner = self.inner.lock().await;
        let target = if project.is_home() {
            monitors::focused_home_target(&inner)
        } else if project.is_open {
            project.workspace.clone()
        } else {
            project.park_workspace()
        };
        drop(inner);
        self.hypr
            .dispatch(&Dispatch::ExecSilent {
                argv,
                workspace: target,
            })
            .await?;
        Ok(())
    }

    /// Reads cwd, foreground program and column order of every live
    /// terminal on a project workspace. Returns the rows that changed.
    ///
    /// The `/proc` reads and the file checks behind a restored command's
    /// arguments are blocking, so they run on the blocking pool rather than
    /// on a runtime thread.
    async fn sample_terminals(
        &self,
        inner: &Inner,
        projects: &[ProjectRow],
        rows: &mut [TerminalRow],
    ) -> Vec<TerminalRow> {
        // (row index, position, pid) of live, visible terminals in
        // left-to-right order. Parked ones keep their last position.
        let mut jobs: Vec<(usize, i64, i64)> = Vec::new();
        for project in projects {
            let mut live: Vec<(&hypr::Client, usize)> = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| r.project_id == project.id)
                .filter_map(|(i, r)| {
                    let client = inner.windows.get(r.window_address.as_deref()?)?;
                    project.owns(client.workspace.key()).then_some((client, i))
                })
                .collect();
            live.sort_by_key(|(c, _)| (c.at[0], c.at[1]));
            for (position, (client, i)) in live.into_iter().enumerate() {
                jobs.push((i, position as i64, client.pid));
            }
        }
        let proc = self.proc.clone();
        let allow = self.config.terminal.restore_commands.clone();
        let snapshots = tokio::task::spawn_blocking(move || {
            jobs.into_iter()
                .map(|(i, position, pid)| (i, position, proc.terminal(pid, &allow)))
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_else(|err| {
            tracing::warn!("terminal sampling failed: {err}");
            Vec::new()
        });

        let mut changed = Vec::new();
        for (i, position, snap) in snapshots {
            let row = &mut rows[i];
            let mut next = row.clone();
            next.position = position;
            if let Some(snap) = snap {
                next.cwd = snap.cwd.to_string_lossy().into_owned();
                next.command = snap.command;
            }
            if next != *row {
                *row = next.clone();
                changed.push(next);
            }
        }
        changed
    }

    /// Opens (or focuses) the project containing `path`. (`project.open`
    /// goes through `open_path_with`.)
    #[cfg(test)]
    pub async fn open_path(&self, path: &Path) -> Result<OpenResult, RpcError> {
        self.open_path_with(path, true).await
    }

    /// The same; without `fresh`, a project with no terminals is not given
    /// one (see `open`).
    pub async fn open_path_with(&self, path: &Path, fresh: bool) -> Result<OpenResult, RpcError> {
        let root = project_root(path)?;
        // Fail before creating the project if Hyprland is not there.
        self.hypr.active_workspace().await?;
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "root".into());
        let project =
            store::upsert(&self.store.conn(), &root.to_string_lossy(), &name).map_err(db_err)?;
        self.open(project, None, fresh).await
    }

    pub async fn open_key(&self, key: &str) -> Result<OpenResult, RpcError> {
        self.open_key_with(key, true).await
    }

    /// The same; without `fresh`, a project with no terminals is not given
    /// one (see `open`).
    pub async fn open_key_with(&self, key: &str, fresh: bool) -> Result<OpenResult, RpcError> {
        let project = self.resolve(Some(key)).await?;
        self.open(project, None, fresh).await
    }

    /// Opens a terminal in `cwd` running `command` (kept open in a shell
    /// once it exits). With a `project` (an id), the project is opened
    /// first and the terminal is placed on its workspace like any of its
    /// own; without one, it opens wherever the compositor puts it.
    pub async fn open_terminal(
        &self,
        project: Option<i64>,
        cwd: &Path,
        command: &[String],
    ) -> Result<(), RpcError> {
        let launch = Launch {
            argv: terminal::command_argv(&self.config.terminal, cwd, command),
            cwd: cwd.to_owned(),
        };
        let row = match project {
            Some(id) => store::get(&self.store.conn(), id).map_err(db_err)?,
            None => None,
        };
        match row {
            Some(project) => self.open(project, Some(launch), true).await.map(|_| ()),
            None => self
                .spawner
                .spawn(&launch.argv, &launch.cwd)
                .map(|_| ())
                .map_err(|e| RpcError::internal(format!("cannot start a terminal: {e}"))),
        }
    }

    /// Opens (shows and focuses) `project`, restoring its terminals, and
    /// starts `extra` on its workspace too. A project with no terminals gets
    /// a fresh one at its root unless `extra` is its first, or `fresh` is
    /// false: the agent window opens its project so, to be its only window.
    /// Home never gets one (an empty desktop is fine). Home goes to the
    /// numbered workspace focused already, else to the one used last that
    /// has windows.
    async fn open(
        &self,
        project: ProjectRow,
        extra: Option<Launch>,
        fresh: bool,
    ) -> Result<OpenResult, RpcError> {
        // The path checks behind each restored command are blocking file
        // I/O, so they are done before the lock is taken, on the blocking
        // pool.
        let prepared = self.prepare_launches(&project).await?;
        let mut inner = self.inner.lock().await;
        self.refresh(&mut inner).await?;
        let target = if project.owns(&inner.active_workspace) {
            inner.active_workspace.clone()
        } else if project.is_home() {
            monitors::focused_home_target(&inner)
        } else {
            project.workspace.clone()
        };

        // Bring parked windows back before switching, so the workspace
        // never flashes empty.
        let park = project.park_workspace();
        let parked: Vec<String> = inner
            .windows
            .iter()
            .filter(|(_, c)| c.workspace.key() == park)
            .map(|(a, _)| a.clone())
            .collect();
        for address in &parked {
            self.hypr
                .dispatch(&Dispatch::MoveWindowSilent {
                    address: address.clone(),
                    workspace: target.clone(),
                })
                .await?;
        }
        // A closed project opens on the focused monitor, which becomes its
        // own; an open one is shown on the monitor it is on.
        self.place_opened(&mut inner, &project, !project.is_open)
            .await?;
        // Focusing the workspace that is already focused would, with
        // `binds:workspace_back_and_forth`, switch *away* from it. (For
        // Home, any numbered workspace already focused is Home's.)
        if !project.owns(&inner.active_workspace) {
            self.hypr
                .dispatch(&Dispatch::FocusWorkspace {
                    workspace: target.clone(),
                })
                .await?;
        }

        // Restore saved terminals that have no window and none on the way.
        let rows = store::terminals(&self.store.conn()).map_err(db_err)?;
        let rows: Vec<&TerminalRow> = rows.iter().filter(|r| r.project_id == project.id).collect();
        let detached: Vec<&TerminalRow> = rows
            .iter()
            .copied()
            .filter(|r| {
                !r.window_address
                    .as_ref()
                    .is_some_and(|a| inner.windows.contains_key(a))
                    && !inner.removals.contains_key(&r.id)
                    && !inner.launches.iter().any(|l| l.terminal_id == Some(r.id))
            })
            .collect();
        let on_workspace = inner
            .windows
            .values()
            .any(|c| project.owns(c.workspace.key()));

        let mut launched = 0;
        // (Opening twice before the first window maps must not start a
        // second one.)
        let launching = extra.is_some()
            || inner.launches.iter().any(|l| l.project_id == project.id)
            || inner.agent_window_asks.contains_key(&project.id);
        let mut agents = false;
        if fresh
            && rows.is_empty()
            && !on_workspace
            && parked.is_empty()
            && !launching
            && !project.is_home()
        {
            // A project with nothing in it starts what it is set to open
            // with: by default its agent window (#365).
            // One that fails to start is logged and skipped: the rest, and
            // the project itself, still open.
            for launch in &prepared.first {
                match self.launch(&mut inner, &project, &target, None, launch) {
                    Ok(()) => launched += 1,
                    Err(err) => tracing::warn!("project {}: {}", project.name, err.message),
                }
            }
            if prepared.first_agents {
                inner.agent_window_asks.insert(project.id, Instant::now());
                agents = true;
            }
        }
        for row in detached {
            // A row saved after the snapshot was prepared has no launch
            // yet; it is restored by the next open.
            let Some(launch) = prepared.saved.get(&row.id) else {
                continue;
            };
            self.launch(&mut inner, &project, &target, Some(row.id), launch)?;
            launched += 1;
        }

        // Home is never "open": it shows while it has windows.
        if !project.is_home() {
            store::set_open(&self.store.conn(), project.id, true).map_err(db_err)?;
        }
        // Reflect the moves and focus without waiting for the events.
        self.refresh(&mut inner).await?;
        if agents {
            // After the refresh, which publishes the project (a new one
            // included), so the shell knows it when it hears this. The
            // shell opens the project again without a terminal, and maps
            // the window on its workspace.
            self.hub.emit(
                "agent.window.open",
                json!({"project": project.id, "agent": null}),
            );
        }
        let info = self
            .infos(&inner)?
            .into_iter()
            .find(|p| p.id == project.id)
            .ok_or_else(|| RpcError::internal("project vanished"))?;
        // Last, so that an error means it never started: a hand-off whose
        // terminal fails is undone, and no terminal may resume the session.
        if let Some(extra) = &extra {
            self.launch(&mut inner, &project, &target, None, extra)?;
            launched += 1;
        }
        Ok(OpenResult {
            project: info,
            shown: parked.len(),
            launched,
            agents,
            hidden: None,
        })
    }

    /// The launches `open` may need, for the project's saved terminals and
    /// for what it opens with when it has nothing in it, with their
    /// arguments already sanitised.
    async fn prepare_launches(&self, project: &ProjectRow) -> Result<Prepared, RpcError> {
        let rows: Vec<TerminalRow> = store::terminals(&self.store.conn())
            .map_err(db_err)?
            .into_iter()
            .filter(|r| r.project_id == project.id)
            .collect();
        let config = self.config.terminal.clone();
        let root = PathBuf::from(&project.path);
        let openers = project
            .first_open
            .clone()
            .unwrap_or_else(|| self.config.projects.first_open.clone());
        tokio::task::spawn_blocking(move || {
            let saved = rows
                .iter()
                .map(|row| {
                    let cwd = Path::new(&row.cwd);
                    let cwd = if cwd.is_dir() { cwd } else { root.as_path() };
                    let argv = terminal::launch_argv(&config, cwd, row.command.as_deref());
                    (
                        row.id,
                        Launch {
                            cwd: cwd.to_owned(),
                            argv,
                        },
                    )
                })
                .collect();
            let mut first = Vec::new();
            let mut first_agents = false;
            for opener in &openers {
                match opener {
                    Opener::Named(OpenerName::Agents) => first_agents = true,
                    Opener::Named(OpenerName::Terminal) => first.push(Launch {
                        argv: terminal::launch_argv(&config, &root, None),
                        cwd: root.clone(),
                    }),
                    Opener::App(a) => match first_open::app_launch(&config, &a.app) {
                        Ok(argv) => first.push(Launch {
                            argv,
                            cwd: root.clone(),
                        }),
                        Err(err) => tracing::warn!("cannot open {opener}: {err}"),
                    },
                    Opener::Command(c) => {
                        let Some(program) = c.command.first() else {
                            continue;
                        };
                        match crate::palette::launch::command(
                            &config,
                            &c.command,
                            crate::palette::launch::fallback_id(program),
                            false,
                            &crate::palette::random_suffix(),
                        ) {
                            Ok(argv) => first.push(Launch {
                                argv,
                                cwd: root.clone(),
                            }),
                            Err(err) => tracing::warn!("cannot open {opener}: {err}"),
                        }
                    }
                }
            }
            Prepared {
                saved,
                first,
                first_agents,
            }
        })
        .await
        .map_err(|e| RpcError::internal(format!("cannot prepare terminals: {e}")))
    }

    fn launch(
        &self,
        inner: &mut Inner,
        project: &ProjectRow,
        workspace: &str,
        terminal_id: Option<i64>,
        launch: &Launch,
    ) -> Result<(), RpcError> {
        let Launch { argv, cwd } = launch;
        let pid = self
            .spawner
            .spawn(argv, cwd)
            .map_err(|e| RpcError::internal(format!("cannot start {}: {e}", argv.join(" "))))?;
        inner.launches.push(PendingLaunch {
            pid,
            project_id: project.id,
            terminal_id,
            workspace: workspace.to_owned(),
            started: Instant::now(),
        });
        Ok(())
    }

    /// Hides a project's windows. `key` is a project id, path, workspace or
    /// name; without one, the project on the focused workspace.
    pub async fn close(&self, key: Option<&str>) -> Result<ProjectInfo, RpcError> {
        let project = self.resolve(key).await?;
        if project.is_home() {
            return Err(RpcError::invalid_params("Home cannot be closed"));
        }
        let mut inner = self.inner.lock().await;
        self.refresh(&mut inner).await?;

        self.hide_panel_of(&mut inner, &project.workspace);
        let park = project.park_workspace();
        let visible: Vec<(String, bool)> = inner
            .windows
            .iter()
            .filter(|(_, c)| c.workspace.key() == project.workspace)
            .map(|(a, c)| (a.clone(), scratch::is_scratch(&self.config, c)))
            .collect();
        for (address, is_scratch) in visible {
            // A scratch shown over the project goes back into hiding with
            // the other scratches, not with the project's windows: reopening
            // the project must not bring it back in front.
            let workspace = if is_scratch {
                scratch::SCRATCH_WORKSPACE.to_owned()
            } else {
                park.clone()
            };
            self.hypr
                .dispatch(&Dispatch::MoveWindowSilent { address, workspace })
                .await?;
        }
        store::set_open(&self.store.conn(), project.id, false).map_err(db_err)?;

        // Leaving a monitor on an empty workspace is pointless: each one
        // that showed it goes to the project it showed before, else the
        // most recently opened project still open on it, else Home there.
        // Focus stays on the monitor that had it.
        self.replace_closed(&mut inner, &project).await?;

        self.refresh(&mut inner).await?;
        self.infos(&inner)?
            .into_iter()
            .find(|p| p.id == project.id)
            .ok_or_else(|| RpcError::internal("project vanished"))
    }

    async fn resolve(&self, key: Option<&str>) -> Result<ProjectRow, RpcError> {
        let conn_result = match key {
            Some(key) => {
                let conn = self.store.conn();
                let by_id = key
                    .parse::<i64>()
                    .ok()
                    .map(|id| store::get(&conn, id))
                    .transpose()
                    .map_err(db_err)?
                    .flatten();
                match by_id {
                    Some(p) => Some(p),
                    None => store::find(&conn, key).map_err(db_err)?,
                }
            }
            None => {
                let active = {
                    let mut inner = self.inner.lock().await;
                    self.refresh(&mut inner).await?;
                    inner.active_workspace.clone()
                };
                let projects = store::list(&self.store.conn()).map_err(db_err)?;
                projects.into_iter().find(|p| p.owns(&active))
            }
        };
        conn_result.ok_or_else(|| match key {
            Some(key) => RpcError::not_found(format!("no project {key}")),
            None => RpcError::not_found("the focused workspace is not a project's"),
        })
    }

    /// `project.defaultMode`: sets (or, with `None` or `none`, clears) the
    /// permission mode new hosted sessions in the project start in when none
    /// is picked for them (#175). Any of Claude Code's modes but
    /// `bypassPermissions`, which stays a per-agent, confirmed choice.
    /// Sessions that exist already keep their own mode.
    pub async fn set_default_mode(
        &self,
        key: &str,
        mode: Option<&str>,
    ) -> Result<ProjectInfo, RpcError> {
        let mode = crate::agents::model::check_default_mode(mode)?;
        let project = self.resolve(Some(key)).await?;
        store::set_default_mode(&self.store.conn(), project.id, mode).map_err(db_err)?;
        tracing::info!(
            "project {} starts new sessions in {}",
            project.name,
            mode.unwrap_or("Claude Code's default mode")
        );
        let inner = self.inner.lock().await;
        self.publish(&inner);
        self.infos(&inner)?
            .into_iter()
            .find(|p| p.id == project.id)
            .ok_or_else(|| RpcError::internal("project vanished"))
    }

    /// `project.defaultModel`: sets (or, with `None`, `default` or `none`,
    /// clears) the model new hosted sessions in the project start on when
    /// none is picked for them (#257): an alias or a full id, as
    /// `agent.model` takes it. Sessions that exist already keep their own.
    pub async fn set_default_model(
        &self,
        key: &str,
        model: Option<&str>,
    ) -> Result<ProjectInfo, RpcError> {
        let model = crate::agents::model::check_default_model(model)?;
        let project = self.resolve(Some(key)).await?;
        store::set_default_model(&self.store.conn(), project.id, model.as_deref())
            .map_err(db_err)?;
        tracing::info!(
            "project {} starts new sessions on {}",
            project.name,
            model.as_deref().unwrap_or("Claude Code's default model")
        );
        let inner = self.inner.lock().await;
        self.publish(&inner);
        self.infos(&inner)?
            .into_iter()
            .find(|p| p.id == project.id)
            .ok_or_else(|| RpcError::internal("project vanished"))
    }

    /// `project.rename`: gives a project a new display name (#256), cleaned
    /// as a session title is. Only the name changes: the workspace, and so
    /// the windows, terminals and agents on it, stay as they are. Home is
    /// always "Home"; a name another project has is refused, as is one
    /// that is a number (both are how projects are looked up).
    pub async fn rename(&self, key: &str, name: &str) -> Result<ProjectInfo, RpcError> {
        let project = self.resolve(Some(key)).await?;
        if project.is_home() {
            return Err(RpcError::invalid_params("Home cannot be renamed"));
        }
        let name = crate::agents::title::clean(name)
            .ok_or_else(|| RpcError::invalid_params("the name is empty"))?;
        if name.parse::<i64>().is_ok() {
            return Err(RpcError::invalid_params(
                "a project's name cannot be a number (it would read as an id)",
            ));
        }
        {
            let conn = self.store.conn();
            let taken = store::list(&conn).map_err(db_err)?.into_iter().any(|p| {
                p.id != project.id && (p.name == name || p.workspace == name || p.path == name)
            });
            if taken {
                return Err(RpcError::invalid_params(format!(
                    "another project is already called {name}"
                )));
            }
            store::rename(&conn, project.id, &name).map_err(db_err)?;
        }
        tracing::info!("project {} renamed to {name}", project.name);
        let inner = self.inner.lock().await;
        self.publish(&inner);
        self.infos(&inner)?
            .into_iter()
            .find(|p| p.id == project.id)
            .ok_or_else(|| RpcError::internal("project vanished"))
    }

    /// `project.forget`: deletes a project strata no longer needs (#256),
    /// such as one whose repository moved or is gone, with everything kept
    /// for it (see [`store::forget`]). Nothing on disk is touched. Only a
    /// project with nothing left running is forgotten: Home is refused, as
    /// is a project that is open, has windows (parked ones included), a
    /// scratch terminal, or agents. Returns the project as it was.
    pub async fn forget(&self, key: &str) -> Result<ProjectInfo, RpcError> {
        let project = self.resolve(Some(key)).await?;
        if project.is_home() {
            return Err(RpcError::invalid_params("Home cannot be forgotten"));
        }
        let mut inner = self.inner.lock().await;
        self.refresh(&mut inner).await?;
        let info = self
            .infos(&inner)?
            .into_iter()
            .find(|p| p.id == project.id)
            .ok_or_else(|| RpcError::internal("project vanished"))?;
        if info.open {
            return Err(RpcError::invalid_params(format!(
                "{} is open: close it first",
                info.name
            )));
        }
        if info.windows > 0 {
            return Err(RpcError::invalid_params(format!(
                "{} still has {} hidden window(s): open it and close them first",
                info.name, info.windows
            )));
        }
        // With the panel, the scratch is its tmux session. A scratch window
        // left from before the backend changed cannot be shown any more,
        // so it does not hold the project.
        let has_scratch = if self.panel() {
            self.panel_has_scratch(&project.workspace).await?
        } else {
            self.has_scratch(&inner, &project.workspace)
        };
        if has_scratch {
            return Err(RpcError::invalid_params(format!(
                "{} still has its scratch terminal: open it and exit the scratch first",
                info.name
            )));
        }
        let agents = self.agents_in(project.id);
        if agents > 0 {
            return Err(RpcError::invalid_params(format!(
                "{} still has {agents} agent session(s): close them first",
                info.name
            )));
        }
        let terminals: Vec<i64> = {
            let conn = self.store.conn();
            let ids = store::terminals(&conn)
                .map_err(db_err)?
                .into_iter()
                .filter(|r| r.project_id == project.id)
                .map(|r| r.id)
                .collect();
            store::forget(&conn, project.id).map_err(db_err)?;
            ids
        };
        // Nothing kept in memory may name it, or its workspace, which the
        // next project of that name takes.
        inner.launches.retain(|l| l.project_id != project.id);
        inner.agent_window_asks.remove(&project.id);
        for id in terminals {
            inner.removals.remove(&id);
        }
        for list in inner.history.values_mut() {
            list.retain(|&id| id != project.id);
        }
        inner
            .shown_at_removal
            .retain(|_, ws| *ws != project.workspace);
        if inner.active_project == Some(project.id) {
            inner.active_project = None;
        }
        tracing::info!("project {} ({}) forgotten", info.name, info.path);
        self.publish(&inner);
        Ok(info)
    }

    /// How many agents the `agents` part lists in project `id`, ended
    /// ones included (their tabs are still the project's).
    fn agents_in(&self, id: i64) -> usize {
        self.hub
            .snapshot()
            .parts
            .get("agents")
            .and_then(|v| v.as_array())
            .map_or(0, |agents| {
                agents
                    .iter()
                    .filter(|a| a["projectId"].as_i64() == Some(id))
                    .count()
            })
    }

    /// `project.approve`: sets (or, with `None`, clears, so the daemon's
    /// default applies) whether a design's Approve asks for a pull request,
    /// and for code review, after implementing (#386, agents::approve).
    /// Both are set at once. Home has no agents, so it takes no setting.
    pub async fn set_approve(
        &self,
        key: &str,
        pull_request: Option<bool>,
        code_review: Option<bool>,
    ) -> Result<ProjectInfo, RpcError> {
        let project = self.resolve(Some(key)).await?;
        if project.is_home() {
            return Err(RpcError::invalid_params(
                "Home has no agents to approve designs of",
            ));
        }
        store::set_approve(&self.store.conn(), project.id, pull_request, code_review)
            .map_err(db_err)?;
        let said = |v: Option<bool>| match v {
            Some(true) => "on",
            Some(false) => "off",
            None => "the default",
        };
        tracing::info!(
            "project {}: Approve asks for a pull request: {}, code review: {}",
            project.name,
            said(pull_request),
            said(code_review)
        );
        let inner = self.inner.lock().await;
        self.publish(&inner);
        self.infos(&inner)?
            .into_iter()
            .find(|p| p.id == project.id)
            .ok_or_else(|| RpcError::internal("project vanished"))
    }

    /// `project.firstOpen`: sets (or, with `None`, clears, so the daemon's
    /// default applies) what the project opens with when it opens with
    /// nothing in it (#365, see [`first_open`]). Home opens with nothing,
    /// so it takes no setting.
    pub async fn set_first_open(
        &self,
        key: &str,
        first_open: Option<Vec<Opener>>,
    ) -> Result<ProjectInfo, RpcError> {
        if let Some(list) = &first_open {
            first_open::check_project(list).map_err(RpcError::invalid_params)?;
        }
        let project = self.resolve(Some(key)).await?;
        if project.is_home() {
            return Err(RpcError::invalid_params("Home opens with nothing"));
        }
        store::set_first_open(&self.store.conn(), project.id, first_open.as_deref())
            .map_err(db_err)?;
        let list = first_open
            .as_ref()
            .unwrap_or(&self.config.projects.first_open);
        let what = if list.is_empty() {
            "nothing".to_owned()
        } else {
            list.iter()
                .map(|o| o.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        tracing::info!("project {} opens with {what} when empty", project.name);
        let inner = self.inner.lock().await;
        self.publish(&inner);
        self.infos(&inner)?
            .into_iter()
            .find(|p| p.id == project.id)
            .ok_or_else(|| RpcError::internal("project vanished"))
    }

    pub async fn list(&self) -> Result<Vec<ProjectInfo>, RpcError> {
        let inner = self.inner.lock().await;
        self.infos(&inner)
    }

    pub async fn windows(&self) -> Result<Vec<WindowInfo>, RpcError> {
        let projects = store::list(&self.store.conn()).map_err(db_err)?;
        let inner = self.inner.lock().await;
        Ok(window_infos(&self.config, &inner, &projects, false))
    }

    /// Every window, scratch terminals included (each with its own
    /// project): for matching a process to its project.
    pub async fn all_windows(&self) -> Result<Vec<WindowInfo>, RpcError> {
        let projects = store::list(&self.store.conn()).map_err(db_err)?;
        let inner = self.inner.lock().await;
        Ok(window_infos(&self.config, &inner, &projects, true))
    }

    /// Focuses a window, first opening its project if it is parked.
    pub async fn focus_window(&self, address: &str) -> Result<(), RpcError> {
        let address = hypr::normalize_address(address);
        let parked_project = {
            let mut inner = self.inner.lock().await;
            self.refresh(&mut inner).await?;
            let client = inner
                .windows
                .get(&address)
                .ok_or_else(|| RpcError::not_found(format!("no window {address}")))?;
            if scratch::is_scratch(&self.config, client) {
                drop(inner);
                return self.focus_scratch(&address).await;
            }
            let projects = store::list(&self.store.conn()).map_err(db_err)?;
            projects
                .into_iter()
                .find(|p| client.workspace.key() == p.park_workspace())
        };
        if let Some(project) = parked_project {
            self.open(project, None, true).await?;
        }
        self.hypr
            .dispatch(&Dispatch::FocusWindow { address })
            .await?;
        Ok(())
    }

    fn infos(&self, inner: &Inner) -> Result<Vec<ProjectInfo>, RpcError> {
        let conn = self.store.conn();
        let projects = store::list(&conn).map_err(db_err)?;
        let rows = store::terminals(&conn).map_err(db_err)?;
        Ok(project_infos(&self.config, inner, &projects, &rows))
    }

    /// Publishes only the `hyprland` part, from memory: no database or
    /// compositor round trip, so it is cheap enough for every title change.
    fn publish_hyprland(&self, inner: &Inner) {
        self.set_hyprland_part(inner, inner.active_project);
    }

    fn set_hyprland_part(&self, inner: &Inner, active_project: Option<i64>) {
        let active_window = inner
            .active_window
            .as_ref()
            .and_then(|a| inner.windows.get(a))
            .map(|c| {
                json!({
                    "address": hypr::normalize_address(&c.address),
                    "class": c.class,
                    "title": c.title,
                })
            });
        self.hub.set(
            "hyprland",
            json!({
                "connected": inner.connected,
                "activeWorkspace": inner.active_workspace,
                "activeWindow": active_window,
                "activeProject": active_project,
                "monitors": inner.monitors_part,
            }),
        );
    }

    fn publish(&self, inner: &Inner) {
        let conn = self.store.conn();
        let (projects, rows) = match (store::list(&conn), store::terminals(&conn)) {
            (Ok(p), Ok(r)) => (p, r),
            (Err(err), _) | (_, Err(err)) => {
                tracing::warn!("cannot read projects: {err}");
                return;
            }
        };
        drop(conn);
        let infos = project_infos(&self.config, inner, &projects, &rows);
        let active = projects.iter().find(|p| p.owns(&inner.active_workspace));
        let active_project = active.map(|p| p.id);
        self.time.focus(
            inner.connected.then(|| time::Target {
                project: active_project,
                name: active.map(|p| p.name.clone()),
            }),
            time::now_ms(),
        );
        self.set_hyprland_part(inner, active_project);
        self.hub
            .set("projects", serde_json::to_value(infos).unwrap_or_default());
        self.hub.set("scratch", self.scratch_part(inner, &projects));
    }
}

fn project_for_workspace<'a>(projects: &'a [ProjectRow], ws: &str) -> Option<&'a ProjectRow> {
    projects
        .iter()
        .find(|p| p.owns(ws) || p.park_workspace() == ws)
}

fn project_infos(
    config: &Config,
    inner: &Inner,
    projects: &[ProjectRow],
    rows: &[TerminalRow],
) -> Vec<ProjectInfo> {
    projects
        .iter()
        .map(|p| {
            let park = p.park_workspace();
            let windows = inner
                .windows
                .values()
                .filter(|c| {
                    let ws = c.workspace.key();
                    (p.owns(ws) || ws == park) && !scratch::is_scratch(config, c)
                })
                .count();
            ProjectInfo {
                id: p.id,
                name: p.name.clone(),
                path: p.path.clone(),
                workspace: p.workspace.clone(),
                // Home is never closed; it shows while it has windows.
                open: if p.is_home() { windows > 0 } else { p.is_open },
                active: p.owns(&inner.active_workspace),
                monitor: monitors::shown_on(inner, p),
                windows,
                terminals: rows
                    .iter()
                    .filter(|r| r.project_id == p.id && !inner.removals.contains_key(&r.id))
                    .count(),
                last_opened_at: p.last_opened_at,
                color: p.color,
                default_permission_mode: p.default_permission_mode.clone(),
                default_model: p.default_model.clone(),
                first_open: p.first_open.clone(),
                approve_pull_request: p.approve_pull_request,
                approve_code_review: p.approve_code_review,
                home: p.is_home(),
            }
        })
        .collect()
}

/// The windows; the scratch terminals only with `scratch` (the public list
/// leaves them out: they are reached by their key). A scratch's project is
/// the one it belongs to, wherever it is shown or hidden.
fn window_infos(
    config: &Config,
    inner: &Inner,
    projects: &[ProjectRow],
    scratch: bool,
) -> Vec<WindowInfo> {
    inner
        .windows
        .iter()
        .filter_map(|(address, c)| {
            let project = match scratch::scratch_key(config, c) {
                Some(_) if !scratch => return None,
                Some(key) => projects
                    .iter()
                    .find(|p| !key.is_empty() && p.workspace == key),
                None => project_for_workspace(projects, c.workspace.key()),
            };
            Some(WindowInfo {
                address: address.clone(),
                class: c.class.clone(),
                title: c.title.clone(),
                workspace: c.workspace.key().to_owned(),
                pid: c.pid,
                project: project.map(|p| p.id),
            })
        })
        .collect()
}

/// The repository root containing `path` (the nearest ancestor with a
/// `.git`), or the directory itself when it is not in a repository.
pub fn project_root(path: &Path) -> Result<PathBuf, RpcError> {
    let path = path
        .canonicalize()
        .map_err(|e| RpcError::invalid_params(format!("{}: {e}", path.display())))?;
    if !path.is_dir() {
        return Err(RpcError::invalid_params(format!(
            "{} is not a directory",
            path.display()
        )));
    }
    Ok(path
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(&path)
        .to_owned())
}

#[cfg(test)]
mod tests;
