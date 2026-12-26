use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::*;
use crate::hypr::events::Event;

#[derive(Default)]
struct Fake {
    monitors: Mutex<Vec<Monitor>>,
    keyboards: Mutex<Vec<Keyboard>>,
    rules: Mutex<Vec<Rule>>,
    switches: Mutex<Vec<(String, usize)>>,
    refuse: Mutex<bool>,
    /// The monitors cannot be read.
    blind: Mutex<bool>,
}

impl Compositor for Fake {
    fn monitors(&self) -> BoxFuture<'_, Result<Vec<Monitor>, String>> {
        Box::pin(async move {
            if *self.blind.lock().unwrap() {
                return Err("no answer".into());
            }
            Ok(self.monitors.lock().unwrap().clone())
        })
    }
    fn keyboards(&self) -> BoxFuture<'_, Result<Vec<Keyboard>, String>> {
        Box::pin(async move { Ok(self.keyboards.lock().unwrap().clone()) })
    }
    fn set_rule<'a>(&'a self, rule: &'a Rule) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if *self.refuse.lock().unwrap() {
                return Err("refused".into());
            }
            self.rules.lock().unwrap().push(rule.clone());
            Ok(())
        })
    }
    fn switch_layout<'a>(
        &'a self,
        device: &'a str,
        index: usize,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.switches
                .lock()
                .unwrap()
                .push((device.to_owned(), index));
            for k in self.keyboards.lock().unwrap().iter_mut() {
                if k.name == device {
                    k.active_layout_index = index;
                    k.active_keymap = ["English (US)", "German", "French"][index].into();
                }
            }
            Ok(())
        })
    }
}

#[derive(Default)]
struct Clip(Mutex<Vec<String>>);

impl Copier for Clip {
    fn copy<'a>(
        &'a self,
        _mime: &'a str,
        data: Vec<u8>,
    ) -> crate::clipboard::BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push(String::from_utf8(data).unwrap());
            Ok(())
        })
    }
    fn clear(&self) -> crate::clipboard::BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

fn monitor(name: &str, model: &str, serial: &str, x: i32, focused: bool) -> Monitor {
    serde_json::from_value(json!({
        "id": 0, "name": name, "make": "Make", "model": model, "serial": serial,
        "width": 1920, "height": 1080, "refreshRate": 60.0, "scale": 1.25,
        "x": x, "y": 0, "focused": focused, "mirrorOf": "none",
    }))
    .unwrap()
}

fn laptop() -> Monitor {
    monitor("eDP-1", "Panel", "", 0, true)
}

fn projector() -> Monitor {
    monitor("HDMI-A-1", "EB-W49", "X1", 1536, false)
}

fn keyboard(layout: &str) -> Keyboard {
    Keyboard {
        name: "at-keyboard".into(),
        layout: layout.into(),
        variant: ",nodeadkeys".into(),
        active_layout_index: 0,
        active_keymap: "English (US)".into(),
        main: true,
    }
}

struct Setup {
    hub: Arc<StateHub>,
    fake: Arc<Fake>,
    clip: Arc<Clip>,
    display: Arc<Display>,
}

async fn setup(monitors: Vec<Monitor>, syntax: DispatchSyntax) -> Setup {
    let hub = Arc::new(StateHub::new());
    let fake = Arc::new(Fake::default());
    *fake.monitors.lock().unwrap() = monitors;
    *fake.keyboards.lock().unwrap() = vec![keyboard("us,de")];
    let clip = Arc::new(Clip::default());
    let display = Display::new(hub.clone(), fake.clone(), clip.clone(), syntax);
    display.refresh().await;
    Setup {
        hub,
        fake,
        clip,
        display,
    }
}

fn part(hub: &StateHub, name: &str) -> Value {
    hub.snapshot().parts.get(name).cloned().unwrap()
}

fn set(placement: &str) -> Request {
    Request {
        placement: Some(placement.into()),
        scale: None,
    }
}

// ---- Rules ----

