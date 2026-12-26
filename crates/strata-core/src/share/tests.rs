use super::*;

use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::broadcast;

use crate::state::Event;

// --- xdph's lists ----------------------------------------------------------

#[test]
fn screens_parse() {
    let list = "4:DP-3:0:0:2560:1440;5:eDP-1:2560:0:1920:1200;";
    assert_eq!(
        parse_screens(list),
        vec![
            Screen {
                name: "DP-3".into(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440
            },
            Screen {
                name: "eDP-1".into(),
                x: 2560,
                y: 0,
                width: 1920,
                height: 1200
            },
        ]
    );
}

#[test]
fn screen_names_are_sized_not_split() {
    // A name with the separators in it is still one name.
    let list = "5:a:b;c:0:0:10:10;";
    assert_eq!(parse_screens(list)[0].name, "a:b;c");
}

#[test]
fn malformed_screens_end_the_list() {
    assert!(parse_screens("").is_empty());
    assert!(parse_screens("9:DP-3:0:0:1:1;").is_empty());
    // A record with no size is skipped; the list goes on.
    let list = "4:DP-3:0:0:0:0;4:DP-4:0:0:10:10;";
    assert_eq!(parse_screens(list).len(), 1);
}

#[test]
fn windows_parse_with_their_addresses() {
    let list = "12[HC>]chromium[HT>]Meet - Chromium[HE>]94739779135072[HA>]\
                13[HC>]Alacritty[HT>]~/src[HE>]0[HA>]";
    let windows = parse_windows(list);
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].handle, 12);
    assert_eq!(windows[0].class, "chromium");
    assert_eq!(windows[0].title, "Meet - Chromium");
    assert_eq!(windows[0].address.as_deref(), Some("0x562a52e1a660"));
    // 0: xdph could not map it.
    assert_eq!(windows[1].address, None);
}

#[test]
fn malformed_windows_end_the_list() {
    assert!(parse_windows("").is_empty());
    assert!(parse_windows("12[HC>]chromium[HT>]Meet").is_empty());
    // A bad handle skips the record only.
    let list = "x[HC>]a[HT>]b[HE>]0[HA>]7[HC>]c[HT>]d[HE>]0[HA>]";
    let windows = parse_windows(list);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].handle, 7);
}

#[test]
fn workspaces_parse_as_xdph_tests_them() {
    // hyprland-share-picker/PickerDataTest.cpp's vectors.
    let numbered = "42[HN>]1:1[HM>]1:4:DP-3[HE>]";
    let named = "44[HN>]3:dev[HM>]2:4:DP-18:HDMI-A-1[HE>]";
    let list = format!("{numbered}43[HN>]3:dev[HM>]0:[HE>]{named}");
    assert_eq!(
        parse_workspaces(&list),
        vec![
            OfferedWorkspace {
                id: 42,
                name: "1".into()
            },
            OfferedWorkspace {
                id: 43,
                name: "dev".into()
            },
            OfferedWorkspace {
                id: 44,
                name: "dev".into()
            },
        ]
    );
}

#[test]
fn malformed_workspaces_end_the_list() {
    assert!(parse_workspaces("").is_empty());
    assert!(parse_workspaces("42[HN>]9:dev[HM>]0:[HE>]").is_empty());
    assert!(parse_workspaces("42[HN>]3:dev[HM>]2:4:DP-3[HE>]").is_empty());
    // Id 0 is no workspace to xdph.
    assert!(parse_workspaces("0[HN>]3:dev[HM>]0:[HE>]").is_empty());
}

// --- the answer --------------------------------------------------------------

