//! What a discard would lose, as one value (#645). `agent.diff`,
//! `agent.diffStat` and `agent.closed.list` give it as `work`; a client
//! passes it to `agent.discard` or `agent.merge` as `expect`, which refuse
//! when it is not the same any more.
//!
//! **What is in it**: the commit of the agent's branch; what the worktree
//! has checked out, by commit and branch; its index; the content, mode and
//! path of every file that differs from the index and of every new one,
//! however many or large; the agent's files in `.strata/design/`; nested
//! repositories and submodules, with their refs; the commits that no other
//! branch has; and the branch the checkout is on, which is what a merge
//! goes into and the losses are told against.
//!
//! **What is not**: files git ignores, other than designs. Build output
//! can be millions of files that a process left running goes on writing,
//! and the surfaces say in words that ignored files go too. Nor strata's
//! own files among the designs (the plan's page, screenshots).
//!
//! **Nothing is written**: only git's plumbing runs, which does not refresh
//! the index, and files are hashed here rather than into git's objects. A
//! file that was only touched is told by its content.
//!
//! Hashes are kept in memory by path, size, times and inode, so asking
//! again reads only what changed. A discard reads every file anew.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::digest;
use serde_json::json;
use strata_ipc::RpcError;

use super::review;
use super::worktree::{self, Worktree};

/// Starts every value: another way of making them is never equal to this.
const VERSION: &str = "1";
/// How deep repositories in repositories are looked into by git.
const MAX_DEPTH: usize = 8;
/// Threads reading files.
const READERS: usize = 8;
/// A file changed this recently may change again without its times saying
/// so (they tick coarsely): its hash is not kept.
const SETTLED_NS: i128 = 2_000_000_000;

/// The work there is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub value: String,
    /// The commit of the agent's branch, if it is there.
    pub tip: Option<String>,
}

/// Refused because the work is not what was shown, which `data` says, so
/// that a surface can show it again.
pub(super) fn changed(message: String) -> RpcError {
    RpcError {
        data: Some(json!({ "reason": "changed" })),
        ..review::refused(message)
    }
}

// ---- Hashes kept ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stat {
    dev: u64,
    ino: u64,
    mode: u32,
    size: u64,
    mtime: i128,
    ctime: i128,
}

impl Stat {
    fn of(m: &std::fs::Metadata) -> Self {
        let ns = |s: i64, n: i64| i128::from(s) * 1_000_000_000 + i128::from(n);
        Self {
            dev: m.dev(),
            ino: m.ino(),
            mode: m.mode(),
            size: m.size(),
            mtime: ns(m.mtime(), m.mtime_nsec()),
            ctime: ns(m.ctime(), m.ctime_nsec()),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        format!("{self:?}").into_bytes()
    }
}

#[derive(Debug, Clone)]
struct Known {
    stat: Stat,
    content: Vec<u8>,
    /// Its id as a git blob, where one was asked for.
    blob: Option<String>,
}

type Files = HashMap<PathBuf, Known>;

/// The hashes of each worktree's files, as of the last time it was asked
/// about.
#[derive(Default)]
pub struct Hashes(Mutex<HashMap<String, Arc<Files>>>);

impl Hashes {
    fn of(&self, agent: &str) -> Arc<Files> {
        let all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.get(agent).cloned().unwrap_or_default()
    }

    fn keep(&self, agent: &str, files: Files) {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.insert(agent.to_owned(), Arc::new(files));
    }

    pub(super) fn forget(&self, agent: &str) {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.remove(agent);
    }
}

// ---- Reading ----

/// Fields of any bytes: each with its length, so that no two lists of them
/// are the same bytes.
struct Sum(digest::Context);

impl Sum {
    fn new() -> Self {
        Self(digest::Context::new(&digest::SHA256))
    }

    fn add(&mut self, field: impl AsRef<[u8]>) {
        let field = field.as_ref();
        self.0.update(&(field.len() as u64).to_le_bytes());
        self.0.update(field);
    }

