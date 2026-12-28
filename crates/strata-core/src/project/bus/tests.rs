use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Map, Value};

use super::*;
use crate::portal::dialog::{BoxFuture as DialogFuture, Placer};

const APP: &str = "org.example.Editor";
const OWNER: &str = ":1.10";

/// The permission store's table, in memory.
#[derive(Default)]
struct FakeGrants {
    values: Mutex<HashMap<(String, String), Vec<String>>>,
    answers: Mutex<Vec<(String, String, bool, String)>>,
    broken: bool,
    /// Revokes the app in the store during the first lookup, as the
    /// palette's Tab could.
    revoke_during_lookup: Mutex<Option<std::sync::Weak<Projects>>>,
}

impl Grants for FakeGrants {
    fn lookup<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<Option<Vec<String>>>> {
        Box::pin(async move {
            if self.broken {
                return Err(zbus::Error::Failure("down".into()));
            }
            let revoke = self.revoke_during_lookup.lock().unwrap().take();
            if let Some(projects) = revoke.and_then(|w| w.upgrade()) {
                let found = self
                    .values
                    .lock()
                    .unwrap()
                    .get(&(key.to_owned(), app.to_owned()))
                    .cloned();
                self.values
                    .lock()
                    .unwrap()
                    .insert((key.to_owned(), app.to_owned()), vec!["no".to_owned()]);
                let now = HashMap::from([(app.to_owned(), vec!["no".to_owned()])]);
                projects.store_changed(GRANT_ID, Some(&now)).await;
                // What this lookup read, before the revoke.
                return Ok(found);
            }
            Ok(self
                .values
                .lock()
                .unwrap()
                .get(&(key.to_owned(), app.to_owned()))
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
            self.answers.lock().unwrap().push((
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
struct FakeSignals(Mutex<Vec<String>>);

impl FakeSignals {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl Signals for FakeSignals {
    fn approval<'a>(&'a self, owner: &'a str, approval: Approval) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push(format!("{owner} approval {}", approval.as_str()));
        })
    }

    fn projects_changed<'a>(&'a self, owner: &'a str, records: &'a [Record]) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let names: Vec<&str> = records.iter().map(|r| r.name.as_str()).collect();
            self.0
                .lock()
                .unwrap()
                .push(format!("{owner} projects {}", names.join(",")));
        })
    }

    fn active_changed<'a>(&'a self, owner: &'a str, project: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push(format!("{owner} active {project}"));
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
    projects: Arc<Projects>,
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    grants: Arc<FakeGrants>,
    signals: Arc<FakeSignals>,
}

fn rig_with(grants: FakeGrants, nix: &[(&str, bool)]) -> Rig {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
    let projects = Projects::new(
        dialogs.clone(),
        nix.iter().map(|(a, b)| ((*a).to_owned(), *b)),
        None,
    );
    projects.set_colours(colours());
    let grants = Arc::new(grants);
    let signals = Arc::new(FakeSignals::default());
    projects.attach(grants.clone(), signals.clone());
    Rig {
        projects,
        hub,
        dialogs,
        grants,
        signals,
    }
}

fn rig() -> Rig {
    rig_with(FakeGrants::default(), &[])
}

fn colours() -> Vec<String> {
    vec!["#89b4fa".into(), "#fab387".into(), "#a6e3a1".into()]
}

/// The `projects` part as the project service publishes it, cut down.
fn part() -> Value {
    json!([
        {"id": 1, "name": "Home", "path": "/home/me", "workspace": "1", "open": true,
         "active": false, "monitor": "DP-1", "windows": 3, "terminals": 1,
         "lastOpenedAt": 100, "color": null, "home": true,
         "defaultPermissionMode": null, "firstOpen": null},
        {"id": 7, "name": "strata", "path": "/home/me/src/strata", "workspace": "strata",
         "open": true, "active": true, "monitor": "DP-1", "windows": 4, "terminals": 2,
         "lastOpenedAt": 300, "color": 4, "home": false,
         "defaultPermissionMode": "plan", "defaultModel": "opus", "approvePullRequest": true},
        {"id": 3, "name": "notes", "path": "/home/me/src/notes", "workspace": "notes",
         "open": false, "active": false, "monitor": null, "windows": 0, "terminals": 0,
         "lastOpenedAt": null, "color": null, "home": false}
    ])
}

impl Rig {
    async fn register(&self, owner: &str, app: &str) -> Result<Approval, Refused> {
        let name = app.rsplit('.').next().unwrap_or(app);
        self.projects.register(owner, app, name, false).await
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

    fn answer(&self, id: u64, response: u32) {
        self.dialogs.shown(id).unwrap();
        self.dialogs.answer(id, response, Map::new()).unwrap();
    }

    fn store(&self, app: &str, value: &str) {
        self.grants.values.lock().unwrap().insert(
            (GRANT_ID.to_owned(), app.to_owned()),
            vec![value.to_owned()],
        );
    }
}

async fn until(cond: impl Fn() -> bool) {
    for _ in 0..400 {
        if cond() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("it never came about");
}

// The record.

#[test]
fn records_hold_only_the_public_keys() {
    let records = records_of(&part(), &colours());
    // Open first, newest first; then the closed one.
    let names: Vec<&str> = records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["strata", "Home", "notes"]);
    let strata = &records[0];
    assert_eq!(
        strata,
        &Record {
            id: "7".into(),
            name: "strata".into(),
            path: "/home/me/src/strata".into(),
            open: true,
            active: true,
            home: false,
            // Index 4 of three hues, as Theme.projectColor takes it.
            color: Some("#fab387".into()),
            last_opened: Some(300),
        }
    );
    // Home and a closed project have no colour; never opened, no time.
    assert_eq!(records[1].color, None);
    assert!(records[1].home);
    assert_eq!(records[2].color, None);
    assert_eq!(records[2].last_opened, None);

    // Over D-Bus: these keys and no others (no workspace, monitor, counts
    // or agent settings).
    let keys: BTreeSet<String> = dbus::dict(strata).into_keys().collect();
    assert_eq!(
        keys,
        [
            "id",
            "name",
            "path",
            "open",
            "active",
            "home",
            "color",
            "last-opened"
        ]
        .into_iter()
        .map(String::from)
        .collect()
    );
    let keys: BTreeSet<String> = dbus::dict(&records[2]).into_keys().collect();
    assert!(!keys.contains("color") && !keys.contains("last-opened"));
}

#[test]
fn records_without_hues_have_no_colour_and_bad_entries_are_skipped() {
    let records = records_of(&part(), &[]);
    assert!(records.iter().all(|r| r.color.is_none()));
    let odd = json!([{"id": "x", "path": "/a"}, {"id": 2}, {"id": 5, "path": "/b",
        "name": "a\nb\u{202E}c"}]);
    let records = records_of(&odd, &colours());
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].name, "a bc");
    assert_eq!(records_of(&json!(null), &colours()), Vec::new());
}

