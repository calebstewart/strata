//! The agent service against a fake `/proc` and an in-memory or temporary
//! database.

use serde_json::json;

use super::*;
use crate::rpc::Registry;

struct Fixture {
    proc_root: tempfile::TempDir,
    db: tempfile::TempDir,
    hub: Arc<StateHub>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            proc_root: tempfile::tempdir().unwrap(),
            db: tempfile::tempdir().unwrap(),
            hub: Arc::new(StateHub::new()),
        }
    }

    /// Calling this again is a daemon restart (same database).
    fn service(&self) -> Arc<AgentService> {
        let store = Store::open(&self.db.path().join("core.sqlite")).unwrap();
        AgentService::new(
            store,
            self.hub.clone(),
            Adapters::builtin(),
            self.proc_root.path(),
        )
    }

    /// A process in the fake `/proc`, with a command name that has the
    /// characters that break naive parsing.
    fn process(&self, pid: i64, start: u64) {
        let dir = self.proc_root.path().join(pid.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        // Fields from 3 (state) on; starttime is field 22.
        let mut fields = vec!["0".to_owned(); 50];
        fields[0] = "S".into();
        fields[22 - 3] = start.to_string();
        std::fs::write(
            dir.join("stat"),
            format!("{pid} (claude) x) {}", fields.join(" ")),
        )
        .unwrap();
    }

    fn kill(&self, pid: i64) {
        std::fs::remove_dir_all(self.proc_root.path().join(pid.to_string())).unwrap();
    }

    fn agents(&self) -> Value {
        self.hub.snapshot().parts["agents"].clone()
    }
}

fn hook(event: &str, extra: Value) -> Value {
    let mut payload = json!({
        "session_id": "s1",
        "transcript_path": "/home/me/.claude/projects/x/s1.jsonl",
        "cwd": "/home/me/src/strata",
        "permission_mode": "default",
        "hook_event_name": event,
    });
    if let (Some(p), Some(e)) = (payload.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    payload
}

#[test]
fn the_part_exists_before_any_agent() {
    let f = Fixture::new();
    let _service = f.service();
    assert_eq!(f.agents(), json!([]));
}

#[test]
fn events_build_the_agents_part() {
    let f = Fixture::new();
    let service = f.service();
    service
        .ingest(
            "claude-code",
            &hook("SessionStart", json!({"source": "startup"})),
            None,
            1000,
        )
        .unwrap();
    let result = service
        .ingest(
            "claude-code",
            &hook(
                "PermissionRequest",
                json!({"tool_name": "Bash", "tool_input": {"command": "rm -r target"}}),
            ),
            None,
            2000,
        )
        .unwrap();
    assert_eq!(
        result,
        EventResult {
            agent: Some("claude-code:s1".into()),
            state: Some(AgentState::NeedsPermission)
        }
    );
    let agents = f.agents();
    let a = &agents[0];
    assert_eq!(a["id"], "claude-code:s1");
    assert_eq!(a["name"], "strata");
    assert_eq!(a["state"], "needs_permission");
    assert_eq!(a["detail"], "Bash: rm -r target");
    assert_eq!(a["updatedAt"], 2000);
    assert_eq!(a["startedAt"], 1000);
    assert_eq!(a["project"], Value::Null);
    assert_eq!(a["adapterLabel"], "Claude Code");
    assert_eq!(a["ended"], false);

    // The session ends: the agent is forgotten.
    service
        .ingest(
            "claude-code",
            &hook("SessionEnd", json!({"reason": "other"})),
            None,
            3000,
        )
        .unwrap();
    assert_eq!(f.agents(), json!([]));
    assert!(f.service().list().is_empty(), "the row is deleted too");
}

#[test]
fn agents_link_to_projects_including_worktrees() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("strata");
    let wt = dir.path().join("wt/feature");
    std::fs::create_dir_all(main.join(".git/worktrees/feature")).unwrap();
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::write(main.join(".git/worktrees/feature/commondir"), "../..").unwrap();
    std::fs::write(
        wt.join(".git"),
        format!("gitdir: {}/.git/worktrees/feature", main.display()),
    )
    .unwrap();

    let service = f.service();
    let wt_cwd = wt.to_string_lossy().into_owned();
    service
        .ingest(
            "claude-code",
            &hook("UserPromptSubmit", json!({"prompt": "go", "cwd": wt_cwd})),
            None,
            1,
        )
        .unwrap();
    assert_eq!(f.agents()[0]["project"], Value::Null);

    // The project appears (opened after the agent started): the agent is
    // relinked.
    let project = json!([{
        "id": 7, "name": "strata", "path": main.canonicalize().unwrap(),
        "workspace": "strata", "open": true, "active": true,
        "windows": 0, "terminals": 0, "lastOpenedAt": null
    }]);
    service.set_projects(Some(&project));
    let a = &f.agents()[0];
    assert_eq!(a["project"], "7");
    assert_eq!(a["projectId"], 7);
    assert_eq!(a["projectName"], "strata");
    assert_eq!(a["name"], "feature");
}

#[test]
fn agents_survive_a_restart() {
    let f = Fixture::new();
    f.process(4242, 99);
    let service = f.service();
    service
        .ingest(
            "claude-code",
            &hook("UserPromptSubmit", json!({"prompt": "hi"})),
            Some(4242),
            1,
        )
        .unwrap();
    drop(service);

    let service = f.service();
    let list = service.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].state, AgentState::Running);
    assert_eq!(list[0].pid, Some(4242));
    assert_eq!(list[0].detail.as_deref(), Some("hi"));
}

