use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Map, Value};
use strata_ipc::codes;

use super::*;
use crate::portal::dialog::{BoxFuture as DialogFuture, Placer};
use crate::state::StateHub;

const APP: &str = "org.example.Backup";

/// The permission store's table, in memory.
#[derive(Default)]
struct FakeGrants {
    values: Mutex<HashMap<(String, String), Vec<String>>>,
    answers: Mutex<Vec<(String, String, bool, String)>>,
    lookups: Mutex<usize>,
    broken: bool,
}

impl Grants for FakeGrants {
    fn lookup<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<Option<Vec<String>>>> {
        Box::pin(async move {
            *self.lookups.lock().unwrap() += 1;
            if self.broken {
                return Err(zbus::Error::Failure("down".into()));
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
            if self.broken {
                return Err(zbus::Error::Failure("down".into()));
            }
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

    fn invoked<'a>(
        &'a self,
        owner: &'a str,
        command: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push(format!("{owner} invoked {command} {token}"));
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
    commands: Arc<Commands>,
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    grants: Arc<FakeGrants>,
    signals: Arc<FakeSignals>,
}

fn rig_with(grants: FakeGrants, nix: &[(&str, bool)]) -> Rig {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
    let commands = Commands::new(
        hub.clone(),
        dialogs.clone(),
        nix.iter().map(|(a, b)| ((*a).to_owned(), *b)),
    );
    let grants = Arc::new(grants);
    let signals = Arc::new(FakeSignals::default());
    commands.attach(grants.clone(), signals.clone());
    Rig {
        commands,
        hub,
        dialogs,
        grants,
        signals,
    }
}

fn rig() -> Rig {
    rig_with(FakeGrants::default(), &[])
}

/// Waits (not long) for `cond`.
async fn until(cond: impl Fn() -> bool) {
    for _ in 0..400 {
        if cond() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("it never came about");
}

impl Rig {
    async fn part(&self) -> Value {
        self.commands.tick().await;
        self.hub.snapshot().parts[PART].clone()
    }

    fn store(&self, app: &str, value: &str) {
        self.grants
            .values
            .lock()
            .unwrap()
            .insert((app.to_owned(), app.to_owned()), vec![value.to_owned()]);
    }

    fn allow(&self, app: &str) {
        self.store(app, "yes");
    }

    /// The Access cards in the part.
    fn cards(&self) -> Vec<Value> {
        self.hub
            .snapshot()
            .parts
            .get("portalDialogs")
            .and_then(|l| l.as_array().cloned())
            .unwrap_or_default()
    }

    /// The one card, once it is listed.
    async fn card(&self) -> Value {
        for _ in 0..200 {
            if let Some(c) = self.cards().into_iter().next() {
                return c;
            }
            tokio::task::yield_now().await;
        }
        panic!("no card");
    }

    /// The one card, once it is listed, marked as shown: no shell timeout
    /// (`SHOWN_TIMEOUT`) can take it down on its own.
    async fn shown_card(&self) -> Value {
        let card = self.card().await;
        self.dialogs.shown(card["id"].as_u64().unwrap()).unwrap();
        card
    }

    /// The cards are gone well inside `SHOWN_TIMEOUT` (2 s): only the
    /// withdrawal can have taken them down.
    async fn no_cards(&self) {
        for _ in 0..40 {
            if self.cards().is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the card is still up");
    }

    /// Whether `app` has no card of its own any more.
    fn cardless(&self, app: &str) -> bool {
        self.commands
            .lock()
            .apps
            .get(app)
            .is_some_and(|a| a.card.is_none())
    }

    async fn answer(&self, id: u64, response: u32) {
        self.dialogs.shown(id).unwrap();
        self.dialogs.answer(id, response, Map::new()).unwrap();
    }

    async fn set(
        &self,
        owner: &str,
        app: &str,
        commands: &[BTreeMap<String, Val>],
    ) -> Result<Approval, Refused> {
        self.commands.set(owner, app, "Backup", commands).await
    }
}

fn s(v: &str) -> Val {
    Val::Str(v.to_owned())
}

fn dict(pairs: &[(&str, Val)]) -> BTreeMap<String, Val> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn cmd(id: &str, label: &str) -> BTreeMap<String, Val> {
    dict(&[("id", s(id)), ("label", s(label))])
}

fn two() -> Vec<BTreeMap<String, Val>> {
    vec![cmd("run", "Back up now"), cmd("logs", "Show logs")]
}

fn many(n: usize) -> Vec<BTreeMap<String, Val>> {
    (0..n).map(|i| cmd(&format!("c{i}"), "Command")).collect()
}

#[test]
fn commands_are_parsed_and_cut() {
    let c = parse(&dict(&[
        ("id", s("run")),
        ("label", s(&"L".repeat(60))),
        ("keywords", s(&"k".repeat(200))),
        ("hint", s(&"h".repeat(40))),
    ]))
    .unwrap();
    assert_eq!(c.label.chars().count(), LABEL_MAX);
    assert!(c.label.ends_with('…'));
    assert_eq!(c.keywords.chars().count(), KEYWORDS_MAX);
    assert_eq!(c.hint.chars().count(), HINT_MAX);

    // Control and bidi characters go, a line break is a space.
    let c = parse(&dict(&[
        ("id", s("run")),
        ("label", s("a\u{7}b\nc\u{202E}d")),
    ]))
    .unwrap();
    assert_eq!(c.label, "ab cd");

    let glyph = |g: &str| {
        parse(&dict(&[("id", s("x")), ("label", s("X")), ("glyph", s(g))]))
            .unwrap()
            .glyph
    };
    assert_eq!(glyph("power"), "");
    assert_eq!(glyph("Check!"), "");
    assert_eq!(glyph("check"), "check");

    let c = parse(&dict(&[
        ("id", s("x")),
        ("label", s("X")),
        ("icon", s("bad icon!")),
        ("surprise", Val::Bool(true)),
    ]))
    .unwrap();
    assert_eq!(c.icon, "");
    assert!(c.enabled);
    assert!(!c.opens);
    assert!(parse(&dict(&[
        ("id", s("x")),
        ("label", s("X")),
        ("glyph-path", s("<svg>")),
    ]))
    .is_err());
}

#[tokio::test]
async fn bad_commands_are_refused() {
    let r = rig();
    r.allow(APP);
    assert_eq!(r.set(":1.1", APP, &two()).await, Ok(Approval::Approved));
    let before = r.part().await;

    let bad = |c: BTreeMap<String, Val>| vec![cmd("fine", "Fine"), c];
    let cases = [
        dict(&[("label", s("No id"))]),
        dict(&[("id", s("Run")), ("label", s("X"))]),
        dict(&[("id", s("a/b")), ("label", s("X"))]),
        dict(&[("id", s(&"a".repeat(33))), ("label", s("X"))]),
        dict(&[("id", s("x"))]),
        dict(&[("id", s("x")), ("label", s("\u{7}"))]),
        cmd("fine", "Twice"),
        dict(&[("id", s("x")), ("label", Val::Bool(true))]),
        dict(&[("id", s("x")), ("label", s("X")), ("enabled", s("yes"))]),
    ];
    for case in cases {
        let got = r.set(":1.1", APP, &bad(case.clone())).await;
        assert!(
            matches!(got, Err(Refused::InvalidCommand(_))),
            "{case:?} gave {got:?}"
        );
    }
    assert_eq!(r.part().await, before, "a refused set changed the part");
}

#[tokio::test]
async fn limits() {
    let r = rig();
    assert!(matches!(
        r.set(":1.1", APP, &many(17)).await,
        Err(Refused::TooMany(_))
    ));

    // 64 approved commands in all.
    for n in 0..4 {
        let app = format!("org.example.A{n}");
        r.allow(&app);
        let owner = format!(":1.{n}");
        assert_eq!(r.set(&owner, &app, &many(16)).await, Ok(Approval::Approved));
    }
    r.allow("org.example.Late");
    assert!(matches!(
        r.set(":1.9", "org.example.Late", &many(1)).await,
        Err(Refused::TooMany(_))
    ));
    // An app sending its own set again does not count the old one.
    assert_eq!(
        r.set(":1.0", "org.example.A0", &many(16)).await,
        Ok(Approval::Approved)
    );
    // Pending commands are not counted.
    assert_eq!(
        r.set(":1.8", "org.example.Waits", &many(16)).await,
        Ok(Approval::Pending)
    );

    // Pending apps' commands never keep an approved app out: eight waiting
    // apps hold 128 commands, more than the 64 in all.
    let r = rig();
    for n in 0..3 {
        let app = format!("org.example.A{n}");
        r.allow(&app);
        r.set(&format!(":1.{n}"), &app, &many(16)).await.unwrap();
    }
    for n in 0..PENDING_APPS_MAX {
        let app = format!("org.example.P{n}");
        assert_eq!(
            r.set(&format!(":2.{n}"), &app, &many(16)).await,
            Ok(Approval::Pending)
        );
    }
    r.allow("org.example.Fourth");
    assert_eq!(
        r.set(":1.9", "org.example.Fourth", &many(16)).await,
        Ok(Approval::Approved)
    );

    // An app that is allowed later is cut to what the total leaves.
    let r = rig();
    for n in 0..4 {
        let app = format!("org.example.A{n}");
        r.allow(&app);
        r.set(&format!(":1.{n}"), &app, &many(16)).await.unwrap();
    }
    for n in 0..PENDING_APPS_MAX {
        let app = format!("org.example.P{n}");
        r.set(&format!(":2.{n}"), &app, &many(16)).await.unwrap();
    }
    for n in 0..PENDING_APPS_MAX {
        let app = format!("org.example.P{n}");
        let yes = HashMap::from([(app.clone(), vec!["yes".to_owned()])]);
        r.commands.store_changed(&app, Some(&yes)).await;
    }
    assert_eq!(
        r.part().await["commands"].as_array().unwrap().len(),
        TOTAL_MAX
    );
    // The cut app can still send a set that fits, and no more.
    assert!(matches!(
        r.set(":2.0", "org.example.P0", &many(16)).await,
        Err(Refused::TooMany(_))
    ));
    assert_eq!(
        r.set(":2.0", "org.example.P0", &[]).await,
        Ok(Approval::Approved)
    );

    // 8 apps wait for an answer, not 9.
    let r = rig();
    for n in 0..PENDING_APPS_MAX {
        let got = r
            .set(&format!(":1.{n}"), &format!("org.example.P{n}"), &two())
            .await;
        assert_eq!(got, Ok(Approval::Pending));
    }
    assert!(matches!(
        r.set(":1.99", "org.example.P99", &two()).await,
        Err(Refused::TooMany(_))
    ));
    // One of the eight sending again is no ninth.
    assert_eq!(
        r.set(":1.0", "org.example.P0", &two()).await,
        Ok(Approval::Pending)
    );
}

#[tokio::test]
async fn a_new_app_is_asked_on_the_card() {
    let r = rig();
    assert_eq!(r.set(":1.1", APP, &two()).await, Ok(Approval::Pending));
    let card = r.card().await;
    assert_eq!(r.cards().len(), 1);
    assert_eq!(card["kind"], "access");
    assert_eq!(card["appId"], APP);
    assert_eq!(card["body"]["title"], CARD_TITLE);
    assert_eq!(card["body"]["body"], "Back up now\nShow logs");
    assert_eq!(card["body"]["grantLabel"], "Allow");
    assert_eq!(card["body"]["denyLabel"], "Deny");
    assert_eq!(r.part().await["commands"], json!([]));

    r.answer(card["id"].as_u64().unwrap(), 0).await;
    until(|| !r.signals.0.lock().unwrap().is_empty()).await;
    assert_eq!(
        *r.grants.answers.lock().unwrap(),
        [(APP.to_owned(), APP.to_owned(), true, "Backup".to_owned())]
    );
    assert_eq!(r.signals.take(), [":1.1 approval approved"]);
    let part = r.part().await;
    assert_eq!(part["commands"][0]["key"], "org.example.Backup/run");
    assert_eq!(part["commands"][0]["appName"], "Backup");
    assert_eq!(part["commands"].as_array().unwrap().len(), 2);
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn deny_and_esc_never_ask_again() {
    let r = rig();
    r.set(":1.1", APP, &two()).await.unwrap();
    let id = r.card().await["id"].as_u64().unwrap();
    // Deny and Esc are both response 1.
    r.answer(id, 1).await;
    until(|| !r.signals.0.lock().unwrap().is_empty()).await;
    assert_eq!(
        *r.grants.answers.lock().unwrap(),
        [(APP.to_owned(), APP.to_owned(), false, "Backup".to_owned())]
    );
    assert_eq!(r.signals.take(), [":1.1 approval denied"]);
    assert_eq!(r.part().await["commands"], json!([]));

    assert_eq!(r.set(":1.1", APP, &two()).await, Ok(Approval::Denied));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());

    // After a restart of the app, the store's no is the answer.
    r.commands.owner_gone(":1.1");
    r.store(APP, "no");
    assert_eq!(r.set(":1.2", APP, &two()).await, Ok(Approval::Denied));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn a_later_set_updates_the_one_card() {
    let r = rig();
    r.set(":1.1", APP, &two()).await.unwrap();
    let first = r.card().await;
    r.set(":1.1", APP, &[cmd("other", "Something else")])
        .await
        .unwrap();
    let cards = r.cards();
    assert_eq!(cards.len(), 1, "a second card");
    assert_eq!(cards[0]["id"], first["id"]);
    assert_eq!(cards[0]["body"]["body"], "Something else");
}

#[tokio::test]
async fn the_card_goes_when_the_app_leaves() {
    let r = rig();
    r.set(":1.1", APP, &two()).await.unwrap();
    r.shown_card().await;
    r.commands.owner_gone(":1.1");
    r.no_cards().await;
    assert!(r.grants.answers.lock().unwrap().is_empty());
    assert!(r.signals.take().is_empty());

    // An empty set takes it down too.
    r.set(":1.2", APP, &two()).await.unwrap();
    r.shown_card().await;
    assert_eq!(r.set(":1.2", APP, &[]).await, Ok(Approval::Pending));
    r.no_cards().await;
    assert!(r.grants.answers.lock().unwrap().is_empty());
}

#[tokio::test]
async fn no_shell_leaves_it_pending() {
    let r = rig();
    r.set(":1.1", APP, &two()).await.unwrap();
    let first = r.card().await["id"].as_u64().unwrap();
    // No shell showed it: response 2.
    r.answer(first, 2).await;
    until(|| r.cardless(APP)).await;
    assert!(r.grants.answers.lock().unwrap().is_empty());
    assert!(r.signals.take().is_empty());
    assert_eq!(r.part().await["commands"], json!([]));

    // The next call asks again.
    assert_eq!(r.set(":1.1", APP, &two()).await, Ok(Approval::Pending));
    let second = r.card().await["id"].as_u64().unwrap();
    assert_ne!(first, second);
}

#[tokio::test]
async fn stored_answers_and_nix() {
    let r = rig();
    r.allow(APP);
    assert_eq!(r.set(":1.1", APP, &two()).await, Ok(Approval::Approved));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());

    let r = rig_with(FakeGrants::default(), &[(APP, true)]);
    assert_eq!(r.set(":1.1", APP, &two()).await, Ok(Approval::Approved));
    assert_eq!(*r.grants.lookups.lock().unwrap(), 0);
    assert_eq!(r.part().await["commands"][0]["nix"], true);
}

#[tokio::test]
async fn nix_denies_without_asking() {
    let r = rig_with(FakeGrants::default(), &[(APP, false)]);
    assert_eq!(r.set(":1.1", APP, &two()).await, Ok(Approval::Denied));
    assert_eq!(*r.grants.lookups.lock().unwrap(), 0);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
    assert_eq!(r.part().await["commands"], json!([]));
    let err = r.commands.invoke(&format!("{APP}/run")).await.unwrap_err();
    assert_eq!(err.code, codes::INVALID_PARAMS);

    // The store cannot override a Nix "no".
    r.signals.take();
    let entry = HashMap::from([(APP.to_owned(), vec!["yes".to_owned()])]);
    r.commands.store_changed(APP, Some(&entry)).await;
    assert!(r.signals.take().is_empty());
    assert_eq!(r.part().await["commands"], json!([]));
}

#[tokio::test]
async fn a_broken_store_leaves_it_pending_without_a_card() {
    let r = rig_with(
        FakeGrants {
            broken: true,
            ..FakeGrants::default()
        },
        &[],
    );
    assert_eq!(r.set(":1.1", APP, &two()).await, Ok(Approval::Pending));
    // Again: still no card.
    assert_eq!(r.set(":1.1", APP, &two()).await, Ok(Approval::Pending));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn one_app_per_connection_and_one_connection_per_app() {
    let r = rig();
    r.set(":1.1", APP, &two()).await.unwrap();
    assert!(matches!(
        r.set(":1.2", APP, &two()).await,
        Err(Refused::InUse(_))
    ));
    assert!(matches!(
        r.set(":1.1", "org.example.Two", &two()).await,
        Err(Refused::InUse(_))
    ));
    r.commands.owner_gone(":1.1");
    assert_eq!(r.set(":1.2", APP, &two()).await, Ok(Approval::Pending));
}

#[tokio::test]
async fn gone_at_the_next_tick() {
    let r = rig();
    r.allow(APP);
    r.set(":1.1", APP, &two()).await.unwrap();
    assert_eq!(r.part().await["commands"].as_array().unwrap().len(), 2);
    r.commands.owner_gone(":1.1");
    assert_eq!(r.part().await["commands"], json!([]));
}

#[tokio::test]
async fn store_changes_take_effect_at_once() {
    let r = rig();
    r.allow(APP);
    r.set(":1.1", APP, &two()).await.unwrap();

    let entry = |v: &str| HashMap::from([(APP.to_owned(), vec![v.to_owned()])]);
    r.commands.store_changed(APP, Some(&entry("no"))).await;
    assert_eq!(r.part().await["commands"], json!([]));

    // Forgotten: it asks again.
    r.commands.store_changed(APP, None).await;
    r.shown_card().await;
    assert_eq!(r.part().await["commands"], json!([]));

    // Allowed from outside: the card goes.
    r.commands.store_changed(APP, Some(&entry("yes"))).await;
    r.no_cards().await;
    assert_eq!(r.part().await["commands"].as_array().unwrap().len(), 2);
    assert_eq!(
        r.signals.take(),
        [
            ":1.1 approval denied",
            ":1.1 approval pending",
            ":1.1 approval approved"
        ]
    );
    assert!(r.grants.answers.lock().unwrap().is_empty());

    // Nix is not the store's to change.
    let r = rig_with(FakeGrants::default(), &[(APP, true)]);
    r.set(":1.1", APP, &two()).await.unwrap();
    r.commands.store_changed(APP, Some(&entry("no"))).await;
    assert!(r.signals.take().is_empty());
    assert_eq!(r.part().await["commands"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn invoke_reaches_the_owner() {
    let r = rig();
    r.allow(APP);
    let mut opener = cmd("view", "Open view");
    opener.insert("opens".into(), Val::Bool(true));
    let mut off = cmd("off", "Off");
    off.insert("enabled".into(), Val::Bool(false));
    r.set(":1.1", APP, &[cmd("run", "Run"), opener, off])
        .await
        .unwrap();

    assert_eq!(r.commands.invoke("org.example.Backup/run").await, Ok(false));
    assert_eq!(r.signals.take(), [":1.1 invoked run "]);
    assert_eq!(r.commands.invoke("org.example.Backup/view").await, Ok(true));
    r.signals.take();

    let code = |e: Result<bool, strata_ipc::RpcError>| e.unwrap_err().code;
    assert_eq!(
        code(r.commands.invoke("org.example.Backup/off").await),
        codes::INVALID_PARAMS
    );
    for missing in ["org.example.Backup/nope", "org.other.App/run", "nokey"] {
        assert_eq!(code(r.commands.invoke(missing).await), codes::NOT_FOUND);
    }
    assert!(r.signals.take().is_empty());

    // A pending app's commands take no input.
    r.set(":1.2", "org.example.New", &two()).await.unwrap();
    assert_eq!(
        code(r.commands.invoke("org.example.New/run").await),
        codes::INVALID_PARAMS
    );
}

#[tokio::test]
async fn empty_set_removes_all() {
    let r = rig();
    r.allow(APP);
    r.set(":1.1", APP, &two()).await.unwrap();
    assert_eq!(r.set(":1.1", APP, &[]).await, Ok(Approval::Approved));
    assert_eq!(r.part().await["commands"], json!([]));
}

#[tokio::test]
async fn the_part() {
    let r = rig();
    r.allow("org.b.B");
    r.allow("org.a.A");
    assert_eq!(
        r.part().await,
        json!({"server": "starting", "commands": []})
    );
    let full = dict(&[
        ("id", s("run")),
        ("label", s("Back up now")),
        ("keywords", s("backup copy")),
        ("hint", s("Ctrl+B")),
        ("glyph", s("check")),
        ("glyph-path", s("M0 0L1 1")),
        ("icon", s("drive-harddisk")),
        ("enabled", Val::Bool(false)),
        ("opens", Val::Bool(true)),
    ]);
    r.commands
        .set(":1.1", "org.b.B", "Bee", &[cmd("z", "Z"), cmd("a", "A")])
        .await
        .unwrap();
    r.commands
        .set(":1.2", "org.a.A", "Ay", &[full])
        .await
        .unwrap();
    r.commands.set_status(ServerStatus::Owned);
    let part = r.part().await;
    assert_eq!(part["server"], "owned");
    assert_eq!(
        part["commands"][0],
        json!({
            "key": "org.a.A/run",
            "app": "org.a.A",
            "appName": "Ay",
            "id": "run",
            "label": "Back up now",
            "keywords": "backup copy",
            "hint": "Ctrl+B",
            "glyph": "check",
            "glyphPath": "M0 0L1 1",
            "icon": "drive-harddisk",
            "enabled": false,
            "opens": true,
            "nix": false,
        })
    );
    // By app id, then the app's own order.
    let keys: Vec<&str> = part["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["org.a.A/run", "org.b.B/z", "org.b.B/a"]);
}

// Over a private bus (skipped without dbus-daemon).

mod bus {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::Duration;

    use futures_util::StreamExt;
    use zbus::zvariant::Value;

    use super::super::dbus::start;
    use super::super::*;
    use crate::extapp::Caller;
    use crate::notifications::tests::{connect, private_bus};
    use crate::state::StateHub;

    use super::NoPlace;

    async fn set_commands(
        client: &zbus::Connection,
        app: &str,
        commands: Vec<HashMap<&str, Value<'_>>>,
    ) -> zbus::Result<String> {
        let reply = client
            .call_method(
                Some(NAME),
                PATH,
                Some(INTERFACE),
                "SetCommands",
                &(app, commands),
            )
            .await?;
        reply.body().deserialize()
    }

    fn command(id: &str, label: &str) -> HashMap<&'static str, Value<'static>> {
        HashMap::from([
            ("id", Value::from(id.to_owned())),
            ("label", Value::from(label.to_owned())),
        ])
    }

    fn error_name(err: zbus::Error) -> String {
        match err {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            other => format!("{other:?}"),
        }
    }

    async fn part_until(
        hub: &StateHub,
        pred: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        for _ in 0..200 {
            let p = hub.snapshot().parts.get(PART).cloned().unwrap_or_default();
            if pred(&p) {
                return p;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!(
            "the part never got there: {:?}",
            hub.snapshot().parts.get(PART)
        );
    }

    #[tokio::test]
    async fn the_service_end_to_end() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let hub = Arc::new(StateHub::new());
        let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
        let commands = Commands::new(hub.clone(), dialogs, [("org.example.App".to_owned(), true)]);
        tokio::spawn(commands.clone().run());
        // Every caller is a host process here, in no unit.
        let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
        let _server = start(
            builder,
            commands.clone(),
            Arc::new(|_| Caller::default()),
            Arc::new(|id: &str| id.to_owned()),
        )
        .await
        .expect("the name is free");

        let app = connect(&address).await;
        app.request_name("org.example.App").await.unwrap();
        app.request_name("org.example.Two").await.unwrap();
        let mut signals = zbus::MessageStream::from(&app);
        let other = connect(&address).await;
        let mut other_signals = zbus::MessageStream::from(&other);

        // A claim to a name it does not own is refused.
        let err = set_commands(&app, "org.other.App", vec![command("run", "Run")])
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.UnknownApp"
        );
        // Its own: approved by Nix.
        let approval = set_commands(&app, "org.example.App", vec![command("run", "Run")])
            .await
            .unwrap();
        assert_eq!(approval, "approved");

        // A bad command, too many, and a message over the limit.
        let mut bad = command("run", "Run");
        bad.insert("label", Value::from(true));
        let err = set_commands(&app, "org.example.App", vec![bad])
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.InvalidCommand"
        );
        let err = set_commands(
            &app,
            "org.example.App",
            (0..17).map(|i| command(&format!("c{i}"), "C")).collect(),
        )
        .await
        .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.TooMany"
        );
        let err = set_commands(
            &app,
            "org.example.App",
            vec![command("big", &"x".repeat(MESSAGE_MAX + 1))],
        )
        .await
        .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.InvalidCommand"
        );
        // One connection, one app.
        let err = set_commands(&app, "org.example.Two", vec![command("run", "Run")])
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.InUse"
        );

        let part = part_until(&hub, |p| {
            p["server"] == "owned" && p["commands"][0]["key"] == "org.example.App/run"
        })
        .await;
        assert_eq!(part["commands"].as_array().unwrap().len(), 1);

        // The user's pick reaches the app, and only the app.
        assert_eq!(commands.invoke("org.example.App/run").await, Ok(false));
        let got = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(Ok(m)) = signals.next().await {
                if m.header().member().is_some_and(|n| n.as_str() == "Invoked") {
                    let body = m.body();
                    let got: (String, String) = body.deserialize().unwrap();
                    return got;
                }
            }
            panic!("stream ended");
        })
        .await
        .unwrap();
        assert_eq!(got, ("run".to_owned(), String::new()));
        let leaked = tokio::time::timeout(Duration::from_millis(200), async {
            while let Some(Ok(m)) = other_signals.next().await {
                if m.header().member().is_some_and(|n| n.as_str() == "Invoked") {
                    return true;
                }
            }
            false
        })
        .await;
        assert!(
            leaked.is_err() || leaked == Ok(false),
            "another app saw the pick"
        );

        // The app leaves: its commands go.
        drop(signals);
        drop(app);
        part_until(&hub, |p| p["commands"] == serde_json::json!([])).await;
    }
}
