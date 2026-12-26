//! strata's BlueZ pairing agent (#438): pairing a new device from the
//! palette's "Pair a Bluetooth device…" mode.
//!
//! The shell scans and lists the devices nearby (Quickshell's BlueZ
//! service, shell/overlay/BluetoothInfo.qml); Enter on one calls
//! `bluetooth.pair`, and strata-core calls the device's `Pair()` itself.
//! It has to: BlueZ sends a pairing's agent requests to the agent of
//! whoever called `Pair()`, and the shell has no agent. strata-core's is an
//! `org.bluez.Agent1` at [`dbus::PATH`] on a system bus connection of its
//! own, declared `KeyboardDisplay` and requested as the default agent
//! ([`dbus`]).
//!
//! **One pairing at a time**, in the `bluetooth` part's `pairing` while it
//! runs. Once `Pair()` succeeds the device is trusted (so it reconnects
//! and connects its profiles without asking) and connected; the call
//! answers when all of that is done.
//!
//! **A request** is what BlueZ asks during the pairing: a code to confirm
//! (`RequestConfirmation`), a code to type on the device (`DisplayPasskey`,
//! `DisplayPinCode`), or a PIN or passkey to type here (`RequestPinCode`,
//! `RequestPasskey`). It is the part's `request`, and the shell's pairing
//! card shows it (shell/bluetooth/PairCard.qml). One it must answer is
//! rejected unless a shell says it shows it (`bluetooth.shown`) within
//! [`SHOWN_TIMEOUT`]; the card does not while the screen is locked.
//!
//! **Only strata's own pairings are answered.** A request for any other
//! device (one pairing to this machine, say) is rejected at once, and
//! `AuthorizeService` is allowed only for the device being paired.
//!
//! **A typed PIN never goes in the part** and is never logged: it is read
//! by hand from `bluetooth.respond` (see [`rpc`]) and serialized for BlueZ
//! straight from the [`Secret`] holding it, which is wiped when the reply
//! is sent. **Known cost:** copies made before strata-core's own (the
//! socket's line, the JSON parser's buffers, QML's string) and the D-Bus
//! message's buffer are not wiped. A code BlueZ shows is in the part: both devices display it.

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use tokio::sync::oneshot;

use crate::polkit::helper::BoxFuture;
use crate::polkit::Secret;
use crate::state::StateHub;

/// The part's name.
pub const PART: &str = "bluetooth";

/// How long the shell has to say it shows a request it must answer.
pub const SHOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// The agent's registration, the part's `agent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// `bluetooth.enable` is off.
    Off,
    Starting,
    /// Registered with BlueZ, as its default agent.
    Registered,
    /// No system bus, no bluetoothd, or registering failed.
    Unavailable,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Starting => "starting",
            Self::Registered => "registered",
            Self::Unavailable => "unavailable",
        }
    }
}

/// A device as BlueZ knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Its object path, `/org/bluez/hci0/dev_…`.
    pub path: String,
    pub address: String,
    /// The alias (the name, unless renamed), or "".
    pub name: String,
    /// BlueZ's icon name ("audio-headset"), or "".
    pub icon: String,
    pub paired: bool,
}

/// A failed BlueZ call: the D-Bus error's name and message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluezError {
    pub name: String,
    pub message: String,
}

impl BluezError {
    pub fn new(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            message: message.into(),
        }
    }

    fn is(&self, short: &str) -> bool {
        self.name.strip_prefix("org.bluez.Error.") == Some(short)
    }

    /// What the palette's row says about a failed `Pair()`.
    pub fn explain(&self) -> String {
        let short = self.name.strip_prefix("org.bluez.Error.").unwrap_or("");
        match short {
            "AuthenticationFailed" => "The codes didn't match, or the device refused".into(),
            "AuthenticationCanceled" => "Cancelled".into(),
            "AuthenticationRejected" => "Rejected by the device".into(),
            "AuthenticationTimeout" => "The device didn't answer in time".into(),
            "ConnectionAttemptFailed" | "PageTimeout" => {
                "Couldn't reach the device. Is it in pairing mode?".into()
            }
            "InProgress" => "Already pairing".into(),
            "DoesNotExist" => "The device is gone".into(),
            "NotReady" => "Bluetooth is not ready".into(),
            _ if !self.message.is_empty() => self.message.clone(),
            _ => "Pairing failed".into(),
        }
    }
}

