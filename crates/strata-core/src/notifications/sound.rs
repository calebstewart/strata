//! Notification sounds (#387) and strata's own event sounds (#420): which
//! sound a notification gets, if any, and playing it without holding up the
//! router.
//!
//! **When.** The router asks for a sound only when a notification would
//! newly toast ([`super::Notifications::notify`]): the toast rules decide,
//! with the lock set aside (unless `whileLocked` is off) and, if
//! `whileSharing` is on, the screencast too. So focus mode, app rules, `tray`
//! and low urgency are silent, and so is a replacement whose toast is still
//! up (a progress bar), a quiet update, and any replacement while locked.
//!
//! **Which** ([`choose`]): the first step that applies decides.
//!
//! 1. The app asks for silence: fdo `suppress-sound`, portal `"silent"`.
//! 2. The user's `silent` rule for the app (config or stored).
//! 3. The app names a sound: fdo `sound-file` ([`open_file`]), else
//!    `sound-name` (in the theme), or a portal file-descriptor sound. One
//!    that cannot be played falls back to step 6's sound.
//! 4. Portal `"default"`: the app wants the shell's sound, so step 5 is
//!    skipped.
//! 5. The app is in `selfSounding` (it plays its own sounds): silence.
//! 6. Urgency and source: `critical`, `agent` (`normal` if unset), else
//!    `normal`. None for a transient notification (an OSD) unless critical.
//!
//! **Feedback** ([`feedback`]): a sound for something the user just did
//! (a screenshot, plugging in), not for a notification. It follows
//! `enable`, `whileLocked`, `whileSharing` and the lid as notification
//! sounds do, and its event's switch, but not focus mode or app rules.
//!
//! **Agent turns** ([`turn`]): a hosted agent's turn that ran at least
//! `longTurn` and ended (done, or failed) while the user was not in its
//! agent window (#421). It follows `enable`, `whileLocked`, `whileSharing`,
//! the lid, its event's switch and focus mode (only the focused project's
//! agents), and is a normal sound for the burst rules.
//!
//! **Playing** ([`Player`]): `pw-play` reads the sound on its stdin, from a
//! file strata-core opened and checked itself, so the player never opens a
//! path a sender chose. One plays at a time ([`Limiter`]): a critical sound
//! cuts any other short (but not another critical one within [`GAP`]); a
//! normal one cuts feedback short, and is dropped while a notification
//! sound plays or within [`GAP`] of the last; feedback never cuts a
//! notification sound, is dropped while one plays, and only keeps
//! [`FEEDBACK_GAP`] from the last feedback (it does not start [`GAP`]).
//! One sound of each kind waits for the player, so a burst cannot crowd
//! out a critical one; a feedback sound is taken last, and never waits for
//! one playing to end. Lookups run on the blocking pool, given
//! [`RESOLVE_MAX`]: a hung mount never holds up the runtime. A player still
//! running after [`PLAY_MAX`] is killed. With the lid shut and nothing
//! docked, nothing plays (`away`, from logind).
//!
//! **Theme** ([`find`]): the freedesktop sound theme spec's lookup, in
//! `$XDG_DATA_HOME/sounds`, `$XDG_DATA_DIRS/*/sounds`, the theme package's
//! directory, then the bundled fallback (sound-theme-freedesktop), both from
//! the home-manager module.

use std::collections::BTreeSet;
use std::fs::File;
use std::future::Future;
use std::io::{Seek, SeekFrom};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::Instant;

use super::{store, Incoming, Rule, Source, Urgency};

/// The largest sound file played: several seconds of vorbis.
pub const FILE_MAX: u64 = 1024 * 1024;
/// The least time between the starts of two sounds that are not critical.
pub const GAP: Duration = Duration::from_millis(1500);
/// The least time between the starts of two feedback sounds: two
/// screenshots in a row both sound, a held key does not stutter.
pub const FEEDBACK_GAP: Duration = Duration::from_millis(150);
/// How long a player may run before it is killed.
pub const PLAY_MAX: Duration = Duration::from_secs(10);
/// The longest a sound's lookup may take before it is skipped.
const RESOLVE_MAX: Duration = Duration::from_secs(2);
/// How deep a theme's `Inherits` are followed.
const INHERITS_MAX: usize = 8;
/// Longest `sound-name` and `sound-file` kept.
pub const NAME_MAX: usize = 255;
pub const PATH_MAX: usize = 4096;

/// What a notification said about its sound.
#[derive(Debug, Clone, Default)]
pub enum Hint {
    /// Nothing: strata decides.
    #[default]
    Unset,
    /// No sound (fdo `suppress-sound`, portal `"silent"`).
    Silent,
    /// The shell's sound (portal `"default"`).
    Default,
    /// fdo `sound-file` and `sound-name`, as sent (checked when played).
    Named {
        file: Option<String>,
        name: Option<String>,
    },
    /// A portal file-descriptor sound, already checked ([`checked_fd`]).
    Fd(Arc<OwnedFd>),
}

impl Hint {
    /// From fdo hints: `suppress-sound` wins, then `sound-file` and
    /// `sound-name`.
    pub fn fdo(suppress: bool, file: Option<String>, name: Option<String>) -> Self {
        if suppress {
            return Self::Silent;
        }
        let file = file.filter(|f| !f.is_empty() && f.len() <= PATH_MAX);
        let name = name.filter(|n| valid_name(n));
        if file.is_none() && name.is_none() {
            return Self::Unset;
        }
        Self::Named { file, name }
    }
}

/// A theme sound name: what an icon name may be, so no `/` or `..`.
pub fn valid_name(name: &str) -> bool {
    super::image::icon_name(name).is_some() && name.len() <= NAME_MAX
}

/// A theme's `Directories` entry: names joined by `/` (`stereo/alert`, as
/// COSMIC and Pop list), so no `..`, leading `/` or empty part.
fn valid_dir(dir: &str) -> bool {
    dir.len() <= NAME_MAX && dir.split('/').all(valid_name)
}

/// The router's sound settings (`notifications.sound` in the config).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub enable: bool,
    pub while_locked: bool,
    pub while_sharing: bool,
    pub normal: String,
    pub critical: String,
    /// `None`: `normal`.
    pub agent: Option<String>,
    /// How long a hosted agent's turn must run before its end sounds
    /// ([`turn`]).
    pub long_turn: Duration,
    /// Apps that play their own sounds, as rule keys.
    pub self_sounding: BTreeSet<String>,
    /// strata's own events (#420).
    pub events: crate::config::SoundEvents,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enable: true,
            while_locked: true,
            while_sharing: false,
            normal: "message-new-instant".into(),
            critical: "dialog-warning".into(),
            agent: Some("message-attention".into()),
            long_turn: Duration::from_secs(30),
            self_sounding: BTreeSet::new(),
            events: crate::config::SoundEvents::default(),
        }
    }
}

impl Settings {
    pub fn from_config(c: &crate::config::SoundConfig) -> Self {
        Self {
            enable: c.enable,
            while_locked: c.while_locked,
            while_sharing: c.while_sharing,
            normal: c.normal.clone(),
            critical: c.critical.clone(),
            agent: c.agent.clone(),
            long_turn: Duration::from_secs(c.long_turn),
            self_sounding: c
                .self_sounding
                .iter()
                .map(|a| a.trim())
                .filter(|a| !a.is_empty())
                .map(store::rule_key)
                .collect(),
            events: c.events.clone(),
        }
    }

    /// An event's setting.
    pub fn event(&self, event: Event) -> &crate::config::EventSound {
        let e = &self.events;
        match event {
            Event::Screenshot => &e.screenshot,
            Event::PowerPlug => &e.power_plug,
            Event::PowerUnplug => &e.power_unplug,
            Event::BatteryLow => &e.battery_low,
            Event::BatteryCritical => &e.battery_critical,
            Event::Preview => &e.preview,
            Event::Volume => &e.volume,
            Event::AgentDone => &e.agent_done,
            Event::AgentFailed => &e.agent_failed,
        }
    }

