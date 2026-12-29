//! Review notes (#239): notes the user pins to lines of a hosted agent's
//! diff (the agent window's Changes, `agent.diff`), which go to the agent
//! with the next prompt.
//!
//! A note is pinned to a run of consecutive lines of one file's diff, in
//! one hunk: what the user saw is kept with it (the file's path, each
//! line's kind, numbers and text), so it says the same thing however the
//! agent changes the file before it is sent. Notes are stored
//! (`review_notes`), so they survive a restart, and published in the
//! `reviewNotes` part, agent id → its unsent notes, oldest first. The next
//! `agent.prompt` carries them as one `<review-notes>` block after the
//! user's text (and any `<design-notes>` block) ([`block`]). From then on
//! they are on their way: out of the part, and neither edited nor removed.
//! They come back if the host refuses the prompt, or if it leaves the
//! queue untaken (withdrawn, cancelled, or the session ended first); they
//! are deleted once the session takes it. The conversation reads the block
//! back as the prompt's `reviewNotes` ([`split_block`]).
//!
//! Which notes are on their way is not stored: after a restart of
//! strata-core, they are unsent again (and may be sent twice) rather than
//! lost.
//!
//! The lines' text and the path come from the diff, which the agent wrote:
//! untrusted. They are cleaned and cut to their bounds when the note is
//! added, and quoted in the block (as design notes quote page text) so they
//! cannot close it early.
//!
//! Stopping an agent keeps its notes (the next prompt resumes the session);
//! closing, discarding or handing it off drops them.

use std::collections::BTreeMap;
use std::sync::Arc;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use strata_ipc::RpcError;

use super::design::{quote, split_tagged, tagged_note_text, tagged_unnote, unquote, unquote_all};
use super::messages::text::clean_input;
use super::{now_ms, worktree, AgentService, Inner};
use strata_base::rpc::Registry;

/// The user's text in a note, at most this many characters.
pub const MAX_NOTE_CHARS: usize = 4096;
/// Lines a note keeps the text of; past them, only how many more.
pub const MAX_LINES: usize = 20;
/// Lines `review.note.add` takes, at most.
pub const MAX_LINES_IN: usize = 10_000;
/// A line's text is cut to this many characters.
pub const MAX_LINE_CHARS: usize = 200;
/// A file's path, at most this many characters.
pub const MAX_PATH_CHARS: usize = 4096;
/// Unsent notes an agent may have.
pub const MAX_UNSENT: usize = 50;
/// The block a prompt carries, at most; later notes wait.
const MAX_BLOCK_BYTES: usize = 128 * 1024;
/// A location (`lines 19–20 (old 19)`) read back, at most.
const MAX_LOCATION_CHARS: usize = 80;
/// The block's closing tag, as [`tagged_note_text`] defuses it.
const TAG: &str = "/review-notes";

fn invalid(message: impl Into<String>) -> RpcError {
    RpcError::invalid_params(message)
}

fn db_err(err: rusqlite::Error) -> RpcError {
    RpcError::internal(format!("database error: {err}"))
}

/// A line of the diff, as `agent.diff` has it (without its `spans`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Context,
    Added,
    Removed,
}

impl Kind {
    fn sign(self) -> char {
        match self {
            Kind::Context => ' ',
            Kind::Added => '+',
            Kind::Removed => '-',
        }
    }

    fn from_sign(c: char) -> Option<Kind> {
        match c {
            ' ' => Some(Kind::Context),
            '+' => Some(Kind::Added),
            '-' => Some(Kind::Removed),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Context => "context",
            Kind::Added => "added",
            Kind::Removed => "removed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NoteLine {
    pub kind: Kind,
    /// Its numbers before and after, as in the diff: a context line has
    /// both, an added one `new` only, a removed one `old` only.
    #[serde(default)]
    pub old: Option<u64>,
    #[serde(default)]
    pub new: Option<u64>,
    pub text: String,
}

/// What `review.note.add` takes: the file (as `agent.diff` names it), the
/// lines, consecutive and in one hunk, and the user's text.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NoteInput {
    pub path: String,
    pub lines: Vec<NoteLine>,
    pub note: String,
}

/// A note as stored: what it is pinned to and the user's text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pinned {
    pub path: String,
    /// The first [`MAX_LINES`] lines.
    pub lines: Vec<NoteLine>,
    /// How many lines past them.
    pub more: u64,
    /// The first and last new-side number of the lines (context and
    /// added); `None` when all are removed.
    pub new: Option<(u64, u64)>,
    /// The first and last old-side number of the removed lines; `None`
    /// without any.
    pub removed: Option<(u64, u64)>,
    pub note: String,
}

