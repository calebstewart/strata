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

/// Runs git in `dir` for a test, apart from the user's own git config.
fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A scratch repository `<tmp>/proj` with one commit on `main`. Returns
/// the directory holding it (which also gets `proj-wt`) and its path.
fn scratch_repo() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap().join("proj");
    std::fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "--quiet", "--initial-branch", "main"]);
    std::fs::write(repo.join("README"), "hello\n").unwrap();
    run_git(&repo, &["add", "README"]);
    run_git(&repo, &["commit", "--quiet", "--message", "init"]);
    (dir, repo.to_str().unwrap().to_owned())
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

// ---- Hosted agents (the agent host) ----

use host::{HostConnection, HostedSession, HOST_GRACE_MS};
use strata_ipc::codes;

/// The agent host, faked: records what strata-core asks of it and answers
/// every request with `{}` (or the error it was told to give).
#[derive(Default)]
struct FakeHost {
    calls: Mutex<Vec<(String, Value)>>,
    fail: Mutex<Option<RpcError>>,
}

impl FakeHost {
    fn calls(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    fn methods(&self) -> Vec<String> {
        self.calls().into_iter().map(|(m, _)| m).collect()
    }
}

impl HostConnection for FakeHost {
    fn call(&self, method: &'static str, params: Value) -> crate::rpc::HandlerFuture {
        self.calls.lock().unwrap().push((method.to_owned(), params));
        let result = match self.fail.lock().unwrap().clone() {
            Some(err) => Err(err),
            None => Ok(json!({})),
        };
        Box::pin(async move { result })
    }
}

fn attach(
    service: &AgentService,
    sessions: Vec<HostedSession>,
) -> (Arc<FakeHost>, u64, Vec<String>) {
    let host = Arc::new(FakeHost::default());
    let (generation, orphans) = service
        .host_attach(host.clone(), sessions, now_ms())
        .unwrap();
    (host, generation, orphans)
}

fn session(session: &str, busy: bool, last_result: Option<Value>) -> HostedSession {
    serde_json::from_value(json!({"session": session, "busy": busy, "lastResult": last_result}))
        .unwrap()
}

fn sdk_turn() -> Vec<Value> {
    include_str!("fixtures/agent-sdk/turn.jsonl")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn state_of(service: &AgentService, id: &str) -> (String, Option<String>) {
    let info = service.list().into_iter().find(|a| a.id == id).unwrap();
    (info.state.as_str().to_owned(), info.detail)
}

#[tokio::test]
async fn a_hosted_agent_is_spawned_prompted_and_stopped() {
    let f = Fixture::new();
    let service = f.service();
    let (_dir, cwd) = scratch_repo();

    let err = service
        .spawn(cwd.clone(), Some("fix the bug".into()), None)
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::AGENT_HOST_UNAVAILABLE);
    let (host, _, _) = attach(&service, vec![]);
    let err = service
        .spawn("relative".into(), None, None)
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::INVALID_PARAMS);

    let spawned = service
        .spawn(cwd.clone(), Some("fix the bug\nthoroughly".into()), None)
        .await
        .unwrap();
    let id = spawned.agent.clone();
    assert_eq!(id, format!("claude-code:{}", spawned.session));
    assert_eq!(
        host.calls(),
        [(
            "agent.host.spawn".to_owned(),
            json!({"session": spawned.session, "cwd": format!("{cwd}-wt/fix-the-bug"), "prompt": "fix the bug\nthoroughly", "resume": false})
        )]
    );
    let part = &f.agents()[0];
    assert_eq!(part["hosted"], true);
    assert_eq!(part["state"], "running");
    assert_eq!(part["detail"], "fix the bug");
    assert_eq!(part["pid"], Value::Null);

    for message in sdk_turn() {
        service
            .host_message(&spawned.session, &message, 10)
            .unwrap();
    }
    assert_eq!(
        state_of(&service, &id),
        ("done".into(), Some("All 12 tests pass.".into()))
    );

    // The session's own hooks still fire; they change nothing, not even
    // when the session ends.
    let payload = |event: &str| hook(event, json!({"session_id": spawned.session}));
    for event in ["UserPromptSubmit", "PreToolUse", "Stop", "SessionEnd"] {
        let reply = service
            .ingest("claude-code", &payload(event), Some(1), 11)
            .unwrap();
        assert_eq!(reply.state, Some(AgentState::Done), "{event}");
    }
    assert_eq!(service.list().len(), 1);

