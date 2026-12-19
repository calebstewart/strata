//! Claude Code's transcripts, read for what terminal agents spend.
//!
//! A session's transcript is a JSON Lines file (`transcript_path` in every
//! hook event); a session's subagents write theirs beside it, under
//! `<session>/subagents/*.jsonl`. Each API response shows up as one or more
//! `assistant` entries (one per content block) carrying the same
//! `message.id` and `message.usage`, so responses are counted by id, once.
//!
//! The format is Claude Code's own and changes between versions, so the
//! reader takes what it needs and ignores the rest: lines that are not
//! JSON, entries of other types, entries without usage, fields it does not
//! know. Only `type`, `timestamp`, `uuid`, `message.id`, `message.model`
//! and `message.usage` are read.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::prices::Usage;

/// One API response from a transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// `msg:<message id>`, or `uuid:<entry uuid>` for an entry with none.
    pub key: String,
    /// When it was written, unix milliseconds.
    pub at: i64,
    pub model: String,
    pub usage: Usage,
}

fn u64_at(value: &Value, path: &[&str]) -> u64 {
    path.iter()
        .try_fold(value, |v, k| v.get(k))
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

/// Reads one line. `None` for anything that is not an API response with
/// usage.
pub fn parse_line(line: &str, now: i64) -> Option<Entry> {
    // Most lines are not responses; skip them before parsing.
    if !line.contains("\"assistant\"") {
        return None;
    }
    let entry: Value = serde_json::from_str(line).ok()?;
    if entry.get("type")?.as_str()? != "assistant" {
        return None;
    }
    let message = entry.get("message")?;
    let usage = message.get("usage").filter(|u| u.is_object())?;
    let model = message.get("model")?.as_str()?;
    // Claude Code's own stand-ins (errors, interruptions) cost nothing.
    if model.starts_with('<') {
        return None;
    }
    let key = match message.get("id").and_then(Value::as_str) {
        Some(id) if !id.is_empty() => format!("msg:{id}"),
        _ => format!("uuid:{}", entry.get("uuid")?.as_str()?),
    };
    let at = entry
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(parse_timestamp)
        .unwrap_or(now);
    let cache_write = u64_at(usage, &["cache_creation_input_tokens"]);
    let usage = Usage {
        input: u64_at(usage, &["input_tokens"]),
        output: u64_at(usage, &["output_tokens"]),
        cache_read: u64_at(usage, &["cache_read_input_tokens"]),
        cache_write,
        // Without the split, every write is priced as a 5-minute one.
        cache_write_1h: u64_at(usage, &["cache_creation", "ephemeral_1h_input_tokens"]),
        web_searches: u64_at(usage, &["server_tool_use", "web_search_requests"]),
        fast: usage.get("speed").and_then(Value::as_str) == Some("fast"),
        us_only: usage.get("inference_geo").and_then(Value::as_str) == Some("us"),
    };
    Some(Entry {
        key,
        at,
        model: model.to_owned(),
        usage,
    })
}

/// The responses in `text` (whole lines), one per key: the entries of one
/// response repeat its usage, and where they differ the largest count wins.
pub fn entries(text: &str, now: i64) -> Vec<Entry> {
    let mut by_key: BTreeMap<String, Entry> = BTreeMap::new();
    for entry in text.lines().filter_map(|l| parse_line(l, now)) {
        match by_key.get_mut(&entry.key) {
            Some(seen) => {
                let (a, b) = (&mut seen.usage, &entry.usage);
                a.input = a.input.max(b.input);
                a.output = a.output.max(b.output);
                a.cache_read = a.cache_read.max(b.cache_read);
                a.cache_write = a.cache_write.max(b.cache_write);
                a.cache_write_1h = a.cache_write_1h.max(b.cache_write_1h);
                a.web_searches = a.web_searches.max(b.web_searches);
            }
            None => {
                by_key.insert(entry.key.clone(), entry);
            }
        }
    }
    let mut out: Vec<Entry> = by_key.into_values().collect();
    out.sort_by_key(|e| e.at);
    out
}

/// The complete lines of `path` from `offset` on, and the offset after
/// them. A line still being written is left for the next read. A file
/// shorter than `offset` was replaced, and is read from the start.
pub fn read_from(path: &Path, offset: u64) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let offset = if len < offset { 0 } else { offset };
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::with_capacity((len - offset) as usize);
    file.read_to_end(&mut bytes)?;
    let end = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    bytes.truncate(end);
    Ok((
        String::from_utf8_lossy(&bytes).into_owned(),
        offset + end as u64,
    ))
}

/// A session's transcript and its subagents' (`<session>/subagents/`).
pub fn files(transcript: &Path) -> Vec<PathBuf> {
    let mut files = vec![transcript.to_owned()];
    let dir = transcript.with_extension("").join("subagents");
    if let Ok(read) = std::fs::read_dir(&dir) {
        let mut subagents: Vec<PathBuf> = read
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .collect();
        subagents.sort();
        files.extend(subagents);
    }
    files
}