impl std::fmt::Display for BluezError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.name, self.message)
    }
}

/// What the agent needs from BlueZ, on the agent's own connection (so a
/// pairing it starts asks it, not another agent).
pub trait Bluez: Send + Sync {
    /// The device with `address` (any adapter), or None.
    fn find<'a>(&'a self, address: &'a str) -> BoxFuture<'a, Result<Option<Device>, BluezError>>;
    fn pair<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>>;
    fn cancel_pairing<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>>;
    fn trust<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>>;
    fn connect<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>>;
}

/// What BlueZ asks for, needing an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// `RequestConfirmation`: does the code match the device's?
    Confirm(u32),
    /// `RequestAuthorization`: pair without a code?
    Authorize,
    /// `RequestPinCode`: a PIN typed here.
    Pin,
    /// `RequestPasskey`: a 6-digit code typed here.
    Passkey,
}

/// What BlueZ shows the user, answered at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Show {
    /// `DisplayPasskey`: type this on the device; `entered` keys so far.
    Passkey { passkey: u32, entered: u16 },
    /// `DisplayPinCode`: type this PIN on the device.
    Pin(String),
}

/// A typed PIN on its way to BlueZ: serialized straight from the
/// [`Secret`], which is wiped when this drops, so no plain copy is made
/// here. Never printed.
pub struct Pin(Secret);

impl Pin {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl std::fmt::Debug for Pin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pin(…)")
    }
}

impl PartialEq for Pin {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Pin {}

impl Serialize for Pin {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl zbus::zvariant::Type for Pin {
    const SIGNATURE: &'static zbus::zvariant::Signature = &zbus::zvariant::Signature::Str;
}

/// A request's answer, for BlueZ.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    /// Confirmed or authorized.
    Yes,
    /// The PIN typed.
    Pin(Pin),
    /// The passkey typed.
    Passkey(u32),
}

/// Why a request got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not strata's pairing, no shell showed it, or the user said no.
    Rejected(String),
    /// The user or BlueZ called it off.
    Canceled(String),
}

/// What the shell answers a request with.
enum Answer {
    Yes,
    Typed(Secret),
}

/// What became of a typed answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Responded {
    Sent,
    /// No such request, or it takes nothing typed.
    Gone,
    /// Not something BlueZ takes for it: what is wanted.
    Invalid(&'static str),
}

/// The pairing in progress, the part's `pairing`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PairingView {
    address: String,
    name: String,
    icon: String,
    /// Unix milliseconds.
    since: u64,
}

/// A request in the part, the part's `request`. Never anything typed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RequestView {
    id: u64,
    /// "confirm", "authorize", "pin", "passkey" (typed here),
    /// "displayPasskey" or "displayPin" (typed on the device).
    kind: &'static str,
    address: String,
    name: String,
    icon: String,
    /// The code to confirm or type on the device: six digits for a
    /// passkey, the PIN as BlueZ gives it.
    code: Option<String>,
    /// Keys typed on the device so far (`displayPasskey`).
    entered: Option<u16>,
    /// Unix milliseconds.
    since: u64,
}

struct Pairing {
    view: PairingView,
    path: String,
}

struct Pending {
    view: RequestView,
    /// Requests that need an answer: the shell says it shows it, then
    /// answers. None for a display.
    shown: Option<oneshot::Sender<()>>,
    answer: Option<oneshot::Sender<Answer>>,
}

struct Inner {
    status: Status,
    bluez: Option<Arc<dyn Bluez>>,
    pairing: Option<Pairing>,
    request: Option<Pending>,
    next: u64,
}

pub struct Agent {
    hub: Arc<StateHub>,
    inner: Mutex<Inner>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A passkey as the card shows it: six digits.
fn six(passkey: u32) -> String {
    format!("{passkey:06}")
}

/// Takes the request out of the part however a request call ends.
struct RequestGuard<'a> {
    agent: &'a Agent,
    id: u64,
}

