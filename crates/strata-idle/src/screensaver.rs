//! `org.freedesktop.ScreenSaver`'s holders: each `Inhibit` becomes a logind
//! `idle` block inhibitor held for the caller (`who` its app, `why` its
//! reason), so `systemd-inhibit --list` and the keep-awake tile name it, and
//! the chain honours it through `BlockInhibited` like any other.
//!
//! - **Bounded** like other untrusted input: [`PER_CALLER`] per connection,
//!   [`IN_ALL`] in all; past either the call fails with `LimitsExceeded`.
//! - **Released** on `UnInhibit` with the caller's own cookie, or when the
//!   caller leaves the bus.
//! - **Locked**, the inhibitors are let go and taken again on unlock, as
//!   strata-core does for the portal's idle holders: a video behind the
//!   lock does not keep the panels lit or the machine up.
//! - **Kept across a restart:** each fd is also in systemd's store as
//!   `ss-<cookie>`, with what it stands for in
//!   `$XDG_RUNTIME_DIR/strata/screensaver.json`; a restarted daemon keeps
//!   one only while its caller is still on the bus.
//!
//! This module never touches a bus: [`crate::dbus`] does.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::logind::Inhibitor;

/// Inhibitors one connection may hold.
pub const PER_CALLER: usize = 8;
/// Inhibitors held for all callers together.
pub const IN_ALL: usize = 64;
/// The longest reason kept, in characters.
pub const MAX_REASON: usize = 256;
/// The longest app name kept, in characters.
pub const MAX_APP: usize = 128;
/// For a caller with no app id and no name.
pub const UNKNOWN: &str = "An app";

#[derive(Debug, PartialEq, Eq)]
pub enum InhibitError {
    Limit(String),
    Refused(String),
}

/// Where inhibitor fds are kept across a restart (systemd's store; nothing
/// in tests).
pub trait Store: Send + Sync {
    fn store(&self, name: &str, fd: BorrowedFd<'_>);
    fn remove(&self, name: &str);
}

pub struct NoStore;

impl Store for NoStore {
    fn store(&self, _: &str, _: BorrowedFd<'_>) {}
    fn remove(&self, _: &str) {}
}

/// systemd's store, through `$NOTIFY_SOCKET`.
pub struct Systemd(pub std::ffi::OsString);

impl Store for Systemd {
    fn store(&self, name: &str, fd: BorrowedFd<'_>) {
        if let Err(err) = strata_ipc::fdstore::store(&self.0, name, fd) {
            tracing::warn!("fdstore: cannot store {name}: {err}; a restart will let it go");
        }
    }

    fn remove(&self, name: &str) {
        if let Err(err) = strata_ipc::fdstore::remove(&self.0, name) {
            tracing::warn!("fdstore: cannot remove {name}: {err}");
        }
    }
}

struct Holder {
    cookie: u32,
    /// The caller's unique name.
    owner: String,
    who: String,
    why: String,
    /// None while locked (or if logind refused it on an unlock).
    fd: Option<OwnedFd>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub holders: Vec<SavedHolder>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedHolder {
    pub cookie: u32,
    pub owner: String,
    pub who: String,
    pub why: String,
}

#[derive(Default)]
struct Inner {
    holders: Vec<Holder>,
    locked: bool,
    counter: u64,
}

pub struct Holders {
    inner: Mutex<Inner>,
    inhibitor: Box<dyn Inhibitor>,
    store: Box<dyn Store>,
    keep: Option<PathBuf>,
}

fn fd_name(cookie: u32) -> String {
    format!("ss-{cookie}")
}

impl Holders {
    pub fn new(
        inhibitor: Box<dyn Inhibitor>,
        store: Box<dyn Store>,
        keep: Option<PathBuf>,
    ) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            inhibitor,
            store,
            keep,
        }
    }

