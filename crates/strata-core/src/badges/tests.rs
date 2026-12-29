use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Map, Value};

use super::*;
use crate::extapp::BoxFuture;
use crate::portal::dialog::{BoxFuture as DialogFuture, Dialogs, Placer};
use crate::state::StateHub;

/// The permission store's table, in memory.
#[derive(Default)]
struct FakeGrants {
    values: Mutex<HashMap<(String, String), Vec<String>>>,
    answers: Mutex<Vec<(String, String, bool, String)>>,
    lookups: Mutex<usize>,
    broken: AtomicBool,
}

impl Grants for FakeGrants {
    fn lookup<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<Option<Vec<String>>>> {
        Box::pin(async move {
            *self.lookups.lock().unwrap() += 1;
            if self.broken.load(Ordering::SeqCst) {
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

struct NoPlace;

impl Placer for NoPlace {
    fn monitor<'a>(&'a self, _: &'a str) -> DialogFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
}

struct Rig {
    badges: Arc<Badges>,
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    grants: Arc<FakeGrants>,
}

fn rig_nix(grants: FakeGrants, nix: &[(&str, bool)]) -> Rig {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
    let badges = Badges::new(
        hub.clone(),
        dialogs.clone(),
        nix.iter().map(|(a, b)| ((*a).to_owned(), *b)),
    );
    let grants = Arc::new(grants);
    badges.attach(grants.clone());
    Rig {
        badges,
        hub,
        dialogs,
        grants,
    }
}

fn rig() -> Rig {
    rig_nix(FakeGrants::default(), &[])
}

fn props(pairs: &[(&str, Val)]) -> BTreeMap<String, Val> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn count(n: f64) -> BTreeMap<String, Val> {
    props(&[("count", Val::Num(n)), ("count-visible", Val::Bool(true))])
}

fn urgent(on: bool) -> BTreeMap<String, Val> {
    props(&[("urgent", Val::Bool(on))])
}

impl Rig {
    async fn update(&self, owner: &str, app: &str, p: &BTreeMap<String, Val>) {
        let name = app.rsplit('.').next().unwrap_or(app).to_owned();
        self.badges.update(owner, app, move || name, p).await;
    }

    fn part(&self) -> Value {
        self.badges.tick();
        self.hub.snapshot().parts[PART].clone()
    }

    fn shown(&self) -> Vec<Value> {
        self.part()["badges"]
            .as_array()
            .cloned()
            .unwrap_or_default()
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

    fn allow(&self, app: &str, value: &str) {
        self.grants.values.lock().unwrap().insert(
            (URGENT_ID.to_owned(), app.to_owned()),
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

#[test]
fn the_uri_names_a_desktop_id() {
    assert_eq!(
        app_of_uri("application://org.telegram.desktop.desktop").as_deref(),
        Some("org.telegram.desktop")
    );
    assert_eq!(
        app_of_uri("application://signal-desktop.desktop").as_deref(),
        Some("signal-desktop")
    );
    // Without the suffix, as some apps send it.
    assert_eq!(
        app_of_uri("application://firefox").as_deref(),
        Some("firefox")
    );
    for bad in [
        "",
        "firefox.desktop",
        "file:///usr/share/applications/firefox.desktop",
        "application://",
        "application://.desktop",
        "application://a/b.desktop",
        "application://a b.desktop",
    ] {
        assert_eq!(app_of_uri(bad), None, "{bad:?}");
    }
}

#[test]
fn updates_merge() {
    let mut f = Fields::default();
    assert!(!f.active());
    assert!(f.apply(&count(3.0)));
    assert_eq!(f.shown_count(), Some(3));
    // Only what changed: the count stays.
    assert!(f.apply(&props(&[
        ("progress", Val::Num(0.5)),
        ("progress-visible", Val::Bool(true)),
    ])));
    assert_eq!(f.shown_count(), Some(3));
    assert_eq!(f.shown_progress(), Some(0.5));
    // The same again changes nothing.
    assert!(!f.apply(&props(&[("progress", Val::Num(0.5))])));
    // Hidden, the value kept.
    f.apply(&props(&[("count-visible", Val::Bool(false))]));
    assert_eq!(f.shown_count(), None);
    assert_eq!(f.count, 3);
    // Qt sends only count-visible=false at 0; a visible 0 shows nothing.
    f.apply(&count(0.0));
    assert_eq!(f.shown_count(), None);
}

#[test]
fn bad_values_are_skipped_not_the_update() {
    let mut f = Fields::default();
    f.apply(&props(&[
        ("count", Val::Str("3".into())),
        ("count-visible", Val::Bool(true)),
        ("progress", Val::Num(f64::NAN)),
        ("progress-visible", Val::Num(1.0)),
        ("urgent", Val::Bool(true)),
        ("quicklist", Val::Str("/menu".into())),
        ("updating", Val::Bool(true)),
    ]));
    assert_eq!(f.count, 0);
    assert!(f.count_visible);
    assert_eq!(f.progress, 0.0);
    assert!(!f.progress_visible);
    assert!(f.urgent);
    // Counts are clamped and rounded; progress clamped.
    f.apply(&count(1e12));
    assert_eq!(f.count, COUNT_MAX);
    f.apply(&count(-4.0));
    assert_eq!(f.count, 0);
    f.apply(&count(2.6));
    assert_eq!(f.count, 3);
    f.apply(&props(&[("progress", Val::Num(7.0))]));
    assert_eq!(f.progress, 1.0);
}

#[test]
fn integer_types_all_count() {
    use zbus::zvariant::{OwnedValue, Value as V};
    for v in [
        V::from(5i64),
        V::from(5i32),
        V::from(5u32),
        V::from(5u64),
        V::from(5i16),
    ] {
        let mut map = HashMap::new();
        map.insert("count".to_owned(), OwnedValue::try_from(v).unwrap());
        map.insert(
            "count-visible".to_owned(),
            OwnedValue::try_from(V::from(true)).unwrap(),
        );
        let mut f = Fields::default();
        f.apply(&crate::extapp::vals(&map));
        assert_eq!(f.shown_count(), Some(5));
    }
}

#[tokio::test]
async fn shown_badges_and_their_order() {
    let r = rig_nix(FakeGrants::default(), &[("org.example.Chat", true)]);
    assert_eq!(r.part(), json!({"server": "starting", "badges": []}));
    r.update(":1.1", "org.example.Mail", &count(12.0)).await;
    tokio::time::sleep(Duration::from_millis(2)).await;
    r.update(":1.2", "org.example.Chat", &count(3.0)).await;
    // Nothing visible: kept, not shown.
    r.update(
        ":1.3",
        "org.example.Quiet",
        &props(&[("count", Val::Num(4.0))]),
    )
    .await;
    let shown = r.shown();
    let apps: Vec<&str> = shown.iter().map(|b| b["app"].as_str().unwrap()).collect();
    assert_eq!(apps, ["org.example.Mail", "org.example.Chat"]);
    assert_eq!(shown[0]["name"], "Mail");
    assert_eq!(shown[0]["count"], 12);
    assert_eq!(shown[0]["progress"], Value::Null);
    assert_eq!(shown[0]["pulse"], false);

    // Urgent and approved in Nix: it pulses, and comes first.
    r.update(":1.2", "org.example.Chat", &urgent(true)).await;
    let shown = r.shown();
    assert_eq!(shown[0]["app"], "org.example.Chat");
    assert_eq!(shown[0]["pulse"], true);
    assert_eq!(shown[0]["urgentApproval"], "approved");
    assert!(shown[0]["urgentSince"].is_u64());
    // Nix answers: the store is never asked, and no card.
    assert_eq!(*r.grants.lookups.lock().unwrap(), 0);
    assert!(r.cards().is_empty());

    let list = r.badges.list();
    let quiet = list["badges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["app"] == "org.example.Quiet")
        .unwrap();
    assert_eq!(quiet["active"], false);
    assert_eq!(quiet["owner"], ":1.3");
    assert_eq!(quiet["fields"]["count"], 4);
}

#[tokio::test]
async fn a_connection_leaving_clears_its_badges() {
    let r = rig();
    r.update(":1.1", "org.example.Chat", &count(3.0)).await;
    r.update(":1.1", "org.example.WebApp", &count(1.0)).await;
    r.update(":1.2", "org.example.Mail", &count(2.0)).await;
    r.badges.owner_gone(":1.1");
    let shown = r.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0]["app"], "org.example.Mail");
    // An update read after the exit does not bring it back.
    r.update(":1.1", "org.example.Chat", &count(4.0)).await;
    assert_eq!(r.shown().len(), 1);
    r.badges.mark_verified(":1.1", "org.example.Chat");
    assert!(!r.badges.verified(":1.1", "org.example.Chat"));
}

#[tokio::test]
async fn the_last_writer_owns_the_badge() {
    let r = rig();
    r.update(":1.1", "org.example.Chat", &count(3.0)).await;
    r.update(":1.2", "org.example.Chat", &count(5.0)).await;
    r.badges.owner_gone(":1.1");
    assert_eq!(r.shown()[0]["count"], 5);
    r.badges.owner_gone(":1.2");
    assert!(r.shown().is_empty());
}

#[tokio::test]
async fn at_most_apps_max() {
    let r = rig();
    for i in 0..APPS_MAX {
        r.update(":1.1", &format!("org.example.A{i}"), &count(1.0))
            .await;
    }
    r.update(":1.1", "org.example.Over", &count(1.0)).await;
    assert_eq!(r.shown().len(), APPS_MAX);
    let list = r.badges.list();
    assert_eq!(list["refused"][0]["claim"], "org.example.Over");
    // Said once, not at every update.
    r.update(":1.1", "org.example.Over", &count(2.0)).await;
    assert_eq!(r.badges.list()["refused"].as_array().unwrap().len(), 1);
    // An app already there still updates.
    r.update(":1.1", "org.example.A0", &count(9.0)).await;
    assert!(r.shown().iter().any(|b| b["count"] == 9));
}

#[tokio::test]
async fn a_badge_that_shows_nothing_makes_room() {
    let r = rig();
    for i in 0..APPS_MAX {
        r.update(":1.1", &format!("org.example.A{i}"), &count(1.0))
            .await;
    }
    // One stops showing: a new app takes its place.
    r.update(":1.1", "org.example.A3", &count(0.0)).await;
    r.update(":1.1", "org.example.New", &count(1.0)).await;
    assert!(r.shown().iter().any(|b| b["app"] == "org.example.New"));
    assert!(r.badges.list()["refused"].as_array().unwrap().is_empty());
    assert_eq!(
        r.badges.list()["badges"].as_array().unwrap().len(),
        APPS_MAX
    );
}

#[tokio::test]
async fn refusals_are_listed_and_held_off() {
    let r = rig();
    for i in 0..REFUSED_MAX + 3 {
        r.badges
            .refuse(&format!("org.example.R{i}"), ":1.9", "not yours");
    }
    let list = r.badges.list();
    let refused = list["refused"].as_array().unwrap();
    assert_eq!(refused.len(), REFUSED_MAX);
    // Newest first.
    assert_eq!(
        refused[0]["claim"],
        format!("org.example.R{}", REFUSED_MAX + 2)
    );
    assert_eq!(refused[0]["reason"], "not yours");
    assert!(r.badges.recently_refused(":1.9", "org.example.R0"));
    assert!(!r.badges.recently_refused(":1.8", "org.example.R0"));
}

#[tokio::test]
async fn urgent_asks_once_and_allow_pulses() {
    let r = rig();
    r.update(":1.1", "org.example.Chat", &count(3.0)).await;
    // Count never asks.
    assert!(r.cards().is_empty());
    assert_eq!(*r.grants.lookups.lock().unwrap(), 0);

    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    let card = r.card().await;
    assert_eq!(card["appId"], "org.example.Chat");
    assert_eq!(card["kind"], "access");
    assert_eq!(card["body"]["title"], "Let Chat ask for your attention?");
    // Shown unpulsed meanwhile.
    let shown = r.shown();
    assert_eq!(shown[0]["urgent"], true);
    assert_eq!(shown[0]["pulse"], false);
    assert_eq!(shown[0]["urgentApproval"], "pending");
    // Another urgent update neither looks up nor asks again.
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    assert_eq!(*r.grants.lookups.lock().unwrap(), 1);
    assert_eq!(r.cards().len(), 1);

    r.answer(card["id"].as_u64().unwrap(), 0);
    until(|| !r.grants.answers.lock().unwrap().is_empty()).await;
    assert_eq!(
        r.grants.answers.lock().unwrap()[0],
        (
            URGENT_ID.to_owned(),
            "org.example.Chat".to_owned(),
            true,
            // No label: the id is every app's.
            String::new()
        )
    );
    until(|| r.shown()[0]["pulse"] == true).await;
    r.no_cards().await;

    // Urgent off: still shown for its count, not pulsing.
    r.update(":1.1", "org.example.Chat", &urgent(false)).await;
    let shown = r.shown();
    assert_eq!(shown[0]["pulse"], false);
    assert_eq!(shown[0]["urgentSince"], Value::Null);
}

#[tokio::test]
async fn answering_one_app_leaves_the_others() {
    let r = rig();
    r.allow("org.example.Mail", "yes");
    r.update(":1.2", "org.example.Mail", &urgent(true)).await;
    assert_eq!(r.shown()[0]["pulse"], true);
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    let card = r.card().await;
    assert_eq!(card["appId"], "org.example.Chat");
    r.answer(card["id"].as_u64().unwrap(), 1);
    until(|| r.badges.lock().cards.is_empty()).await;
    let shown = r.shown();
    let mail = shown
        .iter()
        .find(|b| b["app"] == "org.example.Mail")
        .unwrap();
    let chat = shown
        .iter()
        .find(|b| b["app"] == "org.example.Chat")
        .unwrap();
    assert_eq!(mail["urgentApproval"], "approved");
    assert_eq!(mail["pulse"], true);
    assert_eq!(chat["urgentApproval"], "denied");
    // And Mail is not asked.
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn deny_is_kept_and_never_asks_again() {
    let r = rig();
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    let card = r.card().await;
    r.answer(card["id"].as_u64().unwrap(), 1);
    until(|| !r.grants.answers.lock().unwrap().is_empty()).await;
    assert!(!r.grants.answers.lock().unwrap()[0].2);
    r.no_cards().await;
    r.update(":1.1", "org.example.Chat", &urgent(false)).await;
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
    let shown = r.shown();
    assert_eq!(shown[0]["urgentApproval"], "denied");
    assert_eq!(shown[0]["pulse"], false);
}

#[tokio::test]
async fn a_stored_answer_needs_no_card() {
    let r = rig();
    r.allow("org.example.Chat", "yes");
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    assert_eq!(r.shown()[0]["pulse"], true);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
}

#[tokio::test]
async fn the_store_changing_stops_or_restarts_the_pulse() {
    let r = rig();
    r.allow("org.example.Chat", "yes");
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    assert_eq!(r.shown()[0]["pulse"], true);
    // Revoked in the palette.
    let mut apps = HashMap::new();
    apps.insert("org.example.Chat".to_owned(), vec!["no".to_owned()]);
    r.badges.store_changed(URGENT_ID, Some(&apps));
    assert_eq!(r.shown()[0]["pulse"], false);
    // Another id of the table is not ours.
    r.badges.store_changed("other", None);
    assert_eq!(r.shown()[0]["urgentApproval"], "denied");
    // Forgotten: asks again, as it is urgent.
    r.badges.store_changed(URGENT_ID, None);
    let card = r.card().await;
    assert_eq!(card["appId"], "org.example.Chat");
    // Approved elsewhere meanwhile: the card goes.
    let mut apps = HashMap::new();
    apps.insert("org.example.Chat".to_owned(), vec!["yes".to_owned()]);
    r.badges.store_changed(URGENT_ID, Some(&apps));
    r.no_cards().await;
    assert_eq!(r.shown()[0]["pulse"], true);
}

#[tokio::test]
async fn nix_denies_without_a_card() {
    let r = rig_nix(FakeGrants::default(), &[("org.example.Chat", false)]);
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
    assert_eq!(r.shown()[0]["urgentApproval"], "denied");
    // A store change does not override Nix.
    let mut apps = HashMap::new();
    apps.insert("org.example.Chat".to_owned(), vec!["yes".to_owned()]);
    r.badges.store_changed(URGENT_ID, Some(&apps));
    assert_eq!(r.shown()[0]["pulse"], false);
}

#[tokio::test]
async fn a_store_that_does_not_answer_shows_no_card() {
    let r = rig_nix(
        FakeGrants {
            broken: AtomicBool::new(true),
            ..FakeGrants::default()
        },
        &[],
    );
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(r.cards().is_empty());
    assert_eq!(r.shown()[0]["pulse"], false);
    // Not kept as an answer: once the store is back, the next urgent update
    // looks again and asks.
    r.grants.broken.store(false, Ordering::SeqCst);
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    assert_eq!(r.card().await["appId"], "org.example.Chat");
    assert_eq!(*r.grants.lookups.lock().unwrap(), 2);
}

#[tokio::test]
async fn the_app_leaving_takes_its_card() {
    let r = rig();
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    r.card().await;
    r.badges.owner_gone(":1.1");
    r.no_cards().await;
    assert!(r.grants.answers.lock().unwrap().is_empty());
}

#[tokio::test]
async fn no_answer_is_not_a_deny() {
    let r = rig();
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    let card = r.card().await;
    r.answer(card["id"].as_u64().unwrap(), 2);
    r.no_cards().await;
    until(|| r.badges.lock().cards.is_empty()).await;
    assert!(r.grants.answers.lock().unwrap().is_empty());
    // The next urgent update asks again.
    r.update(":1.1", "org.example.Chat", &urgent(true)).await;
    r.card().await;
}

// A browser's web apps (#564).

mod web {
    use std::path::{Path, PathBuf};

    use super::super::webapp::{check, program, Program};
    use crate::desktop::{find_in, Entry};
    use crate::extapp::Caller;

    const APP: &str = "chrome-abcdefghijklmnop-Default";

    /// A data directory holding `id`'s entry with `exec`.
    fn dir(entries: &[(&str, &str)]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let apps = d.path().join("applications");
        std::fs::create_dir_all(&apps).unwrap();
        for (id, exec) in entries {
            std::fs::write(
                apps.join(format!("{id}.desktop")),
                format!("[Desktop Entry]\nType=Application\nName=Mail\nExec={exec}\n"),
            )
            .unwrap();
        }
        d
    }

    fn entry(d: &tempfile::TempDir, id: &str) -> Option<Entry> {
        find_in(&[d.path().to_path_buf()], id)
    }

    fn host(unit: &str) -> Caller {
        Caller {
            flatpak: None,
            unit: Some(unit.into()),
            ..Default::default()
        }
    }

    fn exe(p: &str) -> PathBuf {
        PathBuf::from(p)
    }

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|&i| i.to_owned()).collect()
    }

    #[test]
    fn the_browsers_web_app_is_taken() {
        let d = dir(&[(
            APP,
            "/usr/bin/chromium --profile-directory=Default --app-id=abcdefghijklmnop",
        )]);
        let browser = host("chromium-browser");
        assert_eq!(
            check(
                APP,
                entry(&d, APP).as_ref(),
                &browser,
                Some(&exe("/usr/lib/chromium/chromium"))
            ),
            Ok(())
        );
        // The NixOS wrapper and its unwrapped binary; a binary upgraded
        // since it started.
        let d = dir(&[(
            APP,
            "/nix/store/xyz-chromium-1/bin/chromium --app-id=abcdefghijklmnop",
        )]);
        for running in [
            "/nix/store/abc-chromium-unwrapped-1/libexec/chromium/chromium",
            "/usr/lib/chromium/chromium (deleted)",
        ] {
            assert_eq!(
                check(APP, entry(&d, APP).as_ref(), &browser, Some(&exe(running))),
                Ok(()),
                "{running}"
            );
        }
    }

    #[test]
    fn google_chrome_runs_chrome() {
        let d = dir(&[(
            APP,
            "/usr/bin/google-chrome-stable --profile-directory=Default --app-id=abcdefghijklmnop",
        )]);
        assert_eq!(
            check(
                APP,
                entry(&d, APP).as_ref(),
                &host("google-chrome"),
                Some(&exe("/opt/google/chrome/chrome"))
            ),
            Ok(())
        );
        // Chrome's program is not Chromium's.
        assert!(check(
            APP,
            entry(&d, APP).as_ref(),
            &host("chromium"),
            Some(&exe("/usr/lib/chromium/chromium"))
        )
        .is_err());
    }

    #[test]
    fn another_apps_program_is_refused() {
        let d = dir(&[(APP, "chromium --app-id=abcdefghijklmnop")]);
        let err = check(
            APP,
            entry(&d, APP).as_ref(),
            &host("org.example.Chat"),
            Some(&exe("/usr/bin/chat")),
        )
        .unwrap_err();
        assert!(err.contains("the sender runs chat"), "{err}");
        // No program read: refused too.
        assert!(check(APP, entry(&d, APP).as_ref(), &host("chromium"), None).is_err());
    }

    #[test]
    fn an_exec_running_another_program_is_refused() {
        // The browser cannot badge an app that is not one of its own.
        let d = dir(&[("org.example.Chat", "/usr/bin/chat %U")]);
        let err = check(
            "org.example.Chat",
            entry(&d, "org.example.Chat").as_ref(),
            &host("chromium"),
            Some(&exe("/usr/lib/chromium/chromium")),
        )
        .unwrap_err();
        assert!(err.contains("runs chat, not a browser"), "{err}");
        // Nor one whose Exec runs an interpreter the sender runs as well.
        let d = dir(&[("org.example.Tool", "python3 /opt/tool.py")]);
        assert!(check(
            "org.example.Tool",
            entry(&d, "org.example.Tool").as_ref(),
            &host("org.example.Other"),
            Some(&exe("/usr/bin/python3")),
        )
        .is_err());
    }

    #[test]
    fn env_and_absolute_paths_are_unwrapped() {
        for exec in [
            "env CHROME_WRAPPER=1 /usr/bin/chromium --app-id=abcdefghijklmnop",
            "/usr/bin/env -u DISPLAY A=b chromium-browser --app-id=abcdefghijklmnop",
            "env -i env B=c /usr/local/bin/chromium",
        ] {
            let d = dir(&[(APP, exec)]);
            assert_eq!(
                check(
                    APP,
                    entry(&d, APP).as_ref(),
                    &host("chromium"),
                    Some(&exe("/usr/lib/chromium/chromium"))
                ),
                Ok(()),
                "{exec}"
            );
        }
        assert_eq!(
            program(&s(&["env", "A=b", "/usr/bin/chromium"])),
            Some(Program::Host("chromium".into()))
        );
        // env -S splits a string into more words: not followed.
        assert_eq!(program(&s(&["env", "-S", "chromium --x"])), None);
        assert_eq!(program(&s(&["env", "A=b"])), None);
        assert_eq!(program(&[]), None);
    }

    #[test]
    fn a_missing_desktop_entry_is_refused() {
        let d = dir(&[]);
        let err = check(
            APP,
            entry(&d, APP).as_ref(),
            &host("chromium"),
            Some(&exe("/usr/lib/chromium/chromium")),
        )
        .unwrap_err();
        assert!(err.contains("no desktop entry"), "{err}");
        let no_exec = Entry {
            name: Some("Mail".into()),
            ..Entry::default()
        };
        assert!(check(
            APP,
            Some(&no_exec),
            &host("chromium"),
            Some(&exe("/usr/lib/chromium/chromium"))
        )
        .is_err());
    }

    #[test]
    fn a_flatpak_browser_matches_flatpak_run_of_its_id() {
        let exec = "/usr/bin/flatpak run --branch=stable --arch=x86_64 \
                    --command=/app/bin/chromium --file-forwarding org.chromium.Chromium \
                    --profile-directory=Default --app-id=abcdefghijklmnop";
        let d = dir(&[(APP, exec)]);
        let flatpak = |id: &str| Caller {
            flatpak: Some(id.into()),
            unit: None,
            ..Default::default()
        };
        let some = Some(Path::new("/app/chromium/chromium"));
        assert_eq!(
            check(
                APP,
                entry(&d, APP).as_ref(),
                &flatpak("org.chromium.Chromium"),
                some
            ),
            Ok(())
        );
        // Another Flatpak, or a host process, is not that Flatpak.
        assert!(check(
            APP,
            entry(&d, APP).as_ref(),
            &flatpak("org.example.Chat"),
            some
        )
        .is_err());
        assert!(check(
            APP,
            entry(&d, APP).as_ref(),
            &host("chromium"),
            Some(&exe("/usr/bin/flatpak"))
        )
        .is_err());
        // A Flatpak never matches a host program, whatever it runs inside.
        let d = dir(&[(APP, "chromium --app-id=abcdefghijklmnop")]);
        assert!(check(
            APP,
            entry(&d, APP).as_ref(),
            &flatpak("org.chromium.Chromium"),
            Some(&exe("/app/chromium/chromium"))
        )
        .is_err());
        assert_eq!(program(&s(&["flatpak", "info", "x"])), None);
    }
}

/// A [`super::webapp::WebApps`] whose entries are `(id, Exec)`, and whose
/// every pid runs `exe`.
fn web_apps(entries: &[(&str, &str)], exe: Option<&str>) -> super::webapp::WebApps {
    let entries: HashMap<String, String> = entries
        .iter()
        .map(|(id, exec)| ((*id).to_owned(), (*exec).to_owned()))
        .collect();
    let exe = exe.map(std::path::PathBuf::from);
    super::webapp::WebApps {
        entry_of: Arc::new(move |id: &str| {
            entries.get(id).map(|exec| crate::desktop::Entry {
                exec: Some(exec.clone()),
                ..crate::desktop::Entry::default()
            })
        }),
        exe_of: Arc::new(move |_| exe.clone()),
    }
}

// Over a private bus (skipped without dbus-daemon).

mod bus {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::Duration;

    use zbus::zvariant::Value;

    use super::super::dbus::start;
    use super::super::*;
    use crate::extapp::Caller;
    use crate::notifications::tests::{connect, private_bus};
    use crate::portal::dialog::Dialogs;
    use crate::state::StateHub;

    async fn part_until(
        hub: &StateHub,
        pred: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        for _ in 0..300 {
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

    async fn send(
        client: &zbus::Connection,
        destination: Option<&str>,
        uri: &str,
        props: HashMap<&str, Value<'_>>,
    ) {
        client
            .emit_signal(
                destination,
                "/com/canonical/unity/launcherentry/1",
                INTERFACE,
                MEMBER,
                &(uri, props),
            )
            .await
            .unwrap();
    }

    fn count(n: i64) -> HashMap<&'static str, Value<'static>> {
        HashMap::from([
            ("count", Value::from(n)),
            ("count-visible", Value::from(true)),
        ])
    }

    #[tokio::test]
    async fn signals_end_to_end() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let hub = Arc::new(StateHub::new());
        let badges = Badges::new(
            hub.clone(),
            Dialogs::new(hub.clone(), Arc::new(super::NoPlace)),
            [],
        );
        tokio::spawn(badges.clone().run());
        // Every caller is a host process here, in no unit: a claim holds by
        // owning the app id's name.
        let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
        let _server = start(
            builder,
            badges.clone(),
            Arc::new(|_| Caller::default()),
            Arc::new(|id: &str| format!("App {id}")),
            super::web_apps(&[], None),
        )
        .await
        .expect("a bus");
        part_until(&hub, |p| p["server"] == "owned").await;

        let app = connect(&address).await;
        app.request_name("org.example.Chat").await.unwrap();
        let spoofer = connect(&address).await;

        // A broadcast from the app: shown, under its verified id.
        send(
            &app,
            None,
            "application://org.example.Chat.desktop",
            count(3),
        )
        .await;
        let p = part_until(&hub, |p| p["badges"][0]["count"] == 3).await;
        assert_eq!(p["badges"][0]["app"], "org.example.Chat");
        assert_eq!(p["badges"][0]["name"], "App org.example.Chat");

        // Another connection naming the app: refused, the badge untouched.
        send(
            &spoofer,
            None,
            "application://org.example.Chat.desktop",
            count(99),
        )
        .await;
        for _ in 0..100 {
            if !badges.list()["refused"].as_array().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let list = badges.list();
        assert_eq!(list["refused"][0]["claim"], "org.example.Chat");
        assert_eq!(
            list["refused"][0]["sender"],
            spoofer.unique_name().unwrap().as_str()
        );
        assert_eq!(hub.snapshot().parts[PART]["badges"][0]["count"], 3);
        // Not a desktop URI: refused too.
        send(&spoofer, None, "file:///etc/passwd", count(1)).await;

        // Sent to com.canonical.Unity, as Thunderbird does: read too.
        let mail = connect(&address).await;
        mail.request_name("org.example.Mail").await.unwrap();
        send(
            &mail,
            Some(NAME),
            "application://org.example.Mail.desktop",
            count(12),
        )
        .await;
        part_until(&hub, |p| {
            p["badges"]
                .as_array()
                .is_some_and(|b| b.iter().any(|b| b["app"] == "org.example.Mail"))
        })
        .await;

        // A partial update keeps the count.
        send(
            &app,
            None,
            "application://org.example.Chat.desktop",
            HashMap::from([
                ("progress", Value::from(0.25)),
                ("progress-visible", Value::from(true)),
            ]),
        )
        .await;
        let p = part_until(&hub, |p| p["badges"][0]["progress"] == 0.25).await;
        assert_eq!(p["badges"][0]["count"], 3);

        // The app leaves: its badge goes, Mail's stays.
        drop(app);
        let p = part_until(&hub, |p| {
            p["badges"].as_array().is_some_and(|b| b.len() == 1)
        })
        .await;
        assert_eq!(p["badges"][0]["app"], "org.example.Mail");
    }

    #[tokio::test]
    async fn a_browser_badges_its_web_apps_only() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let hub = Arc::new(StateHub::new());
        let badges = Badges::new(
            hub.clone(),
            Dialogs::new(hub.clone(), Arc::new(super::NoPlace)),
            [],
        );
        tokio::spawn(badges.clone().run());
        // Every connection here runs Chromium, in the browser's unit.
        let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
        let _server = start(
            builder,
            badges.clone(),
            Arc::new(|_| Caller {
                flatpak: None,
                unit: Some("chromium-browser".into()),
                ..Default::default()
            }),
            Arc::new(|id: &str| id.to_owned()),
            super::web_apps(
                &[
                    ("chrome-aaaa-Default", "/usr/bin/chromium --app-id=aaaa"),
                    ("chrome-bbbb-Default", "chromium-browser --app-id=bbbb"),
                    ("org.example.Chat", "/usr/bin/chat %U"),
                ],
                Some("/usr/lib/chromium/chromium"),
            ),
        )
        .await
        .expect("a bus");
        part_until(&hub, |p| p["server"] == "owned").await;
        let browser = connect(&address).await;
        // Two web apps from the one browser, each its own badge.
        send(
            &browser,
            None,
            "application://chrome-aaaa-Default.desktop",
            count(4),
        )
        .await;
        send(
            &browser,
            None,
            "application://chrome-bbbb-Default.desktop",
            count(7),
        )
        .await;
        let p = part_until(&hub, |p| {
            p["badges"].as_array().is_some_and(|b| b.len() == 2)
        })
        .await;
        let apps: Vec<_> = p["badges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["app"].as_str().unwrap().to_owned())
            .collect();
        assert!(apps.contains(&"chrome-aaaa-Default".to_owned()), "{apps:?}");
        assert!(apps.contains(&"chrome-bbbb-Default".to_owned()), "{apps:?}");
        // An app whose Exec runs another program, and an app with no entry.
        send(
            &browser,
            None,
            "application://org.example.Chat.desktop",
            count(1),
        )
        .await;
        send(
            &browser,
            None,
            "application://chrome-cccc-Default.desktop",
            count(1),
        )
        .await;
        for _ in 0..300 {
            if badges.list()["refused"].as_array().unwrap().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let list = badges.list();
        let refused = list["refused"].as_array().unwrap();
        assert_eq!(refused.len(), 2, "{list}");
        let reason = |claim: &str| {
            refused
                .iter()
                .find(|r| r["claim"] == claim)
                .map(|r| r["reason"].as_str().unwrap().to_owned())
                .unwrap()
        };
        let chat = reason("org.example.Chat");
        assert!(
            chat.contains("nor is it a web app of the sender's"),
            "{chat}"
        );
        assert!(chat.contains("runs chat, not a browser"), "{chat}");
        assert!(reason("chrome-cccc-Default").contains("no desktop entry"));
        assert_eq!(
            hub.snapshot().parts[PART]["badges"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[tokio::test]
    async fn a_taken_unity_name_still_reads_broadcasts() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let dock = connect(&address).await;
        dock.request_name(NAME).await.unwrap();
        let hub = Arc::new(StateHub::new());
        let badges = Badges::new(
            hub.clone(),
            Dialogs::new(hub.clone(), Arc::new(super::NoPlace)),
            [],
        );
        tokio::spawn(badges.clone().run());
        let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
        let _server = start(
            builder,
            badges.clone(),
            Arc::new(|_| Caller::default()),
            Arc::new(|id: &str| id.to_owned()),
            super::web_apps(&[], None),
        )
        .await
        .expect("a bus");
        part_until(&hub, |p| p["server"] == "taken").await;
        let app = connect(&address).await;
        app.request_name("org.example.Chat").await.unwrap();
        send(
            &app,
            None,
            "application://org.example.Chat.desktop",
            count(2),
        )
        .await;
        part_until(&hub, |p| p["badges"][0]["count"] == 2).await;
    }

    /// A Snap passes neither as a host app (it owns the name and names its
    /// unit) nor as a browser with web apps.
    #[tokio::test]
    async fn a_snap_is_refused() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let hub = Arc::new(StateHub::new());
        let badges = Badges::new(
            hub.clone(),
            Dialogs::new(hub.clone(), Arc::new(super::NoPlace)),
            [],
        );
        tokio::spawn(badges.clone().run());
        let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
        let _server = start(
            builder,
            badges.clone(),
            Arc::new(|_| Caller {
                snap: true,
                unit: Some("org.example.Chat".into()),
                ..Default::default()
            }),
            Arc::new(|id: &str| id.to_owned()),
            super::web_apps(
                &[("chrome-aaaa-Default", "chromium --app-id=aaaa")],
                Some("/snap/chromium/1/usr/lib/chromium/chromium"),
            ),
        )
        .await
        .expect("a bus");
        part_until(&hub, |p| p["server"] == "owned").await;
        let app = connect(&address).await;
        app.request_name("org.example.Chat").await.unwrap();
        for uri in [
            "application://org.example.Chat.desktop",
            "application://chrome-aaaa-Default.desktop",
        ] {
            send(&app, None, uri, count(1)).await;
        }
        for _ in 0..300 {
            if badges.list()["refused"].as_array().unwrap().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let list = badges.list();
        let refused = list["refused"].as_array().unwrap();
        assert_eq!(refused.len(), 2, "{list}");
        for r in refused {
            let why = r["reason"].as_str().unwrap();
            assert!(why.contains("does not take Snaps"), "{why}");
        }
    }

    /// A sender strata cannot tell passes neither by the name it owns nor as
    /// a browser with web apps.
    #[tokio::test]
    async fn an_unknown_sender_is_refused() {
        let Some((_dir, _bus, address)) = private_bus().await else {
            eprintln!("no dbus-daemon, skipping");
            return;
        };
        let hub = Arc::new(StateHub::new());
        let badges = Badges::new(
            hub.clone(),
            Dialogs::new(hub.clone(), Arc::new(super::NoPlace)),
            [],
        );
        tokio::spawn(badges.clone().run());
        let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
        let _server = start(
            builder,
            badges.clone(),
            Arc::new(|_| Caller::unknown()),
            Arc::new(|id: &str| id.to_owned()),
            super::web_apps(
                &[("chrome-aaaa-Default", "chromium --app-id=aaaa")],
                Some("/usr/lib/chromium/chromium"),
            ),
        )
        .await
        .expect("a bus");
        part_until(&hub, |p| p["server"] == "owned").await;
        let app = connect(&address).await;
        app.request_name("org.example.Chat").await.unwrap();
        for uri in [
            "application://org.example.Chat.desktop",
            "application://chrome-aaaa-Default.desktop",
        ] {
            send(&app, None, uri, count(1)).await;
        }
        for _ in 0..300 {
            if badges.list()["refused"].as_array().unwrap().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let list = badges.list();
        let refused = list["refused"].as_array().unwrap();
        assert_eq!(refused.len(), 2, "{list}");
        for r in refused {
            let why = r["reason"].as_str().unwrap();
            assert!(why.contains("cannot tell who is calling"), "{why}");
        }
    }
}
