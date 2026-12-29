//! Screenshots (#236): a region, a screen or a window, captured to a
//! temporary file and offered in a toast.
//!
//! `screenshot.take` (the `screenshot-*` binds run `strata screenshot
//! <target>`) captures with grimblast into a private directory,
//! `$XDG_RUNTIME_DIR/strata/screenshots` (mode 0700), which goes at logout.
//! Nothing goes on the clipboard. The toast offers:
//!
//! - **Send to agent** (only with a project focused): stages the file as an
//!   attachment (`agents::attachment`, so its type and size caps hold) and
//!   opens the focused project's agent window with it in the reply box. An
//!   image over the cap (a 4K screen can be) is staged oversize: its chip
//!   asks whether to scale it down (#267). One refused (over the largest
//!   image staged at all) comes back in a toast that still offers Save and
//!   Copy. The temporary file stays: until a prompt
//!   carries it, the staged copy can still go (its chip removed, pruned).
//! - **Send to…** (always): picks the agent. The toast closes and the shot
//!   waits here, under the same notification id, while the shell's picker
//!   (a palette mode) is up: the `screenshot.pick` event tells it which
//!   shot and which project was focused. It answers with `screenshot.send`
//!   (a hosted agent, or a project's window) or `screenshot.cancel`, which
//!   offers the toast again. A second pick cancels the first.
//! - **Save**: copies it into `screenshots.dir` (made if missing) under a
//!   name no file there has yet (never overwriting one), removes the
//!   temporary file, and says where in a second toast with **Open** and
//!   **Show in folder**.
//! - **Copy**: puts it on the clipboard (`wl-copy`) and removes the
//!   temporary file, so nothing stays on disk.
//!
//! - **Send to <App>** (#574): an app's share target ([`crate::sendto`])
//!   last used, when it is still there and takes the capture, in place of
//!   Send to agent. The Send to… picker lists the share targets too
//!   (`screenshot.share`). The app is offered the file (`Offered`, then a
//!   read-only descriptor on `Take`), and the shot is done with once it says
//!   it was sent; cancelled, failed, unanswered or closed, the toast is
//!   offered again, saying why. A target that `opens` shows the app's own
//!   view: the `sendto.opened` event opens the palette on it.
//!
//! A toast left alone (or dismissed) leaves the file until logout. Each
//! toast carries the project focused when it is shown, so focus mode lets
//! it through like the project's own (`notifications::route`): it answers
//! a key the user just pressed. The path
//! of each shot is kept here, by notification id: an action names only its
//! key, and the picker only the id, never a path, so nothing a client sends
//! can point these actions at another file.
//!
//! Screen recordings (#434, crate::recording) are offered by the same
//! toast once stopped ([`Screenshots::offer_recording`]), told apart by
//! their [`Media`]: no preview, their own app name ("Recordings") and save
//! folder (`recordings.dir`). Copy puts the file on the clipboard as a
//! `text/uri-list` (what file managers and chat apps paste as an
//! attachment; next to nothing pastes `video/mp4`), so the temporary file
//! stays until logout. Send to agent stages it as a `file` attachment: an
//! agent cannot watch a video, and reads its path.
//!
//! A fresh shot plays the `screenshot` feedback sound (#420,
//! `Notifications::feedback`) and its toast is silent; so is the toast
//! after Save, which answers a click. The toasts offered again (a send or
//! copy that failed, the picker cancelled) keep the notification sound.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::mpsc;

use crate::notifications::{image, sound, Action, Incoming, Notifications, Outcome, Sink, Source};
use crate::rpc::Registry;
use crate::state::StateHub;

/// The `app` of every screenshot notification.
const APP: &str = "Screenshots";
/// The `app` of a recording's.
const RECORDINGS_APP: &str = "Recordings";
/// How long `wl-copy` may take to take the image and fork.
const COPY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the file manager may take to answer `ShowItems`.
const SHOW_TIMEOUT: Duration = Duration::from_secs(5);
/// The body of a shot's first toast.
pub const TAKEN_BODY: &str = "Not saved: it is kept until you log out.";
/// The most names tried for one file (`Screenshot … (2).png`, …).
const NAME_TRIES: u32 = 100;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    /// An area (or a window) picked with the pointer.
    Region,
    /// The focused monitor.
    Screen,
    /// The focused window.
    Window,
}

impl Target {
    /// grimblast's name for it.
    fn grimblast(self) -> &'static str {
        match self {
            Self::Region => "area",
            Self::Screen => "output",
            Self::Window => "active",
        }
    }
}

/// What a capture is: a still, or a recording (#434).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    Screenshot,
    Recording,
}

