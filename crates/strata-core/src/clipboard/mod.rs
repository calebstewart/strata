//! Clipboard history (#242): the clips copied since the screen was last
//! unlocked, for the palette's `Mod+V` mode.
//!
//! Kept in memory only: text and file lists in this process, an image's
//! bytes in a file on tmpfs (`$XDG_RUNTIME_DIR/strata/clipboard`) so the
//! palette can show it. Nothing about a clip reaches the disk, because not
//! every secret can be recognised (docs/design.md, "Clipboard history").
//! The history is dropped when the screen locks, and nothing is kept while
//! it is locked.
//!
//! The watch: `wl-paste --watch strata-core --clipboard-signal` prints a
//! line for every new selection (the signal drains what wl-paste pipes it,
//! so the copying app never writes into a closed pipe). For each, the
//! offer's types are listed and judged (`offer`), and the clip is read with
//! the bounded `wl-paste` the attachments use. Never kept:
//!
//! - an offer with `x-kde-passwordManagerHint` (password managers),
//! - a Chromium copy whose `chromium/x-source-url` starts with an excluded
//!   source (password-manager extensions: LastPass, Bitwarden, 1Password),
//! - a copy made while the focused window has an excluded class,
//! - a clip over its size cap (skipped whole, never cut short).
//!
//! Methods (docs/protocol.md): `clipboard.list`, `clipboard.copy`,
//! `clipboard.forget`, `clipboard.clear`. No clip is ever put in the state
//! stream.

mod history;
pub mod offer;

use std::future::Future;
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

use crate::agents::attachment::Clipboard;
use crate::config::ClipboardHistoryConfig;
use crate::logind::LockSink;
use crate::rpc::Registry;
use history::{Content, Entry, Fingerprint, History};
use offer::{Kind, Verdict};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The hidden argument that runs strata-core as the watch's signal.
pub const SIGNAL_ARG: &str = "--clipboard-signal";
/// The most of a source URL read.
const SOURCE_URL_LIMIT: u64 = 4096;
/// How long wl-copy may take to take a clip and fork.
const COPY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the signal drains its input before giving up: wl-paste waits
/// for it before it reports the next change.
const SIGNAL_DRAIN: Duration = Duration::from_secs(5);

/// The watch's signal: one line for strata-core, then the clip wl-paste
/// pipes in is read and thrown away. Never returns.
pub fn signal_main() -> ! {
    let mut out = std::io::stdout();
    let _ = out.write_all(b"\n").and_then(|()| out.flush());
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        std::process::exit(0);
    });
    std::thread::sleep(SIGNAL_DRAIN);
    std::process::exit(0);
}

/// Puts a clip back on the clipboard. Behind a trait so tests need no
/// compositor. Errors are said for the user.
pub trait Copier: Send + Sync {
    fn copy<'a>(&'a self, mime: &'a str, data: Vec<u8>) -> BoxFuture<'a, Result<(), String>>;
    /// Empties the clipboard.
    fn clear(&self) -> BoxFuture<'_, Result<(), String>>;
}

/// The focused window's class, when the clipboard changes: `Ok(None)` with
/// no window focused, `Err` when it cannot be told.
pub trait Focus: Send + Sync {
    fn class(&self) -> BoxFuture<'_, Result<Option<String>, String>>;
}

type FocusAnswer = Result<Option<String>, String>;

struct State {
    history: History,
    locked: bool,
    /// The entry that is on the clipboard now, as far as the watch knows.
    current: Option<u64>,
    /// Bumped by a lock and a clear: a clip read before one is not added
    /// after it.
    generation: u64,
}

pub struct ClipboardHistory {
    config: ClipboardHistoryConfig,
    /// Where images are kept (tmpfs, 0700).
    dir: PathBuf,
    reader: Arc<dyn Clipboard>,
    copier: Arc<dyn Copier>,
    focus: Arc<dyn Focus>,
    state: Mutex<State>,
    /// Rings once per change; changes that come while one is read are
    /// taken together.
    changed: tokio::sync::Notify,
    /// The focused window when the latest change was signalled: asked at
    /// once, since a password manager may hide itself right after copying.
    signalled_focus: Mutex<Option<FocusAnswer>>,
    /// Part of every image's file name, different on every start: ids
    /// start again at 1, and the shell's image cache outlives strata-core.
    run_tag: String,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// `$XDG_RUNTIME_DIR/strata/clipboard`.
pub fn default_dir() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())?;
    Some(PathBuf::from(runtime).join("strata").join("clipboard"))
}