    /// A new holder for `owner`; its cookie.
    pub async fn inhibit(&self, owner: &str, who: &str, why: &str) -> Result<u32, InhibitError> {
        let mut inner = self.inner.lock().await;
        if inner.holders.len() >= IN_ALL {
            return Err(InhibitError::Limit(format!(
                "at most {IN_ALL} screensaver inhibitors in all"
            )));
        }
        if inner.holders.iter().filter(|h| h.owner == owner).count() >= PER_CALLER {
            return Err(InhibitError::Limit(format!(
                "at most {PER_CALLER} screensaver inhibitors per caller"
            )));
        }
        let fd = if inner.locked {
            None
        } else {
            Some(
                self.inhibitor
                    .take(who, why)
                    .await
                    .map_err(InhibitError::Refused)?,
            )
        };
        let cookie = new_cookie(&mut inner);
        if let Some(fd) = &fd {
            self.store.store(&fd_name(cookie), fd.as_fd());
        }
        tracing::info!("screensaver: {who} holds idle off ({why}), cookie {cookie}");
        inner.holders.push(Holder {
            cookie,
            owner: owner.to_owned(),
            who: who.to_owned(),
            why: why.to_owned(),
            fd,
        });
        self.save(&inner);
        Ok(cookie)
    }

    /// `UnInhibit`: only the owner's own cookie does anything.
    pub async fn uninhibit(&self, owner: &str, cookie: u32) {
        let mut inner = self.inner.lock().await;
        let before = inner.holders.len();
        inner
            .holders
            .retain(|h| !(h.cookie == cookie && h.owner == owner));
        if inner.holders.len() != before {
            self.store.remove(&fd_name(cookie));
            tracing::info!("screensaver: cookie {cookie} let go");
            self.save(&inner);
        }
    }

    /// `owner` left the bus: its holders go.
    pub async fn left(&self, owner: &str) {
        let mut inner = self.inner.lock().await;
        let (gone, kept): (Vec<Holder>, Vec<Holder>) = std::mem::take(&mut inner.holders)
            .into_iter()
            .partition(|h| h.owner == owner);
        inner.holders = kept;
        if gone.is_empty() {
            return;
        }
        for h in &gone {
            self.store.remove(&fd_name(h.cookie));
        }
        tracing::info!(
            "screensaver: {owner} left; {} inhibitor(s) let go",
            gone.len()
        );
        self.save(&inner);
    }

    /// The session's lock state: locked, every inhibitor is let go; unlocked,
    /// each one missing is taken (again), so calling it with the same state
    /// also takes back holders recovered without an fd, and ones logind
    /// refused on the last unlock.
    pub async fn set_locked(&self, locked: bool) {
        let mut inner = self.inner.lock().await;
        inner.locked = locked;
        let Inner { holders, .. } = &mut *inner;
        for h in holders.iter_mut() {
            if locked {
                if h.fd.take().is_some() {
                    self.store.remove(&fd_name(h.cookie));
                }
            } else if h.fd.is_none() {
                match self.inhibitor.take(&h.who, &h.why).await {
                    Ok(fd) => {
                        self.store.store(&fd_name(h.cookie), fd.as_fd());
                        h.fd = Some(fd);
                    }
                    Err(err) => tracing::warn!(
                        "screensaver: cannot take {}'s inhibitor again: {err}",
                        h.who
                    ),
                }
            }
        }
    }

    /// After a restart: the holders `saved` stands for, with the fds systemd
    /// passed back (`passed`, by name). One is kept only if `alive` says its
    /// caller is still on the bus; every passed fd nothing keeps is let go.
    /// One without an fd was let go behind the lock before the restart: it
    /// is kept without one, and the next unlock takes it again (as
    /// `set_locked` does, which comes after this; unlocked now, it does
    /// that at once).
    pub async fn recover(
        &self,
        saved: Saved,
        mut passed: HashMap<String, Vec<OwnedFd>>,
        alive: impl Fn(&str) -> bool,
    ) -> Vec<String> {
        let mut inner = self.inner.lock().await;
        let mut owners = Vec::new();
        for s in saved.holders {
            let fd = passed.remove(&fd_name(s.cookie)).and_then(|mut v| v.pop());
            if !alive(&s.owner) || inner.holders.len() >= IN_ALL {
                self.store.remove(&fd_name(s.cookie));
                continue;
            }
            tracing::info!("screensaver: kept {}'s inhibitor across a restart", s.who);
            if !owners.contains(&s.owner) {
                owners.push(s.owner.clone());
            }
            inner.holders.push(Holder {
                cookie: s.cookie,
                owner: s.owner,
                who: s.who,
                why: s.why,
                fd,
            });
        }
        for name in passed.keys() {
            if name.starts_with("ss-") {
                self.store.remove(name);
            }
        }
        self.save(&inner);
        owners
    }

