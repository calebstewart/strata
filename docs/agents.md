# Agents

strata tracks coding agents (Claude Code for now) through the hooks their CLIs run, never by reading terminal output. Each agent's state shows in the status line (mauve pulse while one needs you) and in the overlay. Agents in terminals are read-only: strata does not answer their permission prompts. Phase 3 adds agents strata runs itself, through the agent host; see [Hosted agents](#hosted-agents).

```
spawn → idle ⇄ running ⇄ needs_permission
                       ⇄ waiting_input
               running → done → (next prompt) running
        any → failed
```

| State | Meaning | Pulses |
|---|---|---|
| `idle` | Session open, nothing asked of it yet, or the user interrupted the last turn. | no |
| `running` | Working on a turn. | no |
| `needs_permission` | A permission dialog is waiting. | **yes** |
| `waiting_input` | A question for the user is waiting (`AskUserQuestion`, an MCP elicitation). | **yes** |
| `done` | Finished its turn; the output is there to read. | no |
| `failed` | The turn ended in an API error, or the process died mid-turn. | no |

## How it fits together

```
Claude Code ──hook──▶ strata agent hook ──agent.event──▶ strata-core
                                                          ├─ ClaudeCode adapter: hook JSON → Activity
                                                          ├─ state machine (per session)
                                                          ├─ sqlite (agents table)
                                                          ├─ `agents` state part ──▶ status line, overlay
                                                          └─ Transition channel ──▶ attention router (#5)
```

- **`AgentAdapter`** (`crates/strata-core/src/agents/adapter.rs`) maps one CLI's raw events to an adapter-neutral `Observation`: session id, working directory, an `Activity` (`Started`, `Working{tool}`, `NeedsPermission{tool}`, `WaitingInput{tool}`, `TurnDone`, `Interrupted`, `Failed`, `Ended`, `Touch`), a one-line detail, and whether a subagent sent it. Adapters are pure functions of the payload, tested with recorded fixtures (`agents/fixtures/`). A new CLI is one more adapter, registered in `Adapters::builtin`, whose hooks run `strata agent hook --adapter <name>`.
- **The state machine** (`agents/machine.rs`) is shared by all adapters. It is *level-triggered*: each activity says what the agent is doing now, so a missed event (daemon restart, hook timeout) heals with the next one. The exception is a dialog: a `needs_permission` or `waiting_input` agent only leaves that state on something that resolves *that* dialog (the same tool call finishing, a new prompt, an interrupt, the end of the turn), because tool calls run in parallel and an unrelated one finishing says nothing about the dialog still on screen. Calls are matched by tool-call id, or by tool name and input where Claude Code gives no id (`PermissionRequest`).
- **Subagents** (events carrying `agent_id`) can raise and resolve dialogs, but do not otherwise change the session's state: a background helper still working does not make a finished session `running` again.

### Projects

An agent belongs to the project whose path contains its working directory (the deepest one if projects nest), or to the project whose repository its git worktree was created from: a linked worktree's `.git` file points into `<repo>/.git/worktrees/<name>`, whose `commondir` leads back to the main repository. So an agent in `~/src/strata-wt/feature` belongs to the `~/src/strata` project, wherever the worktree lives. Links are recomputed when the project list changes, so an agent started before its project was opened is linked as soon as it is. Its `name` is the repository or worktree directory's name.

### Lifetime

An agent appears with its first event and is forgotten when:

- its session ends (`SessionEnd`, including `/clear` and `/resume`, which start a new session id);
- its process is gone. The hook reports the agent's pid (its parent process, skipping a shell), and the daemon checks it every 10 seconds against `/proc/<pid>/stat` (pid and start time, so a reused pid does not count). An agent that was idle or done is forgotten at once; one that died mid-turn turns `failed` (`ended: true`) and is kept for 10 minutes so the crash is seen;
- it has no known process and has been silent for 12 hours;
- someone runs `strata agent forget <id>`.

Agents are stored in sqlite (`agents` table, migration `0004_agents.sql`) when they appear and when their state or directory changes, so restarting strata-core keeps the sessions that are still running (dead ones are swept at start).

## Claude Code

### Installing the hooks

With home-manager's `programs.claude-code`:

```nix
programs.claude-code.enable = true;            # package may be null
programs.strata.agents.claudeCode.enable = true; # the default when claude-code is enabled
```

strata adds one hook per event to `programs.claude-code.settings.hooks`. Lists from several modules are concatenated, so hooks you define there yourself stay. `programs.strata.agents.claudeCode.events` chooses the events, and the read-only `programs.strata.agents.claudeCode.hooks` holds the generated value for writing a settings file some other way.

Enabling `programs.claude-code` hands `~/.claude/settings.json` to home-manager. By default it becomes a read-only link into the Nix store: home-manager refuses to replace an existing file (move it aside first, or put its contents in `programs.claude-code.settings`), and settings Claude Code writes there itself (`/config`, `/model`, plugin toggles) no longer stick. With `programs.claude-code.mutableSettings = true` the declared settings are merged into a writable file instead, but each declared value replaces the file's, so hooks added to the file by hand for the same events are overwritten, and hooks later removed from the declaration stay in the file.

Every default event is in the current hooks reference and known to Claude Code 2.1.337. A Claude Code that does not know an event drops that entry with an `Unknown hook event "…" was ignored` warning and keeps the rest of the settings; trim `events` if you see that warning.

