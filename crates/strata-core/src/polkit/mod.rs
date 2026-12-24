//! strata's polkit authentication agent (#359): the "Authentication
//! required" card.
//!
//! polkitd calls `BeginAuthentication` on the agent registered for the
//! session ([`dbus`]) and waits. Each call is a request in the `polkit`
//! part; the shell shows it as a card (shell/polkit/PolkitCard.qml) and
//! says so with `polkit.shown`. The password is checked by polkit's own
//! helper ([`helper`]), which runs the `polkit-1` PAM stack as root and
//! tells polkitd itself when it succeeds: each line it writes (a prompt,
//! a PAM info or error message, `SUCCESS`, `FAILURE`) changes the request,
//! and what the user types goes back to it with `polkit.respond`.
//!
//! **The password** never goes in the part (every client sees parts) and
//! is never logged: `polkit.respond` reads its params by hand (see [`rpc`]),
//! and the copy held here is wiped once written to the helper.
//!
//! A failed attempt (`FAILURE`) starts a new helper on the same cookie, up
//! to `maxFailures` failures, after which the request fails. Picking another
//! identity (`polkit.identity`) starts one for that user. The request ends
//! when the helper says `SUCCESS`, the user cancels (`polkit.cancel`), or
//! polkitd calls `CancelAuthentication`. A request no shell says it shows
//! within [`SHOWN_TIMEOUT`] fails, so the requester is not left waiting on
//! a prompt nobody sees.

pub mod dbus;
pub mod helper;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

use crate::state::StateHub;

pub use helper::{Helper, Line};

/// The part's name.
pub const PART: &str = "polkit";

/// How long the shell has to say it shows a request.
pub const SHOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// Details pkexec and polkitd set that the card shows in its own way (or
/// not at all); the rest are hint lines.
const HANDLED_DETAILS: &[&str] = &[
    "program",
    "command_line",
    "user",
    "user.gecos",
    "user.display",
];

/// The agent's registration, the part's `agent`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// `polkit.enable` is off.
    Off,
    Starting,
    /// Registered for the session.
    Registered,
    /// Another agent is registered for the session; strata left it alone.
    /// What it is, when a process scan found one.
    Taken(Option<String>),
    /// No system bus, no polkitd, or registering failed otherwise.
    Unavailable,
}

impl Status {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Starting => "starting",
            Self::Registered => "registered",
            Self::Taken(_) => "taken",
            Self::Unavailable => "unavailable",
        }
    }
}

/// A user polkitd will take as proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub uid: u32,
    /// The login name, or the uid when the user database has none.
    pub name: String,
    /// The GECOS name, or "".
    pub real_name: String,
}

/// What the agent needs from the system: users and processes.
pub trait Directory: Send + Sync {
    /// The user with `uid`: (login name, real name).
    fn user(&self, uid: u32) -> Option<(String, String)>;
    /// The uid strata-core runs as.
    fn current_uid(&self) -> u32;
    /// A process's name (`/proc/<pid>/comm`).
    fn process_name(&self, pid: u32) -> Option<String>;
}

/// One `BeginAuthentication` call.
#[derive(Debug, Clone)]
pub struct Request {
    pub action_id: String,
    pub message: String,
    pub icon_name: String,
    pub details: HashMap<String, String>,
    pub cookie: String,
    /// The `unix-user` identities' uids, in polkitd's order.
    pub uids: Vec<u32>,
}

/// How a request ended, for polkitd.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The helper said `SUCCESS` (and told polkitd).
    Authenticated,
    /// The user dismissed it, or polkitd withdrew it.
    Cancelled,
    /// Why it failed.
    Failed(String),
}

/// The PAM prompt on the card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Prompt {
    text: String,
    /// Show what is typed (PAM_PROMPT_ECHO_ON).
    echo: bool,
}

