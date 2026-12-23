use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value as V};

use super::*;
use crate::notifications::tests::{connect, private_bus};
use crate::state::StateHub;

struct NoFiles;

impl icon::Files for NoFiles {
    fn find(&self, _: &Path, _: &str) -> Option<String> {
        None
    }
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot()
        .parts
        .get("tray")
        .cloned()
        .unwrap_or(Value::Null)
}

fn reg(owner: &str, path: &str) -> Registration {
    registration(path, owner, None).unwrap()
}

fn props(title: &str) -> Props {
    Props {
        id: "example".into(),
        title: title.into(),
        status: "Active".into(),
        icon_name: "example-icon".into(),
        menu: "/MenuBar".into(),
        ..Props::default()
    }
}

// ---- registrations ----

#[test]
fn a_path_is_the_senders_item() {
    let r = registration("/org/ayatana/NotificationItem/x", ":1.7", None).unwrap();
    assert_eq!(r.id, ":1.7/org/ayatana/NotificationItem/x");
    assert_eq!(r.owner, ":1.7");
    assert_eq!(r.item.bus, ":1.7");
}

#[test]
fn a_name_is_at_the_default_path_and_must_be_the_senders() {
    let name = "org.kde.StatusNotifierItem-42-1";
    let r = registration(name, ":1.7", Some(":1.7")).unwrap();
    assert_eq!(r.id, format!("{name}/StatusNotifierItem"));
    assert_eq!(r.item.bus, name);
    assert_eq!(r.owner, ":1.7");
    // Owned by someone else, or by nobody.
    assert!(registration(name, ":1.7", Some(":1.8")).is_err());
    assert!(registration(name, ":1.7", None).is_err());
}

#[test]
fn another_connections_unique_name_is_refused() {
    assert!(registration(":1.8", ":1.7", None).is_err());
    assert_eq!(
        registration(":1.7", ":1.7", None).unwrap().id,
        ":1.7/StatusNotifierItem"
    );
}

#[test]
fn name_and_path_together() {
    let r = registration(":1.7/Item/x", ":1.7", None).unwrap();
    assert_eq!(r.item.path, "/Item/x");
    assert!(registration(":1.7/bad path", ":1.7", None).is_err());
    assert!(registration("", ":1.7", None).is_err());
    assert!(registration("/a//b", ":1.7", None).is_err());
}

#[test]
fn limits_per_connection_and_in_all() {
    let hub = Arc::new(StateHub::new());
    let tray = Tray::new(hub, Arc::new(NoFiles));
    for i in 0..PER_OWNER_MAX {
        tray.register(reg(":1.1", &format!("/i{i}")), String::new())
            .unwrap();
    }
    assert_eq!(
        tray.register(reg(":1.1", "/more"), String::new()),
        Err(Refused::TooMany)
    );
    // Registering one again is not one more.
    tray.register(reg(":1.1", "/i0"), String::new()).unwrap();
    let mut owner = 2;
    while tray.ids().len() < TOTAL_MAX {
        let o = format!(":1.{owner}");
        let _ = tray.register(reg(&o, &format!("/i{}", tray.ids().len())), String::new());
        owner += 1;
    }
    assert_eq!(
        tray.register(reg(":1.999", "/x"), String::new()),
        Err(Refused::TooMany)
    );
}

// ---- the part ----

#[test]
fn listed_once_read_in_registration_order_and_gone_with_the_owner() {
    let hub = Arc::new(StateHub::new());
    let tray = Tray::new(hub.clone(), Arc::new(NoFiles));
    assert_eq!(part(&hub), json!({ "server": "starting", "items": [] }));
    tray.register(reg(":1.1", "/a"), "org.example.A".into())
        .unwrap();
    tray.register(reg(":1.2", "/b"), String::new()).unwrap();
    // Not read yet: not listed.
    assert_eq!(part(&hub)["items"], json!([]));
    tray.set_props(":1.2/b", props("B"));
    tray.set_props(":1.1/a", props("A"));
    let items = part(&hub)["items"].clone();
    assert_eq!(items[0]["title"], "A");
    assert_eq!(items[0]["appId"], "org.example.A");
    assert_eq!(items[1]["title"], "B");
    assert_eq!(
        items[0],
        json!({
            "id": ":1.1/a",
            "appId": "org.example.A",
            "itemId": "example",
            "title": "A",
            "tooltip": "",
            "status": "active",
            "icon": "theme:example-icon",
            "iconFallback": "",
            "hasMenu": true,
            "itemIsMenu": false,
            "menuRevision": 0,
        })
    );
    assert_eq!(tray.remove_owner(":1.1"), vec![":1.1/a".to_owned()]);
    assert_eq!(part(&hub)["items"].as_array().unwrap().len(), 1);
}

