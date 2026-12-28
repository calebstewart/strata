//! When the output that was playing went away (#567): the rule, over the
//! outputs crate::capture's graph gives ([`Outputs`]), as a state machine
//! with no I/O, so the tests drive it with graphs and times.
//!
//! An unplug is either:
//!
//! 1. The default sink's node was removed (a USB headset unplugged, a
//!    Bluetooth headset off or out of range, a dock pulled out), and no
//!    sink of the same device took its place within [`WAIT`]: a Bluetooth
//!    profile switch (A2DP to headset and back) removes the node and makes
//!    another on the same device. It is decided sooner once the device is
//!    gone too and WirePlumber has moved the default to another sink.
//! 2. The default sink stayed, but the port it plays to moved off a
//!    headphones or headset port that now says nothing is plugged in (a
//!    laptop's 3.5 mm jack: the same node, another route). Within
//!    [`WAIT`], in case the port's availability comes after the route.
//!
//! Nothing else is: a device connecting, an output picked by hand (the
//! default moves, nothing goes away), a port picked by hand (the old one is
//! still available), a sink that was not the default. Nor is WirePlumber or
//! PipeWire restarting: the `default` metadata goes with WirePlumber
//! ([`Outputs::policy`]), and pw-dump's exit ([`Watch::step`] with `None`)
//! starts afresh. The first outputs after a start only set what is known.

use std::time::Duration;

use tokio::time::Instant;

use crate::capture::Outputs;

/// How long a removed default sink may be replaced by another of its
/// device, or a port's availability may follow its route, before deciding.
pub const WAIT: Duration = Duration::from_millis(500);

/// What went away, for the pill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unplugged {
    /// For people: "Headphones", "WH-1000XM4".
    pub device: String,
    /// A Bluetooth device: "disconnected", not "unplugged".
    pub bluetooth: bool,
}

#[derive(Debug, Clone)]
enum Pending {
    /// The default sink `name`, of `device`, was removed.
    Removed {
        name: String,
        device: u32,
        what: Unplugged,
        until: Instant,
    },
    /// The default sink `sink` moved off `port`.
    Port {
        sink: String,
        port: String,
        what: Unplugged,
        until: Instant,
    },
}

impl Pending {
    fn until(&self) -> Instant {
        match self {
            Pending::Removed { until, .. } | Pending::Port { until, .. } => *until,
        }
    }
}

/// What to do about a pending unplug, given the outputs now.
enum Verdict {
    Fire(Unplugged),
    Cancel,
    Wait,
}

/// The watch: the outputs last seen, and an unplug not yet decided.
#[derive(Debug, Default)]
pub struct Watch {
    last: Option<Outputs>,
    pending: Option<Pending>,
}

impl Watch {
    /// Takes in the outputs now (`None`: pw-dump is not running); an
    /// unplug, if one was just decided.
    pub fn step(&mut self, now: Option<Outputs>, at: Instant) -> Option<Unplugged> {
        let Some(now) = now else {
            self.last = None;
            self.pending = None;
            return None;
        };
        let mut fired = self.settle(&now, at);
        if let Some(last) = &self.last {
            if let Some(pending) = detect(last, &now, at) {
                self.pending = Some(pending);
                // Everything may have come at once (one read of pw-dump's
                // output): decide now if it can be.
                fired = fired.or_else(|| self.settle(&now, at));
            }
        }
        self.last = Some(now);
        fired
    }

    /// When [`Watch::tick`] is due: the end of a pending unplug's wait.
    pub fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref().map(Pending::until)
    }

    /// The wait ended: decide on the outputs last seen.
    pub fn tick(&mut self, at: Instant) -> Option<Unplugged> {
        let last = self.last.clone()?;
        self.settle(&last, at)
    }

    fn settle(&mut self, now: &Outputs, at: Instant) -> Option<Unplugged> {
        let pending = self.pending.as_ref()?;
        match verdict(pending, now, at) {
            Verdict::Fire(what) => {
                self.pending = None;
                Some(what)
            }
            Verdict::Cancel => {
                self.pending = None;
                None
            }
            Verdict::Wait => None,
        }
    }
}