    fn end(self) -> Vec<u8> {
        self.0.finish().as_ref().to_vec()
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A path to hash, and how long git's ids are if its blob id is wanted.
struct Ask {
    path: PathBuf,
    blob: Option<usize>,
}

/// Begins the id git gives a blob of `size` bytes, `len` digits long.
fn blob_id(len: usize, size: u64) -> digest::Context {
    let mut id = digest::Context::new(if len == 40 {
        &digest::SHA1_FOR_LEGACY_USE_ONLY
    } else {
        &digest::SHA256
    });
    id.update(format!("blob {size}\0").as_bytes());
    id
}

fn link(to: &[u8], blob: Option<usize>) -> Found {
    let blob = blob.map(|len| {
        let mut id = blob_id(len, to.len() as u64);
        id.update(to);
        hex(id.finish().as_ref())
    });
    Found {
        fields: vec![b"link".to_vec(), to.to_vec()],
        mode: "120000",
        blob,
    }
}

/// One file's content; `None` when it changed or went while it was read.
fn read(path: &Path, stat: &Stat, blob: Option<usize>) -> std::io::Result<Option<Known>> {
    // Never waits for a pipe's other end, nor follows a link put there.
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let mut content = digest::Context::new(&digest::SHA256);
    let mut id = blob.map(|len| blob_id(len, stat.size));
    let mut buffer = vec![0; (stat.size as usize + 1).clamp(4096, 1 << 20)];
    loop {
        let n = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        content.update(&buffer[..n]);
        if let Some(id) = &mut id {
            id.update(&buffer[..n]);
        }
    }
    if Stat::of(&file.metadata()?) != *stat {
        return Ok(None);
    }
    Ok(Some(Known {
        stat: *stat,
        content: content.finish().as_ref().to_vec(),
        blob: id.map(|id| hex(id.finish().as_ref())),
    }))
}

/// What is at a path, as fields for a [`Sum`]. For a file or a link its
/// mode in git, and its blob id if asked.
struct Found {
    fields: Vec<Vec<u8>>,
    mode: &'static str,
    blob: Option<String>,
}

/// How a path that is in the index differs from it, or may.
struct Tracked {
    /// Its blob there.
    id: String,
    /// Its modes there and here, as git compares them; without the latter,
    /// what is found is compared.
    modes: (String, Option<String>),
}

impl Tracked {
    fn is_same(&self, found: &Found) -> bool {
        let here = self.modes.1.as_deref().unwrap_or(found.mode);
        self.modes.0 == here && found.blob.as_ref() == Some(&self.id)
    }
}

impl Found {
    fn only(kind: &str, what: Vec<u8>) -> Self {
        Self {
            fields: vec![kind.into(), what],
            mode: "",
            blob: None,
        }
    }
}

struct Reader<'a> {
    program: &'a str,
    before: Arc<Files>,
    now: Mutex<Files>,
}

impl Reader<'_> {
    fn look(&self, ask: &Ask) -> Found {
        // A file being written is read again, and by its times if it never
        // holds still.
        for _ in 0..3 {
            let meta = match std::fs::symlink_metadata(&ask.path) {
                Ok(meta) => meta,
                Err(e) if gone(&e) => return Found::only("gone", Vec::new()),
                Err(e) => return Found::only("error", e.kind().to_string().into()),
            };
            let kind = meta.file_type();
            if kind.is_symlink() {
                return match std::fs::read_link(&ask.path) {
                    Ok(to) => link(to.as_os_str().as_bytes(), ask.blob),
                    Err(_) => continue,
                };
            }
            let stat = Stat::of(&meta);
            if kind.is_dir() {
                return Found::only("dir", Vec::new());
            }
            if !kind.is_file() {
                return Found::only("other", stat.bytes());
            }
            let known = self
                .before
                .get(&ask.path)
                .filter(|k| k.stat == stat && (ask.blob.is_none() || k.blob.is_some()))
                .cloned();
            let known = match known {
                Some(known) => known,
                None => {
                    let began = now_ns();
                    match read(&ask.path, &stat, ask.blob) {
                        Ok(Some(known)) => {
                            if began - stat.ctime.max(stat.mtime) < SETTLED_NS {
                                return found(known);
                            }
                            known
                        }
                        Ok(None) => continue,
                        Err(e) if gone(&e) => continue,
                        // Cannot be read: it goes by its times.
                        Err(_) => return Found::only("unread", stat.bytes()),
                    }
                }
            };
            self.now
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(ask.path.clone(), known.clone());
            return found(known);
        }
        let stat = std::fs::symlink_metadata(&ask.path).map(|m| Stat::of(&m).bytes());
        Found::only("moving", stat.unwrap_or_default())
    }

