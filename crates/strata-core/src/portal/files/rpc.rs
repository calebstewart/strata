//! What the palette reads the disk with while a file chooser waits, and
//! what is kept of the files chosen (docs/protocol.md):
//!
//! - `portal.files.list {dialog, folder, hidden?, filter?}`: a folder's
//!   entries, folders first, with the dialog's filter applied (files it
//!   does not allow are left out; folders always stay) and only folders
//!   for a `directory` chooser. At most [`MAX_ENTRIES`].
//! - `portal.files.search {dialog, root, query, filter?, limit?}`: matches
//!   for `query` anywhere in the git project at `root` (its tracked files,
//!   then untracked ones git does not ignore, as the agent window's `@`
//!   lists them: [`crate::agents::files`]), read once per dialog and root
//!   and capped at [`MAX_PROJECT_FILES`]. Outside a repository, none.
//! - `portal.files.recent {dialog, root, filter?}`: for opening a file, the
//!   project's recent ones: at most [`MAX_CHOSEN`] chosen through the
//!   chooser before (frecency, kind `file`, the absolute path as key)
//!   whose closest project or worktree is `root`, then at most
//!   [`MAX_CHANGED`] untracked or modified in its git status within
//!   [`CHANGED_WITHIN_MS`], newest first.
//! - `portal.files.stat {dialog, paths}`: whether each path exists, and is
//!   a folder: what a save asks before it may replace a file. The listing
//!   cannot tell: it leaves out what the filter, `hidden` and its cap leave
//!   out. At most [`MAX_STAT`] paths.
//!
//! Each refuses a dialog that is not a waiting file chooser, so these are
//! no general way to list the disk. Names that are not UTF-8, or would not
//! draw as what they are (control, bidi or invisible characters), are left
//! out, as the `@` popup leaves them out.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{json, Value as Json};
use strata_ipc::{codes, RpcError};

use super::mime::{is_image, MimeDb};
use super::{normalize, Method, Request};
use crate::agents::files as project_files;
use crate::agents::messages::text::draws_whole;
use crate::palette;
use crate::palette::rank::{boost, fuzzy};
use crate::portal::dialog::Dialogs;
use crate::rpc::Registry;
use crate::state::StateHub;
use crate::store::Store;

/// The most entries a folder lists.
pub const MAX_ENTRIES: usize = 5_000;
/// The most files of a project searched.
pub const MAX_PROJECT_FILES: usize = 50_000;
/// The most search hits, and the default.
const MAX_HITS: usize = 50;
const DEFAULT_HITS: usize = 20;
/// Recent files chosen through the chooser, at most.
pub const MAX_CHOSEN: usize = 5;
/// Recently changed files from git, at most.
pub const MAX_CHANGED: usize = 3;
/// How recently a file must have changed to be listed as changed.
pub const CHANGED_WITHIN_MS: i64 = 24 * 3_600_000;
/// How long `git status` may take.
const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
/// The most paths one `portal.files.stat` looks at.
pub const MAX_STAT: usize = 100;
/// The frecency kind chosen files are kept under.
pub const FRECENCY_KIND: &str = "file";

struct Pending {
    request: Arc<Request>,
    /// Each searched root's files, relative to it: read once per dialog.
    projects: HashMap<PathBuf, Arc<Vec<String>>>,
}

/// The file choosers waiting, and what they need.
pub struct Files {
    pub dialogs: Arc<Dialogs>,
    hub: Arc<StateHub>,
    store: Store,
    git: String,
    data_dirs: Vec<PathBuf>,
    types: OnceLock<MimeDb>,
    pending: Mutex<HashMap<u64, Pending>>,
}