    // A follow-up goes to the open session; an interrupt ends the turn.
    service.prompt(&id, "now the docs".into()).await.unwrap();
    assert_eq!(
        host.calls(),
        [(
            "agent.host.prompt".to_owned(),
            json!({"session": spawned.session, "prompt": "now the docs"})
        )]
    );
    assert_eq!(
        state_of(&service, &id),
        ("running".into(), Some("now the docs".into()))
    );
    service.interrupt(&id).await.unwrap();
    assert_eq!(host.methods(), ["agent.host.interrupt"]);
    assert_eq!(state_of(&service, &id).0, "idle");

    // Stopped, the session closes; the next prompt resumes it.
    service.stop(&id).await.unwrap();
    assert_eq!(host.methods(), ["agent.host.stop"]);
    service.prompt(&id, "carry on".into()).await.unwrap();
    let calls = host.calls();
    assert_eq!(calls[0].0, "agent.host.spawn");
    assert_eq!(calls[0].1["resume"], true);
    assert_eq!(calls[0].1["prompt"], "carry on");

    // Forgetting it stops its session too.
    service.forget_agent(&id).await.unwrap();
    assert_eq!(host.methods(), ["agent.host.stop"]);
    assert_eq!(f.agents(), json!([]));
}

#[tokio::test]
async fn hosted_methods_refuse_terminal_agents_and_failed_spawns_leave_nothing() {
    let f = Fixture::new();
    let service = f.service();
    let (host, _, _) = attach(&service, vec![]);
    service
        .ingest("claude-code", &hook("UserPromptSubmit", json!({})), None, 1)
        .unwrap();
    let err = service
        .prompt("claude-code:s1", "hi".into())
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::INVALID_PARAMS);
    let err = service.stop("claude-code:nope").await.unwrap_err();
    assert_eq!(err.code, codes::NOT_FOUND);
    let err = service.host_message("s1", &json!({"type": "system", "subtype": "init"}), 2);
    assert_eq!(err.unwrap_err().code, codes::INVALID_PARAMS);
    assert!(host.calls().is_empty());

    *host.fail.lock().unwrap() = Some(RpcError::internal("claude: not found"));
    let (_dir, repo) = scratch_repo();
    let err = service
        .spawn(repo.clone(), Some("hi".into()), None)
        .await
        .unwrap_err();
    assert_eq!(err.message, "claude: not found");
    assert_eq!(service.list().len(), 1, "only the terminal agent");
    // Its worktree and branch went with it.
    assert!(service.worktrees().is_empty());
    assert!(!Path::new(&format!("{repo}-wt")).exists());
    assert_eq!(run_git(Path::new(&repo), &["branch", "--list", "hi"]), "");
}

/// Spawns a hosted agent mid-turn and one that finished, then restarts the
/// daemon: both are back, waiting for the host to attach.
async fn two_hosted_agents(f: &Fixture) -> (String, String, tempfile::TempDir) {
    let service = f.service();
    let (_host, _, _) = attach(&service, vec![]);
    let (dir, repo) = scratch_repo();
    let busy = service
        .spawn(repo.clone(), Some("work".into()), None)
        .await
        .unwrap();
    let done = service
        .spawn(repo, Some("quick".into()), None)
        .await
        .unwrap();
    service
        .host_message(&done.session, &sdk_turn()[6], 5)
        .unwrap();
    (busy.session, done.session, dir)
}

#[tokio::test]
async fn a_daemon_restart_catches_up_from_the_host() {
    let f = Fixture::new();
    let (busy, done, _repo) = two_hosted_agents(&f).await;
    let service = f.service();
    let busy_id = format!("claude-code:{busy}");
    let done_id = format!("claude-code:{done}");
    assert_eq!(state_of(&service, &busy_id).0, "running");
    assert_eq!(f.agents()[0]["hosted"], true);

    // The busy one finished while the daemon was down; the other started a
    // new turn. A session the daemon never heard of is to be stopped.
    let result = sdk_turn()[6].clone();
    let (_host, _, orphans) = attach(
        &service,
        vec![
            session(&busy, false, Some(result)),
            session(&done, true, None),
            session("stray", true, None),
        ],
    );
    assert_eq!(orphans, ["stray"]);
    assert_eq!(
        state_of(&service, &busy_id),
        ("done".into(), Some("All 12 tests pass.".into()))
    );
    assert_eq!(state_of(&service, &done_id).0, "running");
}