    /// [`Self::look`] at each, in order.
    fn look_all(&self, asks: &[Ask]) -> Vec<Found> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let threads = threads.min(READERS).min(asks.len());
        if threads < 2 {
            return asks.iter().map(|a| self.look(a)).collect();
        }
        let next = AtomicUsize::new(0);
        let mut found: Vec<(usize, Found)> = std::thread::scope(|scope| {
            let readers: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(ask) = asks.get(i) else { return out };
                            out.push((i, self.look(ask)));
                        }
                    })
                })
                .collect();
            readers
                .into_iter()
                .flat_map(|r| r.join().expect("a reader does not panic"))
                .collect()
        });
        found.sort_by_key(|(i, _)| *i);
        found.into_iter().map(|(_, f)| f).collect()
    }

    /// Runs git so that it writes nothing, trusts no file system monitor
    /// and fetches nothing. `Ok(None)` when it says no (status 1).
    fn ask(&self, dir: &Path, args: &[&str]) -> Result<Option<Vec<u8>>, String> {
        let mut command = worktree::command(self.program, dir);
        command
            .args(["-c", "core.fsmonitor=false"])
            .args(["-c", "core.trustctime=true"])
            .args(["-c", "core.checkStat=default"])
            .args(args)
            .envs(review::QUIET.iter().copied())
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1");
        // A broken repository in the worktree is not taken for the worktree.
        if let Some(parent) = dir.canonicalize().ok().as_deref().and_then(Path::parent) {
            command.env("GIT_CEILING_DIRECTORIES", parent);
        }
        let out = command
            .output()
            .map_err(|e| format!("cannot run {}: {e}", self.program))?;
        match out.status.code() {
            Some(0) => Ok(Some(out.stdout)),
            Some(1) => Ok(None),
            _ => Err(review::error_of(&out, args)),
        }
    }

    fn git(&self, dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
        self.ask(dir, args)?
            .ok_or_else(|| format!("git {} failed", args.join(" ")))
    }

    /// The commit and the branch `dir` is on, either of which may be none.
    /// Whether it is on a branch.
    fn head(&self, dir: &Path, sum: &mut Sum) -> Result<bool, String> {
        let branch = self.ask(dir, &["symbolic-ref", "--quiet", "HEAD"])?;
        let commit = self.ask(dir, &["rev-parse", "--verify", "--quiet", "HEAD"])?;
        sum.add(branch.as_deref().unwrap_or_default());
        sum.add(commit.unwrap_or_default());
        Ok(branch.is_some())
    }

    /// The index of `dir`, whole: what is staged may be nowhere else.
    fn index(&self, dir: &Path, sum: &mut Sum) -> Result<Vec<Entry>, String> {
        let out = self.git(dir, &["ls-files", "--stage", "-v", "-z"])?;
        sum.add(&out);
        Ok(out
            .split(|&b| b == 0)
            .filter_map(Entry::parse)
            .collect::<Vec<_>>())
    }

    /// The agent's worktree at `dir`. Whether it is on a branch.
    fn worktree(&self, dir: &Path, sum: &mut Sum) -> Result<bool, String> {
        let on_branch = self.head(dir, sum)?;
        let index = self.index(dir, sum)?;

        // What differs from the index: git goes by the times it kept, and
        // does not keep new ones, so a file may be here that was only
        // touched.
        let mut paths: BTreeMap<Vec<u8>, Option<Tracked>> = BTreeMap::new();
        let out = self.git(
            dir,
            &[
                "diff-files",
                "--raw",
                "-z",
                "--no-renames",
                "--no-abbrev",
                "--ignore-submodules=none",
            ],
        )?;
        let mut fields = out.split(|&b| b == 0);
        while let (Some(what), Some(path)) = (fields.next(), fields.next()) {
            let what = String::from_utf8_lossy(what);
            let mut what = what.trim_start_matches(':').split(' ');
            let mut next = || what.next().unwrap_or_default().to_owned();
            let modes = (next(), Some(next()));
            paths.insert(path.to_vec(), Some(Tracked { id: next(), modes }));
        }
        // git does not look at a file it was told to leave alone.
        for entry in index.iter().filter(|e| e.unwatched) {
            let tracked = Tracked {
                id: entry.id.clone(),
                modes: (entry.mode.clone(), None),
            };
            paths.insert(entry.path.clone(), Some(tracked));
        }
        let mut repos: Vec<Vec<u8>> = Vec::new();
        for entry in index.iter().filter(|e| e.is_repo()) {
            paths.remove(&entry.path);
            repos.push(entry.path.clone());
        }
        let new = self.git(
            dir,
            &["ls-files", "--others", "--exclude-standard", "-z", "--"],
        )?;
        for path in new.split(|&b| b == 0).filter(|p| !p.is_empty()) {
            if path.ends_with(b"/") {
                repos.push(path.to_vec());
            } else {
                paths.insert(path.to_vec(), None);
            }
        }

        let asks: Vec<Ask> = paths
            .iter()
            .map(|(path, tracked)| Ask {
                path: join(dir, path),
                blob: tracked.as_ref().map(|t| t.id.len()),
            })
            .collect();
        // Told apart from the fields before it, which only name the paths.
        let mut content = Sum::new();
        for ((path, tracked), found) in paths.iter().zip(self.look_all(&asks)) {
            if tracked.as_ref().is_some_and(|t| t.is_same(&found)) {
                continue;
            }
            content.add(path);
            let mode = tracked.as_ref().and_then(|t| t.modes.1.as_deref());
            content.add(mode.unwrap_or_default());
            found.fields.iter().for_each(|f| content.add(f));
        }
        sum.add(content.end());
        for path in repos {
            sum.add(&path);
            sum.add(self.repo(&join(dir, &path), 1));
        }
        sum.add(self.designs(dir));
        Ok(on_branch)
    }

    /// A repository inside the worktree: its refs may be nowhere else
    /// either. One git cannot read goes by every file in it.
    fn repo(&self, dir: &Path, depth: usize) -> Vec<u8> {
        let mut sum = Sum::new();
        if depth <= MAX_DEPTH && dir.join(".git").symlink_metadata().is_ok() {
            match self.read_repo(dir, depth, &mut sum) {
                Ok(()) => return sum.end(),
                Err(e) => tracing::debug!("cannot read {}: {e}", dir.display()),
            }
        }
        let mut sum = Sum::new();
        self.walk(dir, &[], &mut sum);
        sum.end()
    }

    /// Its settings are whatever is in the worktree, so nothing runs here
    /// that would run a filter they name: every file in it is read.
    fn read_repo(&self, dir: &Path, depth: usize, sum: &mut Sum) -> Result<(), String> {
        let dirs = self.git(
            dir,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-dir",
                "--git-common-dir",
            ],
        )?;
        let mut dirs = dirs.split(|&b| b == b'\n');
        // Not those of a repository this is only a worktree of.
        if dirs.next() == dirs.next() {
            sum.add(self.git(dir, &["for-each-ref", "--format=%(objectname) %(refname)"])?);
        }
        self.head(dir, sum)?;
        let index = self.index(dir, sum)?;
        let repos: Vec<&[u8]> = index
            .iter()
            .filter(|e| e.is_repo())
            .map(|e| e.path.as_slice())
            .collect();
        let new = self.git(
            dir,
            &["ls-files", "--others", "--exclude-standard", "-z", "--"],
        )?;
        let mut paths: Vec<&[u8]> = index
            .iter()
            .map(|e| e.path.as_slice())
            .chain(new.split(|&b| b == 0).filter(|p| !p.is_empty()))
            .collect();
        paths.sort_unstable();
        paths.dedup();
        let (repos, files): (Vec<&[u8]>, Vec<&[u8]>) = paths
            .into_iter()
            .partition(|p| p.ends_with(b"/") || repos.contains(p));
        self.all(dir, &files, sum);
        for path in repos {
            sum.add(path);
            sum.add(self.repo(&join(dir, path), depth + 1));
        }
        Ok(())
    }

    fn all(&self, dir: &Path, paths: &[&[u8]], sum: &mut Sum) {
        let asks: Vec<Ask> = paths
            .iter()
            .map(|path| Ask {
                path: join(dir, path),
                blob: None,
            })
            .collect();
        for (path, found) in paths.iter().zip(self.look_all(&asks)) {
            sum.add(path);
            found.fields.iter().for_each(|f| sum.add(f));
        }
    }

    /// Every file below `dir`, but those named `without` in it.
    fn walk(&self, dir: &Path, without: &[&str], sum: &mut Sum) {
        let mut names: Vec<Vec<u8>> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().as_bytes().to_vec())
            .filter(|n| !without.iter().any(|w| w.as_bytes() == n))
            .collect();
        names.sort_unstable();
        let (dirs, files): (Vec<&[u8]>, Vec<&[u8]>) = names
            .iter()
            .map(Vec::as_slice)
            .partition(|n| join(dir, n).symlink_metadata().is_ok_and(|m| m.is_dir()));
        self.all(dir, &files, sum);
        for name in dirs {
            let mut below = Sum::new();
            self.walk(&join(dir, name), &[], &mut below);
            sum.add(name);
            sum.add(below.end());
        }
    }

    /// The agent's designs, with the pictures and styles beside them. A
    /// link to a folder elsewhere loses only the link.
    fn designs(&self, dir: &Path) -> Vec<u8> {
        let mut sum = Sum::new();
        let (strata, designs) = (dir.join(".strata"), dir.join(".strata/design"));
        if [&strata, &designs]
            .iter()
            .all(|d| d.symlink_metadata().is_ok_and(|m| m.is_dir()))
        {
            self.walk(&designs, &["plan.html", "shots"], &mut sum);
        }
        sum.end()
    }
}

