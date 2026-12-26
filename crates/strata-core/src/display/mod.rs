//! Temporary display changes and the keyboard layout (#439).
//!
//! strata sets no monitor or input settings: those are the Hyprland
//! config's. This is the one exception, and it is temporary. From the
//! palette a monitor can mirror another, go left or right of the others,
//! take another scale, or turn off, until it is unplugged. Each change is a
//! monitor rule on `desc:` (make, model and serial), so it follows the screen
//! and not the port (two plugged-in screens with the same description, no
//! serial among them, are named by their connectors instead). A rule set at
//! run time stays in Hyprland until the config reloads, so when the monitor
//! goes, strata sets its rule to the preferred mode, placed automatically,
//! at the scale it had before strata's first change: the next time it is
//! plugged in it comes up as a new screen would, until the config reloads.
//! A later projector is another screen with its own description, and is
//! never affected. A reload
//! (a home-manager switch) drops every rule strata set, so strata forgets
//! them too. Nothing is written anywhere: strata-core restarting forgets
//! them as well, and the rules stay as they are until the monitor goes or
//! the config reloads.
//!
//! The keyboard: which of the main keyboard's configured layouts is active,
//! followed from Hyprland's `activelayout` event, and a switch to another
//! (`switchxkblayout all <index>`). Only with more than one layout set.
//!
//! The parts: `display` (every monitor plugged in, and strata's change to
//! each) and `keyboard`. See docs/protocol.md.

pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::mpsc;

use crate::clipboard::Copier;
use crate::config::DispatchSyntax;
use crate::hypr::events::Signal;
use crate::hypr::{self, Hypr, Keyboard, Monitor};
use crate::state::StateHub;

pub const DISPLAY_PART: &str = "display";
pub const KEYBOARD_PART: &str = "keyboard";

/// Events after which the monitors or the layout may have changed: each
/// starts a read, after [`DEBOUNCE`] (`switchxkblayout all` sends one
/// `activelayout` per keyboard).
const EVENTS: &[&str] = &[
    "monitoraddedv2",
    "monitorremovedv2",
    "monitoradded",
    "monitorremoved",
    "activelayout",
    "configreloaded",
];

const DEBOUNCE: Duration = Duration::from_millis(150);

/// The smallest and largest scale the palette may set.
const MIN_SCALE: f64 = 0.25;
const MAX_SCALE: f64 = 4.0;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What strata needs from Hyprland. Behind a trait so tests need no
/// compositor. Errors are said for the user.
pub trait Compositor: Send + Sync {
    /// Every monitor plugged in, those turned off included.
    fn monitors(&self) -> BoxFuture<'_, Result<Vec<Monitor>, String>>;
    fn keyboards(&self) -> BoxFuture<'_, Result<Vec<Keyboard>, String>>;
    fn set_rule<'a>(&'a self, rule: &'a Rule) -> BoxFuture<'a, Result<(), String>>;
    /// Keyboard `device` (its name) to layout `index`.
    fn switch_layout<'a>(
        &'a self,
        device: &'a str,
        index: usize,
    ) -> BoxFuture<'a, Result<(), String>>;
}

/// A monitor rule, as strata sets it.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// `desc:<make model serial>`, or the connector for a screen with no
    /// EDID to name it by.
    pub output: String,
    /// `3840x2160@60.00`.
    pub mode: String,
    /// `0x0`, `auto-right`, `auto-left`, `auto`.
    pub position: String,
    pub scale: f64,
    /// The connector it mirrors.
    pub mirror: Option<String>,
    pub disabled: bool,
}

impl Rule {
    /// The monitor as it is now: what "set back" goes back to.
    #[cfg(test)]
    pub fn of(monitor: &Monitor) -> Self {
        Self::named(monitor, output_of(monitor))
    }

    /// The monitor as it is now, for rule output `output`.
    pub fn named(monitor: &Monitor, output: String) -> Self {
        Self {
            output,
            mode: format!(
                "{}x{}@{:.2}",
                monitor.width, monitor.height, monitor.refresh_rate
            ),
            position: format!("{}x{}", monitor.x, monitor.y),
            scale: if monitor.scale > 0.0 {
                monitor.scale
            } else {
                1.0
            },
            mirror: monitor.mirroring().map(str::to_owned),
            disabled: monitor.disabled,
        }
    }

