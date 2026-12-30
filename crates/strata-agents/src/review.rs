//! Diff review (#66): what a hosted agent changed in its worktree, by file
//! and hunk (`agent.diff`), and what happens to its branch next. Merge
//! brings it into the branch the repository's checkout is on, rebase moves
//! it onto that branch, dismiss closes the review and leaves everything as
//! it is, and discard (`agent.discard`, in `host`) throws it away.
//!
//! - **The diff is untrusted text.** It is what the agent wrote: plain
//!   text, cleaned as tool input is (`clean_input`: control and bidi
//!   characters go, one at a time, so nothing printable is hidden), with
//!   long lines cut, and bounded in files, lines and bytes read.
//! - **Lines are coloured by syntax** in the file's language (its
//!   extension, or its name: `Makefile`): each hunk is highlighted as two
//!   texts, the old (context and removed lines) and the new (context and
//!   added lines), so a string or comment over several lines stays one, and
//!   each line gets its part as `spans` (a context line the new text's).
//!   Only the lines shown are highlighted, and at most [`MAX_HIGHLIGHT`]
//!   bytes of them in one diff: highlighting hostile code can take a second
//!   or more, and the diff is made off the async runtime. Files past that,
//!   hunks past [`highlight::MAX_BYTES`] and unknown languages stay plain.
//! - **git gets nothing it could read as an option.** Branches go to it as
//!   full refs (`refs/heads/<name>`), commits as ids, and paths only after
//!   `--`. No external diff or textconv driver runs, and no editor.
//! - **Merge and rebase never force.** A checkout with uncommitted changes,
//!   one not on a branch, an operation already under way, an agent still
//!   working or a conflict refuses them (`GIT_REFUSED`) with the reason,
//!   before anything changes. A merge or rebase that stops anyway is
//!   aborted, which puts everything back.
//! - **The review state** is `reviewed_at` on the worktree: merging or
//!   dismissing sets it. An agent awaits review while it is done and was
//!   not reviewed since it became done.

use std::collections::HashSet;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use serde::Serialize;
use strata_ipc::{codes, RpcError};

use super::host::{Claim, ClaimKind};
use super::messages::highlight::{self, Span};
use super::messages::text::cut_input;
use super::worktree::{self, DiffStat, Worktree};
use super::{now_ms, work, AgentService, Inner};

/// Files shown; the rest are counted in `omittedFiles`.
pub const MAX_FILES: usize = 300;
/// Lines shown in all, and in one file.
pub const MAX_LINES: usize = 5000;
pub const MAX_FILE_LINES: usize = 1500;
/// Characters kept of one line.
pub const MAX_LINE_CHARS: usize = 400;
/// How much of the patch is read at most.
const MAX_PATCH_BYTES: usize = 8 << 20;
/// A new file larger than this is shown without its lines.
const MAX_NEW_FILE_BYTES: u64 = 1 << 20;
/// Bytes of lines highlighted in one diff, at most (a context line counts
/// twice, in the old and the new text): four hunks at the highlighter's own
/// limit, a few seconds of hostile code at worst.
pub const MAX_HIGHLIGHT: usize = 64 * 1024;

/// An agent's work: its worktree against [`worktree::diff_base`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub agent: String,
    pub branch: String,
    /// Where the agent's own work starts ([`worktree::diff_base`]).
    pub base: String,
    /// The branch the repository's checkout is on: what merge goes into
    /// and rebase goes onto. `None` when the checkout is not on a branch,
    /// or on one without a commit.
    pub target: Option<String>,
    /// Commits on the branch since `base`.
    pub commits: u64,
    /// The commits discarding loses ([`lost_revs`]). `None` when git
    /// could not count them.
    pub unmerged: Option<u64>,
    /// What the worktree has checked out instead of `branch`. The files and
    /// `commits` are that work, not the branch's.
    pub checked_out: Option<CheckedOut>,
    /// Pages in the worktree's `.strata/design/`, which git ignores.
    pub designs: usize,
    /// Commits on `target` that the branch does not have.
    pub behind: u64,
    /// Part of the work is not committed (changed or new files): merge
    /// and rebase wait for it to be.
    pub uncommitted: bool,
    /// As `agent.diffStat` counts it, every file included.
    pub stat: DiffStat,
    pub files: Vec<FileDiff>,
    /// Files past [`MAX_FILES`], not in `files`.
    pub omitted_files: u64,
    /// A pull request can be opened from the branch: `gh` is signed in to
    /// github.com and `origin` is there ([`super::pull_request`]).
    pub can_pull_request: bool,
    /// The pull request last opened from the branch, if any.
    pub pull_request: Option<worktree::PullRequest>,
    /// Stands for the work this shows, for `expect` ([`super::work`]);
    /// `None` when strata cannot tell whether it changes.
    pub work: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckedOut {
    /// `None` for a commit on no branch.
    pub branch: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileStatus {
    Added,
    Deleted,
    Modified,
    Renamed,
    Copied,
    TypeChanged,
    /// New and never added to git.
    Untracked,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub path: String,
    /// Where a renamed or copied file came from.
    pub old_path: Option<String>,
    pub status: FileStatus,
    /// Its change, or part of it, is not committed.
    pub uncommitted: bool,
    pub binary: bool,
    pub insertions: u64,
    pub deletions: u64,
    pub hunks: Vec<Hunk>,
    /// Lines are missing: past the limits, cut short, or too large to read.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    /// `@@ -12,7 +12,9 @@ fn context`.
    pub header: String,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LineKind {
    Context,
    Added,
    Removed,
    /// `\ No newline at end of file`.
    Note,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub kind: LineKind,
    /// Line numbers before and after, where the line has one.
    pub old: Option<u64>,
    pub new: Option<u64>,
    pub text: String,
    /// `text` coloured by syntax; left out when it is not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spans: Option<Vec<Span>>,
}

/// What `agent.merge` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Merged {
    /// The branch it went into.
    pub into: String,
    /// That branch's commit now.
    pub commit: String,
    /// The branch had nothing it did not have already.
    pub up_to_date: bool,
    pub fast_forward: bool,
}

/// What `agent.rebase` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rebased {
    /// The branch it was rebased onto.
    pub onto: String,
    /// The worktree's base from now on: that branch's commit.
    pub base: String,
    /// The branch had that commit already; nothing changed.
    pub up_to_date: bool,
}

pub(super) fn refused(message: impl Into<String>) -> RpcError {
    RpcError::new(codes::GIT_REFUSED, message)
}

// ---- git ----

