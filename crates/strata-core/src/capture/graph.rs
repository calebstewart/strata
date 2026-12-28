//! PipeWire's graph as `pw-dump --monitor` reports it, and who in it is
//! capturing from a microphone, a camera or the screen.
//!
//! `pw-dump --monitor` prints JSON arrays one after another: the whole
//! graph first, then each change. Every element is a whole object (its
//! `info` complete, not only what changed); a removed one is
//! `{"id": N, "info": null}`. [`Graph::apply`] folds an array in.
//!
//! What counts as capture ([`Graph::uses`]): a running app stream
//! (`Stream/Input/Audio` or `Stream/Input/Video`) linked to a source.
//!
//! - Filter chains (rnnoise, EasyEffects: nodes with a `node.link-group`)
//!   are walked through, never counted: a noise filter reads the mic all
//!   the time, and what matters is who reads the filter.
//! - A stream that reads a sink (desktop audio, a sink's monitor) is not
//!   the mic, and a `stream.monitor` stream (a level meter) is no one
//!   listening.
//! - A video source is a camera by its role or API (`media.role` Camera,
//!   `device.api` v4l2 or libcamera); any other (xdg-desktop-portal-
//!   hyprland's screencast node) is the screen.
//!
//! The graph also keeps the outputs, for pausing media when one goes away
//! (#567, crate::media): the sinks, the audio devices with their routes
//! (ports: Speakers, Headphones), and the `default` metadata's
//! `default.audio.sink`. [`Graph::outputs`] gives them.
//!
//! Unlike the other objects, pw-dump reports a metadata object's changes as
//! deltas: an update lists only the keys that changed, and a removed key
//! comes as an empty list (not saying which). So entries are merged by key,
//! and an empty update changes nothing. A device's params are kept per id
//! (`Route`, `EnumRoute`) for the same reason, in case an update brings
//! only some of them.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

/// What is being captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Screen,
    Camera,
    Mic,
    /// GeoClue says an app is reading the location (#431,
    /// crate::location); never from PipeWire.
    Location,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Screen => "screen",
            Kind::Camera => "camera",
            Kind::Mic => "mic",
            Kind::Location => "location",
        }
    }
}

/// A capture, before its app is named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    /// The capturing process (`application.process.id`).
    pub pid: Option<u32>,
    /// `application.name`.
    pub app_name: Option<String>,
    /// `application.process.binary`.
    pub binary: Option<String>,
    /// The source read, for people ("Laptop Webcam Module").
    pub device: Option<String>,
    /// Every source reached is muted (a mic only).
    pub muted: bool,
}

#[derive(Debug, Clone, Default)]
struct Node {
    state: String,
    props: Map<String, Value>,
    muted: bool,
}

#[derive(Debug, Clone)]
struct Link {
    output: u32,
    input: u32,
}

/// An audio device (an ALSA card, a Bluetooth device), with its routes.
#[derive(Debug, Clone, Default)]
struct Device {
    props: Map<String, Value>,
    /// The active routes (`Route`).
    routes: Vec<Value>,
    /// Every route, with whether it is available (`EnumRoute`).
    all_routes: Vec<Value>,
}

/// The graph's nodes, links and clients, by id.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    nodes: HashMap<u32, Node>,
    links: HashMap<u32, Link>,
    clients: HashMap<u32, Map<String, Value>>,
    devices: HashMap<u32, Device>,
    /// The `default` metadata objects (WirePlumber's; one in practice):
    /// their subject-0 entries, by key.
    defaults: HashMap<u32, HashMap<String, Value>>,
}

/// A device's output port, as a route names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    /// `analog-output-headphones`.
    pub name: String,
    /// For people: "Headphones".
    pub description: Option<String>,
    /// A port headphones or a headset plug into (`port.type`).
    pub headphones: bool,
}