    /// What the rule becomes once the monitor is unplugged: its preferred
    /// mode, placed automatically, at its scale. Not the position it had,
    /// which may be taken by another screen by the time it comes back.
    pub fn unplugged(&self) -> Self {
        Self {
            output: self.output.clone(),
            mode: "preferred".into(),
            position: "auto".into(),
            scale: self.scale,
            mirror: None,
            disabled: false,
        }
    }

    /// The request that sets it.
    pub fn request(&self, syntax: DispatchSyntax) -> String {
        match syntax {
            DispatchSyntax::Lua => format!("eval hl.monitor({})", self.lua_table()),
            DispatchSyntax::Hyprlang => format!("keyword monitor {}", self.hyprlang()),
        }
    }

    fn lua_table(&self) -> String {
        let output = hypr::lua_str(&self.output);
        if self.disabled {
            return format!("{{ output = {output}, disabled = true }}");
        }
        let mut out = format!(
            "{{ output = {output}, mode = {}, position = {}, scale = {}",
            hypr::lua_str(&self.mode),
            hypr::lua_str(&self.position),
            number(self.scale)
        );
        if let Some(mirror) = &self.mirror {
            out.push_str(&format!(", mirror = {}", hypr::lua_str(mirror)));
        }
        out.push_str(" }");
        out
    }

    /// The hyprlang form: `desc:…, mode, position, scale[, mirror, name]`.
    pub fn hyprlang(&self) -> String {
        if self.disabled {
            return format!("{}, disable", self.output);
        }
        let mut out = format!(
            "{}, {}, {}, {}",
            self.output,
            self.mode,
            self.position,
            number(self.scale)
        );
        if let Some(mirror) = &self.mirror {
            out.push_str(&format!(", mirror, {mirror}"));
        }
        out
    }

    /// The line for `wayland.windowManager.hyprland.settings.monitor`, to
    /// keep it: a Lua config's attribute set or a hyprlang string.
    pub fn nix(&self, syntax: DispatchSyntax) -> String {
        match syntax {
            DispatchSyntax::Hyprlang => nix_str(&self.hyprlang()),
            DispatchSyntax::Lua => {
                let output = nix_str(&self.output);
                if self.disabled {
                    return format!("{{ output = {output}; disabled = true; }}");
                }
                let mut out = format!(
                    "{{ output = {output}; mode = {}; position = {}; scale = {};",
                    nix_str(&self.mode),
                    nix_str(&self.position),
                    number(self.scale)
                );
                if let Some(mirror) = &self.mirror {
                    out.push_str(&format!(" mirror = {};", nix_str(mirror)));
                }
                out.push_str(" }");
                out
            }
        }
    }
}

/// A scale as Hyprland and Nix read it: `1.5`, `2`, at most four places.
fn number(x: f64) -> String {
    let s = format!("{x:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_owned()
}

fn nix_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What a rule names a monitor by: `desc:` and its make, model and serial,
/// or its connector when the EDID has none of them.
pub fn output_of(monitor: &Monitor) -> String {
    let description = monitor.description();
    if description.is_empty() {
        monitor.name.clone()
    } else {
        format!("desc:{description}")
    }
}

/// Where a change puts a monitor.
#[derive(Debug, Clone, PartialEq)]
pub enum Placement {
    /// Mirrors this connector.
    Mirror(String),
    Left,
    Right,
    Off,
}

impl Placement {
    fn word(&self) -> &'static str {
        match self {
            Self::Mirror(_) => "mirror",
            Self::Left => "left",
            Self::Right => "right",
            Self::Off => "off",
        }
    }
}

/// What the caller asks to change; `None` keeps what is there.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// `mirror`, `left`, `right` or `off`.
    pub placement: Option<String>,
    pub scale: Option<f64>,
}

