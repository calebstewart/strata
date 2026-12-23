//! The files of an agent's worktree, for the agent window's `@` popup
//! (`agent.files`, #250).
//!
//! The list is `git ls-files` in the agent's worktree (or its directory,
//! for an agent strata did not start in one: the files under it, relative
//! to it, as the agent names them), or in the project's checkout for its
//! new-session tab: tracked files, then untracked ones git does not
//! ignore, sorted, without duplicates. It is read afresh on each call, off
//! the async runtime, and bounded:
//!
//! - at most [`MAX_FILES`] paths and [`MAX_BYTES`] of git's output, tracked
//!   files first: untracked ones only fill what room is left, so a large
//!   untracked tree (build output) cannot push the repository's own files
//!   out;
//! - within [`TIMEOUT`]: listing untracked files walks every directory git
//!   does not ignore, which in a big tree (a repository at `$HOME`) can
//!   take minutes, so git is stopped there and what it gave is kept;
//! - one listing of a directory at a time: a call while one runs is
//!   refused, and the one running answers.
//!
//! `truncated` is set when any of these cut the list. File names are the
//! repository's (an agent may have made them), so a path that would not
//! draw as what it is (control, bidi or invisible characters) or is not
//! UTF-8 is left out.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use strata_ipc::RpcError;

use super::messages::text::draws_whole;
use super::{worktree, AgentService};
use crate::rpc::Registry;

/// The most paths listed.
pub const MAX_FILES: usize = 20_000;
/// The most of git's output read.
pub const MAX_BYTES: usize = 4 << 20;
/// How long a listing may take.
pub const TIMEOUT: Duration = Duration::from_secs(2);

/// What `agent.files` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Files {
    /// Relative to the directory listed (the agent's own), with `/`
    /// between parts.
    pub files: Vec<String>,
    /// There were more than were listed.
    pub truncated: bool,
}

/// The bounds of one listing.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub files: usize,
    pub bytes: usize,
    pub timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            files: MAX_FILES,
            bytes: MAX_BYTES,
            timeout: TIMEOUT,
        }
    }
}

/// `out` (`ls-files -z`) as paths: only those that draw whole, sorted,
/// without duplicates.
pub fn paths(out: &[u8]) -> Vec<String> {
    let mut files: Vec<String> = out
        .split(|&b| b == 0)
        .filter(|p| !p.is_empty())
        .filter_map(|p| std::str::from_utf8(p).ok())
        .filter(|p| draws_whole(p) && !p.contains(['\n', '\t']))
        .map(str::to_owned)
        .collect();
    files.sort();
    files.dedup();
    files
}

/// Runs `git ls-files args` in `dir` and reads at most `max` bytes of its
/// output, stopping it at `deadline`: the output up to its last whole path,
/// and whether it was cut. An error if git failed before either.
fn ls_files(
    program: &str,
    dir: &Path,
    args: &[&str],
    max: usize,
    deadline: Instant,
) -> Result<(Vec<u8>, bool), RpcError> {
    let mut child = worktree::command(program, dir)
        .arg("ls-files")
        .arg("-z")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdout(Stdio::piped())
        // Not read: a full pipe would block git while this reads stdout.
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| RpcError::internal(format!("cannot run {program}: {e}")))?;
    let stdout = child.stdout.take();
    // Read on a thread, so the wait can end at the deadline; killing git
    // closes the pipe, which ends the read.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(stdout) = stdout {
            let _ = stdout.take(max as u64 + 1).read_to_end(&mut out);
        }
        let _ = tx.send(out);
    });
    let wait = deadline.saturating_duration_since(Instant::now());
    let (mut out, late) = match rx.recv_timeout(wait) {
        Ok(out) => (out, false),
        Err(_) => {
            let _ = child.kill();
            (rx.recv().unwrap_or_default(), true)
        }
    };
    let cut = late || out.len() > max;
    if cut {
        let _ = child.kill();
        // The last path may be partial.
        let keep = out[..out.len().min(max)]
            .iter()
            .rposition(|&b| b == 0)
            .map_or(0, |i| i + 1);
        out.truncate(keep);
    }
    let status = child
        .wait()
        .map_err(|e| RpcError::internal(format!("cannot run {program}: {e}")))?;
    if !cut && !status.success() {
        return Err(RpcError::internal(format!(
            "{} is not in a git repository",
            dir.display()
        )));
    }
    Ok((out, cut))
}

/// `git ls-files` in `dir`, bounded by `limits`: tracked files, then
/// untracked ones in what room is left.
pub fn list(program: &str, dir: &Path, limits: Limits) -> Result<Files, RpcError> {
    let deadline = Instant::now() + limits.timeout;
    let (out, mut cut) = ls_files(program, dir, &["--cached"], limits.bytes, deadline)?;
    let mut files = paths(&out);
    if files.len() > limits.files {
        files.truncate(limits.files);
        cut = true;
    }
    let room = limits.bytes - out.len();
    if !cut && files.len() < limits.files && room > 0 {
        let others = ls_files(
            program,
            dir,
            &["--others", "--exclude-standard"],
            room,
            deadline,
        );
        match others {
            Ok((out, more)) => {
                cut |= more;
                let tracked: std::collections::HashSet<&str> =
                    files.iter().map(String::as_str).collect();
                let mut new: Vec<String> = paths(&out)
                    .into_iter()
                    .filter(|p| !tracked.contains(p.as_str()))
                    .collect();
                let room = limits.files - files.len();
                if new.len() > room {
                    new.truncate(room);
                    cut = true;
                }
                files.extend(new);
                files.sort();
            }
            // The tracked files are still worth having.
            Err(_) => cut = true,
        }
    }
    Ok(Files {
        files,
        truncated: cut,
    })
}

