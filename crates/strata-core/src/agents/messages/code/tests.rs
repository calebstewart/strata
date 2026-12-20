//! Tool inputs and Read output coloured by syntax, from a synthetic
//! transcript.

use serde_json::{json, Value};

use super::super::transcript;
use super::super::{Item, HISTORY_HIGHLIGHT};
use super::*;

/// A synthetic session of tool calls: Bash, Edit (Rust), MultiEdit
/// (Python), Write to a file of an unknown extension, a Write cut short for
/// the stream, Reads of Rust with `→` gutters and a note after the file and
/// of shell with tab gutters, a Read that failed, a Grep and a
/// NotebookEdit.
const TOOLS: &str = include_str!("../../fixtures/claude-code/conversation/tools.jsonl");

/// Every item of `text`, read as the follower reads it: line by line, the
/// Read calls remembered.
fn live(text: &str) -> Vec<Item> {
    let mut calls = Calls::default();
    let mut at = 0;
    let mut items = Vec::new();
    for line in text.split_inclusive('\n') {
        items.extend(transcript::items_at(line.trim_end(), at, 0, &mut calls));
        at += line.len() as u64;
    }
    items
}

fn json_of(items: &[Item]) -> Vec<Value> {
    items
        .iter()
        .map(|i| serde_json::to_value(i).unwrap())
        .collect()
}

fn by_id<'a>(items: &'a [Value], id: &str) -> &'a Value {
    items
        .iter()
        .find(|i| i["toolUseId"] == id && i["kind"] == "toolCall")
        .unwrap_or_else(|| panic!("no call {id}"))
}

fn result_of<'a>(items: &'a [Value], id: &str) -> &'a Value {
    items
        .iter()
        .find(|i| i["toolUseId"] == id && i["kind"] == "toolResult")
        .unwrap_or_else(|| panic!("no result {id}"))
}

/// The spans' lengths add up to `text`'s, in UTF-16 code units.
fn covers(spans: &Value, text: &str) -> bool {
    let total: u64 = spans
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s[0].as_u64().unwrap())
        .sum();
    total == text.encode_utf16().count() as u64
}

/// `text` cut at the spans whose role is `role`.
fn runs_of(spans: &Value, text: &str, role: &str) -> Vec<String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut at = 0;
    let mut out = Vec::new();
    for s in spans.as_array().unwrap() {
        let len = s[0].as_u64().unwrap() as usize;
        if s[1] == role {
            out.push(String::from_utf16(&units[at..at + len]).unwrap());
        }
        at += len;
    }
    out
}

#[test]
fn code_fields_are_listed_and_coloured() {
    let items = json_of(&live(TOOLS));

    let bash = by_id(&items, "toolu_bash");
    let code = bash["code"].as_array().unwrap();
    assert_eq!(code.len(), 1);
    assert_eq!(
        (&code[0]["field"], &code[0]["lang"]),
        (&json!("command"), &json!("sh"))
    );
    let command = bash["input"]["command"].as_str().unwrap();
    assert!(covers(&code[0]["spans"], command), "{bash}");
    assert_eq!(runs_of(&code[0]["spans"], command, "comment"), ["# check"]);

    let edit = by_id(&items, "toolu_edit");
    let fields: Vec<_> = edit["code"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["field"].as_str().unwrap(), c["lang"].as_str().unwrap()))
        .collect();
    assert_eq!(fields, [("old_string", "rs"), ("new_string", "rs")]);
    let new = edit["input"]["new_string"].as_str().unwrap();
    assert!(covers(&edit["code"][1]["spans"], new));
    assert_eq!(
        runs_of(&edit["code"][1]["spans"], new, "keyword"),
        ["fn", "u8"]
    );
    assert_eq!(runs_of(&edit["code"][1]["spans"], new, "constant"), ["1"]);

    let multi = by_id(&items, "toolu_multi");
    let fields: Vec<_> = multi["code"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["field"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        [
            "edits.0.old_string",
            "edits.0.new_string",
            "edits.1.old_string",
            "edits.1.new_string"
        ]
    );
    for c in multi["code"].as_array().unwrap() {
        assert_eq!(c["lang"], "py");
        let text = field_text(&multi["input"], c["field"].as_str().unwrap()).unwrap();
        assert!(covers(&c["spans"], text), "{c}");
    }
    let def = multi["input"]["edits"][1]["new_string"].as_str().unwrap();
    assert_eq!(
        runs_of(&multi["code"][3]["spans"], def, "keyword"),
        ["def", "return"]
    );

    // A language nobody knows: listed, drawn plain.
    let write = by_id(&items, "toolu_write");
    assert_eq!(
        write["code"],
        json!([{"field": "content", "lang": "zzqx"}]),
        "{write}"
    );

    let nb = by_id(&items, "toolu_nb");
    assert_eq!(nb["code"][0]["field"], "new_source");
    assert_eq!(nb["code"][0]["lang"], "python");
    assert!(covers(
        &nb["code"][0]["spans"],
        nb["input"]["new_source"].as_str().unwrap()
    ));

    // Not a tool with code; and a Read's input is a path, not code.
    assert!(by_id(&items, "toolu_grep").get("code").is_none());
    assert!(by_id(&items, "toolu_read").get("code").is_none());
}