/// strata's change to one monitor.
#[derive(Debug, Clone, PartialEq)]
struct Change {
    /// The monitor before strata's first change.
    original: Rule,
    placement: Option<Placement>,
    scale: Option<f64>,
}

impl Change {
    fn rule(&self) -> Rule {
        let mut rule = self.original.clone();
        rule.disabled = false;
        if let Some(scale) = self.scale {
            rule.scale = scale;
        }
        match &self.placement {
            None => {}
            Some(Placement::Mirror(of)) => {
                rule.mirror = Some(of.clone());
                rule.position = "auto".into();
            }
            Some(Placement::Left) => {
                rule.mirror = None;
                rule.position = "auto-left".into();
            }
            Some(Placement::Right) => {
                rule.mirror = None;
                rule.position = "auto-right".into();
            }
            Some(Placement::Off) => rule.disabled = true,
        }
        rule
    }

    fn json(&self) -> Value {
        let mirror = match &self.placement {
            Some(Placement::Mirror(of)) => Some(of.as_str()),
            _ => None,
        };
        json!({
            "placement": self.placement.as_ref().map(Placement::word),
            "mirror": mirror,
            "scale": self.scale,
        })
    }
}

#[derive(Default)]
struct State {
    connected: bool,
    /// Every monitor plugged in, as last read.
    monitors: Vec<Monitor>,
    /// strata's changes, by the rule's output.
    changes: BTreeMap<String, Change>,
    /// Monitors strata set back while plugged in, by the rule's output:
    /// their rule is strata's snapshot, which still goes when they are
    /// unplugged.
    restored: BTreeMap<String, Rule>,
    /// Every keyboard, and the one whose layouts count.
    keyboards: Vec<Keyboard>,
    keyboard: Option<Keyboard>,
    /// The names seen for the keyboard's layouts, by index (only the active
    /// one's is reported), for the layout string they were seen with.
    names: (String, Vec<Option<String>>),
}

pub struct Display {
    hub: Arc<StateHub>,
    compositor: Arc<dyn Compositor>,
    copier: Arc<dyn Copier>,
    syntax: DispatchSyntax,
    state: Mutex<State>,
    /// Held while a change is applied, so two do not interleave.
    applying: tokio::sync::Mutex<()>,
}