fn found(known: Known) -> Found {
    let executable = known.stat.mode & 0o111 != 0;
    Found {
        fields: vec![
            if executable { "program" } else { "file" }.into(),
            known.content,
        ],
        mode: if executable { "100755" } else { "100644" },
        blob: known.blob,
    }
}

fn gone(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

fn now_ns() -> i128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i128)
}

fn join(dir: &Path, path: &[u8]) -> PathBuf {
    let path = path.strip_suffix(b"/").unwrap_or(path);
    dir.join(OsStr::from_bytes(path))
}

/// A line of `git ls-files --stage -v`: `H 100644 <id> 0\t<path>`.
struct Entry {
    mode: String,
    id: String,
    path: Vec<u8>,
    /// Marked "assume unchanged" or "skip worktree".
    unwatched: bool,
}

impl Entry {
    fn parse(line: &[u8]) -> Option<Self> {
        let tab = line.iter().position(|&b| b == b'\t')?;
        let what = String::from_utf8_lossy(&line[..tab]).into_owned();
        let mut what = what.split(' ');
        let tag = what.next()?;
        Some(Self {
            unwatched: tag == "S" || tag.starts_with(|c: char| c.is_ascii_lowercase()),
            mode: what.next()?.to_owned(),
            id: what.next()?.to_owned(),
            path: line[tab + 1..].to_vec(),
        })
    }

