use super::*;
use crate::config::DispatchSyntax;
use crate::hypr::mock::MockHyprland;
use crate::hypr::Locator;

fn tracker() -> Tracker {
    Tracker::new(BTreeMap::from([
        ("special:comms".to_owned(), "strata-comms".to_owned()),
        ("special:research".to_owned(), "strata-research".to_owned()),
    ]))
}

fn event(line: &str) -> Event {
    Event::parse(line).expect("event")
}

#[test]
fn entering_and_leaving_a_space_follows_the_event() {
    let mut t = tracker();
    assert_eq!(
        t.on_event(&event("activespecialv2>>-98,special:comms,eDP-1")),
        Some(Want::Enter("strata-comms".into()))
    );
    // The same event again changes nothing.
    assert_eq!(
        t.on_event(&event("activespecialv2>>-98,special:comms,eDP-1")),
        None
    );
    assert_eq!(
        t.on_event(&event("activespecialv2>>0,,eDP-1")),
        Some(Want::Reset)
    );
    // Nothing shown, nothing to leave.
    assert_eq!(t.on_event(&event("activespecialv2>>0,,eDP-1")), None);
}

#[test]
fn switching_straight_between_spaces_switches_submaps() {
    let mut t = tracker();
    t.on_event(&event("activespecialv2>>-98,special:comms,eDP-1"));
    assert_eq!(
        t.on_event(&event("activespecialv2>>-99,special:research,eDP-1")),
        Some(Want::Enter("strata-research".into()))
    );
}

#[test]
fn a_special_workspace_without_a_submap_leaves_it() {
    let mut t = tracker();
    t.on_event(&event("activespecialv2>>-98,special:comms,eDP-1"));
    assert_eq!(
        t.on_event(&event("activespecialv2>>-97,special:strata-hidden-x,eDP-1")),
        Some(Want::Reset)
    );
}

#[test]
fn another_monitor_closing_does_not_leave_the_open_space() {
    let mut t = tracker();
    t.on_event(&event("activespecialv2>>-98,special:comms,eDP-1"));
    assert_eq!(t.on_event(&event("activespecialv2>>0,,DP-2")), None);
    assert_eq!(
        t.on_event(&event("activespecialv2>>0,,eDP-1")),
        Some(Want::Reset)
    );
}

#[test]
fn other_and_malformed_events_are_ignored() {
    let mut t = tracker();
    assert_eq!(t.on_event(&event("workspacev2>>1,1")), None);
    assert_eq!(t.on_event(&event("activespecialv2>>garbage")), None);
}

#[test]
fn an_undelivered_change_is_tried_again() {
    let mut t = tracker();
    let previous = t.current.clone();
    assert!(t
        .on_event(&event("activespecialv2>>-98,special:comms,eDP-1"))
        .is_some());
    t.undo(previous);
    // Hyprland never heard of it; the next event for the same space asks again.
    assert_eq!(
        t.on_event(&event("activespecialv2>>-98,special:comms,eDP-1")),
        Some(Want::Enter("strata-comms".into()))
    );
}

#[test]
fn dispatchers_render_in_both_syntaxes() {
    let enter = Dispatch::Submap {
        name: Some("strata-comms".into()),
    };
    let reset = Dispatch::Submap { name: None };
    assert_eq!(
        enter.render(DispatchSyntax::Lua),
        r#"hl.dsp.submap("strata-comms")"#
    );
    assert_eq!(
        reset.render(DispatchSyntax::Lua),
        r#"hl.dsp.submap("reset")"#
    );
    assert_eq!(
        enter.render(DispatchSyntax::Hyprlang),
        "submap strata-comms"
    );
    assert_eq!(reset.render(DispatchSyntax::Hyprlang), "submap reset");
}

async fn wait_for(mock: &MockHyprland, count: usize) -> Vec<String> {
    for _ in 0..100 {
        let dispatches = mock.dispatches();
        if dispatches.len() >= count {
            return dispatches;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("expected {count} dispatches, got {:?}", mock.dispatches());
}

#[tokio::test]
async fn the_daemon_sets_the_submap_from_hyprland_events() {
    let mock = MockHyprland::start().await;
    let hypr = Hypr::new(Locator::Dir(mock.path()), DispatchSyntax::Lua);
    let (tx, rx) = mpsc::channel(16);
    tokio::spawn(crate::hypr::events::run(hypr.locator().clone(), tx));
    tokio::spawn(run(
        hypr,
        BTreeMap::from([("special:comms".to_owned(), "strata-comms".to_owned())]),
        rx,
    ));
    while !mock.has_event_listener() {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    mock.emit("activespecialv2>>-98,special:comms,eDP-1");
    assert_eq!(
        wait_for(&mock, 1).await,
        [r#"hl.dsp.submap("strata-comms")"#]
    );
    // Closed some other way than Esc (a click on a normal workspace).
    mock.emit("activespecialv2>>0,,eDP-1");
    assert_eq!(
        wait_for(&mock, 2).await,
        [
            r#"hl.dsp.submap("strata-comms")"#,
            r#"hl.dsp.submap("reset")"#
        ]
    );
}
