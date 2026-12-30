//! Agents: coding-agent CLIs (Claude Code first) tracked through their hooks.
//!
//! - `machine`: the shared state machine (idle, running, needs permission,
//!   waiting for input, done, failed).
//! - `adapter`: [`adapter::AgentAdapter`], which maps one CLI's raw events
//!   onto the machine; `claude_code` is the first.
//! - `link`: which project an agent belongs to, by directory or worktree.
//! - `host`: agents strata runs itself, through the agent host (the Agent
//!   SDK sidecar): spawning, prompting, interrupting and stopping them, and
//!   the host attaching, reporting and going away.
//! - `worktree`: the git worktree each hosted agent works in.
//! - `brief`: what each hosted agent was started to do (its first prompt)
//!   and its title, kept after the agent is gone.
//! - `review`: diff review of a hosted agent's worktree, and merging,
//!   rebasing and dismissing its branch.
//! - `sdk`: the host's Agent SDK messages mapped onto the machine, the
//!   second source of state beside the hook adapters.
//! - `requests`: hosted agents' permission requests and questions, the
//!   answers clients give them, and "always allow" rules.
//! - `messages`: each agent's conversation, from its transcript, for
//!   clients to catch up on and follow (`agent.messages.*`).
//! - `commands`: hosted agents' slash commands, as the host reports them.
//! - `suggestion`: a hosted agent's suggested next prompt.
//! - `model`: a hosted agent's model and permission mode.
//! - `live`: what a hosted agent is doing right now: its tool, the turn's
//!   time, tokens and cost, and its sub-agents and background tasks.
//! - `upgrade`: restarting a stale agent host onto the expected build once
//!   no hosted agent is busy.
//! - `design`: design mode: the HTML design a hosted agent shows, the
//!   notes pinned to it that go with the next prompt, and starting the
//!   design viewer.
//! - `intake`: project intake: each project's intake conversation (a
//!   read-only hosted agent in its main checkout) and the snapshot it
//!   starts from.
//! - `idea`: parked ideas: intake conversations set aside to resume
//!   later, and parking idle ones.
//! - `reopen`: closed sessions: listing the hosted agents that were closed
//!   with their worktree kept, and reopening one where it left off.
//! - `rpc`: `agent.event` (what hooks call), `agent.list`, `agent.forget`,
//!   `agent.spawn` and the other hosted-agent methods, and `agent.host.*`.
//!
//! The service keeps every known agent in memory, persists them (so a
//! daemon restart keeps running sessions), publishes the `agents` state
//! part, and announces state changes on [`AgentService::subscribe`] for the
//! attention router.
//!
//! Agents are forgotten when their session ends (`SessionEnd`), when their
//! process is gone (checked every [`SWEEP_INTERVAL`]; one that died
//! mid-turn is kept as `failed` for [`ENDED_RETENTION_MS`] first), or, if
//! their process is unknown, after [`SILENT_EXPIRY_MS`] without an event.
//!
//! Agents in terminals are read-only: nothing here answers their prompts.
//! Hosted agents (phase 3, see docs/design.md) are driven through the host;
//! hook events for their sessions are ignored, so no turn counts twice.

pub mod adapter;
pub mod approve;
pub mod archive;
pub mod attachment;
pub mod brief;
pub mod claude_code;
pub mod commands;
pub mod conversations;
pub mod design;
pub mod files;
pub mod github;
pub mod host;
pub mod idea;
pub mod intake;
pub mod intake_github;
pub mod intake_message;
mod intake_unsent;
pub mod issues;
pub mod keep_awake;
pub mod limits;
mod link;
pub mod live;
pub mod machine;
pub mod messages;
pub mod model;
pub mod phone;
pub mod plan;
pub mod process;
pub mod pull_request;
pub mod pulls;
pub mod receipts;
pub mod remote;
pub mod reopen;
pub mod requests;
pub mod review;
pub mod review_notes;
pub mod rpc;
pub mod sdk;
pub mod session_proposal;
pub mod session_refs;
pub mod spend;
mod store;
pub mod suggestion;
pub mod title;
pub mod upgrade;
pub mod work;
pub mod working;
pub mod worktree;

use process::Processes;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use strata_ipc::{ProjectInfo, RpcError};
use tokio::sync::broadcast;

use adapter::Adapters;
use machine::{Activity, Agent, AgentState};
use strata_base::state::StateHub;
use strata_base::store::Store;

/// How often dead agents are looked for.
pub const SWEEP_INTERVAL: Duration = Duration::from_secs(10);
/// How long an agent that died mid-turn stays visible as failed.
pub const ENDED_RETENTION_MS: i64 = 10 * 60 * 1000;
/// An agent whose process the hook could not identify is forgotten after
/// this long without an event. Agents with a known process live exactly as
/// long as it does, however quiet.
pub const SILENT_EXPIRY_MS: i64 = 12 * 60 * 60 * 1000;
/// At most this many agents are tracked. `agent.event` comes from any
/// client of the socket; a runaway one must not grow the part (republished
/// on every event) and the table without bound. New sessions beyond it are
/// refused; known ones keep reporting.
pub const MAX_AGENTS: usize = 256;
/// Longest session id and working directory accepted, in bytes.
const MAX_SESSION_LEN: usize = 256;
const MAX_CWD_LEN: usize = 4096;