/// No editor and no prompt: git must never wait for a person here.
pub(super) const QUIET: &[(&str, &str)] = &[
    ("GIT_EDITOR", ":"),
    ("GIT_SEQUENCE_EDITOR", ":"),
    ("GIT_MERGE_AUTOEDIT", "no"),
    ("GIT_TERMINAL_PROMPT", "0"),
];

pub(super) fn run(program: &str, dir: &Path, args: &[&str]) -> Result<Output, String> {
    worktree::command(program, dir)
        .args(args)
        .envs(QUIET.iter().copied())
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))
}

/// git's error output, or what it ran if it said nothing.
pub(super) fn error_of(out: &Output, args: &[&str]) -> String {
    let err = String::from_utf8_lossy(&out.stderr);
    let err = cut_input(err.trim(), 2000).0;
    if err.is_empty() {
        format!("git {} failed", args.join(" "))
    } else {
        err
    }
}

/// Runs git and returns its output untrimmed (`-z` output may start with
/// a space).
pub(super) fn run_ok(program: &str, dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = run(program, dir, args)?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(error_of(&out, args))
    }
}

/// Runs git and reads at most `max` bytes of its output; whether it had
/// more.
fn run_bounded(
    program: &str,
    dir: &Path,
    args: &[&str],
    max: usize,
) -> Result<(Vec<u8>, bool), String> {
    let mut child = worktree::command(program, dir)
        .args(args)
        .envs(QUIET.iter().copied())
        .stdout(Stdio::piped())
        // Not read: a full pipe would block git while this reads stdout.
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    let mut out = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        stdout
            .take(max as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|e| format!("cannot read git's output: {e}"))?;
    }
    let cut = out.len() > max;
    if cut {
        out.truncate(max);
        let _ = child.kill();
    }
    let status = child
        .wait()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if !cut && !status.success() {
        return Err(format!("git {} failed", args.join(" ")));
    }
    Ok((out, cut))
}

/// `-z` output as its fields (the empty one after the last NUL dropped).
fn fields(bytes: &[u8]) -> Vec<&[u8]> {
    let mut out: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
    if out.last().is_some_and(|f| f.is_empty()) {
        out.pop();
    }
    out
}

pub(super) fn text(bytes: &[u8]) -> String {
    cut_input(&String::from_utf8_lossy(bytes), 4096).0
}

pub(super) fn trimmed(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

/// The ref the checkout at `dir` is on (`refs/heads/main`), or `None` when
/// it is not on a branch.
fn head_ref(program: &str, dir: &Path) -> Option<String> {
    run_ok(program, dir, &["symbolic-ref", "--quiet", "HEAD"])
        .ok()
        .map(|o| trimmed(&o))
        .filter(|r| r.starts_with("refs/heads/"))
}

pub(super) fn short(reference: &str) -> String {
    let name = reference.strip_prefix("refs/heads/").unwrap_or(reference);
    cut_input(name, 256).0
}

pub(super) fn commit_of(program: &str, dir: &Path, rev: &str) -> Result<String, String> {
    let spec = format!("{rev}^{{commit}}");
    run_ok(
        program,
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &spec,
        ],
    )
    .map(|o| trimmed(&o))
}

fn is_ancestor(program: &str, dir: &Path, ancestor: &str, of: &str) -> bool {
    run(
        program,
        dir,
        &[
            "merge-base",
            "--is-ancestor",
            "--end-of-options",
            ancestor,
            of,
        ],
    )
    .is_ok_and(|o| o.status.success())
}

/// The commits in `range`; an error is not none.
pub(super) fn count(program: &str, dir: &Path, range: &str) -> Result<u64, String> {
    rev_count(program, dir, &["--end-of-options", range])
}

fn rev_count(program: &str, dir: &Path, revs: &[&str]) -> Result<u64, String> {
    let args = [&["rev-list", "--count"], revs, &["--"]].concat();
    let out = trimmed(&run_ok(program, dir, &args)?);
    out.parse()
        .map_err(|_| format!("git counted {out:?} commits"))
}

/// The branch the repository's checkout is on, if it has a commit.
pub(super) fn target_ref(program: &str, repo: &Path) -> Option<String> {
    head_ref(program, repo).filter(|r| commit_of(program, repo, r).is_ok())
}

/// The commits that go with an agent's branch and worktree, as
/// `git rev-list` takes them.
pub(super) struct LostCommits {
    dir: PathBuf,
    /// Empty when there are none.
    revs: Vec<String>,
}

impl LostCommits {
    fn count(&self, program: &str) -> Result<u64, String> {
        if self.revs.is_empty() {
            return Ok(0);
        }
        let revs: Vec<&str> = self.revs.iter().map(String::as_str).collect();
        rev_count(program, &self.dir, &revs)
    }

    /// Their ids, a line each.
    pub(super) fn list(&self, program: &str) -> Result<Vec<u8>, String> {
        if self.revs.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec!["rev-list"];
        args.extend(self.revs.iter().map(String::as_str));
        args.push("--");
        run_ok(program, &self.dir, &args)
    }
}

/// The commits that go with the agent's branch and worktree: those of the
/// branch, and of a worktree on no branch, that neither the checkout's
/// branch nor any other has. Without a `target` those before `base` are not
/// the agent's either. `has_branch`: the branch is there; `detached`: the
/// worktree is, on no branch; `present`: it is there at all.
pub(super) fn lost_revs(
    w: &Worktree,
    target: Option<&str>,
    base: &str,
    has_branch: bool,
    detached: bool,
    present: bool,
) -> LostCommits {
    let branch = format!("refs/heads/{}", w.branch);
    let dir = PathBuf::from(if present { &w.path } else { &w.repo });
    let mut revs = Vec::new();
    if has_branch {
        revs.push(branch.as_str());
    }
    if detached {
        revs.push("HEAD");
    }
    if revs.is_empty() {
        let revs = Vec::new();
        return LostCommits { dir, revs };
    }
    // Every branch but the one that goes; no `*` can be in a branch's name.
    let exclude = format!("--exclude={}", w.branch);
    let kept = target.filter(|t| *t != branch).unwrap_or(base);
    revs.extend(["--not", kept, &exclude, "--branches"]);
    let revs = revs.into_iter().map(str::to_owned).collect();
    LostCommits { dir, revs }
}