impl Media {
    /// For people, and the start of its file names.
    pub fn noun(self) -> &'static str {
        match self {
            Self::Screenshot => "Screenshot",
            Self::Recording => "Recording",
        }
    }

    /// Its type, as share targets are matched against it.
    pub fn mime(self) -> &'static str {
        match self {
            Self::Screenshot => "image/png",
            Self::Recording => "video/mp4",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Screenshot => "png",
            Self::Recording => "mp4",
        }
    }

    fn app(self) -> &'static str {
        match self {
            Self::Screenshot => APP,
            Self::Recording => RECORDINGS_APP,
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Screenshot => "camera-photo",
            Self::Recording => "media-record",
        }
    }

    /// The toast's preview: a screenshot is its own.
    fn image(self, path: &Path) -> Option<String> {
        match self {
            Self::Screenshot => image::file_url(path),
            Self::Recording => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Captured {
    Taken,
    /// The user pressed Escape instead of picking a region.
    Cancelled,
}

/// The programs a screenshot needs. Behind a trait so tests need no
/// compositor. Errors are said for the user: they go into a toast.
pub trait Tools: Send + Sync {
    fn capture<'a>(
        &'a self,
        target: Target,
        path: &'a Path,
    ) -> BoxFuture<'a, Result<Captured, String>>;
    /// Puts the PNG at `path` on the clipboard. Done once the clipboard
    /// owns a copy: `path` may go.
    fn copy<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<(), String>>;
    /// Puts the file at `path` on the clipboard as a `text/uri-list`: the
    /// file itself must stay.
    fn copy_file<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<(), String>>;
    fn open(&self, path: &Path) -> Result<(), String>;
    fn show_in_folder<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<(), String>>;
}

/// Which agent window a shot goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendTo {
    /// A project's window, on whatever tab it shows.
    Project(i64),
    /// A hosted agent's session, in its project's window.
    Agent(String),
}

/// Where Send to agent goes: the agent service in the daemon.
pub trait Agents: Send + Sync {
    /// Stages the capture at `path` and opens the agent window `to` names
    /// with it attached: a screenshot as an image, a recording as a file
    /// (its path). Blocking (it reads the file). The error says why, for
    /// the user (an image too big to stage at all, say).
    fn send(&self, to: &SendTo, path: &Path, media: Media) -> Result<(), String>;
}

/// What a notification of ours is about.
#[derive(Debug, Clone)]
enum Shot {
    /// A capture in the temporary directory, waiting for the user. The
    /// project focused when it was taken.
    Taken {
        path: PathBuf,
        project: Option<String>,
        media: Media,
    },
    /// Its toast's Send to… was chosen: it waits for the picker's choice
    /// (`screenshot.send`) or its cancel. Its notification is closed.
    Picking {
        path: PathBuf,
        project: Option<String>,
        media: Media,
    },
    /// Saved to the screenshots (or recordings) folder.
    Saved { path: PathBuf, media: Media },
}

pub struct Screenshots {
    /// The private directory captures go to.
    temp: PathBuf,
    /// `screenshots.dir`.
    save_dir: PathBuf,
    /// `recordings.dir`, once set ([`Screenshots::set_recordings_dir`]).
    recordings_dir: std::sync::OnceLock<PathBuf>,
    router: Arc<Notifications>,
    /// For the `screenshot.pick` event.
    hub: Arc<StateHub>,
    tools: Arc<dyn Tools>,
    agents: Arc<dyn Agents>,
    sink: Sink,
    shots: Mutex<HashMap<u32, Shot>>,
    /// A capture is under way (grimblast takes one at a time).
    busy: AtomicBool,
    /// Share targets (#574), once set ([`Screenshots::use_sharing`]).
    sharing: std::sync::OnceLock<Arc<crate::sendto::Sharing>>,
    /// Where the last capture went: the toast's quick button sends there.
    last: Mutex<Last>,
}

/// Where the last capture sent went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Last {
    /// The agent window (or none sent yet): Send to agent.
    #[default]
    Agent,
    /// An app's share target: its app id and target id.
    Target(String, String),
}

impl Screenshots {
    /// The service, and the outcomes of its notifications for
    /// [`Screenshots::run`].
    pub fn new(
        temp: PathBuf,
        save_dir: PathBuf,
        router: Arc<Notifications>,
        hub: Arc<StateHub>,
        tools: Arc<dyn Tools>,
        agents: Arc<dyn Agents>,
    ) -> (Arc<Self>, mpsc::UnboundedReceiver<(u32, Outcome)>) {
        let (sink, outcomes) = mpsc::unbounded_channel();
        let this = Arc::new(Self {
            temp,
            save_dir,
            recordings_dir: std::sync::OnceLock::new(),
            router,
            hub,
            tools,
            agents,
            sink,
            shots: Mutex::new(HashMap::new()),
            busy: AtomicBool::new(false),
            sharing: std::sync::OnceLock::new(),
            last: Mutex::new(Last::Agent),
        });
        (this, outcomes)
    }

    /// Where Send to… finds apps' share targets (#574).
    pub fn use_sharing(&self, sharing: Arc<crate::sendto::Sharing>) {
        let _ = self.sharing.set(sharing);
    }

    fn last(&self) -> std::sync::MutexGuard<'_, Last> {
        self.last.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The share target last used, with its app's name, while it is there
    /// and takes `media`.
    fn quick_target(&self, media: Media) -> Option<(String, String, String)> {
        let Last::Target(app, target) = self.last().clone() else {
            return None;
        };
        let available = self
            .sharing
            .get()?
            .available(&app, &target, &[media.mime()])?;
        Some((app, target, available.app_name))
    }