strata never writes `~/.claude/settings.json` itself. Without the home-manager module, add this to it (or to a project's `.claude/settings.json`), merging with any `hooks` already there:

```json
{
  "hooks": {
    "SessionStart":       [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "UserPromptSubmit":   [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PreToolUse":         [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PermissionRequest":  [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PermissionDenied":   [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PostToolUse":        [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PostToolUseFailure": [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "Notification":       [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "Stop":               [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "StopFailure":        [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "Interrupt":          [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PreCompact":         [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "PostCompact":        [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "CwdChanged":         [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}],
    "SessionEnd":         [{"hooks": [{"type": "command", "command": "strata agent hook --adapter claude-code", "timeout": 5}]}]
  }
}
```

### The hook never disturbs Claude Code

Claude Code acts on a hook's exit code and stdout: exit 2 blocks the tool call (`PreToolUse`), the prompt (`UserPromptSubmit`), or the stop (`Stop`, which then continues the conversation); other non-zero codes show a "hook failed" notice; stdout is parsed as a decision (`PreToolUse`, `PermissionRequest`), added to Claude's context (`SessionStart`, `UserPromptSubmit`) or used as compaction instructions (`PreCompact`). So `strata agent hook`:

- always exits 0 and never writes to stdout or stderr, whatever happens: bad input, no daemon, a daemon that does not answer;
- never returns a permission decision (exit 0 with no output on `PermissionRequest` lets Claude Code show its own dialog);
- reads all of stdin, sends it with a 500 ms socket timeout, and gives up after 1 s in total (a thread with a deadline, since connecting to a stuck socket has no timeout). The `timeout: 5` in the settings is only a backstop; `SessionEnd` hooks share a 1.5 s budget, which this fits;
- cuts strings over 2 KiB (a `PostToolUse` carries the tool's whole output, and the socket refuses lines over 1 MiB), and drops nested values if the event is still over 256 KiB;
- runs synchronously rather than with `async: true`, so events reach the daemon in order. Talking to the local socket takes a few milliseconds.

`STRATA_HOOK_DEBUG=1` prints why an event was dropped, on stderr.

### Event mapping

Every hook input has `session_id`, `transcript_path`, `cwd`, `permission_mode` and `hook_event_name`; the agent id is `claude-code:<session_id>`.

| Hook event | Input used | State | Detail |
|---|---|---|---|
| `SessionStart` | `source` | `idle` (unless mid-turn); `source: compact` changes nothing | |
| `UserPromptSubmit` | `prompt` | `running`, resolves any dialog | first line of the prompt |
| `PreToolUse` | `tool_name`, `tool_input`, `tool_use_id` | `running`; `AskUserQuestion` → `waiting_input` | `Bash: cargo test`, `Edit: main.rs`, the question |
| `PermissionRequest` | `tool_name`, `tool_input` | `needs_permission` (`AskUserQuestion` → `waiting_input`) | the tool call |
| `PostToolUse`, `PostToolUseFailure`, `PermissionDenied` | `tool_name`, `tool_input`, `tool_use_id` | `running`; resolves the dialog for that call only | |
| `Notification` `permission_prompt` | `message` | `needs_permission` (keeps the more precise `PermissionRequest` detail; fires ~6 s after the dialog appears) | message |
| `Notification` `elicitation_dialog`, `elicitation_url_dialog`, `agent_needs_input` | `message` | `waiting_input` | message |
| `Notification` `elicitation_complete`, `elicitation_response` | | `running` | |
| `Notification` `idle_prompt`, `agent_completed` | | no change | |
| `Notification` (other types: auth, quota, plugin) | | ignored | |
| `Elicitation` / `ElicitationResult` (not installed by default; the notifications cover them) | | `waiting_input` / `running` | |
| `Stop` | `last_assistant_message` | `done` | first line of the reply |
| `StopFailure` | `error`, `error_details` | `failed` | `rate_limit: 429 Too Many Requests` |
| `Interrupt` | | `idle`, resolves any dialog (also how a denied permission ends) | |
| `PreCompact` | | `running` | "Compacting the conversation" |
| `PostCompact` | `trigger` | `manual` (a `/compact` between turns): `idle`; `auto`: no change | |
| `CwdChanged` | `new_cwd` | no change; the agent's directory (and so project) moves | |
| `SessionEnd` | | agent forgotten | |
| `SubagentStart`, `SubagentStop` (not installed by default) | | no change | |
| anything else | | ignored, creates no agent | |

Tool and permission events from a subagent (`agent_id` set) can raise or resolve a dialog but do not otherwise change the state. `Stop` and `UserPromptSubmit` always concern the main thread.

Missed events only make the state coarser: without `PermissionRequest` the dialog is seen ~6 s late through the notification; without `Interrupt` (older Claude Code) an interrupted dialog stays until the next prompt.

## RPC and state

See [protocol.md](protocol.md#agentevent): `agent.event`, `agent.list`, `agent.forget`, `agent.spend`, the hosted-agent methods (`agent.spawn`, `agent.prompt`, `agent.interrupt`, `agent.stop`, `agent.rename`, [titles](#titles), `agent.model`, `agent.mode`, [model and permission mode](#model-and-permission-mode)), diff review (`agent.diff`, `agent.merge`, `agent.rebase`, `agent.dismiss`, [below](#diff-review)), their requests and rules (`agent.request.*`, `agent.rule.*`, the `agentRequests` part), each agent's conversation (`agent.messages.*`, [below](#message-stream)), hosted agents' slash commands (`agent.commands`, [the agent window](#agent-window)), the [agent host](protocol.md#agent-host)'s `agent.host.*`, and the `agents` and `spend` parts.

## Integration point: the attention router (#5)

The router (`attention/agents.rs`) follows the agent service. `AgentService::subscribe()` returns a `tokio::sync::broadcast::Receiver<agents::Transition>`:

```rust
pub struct Transition {
    pub agent: AgentInfo,          // as in the `agents` part
    pub from: Option<AgentState>,  // None: a new agent
    pub to: Option<AgentState>,    // None: the agent was forgotten
}
```

Only state changes are sent, not every tool call. The router subscribes in `main.rs` where the service is created (the spot is marked with a comment) and treats `to.is_some_and(AgentState::needs_attention)` as "agent needs you" (toast, then the mauve pulse until answered) and a later transition out of it as answered. `agent.project`/`agent.projectId` is what per-project focus mode compares against. This is for agents watched through hooks; hosted agents are handled from their requests instead, see [Toasts](#toasts).

## Hosted agents

Phase 3 adds agents that strata runs itself (see [design.md](design.md#phase-3-strata-hosted-agents)). strata-core starts a Claude Code session with a prompt, follows it through the same state machine, and prompts, interrupts or stops it. Each one works in its own git worktree ([Worktrees](#worktrees)). You work with them in the [agent window](#agent-window), the [inbox](#inbox) and [toasts](#toasts); they ask for [permission](#permission-requests), their [messages](#message-stream) are kept, and their [spend](#spend) is counted. Reviewing an agent's diff (merge, rebase, discard, dismiss) is described with diff review, not here.

```
strata-core ──agent.host.spawn / prompt / interrupt / stop──▶ strata-sidecar ──Agent SDK──▶ claude (one per session)
            ◀──agent.host.attach / message / closed / commands──
```

- **The agent host** is `strata-sidecar` (`sidecar/`), one Python process that runs every hosted session through the Agent SDK's `ClaudeSDKClient`. It connects to strata-core's socket like any client and attaches with `agent.host.attach`; strata-core then sends it requests over the same connection. The home-manager module runs it as `strata-sidecar.service` under `strata.target` (`programs.strata.agents.host`). A switch does not restart it, since that would stop every hosted agent mid-turn.
- **Why Python:** nixpkgs packages the Python Agent SDK (`python3Packages.claude-agent-sdk`, built from source and cached), so the sidecar is a plain `buildPythonApplication`. The TypeScript SDK would need an npm lock file and hash kept here, and ships Claude Code as a per-platform optional dependency.
- **Authentication:** the Claude Code CLI the SDK runs uses the login already on the machine (as editor integrations such as claude-code.nvim do), or an API key if the user manager's environment has one. strata adds no login or key handling. `programs.strata.agents.host.claude` names the `claude` to run (by default `programs.claude-code.package`'s, else the SDK finds one on `PATH`).
- **Settings:** a hosted session loads the user's, project's and local Claude Code settings, as in a terminal: `CLAUDE.md`, permission rules and hooks.
- **Permissions:** what a hosted agent's settings do not already allow, and every question it asks, waits in strata until someone answers it; see [Permission requests](#permission-requests).
- **The same id, the same machine.** A hosted agent's id is `claude-code:<session>`, as its hooks would make it, and its `hosted` field is `true`. strata chooses the session id (a UUID) when it spawns the agent. The sidecar forwards every SDK message (`agent.host.message`), and strata-core maps them onto the activities above (`agents/sdk.rs`):

| SDK message | State | Detail |
|---|---|---|
| (strata sends a prompt) | `running`, resolves any dialog | first line of the prompt |
| `system` `init` | `idle` unless mid-turn | |
| `assistant` with a `tool_use` | `running` (`AskUserQuestion`: `waiting_input`) | the last call: `Bash: cargo test` |
| `assistant`, text or thinking only | `running` | unchanged |
| `user` with a `tool_result` | `running`; resolves the dialog for that call only | |
| `result`, `terminal_reason` `aborted_*` | `idle` (interrupted) | |
| `result`, not `is_error` | `done` | first line of `result` |
| `result`, `is_error` | `failed` | the first of `errors`, `API error <status>`, or the subtype |
| `parent_tool_use_id` set | as for hook subagents: may raise or resolve a dialog only | |
| anything else (`stream_event`, `rate_limit_event`, other `system` subtypes) | ignored | |

- **No double counting.** Claude Code's hooks still run inside hosted sessions (the user's settings install them); strata-core ignores every hook event for a hosted agent's session, its `SessionEnd` included.
- **Lifetime.** A hosted agent stays until it is forgotten (`agent.forget`, which also stops its session). Forgetting it keeps its worktree; discarding it (`agent.discard`) removes both. Stopping (`agent.stop`) closes its Claude Code process but keeps the agent and its conversation: the next prompt resumes the session from its transcript. It has no `pid` and is never swept as silent.

### Worktrees

Every hosted agent works in a git worktree of its own, never in your checkout (`agents/worktree.rs`). `agent.spawn` takes any directory inside a repository and creates `<repo>-wt/<name>` beside the repository's main worktree, on a new branch `<name>` made from the commit that directory's checkout is on (so spawning from `~/src/strata` makes `~/src/strata-wt/fix-the-login-bug`). The agent's directory is the worktree, which is also how it links to its project (see [Projects](#projects)).

Start one from the palette ("New agent in <project>", the active project first: type the prompt, Tab edits the branch name, which is made from the prompt, Enter starts it) or with `strata agent spawn [--project <name|id|path>] [--name <name>] <prompt>` (the repository of the current directory without `--project`). Both then open the session in the project's agent window (`agent.window.open`). Errors (not a repository, a name taken, no host attached) are shown in the palette and printed by the CLI; the palette stays open so the prompt can be fixed. A session that ends as it starts (Claude Code exits, or the sidecar fails) fails the spawn with its error ("the session ended as it started: ..."), and the worktree and branch just made are removed; in the agent window the error shows under the reply box and the prompt stays there. A close the host reports while the agent is still being spawned is held for the spawn, not refused.

- **Names** come from the request (`name`) or from the prompt's first words, made of letters, digits, `.`, `_` and `-` so they are safe as directory and branch names. They are unique in their repository: a name whose branch, worktree or directory exists gets `-2`, `-3`...; a name asked for that is taken is refused.
- **Worktrees outlive their agents.** A failed or finished agent keeps its worktree, and so does a forgotten one. Worktrees are recorded apart from the agents (`agent_worktrees`, migration `0009_agent_worktrees.sql`), with the agent, repository, branch and the commit they were made from.
- **Discarding** (`agent.discard`, `strata agent discard <id>`) stops the agent, removes its worktree whatever is in it, deletes its branch and forgets the agent. It is the only thing that removes a worktree. Merging, rebasing or dismissing a review leaves both (see [Diff review](#diff-review)).
- **Worktrees whose agent was forgotten** are reported, never deleted on their own: `agent.worktrees` and `strata agent worktrees` mark them `orphaned`, and the daemon logs each one when it starts. `strata agent discard <id>` removes one.
- **git** is `git` on `PATH`, or the `git` field of strata-core's config, which the home-manager module sets to `programs.git.package`.

### Permission requests

When a hosted agent wants a tool its Claude Code settings do not already allow, or asks the user something (`AskUserQuestion`), the Agent SDK calls the sidecar's permission callback. The sidecar reports it to strata-core (`agent.host.request`) and the agent blocks until an answer comes back (`agent.host.answer`).

- **A pending request** has the agent, the tool and its input (strings cut to 4096 characters), what it acts on (`target`: the command, file path, URL or search), a one-line `summary`, the SDK's `title` and `description` when it gives them, and when it was asked. `truncated` says the input shown was cut short (the sidecar cuts strings to 4096 characters, and more from a very large input): the tool runs with all of it, so a surface must say so, and offers the whole input (`agent.messages.full`, by `toolUseId`) before Allow. It is in the `agentRequests` part and `agent.request.list`, and the agent is `needs_permission` (`waiting_input` for a question) until the last one it has is answered.
- **Answers:** allow; always allow; deny; deny with a reason, which the agent reads (`The user denied this tool call: <reason>`) and can act on. A question is answered with text, one answer per question it asks, or denied. `agent.request.answer` takes them from any client: the agent window (#63), the inbox (#64), a [toast](#toasts) or `strata agent answer`.
- **The first answer wins.** The request leaves the part at once, so every surface sees it go; answering it again (from a surface that had not caught up) changes nothing and returns `{"answered": false}`.
- **Nothing is allowed automatically by default.** The only exception is an "always allow" rule, made by answering always allow: one tool name, compared exactly (`Bash`, `mcp__github__create_issue`), in one project (the agent's, by working directory or worktree). It covers every input to that tool, for every hosted agent in that project, including requests already waiting. Questions are never covered, and an agent outside every project cannot get a rule. Rules are listed with `strata agent rules` (`agent.rule.list`) and revoked with `strata agent rules revoke <id>`; they go when their project is deleted. strata never writes the user's Claude Code settings: the rules live in strata's database, and terminal agents are not affected.
- **What the sidecar sends is checked:** the session must be a hosted agent's, the tool name 1 to 128 letters, digits, `_`, `-`, `.` or `:`, the input an object under 256 KiB, the other fields bounded, and at most 32 requests may wait per agent (256 in all). A request strata-core refuses is denied, never allowed.
- **Interrupting** a turn denies what it waits on; **stopping, forgetting or handing off** an agent, or its session ending, drops its requests. The sidecar withdraws a request when the SDK cancels the callback (`agent.host.withdraw`).
- **Stored.** Requests are kept in sqlite (`agent_requests`, migrations `0011_agent_requests.sql` and `0013_agent_request_truncated.sql`) until their answer reaches the sidecar. When strata-core restarts they are still there; the sidecar lists the requests it waits on when it reattaches, and they are matched up by tool call id, so each keeps its id, and an answer given while the sidecar was away is delivered then. If the sidecar itself restarts, its sessions (and the tool calls they were blocked on) ended with it: their requests are dropped and the turn fails, as below.

### Hand-off

A hosted session can be taken over in a terminal (`agent.handOff`, `strata agent hand-off <id>`, or "Hand off ... to a terminal" in the palette): strata stops it in the host, then opens a terminal in its worktree running `claude --resume <session>`, which keeps the session id and its history. When `claude` exits, the terminal stays open in a shell.

- **One process at a time.** The host closes the session (and its Claude Code process) before the terminal starts. What the agent asked (permission requests, questions) goes with the session: none is left waiting on a session the host no longer runs. A prompt is refused while a hand-off of its agent is under way, and a hand-off while a prompt is on its way to the host, so nothing starts the session again after the stop. While the host is away, a hand-off is refused (-32004) for its first 30 seconds: the host may come back still running the session. After that its sessions are gone with it, and one it still reports when it comes back is stopped, since no hosted agent owns it.
- **One change to the agent.** The agent keeps its id (`claude-code:<session>`, the id hooks give the session), worktree and branch; `hosted` is cleared and `handedOffAt` set, together. From then on the terminal's hooks drive it, as for any agent in a terminal, and it is forgotten when the terminal's session ends. The `SessionEnd` hook of the hosted process, which runs as the host closes it, is ignored (nothing has come from the terminal yet).
- **No turn counted twice.** The session's transcript holds the hosted turns as well as the terminal's. Spend has one rule for it (see [Spend](#spend)): the transcript is read only once the agent is a terminal agent, and entries written up to the session's last SDK result are skipped, since that result's running total covered them. A hosted turn that the stop cut short without a result is counted from the transcript, once. `handedOffAt` is not part of that rule; it says when the agent changed hands, for the agent window's tab.
- **The terminal** is the one projects start (`terminal.command`); with a project, the project is opened and the terminal lands on its workspace. The `claude` it runs is the daemon config's `claude` field, which the home-manager module sets to `programs.strata.agents.host.claude` (the one the agent host runs), else `claude` on `PATH`. If the terminal cannot be started, the agent stays hosted (stopped; the next prompt resumes it), unless its session has reported through hooks since the change (the terminal started before the error): then the hand-off stands.
- **One way.** There is no way back: nothing makes a handed-off agent hosted again. `agent.prompt`, `agent.interrupt`, `agent.stop`, `agent.handOff` and the host's messages are refused for it, and a session the host still reports is stopped as an orphan.

### Agent window

Each project has one window for talking to its hosted agents (`shell/agents/`, as in [the mockup](mockups/phase3/agent-window.png)). `Mod+Shift+A` (the `agent-window` bind, `programs.strata.binds.agent-window`) opens the focused project's window, focuses it if it is open elsewhere on the screen, and closes it when it has focus. It is a normal window, not a shell panel: Hyprland tiles it on the project's workspace like a terminal, and it hides and comes back with the project. Closing it (the bind, or `close-window`) never stops an agent; it only stops following the conversation.

- **Tabs** switch between the project's sessions: its hosted agents, and those handed off to a terminal (marked so, read-only), each with its [title](#titles) and a state dot: mauve when it needs you, blue and turning while it works, green done, red failed. Under the header, the [status strip](#status-strip) says what the selected session is doing. **+ new** starts an agent from a prompt (`agent.spawn` in the project's directory, so it gets its own worktree and branch) and switches to its tab. It is one window that switches sessions, never one window per session.
- **The tab menu** (as in [the mockup](mockups/phase3/agent-window-refined-menus.png)): ⋯ on the selected tab, or a right-click on any tab. **Stop** (`Ctrl+.`, `agent.stop`) ends the turn and the Claude Code process; the tab stays, and the next prompt resumes it. **Close** (`Ctrl+W`, `agent.forget`) stops it and removes the tab; the worktree and branch stay (`strata agent worktrees`, `strata agent discard`). × on the other tabs closes them. **Rename…** (`F2`) edits the title in the header: Enter keeps it (`agent.rename`), Esc does not. **Delete…** (`agent.discard`) asks first, saying what goes for good, from `agent.diff`: files with uncommitted changes, new files never committed, and commits the checkout's branch does not have (`unmerged`); its default button is Cancel, which has the keyboard, so Enter and Esc keep everything. A session handed off to a terminal can only be closed from here.
- **The conversation** of the selected session follows the [message stream](#message-stream): prompts on the right (plain text), replies as markdown (see [Markdown replies](#markdown-replies)), tool calls folded to one line with ✓, ✗ or … that a click unfolds to their input and output ("Show all" fetches what was cut short; a command, an edit, a file written and a file read are coloured by syntax, see [Markdown replies](#markdown-replies)), turn results, interruptions and finished background tasks as one quiet line (a task's unfolds to its id and output file), and a local command's output (`/model`, `/cost`) in a monospace block under it. It follows new items only while scrolled to the bottom.
- **Requests** show inline, where they were asked: Allow, Always allow (when the request can have a rule), Deny, and Deny and say why. A request whose input was cut short for display says so, and offers Allow and Always allow only once its full input has been fetched (`agent.messages.full`) and shown; if it cannot be, or is too large to show, Allow is not offered. A question offers its options; one that asks one thing can also be answered from the reply box. Once answered, from here or anywhere else, a request folds to one line with its outcome.
- **The reply box** (`Composer.qml`, as in [the refined mockup](https://github.com/calebstewart/strata/blob/5cffadf/docs/mockups/phase3/agent-window-refined.png)) spans the window and grows with its text up to about eight lines, then scrolls. Enter sends a follow-up prompt (the agent queues it if it is mid-turn), answers the waiting question, or starts the agent on the + new tab; Shift+Enter is a new line; Esc interrupts the turn; Shift+Tab switches the permission mode, as in Claude Code (Default → Accept edits → Plan → Default, never into Auto, Don't ask or Bypass); Ctrl+Tab and Ctrl+Shift+Tab switch tabs. The button at its bottom right sends, and while the agent works it stops the turn instead. The keys are on one quiet line under the box, with the status (Sending…) or an error at that line's right end. Half-typed replies are kept per tab, so switching never sends one to the wrong agent.
- **Markdown is highlighted as you type:** markers dimmed, bold bold, inline code and fenced blocks tinted, a leading `/command` in its own colour. Only the look changes: what is sent is the plain text typed. The editor is plain text with its glyphs transparent, over a coloured read-only copy with the same font, width and wrapping (`nix/tests/composer.nix` checks that every character lines up); the font has kerning, ligatures and contextual alternates off for that, and bold is drawn as a second copy a fraction of a pixel to the right, since a real bold face is wider. While an input method composes, the editor shows its own text.
- **Slash commands:** `/` at the start of the box opens a popup above it with the session's commands, filtered as you type (names that start with what is typed, then names that contain it). ↑ ↓ choose, Tab or Enter completes, Esc dismisses (the next Esc interrupts the turn). Each row has the command, its description and whether it is built in, a skill or a plugin's. The list is the session's own (`agent.commands`): the sidecar takes it from the SDK's server info, with descriptions, as soon as the session is open, and from Claude Code's init message at each turn's start, which says which are skills and which are bound to a terminal (`/exit` and the like, left out). strata-core keeps it per agent, in memory, until the agent is forgotten. A session with no list yet (one resumed after strata-core restarted, before its next prompt) and the + new tab show the newest list another session in the project has, saying whose; with none, the popup says there is none yet.
- **The keyboard.** The reply box has it whenever the window has focus, as in any text window. The tab menu, the delete confirm and a rename take it while open, and give it back to the reply box. Switching to a session's changes (diff review) gives the keyboard to the review until Esc. Nothing moves focus when a message, request or state change arrives: only the user's own clicks and keys do.
- **Suggested replies:** after a turn, Claude Code may predict what you would send next. While the box is empty it shows the prediction dimmed after the caret, with Tab in the key hints; Tab or Right puts it in the box (to send as it is or edit; it is never sent by itself), and typing anything hides it. [How it gets here](#suggested-replies).
- **The keyboard.** The reply box has it whenever the window has focus, as in any text window. Switching to a session's changes (diff review) gives the keyboard to the review until Esc. Nothing moves focus when a message, request or state change arrives: only the user's own clicks and keys do.
- **Opening it on a session** (the inbox, toasts, the palette, `strata agent show <id>`): `agent.window.open` in strata-core announces it as an event the shell listens to, and in the shell `AgentWindows.open(projectId, agentId)` does the same directly. Either opens the project first (so the window maps on its workspace), selects the agent's tab, and focuses the window. `quickshell ipc call agents toggle` and `call agents show <id>` do the same from a script.

#### Status strip

Under the header, a strip says what the selected session is doing (`shell/agents/StatusStrip.qml`, as in [the refined mockup](https://github.com/calebstewart/strata/blob/5cffadf/docs/mockups/phase3/agent-window-refined.png)):

- **The state in words**: Working (with a spinner), Waiting on you, Idle, Done (Done · review when its changes wait for review), Failed, or Handed off. Then, while it works, the tool call it is running and what it acts on (`Bash: cargo test …`), cut to one line; otherwise what it last said (the question, the reply's first line, the error).
- **The turn**: its elapsed time, the tokens it wrote (output tokens, as Claude Code's own spinner counts them) and its estimated cost: `turn 1m 42s · 18.4k tokens · $0.21`. They count every API response in the turn once, sub-agents' included, priced with the same table as [spend](#spend) (a model it does not know adds tokens but no cost). The SDK's own figure for the turn arrives with its result and goes to spend; the strip's is an estimate while it runs.
- **The model and permission mode**: two small controls, `Opus 5.5` `Ask`. A click on the model opens a menu of the aliases Claude Code takes (Default, opus, sonnet, haiku, fable, best, opusplan, the `[1m]` variants) and Other… for a full model id; a click on the mode opens the six modes, each with a line on what it does. Bypass asks first, and Bypass and Auto show in the warning colour. The + new tab has the same two controls for the agent it starts. [Model and permission mode](#model-and-permission-mode).
- **Stop turn · Esc** while it works or waits on you: the same interrupt as Esc and the reply box's stop button (`agent.interrupt`).
- **One line per sub-agent and background task** under the strip: its kind (sub-agent and its type, or background and what runs: `Bash` for a shell command), its description, its elapsed time and tool count where known, and done, failed or stopped when it ends. A running line has a spinner. Lines that ended stay until the next turn begins; running ones (background work) stay across turns. More than four collapse to a count ("6 sub-agents and tasks · 2 running"), which a click opens.

The tab of a session that is working has a turning dot too.

The data is strata-core's (`agents/live.rs`), read from the SDK messages the host already forwards (`agent.host.message`): the main loop's `tool_use` blocks without a `tool_result` yet give the tool (the newest one shows); `assistant` messages' `usage` and `model` give the tokens and cost, counted once per `message_id`; and the SDK's task messages (`system` messages with subtype `task_started`, `task_progress`, `task_notification` and `task_updated`, the last because a background task can end with it alone) give the tasks, with the sub-agent type from the raw `subagent_type` and the kind from `task_type` (`local_agent`, `local_bash`, ...). The turn is the time the agent is busy: it begins when a prompt is sent (or the agent starts working on its own, after a background task's notice) and ends when it stops being busy. A session that closes, is stopped or is lost with its host ends its turn and marks what still ran as stopped. It is all live state in `AgentInfo.live` ([protocol.md](protocol.md#parts)), in memory only: a strata-core restart starts it empty, and the next messages fill it again, except for the tasks still running, which the sidecar follows too and lists when it attaches. Everything in it the agent wrote is untrusted text, cleaned to one line of plain text (control, bidi and invisible characters removed, at most 160 characters), and the shell draws it as plain text. `nix/tests/status-strip.nix` checks the strip offscreen with synthetic agents.

#### Markdown replies

An agent's replies are drawn as markdown: paragraphs, headings, bold, italic and strikethrough, bulleted, numbered and task lists, block quotes, inline code (in a colour of its own: Qt's StyledText has no monospace or background), fenced code blocks (monospace in a box, with the fence's language in the corner, coloured by syntax when the fence names a language strata-core knows), tables (header in bold; every column starts on the left) and rules. Your own messages, tool lines and requests stay plain text. The parsing is strata-core's (`agents/messages/markdown.rs`, CommonMark with GitHub's tables, strikethrough and task lists); each `reply` item carries the result as `blocks` ([protocol.md](protocol.md#agent-messages)), which `shell/agents/Markdown.qml` draws. A reply is untrusted text, so:

- **No HTML.** Tags in a reply, inline or as a block, are shown as the text they are (a block of HTML as a code block), never interpreted. The shell never hands a reply's own text to `MarkdownText` or `RichText`, which read HTML and can load images: it only draws strata-core's blocks, whose markup is a fixed subset of StyledText (`b`, `i`, `s`, `code`, `br` and links) that strata-core writes itself, every character of the reply's text escaped. Selectable text is a read-only `TextEdit`, which needs rich text to draw that markup, so the shell checks again that it holds nothing but those tags (and links to http, https or mailto) and shows anything else as plain text, tags and all.
- **Nothing is loaded.** An image is its description and its address, as text: `[image: a diagram] (https://e.com/d.png)`.
- **A link shows where it goes.** `[the docs](https://e.com)` reads `the docs (https://e.com)`, and only the address is the link, so what you click is the target it opens; a link whose text is its address shows it once. Only http, https and mailto links are links (a mailto without its query), percent-encoded so they cannot leave their quotes; anything else (`javascript:`, `file:`, `data:`, a relative path) is plain text. A link opens on a click only, through the system's URL handler (the scheme is checked again there), never on hover.
- **Cleaned.** Control and bidirectional formatting characters are removed from every piece of text one at a time, as for tool inputs, also where a markdown entity (`&#x202E;`) would have written one.
- **Code is coloured by syntax** when its fence names a language (` ```rust `, ` ```sh `, ` ```diff `): keywords, types, functions, strings, constants, macros and comments (italic) in the `syntax*` colours of your palette (`nix/theme.nix`), a diff's added and removed lines green and red. A fence without a language, indented code and an unknown language stay one colour: the language is never guessed. strata-core tokenises the code (`agents/messages/highlight.rs`, syntect's grammars) and sends only run lengths and role names beside the text (`spans`); the shell escapes every character itself (`shell/agents/syntax.js`), so the colours can never change the text. Each character stays one character of what is drawn, so selecting and copying a coloured block are as for plain text. Very long code (over 16 KiB, a line over 1,000 characters, or past the first 32 KiB of code in one reply) stays plain, and so does older code in a reopened conversation: its history colours the newest 64 KiB of code.
- **Tool calls are coloured too**, when unfolded (`shell/agents/ToolDetail.qml`): a Bash command as shell, an Edit's old and new strings, each of a MultiEdit's edits and a Write's content in the language of the file's extension, and a NotebookEdit's source as Python, each as a labelled block; the rest of the input (the path, flags) stays a small JSON dump. A Read's output is coloured in its file's language, its line numbers as a quiet gutter. strata-core says which fields are code (`code` on the call) and colours them (`agents/messages/code.rs`); it remembers each Read's file while reading the transcript, so its result can be coloured. An unknown extension is drawn plain. The text is never changed: the call's copy button still copies its line, its whole input as JSON and its output.
- **Bounded.** A reply is at most 32 Ki characters. Past 400 blocks (a table row counts as one) or 128 KiB of markup, the rest of the reply is one paragraph of plain text; lists and quotes deeper than 6 and 4 levels are drawn at that depth, and more than 8 nested styles are dropped (their text stays).
- **Growing replies** update in place: blocks that stay keep their items, so a reply that grows re-renders only its end, without flicker or moving what is above it.

#### Selection and copy

Text in the conversation can be selected and copied (`shell/agents/SelectableText.qml`, `CopyButton.qml`):

- **Selecting.** Drag to select within one piece of text: a paragraph, heading, table cell or code block of a reply, a prompt of yours, or a tool call's input or output. Double-click selects a word and triple-click a paragraph. A selection stays inside that one piece (it does not run across paragraphs), and there is one at a time: selecting elsewhere clears it. The folded tool line itself is a click target (it unfolds), so it is copied with its copy button rather than selected. The mouse wheel still scrolls the conversation with text selected.
- **Ctrl+C** copies the selection as plain text.
- **Copy buttons** show on hover. A reply has "copy message" under it, which copies its markdown source (the reply's text as the agent wrote it, not what is drawn); a prompt has one beside it; a tool call has one at the end of its line, which copies the line, its input and its output. Each code block has its own in its corner, which copies just the code. A click says "Copied" for a moment.
- **The clipboard** is written only by Ctrl+C or a copy button. Selecting does not write it (on Wayland and X11 a selection may set the *primary* selection, the middle-click paste, as in any text field; that is Qt's own and never the clipboard).
- **Focus.** Selecting never moves the keyboard from the reply box until you click into the text (Ctrl+C needs the keyboard there). Esc, or a click in the reply box, gives it back. The copy buttons never take the keyboard.

### Titles

A hosted agent gets a short title after its first reply, and the title is also its Claude Code session's name (`agents/title.rs`, `sidecar/strata_sidecar/titles.py`). The tabs, the window's header, the inbox, the overlay and toasts show it; until it has one they show the worktree's name. The branch and worktree keep their slug whatever the title.

- **After the first reply** (the first `result` that is not an error), strata-core asks the host for the session's title (`agent.host.title`), once per agent and daemon run. The host first looks in the session's transcript, for 3 seconds, for a title Claude Code gave it (`get_session_info`'s `custom_title`: an `ai-title` entry, or a `custom-title` a rename wrote). Without one it asks for a title with a small separate call: the first prompt and reply (2000 characters of each, passed as data), the `haiku` model, no tools, none of the user's settings (so none of their hooks report the call to strata as an agent), one turn and `--no-session-persistence` (no transcript left behind). It runs on the same Claude Code login, and is not counted in [spend](#spend).
- **Which path runs.** Expect the separate call. Claude Code 2.1.353 does have AI titles (an `ai-title` transcript entry, a title generator, and a `generate_session_title` control request with `description`, `persist` and `from_reply` fields), but nothing in its strings or in the Python SDK 0.2.180 says it titles an SDK session by itself, and the control request suggests an SDK host is meant to ask. That is read from the CLI binary's strings and the SDK's source, not from a real session, so it is not certain; the transcript is looked at first so that a title Claude Code does write costs nothing. `generate_session_title` is not used: the Python SDK does not expose it and its answer's shape is not documented.
- **Renaming** (Rename… in the tab menu, `F2`, `strata agent rename <id> <title>`, `agent.rename`) sets the title by hand; a rename while a title is being asked for wins. strata's title changes at once, and it is stored (`agents.title`, migration `0015_agent_title.sql`).
- **Claude Code gets the same name** (`agent.host.rename`). A running session takes it at once through its process: the `rename_session` control request with `source: host`, as Claude Code's own `/rename` does, so Claude Code counts it as the user's rename (the Python SDK does not wrap that request yet; the sidecar sends it on the SDK's internal control channel, as claude-code.nvim does). A stopped session gets a `custom-title` entry in its transcript (the SDK's `rename_session()`), which it takes as its name when it next starts, so `claude --resume` (and a hand-off) shows it. A Claude Code that refuses the control request gets the transcript entry instead. A session with no transcript yet (before its first turn ends), or a rename made while no host is attached, is sent again after the session's next turn; `agent.rename` says which happened (`applied`).
- **A rename reaches a running session at once**, not only on resume, because it goes through its process. The SDK's file-only `rename_session()` on a running session would only be read on resume (or absorbed when the running Claude Code next rewrites its metadata, if the entry is still near the end of the file), which is why strata uses it only for stopped sessions.
- **Messages between sessions** (Claude Code's cross-session messaging, its `ListAgents` and `SendMessage` tools) address a session by its name, the name the `rename_session` control request sets; an unnamed session is listed under a name made from its directory. So strata's title is what other agents call the session, and strata renames the session with every title, Claude Code's own AI title included (an AI title alone is not a name). This is from claude-code.nvim's documentation and use of the same request and from Claude Code's cross-session messaging guide, not from a test here.
- **Titles are untrusted text**, from the agent's own first exchange or a model: strata-core keeps one line of plain text (runs of white space become one space), removes control, bidirectional and invisible formatting characters, cuts it to 60 characters, and never keeps an empty one. The host also drops quotes, a `Title:` label and a final full stop from a model's answer.

### Model and permission mode

Each hosted agent has a model and a permission mode (`agents/model.rs`), shown and changed in its [status strip](#status-strip), with Shift+Tab in the reply box, or with `strata agent model <id> <name>` and `strata agent mode <id> <mode>` (`agent.model`, `agent.mode`).

- **Stored with the agent** (`agents.model`, `agents.permission_mode`, migration `0016_agent_model_mode.sql`), so a resume, a strata-core restart and the next start keep them: every start of the session passes them to the sidecar (`agent.host.spawn`), which starts Claude Code with them (`ClaudeAgentOptions.model` and `permission_mode`). Unset, Claude Code's settings decide (the user's `model`, `permissions.defaultMode`).
- **A running session switches at once** through the SDK (`set_model`, `set_permission_mode`, by `agent.host.model` and `agent.host.mode`); a stopped one takes the change when it next starts.
- **Following the session.** Its `init` message (each turn) and `status` messages say what it runs with. The mode it reports is stored: Claude Code leaves plan mode by itself, and a resume continues in the mode it was in. The model it reports (the resolved id, `claude-opus-5-5`) shows while it runs but is not stored, so an agent on the default keeps following the default. `/model <name>` typed in the reply box is stored as the agent's model, so it is reflected in the control and survives a restart; `/model` alone only shows the model.
- **Bypass can't be turned on by accident.** `bypassPermissions` needs `confirm` (`--yes` on the CLI; in the window a confirm that says what it means, whose default is Cancel), and Shift+Tab never cycles into it. Claude Code takes it only in a session started in it (`--allow-dangerously-skip-permissions`, which the sidecar passes to such a session alone), so switching a running session into it stops the session, and the next prompt resumes it in bypass; it is refused while a turn runs. The bypass confirm on the + new tab counts for that one agent only.
- **A toast** says when a hosted agent goes into Bypass or Auto (`attention/modes.rs`), and closes when it leaves the mode, staying in the notification history (read) as a record that it ran without asking; clicking it opens the agent's window. Agents already in such a mode when strata-core starts are not announced again.
- **What strata is asked in each mode** (strata's permission requests come from the SDK's `can_use_tool`, which Claude Code calls only where it would ask the user). Default, Accept edits and Plan ask strata as before (Accept edits asks less: edits in the worktree go ahead; Plan changes nothing until the plan is approved). In Auto, Claude Code's classifier approves or denies each call itself, and strata hears only about what it leaves to the user (by default, tools marked destructive). Don't ask never asks: anything the user's rules do not allow is denied, so strata hears nothing (questions included). Bypass allows everything bar explicit deny rules, without calling it. This is from the SDK's and Claude Code's own documentation of `can_use_tool` and the modes, not from a test against a live session.

### Inbox

One glass panel over every project's hosted agents (`shell/inbox/`, as in [the mockup](mockups/phase3/inbox.png)), toggled with `Mod+A` (the `inbox` bind, `programs.strata.binds.inbox`; `quickshell ipc call inbox toggle` from a script). It is a layer-shell panel like the palette, on the focused screen, and takes the keyboard only while open; Esc, a click outside it or losing focus closes it. It lists the agents the agent window has tabs for (hosted ones, and those handed off to a terminal), in groups: **needs you** (each waiting permission request and question, oldest first), **running**, **done** (awaiting review), **failed** and **idle** (with done agents already reviewed). Each row has its project's colour dot, the agent's name and project, how long it has been in its state, and one line of detail.

- **Keys:** ↑ ↓ (or `j` `k`) move; `y` allows the selected permission request, `a` always allows it (when it can have a rule), `n` denies it; a question that asks one thing with one choice is answered with its option's number (`1`–`9`), and `n` dismisses it. Enter opens the agent's session in its project's agent window (`AgentWindows.open`), `p` goes to its project. When a request is answered the next one takes its place, so a queue can be worked through with `y` and `n`.
- **Allow only what is on screen.** The selected permission request shows the tool and what it acts on in full (the command, the path, or else its whole input). A request whose input was cut short for display (`truncated`), or that is too long to show whole in the row, says so and offers no `y` or `a`: Enter takes it to the agent window, which shows it in full and can allow it there. `n` always works. Everything is plain text.
- **Done** rows show the diff stat (`agent.diffStat`: what the agent changed in its worktree since it was made, uncommitted and new files included), and their keys are those of [diff review](#diff-review): `d` opens the changes in the agent window, `m` merges, `r` rebases onto the checkout's branch, `z` dismisses, and `x` pressed twice discards the agent's work (`agent.discard`: worktree, branch and agent). A refusal says why under the list. Done agents whose review was closed are listed under idle.
- **Failed** rows show the error; Space unfolds the agent's last 50 lines of output, read from its conversation with `agent.messages.get` (which, unlike subscribing, leaves the connection's subscriptions alone: the agent window may be following the same agent).

### Toasts

A hosted agent that waits on the user gets a toast, from `strata-core` (`attention/requests.rs`), as in [the mockup](mockups/phase3/permission-toasts.png). It follows the `agentRequests` part, so a request answered anywhere (the window, the inbox, `strata agent answer`, another toast) takes its toast away. Hook-watched agents keep their read-only toasts (see [above](#integration-point-the-attention-router-5)); a hosted agent never gets one of those.

- **A permission request** shows the tool and its input (the command, file path or URL) in a block of its own, with **Allow** and **Deny**. It has no timeout and stays until answered or dismissed. Dismissing it (×) silences that request: the agent's next new request toasts again.
- **"Always allow" is never on a toast.** It needs the context the inbox and the agent window give.
- **Allow only for what the toast shows whole.** A request gets Allow only when its input is shown in full: not `truncated`, at most 160 characters and 5 lines, with no control, bidi or Unicode line-separator characters (so what it draws is what runs) and not cut short when drawn, for a tool whose input the toast spells out in full (`Bash`, `Read`, `WebFetch`, `WebSearch`), with no other input field (`Bash` with `dangerouslyDisableSandbox` is not shown whole). Anything else (a cut-short or long input, an edit or write whose contents the toast does not show, an MCP tool) gets **Deny** and **Open** only, and says so; Open and a click on the body go to the agent window, which shows the input in full. strata-core also refuses an `allow` click for any request the toast did not offer Allow for.
- **A question** has no buttons. Clicking it opens the conversation to answer.
- **Several requests from one agent fold into one toast**: "flaky-test: 3 requests". It shows the oldest, and Allow and Deny answer that one; the toast then moves on to the next, until none is left.
- **Clicking the body** opens the project's agent window on that session (`agent.window.open`), so the toast also works as a way in from another workspace. Focus mode and the lock screen apply as for any agent toast.
- **Agent text is plain text.** The agent's name, the command and the question reach the screen as text, never through the notification markup subset. Toasts never take the keyboard to approve: Allow and Deny are pointer buttons.
- **In the notification centre** (`Mod+N`, [design.md](design.md#notification-centre)) a request still open is drawn by the same toast code with the same rules: Allow only for input shown whole, never "always allow", and its keys (`Enter` opens it, `x` dismisses it) never allow anything.

### Diff review

What a finished agent did, and what happens to its branch (`agents/review.rs`, `shell/agents/DiffReview.qml`, as in [the mockup](mockups/phase3/diff-review.png)). It is part of the agent window: **Changes** in the header (beside **Conversation**) shows the selected session's changes instead of its conversation, and `d` on a done agent in the inbox opens the window there (`AgentWindows.review`; `quickshell ipc call agents review <id>` from a script). The actions also work from the inbox's done rows and the CLI.

- **The diff** (`agent.diff`) is the agent's worktree against the commit it was made from: what it committed, what it left uncommitted and new files it has not added, each marked. Files are on the left with their counts, the selected file's hunks on the right with line numbers; a summary line says how many commits the branch has, and how far the checkout's branch has moved on since. It is untrusted text, the agent's: shown as plain text, with control and bidirectional formatting characters removed one at a time (an escape sequence shows as the `[31m` it leaves, rather than disappearing), long lines cut, and a very large diff cut short with a note saying where the rest is. git runs with no external diff or textconv driver, and is given nothing it could read as an option: branches as `refs/heads/<name>`, commits as ids, paths after `--`.
- **Lines are coloured by syntax** in the file's language, from its extension or its name (`Makefile`), as code in [replies](#markdown-replies) is, under the added and removed tints. Each hunk is highlighted as its old side (context and removed lines) and its new side (context and added lines), so a string or comment over several lines is coloured right on each side, and a removed line never colours an added one. An unknown language, a hunk side over 16 KiB, and files past the first 64 KiB highlighted in one diff stay one colour; the diff is made off strata-core's async runtime, since hostile code can take a second or more to highlight.
- **Merge** (`m`, `agent.merge`, `strata agent merge <id>`) merges the agent's branch into the branch the project's checkout (the repository's main worktree) is on, in that checkout: a fast-forward when it can be, else a merge commit with git's own message. It closes the review.
- **Rebase onto main** (`r`, `agent.rebase`, `strata agent rebase <id>`) rebases the agent's branch, in its worktree, onto that same branch, and moves the worktree's base there, so the diff still shows only the agent's work. The review stays open.
- **They never force.** Each is refused, before anything changes, while the agent is working; when its worktree has uncommitted changes or new files (merging would leave them behind: ask the agent to commit them); when the checkout is not on a branch, has uncommitted changes to tracked files, or has a merge, rebase, cherry-pick or revert under way; and when they would conflict (merge checks with `git merge-tree` first; a rebase that stops on a conflict is aborted, which leaves the branch as it was). The reason, with up to three of the files, shows above the buttons, in the inbox and from the CLI (-32005). While one runs, the agent cannot be prompted or handed off.
- **Discard** (`x` twice) is `agent.discard`: the worktree and branch go, and the agent with them.
- **Dismiss** (`z`, `agent.dismiss`, `strata agent dismiss <id>`) closes the review and leaves the branch and worktree alone, so you can tell the agent what to do next in its conversation.
- **The review state.** An agent awaits review (`awaitingReview`) while it is done, has a worktree, and was not reviewed since it became done. Merging or dismissing sets `reviewedAt` (stored with the worktree, `0014_agent_review.sql`), and the agent leaves the inbox's "done · review" group for "idle"; when it finishes again after more work, it awaits a new review.
- **Keys** in the agent window's review: ↑ ↓ (`j` `k`) previous and next file, Page Up/Down or Space scroll, `m` `r` `z`, `x` twice, Esc back to the conversation (and the reply box), Ctrl+Tab switches tabs. Buttons do the same.

### Restarts

Hosted agents are stored like the others (with `hosted` set). Whether a session is open in the host is not stored: the host reports its open sessions, whether each is mid-turn and its last turn's `result`, every time it attaches.

- **strata-core restarts:** the sidecar keeps running its sessions and reconnects (retrying every 0.5 to 2 s). Its attach brings each agent up to date: a turn that ended meanwhile takes its result's state, one still running stays `running`.
- **The sidecar restarts:** its sessions ended with it (systemd stops the whole unit). It attaches with none; agents that were mid-turn become `failed` ("the agent host lost this session"), the others keep their state, and their next prompt resumes them.
- **No sidecar comes back:** after 30 s without one, agents mid-turn become `failed`. Prompting, interrupting or stopping a hosted agent fails with -32004 while no host is attached; forgetting one works.
- **A session strata does not know** (an agent forgotten while the host was away) is stopped when the host attaches, so nothing runs that nobody can see.
- **The sidecar is out of date** (`agents/upgrade.rs`). A home-manager switch restarts strata-core but leaves `strata-sidecar.service` running (`X-RestartIfChanged=false`), so the old sidecar can lack what the new strata-core expects of it. The sidecar says which build it is when it attaches (`build`: the store path of the package it runs from, which every build changes), and strata-core compares it with the one the module gave it (`agentHost.build`, `programs.strata.sidecarPackage`). A sidecar on another build, or one too old to say, is stale:
  - The agent window and the inbox show "Agent host is out of date: restarts when agents are idle" (the `agentHost` part's `notice`).
  - strata-core restarts it (`agentHost.restart`: `systemctl --user restart strata-sidecar.service`) once no hosted agent is busy: none working, waiting on a permission request or question, or starting a turn; no prompt, spawn, permission-mode switch (a switch into bypass restarts the session) or hand-off on its way; no answer waiting to be delivered; no title being asked for; and no background task or sub-agent running in an open session, which the sidecar lists when it attaches so they are known right after the switch restarted strata-core. Model switches, like mode switches, are refused while it restarts. It checks when anything changes and every 10 s, waits 2 s, and checks again under the same lock that shuts the gate: from then until the new sidecar attaches (at most a minute), spawns, prompts and model and mode switches fail with -32004 ("the agent host is restarting to update") instead of reaching the old one. A turn is never cut short.
  - A sidecar too old to say its build cannot list its background tasks either, so after the switch strata-core cannot see one still running after its turn. Such a sidecar is restarted only once it has no open session (a session closes when it is stopped, handed off or ends), or once its open sessions have sent nothing for 30 minutes; this matters once, for the sidecar that predates the handshake. To restart it sooner, `systemctl --user restart strata-sidecar.service` when no agent is working.
  - The sessions end with the old sidecar, as in any sidecar restart; the agents keep their state and their next prompt resumes them.
  - It restarts once. If the sidecar that comes back still reports the wrong build, or the restart command fails, strata-core logs a warning, the notice says restarting did not help, and it does not try again until strata-core itself restarts. A new build that crashes is not restarted in a loop (systemd's own `Restart=on-failure` limits apply to that).
  - Each restart is logged with why (`journalctl --user -u strata-core`). Without `agentHost.build` (strata-core run by hand, or without the module), no sidecar is stale. A `sidecarPackage` that is a wrapper around the package, rather than the package, reports the wrapped package's path and so is always stale: it is restarted once, then left alone with the notice.

Agents in terminals stay read-only: strata watches them through hooks and never answers them, so it never competes with the terminal's own dialog. A hand-off (see [Hand-off](#hand-off)) clears `hosted`, and the hooks take over the same agent.

## Message stream

What an agent said and did, for the agent window (#63), the inbox (#64) and toasts (#69) to show and follow live (`crates/strata-core/src/agents/messages/`; the methods and item kinds are in [protocol.md](protocol.md#agent-messages)). A client subscribes to one agent (`agent.messages.subscribe`), gets the conversation so far, then each new item as it happens: prompts, replies, tool calls and their results, permission requests and questions as they are asked and closed, and hosted agents' turn results with cost and tokens.

- **From the transcript.** The conversation comes from the session's transcript, Claude Code's own JSON Lines file, for every agent: hosted, in a terminal, or handed off from one to the other (a hand-off keeps the session, so the same file goes on). History is the file read from the start, and following it is reading what is appended, from the same byte offset, so nothing falls between the two and nothing comes twice. It survives restarts of strata-core and of the sidecar, and nothing of it is copied into sqlite. The file is the one the agent's hooks name (`transcript_path`), or where Claude Code keeps it: `<config>/projects/<cwd with every character but letters and digits made ->/<session>.jsonl`, else any `<config>/projects/*/<session>.jsonl`, where `<config>` is strata-core's `$CLAUDE_CONFIG_DIR`, then `~/.claude`. A hosted session's transcript appears with its first entry; until then the history is empty, and the entries are sent as they come.
- **Read from the transcript:** the main thread's `user` and `assistant` entries: prompt text (slash commands as `/name args`, `!` shell commands), reply text, `tool_use` and `tool_result` blocks, and interruptions. Thinking, helper agents' threads (`isSidechain`), text Claude Code adds for the model (`isMeta`, except a task notification) and every other entry type are left out; lines that do not parse are skipped, as the format is Claude Code's own (the fixture, `agents/fixtures/claude-code/conversation/`, is synthetic).
- **Claude Code's own entries.** A finished background task (a user entry whose `origin.kind` is `task-notification`, never judged by its text) is a `notice`: one quiet line from its summary (✓ done, ✗ failed), a click shows the task id and output file; a user entry of any other non-human origin is a `notice` labelled "Message from <origin>". A local slash command's output (a `system` entry, `subtype` `local_command`, wrapped in `<local-command-stdout>` or `-stderr`) is a `commandOutput` under the command: plain text in the block a tool's output is drawn in, red for stderr, cut like tool output. Its caveat (`isMeta`) stays hidden. All of it is plain text, cleaned and capped, never markdown.
- **From strata-core:** requests (asked, then closed with how), and a hosted agent's turn results, which reach strata-core from the sidecar's SDK messages and are not in transcripts. Both are live only: a client that subscribes later sees the requests still waiting at the end of its history, and no earlier results (the `spend` part keeps the totals).
- **Followed while watched.** While any client subscribes to an agent, one task follows its transcript (every 250 ms) and sends every item, from the file or from strata-core, to all its subscribers in one order. It stops when the last subscriber leaves or the agent is forgotten (subscribers get `agent.messages.ended`). A subscriber too far behind, or a transcript that shrank (replaced), gets the history again.
- **Bounded.** History is the last 200 items by default (up to 2000, and at most 512 KiB), with the number left out. Prompts and replies are cut to 32 Ki characters, tool output to 4096, tool inputs' strings to 4096 (16 KiB in all), each with `truncated` set. Syntax colours (`spans`) count toward the 512 KiB. `agent.messages.full` reads one tool call whole from the transcript (up to 512 KiB of output). What the sidecar sends is bounded too: strings to 4096 characters, a message to 256 KiB (strata-core refuses lines over 1 MiB), with `truncated` when it cut.
- **Untrusted text** is cleaned as notification bodies are, and more: control characters other than newline and tab go, as do terminal escape sequences (a command's colours) and bidirectional formatting characters, so text never shows in an order other than its own. It is plain text: never render it as markup. Replies also come as `blocks`, markdown made safe to draw (see [Markdown replies](#markdown-replies)); those are the only markup in the stream.

## Spend

What agents cost, estimated, per agent and day (`agent_spend`, migration `0010_agent_spend.sql`; `crates/strata-core/src/agents/spend/`). The overlay's "est. spend this week" tile shows the total since Monday (local time) from the [`spend` part](protocol.md#parts); `strata agent spend [--since YYYY-MM-DD]` (`agent.spend`) breaks it down by project and agent.

- **Hosted agents: the Agent SDK's numbers.** Every `result` message carries the session's running totals: `total_cost_usd`, and tokens by model in `model_usage` (subagents included). A turn costs the difference from the session's previous result, so a session's spend adds up to the SDK's own total. A result counts once (by its `uuid`: the host's attach repeats the last one), a zeroed one (a crash) not at all, and a total lower than the last one (a session resumed by a Claude Code that does not restore its totals) counts in full.
- **Terminal agents: their transcripts.** A hook event that ends a turn (`Stop`, `StopFailure`, `Interrupt`, and `SessionEnd`) queues the session's `transcript_path`; the daemon reads what is new in it and in its subagents' transcripts (`<session>/subagents/*.jsonl`), off the hook's path. Each API response (`assistant` entries with `message.usage`, grouped by `message.id`) is priced with the table in `agents/spend/prices.rs` and counted once: the ids counted are stored, so reading a transcript again after a restart adds nothing. The reader ignores lines it cannot parse, entry types and fields it does not know, and Claude Code's `<synthetic>` messages; it is tested against synthetic recorded transcripts (`agents/fixtures/claude-code/transcript/`). Entries older than 35 days are not counted. A model missing from the price table counts its tokens at $0, with a warning in the log.
- **The price table** (`prices.rs`) is copied from Anthropic's [pricing page](https://platform.claude.com/docs/en/about-claude/pricing), with the date it was read: per model, input, 5-minute and 1-hour cache writes, cache reads and output, plus fast mode, Claude Haiku 5.5's long-prompt prices, the 1.1x US-only inference multiplier and web searches. Update it there when prices change.
- **Estimates, not a bill.** The SDK prices tokens with its own bundled table, and strata with its copy of the list prices. With the local Claude Code login on a subscription, nothing is billed per token: the figure is a measure of usage. The part says `estimate: true` and the tile says "est.".
- **No turn counted twice.** A hosted agent's hooks are ignored, so its transcript is never read while it is hosted. When a session moves to a terminal (#67), its transcript also holds the hosted turns: entries written up to its last SDK result are skipped, since that result covered them. A hand-off is one way, so a session's transcript is never followed by more SDK results. (Were it, the cost the transcript counted is added to the SDK baseline so the next result's difference leaves it out; but a lower total restored by Claude Code would count in full.)
- A turn is counted when it ends. The responses of a terminal turn whose process died are counted when a later turn of the same session ends (`claude --resume`), or not at all.

#### Suggested replies

The reply box's text before anything is typed is a placeholder ("Reply to …"). Beside it, the agent may offer a real suggestion. What the spike (#90) found:

- **The source is Claude Code itself.** Its terminal UI's "suggested next prompt" is available to SDK clients: Claude Code 2.1.353's `--prompt-suggestions` flag, or `promptSuggestions: true` in the stream-json `initialize` request, makes it emit `{"type": "prompt_suggestion", "suggestion": "..."}` after a turn (only with `--print` and stream-json, which the SDK uses). It is not offered on a session's first turn or in plan mode, and the user's own `promptSuggestionEnabled: false` setting turns it off. claude-code.nvim uses the same message.
- **The Python SDK does not expose it.** `claude-agent-sdk` 0.2.180 (nixpkgs) has no option and no message type for it: `ClaudeAgentOptions` has no field, `initialize` does not send `promptSuggestions`, and `parse_message` drops unknown message types. No upgrade is needed, though: the sidecar passes the flag through `extra_args` and reads the message from the raw stream (`SuggestingClient`, `sidecar/strata_sidecar/claude.py`); an SDK that parses it itself is used as is. The sidecar needs a Claude Code that knows the flag; one that does not would refuse to start.
- **Cost.** Presumably an extra model request after each turn, made by Claude Code with the session's credentials (no documentation or string in the binary states its price, so this is inferred). Claude Code skips it on its own when a user is not likely to take it (it backs off after unused ones). Turn it off with `promptSuggestionEnabled: false` in Claude Code's settings.
- **In strata-core** (`agents/suggestion.rs`) the message is untrusted text: one paragraph (whitespace collapsed), control characters, escapes and bidi controls removed, cut to 500 characters. It is kept in memory per agent, tied to the `done` state it followed, so it is `AgentInfo.suggestion` only until the agent's next turn.