#[tokio::test]
async fn a_host_restart_fails_the_turns_it_lost() {
    let f = Fixture::new();
    let (busy, done, _repo) = two_hosted_agents(&f).await;
    let service = f.service();
    let (host, generation, _) = attach(
        &service,
        vec![session(&busy, true, None), session(&done, false, None)],
    );
    let busy_id = format!("claude-code:{busy}");

    // Gone, then back within the grace period: nothing lost.
    service.host_detach(generation, now_ms());
    service.sweep(now_ms() + 1000);
    assert_eq!(state_of(&service, &busy_id).0, "running");
    // A second host is refused while one is attached.
    let (_, generation, _) = attach(&service, vec![session(&busy, true, None)]);
    assert!(service.host_attach(host.clone(), vec![], now_ms()).is_err());

    // It died and came back without its sessions.
    service.host_detach(generation, now_ms());
    // A stale detach does not undo the new attachment.
    attach(&service, vec![]);
    service.host_detach(generation, now_ms());
    let (state, detail) = state_of(&service, &busy_id);
    assert_eq!(state, "failed");
    assert!(detail.unwrap().contains("lost this session"));
    assert_eq!(state_of(&service, &format!("claude-code:{done}")).0, "done");
    // Failed hosted agents stay: they are not swept like dead terminals.
    service.sweep(now_ms() + SILENT_EXPIRY_MS + ENDED_RETENTION_MS);
    assert_eq!(service.list().len(), 2);
}

#[tokio::test]
async fn without_a_host_turns_fail_after_the_grace_period() {
    let f = Fixture::new();
    let (busy, _, _repo) = two_hosted_agents(&f).await;
    let service = f.service();
    let busy_id = format!("claude-code:{busy}");
    // Nothing can be asked of it meanwhile; it can still be forgotten.
    for err in [
        service.stop(&busy_id).await.unwrap_err(),
        service.interrupt(&busy_id).await.unwrap_err(),
        service.prompt(&busy_id, "hi".into()).await.unwrap_err(),
    ] {
        assert_eq!(err.code, codes::AGENT_HOST_UNAVAILABLE);
    }
    service.sweep(now_ms() + 1000);
    assert_eq!(state_of(&service, &busy_id).0, "running");
    service.sweep(now_ms() + HOST_GRACE_MS + 1000);
    assert_eq!(state_of(&service, &busy_id).0, "failed");
    service.forget_agent(&busy_id).await.unwrap();
    assert_eq!(service.list().len(), 1);
}

#[tokio::test]
async fn a_session_that_closes_mid_turn_fails() {
    let f = Fixture::new();
    let service = f.service();
    let (host, _, _) = attach(&service, vec![]);
    let (_dir, repo) = scratch_repo();
    let spawned = service.spawn(repo, Some("go".into()), None).await.unwrap();
    host.calls();
    service
        .host_closed(
            &spawned.session,
            Some("Claude Code exited with status 1".into()),
            3,
        )
        .unwrap();
    assert_eq!(
        state_of(&service, &spawned.agent),
        (
            "failed".into(),
            Some("Claude Code exited with status 1".into())
        )
    );
    // Closed, so a prompt starts it again rather than asking an open one.
    service
        .prompt(&spawned.agent, "again".into())
        .await
        .unwrap();
    assert_eq!(host.calls()[0].1["resume"], true);
}