/// The pages an agent left in `.strata/design/`; `plan.html` is strata's.
fn design_pages(dir: &Path) -> usize {
    std::fs::read_dir(dir.join(".strata/design"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name())
        .filter(|n| Path::new(n).extension().is_some_and(|x| x == "html") && n != "plan.html")
        .count()
}

/// "a, b and 3 more".
pub(super) fn some_of(paths: &[String]) -> String {
    const SHOWN: usize = 3;
    let mut out = paths
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if paths.len() > SHOWN {
        out.push_str(&format!(" and {} more", paths.len() - SHOWN));
    }
    out
}

/// The paths `git status --porcelain -z` lists.
fn status_paths(out: &[u8]) -> Vec<String> {
    let mut paths = Vec::new();
    let mut entries = fields(out).into_iter();
    while let Some(entry) = entries.next() {
        if entry.len() < 4 {
            continue;
        }
        paths.push(text(&entry[3..]));
        // A rename or copy is followed by where it came from.
        if matches!(entry[0], b'R' | b'C') || matches!(entry[1], b'R' | b'C') {
            entries.next();
        }
    }
    paths
}

/// The checkout at `dir` has no uncommitted changes (also new files, with
/// `untracked`); else the changed paths.
pub(super) fn changes(program: &str, dir: &Path, untracked: bool) -> Result<Vec<String>, String> {
    let mode = if untracked {
        "--untracked-files=normal"
    } else {
        "--untracked-files=no"
    };
    let out = run_ok(program, dir, &["status", "--porcelain", "-z", mode])?;
    Ok(status_paths(&out))
}

/// A merge, rebase, cherry-pick or revert under way in the checkout at
/// `dir`.
pub(super) fn operation_under_way(
    program: &str,
    dir: &Path,
) -> Result<Option<&'static str>, String> {
    const STATES: [(&str, &str); 5] = [
        ("MERGE_HEAD", "a merge"),
        ("rebase-merge", "a rebase"),
        ("rebase-apply", "a rebase"),
        ("CHERRY_PICK_HEAD", "a cherry-pick"),
        ("REVERT_HEAD", "a revert"),
    ];
    let mut args = vec!["rev-parse", "--path-format=absolute"];
    for (name, _) in STATES {
        args.extend(["--git-path", name]);
    }
    let out = run_ok(program, dir, &args)?;
    let out = String::from_utf8_lossy(&out);
    Ok(out
        .lines()
        .zip(STATES)
        .find(|(path, _)| Path::new(path).symlink_metadata().is_ok())
        .map(|(_, (_, what))| what))
}

/// The repository and worktree directories, both still there, and the
/// branch.
pub(super) fn check_tree(program: &str, w: &Worktree) -> Result<(), RpcError> {
    if !Path::new(&w.repo).is_dir() {
        return Err(RpcError::not_found(format!(
            "the repository {} is gone",
            w.repo
        )));
    }
    if !Path::new(&w.path).is_dir() {
        return Err(RpcError::not_found(format!(
            "the worktree {} is gone",
            w.path
        )));
    }
    if !worktree::branch_exists(program, Path::new(&w.repo), &w.branch) {
        return Err(RpcError::not_found(format!(
            "the branch {} is gone",
            w.branch
        )));
    }
    Ok(())
}

/// The agent's work is all committed: merging or rebasing would leave the
/// rest behind.
pub(super) fn check_committed(program: &str, w: &Worktree, verb: &str) -> Result<(), RpcError> {
    let dir = Path::new(&w.path);
    let dirty = changes(program, dir, true).map_err(RpcError::internal)?;
    if !dirty.is_empty() {
        return Err(refused(format!(
            "{} has uncommitted changes ({}) in {}: ask the agent to commit them, then {verb} again",
            w.branch,
            some_of(&dirty),
            w.path
        )));
    }
    if let Some(what) = operation_under_way(program, dir).map_err(RpcError::internal)? {
        return Err(refused(format!("{what} is under way in {}", w.path)));
    }
    Ok(())
}

/// The ref the repository's checkout is on: what merge and rebase aim at.
pub(super) fn target(program: &str, w: &Worktree) -> Result<String, RpcError> {
    let repo = Path::new(&w.repo);
    let Some(target) = head_ref(program, repo) else {
        return Err(refused(format!(
            "{} is not on a branch (its HEAD is detached): check out the branch to merge into first",
            w.repo
        )));
    };
    if commit_of(program, repo, &target).is_err() {
        return Err(refused(format!(
            "{} has no commit yet in {}: check out the branch to merge into first",
            short(&target),
            w.repo
        )));
    }
    Ok(target)
}

/// The worktree has the agent's branch checked out: else what was shown is
/// not what merging, rebasing or pushing the branch would move.
pub(super) fn check_on_branch(program: &str, w: &Worktree) -> Result<(), RpcError> {
    let head = head_ref(program, Path::new(&w.path));
    if head.as_deref() != Some(format!("refs/heads/{}", w.branch).as_str()) {
        return Err(refused(format!(
            "{} is not on the branch {}: check it out there first",
            w.path, w.branch
        )));
    }
    Ok(())
}

// ---- The diff ----

struct Entry {
    status: FileStatus,
    path: Vec<u8>,
    old_path: Option<Vec<u8>>,
    insertions: u64,
    deletions: u64,
    binary: bool,
}

/// `git diff --name-status -z`: "M\0path\0", or "R100\0from\0to\0".
fn name_status(out: &[u8]) -> Vec<(FileStatus, Vec<u8>, Option<Vec<u8>>)> {
    let mut list = Vec::new();
    let mut f = fields(out).into_iter();
    while let Some(code) = f.next() {
        let status = match code.first() {
            Some(b'A') => FileStatus::Added,
            Some(b'D') => FileStatus::Deleted,
            Some(b'R') => FileStatus::Renamed,
            Some(b'C') => FileStatus::Copied,
            Some(b'T') => FileStatus::TypeChanged,
            _ => FileStatus::Modified,
        };
        if matches!(status, FileStatus::Renamed | FileStatus::Copied) {
            let (Some(from), Some(to)) = (f.next(), f.next()) else {
                break;
            };
            list.push((status, to.to_vec(), Some(from.to_vec())));
        } else if let Some(path) = f.next() {
            list.push((status, path.to_vec(), None));
        }
    }
    list
}

