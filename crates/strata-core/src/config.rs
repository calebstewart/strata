//! The daemon's configuration, read from a JSON file the home-manager module
//! writes (`--config`). Every field has a default, so the daemon also runs
//! without one (from a checkout, or under a hand-written unit).

use std::path::Path;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    /// "strata" with `programs.strata.layout.enable`, else "hyprland" (the
    /// Hyprland config's own layout). Reported in the state stream; the
    /// compositor side of it is in the Hyprland config (nix/hm/layout.lua).
    pub layout: Layout,
    pub hyprland: HyprlandConfig,
    pub terminal: TerminalConfig,
    /// How often terminal working directories are sampled, in seconds. A
    /// `cd` produces no compositor event, so this is the only way to see it.
    pub snapshot_interval_secs: u64,
    /// Overrides the database location (default
    /// `$XDG_DATA_HOME/strata/core.sqlite`).
    pub database: Option<String>,
    pub comms: CommsConfig,
    /// The git that makes and removes hosted agents' worktrees.
    pub git: String,
    /// The `gh` whose token (`gh auth token`) the intake orchestrator's
    /// GitHub tools read with, when strata-core's environment has no
    /// `GITHUB_TOKEN` (agents::github).
    pub gh: String,
    /// The Claude Code a hand-off runs in its terminal (`claude --resume`):
    /// the one the agent host runs, when the home-manager module knows it.
    pub claude: String,
    /// The `wl-paste` (wl-clipboard) a screenshot is pasted into an agent's
    /// reply box with (agents::attachment).
    pub clipboard: String,
    /// Clipboard history (crate::clipboard): read with `clipboard`, put
    /// back with `screenshots.copy`.
    pub clipboard_history: ClipboardHistoryConfig,
    pub agent_host: AgentHostConfig,
    pub design: DesignConfig,
    pub spend: SpendConfig,
    /// `programs.strata.agents.keepAwake`: working agent sessions hold the
    /// machine up (crate::awake::agents).
    pub agents_keep_awake: AgentsKeepAwakeConfig,
    pub battery: BatteryConfig,
    pub night_light: NightLightConfig,
    /// `programs.strata.location`: where night light reckons the sun and
    /// weather is forecast for, in degrees (north and east positive), or
    /// `"geoclue"` to ask GeoClue (#431, crate::location). Nothing is
    /// fetched for weather without it and `weather.enable`.
    pub location: Option<Where>,
    pub weather: WeatherConfig,
    pub calendar: CalendarConfig,
    pub notifications: NotificationsConfig,
    pub scratch: ScratchConfig,
    pub screenshots: ScreenshotsConfig,
    pub recordings: RecordingsConfig,
    pub share: ShareConfig,
    pub capture: CaptureConfig,
    pub media: MediaConfig,
    pub polkit: PolkitConfig,
    pub bluetooth: BluetoothConfig,
    pub firmware: FirmwareConfig,
    pub drives: DrivesConfig,
    pub secrets: SecretsConfig,
    pub projects: ProjectsConfig,
    pub tiles: TilesConfig,
    /// The explicit grants of `programs.strata.permissions` (#521), in
    /// kind and key order.
    pub permissions: Vec<PermissionConfig>,
    /// The Home project's directory (every numbered workspace is Home).
    /// Default: `$HOME`, filled in by the daemon at start. `None` here
    /// (and in tests) means no Home project.
    pub home: Option<String>,
    pub remote: RemoteConfig,
    /// The theme file the home-manager module writes
    /// (`~/.config/strata/theme.json`), whose `appearance` the Settings
    /// portal serves (portal::settings). Default:
    /// `$XDG_CONFIG_HOME/strata/theme.json`, filled in by the daemon at start.
    pub theme: Option<String>,
    pub about: AboutConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            layout: Layout::Hyprland,
            hyprland: HyprlandConfig::default(),
            terminal: TerminalConfig::default(),
            snapshot_interval_secs: 15,
            database: None,
            comms: CommsConfig::default(),
            git: "git".into(),
            gh: "gh".into(),
            claude: "claude".into(),
            clipboard: "wl-paste".into(),
            clipboard_history: ClipboardHistoryConfig::default(),
            agent_host: AgentHostConfig::default(),
            design: DesignConfig::default(),
            spend: SpendConfig::default(),
            agents_keep_awake: AgentsKeepAwakeConfig::default(),
            battery: BatteryConfig::default(),
            night_light: NightLightConfig::default(),
            location: None,
            weather: WeatherConfig::default(),
            calendar: CalendarConfig::default(),
            notifications: NotificationsConfig::default(),
            scratch: ScratchConfig::default(),
            screenshots: ScreenshotsConfig::default(),
            recordings: RecordingsConfig::default(),
            share: ShareConfig::default(),
            capture: CaptureConfig::default(),
            media: MediaConfig::default(),
            polkit: PolkitConfig::default(),
            bluetooth: BluetoothConfig::default(),
            firmware: FirmwareConfig::default(),
            drives: DrivesConfig::default(),
            secrets: SecretsConfig::default(),
            projects: ProjectsConfig::default(),
            tiles: TilesConfig::default(),
            permissions: Vec::new(),
            home: None,
            remote: RemoteConfig::default(),
            theme: None,
            about: AboutConfig::default(),
        }
    }
}

/// What the system monitor's About view (crate::sysmon::about) cannot read
/// off the machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AboutConfig {
    /// strata's commit (the package's `rev`), shown after its version.
    pub rev: Option<String>,
    /// A `pci.ids` (hwdata's) to name GPUs from. Without one the usual
    /// system paths are tried, then the GPU is named by maker and driver.
    pub pci_ids: Option<String>,
}

/// The agent host (`strata-sidecar`), kept on the build strata-core was
/// configured with (agents::upgrade).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentHostConfig {
    /// The build the host should report when it attaches: the sidecar
    /// package's store path. A host that reports another (or none) is
    /// restarted once no hosted agent is busy. `None` (the default without
    /// the home-manager module): any build will do.
    pub build: Option<String>,
    /// The command that restarts the host.
    pub restart: Vec<String>,
}

impl Default for AgentHostConfig {
    fn default() -> Self {
        Self {
            build: None,
            restart: ["systemctl", "--user", "restart", "strata-sidecar.service"]
                .map(String::from)
                .to_vec(),
        }
    }
}

/// Projects (crate::project).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectsConfig {
    /// What a project opens with when it opens with nothing in it, unless
    /// it has its own (`project.firstOpen`): see project::first_open.
    /// Default: the agent window alone.
    pub first_open: Vec<strata_ipc::Opener>,
}

