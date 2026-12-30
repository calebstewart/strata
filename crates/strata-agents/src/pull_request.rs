//! Pull requests from diff review (#246): a done agent's branch pushed to
//! `origin` and opened as a pull request on GitHub, into the branch the
//! repository's checkout is on (what merge goes into).
//!
//! - **Two steps, so it is confirmed.** `agent.pullRequest.draft` checks
//!   everything and writes the title and body, changing nothing: the
//!   surfaces show them and ask. `agent.pullRequest` then pushes and opens
//!   exactly what was shown, and only while the branch is still on the
//!   commit it was written for; otherwise it is refused, to be written
//!   again. Each draft has a number, so a surface sends the one it shows,
//!   not one another wrote since. When a pull request from the branch is
//!   open already, there is nothing to write: the push updates it.
//! - **Refused, with nothing changed,** as merge is: the agent still
//!   working, its worktree on another branch, uncommitted work, an operation
//!   under way, the checkout not on a branch, or a branch `origin` does not
//!   have to open it into.
//! - **The text is written by a model** (`agent.host.pullRequestText`, a
//!   separate call in the agent host, from the brief, the session's last
//!   reply, the commits and the files changed); without the host, or if
//!   the call fails, it is the session's title and the brief. Either way it
//!   is untrusted: one clean line for the title, plain text for the body,
//!   both bounded. The user reads it before it is sent.
//! - **Only what was shown is pushed**, and only to the repository shown:
//!   see [`push`]. Commits that go though the agent's diff does not show
//!   them (the checkout's branch has them, `origin` does not) are named.
//! - **Nothing is forced, and nothing is read as an option.** `git push`
//!   never forces (a branch that moved on `origin` is refused); `gh` gets
//!   every value as `--flag=value` and the body on its input. Neither waits
//!   for a person (no prompts), and both are stopped after a time.
//! - **Shown only where it can work** (`canPullRequest` on `agent.diff` and
//!   `agent.diffStat`): `origin` on github.com and `gh` signed in there,
//!   checked once per repository every [`READY_FOR`].
//! - **Remembered**: the pull request's URL and number are kept on the
//!   worktree (`pullRequest`), and opening one closes the review, as a
//!   merge does.

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::github::Repo;
use super::messages::text::{cut_input, cut_text};
use super::review::{self, refused};
use super::worktree::{self, PullRequest, Worktree};
use super::{brief, now_ms, title, AgentService};

/// Longest title kept, in characters (the model is asked for under 72).
pub const MAX_TITLE_CHARS: usize = 120;
/// Longest body kept, in characters.
pub const MAX_BODY_CHARS: usize = 8000;
/// Commit subjects and changed files the model is shown, at most.
const MAX_COMMITS: usize = 50;
const MAX_FILES: usize = 100;
/// Subjects a draft names of the commits the diff does not show, at most.
const MAX_UNSEEN: usize = 5;
/// How long a repository's readiness is kept before it is checked again.
pub const READY_FOR: Duration = Duration::from_secs(300);
const PUSH_TIMEOUT: Duration = Duration::from_secs(120);
const GH_TIMEOUT: Duration = Duration::from_secs(60);
const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
/// Output read from git or gh, at most (the rest is drained).
const MAX_OUTPUT: usize = 64 * 1024;
/// How long output is waited for once the program has ended: something it
/// left running may hold it open for good.
const DRAIN: Duration = Duration::from_secs(2);

/// What `agent.pullRequest.draft` returns: what `agent.pullRequest` would
/// do, for the user to confirm.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    /// Which draft this is, for `agent.pullRequest` to send no other.
    pub draft: i64,
    pub branch: String,
    /// The branch it goes into, on `origin`.
    pub base: String,
    /// `owner/name` on github.com.
    pub repo: String,
    /// Commits a new pull request has, or that the push adds to an open one.
    pub commits: u64,
    /// Those of them that the agent's diff does not show.
    pub unseen: Unseen,
    /// The pull request already open from the branch, which the push
    /// updates; then there is no `title` or `body`.
    pub existing: Option<PullRequest>,
    pub title: Option<String>,
    pub body: Option<String>,
    /// The model wrote the text; false when it is the session's title and
    /// brief instead (no host, or the call failed).
    pub written: bool,
}

/// Commits a pull request has beside the agent's own: the diff starts at
/// the newest commit the agent took from the checkout's branch, which may
/// have some that `origin` does not.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Unseen {
    pub commits: u64,
    /// The newest [`MAX_UNSEEN`] ones' subjects, cleaned.
    pub subjects: Vec<String>,
}

/// A draft as kept for `agent.pullRequest`.
#[derive(Debug, Clone)]
pub struct Written {
    /// [`Draft::draft`].
    id: i64,
    /// What the draft showed, which the send must still match: the
    /// branch's commit, the branch it goes into, the repository, the open
    /// pull request it updates (its number), if any, and the commits that
    /// go, of which it named those the diff does not show.
    tip: String,
    commits: u64,
    unseen: Vec<String>,
    base: String,
    repo: String,
    existing: Option<u64>,
    /// Empty when it updates an open pull request.
    title: String,
    body: String,
}