/// `git diff --numstat -z`: "added\tdeleted\tpath\0", or for a rename
/// "added\tdeleted\t\0from\0to\0"; `-` counts for a binary file.
fn numstat(out: &[u8]) -> Vec<(Option<u64>, Option<u64>)> {
    let mut list = Vec::new();
    let mut f = fields(out).into_iter();
    while let Some(entry) = f.next() {
        let mut cols = entry.splitn(3, |&b| b == b'\t');
        let (Some(added), Some(deleted), Some(path)) = (cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        if path.is_empty() {
            f.next();
            f.next();
        }
        let n = |c: &[u8]| std::str::from_utf8(c).ok().and_then(|s| s.parse().ok());
        list.push((n(added), n(deleted)));
    }
    list
}

/// One file's part of a patch.
#[derive(Default)]
struct Section {
    binary: bool,
    hunks: Vec<Hunk>,
    truncated: bool,
}

/// How many lines may still be shown.
struct Budget {
    total: usize,
}

impl Budget {
    /// Takes one line for a file that shows `shown` already.
    fn take(&mut self, shown: usize) -> bool {
        if self.total == 0 || shown >= MAX_FILE_LINES {
            return false;
        }
        self.total -= 1;
        true
    }
}

/// `@@ -12,7 +12,9 @@`: the first old and new line numbers.
fn hunk_start(header: &str) -> (u64, u64) {
    let mut old = 0;
    let mut new = 0;
    for part in header.split_whitespace().skip(1).take(2) {
        let n = part
            .get(1..)
            .unwrap_or_default()
            .split(',')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        if part.starts_with('-') {
            old = n;
        } else if part.starts_with('+') {
            new = n;
        }
    }
    (old, new)
}

fn line(kind: LineKind, old: Option<u64>, new: Option<u64>, raw: &[u8]) -> (Line, bool) {
    let (text, cut) = cut_input(&String::from_utf8_lossy(raw), MAX_LINE_CHARS);
    (
        Line {
            kind,
            old,
            new,
            text,
            spans: None,
        },
        cut,
    )
}

/// Splits a patch into its files (one per `diff --git` header, in the
/// order git lists them) and their hunks, within `budget`. Only the first
/// `files` files keep their lines.
fn parse_patch(patch: &[u8], files: usize, budget: &mut Budget) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    let mut shown = 0;
    let (mut old, mut new) = (0, 0);
    let mut in_hunk = false;
    // Its last line ends with a newline like the others.
    let patch = patch.strip_suffix(b"\n").unwrap_or(patch);
    for raw in patch.split(|&b| b == b'\n') {
        if raw.starts_with(b"diff --git ") {
            sections.push(Section::default());
            shown = 0;
            in_hunk = false;
            continue;
        }
        let keep = sections.len() <= files;
        let Some(section) = sections.last_mut() else {
            continue;
        };
        if raw.starts_with(b"@@ ") {
            in_hunk = true;
            let header = String::from_utf8_lossy(raw);
            (old, new) = hunk_start(&header);
            if keep && budget.take(shown) {
                shown += 1;
                section.hunks.push(Hunk {
                    header: cut_input(&header, MAX_LINE_CHARS).0,
                    lines: Vec::new(),
                });
            } else {
                section.truncated = true;
            }
            continue;
        }
        if !in_hunk {
            if raw.starts_with(b"Binary files ") || raw.starts_with(b"GIT binary patch") {
                section.binary = true;
            }
            continue;
        }
        let (kind, o, n, rest) = match raw.first() {
            Some(b'+') => (LineKind::Added, None, Some(new), &raw[1..]),
            Some(b'-') => (LineKind::Removed, Some(old), None, &raw[1..]),
            Some(b'\\') => {
                let note = &raw[1..];
                (
                    LineKind::Note,
                    None,
                    None,
                    note.strip_prefix(b" ").unwrap_or(note),
                )
            }
            // An empty context line (`diff.suppressBlankEmpty`).
            None => (LineKind::Context, Some(old), Some(new), raw),
            Some(_) => (LineKind::Context, Some(old), Some(new), &raw[1..]),
        };
        if o.is_some() {
            old += 1;
        }
        if n.is_some() {
            new += 1;
        }
        if !keep || section.truncated || !budget.take(shown) {
            section.truncated = true;
            continue;
        }
        shown += 1;
        let (l, cut) = line(kind, o, n, rest);
        section.truncated |= cut;
        if let Some(hunk) = section.hunks.last_mut() {
            hunk.lines.push(l);
        }
    }
    sections
}

// ---- Syntax ----

/// The language of the file at `path`, for the highlighter: its extension,
/// or its name when it has none (`Makefile`, `.bashrc`).
fn language(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext,
        _ => name,
    }
}

/// One side of a hunk: the indices of its lines in the hunk, and the lines
/// as one text, each ending in a newline.
fn side(lines: &[Line], kind: LineKind) -> (Vec<usize>, String) {
    let mut at = Vec::new();
    let mut text = String::new();
    for (i, l) in lines.iter().enumerate() {
        if l.kind == LineKind::Context || l.kind == kind {
            at.push(i);
            text.push_str(&l.text);
            text.push('\n');
        }
    }
    (at, text)
}

/// `runs` over lines that each end in a newline, as each line's runs (the
/// newlines left out); `None` when they do not cover the lines exactly.
fn split_runs(runs: &[Span], lens: &[usize]) -> Option<Vec<Vec<Span>>> {
    let mut runs = runs.iter().copied();
    let mut run: Option<Span> = None;
    let mut out = Vec::with_capacity(lens.len());
    for &len in lens {
        let mut line = Vec::new();
        // The line's units, then its newline's one.
        for (mut need, keep) in [(len, true), (1, false)] {
            while need > 0 {
                let Span(n, role) = match run.take() {
                    Some(r) if r.0 > 0 => r,
                    _ => runs.next()?,
                };
                let take = n.min(need);
                if keep && take > 0 {
                    match line.last_mut() {
                        Some(Span(m, r)) if *r == role => *m += take,
                        _ => line.push(Span(take, role)),
                    }
                }
                need -= take;
                run = Some(Span(n - take, role));
            }
        }
        out.push(line);
    }
    let rest = run.map_or(0, |r| r.0) + runs.map(|r| r.0).sum::<usize>();
    (rest == 0).then_some(out)
}

/// Colours one side of `hunk` (`kind`'s lines and the context): a line that
/// has spans already keeps them, so the new side goes first.
fn colour_side(lang: &str, hunk: &mut Hunk, at: &[usize], text: &str) {
    let Some(runs) = highlight::spans(lang, text) else {
        return;
    };
    let lens: Vec<usize> = at
        .iter()
        .map(|&i| hunk.lines[i].text.encode_utf16().count())
        .collect();
    let Some(split) = split_runs(&runs, &lens) else {
        return;
    };
    for (&i, runs) in at.iter().zip(split) {
        let line = &mut hunk.lines[i];
        if line.spans.is_none() && !runs.is_empty() {
            line.spans = Some(runs);
        }
    }
}

