//! The conversation read from transcripts. The service's side (subscribing,
//! following, restarts) is tested in `agents/tests.rs`.

use serde_json::json;

use super::super::requests::KEEP_PLANNING;
use super::code::Calls;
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
        .flat_map(|(i, l)| transcript::items_at(l, i as u64, 0, &mut Default::default()))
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
            "notice",
            "prompt",
            "reply"
        ]
    );
    assert_eq!(
        items[0],
        json!({"id": "p1:0", "at": 1_797_238_801_000i64, "kind": "prompt", "text": "Run the tests and fix what fails.", "blocks": [{"type": "paragraph", "markup": "Run the tests and fix what fails."}],"truncated": false, "uuid": "p1"})
    );
    assert_eq!(
        items[2],
        json!({"id": "a3:0", "at": 1_797_238_805_400i64, "kind": "toolCall", "toolUseId": "toolu_1", "tool": "Bash",
               "input": {"command": "make test", "description": "Run the tests"}, "summary": "Bash: Run the tests", "truncated": false,
               "code": [{"field": "command", "lang": "sh", "spans": [[9, ""]]}]})
    );
    // Colours gone, the error kept.
    assert_eq!(items[3]["output"], "FAIL tests/it.rs\n1 failed, 11 passed");
    assert_eq!(items[3]["isError"], true);
    assert_eq!(items[5]["output"], "fn it() {}");
    assert_eq!(items[5]["isError"], false);
    assert_eq!(items[7]["text"], "/compact keep the test list");
    // The compaction's summary: one line, without Claude Code's opening
    // and its reminder.
    assert_eq!(items[8]["text"], "Conversation compacted");
    assert_eq!(items[8]["status"], "compacted");
    assert_eq!(
        items[8]["detail"],
        "Summary:\n1. Primary Request and Intent:\n   - Run the tests and fix what fails.\n\n2. Pending Tasks:\n   - Fix `tests/it.rs`."
    );
    assert!(items[8]["blocks"].as_array().is_some_and(|b| !b.is_empty()));
    // The override that would show the text reversed is gone.
    assert_eq!(items[9]["text"], "Now explain it");
    assert_eq!(items[10]["text"], "The shared clock.");
}

/// A compaction's summary is told by its marker, or, with none, by its
/// opening sentence right after a boundary; text like it anywhere else is
/// a prompt.
#[test]
fn a_compaction_summary_is_one_folded_line() {
    let opening = "This session is being continued from a previous conversation that ran out of context. The summary below covers the earlier portion of the conversation.";
    let boundary = json!({"type": "system", "subtype": "compact_boundary", "uuid": "b", "content": "Conversation compacted"});
    let summary = |marker: Option<bool>, text: &str| {
        let mut e =
            json!({"type": "user", "uuid": "s", "message": {"role": "user", "content": text}});
        if let Some(m) = marker {
            e["isCompactSummary"] = json!(m);
        }
        e
    };
    let read = |entries: &[Value]| -> Vec<Value> {
        let mut calls = Calls::default();
        entries
            .iter()
            .enumerate()
            .flat_map(|(n, e)| {
                transcript::items(&e.to_string(), &format!("line-{n}"), 0, &mut calls)
            })
            .map(|i| serde_json::to_value(i).unwrap())
            .collect()
    };
    let body = format!("{opening}\n\nSummary:\nAll done.");

    // Marked: a notice, with or without a boundary before it.
    let marked = read(&[summary(Some(true), &body)]);
    assert_eq!(marked.len(), 1);
    assert_eq!(marked[0]["kind"], "notice");
    assert_eq!(marked[0]["detail"], "Summary:\nAll done.");
    assert_eq!(marked[0]["truncated"], false);

    // Unmarked, right after a boundary: the same.
    let fallback = read(&[boundary.clone(), summary(None, &body)]);
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0]["kind"], "notice");

    // Typed by you: a prompt, with no boundary, after another entry, or
    // marked not a summary.
    let typed = summary(None, &body);
    let you = json!({"type": "user", "uuid": "y", "message": {"content": "hi"}});
    for entries in [
        vec![typed.clone()],
        vec![boundary.clone(), you, typed],
        vec![boundary.clone(), summary(Some(false), &body)],
    ] {
        let items = read(&entries);
        assert_eq!(items.last().unwrap()["kind"], "prompt", "{entries:?}");
    }

    // Only a leading reminder is taken off; one in the summary stays.
    let quoted = format!(
        "{opening}\n\n<system-reminder>\n<tools-used-before-summary>Bash</tools-used-before-summary>\n</system-reminder>\nSummary:\nIt said <system-reminder>x</system-reminder>."
    );
    let items = read(&[summary(Some(true), &quoted)]);
    assert_eq!(
        items[0]["detail"],
        "Summary:\nIt said <system-reminder>x</system-reminder>."
    );

    // With no blank line after the opening, or on one line, the summary
    // is kept.
    for (text, detail) in [
        (
            format!("{opening}\nSummary:\nAll done."),
            "Summary:\nAll done.".to_owned(),
        ),
        (
            format!("{opening}\r\n\r\nSummary:\r\nAll done."),
            "Summary:\nAll done.".to_owned(),
        ),
        (
            format!("{opening} Summary: all done."),
            format!("{opening} Summary: all done."),
        ),
    ] {
        let items = read(&[summary(Some(true), &text)]);
        assert_eq!(items[0]["detail"], detail.as_str(), "{text:?}");
    }

    // A huge summary is cut, and says so.
    let huge = format!("{opening}\n\n{}", "word ".repeat(20_000));
    let items = read(&[summary(Some(true), &huge)]);
    assert_eq!(items[0]["truncated"], true);
    assert_eq!(
        items[0]["detail"].as_str().unwrap().chars().count(),
        TEXT_MAX + 1
    );
}