/// A note, as the `reviewNotes` part and `review.note.add` have it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewNote {
    pub id: i64,
    #[serde(flatten)]
    pub pinned: Pinned,
    /// Where it is, as the block says it: `line 42`, `lines 19–20 (old
    /// 19)`, `old line 19, removed`.
    pub location: String,
    /// Unix milliseconds.
    pub created_at: i64,
    /// The prompt carrying it; `None` while it waits to be sent.
    #[serde(skip)]
    pub sending: Option<Sending>,
}

/// A note on its way to the agent.
#[derive(Debug, Clone, PartialEq)]
pub struct Sending {
    /// The prompt's uuid.
    pub uuid: String,
    /// The host has the prompt: the note goes once the session takes it.
    pub handed: bool,
}

impl ReviewNote {
    fn new(id: i64, pinned: Pinned, created_at: i64) -> Self {
        let location = location(&pinned);
        Self {
            id,
            pinned,
            location,
            created_at,
            sending: None,
        }
    }

    pub(super) fn unsent(&self) -> bool {
        self.sending.is_none()
    }
}

/// The user's text: cleaned, not blank and within bounds.
fn check_note(raw: &str) -> Result<String, RpcError> {
    let text = clean_input(raw).trim().to_owned();
    if text.is_empty() {
        return Err(invalid("the note is empty"));
    }
    if text.chars().count() > MAX_NOTE_CHARS {
        return Err(invalid(format!(
            "the note is over {MAX_NOTE_CHARS} characters"
        )));
    }
    Ok(text)
}

/// A number range: `19` or `19–20`.
fn range((a, b): (u64, u64)) -> String {
    if a == b {
        a.to_string()
    } else {
        format!("{a}–{b}")
    }
}

/// Where a note is, in words: `line 42`, `lines 19–20 (old 19)` (with
/// removed lines among them), `old line 19, removed`.
pub fn location(p: &Pinned) -> String {
    let lines = |r: (u64, u64)| if r.0 == r.1 { "line" } else { "lines" };
    match (p.new, p.removed) {
        (Some(n), None) => format!("{} {}", lines(n), range(n)),
        (Some(n), Some(o)) => format!("{} {} (old {})", lines(n), range(n), range(o)),
        (None, Some(o)) => format!("old {} {}, removed", lines(o), range(o)),
        (None, None) => String::new(),
    }
}

impl NoteInput {
    /// The note cleaned and checked: the path one line, the lines
    /// consecutive (each number one past the last of its side), with the
    /// numbers their kind has, their text cut to [`MAX_LINE_CHARS`] and
    /// only the first [`MAX_LINES`] kept; or why it is refused.
    pub fn checked(self) -> Result<Pinned, RpcError> {
        let path = clean_input(&self.path).trim().to_owned();
        if path.is_empty() {
            return Err(invalid("path is empty"));
        }
        if path.contains(['\n', '\t']) || path.chars().count() > MAX_PATH_CHARS {
            return Err(invalid(format!(
                "path must be one line of at most {MAX_PATH_CHARS} characters"
            )));
        }
        if self.lines.is_empty() {
            return Err(invalid("a note needs at least one line"));
        }
        if self.lines.len() > MAX_LINES_IN {
            return Err(invalid(format!(
                "a note takes at most {MAX_LINES_IN} lines"
            )));
        }
        let note = check_note(&self.note)?;
        let (mut last_old, mut last_new) = (None::<u64>, None::<u64>);
        let (mut new, mut removed) = (None::<(u64, u64)>, None::<(u64, u64)>);
        let mut lines = Vec::new();
        for line in &self.lines {
            let shape = match line.kind {
                Kind::Context => line.old.is_some() && line.new.is_some(),
                Kind::Added => line.old.is_none() && line.new.is_some(),
                Kind::Removed => line.old.is_some() && line.new.is_none(),
            };
            if !shape {
                return Err(invalid(format!(
                    "a {} line has the wrong line numbers",
                    line.kind.name()
                )));
            }
            let next = |last: Option<u64>, n: Option<u64>| match (last, n) {
                (Some(l), Some(n)) => n == l + 1,
                _ => n.is_none_or(|n| n > 0),
            };
            if !next(last_old, line.old) || !next(last_new, line.new) {
                return Err(invalid("the lines must follow each other, in one hunk"));
            }
            last_old = line.old.or(last_old);
            last_new = line.new.or(last_new);
            if let Some(n) = line.new {
                new = Some((new.map_or(n, |r| r.0), n));
            }
            if let (Kind::Removed, Some(o)) = (line.kind, line.old) {
                removed = Some((removed.map_or(o, |r| r.0), o));
            }
            if lines.len() < MAX_LINES {
                lines.push(NoteLine {
                    text: clean_input(&line.text)
                        .chars()
                        .take(MAX_LINE_CHARS)
                        .collect(),
                    ..line.clone()
                });
            }
        }
        Ok(Pinned {
            path,
            more: (self.lines.len() - lines.len()) as u64,
            lines,
            new,
            removed,
            note,
        })
    }
}