/// An RFC 3339 time (`2026-12-18T23:03:58.047Z`, or with an offset) as
/// unix milliseconds.
pub fn parse_timestamp(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let num = |from: usize, len: usize| -> Option<i64> {
        let part = s.get(from..from + len)?;
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    if !matches!(b[10], b'T' | b't' | b' ') {
        return None;
    }
    let (year, month, day) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    let (hour, minute, second) = (num(11, 2)?, num(14, 2)?, num(17, 2)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    let mut rest = &s[19..];
    let mut millis = 0;
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let first3: String = frac[..digits]
            .chars()
            .chain("000".chars())
            .take(3)
            .collect();
        millis = first3.parse::<i64>().ok()?;
        rest = &frac[digits..];
    }
    let offset_min = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            if rest.len() != 6 || rest.as_bytes()[3] != b':' {
                return None;
            }
            let part = |r: std::ops::Range<usize>| -> Option<i64> {
                let p = &rest[r];
                p.bytes()
                    .all(|c| c.is_ascii_digit())
                    .then(|| p.parse().ok())?
            };
            sign * (part(1..3)? * 60 + part(4..6)?)
        }
    };
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3600 + minute * 60 + second - offset_min * 60;
    Some(secs * 1000 + millis)
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's
/// algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic session: two prompts, a response with parallel tool
    /// calls (three entries, one id), a synthetic error message, and entry
    /// types and fields this reader does not know.
    const SESSION: &str = include_str!("../fixtures/claude-code/transcript/session.jsonl");

    #[test]
    fn timestamps() {
        assert_eq!(parse_timestamp("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_timestamp("2026-12-18T23:03:58.047Z"),
            Some(1_797_635_038_047)
        );
        assert_eq!(
            parse_timestamp("2026-12-19T00:03:58.047+01:00"),
            Some(1_797_635_038_047)
        );
        assert_eq!(
            parse_timestamp("2026-12-18T23:03:58.0471234Z"),
            Some(1_797_635_038_047)
        );
        assert_eq!(
            parse_timestamp("2000-02-29T12:00:00.5Z"),
            Some(951_825_600_500)
        );
        for bad in [
            "",
            "yesterday",
            "2026-13-01T00:00:00Z",
            "2026-12-18T23:03:58",
            "2026-12-18T23:03:58.Z",
        ] {
            assert_eq!(parse_timestamp(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_recorded_session_counts_each_response_once() {
        let got = entries(SESSION, 0);
        let keys: Vec<&str> = got.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["msg:msg_a1", "msg:msg_a2", "msg:msg_a3"]);
        assert_eq!(got[0].model, "claude-opus-5-5");
        assert_eq!(
            got[0].usage,
            Usage {
                input: 3,
                output: 120,
                cache_read: 0,
                cache_write: 20_000,
                cache_write_1h: 20_000,
                ..Usage::default()
            }
        );
        // The parallel calls' three entries are one response.
        assert_eq!(got[1].usage.output, 240);
        assert_eq!(got[1].usage.cache_read, 20_000);
        assert_eq!(got[2].model, "claude-sonnet-5-5");
        assert_eq!(got[2].usage.web_searches, 1);
        assert_eq!(
            got[0].at,
            parse_timestamp("2026-12-14T09:00:05.000Z").unwrap()
        );
    }

    #[test]
    fn unknown_and_broken_lines_are_skipped() {
        let text = [
            "not json",
            "{\"type\": \"assistant\"}",
            "{\"type\": \"assistant\", \"message\": {\"id\": \"m\", \"model\": \"claude-opus-5-5\", \"usage\": null}}",
            "{\"type\": \"assistant\", \"message\": {\"model\": \"claude-opus-5-5\", \"usage\": {\"input_tokens\": 1}}}",
            "{\"type\": \"assistant\", \"uuid\": \"u9\", \"message\": {\"model\": \"claude-opus-5-5\", \"usage\": {\"input_tokens\": \"many\", \"output_tokens\": 2}}}",
            "{\"type\": \"something-new\", \"message\": {\"id\": \"x\", \"model\": \"assistant\", \"usage\": {}}}",
        ]
        .join("\n");
        let got = entries(&text, 42);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].key, "uuid:u9");
        assert_eq!(got[0].at, 42, "no timestamp: now");
        assert_eq!(got[0].usage.input, 0);
        assert_eq!(got[0].usage.output, 2);
    }

    #[test]
    fn reads_resume_where_they_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        std::fs::write(&path, "one\ntwo\nthr").unwrap();
        let (text, offset) = read_from(&path, 0).unwrap();
        assert_eq!((text.as_str(), offset), ("one\ntwo\n", 8));
        std::fs::write(&path, "one\ntwo\nthree\n").unwrap();
        assert_eq!(read_from(&path, offset).unwrap(), ("three\n".into(), 14));
        // Replaced by something shorter: from the start.
        std::fs::write(&path, "new\n").unwrap();
        assert_eq!(read_from(&path, 14).unwrap(), ("new\n".into(), 4));
    }

    #[test]
    fn subagent_transcripts_sit_beside_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("s1.jsonl");
        std::fs::write(&main, "").unwrap();
        assert_eq!(files(&main), std::slice::from_ref(&main));
        let sub = dir.path().join("s1").join("subagents");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("agent-b.jsonl"), "").unwrap();
        std::fs::write(sub.join("agent-a.jsonl"), "").unwrap();
        std::fs::write(sub.join("agent-a.meta.json"), "{}").unwrap();
        assert_eq!(
            files(&main),
            [main, sub.join("agent-a.jsonl"), sub.join("agent-b.jsonl")]
        );
    }
}