    /// `$XDG_RUNTIME_DIR/strata/screenshots`.
    pub fn default_temp() -> Option<PathBuf> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty())?;
        Some(PathBuf::from(runtime).join("strata").join("screenshots"))
    }

    /// Where Save puts a recording (`recordings.dir`); unset,
    /// `~/Videos/Recordings`.
    pub fn set_recordings_dir(&self, dir: PathBuf) {
        let _ = self.recordings_dir.set(dir);
    }

    fn dir_for(&self, media: Media) -> PathBuf {
        match media {
            Media::Screenshot => self.save_dir.clone(),
            Media::Recording => self
                .recordings_dir
                .get()
                .cloned()
                .unwrap_or_else(|| recordings_dir(None)),
        }
    }

    /// A stopped recording (crate::recording), offered as a screenshot is:
    /// Send to agent, Send to…, Save, Copy. `project` was focused when it
    /// started; `summary` says how long it ran, `body` anything to add.
    pub fn offer_recording(
        &self,
        path: PathBuf,
        project: Option<String>,
        summary: &str,
        body: &str,
    ) {
        self.offer_with(
            path,
            project,
            Media::Recording,
            summary,
            body,
            true,
            sound::Hint::Unset,
        );
    }

    /// A recording that could not be made, or stopped badly.
    pub fn fail_recording(&self, summary: &str, body: &str) {
        self.fail_as(Media::Recording, summary, body);
    }

    fn shots(&self) -> std::sync::MutexGuard<'_, HashMap<u32, Shot>> {
        self.shots.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts a capture and returns at once: picking a region takes as long
    /// as the user likes. The toast (or a failure's) follows; a cancelled
    /// pick shows nothing.
    pub fn take(self: &Arc<Self>, target: Target) -> Result<(), RpcError> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(RpcError::invalid_params(
                "a screenshot is already being taken",
            ));
        }
        let this = self.clone();
        tokio::spawn(async move {
            this.capture(target).await;
            this.busy.store(false, Ordering::SeqCst);
        });
        Ok(())
    }

    /// A capture for the Screenshot portal (#292): the same capture and
    /// temporary directory as the keys', but no toast. The app asked for
    /// the image, so it gets the file, kept until logout like any other.
    /// `Ok(None)` when the user cancelled the pick. Dropping the future
    /// (the frontend closed the request) stops grimblast and removes what
    /// it left. Errors are for the log: the app only hears that it failed.
    pub async fn capture_for_app(&self, target: Target) -> Result<Option<PathBuf>, String> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err("a screenshot is already being taken".into());
        }
        let _busy = Busy(&self.busy);
        let path = prepare_temp(&self.temp)
            .and_then(|()| free_name(&self.temp, Media::Screenshot, &stamp()))
            .map_err(|err| format!("{}: {err}", self.temp.display()))?;
        let mut left = Left(Some(path.clone()));
        let captured = self.tools.capture(target, &path).await?;
        match captured {
            Captured::Taken if is_capture(&path) => {
                left.0 = None;
                tracing::info!("screenshot for an app {}", path.display());
                Ok(Some(path))
            }
            Captured::Taken => Err("grimblast wrote no image".into()),
            Captured::Cancelled => Ok(None),
        }
    }

    async fn capture(&self, target: Target) {
        let project = self.router.current_project();
        let path = match prepare_temp(&self.temp)
            .and_then(|()| free_name(&self.temp, Media::Screenshot, &stamp()))
        {
            Ok(path) => path,
            Err(err) => {
                self.fail(
                    "Screenshot failed",
                    &format!("{}: {err}", self.temp.display()),
                );
                return;
            }
        };
        match self.tools.capture(target, &path).await {
            Ok(Captured::Taken) if is_capture(&path) => {
                tracing::info!("screenshot {}", path.display());
                // The shutter is feedback (#420), apart from the toast: it
                // sounds in focus mode too, and the toast itself is silent.
                self.router.feedback(sound::Event::Screenshot);
                self.offer_with(
                    path,
                    project,
                    Media::Screenshot,
                    "Screenshot taken",
                    TAKEN_BODY,
                    true,
                    sound::Hint::Silent,
                );
            }
            Ok(Captured::Taken) => {
                let _ = std::fs::remove_file(&path);
                self.fail("Screenshot failed", "grimblast wrote no image.");
            }
            Ok(Captured::Cancelled) => {
                let _ = std::fs::remove_file(&path);
            }
            Err(err) => {
                let _ = std::fs::remove_file(&path);
                self.fail("Screenshot failed", &err);
            }
        }
    }

    /// A toast for the capture at `path`, with Send to…, Save and Copy,
    /// and Send to agent first when `agent` and a project was focused.
    fn offer(
        &self,
        path: PathBuf,
        project: Option<String>,
        media: Media,
        summary: &str,
        body: &str,
        agent: bool,
    ) {
        self.offer_with(
            path,
            project,
            media,
            summary,
            body,
            agent,
            sound::Hint::Unset,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn offer_with(
        &self,
        path: PathBuf,
        project: Option<String>,
        media: Media,
        summary: &str,
        body: &str,
        agent: bool,
        sound: sound::Hint,
    ) {
        let mut actions = Vec::new();
        // The quick button: where the last capture went (#574).
        match self.quick_target(media) {
            Some((_, _, name)) if agent => {
                actions.push(action("share-last", &format!("Send to {name}")));
            }
            // Else Send to agent, as before share targets: also when the
            // target last used has gone.
            _ if agent && project.is_some() => {
                actions.push(action("agent", "Send to agent"));
            }
            _ => {}
        }
        actions.push(action("pick", "Send to…"));
        actions.push(action("save", "Save"));
        actions.push(action("copy", "Copy"));
        let n = Incoming {
            app: media.app().into(),
            summary: summary.into(),
            body: body.into(),
            source: Source::System,
            project: self.router.current_project(),
            actions,
            image: media.image(&path),
            app_icon: Some(media.icon().into()),
            sound,
            ..Incoming::default()
        };
        self.post(
            n,
            Shot::Taken {
                path,
                project,
                media,
            },
        );
    }

    /// Notifies, and remembers what the notification is about. The map is
    /// held across `notify`, so an outcome cannot arrive before the entry.
    fn post(&self, n: Incoming, shot: Shot) {
        let mut shots = self.shots();
        match self.router.notify(n, Some(self.sink.clone())) {
            Ok(id) => {
                shots.insert(id, shot);
            }
            Err(err) => tracing::warn!("cannot show a screenshot toast: {}", err.message),
        }
    }

    fn fail(&self, summary: &str, body: &str) {
        self.fail_as(Media::Screenshot, summary, body);
    }

    fn fail_as(&self, media: Media, summary: &str, body: &str) {
        tracing::warn!("{summary}: {body}");
        let n = Incoming {
            app: media.app().into(),
            summary: summary.into(),
            body: body.into(),
            source: Source::System,
            project: self.router.current_project(),
            app_icon: Some("dialog-error".into()),
            ..Incoming::default()
        };
        if let Err(err) = self.router.notify(n, None) {
            tracing::warn!("cannot show a screenshot toast: {}", err.message);
        }
    }

    /// Hears what became of the notifications, for the daemon's lifetime.
    pub async fn run(self: Arc<Self>, mut outcomes: mpsc::UnboundedReceiver<(u32, Outcome)>) {
        while let Some((id, outcome)) = outcomes.recv().await {
            match outcome {
                Outcome::Action(key) => {
                    // Invoking an action closes the notification: it is
                    // done with either way.
                    let Some(shot) = self.shots().remove(&id) else {
                        continue;
                    };
                    let this = self.clone();
                    tokio::spawn(async move { this.act(id, shot, &key).await });
                }
                // Dismissed, or pushed out: the file stays until logout. A
                // shot being picked for is closed already, and stays.
                Outcome::Closed(_) => {
                    let mut shots = self.shots();
                    if !matches!(shots.get(&id), Some(Shot::Picking { .. })) {
                        shots.remove(&id);
                    }
                }
                Outcome::Replied(_) => {}
            }
        }
    }

    async fn act(self: Arc<Self>, id: u32, shot: Shot, key: &str) {
        match (shot, key) {
            (
                Shot::Taken {
                    path,
                    project,
                    media,
                },
                "copy",
            ) => {
                let copied = match media {
                    Media::Screenshot => self.tools.copy(&path).await,
                    Media::Recording => self.tools.copy_file(&path).await,
                };
                match copied {
                    // The clipboard has the image: nothing stays on disk.
                    // A recording's names the file, which stays.
                    Ok(()) if media == Media::Screenshot => remove(&path),
                    Ok(()) => {}
                    Err(err) => {
                        let summary = format!("{} not copied", media.noun());
                        self.offer(path, project, media, &summary, &kept(&err), true)
                    }
                }
            }
            (
                Shot::Taken {
                    path,
                    project,
                    media,
                },
                "save",
            ) => {
                let dir = self.dir_for(media);
                let src = path.clone();
                let saved = tokio::task::spawn_blocking(move || save_to(&src, &dir, media))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                match saved {
                    Ok(dest) => {
                        remove(&path);
                        tracing::info!("{} saved to {}", media.noun(), dest.display());
                        self.saved(dest, media);
                    }
                    Err(err) => {
                        let summary = format!("{} not saved", media.noun());
                        self.offer(path, project, media, &summary, &kept(&err), true)
                    }
                }
            }
            (
                Shot::Taken {
                    path,
                    project,
                    media,
                },
                "agent",
            ) => {
                // The project focused now (the toast was clicked there),
                // else the one focused when it was taken.
                let target = self
                    .router
                    .current_project()
                    .or_else(|| project.clone())
                    .and_then(|p| p.parse::<i64>().ok());
                let Some(target) = target else {
                    let err = "No project is focused.";
                    let summary = format!("{} not sent", media.noun());
                    self.offer(path, project, media, &summary, &kept(err), false);
                    return;
                };
                let _ = self
                    .deliver(path, project, media, SendTo::Project(target))
                    .await;
            }
            (
                Shot::Taken {
                    path,
                    project,
                    media,
                },
                "pick",
            ) => self.pick(id, path, project, media),
            (
                Shot::Taken {
                    path,
                    project,
                    media,
                },
                "share-last",
            ) => match self.quick_target(media) {
                Some((app, target, _)) => {
                    let _ = self.share_to(path, project, media, &app, &target).await;
                }
                None => {
                    let summary = format!("{} not sent", media.noun());
                    self.offer(
                        path,
                        project,
                        media,
                        &summary,
                        &kept("That app is gone"),
                        true,
                    );
                }
            },
            (Shot::Saved { path, media }, "open") => {
                if let Err(err) = self.tools.open(&path) {
                    let what = media.noun().to_lowercase();
                    self.fail_as(media, &format!("Cannot open the {what}"), &err);
                }
            }
            (Shot::Saved { path, media }, "folder") => {
                if let Err(err) = self.tools.show_in_folder(&path).await {
                    let what = media.noun().to_lowercase();
                    self.fail_as(media, &format!("Cannot show the {what}'s folder"), &err);
                }
            }
            (_, key) => tracing::warn!("screenshot toast: no action {key}"),
        }
    }

    /// Stages the shot for `to` and opens its window; a refusal comes back
    /// in a toast that still offers the file (and is returned).
    async fn deliver(
        &self,
        path: PathBuf,
        project: Option<String>,
        media: Media,
        to: SendTo,
    ) -> Result<(), String> {
        let agents = self.agents.clone();
        let src = path.clone();
        let target = to.clone();
        let sent = tokio::task::spawn_blocking(move || agents.send(&target, &src, media))
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
        match sent {
            // The temporary file stays (until logout): the staged copy is
            // gone once the chip is removed or pruned, and nothing has been
            // sent yet.
            Ok(()) => {
                tracing::info!("{} sent to {to:?}", media.noun());
                *self.last() = Last::Agent;
                Ok(())
            }
            Err(err) => {
                let summary = format!("{} not sent", media.noun());
                self.offer(path, project, media, &summary, &kept(&err), false);
                Err(err)
            }
        }
    }

    /// Send to…: the shot waits under `id` (its toast is closed) for the
    /// picker, which `screenshot.pick` opens. One waiting already is
    /// offered again: the picker now shows this one.
    fn pick(&self, id: u32, path: PathBuf, project: Option<String>, media: Media) {
        let focused = self.router.current_project().or_else(|| project.clone());
        let image = media.image(&path);
        let earlier: Vec<(PathBuf, Option<String>, Media)> = {
            let mut shots = self.shots();
            let waiting: Vec<u32> = shots
                .iter()
                .filter(|(_, s)| matches!(s, Shot::Picking { .. }))
                .map(|(id, _)| *id)
                .collect();
            let earlier = waiting
                .into_iter()
                .filter_map(|id| match shots.remove(&id) {
                    Some(Shot::Picking {
                        path,
                        project,
                        media,
                    }) => Some((path, project, media)),
                    _ => None,
                })
                .collect();
            shots.insert(
                id,
                Shot::Picking {
                    path,
                    project,
                    media,
                },
            );
            earlier
        };
        for (path, project, media) in earlier {
            self.offer_again(path, project, media);
        }
        let focused = focused.and_then(|p| p.parse::<i64>().ok());
        self.hub.emit(
            "screenshot.pick",
            json!({
                "shot": id,
                "project": focused,
                "image": image,
                "recording": media == Media::Recording,
                "mimes": [media.mime()],
            }),
        );
    }

    /// The shot waiting under `id` for a pick, taken out.
    fn picked(&self, id: u32) -> Result<(PathBuf, Option<String>, Media), RpcError> {
        let mut shots = self.shots();
        match shots.get(&id) {
            Some(Shot::Picking { .. }) => match shots.remove(&id) {
                Some(Shot::Picking {
                    path,
                    project,
                    media,
                }) => Ok((path, project, media)),
                _ => unreachable!("checked above"),
            },
            _ => Err(RpcError::not_found(format!(
                "no screenshot {id} waits for an agent to be picked"
            ))),
        }
    }

    /// `screenshot.send`: the picker chose where shot `id` goes.
    pub async fn send(&self, id: u32, to: SendTo) -> Result<(), RpcError> {
        let (path, project, media) = self.picked(id)?;
        self.deliver(path, project, media, to)
            .await
            .map_err(RpcError::invalid_params)
    }

    /// `screenshot.cancel`: the picker closed without a choice; the toast
    /// is offered again.
    pub fn cancel(&self, id: u32) -> Result<(), RpcError> {
        let (path, project, media) = self.picked(id)?;
        self.offer_again(path, project, media);
        Ok(())
    }

    /// `screenshot.share`: the picker chose an app's share target (#574).
    pub async fn share(
        self: &Arc<Self>,
        id: u32,
        app: &str,
        target: &str,
    ) -> Result<Value, RpcError> {
        let (path, project, media) = self.picked(id)?;
        self.share_to(path, project, media, app, target).await
    }

    /// Offers the shot to `app`'s target `target`. A refusal comes back in
    /// a toast that still offers the file (and is returned); how the share
    /// ends is heard later, and offers the toast again unless it was sent.
    async fn share_to(
        self: &Arc<Self>,
        path: PathBuf,
        project: Option<String>,
        media: Media,
        app: &str,
        target: &str,
    ) -> Result<Value, RpcError> {
        let not_sent = format!("{} not sent", media.noun());
        let Some(sharing) = self.sharing.get().cloned() else {
            let err = "Sharing with apps is not running.";
            self.offer(path, project, media, &not_sent, &kept(err), true);
            return Err(RpcError::invalid_params(err));
        };
        let src = path.clone();
        let item =
            tokio::task::spawn_blocking(move || crate::sendto::Item::file(src, media.mime()))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
        let item = match item {
            Ok(item) => item,
            Err(err) => {
                self.offer(path, project, media, &not_sent, &kept(&err), true);
                return Err(RpcError::invalid_params(err));
            }
        };
        // A target that opens: the palette waits for the app's view from
        // now, before the app hears of it, so it knows the views there were
        // before the app's.
        let opening = sharing
            .available(app, target, &[media.mime()])
            .filter(|a| a.opens);
        if let Some(a) = &opening {
            self.hub.emit(
                "sendto.opened",
                json!({"app": app, "appName": a.app_name, "label": a.label}),
            );
        }
        let offer = match sharing.offer(app, target, vec![item]).await {
            Ok(offer) => offer,
            Err(err) => {
                if opening.is_some() {
                    self.hub.emit(
                        "sendto.failed",
                        json!({"app": app, "message": err.message}),
                    );
                }
                self.offer(path, project, media, &not_sent, &kept(&err.message), true);
                return Err(err);
            }
        };
        tracing::info!(
            "{} offered to {app}/{target} (share {})",
            media.noun(),
            offer.share
        );
        let reply = json!({"opens": offer.opens, "appName": offer.app_name, "label": offer.label});
        let this = self.clone();
        let (app, target, name) = (app.to_owned(), target.to_owned(), offer.app_name.clone());
        tokio::spawn(async move {
            let outcome = offer.ended.await.unwrap_or(crate::sendto::Outcome::Closed);
            let why = match outcome {
                crate::sendto::Outcome::Sent => {
                    tracing::info!("{} sent to {app}/{target}", media.noun());
                    *this.last() = Last::Target(app, target);
                    return;
                }
                crate::sendto::Outcome::Cancelled => {
                    this.offer_again(path, project, media);
                    return;
                }
                crate::sendto::Outcome::Failed(m) if m.is_empty() => {
                    format!("{name} could not take it")
                }
                crate::sendto::Outcome::Failed(m) => format!("{name}: {m}"),
                crate::sendto::Outcome::NoAnswer => format!("{name} did not answer"),
                crate::sendto::Outcome::Closed => format!("{name} closed"),
            };
            let summary = format!("{} not sent", media.noun());
            this.offer(path, project, media, &summary, &kept(&why), true);
        });
        Ok(reply)
    }

    fn offer_again(&self, path: PathBuf, project: Option<String>, media: Media) {
        let summary = match media {
            Media::Screenshot => "Screenshot taken",
            Media::Recording => "Recording stopped",
        };
        self.offer(path, project, media, summary, TAKEN_BODY, true);
    }

    /// The toast after Save: where it went, with Open and Show in folder.
    /// Silent: it answers the click, and the shutter played already.
    fn saved(&self, path: PathBuf, media: Media) {
        let n = Incoming {
            app: media.app().into(),
            summary: format!("{} saved", media.noun()),
            body: path.display().to_string(),
            source: Source::System,
            project: self.router.current_project(),
            actions: vec![action("open", "Open"), action("folder", "Show in folder")],
            image: media.image(&path),
            app_icon: Some(media.icon().into()),
            sound: sound::Hint::Silent,
            ..Incoming::default()
        };
        self.post(n, Shot::Saved { path, media });
    }
}

/// grimblast's process group while it runs. Dropped before grimblast has
/// exited, the whole group gets SIGTERM: SIGKILL to grimblast alone would
/// skip its exit trap and leave slurp and the frozen screen (hyprpicker)
/// up, and grim writing. The group is not reaped until it is waited for,
/// so its id cannot have been reused.
struct Group(Option<u32>);

impl Drop for Group {
    fn drop(&mut self) {
        let Some(pid) = self
            .0
            .and_then(|id| rustix::process::Pid::from_raw(id as i32))
        else {
            return;
        };
        if let Err(err) = rustix::process::kill_process_group(pid, rustix::process::Signal::TERM) {
            tracing::debug!("cannot stop grimblast's group {pid:?}: {err}");
        }
    }
}

/// Clears the busy flag when a portal capture ends, however it ends.
struct Busy<'a>(&'a AtomicBool);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Removes a portal capture's file unless it was handed over.
struct Left(Option<PathBuf>);

