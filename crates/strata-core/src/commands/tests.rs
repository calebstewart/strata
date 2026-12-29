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

    fn chosen<'a>(
        &'a self,
        owner: &'a str,
        view: &'a str,
        item: &'a str,
        action: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push(format!("{owner} chosen {view} {item} {action} {token}"));
        })
    }

    fn dismissed<'a>(
        &'a self,
        owner: &'a str,
        view: &'a str,
        reason: &'a str,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push(format!("{owner} dismissed {view} {reason}"));
        })
    }

    fn query<'a>(
        &'a self,
        owner: &'a str,
        view: &'a str,
        text: &'a str,
        serial: u32,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push(format!("{owner} query {view} {serial} {text}"));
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

    /// Picks `key` and returns the token its `Invoked` carried.
    async fn pick(&self, key: &str) -> String {
        self.commands.invoke(key).await.unwrap();
        let sent = self.signals.take();
        sent.last().unwrap().rsplit(' ').next().unwrap().to_owned()
    }

    /// An approved app on `:1.1` with one command that opens, `view`; opens
    /// the root view with `items` and returns its id.
    async fn open_root_with(&self, items: Vec<BTreeMap<String, Val>>) -> String {
        self.allow(APP);
        self.set(":1.1", APP, &[opener("view", "Open view")])
            .await
            .unwrap();
        let token = self.pick(&format!("{APP}/view")).await;
        self.commands
            .open_view(":1.1", &token, &view(items))
            .await
            .unwrap()
    }

    /// Like [`Rig::open_root_with`], for a view the app filters.
    async fn open_app_root(&self) -> String {
        self.allow(APP);
        self.set(":1.1", APP, &[opener("view", "Open view")])
            .await
            .unwrap();
        let token = self.pick(&format!("{APP}/view")).await;
        let mut v = view(vec![it("a", "A"), opener_item("more", "More")]);
        v.insert("filter".into(), s("app"));
        self.commands.open_view(":1.1", &token, &v).await.unwrap()
    }

    /// The app answers `serial` with the one item `id`.
    fn answer_with(&self, view: &str, serial: u32, id: &str) -> Result<(), Refused> {
        self.commands.update_view(
            ":1.1",
            view,
            &dict(&[
                ("serial", Val::Num(f64::from(serial))),
                ("items", Val::Dicts(vec![it(id, id)])),
            ]),
        )
    }

    /// The ids of the top view's items, from the part.
    async fn item_ids(&self) -> Vec<String> {
        self.part().await["views"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn open_root(&self) -> String {
        self.open_root_with(vec![it("run", "Run"), opener_item("more", "More")])
            .await
    }

    /// Picks the opening item of the top view and opens a child.
    async fn push(&self, parent: &str) -> String {
        self.commands.choose(parent, "more", "").await.unwrap();
        let sent = self.signals.take();
        let token = sent.last().unwrap().rsplit(' ').next().unwrap().to_owned();
        self.commands
            .open_view(
                ":1.1",
                &token,
                &view(vec![it("run", "Run"), opener_item("more", "More")]),
            )
            .await
            .unwrap()
    }

    async fn views(&self) -> Vec<String> {
        self.part().await["views"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_owned())
            .collect()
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

fn opener(id: &str, label: &str) -> BTreeMap<String, Val> {
    let mut c = cmd(id, label);
    c.insert("opens".into(), Val::Bool(true));
    c
}

fn it(id: &str, label: &str) -> BTreeMap<String, Val> {
    dict(&[("id", s(id)), ("label", s(label))])
}

fn opener_item(id: &str, label: &str) -> BTreeMap<String, Val> {
    let mut i = it(id, label);
    i.insert("opens".into(), Val::Bool(true));
    i
}

fn view(items: Vec<BTreeMap<String, Val>>) -> BTreeMap<String, Val> {
    dict(&[("title", s("Title")), ("items", Val::Dicts(items))])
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
    let sent = r.signals.take();
    let token = sent[0].strip_prefix(":1.1 invoked view ").unwrap();
    assert_eq!(token.len(), 32);
    assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));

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
        json!({"server": "starting", "commands": [], "views": [], "waiting": null})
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

// App views (#526).

fn refused(r: Result<String, Refused>) -> Refused {
    r.unwrap_err()
}

#[test]
fn items_and_views_are_parsed_and_cut() {
    let mut p = ViewProps::default();
    assert_eq!(p.filter, FILTER_STRATA);
    p.apply(
        &dict(&[
            ("title", s(&"T".repeat(60))),
            ("placeholder", s(&"P".repeat(80))),
            ("empty", s(&"E".repeat(80))),
            ("busy", Val::Bool(true)),
            ("surprise", Val::Bool(true)),
            (
                "items",
                Val::Dicts(vec![dict(&[
                    ("id", s("a")),
                    ("label", s(&"L".repeat(80))),
                    ("meta", s(&"m".repeat(40))),
                    ("tag", s(&"t".repeat(20))),
                    ("keywords", s(&"k".repeat(200))),
                    ("section", s(&"s".repeat(40))),
                    ("glyph", s("power")),
                    ("icon", s("bad icon!")),
                    ("surprise", Val::Bool(true)),
                ])]),
            ),
        ]),
        true,
    )
    .unwrap();
    assert_eq!(p.title.chars().count(), VIEW_TITLE_MAX);
    assert!(p.title.ends_with('…'));
    assert_eq!(p.placeholder.chars().count(), VIEW_PLACEHOLDER_MAX);
    assert_eq!(p.empty.chars().count(), VIEW_EMPTY_MAX);
    assert!(p.busy);
    let i = &p.items[0];
    assert_eq!(i.label.chars().count(), ITEM_LABEL_MAX);
    assert_eq!(i.meta.chars().count(), ITEM_META_MAX);
    assert_eq!(i.tag.chars().count(), ITEM_TAG_MAX);
    assert_eq!(i.keywords.chars().count(), ITEM_KEYWORDS_MAX);
    assert_eq!(i.section.chars().count(), ITEM_SECTION_MAX);
    assert_eq!(i.glyph, "");
    assert_eq!(i.icon, "");
    assert!(i.enabled);
    assert!(!i.current && !i.opens && !i.confirm);

    // Control and bidi characters go.
    let i = item(&dict(&[
        ("id", s("a")),
        ("label", s("a\u{7}b\nc\u{202E}d")),
    ]))
    .unwrap();
    assert_eq!(i.label, "ab cd");
    let i = item(&dict(&[
        ("id", s("a")),
        ("label", s("A")),
        ("glyph", s("check")),
        ("icon", s("drive-harddisk")),
        ("glyph-path", s(" M0 0L1 1 ")),
        ("current", Val::Bool(true)),
        ("enabled", Val::Bool(false)),
        ("opens", Val::Bool(true)),
        ("confirm", Val::Bool(true)),
    ]))
    .unwrap();
    assert_eq!(
        (i.glyph.as_str(), i.icon.as_str()),
        ("check", "drive-harddisk")
    );
    assert_eq!(i.glyph_path, "M0 0L1 1");
    assert!(i.current && !i.enabled && i.opens && i.confirm);
}

#[test]
fn item_ids_take_their_own_charset() {
    let ok = |id: &str| item(&dict(&[("id", s(id)), ("label", s("L"))])).is_ok();
    assert!(ok("Gen-42:2026.12_a"));
    assert!(ok(&"a".repeat(64)));
    for bad in ["", &"a".repeat(65), "a b", "a/b", "é"] {
        assert!(!ok(bad), "{bad:?} was taken");
    }
    assert!(valid_item_id("gen-42:2026.12_a"));
    assert!(!valid_item_id("a/b"));
}

#[tokio::test]
async fn bad_views_are_refused() {
    let r = rig();
    r.allow(APP);
    r.set(":1.1", APP, &[opener("view", "Open view")])
        .await
        .unwrap();
    let token = r.pick(&format!("{APP}/view")).await;
    let before = r.part().await;

    let long = |n: usize| {
        (0..n)
            .map(|i| it(&format!("i{i}"), "I"))
            .collect::<Vec<_>>()
    };
    let with_item = |i: BTreeMap<String, Val>| dict(&[("items", Val::Dicts(vec![i]))]);
    let cases = [
        dict(&[("items", s("no"))]),
        dict(&[("items", Val::Dicts(long(201)))]),
        with_item(dict(&[("id", s("a b")), ("label", s("X"))])),
        with_item(dict(&[("id", s("a"))])),
        dict(&[("items", Val::Dicts(vec![it("a", "A"), it("a", "B")]))]),
        dict(&[("busy", s("yes"))]),
        dict(&[("title", Val::Bool(true))]),
        with_item(dict(&[
            ("id", s("a")),
            ("label", s("A")),
            ("opens", s("x")),
        ])),
        dict(&[("filter", s("other"))]),
        dict(&[("filter", s("App"))]),
        with_item(dict(&[
            ("id", s("a")),
            ("label", s("A")),
            ("glyph-path", s("<svg>")),
        ])),
    ];
    for case in cases {
        let got = r.commands.open_view(":1.1", &token, &case).await;
        assert!(
            matches!(got, Err(Refused::InvalidView(_))),
            "{case:?} gave {got:?}"
        );
    }
    assert_eq!(r.part().await, before, "a refused view changed the part");
    // The token was not spent by any of them.
    assert!(r
        .commands
        .open_view(":1.1", &token, &view(vec![it("a", "A")]))
        .await
        .is_ok());
}

#[tokio::test]
async fn tokens_are_single_use() {
    let r = rig();
    r.allow(APP);
    r.set(":1.1", APP, &[opener("view", "Open view")])
        .await
        .unwrap();
    let token = r.pick(&format!("{APP}/view")).await;
    assert_eq!(token.len(), 32);
    assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
    let id = r
        .commands
        .open_view(":1.1", &token, &view(vec![]))
        .await
        .unwrap();
    assert!(id.starts_with('v'));
    assert!(matches!(
        refused(r.commands.open_view(":1.1", &token, &view(vec![])).await),
        Refused::Expired(_)
    ));
    assert_eq!(r.views().await, [id]);
}

#[tokio::test(start_paused = true)]
async fn tokens_last_three_seconds() {
    let key = format!("{APP}/view");
    let rigged = || async {
        let r = rig();
        r.allow(APP);
        r.set(":1.1", APP, &[opener("view", "Open view")])
            .await
            .unwrap();
        let t = r.pick(&key).await;
        (r, t)
    };

    let (r, t) = rigged().await;
    tokio::time::advance(TOKEN_TTL - Duration::from_millis(1)).await;
    assert!(r
        .commands
        .open_view(":1.1", &t, &view(vec![]))
        .await
        .is_ok());

    let (r, t) = rigged().await;
    assert!(r.part().await["waiting"].is_object());
    tokio::time::advance(TOKEN_TTL).await;
    assert!(matches!(
        refused(r.commands.open_view(":1.1", &t, &view(vec![])).await),
        Refused::Expired(_)
    ));
    assert_eq!(r.part().await["waiting"], Value::Null);

    // Nobody uses it: the wait still ends.
    let (r, _) = rigged().await;
    tokio::time::advance(TOKEN_TTL).await;
    assert_eq!(r.part().await["waiting"], Value::Null);
}

#[tokio::test]
async fn tokens_are_bound_to_the_connection() {
    let r = rig();
    r.allow(APP);
    r.set(":1.1", APP, &[opener("view", "Open view")])
        .await
        .unwrap();
    let token = r.pick(&format!("{APP}/view")).await;
    assert!(matches!(
        refused(r.commands.open_view(":1.9", &token, &view(vec![])).await),
        Refused::Expired(_)
    ));
    assert!(r
        .commands
        .open_view(":1.1", &token, &view(vec![]))
        .await
        .is_ok());
}

#[tokio::test]
async fn a_new_pick_replaces_the_token() {
    let r = rig();
    r.allow(APP);
    r.set(":1.1", APP, &[opener("view", "Open view")])
        .await
        .unwrap();
    let first = r.pick(&format!("{APP}/view")).await;
    let second = r.pick(&format!("{APP}/view")).await;
    assert_ne!(first, second);
    assert!(matches!(
        refused(r.commands.open_view(":1.1", &first, &view(vec![])).await),
        Refused::Expired(_)
    ));
    assert!(r
        .commands
        .open_view(":1.1", &second, &view(vec![]))
        .await
        .is_ok());
}

#[tokio::test]
async fn waiting_while_a_token_is_out() {
    let r = rig();
    r.allow(APP);
    r.set(":1.1", APP, &[opener("view", "Open view")])
        .await
        .unwrap();
    let key = format!("{APP}/view");
    let token = r.pick(&key).await;
    assert_eq!(
        r.part().await["waiting"],
        json!({"app": APP, "appName": "Backup", "label": "Open view"})
    );
    r.commands
        .open_view(":1.1", &token, &view(vec![]))
        .await
        .unwrap();
    assert_eq!(r.part().await["waiting"], Value::Null);

    r.pick(&key).await;
    r.commands.dismiss().await;
    assert_eq!(r.part().await["waiting"], Value::Null);

    r.pick(&key).await;
    assert!(r.part().await["waiting"].is_object());
    r.commands.owner_gone(":1.1");
    assert_eq!(r.part().await["waiting"], Value::Null);
}

#[tokio::test]
async fn not_approved_without_commands() {
    let r = rig();
    r.allow(APP);
    r.set(":1.1", APP, &[opener("view", "Open view")])
        .await
        .unwrap();
    let token = r.pick(&format!("{APP}/view")).await;
    r.set(":1.1", APP, &[]).await.unwrap();
    assert!(matches!(
        refused(r.commands.open_view(":1.1", &token, &view(vec![])).await),
        Refused::NotApproved(_)
    ));
    assert_eq!(r.views().await.len(), 0);
}

#[tokio::test]
async fn at_most_four_deep() {
    let r = rig();
    let mut top = r.open_root().await;
    for _ in 0..3 {
        top = r.push(&top).await;
    }
    assert_eq!(r.views().await.len(), 4);
    assert_eq!(r.commands.choose(&top, "more", "").await, Ok(true));
    let token = r
        .signals
        .take()
        .last()
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .to_owned();
    assert!(matches!(
        refused(r.commands.open_view(":1.1", &token, &view(vec![])).await),
        Refused::TooMany(_)
    ));
    assert_eq!(r.views().await.len(), 4);
    assert_eq!(r.part().await["waiting"], Value::Null);
    assert!(matches!(
        refused(r.commands.open_view(":1.1", &token, &view(vec![])).await),
        Refused::Expired(_)
    ));
}

#[tokio::test]
async fn child_tokens_need_their_view_on_top() {
    let r = rig();
    let a = r.open_root().await;
    r.commands.choose(&a, "more", "").await.unwrap();
    let child = r
        .signals
        .take()
        .last()
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .to_owned();
    r.commands.back(&a).await.unwrap();
    assert!(matches!(
        refused(r.commands.open_view(":1.1", &child, &view(vec![])).await),
        Refused::Expired(_)
    ));

    // A view closed by its app takes the pick from it along.
    let a = r.open_root().await;
    let t1 = {
        r.commands.choose(&a, "more", "").await.unwrap();
        r.signals
            .take()
            .last()
            .unwrap()
            .rsplit(' ')
            .next()
            .unwrap()
            .to_owned()
    };
    let b = r
        .commands
        .open_view(
            ":1.1",
            &t1,
            &view(vec![it("run", "Run"), opener_item("more", "More")]),
        )
        .await
        .unwrap();
    r.commands.close_view(":1.1", &b).unwrap();
    r.commands.choose(&a, "more", "").await.unwrap();
    assert!(r.part().await["waiting"].is_object());
    r.commands.close_view(":1.1", &a).unwrap();
    assert_eq!(r.part().await["waiting"], Value::Null);
}

#[tokio::test]
async fn update_view_replaces_keys_and_items_whole() {
    let r = rig();
    let v = r.open_root().await;
    let upd = |c: BTreeMap<String, Val>| r.commands.update_view(":1.1", &v, &c);

    upd(dict(&[("title", s("New"))])).unwrap();
    let part = r.part().await;
    assert_eq!(part["views"][0]["title"], "New");
    assert_eq!(part["views"][0]["items"].as_array().unwrap().len(), 2);

    upd(dict(&[("items", Val::Dicts(vec![it("only", "Only")]))])).unwrap();
    let part = r.part().await;
    assert_eq!(part["views"][0]["items"].as_array().unwrap().len(), 1);
    assert_eq!(part["views"][0]["title"], "New");

    upd(dict(&[("filter", s("strata"))])).unwrap();
    let before = r.part().await;
    for bad in [
        dict(&[("filter", s("app"))]),
        // the good key sorts before the bad one, so a partial apply shows
        dict(&[("busy", Val::Bool(true)), ("title", Val::Bool(true))]),
        dict(&[
            ("empty", s("Changed")),
            (
                "items",
                Val::Dicts(vec![it("ok", "Ok"), dict(&[("id", s("no"))])]),
            ),
        ]),
    ] {
        assert!(
            matches!(upd(bad.clone()), Err(Refused::InvalidView(_))),
            "{bad:?}"
        );
    }
    // A refused update publishes nothing, so a no-op update that succeeds
    // marks the part dirty and shows what the refused ones left behind.
    upd(dict(&[("filter", s("strata"))])).unwrap();
    assert_eq!(
        r.part().await,
        before,
        "an invalid update changed something"
    );

    assert!(matches!(
        r.commands
            .update_view(":1.9", &v, &dict(&[("title", s("x"))])),
        Err(Refused::NoSuchView(_))
    ));
    assert!(matches!(
        r.commands
            .update_view(":1.1", "vnope", &dict(&[("title", s("x"))])),
        Err(Refused::NoSuchView(_))
    ));
}

#[tokio::test]
async fn close_view_pops_it_and_those_above() {
    let r = rig();
    let v1 = r.open_root().await;
    let v2 = r.push(&v1).await;
    let v3 = r.push(&v2).await;
    r.signals.take();
    assert!(matches!(
        r.commands.close_view(":1.9", &v2),
        Err(Refused::NoSuchView(_))
    ));
    r.commands.close_view(":1.1", &v2).unwrap();
    assert_eq!(r.views().await, [v1]);
    assert!(!r.views().await.contains(&v3));
    assert!(
        r.signals.take().is_empty(),
        "the app was told of its own close"
    );
}

#[tokio::test]
async fn choose_sends_chosen_to_the_owner_only() {
    let r = rig();
    let v = r
        .open_root_with(vec![
            it("run", "Run"),
            opener_item("more", "More"),
            dict(&[
                ("id", s("off")),
                ("label", s("Off")),
                ("enabled", Val::Bool(false)),
            ]),
        ])
        .await;
    let code = |e: Result<bool, strata_ipc::RpcError>| e.unwrap_err().code;

    assert_eq!(
        code(r.commands.choose(&v, "off", "").await),
        codes::INVALID_PARAMS
    );
    assert_eq!(
        code(r.commands.choose(&v, "run", "delete").await),
        codes::INVALID_PARAMS
    );
    assert_eq!(
        code(r.commands.choose("nope", "run", "").await),
        codes::NOT_FOUND
    );
    assert_eq!(
        code(r.commands.choose(&v, "nope", "").await),
        codes::NOT_FOUND
    );
    assert!(r.signals.take().is_empty());
    assert_eq!(r.views().await.len(), 1);

    // An item that opens: the pick stays, with a token.
    assert_eq!(r.commands.choose(&v, "more", "").await, Ok(true));
    let sent = r.signals.take();
    let token = sent[0]
        .strip_prefix(&format!(":1.1 chosen {v} more  "))
        .unwrap();
    assert_eq!(token.len(), 32);
    assert_eq!(r.views().await.len(), 1);
    // The view that is not on top takes no pick.
    let child = r
        .commands
        .open_view(":1.1", token, &view(vec![it("run", "Run")]))
        .await
        .unwrap();
    assert_eq!(
        code(r.commands.choose(&v, "run", "").await),
        codes::INVALID_PARAMS
    );
    assert!(r.signals.take().is_empty());

    // One that does not: the session ends.
    assert_eq!(r.commands.choose(&child, "run", "").await, Ok(false));
    assert_eq!(r.signals.take(), [format!(":1.1 chosen {child} run  ")]);
    assert_eq!(r.views().await.len(), 0);
}

#[tokio::test]
async fn back_pops_the_top() {
    let r = rig();
    let v1 = r.open_root().await;
    let v2 = r.push(&v1).await;
    r.signals.take();
    assert_eq!(
        r.commands.back(&v1).await.unwrap_err().code,
        codes::INVALID_PARAMS
    );
    assert_eq!(
        r.commands.back("nope").await.unwrap_err().code,
        codes::NOT_FOUND
    );
    assert!(r.signals.take().is_empty());
    r.commands.back(&v2).await.unwrap();
    assert_eq!(r.signals.take(), [format!(":1.1 dismissed {v2} back")]);
    assert_eq!(r.views().await, [v1]);
}

#[tokio::test]
async fn dismiss_goes_top_first() {
    let r = rig();
    let v1 = r.open_root().await;
    let v2 = r.push(&v1).await;
    let v3 = r.push(&v2).await;
    r.signals.take();
    r.commands.dismiss().await;
    assert_eq!(
        r.signals.take(),
        [
            format!(":1.1 dismissed {v3} closed"),
            format!(":1.1 dismissed {v2} closed"),
            format!(":1.1 dismissed {v1} closed"),
        ]
    );
    assert!(r.views().await.is_empty());
    r.commands.dismiss().await;
    assert!(r.signals.take().is_empty());
}

#[tokio::test]
async fn a_view_whose_owner_left_stays_gone() {
    let r = rig();
    let v1 = r.open_root().await;
    let v2 = r.push(&v1).await;
    r.signals.take();
    r.commands.owner_gone(":1.1");
    let part = r.part().await;
    assert_eq!(part["views"][1]["gone"], true);
    assert_eq!(part["views"][1]["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        r.commands.choose(&v2, "run", "").await.unwrap_err().code,
        codes::INVALID_PARAMS
    );
    r.commands.back(&v2).await.unwrap();
    assert!(r.signals.take().is_empty());
    r.commands.dismiss().await;
    assert!(r.signals.take().is_empty());
    assert!(r.views().await.is_empty());
}

#[tokio::test]
async fn a_new_root_view_replaces_the_stack() {
    let r = rig();
    let v1 = r.open_root().await;
    let v2 = r.push(&v1).await;
    r.signals.take();
    let token = r.pick(&format!("{APP}/view")).await;
    let v3 = r
        .commands
        .open_view(":1.1", &token, &view(vec![]))
        .await
        .unwrap();
    assert_eq!(
        r.signals.take(),
        [
            format!(":1.1 dismissed {v2} closed"),
            format!(":1.1 dismissed {v1} closed"),
        ]
    );
    assert_eq!(r.views().await, [v3]);
}

#[tokio::test]
async fn revoking_the_app_expires_its_views() {
    let r = rig();
    let v1 = r.open_root().await;
    let v2 = r.push(&v1).await;
    r.commands.choose(&v2, "more", "").await.unwrap();
    r.signals.take();
    r.commands
        .store_changed(
            APP,
            Some(&HashMap::from([(APP.to_owned(), vec!["no".to_owned()])])),
        )
        .await;
    assert_eq!(
        r.signals.take(),
        [
            format!(":1.1 dismissed {v2} expired"),
            format!(":1.1 dismissed {v1} expired"),
            ":1.1 approval denied".to_owned(),
        ]
    );
    let part = r.part().await;
    assert_eq!(part["views"], json!([]));
    assert_eq!(part["waiting"], Value::Null);
}

#[tokio::test]
async fn the_view_part() {
    let r = rig();
    let v = r
        .open_root_with(vec![
            dict(&[
                ("id", s("gen-42")),
                ("label", s("Generation 42")),
                ("meta", s("3 days ago")),
                ("tag", s("boot")),
                ("section", s("This week")),
                ("glyph-path", s("M0 0L1 1")),
                ("current", Val::Bool(true)),
                ("confirm", Val::Bool(true)),
                ("actions", Val::Dicts(vec![act("delete", "Delete")])),
            ]),
            it("plain", "Plain"),
        ])
        .await;
    r.commands
        .update_view(
            ":1.1",
            &v,
            &dict(&[
                ("placeholder", s("Generation")),
                ("empty", s("No generations")),
            ]),
        )
        .unwrap();
    assert_eq!(
        r.part().await["views"][0],
        json!({
            "id": v,
            "app": APP,
            "appName": "Backup",
            "title": "Title",
            "placeholder": "Generation",
            "empty": "No generations",
            "busy": false,
            "filter": "strata",
            "pending": false,
            "late": false,
            "gone": false,
            "items": [{
                "id": "gen-42",
                "label": "Generation 42",
                "meta": "3 days ago",
                "tag": "boot",
                "keywords": "",
                "section": "This week",
                "glyph": "",
                "glyphPath": "M0 0L1 1",
                "icon": "",
                "current": true,
                "enabled": true,
                "opens": false,
                "confirm": true,
                "actions": [{"id": "delete", "label": "Delete"}],
            }, {
                "id": "plain",
                "label": "Plain",
                "meta": "",
                "tag": "",
                "keywords": "",
                "section": "",
                "glyph": "",
                "glyphPath": "",
                "icon": "",
                "current": false,
                "enabled": true,
                "opens": false,
                "confirm": false,
                "actions": [],
            }],
        })
    );
}

// Item actions (#529).

fn act(id: &str, label: &str) -> BTreeMap<String, Val> {
    dict(&[("id", s(id)), ("label", s(label))])
}

fn with_actions(id: &str, acts: Vec<BTreeMap<String, Val>>) -> BTreeMap<String, Val> {
    dict(&[
        ("id", s(id)),
        ("label", s(id)),
        ("actions", Val::Dicts(acts)),
    ])
}

#[test]
fn item_actions_are_parsed_and_cut() {
    let i = item(&with_actions(
        "a",
        vec![
            act("delete", "Delete"),
            dict(&[
                ("id", s("copy-path")),
                ("label", s(&"L".repeat(40))),
                ("opens", Val::Bool(true)),
                ("confirm", Val::Bool(true)),
                ("surprise", s("x")),
            ]),
            act("x", "a\u{7}b\nc"),
        ],
    ))
    .unwrap();
    assert_eq!(i.actions.len(), 3);
    assert_eq!(
        i.actions[0],
        ItemAction {
            id: "delete".into(),
            label: "Delete".into()
        }
    );
    assert_eq!(i.actions[1].id, "copy-path");
    assert_eq!(i.actions[1].label.chars().count(), ACTION_LABEL_MAX);
    assert!(i.actions[1].label.ends_with('…'));
    assert_eq!(i.actions[2].label, "ab c");
    assert!(item(&it("b", "B")).unwrap().actions.is_empty());
    // Ids at the limit, and with a dash at either end.
    for id in ["a".repeat(32), "-a".to_owned(), "a-".to_owned()] {
        let i = item(&with_actions("a", vec![act(&id, "A")])).unwrap();
        assert_eq!(i.actions[0].id, id);
    }
}

#[tokio::test]
async fn bad_item_actions_are_refused() {
    let r = rig();
    r.allow(APP);
    r.set(":1.1", APP, &[opener("view", "Open view")])
        .await
        .unwrap();
    let token = r.pick(&format!("{APP}/view")).await;
    let before = r.part().await;

    let one = |acts: Vec<BTreeMap<String, Val>>| {
        dict(&[("items", Val::Dicts(vec![with_actions("a", acts)]))])
    };
    let raw = |actions: Val| {
        dict(&[(
            "items",
            Val::Dicts(vec![dict(&[
                ("id", s("a")),
                ("label", s("A")),
                ("actions", actions),
            ])]),
        )])
    };
    let mut cases = vec![
        raw(s("delete")),
        raw(Val::Bool(true)),
        one(vec![
            act("a", "A"),
            act("b", "B"),
            act("c", "C"),
            act("d", "D"),
        ]),
        one(vec![dict(&[("label", s("L"))])]),
        // `-` alone is Enter on `strata command`'s `chosen` line.
        one(vec![act("-", "Dash")]),
        one(vec![act("x", "A"), act("x", "B")]),
        one(vec![dict(&[("id", s("x"))])]),
        one(vec![act("x", "\u{7}")]),
        one(vec![dict(&[("id", s("x")), ("label", Val::Bool(true))])]),
        one(vec![dict(&[("id", Val::Bool(true)), ("label", s("L"))])]),
    ];
    for id in ["Delete", "a b", "a/b", "", &"a".repeat(33)] {
        cases.push(one(vec![act(id, "L")]));
    }
    for case in cases {
        let got = r.commands.open_view(":1.1", &token, &case).await;
        assert!(
            matches!(got, Err(Refused::InvalidView(_))),
            "{case:?} gave {got:?}"
        );
    }
    assert_eq!(r.part().await, before, "a refused view changed the part");
    // The token was not spent by any of them.
    assert!(r
        .commands
        .open_view(":1.1", &token, &view(vec![it("a", "A")]))
        .await
        .is_ok());

    // An update with a bad action applies nothing of it.
    let v = r.views().await.remove(0);
    let mut bad = one(vec![act("-", "Dash")]);
    bad.insert("title".into(), s("New"));
    assert!(matches!(
        r.commands.update_view(":1.1", &v, &bad),
        Err(Refused::InvalidView(_))
    ));
    assert_eq!(r.part().await["views"][0]["title"], "Title");
}

#[tokio::test]
async fn choose_sends_the_item_action() {
    let r = rig();
    let mut opener = opener_item("more", "More");
    opener.insert("actions".into(), Val::Dicts(vec![act("delete", "Delete")]));
    let mut off = with_actions("off", vec![act("delete", "Delete")]);
    off.insert("enabled".into(), Val::Bool(false));
    let v = r
        .open_root_with(vec![
            with_actions(
                "run",
                vec![act("delete", "Delete"), act("copy-path", "Copy path")],
            ),
            opener,
            off,
        ])
        .await;
    let code = |e: Result<bool, strata_ipc::RpcError>| e.unwrap_err().code;

    for (item, action) in [("run", "nope"), ("run", "-"), ("off", "delete")] {
        assert_eq!(
            code(r.commands.choose(&v, item, action).await),
            codes::INVALID_PARAMS,
            "{item} {action}"
        );
    }
    assert!(r.signals.take().is_empty());
    assert_eq!(r.views().await.len(), 1);

    // An item that opens: its action still ends the session, with no token.
    assert_eq!(r.commands.choose(&v, "more", "delete").await, Ok(false));
    assert_eq!(r.signals.take(), [format!(":1.1 chosen {v} more delete ")]);
    assert_eq!(r.views().await.len(), 0);
    assert_eq!(r.part().await["waiting"], Value::Null);

    // The action is what is sent, not "".
    let r = rig();
    let v = r
        .open_root_with(vec![with_actions(
            "run",
            vec![act("delete", "Delete"), act("copy-path", "Copy path")],
        )])
        .await;
    assert_eq!(r.commands.choose(&v, "run", "copy-path").await, Ok(false));
    assert_eq!(
        r.signals.take(),
        [format!(":1.1 chosen {v} run copy-path ")]
    );
}

// App filtering (#528).

async fn ms(n: u64) {
    tokio::time::advance(Duration::from_millis(n)).await;
}

fn views_part(p: &Value) -> &Value {
    &p["views"][0]
}

#[tokio::test(start_paused = true)]
async fn filter_app_opens_and_stays_fixed() {
    let r = rig();
    let v = r.open_app_root().await;
    assert_eq!(views_part(&r.part().await)["filter"], "app");
    let got = r
        .commands
        .update_view(":1.1", &v, &dict(&[("filter", s("strata"))]));
    assert!(matches!(got, Err(Refused::InvalidView(_))), "{got:?}");
    r.commands
        .update_view(":1.1", &v, &dict(&[("filter", s("app"))]))
        .unwrap();
    // And the other way round.
    let w = rig();
    let v = w.open_root().await;
    let got = w
        .commands
        .update_view(":1.1", &v, &dict(&[("filter", s("app"))]));
    assert!(matches!(got, Err(Refused::InvalidView(_))), "{got:?}");
}

#[tokio::test(start_paused = true)]
async fn queries_wait_for_a_pause() {
    let r = rig();
    let v = r.open_app_root().await;
    r.signals.take();
    r.commands.query(&v, "a").unwrap();
    ms(50).await;
    r.commands.query(&v, "ab").unwrap();
    ms(119).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), Vec::<String>::new());
    ms(1).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), vec![format!(":1.1 query {v} 1 ab")]);
    // Nothing more is held.
    ms(1000).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn queries_are_spaced() {
    let r = rig();
    let v = r.open_app_root().await;
    r.signals.take();
    r.commands.query(&v, "a").unwrap();
    ms(120).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), vec![format!(":1.1 query {v} 1 a")]);
    r.commands.query(&v, "b").unwrap();
    ms(120).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), Vec::<String>::new());
    // The gap is 125 ms after the send, not after the key.
    let due = r.commands.next_query().unwrap();
    assert_eq!(due - Instant::now(), Duration::from_millis(5));
    ms(5).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), vec![format!(":1.1 query {v} 2 b")]);
}