#[test]
fn long_text_is_cut_and_marked() {
    let line = json!({"type": "user", "uuid": "u", "message": {"content": [
        {"type": "tool_result", "tool_use_id": "t", "content": "x".repeat(10_000)}
    ]}})
    .to_string();
    let item = serde_json::to_value(&transcript::items_at(&line, 0, 5, &mut Default::default())[0])
        .unwrap();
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
    let item =
        serde_json::to_value(&transcript::items_at(&line, 42, 0, &mut Default::default())[0])
            .unwrap();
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
    let (items, omitted) = transcript::history(&path, len, 3, 3, 0, &mut Default::default());
    assert_eq!(omitted, 8);
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["k1:0", "p2:0", "a5:0"]);
    // Only what lies before `end`.
    let end = SESSION.find("{\"type\":\"user\",\"uuid\":\"r1\"").unwrap() as u64;
    let (items, omitted) = transcript::history(&path, end, 100, 100, 0, &mut Default::default());
    assert_eq!((items.len(), omitted), (3, 0));

    let (items, omitted) = trim(
        transcript::history(&path, len, 100, 100, 0, &mut Default::default()).0,
        0,
        4,
    );
    assert_eq!((items.len(), omitted), (4, 7));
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

fn item(entry: Value) -> Vec<Value> {
    transcript::items_at(&entry.to_string(), 0, 0, &mut Default::default())
        .iter()
        .map(|i| serde_json::to_value(i).unwrap())
        .collect()
}

#[test]
fn a_finished_task_is_a_system_line_not_your_prompt() {
    let text = "<task-notification>\n<task-id>bq1x9</task-id>\n<tool-use-id>toolu_9</tool-use-id>\n<output-file>/tmp/tasks/bq1x9.output</output-file>\n<status>completed</status>\n<summary>Background command \"Wait for feedback\" completed (exit code 0)</summary>\n</task-notification>";
    let done = item(
        json!({"type": "user", "uuid": "n1", "origin": {"kind": "task-notification"},
        "message": {"role": "user", "content": text}}),
    );
    assert_eq!(done.len(), 1);
    assert_eq!(done[0]["kind"], "notice");
    assert_eq!(done[0]["status"], "done");
    assert_eq!(
        done[0]["text"],
        "✓ Background command \"Wait for feedback\" completed (exit code 0)"
    );
    assert_eq!(
        done[0]["detail"],
        "Task: bq1x9\nStatus: completed\nOutput: /tmp/tasks/bq1x9.output"
    );

    // As a text block, and marked meta: still the notice.
    let failed = item(
        json!({"type": "user", "uuid": "n2", "isMeta": true, "origin": {"kind": "task-notification"},
        "message": {"role": "user", "content": [{"type": "text",
            "text": "<task-notification><task-id>t</task-id><status>failed</status><summary>Background command \"x\" failed with exit code 2</summary></task-notification>"}]}}),
    );
    assert_eq!(failed[0]["kind"], "notice");
    assert_eq!(failed[0]["status"], "failed");
    assert_eq!(
        failed[0]["text"],
        "✗ Background command \"x\" failed with exit code 2"
    );

    // The same text typed by you has no such origin: your prompt, as typed.
    let typed =
        item(json!({"type": "user", "uuid": "n3", "message": {"role": "user", "content": text}}));
    assert_eq!(typed[0]["kind"], "prompt");
    assert!(typed[0]["text"]
        .as_str()
        .unwrap()
        .starts_with("<task-notification>"));

    // Another origin is labelled, its text one click away.
    let other = item(
        json!({"type": "user", "uuid": "n4", "origin": {"kind": "channel"},
        "message": {"role": "user", "content": "hello\u{202e}"}}),
    );
    assert_eq!(other[0]["kind"], "notice");
    assert_eq!(other[0]["text"], "Message from channel");
    assert_eq!(other[0]["detail"], "hello");
    assert_eq!(other[0]["status"], "info");

    // A human origin is still a prompt.
    let human = item(
        json!({"type": "user", "uuid": "n5", "origin": {"kind": "human"},
        "message": {"role": "user", "content": "hi"}}),
    );
    assert_eq!(human[0]["kind"], "prompt");
}