#[test]
fn the_title_falls_back_to_the_tooltip_then_the_id() {
    let hub = Arc::new(StateHub::new());
    let tray = Tray::new(hub.clone(), Arc::new(NoFiles));
    tray.register(reg(":1.1", "/a"), String::new()).unwrap();
    let mut p = props("");
    p.tooltip_title = "Syncthing".into();
    p.tooltip_text = "<b>Up</b> to date".into();
    tray.set_props(":1.1/a", p.clone());
    let item = part(&hub)["items"][0].clone();
    assert_eq!(item["title"], "Syncthing");
    assert_eq!(item["tooltip"], "Syncthing · Up to date");
    p.tooltip_title.clear();
    tray.set_props(":1.1/a", p);
    assert_eq!(part(&hub)["items"][0]["title"], "example");
    assert_eq!(part(&hub)["items"][0]["tooltip"], "Up to date");
}

#[test]
fn attention_uses_the_attention_icon_when_there_is_one() {
    let hub = Arc::new(StateHub::new());
    let tray = Tray::new(hub.clone(), Arc::new(NoFiles));
    tray.register(reg(":1.1", "/a"), String::new()).unwrap();
    let mut p = props("A");
    p.status = "NeedsAttention".into();
    tray.set_props(":1.1/a", p.clone());
    assert_eq!(part(&hub)["items"][0]["status"], "needsAttention");
    assert_eq!(part(&hub)["items"][0]["icon"], "theme:example-icon");
    p.attention_icon_name = "example-alert".into();
    tray.set_props(":1.1/a", p.clone());
    assert_eq!(part(&hub)["items"][0]["icon"], "theme:example-alert");
    p.status = "Passive".into();
    tray.set_props(":1.1/a", p);
    assert_eq!(part(&hub)["items"][0]["status"], "passive");
    assert_eq!(part(&hub)["items"][0]["icon"], "theme:example-icon");
}

#[test]
fn text_is_folded_and_bounded() {
    assert_eq!(text("  a \n\t b  "), "a b");
    let long = "x".repeat(TEXT_MAX + 10);
    let cut = text(&long);
    assert_eq!(cut.chars().count(), TEXT_MAX + 1);
    assert!(cut.ends_with('…'));
    assert_eq!(
        tooltip("", "<a href=\"x\">link</a> &amp; more"),
        "link & more"
    );
    assert_eq!(tooltip("Same", "Same"), "Same");
}

// ---- app ids ----

#[test]
fn an_app_from_its_systemd_scope() {
    let cg = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-strata-com.discordapp.Discord-a1b2.scope\n";
    assert_eq!(scope_app_id(cg).as_deref(), Some("com.discordapp.Discord"));
    let dashed = "0::/user.slice/app.slice/app-strata-org.gnome.Nautilus\\x2dPreview-3.scope";
    assert_eq!(
        scope_app_id(dashed).as_deref(),
        Some("org.gnome.Nautilus-Preview")
    );
    let service = "0::/app.slice/app-Hyprland-steam@9f3.service";
    assert_eq!(scope_app_id(service).as_deref(), Some("steam"));
    let no_launcher = "0::/app.slice/app-nm\\x2dapplet-17.scope";
    assert_eq!(scope_app_id(no_launcher).as_deref(), Some("nm-applet"));
    for none in [
        "0::/user.slice/user-1000.slice/session-2.scope",
        "0::/user.slice/user@1000.service/app.slice/dbus.service",
        "0::/app.slice/app-x.scope",
        "",
    ] {
        assert_eq!(scope_app_id(none), None, "{none}");
    }
}

// ---- icons ----