#[test]
fn records_are_capped() {
    let many: Vec<Value> = (0..300)
        .map(|i| json!({"id": i, "name": format!("p{i}"), "path": format!("/p{i}")}))
        .collect();
    assert_eq!(records_of(&json!(many), &[]).len(), PROJECTS_MAX);
}

#[test]
fn the_active_project_is_an_id_or_empty() {
    assert_eq!(active_of(&json!({"activeProject": 7})), "7");
    assert_eq!(active_of(&json!({"activeProject": null})), "");
    assert_eq!(active_of(&json!({})), "");
}

#[test]
fn colours_are_read_from_theme_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("theme.json");
    std::fs::write(
        &path,
        r##"{"colours": {}, "projectColours": ["#89B4FA", "red", "#fab387"], "appearance": {}}"##,
    )
    .unwrap();
    assert_eq!(
        read_colours(&path),
        Some(vec!["#89b4fa".to_owned(), "#fab387".to_owned()])
    );
    assert_eq!(read_colours(&dir.path().join("missing.json")), None);
    std::fs::write(&path, "not json").unwrap();
    assert_eq!(read_colours(&path), None);
}

// Registering and the grant.

#[tokio::test]
async fn nothing_is_read_before_register() {
    let r = rig_with(FakeGrants::default(), &[(APP, true)]);
    r.projects.set_projects(&part());
    assert!(matches!(
        r.projects.list(OWNER),
        Err(Refused::NotRegistered(_))
    ));
    assert!(matches!(
        r.projects.active(OWNER),
        Err(Refused::NotRegistered(_))
    ));
}