#[test]
fn a_prompt_taken_mid_turn_is_a_prompt_with_the_uuid_it_was_sent_with() {
    // As Claude Code 2.1 writes one: no `user` entry, an attachment.
    let taken = item(
        json!({"parentUuid": "r1", "isSidechain": false, "type": "attachment",
        "uuid": "at1", "timestamp": "2026-12-20T17:45:13.747Z",
        "attachment": {"type": "queued_command", "prompt": "Say the word BANANA.",
            "source_uuid": "bbbbbbbb-0000-4000-8000-00000000000b", "delivery_id": "d1",
            "commandMode": "prompt", "rowSource": "local"},
        "rendered": [{"content": "<system-reminder>\nThe user sent a new message while you were working:\nSay the word BANANA.\n</system-reminder>"}],
        "renderedRole": "system"}),
    );
    assert_eq!(
        taken,
        [
            json!({"id": "at1:0", "at": 1_797_788_713_747i64, "kind": "prompt", "text": "Say the word BANANA.", "blocks": [{"type": "paragraph", "markup": "Say the word BANANA."}],
            "truncated": false, "uuid": "bbbbbbbb-0000-4000-8000-00000000000b"})
        ]
    );
    // One taken as a turn of its own is a user entry under that uuid.
    let next = item(
        json!({"type": "user", "uuid": "aaaaaaaa-0000-4000-8000-00000000000a",
        "message": {"role": "user", "content": "Say the word APPLE."}}),
    );
    assert_eq!(next[0]["uuid"], "aaaaaaaa-0000-4000-8000-00000000000a");

    // A background task's notification taken mid-turn is its notice.
    let task = item(json!({"type": "attachment", "uuid": "at2",
        "attachment": {"type": "queued_command", "commandMode": "task-notification",
            "prompt": "<task-notification><task-id>t</task-id><status>completed</status><summary>Agent \"x\" finished</summary></task-notification>"}}));
    assert_eq!(
        (task[0]["kind"].as_str(), task[0]["status"].as_str()),
        (Some("notice"), Some("done"))
    );
    // Another session's message is its own kind (see
    // `messages_between_sessions`); other attachments, other modes and a
    // helper's thread are not shown.
    let peer = item(json!({"type": "attachment", "uuid": "at3",
        "attachment": {"type": "queued_command", "commandMode": "prompt", "prompt": "a report",
            "origin": {"kind": "peer", "from": "a1"}}}));
    assert_eq!(
        (
            peer[0]["kind"].as_str(),
            peer[0]["from"].as_str(),
            peer[0]["text"].as_str(),
            peer[0]["midTurn"].as_bool()
        ),
        (
            Some("peerMessage"),
            Some("a1"),
            Some("a report"),
            Some(true)
        )
    );
    for entry in [
        json!({"type": "attachment", "uuid": "at4", "attachment": {"type": "deferred_tools_delta", "prompt": "x"}}),
        json!({"type": "attachment", "uuid": "at5", "attachment": {"type": "queued_command", "commandMode": "bash", "prompt": "ls"}}),
        json!({"type": "attachment", "uuid": "at6", "isSidechain": true,
            "attachment": {"type": "queued_command", "commandMode": "prompt", "prompt": "x"}}),
    ] {
        assert_eq!(item(entry), Vec::<Value>::new());
    }
}

#[test]
fn a_local_commands_output_follows_the_command() {
    let caveat = item(json!({"type": "user", "uuid": "l1", "isMeta": true,
        "message": {"role": "user", "content": "<local-command-caveat>Caveat: ignore</local-command-caveat>"}}));
    assert!(caveat.is_empty());
    let command = item(json!({"type": "user", "uuid": "l2",
        "message": {"role": "user", "content": "<command-name>/model</command-name>\n<command-message>model</command-message>\n<command-args></command-args>"}}));
    assert_eq!(command[0]["kind"], "prompt");
    assert_eq!(command[0]["text"], "/model");
    let out = item(
        json!({"type": "system", "subtype": "local_command", "uuid": "l3",
        "content": "<local-command-stdout>Current model: \u{1b}[1mopus\u{1b}[0m\nEffort: high</local-command-stdout>"}),
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["id"], "l3:0");
    assert_eq!(out[0]["kind"], "commandOutput");
    assert_eq!(out[0]["output"], "Current model: opus\nEffort: high");
    assert_eq!(out[0]["isError"], false);
    let err = item(
        json!({"type": "system", "subtype": "local_command", "uuid": "l4",
        "content": "<local-command-stderr>No such model</local-command-stderr>"}),
    );
    assert_eq!(err[0]["output"], "No such model");
    assert_eq!(err[0]["isError"], true);
    // Nothing printed, or another kind of system entry: nothing shown.
    let empty = item(
        json!({"type": "system", "subtype": "local_command", "uuid": "l5",
        "content": "<local-command-stdout></local-command-stdout>"}),
    );
    assert!(empty.is_empty());
    let other =
        item(json!({"type": "system", "subtype": "informational", "uuid": "l6", "content": "hi"}));
    assert!(other.is_empty());
    // Long output is cut like a tool's.
    let long = item(
        json!({"type": "system", "subtype": "local_command", "uuid": "l7",
        "content": format!("<local-command-stdout>{}</local-command-stdout>", "x".repeat(10_000))}),
    );
    assert_eq!(long[0]["truncated"], true);
}

#[test]
fn design_notes_show_apart_from_the_prompt() {
    let text = "Tidy it up\n\n<design-notes file=\".strata/design/settings.html\" rev=\"2\">\n1. element  button  \"#notif button\"\n   text: \"Save\"   box: 1,2 3×4 (page px)\n   note: Make it secondary\n</design-notes>";
    let items =
        item(json!({"type": "user", "uuid": "d1", "message": {"role": "user", "content": text}}));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "prompt");
    assert_eq!(items[0]["text"], "Tidy it up");
    assert_eq!(
        items[0]["designNotes"],
        json!({"file": ".strata/design/settings.html", "rev": 2, "notes": [
            {"kind": "element", "target": "#notif button", "excerpt": "Save", "note": "Make it secondary"}
        ]})
    );
    // A prompt without notes has none; one whose block does not read back
    // is shown as it is.
    let plain =
        item(json!({"type": "user", "uuid": "d2", "message": {"role": "user", "content": "hi"}}));
    assert!(plain[0].get("designNotes").is_none());
    let broken = text.replace("   note: ", "   remark: ");
    let raw = item(
        json!({"type": "user", "uuid": "d3", "message": {"role": "user", "content": [{"type": "text", "text": broken}]}}),
    );
    assert_eq!(raw[0]["text"], broken);
    assert!(raw[0].get("designNotes").is_none());
}