fn pixmap(side: i32, argb: [u8; 4]) -> Pixmap {
    Pixmap {
        width: side,
        height: side,
        argb: argb.repeat((side * side) as usize),
    }
}

#[test]
fn the_smallest_pixmap_big_enough_else_the_largest() {
    let set = [
        pixmap(16, [255; 4]),
        pixmap(64, [255; 4]),
        pixmap(48, [255; 4]),
    ];
    assert_eq!(icon::best(&set).unwrap().width, 48);
    let small = [pixmap(16, [255; 4]), pixmap(22, [255; 4])];
    assert_eq!(icon::best(&small).unwrap().width, 22);
    // Malformed ones are skipped.
    let bad = Pixmap {
        width: 4,
        height: 4,
        argb: vec![0; 10],
    };
    assert!(icon::best(&[bad]).is_none());
    assert!(icon::best(&[pixmap(PIXMAP_SIDE_MAX + 1, [0; 4])]).is_none());
}

#[test]
fn a_pixmap_becomes_a_png_with_its_channels_reordered() {
    let url = icon::pixmap_url(&[pixmap(2, [0x80, 0x10, 0x20, 0x30])]).unwrap();
    let b64 = url.strip_prefix("data:image/png;base64,").unwrap();
    let png = decode_base64(b64);
    let img = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(img.get_pixel(0, 0).0, [0x10, 0x20, 0x30, 0x80]);
}

fn decode_base64(s: &str) -> Vec<u8> {
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.bytes().filter(|c| *c != b'=') {
        let v = table.iter().position(|t| *t == c).unwrap() as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    out
}

#[test]
fn icons_by_name_path_theme_path_and_pixels() {
    struct OneFile;
    impl icon::Files for OneFile {
        fn find(&self, dir: &Path, name: &str) -> Option<String> {
            (dir == Path::new("/opt/app/icons") && name == "app")
                .then(|| "file:///opt/app/icons/app.svg".to_owned())
        }
    }
    let pix = vec![pixmap(32, [255, 1, 2, 3])];
    let mut p = Props {
        icon_name: "app".into(),
        icon_pixmap: pix.clone(),
        ..Props::default()
    };
    // A name: the theme's, with the pixels as fallback.
    let c = icon::choose(&p, &OneFile);
    assert_eq!(c.normal.primary, "theme:app");
    assert!(c.normal.fallback.starts_with("data:image/png;base64,"));
    // Found in its own theme path.
    p.icon_theme_path = "/opt/app/icons".into();
    assert_eq!(
        icon::choose(&p, &OneFile).normal.primary,
        "file:///opt/app/icons/app.svg"
    );
    // A relative theme path is ignored.
    p.icon_theme_path = "icons".into();
    assert_eq!(icon::choose(&p, &OneFile).normal.primary, "theme:app");
    // A name that is not an icon name, or a file that is not there: pixels.
    p.icon_name = "../../etc/passwd".into();
    assert!(icon::choose(&p, &OneFile)
        .normal
        .primary
        .starts_with("data:"));
    p.icon_name = "/nonexistent/icon.png".into();
    let c = icon::choose(&p, &OneFile);
    assert!(c.normal.primary.starts_with("data:"));
    assert_eq!(c.normal.fallback, "");
    // Nothing at all.
    assert_eq!(
        icon::choose(&Props::default(), &OneFile),
        icon::Chosen::default()
    );
}

#[test]
fn an_icon_file_path_is_used_when_it_is_an_image_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tray.png");
    std::fs::write(&file, b"\x89PNG not really").unwrap();
    let p = Props {
        icon_name: file.display().to_string(),
        ..Props::default()
    };
    assert_eq!(
        icon::choose(&p, &NoFiles).normal.primary,
        format!("file://{}", file.display())
    );
}

#[test]
fn the_best_file_in_a_theme_path() {
    let f = |s: &str| PathBuf::from(s);
    let pngs = [
        f("/t/hicolor/16x16/apps/a.png"),
        f("/t/hicolor/48x48/apps/a.png"),
        f("/t/hicolor/32x32/apps/a.png"),
        f("/t/a.png"),
    ];
    assert_eq!(
        icon::best_file(&pngs),
        Some(Path::new("/t/hicolor/32x32/apps/a.png"))
    );
    let mut with_svg = pngs.to_vec();
    with_svg.push(f("/t/hicolor/scalable/apps/a.svg"));
    assert_eq!(
        icon::best_file(&with_svg),
        Some(Path::new("/t/hicolor/scalable/apps/a.svg"))
    );
    assert_eq!(
        icon::best_file(&[f("/t/a.png")]),
        Some(Path::new("/t/a.png"))
    );
    assert_eq!(icon::best_file(&[]), None);
}