/// A device's sink: a real output, not a filter, a loopback or a virtual
/// sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sink {
    /// `node.name`: what `default.audio.sink` names.
    pub name: String,
    /// The device it belongs to (`device.id`).
    pub device: u32,
    /// The port it plays to now, when the device has routes.
    pub port: Option<Port>,
    /// Its device's output ports that say nothing is plugged in.
    pub unavailable: Vec<String>,
}

/// An audio device, as the outputs need it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDevice {
    pub id: u32,
    /// For people: "WH-1000XM4", "Built-in Audio".
    pub description: Option<String>,
    pub bluetooth: bool,
}

/// The outputs, for crate::media's watch (#567).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outputs {
    /// The `default` metadata exists: WirePlumber is running.
    pub policy: bool,
    /// `default.audio.sink`'s name.
    pub default: Option<String>,
    /// The device sinks, in id order.
    pub sinks: Vec<Sink>,
    /// The audio devices, in id order.
    pub devices: Vec<OutputDevice>,
}

impl Outputs {
    /// The default sink, if it is a device's.
    pub fn default_sink(&self) -> Option<&Sink> {
        let name = self.default.as_deref()?;
        self.sinks.iter().find(|s| s.name == name)
    }

    pub fn sink(&self, name: &str) -> Option<&Sink> {
        self.sinks.iter().find(|s| s.name == name)
    }

    pub fn device(&self, id: u32) -> Option<&OutputDevice> {
        self.devices.iter().find(|d| d.id == id)
    }
}

/// A property as a string: PipeWire gives some as numbers or booleans.
fn prop_str(props: &Map<String, Value>, key: &str) -> Option<String> {
    match props.get(key)? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn prop_u32(props: &Map<String, Value>, key: &str) -> Option<u32> {
    prop_str(props, key)?.parse().ok().filter(|&n| n > 0)
}

/// A property as a number, 0 included (a card's profile device can be 0).
fn prop_index(props: &Map<String, Value>, key: &str) -> Option<u64> {
    prop_str(props, key)?.parse().ok()
}

/// A route's `info`: a count, then keys and values one after another
/// (`[4, "port.type", "headphones", …]`).
fn route_info<'a>(route: &'a Value, key: &str) -> Option<&'a str> {
    let info = route.get("info")?.as_array()?;
    info.get(1..)?
        .chunks(2)
        .find(|kv| kv.first().and_then(Value::as_str) == Some(key))
        .and_then(|kv| kv.get(1)?.as_str())
}

fn is_output(route: &Value) -> bool {
    route.get("direction").and_then(Value::as_str) == Some("Output")
}

fn route_name(route: &Value) -> Option<&str> {
    route.get("name").and_then(Value::as_str)
}

/// A route serves a sink: its `device` (a route's) or `devices` (each of
/// `EnumRoute`'s) is the sink's `card.profile.device`. A sink without one
/// (some Bluetooth devices) is served by every output route.
fn serves(route: &Value, profile_device: Option<u64>) -> bool {
    let Some(want) = profile_device else {
        return true;
    };
    route.get("device").and_then(Value::as_u64) == Some(want)
        || route
            .get("devices")
            .and_then(Value::as_array)
            .is_some_and(|all| all.iter().any(|d| d.as_u64() == Some(want)))
}

/// A metadata value as JSON: pw-dump parses `Spa:String:JSON` values, but
/// a value may still come as the string of one.
fn metadata_json(value: &Value) -> Value {
    match value {
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| value.clone()),
        v => v.clone(),
    }
}

fn prop_true(props: &Map<String, Value>, key: &str) -> bool {
    prop_str(props, key).as_deref() == Some("true")
}

/// Whether the node's `Props` params say it is muted.
fn params_muted(info: &Value) -> bool {
    info.pointer("/params/Props")
        .and_then(Value::as_array)
        .is_some_and(|all| {
            all.iter()
                .any(|p| p.get("mute").and_then(Value::as_bool) == Some(true))
        })
}

