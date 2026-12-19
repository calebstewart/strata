//! Spend from SDK results and transcripts, against an in-memory or
//! temporary database and synthetic transcripts.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};

use super::transcript::parse_timestamp;
use super::*;
use crate::agents::adapter::Adapters;
use crate::agents::{now_ms, AgentService};
use crate::state::StateHub;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn at(s: &str) -> i64 {
    parse_timestamp(s).unwrap()
}

fn owner(agent: &str) -> Owner {
    Owner {
        agent: agent.into(),
        project: Some(1),
        project_name: Some("example".into()),
        name: "example".into(),
    }
}

fn result(uuid: &str, total: f64, model_usage: Value) -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "uuid": uuid,
           "total_cost_usd": total, "usage": {"input_tokens": 1, "output_tokens": 1},
           "model_usage": model_usage, "result": "ok", "terminal_reason": "completed"})
}

fn model_usage(input: i64, output: i64) -> Value {
    json!({"claude-opus-5-5": {"inputTokens": input, "outputTokens": output,
           "cacheReadInputTokens": 0, "cacheCreationInputTokens": 0, "costUSD": 0.0}})
}

fn total(spend: &Spend) -> Totals {
    spend.summary(0, Some("1970-01-01"), true).unwrap().totals
}

/// The synthetic transcript (and its subagent's) in a directory of its
/// own, as Claude Code lays them out.
fn transcript_dir() -> (tempfile::TempDir, std::path::PathBuf) {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/agents/fixtures/claude-code/transcript");
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("4b1d6c2e.jsonl");
    std::fs::copy(fixtures.join("session.jsonl"), &main).unwrap();
    let sub = dir.path().join("4b1d6c2e/subagents");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::copy(
        fixtures.join("session/subagents/agent-a1.jsonl"),
        sub.join("agent-a1.jsonl"),
    )
    .unwrap();
    (dir, main)
}

// What the fixture's responses cost at the table's prices.
/// msg_a1, Opus 5.5: 3 input, 20,000 1h cache writes, 120 output.
const A1: f64 = (3.0 * 4.0 + 20_000.0 * 8.0 + 120.0 * 20.0) / 1e6;
/// msg_a2, Opus 5.5: 2 input, 500 5m writes, 20,000 cache reads, 240 output.
const A2: f64 = (2.0 * 4.0 + 500.0 * 5.0 + 20_000.0 * 0.2 + 240.0 * 20.0) / 1e6;
/// msg_a3, Sonnet 5.5: 1,000 input, 50 output, one web search.
const A3: f64 = (1000.0 * 2.0 + 50.0 * 10.0) / 1e6 + 0.01;
/// msg_s1 (the subagent), Haiku 5.5: 4,000 input, 100 output.
const S1: f64 = (4000.0 * 0.1 + 100.0 * 0.5) / 1e6;

#[test]
fn hosted_turns_add_up_to_the_sdks_own_total() {
    let spend = Spend::new(Store::open_in_memory().unwrap());
    let o = owner("claude-code:h1");
    let now = at("2026-12-16T12:00:00Z");
    assert!(spend.record_result(&o, &result("r1", 0.25, model_usage(100, 10)), now));
    assert!(spend.record_result(&o, &result("r2", 0.75, model_usage(300, 40)), now));
    // The host's attach repeats the last result.
    assert!(!spend.record_result(&o, &result("r2", 0.75, model_usage(300, 40)), now));
    // A crash zeroes the totals; other messages carry none.
    assert!(!spend.record_result(&o, &result("r3", 0.0, json!({})), now));
    assert!(!spend.record_result(&o, &json!({"type": "assistant", "content": []}), now));
    let t = total(&spend);
    assert!(close(t.cost_usd, 0.75), "{t:?}");
    assert_eq!((t.input_tokens, t.output_tokens), (300, 40));

    // A resumed session whose Claude Code restored nothing starts over.
    assert!(spend.record_result(&o, &result("r4", 0.125, model_usage(50, 5)), now));
    let t = total(&spend);
    assert!(close(t.cost_usd, 0.875), "{t:?}");
    assert_eq!((t.input_tokens, t.output_tokens), (350, 45));

    // Without model_usage, a result's usage is that turn's alone.
    let o2 = owner("claude-code:h2");
    for (uuid, total) in [("a", 0.5), ("b", 1.0)] {
        let mut r = result(uuid, total, Value::Null);
        r["usage"] = json!({"input_tokens": 10, "output_tokens": 2});
        assert!(spend.record_result(&o2, &r, now));
    }
    let summary = spend.summary(now, None, true).unwrap();
    assert_eq!(summary.since, "2026-12-14", "the week starts on Monday");
    assert!(close(summary.totals.cost_usd, 1.875));
    let agents = summary.agents.unwrap();
    assert_eq!(agents[0].agent.as_deref(), Some("claude-code:h2"));
    assert!(close(agents[0].totals.cost_usd, 1.0));
    assert_eq!(agents[0].totals.input_tokens, 20);
    assert!(close(agents[1].totals.cost_usd, 0.875));
    // A week later it is all last week's.
    let next = spend
        .summary(at("2026-12-23T12:00:00Z"), None, false)
        .unwrap();
    assert_eq!(next.since, "2026-12-21");
    assert_eq!(next.totals, Totals::default());
}