#[test]
fn the_disk_search_finds_icons_under_the_theme_path() {
    let dir = tempfile::tempdir().unwrap();
    let apps = dir.path().join("hicolor/48x48/apps");
    std::fs::create_dir_all(&apps).unwrap();
    std::fs::write(apps.join("thing.png"), b"png").unwrap();
    std::fs::write(apps.join("other.png"), b"png").unwrap();
    use icon::Files;
    assert_eq!(
        icon::Disk.find(dir.path(), "thing"),
        Some(format!("file://{}", apps.join("thing.png").display()))
    );
    assert_eq!(icon::Disk.find(dir.path(), "missing"), None);
}

// ---- menus ----

fn entry(id: i32, props: &[(&str, V<'static>)], children: Vec<V<'static>>) -> V<'static> {
    let dict: HashMap<String, V<'static>> = props
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let kids: Vec<V<'static>> = children
        .into_iter()
        .map(|c| V::Value(Box::new(c)))
        .collect();
    V::from((id, dict, kids))
}

fn sample_layout() -> Vec<V<'static>> {
    vec![
        entry(1, &[("label", V::from("_Open Discord"))], vec![]),
        entry(
            2,
            &[
                ("label", V::from("Mute")),
                ("toggle-type", V::from("checkmark")),
                ("toggle-state", V::from(1i32)),
            ],
            vec![],
        ),
        entry(3, &[("type", V::from("separator"))], vec![]),
        entry(
            4,
            &[("label", V::from("Hidden")), ("visible", V::from(false))],
            vec![],
        ),
        entry(
            5,
            &[
                ("label", V::from("Status")),
                ("children-display", V::from("submenu")),
            ],
            vec![
                entry(
                    6,
                    &[
                        ("label", V::from("Online")),
                        ("toggle-type", V::from("radio")),
                        ("toggle-state", V::from(0i32)),
                    ],
                    vec![],
                ),
                entry(
                    7,
                    &[("label", V::from("Do__Not")), ("enabled", V::from(false))],
                    vec![],
                ),
            ],
        ),
        entry(
            8,
            &[
                ("label", V::from("Quit")),
                ("icon-name", V::from("application-exit")),
            ],
            vec![],
        ),
    ]
}

fn owned(vs: Vec<V<'static>>) -> Vec<OwnedValue> {
    vs.into_iter()
        .map(|v| OwnedValue::try_from(V::Value(Box::new(v))).unwrap())
        .collect()
}

#[test]
fn a_layout_becomes_entries() {
    let root = menu::root(0, &HashMap::new(), &owned(sample_layout()));
    let entries = menu::entries(&root);
    let labels: Vec<&str> = entries
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["Open Discord", "Mute", "", "Status", "Quit"]);
    assert_eq!(entries[1]["toggle"], "checkmark");
    assert_eq!(entries[1]["checked"], true);
    assert_eq!(entries[2]["separator"], true);
    let sub = &entries[3]["children"];
    assert_eq!(sub[0]["toggle"], "radio");
    assert_eq!(sub[0]["checked"], false);
    assert_eq!(sub[1]["label"], "Do_Not");
    assert_eq!(sub[1]["enabled"], false);
    assert_eq!(entries[4]["icon"], "theme:application-exit");
    assert_eq!(entries[4]["children"], json!([]));
}

#[test]
fn a_layout_is_bounded_in_depth_and_size() {
    let mut deep = entry(100, &[("label", V::from("leaf"))], vec![]);
    for i in 0..10 {
        deep = entry(i, &[("label", V::from(format!("l{i}")))], vec![deep]);
    }
    let root = menu::root(0, &HashMap::new(), &owned(vec![deep]));
    let mut depth = 0;
    let mut n = &root;
    while let Some(c) = n.children.first() {
        depth += 1;
        n = c;
    }
    assert_eq!(depth, menu::DEPTH_MAX);

    let wide: Vec<V<'static>> = (0..menu::ENTRIES_MAX as i32 + 50)
        .map(|i| entry(i, &[("label", V::from("x"))], vec![]))
        .collect();
    let root = menu::root(0, &HashMap::new(), &owned(wide));
    assert_eq!(root.children.len(), menu::ENTRIES_MAX);
}