/// Colours the lines of `files` by syntax, within `budget` bytes of text
/// highlighted; a file that does not fit in what is left stays plain. See
/// the module docs.
fn highlight_files(files: &mut [FileDiff], budget: usize) {
    let mut left = budget;
    for file in files {
        let lang = language(&file.path);
        if file.binary || file.hunks.is_empty() || !highlight::knows(lang) {
            continue;
        }
        let sides: Vec<[(Vec<usize>, String); 2]> = file
            .hunks
            .iter()
            .map(|h| {
                [
                    side(&h.lines, LineKind::Added),
                    side(&h.lines, LineKind::Removed),
                ]
            })
            .collect();
        // Past the highlighter's own limit it would refuse at once.
        let cost: usize = sides
            .iter()
            .flatten()
            .map(|(_, t)| t.len())
            .filter(|&n| n > 0 && n <= highlight::MAX_BYTES)
            .sum();
        if cost == 0 || cost > left {
            continue;
        }
        left -= cost;
        for (hunk, sides) in file.hunks.iter_mut().zip(&sides) {
            for (at, text) in sides {
                if !at.is_empty() {
                    colour_side(lang, hunk, at, text);
                }
            }
        }
    }
}

/// A new file nobody added, as one hunk of added lines.
fn untracked_file(dir: &Path, path: &[u8], budget: &mut Budget) -> FileDiff {
    let mut file = FileDiff {
        path: text(path),
        old_path: None,
        status: FileStatus::Untracked,
        uncommitted: true,
        binary: false,
        insertions: 0,
        deletions: 0,
        hunks: Vec::new(),
        truncated: false,
    };
    let full = dir.join(std::ffi::OsStr::from_bytes(path));
    let Ok(meta) = std::fs::symlink_metadata(&full) else {
        return file;
    };
    if !meta.is_file() {
        return file;
    }
    if meta.len() > MAX_NEW_FILE_BYTES {
        file.truncated = true;
        return file;
    }
    let Ok(bytes) = std::fs::read(&full) else {
        file.truncated = true;
        return file;
    };
    if bytes.contains(&0) {
        file.binary = true;
        return file;
    }
    let mut lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
    let no_newline = !bytes.ends_with(b"\n");
    if !no_newline || bytes.is_empty() {
        lines.pop();
    }
    file.insertions = lines.len() as u64;
    if lines.is_empty() {
        return file;
    }
    let mut hunk = Hunk {
        header: format!("@@ -0,0 +1,{} @@", lines.len()),
        lines: Vec::new(),
    };
    for (i, raw) in lines.iter().enumerate() {
        if !budget.take(hunk.lines.len()) {
            file.truncated = true;
            break;
        }
        let (l, cut) = line(LineKind::Added, None, Some(i as u64 + 1), raw);
        file.truncated |= cut;
        hunk.lines.push(l);
    }
    if no_newline && !file.truncated {
        hunk.lines.push(Line {
            kind: LineKind::Note,
            old: None,
            new: None,
            text: "No newline at end of file".into(),
            spans: None,
        });
    }
    file.hunks.push(hunk);
    file
}

/// The agent's work in its worktree against [`worktree::diff_base`]:
/// committed, uncommitted and new files, as [`worktree::diff_stat`] counts
/// them.
pub fn diff(program: &str, w: &Worktree) -> Result<Diff, RpcError> {
    let dir = Path::new(&w.path);
    if !dir.is_dir() {
        return Err(RpcError::not_found(format!(
            "the worktree {} is gone",
            w.path
        )));
    }
    let failed = |e: String| RpcError::internal(format!("cannot diff {}: {e}", w.path));
    let base = worktree::diff_base(program, w);
    let stat = worktree::diff_stat_against(program, w, &base)?;
    let base = base.as_str();
    let names = run_ok(
        program,
        dir,
        &[
            "diff",
            "--name-status",
            "-z",
            "--find-renames",
            "--end-of-options",
            base,
            "--",
        ],
    )
    .map_err(failed)?;
    let counts = run_ok(
        program,
        dir,
        &[
            "diff",
            "--numstat",
            "-z",
            "--find-renames",
            "--end-of-options",
            base,
            "--",
        ],
    )
    .map_err(failed)?;
    let (patch, patch_cut) = run_bounded(
        program,
        dir,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--find-renames",
            "--unified=3",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--end-of-options",
            base,
            "--",
        ],
        MAX_PATCH_BYTES,
    )
    .map_err(failed)?;
    // What differs from the branch's last commit: not committed yet.
    let changed: HashSet<Vec<u8>> = fields(
        &run_ok(program, dir, &["diff", "--name-only", "-z", "HEAD", "--"]).map_err(failed)?,
    )
    .into_iter()
    .map(<[u8]>::to_vec)
    .collect();
    let untracked = run_ok(
        program,
        dir,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )
    .map_err(failed)?;
    let untracked = fields(&untracked);

    let names = name_status(&names);
    let counts = numstat(&counts);
    if names.len() != counts.len() {
        return Err(RpcError::internal(format!(
            "{} changed while it was read; try again",
            w.path
        )));
    }
    let entries: Vec<Entry> = names
        .into_iter()
        .zip(counts)
        .map(|((status, path, old_path), (ins, del))| Entry {
            status,
            path,
            old_path,
            insertions: ins.unwrap_or(0),
            deletions: del.unwrap_or(0),
            binary: ins.is_none() && del.is_none(),
        })
        .collect();

    let mut budget = Budget { total: MAX_LINES };
    let shown = entries.len().min(MAX_FILES);
    let mut sections = parse_patch(&patch, shown, &mut budget).into_iter();
    let mut files = Vec::new();
    for entry in entries.iter().take(shown) {
        let section = sections.next();
        let uncommitted = changed.contains(&entry.path)
            || entry.old_path.as_ref().is_some_and(|p| changed.contains(p));
        let has_lines = !entry.binary && entry.insertions + entry.deletions > 0;
        let (hunks, truncated, binary) = match section {
            Some(s) => (s.hunks, s.truncated, entry.binary || s.binary),
            // The patch was cut short before this file.
            None => (Vec::new(), has_lines && patch_cut, entry.binary),
        };
        files.push(FileDiff {
            path: text(&entry.path),
            old_path: entry.old_path.as_deref().map(text),
            status: entry.status,
            uncommitted,
            binary,
            insertions: entry.insertions,
            deletions: entry.deletions,
            hunks,
            truncated,
        });
    }
    for path in untracked.iter().take(MAX_FILES.saturating_sub(files.len())) {
        files.push(untracked_file(dir, path, &mut budget));
    }
    highlight_files(&mut files, MAX_HIGHLIGHT);
    let omitted_files = (entries.len() + untracked.len()).saturating_sub(files.len()) as u64;

    let repo = Path::new(&w.repo);
    let target = target_ref(program, repo);
    let behind = match &target {
        Some(t) => count(program, dir, &format!("HEAD..{t}")).map_err(failed)?,
        None => 0,
    };
    let commits = count(program, dir, &format!("{base}..HEAD")).map_err(failed)?;
    let head = head_ref(program, dir);
    let has_branch = worktree::branch_exists(program, repo, &w.branch);
    let unmerged = lost_revs(w, target.as_deref(), base, has_branch, head.is_none(), true)
        .count(program)
        .inspect_err(|e| tracing::warn!("cannot count the commits of {}: {e}", w.branch))
        .ok();
    let on_branch = head.as_deref() == Some(format!("refs/heads/{}", w.branch).as_str());
    Ok(Diff {
        agent: w.agent.clone(),
        branch: w.branch.clone(),
        base: base.to_owned(),
        target: target.as_deref().map(short),
        commits,
        unmerged,
        checked_out: (!on_branch).then(|| CheckedOut {
            branch: head.as_deref().map(short),
        }),
        designs: design_pages(dir),
        behind,
        uncommitted: !changed.is_empty() || !untracked.is_empty(),
        stat,
        files,
        omitted_files,
        can_pull_request: false,
        pull_request: w.pull_request.clone(),
        work: None,
    })
}