/// One request in the part. Never anything typed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    id: u64,
    action_id: String,
    message: String,
    icon_name: String,
    /// Who asks: the requesting program's name and pid.
    program: String,
    pid: Option<u32>,
    /// pkexec's command line, or "".
    command_line: String,
    /// The other details, `[key, value]`, sorted by key.
    details: Vec<(String, String)>,
    identities: Vec<Identity>,
    /// The identity being authenticated.
    uid: u32,
    prompt: Option<Prompt>,
    /// A response is with the helper.
    checking: bool,
    /// The last PAM info message, or "".
    info: String,
    /// The last PAM error message, or "".
    error: String,
    failures: u32,
    max_failures: u32,
    /// Unix milliseconds.
    since: u64,
}

/// What the shell sends a request.
enum Event {
    Respond(Secret),
    Identity(u32),
    Cancel,
}

/// A response on its way to the helper, wiped when dropped.
pub struct Secret(String);

impl Secret {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    fn as_str(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// Overwrites a string's bytes (all of its capacity's in-use part) before
/// it is freed. Best effort: copies made before it reached here (the RPC
/// line, serde's buffers) are not this code's to wipe.
pub fn wipe(s: &mut String) {
    // Zeroes are valid UTF-8, so the String stays well formed.
    let bytes = unsafe { s.as_bytes_mut() };
    for b in bytes.iter_mut() {
        // Volatile, so the writes are not optimised away before the free.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    s.clear();
}

struct Pending {
    view: View,
    cookie: String,
    shown: Option<oneshot::Sender<()>>,
    events: mpsc::UnboundedSender<Event>,
}

struct Inner {
    next: u64,
    pending: BTreeMap<u64, Pending>,
    status: Status,
}

pub struct Agent {
    hub: Arc<StateHub>,
    helper: Arc<dyn Helper>,
    directory: Arc<dyn Directory>,
    max_failures: u32,
    inner: Mutex<Inner>,
}

/// Takes the request out of the part however `authenticate` ends.
struct Guard<'a> {
    agent: &'a Agent,
    id: u64,
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let mut inner = self.agent.lock();
        if inner.pending.remove(&self.id).is_some() {
            self.agent.publish(&inner);
        }
    }
}

impl Agent {
    pub fn new(
        hub: Arc<StateHub>,
        helper: Arc<dyn Helper>,
        directory: Arc<dyn Directory>,
        max_failures: u32,
        status: Status,
    ) -> Arc<Self> {
        let agent = Arc::new(Self {
            hub,
            helper,
            directory,
            max_failures: max_failures.max(1),
            inner: Mutex::new(Inner {
                next: 0,
                pending: BTreeMap::new(),
                status,
            }),
        });
        agent.publish(&agent.lock());
        agent
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn publish(&self, inner: &Inner) {
        let requests: Vec<&View> = inner.pending.values().map(|p| &p.view).collect();
        let other = match &inner.status {
            Status::Taken(Some(name)) => Value::String(name.clone()),
            _ => Value::Null,
        };
        self.hub.set(
            PART,
            json!({
                "agent": inner.status.as_str(),
                "other": other,
                "requests": requests,
            }),
        );
    }

    pub fn set_status(&self, status: Status) {
        let mut inner = self.lock();
        inner.status = status;
        self.publish(&inner);
    }

    /// Changes request `id`'s view, if it is still there.
    fn edit(&self, id: u64, f: impl FnOnce(&mut View)) {
        let mut inner = self.lock();
        if let Some(p) = inner.pending.get_mut(&id) {
            f(&mut p.view);
            self.publish(&inner);
        }
    }

    fn view(&self, id: u64) -> Option<View> {
        self.lock().pending.get(&id).map(|p| p.view.clone())
    }

    fn identity(&self, uid: u32) -> Identity {
        let (name, real_name) = self
            .directory
            .user(uid)
            .unwrap_or_else(|| (uid.to_string(), String::new()));
        Identity {
            uid,
            name,
            real_name,
        }
    }

    fn new_view(&self, id: u64, request: &Request) -> View {
        let pid = |key: &str| request.details.get(key).and_then(|p| p.parse::<u32>().ok());
        let command_line = request
            .details
            .get("command_line")
            .cloned()
            .unwrap_or_default();
        // pkexec is the caller, and its subject the shell that ran it: name
        // pkexec. Otherwise the subject (the app; its caller is a daemon).
        let pid = if command_line.is_empty() {
            pid("polkit.subject-pid").or_else(|| pid("polkit.caller-pid"))
        } else {
            pid("polkit.caller-pid").or_else(|| pid("polkit.subject-pid"))
        };
        let program = pid
            .and_then(|p| self.directory.process_name(p))
            .unwrap_or_default();
        let mut details: Vec<(String, String)> = request
            .details
            .iter()
            .filter(|(k, _)| !k.starts_with("polkit.") && !HANDLED_DETAILS.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        details.sort();
        // The current user first, then polkitd's order.
        let me = self.directory.current_uid();
        let mut uids: Vec<u32> = Vec::new();
        if request.uids.contains(&me) {
            uids.push(me);
        }
        for &uid in &request.uids {
            if !uids.contains(&uid) {
                uids.push(uid);
            }
        }
        let identities: Vec<Identity> = uids.iter().map(|&u| self.identity(u)).collect();
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        View {
            id,
            action_id: request.action_id.clone(),
            message: request.message.clone(),
            icon_name: request.icon_name.clone(),
            program,
            pid,
            command_line,
            details,
            uid: identities.first().map_or(0, |i| i.uid),
            identities,
            prompt: None,
            checking: false,
            info: String::new(),
            error: String::new(),
            failures: 0,
            max_failures: self.max_failures,
            since,
        }
    }

    /// Runs one `BeginAuthentication` call to its end (see the module
    /// docs). Dropping the future takes the request down and closes the
    /// helper.
    pub async fn authenticate(&self, request: Request) -> Outcome {
        if request.uids.is_empty() {
            return Outcome::Failed("no identity to authenticate as".into());
        }
        let (shown_tx, shown_rx) = oneshot::channel();
        let (events_tx, mut events) = mpsc::unbounded_channel();
        let id = {
            let mut inner = self.lock();
            inner.next += 1;
            let id = inner.next;
            let view = self.new_view(id, &request);
            inner.pending.insert(
                id,
                Pending {
                    view,
                    cookie: request.cookie.clone(),
                    shown: Some(shown_tx),
                    events: events_tx,
                },
            );
            self.publish(&inner);
            id
        };
        let _guard = Guard { agent: self, id };
        tracing::info!(
            "polkit: authentication for {} requested (request {id})",
            request.action_id
        );

        // Cancelled before any shell showed it counts as cancelled.
        tokio::select! {
            shown = tokio::time::timeout(SHOWN_TIMEOUT, shown_rx) => {
                if !matches!(shown, Ok(Ok(()))) {
                    tracing::warn!("polkit: no shell showed request {id}; failing it");
                    return Outcome::Failed("no shell showed the authentication prompt".into());
                }
            }
            event = recv_control(&mut events) => {
                if let Some(outcome) = event {
                    return outcome;
                }
            }
        }

        let outcome = self.converse(id, &request.cookie, &mut events).await;
        match &outcome {
            Outcome::Authenticated => tracing::info!("polkit: request {id} authenticated"),
            Outcome::Cancelled => tracing::info!("polkit: request {id} cancelled"),
            Outcome::Failed(why) => tracing::info!("polkit: request {id} failed: {why}"),
        }
        outcome
    }

    /// Helper sessions until one succeeds, the user gives up, or too many
    /// fail.
    async fn converse(
        &self,
        id: u64,
        cookie: &str,
        events: &mut mpsc::UnboundedReceiver<Event>,
    ) -> Outcome {
        loop {
            let Some(view) = self.view(id) else {
                return Outcome::Cancelled;
            };
            let user = view
                .identities
                .iter()
                .find(|i| i.uid == view.uid)
                .map(|i| i.name.clone())
                .unwrap_or_else(|| view.uid.to_string());
            let mut session = match self.helper.open(&user, cookie).await {
                Ok(s) => s,
                Err(err) => {
                    tracing::warn!("polkit: cannot start the helper: {err}");
                    return Outcome::Failed(format!("cannot start polkit's helper: {err}"));
                }
            };
            // One helper session.
            let restart = loop {
                tokio::select! {
                    line = session.next() => match line {
                        Some(Line::Prompt { text, echo }) => self.edit(id, |v| {
                            v.prompt = Some(Prompt { text, echo });
                            v.checking = false;
                        }),
                        Some(Line::Info(text)) => self.edit(id, |v| v.info = text),
                        Some(Line::Error(text)) => self.edit(id, |v| v.error = text),
                        Some(Line::Success) => return Outcome::Authenticated,
                        // FAILURE, the helper gone, or a line it should not
                        // write: this attempt failed.
                        Some(Line::Failure) | None => break false,
                    },
                    event = events.recv() => match event {
                        Some(Event::Respond(secret)) => {
                            let ready = self.view(id).is_some_and(|v| v.prompt.is_some() && !v.checking);
                            if !ready {
                                continue;
                            }
                            self.edit(id, |v| {
                                v.checking = true;
                                v.error.clear();
                                v.info.clear();
                            });
                            if let Err(err) = session.reply(secret.as_str()).await {
                                tracing::warn!("polkit: cannot write to the helper: {err}");
                                break false;
                            }
                        }
                        Some(Event::Identity(uid)) => {
                            let known = self.view(id).is_some_and(|v| v.uid != uid && v.identities.iter().any(|i| i.uid == uid));
                            if known {
                                self.edit(id, |v| {
                                    v.uid = uid;
                                    v.prompt = None;
                                    v.checking = false;
                                    v.error.clear();
                                    v.info.clear();
                                });
                                break true;
                            }
                        }
                        Some(Event::Cancel) | None => return Outcome::Cancelled,
                    },
                }
            };
            drop(session);
            if restart {
                continue;
            }
            let mut failures = 0;
            self.edit(id, |v| {
                v.failures += 1;
                failures = v.failures;
                v.prompt = None;
                v.checking = false;
                v.info.clear();
            });
            if failures >= self.max_failures {
                return Outcome::Failed(format!("{failures} failed attempts"));
            }
        }
    }

    fn send(&self, id: u64, event: Event) -> bool {
        let inner = self.lock();
        inner
            .pending
            .get(&id)
            .is_some_and(|p| p.events.send(event).is_ok())
    }

    /// The shell shows request `id`. False when it is gone.
    pub fn shown(&self, id: u64) -> bool {
        let mut inner = self.lock();
        let Some(p) = inner.pending.get_mut(&id) else {
            return false;
        };
        if let Some(tx) = p.shown.take() {
            let _ = tx.send(());
        }
        true
    }

    /// What the user typed for the prompt. False when the request is gone.
    pub fn respond(&self, id: u64, secret: Secret) -> bool {
        self.send(id, Event::Respond(secret))
    }

    /// Authenticate as `uid` instead.
    pub fn pick(&self, id: u64, uid: u32) -> bool {
        self.send(id, Event::Identity(uid))
    }

    /// The user dismissed request `id`.
    pub fn cancel(&self, id: u64) -> bool {
        self.send(id, Event::Cancel)
    }

    /// polkitd withdrew the request with `cookie`.
    pub fn cancel_cookie(&self, cookie: &str) -> bool {
        let inner = self.lock();
        // Every request with the cookie (polkitd makes one per cookie).
        let mut any = false;
        for p in inner.pending.values().filter(|p| p.cookie == cookie) {
            any |= p.events.send(Event::Cancel).is_ok();
        }
        any
    }
}

/// Before the shell shows a request only a cancel counts; a response or an
/// identity then is dropped. `None` while nothing ends it.
async fn recv_control(events: &mut mpsc::UnboundedReceiver<Event>) -> Option<Outcome> {
    loop {
        match events.recv().await {
            Some(Event::Cancel) | None => return Some(Outcome::Cancelled),
            Some(_) => continue,
        }
    }
}

/// The system's users and processes.
pub struct System;

impl Directory for System {
    fn user(&self, uid: u32) -> Option<(String, String)> {
        helper::passwd(uid)
    }

    fn current_uid(&self) -> u32 {
        rustix::process::getuid().as_raw()
    }

    fn process_name(&self, pid: u32) -> Option<String> {
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
        let comm = comm.trim_end();
        (!comm.is_empty()).then(|| comm.to_owned())
    }
}