// ---- calls, with a fake bus ----

#[derive(Default)]
struct FakeCalls {
    log: Mutex<Vec<String>>,
    no_activate: bool,
    /// Layouts wait for this, when set.
    gate: Option<Arc<tokio::sync::Notify>>,
}

impl Calls for FakeCalls {
    fn activate(&self, item: &Target, _: i32, _: i32) -> BoxFuture<'_, Result<(), CallError>> {
        self.log
            .lock()
            .unwrap()
            .push(format!("activate {}", item.path));
        let r = if self.no_activate {
            Err(CallError::Unsupported)
        } else {
            Ok(())
        };
        Box::pin(async move { r })
    }
    fn secondary_activate(
        &self,
        item: &Target,
        _: i32,
        _: i32,
    ) -> BoxFuture<'_, Result<(), CallError>> {
        self.log
            .lock()
            .unwrap()
            .push(format!("secondary {}", item.path));
        Box::pin(async { Ok(()) })
    }
    fn context_menu(&self, item: &Target, _: i32, _: i32) -> BoxFuture<'_, Result<(), CallError>> {
        self.log
            .lock()
            .unwrap()
            .push(format!("context {}", item.path));
        Box::pin(async { Ok(()) })
    }
    fn scroll(&self, item: &Target, delta: i32, o: &str) -> BoxFuture<'_, Result<(), CallError>> {
        self.log
            .lock()
            .unwrap()
            .push(format!("scroll {} {delta} {o}", item.path));
        Box::pin(async { Ok(()) })
    }
    fn layout(&self, menu: &Target, parent: i32) -> BoxFuture<'_, Result<menu::Node, CallError>> {
        self.log
            .lock()
            .unwrap()
            .push(format!("layout {} {parent}", menu.path));
        let gate = self.gate.clone();
        Box::pin(async move {
            if let Some(g) = gate {
                g.notified().await;
            }
            Ok(menu::root(0, &HashMap::new(), &owned(sample_layout())))
        })
    }
    fn clicked(&self, menu: &Target, id: i32) -> BoxFuture<'_, Result<(), CallError>> {
        self.log
            .lock()
            .unwrap()
            .push(format!("clicked {} {id}", menu.path));
        Box::pin(async { Ok(()) })
    }
}

fn with_calls(calls: FakeCalls) -> (Arc<StateHub>, Arc<Tray>, Arc<FakeCalls>) {
    let hub = Arc::new(StateHub::new());
    let tray = Tray::new(hub.clone(), Arc::new(NoFiles));
    let calls = Arc::new(calls);
    tray.attach(calls.clone());
    tray.register(reg(":1.1", "/item"), String::new()).unwrap();
    tray.set_props(":1.1/item", props("A"));
    (hub, tray, calls)
}

#[tokio::test]
async fn a_click_activates_or_asks_for_the_menu() {
    let (_hub, tray, calls) = with_calls(FakeCalls::default());
    assert!(!tray.activate(":1.1/item").await.unwrap());
    assert_eq!(*calls.log.lock().unwrap(), ["activate /item"]);

    // No Activate: the menu, when there is one.
    let (_hub, tray, calls) = with_calls(FakeCalls {
        no_activate: true,
        ..FakeCalls::default()
    });
    assert!(tray.activate(":1.1/item").await.unwrap());
    // Neither: the app's own menu.
    let mut p = props("A");
    p.menu.clear();
    tray.set_props(":1.1/item", p);
    assert!(!tray.activate(":1.1/item").await.unwrap());
    assert_eq!(
        *calls.log.lock().unwrap(),
        ["activate /item", "activate /item", "context /item"]
    );

    // Only a menu: not activated at all.
    let (_hub, tray, calls) = with_calls(FakeCalls::default());
    let mut p = props("A");
    p.item_is_menu = true;
    tray.set_props(":1.1/item", p);
    assert!(tray.activate(":1.1/item").await.unwrap());
    assert!(calls.log.lock().unwrap().is_empty());

    let err = tray.activate(":1.1/nothing").await.unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::NOT_FOUND);
}