// ---- Merge and rebase ----

/// Merges the agent's branch into the branch the repository's checkout is
/// on, in that checkout. Refused, with nothing changed, when either
/// checkout has uncommitted changes, the worktree is not on the agent's
/// branch, the repository's is not on a branch or has an operation under
/// way, or the merge would conflict. `shown` is the commit to merge, if not
/// whatever the branch is at.
pub fn merge(program: &str, w: &Worktree, shown: Option<String>) -> Result<Merged, RpcError> {
    check_tree(program, w)?;
    check_on_branch(program, w)?;
    check_committed(program, w, "merge")?;
    let repo = Path::new(&w.repo);
    let target = target(program, w)?;
    let into = short(&target);
    let dirty = changes(program, repo, false).map_err(RpcError::internal)?;
    if !dirty.is_empty() {
        return Err(refused(format!(
            "{into} has uncommitted changes ({}) in {}: commit or stash them, then merge again",
            some_of(&dirty),
            w.repo
        )));
    }
    if let Some(what) = operation_under_way(program, repo).map_err(RpcError::internal)? {
        return Err(refused(format!("{what} is under way in {}", w.repo)));
    }
    let branch = format!("refs/heads/{}", w.branch);
    let tip = match shown {
        Some(tip) => tip,
        None => commit_of(program, repo, &branch).map_err(RpcError::internal)?,
    };
    if is_ancestor(program, repo, &tip, "HEAD") {
        let commit = commit_of(program, repo, "HEAD").map_err(RpcError::internal)?;
        return Ok(Merged {
            into,
            commit,
            up_to_date: true,
            fast_forward: false,
        });
    }

    // Would it conflict? merge-tree merges without touching the checkout.
    let args = [
        "merge-tree",
        "--write-tree",
        "--name-only",
        "-z",
        "--end-of-options",
        "HEAD",
        &tip,
    ];
    let out = run(program, repo, &args).map_err(RpcError::internal)?;
    match out.status.code() {
        Some(0) => {}
        Some(1) => {
            // The tree, then the conflicted paths up to an empty field.
            let mut paths: Vec<String> = Vec::new();
            for f in out.stdout.split(|&b| b == 0).skip(1) {
                if f.is_empty() {
                    break;
                }
                let p = text(f);
                if !paths.contains(&p) {
                    paths.push(p);
                }
            }
            return Err(refused(format!(
                "merging {} into {into} would conflict in {}: nothing was changed; rebase it onto {into} with the agent's help, or merge by hand",
                w.branch,
                some_of(&paths)
            )));
        }
        _ => {
            return Err(RpcError::internal(format!(
                "cannot check {} for conflicts: {}",
                w.branch,
                error_of(&out, &args)
            )))
        }
    }

    let args = [
        "merge",
        "--no-edit",
        "--no-autostash",
        "--quiet",
        "--end-of-options",
        &tip,
    ];
    let out = run(program, repo, &args).map_err(RpcError::internal)?;
    if !out.status.success() {
        let err = error_of(&out, &args);
        if operation_under_way(program, repo).ok().flatten().is_some() {
            let _ = run(program, repo, &["merge", "--abort"]);
        }
        return Err(refused(format!(
            "git did not merge {} into {into}: {err}",
            w.branch
        )));
    }
    let commit = commit_of(program, repo, "HEAD").map_err(RpcError::internal)?;
    tracing::info!("merged {} into {into} in {}", w.branch, w.repo);
    Ok(Merged {
        into,
        fast_forward: commit == tip,
        commit,
        up_to_date: false,
    })
}

/// Rebases the agent's branch, in its worktree, onto the branch the
/// repository's checkout is on. Refused, with nothing changed, when the
/// worktree has uncommitted changes or is not on the agent's branch, the
/// checkout is not on a branch, or the rebase stops on a conflict (it is
/// aborted).
pub fn rebase(program: &str, w: &Worktree) -> Result<Rebased, RpcError> {
    check_tree(program, w)?;
    let dir = Path::new(&w.path);
    check_on_branch(program, w)?;
    check_committed(program, w, "rebase")?;
    let target = target(program, w)?;
    let onto = short(&target);
    let commit = commit_of(program, dir, &target).map_err(RpcError::internal)?;
    if is_ancestor(program, dir, &commit, "HEAD") {
        return Ok(Rebased {
            onto,
            base: w.base.clone(),
            up_to_date: true,
        });
    }
    let args = [
        "rebase",
        "--no-autostash",
        "--no-update-refs",
        "--quiet",
        "--end-of-options",
        &commit,
    ];
    let out = run(program, dir, &args).map_err(RpcError::internal)?;
    if !out.status.success() {
        let err = error_of(&out, &args);
        let conflicts = run_ok(
            program,
            dir,
            &["diff", "--name-only", "--diff-filter=U", "-z", "--"],
        )
        .map(|o| fields(&o).into_iter().map(text).collect::<Vec<_>>())
        .unwrap_or_default();
        if operation_under_way(program, dir).ok().flatten().is_some() {
            let _ = run(program, dir, &["rebase", "--abort"]);
        }
        return Err(refused(if conflicts.is_empty() {
            format!("git did not rebase {} onto {onto}: {err}", w.branch)
        } else {
            format!(
                "rebasing {} onto {onto} conflicts in {}: nothing was changed; ask the agent to rebase it and resolve them",
                w.branch,
                some_of(&conflicts)
            )
        }));
    }
    tracing::info!("rebased {} onto {onto} in {}", w.branch, w.path);
    Ok(Rebased {
        onto,
        base: commit,
        up_to_date: false,
    })
}

// ---- The service ----