#[test]
fn a_cut_input_is_coloured_as_sent() {
    let items = json_of(&live(TOOLS));
    let cut = by_id(&items, "toolu_cut");
    assert_eq!(cut["truncated"], true);
    let content = cut["input"]["content"].as_str().unwrap();
    assert!(content.ends_with('…'));
    assert!(covers(&cut["code"][0]["spans"], content), "{cut}");
}

#[test]
fn read_output_has_a_gutter_and_its_files_colours() {
    let items = json_of(&live(TOOLS));
    let read = result_of(&items, "toolu_read");
    let output = read["output"].as_str().unwrap();
    // The text is as it was.
    assert!(output.starts_with("     1→// The library.\n"));
    let spans = &read["spans"];
    assert!(covers(spans, output), "{read}");
    assert_eq!(
        runs_of(spans, output, "gutter"),
        ["     1→", "     2→", "     3→"]
    );
    assert_eq!(runs_of(spans, output, "comment"), ["// The library.\n"]);
    assert_eq!(runs_of(spans, output, "keyword"), ["fn", "u8"]);
    // The note after the file is plain.
    let plain = runs_of(spans, output, "").concat();
    assert!(plain.contains("<system-reminder>Whenever"), "{plain}");

    // Tab gutters, characters outside the BMP, no newline at the end.
    let tabs = result_of(&items, "toolu_tabs");
    let output = tabs["output"].as_str().unwrap();
    assert!(covers(&tabs["spans"], output), "{tabs}");
    assert_eq!(
        runs_of(&tabs["spans"], output, "gutter"),
        ["     9\t", "    10\t"]
    );
    assert_eq!(runs_of(&tabs["spans"], output, "string"), ["\"日本 😀\""]);

    // A failed Read is not the file; other results are never coloured.
    assert!(result_of(&items, "toolu_gone").get("spans").is_none());
    assert!(result_of(&items, "toolu_grep").get("spans").is_none());
    assert!(result_of(&items, "toolu_bash").get("spans").is_none());
}

#[test]
fn history_colours_as_the_stream_does() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    std::fs::write(&path, TOOLS).unwrap();
    let len = TOOLS.len() as u64;
    let mut calls = Calls::default();
    let (history, omitted) = transcript::history(&path, len, 100, 100, 0, &mut calls);
    assert_eq!(omitted, 0);
    assert_eq!(Vec::from(history), live(TOOLS));

    // A Read whose result comes after the history: the follower knows its
    // file from the history it read.
    let call = json!({"type": "assistant", "uuid": "t20", "message": {"content": [
        {"type": "tool_use", "id": "toolu_late", "name": "Read", "input": {"file_path": "/a/b.rs"}}]}});
    let text = format!("{TOOLS}{call}\n");
    std::fs::write(&path, &text).unwrap();
    let mut calls = Calls::default();
    transcript::history(&path, text.len() as u64, 100, 100, 0, &mut calls);
    let result = json!({"type": "user", "uuid": "r20", "message": {"content": [
        {"type": "tool_result", "tool_use_id": "toolu_late", "content": "     1→fn x() {}"}]}});
    let items = json_of(&transcript::items_at(&result.to_string(), 0, 0, &mut calls));
    assert_eq!(items[0]["spans"][0], json!([7, "gutter"]), "{}", items[0]);
    // Without it, plain.
    let items = json_of(&transcript::items_at(
        &result.to_string(),
        0,
        0,
        &mut Calls::default(),
    ));
    assert!(items[0].get("spans").is_none());
}