#[test]
fn a_transcript_counts_each_response_once() {
    let db = tempfile::tempdir().unwrap();
    let store = Store::open(&db.path().join("core.sqlite")).unwrap();
    let spend = Spend::new(store.clone());
    let (_dir, path) = transcript_dir();
    let job = TranscriptJob {
        owner: owner("claude-code:t1"),
        path: path.clone(),
        last: false,
    };
    let now = at("2026-12-15T00:00:00Z");
    assert!(spend.count_transcript(&job, now));
    let t = total(&spend);
    assert!(close(t.cost_usd, A1 + A2 + A3 + S1), "{t:?}");
    assert_eq!(t.input_tokens, 3 + 2 + 1000 + 4000);
    assert_eq!(t.output_tokens, 120 + 240 + 50 + 100);
    assert_eq!(t.cache_read_tokens, 20_000);
    assert_eq!(t.cache_write_tokens, 20_500);

    // Nothing new: nothing counted.
    assert!(!spend.count_transcript(&job, now));
    // A daemon restart reads it all again, and counts nothing again.
    let restarted = Spend::new(store);
    assert!(!restarted.count_transcript(&job, now));

    // A new turn appended later counts.
    let line = r#"{"type":"assistant","timestamp":"2026-12-14T11:00:00.000Z","message":{"id":"msg_a4","model":"claude-opus-5-5","usage":{"input_tokens":0,"output_tokens":1000}}}"#;
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str(line);
    text.push('\n');
    std::fs::write(&path, text).unwrap();
    assert!(restarted.count_transcript(&job, now));
    assert!(close(total(&restarted).cost_usd, A1 + A2 + A3 + S1 + 0.02));

    let summary = restarted.summary(0, Some("2026-12-14"), false).unwrap();
    assert_eq!(summary.projects.len(), 1);
    assert_eq!(summary.projects[0].project_name.as_deref(), Some("example"));
    assert!(summary.estimate);
}

#[test]
fn old_entries_and_unknown_models_cost_nothing() {
    let spend = Spend::new(Store::open_in_memory().unwrap());
    let (_dir, path) = transcript_dir();
    let job = TranscriptJob {
        owner: owner("claude-code:t1"),
        path,
        last: true,
    };
    // Months later the whole transcript is past the horizon.
    assert!(!spend.count_transcript(&job, at("2027-06-01T00:00:00Z")));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    std::fs::write(
        &path,
        r#"{"type":"assistant","timestamp":"2026-12-14T11:00:00Z","message":{"id":"m1","model":"claude-opus-9","usage":{"input_tokens":7,"output_tokens":3}}}
"#,
    )
    .unwrap();
    let job = TranscriptJob { path, ..job };
    assert!(spend.count_transcript(&job, at("2026-12-15T00:00:00Z")));
    let t = total(&spend);
    assert_eq!((t.cost_usd, t.input_tokens, t.output_tokens), (0.0, 7, 3));
}