#[test]
fn an_approval_shows_apart_from_its_marker() {
    let text = "The design is approved.\n\nUse the Toggle.\n\n<design-approved design=\"36\" title=\"Settings\" file=\".strata/design/settings.html\" rev=\"3\">\n</design-approved>";
    let items =
        item(json!({"type": "user", "uuid": "a1", "message": {"role": "user", "content": text}}));
    assert_eq!(items[0]["kind"], "prompt");
    assert_eq!(
        items[0]["text"],
        "The design is approved.\n\nUse the Toggle."
    );
    assert_eq!(
        items[0]["designApproved"],
        json!({"design": 36, "title": "Settings", "file": ".strata/design/settings.html", "rev": 3})
    );
    assert!(items[0].get("designNotes").is_none());
    // A marker that does not read back is shown as it is.
    let broken = text.replace("rev=\"3\"", "rev=\"three\"");
    let raw =
        item(json!({"type": "user", "uuid": "a2", "message": {"role": "user", "content": broken}}));
    assert_eq!(raw[0]["text"], broken);
    assert!(raw[0].get("designApproved").is_none());
}

#[test]
fn review_notes_show_apart_from_the_prompt() {
    let review = "<review-notes branch=\"strata/fix\" base=\"a1b2c3d\">\n1. \"src/lib.rs\"  line 19 (old 19)\n   - \"let d = 200;\"\n   + \"let d = 450;\"\n   note: Use the theme\n</review-notes>";
    let design = "<design-notes file=\"a.html\" rev=\"1\">\n1. element  button  \"#b\"\n   text: \"Save\"   box: 1,2 3×4 (page px)\n   note: Smaller\n</design-notes>";
    let text = format!("Two things\n\n{design}\n\n{review}");
    let items =
        item(json!({"type": "user", "uuid": "r1", "message": {"role": "user", "content": text}}));
    assert_eq!(items[0]["kind"], "prompt");
    assert_eq!(items[0]["text"], "Two things");
    assert_eq!(items[0]["designNotes"]["notes"][0]["note"], "Smaller");
    assert_eq!(
        items[0]["reviewNotes"],
        json!({"branch": "strata/fix", "base": "a1b2c3d", "notes": [{
            "path": "src/lib.rs", "location": "line 19 (old 19)",
            "lines": [{"kind": "removed", "text": "let d = 200;"}, {"kind": "added", "text": "let d = 450;"}],
            "more": 0, "note": "Use the theme"
        }]})
    );
    // Notes alone: the text is empty.
    let alone =
        item(json!({"type": "user", "uuid": "r2", "message": {"role": "user", "content": review}}));
    assert_eq!(alone[0]["text"], "");
    assert_eq!(alone[0]["reviewNotes"]["notes"][0]["note"], "Use the theme");
    // A block that does not read back is shown as it is.
    let broken = review.replace("   note: ", "   remark: ");
    let raw =
        item(json!({"type": "user", "uuid": "r3", "message": {"role": "user", "content": broken}}));
    assert_eq!(raw[0]["text"], broken);
    assert!(raw[0].get("reviewNotes").is_none());
}

#[test]
fn what_strata_added_shows_apart_from_the_prompt() {
    use crate::agents::idea::{IDLE_PARK_PROMPT, PARK_PROMPT};
    let prompt = |uuid: &str, text: &str| {
        let items = item(
            json!({"type": "user", "uuid": uuid, "message": {"role": "user", "content": text}}),
        );
        assert_eq!(items.len(), 1, "{text}");
        assert_eq!(items[0]["kind"], "prompt");
        items[0].clone()
    };
    // A resumed idea's snapshot after the user's text: the text alone.
    let resumed = prompt(
        "s1",
        "yes, the date\n\n[strata] This conversation was parked and has been resumed. strata's state for the project as it is now:\n<strata-snapshot>x</strata-snapshot>",
    );
    assert_eq!(resumed["text"], "yes, the date");
    assert_eq!(resumed["strata"], "resumed");
    // strata's own prompts: no text, only what they were.
    let parked = prompt("s2", PARK_PROMPT);
    assert_eq!(parked["text"], "");
    assert_eq!(parked["strata"], "parked");
    assert_eq!(prompt("s3", IDLE_PARK_PROMPT)["strata"], "idle");
    // `[strata]` in the user's words is theirs: typed at the start, or a
    // pasted park prompt after their text.
    let typed = prompt("s4", "[strata] what does this tag mean?");
    assert_eq!(typed["text"], "[strata] what does this tag mean?");
    assert!(typed.get("strata").is_none());
    let pasted = format!("see this:\n\n{PARK_PROMPT}");
    assert_eq!(prompt("s7", &pasted)["text"], pasted);
    // A snapshot the user pasted, then the real one: cut at the last.
    let twice = prompt(
        "s8",
        "old one:\n\n[strata] This conversation was parked and has been resumed. a\n\nnew\n\n[strata] This conversation was parked and has been resumed. b",
    );
    assert_eq!(
        twice["text"],
        "old one:\n\n[strata] This conversation was parked and has been resumed. a\n\nnew"
    );
    assert_eq!(twice["strata"], "resumed");
    // A slash command or shell command sent first after a resume: the
    // snapshot is in its arguments.
    let command = prompt(
        "s9",
        "<command-name>/compact</command-name>\n<command-args>keep the plan\n\n[strata] This conversation was parked and has been resumed. x</command-args>",
    );
    assert_eq!(command["text"], "/compact keep the plan");
    assert_eq!(command["strata"], "resumed");
    let shell = prompt(
        "s10",
        "<bash-input>ls\n\n[strata] This conversation was parked and has been resumed. x</bash-input>",
    );
    assert_eq!(shell["text"], "!ls");
    assert_eq!(shell["strata"], "resumed");
    // Design notes, then the snapshot: both split off.
    let both = prompt(
        "s5",
        "Tidy it up\n\n<design-notes file=\"a.html\" rev=\"1\">\n1. element  button  \"#b\"\n   text: \"Save\"   box: 1,2 3×4 (page px)\n   note: Smaller\n</design-notes>\n\n[strata] This conversation was parked and has been resumed. x\n<strata-snapshot>y</strata-snapshot>",
    );
    assert_eq!(both["text"], "Tidy it up");
    assert_eq!(both["strata"], "resumed");
    assert_eq!(both["designNotes"]["notes"][0]["note"], "Smaller");
    // `[strata]` in the user's own words, not after a blank line: left be.
    let mention = prompt("s6", "what does [strata] mean in the archive?");
    assert_eq!(mention["text"], "what does [strata] mean in the archive?");
    assert!(mention.get("strata").is_none());
}

