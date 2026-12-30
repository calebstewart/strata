//! The git worktrees hosted agents work in, so no agent ever edits your
//! checkout.
//!
//! Spawning an agent in a repository `~/src/strata` creates
//! `~/src/strata-wt/<name>`, a linked worktree on a new branch `<name>`
//! made from the checkout's current `HEAD`. The name comes from the request
//! or from the prompt's first words; it is made of letters, digits, `.`,
//! `_` and `-`, so it is safe as a directory and a branch name, and unique
//! in its repository (a directory, branch or worktree of that name already
//! there makes it `<name>-2`, `-3`, ...).
//!
//! Worktrees are recorded in `agent_worktrees`
//! (`store/migrations/0009_agent_worktrees.sql`), apart from the agents: a
//! failed, finished or forgotten agent keeps its worktree and branch. Only
//! discarding removes them, and a worktree whose agent is gone is reported
//! (`agent.worktrees`, and in the log when the daemon starts), never
//! deleted on its own.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::{params, Connection};
use serde::Serialize;
use strata_ipc::RpcError;

/// Longest agent name, in bytes.
pub const MAX_NAME_LEN: usize = 48;
/// How long a name made from a prompt may be.
const SLUG_LEN: usize = 32;
/// How many `-2`, `-3`... suffixes are tried before giving up.
const MAX_SUFFIX: u32 = 99;

/// A worktree strata made for a hosted agent.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    /// The agent's id. It may have been forgotten since.
    pub agent: String,
    /// The main worktree of the repository it was made from.
    pub repo: String,
    pub path: String,
    pub branch: String,
    /// The commit it was made from.
    pub base: String,
    pub created_at: i64,
    /// When its review was last closed (merged or dismissed), unix
    /// milliseconds.
    pub reviewed_at: Option<i64>,
    /// When its agent was closed (forgotten) with the worktree kept, unix
    /// milliseconds; `None` while the agent is open, and for one orphaned
    /// before this was kept.
    pub closed_at: Option<i64>,
    /// The model and permission mode its agent's session had when it was
    /// closed, for `agent.reopen`.
    #[serde(skip)]
    pub closed_with: Closed,
    /// The pull request last opened (or found open) from its branch
    /// (`agent.pullRequest`, #246); `None` if there never was one.
    pub pull_request: Option<PullRequest>,
}

/// A pull request on GitHub, as strata remembers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    pub url: String,
    pub number: u64,
}

/// The model and permission mode a closed agent's session ran with, and
/// whether it can be reopened.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Closed {
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    /// `Some(true)`: the user closed the hosted session. `Some(false)`: it
    /// went another way (handed off to a terminal, a failed spawn), and is
    /// never reopened. `None`: orphaned before this was kept.
    pub reopenable: Option<bool>,
}

/// Where a new worktree comes from: a repository and the commit its
/// checkout is on.
#[derive(Debug, Clone)]
pub struct Origin {
    /// The main worktree.
    pub repo: PathBuf,
    pub base: String,
}

// ---- The table ----

pub fn load(conn: &Connection) -> rusqlite::Result<Vec<Worktree>> {
    let mut stmt = conn.prepare(
        "SELECT agent, repo, path, branch, base, created_at, reviewed_at, closed_at, model,
                permission_mode, reopenable, pr_url, pr_number
         FROM agent_worktrees ORDER BY created_at",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Worktree {
            agent: r.get(0)?,
            repo: r.get(1)?,
            path: r.get(2)?,
            branch: r.get(3)?,
            base: r.get(4)?,
            created_at: r.get(5)?,
            reviewed_at: r.get(6)?,
            closed_at: r.get(7)?,
            closed_with: Closed {
                model: r.get(8)?,
                permission_mode: r.get(9)?,
                reopenable: r.get(10)?,
            },
            pull_request: match (
                r.get::<_, Option<String>>(11)?,
                r.get::<_, Option<i64>>(12)?,
            ) {
                (Some(url), Some(number)) => u64::try_from(number)
                    .ok()
                    .map(|number| PullRequest { url, number }),
                _ => None,
            },
        })
    })?;
    rows.collect()
}