/// One agent as clients see it: an element of the `agents` state part and
/// of `agent.list`. The first six fields are the schema the shell was built
/// against; the rest are additions.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub id: String,
    /// The project's id, as a string; `null` outside every project.
    pub project: Option<String>,
    pub name: String,
    pub state: AgentState,
    pub detail: Option<String>,
    /// When state or detail last changed, unix milliseconds.
    pub updated_at: i64,

    /// The same project id as a number, as `projects[].id` has it.
    pub project_id: Option<i64>,
    pub project_name: Option<String>,
    pub adapter: String,
    /// "Claude Code".
    pub adapter_label: String,
    /// The CLI's own session id.
    pub session: String,
    pub cwd: Option<String>,
    pub pid: Option<i64>,
    /// When the current state began.
    pub since: i64,
    pub started_at: i64,
    /// The process is gone (it died mid-turn); the entry disappears soon.
    pub ended: bool,
    /// strata runs this agent itself, through the agent host; otherwise it
    /// runs in a terminal and is only watched.
    pub hosted: bool,
    /// When strata handed this hosted agent over to a terminal (unix
    /// milliseconds): it is a terminal agent from then on, watched through
    /// hooks; `null` if it never was.
    pub handed_off_at: Option<i64>,
    /// A hosted agent's git worktree, and the branch checked out in it.
    pub worktree: Option<String>,
    pub branch: Option<String>,
    /// When its review was last closed (merged or dismissed), unix
    /// milliseconds; `null` if never.
    pub reviewed_at: Option<i64>,
    /// Done, with a worktree, and not reviewed since it became done: the
    /// inbox's "done · review" group.
    pub awaiting_review: bool,
    /// The pull request last opened from its branch (#246), if any.
    pub pull_request: Option<worktree::PullRequest>,
    /// What surfaces call the agent: a hosted agent's title (its Claude Code
    /// session's name too), else `name`. Never empty.
    pub title: String,
    /// A hosted agent's suggested next prompt while it is done (one plain
    /// paragraph), else `null`.
    pub suggestion: Option<String>,
    /// A hosted agent's live status ([`live`]): the tool it runs, the
    /// turn's stats, its sub-agents and background tasks. `null` for agents
    /// in terminals.
    pub live: Option<live::Live>,
    /// A hosted agent's model ([`model`]): the one its running session
    /// reported, else the one it starts with; `null` for Claude Code's
    /// default (and for agents in terminals).
    pub model: Option<String>,
    /// A hosted agent's permission mode: `default`, `acceptEdits`, `plan`,
    /// `auto`, `dontAsk` or `bypassPermissions`; `null` until its session
    /// says (Claude Code's settings decide) and for agents in terminals.
    pub permission_mode: Option<String>,
    /// The mode its session started in (`Agent::start_mode`): for the Auto
    /// and Bypass toast only, not sent to clients.
    #[serde(skip)]
    pub start_mode: Option<String>,
    /// The mode an approved plan moved it into, while it is still in it
    /// (`Agent::approved_mode`): for the Auto toast only, not sent to
    /// clients.
    #[serde(skip)]
    pub approved_mode: Option<String>,
    /// A project's intake conversation ([`intake`]): it runs in the
    /// project's main checkout with read-only tools, and has no worktree.
    /// Left out of the inbox and the overlay's agent list.
    pub intake: bool,
    /// A hosted agent's permission requests and questions also go to the
    /// phone ([`remote`]). Always `false` for agents in terminals.
    pub remote: bool,
    /// Its conversation also goes to the phone: prompts and each turn's
    /// final reply (the Conversation level). Only with `remote`.
    pub relay: bool,
    /// The usage limit that ended its last turn, while it is failed on it
    /// ([`limits`]): `{type, resetsAt}`, either `null` if unknown.
    pub limit: Option<LimitInfo>,
    /// When strata will prompt it to go on after its limit resets (unix
    /// milliseconds), if asked to (`agent.resumeAtReset`).
    pub resume_at: Option<i64>,
    /// A regular hosted session's proposal card ([`session_proposal`]):
    /// the session it proposed, until the user starts or closes it.
    pub proposal: Option<intake::Proposal>,
}

/// [`AgentInfo::limit`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitInfo {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub resets_at: Option<i64>,
}

/// A change to one agent, for the attention router (#5), which subscribes
/// with [`AgentService::subscribe`]. `from: None` is a new agent, `to:
/// None` one that was forgotten. Only changes of state are sent, not every
/// tool call. `to.needs_attention()` is the "agent needs you" input of the
/// router's table.
// Nothing consumes these until the router lands.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Transition {
    /// The agent after the change (before it, for a forgotten one).
    pub agent: AgentInfo,
    pub from: Option<AgentState>,
    pub to: Option<AgentState>,
}

/// What `agent.event` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EventResult {
    /// The agent the event was for, or `null` if the event was ignored.
    pub agent: Option<String>,
    /// Its state after the event; `null` if ignored or the session ended.
    pub state: Option<AgentState>,
}

#[derive(Clone)]
struct Link {
    project: Option<i64>,
    name: String,
}

