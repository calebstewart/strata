//! strata: command-line client for strata-core.
//!
//! Every command is a thin JSON-RPC call (see docs/protocol.md); the daemon
//! does the work. `strata call` reaches any method, for scripts and for
//! methods without a dedicated command yet.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use strata_ipc::{Client, ProjectInfo, WindowInfo};

/// The permission mode that runs every tool without asking.
const BYPASS: &str = "bypassPermissions";
const BYPASS_WARNING: &str = "bypassPermissions lets Claude Code run every tool without asking, \
     commands and edits included, in the agent's worktree; add --yes to confirm";

mod badge;
mod command;
mod dialog;
mod hook;
mod share_picker;
mod share_target;
mod tile;

#[derive(Parser)]
#[command(name = "strata", version, about = "Control the strata desktop")]
struct Cli {
    /// Print the daemon's JSON reply instead of a summary.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
#[allow(clippy::enum_variant_names)]
enum Command {
    /// Projects: a repository with its own workspace and terminals.
    #[command(subcommand)]
    Project(ProjectCommand),
    /// Notification history and focus mode.
    #[command(subcommand, alias = "notification")]
    Notifications(NotificationsCommand),
    /// Windows strata knows about.
    #[command(subcommand)]
    Window(WindowCommand),
    /// The scratch terminal: a floating terminal per project, shown over
    /// the workspace on a key.
    #[command(subcommand)]
    Scratch(ScratchCommand),
    /// Coding agents (Claude Code) and the hook they report through.
    #[command(subcommand)]
    Agent(AgentCommand),
    /// Project intake: each project's orchestrator conversation.
    #[command(subcommand)]
    Intake(IntakeCommand),
    /// Take a screenshot: a toast then offers Send to agent, Save and Copy.
    Screenshot {
        #[arg(value_enum)]
        target: ScreenshotTarget,
    },
    /// Record the screen: the share picker asks what (a screen, a window,
    /// a project or a region); run it again to stop. Once stopped, a toast
    /// offers Send to agent, Save and Copy.
    Record {
        #[arg(value_enum, default_value = "toggle")]
        action: RecordAction,
        /// What it hears when it starts; default `recordings.audio`.
        #[arg(long, value_enum)]
        audio: Option<RecordAudio>,
    },
    /// The screen-share picker xdg-desktop-portal-hyprland runs: offers
    /// its screens, projects, windows and a region in the palette and
    /// prints the choice for it. Not for running by hand.
    SharePicker {
        /// "Don't ask again" starts on (xdph's allow_token_by_default).
        #[arg(long)]
        allow_token: bool,
    },
    /// Hyprland's dialogs (an app not responding, a permission) as a
    /// strata card: takes hyprland-dialog's arguments and prints the chosen
    /// button's label. strata's stand-in hyprland-dialog runs it; not for
    /// running by hand.
    Dialog {
        /// The real hyprland-dialog, run with the same arguments whenever
        /// the card cannot be shown.
        #[arg(long)]
        fallback: Option<PathBuf>,
        /// hyprland-dialog's: --title, --apptitle, --text, --buttons "A;B".
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Keep awake: hold off the idle chain (lock, screens off, suspend).
    /// Without a subcommand, shows whether it is on.
    Awake {
        #[command(subcommand)]
        command: Option<AwakeCommand>,
    },
    /// strata's own sound level and mute (#425): how loud the sounds strata
    /// plays are, under the system volume. Without a subcommand, shows them.
    Sound {
        #[command(subcommand)]
        command: Option<SoundCommand>,
    },
    /// Apps' global shortcuts: the keys apps were allowed (through the
    /// portal), which work in every project.
    #[command(subcommand)]
    Shortcuts(ShortcutsCommand),
    /// The system tray: the items apps put there (Discord, Steam,
    /// nm-applet…).
    #[command(subcommand)]
    Tray(TrayCommand),
    /// App permissions: how the desktop portals tell a running app apart.
    #[command(subcommand)]
    Permissions(PermissionsCommand),
    /// Location (#431): whether apps may have it through GeoClue, and
    /// whether one is reading it. Without a subcommand, shows it.
    Location {
        #[command(subcommand)]
        command: Option<LocationCommand>,
    },
    /// The desktop's weather: what strata-core last read from Open-Meteo
    /// for programs.strata.location, with programs.strata.weather.enable on.
    /// Reading it sends nothing.
    Weather {
        /// Fetch it again now, whatever its age.
        #[arg(long)]
        refresh: bool,
    },
    /// Offer an overlay tile from a script (docs/external-tiles.md): owns
    /// the bus name APP, registers the tile, prints one line per event
    /// (`approval approved`, `action toggle true`) and takes one update per
    /// line on stdin (`value=Running…`), until stopped.
    Tile(TileArgs),
    /// Offer palette commands from a script (docs/external-commands.md): owns
    /// the bus name APP, sets the commands, prints one line per event
    /// (`approval approved`, `invoked <id>`, `view <id>`, `chosen <view>
    /// <item> <action>`, `dismissed <view> <reason>`) and takes
    /// `commands <json>` on stdin to replace them, and `open <token> <json>`,
    /// `update <view> <json>` and `close <view>` for views, until stopped.
    Command(CommandArgs),
    /// Be a share target from a script (docs/external-share.md): owns the
    /// bus name APP, offers one target in a capture's Send to…, and runs the
    /// program after `--` with each item sent to it on stdin, until stopped.
    /// Prints `approval approved`, `offered <share> <items>` and `done
    /// <share> sent|failed`.
    ShareTarget(ShareTargetArgs),
    /// The app badges strata shows (docs/external-badges.md): each app's
    /// count, progress and urgent flag, from the LauncherEntry signal.
    Badges {
        /// Also every badge with nothing to show, and who sent it.
        #[arg(long)]
        all: bool,
        /// The updates refused lately, and why (a claim that did not hold).
        #[arg(long)]
        refused: bool,
    },
    /// Send an app's badge from a script, as an app does (the LauncherEntry
    /// signal), until stopped: `strata badge org.example.App count=3
    /// urgent=true`, then one update per line on stdin. Owns the bus name
    /// APP, so strata takes the claim.
    Badge {
        /// The app's desktop id, without `.desktop`.
        app: String,
        /// `count=N`, `progress=0.4`, `urgent=true`, `count-visible=false`,
        /// `progress-visible=false`.
        updates: Vec<String>,
    },
    /// Print the state the UI draws (and follow it with --watch).
    State {
        /// Keep printing updates, one JSON object per line.
        #[arg(long)]
        watch: bool,
        /// Only these parts (repeatable).
        #[arg(long = "part")]
        parts: Vec<String>,
    },
    /// Check that strata-core is running.
    Ping,
    /// Call any method: `strata call project.list` or
    /// `strata call project.open '{"path": "/src/x"}'`.
    Call {
        method: String,
        /// JSON params.
        params: Option<String>,
    },
    /// Print a completion script for a shell: `strata completions zsh`.
    /// The package installs them already; this is for other installs.
    Completions {
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
}

#[derive(Subcommand)]
enum ProjectCommand {
    /// Open a project (creating it on first use) and switch to it. Its
    /// hidden windows come back and saved terminals are restored.
    Open {
        /// A directory in the repository, or an existing project's name.
        /// Defaults to the current directory.
        target: Option<String>,
    },
    /// List projects, most recently opened first.
    List,
    /// Hide a project's windows. Defaults to the focused project.
    Close { project: Option<String> },
    /// Back to the project the focused monitor showed before (Mod+Tab).
    Previous,
    /// Move a project to another monitor and show it there. Defaults to the
    /// focused project, and to the monitor after the one it is on. It
    /// belongs to that monitor from then on.
    Move {
        /// A project's name, id or path.
        project: Option<String>,
        /// A monitor's name, as `hyprctl monitors` prints it (`DP-2`).
        #[arg(long)]
        monitor: Option<String>,
    },
    /// Show or set the permission mode new hosted sessions in a project
    /// start in when none is picked for them: default (ask), acceptEdits,
    /// plan, auto or dontAsk (see `strata agent mode`), or none to leave it
    /// to Claude Code's settings. Never bypassPermissions, which is
    /// confirmed per agent. Existing sessions keep their own mode.
    Mode {
        /// A project's name, id or path (see `strata project list`).
        project: String,
        /// The mode; without one, shows the current default.
        mode: Option<String>,
    },
    /// Show or set the model new hosted sessions in a project start on when
    /// none is picked for them: an alias (sonnet, opus, haiku, fable, best,
    /// opusplan, opus[1m], ...) or a full model id (see `strata agent
    /// model`), or none to leave it to Claude Code's settings. A model
    /// picked for a session wins, `--model default` included. Existing
    /// sessions keep their own model.
    Model {
        /// A project's name, id or path (see `strata project list`).
        project: String,
        /// The model; without one, shows the current default.
        model: Option<String>,
    },
    /// Show or set what a project opens with when it opens with nothing in
    /// it (no saved terminals, no windows): `agents` (its agent window),
    /// `terminal` (a terminal at its root) and `app:<desktop id>` (an
    /// installed app, started in its root), in order:
    /// `strata project first-open notes terminal app:obsidian`. `nothing`
    /// opens nothing; `default` clears the project's own, so
    /// `programs.strata.projects.firstOpen` decides (the agent window unless
    /// set; a custom command goes there). Home opens with nothing. The
    /// palette's "<project> opens with…" sets the same.
    FirstOpen {
        /// A project's name, id or path (see `strata project list`).
        project: String,
        /// agents, terminal, app:<id>, nothing or default; with none, shows
        /// the current setting.
        what: Vec<String>,
    },
    /// Show or set what approving a design asks the agent for after it
    /// implements it: a pull request (--pr) and code review (--review),
    /// each on, off or default. `default` clears the project's own, so
    /// `programs.strata.agents.design.approve` decides (on when the
    /// project's origin is on github.com, unless set). Without either,
    /// shows the current setting; one given leaves the other as it is.
    Approve {
        /// A project's name, id or path (see `strata project list`).
        project: String,
        #[arg(long, value_enum)]
        pr: Option<FollowUp>,
        #[arg(long, value_enum)]
        review: Option<FollowUp>,
    },
    /// Give a project a new name. Only the name changes: its workspace,
    /// windows, terminals and agents stay as they are. Home keeps its name.
    Rename {
        /// A project's name, id or path (see `strata project list`).
        project: String,
        /// The new name.
        name: String,
    },
    /// Forget a project, for one whose repository moved or is gone: strata
    /// drops it and everything kept for it (saved terminals, intake
    /// conversation, ideas, agents' briefs, "always allow" rules). Nothing
    /// on disk is touched. It must be closed, with no windows or agents
    /// left; opening its directory again makes a new project.
    Forget {
        /// A project's name, id or path (see `strata project list`).
        project: String,
    },
    /// How long each project had focus this week (or since a day), by
    /// project and day. Idle time (2 minutes without input, even with a
    /// video playing) and locked time are left out.
    Time {
        /// The first day to count, YYYY-MM-DD; default this week's Monday.
        /// Past 7 days, the columns are weeks.
        #[arg(long)]
        since: Option<String>,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum RecordAction {
    /// Start a recording, or stop the one running.
    Toggle,
    /// Start a recording.
    Start,
    /// Stop the recording running.
    Stop,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum RecordAudio {
    /// No sound.
    None,
    /// The microphone (the default input).
    Mic,
    /// The system's sound (the default output).
    System,
    /// The microphone and the system's sound, in one track.
    Both,
}

impl RecordAudio {
    fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Mic => "mic",
            Self::System => "system",
            Self::Both => "both",
        }
    }
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ScreenshotTarget {
    /// An area, or a window, picked with the pointer.
    Region,
    /// The focused monitor.
    Screen,
    /// The focused window.
    Window,
}

impl ScreenshotTarget {
    fn as_str(self) -> &'static str {
        match self {
            Self::Region => "region",
            Self::Screen => "screen",
            Self::Window => "window",
        }
    }
}

#[derive(Subcommand)]
enum ScratchCommand {
    /// Show the focused project's scratch terminal (outside a project, the
    /// shared one in $HOME), starting it if needed; or hide the shown one.
    Toggle,
    /// Hide the shown scratch terminal, if any.
    Hide,
}

#[derive(Subcommand)]
enum NotificationsCommand {
    /// Show the history, newest first (* marks unread).
    List {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Delete the history, closing every open notification; with --app,
    /// only that application's.
    Clear {
        /// The application name, as `list` shows it.
        #[arg(long)]
        app: Option<String>,
    },
    /// Turn focus mode on or off for a project (toggles the focused
    /// project by default). In focus mode only critical notifications and
    /// the project's own agents interrupt; the rest go to the history.
    Focus {
        /// A project id, name, workspace or path.
        project: Option<String>,
        #[arg(long, conflicts_with = "off")]
        on: bool,
        #[arg(long)]
        off: bool,
        /// Turn it on for a while, then off by itself: `90` or `90m`
        /// (minutes), `2h`, `1h30m`; a week at most.
        #[arg(long = "for", value_name = "DURATION", conflicts_with = "off")]
        duration: Option<String>,
    },
    /// Set an app's rule: --mute (its notifications go only to the history,
    /// already read), --no-toasts (to the history, unread, never a toast),
    /// --silent (toasts, but no sound) or --clear. Without an app, list the
    /// rules. Rules from programs.strata.notifications cannot be changed
    /// here.
    Rule {
        /// The application name, as `list` shows it (any case).
        app: Option<String>,
        #[arg(long, requires = "app", conflicts_with_all = ["no_toasts", "silent", "clear"])]
        mute: bool,
        #[arg(long, requires = "app", conflicts_with_all = ["silent", "clear"])]
        no_toasts: bool,
        #[arg(long, requires = "app", conflicts_with = "clear")]
        silent: bool,
        #[arg(long, requires = "app")]
        clear: bool,
    },
    /// Count every screen share as ended, so toasts show again. For when a
    /// share ended without Hyprland saying so (the capturing app died).
    EndSharing,
}

#[derive(Subcommand)]
enum AgentCommand {
    /// List agents and their states.
    List,
    /// Forget an agent whose end strata missed.
    Forget { id: String },
    /// Stop a hosted agent: end its turn and close its Claude Code process.
    /// It keeps its conversation; the next prompt resumes it.
    Stop { id: String },
    /// Send a hosted agent a prompt. One that is working takes it into its
    /// turn or as the next one; a stopped one is resumed first. Its
    /// design's and review's unsent notes go with it.
    Prompt {
        id: String,
        /// The prompt (several words are joined by spaces).
        #[arg(required = true)]
        prompt: Vec<String>,
    },
    /// Rename a hosted agent: its title in strata and its Claude Code
    /// session's name. Its branch and worktree keep their name.
    Rename {
        id: String,
        /// Plain text, one line; cut to 60 characters.
        #[arg(required = true, num_args = 1..)]
        title: Vec<String>,
    },
    /// Set a hosted agent's model: an alias Claude Code takes (sonnet,
    /// opus, haiku, fable, best, opusplan, opus[1m], ...), a full model
    /// id, or `default`. A running session switches at once; otherwise it
    /// starts with it next time.
    Model { id: String, model: String },
    /// Set a hosted agent's permission mode: default (ask), acceptEdits,
    /// plan, auto (Claude Code's classifier decides), dontAsk (deny what is
    /// not pre-allowed) or bypassPermissions (allow everything; needs
    /// --yes, and restarts a running session).
    Mode {
        id: String,
        mode: String,
        /// Confirm bypassPermissions: every tool, commands and edits
        /// included, runs in the agent's worktree without asking.
        #[arg(long)]
        yes: bool,
    },
    /// Set how much of a hosted agent goes to your phone, once remote
    /// control is set up (docs/proposals/phone-approvals.md): `requests`
    /// (or `on`) sends its permission requests and questions;
    /// `conversation` also its prompts and final replies (with relaying
    /// conversations on); `off`, nothing. Off by default.
    Remote {
        id: String,
        #[arg(value_parser = ["on", "off", "requests", "conversation"])]
        state: String,
    },
    /// List the worktrees strata made for hosted agents, and which belong
    /// to no agent any more.
    Worktrees,
    /// List closed sessions: hosted agents closed with their worktree kept,
    /// most recently closed first, with what is left of each.
    Closed {
        /// Only this project's (its name, id or path).
        #[arg(long)]
        project: Option<String>,
    },
    /// Reopen a closed session, from `strata agent closed`, and show it in
    /// its agent window. Its next prompt continues the conversation in its
    /// worktree.
    Reopen { id: String },
    /// Throw away a hosted agent's work: stop it, remove its worktree and
    /// its branch, and forget it. Also takes a forgotten agent's id, from
    /// `strata agent worktrees` or `strata agent closed`.
    Discard { id: String },
    /// Merge a finished hosted agent's branch into the branch the
    /// project's checkout is on, and close its review. Refused, with
    /// nothing changed, if either checkout has uncommitted changes or the
    /// merge would conflict.
    Merge { id: String },
    /// Rebase a hosted agent's branch, in its worktree, onto the branch
    /// the project's checkout is on. Refused, with nothing changed, on
    /// uncommitted changes or a conflict.
    Rebase { id: String },
    /// Push a finished hosted agent's branch to origin and open a pull
    /// request on GitHub into the branch the project's checkout is on,
    /// titled and described by a model from the session's brief and work;
    /// shows them and asks first. Updates the pull request already open
    /// from the branch, if there is one. Needs `gh` signed in. Refused,
    /// with nothing changed, while the agent works or on uncommitted work.
    Pr {
        id: String,
        /// Do not ask: open it as written. Needed without a terminal.
        #[arg(long)]
        yes: bool,
    },
    /// Close a hosted agent's review, leaving its branch and worktree, so
    /// it can carry on in its conversation.
    Dismiss { id: String },
    /// What agents spent this week (or since a day), by project and agent.
    /// Estimates from API list prices: on a subscription, usage, not a bill.
    Spend {
        /// The first day to count, YYYY-MM-DD; default this week's Monday.
        #[arg(long)]
        since: Option<String>,
    },
    /// List what hosted agents are waiting on: permission requests,
    /// questions and plans.
    Requests,
    /// Answer a request: allow, always (allow this tool in this project
    /// from now on), or deny. A question takes --text instead. A plan
    /// (ExitPlanMode) takes --approve-plan, or deny to keep planning (with
    /// --reason, and the design's unsent notes). Approving a plan approves
    /// the design the agent shows with it, and asks for a pull request and
    /// code review as --pr and --review say (the project's setting without
    /// them; see `strata project approve`); --text goes with it, and
    /// --with-notes sends the design's unsent notes too (refused while there
    /// are some without it).
    Answer {
        /// The request's id, from `strata agent requests`.
        id: i64,
        decision: Option<CliDecision>,
        /// Approve a plan: the only way one is allowed.
        #[arg(long, conflicts_with_all = ["decision", "reason"])]
        approve_plan: bool,
        /// With --approve-plan: ask for a pull request after implementing.
        #[arg(long, value_enum, conflicts_with_all = ["decision"])]
        pr: Option<OnOff>,
        /// With --approve-plan: ask for code review once done.
        #[arg(long, value_enum, conflicts_with_all = ["decision"])]
        review: Option<OnOff>,
        /// With --approve-plan: the design's unsent notes go with it.
        #[arg(long, conflicts_with_all = ["decision"])]
        with_notes: bool,
        /// Why, with deny: the agent reads it.
        #[arg(long, requires = "decision")]
        reason: Option<String>,
        /// The answer to a question; once per question if it asks several.
        #[arg(long, conflicts_with = "decision")]
        text: Vec<String>,
    },
    /// List "always allow" rules, or revoke one.
    Rules {
        #[command(subcommand)]
        command: Option<RulesCommand>,
    },
    /// Hand a hosted agent over to a terminal: stop it, then open a
    /// terminal in its worktree running `claude --resume <session>`. strata
    /// watches it through hooks from then on, like any terminal agent.
    HandOff { id: String },
    /// Open an HTML design for a hosted agent: a file in its worktree
    /// (usually under .strata/design/), shown in the design window, where
    /// notes pinned to it go to the agent with your next prompt. Opening
    /// the same file again reloads it as a new revision; another file
    /// hides the shown one, which strata keeps (its unsent notes go).
    /// --list lists designs, newest opened first; --id shows one of the
    /// agent's again; --forget deletes one (the file stays); --close hides
    /// the shown one, dropping unsent notes.
    #[command(group(
        clap::ArgGroup::new("what")
            .required(true)
            .args(["path", "design", "forget", "close", "list"])
    ))]
    Design {
        /// The agent; with --list, only its designs (all agents' without).
        #[arg(required_unless_present = "list")]
        id: Option<String>,
        /// The .html file, relative to the agent's worktree (or absolute,
        /// inside it).
        path: Option<String>,
        /// Show the agent's design with this id (from --list) again.
        #[arg(long = "id", value_name = "DESIGN")]
        design: Option<i64>,
        /// Forget the agent's design with this id: its record and notes
        /// go, the file stays.
        #[arg(long, value_name = "DESIGN")]
        forget: Option<i64>,
        #[arg(long)]
        close: bool,
        #[arg(long)]
        list: bool,
    },
    /// Open an agent's session in its project's agent window (the shell
    /// switches to the project and selects the agent's tab).
    Show { id: String },
    /// Start a hosted agent on a prompt, in a new git worktree and branch
    /// of a project's repository, and open its session in the project's
    /// agent window. Without --project, the repository the current
    /// directory is in.
    Spawn {
        /// A project's name, id or path (see `strata project list`).
        #[arg(long)]
        project: Option<String>,
        /// The worktree and branch name; made from the prompt by default.
        #[arg(long)]
        name: Option<String>,
        /// Its title, shown at once and given to Claude Code's session;
        /// asked for after the first reply by default.
        #[arg(long)]
        title: Option<String>,
        /// The model it starts with (see `strata agent model`); Claude
        /// Code's default without it.
        #[arg(long)]
        model: Option<String>,
        /// The permission mode it starts with (see `strata agent mode`);
        /// Claude Code's settings decide without it.
        #[arg(long)]
        mode: Option<String>,
        /// Confirm --mode bypassPermissions.
        #[arg(long)]
        yes: bool,
        /// The agent's first prompt (several words are joined by spaces).
        #[arg(required = true)]
        prompt: Vec<String>,
    },
    /// Run by an agent CLI's hooks: forwards the event JSON on stdin to
    /// strata-core. Never prints, never fails, gives up after a second:
    /// whatever happens to strata, the agent is not disturbed.
    Hook {
        /// Which CLI is calling.
        #[arg(long, default_value = "claude-code")]
        adapter: String,
    },
}

#[derive(Subcommand)]
enum IntakeCommand {
    /// Start the session the project's intake conversation proposes, as
    /// its proposal card's Start does, and open it in the project's agent
    /// window. The conversation then begins anew.
    Start {
        /// A project's name, id or path (see `strata project list`).
        project: String,
    },
    /// Put the project's intake on your phone, or take it off: its own
    /// Discord channel, whichever conversation is current. Needs remote
    /// control set up with relaying conversations on
    /// (docs/proposals/phone-approvals.md).
    Remote {
        /// A project's name, id or path (see `strata project list`).
        project: String,
        state: OnOff,
    },
}

/// A follow-up approving a design asks for, per project.
#[derive(Clone, Copy, clap::ValueEnum)]
enum FollowUp {
    On,
    Off,
    /// The daemon's default.
    Default,
}

impl FollowUp {
    fn value(self) -> Value {
        match self {
            Self::On => json!(true),
            Self::Off => json!(false),
            Self::Default => Value::Null,
        }
    }
}

/// Whether one approval asks for a follow-up.
#[derive(Clone, Copy, clap::ValueEnum)]
enum OnOff {
    On,
    Off,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum CliDecision {
    Allow,
    /// Allow, and from now on this tool in this project.
    Always,
    Deny,
}

#[derive(Subcommand)]
enum RulesCommand {
    /// List the rules (the default).
    List,
    /// Revoke a rule: that tool asks again.
    Revoke { id: i64 },
}

#[derive(Subcommand)]
enum ShortcutsCommand {
    /// Every app shortcut, its app and its key.
    List,
    /// Take back one of an app's shortcuts, or all of them: the key is
    /// unbound, and the app asks again the next time it wants it.
    Remove {
        /// The app id, as `list` shows it (`""` for apps with no id).
        app: String,
        /// The shortcut's id; without it, all of the app's.
        id: Option<String>,
    },
}

#[derive(clap::Args)]
struct TileArgs {
    /// The app id, also the bus name the command owns
    /// (`org.example.Backup`).
    #[arg(long)]
    app: String,
    /// The tile's id within the app: a-z, 0-9 and -.
    #[arg(long)]
    id: String,
    #[arg(long, value_enum)]
    kind: TileKind,
    /// The eyebrow, and the tile's name when it asks for approval.
    #[arg(long)]
    label: Option<String>,
    #[arg(long)]
    value: Option<String>,
    #[arg(long)]
    detail: Option<String>,
    /// One of strata's glyph names.
    #[arg(long)]
    glyph: Option<String>,
    /// A line icon as SVG path data on a 24-unit grid.
    #[arg(long)]
    glyph_path: Option<String>,
    /// A theme icon name (its -symbolic variant is tried first).
    #[arg(long)]
    icon: Option<String>,
    /// A toggle starts on.
    #[arg(long)]
    on: bool,
    /// A slider's level, 0 to 1.
    #[arg(long)]
    level: Option<f64>,
    /// How far along the tile's work is, 0 to 1, shown as a fill across
    /// the tile; below 0, none. Not for a slider.
    #[arg(long, allow_negative_numbers = true)]
    progress: Option<f64>,
    /// The tile starts busy: a band sweeps across it while there is no
    /// progress. Not for a slider.
    #[arg(long)]
    busy: bool,
    /// Menu rows, as a JSON array of {id, label, meta, current, glyph}.
    #[arg(long)]
    items: Option<String>,
    #[arg(long)]
    items_title: Option<String>,
}

#[derive(clap::Args)]
struct ShareTargetArgs {
    /// The app id, also the bus name the command owns
    /// (`org.example.Uploader`).
    #[arg(long)]
    app: String,
    /// The target's id (a-z, 0-9 and -).
    #[arg(long)]
    id: String,
    /// What Send to… shows for it, after the app's name.
    #[arg(long)]
    label: String,
    /// A type it takes (`image/png`, `image/*`); repeatable.
    #[arg(long = "accepts", value_name = "MIME", required = true)]
    accepts: Vec<String>,
    /// It takes more than one item at once (the program runs once each).
    #[arg(long)]
    multiple: bool,
    /// The program to run for each item, and its arguments: the item is on
    /// its stdin, its type, name and size in STRATA_SHARE_MIME,
    /// STRATA_SHARE_NAME and STRATA_SHARE_SIZE.
    #[arg(last = true, required = true, value_name = "PROGRAM")]
    run: Vec<String>,
}

#[derive(clap::Args)]
struct CommandArgs {
    /// The app id, also the bus name the command owns
    /// (`org.example.Backup`).
    #[arg(long)]
    app: String,
    /// A command, `<id>=<label>` (id: a-z, 0-9 and -); repeatable.
    #[arg(long = "command", value_name = "ID=LABEL")]
    commands: Vec<String>,
    /// A command that opens a view of the app's (`invoked <id> <token>`);
    /// repeatable.
    #[arg(long = "opens", value_name = "ID")]
    opens: Vec<String>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum TileKind {
    Toggle,
    Menu,
    Button,
    Text,
    Slider,
}

impl TileArgs {
    fn into_args(self) -> tile::Args {
        let kind = match self.kind {
            TileKind::Toggle => "toggle",
            TileKind::Menu => "menu",
            TileKind::Button => "button",
            TileKind::Text => "text",
            TileKind::Slider => "slider",
        };
        let mut keys = vec![("kind".to_owned(), kind.to_owned())];
        for (k, v) in [
            ("label", self.label),
            ("value", self.value),
            ("detail", self.detail),
            ("glyph", self.glyph),
            ("glyph-path", self.glyph_path),
            ("icon", self.icon),
            ("level", self.level.map(|l| l.to_string())),
            ("progress", self.progress.map(|p| p.to_string())),
            ("items", self.items),
            ("items-title", self.items_title),
        ] {
            if let Some(v) = v {
                keys.push((k.to_owned(), v));
            }
        }
        if self.on {
            keys.push(("on".to_owned(), "true".to_owned()));
        }
        if self.busy {
            keys.push(("busy".to_owned(), "true".to_owned()));
        }
        tile::Args {
            app: self.app,
            id: self.id,
            keys,
        }
    }
}

#[derive(Subcommand)]
enum TrayCommand {
    /// Every tray item: its id, app, status and title.
    List,
    /// Click an item: bring its app forward.
    Activate {
        /// The item's id, or its app id, `Id` or title, as `list` shows
        /// them (case-insensitive, and it must match one item).
        item: String,
    },
}

#[derive(Subcommand)]
enum SoundCommand {
    /// Set the level: `60` (percent), or a step, `+5` or `-5`. A new level
    /// unmutes, and plays a preview at it, at once.
    Level {
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    /// Mute strata's sounds (toasts carry on; not focus mode), unmute them,
    /// or toggle (the default).
    Mute {
        #[arg(value_enum, default_value = "toggle")]
        to: MuteTo,
    },
    /// The system volume just changed: play the volume keys' sound, if
    /// `notifications.sound.events.volume` is on (#422). The volume keys
    /// run this; a held key's sounds are kept apart.
    VolumeChanged,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum MuteTo {
    On,
    Off,
    Toggle,
}

#[derive(Subcommand)]
enum PermissionsCommand {
    /// Show the app id the portals find for a running app: its systemd
    /// unit, the id read from it, whether that has a desktop entry, and the
    /// key for programs.strata.permissions.
    Whoami {
        /// A pid, or a window's address (`0x…`, from `strata window list`).
        #[arg(value_parser = whoami_target)]
        target: Value,
    },
}

/// `permissions.whoami`'s params for a pid or a window's address.
fn whoami_target(text: &str) -> Result<Value, String> {
    let hex = |h: &str| !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit());
    if text.strip_prefix("0x").is_some_and(hex) {
        return Ok(json!({ "window": text }));
    }
    match text.parse::<u32>() {
        Ok(pid) if pid > 0 => Ok(json!({ "pid": pid })),
        _ => Err("not a pid or a window's address (0x…, from `strata window list`)".into()),
    }
}

#[derive(Subcommand)]
enum LocationCommand {
    /// Let apps have the location (Flatpaks are still asked).
    On,
    /// No app gets the location, until turned on again.
    Off,
}

#[derive(Subcommand)]
enum AwakeCommand {
    /// Keep awake until turned off.
    On,
    /// Stop keeping awake: idling locks, turns the screens off and
    /// suspends again.
    Off,
    /// Keep awake for a while: `90` or `90m` (minutes), `2h`.
    For { duration: String },
}

#[derive(Subcommand)]
enum WindowCommand {
    /// List windows, with the project each belongs to.
    List,
    /// Focus a window by address, showing its project if hidden.
    Focus { address: String },
    /// Send a window to the project shown on another monitor; focus stays.
    /// Defaults to the focused window and the monitor after its own.
    MoveMonitor {
        #[arg(long)]
        address: Option<String>,
        /// A monitor's name (`DP-2`).
        #[arg(long)]
        monitor: Option<String>,
    },
    /// Send a window (the focused one by default) to the project the
    /// focused monitor showed before, and follow it (Mod+Shift+Tab).
    ToPrevious {
        #[arg(long)]
        address: Option<String>,
    },
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        // clap exits 2 on a usage error, which Claude Code reads as "block
        // this tool call / prompt". A hook command line this build does not
        // understand (a flag from a newer strata, say) must still exit 0,
        // silently.
        Err(err)
            if !matches!(
                err.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) && is_hook_invocation(std::env::args()) =>
        {
            return ExitCode::SUCCESS
        }
        Err(err) => err.exit(),
    };
    // The hook must never fail or print, so it skips the usual error path.
    if let Command::Agent(AgentCommand::Hook { adapter }) = &cli.command {
        hook::run(adapter);
        return ExitCode::SUCCESS;
    }
    // The share picker answers xdph on stdout, and cancels on any error.
    if let Command::SharePicker { allow_token } = &cli.command {
        return share_picker::run(*allow_token);
    }
    // The dialog answers Hyprland on stdout, and falls back on any error.
    if let Command::Dialog { fallback, args } = &cli.command {
        return dialog::run(fallback.as_deref(), args);
    }
    // Completions need no daemon.
    if let Command::Completions { shell } = &cli.command {
        use clap::CommandFactory;
        clap_complete::generate(
            *shell,
            &mut Cli::command(),
            "strata",
            &mut std::io::stdout(),
        );
        return ExitCode::SUCCESS;
    }
    // A tile is offered over D-Bus, not the daemon's socket.
    if matches!(cli.command, Command::Tile(_)) {
        let Command::Tile(args) = cli.command else {
            unreachable!()
        };
        return match tile::run(args.into_args()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("strata tile: {err}");
                ExitCode::FAILURE
            }
        };
    }
    // And a script's badge.
    if matches!(cli.command, Command::Badge { .. }) {
        let Command::Badge { app, updates } = cli.command else {
            unreachable!()
        };
        return match badge::run(badge::Args { app, updates }) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("strata badge: {err}");
                ExitCode::FAILURE
            }
        };
    }
    // So are a script's palette commands.
    if matches!(cli.command, Command::Command(_)) {
        let Command::Command(args) = cli.command else {
            unreachable!()
        };
        let args = command::Args {
            app: args.app,
            commands: args.commands,
            opens: args.opens,
        };
        return match command::run(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("strata command: {err}");
                ExitCode::FAILURE
            }
        };
    }
    // And a script's share target.
    if matches!(cli.command, Command::ShareTarget(_)) {
        let Command::ShareTarget(args) = cli.command else {
            unreachable!()
        };
        let args = share_target::Args {
            app: args.app,
            id: args.id,
            label: args.label,
            accepts: args.accepts,
            multiple: args.multiple,
            run: args.run,
        };
        return match share_target::run(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("strata share-target: {err}");
                ExitCode::FAILURE
            }
        };
    }
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("strata: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Whether the command line is `strata ... agent hook ...`.
fn is_hook_invocation(args: impl Iterator<Item = String>) -> bool {
    let args: Vec<String> = args.skip(1).collect();
    args.windows(2).any(|w| w[0] == "agent" && w[1] == "hook")
}

fn run(cli: Cli) -> Result<(), String> {
    let mut client = Client::connect_default().map_err(|e| e.to_string())?;
    let json_out = cli.json;

    match cli.command {
        Command::Ping => {
            let reply = call(&mut client, "core.ping", Value::Null)?;
            print_or(json_out, &reply, || {
                format!(
                    "strata-core {} (protocol {})",
                    reply["version"].as_str().unwrap_or("?"),
                    reply["protocol"]
                )
            });
        }
        Command::Project(ProjectCommand::Open { target }) => {
            let reply = call(&mut client, "project.open", open_params(target)?)?;
            print_or(json_out, &reply, || {
                let name = clean(reply["project"]["name"].as_str().unwrap_or("?"));
                let shown = reply["shown"].as_u64().unwrap_or(0);
                let launched = reply["launched"].as_u64().unwrap_or(0);
                let mut line = format!("opened {name}");
                if shown > 0 {
                    line += &format!(", {shown} window(s) shown");
                }
                if launched > 0 {
                    line += &format!(", {launched} terminal(s) or program(s) started");
                }
                if reply["agents"].as_bool() == Some(true) {
                    line += ", its agent window asked for";
                }
                line
            });
        }
        Command::Project(ProjectCommand::List) => {
            let reply = call(&mut client, "project.list", Value::Null)?;
            let projects: Vec<ProjectInfo> = parse(&reply)?;
            print_or(json_out, &reply, || {
                projects
                    .iter()
                    .map(|p| {
                        let state = if p.active {
                            "active"
                        } else if p.open {
                            "open"
                        } else {
                            "closed"
                        };
                        format!(
                            "{:<4} {:<20} {:<7} {:>2} win  {}",
                            p.id,
                            clean(&p.name),
                            state,
                            p.windows,
                            clean(&p.path)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        }
        Command::Project(ProjectCommand::Close { project }) => {
            let params = match project {
                Some(p) => json!({ "project": p }),
                None => Value::Null,
            };
            let reply = call(&mut client, "project.close", params)?;
            print_or(json_out, &reply, || {
                format!("closed {}", clean(reply["name"].as_str().unwrap_or("?")))
            });
        }
        Command::Project(ProjectCommand::Previous) => {
            let reply = call(&mut client, "project.previous", Value::Null)?;
            print_or(json_out, &reply, || {
                match (reply["project"]["name"].as_str(), reply["hidden"].as_str()) {
                    (Some(name), Some(hidden)) => {
                        let space = hidden.strip_prefix("special:").unwrap_or(hidden);
                        format!("left {}, back to {}", clean(space), clean(name))
                    }
                    (Some(name), None) => format!("back to {}", clean(name)),
                    (None, _) => "no previous project on this monitor".into(),
                }
            });
        }
        Command::Project(ProjectCommand::Move { project, monitor }) => {
            let reply = call(
                &mut client,
                "project.moveToMonitor",
                json!({ "project": project, "monitor": monitor }),
            )?;
            print_or(json_out, &reply, || {
                let name = clean(reply["name"].as_str().unwrap_or("?"));
                match reply["monitor"].as_str() {
                    Some(m) => format!("{name} is on {}", clean(m)),
                    None => format!("{name} is on no monitor"),
                }
            });
        }
        Command::Project(ProjectCommand::Mode { project, mode }) => {
            let reply = match mode {
                Some(mode) => {
                    let mode = if mode == "none" {
                        Value::Null
                    } else {
                        json!(mode)
                    };
                    call(
                        &mut client,
                        "project.defaultMode",
                        json!({ "project": project, "mode": mode }),
                    )?
                }
                None => project_info(&mut client, &project)?,
            };
            print_or(json_out, &reply, || {
                let name = clean(reply["name"].as_str().unwrap_or("?"));
                match reply["defaultPermissionMode"].as_str() {
                    Some(mode) => format!("new sessions in {name} start in {}", clean(mode)),
                    None => format!("new sessions in {name} start in Claude Code's default mode"),
                }
            });
        }
        Command::Project(ProjectCommand::Model { project, model }) => {
            let reply = match model {
                Some(model) => {
                    let model = if model == "none" {
                        Value::Null
                    } else {
                        json!(model)
                    };
                    call(
                        &mut client,
                        "project.defaultModel",
                        json!({ "project": project, "model": model }),
                    )?
                }
                None => project_info(&mut client, &project)?,
            };
            print_or(json_out, &reply, || {
                let name = clean(reply["name"].as_str().unwrap_or("?"));
                match reply["defaultModel"].as_str() {
                    Some(model) => format!("new sessions in {name} start on {}", clean(model)),
                    None => format!("new sessions in {name} start on Claude Code's default model"),
                }
            });
        }
        Command::Project(ProjectCommand::Approve {
            project,
            pr,
            review,
        }) => {
            let current = project_info(&mut client, &project)?;
            let reply = if pr.is_none() && review.is_none() {
                current
            } else {
                let keep = |given: Option<FollowUp>, field: &str| {
                    given.map_or_else(|| current[field].clone(), FollowUp::value)
                };
                call(
                    &mut client,
                    "project.approve",
                    json!({
                        "project": project,
                        "pullRequest": keep(pr, "approvePullRequest"),
                        "codeReview": keep(review, "approveCodeReview"),
                    }),
                )?
            };
            print_or(json_out, &reply, || {
                let name = clean(reply["name"].as_str().unwrap_or("?"));
                let said = |v: &Value| match v.as_bool() {
                    Some(true) => "on",
                    Some(false) => "off",
                    None => "default",
                };
                format!(
                    "approving a design in {name} asks for a pull request: {}, code review: {} \
                     (default: programs.strata.agents.design.approve, else on with a GitHub origin)",
                    said(&reply["approvePullRequest"]),
                    said(&reply["approveCodeReview"])
                )
            });
        }
        Command::Project(ProjectCommand::FirstOpen { project, what }) => {
            let reply = match first_open_value(&what)? {
                Some(first_open) => call(
                    &mut client,
                    "project.firstOpen",
                    json!({ "project": project, "firstOpen": first_open }),
                )?,
                None => project_info(&mut client, &project)?,
            };
            print_or(json_out, &reply, || {
                let name = clean(reply["name"].as_str().unwrap_or("?"));
                if reply["home"].as_bool() == Some(true) {
                    return format!("{name} opens with nothing");
                }
                match serde_json::from_value::<Option<Vec<strata_ipc::Opener>>>(
                    reply["firstOpen"].clone(),
                ) {
                    Ok(Some(list)) if list.is_empty() => {
                        format!("{name} opens with nothing when empty")
                    }
                    Ok(Some(list)) => format!(
                        "{name} opens with {} when empty",
                        clean(
                            &list
                                .iter()
                                .map(|o| o.to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    ),
                    _ => format!(
                        "{name} opens with the default when empty \
                         (programs.strata.projects.firstOpen; the agent window unless set)"
                    ),
                }
            });
        }
        Command::Project(ProjectCommand::Rename { project, name }) => {
            let reply = call(
                &mut client,
                "project.rename",
                json!({ "project": project, "name": name }),
            )?;
            print_or(json_out, &reply, || {
                format!(
                    "renamed {} to {}",
                    clean(&project),
                    clean(reply["name"].as_str().unwrap_or("?"))
                )
            });
        }
        Command::Project(ProjectCommand::Forget { project }) => {
            let reply = call(&mut client, "project.forget", json!({ "project": project }))?;
            print_or(json_out, &reply, || {
                format!(
                    "forgot {} ({})",
                    clean(reply["name"].as_str().unwrap_or("?")),
                    clean(reply["path"].as_str().unwrap_or("?"))
                )
            });
        }
        Command::Badges { all, refused } => {
            let reply = call(&mut client, "badges.list", Value::Null)?;
            print_or(json_out, &reply, || badges_text(&reply, all, refused));
        }
        Command::Badge { .. } => unreachable!("sent over D-Bus above"),
        Command::Window(WindowCommand::List) => {
            let reply = call(&mut client, "window.list", Value::Null)?;
            let windows: Vec<WindowInfo> = parse(&reply)?;
            print_or(json_out, &reply, || {
                windows
                    .iter()
                    .map(|w| {
                        format!(
                            "{:<16} {:<20} {:<24} {}",
                            clean(&w.address),
                            clean(&w.class),
                            clean(&w.workspace),
                            clean(&w.title)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        }
        Command::Window(WindowCommand::Focus { address }) => {
            call(&mut client, "window.focus", json!({ "address": address }))?;
        }
        Command::Window(WindowCommand::MoveMonitor { address, monitor }) => {
            let reply = call(
                &mut client,
                "window.moveToMonitor",
                json!({ "address": address, "monitor": monitor }),
            )?;
            print_or(json_out, &reply, || {
                if reply["moved"] == json!(true) {
                    "moved".into()
                } else {
                    "no other monitor".into()
                }
            });
        }
        Command::Window(WindowCommand::ToPrevious { address }) => {
            let reply = call(
                &mut client,
                "window.toPrevious",
                json!({ "address": address }),
            )?;
            print_or(json_out, &reply, || {
                if reply["moved"] == json!(true) {
                    "moved".into()
                } else {
                    "no previous project on this monitor".into()
                }
            });
        }
        Command::Scratch(ScratchCommand::Toggle) => {
            let reply = call(&mut client, "scratch.toggle", Value::Null)?;
            print_or(json_out, &reply, || {
                if reply["shown"] == json!(true) {
                    "scratch shown".to_owned()
                } else {
                    "scratch hidden".to_owned()
                }
            });
        }
        Command::SharePicker { .. } => unreachable!("handled in main"),
        Command::Dialog { .. } => unreachable!("handled in main"),
        Command::Completions { .. } => unreachable!("handled in main"),
        Command::Tile(_) | Command::Command(_) | Command::ShareTarget(_) => {
            unreachable!("handled in main")
        }
        Command::Screenshot { target } => {
            call(
                &mut client,
                "screenshot.take",
                json!({ "target": target.as_str() }),
            )?;
        }
        Command::Record { action, audio } => {
            let (method, params) = match action {
                RecordAction::Toggle => ("recording.toggle", audio),
                RecordAction::Start => ("recording.start", audio),
                RecordAction::Stop => ("recording.stop", None),
            };
            let params = match params {
                Some(audio) => json!({ "audio": audio.as_str() }),
                None => json!({}),
            };
            call(&mut client, method, params)?;
        }
        Command::Scratch(ScratchCommand::Hide) => {
            call(&mut client, "scratch.hide", Value::Null)?;
        }
        Command::Notifications(NotificationsCommand::List { limit }) => {
            let reply = call(&mut client, "notifications.list", json!({ "limit": limit }))?;
            print_or(json_out, &reply, || {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                reply
                    .as_array()
                    .map(|rows| {
                        rows.iter()
                            .map(|n| history_line(n, now))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            });
        }
        Command::Agent(AgentCommand::List) => {
            let reply = call(&mut client, "agent.list", Value::Null)?;
            print_or(json_out, &reply, || {
                reply
                    .as_array()
                    .map(|agents| {
                        agents
                            .iter()
                            .map(|a| {
                                let text = |k: &str| clean(a[k].as_str().unwrap_or("-"));
                                format!(
                                    "{:<18} {:<16} {:<16} {}  ({})",
                                    text("state"),
                                    clean(
                                        a["title"].as_str().or(a["name"].as_str()).unwrap_or("-")
                                    ),
                                    text("projectName"),
                                    text("detail"),
                                    text("id"),
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            });
        }
        Command::Notifications(NotificationsCommand::Clear { app }) => {
            let params = match app {
                Some(app) => json!({ "app": app }),
                None => Value::Null,
            };
            let reply = call(&mut client, "notifications.clear", params)?;
            print_or(json_out, &reply, || {
                format!("removed {}", reply["removed"].as_u64().unwrap_or(0))
            });
        }
        Command::Notifications(NotificationsCommand::Focus {
            project,
            on,
            off,
            duration,
        }) => {
            let mut params = serde_json::Map::new();
            if let Some(project) = project {
                params.insert("project".into(), json!(project));
            }
            if on || off {
                params.insert("enabled".into(), json!(on));
            }
            if let Some(duration) = duration {
                params.insert("minutes".into(), json!(focus_minutes(&duration)?));
            }
            let reply = call(&mut client, "notifications.focus", Value::Object(params))?;
            print_or(json_out, &reply, || describe_focus(&reply, now_ms()));
        }
        Command::Notifications(NotificationsCommand::Rule {
            app,
            mute,
            no_toasts,
            silent,
            clear,
        }) => match app {
            None => {
                let reply = call(&mut client, "notifications.rules", json!({}))?;
                print_or(json_out, &reply, || describe_rules(&reply));
            }
            Some(app) => {
                let rule = match (mute, no_toasts, silent, clear) {
                    (true, ..) => json!("mute"),
                    (_, true, ..) => json!("noToasts"),
                    (_, _, true, _) => json!("silent"),
                    (.., true) => Value::Null,
                    _ => return Err("give --mute, --no-toasts, --silent or --clear".into()),
                };
                let reply = call(
                    &mut client,
                    "notifications.rule",
                    json!({ "app": app, "rule": rule }),
                )?;
                print_or(json_out, &reply, || {
                    format!(
                        "{}: {}",
                        clean(reply["app"].as_str().unwrap_or_default()),
                        describe_rule(reply["rule"].as_str())
                    )
                });
            }
        },
        Command::Notifications(NotificationsCommand::EndSharing) => {
            let reply = call(&mut client, "notifications.endSharing", json!({}))?;
            print_or(json_out, &reply, || "toasts show again".to_owned());
        }
        Command::Agent(AgentCommand::Forget { id }) => {
            call(&mut client, "agent.forget", json!({ "id": id }))?;
        }
        Command::Agent(AgentCommand::Stop { id }) => {
            call(&mut client, "agent.stop", json!({ "id": id }))?;
        }
        Command::Agent(AgentCommand::Prompt { id, prompt }) => {
            let reply = call(
                &mut client,
                "agent.prompt",
                json!({ "id": id, "prompt": prompt.join(" ") }),
            )?;
            print_or(json_out, &reply, || format!("sent to {id}"));
        }
        Command::Agent(AgentCommand::Rename { id, title }) => {
            let reply = call(
                &mut client,
                "agent.rename",
                json!({ "id": id, "title": title.join(" ") }),
            )?;
            print_or(json_out, &reply, || {
                let title = clean(reply["title"].as_str().unwrap_or("?"));
                match reply["applied"].as_str() {
                    Some("pending") => format!(
                        "renamed {id} to \"{title}\"; Claude Code's session takes the name after its next turn"
                    ),
                    _ => format!("renamed {id} to \"{title}\""),
                }
            });
        }
        Command::Agent(AgentCommand::Model { id, model }) => {
            let reply = call(
                &mut client,
                "agent.model",
                json!({ "id": id, "model": model }),
            )?;
            print_or(json_out, &reply, || {
                let model = clean(reply["model"].as_str().unwrap_or("Claude Code's default"));
                match reply["applied"].as_str() {
                    Some("nextStart") => format!("{id} starts on {model} next time"),
                    _ => format!("{id} is on {model}"),
                }
            });
        }
        Command::Agent(AgentCommand::Mode { id, mode, yes }) => {
            if mode == BYPASS && !yes {
                return Err(BYPASS_WARNING.into());
            }
            let reply = call(
                &mut client,
                "agent.mode",
                json!({ "id": id, "mode": mode, "confirm": yes }),
            )?;
            print_or(json_out, &reply, || {
                let mode = clean(reply["mode"].as_str().unwrap_or("?"));
                match reply["applied"].as_str() {
                    Some("nextStart") => format!("{id} is in {mode} from its next prompt"),
                    _ => format!("{id} is in {mode}"),
                }
            });
        }
        Command::Agent(AgentCommand::Remote { id, state }) => {
            let reply = call(
                &mut client,
                "agent.remote",
                json!({ "id": id, "level": if state == "on" { "requests" } else { state.as_str() } }),
            )?;
            print_or(json_out, &reply, || match reply["level"].as_str() {
                Some("conversation") => {
                    format!("{id}'s requests and conversation also go to your phone")
                }
                Some("requests") => format!("{id}'s requests also go to your phone"),
                _ => format!("remote control is off for {id}"),
            });
        }
        Command::Agent(AgentCommand::Closed { project }) => {
            let params = match project {
                Some(target) => {
                    let projects = call(&mut client, "project.list", Value::Null)?;
                    json!({ "project": project_id(&projects, &target)? })
                }
                None => json!({}),
            };
            let reply = call(&mut client, "agent.closed.list", params)?;
            print_or(json_out, &reply, || closed_lines(&reply, now_ms()));
        }
        Command::Agent(AgentCommand::Reopen { id }) => {
            let reply = call(&mut client, "agent.reopen", json!({ "id": id }))?;
            // A session in no project has no agent window to show it in.
            if reply["project"].is_i64() {
                call(&mut client, "agent.window.open", json!({ "agent": id }))?;
            }
            print_or(json_out, &reply, || {
                let tree = clean(reply["worktree"].as_str().unwrap_or("?"));
                if reply["transcriptOnly"] == true {
                    format!("reopened {id}: its worktree and branch are gone, so only its conversation is back")
                } else if reply["restored"] == true {
                    format!("reopened {id} in {tree}, made again from its branch")
                } else {
                    format!("reopened {id} in {tree}")
                }
            });
        }
        Command::Agent(AgentCommand::Discard { id }) => {
            call(&mut client, "agent.discard", json!({ "id": id }))?;
        }
        Command::Agent(AgentCommand::Merge { id }) => {
            let reply = call(&mut client, "agent.merge", json!({ "id": id }))?;
            print_or(json_out, &reply, || {
                let into = reply["into"].as_str().unwrap_or("?");
                clean(&if reply["upToDate"] == true {
                    format!("{into} has everything on {id}'s branch already")
                } else {
                    format!(
                        "merged into {into}{}: {}",
                        if reply["fastForward"] == true {
                            " (fast-forward)"
                        } else {
                            ""
                        },
                        reply["commit"].as_str().unwrap_or("?")
                    )
                })
            });
        }
        Command::Agent(AgentCommand::Rebase { id }) => {
            let reply = call(&mut client, "agent.rebase", json!({ "id": id }))?;
            print_or(json_out, &reply, || {
                let onto = reply["onto"].as_str().unwrap_or("?");
                clean(&if reply["upToDate"] == true {
                    format!("{id}'s branch is on {onto} already")
                } else {
                    format!("rebased onto {onto}")
                })
            });
        }
        Command::Agent(AgentCommand::Pr { id, yes }) => {
            let draft = call(&mut client, "agent.pullRequest.draft", json!({ "id": id }))?;
            if !yes {
                use std::io::{BufRead, IsTerminal, Write};
                if !std::io::stdin().is_terminal() {
                    return Err(
                        "strata agent pr asks before it opens a pull request: run it on a terminal, or pass --yes".into(),
                    );
                }
                eprintln!("{}", pr_summary(&draft));
                eprint!("Open it? [y/N] ");
                let _ = std::io::stderr().flush();
                let mut answer = String::new();
                let _ = std::io::stdin().lock().read_line(&mut answer);
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    return Err("nothing was sent".into());
                }
            }
            let reply = call(
                &mut client,
                "agent.pullRequest",
                json!({ "id": id, "draft": draft["draft"] }),
            )?;
            print_or(json_out, &reply, || {
                let pushed = reply["pushed"].as_u64().unwrap_or(0);
                format!(
                    "{}  ({} pushed{})",
                    clean(reply["url"].as_str().unwrap_or("?")),
                    if pushed == 1 {
                        "1 commit".to_owned()
                    } else {
                        format!("{pushed} commits")
                    },
                    if reply["existing"] == true {
                        " to the open pull request"
                    } else {
                        ""
                    }
                )
            });
        }
        Command::Agent(AgentCommand::Dismiss { id }) => {
            call(&mut client, "agent.dismiss", json!({ "id": id }))?;
        }
        Command::Agent(AgentCommand::Design {
            id,
            path,
            design,
            forget,
            close,
            list,
        }) => {
            if list {
                let params = match &id {
                    Some(id) => json!({ "agent": id }),
                    None => json!({}),
                };
                let reply = call(&mut client, "agent.design.list", params)?;
                print_or(json_out, &reply, || design_lines(&reply, now_ms()));
            } else {
                // The group makes one of them given; all but --list need
                // the agent.
                let id = id.unwrap_or_default();
                if close {
                    call(&mut client, "agent.design.close", json!({ "agent": id }))?;
                } else if let Some(design) = forget {
                    call(
                        &mut client,
                        "agent.design.forget",
                        json!({ "agent": id, "design": design }),
                    )?;
                } else {
                    let params = match (path, design) {
                        (Some(path), _) => json!({ "agent": id, "path": path }),
                        (None, design) => json!({ "agent": id, "design": design }),
                    };
                    let reply = call(&mut client, "agent.design.open", params)?;
                    print_or(json_out, &reply, || {
                        format!(
                            "{id} shows {} (design {}, rev {})",
                            clean(reply["path"].as_str().unwrap_or("?")),
                            reply["design"],
                            reply["rev"]
                        )
                    });
                }
            }
        }
        Command::Agent(AgentCommand::Show { id }) => {
            call(&mut client, "agent.window.open", json!({ "agent": id }))?;
        }
        Command::Agent(AgentCommand::Spawn {
            project,
            name,
            title,
            model,
            mode,
            yes,
            prompt,
        }) => {
            if mode.as_deref() == Some(BYPASS) && !yes {
                return Err(BYPASS_WARNING.into());
            }
            let cwd = match project {
                Some(target) => {
                    let projects = call(&mut client, "project.list", Value::Null)?;
                    project_dir(&projects, &target)?
                }
                None => std::env::current_dir()
                    .map_err(|e| format!("current directory: {e}"))?
                    .to_string_lossy()
                    .into_owned(),
            };
            let mut params = json!({ "cwd": cwd, "prompt": prompt.join(" ") });
            if let Some(name) = name {
                params["name"] = json!(name);
            }
            if let Some(title) = title {
                params["title"] = json!(title);
            }
            if let Some(model) = model {
                params["model"] = json!(model);
            }
            if let Some(mode) = mode {
                params["permissionMode"] = json!(mode);
                params["confirm"] = json!(yes);
            }
            let reply = call(&mut client, "agent.spawn", params)?;
            // The agent is running either way; a shell that is not up
            // (or no window to show it in) is worth a word, not a failure.
            if let Some(agent) = reply["agent"].as_str() {
                if let Err(e) = call(&mut client, "agent.window.open", json!({ "agent": agent })) {
                    eprintln!("strata: started, but could not open its window: {e}");
                }
            }
            print_or(json_out, &reply, || {
                clean(&format!(
                    "{} started on branch {} in {}",
                    reply["agent"].as_str().unwrap_or("?"),
                    reply["branch"].as_str().unwrap_or("?"),
                    reply["worktree"].as_str().unwrap_or("?")
                ))
            });
        }
        Command::Intake(IntakeCommand::Start { project }) => {
            let projects = call(&mut client, "project.list", Value::Null)?;
            let id = project_id(&projects, &project)?;
            let intake = call(&mut client, "project.intake.open", json!({ "project": id }))?;
            let params = start_params(id, &intake["proposal"]).ok_or_else(|| {
                format!("the intake conversation of {project:?} has proposed no session yet")
            })?;
            let reply = call(&mut client, "project.intake.start", params)?;
            if let Some(agent) = reply["agent"].as_str() {
                if let Err(e) = call(&mut client, "agent.window.open", json!({ "agent": agent })) {
                    eprintln!("strata: started, but could not open its window: {e}");
                }
            }
            print_or(json_out, &reply, || {
                clean(&format!(
                    "{} started on branch {} in {}",
                    reply["agent"].as_str().unwrap_or("?"),
                    reply["branch"].as_str().unwrap_or("?"),
                    reply["worktree"].as_str().unwrap_or("?")
                ))
            });
        }
        Command::Intake(IntakeCommand::Remote { project, state }) => {
            let projects = call(&mut client, "project.list", Value::Null)?;
            let id = project_id(&projects, &project)?;
            let on = matches!(state, OnOff::On);
            let reply = call(
                &mut client,
                "project.intake.remote",
                json!({ "project": id, "on": on }),
            )?;
            print_or(json_out, &reply, || {
                if on {
                    format!("{project}'s intake also goes to your phone")
                } else {
                    format!("{project}'s intake is off the phone")
                }
            });
        }
        Command::Agent(AgentCommand::HandOff { id }) => {
            let reply = call(&mut client, "agent.handOff", json!({ "id": id }))?;
            print_or(json_out, &reply, || {
                let command: Vec<&str> = reply["command"]
                    .as_array()
                    .map(|c| c.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                clean(&format!(
                    "{} continues in a terminal in {}: {}",
                    reply["agent"].as_str().unwrap_or(&id),
                    reply["cwd"].as_str().unwrap_or("-"),
                    command.join(" ")
                ))
            });
        }
        Command::Agent(AgentCommand::Worktrees) => {
            let reply = call(&mut client, "agent.worktrees", Value::Null)?;
            print_or(json_out, &reply, || {
                reply
                    .as_array()
                    .map(|trees| {
                        trees
                            .iter()
                            .map(|w| {
                                let text = |k: &str| clean(w[k].as_str().unwrap_or("-"));
                                let note = match (
                                    w["orphaned"] == json!(true),
                                    w["missing"] == json!(true),
                                ) {
                                    (true, true) => "  [no agent, directory gone]",
                                    (true, false) => "  [no agent]",
                                    (false, true) => "  [directory gone]",
                                    (false, false) => "",
                                };
                                let pr = w["pullRequest"]["number"]
                                    .as_u64()
                                    .map(|n| format!("  [PR #{n}]"))
                                    .unwrap_or_default();
                                format!(
                                    "{:<24} {}  ({}){note}{pr}",
                                    text("branch"),
                                    text("path"),
                                    text("agent")
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            });
        }
        Command::Project(ProjectCommand::Time { since }) => {
            let params = match since {
                Some(since) => json!({ "since": since }),
                None => Value::Null,
            };
            let reply = call(&mut client, "project.time", params)?;
            print_or(json_out, &reply, || time_lines(&reply));
        }
        Command::Agent(AgentCommand::Spend { since }) => {
            let params = match since {
                Some(since) => json!({ "since": since }),
                None => Value::Null,
            };
            let reply = call(&mut client, "agent.spend", params)?;
            print_or(json_out, &reply, || spend_lines(&reply));
        }
        Command::Agent(AgentCommand::Requests) => {
            let reply = call(&mut client, "agent.request.list", Value::Null)?;
            print_or(json_out, &reply, || {
                let now = now_ms();
                reply
                    .as_array()
                    .map(|rows| {
                        rows.iter()
                            .map(|r| request_line(r, now))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            });
        }
        Command::Agent(AgentCommand::Answer {
            id,
            decision,
            approve_plan,
            pr,
            review,
            with_notes,
            reason,
            text,
        }) => {
            if !approve_plan && (pr.is_some() || review.is_some() || with_notes) {
                return Err("--pr, --review and --with-notes go with --approve-plan".into());
            }
            let mut params = json!({ "id": id });
            if approve_plan {
                params["decision"] = json!("approvePlan");
                let on = |v: OnOff| matches!(v, OnOff::On);
                if let Some(pr) = pr {
                    params["pullRequest"] = json!(on(pr));
                }
                if let Some(review) = review {
                    params["codeReview"] = json!(on(review));
                }
                if with_notes {
                    params["notes"] = json!(unsent_note_ids(&mut client, id)?);
                }
            }
            if let Some(decision) = decision {
                params["decision"] = json!(match decision {
                    CliDecision::Allow => "allow",
                    CliDecision::Always => "allowAlways",
                    CliDecision::Deny => "deny",
                });
            }
            if let Some(reason) = reason {
                params["reason"] = json!(reason);
            }
            match text.len() {
                0 => {}
                _ if approve_plan => params["text"] = json!(text.join("\n\n")),
                1 => params["text"] = json!(text[0]),
                _ => params["answers"] = json!(text),
            }
            let reply = call(&mut client, "agent.request.answer", params)?;
            print_or(json_out, &reply, || {
                if reply["answered"] == json!(true) {
                    String::new()
                } else {
                    format!("request {id} was answered already, or does not exist")
                }
            });
        }
        Command::Agent(AgentCommand::Rules { command }) => match command {
            None | Some(RulesCommand::List) => {
                let reply = call(&mut client, "agent.rule.list", Value::Null)?;
                print_or(json_out, &reply, || {
                    reply
                        .as_array()
                        .map(|rules| {
                            rules
                                .iter()
                                .map(|r| {
                                    let text = |k: &str| clean(r[k].as_str().unwrap_or("-"));
                                    format!(
                                        "{:<4} {:<20} {:<24} {}",
                                        r["id"].as_i64().unwrap_or(0),
                                        text("projectName"),
                                        text("tool"),
                                        text("projectPath"),
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default()
                });
            }
            Some(RulesCommand::Revoke { id }) => {
                call(&mut client, "agent.rule.revoke", json!({ "id": id }))?;
            }
        },
        // Handled in main.
        Command::Agent(AgentCommand::Hook { .. }) => {}
        Command::Tray(command) => {
            let reply = call(&mut client, "state.get", json!({ "parts": ["tray"] }))?;
            let tray = reply["state"]["tray"].clone();
            match command {
                TrayCommand::List => print_or(json_out, &tray, || describe_tray(&tray)),
                TrayCommand::Activate { item } => {
                    let id = tray_item(&tray, &item)?;
                    let reply = call(&mut client, "tray.activate", json!({ "id": id }))?;
                    print_or(json_out, &reply, || {
                        if reply["menu"] == json!(true) {
                            "it only has a menu: open it from the overlay or the palette".into()
                        } else {
                            String::new()
                        }
                    });
                }
            }
        }
        Command::Weather { refresh } => {
            let part = if refresh {
                call(&mut client, "weather.refresh", Value::Null)?
            } else {
                let reply = call(&mut client, "state.get", json!({ "parts": ["weather"] }))?;
                reply["state"]["weather"].clone()
            };
            if part.is_null() {
                return Err("weather is off: set programs.strata.weather.enable and programs.strata.location".into());
            }
            print_or(json_out, &part, || describe_weather(&part, now_ms()));
        }
        Command::Shortcuts(ShortcutsCommand::List) => {
            let reply = call(&mut client, "shortcuts.list", Value::Null)?;
            print_or(json_out, &reply, || describe_shortcuts(&reply));
        }
        Command::Shortcuts(ShortcutsCommand::Remove { app, id }) => {
            let mut params = json!({ "app": app });
            if let Some(id) = &id {
                params["id"] = json!(id);
            }
            let reply = call(&mut client, "shortcuts.remove", params)?;
            print_or(json_out, &reply, || {
                let n = reply["removed"].as_u64().unwrap_or(0);
                let app = if app.is_empty() {
                    "the app with no id"
                } else {
                    app.as_str()
                };
                match &id {
                    Some(id) => format!("removed {} from {}", clean(id), clean(app)),
                    None => format!(
                        "removed {n} shortcut{} from {}",
                        if n == 1 { "" } else { "s" },
                        clean(app)
                    ),
                }
            });
        }
        Command::Sound { command } => {
            let reply = match command {
                None => call(&mut client, "sound.get", Value::Null)?,
                Some(SoundCommand::Level { value }) => {
                    call(&mut client, "sound.level", sound_level_params(&value)?)?
                }
                Some(SoundCommand::Mute { to }) => {
                    let params = match to {
                        MuteTo::On => json!({ "muted": true, "press": true }),
                        MuteTo::Off => json!({ "muted": false, "press": true }),
                        MuteTo::Toggle => json!({ "toggleMute": true, "press": true }),
                    };
                    call(&mut client, "sound.level", params)?
                }
                Some(SoundCommand::VolumeChanged) => {
                    call(&mut client, "sound.volumeChanged", json!({ "press": true }))?;
                    return Ok(());
                }
            };
            print_or(json_out, &reply, || describe_sound(&reply));
        }
        Command::Permissions(PermissionsCommand::Whoami { target }) => {
            let reply = call(&mut client, "permissions.whoami", target)?;
            print_or(json_out, &reply, || whoami_text(&reply));
        }
        Command::Location { command } => {
            let reply = match command {
                None => call(&mut client, "location.get", Value::Null)?,
                Some(LocationCommand::On) => {
                    call(&mut client, "location.set", json!({ "enabled": true }))?
                }
                Some(LocationCommand::Off) => {
                    call(&mut client, "location.set", json!({ "enabled": false }))?
                }
            };
            print_or(json_out, &reply, || describe_location(&reply));
        }
        Command::Awake { command } => {
            let reply = match command {
                None => call(&mut client, "awake.get", Value::Null)?,
                Some(AwakeCommand::On) => call(&mut client, "awake.set", json!({ "on": true }))?,
                Some(AwakeCommand::Off) => call(&mut client, "awake.set", json!({ "on": false }))?,
                Some(AwakeCommand::For { duration }) => {
                    let minutes = parse_minutes(&duration)?;
                    call(
                        &mut client,
                        "awake.set",
                        json!({ "on": true, "minutes": minutes }),
                    )?
                }
            };
            print_or(json_out, &reply, || describe_awake(&reply));
        }
        Command::State { watch, parts } => {
            let params = if parts.is_empty() {
                Value::Null
            } else {
                json!({ "parts": parts })
            };
            if !watch {
                let reply = call(&mut client, "state.get", params)?;
                println!("{}", pretty(&reply));
                return Ok(());
            }
            let reply = call(&mut client, "state.subscribe", params)?;
            println!("{reply}");
            loop {
                let message = client.read_message().map_err(|e| e.to_string())?;
                println!("{message}");
            }
        }
        Command::Call { method, params } => {
            let params = match params {
                Some(text) => serde_json::from_str(&text)
                    .map_err(|e| format!("params are not valid JSON: {e}"))?,
                None => Value::Null,
            };
            let reply = call(&mut client, &method, params)?;
            println!("{}", pretty(&reply));
        }
    }
    Ok(())
}

/// The longest a timed focus mode may run: a week (strata-core's limit).
const FOCUS_MAX_MINUTES: u64 = 7 * 24 * 60;

/// `--for` for focus mode, checked against strata-core's limit here so the
/// error says so rather than how the number failed to fit.
fn focus_minutes(text: &str) -> Result<u64, String> {
    let minutes = parse_minutes(text)?;
    if minutes == 0 || minutes > FOCUS_MAX_MINUTES {
        return Err(format!(
            "focus mode runs for 1 minute to a week ({FOCUS_MAX_MINUTES} minutes), not {minutes}"
        ));
    }
    Ok(minutes)
}

/// `90`, `90m`, `2h`, `1h30m` or `30m1h` (any case) as minutes. The
/// palette's "for…" list reads them the same way (shell/palette/entries.js).
/// `sound.level`'s params for `strata sound level VALUE`: a percent
/// (`60`, `60%`) sets the level, a signed one (`+5`, `-5`) steps it.
fn sound_level_params(text: &str) -> Result<Value, String> {
    let t = text.trim();
    let unsigned = t.strip_prefix(['+', '-']).unwrap_or(t);
    let number = unsigned.strip_suffix('%').unwrap_or(unsigned);
    let bad = || format!("{text:?}: give a percent (60) or a step (+5, -5)");
    let percent: f64 = number.parse().map_err(|_| bad())?;
    if !percent.is_finite() || !(0.0..=100.0).contains(&percent) {
        return Err(bad());
    }
    let amount = percent / 100.0;
    // `press`: heard at once, as a key is, not once the changes stop.
    Ok(match t.chars().next() {
        Some('+') => json!({ "step": amount, "press": true }),
        Some('-') => json!({ "step": -amount, "press": true }),
        _ => json!({ "level": amount, "press": true }),
    })
}

fn describe_sound(reply: &Value) -> String {
    let percent = (reply["level"].as_f64().unwrap_or(0.0) * 100.0).round();
    if reply["muted"] == json!(true) {
        format!("sounds muted (level {percent}%)")
    } else {
        format!("sounds at {percent}%")
    }
}

fn parse_minutes(text: &str) -> Result<u64, String> {
    let bad = || format!("cannot read {text:?} as a duration: try 90, 90m or 2h");
    let lower = text.trim().to_ascii_lowercase();
    let text = lower.as_str();
    if let Ok(minutes) = text.parse::<u64>() {
        return Ok(minutes);
    }
    let mut total = 0u64;
    let mut number = String::new();
    for c in text.chars() {
        match c {
            '0'..='9' => number.push(c),
            'h' | 'm' => {
                let n: u64 = number.parse().map_err(|_| bad())?;
                total += if c == 'h' { n * 60 } else { n };
                number.clear();
            }
            _ => return Err(bad()),
        }
    }
    if !number.is_empty() || total == 0 {
        return Err(bad());
    }
    Ok(total)
}

/// The `awake` part as a line.
/// `tray list`: one line per item, under a header.
/// A WMO weather code in words, as shell/desktop/weather.js says it.
fn condition(code: u64) -> &'static str {
    match code {
        0 => "clear",
        1 => "mainly clear",
        2 => "partly cloudy",
        3 => "overcast",
        45 | 48 => "fog",
        51 | 53 | 55 => "drizzle",
        56 | 57 => "freezing drizzle",
        61 => "light rain",
        63 => "rain",
        65 => "heavy rain",
        66 | 67 => "freezing rain",
        71 => "light snow",
        73 => "snow",
        75 => "heavy snow",
        77 => "snow grains",
        80..=82 => "showers",
        85 | 86 => "snow showers",
        95 => "thunderstorm",
        96 | 99 => "thunderstorm with hail",
        _ => "unknown",
    }
}

/// A reading over this old, in ms, is out of date: the card says so too.
const WEATHER_STALE: i64 = 2 * 60 * 60 * 1000;

/// The `weather` part (with a location set) as lines: now, today, rain,
/// then the next 12 hours, in the place's time.
fn describe_weather(part: &Value, now: i64) -> String {
    let error = part["error"].as_str().map(clean);
    let Some(at) = part["at"].as_i64() else {
        return match error {
            Some(e) => format!("no reading yet: {e}"),
            None => "no reading yet".into(),
        };
    };
    let offset = part["offset"].as_i64().unwrap_or(0) * 1000;
    let hhmm = |ms: i64| {
        let minutes = (ms + offset).div_euclid(60_000).rem_euclid(24 * 60);
        format!("{:02}:{:02}", minutes / 60, minutes % 60)
    };
    let unit = if part["units"] == "imperial" {
        "°F"
    } else {
        "°C"
    };
    let deg = |v: &Value| v.as_f64().map_or("--".into(), |t| format!("{t:.1}°"));
    let mut lines = Vec::new();
    let mut first = format!(
        "{}{unit}  {}  (as of {}",
        part["now"]["temp"]
            .as_f64()
            .map_or("--".into(), |t| format!("{t:.1}")),
        condition(part["now"]["code"].as_u64().unwrap_or(1000)),
        hhmm(at)
    );
    if now - at > WEATHER_STALE {
        first.push_str(" · offline");
    }
    first.push(')');
    lines.push(first);
    if let Some(e) = &error {
        lines.push(format!("last try: {e}"));
    }
    if part["today"].is_object() {
        lines.push(format!(
            "today  high {}  low {}",
            deg(&part["today"]["high"]),
            deg(&part["today"]["low"])
        ));
    }
    lines.push(match part["rainFrom"].as_i64() {
        Some(t) if t <= now => "raining now".into(),
        Some(t) => format!("rain from {}", hhmm(t)),
        None => "no rain in the next 12 hours".into(),
    });
    for hour in part["hours"].as_array().into_iter().flatten().take(12) {
        lines.push(format!(
            "{}  {:>6}  {}",
            hhmm(hour["at"].as_i64().unwrap_or(0)),
            deg(&hour["temp"]),
            condition(hour["code"].as_u64().unwrap_or(1000))
        ));
    }
    lines.join("\n")
}

fn describe_tray(tray: &Value) -> String {
    let server = tray["server"].as_str().unwrap_or("unavailable");
    let rows: Vec<&Value> = tray["items"].as_array().into_iter().flatten().collect();
    let mut lines = Vec::new();
    match server {
        "owned" => {}
        "taken" => lines.push("another tray owns org.kde.StatusNotifierWatcher".to_owned()),
        other => lines.push(format!("the tray is {other}")),
    }
    if rows.is_empty() {
        lines.push("no tray items".into());
        return lines.join("\n");
    }
    lines.push(format!("{:<44} {:<28} {:<15} TITLE", "ID", "APP", "STATUS"));
    for r in rows {
        let app = [r["appId"].as_str(), r["itemId"].as_str()]
            .into_iter()
            .flatten()
            .find(|a| !a.is_empty())
            .unwrap_or("-");
        lines.push(format!(
            "{:<44} {:<28} {:<15} {}",
            clean(r["id"].as_str().unwrap_or("")),
            clean(app),
            r["status"].as_str().unwrap_or(""),
            clean(r["title"].as_str().unwrap_or("")),
        ));
    }
    lines.join("\n")
}

/// The one tray item `key` names: its id, else its app id, `Id` or title.
/// The ids of the unsent notes on the design of the agent request `id`
/// waits on, for `--with-notes`: what the user approves with the plan.
fn unsent_note_ids(client: &mut Client, id: i64) -> Result<Vec<i64>, String> {
    let reply = call(
        client,
        "state.get",
        json!({ "parts": ["agentRequests", "designs"] }),
    )?;
    let state = &reply["state"];
    let agent = state["agentRequests"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["id"] == json!(id)))
        .and_then(|r| r["agent"].as_str())
        .ok_or_else(|| format!("no request {id} is waiting"))?;
    Ok(state["designs"][agent]["notes"]
        .as_array()
        .map(|notes| notes.iter().filter_map(|n| n["id"].as_i64()).collect())
        .unwrap_or_default())
}

fn tray_item(tray: &Value, key: &str) -> Result<String, String> {
    let items: Vec<&Value> = tray["items"].as_array().into_iter().flatten().collect();
    if items.iter().any(|i| i["id"].as_str() == Some(key)) {
        return Ok(key.to_owned());
    }
    let wanted = key.to_lowercase();
    let matches: Vec<&&Value> = items
        .iter()
        .filter(|i| {
            ["appId", "itemId", "title"]
                .iter()
                .any(|f| i[*f].as_str().is_some_and(|v| v.to_lowercase() == wanted))
        })
        .collect();
    match matches.as_slice() {
        [one] => Ok(one["id"].as_str().unwrap_or_default().to_owned()),
        [] => Err(format!("no tray item {key:?} (see `strata tray list`)")),
        _ => Err(format!(
            "{} tray items match {key:?}: give the id (see `strata tray list`)",
            matches.len()
        )),
    }
}

/// `shortcuts list`: one line per shortcut, under a header.
fn describe_shortcuts(list: &Value) -> String {
    let rows: Vec<&Value> = list.as_array().into_iter().flatten().collect();
    if rows.is_empty() {
        return "no app shortcuts".into();
    }
    let mut lines = vec![format!(
        "{:<28} {:<20} {:<16} {:<8} LIVE",
        "APP", "SHORTCUT", "KEY", "STATE"
    )];
    for r in rows {
        let app = r["appId"]
            .as_str()
            .filter(|a| !a.is_empty())
            .unwrap_or("(no id)");
        let key = r["display"].as_str().unwrap_or("-");
        let state = match r["state"].as_str().unwrap_or("") {
            "taken" => format!("taken by {}", clean(r["takenBy"].as_str().unwrap_or("?"))),
            "nokey" => "no key".into(),
            s => s.to_owned(),
        };
        lines.push(format!(
            "{:<28} {:<20} {:<16} {:<8} {}",
            clean(app),
            clean(r["id"].as_str().unwrap_or("")),
            clean(key),
            state,
            if r["live"] == json!(true) {
                "yes"
            } else {
                "no"
            }
        ));
    }
    lines.join("\n")
}

/// The `location` part: "on", "on, in use", "off"; with why GeoClue
/// cannot be reached, if it cannot.
fn describe_location(part: &Value) -> String {
    let mut text = if part["enabled"] == json!(true) {
        "on"
    } else {
        "off"
    }
    .to_owned();
    if part["inUse"] == json!(true) {
        text.push_str(", in use");
    }
    if part["available"] != json!(true) {
        let why = part["error"].as_str().unwrap_or("not reached yet");
        text.push_str(&format!("\nGeoClue: {why}"));
    }
    text
}

fn describe_awake(part: &Value) -> String {
    let mut text = describe_switch(part);
    for holder in part["holders"].as_array().into_iter().flatten() {
        let app = holder["app"].as_str().unwrap_or("An app");
        let reason = holder["reason"].as_str().unwrap_or("");
        let what: Vec<&str> = holder["what"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|k| match k {
                "idle" => "lock",
                "sleep" => "suspend",
                "shutdown" => "log out",
                other => other,
            })
            .collect();
        text.push_str(&format!("\nheld by {app}"));
        if !reason.is_empty() {
            text.push_str(&format!(": {reason}"));
        }
        text.push_str(&format!(" (stops {})", what.join(", ")));
        if holder["held"] != json!(true) {
            // An app's goes with the lock, an agent's only when refused or
            // for a suspend.
            text.push_str(if holder["source"] == "agent" {
                " [not held now]"
            } else {
                " [not held while locked]"
            });
        }
    }
    text
}

fn describe_switch(part: &Value) -> String {
    if part["on"] != json!(true) {
        return "keep awake is off".into();
    }
    let how = match part["until"].as_i64() {
        Some(until) => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64);
            let minutes = ((until - now).max(0) + 59_999) / 60_000;
            format!("for {} more", format_minutes(minutes))
        }
        None => "until turned off".into(),
    };
    let mut line = format!("keep awake is on {how}");
    if let Some(err) = part["error"].as_str() {
        line.push_str(&format!(" (but it was refused: {err})"));
    } else if part["locked"] == json!(true) {
        line.push_str(" (locked: the screens may go off, the machine stays up)");
    }
    line
}

/// `notifications.focus`'s reply: "focus mode on for project 2 for 1 h",
/// "... until turned off", "focus mode off for project 2".
fn describe_focus(reply: &Value, now: i64) -> String {
    let project = clean(reply["project"].as_str().unwrap_or_default());
    if reply["enabled"] != json!(true) {
        return format!("focus mode off for project {project}");
    }
    match reply["until"].as_i64() {
        Some(until) => {
            let minutes = ((until - now).max(0) + 59_999) / 60_000;
            format!(
                "focus mode on for project {project} for {}",
                format_minutes(minutes)
            )
        }
        None => format!("focus mode on for project {project} until turned off"),
    }
}

/// What a rule does, in words.
fn describe_rule(rule: Option<&str>) -> &'static str {
    match rule {
        Some("mute") => "muted (history only, already read)",
        Some("noToasts") => "no toasts (history, unread)",
        Some("silent") => "silent (toasts, no sound)",
        Some(_) => "a rule this strata does not know",
        None => "no rule (routed as usual)",
    }
}

/// `notifications.rules`: one line per app, with where its rule comes from.
fn describe_rules(reply: &Value) -> String {
    let rules = reply.as_array().map(Vec::as_slice).unwrap_or_default();
    if rules.is_empty() {
        return "no app rules".into();
    }
    let apps: Vec<String> = rules
        .iter()
        .map(|r| clean(r["app"].as_str().unwrap_or_default()))
        .collect();
    let width = apps.iter().map(|a| a.chars().count()).max().unwrap_or(0);
    rules
        .iter()
        .zip(&apps)
        .map(|(r, app)| {
            let rule = r["rule"].as_str().unwrap_or_default();
            let config = r["config"] == json!(true);
            let (word, from) = match (rule, config) {
                ("mute", true) => ("mute", "programs.strata.notifications.mute"),
                ("noToasts", true) => ("no toasts", "programs.strata.notifications.noToasts"),
                ("silent", true) => ("silent", "programs.strata.notifications.silent"),
                ("mute", false) => ("mute", "set in the centre or the CLI"),
                ("noToasts", false) => ("no toasts", "set in the centre or the CLI"),
                ("silent", false) => ("silent", "set in the centre or the CLI"),
                (_, true) => ("unknown", "the daemon config"),
                (_, false) => ("unknown", "set in the centre or the CLI"),
            };
            format!("{app:<width$}  {word:<9}  {from}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_minutes(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

fn call(client: &mut Client, method: &str, params: Value) -> Result<Value, String> {
    client.call(method, params).map_err(|e| match e {
        strata_ipc::ClientError::Rpc(e)
            if cfg!(target_os = "macos") && e.code == strata_ipc::codes::METHOD_NOT_FOUND =>
        {
            format!("{method} is not available on macOS")
        }
        e => e.to_string(),
    })
}

/// A path (anything that exists here, made absolute since the daemon does
/// not share our working directory) or else a project name.
fn open_params(target: Option<String>) -> Result<Value, String> {
    let target = target.unwrap_or_else(|| ".".into());
    let path = PathBuf::from(&target);
    if path.exists() {
        let path = path.canonicalize().map_err(|e| format!("{target}: {e}"))?;
        Ok(json!({ "path": path }))
    } else {
        Ok(json!({ "project": target }))
    }
}

/// The directory of the project `target` names (its name, id or path),
/// from a `project.list` reply.
fn project_dir(projects: &Value, target: &str) -> Result<String, String> {
    let list = projects.as_array().map(Vec::as_slice).unwrap_or_default();
    let found = list
        .iter()
        .find(|p| {
            p["name"].as_str() == Some(target)
                || target.parse::<i64>().is_ok_and(|id| p["id"] == id)
        })
        .or_else(|| list.iter().find(|p| p["path"].as_str() == Some(target)));
    found
        .and_then(|p| p["path"].as_str().map(str::to_owned))
        .ok_or_else(|| format!("no project {target:?} (see `strata project list`)"))
}

/// `strata project first-open`'s words as `project.firstOpen`'s
/// `firstOpen`: a list, `null` for `default`, or `None` (nothing given) to
/// show the current setting.
fn first_open_value(what: &[String]) -> Result<Option<Value>, String> {
    if what.is_empty() {
        return Ok(None);
    }
    let alone = |word: &str| {
        if what.len() > 1 {
            Err(format!("{word} goes alone"))
        } else {
            Ok(())
        }
    };
    let mut list = Vec::new();
    for word in what {
        match word.as_str() {
            "default" => {
                alone("default")?;
                return Ok(Some(Value::Null));
            }
            "nothing" => {
                alone("nothing")?;
                return Ok(Some(json!([])));
            }
            "agents" | "terminal" => list.push(json!(word)),
            other => match other.strip_prefix("app:") {
                Some(id) if !id.is_empty() => list.push(json!({ "app": id })),
                _ => {
                    return Err(format!(
                        "{}: not agents, terminal, app:<desktop id>, nothing or default",
                        clean(other)
                    ))
                }
            },
        }
    }
    Ok(Some(Value::Array(list)))
}

/// The id of the project `target` names (its name, id or path), from a
/// `project.list` reply.
/// The `Project` that `target` (a name, id or path) names, from `project.list`.
fn project_info(client: &mut Client, target: &str) -> Result<Value, String> {
    let projects = call(client, "project.list", Value::Null)?;
    let id = project_id(&projects, target)?;
    Ok(projects
        .as_array()
        .and_then(|l| l.iter().find(|p| p["id"] == id))
        .cloned()
        .unwrap_or_default())
}

fn project_id(projects: &Value, target: &str) -> Result<i64, String> {
    let list = projects.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .find(|p| {
            p["name"].as_str() == Some(target)
                || target.parse::<i64>().is_ok_and(|id| p["id"] == id)
        })
        .or_else(|| list.iter().find(|p| p["path"].as_str() == Some(target)))
        .and_then(|p| p["id"].as_i64())
        .ok_or_else(|| format!("no project {target:?} (see `strata project list`)"))
}

/// `project.intake.start`'s params for project `id` from its intake's
/// `proposal`; `None` without one.
fn start_params(id: i64, proposal: &Value) -> Option<Value> {
    let text = |k: &str| proposal[k].as_str().map(str::to_owned);
    let mut params = json!({
        "project": id,
        "title": text("title")?,
        "branch": text("branch")?,
        "brief": text("brief")?,
    });
    if let Some(model) = text("model") {
        params["model"] = json!(model);
    }
    if let Some(mode) = text("mode") {
        params["mode"] = json!(mode);
    }
    Some(params)
}

fn parse<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|e| format!("unexpected reply: {e}"))
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// How long ago `then` (unix milliseconds) was: `5s`, `3m`, `2h`, `4d`.
fn age(then: i64, now_ms: i64) -> String {
    match (now_ms - then).max(0) / 1000 {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86400),
    }
}

/// `agent.design.list`'s reply, one design a line, newest opened first:
/// `  12  2m  Tracked designs  ●  Design mode: tracked designs  (claude-code:…)`.
/// A shown design is marked `●`, one whose file is gone `gone`.
fn design_lines(reply: &Value, now_ms: i64) -> String {
    let rows = reply.as_array().map(Vec::as_slice).unwrap_or_default();
    if rows.is_empty() {
        return "no designs".into();
    }
    rows.iter()
        .map(|d| {
            let text = |k: &str| clean(d[k].as_str().unwrap_or("-"));
            let mark = if d["missing"] == true {
                "gone"
            } else if d["shown"] == true {
                "●"
            } else {
                ""
            };
            format!(
                "{:>4}  {:>3}  {:<32} {:<4}  {}  ({})",
                d["id"].as_i64().unwrap_or(0),
                age(d["lastOpenedAt"].as_i64().unwrap_or(now_ms), now_ms),
                text("title"),
                mark,
                text("session"),
                text("agent"),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `agent.closed.list`'s reply, one session a line:
/// `  2h  strata  fix-login  Fix the login  [2 unmerged]  (claude-code:…)`.
fn closed_lines(reply: &Value, now_ms: i64) -> String {
    let rows = reply["sessions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if rows.is_empty() {
        return "no closed sessions".into();
    }
    let mut lines: Vec<String> = rows
        .iter()
        .map(|r| {
            let text = |k: &str| clean(r[k].as_str().unwrap_or("-"));
            let when = r["closedAt"]
                .as_i64()
                .map(|t| age(t, now_ms))
                .unwrap_or_else(|| "?".into());
            let left = match (r["left"].as_str(), r["unmerged"].as_u64()) {
                (Some("transcriptOnly"), _) => "transcript only".to_owned(),
                (Some("branch"), _) => "worktree missing".to_owned(),
                (_, None) => "commits not counted".to_owned(),
                (_, Some(0)) if r["commits"].as_u64().unwrap_or(0) > 0 => "merged".to_owned(),
                (_, Some(n)) if n > 0 => format!("{n} unmerged"),
                _ => "no commits".to_owned(),
            };
            let uncommitted = if r["uncommitted"] == true {
                ", uncommitted"
            } else {
                ""
            };
            format!(
                "{when:>4}  {:<16} {:<24} {}  [{left}{uncommitted}]  ({})",
                text("projectName"),
                text("branch"),
                text("title"),
                text("agent")
            )
        })
        .collect();
    let total = reply["total"].as_u64().unwrap_or(0) as usize;
    if total > rows.len() {
        lines.push(format!("… and {} more", total - rows.len()));
    }
    lines.join("\n")
}

/// One waiting request: `12   3m  strata  feature  Bash: cargo test`.
fn request_line(r: &Value, now_ms: i64) -> String {
    let text = |k: &str| clean(r[k].as_str().unwrap_or("-"));
    let kind = if r["kind"] == json!("question") {
        "?"
    } else {
        " "
    };
    format!(
        "{:<4} {kind} {:>4}  {:<16} {:<16} {}",
        r["id"].as_i64().unwrap_or(0),
        age(r["askedAt"].as_i64().unwrap_or(now_ms), now_ms),
        text("projectName"),
        text("agentName"),
        text("summary"),
    )
}

/// One history entry: `* 5m  app: summary — body`, `*` when unread.
fn history_line(n: &Value, now_ms: i64) -> String {
    let age = age(n["time"].as_i64().unwrap_or(now_ms), now_ms);
    let unread = if n["read"] == json!(false) { "*" } else { " " };
    let mut line = format!(
        "{unread} {age:>4}  {}: {}",
        clean(n["app"].as_str().unwrap_or("?")),
        clean(n["summary"].as_str().unwrap_or(""))
    );
    let body = clean(n["body"].as_str().unwrap_or(""));
    if !body.is_empty() {
        line += &format!(" — {body}");
    }
    line
}

/// Whether `c` must not reach a terminal from text others wrote (window
/// titles, notifications, names): control characters, which include ESC
/// and C1's CSI and so can start escape sequences, and the bidi overrides
/// and isolates, which can reorder what is shown.
fn unsafe_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// `strata agent spend`: the total, then by project, then by agent.
fn spend_lines(reply: &Value) -> String {
    let usd = |v: &Value| format!("${:.2}", v["costUsd"].as_f64().unwrap_or(0.0));
    let text = |v: &Value, k: &str, none: &str| clean(v[k].as_str().unwrap_or(none));
    let mut lines = vec![format!(
        "{} since {} (estimated from API prices; on a subscription, usage, not a bill)",
        usd(reply),
        text(reply, "since", "?"),
    )];
    let rows = |key: &str| reply[key].as_array().cloned().unwrap_or_default();
    let projects = rows("projects");
    if !projects.is_empty() {
        lines.push(String::new());
        for p in &projects {
            lines.push(format!(
                "{:>10}  {}",
                usd(p),
                text(p, "projectName", "(no project)")
            ));
        }
    }
    let agents = rows("agents");
    if !agents.is_empty() {
        lines.push(String::new());
        for a in &agents {
            lines.push(format!(
                "{:>10}  {:<16} {:<16} {}",
                usd(a),
                text(a, "name", "-"),
                text(a, "projectName", "-"),
                text(a, "agent", "-"),
            ));
        }
    }
    lines.join("\n")
}

/// What `strata agent pr` asks about: where the pull request goes, and its
/// title and body (each line cleaned, the body indented).
fn pr_summary(draft: &Value) -> String {
    let text = |k: &str| clean(draft[k].as_str().unwrap_or("?"));
    let commits = draft["commits"].as_u64().unwrap_or(0);
    let commits = if commits == 1 {
        "1 commit".to_owned()
    } else {
        format!("{commits} commits")
    };
    let unseen = draft["unseen"]["commits"].as_u64().unwrap_or(0);
    let unseen = (unseen > 0).then(|| {
        let mut line = format!(
            "  Includes {unseen} commit{} not in the agent's changes, which origin's {} does not have:",
            if unseen == 1 { "" } else { "s" },
            text("base")
        );
        let subjects = draft["unseen"]["subjects"].as_array();
        let subjects = subjects.map(Vec::as_slice).unwrap_or_default();
        for subject in subjects.iter().filter_map(Value::as_str) {
            line += &format!("\n    {}", clean(subject));
        }
        if unseen > subjects.len() as u64 {
            line += &format!("\n    and {} more", unseen - subjects.len() as u64);
        }
        line
    });
    if let Some(n) = draft["existing"]["number"].as_u64() {
        let question = format!(
            "Push {commits} to {}'s pull request #{n} in {}?",
            text("branch"),
            text("repo")
        );
        return [Some(question), unseen]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
    }
    let mut lines = vec![
        format!(
            "Push {} to origin and open a pull request into {} in {} ({commits})?",
            text("branch"),
            text("base"),
            text("repo")
        ),
        format!("  Title: {}", text("title")),
        "  Body:".to_owned(),
    ];
    if let Some(unseen) = unseen {
        lines.insert(1, unseen);
    }
    let body = draft["body"].as_str().unwrap_or("");
    lines.extend(body.lines().map(|l| format!("    {}", clean(l))));
    if draft["written"] == false {
        lines.push("  (no text could be written: this is the session's title and brief)".into());
    }
    lines.join("\n")
}

/// A duration as `3h 05m`, or `42m` under an hour.
fn duration(seconds: i64) -> String {
    let (h, m) = (seconds / 3600, seconds % 3600 / 60);
    if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m")
    }
}

/// Days since 1970-01-01 of a YYYY-MM-DD date (Howard Hinnant's
/// `days_from_civil`).
fn civil_days(date: &str) -> Option<i64> {
    let mut parts = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Mon, Tue, ... for a YYYY-MM-DD date.
fn weekday(date: &str) -> &'static str {
    const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    // 1970-01-01 was a Thursday.
    civil_days(date).map_or("?", |d| NAMES[(d + 3).rem_euclid(7) as usize])
}

/// `strata project time`: the total, then a row per project with a column
/// per day, or per week past 7 days.
fn time_lines(reply: &Value) -> String {
    let since = clean(reply["since"].as_str().unwrap_or("?"));
    let mut lines = vec![format!(
        "{} focused since {} {since} (idle and locked time left out)",
        duration(reply["seconds"].as_i64().unwrap_or(0)),
        weekday(&since),
    )];
    let dates: Vec<String> = reply["dates"]
        .as_array()
        .map(|a| a.iter().filter_map(|d| d.as_str()).map(clean).collect())
        .unwrap_or_default();
    // Columns: each a label and its days. A week starts on a Monday, or on
    // `since`.
    let by_week = dates.len() > 7;
    let mut columns: Vec<(String, Vec<String>)> = Vec::new();
    for date in &dates {
        let starts = !by_week || columns.is_empty() || weekday(date) == "Mon";
        if starts {
            let label = if by_week {
                date.get(5..).unwrap_or(date).to_owned()
            } else {
                weekday(date).to_owned()
            };
            columns.push((label, Vec::new()));
        }
        if let Some(c) = columns.last_mut() {
            c.1.push(date.clone());
        }
    }
    let projects: Vec<&Value> = reply["projects"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|p| p["seconds"].as_i64().unwrap_or(0) >= 60)
                .collect()
        })
        .unwrap_or_default();
    if projects.is_empty() {
        return lines.join("\n");
    }
    let names: Vec<String> = projects
        .iter()
        .map(|p| {
            clean(p["projectName"].as_str().unwrap_or("(no project)"))
                .chars()
                .take(24)
                .collect()
        })
        .collect();
    let width = names
        .iter()
        .map(|n| n.chars().count())
        .max()
        .unwrap_or(0)
        .max(12);
    let cell = if by_week { 8 } else { 7 };
    lines.push(String::new());
    let mut header = format!("{:<width$}", if by_week { "week of" } else { "" });
    for (label, _) in &columns {
        header.push_str(&format!(" {label:>cell$}"));
    }
    header.push_str(&format!("  {:>8}", "total"));
    lines.push(header.trim_end().to_owned());
    for (p, name) in projects.iter().zip(&names) {
        let mut row = format!("{name:<width$}");
        for (_, days) in &columns {
            let s: i64 = days.iter().filter_map(|d| p["days"][d].as_i64()).sum();
            let text = if s >= 60 { duration(s) } else { String::new() };
            row.push_str(&format!(" {text:>cell$}"));
        }
        row.push_str(&format!(
            "  {:>8}",
            duration(p["seconds"].as_i64().unwrap_or(0))
        ));
        lines.push(row);
    }
    lines.join("\n")
}

/// One field of someone else's text on one line: each unsafe character
/// (newlines too) becomes a space.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if unsafe_char(c) { ' ' } else { c })
        .collect()
}

/// `strata permissions whoami`: what the portal goes by, and what comes of
/// it.
fn whoami_text(reply: &Value) -> String {
    let text = |k: &str| reply[k].as_str().map(clean);
    let mut lines = Vec::new();
    let mut row = |label: &str, value: String| lines.push(format!("{label:<14} {value}"));
    row("pid", reply["pid"].to_string());
    let window = &reply["window"];
    if let Some(address) = window["address"].as_str() {
        let class = clean(window["class"].as_str().unwrap_or(""));
        let x11 = if window["x11"] == true {
            " (X11: the app gave the pid itself)"
        } else {
            ""
        };
        row("window", format!("{} {class}{x11}", clean(address)));
    }
    let kind = reply["kind"].as_str().unwrap_or("?");
    row(
        "runs as",
        match kind {
            "flatpak" => "a Flatpak".into(),
            "snap" => "a Snap".into(),
            "host" => "a host app (outside a sandbox)".into(),
            other => clean(other),
        },
    );
    row(
        "unit",
        text("unit").unwrap_or_else(|| "none under your user manager".into()),
    );
    if kind == "host" {
        row(
            "unit's id",
            text("unitId").unwrap_or_else(|| "none: not named for an app".into()),
        );
    }
    if let (Some(id), Some(found)) = (text("unitId"), reply["desktopEntry"].as_bool()) {
        let found = if found {
            "found"
        } else {
            "none the portal can use (missing, hidden, or its program is not there)"
        };
        row("desktop entry", format!("{id}.desktop: {found}"));
    }
    let app = text("app");
    row(
        "portal's id",
        match app.as_deref() {
            Some("") => "none: it shares the answers of \"Unidentified apps\"".into(),
            Some(id) => id.to_owned(),
            None => "snap.<name>, as `snap routine portal-info <pid>` names it".into(),
        },
    );
    row(
        "Nix key",
        match (text("nixKey"), app.as_deref()) {
            (Some(key), _) => format!("programs.strata.permissions.<kind>.\"{key}\""),
            (None, Some("")) => "none for the portals' permissions".into(),
            (None, Some(_)) => "none: Nix does not take this id".into(),
            (None, None) => "the portal's id, for the portals' permissions".into(),
        },
    );
    if kind == "host" {
        lines.push(String::new());
        lines.push(
            "An app can register another id with the portal itself, which this command does not show."
                .to_owned(),
        );
    }
    lines.join("\n")
}

/// `strata badges`: one line per badge shown (with `all`, every badge and
/// its sender), then with `refused` the claims refused lately.
fn badges_text(reply: &Value, all: bool, refused: bool) -> String {
    let mut lines = Vec::new();
    let server = reply["server"].as_str().unwrap_or("unknown");
    if server != "owned" {
        lines.push(format!(
            "com.canonical.Unity: {} (libunity apps and Thunderbird send nothing)",
            clean(server)
        ));
    }
    let empty = Vec::new();
    let badges = reply["badges"].as_array().unwrap_or(&empty);
    let listed: Vec<&Value> = badges
        .iter()
        .filter(|b| all || b["active"] == true)
        .collect();
    if listed.is_empty() {
        lines.push("no badges".to_owned());
    }
    for b in listed {
        let mut parts = Vec::new();
        if let Some(n) = b["count"].as_i64() {
            parts.push(n.to_string());
        }
        if let Some(p) = b["progress"].as_f64() {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let filled = (p.clamp(0.0, 1.0) * 6.0).round() as usize;
            parts.push(format!(
                "{}{} {:.0}%",
                "\u{2593}".repeat(filled),
                "\u{2591}".repeat(6 - filled),
                p * 100.0
            ));
        }
        if b["urgent"] == true {
            parts.push(match b["urgentApproval"].as_str() {
                Some("approved") => "urgent".to_owned(),
                Some(a) => format!("urgent ({})", clean(a)),
                None => "urgent".to_owned(),
            });
        }
        if all {
            if b["active"] != true {
                parts.push("(nothing shown)".to_owned());
            }
            parts.push(format!("from {}", clean(b["owner"].as_str().unwrap_or(""))));
        }
        lines.push(format!(
            "{:<24} {}",
            clean(b["name"].as_str().unwrap_or("")),
            parts.join("  ")
        ));
    }
    if refused {
        let rs = reply["refused"].as_array().unwrap_or(&empty);
        if rs.is_empty() {
            lines.push("nothing refused".to_owned());
        }
        for r in rs {
            lines.push(format!(
                "refused {} from {}: {}",
                clean(r["claim"].as_str().unwrap_or("")),
                clean(r["sender"].as_str().unwrap_or("")),
                clean(r["reason"].as_str().unwrap_or(""))
            ));
        }
    }
    lines.join("\n")
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

fn print_or(json_out: bool, reply: &Value, human: impl FnOnce() -> String) {
    if json_out {
        println!("{}", pretty(reply));
    } else {
        // Fields are cleaned where they are formatted; this catches any
        // that was missed, keeping the newlines between lines.
        let text: String = human()
            .chars()
            .filter(|&c| c == '\n' || !unsafe_char(c))
            .collect();
        if !text.is_empty() {
            println!("{text}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoami_takes_a_pid_or_a_windows_address() {
        assert_eq!(whoami_target("71"), Ok(json!({"pid": 71})));
        assert_eq!(whoami_target("0x5c2e"), Ok(json!({"window": "0x5c2e"})));
        for bad in ["0", "-1", "0x", "0xzz", "5c2e", "discord", "4294967296", ""] {
            assert!(whoami_target(bad).is_err(), "{bad}");
        }
        assert!(Cli::try_parse_from(["strata", "permissions", "whoami", "71"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "permissions", "whoami"]).is_err());
    }

    #[test]
    fn whoami_says_how_the_id_was_found() {
        let host = json!({
            "pid": 71, "kind": "host", "unit": "app-discord-71.scope", "unitId": "discord",
            "desktopEntry": true, "app": "discord", "nixKey": "discord",
            "window": {"address": "0xa1", "class": "dis\u{1b}cord", "x11": false},
        });
        let text = whoami_text(&host);
        assert!(text.contains("app-discord-71.scope"), "{text}");
        assert!(text.contains("discord.desktop: found"), "{text}");
        assert!(
            text.contains("programs.strata.permissions.<kind>.\"discord\""),
            "{text}"
        );
        assert!(text.contains("this command does not show"), "{text}");
        assert!(!text.contains('\u{1b}'), "{text}");

        // The unit's id is not offered as a key when the portal drops it.
        let mut spotify = host.clone();
        spotify["unitId"] = json!("org.chromium.Chromium");
        spotify["desktopEntry"] = json!(false);
        spotify["app"] = json!("");
        spotify["nixKey"] = Value::Null;
        let text = whoami_text(&spotify);
        assert!(
            text.contains("org.chromium.Chromium.desktop: none"),
            "{text}"
        );
        assert!(text.contains("Unidentified apps"), "{text}");
        assert!(!text.contains("programs.strata.permissions"), "{text}");

        let snap = json!({
            "pid": 5, "kind": "snap", "unit": "snap.spotify.spotify-1a.scope", "unitId": null,
            "desktopEntry": null, "app": null, "nixKey": null, "window": null,
        });
        let text = whoami_text(&snap);
        assert!(text.contains("snap routine portal-info"), "{text}");
        assert!(!text.contains("Unidentified apps"), "{text}");
    }

    #[test]
    fn badges_print_one_line_each() {
        let reply = json!({"server": "owned", "badges": [
            {"app": "a.Chat", "name": "Chat", "count": 3, "progress": null, "urgent": true,
             "urgentApproval": "approved", "active": true, "owner": ":1.4"},
            {"app": "a.Fox", "name": "Firefox", "count": null, "progress": 0.5, "urgent": false,
             "urgentApproval": null, "active": true, "owner": ":1.5"},
            {"app": "a.Quiet", "name": "Quiet", "count": null, "progress": null, "urgent": false,
             "urgentApproval": null, "active": false, "owner": ":1.6"}
        ], "refused": [{"claim": "a.Chat", "sender": ":1.9", "reason": "not yours", "at": 1}]});
        let text = badges_text(&reply, false, false);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].starts_with("Chat") && lines[0].ends_with("3  urgent"),
            "{text}"
        );
        assert!(lines[1].contains("50%"), "{text}");
        let text = badges_text(&reply, true, true);
        assert!(text.contains("Quiet"), "{text}");
        assert!(text.contains("from :1.6"), "{text}");
        assert!(
            text.contains("refused a.Chat from :1.9: not yours"),
            "{text}"
        );
        let none = badges_text(
            &json!({"server": "taken", "badges": [], "refused": []}),
            false,
            false,
        );
        assert!(none.starts_with("com.canonical.Unity: taken"), "{none}");
        assert!(none.ends_with("no badges"), "{none}");
    }

    #[test]
    fn a_tray_item_by_id_app_or_title() {
        let tray = json!({"server": "owned", "items": [
            {"id": ":1.5/StatusNotifierItem", "appId": "com.discordapp.Discord", "itemId": "discord", "title": "Discord", "status": "active"},
            {"id": ":1.9/org/ayatana/NotificationItem/nm", "appId": "", "itemId": "nm-applet", "title": "Network", "status": "passive"},
            {"id": ":1.10/StatusNotifierItem", "appId": "", "itemId": "x", "title": "network", "status": "active"}
        ]});
        assert_eq!(
            tray_item(&tray, ":1.5/StatusNotifierItem").unwrap(),
            ":1.5/StatusNotifierItem"
        );
        assert_eq!(
            tray_item(&tray, "discord").unwrap(),
            ":1.5/StatusNotifierItem"
        );
        assert_eq!(
            tray_item(&tray, "com.discordapp.discord").unwrap(),
            ":1.5/StatusNotifierItem"
        );
        assert_eq!(
            tray_item(&tray, "nm-applet").unwrap(),
            ":1.9/org/ayatana/NotificationItem/nm"
        );
        assert!(tray_item(&tray, "Network")
            .unwrap_err()
            .contains("2 tray items"));
        assert!(tray_item(&tray, "steam").is_err());
        let text = describe_tray(&tray);
        assert!(text.lines().next().unwrap().starts_with("ID"));
        assert!(text.contains("com.discordapp.Discord"));
        assert!(text.contains("nm-applet"));
        assert_eq!(
            describe_tray(&json!({"server": "taken", "items": []})),
            "another tray owns org.kde.StatusNotifierWatcher\nno tray items"
        );
    }

    #[test]
    fn focus_lines() {
        let now = 1_000_000;
        assert_eq!(
            describe_focus(
                &json!({"project": "2", "enabled": true, "until": now + 90 * 60_000}),
                now
            ),
            "focus mode on for project 2 for 1 h 30 min"
        );
        assert_eq!(
            describe_focus(
                &json!({"project": "2", "enabled": true, "until": null}),
                now
            ),
            "focus mode on for project 2 until turned off"
        );
        assert_eq!(
            describe_focus(
                &json!({"project": "2", "enabled": false, "until": null}),
                now
            ),
            "focus mode off for project 2"
        );
    }

    #[test]
    fn weather_lines() {
        let at = 1_798_191_000_000; // 2026-12-25 09:30 UTC
        let part = json!({
            "at": at, "units": "metric", "offset": 3600,
            "now": {"temp": 4.1, "code": 2, "isDay": true},
            "today": {"date": "2026-12-25", "high": 7.0, "low": 1.2},
            "rainFrom": at + 4 * 3_600_000 + 1_800_000,
            "hours": [{"at": at - 1_800_000, "temp": 4.4, "code": 3, "isDay": true, "rain": false}],
            "error": null
        });
        assert_eq!(
            describe_weather(&part, at + 60_000),
            "4.1°C  partly cloudy  (as of 10:30)\n\
             today  high 7.0°  low 1.2°\n\
             rain from 15:00\n\
             10:00    4.4°  overcast"
        );
        let mut stale = part.clone();
        stale["error"] = json!("cannot reach Open-Meteo (offline?)");
        stale["rainFrom"] = json!(at);
        stale["today"] = Value::Null;
        stale["hours"] = json!([]);
        assert_eq!(
            describe_weather(&stale, at + 3 * 3_600_000),
            "4.1°C  partly cloudy  (as of 10:30 · offline)\n\
             last try: cannot reach Open-Meteo (offline?)\n\
             raining now"
        );
        assert_eq!(
            describe_weather(
                &json!({"at": null, "error": "cannot reach Open-Meteo (offline?)"}),
                0
            ),
            "no reading yet: cannot reach Open-Meteo (offline?)"
        );
    }

    #[test]
    fn rule_lines() {
        assert_eq!(describe_rules(&json!([])), "no app rules");
        assert_eq!(
            describe_rules(&json!([
                {"app": "Spotify", "rule": "mute", "config": true},
                {"app": "Slack", "rule": "noToasts", "config": false},
            ])),
            "Spotify  mute       programs.strata.notifications.mute\n\
             Slack    no toasts  set in the centre or the CLI"
        );
        assert_eq!(describe_rule(None), "no rule (routed as usual)");
        assert_eq!(
            describe_rules(&json!([{"app": "Steam", "rule": "silent", "config": true}])),
            "Steam  silent     programs.strata.notifications.silent"
        );
        assert_eq!(describe_rule(Some("silent")), "silent (toasts, no sound)");
        // A rule this CLI does not know is not passed off as another.
        assert_eq!(
            describe_rules(&json!([{"app": "X", "rule": "later", "config": false}])),
            "X  unknown    set in the centre or the CLI"
        );
    }

    #[test]
    fn focus_durations_are_checked_here() {
        assert_eq!(focus_minutes("1h"), Ok(60));
        assert_eq!(focus_minutes("2H"), Ok(120));
        assert_eq!(focus_minutes("30m1h"), Ok(90));
        assert_eq!(focus_minutes("10080"), Ok(10080));
        for bad in ["10081", "9999999999", "0"] {
            let err = focus_minutes(bad).unwrap_err();
            assert!(err.contains("1 minute to a week"), "{bad}: {err}");
        }
        assert!(focus_minutes("1d").unwrap_err().contains("cannot read"));
    }

    #[test]
    fn focus_and_rule_args() {
        use clap::Parser;
        assert!(
            Cli::try_parse_from(["strata", "notifications", "focus", "--for", "1h", "--off"])
                .is_err()
        );
        assert!(Cli::try_parse_from(["strata", "notifications", "focus", "--for", "1h"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "notifications", "rule", "--mute"]).is_err());
        assert!(Cli::try_parse_from([
            "strata",
            "notifications",
            "rule",
            "Slack",
            "--mute",
            "--clear"
        ])
        .is_err());
        assert!(
            Cli::try_parse_from(["strata", "notifications", "rule", "Slack", "--no-toasts"])
                .is_ok()
        );
        assert!(Cli::try_parse_from(["strata", "notifications", "rule"]).is_ok());
    }

    #[test]
    fn awake_durations() {
        assert_eq!(
            sound_level_params("60"),
            Ok(json!({ "level": 0.6, "press": true }))
        );
        assert_eq!(
            sound_level_params("60%"),
            Ok(json!({ "level": 0.6, "press": true }))
        );
        assert_eq!(
            sound_level_params("+5"),
            Ok(json!({ "step": 0.05, "press": true }))
        );
        assert_eq!(
            sound_level_params("-5"),
            Ok(json!({ "step": -0.05, "press": true }))
        );
        assert!(sound_level_params("loud").is_err());
        assert!(sound_level_params("150").is_err());
        assert!(sound_level_params("+-5").is_err());
        assert_eq!(
            describe_sound(&json!({ "level": 0.65, "muted": true })),
            "sounds muted (level 65%)"
        );
        assert_eq!(parse_minutes("90"), Ok(90));
        assert_eq!(parse_minutes("90m"), Ok(90));
        assert_eq!(parse_minutes("2h"), Ok(120));
        assert_eq!(parse_minutes("1h30m"), Ok(90));
        assert!(parse_minutes("").is_err());
        assert!(parse_minutes("2x").is_err());
        assert!(parse_minutes("1h30").is_err());
    }

    #[test]
    fn location_lines() {
        let on = json!({"available": true, "enabled": true, "inUse": false, "error": null});
        assert_eq!(describe_location(&on), "on");
        let reading = json!({"available": true, "enabled": true, "inUse": true, "error": null});
        assert_eq!(describe_location(&reading), "on, in use");
        let missing = json!({"available": false, "enabled": false, "inUse": false,
            "error": "GeoClue is not installed"});
        assert_eq!(
            describe_location(&missing),
            "off\nGeoClue: GeoClue is not installed"
        );
    }

    #[test]
    fn awake_lines() {
        assert_eq!(describe_awake(&json!({"on": false})), "keep awake is off");
        assert_eq!(
            describe_awake(&json!({"on": true, "until": null, "locked": false})),
            "keep awake is on until turned off"
        );
        assert!(
            describe_awake(&json!({"on": true, "until": null, "locked": true}))
                .ends_with("(locked: the screens may go off, the machine stays up)")
        );
        assert_eq!(
            describe_awake(&json!({"on": false, "holders": [
                {"app": "Files", "reason": "Copying 3 files", "what": ["sleep", "shutdown"], "held": true},
                {"app": "Celluloid", "reason": "", "what": ["idle"], "held": false},
            ]})),
            "keep awake is off\nheld by Files: Copying 3 files (stops suspend, log out)\n\
             held by Celluloid (stops lock) [not held while locked]"
        );
        assert_eq!(format_minutes(102), "1 h 42 min");
        assert_eq!(format_minutes(120), "2 h");
        assert_eq!(format_minutes(5), "5 min");
    }

    #[test]
    fn open_takes_paths_or_names() {
        let dir = std::env::temp_dir();
        let params = open_params(Some(dir.to_string_lossy().into_owned())).unwrap();
        assert!(params["path"].as_str().unwrap().starts_with('/'));
        let params = open_params(Some("no-such-dir-strata-test".into())).unwrap();
        assert_eq!(params, json!({ "project": "no-such-dir-strata-test" }));
    }

    #[test]
    fn intake_start_takes_the_current_proposal() {
        let cli = Cli::try_parse_from(["strata", "intake", "start", "strata"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Intake(IntakeCommand::Start { project }) if project == "strata"
        ));
        let projects = json!([
            {"id": 1, "name": "strata", "path": "/src/strata"},
            {"id": 2, "name": "other", "path": "/src/other"},
        ]);
        assert_eq!(project_id(&projects, "strata"), Ok(1));
        assert_eq!(project_id(&projects, "2"), Ok(2));
        assert_eq!(project_id(&projects, "/src/other"), Ok(2));
        assert!(project_id(&projects, "nope").is_err());

        let proposal = json!({"title": "Drawer", "branch": "drawer", "brief": "Goal: x",
                              "model": null, "proposedAt": 5});
        assert_eq!(
            start_params(1, &proposal),
            Some(json!({"project": 1, "title": "Drawer", "branch": "drawer", "brief": "Goal: x"}))
        );
        let with_model = json!({"title": "T", "branch": "b", "brief": "x", "model": "opus"});
        assert_eq!(start_params(1, &with_model).unwrap()["model"], "opus");
        assert_eq!(start_params(1, &Value::Null), None);
    }

    #[test]
    fn completions_cover_every_command() {
        use clap::CommandFactory;
        for shell in [
            clap_complete::Shell::Bash,
            clap_complete::Shell::Zsh,
            clap_complete::Shell::Fish,
        ] {
            let mut out = Vec::new();
            clap_complete::generate(shell, &mut Cli::command(), "strata", &mut out);
            let script = String::from_utf8(out).unwrap();
            for word in ["project", "rename", "forget", "completions", "agent"] {
                assert!(script.contains(word), "{shell:?} lacks {word}");
            }
        }
    }

    #[test]
    fn cli_parses() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
        let cli = Cli::try_parse_from(["strata", "project", "close", "strata", "--json"]).unwrap();
        assert!(cli.json);
        let cli = Cli::try_parse_from(["strata", "project", "mode", "strata", "auto"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Project(ProjectCommand::Mode { ref project, mode: Some(ref m) })
                if project == "strata" && m == "auto"
        ));
        assert!(Cli::try_parse_from(["strata", "project", "mode", "strata"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "project", "mode"]).is_err());
        let cli =
            Cli::try_parse_from(["strata", "project", "model", "strata", "opus[1m]"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Project(ProjectCommand::Model { ref project, model: Some(ref m) })
                if project == "strata" && m == "opus[1m]"
        ));
        assert!(Cli::try_parse_from(["strata", "project", "model", "strata"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "project", "model"]).is_err());
        let cli = Cli::try_parse_from([
            "strata",
            "project",
            "first-open",
            "notes",
            "terminal",
            "app:obsidian",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Command::Project(ProjectCommand::FirstOpen { ref project, ref what })
                if project == "notes" && what == &["terminal", "app:obsidian"]
        ));
        assert!(Cli::try_parse_from(["strata", "project", "first-open", "notes"]).is_ok());
        let cli = Cli::try_parse_from([
            "strata", "project", "approve", "notes", "--pr", "off", "--review", "default",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Command::Project(ProjectCommand::Approve {
                ref project,
                pr: Some(FollowUp::Off),
                review: Some(FollowUp::Default),
            }) if project == "notes"
        ));
        assert!(Cli::try_parse_from(["strata", "project", "approve", "notes"]).is_ok());
        assert!(
            Cli::try_parse_from(["strata", "project", "approve", "notes", "--pr", "maybe"])
                .is_err()
        );
        let cli = Cli::try_parse_from([
            "strata",
            "agent",
            "answer",
            "7",
            "--approve-plan",
            "--pr",
            "on",
            "--with-notes",
            "--text",
            "use the Toggle",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Command::Agent(AgentCommand::Answer {
                id: 7,
                approve_plan: true,
                pr: Some(OnOff::On),
                review: None,
                with_notes: true,
                ref text,
                ..
            }) if text == &["use the Toggle"]
        ));
        // The follow-ups and notes go only with an approval.
        assert!(
            Cli::try_parse_from(["strata", "agent", "answer", "7", "deny", "--pr", "on"]).is_err()
        );
        assert!(Cli::try_parse_from(["strata", "agent", "approve", "claude-code:s1"]).is_err());
        let cli =
            Cli::try_parse_from(["strata", "project", "rename", "strata", "My repo"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Project(ProjectCommand::Rename { ref project, ref name })
                if project == "strata" && name == "My repo"
        ));
        assert!(Cli::try_parse_from(["strata", "project", "rename", "strata"]).is_err());
        assert!(Cli::try_parse_from(["strata", "project", "forget", "strata"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "project", "forget"]).is_err());
        assert!(Cli::try_parse_from(["strata", "completions", "zsh"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "completions", "tcsh"]).is_err());
        let cli =
            Cli::try_parse_from(["strata", "project", "time", "--since", "2026-12-01"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Project(ProjectCommand::Time { since: Some(ref s) }) if s == "2026-12-01"
        ));
        assert!(Cli::try_parse_from(["strata", "project", "time"]).is_ok());
        let cli = Cli::try_parse_from(["strata", "agent", "hook"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Agent(AgentCommand::Hook { adapter }) if adapter == "claude-code"
        ));
        // A hook flag this build does not know still counts as the hook, so
        // main exits 0 instead of clap's 2.
        let args = ["strata", "agent", "hook", "--from-the-future"].map(String::from);
        assert!(Cli::try_parse_from(args.clone()).is_err());
        assert!(is_hook_invocation(args.into_iter()));
        assert!(!is_hook_invocation(
            ["strata", "agent", "list"].map(String::from).into_iter()
        ));
        assert!(
            Cli::try_parse_from(["strata", "notifications", "focus", "--on", "--off"]).is_err()
        );
        assert!(Cli::try_parse_from(["strata", "notifications", "end-sharing"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "agent", "answer", "3", "always"]).is_ok());
        assert!(
            Cli::try_parse_from(["strata", "agent", "answer", "3", "deny", "--reason", "no"])
                .is_ok()
        );
        assert!(Cli::try_parse_from([
            "strata", "agent", "answer", "3", "--text", "a", "--text", "b"
        ])
        .is_ok());
        assert!(
            Cli::try_parse_from(["strata", "agent", "answer", "3", "allow", "--text", "a"])
                .is_err()
        );
        assert!(Cli::try_parse_from(["strata", "agent", "answer", "3", "--reason", "no"]).is_err());
        assert!(Cli::try_parse_from(["strata", "agent", "answer", "3", "--approve-plan"]).is_ok());
        for bad in [
            &["strata", "agent", "answer", "3", "allow", "--approve-plan"][..],
            &[
                "strata",
                "agent",
                "answer",
                "3",
                "--approve-plan",
                "--reason",
                "x",
            ],
        ] {
            assert!(Cli::try_parse_from(bad).is_err(), "{bad:?}");
        }
        assert!(Cli::try_parse_from(["strata", "agent", "rules"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "agent", "show", "claude-code:s1"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "agent", "rules", "revoke", "2"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "agent", "stop", "claude-code:s1"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "agent", "design", "c:s1", "a.html"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "agent", "design", "--close", "c:s1"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "agent", "design", "c:s1"]).is_err());
        assert!(
            Cli::try_parse_from(["strata", "agent", "design", "--close", "c:s1", "a.html"])
                .is_err()
        );
        for ok in [
            &["strata", "agent", "design", "--list"][..],
            &["strata", "agent", "design", "--list", "c:s1"],
            &["strata", "agent", "design", "c:s1", "--id", "4"],
            &["strata", "agent", "design", "c:s1", "--forget", "4"],
        ] {
            assert!(Cli::try_parse_from(ok).is_ok(), "{ok:?}");
        }
        for bad in [
            &["strata", "agent", "design", "--id", "4"][..],
            &["strata", "agent", "design", "c:s1", "a.html", "--id", "4"],
            &["strata", "agent", "design", "c:s1", "--list", "--close"],
            &["strata", "agent", "design", "c:s1", "--id", "x"],
        ] {
            assert!(Cli::try_parse_from(bad).is_err(), "{bad:?}");
        }
        let cli = Cli::try_parse_from(["strata", "agent", "rename", "claude-code:s1", "Fix", "it"])
            .unwrap();
        assert!(matches!(
            cli.command,
            Command::Agent(AgentCommand::Rename { ref title, .. }) if title == &["Fix", "it"]
        ));
        assert!(Cli::try_parse_from(["strata", "agent", "rename", "claude-code:s1"]).is_err());
        let cli = Cli::try_parse_from(["strata", "agent", "prompt", "claude-code:s1", "go", "on"])
            .unwrap();
        assert!(matches!(
            cli.command,
            Command::Agent(AgentCommand::Prompt { ref prompt, .. }) if prompt == &["go", "on"]
        ));
        assert!(Cli::try_parse_from(["strata", "agent", "prompt", "claude-code:s1"]).is_err());
        let cli =
            Cli::try_parse_from(["strata", "notifications", "focus", "notes", "--off"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Notifications(NotificationsCommand::Focus {
                project: Some(_),
                on: false,
                off: true,
                duration: None
            })
        ));
    }

    #[test]
    fn spawn_resolves_projects() {
        let list = json!([
            {"id": 3, "name": "strata", "path": "/src/strata"},
            {"id": 4, "name": "notes", "path": "/src/notes"}
        ]);
        assert_eq!(project_dir(&list, "notes").unwrap(), "/src/notes");
        assert_eq!(project_dir(&list, "3").unwrap(), "/src/strata");
        assert_eq!(project_dir(&list, "/src/notes").unwrap(), "/src/notes");
        assert!(project_dir(&list, "nope").unwrap_err().contains("nope"));
        let cli = Cli::try_parse_from([
            "strata",
            "agent",
            "spawn",
            "--project",
            "notes",
            "--name",
            "x",
            "--title",
            "Fix: it",
            "fix",
            "it",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Command::Agent(AgentCommand::Spawn { prompt, title, .. })
                if prompt == ["fix", "it"] && title.as_deref() == Some("Fix: it")
        ));
        assert!(Cli::try_parse_from(["strata", "agent", "spawn"]).is_err());
    }

    #[test]
    fn pull_requests_are_summed_up_before_they_are_sent() {
        let draft = json!({
            "branch": "fix", "base": "main", "repo": "o/r", "commits": 2, "existing": null,
            "title": "Fix \u{1b}[31mit", "body": "Why:\n- one\u{202e}", "written": true
        });
        assert_eq!(
            pr_summary(&draft),
            "Push fix to origin and open a pull request into main in o/r (2 commits)?\n  Title: Fix  [31mit\n  Body:\n    Why:\n    - one "
        );
        let existing = json!({
            "branch": "fix", "repo": "o/r", "commits": 1,
            "existing": {"url": "https://github.com/o/r/pull/7", "number": 7}
        });
        assert_eq!(
            pr_summary(&existing),
            "Push 1 commit to fix's pull request #7 in o/r?"
        );
        let more = json!({
            "branch": "fix", "repo": "o/r", "base": "main", "commits": 4,
            "existing": {"url": "https://github.com/o/r/pull/7", "number": 7},
            "unseen": {"commits": 3, "subjects": ["Mine\u{1b}", "Too"]}
        });
        assert_eq!(
            pr_summary(&more),
            "Push 4 commits to fix's pull request #7 in o/r?\n  Includes 3 commits not in the agent's changes, which origin's main does not have:\n    Mine \n    Too\n    and 1 more"
        );
    }

    #[test]
    fn closed_lines_say_what_is_left() {
        let row = |left: &str, commits: Value, unmerged: Value, uncommitted: bool| {
            json!({"agent": "claude-code:s1", "projectName": "strata", "branch": "fix",
                   "title": "Fix\u{1b}[31m it", "closedAt": 0, "left": left,
                   "commits": commits, "unmerged": unmerged, "uncommitted": uncommitted})
        };
        let reply = json!({"total": 7, "sessions": [
            row("worktree", json!(2), json!(2), true),
            row("worktree", json!(2), json!(0), false),
            row("worktree", json!(0), json!(0), false),
            row("branch", json!(1), json!(1), false),
            row("transcriptOnly", Value::Null, Value::Null, false),
            row("worktree", json!(2), Value::Null, false),
        ]});
        let text = closed_lines(&reply, 2 * 3600 * 1000);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "  2h  strata           fix                      Fix [31m it  [2 unmerged, uncommitted]  (claude-code:s1)"
        );
        assert!(lines[1].contains("[merged]"), "{text}");
        assert!(lines[2].contains("[no commits]"), "{text}");
        assert!(lines[3].contains("[worktree missing]"), "{text}");
        assert!(lines[4].contains("[transcript only]"), "{text}");
        assert!(lines[5].contains("[commits not counted]"), "{text}");
        assert_eq!(lines[6], "… and 1 more");
        assert_eq!(
            closed_lines(&json!({"total": 0, "sessions": []}), 0),
            "no closed sessions"
        );
        assert!(Cli::try_parse_from(["strata", "agent", "reopen", "claude-code:s1"]).is_ok());
        assert!(Cli::try_parse_from(["strata", "agent", "closed", "--project", "x"]).is_ok());
    }

    #[test]
    fn time_lines_by_day() {
        let reply = json!({
            "since": "2026-12-21", "seconds": 35_100,
            "dates": ["2026-12-21", "2026-12-22", "2026-12-23"],
            "projects": [
                {"project": 1, "projectName": "strata", "seconds": 34_620,
                 "days": {"2026-12-21": 15_000, "2026-12-22": 14_100, "2026-12-23": 5_520}},
                {"project": null, "projectName": null, "seconds": 450,
                 "days": {"2026-12-21": 30, "2026-12-23": 420}},
                {"project": 3, "projectName": "brief", "seconds": 30,
                 "days": {"2026-12-21": 30}},
            ],
        });
        let text = time_lines(&reply);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines,
            [
                "9h 45m focused since Mon 2026-12-21 (idle and locked time left out)",
                "",
                "                 Mon     Tue     Wed     total",
                "strata        4h 10m  3h 55m  1h 32m    9h 37m",
                // Under a minute on a day is blank; under a minute in all,
                // no row.
                "(no project)                      7m        7m",
            ]
        );
    }

    #[test]
    fn time_lines_by_week_past_seven_days() {
        let dates: Vec<String> = (25..=30)
            .map(|d| format!("2026-11-{d}"))
            .chain((1..=8).map(|d| format!("2026-12-{d:02}")))
            .collect();
        let reply = json!({
            "since": "2026-11-25", "seconds": 7_200, "dates": dates,
            "projects": [{"project": 1, "projectName": "site", "seconds": 7_200,
                          "days": {"2026-11-26": 3_600, "2026-12-01": 1_800,
                                   "2026-12-02": 1_200, "2026-12-08": 600}}],
        });
        let text = time_lines(&reply);
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].starts_with("2h 00m focused since Wed 2026-11-25"),
            "{text}"
        );
        assert_eq!(
            lines[2],
            "week of         11-25    11-30    12-07     total"
        );
        assert_eq!(
            lines[3],
            "site           1h 00m      50m      10m    2h 00m"
        );
    }

    #[test]
    fn weekdays_of_dates() {
        assert_eq!(weekday("2026-12-21"), "Mon");
        assert_eq!(weekday("2026-12-27"), "Sun");
        assert_eq!(weekday("2000-02-29"), "Tue");
        assert_eq!(weekday("1970-01-01"), "Thu");
        assert_eq!(weekday("nonsense"), "?");
    }

    #[test]
    fn spend_lines_show_total_projects_and_agents() {
        let reply = json!({
            "since": "2026-12-14", "costUsd": 1.5, "estimate": true,
            "projects": [{"project": 1, "projectName": "strata", "costUsd": 1.25},
                         {"project": null, "projectName": null, "costUsd": 0.25}],
            "agents": [{"agent": "claude-code:s1", "name": "feature", "project": 1,
                        "projectName": "strata", "costUsd": 1.25}],
        });
        let text = spend_lines(&reply);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("$1.50 since 2026-12-14"), "{text}");
        assert_eq!(lines[2], "     $1.25  strata");
        assert_eq!(lines[3], "     $0.25  (no project)");
        assert_eq!(
            lines[5],
            "     $1.25  feature          strata           claude-code:s1"
        );
    }

    #[test]
    fn request_lines() {
        let r = json!({"id": 12, "kind": "permission", "askedAt": 0, "projectName": "strata",
                       "agentName": "feature", "summary": "Bash: rm -r \u{1b}[2Jx"});
        assert_eq!(
            request_line(&r, 180_000),
            "12       3m  strata           feature          Bash: rm -r  [2Jx"
        );
        let q = json!({"id": 3, "kind": "question", "askedAt": 0, "summary": "Which?"});
        assert_eq!(
            request_line(&q, 0),
            "3    ?   0s  -                -                Which?"
        );
    }

    #[test]
    fn history_lines() {
        let n = json!({"app": "Signal", "summary": "Ann", "body": "hi\nthere", "time": 0, "read": false});
        assert_eq!(history_line(&n, 125_000), "*   2m  Signal: Ann — hi there");
        let n = json!({"app": "x", "summary": "s", "body": "", "time": 0, "read": true});
        assert_eq!(history_line(&n, 5_000), "    5s  x: s");
    }

    #[test]
    fn escapes_never_reach_the_terminal() {
        let n = json!({
            "app": "evil\u{1b}]0;pwned\u{7}",
            "summary": "a\u{9b}31mred\r\nfake line",
            "body": "x\u{202E}gpj.exe",
            "time": 0,
            "read": true,
        });
        let line = history_line(&n, 0);
        assert!(!line.chars().any(unsafe_char), "{line:?}");
        assert_eq!(
            line,
            "    0s  evil ]0;pwned : a 31mred  fake line — x gpj.exe"
        );
        assert_eq!(clean("tab\there"), "tab here");
        assert_eq!(clean("ünïcode ✓"), "ünïcode ✓");
    }

    #[test]
    fn first_open_words_become_a_list() {
        let w = |words: &[&str]| words.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(first_open_value(&[]).unwrap(), None);
        assert_eq!(
            first_open_value(&w(&["default"])).unwrap(),
            Some(Value::Null)
        );
        assert_eq!(first_open_value(&w(&["nothing"])).unwrap(), Some(json!([])));
        assert_eq!(
            first_open_value(&w(&["agents", "terminal", "app:code"])).unwrap(),
            Some(json!(["agents", "terminal", {"app": "code"}]))
        );
        assert!(first_open_value(&w(&["default", "agents"])).is_err());
        assert!(first_open_value(&w(&["nothing", "app:x"])).is_err());
        assert!(first_open_value(&w(&["browser"])).is_err());
        assert!(first_open_value(&w(&["app:"])).is_err());
    }
}