/// A change from `last` to `now` that may be an unplug.
fn detect(last: &Outputs, now: &Outputs, at: Instant) -> Option<Pending> {
    let was = last.default_sink()?;
    let until = at + WAIT;
    match now.sink(&was.name) {
        None => {
            // WirePlumber went: its devices go with it.
            if !now.policy {
                return None;
            }
            let device = last.device(was.device);
            let what = Unplugged {
                device: device
                    .and_then(|d| d.description.clone())
                    .or_else(|| was.port.as_ref().and_then(|p| p.description.clone()))
                    .unwrap_or_else(|| "Audio device".into()),
                bluetooth: device.is_some_and(|d| d.bluetooth),
            };
            Some(Pending::Removed {
                name: was.name.clone(),
                device: was.device,
                what,
                until,
            })
        }
        Some(sink) => {
            let from = was.port.as_ref().filter(|p| p.headphones)?;
            if sink.port.as_ref().map(|p| &p.name) == Some(&from.name) {
                return None;
            }
            Some(Pending::Port {
                sink: was.name.clone(),
                port: from.name.clone(),
                what: Unplugged {
                    device: from
                        .description
                        .clone()
                        .unwrap_or_else(|| "Headphones".into()),
                    bluetooth: false,
                },
                until,
            })
        }
    }
}