#[test]
fn a_session_handed_to_a_terminal_counts_no_turn_twice() {
    let spend = Spend::new(Store::open_in_memory().unwrap());
    let o = owner("claude-code:4b1d6c2e");
    // Hosted: the turns up to 09:30 cost what the SDK said, subagent
    // included.
    let sdk = 0.2;
    assert!(spend.record_result(
        &o,
        &result("r1", sdk, model_usage(5, 5)),
        at("2026-12-14T09:30:00Z")
    ));

    // Handed to a terminal: its transcript holds the hosted turns too.
    let (_dir, path) = transcript_dir();
    let job = TranscriptJob {
        owner: o.clone(),
        path,
        last: false,
    };
    assert!(spend.count_transcript(&job, at("2026-12-15T00:00:00Z")));
    assert!(
        close(total(&spend).cost_usd, sdk + A3),
        "only the terminal turn"
    );

    // And back to hosted: Claude Code's restored total includes the
    // terminal turn, which the transcript counted already.
    let restored = sdk + A3 + 0.05;
    assert!(spend.record_result(
        &o,
        &result("r2", restored, model_usage(9, 9)),
        at("2026-12-14T12:00:00Z")
    ));
    assert!(close(total(&spend).cost_usd, sdk + A3 + 0.05));
}

/// The service: a hook that ends a turn queues the transcript, and a hosted
/// agent's result is spend; a hosted agent's own hooks count nothing.
#[test]
fn the_service_counts_hooks_and_results() {
    let proc_root = tempfile::tempdir().unwrap();
    let hub = Arc::new(StateHub::new());
    let service = AgentService::new(
        Store::open_in_memory().unwrap(),
        hub.clone(),
        Adapters::builtin(),
        proc_root.path(),
    );
    assert_eq!(hub.snapshot().parts["spend"]["costUsd"], json!(0.0));
    assert_eq!(hub.snapshot().parts["spend"]["estimate"], json!(true));

    let (_dir, path) = transcript_dir();
    let hook = |event: &str| {
        json!({"session_id": "t1", "transcript_path": path.to_str().unwrap(),
               "cwd": "/home/me/src/example", "hook_event_name": event})
    };
    let now = at("2026-12-15T00:00:00Z");
    service
        .ingest("claude-code", &hook("UserPromptSubmit"), None, now)
        .unwrap();
    service.count_queued_spend(now);
    assert_eq!(
        total(&service.spend),
        Totals::default(),
        "mid-turn: not yet"
    );
    service
        .ingest("claude-code", &hook("Stop"), None, now)
        .unwrap();
    service.count_queued_spend(now);
    assert!(close(total(&service.spend).cost_usd, A1 + A2 + A3 + S1));
    let summary = service.spend_summary(Some("2026-12-01")).unwrap();
    let agents = summary.agents.unwrap();
    assert_eq!(agents[0].agent.as_deref(), Some("claude-code:t1"));
    assert_eq!(agents[0].name.as_deref(), Some("example"));
    assert!(service.spend_summary(Some("last week")).is_err());

    // A hosted agent: its result counts, its hooks do not.
    // (Made by hand: spawning needs a git repository and a host.)
    let session = "h1";
    let mut hosted = crate::agents::machine::Agent::new("claude-code", session, now);
    hosted.hosted = true;
    service
        .lock()
        .agents
        .insert(format!("claude-code:{session}"), hosted);
    let before = total(&service.spend).cost_usd;
    let week = || hub.snapshot().parts["spend"]["costUsd"].as_f64().unwrap();
    let week_before = week();
    let mut hosted_hook = hook("Stop");
    hosted_hook["session_id"] = json!(session);
    service
        .ingest("claude-code", &hosted_hook, None, now)
        .unwrap();
    service.count_queued_spend(now);
    assert!(close(total(&service.spend).cost_usd, before));
    service
        .host_message(session, &result("r1", 0.5, model_usage(1, 1)), now_ms())
        .unwrap();
    assert!(close(total(&service.spend).cost_usd, before + 0.5));
    // The part is this week's, which has the hosted turn just now.
    assert!(close(week(), week_before + 0.5));
}