#[tokio::test]
async fn a_menu_is_followed_while_open() {
    let (hub, tray, calls) = with_calls(FakeCalls::default());
    // Closed: changes are not counted.
    tray.menu_changed(":1.1/item");
    assert_eq!(part(&hub)["items"][0]["menuRevision"], 0);
    let menu = tray.menu(":1.1/item", 0).await.unwrap();
    assert_eq!(menu["revision"], 0);
    assert_eq!(menu["entries"][0]["label"], "Open Discord");
    tray.menu_changed(":1.1/item");
    assert_eq!(part(&hub)["items"][0]["menuRevision"], 1);
    assert_eq!(tray.menu(":1.1/item", 0).await.unwrap()["revision"], 1);
    tray.menu_event(":1.1/item", 8).await.unwrap();
    tray.menu_closed(":1.1/item");
    tray.menu_changed(":1.1/item");
    assert_eq!(part(&hub)["items"][0]["menuRevision"], 1);
    tray.secondary_activate(":1.1/item").await.unwrap();
    tray.scroll(":1.1/item", -120, false).await.unwrap();
    assert_eq!(
        *calls.log.lock().unwrap(),
        [
            "layout /MenuBar 0",
            "layout /MenuBar 0",
            "clicked /MenuBar 8",
            "secondary /item",
            "scroll /item -120 vertical"
        ]
    );

    // No dbusmenu: the app draws its own, and there are no entries.
    let mut p = props("A");
    p.menu.clear();
    tray.set_props(":1.1/item", p);
    assert_eq!(tray.menu(":1.1/item", 0).await.unwrap(), Value::Null);
    assert!(tray.menu_event(":1.1/item", 1).await.is_err());
}

// ---- over a private bus (skipped without dbus-daemon) ----

#[derive(Default)]
struct ItemState {
    title: String,
    calls: Vec<String>,
}

/// `ToolTip`, `(sa(iiay)ss)`.
type ToolTip = (String, Vec<(i32, i32, Vec<u8>)>, String, String);
/// `GetLayout`'s reply.
type Layout = (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>));