impl Display {
    pub fn new(
        hub: Arc<StateHub>,
        compositor: Arc<dyn Compositor>,
        copier: Arc<dyn Copier>,
        syntax: DispatchSyntax,
    ) -> Arc<Self> {
        let display = Arc::new(Self {
            hub,
            compositor,
            copier,
            syntax,
            state: Mutex::new(State::default()),
            applying: tokio::sync::Mutex::new(()),
        });
        display.publish(&display.state());
        display
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Follows Hyprland's events for the daemon's lifetime.
    pub async fn follow(self: Arc<Self>, mut signals: mpsc::Receiver<Signal>) {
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
                    // `connected` is set once Hyprland answers, in the
                    // refresh, so no empty list is published as the truth.
                    Some(Signal::Connected) => self.refresh().await,
                    Some(Signal::Disconnected) => {
                        // After any change being applied, so it is not
                        // remembered against the rules that went.
                        let _applying = self.applying.lock().await;
                        let mut state = self.state();
                        // Hyprland is going away: its rules go with it.
                        *state = State::default();
                        self.publish(&state);
                    }
                    Some(Signal::Event(event)) => {
                        if event.name == "configreloaded" {
                            // A reload drops every rule set at run time.
                            let _applying = self.applying.lock().await;
                            let mut state = self.state();
                            state.changes.clear();
                            state.restored.clear();
                        }
                        if EVENTS.contains(&event.name.as_str()) && deadline.is_none() {
                            deadline = Some(tokio::time::Instant::now() + DEBOUNCE);
                        }
                    }
                },
                _ = sleep => {
                    deadline = None;
                    self.refresh().await;
                }
            }
        }
    }

    /// Reads the monitors and the keyboard again, and sets back the rule of
    /// any monitor strata changed that is no longer plugged in.
    pub async fn refresh(&self) {
        let _applying = self.applying.lock().await;
        self.refresh_locked().await;
    }

    async fn refresh_locked(&self) {
        let monitors = self.compositor.monitors().await;
        let keyboards = self.compositor.keyboards().await;
        let gone: Vec<(String, Rule)> = {
            let mut state = self.state();
            match monitors {
                Ok(monitors) => {
                    state.connected = true;
                    state.monitors = monitors;
                }
                Err(err) => tracing::warn!("display: cannot read the monitors: {err}"),
            }
            match keyboards {
                Ok(keyboards) => {
                    state.set_keyboard(main_keyboard(keyboards.clone()));
                    state.keyboards = keyboards;
                }
                Err(err) => tracing::warn!("display: cannot read the keyboards: {err}"),
            }
            let present: Vec<String> = state.monitors.iter().map(|m| state.output(m)).collect();
            let mut gone: Vec<(String, Rule)> = Vec::new();
            let changed: Vec<String> = state.changes.keys().cloned().collect();
            for k in changed.into_iter().filter(|k| !present.contains(k)) {
                if let Some(c) = state.changes.remove(&k) {
                    gone.push((k, c.original));
                }
            }
            let restored: Vec<String> = state.restored.keys().cloned().collect();
            for k in restored.into_iter().filter(|k| !present.contains(k)) {
                if let Some(original) = state.restored.remove(&k) {
                    gone.push((k, original));
                }
            }
            gone
        };
        for (output, original) in gone {
            // Gone: the next time this screen is plugged in it comes up as a
            // new one would, without strata's change.
            tracing::info!("display: {output} unplugged; its rule goes back");
            if let Err(err) = self.compositor.set_rule(&original.unplugged()).await {
                tracing::warn!("display: cannot set {output}'s rule back: {err}");
            }
        }
        self.publish(&self.state());
    }

    /// Changes monitor `name` (its connector): its placement, its scale or
    /// both, until it is unplugged.
    pub async fn set(&self, name: &str, request: Request) -> Result<Value, RpcError> {
        if request.placement.is_none() && request.scale.is_none() {
            return Err(RpcError::invalid_params("nothing to change"));
        }
        if let Some(scale) = request.scale {
            if !scale.is_finite() || !(MIN_SCALE..=MAX_SCALE).contains(&scale) {
                return Err(RpcError::invalid_params(format!(
                    "the scale goes from {MIN_SCALE} to {MAX_SCALE}"
                )));
            }
        }
        let _applying = self.applying.lock().await;
        let (output, change) = {
            let state = self.state();
            let monitor = state.monitor(name)?;
            if monitor.disabled {
                return Err(RpcError::invalid_params(
                    "it is turned off: set it back to turn it on",
                ));
            }
            let placement = match request.placement.as_deref() {
                None => None,
                Some("left") => Some(Placement::Left),
                Some("right") => Some(Placement::Right),
                Some("mirror") => {
                    let of = state.other(name).ok_or_else(|| {
                        RpcError::invalid_params("there is no other monitor to mirror")
                    })?;
                    Some(Placement::Mirror(of.name.clone()))
                }
                Some("off") => {
                    if state.other(name).is_none() {
                        return Err(RpcError::invalid_params(
                            "it is the only monitor on: it cannot be turned off",
                        ));
                    }
                    Some(Placement::Off)
                }
                Some(other) => {
                    return Err(RpcError::invalid_params(format!(
                        "unknown placement {other}: mirror, left, right or off"
                    )))
                }
            };
            let output = state.output(monitor);
            let original = state
                .restored
                .get(&output)
                .cloned()
                .unwrap_or_else(|| Rule::named(monitor, output.clone()));
            let mut change = state.changes.get(&output).cloned().unwrap_or(Change {
                original,
                placement: None,
                scale: None,
            });
            if placement.is_some() {
                change.placement = placement;
            }
            if request.scale.is_some() {
                change.scale = request.scale;
            }
            (output, change)
        };
        self.compositor
            .set_rule(&change.rule())
            .await
            .map_err(|e| RpcError::new(strata_ipc::codes::HYPRLAND_FAILED, e))?;
        let value = change.json();
        {
            let mut state = self.state();
            state.restored.remove(&output);
            state.changes.insert(output, change);
        }
        self.refresh_locked().await;
        Ok(value)
    }

    /// Sets monitor `name` back to how it was before strata changed it.
    pub async fn reset(&self, name: &str) -> Result<Value, RpcError> {
        let _applying = self.applying.lock().await;
        let change = {
            let state = self.state();
            let output = state.output(state.monitor(name)?);
            state.changes.get(&output).cloned().map(|c| (output, c))
        };
        let Some((output, change)) = change else {
            return Ok(json!({ "changed": false }));
        };
        self.compositor
            .set_rule(&change.original)
            .await
            .map_err(|e| RpcError::new(strata_ipc::codes::HYPRLAND_FAILED, e))?;
        {
            let mut state = self.state();
            state.changes.remove(&output);
            state.restored.insert(output, change.original);
        }
        self.refresh_locked().await;
        Ok(json!({ "changed": true }))
    }

    /// The Nix line for monitor `name` as it is now, put on the clipboard,
    /// to keep it in the config.
    pub async fn copy_rule(&self, name: &str) -> Result<Value, RpcError> {
        let line = {
            let state = self.state();
            let monitor = state.monitor(name)?;
            let output = state.output(monitor);
            let rule = match state.changes.get(&output) {
                Some(change) => change.rule(),
                None => Rule::named(monitor, output),
            };
            rule.nix(self.syntax)
        };
        self.copier
            .copy("text/plain;charset=utf-8", line.clone().into_bytes())
            .await
            .map_err(RpcError::internal)?;
        Ok(json!({ "line": line }))
    }

    /// Every keyboard to layout `index` of the main keyboard's, or to the
    /// next one without.
    pub async fn set_layout(&self, index: Option<usize>) -> Result<Value, RpcError> {
        let (main, count, active, others) = {
            let state = self.state();
            let keyboard = state.keyboard.as_ref().filter(|k| layouts(k).len() > 1);
            let keyboard = keyboard
                .ok_or_else(|| RpcError::invalid_params("there is only one keyboard layout"))?;
            let others: Vec<(String, usize)> = state
                .keyboards
                .iter()
                .filter(|k| k.name != keyboard.name)
                .map(|k| (k.name.clone(), layouts(k).len()))
                .collect();
            (
                keyboard.name.clone(),
                layouts(keyboard).len(),
                keyboard.active_layout_index,
                others,
            )
        };
        let index = index.unwrap_or((active + 1) % count);
        if index >= count {
            return Err(RpcError::invalid_params(format!(
                "there are {count} layouts, from 0"
            )));
        }
        self.compositor
            .switch_layout(&main, index)
            .await
            .map_err(|e| RpcError::new(strata_ipc::codes::HYPRLAND_FAILED, e))?;
        // Every other keyboard that has that layout: a keyboard with fewer
        // (a YubiKey, a device rule of its own) keeps its own.
        for (name, n) in others.into_iter().filter(|(_, n)| *n > index) {
            if let Err(err) = self.compositor.switch_layout(&name, index).await {
                tracing::warn!("display: cannot switch {name} ({n} layouts): {err}");
            }
        }
        self.refresh().await;
        Ok(json!({ "active": index }))
    }

    fn publish(&self, state: &State) {
        self.hub.set(DISPLAY_PART, state.display_json());
        self.hub.set(KEYBOARD_PART, state.keyboard_json());
    }
}

