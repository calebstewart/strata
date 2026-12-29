//! Notifications: the attention router, history, focus mode and toasts.
//!
//! Everything that wants the user's attention goes through one router,
//! [`Notifications::notify`]: desktop notifications from the D-Bus server
//! ([`dbus`]) and from the portal (`portal::notification`, #295), and later agents (#9) and strata's own system events, which
//! call it directly. The router decides, from urgency, focus mode, the app's
//! rule and whether the screen is locked, whether a notification interrupts
//! (a toast) or only lands in the history ([`route`]):
//!
//! | Input                                   | Result                          |
//! |-----------------------------------------|---------------------------------|
//! | app muted                               | history, read                   |
//! | screen locked                           | history, unread (low: read)     |
//! | screen shared (a screencast runs)        | history, unread (low: read)     |
//! | app set to no toasts, or sent as `tray` | history, unread (low: read)     |
//! | low urgency                             | history, read                   |
//! | critical                                | sticky toast                    |
//! | normal, current project in focus mode   | history, unread (`through_focus`: toast) |
//! | normal                                  | toast (4 s by default), unread  |
//! | agent, focus mode, other project        | history, unread                 |
//! | agent otherwise                         | toast, as its urgency says      |
//!
//! **Focus mode** is per project, on until turned off or for a while
//! ([`Notifications::set_focus`] with `minutes`): a timed one turns itself
//! off when the wall clock reaches its end, also across a suspend or a
//! restart.
//!
//! **App rules** ([`Rule`]) apply to desktop notifications (source `app`)
//! only, critical ones included, matched by `app` or by `desktop_entry` (a
//! portal app's id) case-insensitively: `mute`
//! keeps an app's notifications in the history, already read; `noToasts`
//! keeps them there unread; `silent` routes them as usual, without a sound.
//! They come from the daemon config (`notifications.mute`,
//! `notifications.noToasts`, `notifications.silent`: the home-manager
//! module's options), which no RPC changes, and from `notifications.rule`
//! (the centre's `m`, `strata notifications rule`), kept in the database.
//! A config rule wins over a stored one for the same app.
//!
//! "Unread" is what lights the status line's cyan segment;
//! `notifications.markRead` (closing the notification centre, which showed
//! the history), invoking an action on a resident notification, or
//! [`Notifications::retire`] clears it. (Anything else that clears it takes
//! the notification out of the history altogether.)
//!
//! A notification stays *open* (its actions can be invoked, from a toast or
//! from the history) until it is dismissed, an action is invoked, its sender
//! closes it, or it is among the oldest when more than [`OPEN_MAX`] are open.
//! Only then does the sender get `NotificationClosed`. A toast expiring only
//! hides the toast: the notification moves to the history, still open.
//!
//! **The history** holds what still wants the user: a notification leaves it
//! when the user dismisses it, invokes an action (unless it is resident) or
//! replies, and when its sender closes it (it no longer applies, say the
//! message was read in the app). What timed out, or was pushed out by
//! [`OPEN_MAX`], stays until the user deals with it, and so does a notice
//! strata itself closes with [`Notifications::retire`] because it is still
//! worth reading afterwards. Nothing is removed when a sender leaves the bus:
//! `notify-send` and scripts exit right after sending.
//!
//! The UI learns about toasts from two events on the state stream,
//! `notifications.toast` and `notifications.closed`, and draws the history
//! from the `notifications` part (docs/protocol.md). The part also lists the
//! toasts on screen (`toasts`), so a UI that missed events can rebuild them.
//!
//! **Bodies and images** are untrusted. A D-Bus body may carry markup: the
//! router publishes it as plain text (`body`) and as a sanitised subset
//! (`bodyMarkup`, see [`markup`]), never as sent. Images and icons are
//! reduced to URLs and names the shell may load ([`image`]). While the
//! pointer is on a toast its timeout stands still ([`Notifications::hold`]).
//!
//! **While locked** nothing toasts. On unlock the router shows one summary
//! toast ("3 notifications, 1 agent waiting") for what arrived meanwhile and
//! is still unread, instead of replaying the suppressed toasts.
//!
//! **While the screen is shared** (a screencast runs) nothing toasts either,
//! so nothing private reaches the share: every notification goes to the
//! history, unread, and a toast up when sharing starts is hidden. It is a
//! rule of its own beside the lock and focus mode, and there is no summary
//! when sharing stops. When unsure whether a share still runs (the event
//! socket reconnected), the router keeps counting it as shared.
//!
//! **Sounds** ([`sound`]) go with toasts: one plays when a notification
//! would newly toast, behind the lock screen too, unless the app, its rule
//! or the list of apps that play their own say otherwise.
//!
//! **Activating** a notification (clicking it: the `default` action) tells
//! its sender, and may make strata act itself: an [`Activator`] (the comms
//! space, see `attention::comms`) claims notifications it can do something
//! with. Those are clickable even when the sender offers no `default`.

pub mod activation;
pub mod dbus;
pub mod image;
pub mod level;
pub mod rpc;
pub mod sound;
pub mod store;
#[cfg(test)]
pub(crate) mod tests;
pub mod volume;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
pub use strata_base::markup;
use strata_ipc::RpcError;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::project::AGENT_WINDOW_TITLE_PREFIX;
use crate::state::StateHub;
use crate::store::Store;
use store::HistoryRow;

type Names = std::collections::HashMap<String, String>;

/// What [`Notifications::clear`] empties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clear<'a> {
    All,
    /// Those sent as this `app`.
    App(&'a str),
    /// Those in this centre group ([`group_key`]).
    Group(&'a str),
}

/// How long a normal toast stays up when the sender leaves it to us.
pub const TOAST_MS: u32 = 4000;
/// History rows kept in the database.
const HISTORY_KEEP: usize = 500;
/// History rows published in the `notifications` part (the overlay's newest
/// line, rebuilding toasts; the notification centre lists the rest with
/// `notifications.list`).
const HISTORY_PUBLISHED: usize = 50;
/// Notifications kept open (actions invocable) at once. Apps rarely keep
/// more than a few alive; this bounds what a chatty one can make us hold.
pub const OPEN_MAX: usize = 64;

/// Size bounds on what a sender can make us store, publish and draw. Any
/// session-bus client can call `Notify`, and the session bus allows messages
/// of up to a gigabyte; anything longer is cut off (at a character boundary)
/// before it reaches the history or the UI.
const APP_MAX: usize = 256;
const SUMMARY_MAX: usize = 1024;
const BODY_MAX: usize = 16 * 1024;
/// Action keys and labels, the desktop entry, the icon name and the reply
/// placeholder.
const FIELD_MAX: usize = 512;
const ACTIONS_MAX: usize = 16;
/// The sanitised body markup: escaping can make it longer than the body.
const BODY_MARKUP_MAX: usize = 2 * BODY_MAX;
/// A file image's URL (a `data:` image is bounded by its size instead).
const IMAGE_URL_MAX: usize = 4096;

/// How long a toast the user points at may stay up: if the shell never says
/// the pointer left (it went away meanwhile), the toast still goes.
const HOLD_MAX: Duration = Duration::from_secs(300);
/// A held toast gets at least this long once the pointer leaves, so it does
/// not vanish the moment the pointer is off it.
const RESUME_MIN: Duration = Duration::from_millis(1500);

fn truncate(s: &mut String, max: usize) {
    if s.len() > max {
        let end = s.floor_char_boundary(max);
        s.truncate(end);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    Low,
    #[default]
    Normal,
    Critical,
}

impl Urgency {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::Critical => "critical",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "low" => Some(Self::Low),
            "normal" => Some(Self::Normal),
            "critical" => Some(Self::Critical),
            _ => None,
        }
    }

    /// The freedesktop `urgency` hint: 0 low, 1 normal, 2 critical.
    pub fn from_level(level: i64) -> Self {
        match level {
            ..=0 => Self::Low,
            1 => Self::Normal,
            _ => Self::Critical,
        }
    }
}