/// What `agent.pullRequest` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub url: String,
    pub number: u64,
    pub base: String,
    /// Commits the push sent.
    pub pushed: u64,
    /// The pull request was open already: the push updated it.
    pub existing: bool,
}

/// Where the branch stands against `origin`.
#[derive(Debug, Clone)]
struct Plan {
    base: String,
    /// `refs/remotes/origin/<base>`.
    remote_base: String,
    repo: Repo,
    /// Where the branch is pushed to, which names `repo`.
    address: String,
    tip: String,
    /// Commits `origin`'s base does not have.
    ahead: u64,
    /// Those of them its branch does not have either.
    pushed: u64,
    /// The commits that go and that the agent's diff does not show.
    unseen: Vec<String>,
    existing: Option<PullRequest>,
}

impl Plan {
    /// [`Draft::commits`].
    fn commits(&self) -> u64 {
        match self.existing {
            Some(_) => self.pushed,
            None => self.ahead,
        }
    }

    fn written(&self, id: i64, title: String, body: String) -> Written {
        Written {
            id,
            tip: self.tip.clone(),
            commits: self.commits(),
            unseen: self.unseen.clone(),
            base: self.base.clone(),
            repo: self.repo.to_string(),
            existing: self.existing.as_ref().map(|p| p.number),
            title,
            body,
        }
    }
}

// ---- Running git and gh ----

struct Ran {
    ok: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// What a thread reads from a pipe, and when it has all of it.
struct Reader {
    out: Arc<Mutex<Vec<u8>>>,
    done: mpsc::Receiver<()>,
}

impl Reader {
    /// Reads at most [`MAX_OUTPUT`] bytes of `pipe`, and drains the rest.
    fn new<R: Read + Send + 'static>(pipe: Option<R>) -> Self {
        let out = Arc::new(Mutex::new(Vec::new()));
        let (tell, done) = mpsc::channel();
        let kept = out.clone();
        std::thread::spawn(move || {
            let mut chunk = [0; 8192];
            if let Some(mut pipe) = pipe {
                while let Ok(n @ 1..) = pipe.read(&mut chunk) {
                    let mut kept = kept.lock().unwrap();
                    let room = MAX_OUTPUT - kept.len();
                    kept.extend_from_slice(&chunk[..n.min(room)]);
                }
            }
            let _ = tell.send(());
        });
        Self { out, done }
    }

    /// What there is once all is read, or at `deadline`.
    fn finish(self, deadline: Instant) -> Vec<u8> {
        let _ = self
            .done
            .recv_timeout(deadline.saturating_duration_since(Instant::now()));
        std::mem::take(&mut *self.out.lock().unwrap())
    }
}

/// Runs `cmd` in its own process group with `input` on its stdin (or
/// none), stopping the whole group after `timeout`. What it leaves running
/// when it ends by itself (a hook's own background job) is left alone, and
/// not waited for.
fn run_timed(
    mut cmd: Command,
    input: Option<&str>,
    timeout: Duration,
    what: &str,
) -> Result<Ran, String> {
    cmd.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .process_group(0);
    let mut child = cmd.spawn().map_err(|e| format!("cannot run {what}: {e}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let text = text.to_owned();
        std::thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
    }
    let out = Reader::new(child.stdout.take());
    let err = Reader::new(child.stderr.take());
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
                return Err(format!("{what} took over {}s", timeout.as_secs()));
            }
            Err(e) => return Err(format!("cannot wait for {what}: {e}")),
        }
    };
    let deadline = Instant::now() + DRAIN;
    Ok(Ran {
        ok: status.success(),
        stdout: out.finish(deadline),
        stderr: err.finish(deadline),
    })
}

/// What a failed command said: its last lines of error output, cleaned.
fn said(ran: &Ran, what: &str) -> String {
    let err = String::from_utf8_lossy(&ran.stderr);
    let lines: Vec<&str> = err
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = lines[lines.len().saturating_sub(3)..].join(" ");
    let tail = cut_input(&tail, 600).0;
    if tail.is_empty() {
        format!("{what} failed")
    } else {
        tail
    }
}