pub fn save(conn: &Connection, w: &Worktree) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO agent_worktrees
             (agent, repo, path, branch, base, created_at, reviewed_at, closed_at, model,
              permission_mode, reopenable, pr_url, pr_number)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            w.agent,
            w.repo,
            w.path,
            w.branch,
            w.base,
            w.created_at,
            w.reviewed_at,
            w.closed_at,
            w.closed_with.model,
            w.closed_with.permission_mode,
            w.closed_with.reopenable,
            w.pull_request.as_ref().map(|p| p.url.as_str()),
            w.pull_request
                .as_ref()
                .and_then(|p| i64::try_from(p.number).ok())
        ],
    )?;
    Ok(())
}

pub fn delete(conn: &Connection, agent: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM agent_worktrees WHERE agent = ?1", [agent])?;
    Ok(())
}

// ---- Names ----

/// A name from the first words of `prompt`: "Fix the login bug" makes
/// `fix-the-login-bug`. "agent" without a prompt or usable words.
pub fn slug(prompt: Option<&str>) -> String {
    let first = prompt.and_then(|p| p.lines().find(|l| !l.trim().is_empty()));
    let mut out = String::new();
    for word in first
        .unwrap_or_default()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let word = word.to_ascii_lowercase();
        let extra = word.len() + usize::from(!out.is_empty());
        if out.len() + extra > SLUG_LEN {
            if out.is_empty() {
                out = word[..SLUG_LEN].to_owned();
            }
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(&word);
    }
    if out.is_empty() {
        "agent".into()
    } else {
        out
    }
}

/// Refuses a name that is not safe as both a directory and a branch name.
pub fn check_name(name: &str) -> Result<(), RpcError> {
    let ok = !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !name.contains("..")
        && !name.ends_with('.')
        && !name.ends_with(".lock");
    if ok {
        Ok(())
    } else {
        Err(RpcError::invalid_params(format!(
            "{name:?} is not a usable agent name: up to {MAX_NAME_LEN} letters, digits, \
             '.', '_' or '-', starting with a letter or digit"
        )))
    }
}

// ---- git ----

/// `git -C dir`, with no input, and none of the daemon's own environment
/// pointing it at another repository.
pub fn command(program: &str, dir: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.arg("-C")
        .arg(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .stdin(Stdio::null());
    cmd
}

/// Runs `git -C dir args...`, returning its trimmed output or its error.
pub(super) fn git(program: &str, dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = command(program, dir)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let err = err.trim();
    Err(if err.is_empty() {
        format!("git {} failed", args.join(" "))
    } else {
        err.to_owned()
    })
}

pub(super) fn branch_exists(program: &str, repo: &Path, branch: &str) -> bool {
    git(
        program,
        repo,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_ok()
}

/// The repository `cwd` is in, and the commit its checkout is on.
pub fn locate(program: &str, cwd: &Path) -> Result<Origin, RpcError> {
    let out = git(
        program,
        cwd,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
            "--show-toplevel",
        ],
    )
    .map_err(|e| {
        RpcError::invalid_params(format!(
            "{} is not in a git repository ({e}); hosted agents work in a worktree",
            cwd.display()
        ))
    })?;
    let mut lines = out.lines();
    let common = lines.next().map(PathBuf::from);
    let top = lines.next().map(PathBuf::from);
    // A bare repository has no checkout to branch from, nor a main
    // worktree to put `<repo>-wt` beside.
    let (Some(common), Some(top)) = (common, top) else {
        return Err(RpcError::invalid_params(format!(
            "{} is in a bare repository",
            cwd.display()
        )));
    };
    let repo = match (common.file_name(), common.parent()) {
        (Some(n), Some(parent)) if n == ".git" => parent.to_owned(),
        _ => {
            return Err(RpcError::invalid_params(format!(
                "{}'s repository has no main worktree",
                cwd.display()
            )))
        }
    };
    let base = git(
        program,
        &top,
        &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
    )
    .map_err(|_| RpcError::invalid_params(format!("{} has no commits yet", top.display())))?;
    Ok(Origin { repo, base })
}

/// Where `repo`'s agents' worktrees go: `<repo>-wt` beside it.
pub fn parent_dir(repo: &Path) -> PathBuf {
    let name = repo
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".into());
    repo.with_file_name(format!("{name}-wt"))
}

/// Whether [`create`] can make `<repo>-wt/<name>` on a branch `<name>`:
/// no directory or branch of that name, and no path in `taken` (the
/// worktrees strata already recorded).
pub fn name_free(program: &str, repo: &Path, name: &str, taken: &[PathBuf]) -> bool {
    let path = parent_dir(repo).join(name);
    !taken.contains(&path)
        && path.symlink_metadata().is_err()
        && !branch_exists(program, repo, name)
}

/// Creates `<repo>-wt/<name>` on a new branch `<name>` from `origin.base`.
/// A name in use (a directory or branch of that name, or a path in `taken`,
/// the worktrees strata already recorded) gets a numeric suffix, unless
/// `exact`, when it is refused. Returns the path and the branch.
pub fn create(
    program: &str,
    origin: &Origin,
    name: &str,
    exact: bool,
    taken: &[PathBuf],
) -> Result<(PathBuf, String), RpcError> {
    let parent = parent_dir(&origin.repo);
    let free = |candidate: &str| name_free(program, &origin.repo, candidate, taken);
    let candidate = (1..=MAX_SUFFIX)
        .map(|n| match n {
            1 => name.to_owned(),
            n => format!("{name}-{n}"),
        })
        .take(if exact { 1 } else { MAX_SUFFIX as usize })
        .find(|c| free(c))
        .ok_or_else(|| {
            RpcError::invalid_params(format!(
                "{name} is taken in {} (a branch, a worktree or a directory in {})",
                origin.repo.display(),
                parent.display()
            ))
        })?;
    let path = parent.join(&candidate);
    std::fs::create_dir_all(&parent)
        .map_err(|e| RpcError::internal(format!("cannot create {}: {e}", parent.display())))?;
    let path_arg = path.to_string_lossy();
    git(
        program,
        &origin.repo,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            &candidate,
            &path_arg,
            &origin.base,
        ],
    )
    .map_err(|e| RpcError::internal(format!("cannot create the worktree {path_arg}: {e}")))?;
    Ok((path, candidate))
}

