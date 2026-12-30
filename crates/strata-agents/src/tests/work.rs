//! A discard or a merge takes only the work that was shown (#645).

use std::future::Future;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::work::{self, Hashes};

type Change = fn(&Path);

/// What can come between the question and the discard.
const LATE: &[(&str, Change)] = &[
    ("a commit", |wt| Review::commit(wt, "late.txt", "late\n")),
    ("a changed file", |wt| write(wt, "README", "changed\n")),
    ("a staged change the file does not have", |wt| {
        write(wt, "README", "staged\n");
        run_git(wt, &["add", "README"]);
        write(wt, "README", "hello\n");
    }),
    ("a new file", |wt| write(wt, "late.txt", "late\n")),
    ("a moved HEAD", |wt| {
        run_git(wt, &["checkout", "-q", "--detach"]);
        run_git(wt, &["update-ref", "--no-deref", "HEAD", "HEAD~1"]);
    }),
];

/// One after the other, each makes other work of what [`with_work`] made.
const CHANGES: &[(&str, Change)] = &[
    ("a commit that changes no file", |wt| {
        run_git(wt, &["commit", "-qm", "again", "--allow-empty"]);
    }),
    ("a file changed once more", |wt| {
        write(wt, "edited.txt", "edit 2\n")
    }),
    ("a deleted file", |wt| {
        std::fs::remove_file(wt.join("README")).unwrap()
    }),
    ("a staged deletion", |wt| {
        run_git(wt, &["rm", "-q", "--cached", "README"]);
    }),
    ("a staged change", |wt| {
        run_git(wt, &["add", "edited.txt"]);
    }),
    ("a new file changed", |wt| write(wt, "new.txt", "new 2\n")),
    ("a new file renamed", |wt| {
        std::fs::rename(wt.join("new.txt"), wt.join("newer.txt")).unwrap()
    }),
    ("a new file in a new folder", |wt| {
        std::fs::create_dir(wt.join("sub")).unwrap();
        write(wt, "sub/late.txt", "late\n");
    }),
    ("an executable bit", |wt| {
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(wt.join("newer.txt"), mode).unwrap();
    }),
    ("a link", |wt| {
        std::os::unix::fs::symlink("a", wt.join("link")).unwrap()
    }),
    ("a design", |wt| write(wt, ".strata/design/a.html", "<p>2")),
    ("a design's style", |wt| {
        write(wt, ".strata/design/a.css", "p {}")
    }),
    ("a file git was told to leave alone", |wt| {
        write(wt, "alone.txt", "changed\n")
    }),
    ("a commit in a repository of its own", |wt| {
        Review::commit(&wt.join("nested"), "in.txt", "2\n")
    }),
    ("a change in a repository of its own", |wt| {
        write(wt, "nested/in.txt", "3\n")
    }),
    ("a stash in a repository of its own", |wt| {
        run_git(&wt.join("nested"), &["stash", "-q"]);
    }),
    ("the branch that had its commits", |wt| {
        run_git(wt, &["branch", "-qD", "kept"]);
    }),
    ("another branch", |wt| {
        run_git(wt, &["checkout", "-q", "-b", "other"]);
    }),
    ("no branch", |wt| {
        run_git(wt, &["checkout", "-q", "--detach"]);
    }),
    ("a commit on no branch", |wt| {
        run_git(wt, &["commit", "-qm", "late", "--allow-empty"]);
    }),
];

fn write(dir: &Path, file: &str, content: &str) {
    std::fs::write(dir.join(file), content).unwrap();
}