impl AgentService {
    pub(super) fn tree(&self, id: &str) -> Result<Worktree, RpcError> {
        self.lock()
            .worktrees
            .get(id)
            .cloned()
            .ok_or_else(|| RpcError::not_found(format!("{id} has no worktree")))
    }

    /// Claims `id` for a merge, rebase or pull request: refused while it works, a prompt
    /// is on its way to it, or it is being handed off; prompts and
    /// hand-offs are refused until the claim is dropped.
    pub(super) fn claim_review(&self, id: &str, w: &Worktree) -> Result<Claim<'_>, RpcError> {
        let mut inner = self.lock();
        let busy = inner.agents.get(id).is_some_and(|a| a.state.is_busy())
            || inner.prompting.contains_key(id)
            || inner.handing_off.contains(id);
        if busy {
            return Err(refused(format!(
                "the agent is still working on {}: wait until it is done, or interrupt it",
                w.branch
            )));
        }
        self.claim_locked(&mut inner, id, w)
    }

    /// [`Self::claim_review`] for a discard, which stops an agent at work.
    pub(super) fn claim_discard(&self, id: &str, w: &Worktree) -> Result<Claim<'_>, RpcError> {
        let mut inner = self.lock();
        if inner.prompting.contains_key(id) || inner.handing_off.contains(id) {
            return Err(refused(format!(
                "a prompt or a hand-off of {} is on its way: nothing was deleted",
                w.branch
            )));
        }
        self.claim_locked(&mut inner, id, w)
    }

    fn claim_locked(
        &self,
        inner: &mut Inner,
        id: &str,
        w: &Worktree,
    ) -> Result<Claim<'_>, RpcError> {
        if !inner.reviewing.insert(id.to_owned()) {
            return Err(refused(format!(
                "{} is being merged, rebased, pushed or discarded already",
                w.branch
            )));
        }
        Ok(Claim {
            service: self,
            id: id.to_owned(),
            kind: ClaimKind::Review,
        })
    }

    /// `agent.diff`.
    pub async fn diff(&self, id: &str) -> Result<Diff, RpcError> {
        let tree = self.tree(id)?;
        let repo = tree.repo.clone();
        let git = self.git();
        let hashes = self.hashes.clone();
        let mut diff = tokio::task::spawn_blocking(move || {
            // Before the diff: work that comes in between is shown, and is
            // not what the value stands for.
            let work = work::value(&git, &tree, &hashes);
            let mut diff = diff(&git, &tree)?;
            diff.work = work;
            Ok::<_, RpcError>(diff)
        })
        .await
        .map_err(|e| RpcError::internal(format!("agent.diff failed: {e}")))??;
        diff.can_pull_request = self.pull_request_ready(Path::new(&repo)).await;
        Ok(diff)
    }

    /// `agent.merge`: merges and closes the review. With `expect`, only the
    /// work that stands for ([`work`]).
    pub async fn merge(&self, id: &str, expect: Option<String>) -> Result<Merged, RpcError> {
        // One git operation on worktrees at a time: no discard removes the
        // worktree meanwhile, and no two merges race in one checkout.
        let _git = self.worktree_lock.lock().await;
        let tree = self.tree(id)?;
        let _claim = self.claim_review(id, &tree)?;
        let git = self.git();
        let hashes = self.hashes.clone();
        let merged = tokio::task::spawn_blocking(move || {
            let shown = expect
                .map(|expect| work::check(&git, &tree, &hashes, &expect, false))
                .transpose()
                .map_err(|why| work::changed(format!("{why}: nothing was merged")))?;
            merge(&git, &tree, shown.and_then(|w| w.tip))
        })
        .await
        .map_err(|e| RpcError::internal(format!("agent.merge failed: {e}")))??;
        self.mark_reviewed(id, now_ms());
        Ok(merged)
    }

    /// `agent.rebase`: the worktree's base becomes the commit it was
    /// rebased onto, so the diff keeps showing only the agent's work.
    pub async fn rebase(&self, id: &str) -> Result<Rebased, RpcError> {
        let _git = self.worktree_lock.lock().await;
        let tree = self.tree(id)?;
        let _claim = self.claim_review(id, &tree)?;
        let git = self.git();
        let rebased = tokio::task::spawn_blocking(move || rebase(&git, &tree))
            .await
            .map_err(|e| RpcError::internal(format!("agent.rebase failed: {e}")))??;
        if !rebased.up_to_date {
            let mut inner = self.lock();
            if let Some(w) = inner.worktrees.get_mut(id) {
                w.base = rebased.base.clone();
                if let Err(err) = worktree::save(&self.store.conn(), w) {
                    tracing::warn!("cannot save the worktree {}: {err}", w.path);
                }
            }
        }
        Ok(rebased)
    }

    /// `agent.dismiss`: closes the review, leaving the branch and worktree.
    pub fn dismiss(&self, id: &str) -> Result<(), RpcError> {
        self.tree(id)?;
        self.mark_reviewed(id, now_ms());
        Ok(())
    }

    pub(super) fn mark_reviewed(&self, id: &str, now: i64) {
        let mut inner = self.lock();
        if let Some(w) = inner.worktrees.get_mut(id) {
            w.reviewed_at = Some(now);
            if let Err(err) = worktree::save(&self.store.conn(), w) {
                tracing::warn!("cannot save the worktree {}: {err}", w.path);
            }
        }
        self.publish(&mut inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_split_into_files_hunks_and_lines() {
        let patch = [
            "diff --git a/x b/x",
            "index 1..2 100644",
            "--- a/x",
            "+++ b/x",
            "@@ -1,3 +1,3 @@ fn main",
            " one",
            "-two",
            "+deux",
            " three",
            "@@ -10,2 +10,3 @@",
            " ten",
            "+\x1b[31mred\u{202e}",
            "\\ No newline at end of file",
            "diff --git a/img b/img",
            "Binary files a/img and b/img differ",
            "diff --git a/y b/y",
            "@@ -1 +1 @@",
            "-a",
            "+b",
            "",
        ]
        .join("\n");
        let patch = patch.as_bytes();
        let mut budget = Budget { total: MAX_LINES };
        let s = parse_patch(patch, 3, &mut budget);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].hunks.len(), 2);
        assert_eq!(s[0].hunks[0].header, "@@ -1,3 +1,3 @@ fn main");
        let first: Vec<(LineKind, Option<u64>, Option<u64>, &str)> = s[0].hunks[0]
            .lines
            .iter()
            .map(|l| (l.kind, l.old, l.new, l.text.as_str()))
            .collect();
        assert_eq!(
            first,
            [
                (LineKind::Context, Some(1), Some(1), "one"),
                (LineKind::Removed, Some(2), None, "two"),
                (LineKind::Added, None, Some(2), "deux"),
                (LineKind::Context, Some(3), Some(3), "three"),
            ]
        );
        let second = &s[0].hunks[1].lines;
        assert_eq!(
            (second[1].new, second[1].text.as_str()),
            (Some(11), "[31mred")
        );
        assert_eq!(second[2].kind, LineKind::Note);
        assert_eq!(second[2].text, "No newline at end of file");
        assert!(s[1].binary && s[1].hunks.is_empty());
        assert_eq!(s[2].hunks[0].lines.len(), 2);
        assert!(!s.iter().any(|s| s.truncated));

        // Only the first files keep lines, within the budget.
        let mut budget = Budget { total: 3 };
        let s = parse_patch(patch, 1, &mut budget);
        assert_eq!(s[0].hunks[0].lines.len(), 2);
        assert!(s[0].truncated);
        assert!(s[2].hunks.is_empty() && s[2].truncated);
    }

    /// `lines` of a patch as one file at `path`, highlighted within
    /// `budget`.
    fn coloured(path: &str, lines: &[&str], budget: usize) -> FileDiff {
        let mut patch = vec!["diff --git a/x b/x"];
        patch.extend(lines);
        let patch = patch.join("\n") + "\n";
        let mut lines = Budget { total: MAX_LINES };
        let section = parse_patch(patch.as_bytes(), 1, &mut lines).remove(0);
        let mut files = [FileDiff {
            path: path.into(),
            old_path: None,
            status: FileStatus::Modified,
            uncommitted: false,
            binary: false,
            insertions: 0,
            deletions: 0,
            hunks: section.hunks,
            truncated: false,
        }];
        highlight_files(&mut files, budget);
        let [file] = files;
        file
    }

    fn roles(l: &Line) -> Vec<Role> {
        l.spans.iter().flatten().map(|s| s.1).collect()
    }

    use crate::messages::highlight::Role;

    #[test]
    fn strings_over_lines_stay_strings() {
        let f = coloured(
            "src/main.rs",
            &[
                "@@ -1,3 +1,4 @@",
                " let s = \"one",
                "-two",
                "+deux",
                "+trois",
                " three\";",
                " let n = 1;",
            ],
            MAX_HIGHLIGHT,
        );
        let l = &f.hunks[0].lines;
        assert_eq!(l[1].spans, Some(vec![Span(3, Role::String)]));
        assert_eq!(l[2].spans, Some(vec![Span(4, Role::String)]));
        assert_eq!(l[3].spans, Some(vec![Span(5, Role::String)]));
        assert_eq!(roles(&l[4])[0], Role::String);
        assert_eq!(roles(&l[5])[0], Role::Keyword);
        // Every line's spans cover it exactly.
        for line in l {
            let len: usize = line.spans.iter().flatten().map(|s| s.0).sum();
            assert_eq!(len, line.text.encode_utf16().count(), "{}", line.text);
        }
    }

    #[test]
    fn removed_and_added_lines_are_coloured_apart() {
        let f = coloured(
            "a.rs",
            &[
                "@@ -1,2 +1,2 @@",
                "-let s = \"open",
                "+let n = 1;",
                " let m = 2;",
                "\\ No newline at end of file",
            ],
            MAX_HIGHLIGHT,
        );
        let l = &f.hunks[0].lines;
        assert!(roles(&l[0]).contains(&Role::String));
        // The removed line's open string does not reach the new side.
        assert_eq!(roles(&l[1])[0], Role::Keyword);
        assert!(roles(&l[1]).contains(&Role::Constant));
        assert!(!roles(&l[1]).contains(&Role::String));
        assert_eq!(roles(&l[2])[0], Role::Keyword);
        assert_eq!((l[3].kind, &l[3].spans), (LineKind::Note, &None));
    }

    #[test]
    fn unknown_languages_and_files_past_the_budget_stay_plain() {
        let hunk = ["@@ -1 +1 @@", "-let a = 1;", "+let b = 2;"];
        let plain = |f: &FileDiff| f.hunks[0].lines.iter().all(|l| l.spans.is_none());
        assert!(plain(&coloured("notes.zzzunknown", &hunk, MAX_HIGHLIGHT)));
        assert!(plain(&coloured("Rustfile", &hunk, MAX_HIGHLIGHT)));
        assert!(!plain(&coloured("a.rs", &hunk, MAX_HIGHLIGHT)));
        // "let a = 1;\n" and "let b = 2;\n": 22 bytes.
        assert!(plain(&coloured("a.rs", &hunk, 21)));
        assert!(!plain(&coloured("a.rs", &hunk, 22)));
        // Spans are left out of the JSON when there are none.
        let json = serde_json::to_value(coloured("a.zzz", &hunk, MAX_HIGHLIGHT)).unwrap();
        assert!(json["hunks"][0]["lines"][0].get("spans").is_none());
    }

    #[test]
    fn languages_come_from_extensions_or_names() {
        assert_eq!(language("src/main.rs"), "rs");
        assert_eq!(language("a/b.tar.gz"), "gz");
        assert_eq!(language("Makefile"), "Makefile");
        assert_eq!(language("dir/.bashrc"), ".bashrc");
        assert!(highlight::knows("Makefile"));
    }

    #[test]
    fn runs_split_into_lines() {
        use Role::*;
        // "ab\ncd\n\n": a string over the first newline, one run of three.
        let runs = [Span(1, Keyword), Span(3, String), Span(3, Plain)];
        assert_eq!(
            split_runs(&runs, &[2, 2, 0]),
            Some(vec![
                vec![Span(1, Keyword), Span(1, String)],
                vec![Span(1, String), Span(1, Plain)],
                vec![],
            ])
        );
        assert_eq!(split_runs(&runs, &[2, 2]), None);
        assert_eq!(split_runs(&runs, &[2, 2, 1]), None);
    }

    #[test]
    fn hunk_headers_give_line_numbers() {
        assert_eq!(hunk_start("@@ -12,7 +14,9 @@ fn x"), (12, 14));
        assert_eq!(hunk_start("@@ -1 +1 @@"), (1, 1));
        assert_eq!(hunk_start("@@ -0,0 +1,3 @@"), (0, 1));
    }

    #[test]
    fn status_lists_paths_once() {
        let out = b" M a.rs\0R  new.rs\0old.rs\0?? n\xe2\x80\xaeew\0";
        assert_eq!(status_paths(out), ["a.rs", "new.rs", "new"]);
        assert_eq!(
            some_of(&["a", "b", "c", "d", "e"].map(String::from)),
            "a, b, c and 2 more"
        );
    }
}