impl Default for ProjectsConfig {
    fn default() -> Self {
        Self {
            first_open: crate::project::first_open::default_openers(),
        }
    }
}

/// Remote control (agents::remote): approving requests from a phone.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteConfig {
    /// The bridge (`strata-remote`) is set up: hosted agents can be
    /// switched to remote control. Off by default.
    pub enable: bool,
}

/// What agents spend (agents::spend, attention::limits).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SpendConfig {
    /// A notification when the week's estimated spend passes this many US
    /// dollars, once a week. `None` (the default): none.
    pub weekly_alert_usd: Option<f64>,
}

/// Working agent sessions hold a logind `sleep` block (crate::awake::agents).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentsKeepAwakeConfig {
    /// Off without the home-manager module, which turns it on with Claude
    /// Code.
    pub enable: bool,
    /// How long one session may hold the machine up in a row, in hours;
    /// `None`: no cap.
    pub max_hours: Option<u32>,
}

impl Default for AgentsKeepAwakeConfig {
    fn default() -> Self {
        Self {
            enable: false,
            max_hours: Some(4),
        }
    }
}

/// Per-app notification rules (#248), from
/// `programs.strata.notifications.{mute,noToasts,silent}`: app names as the
/// notification centre shows them, compared case-insensitively. They win
/// over rules set in the centre or the CLI, which cannot change them. And
/// the sounds (#387).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NotificationsConfig {
    /// Only the history, already read.
    pub mute: Vec<String>,
    /// The history, unread; never a toast.
    pub no_toasts: Vec<String>,
    /// Toasts as usual, but strata plays no sound.
    pub silent: Vec<String>,
    pub sound: SoundConfig,
}

/// Notification sounds (notifications::sound, #387), from
/// `programs.strata.notifications.sound`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundConfig {
    pub enable: bool,
    /// Sounds play behind the lock screen.
    pub while_locked: bool,
    /// Sounds play while a screencast runs.
    pub while_sharing: bool,
    /// The freedesktop sound theme.
    pub theme: String,
    /// Theme sound names; "" for none.
    pub normal: String,
    pub critical: String,
    /// An agent's that needs the user (#421: `message-attention`); `None`:
    /// `normal`.
    pub agent: Option<String>,
    /// How long a hosted agent's turn must run, in seconds, before its end
    /// sounds (#421; `events.agentDone`, `events.agentFailed`). 0: every turn.
    pub long_turn: u64,
    /// The starting sound level, 0 to 1 (pw-play's stream volume), until
    /// it is changed while running (notifications::level, #425).
    pub volume: f64,
    /// Apps that play their own sounds (the home-manager module's list).
    pub self_sounding: Vec<String>,
    /// The player, given the sound on stdin.
    pub player: String,
    /// Sound theme directories searched after XDG_DATA_DIRS and before
    /// `fallback` (`notifications.sound.package`'s `share/sounds`).
    pub theme_dirs: Vec<String>,
    /// A sound theme directory searched last (sound-theme-freedesktop's
    /// `share/sounds`).
    pub fallback: Option<String>,
    /// The sounds of strata's own events (#420).
    pub events: SoundEvents,
}

/// One of strata's own event sounds: whether it plays, and the theme's
/// name for it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventSound {
    pub enable: bool,
    pub name: String,
}

impl EventSound {
    fn on(name: &str) -> Self {
        Self {
            enable: true,
            name: name.into(),
        }
    }
}

/// The sounds of strata's own events (#420), from
/// `programs.strata.notifications.sound.events`. The screenshot and the
/// plug are feedback (the user caused them); the battery warnings are
/// notification sounds with a name of their own.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundEvents {
    pub screenshot: EventSound,
    pub power_plug: EventSound,
    pub power_unplug: EventSound,
    pub battery_low: EventSound,
    pub battery_critical: EventSound,
    /// The sound level changed (#425): a sound at the new level.
    pub preview: EventSound,
    /// The volume keys or the overlay's slider changed the system volume
    /// (#422).
    pub volume: EventSound,
    /// A hosted agent's long turn ended well, or failed, while the user was
    /// elsewhere (#421).
    pub agent_done: EventSound,
    pub agent_failed: EventSound,
}

impl Default for SoundEvents {
    fn default() -> Self {
        Self {
            screenshot: EventSound::on("screen-capture"),
            power_plug: EventSound::on("power-plug"),
            power_unplug: EventSound::on("power-unplug"),
            battery_low: EventSound::on("battery-low"),
            battery_critical: EventSound::on("battery-caution"),
            preview: EventSound::on("audio-volume-change"),
            volume: EventSound::on("audio-volume-change"),
            agent_done: EventSound::on("complete"),
            agent_failed: EventSound::on("dialog-error"),
        }
    }
}

impl Default for SoundConfig {
    fn default() -> Self {
        Self {
            enable: true,
            while_locked: true,
            while_sharing: false,
            theme: "freedesktop".into(),
            normal: "message-new-instant".into(),
            critical: "dialog-warning".into(),
            agent: Some("message-attention".into()),
            long_turn: 30,
            volume: 0.8,
            self_sounding: Vec::new(),
            player: "pw-play".into(),
            theme_dirs: Vec::new(),
            fallback: None,
            events: SoundEvents::default(),
        }
    }
}

/// Battery warnings (attention::battery), and power saver at low battery
/// (power::auto).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BatteryConfig {
    /// Warn once (a normal notification) when the charge falls to this
    /// percentage on battery. 0: never.
    pub low: u8,
    /// Warn once with a notification that stays until dismissed when the
    /// charge falls to this percentage on battery. 0: never.
    pub critical: u8,
    /// What to do a minute after the critical warning if still on battery.
    pub critical_action: CriticalAction,
    /// Switch to power saver when the charge falls to this percentage on
    /// battery, and back on plugging in (#412). 0: never.
    pub power_saver: u8,
}

impl Default for BatteryConfig {
    fn default() -> Self {
        Self {
            low: 20,
            critical: 10,
            critical_action: CriticalAction::None,
            power_saver: 20,
        }
    }
}

/// Night light (crate::nightlight, #252): hyprsunset's tint, on a schedule
/// or by hand.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct NightLightConfig {
    /// Off (the default without the home-manager module): no `nightLight`
    /// part, and hyprsunset is left alone.
    pub enable: bool,
    /// The tint, in kelvin (1000 to 20000; 6500 is neutral).
    pub temperature: u32,
    /// When it comes on and goes off by itself; none for a plain switch.
    pub schedule: Option<ScheduleConfig>,
    /// Where the sun is reckoned for, in degrees (north and east positive).
    /// None: the time zone's main city, from tzdata's zone1970.tab.
    /// Replaced by the top-level `location` (#406), which
    /// [`Config::load`] copies here.
    pub location: Option<LocationConfig>,
}