struct FakeItem(Arc<Mutex<ItemState>>);

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl FakeItem {
    #[zbus(property)]
    fn id(&self) -> String {
        "fake".into()
    }
    #[zbus(property)]
    fn title(&self) -> String {
        self.0.lock().unwrap().title.clone()
    }
    #[zbus(property)]
    fn status(&self) -> String {
        "Active".into()
    }
    #[zbus(property)]
    fn icon_name(&self) -> String {
        "fake-icon".into()
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        vec![(2, 2, [255u8, 1, 2, 3].repeat(4))]
    }
    #[zbus(property)]
    fn tool_tip(&self) -> ToolTip {
        ("".into(), vec![], "Fake".into(), "all <i>good</i>".into())
    }
    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from("/MenuBar").unwrap()
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    fn activate(&self, x: i32, y: i32) {
        self.0
            .lock()
            .unwrap()
            .calls
            .push(format!("activate {x} {y}"));
    }
    fn scroll(&self, delta: i32, orientation: String) {
        self.0
            .lock()
            .unwrap()
            .calls
            .push(format!("scroll {delta} {orientation}"));
    }
    #[zbus(signal)]
    async fn new_title(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

struct FakeMenu(Arc<Mutex<ItemState>>);

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl FakeMenu {
    fn get_layout(&self, parent: i32, _depth: i32, _props: Vec<String>) -> Layout {
        if parent == 5 {
            // Filled in lazily: only once it is about to be shown.
            let online = entry(6, &[("label", V::from("Online"))], vec![]);
            return (3, (5, HashMap::new(), owned(vec![online])));
        }
        (3, (0, HashMap::new(), owned(sample_layout())))
    }
    fn about_to_show(&self, id: i32) -> bool {
        self.0.lock().unwrap().calls.push(format!("about {id}"));
        false
    }
    fn event(&self, id: i32, event: String, _data: OwnedValue, _timestamp: u32) {
        self.0
            .lock()
            .unwrap()
            .calls
            .push(format!("event {id} {event}"));
    }
    #[zbus(signal)]
    async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}

async fn until(what: &str, mut ok: impl FnMut() -> bool) {
    for _ in 0..100 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for {what}");
}

#[tokio::test]
async fn an_item_on_the_bus_is_listed_used_and_dropped() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let hub = Arc::new(StateHub::new());
    let tray = Tray::new(hub.clone(), Arc::new(NoFiles));
    let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
    let app_of: dbus::AppOf = Arc::new(|_| "org.example.Fake".to_owned());
    let _watcher = dbus::start(builder, tray.clone(), app_of).await.unwrap();
    assert_eq!(part(&hub)["server"], "owned");

    let state = Arc::new(Mutex::new(ItemState {
        title: "Fake app".into(),
        ..ItemState::default()
    }));
    let app = connect(&address).await;
    app.object_server()
        .at("/StatusNotifierItem", FakeItem(state.clone()))
        .await
        .unwrap();
    app.object_server()
        .at("/MenuBar", FakeMenu(state.clone()))
        .await
        .unwrap();
    let unique = app.unique_name().unwrap().to_string();
    // Another connection's item is refused.
    let other = connect(&address).await;
    assert!(other
        .call_method(
            Some(WATCHER_NAME),
            WATCHER_PATH,
            Some("org.kde.StatusNotifierWatcher"),
            "RegisterStatusNotifierItem",
            &(unique.as_str(),),
        )
        .await
        .is_err());
    app.call_method(
        Some(WATCHER_NAME),
        WATCHER_PATH,
        Some("org.kde.StatusNotifierWatcher"),
        "RegisterStatusNotifierItem",
        &("/StatusNotifierItem",),
    )
    .await
    .unwrap();
    let id = format!("{unique}/StatusNotifierItem");
    until("the item", || {
        part(&hub)["items"].as_array().unwrap().len() == 1
    })
    .await;
    let item = part(&hub)["items"][0].clone();
    assert_eq!(item["id"], id);
    assert_eq!(item["appId"], "org.example.Fake");
    assert_eq!(item["title"], "Fake app");
    assert_eq!(item["tooltip"], "Fake · all good");
    assert_eq!(item["icon"], "theme:fake-icon");
    assert!(item["iconFallback"]
        .as_str()
        .unwrap()
        .starts_with("data:image/png;base64,"));
    assert_eq!(item["hasMenu"], true);

    // The watcher lists it.
    let props = zbus::fdo::PropertiesProxy::builder(&other)
        .destination(WATCHER_NAME)
        .unwrap()
        .path(WATCHER_PATH)
        .unwrap()
        .build()
        .await
        .unwrap();
    let listed = props
        .get(
            zbus::names::InterfaceName::from_static_str_unchecked("org.kde.StatusNotifierWatcher"),
            "RegisteredStatusNotifierItems",
        )
        .await
        .unwrap();
    assert_eq!(Vec::<String>::try_from(listed).unwrap(), vec![id.clone()]);

    // Clicks and menus reach the app.
    assert!(!tray.activate(&id).await.unwrap());
    tray.scroll(&id, 3, true).await.unwrap();
    let menu = tray.menu(&id, 0).await.unwrap();
    assert_eq!(menu["entries"][3]["submenu"], true);
    let sub = tray.menu(&id, 5).await.unwrap();
    assert_eq!(sub["entries"][0]["label"], "Online");
    tray.menu_event(&id, 8).await.unwrap();
    assert_eq!(
        state.lock().unwrap().calls,
        [
            "activate 0 0",
            "scroll 3 horizontal",
            "about 0",
            "about 5",
            "event 8 clicked"
        ]
    );

    // A change is read again; a menu change bumps the open menu.
    state.lock().unwrap().title = "Renamed".into();
    let emitter = SignalEmitter::new(&app, "/StatusNotifierItem").unwrap();
    FakeItem::new_title(&emitter).await.unwrap();
    until("the new title", || {
        part(&hub)["items"][0]["title"] == "Renamed"
    })
    .await;
    let emitter = SignalEmitter::new(&app, "/MenuBar").unwrap();
    FakeMenu::layout_updated(&emitter, 4, 0).await.unwrap();
    until("the menu revision", || {
        part(&hub)["items"][0]["menuRevision"] == 1
    })
    .await;

    // The app leaves: so does its item.
    drop(emitter);
    app.close().await.unwrap();
    until("the item to go", || part(&hub)["items"] == json!([])).await;
    assert!(tray.ids().is_empty());
}

#[tokio::test]
async fn a_taken_watcher_name_is_left_alone() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let other = connect(&address).await;
    other
        .request_name_with_flags(
            WATCHER_NAME,
            zbus::fdo::RequestNameFlags::AllowReplacement | zbus::fdo::RequestNameFlags::DoNotQueue,
        )
        .await
        .unwrap();
    let hub = Arc::new(StateHub::new());
    let tray = Tray::new(hub.clone(), Arc::new(NoFiles));
    let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
    assert!(dbus::start(builder, tray, Arc::new(|_| String::new()))
        .await
        .is_none());
    assert_eq!(part(&hub)["server"], "taken");
}