/// Makes `dir` (0700) and empties it: images left by an earlier run are
/// from a history that is gone.
fn prepare_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file() {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// Deletes the files of dropped entries.
fn discard(entries: Vec<Entry>) {
    for entry in entries {
        if let Content::Image { path, .. } = entry.content {
            if let Err(err) = std::fs::remove_file(&path) {
                if err.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!("cannot remove {}: {err}", path.display());
                }
            }
        }
    }
}

/// An image's size in pixels, read from its header, when the format is one
/// strata-core decodes.
fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

/// A tag for this run's file names.
fn run_tag() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mixed = (nanos ^ (u64::from(std::process::id()) << 32)).wrapping_mul(0x2545_F491_4F6C_DD1D);
    format!("{:08x}", (mixed >> 32) as u32)
}

/// Writes an image's file, readable by the user alone.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)
}

impl ClipboardHistory {
    /// The history, with images in `dir` (made and emptied here).
    pub fn new(
        config: ClipboardHistoryConfig,
        dir: PathBuf,
        reader: Arc<dyn Clipboard>,
        copier: Arc<dyn Copier>,
        focus: Arc<dyn Focus>,
    ) -> std::io::Result<Arc<Self>> {
        prepare_dir(&dir)?;
        let history = History::new(config.max_entries, config.max_total_bytes);
        Ok(Arc::new(Self {
            config,
            dir,
            reader,
            copier,
            focus,
            state: Mutex::new(State {
                history,
                locked: false,
                current: None,
                generation: 0,
            }),
            changed: tokio::sync::Notify::new(),
            signalled_focus: Mutex::new(None),
            run_tag: run_tag(),
        }))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Something not kept is on the clipboard now.
    fn nothing_current(&self) {
        self.state().current = None;
    }

    /// Follows the clipboard for the daemon's lifetime: runs `wl_paste
    /// --watch` (restarted with a backoff when it exits) and reads every
    /// change. `signal` is the watch's command (strata-core itself, with
    /// `SIGNAL_ARG`).
    pub async fn run(self: Arc<Self>, wl_paste: String, signal: Vec<String>) {
        let this = self.clone();
        tokio::spawn(async move {
            loop {
                this.changed.notified().await;
                let focus = this
                    .signalled_focus
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
                match focus {
                    Some(focus) => this.on_change_with(focus).await,
                    None => this.on_change().await,
                }
            }
        });
        let mut backoff = Duration::from_secs(1);
        loop {
            let started = tokio::time::Instant::now();
            if let Err(err) = self.watch(&wl_paste, &signal).await {
                tracing::warn!("clipboard watch: {err}");
            }
            if started.elapsed() > Duration::from_secs(60) {
                backoff = Duration::from_secs(1);
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(60));
        }
    }

    /// One run of `wl-paste --watch`, until it exits.
    async fn watch(&self, wl_paste: &str, signal: &[String]) -> Result<(), String> {
        let mut cmd = tokio::process::Command::new(wl_paste);
        cmd.arg("--watch")
            .args(signal)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        session_env(&mut cmd);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("cannot run {wl_paste}: {e}"))?;
        let stdout = child.stdout.take().ok_or("no output from wl-paste")?;
        let mut lines = tokio::io::BufReader::new(stdout).lines();
        while let Ok(Some(_)) = lines.next_line().await {
            let focus = self.focus.class().await;
            *self
                .signalled_focus
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(focus);
            self.changed.notify_one();
        }
        let status = child.wait().await.map_err(|e| e.to_string())?;
        Err(format!("wl-paste exited ({status})"))
    }