    /// The sound hint for a notification strata posts about `event` itself
    /// (the battery warnings): its name, falling back to the level's sound
    /// as any named sound does; silence when the event is switched off.
    pub fn named(&self, event: Event) -> Hint {
        let e = self.event(event);
        if !e.enable {
            return Hint::Silent;
        }
        Hint::fdo(false, None, Some(e.name.clone()))
    }

    fn plays_its_own(&self, n: &Incoming) -> bool {
        std::iter::once(n.app.as_str())
            .chain(n.desktop_entry.as_deref())
            .any(|k| self.self_sounding.contains(&store::rule_key(k)))
    }
}

/// strata's own events that have a sound (#420).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The "Screenshot taken" toast (feedback).
    Screenshot,
    /// Power plugged in or unplugged (feedback).
    PowerPlug,
    PowerUnplug,
    /// The battery warnings: notification sounds, named ([`Settings::named`]).
    BatteryLow,
    BatteryCritical,
    /// The sound level changed (#425): a sound at the new level, at each
    /// key press or once after a drag (feedback; [`super::level`]).
    Preview,
    /// The system volume changed (#422): a sound at each press of the
    /// volume keys, a held key's kept apart, or once after a drag of the
    /// overlay's slider (feedback; [`super::volume`]).
    Volume,
    /// A hosted agent's long turn ended well, or failed, while the user was
    /// elsewhere (#421; [`turn`]).
    AgentDone,
    AgentFailed,
}

/// What a sound is for, for the burst rules ([`Limiter`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    /// Something the user just did ([`feedback`]).
    Feedback,
    #[default]
    Normal,
    /// Cuts any other sound short.
    Critical,
}

/// A sound to play: the first of `fd`, `file`, then `names` (in the theme)
/// that can be.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub fd: Option<Arc<OwnedFd>>,
    pub file: Option<String>,
    pub names: Vec<String>,
    pub kind: Kind,
}

/// The feedback sound for `event`, if any, given whether the screen is
/// locked and whether a screencast runs. Focus mode does not matter: the
/// user caused it. The lid is the player's to check.
pub fn feedback(event: Event, s: &Settings, locked: bool, sharing: bool) -> Option<Request> {
    let e = s.event(event);
    let heard = s.enable
        && e.enable
        && valid_name(&e.name)
        && (!locked || s.while_locked)
        && (!sharing || s.while_sharing);
    heard.then(|| Request {
        names: vec![e.name.clone()],
        kind: Kind::Feedback,
        ..Request::default()
    })
}

/// Where the user is when a hosted agent's turn ends ([`turn`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Whereabouts {
    pub locked: bool,
    pub sharing: bool,
    /// The focused project is in focus mode.
    pub focus_mode: bool,
    /// The focused project is the agent's.
    pub its_project: bool,
    /// The focused window is its project's agent window.
    pub its_window: bool,
}

/// The sound for a hosted agent's turn that ended (`AgentDone` or
/// `AgentFailed`) after running for `ran`, if any. It sounds only for a
/// turn of at least `long_turn`, and only while the user is elsewhere: not
/// in the agent's project's agent window, or behind the lock. Focus mode
/// lets only the focused project's agents sound. The lock and a screencast
/// count as for notification sounds; app rules do not apply. A name that
/// cannot be found plays nothing: falling back to `agent`'s would say
/// "needs you".
pub fn turn(event: Event, ran: Duration, at: Whereabouts, s: &Settings) -> Option<Request> {
    let e = s.event(event);
    let on_it = at.its_window && !at.locked;
    let heard = s.enable
        && e.enable
        && valid_name(&e.name)
        && ran >= s.long_turn
        && !on_it
        && (!at.focus_mode || at.its_project)
        && (!at.locked || s.while_locked)
        && (!at.sharing || s.while_sharing);
    heard.then(|| Request {
        names: vec![e.name.clone()],
        kind: Kind::Normal,
        ..Request::default()
    })
}

/// The sound for a notification that would newly toast (see the module
/// docs), given its app's rule.
pub fn choose(n: &Incoming, rule: Option<Rule>, s: &Settings) -> Option<Request> {
    if !s.enable || matches!(n.sound, Hint::Silent) {
        return None;
    }
    // Rules are the user's word about an app's notifications only.
    let app = n.source == Source::App;
    if app && rule == Some(Rule::Silent) {
        return None;
    }
    let level = match (n.urgency, n.source) {
        (Urgency::Critical, _) => &s.critical,
        (_, Source::Agent) => s.agent.as_ref().unwrap_or(&s.normal),
        _ => &s.normal,
    };
    // A transient notification (an OSD, a passing notice) gets the level's
    // sound only when critical; one it names itself still plays.
    let quiet = n.transient && n.urgency != Urgency::Critical;
    let level: Vec<String> = Some(level.clone())
        .filter(|l| !quiet && valid_name(l))
        .into_iter()
        .collect();
    let mut request = Request {
        kind: if n.urgency == Urgency::Critical {
            Kind::Critical
        } else {
            Kind::Normal
        },
        ..Request::default()
    };
    match &n.sound {
        Hint::Silent => return None,
        Hint::Named { file, name } => {
            request.file = file.clone();
            request.names = name.iter().cloned().chain(level).collect();
        }
        Hint::Fd(fd) => {
            request.fd = Some(fd.clone());
            request.names = level;
        }
        Hint::Default => request.names = level,
        Hint::Unset => {
            if app && s.plays_its_own(n) {
                return None;
            }
            request.names = level;
        }
    }
    (request.fd.is_some() || request.file.is_some() || !request.names.is_empty()).then_some(request)
}

/// Where the router sends its sounds.
pub trait Chime: Send + Sync {
    fn chime(&self, request: Request);
}

/// Whether nobody is at the machine (the lid shut, nothing docked).
pub type Away = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;

/// How the player runs.
#[derive(Debug, Clone)]
pub struct PlayerConfig {
    /// The program (`pw-play`), given the sound on stdin and
    /// [`pw_play_args`] at the level of the moment.
    pub program: String,
    pub theme: String,
    /// Sound theme directories, searched in order.
    pub dirs: Vec<PathBuf>,
}

impl PlayerConfig {
    pub fn from_config(c: &crate::config::SoundConfig) -> Self {
        Self {
            program: c.player.clone(),
            theme: c.theme.clone(),
            dirs: theme_dirs(
                std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
                std::env::var_os("HOME").map(PathBuf::from),
                std::env::var_os("XDG_DATA_DIRS"),
                &c.theme_dirs,
                c.fallback.as_deref().map(Path::new),
            ),
        }
    }
}

/// `pw-play`'s arguments: a stream at `volume`, from stdin. Notification
/// sounds carry `media.role = Notification`, which ducks media where
/// `notifications.sound.duckMedia` set up WirePlumber's role sinks (#536).
/// Feedback plays as `Accessibility`, which no role sink claims, so it goes
/// straight to the default sink and never ducks the music whose level the
/// volume keys are setting.
pub fn pw_play_args(volume: f64, kind: Kind) -> Vec<String> {
    let volume = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        1.0
    };
    vec![
        "--media-role".into(),
        match kind {
            Kind::Feedback => "Accessibility",
            Kind::Normal | Kind::Critical => "Notification",
        }
        .into(),
        "--volume".into(),
        format!("{volume:.2}"),
        "-".into(),
    ]
}

/// The sound theme directories: `$XDG_DATA_HOME/sounds` (or
/// `~/.local/share/sounds`), each of `$XDG_DATA_DIRS` (or `/usr/local/share`
/// and `/usr/share`) with `/sounds`, then the absolute ones of `extra`, then
/// `fallback`.
pub fn theme_dirs(
    data_home: Option<PathBuf>,
    home: Option<PathBuf>,
    data_dirs: Option<std::ffi::OsString>,
    extra: &[String],
    fallback: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    match data_home.filter(|p| p.is_absolute()) {
        Some(d) => dirs.push(d.join("sounds")),
        None => dirs.extend(home.map(|h| h.join(".local/share/sounds"))),
    }
    let data_dirs = data_dirs
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(
        std::env::split_paths(&data_dirs)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("sounds")),
    );
    dirs.extend(extra.iter().map(PathBuf::from).filter(|p| p.is_absolute()));
    dirs.extend(fallback.map(Path::to_path_buf));
    let mut seen = BTreeSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