#[tokio::test(start_paused = true)]
async fn same_text_is_not_sent_again() {
    let r = rig();
    let v = r.open_app_root().await;
    r.signals.take();
    // Typed and deleted inside the delay: nothing to ask.
    r.commands.query(&v, "a").unwrap();
    r.commands.query(&v, "").unwrap();
    ms(200).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), Vec::<String>::new());
    assert_eq!(views_part(&r.part().await)["pending"], false);

    r.commands.query(&v, "a").unwrap();
    assert_eq!(views_part(&r.part().await)["pending"], true);
    ms(200).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), vec![format!(":1.1 query {v} 1 a")]);
    r.commands.query(&v, "a").unwrap();
    ms(200).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), Vec::<String>::new());
    assert_eq!(views_part(&r.part().await)["pending"], true);
    r.answer_with(&v, 1, "x").unwrap();
    assert_eq!(views_part(&r.part().await)["pending"], false);
}

#[tokio::test(start_paused = true)]
async fn serials_only_go_up_per_view() {
    let r = rig();
    let v = r.open_app_root().await;
    r.signals.take();
    for (n, text) in ["a", "b", "c"].into_iter().enumerate() {
        r.commands.query(&v, text).unwrap();
        ms(200).await;
        r.commands.tick().await;
        assert_eq!(
            r.signals.take(),
            vec![format!(":1.1 query {v} {} {text}", n + 1)]
        );
    }
    // A child view of the app's own starts at 1.
    r.commands.choose(&v, "more", "").await.unwrap();
    let token = r.signals.take().pop().unwrap();
    let token = token.rsplit(' ').next().unwrap().to_owned();
    let mut child = view(vec![it("a", "A")]);
    child.insert("filter".into(), s("app"));
    let c = r.commands.open_view(":1.1", &token, &child).await.unwrap();
    r.commands.query(&c, "z").unwrap();
    ms(200).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), vec![format!(":1.1 query {c} 1 z")]);
}

