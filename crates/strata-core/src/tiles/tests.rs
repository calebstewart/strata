use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Map, Value};
use strata_ipc::codes;

use super::*;
use crate::extapp::{valid_app_id, verify};
use crate::portal::dialog::{BoxFuture as DialogFuture, Dialogs, Placer};
use crate::state::StateHub;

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
    fn action<'a>(
        &'a self,
        owner: &'a str,
        tile: &'a str,
        action: &'a str,
        value: ActionValue,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push(format!("{owner} {tile} {action} {value:?}"));
        })
    }

    fn approval<'a>(
        &'a self,
        owner: &'a str,
        tile: &'a str,
        approval: Approval,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .push(format!("{owner} {tile} approval {}", approval.as_str()));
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
    tiles: Arc<Tiles>,
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    grants: Arc<FakeGrants>,
    signals: Arc<FakeSignals>,
}

fn rig_with(grants: FakeGrants, nix: &[&str]) -> Rig {
    let nix: Vec<(&str, bool)> = nix.iter().map(|s| (*s, true)).collect();
    rig_nix(grants, &nix)
}

/// `nix`: the tiles named in Nix, approved (`true`) or denied.
fn rig_nix(grants: FakeGrants, nix: &[(&str, bool)]) -> Rig {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
    let tiles = Tiles::new(
        hub.clone(),
        dialogs.clone(),
        nix.iter().map(|(s, a)| ((*s).to_owned(), *a)),
    );
    let grants = Arc::new(grants);
    let signals = Arc::new(FakeSignals::default());
    tiles.attach(grants.clone(), signals.clone());
    Rig {
        tiles,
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
    async fn register(
        &self,
        owner: &str,
        app: &str,
        id: &str,
        changes: &BTreeMap<String, Val>,
    ) -> Result<Approval, Refused> {
        self.tiles
            .register(owner, app, "Syncthing", id, changes)
            .await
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

    /// The first card, once it is listed.
    async fn card(&self) -> Value {
        for _ in 0..200 {
            if let Some(c) = self.cards().into_iter().next() {
                return c;
            }
            tokio::task::yield_now().await;
        }
        panic!("no card");
    }

    /// The first card, once it is listed, marked as shown: no shell timeout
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

    /// Whether tile `key` has no card of its own any more.
    fn cardless(&self, key: &str) -> bool {
        self.tiles
            .lock()
            .tiles
            .get(key)
            .is_some_and(|t| t.card.is_none())
    }

    async fn answer(&self, id: u64, response: u32) {
        self.dialogs.shown(id).unwrap();
        self.dialogs.answer(id, response, Map::new()).unwrap();
    }

    async fn part(&self) -> Value {
        self.tiles.tick().await;
        self.hub.snapshot().parts[PART].clone()
    }

    fn allow(&self, key: &str, app: &str) {
        self.grants
            .values
            .lock()
            .unwrap()
            .insert((key.to_owned(), app.to_owned()), vec!["yes".to_owned()]);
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

fn toggle() -> BTreeMap<String, Val> {
    dict(&[
        ("kind", s("toggle")),
        ("label", s("Sync")),
        ("value", s("Up to date")),
        ("glyph", s("sync")),
    ])
}

fn row(id: &str) -> BTreeMap<String, Val> {
    dict(&[("id", s(id)), ("label", s(id))])
}

const APP: &str = "org.syncthing.Syncthing";
const KEY: &str = "org.syncthing.Syncthing/sync";

// Text and validation.

#[test]
fn clip_cleans_and_cuts() {
    assert_eq!(clip("  a\nb\tc  ", 10), "a b c");
    assert_eq!(clip("a\u{202E}b\u{0007}c", 10), "abc");
    assert_eq!(clip("abcdefghij", 10), "abcdefghij");
    assert_eq!(clip("abcdefghijk", 10), "abcdefghi…");
    // Cut on characters, not bytes.
    assert_eq!(clip("ééééé", 3), "éé…");
    // No space left before the ellipsis.
    assert_eq!(clip("abc defgh", 5), "abc…");
}

#[test]
fn ids() {
    assert!(valid_tile_id("sync-2"));
    assert!(!valid_tile_id(""));
    assert!(!valid_tile_id("Sync"));
    assert!(!valid_tile_id("a/b"));
    assert!(!valid_tile_id(&"a".repeat(33)));
    assert!(valid_app_id("org.syncthing.Syncthing"));
    assert!(valid_app_id("com.example.my_app-2"));
    assert!(!valid_app_id(""));
    assert!(!valid_app_id("a/b"));
    assert!(!valid_app_id(":1.42"));
}

#[test]
fn verify_claims() {
    // A Flatpak is its own id, whatever names it owns.
    assert!(verify("org.a.App", Some("org.a.App"), false, None).is_ok());
    assert!(verify("org.b.Other", Some("org.a.App"), true, Some("org.b.Other")).is_err());
    // A host app owns the name, or runs in the app's unit.
    assert!(verify("org.a.App", None, true, None).is_ok());
    assert!(verify("org.a.App", None, false, Some("org.a.App")).is_ok());
    assert!(verify("org.a.App", None, false, Some("org.b.App")).is_err());
    assert!(verify("org.a.App", None, false, None).is_err());
    assert!(verify("bad/id", None, true, None).is_err());
}

#[test]
fn apply_ignores_unknown_keys_and_fails_whole() {
    let mut p = Props::default();
    p.apply(
        Kind::Toggle,
        &dict(&[("label", s("A")), ("future-key", Val::Bool(true))]),
    )
    .unwrap();
    assert_eq!(p.label, "A");
    // A wrong type anywhere: nothing applied.
    let err = p.apply(Kind::Toggle, &dict(&[("label", s("B")), ("on", s("yes"))]));
    assert!(err.is_err());
    assert_eq!(p.label, "A");
    assert!(!p.on);
}

#[test]
fn apply_limits() {
    let mut p = Props::default();
    p.apply(
        Kind::Slider,
        &dict(&[
            ("label", s(&"x".repeat(100))),
            ("level", Val::Num(3.0)),
            ("step", Val::Num(0.0)),
            ("glyph", s("Not A Name")),
            ("icon", s("bad icon")),
            ("items", Val::Dicts(vec![row("a")])),
        ]),
    )
    .unwrap();
    assert_eq!(p.label.chars().count(), LABEL_MAX);
    assert_eq!(p.level, 1.0);
    assert_eq!(p.step, 0.01);
    assert_eq!(p.glyph, "");
    assert_eq!(p.icon, "");
    // A slider has no menu.
    assert!(p.items.is_empty());

    p.apply(Kind::Slider, &dict(&[("level", Val::Num(-0.5))]))
        .unwrap();
    assert_eq!(p.level, -1.0);
    assert!(p
        .apply(Kind::Slider, &dict(&[("level", Val::Num(f64::NAN))]))
        .is_err());

    let mut m = Props::default();
    let many = Val::Dicts((0..13).map(|i| row(&format!("r{i}"))).collect());
    assert!(m.apply(Kind::Menu, &dict(&[("items", many)])).is_err());
    let twice = Val::Dicts(vec![row("a"), row("a")]);
    assert!(m.apply(Kind::Menu, &dict(&[("items", twice)])).is_err());
    let no_id = Val::Dicts(vec![dict(&[("label", s("x"))])]);
    assert!(m.apply(Kind::Menu, &dict(&[("items", no_id)])).is_err());
    m.apply(
        Kind::Menu,
        &dict(&[("items", Val::Dicts(vec![row("a"), row("b")]))]),
    )
    .unwrap();
    assert_eq!(m.items.len(), 2);
}

#[test]
fn progress_is_clamped_and_cleared() {
    let mut p = Props::default();
    assert_eq!(p.progress, -1.0);
    p.apply(Kind::Button, &dict(&[("progress", Val::Num(0.4))]))
        .unwrap();
    assert_eq!(p.progress, 0.4);
    p.apply(Kind::Text, &dict(&[("progress", Val::Num(1.7))]))
        .unwrap();
    assert_eq!(p.progress, 1.0);
    p.apply(Kind::Toggle, &dict(&[("progress", Val::Num(-0.2))]))
        .unwrap();
    assert_eq!(p.progress, -1.0);
    // A wrong type fails the whole change.
    p.apply(Kind::Menu, &dict(&[("progress", Val::Num(0.3))]))
        .unwrap();
    assert!(p
        .apply(
            Kind::Menu,
            &dict(&[("value", s("x")), ("progress", s("half"))])
        )
        .is_err());
    assert!(p
        .apply(Kind::Menu, &dict(&[("progress", Val::Num(f64::INFINITY))]))
        .is_err());
    assert_eq!(p.progress, 0.3);
    assert_eq!(p.value, "");
    // A slider's level is its fill: progress is ignored.
    let mut sl = Props::default();
    sl.apply(Kind::Slider, &dict(&[("progress", Val::Num(0.5))]))
        .unwrap();
    assert_eq!(sl.progress, -1.0);
}

#[test]
fn busy_is_a_bool_and_not_for_sliders() {
    let mut p = Props::default();
    assert!(!p.busy);
    p.apply(Kind::Text, &dict(&[("busy", Val::Bool(true))]))
        .unwrap();
    assert!(p.busy);
    // Independent of progress: the shell shows the band only without one.
    p.apply(Kind::Text, &dict(&[("progress", Val::Num(0.5))]))
        .unwrap();
    assert!(p.busy);
    p.apply(Kind::Button, &dict(&[("busy", Val::Bool(false))]))
        .unwrap();
    assert!(!p.busy);
    // A wrong type fails the whole change.
    assert!(p
        .apply(Kind::Menu, &dict(&[("value", s("x")), ("busy", s("yes"))]))
        .is_err());
    assert!(!p.busy);
    assert_eq!(p.value, "");
    // A slider shows its level: busy is ignored.
    let mut sl = Props::default();
    sl.apply(Kind::Slider, &dict(&[("busy", Val::Bool(true))]))
        .unwrap();
    assert!(!sl.busy);
}

#[tokio::test(start_paused = true)]
async fn busy_is_in_the_part() {
    let r = rig();
    r.allow(KEY, APP);
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    assert_eq!(r.part().await["tiles"][0]["busy"], false);
    r.tiles
        .update(":1.1", "sync", &dict(&[("busy", Val::Bool(true))]))
        .unwrap();
    assert_eq!(r.part().await["tiles"][0]["busy"], true);
}

#[tokio::test(start_paused = true)]
async fn progress_is_in_the_part() {
    let r = rig();
    r.allow(KEY, APP);
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    assert_eq!(r.part().await["tiles"][0]["progress"], -1.0);
    r.tiles
        .update(":1.1", "sync", &dict(&[("progress", Val::Num(0.25))]))
        .unwrap();
    assert_eq!(r.part().await["tiles"][0]["progress"], 0.25);
    r.tiles
        .update(":1.1", "sync", &dict(&[("progress", Val::Num(-1.0))]))
        .unwrap();
    assert_eq!(r.part().await["tiles"][0]["progress"], -1.0);
}

#[test]
fn glyph_paths() {
    let mut p = Props::default();
    p.apply(
        Kind::Button,
        &dict(&[("glyph-path", s("M2 8.5a15 15 0 0 1 20 0z"))]),
    )
    .unwrap();
    assert_eq!(p.glyph_path, "M2 8.5a15 15 0 0 1 20 0z");
    assert!(p
        .apply(Kind::Button, &dict(&[("glyph-path", s("M0 0<script>"))]))
        .is_err());
    assert!(p
        .apply(
            Kind::Button,
            &dict(&[("glyph-path", s(&"M1 1".repeat(300)))])
        )
        .is_err());
}

// Registration and approval.

#[tokio::test]
async fn register_refuses_bad_tiles() {
    let r = rig();
    let bad_id = r.register(":1.1", APP, "Sync", &toggle()).await;
    assert!(matches!(bad_id, Err(Refused::InvalidTile(_))));
    let no_kind = r
        .register(":1.1", APP, "sync", &dict(&[("label", s("x"))]))
        .await;
    assert!(matches!(no_kind, Err(Refused::InvalidTile(_))));
    let odd_kind = r
        .register(":1.1", APP, "sync", &dict(&[("kind", s("wheel"))]))
        .await;
    assert!(matches!(odd_kind, Err(Refused::InvalidTile(_))));
}

#[tokio::test]
async fn a_new_tile_asks_on_the_card() {
    let r = rig();
    let a = r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    assert_eq!(a, Approval::Pending);
    let card = r.card().await;
    let part = r.part().await;
    assert_eq!(part["tiles"], json!([]));
    assert!(part.get("requests").is_none());
    assert_eq!(r.cards().len(), 1);
    assert_eq!(card["kind"], "access");
    assert_eq!(card["appId"], APP);
    assert_eq!(card["body"]["title"], CARD_TITLE);
    assert_eq!(
        card["body"]["subtitle"],
        "Syncthing wants a tile: \u{201c}Sync\u{201d}"
    );
    assert_eq!(card["body"]["body"], "Toggle");
    assert_eq!(card["body"]["grantLabel"], "Allow");
    assert_eq!(card["body"]["denyLabel"], "Deny");
    // A pending tile takes no action.
    let err = r
        .tiles
        .action(KEY, "toggle", &Value::Null)
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::INVALID_PARAMS);

    r.answer(card["id"].as_u64().unwrap(), 0).await;
    until(|| !r.signals.0.lock().unwrap().is_empty()).await;
    assert_eq!(
        *r.grants.answers.lock().unwrap(),
        vec![(KEY.to_owned(), APP.to_owned(), true, "Sync".to_owned())]
    );
    assert_eq!(r.signals.take(), vec![":1.1 sync approval approved"]);
    let part = r.part().await;
    let tile = &part["tiles"][0];
    assert_eq!(tile["key"], KEY);
    assert_eq!(tile["value"], "Up to date");
    assert_eq!(tile["gone"], false);
    r.no_cards().await;
}

#[tokio::test]
async fn deny_and_esc_never_ask_again() {
    let r = rig();
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    let card = r.card().await;
    r.answer(card["id"].as_u64().unwrap(), 1).await;
    until(|| !r.signals.0.lock().unwrap().is_empty()).await;
    assert!(!r.grants.answers.lock().unwrap()[0].2);
    assert_eq!(r.signals.take(), vec![":1.1 sync approval denied"]);
    assert_eq!(r.part().await["tiles"], json!([]));
    // The store keeps the answer: asked about no more.
    r.grants
        .values
        .lock()
        .unwrap()
        .insert((KEY.to_owned(), APP.to_owned()), vec!["no".to_owned()]);
    assert_eq!(
        r.register(":1.1", APP, "sync", &toggle()).await,
        Ok(Approval::Denied)
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
    r.tiles.owner_gone(":1.1");
    assert_eq!(
        r.register(":1.2", APP, "sync", &toggle()).await,
        Ok(Approval::Denied)
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn no_shell_leaves_it_pending() {
    let r = rig();
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    let first = r.card().await["id"].as_u64().unwrap();
    // No shell showed the card: response 2, which is no answer.
    r.dialogs.answer(first, 2, Map::new()).unwrap();
    until(|| r.cardless(KEY)).await;
    assert!(r.grants.answers.lock().unwrap().is_empty());
    assert!(r.signals.take().is_empty());
    assert_eq!(r.part().await["tiles"], json!([]));
    // It asks again at its next Register.
    assert_eq!(
        r.register(":1.1", APP, "sync", &toggle()).await,
        Ok(Approval::Pending)
    );
    let again = r.card().await["id"].as_u64().unwrap();
    assert_ne!(again, first);
}

#[tokio::test]
async fn register_and_update_update_the_one_card() {
    let r = rig();
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    let card = r.shown_card().await;
    let id = card["id"].clone();
    r.tiles
        .update(":1.1", "sync", &dict(&[("label", s("Folders"))]))
        .unwrap();
    let cards = r.cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["id"], id);
    assert_eq!(
        cards[0]["body"]["subtitle"],
        "Syncthing wants a tile: \u{201c}Folders\u{201d}"
    );
    r.tiles
        .update(
            ":1.1",
            "sync",
            &dict(&[("items", Val::Dicts(vec![row("a")]))]),
        )
        .unwrap();
    let cards = r.cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["body"]["body"], "Toggle with a menu");
    // The same tile registered again by its owner: still one card.
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    let cards = r.cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["id"], id);
    assert_eq!(cards[0]["body"]["body"], "Toggle");
    assert_eq!(
        cards[0]["body"]["subtitle"],
        "Syncthing wants a tile: \u{201c}Sync\u{201d}"
    );
    // No label: the id stands for it.
    r.tiles
        .update(":1.1", "sync", &dict(&[("label", s(""))]))
        .unwrap();
    let cards = r.cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(
        cards[0]["body"]["subtitle"],
        "Syncthing wants a tile: \u{201c}sync\u{201d}"
    );
}

#[tokio::test]
async fn an_update_before_the_card_is_listed_still_shows() {
    let r = rig();
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    // No await since the register: the card is not listed yet, so the
    // update cannot push its body; the listing has to.
    r.tiles
        .update(":1.1", "sync", &dict(&[("label", s("Folders"))]))
        .unwrap();
    let card = r.card().await;
    assert_eq!(
        card["body"]["subtitle"],
        "Syncthing wants a tile: \u{201c}Folders\u{201d}"
    );
}

#[tokio::test]
async fn a_register_that_finds_an_answer_withdraws_the_card() {
    let r = rig();
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    r.shown_card().await;
    // The store holds an answer, its Changed not yet seen.
    r.allow(KEY, APP);
    assert_eq!(
        r.register(":1.1", APP, "sync", &toggle()).await,
        Ok(Approval::Approved)
    );
    r.no_cards().await;
}

#[tokio::test]
async fn the_card_goes_with_the_tile() {
    let r = rig();
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    r.shown_card().await;
    r.tiles.owner_gone(":1.1");
    r.no_cards().await;
    assert!(r.grants.answers.lock().unwrap().is_empty());
    assert!(r.signals.take().is_empty());

    r.register(":1.2", APP, "sync", &toggle()).await.unwrap();
    r.shown_card().await;
    r.tiles.remove(":1.2", "sync").unwrap();
    r.no_cards().await;
    assert!(r.grants.answers.lock().unwrap().is_empty());
    assert!(r.signals.take().is_empty());
}

#[tokio::test]
async fn one_card_per_tile_oldest_first() {
    let r = rig();
    r.register(":1.1", "org.b.B", "x", &toggle()).await.unwrap();
    r.register(":1.2", "org.a.A", "x", &toggle()).await.unwrap();
    until(|| r.cards().len() == 2).await;
    let cards = r.cards();
    assert!(cards[0]["id"].as_u64() < cards[1]["id"].as_u64());
    let apps: Vec<&str> = cards.iter().map(|c| c["appId"].as_str().unwrap()).collect();
    assert_eq!(apps, ["org.b.B", "org.a.A"]);
}

#[tokio::test]
async fn a_stored_answer_is_used() {
    let r = rig();
    r.allow(KEY, APP);
    r.grants.values.lock().unwrap().insert(
        ("org.x.X/a".to_owned(), "org.x.X".to_owned()),
        vec!["no".to_owned()],
    );
    let a = r.register(":1.1", APP, "sync", &toggle()).await;
    assert_eq!(a, Ok(Approval::Approved));
    let d = r.register(":1.2", "org.x.X", "a", &toggle()).await;
    assert_eq!(d, Ok(Approval::Denied));
    let part = r.part().await;
    assert_eq!(part["tiles"].as_array().unwrap().len(), 1);
    assert!(part.get("requests").is_none());
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn nix_approves_without_the_store() {
    let r = rig_with(FakeGrants::default(), &[KEY]);
    let a = r.register(":1.1", APP, "sync", &toggle()).await;
    assert_eq!(a, Ok(Approval::Approved));
    assert_eq!(*r.grants.lookups.lock().unwrap(), 0);
    assert_eq!(r.part().await["tiles"][0]["nix"], true);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
    // A change in the store does not touch it.
    r.tiles.store_changed(KEY, None).await;
    assert_eq!(r.part().await["tiles"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn nix_denies_without_the_store() {
    let r = rig_nix(FakeGrants::default(), &[(KEY, false)]);
    let a = r.register(":1.1", APP, "sync", &toggle()).await;
    assert_eq!(a, Ok(Approval::Denied));
    assert_eq!(*r.grants.lookups.lock().unwrap(), 0);
    let part = r.part().await;
    assert_eq!(part["tiles"], json!([]));
    assert!(part.get("requests").is_none());
    // Nothing to ask, and the store saying yes does not change it.
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
    let mut yes = HashMap::new();
    yes.insert(APP.to_owned(), vec!["yes".to_owned()]);
    r.tiles.store_changed(KEY, Some(&yes)).await;
    assert_eq!(r.part().await["tiles"], json!([]));
}

#[tokio::test]
async fn a_broken_store_leaves_tiles_pending() {
    let r = rig_with(
        FakeGrants {
            broken: true,
            ..FakeGrants::default()
        },
        &[],
    );
    let a = r.register(":1.1", APP, "sync", &toggle()).await;
    assert_eq!(a, Ok(Approval::Pending));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
    // Asked again, the store is still down: still no card.
    let again = r.register(":1.1", APP, "sync", &toggle()).await;
    assert_eq!(again, Ok(Approval::Pending));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn revoking_and_forgetting() {
    let r = rig();
    r.allow(KEY, APP);
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    let mut no = HashMap::new();
    no.insert(APP.to_owned(), vec!["no".to_owned()]);
    r.tiles.store_changed(KEY, Some(&no)).await;
    assert_eq!(r.signals.take(), vec![":1.1 sync approval denied"]);
    assert_eq!(r.part().await["tiles"], json!([]));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
    // Forgotten: asked again.
    r.tiles.store_changed(KEY, None).await;
    assert_eq!(r.signals.take(), vec![":1.1 sync approval pending"]);
    r.shown_card().await;
    assert_eq!(r.part().await["tiles"], json!([]));
    // Allowed in Permissions mode meanwhile: the card goes.
    let mut yes = HashMap::new();
    yes.insert(APP.to_owned(), vec!["yes".to_owned()]);
    r.tiles.store_changed(KEY, Some(&yes)).await;
    assert_eq!(r.signals.take(), vec![":1.1 sync approval approved"]);
    r.no_cards().await;
    assert_eq!(r.part().await["tiles"][0]["key"], KEY);
    r.tiles.store_changed(KEY, None).await;
    assert_eq!(r.signals.take(), vec![":1.1 sync approval pending"]);
    // Another app's entry under the same id changes nothing.
    let mut other = HashMap::new();
    other.insert("org.x.X".to_owned(), vec!["yes".to_owned()]);
    r.tiles.store_changed(KEY, Some(&other)).await;
    assert!(r.signals.take().is_empty());
}

#[tokio::test]
async fn one_owner_per_tile() {
    let r = rig();
    r.allow(KEY, APP);
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    let other = r.register(":1.2", APP, "sync", &toggle()).await;
    assert!(matches!(other, Err(Refused::InUse(_))));
    // Its own again: replaced.
    let mut changed = toggle();
    changed.insert("value".into(), s("Syncing"));
    r.register(":1.1", APP, "sync", &changed).await.unwrap();
    assert_eq!(r.part().await["tiles"][0]["value"], "Syncing");
    // Once its app left, a new connection takes it over.
    r.tiles.owner_gone(":1.1");
    assert_eq!(r.part().await["tiles"][0]["gone"], true);
    r.register(":1.3", APP, "sync", &toggle()).await.unwrap();
    let part = r.part().await;
    assert_eq!(part["tiles"][0]["gone"], false);
    r.tiles.action(KEY, "toggle", &Value::Null).await.unwrap();
    assert!(r.signals.take()[0].starts_with(":1.3 sync toggle"));
}

#[tokio::test]
async fn one_id_per_connection() {
    let r = rig();
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    let again = r.register(":1.1", "org.other.App", "sync", &toggle()).await;
    assert!(matches!(again, Err(Refused::InUse(_))));
    // Another connection may use the same id for its own app.
    assert!(r
        .register(":1.2", "org.other.App", "sync", &toggle())
        .await
        .is_ok());
}

#[tokio::test]
async fn pending_tiles_have_their_own_limits() {
    let r = rig();
    // Two waiting per app.
    r.register(":1.1", "org.a.A", "t0", &toggle())
        .await
        .unwrap();
    r.register(":1.1", "org.a.A", "t1", &toggle())
        .await
        .unwrap();
    let third = r.register(":1.1", "org.a.A", "t2", &toggle()).await;
    assert!(matches!(third, Err(Refused::TooMany(_))));
    // Eight waiting in all.
    for i in 1..PENDING_MAX / 2 {
        for t in 0..2 {
            r.register(
                ":1.2",
                &format!("org.p.P{i}"),
                &format!("t{i}{t}"),
                &toggle(),
            )
            .await
            .unwrap();
        }
    }
    let ninth = r.register(":1.3", "org.late.L", "t", &toggle()).await;
    assert!(matches!(ninth, Err(Refused::TooMany(_))));
    // An approved tile still gets in.
    r.allow("org.ok.Ok/t", "org.ok.Ok");
    assert_eq!(
        r.register(":1.4", "org.ok.Ok", "t", &toggle()).await,
        Ok(Approval::Approved)
    );
    // Each waiting tile has its card.
    until(|| r.cards().len() == PENDING_MAX).await;
}

#[tokio::test]
async fn limits_per_app_and_in_all() {
    let r = rig();
    // Approved, so the waiting limits are not what is tested.
    for i in 0..TOTAL_MAX {
        let app = if i < PER_APP_MAX {
            APP.to_owned()
        } else {
            format!("org.app.A{}", i / PER_APP_MAX)
        };
        r.allow(&key(&app, &format!("t{i}")), &app);
    }
    r.allow(&key(APP, "t9"), APP);
    r.allow("org.new.App/t", "org.new.App");
    for i in 0..PER_APP_MAX {
        r.register(":1.1", APP, &format!("t{i}"), &toggle())
            .await
            .unwrap();
    }
    let fifth = r.register(":1.1", APP, "t9", &toggle()).await;
    assert!(matches!(fifth, Err(Refused::TooMany(_))));
    // Re-registering one it has is fine.
    assert!(r.register(":1.1", APP, "t0", &toggle()).await.is_ok());
    for i in PER_APP_MAX..TOTAL_MAX {
        let app = format!("org.app.A{}", i / PER_APP_MAX);
        r.register(":1.2", &app, &format!("t{i}"), &toggle())
            .await
            .unwrap();
    }
    let over = r.register(":1.3", "org.new.App", "t", &toggle()).await;
    assert!(matches!(over, Err(Refused::TooMany(_))));
}

#[tokio::test]
async fn update_and_remove_only_ones_own() {
    let r = rig();
    r.allow(KEY, APP);
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    let theirs = r.tiles.update(":1.2", "sync", &dict(&[("value", s("x"))]));
    assert!(matches!(theirs, Err(Refused::NoSuchTile(_))));
    assert!(matches!(
        r.tiles.remove(":1.2", "sync"),
        Err(Refused::NoSuchTile(_))
    ));
    let kind = r
        .tiles
        .update(":1.1", "sync", &dict(&[("kind", s("button"))]));
    assert!(matches!(kind, Err(Refused::InvalidTile(_))));
    r.tiles
        .update(":1.1", "sync", &dict(&[("detail", s("2 peers"))]))
        .unwrap();
    let part = r.part().await;
    assert_eq!(part["tiles"][0]["detail"], "2 peers");
    assert_eq!(part["tiles"][0]["value"], "Up to date");
    r.tiles.remove(":1.1", "sync").unwrap();
    assert_eq!(r.part().await["tiles"], json!([]));
}

// Actions.

#[tokio::test(start_paused = true)]
async fn a_toggle_waits_for_the_app() {
    let r = rig();
    r.allow(KEY, APP);
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    r.tiles.action(KEY, "toggle", &Value::Null).await.unwrap();
    assert_eq!(r.signals.take(), vec![":1.1 sync toggle Bool(true)"]);
    assert_eq!(r.part().await["tiles"][0]["waiting"], true);
    // The app's answer ends the wait.
    r.tiles
        .update(":1.1", "sync", &dict(&[("on", Val::Bool(true))]))
        .unwrap();
    let part = r.part().await;
    assert_eq!(part["tiles"][0]["waiting"], false);
    assert_eq!(part["tiles"][0]["on"], true);
    // No answer: the wait ends by itself.
    r.tiles.action(KEY, "toggle", &Value::Null).await.unwrap();
    assert_eq!(r.signals.take(), vec![":1.1 sync toggle Bool(false)"]);
    tokio::time::advance(WAIT_MAX + Duration::from_millis(1)).await;
    assert_eq!(r.part().await["tiles"][0]["waiting"], false);
}

#[tokio::test]
async fn actions_fit_the_kind() {
    let r = rig();
    for (id, kind) in [("m", "menu"), ("b", "button"), ("t", "text")] {
        let k = key(APP, id);
        r.allow(&k, APP);
        let mut d = dict(&[("kind", s(kind))]);
        if kind == "menu" {
            d.insert("items".into(), Val::Dicts(vec![row("music")]));
        }
        r.register(":1.1", APP, id, &d).await.unwrap();
    }
    let m = key(APP, "m");
    r.tiles.action(&m, "select", &json!("music")).await.unwrap();
    assert!(r.tiles.action(&m, "select", &json!("other")).await.is_err());
    r.tiles.action(&m, "open", &json!(true)).await.unwrap();
    assert!(r.tiles.action(&m, "toggle", &Value::Null).await.is_err());
    r.tiles
        .action(&key(APP, "b"), "press", &Value::Null)
        .await
        .unwrap();
    assert!(r
        .tiles
        .action(&key(APP, "t"), "press", &Value::Null)
        .await
        .is_err());
    assert_eq!(
        r.signals.take(),
        vec![
            ":1.1 m select Str(\"music\")",
            ":1.1 m open Bool(true)",
            ":1.1 b press Str(\"\")",
        ]
    );
    // A disabled tile takes nothing.
    r.tiles
        .update(":1.1", "b", &dict(&[("enabled", Val::Bool(false))]))
        .unwrap();
    assert!(r
        .tiles
        .action(&key(APP, "b"), "press", &Value::Null)
        .await
        .is_err());
}

#[tokio::test(start_paused = true)]
async fn slider_levels_are_spaced() {
    let r = rig();
    let k = key(APP, "fan");
    r.allow(&k, APP);
    r.register(":1.1", APP, "fan", &dict(&[("kind", s("slider"))]))
        .await
        .unwrap();
    r.tiles.action(&k, "level", &json!(0.2)).await.unwrap();
    r.tiles.action(&k, "level", &json!(0.3)).await.unwrap();
    r.tiles.action(&k, "level", &json!(1.4)).await.unwrap();
    assert_eq!(r.signals.take(), vec![":1.1 fan level Num(0.2)"]);
    tokio::time::advance(LEVEL_GAP).await;
    r.tiles.tick().await;
    // Only the last one held back, clamped.
    assert_eq!(r.signals.take(), vec![":1.1 fan level Num(1.0)"]);
    assert!(r.tiles.action(&k, "level", &json!("x")).await.is_err());
}

// Lifecycle.

#[tokio::test(start_paused = true)]
async fn when_the_app_leaves() {
    let r = rig();
    r.allow(KEY, APP);
    r.register(":1.1", APP, "sync", &toggle()).await.unwrap();
    r.register(":1.1", APP, "other", &toggle()).await.unwrap();
    r.tiles.owner_gone(":1.1");
    let part = r.part().await;
    // The pending one at once; the approved one dimmed.
    assert!(part.get("requests").is_none());
    assert_eq!(part["tiles"][0]["gone"], true);
    assert!(r.tiles.action(KEY, "toggle", &Value::Null).await.is_err());
    tokio::time::advance(GONE_GRACE - Duration::from_millis(1)).await;
    assert_eq!(r.part().await["tiles"].as_array().unwrap().len(), 1);
    tokio::time::advance(Duration::from_millis(2)).await;
    assert_eq!(r.part().await["tiles"], json!([]));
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
    use crate::portal::dialog::Dialogs;
    use crate::state::StateHub;

    async fn register(
        client: &zbus::Connection,
        app: &str,
        id: &str,
        tile: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<String> {
        let reply = client
            .call_method(
                Some(NAME),
                PATH,
                Some(INTERFACE),
                "Register",
                &(app, id, tile),
            )
            .await?;
        reply.body().deserialize()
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
        let tiles = Tiles::new(
            hub.clone(),
            Dialogs::new(hub.clone(), Arc::new(super::NoPlace)),
            [("org.example.App/sync".to_owned(), true)],
        );
        tokio::spawn(tiles.clone().run());
        // Every caller is a host process here, in no unit.
        let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
        let _server = start(
            builder,
            tiles.clone(),
            Arc::new(|_| Caller::default()),
            Arc::new(|id: &str| id.to_owned()),
        )
        .await
        .expect("the name is free");

        let app = connect(&address).await;
        app.request_name("org.example.App").await.unwrap();
        let mut signals = zbus::MessageStream::from(&app);

        // A claim to a name it does not own is refused.
        let mut tile = HashMap::new();
        tile.insert("kind", Value::from("toggle"));
        tile.insert("label", Value::from("Sync"));
        let err = register(&app, "org.other.App", "sync", tile.clone())
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Tiles1.Error.UnknownApp"
        );
        // Its own: approved by Nix.
        let approval = register(&app, "org.example.App", "sync", tile.clone())
            .await
            .unwrap();
        assert_eq!(approval, "approved");
        // A bad tile has its own error.
        let mut bad = tile.clone();
        bad.insert("kind", Value::from("wheel"));
        let err = register(&app, "org.example.App", "x", bad)
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Tiles1.Error.InvalidTile"
        );
        // A message over the limit is refused.
        let mut big = tile.clone();
        big.insert("padding", Value::from("x".repeat(MESSAGE_MAX)));
        let err = register(&app, "org.example.App", "big", big)
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Tiles1.Error.InvalidTile"
        );

        // Another connection cannot take it while the app is there.
        let other = connect(&address).await;
        other.request_name("org.example.Two").await.unwrap();
        let mut other_signals = zbus::MessageStream::from(&other);
        let err = other
            .call_method(
                Some(NAME),
                PATH,
                Some(INTERFACE),
                "Update",
                &("sync", HashMap::from([("value", Value::from("hijacked"))])),
            )
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Tiles1.Error.NoSuchTile"
        );

        app.call_method(
            Some(NAME),
            PATH,
            Some(INTERFACE),
            "Update",
            &(
                "sync",
                HashMap::from([("value", Value::from("Up to date"))]),
            ),
        )
        .await
        .unwrap();
        let part = part_until(&hub, |p| p["tiles"][0]["value"] == "Up to date").await;
        assert_eq!(part["server"], "owned");

        // The user's click reaches the app, and only the app.
        tiles
            .action("org.example.App/sync", "toggle", &serde_json::Value::Null)
            .await
            .unwrap();
        let got = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(Ok(m)) = signals.next().await {
                let h = m.header();
                if h.member().is_some_and(|n| n.as_str() == "Action") {
                    let body = m.body();
                    let (tile, action, value): (String, String, Value) =
                        body.deserialize().unwrap();
                    return (tile, action, bool::try_from(value).unwrap());
                }
            }
            panic!("stream ended");
        })
        .await
        .unwrap();
        assert_eq!(got, ("sync".to_owned(), "toggle".to_owned(), true));
        let leaked = tokio::time::timeout(Duration::from_millis(200), async {
            while let Some(Ok(m)) = other_signals.next().await {
                if m.header().member().is_some_and(|n| n.as_str() == "Action") {
                    return true;
                }
            }
            false
        })
        .await;
        assert!(
            leaked.is_err() || leaked == Ok(false),
            "another app saw the action"
        );

        // The app leaves: the tile stays, dimmed.
        drop(signals);
        drop(app);
        part_until(&hub, |p| p["tiles"][0]["gone"] == true).await;
    }
}
