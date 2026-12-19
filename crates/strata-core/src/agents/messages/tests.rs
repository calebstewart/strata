//! The conversation read from transcripts. The service's side (subscribing,
//! following, restarts) is tested in `agents/tests.rs`.

use serde_json::json;

use super::transcript::{self, Locator};
use super::*;

/// A synthetic session: prompts, a reply, tool calls and results (one an
/// error with terminal colours), an interruption, a slash command and its
/// output, entries of other kinds, a helper's thread, bidi controls, a
/// block type from the future and a broken line.
const SESSION: &str = include_str!("../fixtures/claude-code/conversation/session.jsonl");

fn all(text: &str) -> Vec<Item> {
    text.lines()
        .enumerate()
        .flat_map(|(i, l)| transcript::items_at(l, i as u64, 0))
        .collect()
}

#[test]
fn a_transcript_reads_as_a_conversation() {
    let items: Vec<Value> = all(SESSION)
        .iter()
        .map(|i| serde_json::to_value(i).unwrap())
        .collect();
    let kinds: Vec<&str> = items.iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "prompt",
            "reply",
            "toolCall",
            "toolResult",
            "toolCall",
            "toolResult",
            "interrupted",
            "prompt",
            "prompt",
            "reply"
        ]
    );
    assert_eq!(
        items[0],
        json!({"id": "p1:0", "at": 1_797_238_801_000i64, "kind": "prompt", "text": "Run the tests and fix what fails.", "truncated": false})
    );
    assert_eq!(
        items[2],
        json!({"id": "a3:0", "at": 1_797_238_805_400i64, "kind": "toolCall", "toolUseId": "toolu_1", "tool": "Bash",
               "input": {"command": "make test", "description": "Run the tests"}, "summary": "Bash: make test", "truncated": false})
    );
    // Colours gone, the error kept.
    assert_eq!(items[3]["output"], "FAIL tests/it.rs\n1 failed, 11 passed");
    assert_eq!(items[3]["isError"], true);
    assert_eq!(items[5]["output"], "fn it() {}");
    assert_eq!(items[5]["isError"], false);
    assert_eq!(items[7]["text"], "/compact keep the test list");
    // The override that would show the text reversed is gone.
    assert_eq!(items[8]["text"], "Now explain it");
    assert_eq!(items[9]["text"], "The shared clock.");
}

#[test]
fn long_text_is_cut_and_marked() {
    let line = json!({"type": "user", "uuid": "u", "message": {"content": [
        {"type": "tool_result", "tool_use_id": "t", "content": "x".repeat(10_000)}
    ]}})
    .to_string();
    let item = serde_json::to_value(&transcript::items_at(&line, 0, 5)[0]).unwrap();
    assert_eq!(item["truncated"], true);
    assert_eq!(
        item["output"].as_str().unwrap().chars().count(),
        OUTPUT_MAX + 1
    );
    assert_eq!(item["at"], 5, "no timestamp: now");

    let line = json!({"type": "assistant", "message": {"content": [
        {"type": "tool_use", "id": "t", "name": "Write", "input": {"file_path": "/a", "content": "y".repeat(10_000)}}
    ]}})
    .to_string();
    let item = serde_json::to_value(&transcript::items_at(&line, 42, 0)[0]).unwrap();
    assert_eq!(item["id"], "line-42:0", "no uuid: the line's offset");
    assert_eq!(item["truncated"], true);
    assert_eq!(item["input"]["file_path"], "/a");
    assert_eq!(item["summary"], "Write: a");
}

#[test]
fn history_keeps_the_newest_and_counts_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    std::fs::write(&path, SESSION).unwrap();
    let len = SESSION.len() as u64;
    let (items, omitted) = transcript::history(&path, len, 3, 0);
    assert_eq!(omitted, 7);
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["c1:0", "p2:0", "a5:0"]);
    // Only what lies before `end`.
    let end = SESSION.find("{\"type\":\"user\",\"uuid\":\"r1\"").unwrap() as u64;
    let (items, omitted) = transcript::history(&path, end, 100, 0);
    assert_eq!((items.len(), omitted), (3, 0));

    let (items, omitted) = trim(transcript::history(&path, len, 100, 0).0, 0, 4);
    assert_eq!((items.len(), omitted), (4, 6));
    assert_eq!(items[3].id, "a5:0");
}

