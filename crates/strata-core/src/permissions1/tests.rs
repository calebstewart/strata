use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Map, Value};

use super::*;
use crate::portal::dialog::{BoxFuture as DialogFuture, Placer};
use crate::state::StateHub;

const APP: &str = "org.example.Agents";
const OWNER: &str = ":1.10";

type Key = (String, String, String);
/// (table, id, app, allow, label).
type Stored = (String, String, String, bool, String);

/// The permission store, in memory: (table, id, app) to values.
#[derive(Default)]
struct Store {
    values: Mutex<HashMap<Key, Vec<String>>>,
    /// (table, id, app, allow, label), in order.
    answers: Mutex<Vec<Stored>>,
    broken: bool,
}

struct Table {
    store: Arc<Store>,
    table: &'static str,
}

impl Grants for Table {
    fn lookup<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<Option<Vec<String>>>> {
        Box::pin(async move {
            if self.store.broken {
                return Err(zbus::Error::Failure("down".into()));
            }
            Ok(self
                .store
                .values
                .lock()
                .unwrap()
                .get(&(self.table.to_owned(), key.to_owned(), app.to_owned()))
                .cloned())
        })
    }

    fn answer<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
        allow: bool,
        label: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>> {
        Box::pin(async move {
            let value = if allow { "yes" } else { "no" };
            self.store.values.lock().unwrap().insert(
                (self.table.to_owned(), key.to_owned(), app.to_owned()),
                vec![value.to_owned()],
            );
            self.store.answers.lock().unwrap().push((
                self.table.to_owned(),
                key.to_owned(),
                app.to_owned(),
                allow,
                label.to_owned(),
            ));
            Ok(())
        })
    }
}

#[derive(Default)]
struct FakeSignals(Mutex<Vec<(String, u32, Results)>>);

impl Signals for FakeSignals {
    fn answered<'a>(
        &'a self,
        owner: &'a str,
        request: u32,
        results: &'a Results,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push((owner.to_owned(), request, results.clone()));
        })
    }
}

struct NoPlace;

impl Placer for NoPlace {
    fn monitor<'a>(&'a self, _: &'a str) -> DialogFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
}

struct Rig {
    batch: Arc<Batch>,
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    store: Arc<Store>,
    signals: Arc<FakeSignals>,
}

fn rig_with(store: Store, nix: &[(&str, &str, bool)]) -> Rig {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
    let batch = Batch::new(
        dialogs.clone(),
        nix.iter()
            .map(|(p, a, b)| ((*p).to_owned(), (*a).to_owned(), *b)),
    );
    let store = Arc::new(store);
    let tables: HashMap<&'static str, Arc<dyn Grants>> = grants::ALL
        .iter()
        .map(|p| {
            let g: Arc<dyn Grants> = Arc::new(Table {
                store: store.clone(),
                table: p.table,
            });
            (p.id, g)
        })
        .chain([(
            grants::TILES,
            Arc::new(Table {
                store: store.clone(),
                table: tiles::TABLE,
            }) as Arc<dyn Grants>,
        )])
        .collect();
    let signals = Arc::new(FakeSignals::default());
    batch.attach(tables, signals.clone());
    Rig {
        batch,
        hub,
        dialogs,
        store,
        signals,
    }
}

fn rig() -> Rig {
    rig_with(Store::default(), &[])
}

fn asker(app: &str, owner: &str) -> Asker {
    Asker {
        owner: owner.to_owned(),
        app: app.to_owned(),
        name: "Agents".to_owned(),
        sandboxed: false,
        portal: true,
        all_devices: false,
    }
}