/// Lets the spawned `run` loop work.
async fn settle() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn the_run_loop_sends_a_query_when_it_is_due() {
    let r = rig();
    let v = r.open_app_root().await;
    r.signals.take();
    tokio::spawn(r.commands.clone().run());
    settle().await;
    // 30 ms after a tick: due at 150 ms, between the ticks at 100 and 200.
    ms(30).await;
    settle().await;
    r.commands.query(&v, "a").unwrap();
    ms(119).await;
    settle().await;
    assert_eq!(r.signals.take(), Vec::<String>::new());
    ms(2).await;
    settle().await;
    assert_eq!(r.signals.take(), vec![format!(":1.1 query {v} 1 a")]);
    // The next one waits for the gap, 125 ms after the send, which is not a
    // tick either (the send was at 150 ms, so the gap ends at 275 ms).
    r.commands.query(&v, "b").unwrap();
    ms(120).await;
    settle().await;
    assert_eq!(r.signals.take(), Vec::<String>::new());
    ms(4).await;
    settle().await;
    assert_eq!(r.signals.take(), Vec::<String>::new());
    ms(2).await;
    settle().await;
    assert_eq!(r.signals.take(), vec![format!(":1.1 query {v} 2 b")]);
}

#[tokio::test(start_paused = true)]
async fn going_back_asks_the_view_below_for_nothing_again() {
    let r = rig();
    let v = r.open_app_root().await;
    r.commands.query(&v, "mo").unwrap();
    ms(200).await;
    r.commands.tick().await;
    r.commands
        .update_view(
            ":1.1",
            &v,
            &dict(&[
                ("serial", Val::Num(1.0)),
                ("items", Val::Dicts(vec![opener_item("more", "More")])),
            ]),
        )
        .unwrap();
    r.signals.take();
    // Pick an item that opens a view of the app's own, then go back.
    r.commands.choose(&v, "more", "").await.unwrap();
    let token = r.signals.take().pop().unwrap();
    let token = token.rsplit(' ').next().unwrap().to_owned();
    let c = r
        .commands
        .open_view(":1.1", &token, &view(vec![it("c", "C")]))
        .await
        .unwrap();
    r.signals.take();
    r.commands.back(&c).await.unwrap();
    assert_eq!(r.signals.take(), vec![format!(":1.1 dismissed {c} back")]);
    // The rows are the answer to "mo" under an empty input: pending now.
    assert_eq!(views_part(&r.part().await)["pending"], true);
    ms(200).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), vec![format!(":1.1 query {v} 2 ")]);
    r.answer_with(&v, 2, "a").unwrap();
    assert_eq!(views_part(&r.part().await)["pending"], false);
}