#[test]
fn a_tool_call_is_coloured_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    std::fs::write(&path, TOOLS).unwrap();

    // The whole string, not the stream's cut one.
    let full = transcript::full(&path, "toolu_cut").unwrap().unwrap();
    let full = serde_json::to_value(&full).unwrap();
    let content = full["input"]["content"].as_str().unwrap();
    assert!(!content.ends_with('…'));
    assert_eq!(full["code"][0]["field"], "content");
    assert!(covers(&full["code"][0]["spans"], content), "{full}");

    let full =
        serde_json::to_value(transcript::full(&path, "toolu_read").unwrap().unwrap()).unwrap();
    let output = full["output"].as_str().unwrap();
    assert!(covers(&full["spans"], output), "{full}");
    assert!(full.get("code").is_none());

    let full =
        serde_json::to_value(transcript::full(&path, "toolu_multi").unwrap().unwrap()).unwrap();
    assert_eq!(full["code"].as_array().unwrap().len(), 4);
    assert!(full.get("spans").is_none());

    let full =
        serde_json::to_value(transcript::full(&path, "toolu_gone").unwrap().unwrap()).unwrap();
    assert!(full.get("spans").is_none());
}

/// A MultiEdit of `n` edits, each `code` replaced by itself, in Rust.
fn multi_edit(uuid: &str, n: usize, code: &str) -> Value {
    let edits: Vec<Value> = (0..n)
        .map(|_| json!({"old_string": code, "new_string": code}))
        .collect();
    json!({"type": "assistant", "uuid": uuid, "message": {"content": [
        {"type": "tool_use", "id": uuid, "name": "MultiEdit",
         "input": {"file_path": "/a/b.rs", "edits": edits}}]}})
}

fn coloured(code: &[Code]) -> usize {
    code.iter().filter(|c| c.spans.is_some()).count()
}

#[test]
fn one_items_colouring_is_bounded() {
    // Each field well under the highlighter's limit, together past an
    // item's: the fields past it stay plain.
    let code = "// a comment\n".repeat(200);
    let line = multi_edit("m", 8, &code).to_string();
    let items = transcript::items_at(&line, 0, 0, &mut Calls::default());
    let Body::ToolCall { code: fields, .. } = &items[0].body else {
        panic!("{:?}", items[0]);
    };
    // The stream cuts the input to 16 KiB, under an item's budget.
    assert_eq!(fields.len(), 16);
    assert_eq!(coloured(fields), 16);

    // In full, the strings are whole: MAX_HIGHLIGHT of them.
    let (code_fields, _) = highlight_full(
        "MultiEdit",
        &json!({"file_path": "/a/b.rs", "edits": (0..8).map(|_| json!({"old_string": code, "new_string": code})).collect::<Vec<_>>()}),
        None,
    );
    assert_eq!(coloured(&code_fields), MAX_HIGHLIGHT / code.len());

    // Runs are bounded too: one run a character, each field under the
    // highlighter's run limit, together past an item's.
    let dense = "1+".repeat(highlight::MAX_RUNS / 2 - 1);
    let input = json!({"file_path": "/a/b.rs", "edits": (0..4).map(|_| json!({"old_string": dense, "new_string": dense})).collect::<Vec<_>>()});
    let (code_fields, _) = highlight_full("MultiEdit", &input, None);
    let runs: usize = code_fields
        .iter()
        .filter_map(|c| c.spans.as_ref())
        .map(Vec::len)
        .sum();
    assert!(runs <= MAX_ITEM_RUNS);
    assert!(coloured(&code_fields) < code_fields.len());
}