#[test]
fn a_tool_call_is_fetched_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let long = "z".repeat(20_000);
    let lines = [
        json!({"type": "assistant", "uuid": "a", "message": {"content": [
            {"type": "tool_use", "id": "toolu_9", "name": "Bash", "input": {"command": format!("echo {long}")}}]}}),
        json!({"type": "user", "uuid": "b", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "toolu_9", "content": format!("{long}\u{1b}[0m")}]}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(&path, format!("{SESSION}{text}")).unwrap();
    let full = transcript::full(&path, "toolu_9").unwrap().unwrap();
    assert_eq!(full.tool.as_deref(), Some("Bash"));
    assert_eq!(full.input["command"].as_str().unwrap().len(), 20_005);
    assert_eq!(full.output.as_deref(), Some(long.as_str()));
    assert!(!full.truncated);
    assert!(transcript::full(&path, "toolu_nope").unwrap().is_none());
    let error = transcript::full(&path, "toolu_1").unwrap().unwrap();
    assert!(error.is_error);
}

#[test]
fn transcripts_are_found_where_claude_code_keeps_them() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("claude");
    let session = "7d0c5f3a-1b2e-4c6d-8e9f-0a1b2c3d4e5f";
    let mut locator = Locator {
        session: session.into(),
        cwd: Some("/home/me/src/strata-wt/fix.it".into()),
        recorded: None,
        config_dirs: vec![config.clone()],
    };
    assert_eq!(locator.locate(true), None);
    let made = config.join("projects/-home-me-src-strata-wt-fix-it");
    std::fs::create_dir_all(&made).unwrap();
    std::fs::write(made.join(format!("{session}.jsonl")), "").unwrap();
    assert_eq!(
        locator.locate(false),
        Some(made.join(format!("{session}.jsonl")))
    );
    // Under another directory name: found by searching only.
    locator.cwd = Some("/elsewhere".into());
    assert_eq!(locator.locate(false), None);
    assert_eq!(
        locator.locate(true),
        Some(made.join(format!("{session}.jsonl")))
    );
    // A session id that is not a file name is never looked up.
    locator.session = "../../etc/x".into();
    assert_eq!(locator.locate(true), None);
    // What a hook named comes first.
    let named = dir.path().join("named.jsonl");
    std::fs::write(&named, "").unwrap();
    locator.recorded = Some(named.clone());
    assert_eq!(locator.locate(false), Some(named));
}

#[test]
fn results_carry_cost_and_tokens() {
    let message = json!({"type": "result", "subtype": "success", "is_error": false, "result": "All 12 tests pass.",
        "duration_ms": 5120, "num_turns": 2, "total_cost_usd": 0.0123, "uuid": "u6",
        "usage": {"input_tokens": 40, "output_tokens": 30, "cache_read_input_tokens": 900, "cache_creation_input_tokens": 70}});
    let item = serde_json::to_value(Item::result(&message, false, 7).unwrap()).unwrap();
    assert_eq!(
        item,
        json!({"id": "result:u6", "at": 7, "kind": "result", "subtype": "success", "isError": false,
               "text": "All 12 tests pass.", "truncated": false, "durationMs": 5120, "numTurns": 2,
               "costUsd": 0.0123, "inputTokens": 40, "outputTokens": 30, "cacheReadTokens": 900, "cacheWriteTokens": 70})
    );
    let failed = json!({"type": "result", "is_error": true, "errors": ["API error 500"]});
    let item = serde_json::to_value(Item::result(&failed, true, 7).unwrap()).unwrap();
    assert_eq!(
        (item["text"].clone(), item["truncated"].clone()),
        (json!("API error 500"), json!(true))
    );
    assert!(Item::result(&json!({"type": "assistant"}), false, 0).is_none());
}