impl Drop for Left {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn action(key: &str, label: &str) -> Action {
    Action {
        key: key.into(),
        label: label.into(),
    }
}

/// A failure's body, saying the capture is still there.
fn kept(err: &str) -> String {
    let err = err.trim_end_matches('.');
    format!("{err}. It is kept until you log out.")
}

fn remove(path: &Path) {
    if let Err(err) = std::fs::remove_file(path) {
        tracing::warn!("cannot remove {}: {err}", path.display());
    }
}

/// Makes the temporary directory, private to the user.
pub fn prepare_temp(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// The capture grimblast left at `path`: a regular, non-empty file (not a
/// link to one elsewhere).
pub fn is_capture(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file() && m.len() > 0)
}

/// Local time as `2026-12-22 14.02.33`, for file names. SQLite knows the
/// local zone, so no time crate is needed for this.
pub fn stamp() -> String {
    rusqlite::Connection::open_in_memory()
        .and_then(|c| {
            c.query_row(
                "SELECT strftime('%Y-%m-%d %H.%M.%S', 'now', 'localtime')",
                [],
                |row| row.get::<_, String>(0),
            )
        })
        .unwrap_or_else(|_| {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or_default();
            secs.to_string()
        })
}

/// `name` for the `n`th try: `Screenshot X.png`, `Screenshot X (2).png`,
/// … (`Recording X.mp4` for a recording).
fn numbered(media: Media, stamp: &str, n: u32) -> String {
    let (noun, ext) = (media.noun(), media.extension());
    if n == 1 {
        format!("{noun} {stamp}.{ext}")
    } else {
        format!("{noun} {stamp} ({n}).{ext}")
    }
}

/// A name in `dir` (the private temporary one) that nothing has yet.
pub fn free_name(dir: &Path, media: Media, stamp: &str) -> io::Result<PathBuf> {
    (1..=NAME_TRIES)
        .map(|n| dir.join(numbered(media, stamp, n)))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .ok_or_else(|| io::Error::new(io::ErrorKind::AlreadyExists, "no free file name"))
}

/// Copies `src` into `dir` (made if missing) under its own name, or a
/// numbered one when that is taken: an existing file is never overwritten
/// (each name is opened with `create_new`). Returns where it went; `src` is
/// left for the caller to remove.
fn save_to(src: &Path, dir: &Path, media: Media) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Cannot make {}: {e}", dir.display()))?;
    let prefix = format!("{} ", media.noun());
    let name = src
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix(prefix.as_str()))
        .map(|s| s.to_owned())
        .unwrap_or_else(stamp);
    let mut input =
        std::fs::File::open(src).map_err(|e| format!("Cannot read {}: {e}", src.display()))?;
    for n in 1..=NAME_TRIES {
        let dest = dir.join(numbered(media, &name, n));
        let mut out = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)
        {
            Ok(out) => out,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Cannot write {}: {e}", dest.display())),
        };
        let copied = io::copy(&mut input, &mut out).and_then(|_| out.sync_all());
        if let Err(e) = copied {
            let _ = std::fs::remove_file(&dest);
            return Err(format!("Cannot write {}: {e}", dest.display()));
        }
        return Ok(dest);
    }
    Err(format!(
        "{} has too many {}s named {}",
        dir.display(),
        media.noun().to_lowercase(),
        numbered(media, &name, 1)
    ))
}

