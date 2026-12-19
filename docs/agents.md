# Agents

strata tracks coding agents (Claude Code for now) through the hooks their CLIs run, never by reading terminal output. Each agent's state shows in the status line (mauve pulse while one needs you) and in the overlay. This is read-only: strata does not answer permission prompts (phase 3 replaces this with agents strata runs itself; see design.md).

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

See [protocol.md](protocol.md#agentevent): `agent.event`, `agent.list`, `agent.forget`, and the `agents` part.

## Integration point: the attention router (#5)

The router is being built in parallel; agents does not depend on it. `AgentService::subscribe()` returns a `tokio::sync::broadcast::Receiver<agents::Transition>`:

```rust
pub struct Transition {
    pub agent: AgentInfo,          // as in the `agents` part
    pub from: Option<AgentState>,  // None: a new agent
    pub to: Option<AgentState>,    // None: the agent was forgotten
}
```

Only state changes are sent, not every tool call. The router subscribes in `main.rs` where the service is created (the spot is marked with a comment) and treats `to.is_some_and(AgentState::needs_attention)` as "agent needs you" (toast, then the mauve pulse until answered) and a later transition out of it as answered. `agent.project`/`agent.projectId` is what per-project focus mode compares against. Until the router lands, the status line pulses from the `agents` part alone.

## Phase 3 and later

Agents in terminals stay read-only: strata watches them through hooks and never answers them, so it never competes with the terminal's own dialog.

Phase 3 adds agents that strata runs itself through the Agent SDK, each in its own worktree, with approvals in the inbox, diff review, agent spend and a hand-off to a terminal with `claude --resume` (see [design.md](design.md#later-phases)). Those agents report their state directly rather than through hooks, so the state machine here gains a second source; other CLIs remain one adapter each.

**Agent spend** is also phase 3. Nothing here carries cost or token data: the Claude Code adapter only sees hook events. Spend needs a transcript reader and a per-model price table in `strata-core`. Until then the overlay's "spend this week" tile shows `--`.