/// Where a notification came from. Agents are routed differently in focus
/// mode (they still interrupt in their own project).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// A desktop notification over D-Bus.
    #[default]
    App,
    /// A coding agent that needs the user (#9).
    Agent,
    /// strata itself.
    System,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Agent => "agent",
            Self::System => "system",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "app" => Some(Self::App),
            "agent" => Some(Self::Agent),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

/// What an app's notifications do, whatever their urgency (see the module
/// docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rule {
    /// The history only, already read.
    Mute,
    /// The history, unread; never a toast.
    NoToasts,
    /// Routed as usual, but strata plays no sound ([`sound`]).
    Silent,
}

impl Rule {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mute => "mute",
            Self::NoToasts => "noToasts",
            Self::Silent => "silent",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "mute" => Some(Self::Mute),
            "noToasts" => Some(Self::NoToasts),
            "silent" => Some(Self::Silent),
            _ => None,
        }
    }
}

/// An app's rule, as published.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AppRule {
    /// The app's name as it was given.
    app: String,
    rule: Rule,
}

/// The longest a timed focus mode may run: a week, as keep awake's.
pub const FOCUS_MAX_MINUTES: u32 = 7 * 24 * 60;

/// How often a running focus timer looks at the wall clock, at most: tokio's
/// clock stops during a suspend.
const FOCUS_TICK_MS: i64 = 60_000;

/// The wall clock in unix ms (a fake in tests).
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// What [`Notifications::set_focus`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusChange {
    pub project: String,
    pub enabled: bool,
    /// When it runs out (unix ms), for a timed one.
    pub until: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Action {
    pub key: String,
    pub label: String,
}

/// An inline reply field (KDE's `inline-reply` action).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reply {
    pub placeholder: String,
    /// The submit button's label.
    pub label: String,
}

/// How long a toast stays up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Timeout {
    /// [`TOAST_MS`].
    #[default]
    Default,
    /// Until dismissed.
    Never,
    Ms(u32),
}

/// A notification arriving at the router.
#[derive(Debug, Clone, Default)]
pub struct Incoming {
    pub app: String,
    pub summary: String,
    pub body: String,
    /// `body` is `body-markup` (from D-Bus) rather than plain text. Either
    /// way the router publishes it as plain text and as the safe subset
    /// ([`markup`]).
    pub markup: bool,
    pub urgency: Urgency,
    pub source: Source,
    /// The project it belongs to (an id, as text), if any.
    pub project: Option<String>,
    /// Actions, including `default` (clicking the toast) if offered.
    pub actions: Vec<Action>,
    pub reply: Option<Reply>,
    pub timeout: Timeout,
    /// An earlier notification this one replaces (keeping its id).
    pub replaces: Option<u32>,
    /// Not kept in the history (the `transient` hint).
    pub transient: bool,
    /// Stays open after an action is invoked (the `resident` hint).
    pub resident: bool,
    /// Never a toast: the history, unread (low: read), as the `noToasts`
    /// rule does for a whole app. The portal's `tray` display hint.
    pub tray: bool,
    /// A normal notification that toasts even while the current project is
    /// in focus mode, as an agent in its own project does. The portal's
    /// `high` priority.
    pub through_focus: bool,
    /// As a replacement, update quietly: a toast still up is updated in
    /// place, and otherwise only the history row changes (keeping its read
    /// state), with no new toast. The portal's replacements without
    /// `show-as-new`; D-Bus replacements are routed afresh.
    pub quiet_update: bool,
    /// A hosted agent's permission request or question. Only strata's own
    /// attention code sets it (D-Bus senders cannot). The toast then shows
    /// its buttons without the pointer on it, and its body, which is the
    /// agent's text, as plain text in a block of its own.
    pub request: bool,
    pub desktop_entry: Option<String>,
    /// The notification's image, as a URL the shell may load: a `file://`
    /// URL from [`image::classify`] or a `data:image/png` URL from
    /// [`image::data_url`]. Anything else is dropped.
    pub image: Option<String>,
    /// A themed icon name ([`image::icon_name`]).
    pub app_icon: Option<String>,
    /// What the sender said about its sound ([`sound`]).
    pub sound: sound::Hint,
}

/// The `app` of an agent's notification: "<project name> agents", or
/// "Agents" outside every project. Said in full, as it shows where no agent
/// mark does (the CLI, the overlay's newest line), and kept apart from
/// strata's own "strata" (source `system`) for `clear --app`. An agent in a
/// project whose name is not known (yet) is "project <id> agents", never
/// "Agents": that would put it with the agents in no project once its
/// project is gone, for the centre's label and for `clear --app Agents`.
pub fn agent_app(project: Option<&str>, project_name: Option<&str>) -> String {
    match (
        project_name.map(str::trim).filter(|n| !n.is_empty()),
        project,
    ) {
        (Some(name), _) => format!("{name}{AGENTS_SUFFIX}"),
        (None, Some(id)) => format!("project {id}{AGENTS_SUFFIX}"),
        (None, None) => NO_PROJECT_AGENTS.to_owned(),
    }
}

const AGENTS_SUFFIX: &str = " agents";
/// The `app` and the centre group name of agents outside every project.
const NO_PROJECT_AGENTS: &str = "Agents";

/// The notification centre's group a notification is in: its project for an
/// agent's (`agent:<project id>`, `agent:` outside every project), so a
/// renamed project keeps one group and two projects of the same name stay
/// apart; its application for everything else (`app:<app>`). Published as
/// `group` on history rows and on the `apps` summary, and what
/// `notifications.clear` takes as `group`.
pub fn group_key(source: Source, project: Option<&str>, app: &str) -> String {
    match source {
        Source::Agent => format!("agent:{}", project.unwrap_or_default()),
        Source::App | Source::System => format!("app:{app}"),
    }
}

/// A group's label. An agent group's is its project's name as it is now (it
/// may have been renamed since; the agent mark beside it says "agent"):
/// "Agents" outside every project, and for a project since deleted, the
/// name it was sent with. Any other group's is its `app`.
fn group_name(source: Source, project: Option<&str>, app: &str, names: &Names) -> String {
    match (source, project) {
        (Source::Agent, None) => NO_PROJECT_AGENTS.to_owned(),
        (Source::Agent, Some(p)) => match names.get(p) {
            Some(name) => name.clone(),
            None => app.strip_suffix(AGENTS_SUFFIX).unwrap_or(app).to_owned(),
        },
        _ => app.to_owned(),
    }
}

impl Incoming {
    /// An agent that needs the user. Give it actions (`y`/`n`, say) and a
    /// [`Sink`] to hear which one was picked.
    ///
    /// The project is the sender: `app` is [`agent_app`] of its name. The
    /// notification centre groups agent notifications by `project` (and
    /// labels them with its current name), so this is the label for rows
    /// whose project has gone, and what `notifications.clear --app` matches.
    pub fn agent(
        project: Option<String>,
        project_name: Option<&str>,
        summary: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            app: agent_app(project.as_deref(), project_name),
            summary: summary.into(),
            body: body.into(),
            source: Source::Agent,
            project,
            ..Self::default()
        }
    }

    /// Cuts every field down to the size bounds above.
    fn bounded(mut self) -> Self {
        truncate(&mut self.app, APP_MAX);
        truncate(&mut self.summary, SUMMARY_MAX);
        truncate(&mut self.body, BODY_MAX);
        self.actions.truncate(ACTIONS_MAX);
        for action in &mut self.actions {
            truncate(&mut action.key, FIELD_MAX);
            truncate(&mut action.label, FIELD_MAX);
        }
        if let Some(reply) = &mut self.reply {
            truncate(&mut reply.placeholder, FIELD_MAX);
            truncate(&mut reply.label, FIELD_MAX);
        }
        let optional = [
            &mut self.desktop_entry,
            &mut self.app_icon,
            &mut self.project,
        ];
        for value in optional.into_iter().flatten() {
            truncate(value, FIELD_MAX);
        }
        // Only the two kinds of URL the shell is meant to load; a data URL
        // is bounded where it is made.
        self.image = self.image.filter(|url| {
            (url.starts_with("file://") && url.len() <= IMAGE_URL_MAX)
                || url.starts_with("data:image/png;base64,")
        });
        self.app_icon = self.app_icon.and_then(|name| image::icon_name(&name));
        self
    }

    /// The body as plain text and as the safe markup subset.
    fn body(&self) -> markup::Body {
        if self.markup {
            markup::sanitize(&self.body, BODY_MARKUP_MAX)
        } else {
            markup::plain(&self.body)
        }
    }
}

