//! Which project an agent works on, from its working directory.
//!
//! An agent belongs to the project whose path contains its working
//! directory (the deepest such project, if they nest), or to the project
//! whose repository its git worktree belongs to. The second rule is what
//! makes an agent in `~/src/strata-wt/feature` (a `git worktree add` of
//! `~/src/strata`) part of `strata`: a linked worktree's `.git` is a file
//! pointing into the main repository's `.git/worktrees/<name>`, whose
//! `commondir` leads back to the main `.git`.

use std::path::{Path, PathBuf};

use strata_ipc::ProjectInfo;

/// The project `cwd` belongs to, if any.
pub fn project_for(cwd: &Path, projects: &[ProjectInfo]) -> Option<i64> {
    // A deleted directory cannot be canonicalized; its path as given is
    // still worth matching.
    let cwd = cwd.canonicalize().unwrap_or_else(|_| cwd.to_owned());
    let main = main_worktree(&cwd);
    projects
        .iter()
        .filter(|p| {
            let path = Path::new(&p.path);
            cwd.starts_with(path) || main.as_deref().is_some_and(|m| m.starts_with(path))
        })
        .max_by_key(|p| p.path.len())
        .map(|p| p.id)
}

/// What to call an agent working in `cwd`: the name of the repository or
/// worktree it is in (so an agent in `strata-wt/feature/src` is "feature"),
/// or the directory's own name outside any repository.
pub fn display_name(cwd: &Path) -> String {
    let root = cwd
        .ancestors()
        .find(|d| d.join(".git").exists())
        .unwrap_or(cwd);
    root.file_name()
        .or(cwd.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/".into())
}

/// For a directory inside a linked git worktree, the main worktree of its
/// repository. `None` inside a main worktree (or outside any repository):
/// the path itself already says which project it is.
fn main_worktree(dir: &Path) -> Option<PathBuf> {
    let root = dir.ancestors().find(|d| d.join(".git").exists())?;
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return None;
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
    let gitdir = root.join(gitdir);
    // Submodules have a gitdir but no commondir: they are their own
    // repository, and fall back to the path rule.
    let common = std::fs::read_to_string(gitdir.join("commondir")).ok()?;
    let common = gitdir.join(common.trim()).canonicalize().ok()?;
    // A bare repository has no main worktree.
    (common.file_name()? == ".git").then(|| common.parent().map(Path::to_owned))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: i64, path: &Path) -> ProjectInfo {
        ProjectInfo {
            id,
            path: path.canonicalize().unwrap().to_string_lossy().into_owned(),
            name: format!("p{id}"),
            workspace: format!("p{id}"),
            open: true,
            active: false,
            monitor: None,
            windows: 0,
            terminals: 0,
            last_opened_at: None,
            color: None,
            default_permission_mode: None,
            default_model: None,
            first_open: None,
            approve_pull_request: None,
            approve_code_review: None,
            home: false,
        }
    }

    /// A main repository and a linked worktree beside it, laid out as `git
    /// worktree add` does.
    fn repo_with_worktree(base: &Path) -> (PathBuf, PathBuf) {
        let main = base.join("strata");
        let wt = base.join("strata-wt").join("feature");
        let admin = main.join(".git/worktrees/feature");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(main.join("src")).unwrap();
        std::fs::create_dir_all(wt.join("src/deep")).unwrap();
        std::fs::write(admin.join("commondir"), "../..\n").unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        (main, wt)
    }

    #[test]
    fn worktrees_belong_to_their_repository() {
        let dir = tempfile::tempdir().unwrap();
        let (main, wt) = repo_with_worktree(dir.path());
        let other = dir.path().join("other");
        std::fs::create_dir_all(other.join(".git")).unwrap();
        let projects = [project(1, &main), project(2, &other)];

        assert_eq!(project_for(&main.join("src"), &projects), Some(1));
        assert_eq!(project_for(&wt.join("src/deep"), &projects), Some(1));
        assert_eq!(project_for(&other, &projects), Some(2));
        assert_eq!(project_for(dir.path(), &projects), None);
        assert_eq!(display_name(&wt.join("src/deep")), "feature");
        assert_eq!(display_name(&main.join("src")), "strata");
        assert_eq!(
            display_name(dir.path()),
            dir.path().file_name().unwrap().to_str().unwrap()
        );
    }

    #[test]
    fn the_deepest_project_wins_and_relative_gitdirs_work() {
        let dir = tempfile::tempdir().unwrap();
        let (main, wt) = repo_with_worktree(dir.path());
        // git writes a relative gitdir with worktree.useRelativePaths.
        std::fs::write(
            wt.join(".git"),
            "gitdir: ../../strata/.git/worktrees/feature\n",
        )
        .unwrap();
        let projects = [project(1, &main), project(3, &wt)];
        assert_eq!(project_for(&wt.join("src"), &projects), Some(3));
        let projects = [project(1, &main)];
        assert_eq!(project_for(&wt.join("src"), &projects), Some(1));
    }

    #[test]
    fn missing_directories_match_by_path() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("strata");
        std::fs::create_dir_all(main.join(".git")).unwrap();
        let projects = [project(1, &main)];
        let gone = main.canonicalize().unwrap().join("deleted/dir");
        assert_eq!(project_for(&gone, &projects), Some(1));
    }
}