/// An agent with work of each kind.
async fn with_work() -> Review {
    let r = Review::new().await;
    let wt = r.wt();
    Review::commit(wt, "alone.txt", "a\n");
    run_git(wt, &["update-index", "--assume-unchanged", "alone.txt"]);
    Review::commit(wt, "edited.txt", "e\n");
    write(wt, "edited.txt", "edit 1\n");
    write(wt, "new.txt", "new 1\n");
    std::fs::create_dir_all(wt.join(".strata/design")).unwrap();
    write(wt, ".strata/design/a.html", "<p>1");
    let nested = wt.join("nested");
    std::fs::create_dir(&nested).unwrap();
    run_git(&nested, &["init", "-q", "-b", "main"]);
    Review::commit(&nested, "in.txt", "1\n");
    run_git(wt, &["branch", "kept"]);
    r
}

impl Review {
    async fn work(&self, method: &str) -> String {
        let reply = self.call(method).await.unwrap();
        reply["work"].as_str().expect("a value").to_owned()
    }

    async fn expecting(&self, method: &str, work: &str) -> Result<Value, RpcError> {
        self.registry
            .call(method, json!({"id": self.agent.agent, "expect": work}))
            .await
    }

    /// Every file and ref there is, and whether the agent is still listed.
    fn everything(&self) -> (Vec<(PathBuf, Vec<u8>)>, String, bool) {
        fn files(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if entry.file_type().unwrap().is_dir() {
                    files(&path, out);
                } else {
                    out.push((path.clone(), std::fs::read(&path).unwrap_or_default()));
                }
            }
        }
        let mut out = Vec::new();
        files(self.wt(), &mut out);
        out.sort();
        let refs = run_git(self.repo(), &["for-each-ref"]);
        let id = &self.agent.agent;
        (out, refs, self.service.list().iter().any(|a| a.id == *id))
    }
}

fn assert_changed(err: &RpcError, said: &str, what: &str) {
    assert_eq!(err.code, codes::GIT_REFUSED, "{what}: {}", err.message);
    assert_eq!(err.data, Some(json!({"reason": "changed"})), "{what}");
    assert!(err.message.contains(said), "{what}: {}", err.message);
}

#[tokio::test]
async fn every_change_makes_other_work() {
    let r = with_work().await;
    let tree = r.service.tree(&r.agent.agent).unwrap();
    let git = isolated_git(r._f.db.path());
    let hashes = Hashes::default();
    let read = |anew| work::read_work(&git, &tree, &hashes, anew).unwrap().value;
    let mut seen = vec![read(false)];
    for (what, change) in CHANGES {
        change(r.wt());
        let now = read(false);
        assert!(!seen.contains(&now), "{what}");
        assert_eq!(read(true), now, "{what}");
        seen.push(now);
    }
}

#[tokio::test]
async fn work_that_came_after_the_question_is_not_discarded() {
    for (what, change) in LATE {
        let r = with_work().await;
        let shown = r.work("agent.diff").await;
        change(r.wt());
        let before = r.everything();
        let err = r.expecting("agent.discard", &shown).await.unwrap_err();
        assert_changed(&err, "nothing was deleted", what);
        assert_changed(&err, "session was not stopped", what);
        assert_eq!(r.everything(), before, "{what}");
        assert!(r.host.calls().is_empty(), "{what}");

        // Shown again, it goes.
        let shown = r.work("agent.diff").await;
        r.expecting("agent.discard", &shown).await.unwrap();
        assert!(!r.wt().exists(), "{what}");
        assert!(!run_git(r.repo(), &["branch", "--list"]).contains("lock-footer"));
    }
}