/// Why a notification closed, as the freedesktop spec numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    Expired = 1,
    Dismissed = 2,
    /// Closed by its sender (`CloseNotification`, or [`Notifications::withdraw`]).
    Closed = 3,
}

/// What happened to a notification, for whoever sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Action(String),
    Replied(String),
    /// Always the last outcome for an id.
    Closed(CloseReason),
}

/// Where a sender hears about its notifications: `(id, outcome)`.
pub type Sink = mpsc::UnboundedSender<(u32, Outcome)>;

/// A notification that was activated, for an [`Activator`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activated {
    pub id: u32,
    pub app: String,
    pub desktop_entry: Option<String>,
    pub source: Source,
    pub project: Option<String>,
}

/// Something strata does itself when a notification is activated, besides
/// telling its sender (which only happens for the sender's own `default`).
pub trait Activator: Send + Sync {
    /// Whether activating `n` does something here. Such a notification
    /// lists a `default` action even if its sender offers none.
    fn handles(&self, n: &Incoming) -> bool;
    /// Called after the router has dealt with the activation, with no
    /// router lock held. Must not block: spawn anything slow.
    fn activate(&self, n: Activated);
}

/// The router's decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Show a toast for this long (`None`: until dismissed).
    Toast {
        timeout_ms: Option<u32>,
    },
    History {
        unread: bool,
    },
}

/// What the router knows about the moment a notification arrives.
#[derive(Debug, Clone, Copy, Default)]
pub struct Context<'a> {
    pub locked: bool,
    /// The focused project, if the focused workspace is a project's.
    pub current: Option<&'a str>,
    /// The focused project is in focus mode.
    pub focus_mode: bool,
    /// A screencast runs (the screen, or a window, is being shared).
    pub sharing: bool,
    /// The app's rule, if it has one. Only desktop notifications (source
    /// `app`) follow it.
    pub rule: Option<Rule>,
}

/// The attention rules (see the module docs).
pub fn route(n: &Incoming, ctx: &Context) -> Route {
    let toast = || Route::Toast {
        timeout_ms: match (n.urgency, n.timeout) {
            (Urgency::Critical, _) | (_, Timeout::Never) => None,
            (_, Timeout::Default) => Some(TOAST_MS),
            (_, Timeout::Ms(ms)) => Some(ms),
        },
    };
    if n.source == Source::App {
        match ctx.rule {
            // Read already, so neither the status line nor the lock
            // screen's count shows it.
            Some(Rule::Mute) => return Route::History { unread: false },
            Some(Rule::NoToasts) => {
                return Route::History {
                    unread: n.urgency != Urgency::Low,
                }
            }
            // Only the sound differs ([`sound::choose`]).
            Some(Rule::Silent) | None => {}
        }
    }
    if n.tray {
        return Route::History {
            unread: n.urgency != Urgency::Low,
        };
    }
    if ctx.locked {
        // Nothing shows over the lock screen; its footer shows the count.
        return Route::History {
            unread: n.urgency != Urgency::Low,
        };
    }
    if ctx.sharing {
        // Whatever is shared must not show a toast, critical or agent ones
        // included; the status line still counts them.
        return Route::History {
            unread: n.urgency != Urgency::Low,
        };
    }
    match n.urgency {
        Urgency::Low => Route::History { unread: false },
        Urgency::Critical => toast(),
        Urgency::Normal if !ctx.focus_mode => toast(),
        Urgency::Normal => {
            // The unlock summary (system) carries the project of a waiting agent
            // when there is one in focus, so it is not lost to focus mode.
            let own_agent = matches!(n.source, Source::Agent | Source::System)
                && n.project.is_some()
                && n.project.as_deref() == ctx.current;
            if own_agent || n.through_focus {
                toast()
            } else {
                Route::History { unread: true }
            }
        }
    }
}

/// A change in the screencasts Hyprland runs ([`Notifications::screencast`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screencast {
    Started,
    Stopped,
    /// Every share ended: a new compositor, or the user said so
    /// (`notifications.endSharing`) after a stop was lost.
    AllEnded,
}

/// Whether the D-Bus side runs (published as the part's `server` field).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStatus {
    /// Not tried yet.
    Starting,
    /// strata-core owns `org.freedesktop.Notifications`.
    Owned,
    /// Another notification daemon owns the name; strata left it alone.
    Taken,
    /// No session bus, or it failed.
    Unavailable,
}

impl ServerStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Owned => "owned",
            Self::Taken => "taken",
            Self::Unavailable => "unavailable",
        }
    }
}

struct Open {
    app: String,
    summary: String,
    /// Plain text: markup stripped.
    body: String,
    /// The safe `StyledText` subset ([`markup`]).
    body_markup: String,
    image: Option<String>,
    app_icon: Option<String>,
    /// Unix milliseconds of arrival (or of the last replacement).
    time: i64,
    urgency: Urgency,
    source: Source,
    project: Option<String>,
    actions: Vec<Action>,
    reply: Option<Reply>,
    resident: bool,
    request: bool,
    transient: bool,
    desktop_entry: Option<String>,
    sink: Option<Sink>,
    /// The [`Activator`] acts on a click.
    activatable: bool,
}

impl Open {
    /// The actions offered to the user: the sender's, plus `default` when
    /// only strata acts on a click.
    fn offered(&self) -> Vec<Action> {
        let mut actions = self.actions.clone();
        if self.activatable && !self.actions.iter().any(|a| a.key == "default") {
            actions.insert(
                0,
                Action {
                    key: "default".into(),
                    label: String::new(),
                },
            );
        }
        actions
    }
}

/// A toast on screen and its timer.
struct Shown {
    /// The generation of its timer: a replaced or held toast gets a new
    /// one, and the old timer then finds a stale value.
    generation: u64,
    /// Aborted when the toast goes, so a flood of notifications with long
    /// timeouts cannot pile up sleeping tasks. `None`: sticky.
    timer: Option<tokio::task::AbortHandle>,
    /// When the timer fires.
    deadline: Option<Instant>,
    /// The pointer is on it (`notifications.hold`): what was left of its
    /// timeout. Its timer is then [`HOLD_MAX`].
    held: Option<Duration>,
    /// The timeout it was shown with, as in its `notifications.toast`
    /// event (`None`: sticky), so a client rebuilding its toasts from the
    /// part knows which ones time out.
    timeout_ms: Option<u32>,
}

struct Inner {
    locked: bool,
    /// Screencasts running (see [`Notifications::screencast`]).
    screencasts: u32,
    /// Projects in focus mode, with when each runs out (unix ms; `None`:
    /// until turned off).
    focus: BTreeMap<String, Option<i64>>,
    /// Bumped on every focus change, so an earlier timer stops.
    focus_generation: u64,
    /// App rules from the daemon config, by lowercased app; fixed.
    config_rules: BTreeMap<String, AppRule>,
    /// App rules set over RPC (kept in the database), by lowercased app.
    rules: BTreeMap<String, AppRule>,
    open: BTreeMap<u32, Open>,
    /// Shown toasts, by id.
    toasts: BTreeMap<u32, Shown>,
    generation: u64,
    next_id: u32,
    server: ServerStatus,
    /// Notifications that arrived while locked and went to the history
    /// unread (agents aside): the unlock summary counts those still unread.
    missed: BTreeSet<u32>,
    sound: sound::Settings,
}