#[tokio::test(start_paused = true)]
async fn the_part_says_pending_when_the_key_is_typed() {
    let r = rig();
    let v = r.open_app_root().await;
    r.commands.query(&v, "f").unwrap();
    // Not at the next tick: the call's own publish.
    let part = r.hub.snapshot().parts[PART].clone();
    assert_eq!(views_part(&part)["pending"], true);
}

#[tokio::test(start_paused = true)]
async fn stale_answers_keep_the_newer_rows() {
    let r = rig();
    let v = r.open_app_root().await;
    for text in ["a", "b"] {
        r.commands.query(&v, text).unwrap();
        ms(200).await;
        r.commands.tick().await;
    }
    r.signals.take();
    let update = |c: &[(&str, Val)]| r.commands.update_view(":1.1", &v, &dict(c));
    let items = |id: &str| Val::Dicts(vec![it(id, id)]);

    // Serial 1 is older than the last sent, 2: its title applies, its items
    // do not.
    update(&[
        ("items", items("x")),
        ("serial", Val::Num(1.0)),
        ("title", s("T2")),
    ])
    .unwrap();
    let p = r.part().await;
    assert_eq!(views_part(&p)["title"], "T2");
    assert_eq!(r.item_ids().await, ["a", "more"]);
    assert_eq!(views_part(&p)["pending"], true);
    // No serial is 0, older than 2 too.
    update(&[("items", items("y"))]).unwrap();
    assert_eq!(r.item_ids().await, ["a", "more"]);
    // The matching one shows.
    update(&[("items", items("z")), ("serial", Val::Num(2.0))]).unwrap();
    assert_eq!(r.item_ids().await, ["z"]);
    assert_eq!(views_part(&r.part().await)["pending"], false);
    // A serial that was never sent is refused, whole.
    let got = update(&[
        ("items", items("w")),
        ("serial", Val::Num(3.0)),
        ("title", s("T3")),
    ]);
    assert!(matches!(got, Err(Refused::InvalidView(_))), "{got:?}");
    assert_eq!(r.item_ids().await, ["z"]);
    assert_eq!(views_part(&r.part().await)["title"], "T2");
    // A serial of the wrong kind is refused.
    for bad in [
        s("1"),
        Val::Bool(true),
        Val::Num(-1.0),
        Val::Num(1.5),
        Val::Num(4_294_967_296.0),
        Val::Num(f64::NAN),
    ] {
        let got = update(&[("serial", bad.clone()), ("title", s("T4"))]);
        assert!(
            matches!(got, Err(Refused::InvalidView(_))),
            "{bad:?}: {got:?}"
        );
    }
    // A stale answer with a bad item fails whole.
    let got = update(&[
        ("serial", Val::Num(1.0)),
        ("title", s("T5")),
        ("items", Val::Dicts(vec![dict(&[("id", s("q"))])])),
    ]);
    assert!(matches!(got, Err(Refused::InvalidView(_))), "{got:?}");
    assert_eq!(views_part(&r.part().await)["title"], "T2");
    // Without items a serial does nothing.
    update(&[("serial", Val::Num(1.0)), ("busy", Val::Bool(true))]).unwrap();
    assert_eq!(views_part(&r.part().await)["busy"], true);
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_query_is_late() {
    let r = rig();
    let v = r.open_app_root().await;
    r.commands.query(&v, "a").unwrap();
    ms(120).await;
    r.commands.tick().await;
    ms(QUERY_TIMEOUT.as_millis() as u64 - 1).await;
    let p = r.part().await;
    assert_eq!(views_part(&p)["late"], false);
    assert_eq!(views_part(&p)["pending"], true);
    ms(1).await;
    let p = r.part().await;
    assert_eq!(views_part(&p)["late"], true);
    assert_eq!(views_part(&p)["pending"], true);
    r.answer_with(&v, 1, "x").unwrap();
    let p = r.part().await;
    assert_eq!(views_part(&p)["late"], false);
    assert_eq!(views_part(&p)["pending"], false);

    // A new query clears it when it is sent.
    r.commands.query(&v, "b").unwrap();
    ms(200).await;
    r.commands.tick().await;
    ms(QUERY_TIMEOUT.as_millis() as u64).await;
    assert_eq!(views_part(&r.part().await)["late"], true);
    r.commands.query(&v, "c").unwrap();
    ms(200).await;
    let p = r.part().await;
    assert_eq!(views_part(&p)["late"], false);
    assert_eq!(views_part(&p)["pending"], true);
}

#[tokio::test]
async fn queries_go_only_to_the_top_app_view() {
    let r = rig();
    let w = r.open_root().await;
    let code = |e: RpcError| e.code;
    assert_eq!(
        code(r.commands.query("vnone", "a").unwrap_err()),
        codes::NOT_FOUND
    );
    assert_eq!(
        code(r.commands.query(&w, "a").unwrap_err()),
        codes::INVALID_PARAMS
    );
    let r = rig();
    let v = r.open_app_root().await;
    r.commands.query(&v, "a").unwrap();
    r.commands.choose(&v, "more", "").await.unwrap();
    let token = r.signals.take().pop().unwrap();
    let token = token.rsplit(' ').next().unwrap().to_owned();
    let mut child = view(vec![it("a", "A")]);
    child.insert("filter".into(), s("app"));
    let c = r.commands.open_view(":1.1", &token, &child).await.unwrap();
    assert_eq!(
        code(r.commands.query(&v, "a").unwrap_err()),
        codes::INVALID_PARAMS
    );
    r.commands.query(&c, "a").unwrap();
    r.commands.owner_gone(":1.1");
    assert_eq!(
        code(r.commands.query(&c, "a").unwrap_err()),
        codes::INVALID_PARAMS
    );
}

#[tokio::test(start_paused = true)]
async fn a_pick_drops_the_held_query() {
    let r = rig();
    let v = r.open_app_root().await;
    r.signals.take();
    r.commands.query(&v, "x").unwrap();
    r.commands.choose(&v, "more", "").await.unwrap();
    ms(200).await;
    r.commands.tick().await;
    let sent = r.signals.take();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(" chosen "), "{sent:?}");

    // Back: the view and its query go.
    let r = rig();
    let v = r.open_app_root().await;
    r.signals.take();
    r.commands.query(&v, "x").unwrap();
    r.commands.back(&v).await.unwrap();
    ms(200).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), vec![format!(":1.1 dismissed {v} back")]);
}