impl Graph {
    /// Folds in one of `pw-dump`'s arrays.
    pub fn apply(&mut self, objects: &Value) {
        let Some(objects) = objects.as_array() else {
            return;
        };
        for object in objects {
            let Some(id) = object
                .get("id")
                .and_then(Value::as_u64)
                .and_then(|id| u32::try_from(id).ok())
            else {
                continue;
            };
            let kind = object.get("type").and_then(Value::as_str);
            // A metadata object has no `info`: its entries are beside it.
            if kind == Some("PipeWire:Interface:Metadata") {
                self.apply_metadata(id, object);
                continue;
            }
            let info = object.get("info").filter(|i| !i.is_null());
            let Some(info) = info else {
                self.nodes.remove(&id);
                self.links.remove(&id);
                self.clients.remove(&id);
                self.devices.remove(&id);
                self.defaults.remove(&id);
                continue;
            };
            let props = || {
                info.get("props")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default()
            };
            match kind {
                Some("PipeWire:Interface:Device") => {
                    let device = self.devices.entry(id).or_default();
                    device.props = props();
                    let params = |key| info.pointer(key).and_then(Value::as_array).cloned();
                    if let Some(routes) = params("/params/Route") {
                        device.routes = routes;
                    }
                    if let Some(all) = params("/params/EnumRoute") {
                        device.all_routes = all;
                    }
                }
                Some("PipeWire:Interface:Node") => {
                    self.nodes.insert(
                        id,
                        Node {
                            state: info
                                .get("state")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                            props: props(),
                            muted: params_muted(info),
                        },
                    );
                }
                Some("PipeWire:Interface:Link") => {
                    let end = |key| {
                        info.get(key)
                            .and_then(Value::as_u64)
                            .and_then(|n| u32::try_from(n).ok())
                    };
                    if let (Some(output), Some(input)) =
                        (end("output-node-id"), end("input-node-id"))
                    {
                        self.links.insert(id, Link { output, input });
                    }
                }
                Some("PipeWire:Interface:Client") => {
                    self.clients.insert(id, props());
                }
                _ => {}
            }
        }
    }

    /// Merges a metadata update into the `default` metadata's entries.
    fn apply_metadata(&mut self, id: u32, object: &Value) {
        let name = object
            .pointer("/props/metadata.name")
            .and_then(Value::as_str);
        if name != Some("default") {
            return;
        }
        let entries = self.defaults.entry(id).or_default();
        let updates = object.get("metadata").and_then(Value::as_array);
        for entry in updates.into_iter().flatten() {
            if entry.get("subject").and_then(Value::as_u64) != Some(0) {
                continue;
            }
            let Some(key) = entry.get("key").and_then(Value::as_str) else {
                continue;
            };
            match entry.get("value") {
                None | Some(Value::Null) => {
                    entries.remove(key);
                }
                Some(value) => {
                    entries.insert(key.to_owned(), metadata_json(value));
                }
            }
        }
    }