/// The line that keeps design files (`.strata/design/`, [`super::design`])
/// out of `git status`, diff review and commits.
pub const STRATA_EXCLUDE: &str = ".strata/";

/// Adds [`STRATA_EXCLUDE`] to the exclude file git reads for the worktree
/// at `path` (`git rev-parse --git-path info/exclude`: for a linked
/// worktree, the repository's own `.git/info/exclude`, which every worktree
/// of it shares), unless a line already says so. Returns whether it wrote.
pub fn exclude_strata(program: &str, path: &Path) -> Result<bool, String> {
    let file = git(program, path, &["rev-parse", "--git-path", "info/exclude"])?;
    let file = path.join(file);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("cannot read {}: {e}", file.display())),
    };
    let listed = text
        .lines()
        .map(str::trim)
        .any(|l| l == STRATA_EXCLUDE || l == format!("/{STRATA_EXCLUDE}") || l == ".strata");
    if listed {
        return Ok(false);
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let mut add = String::new();
    if !text.is_empty() && !text.ends_with('\n') {
        add.push('\n');
    }
    add.push_str(STRATA_EXCLUDE);
    add.push('\n');
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .and_then(|mut f| f.write_all(add.as_bytes()))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    Ok(true)
}

/// git would not delete the branch of `w`, as another worktree (or the
/// checkout) has it. Asked before anything goes, since the branch is what
/// goes last.
pub fn check_removable(program: &str, w: &Worktree) -> Result<(), RpcError> {
    let repo = Path::new(&w.repo);
    if !repo.is_dir() || !branch_exists(program, repo, &w.branch) {
        return Ok(());
    }
    let list = git(program, repo, &["worktree", "list", "--porcelain"])
        .map_err(|e| RpcError::internal(format!("cannot list {}'s worktrees: {e}", w.repo)))?;
    let real = |p: &str| Path::new(p).canonicalize().unwrap_or_else(|_| p.into());
    let own = real(&w.path);
    let branch = format!("branch refs/heads/{}", w.branch);
    let mut at = "";
    for line in list.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            at = path;
        } else if line == branch && real(at) != own {
            return Err(super::review::refused(format!(
                "the branch {} is checked out in {at}: check out another one there first; nothing was removed",
                w.branch
            )));
        }
    }
    Ok(())
}