#[derive(Default)]
struct Inner {
    agents: BTreeMap<String, Agent>,
    /// Every project but Home, which has no agents: a session under the
    /// home directory in no other project stays in none.
    projects: Vec<ProjectInfo>,
    /// The Home project's id, to say why it has no agent window.
    home: Option<i64>,
    /// cwd -> project, cleared whenever the project list changes: linking
    /// walks the file system.
    links: HashMap<String, Link>,
    /// Hosted agents' worktrees, by agent id. They outlive their agents.
    worktrees: BTreeMap<String, worktree::Worktree>,
    /// Hosted agents' permission requests and questions, by id: waiting
    /// for an answer, or answered and not yet received by the host.
    requests: BTreeMap<i64, requests::Request>,
    /// Hosted agents being handed off: a prompt is refused for them, so
    /// none reaches the host between the stop and the hand-off.
    handing_off: HashSet<String>,
    /// Prompts on their way to the host, by agent: a hand-off is refused
    /// while one is, since the prompt could start the session again after
    /// the hand-off stopped it.
    prompting: HashMap<String, usize>,
    /// Hosted agents being spawned, until the spawn has finished (cleaned
    /// up, if it failed): the value is how the host closed the session
    /// meanwhile, if it did (`Some(error)`). A close that arrives in that
    /// time is held for the spawn to report, not refused.
    spawning: HashMap<String, Option<Option<String>>>,
    /// Agents whose branch is being merged or rebased (`review`): prompts
    /// and hand-offs are refused for them meanwhile.
    reviewing: HashSet<String>,
    /// Hosted agents' slash commands, as the host last reported them
    /// ([`commands`]).
    commands: HashMap<String, Vec<commands::Command>>,
    /// Agents whose title was asked of the host this run (`title`): asked
    /// once, whatever the answer.
    titling: HashSet<String>,
    /// Agents whose title is being asked of the host right now: the host
    /// is not idle meanwhile ([`upgrade`]).
    asking_title: HashSet<String>,
    /// Agents whose Claude Code session does not have their title yet: it
    /// is sent again after their next turn.
    title_pending: HashSet<String>,
    /// Hosted agents' suggested next prompts, each with the `since` of the
    /// state it arrived in ([`suggestion`]).
    /// A hosted agent's turn: the limit window its session last reported
    /// refusing requests, until the turn's result. The window a limited
    /// turn waits for (`AgentService::mark_limited_locked`).
    turn_limits: HashMap<String, machine::Limit>,
    /// Resumes at reset the host refused, by agent, since the last that
    /// worked or was given up on (`AgentService::rearm_resume`).
    resume_attempts: HashMap<String, u32>,
    suggestions: HashMap<String, (String, i64)>,
    /// Hosted agents' live status, by agent ([`live`]). Not stored.
    live: HashMap<String, live::Live>,
    /// The model each running hosted session last reported ([`model`]).
    /// Not stored.
    models: HashMap<String, String>,
    /// Permission-mode switches on their way to the host, by agent (a
    /// switch into bypass restarts the session): the host is not idle
    /// meanwhile ([`upgrade`]).
    switching: HashMap<String, usize>,
    /// Whether the host runs the expected build ([`upgrade`]).
    upgrade: upgrade::Upgrade,
    /// Hosted agents' shown designs, by agent ([`design`]); the other
    /// design records are only in the store.
    designs: BTreeMap<String, design::Design>,
    /// Hosted agents' unsent review notes, by agent, oldest first
    /// ([`review_notes`]); an agent without any has no entry.
    review_notes: BTreeMap<String, Vec<review_notes::ReviewNote>>,
    /// The session the user has in focus, as the shell last said
    /// (`agent.window.focus`): an agent window is the active window and
    /// shows it. Not stored.
    focused: Option<design::Focus>,
    /// The shell connections whose close is watched, to drop the focus they
    /// reported ([`design`]).
    focus_peers: HashSet<usize>,
    /// Design requests whose Open is being carried out: a second answer
    /// meanwhile changes nothing.
    design_opening: HashSet<i64>,
    /// When the user last dismissed a design request, by agent and path:
    /// a plan does not ask about that page again until it changes
    /// ([`plan`]). Not stored.
    design_dismissed: HashMap<(String, String), i64>,
    /// The waiting plan (its request) each shown plan page was written
    /// from, by agent ([`plan`]). Not stored.
    plan_shown: HashMap<String, i64>,
    /// Each project's current intake conversation, by project ([`intake`]).
    intakes: BTreeMap<i64, intake::Intake>,
    /// Prompts a project's ended intake conversations never took, until its
    /// next one opens ([`intake_unsent`]). Not stored.
    intake_unsent: HashMap<i64, Vec<live::Queued>>,
    /// Projects whose intake is starting a session (`project.intake.start`),
    /// so a second Start waits for the first.
    intake_starting: HashSet<i64>,
    /// Regular sessions' proposal cards and the notes their next prompts
    /// carry, by agent ([`session_proposal`]); one without either has no
    /// entry.
    cards: BTreeMap<String, session_proposal::Card>,
    /// Agents whose card is being started (`agent.proposal.start`).
    card_starting: HashSet<String>,
    /// Each project's parked ideas, most recently touched first ([`idea`]):
    /// the `intake` part and the snapshot list them.
    ideas: BTreeMap<i64, Vec<idea::IdeaRecord>>,
    /// Each project's open GitHub issues as last fetched, by project,
    /// order and label ([`issues`]). Not stored.
    issue_cache: HashMap<issues::CacheKey, issues::Cached>,
    /// Each project's open pull requests as last fetched, by project and
    /// repository ([`pulls`]). Not stored.
    pull_cache: HashMap<(i64, String), pulls::Cached>,
    /// Each repository's open issue and pull request counts as last
    /// fetched, by `owner/name` ([`pulls`]). Not stored.
    count_cache: HashMap<String, pulls::CachedCounts>,
    /// Projects whose intake conversation is being parked.
    parking: HashSet<i64>,
    /// A park waiting on the orchestrator's turn, by project: the turn's
    /// end sends what its `park_idea` gave, if anything ([`idea`]).
    park_waiters: HashMap<i64, tokio::sync::oneshot::Sender<Option<(String, String)>>>,
    /// Remote control: whether it is set up, and what the bridge last said
    /// ([`remote`]).
    remote: remote::RemoteSlot,
    /// Pull requests written and shown for confirmation, by agent
    /// ([`pull_request`]): what `agent.pullRequest` sends. Not stored.
    pr_drafts: HashMap<String, pull_request::Written>,
    /// The last number given to one.
    last_pr_draft: i64,
}