#[tokio::test]
async fn host_methods() {
    let f = Fixture::new();
    let service = f.service();
    let mut registry = Registry::new();
    rpc::register(&mut registry, service.clone());
    // Attaching needs a connection to call back.
    let err = registry
        .call("agent.host.attach", json!({"sessions": []}))
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::INVALID_PARAMS);
    let err = registry
        .call("agent.spawn", json!({"cwd": "/", "prompt": "hi"}))
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::AGENT_HOST_UNAVAILABLE);
    let err = registry
        .call("agent.host.message", json!({"session": "x", "message": {}}))
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::NOT_FOUND);

    attach(&service, vec![]);
    let (_dir, repo) = scratch_repo();
    let spawned = registry
        .call(
            "agent.spawn",
            json!({"cwd": repo, "prompt": "hi", "name": "feature"}),
        )
        .await
        .unwrap();
    assert_eq!(spawned["worktree"], format!("{repo}-wt/feature"));
    assert_eq!(spawned["branch"], "feature");
    let session = spawned["session"].as_str().unwrap();
    let reply = registry
        .call(
            "agent.host.message",
            json!({"session": session, "message": sdk_turn()[6]}),
        )
        .await
        .unwrap();
    assert_eq!(reply["state"], "done");
    registry
        .call("agent.host.closed", json!({"session": session}))
        .await
        .unwrap();
    for method in ["agent.interrupt", "agent.stop"] {
        registry
            .call(method, json!({"id": spawned["agent"]}))
            .await
            .unwrap();
    }
    let trees = registry.call("agent.worktrees", Value::Null).await.unwrap();
    assert_eq!(trees[0]["agent"], spawned["agent"]);
    assert_eq!(trees[0]["orphaned"], false);
    registry
        .call("agent.discard", json!({"id": spawned["agent"]}))
        .await
        .unwrap();
    let err = registry
        .call("agent.discard", json!({"id": spawned["agent"]}))
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::NOT_FOUND);
}

/// The branch checked out in `dir`, and the commit it is on.
fn checkout(dir: &str) -> (String, String) {
    let dir = Path::new(dir);
    (
        run_git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]),
        run_git(dir, &["rev-parse", "HEAD"]),
    )
}