#[test]
fn intake_receipts_show_apart_from_the_prompt() {
    let prompt = |uuid: &str, text: &str| {
        let items = item(
            json!({"type": "user", "uuid": uuid, "message": {"role": "user", "content": text}}),
        );
        assert_eq!(items.len(), 1, "{text}");
        items[0].clone()
    };
    let filed = "<strata-github-write status=\"filed\" ok=\"true\" created=\"true\" repo=\"o/r\" number=\"352\" url=\"https://github.com/o/r/issues/352\" text=\"Filed #352 \\\"Rows\\\"\">\nThe user approved your GitHub write (filing an issue \"Rows\"): Filed #352 \"Rows\" (https://github.com/o/r/issues/352).\n</strata-github-write>";
    // After a resumed idea's snapshot, as the host appends them.
    let p = prompt(
        "r1",
        &format!("next\n\n[strata] This conversation was parked and has been resumed. x\n<strata-snapshot>y</strata-snapshot>\n\n{filed}"),
    );
    assert_eq!(p["text"], "next");
    assert_eq!(p["strata"], "resumed");
    assert_eq!(p["receipts"][0]["status"], "filed");
    assert_eq!(p["receipts"][0]["text"], "Filed #352 \"Rows\"");
    assert_eq!(p["receipts"][0]["number"], 352);
    assert_eq!(p["receipts"][0]["repo"], "o/r");
    assert_eq!(p["receipts"][0]["created"], true);
    // Sent alone: no text.
    let alone = prompt("r2", filed);
    assert_eq!(alone["text"], "");
    assert_eq!(alone["receipts"].as_array().unwrap().len(), 1);
    // The old sentences (the bare sentences), after a resumed note too.
    let old = prompt(
        "r3",
        "ok\n\n[strata] This conversation was parked and has been resumed. x\n<strata-snapshot>y</strata-snapshot>\n\n[strata] The user approved your GitHub write (editing issue #7): Edited #7 \"T\" (https://github.com/o/r/issues/7).\n\n[strata] The user declined your GitHub write (editing issue #9): nothing was posted.",
    );
    assert_eq!(old["text"], "ok");
    assert_eq!(old["strata"], "resumed");
    assert_eq!(old["receipts"][0]["status"], "edited");
    assert_eq!(old["receipts"][0]["number"], 7);
    assert_eq!(old["receipts"][0]["created"], false);
    assert_eq!(old["receipts"][1]["text"], "Declined: editing issue #9");
    // In a slash command's arguments.
    let command = prompt(
        "r4",
        &format!("<command-name>/compact</command-name>\n<command-args>keep it\n\n{filed}</command-args>"),
    );
    assert_eq!(command["text"], "/compact keep it");
    assert_eq!(command["receipts"][0]["number"], 352);
    // None: no field.
    assert!(prompt("r5", "plain").get("receipts").is_none());
}

#[test]
fn turns_keep_receipts_as_lines_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let text = "next\n\n<strata-github-write status=\"filed\" ok=\"true\" created=\"true\" repo=\"o/r\" number=\"3\" url=\"https://github.com/o/r/issues/3\" text=\"Filed #3 \\\"R\\\"\">\nThe user approved your GitHub write.\n</strata-github-write>";
    let line = json!({"type": "user", "uuid": "u1", "message": {"role": "user", "content": text}});
    std::fs::write(&path, format!("{line}\n")).unwrap();
    let turns = transcript::turns(&path).unwrap();
    assert_eq!(
        turns,
        [
            (true, "next".to_owned()),
            (
                false,
                "GitHub: Filed #3 \"R\" (https://github.com/o/r/issues/3)".to_owned()
            )
        ]
    );
    let (title, archived) = crate::agents::archive::archive_text(&turns);
    assert_eq!(title.as_deref(), Some("next"));
    assert_eq!(
        archived,
        "> next\n\nGitHub: Filed #3 \"R\" (https://github.com/o/r/issues/3)"
    );
    let (from, _) = transcript::turns_from(&path, 0).unwrap();
    assert_eq!(from, turns);
}

/// The items of several transcript lines, read in order with one `Calls`,
/// as a stream reads them.
fn conversation(entries: &[Value]) -> Vec<Value> {
    let mut calls = Calls::default();
    entries
        .iter()
        .enumerate()
        .flat_map(|(n, e)| transcript::items(&e.to_string(), &format!("line-{n}"), 0, &mut calls))
        .map(|i| serde_json::to_value(i).unwrap())
        .collect()
}