impl State {
    /// What a rule names `m` by: its description, unless another monitor
    /// plugged in has the same one (two of a model with no serial), when
    /// only the connector tells them apart.
    fn output(&self, m: &Monitor) -> String {
        let description = m.description();
        let twin = !description.is_empty()
            && self
                .monitors
                .iter()
                .any(|o| o.name != m.name && o.description() == description);
        if twin {
            m.name.clone()
        } else {
            output_of(m)
        }
    }

    fn monitor(&self, name: &str) -> Result<&Monitor, RpcError> {
        self.monitors
            .iter()
            .find(|m| m.name == name)
            .ok_or_else(|| RpcError::new(strata_ipc::codes::NOT_FOUND, "no such monitor"))
    }

    /// Another monitor that is on, not mirroring: the focused one first.
    fn other(&self, name: &str) -> Option<&Monitor> {
        let mut others: Vec<&Monitor> = self
            .monitors
            .iter()
            .filter(|m| m.name != name && !m.disabled && m.mirroring().is_none())
            .collect();
        others.sort_by_key(|m| !m.focused);
        others.first().copied()
    }

    fn set_keyboard(&mut self, keyboard: Option<Keyboard>) {
        if let Some(k) = &keyboard {
            let count = layouts(k).len();
            if self.names.0 != k.layout || self.names.1.len() != count {
                self.names = (k.layout.clone(), vec![None; count]);
            }
            if let Some(slot) = self.names.1.get_mut(k.active_layout_index) {
                if !k.active_keymap.is_empty() {
                    *slot = Some(k.active_keymap.clone());
                }
            }
        }
        self.keyboard = keyboard;
    }