    /// Runs a blocking read of the clipboard off the async thread.
    async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(&dyn Clipboard) -> std::io::Result<T> + Send + 'static,
    ) -> std::io::Result<T> {
        let reader = self.reader.clone();
        tokio::task::spawn_blocking(move || f(reader.as_ref()))
            .await
            .map_err(std::io::Error::other)?
    }

    /// The clipboard changed: keep the new clip, unless it is never kept.
    pub async fn on_change(&self) {
        let focus = self.focus.class().await;
        self.on_change_with(focus).await;
    }

    /// As `on_change`, with the window that was focused when the change
    /// came. A check that cannot be made (the focus, the source) drops the
    /// clip: an excluded copy must never be kept by accident.
    async fn on_change_with(&self, focus: FocusAnswer) {
        let generation = {
            let state = self.state();
            if state.locked {
                return;
            }
            state.generation
        };
        if !self.config.exclude_classes.is_empty() {
            match focus {
                Ok(Some(class)) if offer::excluded_class(&class, &self.config.exclude_classes) => {
                    tracing::debug!("clipboard: a copy from {class}, not kept");
                    self.nothing_current();
                    return;
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!("clipboard: no focused window to check ({err}); not kept");
                    self.nothing_current();
                    return;
                }
            }
        }
        let types = match self.blocking(|c| c.types()).await {
            Ok(types) => types,
            Err(err) => {
                tracing::warn!("cannot list the clipboard's types: {err}");
                self.nothing_current();
                return;
            }
        };
        let kind = match offer::judge(&types) {
            Verdict::Keep(kind) => kind,
            Verdict::Secret => {
                tracing::debug!("clipboard: a password manager's copy, not kept");
                self.nothing_current();
                return;
            }
            Verdict::Skip => {
                self.nothing_current();
                return;
            }
        };
        if !self.config.exclude_sources.is_empty() && types.iter().any(|t| t == offer::SOURCE_URL) {
            // Offered but unreadable or empty (wl-paste failed or timed
            // out): the source is unknown, so it may be an excluded one.
            let url = self
                .blocking(|c| c.read(offer::SOURCE_URL, SOURCE_URL_LIMIT))
                .await
                .map(|b| String::from_utf8_lossy(&b).trim().to_owned());
            match url {
                Ok(url) if !url.is_empty() => {
                    if offer::excluded_source(&url, &self.config.exclude_sources) {
                        tracing::debug!("clipboard: a copy from an excluded source, not kept");
                        self.nothing_current();
                        return;
                    }
                }
                _ => {
                    tracing::warn!("clipboard: the copy's source could not be read; not kept");
                    self.nothing_current();
                    return;
                }
            }
        }
        let (mime, cap) = match &kind {
            Kind::Files => (offer::URI_LIST.to_owned(), self.config.max_text_bytes),
            Kind::Text(mime) => (mime.clone(), self.config.max_text_bytes),
            Kind::Image(mime) => (mime.clone(), self.config.max_image_bytes),
        };
        let read_mime = mime.clone();
        let data = match self.blocking(move |c| c.read(&read_mime, cap + 1)).await {
            Ok(data) => data,
            Err(err) => {
                tracing::warn!("cannot read the clipboard: {err}");
                self.nothing_current();
                return;
            }
        };
        if data.len() as u64 > cap {
            tracing::info!("clipboard: a clip over {cap} bytes, not kept");
            self.nothing_current();
            return;
        }
        // The offer read may not be the one listed: a newer change rang
        // already, and is read next. Until then, nothing kept is on it.
        match self.blocking(|c| c.types()).await {
            Ok(again) if again == types => {}
            _ => {
                self.nothing_current();
                return;
            }
        }
        let gnome = types.iter().any(|t| t == offer::GNOME_FILES);
        self.keep(kind, mime, data, gnome, generation).await;
    }

    /// Adds a clip that was read, or moves the same one to the top.
    /// `gnome`: the offer had `x-special/gnome-copied-files` too, so copied
    /// files go back in that form.
    async fn keep(
        &self,
        kind: Kind,
        mime: String,
        mut data: Vec<u8>,
        gnome: bool,
        generation: u64,
    ) {
        // What the clip counts against the budget: the bytes read.
        let bytes = data.len() as u64;
        let (same, content) = match kind {
            Kind::Text(_) => {
                let Ok(text) = String::from_utf8(std::mem::take(&mut data)) else {
                    self.nothing_current();
                    return;
                };
                if text.trim().is_empty() {
                    self.nothing_current();
                    return;
                }
                (Fingerprint::text(&text), Some(Content::Text(text)))
            }
            Kind::Files => {
                let uris = offer::uris(&String::from_utf8_lossy(&data));
                if uris.is_empty() {
                    self.nothing_current();
                    return;
                }
                (
                    Fingerprint::files(&uris),
                    Some(Content::Files { uris, gnome }),
                )
            }
            Kind::Image(_) => {
                if data.is_empty() {
                    self.nothing_current();
                    return;
                }
                (Fingerprint::image(&data), None)
            }
        };
        let at = now_ms();
        let id = {
            let mut state = self.state();
            if state.locked || state.generation != generation {
                return;
            }
            if let Some(id) = state.history.touch(&same, at) {
                state.current = Some(id);
                return;
            }
            state.history.next_id()
        };
        let content = match content {
            Some(content) => content,
            None => {
                let path = self.dir.join(format!(
                    "{}-{id}.{}",
                    self.run_tag,
                    offer::image_extension(&mime)
                ));
                let (width, height) = dimensions(&data).unzip();
                let written = path.clone();
                let result =
                    tokio::task::spawn_blocking(move || write_private(&written, &data)).await;
                if let Err(err) = result.map_err(std::io::Error::other).and_then(|r| r) {
                    tracing::warn!("cannot keep a copied image: {err}");
                    self.nothing_current();
                    return;
                }
                Content::Image {
                    mime,
                    path,
                    width,
                    height,
                }
            }
        };
        let entry = Entry {
            id,
            at,
            bytes,
            same,
            content,
        };
        let dropped = {
            let mut state = self.state();
            if state.locked || state.generation != generation {
                vec![entry]
            } else {
                state.current = Some(id);
                state.history.push(entry)
            }
        };
        discard(dropped);
    }

    /// The lock came on (true) or went (false). Locking drops the history,
    /// and nothing is kept while locked.
    pub fn set_locked(&self, locked: bool) {
        let dropped = {
            let mut state = self.state();
            state.locked = locked;
            if !locked {
                return;
            }
            state.generation += 1;
            state.current = None;
            state.history.clear()
        };
        if !dropped.is_empty() {
            tracing::info!("screen locked: clipboard history cleared");
        }
        discard(dropped);
    }

    /// As a lock sink for `logind::watch`.
    pub fn lock_sink(self: &Arc<Self>) -> LockSink {
        let this = self.clone();
        Box::new(move |locked| this.set_locked(locked))
    }

    /// Every clip, newest first, as the palette shows them: never a whole
    /// text, only its preview and the start the palette searches.
    pub fn list(&self) -> Value {
        let state = self.state();
        let entries: Vec<Value> = state.history.iter().map(entry_json).collect();
        json!({ "enabled": self.config.enabled, "entries": entries })
    }

    /// Puts clip `id` back on the clipboard.
    pub async fn copy(&self, id: u64) -> Result<(), RpcError> {
        let entry = self.state().history.get(id).cloned();
        let entry = entry.ok_or_else(|| RpcError::invalid_params("no such clip"))?;
        let (mime, data) = match entry.content {
            Content::Text(text) => (offer::TEXT.to_owned(), text.into_bytes()),
            // wl-copy offers one type: the one the files were copied as.
            // Always as a copy, never a cut, so pasting from the history
            // never moves files.
            Content::Files { uris, gnome: true } => {
                let list = format!("copy\n{}", uris.join("\n"));
                (offer::GNOME_FILES.to_owned(), list.into_bytes())
            }
            Content::Files { uris, gnome: false } => {
                let mut list = uris.join("\r\n");
                list.push_str("\r\n");
                (offer::URI_LIST.to_owned(), list.into_bytes())
            }
            Content::Image { mime, path, .. } => {
                let data = tokio::fs::read(&path)
                    .await
                    .map_err(|e| RpcError::internal(format!("cannot read the image: {e}")))?;
                (mime, data)
            }
        };
        self.copier
            .copy(&mime, data)
            .await
            .map_err(RpcError::internal)
    }

    /// Forgets clip `id`, and empties the clipboard if it is still on it.
    pub async fn forget(&self, id: u64) -> Result<(), RpcError> {
        let (entry, was_current) = {
            let mut state = self.state();
            let entry = state
                .history
                .remove(id)
                .ok_or_else(|| RpcError::invalid_params("no such clip"))?;
            let was_current = state.current == Some(id);
            if was_current {
                state.current = None;
            }
            (entry, was_current)
        };
        discard(vec![entry]);
        if was_current {
            self.copier.clear().await.map_err(RpcError::internal)?;
        }
        Ok(())
    }

    /// Forgets every clip and empties the clipboard.
    pub async fn clear(&self) -> Result<(), RpcError> {
        let dropped = {
            let mut state = self.state();
            state.generation += 1;
            state.current = None;
            state.history.clear()
        };
        discard(dropped);
        self.copier.clear().await.map_err(RpcError::internal)
    }
}