impl Default for NightLightConfig {
    fn default() -> Self {
        Self {
            enable: false,
            temperature: 4000,
            schedule: None,
            location: None,
        }
    }
}

/// Each end is "HH:MM" (local time), "sunset" or "sunrise".
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleConfig {
    pub from: String,
    pub to: String,
}

/// The top-level `location`: a place, or where to ask for one.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Where {
    Here(LocationConfig),
    From(Source),
}

/// Where to ask for the place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// GeoClue, at city accuracy (crate::location::dbus::locate).
    Geoclue,
}

impl Where {
    pub fn place(&self) -> Option<LocationConfig> {
        match self {
            Where::Here(l) => Some(*l),
            Where::From(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocationConfig {
    pub latitude: f64,
    pub longitude: f64,
}

/// The desktop's weather card (crate::weather, #406).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct WeatherConfig {
    /// Off (the default): no `weather` part, and nothing is ever fetched,
    /// even with a location.
    pub enable: bool,
    pub units: Units,
}

/// The agenda (crate::calendar, #261).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct CalendarConfig {
    /// What the lock screen may show of it (#377,
    /// `programs.strata.lock.agenda`).
    pub lock: LockAgenda,
}

/// The lock screen's agenda: what `calendar.lock` sends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LockAgenda {
    /// The default: there is no `calendar.lock` at all.
    #[default]
    Off,
    /// Times and calendar names, never titles; no all-day events.
    Busy,
    /// Times and titles, all-day events too.
    Titles,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Units {
    /// °C.
    #[default]
    Metric,
    /// °F.
    Imperial,
}

impl Units {
    pub fn as_str(self) -> &'static str {
        match self {
            Units::Metric => "metric",
            Units::Imperial => "imperial",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CriticalAction {
    #[default]
    None,
    Suspend,
    Hibernate,
}

/// Screenshots (crate::screenshot).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ScreenshotsConfig {
    /// Where Save puts a screenshot, made if missing. `~/` is the home
    /// directory; unset, `~/Pictures/Screenshots`.
    pub dir: Option<String>,
    /// The grimblast that captures.
    pub grimblast: String,
    /// The `wl-copy` (wl-clipboard) Copy puts a screenshot on the
    /// clipboard with.
    pub copy: String,
    /// What opens a saved screenshot, or its folder when no file manager
    /// answers `org.freedesktop.FileManager1`.
    pub open: String,
    /// The hyprpicker the Screenshot portal's PickColor runs.
    pub hyprpicker: String,
}

impl Default for ScreenshotsConfig {
    fn default() -> Self {
        Self {
            dir: None,
            grimblast: "grimblast".into(),
            copy: "wl-copy".into(),
            open: "xdg-open".into(),
            hyprpicker: "hyprpicker".into(),
        }
    }
}

/// Screen recordings (crate::recording). Offered, once stopped, by the
/// screenshot toast, which copies with `screenshots.copy` and opens with
/// `screenshots.open`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordingsConfig {
    /// Whether the palette offers recordings: only with strata's share
    /// picker (`programs.strata.sharePicker.enable`), which asks what to
    /// record.
    pub enable: bool,
    /// Where Save puts a recording, made if missing. `~/` is the home
    /// directory; unset, `~/Videos/Recordings`.
    pub dir: Option<String>,
    /// The gpu-screen-recorder that records.
    pub recorder: String,
    /// The longest a recording runs before it is stopped for the user.
    pub max_minutes: u32,
    /// What a recording hears when `recording.start` does not say: the
    /// palette offers it first.
    pub audio: crate::recording::Audio,
    /// Whether a recording's pick starts with the Keys chip on (#495).
    pub show_keys: bool,
}

impl Default for RecordingsConfig {
    fn default() -> Self {
        Self {
            enable: true,
            dir: None,
            recorder: "gpu-screen-recorder".into(),
            max_minutes: 30,
            audio: crate::recording::Audio::None,
            show_keys: true,
        }
    }
}

/// Capture in use (crate::capture): who reads a mic or camera, or shares
/// the screen.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptureConfig {
    /// The `pw-dump` (PipeWire's tools) the graph is followed with.
    pub pw_dump: String,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            pw_dump: "pw-dump".into(),
        }
    }
}

/// Media (crate::media, #567), from `programs.strata.media`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaConfig {
    /// Pause the players when the output that was playing goes away.
    pub pause_on_unplug: bool,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            pause_on_unplug: true,
        }
    }
}

/// External overlay tiles (crate::tiles, #367).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct TilesConfig {
    /// The `<app-id>/<tile-id>` of each tile named in Nix
    /// (`external:<app-id>/<tile-id>` in `overlay.tiles` or
    /// `overlay.sliders`): approved without asking, unless
    /// `programs.strata.permissions.tiles` says `false` for it.
    pub approved: Vec<String>,
}

/// One explicit grant from `programs.strata.permissions` (#521): an app's
/// `values` (`["yes"]` or `["no"]`) under `id` of permission-store `table`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PermissionConfig {
    pub table: String,
    pub id: String,
    pub app: String,
    pub values: Vec<String>,
}

impl Config {
    /// The external tiles named in Nix, `<app-id>/<tile-id>`, and whether
    /// each is approved (`true`) or denied (`false`). `tiles.approved` are
    /// all `true`; a `strata-tiles` entry of `permissions` overrides them.
    pub fn nix_tiles(&self) -> std::collections::BTreeMap<String, bool> {
        let mut tiles: std::collections::BTreeMap<String, bool> = self
            .tiles
            .approved
            .iter()
            .map(|k| (k.clone(), true))
            .collect();
        for p in self
            .permissions
            .iter()
            .filter(|p| p.table == crate::tiles::TABLE)
        {
            match p.values.as_slice() {
                [v] if v == "yes" => {
                    tiles.insert(p.id.clone(), true);
                }
                [v] if v == "no" => {
                    tiles.insert(p.id.clone(), false);
                }
                _ => tracing::warn!(
                    "permissions: {}/{} for {:?}: {:?} is neither [\"yes\"] nor [\"no\"]",
                    p.table,
                    p.id,
                    p.app,
                    p.values
                ),
            }
        }
        tiles
    }