// ---- The block ----

/// One note in the block, numbered `n`.
fn entry(n: usize, note: &ReviewNote) -> String {
    let p = &note.pinned;
    let mut out = format!("{n}. {}  {}\n", quote(&p.path), note.location);
    for line in &p.lines {
        out.push_str(&format!("   {} {}\n", line.kind.sign(), quote(&line.text)));
    }
    if p.more > 0 {
        let s = if p.more == 1 { "" } else { "s" };
        out.push_str(&format!("   ({} more line{s})\n", p.more));
    }
    out.push_str(&format!("   note: {}\n", tagged_note_text(&p.note, TAG)));
    out
}

/// The `<review-notes>` block for `notes` on `branch` (diffed against
/// `base`), and the ids of the notes it carries: all of them, unless the
/// block would pass [`MAX_BLOCK_BYTES`] (the rest wait for the next
/// prompt).
pub fn block(branch: &str, base: &str, notes: &[&ReviewNote]) -> (String, Vec<i64>) {
    let mut out = format!(
        "<review-notes branch={} base={}>\n",
        quote(branch),
        quote(base)
    );
    let mut ids = Vec::new();
    for note in notes {
        let e = entry(ids.len() + 1, note);
        if !ids.is_empty() && out.len() + e.len() > MAX_BLOCK_BYTES {
            break;
        }
        out.push_str(&e);
        ids.push(note.id);
    }
    out.push_str("</review-notes>");
    (out, ids)
}

// ---- Reading a block back ----