#[tokio::test]
async fn nix_answers_without_a_card() {
    let r = rig_with(
        FakeGrants::default(),
        &[(APP, true), ("org.example.No", false)],
    );
    r.projects.set_projects(&part());
    r.projects.set_hyprland(&json!({"activeProject": 7}));
    assert_eq!(r.register(OWNER, APP).await, Ok(Approval::Approved));
    assert_eq!(r.projects.list(OWNER).unwrap().len(), 3);
    assert_eq!(r.projects.active(OWNER).unwrap(), "7");
    assert_eq!(
        r.register(":1.11", "org.example.No").await,
        Ok(Approval::Denied)
    );
    assert!(matches!(
        r.projects.list(":1.11"),
        Err(Refused::NotApproved(_))
    ));
    r.no_cards().await;
    // A revoke in the store does not override Nix.
    r.projects.store_changed(GRANT_ID, None).await;
    assert!(r.projects.list(OWNER).is_ok());
    assert!(r.signals.take().is_empty());
}

#[tokio::test]
async fn the_first_register_asks_and_allow_is_stored() {
    let r = rig();
    r.projects.set_projects(&part());
    assert_eq!(r.register(OWNER, APP).await, Ok(Approval::Pending));
    assert!(matches!(
        r.projects.list(OWNER),
        Err(Refused::NotApproved(_))
    ));
    let card = r.card().await;
    assert_eq!(card["kind"], "access");
    assert_eq!(card["appId"], APP);
    assert_eq!(card["body"]["title"], "Let Editor see your projects?");
    assert!(card["body"]["body"]
        .as_str()
        .unwrap()
        .contains("Open a terminal"));
    // Registering again while it is up asks no second time.
    assert_eq!(r.register(OWNER, APP).await, Ok(Approval::Pending));
    r.answer(card["id"].as_u64().unwrap(), 0);
    until(|| r.projects.list(OWNER).is_ok()).await;
    assert_eq!(
        *r.grants.answers.lock().unwrap(),
        [(GRANT_ID.to_owned(), APP.to_owned(), true, String::new())]
    );
    assert_eq!(r.signals.take(), [format!("{OWNER} approval approved")]);
    assert_eq!(r.cards().len(), 0);
}

#[tokio::test]
async fn a_sandboxed_app_is_not_offered_terminals() {
    let r = rig();
    r.projects
        .register(OWNER, APP, "Editor", true)
        .await
        .unwrap();
    let card = r.card().await;
    assert!(!card["body"]["body"].as_str().unwrap().contains("terminal"));
}

#[tokio::test]
async fn deny_is_stored_and_never_asks_again() {
    let r = rig();
    r.register(OWNER, APP).await.unwrap();
    let card = r.card().await;
    r.answer(card["id"].as_u64().unwrap(), 1);
    until(|| r.signals.0.lock().unwrap().len() == 1).await;
    assert_eq!(r.signals.take(), [format!("{OWNER} approval denied")]);
    assert_eq!(r.register(OWNER, APP).await, Ok(Approval::Denied));
    // A new connection after a restart of the app: still denied, no card.
    r.projects.owner_gone(OWNER);
    r.store(APP, "no");
    assert_eq!(r.register(":1.20", APP).await, Ok(Approval::Denied));
    r.no_cards().await;
}