fn millis(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

/// A name as listed: UTF-8 that draws as what it is.
fn listable(name: &std::ffi::OsStr) -> Option<String> {
    let name = name.to_str()?;
    (draws_whole(name) && !name.contains(['\n', '\t'])).then(|| name.to_owned())
}

impl Files {
    pub fn new(
        dialogs: Arc<Dialogs>,
        hub: Arc<StateHub>,
        store: Store,
        git: String,
        data_dirs: Vec<PathBuf>,
    ) -> Arc<Self> {
        Arc::new(Self {
            dialogs,
            hub,
            store,
            git,
            data_dirs,
            types: OnceLock::new(),
            pending: Mutex::new(HashMap::new()),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Pending>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `$HOME`, for the shell's `~`.
    pub fn home(&self) -> String {
        std::env::var("HOME").unwrap_or_default()
    }

    /// shared-mime-info, read the first time a filter needs it.
    fn types(&self) -> &MimeDb {
        self.types.get_or_init(|| MimeDb::load(&self.data_dirs))
    }

    /// Dialog `id` is listed: its methods work until [`Self::end`].
    pub fn begin(&self, id: u64, request: Arc<Request>) {
        self.lock().insert(
            id,
            Pending {
                request,
                projects: HashMap::new(),
            },
        );
    }

    pub fn end(&self, id: u64) {
        self.lock().remove(&id);
    }

    fn request(&self, id: u64) -> Result<Arc<Request>, RpcError> {
        self.lock()
            .get(&id)
            .map(|p| p.request.clone())
            .ok_or_else(|| RpcError::new(codes::NOT_FOUND, format!("no file chooser {id}")))
    }

    /// The files chosen or saved: recent from now on.
    pub fn chosen(&self, paths: &[PathBuf]) {
        let conn = self.store.conn();
        let at = palette::now();
        for p in paths {
            if let Some(key) = p.to_str() {
                if let Err(err) = palette::record(&conn, FRECENCY_KIND, key, at) {
                    tracing::warn!("portal: cannot keep {key} as recent: {err}");
                }
            }
        }
    }

    /// Whether a file called `name` passes the dialog's filter `index`.
    fn allows(&self, request: &Request, index: Option<usize>, name: &str) -> bool {
        request
            .filter(index)
            .is_none_or(|f| f.allows(name, self.types()))
    }

    // --- portal.files.list -------------------------------------------------

    fn list(&self, p: ListParams) -> Result<Json, RpcError> {
        let request = self.request(p.dialog)?;
        let folder = absolute(&p.folder, &self.home())?;
        let read = std::fs::read_dir(&folder)
            .map_err(|e| RpcError::internal(format!("cannot read {}: {e}", folder.display())))?;
        let mut entries: Vec<(bool, String, Json)> = Vec::new();
        let mut truncated = false;
        for entry in read.flatten() {
            let Some(name) = listable(&entry.file_name()) else {
                continue;
            };
            if !p.hidden && name.starts_with('.') {
                continue;
            }
            // Followed: a link to a folder is a folder. A broken link is
            // nothing that can be opened.
            let Ok(meta) = std::fs::metadata(entry.path()) else {
                continue;
            };
            let dir = meta.is_dir();
            if !dir && (request.directory || !self.allows(&request, p.filter, &name)) {
                continue;
            }
            if entries.len() == MAX_ENTRIES {
                truncated = true;
                break;
            }
            entries.push((
                dir,
                name.to_lowercase(),
                json!({
                    "name": name,
                    "dir": dir,
                    "size": if dir { Json::Null } else { json!(meta.len()) },
                    "modified": millis(meta.modified()),
                    "image": !dir && is_image(&name),
                }),
            ));
        }
        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        Ok(json!({
            "folder": folder,
            "entries": entries.into_iter().map(|(_, _, e)| e).collect::<Vec<_>>(),
            "truncated": truncated,
        }))
    }

    // --- portal.files.stat -----------------------------------------------

    fn stat(&self, p: StatParams) -> Result<Json, RpcError> {
        self.request(p.dialog)?;
        if p.paths.len() > MAX_STAT {
            return Err(RpcError::invalid_params(format!(
                "at most {MAX_STAT} paths"
            )));
        }
        let home = self.home();
        let stats = p
            .paths
            .iter()
            .map(|text| {
                let path = absolute(text, &home)?;
                // Followed, as a save would follow it; a broken link is
                // something there all the same.
                let meta = std::fs::metadata(&path);
                let exists = meta.is_ok() || std::fs::symlink_metadata(&path).is_ok();
                Ok(json!({
                    "path": text,
                    "exists": exists,
                    "dir": meta.as_ref().is_ok_and(|m| m.is_dir()),
                    "size": meta.as_ref().ok().filter(|m| m.is_file()).map(|m| m.len()),
                }))
            })
            .collect::<Result<Vec<_>, RpcError>>()?;
        Ok(json!({ "stats": stats }))
    }

    // --- portal.files.search ---------------------------------------------

    /// `root`'s files, read once per dialog (git, off the runtime).
    async fn project(&self, id: u64, root: &Path) -> Result<Arc<Vec<String>>, RpcError> {
        if let Some(files) = self
            .lock()
            .get(&id)
            .and_then(|p| p.projects.get(root).cloned())
        {
            return Ok(files);
        }
        let git = self.git.clone();
        let dir = root.to_owned();
        let limits = project_files::Limits {
            files: MAX_PROJECT_FILES,
            bytes: 16 << 20,
            ..project_files::Limits::default()
        };
        let listed = tokio::task::spawn_blocking(move || project_files::list(&git, &dir, limits))
            .await
            .map_err(|e| RpcError::internal(format!("listing failed: {e}")))?;
        // Not a repository (or git failed): nothing to search, remembered
        // so it is not asked again for every key.
        let files = Arc::new(listed.map(|f| f.files).unwrap_or_default());
        if let Some(p) = self.lock().get_mut(&id) {
            p.projects.insert(root.to_owned(), files.clone());
        }
        Ok(files)
    }

    async fn search(&self, p: SearchParams) -> Result<Json, RpcError> {
        let request = self.request(p.dialog)?;
        let root = absolute(&p.root, &self.home())?;
        let query = p.query.trim();
        if query.is_empty() {
            return Ok(json!({ "hits": [] }));
        }
        let files = self.project(p.dialog, &root).await?;
        // A folder chooser searches the folders the files are in.
        let candidates: Vec<String> = if request.directory {
            let mut dirs: HashSet<String> = HashSet::new();
            for f in files.iter() {
                let mut at = f.as_str();
                while let Some((parent, _)) = at.rsplit_once('/') {
                    if !dirs.insert(parent.to_owned()) {
                        break;
                    }
                    at = parent;
                }
            }
            let mut dirs: Vec<String> = dirs.into_iter().collect();
            dirs.sort();
            dirs
        } else {
            files
                .iter()
                .filter(|f| {
                    let name = f.rsplit('/').next().unwrap_or(f);
                    self.allows(&request, p.filter, name)
                })
                .cloned()
                .collect()
        };
        let frecency = palette::scores(&self.store.conn(), palette::now()).unwrap_or_default();
        let mut hits: Vec<(f64, Json)> = candidates
            .iter()
            .filter_map(|rel| {
                let (folder, name) = rel.rsplit_once('/').unwrap_or(("", rel));
                let (score, positions) = match fuzzy(query, name) {
                    Some(hit) => hit,
                    None => (fuzzy(query, rel)?.0 * 0.5, Vec::new()),
                };
                let path = root.join(rel);
                let key = (
                    FRECENCY_KIND.to_owned(),
                    path.to_string_lossy().into_owned(),
                );
                let used = frecency.get(&key).copied().unwrap_or(0.0);
                Some((
                    score + boost(used),
                    json!({
                        "path": path,
                        "name": name,
                        "folder": folder,
                        "dir": request.directory,
                        "positions": positions,
                        "image": !request.directory && is_image(name),
                    }),
                ))
            })
            .collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        hits.truncate(p.limit.unwrap_or(DEFAULT_HITS).clamp(1, MAX_HITS));
        Ok(json!({ "hits": hits.into_iter().map(|(_, h)| h).collect::<Vec<_>>() }))
    }

    // --- portal.files.recent ---------------------------------------------

    /// Every project's and hosted agent's folder, and the places apps set:
    /// a file is recent in the closest one that holds it.
    fn roots(&self) -> Vec<PathBuf> {
        let snapshot = self.hub.snapshot();
        let mut roots = Vec::new();
        if let Some(projects) = snapshot.parts.get("projects").and_then(Json::as_array) {
            roots.extend(
                projects
                    .iter()
                    .filter_map(|p| p["path"].as_str())
                    .map(PathBuf::from),
            );
        }
        if let Some(agents) = snapshot.parts.get("agents").and_then(Json::as_array) {
            roots.extend(
                agents
                    .iter()
                    .filter_map(|a| a["worktree"].as_str())
                    .map(PathBuf::from),
            );
        }
        // The folders apps added to projects' places (Projects1, #554).
        if let Some(places) = snapshot
            .parts
            .get(crate::project::bus::PLACES_PART)
            .and_then(Json::as_array)
        {
            roots.extend(
                places
                    .iter()
                    .filter_map(|p| p["path"].as_str())
                    .map(PathBuf::from),
            );
        }
        roots
    }

    async fn recent(&self, p: RecentParams) -> Result<Json, RpcError> {
        let request = self.request(p.dialog)?;
        let root = absolute(&p.root, &self.home())?;
        if request.method != Method::Open || request.directory {
            return Ok(json!({ "chosen": [], "changed": [] }));
        }
        let mut roots = self.roots();
        roots.push(root.clone());
        let frecency = palette::scores(&self.store.conn(), palette::now()).unwrap_or_default();
        let mut scored: Vec<(f64, PathBuf)> = frecency
            .into_iter()
            .filter(|((kind, _), _)| kind == FRECENCY_KIND)
            .map(|((_, key), score)| (score, PathBuf::from(key)))
            .filter(|(_, path)| closest(&roots, path).is_some_and(|r| *r == root))
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut chosen = Vec::new();
        let mut seen = HashSet::new();
        for (_, path) in scored {
            if chosen.len() == MAX_CHOSEN {
                break;
            }
            if let Some(view) = self.recent_file(&request, p.filter, &root, &path) {
                seen.insert(path);
                chosen.push(view.1);
            }
        }
        let now = millis(Ok(std::time::SystemTime::now()));
        let mut changed: Vec<(i64, Json)> = changed_files(&self.git, &root)
            .await
            .into_iter()
            .filter(|path| !seen.contains(path))
            .filter_map(|path| self.recent_file(&request, p.filter, &root, &path))
            .filter(|(modified, _)| now - modified <= CHANGED_WITHIN_MS)
            .collect();
        changed.sort_by_key(|c| std::cmp::Reverse(c.0));
        changed.truncate(MAX_CHANGED);
        Ok(json!({
            "chosen": chosen,
            "changed": changed.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        }))
    }

    /// A recent file as listed, with when it changed: `None` unless it is
    /// still a file the dialog's filter allows.
    fn recent_file(
        &self,
        request: &Request,
        filter: Option<usize>,
        root: &Path,
        path: &Path,
    ) -> Option<(i64, Json)> {
        let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        let name = listable(path.file_name()?)?;
        if !self.allows(request, filter, &name) {
            return None;
        }
        let rel = path.strip_prefix(root).ok()?;
        let folder = rel.parent().and_then(Path::to_str).unwrap_or("").to_owned();
        let modified = millis(meta.modified());
        Some((
            modified,
            json!({
                "path": path,
                "name": name,
                "folder": folder,
                "size": meta.len(),
                "modified": modified,
                "image": is_image(&name),
            }),
        ))
    }
}

/// The deepest of `roots` that holds `path`.
pub fn closest<'a>(roots: &'a [PathBuf], path: &Path) -> Option<&'a PathBuf> {
    roots
        .iter()
        .filter(|r| path.starts_with(r) && path != r.as_path())
        .max_by_key(|r| r.components().count())
}

/// `text` as an absolute path, `~` as `home`, without `.` and `..`.
fn absolute(text: &str, home: &str) -> Result<PathBuf, RpcError> {
    let expanded = if text == "~" {
        home.to_owned()
    } else if let Some(rest) = text.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else {
        text.to_owned()
    };
    normalize(Path::new(&expanded))
        .ok_or_else(|| RpcError::invalid_params(format!("{text:?} is not an absolute path")))
}

/// `git status`'s untracked and modified files under `root`, absolute.
/// Untracked folders are left out (git lists them whole), and so is
/// everything when it takes longer than [`STATUS_TIMEOUT`] or `root` is no
/// repository.
/// Porcelain paths are relative to the repository's top level, whatever
/// the directory git runs in, and `root` may be a folder inside it (a
/// project in a monorepo, the app's folder): `-- .` keeps those under
/// `root`, and its prefix in the repository (`--show-prefix`) comes off
/// each before it is joined to `root`. Not joined to `--show-toplevel`,
/// which git resolves through symlinks while `root` may not be.
async fn changed_files(git: &str, root: &Path) -> Vec<PathBuf> {
    let run = |args: &'static [&'static str]| {
        let mut cmd = tokio::process::Command::from(crate::agents::worktree::command(git, root));
        cmd.args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        async move {
            match tokio::time::timeout(STATUS_TIMEOUT, cmd.output()).await {
                Ok(Ok(out)) if out.status.success() => Some(out.stdout),
                _ => None,
            }
        }
    };
    let Some(prefix) = run(&["rev-parse", "--show-prefix"]).await else {
        return Vec::new();
    };
    let Some(prefix) = std::str::from_utf8(&prefix)
        .ok()
        .map(|t| t.trim_end_matches('\n').to_owned())
    else {
        return Vec::new();
    };
    let Some(out) = run(&[
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=normal",
        "--",
        ".",
    ])
    .await
    else {
        return Vec::new();
    };
    status_paths(&out)
        .into_iter()
        .filter_map(|rel| rel.strip_prefix(prefix.as_str()).map(|r| root.join(r)))
        .collect()
}

/// The paths in `git status --porcelain=v1 -z` output that may be files:
/// a rename's new name (its old one follows and is skipped), no deleted
/// files and no untracked folders.
pub fn status_paths(out: &[u8]) -> Vec<String> {
    let mut paths = Vec::new();
    let mut records = out.split(|&b| b == 0);
    while let Some(rec) = records.next() {
        if rec.len() < 4 {
            continue;
        }
        let (code, path) = (&rec[..2], &rec[3..]);
        if code.contains(&b'R') || code.contains(&b'C') {
            records.next();
        }
        if code.contains(&b'D') || path.ends_with(b"/") {
            continue;
        }
        if let Ok(p) = std::str::from_utf8(path) {
            if draws_whole(p) {
                paths.push(p.to_owned());
            }
        }
    }
    paths
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatParams {
    dialog: u64,
    paths: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListParams {
    dialog: u64,
    folder: String,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    filter: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchParams {
    dialog: u64,
    root: String,
    query: String,
    #[serde(default)]
    filter: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecentParams {
    dialog: u64,
    root: String,
    #[serde(default)]
    filter: Option<usize>,
}

pub fn register(registry: &mut Registry, files: Arc<Files>) {
    let f = files.clone();
    registry.register("portal.files.list", move |p: ListParams| {
        let f = f.clone();
        async move {
            tokio::task::spawn_blocking(move || f.list(p))
                .await
                .map_err(|e| RpcError::internal(format!("listing failed: {e}")))?
        }
    });
    let f = files.clone();
    registry.register("portal.files.search", move |p: SearchParams| {
        let f = f.clone();
        async move { f.search(p).await }
    });
    let f = files.clone();
    registry.register("portal.files.recent", move |p: RecentParams| {
        let f = f.clone();
        async move { f.recent(p).await }
    });
    registry.register("portal.files.stat", move |p: StatParams| {
        let f = files.clone();
        async move {
            tokio::task::spawn_blocking(move || f.stat(p))
                .await
                .map_err(|e| RpcError::internal(format!("stat failed: {e}")))?
        }
    });
}