#[test]
fn messages_between_sessions() {
    // As Claude Code 2.1.353 writes them (from real transcripts, shortened).
    let items = conversation(&[
        // A message that reached an idle session, and began a turn.
        json!({"type": "user", "isMeta": true, "turnOrigin": "peer", "uuid": "p1",
            "message": {"role": "user", "content": "Another Claude session sent a message:\n<cross-session-message from=\"uds:/run/user/1000/cc-socks/1.sock\" from-name=\"Fix JSON\" from-mode=\"prompting\">\nMove the **design**.\n</cross-session-message>"},
            "origin": {"kind": "peer", "from": "uds:/run/user/1000/cc-socks/1.sock", "name": "Fix JSON",
                "fromMode": "prompting", "msg_id": "m1", "body": "Move the **design**."}}),
        // A sub-agent launched, then sent to, and reporting back.
        json!({"type": "assistant", "uuid": "a1", "message": {"role": "assistant", "content": [
            {"type": "tool_use", "id": "toolu_agent", "name": "Agent",
             "input": {"description": "Review PR #10", "prompt": "…", "run_in_background": true}}]}}),
        json!({"type": "user", "uuid": "r1", "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_agent", "content": [{"type": "text",
             "text": "Async agent launched successfully.\nagentId: a40f28a42f1454a69 (internal ID)"}]}]}}),
        json!({"type": "assistant", "uuid": "a2", "message": {"role": "assistant", "content": [
            {"type": "tool_use", "id": "toolu_send", "name": "SendMessage",
             "input": {"to": "a40f28a42f1454a69", "summary": "Main moved", "message": "Rebase."}},
            {"type": "tool_use", "id": "toolu_send2", "name": "SendMessage",
             "input": {"to": "Overlay tiles", "message": "Use design mode.\nThen stop."}}]}}),
        json!({"type": "user", "uuid": "r2", "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_send", "content": [{"type": "text",
             "text": "{\"success\":false,\"message\":\"Agent a40f28a was stopped.\"}"}]},
            {"type": "tool_result", "tool_use_id": "toolu_send2", "content": "{\"success\":true,\"message\":\"In its inbox.\"}"}]}}),
        json!({"type": "attachment", "uuid": "h1", "attachment": {"type": "queued_command", "commandMode": "prompt",
            "prompt": "<agent-message from=\"a40f28a42f1454a69\">\n[Subagent hand-back] …</agent-message>",
            "origin": {"kind": "peer", "from": "a40f28a42f1454a69", "senderTaskId": "a40f28a42f1454a69",
                "name": "general-purpose", "handback": true, "body": "[Subagent hand-back] …",
                "handbackReportText": "LGTM.\n\nNo findings."}}}),
        // The session it wrote to is idle: news of it begins a turn.
        json!({"type": "user", "isMeta": true, "turnOrigin": "system", "uuid": "n1",
            "message": {"role": "user", "content": "[Cross-session idle notice] \"Overlay tiles\", which you asked to be notified about, is idle now — it finished a turn at 14:44."}}),
        // Other text Claude Code adds for the model stays hidden.
        json!({"type": "user", "isMeta": true, "uuid": "n2",
            "message": {"role": "user", "content": "<system-reminder>x</system-reminder>"}}),
    ]);
    let kinds: Vec<_> = items.iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "peerMessage",
            "toolCall",
            "toolResult",
            "toolCall",
            "toolCall",
            "toolResult",
            "toolResult",
            "notice",
            "notice"
        ]
    );
    let m = &items[0];
    assert_eq!(m["from"], "Fix JSON");
    assert_eq!(m["address"], "uds:/run/user/1000/cc-socks/1.sock");
    assert_eq!(m["text"], "Move the **design**.");
    assert_eq!(m["midTurn"], false);
    assert!(m["blocks"].as_array().is_some_and(|b| !b.is_empty()));
    // A send names the sub-agent by its call, and says what it got back.
    assert_eq!(items[3]["summary"], "→ Review PR #10 · Main moved");
    assert_eq!(items[4]["summary"], "→ Overlay tiles · Use design mode. …");
    assert_eq!(items[5]["output"], "Agent a40f28a was stopped.");
    assert_eq!(items[5]["isError"], true);
    assert_eq!(items[6]["output"], "In its inbox.");
    assert_eq!(items[6]["isError"], false);
    assert_eq!(items[7]["text"], "↩ Review PR #10 finished · LGTM. …");
    assert_eq!(items[7]["status"], "handback");
    assert_eq!(items[7]["detail"], "LGTM.\n\nNo findings.");
    assert_eq!(
        items[8]["text"],
        "◦ Overlay tiles is idle now · started a turn"
    );
    assert_eq!(items[8]["status"], "idle");
}