#[test]
fn a_rule_renders_for_each_syntax() {
    let mut rule = Rule::of(&projector());
    assert_eq!(rule.output, "desc:Make EB-W49 X1");
    assert_eq!(
        rule.request(DispatchSyntax::Hyprlang),
        "keyword monitor desc:Make EB-W49 X1, 1920x1080@60.00, 1536x0, 1.25"
    );
    rule.mirror = Some("eDP-1".into());
    rule.position = "auto".into();
    assert_eq!(
        rule.request(DispatchSyntax::Lua),
        r#"eval hl.monitor({ output = "desc:Make EB-W49 X1", mode = "1920x1080@60.00", position = "auto", scale = 1.25, mirror = "eDP-1" })"#
    );
    assert_eq!(
        rule.nix(DispatchSyntax::Lua),
        r#"{ output = "desc:Make EB-W49 X1"; mode = "1920x1080@60.00"; position = "auto"; scale = 1.25; mirror = "eDP-1"; }"#
    );
    assert_eq!(
        rule.nix(DispatchSyntax::Hyprlang),
        r#""desc:Make EB-W49 X1, 1920x1080@60.00, auto, 1.25, mirror, eDP-1""#
    );
    rule.disabled = true;
    assert_eq!(
        rule.request(DispatchSyntax::Lua),
        r#"eval hl.monitor({ output = "desc:Make EB-W49 X1", disabled = true })"#
    );
    assert_eq!(rule.hyprlang(), "desc:Make EB-W49 X1, disable");
}

#[test]
fn a_screen_without_an_edid_is_named_by_its_port() {
    let mut m = projector();
    m.make.clear();
    m.model.clear();
    m.serial.clear();
    assert_eq!(output_of(&m), "HDMI-A-1");
}

#[test]
fn scales_print_short() {
    assert_eq!(number(1.0), "1");
    assert_eq!(number(1.5), "1.5");
    assert_eq!(number(1.333333), "1.3333");
}

#[test]
fn nix_strings_cannot_interpolate() {
    assert_eq!(nix_str(r#"a"b${c}"#), r#""a\"b\${c}""#);
}

// ---- Changes ----

#[tokio::test]
async fn mirror_mirrors_the_focused_monitor() {
    let s = setup(vec![laptop(), projector()], DispatchSyntax::Lua).await;
    s.display.set("HDMI-A-1", set("mirror")).await.unwrap();
    let rules = s.fake.rules.lock().unwrap().clone();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].output, "desc:Make EB-W49 X1");
    assert_eq!(rules[0].mirror.as_deref(), Some("eDP-1"));
    // Its mode and scale are kept.
    assert_eq!(rules[0].mode, "1920x1080@60.00");
    assert_eq!(rules[0].scale, 1.25);
    let display = part(&s.hub, DISPLAY_PART);
    assert_eq!(display["monitors"][1]["changed"]["placement"], "mirror");
    assert_eq!(display["monitors"][1]["changed"]["mirror"], "eDP-1");
    assert_eq!(display["monitors"][0]["changed"], Value::Null);
}

#[tokio::test]
async fn changes_add_up() {
    let s = setup(vec![laptop(), projector()], DispatchSyntax::Lua).await;
    s.display.set("HDMI-A-1", set("mirror")).await.unwrap();
    s.display
        .set(
            "HDMI-A-1",
            Request {
                placement: None,
                scale: Some(2.0),
            },
        )
        .await
        .unwrap();
    s.display.set("HDMI-A-1", set("left")).await.unwrap();
    let rules = s.fake.rules.lock().unwrap().clone();
    assert_eq!(rules[1].scale, 2.0);
    assert_eq!(rules[1].mirror.as_deref(), Some("eDP-1"));
    // Left ends the mirror and keeps the scale.
    assert_eq!(rules[2].position, "auto-left");
    assert_eq!(rules[2].mirror, None);
    assert_eq!(rules[2].scale, 2.0);
}