/// Removes a worktree, whatever is in it, and its branch. One already gone
/// (removed by hand) is not an error. Refused, with nothing removed, while
/// the branch is checked out elsewhere.
pub fn remove(program: &str, w: &Worktree) -> Result<(), RpcError> {
    remove_tree(program, w)?;
    let repo = Path::new(&w.repo);
    if branch_exists(program, repo, &w.branch) {
        git(program, repo, &["branch", "-D", &w.branch]).map_err(|e| {
            RpcError::internal(format!("cannot delete the branch {}: {e}", w.branch))
        })?;
    }
    remove_parent(w);
    Ok(())
}

/// [`remove`], but the branch goes only at the commit `tip`: one made since
/// keeps it.
pub fn remove_at(program: &str, w: &Worktree, tip: Option<&str>) -> Result<(), RpcError> {
    remove_tree(program, w)?;
    let repo = Path::new(&w.repo);
    let kept = || {
        super::work::changed(format!(
            "{} got another commit while its worktree was removed: the branch is kept",
            w.branch
        ))
    };
    if let Some(tip) = tip {
        let name = format!("refs/heads/{}", w.branch);
        if let Err(e) = git(
            program,
            repo,
            &["update-ref", "--no-deref", "-d", &name, tip],
        ) {
            return Err(
                match git(program, repo, &["rev-parse", "--verify", &name]) {
                    Ok(at) if at == tip => {
                        RpcError::internal(format!("cannot delete the branch {}: {e}", w.branch))
                    }
                    _ => kept(),
                },
            );
        }
        // As `git branch -D` does; there may be none.
        let section = format!("branch.{}", w.branch);
        let _ = git(
            program,
            repo,
            &["config", "--local", "--remove-section", &section],
        );
    } else if branch_exists(program, repo, &w.branch) {
        return Err(kept());
    }
    remove_parent(w);
    Ok(())
}

/// The worktree of [`remove`], without its branch.
fn remove_tree(program: &str, w: &Worktree) -> Result<(), RpcError> {
    let repo = Path::new(&w.repo);
    if !repo.is_dir() {
        return Err(RpcError::internal(format!(
            "the repository {} is gone; remove {} by hand",
            w.repo, w.path
        )));
    }
    let path = Path::new(&w.path);
    check_removable(program, w)?;
    if path.symlink_metadata().is_ok() {
        // Twice: also when it is locked.
        git(
            program,
            repo,
            &["worktree", "remove", "--force", "--force", &w.path],
        )
        .map_err(|e| RpcError::internal(format!("cannot remove the worktree {}: {e}", w.path)))?;
    } else {
        // Removed by hand: git still lists it until pruned.
        let _ = git(program, repo, &["worktree", "prune"]);
    }
    Ok(())
}

/// `<repo>-wt` goes with its last worktree; anything else in it stays.
fn remove_parent(w: &Worktree) {
    if let Some(parent) = Path::new(&w.path).parent() {
        let _ = std::fs::remove_dir(parent);
    }
}

/// How much an agent changed in its worktree: files, and lines added and
/// removed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DiffStat {
    pub files: u64,
    pub insertions: u64,
    pub deletions: u64,
}

/// Untracked files counted line by line; more only add to `files`.
const UNTRACKED_COUNTED: usize = 1000;
/// Untracked files larger than this are counted as a file with no lines.
const UNTRACKED_BYTES: u64 = 1 << 20;

/// The commit the agent's own work starts from, which [`diff_stat`], the
/// review diff and review notes go by. (The closed sessions' list still
/// counts from `w.base`: it needs a merged branch's commits to say
/// "merged".)
///
/// `w.base`, the commit the worktree was made from, goes stale as soon as
/// the branch takes in its target's newer commits by any way but
/// `agent.rebase` (a merge or rebase onto `origin/main` the agent ran
/// itself, a fast-forward): diffing against it then counts everything the
/// target gained since. So this is the newest of the merge-bases of
/// `HEAD` with the upstream of the branch the repository's checkout is on
/// (that branch may lag the remote the agent pulled from), that branch,
/// and `w.base`. A branch with no commits of its own gives its `HEAD`.
/// Falls back to `w.base` when git cannot say.
///
/// When two merge-bases are unrelated (the checkout's branch diverged from
/// its upstream and the agent took in both), no one commit leaves both
/// out: the first in that order is kept, so the stale `w.base` never wins
/// over a live ref, and only the checkout's own unpushed commits count.
pub fn diff_base(program: &str, w: &Worktree) -> String {
    base_of(program, Path::new(&w.path), "HEAD", w)
}