#[tokio::test]
async fn a_card_no_shell_showed_is_no_answer() {
    let r = rig();
    r.register(OWNER, APP).await.unwrap();
    let card = r.card().await;
    r.answer(card["id"].as_u64().unwrap(), 2);
    r.no_cards().await;
    assert!(r.grants.answers.lock().unwrap().is_empty());
    // It asks again at its next Register.
    until(|| r.projects.lock().apps[APP].card.is_none()).await;
    assert_eq!(r.register(OWNER, APP).await, Ok(Approval::Pending));
    r.card().await;
}

#[tokio::test]
async fn a_store_that_does_not_answer_leaves_the_app_pending_without_a_card() {
    let r = rig_with(
        FakeGrants {
            broken: true,
            ..FakeGrants::default()
        },
        &[],
    );
    assert_eq!(r.register(OWNER, APP).await, Ok(Approval::Pending));
    r.no_cards().await;
}

#[tokio::test]
async fn one_app_a_connection_and_one_connection_an_app() {
    let r = rig_with(FakeGrants::default(), &[(APP, true)]);
    r.register(OWNER, APP).await.unwrap();
    assert!(matches!(
        r.register(":1.11", APP).await,
        Err(Refused::InUse(_))
    ));
    assert!(matches!(
        r.register(OWNER, "org.example.Other").await,
        Err(Refused::InUse(_))
    ));
    r.projects.owner_gone(OWNER);
    assert!(matches!(
        r.projects.list(OWNER),
        Err(Refused::NotRegistered(_))
    ));
    assert_eq!(r.register(":1.11", APP).await, Ok(Approval::Approved));
}

#[tokio::test]
async fn at_most_eight_apps_wait() {
    let r = rig();
    for i in 0..PENDING_APPS_MAX {
        let app = format!("org.example.A{i}");
        assert_eq!(
            r.register(&format!(":1.{i}"), &app).await,
            Ok(Approval::Pending)
        );
    }
    assert!(matches!(
        r.register(":1.99", "org.example.Late").await,
        Err(Refused::TooMany(_))
    ));
    // An approved one still gets in.
    r.store("org.example.Ok", "yes");
    assert_eq!(
        r.register(":1.98", "org.example.Ok").await,
        Ok(Approval::Approved)
    );
}

#[tokio::test]
async fn cards_no_shell_showed_hold_no_room() {
    let r = rig();
    for i in 0..PENDING_APPS_MAX {
        let app = format!("org.example.A{i}");
        r.register(&format!(":1.{i}"), &app).await.unwrap();
    }
    // No shell: every card is answered 2, and the apps stay pending.
    for _ in 0..PENDING_APPS_MAX {
        let card = r.card().await;
        r.answer(card["id"].as_u64().unwrap(), 2);
        until(|| r.cards().iter().all(|c| c["id"] != card["id"])).await;
    }
    until(|| r.projects.lock().apps.values().all(|a| a.card.is_none())).await;
    assert_eq!(
        r.register(":1.99", "org.example.Late").await,
        Ok(Approval::Pending)
    );
}

#[tokio::test]
async fn a_revoke_while_registering_is_not_lost() {
    let r = rig();
    r.store(APP, "yes");
    *r.grants.revoke_during_lookup.lock().unwrap() = Some(Arc::downgrade(&r.projects));
    assert_eq!(r.register(OWNER, APP).await, Ok(Approval::Denied));
    assert!(matches!(
        r.projects.list(OWNER),
        Err(Refused::NotApproved(_))
    ));
}