/// `screenshots.dir`: `~/` is the home directory, and unset is
/// `~/Pictures/Screenshots`.
pub fn save_dir(configured: Option<&str>) -> PathBuf {
    home_dir(configured, &["Pictures", "Screenshots"])
}

/// `recordings.dir`, as `screenshots.dir`: unset is `~/Videos/Recordings`.
pub fn recordings_dir(configured: Option<&str>) -> PathBuf {
    home_dir(configured, &["Videos", "Recordings"])
}

fn home_dir(configured: Option<&str>, default: &[&str]) -> PathBuf {
    let home = || {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
    };
    match configured {
        Some("~") => home(),
        Some(dir) => match dir.strip_prefix("~/") {
            Some(rest) => home().join(rest),
            None => PathBuf::from(dir),
        },
        None => default.iter().fold(home(), |dir, part| dir.join(part)),
    }
}

/// A `file://` URI for `path`, percent-encoded.
pub fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// The real programs: grimblast, wl-copy and xdg-open.
pub struct Programs {
    pub grimblast: String,
    pub copy: String,
    pub open: String,
    /// The prefix that gives a started program its own scope
    /// (`terminal.launcher`), so wl-copy (which keeps the clipboard) and
    /// what xdg-open starts outlive a restart of strata-core.
    pub launcher: Vec<String>,
    pub hypr: crate::hypr::Locator,
}