impl Drop for RequestGuard<'_> {
    fn drop(&mut self) {
        let mut inner = self.agent.lock();
        if inner.request.as_ref().is_some_and(|p| p.view.id == self.id) {
            inner.request = None;
            self.agent.publish(&inner);
        }
    }
}

impl Agent {
    pub fn new(hub: Arc<StateHub>, status: Status) -> Arc<Self> {
        let agent = Arc::new(Self {
            hub,
            inner: Mutex::new(Inner {
                status,
                bluez: None,
                pairing: None,
                request: None,
                next: 0,
            }),
        });
        agent.publish(&agent.lock());
        agent
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn publish(&self, inner: &Inner) {
        self.hub.set(
            PART,
            json!({
                "agent": inner.status.as_str(),
                "pairing": inner.pairing.as_ref().map(|p| &p.view),
                "request": inner.request.as_ref().map(|p| &p.view),
            }),
        );
    }

    pub fn set_status(&self, status: Status) {
        let mut inner = self.lock();
        inner.status = status;
        self.publish(&inner);
    }

    /// BlueZ on the agent's connection: there once registered, gone with
    /// bluetoothd.
    pub fn attach(&self, bluez: Option<Arc<dyn Bluez>>) {
        let mut inner = self.lock();
        inner.bluez = bluez;
        if inner.bluez.is_none() {
            // bluetoothd went away: its pairing and requests went with it.
            inner.request = None;
            self.publish(&inner);
        }
    }

    fn bluez(&self) -> Option<Arc<dyn Bluez>> {
        self.lock().bluez.clone()
    }

    /// Pairs the device with `address`, then trusts and connects it.
    /// Ok(connected) once paired; Err with what the palette's row says.
    pub async fn pair(&self, address: &str) -> Result<bool, String> {
        let Some(bluez) = self.bluez() else {
            return Err("Bluetooth is not available".into());
        };
        if self.lock().pairing.is_some() {
            return Err("Already pairing a device".into());
        }
        let device = match bluez.find(address).await {
            Ok(Some(d)) => d,
            Ok(None) => return Err("The device is gone".into()),
            Err(err) => {
                tracing::warn!("bluetooth: cannot look up a device: {err}");
                return Err("Cannot reach BlueZ".into());
            }
        };
        if device.paired {
            return Err("Already paired".into());
        }
        {
            let mut inner = self.lock();
            // Another call got in while this one looked the device up.
            if inner.pairing.is_some() {
                return Err("Already pairing a device".into());
            }
            inner.pairing = Some(Pairing {
                view: PairingView {
                    address: device.address.clone(),
                    name: device.name.clone(),
                    icon: device.icon.clone(),
                    since: now_ms(),
                },
                path: device.path.clone(),
            });
            self.publish(&inner);
        }
        tracing::info!("bluetooth: pairing {}", device.address);
        let result = self.pair_device(bluez.as_ref(), &device).await;
        let mut inner = self.lock();
        inner.pairing = None;
        // A display (a code to type on the device) lasts the pairing.
        if inner.request.as_ref().is_some_and(|p| p.answer.is_none()) {
            inner.request = None;
        }
        self.publish(&inner);
        result
    }

    async fn pair_device(&self, bluez: &dyn Bluez, device: &Device) -> Result<bool, String> {
        match bluez.pair(&device.path).await {
            Ok(()) => {}
            // Paired meanwhile (by the device, or another agent).
            Err(err) if err.is("AlreadyExists") => {}
            Err(err) => {
                tracing::info!("bluetooth: pairing {} failed: {err}", device.address);
                return Err(err.explain());
            }
        }
        tracing::info!("bluetooth: paired {}", device.address);
        if let Err(err) = bluez.trust(&device.path).await {
            tracing::warn!("bluetooth: cannot trust {}: {err}", device.address);
        }
        match bluez.connect(&device.path).await {
            Ok(()) => Ok(true),
            Err(err) => {
                // Paired all the same: the tile connects it later.
                tracing::info!(
                    "bluetooth: paired {} but cannot connect it: {err}",
                    device.address
                );
                Ok(false)
            }
        }
    }

    /// Whether `path` is the device strata is pairing.
    fn ours(&self, path: &str) -> Option<PairingView> {
        let inner = self.lock();
        inner
            .pairing
            .as_ref()
            .filter(|p| p.path == path)
            .map(|p| p.view.clone())
    }

    /// One request that needs an answer, to its end (see the module docs).
    pub async fn ask(&self, path: &str, ask: Ask) -> Result<Reply, Refusal> {
        let Some(pairing) = self.ours(path) else {
            tracing::info!("bluetooth: refused a request for a pairing strata did not start");
            return Err(Refusal::Rejected("not a pairing strata started".into()));
        };
        let (kind, code) = match ask {
            Ask::Confirm(passkey) => ("confirm", Some(six(passkey))),
            Ask::Authorize => ("authorize", None),
            Ask::Pin => ("pin", None),
            Ask::Passkey => ("passkey", None),
        };
        let (shown_tx, shown_rx) = oneshot::channel();
        let (answer_tx, answer_rx) = oneshot::channel();
        let id = self.put(&pairing, kind, code, None, Some(shown_tx), Some(answer_tx));
        let _guard = RequestGuard { agent: self, id };
        tracing::info!(
            "bluetooth: {kind} requested for {} (request {id})",
            pairing.address
        );

        match tokio::time::timeout(SHOWN_TIMEOUT, shown_rx).await {
            Ok(Ok(())) => {}
            // The request was replaced or cancelled before it was shown.
            Ok(Err(_)) => return Err(Refusal::Canceled("cancelled".into())),
            Err(_) => {
                tracing::warn!("bluetooth: no shell showed request {id}; rejecting it");
                return Err(Refusal::Rejected("no shell showed the request".into()));
            }
        }
        let answer = match answer_rx.await {
            Ok(a) => a,
            Err(_) => {
                tracing::info!("bluetooth: request {id} cancelled");
                return Err(Refusal::Canceled("cancelled".into()));
            }
        };
        let reply = match (ask, answer) {
            (Ask::Confirm(_) | Ask::Authorize, Answer::Yes) => Reply::Yes,
            (Ask::Pin, Answer::Typed(secret)) => Reply::Pin(Pin(secret)),
            (Ask::Passkey, Answer::Typed(secret)) => match parse_passkey(secret.as_str()) {
                Some(n) => Reply::Passkey(n),
                None => return Err(Refusal::Rejected("not a passkey".into())),
            },
            _ => return Err(Refusal::Rejected("not an answer to this request".into())),
        };
        tracing::info!("bluetooth: request {id} answered");
        Ok(reply)
    }

    /// A code BlueZ shows for strata's pairing; a new `DisplayPasskey` for
    /// the same pairing (another key typed) changes it in place. False when
    /// the pairing is not strata's.
    pub fn show(&self, path: &str, show: Show) -> bool {
        let Some(pairing) = self.ours(path) else {
            tracing::info!("bluetooth: refused a code for a pairing strata did not start");
            return false;
        };
        let (kind, code, entered) = match show {
            Show::Passkey { passkey, entered } => ("displayPasskey", six(passkey), Some(entered)),
            Show::Pin(pin) => ("displayPin", pin, None),
        };
        {
            let mut inner = self.lock();
            if let Some(p) = inner.request.as_mut() {
                if p.answer.is_none() && p.view.kind == kind && p.view.address == pairing.address {
                    p.view.code = Some(code);
                    p.view.entered = entered;
                    self.publish(&inner);
                    return true;
                }
            }
        }
        self.put(&pairing, kind, Some(code), entered, None, None);
        true
    }

    /// Puts a request in the part, replacing any other (BlueZ asks one
    /// thing at a time; a request it replaced is over).
    fn put(
        &self,
        pairing: &PairingView,
        kind: &'static str,
        code: Option<String>,
        entered: Option<u16>,
        shown: Option<oneshot::Sender<()>>,
        answer: Option<oneshot::Sender<Answer>>,
    ) -> u64 {
        let mut inner = self.lock();
        inner.next += 1;
        let id = inner.next;
        inner.request = Some(Pending {
            view: RequestView {
                id,
                kind,
                address: pairing.address.clone(),
                name: pairing.name.clone(),
                icon: pairing.icon.clone(),
                code,
                entered,
                since: now_ms(),
            },
            shown,
            answer,
        });
        self.publish(&inner);
        id
    }

    /// BlueZ's `Cancel`: the request up is over.
    pub fn bluez_cancel(&self) {
        let mut inner = self.lock();
        if inner.request.take().is_some() {
            tracing::info!("bluetooth: BlueZ cancelled the request");
            self.publish(&inner);
        }
    }

    /// `AuthorizeService`: allowed only for the device being paired. BlueZ
    /// asks only for a device that is not trusted, and strata trusts what
    /// it pairs, so one asking otherwise was untrusted on purpose (or
    /// paired elsewhere without trust): not strata's to allow unasked.
    pub fn authorize_service(&self, path: &str) -> bool {
        self.ours(path).is_some()
    }

    /// The shell shows request `id`. False when it is gone.
    pub fn shown(&self, id: u64) -> bool {
        let mut inner = self.lock();
        match inner.request.as_mut() {
            Some(p) if p.view.id == id => {
                if let Some(tx) = p.shown.take() {
                    let _ = tx.send(());
                }
                true
            }
            _ => false,
        }
    }

    fn answer(&self, id: u64, answer: Answer, kinds: &[&str]) -> bool {
        let mut inner = self.lock();
        match inner.request.as_mut() {
            Some(p) if p.view.id == id && kinds.contains(&p.view.kind) => match p.answer.take() {
                Some(tx) => tx.send(answer).is_ok(),
                None => false,
            },
            _ => false,
        }
    }

    /// The user said yes to request `id` (a code that matches, or pairing
    /// without one). False when it is gone or asks for something typed.
    pub fn confirm(&self, id: u64) -> bool {
        self.answer(id, Answer::Yes, &["confirm", "authorize"])
    }

    /// The PIN or passkey the user typed for request `id`. One BlueZ would
    /// not take is refused here, so it can be typed again.
    pub fn respond(&self, id: u64, secret: Secret) -> Responded {
        let kind = match self.lock().request.as_ref() {
            Some(p) if p.view.id == id => p.view.kind,
            _ => return Responded::Gone,
        };
        match kind {
            "pin" if !valid_pin(secret.as_str()) => {
                return Responded::Invalid("a PIN is 1 to 16 characters")
            }
            "passkey" if parse_passkey(secret.as_str()).is_none() => {
                return Responded::Invalid("a passkey is up to 6 digits")
            }
            _ => {}
        }
        if self.answer(id, Answer::Typed(secret), &["pin", "passkey"]) {
            Responded::Sent
        } else {
            Responded::Gone
        }
    }

    /// The user called the pairing off: the request up is rejected, and
    /// BlueZ is asked to stop pairing. True if there was anything to stop.
    pub async fn cancel(&self) -> bool {
        let (path, bluez, had_request) = {
            let mut inner = self.lock();
            // Dropping the answer's sender ends the request call.
            let had_request = inner.request.take().is_some();
            if had_request {
                self.publish(&inner);
            }
            (
                inner.pairing.as_ref().map(|p| p.path.clone()),
                inner.bluez.clone(),
                had_request,
            )
        };
        let Some(path) = path else {
            return had_request;
        };
        if let Some(bluez) = bluez {
            if let Err(err) = bluez.cancel_pairing(&path).await {
                // Already over, most likely.
                tracing::debug!("bluetooth: cannot cancel the pairing: {err}");
            }
        }
        tracing::info!("bluetooth: pairing cancelled");
        true
    }
}

/// A passkey typed by the user: one to six digits.
pub fn parse_passkey(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() || text.len() > 6 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// A legacy PIN as BlueZ takes it: 1 to 16 printable characters.
pub fn valid_pin(text: &str) -> bool {
    !text.is_empty() && text.len() <= 16 && text.chars().all(|c| !c.is_control())
}