#[test]
fn a_prompt_shows_its_attachments_as_chips_never_their_data() {
    let data = "iVBORw0KGgo".repeat(100);
    let sent = item(
        json!({"type": "user", "uuid": "u1", "timestamp": "2026-12-20T17:45:13.747Z",
        "message": {"role": "user", "content": [
            {"type": "text", "text": "Why is the header cut off?"},
            {"type": "text", "text": "<attachment name=\"Shot &lt;1&gt;.png\" type=\"image/png\" bytes=\"1843211\"/>"},
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}},
            {"type": "text", "text": "<attachment name=\"build.log\" path=\"/tmp/build.log\" bytes=\"20\">\nerror\n</attachment>"},
            {"type": "text", "text": "<attachment name=\"dump.bin\" path=\"/tmp/dump.bin\" bytes=\"88\"/>"},
            {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "AAAA"}}
        ]}}),
    );
    assert_eq!(
        sent,
        [
            json!({"id": "u1:0", "at": 1_797_788_713_747i64, "kind": "prompt",
            "text": "Why is the header cut off?", "truncated": false, "uuid": "u1",
            "blocks": [{"type": "paragraph", "markup": "Why is the header cut off?"}],
            "attachments": [
                {"name": "Shot <1>.png", "kind": "image", "bytes": 1_843_211},
                {"name": "build.log", "kind": "text", "bytes": 20},
                {"name": "dump.bin", "kind": "file", "bytes": 88},
                {"name": "image · JPEG", "kind": "image", "bytes": 3}
            ]})
        ]
    );
    assert!(!sent[0].to_string().contains("iVBOR"));

    // Attachments alone: a prompt with no text.
    let alone = item(json!({"type": "user", "uuid": "u2",
    "message": {"role": "user", "content": [
        {"type": "text", "text": "<attachment name=\"a.png\" type=\"image/png\" bytes=\"3\"/>"},
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}}
    ]}}));
    assert_eq!(alone.len(), 1);
    assert_eq!(alone[0]["kind"], "prompt");
    assert_eq!(alone[0]["text"], "");
    assert_eq!(alone[0]["uuid"], "u2");
    assert_eq!(alone[0]["attachments"][0]["name"], "a.png");

    // Taken mid-turn: the queued command's blocks.
    let taken = item(json!({"type": "attachment", "uuid": "at1",
    "attachment": {"type": "queued_command", "commandMode": "prompt", "source_uuid": "s1",
        "prompt": [
            {"type": "text", "text": "and this one"},
            {"type": "text", "text": "<attachment name=\"b.png\" type=\"image/png\" bytes=\"3\"/>"},
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}}
        ]}}));
    assert_eq!(taken[0]["text"], "and this one");
    assert_eq!(taken[0]["uuid"], "s1");
    assert_eq!(
        taken[0]["attachments"],
        json!([{"name": "b.png", "kind": "image", "bytes": 3}])
    );

    // A tool's image is not yours: still "[image]" in its result.
    let result = item(json!({"type": "user", "uuid": "u3",
    "message": {"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": [
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}}]}
    ]}}));
    assert_eq!(result[0]["kind"], "toolResult");
    assert_eq!(result[0]["output"], "[image]");
    assert!(result[0].get("attachments").is_none());
}

#[test]
fn a_prompt_lists_at_most_32_attachments() {
    let image = json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}});
    let mut content = vec![json!({"type": "text", "text": "many"})];
    content.extend(std::iter::repeat_n(image, 40));
    let items = item(
        json!({"type": "user", "uuid": "u1", "message": {"role": "user", "content": content}}),
    );
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["text"], "many");
    assert_eq!(items[0]["attachments"].as_array().map(Vec::len), Some(32));
}

#[test]
fn a_prompt_from_the_phone_reads_back_marked() {
    let text = crate::agents::phone::mark("Do the reader fix first.");
    let items =
        item(json!({"type": "user", "uuid": "f1", "message": {"role": "user", "content": text}}));
    assert_eq!(items[0]["kind"], "prompt");
    assert_eq!(items[0]["text"], "Do the reader fix first.");
    assert_eq!(items[0]["via"], "phone");
    let desk =
        item(json!({"type": "user", "uuid": "f2", "message": {"role": "user", "content": "hi"}}));
    assert!(desk[0].get("via").is_none());
}

#[test]
fn a_prompt_is_markdown_made_safe_its_code_coloured() {
    let text = "Why?\n`parse` returns a\nResult:\n\n```rust\nfn x() {}\n```\n\n<b>hi</b>";
    let p =
        item(json!({"type": "user", "uuid": "m1", "message": {"role": "user", "content": text}}));
    assert_eq!(p[0]["kind"], "prompt");
    // The text stays as typed, for copy.
    assert_eq!(p[0]["text"], text);
    let blocks = &p[0]["blocks"];
    assert_eq!(
        blocks[0],
        json!({"type": "paragraph", "markup": "Why?<br><code>parse</code> returns a<br>Result:"})
    );
    assert_eq!(blocks[1]["type"], "code");
    assert_eq!(blocks[1]["lang"], "rust");
    assert_eq!(blocks[1]["spans"][0], json!([2, "keyword"]));
    // HTML is text.
    assert_eq!(
        blocks[2],
        json!({"type": "paragraph", "markup": "&lt;b&gt;hi&lt;/b&gt;"})
    );

    // Commands are shown as typed: no blocks.
    let slash = item(
        json!({"type": "user", "uuid": "m2", "message": {"role": "user",
        "content": "<command-name>/compact</command-name><command-args>keep *all* tests</command-args>"}}),
    );
    assert_eq!(slash[0]["text"], "/compact keep *all* tests");
    assert!(slash[0].get("blocks").is_none());
    let shell = item(
        json!({"type": "user", "uuid": "m3", "message": {"role": "user",
        "content": "<bash-input>ls *.rs</bash-input>"}}),
    );
    assert_eq!(shell[0]["text"], "!ls *.rs");
    assert!(shell[0].get("blocks").is_none());

    // What strata split off is not in the blocks; notes alone have none.
    let notes = "Tidy **it**\n\n<design-notes file=\"a.html\" rev=\"1\">\n1. element  button  \"#b\"\n   text: \"Save\"   box: 1,2 3×4 (page px)\n   note: Smaller\n</design-notes>";
    let n =
        item(json!({"type": "user", "uuid": "m4", "message": {"role": "user", "content": notes}}));
    assert_eq!(
        n[0]["blocks"],
        json!([{"type": "paragraph", "markup": "Tidy <b>it</b>"}])
    );
    let alone = item(
        json!({"type": "user", "uuid": "m5", "message": {"role": "user",
        "content": notes.replace("Tidy **it**\n\n", "")}}),
    );
    assert!(alone[0]["designNotes"].is_object());
    assert!(alone[0].get("blocks").is_none());
}

