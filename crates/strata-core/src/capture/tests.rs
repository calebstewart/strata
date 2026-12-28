use super::*;

fn window(pid: i64, class: &str, project: Option<i64>) -> WindowInfo {
    WindowInfo {
        address: format!("0x{pid:x}"),
        class: class.into(),
        title: String::new(),
        workspace: "1".into(),
        pid,
        project,
    }
}

fn raw(kind: Kind, pid: Option<u32>, app_name: Option<&str>, binary: Option<&str>) -> Raw {
    Raw {
        kind,
        pid,
        app_name: app_name.map(Into::into),
        binary: binary.map(Into::into),
        device: None,
        muted: false,
    }
}

fn terminals() -> Vec<String> {
    vec!["Alacritty".into(), "strata-scratch".into()]
}

#[test]
fn discord_is_named_from_its_window_through_the_parent() {
    let windows = [window(171491, "discord", Some(4))];
    let r = raw(
        Kind::Mic,
        Some(171611),
        Some("WEBRTC VoiceEngine"),
        Some(".Discord-wrapped"),
    );
    let named = name(&r, &windows, &[171611, 171491, 1200], &terminals());
    assert_eq!(named.app.as_deref(), Some("Discord"));
    assert_eq!(named.class.as_deref(), Some("discord"));
    assert_eq!(named.project, Some(4));
}

#[test]
fn without_a_window_the_app_name_then_the_binary() {
    let r = raw(
        Kind::Mic,
        Some(5),
        Some("WEBRTC VoiceEngine"),
        Some(".Discord-wrapped"),
    );
    assert_eq!(
        name(&r, &[], &[5], &terminals()).app.as_deref(),
        Some("Discord")
    );
    let r = raw(Kind::Mic, Some(5), Some("Firefox"), Some("firefox"));
    assert_eq!(
        name(&r, &[], &[5], &terminals()).app.as_deref(),
        Some("Firefox")
    );
    // The kernel cuts comm to 15 bytes.
    let r = raw(Kind::Camera, Some(5), None, Some(".Discord-wrappe"));
    assert_eq!(
        name(&r, &[], &[5], &terminals()).app.as_deref(),
        Some("Discord")
    );
    let r = raw(Kind::Mic, None, None, None);
    assert_eq!(name(&r, &[], &[], &terminals()).app, None);
}

#[test]
fn a_program_in_a_terminal_is_named_by_its_binary() {
    let windows = [window(10, "Alacritty", Some(2))];
    let r = raw(Kind::Mic, Some(11), Some("pw-cat"), Some("pw-record"));
    let named = name(&r, &windows, &[11, 10], &terminals());
    assert_eq!(named.app.as_deref(), Some("pw-record"));
    // Still in the terminal's project.
    assert_eq!(named.project, Some(2));
}

#[test]
fn a_reverse_dns_class_prefers_a_useful_app_name() {
    let windows = [window(10, "com.obsproject.Studio", None)];
    let r = raw(Kind::Mic, Some(10), Some("OBS"), Some("obs"));
    assert_eq!(
        name(&r, &windows, &[10], &terminals()).app.as_deref(),
        Some("OBS")
    );
    let r = raw(Kind::Mic, Some(10), None, None);
    assert_eq!(
        name(&r, &windows, &[10], &terminals()).app.as_deref(),
        Some("Studio")
    );
}

fn found(kind: Kind, pid: u32, muted: bool) -> Found {
    Found {
        kind,
        pid: Some(pid),
        app_name: None,
        binary: Some("discord".into()),
        device: Some("Mic".into()),
        muted,
    }
}

fn chain(pid: u32) -> Vec<u32> {
    vec![pid]
}

#[test]
fn uses_of_one_kind_by_one_app_merge_and_sort_screen_first() {
    let inputs = Inputs {
        pipewire: Some(vec![
            found(Kind::Mic, 1, true),
            found(Kind::Mic, 2, false),
            found(Kind::Screen, 3, false),
        ]),
        cameras: Some(vec![Holder {
            pid: 4,
            comm: "Discord".into(),
            device: Some("Webcam".into()),
        }]),
        ..Default::default()
    };
    let list = uses(&inputs, &[], &chain, &terminals());
    let kinds: Vec<_> = list.iter().map(|u| u.kind).collect();
    assert_eq!(kinds, vec![Kind::Screen, Kind::Camera, Kind::Mic]);
    // One of the two mic streams is live: not muted.
    assert!(!list[2].muted);
    assert_eq!(list[1].device.as_deref(), Some("Webcam"));
}