    /// The apps whose urgent badge pulse Nix answers (#561): app id to
    /// approved (`true`) or denied (`false`), from `strata-attention`
    /// entries with the id `urgent`.
    pub fn nix_attention(&self) -> std::collections::BTreeMap<String, bool> {
        let mut apps = std::collections::BTreeMap::new();
        for p in self
            .permissions
            .iter()
            .filter(|p| p.table == crate::badges::TABLE)
        {
            let allow = match p.values.as_slice() {
                [v] if v == "yes" => Some(true),
                [v] if v == "no" => Some(false),
                _ => None,
            };
            match allow {
                Some(allow)
                    if p.id == crate::badges::URGENT_ID && crate::extapp::valid_app_id(&p.app) =>
                {
                    apps.insert(p.app.clone(), allow);
                }
                _ => tracing::warn!(
                    "permissions: ignoring {}/{} for {:?} ({:?}) set in Nix",
                    p.table,
                    p.id,
                    p.app,
                    p.values
                ),
            }
        }
        apps
    }

    /// The apps whose palette commands Nix answers (#524): app id to
    /// approved (`true`) or denied (`false`).
    /// The apps whose Projects1 grant Nix answers (#554): app id to
    /// approved (`true`) or denied (`false`), from `strata-projects` entries
    /// with the id `projects`.
    pub fn nix_projects(&self) -> std::collections::BTreeMap<String, bool> {
        let mut apps = std::collections::BTreeMap::new();
        for p in self
            .permissions
            .iter()
            .filter(|p| p.table == crate::project::bus::TABLE)
        {
            let allow = match p.values.as_slice() {
                [v] if v == "yes" => Some(true),
                [v] if v == "no" => Some(false),
                _ => None,
            };
            match allow {
                Some(allow)
                    if p.id == crate::project::bus::GRANT_ID
                        && crate::extapp::valid_app_id(&p.app) =>
                {
                    apps.insert(p.app.clone(), allow);
                }
                _ => tracing::warn!(
                    "permissions: ignoring {}/{} for {:?} ({:?}) set in Nix",
                    p.table,
                    p.id,
                    p.app,
                    p.values
                ),
            }
        }
        apps
    }

    /// The apps whose Share1 grant Nix answers (#574): app id to approved
    /// (`true`) or denied (`false`), from `strata-share` entries with the id
    /// `share`.
    pub fn nix_share(&self) -> std::collections::BTreeMap<String, bool> {
        let mut apps = std::collections::BTreeMap::new();
        for p in self
            .permissions
            .iter()
            .filter(|p| p.table == crate::sendto::TABLE)
        {
            let allow = match p.values.as_slice() {
                [v] if v == "yes" => Some(true),
                [v] if v == "no" => Some(false),
                _ => None,
            };
            match allow {
                Some(allow)
                    if p.id == crate::sendto::GRANT_ID && crate::extapp::valid_app_id(&p.app) =>
                {
                    apps.insert(p.app.clone(), allow);
                }
                _ => tracing::warn!(
                    "permissions: ignoring {}/{} for {:?} ({:?}) set in Nix",
                    p.table,
                    p.id,
                    p.app,
                    p.values
                ),
            }
        }
        apps
    }

    pub fn nix_commands(&self) -> std::collections::BTreeMap<String, bool> {
        let mut apps = std::collections::BTreeMap::new();
        for p in self
            .permissions
            .iter()
            .filter(|p| p.table == crate::commands::TABLE)
        {
            let allow = match p.values.as_slice() {
                [v] if v == "yes" => true,
                [v] if v == "no" => false,
                _ => {
                    tracing::warn!(
                        "permissions: ignoring {}/{} for {:?} ({:?}) set in Nix",
                        p.table,
                        p.id,
                        p.app,
                        p.values
                    );
                    continue;
                }
            };
            if p.id != p.app || !crate::extapp::valid_app_id(&p.app) {
                tracing::warn!(
                    "permissions: ignoring {}/{} for {:?} ({:?}) set in Nix",
                    p.table,
                    p.id,
                    p.app,
                    p.values
                );
                continue;
            }
            apps.insert(p.app.clone(), allow);
        }
        apps
    }
}

/// The polkit authentication agent (crate::polkit, #359).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct PolkitConfig {
    /// Register as the session's polkit agent. Off without the home-manager
    /// module (whose `programs.strata.polkit.enable` is on by default), so
    /// a strata-core run by hand does not take the session from another.
    pub enable: bool,
    /// Failed attempts before a request fails (at least 1).
    pub max_failures: u32,
    /// The socket-activated helper's socket (polkit 126+).
    pub socket: String,
    /// The setuid helpers tried, in order, when there is no socket.
    pub helpers: Vec<String>,
}

impl Default for PolkitConfig {
    fn default() -> Self {
        Self {
            enable: false,
            max_failures: 3,
            socket: crate::polkit::helper::SOCKET.into(),
            helpers: vec![
                "/run/wrappers/bin/polkit-agent-helper-1".into(),
                "/usr/lib/polkit-1/polkit-agent-helper-1".into(),
                "/usr/libexec/polkit-agent-helper-1".into(),
            ],
        }
    }
}

/// The BlueZ pairing agent (crate::bluetooth, #438).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BluetoothConfig {
    /// Register as BlueZ's default agent, so the palette can pair devices.
    /// Off without the home-manager module (whose
    /// `programs.strata.bluetooth.enable` is on by default), so a
    /// strata-core run by hand does not take the agent from another.
    pub enable: bool,
}

/// Removable drives (crate::drives, #435), from udisks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DrivesConfig {
    /// Watch udisks: a notice when a drive is plugged in, and Mount,
    /// Unlock, Open in terminal and Eject. Off without the home-manager
    /// module (whose `programs.strata.drives.enable` is on by default).
    pub enable: bool,
}

/// Firmware update notices (crate::firmware, #437), from fwupd.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct FirmwareConfig {
    /// Ask fwupd for updates and announce each new release. Off without
    /// the home-manager module (whose `programs.strata.firmware.enable` is
    /// on by default).
    pub enable: bool,
    /// Announce only releases fwupd lists security issues for (CVEs or
    /// vendor advisories). Off: every release, as most BIOS releases name
    /// none.
    pub security_only: bool,
    /// The `fwupdmgr` a notice's Update runs in a terminal. A bare name is
    /// looked up on the terminal's `PATH`: the system's, so it matches the
    /// daemon.
    pub fwupdmgr: String,
}

impl Default for FirmwareConfig {
    fn default() -> Self {
        Self {
            enable: false,
            security_only: false,
            fwupdmgr: "fwupdmgr".into(),
        }
    }
}