#[test]
fn selections_are_what_xdph_reads() {
    assert_eq!(
        selection(&Target::Screen("DP-3".into()), false),
        "[SELECTION]/screen:DP-3"
    );
    assert_eq!(
        selection(&Target::Window(12), true),
        "[SELECTION]r/window:12"
    );
    assert_eq!(
        selection(&Target::Workspace(44), false),
        "[SELECTION]/workspace-id:44"
    );
    let region = Target::Region {
        output: "eDP-1".into(),
        x: 10,
        y: 20,
        width: 300,
        height: 200,
    };
    assert_eq!(
        selection(&region, true),
        "[SELECTION]r/region:eDP-1@10,20,300,200"
    );
}

#[test]
fn slurp_regions_parse() {
    assert_eq!(
        parse_region("eDP-1 10 20 300 200"),
        Some(Target::Region {
            output: "eDP-1".into(),
            x: 10,
            y: 20,
            width: 300,
            height: 200
        })
    );
    assert_eq!(parse_region(""), None);
    assert_eq!(parse_region("eDP-1 10 20 0 200"), None);
    assert_eq!(parse_region("eDP-1 -1 20 30 200"), None);
    assert_eq!(parse_region("eDP-1 10 20 30 200 9"), None);
}

#[test]
fn choose_takes_exactly_one_target() {
    let params = |v: Value| serde_json::from_value::<ChooseParams>(v).unwrap();
    assert_eq!(
        params(json!({"id": 1, "window": 3})).target().unwrap(),
        Some(Target::Window(3))
    );
    assert_eq!(
        params(json!({"id": 1, "region": true})).target().unwrap(),
        None
    );
    assert!(params(json!({"id": 1})).target().is_err());
    assert!(params(json!({"id": 1, "window": 3, "screen": "DP-3"}))
        .target()
        .is_err());
}

// --- a pick ----------------------------------------------------------------

/// A region drawer that answers `region`, counting its calls.
struct FakeRegions {
    region: Option<Target>,
    calls: AtomicUsize,
}

impl Regions for FakeRegions {
    fn draw(&self) -> BoxFuture<'_, Result<Option<Target>, String>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let region = self.region.clone();
        Box::pin(async move { Ok(region) })
    }
}

fn shares(region: Option<Target>) -> (Arc<Shares>, broadcast::Receiver<Event>) {
    let hub = Arc::new(StateHub::new());
    let events = hub.events();
    let regions = Arc::new(FakeRegions {
        region,
        calls: AtomicUsize::new(0),
    });
    (Shares::new(hub, regions), events)
}

fn request() -> Request {
    Request {
        outputs: "4:DP-3:0:0:2560:1440;".into(),
        windows: "12[HC>]chromium[HT>]Meet[HE>]4096[HA>]\
                  13[HC>]Alacritty[HT>]cargo test[HE>]8192[HA>]\
                  14[HC>]Slack[HT>]Slack[HE>]0[HA>]"
            .into(),
        workspaces: "7[HN>]6:strata[HM>]0:[HE>]8[HN>]5:comms[HM>]0:[HE>]".into(),
        allow_token: false,
    }
}

fn context() -> Context {
    Context {
        // Alacritty was focused last before Chromium.
        windows: vec![("0x1000".into(), None), ("0x2000".into(), Some(1))],
        projects: vec![(1, "strata".into())],
        focused: Some(("chromium".into(), "0x1000".into())),
    }
}

/// The next event called `method`.
async fn next(events: &mut broadcast::Receiver<Event>, method: &str) -> Value {
    loop {
        let e = events.recv().await.expect("hub closed");
        if e.method == method {
            return e.params;
        }
    }
}

/// Starts a pick in the background; returns its handle and the event.
async fn start(
    s: &Arc<Shares>,
    events: &mut broadcast::Receiver<Event>,
    request: Request,
    context: Context,
    gone: oneshot::Receiver<()>,
) -> (
    tokio::task::JoinHandle<Result<Option<String>, RpcError>>,
    Value,
) {
    let picking = {
        let s = s.clone();
        tokio::spawn(async move {
            s.pick(request, context, async move {
                let _ = gone.await;
            })
            .await
        })
    };
    let offer = next(events, "share.pick").await;
    (picking, offer)
}