/// A plan's call and its result, as Claude Code 2.1.353 writes them (from
/// real transcripts, shortened).
fn plan_answered(result: &str, is_error: bool) -> [Value; 2] {
    [
        json!({"type": "assistant", "uuid": "p1", "message": {"role": "assistant", "content": [
            {"type": "tool_use", "id": "toolu_plan", "name": "ExitPlanMode", "input": {"plan": "# Drives\n\nMount on plug-in."}}
        ]}}),
        json!({"type": "user", "uuid": "p2", "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_plan", "content": result, "is_error": is_error}
        ]}}),
    ]
}

/// What the user said in answer to a plan (#530): their prompt, after the
/// plan's result, with the design's notes and the marker apart.
#[test]
fn a_reply_to_a_plan_shows_as_the_users_prompt() {
    let notes = "<design-notes file=\".strata/design/drives.html\" rev=\"2\">\n1. element  button  \"#b\"\n   text: \"Save\"   box: 1,2 3×4 (page px)\n   note: Smaller\n</design-notes>";
    let marker = "<design-approved design=\"36\" title=\"Drives\" file=\".strata/design/drives.html\" rev=\"2\">\n</design-approved>";

    // Keep planning, with a reply and the notes.
    let denied = format!("{KEEP_PLANNING}\n\nShould the overlay list them?\n\n{notes}");
    let items = conversation(&plan_answered(&denied, true));
    assert_eq!(items.len(), 3);
    assert_eq!(items[1]["kind"], "toolResult");
    assert_eq!(items[1]["output"], denied);
    assert_eq!(items[2]["kind"], "prompt");
    assert_eq!(items[2]["id"], "p2:0:reply");
    assert_eq!(items[2]["text"], "Should the overlay list them?");
    assert_eq!(items[2]["designNotes"]["rev"], 2);
    assert_eq!(items[2]["uuid"], Value::Null);
    // The notes alone: a prompt of them, as Send with only notes makes.
    let items = conversation(&plan_answered(&format!("{KEEP_PLANNING}\n\n{notes}"), true));
    assert_eq!(items[2]["text"], "");
    assert_eq!(items[2]["designNotes"]["rev"], 2);
    // Nothing said: nothing shown.
    assert_eq!(conversation(&plan_answered(KEEP_PLANNING, true)).len(), 2);

    // Approved, with the user's words after the approval's message.
    let approved = |append: &str| {
        format!(
            "User has approved your plan. You can now start coding.\n\n## Approved Plan (edited by user):\n# Drives\n\nMount on plug-in.\n\n{append}"
        )
    };
    let said = crate::agents::approve::message(true, false, None, true);
    let items = conversation(&plan_answered(
        &approved(&format!(
            "{said}\n\nUse the toggle.\n\nAnd a test.\n\n{notes}\n\n{marker}"
        )),
        false,
    ));
    assert_eq!(items.len(), 3);
    assert_eq!(items[2]["kind"], "prompt");
    assert_eq!(items[2]["text"], "Use the toggle.\n\nAnd a test.");
    assert_eq!(items[2]["designNotes"]["rev"], 2);
    assert_eq!(items[2]["designApproved"]["design"], 36);
    // A design's message, and the user's words alone.
    let design = crate::agents::approve::Approved {
        design: 36,
        title: "Drives".into(),
        file: ".strata/design/drives.html".into(),
        rev: 2,
    };
    let said = crate::agents::approve::message(false, true, Some(&design), false);
    let items = conversation(&plan_answered(
        &approved(&format!("{said}\n\nShip it.")),
        false,
    ));
    assert_eq!(items[2]["text"], "Ship it.");
    // Approved with no words: only the marker, nothing shown.
    let items = conversation(&plan_answered(
        &approved(&format!("{said}\n\n{marker}")),
        false,
    ));
    assert_eq!(items.len(), 2);

    // The config's own message, over two paragraphs.
    let custom = "Approved.\n\nGo ahead.";
    let mut calls = Calls::default();
    calls.approve_message = Some(custom.to_owned());
    let items: Vec<Value> =
        plan_answered(&approved(&format!("{custom}\n\nUse the toggle.")), false)
            .iter()
            .enumerate()
            .flat_map(|(n, e)| {
                transcript::items(&e.to_string(), &format!("line-{n}"), 0, &mut calls)
            })
            .map(|i| serde_json::to_value(i).unwrap())
            .collect();
    assert_eq!(items[2]["text"], "Use the toggle.");

    // Not a plan's answer: an error that only quotes the sentence, and an
    // approval's message in another tool's output.
    let quoted = format!("Error: {KEEP_PLANNING}\n\nhi");
    assert_eq!(conversation(&plan_answered(&quoted, true)).len(), 2);
    let said = crate::agents::approve::message(false, false, None, false);
    let read = [
        json!({"type": "assistant", "uuid": "r1", "message": {"role": "assistant", "content": [
            {"type": "tool_use", "id": "toolu_read", "name": "Bash", "input": {"command": "cat log"}}
        ]}}),
        json!({"type": "user", "uuid": "r2", "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_read", "content": format!("x\n\n{said}\n\nhi"), "is_error": false}
        ]}}),
    ];
    assert_eq!(conversation(&read).len(), 2);

    // The archive and history search keep the reply as a turn.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let lines: Vec<String> = plan_answered(&denied, true)
        .iter()
        .map(Value::to_string)
        .collect();
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    assert_eq!(
        transcript::turns(&path).unwrap(),
        vec![(true, "Should the overlay list them?".to_owned())]
    );
}