/// A theme's `index.theme`, from the first directory that has one:
/// `(Inherits, Directories)`; `None` if none has one.
fn index(theme: &str, dirs: &[PathBuf]) -> Option<(Vec<String>, Vec<String>)> {
    // Entries are separated by commas or spaces, as libcanberra splits both
    // keys (cosmic-sound-theme lists its directories with spaces).
    let list = |v: &str, valid: fn(&str) -> bool| -> Vec<String> {
        v.split([',', ' '])
            .map(str::trim)
            .filter(|s| valid(s))
            .map(str::to_owned)
            .collect()
    };
    for dir in dirs {
        let Ok(text) = std::fs::read_to_string(dir.join(theme).join("index.theme")) else {
            continue;
        };
        let (mut inherits, mut directories) = (Vec::new(), Vec::new());
        let mut in_theme = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_theme = line == "[Sound Theme]";
            } else if let (true, Some((key, value))) = (in_theme, line.split_once('=')) {
                match key.trim() {
                    "Inherits" => inherits = list(value, valid_name),
                    "Directories" => directories = list(value, valid_dir),
                    _ => {}
                }
            }
        }
        return Some((inherits, directories));
    }
    None
}

/// Whether `theme` is installed: some directory has its `index.theme`.
fn installed(theme: &str, dirs: &[PathBuf]) -> bool {
    valid_name(theme) && index(theme, dirs).is_some()
}

/// The themes to look in: `theme`, what it inherits (breadth first, at most
/// [`INHERITS_MAX`] deep), then `freedesktop`; each with its directories
/// (`stereo` if it lists none).
fn chain(theme: &str, dirs: &[PathBuf]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut level = vec![theme.to_owned()];
    for _ in 0..INHERITS_MAX {
        let mut next = Vec::new();
        for t in level {
            if !valid_name(&t) || out.iter().any(|(seen, _)| *seen == t) {
                continue;
            }
            let (inherits, mut directories) = index(&t, dirs).unwrap_or_default();
            if directories.is_empty() {
                directories.push("stereo".into());
            }
            out.push((t, directories));
            next.extend(inherits);
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    if !out.iter().any(|(t, _)| t == "freedesktop") {
        out.push(("freedesktop".into(), vec!["stereo".into()]));
    }
    out
}

/// A themed sound's file: `name`, then with its last `-part` dropped, and
/// so on (`message-new-instant`, `message-new`, `message`), each through
/// the theme [`chain`]: `(the theme it came from, the file)`.
pub fn find(theme: &str, name: &str, dirs: &[PathBuf]) -> Option<(String, PathBuf)> {
    if !valid_name(name) {
        return None;
    }
    let themes = chain(theme, dirs);
    let mut variant = name;
    loop {
        for (t, directories) in &themes {
            for dir in dirs {
                for sub in directories {
                    for ext in ["oga", "ogg", "wav"] {
                        let path = dir.join(t).join(sub).join(format!("{variant}.{ext}"));
                        if path.is_file() {
                            return Some((t.clone(), path));
                        }
                    }
                }
            }
        }
        variant = &variant[..variant.rfind('-')?];
    }
}

/// Opens a sound file a sender named (`sound-file`): an absolute path or a
/// `file://` URI, not under `/proc`, `/sys` or `/dev`, opened without
/// blocking (a FIFO cannot hold us up) and then checked on the open file: a
/// regular file, not empty, at most [`FILE_MAX`]. The player reads this
/// file, never the path, so swapping it after the check does nothing.
pub fn open_file(raw: &str) -> Result<File, &'static str> {
    let path = super::image::local_path(raw).ok_or("not a local absolute path")?;
    // O_PATH opens nothing: no device's open runs, no FIFO blocks. What it
    // names is checked on the handle, then that same inode is opened for
    // reading through /proc, so no rename or symlink in between matters.
    let handle = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH)
        .open(&path)
        .map_err(|_| "cannot open")?;
    let meta = handle.metadata().map_err(|_| "cannot stat")?;
    if !meta.is_file() {
        return Err("not a regular file");
    }
    if meta.len() == 0 || meta.len() > FILE_MAX {
        return Err("empty or too big");
    }
    let by_fd = format!("/proc/self/fd/{}", handle.as_raw_fd());
    let real = std::fs::read_link(&by_fd).map_err(|_| "cannot resolve")?;
    if ["/proc", "/sys", "/dev"]
        .iter()
        .any(|d| real.starts_with(d))
    {
        return Err("a special file system");
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(&by_fd)
        .map_err(|_| "cannot open")?;
    let opened = file.metadata().map_err(|_| "cannot stat")?;
    if (opened.dev(), opened.ino()) != (meta.dev(), meta.ino()) {
        return Err("changed while opened");
    }
    checked(file)
}

/// A file checked as [`open_file`] says, rewound.
fn checked(mut file: File) -> Result<File, &'static str> {
    let meta = file.metadata().map_err(|_| "cannot stat")?;
    if !meta.is_file() {
        return Err("not a regular file");
    }
    if meta.len() == 0 || meta.len() > FILE_MAX {
        return Err("empty or too big");
    }
    file.seek(SeekFrom::Start(0)).map_err(|_| "cannot seek")?;
    Ok(file)
}

/// A portal file-descriptor sound, if it is a regular file (a sealed memfd
/// is one) no bigger than [`FILE_MAX`]: a copy of the descriptor to keep.
pub fn checked_fd(fd: &impl AsFd) -> Option<Arc<OwnedFd>> {
    let owned = fd.as_fd().try_clone_to_owned().ok()?;
    let file = checked(File::from(owned)).ok()?;
    Some(Arc::new(file.into()))
}

/// What the player should do with a sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    Play,
    /// Play it, cutting the one playing short.
    Preempt,
    Drop,
}

/// The burst rules (see the module docs).
#[derive(Debug, Default)]
pub struct Limiter {
    /// The last notification sound's start (normal or critical).
    last: Option<Instant>,
    last_critical: Option<Instant>,
    last_feedback: Option<Instant>,
}

impl Limiter {
    /// Whether a sound of `kind` plays, given what is `playing` (`None`:
    /// nothing). A critical sound cuts in, but not on another critical one
    /// within [`GAP`]. A normal one cuts feedback short, and otherwise
    /// waits for silence and [`GAP`] since the last notification sound.
    /// Feedback never cuts a notification sound, and keeps [`FEEDBACK_GAP`]
    /// from the last feedback, which it may cut short.
    pub fn admit(&self, now: Instant, kind: Kind, playing: Option<Kind>) -> Admit {
        let within = |t: Option<Instant>, gap| t.is_some_and(|l| now.duration_since(l) < gap);
        let start = |playing: Option<Kind>| match playing {
            Some(_) => Admit::Preempt,
            None => Admit::Play,
        };
        match kind {
            Kind::Critical if within(self.last_critical, GAP) => Admit::Drop,
            Kind::Critical => start(playing),
            Kind::Normal => match playing {
                Some(Kind::Normal | Kind::Critical) => Admit::Drop,
                _ if within(self.last, GAP) => Admit::Drop,
                p => start(p),
            },
            Kind::Feedback => match playing {
                Some(Kind::Normal | Kind::Critical) => Admit::Drop,
                _ if within(self.last_feedback, FEEDBACK_GAP) => Admit::Drop,
                p => start(p),
            },
        }
    }

    pub fn started(&mut self, now: Instant, kind: Kind) {
        match kind {
            Kind::Critical => {
                self.last = Some(now);
                self.last_critical = Some(now);
            }
            Kind::Normal => self.last = Some(now),
            Kind::Feedback => self.last_feedback = Some(now),
        }
    }
}