/// NetworkManager's secret agent (crate::secrets, #432).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SecretsConfig {
    /// Register as a NetworkManager secret agent, so the palette asks for
    /// the passwords NetworkManager needs. Off without the home-manager
    /// module (whose `programs.strata.networkSecrets.enable` is on by
    /// default), as polkit's agent is.
    pub enable: bool,
    /// Where VPN plugins' `.name` files are looked for, in order: they
    /// name each plugin's auth dialog.
    pub vpn_plugin_dirs: Vec<String>,
}

impl Default for SecretsConfig {
    fn default() -> Self {
        Self {
            enable: false,
            vpn_plugin_dirs: vec![
                "/etc/NetworkManager/VPN".into(),
                "/usr/lib/NetworkManager/VPN".into(),
            ],
        }
    }
}

/// The screen-share picker (crate::share).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareConfig {
    /// The slurp a region to share is drawn with.
    pub slurp: String,
    /// Whether an app's pick starts with the Keys chip on (#495).
    pub show_keys: bool,
    /// Whether the picker offers the Keys chip at all: only strata's binds
    /// in Hyprland's Lua config tell strata-core of the keys.
    pub offer_keys: bool,
}

impl Default for ShareConfig {
    fn default() -> Self {
        Self {
            slurp: "slurp".into(),
            show_keys: false,
            offer_keys: true,
        }
    }
}

/// Clipboard history (crate::clipboard): what is kept, and what never is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipboardHistoryConfig {
    /// Off: the clipboard is not watched at all.
    pub enabled: bool,
    /// The most clips kept; the oldest falls off.
    pub max_entries: usize,
    /// The largest text or file list kept. A larger one is skipped whole,
    /// never cut short.
    pub max_text_bytes: u64,
    /// The largest image kept; a larger one is skipped.
    pub max_image_bytes: u64,
    /// All clips together; over it, the oldest fall off.
    pub max_total_bytes: u64,
    /// A copy made while the focused window has one of these classes
    /// (case-insensitive) is never kept: desktop password managers.
    pub exclude_classes: Vec<String>,
    /// A copy whose `chromium/x-source-url` starts with one of these is
    /// never kept: password-manager browser extensions.
    pub exclude_sources: Vec<String>,
}

impl Default for ClipboardHistoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_entries: 100,
            max_text_bytes: 256 * 1024,
            max_image_bytes: 16 * 1024 * 1024,
            max_total_bytes: 64 * 1024 * 1024,
            exclude_classes: ["org.keepassxc.KeePassXC", "1Password", "Bitwarden"]
                .map(String::from)
                .to_vec(),
            exclude_sources: [
                // LastPass, Bitwarden and 1Password (Chrome Web Store ids).
                "chrome-extension://hdokiejnpimakedhajhdlcegeplioahd/",
                "chrome-extension://nngceckbapebfimnlniiiahkandclblb/",
                "chrome-extension://aeblfdkhhhdcdjpifhhbdiojplfjncoa/",
            ]
            .map(String::from)
            .to_vec(),
        }
    }
}

/// Design mode (agents::design).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DesignConfig {
    /// The design viewer's command. strata-core starts it through
    /// `terminal.launcher` (as `app.launch` starts apps) whenever a design
    /// is open and no viewer is attached. Empty (the default): never
    /// started.
    pub viewer: Vec<String>,
    /// What the approve bar's Approve asks for (agents::approve).
    pub approve: ApproveConfig,
}

/// The approve bar's message (#386, agents::approve): the follow-ups it
/// asks for after implementing, unless a project sets its own, and the
/// whole message in their place.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ApproveConfig {
    /// Ask for a pull request. `None`: when the project's origin is on
    /// github.com.
    pub pull_request: Option<bool>,
    /// Ask for code review once done. `None`: as `pull_request`.
    pub code_review: Option<bool>,
    /// The whole message, in place of the one built from the follow-ups.
    pub message: Option<String>,
}

/// The scratch terminal (project::scratch): a floating terminal per project,
/// shown and hidden over the workspace like the palette.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ScratchConfig {
    /// The window class (Wayland app_id) scratch terminals get with
    /// `--class`. The Hyprland rules that float and style them match it, so
    /// it must differ from `terminal.class`: a scratch is never one of the
    /// project's saved terminals.
    pub class: String,
    /// Further arguments for the terminal, after strata's own (`--class`,
    /// `-T`, `--working-directory`): the home-manager module passes the
    /// glass opacity and padding as Alacritty `-o` overrides.
    pub args: Vec<String>,
    /// What a scratch is: a terminal window, or a panel the shell draws
    /// (project::scratch_panel). `class` and `args` are the window's.
    pub backend: ScratchBackend,
    /// The panel backend's tmux, with the arguments that name strata's own
    /// server and its config (`tmux -L strata-scratch -f …`): its sessions
    /// hold the scratches' shells.
    pub tmux: Vec<String>,
}

/// `scratch.backend`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScratchBackend {
    /// A terminal window of `scratch.class`, floated by Hyprland's rules.
    #[default]
    Alacritty,
    /// A layer-shell panel of the shell's, its shells in tmux sessions.
    Panel,
}

impl Default for ScratchConfig {
    fn default() -> Self {
        Self {
            class: "strata-scratch".into(),
            args: Vec::new(),
            backend: ScratchBackend::default(),
            tmux: vec!["tmux".into(), "-L".into(), "strata-scratch".into()],
        }
    }
}

/// The comms space (`programs.strata.spaces.comms`): activating a notification
/// from one of these apps shows `special:comms` on its window.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct CommsConfig {
    /// Window classes of the comms apps, matched case-insensitively against
    /// a notification's desktop entry or app name (see attention::comms).
    /// Empty (the default without a config): no notification opens comms.
    pub classes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// Whatever the Hyprland config sets: strata's layout is off. Older
    /// configs said "scrolling".
    #[serde(alias = "scrolling")]
    Hyprland,
    /// strata's own layout (#442), which "zones" was a placeholder for.
    #[serde(alias = "zones")]
    Strata,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct HyprlandConfig {
    pub dispatch_syntax: DispatchSyntax,
}