fn ids(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn result(results: &Results, id: &str) -> (&'static str, Option<&'static str>) {
    let item = &results[id];
    (item.outcome.as_str(), item.reason.map(Reason::as_str))
}

impl Rig {
    async fn ask(&self, items: &[&str]) -> Result<(u32, Results), Refused> {
        self.batch
            .request(&asker(APP, OWNER), &ids(items), &TileAsks::new())
            .await
    }

    fn cards(&self) -> Vec<Value> {
        self.hub
            .snapshot()
            .parts
            .get("portalDialogs")
            .and_then(|l| l.as_array().cloned())
            .unwrap_or_default()
    }

    async fn card(&self) -> Value {
        for _ in 0..200 {
            if let Some(c) = self.cards().into_iter().next() {
                return c;
            }
            tokio::task::yield_now().await;
        }
        panic!("no card");
    }

    async fn no_cards(&self) {
        for _ in 0..80 {
            if self.cards().is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the card is still up");
    }

    async fn answer(&self, response: u32, results: Value) {
        let card = self.card().await;
        let id = card["id"].as_u64().unwrap();
        self.dialogs.shown(id).unwrap();
        let results: Map<String, Value> = results.as_object().cloned().unwrap_or_default();
        self.dialogs.answer(id, response, results).unwrap();
    }

    /// The `Answered` signals so far, waiting a little for the first.
    async fn answered(&self) -> Vec<(String, u32, Results)> {
        for _ in 0..200 {
            if !self.signals.0.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        std::mem::take(&mut self.signals.0.lock().unwrap())
    }

    fn set(&self, table: &str, id: &str, value: &str) {
        self.store.values.lock().unwrap().insert(
            (table.to_owned(), id.to_owned(), APP.to_owned()),
            vec![value.to_owned()],
        );
    }

    fn answers(&self) -> Vec<Stored> {
        self.store.answers.lock().unwrap().clone()
    }
}

#[test]
fn items_are_checked() {
    assert!(matches!(check_items(&[]), Err(Refused::Invalid(_))));
    assert!(matches!(
        check_items(&ids(&["projects", "projects"])),
        Err(Refused::Invalid(_))
    ));
    assert!(matches!(
        check_items(&ids(&["Projects"])),
        Err(Refused::Invalid(_))
    ));
    assert!(matches!(
        check_items(&ids(&[&"x".repeat(33)])),
        Err(Refused::Invalid(_))
    ));
    let many: Vec<String> = (0..=ITEMS_MAX).map(|i| format!("p{i}")).collect();
    assert!(matches!(check_items(&many), Err(Refused::Invalid(_))));
    assert!(check_items(&ids(&["projects", "background"])).is_ok());
}

#[test]
fn known_is_the_registry() {
    assert_eq!(
        known(),
        [
            "projects",
            "attention",
            "commands",
            "share",
            "camera",
            "screenshot",
            "tiles"
        ]
    );
}

#[tokio::test]
async fn the_card_lists_what_is_asked_with_its_surfaces_lines() {
    let r = rig();
    let (request, results) = r
        .ask(&["commands", "projects", "background"])
        .await
        .unwrap();
    assert!(request > 0);
    assert_eq!(result(&results, "projects"), ("pending", Some("asking")));
    assert_eq!(result(&results, "commands"), ("pending", Some("asking")));
    // Never shown, never described.
    assert_eq!(
        result(&results, "background"),
        ("unsupported", Some("unknown"))
    );
    let card = r.card().await;
    assert_eq!(card["kind"], KIND);
    assert_eq!(card["appId"], APP);
    let body = &card["body"];
    assert_eq!(body["title"], "Let Agents use these?");
    // The registry's order, not the request's.
    let rows: Vec<&str> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(rows, ["projects", "commands"]);
    assert_eq!(body["items"][0]["name"], "Projects");
    assert_eq!(
        body["items"][0]["lines"],
        json!(grants::PROJECTS.lines("Agents", false).0)
    );
    // The same lines as Projects1's own card.
    let own = crate::project::bus::card_body("Agents", false);
    assert_eq!(
        body["items"][0]["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap())
            .collect::<Vec<_>>()
            .join("\n"),
        own["body"].as_str().unwrap()
    );
    assert_eq!(body["granted"], json!([]));
}

#[tokio::test]
async fn allow_selected_stores_yes_for_the_ticked_rows_only() {
    let r = rig();
    let (request, _) = r.ask(&["projects", "attention", "commands"]).await.unwrap();
    r.answer(
        0,
        json!({"answer": "allow", "allowed": ["projects", "commands", "evil"]}),
    )
    .await;
    let answered = r.answered().await;
    assert_eq!(answered.len(), 1);
    let (owner, req, results) = &answered[0];
    assert_eq!(owner, OWNER);
    assert_eq!(*req, request);
    assert_eq!(result(results, "projects"), ("approved", None));
    assert_eq!(result(results, "commands"), ("approved", None));
    // Unticked: nothing stored, its own card asks later.
    assert_eq!(result(results, "attention"), ("pending", Some("unticked")));
    let answers = r.answers();
    assert_eq!(
        answers,
        [
            (
                "strata-projects".into(),
                "projects".into(),
                APP.into(),
                true,
                String::new()
            ),
            // The commands grant's id is the app's, and its label the name.
            (
                "strata-commands".into(),
                APP.into(),
                APP.into(),
                true,
                "Agents".into()
            ),
        ]
    );
    r.no_cards().await;
}

#[tokio::test]
async fn deny_all_stores_no_for_every_row() {
    let r = rig();
    r.ask(&["projects", "attention"]).await.unwrap();
    r.answer(0, json!({"answer": "deny"})).await;
    let (_, _, results) = r.answered().await.remove(0);
    assert_eq!(result(&results, "projects"), ("denied", None));
    assert_eq!(result(&results, "attention"), ("denied", None));
    let stored: Vec<(String, bool)> = r.answers().into_iter().map(|a| (a.0, a.3)).collect();
    assert_eq!(
        stored,
        [
            ("strata-projects".to_owned(), false),
            ("strata-attention".to_owned(), false)
        ]
    );
    // Denied is not asked again: no card, and the reply says so.
    let (request, results) = r.ask(&["projects"]).await.unwrap();
    assert_eq!(request, 0);
    assert_eq!(result(&results, "projects"), ("denied", Some("stored")));
}

#[tokio::test]
async fn not_now_stores_nothing_and_puts_the_card_off() {
    let r = rig();
    r.ask(&["projects", "attention"]).await.unwrap();
    r.answer(1, json!({})).await;
    let (_, _, results) = r.answered().await.remove(0);
    assert_eq!(result(&results, "projects"), ("pending", Some("dismissed")));
    assert_eq!(
        result(&results, "attention"),
        ("pending", Some("dismissed"))
    );
    assert!(r.answers().is_empty());
    r.no_cards().await;
    // No card again until strata-core restarts.
    let (request, results) = r.ask(&["projects"]).await.unwrap();
    assert_eq!(request, 0);
    assert_eq!(result(&results, "projects"), ("pending", Some("dismissed")));
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn an_answer_of_another_shape_is_not_now() {
    let r = rig();
    r.ask(&["projects"]).await.unwrap();
    r.answer(0, json!({"allowed": ["projects"]})).await;
    let (_, _, results) = r.answered().await.remove(0);
    assert_eq!(result(&results, "projects"), ("pending", Some("dismissed")));
    assert!(r.answers().is_empty());
}

#[tokio::test]
async fn a_card_no_shell_showed_stores_nothing_and_asks_again() {
    let r = rig();
    r.ask(&["projects"]).await.unwrap();
    r.answer(2, json!({})).await;
    let (_, _, results) = r.answered().await.remove(0);
    assert_eq!(result(&results, "projects"), ("pending", Some("unshown")));
    assert!(r.answers().is_empty());
    r.no_cards().await;
    let (request, _) = r.ask(&["projects"]).await.unwrap();
    assert!(request > 0);
    r.card().await;
}

#[tokio::test]
async fn granted_items_are_locked_and_denied_ones_left_out() {
    let r = rig();
    r.set("strata-projects", "projects", "yes");
    r.set("strata-attention", "urgent", "no");
    let (_, results) = r.ask(&["projects", "attention", "commands"]).await.unwrap();
    assert_eq!(result(&results, "projects"), ("approved", Some("stored")));
    assert_eq!(result(&results, "attention"), ("denied", Some("stored")));
    assert_eq!(result(&results, "commands"), ("pending", Some("asking")));
    let body = r.card().await["body"].clone();
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    assert_eq!(body["items"][0]["id"], "commands");
    assert_eq!(
        body["granted"],
        json!([{"id": "projects", "name": "Projects", "by": "stored"}])
    );
}

#[tokio::test]
async fn nothing_to_ask_shows_no_card() {
    let r = rig();
    r.set("strata-projects", "projects", "yes");
    let (request, results) = r.ask(&["projects", "background"]).await.unwrap();
    assert_eq!(request, 0);
    assert_eq!(result(&results, "projects"), ("approved", Some("stored")));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn nix_comes_first_and_is_never_written() {
    let r = rig_with(
        Store::default(),
        &[("projects", APP, true), ("attention", APP, false)],
    );
    // The store says otherwise: Nix wins.
    r.set("strata-projects", "projects", "no");
    let (_, results) = r.ask(&["projects", "attention", "commands"]).await.unwrap();
    assert_eq!(result(&results, "projects"), ("approved", Some("nix")));
    assert_eq!(result(&results, "attention"), ("denied", Some("nix")));
    let body = r.card().await["body"].clone();
    assert_eq!(
        body["granted"],
        json!([{"id": "projects", "name": "Projects", "by": "nix"}])
    );
    r.answer(0, json!({"answer": "deny"})).await;
    r.answered().await;
    let tables: Vec<String> = r.answers().into_iter().map(|a| a.0).collect();
    assert_eq!(tables, ["strata-commands"]);
}

#[tokio::test]
async fn a_flatpak_is_not_offered_the_terminal() {
    let r = rig();
    let mut a = asker(APP, OWNER);
    a.sandboxed = true;
    let (_, results) = r
        .batch
        .request(&a, &ids(&["projects"]), &TileAsks::new())
        .await
        .unwrap();
    assert_eq!(results["projects"].omitted, ["terminal"]);
    let lines = r.card().await["body"]["items"][0]["lines"].clone();
    assert_eq!(lines, json!(grants::PROJECTS.lines("Agents", true).0));
    assert_eq!(lines.as_array().unwrap().len(), 3);
}

/// #588: a row says when its denial does not bind the app, as the grant's
/// own card does.
#[tokio::test]
async fn a_host_apps_rows_say_which_denials_do_not_bind_it() {
    let items = [
        "projects",
        "attention",
        "commands",
        "share",
        "camera",
        "screenshot",
    ];
    for (sandboxed, expected) in [
        (false, vec!["projects", "camera", "screenshot"]),
        (true, vec![]),
    ] {
        let r = rig();
        let mut a = asker(APP, OWNER);
        a.sandboxed = sandboxed;
        a.portal = true;
        r.batch
            .request(&a, &ids(&items), &TileAsks::new())
            .await
            .unwrap();
        let rows = r.card().await["body"]["items"].clone();
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), items.len());
        let advisory: Vec<&str> = rows
            .iter()
            .filter(|i| i["advisory"] == true)
            .map(|i| i["id"].as_str().unwrap())
            .collect();
        assert_eq!(advisory, expected, "sandboxed: {sandboxed}");
    }
}

#[tokio::test]
async fn one_card_an_app_and_eight_apps() {
    let r = rig();
    r.ask(&["projects"]).await.unwrap();
    assert!(matches!(
        r.ask(&["attention"]).await,
        Err(Refused::InUse(_))
    ));
    for i in 1..PENDING_APPS_MAX {
        r.batch
            .request(
                &asker(&format!("org.example.A{i}"), &format!(":1.{}", 20 + i)),
                &ids(&["projects"]),
                &TileAsks::new(),
            )
            .await
            .unwrap();
    }
    assert!(matches!(
        r.batch
            .request(
                &asker("org.example.Late", ":1.99"),
                &ids(&["projects"]),
                &TileAsks::new()
            )
            .await,
        Err(Refused::TooMany(_))
    ));
}

#[tokio::test]
async fn an_answer_given_meanwhile_stands() {
    let r = rig();
    r.ask(&["projects", "attention"]).await.unwrap();
    // Its own card answered first.
    r.set("strata-projects", "projects", "yes");
    r.answer(0, json!({"answer": "deny"})).await;
    let (_, _, results) = r.answered().await.remove(0);
    assert_eq!(result(&results, "projects"), ("approved", Some("stored")));
    assert_eq!(result(&results, "attention"), ("denied", None));
    let tables: Vec<String> = r.answers().into_iter().map(|a| a.0).collect();
    assert_eq!(tables, ["strata-attention"]);
}

#[tokio::test]
async fn the_card_goes_with_its_app() {
    let r = rig();
    r.ask(&["projects"]).await.unwrap();
    r.card().await;
    r.batch.owner_gone(OWNER);
    r.no_cards().await;
    assert!(r.answers().is_empty());
    assert!(r.signals.0.lock().unwrap().is_empty());
    // Room again.
    r.ask(&["projects"]).await.unwrap();
}

#[tokio::test]
async fn a_store_that_does_not_answer_asks_nothing() {
    let r = rig_with(
        Store {
            broken: true,
            ..Store::default()
        },
        &[],
    );
    let (request, results) = r.ask(&["projects"]).await.unwrap();
    assert_eq!(request, 0);
    assert_eq!(result(&results, "projects"), ("pending", Some("store")));
}

#[tokio::test]
async fn the_commands_row_lists_the_commands_set() {
    let r = rig();
    r.batch.use_command_labels(Arc::new(|app: &str| {
        if app == APP {
            vec!["New session".into(), "Resume".into()]
        } else {
            Vec::new()
        }
    }));
    r.ask(&["commands"]).await.unwrap();
    assert_eq!(
        r.card().await["body"]["items"][0]["lines"],
        json!(["New session", "Resume"])
    );
}

#[tokio::test]
async fn the_share_row_says_what_share1s_card_says() {
    let r = rig();
    r.batch.use_share_labels(Arc::new(|app: &str| {
        if app == APP {
            vec!["Send to a chat".into()]
        } else {
            Vec::new()
        }
    }));
    r.ask(&["share"]).await.unwrap();
    let lines = r.card().await["body"]["items"][0]["lines"].clone();
    let target = crate::sendto::Target {
        id: "chat".into(),
        label: "Send to a chat".into(),
        accepts: vec!["image/*".into()],
        multiple: false,
        opens: true,
        hint: String::new(),
        glyph: String::new(),
        glyph_path: String::new(),
        icon: String::new(),
        enabled: true,
    };
    let own = crate::sendto::card_body("Agents", &[target]);
    let joined: Vec<&str> = lines
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap())
        .collect();
    assert_eq!(own["body"], joined.join("\n"));
}

#[tokio::test]
async fn an_answer_is_stored_whole_when_the_app_leaves_meanwhile() {
    let r = rig();
    r.ask(&["projects", "attention", "commands"]).await.unwrap();
    r.card().await;
    // Answered, and the app is gone before its task runs on.
    r.batch.answering(APP, 1);
    r.batch.owner_gone(OWNER);
    r.answer(0, json!({"answer": "deny"})).await;
    for _ in 0..200 {
        if r.answers().len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert_eq!(r.answers().len(), 3);
    // Nobody to tell.
    assert!(r.signals.0.lock().unwrap().is_empty());
}

const PORTALS: [&str; 2] = ["camera", "screenshot"];

#[tokio::test]
async fn the_portals_are_stored_where_the_portal_reads_them() {
    let r = rig();
    let (request, results) = r.ask(&["screenshot", "camera", "projects"]).await.unwrap();
    assert_eq!(request, 1);
    assert_eq!(result(&results, "camera"), ("pending", Some("asking")));
    let items = r.card().await["body"]["items"].clone();
    let names: Vec<&str> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Projects", "Camera", "Screenshot"]);
    r.answer(0, json!({"answer": "allow", "allowed": ["camera"]}))
        .await;
    let (_, _, results) = r.answered().await.remove(0);
    assert_eq!(result(&results, "camera"), ("approved", None));
    assert_eq!(
        result(&results, "screenshot"),
        ("pending", Some("unticked"))
    );
    assert_eq!(
        r.answers(),
        [(
            "devices".to_owned(),
            "camera".to_owned(),
            APP.to_owned(),
            true,
            String::new()
        )]
    );
}

#[tokio::test]
async fn deny_all_denies_the_portals_too() {
    let r = rig();
    r.ask(&PORTALS).await.unwrap();
    r.answer(0, json!({"answer": "deny"})).await;
    let (_, _, results) = r.answered().await.remove(0);
    for id in PORTALS {
        assert_eq!(result(&results, id), ("denied", None));
    }
    let stored: Vec<(String, bool)> = r.answers().into_iter().map(|a| (a.0, a.3)).collect();
    assert_eq!(
        stored,
        [
            ("devices".to_owned(), false),
            ("screenshot".to_owned(), false)
        ]
    );
}

#[tokio::test]
async fn an_app_the_portal_does_not_know_gets_no_portal_row() {
    // Nix and the store have answers the portal would never read for it.
    let r = rig_with(Store::default(), &[("camera", APP, true)]);
    r.set("screenshot", "screenshot", "yes");
    let mut a = asker(APP, OWNER);
    a.portal = false;
    let (request, results) = r
        .batch
        .request(&a, &ids(&PORTALS), &TileAsks::new())
        .await
        .unwrap();
    assert_eq!(request, 0);
    for id in PORTALS {
        assert_eq!(result(&results, id), ("unsupported", Some("unidentified")));
    }
    // strata's own are asked for all the same.
    let (request, _) = r
        .batch
        .request(&a, &ids(&["camera", "projects"]), &TileAsks::new())
        .await
        .unwrap();
    assert_eq!(request, 1);
    assert_eq!(r.card().await["body"]["granted"], json!([]));
    r.answer(0, json!({"answer": "deny"})).await;
    r.answered().await;
    let tables: Vec<String> = r.answers().into_iter().map(|a| a.0).collect();
    assert_eq!(tables, ["strata-projects"]);
}

#[tokio::test]
async fn a_flatpak_with_every_device_gets_no_camera_row() {
    let r = rig();
    let mut a = asker(APP, OWNER);
    a.sandboxed = true;
    a.all_devices = true;
    let (_, results) = r
        .batch
        .request(&a, &ids(&PORTALS), &TileAsks::new())
        .await
        .unwrap();
    assert_eq!(result(&results, "camera"), ("unsupported", Some("direct")));
    assert_eq!(result(&results, "screenshot"), ("pending", Some("asking")));
    assert_eq!(r.card().await["body"]["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn ask_every_time_is_kept() {
    let r = rig();
    r.set("devices", "camera", "ask");
    let (request, results) = r.ask(&PORTALS).await.unwrap();
    assert_eq!(request, 1);
    assert_eq!(result(&results, "camera"), ("pending", Some("ask")));
    // Chosen for the other while the card is up.
    r.set("screenshot", "screenshot", "ask");
    r.answer(0, json!({"answer": "allow", "allowed": ["screenshot"]}))
        .await;
    let (_, _, results) = r.answered().await.remove(0);
    for id in PORTALS {
        assert_eq!(result(&results, id), ("pending", Some("ask")));
    }
    assert!(r.answers().is_empty());
}

#[test]
fn a_portals_values_are_read_as_the_portal_does() {
    let of = |p: &Permission, v: &[&str]| Held::of(p.portal, Some(&ids(v)));
    let camera = &grants::CAMERA;
    assert_eq!(of(camera, &["yes"]), Held::Approved);
    assert_eq!(of(camera, &["no"]), Held::Denied);
    assert_eq!(of(camera, &["ask"]), Held::Ask);
    for unset in [&["yes", "x"][..], &["maybe"], &[]] {
        assert_eq!(of(camera, unset), Held::None, "{unset:?}");
    }
    assert_eq!(Held::of(camera.portal, None), Held::None);
    // strata's own tables have no `ask`.
    assert_eq!(of(&grants::PROJECTS, &["ask"]), Held::None);
}

#[tokio::test]
async fn the_portals_answers_in_nix_are_the_batchs() {
    let nix = |table: &str, id: &str, allow: &str| crate::portal::permissions::NixGrant {
        table: table.into(),
        id: id.into(),
        app: APP.into(),
        values: vec![allow.into()],
    };
    let answers: Vec<_> = nix_portal(&[
        nix("devices", "camera", "yes"),
        nix("devices", "microphone", "yes"),
        nix("screenshot", "screenshot", "no"),
        nix("background", "background", "yes"),
        nix("strata-projects", "projects", "yes"),
    ])
    .collect();
    assert_eq!(
        answers,
        [
            ("camera".to_owned(), APP.to_owned(), true),
            ("screenshot".to_owned(), APP.to_owned(), false)
        ]
    );
    let r = rig_with(
        Store::default(),
        &[("camera", APP, true), ("screenshot", APP, false)],
    );
    let (request, results) = r.ask(&PORTALS).await.unwrap();
    assert_eq!(request, 0);
    assert_eq!(result(&results, "camera"), ("approved", Some("nix")));
    assert_eq!(result(&results, "screenshot"), ("denied", Some("nix")));
}

/// The tiles as the app describes them on the bus.
fn described(tiles: &[(&str, zbus::zvariant::Value<'static>)]) -> TileAsks {
    let map: HashMap<String, zbus::zvariant::Value<'static>> = tiles
        .iter()
        .map(|(id, v)| ((*id).to_owned(), v.try_clone().unwrap()))
        .collect();
    let value = zbus::zvariant::Value::from(map);
    dbus::tile_asks(&HashMap::from([(
        "tiles".to_owned(),
        value.try_to_owned().unwrap(),
    )]))
}

fn tile(label: &str, kind: &str, menu: bool) -> zbus::zvariant::Value<'static> {
    use zbus::zvariant::Value as V;
    V::from(HashMap::from([
        ("label".to_owned(), V::from(label.to_owned())),
        ("kind".to_owned(), V::from(kind.to_owned())),
        ("menu".to_owned(), V::from(menu)),
    ]))
}

impl Rig {
    async fn ask_tiles(&self, items: &[&str], tiles: &TileAsks) -> Result<(u32, Results), Refused> {
        self.batch
            .request(&asker(APP, OWNER), &ids(items), tiles)
            .await
    }
}

#[test]
fn tile_items_are_checked() {
    let longest = format!("tiles:{}", "x".repeat(tiles::TILE_ID_MAX));
    assert!(check_items(&ids(&["projects", "tiles:cpu", &longest])).is_ok());
    // The bare kind is an id this strata does not ask for, as it was.
    assert!(check_items(&ids(&["tiles"])).is_ok());
    let too_long = format!("{longest}x");
    for bad in [
        "tiles:",
        "tiles:Cpu",
        "tiles:a/b",
        "tiles:a:b",
        "x:cpu",
        &too_long,
    ] {
        assert!(
            matches!(check_items(&ids(&[bad])), Err(Refused::Invalid(_))),
            "{bad}"
        );
    }
    let mut items: Vec<String> = (0..tiles::PER_APP_MAX)
        .map(|i| format!("tiles:t{i}"))
        .collect();
    assert!(check_items(&items).is_ok());
    items.push("tiles:more".into());
    assert!(matches!(check_items(&items), Err(Refused::Invalid(_))));
}

#[test]
fn tiles_are_read_from_the_options() {
    use zbus::zvariant::Value as V;
    let bad = |k: &str, v: V<'static>| {
        let mut m = HashMap::from([("kind".to_owned(), V::from("text"))]);
        m.insert(k.to_owned(), v);
        V::from(m)
    };
    let got = described(&[
        ("ok", tile("a\nb\u{202e}c", "toggle", true)),
        ("long", tile(&"x".repeat(40), "text", false)),
        ("bare", bad("color", V::from("red"))),
        ("kindless", V::from(HashMap::from([("label", "x")]))),
        ("odd", tile("x", "window", false)),
        ("label", bad("label", V::from(3))),
        ("menu", bad("menu", V::from("yes"))),
        ("string", V::from("x")),
    ]);
    let mut kept: Vec<&str> = got.keys().map(String::as_str).collect();
    kept.sort_unstable();
    assert_eq!(kept, ["bare", "long", "ok"]);
    assert_eq!(
        got["ok"],
        TileAsk {
            label: "a bc".into(),
            kind: tiles::Kind::Toggle,
            menu: true
        }
    );
    assert_eq!(got["long"].label.chars().count(), tiles::LABEL_MAX);
    assert_eq!(got["bare"].label, "");
    // Not a dictionary at all, or none.
    let odd = HashMap::from([("tiles".to_owned(), V::from("x").try_to_owned().unwrap())]);
    assert!(dbus::tile_asks(&odd).is_empty());
    assert!(dbus::tile_asks(&HashMap::new()).is_empty());
}

#[tokio::test]
async fn a_tile_row_says_what_its_own_card_says_and_is_stored_as_its_own() {
    let r = rig();
    let asks = described(&[
        ("vpn", tile("VPN", "toggle", true)),
        ("cpu", tile("", "text", false)),
    ]);
    let (request, results) = r
        .ask_tiles(&["tiles:vpn", "tiles:cpu", "projects"], &asks)
        .await
        .unwrap();
    assert!(request > 0);
    assert_eq!(result(&results, "tiles:vpn"), ("pending", Some("asking")));
    let items = r.card().await["body"]["items"].clone();
    assert_eq!(items[0]["id"], "projects");
    assert_eq!(
        items[1],
        json!({"id": "tiles:vpn", "name": "Overlay tile \u{201c}VPN\u{201d}", "lines": ["Toggle with a menu"], "advisory": false})
    );
    // No label: its id, as on its own card.
    assert_eq!(
        items[2],
        json!({"id": "tiles:cpu", "name": "Overlay tile \u{201c}cpu\u{201d}", "lines": ["Information only"], "advisory": false})
    );
    let props = tiles::Props {
        label: "VPN".into(),
        items: vec![tiles::Item::default()],
        ..Default::default()
    };
    let own = tiles::card_body("Agents", "vpn", tiles::Kind::Toggle, &props);
    assert_eq!(own["body"], items[1]["lines"][0]);
    r.answer(0, json!({"answer": "allow", "allowed": ["tiles:vpn"]}))
        .await;
    let (_, _, results) = r.answered().await.remove(0);
    assert_eq!(result(&results, "tiles:vpn"), ("approved", None));
    assert_eq!(result(&results, "tiles:cpu"), ("pending", Some("unticked")));
    assert_eq!(
        r.answers(),
        [(
            tiles::TABLE.to_owned(),
            format!("{APP}/vpn"),
            APP.to_owned(),
            true,
            "VPN".to_owned()
        )]
    );
}

#[tokio::test]
async fn deny_all_and_not_now_are_a_tiles_too() {
    let asks = described(&[("vpn", tile("VPN", "button", false))]);
    let r = rig();
    r.ask_tiles(&["tiles:vpn"], &asks).await.unwrap();
    r.answer(1, json!({})).await;
    r.answered().await;
    assert!(r.answers().is_empty());
    let (request, results) = r.ask_tiles(&["tiles:vpn"], &asks).await.unwrap();
    assert_eq!(request, 0);
    assert_eq!(
        result(&results, "tiles:vpn"),
        ("pending", Some("dismissed"))
    );

    let r = rig();
    r.ask_tiles(&["tiles:vpn"], &asks).await.unwrap();
    r.answer(0, json!({"answer": "deny"})).await;
    let (_, _, results) = r.answered().await.remove(0);
    assert_eq!(result(&results, "tiles:vpn"), ("denied", None));
    let (request, results) = r.ask_tiles(&["tiles:vpn"], &asks).await.unwrap();
    assert_eq!(request, 0);
    assert_eq!(result(&results, "tiles:vpn"), ("denied", Some("stored")));
}

#[tokio::test]
async fn a_tile_not_described_is_unsupported() {
    // Whatever Nix and the store say.
    let key = format!("{APP}/nixed");
    let r = rig_with(Store::default(), &[("tiles", &key, true)]);
    r.set(tiles::TABLE, &format!("{APP}/held"), "yes");
    let (request, results) = r
        .ask(&[
            "tiles:new",
            "tiles:nixed",
            "tiles:held",
            "tiles",
            "projects",
        ])
        .await
        .unwrap();
    assert!(request > 0);
    for id in ["tiles:new", "tiles:nixed", "tiles:held"] {
        assert_eq!(result(&results, id), ("unsupported", Some("invalid")));
    }
    assert_eq!(result(&results, "tiles"), ("unsupported", Some("unknown")));
    let body = r.card().await["body"].clone();
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    assert_eq!(body["granted"], json!([]));
}

#[tokio::test]
async fn a_tiles_answers_in_nix_and_the_store_come_first() {
    let (on, off) = (format!("{APP}/on"), format!("{APP}/off"));
    // Another app's tile of the same id is not this one's.
    let r = rig_with(
        Store::default(),
        &[
            ("tiles", &on, true),
            ("tiles", &off, false),
            ("tiles", "org.example.Other/new", true),
        ],
    );
    r.set(tiles::TABLE, &on, "no");
    r.set(tiles::TABLE, &format!("{APP}/held"), "yes");
    let asks = described(&[
        ("on", tile("On", "text", false)),
        ("off", tile("Off", "text", false)),
        ("held", tile("Held", "text", false)),
        ("new", tile("New", "slider", false)),
    ]);
    let (_, results) = r
        .ask_tiles(&["tiles:on", "tiles:off", "tiles:held", "tiles:new"], &asks)
        .await
        .unwrap();
    assert_eq!(result(&results, "tiles:on"), ("approved", Some("nix")));
    assert_eq!(result(&results, "tiles:off"), ("denied", Some("nix")));
    assert_eq!(result(&results, "tiles:held"), ("approved", Some("stored")));
    assert_eq!(result(&results, "tiles:new"), ("pending", Some("asking")));
    let body = r.card().await["body"].clone();
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        body["granted"],
        json!([
            {"id": "tiles:on", "name": "Overlay tile \u{201c}On\u{201d}", "by": "nix"},
            {"id": "tiles:held", "name": "Overlay tile \u{201c}Held\u{201d}", "by": "stored"},
        ])
    );
    r.answer(0, json!({"answer": "deny"})).await;
    r.answered().await;
    let written: Vec<String> = r.answers().into_iter().map(|a| a.1).collect();
    assert_eq!(written, [format!("{APP}/new")]);
}

// Over a private bus (skipped without dbus-daemon).

/// `camera` as `Permissions1.Request` answers `app` for it. The bus has no
/// permission store, so a row that would be asked about says `store`.
async fn camera_over_the_bus(app: &zbus::Connection) -> (String, String) {
    let reply = app
        .call_method(
            Some(NAME),
            PATH,
            Some(INTERFACE),
            "Request",
            &(
                APP,
                vec!["camera"],
                HashMap::<&str, zbus::zvariant::Value>::new(),
            ),
        )
        .await
        .unwrap();
    type Results = HashMap<String, HashMap<String, zbus::zvariant::OwnedValue>>;
    let (request, results): (u32, Results) = reply.body().deserialize().unwrap();
    assert_eq!(request, 0);
    let said = |key: &str| {
        <&str>::try_from(&*results["camera"][key])
            .unwrap()
            .to_owned()
    };
    (said("result"), said("reason"))
}

/// `PickColor` passed on by `frontend` for `app`, as `id`.
async fn passed_on(frontend: &zbus::Connection, app: &zbus::Connection, id: &str) {
    let app = app.unique_name().unwrap()[1..].replace('.', "_");
    let handle = format!("/org/freedesktop/portal/desktop/request/{app}/t");
    frontend
        .call_method(
            Some(crate::portal::NAME),
            crate::portal::PATH,
            Some("org.freedesktop.impl.portal.Screenshot"),
            "PickColor",
            &(
                zbus::zvariant::ObjectPath::try_from(handle).unwrap(),
                id,
                "",
                HashMap::<&str, zbus::zvariant::Value>::new(),
            ),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn an_id_the_portal_passed_on_is_one_it_knows() {
    use crate::notifications::tests::{connect, private_bus};
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let builder = || zbus::connection::Builder::address(address.as_str()).unwrap();
    let callers = crate::portal::callers::Callers::new();
    let r = rig();
    let _backend = crate::portal::start(
        builder(),
        r.hub.clone(),
        r.dialogs.clone(),
        crate::portal::settings::Settings::new(std::path::PathBuf::new()),
        None,
        crate::portal::tests::FakeCapture::new(),
        None,
        None,
        None,
        Arc::new(crate::portal::chooser::Defaults { mimeapps: None }),
        None,
        crate::portal::tests::sandboxes(),
        callers.clone(),
    )
    .await
    .unwrap();
    // Every caller is a host process with no unit of its own.
    let _service = dbus::start(
        builder(),
        Batch::new(r.dialogs.clone(), []),
        Arc::new(|_| crate::extapp::Caller::default()),
        Arc::new(|id: &str| id.to_owned()),
        callers,
    )
    .await
    .unwrap();
    let unknown = ("unsupported".to_owned(), "unidentified".to_owned());
    let known = ("pending".to_owned(), "store".to_owned());
    let app = connect(&address).await;
    app.request_name(APP).await.unwrap();
    assert_eq!(camera_over_the_bus(&app).await, unknown);

    // Only the frontend is believed.
    let stranger = connect(&address).await;
    let frontend = connect(&address).await;
    frontend
        .request_name("org.freedesktop.portal.Desktop")
        .await
        .unwrap();
    passed_on(&stranger, &app, APP).await;
    assert_eq!(camera_over_the_bus(&app).await, unknown);
    // Another connection's id is not this one's.
    passed_on(&frontend, &stranger, APP).await;
    assert_eq!(camera_over_the_bus(&app).await, unknown);

    passed_on(&frontend, &app, APP).await;
    assert_eq!(camera_over_the_bus(&app).await, known);

    // A frontend that restarts has forgotten what was registered with it.
    frontend
        .release_name("org.freedesktop.portal.Desktop")
        .await
        .unwrap();
    let restarted = connect(&address).await;
    restarted
        .request_name("org.freedesktop.portal.Desktop")
        .await
        .unwrap();
    assert_eq!(camera_over_the_bus(&app).await, unknown);
    passed_on(&restarted, &app, "").await;
    assert_eq!(camera_over_the_bus(&app).await, unknown);
}