/// The sound player: a task fed by [`Chime::chime`], which never waits.
pub struct Player {
    shared: Arc<Shared>,
}

/// What waits for the player task: one sound of each kind, the first
/// (a burst sounds once anyway), so a critical one is never crowded out.
/// Feedback is the newest, taken last; it is judged as soon as it is taken,
/// so it never waits for a sound to end.
#[derive(Default)]
struct Slots {
    critical: Option<Request>,
    normal: Option<Request>,
    feedback: Option<Request>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    slots: std::sync::Mutex<Slots>,
    wake: tokio::sync::Notify,
}

impl Shared {
    fn slots(&self) -> std::sync::MutexGuard<'_, Slots> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The next sound, critical first; `None` once the player is gone.
    async fn next(&self) -> Option<Request> {
        loop {
            {
                let mut slots = self.slots();
                let next = slots.critical.take();
                if let Some(r) = next
                    .or_else(|| slots.normal.take())
                    .or_else(|| slots.feedback.take())
                {
                    return Some(r);
                }
                if slots.closed {
                    return None;
                }
            }
            // A wake before this keeps its permit, so none is missed.
            self.wake.notified().await;
        }
    }
}

impl Chime for Player {
    fn chime(&self, request: Request) {
        {
            let mut slots = self.shared.slots();
            match request.kind {
                Kind::Critical => {
                    slots.critical.get_or_insert(request);
                }
                Kind::Normal => {
                    slots.normal.get_or_insert(request);
                }
                Kind::Feedback => slots.feedback = Some(request),
            }
        }
        self.shared.wake.notify_one();
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.slots().closed = true;
        self.shared.wake.notify_one();
    }
}

impl Player {
    /// A player at `level`'s level of the moment, silent while it is
    /// muted.
    pub fn start(
        config: PlayerConfig,
        away: Away,
        level: tokio::sync::watch::Receiver<super::level::Setting>,
    ) -> Self {
        let shared = Arc::new(Shared::default());
        tokio::spawn(run(shared.clone(), Arc::new(config), away, level));
        Self { shared }
    }
}

/// One player process, as far as the player task needs to know.
struct Playing {
    done: tokio::task::JoinHandle<()>,
    kill: Option<oneshot::Sender<()>>,
    kind: Kind,
}

impl Playing {
    fn running(&self) -> bool {
        !self.done.is_finished()
    }
}

/// The sound's input: the first of the request's sounds that can be had.
/// With it, the theme a themed sound came from, if not the configured
/// theme though that is installed (it has none of the names).
fn resolve(request: &Request, config: &PlayerConfig) -> (Option<File>, Option<String>) {
    if let Some(fd) = &request.fd {
        match fd.try_clone().map(File::from).map(checked) {
            Ok(Ok(file)) => return (Some(file), None),
            _ => tracing::debug!("notification sound: the portal's file is gone"),
        }
    }
    if let Some(raw) = &request.file {
        match open_file(raw) {
            Ok(file) => return (Some(file), None),
            Err(why) => tracing::debug!("notification sound file {raw:?} refused: {why}"),
        }
    }
    let found = request.names.iter().find_map(|name| {
        let (theme, path) = find(&config.theme, name, &config.dirs)?;
        match open_file(&path.to_string_lossy()) {
            Ok(file) => Some((theme, file)),
            Err(why) => {
                tracing::debug!("theme sound {} refused: {why}", path.display());
                None
            }
        }
    });
    match found {
        Some((theme, file)) => {
            let other =
                (theme != config.theme && installed(&config.theme, &config.dirs)).then_some(theme);
            (Some(file), other)
        }
        None => (None, None),
    }
}

async fn run(
    shared: Arc<Shared>,
    config: Arc<PlayerConfig>,
    away: Away,
    mut level: tokio::sync::watch::Receiver<super::level::Setting>,
) {
    let mut limiter = Limiter::default();
    let mut playing: Option<Playing> = None;
    let mut warned = false;
    let mut missing: BTreeSet<String> = BTreeSet::new();
    let mut elsewhere: BTreeSet<String> = BTreeSet::new();
    // A lookup that ran over [`RESOLVE_MAX`] (a hung mount): none starts
    // until it returns, so at most one thread is ever stuck.
    let mut stuck: Option<tokio::task::JoinHandle<(Option<File>, Option<String>)>> = None;
    loop {
        // Muting cuts short the sound that is playing, as well as the next.
        let request = tokio::select! {
            request = shared.next() => request,
            Ok(()) = level.changed() => {
                if level.borrow_and_update().muted {
                    if let Some(kill) = playing.as_mut().and_then(|p| p.kill.take()) {
                        let _ = kill.send(());
                    }
                }
                continue;
            }
        };
        let Some(request) = request else { break };
        let running = playing.as_ref().filter(|p| p.running()).map(|p| p.kind);
        let admit = limiter.admit(Instant::now(), request.kind, running);
        // Muted: strata's sounds only; the toasts are not this task's.
        if admit == Admit::Drop || level.borrow().muted || away().await {
            continue;
        }
        if stuck.as_ref().is_some_and(|j| !j.is_finished()) {
            continue;
        }
        // Stats and opens can block (a hung network mount); the runtime
        // has one thread, which the notification path needs.
        let mut job = {
            let (request, config) = (request.clone(), config.clone());
            tokio::task::spawn_blocking(move || resolve(&request, &config))
        };
        let input = match tokio::time::timeout(RESOLVE_MAX, &mut job).await {
            Ok(Ok((input, other))) => {
                if let Some(other) = other {
                    if elsewhere.insert(request.names.join(",")) {
                        tracing::info!(
                            "notification sound: the {:?} sound theme has none of {:?}; \
                             played from {other:?}",
                            config.theme,
                            request.names
                        );
                    }
                }
                input
            }
            Ok(Err(_)) => None,
            Err(_) => {
                tracing::warn!(
                    "notification sound: finding {:?} took over {RESOLVE_MAX:?}; skipped",
                    request
                        .file
                        .as_deref()
                        .or(request.names.first().map(String::as_str))
                );
                stuck = Some(job);
                continue;
            }
        };
        let Some(input) = input else {
            let key = request.names.join(",");
            if missing.insert(key) {
                tracing::info!(
                    "notification sound: none of {:?} in the {:?} sound theme or the fallback",
                    request.names,
                    config.theme
                );
            }
            continue;
        };
        if admit == Admit::Preempt {
            if let Some(mut p) = playing.take() {
                if let Some(kill) = p.kill.take() {
                    let _ = kill.send(());
                }
                let _ = p.done.await;
            }
        }
        // Read as it starts, so a change since the request counts.
        let volume = level.borrow().level;
        let child = tokio::process::Command::new(&config.program)
            .args(pw_play_args(volume, request.kind))
            .stdin(Stdio::from(input))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn();
        let child = match child {
            Ok(child) => child,
            Err(err) => {
                if !std::mem::replace(&mut warned, true) {
                    tracing::warn!("notification sounds: cannot run {}: {err}", config.program);
                }
                continue;
            }
        };
        limiter.started(Instant::now(), request.kind);
        playing = Some(supervise(child, config.program.clone(), request.kind));
    }
}