#[tokio::test]
async fn the_offer_has_projects_focus_order_and_the_requester() {
    let (s, mut events) = shares(None);
    let (_gone_tx, gone) = oneshot::channel();
    let (_picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    assert_eq!(offer["allowToken"], json!(false));
    assert_eq!(offer["requester"], json!({"class": "chromium"}));
    assert_eq!(offer["screens"][0]["name"], json!("DP-3"));
    // Only a project's workspace, never comms.
    assert_eq!(
        offer["projects"],
        json!([{"workspace": 7, "name": "strata", "project": 1}])
    );
    let windows = offer["windows"].as_array().unwrap();
    let handles: Vec<_> = windows.iter().map(|w| w["handle"].clone()).collect();
    // Focus order, then the windows strata does not know.
    assert_eq!(handles, vec![json!(12), json!(13), json!(14)]);
    assert_eq!(windows[0]["requester"], json!(true));
    assert_eq!(windows[1]["project"], json!(1));
    assert_eq!(windows[1]["address"], json!("0x2000"));
    assert_eq!(windows[2]["address"], Value::Null);
}

#[tokio::test]
async fn strata_is_never_the_requester() {
    let (s, mut events) = shares(None);
    let (_gone_tx, gone) = oneshot::channel();
    let mut ctx = context();
    ctx.focused = Some(("org.quickshell".into(), "0x3000".into()));
    let (_picking, offer) = start(&s, &mut events, request(), ctx, gone).await;
    assert_eq!(offer["requester"], Value::Null);
}

#[tokio::test]
async fn a_chosen_window_is_answered_with_the_restore_flag() {
    let (s, mut events) = shares(None);
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.choose(id, Some(Target::Window(13)), true, false).unwrap();
    assert_eq!(
        picking.await.unwrap().unwrap().as_deref(),
        Some("[SELECTION]r/window:13")
    );
    // The palette is told it is over, and a new pick can start.
    assert_eq!(next(&mut events, "share.closed").await, json!({"id": id}));
    assert!(s.cancel(id).is_err());
}

#[tokio::test]
async fn a_project_is_shared_as_its_workspace() {
    let (s, mut events) = shares(None);
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.choose(id, Some(Target::Workspace(7)), false, false)
        .unwrap();
    assert_eq!(
        picking.await.unwrap().unwrap().as_deref(),
        Some("[SELECTION]/workspace-id:7")
    );
}

/// What the picker told its listener: each target and requester.
type Heard = Arc<std::sync::Mutex<Vec<(Value, Option<String>)>>>;

/// Records what the picker tells its listener (crate::capture).
fn listen(s: &Shares) -> Heard {
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let h = heard.clone();
    s.on_pick(Arc::new(move |what, requester| {
        h.lock().unwrap().push((what, requester))
    }));
    heard
}

#[tokio::test]
async fn each_choice_says_what_is_shared_and_who_asked() {
    let choices = [
        (Target::Workspace(7), json!({"project": 1})),
        (
            Target::Window(13),
            json!({"window": "cargo test", "class": "Alacritty", "project": 1}),
        ),
        (
            Target::Window(14),
            json!({"window": "Slack", "class": "Slack", "project": null}),
        ),
        (Target::Screen("DP-3".into()), json!({"screen": "DP-3"})),
    ];
    for (target, expected) in choices {
        let (s, mut events) = shares(None);
        let heard = listen(&s);
        let (_gone_tx, gone) = oneshot::channel();
        let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
        let id = offer["id"].as_u64().unwrap();
        s.shown(id).unwrap();
        s.choose(id, Some(target), false, false).unwrap();
        picking.await.unwrap().unwrap();
        assert_eq!(
            *heard.lock().unwrap(),
            vec![(expected, Some("chromium".to_owned()))]
        );
    }
}

#[tokio::test]
async fn a_cancelled_share_tells_the_listener_nothing() {
    let (s, mut events) = shares(None);
    let heard = listen(&s);
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.cancel(id).unwrap();
    picking.await.unwrap().unwrap();
    assert!(heard.lock().unwrap().is_empty());
}

#[tokio::test]
async fn what_was_not_offered_is_refused() {
    let (s, mut events) = shares(None);
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    for target in [
        Target::Window(99),
        Target::Screen("HDMI-A-1".into()),
        Target::Workspace(9),
    ] {
        let err = s.choose(id, Some(target), false, false).unwrap_err();
        assert_eq!(err.code, codes::INVALID_PARAMS);
    }
    // Still waiting: a refusal is no answer.
    s.choose(id, Some(Target::Screen("DP-3".into())), false, false)
        .unwrap();
    assert_eq!(
        picking.await.unwrap().unwrap().as_deref(),
        Some("[SELECTION]/screen:DP-3")
    );
}

#[tokio::test]
async fn cancelling_answers_nothing() {
    let (s, mut events) = shares(None);
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.cancel(id).unwrap();
    assert_eq!(picking.await.unwrap().unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn no_shell_fails_the_pick() {
    let (s, mut events) = shares(None);
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let err = picking.await.unwrap().unwrap_err();
    assert_eq!(err.code, codes::SHELL_UNAVAILABLE);
    // Over, for a shell that shows it late.
    let id = offer["id"].as_u64().unwrap();
    assert_eq!(next(&mut events, "share.closed").await, json!({"id": id}));
    assert!(s.shown(id).is_err());
}

#[tokio::test]
async fn one_share_is_picked_at_a_time() {
    let (s, mut events) = shares(None);
    let (_gone_tx, gone) = oneshot::channel();
    let (_picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    s.shown(offer["id"].as_u64().unwrap()).unwrap();
    let err = s
        .pick(request(), context(), std::future::pending())
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::SHELL_UNAVAILABLE);
}

#[tokio::test]
async fn the_caller_going_away_closes_the_palette() {
    let (s, mut events) = shares(None);
    let (gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    drop(gone_tx);
    assert_eq!(picking.await.unwrap().unwrap(), None);
    assert_eq!(next(&mut events, "share.closed").await, json!({"id": id}));
}

#[tokio::test(start_paused = true)]
async fn a_region_is_drawn_after_the_palette_closes() {
    let region = Target::Region {
        output: "DP-3".into(),
        x: 5,
        y: 6,
        width: 70,
        height: 80,
    };
    let (s, mut events) = shares(Some(region));
    let heard = listen(&s);
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.choose(id, None, true, false).unwrap();
    // Drawing: no second answer.
    assert!(s.cancel(id).is_err());
    assert_eq!(
        picking.await.unwrap().unwrap().as_deref(),
        Some("[SELECTION]r/region:DP-3@5,6,70,80")
    );
    assert_eq!(
        *heard.lock().unwrap(),
        vec![(json!({"region": "DP-3"}), Some("chromium".to_owned()))]
    );
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_or_foreign_region_cancels_the_share() {
    let foreign = Target::Region {
        output: "HDMI-A-1".into(),
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };
    for region in [None, Some(foreign)] {
        let (s, mut events) = shares(region);
        let (_gone_tx, gone) = oneshot::channel();
        let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
        let id = offer["id"].as_u64().unwrap();
        s.shown(id).unwrap();
        s.choose(id, None, false, false).unwrap();
        assert_eq!(picking.await.unwrap().unwrap(), None);
    }
}

// --- a recording's pick (#434) -------------------------------------------------

#[tokio::test]
async fn a_recordings_pick_asks_what_to_record_and_tells_the_recorder() {
    let (s, mut events) = shares(None);
    let heard = listen(&s);
    let mut chosen = s.expect_recording();
    let (_gone_tx, gone) = oneshot::channel();
    let mut req = request();
    req.allow_token = true;
    let (picking, offer) = start(&s, &mut events, req, context(), gone).await;
    // The recorder hears its pick started.
    assert!((&mut chosen.started).await.is_ok());
    assert_eq!(offer["recording"], json!(true));
    // Nothing to remember, and no app asking: strata asked.
    assert_eq!(offer["allowToken"], json!(false));
    assert_eq!(offer["requester"], Value::Null);
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    // "Don't ask again" is ignored for a recording.
    s.choose(id, Some(Target::Window(13)), true, false).unwrap();
    assert_eq!(
        picking.await.unwrap().unwrap().as_deref(),
        Some("[SELECTION]/window:13")
    );
    assert_eq!(
        chosen.chosen.await.unwrap(),
        RecordingPick::Chosen(json!({"window": "cargo test", "class": "Alacritty", "project": 1}))
    );
    // The capture listener hears nothing: the recorder names it.
    assert!(heard.lock().unwrap().is_empty());
}

#[tokio::test]
async fn only_the_next_pick_is_the_recordings() {
    let (s, mut events) = shares(None);
    let _chosen = s.expect_recording();
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.cancel(id).unwrap();
    picking.await.unwrap().unwrap();
    let (_gone_tx, gone) = oneshot::channel();
    let (_picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    assert_eq!(offer["recording"], json!(false));
    assert_eq!(offer["requester"], json!({"class": "chromium"}));
}

#[tokio::test]
async fn a_cancelled_recording_pick_drops_the_recorders_answer() {
    let (s, mut events) = shares(None);
    let chosen = s.expect_recording();
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.cancel(id).unwrap();
    assert_eq!(picking.await.unwrap().unwrap(), None);
    assert!(chosen.chosen.await.is_err());
}

#[tokio::test]
async fn a_recordings_region_is_drawn_and_told() {
    let region = Target::Region {
        output: "DP-3".into(),
        x: 1,
        y: 2,
        width: 30,
        height: 40,
    };
    let (s, mut events) = shares(Some(region));
    let chosen = s.expect_recording();
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.choose(id, None, true, false).unwrap();
    assert_eq!(
        picking.await.unwrap().unwrap().as_deref(),
        Some("[SELECTION]/region:DP-3@1,2,30,40")
    );
    assert_eq!(
        chosen.chosen.await.unwrap(),
        RecordingPick::Chosen(json!({"region": "DP-3"}))
    );
}

#[tokio::test]
async fn a_recording_gone_before_its_pick_leaves_the_next_to_the_app() {
    let (s, mut events) = shares(None);
    drop(s.expect_recording());
    let (_gone_tx, gone) = oneshot::channel();
    let (_picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    assert_eq!(offer["recording"], json!(false));
    assert_eq!(offer["requester"], json!({"class": "chromium"}));
}

#[tokio::test]
async fn a_recording_stopped_during_its_pick_closes_the_picker() {
    let (s, mut events) = shares(None);
    let chosen = s.expect_recording();
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.cancel_recording();
    // xdph hears it was cancelled, and the palette closes.
    assert_eq!(picking.await.unwrap().unwrap(), None);
    assert_eq!(next(&mut events, "share.closed").await, json!({"id": id}));
    assert!(chosen.chosen.await.is_err());
    // An app's pick after it is its own.
    let (_gone_tx, gone) = oneshot::channel();
    let (_picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    assert_eq!(offer["recording"], json!(false));
}

#[tokio::test]
async fn a_recording_stopped_before_its_pick_leaves_the_next_to_the_app() {
    let (s, mut events) = shares(None);
    let _chosen = s.expect_recording();
    s.cancel_recording();
    let (_gone_tx, gone) = oneshot::channel();
    let (_picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    assert_eq!(offer["recording"], json!(false));
}

#[tokio::test(start_paused = true)]
async fn no_shell_fails_the_recordings_pick_with_why() {
    let (s, mut events) = shares(None);
    let chosen = s.expect_recording();
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, _offer) = start(&s, &mut events, request(), context(), gone).await;
    // share.shown never comes.
    assert!(picking.await.unwrap().is_err());
    assert_eq!(
        chosen.chosen.await.unwrap(),
        RecordingPick::Failed("the strata shell did not show the share picker".into())
    );
}

// --- the Keys chip (#495) --------------------------------------------------

/// Where the picker told the keys service to show them, and whether for a
/// recording.
type Shown = Arc<std::sync::Mutex<Vec<(Value, bool)>>>;

fn keys_hook(s: &Shares, recording: bool, share: bool) -> Shown {
    let shown = Arc::new(std::sync::Mutex::new(Vec::new()));
    let k = shown.clone();
    s.on_keys(
        Arc::new(move |place, rec| k.lock().unwrap().push((place, rec))),
        recording,
        share,
    );
    shown
}

#[tokio::test]
async fn no_keys_service_offers_no_chip() {
    let (s, mut events) = shares(None);
    let (_gone_tx, gone) = oneshot::channel();
    let (_picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    assert_eq!(offer["keys"], Value::Null);
}

#[tokio::test]
async fn the_chip_starts_as_the_share_or_the_recording_says() {
    let (s, mut events) = shares(None);
    keys_hook(&s, true, false);
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    assert_eq!(offer["keys"], json!(false));
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.cancel(id).unwrap();
    picking.await.unwrap().unwrap();

    let _expected = s.expect_recording();
    let (_gone_tx, gone) = oneshot::channel();
    let (_picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    assert_eq!(offer["recording"], json!(true));
    assert_eq!(offer["keys"], json!(true));
}

#[tokio::test]
async fn a_pick_with_the_chip_shows_the_keys_where_it_shares() {
    for (target, place) in [
        (
            Target::Screen("DP-3".into()),
            Some(json!({"screen": "DP-3"})),
        ),
        (Target::Workspace(7), Some(json!({"project": 1}))),
        // A window's capture has no pill in it.
        (Target::Window(13), None),
    ] {
        let (s, mut events) = shares(None);
        let shown = keys_hook(&s, true, false);
        let (_gone_tx, gone) = oneshot::channel();
        let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
        let id = offer["id"].as_u64().unwrap();
        s.shown(id).unwrap();
        s.choose(id, Some(target), false, true).unwrap();
        picking.await.unwrap().unwrap();
        let want: Vec<(Value, bool)> = place.into_iter().map(|p| (p, false)).collect();
        assert_eq!(*shown.lock().unwrap(), want);
    }
}

#[tokio::test]
async fn a_pick_without_the_chip_shows_nothing() {
    let (s, mut events) = shares(None);
    let shown = keys_hook(&s, true, true);
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.choose(id, Some(Target::Screen("DP-3".into())), false, false)
        .unwrap();
    picking.await.unwrap().unwrap();
    assert!(shown.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_recorded_region_shows_the_keys_in_the_region() {
    let region = Target::Region {
        output: "DP-3".into(),
        x: 5,
        y: 6,
        width: 70,
        height: 80,
    };
    let (s, mut events) = shares(Some(region));
    let shown = keys_hook(&s, true, false);
    let expected = s.expect_recording();
    let (_gone_tx, gone) = oneshot::channel();
    let (picking, offer) = start(&s, &mut events, request(), context(), gone).await;
    let id = offer["id"].as_u64().unwrap();
    s.shown(id).unwrap();
    s.choose(id, None, false, true).unwrap();
    picking.await.unwrap().unwrap();
    assert!(matches!(
        expected.chosen.await,
        Ok(RecordingPick::Chosen(_))
    ));
    assert_eq!(
        *shown.lock().unwrap(),
        vec![(
            json!({"screen": "DP-3", "x": 5, "y": 6, "width": 70, "height": 80}),
            true
        )]
    );
}