#[tokio::test]
async fn reset_sets_the_rule_back() {
    let s = setup(vec![laptop(), projector()], DispatchSyntax::Lua).await;
    s.display.set("HDMI-A-1", set("right")).await.unwrap();
    let out = s.display.reset("HDMI-A-1").await.unwrap();
    assert_eq!(out["changed"], true);
    let rules = s.fake.rules.lock().unwrap().clone();
    assert_eq!(rules[1], Rule::of(&projector()));
    assert_eq!(
        part(&s.hub, DISPLAY_PART)["monitors"][1]["changed"],
        Value::Null
    );
    // Nothing to set back: nothing is sent.
    let out = s.display.reset("HDMI-A-1").await.unwrap();
    assert_eq!(out["changed"], false);
    assert_eq!(s.fake.rules.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn unplugging_forgets_the_change_and_sets_the_rule_back() {
    let s = setup(vec![laptop(), projector()], DispatchSyntax::Lua).await;
    s.display.set("HDMI-A-1", set("mirror")).await.unwrap();
    s.fake
        .monitors
        .lock()
        .unwrap()
        .retain(|m| m.name != "HDMI-A-1");
    s.display.refresh().await;
    let rules = s.fake.rules.lock().unwrap().clone();
    assert_eq!(rules.len(), 2);
    // Placed automatically, at its scale: not pinned where it was.
    assert_eq!(rules[1], Rule::of(&projector()).unplugged());
    assert_eq!(rules[1].position, "auto");
    assert_eq!(rules[1].mode, "preferred");
    assert_eq!(rules[1].scale, 1.25);
    assert_eq!(rules[1].mirror, None);
    // Plugged in again: with no change of strata's.
    s.fake.monitors.lock().unwrap().push(projector());
    s.display.refresh().await;
    assert_eq!(s.fake.rules.lock().unwrap().len(), 2);
    assert_eq!(
        part(&s.hub, DISPLAY_PART)["monitors"][1]["changed"],
        Value::Null
    );
}

#[tokio::test]
async fn a_monitor_turned_off_is_still_plugged_in() {
    let s = setup(vec![laptop(), projector()], DispatchSyntax::Lua).await;
    s.display.set("HDMI-A-1", set("off")).await.unwrap();
    assert!(s.fake.rules.lock().unwrap()[0].disabled);
    // Hyprland lists it as disabled, and sends monitorremoved.
    s.fake.monitors.lock().unwrap()[1].disabled = true;
    s.display.refresh().await;
    assert_eq!(s.fake.rules.lock().unwrap().len(), 1);
    let display = part(&s.hub, DISPLAY_PART);
    assert_eq!(display["monitors"][1]["changed"]["placement"], "off");
    assert_eq!(display["monitors"][1]["disabled"], true);
    // Turned on again by resetting it.
    s.display.reset("HDMI-A-1").await.unwrap();
    assert!(!s.fake.rules.lock().unwrap()[1].disabled);
}

#[tokio::test]
async fn the_only_monitor_cannot_go_off_or_mirror() {
    let s = setup(vec![laptop()], DispatchSyntax::Lua).await;
    assert!(s.display.set("eDP-1", set("off")).await.is_err());
    assert!(s.display.set("eDP-1", set("mirror")).await.is_err());
    assert!(s.display.set("eDP-1", set("sideways")).await.is_err());
    assert!(s.display.set("DP-9", set("left")).await.is_err());
    assert!(s
        .display
        .set(
            "eDP-1",
            Request {
                placement: None,
                scale: Some(9.0)
            }
        )
        .await
        .is_err());
    assert!(s.display.set("eDP-1", Request::default()).await.is_err());
    assert!(s.fake.rules.lock().unwrap().is_empty());
    // A scale alone is fine.
    s.display
        .set(
            "eDP-1",
            Request {
                placement: None,
                scale: Some(1.5),
            },
        )
        .await
        .unwrap();
    assert_eq!(s.fake.rules.lock().unwrap()[0].output, "desc:Make Panel");
}

#[tokio::test]
async fn a_refused_rule_changes_nothing() {
    let s = setup(vec![laptop(), projector()], DispatchSyntax::Lua).await;
    *s.fake.refuse.lock().unwrap() = true;
    assert!(s.display.set("HDMI-A-1", set("mirror")).await.is_err());
    assert_eq!(
        part(&s.hub, DISPLAY_PART)["monitors"][1]["changed"],
        Value::Null
    );
}

#[tokio::test]
async fn copy_rule_copies_the_nix_line() {
    let s = setup(vec![laptop(), projector()], DispatchSyntax::Hyprlang).await;
    s.display.set("HDMI-A-1", set("right")).await.unwrap();
    let out = s.display.copy_rule("HDMI-A-1").await.unwrap();
    let line = r#""desc:Make EB-W49 X1, 1920x1080@60.00, auto-right, 1.25""#;
    assert_eq!(out["line"], line);
    assert_eq!(s.clip.0.lock().unwrap().clone(), vec![line.to_owned()]);
}

#[tokio::test]
async fn a_reload_forgets_every_change() {
    let s = setup(vec![laptop(), projector()], DispatchSyntax::Lua).await;
    s.display.set("HDMI-A-1", set("mirror")).await.unwrap();
    let (tx, rx) = mpsc::channel(8);
    let task = tokio::spawn(s.display.clone().follow(rx));
    tx.send(Signal::Event(Event {
        name: "configreloaded".into(),
        data: String::new(),
    }))
    .await
    .unwrap();
    tokio::time::sleep(DEBOUNCE * 3).await;
    assert_eq!(
        part(&s.hub, DISPLAY_PART)["monitors"][1]["changed"],
        Value::Null
    );
    // Hyprland dropped the rule itself: nothing is set back.
    assert_eq!(s.fake.rules.lock().unwrap().len(), 1);
    task.abort();
}

// ---- The keyboard ----

#[tokio::test]
async fn the_keyboard_part_names_the_layouts() {
    let s = setup(vec![laptop()], DispatchSyntax::Lua).await;
    let k = part(&s.hub, KEYBOARD_PART);
    assert_eq!(k["active"], 0);
    assert_eq!(k["name"], "English (US)");
    assert_eq!(k["layouts"][0]["code"], "us");
    assert_eq!(k["layouts"][0]["name"], "English (US)");
    assert_eq!(k["layouts"][1]["code"], "de");
    assert_eq!(k["layouts"][1]["variant"], "nodeadkeys");
    // Not seen yet.
    assert_eq!(k["layouts"][1]["name"], Value::Null);

    // The next one, then a given one.
    s.display.set_layout(None).await.unwrap();
    assert_eq!(
        *s.fake.switches.lock().unwrap(),
        vec![("at-keyboard".to_owned(), 1)]
    );
    let k = part(&s.hub, KEYBOARD_PART);
    assert_eq!(k["active"], 1);
    assert_eq!(k["name"], "German");
    // Both names are known now.
    assert_eq!(k["layouts"][0]["name"], "English (US)");
    assert_eq!(k["layouts"][1]["name"], "German");
    s.display.set_layout(Some(0)).await.unwrap();
    assert!(s.display.set_layout(Some(2)).await.is_err());
}

#[tokio::test]
async fn one_layout_offers_no_switch() {
    let s = setup(vec![laptop()], DispatchSyntax::Lua).await;
    *s.fake.keyboards.lock().unwrap() = vec![keyboard("us")];
    s.display.refresh().await;
    assert_eq!(
        part(&s.hub, KEYBOARD_PART)["layouts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(s.display.set_layout(None).await.is_err());
    assert!(s.fake.switches.lock().unwrap().is_empty());
}

#[test]
fn the_main_keyboard_wins() {
    let mut plain = keyboard("us");
    plain.main = false;
    plain.name = "mouse".into();
    let mut two = keyboard("us,de");
    two.main = false;
    two.name = "moonlander".into();
    assert_eq!(
        main_keyboard(vec![plain.clone(), two.clone()])
            .unwrap()
            .name,
        "moonlander"
    );
    let mut main = keyboard("fr");
    main.name = "laptop".into();
    assert_eq!(main_keyboard(vec![two, main]).unwrap().name, "laptop");
    assert_eq!(main_keyboard(vec![plain]).unwrap().name, "mouse");
    assert!(main_keyboard(vec![]).is_none());
}

#[test]
fn parses_hyprland_057_devices() {
    // Trimmed from `hyprctl -j devices` on Hyprland 0.57.2.
    let json = r#"{"mice": [], "keyboards": [{
        "address": "0x60d596cfb280", "name": "apple-inc.-magic-keyboard-with-touch-id",
        "rules": "", "model": "", "layout": "us,de", "variant": "", "options": "",
        "active_layout_index": 1, "active_keymap": "German", "capsLock": false,
        "numLock": false, "main": true
    }]}"#;
    let devices: crate::hypr::Devices = serde_json::from_str(json).unwrap();
    let k = &devices.keyboards[0];
    assert_eq!(k.active_layout_index, 1);
    assert_eq!(k.active_keymap, "German");
    assert!(k.main);
    assert_eq!(layouts(k), vec!["us", "de"]);
}

// ---- What review found ----

#[tokio::test]
async fn twins_are_named_by_their_ports() {
    let mut a = monitor("DP-1", "M24", "", 0, true);
    let mut b = monitor("DP-2", "M24", "", 1920, false);
    a.serial.clear();
    b.serial.clear();
    let s = setup(vec![a, b], DispatchSyntax::Lua).await;
    s.display.set("DP-2", set("off")).await.unwrap();
    let rules = s.fake.rules.lock().unwrap().clone();
    // Not `desc:Make M24`, which would turn both off.
    assert_eq!(rules[0].output, "DP-2");
    let display = part(&s.hub, DISPLAY_PART);
    assert_eq!(display["monitors"][0]["changed"], Value::Null);
    assert_eq!(display["monitors"][1]["changed"]["placement"], "off");
}

#[tokio::test]
async fn a_monitor_turned_off_takes_no_other_change() {
    let mut off = projector();
    off.disabled = true;
    let s = setup(vec![laptop(), off], DispatchSyntax::Lua).await;
    let scale = Request {
        placement: None,
        scale: Some(1.5),
    };
    assert!(s.display.set("HDMI-A-1", scale).await.is_err());
    assert!(s.display.set("HDMI-A-1", set("left")).await.is_err());
    assert!(s.fake.rules.lock().unwrap().is_empty());
}

#[tokio::test]
async fn set_back_then_unplugged_is_not_left_pinned() {
    let s = setup(vec![laptop(), projector()], DispatchSyntax::Lua).await;
    s.display.set("HDMI-A-1", set("mirror")).await.unwrap();
    s.display.reset("HDMI-A-1").await.unwrap();
    s.fake
        .monitors
        .lock()
        .unwrap()
        .retain(|m| m.name != "HDMI-A-1");
    s.display.refresh().await;
    let rules = s.fake.rules.lock().unwrap().clone();
    assert_eq!(rules.len(), 3);
    assert_eq!(rules[2], Rule::of(&projector()).unplugged());
    // Once.
    s.display.refresh().await;
    assert_eq!(s.fake.rules.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn a_change_after_set_back_goes_back_to_the_first_snapshot() {
    let s = setup(vec![laptop(), projector()], DispatchSyntax::Lua).await;
    s.display.set("HDMI-A-1", set("right")).await.unwrap();
    s.display.reset("HDMI-A-1").await.unwrap();
    s.display.set("HDMI-A-1", set("left")).await.unwrap();
    s.display.reset("HDMI-A-1").await.unwrap();
    let rules = s.fake.rules.lock().unwrap().clone();
    assert_eq!(rules[3], Rule::of(&projector()));
}

#[tokio::test]
async fn keyboards_with_fewer_layouts_keep_theirs() {
    let s = setup(vec![laptop()], DispatchSyntax::Lua).await;
    let mut yubikey = keyboard("us");
    yubikey.name = "yubikey".into();
    yubikey.main = false;
    let mut moonlander = keyboard("us,de,fr");
    moonlander.name = "moonlander".into();
    moonlander.main = false;
    *s.fake.keyboards.lock().unwrap() = vec![keyboard("us,de,fr"), yubikey, moonlander];
    s.display.refresh().await;
    s.display.set_layout(Some(2)).await.unwrap();
    assert_eq!(
        *s.fake.switches.lock().unwrap(),
        vec![("at-keyboard".to_owned(), 2), ("moonlander".to_owned(), 2)]
    );
}

#[tokio::test]
async fn no_answer_is_not_an_empty_list() {
    let hub = Arc::new(StateHub::new());
    let fake = Arc::new(Fake::default());
    *fake.blind.lock().unwrap() = true;
    let display = Display::new(
        hub.clone(),
        fake.clone(),
        Arc::new(Clip::default()),
        DispatchSyntax::Lua,
    );
    let (tx, rx) = mpsc::channel(8);
    let task = tokio::spawn(display.clone().follow(rx));
    tx.send(Signal::Connected).await.unwrap();
    tokio::time::sleep(DEBOUNCE).await;
    assert_eq!(part(&hub, DISPLAY_PART)["available"], false);
    *fake.blind.lock().unwrap() = false;
    *fake.monitors.lock().unwrap() = vec![laptop()];
    display.refresh().await;
    assert_eq!(part(&hub, DISPLAY_PART)["available"], true);
    task.abort();
}
