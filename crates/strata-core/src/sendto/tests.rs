use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value};

use super::*;
use crate::portal::dialog::{BoxFuture as DialogFuture, Placer};

const APP: &str = "org.example.Chat";
const OWNER: &str = ":1.10";
const OTHER: &str = ":1.11";

/// The permission store's table, in memory.
#[derive(Default)]
struct FakeGrants {
    values: Mutex<HashMap<(String, String), Vec<String>>>,
    answers: Mutex<Vec<(String, String, bool, String)>>,
}

impl Grants for FakeGrants {
    fn lookup<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<Option<Vec<String>>>> {
        Box::pin(async move {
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

    fn offered<'a>(
        &'a self,
        owner: &'a str,
        share: &'a str,
        target: &'a str,
        items: &'a [Item],
        token: &'a str,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let items: Vec<String> = items
                .iter()
                .map(|i| format!("{}:{}:{}", i.mime, i.name, i.size))
                .collect();
            self.0.lock().unwrap().push(format!(
                "{owner} offered {share} {target} [{}] {token}",
                items.join(",")
            ));
        })
    }
}

/// Commands1's tokens, recorded, and the apps whose share views it ended.
#[derive(Default)]
struct FakeTokens(
    Mutex<Vec<(String, String, String, String)>>,
    Mutex<Vec<String>>,
);

impl Tokens for FakeTokens {
    fn share_token(
        &self,
        owner: &str,
        app: &str,
        _app_name: &str,
        label: &str,
        share: &str,
    ) -> Result<String, RpcError> {
        self.0.lock().unwrap().push((
            owner.to_owned(),
            app.to_owned(),
            label.to_owned(),
            share.to_owned(),
        ));
        Ok(format!("token-{share}"))
    }

    fn end_shares_of(&self, app: &str) {
        self.1.lock().unwrap().push(app.to_owned());
    }
}

struct NoPlace;

impl Placer for NoPlace {
    fn monitor<'a>(&'a self, _: &'a str) -> DialogFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
}

struct Rig {
    sharing: Arc<Sharing>,
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    grants: Arc<FakeGrants>,
    signals: Arc<FakeSignals>,
    tokens: Arc<FakeTokens>,
    dir: tempfile::TempDir,
}

fn rig_with(nix: &[(&str, bool)]) -> Rig {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
    let sharing = Sharing::new(
        hub.clone(),
        dialogs.clone(),
        nix.iter().map(|(a, b)| ((*a).to_owned(), *b)),
    );
    let grants = Arc::new(FakeGrants::default());
    let signals = Arc::new(FakeSignals::default());
    let tokens = Arc::new(FakeTokens::default());
    sharing.attach(grants.clone(), signals.clone());
    sharing.use_tokens(tokens.clone());
    Rig {
        sharing,
        hub,
        dialogs,
        grants,
        signals,
        tokens,
        dir: tempfile::tempdir().unwrap(),
    }
}

/// An app Nix approved: no card.
fn rig() -> Rig {
    rig_with(&[(APP, true)])
}

fn s(v: &str) -> Val {
    Val::Str(v.to_owned())
}

fn strs(v: &[&str]) -> Val {
    Val::Strs(v.iter().map(|s| (*s).to_owned()).collect())
}

fn dict(pairs: &[(&str, Val)]) -> BTreeMap<String, Val> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn target(id: &str, accepts: &[&str]) -> BTreeMap<String, Val> {
    dict(&[
        ("id", s(id)),
        ("label", s(&format!("Send {id}"))),
        ("accepts", strs(accepts)),
    ])
}

const PNG: &[u8] = b"\x89PNG not really";

impl Rig {
    async fn set(
        &self,
        owner: &str,
        app: &str,
        targets: &[BTreeMap<String, Val>],
    ) -> Result<Approval, Refused> {
        let name = app.rsplit('.').next().unwrap_or(app);
        self.sharing.set(owner, app, name, targets).await
    }

    fn part(&self) -> Value {
        self.sharing.tick();
        self.hub.snapshot().parts.get(PART).cloned().unwrap()
    }