#[tokio::test]
async fn a_revoke_takes_effect_at_once_and_only_for_that_app() {
    let r = rig();
    r.store(APP, "yes");
    r.store("org.example.Other", "yes");
    r.register(OWNER, APP).await.unwrap();
    r.register(":1.11", "org.example.Other").await.unwrap();
    // The palette's Tab: the store now says no for APP, yes for Other.
    let apps = HashMap::from([
        (APP.to_owned(), vec!["no".to_owned()]),
        ("org.example.Other".to_owned(), vec!["yes".to_owned()]),
    ]);
    r.projects.store_changed(GRANT_ID, Some(&apps)).await;
    assert_eq!(r.signals.take(), [format!("{OWNER} approval denied")]);
    assert!(r.projects.list(OWNER).is_err());
    assert!(r.projects.list(":1.11").is_ok());
    // Another id of the table is nothing of ours.
    r.projects.store_changed("other", None).await;
    assert!(r.projects.list(":1.11").is_ok());
    // Forgotten (Shift+Delete): pending again, and the card.
    r.projects.store_changed(GRANT_ID, None).await;
    let notes = r.signals.take();
    assert!(notes.contains(&format!("{OWNER} approval pending")));
    assert!(notes.contains(&":1.11 approval pending".to_owned()));
    r.card().await;
}

// The signals.

#[tokio::test]
async fn changes_go_to_approved_apps_only_and_once() {
    let r = rig();
    r.store(APP, "yes");
    r.register(OWNER, APP).await.unwrap();
    r.register(":1.11", "org.example.Waiting").await.unwrap();
    r.projects.set_projects(&part());
    r.projects.set_hyprland(&json!({"activeProject": 7}));
    r.projects.tick().await;
    assert_eq!(
        r.signals.take(),
        [
            format!("{OWNER} projects strata,Home,notes"),
            format!("{OWNER} active 7"),
        ]
    );
    // Nothing new: nothing sent.
    r.projects.set_projects(&part());
    r.projects.tick().await;
    assert!(r.signals.take().is_empty());

    // A change only in what stays private sends nothing.
    let mut p = part();
    p[1]["windows"] = json!(9);
    p[1]["workspace"] = json!("renamed");
    r.projects.set_projects(&p);
    r.projects.tick().await;
    assert!(r.signals.take().is_empty());

    // The project in front changes: only ActiveChanged.
    r.projects.set_hyprland(&json!({"activeProject": null}));
    r.projects.tick().await;
    assert_eq!(r.signals.take(), [format!("{OWNER} active ")]);

    // A rename: the whole list.
    p[2]["name"] = json!("journal");
    r.projects.set_projects(&p);
    r.projects.tick().await;
    assert_eq!(
        r.signals.take(),
        [format!("{OWNER} projects strata,Home,journal")]
    );
}

#[tokio::test]
async fn new_hues_resend_the_list() {
    let r = rig_with(FakeGrants::default(), &[(APP, true)]);
    r.register(OWNER, APP).await.unwrap();
    r.projects.set_projects(&part());
    r.projects.tick().await;
    r.signals.take();
    r.projects.set_colours(vec!["#111111".into()]);
    assert_eq!(
        r.projects.list(OWNER).unwrap()[0].color.as_deref(),
        Some("#111111")
    );
    r.projects.tick().await;
    assert_eq!(r.signals.take().len(), 1);
}

#[tokio::test]
async fn the_parts_are_followed() {
    let r = rig_with(FakeGrants::default(), &[(APP, true)]);
    r.hub.set("projects", part());
    tokio::spawn(r.projects.clone().follow(r.hub.clone()));
    r.register(OWNER, APP).await.unwrap();
    until(|| r.projects.list(OWNER).unwrap().len() == 3).await;
    r.hub.set("hyprland", json!({"activeProject": 3}));
    until(|| r.projects.active(OWNER).unwrap() == "3").await;
}

// Over a private bus (skipped without dbus-daemon).

mod bus {
    use std::sync::Arc;
    use std::time::Duration;

    use futures_util::StreamExt;
    use zbus::zvariant::OwnedValue;

    use super::super::dbus::start;
    use super::super::*;
    use super::{part, NoPlace};
    use crate::extapp::Caller;
    use crate::notifications::tests::{connect, private_bus};