/// How dispatchers are spelled on Hyprland's request socket. Hyprland 0.55+
/// with a Lua config only accepts Lua (`hl.dsp.*`); older releases take the
/// hyprlang form (`workspace name:x`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DispatchSyntax {
    #[default]
    Lua,
    Hyprlang,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalConfig {
    /// The terminal and any fixed arguments. strata appends
    /// `--working-directory <dir>` and, when restoring a command, `-e ...`,
    /// so it must be Alacritty or accept the same flags.
    pub command: Vec<String>,
    /// The window class that marks a window as a strata terminal.
    pub class: String,
    /// The terminal's desktop file id, without `.desktop` (`Alacritty`,
    /// `foot`, `com.mitchellh.ghostty`). A `systemd-run` launcher names each
    /// terminal's scope after it (`app-strata-<id>-<random>.scope`), so
    /// portals and anything else that reads the app id off the cgroup see
    /// the terminal's.
    pub app_id: String,
    /// Prefix for everything strata launches, so apps get their own systemd
    /// scope instead of living (and dying) in strata-core's cgroup. Empty to
    /// launch directly.
    pub launcher: Vec<String>,
    /// Programs (by executable name) whose command line is saved and re-run
    /// when a terminal is restored. Anything else restores to a shell in the
    /// saved directory. Only list programs that are safe to start again
    /// unattended: viewers and editors, never anything that writes or
    /// deletes on its own.
    pub restore_commands: Vec<String>,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            command: vec!["alacritty".into()],
            class: "Alacritty".into(),
            app_id: "Alacritty".into(),
            launcher: vec![
                "systemd-run".into(),
                "--user".into(),
                "--scope".into(),
                "--quiet".into(),
                "--collect".into(),
            ],
            restore_commands: ["nvim", "vim", "hx", "less", "man", "htop", "btop", "top"]
                .map(String::from)
                .to_vec(),
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut config: Self =
            serde_json::from_str(&text).map_err(|e| format!("invalid {}: {e}", path.display()))?;
        // A bad entry is dropped, not fatal: the daemon still starts.
        let (kept, dropped) =
            crate::project::first_open::sanitize(std::mem::take(&mut config.projects.first_open));
        for problem in dropped {
            tracing::warn!(
                "{}: projects.firstOpen: {problem}: left out",
                path.display()
            );
        }
        config.projects.first_open = kept;
        config.share_location(path);
        Ok(config)
    }

    /// One location for night light and weather (#406): the top-level
    /// `location`. The home-manager module refuses the old
    /// `nightLight.location`; a hand-written file that still has it gives
    /// night light alone that place, never the weather.
    fn share_location(&mut self, path: &Path) {
        if self.night_light.location.is_some() {
            tracing::warn!(
                "{}: nightLight.location is no longer used for the weather: set the \
                 top-level location (programs.strata.location)",
                path.display()
            );
        }
        self.night_light.location = self
            .location
            .and_then(|w| w.place())
            .or(self.night_light.location);
    }

    /// A fixed place, when `location` is one.
    pub fn place(&self) -> Option<LocationConfig> {
        self.location.and_then(|w| w.place())
    }

    /// Night light and the weather ask GeoClue for their place.
    pub fn geoclue(&self) -> bool {
        self.location == Some(Where::From(Source::Geoclue))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_object_is_the_default() {
        let config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.layout, Layout::Hyprland);
        assert_eq!(config.hyprland.dispatch_syntax, DispatchSyntax::Lua);
        assert_eq!(config.terminal.class, "Alacritty");
        assert_eq!(config.agent_host.build, None);
        assert!(config.design.viewer.is_empty());
        assert_eq!(config.design.approve.pull_request, None);
        assert_eq!(config.design.approve.message, None);
        assert_eq!(config.spend.weekly_alert_usd, None);
        assert_eq!(config.battery, BatteryConfig::default());
        assert_eq!(config.battery.critical_action, CriticalAction::None);
        assert_eq!(config.screenshots, ScreenshotsConfig::default());
        assert_eq!(config.screenshots.dir, None);
        assert_eq!(config.share.slurp, "slurp");
        assert_eq!(config.capture.pw_dump, "pw-dump");
        assert_eq!(config.clipboard_history, ClipboardHistoryConfig::default());
        assert!(config.clipboard_history.enabled);
        assert!(!config.remote.enable);
        assert_eq!(config.projects.first_open, vec![strata_ipc::Opener::AGENTS]);
        assert_eq!(config.notifications, NotificationsConfig::default());
        assert!(config.notifications.sound.enable);
        assert!(config.notifications.sound.while_locked);
        assert!(!config.notifications.sound.while_sharing);
        assert_eq!(config.notifications.sound.player, "pw-play");
        assert_eq!(
            config.notifications.sound.agent.as_deref(),
            Some("message-attention")
        );
        assert_eq!(config.notifications.sound.long_turn, 30);
        assert_eq!(config.calendar.lock, LockAgenda::Off);
    }

    #[test]
    fn the_lock_agenda_parses_and_refuses_unknown_levels() {
        for (raw, level) in [
            ("off", LockAgenda::Off),
            ("busy", LockAgenda::Busy),
            ("titles", LockAgenda::Titles),
        ] {
            let config: Config =
                serde_json::from_str(&format!(r#"{{"calendar": {{"lock": "{raw}"}}}}"#)).unwrap();
            assert_eq!(config.calendar.lock, level);
        }
        assert!(serde_json::from_str::<Config>(r#"{"calendar": {"lock": "all"}}"#).is_err());
    }

    #[test]
    fn notification_sounds_parse() {
        let config: Config = serde_json::from_str(
            r#"{"notifications": {
                "mute": ["Spotify"], "noToasts": [], "silent": ["Steam"],
                "sound": {
                    "enable": true, "whileLocked": false, "whileSharing": true,
                    "theme": "ocean", "normal": "message", "critical": "bell",
                    "agent": null, "longTurn": 0, "volume": 0.5, "selfSounding": ["discord"],
                    "player": "/bin/pw-play", "themeDirs": ["/nix/store/y/share/sounds"],
                    "fallback": "/nix/store/x/share/sounds",
                    "events": {
                        "screenshot": {"enable": false, "name": "camera-shutter"},
                        "agentFailed": {"enable": false, "name": "completion-fail"}
                    }
                }
            }}"#,
        )
        .unwrap();
        let n = &config.notifications;
        assert_eq!(n.silent, ["Steam"]);
        assert!(!n.sound.while_locked && n.sound.while_sharing);
        assert_eq!(n.sound.theme, "ocean");
        assert_eq!(n.sound.agent, None);
        assert_eq!(n.sound.long_turn, 0);
        assert_eq!(n.sound.volume, 0.5);
        assert_eq!(n.sound.self_sounding, ["discord"]);
        assert_eq!(n.sound.theme_dirs, ["/nix/store/y/share/sounds"]);
        assert_eq!(
            n.sound.fallback.as_deref(),
            Some("/nix/store/x/share/sounds")
        );
        let e = &n.sound.events;
        assert_eq!(
            e.screenshot,
            EventSound {
                enable: false,
                name: "camera-shutter".into()
            }
        );
        // The rest keep their defaults.
        assert_eq!(e.power_plug.name, "power-plug");
        assert_eq!(e.battery_critical.name, "battery-caution");
        assert!(!e.agent_failed.enable);
        assert_eq!(e.agent_done.name, "complete");
        assert!(e.power_unplug.enable);
        assert!(
            serde_json::from_str::<Config>(r#"{"notifications": {"sound": {"loud": 1}}}"#).is_err()
        );
    }

    #[test]
    fn nix_tiles_merge_overlay_and_permissions() {
        let config: Config = serde_json::from_str(
            r#"{
                "tiles": {"approved": ["a.b/x", "a.b/y"]},
                "permissions": [
                    {"table": "strata-tiles", "id": "a.b/y", "app": "a.b", "values": ["no"]},
                    {"table": "strata-tiles", "id": "c.d/z", "app": "c.d", "values": ["yes"]},
                    {"table": "devices", "id": "camera", "app": "c.d", "values": ["no"]}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(
            config.nix_tiles(),
            [("a.b/x", true), ("a.b/y", false), ("c.d/z", true)]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect()
        );
    }

    #[test]
    fn nix_projects_from_permissions() {
        let config: Config = serde_json::from_str(
            r#"{
                "permissions": [
                    {"table": "strata-projects", "id": "projects", "app": "a.b", "values": ["yes"]},
                    {"table": "strata-projects", "id": "projects", "app": "c.d", "values": ["no"]},
                    {"table": "strata-projects", "id": "other", "app": "e.f", "values": ["yes"]},
                    {"table": "strata-projects", "id": "projects", "app": "g.h", "values": ["ask"]},
                    {"table": "strata-projects", "id": "projects", "app": "bad id", "values": ["yes"]},
                    {"table": "strata-attention", "id": "urgent", "app": "i.j", "values": ["yes"]}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(
            config.nix_projects(),
            [("a.b", true), ("c.d", false)]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect()
        );
    }

    #[test]
    fn nix_share_from_permissions() {
        let config: Config = serde_json::from_str(
            r#"{
                "permissions": [
                    {"table": "strata-share", "id": "share", "app": "a.b", "values": ["yes"]},
                    {"table": "strata-share", "id": "share", "app": "c.d", "values": ["no"]},
                    {"table": "strata-share", "id": "other", "app": "e.f", "values": ["yes"]},
                    {"table": "strata-share", "id": "share", "app": "bad id", "values": ["yes"]},
                    {"table": "strata-projects", "id": "projects", "app": "g.h", "values": ["yes"]}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(
            config.nix_share(),
            [("a.b", true), ("c.d", false)]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect()
        );
    }

    #[test]
    fn nix_attention_from_permissions() {
        let config: Config = serde_json::from_str(
            r#"{
                "permissions": [
                    {"table": "strata-attention", "id": "urgent", "app": "a.b", "values": ["yes"]},
                    {"table": "strata-attention", "id": "urgent", "app": "c.d", "values": ["no"]},
                    {"table": "strata-attention", "id": "other", "app": "e.f", "values": ["yes"]},
                    {"table": "strata-attention", "id": "urgent", "app": "g.h", "values": ["ask"]},
                    {"table": "strata-attention", "id": "urgent", "app": "bad id", "values": ["yes"]},
                    {"table": "strata-commands", "id": "i.j", "app": "i.j", "values": ["yes"]}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(
            config.nix_attention(),
            [("a.b", true), ("c.d", false)]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect()
        );
    }

    #[test]
    fn nix_commands_from_permissions() {
        let config: Config = serde_json::from_str(
            r#"{
                "permissions": [
                    {"table": "strata-commands", "id": "a.b", "app": "a.b", "values": ["yes"]},
                    {"table": "strata-commands", "id": "c.d", "app": "c.d", "values": ["no"]},
                    {"table": "strata-commands", "id": "e.f/x", "app": "e.f", "values": ["yes"]},
                    {"table": "strata-commands", "id": "g.h", "app": "g.h", "values": ["ask"]},
                    {"table": "strata-commands", "id": "bad id", "app": "bad id", "values": ["yes"]},
                    {"table": "strata-tiles", "id": "i.j/k", "app": "i.j", "values": ["yes"]}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(
            config.nix_commands(),
            [("a.b", true), ("c.d", false)]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect()
        );
    }

    #[test]
    fn module_shape_parses() {
        let config: Config = serde_json::from_str(
            r#"{
                "layout": "zones",
                "hyprland": {"dispatchSyntax": "hyprlang"},
                "terminal": {"command": ["/bin/alacritty"], "restoreCommands": ["nvim"]},
                "snapshotIntervalSecs": 5,
                "agentHost": {"build": "/nix/store/abc-strata-sidecar-0.1.0"},
                "design": {"viewer": ["/bin/strata-design"], "approve": {"pullRequest": false, "codeReview": true, "message": "Go."}},
                "spend": {"weeklyAlertUsd": 50},
                "battery": {"low": 25, "critical": 7, "criticalAction": "hibernate", "powerSaver": 15},
                "screenshots": {"dir": "/home/u/Shots", "grimblast": "/bin/grimblast", "copy": "/bin/wl-copy", "open": "/bin/xdg-open"},
                "recordings": {"enable": false, "dir": "~/Clips", "recorder": "/bin/gpu-screen-recorder", "maxMinutes": 10, "audio": "both", "showKeys": false},
                "share": {"slurp": "/bin/slurp", "showKeys": true, "offerKeys": false},
                "capture": {"pwDump": "/bin/pw-dump"},
                "clipboardHistory": {"enabled": true, "maxEntries": 20, "maxTextBytes": 1024, "maxImageBytes": 2048, "maxTotalBytes": 4096, "excludeClasses": ["KeePassXC"], "excludeSources": ["chrome-extension://x/"]},
                "remote": {"enable": true},
                "projects": {"firstOpen": ["terminal", {"command": ["firefox"]}]},
                "permissions": [{"table": "devices", "id": "camera", "app": "com.example.App", "values": ["no"]}]
            }"#,
        )
        .unwrap();
        assert_eq!(
            config.permissions,
            vec![PermissionConfig {
                table: "devices".into(),
                id: "camera".into(),
                app: "com.example.App".into(),
                values: vec!["no".into()],
            }]
        );
        assert!(Config::default().permissions.is_empty());
        assert_eq!(config.spend.weekly_alert_usd, Some(50.0));
        assert_eq!(config.design.approve.pull_request, Some(false));
        assert_eq!(config.design.approve.code_review, Some(true));
        assert_eq!(config.design.approve.message.as_deref(), Some("Go."));
        assert_eq!(config.design.viewer, vec!["/bin/strata-design"]);
        assert_eq!(config.screenshots.dir.as_deref(), Some("/home/u/Shots"));
        assert_eq!(config.share.slurp, "/bin/slurp");
        assert_eq!(
            config.recordings,
            RecordingsConfig {
                enable: false,
                dir: Some("~/Clips".into()),
                recorder: "/bin/gpu-screen-recorder".into(),
                max_minutes: 10,
                audio: crate::recording::Audio::Both,
                show_keys: false,
            }
        );
        assert!(config.share.show_keys);
        assert!(!config.share.offer_keys);
        assert_eq!(config.capture.pw_dump, "/bin/pw-dump");
        assert_eq!(config.screenshots.copy, "/bin/wl-copy");
        assert_eq!(config.clipboard_history.max_entries, 20);
        assert_eq!(config.clipboard_history.max_total_bytes, 4096);
        assert_eq!(
            config.clipboard_history.exclude_sources,
            vec!["chrome-extension://x/"]
        );
        assert_eq!(
            config.battery,
            BatteryConfig {
                low: 25,
                critical: 7,
                critical_action: CriticalAction::Hibernate,
                power_saver: 15,
            }
        );
        assert!(config.remote.enable);
        assert_eq!(
            config.projects.first_open,
            vec![
                strata_ipc::Opener::TERMINAL,
                strata_ipc::Opener::command(vec!["firefox".into()])
            ]
        );
        // "zones" is the old name of strata's layout.
        assert_eq!(config.layout, Layout::Strata);
        assert_eq!(config.hyprland.dispatch_syntax, DispatchSyntax::Hyprlang);
        assert_eq!(config.terminal.restore_commands, vec!["nvim"]);
        // Unset nested fields keep their defaults.
        assert_eq!(config.terminal.class, "Alacritty");
        assert_eq!(
            config.agent_host.build.as_deref(),
            Some("/nix/store/abc-strata-sidecar-0.1.0")
        );
        assert_eq!(config.agent_host.restart[0], "systemctl");
    }

    #[test]
    fn location_is_shared() {
        let path = Path::new("core.json");
        let mut config: Config = serde_json::from_str(
            r#"{"location": {"latitude": 51.5, "longitude": -0.1}, "weather": {"enable": true, "units": "imperial"}}"#,
        )
        .unwrap();
        config.share_location(path);
        let here = Some(LocationConfig {
            latitude: 51.5,
            longitude: -0.1,
        });
        assert_eq!(config.place(), here);
        assert!(!config.geoclue());
        assert_eq!(config.night_light.location, here);
        assert_eq!(config.weather.units, Units::Imperial);

        // A hand-written file's nightLight.location is night light's only.
        let mut old: Config = serde_json::from_str(
            r#"{"nightLight": {"location": {"latitude": 51.5, "longitude": -0.1}}}"#,
        )
        .unwrap();
        old.share_location(path);
        assert_eq!(old.location, None);
        assert_eq!(old.night_light.location, here);

        // The top-level one wins over the old one.
        let mut both: Config = serde_json::from_str(
            r#"{"location": {"latitude": 1, "longitude": 2},
                "nightLight": {"location": {"latitude": 51.5, "longitude": -0.1}}}"#,
        )
        .unwrap();
        both.share_location(path);
        assert_eq!(both.night_light.location.unwrap().latitude, 1.0);

        let mut none: Config = serde_json::from_str("{}").unwrap();
        none.share_location(path);
        assert_eq!(none.location, None);
        assert_eq!(none.weather.units, Units::Metric);
        assert!(!none.weather.enable);
        let on: Config = serde_json::from_str(r#"{"weather": {"enable": true}}"#).unwrap();
        assert!(on.weather.enable);
        assert!(serde_json::from_str::<Config>(r#"{"weather": {"units": "kelvin"}}"#).is_err());
    }

    #[test]
    fn location_may_come_from_geoclue() {
        let mut config: Config = serde_json::from_str(
            r#"{"location": "geoclue", "nightLight": {"location": {"latitude": 51.5, "longitude": -0.1}}}"#,
        )
        .unwrap();
        config.share_location(Path::new("core.json"));
        assert!(config.geoclue());
        assert_eq!(config.place(), None);
        // A hand-written nightLight.location still holds for night light
        // until GeoClue answers.
        assert_eq!(config.night_light.location.unwrap().latitude, 51.5);
        assert!(serde_json::from_str::<Config>(r#"{"location": "gps"}"#).is_err());
        assert!(serde_json::from_str::<Config>(r#"{"location": {"latitude": 1}}"#).is_err());
    }

    #[test]
    fn layout_names() {
        let strata: Config = serde_json::from_str(r#"{"layout": "strata"}"#).unwrap();
        assert_eq!(strata.layout, Layout::Strata);
        // Reported in the state stream by its new name, whichever was read.
        let zones: Config = serde_json::from_str(r#"{"layout": "zones"}"#).unwrap();
        assert_eq!(serde_json::to_value(zones.layout).unwrap(), "strata");
        let scrolling: Config = serde_json::from_str(r#"{"layout": "scrolling"}"#).unwrap();
        assert_eq!(serde_json::to_value(scrolling.layout).unwrap(), "hyprland");
    }

    #[test]
    fn typos_are_rejected() {
        assert!(serde_json::from_str::<Config>(r#"{"layuot": "zones"}"#).is_err());
    }

    #[test]
    fn the_scratch_is_a_window_unless_told_to_be_a_panel() {
        let config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.scratch.backend, ScratchBackend::Alacritty);
        assert_eq!(config.scratch.tmux, ["tmux", "-L", "strata-scratch"]);
        let config: Config = serde_json::from_str(
            r#"{"scratch": {"backend": "panel", "tmux": ["/bin/tmux", "-L", "s", "-f", "/conf"]}}"#,
        )
        .unwrap();
        assert_eq!(config.scratch.backend, ScratchBackend::Panel);
        assert_eq!(config.scratch.tmux, ["/bin/tmux", "-L", "s", "-f", "/conf"]);
        assert_eq!(config.scratch.class, "strata-scratch");
    }
}