    #[cfg(test)]
    pub async fn count(&self) -> usize {
        self.inner.lock().await.holders.len()
    }

    /// How many hold an fd now.
    #[cfg(test)]
    pub async fn held(&self) -> usize {
        let inner = self.inner.lock().await;
        inner.holders.iter().filter(|h| h.fd.is_some()).count()
    }

    fn save(&self, inner: &Inner) {
        let Some(path) = &self.keep else { return };
        let saved = Saved {
            holders: inner
                .holders
                .iter()
                .map(|h| SavedHolder {
                    cookie: h.cookie,
                    owner: h.owner.clone(),
                    who: h.who.clone(),
                    why: h.why.clone(),
                })
                .collect(),
        };
        if let Err(err) = save(path, &saved) {
            tracing::warn!(
                "screensaver: cannot write {}: {err}; a restart will let the holders go",
                path.display()
            );
        }
    }
}

/// A random cookie, never 0 and never one in use.
fn new_cookie(inner: &mut Inner) -> u32 {
    loop {
        inner.counter += 1;
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(inner.counter);
        let cookie = h.finish() as u32;
        if cookie != 0 && !inner.holders.iter().any(|x| x.cookie == cookie) {
            return cookie;
        }
    }
}

/// `who` for a caller: the app id of its systemd scope, else the name it
/// gave, else [`UNKNOWN`].
pub fn who(scope_app: Option<String>, app_name: &str) -> String {
    if let Some(id) = scope_app.filter(|s| !s.is_empty()) {
        return id;
    }
    let name: String = app_name.trim().chars().take(MAX_APP).collect();
    if name.is_empty() {
        UNKNOWN.to_owned()
    } else {
        name
    }
}

/// `why`: the reason, cut to [`MAX_REASON`].
pub fn why(reason: &str) -> String {
    reason.trim().chars().take(MAX_REASON).collect()
}

/// The app id in a systemd unit named by the desktop convention,
/// `app[-<launcher>]-<id>-<random>.scope` or
/// `app[-<launcher>]-<id>@<random>.service`, from a `/proc/<pid>/cgroup`.
/// (Looser than strata-core's `extapp::portal_unit_id`, which reads units as
/// xdg-desktop-portal does; the id only labels an inhibitor here. Palette
/// launches are `app-strata-<id>-<random>.scope`.)
pub fn scope_app_id(cgroup: &str) -> Option<String> {
    let path = cgroup.lines().rev().find_map(|l| l.strip_prefix("0::"))?;
    let unit = path.trim().rsplit('/').next()?;
    let parts: Vec<&str> = if let Some(base) = unit.strip_suffix(".scope") {
        let parts: Vec<&str> = base.split('-').collect();
        if parts.len() < 3 {
            return None;
        }
        parts[..parts.len() - 1].to_vec()
    } else {
        let base = unit.strip_suffix(".service")?;
        let base = base.split_once('@').map_or(base, |(b, _)| b);
        base.split('-').collect()
    };
    if parts.first() != Some(&"app") || parts.len() < 2 {
        return None;
    }
    let id = unescape(parts.last()?)?;
    (!id.is_empty() && id != "app").then_some(id)
}

fn unescape(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'x') {
            let hex = s.get(i + 2..i + 4)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `$XDG_RUNTIME_DIR/strata/screensaver.json`.
pub fn keep_path() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty())?;
    Some(
        PathBuf::from(runtime)
            .join("strata")
            .join("screensaver.json"),
    )
}

pub fn load(path: &Path) -> Saved {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
            tracing::warn!(
                "cannot parse {}: {err}; starting without it",
                path.display()
            );
            Saved::default()
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Saved::default(),
        Err(err) => {
            tracing::warn!("cannot read {}: {err}", path.display());
            Saved::default()
        }
    }
}