impl Programs {
    fn session_env(&self, cmd: &mut tokio::process::Command) {
        session_env(cmd, &self.hypr);
    }

    fn launched(&self, argv: &[&str]) -> tokio::process::Command {
        let mut all: Vec<&str> = self.launcher.iter().map(String::as_str).collect();
        all.extend_from_slice(argv);
        let mut cmd = tokio::process::Command::new(all[0]);
        cmd.args(&all[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        self.session_env(&mut cmd);
        cmd
    }
}

/// A systemd user service may lack the session's variables: grimblast
/// needs Hyprland's instance and, like wl-copy and slurp, the Wayland
/// display.
pub fn session_env(cmd: &mut tokio::process::Command, hypr: &crate::hypr::Locator) {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        if let Some(display) = crate::agents::attachment::wayland_display() {
            cmd.env("WAYLAND_DISPLAY", display);
        }
    }
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        if let Ok(dir) = hypr.dir() {
            if let Some(sig) = dir.file_name() {
                cmd.env("HYPRLAND_INSTANCE_SIGNATURE", sig);
            }
        }
    }
}

/// Whether grimblast's exit 1 was a cancelled pick: it then says nothing
/// itself, and slurp (on Esc) says "selection cancelled". Its errors exit
/// 2, and say why.
fn cancelled(stderr: &[u8]) -> bool {
    let text = String::from_utf8_lossy(stderr);
    match text.lines().map(str::trim).rfind(|l| !l.is_empty()) {
        None => true,
        Some(line) => line.eq_ignore_ascii_case("selection cancelled"),
    }
}