#[test]
fn a_share_pipewire_cannot_name_takes_the_pickers_guess_and_target() {
    let mut inputs = Inputs::default();
    inputs.take(Input::Sharing(true));
    let list = uses(&inputs, &[], &chain, &terminals());
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].kind, Kind::Screen);
    assert_eq!(list[0].app, None);
    assert_eq!(list[0].target, None);

    inputs.take(Input::Picked {
        target: json!({"project": 3}),
        requester: Some("firefox".into()),
    });
    let list = uses(&inputs, &[], &chain, &terminals());
    assert_eq!(list[0].app.as_deref(), Some("Firefox"));
    assert_eq!(list[0].target, Some(json!({"project": 3})));

    // A second pick: which share is which is not known.
    inputs.take(Input::Picked {
        target: json!({"screen": "DP-2"}),
        requester: None,
    });
    let list = uses(&inputs, &[], &chain, &terminals());
    assert_eq!(list[0].app, None);
    assert_eq!(list[0].target, None);

    // Sharing stops: the picks are forgotten.
    inputs.take(Input::Sharing(false));
    assert!(inputs.picks.is_empty());
    assert_eq!(uses(&inputs, &[], &chain, &terminals()), vec![]);
}

#[test]
fn a_share_pipewire_names_keeps_its_name_and_gets_the_target() {
    let mut inputs = Inputs {
        pipewire: Some(vec![Found {
            app_name: Some("Chromium".into()),
            binary: None,
            ..found(Kind::Screen, 9, false)
        }]),
        ..Default::default()
    };
    inputs.take(Input::Sharing(true));
    inputs.take(Input::Picked {
        target: json!({"window": "Notes", "class": "obsidian", "project": null}),
        requester: Some("firefox".into()),
    });
    let list = uses(&inputs, &[], &chain, &terminals());
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].app.as_deref(), Some("Chromium"));
    assert_eq!(list[0].target.as_ref().unwrap()["window"], "Notes");
}

#[test]
fn unchanged_inputs_are_not_a_change() {
    let mut inputs = Inputs::default();
    assert!(inputs.take(Input::Pipewire(Some(vec![]))));
    assert!(!inputs.take(Input::Pipewire(Some(vec![]))));
    assert!(!inputs.take(Input::Sharing(false)));
    assert!(inputs.take(Input::Sharing(true)));
    assert!(inputs.take(Input::Windows));
}

#[test]
fn the_stream_folds_arrays_split_across_reads() {
    let mut stream = Stream::default();
    let first = br#"[{"id": 63, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {"media.class": "Audio/Source"}}}]"#;
    let second = br#"
[{"id": 91, "type": "PipeWire:Interface:Node", "info": {"state": "running", "props": {"media.class": "Stream/Input/Audio", "application.name": "Firefox"}}},
 {"id": 92, "type": "PipeWire:Interface:Link", "info": {"output-node-id": 63, "input-node-id": 91}}]
"#;
    let (a, b) = second.split_at(40);
    assert!(stream.feed(first).unwrap());
    assert_eq!(stream.graph.uses(), vec![]);
    assert!(!stream.feed(a).unwrap());
    assert!(stream.feed(b).unwrap());
    let uses = stream.graph.uses();
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0].app_name.as_deref(), Some("Firefox"));
    assert!(stream.buf.iter().all(u8::is_ascii_whitespace));
}

#[test]
fn unreadable_output_is_an_error_so_pw_dump_starts_again() {
    let mut stream = Stream::default();
    assert!(stream.feed(b"not json\n").is_err());
    // Mid-array, after a bad value: never read as if whole.
    let mut stream = Stream::default();
    assert!(stream.feed(br#"[{"id": 1, "info": nan}]"#).is_err());
}

#[tokio::test]
async fn unreadable_output_ends_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("pw-dump");
    std::fs::write(
        &program,
        "#!/bin/sh\necho '[{\"id\": 1, \"info\": nan}]'\nsleep 30\n",
    )
    .unwrap();
    let mut perms = std::fs::metadata(&program).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o755);
    std::fs::set_permissions(&program, perms).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        monitor(program.to_str().unwrap(), &tx, None),
    )
    .await
    .expect("returned without waiting for pw-dump to exit");
    assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn a_pick_survives_count_repeats_until_the_share_stops() {
    let mut inputs = Inputs::default();
    let pick = |inputs: &mut Inputs, what: &str| {
        inputs.take(Input::Picked {
            target: json!({ "screen": what }),
            requester: None,
        });
    };
    pick(&mut inputs, "DP-1");
    // A notification arrives before Hyprland says the share started.
    inputs.take(Input::Sharing(false));
    assert_eq!(inputs.picks.len(), 1);
    inputs.take(Input::Sharing(true));
    inputs.take(Input::Sharing(true));
    assert_eq!(inputs.picks.len(), 1);
    inputs.take(Input::Sharing(false));
    assert!(inputs.picks.is_empty());

    // A pick that never became a share is replaced by the next.
    pick(&mut inputs, "DP-1");
    pick(&mut inputs, "DP-2");
    assert_eq!(inputs.picks, vec![(json!({"screen": "DP-2"}), None)]);
    // While sharing, a second pick adds a second share.
    inputs.take(Input::Sharing(true));
    pick(&mut inputs, "DP-3");
    assert_eq!(inputs.picks.len(), 2);
}

