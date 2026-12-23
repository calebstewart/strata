//! The files of an agent's worktree, for the agent window's `@` popup
//! (`agent.files`, #250).
//!
//! The list is `git ls-files` in the agent's worktree (or its directory,
//! for an agent strata did not start in one: the files under it, relative
//! to it, as the agent names them), or in the project's checkout for its
//! new-session tab: tracked files and untracked ones git does not ignore,
//! sorted, without duplicates. It is read afresh on each call, off the
//! async runtime, and bounded: at most [`MAX_FILES`] paths and
//! [`MAX_BYTES`] of git's output, with `truncated` set when there were
//! more. File names are the repository's (an agent may have made them), so
//! a path that would not draw as what it is (control, bidi or invisible
//! characters) or is not UTF-8 is left out.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use strata_ipc::RpcError;

use super::messages::text::draws_whole;
use super::{worktree, AgentService};
use crate::rpc::Registry;

/// The most paths listed.
pub const MAX_FILES: usize = 20_000;
/// The most of git's output read.
pub const MAX_BYTES: usize = 4 << 20;

/// What `agent.files` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Files {
    /// Relative to the directory listed (the agent's own), with `/`
    /// between parts.
    pub files: Vec<String>,
    /// There were more than were listed.
    pub truncated: bool,
}

/// `out` (`ls-files -z`) as paths: only those that draw whole, sorted,
/// without duplicates, at most [`MAX_FILES`]; and whether any were cut.
pub fn paths(out: &[u8]) -> (Vec<String>, bool) {
    let mut files: Vec<String> = out
        .split(|&b| b == 0)
        .filter(|p| !p.is_empty())
        .filter_map(|p| std::str::from_utf8(p).ok())
        .filter(|p| draws_whole(p) && !p.contains(['\n', '\t']))
        .map(str::to_owned)
        .collect();
    files.sort();
    files.dedup();
    let cut = files.len() > MAX_FILES;
    files.truncate(MAX_FILES);
    (files, cut)
}

/// `git ls-files` in `dir`, bounded.
pub fn list(program: &str, dir: &Path) -> Result<Files, RpcError> {
    let args = [
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ];
    let mut child = worktree::command(program, dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdout(Stdio::piped())
        // Not read: a full pipe would block git while this reads stdout.
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| RpcError::internal(format!("cannot run {program}: {e}")))?;
    let mut out = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        stdout
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|e| RpcError::internal(format!("cannot read git's output: {e}")))?;
    }
    let mut cut = out.len() > MAX_BYTES;
    if cut {
        let _ = child.kill();
        // The last path may be partial.
        out.truncate(
            out[..MAX_BYTES]
                .iter()
                .rposition(|&b| b == 0)
                .map_or(0, |i| i + 1),
        );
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
    let (files, more) = paths(&out);
    cut |= more;
    Ok(Files {
        files,
        truncated: cut,
    })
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
        let git = self.git();
        tokio::task::spawn_blocking(move || list(&git, &dir))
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

    #[test]
    fn paths_are_clean_sorted_and_once() {
        let out = b"shell/overlay/Tile.qml\0README.md\0README.md\0bad\x1bname\0rtl\xe2\x80\xaeexe.txt\0\xff\xfe\0line\nbreak\0";
        let (files, cut) = paths(out);
        assert_eq!(files, ["README.md", "shell/overlay/Tile.qml"]);
        assert!(!cut);
    }

    #[test]
    fn paths_stop_at_the_cap() {
        let out: Vec<u8> = (0..MAX_FILES + 5)
            .flat_map(|i| format!("f{i:06}\0").into_bytes())
            .collect();
        let (files, cut) = paths(&out);
        assert_eq!(files.len(), MAX_FILES);
        assert!(cut);
    }
}