#[test]
fn one_historys_colouring_is_bounded() {
    // Each call within its own budget, together past the history's: the
    // newest are coloured, the older stay plain.
    // Under the stream's 4096 characters, so not cut.
    let code = "// a comment\n".repeat(300);
    let per_call = code.len();
    let fit = HISTORY_HIGHLIGHT / per_call;
    let n = fit + 3;
    let text: String = (0..n)
        .map(|i| {
            json!({"type": "assistant", "uuid": format!("w{i}"), "message": {"content": [
                {"type": "tool_use", "id": format!("w{i}"), "name": "Write",
                 "input": {"file_path": "/a/b.rs", "content": code}}]}})
            .to_string()
                + "\n"
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    std::fs::write(&path, &text).unwrap();
    let (items, _) = transcript::history(&path, text.len() as u64, n, n, 0, &mut Calls::default());
    let got: Vec<bool> = items
        .iter()
        .map(|i| match &i.body {
            Body::ToolCall { code, .. } => coloured(code) == 1,
            _ => panic!("{i:?}"),
        })
        .collect();
    let mut want = vec![false; n - fit];
    want.extend(vec![true; fit]);
    assert_eq!(got, want);
}

#[test]
fn a_history_with_spans_stays_within_its_bytes() {
    // Calls whose spans are about as large as their code: the history sent
    // is cut to its byte budget with the spans counted.
    // A string and a newline, again and again: two runs every four bytes.
    let dense = "'a'\n".repeat(highlight::MAX_RUNS / 2 - 1);
    let n = 40;
    let text: String = (0..n)
        .map(|i| {
            json!({"type": "assistant", "uuid": format!("b{i}"), "message": {"content": [
                {"type": "tool_use", "id": format!("b{i}"), "name": "Bash",
                 "input": {"command": dense}}]}})
            .to_string()
                + "\n"
        })
        .collect();
    let items: Vec<Item> = text
        .lines()
        .flat_map(|l| transcript::items_at(l, 0, 0, &mut Calls::default()))
        .collect();
    let (sent, omitted) = super::super::trim(items.into(), 0, n);
    assert!(omitted > 0);
    let bytes: usize = sent
        .iter()
        .map(|i| serde_json::to_string(i).unwrap().len() + 1)
        .sum();
    assert!(bytes <= 512 * 1024, "{bytes}");
    let with_spans = sent
        .iter()
        .filter(|i| matches!(&i.body, Body::ToolCall { code, .. } if coloured(code) == 1))
        .count();
    assert_eq!(with_spans, sent.len());
}

#[test]
fn gutters_and_lines() {
    assert_eq!(gutter("     1→x"), Some("     1→".len()));
    assert_eq!(gutter("12\tx"), Some(3));
    assert_eq!(gutter("1→"), Some(4));
    assert_eq!(gutter("   →x"), None);
    assert_eq!(gutter("x1→"), None);
    assert_eq!(gutter("12 x"), None);
    assert_eq!(gutter(""), None);

    // No numbered line: nothing to colour.
    assert_eq!(read_spans("rs", "File is empty."), None);
    assert_eq!(read_spans("nosuchlang", "     1→fn x() {}"), None);
    // Too large for the highlighter.
    let big = "     1→x\n".repeat(highlight::MAX_BYTES / 9 + 1);
    assert_eq!(read_spans("rs", &big), None);
    // A line cut mid-number by the stream is plain.
    let spans = read_spans("rs", "     1→fn x() {}\n    1…").unwrap();
    assert_eq!(spans.last().map(|s| s.1), Some(Role::Plain));
    assert_eq!(spans[0], Span(7, Role::Gutter));
    let total: usize = spans.iter().map(|s| s.0).sum();
    assert_eq!(total, "     1→fn x() {}\n    1…".encode_utf16().count());
}

#[test]
fn file_languages() {
    assert_eq!(file_lang("/a/b.rs").as_deref(), Some("rs"));
    assert_eq!(file_lang("b.tar.gz").as_deref(), Some("gz"));
    assert_eq!(file_lang("/a/Makefile"), None);
    assert_eq!(file_lang("/a/.bashrc"), None);
    assert_eq!(file_lang("/a/b.c<d>"), None);
    assert_eq!(file_lang(&format!("/a/b.{}", "x".repeat(40))), None);
}

#[test]
fn calls_are_bounded() {
    let mut calls = Calls::default();
    for i in 0..CALLS_MAX + 10 {
        calls.note(&format!("t{i}"), "Read", &json!({"file_path": "/a.rs"}));
    }
    calls.note("bash", "Bash", &json!({"command": "ls"}));
    calls.note("noext", "Read", &json!({"file_path": "/a/Makefile"}));
    assert_eq!(calls.pending.len(), CALLS_MAX);
    assert_eq!(calls.take("t0"), None);
    assert_eq!(calls.take("bash"), None);
    assert_eq!(calls.take("noext"), None);
    assert_eq!(
        calls.take(&format!("t{}", CALLS_MAX + 9)).as_deref(),
        Some("rs")
    );
    // Once.
    assert_eq!(calls.take(&format!("t{}", CALLS_MAX + 9)), None);
}

#[test]
fn many_tiny_edits_keep_a_whole_call_under_the_line_limit() {
    // Review of #134: each tiny edit listed in `code` cost more bytes than
    // it took in the input, so `full` passed the socket's 1 MiB line.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let edits: Vec<Value> = (0..14_000).map(|_| json!({"old_string": ""})).collect();
    let line = json!({"type": "assistant", "uuid": "u", "message": {"content": [
        {"type": "tool_use", "id": "toolu_x", "name": "MultiEdit",
         "input": {"file_path": "/a/b.abcdefghijklmnop", "edits": edits}}]}});
    std::fs::write(&path, format!("{line}\n")).unwrap();
    let full = transcript::full(&path, "toolu_x").unwrap().unwrap();
    assert_eq!(full.code.len(), MAX_FIELDS);
    assert_eq!(full.code[0].field, "edits.0.old_string");
    let code = serde_json::to_string(&full.code).unwrap().len();
    assert!(code < 32 * 1024, "{code}");
}