    fn display_json(&self) -> Value {
        let monitors: Vec<Value> = self
            .monitors
            .iter()
            .map(|m| {
                json!({
                    "name": m.name,
                    "description": m.description(),
                    "make": m.make,
                    "model": m.model,
                    "width": m.width,
                    "height": m.height,
                    "refreshRate": m.refresh_rate,
                    "scale": m.scale,
                    "x": m.x,
                    "y": m.y,
                    "disabled": m.disabled,
                    "mirrorOf": m.mirroring(),
                    "focused": m.focused,
                    "changed": self.changes.get(&self.output(m)).map(Change::json),
                })
            })
            .collect();
        json!({ "available": self.connected, "monitors": monitors })
    }

    fn keyboard_json(&self) -> Value {
        let Some(k) = self.keyboard.as_ref().filter(|_| self.connected) else {
            return json!({ "layouts": [], "active": 0, "name": "" });
        };
        let variants: Vec<&str> = k.variant.split(',').map(str::trim).collect();
        let list: Vec<Value> = layouts(k)
            .iter()
            .enumerate()
            .map(|(i, code)| {
                json!({
                    "code": code,
                    "variant": variants.get(i).copied().unwrap_or(""),
                    "name": self.names.1.get(i).cloned().flatten(),
                })
            })
            .collect();
        json!({
            "keyboard": k.name,
            "layouts": list,
            "active": k.active_layout_index,
            "name": k.active_keymap,
        })
    }
}

/// A keyboard's layouts: `us,de` is two.
fn layouts(keyboard: &Keyboard) -> Vec<&str> {
    keyboard
        .layout
        .split(',')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

/// The keyboard whose layout counts: the one Hyprland calls main, else the
/// first with more than one layout, else the first.
fn main_keyboard(keyboards: Vec<Keyboard>) -> Option<Keyboard> {
    if let Some(k) = keyboards.iter().find(|k| k.main) {
        return Some(k.clone());
    }
    if let Some(k) = keyboards.iter().find(|k| layouts(k).len() > 1) {
        return Some(k.clone());
    }
    keyboards.into_iter().next()
}

/// The compositor: Hyprland's request socket.
pub struct Hyprland(pub Hypr);

impl Compositor for Hyprland {
    fn monitors(&self) -> BoxFuture<'_, Result<Vec<Monitor>, String>> {
        Box::pin(async move { self.0.monitors_all().await.map_err(|e| e.to_string()) })
    }

    fn keyboards(&self) -> BoxFuture<'_, Result<Vec<Keyboard>, String>> {
        Box::pin(async move { self.0.keyboards().await.map_err(|e| e.to_string()) })
    }

    fn set_rule<'a>(&'a self, rule: &'a Rule) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.0
                .command(&rule.request(self.0.syntax()))
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn switch_layout<'a>(
        &'a self,
        device: &'a str,
        index: usize,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.0
                .command(&format!("switchxkblayout {device} {index}"))
                .await
                .map_err(|e| e.to_string())
        })
    }
}