/// The last line a program printed on stderr, or its exit status.
pub fn failure(program: &str, status: std::process::ExitStatus, stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text.lines().map(str::trim).rfind(|l| !l.is_empty());
    match line {
        Some(line) => {
            let line: String = line.chars().take(300).collect();
            format!("{program}: {line}")
        }
        None => format!("{program} failed ({status})"),
    }
}

impl Tools for Programs {
    fn capture<'a>(
        &'a self,
        target: Target,
        path: &'a Path,
    ) -> BoxFuture<'a, Result<Captured, String>> {
        Box::pin(async move {
            let mut cmd = tokio::process::Command::new(&self.grimblast);
            // Freeze the screen while a region is picked, so what is picked
            // is what is captured.
            if target == Target::Region {
                cmd.arg("--freeze");
            }
            // Its own process group, so a capture dropped half-way (a
            // portal request closed during the pick) stops slurp, grim and
            // the freeze too: see `Group`.
            cmd.args(["save", target.grimblast()])
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .process_group(0);
            self.session_env(&mut cmd);
            let child = cmd
                .spawn()
                .map_err(|e| format!("Cannot run grimblast: {e}"))?;
            let mut group = Group(child.id());
            let out = child
                .wait_with_output()
                .await
                .map_err(|e| format!("Cannot run grimblast: {e}"))?;
            group.0 = None;
            match out.status.code() {
                Some(0) => Ok(Captured::Taken),
                Some(1) if cancelled(&out.stderr) => Ok(Captured::Cancelled),
                _ => Err(failure("grimblast", out.status, &out.stderr)),
            }
        })
    }

    fn copy<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let file = std::fs::File::open(path)
                .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
            let mut cmd = self.launched(&[&self.copy, "--type", "image/png"]);
            cmd.stdin(file).kill_on_drop(true);
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("Cannot run wl-copy: {e}"))?;
            // wl-copy reads the image, then forks to serve the clipboard:
            // the process started here exits once it has the image. Only
            // its status is waited for: the child it leaves serving may
            // hold on to any pipe given to it.
            let status = tokio::time::timeout(COPY_TIMEOUT, child.wait())
                .await
                .map_err(|_| "wl-copy did not take the image in time".to_owned())?
                .map_err(|e| format!("wl-copy: {e}"))?;
            if status.success() {
                Ok(())
            } else {
                Err(failure("wl-copy", status, &[]))
            }
        })
    }

    fn copy_file<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let uri = format!("{}\r\n", file_uri(path));
            let mut cmd = self.launched(&[&self.copy, "--type", "text/uri-list", &uri]);
            cmd.kill_on_drop(true);
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("Cannot run wl-copy: {e}"))?;
            // As `copy`: it forks to serve the clipboard once it has it.
            let status = tokio::time::timeout(COPY_TIMEOUT, child.wait())
                .await
                .map_err(|_| "wl-copy did not take the file in time".to_owned())?
                .map_err(|e| format!("wl-copy: {e}"))?;
            if status.success() {
                Ok(())
            } else {
                Err(failure("wl-copy", status, &[]))
            }
        })
    }

    fn open(&self, path: &Path) -> Result<(), String> {
        let path = path.to_string_lossy();
        let mut child = self
            .launched(&[&self.open, &path])
            .spawn()
            .map_err(|e| format!("Cannot run xdg-open: {e}"))?;
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
        Ok(())
    }

    fn show_in_folder<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            // The file manager selects the file, if it can; else the folder
            // opens with xdg-open.
            let uri = file_uri(path);
            let shown = tokio::time::timeout(SHOW_TIMEOUT, async {
                let conn = zbus::Connection::session().await?;
                conn.call_method(
                    Some("org.freedesktop.FileManager1"),
                    "/org/freedesktop/FileManager1",
                    Some("org.freedesktop.FileManager1"),
                    "ShowItems",
                    &(vec![uri.as_str()], ""),
                )
                .await
                .map(|_| ())
            })
            .await;
            match shown {
                Ok(Ok(())) => Ok(()),
                Ok(Err(err)) => {
                    tracing::info!("no file manager to show {} ({err})", path.display());
                    self.open(path.parent().unwrap_or(Path::new("/")))
                }
                Err(_) => Err("The file manager did not answer.".into()),
            }
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TakeParams {
    target: Target,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendParams {
    shot: u32,
    agent: Option<String>,
    project: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CancelParams {
    shot: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShareParams {
    shot: u32,
    app: String,
    target: String,
}

pub fn register(registry: &mut Registry, service: Arc<Screenshots>) {
    let s = service.clone();
    registry.register("screenshot.take", move |p: TakeParams| {
        let s = s.clone();
        async move {
            s.take(p.target)?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
    let s = service.clone();
    registry.register("screenshot.send", move |p: SendParams| {
        let s = s.clone();
        async move {
            let to = match (p.agent, p.project) {
                (Some(agent), None) => SendTo::Agent(agent),
                (None, Some(project)) => SendTo::Project(project),
                _ => {
                    return Err(RpcError::invalid_params(
                        "give exactly one of agent and project",
                    ))
                }
            };
            s.send(p.shot, to).await?;
            Ok::<Value, RpcError>(Value::Null)
        }
    });
    let s = service.clone();
    registry.register("screenshot.share", move |p: ShareParams| {
        let s = s.clone();
        async move { s.share(p.shot, &p.app, &p.target).await }
    });
    registry.register("screenshot.cancel", move |p: CancelParams| {
        let s = service.clone();
        async move {
            s.cancel(p.shot)?;
            Ok::<Value, RpcError>(Value::Null)
        }
    });
}

#[cfg(test)]
mod tests;