    async fn call<R>(
        client: &zbus::Connection,
        method: &str,
        body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
    ) -> zbus::Result<R>
    where
        R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
    {
        let reply = client
            .call_method(Some(NAME), PATH, Some(INTERFACE), method, body)
            .await?;
        reply.body().deserialize()
    }

    fn error_name(err: zbus::Error) -> String {
        match err {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            other => format!("{other:?}"),
        }
    }

    async fn signal(
        stream: &mut zbus::MessageStream,
        member: &str,
        within: Duration,
    ) -> Option<zbus::Message> {
        tokio::time::timeout(within, async {
            while let Some(Ok(m)) = stream.next().await {
                if m.header().member().is_some_and(|n| n.as_str() == member) {
                    return Some(m);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
    }

    #[tokio::test]
    async fn the_service_end_to_end() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let hub = Arc::new(StateHub::new());
        let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
        let projects = Projects::new(dialogs, [("org.example.App".to_owned(), true)], None);
        projects.set_colours(super::colours());
        tokio::spawn(projects.clone().follow(hub.clone()));
        tokio::spawn(projects.clone().run());
        // Every caller is a host process here, in no unit.
        let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
        let _server = start(
            builder,
            projects.clone(),
            Arc::new(|_| Caller::default()),
            Arc::new(|id: &str| id.to_owned()),
        )
        .await
        .expect("the name is free");

        let app = connect(&address).await;
        app.request_name("org.example.App").await.unwrap();
        let mut signals = zbus::MessageStream::from(&app);
        let other = connect(&address).await;
        let mut other_signals = zbus::MessageStream::from(&other);

        // Nothing before Register.
        let err = call::<Vec<std::collections::HashMap<String, OwnedValue>>>(&app, "List", &())
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Projects1.Error.NotRegistered"
        );
        // A claim to a name it does not own is refused.
        let err = call::<String>(&app, "Register", &("org.other.App",))
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Projects1.Error.UnknownApp"
        );
        let approval: String = call(&app, "Register", &("org.example.App",)).await.unwrap();
        assert_eq!(approval, "approved");

        hub.set("projects", part());
        hub.set("hyprland", serde_json::json!({"activeProject": 7}));
        let m = signal(&mut signals, "ProjectsChanged", Duration::from_secs(5))
            .await
            .expect("ProjectsChanged");
        let (list,): (Vec<std::collections::HashMap<String, OwnedValue>>,) =
            m.body().deserialize().unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(
            String::try_from(list[0]["id"].try_clone().unwrap()).unwrap(),
            "7"
        );
        assert_eq!(
            String::try_from(list[0]["color"].try_clone().unwrap()).unwrap(),
            "#fab387"
        );
        let m = signal(&mut signals, "ActiveChanged", Duration::from_secs(5))
            .await
            .expect("ActiveChanged");
        let (active,): (String,) = m.body().deserialize().unwrap();
        assert_eq!(active, "7");

        let list: Vec<std::collections::HashMap<String, OwnedValue>> =
            call(&app, "List", &()).await.unwrap();
        assert_eq!(list.len(), 3);
        let active: String = call(&app, "Active", &()).await.unwrap();
        assert_eq!(active, "7");

        // A connection that never registered hears nothing.
        assert!(
            signal(
                &mut other_signals,
                "ActiveChanged",
                Duration::from_millis(300)
            )
            .await
            .is_none(),
            "an unregistered connection heard a change"
        );
        let err = call::<String>(&other, "Active", &()).await.unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Projects1.Error.NotRegistered"
        );

        // The app leaves: the id is free for its next connection.
        drop(signals);
        drop(app);
        let again = connect(&address).await;
        again.request_name("org.example.App").await.unwrap();
        let mut ok = false;
        for _ in 0..100 {
            if call::<String>(&again, "Register", &("org.example.App",))
                .await
                .is_ok()
            {
                ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(ok, "the app id was never freed");
    }
}