    fn is_repo(&self) -> bool {
        self.mode == "160000"
    }
}

// ---- The value ----

/// The work of `w` as it is now. With `anew`, every file is read again.
pub fn read_work(program: &str, w: &Worktree, hashes: &Hashes, anew: bool) -> Result<Work, String> {
    let (repo, dir) = (Path::new(&w.repo), Path::new(&w.path));
    let reader = Reader {
        program,
        before: if anew {
            Arc::default()
        } else {
            hashes.of(&w.agent)
        },
        now: Mutex::default(),
    };
    let mut sum = Sum::new();
    sum.add(VERSION);
    let branch = format!("refs/heads/{}", w.branch);
    let tip = reader
        .ask(repo, &["rev-parse", "--verify", "--quiet", &branch])?
        .map(|o| review::trimmed(&o));
    sum.add(tip.as_deref().unwrap_or_default());
    let target = review::target_ref(program, repo);
    sum.add(target.as_deref().unwrap_or_default());
    let present = dir.is_dir();
    sum.add([u8::from(present)]);
    let mut on_branch = true;
    if present {
        on_branch = reader.worktree(dir, &mut sum)?;
        hashes.keep(
            &w.agent,
            reader.now.into_inner().unwrap_or_else(|e| e.into_inner()),
        );
    }
    // Commits another branch had are lost too once that one is gone. What
    // cannot be counted was said to be so.
    let lost = review::lost_revs(
        w,
        target.as_deref(),
        &w.base,
        tip.is_some(),
        !on_branch,
        present,
    )
    .list(program);
    sum.add([u8::from(lost.is_ok())]);
    sum.add(lost.unwrap_or_default());
    Ok(Work {
        value: format!("{VERSION}:{}", hex(&sum.end())),
        tip,
    })
}

/// The value of [`read_work`]; `None`, and why in the log, when it cannot
/// be had.
pub(super) fn value(program: &str, w: &Worktree, hashes: &Hashes) -> Option<String> {
    read_work(program, w, hashes, false)
        .inspect_err(|e| tracing::warn!("cannot tell the work of {} apart: {e}", w.branch))
        .ok()
        .map(|work| work.value)
}

/// The work of `w`, if it is what `expect` stands for; else why not, as a
/// clause.
pub(super) fn check(
    program: &str,
    w: &Worktree,
    hashes: &Hashes,
    expect: &str,
    anew: bool,
) -> Result<Work, String> {
    match read_work(program, w, hashes, anew) {
        Ok(work) if work.value == expect => Ok(work),
        Ok(_) => Err(format!("the work on {} is not what was shown", w.branch)),
        Err(e) => Err(format!(
            "strata cannot tell whether the work on {} is what was shown ({e})",
            w.branch
        )),
    }
}