#[tokio::test(start_paused = true)]
async fn query_text_is_cleaned() {
    assert_eq!(query_text("a\nb\tc\u{7}d\r"), "a b cd ");
    assert_eq!(query_text(&"é".repeat(300)).chars().count(), QUERY_MAX);
    let r = rig();
    let v = r.open_app_root().await;
    r.signals.take();
    r.commands.query(&v, "a\nb\tc\u{7}").unwrap();
    ms(200).await;
    r.commands.tick().await;
    assert_eq!(r.signals.take(), vec![format!(":1.1 query {v} 1 a b c")]);
    r.commands.query(&v, &"x".repeat(300)).unwrap();
    ms(200).await;
    r.commands.tick().await;
    assert_eq!(
        r.signals.take(),
        vec![format!(":1.1 query {v} 2 {}", "x".repeat(QUERY_MAX))]
    );
}

#[tokio::test(start_paused = true)]
async fn strata_views_ignore_serial() {
    let r = rig();
    let v = r.open_root().await;
    r.commands
        .update_view(
            ":1.1",
            &v,
            &dict(&[
                ("serial", Val::Num(5.0)),
                ("items", Val::Dicts(vec![it("n", "N")])),
            ]),
        )
        .unwrap();
    assert_eq!(r.item_ids().await, ["n"]);
    let bad = r
        .commands
        .update_view(":1.1", &v, &dict(&[("serial", s("5"))]));
    assert!(matches!(bad, Err(Refused::InvalidView(_))), "{bad:?}");
    assert!(r.commands.query(&v, "a").is_err());
    let p = r.part().await;
    assert_eq!(views_part(&p)["pending"], false);
    assert_eq!(views_part(&p)["late"], false);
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

    async fn call(
        client: &zbus::Connection,
        member: &str,
        body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
    ) -> zbus::Result<zbus::Message> {
        client
            .call_method(Some(NAME), PATH, Some(INTERFACE), member, body)
            .await
    }

    /// The next signal `member` on `stream`, within 5 s.
    async fn next_signal(stream: &mut zbus::MessageStream, member: &str) -> zbus::Message {
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(Ok(m)) = stream.next().await {
                if m.header().member().is_some_and(|n| n.as_str() == member) {
                    return m;
                }
            }
            panic!("stream ended");
        })
        .await
        .unwrap()
    }

    fn row(id: &str, opens: bool) -> HashMap<&'static str, Value<'static>> {
        HashMap::from([
            ("id", Value::from(id.to_owned())),
            ("label", Value::from(id.to_owned())),
            ("opens", Value::from(opens)),
        ])
    }

    #[tokio::test]
    async fn views_end_to_end() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let hub = Arc::new(StateHub::new());
        let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
        let commands = Commands::new(hub.clone(), dialogs, [("org.example.App".to_owned(), true)]);
        tokio::spawn(commands.clone().run());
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
        let mut signals = zbus::MessageStream::from(&app);
        let other = connect(&address).await;
        let mut other_signals = zbus::MessageStream::from(&other);

        let mut opener = command("view", "Open view");
        opener.insert("opens", Value::from(true));
        set_commands(&app, "org.example.App", vec![opener])
            .await
            .unwrap();
        part_until(&hub, |p| p["commands"][0]["key"] == "org.example.App/view").await;

        assert_eq!(commands.invoke("org.example.App/view").await, Ok(true));
        let m = next_signal(&mut signals, "Invoked").await;
        let (id, token): (String, String) = m.body().deserialize().unwrap();
        assert_eq!(id, "view");
        assert_eq!(token.len(), 32);

        let view = || {
            HashMap::from([
                ("title", Value::from("Roll back".to_owned())),
                ("items", Value::from(vec![row("a", true), row("b", false)])),
            ])
        };
        // Another connection cannot spend the pick.
        let err = call(&other, "OpenView", &(token.as_str(), view()))
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.Expired"
        );
        // An oversized view is refused and leaves the pick unspent.
        let mut huge = view();
        huge.insert("pad", Value::from("x".repeat(VIEW_MESSAGE_MAX + 1)));
        let err = call(&app, "OpenView", &(token.as_str(), huge))
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.InvalidView"
        );
        let reply = call(&app, "OpenView", &(token.as_str(), view()))
            .await
            .unwrap();
        let view_id: String = reply.body().deserialize().unwrap();
        let part = part_until(&hub, |p| p["views"][0]["id"] == view_id.as_str()).await;
        assert_eq!(part["views"][0]["items"].as_array().unwrap().len(), 2);
        assert_eq!(part["waiting"], serde_json::Value::Null);

        let err = call(&app, "OpenView", &(token.as_str(), view()))
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.Expired"
        );
        let big = HashMap::from([("title", Value::from("x".repeat(VIEW_MESSAGE_MAX + 1)))]);
        let err = call(&app, "UpdateView", &(view_id.as_str(), big))
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.InvalidView"
        );
        let change = HashMap::from([("busy", Value::from(true))]);
        let err = call(&other, "UpdateView", &(view_id.as_str(), change.clone()))
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.NoSuchView"
        );
        call(&app, "UpdateView", &(view_id.as_str(), change))
            .await
            .unwrap();
        part_until(&hub, |p| p["views"][0]["busy"] == true).await;

        // The pick of an item reaches the app, and only the app.
        assert_eq!(commands.choose(&view_id, "b", "").await, Ok(false));
        let m = next_signal(&mut signals, "Chosen").await;
        let got: (String, String, String, String) = m.body().deserialize().unwrap();
        assert_eq!(
            got,
            (
                view_id.clone(),
                "b".to_owned(),
                String::new(),
                String::new()
            )
        );
        let leaked = tokio::time::timeout(
            Duration::from_millis(200),
            next_signal(&mut other_signals, "Chosen"),
        )
        .await;
        assert!(leaked.is_err(), "another connection saw the pick");

        // A second view, and the palette closing.
        assert_eq!(commands.invoke("org.example.App/view").await, Ok(true));
        let m = next_signal(&mut signals, "Invoked").await;
        let (_, token): (String, String) = m.body().deserialize().unwrap();
        let reply = call(&app, "OpenView", &(token.as_str(), view()))
            .await
            .unwrap();
        let second: String = reply.body().deserialize().unwrap();
        commands.dismiss().await;
        let m = next_signal(&mut signals, "Dismissed").await;
        let got: (String, String) = m.body().deserialize().unwrap();
        assert_eq!(got, (second, "closed".to_owned()));
    }

    #[tokio::test]
    async fn item_actions_end_to_end() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let hub = Arc::new(StateHub::new());
        let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
        let commands = Commands::new(hub.clone(), dialogs, [("org.example.App".to_owned(), true)]);
        tokio::spawn(commands.clone().run());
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
        let mut signals = zbus::MessageStream::from(&app);

        let mut opener = command("view", "Open view");
        opener.insert("opens", Value::from(true));
        set_commands(&app, "org.example.App", vec![opener])
            .await
            .unwrap();
        part_until(&hub, |p| p["commands"][0]["key"] == "org.example.App/view").await;

        let action = |id: &str, label: &str| {
            HashMap::from([
                ("id", Value::from(id.to_owned())),
                ("label", Value::from(label.to_owned())),
            ])
        };
        let view_with = |id: &str| {
            let mut a = row("a", false);
            a.insert("actions", Value::from(vec![action(id, "Delete")]));
            HashMap::from([("items", Value::from(vec![a]))])
        };

        assert_eq!(commands.invoke("org.example.App/view").await, Ok(true));
        let m = next_signal(&mut signals, "Invoked").await;
        let (_, token): (String, String) = m.body().deserialize().unwrap();
        let reply = call(&app, "OpenView", &(token.as_str(), view_with("delete")))
            .await
            .unwrap();
        let view_id: String = reply.body().deserialize().unwrap();
        // An item's actions are rows inside a row: they must get through.
        part_until(&hub, |p| {
            p["views"][0]["items"][0]["actions"][0]["id"] == "delete"
        })
        .await;

        assert_eq!(commands.choose(&view_id, "a", "delete").await, Ok(false));
        let m = next_signal(&mut signals, "Chosen").await;
        let got: (String, String, String, String) = m.body().deserialize().unwrap();
        assert_eq!(
            got,
            (view_id, "a".to_owned(), "delete".to_owned(), String::new())
        );

        // `-` alone is refused.
        assert_eq!(commands.invoke("org.example.App/view").await, Ok(true));
        let m = next_signal(&mut signals, "Invoked").await;
        let (_, token): (String, String) = m.body().deserialize().unwrap();
        let err = call(&app, "OpenView", &(token.as_str(), view_with("-")))
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Commands1.Error.InvalidView"
        );
    }

    #[tokio::test]
    async fn queries_end_to_end() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let hub = Arc::new(StateHub::new());
        let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
        let commands = Commands::new(hub.clone(), dialogs, [("org.example.App".to_owned(), true)]);
        tokio::spawn(commands.clone().run());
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
        let mut signals = zbus::MessageStream::from(&app);
        let other = connect(&address).await;
        let mut other_signals = zbus::MessageStream::from(&other);

        let mut opener = command("view", "Open view");
        opener.insert("opens", Value::from(true));
        set_commands(&app, "org.example.App", vec![opener])
            .await
            .unwrap();
        part_until(&hub, |p| p["commands"][0]["key"] == "org.example.App/view").await;
        assert_eq!(commands.invoke("org.example.App/view").await, Ok(true));
        let m = next_signal(&mut signals, "Invoked").await;
        let (_, token): (String, String) = m.body().deserialize().unwrap();
        let view = HashMap::from([
            ("filter", Value::from("app".to_owned())),
            ("items", Value::from(vec![row("a", false)])),
        ]);
        let reply = call(&app, "OpenView", &(token.as_str(), view))
            .await
            .unwrap();
        let view_id: String = reply.body().deserialize().unwrap();
        part_until(&hub, |p| p["views"][0]["filter"] == "app").await;

        commands.query(&view_id, "gen").unwrap();
        let m = next_signal(&mut signals, "Query").await;
        let got: (String, String, u32) = m.body().deserialize().unwrap();
        assert_eq!(got, (view_id.clone(), "gen".to_owned(), 1));
        let leaked = tokio::time::timeout(
            Duration::from_millis(300),
            next_signal(&mut other_signals, "Query"),
        )
        .await;
        assert!(leaked.is_err(), "another connection saw the query");

        let answer = HashMap::from([
            ("serial", Value::from(1u32)),
            ("items", Value::from(vec![row("b", false)])),
        ]);
        call(&app, "UpdateView", &(view_id.as_str(), answer))
            .await
            .unwrap();
        part_until(&hub, |p| {
            p["views"][0]["pending"] == false && p["views"][0]["items"][0]["id"] == "b"
        })
        .await;
    }
}