    /// The outputs: the device sinks, the devices and the default sink.
    pub fn outputs(&self) -> Outputs {
        let default = self
            .defaults
            .values()
            .find_map(|e| e.get("default.audio.sink"))
            .and_then(|v| v.get("name"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let mut ids: Vec<u32> = self.nodes.keys().copied().collect();
        ids.sort_unstable();
        let sinks = ids
            .into_iter()
            .filter_map(|id| {
                let props = &self.nodes[&id].props;
                if self.class(id) != "Audio/Sink"
                    || prop_true(props, "node.virtual")
                    || self.link_group(id).is_some()
                {
                    return None;
                }
                let name = prop_str(props, "node.name")?;
                // strata's role loopbacks (nix/media-roles.nix) are
                // virtual already; never count them in any case.
                if name.starts_with("strata.") {
                    return None;
                }
                let device = prop_u32(props, "device.id")?;
                let profile_device = prop_index(props, "card.profile.device");
                let (port, unavailable) = match self.devices.get(&device) {
                    Some(d) => (
                        d.routes
                            .iter()
                            .find(|r| is_output(r) && serves(r, profile_device))
                            .and_then(|r| {
                                let name = route_name(r)?.to_owned();
                                let kind = route_info(r, "port.type").unwrap_or_default();
                                Some(Port {
                                    headphones: matches!(kind, "headphones" | "headset")
                                        || name.contains("headphones")
                                        || name.contains("headset"),
                                    description: r
                                        .get("description")
                                        .and_then(Value::as_str)
                                        .map(str::to_owned),
                                    name,
                                })
                            }),
                        d.all_routes
                            .iter()
                            .filter(|r| is_output(r) && serves(r, profile_device))
                            .filter(|r| r.get("available").and_then(Value::as_str) == Some("no"))
                            .filter_map(|r| route_name(r).map(str::to_owned))
                            .collect(),
                    ),
                    None => (None, Vec::new()),
                };
                Some(Sink {
                    name,
                    device,
                    port,
                    unavailable,
                })
            })
            .collect();
        let mut devices: Vec<OutputDevice> = self
            .devices
            .iter()
            .filter(|(_, d)| prop_str(&d.props, "media.class").as_deref() == Some("Audio/Device"))
            .map(|(&id, d)| OutputDevice {
                id,
                description: prop_str(&d.props, "device.description")
                    .or_else(|| prop_str(&d.props, "device.alias"))
                    .or_else(|| prop_str(&d.props, "device.name")),
                bluetooth: prop_str(&d.props, "device.api").as_deref() == Some("bluez5"),
            })
            .collect();
        devices.sort_by_key(|d| d.id);
        Outputs {
            policy: !self.defaults.is_empty(),
            default,
            sinks,
            devices,
        }
    }

    fn class(&self, id: u32) -> &str {
        self.nodes
            .get(&id)
            .and_then(|n| n.props.get("media.class"))
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    /// The nodes `id` reads from, in id order (so results are stable).
    fn upstream(&self, id: u32) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .links
            .values()
            .filter(|l| l.input == id)
            .map(|l| l.output)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    fn link_group(&self, id: u32) -> Option<String> {
        self.nodes
            .get(&id)
            .and_then(|n| prop_str(&n.props, "node.link-group"))
    }

    fn description(&self, id: u32) -> Option<String> {
        let props = &self.nodes.get(&id)?.props;
        prop_str(props, "node.description")
            .or_else(|| prop_str(props, "node.nick"))
            .or_else(|| prop_str(props, "node.name"))
    }

    /// The mic sources `id` (a capture stream, or a filter's input) reads,
    /// through filters: for each, whether it is heard muted (a muted node
    /// on the way). `seen` stops a loop.
    fn mics(&self, id: u32, muted: bool, seen: &mut HashSet<u32>, out: &mut Vec<bool>) {
        if !seen.insert(id) {
            return;
        }
        for up in self.upstream(id) {
            let Some(node) = self.nodes.get(&up) else {
                continue;
            };
            let muted = muted || node.muted;
            let class = self.class(up);
            if let Some(group) = self.link_group(up) {
                // A filter's output: go on from its input side.
                let inputs: Vec<u32> = self
                    .nodes
                    .keys()
                    .copied()
                    .filter(|&n| n != up && self.link_group(n).as_ref() == Some(&group))
                    .filter(|&n| self.class(n).starts_with("Stream/Input/Audio"))
                    .collect();
                for input in inputs {
                    self.mics(input, muted, seen, out);
                }
            } else if class.starts_with("Audio/Source") || class == "Audio/Duplex" {
                out.push(muted);
            }
            // Anything else (a sink's monitor, another app's output) is
            // not a microphone.
        }
    }

    fn is_camera(&self, id: u32) -> bool {
        let Some(node) = self.nodes.get(&id) else {
            return false;
        };
        prop_str(&node.props, "media.role").as_deref() == Some("Camera")
            || matches!(
                prop_str(&node.props, "device.api").as_deref(),
                Some("v4l2" | "libcamera")
            )
    }

    /// Who is capturing what, in node id order.
    pub fn uses(&self) -> Vec<Found> {
        let mut ids: Vec<u32> = self.nodes.keys().copied().collect();
        ids.sort_unstable();
        let mut found = Vec::new();
        for id in ids {
            let node = &self.nodes[&id];
            if node.state != "running"
                || self.link_group(id).is_some()
                || prop_true(&node.props, "stream.monitor")
            {
                continue;
            }
            let class = self.class(id);
            let reads = self.upstream(id);
            let (kind, muted) = if class == "Stream/Input/Audio" {
                let mut mics = Vec::new();
                self.mics(id, false, &mut HashSet::new(), &mut mics);
                if mics.is_empty() {
                    continue;
                }
                (Kind::Mic, mics.iter().all(|&m| m))
            } else if class == "Stream/Input/Video" {
                let sources: Vec<u32> = reads
                    .iter()
                    .copied()
                    .filter(|&r| self.class(r).starts_with("Video/Source"))
                    .collect();
                if sources.is_empty() {
                    continue;
                }
                let kind = if sources.iter().any(|&s| self.is_camera(s)) {
                    Kind::Camera
                } else {
                    Kind::Screen
                };
                (kind, false)
            } else {
                continue;
            };
            let client = prop_u32(&node.props, "client.id").and_then(|c| self.clients.get(&c));
            let either = |key: &str| {
                prop_str(&node.props, key).or_else(|| client.and_then(|c| prop_str(c, key)))
            };
            found.push(Found {
                kind,
                pid: either("application.process.id").and_then(|p| p.parse().ok()),
                app_name: either("application.name"),
                binary: either("application.process.binary"),
                device: reads.first().and_then(|&r| self.description(r)),
                muted,
            });
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node(id: u32, state: &str, props: Value) -> Value {
        json!({"id": id, "type": "PipeWire:Interface:Node", "info": {"state": state, "props": props}})
    }

    fn link(id: u32, output: u32, input: u32) -> Value {
        json!({"id": id, "type": "PipeWire:Interface:Link",
               "info": {"output-node-id": output, "input-node-id": input, "state": "active"}})
    }

    /// The graph seen during a Discord call: the mic through an rnnoise
    /// filter chain, read by Discord's WebRTC stream; a webcam idle.
    fn discord_call() -> Graph {
        let mut g = Graph::default();
        g.apply(&json!([
            node(62, "running", json!({"media.class": "Audio/Sink", "node.name": "alsa_output.pci", "device.api": "alsa"})),
            node(63, "running", json!({"media.class": "Audio/Source", "node.name": "alsa_input.pci",
                                       "node.description": "Built-in Audio", "device.api": "alsa"})),
            node(38, "running", json!({"media.class": "Stream/Input/Audio", "node.name": "effect_input.rnnoise",
                                       "node.link-group": "rnnoise", "node.passive": true, "node.virtual": true})),
            node(39, "running", json!({"media.class": "Audio/Source", "node.name": "effect_output.rnnoise",
                                       "node.description": "Noise Canceling Source", "node.link-group": "rnnoise"})),
            node(76, "suspended", json!({"media.class": "Video/Source", "media.role": "Camera",
                                         "node.description": "Laptop Webcam Module (2nd Gen) (V4L2)"})),
            node(91, "running", json!({"media.class": "Stream/Input/Audio", "node.name": "WEBRTC VoiceEngine",
                                       "application.name": "WEBRTC VoiceEngine",
                                       "application.process.binary": ".Discord-wrapped",
                                       "application.process.id": 171611, "client.id": 70})),
            link(100, 63, 38),
            link(101, 39, 91),
        ]));
        g
    }

    #[test]
    fn a_call_through_a_noise_filter_is_the_mic_and_the_filter_is_not() {
        let uses = discord_call().uses();
        assert_eq!(
            uses,
            vec![Found {
                kind: Kind::Mic,
                pid: Some(171611),
                app_name: Some("WEBRTC VoiceEngine".into()),
                binary: Some(".Discord-wrapped".into()),
                device: Some("Noise Canceling Source".into()),
                muted: false,
            }]
        );
    }

    #[test]
    fn the_filter_alone_lights_nothing() {
        let mut g = discord_call();
        g.apply(&json!([{"id": 91, "info": null}, {"id": 101, "info": null}]));
        assert_eq!(g.uses(), vec![]);
    }

    #[test]
    fn a_stream_that_is_not_running_is_not_capture() {
        let mut g = discord_call();
        g.apply(&json!([node(
            91,
            "idle",
            json!({"media.class": "Stream/Input/Audio"})
        )]));
        assert_eq!(g.uses(), vec![]);
    }

    #[test]
    fn a_muted_mic_anywhere_upstream_is_heard_muted() {
        let mut g = discord_call();
        g.apply(
            &json!([{"id": 63, "type": "PipeWire:Interface:Node", "info": {
                "state": "running",
                "props": {"media.class": "Audio/Source", "node.name": "alsa_input.pci"},
                "params": {"Props": [{"volume": 1.0}, {"mute": true}]}
            }}]),
        );
        assert!(g.uses()[0].muted);
    }

    #[test]
    fn desktop_audio_and_level_meters_are_not_the_mic() {
        let mut g = discord_call();
        g.apply(&json!([
            // OBS recording the speakers (a sink's monitor).
            node(
                120,
                "running",
                json!({"media.class": "Stream/Input/Audio", "application.name": "OBS"})
            ),
            link(121, 62, 120),
            // pavucontrol's level meter on the mic.
            node(
                122,
                "running",
                json!({"media.class": "Stream/Input/Audio", "stream.monitor": "true",
                                        "application.name": "PulseAudio Volume Control"})
            ),
            link(123, 63, 122),
        ]));
        let names: Vec<_> = g.uses().into_iter().map(|f| f.app_name).collect();
        assert_eq!(names, vec![Some("WEBRTC VoiceEngine".into())]);
    }

    #[test]
    fn video_from_a_camera_and_from_a_screencast() {
        let mut g = Graph::default();
        g.apply(&json!([
            node(76, "running", json!({"media.class": "Video/Source", "device.api": "v4l2",
                                       "node.description": "Laptop Webcam Module"})),
            node(80, "running", json!({"media.class": "Video/Source", "node.name": "xdph-streaming-80"})),
            node(90, "running", json!({"media.class": "Stream/Input/Video", "client.id": 5})),
            node(92, "running", json!({"media.class": "Stream/Input/Video", "application.name": "Firefox"})),
            {"id": 5, "type": "PipeWire:Interface:Client", "info": {"props": {
                "application.name": "Chromium", "application.process.id": "4242"}}},
            link(95, 76, 90),
            link(96, 80, 92),
        ]));
        let uses = g.uses();
        assert_eq!(uses.len(), 2);
        assert_eq!(uses[0].kind, Kind::Camera);
        // Read from the client when the node does not say.
        assert_eq!(uses[0].pid, Some(4242));
        assert_eq!(uses[0].app_name.as_deref(), Some("Chromium"));
        assert_eq!(uses[0].device.as_deref(), Some("Laptop Webcam Module"));
        assert_eq!(uses[1].kind, Kind::Screen);
        assert_eq!(uses[1].app_name.as_deref(), Some("Firefox"));
        assert_eq!(uses[1].pid, None);
    }

    #[test]
    fn a_filter_loop_ends() {
        let mut g = Graph::default();
        g.apply(&json!([
            node(
                1,
                "running",
                json!({"media.class": "Stream/Input/Audio", "node.link-group": "a"})
            ),
            node(
                2,
                "running",
                json!({"media.class": "Audio/Source", "node.link-group": "a"})
            ),
            node(
                3,
                "running",
                json!({"media.class": "Stream/Input/Audio", "application.name": "x"})
            ),
            link(10, 2, 1),
            link(11, 2, 3),
        ]));
        assert_eq!(g.uses(), vec![]);
    }
}