#[tokio::test]
async fn run_publishes_the_part() {
    let hub = Arc::new(StateHub::new());
    let (tx, rx) = mpsc::unbounded_channel();
    let windows: Windows = Arc::new(|| {
        Box::pin(async { vec![window(i64::from(std::process::id()), "firefox", Some(7))] })
    });
    let task = tokio::spawn(run(hub.clone(), rx, windows, terminals()));
    let capture = || hub.snapshot().parts.get("capture").cloned();
    tx.send(Input::Pipewire(Some(vec![Found {
        kind: Kind::Mic,
        pid: Some(std::process::id()),
        app_name: None,
        binary: None,
        device: Some("Built-in".into()),
        muted: false,
    }])))
    .unwrap();
    for _ in 0..100 {
        if capture().is_some_and(|c| c["uses"].as_array().is_some_and(|u| !u.is_empty())) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        capture().unwrap(),
        json!({
            "uses": [{"kind": "mic", "app": "Firefox", "class": "firefox", "project": 7,
                      "device": "Built-in", "muted": false, "target": null, "recording": null}],
            "sources": {"pipewire": true, "cameras": false},
        })
    );
    drop(tx);
    task.await.unwrap();
}

#[tokio::test]
async fn follow_state_reads_the_share_count() {
    let hub = Arc::new(StateHub::new());
    hub.set("notifications", json!({"sharing": true}));
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(follow_state(hub.clone(), tx));
    assert!(matches!(rx.recv().await, Some(Input::Sharing(true))));
    hub.set("projects", json!([]));
    assert!(matches!(rx.recv().await, Some(Input::Windows)));
    hub.set("notifications", json!({"sharing": false}));
    assert!(matches!(rx.recv().await, Some(Input::Sharing(false))));
}

// --- strata's own recording (#434) ---------------------------------------------

fn recording(pid: u32) -> Recording {
    Recording {
        pid: Some(pid),
        target: Some(json!({"region": "DP-1"})),
        started: 1_700_000_000_000,
    }
}

#[test]
fn the_recorders_screencast_is_strata_recording() {
    let mut inputs = Inputs {
        pipewire: Some(vec![Found {
            app_name: Some("gpu-screen-recorder".into()),
            binary: Some("gpu-screen-recorder".into()),
            ..found(Kind::Screen, 40, false)
        }]),
        ..Default::default()
    };
    inputs.take(Input::Sharing(true));
    assert!(inputs.take(Input::Recording(Some(recording(40)))));
    let list = uses(&inputs, &[], &chain, &terminals());
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].app.as_deref(), Some("strata"));
    assert_eq!(list[0].recording, Some(1_700_000_000_000));
    assert_eq!(list[0].target, Some(json!({"region": "DP-1"})));
    assert_eq!(list[0].to_json()["recording"], json!(1_700_000_000_000u64));
}

#[test]
fn a_recording_pipewire_does_not_show_is_still_listed_once() {
    let mut inputs = Inputs::default();
    inputs.take(Input::Recording(Some(recording(40))));
    let list = uses(&inputs, &[], &chain, &terminals());
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].app.as_deref(), Some("strata"));
    // Hyprland counts it too: still one, not an unnamed share beside it.
    inputs.take(Input::Sharing(true));
    assert_eq!(uses(&inputs, &[], &chain, &terminals()).len(), 1);
    // Stopped: gone.
    inputs.take(Input::Sharing(false));
    inputs.take(Input::Recording(None));
    assert_eq!(uses(&inputs, &[], &chain, &terminals()), vec![]);
}

#[test]
fn an_apps_share_beside_the_recording_keeps_its_own_target() {
    let mut inputs = Inputs {
        pipewire: Some(vec![
            Found {
                app_name: Some("Chromium".into()),
                binary: None,
                ..found(Kind::Screen, 9, false)
            },
            found(Kind::Screen, 40, false),
        ]),
        ..Default::default()
    };
    inputs.take(Input::Sharing(true));
    inputs.take(Input::Recording(Some(recording(40))));
    inputs.take(Input::Picked {
        target: json!({"screen": "DP-2"}),
        requester: Some("chromium".into()),
    });
    let list = uses(&inputs, &[], &chain, &terminals());
    assert_eq!(list.len(), 2, "{list:?}");
    let chromium = list
        .iter()
        .find(|u| u.app.as_deref() == Some("Chromium"))
        .unwrap();
    assert_eq!(chromium.target, Some(json!({"screen": "DP-2"})));
    let ours = list.iter().find(|u| u.recording.is_some()).unwrap();
    assert_eq!(ours.target, Some(json!({"region": "DP-1"})));
}