/// Writes `saved` in one step (a temporary file renamed over the old one),
/// 0600 in a 0700 directory.
fn save(path: &Path, saved: &Saved) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    let bytes = serde_json::to_vec(saved).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&bytes)?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex as StdMutex};

    #[derive(Clone, Default)]
    struct Fake {
        taken: Arc<StdMutex<Vec<(String, String)>>>,
        refuse: Arc<StdMutex<bool>>,
    }

    impl Inhibitor for Fake {
        fn take<'a>(
            &'a self,
            who: &'a str,
            why: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<OwnedFd, String>> + Send + 'a>> {
            Box::pin(async move {
                if *self.refuse.lock().unwrap() {
                    return Err("refused".into());
                }
                self.taken.lock().unwrap().push((who.into(), why.into()));
                Ok(std::fs::File::open("/dev/null").unwrap().into())
            })
        }
    }

    #[derive(Clone, Default)]
    struct Kept(Arc<StdMutex<Vec<String>>>);

    impl Store for Kept {
        fn store(&self, name: &str, _: BorrowedFd<'_>) {
            self.0.lock().unwrap().push(format!("+{name}"));
        }
        fn remove(&self, name: &str) {
            self.0.lock().unwrap().push(format!("-{name}"));
        }
    }

    fn holders(fake: &Fake) -> Holders {
        Holders::new(Box::new(fake.clone()), Box::new(NoStore), None)
    }

    #[tokio::test]
    async fn inhibit_takes_an_inhibitor_and_uninhibit_lets_it_go() {
        let fake = Fake::default();
        let h = holders(&fake);
        let cookie = h
            .inhibit(":1.5", "chromium", "Playing video")
            .await
            .unwrap();
        assert_ne!(cookie, 0);
        assert_eq!(
            fake.taken.lock().unwrap()[0],
            ("chromium".into(), "Playing video".into())
        );
        // Someone else's cookie does nothing.
        h.uninhibit(":1.6", cookie).await;
        assert_eq!(h.count().await, 1);
        h.uninhibit(":1.5", cookie).await;
        assert_eq!(h.count().await, 0);
    }

    #[tokio::test]
    async fn cookies_are_unique() {
        let fake = Fake::default();
        let h = holders(&fake);
        let mut seen = std::collections::HashSet::new();
        for i in 0..IN_ALL {
            let owner = format!(":1.{}", i / PER_CALLER);
            assert!(seen.insert(h.inhibit(&owner, "a", "b").await.unwrap()));
        }
    }

    #[tokio::test]
    async fn bounded_per_caller_and_in_all() {
        let fake = Fake::default();
        let h = holders(&fake);
        for _ in 0..PER_CALLER {
            h.inhibit(":1.1", "a", "").await.unwrap();
        }
        assert!(matches!(
            h.inhibit(":1.1", "a", "").await,
            Err(InhibitError::Limit(_))
        ));
        for i in 0..(IN_ALL / PER_CALLER - 1) {
            for _ in 0..PER_CALLER {
                h.inhibit(&format!(":2.{i}"), "a", "").await.unwrap();
            }
        }
        assert!(matches!(
            h.inhibit(":3.1", "a", "").await,
            Err(InhibitError::Limit(_))
        ));
    }

    #[tokio::test]
    async fn a_refusal_keeps_nothing() {
        let fake = Fake::default();
        *fake.refuse.lock().unwrap() = true;
        let h = holders(&fake);
        assert_eq!(
            h.inhibit(":1.1", "a", "").await,
            Err(InhibitError::Refused("refused".into()))
        );
        assert_eq!(h.count().await, 0);
    }

    #[tokio::test]
    async fn a_caller_leaving_lets_its_holders_go() {
        let fake = Fake::default();
        let h = holders(&fake);
        h.inhibit(":1.1", "a", "").await.unwrap();
        h.inhibit(":1.1", "a", "").await.unwrap();
        h.inhibit(":1.2", "b", "").await.unwrap();
        h.left(":1.1").await;
        assert_eq!(h.count().await, 1);
    }

    #[tokio::test]
    async fn locked_the_inhibitors_are_let_go_and_taken_again_on_unlock() {
        let fake = Fake::default();
        let kept = Kept::default();
        let h = Holders::new(Box::new(fake.clone()), Box::new(kept.clone()), None);
        let cookie = h.inhibit(":1.1", "a", "r").await.unwrap();
        h.set_locked(true).await;
        assert_eq!(h.held().await, 0);
        // Asked while locked: kept, held once unlocked.
        h.inhibit(":1.1", "a", "r").await.unwrap();
        assert_eq!(h.held().await, 0);
        h.set_locked(false).await;
        assert_eq!(h.held().await, 2);
        assert_eq!(fake.taken.lock().unwrap().len(), 3);
        let log = kept.0.lock().unwrap();
        assert_eq!(log[0], format!("+ss-{cookie}"));
        assert_eq!(log[1], format!("-ss-{cookie}"));
    }

    #[tokio::test]
    async fn recovery_keeps_only_callers_still_on_the_bus() {
        let dir = std::env::temp_dir().join(format!("strata-idle-ss-{}", std::process::id()));
        let path = dir.join("screensaver.json");
        let fake = Fake::default();
        let h = Holders::new(
            Box::new(fake.clone()),
            Box::new(NoStore),
            Some(path.clone()),
        );
        h.inhibit(":1.1", "a", "r").await.unwrap();
        h.inhibit(":1.2", "b", "r").await.unwrap();
        let saved = load(&path);
        assert_eq!(saved.holders.len(), 2);
        let mut passed: HashMap<String, Vec<OwnedFd>> = HashMap::new();
        for s in &saved.holders {
            passed.insert(
                fd_name(s.cookie),
                vec![std::fs::File::open("/dev/null").unwrap().into()],
            );
        }
        let kept = Kept::default();
        let again = Holders::new(
            Box::new(fake.clone()),
            Box::new(kept.clone()),
            Some(path.clone()),
        );
        let owners = again.recover(saved, passed, |o| o == ":1.1").await;
        assert_eq!(owners, vec![":1.1".to_owned()]);
        assert_eq!(again.count().await, 1);
        assert_eq!(load(&path).holders.len(), 1);
        assert_eq!(kept.0.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Let go behind the lock, then a restart: kept without an fd, and
    /// taken again once unlocked.
    #[tokio::test]
    async fn recovery_keeps_holders_let_go_behind_the_lock() {
        let dir =
            std::env::temp_dir().join(format!("strata-idle-ss-locked-{}", std::process::id()));
        let path = dir.join("screensaver.json");
        let fake = Fake::default();
        let h = Holders::new(
            Box::new(fake.clone()),
            Box::new(NoStore),
            Some(path.clone()),
        );
        h.inhibit(":1.1", "a", "r").await.unwrap();
        h.set_locked(true).await;
        assert_eq!(h.held().await, 0);
        let saved = load(&path);
        assert_eq!(saved.holders.len(), 1);
        let again = Holders::new(
            Box::new(fake.clone()),
            Box::new(NoStore),
            Some(path.clone()),
        );
        again.recover(saved, HashMap::new(), |_| true).await;
        assert_eq!(again.count().await, 1);
        again.set_locked(true).await;
        assert_eq!(again.held().await, 0);
        again.set_locked(false).await;
        assert_eq!(again.held().await, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Recovered while unlocked: taken at once, with the state unchanged.
    #[tokio::test]
    async fn recovered_without_an_fd_while_unlocked_is_taken_at_once() {
        let fake = Fake::default();
        let h = Holders::new(Box::new(fake.clone()), Box::new(NoStore), None);
        let saved = Saved {
            holders: vec![SavedHolder {
                cookie: 7,
                owner: ":1.1".into(),
                who: "a".into(),
                why: "r".into(),
            }],
        };
        h.recover(saved, HashMap::new(), |_| true).await;
        assert_eq!(h.held().await, 0);
        h.set_locked(false).await;
        assert_eq!(h.held().await, 1);
    }

    #[test]
    fn named_by_scope_then_by_the_name_given() {
        let cgroup = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-strata-chromium\\x2dbrowser-ab12.scope\n";
        let id = scope_app_id(cgroup);
        assert_eq!(id.as_deref(), Some("chromium-browser"));
        assert_eq!(who(id, "Chromium"), "chromium-browser");
        assert_eq!(who(None, "  Chromium "), "Chromium");
        assert_eq!(who(None, ""), UNKNOWN);
        assert_eq!(
            scope_app_id("0::/user.slice/user@1000.service/app.slice/strata-core.service"),
            None
        );
        assert_eq!(who(None, &"x".repeat(500)).len(), MAX_APP);
        assert_eq!(why(&"y".repeat(500)).len(), MAX_REASON);
    }
}