// Share views (#574).

const SHARER: &str = "org.example.Chat";

impl Rig {
    /// Records how share sessions end.
    fn watch(&self) -> Arc<Mutex<Vec<(String, ShareEnd)>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        self.commands.watch_shares(Arc::new(move |share, end| {
            s.lock().unwrap().push((share.to_owned(), end));
        }));
        seen
    }

    /// The token for share `share` of an app with no commands at all.
    fn share_token(&self, share: &str) -> String {
        self.commands
            .share_token(":1.2", SHARER, "Chat", "Send to a chat", share)
            .unwrap()
    }
}

#[tokio::test]
async fn a_share_view_needs_no_commands_approval_and_a_leaf_pick_ends_it() {
    let r = rig();
    let seen = r.watch();
    let token = r.share_token("s1");
    let waiting = r.part().await["waiting"].clone();
    assert_eq!(waiting["app"], SHARER);
    assert_eq!(waiting["appName"], "Chat");
    // Only the connection that set the targets may use it.
    assert!(matches!(
        r.commands.open_view(":1.9", &token, &view(vec![])).await,
        Err(Refused::Expired(_))
    ));
    let root = r
        .commands
        .open_view(
            ":1.2",
            &token,
            &view(vec![opener_item("project", "strata"), it("new", "New")]),
        )
        .await
        .unwrap();
    // An item that opens keeps the session, and its share, going.
    assert!(r.commands.choose(&root, "project", "").await.unwrap());
    let t2 = r
        .signals
        .take()
        .last()
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .to_owned();
    let child = r
        .commands
        .open_view(":1.2", &t2, &view(vec![it("fix-login", "fix-login")]))
        .await
        .unwrap();
    assert!(seen.lock().unwrap().is_empty());
    assert!(!r.commands.choose(&child, "fix-login", "").await.unwrap());
    assert_eq!(*seen.lock().unwrap(), [("s1".to_owned(), ShareEnd::Picked)]);
}