#[test]
fn dead_processes_are_swept() {
    let f = Fixture::new();
    let service = f.service();
    let mut transitions = service.subscribe();

    // Two sessions: one mid-turn, one finished.
    f.process(100, 5);
    f.process(200, 6);
    let busy = hook(
        "UserPromptSubmit",
        json!({"session_id": "busy", "prompt": "x"}),
    );
    let done = hook(
        "Stop",
        json!({"session_id": "done", "last_assistant_message": "ok"}),
    );
    service.ingest("claude-code", &busy, Some(100), 1).unwrap();
    service.ingest("claude-code", &done, Some(200), 2).unwrap();
    service.sweep(3);
    assert_eq!(service.list().len(), 2, "both processes live");

    // Both die; pid 200 is reused by an unrelated process.
    f.kill(100);
    f.kill(200);
    f.process(200, 777);
    service.sweep(10);
    let list = service.list();
    assert_eq!(list.len(), 1, "the finished one is forgotten: {list:?}");
    assert_eq!(list[0].id, "claude-code:busy");
    assert_eq!(list[0].state, AgentState::Failed);
    assert!(list[0].ended);

    // Shown for a while, then forgotten.
    service.sweep(10 + ENDED_RETENTION_MS - 1);
    assert_eq!(service.list().len(), 1);
    service.sweep(10 + ENDED_RETENTION_MS);
    assert!(service.list().is_empty());

    let seen: Vec<(String, Option<AgentState>, Option<AgentState>)> =
        std::iter::from_fn(|| transitions.try_recv().ok())
            .map(|t| (t.agent.session, t.from, t.to))
            .collect();
    use AgentState::*;
    assert_eq!(
        seen,
        vec![
            ("busy".into(), None, Some(Running)),
            ("done".into(), None, Some(Done)),
            ("busy".into(), Some(Running), Some(Failed)),
            ("done".into(), Some(Done), None),
            ("busy".into(), Some(Failed), None),
        ]
    );
}

#[test]
fn silent_agents_without_a_process_expire() {
    let f = Fixture::new();
    let service = f.service();
    service
        .ingest("claude-code", &hook("Stop", json!({})), None, 0)
        .unwrap();
    service.sweep(SILENT_EXPIRY_MS - 1);
    assert_eq!(service.list().len(), 1);
    service.sweep(SILENT_EXPIRY_MS);
    assert!(service.list().is_empty());
}

#[test]
fn ignored_events_create_nothing_and_bad_ones_are_refused() {
    let f = Fixture::new();
    let service = f.service();
    let ignored = hook("Notification", json!({"notification_type": "auth_success"}));
    assert_eq!(
        service.ingest("claude-code", &ignored, None, 1).unwrap(),
        EventResult {
            agent: None,
            state: None
        }
    );
    assert!(service.list().is_empty());
    let err = service
        .ingest("codex", &hook("Stop", json!({})), None, 1)
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    assert!(err.message.contains("claude-code"), "{}", err.message);
    let err = service
        .ingest("claude-code", &json!({"hook_event_name": "Stop"}), None, 1)
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
}

#[tokio::test]
async fn methods() {
    let f = Fixture::new();
    let service = f.service();
    let mut registry = Registry::new();
    rpc::register(&mut registry, service);

    let reply = registry
        .call(
            "agent.event",
            json!({"adapter": "claude-code", "payload": hook("Stop", json!({}))}),
        )
        .await
        .unwrap();
    assert_eq!(reply, json!({"agent": "claude-code:s1", "state": "done"}));
    let list = registry.call("agent.list", Value::Null).await.unwrap();
    assert_eq!(list[0]["state"], "done");

    let err = registry
        .call(
            "agent.event",
            json!({"adapter": "claude-code", "payload": "x"}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);

    registry
        .call("agent.forget", json!({"id": "claude-code:s1"}))
        .await
        .unwrap();
    let err = registry
        .call("agent.forget", json!({"id": "claude-code:s1"}))
        .await
        .unwrap_err();
    assert_eq!(err.code, strata_ipc::codes::NOT_FOUND);
    assert_eq!(f.agents(), json!([]));
}

#[test]
fn agent_count_and_field_sizes_are_bounded() {
    let f = Fixture::new();
    let service = f.service();
    let start = |session: String| hook("SessionStart", json!({"session_id": session}));
    for i in 0..MAX_AGENTS {
        service
            .ingest("claude-code", &start(format!("s{i}")), None, 1)
            .unwrap();
    }
    // A new session is refused, a known one still reports and can end.
    assert!(service
        .ingest("claude-code", &start("one-too-many".into()), None, 2)
        .is_err());
    assert!(service
        .ingest(
            "claude-code",
            &hook("UserPromptSubmit", json!({"session_id": "s0"})),
            None,
            2
        )
        .is_ok());
    service
        .ingest(
            "claude-code",
            &hook("SessionEnd", json!({"session_id": "s0"})),
            None,
            3,
        )
        .unwrap();
    assert!(service
        .ingest("claude-code", &start("one-too-many".into()), None, 4)
        .is_ok());
    assert_eq!(service.list().len(), MAX_AGENTS);

    let f = Fixture::new();
    let service = f.service();
    assert!(service
        .ingest("claude-code", &start("x".repeat(1000)), None, 1)
        .is_err());
    assert!(service
        .ingest(
            "claude-code",
            &hook(
                "SessionStart",
                json!({"cwd": format!("/{}", "d".repeat(5000))})
            ),
            None,
            1
        )
        .is_err());
    assert_eq!(service.list().len(), 0);
}