#[tokio::test]
async fn work_that_came_while_the_session_stopped_is_not_discarded() {
    for (what, change) in LATE {
        let r = with_work().await;
        let shown = r.work("agent.diffStat").await;
        let (wt, change) = (r.wt().to_owned(), *change);
        *r.host.during.lock().unwrap() = Some(Box::new(move || change(&wt)));
        let err = r.expecting("agent.discard", &shown).await.unwrap_err();
        assert_changed(&err, "nothing was deleted", what);
        assert_changed(&err, "session was stopped", what);
        assert_eq!(r.host.methods(), ["agent.host.stop"], "{what}");
        let (files, refs, listed) = r.everything();
        assert!(!files.is_empty() && listed, "{what}");
        assert!(refs.contains("refs/heads/lock-footer"), "{what}");
        // It can go on.
        r.service
            .prompt(&r.agent.agent, "go on".into())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn the_same_work_is_discarded_and_every_reply_names_it_alike() {
    let r = with_work().await;
    let shown = r.work("agent.diff").await;
    assert_eq!(shown, r.work("agent.diffStat").await);

    // Only touched, or refreshed by git, or ignored: nothing is lost by it.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let readme = std::fs::File::options()
        .append(true)
        .open(r.wt().join("README"))
        .unwrap();
    readme.set_modified(later).unwrap();
    assert_eq!(shown, r.work("agent.diffStat").await);
    run_git(r.wt(), &["status"]);
    assert_eq!(shown, r.work("agent.diffStat").await);
    write(r.wt(), ".strata/ignored", "x");
    write(r.wt(), ".strata/design/plan.html", "x");
    assert_eq!(shown, r.work("agent.diffStat").await);
    // Nor by another agent's commit on the checkout's branch.
    Review::commit(r.repo(), "other.txt", "o\n");
    assert_eq!(shown, r.work("agent.diffStat").await);

    r.expecting("agent.discard", &shown).await.unwrap();
    assert_eq!(r.host.methods(), ["agent.host.stop"]);
    assert!(!r.wt().exists());
    assert!(r.service.list().is_empty());
}

#[tokio::test]
async fn a_discard_without_the_value_takes_whatever_is_there() {
    for params in [json!({}), json!({"expect": null})] {
        let r = with_work().await;
        write(r.wt(), "late.txt", "late\n");
        let mut params = params;
        params["id"] = json!(r.agent.agent);
        r.registry.call("agent.discard", params).await.unwrap();
        assert!(!r.wt().exists());
    }
}

/// The last files of a diff are left out of it, and long ones cut.
#[tokio::test]
async fn what_the_diff_cuts_or_leaves_out_counts() {
    let r = Review::new().await;
    for i in 0..review::MAX_FILES + 5 {
        write(r.wt(), &format!("f{i:04}"), "x\n");
    }
    write(r.wt(), "a-long", &"line\n".repeat(review::MAX_LINES * 2));
    let mut large = vec![b'x'; 3 << 20];
    std::fs::write(r.wt().join("large"), &large).unwrap();
    let mut shown = r.work("agent.diff").await;
    for change in 0..3 {
        match change {
            0 => write(r.wt(), &format!("f{:04}", review::MAX_FILES + 4), "y\n"),
            1 => write(
                r.wt(),
                "a-long",
                &("line\n".repeat(review::MAX_LINES * 2 - 1) + "Line\n"),
            ),
            _ => {
                *large.last_mut().unwrap() = b'y';
                std::fs::write(r.wt().join("large"), &large).unwrap();
            }
        }
        let err = r.expecting("agent.discard", &shown).await.unwrap_err();
        assert_changed(&err, "nothing was deleted", &format!("change {change}"));
        let now = r.work("agent.diff").await;
        assert_ne!(now, shown);
        shown = now;
    }
}

#[tokio::test]
async fn a_closed_session_goes_only_with_what_was_shown_of_it() {
    let r = Review::new().await;
    Review::commit(r.wt(), "a.txt", "a\n");
    r.service.forget_agent(&r.agent.agent).await.unwrap();
    let row = || async {
        let list = r
            .registry
            .call("agent.closed.list", json!({}))
            .await
            .unwrap();
        list["sessions"][0].clone()
    };
    // Its worktree is there: `agent.diff` has the value.
    assert_eq!(row().await["work"], Value::Null);
    let shown = r.work("agent.diff").await;
    write(r.wt(), "late.txt", "late\n");
    let err = r.expecting("agent.discard", &shown).await.unwrap_err();
    assert_changed(&err, "nothing was deleted", "closed");
    assert!(!err.message.contains("session"), "{}", err.message);

    // Without it, the branch is what is left.
    let shown = r.work("agent.diff").await;
    std::fs::remove_dir_all(r.wt()).unwrap();
    let err = r.expecting("agent.discard", &shown).await.unwrap_err();
    assert_changed(&err, "nothing was deleted", "its worktree went");
    let shown = row().await["work"].as_str().unwrap().to_owned();
    let tip = run_git(r.repo(), &["rev-parse", "lock-footer"]);
    let tree = run_git(r.repo(), &["rev-parse", "lock-footer^{tree}"]);
    let later = run_git(r.repo(), &["commit-tree", "-p", &tip, "-m", "late", &tree]);
    let branch = "refs/heads/lock-footer";
    run_git(r.repo(), &["update-ref", branch, &later]);
    let err = r.expecting("agent.discard", &shown).await.unwrap_err();
    assert_changed(&err, "nothing was deleted", "its branch moved");
    assert_eq!(run_git(r.repo(), &["rev-parse", branch]), later);
    let shown = row().await["work"].as_str().unwrap().to_owned();
    r.expecting("agent.discard", &shown).await.unwrap();
    assert_eq!(run_git(r.repo(), &["branch", "--list", "lock-footer"]), "");
}

/// A commit that lands between the last look and the removal keeps its
/// branch.
#[tokio::test]
async fn a_branch_that_moves_during_the_removal_is_kept() {
    let r = Review::new().await;
    Review::commit(r.wt(), "a.txt", "a\n");
    let tree = r.service.tree(&r.agent.agent).unwrap();
    let old = run_git(r.wt(), &["rev-parse", "HEAD"]);
    Review::commit(r.wt(), "b.txt", "b\n");
    let git = isolated_git(r._dir.path());
    let err = worktree::remove_at(&git, &tree, Some(&old)).unwrap_err();
    assert_changed(&err, "the branch is kept", "moved");
    assert!(run_git(r.repo(), &["log", "--oneline", "lock-footer"]).contains("b.txt"));
    let now = run_git(r.repo(), &["rev-parse", "lock-footer"]);
    run_git(r.repo(), &["config", "branch.lock-footer.remote", "x"]);
    worktree::remove_at(&git, &tree, Some(&now)).unwrap();
    assert_eq!(run_git(r.repo(), &["branch", "--list", "lock-footer"]), "");
    assert!(!run_git(r.repo(), &["config", "--list", "--local"]).contains("lock-footer"));
}

#[tokio::test]
async fn nothing_reaches_the_agent_while_it_is_discarded() {
    let r = Review::new().await;
    let shown = r.work("agent.diff").await;
    let (service, id) = (r.service.clone(), r.agent.agent.clone());
    let refused = Arc::new(Mutex::new(None));
    let seen = refused.clone();
    *r.host.during.lock().unwrap() = Some(Box::new(move || {
        // It is refused before it first waits.
        let mut prompt = Box::pin(service.prompt(&id, "more".into()));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        if let std::task::Poll::Ready(done) = prompt.as_mut().poll(&mut cx) {
            *seen.lock().unwrap() = Some(done.unwrap_err());
        }
    }));
    r.expecting("agent.discard", &shown).await.unwrap();
    let err = refused.lock().unwrap().take().expect("a refusal");
    assert!(err.message.contains("discarded"), "{}", err.message);
}

#[tokio::test]
async fn a_merge_takes_only_what_was_shown() {
    let r = Review::new().await;
    Review::commit(r.wt(), "a.txt", "a\n");
    let shown = r.work("agent.diff").await;
    Review::commit(r.wt(), "b.txt", "b\n");
    let main = run_git(r.repo(), &["rev-parse", "main"]);
    let err = r.expecting("agent.merge", &shown).await.unwrap_err();
    assert_changed(&err, "nothing was merged", "a commit");
    assert_eq!(run_git(r.repo(), &["rev-parse", "main"]), main);
    assert_eq!(r.part()["awaitingReview"], true);

    // Into another branch than the one it was shown against.
    let shown = r.work("agent.diffStat").await;
    run_git(r.repo(), &["checkout", "-q", "-b", "elsewhere"]);
    let err = r.expecting("agent.merge", &shown).await.unwrap_err();
    assert_changed(&err, "nothing was merged", "another checkout");
    run_git(r.repo(), &["checkout", "-q", "main"]);

    r.expecting("agent.merge", &shown).await.unwrap();
    assert!(r.repo().join("b.txt").exists());
}

#[tokio::test]
async fn a_merge_is_of_the_commit_given() {
    let r = Review::new().await;
    Review::commit(r.wt(), "a.txt", "a\n");
    let shown = run_git(r.wt(), &["rev-parse", "HEAD"]);
    Review::commit(r.wt(), "b.txt", "b\n");
    let tree = r.service.tree(&r.agent.agent).unwrap();
    let git = isolated_git(r._dir.path());
    review::merge(&git, &tree, Some(shown.clone())).unwrap();
    assert_eq!(run_git(r.repo(), &["rev-parse", "main"]), shown);
}

#[tokio::test]
async fn work_that_cannot_be_read_has_no_value_and_is_not_discarded_as_shown() {
    let r = with_work().await;
    let shown = r.work("agent.diff").await;
    let git = r._dir.path().join("git-no-index");
    strata_base::test_support::write_executable(
        &git,
        format!(
            "#!/bin/sh\nfor a; do [ \"$a\" = diff-files ] && exit 128; done\nexec {} \"$@\"\n",
            isolated_git(r._dir.path())
        ),
    );
    let git = git.to_str().unwrap();
    let tree = r.service.tree(&r.agent.agent).unwrap();
    let hashes = Hashes::default();
    assert_eq!(work::value(git, &tree, &hashes), None);
    let why = work::check(git, &tree, &hashes, &shown, true).unwrap_err();
    assert!(why.contains("cannot tell"), "{why}");
}

/// Reading it leaves the repository as it was, times and all.
#[tokio::test]
async fn reading_the_work_writes_nothing() {
    fn times(dir: &Path, out: &mut Vec<(PathBuf, std::time::SystemTime, u64)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let meta = entry.metadata().unwrap();
            out.push((entry.path(), meta.modified().unwrap(), meta.len()));
            if meta.is_dir() {
                times(&entry.path(), out);
            }
        }
    }
    let r = with_work().await;
    // The index's times are old ones: a refresh would write them.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let readme = std::fs::File::options()
        .append(true)
        .open(r.wt().join("README"))
        .unwrap();
    readme.set_modified(later).unwrap();
    let tree = r.service.tree(&r.agent.agent).unwrap();
    let git = isolated_git(r._f.db.path());
    let all = || {
        let mut out = Vec::new();
        times(r.repo(), &mut out);
        times(r.wt(), &mut out);
        out.sort();
        out
    };
    let before = all();
    let hashes = Hashes::default();
    let first = work::read_work(&git, &tree, &hashes, true).unwrap();
    let again = work::read_work(&git, &tree, &hashes, false).unwrap();
    assert_eq!(first, again);
    assert_eq!(all(), before);
}

/// A repository in the worktree says what its files are filtered with:
/// that is not run.
#[tokio::test]
async fn a_nested_repository_runs_nothing() {
    let r = with_work().await;
    let nested = r.wt().join("nested");
    let ran = r._dir.path().join("ran");
    let filter = format!("touch '{}'; cat", ran.display());
    run_git(&nested, &["config", "filter.f.clean", &filter]);
    run_git(&nested, &["config", "core.fsmonitor", &filter]);
    write(&nested, ".gitattributes", "* filter=f\n");
    write(&nested, "in.txt", "2\n");
    let tree = r.service.tree(&r.agent.agent).unwrap();
    let git = isolated_git(r._f.db.path());
    work::read_work(&git, &tree, &Hashes::default(), true).unwrap();
    assert!(!ran.exists());
}