#[tokio::test]
async fn a_share_view_left_or_replaced_is_dismissed() {
    // Esc from its first view.
    let r = rig();
    let seen = r.watch();
    let t = r.share_token("s1");
    let root = r
        .commands
        .open_view(":1.2", &t, &view(vec![]))
        .await
        .unwrap();
    r.commands.back(&root).await.unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        [("s1".to_owned(), ShareEnd::Dismissed)]
    );

    // The palette closed, before the view came or after.
    let r = rig();
    let seen = r.watch();
    r.share_token("s2");
    r.commands.dismiss().await;
    let t = r.share_token("s3");
    r.commands
        .open_view(":1.2", &t, &view(vec![]))
        .await
        .unwrap();
    r.commands.dismiss().await;
    assert_eq!(
        *seen.lock().unwrap(),
        [
            ("s2".to_owned(), ShareEnd::Dismissed),
            ("s3".to_owned(), ShareEnd::Dismissed)
        ]
    );

    // Another command picked meanwhile.
    let r = rig();
    let seen = r.watch();
    r.share_token("s4");
    r.allow(APP);
    r.set(":1.1", APP, &[opener("view", "Open view")])
        .await
        .unwrap();
    r.pick(&format!("{APP}/view")).await;
    assert_eq!(
        *seen.lock().unwrap(),
        [("s4".to_owned(), ShareEnd::Dismissed)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_share_with_no_view_in_time_is_unanswered() {
    let r = rig();
    let seen = r.watch();
    let t = r.share_token("s1");
    tokio::time::advance(TOKEN_TTL).await;
    r.commands.tick().await;
    assert_eq!(*seen.lock().unwrap(), [("s1".to_owned(), ShareEnd::NoView)]);
    assert!(matches!(
        r.commands.open_view(":1.2", &t, &view(vec![])).await,
        Err(Refused::Expired(_))
    ));
}

#[tokio::test(start_paused = true)]
async fn a_late_open_view_ends_the_share() {
    let r = rig();
    let seen = r.watch();
    let t = r.share_token("s1");
    tokio::time::advance(TOKEN_TTL).await;
    // Before any tick: the late call itself ends it.
    assert!(matches!(
        r.commands.open_view(":1.2", &t, &view(vec![])).await,
        Err(Refused::Expired(_))
    ));
    assert_eq!(*seen.lock().unwrap(), [("s1".to_owned(), ShareEnd::NoView)]);
    r.commands.tick().await;
    assert_eq!(seen.lock().unwrap().len(), 1, "once");
}

#[tokio::test]
async fn an_app_closing_its_share_view_dismisses_the_share() {
    let r = rig();
    let seen = r.watch();
    let t = r.share_token("s1");
    let root = r
        .commands
        .open_view(":1.2", &t, &view(vec![]))
        .await
        .unwrap();
    r.commands.close_view(":1.2", &root).unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        [("s1".to_owned(), ShareEnd::Dismissed)]
    );
}

#[tokio::test]
async fn share_views_end_when_share1_revokes_the_app() {
    let r = rig();
    let t = r.share_token("s1");
    let root = r
        .commands
        .open_view(":1.2", &t, &view(vec![it("a", "A")]))
        .await
        .unwrap();
    r.signals.take();
    r.commands.end_shares_of(SHARER);
    assert_eq!(r.part().await["views"], serde_json::json!([]));
    until(|| !r.signals.0.lock().unwrap().is_empty()).await;
    assert_eq!(r.signals.take(), [format!(":1.2 dismissed {root} expired")]);
    assert!(r.commands.choose(&root, "a", "").await.is_err());
}