pub struct AgentService {
    store: Store,
    hub: Arc<StateHub>,
    adapters: Adapters,
    processes: Processes,
    inner: Mutex<Inner>,
    /// Held from writing a plan's page to showing it, so that another
    /// plan's page does not come between ([`plan`]).
    plan_page: tokio::sync::Mutex<()>,
    transitions: broadcast::Sender<Transition>,
    /// The attached agent host, if any. Never locked together with `inner`.
    host: Mutex<host::HostSlot>,
    /// The git to run (`git` on `PATH` unless [`AgentService::use_git`]).
    git: OnceLock<String>,
    /// How the intake orchestrator's GitHub tools read GitHub (`gh` on
    /// `PATH` for the token unless [`AgentService::use_github`]).
    github: OnceLock<github::Github>,
    /// What a design's Approve asks for by default ([`approve`]; the
    /// config's `design.approve` once [`AgentService::use_approve`]).
    approve: OnceLock<strata_base::config::ApproveConfig>,
    /// The Claude Code a hand-off runs in the terminal (`claude` on `PATH`
    /// unless [`AgentService::use_claude`]).
    claude: OnceLock<String>,
    /// What opens a hand-off's terminal (the project service).
    terminals: OnceLock<Arc<dyn host::TerminalOpener>>,
    /// What the files of agents' worktrees hashed to ([`work`]).
    hashes: Arc<work::Hashes>,
    /// Held while a worktree is made or removed, so two spawns cannot pick
    /// the same name.
    worktree_lock: tokio::sync::Mutex<()>,
    /// The directories `agent.files` is listing now: one listing of each
    /// at a time ([`files`]).
    listing: Mutex<HashSet<PathBuf>>,
    /// When each repository's `origin` was last fetched to keep its
    /// checkout current, and why it failed if it did
    /// ([`AgentService::sync_checkout`]). Held across a fetch, so two
    /// callers never fetch one repository at once.
    fetched: tokio::sync::Mutex<
        std::collections::HashMap<PathBuf, (std::time::Instant, Option<String>)>,
    >,
    /// Whether each repository can have pull requests opened from strata
    /// (`gh` signed in, `origin` on github.com), and when that was checked
    /// ([`pull_request`]). Never locked together with `inner`.
    pr_ready: Mutex<HashMap<PathBuf, (std::time::Instant, bool)>>,
    /// What agents spend (the `spend` part). Never locks `inner`.
    spend: spend::Spend,
    /// The account's usage limit windows (the `limits` part). Never locks
    /// `inner`.
    limits: limits::Limits,
    /// Each agent's conversation, for clients that follow it. Never locks
    /// `inner`.
    messages: Arc<messages::Streams>,
    /// The host build expected and how to restart a host that runs another
    /// ([`upgrade`]); unset, no host is stale.
    host_build: OnceLock<(String, Arc<dyn upgrade::HostRestarter>)>,
    /// Woken on changes while the host waits for a restart.
    host_wake: tokio::sync::Notify,
    /// A restart is scheduled ([`AgentService::schedule_host_restart`]).
    upgrade_pending: std::sync::atomic::AtomicBool,
    /// The design viewer: attached or not, and when one was started
    /// ([`design`]). Never locked together with `inner`.
    viewer: Mutex<design::ViewerSlot>,
    /// How the design viewer is started; unset, it never is.
    viewer_launcher: OnceLock<design::ViewerLauncher>,
    /// Where attachments are staged, and the clipboard they are pasted
    /// from ([`attachment`]); unset, nothing can be attached.
    attachments: OnceLock<attachment::Stage>,
    /// Where remote access keeps the bot's token; unset until the bridge
    /// is installed ([`remote`]).
    remote_tokens: OnceLock<Arc<dyn remote::TokenStore>>,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl AgentService {
    pub fn new(
        store: Store,
        hub: Arc<StateHub>,
        adapters: Adapters,
        processes: impl Into<Processes>,
    ) -> Arc<Self> {
        let mut agents: BTreeMap<String, Agent> = match store::load(&store.conn()) {
            Ok(agents) => agents.into_iter().map(|a| (a.id.clone(), a)).collect(),
            Err(err) => {
                tracing::warn!("cannot load agents: {err}");
                BTreeMap::new()
            }
        };
        // The messages the user sent from intake, to read back as such
        // (`intake_message`).
        if let Err(err) = intake_message::load_sent(&store.conn()) {
            tracing::warn!("cannot load intake's sent messages: {err}");
        }
        // Each project's intake conversation, and its agent. Either one
        // without the other is what is left of a crash (or of a deleted
        // project): dropped.
        let mut intakes: BTreeMap<i64, intake::Intake> = intake::load(&store.conn())
            .unwrap_or_else(|err| {
                tracing::warn!("cannot load project intakes: {err}");
                Vec::new()
            })
            .into_iter()
            .map(|i| (i.project, i))
            .collect();
        intakes.retain(|project, i| {
            let keep = agents
                .get(&i.agent)
                .is_some_and(|a| a.hosted && a.intake == Some(*project));
            if !keep {
                let _ = intake::delete(&store.conn(), *project);
            }
            keep
        });
        agents.retain(|id, a| {
            let keep = a
                .intake
                .is_none_or(|project| intakes.get(&project).is_some_and(|i| &i.agent == id));
            if !keep {
                let _ = store::delete(&store.conn(), id);
            }
            keep
        });
        archive::log_size(&store.conn());
        conversations::log_size(&store.conn());
        let ideas = idea::load_parked(&store.conn()).unwrap_or_else(|err| {
            tracing::warn!("cannot load parked ideas: {err}");
            BTreeMap::new()
        });
        let worktrees: BTreeMap<String, worktree::Worktree> = match worktree::load(&store.conn()) {
            Ok(rows) => rows.into_iter().map(|w| (w.agent.clone(), w)).collect(),
            Err(err) => {
                tracing::warn!("cannot load agent worktrees: {err}");
                BTreeMap::new()
            }
        };
        for w in worktrees
            .values()
            .filter(|w| !agents.contains_key(&w.agent))
        {
            tracing::warn!(
                "worktree {} (branch {}) belongs to no agent; `strata agent discard {}` removes it",
                w.path,
                w.branch,
                w.agent
            );
        }
        let mut requests = requests::store::load(&store.conn()).unwrap_or_else(|err| {
            tracing::warn!("cannot load agent requests: {err}");
            BTreeMap::new()
        });
        // Requests outlive their agent only if a crash came between the two
        // deletes.
        requests.retain(|id, r| {
            let keep = agents.get(&r.agent).is_some_and(|a| a.hosted);
            if !keep {
                let _ = requests::store::delete(&store.conn(), *id);
            }
            keep
        });
        // Design records last as long as their agent's worktree (a closed
        // session can be reopened); they outlive both only after a crash
        // between two deletes. None is shown for an agent not hosted.
        match design::owners(&store.conn()) {
            Ok(owners) => {
                for owner in owners
                    .iter()
                    .filter(|o| !agents.contains_key(*o) && !worktrees.contains_key(*o))
                {
                    let _ = design::delete(&store.conn(), owner);
                }
            }
            Err(err) => tracing::warn!("cannot list design owners: {err}"),
        }
        let mut designs: BTreeMap<String, design::Design> = design::load(&store.conn())
            .unwrap_or_else(|err| {
                tracing::warn!("cannot load agent designs: {err}");
                Vec::new()
            })
            .into_iter()
            .map(|d| (d.agent.clone(), d))
            .collect();
        designs.retain(|id, _| {
            let keep = agents.get(id).is_some_and(|a| a.hosted);
            if !keep {
                let _ = design::hide_agent(&store.conn(), id);
            }
            keep
        });
        let mut review_notes = review_notes::load(&store.conn()).unwrap_or_else(|err| {
            tracing::warn!("cannot load review notes: {err}");
            BTreeMap::new()
        });
        review_notes.retain(|id, _| {
            let keep = agents.get(id).is_some_and(|a| a.hosted);
            if !keep {
                let _ = review_notes::delete_agent(&store.conn(), id);
            }
            keep
        });
        let mut cards = session_proposal::load(&store.conn()).unwrap_or_else(|err| {
            tracing::warn!("cannot load session proposals: {err}");
            BTreeMap::new()
        });
        cards.retain(|id, _| {
            let keep = agents
                .get(id)
                .is_some_and(|a| a.hosted && a.intake.is_none());
            if !keep {
                let _ = session_proposal::delete(&store.conn(), id);
            }
            keep
        });
        // A viewer from before a restart may still be running: it is given
        // time to attach again before another is started.
        let waiting_since = (!designs.is_empty()).then(now_ms);
        let (transitions, _) = broadcast::channel(64);
        let service = Arc::new(Self {
            spend: spend::Spend::new(store.clone()),
            limits: limits::Limits::new(store.clone()),
            messages: Arc::default(),
            store,
            hub,
            adapters,
            processes: processes.into(),
            inner: Mutex::new(Inner {
                agents,
                worktrees,
                requests,
                designs,
                review_notes,
                cards,
                intakes,
                ideas,
                ..Inner::default()
            }),
            plan_page: tokio::sync::Mutex::new(()),
            transitions,
            // Hosted agents loaded from the database wait for the host to
            // attach and say which of them still run.
            host: Mutex::new(host::HostSlot::detached(now_ms())),
            git: OnceLock::new(),
            github: OnceLock::new(),
            approve: OnceLock::new(),
            claude: OnceLock::new(),
            terminals: OnceLock::new(),
            hashes: Arc::default(),
            worktree_lock: tokio::sync::Mutex::new(()),
            listing: Mutex::new(Default::default()),
            fetched: tokio::sync::Mutex::new(Default::default()),
            pr_ready: Mutex::new(HashMap::new()),
            host_build: OnceLock::new(),
            host_wake: tokio::sync::Notify::new(),
            upgrade_pending: std::sync::atomic::AtomicBool::new(false),
            viewer: Mutex::new(design::ViewerSlot::new(waiting_since)),
            viewer_launcher: OnceLock::new(),
            attachments: OnceLock::new(),
            remote_tokens: OnceLock::new(),
        });
        // The part exists from the start, so the shell can tell "no agents"
        // from "agents feature not running".
        service.publish(&mut service.lock());
        service.publish_spend(now_ms());
        service.publish_limits(now_ms());
        service
    }

    /// Runs `program` for git (worktrees) instead of `git` on `PATH`. Only
    /// the first call counts.
    pub fn use_git(&self, program: String) {
        let _ = self.git.set(program);
    }

    /// Stages attachments with `stage` ([`attachment`]). Only the first
    /// call counts.
    pub fn use_attachments(&self, stage: attachment::Stage) {
        stage.prune(std::time::SystemTime::now());
        let _ = self.attachments.set(stage);
    }

    pub fn attachments(&self) -> Result<&attachment::Stage, RpcError> {
        self.attachments.get().ok_or_else(|| {
            RpcError::internal("attachments are not available: no runtime directory")
        })
    }

    fn git(&self) -> String {
        self.git.get().cloned().unwrap_or_else(|| "git".into())
    }

    /// Reads GitHub as `github` says (the `gh` for the token, the API)
    /// instead of the defaults. Only the first call counts.
    pub fn use_github(&self, github: github::Github) {
        let _ = self.github.set(github);
    }

    fn github(&self) -> github::Github {
        self.github.get().cloned().unwrap_or_default()
    }

    /// Agent state changes, for the attention router. Lagging receivers
    /// lose the oldest changes; the `agents` part always has the truth.
    #[allow(dead_code)]
    pub fn subscribe(&self) -> broadcast::Receiver<Transition> {
        self.transitions.subscribe()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Follows the project list and sweeps for dead agents, for the
    /// daemon's lifetime.
    pub async fn run(self: Arc<Self>) {
        let (mut updates, snapshot) = self.hub.subscribe();
        self.set_projects(snapshot.parts.get("projects"));
        let mut sweep = tokio::time::interval(SWEEP_INTERVAL);
        let mut pruned_at = now_ms();
        // Sessions' conversations from before they were indexed.
        let s = self.clone();
        tokio::spawn(async move { s.backfill().await });
        loop {
            tokio::select! {
                update = updates.recv() => match update {
                    Ok(u) if u.part == "projects" => self.set_projects(Some(&u.value)),
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let snapshot = self.hub.snapshot();
                        self.set_projects(snapshot.parts.get("projects"));
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                _ = sweep.tick() => {
                    let now = now_ms();
                    self.sweep(now);
                    // Idle intake conversations are parked, off the loop:
                    // the orchestrator is asked for a title and brief.
                    let s = self.clone();
                    tokio::spawn(async move { s.auto_park(now).await });
                    if now - pruned_at >= 60 * 60 * 1000 {
                        self.spend.prune(now);
                        pruned_at = now;
                    }
                    // Nothing announces a new week: summing again on every
                    // sweep rolls the part over (an unchanged value is not
                    // re-sent).
                    self.publish_spend(now);
                    // A window that reset reads empty from then on.
                    self.publish_limits(now);
                    self.clone().resume_due(now);
                    self.schedule_host_restart();
                    self.ensure_viewer(now);
                }
                // Something changed while the host waits for a restart.
                _ = self.host_wake.notified() => self.schedule_host_restart(),
                // Transcripts to read: off the runtime, one batch at a time.
                _ = self.spend.wake.notified() => {
                    let s = self.clone();
                    let _ = tokio::task::spawn_blocking(move || s.count_queued_spend(now_ms())).await;
                }
            }
        }
    }

    /// Reads the transcripts queued by hook events.
    pub fn count_queued_spend(&self, now: i64) {
        if self.spend.run_queued(now) {
            self.publish_spend(now_ms());
        }
    }

    /// Publishes the `spend` part: this week's spend.
    fn publish_spend(&self, now: i64) {
        match self.spend.summary(now, None, false) {
            Ok(summary) => self
                .hub
                .set("spend", serde_json::to_value(summary).unwrap_or_default()),
            Err(err) => tracing::warn!("cannot sum agent spend: {err}"),
        }
    }

    /// Publishes the `limits` part: the account's usage limit windows.
    pub fn publish_limits(&self, now: i64) {
        self.hub.set("limits", self.limits.part(now));
    }

    /// `agent.spend`: spend since `since` (default this week), by project
    /// and agent.
    pub fn spend_summary(&self, since: Option<&str>) -> Result<spend::Summary, RpcError> {
        if let Some(day) = since {
            let b = day.as_bytes();
            let ok = b.len() == 10
                && b[4] == b'-'
                && b[7] == b'-'
                && b.iter()
                    .enumerate()
                    .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
            if !ok {
                return Err(RpcError::invalid_params(format!(
                    "since must be a date, YYYY-MM-DD: {day}"
                )));
            }
        }
        self.spend
            .summary(now_ms(), since, true)
            .map_err(|e| RpcError::internal(format!("cannot sum agent spend: {e}")))
    }

    /// Who an agent's spend belongs to, as it is now.
    fn spend_owner(&self, inner: &mut Inner, agent: &Agent) -> spend::Owner {
        let info = self.info(inner, agent);
        spend::Owner {
            agent: info.id,
            project: info.project_id,
            project_name: info.project_name,
            name: info.name,
        }
    }

    /// After a hook event that ends a turn (or the session), the agent's
    /// transcript has new responses to count.
    fn queue_transcript(&self, inner: &mut Inner, agent: &Agent, obs: &adapter::Observation) {
        let ends_turn = matches!(
            obs.activity,
            Activity::TurnDone | Activity::Failed | Activity::Interrupted | Activity::Ended
        );
        let Some(path) = obs
            .transcript
            .as_deref()
            .filter(|_| ends_turn)
            .and_then(spend::transcript_path)
        else {
            return;
        };
        let owner = self.spend_owner(inner, agent);
        self.spend.queue(spend::TranscriptJob {
            owner,
            path,
            last: obs.activity == Activity::Ended,
        });
    }

    fn set_projects(&self, value: Option<&Value>) {
        let (home, projects): (Vec<ProjectInfo>, Vec<ProjectInfo>) = value
            .and_then(|v| serde_json::from_value::<Vec<ProjectInfo>>(v.clone()).ok())
            .unwrap_or_default()
            .into_iter()
            .partition(|p| p.home);
        let mut inner = self.lock();
        inner.home = home.first().map(|p| p.id);
        let same = projects.len() == inner.projects.len()
            && projects
                .iter()
                .zip(&inner.projects)
                .all(|(a, b)| a.id == b.id && a.path == b.path && a.name == b.name);
        if same {
            return;
        }
        let before = std::mem::replace(&mut inner.projects, projects);
        for gone in before {
            if !inner.projects.iter().any(|p| p.id == gone.id) {
                self.drop_unsent_locked(&mut inner, gone.id);
            }
        }
        inner.links.clear();
        self.publish(&mut inner);
    }

    /// Handles one raw event from `adapter`'s CLI. `pid` is the agent's
    /// process, as the hook found it.
    pub fn ingest(
        &self,
        adapter: &str,
        payload: &Value,
        pid: Option<i64>,
        now: i64,
    ) -> Result<EventResult, RpcError> {
        let a = self.adapters.get(adapter).ok_or_else(|| {
            RpcError::invalid_params(format!(
                "unknown adapter {adapter} (known: {})",
                self.adapters.names().join(", ")
            ))
        })?;
        let Some(obs) = a
            .interpret(payload)
            .map_err(|e| RpcError::invalid_params(format!("{adapter}: {e}")))?
        else {
            return Ok(EventResult {
                agent: None,
                state: None,
            });
        };
        if obs.session.len() > MAX_SESSION_LEN
            || obs.cwd.as_ref().is_some_and(|c| c.len() > MAX_CWD_LEN)
        {
            return Err(RpcError::invalid_params(
                "session id or working directory too long",
            ));
        }
        let id = format!("{adapter}:{}", obs.session);
        // Where its conversation is, hosted or not (`messages`).
        if let Some(path) = obs.transcript.as_deref().and_then(spend::transcript_path) {
            self.messages.note_path(&id, path);
        }
        let mut inner = self.lock();
        // A session strata runs itself still has Claude Code's hooks (the
        // user's settings install them), but its state comes from the host:
        // counting the hooks too would see every turn twice. Its end
        // included: the host stopping a session is not the agent going away.
        if let Some(agent) = inner.agents.get(&id).filter(|a| a.hosted) {
            return Ok(EventResult {
                agent: Some(id),
                state: Some(agent.state),
            });
        }
        if inner.agents.len() >= MAX_AGENTS
            && obs.activity != Activity::Ended
            && !inner.agents.contains_key(&id)
        {
            return Err(RpcError::invalid_params(format!(
                "too many agents (at most {MAX_AGENTS})"
            )));
        }

        if obs.activity == Activity::Ended {
            // A session just handed off to a terminal: the end is the host
            // closing its own process (its hooks run as it exits), not the
            // terminal's, which has not said anything yet.
            if inner
                .agents
                .get(&id)
                .and_then(|a| a.handed_off_at.map(|at| a.seen_at <= at))
                .unwrap_or(false)
            {
                return Ok(EventResult {
                    agent: Some(id.clone()),
                    state: inner.agents.get(&id).map(|a| a.state),
                });
            }
            // The session's last responses are still to be counted.
            let agent = inner.agents.get(&id).cloned().unwrap_or_else(|| {
                let mut agent = Agent::new(adapter, &obs.session, now);
                agent.cwd = obs.cwd.clone();
                agent
            });
            self.queue_transcript(&mut inner, &agent, &obs);
            self.forget_locked(&mut inner, &id);
            return Ok(EventResult {
                agent: Some(id),
                state: None,
            });
        }

        let is_new = !inner.agents.contains_key(&id);
        let agent = inner
            .agents
            .entry(id.clone())
            .or_insert_with(|| Agent::new(adapter, &obs.session, now));
        let mut dirty = is_new;
        if obs.cwd.is_some() && obs.cwd != agent.cwd {
            agent.cwd = obs.cwd.clone();
            dirty = true;
        }
        if let Some(pid) = pid.filter(|p| *p > 1) {
            if agent.process.map(|(p, _)| p) != Some(pid) {
                if let Some(start) = self.processes.start(pid) {
                    agent.process = Some((pid, start));
                    dirty = true;
                }
            }
        }
        let from = agent.apply(&obs.activity, obs.detail.clone(), obs.subagent, now);
        // A turn a usage limit ended (Claude Code's `StopFailure` says
        // `rate_limit`): the window in force, if a hosted turn reported it.
        if obs.activity == Activity::Failed && obs.detail.as_deref().is_some_and(sdk::says_limited)
        {
            let limit = self.limits.binding(now).unwrap_or(machine::Limit {
                kind: None,
                resets_at: None,
            });
            agent.detail = Some(limits::describe(&limit));
            agent.limit = Some(limit);
            dirty = true;
        }
        let agent = agent.clone();
        if dirty || from.is_some() {
            if let Err(err) = store::save(&self.store.conn(), &agent) {
                tracing::warn!("cannot save agent {id}: {err}");
            }
        }
        if is_new || from.is_some() {
            let info = self.info(&mut inner, &agent);
            let _ = self.transitions.send(Transition {
                agent: info,
                from: if is_new { None } else { from },
                to: Some(agent.state),
            });
        }
        self.queue_transcript(&mut inner, &agent, &obs);
        self.publish(&mut inner);
        Ok(EventResult {
            agent: Some(id),
            state: Some(agent.state),
        })
    }

    pub fn list(&self) -> Vec<AgentInfo> {
        let mut inner = self.lock();
        self.infos(&mut inner)
    }

    /// The sessions working at `now` ([`working`]), oldest first, and
    /// whether the agent host is attached: until it is, after a restart of
    /// strata-core, hosted sessions' background tasks are not known yet.
    pub fn working(&self, now: i64) -> (Vec<working::Working>, bool) {
        let mut inner = self.lock();
        let mut found: Vec<(Agent, Option<String>)> = inner
            .agents
            .values()
            .filter_map(|a| {
                working::working(a, inner.live.get(&a.id), now).map(|why| (a.clone(), why))
            })
            .collect();
        found.sort_by(|(a, _), (b, _)| (a.started_at, &a.id).cmp(&(b.started_at, &b.id)));
        let list = found
            .into_iter()
            .map(|(agent, reason)| working::Working {
                title: self.info(&mut inner, &agent).title,
                id: agent.id,
                reason,
                state_since: agent.since,
                running: agent.state == AgentState::Running,
            })
            .collect();
        (list, inner.upgrade.attached)
    }

    /// Asks the UI to open a project's agent window (`agent.window.open`):
    /// the project of `agent` (on that session), or `project`. Only
    /// announces it, as the `agent.window.open` event; the shell does the
    /// rest. Returns the project and agent it named.
    pub fn open_window(
        &self,
        agent: Option<&str>,
        project: Option<i64>,
    ) -> Result<Value, RpcError> {
        self.open_window_with(agent, project, &[])
    }

    /// Stages the image at `path` (a screenshot, #236) and opens an agent
    /// window with it in the reply box: `agent`'s, on its session, or
    /// `project`'s (exactly one of them, as `agent.window.open` takes). The
    /// `agent.window.open` event then carries it as `attachments`. Blocking
    /// (it reads the file). Refused, with the reason, for anything but an
    /// image within the caps ([`attachment`]), and for an agent whose reply
    /// box is not strata's (one in a terminal) or that has no tab of its
    /// own (a project's intake conversation).
    pub fn attach_to_window(
        &self,
        agent: Option<&str>,
        project: Option<i64>,
        path: &str,
    ) -> Result<Value, RpcError> {
        self.attach_with(agent, project, path, false)
    }

    /// [`Self::attach_to_window`] for a screen recording (#434): staged as
    /// whatever it is, a video as a `file` (its path and size), which the
    /// agent reads: it cannot watch one.
    pub fn attach_file_to_window(
        &self,
        agent: Option<&str>,
        project: Option<i64>,
        path: &str,
    ) -> Result<Value, RpcError> {
        self.attach_with(agent, project, path, true)
    }

    fn attach_with(
        &self,
        agent: Option<&str>,
        project: Option<i64>,
        path: &str,
        any_kind: bool,
    ) -> Result<Value, RpcError> {
        let what = if any_kind { "a file" } else { "an image" };
        if let Some(id) = agent {
            let mut inner = self.lock();
            let Some(a) = inner.agents.get(id).cloned() else {
                return Err(RpcError::not_found(format!("no agent {id}")));
            };
            let info = self.info(&mut inner, &a);
            if !info.hosted || info.intake {
                return Err(RpcError::invalid_params(format!(
                    "{} cannot take {what} in strata",
                    info.title
                )));
            }
        }
        let stage = self.attachments()?;
        let staged = stage.add(path)?;
        if !any_kind && staged.kind != attachment::Kind::Image {
            let _ = stage.remove(&staged.id);
            return Err(RpcError::invalid_params(format!(
                "{} is not an image",
                staged.name
            )));
        }
        let opened = self.open_window_with(agent, project, std::slice::from_ref(&staged));
        if opened.is_err() {
            let _ = stage.remove(&staged.id);
        }
        opened
    }

    fn open_window_with(
        &self,
        agent: Option<&str>,
        project: Option<i64>,
        attachments: &[attachment::Staged],
    ) -> Result<Value, RpcError> {
        let mut inner = self.lock();
        let (project, agent) = match (agent, project) {
            (Some(id), None) => {
                let Some(a) = inner.agents.get(id).cloned() else {
                    return Err(RpcError::not_found(format!("no agent {id}")));
                };
                let info = self.info(&mut inner, &a);
                let Some(project) = info.project_id else {
                    return Err(RpcError::invalid_params(format!(
                        "agent {id} is in no project"
                    )));
                };
                (project, Some(id.to_owned()))
            }
            (None, Some(project)) => {
                if inner.home == Some(project) {
                    return Err(RpcError::invalid_params("Home has no agents"));
                }
                if !inner.projects.iter().any(|p| p.id == project) {
                    return Err(RpcError::not_found(format!("no project {project}")));
                }
                (project, None)
            }
            _ => {
                return Err(RpcError::invalid_params(
                    "give exactly one of agent and project",
                ))
            }
        };
        drop(inner);
        let mut params = serde_json::json!({"project": project, "agent": agent});
        if !attachments.is_empty() {
            params["attachments"] = serde_json::json!(attachments);
        }
        self.hub.emit("agent.window.open", params.clone());
        Ok(params)
    }

    /// Drops an agent without stopping it or marking it closed by the user,
    /// as the daemon's own paths (a session's end, a failed spawn) do. The
    /// user's `agent.forget` is [`AgentService::forget_agent`].
    #[cfg(test)]
    pub fn forget(&self, id: &str) -> Result<(), RpcError> {
        let mut inner = self.lock();
        if !self.forget_locked(&mut inner, id) {
            return Err(RpcError::not_found(format!("no agent {id}")));
        }
        Ok(())
    }

    fn forget_locked(&self, inner: &mut Inner, id: &str) -> bool {
        self.drop_intake_locked(inner, id);
        let Some(agent) = inner.agents.remove(id) else {
            return false;
        };
        if let Some(project) = agent.intake {
            self.keep_unsent_locked(inner, project, id);
        }
        self.drop_snapshot_session_locked(inner, id);
        self.messages.end(id);
        inner.commands.remove(id);
        inner.titling.remove(id);
        inner.title_pending.remove(id);
        inner.suggestions.remove(id);
        inner.turn_limits.remove(id);
        inner.resume_attempts.remove(id);
        inner.live.remove(id);
        inner.models.remove(id);
        if let Err(err) = store::delete(&self.store.conn(), id) {
            tracing::warn!("cannot forget agent {id}: {err}");
        }
        if let Some(w) = inner.worktrees.get_mut(id) {
            // Kept for `agent.reopen` (`reopen`). Only a close by the user
            // (`forget_agent`) makes it reopenable: forgotten any other way
            // (handed off to a terminal, a failed spawn), it is not.
            w.closed_at = Some(now_ms());
            w.closed_with = worktree::Closed {
                model: agent.model.clone(),
                permission_mode: agent.permission_mode.clone(),
                reopenable: Some(false),
            };
            if let Err(err) = worktree::save(&self.store.conn(), w) {
                tracing::warn!("cannot save the worktree {}: {err}", w.path);
            }
            tracing::info!("forgot {id}; its worktree {} stays", w.path);
        }
        self.drop_requests_locked(inner, id);
        // Hidden, not deleted: a closed session can be reopened with its
        // worktree. Dropping the worktree deletes them.
        self.close_design_locked(inner, id);
        self.drop_review_notes_locked(inner, id);
        self.drop_card_locked(inner, id);
        let info = self.info(inner, &agent);
        let _ = self.transitions.send(Transition {
            agent: info,
            from: Some(agent.state),
            to: None,
        });
        self.publish(inner);
        true
    }

    /// Forgets agents whose process is gone or that have been silent too
    /// long, and the failures that have been shown long enough.
    pub fn sweep(&self, now: i64) {
        let host_lost = self.host_lost(now);
        let mut inner = self.lock();
        let mut forget = Vec::new();
        let mut failed = Vec::new();
        // Hosted agents whose turn, and with it what they asked, was lost.
        let mut lost = Vec::new();
        for agent in inner.agents.values_mut() {
            // A hosted agent lives as long as strata keeps it, however
            // quiet; it has no process of its own to watch. It only fails
            // when the host that ran its turn is gone for good.
            if agent.hosted {
                if host_lost && agent.state.is_busy() {
                    let from = agent.state;
                    agent.apply(
                        &Activity::Failed,
                        Some("the agent host stopped in the middle of a turn".into()),
                        false,
                        now,
                    );
                    lost.push(agent.id.clone());
                    failed.push((agent.clone(), from));
                }
                continue;
            }
            if let Some(ended) = agent.ended_at {
                if now - ended >= ENDED_RETENTION_MS {
                    forget.push(agent.id.clone());
                }
                continue;
            }
            match agent.process {
                Some((pid, start)) => {
                    if self.processes.start(pid) == Some(start) {
                        continue;
                    }
                    let from = agent.state;
                    if agent.process_gone(now) {
                        failed.push((agent.clone(), from));
                    } else {
                        forget.push(agent.id.clone());
                    }
                }
                None if now - agent.seen_at >= SILENT_EXPIRY_MS => forget.push(agent.id.clone()),
                None => {}
            }
        }
        for (agent, from) in failed {
            tracing::info!("agent {} exited mid-turn", agent.id);
            if let Err(err) = store::save(&self.store.conn(), &agent) {
                tracing::warn!("cannot save agent {}: {err}", agent.id);
            }
            let info = self.info(&mut inner, &agent);
            let _ = self.transitions.send(Transition {
                agent: info,
                from: Some(from),
                to: Some(agent.state),
            });
        }
        for id in lost {
            self.drop_requests_locked(&mut inner, &id);
            self.end_live_locked(&mut inner, &id, now);
        }
        for id in forget {
            tracing::debug!("forgetting agent {id}");
            self.forget_locked(&mut inner, &id);
        }
        self.publish(&mut inner);
    }

    fn info(&self, inner: &mut Inner, agent: &Agent) -> AgentInfo {
        let link = agent.cwd.as_ref().map(|cwd| {
            if let Some(link) = inner.links.get(cwd) {
                return link.clone();
            }
            // Directories of agents long gone pile up otherwise.
            if inner.links.len() >= 4 * MAX_AGENTS {
                inner.links.clear();
            }
            let link = Link {
                project: link::project_for(Path::new(cwd), &inner.projects),
                name: link::display_name(Path::new(cwd)),
            };
            inner.links.insert(cwd.clone(), link.clone());
            link
        });
        // An intake agent belongs to the project it takes in work for,
        // wherever its main checkout is.
        // A worktree removed by hand no longer says which repository it
        // came from; its record still does. Without a project the agent
        // has no tab to be closed from, and would stay in the overlay.
        let project_id = agent
            .intake
            .or(link.as_ref().and_then(|l| l.project))
            .or_else(|| {
                let tree = inner.worktrees.get(&agent.id)?;
                link::project_for(Path::new(&tree.repo), &inner.projects)
            });
        let project_name = project_id.and_then(|id| {
            inner
                .projects
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.name.clone())
        });
        let name = link
            .map(|l| l.name)
            .unwrap_or_else(|| agent.adapter.clone());
        let tree = inner.worktrees.get(&agent.id);
        AgentInfo {
            id: agent.id.clone(),
            project: project_id.map(|id| id.to_string()),
            name: name.clone(),
            state: agent.state,
            detail: agent.detail.clone(),
            updated_at: agent.updated_at,
            project_id,
            project_name,
            adapter: agent.adapter.clone(),
            adapter_label: self
                .adapters
                .get(&agent.adapter)
                .map(|a| a.label().to_owned())
                .unwrap_or_else(|| agent.adapter.clone()),
            session: agent.session.clone(),
            cwd: agent.cwd.clone(),
            pid: agent.process.map(|(p, _)| p),
            since: agent.since,
            started_at: agent.started_at,
            ended: agent.ended_at.is_some(),
            hosted: agent.hosted,
            handed_off_at: agent.handed_off_at,
            worktree: tree.map(|w| w.path.clone()),
            branch: tree.map(|w| w.branch.clone()),
            reviewed_at: tree.and_then(|w| w.reviewed_at),
            awaiting_review: tree.is_some_and(|w| {
                agent.state == AgentState::Done && w.reviewed_at.is_none_or(|at| at < agent.since)
            }),
            pull_request: tree.and_then(|w| w.pull_request.clone()),
            title: agent.title.clone().unwrap_or_else(|| name.clone()),
            suggestion: inner
                .suggestions
                .get(&agent.id)
                .filter(|(_, since)| agent.state == AgentState::Done && *since == agent.since)
                .map(|(text, _)| text.clone()),
            live: agent
                .hosted
                .then(|| inner.live.get(&agent.id).cloned().unwrap_or_default()),
            model: if agent.loaded {
                inner.models.get(&agent.id).cloned()
            } else {
                None
            }
            .or_else(|| agent.model.clone())
            .filter(|_| agent.hosted),
            permission_mode: agent.permission_mode.clone().filter(|_| agent.hosted),
            start_mode: agent.start_mode.clone().filter(|_| agent.hosted),
            approved_mode: agent.approved_mode.clone().filter(|_| agent.hosted),
            intake: agent.intake.is_some(),
            limit: agent.limit.as_ref().map(|l| LimitInfo {
                kind: l.kind.clone(),
                resets_at: l.resets_at,
            }),
            resume_at: agent.resume_at,
            proposal: Self::card_of(inner, &agent.id),
            remote: agent.remote && agent.hosted,
            relay: agent.relay && agent.remote && agent.hosted,
        }
    }

    /// Oldest first, so entries keep their place in the overlay as their
    /// states change.
    fn infos(&self, inner: &mut Inner) -> Vec<AgentInfo> {
        let mut agents: Vec<Agent> = inner.agents.values().cloned().collect();
        agents.sort_by(|a, b| (a.started_at, &a.id).cmp(&(b.started_at, &b.id)));
        agents.iter().map(|a| self.info(inner, a)).collect()
    }

    fn publish(&self, inner: &mut Inner) {
        let infos = self.infos(inner);
        self.hub
            .set("agents", serde_json::to_value(infos).unwrap_or_default());
        // Unchanged values are not re-sent, so this costs a comparison when
        // only agents changed.
        // Before the requests: a client that sees a request go (the phone
        // bridge) finds how it ended in `agentRemote.closed` already.
        self.hub.set(
            "agentRemote",
            serde_json::to_value(&inner.remote).unwrap_or_default(),
        );
        let requests = self.request_infos(inner);
        self.hub.set(
            "agentRequests",
            serde_json::to_value(requests).unwrap_or_default(),
        );
        self.publish_designs(inner);
        self.publish_review_notes(inner);
        self.publish_intakes(inner);
        let host = self.host_info(inner);
        self.hub
            .set("agentHost", serde_json::to_value(host).unwrap_or_default());
        // Whatever changed may have left the host idle.
        if inner.upgrade.due() {
            self.host_wake.notify_one();
        }
    }
}

#[cfg(test)]
mod tests;