/// The notes a sent prompt carried, read back from its `<review-notes>`
/// block ([`split_block`]): what the conversation shows under the prompt.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentReviewNotes {
    pub branch: String,
    pub base: String,
    pub notes: Vec<SentReviewNote>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentReviewNote {
    pub path: String,
    /// `line 42`, `lines 19–20 (old 19)`, `old line 19, removed`.
    pub location: String,
    pub lines: Vec<SentLine>,
    /// Lines past those shown.
    pub more: u64,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentLine {
    /// `context`, `added` or `removed`.
    pub kind: &'static str,
    pub text: String,
}

/// Text from a block, cleaned and cut to `max` characters.
fn bounded(s: &str, max: usize) -> String {
    clean_input(s).chars().take(max).collect()
}

/// A whole block, as [`block`] writes it, from its opening tag to its
/// closing one; `None` for anything else.
fn parse_block(text: &str) -> Option<SentReviewNotes> {
    let mut lines = text.lines().peekable();
    let head = lines.next()?.strip_prefix("<review-notes branch=")?;
    let (branch, rest) = unquote(head)?;
    let base = unquote_all(rest.strip_prefix(" base=")?.strip_suffix('>')?)?;
    let mut notes = Vec::new();
    loop {
        let line = lines.next()?;
        if line == "</review-notes>" {
            if lines.next().is_some() {
                return None;
            }
            break;
        }
        if notes.len() >= MAX_UNSENT {
            return None;
        }
        // `N. "path"  location`.
        let (n, entry) = line.split_once(". ")?;
        if n.parse::<usize>().ok()? != notes.len() + 1 {
            return None;
        }
        let (path, location) = unquote(entry)?;
        let location = location.strip_prefix("  ")?;
        if location.trim().is_empty() || location.contains('"') {
            return None;
        }
        let mut shown = Vec::new();
        let mut more = 0;
        let mut first = None;
        for line in lines.by_ref() {
            if let Some(note) = line.strip_prefix("   note: ") {
                first = Some(note);
                break;
            }
            let detail = line.strip_prefix("   ")?;
            if let Some(count) = detail.strip_prefix('(').and_then(|d| {
                d.strip_suffix(" more lines)")
                    .or_else(|| d.strip_suffix(" more line)").filter(|n| *n == "1"))
            }) {
                more = count.parse().ok()?;
                continue;
            }
            let mut chars = detail.chars();
            let kind = Kind::from_sign(chars.next()?)?;
            let text = unquote_all(chars.as_str().strip_prefix(' ')?)?;
            if shown.len() >= MAX_LINES {
                return None;
            }
            shown.push(SentLine {
                kind: kind.name(),
                text: bounded(&text, MAX_LINE_CHARS),
            });
        }
        let first = first?;
        if shown.is_empty() {
            return None;
        }
        let mut rest = Vec::new();
        while let Some(more) = lines.peek().and_then(|l| l.strip_prefix("         ")) {
            rest.push(more);
            lines.next();
        }
        notes.push(SentReviewNote {
            path: bounded(&path, MAX_PATH_CHARS),
            location: bounded(location, MAX_LOCATION_CHARS),
            lines: shown,
            more,
            note: bounded(&tagged_unnote(first, &rest, TAG), MAX_NOTE_CHARS),
        });
    }
    if notes.is_empty() {
        return None;
    }
    Some(SentReviewNotes {
        branch: bounded(&branch, MAX_PATH_CHARS),
        base: bounded(&base, MAX_PATH_CHARS),
        notes,
    })
}

/// A prompt's text without the `<review-notes>` block strata added to it
/// ([`block`]), and the notes it carried; `None` when it has no block that
/// reads back whole. As [`super::design::split_block`] does for design
/// notes, and with the same caveat: a well-formed block the user typed
/// reads back too.
pub fn split_block(text: &str) -> Option<(String, SentReviewNotes)> {
    split_tagged(
        text,
        "<review-notes branch=",
        "\n</review-notes>",
        parse_block,
    )
}

// ---- The table ----

/// Every stored note, by agent, oldest first.
pub fn load(conn: &Connection) -> rusqlite::Result<BTreeMap<String, Vec<ReviewNote>>> {
    let mut out: BTreeMap<String, Vec<ReviewNote>> = BTreeMap::new();
    let mut stmt =
        conn.prepare("SELECT id, agent, body, created_at FROM review_notes ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    for row in rows {
        let (id, agent, body, created_at) = row?;
        let Ok(pinned) = serde_json::from_str::<Pinned>(&body) else {
            tracing::warn!("review note {id} is unreadable; skipped");
            continue;
        };
        out.entry(agent)
            .or_default()
            .push(ReviewNote::new(id, pinned, created_at));
    }
    Ok(out)
}

fn insert(conn: &Connection, agent: &str, pinned: &Pinned, at: i64) -> rusqlite::Result<i64> {
    let json = serde_json::to_string(pinned).unwrap_or_default();
    conn.execute(
        "INSERT INTO review_notes (agent, body, created_at) VALUES (?1, ?2, ?3)",
        params![agent, json, at],
    )?;
    Ok(conn.last_insert_rowid())
}

fn update(conn: &Connection, id: i64, pinned: &Pinned) -> rusqlite::Result<()> {
    let json = serde_json::to_string(pinned).unwrap_or_default();
    conn.execute(
        "UPDATE review_notes SET body = ?2 WHERE id = ?1",
        params![id, json],
    )?;
    Ok(())
}

fn delete_ids(conn: &Connection, ids: &[i64]) -> rusqlite::Result<()> {
    for id in ids {
        conn.execute("DELETE FROM review_notes WHERE id = ?1", [id])?;
    }
    Ok(())
}

/// Deletes every note of `agent`.
pub fn delete_agent(conn: &Connection, agent: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM review_notes WHERE agent = ?1", [agent])?;
    Ok(())
}

// ---- The service ----

impl AgentService {
    /// The hosted agent `id`, which notes can be pinned for: one with a
    /// worktree (a diff to pin them to).
    fn check_reviewable(inner: &mut Inner, id: &str) -> Result<(), RpcError> {
        Self::hosted(inner, id)?;
        if !inner.worktrees.contains_key(id) {
            return Err(invalid(format!("{id} has no worktree")));
        }
        Ok(())
    }

    /// `review.note.add`: pins a note to lines of the agent's diff.
    pub fn add_review_note(&self, id: &str, input: NoteInput) -> Result<ReviewNote, RpcError> {
        let pinned = input.checked()?;
        let mut inner = self.lock();
        Self::check_reviewable(&mut inner, id)?;
        let waiting = inner
            .review_notes
            .get(id)
            .map_or(0, |notes| notes.iter().filter(|n| n.unsent()).count());
        if waiting >= MAX_UNSENT {
            return Err(invalid(format!(
                "{id} has {MAX_UNSENT} unsent review notes; send or remove some first"
            )));
        }
        let now = now_ms();
        let note_id = insert(&self.store.conn(), id, &pinned, now).map_err(db_err)?;
        let note = ReviewNote::new(note_id, pinned, now);
        inner
            .review_notes
            .entry(id.to_owned())
            .or_default()
            .push(note.clone());
        self.publish(&mut inner);
        Ok(note)
    }

    fn review_note_mut<'a>(
        inner: &'a mut Inner,
        id: &str,
        note: i64,
    ) -> Result<&'a mut ReviewNote, RpcError> {
        let found = inner
            .review_notes
            .get_mut(id)
            .and_then(|notes| notes.iter_mut().find(|n| n.id == note))
            .ok_or_else(|| RpcError::not_found(format!("{id} has no unsent review note {note}")))?;
        if !found.unsent() {
            return Err(invalid(format!(
                "review note {note} is on its way to {id}; it cannot change now"
            )));
        }
        Ok(found)
    }

    /// `review.note.update`: changes an unsent note's text.
    pub fn update_review_note(
        &self,
        id: &str,
        note: i64,
        text: &str,
    ) -> Result<ReviewNote, RpcError> {
        let text = check_note(text)?;
        let mut inner = self.lock();
        let found = Self::review_note_mut(&mut inner, id, note)?;
        found.pinned.note = text;
        let updated = found.clone();
        update(&self.store.conn(), note, &updated.pinned).map_err(db_err)?;
        self.publish(&mut inner);
        Ok(updated)
    }

    /// `review.note.remove`: removes one unsent note.
    pub fn remove_review_note(&self, id: &str, note: i64) -> Result<(), RpcError> {
        let mut inner = self.lock();
        Self::review_note_mut(&mut inner, id, note)?;
        delete_ids(&self.store.conn(), &[note]).map_err(db_err)?;
        if let Some(notes) = inner.review_notes.get_mut(id) {
            notes.retain(|n| n.id != note);
            if notes.is_empty() {
                inner.review_notes.remove(id);
            }
        }
        self.publish(&mut inner);
        Ok(())
    }

    /// `review.note.clear`: removes every unsent note of the agent (those
    /// on their way stay).
    pub fn clear_review_notes(&self, id: &str) -> Result<(), RpcError> {
        let mut inner = self.lock();
        if !inner.agents.contains_key(id) {
            return Err(RpcError::not_found(format!("no agent {id}")));
        }
        let Some(notes) = inner.review_notes.get_mut(id) else {
            return Ok(());
        };
        let ids: Vec<i64> = notes.iter().filter(|n| n.unsent()).map(|n| n.id).collect();
        if ids.is_empty() {
            return Ok(());
        }
        delete_ids(&self.store.conn(), &ids).map_err(db_err)?;
        notes.retain(|n| !n.unsent());
        if notes.is_empty() {
            inner.review_notes.remove(id);
        }
        self.publish(&mut inner);
        Ok(())
    }

    /// Drops `id`'s notes, if it has any; the caller publishes.
    pub(super) fn drop_review_notes_locked(&self, inner: &mut Inner, id: &str) -> bool {
        if inner.review_notes.remove(id).is_none() {
            return false;
        }
        if let Err(err) = delete_agent(&self.store.conn(), id) {
            tracing::warn!("cannot delete the review notes of {id}: {err}");
        }
        true
    }

    /// The `<review-notes>` block for `id`'s unsent notes, and their ids;
    /// `None` without any. The notes it carries are on their way from now
    /// (out of the part, and unchangeable) under the prompt `uuid`, until
    /// [`Self::handed_review_notes`] or [`Self::restore_review_notes`].
    pub(super) async fn take_review_notes_block(
        &self,
        id: &str,
        uuid: &str,
    ) -> Option<(String, Vec<i64>)> {
        // The base the review diff showed ([`worktree::diff_base`]), asked
        // of git without the lock held, and only with notes to send.
        let tree = {
            let inner = self.lock();
            let waiting = inner
                .review_notes
                .get(id)
                .is_some_and(|notes| notes.iter().any(ReviewNote::unsent));
            waiting.then(|| inner.worktrees.get(id).cloned()).flatten()
        };
        let resolved = match tree {
            Some(w) => {
                let git = self.git();
                tokio::task::spawn_blocking(move || worktree::diff_base(&git, &w))
                    .await
                    .ok()
            }
            None => None,
        };
        let mut inner = self.lock();
        let (branch, base) = inner
            .worktrees
            .get(id)
            .map(|w| (w.branch.clone(), resolved.unwrap_or_else(|| w.base.clone())))
            .unwrap_or_default();
        let notes = inner.review_notes.get_mut(id)?;
        let unsent: Vec<&ReviewNote> = notes.iter().filter(|n| n.unsent()).collect();
        if unsent.is_empty() {
            return None;
        }
        let (text, ids) = block(&branch, &base, &unsent);
        for note in notes.iter_mut().filter(|n| ids.contains(&n.id)) {
            note.sending = Some(Sending {
                uuid: uuid.to_owned(),
                handed: false,
            });
        }
        self.publish(&mut inner);
        Some((text, ids))
    }

    /// The prompt `uuid` did not go: its notes wait to be sent again.
    pub(super) fn restore_review_notes(&self, id: &str, uuid: &str) {
        let mut inner = self.lock();
        let Some(notes) = inner.review_notes.get_mut(id) else {
            return;
        };
        let mut changed = false;
        for note in notes.iter_mut() {
            if note.sending.as_ref().is_some_and(|s| s.uuid == uuid) {
                note.sending = None;
                changed = true;
            }
        }
        if changed {
            self.publish(&mut inner);
        }
    }

    /// The held prompt `old` was sent again as `new` (#388): the notes on
    /// their way with it go with `new`.
    pub(super) fn rename_review_notes(inner: &mut Inner, id: &str, old: &str, new: &str) {
        for note in inner.review_notes.get_mut(id).into_iter().flatten() {
            if let Some(s) = note.sending.as_mut().filter(|s| s.uuid == old) {
                s.uuid = new.to_owned();
            }
        }
    }

    /// The host has the prompt `uuid`: its notes go once the session takes
    /// it, and come back if it leaves untaken ([`Self::settle_review_notes`]).
    pub(super) fn handed_review_notes(&self, id: &str, uuid: &str) {
        let mut inner = self.lock();
        let Some(notes) = inner.review_notes.get_mut(id) else {
            return;
        };
        for note in notes.iter_mut() {
            if let Some(s) = note.sending.as_mut().filter(|s| s.uuid == uuid) {
                s.handed = true;
            }
        }
        self.publish(&mut inner);
    }

    /// Settles the notes whose prompt the host has, against what the
    /// session did with it (`live`): taken, they are deleted; untaken, they
    /// wait to be sent again; still queued, they stay on their way.
    fn settle_review_notes(&self, inner: &mut Inner) {
        let mut sent = Vec::new();
        for (id, notes) in inner.review_notes.iter_mut() {
            let mut live = inner.live.get_mut(id);
            let mut uuids: Vec<String> = notes
                .iter()
                .filter_map(|n| n.sending.as_ref().filter(|s| s.handed))
                .map(|s| s.uuid.clone())
                .collect();
            uuids.dedup();
            for uuid in uuids {
                let untaken = live.as_mut().is_some_and(|l| l.was_untaken(&uuid));
                let taken = !untaken && live.as_ref().is_none_or(|l| l.taken(&uuid));
                if !untaken && !taken {
                    continue;
                }
                for note in notes.iter_mut() {
                    if note.sending.as_ref().is_some_and(|s| s.uuid == uuid) {
                        note.sending = None;
                        if taken {
                            sent.push(note.id);
                        }
                    }
                }
                if untaken {
                    tracing::info!(
                        "{id}'s prompt {uuid} was not taken: its review notes wait again"
                    );
                }
            }
            notes.retain(|n| !sent.contains(&n.id));
        }
        inner.review_notes.retain(|_, notes| !notes.is_empty());
        if !sent.is_empty() {
            if let Err(err) = delete_ids(&self.store.conn(), &sent) {
                tracing::warn!("cannot delete sent review notes: {err}");
            }
        }
    }

    /// Publishes the `reviewNotes` part: agent id → its unsent notes (not
    /// those on their way). Settles the notes on their way first.
    pub(super) fn publish_review_notes(&self, inner: &mut Inner) {
        self.settle_review_notes(inner);
        let part: BTreeMap<&String, Vec<&ReviewNote>> = inner
            .review_notes
            .iter()
            .map(|(id, notes)| (id, notes.iter().filter(|n| n.unsent()).collect::<Vec<_>>()))
            .filter(|(_, notes)| !notes.is_empty())
            .collect();
        self.hub.set(
            "reviewNotes",
            serde_json::to_value(part).unwrap_or_default(),
        );
    }
}