    fn keys(&self) -> Vec<String> {
        self.part()["targets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["key"].as_str().unwrap().to_owned())
            .collect()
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

    fn answer(&self, id: u64, response: u32) {
        self.dialogs.shown(id).unwrap();
        self.dialogs.answer(id, response, Map::new()).unwrap();
    }

    fn png(&self) -> Item {
        let path = self.dir.path().join("Screenshot 1.png");
        std::fs::write(&path, PNG).unwrap();
        Item::file(path, "image/png").unwrap()
    }

    /// The app has `image` target, and the user picked it for a PNG.
    async fn offered(&self) -> Offer {
        self.set(OWNER, APP, &[target("image", &["image/*"])])
            .await
            .unwrap();
        self.sharing
            .offer(APP, "image", vec![self.png()])
            .await
            .unwrap()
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

fn ended(offer: &mut Offer) -> Option<Outcome> {
    offer.ended.try_recv().ok()
}

// Targets.

#[test]
fn a_target_takes_its_keys_and_drops_unknown_ones() {
    let t = parse(&dict(&[
        ("id", s("note-to-self")),
        ("label", s("Note\nto self")),
        ("accepts", strs(&["IMAGE/PNG", "image/png", "text/*"])),
        ("multiple", Val::Bool(true)),
        ("opens", Val::Bool(true)),
        ("hint", s("Signal")),
        ("glyph", s("power")),
        ("icon", s("signal-desktop")),
        ("enabled", Val::Bool(false)),
        ("colour", s("red")),
    ]))
    .unwrap();
    assert_eq!(t.label, "Note to self");
    assert_eq!(t.accepts, ["image/png", "text/*"]);
    assert!(t.multiple && t.opens && !t.enabled);
    assert_eq!(t.glyph, "", "power is not drawn");
    assert_eq!(t.icon, "signal-desktop");
}

#[test]
fn a_bad_target_refuses_the_whole_set() {
    let bad = [
        dict(&[
            ("id", s("Bad Id")),
            ("label", s("x")),
            ("accepts", strs(&["a/b"])),
        ]),
        dict(&[("id", s("a")), ("accepts", strs(&["image/png"]))]),
        dict(&[("id", s("a")), ("label", s("A"))]),
        dict(&[
            ("id", s("a")),
            ("label", s("A")),
            ("accepts", strs(&["*/*"])),
        ]),
        dict(&[
            ("id", s("a")),
            ("label", s("A")),
            ("accepts", strs(&["image"])),
        ]),
        dict(&[
            ("id", s("a")),
            ("label", s("A")),
            ("accepts", s("image/png")),
        ]),
        dict(&[
            ("id", s("a")),
            ("label", s("A")),
            ("accepts", Val::Dicts(Vec::new())),
        ]),
        dict(&[
            ("id", s("a")),
            ("label", s("A")),
            ("accepts", strs(&["image/png"])),
            ("opens", s("yes")),
        ]),
    ];
    for b in bad {
        assert!(
            matches!(
                parse_all(&[target("ok", &["image/png"]), b.clone()]),
                Err(Refused::Invalid(_))
            ),
            "{b:?}"
        );
    }
    let many: Vec<_> = (0..17).map(|i| format!("image/x{i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert!(matches!(
        parse_all(&[target("a", &many)]),
        Err(Refused::Invalid(_))
    ));
    assert!(matches!(
        parse_all(&[target("a", &["image/png"]), target("a", &["image/png"])]),
        Err(Refused::Invalid(_))
    ));
    let nine: Vec<_> = (0..9)
        .map(|i| target(&format!("t{i}"), &["image/png"]))
        .collect();
    assert!(matches!(parse_all(&nine), Err(Refused::TooMany(_))));
}

#[test]
fn types_match_exactly_or_by_their_kind() {
    let a = vec!["image/*".to_owned(), "text/plain".to_owned()];
    assert!(accepts(&a, "image/png"));
    assert!(accepts(&a, "IMAGE/JPEG"));
    assert!(accepts(&a, "text/plain;charset=utf-8"));
    assert!(!accepts(&a, "text/html"));
    assert!(!accepts(&a, "video/mp4"));
    assert!(!accepts(&a, "image"));
    let t = parse(&target("t", &["image/*"])).unwrap();
    assert!(takes(&t, &["image/png"]));
    assert!(!takes(&t, &["image/png", "image/png"]), "not multiple");
    assert!(!takes(&t, &[]));
}

// Approval.

#[tokio::test]
async fn the_first_set_asks_and_only_allowed_targets_are_listed() {
    let r = rig_with(&[]);
    let set = [target("image", &["image/png"])];
    assert_eq!(r.set(OWNER, APP, &set).await, Ok(Approval::Pending));
    assert!(r.keys().is_empty());
    assert!(r.sharing.offer(APP, "image", vec![r.png()]).await.is_err());
    let card = r.card().await;
    assert_eq!(card["kind"], "access");
    assert_eq!(card["appId"], APP);
    assert_eq!(card["body"]["title"], "Let Chat receive what you share?");
    assert!(card["body"]["body"]
        .as_str()
        .unwrap()
        .contains("Send image"));
    // Setting again while it is up asks no second time.
    assert_eq!(r.set(OWNER, APP, &set).await, Ok(Approval::Pending));
    r.answer(card["id"].as_u64().unwrap(), 0);
    until(|| !r.keys().is_empty()).await;
    assert_eq!(r.keys(), [format!("{APP}/image")]);
    assert_eq!(
        *r.grants.answers.lock().unwrap(),
        [(GRANT_ID.to_owned(), APP.to_owned(), true, String::new())]
    );
    assert_eq!(r.signals.take(), [format!("{OWNER} approval approved")]);
}

#[tokio::test]
async fn deny_is_stored_and_the_targets_never_show() {
    let r = rig_with(&[]);
    r.set(OWNER, APP, &[target("image", &["image/png"])])
        .await
        .unwrap();
    let card = r.card().await;
    r.answer(card["id"].as_u64().unwrap(), 1);
    until(|| !r.signals.0.lock().unwrap().is_empty()).await;
    assert_eq!(r.signals.take(), [format!("{OWNER} approval denied")]);
    assert_eq!(
        r.set(OWNER, APP, &[target("image", &["image/png"])]).await,
        Ok(Approval::Denied)
    );
    assert!(r.keys().is_empty());
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn a_stored_answer_and_nix_need_no_card() {
    let r = rig_with(&[("org.example.Nope", false)]);
    r.grants.values.lock().unwrap().insert(
        (GRANT_ID.to_owned(), APP.to_owned()),
        vec!["yes".to_owned()],
    );
    assert_eq!(
        r.set(OWNER, APP, &[target("image", &["image/png"])]).await,
        Ok(Approval::Approved)
    );
    assert_eq!(
        r.set(OTHER, "org.example.Nope", &[target("x", &["image/png"])])
            .await,
        Ok(Approval::Denied)
    );
    assert!(r.cards().is_empty());
    assert_eq!(r.keys(), [format!("{APP}/image")]);
}

#[tokio::test]
async fn a_revoke_hides_the_targets_and_ends_the_shares() {
    let r = rig_with(&[]);
    r.grants.values.lock().unwrap().insert(
        (GRANT_ID.to_owned(), APP.to_owned()),
        vec!["yes".to_owned()],
    );
    let mut offer = r.offered().await;
    let apps = HashMap::from([(APP.to_owned(), vec!["no".to_owned()])]);
    r.sharing.store_changed(GRANT_ID, Some(&apps)).await;
    assert!(r.keys().is_empty());
    assert_eq!(ended(&mut offer), Some(Outcome::Closed));
    // Its views in the palette end too.
    assert_eq!(*r.tokens.1.lock().unwrap(), [APP.to_owned()]);
}

#[tokio::test]
async fn one_app_a_connection_and_one_connection_an_app() {
    let r = rig();
    r.set(OWNER, APP, &[target("a", &["image/png"])])
        .await
        .unwrap();
    assert!(matches!(
        r.set(OTHER, APP, &[target("a", &["image/png"])]).await,
        Err(Refused::InUse(_))
    ));
    assert!(matches!(
        r.set(OWNER, "org.example.Else", &[target("a", &["image/png"])])
            .await,
        Err(Refused::InUse(_))
    ));
}

#[tokio::test]
async fn targets_go_with_an_empty_set_or_their_connection() {
    let r = rig();
    r.set(OWNER, APP, &[target("a", &["image/png"])])
        .await
        .unwrap();
    r.set(OWNER, APP, &[]).await.unwrap();
    assert!(r.keys().is_empty());
    // Free again for another connection.
    let mut offer = {
        r.set(OTHER, APP, &[target("image", &["image/*"])])
            .await
            .unwrap();
        r.sharing.offer(APP, "image", vec![r.png()]).await.unwrap()
    };
    r.sharing.owner_gone(OTHER);
    assert!(r.keys().is_empty());
    assert_eq!(ended(&mut offer), Some(Outcome::Closed));
}

#[tokio::test]
async fn the_part_lists_what_the_palette_draws() {
    let r = rig();
    r.set(
        OWNER,
        APP,
        &[dict(&[
            ("id", s("chat")),
            ("label", s("Send to a chat")),
            ("accepts", strs(&["image/*"])),
            ("opens", Val::Bool(true)),
        ])],
    )
    .await
    .unwrap();
    let t = &r.part()["targets"][0];
    assert_eq!(t["app"], APP);
    assert_eq!(t["appName"], "Chat");
    assert_eq!(t["label"], "Send to a chat");
    assert_eq!(t["accepts"], serde_json::json!(["image/*"]));
    assert_eq!(t["opens"], true);
    assert_eq!(t["enabled"], true);
    assert_eq!(
        r.sharing.available(APP, "chat", &["image/png"]),
        Some(Available {
            app_name: "Chat".to_owned(),
            label: "Send to a chat".to_owned(),
            opens: true
        })
    );
    assert_eq!(r.sharing.available(APP, "chat", &["video/mp4"]), None);
}

// Offering.

#[tokio::test]
async fn an_offer_describes_the_items_and_take_hands_a_read_only_fd() {
    let r = rig();
    let mut offer = r.offered().await;
    assert!(!offer.opens);
    assert_eq!(
        r.signals.take(),
        [format!(
            "{OWNER} offered {} image [image/png:Screenshot 1.png:{}] ",
            offer.share,
            PNG.len()
        )]
    );
    // Another connection cannot take it, and does not spend it.
    assert!(matches!(
        r.sharing.take(OTHER, &offer.share).await,
        Err(Refused::Expired(_))
    ));
    let handed = r.sharing.take(OWNER, &offer.share).await.unwrap();
    assert_eq!(handed.len(), 1);
    let mut file = std::fs::File::from(handed.into_iter().next().unwrap().1);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, PNG);
    assert!(file.write_all(b"x").is_err(), "the fd is read-only");
    assert!(matches!(
        r.sharing.take(OWNER, &offer.share).await,
        Err(Refused::Expired(_))
    ));
    assert_eq!(ended(&mut offer), None);
    r.sharing.done(OWNER, &offer.share, "sent", "").unwrap();
    assert_eq!(ended(&mut offer), Some(Outcome::Sent));
    assert!(matches!(
        r.sharing.done(OWNER, &offer.share, "sent", ""),
        Err(Refused::Expired(_))
    ));
}

#[tokio::test]
async fn text_is_a_sealed_memfd() {
    let item = Item::text("héllo".to_owned(), "note.txt");
    assert_eq!(item.mime, TEXT_MIME);
    assert_eq!(item.size, "héllo".len() as u64);
    let mut file = std::fs::File::from(item.open().unwrap());
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    assert_eq!(text, "héllo");
    file.rewind().unwrap();
    assert!(file.write_all(b"x").is_err(), "sealed against writes");
    assert!(file.set_len(0).is_err(), "sealed against shrinking");
}

#[tokio::test]
async fn done_says_how_it_went() {
    for (outcome, message, want) in [
        ("cancelled", "", Outcome::Cancelled),
        (
            "failed",
            "Not signed in\nanymore",
            Outcome::Failed("Not signed in anymore".into()),
        ),
    ] {
        let r = rig();
        let mut offer = r.offered().await;
        r.sharing
            .done(OWNER, &offer.share, outcome, message)
            .unwrap();
        assert_eq!(ended(&mut offer), Some(want));
    }
    let r = rig();
    let mut offer = r.offered().await;
    assert!(matches!(
        r.sharing.done(OWNER, &offer.share, "maybe", ""),
        Err(Refused::Invalid(_))
    ));
    assert!(matches!(
        r.sharing.done(OTHER, &offer.share, "sent", ""),
        Err(Refused::Expired(_))
    ));
    assert_eq!(ended(&mut offer), None);
}

#[tokio::test]
async fn a_target_that_does_not_take_it_or_is_off_is_refused() {
    let r = rig();
    r.set(
        OWNER,
        APP,
        &[
            target("video", &["video/*"]),
            dict(&[
                ("id", s("off")),
                ("label", s("Off")),
                ("accepts", strs(&["image/*"])),
                ("enabled", Val::Bool(false)),
            ]),
        ],
    )
    .await
    .unwrap();
    for t in ["video", "off", "missing"] {
        assert!(r.sharing.offer(APP, t, vec![r.png()]).await.is_err(), "{t}");
    }
    assert!(r.signals.take().is_empty());
}

#[tokio::test]
async fn an_app_has_at_most_four_shares_out() {
    let r = rig();
    r.set(OWNER, APP, &[target("image", &["image/*"])])
        .await
        .unwrap();
    let mut out = Vec::new();
    for _ in 0..SHARES_PER_APP {
        out.push(r.sharing.offer(APP, "image", vec![r.png()]).await.unwrap());
    }
    let busy = r
        .sharing
        .offer(APP, "image", vec![r.png()])
        .await
        .unwrap_err();
    assert_eq!(busy.message, "Chat is busy");
}

#[tokio::test]
async fn a_target_that_opens_gets_a_commands_token() {
    let r = rig();
    r.set(
        OWNER,
        APP,
        &[dict(&[
            ("id", s("session")),
            ("label", s("Send to a session")),
            ("accepts", strs(&["image/*"])),
            ("opens", Val::Bool(true)),
        ])],
    )
    .await
    .unwrap();
    let offer = r
        .sharing
        .offer(APP, "session", vec![r.png()])
        .await
        .unwrap();
    assert!(offer.opens);
    assert_eq!(
        *r.tokens.0.lock().unwrap(),
        [(
            OWNER.to_owned(),
            APP.to_owned(),
            "Send to a session".to_owned(),
            offer.share.clone()
        )]
    );
    assert!(r.signals.take()[0].ends_with(&format!(" token-{}", offer.share)));
}

// Endings, on a paused clock.

#[tokio::test(start_paused = true)]
async fn no_take_in_time_is_no_answer() {
    let r = rig();
    let mut offer = r.offered().await;
    tokio::time::advance(TAKE_TTL - Duration::from_millis(1)).await;
    r.sharing.tick();
    assert_eq!(ended(&mut offer), None);
    tokio::time::advance(Duration::from_millis(1)).await;
    assert!(matches!(
        r.sharing.take(OWNER, &offer.share).await,
        Err(Refused::Expired(_))
    ));
    assert_eq!(ended(&mut offer), Some(Outcome::NoAnswer));
}

#[tokio::test(start_paused = true)]
async fn taken_and_never_done_counts_as_sent() {
    let r = rig();
    let mut offer = r.offered().await;
    r.sharing.take(OWNER, &offer.share).await.unwrap();
    tokio::time::advance(DONE_TTL - Duration::from_millis(1)).await;
    r.sharing.tick();
    assert_eq!(ended(&mut offer), None);
    tokio::time::advance(Duration::from_millis(1)).await;
    r.sharing.tick();
    assert_eq!(ended(&mut offer), Some(Outcome::Sent));
}

#[tokio::test(start_paused = true)]
async fn a_view_waits_for_the_users_pick_before_the_clock_runs() {
    let r = rig();
    r.set(
        OWNER,
        APP,
        &[dict(&[
            ("id", s("session")),
            ("label", s("Send to a session")),
            ("accepts", strs(&["image/*"])),
            ("opens", Val::Bool(true)),
        ])],
    )
    .await
    .unwrap();
    let mut offer = r
        .sharing
        .offer(APP, "session", vec![r.png()])
        .await
        .unwrap();
    r.sharing.take(OWNER, &offer.share).await.unwrap();
    // The user takes their time in the app's view.
    tokio::time::advance(DONE_TTL * 2).await;
    r.sharing.tick();
    assert_eq!(ended(&mut offer), None);
    r.sharing.view_ended(&offer.share, ShareEnd::Picked);
    tokio::time::advance(DONE_TTL).await;
    r.sharing.tick();
    assert_eq!(ended(&mut offer), Some(Outcome::Sent));
}

#[tokio::test]
async fn a_view_left_before_a_pick_cancels_and_no_view_is_no_answer() {
    let r = rig();
    let mut offer = r.offered().await;
    r.sharing.view_ended(&offer.share, ShareEnd::Dismissed);
    assert_eq!(ended(&mut offer), Some(Outcome::Cancelled));
    let mut offer = r.sharing.offer(APP, "image", vec![r.png()]).await.unwrap();
    r.sharing.view_ended(&offer.share, ShareEnd::NoView);
    assert_eq!(ended(&mut offer), Some(Outcome::NoAnswer));
    // A share already over is not ended twice.
    r.sharing.view_ended(&offer.share, ShareEnd::Dismissed);
}

// Over a private bus (skipped without dbus-daemon).

mod bus {
    use std::collections::HashMap;
    use std::io::Read;
    use std::sync::Arc;
    use std::time::Duration;

    use futures_util::StreamExt;
    use zbus::zvariant::{OwnedValue, Value};

    use super::super::dbus::start;
    use super::super::*;
    use super::NoPlace;
    use crate::extapp::Caller;
    use crate::notifications::tests::{connect, private_bus};

    fn error_name(err: zbus::Error) -> String {
        match err {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            other => format!("{other:?}"),
        }
    }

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
        .expect("the signal came")
    }

    #[tokio::test]
    async fn the_service_end_to_end() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let hub = Arc::new(StateHub::new());
        let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
        let sharing = Sharing::new(
            hub.clone(),
            dialogs,
            [("org.example.Chat".to_owned(), true)],
        );
        let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
        let _server = start(
            builder,
            sharing.clone(),
            Arc::new(|_| Caller::default()),
            Arc::new(|id: &str| id.rsplit('.').next().unwrap_or(id).to_owned()),
        )
        .await
        .expect("the name is free");

        let app = connect(&address).await;
        app.request_name("org.example.Chat").await.unwrap();
        let mut signals = zbus::MessageStream::from(&app);
        let target = HashMap::from([
            ("id", Value::from("image")),
            ("label", Value::from("Send to a chat")),
            ("accepts", Value::from(vec!["image/*"])),
        ]);

        // A claim to a name it does not own is refused.
        let err = app
            .call_method(
                Some(NAME),
                PATH,
                Some(INTERFACE),
                "SetTargets",
                &("org.other.Chat", vec![target.clone()]),
            )
            .await
            .unwrap_err();
        assert_eq!(
            error_name(err),
            "art.calebstew.Strata.Share1.Error.UnknownApp"
        );
        let reply = app
            .call_method(
                Some(NAME),
                PATH,
                Some(INTERFACE),
                "SetTargets",
                &("org.example.Chat", vec![target]),
            )
            .await
            .unwrap();
        let approval: String = reply.body().deserialize().unwrap();
        assert_eq!(approval, "approved");

        // The user picks it for a file.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Screenshot.png");
        std::fs::write(&path, b"png bytes").unwrap();
        let item = Item::file(path, "image/png").unwrap();
        let mut offer = sharing
            .offer("org.example.Chat", "image", vec![item])
            .await
            .unwrap();
        let m = next_signal(&mut signals, "Offered").await;
        let (share, target, items, token): (
            String,
            String,
            Vec<HashMap<String, OwnedValue>>,
            String,
        ) = m.body().deserialize().unwrap();
        assert_eq!(share, offer.share);
        assert_eq!(target, "image");
        assert_eq!(token, "");
        assert_eq!(items.len(), 1);
        assert!(!items[0].contains_key("fd"), "no fd in the signal");
        assert_eq!(
            String::try_from(items[0]["mime"].try_clone().unwrap()).unwrap(),
            "image/png"
        );

        // Take hands the file over as a descriptor.
        let reply = app
            .call_method(Some(NAME), PATH, Some(INTERFACE), "Take", &(share.clone(),))
            .await
            .unwrap();
        let body = reply.body();
        let items: Vec<HashMap<String, OwnedValue>> = body.deserialize().unwrap();
        let Value::Fd(fd) = &*items[0]["fd"] else {
            panic!("no fd: {:?}", items[0]);
        };
        let fd = zbus::zvariant::OwnedFd::from(fd.try_clone().unwrap());
        let mut file = std::fs::File::from(std::os::fd::OwnedFd::from(fd));
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"png bytes");
        let err = app
            .call_method(Some(NAME), PATH, Some(INTERFACE), "Take", &(share.clone(),))
            .await
            .unwrap_err();
        assert_eq!(error_name(err), "art.calebstew.Strata.Share1.Error.Expired");

        app.call_method(
            Some(NAME),
            PATH,
            Some(INTERFACE),
            "Done",
            &(share.clone(), "sent", ""),
        )
        .await
        .unwrap();
        assert_eq!(offer.ended.try_recv(), Ok(Outcome::Sent));

        // The app leaves: its targets go.
        drop(signals);
        drop(app);
        for _ in 0..200 {
            sharing.tick();
            if hub.snapshot().parts[PART]["targets"] == serde_json::json!([]) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the targets stayed");
    }
}