#[tokio::test]
async fn two_agents_work_in_separate_worktrees_and_discarding_one_removes_only_its_own() {
    let f = Fixture::new();
    let service = f.service();
    let (host, _, _) = attach(&service, vec![]);
    let (_dir, repo) = scratch_repo();
    let head = run_git(Path::new(&repo), &["rev-parse", "HEAD"]);

    // The same prompt twice: the second name gets a suffix. Spawning from
    // a subdirectory still branches the whole repository.
    std::fs::create_dir(format!("{repo}/sub")).unwrap();
    let a = service
        .spawn(repo.clone(), Some("Fix the bug".into()), None)
        .await
        .unwrap();
    let b = service
        .spawn(format!("{repo}/sub"), Some("fix the bug!".into()), None)
        .await
        .unwrap();
    assert_eq!(a.worktree, format!("{repo}-wt/fix-the-bug"));
    assert_eq!(b.worktree, format!("{repo}-wt/fix-the-bug-2"));
    assert_eq!(checkout(&a.worktree), ("fix-the-bug".into(), head.clone()));
    assert_eq!(
        checkout(&b.worktree),
        ("fix-the-bug-2".into(), head.clone())
    );
    let cwds: Vec<String> = host
        .calls()
        .into_iter()
        .map(|(_, p)| p["cwd"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(cwds, [a.worktree.clone(), b.worktree.clone()]);
    let part = f.agents();
    assert_eq!(part[0]["name"], "fix-the-bug");
    assert_eq!(part[0]["worktree"], a.worktree);
    assert_eq!(part[1]["branch"], "fix-the-bug-2");

    // Names already used by a branch or a directory are skipped; a name
    // asked for is used as it is, or refused.
    run_git(Path::new(&repo), &["branch", "taken"]);
    std::fs::create_dir_all(format!("{repo}-wt/stray")).unwrap();
    for (prompt, expected) in [("taken", "taken-2"), ("stray", "stray-2")] {
        let c = service
            .spawn(repo.clone(), Some(prompt.into()), None)
            .await
            .unwrap();
        assert_eq!(c.branch, expected);
        service.discard(&c.agent).await.unwrap();
    }
    for name in [
        "fix-the-bug",
        "taken",
        "stray",
        "../escape",
        "a b",
        "x.lock",
    ] {
        let err = service
            .spawn(repo.clone(), None, Some(name.into()))
            .await
            .unwrap_err();
        assert_eq!(err.code, codes::INVALID_PARAMS, "{name}");
    }
    let named = service
        .spawn(repo.clone(), None, Some("Mine_1.0".into()))
        .await
        .unwrap();
    assert_eq!(named.branch, "Mine_1.0");
    host.calls();

    // Each agent's work stays in its worktree.
    std::fs::write(format!("{}/scratch.txt", a.worktree), "a\n").unwrap();
    std::fs::write(format!("{}/README", b.worktree), "b\n").unwrap();
    run_git(Path::new(&b.worktree), &["commit", "-qam", "b's work"]);

    // Discarding A stops it and removes its worktree and branch, whatever
    // is in it; B and the checkout are untouched.
    service.discard(&a.agent).await.unwrap();
    assert_eq!(host.methods(), ["agent.host.stop"]);
    assert!(!Path::new(&a.worktree).exists());
    let branches = run_git(Path::new(&repo), &["branch", "--format=%(refname:short)"]);
    assert_eq!(
        branches.lines().collect::<Vec<_>>(),
        ["Mine_1.0", "fix-the-bug-2", "main", "taken"]
    );
    assert_eq!(
        std::fs::read_to_string(format!("{}/README", b.worktree)).unwrap(),
        "b\n"
    );
    assert_eq!(run_git(Path::new(&repo), &["status", "--porcelain"]), "");
    assert_eq!(checkout(&repo), ("main".into(), head));
    let ids: Vec<String> = service.list().into_iter().map(|a| a.id).collect();
    assert_eq!(ids, [b.agent.clone(), named.agent.clone()]);
    assert_eq!(service.worktrees().len(), 2);
}

#[tokio::test]
async fn spawning_needs_a_repository_with_a_commit() {
    let f = Fixture::new();
    let service = f.service();
    let (host, _, _) = attach(&service, vec![]);
    let plain = tempfile::tempdir().unwrap();
    let empty = tempfile::tempdir().unwrap();
    run_git(empty.path(), &["init", "--quiet"]);
    for dir in [plain.path(), empty.path()] {
        let err = service
            .spawn(dir.to_str().unwrap().into(), Some("hi".into()), None)
            .await
            .unwrap_err();
        assert_eq!(err.code, codes::INVALID_PARAMS, "{}", err.message);
    }
    assert!(host.calls().is_empty());
    assert!(service.list().is_empty());
}

#[tokio::test]
async fn worktrees_outlive_their_agents_and_are_reported() {
    let f = Fixture::new();
    let service = f.service();
    let (_host, _, _) = attach(&service, vec![]);
    let (_dir, repo) = scratch_repo();
    let done = service
        .spawn(repo.clone(), Some("done".into()), None)
        .await
        .unwrap();
    let failed = service
        .spawn(repo.clone(), Some("failed".into()), None)
        .await
        .unwrap();
    service
        .host_message(&done.session, &sdk_turn()[6], 5)
        .unwrap();
    service
        .host_closed(&failed.session, Some("exit 1".into()), 6)
        .unwrap();
    assert_eq!(state_of(&service, &done.agent).0, "done");
    assert_eq!(state_of(&service, &failed.agent).0, "failed");
    assert!(Path::new(&done.worktree).is_dir());
    assert!(Path::new(&failed.worktree).is_dir());

    // Forgotten, an agent leaves its worktree behind, reported as such,
    // also after a restart.
    service.forget_agent(&done.agent).await.unwrap();
    assert!(Path::new(&done.worktree).is_dir());
    let service = f.service();
    let report: Vec<(String, bool, bool)> = service
        .worktrees()
        .into_iter()
        .map(|w| (w.worktree.branch, w.orphaned, w.missing))
        .collect();
    assert_eq!(
        report,
        [
            ("done".to_owned(), true, false),
            ("failed".to_owned(), false, false)
        ]
    );

    // Discarding the orphan removes it, even after its directory was
    // removed by hand.
    std::fs::remove_dir_all(&done.worktree).unwrap();
    assert!(service.worktrees()[0].missing);
    service.discard(&done.agent).await.unwrap();
    assert_eq!(run_git(Path::new(&repo), &["branch", "--list", "done"]), "");
    assert!(!run_git(Path::new(&repo), &["worktree", "list"]).contains("/done"));
    // Without a host, discarding still works: nothing of it runs.
    service.discard(&failed.agent).await.unwrap();
    assert!(service.worktrees().is_empty());
    assert!(service.list().is_empty());
    assert!(!Path::new(&format!("{repo}-wt")).exists());
}