#[test]
fn a_lazy_submenu_is_a_submenu_before_it_has_children() {
    let lazy = entry(
        9,
        &[
            ("label", V::from("Later")),
            ("children-display", V::from("submenu")),
        ],
        vec![],
    );
    let root = menu::root(0, &HashMap::new(), &owned(vec![lazy]));
    let entries = menu::entries(&root);
    assert_eq!(entries[0]["submenu"], true);
    assert_eq!(entries[0]["children"], json!([]));
    let plain = menu::root(
        0,
        &HashMap::new(),
        &owned(vec![entry(1, &[("label", V::from("x"))], vec![])]),
    );
    assert_eq!(menu::entries(&plain)[0]["submenu"], false);
}

#[test]
fn a_re_registration_keeps_an_open_menu_following() {
    let hub = Arc::new(StateHub::new());
    let tray = Tray::new(hub.clone(), Arc::new(NoFiles));
    tray.attach(Arc::new(FakeCalls::default()));
    tray.register(reg(":1.1", "/item"), String::new()).unwrap();
    tray.set_props(":1.1/item", props("A"));
    futures_util::FutureExt::now_or_never(tray.menu(":1.1/item", 0))
        .unwrap()
        .unwrap();
    tray.menu_changed(":1.1/item");
    tray.register(reg(":1.1", "/item"), String::new()).unwrap();
    tray.menu_changed(":1.1/item");
    assert_eq!(part(&hub)["items"][0]["menuRevision"], 2);
}

#[tokio::test]
async fn a_menu_closed_while_it_is_read_stays_closed() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let (hub, tray, _calls) = with_calls(FakeCalls {
        gate: Some(gate.clone()),
        ..FakeCalls::default()
    });
    let reading = {
        let tray = tray.clone();
        tokio::spawn(async move { tray.menu(":1.1/item", 0).await })
    };
    tokio::task::yield_now().await;
    tray.menu_closed(":1.1/item");
    gate.notify_one();
    reading.await.unwrap().unwrap();
    tray.menu_changed(":1.1/item");
    assert_eq!(part(&hub)["items"][0]["menuRevision"], 0);
}

#[test]
fn the_icon_is_kept_when_only_other_properties_change() {
    struct Counting(Mutex<usize>);
    impl icon::Files for Counting {
        fn find(&self, _: &Path, _: &str) -> Option<String> {
            *self.0.lock().unwrap() += 1;
            Some("file:///t/a.svg".into())
        }
    }
    let files = Arc::new(Counting(Mutex::new(0)));
    let hub = Arc::new(StateHub::new());
    let tray = Tray::new(hub.clone(), files.clone());
    tray.register(reg(":1.1", "/item"), String::new()).unwrap();
    let mut p = props("A");
    p.icon_theme_path = "/t".into();
    tray.set_props(":1.1/item", p.clone());
    p.title = "B".into();
    tray.set_props(":1.1/item", p.clone());
    assert_eq!(*files.0.lock().unwrap(), 1);
    assert_eq!(part(&hub)["items"][0]["icon"], "file:///t/a.svg");
    p.icon_name = "other".into();
    tray.set_props(":1.1/item", p);
    assert_eq!(*files.0.lock().unwrap(), 2);
}