/// [`diff_base`] of the commit `head`.
pub(super) fn base_of(program: &str, dir: &Path, head: &str, w: &Worktree) -> String {
    let repo = Path::new(&w.repo);
    let mut candidates = Vec::new();
    if let Ok(branch) = git(program, repo, &["symbolic-ref", "--quiet", "HEAD"]) {
        let upstream = git(
            program,
            repo,
            &["for-each-ref", "--format=%(upstream)", "--", &branch],
        );
        if let Some(upstream) = upstream.ok().filter(|u| !u.is_empty()) {
            candidates.push(upstream);
        }
        // The checkout on the agent's own branch is no target.
        if branch != format!("refs/heads/{}", w.branch) {
            candidates.push(branch);
        }
    }
    candidates.push(w.base.clone());
    let mut best: Option<String> = None;
    for candidate in &candidates {
        let Ok(found) = git(
            program,
            dir,
            &["merge-base", "--end-of-options", head, candidate],
        ) else {
            continue;
        };
        best = match best {
            Some(b) if !is_ancestor(program, dir, &b, &found) => Some(b),
            _ => Some(found),
        };
    }
    best.unwrap_or_else(|| w.base.clone())
}

fn is_ancestor(program: &str, dir: &Path, ancestor: &str, of: &str) -> bool {
    git(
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
    .is_ok()
}

/// The worktree's changes against [`diff_base`]: what the agent committed,
/// what it left uncommitted, and new files it has not added (untracked,
/// not ignored), as `git diff --stat` would count them. Binary files count
/// as files with no lines.
pub fn diff_stat(program: &str, w: &Worktree) -> Result<DiffStat, RpcError> {
    let dir = Path::new(&w.path);
    if !dir.is_dir() {
        return Err(RpcError::not_found(format!(
            "the worktree {} is gone",
            w.path
        )));
    }
    diff_stat_against(program, w, &diff_base(program, w))
}

/// [`diff_stat`] against a base already resolved by [`diff_base`].
pub fn diff_stat_against(program: &str, w: &Worktree, base: &str) -> Result<DiffStat, RpcError> {
    let dir = Path::new(&w.path);
    let failed = |e: String| RpcError::internal(format!("cannot diff {}: {e}", w.path));
    let mut stat = DiffStat::default();
    let numstat = git(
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
    // `-z`: "added\tdeleted\tpath\0", or for a rename
    // "added\tdeleted\t\0from\0to\0".
    let mut fields = numstat.split('\0');
    while let Some(entry) = fields.next() {
        let mut cols = entry.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(path)) = (cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        if path.is_empty() {
            fields.next();
            fields.next();
        }
        stat.files += 1;
        stat.insertions += added.parse::<u64>().unwrap_or(0);
        stat.deletions += deleted.parse::<u64>().unwrap_or(0);
    }
    let untracked = git(
        program,
        dir,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )
    .map_err(failed)?;
    for (i, path) in untracked.split('\0').filter(|p| !p.is_empty()).enumerate() {
        stat.files += 1;
        if i < UNTRACKED_COUNTED {
            stat.insertions += text_lines(&dir.join(path));
        }
    }
    Ok(stat)
}

/// Lines in a small text file, as git counts them (a last line without a
/// newline counts); 0 for a binary, large or unreadable one.
pub(super) fn text_lines(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_file() || meta.len() > UNTRACKED_BYTES {
        return 0;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return 0;
    };
    if bytes.contains(&0) {
        return 0;
    }
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count() as u64;
    newlines + u64::from(bytes.last().is_some_and(|&b| b != b'\n'))
}

// ---- Keeping the checkout current ----

/// How long [`fetch_origin`] waits for `git fetch origin` before giving up.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// What [`sync_checkout`] did with a repository's main checkout.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckoutSync {
    /// `origin`'s default branch (`main`), from `origin/HEAD`; `None`
    /// without an `origin` or when git cannot say.
    pub default: Option<String>,
    pub outcome: SyncOutcome,
    /// Why fetching failed, when it did (no network, a timeout): the
    /// outcome is then as of the last fetch that worked.
    pub fetch_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SyncOutcome {
    /// Fast-forwarded by this many commits.
    Updated { commits: u64 },
    /// Nothing to take in.
    Current,
    /// Left alone. `behind`: how many of the default branch's commits the
    /// checkout's `HEAD` lacks, when git can say.
    Skipped {
        reason: SkipReason,
        behind: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum SkipReason {
    /// The repository has no `origin` remote.
    NoOrigin,
    /// `origin/HEAD` is not set, so there is no default branch to follow.
    NoDefault,
    /// The checkout is not on a branch (detached, or mid-rebase).
    Detached,
    /// The checkout is on another branch than the default one.
    OtherBranch { branch: String },
    /// Tracked files have uncommitted changes.
    Dirty,
    /// A merge, rebase, cherry-pick or revert is under way.
    OperationUnderWay { what: String },
    /// The checkout's branch has commits `origin` does not.
    Diverged { ahead: u64 },
    /// git refused the fast-forward (an untracked file in the way).
    Failed { error: String },
}

impl CheckoutSync {
    /// Whether the checkout is behind the default branch after all.
    pub fn stale(&self) -> bool {
        matches!(&self.outcome, SyncOutcome::Skipped { behind: Some(n), .. } if *n > 0)
    }
}

/// Fetches `origin` in `repo`, giving up after `timeout`. A repository
/// without an `origin` is not an error: there is nothing to fetch. Never
/// asks for credentials.
pub fn fetch_origin(program: &str, repo: &Path, timeout: Duration) -> Result<(), String> {
    if !has_origin(program, repo) {
        return Ok(());
    }
    let mut child = command(program, repo)
        .args(["fetch", "--quiet", "--no-write-fetch-head", "origin"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        // Its own group, so a timeout also stops the ssh it runs.
        .process_group(0)
        .spawn()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                if let Some(pid) = rustix::process::Pid::from_raw(child.id() as i32) {
                    let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
                }
                let _ = child.wait();
                return Err(format!("git fetch origin took over {}s", timeout.as_secs()));
            }
            Err(e) => return Err(format!("cannot wait for git fetch: {e}")),
        }
    };
    if status.success() {
        return Ok(());
    }
    let mut err = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        use std::io::Read;
        let _ = stderr.read_to_string(&mut err);
    }
    // The last line says why ("Could not resolve host", ...).
    Err(err
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| "git fetch origin failed".into()))
}

fn has_origin(program: &str, repo: &Path) -> bool {
    git(program, repo, &["config", "--get", "remote.origin.url"]).is_ok_and(|u| !u.is_empty())
}

/// `origin`'s default branch, from `origin/HEAD` (`main`).
fn default_branch(program: &str, repo: &Path) -> Option<String> {
    let head = git(
        program,
        repo,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
    )
    .ok()?;
    head.strip_prefix("refs/remotes/origin/")
        .filter(|b| !b.is_empty())
        .map(str::to_owned)
}

fn count(program: &str, repo: &Path, range: &str) -> Option<u64> {
    git(
        program,
        repo,
        &["rev-list", "--count", "--end-of-options", range],
    )
    .ok()?
    .parse()
    .ok()
}

/// Fast-forwards `repo`'s main checkout to `origin/<default>` as last
/// fetched, and only when that is safe: the checkout is on the default
/// branch, its tracked files have no changes, no operation is under way,
/// and the branch has no commits of its own. Anything else is left as it
/// is and reported. Never resets, forces or rewrites a commit; untracked
/// files git would overwrite make the fast-forward fail, untouched.
pub fn fast_forward(program: &str, repo: &Path) -> (Option<String>, SyncOutcome) {
    let skip = |reason, behind| SyncOutcome::Skipped { reason, behind };
    if !has_origin(program, repo) {
        return (None, skip(SkipReason::NoOrigin, None));
    }
    let Some(default) = default_branch(program, repo) else {
        return (None, skip(SkipReason::NoDefault, None));
    };
    let target = format!("refs/remotes/origin/{default}");
    if git(
        program,
        repo,
        &["rev-parse", "--verify", "--quiet", &target],
    )
    .is_err()
    {
        return (Some(default), skip(SkipReason::NoDefault, None));
    }
    let behind = count(program, repo, &format!("HEAD..{target}"));
    let outcome = (|| {
        let Ok(branch) = git(program, repo, &["symbolic-ref", "--quiet", "HEAD"]) else {
            return skip(SkipReason::Detached, behind);
        };
        if branch != format!("refs/heads/{default}") {
            let branch = branch
                .strip_prefix("refs/heads/")
                .unwrap_or(&branch)
                .to_owned();
            return skip(SkipReason::OtherBranch { branch }, behind);
        }
        let Some(n) = behind else {
            return skip(
                SkipReason::Failed {
                    error: format!("cannot compare {default} with origin/{default}"),
                },
                None,
            );
        };
        if n == 0 {
            return SyncOutcome::Current;
        }
        match count(program, repo, &format!("{target}..HEAD")) {
            Some(0) => {}
            ahead => {
                return skip(
                    SkipReason::Diverged {
                        ahead: ahead.unwrap_or(0),
                    },
                    behind,
                )
            }
        }
        match super::review::operation_under_way(program, repo) {
            Ok(None) => {}
            Ok(Some(what)) => {
                return skip(SkipReason::OperationUnderWay { what: what.into() }, behind)
            }
            Err(error) => return skip(SkipReason::Failed { error }, behind),
        }
        match super::review::changes(program, repo, false) {
            Ok(dirty) if dirty.is_empty() => {}
            Ok(_) => return skip(SkipReason::Dirty, behind),
            Err(error) => return skip(SkipReason::Failed { error }, behind),
        }
        let merged = git(
            program,
            repo,
            &[
                "merge",
                "--ff-only",
                "--quiet",
                "--no-autostash",
                "--end-of-options",
                &target,
            ],
        );
        match merged {
            Ok(_) => SyncOutcome::Updated { commits: n },
            Err(error) => skip(SkipReason::Failed { error }, behind),
        }
    })();
    (Some(default), outcome)
}

/// Brings `repo`'s main checkout up to `origin`'s default branch: fetches
/// `origin` (within `timeout`; failing to is reported, not an error), then
/// [`fast_forward`]s. The service splits the two around its worktree lock
/// ([`super::AgentService::sync_checkout`]).
#[cfg(test)]
pub fn sync_checkout(program: &str, repo: &Path, timeout: Duration) -> CheckoutSync {
    let fetch_error = fetch_origin(program, repo, timeout).err();
    let (default, outcome) = fast_forward(program, repo);
    CheckoutSync {
        default,
        outcome,
        fetch_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_come_from_the_first_words() {
        assert_eq!(slug(Some("Fix the login bug")), "fix-the-login-bug");
        assert_eq!(
            slug(Some(
                "\n  Add a `--json` flag to strata agent list, please\nmore"
            )),
            "add-a-json-flag-to-strata-agent"
        );
        assert_eq!(slug(Some("¿Qué? 💥")), "qu");
        assert_eq!(slug(Some("!!!")), "agent");
        assert_eq!(slug(None), "agent");
        assert_eq!(slug(Some(&"x".repeat(80))), "x".repeat(SLUG_LEN));
        for s in ["Fix the login bug", "!!!", "a/b..c.lock"] {
            check_name(&slug(Some(s))).unwrap();
        }
    }

    #[test]
    fn names_must_be_safe_as_directories_and_branches() {
        for ok in ["feature", "fix-42", "v1.2_x", "A"] {
            check_name(ok).unwrap();
        }
        let long = "x".repeat(MAX_NAME_LEN + 1);
        for bad in [
            "", "-x", ".x", "a/b", "a..b", "x.", "x.lock", "a b", "ü", "x~1", "x:y", &long,
        ] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn worktrees_go_beside_the_repository() {
        assert_eq!(
            parent_dir(Path::new("/home/me/src/strata")),
            Path::new("/home/me/src/strata-wt")
        );
    }

    #[test]
    fn round_trip() {
        let store = strata_base::store::Store::open_in_memory().unwrap();
        let conn = store.conn();
        let w = Worktree {
            agent: "claude-code:s1".into(),
            repo: "/src/x".into(),
            path: "/src/x-wt/fix".into(),
            branch: "fix".into(),
            base: "abc".into(),
            created_at: 5,
            reviewed_at: Some(6),
            closed_at: Some(7),
            closed_with: Closed {
                model: Some("opus".into()),
                permission_mode: Some("plan".into()),
                reopenable: Some(true),
            },
            pull_request: Some(PullRequest {
                url: "https://github.com/o/r/pull/9".into(),
                number: 9,
            }),
        };
        save(&conn, &w).unwrap();
        save(&conn, &w).unwrap();
        assert_eq!(load(&conn).unwrap(), vec![w.clone()]);
        delete(&conn, &w.agent).unwrap();
        assert!(load(&conn).unwrap().is_empty());
    }
}