fn verdict(pending: &Pending, now: &Outputs, at: Instant) -> Verdict {
    match pending {
        Pending::Removed {
            name,
            device,
            what,
            until,
        } => {
            if !now.policy {
                return Verdict::Cancel;
            }
            // Back, or replaced by another of the device's sinks.
            if now
                .sinks
                .iter()
                .any(|s| &s.name == name || s.device == *device)
            {
                return Verdict::Cancel;
            }
            // The device is gone and WirePlumber has moved on: nothing
            // more can come back.
            let moved = now.default_sink().is_some();
            if (now.device(*device).is_none() && moved) || at >= *until {
                return Verdict::Fire(what.clone());
            }
            Verdict::Wait
        }
        Pending::Port {
            sink,
            port,
            what,
            until,
        } => {
            let Some(s) = now.sink(sink) else {
                return Verdict::Cancel;
            };
            if s.port.as_ref().map(|p| &p.name) == Some(port) {
                return Verdict::Cancel;
            }
            if s.unavailable.contains(port) {
                return Verdict::Fire(what.clone());
            }
            // Still available: the port was picked by hand.
            if at >= *until {
                return Verdict::Cancel;
            }
            Verdict::Wait
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::graph::Graph;
    use serde_json::{json, Value};

    /// The laptop's card (id 62) with its analog sink (72), the default.
    /// `port` is the active output route, `headphones` the headphones
    /// port's availability.
    fn laptop(port: &str, headphones: &str) -> Value {
        let route = |index: u32, name: &str, desc: &str, kind: &str, available: &str| {
            json!({"index": index, "direction": "Output", "name": name, "description": desc,
                   "available": available, "device": 7, "devices": [7],
                   "info": [3, "port.type", kind, "card.profile.port", index.to_string()]})
        };
        let speaker = route(2, "analog-output-speaker", "Speakers", "speaker", "unknown");
        let phones = route(
            3,
            "analog-output-headphones",
            "Headphones",
            "headphones",
            headphones,
        );
        let active = if port == "headphones" {
            phones.clone()
        } else {
            speaker.clone()
        };
        json!([
            {"id": 62, "type": "PipeWire:Interface:Device", "info": {
                "props": {"device.api": "alsa", "device.description": "Built-in Audio", "media.class": "Audio/Device"},
                "params": {"Route": [active], "EnumRoute": [speaker, phones]}}},
            {"id": 72, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
                "media.class": "Audio/Sink", "node.name": "alsa_output.pci.analog-stereo",
                "device.id": 62, "card.profile.device": 7, "priority.session": 1009}}},
        ])
    }

    fn default_is(name: &str) -> Value {
        json!([{"id": 53, "type": "PipeWire:Interface:Metadata",
                "props": {"metadata.name": "default"},
                "metadata": [{"subject": 0, "key": "default.audio.sink", "type": "Spa:String:JSON",
                              "value": {"name": name}}]}])
    }

    /// strata's role loopbacks (nix/media-roles.nix) and a Bluetooth
    /// headset (device 90, sink 91).
    fn extras() -> Value {
        json!([
            {"id": 41, "type": "PipeWire:Interface:Node", "info": {"state": "idle", "props": {
                "media.class": "Audio/Sink", "node.name": "strata.role.media", "node.virtual": true,
                "node.link-group": "loopback-1-8", "priority.session": 0}}},
        ])
    }

    fn headset_device() -> Value {
        json!({"id": 90, "type": "PipeWire:Interface:Device", "info": {"props": {
            "device.api": "bluez5", "device.description": "WH-1000XM4", "media.class": "Audio/Device"}}})
    }

    fn headset_sink(id: u32, profile: &str) -> Value {
        json!({"id": id, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {
            "media.class": "Audio/Sink", "node.name": format!("bluez_output.AA_BB.{profile}"),
            "device.id": 90, "priority.session": 2010}}})
    }

    fn removed(id: u32) -> Value {
        json!({"id": id, "info": null})
    }

    /// A graph, its watch fed the first outputs, and a clock.
    struct Rig {
        graph: Graph,
        watch: Watch,
        at: Instant,
    }

    impl Rig {
        fn new(arrays: &[Value]) -> Self {
            let mut graph = Graph::default();
            for a in arrays {
                graph.apply(a);
            }
            let mut watch = Watch::default();
            let at = Instant::now();
            assert_eq!(
                watch.step(Some(graph.outputs()), at),
                None,
                "the first outputs"
            );
            Self { graph, watch, at }
        }

        /// Folds in `array` after `ms`.
        fn apply(&mut self, ms: u64, array: Value) -> Option<Unplugged> {
            self.at += Duration::from_millis(ms);
            self.graph.apply(&array);
            self.watch.step(Some(self.graph.outputs()), self.at)
        }

        /// Lets `ms` pass, ticking when due.
        fn wait(&mut self, ms: u64) -> Option<Unplugged> {
            let end = self.at + Duration::from_millis(ms);
            match self.watch.deadline() {
                Some(due) if due <= end => {
                    self.at = end;
                    self.watch.tick(due)
                }
                _ => {
                    self.at = end;
                    None
                }
            }
        }
    }

    fn with_headset() -> Rig {
        Rig::new(&[
            laptop("speaker", "no"),
            extras(),
            json!([headset_device(), headset_sink(91, "1")]),
            default_is("bluez_output.AA_BB.1"),
        ])
    }

    fn headset_gone() -> Unplugged {
        Unplugged {
            device: "WH-1000XM4".into(),
            bluetooth: true,
        }
    }

    #[test]
    fn the_graph_gives_device_sinks_only() {
        let rig = with_headset();
        let outputs = rig.graph.outputs();
        assert!(outputs.policy);
        let names: Vec<_> = outputs.sinks.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            ["alsa_output.pci.analog-stereo", "bluez_output.AA_BB.1"]
        );
        assert_eq!(
            outputs.default_sink().map(|s| s.device),
            Some(90),
            "{outputs:?}"
        );
        let laptop = &outputs.sinks[0];
        assert_eq!(
            laptop.port.as_ref().map(|p| p.name.as_str()),
            Some("analog-output-speaker")
        );
        assert_eq!(laptop.unavailable, ["analog-output-headphones"]);
    }

    #[test]
    fn metadata_updates_are_merged_by_key() {
        let mut graph = Graph::default();
        graph.apply(&default_is("a"));
        // Another key changed: the sink stays.
        graph.apply(&json!([{"id": 53, "type": "PipeWire:Interface:Metadata",
            "props": {"metadata.name": "default"},
            "metadata": [{"subject": 0, "key": "default.audio.source", "value": {"name": "mic"}}]}]));
        assert_eq!(graph.outputs().default.as_deref(), Some("a"));
        // An empty update (a key removed, not saying which) changes nothing.
        graph.apply(&json!([{"id": 53, "type": "PipeWire:Interface:Metadata",
            "props": {"metadata.name": "default"}, "metadata": []}]));
        assert_eq!(graph.outputs().default.as_deref(), Some("a"));
        // A value as a JSON string, as pw-metadata may write it.
        graph.apply(&json!([{"id": 53, "type": "PipeWire:Interface:Metadata",
            "props": {"metadata.name": "default"},
            "metadata": [{"subject": 0, "key": "default.audio.sink", "value": "{\"name\": \"b\"}"}]}]));
        assert_eq!(graph.outputs().default.as_deref(), Some("b"));
        // Another metadata object is not the default one.
        graph.apply(&json!([{"id": 54, "type": "PipeWire:Interface:Metadata",
            "props": {"metadata.name": "route-settings"},
            "metadata": [{"subject": 0, "key": "default.audio.sink", "value": {"name": "c"}}]}]));
        assert_eq!(graph.outputs().default.as_deref(), Some("b"));
        graph.apply(&json!([removed(53)]));
        assert!(!graph.outputs().policy);
        assert_eq!(graph.outputs().default, None);
    }

    #[test]
    fn a_bluetooth_headset_going_away_is_decided_once_the_device_is_gone() {
        let mut rig = with_headset();
        assert_eq!(rig.apply(0, json!([removed(91)])), None);
        assert_eq!(
            rig.apply(30, default_is("alsa_output.pci.analog-stereo")),
            None
        );
        assert_eq!(rig.apply(30, json!([removed(90)])), Some(headset_gone()));
        // Once.
        assert_eq!(rig.wait(1000), None);
    }

    #[test]
    fn everything_at_once_is_decided_at_once() {
        let mut rig = with_headset();
        let mut all = vec![removed(91), removed(90)];
        all.extend(
            default_is("alsa_output.pci.analog-stereo")
                .as_array()
                .unwrap()
                .clone(),
        );
        assert_eq!(rig.apply(0, Value::Array(all)), Some(headset_gone()));
    }

    #[test]
    fn a_removed_default_with_its_device_still_there_is_decided_after_the_wait() {
        let mut rig = with_headset();
        assert_eq!(rig.apply(0, json!([removed(91)])), None);
        assert_eq!(rig.wait(WAIT.as_millis() as u64 - 10), None);
        assert_eq!(rig.wait(20), Some(headset_gone()));
    }

    #[test]
    fn a_bluetooth_profile_switch_is_not_an_unplug() {
        let mut rig = with_headset();
        assert_eq!(rig.apply(0, json!([removed(91)])), None);
        assert_eq!(rig.apply(200, json!([headset_sink(95, "2")])), None);
        assert_eq!(rig.apply(10, default_is("bluez_output.AA_BB.2")), None);
        assert_eq!(rig.wait(2000), None);
    }

    #[test]
    fn wireplumber_restarting_is_not_an_unplug() {
        let mut rig = with_headset();
        // Its objects go one by one, the metadata last.
        assert_eq!(rig.apply(0, json!([removed(91)])), None);
        assert_eq!(
            rig.apply(5, json!([removed(90), removed(72), removed(62)])),
            None
        );
        assert_eq!(rig.apply(5, json!([removed(53)])), None);
        assert_eq!(rig.wait(2000), None);
        // Back: a new baseline from what it makes again.
        assert_eq!(
            rig.apply(500, default_is("alsa_output.pci.analog-stereo")),
            None
        );
        assert_eq!(rig.apply(5, laptop("speaker", "no")), None);
        assert_eq!(rig.wait(2000), None);
    }

    #[test]
    fn wireplumber_going_with_the_metadata_first_is_not_an_unplug() {
        let mut rig = with_headset();
        assert_eq!(rig.apply(0, json!([removed(53)])), None);
        assert_eq!(rig.apply(5, json!([removed(91), removed(90)])), None);
        assert_eq!(rig.wait(2000), None);
    }

    #[test]
    fn connecting_a_device_or_picking_an_output_is_not_an_unplug() {
        let mut rig = Rig::new(&[
            laptop("speaker", "no"),
            extras(),
            default_is("alsa_output.pci.analog-stereo"),
        ]);
        // The headset connects, and becomes the default.
        assert_eq!(
            rig.apply(0, json!([headset_device(), headset_sink(91, "1")])),
            None
        );
        assert_eq!(rig.apply(30, default_is("bluez_output.AA_BB.1")), None);
        // Back to the speakers by hand.
        assert_eq!(
            rig.apply(5000, default_is("alsa_output.pci.analog-stereo")),
            None
        );
        assert_eq!(rig.wait(2000), None);
        // The headset goes while it is not the default.
        assert_eq!(rig.apply(0, json!([removed(91), removed(90)])), None);
        assert_eq!(rig.wait(2000), None);
    }

    #[test]
    fn a_virtual_default_is_not_watched() {
        let mut rig = Rig::new(&[
            laptop("speaker", "no"),
            extras(),
            default_is("strata.role.media"),
        ]);
        assert_eq!(rig.apply(0, json!([removed(41)])), None);
        assert_eq!(rig.wait(2000), None);
    }

    #[test]
    fn pulling_headphones_from_the_jack_is_an_unplug() {
        let mut rig = Rig::new(&[
            laptop("headphones", "yes"),
            default_is("alsa_output.pci.analog-stereo"),
        ]);
        let phones = Some(Unplugged {
            device: "Headphones".into(),
            bluetooth: false,
        });
        // Availability first, then the route: decided on the route.
        assert_eq!(rig.apply(0, laptop("headphones", "no")), None);
        assert_eq!(rig.apply(20, laptop("speaker", "no")), phones);
        // Plugged in again, then out, the route first this time.
        assert_eq!(rig.apply(5000, laptop("headphones", "yes")), None);
        assert_eq!(rig.apply(5000, laptop("speaker", "yes")), None);
        assert_eq!(rig.apply(20, laptop("speaker", "no")), phones);
    }

    #[test]
    fn picking_the_speakers_with_headphones_in_is_not_an_unplug() {
        let mut rig = Rig::new(&[
            laptop("headphones", "yes"),
            default_is("alsa_output.pci.analog-stereo"),
        ]);
        assert_eq!(rig.apply(0, laptop("speaker", "yes")), None);
        assert_eq!(rig.wait(2000), None);
        // Availability changing later, after the wait, is not an unplug
        // either: the speakers were already playing.
        assert_eq!(rig.apply(0, laptop("speaker", "no")), None);
    }

    #[test]
    fn pw_dump_stopping_forgets_everything() {
        let mut rig = with_headset();
        assert_eq!(rig.apply(0, json!([removed(91)])), None);
        rig.at += Duration::from_millis(10);
        assert_eq!(rig.watch.step(None, rig.at), None);
        assert_eq!(rig.watch.deadline(), None);
        // Its next run starts afresh: a graph without the headset is no
        // unplug.
        let mut graph = Graph::default();
        graph.apply(&laptop("speaker", "no"));
        graph.apply(&default_is("alsa_output.pci.analog-stereo"));
        assert_eq!(rig.watch.step(Some(graph.outputs()), rig.at), None);
        assert_eq!(rig.watch.tick(rig.at + WAIT * 4), None);
    }
}