fn entry_json(entry: &Entry) -> Value {
    let mut value = json!({ "id": entry.id, "at": entry.at, "bytes": entry.bytes });
    let fields = match &entry.content {
        Content::Text(text) => json!({
            "kind": "text",
            "lines": offer::line_count(text),
            "preview": offer::preview(text),
            "search": offer::search_text(text),
        }),
        Content::Files { uris, .. } => json!({
            "kind": "files",
            "files": uris.iter().map(|u| {
                let (name, dir) = offer::file_parts(u);
                json!({ "name": name, "dir": dir })
            }).collect::<Vec<_>>(),
        }),
        Content::Image {
            mime,
            path,
            width,
            height,
        } => json!({
            "kind": "image",
            "mime": mime,
            "path": path,
            "width": width,
            "height": height,
        }),
    };
    if let (Value::Object(into), Value::Object(from)) = (&mut value, fields) {
        into.extend(from);
    }
    value
}

/// A systemd user service may lack the session's display: take the one
/// Wayland socket in the runtime directory.
fn session_env(cmd: &mut tokio::process::Command) {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        if let Some(display) = crate::agents::attachment::wayland_display() {
            cmd.env("WAYLAND_DISPLAY", display);
        }
    }
}

/// wl-copy, started through the launcher (`terminal.launcher`) so the copy
/// it leaves serving the clipboard has its own scope and outlives a restart
/// of strata-core.
pub struct WlCopy {
    pub program: String,
    pub launcher: Vec<String>,
}