/// Waits for a player, killing it after [`PLAY_MAX`] or when told.
fn supervise(mut child: tokio::process::Child, program: String, kind: Kind) -> Playing {
    let (kill, killed) = oneshot::channel::<()>();
    let done = tokio::spawn(async move {
        tokio::select! {
            status = child.wait() => match status {
                Ok(s) if !s.success() => tracing::debug!("{program} exited with {s}"),
                Err(err) => tracing::debug!("{program}: {err}"),
                Ok(_) => {}
            },
            _ = tokio::time::sleep(PLAY_MAX) => {
                tracing::debug!("{program} ran over {PLAY_MAX:?}; killed");
                let _ = child.kill().await;
            }
            Ok(()) = killed => {
                let _ = child.kill().await;
            }
        }
    });
    Playing {
        done,
        kill: Some(kill),
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn n(app: &str) -> Incoming {
        Incoming {
            app: app.into(),
            summary: "hi".into(),
            ..Incoming::default()
        }
    }

    fn settings() -> Settings {
        Settings {
            self_sounding: ["discord", "com.slack.slack"]
                .into_iter()
                .map(String::from)
                .collect(),
            ..Settings::default()
        }
    }

    fn names(r: Option<Request>) -> Option<Vec<String>> {
        r.map(|r| r.names)
    }

    #[test]
    fn the_ladder() {
        let s = settings();
        // 6: urgency.
        assert_eq!(
            names(choose(&n("notify-send"), None, &s)),
            Some(vec!["message-new-instant".into()])
        );
        let critical = Incoming {
            urgency: Urgency::Critical,
            ..n("strata")
        };
        let r = choose(&critical, None, &s).unwrap();
        assert_eq!(r.names, ["dialog-warning"]);
        assert_eq!(r.kind, Kind::Critical);
        let agent = Incoming {
            source: Source::Agent,
            ..n("strata agents")
        };
        assert_eq!(
            names(choose(&agent, None, &s)),
            Some(vec!["message-attention".into()])
        );
        let unset = Settings {
            agent: None,
            ..settings()
        };
        assert_eq!(
            names(choose(&agent, None, &unset)),
            Some(vec!["message-new-instant".into()])
        );
        let own = Settings {
            agent: Some("bell".into()),
            ..settings()
        };
        assert_eq!(names(choose(&agent, None, &own)), Some(vec!["bell".into()]));

        // 5: plays its own, by name or desktop entry, in any case.
        assert!(choose(&n("Discord"), None, &s).is_none());
        let slack = Incoming {
            desktop_entry: Some("com.slack.Slack".into()),
            ..n("Slack")
        };
        assert!(choose(&slack, None, &s).is_none());
        // Only apps: an agent is never "self-sounding".
        let agent_named = Incoming {
            source: Source::Agent,
            ..n("discord")
        };
        assert!(choose(&agent_named, None, &s).is_some());

        // 4: portal default beats 5.
        let portal = Incoming {
            sound: Hint::Default,
            ..slack.clone()
        };
        assert_eq!(
            names(choose(&portal, None, &s)),
            Some(vec!["message-new-instant".into()])
        );

        // 3: a named sound beats 5, and falls back to the level's.
        let named = Incoming {
            sound: Hint::fdo(false, None, Some("complete".into())),
            ..n("discord")
        };
        assert_eq!(
            names(choose(&named, None, &s)),
            Some(vec!["complete".into(), "message-new-instant".into()])
        );
        let file = Incoming {
            sound: Hint::fdo(false, Some("/tmp/x.oga".into()), None),
            ..n("x")
        };
        assert_eq!(
            choose(&file, None, &s).unwrap().file.as_deref(),
            Some("/tmp/x.oga")
        );

        // 2: the user's silence beats 3 and 4, for apps only.
        assert!(choose(&named, Some(Rule::Silent), &s).is_none());
        assert!(choose(&portal, Some(Rule::Silent), &s).is_none());
        assert!(choose(&agent, Some(Rule::Silent), &s).is_some());

        // 1: the app's silence beats everything.
        let quiet = Incoming {
            sound: Hint::fdo(true, None, Some("complete".into())),
            ..n("x")
        };
        assert!(choose(&quiet, None, &s).is_none());
        let silent = Incoming {
            sound: Hint::Silent,
            ..n("x")
        };
        assert!(choose(&silent, None, &s).is_none());

        // Transient: the level's sound only when critical; a named one plays.
        let osd = Incoming {
            transient: true,
            ..n("volume")
        };
        assert!(choose(&osd, None, &s).is_none());
        let osd_named = Incoming {
            sound: Hint::fdo(false, None, Some("bell".into())),
            ..osd.clone()
        };
        assert_eq!(
            names(choose(&osd_named, None, &s)),
            Some(vec!["bell".into()])
        );
        let osd_critical = Incoming {
            urgency: Urgency::Critical,
            ..osd.clone()
        };
        assert!(choose(&osd_critical, None, &s).is_some());

        // Off is off.
        let off = Settings {
            enable: false,
            ..settings()
        };
        assert!(choose(&n("x"), None, &off).is_none());
        // No level sound and nothing named: nothing to play.
        let unnamed = Settings {
            normal: String::new(),
            ..settings()
        };
        assert!(choose(&n("x"), None, &unnamed).is_none());
    }

    #[test]
    fn fdo_hints() {
        assert!(matches!(Hint::fdo(false, None, None), Hint::Unset));
        assert!(matches!(
            Hint::fdo(true, Some("/a".into()), None),
            Hint::Silent
        ));
        // Names that could leave the theme are dropped.
        for bad in ["../x", "a/b", ".hidden", ""] {
            assert!(matches!(
                Hint::fdo(false, None, Some(bad.into())),
                Hint::Unset
            ));
        }
        assert!(matches!(
            Hint::fdo(false, Some("x".repeat(PATH_MAX + 1)), None),
            Hint::Unset
        ));
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn theme_lookup() {
        let tmp = tempfile::tempdir().unwrap();
        let user = tmp.path().join("user");
        let system = tmp.path().join("system");
        let fallback = tmp.path().join("fallback");
        write(
            &user.join("mine/index.theme"),
            "[Sound Theme]\nName=Mine\nInherits=parent\nDirectories=stereo\n",
        );
        write(&user.join("mine/stereo/bell.oga"), "x");
        write(
            &system.join("parent/index.theme"),
            "[Sound Theme]\nInherits=mine\nDirectories=stereo,5.1\n",
        );
        write(&system.join("parent/5.1/complete.ogg"), "x");
        write(&fallback.join("freedesktop/stereo/message.oga"), "x");
        write(&fallback.join("freedesktop/stereo/dialog-warning.oga"), "x");
        let dirs = vec![user.clone(), system.clone(), fallback.clone()];

        assert_eq!(
            find("mine", "bell", &dirs).map(|(_, p)| p),
            Some(user.join("mine/stereo/bell.oga"))
        );
        // Inherited, in another listed directory (and a cycle back).
        assert_eq!(
            find("mine", "complete", &dirs).map(|(_, p)| p),
            Some(system.join("parent/5.1/complete.ogg"))
        );
        // freedesktop last, and the dash fallback.
        assert_eq!(
            find("mine", "message-new-instant", &dirs).map(|(_, p)| p),
            Some(fallback.join("freedesktop/stereo/message.oga"))
        );
        assert_eq!(
            find("none-such", "dialog-warning", &dirs).map(|(_, p)| p),
            Some(fallback.join("freedesktop/stereo/dialog-warning.oga"))
        );
        assert_eq!(find("mine", "camera-shutter", &dirs).map(|(_, p)| p), None);
        assert_eq!(
            find("mine", "../mine/stereo/bell", &dirs).map(|(_, p)| p),
            None
        );
        assert_eq!(find("../user/mine", "bell", &dirs).map(|(_, p)| p), None);
    }

    #[test]
    fn subfolder_directories() {
        // Laid out like COSMIC and Pop: sounds only under `stereo/<kind>`.
        let tmp = tempfile::tempdir().unwrap();
        let sys = tmp.path().to_path_buf();
        write(
            &sys.join("cosmic/index.theme"),
            "[Sound Theme]\nName=COSMIC\nInherits=freedesktop\n\
             Directories=stereo/alert, stereo/action,stereo/notification,\
             /etc,stereo/../../x,stereo//x,stereo/,./x\n",
        );
        write(&sys.join("cosmic/stereo/notification/message.oga"), "x");
        write(&sys.join("cosmic/stereo/alert/dialog-warning.oga"), "x");
        write(&sys.join("freedesktop/stereo/message.oga"), "x");
        write(&sys.join("freedesktop/stereo/bell.oga"), "x");
        let dirs = vec![sys.clone()];

        assert_eq!(
            index("cosmic", &dirs).unwrap().1,
            ["stereo/alert", "stereo/action", "stereo/notification"]
        );
        assert_eq!(
            find("cosmic", "message-new-instant", &dirs),
            Some((
                "cosmic".into(),
                sys.join("cosmic/stereo/notification/message.oga")
            ))
        );
        assert_eq!(
            find("cosmic", "dialog-warning", &dirs),
            Some((
                "cosmic".into(),
                sys.join("cosmic/stereo/alert/dialog-warning.oga")
            ))
        );
        assert_eq!(
            find("cosmic", "bell", &dirs),
            Some((
                "freedesktop".into(),
                sys.join("freedesktop/stereo/bell.oga")
            ))
        );

        // The resolver says when an installed theme had none of the names.
        let config = |theme: &str| PlayerConfig {
            program: "true".into(),
            theme: theme.into(),
            dirs: dirs.clone(),
        };
        let names = |n: &[&str]| Request {
            names: n.iter().map(|s| s.to_string()).collect(),
            ..Request::default()
        };
        let (file, other) = resolve(&names(&["message"]), &config("cosmic"));
        assert!(file.is_some());
        assert_eq!(other, None);
        let (file, other) = resolve(&names(&["bell"]), &config("cosmic"));
        assert!(file.is_some());
        assert_eq!(other.as_deref(), Some("freedesktop"));
        // Not installed: no theme was found, so nothing to say.
        let (file, other) = resolve(&names(&["bell"]), &config("none-such"));
        assert!(file.is_some());
        assert_eq!(other, None);
        let (file, other) = resolve(&names(&["camera-shutter"]), &config("cosmic"));
        assert!(file.is_none());
        assert_eq!(other, None);
    }

    #[test]
    fn space_separated_lists() {
        // The index nixpkgs' cosmic-sound-theme 1.12.0 ships: spaces, no
        // commas. libcanberra splits both keys on either.
        let tmp = tempfile::tempdir().unwrap();
        let sys = tmp.path().to_path_buf();
        write(
            &sys.join("COSMIC/index.theme"),
            "[Sound Theme]\nName=COSMIC\nComment=The COSMIC Sound Theme\n\
             Directories=stereo/alert stereo/action stereo/notification\n\n\
             [stereo/alert]\nContext=Alert\nOutputProfile=stereo\n",
        );
        write(&sys.join("COSMIC/stereo/notification/message.oga"), "x");
        write(&sys.join("COSMIC/stereo/action/bell.oga"), "x");
        write(&sys.join("freedesktop/stereo/message.oga"), "x");
        let dirs = vec![sys.clone()];

        assert_eq!(
            index("COSMIC", &dirs).unwrap().1,
            ["stereo/alert", "stereo/action", "stereo/notification"]
        );
        assert_eq!(
            find("COSMIC", "message-new-instant", &dirs),
            Some((
                "COSMIC".into(),
                sys.join("COSMIC/stereo/notification/message.oga")
            ))
        );

        // Mixed separators, in both keys; the hostile entries still go.
        write(
            &sys.join("mixed/index.theme"),
            "[Sound Theme]\nInherits=COSMIC other, third ,../x\n\
             Directories=stereo, 5.1  stereo/alert ,/etc stereo/../x stereo//x ./x\n",
        );
        assert_eq!(
            index("mixed", &dirs).unwrap(),
            (
                vec!["COSMIC".to_owned(), "other".into(), "third".into()],
                vec!["stereo".to_owned(), "5.1".into(), "stereo/alert".into()]
            )
        );
        assert_eq!(
            find("mixed", "bell", &dirs),
            Some(("COSMIC".into(), sys.join("COSMIC/stereo/action/bell.oga")))
        );
    }

    #[test]
    fn theme_directories() {
        let dirs = theme_dirs(
            Some("/home/u/.data".into()),
            Some("/home/u".into()),
            Some("/a/share:relative:/b/share:/a/share".into()),
            &[
                "/nix/store/p/share/sounds".into(),
                "relative".into(),
                "/a/share/sounds".into(),
            ],
            Some(Path::new("/nix/store/x/share/sounds")),
        );
        assert_eq!(
            dirs,
            [
                "/home/u/.data/sounds",
                "/a/share/sounds",
                "/b/share/sounds",
                "/nix/store/p/share/sounds",
                "/nix/store/x/share/sounds"
            ]
            .map(PathBuf::from)
        );
        let dirs = theme_dirs(None, Some("/home/u".into()), None, &[], None);
        assert_eq!(
            dirs,
            [
                "/home/u/.local/share/sounds",
                "/usr/local/share/sounds",
                "/usr/share/sounds"
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn sound_files_are_checked() {
        let tmp = tempfile::tempdir().unwrap();
        let ok = tmp.path().join("ok sound.oga");
        std::fs::write(&ok, "x").unwrap();
        assert!(open_file(ok.to_str().unwrap()).is_ok());
        let url = format!("file://{}", tmp.path().join("ok%20sound.oga").display());
        assert!(open_file(&url).is_ok(), "{url}");

        let big = tmp.path().join("big.oga");
        std::fs::write(&big, vec![0u8; FILE_MAX as usize + 1]).unwrap();
        let empty = tmp.path().join("empty.oga");
        std::fs::write(&empty, "").unwrap();
        let fifo = tmp.path().join("fifo.oga");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let link = tmp.path().join("zero.oga");
        std::os::unix::fs::symlink("/dev/zero", &link).unwrap();
        let unreadable = tmp.path().join("secret.oga");
        std::fs::write(&unreadable, "x").unwrap();
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();

        for bad in [
            big.to_str().unwrap(),
            empty.to_str().unwrap(),
            fifo.to_str().unwrap(),
            link.to_str().unwrap(),
            tmp.path().to_str().unwrap(),
            "relative.oga",
            "http://example.com/a.oga",
            "file://example.com/a.oga",
            "/proc/self/environ",
            "/dev/zero",
        ] {
            assert!(open_file(bad).is_err(), "{bad} was let through");
        }
        // Root reads anything; elsewhere an unreadable file is refused.
        if unsafe { libc::geteuid() } != 0 {
            assert!(open_file(unreadable.to_str().unwrap()).is_err());
        }
    }

    #[test]
    fn descriptors_are_checked() {
        let tmp = tempfile::tempdir().unwrap();
        let ok = tmp.path().join("ok.oga");
        std::fs::write(&ok, "x").unwrap();
        assert!(checked_fd(&File::open(&ok).unwrap()).is_some());
        assert!(checked_fd(&File::open(tmp.path()).unwrap()).is_none());
        let big = tmp.path().join("big.oga");
        std::fs::write(&big, vec![0u8; FILE_MAX as usize + 1]).unwrap();
        assert!(checked_fd(&File::open(&big).unwrap()).is_none());
    }

    #[test]
    fn pw_play_arguments() {
        assert_eq!(
            pw_play_args(0.8, Kind::Normal),
            ["--media-role", "Notification", "--volume", "0.80", "-"]
        );
        assert_eq!(pw_play_args(0.8, Kind::Critical)[1], "Notification");
        assert_eq!(pw_play_args(0.8, Kind::Feedback)[1], "Accessibility");
        assert_eq!(pw_play_args(3.0, Kind::Normal)[3], "1.00");
        assert_eq!(pw_play_args(f64::NAN, Kind::Normal)[3], "1.00");
    }

    #[tokio::test(start_paused = true)]
    async fn bursts() {
        use Kind::{Critical, Normal};
        let mut l = Limiter::default();
        let t = Instant::now();
        assert_eq!(l.admit(t, Normal, None), Admit::Play);
        l.started(t, Normal);
        assert_eq!(l.admit(t, Normal, Some(Normal)), Admit::Drop);
        assert_eq!(l.admit(t + GAP / 2, Normal, None), Admit::Drop);
        assert_eq!(l.admit(t + GAP, Normal, None), Admit::Play);
        assert_eq!(l.admit(t, Critical, Some(Normal)), Admit::Preempt);
        assert_eq!(l.admit(t, Critical, None), Admit::Play);
        // A critical burst sounds once per GAP too.
        l.started(t, Critical);
        assert_eq!(l.admit(t + GAP / 2, Critical, Some(Critical)), Admit::Drop);
        assert_eq!(l.admit(t + GAP / 2, Critical, None), Admit::Drop);
        assert_eq!(l.admit(t + GAP, Critical, Some(Critical)), Admit::Preempt);
    }

    #[tokio::test(start_paused = true)]
    async fn feedback_bursts() {
        use Kind::{Critical, Feedback, Normal};
        let mut l = Limiter::default();
        let t = Instant::now();
        // Feedback is not held off by a notification sound's GAP...
        l.started(t, Normal);
        assert_eq!(l.admit(t + GAP / 10, Feedback, None), Admit::Play);
        // ...but never cuts one, critical or normal.
        assert_eq!(l.admit(t, Feedback, Some(Normal)), Admit::Drop);
        assert_eq!(l.admit(t, Feedback, Some(Critical)), Admit::Drop);
        // Its own short gap, and it may cut a feedback sound after it.
        let f = t + GAP * 2;
        l.started(f, Feedback);
        assert_eq!(
            l.admit(f + FEEDBACK_GAP / 2, Feedback, Some(Feedback)),
            Admit::Drop
        );
        assert_eq!(
            l.admit(f + FEEDBACK_GAP, Feedback, Some(Feedback)),
            Admit::Preempt
        );
        assert_eq!(l.admit(f + FEEDBACK_GAP, Feedback, None), Admit::Play);
        // Feedback starts no notification GAP: a ping right after sounds,
        // cutting the feedback short, as a critical one does.
        assert_eq!(l.admit(f, Normal, Some(Feedback)), Admit::Preempt);
        assert_eq!(l.admit(f, Normal, None), Admit::Play);
        assert_eq!(l.admit(f, Critical, Some(Feedback)), Admit::Preempt);
    }

    #[test]
    fn agent_turns_sound_when_long_and_elsewhere() {
        let s = settings();
        let long = Duration::from_secs(31);
        let away = Whereabouts::default();
        let r = turn(Event::AgentDone, long, away, &s).unwrap();
        assert_eq!(r.names, ["complete"]);
        assert_eq!(r.kind, Kind::Normal);
        assert_eq!(
            names(turn(Event::AgentFailed, long, away, &s)),
            Some(vec!["dialog-error".into()])
        );
        // A short turn: silent; the threshold counts, 0 is every turn.
        assert!(turn(Event::AgentDone, Duration::from_secs(29), away, &s).is_none());
        assert!(turn(Event::AgentDone, Duration::from_secs(30), away, &s).is_some());
        let always = Settings {
            long_turn: Duration::ZERO,
            ..settings()
        };
        assert!(turn(Event::AgentDone, Duration::ZERO, away, &always).is_some());

        // In its agent window: silent. In its project elsewhere: sounds.
        let window = Whereabouts {
            its_project: true,
            its_window: true,
            ..away
        };
        assert!(turn(Event::AgentDone, long, window, &s).is_none());
        let project = Whereabouts {
            its_window: false,
            ..window
        };
        assert!(turn(Event::AgentDone, long, project, &s).is_some());
        // Behind the lock its window does not count; whileLocked does.
        let locked = Whereabouts {
            locked: true,
            ..window
        };
        assert!(turn(Event::AgentDone, long, locked, &s).is_some());
        let strict = Settings {
            while_locked: false,
            ..settings()
        };
        assert!(turn(Event::AgentDone, long, locked, &strict).is_none());

        // Focus mode: only the focused project's agents.
        let focus = Whereabouts {
            focus_mode: true,
            ..away
        };
        assert!(turn(Event::AgentDone, long, focus, &s).is_none());
        let own = Whereabouts {
            its_project: true,
            ..focus
        };
        assert!(turn(Event::AgentDone, long, own, &s).is_some());

        // A screencast, the switches.
        let sharing = Whereabouts {
            sharing: true,
            ..away
        };
        assert!(turn(Event::AgentDone, long, sharing, &s).is_none());
        let off = Settings {
            enable: false,
            ..settings()
        };
        assert!(turn(Event::AgentDone, long, away, &off).is_none());
        let mut events = crate::config::SoundEvents::default();
        events.agent_failed.enable = false;
        let failed_off = Settings {
            events,
            ..settings()
        };
        assert!(turn(Event::AgentFailed, long, away, &failed_off).is_none());
        assert!(turn(Event::AgentDone, long, away, &failed_off).is_some());
    }

    #[test]
    fn feedback_follows_the_checks_but_not_focus() {
        use crate::config::EventSound;
        let s = Settings::default();
        let r = feedback(Event::Screenshot, &s, false, false).unwrap();
        assert_eq!(r.names, ["screen-capture"]);
        assert_eq!(r.kind, Kind::Feedback);
        assert_eq!(
            names(feedback(Event::PowerPlug, &s, false, false)),
            Some(vec!["power-plug".into()])
        );
        assert_eq!(
            names(feedback(Event::PowerUnplug, &s, false, false)),
            Some(vec!["power-unplug".into()])
        );
        // whileLocked on by default, whileSharing off.
        assert!(feedback(Event::Screenshot, &s, true, false).is_some());
        assert!(feedback(Event::Screenshot, &s, false, true).is_none());
        let strict = Settings {
            while_locked: false,
            while_sharing: true,
            ..Settings::default()
        };
        assert!(feedback(Event::Screenshot, &strict, true, false).is_none());
        assert!(feedback(Event::Screenshot, &strict, false, true).is_some());
        // Off, the event off, or a name that could leave the theme.
        let off = Settings {
            enable: false,
            ..Settings::default()
        };
        assert!(feedback(Event::Screenshot, &off, false, false).is_none());
        let mut events = crate::config::SoundEvents::default();
        events.power_plug.enable = false;
        events.screenshot = EventSound {
            enable: true,
            name: "../x".into(),
        };
        let s = Settings {
            events,
            ..Settings::default()
        };
        assert!(feedback(Event::PowerPlug, &s, false, false).is_none());
        assert!(feedback(Event::Screenshot, &s, false, false).is_none());
        assert!(feedback(Event::PowerUnplug, &s, false, false).is_some());
    }

    #[test]
    fn the_volume_keys_sound_has_its_own_switch() {
        // On by default, as the preview (strata's own level) is.
        let s = Settings::default();
        assert!(feedback(Event::Volume, &s, false, false).is_some());
        assert!(feedback(Event::Preview, &s, false, false).is_some());

        // Each switch is its own.
        let mut events = crate::config::SoundEvents::default();
        events.volume.enable = false;
        let off = Settings {
            events,
            ..Settings::default()
        };
        assert!(feedback(Event::Volume, &off, false, false).is_none());
        assert!(feedback(Event::Preview, &off, false, false).is_some());
        let mut events = crate::config::SoundEvents::default();
        events.preview.enable = false;
        let on = Settings {
            events,
            ..Settings::default()
        };
        let r = feedback(Event::Volume, &on, false, false).unwrap();
        assert_eq!(r.names, ["audio-volume-change"]);
        assert_eq!(r.kind, Kind::Feedback);
        assert!(feedback(Event::Preview, &on, false, false).is_none());
        // The lock and a screencast count as for any feedback.
        assert!(feedback(Event::Volume, &on, true, false).is_some());
        assert!(feedback(Event::Volume, &on, false, true).is_none());
        let strict = Settings {
            while_locked: false,
            ..on.clone()
        };
        assert!(feedback(Event::Volume, &strict, true, false).is_none());
    }

    #[test]
    fn battery_warnings_are_named() {
        let s = Settings::default();
        assert!(matches!(
            s.named(Event::BatteryLow),
            Hint::Named { name: Some(n), file: None } if n == "battery-low"
        ));
        assert!(matches!(
            s.named(Event::BatteryCritical),
            Hint::Named { name: Some(n), .. } if n == "battery-caution"
        ));
        // A named sound falls back to the level's.
        let low = Incoming {
            sound: s.named(Event::BatteryLow),
            source: Source::System,
            ..n("Battery")
        };
        assert_eq!(
            names(choose(&low, None, &s)),
            Some(vec!["battery-low".into(), "message-new-instant".into()])
        );
        // Switched off: silent, not the plain sound.
        let mut events = crate::config::SoundEvents::default();
        events.battery_low.enable = false;
        let off = Settings {
            events,
            ..Settings::default()
        };
        assert!(matches!(off.named(Event::BatteryLow), Hint::Silent));
    }

    /// A player that writes what it was given to `log`, then sleeps. The
    /// line and its newline in one write: written apart, a critical sound
    /// could cut the player short between them, and the next line ran on
    /// ("normalcritical").
    fn script(dir: &Path, log: &Path, sleep: &str) -> PlayerConfig {
        let program = dir.join("player.sh");
        crate::test_support::write_executable(
            &program,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$(cat)\" >> '{}'\nexec sleep {sleep}\n",
                log.display()
            ),
        );
        write(&dir.join("sounds/freedesktop/stereo/message.oga"), "normal");
        write(
            &dir.join("sounds/freedesktop/stereo/dialog-warning.oga"),
            "critical",
        );
        PlayerConfig {
            program: program.to_string_lossy().into_owned(),
            theme: "freedesktop".into(),
            dirs: vec![dir.join("sounds")],
        }
    }

    async fn played(log: &Path, lines: usize) -> Vec<String> {
        for _ in 0..200 {
            let text = std::fs::read_to_string(log).unwrap_or_default();
            if text.lines().count() >= lines {
                return text.lines().map(str::to_owned).collect();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// What has played so far, for after a settle: what must not play.
    fn played_now(log: &Path) -> Vec<String> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn request(name: &str, critical: bool) -> Request {
        Request {
            names: vec![name.into()],
            kind: if critical {
                Kind::Critical
            } else {
                Kind::Normal
            },
            ..Request::default()
        }
    }

    fn feedback_request(name: &str) -> Request {
        Request {
            names: vec![name.into()],
            kind: Kind::Feedback,
            ..Request::default()
        }
    }

    /// A level of `level`, unmuted, for a player.
    fn at(level: f64) -> tokio::sync::watch::Receiver<super::super::level::Setting> {
        tokio::sync::watch::channel(super::super::level::Setting {
            level,
            muted: false,
        })
        .1
    }

    fn here() -> Away {
        Arc::new(|| Box::pin(async { false }))
    }

    #[tokio::test]
    async fn the_player_plays_one_at_a_time_and_critical_cuts_in() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("log");
        let player = Player::start(script(tmp.path(), &log, "30"), here(), at(0.8));
        player.chime(request("message-new-instant", false));
        assert_eq!(played(&log, 1).await, ["normal"]);
        // Still playing: dropped.
        player.chime(request("message-new-instant", false));
        // Critical: cuts the first short and plays.
        player.chime(request("dialog-warning", true));
        assert_eq!(played(&log, 2).await, ["normal", "critical"]);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(played_now(&log).len(), 2);
    }

    #[tokio::test]
    async fn feedback_never_cuts_a_critical_sound_and_is_not_queued() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("log");
        let config = script(tmp.path(), &log, "30");
        write(
            &tmp.path()
                .join("sounds/freedesktop/stereo/screen-capture.oga"),
            "shot",
        );
        let player = Player::start(config, here(), at(0.8));
        player.chime(request("dialog-warning", true));
        assert_eq!(played(&log, 1).await, ["critical"]);
        player.chime(feedback_request("screen-capture"));
        tokio::time::sleep(Duration::from_millis(200)).await;
        // Dropped, not waiting for the critical one to end.
        assert_eq!(played_now(&log), ["critical"]);
        drop(player);

        // Feedback first, then a normal sound cuts it short.
        let log = tmp.path().join("log2");
        let player = Player::start(script(tmp.path(), &log, "30"), here(), at(0.8));
        player.chime(feedback_request("screen-capture"));
        assert_eq!(played(&log, 1).await, ["shot"]);
        player.chime(request("message-new-instant", false));
        assert_eq!(played(&log, 2).await, ["shot", "normal"]);
    }

    #[tokio::test]
    async fn a_burst_cannot_crowd_out_a_critical_sound() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("log");
        let player = Player::start(script(tmp.path(), &log, "30"), here(), at(0.8));
        // All before the player task runs: the normal ones share one slot.
        for _ in 0..20 {
            player.chime(request("message-new-instant", false));
        }
        player.chime(request("dialog-warning", true));
        assert_eq!(played(&log, 1).await, ["critical"]);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(played_now(&log), ["critical"]);
    }

    #[tokio::test]
    async fn away_plays_nothing_and_missing_sounds_are_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("log");
        let away: Away = Arc::new(|| Box::pin(async { true }));
        let player = Player::start(script(tmp.path(), &log, "0"), away, at(0.8));
        player.chime(request("dialog-warning", true));
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!log.exists());

        let player = Player::start(script(tmp.path(), &log, "0"), here(), at(0.8));
        player.chime(request("camera-shutter", true));
        // Missing, so nothing started: the next critical one is not held off.
        tokio::time::sleep(Duration::from_millis(100)).await;
        player.chime(Request {
            file: Some("/dev/zero".into()),
            names: vec!["dialog-warning".into()],
            kind: Kind::Critical,
            ..Request::default()
        });
        assert_eq!(played(&log, 1).await, ["critical"]);
    }

    #[tokio::test]
    async fn the_player_plays_at_the_level_of_the_moment_and_not_while_muted() {
        use crate::notifications::level::Setting;
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("log");
        // Logs its arguments instead of the sound.
        let mut config = script(tmp.path(), &log, "0");
        let program = tmp.path().join("args.sh");
        crate::test_support::write_executable(
            &program,
            format!(
                "#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' \"$*\" >> '{}'\n",
                log.display()
            ),
        );
        config.program = program.to_string_lossy().into_owned();
        let (tx, rx) = tokio::sync::watch::channel(Setting {
            level: 0.8,
            muted: false,
        });
        let player = Player::start(config, here(), rx);
        player.chime(request("dialog-warning", true));
        assert_eq!(
            played(&log, 1).await,
            ["--media-role Notification --volume 0.80 -"]
        );

        tx.send_replace(Setting {
            level: 0.8,
            muted: true,
        });
        player.chime(request("dialog-warning", true));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(played_now(&log).len(), 1);

        tx.send_replace(Setting {
            level: 0.35,
            muted: false,
        });
        // Feedback: a second critical sound this soon would be a burst.
        player.chime(feedback_request("dialog-warning"));
        assert_eq!(
            played(&log, 2).await[1],
            "--media-role Accessibility --volume 0.35 -"
        );
    }

    #[tokio::test]
    async fn muting_cuts_the_playing_sound_short() {
        use crate::notifications::level::Setting;
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("log");
        let (tx, rx) = tokio::sync::watch::channel(Setting {
            level: 0.8,
            muted: false,
        });
        let player = Player::start(script(tmp.path(), &log, "30"), here(), rx);
        player.chime(request("dialog-warning", true));
        assert_eq!(played(&log, 1).await, ["critical"]);
        tx.send_replace(Setting {
            level: 0.8,
            muted: true,
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        tx.send_replace(Setting {
            level: 0.8,
            muted: false,
        });
        // Feedback never cuts a critical sound: it plays only because the
        // critical one is gone.
        player.chime(feedback_request("dialog-warning"));
        assert_eq!(played(&log, 2).await, ["critical", "critical"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stuck_player_is_killed() {
        let child = tokio::process::Command::new("sleep")
            .arg("600")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let pid = child.id().unwrap() as i32;
        let playing = supervise(child, "sleep".into(), Kind::Normal);
        assert!(playing.running());
        // The paused clock jumps to the deadline once the runtime idles.
        playing.done.await.unwrap();
        // Killed and reaped: the pid is gone.
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    }
}