pub struct Notifications {
    store: Store,
    hub: Arc<StateHub>,
    inner: Mutex<Inner>,
    activator: OnceLock<Arc<dyn Activator>>,
    /// The wall clock; [`now_ms`] unless a test set one.
    clock: OnceLock<Clock>,
    /// Where sounds go; none until one is installed.
    chime: OnceLock<Arc<dyn sound::Chime>>,
}

impl Inner {
    /// An app's rule: the config's first, then a stored one; each matched
    /// by the app's name, then by its desktop entry (a portal app's id), so
    /// a rule may name either.
    fn rule_for(&self, app: &str, desktop_entry: Option<&str>) -> Option<Rule> {
        let keys: Vec<String> = std::iter::once(app)
            .chain(desktop_entry)
            .map(store::rule_key)
            .collect();
        let find = |rules: &BTreeMap<String, AppRule>| {
            keys.iter().find_map(|k| rules.get(k)).map(|r| r.rule)
        };
        find(&self.config_rules).or_else(|| find(&self.rules))
    }
}

fn db_err(err: rusqlite::Error) -> RpcError {
    RpcError::internal(format!("database error: {err}"))
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Notifications {
    pub fn new(store: Store, hub: Arc<StateHub>) -> Result<Arc<Self>, String> {
        let (focus, rules, max_id) = {
            let conn = store.conn();
            let mut focus = store::focus(&conn).map_err(|e| e.to_string())?;
            // A timed focus that ran out while strata-core was down.
            let now = now_ms();
            for (project, until) in &focus {
                if until.is_some_and(|u| u <= now) {
                    tracing::info!(
                        "focus mode for project {project} ran out while strata-core was down; off"
                    );
                    store::set_focus(&conn, project, None).map_err(|e| e.to_string())?;
                }
            }
            focus.retain(|(_, until)| !until.is_some_and(|u| u <= now));
            let rules = store::rules(&conn)
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter_map(|(app, rule)| {
                    let rule = Rule::parse(&rule)?;
                    Some((store::rule_key(&app), AppRule { app, rule }))
                })
                .collect();
            let max_id = store::max_id(&conn).map_err(|e| e.to_string())?;
            (focus, rules, max_id)
        };
        let service = Arc::new(Self {
            store,
            hub,
            inner: Mutex::new(Inner {
                locked: false,
                screencasts: 0,
                focus: focus.into_iter().collect(),
                focus_generation: 0,
                config_rules: BTreeMap::new(),
                rules,
                open: BTreeMap::new(),
                toasts: BTreeMap::new(),
                generation: 0,
                // Never reuse an id the history holds, or a click in the
                // overlay could reach the wrong app.
                next_id: max_id.checked_add(1).unwrap_or(1),
                server: ServerStatus::Starting,
                missed: BTreeSet::new(),
                sound: sound::Settings::default(),
            }),
            activator: OnceLock::new(),
            clock: OnceLock::new(),
            chime: OnceLock::new(),
        });
        service.arm_focus_timer(&mut service.lock());
        service.publish();
        Ok(service)
    }

    fn now(&self) -> i64 {
        self.clock.get().map_or_else(now_ms, |clock| clock())
    }

    /// Replaces the wall clock, for tests. Only the first call counts.
    #[cfg(test)]
    pub fn set_clock(self: &Arc<Self>, clock: Clock) {
        let _ = self.clock.set(clock);
        // A timer already running read the old clock; start one on this.
        self.arm_focus_timer(&mut self.lock());
    }

    /// The app rules from the daemon config (`notifications.mute`,
    /// `notifications.noToasts`, `notifications.silent`). They win over
    /// stored ones, and `notifications.rule` cannot change them. An app in
    /// several lists gets the quietest: muted, then no toasts, then silent.
    pub fn set_config_rules(&self, mute: &[String], no_toasts: &[String], silent: &[String]) {
        {
            let mut inner = self.lock();
            inner.config_rules.clear();
            for (apps, rule) in [
                (silent, Rule::Silent),
                (no_toasts, Rule::NoToasts),
                (mute, Rule::Mute),
            ] {
                for app in apps.iter().map(|a| a.trim()).filter(|a| !a.is_empty()) {
                    inner.config_rules.insert(
                        store::rule_key(app),
                        AppRule {
                            app: app.to_owned(),
                            rule,
                        },
                    );
                }
            }
        }
        self.publish();
    }

    /// The sound settings (`notifications.sound`).
    pub fn set_sound(&self, settings: sound::Settings) {
        self.lock().sound = settings;
    }

    /// The sound settings in use.
    pub fn sound(&self) -> sound::Settings {
        self.lock().sound.clone()
    }

    /// Whether a screencast runs (Hyprland's count): toasts are held.
    pub fn sharing(&self) -> bool {
        self.lock().screencasts > 0
    }

    /// Plays the feedback sound for something the user just did (#420),
    /// if the sound settings allow it now: the lock and a screencast count
    /// as for notification sounds, focus mode does not ([`sound::feedback`]).
    pub fn feedback(&self, event: sound::Event) {
        let request = {
            let inner = self.lock();
            sound::feedback(event, &inner.sound, inner.locked, inner.screencasts > 0)
        };
        if let (Some(request), Some(player)) = (request, self.chime.get()) {
            player.chime(request);
        }
    }

    /// Plays the sound for a hosted agent's turn that ended (#421:
    /// `AgentDone` or `AgentFailed`) after running for `ran`, if the user
    /// is elsewhere and the sound settings allow it now ([`sound::turn`]).
    /// `project` is the agent's project id.
    pub fn agent_turn(&self, event: sound::Event, project: Option<&str>, ran: Duration) {
        let current = self.current_project();
        let its_project = project.is_some() && project == current.as_deref();
        let its_window = project.is_some() && self.focused_agent_window().as_deref() == project;
        let request = {
            let inner = self.lock();
            let at = sound::Whereabouts {
                locked: inner.locked,
                sharing: inner.screencasts > 0,
                focus_mode: current
                    .as_ref()
                    .is_some_and(|c| inner.focus.contains_key(c)),
                its_project,
                its_window,
            };
            sound::turn(event, ran, at, &inner.sound)
        };
        if let (Some(request), Some(player)) = (request, self.chime.get()) {
            player.chime(request);
        }
    }

    /// The project whose agent window has focus, if one does: the focused
    /// window's title is "Agents · <workspace>", as the shell names it
    /// (`AgentWindows.title`, `isFocused`).
    fn focused_agent_window(&self) -> Option<String> {
        let snapshot = self.hub.snapshot();
        let title = snapshot
            .parts
            .get("hyprland")?
            .get("activeWindow")?
            .get("title")?
            .as_str()?;
        let workspace = title.strip_prefix(AGENT_WINDOW_TITLE_PREFIX)?;
        self.resolve_project(workspace)
    }

    /// Installs the sound player. Only the first call counts.
    pub fn set_chime(&self, chime: Arc<dyn sound::Chime>) {
        if self.chime.set(chime).is_err() {
            tracing::warn!("notifications: a sound player is already installed");
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Installs strata's own reaction to activations. Only the first call
    /// counts; notifications already open keep what they were given.
    pub fn set_activator(&self, activator: Arc<dyn Activator>) {
        if self.activator.set(activator).is_err() {
            tracing::warn!("notifications: an activator is already installed");
        }
    }

    /// Whether `id` is open: its sender still hears about it.
    pub fn is_open(&self, id: u32) -> bool {
        self.lock().open.contains_key(&id)
    }

    /// The focused project's id, from the `hyprland` part.
    pub fn current_project(&self) -> Option<String> {
        let snapshot = self.hub.snapshot();
        let active = snapshot.parts.get("hyprland")?.get("activeProject")?;
        match active {
            Value::Number(n) => Some(n.to_string()),
            Value::String(s) => Some(s.clone()),
            _ => None,
        }
    }

    /// A project id from a key (id, workspace, name or path), via the
    /// `projects` part.
    fn resolve_project(&self, key: &str) -> Option<String> {
        let snapshot = self.hub.snapshot();
        let projects = snapshot.parts.get("projects")?.as_array()?;
        projects.iter().find_map(|p| {
            let id = p.get("id")?.to_string();
            let matches = id == key
                || ["workspace", "name", "path"]
                    .iter()
                    .any(|f| p.get(*f).and_then(Value::as_str) == Some(key));
            matches.then_some(id)
        })
    }

    /// Project id -> display name, from the `projects` part, so the UI can
    /// label entries without a lookup of its own.
    fn project_names(&self) -> Names {
        let snapshot = self.hub.snapshot();
        let Some(projects) = snapshot.parts.get("projects").and_then(Value::as_array) else {
            return Names::new();
        };
        projects
            .iter()
            .filter_map(|p| {
                let id = p.get("id")?.to_string();
                let name = p.get("name")?.as_str()?.to_owned();
                Some((id, name))
            })
            .collect()
    }

    /// Routes a notification: stores it, toasts it or not, and returns its
    /// id. `sink` hears about actions, replies and the close; without one,
    /// nobody is told.
    ///
    /// This is the attention router's entry point for everything, including
    /// agents (#9): build an [`Incoming`] (see [`Incoming::agent`]), and
    /// call [`Notifications::withdraw`] when the agent no longer needs the
    /// user.
    pub fn notify(self: &Arc<Self>, n: Incoming, sink: Option<Sink>) -> Result<u32, RpcError> {
        let n = n.bounded();
        let body = n.body();
        let time = now_ms();
        let activatable = self.activator.get().is_some_and(|a| a.handles(&n));
        let current = self.current_project();
        let names = self.project_names();
        let (id, chime) = {
            let mut inner = self.lock();
            let ctx = Context {
                locked: inner.locked,
                sharing: inner.screencasts > 0,
                current: current.as_deref(),
                focus_mode: current
                    .as_ref()
                    .is_some_and(|c| inner.focus.contains_key(c)),
                rule: inner.rule_for(&n.app, n.desktop_entry.as_deref()),
            };
            let mut decision = route(&n, &ctx);

            let id = match n.replaces.filter(|&r| r != 0) {
                Some(r)
                    if inner.open.contains_key(&r)
                        || store::exists(&self.store.conn(), r).map_err(db_err)? =>
                {
                    r
                }
                _ => allocate(&mut inner),
            };
            // A quiet update of an open notification whose toast has gone
            // only changes its history row, read or unread as it was.
            let quiet = n.quiet_update
                && n.replaces == Some(id)
                && inner.open.contains_key(&id)
                && !inner.toasts.contains_key(&id);
            if quiet {
                let read = store::is_read(&self.store.conn(), id).map_err(db_err)?;
                decision = Route::History {
                    unread: match read {
                        Some(read) => !read,
                        None => decision != Route::History { unread: false },
                    },
                };
            }

            // A sound when it would newly toast, the lock (and, if the
            // settings say so, a screencast) set aside; never for a
            // replacement whose toast is still up, a quiet update, or a
            // replacement while locked (see [`sound`]).
            let replacing_open = n.replaces == Some(id) && inner.open.contains_key(&id);
            let chime = if inner.toasts.contains_key(&id)
                || (replacing_open && (ctx.locked || n.quiet_update))
            {
                None
            } else {
                let heard = Context {
                    locked: ctx.locked && !inner.sound.while_locked,
                    sharing: ctx.sharing && !inner.sound.while_sharing,
                    ..ctx
                };
                match route(&n, &heard) {
                    Route::Toast { .. } => sound::choose(&n, ctx.rule, &inner.sound),
                    Route::History { .. } => None,
                }
            };

            if !n.transient {
                let row = HistoryRow {
                    id,
                    app: n.app.clone(),
                    summary: n.summary.clone(),
                    body: body.plain.clone(),
                    body_markup: Some(body.markup.clone()),
                    urgency: n.urgency,
                    source: n.source,
                    project: n.project.clone(),
                    desktop_entry: n.desktop_entry.clone(),
                    // Not a data URL: the history is published whole, and
                    // pixels would swell every update.
                    image: n.image.clone().filter(|u| u.starts_with("file://")),
                    app_icon: n.app_icon.clone(),
                    created_at: time,
                    read: decision == Route::History { unread: false },
                };
                store::put(&self.store.conn(), &row, HISTORY_KEEP).map_err(db_err)?;
            }

            // A replaced notification's sender is not told it closed: it
            // lives on under the same id.
            inner.open.insert(
                id,
                Open {
                    app: n.app,
                    summary: n.summary,
                    body: body.plain,
                    body_markup: body.markup,
                    image: n.image,
                    app_icon: n.app_icon,
                    time,
                    urgency: n.urgency,
                    source: n.source,
                    project: n.project,
                    actions: n.actions,
                    reply: n.reply,
                    resident: n.resident,
                    request: n.request,
                    transient: n.transient,
                    desktop_entry: n.desktop_entry,
                    sink,
                    activatable,
                },
            );
            // An app set to no toasts is left out too: the summary is a
            // toast, and that app never causes one.
            if inner.locked
                && !quiet
                && decision == (Route::History { unread: true })
                && n.source != Source::Agent
                && !n.transient
                && !n.tray
                && !(n.source == Source::App && ctx.rule == Some(Rule::NoToasts))
            {
                inner.missed.insert(id);
                // Only rows still in the history can be counted anyway.
                while inner.missed.len() > HISTORY_KEEP {
                    inner.missed.pop_first();
                }
            }

            match decision {
                Route::Toast { timeout_ms } => {
                    let timeout = timeout_ms.map(|ms| Duration::from_millis(ms.into()));
                    // A replacement under the pointer stays held, with the
                    // new timeout to run once the pointer leaves.
                    let held = inner.toasts.get(&id).and_then(|t| t.held).and(timeout);
                    self.arm(
                        &mut inner,
                        id,
                        if held.is_some() {
                            Some(HOLD_MAX)
                        } else {
                            timeout
                        },
                    );
                    if let Some(shown) = inner.toasts.get_mut(&id) {
                        shown.held = held;
                        shown.timeout_ms = timeout_ms;
                    }
                    self.hub.emit(
                        "notifications.toast",
                        toast_json(id, &inner.open[&id], timeout_ms, &names),
                    );
                }
                Route::History { .. } => {
                    self.hide_toast(&mut inner, id);
                    // A transient notification has nowhere to go but a toast.
                    if inner.open[&id].transient {
                        self.finish(&mut inner, id, CloseReason::Expired);
                    }
                }
            }

            while inner.open.len() > OPEN_MAX {
                let Some(&oldest) = inner.open.keys().find(|&&k| k != id) else {
                    break;
                };
                self.finish(&mut inner, oldest, CloseReason::Expired);
            }
            (id, chime)
        };
        if let (Some(request), Some(player)) = (chime, self.chime.get()) {
            player.chime(request);
        }
        self.publish();
        Ok(id)
    }

    /// Closes a notification on behalf of its sender (D-Bus
    /// `CloseNotification`; an agent that no longer needs the user): it no
    /// longer applies, so it leaves the history. Ids that are not open are
    /// ignored, so a stray `CloseNotification` (any bus client may send one)
    /// cannot take out what already closed and waits in the history.
    pub fn withdraw(&self, id: u32) {
        let was_open = {
            let mut inner = self.lock();
            self.finish(&mut inner, id, CloseReason::Closed)
        };
        if !was_open {
            return;
        }
        if let Err(err) = store::remove(&self.store.conn(), id) {
            tracing::warn!("cannot remove notification {id}: {err}");
        }
        self.publish();
    }

    /// Closes a notification on behalf of its sender, as `withdraw`, but
    /// keeps it in the history, read: for a notice that is over but still
    /// worth reading afterwards (an agent that ran in bypass mode while the
    /// user was away). Ids that are not open are ignored.
    pub fn retire(&self, id: u32) {
        let was_open = {
            let mut inner = self.lock();
            self.finish(&mut inner, id, CloseReason::Closed)
        };
        if !was_open {
            return;
        }
        if let Err(err) = store::mark_read(&self.store.conn(), Some(id)) {
            tracing::warn!("cannot mark notification {id} read: {err}");
        }
        self.publish();
    }

    /// The user dismissed it (a toast's close button, or from the history):
    /// it is closed and leaves the history.
    pub fn dismiss(&self, id: u32) -> Result<(), RpcError> {
        let was_open = {
            let mut inner = self.lock();
            self.finish(&mut inner, id, CloseReason::Dismissed)
        };
        let removed = store::remove(&self.store.conn(), id).map_err(db_err)?;
        self.publish();
        if was_open || removed {
            Ok(())
        } else {
            Err(RpcError::not_found(format!("no notification {id}")))
        }
    }

    /// The user picked an action (`default` for a click on the toast).
    pub fn invoke(&self, id: u32, action: &str) -> Result<(), RpcError> {
        let (activated, resident) = {
            let mut inner = self.lock();
            let open = inner
                .open
                .get(&id)
                .ok_or_else(|| RpcError::not_found(format!("notification {id} is not open")))?;
            let ours = action == "default" && open.activatable;
            let theirs = open.actions.iter().any(|a| a.key == action);
            if !ours && !theirs {
                return Err(RpcError::invalid_params(format!(
                    "notification {id} has no action {action}"
                )));
            }
            // The sender only hears about actions it offered.
            if let (true, Some(sink)) = (theirs, &open.sink) {
                let _ = sink.send((id, Outcome::Action(action.to_owned())));
            }
            let activated = ours.then(|| Activated {
                id,
                app: open.app.clone(),
                desktop_entry: open.desktop_entry.clone(),
                source: open.source,
                project: open.project.clone(),
            });
            let resident = open.resident;
            if resident {
                self.hide_toast(&mut inner, id);
            } else {
                self.finish(&mut inner, id, CloseReason::Dismissed);
            }
            (activated, resident)
        };
        // Acted on: done with, unless it is resident (a player's controls).
        if resident {
            store::mark_read(&self.store.conn(), Some(id)).map_err(db_err)?;
        } else {
            store::remove(&self.store.conn(), id).map_err(db_err)?;
        }
        self.publish();
        if let (Some(n), Some(activator)) = (activated, self.activator.get()) {
            activator.activate(n);
        }
        Ok(())
    }

    /// The user sent an inline reply.
    pub fn reply(&self, id: u32, text: &str) -> Result<(), RpcError> {
        {
            let mut inner = self.lock();
            let open = inner
                .open
                .get(&id)
                .ok_or_else(|| RpcError::not_found(format!("notification {id} is not open")))?;
            if open.reply.is_none() {
                return Err(RpcError::invalid_params(format!(
                    "notification {id} takes no reply"
                )));
            }
            if let Some(sink) = &open.sink {
                let _ = sink.send((id, Outcome::Replied(text.to_owned())));
            }
            self.finish(&mut inner, id, CloseReason::Dismissed);
        }
        store::remove(&self.store.conn(), id).map_err(db_err)?;
        self.publish();
        Ok(())
    }

    /// Marks one notification, or all of them, read. Returns how many
    /// changed.
    pub fn mark_read(&self, id: Option<u32>) -> Result<usize, RpcError> {
        let changed = store::mark_read(&self.store.conn(), id).map_err(db_err)?;
        self.publish();
        Ok(changed)
    }

    /// Marks read every notification whose `time` is at most `until` (unix
    /// milliseconds): what was in the history when a client showed it, and
    /// not what arrived, or was replaced, after. Returns how many changed.
    pub fn mark_read_until(&self, until: i64) -> Result<usize, RpcError> {
        let changed = store::mark_read_until(&self.store.conn(), until).map_err(db_err)?;
        self.publish();
        Ok(changed)
    }

    /// Empties the history, closing every open notification; or only those
    /// sent as `app` (`strata notifications clear --app`), or only those in
    /// a centre `group` ([`group_key`]: the centre's per-group Clear).
    /// Returns how many history entries went.
    pub fn clear(&self, filter: Clear<'_>) -> Result<usize, RpcError> {
        {
            let mut inner = self.lock();
            let ids: Vec<u32> = inner
                .open
                .iter()
                .filter(|(_, o)| match filter {
                    Clear::All => true,
                    Clear::App(a) => o.app == a,
                    Clear::Group(g) => group_key(o.source, o.project.as_deref(), &o.app) == g,
                })
                .map(|(&id, _)| id)
                .collect();
            for id in ids {
                self.finish(&mut inner, id, CloseReason::Dismissed);
            }
        }
        let conn = self.store.conn();
        let removed = match filter {
            Clear::All => store::clear(&conn),
            Clear::App(app) => store::clear_app(&conn, app),
            Clear::Group(group) => store::clear_group(&conn, group),
        }
        .map_err(db_err)?;
        drop(conn);
        self.publish();
        Ok(removed)
    }

    /// Turns focus mode on or off (or toggles it, for `None`) for a project
    /// (an id, workspace, name or path; the focused one for `None`). With
    /// `minutes`, it turns on for that long (the clock starts again if it
    /// was on), and then off by itself; without, a timer it had is gone.
    pub fn set_focus(
        self: &Arc<Self>,
        project: Option<&str>,
        enabled: Option<bool>,
        minutes: Option<u32>,
    ) -> Result<FocusChange, RpcError> {
        if let Some(m) = minutes {
            if enabled == Some(false) {
                return Err(RpcError::invalid_params(
                    "`minutes` does not go with `enabled: false`",
                ));
            }
            if m == 0 || m > FOCUS_MAX_MINUTES {
                return Err(RpcError::invalid_params(format!(
                    "`minutes` must be 1 to {FOCUS_MAX_MINUTES}"
                )));
            }
        }
        let id = match project {
            Some(key) => self
                .resolve_project(key)
                .ok_or_else(|| RpcError::not_found(format!("no project {key}")))?,
            None => self
                .current_project()
                .ok_or_else(|| RpcError::not_found("the focused workspace is not a project's"))?,
        };
        let until = minutes.map(|m| self.now() + i64::from(m) * 60_000);
        let change = {
            let mut inner = self.lock();
            let enabled = minutes.is_some() || enabled.unwrap_or(!inner.focus.contains_key(&id));
            let state = enabled.then_some(until);
            store::set_focus(&self.store.conn(), &id, state).map_err(db_err)?;
            match state {
                Some(until) => inner.focus.insert(id.clone(), until),
                None => inner.focus.remove(&id),
            };
            self.arm_focus_timer(&mut inner);
            FocusChange {
                project: id,
                enabled,
                until: if enabled { until } else { None },
            }
        };
        tracing::info!(
            "focus mode {} for project {}",
            match (change.enabled, minutes) {
                (false, _) => "off".to_owned(),
                (true, None) => "on until turned off".to_owned(),
                (true, Some(m)) => format!("on for {m} min"),
            },
            change.project
        );
        self.publish();
        Ok(change)
    }

    /// Starts a timer for the timed focus modes, stopping any earlier one.
    /// Outside a tokio runtime (some tests) there is none: nothing times
    /// out there.
    fn arm_focus_timer(self: &Arc<Self>, inner: &mut Inner) {
        inner.focus_generation += 1;
        if inner.focus.values().all(Option::is_none) {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(self.clone().run_focus_timer(inner.focus_generation));
        }
    }

    /// Ends each timed focus mode once the wall clock reaches its end. It
    /// sleeps a minute at most at a time and asks the wall clock again, as
    /// tokio's clock stops during a suspend.
    async fn run_focus_timer(self: Arc<Self>, generation: u64) {
        loop {
            let next = {
                let inner = self.lock();
                if inner.focus_generation != generation {
                    return;
                }
                inner.focus.values().flatten().min().copied()
            };
            let Some(next) = next else { return };
            let left = next - self.now();
            if left > 0 {
                tokio::time::sleep(Duration::from_millis(left.min(FOCUS_TICK_MS) as u64)).await;
                continue;
            }
            let now = self.now();
            let ended: Vec<String> = {
                let mut inner = self.lock();
                if inner.focus_generation != generation {
                    return;
                }
                let ended: Vec<String> = inner
                    .focus
                    .iter()
                    .filter(|(_, until)| until.is_some_and(|u| u <= now))
                    .map(|(p, _)| p.clone())
                    .collect();
                let conn = self.store.conn();
                for project in &ended {
                    if let Err(err) = store::set_focus(&conn, project, None) {
                        tracing::warn!("cannot end focus mode for project {project}: {err}");
                    }
                    inner.focus.remove(project);
                }
                ended
            };
            for project in &ended {
                tracing::info!("focus mode for project {project} ran out");
            }
            self.publish();
        }
    }

    /// Sets an app's rule (`None` clears it), for its notifications from
    /// now on. Refused for an app the daemon config gives a rule.
    pub fn set_rule(&self, app: &str, rule: Option<Rule>) -> Result<Value, RpcError> {
        let app = app.trim();
        if app.is_empty() {
            return Err(RpcError::invalid_params("`app` is empty"));
        }
        let key = store::rule_key(app);
        {
            let mut inner = self.lock();
            if let Some(fixed) = inner.config_rules.get(&key) {
                let option = fixed.rule.as_str();
                return Err(RpcError::invalid_params(format!(
                    "{} has its rule in programs.strata.notifications.{option}; change it there",
                    fixed.app
                )));
            }
            store::set_rule(&self.store.conn(), app, rule.map(Rule::as_str)).map_err(db_err)?;
            match rule {
                Some(rule) => inner.rules.insert(
                    key,
                    AppRule {
                        app: app.to_owned(),
                        rule,
                    },
                ),
                None => inner.rules.remove(&key),
            };
        }
        tracing::info!(
            "notifications from {app}: {}",
            rule.map_or("no rule", Rule::as_str)
        );
        self.publish();
        Ok(json!({ "app": app, "rule": rule.map(Rule::as_str) }))
    }

    /// Every app rule, config ones first, as `notifications.rules` returns
    /// them.
    pub fn rules(&self) -> Value {
        rules_json(&self.lock())
    }

    /// The session's lock state (logind's `LockedHint`). Locking hides
    /// every toast; they stay unread in the history. Unlocking shows one
    /// summary toast of what arrived meanwhile (see [`unlock_summary`]).
    pub fn set_locked(self: &Arc<Self>, locked: bool) {
        let missed = {
            let mut inner = self.lock();
            if inner.locked == locked {
                return;
            }
            inner.locked = locked;
            if locked {
                let ids: Vec<u32> = inner.toasts.keys().copied().collect();
                for id in ids {
                    self.hide_toast(&mut inner, id);
                }
            }
            std::mem::take(&mut inner.missed)
        };
        tracing::info!(
            "session {}: toasts {}",
            if locked { "locked" } else { "unlocked" },
            if locked { "suppressed" } else { "resumed" }
        );
        self.publish();
        if !locked {
            self.summarize(&missed);
        }
    }

    /// A change in Hyprland's screencasts (from `attention::screencast`, or
    /// `notifications.endSharing`). While any runs, nothing toasts, as while
    /// locked: notifications go to the history, unread. The first start
    /// hides every toast up, which stays unread in the history. The last
    /// stop replays nothing: the history and the status line hold what
    /// arrived meanwhile. Returns whether the screen counts as shared now.
    pub fn screencast(&self, change: Screencast) -> bool {
        let sharing = {
            let mut inner = self.lock();
            let before = inner.screencasts > 0;
            inner.screencasts = match change {
                Screencast::Started => inner.screencasts.saturating_add(1),
                // A stop with no start counted (strata-core started during
                // a share) cannot take the count below zero.
                Screencast::Stopped => inner.screencasts.saturating_sub(1),
                Screencast::AllEnded => 0,
            };
            let sharing = inner.screencasts > 0;
            if sharing == before {
                return sharing;
            }
            if sharing {
                let ids: Vec<u32> = inner.toasts.keys().copied().collect();
                for id in ids {
                    self.hide_toast(&mut inner, id);
                    // A transient notification was only ever a toast.
                    if inner.open.get(&id).is_some_and(|o| o.transient) {
                        self.finish(&mut inner, id, CloseReason::Expired);
                    }
                }
            }
            sharing
        };
        tracing::info!(
            "screen {}: toasts {}",
            if sharing {
                "shared"
            } else {
                "no longer shared"
            },
            if sharing { "suppressed" } else { "resumed" }
        );
        self.publish();
        sharing
    }

    /// The unlock summary: how many of `missed` are still unread, and how
    /// many agents wait for the user now (from the `agents` part).
    fn summarize(self: &Arc<Self>, missed: &BTreeSet<u32>) {
        let unread = match store::count_unread(&self.store.conn(), missed) {
            Ok(n) => n,
            Err(err) => {
                tracing::warn!("cannot count missed notifications: {err}");
                0
            }
        };
        let snapshot = self.hub.snapshot();
        let current = self.current_project();
        let waiting_agents: Vec<&Value> = snapshot
            .parts
            .get("agents")
            .and_then(Value::as_array)
            .map(|agents| {
                agents
                    .iter()
                    .filter(|a| {
                        matches!(
                            a.get("state").and_then(Value::as_str),
                            Some("needs_permission" | "waiting_input")
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let waiting = waiting_agents.len();
        // Focus mode holds back a summary, unless an agent in the focused
        // project is waiting: that one interrupts there anyway.
        let project = current.filter(|c| {
            waiting_agents
                .iter()
                .any(|a| a.get("project").and_then(Value::as_str) == Some(c.as_str()))
        });
        let Some(summary) = unlock_summary(unread, waiting) else {
            return;
        };
        let n = Incoming {
            app: "strata".into(),
            summary,
            source: Source::System,
            project,
            // A toast or nothing: the history already holds what it counts.
            transient: true,
            // What it counts made their sounds when they arrived.
            sound: sound::Hint::Silent,
            ..Incoming::default()
        };
        if let Err(err) = self.notify(n, None) {
            tracing::warn!("cannot show the unlock summary: {}", err.message);
        }
    }

    pub fn set_server(&self, status: ServerStatus) {
        self.lock().server = status;
        self.publish();
    }

    /// Republishes when the `projects` part changes, so `projectName` in the
    /// history follows (the first project list arrives after startup).
    pub async fn follow_projects(self: Arc<Self>) {
        let (mut updates, _) = self.hub.subscribe();
        // Whatever the list was before this subscription.
        self.publish();
        loop {
            match updates.recv().await {
                Ok(update) if update.part != "projects" => continue,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => self.publish(),
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    }

    /// History rows, newest first, as the part shows them.
    pub fn list(&self, limit: usize) -> Result<Vec<Value>, RpcError> {
        let names = self.project_names();
        let inner = self.lock();
        let rows = store::recent(&self.store.conn(), limit).map_err(db_err)?;
        Ok(rows
            .iter()
            .map(|r| history_json(r, &inner, &names))
            .collect())
    }

    /// The pointer is on a toast (`held`), or left it. While held its
    /// timeout stands still (for up to [`HOLD_MAX`]); once the pointer
    /// leaves it runs on from where it stopped, for at least
    /// [`RESUME_MIN`]. Sticky toasts have nothing to hold. Unknown ids (no
    /// toast up) are an error.
    pub fn hold(self: &Arc<Self>, id: u32, held: bool) -> Result<(), RpcError> {
        let mut inner = self.lock();
        let shown = inner
            .toasts
            .get(&id)
            .ok_or_else(|| RpcError::not_found(format!("notification {id} has no toast up")))?;
        match (held, shown.held, shown.deadline) {
            (true, None, Some(deadline)) => {
                let left = deadline.saturating_duration_since(Instant::now());
                self.arm(&mut inner, id, Some(HOLD_MAX));
                if let Some(shown) = inner.toasts.get_mut(&id) {
                    shown.held = Some(left);
                }
            }
            (false, Some(left), _) => {
                self.arm(&mut inner, id, Some(left.max(RESUME_MIN)));
            }
            // Sticky, already held, or not held.
            _ => {}
        }
        Ok(())
    }

    /// (Re)starts the timer of toast `id`, which then shows (not held) for
    /// `timeout`, or until dismissed for `None`.
    fn arm(self: &Arc<Self>, inner: &mut Inner, id: u32, timeout: Option<Duration>) {
        inner.generation += 1;
        let generation = inner.generation;
        let timer = timeout.map(|t| {
            let this = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(t).await;
                this.expire(id, generation);
            })
            .abort_handle()
        });
        let shown = Shown {
            generation,
            timer,
            deadline: timeout.map(|t| Instant::now() + t),
            held: None,
            // Kept across a hold; for a new toast the caller sets it.
            timeout_ms: inner.toasts.get(&id).and_then(|t| t.timeout_ms),
        };
        if let Some(Shown {
            timer: Some(old), ..
        }) = inner.toasts.insert(id, shown)
        {
            old.abort();
        }
    }

    fn expire(&self, id: u32, generation: u64) {
        {
            let mut inner = self.lock();
            if inner.toasts.get(&id).map(|t| t.generation) != Some(generation) {
                return;
            }
            self.hide_toast(&mut inner, id);
            // A transient notification was only ever a toast.
            if inner.open.get(&id).is_some_and(|o| o.transient) {
                self.finish(&mut inner, id, CloseReason::Expired);
            }
        }
        self.publish();
    }

    fn hide_toast(&self, inner: &mut Inner, id: u32) {
        if let Some(shown) = inner.toasts.remove(&id) {
            if let Some(timer) = shown.timer {
                timer.abort();
            }
            self.hub.emit("notifications.closed", json!({ "id": id }));
        }
    }

    /// Closes an open notification, telling its sender. Returns whether it
    /// was open.
    fn finish(&self, inner: &mut Inner, id: u32, reason: CloseReason) -> bool {
        self.hide_toast(inner, id);
        match inner.open.remove(&id) {
            Some(open) => {
                if let Some(sink) = open.sink {
                    let _ = sink.send((id, Outcome::Closed(reason)));
                }
                true
            }
            None => false,
        }
    }

    /// Republishes the `notifications` part (unchanged values are dropped by
    /// the hub).
    fn publish(&self) {
        let names = self.project_names();
        let value = {
            let inner = self.lock();
            let conn = self.store.conn();
            let read = || -> rusqlite::Result<_> {
                Ok((
                    store::recent(&conn, HISTORY_PUBLISHED)?,
                    store::unread(&conn)?,
                    store::count(&conn)?,
                    store::apps(&conn)?,
                ))
            };
            let (rows, unread, count, apps) = match read() {
                Ok(read) => read,
                Err(err) => {
                    tracing::error!("cannot read notification history: {err}");
                    return;
                }
            };
            json!({
                "unread": unread,
                "count": count,
                "apps": apps.iter().map(|a| app_json(a, &names)).collect::<Vec<_>>(),
                "focus": inner.focus.keys().collect::<Vec<_>>(),
                "focusUntil": inner
                    .focus
                    .iter()
                    .filter_map(|(p, until)| Some((p.clone(), json!((*until)?))))
                    .collect::<serde_json::Map<_, _>>(),
                "rules": rules_json(&inner),
                "history": rows.iter().map(|r| history_json(r, &inner, &names)).collect::<Vec<_>>(),
                "locked": inner.locked,
                "sharing": inner.screencasts > 0,
                "server": inner.server.as_str(),
                "toasts": inner.toasts.keys().collect::<Vec<_>>(),
                "toastTimeouts": inner
                    .toasts
                    .iter()
                    .map(|(id, t)| (id.to_string(), json!(t.timeout_ms)))
                    .collect::<serde_json::Map<_, _>>(),
            })
        };
        self.hub.set("notifications", value);
    }
}

/// "3 notifications, 1 agent waiting", or `None` when there is nothing to
/// say.
pub fn unlock_summary(notifications: usize, agents_waiting: usize) -> Option<String> {
    let count = |n: usize, one: &str, many: &str| {
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    };
    let parts: Vec<String> = [
        count(notifications, "notification", "notifications"),
        count(agents_waiting, "agent waiting", "agents waiting"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn allocate(inner: &mut Inner) -> u32 {
    loop {
        let id = inner.next_id;
        // 0 means "no notification" on D-Bus.
        inner.next_id = inner.next_id.checked_add(1).unwrap_or(1);
        if id != 0 && !inner.open.contains_key(&id) {
            return id;
        }
    }
}

fn toast_json(id: u32, n: &Open, timeout_ms: Option<u32>, names: &Names) -> Value {
    json!({
        "id": id,
        "app": n.app,
        "summary": n.summary,
        "body": n.body,
        "bodyMarkup": n.body_markup,
        "image": n.image,
        "appIcon": n.app_icon,
        "time": n.time,
        "urgency": n.urgency,
        "source": n.source,
        "project": n.project,
        "projectName": n.project.as_ref().and_then(|p| names.get(p)),
        "desktopEntry": n.desktop_entry,
        "actions": n.offered(),
        "reply": n.reply,
        "request": n.request,
        "transient": n.transient,
        "timeoutMs": timeout_ms,
    })
}

/// The app rules: `[{"app", "rule", "config"}]`, the config's first (each
/// part by app), then stored ones the config does not override.
fn rules_json(inner: &Inner) -> Value {
    let config = inner.config_rules.values().map(|r| (r, true));
    let stored = inner
        .rules
        .iter()
        .filter(|(key, _)| !inner.config_rules.contains_key(*key))
        .map(|(_, r)| (r, false));
    Value::Array(
        config
            .chain(stored)
            .map(|(r, config)| json!({ "app": r.app, "rule": r.rule.as_str(), "config": config }))
            .collect(),
    )
}

fn app_json(row: &store::AppRow, names: &Names) -> Value {
    json!({
        "app": row.app,
        "group": row.group,
        "groupName": group_name(row.source, row.project.as_deref(), &row.app, names),
        "project": row.project,
        "count": row.count,
        "unread": row.unread,
        "critical": row.critical,
        "time": row.newest,
        "source": row.source,
        "desktopEntry": row.desktop_entry,
        "appIcon": row.app_icon,
    })
}

fn history_json(row: &HistoryRow, inner: &Inner, names: &Names) -> Value {
    let open = inner.open.get(&row.id);
    json!({
        "id": row.id,
        "app": row.app,
        "summary": row.summary,
        "body": row.body,
        // Rows from before body-markup hold plain text.
        "bodyMarkup": row.body_markup.clone().unwrap_or_else(|| markup::escape(&row.body)),
        "image": row.image,
        "appIcon": row.app_icon,
        "urgency": row.urgency,
        "source": row.source,
        "project": row.project,
        "projectName": row.project.as_ref().and_then(|p| names.get(p)),
        "group": group_key(row.source, row.project.as_deref(), &row.app),
        "groupName": group_name(row.source, row.project.as_deref(), &row.app, names),
        "desktopEntry": row.desktop_entry,
        "time": row.created_at,
        "read": row.read,
        "open": open.is_some(),
        "actions": open.map(Open::offered).unwrap_or_default(),
        // So a UI that lost a toast can rebuild it from the history.
        "reply": open.and_then(|o| o.reply.clone()),
        "request": open.is_some_and(|o| o.request),
        "resident": open.is_some_and(|o| o.resident),
    })
}