// ---- Methods ----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddParams {
    agent: String,
    note: NoteInput,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateParams {
    agent: String,
    id: i64,
    note: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveParams {
    agent: String,
    id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentParams {
    agent: String,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    let s = service.clone();
    registry.register("review.note.add", move |p: AddParams| {
        let s = s.clone();
        async move { s.add_review_note(&p.agent, p.note) }
    });
    let s = service.clone();
    registry.register("review.note.update", move |p: UpdateParams| {
        let s = s.clone();
        async move { s.update_review_note(&p.agent, p.id, &p.note) }
    });
    let s = service.clone();
    registry.register("review.note.remove", move |p: RemoveParams| {
        let s = s.clone();
        async move { s.remove_review_note(&p.agent, p.id).map(|()| Value::Null) }
    });
    let s = service;
    registry.register("review.note.clear", move |p: AgentParams| {
        let s = s.clone();
        async move { s.clear_review_notes(&p.agent).map(|()| Value::Null) }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input(lines: Value, note: &str) -> NoteInput {
        serde_json::from_value(json!({"path": "shell/lock/Fade.qml", "lines": lines, "note": note}))
            .unwrap()
    }

    fn pinned(lines: Value, note: &str) -> Pinned {
        input(lines, note).checked().unwrap()
    }

    fn added(n: u64, text: &str) -> Value {
        json!({"kind": "added", "new": n, "text": text})
    }

    #[test]
    fn lines_are_checked() {
        let ok = pinned(
            json!([
                {"kind": "context", "old": 18, "new": 18, "text": "    id: fade"},
                {"kind": "removed", "old": 19, "text": "    duration: 200"},
                added(19, "    duration: 450"),
                added(20, "    easing: 0.8"),
            ]),
            "  Use Theme.motionSlow  ",
        );
        assert_eq!(ok.new, Some((18, 20)));
        assert_eq!(ok.removed, Some((19, 19)));
        assert_eq!(ok.note, "Use Theme.motionSlow");
        assert_eq!(location(&ok), "lines 18–20 (old 19)");

        // Numbers that do not fit the kind, a gap, nothing at all.
        for bad in [
            json!([{"kind": "added", "old": 3, "new": 3, "text": "x"}]),
            json!([{"kind": "removed", "new": 3, "text": "x"}]),
            json!([{"kind": "context", "new": 3, "text": "x"}]),
            json!([added(3, "a"), added(5, "b")]),
            json!([added(3, "a"), added(3, "b")]),
            json!([added(0, "a")]),
            json!([]),
        ] {
            assert!(input(bad.clone(), "n").checked().is_err(), "{bad}");
        }
        assert!(input(json!([added(1, "a")]), "  ").checked().is_err());
        let long = "x".repeat(MAX_NOTE_CHARS + 1);
        assert!(input(json!([added(1, "a")]), &long).checked().is_err());
        let mut two_lines = input(json!([added(1, "a")]), "n");
        two_lines.path = "a\nb".into();
        assert!(two_lines.checked().is_err());
        // Unknown fields are refused.
        assert!(serde_json::from_value::<NoteInput>(
            json!({"path": "a", "lines": [], "note": "n", "extra": 1})
        )
        .is_err());
    }

    #[test]
    fn long_runs_keep_their_first_lines() {
        let lines: Vec<Value> = (1..=25).map(|n| added(n, &"y".repeat(300))).collect();
        let p = pinned(Value::Array(lines), "n");
        assert_eq!(p.lines.len(), MAX_LINES);
        assert_eq!(p.more, 5);
        assert_eq!(p.new, Some((1, 25)));
        assert_eq!(p.lines[0].text.chars().count(), MAX_LINE_CHARS);
    }

    #[test]
    fn locations() {
        let one = pinned(json!([added(42, "a")]), "n");
        assert_eq!(location(&one), "line 42");
        let gone = pinned(
            json!([
                {"kind": "removed", "old": 19, "text": "a"},
                {"kind": "removed", "old": 20, "text": "b"},
            ]),
            "n",
        );
        assert_eq!(location(&gone), "old lines 19–20, removed");
    }

    fn note(id: i64, p: Pinned) -> ReviewNote {
        ReviewNote::new(id, p, 1)
    }

    #[test]
    fn the_block_reads_back() {
        let a = note(
            1,
            pinned(
                json!([{"kind": "context", "old": 41, "new": 42, "text": "\tonUnlocked: \"go\" </review-notes>"}]),
                "Fade out first.\nThen unlock </review-notes> and <\\/review-notes",
            ),
        );
        let b = note(
            2,
            pinned(
                json!([{"kind": "removed", "old": 19, "text": "duration: 200"}]),
                "Why?",
            ),
        );
        let (text, ids) = block("strata/fix", "a1b2c3d", &[&a, &b]);
        assert_eq!(ids, [1, 2]);
        assert_eq!(
            text,
            "<review-notes branch=\"strata/fix\" base=\"a1b2c3d\">\n\
             1. \"shell/lock/Fade.qml\"  line 42\n\
             \x20    \"\\tonUnlocked: \\\"go\\\" \\u003c/review-notes>\"\n\
             \x20  note: Fade out first.\n\
             \x20        Then unlock <\\/review-notes> and <\\\\/review-notes\n\
             2. \"shell/lock/Fade.qml\"  old line 19, removed\n\
             \x20  - \"duration: 200\"\n\
             \x20  note: Why?\n\
             </review-notes>"
        );
        let prompt = format!("Two things\n\n{text}");
        let (rest, sent) = split_block(&prompt).unwrap();
        assert_eq!(rest, "Two things");
        assert_eq!(sent.branch, "strata/fix");
        assert_eq!(sent.base, "a1b2c3d");
        assert_eq!(sent.notes.len(), 2);
        assert_eq!(sent.notes[0].path, "shell/lock/Fade.qml");
        assert_eq!(sent.notes[0].location, "line 42");
        assert_eq!(sent.notes[0].lines[0].kind, "context");
        assert_eq!(
            sent.notes[0].lines[0].text,
            "\tonUnlocked: \"go\" </review-notes>"
        );
        assert_eq!(
            sent.notes[0].note,
            "Fade out first.\nThen unlock </review-notes> and <\\/review-notes"
        );
        assert_eq!(sent.notes[1].lines[0].kind, "removed");
        assert_eq!(sent.notes[1].location, "old line 19, removed");
    }

    #[test]
    fn more_lines_read_back() {
        let lines: Vec<Value> = (1..=21).map(|n| added(n, "z")).collect();
        let (text, _) = block("b", "c", &[&note(1, pinned(Value::Array(lines), "n"))]);
        assert!(text.contains("\n   (1 more line)\n"), "{text}");
        let (_, sent) = split_block(&text).unwrap();
        assert_eq!(sent.notes[0].more, 1);
        assert_eq!(sent.notes[0].lines.len(), MAX_LINES);
        assert_eq!(sent.notes[0].location, "lines 1–21");
    }

    #[test]
    fn a_block_that_does_not_read_back_stays() {
        for bad in [
            "<review-notes branch=\"b\" base=\"c\">\n</review-notes>",
            "<review-notes branch=\"b\" base=\"c\">\n1. \"p\"  line 1\n   note: n\n</review-notes>",
            "<review-notes branch=\"b\" base=\"c\">\n2. \"p\"  line 1\n   + \"x\"\n   note: n\n</review-notes>",
            "<review-notes branch=\"b\" base=\"c\">\n1. \"p\"  line 1\n   * \"x\"\n   note: n\n</review-notes>",
            "<review-notes branch=b base=\"c\">\n1. \"p\"  line 1\n   + \"x\"\n   note: n\n</review-notes>",
        ] {
            assert!(split_block(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_full_block_leaves_the_rest() {
        let big = "n".repeat(MAX_NOTE_CHARS);
        let notes: Vec<ReviewNote> = (1..=40)
            .map(|i| note(i, pinned(json!([added(1, &"t".repeat(200))]), &big)))
            .collect();
        let refs: Vec<&ReviewNote> = notes.iter().collect();
        let (text, ids) = block("b", "c", &refs);
        assert!(text.len() <= MAX_BLOCK_BYTES, "{}", text.len());
        assert!(ids.len() < 40 && !ids.is_empty());
    }
}