/// Holds `dir` in [`AgentService::listing`] while it is listed.
struct Listing<'a> {
    service: &'a AgentService,
    dir: PathBuf,
}

impl Drop for Listing<'_> {
    fn drop(&mut self) {
        if let Ok(mut set) = self.service.listing.lock() {
            set.remove(&self.dir);
        }
    }
}

impl AgentService {
    /// Where `agent.files` lists: agent `id`'s worktree, or its directory;
    /// or the project's checkout.
    fn files_dir(&self, id: Option<&str>, project: Option<i64>) -> Result<PathBuf, RpcError> {
        let inner = self.lock();
        match (id, project) {
            (Some(id), None) => {
                if let Some(w) = inner.worktrees.get(id) {
                    return Ok(PathBuf::from(&w.path));
                }
                let agent = inner
                    .agents
                    .get(id)
                    .ok_or_else(|| RpcError::not_found(format!("no agent {id}")))?;
                agent
                    .cwd
                    .as_ref()
                    .map(PathBuf::from)
                    .ok_or_else(|| RpcError::not_found(format!("{id} has no directory")))
            }
            (None, Some(project)) => inner
                .projects
                .iter()
                .find(|p| p.id == project)
                .map(|p| PathBuf::from(&p.path))
                .ok_or_else(|| RpcError::not_found(format!("no project {project}"))),
            _ => Err(RpcError::invalid_params(
                "agent.files takes an id or a project",
            )),
        }
    }

    /// `agent.files`.
    pub async fn files(&self, id: Option<&str>, project: Option<i64>) -> Result<Files, RpcError> {
        let dir = self.files_dir(id, project)?;
        let fresh = self
            .listing
            .lock()
            .map_err(|_| RpcError::internal("agent.files failed: a poisoned lock"))?
            .insert(dir.clone());
        if !fresh {
            return Err(RpcError::internal(format!(
                "{} is being listed already",
                dir.display()
            )));
        }
        let _listing = Listing {
            service: self,
            dir: dir.clone(),
        };
        let git = self.git();
        tokio::task::spawn_blocking(move || list(&git, &dir, Limits::default()))
            .await
            .map_err(|e| RpcError::internal(format!("agent.files failed: {e}")))?
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilesParams {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    project: Option<i64>,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    registry.register("agent.files", move |p: FilesParams| {
        let s = service.clone();
        async move { s.files(p.id.as_deref(), p.project).await }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn paths_are_clean_sorted_and_once() {
        let out = b"shell/overlay/Tile.qml\0README.md\0README.md\0bad\x1bname\0rtl\xe2\x80\xaeexe.txt\0\xff\xfe\0line\nbreak\0";
        assert_eq!(paths(out), ["README.md", "shell/overlay/Tile.qml"]);
    }

    /// A stand-in for git: `script` runs with git's arguments
    /// (`-C dir ls-files -z ...`).
    fn fake_git(dir: &Path, script: &str) -> String {
        let path = dir.join("git");
        std::fs::write(&path, format!("#!/bin/sh\n{script}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.to_str().unwrap().to_owned()
    }

    const TRACKED_AND_NEW: &str = r#"case "$*" in
*--cached*) printf 'b.rs\0a.rs\0' ;;
*) printf 'a.rs\0n1\0n2\0n3\0' ;;
esac
"#;

    #[test]
    fn tracked_files_come_first_and_new_ones_fill_the_room() {
        let dir = tempfile::tempdir().unwrap();
        let git = fake_git(dir.path(), TRACKED_AND_NEW);
        let limits = |files, bytes| Limits {
            files,
            bytes,
            timeout: Duration::from_secs(10),
        };
        let all = list(&git, dir.path(), limits(10, 1000)).unwrap();
        assert_eq!(all.files, ["a.rs", "b.rs", "n1", "n2", "n3"]);
        assert!(!all.truncated);
        // Room for one new file: the tracked ones stay.
        let few = list(&git, dir.path(), limits(3, 1000)).unwrap();
        assert_eq!(few.files, ["a.rs", "b.rs", "n1"]);
        assert!(few.truncated);
        // Bytes for the tracked ones and one more.
        let short = list(&git, dir.path(), limits(10, 19)).unwrap();
        assert_eq!(short.files, ["a.rs", "b.rs", "n1"]);
        assert!(short.truncated);
    }

    #[test]
    fn a_slow_listing_stops_at_the_deadline_with_what_it_had() {
        let dir = tempfile::tempdir().unwrap();
        let git = fake_git(
            dir.path(),
            r#"case "$*" in
*--cached*) printf 'a.rs\0' ;;
*) printf 'new.rs\0half'; exec sleep 30 ;;
esac
"#,
        );
        let started = Instant::now();
        let out = list(
            &git,
            dir.path(),
            Limits {
                timeout: Duration::from_millis(300),
                ..Limits::default()
            },
        )
        .unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(out.files, ["a.rs", "new.rs"]);
        assert!(out.truncated);
    }

    #[test]
    fn not_a_repository_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let git = fake_git(dir.path(), "exit 128\n");
        assert!(list(&git, dir.path(), Limits::default()).is_err());
    }
}