impl WlCopy {
    fn command(&self, args: &[&str]) -> tokio::process::Command {
        let mut all: Vec<&str> = self.launcher.iter().map(String::as_str).collect();
        all.push(&self.program);
        all.extend_from_slice(args);
        let mut cmd = tokio::process::Command::new(all[0]);
        cmd.args(&all[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .kill_on_drop(true);
        session_env(&mut cmd);
        cmd
    }

    /// Waits for the process started here to exit: wl-copy forks to serve
    /// the clipboard once it has the data.
    async fn finish(mut child: tokio::process::Child) -> Result<(), String> {
        let status = tokio::time::timeout(COPY_TIMEOUT, child.wait())
            .await
            .map_err(|_| "wl-copy did not take the clip in time".to_owned())?
            .map_err(|e| format!("wl-copy: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("wl-copy failed ({status})"))
        }
    }
}

impl Copier for WlCopy {
    fn copy<'a>(&'a self, mime: &'a str, data: Vec<u8>) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let mut cmd = self.command(&["--type", mime]);
            cmd.stdin(Stdio::piped());
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("Cannot run wl-copy: {e}"))?;
            let mut stdin = child.stdin.take().ok_or("wl-copy has no input")?;
            let write = async {
                stdin.write_all(&data).await?;
                stdin.shutdown().await
            };
            tokio::time::timeout(COPY_TIMEOUT, write)
                .await
                .map_err(|_| "wl-copy did not take the clip in time".to_owned())?
                .map_err(|e| format!("wl-copy: {e}"))?;
            drop(stdin);
            Self::finish(child).await
        })
    }

    fn clear(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let child = self
                .command(&["--clear"])
                .spawn()
                .map_err(|e| format!("Cannot run wl-copy: {e}"))?;
            Self::finish(child).await
        })
    }
}

/// The focused window's class, from Hyprland.
pub struct HyprFocus(pub crate::hypr::Hypr);

impl Focus for HyprFocus {
    fn class(&self) -> BoxFuture<'_, Result<Option<String>, String>> {
        Box::pin(async move {
            self.0
                .active_window()
                .await
                .map(|window| window.map(|w| w.class))
                .map_err(|e| e.to_string())
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: u64,
}

pub fn register(registry: &mut Registry, history: Arc<ClipboardHistory>) {
    let h = history.clone();
    registry.register("clipboard.list", move |_: NoParams| {
        let h = h.clone();
        async move { Ok::<_, RpcError>(h.list()) }
    });
    let h = history.clone();
    registry.register("clipboard.copy", move |p: IdParams| {
        let h = h.clone();
        async move { h.copy(p.id).await.map(|()| Value::Null) }
    });
    let h = history.clone();
    registry.register("clipboard.forget", move |p: IdParams| {
        let h = h.clone();
        async move { h.forget(p.id).await.map(|()| Value::Null) }
    });
    let h = history;
    registry.register("clipboard.clear", move |_: NoParams| {
        let h = h.clone();
        async move { h.clear().await.map(|()| Value::Null) }
    });
}

#[cfg(test)]
mod tests;