/// `gh`, in `dir`, that never prompts or colours its output, and none of
/// the daemon's git environment.
fn gh_command(gh: &str, dir: &Path) -> Command {
    let mut cmd = Command::new(gh);
    cmd.current_dir(dir)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_SPINNER_DISABLED", "1")
        .env("NO_COLOR", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    cmd
}

fn run_gh(gh: &str, dir: &Path, args: &[&str], input: Option<&str>) -> Result<Vec<u8>, String> {
    let mut cmd = gh_command(gh, dir);
    cmd.args(args);
    let what = format!(
        "gh {}",
        args.iter().take(2).copied().collect::<Vec<_>>().join(" ")
    );
    let ran = run_timed(cmd, input, GH_TIMEOUT, &what)?;
    if ran.ok {
        Ok(ran.stdout)
    } else {
        Err(said(&ran, &what))
    }
}

// ---- Readiness ----

/// Pull requests can be opened from `repo`: `origin` is on github.com and
/// `gh` has a token for it (`gh auth token` succeeds: nothing is sent to
/// GitHub, and the token is never read).
pub fn ready(git: &str, gh: &str, repo: &Path) -> bool {
    if Repo::of_checkout(git, repo).is_err() {
        return false;
    }
    let mut cmd = gh_command(gh, repo);
    cmd.args(["auth", "token", "--hostname", "github.com"]);
    // Its output is the token: not kept.
    cmd.stdout(Stdio::null());
    match run_timed(cmd, None, AUTH_TIMEOUT, "gh auth token") {
        Ok(ran) => ran.ok,
        Err(_) => false,
    }
}

// ---- The steps ----

/// The pull request a `gh` URL names, if it is one in `repo`.
fn parse_url(url: &str, repo: &Repo) -> Option<PullRequest> {
    let url = url.trim();
    let prefix = format!("https://github.com/{}/{}/pull/", repo.owner, repo.name);
    // `get`: a line of gh's that is not a URL may have a character across
    // the prefix's end.
    let (head, tail) = (url.get(..prefix.len())?, url.get(prefix.len()..)?);
    if tail.is_empty() || !head.eq_ignore_ascii_case(&prefix) {
        return None;
    }
    let number: u64 = tail.parse().ok()?;
    Some(PullRequest {
        url: format!("{prefix}{number}"),
        number,
    })
}

#[derive(Deserialize)]
struct Listed {
    number: u64,
    url: String,
    #[serde(default, rename = "headRepositoryOwner")]
    owner: Option<Owner>,
    #[serde(default)]
    state: Option<String>,
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}

/// The open pull request from `branch` in `repo`: the remembered one if it
/// is still open, else one `gh` finds from the repository's own branch.
fn find_open(
    gh: &str,
    dir: &Path,
    repo: &Repo,
    branch: &str,
    remembered: Option<&PullRequest>,
) -> Result<Option<PullRequest>, RpcError> {
    let full = repo.to_string();
    if let Some(pr) = remembered {
        let number = pr.number.to_string();
        let args = [
            "pr",
            "view",
            &number,
            &format!("--repo={full}"),
            "--json=number,url,state",
        ];
        if let Ok(out) = run_gh(gh, dir, &args, None) {
            if let Ok(listed) = serde_json::from_slice::<Listed>(&out) {
                if listed.state.as_deref() == Some("OPEN") && listed.number == pr.number {
                    if let Some(pr) = parse_url(&listed.url, repo) {
                        return Ok(Some(pr));
                    }
                }
            }
        }
    }
    let args = [
        "pr",
        "list",
        &format!("--repo={full}"),
        &format!("--head={branch}"),
        "--state=open",
        "--json=number,url,headRepositoryOwner",
        "--limit=20",
    ];
    let out = run_gh(gh, dir, &args, None).map_err(|e| {
        refused(format!(
            "gh could not list {full}'s pull requests: {e}; nothing was changed"
        ))
    })?;
    let listed: Vec<Listed> = serde_json::from_slice(&out)
        .map_err(|e| RpcError::internal(format!("cannot read gh's pull requests: {e}")))?;
    Ok(listed
        .into_iter()
        .filter(|l| {
            l.owner
                .as_ref()
                .is_some_and(|o| o.login.eq_ignore_ascii_case(&repo.owner))
        })
        .find_map(|l| parse_url(&l.url, repo).filter(|p| p.number == l.number)))
}

/// The one address `git push origin` goes to, if it is `repo`'s: origin may
/// have others for pushing, and the card names `repo`.
fn push_address(git: &str, dir: &Path, repo: &Repo) -> Result<String, RpcError> {
    let urls = worktree::git(
        git,
        dir,
        &["remote", "get-url", "--push", "--all", "origin"],
    )
    .map_err(|e| refused(format!("cannot read where origin is pushed to: {e}")))?;
    let mut urls = urls.lines();
    let (Some(url), None) = (urls.next(), urls.next()) else {
        return Err(refused(
            "origin has more than one push address (remote.origin.pushurl): a pull request needs its branch pushed to one repository",
        ));
    };
    // Never repeated in a refusal: it may hold a password.
    let to = Repo::of_push(url).map_err(refused)?;
    if !to.is(repo) {
        return Err(refused(format!(
            "origin is read from {repo} but pushed to {to} (remote.origin.pushurl): the branch has to be in {repo} to open a pull request there"
        )));
    }
    // git rewrites the address again when it is given it. [`push`] has a rule
    // that beats every shorter one, but not one as long that comes first.
    let rules = review::run_ok(
        git,
        dir,
        &["config", "-z", "--get-regexp", r"^url\..*\.insteadof$"],
    )
    .unwrap_or_default();
    let is_taken = rules
        .split(|&b| b == 0)
        .filter_map(|rule| rule.splitn(2, |&b| b == b'\n').nth(1))
        .any(|prefix| prefix == url.as_bytes());
    if is_taken {
        return Err(refused(
            "git's url.*.insteadOf settings send origin's push address on to another: nothing can be pushed as shown",
        ));
    }
    Ok(url.to_owned())
}

/// The commits of `tip` that go with a pull request though the agent's diff,
/// which starts at [`worktree::diff_base`], does not show them, newest
/// first: `not` are the refs `origin` has already.
fn unseen(git: &str, w: &Worktree, tip: &str, not: &[&str]) -> Result<Vec<String>, RpcError> {
    let base = worktree::base_of(git, Path::new(&w.path), tip, w);
    let mut args = vec!["rev-list", "--end-of-options", &base];
    let not: Vec<String> = not.iter().map(|r| format!("^{r}")).collect();
    args.extend(not.iter().map(String::as_str));
    args.push("--");
    let out = worktree::git(git, Path::new(&w.repo), &args).map_err(RpcError::internal)?;
    Ok(out.lines().map(str::to_owned).collect())
}

/// Everything checked, nothing changed.
fn prepare(git: &str, gh: &str, w: &Worktree) -> Result<Plan, RpcError> {
    review::check_tree(git, w)?;
    review::check_on_branch(git, w)?;
    review::check_committed(git, w, "open a pull request")?;
    let dir = Path::new(&w.repo);
    let target = review::target(git, w)?;
    let base = review::short(&target);
    let repo = Repo::of_checkout(git, dir).map_err(|e| refused(e.message))?;
    let address = push_address(git, dir, &repo)?;
    let remote_base = format!("refs/remotes/origin/{base}");
    if review::commit_of(git, dir, &remote_base).is_err() {
        return Err(refused(format!(
            "origin has no branch {base} (as {} last fetched it) to open a pull request into: push {base} first, or check out the branch it should go into",
            w.repo
        )));
    }
    let tip = review::commit_of(git, dir, &format!("refs/heads/{}", w.branch))
        .map_err(RpcError::internal)?;
    let ahead =
        review::count(git, dir, &format!("{remote_base}..{tip}")).map_err(RpcError::internal)?;
    if ahead == 0 {
        return Err(refused(format!(
            "{} has nothing that origin's {base} lacks: there is no pull request to open",
            w.branch
        )));
    }
    let remote_branch = format!("refs/remotes/origin/{}", w.branch);
    let is_pushed = review::commit_of(git, dir, &remote_branch).is_ok();
    let pushed = if is_pushed {
        review::count(git, dir, &format!("{remote_branch}..{tip}")).map_err(RpcError::internal)?
    } else {
        ahead
    };
    let existing = find_open(gh, dir, &repo, &w.branch, w.pull_request.as_ref())?;
    if let (Some(pr), 0) = (&existing, pushed) {
        return Err(refused(format!(
            "{}'s pull request #{} has every commit already: {}",
            w.branch, pr.number, pr.url
        )));
    }
    // An open pull request has what is on its branch already.
    let mut on_origin = vec![remote_base.as_str()];
    if existing.is_some() && is_pushed {
        on_origin.push(&remote_branch);
    }
    let unseen = unseen(git, w, &tip, &on_origin)?;
    Ok(Plan {
        base,
        remote_base,
        repo,
        address,
        tip,
        ahead,
        pushed,
        unseen,
        existing,
    })
}

/// [`Plan::unseen`], for the user.
fn describe_unseen(git: &str, w: &Worktree, commits: &[String]) -> Unseen {
    let subjects = commits.iter().take(MAX_UNSEEN).map(|commit| {
        let args = ["log", "-1", "--format=%s", "--end-of-options", commit, "--"];
        let subject = review::run_ok(git, Path::new(&w.repo), &args).unwrap_or_default();
        title::clean_line(&review::text(&subject), 100)
            .unwrap_or_else(|| commit.chars().take(12).collect())
    });
    Unseen {
        commits: commits.len() as u64,
        subjects: subjects.collect(),
    }
}

/// The commit subjects and changed files the model writes from.
fn context(git: &str, w: &Worktree, plan: &Plan) -> (Vec<String>, Vec<Value>) {
    let dir = Path::new(&w.repo);
    let range = format!("{}..{}", plan.remote_base, plan.tip);
    let max = format!("--max-count={MAX_COMMITS}");
    let commits = review::run_ok(
        git,
        dir,
        &[
            "log",
            "--format=%s",
            "-z",
            &max,
            "--end-of-options",
            &range,
            "--",
        ],
    )
    .map(|out| {
        out.split(|&b| b == 0)
            .filter(|f| !f.is_empty())
            .filter_map(|f| title::clean_line(&review::text(f), 200))
            .collect()
    })
    .unwrap_or_default();
    let since = format!("{}...{}", plan.remote_base, plan.tip);
    let files = review::run_ok(
        git,
        dir,
        &[
            "diff",
            "--numstat",
            "-z",
            "--no-ext-diff",
            "--no-textconv",
            "--end-of-options",
            &since,
            "--",
        ],
    )
    .map(|out| numstat_files(&out))
    .unwrap_or_default();
    (commits, files)
}

/// `git diff --numstat -z`: "ins\tdel\tpath\0", or "ins\tdel\t\0from\0to\0"
/// for a rename; binary files count `-`.
fn numstat_files(out: &[u8]) -> Vec<Value> {
    let mut fields = out.split(|&b| b == 0);
    let mut files = Vec::new();
    while let Some(f) = fields.next() {
        if f.is_empty() {
            continue;
        }
        let line = review::text(f);
        let mut parts = line.splitn(3, '\t');
        let (Some(ins), Some(del), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let path = if path.is_empty() {
            let _from = fields.next();
            fields.next().map(review::text).unwrap_or_default()
        } else {
            path.to_owned()
        };
        if files.len() < MAX_FILES {
            files.push(json!({
                "path": title::clean_line(&path, 300).unwrap_or_default(),
                "insertions": ins.parse::<u64>().ok(),
                "deletions": del.parse::<u64>().ok(),
            }));
        }
    }
    files
}

/// Settings for one run of git, after all others, also those the daemon's
/// environment has.
fn with_settings(cmd: &mut Command, settings: &[(String, &str)]) {
    let before: usize = std::env::var("GIT_CONFIG_COUNT")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    for (i, (key, value)) in settings.iter().enumerate() {
        cmd.env(format!("GIT_CONFIG_KEY_{}", before + i), key)
            .env(format!("GIT_CONFIG_VALUE_{}", before + i), value);
    }
    cmd.env("GIT_CONFIG_COUNT", (before + settings.len()).to_string());
}

/// Pushes the checked commit to the checked address under the branch's
/// name, setting that as the branch's upstream. Never forced.
///
/// Nothing else goes, and nowhere else, whatever the repository's settings
/// say, which the agent's worktree shares and may change at any time. So
/// the commit is named, not the branch, and the push is to a remote of its
/// own that only this run of git knows: `remote.origin.*` (`pushurl`,
/// `mirror`, `push`, ...) does not apply to it, nor would a remote that is
/// named like the address. Its `fetch` has git keep `origin`'s
/// remote-tracking branch, which later drafts count from.
fn push(git: &str, w: &Worktree, plan: &Plan) -> Result<(), RpcError> {
    let dir = Path::new(&w.repo);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let remote = format!("strata-origin-{nanos}");
    let spec = format!("{}:refs/heads/{}", plan.tip, w.branch);
    let tracked = format!("+refs/heads/{0}:refs/remotes/origin/{0}", w.branch);
    let mut cmd = worktree::command(git, dir);
    with_settings(
        &mut cmd,
        &[
            (format!("remote.{remote}.url"), &plan.address),
            (format!("remote.{remote}.pushurl"), &plan.address),
            (format!("remote.{remote}.fetch"), &tracked),
            // The longest prefix wins, so no other rule rewrites it.
            (format!("url.{}.insteadOf", plan.address), &plan.address),
            // An empty one takes back those before it.
            ("push.pushOption".into(), ""),
        ],
    );
    cmd.args([
        "push",
        "--porcelain",
        "--no-follow-tags",
        "--recurse-submodules=no",
        "--no-signed",
        &remote,
        &spec,
    ])
    .envs(review::QUIET.iter().copied())
    .env("SSH_ASKPASS_REQUIRE", "never");
    let ran = run_timed(cmd, None, PUSH_TIMEOUT, "git push").map_err(RpcError::internal)?;
    if ran.ok {
        tracing::info!("pushed {} to origin from {}", w.branch, w.repo);
        // Not with `git branch`, which refuses an upstream that origin's
        // `fetch` leaves out, as in a clone of a single branch.
        for (key, value) in [
            ("remote", "origin".to_owned()),
            ("merge", format!("refs/heads/{}", w.branch)),
        ] {
            let key = format!("branch.{}.{key}", w.branch);
            if let Err(err) = review::run_ok(git, dir, &["config", "--replace-all", &key, &value]) {
                tracing::warn!("cannot set the upstream of {}: {err}", w.branch);
            }
        }
        return Ok(());
    }
    Err(refused(format!(
        "git did not push {} to origin: {}; nothing was opened",
        w.branch,
        said(&ran, "git push")
    )))
}

/// `gh pr create`: the pull request's URL and number. When gh fails, or
/// does not say, the pull request may be there all the same: it is looked
/// for once.
fn create(
    gh: &str,
    w: &Worktree,
    plan: &Plan,
    title: &str,
    body: &str,
) -> Result<PullRequest, RpcError> {
    let args = [
        "pr",
        "create",
        &format!("--repo={}", plan.repo),
        &format!("--base={}", plan.base),
        &format!("--head={}", w.branch),
        &format!("--title={title}"),
        "--body-file=-",
    ];
    let dir = Path::new(&w.repo);
    let mut cmd = gh_command(gh, dir);
    cmd.args(args);
    // Whether gh itself said that there is none.
    let (why, is_certain) = match run_timed(cmd, Some(body), GH_TIMEOUT, "gh pr create") {
        Ok(ran) if ran.ok => {
            let out = String::from_utf8_lossy(&ran.stdout);
            if let Some(pr) = out.lines().rev().find_map(|l| parse_url(l, &plan.repo)) {
                return Ok(pr);
            }
            ("gh did not say where".to_owned(), false)
        }
        Ok(ran) => (said(&ran, "gh pr create"), true),
        Err(err) => (err, false),
    };
    match find_open(gh, dir, &plan.repo, &w.branch, None) {
        Ok(Some(pr)) => {
            tracing::warn!("found {} open after gh failed: {why}", pr.url);
            Ok(pr)
        }
        Ok(None) if is_certain => Err(refused(format!(
            "pushed {} to origin, but gh did not open the pull request: {why}",
            w.branch
        ))),
        _ => Err(refused(format!(
            "pushed {} to origin, but it is not known whether the pull request was opened ({why}): it may be open, so look on GitHub first",
            w.branch
        ))),
    }
}

/// Refused because what was shown no longer holds, which `data` says, so
/// that a surface can show the pull request again.
fn changed(message: String) -> RpcError {
    RpcError {
        data: Some(json!({ "reason": "changed" })),
        ..refused(message)
    }
}

/// Pushes and opens (or updates) the pull request: [`prepare`] again, then
/// the text written for this very commit. `draft` is the one that was
/// shown, if the caller says.
fn open(
    git: &str,
    gh: &str,
    w: &Worktree,
    written: Option<&Written>,
    draft: Option<i64>,
) -> Result<Opened, RpcError> {
    let plan = prepare(git, gh, w)?;
    if draft.is_some() && draft != written.map(|t| t.id) {
        return Err(changed(format!(
            "{}'s pull request was written again since it was shown: nothing was sent",
            w.branch
        )));
    }
    let Some(t) = written else {
        return Err(refused(format!(
            "no pull request has been written for {} yet: nothing was sent",
            w.branch
        )));
    };
    // Only what was shown goes out: the same commits, into the same branch
    // of the same repository, as a new pull request or to the same one.
    let shown = t.tip == plan.tip
        && t.base == plan.base
        && t.repo == plan.repo.to_string()
        && t.commits == plan.commits()
        && t.unseen == plan.unseen
        && t.existing == plan.existing.as_ref().map(|p| p.number);
    if !shown {
        return Err(changed(format!(
            "{} or where its pull request goes has changed since it was shown: nothing was sent; write it again",
            w.branch
        )));
    }
    push(git, w, &plan)?;
    let (pr, existing) = match plan.existing.clone() {
        Some(pr) => (pr, true),
        None => (create(gh, w, &plan, &t.title, &t.body)?, false),
    };
    tracing::info!("pull request {} from {}", pr.url, w.branch);
    Ok(Opened {
        url: pr.url,
        number: pr.number,
        base: plan.base,
        pushed: plan.pushed,
        existing,
    })
}

// ---- The text ----

/// The model's (or the session's) title: its first non-empty line, as one
/// clean line of at most [`MAX_TITLE_CHARS`].
pub fn clean_title(raw: &str) -> Option<String> {
    let line = raw.lines().map(str::trim).find(|l| !l.is_empty())?;
    // With room for the `…` of a cut.
    title::clean_line(line, MAX_TITLE_CHARS - 1)
}

/// The body as plain text with its line breaks, without control, bidi or
/// invisible characters, cut to [`MAX_BODY_CHARS`].
pub fn clean_body(raw: &str) -> String {
    let visible: String = raw.chars().filter(|&c| !title::is_invisible(c)).collect();
    cut_text(visible.trim(), MAX_BODY_CHARS - 1).0
}

/// The words GitHub closes an issue by ("Fixes #12").
const CLOSING_WORDS: &[&str] = &[
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];

/// The body says it closes `issue`, adding `Closes #N` unless the text
/// closes it already: `#N` after one of GitHub's closing words (a mere
/// mention, "Part of #N", closes nothing).
fn closing(body: String, issue: Option<u64>) -> String {
    let Some(n) = issue else {
        return body;
    };
    let tag = format!("#{n}");
    let closed = body.match_indices(&tag).any(|(at, _)| {
        let whole = !body[at + tag.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit());
        let before = body[..at].trim_end();
        let before = before.strip_suffix(':').unwrap_or(before).trim_end();
        let word = before
            .rsplit(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or("")
            .to_lowercase();
        whole && CLOSING_WORDS.contains(&word.as_str())
    });
    if closed {
        body
    } else if body.is_empty() {
        format!("Closes {tag}")
    } else {
        format!("{body}\n\nCloses {tag}")
    }
}

// ---- The service ----

impl AgentService {
    /// Whether pull requests can be opened from `repo` ([`ready`]), as last
    /// checked within [`READY_FOR`].
    pub async fn pull_request_ready(&self, repo: &Path) -> bool {
        let key = repo.to_path_buf();
        if let Some((at, ok)) = self.pr_ready.lock().unwrap().get(&key) {
            if at.elapsed() < READY_FOR {
                return *ok;
            }
        }
        let (git, gh) = (self.git(), self.github().gh);
        let dir = key.clone();
        let ok = tokio::task::spawn_blocking(move || ready(&git, &gh, &dir))
            .await
            .unwrap_or(false);
        self.pr_ready
            .lock()
            .unwrap()
            .insert(key, (Instant::now(), ok));
        ok
    }

    /// A number no other draft has had, also before a restart.
    fn next_draft(&self) -> i64 {
        let mut inner = self.lock();
        inner.last_pr_draft = now_ms().max(inner.last_pr_draft + 1);
        inner.last_pr_draft
    }

    /// Keeps what a draft showed, unless a later one is kept: a surface that
    /// gave up on a slow draft shows the one it asked for next.
    fn keep_draft(&self, id: &str, new: Written) {
        let mut inner = self.lock();
        if inner.pr_drafts.get(id).is_none_or(|kept| kept.id < new.id) {
            inner.pr_drafts.insert(id.to_owned(), new);
        }
    }

    /// `agent.pullRequest.draft`: what `agent.pullRequest` would do, with
    /// the title and body written; changes nothing.
    pub async fn pull_request_draft(&self, id: &str) -> Result<Draft, RpcError> {
        let tree = self.tree(id)?;
        let number = self.next_draft();
        let (session, cwd, session_title) = {
            let mut inner = self.lock();
            let agent = Self::hosted(&mut inner, id)?;
            (
                agent.session.clone(),
                agent.cwd.clone().unwrap_or_else(|| tree.path.clone()),
                agent.title.clone(),
            )
        };
        let (git, gh) = (self.git(), self.github().gh);
        let plan = {
            // Refused while the agent works or its branch is being merged;
            // held only while git looks.
            let _claim = self.claim_review(id, &tree)?;
            let (git, gh, t) = (git.clone(), gh.clone(), tree.clone());
            tokio::task::spawn_blocking(move || prepare(&git, &gh, &t))
                .await
                .map_err(|e| RpcError::internal(format!("agent.pullRequest.draft failed: {e}")))??
        };
        let unseen = {
            let (git, t, commits) = (git.clone(), tree.clone(), plan.unseen.clone());
            tokio::task::spawn_blocking(move || describe_unseen(&git, &t, &commits))
                .await
                .map_err(|e| RpcError::internal(format!("agent.pullRequest.draft failed: {e}")))?
        };
        let mut draft = Draft {
            draft: number,
            branch: tree.branch.clone(),
            base: plan.base.clone(),
            repo: plan.repo.to_string(),
            commits: plan.commits(),
            unseen,
            existing: plan.existing.clone(),
            title: None,
            body: None,
            written: false,
        };
        if plan.existing.is_some() {
            // Nothing to write; the send still checks it pushes what this
            // showed.
            self.keep_draft(id, plan.written(number, String::new(), String::new()));
            return Ok(draft);
        }

        let (commits, files) = {
            let (t, p) = (tree.clone(), plan.clone());
            tokio::task::spawn_blocking(move || context(&git, &t, &p))
                .await
                .unwrap_or_default()
        };
        let (brief_text, issue) = {
            let conn = self.store.conn();
            (
                brief::get(&conn, id).ok().flatten().map(|b| b.brief),
                brief::issue_of(&conn, id).ok().flatten(),
            )
        };
        let fallback_title = session_title
            .as_deref()
            .and_then(clean_title)
            .unwrap_or_else(|| tree.branch.clone());
        let params = json!({
            "session": session,
            "cwd": cwd,
            "title": fallback_title,
            "brief": brief_text,
            "issue": issue,
            "branch": tree.branch,
            "base": plan.base,
            "commits": commits,
            "files": files,
        });
        let asked = match self.connection() {
            Ok(conn) => Self::call_host(&conn, "agent.host.pullRequestText", params).await,
            Err(err) => Err(err),
        };
        let (title, body, written) = match asked {
            Ok(v) => match (
                v.get("title").and_then(Value::as_str).and_then(clean_title),
                v.get("body").and_then(Value::as_str).map(clean_body),
            ) {
                (Some(t), Some(b)) => (t, b, true),
                _ => (
                    fallback_title,
                    brief_text.as_deref().map(clean_body).unwrap_or_default(),
                    false,
                ),
            },
            Err(err) => {
                tracing::warn!("no pull request text for {id}: {}", err.message);
                (
                    fallback_title,
                    brief_text.as_deref().map(clean_body).unwrap_or_default(),
                    false,
                )
            }
        };
        let body = closing(body, issue);
        self.keep_draft(id, plan.written(number, title.clone(), body.clone()));
        draft.title = Some(title);
        draft.body = Some(body);
        draft.written = written;
        Ok(draft)
    }

    /// `agent.pullRequest`: pushes the branch and opens the pull request
    /// its draft showed (or updates the open one), remembers it, and closes
    /// the review. With `draft`, only if that is still the one it kept.
    pub async fn pull_request(&self, id: &str, draft: Option<i64>) -> Result<Opened, RpcError> {
        // As merge: no discard removes the worktree meanwhile.
        let _git = self.worktree_lock.lock().await;
        let tree = self.tree(id)?;
        let _claim = self.claim_review(id, &tree)?;
        let written = self.lock().pr_drafts.get(id).cloned();
        let (git, gh) = (self.git(), self.github().gh);
        let opened =
            tokio::task::spawn_blocking(move || open(&git, &gh, &tree, written.as_ref(), draft))
                .await
                .map_err(|e| RpcError::internal(format!("agent.pullRequest failed: {e}")))??;
        {
            let mut inner = self.lock();
            inner.pr_drafts.remove(id);
            if let Some(w) = inner.worktrees.get_mut(id) {
                w.pull_request = Some(PullRequest {
                    url: opened.url.clone(),
                    number: opened.number,
                });
                if let Err(err) = worktree::save(&self.store.conn(), w) {
                    tracing::warn!("cannot save the worktree {}: {err}", w.path);
                }
            }
        }
        self.mark_reviewed(id, now_ms());
        Ok(opened)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> Repo {
        Repo {
            owner: "calebstewart".into(),
            name: "strata".into(),
        }
    }

    #[test]
    fn only_this_repositorys_pull_request_urls_are_taken() {
        let pr = parse_url("https://github.com/calebstewart/strata/pull/331\n", &repo()).unwrap();
        assert_eq!(pr.number, 331);
        assert_eq!(pr.url, "https://github.com/calebstewart/strata/pull/331");
        // GitHub's case for the owner may differ from the remote's.
        assert_eq!(
            parse_url("https://github.com/CalebStewart/strata/pull/2", &repo()).map(|p| p.number),
            Some(2)
        );
        for url in [
            "https://github.com/someone/strata/pull/331",
            "https://github.com/calebstewart/strata/issues/331",
            "https://github.com/calebstewart/strata/pull/",
            "https://github.com/calebstewart/strata/pull/3x",
            "http://github.com/calebstewart/strata/pull/3",
            "Warning: 2 uncommitted changes",
            // A character across the prefix's end, and one inside it.
            "https://github.com/calebstewart/strata/pul\u{e9}l/3",
            "\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}",
        ] {
            assert_eq!(parse_url(url, &repo()), None, "{url}");
        }
    }

    #[test]
    fn a_push_goes_only_to_an_address_read_in_one_way() {
        for url in [
            "https://github.com/o/r.git",
            "https://me:pw%23@github.com/O/R",
            "git@github.com:o/r.git",
            "ssh://git@github.com:22/o/r",
        ] {
            let to = Repo::of_push(url).unwrap();
            assert!(
                to.is(&Repo {
                    owner: "o".into(),
                    name: "r".into()
                }),
                "{url}"
            );
        }
        for url in [
            "/tmp/github.com:o/r",
            "file://github.com/o/r",
            "http://github.com/o/r",
            "helper://github.com/o/r",
            "ext::github.com:o/r",
            // curl connects to example.com.
            "https://example.com#@github.com/o/r",
            "https://example.com?@github.com/o/r",
            "https://github.com@example.com/o/r",
        ] {
            assert!(Repo::of_push(url).is_err(), "{url}");
        }
    }

    #[test]
    fn output_held_open_after_the_end_is_not_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("leaves-one");
        strata_base::test_support::write_executable(
            &program,
            "#!/bin/sh\nsleep 15 &\necho out\necho err >&2\n",
        );
        let start = Instant::now();
        let ran = run_timed(Command::new(&program), None, Duration::from_secs(60), "it").unwrap();
        assert!(ran.ok);
        assert_eq!(
            (&ran.stdout[..], &ran.stderr[..]),
            (&b"out\n"[..], &b"err\n"[..])
        );
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn titles_are_one_clean_line_and_bodies_plain_text() {
        assert_eq!(
            clean_title("\n  Trim names \u{202e}before\u{1b}[31m lookup\nmore").as_deref(),
            Some("Trim names before lookup")
        );
        assert_eq!(clean_title(" \n "), None);
        assert_eq!(
            clean_title(&"x".repeat(500)).map(|t| t.chars().count()),
            Some(MAX_TITLE_CHARS)
        );
        let body = clean_body("  Why:\n\n- one\u{200b}\n- two\u{7}  ");
        assert_eq!(body, "Why:\n\n- one\n- two");
        assert!(clean_body(&"y".repeat(20_000)).chars().count() <= MAX_BODY_CHARS);
    }

    #[test]
    fn a_body_closes_its_issue_once() {
        assert_eq!(closing("Text".into(), None), "Text");
        assert_eq!(closing("Text".into(), Some(246)), "Text\n\nCloses #246");
        assert_eq!(closing("Fixes #246.".into(), Some(246)), "Fixes #246.");
        assert_eq!(
            closing("- closes: #246".into(), Some(246)),
            "- closes: #246"
        );
        // A mention closes nothing: the line is still added.
        assert_eq!(
            closing("Resolve GitHub issue #246, the PR flow.".into(), Some(246)),
            "Resolve GitHub issue #246, the PR flow.\n\nCloses #246"
        );
        assert_eq!(
            closing("Part of #246".into(), Some(246)),
            "Part of #246\n\nCloses #246"
        );
        assert_eq!(
            closing("See #2467".into(), Some(246)),
            "See #2467\n\nCloses #246"
        );
        assert_eq!(closing(String::new(), Some(7)), "Closes #7");
    }

    #[test]
    fn numstat_reads_renames_and_binaries() {
        let out = b"3\t1\tsrc/a.rs\0-\t-\timg.png\x002\t0\t\0old.rs\0new.rs\0";
        assert_eq!(
            numstat_files(out),
            vec![
                json!({"path": "src/a.rs", "insertions": 3, "deletions": 1}),
                json!({"path": "img.png", "insertions": null, "deletions": null}),
                json!({"path": "new.rs", "insertions": 2, "deletions": 0}),
            ]
        );
    }
}
