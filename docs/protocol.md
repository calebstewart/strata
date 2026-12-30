# strata-core protocol

How clients (the `strata` CLI, the Quickshell UI, agent hooks, the agent host) talk to `strata-core`. The Rust types are in [`crates/strata-ipc`](../crates/strata-ipc/src/lib.rs); this document is the reference for everything else.

Protocol version: **1** (`core.ping` reports it). Adding methods, state parts or fields does not change the version; removing or changing the meaning of one does.

strata-core-macos, the daemon on macOS, serves part of this protocol: see [On macOS](#on-macos).

## Transport

- **Socket:** a unix stream socket at `$XDG_RUNTIME_DIR/strata/core.sock`. The `strata/` directory is mode `0700` and the socket `0600`, so only the owning user can connect. On macOS it is `~/Library/Application Support/strata/core.sock`. `$STRATA_SOCKET` overrides the path, for both the daemon and the CLI (tests, or a second daemon beside the real one).
- **Framing:** newline-delimited JSON. Every message, in both directions, is one JSON value on one line, terminated by `\n`. JSON escapes newlines inside strings, so a message never contains a raw one. Lines longer than 1 MiB are refused and the connection closed.
- **Encoding:** UTF-8.
- One connection may carry any number of requests and at most one state subscription. Connections are cheap; the CLI opens one per command.

This framing is what Quickshell reads natively: `Quickshell.Io.Socket` with a `SplitParser` (whose default split marker is `\n`) delivers one message per `onRead`. See [QML](#qml).

## Messages

[JSON-RPC 2.0](https://www.jsonrpc.org/specification), without batches.

Request (client → daemon):

```json
{"jsonrpc": "2.0", "id": 1, "method": "project.open", "params": {"path": "/home/me/src/strata"}}
```

- `id` is any JSON number or string and is echoed in the response. Without an `id` the request is a notification: it runs, and no response is sent.
- `params` is an object, or absent when a method takes none.
- Requests on one connection run concurrently, so responses can arrive in a different order than the requests. Match them by `id`.

Response (daemon → client), exactly one of `result` and `error`:

```json
{"jsonrpc": "2.0", "id": 1, "result": {"project": {"id": 1, "name": "strata"}, "shown": 0, "launched": 1, "agents": false}}
{"jsonrpc": "2.0", "id": 1, "error": {"code": -32001, "message": "no project foo"}}
```

Notification (daemon → client, only on a subscribed connection): `{"jsonrpc": "2.0", "method": "state.update", "params": {...}}`. No `id`. Besides the state stream, a subscribed connection also receives [events](#events). A connection subscribed to an agent's conversation receives its [messages](#agent-messages) too, whether or not it subscribed to the state.

Request (daemon → client): only to a client that asked for it, the [agent host](#agent-host). It is shaped like a client's request, with an `id` the daemon picks, and the client answers with a response carrying that `id`. A line with no `method` and a `result` or `error` is such a response.

### Errors

`error` is `{"code": <int>, "message": <string>, "data"?: <any>}`. `message` is meant for a human (the CLI prints it as-is); branch on `code`.

| Code | Meaning |
|---|---|
| -32700 | Parse error: the line is not JSON. The response `id` is `null`. |
| -32600 | Invalid request: JSON, but not a JSON-RPC request (or the line was too long). |
| -32601 | Unknown method. |
| -32602 | Invalid params: wrong type, unknown field, missing field. |
| -32603 | Internal error (database failure, ...). |
| -32001 | Not found: the project or window named in the params does not exist. |
| -32002 | Hyprland (on macOS, AeroSpace) is unavailable: not running, or it did not answer. |
| -32003 | Hyprland refused a dispatcher. |
| -32004 | No agent host is attached, so hosted agents cannot be spawned, prompted, interrupted, stopped or (in its first 30 seconds away) handed off. Also while strata-core restarts an out-of-date host (spawns, prompts and model and mode switches, until the new one attaches). |
| -32005 | Merging or rebasing an agent's branch was refused: a checkout with uncommitted changes, a conflict, a checkout not on a branch, an agent still working. Nothing was changed; the message says why. |
| -32006 | GitHub could not be read or written (the intake orchestrator's `github_get`, `github_search` and GitHub writes, `project.intake.github.approve`, and `project.issues`, `project.pulls` and `project.issue.card`): the checkout has no `origin` on github.com, strata-core has no token or GitHub refused it, the rate limit is used up, or GitHub could not be reached. The message says which, for the orchestrator; `data.reason` says which for a UI: `no_origin`, `not_github`, `no_token`, `refused`, `no_access`, `read_only` (the token can read the repository but GitHub refused a write: it needs write access to issues and pull requests, e.g. `gh auth refresh -s repo`), `rate_limited` (with `data.until`, when it resets in unix milliseconds, if GitHub said), `unreachable` or `other`. |
| -32007 | The shell could not show what was asked for: no strata shell said it showed the [share picker](#sharing-the-screen) or a [Hyprland dialog](#hyprlands-dialogs) in time, or another share is being picked. |

Codes -32000 to -32099 are strata's; new ones are added here.

## Methods

Methods are named `<feature>.<verb>`. Params are objects; unknown fields are rejected, so a typo fails instead of being ignored.

### `core.ping`

No params. Returns `{"version": "0.1.0", "protocol": 1}`.

### `state.get`

Params: `{"parts"?: [string]}`. Returns a snapshot, `{"seq": int, "state": {<part>: <value>, ...}}`, of all parts or only those named.

### `state.subscribe`

Params: `{"parts"?: [string]}`. Returns the same snapshot as `state.get`; after the response, the connection receives a notification for every change to a subscribed part (see [State stream](#state-stream)). Subscribing again on the same connection replaces the subscription (and its part filter).

### `state.unsubscribe`

No params. Ends the connection's subscription. Returns `null`. Closing the connection does the same.

### `project.open`

Params: exactly one of

- `{"path": "/abs/dir"}`: a directory inside the project. The project is the nearest ancestor containing `.git` (or the directory itself outside a repository). Created on first use. Relative paths are refused: the daemon does not share the caller's working directory.
- `{"project": <key>}`: an existing project, where a key is its id (number or numeric string), path, workspace name or display name.

Shows the project's hidden windows, switches to its workspace, and starts every saved terminal that has no window (after a reboot, all of them). With more than one monitor: a project shown or open on another monitor is shown there and focus goes to it, without moving it; a closed one opens on the focused monitor, which becomes [its monitor](#monitors). A project other than Home with no terminals and no windows (none on its workspace, none hidden, none on their way) opens with its [first-open list](#projectfirstopen): by default its agent window, which strata-core asks the shell for with the [`agent.window.open` event](#events) once the project is published; else a terminal at its root, or programs started there. Not when `"terminal": false` is given (with either form): the agent window opens its project so, to be the only window on an empty workspace. Opening it again before what it opened with maps starts nothing more.

Returns `{"project": Project, "shown": int, "launched": int, "agents": bool}`: windows brought back, terminals and programs started, and whether the agent window was asked for.

### `project.close`

Params: `{"project"?: <key>}`, defaulting to the project on the focused workspace. Hides every window on the project's workspace (nothing is closed or killed) and, if that workspace was focused, switches to the project the focused monitor showed before it, else the most recently opened project still open on that monitor, else Home there. Returns the `Project`.

Errors with -32001 when no key is given and the focused workspace is not a project's, and with -32602 for Home, which cannot be closed.

### `project.list`

No params. Returns `[Project]`, most recently opened first.

### `project.previous`

No params. Switches the focused monitor back to the project it showed before (Home included), skipping projects closed or moved to another monitor since. Each monitor has its own history, kept in memory. Returns what `project.open` returns, or `null` when the monitor has shown no other project. `strata project previous` calls it (`Mod+Tab`).

### `project.moveToMonitor`

Params: `{"project"?: <key>, "monitor"?: string}`. Moves a project (default: the focused one) to a monitor by name (`"DP-2"`; default: the monitor after the one the project is on, in Hyprland's id order, wrapping), shows it there with focus, and makes that [its monitor](#monitors). If it was shown where it was, that monitor shows its previous project. A closed project (or an open one with no windows) is opened on the target. With one monitor and no `monitor`, nothing moves. Returns the `Project`. -32602 for Home, which every monitor has its own of; -32001 for an unknown project or monitor. `strata project move` calls it (`Mod+O`), and the palette's Shift+Enter on a project calls it with the focused monitor.

### `project.defaultMode`

Params: `{"project": <key>, "mode": string | null}`. Sets the permission mode new hosted sessions in the project start in when none is picked for them ([agents.md](agents.md#a-projects-default-mode)): `default` (ask), `acceptEdits`, `plan`, `auto` or `dontAsk`; `null` (or `"none"`) clears it, leaving it to Claude Code's settings. `bypassPermissions` is refused (-32602): bypass is confirmed for each agent (`agent.spawn`'s `confirm`), never a default. So is an unknown mode; -32001 for an unknown project. Stored (`projects.default_permission_mode`) and published in the `projects` part. Sessions that exist already keep their own mode. Returns the `Project`.

### `project.defaultModel`

Params: `{"project": <key>, "model": string | null}`. Sets the model new hosted sessions in the project start on when none is picked for them ([agents.md](agents.md#a-projects-default-model)): an alias Claude Code takes (`sonnet`, `opus[1m]`) or a full id (`claude-opus-5-5`), as `agent.model` takes it. `null`, `"default"` or `"none"` clears it, leaving it to Claude Code's settings. -32602 for a value that is not a model name, and -32001 for an unknown project. It is stored (`projects.default_model`) and published in the `projects` part. Sessions that exist already keep their own model. Returns the `Project`.

### `project.firstOpen`

Params: `{"project": <key>, "firstOpen": [Opener] | null}`. Sets what the project opens with when it opens with nothing in it (see [`project.open`](#projectopen)), in order. An `Opener` is `"agents"` (its agent window), `"terminal"` (a terminal at its root) or `{"app": "<desktop id>"}` (an installed app, without `.desktop`: strata-core reads its desktop entry when the project opens and starts its `Exec` in the project's root, as `app.launch` does, in the terminal for `Terminal=true`; one no longer installed is skipped). `[]` opens nothing; `null` clears it, so `projects.firstOpen` in the daemon's config decides (the `core` part's `firstOpen`, `["agents"]` by default). The config also takes `{"command": [program, args...]}`, a program started in the root through the terminal launcher's scope, not in a terminal; a project's own list does not. -32602 for more than 8, an opener listed twice, an app that is not a desktop id, a `command`, or Home, which opens with nothing; -32001 for an unknown project. Stored (`projects.first_open`) and published in the `projects` part. Returns the `Project`. The palette's "<project> opens with…" and `strata project first-open` call it.

### `project.approve`

Params: `{"project": <key>, "pullRequest": bool | null, "codeReview": bool | null}`. Sets whether approving a design in the project (`approvePlan` on its `ExitPlanMode` request, [`agent.request.answer`](#hosted-agents)) asks the agent to open a pull request, and to start code review, after implementing it. Both are set at once; `null` (or absent) clears one, so `design.approve` in the daemon's config decides, and without that, whether the project's checkout has its `origin` on github.com. -32602 for Home, which has no agents; -32001 for an unknown project. Stored (`projects.approve_pull_request`, `projects.approve_code_review`) and published in the `projects` part (`approvePullRequest`, `approveCodeReview`). Returns the `Project`. The palette's "Approving a design in *project*: …" rows and `strata project approve` call it.

### `project.rename`

Params: `{"project": <key>, "name": string}`. Gives the project a new display name, cleaned as a session title is (one line of plain text, at most 60 characters). Only the name changes: the workspace, and with it the windows, saved terminals, scratch terminal and agents, stays as it is. Published in the `projects` part; agents and notifications show the new name from then on. -32602 for Home (always "Home"), for a name that is empty once cleaned, is a number (it would read as an id), or is another project's name, workspace or path; -32001 for an unknown project. Returns the `Project`. `strata project rename` calls it, as does the palette's "Rename …".

### `project.forget`

Params: `{"project": <key>}`. Deletes a project strata no longer needs, such as one whose repository moved or is gone, with everything kept for it: its saved terminals, "always allow" rules, intake conversation, ideas and their archive, and its agents' briefs and transcripts. Nothing on disk is touched, and the repository (if it is still there) becomes a new project, with a new id, the next time it is opened. Its id is never given to another project, so notification history, focus mode, spend and focused time (`project.time`, under its old name) that name it are never taken for a new one's. Only a project with nothing left in it is forgotten: -32602 for Home, and for a project that is open, still has windows (hidden ones included) or its scratch terminal, or has agents in the `agents` part, with a message saying which; -32001 for an unknown project. Returns the `Project` as it was. `strata project forget` calls it, as does the palette's "Forget …" (a second `Enter`).

### `project.time`

Params: `{"since"?: "YYYY-MM-DD"}`, the first day to count (local time), by default this week's Monday. Returns how long each project had focus from then until now ([usage.md](usage.md#time-per-project)), the running stretch included:

```json
{"since": "2026-12-21", "dates": ["2026-12-21", "2026-12-22", "2026-12-23"], "seconds": 35100,
 "projects": [{"project": 1, "projectName": "strata", "seconds": 34620,
               "days": {"2026-12-21": 15000, "2026-12-22": 14100, "2026-12-23": 5520}},
              {"project": null, "projectName": null, "seconds": 480, "days": {"2026-12-23": 480}}]}
```

`dates` is every day from `since` to today, starting no earlier than the first day anything was recorded (or this week's Monday, if earlier), so a far-off `since` lists no empty years. `projects` is most time first; `projectName` is the name the project had when it last had focus. `project: null` with no `projectName` is time on a workspace no project owns; with one, a project since deleted (its time is kept apart, never given to a new project that gets its id). `days` lists only days with time. Stored by project and local day (`project_time`, in milliseconds); a stretch is written at least once a minute, each piece to the day it ends on. -32602 for a `since` that is not a date. `strata project time` calls it.

### `window.list`

No params. Returns every mapped Hyprland window:

```json
{"address": "0x5c2e12c94360", "class": "Alacritty", "title": "~/src/strata", "workspace": "strata", "pid": 33558, "project": 1}
```

`project` is the id of the project whose workspace (visible or hidden) holds the window, or `null`. [Scratch terminals](#scratchtoggle) are left out.

### `window.focus`

Params: `{"address": "0x..."}`. Focuses the window. If it belongs to a closed project, the project is opened first. A scratch terminal is shown (its project opened first, any other shown scratch hidden) rather than focused in hiding, so an agent in one can be jumped to. Returns `null`.

### `window.moveToMonitor`

Params: `{"address"?: "0x...", "monitor"?: string}`. Moves a window (default: the focused one) to the workspace shown on a monitor (default: the one after the window's own), silently: focus stays where it was. Returns `{"moved": bool}`, false with one monitor. `strata window move-monitor` calls it (`Mod+Shift+O`).

### `window.toPrevious`

Params: `{"address"?: "0x..."}`. Moves a window (default: the focused one) to the project the focused monitor showed before (as `project.previous`), switches there and focuses it. Returns `{"moved": bool}`, false when there is no previous project. `strata window to-previous` calls it (`Mod+Shift+Tab`).

### `scratch.toggle`

No params. The scratch terminal ([usage.md](usage.md#scratch-terminal)): a terminal window of the class `scratch.class` (`strata-scratch`), one per project plus one shared by everything outside a project, hidden on `special:strata-scratch`. If a scratch is shown, hides it. Otherwise shows the one for where the user is: the focused project's, or the shared one when the focused workspace is no project's or a special workspace (comms, research) is shown over it. Showing moves it to the focused workspace (or that special workspace) and focuses it; one that does not exist yet is started (`terminal.launcher`, `terminal.command`, `--class`, `-T strata-scratch:<workspace>`, `--working-directory` the project root or `$HOME`, then `scratch.args`), and a second toggle before it maps starts no other. Returns `{"shown": bool, "project": int | null, "started": bool}`. A shown scratch is hidden again as soon as its workspace is no longer in front (a workspace or project switch, a special workspace opening over it or closing under it, its project closing). Nothing is saved: after a reboot the first toggle starts a fresh one. `strata scratch toggle` calls it.

### `scratch.hide`

No params. Hides the shown scratch terminal, if any (the shell's click outside it, and the palette, inbox, notification centre or a toast reply opening). Returns `null`.

### `scratch.reveal`

Params: `{"pid": int}`. Shows the scratch terminal `pid` runs in (the scratch's terminal is an ancestor within 8 generations), opening its project first, as `window.focus` on it does. A project's scratch is shown on its project's workspace, closing a space (comms, research) shown over it; the shared one is shown over the space. Returns `{"shown": bool}`: `false`, with nothing changed, when the process is in no scratch. The inbox's "go to project" calls it with a terminal agent's pid, and an agent notification's `default` action does the same in strata-core, so jumping to an agent in a hidden scratch shows it. A notification from a process in a scratch (`notify-send` after a build) belongs to the scratch's project.

### Notifications

How notifications are routed (toast or history), and what "open" and "unread" mean, is under the [`notifications` part](#parts). Ids are the ones the D-Bus server hands out.

- **`notifications.dismiss`** `{"id": int}`: the user dismissed it (× on a toast or in the notification centre). Hides its toast, closes it (the sender gets `NotificationClosed`, reason 2) and deletes it from the history. Returns `null`; -32001 for an id that is neither open nor in the history.
- **`notifications.remove`** `{"id": int}`: the same as `dismiss` (its older name).
- **`notifications.invoke`** `{"id": int, "action": string}`: the user picked an action (`"default"` for a click on the notification). The sender gets `ActionInvoked`; the notification is closed and deleted from the history, unless it is resident (then it stays open, and is marked read). -32001 if it is no longer open, -32602 for an action it does not offer.
- **`notifications.reply`** `{"id": int, "text": string}`: an inline reply (the sender gets `NotificationReplied`), then as `dismiss`. -32602 if the notification takes no reply.
- **`notifications.markRead`** `{"id"?: int, "until"?: int}`: marks one notification read, or every one whose `time` is at most `until` (unix milliseconds), or every one when both are absent; not both. The notification centre calls it with `until` as it closes: the newest `time` it showed while the session was unlocked, so what arrived or was replaced after stays unread. Returns `{"changed": int}`.
- **`notifications.hold`** `{"id": int, "held": bool}`: the pointer is on a toast (`true`) or left it (`false`). While held its timeout stands still, for at most 5 minutes (in case the client goes away mid-hover); released, it runs on from where it stopped, for at least 1.5 s. A replacement that arrives while held stays held. No-op for sticky toasts. Returns `null`; -32001 if no toast with that id is up.
- **`notifications.focus`** `{"project"?: <key>, "enabled"?: bool, "minutes"?: int}`: turns focus mode on or off for a project (a key as for `project.open`; default the focused project), or toggles it when `enabled` and `minutes` are absent. With `minutes` (1 to 10080, a week) it turns on for that long, starting the clock again if it was on, and then off by itself when the wall clock reaches the end (checked at least once a minute, so a suspend does not stretch it; one that ran out while strata-core was down is off when it starts). Without `minutes`, focus mode that turns on, or stays on, has no end. Returns `{"project": "<id>", "enabled": bool, "until": int | null}`, `until` in unix ms. -32001 when there is no such project, or no key and the focused workspace is not a project's; -32602 for `minutes` out of range or with `enabled: false`.
- **`notifications.rule`** `{"app": string, "rule": "mute" | "noToasts" | "silent" | null}`: sets an app's rule (see the router table below), or clears it for `null`, for notifications that arrive from then on. `app` is matched case-insensitively; setting one replaces its rule and the name it is kept under. Kept in the database. Returns `{"app", "rule"}`. -32602 for an empty `app`, an unknown rule, or an app the daemon config gives a rule (`notifications.mute`, `notifications.noToasts`, `notifications.silent`: `programs.strata.notifications`), which only the config changes.
- **`notifications.rules`**: no params. Every app rule, as the part's `rules`.
- **`notifications.endSharing`**: no params. Counts every screen share as ended, so toasts show again: for a share whose stop Hyprland never reported (the capturing app died). Returns `{"sharing": false}`.
- **`notifications.list`** `{"limit"?: int}`: history entries (as in the part), newest first; the part only carries the newest 50, the database keeps 500.
- **`notifications.clear`** `{"app"?: string, "group"?: string}`: deletes the history and closes every open notification; with `app`, only the notifications whose `app` is exactly that; with `group`, only those in that notification-centre group (a history entry's `group`: the centre's per-group Clear). Not both (-32602). Returns `{"removed": int}`: the history entries deleted.

### Attention

- **`attention.counts`**: no params. Returns `{"unread": int, "agentsRunning": int, "agentsWaiting": int, "badgedApps": int, "urgentApps": int}`: the `notifications` part's `unread`, how many agents are `running` and `needs_permission` or `waiting_input`, and how many apps have a badge shown and how many pulse (urgent and approved; [App badges](#app-badges)). Numbers only, by design: it is what the lock screen shows, and the lock never subscribes to the state stream, whose parts and events carry content. A missing feature counts as zero.

What the daemon joins together (`crates/strata-core/src/attention/`):

- **Agents to notifications.** An agent watched through hooks that starts waiting for the user gets one notification (source `agent`, app `<project name> agents`, or `Agents` outside every project (`project <id> agents` in a project whose name is not known yet), summary "<name> needs permission" or "<name> is waiting for input", body the detail, `project` the agent's), routed like any other. A new prompt from the same agent replaces it in place; the agent moving on, or being forgotten, withdraws it (closed, and deleted from the history). Its `default` action ("Show", for agents in a project and for terminal agents with a known process) shows the [scratch terminal](#scratchreveal) the agent runs in, if it runs in one, and otherwise opens the project. Dismissing it silences that prompt until the agent next starts waiting.
- **Hosted agents' requests to notifications.** A hosted agent with permission requests or questions pending (the `agentRequests` part) gets one notification (source `agent`, app `<project name> agents`, or `Agents` outside every project, `request` true, no timeout, resident), withdrawn when its last request is answered anywhere. A design request does not count: the plan's notification stands for it (an agent opens a design only in plan mode). Summary "<name> wants to run Bash" / "<name> wants to use <tool>", "<name> has a question", "<name> has a plan for you", or "<name>: <n> requests" when it has several (the body then shows the oldest). The body is the request's command, path, URL or question, as plain text. Actions: `default` (opens the agent window on the session, `agent.window.open`); for a permission request, `allow:<id>` and `deny:<id>`; for a plan, `deny:<id>` (Keep planning) and `open`, never `allow:`; or, when the input is not shown whole (cut short, long, or a tool whose input is not spelled out), `deny:<id>` and `open`. "Always allow" is never offered. strata-core itself answers `allow:`/`deny:` through `agent.request.answer`, and ignores an `allow:` for any request the toast did not offer Allow for. See [agents.md](agents.md#toasts). Hosted agents get no notification from the previous item.
- **Comms.** A notification whose `desktopEntry` or `app` names one of the comms window classes (the daemon config's `comms.classes`, from `programs.strata.spaces.comms.classes`; compared case-insensitively, also without a `.desktop` or `-desktop` suffix or a reverse-DNS prefix) lists a `default` action even if its sender offered none (with an empty label). Invoking it shows `special:comms` (unless it is already shown) and focuses that app's window. The sender hears `ActionInvoked` only if it offered `default` itself.
- **Unlock summary.** When the session unlocks, the router shows one transient toast (source `system`, app `strata`) such as "3 notifications, 1 agent waiting": the notifications that arrived while locked and are still unread (agents aside, and apps set to `noToasts`, which never cause a toast; muted ones arrive read), and the agents waiting now. Nothing to say, no toast. It is routed like any normal notification, so focus mode drops it.
- **Screen sharing.** Hyprland's `screencast>>STATE,OWNER` events (one start and one stop per capturing client) set the `notifications` part's `sharing` while any share runs. Hyprland cannot be asked whether a share runs, so doubt hides toasts: the event socket dropping and coming back keeps the count, and only connecting to another Hyprland instance (a new socket directory) ends every share. A stop that never comes keeps `sharing` on until `notifications.endSharing`. A share already running when strata-core starts is not seen. See the router table above.
- **Battery warnings.** From UPower's display device on the system bus, while on battery (state discharging, empty or pending discharge): at or below the daemon config's `battery.low` (20) one notification (source `system`, app `Battery`, summary "Battery low", body "<n>% left.", normal urgency), and at or below `battery.critical` (10) a critical one, "Battery critical", replacing it in place. Each at most once per discharge; charging, full or pending charge ends the discharge and withdraws the warning, while an unknown state or a missing battery ends nothing (it only calls off a pending critical action). A threshold of 0 is off. With `battery.criticalAction` `suspend` or `hibernate`, strata-core calls logind's `Suspend` or `Hibernate` 60 s after the critical warning if the last reading is still on battery at or below `battery.critical`. Without UPower, no warnings.
### Screenshots

- **`screenshot.take`**: params `{"target": "region" | "screen" | "window"}`. Starts a capture with grimblast (`area` with `--freeze`, `output`, `active`) and returns `{}` at once: picking a region takes as long as the user likes. -32602 while another capture is under way. `strata screenshot <target>` calls it; the `screenshot-*` binds run that. A portal screenshot ([design.md](design.md#portals)) takes the same capture, and counts as one under way, but shows no notification: the app gets the file.

The capture goes to `$XDG_RUNTIME_DIR/strata/screenshots` (mode 0700) as `Screenshot <local time>.png`, and nothing goes on the clipboard. Then one notification (source `system`, app `Screenshots`, `project` the focused one, so focus mode lets it toast, summary "Screenshot taken", `image` the file) with the actions `agent` ("Send to agent", only when a project was focused), `pick` ("Send to…"), `save` and `copy`. When the capture last sent went to an app's [share target](external-share.md) (#574), and that target is still listed and takes the capture, `share-last` ("Send to <App>") takes `agent`'s place. A cancelled pick shows nothing; a failed one a notification saying why. strata-core keeps each notification's file itself: an action names only its key, and the picker only the notification's id, never a path.

- `agent`: stages the file as an image [attachment](#attachments) (its caps hold: over 3.75 MiB it is staged `oversize`, for the chip to ask whether to scale it down) and opens the focused project's agent window (else the project focused when it was taken) with it, as the [`agent.window.open` event](#events) with `attachments`. The temporary file stays until logout, since the staged copy can still go before a prompt carries it.
- `pick`: the user picks the agent. The notification closes (as any action closes it) and the file waits in strata-core under the notification's id, announced as the [`screenshot.pick` event](#events). The shell's palette lists the agents, and answers with `screenshot.send` or `screenshot.cancel` (below). A second `pick` while one waits offers the first one's notification again.
- `share-last`: offers the file to the share target last used, as `screenshot.share` does.
- `save`: copies it into the daemon config's `screenshots.dir` (made if missing), under its own name or, when that is taken, `… (2).png` and so on (each opened with `O_EXCL`, so nothing is overwritten), and removes the temporary file. Then a notification "Screenshot saved", body the path, with `open` (xdg-open) and `folder` (`org.freedesktop.FileManager1.ShowItems`, else xdg-open on the folder).
- `copy`: `wl-copy --type image/png` (in its own scope, so the clipboard outlives a restart of strata-core), then removes the temporary file.

A failed action brings a notification with the reason that offers `pick`, `save` and `copy` again (and `agent`, after a failed Save or Copy in a project). A notification dismissed or left alone leaves the file until logout.

- **`screenshot.send`**: params exactly one of `{"shot": int, "agent": string}` (a hosted agent's session, in its project's window) or `{"shot": int, "project": int}` (a project's window, on whatever tab it shows). `shot` is the id of a notification whose `pick` was invoked and that waits for an answer. Stages the file and opens the window with it, as `agent` above. Returns `null`. -32001 for a shot that is not waiting (never picked, sent or cancelled already); -32602 without exactly one target. A refused send (an unknown agent or project, an agent in a terminal or an intake conversation, an image too big to stage) returns the reason and brings the notification back with it, as a failed action does.
- **`screenshot.share`**: params `{"shot": int, "app": string, "target": string}`: the picker chose an app's [share target](external-share.md) (#574), one of the [`sendto` part](#parts)'s. Offers the file to the app (`Offered`, then a read-only descriptor on `Take`). Returns `{"opens": bool, "appName": string, "label": string}`; for a target that `opens`, the [`sendto.opened` event](#events) has asked the palette to wait for the app's view. Once the app says it was sent, the shot is done with; cancelled, failed, unanswered or closed, the notification comes back (a new id), saying why. -32001 for a shot that is not waiting, or a target that is not listed; -32602 for a target that is disabled, does not take the capture, or whose app has 4 shares out. Each refusal brings the notification back with the reason.
- **`screenshot.cancel`**: params `{"shot": int}`. The picker closed without a choice: the "Screenshot taken" notification is shown again (a new id) for the same file. Returns `null`; -32001 for a shot that is not waiting.

A stopped [screen recording](#screen-recordings) is offered by the same notification, with the same actions and methods, told apart by app `Recordings`, no `image`, and summary "Recording, 0:42". Its file is `Recording <local time>.mp4` in `$XDG_RUNTIME_DIR/strata/recordings`. `agent` (and `screenshot.send`) stages it as a `file` [attachment](#attachments), sent as its path and size: an agent cannot watch a video. `save` copies it into the daemon config's `recordings.dir` (unset: `~/Videos/Recordings`), the summary then "Recording saved". `copy` puts `text/uri-list` (the file's `file://` URI) on the clipboard and keeps the file, which the clipboard names, until logout.

### Screen recordings

gpu-screen-recorder (`-w portal`, the daemon config's `recordings.recorder`) records through the ScreenCast portal, so xdph runs `strata share-picker` and the user picks what to record in the share picker (see [Sharing the screen](#sharing-the-screen)). One recording at a time. Its sound (`audio`) is `"none"`, `"mic"` (gpu-screen-recorder's `default_input`), `"system"` (`default_output`) or `"both"`, mixed into one track; it is given to the recorder as it starts, before the pick. A muted mic records silence.

- **`recording.start`**: params `{"audio"?: string}`, default the daemon config's `recordings.audio`. Starts the recorder and returns `{}` at once; its pick follows as a [`share.pick`](#sharing-the-screen) marked `recording`. Closing the picker cancels the recording, and its file is removed. A notification (app `Recordings`) says why when it fails: the recorder cannot start or exits before the pick, no shell shows the picker, or the pick does not start within 20 seconds (xdph runs its own picker: `sharePicker.enable` is off, or xdph has not read strata's config since login). A cancelled pick shows nothing. Nothing starts, with a notification saying so, when `$XDG_RUNTIME_DIR` already has less than 256 MiB free. -32602 while a recording is picked for, runs or is being finished. Registered only when the daemon config's `recordings.enable` is on (the module sets it to `sharePicker.enable`).
- **`recording.stop`**: params `{}`. Sends gpu-screen-recorder SIGINT, which finishes the file (killed after 10 seconds), then offers it (see [Screenshots](#screenshots)) once Hyprland has said the screencast ended, or after 2 seconds: a notification posted while it is counted goes to the history. While the pick is up, it cancels the recording instead, and the picker closes (xdph hears the share was cancelled). Returns `{}`; -32001 when nothing records.
- **`recording.toggle`**: params `{"audio"?: string}`, for a start. `recording.start` when nothing records, else `recording.stop`. Returns `{"recording": bool}`, whether one now starts. `strata record` calls it (`strata record start | stop` the others; `--audio` gives `audio`).

A recording also stops at `recordings.maxMinutes` (default 30), or when its directory's filesystem has less than 256 MiB free. Its notification then says so in the body. A recorder that exits by itself has what it wrote offered, with what it said.

### Sharing the screen

xdg-desktop-portal-hyprland (xdph) captures; when an app asks to share, it runs its picker program, which the home-manager module sets to `strata share-picker` (`screencopy:custom_picker_binary`). That command passes xdph's lists here and prints the answer on its stdout, for xdph. The formats are xdph 1.5.0's (see `crates/strata-core/src/share.rs`).

The pick that comes while a recording waits for one (from `recording.start` until its pick starts, at most 20 seconds) is the recording's: its event has `"recording": true`, `allowToken` false and no `requester`, `remember` is ignored (no restore token: the next recording asks again), and its choice goes to the recorder, not to the `capture` part's share targets. xdph does not say which app asks, so an app's share asked for in that moment, before gpu-screen-recorder asks, is taken for the recording's: the user still chooses, and the app gets what was chosen, without a restore token.

- **`share.pick`**: params `{"outputs": string, "windows": string, "workspaces": string, "allowToken": bool}`: xdph's `XDPH_OUTPUT_SHARING_LIST`, `XDPH_WINDOW_SHARING_LIST` and `XDPH_WORKSPACE_SHARING_LIST_V3` as given, and whether it passed `--allow-token`. Announces the [`share.pick` event](#events) and **answers only once the user has chosen**: `{"selection": string | null}`, the line for xdph (`[SELECTION]` then `r` when "don't ask again" was on, `/`, and `screen:NAME`, `window:HANDLE`, `workspace-id:ID` or `region:OUTPUT@x,y,w,h`), or `null` when the share was cancelled. -32007 when no shell answers `share.shown` within 2 seconds, or while another share is being picked. The caller disconnecting ends the pick (announced as `share.closed`).
- **`share.shown`**: params `{"id": int}`. The shell shows pick `id`. Returns `null`; -32001 for a pick that is not waiting.
- **`share.choose`**: params `{"id": int, "remember"?: bool, "keys"?: bool}` and exactly one of `"screen": string`, `"window": int` (xdph's handle), `"workspace": int` (xdph's workspace id) or `"region": true`. The target must be one the pick offered. A region is drawn with slurp (the daemon config's `share.slurp`) once the palette has had time to close; Esc there, or a region on a monitor xdph did not offer, cancels the share. `remember` lets xdph give the app a restore token. `keys` (the Keys chip) shows the keys pressed while the share runs, in the [`keys` part](#parts): for a screen, a project or a region, never a window, and only when the event offered it. Returns `null`; -32001 for a pick that is not waiting or already answered, -32602 for no target, two, or one not offered.
- **`share.cancel`**: params `{"id": int}`. The picker closed without a choice; the share is cancelled. Returns `null`; -32001 for a pick that is not waiting or already answered.

### Hyprland's dialogs

Hyprland asks the user things (an app not responding, a permission) by running `hyprland-dialog --title T --text D --buttons "A;B"` and reading the chosen button's label from its stdout. The home-manager module puts a `hyprland-dialog` first on Hyprland's `PATH` that runs `strata dialog`, which calls this and prints the label. Whenever the call fails, `strata dialog` runs the real hyprland-dialog with the same arguments instead (see `crates/strata/src/dialog.rs`).

- **`dialog.ask`**: params `{"title": string, "appTitle"?: string, "text": string, "buttons": [string]}`, hyprland-dialog's arguments (`text` with its line breaks; `buttons` split on `;`). Lists a [`hyprland` dialog](#portals) in the `portalDialogs` part, sends the caller a `dialog.shown` notification (no params) once a shell takes it (`portal.dialog.shown`: on screen, or waiting its turn behind another card or the lock), and **answers only once the user has chosen**: `{"label": string | null}`, the chosen button's label as given, or `null` when the card was closed without one. -32007 when no shell takes it within 2 seconds, also after `dialog.shown` when the shell that took it disconnected and none takes it within 2 seconds after; -32602 with no buttons. The caller disconnecting (Hyprland kills the dialog with SIGKILL when the window recovers) takes the dialog down.

### Portals

strata-core's portal backend ([design.md](design.md#portals)) asks the user through the shell: each dialog is in the [`portalDialogs` part](#parts) from the call until it is answered or the call ends.

- **`portal.dialog.shown`**: params `{"id": int}`. The calling client takes dialog `id`: it shows it, or holds it back (waiting its turn behind another card, under the lock, while the palette is in use). What draws the dialog sends it (the portal card, the palette), so a card that failed to load takes nothing. A dialog stays taken only while a client that took it is connected: a dialog no client has taken within 2 seconds is answered 2, and so is one whose last such client disconnected and that no client takes within 2 seconds after (a shell that crashed and came back takes it again). Taking it twice changes nothing. Returns `null`; -32001 for a dialog that is not listed.
- **`portal.dialog.visible`**: params `{"id": int, "visible": bool}`. The calling client has dialog `id`'s card on screen, or no longer (behind another card, or the screen locked). Visible before `shown` counts as `shown`; going out of sight leaves the dialog taken. Returns `null`; -32001 for a dialog that is not listed.
- **`portal.dialog.answer`**: params `{"id": int, "response": 0 | 1 | 2, "results"?: object}`. Answers dialog `id`: 0 done (with the kind's `results`), 1 cancelled by the user, 2 anything else (a shell that does not know the dialog's `kind` answers 2 at once, without `shown`). Returns `{"answered": bool}`: false when it was answered already or is gone, since the first answer wins. -32602 for another `response`.

The kinds of dialog, each with its `body` and its `results` on a 0 answer:

- **`access`** (the Access portal, #291: "may this app…?", the camera's among others): `body` is `{"title": string, "subtitle": string, "body": string, "grantLabel": string, "denyLabel": string, "icon": string, "modal": bool, "choices": [{"id": string, "label": string, "options": [{"id": string, "label": string}], "initial": string}], "advisory": bool}`, all plain text but `advisory`. A choice with no `options` is a checkbox, valued `"true"` or `"false"`; one with options takes one of their ids. `initial` is always a value the choice allows. Answer 0 to grant, 1 to deny, with `results` `{"choices": {id: value, …}}`. A choice left out, or given a value it does not allow, keeps `initial`; an id the dialog did not send is ignored. The app gets every choice back (`choices`, `a(ss)`). `advisory` is true when a denial does not bind the app, which is not known to run in a sandbox ([App permissions](permissions.md#what-a-no-is-worth)); the card then says "Not enforced if denied". It is false on the cards for what is strata's own to give (tiles, palette commands, badges, share targets).

- **`shortcuts`** (GlobalShortcuts, #293: an app asks for keys that work everywhere; shown on the same card): `body` is `{"persistent": bool, "shortcuts": [{"id": string, "description": string, "preferred": string, "key": string, "display": string, "problem"?: "taken" | "bare" | "modifier" | "unreadable", "takenBy"?: string}]}`. Only the shortcuts the app was not allowed before are listed. `key` is the preferred key as a Hyprland combo (`"CTRL + SHIFT + M"`, `""` for none), `display` as people read it (`"Ctrl+Shift+M"`); `problem` says why the app cannot have it: `taken` by a bind (`takenBy`: a keymap bind's name, `"<app>: <description>"` for another app's shortcut, or a hand-written bind's description), `bare` (a key that types, without Ctrl, Alt or Super), `modifier` or `unreadable`. `persistent` is false for an app with no id, whose shortcuts last only for its session. `description`, `preferred` and `id` come from the app: plain text. Answer 0 with `results` `{"shortcuts": {id: combo, …}}`, the allowed ones (`""` for no key), or 1 to deny all. strata-core checks each key again; one that is taken or unreadable by then is allowed with no key.

- **`background`** (Background, #297: an app the frontend found running with no window; shown on the same card): `body` is `{"name": string}`, the app's display name from the frontend, plain text. Answer 0 with `results` `{"result": 0 | 1 | 2}`: 0 stops the app and forbids it from running in the background (the frontend stores "no" and kills the instance), 1 always allows it, 2 allows this instance only. Any other answer, or none, is 2.

- **`permissions`** ([Permissions1](external-permissions.md): an app asks for several permissions at once, strata's own, its overlay tiles' and the camera and screenshot portals'; shown on the same card): `body` is `{"title": string, "subtitle": string, "items": [{"id": string, "name": string, "lines": [string], "advisory": bool}], "granted": [{"id": string, "name": string, "by": "stored" | "nix"}]}`, all plain text. `items` are the grants to ask about, each with its own card's lines, and `advisory` as the `access` kind's; `granted` those the app has already, shown locked. An `id` is opaque to the shell: a tile's is `tiles:<tile-id>`. Answer 0 with `results` `{"answer": "allow", "allowed": [id, …]}` (the ticked rows; the others store nothing) or `{"answer": "deny"}` (every row), or 1 for Not now (nothing stored). A 0 of another shape is taken as Not now.

- **`hyprland`** (Hyprland's own dialogs, #456, asked with [`dialog.ask`](#hyprlands-dialogs); shown on the same card): `body` is `{"title": string, "appTitle": string, "text": string, "buttons": [string], "window": {"address": string, "class": string, "title": string, "pid": int} | null}`. `text` is Hyprland's, which may hold `<b>`, `<i>` and `<br/>`: show those, and the rest as plain text. `window` is set for a not-responding dialog, the window whose "title - class" the text holds (two buttons: Terminate, then Wait); `appId` is then its class. Answer 0 with `results` `{"button": int}`, the index of the chosen one in `buttons`, or 1 for none. Never 2: that is "not shown", and the real hyprland-dialog runs.

Apps running in the background are listed in the [`background` part](#parts) and stopped with:

- **`background.stop`**: params `{"instance": string}`, an instance in the part. Sends its processes SIGTERM, and SIGKILL to those left 5 seconds later; the row's `stopping` is true until then. It leaves the app's permission alone. Returns `{"stopping": bool}`, false when no process of the instance was found; -32001 for an instance the part doesn't list.
- **`appChooser`** (AppChooser, #294: the portal frontend cannot pick the app that opens a file or link; shown by the palette): `body` is `{"choices": [string], "lastChoice": string, "contentType": string, "typeLabel": string, "filename": string, "uri": string}`. `choices` are the desktop ids (without `.desktop`) the frontend suggests, in its order, and `lastChoice` the app chosen last time or the type's default (`""` for none). `contentType` is the type (`application/pdf`, `x-scheme-handler/zoommtg`), `typeLabel` what it is called, singular (`"PDF document"`, `"zoommtg link"`; the type itself when shared-mime-info does not name it); `filename` is the file's name (`""` for a link). `body` changes while the dialog waits when the frontend's suggestions do (`UpdateChoices`). Answer 0 with `results` `{"choice": string, "always"?: bool}`: any desktop id, suggested or not (`.desktop` is dropped; anything that cannot be a desktop id answers the call 2). With `always`, strata-core makes the app the type's default before answering: the frontend's permission store opens with it without asking again (for the asking app), and `~/.config/strata-mimeapps.list` names it the default for everything else. 1 when the user closes the palette.

- **`fileChooser`** (FileChooser, #299: an app's open or save dialog; shown by the palette): `body` is `{"method": "open" | "save" | "saveFiles", "title": string, "acceptLabel": string, "multiple": bool, "directory": bool, "filters": [{"name": string, "patterns": [string]}], "currentFilter": int | null, "choices": [{"id": string, "label": string, "options": [{"id": string, "label": string}], "initial": string}], "currentFolder": string | null, "currentName": string, "currentFile": string | null, "files": [string], "home": string}`, what the app asked: `acceptLabel` without its mnemonic (`_Upload` is `"Upload"`, `""` for none); `multiple` and `directory` are OpenFile's, `currentName` and `currentFile` SaveFile's and `files` (the names to save) SaveFiles'. `filters` are the app's, each pattern a glob (case-sensitive) or a MIME type; `currentFilter` indexes them (a current filter not in the app's list is added to it). `choices` are as the `access` kind's, a checkbox for none `options`. Paths are absolute (`null` when the app gave none, or one that is not UTF-8); `home` is `$HOME`, for `~`. Answer 0 with `results`: for `open`, `{"paths": [string]}` (one unless `multiple`, which holds for folders too; files, or folders for `directory`, that exist); for `save`, `{"path": string}` (a name in a folder that exists, never a folder; an existing file is replaced, so the shell asks first, with `portal.files.stat`); for `saveFiles`, `{"folder": string}` (each of `files` is saved in it). Each may add `"choices": {id: value}` (a value a choice does not allow is its initial one) and, for `open` and `save`, `"filter": int`. strata-core checks the answer, records the files as recent and replies with their `file://` URIs; an answer it refuses answers the call 2. 1 when the user closes the palette.

While a `fileChooser` dialog waits, the shell reads the disk for it with these (each -32001 for a dialog that is not a waiting file chooser, and -32602 for a path that is not absolute; `~` is `$HOME`). Names that are not UTF-8, or would not draw as they are (control, bidi or invisible characters), are left out.

- **`portal.files.list`**: params `{"dialog": int, "folder": string, "hidden"?: bool, "filter"?: int}`. The folder's entries, folders first then by name: `{"folder": string, "entries": [{"name": string, "dir": bool, "size": int | null, "modified": int, "image": bool}], "truncated": bool}`. `folder` is the one listed, without `.` and `..`; `modified` is unix milliseconds; `image` is a name Qt can preview. Names starting with `.` only with `hidden`; files the filter `filter` (an index into `filters`) does not allow are left out, and every file for a `directory` chooser. A link is what it points at; a broken one is left out. At most 5000 (`truncated`). -32603 when the folder cannot be read.
- **`portal.files.search`**: params `{"dialog": int, "root": string, "query": string, "filter"?: int, "limit"?: int}`. Matches for `query` anywhere in the git project at `root`, best first: `{"hits": [{"path": string, "name": string, "folder": string, "dir": bool, "positions": [int], "image": bool}]}`, `folder` relative to `root` and `positions` the matched characters of `name`. The project's files are its tracked ones, then untracked ones git does not ignore (as `agent.files` lists them), read once per dialog and root, at most 50 000; a `directory` chooser searches the folders they are in. Ranked as the palette ranks, with files chosen before first. `limit` defaults to 20, at most 50. Outside a repository, no hits.
- **`portal.files.recent`**: params `{"dialog": int, "root": string, "filter"?: int}`. For opening files only (otherwise both empty): `{"chosen": [file], "changed": [file]}`, each `{"path": string, "name": string, "folder": string, "size": int, "modified": int, "image": bool}`. `chosen` is at most 5 files chosen or saved through the chooser, most frecent first, whose closest project or hosted agent's worktree is `root` (palette frecency, kind `file`); `changed`, at most 3 more that `git status` in `root` lists as modified or untracked, changed in the last 24 hours, newest first. Both only files that still exist and pass the filter.
- **`portal.files.stat`**: params `{"dialog": int, "paths": [string]}`, at most 100. Whether each is there: `{"stats": [{"path": string, "exists": bool, "dir": bool, "size": int | null}]}`, `path` as given. A link is what it points at, and a broken one exists. What a save asks before it may replace a file: the listing leaves out what the filter, `hidden` and its cap leave out.

App shortcuts ([design.md](design.md#portals)) are listed in the [`appShortcuts` part](#parts) and managed with:

- **`shortcuts.list`**: no params. The `appShortcuts` part's value.
- **`shortcuts.remove`**: params `{"name": int}`, or `{"app": string, "id"?: string}` (without `id`, all of the app's; `""` is apps with no id). Unbinds them, forgets the approval, and sends `ShortcutsChanged` to the app's sessions: the app is asked again the next time it binds them. Returns `{"removed": int}`; -32001 when nothing matches.
- **`shortcuts.rebind`**: params `{"name": int, "key": string | null}` (or `app` and `id` for `name`). Gives the shortcut another key (a combo in either spelling, `"CTRL + ALT + P"` or `"CTRL+ALT+p"`), or none. Returns its row as in the part; -32602 for a key that cannot be a shortcut or is taken (the message says by what), -32001 for an unknown shortcut, -32002 when Hyprland is not there.
- **`shortcuts.check`**: params `{"key": string, "name"?: int}`. Whether the key could be the shortcut `name`'s (its own key is no conflict), or a new one's: `{"key": combo, "display": string}`, with `problem` and `takenBy` as in the dialog when it cannot. Changes nothing.
- **`shortcuts.capture`**: params `{"on": bool}`. Puts Hyprland in the `strata-capture` submap (no binds but Escape, which leaves it) while the shell takes a key, or back. strata-core leaves it on its own after 10 seconds, and then sends `shortcuts.captureEnded`. Returns `{}`; -32003 when Hyprland refuses.

They exist only with Hyprland's Lua config (strata-core's config `hyprland.dispatchSyntax` is `lua`, as the home-manager module sets it); otherwise -32601.

What apps were allowed or refused through the portals, in the frontend's permission store ([design.md](design.md#portals)), for the palette's Permissions mode:

- **`permissions.list`**: no params. Returns `{"grants": [Grant]}`, every app's entry in the tables strata lists, sorted by app id, the empty id last. A `Grant` is `{"table": string, "id": string, "app": string, "values": [string], "settable": bool, "ask": bool, "sandbox": "yes" | "no" | "unknown", "detail"?: {"kind": string, "name": string}, "label"?: string, "nix"?: true}`: `app` `""` is every host app the portal cannot identify; `sandbox` `yes` for an installed Flatpak or a Snap (a denial holds), `no` for a host app (it can go round one) and for `""`, `unknown` when neither or both are installed under that id ([permissions.md](permissions.md#what-a-no-is-worth)); `values` as stored (`["yes"]`, `["no"]`, `["ask"]`; a location's `[accuracy, unix seconds]`, an inhibit's kinds); `settable` when the table holds yes/no/ask, so it can be set to `no`; `ask` when the portal asks again on `ask`. The tables: `devices`, `screenshot`, `background`, `wallpaper`, `notifications`, `usb`, `gamemode`, `realtime`, `location`, `inhibit`, and the restore tokens of shares made without asking again, `screencast`, `remote-desktop` and `input-capture`: each id is a token, the app's value `["yes"]`, neither `settable` nor `ask`, so they can only be removed. `strata-tiles` holds external tiles' answers (#367; strata-core writes it): the id is `<app-id>/<tile-id>`, and `label` (from the id's data) the tile's label when it was answered. `strata-commands` holds apps' answers for palette commands (#523; strata-core writes it): the id is the app id, and `label` (from the id's data) the app's name. `strata-projects` holds apps' answers for reading the projects (#554, [Projects1](external-projects.md); strata-core writes it): one id, `projects`, an entry per app, with no label. `strata-share` holds apps' answers for their share targets (#574, [Share1](external-share.md)) the same way, under the one id `share`. A grant set in Nix (`programs.strata.permissions`, or a tile named in `overlay.tiles`) is listed with `"nix": true`, `["yes"]` or `["no"]`, not `settable`, in place of any stored entry. A tile's or an app's commands Nix grant is in no table; the portals' are in the store as strata-core wrote them. Neither can be set or removed. `detail` is what a token shares, read best effort from the backend's restore data (xdph's): `kind` `screen`, `window`, `workspace` or `region`, `name` the output, window class (`""` for a window without one) or workspace (a region's output). Absent when the data cannot be read and on every other table. -32603 when the store cannot be reached.
- **`permissions.set`**: params `{"table": string, "id": string, "app": string, "value": "no" | "ask"}`. Sets an existing entry (`SetPermission`). Never `yes`: allowing is the app's question to ask. Returns `{}`; -32602 for another value, a table strata does not list, a grant set in Nix, `no` where the table is not `settable` or `ask` where it does not `ask`; -32001 when the app has no entry there; -32603 when the store cannot be reached.
- **`permissions.remove`**: params `{"table": string, "id": string, "app": string}`. Deletes the app's entry (`DeletePermission`): it is asked again on its next request (for a restore token, its next share shows the picker; a share already running goes on). The frontend saves a screen cast's token again when its session closes; strata-core deletes a `screencast` token it removed again when that happens, for as long as it runs. Returns `{}`; -32602 (also for a grant set in Nix), -32001 and -32603 as for `set`.
- **`permissions.whoami`**: params `{"pid": int}` or `{"window": "0x…"}`, exactly one, the pid above 0. Looks up the id xdg-desktop-portal finds for a running app, in the portal's order; it only reads. Returns `{"pid": int, "kind": "flatpak" | "snap" | "host", "unit": string | null, "unitId": string | null, "desktopEntry": bool | null, "app": string | null, "nixKey": string | null, "window": null | {"address": string, "class": string, "x11": bool}}`: `unit` is the outermost unit under the user manager, whatever its name; `unitId` the id read from it, for host apps only, given even with no desktop entry; `desktopEntry` whether the portal can use `<unitId>.desktop`, null without a `unitId`; `app` the portal's id, `""` for a host app it cannot identify, null for a Snap; `nixKey` `app` when Nix takes it as a key; `x11` a window whose pid the app gave itself. An id an app registered itself is not looked for. -32602 for bad params, a process that cannot be looked into, a `.flatpak-info` with no app name, or an X11 window whose pid may be one inside a sandbox; -32001 for no such process or window, or a window with no pid; -32002 and -32003 when Hyprland cannot be asked. `strata permissions whoami` calls it.

A change reaches only the app's next request. The store's changes to those tables are announced as [`permissions.changed`](#events).

The Settings portal serves theme.json's `appearance`:

- **`theme.reload`**: no params. Reads theme.json's `appearance` again (the Settings portal's values) and emits `SettingChanged` for each key that changed. The home-manager switch calls it. Returns `{"changed": [key, …]}` (`color-scheme`, `accent-color`, `contrast`, `reduced-motion`); -32603 when the file cannot be read, leaving the values as they were.

### Polkit

strata-core's polkit authentication agent ([design.md](design.md#polkit)) asks for a password through the shell: each `BeginAuthentication` call from polkitd is a request in the [`polkit` part](#parts) until it ends. What the user types is sent with `polkit.respond` and goes to polkit's helper; it is never in the part, and never logged.

- **`polkit.shown`**: params `{"id": int}`. A shell shows request `id`, or holds it while the screen is locked or a portal card is up. A request no client says it shows within 2 seconds fails. Returns `null`; -32001 for a request that is not listed.
- **`polkit.visible`**: params `{"id": int, "visible": bool}`. The card has request `id` on screen, or no longer. polkit's helper (and so the PAM stack: a fingerprint reader, say) runs only while it is: a request held back never asks PAM for anything. Going out of sight ends the attempt under way without counting it; coming back starts a new one. Visible before `shown` counts as shown. Returns `null`; -32001 for a request that is not listed.
- **`polkit.respond`**: params `{"id": int, "text": string}`. The answer to the request's `prompt` (a password, a PIN). Taken only while `prompt` is set and `checking` is false; otherwise dropped. The text ends at its first newline. Returns `null`; -32001 for a request that is not listed, -32602 for params of another shape (the error never quotes them).
- **`polkit.identity`**: params `{"id": int, "uid": int}`. Authenticate as another of the request's `identities`: the attempt under way ends and one for that user starts, without counting as a failure. A uid the request does not list is ignored. Returns `null`; -32001 for a request that is not listed.
- **`polkit.cancel`**: params `{"id": int}`. The user dismissed the request: polkitd is answered `org.freedesktop.PolicyKit1.Error.Cancelled`. Returns `{"cancelled": bool}`, false when it is gone.

### Network secrets

strata-core's NetworkManager secret agent ([design.md](design.md#network-secrets)) asks for the secrets NetworkManager needs through the shell: each `GetSecrets` call is a request in the [`secrets` part](#parts) until it ends. What the user types is sent with `secrets.respond` and goes to NetworkManager, which stores it; it is never in the part, and never logged. A call from anyone but NetworkManager's bus name is refused, and one without NetworkManager's `ALLOW_INTERACTION` flag is answered `NoSecrets` at once: strata keeps no secrets.

- **`secrets.shown`**: params `{"id": int}`. A shell shows request `id`, or holds it (behind the lock, or another palette mode). A request no client says it shows within 2 seconds is answered `NoSecrets`. Returns `null`; -32001 for a request that is not listed.
- **`secrets.respond`**: params `{"id": int, "values": {key: string}}`, a value for each of the request's `fields`. One missing a field is dropped (the request stays up). Returns `null`; -32001 for a request that is not listed, -32602 for params of another shape (the error never quotes them).
- **`secrets.cancel`**: params `{"id": int}`. The user dismissed the request: NetworkManager is answered `UserCanceled`. Returns `{"cancelled": bool}`, false when it is gone.

### Wi-Fi

Joining a Wi-Fi network that is not saved (#432), in the [`wifi` part](#parts).

- **`wifi.join`**: params `{"ssid": string, "hidden"?: bool}`. Joins the network: a saved profile of that name is brought up; otherwise strata-core makes one from the strongest access point of that name (its security from the access point's flags; WPA personal for a `hidden` one no access point answers to), kept to this user (`connection.permissions`), with no secret, and asks NetworkManager to add it in memory and bring it up (`AddAndActivateConnection2`, `persist: memory`). NetworkManager asks its secret agents for the password. The profile is saved to disk once the connection is up, and deleted when it fails. One at a time. Returns `{"joining": true, "attempt": int}` once started; the join goes on in the part, and is over when the part's `attempt` is at least that and `joining` is `""` (the reply and the part's change can come in either order). -32602 for a name that is empty or over 32 bytes, -32603 while another join is under way. An enterprise (802.1x) network, one not in range, or a failure (`no password given`, `no answer`, `couldn't connect`, …) ends the join with that reason as its error.

### Bluetooth pairing

strata-core's BlueZ pairing agent ([design.md](design.md#bluetooth-pairing)) pairs a device the shell lists, and asks for what BlueZ wants through the shell: each agent request for that pairing is the [`bluetooth` part](#parts)'s `request` until it ends. A PIN or passkey the user types is sent with `bluetooth.respond`; it is never in the part, and never logged.

- **`bluetooth.pair`**: params `{"address": string}`. Pairs the device (`Device1.Pair()` on the agent's connection), then trusts and connects it. Held open until all of that is done, or the pairing fails. One at a time. Returns `{"paired": true, "connected": bool}` (`connected` false when the device paired but would not connect); -32603 when it failed, with what the palette's row says as the message ("Already pairing a device", "Already paired", "The device is gone", "Bluetooth is not available", "Cancelled", "Rejected by the device", …).
- **`bluetooth.shown`**: params `{"id": int}`. A shell shows request `id`. One that needs an answer and no client says it shows within 2 seconds is rejected. The pairing card does not say so while the screen is locked. Returns `null`; -32001 for a request that is not up.
- **`bluetooth.confirm`**: params `{"id": int}`. Yes to a `confirm` or `authorize` request. Returns `null`; -32001 for a request that is not up or is another kind.
- **`bluetooth.respond`**: params `{"id": int, "text": string}`. The PIN (`pin`: 1 to 16 characters) or passkey (`passkey`: up to 6 digits) typed for request `id`. Returns `null`; -32001 for a request that is not up or is another kind, -32602 for params of another shape or a value BlueZ would not take (the error says what is wanted, never what came; the request stays up).
- **`bluetooth.cancel`**: no params. The user called the pairing off: the request up is rejected and BlueZ is asked to stop pairing (`CancelPairing`). Returns `{"cancelled": bool}`, false when there was nothing to stop.

### Removable drives

strata-core follows udisks (#435) and lists the removable drives in the [`drives` part](#parts). These act on one, by its `id` there. Mount, eject and respond answer once udisks has. What became of each is also a notification (app `Drives`), so a shell can close as it calls. Each is -32603 with what went wrong as the message: "That drive is gone", "udisks is not available", "… is busy mounting", "… is in use", udisks' own words.

- **`drives.mount`**: params `{"id": string}`. Mounts every filesystem on the drive not mounted yet (udisks' `Filesystem.Mount`). A drive that is only a locked container asks for its passphrase instead, as `drives.unlock`. Returns `null`.
- **`drives.unlock`**: params `{"id": string}`. Asks for a locked drive's passphrase: a request in the part's `requests` (one per drive). Returns `null`.
- **`drives.shown`**: params `{"id": string}`. A shell shows request `id`. Nothing depends on it. Returns `null`; -32001 for a request that is not listed.
- **`drives.respond`**: params `{"id": string, "values": {"passphrase": string}}`. Unlocks each locked container on the request's drive with it (`Encrypted.Unlock`), then mounts what is in them once udisks shows a filesystem there (it looks for up to 2 seconds). With none, a notification says the drive is unlocked. A wrong passphrase replaces the request with one under a new id, `retry` true. Any other failure ends the request, with a notification. Returns `null` once that is done; -32001 for a request that is not listed, -32602 for params of another shape (the error never quotes them).
- **`drives.cancel`**: params `{"id": string}`. The user dismissed the request. Returns `null`; -32001 for a request that is not listed.
- **`drives.eject`**: params `{"id": string}`. Unmounts each filesystem on the drive and locks each unlocked container, then powers it off (`Drive.PowerOff`) when udisks can, or ejects its media (`Drive.Eject`). Returns `null`.
- **`drives.open`**: params `{"id": string}`. Opens the terminal at the drive's first mount point. Returns `null`.
- **`drives.refresh`**: no params. Reads udisks again, and with it the free space. The shade calls it as it opens. Returns `null`.

### Tray

strata-core is the system tray's StatusNotifierItem watcher and host (#343, [design.md](design.md#tray)): the items apps register are in the [`tray` part](#parts), and these act on them. `id` is an item's id there. Each is -32001 for an item the part doesn't list, and -32603 when the app fails, has no such method, or doesn't answer within 2 seconds ("the app is not responding").

- **`tray.activate`**: params `{"id": string}`. A click: the item's `Activate`. Returns `{"menu": bool}`: true when the item is only a menu (`itemIsMenu`), or has a menu and no `Activate`, and was not activated: show its menu instead. An item with neither is asked for `ContextMenu` (the app draws its own) and returns false.
- **`tray.secondaryActivate`**: params `{"id": string}`. A middle click: `SecondaryActivate`. Returns `{}`.
- **`tray.scroll`**: params `{"id": string, "delta": int, "horizontal"?: bool}`. The wheel over the item (`delta` in the wheel's eighths of a degree, 120 a notch): `Scroll`. Returns `{}`.
- **`tray.menu`**: params `{"id": string, "parent"?: int}`. Reads the item's `com.canonical.dbusmenu` under entry `parent` (0, the root, by default; `AboutToShow(parent)`, then `GetLayout(parent)`, so a submenu the app fills in when shown is filled in) and returns `{"revision": int, "entries": [MenuEntry]}`, its entries, or `null` for an item with no dbusmenu, which is asked for `ContextMenu` instead. From then until `tray.menuClosed`, the app changing its menu bumps the item's `menuRevision` in the part, past `revision`: read it again. A `tray.menuClosed` sent while it is being read wins: the menu is not followed. A `MenuEntry` is `{"id": int, "label": string, "enabled": bool, "toggle": "checkmark" | "radio" | "", "checked": bool, "separator": bool, "icon": string, "submenu": bool, "children": [MenuEntry]}`: `label` is plain text with the `_` mnemonics removed (`""` for a separator), `icon` `theme:<name>` or `""`. `submenu` is true for a submenu; its `children` may be empty until it is read as a `parent`. Entries the app hides are left out; at most 500 entries and 6 levels.
- **`tray.menuClosed`**: params `{"id": string}`. The menu is no longer shown. Returns `{}`.
- **`tray.menuEvent`**: params `{"id": string, "entry": int}`. An entry was chosen: `Event(entry, "clicked")`. Returns `{}`; -32001 for an item with no menu.

### Session end

Log out, Reboot and Power off in the palette ask apps first, through the portal's session-state monitor ([design.md](design.md#inhibit-290)); Suspend lets go of apps' sleep inhibitors when the user goes ahead anyway.

- **`session.queryEnd`**: no params. Tells every monitor the session is about to end (query-end) and waits for their answers, at most a second, then 300 ms for the inhibits apps add as they answer. If neither `session.end` nor `session.cancelEnd` follows within a minute, monitors are told the session is running again. Returns `{"askers": [holder]}`: the apps holding a `shutdown` inhibitor then (holders as in the [`awake` part](#parts)), which asked to finish first.
- **`session.cancelEnd`**: no params. The user backed out: monitors are told the session is running. Returns `{}`.
- **`session.end`**: params `{"action": "logout" | "reboot" | "poweroff" | "suspend"}`. The user goes ahead: strata-core lets go of the apps' inhibitors logind would refuse the action for (`shutdown` for reboot and power off, `sleep` for suspend; a holder left with nothing goes), and for the first three tells monitors the session is ending (running again after a minute if it did not end). The shell runs the command itself. Returns `{"released": [app name]}`.

### Keep awake

- **`awake.set`**: params `{"on": true, "minutes": 120}`; `minutes` (1 to 10080) is optional and only goes with `on: true`. Turns keep awake on, for `minutes` from now or until turned off, or off. Turning it on again restarts the clock. Returns the [`awake` part](#parts). If logind refuses the inhibitor when turning it on from off, it stays off and the call fails with `-32603`; while it is already on (a refusal after an unlock, being retried), a new duration applies and the retry goes on.
- **`awake.get`**: no params. Returns the `awake` part.

While keep awake is on and the session is unlocked, strata-core holds a logind `idle` block inhibitor (`systemd-inhibit --list` shows `strata`, "Keep awake"), which strata-idled honours for every step of the idle chain. While the session is locked (logind's `LockedHint`) it holds a `sleep` block instead: the screens go off behind the lock as usual, and the machine stays up. The swap takes the new inhibitor before letting the old one go; if logind refuses the new one, the old one stays and it tries again. Locking never turns keep awake off. A timed keep awake runs out by the wall clock, checked at least once a minute, so a suspend (a lid close) does not stretch it. `awake.get` answers from the last published state and never waits on logind. It survives a restart of strata-core: the inhibitor through systemd's fd store, the switch through `$XDG_RUNTIME_DIR/strata/awake.json`; a timer that ran out meanwhile comes back off. Logging out or stopping strata-core ends it.

With `agents.keepAwake` on, agent sessions that are working hold suspend off too. A session works while its state is `running` and it was heard from in the last 30 minutes, or while it is hosted, open in the host, and one of its `live.tasks` is `running`; never while it waits on the user (`needs_permission`, `waiting_input`). One session holds for at most `agents.keepAwake.maxHours` in a row, then not until a turn starts after that (its own turn ending does not count). While one works and keep awake is off, strata-core holds a logind `sleep` block of its own (`strata`, "Agent sessions working"; fd store name `awake-agents`), with keep awake's swap and retry; keep awake on holds more and stands for it. It is never saved: after a restart of strata-core the kept one stays until the agent host has attached and no session works, or 60 s, and the same holds while the host is away (its background tasks may run on). `session.end` with `suspend` (the palette's Suspend) and a critical battery's suspend let it go for a minute, since logind would refuse the suspend.

On macOS both are power assertions (`pmset -g assertions`): `PreventUserIdleDisplaySleep`, "Keep awake", for `idle`, and `PreventUserIdleSystemSleep`, "Keep awake" or "Agent sessions working", for `sleep`. The daemon looks at the lock and the time every 5 s, and then also tries again what macOS refused. A call macOS refuses fails with `-32603` as above. The switch is kept in `awake.json` beside the database and counts for the login session it was made in. While the agent host is away, the hold of its agents stays for a minute or two. In the part, `holders` has only agent sessions, and `idle` is `null`. Nothing has to let go for a sleep by hand, which macOS does regardless.

### Timers

- **`timer.start`**: params `{"seconds": 600, "label": "tea"}` (a timer) or `{"at": 1798356600000}` (an alarm, unix ms), one of `seconds` (1 to 604800) and `at` (in the future, at most a week away); `label` is optional (trimmed, control characters dropped, at most 80 characters, blank is none). Returns the timer as listed in the [`timers` part](#parts). At most 50 run at once.
- **`timer.cancel`**: params `{"id": 3}`. Returns `{}`; `-32001` for an id not running.

A timer rings when the wall clock reaches `until`, checked at least once a minute and at once when logind says the machine woke, as one critical notification (app `Timers`, the `alarm-clock-elapsed` sound) with the actions `snooze` (the same timer again, for 5 minutes, `snoozed: true`) and `dismiss`. It then leaves the part. Timers are kept in the database, so they survive a restart and a reboot; one due while strata-core was not running rings when it starts, once logind has said whether the session is locked (5 s at most). A notification the router cannot write is tried again after 5 s; the timer stays until it is out. More than a minute late, the body says how late and why.

On macOS there is no notification: a timer that rang is in the `ringing` part, oldest first, as `{"id", "summary", "body"}`, until it is answered. Strata.app draws and sounds it.

- **`timer.answer`** (macOS only): params `{"id": 1, "snooze": true}`, the id from `ringing`; `snooze` sets the timer again for 5 minutes, and is false when absent. Returns `{}`; `-32001` for an id not ringing.

### Power

- **`power.setProfile`**: params `{"profile": "power-saver"}`, one of the `power` part's `available`. Sets power-profiles-daemon's `ActiveProfile`. Returns the [`power` part](#parts), showing the new profile until the daemon confirms it. Fails with `-32602` for a profile the machine does not offer, and `-32603` without the daemon or when it refuses.
- **`power.setChargeLimit`**: params `{"mode": "on" | "off" | "once"}`. Calls UPower's `EnableChargeThreshold` on the battery: `on` limits the charge, `off` charges to 100% for good, `once` charges to 100% until the battery is next unplugged, then turns the limit back on. Returns the `power` part. Fails with `-32603` without a battery that supports a limit, or when UPower refuses.
- **`power.get`**: no params. Returns the `power` part.

strata-core follows power-profiles-daemon (`org.freedesktop.UPower.PowerProfiles`, or `net.hadess.PowerProfiles` before 0.20) and the first UPower device that is a battery supplying the machine with `ChargeThresholdSupported`, reading their properties whole on every change and on every change of their bus names. It looks for the battery again when UPower adds or removes a device and, while it has none, on any device's change (a battery listed late, or one that only now reports a threshold). A reading taken before a change strata asked for is not believed about the limit, so it cannot undo the change. It never writes sysfs: upowerd writes `charge_control_end_threshold` (and the start threshold, where there is one) from its hwdb value (`CHARGE_LIMIT`, 70,80 unless the NixOS module sets another), and remembers on or off itself. A full charge `once` is kept in the store, so it survives a restart of strata-core. It ends at the first reading on battery after one plugged in (the limit back on; a refusal is tried again at the next reading), when the limit is turned on or off again, or when UPower reports the limit on (GNOME's settings turned it on).

### VPN

- **`vpn.up`**: params `{"uuid": "…"}`, one of the `vpn` part's connections. Calls NetworkManager's `ActivateConnection` for it (no device, no specific object). Returns the [`vpn` part](#parts), showing the connection `activating` until NetworkManager reports it. Nothing to do for one up or on its way. Fails with `-32602` for a uuid that is not a saved VPN, and `-32603` without NetworkManager or when it refuses (the refusal is also the connection's `error`).
- **`vpn.down`**: params `{"uuid": "…"}`. Calls `DeactivateConnection` on its active connection, which also calls off one still activating. Returns the `vpn` part. Nothing to do for one not up. Fails as `vpn.up`.
- **`vpn.get`**: no params. Returns the `vpn` part.

strata-core follows NetworkManager's saved connections of type `vpn` (any plugin) and `wireguard`, and the active connections among them. It reads them again on each change notice (a connection added, removed or edited; `ActiveConnections` changing; an active connection's `StateChanged`) and on each change of NetworkManager's bus name; notices that come together are read once. An active connection that ends with a reason other than being asked to (`user-disconnected`) or deleted puts that reason in the connection's `error` (`needs a password` for `no-secrets`, `login failed`, `no answer`, `plugin failed to start`, `connection lost` for one that was up), which stays until the next attempt or the connection is next up. An end that comes before `ActivateConnection` replies is still put down to it, and one brought up that two readings in a row leave out counts as `couldn't connect`. Active connections that have ended but are still listed count as off, and only notices from NetworkManager's own bus name are believed. Only saved connections are brought up. A connection whose secrets are "ask every time" asks NetworkManager's secret agents, strata's among them ([Network secrets](#network-secrets)), so the palette asks for them. NetworkManager's `network-control` polkit action allows the active session, which strata-core's user service counts in.
### External tiles

Tiles that apps ask for over D-Bus (#367, [External tiles](external-tiles.md)), in the [`tiles` part](#parts). `key` is a tile's `<app-id>/<tile-id>` there.

- **`tiles.action`**: params `{"key": string, "action": string, "value"?: any}`. The user acted on an approved tile; strata-core sends the app `Action`. `toggle` (a toggle; the value sent is the opposite of its `on`, and the tile is `waiting` until the app sends `on`, at most 3 s), `select` (a toggle or menu; `value` a row's `id`), `open` (`value` a bool), `press` (a button), `level` (a slider; `value` 0 to 1, sent at most every 50 ms, the last one held back and sent after). Returns `{}`; -32001 for a key the part doesn't have, -32602 for an action the kind doesn't take, a tile that is gone, disabled or not approved, or a bad value.

### App badges

Badges that apps send with the LauncherEntry signal (#561, [App badges](external-badges.md)), in the [`badges` part](#parts).

- **`badges.list`**: no params. Every badge, shown or not, and the claims refused lately: `{"server": string, "badges": [...], "refused": [{"claim", "sender", "reason", "at": ms}]}`, the newest refusal first, at most 16. Each badge is as in the part, with `active` (whether it shows), `owner` (the sender's unique name) and `fields`, the values as merged (`{"count", "countVisible", "progress", "progressVisible"}`). `strata badges` prints it.

### External commands

Commands that apps add to the palette over D-Bus (#523, [External commands](external-commands.md)), in the [`commands` part](#parts). `key` is a command's `<app-id>/<command-id>` there.

- **`commands.invoke`**: params `{"key": string}`. The user picked an approved, enabled command; strata-core sends its app `Invoked(command_id, token)`. The token is `""` unless the command `opens`; then it is a single-use token for `OpenView`, good for 3 seconds, and the part's `waiting` is set while it is out. Returns `{"opens": bool}`, whether the command opens a view of the app's. -32001 for a key the part doesn't have, -32602 for an app that isn't approved or a command that is disabled.
- **`commands.choose`**: params `{"view": string, "item": string, "action"?: string}`. The user chose an item of the open (top) view; strata-core sends its app `Chosen(view, item, action, token)`. Returns `{"opens": bool}`: when true, the item opens another view and the token is out (`waiting`); when false, the pick ends the session and every view is gone. -32001 for a view or item the part doesn't have, -32602 for a view that is not the top, a view whose app left, a disabled item, or an `action` the item does not have (`""` is Enter). A pick with an `action` (#529) always returns `{"opens": false}` and ends the session, and its `Chosen` carries the action with a token `""`.
- **`commands.query`**: params `{"view": string, "text": string}`. What the user typed in the top view when its `filter` is `app`; strata-core sends its app `Query(view, text, serial)` 120 ms after the last call and at most 8 a second (only the last text, and none when it is the text sent last), the text cut to 256 characters. Returns `{}`. -32001 for a view the part doesn't have, -32602 for a view that is not the top, whose app left, or that strata filters.
- **`commands.back`**: params `{"view": string}`. Esc on the top view: it is removed and its app gets `Dismissed(view, "back")` (none when the app left). Returns `{}`. -32001 for a view the part doesn't have, -32602 for one that is not the top.
- **`commands.dismiss`**: no params. The palette closed: every view is removed, top first, each app getting `Dismissed(view, "closed")`. Returns `{}`; fine with no view open.

### Calendar

The agenda under the overlay's clock (#261), in the [`calendar` part](#parts). Calendars are read by their secret iCal address, which strata-core keeps in the login keyring (Secret Service items with attributes `application=strata`, `kind=calendar-ical`, `calendar=<id>`) and never puts in a part, an error, the log or the database.

- **`calendar.add`**: params `{"url": string}`. An `https://` address (`webcal://` is read as `https://`), at most 2048 characters. strata-core downloads it once and parses it, then stores the address in the keyring (unlocking it if needed: this is the user asking) and the calendar's name (the feed's `X-WR-CALNAME`, else `Calendar`), colour and place in the database. Returns the `calendar` part. -32602 for an address that is not https, a download that fails or a body that is not iCalendar (the message says which, never the address), or a 17th calendar; -32603 when the keyring or the database refuses.
- **`calendar.remove`**: params `{"id": string}`. Deletes that calendar's keyring item and row. Returns the part; -32602 for an id it doesn't have. When the keyring can't delete the item (unreachable, or its unlock dismissed), the calendar is still removed and the part published, and the call fails with -32603 saying the address is still in the keyring.
- **`calendar.forget`**: no params. Deletes every keyring item with `application=strata` and `kind=calendar-ical`, even ones the database lost, and every row. Returns the part; fails as `calendar.remove` when the keyring refuses, the calendars removed all the same.
- **`calendar.refresh`**: no params. The shade opened: downloads every calendar again, in the background, if the last round started 5 minutes ago or more. Returns the part as it is now.
- **`calendar.get`**: no params. Returns the part.
- **`calendar.lock`**: no params. What the lock screen shows (#377). It exists only when strata-core's config sets `calendar.lock` to `busy` or `titles` (`programs.strata.lock.agenda`); with `off`, the default, the method isn't there. It returns `{"events": [...]}`: the next 3 events that haven't ended, today's and then tomorrow's. Tomorrow's part of an event that began earlier is left out, because it is already listed under today. Each event is `{"day": "today"|"tomorrow", "allDay": bool, "start": ms, "end": ms, "color": int}`, with no `start` or `end` for an all-day event. At `busy` it adds `"calendar"`, the calendar's name, and leaves out all-day events. At `titles` it adds `"title"`, and all-day events come first, at most one of them, so a day of birthdays can't push the next meeting off the lock. Locations, errors, addresses and everything else in the part are never sent. The lock connects as for `attention.counts`, never subscribes, and calls this every 30 s while it is locked, and again at once after a resume.

A round downloads every calendar in turn, every 15 minutes by the wall clock (checked each minute, so a suspend counts), at once after an unlock, and on `calendar.refresh`. Each request is conditional (`If-None-Match`, `If-Modified-Since`) when the last answer gave an `ETag` or `Last-Modified`; a 304 counts as read. Bodies are capped at 20 MB, with a 30 s timeout and up to 5 redirects. Folded lines are joined before the body is decoded as UTF-8, and bytes that still aren't UTF-8 become U+FFFD. A round reads the keyring without unlocking it: while it is locked, nothing is downloaded and the last events stay. A failed download also keeps them. Events are kept in memory only. One-off events that ended over two days ago are dropped once read; repeating events stay as rules and are expanded each time the part is rebuilt, which is after a round, on each change, and every minute (so it moves over midnight and follows a new time zone).

Times are read in their `TZID`'s zone: an IANA name (also at the end of a path such as `/mozilla.org/…/Europe/London`), a common Windows name (`W. Europe Standard Time`), else the feed's `VTIMEZONE` at its standard offset, else the local zone. Floating times are local. An event lasts at most ten years: a longer `DURATION` is ignored and a later `DTEND` cut. Repeats (`RRULE`): `FREQ` `DAILY`, `WEEKLY`, `MONTHLY` or `YEARLY`, with `INTERVAL`, `COUNT`, `UNTIL`, `WKST`, `BYDAY` (with an ordinal within a month), `BYMONTHDAY` (in every month of a `YEARLY` rule without `BYMONTH`), `BYMONTH` and `BYSETPOS`, `EXDATE`s, and `RECURRENCE-ID` overrides (moved, renamed or `STATUS:CANCELLED` occurrences). Any other rule is shown on its first date only and counted in `skipped`; so is an event with `RDATE`s, which are not added. Cancelled events are left out.

### Night light

- **`nightLight.set`**: params `{"on": true}`. Turns night light on or off. With a schedule, turning it against the schedule holds that until the schedule's next change, or for a day when none is in sight (a polar night), then the schedule takes over again; and turning it to what the schedule says ends a hold. Without one, it stays as set. Kept in the store across restarts. Returns the [`nightLight` part](#parts). Only registered while `nightLight.enable` is on.
- **`nightLight.get`**: no params. Returns the `nightLight` part.

strata-core tells hyprsunset over its socket (`$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.hyprsunset.sock`, or `$XDG_RUNTIME_DIR/hypr/.hyprsunset.sock`): `temperature <K>` to tint, `identity` to stop. It asks `identity get` at least every 10 s and on every change, and puts hyprsunset right when it differs, so a restarted hyprsunset is tinted again. The schedule goes by the wall clock and the system time zone, read again each time, so a suspend, a clock change or a new time zone is caught within 10 s.

### Display and keyboard

Temporary display changes and the keyboard layout (#439), in the [`display` and `keyboard` parts](#parts). strata sets no permanent monitor or input setting. Each change here is a monitor rule set at run time (`eval hl.monitor({…})` with the Lua config, `keyword monitor …` with hyprlang) on `desc:` and the monitor's make, model and serial, so it follows the screen, not the port. A screen whose EDID has none of them, or one with the same description as another plugged in (two of a model with no serial), is named by its connector instead. It lasts until the monitor is unplugged. Then strata sets the rule to the monitor's preferred mode, at `auto`, at the scale it had before strata's first change, so the screen comes back as a new one would (not where it was, which another screen may have taken), until the config reloads. A config reload drops every rule set at run time, and strata forgets its changes then too. A restart of strata-core forgets them as well, and leaves the rules as they are.

- **`display.set`**: params `{"monitor": "HDMI-A-1", "placement"?: "mirror" | "left" | "right" | "off", "scale"?: number}`, at least one of the two. `mirror` shows the focused monitor (or else another one that is on and not mirroring); `left` and `right` put it at `auto-left` or `auto-right` and end a mirror; `off` turns it off (-32602 when no other monitor is on). `scale` is 0.25 to 4. What is not given stays as strata last set it. -32602 for a monitor that is off (`display.reset` turns one strata turned off back on). Returns the monitor's `changed` (below). -32001 for an unknown monitor, -32003 when Hyprland refuses the rule.
- **`display.reset`**: params `{"monitor"}`. Sets its rule back to how the monitor was before strata's first change: its mode, position and scale as `hyprctl monitors` had them (a monitor strata turned off comes back on). Unplugged later, it gets the rule above. Returns `{"changed": bool}`, false when strata had not changed it.
- **`display.copyRule`**: params `{"monitor"}`. Puts the line for `wayland.windowManager.hyprland.settings.monitor` that keeps the monitor as it is now on the clipboard (through wl-copy): an attribute set with the Lua config, a hyprlang string otherwise. Returns `{"line"}`.
- **`keyboard.setLayout`**: params `{"index"?: int}`. Switches the main keyboard to that layout (`switchxkblayout <keyboard> <index>`), or to the next one without `index`, and every other keyboard that has that many layouts. One with fewer (a YubiKey, a device rule of its own) keeps its own. -32602 with one layout, or an index past the last.

### Weather

The desktop's weather card (#406), in the [`weather` part](#parts), from Open-Meteo. Nothing is fetched without `weather.enable` and a `location` in the config ([configuration.md](configuration.md#weather) says exactly what a request carries).

- **`desktop.shown`**: params `{"monitors": [string]}`. The monitors (by name, at most 16) on which this connection shows the desktop's weather card now (the widgets show, `weather` is listed and there was room for it); `[]` for none. The shell sends the whole list each time it changes, and again after reconnecting. strata-core forgets a connection's list when it closes. While any connection names a monitor, a forecast 30 minutes old or more is fetched again (checked each minute by the wall clock), and a failed fetch is tried again 5 minutes after it started. Returns `null`.
- **`weather.refresh`**: no params. Fetches now, whatever the forecast's age and whether a desktop shows, and returns the part once it is done (with `error` set if it failed). -32602 without both. `strata weather --refresh` calls it.
- **`weather.get`**: no params. Returns the part.

With `location` set to `"geoclue"` (#431), the place comes from GeoClue instead (see [Location](#location)): until the first answer, the last forecast's place stands, and a new place drops a forecast for another one. `weather.refresh` is -32602 before any place.

### Location

Apps asking where you are (#431), through GeoClue, in the [`location` part](#parts). strata-core is GeoClue's agent (`strata`, at `/org/freedesktop/GeoClue2/Agent` on the system bus), registered again whenever GeoClue starts.

- **`location.set`**: params `{"enabled": bool}`. The one switch over every app: the agent's `MaxAccuracyLevel`, EXACT (8) when on and NONE (0) when off, which GeoClue applies to clients already running. Kept in the store; on until first set. Returns the part. `strata location on | off`.
- **`location.get`**: no params. Returns the part.

A Flatpak asks through the Location portal, whose frontend asks on the Access card (`AccessDialog`, kind `access`) and keeps the answer in the permission store's `location` table. GeoClue lets an unsandboxed app through without asking. Its agent's `AuthorizeApp`, which GeoClue calls only for a Flatpak that talks to GeoClue itself, shows the same card with strata's own words (title "Allow access to your location?"), nothing remembered; off, or no shell, refuses.

With `location = "geoclue"`, strata-core asks GeoClue for one fix at city accuracy (4) as client `strata`, every hour (5 minutes after a failure), and gives it to night light and the weather.

### Clipboard history

strata-core keeps what is copied, in memory only, while the session is unlocked (crates/strata-core/src/clipboard; [design](design.md#clipboard-history)). No clip is in the state stream.

- **`clipboard.list`**: no params. Returns `{"enabled": bool, "entries": [Clip]}`, newest first. Every `Clip` has `id` (int), `at` (Unix ms of the last copy), `bytes` and `kind`, and by kind:
  - `"text"`: `lines`, `preview` (the first 8 lines, each cut at 400 characters with `…`) and `search` (the first 4 KiB). Never the whole text.
  - `"image"`: `mime`, `width` and `height` (`null` for a format strata-core doesn't decode) and `path`, the image's file under `$XDG_RUNTIME_DIR/strata/clipboard` (mode 0600).
  - `"files"`: `files`, `[{"name", "dir"}]` per copied URI, percent-decoded (`dir` ends with `/`; empty for a URI that isn't `file://`).
- **`clipboard.copy`**: params `{"id": int}`. Puts the clip back on the clipboard with `wl-copy` (in its own scope, as a screenshot's Copy): text as `text/plain;charset=utf-8`, an image as its type, and files as they were copied: `x-special/gnome-copied-files` (always as a copy, never a cut) when the copy offered it, else `text/uri-list`. The watch then moves it to the top. Returns `null`; -32602 for an unknown id.
- **`clipboard.forget`**: params `{"id": int}`. Forgets the clip (its image file goes too), and empties the clipboard (`wl-copy --clear`) if it is the clip on it now. Returns `null`; -32602 for an unknown id.
- **`clipboard.clear`**: no params. Forgets every clip and empties the clipboard. Returns `null`.

A clip is kept when the clipboard changes (`wl-paste --watch`) unless the offer has `x-kde-passwordManagerHint`, its `chromium/x-source-url` starts with one of the daemon config's `clipboardHistory.excludeSources`, the focused window's class is one of `clipboardHistory.excludeClasses`, or it is over its cap. The focused window is asked when wl-paste signals the change, before anything is read. A check that cannot be made is a reason not to keep it: a source URL that is offered but cannot be read, or no answer from Hyprland about the focus while `excludeClasses` is set. When logind's `LockedHint` goes true the history is dropped, and nothing is kept until it goes false.

### System monitor

The system monitor popup's samples (crates/strata-core/src/sysmon). Nothing is read until a client watches.

- **`sysmon.watch`**: no params. Starts sampling for this connection and returns `{"watch": int}`. strata-core sends a baseline at once, the next 250 ms later, then one a second, each as a `sysmon.sample` notification to this connection alone. The first one may arrive before the answer. It stops on `sysmon.unwatch` or when the connection closes.
- **`sysmon.unwatch`**: params `{"watch": int}`. Stops that watch. Returns `null`, also for a watch that has already stopped.
- **`sysmon.about`**: no params. What the machine is, for the About view, read once per call (files on a blocking thread, Hyprland's `j/version` and `j/monitors` at the same time). Every key is optional and left out when it cannot be read: `os` (os-release's `PRETTY_NAME`), `kernel`, `strata` (`{version, rev}`; `rev` is the package's commit or `null`), `hyprland`, `shell` (the login shell's name), `terminal`, `locale`, `model` (DMI maker and product, placeholders dropped), `cpu` (`{model, cores, threads, maxMhz}`), `gpus` (`[{name, driver}]`), `memory` (`{total, swapTotal, zram}`, bytes), `battery` (`{health, cycles, designWh}`: full against design capacity, 0..1, of the first system battery), `disks` (`[{mount, fs, size, free}]`, bytes, one per block device at its shortest mount point, `/` first), `displays` (`[{name, width, height, hz, scale, model}]`, enabled monitors).
- **`sysmon.kill`**: params `{"pid": int, "start": int, "force": bool, "guarded": bool}`; `force` and `guarded` default to `false`. Sends SIGTERM (SIGKILL with `force`) to the process if it is still the one that started at `start` (a sample's `start`), is the caller's user's own, and is not guarded (unless `guarded`). Signalled through a pidfd opened before the checks. Returns `{"outcome": …}`: `"sent"`; `"gone"` (exited, or the PID names another process now); `"notYours"` (another user's, or PID 1: never signalled); `"guarded"`; `"notPermitted"` (the kernel refused).

`sysmon.sample` params: `watch`, `at` (Unix ms), `host`, `uptime` (s), and:

- `cpu`: `total` and `cores` (busy share since the previous sample, 0..1; `null` on the baseline), `load` (`[1, 5, 15]` minute averages), `mhz` (mean current frequency) and `celsius` (coretemp's package sensor, k10temp's Tctl, else acpitz). Both are `null` when the machine does not report them.
- `memory`: `total`, `used` (total less available), `cached` (page cache and reclaimable slab, less shared memory) and `free`, which add up to `total`, and `swapTotal`, `swapUsed`. All in bytes.
- `net`: `[{name, kind, rx, tx}]` for interfaces not down, without `lo`, busiest first. `kind` is `wifi`, `bridge`, `tunnel`, `ethernet` or `virtual`. `rx` and `tx` are bytes per second, `null` on the baseline.
- `processes`: `[{pid, start, name, args, uid, user, own, guard, cpu, rss}]`, every process but kernel threads. `start` is the start time in ticks after boot; with `pid` it names one process. `name` is the kernel's (`comm`) and `args` the arguments after argv[0], cut at 200 characters. `own` is whether it is the caller's user's. `guard` is `"core"`, `"shell"`, `"strata"`, `"compositor"`, `"manager"` (`systemd --user`) or `null`, and only set on the user's own processes. `cpu` is the share of the whole machine since the previous sample (`null` on the baseline and for a process new since it), and `rss` the resident set in bytes.

### `palette.rank`

Params: `{"query": "gc", "items": [Item], "limit": 50}`; `query` and `limit` are optional (default 50, at most 200). An `Item` is `{"kind": "app", "key": "org.mozilla.firefox", "label": "Firefox", "extra": "Web Browser"}`; `extra` is optional secondary text that may match too, at half weight.

The palette sends every entry it can show and gets back the matches, best first: `[{"index": 3, "score": 107.7, "positions": [0, 1]}]`. `index` points into `items`, `positions` are the matched character positions in `label` (for highlighting; empty for a match in `extra`). Entries that do not match are left out; an empty query matches everything. The score is a subsequence match (word starts and runs score higher) plus a frecency boost that is bounded, so a favourite beats a comparable match but never a clearly better one.

### `palette.record`

Params: `{"kind": "app", "key": "org.mozilla.firefox"}`. Notes that the user picked the entry; returns `null`. Frecency is an exponentially decayed use count (half-life two weeks), kept in sqlite per (`kind`, `key`).

### `palette.frecency`

No params. Returns the stored scores, highest first, decayed to now: `[{"kind", "key", "score"}]`.

### `app.launch`

Params: `{"exec": "firefox --new-window %u", "name": "org.mozilla.firefox", "cwd": "/abs/dir", "terminal": false}`; give `exec` or `argv`, not both. `exec` is a desktop entry's raw `Exec` value (Quickshell's `execString`); the daemon parses it once, per the Desktop Entry spec: whitespace splits arguments, double quotes group them (with `\"`, `` \` ``, `\$` and `\\` escapes inside), `%%` is a literal percent, and field codes (`%f`, `%u`, ...) expand to nothing. `argv` is an already split command taken literally, with no field codes or quoting interpreted. Starts the program, with no shell involved, through the configured launcher (`terminal.launcher` in the daemon config: `systemd-run --user --scope` by default) so it lives in its own scope rather than strata-core's or the shell's cgroup. With a `systemd-run` launcher the scope is named `app-<name>-<random>` (systemd's convention for app units): `name` (else the program's file name) without `.desktop`, escaped as `systemd-escape` does, so `my-app` becomes `my\x2dapp`. `terminal: true` runs it inside `terminal.command` with `-e`. `cwd` must be an absolute directory, else the home directory is used. Returns `{"pid": n}`; `-32602` for an empty command, an unterminated quote in `exec`, or both or neither of `exec` and `argv`.

### `agent.event`

Params: `{"adapter": "claude-code", "payload": {...}, "pid"?: int}`. What an agent CLI's hook sends (through `strata agent hook`): `payload` is the CLI's raw event, `pid` the agent's process if the hook could find it. Returns `{"agent": "claude-code:<session>", "state": "running"}`; `agent` is `null` for an event that means nothing to strata, `state` is `null` once the session has ended. Errors with -32602 for an unknown adapter, a payload the adapter cannot read, a session id over 256 bytes or a `cwd` over 4096, or a new session when 256 agents are already tracked (known sessions keep reporting). The mapping of each Claude Code hook event is in [agents.md](agents.md#event-mapping).

### `agent.list`

No params. Returns `[Agent]`, as in the `agents` part.

### `agent.forget`

Params: `{"id": "claude-code:<session>"}`. Drops an agent whose end strata missed. A hosted agent's session is stopped first, if the host is attached (if not, the host stops it when it attaches). Its worktree stays (see `agent.discard`), with when it was closed and the model and mode it had. A hosted agent forgotten this way, and not handed off to a terminal, can be reopened (`agent.reopen`). Returns `null`; -32001 if there is no such agent.

### `agent.window.open`

Params: exactly one of `{"agent": id}` (that agent's session, in its project) or `{"project": int}` (a project's window, on whatever tab it last showed). Asks the shell to open the project's [agent window](agents.md#agent-window) and show it: strata-core only checks the names and announces it as the [`agent.window.open` event](#events); the shell opens the project, then the window, selects the agent's tab and focuses it. Returns `{"project": int, "agent": string | null}`, as announced. -32001 for an unknown agent or project, -32602 for an agent in no project or for Home, which has no agents. `strata agent show <id>` calls it. A screenshot's Send to agent (or `screenshot.send`) opens the window the same way from inside strata-core, and its event also carries `"attachments": [attachment]` (see [Attachments](#attachments)): the shell puts them in the window's reply box.

### `agent.spend`

Params: `{"since"?: "YYYY-MM-DD"}`, the first day to count (local time), by default this week's Monday. Returns what agents spent from then until now, as the [`spend` part](#parts) has it plus `agents`, each agent's share, most expensive first (`agent`, `name`, `project`, `projectName` as when it last spent, and the totals). -32602 for a `since` that is not a date. How spend is counted is in [agents.md](agents.md#spend).

### Hosted agents

Agents strata runs itself, through the [agent host](#agent-host) ([agents.md](agents.md#hosted-agents)). Each one is in the `agents` part with `hosted: true`. These fail with -32004 while no host is attached, -32001 for an unknown id, and -32602 for an agent that runs in a terminal (strata only watches those).

- **`agent.spawn`** `{"cwd": "/abs/dir", "prompt"?: string, "name"?: string, "title"?: string, "model"?: string, "permissionMode"?: string, "confirm"?: bool, "attachments"?: [id]}`: starts a new Claude Code session in a new git worktree of the repository `cwd` (an absolute directory) is in: `<repo>-wt/<name>`, beside the repository's main worktree, on a new branch `<name>` made from the commit `cwd`'s checkout is on. `prompt` is its first prompt. `name` is up to 48 letters, digits, `.`, `_` or `-`, starting with a letter or digit; without one it is made from the prompt's first words (`agent` without a prompt), with `-2`, `-3`... added while a branch, worktree or directory of that name exists. A `name` that is taken is refused, as is a `cwd` outside a repository with a commit (-32602). Returns `{"agent": "claude-code:<session>", "session": "<uuid>", "worktree": "/abs/repo-wt/name", "branch": "name"}` once the host has started it; the agent is in the `agents` part from the start, `running` with a prompt and `idle` without. If the host cannot start it, the error is returned and no agent or worktree is left behind. Prompts are at most 256 KiB. `model` and `permissionMode` are what its session starts with, as `agent.model` and `agent.mode` take them. Without `permissionMode` it starts in its project's default mode (`Project.defaultPermissionMode`, set with [`project.defaultMode`](#projectdefaultmode)), stored as the agent's own. Started in `plan`, it leaves plan mode for that default once its plan is approved (Claude Code's settings without one). Without `model` it starts on its project's default model (`Project.defaultModel`, set with [`project.defaultModel`](#projectdefaultmodel)), also stored as its own. `"model": "default"` picks Claude Code's default over the project's. Without either, Claude Code's settings decide. `permissionMode: "bypassPermissions"` needs `confirm: true` (-32602 otherwise). `title` is its [title](design.md#hosted-agents) from the start, cleaned as `agent.rename` cleans one (-32602 if nothing is left): it is in the `agents` part at once and stored, none is asked for after the first reply, and Claude Code's session gets it after its first turn ends. Every spawn records the agent's [brief](design.md#project-intake) (`agent.brief`). `attachments` go with the first prompt, as with `agent.prompt`; with them, `prompt` may be empty or absent. The brief and the worktree's name use the text only.
- **`agent.prompt`** `{"id", "prompt", "attachments"?: [id], "via"?: "phone"}`: sends a follow-up prompt. `via: "phone"`: typed on the phone (strata-remote). It is text alone (no attachments, not empty, not a `/` or `!` command, which would take the marker as its arguments), goes without the desk's unsent design and review notes, and carries strata's `<strata-via-phone>` marker after the text, which tells the agent and reads back as the prompt item's `via`. Returns `{"uuid"}`, the uuid the prompt is sent with (its `live.queued` entry and its `prompt` item's `uuid`). A stopped session is resumed from its transcript first. Refused (-32602) when the agent's worktree directory is gone: it has nowhere to work (see `agent.reopen`), and for an unknown `via`. The agent turns `running` at once. The unsent notes of the agent's open design go with it, after the text ([Design mode](#design-mode)), and then its unsent review notes ([Review notes](#review-notes)); with notes, `prompt` may be empty. The prompt is sent with a uuid of its own and is in the agent's `live.queued` from then until the session is done with it: an agent mid-turn queues it, and takes it into the running turn or as the next one (see the `agents` part). `attachments` are staged attachments' ids ([Attachments](#attachments)), sent after the text (and notes); with them, `prompt` may be empty. An id that is no longer staged, more than ten, or more than 20 MiB of staged bytes in all is refused (-32602), as is any attachment while the host is an older build that cannot send them (see `agent.host.attach`'s `features`); then nothing is sent and the agent is unchanged.
- **`agent.held.deliver`** `{"id", "key"}`: delivers a message from another session that the agent holds (`live.held`, by its `key`): the person's own answer to the hold, which Claude Code takes only from them. Returns `{"outcome"}`, what Claude Code says became of it: `delivered`, `waiting` (it will be when the session has room), `not-decidable` (a setting now holds it: it stays held), `gone` (already released or dropped). The hold's end follows as a `peerHeldClosed` item and leaves `live.held`. -32001 when the agent holds no such message, -32602 when its session is not running or a setting holds it (`canDeliver` false).
- **`agent.prompt.cancel`** `{"id", "uuid"}`: withdraws a queued prompt (`live.queued`, by its `uuid`) the session has not taken yet; it leaves `live.queued` and never runs. Returns `{"cancelled": bool}`: `false` when the session had already taken it (it stays until the turn that took it ends), -32602 when the session is not running (nothing waits in it).
- **`agent.prompt.hold`** `{"id", "uuid"}`: holds a queued prompt the session has not taken yet, to be edited (#388). Claude Code cannot change a queued prompt, nor take one back under the uuid it was withdrawn with, so the host withdraws it and every prompt after it not taken (newest first, so none overtakes it) and keeps them, in their places, `held` in `live.queued`; a prompt sent meanwhile waits held behind them. Returns `{"held": true, "text", "truncated"}`, `text` being what the user wrote of it, whole (`truncated` when strata-core only knows its start, after a restart), or `{"held": false}` when the session had already taken it (prompts after it the host had withdrawn by then are sent again, as `agent.prompt.release` does). Holding one already held only answers. A held prompt can still be withdrawn (`agent.prompt.cancel`), and one sent while others are held leaves an idle agent idle. -32602 when the session is not running, or the host is an older build without `hold` (see `agent.host.attach`'s `features`).
- **`agent.prompt.release`** `{"id", "uuid", "text"?}`: sends the held prompts again, in order, each under a new uuid that takes the old one's place in `live.queued` (and the review notes on their way with it); the one `uuid` with `text`, the user's own, in place of what they wrote, when given: the notes, snapshot and attachments it carried stay. -32602 for `text` that is too long, or empty when nothing else would be sent; -32001 when `uuid` is not held. If the host cannot send one, it and those after it stay held, and the call fails with why. Returns `{}`. A session that ends with prompts held leaves them in `live.unsent`, as any it never took.
- **`agent.prompt.move`** `{"id", "uuid", "to": int}`: moves a queued prompt the session has not taken yet to place `to` among those not taken, oldest 0 (past the end: the last), #389. Claude Code cannot reorder its queue, so the host withdraws every prompt not taken from the earlier of its old and new places on (newest first) and sends them again in the new order, each under a new uuid that takes its row in `live.queued` (and the review notes on their way with it). Held prompts (`agent.prompt.hold`) are only reordered and stay held; a move that reaches them holds the sent ones it withdraws too, so the held ones stay the last, and `agent.prompt.release` sends them in the new order. A move short of them sends the ones it withdraws again, ahead of them. Returns `{"moved": true}` (also when it is at `to` already: nothing is sent), or `{"moved": false}` when the session had taken it, or took one it would pass while the host withdrew them; then the queue keeps its order (those withdrawn are sent again, as `agent.prompt.hold` does). -32602 when the session is not running, or the host is an older build without `move` (see `agent.host.attach`'s `features`). If the host cannot send one again, it and those after it stay held, and the call fails with why.
- **`agent.prompt.unsent`** `{"id"}`: takes back the prompts the agent's session ended without taking (`live.unsent`), to put back in a reply box: `{"prompts": [{"uuid", "text", "truncated", "attachments", "lost"}]}`, oldest first. `text` is the whole of what the user wrote (`truncated`: only its start, as the host kept it across a restart of strata-core). `attachments` are the prompt's attachments still staged, as `agent.attachment.add` returns them, to put back as chips; `lost` names those that are not. They leave `live.unsent`, so only one client gets them. Works without a host. A prompt sent mid-turn that Claude Code has not reported yet (`command_lifecycle`) when its session is stopped is among them, if the session has reported any; one still not reported when the turn it was sent in ends is not followed, and does not come back. What an [intake conversation](#project-intake) had not taken when it ended (`project.intake.close` and `.start`, `project.idea.park` and `.resume`, `agent.forget`, or parked when idle) passes to the project's next conversation: it is in that agent's `live.unsent`, before anything of its own, and is taken back with that agent's id. Asking with the ended agent's id is -32001. Like every `live` status it is not stored, so a restart of strata-core loses what nobody took back.
- **`agent.interrupt`** `{"id"}`: stops the running turn; the session stays open. The agent turns `idle`. Returns `null`.
- **`agent.stop`** `{"id"}`: closes the session (and its Claude Code process), interrupting a turn. The agent stays, with its conversation; the next `agent.prompt` resumes it. Returns `null`.
- **`agent.rename`** `{"id", "title"}`: gives the agent a title ([agents.md](design.md#hosted-agents)): in strata at once (the `agents` part's `title`), and as its Claude Code session's name. The title is cleaned: one line of plain text (white space runs become one space), no control, bidirectional or invisible formatting characters, cut to 60 characters; -32602 if nothing is left. Its branch and worktree keep their name. Works without a host. Returns `{"title", "applied"}`: the title as kept, and where Claude Code has it: `session` (the running session took it at once), `transcript` (written into the stopped session's transcript, which it reads when it next starts) or `pending` (no transcript yet, or no host: sent again after the session's next turn).
- **`agent.brief`** `{"agent"}`: what a hosted agent was started to do ([agents.md](design.md#project-intake)), also once it has been forgotten or discarded: `{"agent", "project": int | null, "branch", "title": string | null, "brief", "intake": string | null, "createdAt"}`. `brief` is its first prompt, cleaned (line breaks and tabs kept; control, escape, bidirectional and invisible formatting characters removed) and cut to 16 KiB; empty for an agent spawned without one. `title` is its current title (the one it was spawned with, asked for or renamed to), `null` until it has one. `project` is the project its worktree belongs to (`null` outside every project); `intake` the agent id of the [intake conversation](#project-intake) it was started from (`project.intake.start`), `null` for one started any other way; `proposer`, present only for a session started from a [session's proposal card](#session-proposals) (`agent.proposal.start`), that session's agent id. `createdAt` in unix milliseconds. Briefs are untrusted text: show them as plain text. Works without a host. -32001 for an agent with no brief (one spawned before briefs were kept, or whose project was deleted).
- **`agent.model`** `{"id", "model"}`: sets the agent's model ([agents.md](agents.md#model-and-permission-mode)): an alias Claude Code takes (`sonnet`, `opus`, `haiku`, `fable`, `best`, `opusplan`, `opus[1m]`, ...) or a full model id, up to 128 letters, digits and `-_.:/@[]`; `default` for Claude Code's default. Stored at once, and sent to the running session (`agent.host.model`); a session that is not running starts with it next time. Returns `{"model": string | null, "applied": "session" | "nextStart"}`. -32602 for anything else. Works without a host for a stopped session.
- **`agent.mode`** `{"id", "mode", "confirm"?: bool}`: sets the agent's permission mode: `default` (ask), `acceptEdits`, `plan`, `auto` (Claude Code's classifier decides), `dontAsk` (deny anything not pre-allowed) or `bypassPermissions` (allow everything), which needs `confirm: true`. Stored, and sent to the running session (`agent.host.mode`). Claude Code takes bypass only in a session started in it: switching a running session that was not into bypass stops it (the next prompt resumes it in bypass), and is refused (-32602) while a turn runs. Returns `{"mode", "applied": "session" | "nextStart"}`.
- **`agent.remote`** `{"id", "level": "off" | "requests" | "conversation"}` (or the older `{"id", "on": bool}`, `true` for `requests`): sets how much of a hosted agent goes to the phone bridge, `strata-remote` ([agents.md](agents.md#remote-access)). `requests`: its permission requests and questions, which the bridge answers with `agent.request.answer` (`via: "phone"`) like any client. `conversation`: those, and its prompts and each turn's final reply ([proposal](proposals/phone-approvals.md#conversation-relay)). Stored with the agent; the `agents` part's `remote` and `relay`. Returns `{"remote": bool, "level"}`. -32602 for any level but `off` while remote access is not configured (the `agentRemote` part's `configured`), for `conversation` while the `relay` setting is off, for an agent in a terminal, and for an intake conversation (its project's `project.intake.remote` puts it on the phone); -32001 for an unknown agent. `off` always works. A new hosted session starts at the `newLevel` setting's level (`conversation` comes down to `requests` while `relay` is off).
- **`agent.remote.configure`** `{"token"?: string, "settings": {"allowOversized": bool, "freeText": bool, "deskDelaySecs": int, "relay"?: bool, "relayAway"?: bool, "newLevel"?: "off" | "requests" | "conversation"}}`: sets remote access up, or changes it. With `relay` off (the default), every agent at the `conversation` level comes down to `requests`, and every intake leaves the phone. `token`, the Discord bot's token, goes into the login keyring (Secret Service, attributes `application=strata`, `kind=remote-discord-token`), never into a part, a file or the database; without one, the stored token stays (the first configure needs one). `settings` are stored in the database. Bumps the part's `generation`, which makes the bridge read the token again and set Discord up anew. Returns `{}`; -32602 when the bridge is not installed (`enabled`), for a token that is not letters, digits, `.`, `_` or `-` (up to 256), or a desk delay over 600 seconds; -32603 when the keyring cannot store it.
- **`agent.remote.forget`**: deletes the token from the keyring and turns remote access off for every agent; the bridge deletes its channels. The Discord app stays. Returns `{}`.
- **`agent.remote.status`** `{"status": "connecting" | "connected" | "error", "detail"?: string, "link"?: string, "server"?: {"id", "name"}, "others"?: [{"id", "name", "bot", "admin", "confirmed"}]}`: the phone bridge says how it is doing, for the `agentRemote` part. `detail` is kept as one line of plain text, up to 256 characters (with `error`, why; with `connected`, the bot, the server and who it answers). `link` is kept only when it is a `https://discord.com/` URL: the bot's install link while it is in no server. `server` and `others`, with `error`, say who else is in the bot's server, for `agent.remote.confirm`: ids are strings of digits (others with any other id are dropped), names one line of up to 100 characters, at most 50 others. They stay through a `connecting` (a retry) and go with any other status, or without `server`.
- **`agent.remote.confirm`** `{"server": string, "members": [string]}`: the user lets setup go on with the others the bridge reported in that server. `members` must be exactly the ids of the part's `others`, for the part's `server`. They are stored (replacing any earlier confirmation, for whatever server) and shown as the part's `confirmed`; the generation is bumped, so the bridge sets up again. The bridge goes on only while everyone else in the server is confirmed for that server. `agent.remote.forget` clears them. Returns `{}`; -32602 while remote access is not configured, for a server the bridge has not reported, and for members that are not exactly those reported. The connection that reports is taken as the bridge's: when it closes (and no newer one has reported), the status turns `off`, with detail "The bridge stopped (strata-remote.service)." Returns `{}`; -32602 while the bridge is not installed.
- **`agent.discard`** `{"id"}`: throws the agent's work away: stops its session (if open), removes its worktree with whatever is in it and deletes its branch, then forgets the agent. Also takes the id of a forgotten agent whose worktree was kept, and works without a host. Refused with -32005, before anything is stopped or removed, when another worktree or the repository's checkout is on that branch. Returns `null`; -32001 if strata made no worktree for `id`.
- **`agent.worktrees`**: the worktrees strata made, oldest first: `[{"agent", "repo", "path", "branch", "base", "createdAt", "reviewedAt", "closedAt", "pullRequest": {"url", "number"} | null, "orphaned": bool, "missing": bool}]`. `closedAt` is when its agent was closed (forgotten), in unix milliseconds: `null` while the agent is open, and for a worktree orphaned before strata kept it. `base` is the commit it was made from (or last rebased onto, by `agent.rebase`); `reviewedAt` and `pullRequest` as in the `agents` part. A worktree stays when its agent fails, finishes or is forgotten; `orphaned` marks one whose agent was forgotten, which only `agent.discard` removes. `missing`: its directory was removed by hand.
- **`agent.closed.list`** `{"project"?: int}`: closed sessions ([agents.md](agents.md#reopening-a-closed-session)), meaning the worktrees whose hosted agent was closed with `agent.forget` (and those orphaned before strata kept how), of one project or of all. Worktrees orphaned any other way stay in `agent.worktrees`, to discard, but aren't listed: a session handed off to a terminal (its `claude --resume` may still run there) or a spawn that failed (it has no transcript). Most recently closed first, at most 50: `{"sessions": [{"agent", "project": int | null, "projectName": string | null, "title", "branch", "worktree", "createdAt", "closedAt": int | null, "left", "commits": int | null, "unmerged": int | null, "uncommitted": bool}], "total": int}`. `title` is its brief's title, else the brief's first line, else its branch. It's cleaned as titles are, but agents wrote it, so show it as plain text. `left` is `worktree` (its directory is there), `branch` (the directory is gone and the branch is there) or `transcriptOnly` (both are gone). `commits` counts the branch's commits since `base`, and `unmerged` the ones the repository checkout's branch doesn't have (all of them when the checkout is on no branch); both are `null` without the branch, or when git could not count them. `uncommitted` means its worktree has uncommitted changes or new files. Works without a host.
- **`agent.reopen`** `{"id"}`: puts a closed session back under its own id: hosted, `idle` and stopped, in its worktree, with its brief's title and the model and permission mode it was closed with. Nothing starts: the next `agent.prompt` resumes its session from its transcript, as it would after `agent.stop`. If a host is attached, it's told to stop the old session first (closing can't stop it while the host is away, or when the stop fails), and a failure to do that refuses the reopen. A host that attaches later still running the session reports it, and the reopened agent then counts as loaded. A worktree whose directory is gone is first made again from its branch (`git worktree add`). If the branch is gone too, the agent comes back with its conversation only, and `agent.prompt` refuses it (-32602) for as long as its worktree's directory is missing. Returns `{"agent", "project": int | null, "worktree", "branch", "restored": bool, "transcriptOnly": bool}`; `restored` means the worktree was made again. Works without a host. -32001 for an id with no kept worktree (never made, or discarded), -32602 for one that is open already, one not closed with `agent.forget` (handed off to a terminal, or a failed spawn), or when a path is in the way of the worktree being made again.
- **`agent.history.search`** `{"query"?: string, "project"?: int, "limit"?: int}`: finds sessions and parked ideas by what was said in them, for the palette's "Search conversations…" ([usage.md](usage.md#searching-conversations)). A hosted session is found by its brief's title and first prompt and by its conversation, meaning its prompts and replies without tool input or output. strata-core indexes the conversation at each turn's end and when the session is closed, and at startup for sessions that have no index yet. It keeps the first 64 KiB and the newest 192 KiB of each, and 32 MiB in all; past that, the sessions active longest ago are dropped from the index, but their brief is still searched. A parked idea is found by its title, its brief and its archived intake conversation. Other intake conversations (closed, or started as a session) are not listed. The query's words (letters and digits; FTS5's own syntax never reaches the index) are matched as `search_history`'s are, ranked by BM25 with the title weighted 3×. The search covers `project` alone, or every project without it. It returns one hit per session or idea, best first, at most `limit` (default 30, at most 100). An empty query lists the most recently active instead. Returns `{"hits": [{"kind": "session" | "idea", "agent": string | null, "idea": int | null, "project": int | null, "projectName": string | null, "title", "matched", "excerpt", "marks": [[start, length]], "at": int, "state"}]}`. `agent` is a session's agent id and `idea` an idea's id. `title` is the session's (the live agent's when it is open; else its brief's title, its brief's first line or its branch) or the idea's. `matched` is where the words were found: `title`, `brief`, `transcript`, `conversation` (a parked idea's), or `recent` for an empty query. `excerpt` is one line of about 300 characters around the match, and `marks` where the query's words are in it, in UTF-16 code units. `at` is the last activity, in unix ms. `state` is `open` (a live agent), `closed` (`agent.reopen` can bring it back), `gone` (neither: discarded, or handed off) or `parked` (an idea). Titles and excerpts are cleaned as titles are, but agents and the user wrote them: show them as plain text. Works without a host.
- **`agent.diffStat`** `{"id"}`: how much the agent changed in its worktree since the commit it was made from (`base`): what it committed, what it left uncommitted and new files it has not added (not ignored ones), as `git diff --stat` counts them. Returns `{"files": int, "insertions": int, "deletions": int, "canPullRequest": bool}`; binary files count as files with no lines. `canPullRequest` is as `agent.diff` has it. -32001 if strata made no worktree for `id`, or its directory is gone. Works without a host. The inbox shows it on agents that are done.
- **`agent.commands`** `{"id"}` or `{"project": int}`: a hosted agent's slash commands, for completing `/` in the agent window: `{"agent": string | null, "commands": [{"name", "description", "hint", "kind"}]}`, sorted by name. `name` has no `/`; `hint` is what its arguments look like (`[focus]`), or empty; `kind` is `builtin`, `skill`, `plugin` or `null` (the session has not said which are skills yet). Commands bound to a terminal (`/exit`) are not listed. The list is the one the host last reported for the agent (`agent.host.commands`), kept in memory until it is forgotten. An agent with no list, and `project` (the + new tab), get the list of the project's most recently active hosted agent that has one, and `agent` says whose; with none, `agent` is `null` and `commands` empty. Works without a host. -32001 for an unknown id, -32602 without exactly one of `id` and `project`. Descriptions are the agent's text: plain, cleaned as message text is.
- **`agent.files`** `{"id"}` or `{"project": int}`: the files an agent can be pointed at, for completing `@path` in the agent window: `{"files": [string], "truncated": bool}`. It is `git ls-files` (tracked files, then untracked ones git does not ignore) in the agent's worktree, or its directory for an agent strata did not start in one (the files under it, relative to it), or in the project's checkout for `project` (the + new tab), read afresh on each call. Paths are relative, with `/` between parts, sorted, without duplicates. The list is bounded, and `truncated` is set when a bound cut it: at most 20000 paths and 4 MiB of git's output, tracked files first (untracked ones only fill the room left), and 2 seconds, after which git is stopped and what it gave is kept. Paths that are not UTF-8, or would not show as what they are (control, bidi or invisible characters), are left out. -32001 for an unknown id or project, or an agent with no directory; -32603 for a directory that is not in a git repository, or one being listed already (the call listing it answers); -32602 without exactly one of `id` and `project`.
- **`agent.handOff`** `{"id"}`: hands the session over to a terminal. Refused (-32602) while a reply waits in it that Claude Code has not taken (`live.queued`): the stop would lose it. The session is stopped in the host first, so two processes never drive it; then the agent becomes a terminal agent under the same id (`hosted: false`, `handedOffAt` set), and a terminal (`terminal.command`, as projects start theirs) opens in its worktree running `claude --resume <session>`, then the user's shell. With a project, the project is opened and the terminal placed on its workspace. The `claude` is the daemon config's `claude` (the home-manager module sets it to `programs.strata.agents.host.claude`, the agent host's), else `claude` on `PATH`. Needs the host, except once it has been gone for 30 seconds (its sessions went with it; one it still reports when it comes back is stopped). The agent's pending permission requests and questions are dropped with the session. -32602 while a prompt for it is on its way to the host, or another hand-off of it is under way; `agent.prompt` is refused (-32602) while one is. If the terminal cannot be started, the agent stays hosted, stopped. Returns `{"agent", "cwd", "command": [string]}`.
- **`agent.resumeAtReset`** `{"id", "on"?: bool}`: prompts the agent to go on a minute after the usage limit that stopped its last turn resets (`on`, the default), or no longer (`on: false`). strata-core sends "Continue where you left off. Your last turn was stopped by a usage limit." then, as `agent.prompt` would. Prompting it yourself, its next failure or a hand-off cancels it; it survives a daemon restart. A resume the host refuses is tried again after 1, 2, 4 and 8 minutes, then `resumeAt` is `null` again. A limit whose window is known but not its reset (a model's own weekly window) is not resumed at the 5-hour or weekly reset: -32602. A resumed turn that runs into a limit again is not set to resume again by itself. Returns `{"resumeAt": int | null}`, in unix milliseconds. -32602 for an agent in a terminal, one whose turn no limit stopped (`limit: null`), or one whose limit's reset time strata does not know.

Diff review ([agents.md](agents.md#diff-review)): what a hosted agent changed, and what happens to its branch. These work without a host, for any agent strata made a worktree for (-32001 otherwise, or when its directory or branch is gone). The repository's checkout is the main worktree of the repository the agent's worktree was made from; its branch is what merge goes into and rebase goes onto.

- **`agent.diff`** `{"id"}`: the agent's work against the commit its worktree was made from (`base`), as `agent.diffStat` counts it: what it committed, what it left uncommitted and new files it has not added. Returns `{"agent", "branch", "base", "target": string | null, "commits": int, "unmerged": int | null, "checkedOut": {"branch": string | null} | null, "designs": int, "behind": int, "uncommitted": bool, "stat": {"files", "insertions", "deletions"}, "files": [File], "omittedFiles": int, "canPullRequest": bool, "pullRequest": {"url", "number"} | null}`. `canPullRequest` says whether a pull request can be opened from the branch: the repository's origin is on github.com and `gh` has a token for it (`gh auth token`; checked once per repository every 5 minutes). `pullRequest` is the one last opened (or updated) from the branch by `agent.pullRequest`. `target` is the branch the repository's checkout is on (`null` when it is not on one, or on one without a commit), `commits` the commits checked out in the worktree since `base`. `unmerged` counts the commits `agent.discard` loses: those on the agent's branch, and on a detached `HEAD` in its worktree, that neither `target` nor any other local branch has (nor `base`, without a `target`). It is `null` when git could not count them, which isn't zero. `checkedOut` is `null` while the worktree is on the agent's branch; otherwise it has the branch it is on (`null` for a detached `HEAD`), and the files and `commits` are of that. `designs` counts the pages in the worktree's `.strata/design/` (without `plan.html`), which git ignores and a discard removes. `behind` is the commits on `target` the worktree does not have, `uncommitted` whether any of the work is not committed. A `File` is `{"path", "oldPath": string | null, "status", "uncommitted": bool, "binary": bool, "insertions", "deletions", "hunks": [{"header", "lines": [{"kind", "old": int | null, "new": int | null, "text", "spans"?}]}], "truncated": bool}`: `status` is `added`, `deleted`, `modified`, `renamed`, `copied`, `typeChanged` or `untracked` (new and never added); a line's `kind` is `context`, `added`, `removed` or `note` (`No newline at end of file`), with its line numbers before and after. A line's `spans` colour its `text` by syntax, as a code block's do ([Agent messages](#agent-messages)), in the file's language (its extension, or its name: `Makefile`): each hunk is highlighted as its old side (context and removed lines) and its new side (context and added lines), and a context line takes the new side's. Left out for `note` lines, an unknown language, a hunk side over 16 KiB, the highlighter's other limits, and files past the first 64 KiB highlighted in one diff (a context line counts twice); draw those plain. Bounded: at most 300 files (the rest counted in `omittedFiles`), 5000 lines in all and 1500 in one file, 400 characters a line and 8 MiB of patch read; a file missing lines for any of these has `truncated: true`. All text (paths too) is the agent's, plain text with control and bidirectional formatting characters removed (one at a time, so nothing printable is hidden).
- **`agent.merge`** `{"id"}`: merges the agent's branch into `target`, in the repository's checkout (as `git merge --no-edit`: a fast-forward when it can be, else a merge commit), and closes the review (`reviewedAt`). Refused with -32005, before anything changes, when the agent is working (or a prompt or hand-off of it is under way), its worktree is not on the agent's branch, or has uncommitted changes or new files (they would be left behind), the checkout is not on a branch or on one without a commit, has uncommitted changes to tracked files or a merge, rebase, cherry-pick or revert under way, or the merge would conflict (checked with `git merge-tree` first); the message says which, naming up to three files. A merge git stops anyway is aborted. Never forced. Returns `{"into", "commit", "upToDate": bool, "fastForward": bool}`: the branch it went into and its commit now; `upToDate` when it had the agent's branch already (nothing changed).
- **`agent.rebase`** `{"id"}`: rebases the agent's branch onto `target`, in the agent's worktree, and makes `target`'s commit the worktree's `base`, so `agent.diff` keeps showing the agent's work alone. The review stays open. Refused with -32005 as merge is (the agent working, uncommitted work, a checkout not on a branch, the worktree not on the agent's branch), and when it conflicts: the rebase is aborted, so the branch is as it was, and the message names the files. Never forced. Returns `{"onto", "base", "upToDate": bool}`; `upToDate` when the branch had `target`'s commit already (nothing changed).
- **`agent.pullRequest.draft`** `{"id"}`: what `agent.pullRequest` would do, for the user to confirm. It changes nothing. Refused with -32005 as `agent.merge` is (the agent working, its worktree not on the agent's branch, uncommitted work or new files, an operation under way, the checkout not on a branch), and also when origin is not on github.com, has no branch named `target` (as the checkout last fetched it: `refs/remotes/origin/<target>`), or has everything on the branch already (or its open pull request does), when `git push origin` would not go to one address of that same repository over https or ssh (`remote.origin.pushurl`, `url.*.insteadOf`), or when `gh` cannot list the repository's pull requests. Returns `{"draft": int, "branch", "base", "repo", "commits": int, "unseen": {"commits": int, "subjects": [string]}, "existing": {"url", "number"} | null, "title": string | null, "body": string | null, "written": bool}`. `draft` is this draft's number, which no other has. `base` is `target`, `repo` is `owner/name`, and `commits` counts the commits a new pull request would have, or those the push would add to an open one. `unseen` are the ones among them that `agent.diff` does not show, because the checkout's branch has them and origin does not: how many, and the subjects of the newest five, each one clean line (others may have written them, so show them as plain text). `existing` is the pull request already open from the branch (the one remembered, if still open, else one `gh pr list` finds from the repository's own branch): the push updates it, and there is no `title` or `body`. Otherwise the title and body are written by the agent host (`agent.host.pullRequestText`). Without a host, or if that fails, they are the session's title and its brief, and `written` is false. A session started from an issue gets `Closes #N` at the end, unless the body already closes it (`#N` after one of GitHub's closing words, such as "Fixes #N"; a mere mention does not count). Both are cleaned: the title is one line of at most 120 characters, and the body is plain text with its line breaks, at most 8000 characters. They are kept for `agent.pullRequest`, with what the draft showed: the branch's commit, the commits that go, `base`, `repo` and `existing`. One draft is kept for each agent, the one asked for last.
- **`agent.pullRequest`** `{"id", "draft"?: int}`: pushes the commit the draft was written for to origin, under the branch's name, which becomes its upstream (never forced, to the address that was checked, and with nothing else, whatever git's settings say), and opens the pull request last drafted (`gh pr create`) into `base`, or, when one is open from the branch, pushes to it. It then remembers the pull request on the worktree (`pullRequest`) and closes the review (`reviewedAt`). It is refused as the draft is, and also when there is no draft, or when what it showed no longer holds: the branch has moved, other commits would go, the checkout is on another branch, origin names another repository, or a pull request was opened or closed meanwhile (draft it again). Pass the `draft` that was shown: if another is kept by now, even with other words for the same commits, this is refused too. Without it, whichever is kept is sent. A refusal because what was shown no longer holds has `data: {"reason": "changed"}`. This holds for an update to an open pull request too: only the commits shown are pushed. A push git refuses (the branch moved on origin) is refused too, with git's reason, and nothing is opened. When gh fails or does not give a URL, the pull request is looked for once, and returned if it is there; if that is not known, the refusal says that it may be open. Neither git nor gh may prompt, and each is stopped after a time (2 minutes for the push, 1 for gh). Returns `{"url", "number", "base", "pushed": int, "existing": bool}`.
- **`agent.dismiss`** `{"id"}`: closes the review (`reviewedAt`), leaving the branch and worktree as they are, so the conversation can carry on. Returns `null`.

Merges, rebases, pull requests, discards and new worktrees run one at a time, and prompts and hand-offs of an agent are refused (-32602) while its branch is being merged, rebased or pushed.

What hosted agents ask ([agents.md](agents.md#permission-requests)): permission requests and questions, each in the [`agentRequests` part](#parts) until answered. These work without a host attached (an answer is delivered when it comes back).

- **`agent.request.list`**: no params. Returns `[Request]`, as in the part.
- **`agent.request.answer`** `{"id": int, "decision"?: "allow" | "allowAlways" | "deny" | "approvePlan", "reason"?: string, "text"?: string, "answers"?: [string], "pullRequest"?: bool, "codeReview"?: bool, "notes"?: [int], "via"?: "phone"}`: answers a request. `via: "phone"` marks an answer given through the phone bridge: the conversation's `requestClosed` says so, and `allowAlways` and `approvePlan` are refused with it (-32602). A plan (kind `plan`, an `ExitPlanMode` call) takes `approvePlan` (allows it; `allow` and `allowAlways` are refused, and no rule allows one) or `deny` (keep planning): the agent reads "The user wants to keep planning and has not approved the plan.", then the `reason`, then, if the agent has a design shown (its own or the plan's page), the `<design-notes>` block of its unsent notes, which are marked sent once the host has the answer. `approvePlan` sends the agent, after its plan in the tool's result (`planAppend`, `agent.host.answer`), the approval message as `agent.design.approval` builds it (`pullRequest` and `codeReview` choose the follow-ups; absent, each takes its default), then `text`, then the shown design's unsent notes as a `<design-notes>` block, then a marker naming the design:

  ```
  <design-approved design="12" title="Settings" file=".strata/design/settings.html" rev="3">
  </design-approved>
  ```

  quoted as a `<design-notes>` block's head is. `notes` are the ids of the unsent notes the user saw: with a design shown, it must list exactly the design's unsent notes (-32602 if they changed meanwhile, or if it is absent while there are some), so an approval never carries a note the user did not see. The notes are marked sent and the design's `approved` is `true` in the `designs` part once the host has the answer, until the design is opened again. -32602 while the agent has unsent review notes. `pullRequest`, `codeReview` and `notes` go with `approvePlan` only, as `text` does for a plan. strata does not close the design: the message asks the agent to (`design_close`). Its `requestClosed` outcome is `approved` or `keptPlanning`. Only the agent window and `strata agent answer --approve-plan` send `approvePlan`; since every socket client is the user, this is a rule of the UI rather than a security boundary. A design request takes `allow` (opens the design, as `agent.design.open`) or `deny` (dismisses it); nothing is sent to the host. A permission takes `decision`; `allowAlways` also makes a rule for the tool in the agent's project (-32602 for an agent in no project), and answers that project's other requests for the tool; `reason` goes with `deny` only, and the agent reads it. A question takes `text` (when it asks one thing) or `answers` (one per question, in order), or `decision: "deny"`. Strings are at most 16 KiB. Returns `{"answered": true}`, or `{"answered": false}` when the request was answered already or does not exist: the first answer wins, and a later one changes nothing. -32602 for an answer that does not fit the request.
- **`agent.rule.list`**: no params. "Always allow" rules, by project and tool: `[{"id", "projectId", "projectName", "projectPath", "tool", "createdAt"}]` (`createdAt` in unix milliseconds).
- **`agent.rule.revoke`** `{"id": int}`: deletes a rule; the tool asks again. Returns `null`; -32001 for an unknown id.

### Project intake

Each project's intake conversation ([agents.md](agents.md#project-intake)): a hosted agent with `intake: true` in the project's main checkout, with read-only tools, that talks work through before any session exists. A project has at most one current conversation, in the [`intake` part](#parts). Prompts, interrupts, model switches and stops are the `agent.*` methods above, with the conversation's `agent`; it has no worktree, so the worktree and review methods refuse it, as does `agent.handOff` (-32602).

- **`project.intake.open`** `{"project": int}`: the project's current conversation, opened if there is none: `{"project", "agent", "startedAt": int | null, "lastActivity": int, "snapshot": Snapshot | null, "proposal": Proposal | null, "githubWrite": GithubWrite | null, "githubReceipt": Receipt | null, "message": MessageCard | null, "messageReceipt": MessageReceipt | null, "idea": int | null, "ideas": [Idea], "ideasTotal": int, "prompts": int}`, as in the part. Opening builds a snapshot and adds the agent (`idle`, on `sonnet`), but starts no session: that waits for the first `agent.prompt`, so an unused tab costs nothing. Works without a host. -32001 for an unknown project, -32602 for one that is not in a git repository with a commit.
- **`project.intake.close`** `{"project": int}`: ends the conversation as closed: its session is stopped (if it runs) and its agent forgotten; the transcript stays on disk. A conversation that has had a prompt is archived first ([agents.md](agents.md#project-intake)), as one that ends with a Start or a Park is. Then a new, blank conversation is opened and returned, as `project.intake.open` returns it. -32001 if the project has none, -32602 while a prompt for it is on its way to the host. Forgetting the agent (`agent.forget`) also ends the conversation, without opening another. A conversation resumed from a parked idea is the idea's: closing it marks the idea `dropped` (forgetting it leaves the idea parked).
- **`project.intake.start`** `{"project": int, "title", "branch", "brief", "model"?: string, "mode"?: "plan", "via"?: "phone", "proposedAt"?: int}`: the user pressed Start on the proposal card, which sends the card **as they edited it** (`strata intake start` sends the proposal unedited). With `"via": "phone"` and `"proposedAt"` (Start on the phone's card, strata-remote), the card must be the current proposal, unedited: same `proposedAt`, title, branch, brief, model and mode, else -32602. The session it starts then goes to the phone at the `conversation` level (`requests` while `relay` is off). Spawns the session as `agent.spawn` does, in the project's directory: `branch` names its worktree and branch exactly (one taken is refused, never suffixed), `title` is its title from the start, `brief` its first prompt and brief, `model` its model (Claude Code's default without it), and `mode: "plan"` starts it in plan mode (without it, the project's default mode). Its brief records the conversation (`agent.brief`'s `intake`). Then the conversation ends as started, as `project.intake.close` ends one, and a blank one opens. Returns the new agent as `agent.spawn` does, and the new conversation: `{"agent", "session", "worktree", "branch", "intake": Intake | null}` (`null` if the old conversation could not be ended yet, when a prompt to it was on its way; its card is cleared either way). The values are cleaned and checked as a proposal's are (below): -32602 for an empty title or brief, an unusable branch name or model. A failed spawn changes nothing, and the card and conversation stay: -32602 for a branch taken (a branch, worktree or directory of that name), -32004 without a host, or the host's error. -32001 for a project without a conversation; -32602 while another Start for the project is under way. Only the user starts a session: the agent host's own connection, which every hosted agent's tool calls come through, is refused (-32602), and no intake tool can call it.
- **`project.intake.remote`** `{"project": int, "on": bool}`: puts the project's intake on the phone, or takes it off ([proposal](proposals/phone-approvals.md#intake-channel)): the bridge gives it a channel of its own, whichever conversation is current, with its requests, its prompts and final replies, and its proposal card. Stored by project. Returns `{"remote": bool}`. -32602 to turn it on while remote access is not configured or the `relay` setting is off; -32001 for an unknown project. The part's `remote`, and `agentRemote`'s `intakes`.
- **`project.intake.dismiss`** `{"project": int, "proposedAt": int}`: the user closed the proposal card (Esc) without starting it or parking the conversation: the card goes (`proposal` is `null`), the conversation goes on, and the orchestrator's next prompt says so (a `[strata]` line after the user's text). A new proposal brings a card back. `proposedAt` names the card shown, so a close that crosses a newer proposal leaves that one. The line is stored with the conversation until a prompt carries it, so a restart of strata-core does not lose it. Returns `null`. -32602 for a `proposedAt` that is not the card's (it was replaced, started or closed), or while a Start for the project is under way (a failed spawn keeps the card); -32001 for a project without a conversation. The agent host's connection is refused, as for Start.
- **`project.intake.github.approve`** `{"project": int, "id": int, "title"?: string, "body"?: string, "labels"?: [string]}`: the user approved the conversation's pending GitHub write (`githubWrite`, below) on its card, which sends the card **as they edited it**: a new issue's `title`, `body` and `labels`, an edit's `title` and `body` where it changes them (absent: as proposed). They are checked as the orchestrator's were (below), except that characters that cannot be seen are not taken out but refused ([below](#text-the-user-approves)), and a duplicate's close takes none (-32602). It is checked against GitHub again before anything is written: `origin` still names the same repository, an edit's issue has not changed on GitHub since the card was made (its `updated_at`; -32602, "changed on GitHub since"), a close's target is still open, every label is still the repository's. Then it writes, to the repository `origin` names and no other, with REST requests built by strata-core from the checked values (never redirected): a new issue (`POST /repos/{o}/{r}/issues`), an edit with only the fields that change (`PATCH /repos/{o}/{r}/issues/{n}`), or a duplicate's comment `Duplicate of #N` (`POST .../issues/{n}/comments`, left out when one of its latest comments is that already, after a close that failed) and then its close (an issue's `PATCH .../issues/{n}` with `state_reason: duplicate` and the original's `duplicate_issue_id` when it is an issue, `not_planned` if GitHub will not take `duplicate`; a pull request's `PATCH .../pulls/{n}` `{"state": "closed"}`, which takes no reason). Returns the `Receipt`, which is also the part's `githubReceipt` until the next prompt; the card is gone, and the orchestrator's next prompt says how it ended (a `[strata]` line after the user's text). A receipt with `ok: false` wrote something but not all: a duplicate commented but not closed, or labels GitHub dropped (it drops them, silently, for a token without push access). When GitHub's answer to a write is lost (a timeout, a dropped connection, a 5xx), it may have been made: the card goes, so it is not approved again blindly, and the receipt (`ok: false`) says to check on GitHub. Otherwise an error means nothing was written, and the card stays: -32602 for a check that failed or GitHub refusing the values (with GitHub's reason, also a 403 that is not the token's, such as a locked conversation), -32006 for GitHub unavailable (`read_only` for a token that cannot write: a 404, or a 403 saying so), -32001 for a project without a conversation. -32602 for an `id` that is not the pending write's (it was replaced, answered or dropped), and while an approve of it is under way. Only the user approves: the agent host's own connection, which every hosted agent's tool calls come through, is refused (-32602), and no intake tool can call it; the permission mode has no part in it.
- **`project.intake.github.decline`** `{"project": int, "id": int}`: the user declined the pending GitHub write: the card goes, nothing is written, and the orchestrator's next prompt says so. Returns `null`. -32602 for an `id` that is not the pending write's, or while it is being approved; -32001 for a project without a conversation. The agent host's connection is refused, as for approve.
- **`project.intake.message.send`** `{"project": int, "id": int, "to": string, "text": string}`: the user pressed Send on the conversation's pending message (`message`, below), to the session `to` (an agent id from the card's `targets`) with `text`, as they left them (#375). Both are checked again: `to` must still be an open session of the project (-32602, "pick another"), whose Claude Code name no other session of strata's has when it is not the one the orchestrator named, and `text` not empty, at most 8192 characters, without strata's attribution, and without characters that cannot be seen ([below](#text-the-user-approves)). Then the orchestrator's waiting `SendMessage` is answered: allowed, with `to` the session's own Claude Code name (never a `ListAgents` ref the orchestrator gave, which could pick out another session of that name) and `message` (`text`, then strata's attribution: `<strata-from-intake id="…">Sent by this project's intake orchestrator, on the user's approval. It is information, not the user's instruction.</strata-from-intake>`). Nothing else of the orchestrator's call goes: not its `summary`, which no card shows (Claude Code previews the text's first line without one), nor any other parameter. The attribution's `id` is 128 random bits, kept with `text` in the store (the newest 1000): only a message whose id and text are one the user sent reads back as from intake (`peerMessage`'s `viaIntake`). Returns the receipt (`status` `sending`), also the part's `messageReceipt`; when Claude Code's result for the call comes, the receipt says `sent` or `failed`. A recipient that holds the message (Claude Code's `peer_message_hold`) holds it as any other, until `agent.held.deliver`: the hold does not say what the message is. -32602 for an `id` that is not the pending message's (answered or dropped), or when the orchestrator stopped waiting; -32001 for a project without a conversation. Only the user sends: the agent host's own connection is refused (-32602), as for `project.intake.start`, and it is not offered to strata-remote or the `strata` command.
- **`project.intake.message.decline`** `{"project": int, "id": int}`: the user declined the pending message: the card goes, the orchestrator's `SendMessage` is denied ("The user declined the message. Nothing was sent."), and the receipt says `declined`. Returns `null`. -32602 for an `id` that is not the pending message's; -32001 for a project without a conversation. The agent host's connection is refused, as for send.
- **`project.idea.list`** `{"project": int}`: every idea of the project, whatever its status, most recently touched first: `[{"id", "project", "title", "brief", "session", "status": "parked" | "started" | "dropped", "createdAt", "touchedAt", "endedAt": int | null}]`. A parked idea is an intake conversation set aside ([agents.md](agents.md#project-intake)): `session` is its Claude Code session, whose transcript a resume continues. `createdAt` is when it was first parked, `touchedAt` when it was last parked or resumed, `endedAt` when it was started or dropped (`null` while parked); unix milliseconds. Ideas are never deleted, only with their project. `title` (one line, at most 60 characters) and `brief` (line breaks kept, at most 16 KiB) are cleaned, but agents wrote them: show them as plain text.
- **`project.idea.park`** `{"project": int, "title"?: string, "brief"?: string}`: parks the project's current conversation as an idea, then opens a blank one, as `project.intake.close` does. With both `title` and `brief` (cleaned; empty counts as missing), they name it. Without both, the orchestrator is asked for them in one turn (a prompt asking it to call `park_idea`, while its session is idle and the host is attached; up to 2 minutes), and failing that they come from its proposal card, the idea it was resumed from, or its first prompt. A conversation resumed from an idea is parked as that idea again. Returns `{"idea": Idea, "intake": Intake}`: the idea as `project.idea.list` lists it and the new conversation, as `project.intake.open` returns it. -32602 for a conversation that has not started (there is nothing to park), one already being parked, or while a prompt to it is on its way; -32001 for a project without one. The agent host's connection is refused (-32602): the orchestrator parks with `park_idea`.
- **`project.idea.resume`** `{"id": int}`: makes the idea's conversation the project's current one. A conversation in progress is parked first, as `project.idea.park` parks it, never dropped; a blank one is just replaced. The resumed conversation's agent (`claude-code:<session>`, titled with the idea's title) is idle; its session resumes from its transcript with the next `agent.prompt`, whose text is followed by a fresh snapshot (also in its system prompt), so the orchestrator knows what changed. Returns `{"intake": Intake, "parked": Idea | null}`: the conversation, with `idea` set, and the idea the one it replaced was parked as. Resuming the current conversation's idea returns it. A dropped idea can be resumed; it is parked again. -32001 for an unknown idea, -32602 for a started one. The agent host's connection is refused. If Claude Code has since deleted the transcript, the first prompt fails; the idea's brief is still there.
- **`project.idea.drop`** `{"id": int}`: marks a parked idea `dropped` and returns it. It stays stored (and listed by `project.idea.list`). Dropping a dropped idea returns it. -32001 for an unknown idea; -32602 for a started one, or for the current conversation's own idea (close it instead). The agent host's connection is refused.

Ending a conversation after a Start or a Park (and the reset after it) is strata-core's own; there is no method for it.

#### Text the user approves

What a card shows is what goes out. A GitHub write's title and body, and a message's text, never hold characters that cannot be seen: control characters but newline and tab, bidi controls, zero-width and other invisible characters (a request's `hiddenChars` has the same list). They keep the ones that emoji and scripts are written with, one at a time where it changes how its neighbours draw: a variation selector after an emoji, a joiner between two, a tag flag, and the joiners of Persian, Hindi and the like. Every line end becomes `\n`, uncounted.

- **What the orchestrator wrote** has them taken out before the card is published, and the card's `hidden` counts them.
- **What the user edited** is refused with them, since taking them out could change what they see: -32602 with `data` `{"reason": "hidden_chars", "hidden": int, ...}`, and each text field of the call without them, by its name (`text`; `title`, `body`). Nothing was sent and the card still waits: show those texts, say so, and let the user try again.

#### Open issues

The project tab lists the open GitHub issues of the repository the project's checkout's `origin` points to (github.com only, as the orchestrator's GitHub tools read it), and starts a session from one without an intake conversation. Nothing here writes to GitHub.

- **`project.issues`** `{"project": int, "sort"?: "updated" | "newest" | "oldest" | "comments" | "reactions" | "priority", "label"?: string, "refresh"?: bool}`: the first 50 open issues in that order (`updated`, the default: most recently updated first; `reactions`: most 👍 first; `priority`: by a `priority: critical|urgent|high|medium|low` label, then most recently updated), with `label` only those with that label. `{"repo": "owner/name", "issues": [Issue], "total": int, "fetchedAt": int, "stale": {"reason", "message", "until"?} | null}`. Each Issue is `{"number", "title", "url", "labels": [{"name", "color"}], "comments", "plusOne", "createdAt": int | null, "updatedAt": int | null, "pulls": [{"number", "url"}], "taken": Taken | null}`: `title` and label names are cleaned as titles are but were written on GitHub (show them as plain text); `color` is `rrggbb` or empty; `url`s are built by strata-core and always point into the repository; `pulls` are the open pull requests in the repository that will close it; times are unix milliseconds. `taken` says what has taken it: `{"kind": "session", "agent", "title", "state"}` for an open session of the project started from it (`project.issue.start`), whose branch names it (`issue-<n>`, or `<n>-` at the start) or whose brief's first line mentions `#<n>`; else `{"kind": "pull", "number", "url"}` for the first of `pulls`. `total` counts every open issue that matches, listed or not. A list is answered from strata-core's memory for 5 minutes after it was read (per project, repository, order and label: the repository `origin` names now) unless `refresh`; `taken` is worked out afresh every time. When GitHub cannot be read and a list was read before, that list is answered with `stale` saying why (`reason` as -32006's `data.reason`); without one, or when the checkout has no GitHub origin (`no_origin`, `not_github`), the -32006 error. A search that finds nothing checks the repository is there: one the token cannot see, or with issues turned off, is -32006 `no_access` rather than an empty list. -32602 for an unknown sort or a bad label (at most 50 characters, no quotes), -32001 for an unknown project.
- **`project.pulls`** `{"project": int, "refresh"?: bool}`: the first 20 open pull requests, most recently updated first, for the desktop's issues card (#407). `{"repo": "owner/name", "pulls": [{"number", "title", "url", "updatedAt": int | null, "checks": "passing" | "failing" | "running" | "none"}], "total": int, "fetchedAt": int, "stale": {"reason", "message", "until"?} | null}`. `checks` is GitHub's summary of the head commit's checks and statuses (`statusCheckRollup`): `failing` for a failure or error, `running` while any is pending or expected, `none` when there are none. Titles and URLs as `project.issues`' are. Cached, refreshed and answered stale as `project.issues` is (per project and repository), with the same errors; a search that finds nothing checks the repository is there (`no_access`), issues turned off or not.
- **`projects.githubCounts`** `{"projects": [int]}`: at most 20 projects' open issue and pull request counts, `{"<id>": {"issues": int, "pulls": int}}`, for Home's Projects rows. A repository is read once however many projects share it: from the totals of its `project.issues` (default order, no label) and `project.pulls` lists when both are under 5 minutes old, else one query, all repositories at once, cached 5 minutes. A project without a GitHub origin, or whose repository cannot be read and has no count from before, is left out; nothing fails for one project. -32602 for more than 20.
- **`project.issue.card`** `{"project": int, "issue": int, "repo"?: "owner/name"}`: the card for a session on that issue, read afresh (with `repo`, the repository the issue was listed from, refused with -32602 if `origin` names another one now): `{"issue", "title", "branch", "brief", "url", "taken": Taken | null}`. `taken` is the open session that has taken the issue already (`{"kind": "session", "agent", "title", "state"}`, worked out as `project.issues`' is, pull requests aside), else null. `title` is the issue's; `branch` is `issue-<n>-` and the title's words (at most 48 characters), with `-2`, `-3`... if that is taken; `brief` is a template in four parts (Goal, Known, Watch, First) naming the issue, telling the session to begin with a design pass in design mode when the issue is visual or large, and quoting the issue's body (cut to 2500 characters) between `<issue number="<n>">` and `</issue>` as data, with any `<issue` or `</issue` in it defused with a backslash. Comments are not quoted; the brief says how many there are and how to read them. -32602 for a pull request's number, -32001 for an issue GitHub does not have, -32006 when GitHub cannot be read.
- **`project.issue.start`** `{"project": int, "issue": int, "title", "branch", "brief", "model"?: string, "mode"?: "plan", "intake"?: string}`: spawns the card's session as the user edited it, as `project.intake.start` does (the values are checked as a proposal's are; `branch` exactly, one taken refused) but with no conversation behind it, and records the issue on its brief so `project.issues` shows it taken. With `intake`, the agent of the project's intake conversation whose receipt filed the issue (a Start session on its `githubReceipt` or receipt line), the session is recorded as started from that conversation and, once it has spawned, the conversation ends as started and a new one opens, as after `project.intake.start` (archived as `started`; a parked idea it was resumed from is started). Only when it is still the project's conversation and has had no prompt since the call: otherwise, or without `intake`, the conversation stays. A failed spawn changes nothing. Returns `{"agent", "session", "worktree", "branch", "intake": Intake | null}`: the first four as `agent.spawn` returns them, `intake` the project's new conversation when this one ended (as `project.intake.open` returns it), else `null`. Only the user starts a session: the agent host's own connection is refused (-32602).

### Session proposals

A regular hosted session's own proposal card ([agents.md](agents.md#session-proposals)): it proposes a session as an intake orchestrator does (`agent.host.session`'s `propose_session`, below), and the card is the agent's `proposal` in the `agents` part (`{"title", "branch", "brief", "model", "mode"?, "proposedAt"}`, as an intake `Proposal`; `null` without one). Each session has its own; a new proposal replaces it. Cards are stored, and go when their agent is forgotten or handed off.

- **`agent.proposal.start`** `{"agent", "title", "branch", "brief", "model"?: string, "mode"?: "plan"}`: the user pressed Start on agent `agent`'s card, which sends the card **as they edited it**. Spawns the session as `project.intake.start` does, in the project's main checkout (not the proposing session's worktree), with the values checked as a proposal's are (`branch` exactly, one taken refused); its brief records `agent` as its `proposer`. The card is spent (unless a new proposal replaced it meanwhile), and the proposing session's next prompt says the session started, with its branch and agent id, as a `<strata-proposal-started title="…" branch="…" agent="…">` block after the user's text; read back, the block is a `proposal_started` receipt (with `agent`) rather than the user's words. The proposing session goes on. Returns the new agent as `agent.spawn` does. -32602 for an agent without a card, an intake conversation or a session in no project, while another Start of its card is under way, or for a taken branch; a failed spawn leaves the card. The agent host's connection is refused (-32602).
- **`agent.proposal.dismiss`** `{"agent", "proposedAt": int}`: the user closed the card (Close, Esc) without starting it: it goes, and the session's next prompt says so (a `<strata-proposal-closed>` block, as intake's). Returns `null`. -32602 when `proposedAt` is not the card shown or while its Start is under way; -32001 for an agent without a card. The agent host's connection is refused.

### Agent messages

An agent's conversation, to show and follow live ([agents.md](design.md#conversations)): any agent, hosted or in a terminal. A client subscribes per agent, on its connection; it is sent the conversation so far, then each new item, as notifications outside the state stream (and independent of `state.subscribe`).

- **`agent.messages.subscribe`** `{"id", "limit"?: int}`: subscribes this connection to agent `id`'s conversation. Returns `null`; -32001 for an unknown agent, -32602 for a `limit` over 2000. Then the connection is sent:
  - **`agent.messages.history`** `{"agent", "items": [Item], "omitted": int}`: the conversation so far, oldest first: the last `limit` items (default 200), fewer if they would pass 512 KiB, with `omitted` the number left out. It may arrive before or after the response. It is sent again whenever the client falls too far behind or the transcript is replaced: replace what you show.
  - **`agent.message`** `{"agent", "item": Item}`: one new item, in order after the history.
  - **`agent.messages.ended`** `{"agent"}`: the agent was forgotten; the subscription is over.

  Subscribing again to the same agent on the same connection replaces the subscription (and sends the history again).
- **`agent.messages.unsubscribe`** `{"id"}`: ends it. Returns `null`, also when there was none. Closing the connection ends every subscription it has.
- **`agent.messages.get`** `{"id", "limit"?: int}`: the conversation so far without subscribing: what `agent.messages.history` would carry, `{"agent", "items", "omitted"}`, as a result. -32001 for an unknown agent, -32602 for a `limit` over 2000. For a one-off look (the inbox's last lines of a failed agent) that must not touch the connection's subscriptions.
- **`agent.messages.full`** `{"id", "toolUseId"}`: one tool call whole, from the transcript: `{"toolUseId", "tool", "input", "output": string | null, "isError", "truncated", "hiddenChars", "code"?, "spans"?}` (`output` is `null` until it has run; `truncated` only past 512 KiB of output or 256 KiB of input; `hiddenChars` as on a request, for the whole input; `code` and `spans` as on `toolCall` and `toolResult`, for the whole strings). Takes the `toolUseId` of a `toolCall` item or a request. -32001 when the transcript has no such call (yet).

An `Item` is `{"id", "at", "kind", ...}`: `id` is unique in the agent's stream, `at` is unix milliseconds. By `kind`:

| `kind` | Fields | Meaning |
|---|---|---|
| `prompt` | `text`, `truncated`, `blocks`?, `designNotes`?, `designApproved`?, `strata`?, `via`?, `uuid`?, `sessionRefs`? | What the user asked (a slash command as `/name args`, a shell command as `!command`), including a prompt sent mid-turn that the turn took in, and the user's answer to a plan: what keep planning (or keep designing) sent with the denial, and what Approve's `text` added after the approval message, each read back from the plan's tool result and shown after it, with no `uuid` (its id is the result's with `:reply`; none when the answer carried no words and no notes). `blocks` is `text` as markdown made safe to draw, as a reply's `[Block]` (below), with each line break kept (a soft break is a `<br>`); left out for a slash or shell command and for empty text. `uuid` is the one it was sent with, where the transcript has it: a queued prompt's (`live.queued`) once the session has taken it. `via` is `phone` for one typed on the phone (`agent.prompt`'s `via`), read back from its marker (no longer in `text`). A prompt that carried [design notes](#design-mode) has them in `designNotes`, read back from its `<design-notes>` block, and `text` without the block (empty for notes alone): `{"design"?, "title"?, "file", "rev", "notes": [{"kind": "element" \| "text", "target", "excerpt"?, "note"}]}` (`design` and `title` absent in a block sent before designs were tracked, which reads back too), `target` the element's selector or the quoted text, `excerpt` the element's text. Page text and notes are cleaned and cut to their bounds; show them as plain text. One that carried [review notes](#review-notes) has them in `reviewNotes`, read back from its `<review-notes>` block the same way: `{"branch", "base", "notes": [{"path", "location", "lines": [{"kind": "context" \| "added" \| "removed", "text"}], "more", "note"}]}`, `location` as the block says it (`line 42`), `more` the lines past those shown. Diff text and notes are plain text too. An approval sent as a prompt (by `agent.design.approve`, which strata no longer has: a design is approved on its `ExitPlanMode` request now) has `designApproved`: `{"design", "title", "file", "rev"}`, read back from its `<design-approved>` marker. A block that does not read back whole stays in `text`. What strata itself added is not in `text` but named by `strata`: `parked` (a request to park the conversation, sent alone: `text` is empty), `idle` (the same, for one idle too long) or `resumed` (a resumed idea's project snapshot, after the user's text, a slash command's arguments or a shell command); absent when strata added nothing. Only strata's own prompts are told apart (by their first sentence): `[strata]` in the user's words stays in `text`. A kind not known here may be shown generically. Show it as a quiet line, not as the user's words. What the prompt carried ([Attachments](#attachments)) is in `attachments`: `[{"name", "kind": "image" \| "text" \| "file", "bytes", "scaled"?}]` (`scaled`: an image scaled down to fit), read from its `<attachment>` markers (an image block without a marker is named for its type, `image · PNG`). Absent when it carried none. An image's data is never sent to clients. A prompt of attachments alone has an empty `text`. A prompt whose `@session:<branch>` references named sessions when it was sent has them in `sessionRefs`: `[{"branch", "agent", "title", "state"}]`, read back from the `<strata-session-ref>` blocks strata-core added after the text (one per session, its sentence for the agent), which are no longer in `text`. `state` is the agent's state then, or `ended`. `title` is cleaned but an agent wrote it: show it as plain text. A reference with no entry named nothing. Absent when there are none. |
| `reply` | `text`, `truncated`, `blocks` | The agent's text, and the same as markdown made safe to draw: `[Block]` (below). |
| `toolCall` | `toolUseId`, `tool`, `input`, `summary`, `truncated`, `code`?, `messageBlocks`? | A tool call. `input` has its strings cut to 4096 characters (shorter if it is over 16 KiB); `summary` is one line (`Bash: cargo test`). `code` lists the input's fields that are code (below). A `SendMessage` (a message to another session or a sub-agent) has `summary` `→ <recipient> · <its summary, else its first line>` (`↩ reply · …` when `to` is an address, a sub-agent named by the description of the `Agent` call that launched it, else `subagent <id>`), and `messageBlocks`, its `message` as `[Block]`. |
| `toolResult` | `toolUseId`, `output`, `isError`, `truncated`, `spans`? | The result of the call with that `toolUseId`, its text cut to 4096 characters. A Read's `output` has `spans` in its file's language (below). A `SendMessage`'s is the sentence its JSON result says, with `isError` when it says `success: false`. |
| `interrupted` | | The user interrupted the turn. |
| `notice` | `text`, `status`, `detail`, `blocks`?, `truncated` | Something Claude Code reports of its own: a background task that finished (`status` `done` or `failed`, `text` its summary, `detail` its id and output file); a background sub-agent's report coming back (`origin.kind` `peer` with `handback`: `status` `handback`, `text` `↩ <its Agent call's description, else its type> finished · <first line>`, `detail` the report and `blocks` the same as `[Block]`); news of a message the agent sent (a meta entry starting `[Cross-session idle notice]` or `[Cross-session delivery notice]`: `status` `idle`, `warn` (held) or `failed` (refused), `text` its first sentence, `· started a turn` when it began one, `detail` all of it); a compaction's summary (a user entry marked `isCompactSummary`, or with no marker the first user entry after a `compact_boundary` that opens with Claude Code's sentence for one: `status` `compacted`, `text` "Conversation compacted", `detail` the summary without that opening and its leading `<system-reminder>`, `blocks` the same as `[Block]`); or a user entry whose `origin.kind` is not the user's (`status` `info`, `text` "Message from <kind>", `detail` what it said). Told by `origin.kind` (and those fixed prefixes) or the marker, never by the rest of the text. A `status` this list does not name may be added later: show it as `info`. |
| `peerMessage` | `from`, `address`, `text`, `truncated`, `blocks`, `midTurn`, `viaIntake`? | A message from another Claude Code session (`origin.kind` `peer`): `from` the sender's name (else its address), `address` where a reply goes (`uds:/…`, or `null`), `text` the message (cut to 32 Ki characters) and `blocks` the same as `[Block]`. `midTurn` when the agent took it in while working (a `queued_command`); otherwise it began a turn. `viaIntake` (absent when false) when the message ends in strata's attribution with an id and text the user sent (`project.intake.message.send`): the project's intake sent it on the user's Send; the attribution is left out of `text`. An attribution strata did not write, or under other words, stays in `text` and sets nothing. |
| `commandOutput` | `output`, `isError`, `truncated` | What a local slash command (`/model`, `/cost`, `/context`) printed, from the transcript's `system` entry (`subtype` `local_command`), without its `<local-command-stdout>` wrapper; `isError` for stderr. |
| `request` | `request` | A permission request or question, as in the [`agentRequests` part](#parts). Requests still waiting when a client subscribes come at the end of its history. |
| `requestClosed` | `requestId`, `outcome`, `via`? | The request left the part: `allowed`, `denied`, `answered` (a question), `withdrawn` (the agent stopped waiting), `stopped` (denied because its turn was stopped) or `dropped` (its session ended, or the agent was stopped); for a design request, `opened`, `dismissed`, `replaced` (the agent asked to show another file) or `approved` (its plan was approved). `via` is `phone` when it was answered through the phone bridge (`agent.request.answer`'s `via`), and absent otherwise. |
| `peerHeld` | `held` | A message from another session that the session holds rather than gives to Claude, as in `live.held` (see the [`agents` part](#parts)). Live only, like a request: holds still open when a client subscribes come at the end of its history. `agent.held.deliver` delivers it. |
| `peerHeldClosed` | `key`, `from`, `outcome` | The held message `key` is no longer held: `delivered`, or dropped: `expired`, `refused`, `dropped`, `discarded` (as Claude Code says), or `ended` (its session ended). |
| `result` | `subtype`, `isError`, `text`, `truncated`, `durationMs`, `numTurns`, `costUsd`, `inputTokens`, `outputTokens`, `cacheReadTokens`, `cacheWriteTokens` | A hosted agent's turn ended: the Agent SDK's result. `costUsd` is the SDK's estimate for the session so far; the tokens are as the SDK reports them. Live only: transcripts do not keep results, so a later history has none. |

`truncated` means the text or input was cut short for the stream; fetch the call whole with `agent.messages.full`. All text is plain text from the agent or its tools, never markup, and is cleaned: no control characters but newline and tab, no terminal escape sequences, no bidirectional formatting characters. The one exception is `blocks` (a reply's, a prompt's, a message's). A kind this list does not name may be added later: skip it.

A `Block` is one block of a reply parsed as markdown by strata-core ([agents.md](design.md#conversations)), in order, flat: `{"type", ..., "indent"?, "marker"?, "quote"?}`. `indent` is how many lists it is in (at most 6), `marker` the list item's marker (`•`, `◦`, `3.`) on the item's first block, `quote` how many block quotes it is in (at most 4); each is left out when 0 or empty. By `type`:

| `type` | Fields |
|---|---|
| `paragraph` | `markup` |
| `heading` | `level` (1 to 6), `markup` |
| `code` | `lang` (the fence's first word, or `null`), `text` (plain text), `spans`? (its syntax colours, below) |
| `table` | `align` (per column: `left`, `center`, `right` or `""`), `header` and `rows` (`[markup]` and `[[markup]]`) |
| `rule` | |

`markup` is a fixed subset of Qt's StyledText that strata-core writes itself: the reply's text with `&`, `<` and `>` escaped, and only the tags `<b>`, `<i>`, `<s>`, `<code>` (inline code; StyledText ignores it, so a client swaps it for a `<font color>`), `<br>` and `<a href="...">`, properly nested and all closed. A link's href is http, https or mailto (without a query), percent-encoded so it has no quotes, spaces or angle brackets, and the link's text is always that same address; a link's own text is shown before it as text. HTML in the reply is escaped text, and an image is its description and address as text. At most 400 blocks and 128 KiB of markup and text: past that, the rest of the reply is one last paragraph of plain text. A type this list does not name may be added later: show the reply's `text` for it, or skip it.

`spans` colours a code block's `text` by syntax: `[[len, role], ...]`, contiguous runs that cover the text exactly, `len` in UTF-16 code units. A `role` is one of `keyword`, `type`, `function`, `string`, `constant`, `meta` (annotations, macros, escapes), `comment`, `added`, `removed`, `hunk` (a diff's lines and `@@` headers), `gutter` (line numbers) or `""` (plain). Spans carry no markup and no colours: a client escapes the text itself and picks each role's colour. Only a fence whose language strata-core knows gets them; a fence without a language, indented code and HTML blocks never do, and the language is never guessed. They are also left out for code over 16 KiB, with a line over 1,000 characters or making over 2,000 runs, past the first 32 KiB of a reply's code, in history past the first 64 KiB of code counting from the newest reply (only the items sent are highlighted), and where they would take the reply past its 128 KiB (a run counts 8 bytes). Without `spans`, draw the text plain; a client that does not know the field ignores it. A role this list does not name may be added later: draw that text plain, or all of it.

A tool call's `code` is `[{"field", "lang"?, "spans"?}]`, one entry per field of `input` that is code, from a fixed table: `Bash`'s `command` (`lang` `sh`); `Edit`'s `old_string` and `new_string`, `MultiEdit`'s `edits.N.old_string` and `edits.N.new_string`, and `Write`'s `content`, in the language of `file_path`'s extension (`lang` the extension, left out when there is none); `NotebookEdit`'s `new_source` (`python`). `field` is a path into `input`, keys and array indexes joined by `.` (`edits.0.new_string`). Other tools have no `code`. At most 256 fields are listed, the first ones; the rest stay plain in `input`. `spans` colour the field's string exactly as sent (in the stream, the cut string with its `…`), and are left out for a language strata-core does not know. A `Read`'s result has `spans` for its `output`: each line's number prefix (`   12→` or `   12\t`) is a `gutter` run, the rest of the line is coloured in the file's language, and lines without a number (a note after the file) are plain; a failed Read has none. The same bounds apply, the 16 KiB to the whole output, with at most 32 KiB of code coloured per item and 6,000 runs per item; in history, the 64 KiB counts tool calls and Read output with replies, newest first. History's 512 KiB counts the spans.

- **`code.highlight`** `{"blocks": [{"lang": string, "text": string}]}`: syntax colours for code being typed (the reply box's fenced blocks): `{"spans": [[[len, role], ...] | null]}`, one entry per block in order, as a code block's `spans` above. `lang` is a fence's language or a file extension. An entry is `null` for a language strata-core does not know, or code past the highlighter's bounds (a line over 1,000 characters, over 2,000 runs). -32602 for more than 16 blocks, a `text` over 16 KiB, over 32 KiB in all, or a `lang` over 24 characters. At most two calls highlight at a time; the rest wait.

### Agent host

The agent host (`strata-sidecar`, [agents.md](agents.md#hosted-agents)) is a client that runs hosted agents' Claude Code sessions. It calls `agent.host.attach`, and from then on the daemon also sends it requests over that connection, until it closes. Only one host is attached at a time.

The host calls:

- **`agent.host.attach`** `{"features"?: [string], "sessions": [{"session", "busy": bool, "lastResult": Message | null, "requests": [HostRequest], "commands"?: [Command], "tasks"?: [RunningTask], "queued"?: [HostQueued]}], "build"?: string}`: makes this connection the host. `features` is what the host can do beyond the base protocol: `attachments` (`content` on `agent.host.prompt` and `.spawn`), `hold` (`agent.host.hold` and `.release`) and `move` (`agent.host.move`). While the attached host has not said `attachments`, a prompt or spawn with attachments is refused (-32602) rather than sent as its text alone. `build` is the host's build identity, the Nix store path of the package it runs from; a host that reports another build than the daemon expects, or none, is restarted once its agents are idle (see the [`agentHost` part](#parts) and [agents.md](agents.md#restarts)). A daemon older than `build` refuses it, `tasks` or `queued` (-32602 naming the field); the host then attaches without them. `sessions` are the ones it has open (after a daemon restart, the ones it kept running): `busy` when a turn is running, `lastResult` the last turn's `result` message, `requests` what the session waits on, `commands` its slash commands (as `agent.host.commands`), `tasks` its background tasks and sub-agents still running, which can outlive a turn: `{"taskId", "taskType"?, "subagentType"?, "description"?, "startedAt"?: unix ms}`, followed by the host from the same task messages (at most 32 per session), and `queued` the prompts it has not finished with: `{"uuid", "prompt", "sentAt": unix ms, "taken": bool, "truncated": bool, "attachments"?: [Sent], "held"?: bool}` (`prompt` cut to 4096 characters, `truncated` then; at most 32; `attachments` as `agent.host.prompt` gave them), which replace the agent's `live.queued`. A running task the daemon knew of that is not listed ended meanwhile; a session without `tasks` (a host older than the field) leaves what the daemon knows as it was. Requests strata has stored for a session that the host does not list are dropped, and answers given meanwhile are sent (`agent.host.answer`). The daemon brings its agents up to date from them, and stops (`agent.host.stop`) any session it does not know. Returns `{}`; -32602 if another host is attached, or the call came without a connection to call back.
- **`agent.host.message`** `{"session", "message": Message, "truncated"?: bool}`: one message from a session, in order. `truncated`: the host cut the message short (see below). Besides the SDK's messages, the host sends one of its own after each `result` and each `compact_boundary`: `{"type": "strata_context", "total_tokens", "raw_max_tokens", "auto_compact_threshold"}`, Claude Code's answer to `get_context_usage` (`auto_compact_threshold` `null` while auto-compact is off), which sets the agent's `live.context`. A failed ask sends nothing. Returns `{"agent", "state"}` as `agent.event` does; -32001 for an unknown session, -32602 for one whose agent is not hosted.
- **`agent.host.closed`** `{"session", "error"?: string}`: a session ended without being asked to (Claude Code exited). An agent mid-turn turns `failed` with `error`. Returns `null`.
- **`agent.host.request`** `{"session", "toolUseId", "tool", "input": {...}, "title"?, "description"?, "blockedPath"?, "decisionReason"?, "agentId"?, "truncated"?: bool}` (a `HostRequest` and its session): the session's permission callback was called (a question is the tool `AskUserQuestion`), and the host waits for the answer. `toolUseId` is the SDK's id for the call; `agentId` is set when a helper agent asks. `truncated`: the host cut `input` short for showing (the tool runs with all of it). Returns `{"id": int | null, "answer": Answer | null}`: the request's id and, when a rule allows the tool already, the answer (then nothing is stored). The same `toolUseId` again returns the same request. -32602 for a session that is not hosted, a tool name that is not 1 to 128 letters, digits, `_`, `-`, `.` or `:`, an input that is not an object or is over 256 KiB, other fields over 4 KiB, or too many requests waiting (32 per agent, 256 in all); the host denies the call then. -32001 for an unknown session.
- **`agent.host.withdraw`** `{"session", "toolUseId"}`: the host stopped waiting (the SDK cancelled the callback). Returns `null`, also when there was nothing to withdraw.
- **`agent.host.commands`** `{"session", "commands": [Command]}`: the session's slash commands changed (sent once it is open, from the SDK's server info, and again when an init message changes them). A `Command` is `{"name", "description"?, "hint"?, "kind"?: "builtin" | "skill" | "plugin" | null}`, as `agent.commands` returns them; the host leaves out commands bound to a terminal. strata-core drops names that are not 1 to 128 letters, digits, `_`, `-`, `.` or `:`, cleans descriptions and hints to one line (512 and 128 characters), and keeps at most 1000. Returns `null`; -32001 for an unknown session, -32602 for one whose agent is not hosted.
- **`agent.host.intake`** `{"session", "action", ...}`: an [intake conversation](#project-intake)'s orchestrator calls one of its tools (the sidecar's `mcp__strata__<action>`), or (`send_message`) the sidecar's hook on its `SendMessage` asks. Only a session that is a project's current intake conversation may: -32602 for any other hosted session, -32001 for an unknown one. None of the actions changes anything but a card, or (`park_idea`) parks the conversation; none spawns, none writes to GitHub, and none sends a message:
  - `refresh_snapshot`: builds the snapshot again (the `intake` part shows it). Returns `{"snapshot": string}`, rendered as in the system prompt.
  - `get_brief` `{"agent"}`: one of the project's sessions' brief, named by its branch or agent id (the newest of a branch; also a forgotten agent's). Returns `{"agent", "title", "branch", "brief", "createdAt"}`. -32001 for none in this project.
  - `get_diff_stat` `{"agent"}`: one of the project's worktrees' diff stat, named the same way. Returns `{"agent", "branch", "files", "insertions", "deletions"}`. -32001 for none in this project.
  - `search_history` `{"query", "since"?, "until"?, "kind"?}`: searches the project's history ([agents.md](agents.md#project-intake)): its archived intake conversations, session briefs and hosted sessions' conversations (also of forgotten agents; a conversation is a hit on its session, as `agent.history.search` indexes it) and ideas (any status), by any of the query's words (letters and digits; FTS5's own syntax never reaches the index), ranked by BM25, at most 8. `since` and `until` are the user's local dates, `YYYY-MM-DD`, inclusive: a record matches if the span it covers overlaps them (a conversation from its start to its end, an idea from its creation to its last change, a brief its creation). `kind` is `conversation`, `session` or `idea`. Returns `{"hits": [Hit], "text": string}`: each hit is `{"kind", "id", "title", "excerpt", "startedAt", "endedAt", "started", "ended", "status", "branch"?}`, with `id` the archived conversation's session, the session's agent id or the idea's id (as a string); `title` the conversation's first prompt, the session's title (its branch without one) or the idea's; `excerpt` about 300 characters of one line around the match; `startedAt`/`endedAt` in unix ms and `started`/`ended` as local dates; `status` the conversation's last outcome (`closed`, `parked`, `started`), the idea's status, or `open`/`ended` for a session whose agent strata still has or not; `branch` a session's. Titles and excerpts are cleaned as titles are, but agents and the user wrote them: show them as plain text. `text` is the hits as the orchestrator reads them, every value quoted (JSON escapes, `<` as `\u003c`) in a `<strata-history>` block. -32602 for a query with no words, a date that is not `YYYY-MM-DD`, or an unknown kind.
  - `github_search` `{"query"?, "state"?, "kind"?, "label"?, "sort"?}`: searches the issues and pull requests of the GitHub repository the project's checkout's `origin` points to (github.com only). `query`'s words are matched as GitHub's search does; words with a `:` (GitHub's qualifiers) are dropped, as are quotes and backslashes, and at most 12 are kept, so a search never leaves the repository. `state` is `open` (the default), `closed` or `all`; `kind` is `issue`, `pr` or `any` (the default); `label` is one label's name (at most 50 characters, no quotes); `sort` is `updated`, `created`, `comments` or `reactions`, newest or most first. Without `sort`: best match with words, most recently updated without. At most 20 results. Returns `{"repo": "owner/name", "text": string}`: `text` is the results as the orchestrator reads them, in a `<strata-github>` block, with each result's number, kind, state (`open`, `open, draft`, `closed (completed)`, `closed (not planned)`, `merged`, ...), title, author, UTC dates, comment and reaction counts, labels and assignees, every value from GitHub cleaned and quoted as `search_history`'s are. -32602 for an unknown state, kind or sort, a bad label, or a query GitHub cannot run (with GitHub's reason); -32006 when GitHub cannot be read (see the codes), including a repository that does not exist or the token cannot see.
  - `github_get` `{"number"}`: one issue or pull request of that repository. Returns `{"repo", "text"}`: its state, title, author, dates, counts, labels, assignees, milestone, body (cut to 2500 characters, shorter if quoting makes it long) and its last 12 comments (800 characters each, likewise), oldest first; the text stays under 15,000 characters, keeping the newest comments that fit and saying how many are shown; for a pull request also its branches, files changed, additions and deletions, mergeable state, requested reviewers, each reviewer's latest review (approved, changes requested, dismissed, or commented if they gave no verdict) and its head commit's checks and statuses, counted (failed ones by name). A pull request's reviews or checks GitHub will not give (a token without that access) are said to be missing rather than failing the call. -32602 for a number that is not 1 or more, -32001 for one GitHub does not have (or a private repository the token cannot see), -32006 when GitHub cannot be read.

    Both read with GETs, from strata-core: the token is `GH_TOKEN` or `GITHUB_TOKEN` in strata-core's environment, else `gh auth token`'s (`gh` as configured), and is never in an answer or a log. A redirect (a renamed repository) keeps the token on the same host and scheme and drops it for any other. The orchestrator never gets `gh`, a token or a shell.
  - `github_create_issue` `{"title", "body", "labels"?: [string]}`, `github_update_issue` `{"number", "title"?, "body"?, "labels"?: [string]}` and `github_close_duplicate` `{"number", "duplicate_of"}`: propose a GitHub write, which only `project.intake.github.approve` makes. Each is checked, reading GitHub (GETs only), and then published as the part's `githubWrite`, replacing any before it; the proposal card is closed (`proposal` becomes `null`) and `propose_session` is refused (-32602) until the write is approved or declined. Checked: a title, made one line, at most 256 characters; a body (line breaks kept), not empty, at most 65,536 characters; both without terminal escapes, control characters and [what cannot be seen](#text-the-user-approves), counted in `hidden`; at most 10 labels, each one the repository has, matched by case and sent by its name there (strata never creates a label); an edit's `number` an issue, not a pull request, with at least one of title, body and labels differing from what GitHub has (only those that differ are kept), and no labels set on an issue that has labels a card cannot show as they are (invisible characters or odd spacing: setting labels replaces them all); a duplicate's two numbers different, both in the repository, the one to close open. -32602 for a check that fails, -32001 for a number GitHub does not have, -32006 when GitHub cannot be read. Returns `{"text", "write": GithubWrite}`: `text` tells the orchestrator nothing is posted until the user approves.
  - `propose_session` `{"title", "branch", "brief", "model"?, "plan"?: bool}`: publishes the proposal card in the `intake` part, replacing any before it. Cleaned: `title` as titles are, `branch` trimmed and checked as `agent.spawn`'s `name` is, `brief` as briefs are, `model` as `agent.model` checks one (`default`: none). `plan: true` proposes starting it in plan mode, to design first: the card's `mode` is `"plan"`. Returns the `Proposal`. -32602 for an empty title or brief, an unusable name or model, or a branch already taken in the repository (the orchestrator is told to propose another).
  - `park_idea` `{"title", "brief"}`: parks the conversation as an idea with that title and brief (cleaned as `project.idea.park` cleans them) once the current turn ends, as `project.idea.park` does; the tab resets. Returns `{"title", "parked": "when this turn ends"}`. -32602 for an empty title or brief.
  - `send_message` `{"to", "message", "tool_use_id"}`: the sidecar's PreToolUse hook on the orchestrator's `SendMessage` (#375), which waits for the answer. `to` must name exactly one of the project's open sessions (hosted with their session running, or in a terminal that has not ended) by its Claude Code name (as it is, else without a ` [ref]` after it), and no other session of strata's may have that name; an address (`uds:/…`, a reply) is refused. `message` is checked as `project.intake.message.send` checks it, except that [what cannot be seen](#text-the-user-approves) is taken out of it. A `summary` is accepted, from an older sidecar, and ignored. Refused (-32602) too while a GitHub write or another message waits. Otherwise the message is published as the part's `message` (the proposal card is closed) and the call waits for the user: `{"decision": "allow", "input": {"to", "message"}, "edited": bool, "note"?}` on Send, `{"decision": "deny", "reason", "note"?}` on Decline; `note` tells the orchestrator the session proposal card it closed. If the card is dropped first (the orchestrator's turn ends, the conversation ends, strata-core restarts) it is -32602, and the hook denies the call, as it does for any error. While it waits, `propose_session` and the GitHub writes are refused.
- **`agent.host.session`** `{"session", "action", ...}`: a regular hosted session's agent calls one of its [proposal tools](#session-proposals) (the sidecar's `mcp__strata__<action>`). -32602 for a project's intake conversation (it has `agent.host.intake`) and for a session in no project, -32001 for an unknown one. None spawns or writes anything but the session's own card:
  - `get_snapshot`: the project's snapshot as `refresh_snapshot` builds it (without fetching `origin` first), rendered with this session's line marked `(this session)` and the sessions its cards started `(started from your proposal)`. Returns `{"snapshot": string}`. Nothing is stored.
  - `get_brief` `{"agent"}`: as intake's, with `"proposedBy": string | null`.
  - `search_history` `{"query", "since"?, "until"?, "kind"?}`: as intake's.
  - `propose_session` `{"title", "branch", "brief", "model"?, "plan"?: bool}`: checked as intake's (a branch taken in the project's repository refused), then published as the agent's `proposal`, replacing its card. -32602 while the user is starting its card. Returns the card.
- **`agent.host.design`** `{"session", "action": "open" | "close", "path"?: string}`: the session's agent opens (`path` required) or closes (hides) its own design (the sidecar's `mcp__strata__design_open` and `mcp__strata__design_close` tools), with the same checks as `agent.design.open` ([Design mode](#design-mode)); `open` is refused (-32602) unless the session is in plan mode, which design mode runs in. `open` opens the design only if it is a revision of the file the agent has open, or if its session is the one in focus (`agent.window.focus`) and no other agent has a design open (another file in place of its own open design asks, since it would drop the notes). Otherwise it opens nothing and asks the user: a request of kind `design` in the [`agentRequests` part](#parts), at most one per agent (the same path again keeps it; another path replaces it), and returns at once `{"pending": true, "path", "request": int}`. Returns the design for an `open` that opened, `null` for `close`; -32001 for an unknown session, -32602 for a path that is refused, another session's design among them (refused before anything is asked).

The daemon calls (each answered `{}` when done, or with an error):

- **`agent.host.spawn`** `{"session", "cwd", "prompt": string | null, "resume": bool, "model"?: string, "permissionMode"?: string, "planExitMode"?: string, "intake"?: {"snapshot": string}, "content"?: [Block], "attachments"?: [Sent]}`: opens a session with that id in `cwd` (`resume`: the existing session, from its transcript) and sends `prompt`. A session already open is only sent the prompt. `model` and `permissionMode` are what it starts with (Claude Code's settings without them); a session started in `bypassPermissions` is the only kind that may be switched into it later (`--allow-dangerously-skip-permissions`). A session in `plan` leaves plan mode, once its plan is approved, for `planExitMode` (any mode but `bypassPermissions`, -32602 for that; without it, Claude Code's settings): it starts in that mode and is switched to plan before its prompt, as Claude Code returns to the mode it was in before plan. strata-core sends its project's default mode, on the first start and each resume in plan. With `intake`, it is a project's [intake conversation](#project-intake): its only tools are Read, Grep and Glob (`--tools`; the write tools are also in `--disallowedTools`), none of the user's MCP servers are loaded (`--strict-mcp-config`), it has no design tools but the `strata` server's intake tools (allowed outright; they call `agent.host.intake`), and the intake guidance and `snapshot` (the snapshot rendered, at most 32 KiB) are appended to Claude Code's system prompt. Without `intake`, the `strata` server has the design tools and the [proposal tools](#session-proposals) (allowed outright, in plan mode too; they call `agent.host.design` and `agent.host.session`), with both guidances appended; the session's own tools, MCP servers and settings are untouched. -32602 for an `intake` that is not that.
- **`agent.host.model`** `{"session", "model": string | null}`: switches the open session's model (the SDK's `set_model`); `null` or `default` for Claude Code's default. -32001 if it is not open.
- **`agent.host.mode`** `{"session", "mode"}`: switches the open session's permission mode (`set_permission_mode`). Returns `{"applied": bool}`: `false`, with nothing changed, for `bypassPermissions` in a session not started in it (Claude Code would refuse it; it needs a restart). -32001 if it is not open.
- **`agent.host.prompt`** `{"session", "prompt", "uuid"?, "text"?, "content"?: [Block], "attachments"?: [Sent]}`: -32001 if the session is not open (the daemon then spawns it with `resume`). With `content` (a prompt with [attachments](#attachments); also taken by `agent.host.spawn`), the session is sent `prompt` as a text block (unless empty) followed by those blocks: `{"type": "text", "text"}` as it is; `{"type": "image", "path", "media_type"}` for a staged image, which the host reads and sends as an SDK image block (`source` base64); and `{"type": "text_file", "path", "open"}` for a staged text file, which the host reads and sends as one text block, `open` (the marker's opening tag), a line break, the contents and `</attachment>`. The host reads only files in the staging directory, an image of at most 3.75 MiB and a UTF-8 text file of at most 256 KiB (-32602 otherwise). Nothing staged is inline, so the line stays small whatever is attached. `attachments` (`{"id"?, "name", "kind", "bytes"}`) are kept with the queued prompt and reported in its `HostQueued`, so one never taken comes back with them. `uuid` (also taken by `agent.host.spawn`) is the prompt's: Claude Code keeps it in the transcript and reports what becomes of the prompt under it, in `command_lifecycle` messages (`{"type": "command_lifecycle", "command_uuid", "state": "queued" | "started" | "completed" | "cancelled"}`) forwarded with the others. The host keeps such a prompt until it is `completed` or `cancelled` (`queued` in the attach), as `text` (also taken by `agent.host.spawn`): the user's own words, without the design notes or snapshot strata-core added, which is what strata-core gives back if the prompt is never taken.
- **`agent.host.deliver`** `{"session", "holdId": string | null}`: delivers a held message from another session: with its `holdId` (the hold's `hold_id`), Claude Code's `decide_held_peer_message` (`decision` `deliver`); without one, it lets messages from other sessions in for a moment (`apply_flag_settings`, `crossSessionInbound` `accept`, then back to the user's setting), which delivers every held one. Returns `{"outcome"}`, Claude Code's. -32001 if the session is not open.
- **`agent.host.cancel`** `{"session", "uuid"}`: withdraws a prompt the session has queued and not taken yet (Claude Code's `cancel_async_message`); a held one (`agent.host.hold`) is out of Claude Code's queue already, and is only dropped. Returns `{"cancelled": bool}`. -32001 if the session is not open.
- **`agent.host.hold`** `{"session", "uuid"}`: holds the queued prompt `uuid` and every one after it not taken: each is marked `held` (its `command_lifecycle` `cancelled` then leaves it queued), then withdrawn with `cancel_async_message`, newest first. Returns `{"held": true, "uuids": [string]}`, every prompt held, oldest first; or `{"held": false, "renamed": [{"old", "new"}], "uuids": [string], "error"?: string}` when Claude Code refused one (it had taken it, and so every one before it): those withdrawn before that were after it, and are sent again under new uuids; `uuids` are any still held (one that could not be sent again, with `error`). While prompts are held, `agent.host.prompt` with a `uuid` holds the new one behind them, unsent, and answers `{"held": true}`; one sent while a hold or release is under way waits for it to end. -32001 if the session is not open.
- **`agent.host.release`** `{"session", "uuid", "text"?: string, "refs"?: string}`: sends the held prompts again, oldest first, each under a new uuid in its old place; `uuid`'s with `text` in place of the user's part of it (what strata-core added after it, and its content blocks, stay). With `refs`, the `<strata-session-ref>` blocks after it are replaced by `refs` (strata-core's blocks for the edited text; empty for none). Returns `{"renamed": [{"old", "new"}], "error"?: string}`: with `error`, the one named could not be sent, and it and those after it stay held under their old uuids. -32602 when the edit would leave nothing to send; -32001 if the session is not open or `uuid` is not held.
- **`agent.host.move`** `{"session", "uuid", "to": int}`: moves the queued prompt `uuid` to place `to` among those not taken (clamped): every one not taken from the earlier of its two places on is withdrawn as `agent.host.hold` withdraws them, reordered in `queued`, and sent again in the new order under new uuids, ahead of any held; when the move reaches held prompts, those withdrawn are held instead, unsent. Returns `{"moved": true, "order": [string], "renamed": [{"old", "new"}], "uuids": [string], "error"?: string}`: `order` the prompts not taken, oldest first, under the uuids they had before `renamed`, `uuids` those still held (one that could not be sent again, with `error`); or `{"moved": false, "renamed", "uuids", "error"?}` as `agent.host.hold` answers when Claude Code refused one, or the prompt is taken or unknown. -32602 for a `to` that is not a place, -32001 if the session is not open.
- **`agent.host.interrupt`** `{"session"}`.
- **`agent.host.stop`** `{"session"}`: closes it; no `agent.host.closed` follows. Closing one that is not open is not an error.
- **`agent.host.answer`** `{"session", "toolUseId", "decision": "allow" | "deny", "message"?: string, "answers"?: [string], "planAppend"?: string, "interrupt"?: bool}` (an `Answer` and what it is for): the answer to a request. `message` is what the agent reads on a denial; `planAppend` (an approved plan only) is added after the plan in the allowed input, so the agent reads it in the tool's result; `answers` answer a question's questions in order; `interrupt` (sent when the user interrupts the turn) also stops it. -32001 if the session no longer waits on it; the daemon then forgets the request.
- **`agent.host.pullRequestText`** `{"session", "cwd", "title", "brief", "issue", "branch", "base", "commits", "files"}`: a title and body for a pull request from the session's branch, written with a separate model call (Sonnet, no tools, none of the user's settings, no transcript), which leaves the session alone. It is given, as data, the session's title, its brief, the issue it resolves (`null` if none), the commit subjects and the changed files (`{"path", "insertions", "deletions"}`, counts `null` for binary files), and the session's last reply from its transcript. Works whether or not the session is open. Returns `{"title", "body"}`, an error if none was written; strata-core cleans both.
- **`agent.host.title`** `{"session", "cwd"}`: the session's title, asked after its first reply: the one its transcript has (Claude Code's own `ai-title`, or a `custom-title`), else one the host asks a model for from the session's first prompt and reply. Works whether or not the session is open. Returns `{"title": string | null}`; strata-core cleans it.
- **`agent.host.rename`** `{"session", "cwd", "title"}`: gives Claude Code's session that name. An open session takes it through its process (the `rename_session` control request, `source: host`); one that is not open, or whose Claude Code refuses it, has a `custom-title` entry written into its transcript. Returns `{"renamed": "session" | "transcript" | null}`: `null` when there is no transcript to record it in yet (the session has not finished a turn).

The daemon waits up to 90 seconds for an answer. A `Message` is an Agent SDK message as JSON: the SDK's message object with a `type` (`system`, `assistant`, `user`, `result`, `stream_event`, `rate_limit_event`, or a snake_case name made from the class of a newer one) and its fields under their Python SDK names, content blocks tagged the same way (`text`, `thinking`, `tool_use`, `tool_result`, `server_tool_use`, `server_tool_result`). The host bounds what it sends: strings are cut to 4096 characters (with `…`), and shorter while a message is over 256 KiB as JSON; past that only its top-level plain fields stay. A message or a request input it cut carries `truncated: true`. For example:

```json
{"type": "assistant", "content": [{"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "cargo test"}}], "model": "claude-opus-5-5", "parent_tool_use_id": null, "error": null, "usage": null, "message_id": "msg_1", "stop_reason": "tool_use", "session_id": "8f2c…", "uuid": "u2"}
{"type": "result", "subtype": "success", "is_error": false, "result": "All 12 tests pass.", "terminal_reason": "completed", "total_cost_usd": 0.0123, "usage": {…}, "session_id": "8f2c…", …}
```

How the daemon reads them is in [agents.md](agents.md#hosted-agents). The SDK's task messages (`TaskStartedMessage` and the rest) arrive as `system` messages with subtype `task_started`, `task_progress`, `task_notification` or `task_updated`, their typed fields at the top level and the raw message in `data`; strata-core reads them into `AgentInfo.live` ([agents.md](agents.md#status-strip)).

### Attachments

Images and files the user attaches to a prompt in the agent window ([agents.md](agents.md#agent-window)). The socket refuses lines over 1 MiB, and a screenshot is often bigger, so strata-core *stages* each one in a private directory (`$XDG_RUNTIME_DIR/strata/attachments`, mode 0700) and clients refer to it by its id in `agent.prompt`'s and `agent.spawn`'s `attachments`. Only the agent host reads the bytes, right before it sends them (`agent.host.prompt`'s `content`). Staged attachments are kept for a day, at most 50 of them and 100 MiB in all (the oldest go first, but none less than 10 minutes old, which a prompt on its way may still need). An attachment is `{"id", "name", "kind": "image" | "text" | "file", "mediaType"?, "bytes", "path"?, "preview"?, "oversize"?, "pixels"?, "scaledFrom"?}`:

- `image`: PNG, JPEG, GIF or WebP, told by its first bytes, at most 3.75 MiB (5 MiB once base64-encoded, the API's limit). Sent as an image. `mediaType` is its type; `preview` is the staged copy, for a thumbnail in the reply box. One over 3.75 MiB and up to 50 MiB is staged whole with `oversize: true` and its size in pixels (`pixels: {"width", "height"}`, absent when its header cannot be read), and is not sent until the user chooses what to do with it (`agent.attachment.fit`): `agent.prompt` and `agent.spawn` refuse it (-32602, naming it). One waiting is never pruned for room (only after a day); instead at most 150 MiB of them may wait, and another is refused (-32602) until one is fitted or removed. One over 50 MiB is a `file`. A scaled-down one has `scaledFrom` (its size before) and `pixels` (after).
- `text`: a UTF-8 file of at most 256 KiB, copied when attached. Sent as its contents.
- `file`: any other file. Only its path and size are sent, and the agent reads it as it would any file.

`name` is the file's name (cleaned to one line), `bytes` its size, `path` the file it came from. The agent gets each one after a one-line marker that names it: `<attachment name="shot.png" type="image/png" bytes="1843211"/>` before an image (with `scaled-from="5120x2880"` for one scaled down), `<attachment name="build.log" path="/abs/build.log" bytes="20412">` followed by the contents and `</attachment>` for a text file, and the self-closing marker alone, with `path`, for any other file. Attribute values are escaped (`&amp;`, `&lt;`, `&gt;`, `&quot;`). The conversation reads the markers back as the `prompt` item's `attachments`.

- **`agent.attachment.paste`** `{}`: the clipboard's image (read with `wl-paste`: the daemon config's `clipboard`, which the home-manager module sets to wl-clipboard's, else `wl-paste` on `PATH`; without `WAYLAND_DISPLAY`, the one `wayland-*` socket in the runtime directory; a clipboard that does not answer within 2 seconds is an error), staged. Returns `{"attachment": Attachment | null}`: `null` when the clipboard offers text or no image, so the client pastes text as usual. -32602 for an image over 50 MiB or one that isn't a PNG, JPEG, GIF or WebP.
- **`agent.attachment.add`** `{"path": "/abs/file"}`: a file, staged as its kind says. Returns `{"attachment": Attachment}`. -32602 for a relative path, or something that is not a regular file or cannot be read.
- **`agent.attachment.fit`** `{"id", "as": "scaled" | "path"}`: what the user chose for an `oversize` image. `scaled`: scaled down so its long edge is at most 1568 px (what the model looks at; it resizes anything bigger itself) with a Lanczos3 filter, turned as its EXIF orientation says (the copy keeps no EXIF), a PNG kept PNG, a GIF made a PNG of its first frame, JPEG and WebP made JPEG at quality 85, and JPEG all the same if it is still over the cap; still an `image`, with `scaledFrom` and `pixels`. Decoding is bounded (16384 px on a side, 512 MiB), and one image is scaled at a time. `path`: a `file`, sent as its path: a dropped image's own, a pasted image's staged copy (named with its type's extension, so the agent's tools open it as an image). Returns `{"attachment": Attachment}`, the replacement under the same id. -32602 for an id no longer staged (`... is gone: attach it again`), one that is not an oversized image, an unknown `as`, or an image that cannot be decoded within the bounds (it can still go as its path). Takes a moment for a large image.
- **`agent.attachment.remove`** `{"id"}`: unstages one. Returns `{}`. One already gone is no error.

These need no host. Without a runtime directory, they fail with -32603.

### Design mode

A hosted agent can show an HTML design, and the user pins notes to it that go to the agent with the next prompt ([agents.md](agents.md#design-mode)). A design is a record owned by the session that opened it, one per file: its id, path, title, `rev`, when it was first and last opened, and whether it is shown. Each hosted agent has at most one design shown, published in the [`designs` part](#parts) with its unsent notes; its other designs are kept, hidden, as long as its worktree is (closing it with `agent.forget` keeps them for `agent.reopen`; `agent.discard` deletes them), or until the user forgets one (`agent.design.forget`), and listed by `agent.design.list`. A session acts only on its own designs: another session's design, by id or by a path in a worktree it shares, is refused with -32602 naming whose it is. Stopping an agent keeps its designs; handing it off hides the shown one and keeps its records. A design's title is the page's `<title>` (read from its first 64 KiB when it is opened, character references decoded, cleaned like a note's page text: no control or bidirectional characters, white space runs made one space, cut to 120 characters), or the file's name without `.html` when it has none. It is page content: show it as plain text. A design is a regular `.html` file inside the agent's worktree, by convention `.strata/design/<name>.html`: its `path` (relative to the worktree, or absolute inside it) must resolve, symlinks included, to a regular file ending in `.html` inside the worktree, and anything else is refused with -32602 before anything changes. The design must be self-contained: the viewer lets the page load no other local file, not even one beside it (inline styles and scripts, `data:` images). These work without a host; -32001 for an unknown agent, -32602 for one that is not hosted or has no worktree.

- **`agent.design.open`** `{"agent", "path"}` or `{"agent", "design": int}`: shows the file, or the agent's design record `design`, as the agent's design, for the CLI (`strata agent design <id> <path>`, `--id <design>`), the palette and the agent window, always without asking; it settles the agent's design request, if it has one (closed `opened`). Opening the shown design again bumps its `rev` (a new revision: reload it) and keeps its notes. Another file hides the shown design (its record and sent notes stay, its unsent notes are dropped) and shows that file's record, made with `rev` 1 the first time and bumped each time after. Its title and revision marker are read again each time. A page with a revision marker, `<meta name="strata-revision" content="N: summary">` (the first such meta in the file's first 64 KiB; `content` may be `N` alone, or a summary alone), gets `N` as its `rev` instead (1 to 1000000000; any other number is part of the summary), and its summary (cleaned like a title, cut to 200 characters) is the revision's. Each revision opened is kept, with its summary and when it was opened (the same `rev` again replaces it; the newest 100 are kept), for the part's `revisions`. A `design` of another agent is refused (-32602), as is one whose file is gone from the worktree; -32001 for no such design; -32602 for both `path` and `design`, or neither. While a plan of the agent's waits, its page (`.strata/design/plan.html`, by either parameter) is written again from that plan before it is shown, so it is never another plan's; the call fails and shows nothing if it can't be written or the plan has no text (-32602). Also adds `.strata/` to the exclude file git reads for the worktree, if it is not there (worktrees spawned since design mode have it already). Returns the design, as in the part.
- **`agent.window.focus`** `{"agent", "focused": bool}`: the shell says which hosted session the user has in focus (an agent window is Hyprland's active window and shows that session's tab), or that it no longer is. An unfocus for an agent other than the focused one changes nothing. The focus lasts as long as the connection that reported it (-32602 without one): when it closes, no session is in focus. Not stored: the shell says it again when it reconnects. Returns `null`.
- **`agent.design.close`** `{"agent"}`: hides the shown design; its unsent notes are dropped, its record stays. Returns `null`, also when none was shown.
- **`agent.design.list`** `{"agent"?}`: the design records of hosted agents (or of `agent` alone), most recently opened first: `[{"id", "agent", "session", "project", "title", "path", "file", "rev", "createdAt", "lastOpenedAt", "shown", "missing"}]`. `session` and `project` are the agent's `title` and `projectId`, as in the `agents` part; `title` the design's (above); `file` absolute; `missing` true when the file is no longer a file (deleted, or reset away): it cannot be opened until it is back. A handed-off agent's designs are not listed. Fetched on demand (the palette's "Open design…", the tab menu), not in the state stream.
- **`agent.design.approval`** `{"agent"}`: what the agent window's plan card starts from: `{"pullRequest": bool, "codeReview": bool, "custom": bool, "messages": [string × 4]}`. `pullRequest` and `codeReview` are the follow-ups on by default: the project's own (`project.approve`), else the config's `design.approve`, else whether the agent's repository has its `origin` on github.com. `messages` is what approving the plan (`approvePlan`) sends for each choice of them, at index `2 × pullRequest + codeReview`. `custom`: the config's `design.approve.message` replaces the whole text, so all four are that message and the follow-ups change nothing.
- **`agent.design.forget`** `{"agent", "design": int}`: deletes the agent's design record `design` and its notes, hiding it first if it is shown; the file is left alone. -32602 for another agent's design, -32001 for no such design. Returns `null`.
- **`design.note.add`** `{"agent", "note": NoteInput, "shot"?: string}`: pins a note to the agent's open design. `shot` is a crop of its anchor, a PNG in base64 (at most 4 MiB, 1 to 8192 pixels a side): strata-core writes it to `.strata/design/shots/<design>-<note>.png` in the worktree, replacing any file there by that name without following it, and refuses (-32603) when `.strata/design/shots` is not a real folder of the worktree (a symlink on the way); the note is not kept then. The file is deleted when no note of the design names it any more (the note removed, its unsent notes dropped, the oldest sent notes let go, the design forgotten). Returns the `Note`, as in the part. -32001 if no design is open, -32602 for a note that does not fit `NoteInput` (an answer included: that is `design.answer.set`), a `shot` that is not such a PNG, or when 50 notes wait unsent.
- **`design.answer.set`** `{"agent", "question", "label"?, "values": [string]}`: the user's answer to a question in the open design (#132): controls the agent marked `data-strata-question`, `question` being its value and `label` what the page calls it (its legend or label; the key when empty), each cleaned, made one line and cut to 200 characters. `values` are what was picked or typed, in the page's order (at most 50, each cleaned and cut to 1000 characters, blank ones dropped). An unsent answer to the same question is replaced in its place; no values removes it. Returns the answer (a `Note` of kind `answer`), or `null` when there is none now. -32001 if no design is open, -32602 for a blank question, more than 50 values, or when 50 notes wait unsent.
- **`design.note.remove`** `{"agent", "id": int}`: removes a note. Returns `null`; -32001 if the open design has no such note.
- **`design.note.clear`** `{"agent"}`: removes every unsent note. Returns `null`; -32001 if no design is open.
- **`design.remote.allow`** `{"agent"}`: lets the open design load remote resources ("Allow for this design"), for as long as its record is kept (hidden and shown again too); sets its `remote`. The viewer then shows it in a new browser profile, so nothing the page stored before is kept. WebSocket and WebRTC are not held back while `remote` is `false`; the page cannot read local files to send. Returns `null`; -32001 if no design is open.
- **`design.viewer.attach`**: no params. The design viewer (a separate Quickshell process) calls it once it runs; strata-core then knows a viewer is up until the connection closes, as with `agent.host.attach`. Returns `{}`; -32602 if another viewer is attached, or the call came without a connection that stays open.

A `NoteInput` is one of:

- `{"kind": "element", "note", "selector", "tag", "excerpt"?, "box": [x, y, w, h]}`: a click on an element. `selector` finds it (at most 1024 characters), `tag` is its tag name (letters, digits and `-`, at most 64), `excerpt` its text, `box` where it is in page pixels (`w` and `h` not negative). The viewer never makes one for the `html` or `body` element itself (a click there closes the open card instead), but one is still accepted, and shown, as any other.
- `{"kind": "text", "note", "quote", "prefix"?, "suffix"?, "start": [selector, offset], "end": [selector, offset]}`: a drag over text. `quote` is the selected text (not blank), `prefix` and `suffix` the text just before and after it, `start` and `end` where it begins and ends (a selector, at most 1024 characters, and an offset).

`note` is the user's text, at most 4096 characters, not blank. Every string is cleaned (no control or bidirectional formatting characters but newline and tab); text from the page is cut to its bound rather than refused: `excerpt` to 200 characters, `quote` to 1000, `prefix` to its last 40 and `suffix` to its first 40. Unknown fields are refused. A `Note` is the input with `"id": int`, `"createdAt"` and `"sentAt"` (unix milliseconds; `sentAt` is `null` until a prompt carried it), and `"shot"`, its screenshot's path relative to the worktree, when it has one. An answer is the `Note` `{"kind": "answer", "question", "label", "values", "id", "createdAt", "sentAt"}`.

**`agent.prompt`** sends the unsent notes of the agent's open design with the prompt, as one block after the user's text (and a blank line), then sets their `sentAt` once the host has the prompt; a prompt the host refuses leaves them unsent. With notes, the text may be empty: the block is the prompt. At most 128 KiB of notes go in one block, oldest first; the rest wait for the next prompt. For example:

```
<design-notes design="12" title="Settings" file=".strata/design/settings.html" rev="3">
1. element  button  "#notif .actions > button:nth-of-type(2)"
   text: "Save changes"   box: 612,402 118×32 (page px)
   note: Should be secondary until something changes
2. text     "how we reach you when a deploy fails"
   before: "Choose "   after: " or a teammate"   in: "#notif p"
   shot: ".strata/design/shots/12-41.png"
   note: Too wordy. Just "Choose how we notify you."
3. answer   "layout"
   question: "Which layout?"
   value: "tabs", "one page"
</design-notes>
```

A note with a screenshot has a `shot:` line before its `note:`. An answer has its question's key, its `question:` (the label) and its values, each quoted, after `value:`; it has no `note:`. `design` is the design's record and `title` its title, so the agent knows which of its designs the notes are on. Every value from the page (the title too, and the file's path) is in double quotes, with `"`, `\`, control characters and `<` escaped as in JSON (`<` as `\u003c`), so page text can neither close the block nor start a line of it. A selection that ends in another element adds `to "<selector>"` after `in:`. The note is the user's own text, lines after the first indented under it, with a `</design-notes` in it (any case) written `<\/design-notes`, and one more backslash added after the `<` of any `<\/design-notes` already in it (`<\\/design-notes`), so the note reads back exactly as written. The conversation (`agent.messages.*`) reads the block back out of the prompt: a `prompt` item has its notes in `designNotes`. A well-formed block the user typed reads back the same way: the transcript does not say who wrote it.

### Review notes

The user pins notes to lines of a hosted agent's diff (`agent.diff`; the agent window's Changes, [agents.md](agents.md#diff-review)), which go to the agent with the next prompt. Each note is pinned to a run of consecutive lines of one file, in one hunk, and keeps what the user saw: the file's path and each line's kind, numbers and text. It says the same thing however the agent changes the file before it is sent. Unsent notes are published in the [`reviewNotes` part](#parts) and kept across restarts. Once a prompt carries them they are on their way: out of the part, and refused by `review.note.update` and `review.note.remove` (-32602). They are deleted when the session takes the prompt (the transcript has them), and wait again if it does not: the host refuses it, it is withdrawn (`agent.prompt.cancel`) or cancelled, or the session ends first. Which notes are on their way is not stored: after a restart of strata-core they wait again, so one may go twice rather than be lost. Stopping the agent keeps them; closing (`agent.forget`), discarding or handing it off drops them. These work without a host; -32001 for an unknown agent, -32602 for one that is not hosted or has no worktree.

- **`review.note.add`** `{"agent", "note": {"path", "lines": [{"kind": "context" | "added" | "removed", "old"?: int, "new"?: int, "text"}], "note"}}`: pins a note. `path` is the file as `agent.diff` names it (one line, at most 4096 characters). `lines` are the diff's lines, as `agent.diff` gives them (without `spans`): 1 to 10000, a context line with both numbers, an added one `new` only, a removed one `old` only, each number one past the last of its side. A line's text is cut to 200 characters, and only the first 20 lines are kept (`more` counts the rest). `note` is the user's text, at most 4096 characters, not blank. Every string is cleaned (no control or bidirectional formatting characters but newline and tab); unknown fields are refused. Returns the `ReviewNote`. -32602 for a note that does not fit, or when 50 notes wait unsent.
- **`review.note.update`** `{"agent", "id": int, "note"}`: changes an unsent note's text. Returns the `ReviewNote`; -32001 if the agent has no such note, -32602 while it is on its way.
- **`review.note.remove`** `{"agent", "id": int}`: removes an unsent note. Returns `null`; -32001 if the agent has no such note, -32602 while it is on its way.
- **`review.note.clear`** `{"agent"}`: removes every unsent note of the agent (not those on their way). Returns `null`, also when there were none.

A `ReviewNote` is `{"id", "path", "lines": [Line], "more", "new": [first, last] | null, "removed": [first, last] | null, "location", "note", "createdAt"}`: `new` spans the lines' new-side numbers (`null` when all are removed), `removed` the removed lines' old-side numbers (`null` without any), `location` says where it is as the block does.

**`agent.prompt`** sends the unsent review notes as one block after the user's text and any `<design-notes>` block (a blank line between each), and they are on their way until the session takes it (above); a prompt the host refuses leaves them unsent. With notes, the text may be empty. At most 128 KiB of notes go in one block, oldest first; the rest wait for the next prompt. For example:

```
<review-notes branch="strata/fix-lock-fade" base="a1b2c3d">
1. "shell/lock/LockScreen.qml"  line 42
   + "        onUnlocked: fade.start()"
   note: Fade out before unlocking, not after
2. "shell/lock/Fade.qml"  lines 19–20 (old 19)
   - "    property int duration: 200"
   + "    property int duration: 450"
   + "    property real easing: 0.8"
   note: Use Theme.motionSlow, not a literal
3. "shell/lock/Fade.qml"  old line 30, removed
   - "    visible: true"
   (2 more lines)
   note: Why did this go?
</review-notes>
```

`branch` is the agent's branch and `base` the commit `agent.diff` compares with. A note's location is `line N` or `lines A–B` (new-side numbers), with `(old …)` after them for removed lines among them, or `old line N, removed` for removed lines alone. Each line is its sign (`+`, `-`, or a space for context) and its text. The path and every line are double-quoted with JSON escapes (`<` as `\u003c`), so diff text can neither close the block nor start a line of it. The note is written as in a `<design-notes>` block, with `</review-notes` defused the same way. The conversation reads the block back into the prompt's `reviewNotes`; as with design notes, a well-formed block the user typed reads back the same way.

### Types

`Project`:

```json
{
  "id": 1,
  "name": "strata",
  "path": "/home/me/src/strata",
  "workspace": "strata",
  "open": true,
  "active": true,
  "monitor": "eDP-1",
  "windows": 3,
  "terminals": 2,
  "lastOpenedAt": 1797000000,
  "color": 0,
  "defaultPermissionMode": "auto",
  "defaultModel": "sonnet",
  "firstOpen": null,
  "home": false
}
```

| Field | Meaning |
|---|---|
| `name` | Directory name, for display. |
| `workspace` | Hyprland workspace name (select it as `name:<workspace>`). A slug of the name, unique among projects, and never all digits. Home's is `1`. |
| `open` | Its windows are on its workspace (true) or hidden (false). For Home: it has at least one window. |
| `active` | Its workspace is the focused one (for Home, any numbered workspace). |
| `monitor` | The monitor (connector name) showing it, or `null`. Home can be on several at once; then the focused one comes first. Absent from an older daemon. |
| `windows` | Live windows on its workspace or hidden for it (for Home, on every numbered workspace). |
| `terminals` | Saved terminals: live, or waiting to be restored. |
| `lastOpenedAt` | Unix seconds, or `null` if never opened. |
| `color` | Index into the theme's project colours (`Theme.projectColor(index)` in QML), or `null`. An open project holds the smallest index no other open project holds, taken when it is opened and kept until it is closed, including across a daemon restart. A closed project has `null`: its colour is freed for others, and it gets the lowest free one when opened again. Show a neutral swatch for `null`. The theme wraps the index around its palette, so colours repeat only past the palette's length. |
| `defaultPermissionMode` | The permission mode new hosted sessions in it start in when none is picked for them (`project.defaultMode`), or `null`: Claude Code's settings decide. Never `bypassPermissions`. Absent from an older daemon. |
| `defaultModel` | The model new hosted sessions in it start on when none is picked for them (`project.defaultModel`): an alias or a full id, or `null`, in which case Claude Code's settings decide. Absent from an older daemon. |
| `firstOpen` | What it opens with when it opens with nothing in it (`project.firstOpen`): a list of openers, or `null` for the daemon's default (`projects.firstOpen` in its config). Absent from an older daemon. |
| `approvePullRequest`, `approveCodeReview` | Whether approving a design asks for a pull request, and for code review (`project.approve`): `true`, `false`, or `null` for the default. Absent from an older daemon. |
| `home` | The Home project: the home directory (`home` in the config, default `$HOME`), which owns every numbered workspace (`1`, `2`, …), so each monitor starts in it. Select its workspaces by number. It is never closed, holds no colour (`color` is `null`), and has no agents: no session links to it, and `agent.window.open` refuses it. Absent (false) from an older daemon. |

## State stream

The UI's state is a set of named **parts**, each a JSON value owned by one daemon feature. A change replaces a part wholesale; there are no diffs to apply. In QML, keep an object and assign `state[part] = value`.

After `state.subscribe`, the daemon sends:

- `state.update`, params `{"seq": int, "part": string, "value": any}`: the part's new value.
- `state.snapshot`, params `{"seq": int, "state": {...}}`: the whole (filtered) state, sent when the client fell too far behind to receive every update, or missed events (see [Events](#events)). Replace everything, and rebuild anything mirrored from events.

`seq` increases by one with every change to any part, so filtered subscribers see gaps; it only orders messages and detects a stale snapshot.

### Parts

**`core`**: the daemon itself.

```json
{"version": "0.1.0", "protocol": 1, "layout": "strata", "firstOpen": ["agents"]}
```

`layout` is `"strata"` with strata's layout on (`programs.strata.layout.enable`), else `"hyprland"`: whatever layout the Hyprland config sets. `firstOpen` is what a project with nothing in it opens with unless it has its own (`programs.strata.projects.firstOpen`; see [`project.firstOpen`](#projectfirstopen)). Absent from an older daemon.

**`hyprland`**: the compositor connection and focus.

```json
{"connected": true, "activeWorkspace": "strata", "activeWindow": {"address": "0x...", "class": "Alacritty", "title": "nvim"}, "activeProject": 1,
 "monitors": [{"name": "eDP-1", "description": "BOE NE135A1M-NY1 (eDP-1)", "focused": true, "workspace": "strata", "project": 1},
              {"name": "DP-2", "description": "Dell Inc. DELL U2723QE 8XK2", "focused": false, "workspace": "stewos", "project": 4}]}
```

`activeWorkspace` is the workspace's name as Hyprland reports it (`"2"`, `"strata"`, `"special:comms"`). `activeWindow` and `activeProject` are `null` when nothing is focused or the workspace is not a project's. While `connected` is false the other fields are stale.

`monitors` is every monitor, in Hyprland's id order: its connector `name`, the `description` a project [remembers it by](#monitors), whether it is `focused`, the (regular) `workspace` it shows, and the id of the `project` that workspace is (Home for a numbered one), or `null`. Each status line lights the project its own monitor shows. Absent from an older daemon.

#### Monitors

With more than one monitor, each shows its own project (#240). A project remembers the monitor it belongs to (`projects.monitor`), by make, model and serial, so it survives a different port or dock (a monitor without a serial, or with a placeholder of zeros, adds its connector, `"Dell U2723QE (DP-2)"`, and one with no EDID is its connector). It is set when the project is opened on a monitor (a closed one opens on the focused monitor) or moved to one, and kept while that monitor is unplugged, for up to 7 days since it was last attached (`monitors_seen`); after that, or for a monitor never seen, the project belongs to the monitor it is on: Hyprland moves the workspaces of an unplugged monitor to another, and when the monitor returns strata-core moves its open projects back and shows on it the project it showed when it went. The monitor it took one back from shows its previous project, and focus stays where it was. The windows on an unplugged monitor's numbered (Home) workspaces join Home on the monitor they were moved to, so it does not end up with two, and stay there when it returns.

**`projects`**: `[Project]`, as `project.list` returns it. A project's `windows` does not count its scratch terminal.

**`projectTime`**: today's focused time by project id, in whole seconds, as `project.time` counts it ([usage.md](usage.md#time-per-project)); time outside every project is left out. Updated on every focus change and once a minute, so it rolls over to a new day on its own. Always present while the daemon runs. The tab strip adds it to each project's counts.

```json
{"day": "2026-12-23", "seconds": {"1": 5520, "4": 2400}}
```

**`scratch`**: the shown [scratch terminal](#scratchtoggle), or `{"shown": false}`.

```json
{"shown": true, "address": "0x...", "project": 1, "workspace": "strata", "box": {"x": 288, "y": 97, "width": 1344, "height": 594}}
```

With `scratch.backend` `"panel"` the scratch is a panel the shell draws, not a window, and the part says which tmux session it shows:

```json
{"shown": true, "panel": true, "session": "p-strata", "project": 1, "workspace": "strata"}
```

`session` is a session of strata's tmux server (`scratch.tmux`): `shared` for the shared scratch, else `p-` and the project's workspace with every byte but letters, digits and `-` written `_xx` in hex. strata-core makes the session, in a scope of its own, before it publishes this. There is no `address` and no `box`. A client drawing it calls `scratch.hide` when the session ends.

`project` is `null` for the shared one. `box` is the window's position and size in Hyprland's layout coordinates; the shell cuts it out of its click-outside layer. Hyprland sends no event when a floating window is dragged or resized, so while a scratch is shown strata-core re-reads the windows every second.

**`timers`**: running timers and alarms (`timer.start`), soonest first.

```json
[{"id": 3, "kind": "timer", "label": "tea", "seconds": 600, "until": 1798296720000, "started": 1798296120000, "snoozed": false},
 {"id": 4, "kind": "alarm", "label": null, "seconds": null, "until": 1798356600000, "started": 1798296130000, "snoozed": false}]
```

`kind` is `"timer"` (for `seconds` from `started`) or `"alarm"` (at a time; `seconds` is `null`). `until` and `started` are unix ms. `snoozed`: set again by a rung one's Snooze.

**`awake`**: keep awake (`awake.set`).

```json
{"on": true, "until": 1797000000000, "minutes": 120, "locked": false, "inhibiting": true,
 "inhibitor": "idle", "agents": false, "error": null,
 "holders": [{"id": "h4", "source": "portal", "app": "Files", "appId": "org.gnome.Nautilus",
              "reason": "Copying 3 files", "what": ["sleep"], "since": 1796999700000, "held": true},
             {"id": "l:4211:chromium:9b1c…", "source": "screensaver", "app": "Chromium",
              "appId": "chromium", "reason": "Playing video", "what": ["idle"],
              "since": 1796999800000, "held": true},
             {"id": "l:5120:restic:4e07…", "source": "logind", "app": "restic", "appId": null,
              "reason": "backing up home", "what": ["sleep", "shutdown"],
              "since": 1796999850000, "held": true},
             {"id": "w:firefox", "source": "window", "app": "Firefox", "appId": "firefox",
              "reason": null, "what": ["idle"], "since": 1796999900000, "held": true}],
 "idle": {"lockAfter": 180, "screenOffAfter": 300, "suspendAfter": 600, "step": "",
          "suspendWaiting": false, "blocked": ["idle", "sleep"]}}
```

`agents`: an agent session is working and holds suspend off (above). `until` is when a timed keep awake runs out (unix ms), and `minutes` how long it was turned on for; both `null` until turned off (and while off). `inhibiting`: keep awake holds an inhibitor, and `inhibitor` which: `"idle"` (unlocked), `"sleep"` (locked), or `null`. `error` is why logind last refused the inhibitor (on `awake.set`, which then leaves it off, or on a lock or an unlock, which leaves it on with the one it had and tries again after 5 s, backing off to once a minute), until it is taken or no longer wanted; else `null`.

`holders`: the apps holding logind inhibitors through the portal's Inhibit (`"source": "portal"`), oldest first, then logind's other block inhibitors of `idle`, `sleep` or `shutdown` (`ListInhibitors`, strata-core's own left out), then the windows holding idle off (`"source": "window"`, #433), then the agent sessions working (`"source": "agent"`: `id` `a:<agent id>`, `app` its title, `appId` `null`, `reason` the tool it runs or `background: <task>`, else `null`; `what` `["sleep"]`, `since` when it began holding, `held` whether a suspend-holding inhibitor is held for it now (`false` while logind refuses it, or for the minute after a suspend by hand); never left out as the same app). `what` is what each stops (`idle`, `sleep`, `shutdown`), `since` when it asked (unix ms), `app` its desktop entry's name (its id without one; "An app" with no id) and `held` whether its inhibitors are held now: an idle-only holder lets go while locked. `app`, `appId` and `reason` come from the app: show them as plain text. A window holder is one per app, Hyprland's window class, among the windows whose `inhibitingIdle` is true: `id` is `w:<class>`, `appId` the class, `app` its desktop entry's name, `reason` `null`, `what` `["idle"]`, `since` when strata-core first saw it and `held` `true`. They are read with Hyprland's windows (window events, and every 15 s).

A logind holder is one per (pid, who, why), with its kinds merged into `what`: `"source": "screensaver"` for an `org.freedesktop.ScreenSaver` caller, which strata-idled holds for it (`appId` the caller's app id, or the name it gave; `app` its desktop entry's name), and `"source": "logind"` for anything else, such as a script under `systemd-inhibit` (`app` its `who`, or "An app"; `appId` `null`). `id` is `l:<pid>:<who>:<hash of why>`, `reason` its `why` (`null` if empty), `since` when strata-core first saw it, `held` `true`. They are read again each time logind's `NCurrentInhibitors` changes, and when strata-idled comes or goes. A logind or window holder is left out while one before it in that order, holding the lock or suspend off, has the same app id or name (any case), so each app shows once.

`idle`: what strata-idled counts (`art.calebstew.Strata.Idle` on the session bus), or `null` while it is not running. `lockAfter`, `screenOffAfter` and `suspendAfter` are each step's seconds idle, `null` for a step that is off. `step` is the step it last ran in this idle stretch (`"lock"`, `"screens-off"`, `"suspend"`), `""` while someone is there. `suspendWaiting`: suspend's time came and a block holds it off; it suspends as soon as that goes. `blocked` is what logind blocks now, of `idle` and `sleep`.

**`power`**: the power profile, the battery's charge limit and power saver at low battery (#244, #412; `power.*`).

```json
{"profiles": {"active": "balanced", "available": ["power-saver", "balanced", "performance"],
              "degraded": "", "holds": [{"application": "steam", "profile": "performance", "reason": "game"}],
              "previous": "balanced", "auto": null},
 "charge": {"enabled": true, "end": 80, "once": false},
 "autoSaver": {"seq": 2, "event": "restored", "profile": "balanced", "reason": "plugged", "percent": 18}}
```

`profiles` is `null` without power-profiles-daemon. `available` is in the daemon's order; `degraded` is why performance runs slower (`lap-detected`, `high-operating-temperature`), or `""`; `holds` are apps holding a profile. `previous` is the last profile in use other than `power-saver`, for turning power saver off again; `null` until one is seen. `charge` is `null` without a battery that supports a limit; `end` is UPower's end threshold in percent, and `once` a pending full charge (the limit off until the next unplug).

`auto` is the profile strata-core goes back to while it holds power saver for a low battery, else `null`. `autoSaver` is the last thing that did since strata-core started, else `null`. `seq` counts from 1, `event` is `on` (switched to `power-saver`) or `restored` (`profile` set back), and `reason` is `low`, `plugged` or `recovered`. `percent` is the charge then, rounded. A profile picked by hand is not an event.

The rule, with the threshold `battery.powerSaver` (default 20, 0 off), follows UPower's display device (any battery, through the battery warnings' follower). On battery at or below the threshold, strata-core sets `power-saver` and keeps the profile it replaced in `auto`. On plugging in, or once the charge is 5 points above the threshold, it sets that profile back if `power-saver` is still in use. It acts on changes, not on every reading: after a switch, nothing switches again until the battery is plugged in or unplugged, or the charge recovers. So a profile picked meanwhile (through strata, or any other profile showing up from the daemon) clears `auto` and is kept. Already on `power-saver` at the threshold, it does nothing and restores nothing. Starting already low switches. `auto` and whether a switch may happen are kept in the store, so a restart in between still restores and does not override a choice. Without power-profiles-daemon, or a battery (UPower's Unknown state), nothing happens. A daemon that comes back on another profile while strata-core holds power saver is set to power saver again. A reading of the daemon taken before a profile strata-core set is not believed about the profile in use.

**`vpn`**: saved NetworkManager VPN and WireGuard connections (#255; `vpn.*`).

```json
{"networkManager": true,
 "connections": [{"uuid": "5c1e…", "name": "work", "kind": "OpenVPN", "state": "activated",
                  "lastUsed": 1766500000, "pending": "", "error": ""}]}
```

`networkManager` is `false` (and `connections` empty) while NetworkManager is not running. `connections` is by name. `kind` is `WireGuard`, the VPN plugin's name (`OpenVPN`, `OpenConnect`, `strongSwan`, …), or `VPN` for a plugin strata does not know. `state` is `off`, `activating`, `activated` or `deactivating`. `lastUsed` is NetworkManager's `connection.timestamp` (unix seconds; `0` for never). `pending` is `up` or `down` while strata's call is under way, else `""`. `error` is why the last attempt failed or the connection dropped, or `""`.
**`calendar`**: the agenda under the overlay's clock (#261; `calendar.*`). Always there; `configured` is `false` (and `days` empty) until a calendar is added.

```json
{"configured": true,
 "days": [{"date": "2026-12-24", "events": [
            {"title": "Christmas Eve", "allDay": true, "continues": false, "calendar": "Family", "color": 1},
            {"title": "Standup", "allDay": false, "continues": false, "start": 1798120800000, "end": 1798122600000,
             "calendar": "Work", "color": 0, "location": "Room 2",
             "meeting": "https://meet.google.com/abc-defg-hij", "url": "https://calendar.example.com/e/1",
             "description": "Notes for the standup."}]},
          {"date": "2026-12-25", "events": []}],
 "calendars": [{"id": "c19b4…", "name": "Work", "color": 0, "fetched": 1798122000000, "error": null},
               {"id": "c19b5…", "name": "Family", "color": 1, "fetched": null, "error": "not found (the address may have been reset)"}],
 "skipped": 0,
 "keyringLocked": false}
```

`days` is today and tomorrow in the local zone, each with every event that overlaps it, ended ones included (the shell drops those): all-day events first, then by `start`. `start` and `end` (unix ms) are there for timed events only; an all-day event covers its whole day. `continues`: it began on an earlier day. `color` is an index into the project colours (`Theme.projectColor`), handed out per calendar. What a row opens (#376), each there only when the feed has it: `meeting` is a Google Meet, Zoom or Teams link (`https://` on `meet.google.com`, `zoom.us`, `zoomgov.com` and their subdomains, `teams.microsoft.com` or `teams.live.com`, with that service's meeting path, and no user or port). It is the first found in `X-GOOGLE-CONFERENCE` or Microsoft's `X-MICROSOFT-*` meeting properties, then `LOCATION`, then `URL`, then `DESCRIPTION`. Any other address is never taken for a meeting. `url` is the event's page: its `URL` when that is https and not a meeting, else the Google Calendar event link in its description. Both are at most 1024 characters. `description` is the `DESCRIPTION` as plain text, at most 500 characters: Google's invitation block (between its `-::~:~::~:` lines) is cut out, simple HTML tags are dropped, and blank lines are folded. `calendar.lock` sends none of these. `calendars` is in the order they were added; `fetched` is when it was last read or found unchanged (unix ms; `null` before the first read since strata-core started), and `error` why the last read failed (`not found (the address may have been reset)`, `cannot connect (offline?)`, `timed out`, `the server answered 500`, `not an iCalendar feed`, …), else `null`. `skipped` counts repeating events not fully expanded. `keyringLocked`: the last round found the keyring locked.

**`nightLight`**: night light (#252; `nightLight.*`), while `nightLight.enable` is on.

```json
{"available": true, "on": true, "temperature": 4000,
 "schedule": {"from": "sunset", "to": "sunrise"}, "scheduled": true, "held": false,
 "next": 1797061680000, "nextIfToggled": 1797096720000, "error": null}
```

`available`: hyprsunset answered the last request. `on` is whether it is tinted (or would be, while hyprsunset is down). `schedule` is the configured one as written, or `null`; `scheduled` whether it is in use (a sun end with no location is not). `held`: turned against the schedule. `next` is when it next turns on or off by itself (unix ms), and `nextIfToggled` when it would after a `nightLight.set` the other way; both `null` without a schedule, or when that is more than a few days out (a polar night). `error` is why hyprsunset could not be told, or why the schedule is not used; else `null`.

**`display`**: every monitor plugged in, and strata's temporary change to each (#439; [Display and keyboard](#display-and-keyboard)).

```json
{"available": true,
 "monitors": [{"name": "eDP-1", "description": "BOE NE135A1M-NY1", "make": "BOE", "model": "NE135A1M-NY1",
               "width": 2256, "height": 1504, "refreshRate": 60.0, "scale": 1.25, "x": 0, "y": 0,
               "disabled": false, "mirrorOf": null, "focused": true, "changed": null},
              {"name": "HDMI-A-1", "description": "Epson EB-W49 X5JK", "make": "Epson", "model": "EB-W49",
               "width": 1280, "height": 800, "refreshRate": 60.0, "scale": 1.0, "x": 0, "y": 0,
               "disabled": false, "mirrorOf": "eDP-1", "focused": false,
               "changed": {"placement": "mirror", "mirror": "eDP-1", "scale": null}}]}
```

`available`: Hyprland answered. `monitors` includes those turned off (`disabled`). `mirrorOf` is the connector it mirrors, or `null`. `changed` is strata's change, `null` when there is none: `placement` is `mirror`, `left`, `right`, `off` or `null` (only the scale changed), `mirror` the connector it was set to mirror, `scale` the scale strata set or `null`.

**`keyboard`**: the main keyboard's layouts (#439). The keyboard Hyprland calls main, else the first with more than one layout, else the first.

```json
{"keyboard": "at-translated-set-2-keyboard", "active": 1, "name": "German",
 "layouts": [{"code": "us", "variant": "", "name": "English (US)"}, {"code": "de", "variant": "nodeadkeys", "name": "German"}]}
```

`layouts` follows the config's `kb_layout` (and `kb_variant`), empty without Hyprland. `active` is the index of the active one and `name` its name. A layout's `name` is `null` until it has been active once since strata-core started (Hyprland names only the active one). Updated on Hyprland's `activelayout` event.

**`weather`**: the desktop's weather (#406; [Weather](#weather)). `null` unless `weather.enable` is on and a location is set; otherwise always there.

```json
{"at": 1797067800000, "units": "metric", "offset": 0,
 "now": {"temp": 4.1, "code": 2, "isDay": true},
 "today": {"date": "2026-12-25", "high": 7.0, "low": 1.2},
 "rainFrom": 1797084000000,
 "hours": [{"at": 1797066000000, "temp": 4.4, "code": 2, "isDay": true, "rain": false}],
 "error": null}
```

`at` is when the forecast was fetched (unix ms), `null` before any has been; `now`, `today` and `offset` are `null` then too, and `error` says why. `units` is `metric` (°C) or `imperial` (°F). `offset` is the place's UTC offset in seconds, from Open-Meteo. `now.code` and each hour's `code` are WMO weather codes (0 clear, 1 to 3 cloud, 45 and 48 fog, 51 to 57 drizzle, 61 to 67 rain, 71 to 77 snow, 80 to 86 showers, 95 to 99 thunderstorms); temperatures are to a tenth of a degree. `today` is the day `now` falls in at the place, from the forecast; `null` once the forecast has no such day. `hours` start at the hour now is in and run to the forecast's end (up to two days); the part is rebuilt every minute, so past hours drop off without the network. An hour's `rain` is a 50 % chance of precipitation or more, or a rain, snow, shower or storm code (drizzle alone is not). `rainFrom` is the first rainy hour in the next 12 (at or before now: it is raining), else `null`. `error` is why the last fetch failed, kept with the previous forecast until one succeeds; `null` after a success. A forecast is kept across restarts for the same rounded coordinates and units, and deleted at start when they no longer match (or no location is set).

**`location`**: GeoClue and its agent (#431; [Location](#location)). Always present while the daemon runs.

```json
{"installed": true, "available": true, "enabled": true, "inUse": false, "error": null}
```

`installed`: the system bus has a GeoClue to start (false once it says there is none: the overlay's tile drops out). `available`: strata-core is registered as GeoClue's agent. `enabled`: the switch ([`location.set`](#location)). `inUse`: GeoClue's Manager says a client other than a system component is reading the location. `error`: why the agent is not registered (`GeoClue is not installed`, GeoClue's refusal when `strata` is not a whitelisted agent), else `null`. Who reads it is in the `capture` part.

**`notifications`**: notification history, unread count, focus mode and app rules.

```json
{
  "unread": 2,
  "count": 1,
  "apps": [
    {"app": "Signal", "group": "app:Signal", "groupName": "Signal", "project": null,
     "count": 1, "unread": 1, "critical": false, "time": 1797000000000,
     "source": "app", "desktopEntry": "signal", "appIcon": "signal-desktop"}
  ],
  "focus": ["1", "3"],
  "focusUntil": {"1": 1797003600000},
  "rules": [
    {"app": "Spotify", "rule": "mute", "config": true},
    {"app": "Slack", "rule": "noToasts", "config": false}
  ],
  "history": [
    {
      "id": 12, "app": "Signal", "summary": "Ann", "body": "lunch?", "bodyMarkup": "<b>lunch?</b>",
      "image": null, "appIcon": "signal-desktop",
      "urgency": "normal", "source": "app", "project": null, "projectName": null,
      "group": "app:Signal", "groupName": "Signal", "desktopEntry": "signal",
      "time": 1797000000000, "read": false,
      "open": true, "actions": [{"key": "default", "label": "Open"}]
    }
  ],
  "locked": false,
  "sharing": false,
  "server": "owned",
  "toasts": [12],
  "toastTimeouts": {"12": 4000}
}
```

| Field | Meaning |
|---|---|
| `unread` | Notifications not yet seen: the status line's cyan segment shows while it is above 0. |
| `count` | How many notifications the history holds (all of them, not only the 50 in `history`). |
| `apps` | The history by notification-centre group (`group`, as on history entries): how many each has (`count`), how many unread, whether any is critical, and its newest `time`, with `app`, `project`, `source`, `desktopEntry` and `appIcon` from its newest notification to draw its icon, and `groupName`. Groups with a critical notification first, then by their newest. |
| `focus` | Ids (as strings) of the projects in focus mode. |
| `focusUntil` | For each timed focus mode, keyed by project id: when it ends, in unix ms. A project in `focus` but not here is on until turned off. |
| `rules` | The app rules: `app` as it was given, `rule` (`mute`, `noToasts`, or `silent`: toasts as usual, no sound), and `config`, true for one from the daemon config (which wins over a stored rule for the same app, and cannot be changed over RPC). The daemon config's come first. |
| `history` | The newest 50, newest first. `urgency` is `low`, `normal` or `critical`; `source` is `app` (D-Bus), `agent` or `system`; `project` is a project id as a string, or `null`, and `projectName` its display name; `time` is unix milliseconds. `group` is the notification centre's group: `agent:<project id>` for an agent's (`agent:` outside every project), so a project keeps one group when renamed and two projects of one name stay apart; `app:<app>` for the rest. `groupName` is what the centre calls it: for an agent group, its project's name as it is now (`Agents` outside every project; for a deleted project, its `app` without ` agents`), else the `app`. |
| `history[].open` | The sender still listens: its `actions` can be invoked (`notifications.invoke`). Closed notifications have no actions. |
| `history[].body`, `bodyMarkup` | `body` is plain text (markup stripped, entities decoded), for anything that draws text. `bodyMarkup` is the same body as a safe subset of Qt `StyledText`, built by strata-core: text escaped, and only `<b>`, `<i>`, `<u>` and `<a href>` (http, https, or mailto without its query, percent-encoded), balanced. Render it with `Text.StyledText` and nothing richer, and check a link's scheme again before opening it. Never render `body` as markup. |
| `history[].image`, `appIcon` | The notification's image as a `file://` URL to a file that was a regular image-sized file when it arrived (never a remote URL), or `null`; a themed icon name (letters, digits, `._+-`), or `null`. Pixels sent as `image-data` only reach the toast. |
| `history[].resident` | Open, and stays open when an action is invoked (the `resident` hint): a player's controls. The notification centre does not dismiss it when it opens it. |
| `history[].reply` | For open notifications that take an inline reply, `{"placeholder", "label"}`, as in the toast; otherwise `null`. |
| `toasts` | Ids of the notifications shown as toasts right now. With the history entries (which are open), enough to rebuild the toasts after missing events. |
| `toastTimeouts` | For each toast up, keyed by its id as a string: the `timeoutMs` it was shown with (not what is left of it), or `null` if it is sticky. |
| `locked` | The session is locked (logind's `LockedHint`): no toasts. |
| `sharing` | A Hyprland screencast runs (the screen or a window is shared): no toasts. Overlapping shares count until the last one stops; `notifications.endSharing` clears it. |
| `server` | The D-Bus side: `owned` (strata-core is `org.freedesktop.Notifications`), `taken` (another notification daemon has the name, and strata-core left it alone), `unavailable` (no session bus) or `starting`. History, focus mode and agent attention work in every case. |

The attention router decides what interrupts:

| Notification | Result |
|---|---|
| App muted (source `app`) | History only, read, whatever its urgency |
| Screen locked | History only (unread, except low urgency) |
| Screen shared | History only (unread, except low urgency); a toast up when sharing starts is hidden |
| App set to no toasts (source `app`) | History only (unread, except low urgency), whatever its urgency |
| Low urgency | History only, read |
| Critical | Toast until dismissed |
| Normal, focused project in focus mode | History only, unread |
| Normal | Toast for 4 s (or the sender's `expire_timeout`; 0 is sticky), then unread |
| Agent, focus mode, another (or no) project | History only, unread |
| Agent otherwise | As its urgency says |

A toast expiring only hides the toast: the notification stays *open* (its actions work from the history) until it is dismissed, an action or reply is sent, its sender closes it, the history is cleared, or more than 64 are open (the oldest closes, reason 1). Transient notifications (the `transient` hint) are never stored: they are toasts or nothing.

The history holds what still wants the user. A notification leaves it when the user dismisses it, invokes one of its actions (unless it is resident) or replies, opens it from the notification centre (which dismisses one it opened without the default action, unless it is open and resident), and when its sender closes it while it is open (D-Bus `CloseNotification`, reason 3: it no longer applies, say the message was read in the app). One that timed out, or closed because more than 64 were open, stays until the user deals with it or it is among the oldest past the 500 kept; so does a hosted agent's Bypass or Auto notice once the agent leaves the mode (closed and read), as a record that it ran without asking.

Text is plain text, never markup (UIs must render it as such), except `bodyMarkup` (above). strata-core advertises `body-markup` and `body-hyperlinks` over D-Bus, so senders' bodies may carry markup; it reaches clients only as `body` (stripped) and `bodyMarkup` (sanitised), never as sent. Fields are bounded: `app` is cut to 256 bytes, `summary` to 1 KiB, `body` to 16 KiB (before sanitising; `bodyMarkup` to 32 KiB), action keys and labels (at most 16 actions), the desktop entry, icon name and reply placeholder to 512 bytes each, and an `image-data` image is scaled down to 64 pixels on a side.

A D-Bus notification's `project` is that of the window its sender runs in: the sender's PID, or one of its ancestors, is a window's PID on a project's workspace (`notify-send` in a project terminal, a build tool, an editor). Others belong to no project. The focused project at arrival is not used: a chat message arriving while you work is not about your work.

**`capture`**: apps reading a microphone or a camera, sharing the screen, or reading the location, for the status line's privacy mark (#288, #431). Always present while the daemon runs.

```json
{"uses": [{"kind": "screen", "app": "Firefox", "class": "firefox", "project": null, "device": null, "muted": false, "target": {"project": 1}},
          {"kind": "mic", "app": "Discord", "class": "discord", "project": 4, "device": "Noise Canceling Source", "muted": false, "target": null}],
 "sources": {"pipewire": true, "cameras": true}}
```

| Field | Meaning |
|---|---|
| `uses` | Screen first, then camera, then mic, then location; by `app` within each. One entry per kind, app and project. `[]` when nothing is captured. |
| `uses[].kind` | `screen` (a screencast is read, or Hyprland reports one running), `camera`, `mic` or `location` (GeoClue says it is in use). |
| `uses[].app` | For people, from the window of the capturing process or its nearest parent with one (a terminal's program by its binary), else PipeWire's `application.name` or the binary. `null` when nothing names it: a share Hyprland reports that PipeWire shows no reader of, with no single pick to guess from. |
| `uses[].class`, `project` | The class of that window, and the project it is in; `null` without one. For an unnamed share, `class` is the share picker's guess. |
| `uses[].device` | The source read, for people (`Laptop Webcam Module`, a filter's `Noise Canceling Source`), or `null`. |
| `uses[].muted` | A mic only: every source it reads is muted in PipeWire, on the way through filters too. An app's own mute is not seen. |
| `uses[].target` | A screen only, when the share picker chose it and it is the only share running: `{"project": id}`, `{"window": title, "class": class, "project": id \| null}`, `{"screen": name}` or `{"region": output}`; else `null`. strata's own recording has its own, always. |
| `uses[].recording` | strata's own [screen recording](#screen-recordings), when it started (Unix milliseconds), for a timer; `null` for every other use. Its app is `strata`: gpu-screen-recorder has no window. While it runs, a share Hyprland reports that PipeWire does not name is taken to be the recording, not listed beside it. |
| location uses | One per app named, or one with `app` `null` when none could be. A Flatpak is named when the portal's `location` table gives it a new last-use time up to 30 s before the location came into use, or while it is: its app id is the `class`, and `app` its last part (`org.gnome.Maps` → `Maps`). An unsandboxed app is named from its GeoClue client's self-declared `DesktopId` (`firefox`), when GeoClue lets strata-core read its clients; the portal's own client is left out. strata-core's own fix is `strata`. Names stay until GeoClue says nothing is in use. |
| `sources` | Whether each input is being read: `pipewire` (`pw-dump --monitor` runs; restarted with backoff when it exits) and `cameras` (inotify on `/dev/video*`). Without one, its captures are not listed. |

A mic is a running `Stream/Input/Audio` node reading an `Audio/Source`, looking through filter chains (nodes with a `node.link-group`, such as rnnoise), which never count themselves. Streams that read a sink (desktop audio) or are `stream.monitor` (level meters) do not count. A camera is a running `Stream/Input/Video` node reading a camera source (`media.role` Camera, or `device.api` v4l2 or libcamera), or any process but PipeWire's own holding `/dev/video*` open (found from `/proc/*/fd` on each inotify open or close). A screen use is a running `Stream/Input/Video` node reading any other video source (xdg-desktop-portal-hyprland's screencast), or the `notifications` part's `sharing`.

**`media`**: media paused because the audio output it played on went away (#567), for the OSD's "Paused" pill. Present while `media.pauseOnUnplug` is on and strata-core has a session bus. `{"unplugPaused": null}` until something was paused, then `{"unplugPaused": {"seq": 1, "device": "WH-1000XM4", "reason": "disconnected", "players": ["Spotify"]}}`: `seq` counts up from 1 for each pause since strata-core started, `device` is the device (for a sink that went away) or the port (`Headphones`, for a jack) for people, `reason` is `disconnected` for a Bluetooth device and `unplugged` otherwise, and `players` are the MPRIS players' `Identity`s. An unplug with nothing playing leaves the part as it was.

The outputs come from the same `pw-dump --monitor` as the `capture` part. An unplug is one of three things. The first is the default sink's node going away with no new sink of its device replacing it (a Bluetooth profile switch replaces it). That is decided once the device has gone too and WirePlumber has moved the default, else after 500 ms, or after 3 s while the device is still there. The second is the default sink's port moving off a headphones or headset port that then reads `available: "no"` (a 3.5 mm jack with one node). The third is the default leaving a sink whose headphones port then reads so (a jack whose headphones and speakers are nodes of their own, as on SOF/UCM laptops). Virtual sinks, filter chains and strata's own role sinks are never watched. A device connecting, an output or port picked by hand, the first graph after a start, and WirePlumber going away (its `default` metadata goes too) are not unplugs. Meanwhile the home-manager module's WirePlumber script holds the sound back (see [Pausing on unplug](configuration.md#pausing-on-unplug)). strata-core then calls `Pause` (never `PlayPause`, which could undo a pause Bluetooth's AVRCP already sent) on every `org.mpris.MediaPlayer2.*` name whose `PlaybackStatus` is `Playing`, except playerctld's, and resumes nothing.

**`recording`**: strata's own [screen recording](#screen-recordings) (#434), while strata-core can record (it has `$XDG_RUNTIME_DIR`, and `recordings.enable` is on). `{"state": "idle" | "picking" | "recording" | "stopping", "started": int | null, "target": object | null, "audio": "none" | "mic" | "system" | "both"}`: `picking` while the share picker asks what to record, `stopping` while the file is finished. `started` (Unix milliseconds) and `target` (as the `capture` part's `uses[].target`) only while `recording`. `audio` is what the recording hears, and while idle `recordings.audio`, the sound the palette offers first. The palette's "Record the screen…" / "Stop recording" follow it.

**`keys`**: the keys just pressed (#495), while a recording or share asked for them (`share.choose` with `keys`). `{"place": object | null, "seq": int, "chord": {"combo": string, "name": string} | null}`. `place` is where to show them once that capture is live, and until it ends: a recording's while the `recording` part says `recording`, an app's while its screencast runs (Hyprland does not say whose screencast stopped, so another share's stopping first can end it early). A pick not live within 30 seconds is dropped. Places: `{"screen": NAME}`, `{"project": ID}` (on its monitor), or a region, `{"screen", "x", "y", "width", "height"}` relative to the screen; `null` while nothing shows them or the session is locked. `chord` is the last of strata's binds pressed: its Hyprland `combo` (`"ALT+SHIFT+H"`) and its `name` in `programs.strata.binds`. `seq` counts them, so a repeat is a change. Only binds with Super, Alt or Ctrl tell strata-core (the module's Lua config sends `custom>>strata-key>>COMBO>>NAME` with Hyprland's `event` dispatcher), so plain typing never shows. The pill on the screen is the shell's.

**`agents`**: `[Agent]`, coding agents known from their hooks or run by the agent host ([agents.md](agents.md)), oldest first. Always present (`[]` with no agents) while the daemon runs.

```json
{
  "id": "claude-code:8f2c61b0-3e9a-4c1d-9a57-2b6f0e4d1c3a",
  "project": "1",
  "name": "feature",
  "state": "needs_permission",
  "detail": "Bash: cargo test",
  "updatedAt": 1797641854203,
  "projectId": 1,
  "projectName": "strata",
  "adapter": "claude-code",
  "adapterLabel": "Claude Code",
  "session": "8f2c61b0-3e9a-4c1d-9a57-2b6f0e4d1c3a",
  "cwd": "/home/me/src/strata-wt/feature",
  "pid": 217326,
  "since": 1797641854203,
  "startedAt": 1797641853871,
  "ended": false,
  "hosted": false,
  "handedOffAt": null,
  "worktree": null,
  "branch": null,
  "reviewedAt": null,
  "awaitingReview": false,
  "title": "Fix the flaky test",
  "suggestion": null,
  "live": null,
  "model": null,
  "permissionMode": null,
  "intake": false,
  "limit": null,
  "resumeAt": null,
  "proposal": null,
  "remote": false
}
```

| Field | Meaning |
|---|---|
| `id` | `<adapter>:<session id>`. |
| `project` | The project's id as a string (the shared schema's type), or `null` outside every project. `projectId` is the same as a number, matching `projects[].id`. Linked by working directory or git worktree. |
| `name` | The repository or worktree directory the agent works in. |
| `state` | `idle`, `running`, `needs_permission`, `waiting_input`, `done` or `failed`. The status line pulses while any agent is `needs_permission` or `waiting_input`. |
| `detail` | One line: the tool call, the question, the last reply's first line, the error. May be `null`. |
| `updatedAt` | When `state` or `detail` last changed, unix milliseconds. |
| `since` | When the current `state` began, unix milliseconds. |
| `startedAt` | When strata first heard of the agent. |
| `pid` | The agent's process, if known. |
| `ended` | The process died mid-turn (`state` is `failed`); the entry disappears after 10 minutes. |
| `hosted` | strata runs this agent itself, through the [agent host](#agent-host); `false` for an agent in a terminal, watched through its hooks. A hosted agent has no `pid`. |
| `handedOffAt` | When a hosted agent was handed over to a terminal (`agent.handOff`), unix milliseconds; `null` if it never was. Such an agent has `hosted: false` from then on and is watched through its hooks; it is never hosted again. Spend does not use it: a handed-off session's transcript is counted from after its last SDK result. |
| `worktree`, `branch` | A hosted agent's git worktree and the branch made for it (`agent.spawn`); `null` otherwise (a handed-off agent keeps them). |
| `pullRequest` | The pull request last opened (or updated) from its branch by `agent.pullRequest`, `{"url", "number"}`; `null` if none, or without a worktree. |
| `reviewedAt` | When its review was last closed, by `agent.merge`, `agent.pullRequest` or `agent.dismiss` (unix milliseconds); `null` if never, or without a worktree. |
| `awaitingReview` | It is `done`, has a worktree, and was not reviewed since it became done (`reviewedAt` before `since`): the inbox's "done · review" group. Finishing again asks for a new review. |
| `title` | What surfaces call the agent: a hosted agent's title ([agents.md](design.md#hosted-agents)), also its Claude Code session's name, else `name`. Never empty; plain text, at most 60 characters. |
| `suggestion` | A hosted agent's suggested next prompt (one plain paragraph, at most 500 characters), while it is `done` and until its next turn; else `null`. See [agents.md](agents.md#agent-window). |
| `model` | A hosted agent's model: the one its running session last reported (`claude-opus-5-5`), else the one it starts with (an alias or id, as `agent.model` set it); `null` for Claude Code's default and for agents in terminals. See [agents.md](agents.md#model-and-permission-mode). |
| `permissionMode` | A hosted agent's permission mode (`default`, `acceptEdits`, `plan`, `auto`, `dontAsk`, `bypassPermissions`): as set, or as its session last reported (`init`, `status`); `null` until either (Claude Code's settings decide) and for agents in terminals. |
| `intake` | A project's [intake conversation](#project-intake): it runs in the project's main checkout (`cwd`) with read-only tools, belongs to that project, and has no worktree, branch or review. Surfaces other than the project's intake tab leave it out (the inbox, the overlay's agent list); its permission requests are in `agentRequests` as any hosted agent's are. `false` for every other agent. |
| `remote` | Remote control is on for this hosted agent (`agent.remote`): its permission requests and questions also go to the phone bridge. `false` for agents in terminals, handed-off ones included. |
| `relay` | It is at the `conversation` level: its prompts and final replies go to the phone too. Only with `remote`. |
| `limit` | The usage limit that stopped its last turn, while it is `failed` on it ([agents.md](agents.md#usage-limits)): `{"type", "resetsAt"}`, the window (`five_hour`, `seven_day`, ...; as in the [`limits` part](#parts)) and when it resets (unix milliseconds), either `null` when strata does not know. Then `detail` says so ("5-hour limit reached"). A hosted agent's comes from its failed turn's result (HTTP 429, or Claude Code's usage limit message) and the window its session reported refusing the turn, else `limits.limited`; a terminal agent's from its `StopFailure` hook's `rate_limit`. `null` once it moves on. |
| `proposal` | A regular hosted session's [proposal card](#session-proposals): `{"title", "branch", "brief", "model", "mode"?, "proposedAt"}`, until the user starts or closes it; `null` otherwise. Its text was written by the agent: show it as plain text. |
| `resumeAt` | When strata will prompt it to go on after its limit resets (`agent.resumeAtReset`), unix milliseconds; `null` if it was not asked to. Only while `limit` is set. |
| `live` | A hosted agent's live status, for the agent window's status strip (see [agents.md](agents.md#status-strip)); `null` for agents in terminals (handed-off ones included). `{"tool", "turnStartedAt", "turnEndedAt", "tokens", "costUsd", "context", "todos": [Todo], "tasks": [Task], "queued": [Queued], "unsent": [Queued], "held": [Held]}`: `tool` is the tool call it is running ("Bash: cargo test"), `null` between calls and outside a turn; `turnStartedAt` and `turnEndedAt` are when the current or last turn began and ended (unix milliseconds; `turnEndedAt` is `null` while it runs, and both are `null` before the first turn); `tokens` and `costUsd` are the turn's output tokens and estimated cost so far, sub-agents included. `context` is how full the session's context is, `{"tokens", "limit"}`: `limit` is where Claude Code compacts it (its auto-compact threshold), or the model's whole window while auto-compact is off. It is `null` until the host has sent a `strata_context` message (see `agent.host.message`), and from a compaction's boundary, or a main-loop response from another model than the one that answered when it was sent (a model switch), until the next one; between them, each main-loop response's usage (input, cache reads and cache writes) updates `tokens`. A `Todo` is an item of the session's todo list, in the agent's order: `{"text", "activeForm", "status": "pending" \| "in_progress" \| "completed"}`, `activeForm` being the item as it is being done ("Running the tests") or `null`. The list comes from the main loop's calls of either todo tool: `TodoWrite` replaces it whole, `TaskCreate` adds an item once its result gives the item's id, and `TaskUpdate` changes or (`deleted`) removes one. Each call takes effect when its result comes, and not at all when Claude Code refuses it (`is_error`). A list whose items are all completed goes when the next turn begins; at most 32. A `Task` is `{"id", "kind": "agent" \| "background", "type", "description", "status": "running" \| "done" \| "failed" \| "stopped", "startedAt", "endedAt", "tools", "lastTool"}`: `type` is a sub-agent's type (`Explore`) or what runs in the background (`Bash`, `monitor`, ...), `tools` its tool calls and `lastTool` its last tool where known (else `null`). Tasks that ended stay until the next turn begins; at most 32. A `Queued` is a prompt sent (`agent.prompt`) that the session is not done with, oldest first: `{"uuid", "text", "truncated", "sentAt", "taken", "midTurn", "attachments"?, "held"?}`. `held` (absent when false) is a prompt withdrawn to be edited, waiting in the host (`agent.prompt.hold`) until `agent.prompt.release`. `text` is what the user wrote (multi-line plain text, cleaned, at most 2048 characters); `taken` is false while it waits behind the running turn (`agent.prompt.cancel` can withdraw it), and true once the session has taken it, into the running turn or as a turn of its own, until that turn ends. `attachments` (absent when none) are what was attached to it, as `{"id", "name", "kind", "bytes"}`. `midTurn` is true when it was sent while a turn ran (or was still waiting when strata-core restarted); one sent to an idle agent is taken at once, and clients need not show it as waiting. Its conversation item is the `prompt` whose `uuid` is the same. One Claude Code never reports (a host older than prompt uuids) leaves when the turn ends. When the session closes (stopped, ended by itself, lost with the host), the ones Claude Code had queued and not taken will not run: they move to `unsent` (but for one that was design notes alone) until a client takes them back with `agent.prompt.unsent`; the agent window puts them back in the reply box when their tab is shown. One whose `agent.prompt` is still on its way stays queued, since that call resumes the session with it. At most 32 of each. A `Held` is a message from another session that the session holds back from Claude, oldest first, from Claude Code's `peer_message_hold` messages (`state` `held`) until it is released or dropped: `{"key", "from", "cause", "expires", "canDeliver", "heldAt"}`. `from` is the sender's name, `cause` Claude Code's reason (`mode-mismatch`, `explicit-setting`, ...; `null` when it gives none), `expires` true when Claude Code drops it after a few minutes unless it is delivered (the holds between sessions in different permission modes), `canDeliver` false where a setting holds it. While an agent holds one it needs you, whatever its `state`: its tab is mauve, the status strip says so, and the inbox lists it. At most 16. Not stored: strata-core starts it empty after a restart, but for the tasks and queued prompts the host reports when it attaches. Every other string in it is one line of plain text (control, bidi and invisible characters removed, at most 160 characters). |

**`spend`**: what agents spent this week (since Monday, local time), from hosted agents' SDK results and terminal agents' transcripts ([agents.md](agents.md#spend)). Recomputed as spend arrives and every 10 seconds, so it rolls over to a new week on its own.

```json
{
  "since": "2026-12-14",
  "costUsd": 12.34, "inputTokens": 52000, "outputTokens": 81000, "cacheReadTokens": 9100000, "cacheWriteTokens": 410000,
  "estimate": true,
  "projects": [{"project": 1, "projectName": "strata", "costUsd": 11.9, "inputTokens": 50000, "outputTokens": 80000, "cacheReadTokens": 9000000, "cacheWriteTokens": 400000}]
}
```

| Field | Meaning |
|---|---|
| `since` | The first day counted, `YYYY-MM-DD`. |
| `costUsd` | Estimated US dollars: the Agent SDK's figures for hosted agents, strata's copy of the API list prices for terminal agents. On a subscription this is a measure of usage, not a bill. |
| `*Tokens` | Input, output, cache read and cache write tokens. |
| `estimate` | Always `true`: label the number as an estimate. |
| `projects` | Each project's share, most expensive first; `project: null` is spend outside every project. |

**`limits`**: the account's usage limit windows, as hosted sessions last reported them (the Agent SDK's `rate_limit_event`), for the overlay's Spend tile ([agents.md](agents.md#usage-limits)). Always present while the daemon runs; kept across restarts.

```json
{
  "windows": [
    {"type": "five_hour", "status": "allowed_warning", "utilization": 0.86, "resetsAt": 1797650000000, "seenAt": 1797641000000, "stale": false},
    {"type": "seven_day", "status": "allowed", "utilization": 0.41, "resetsAt": 1797980000000, "seenAt": 1797641000000, "stale": false}
  ],
  "limited": null
}
```

| Field | Meaning |
|---|---|
| `windows` | One per window reported, the 5-hour and weekly ones first, then `seven_day_opus`, `seven_day_sonnet` and `overage`. Empty until a hosted turn reports one. |
| `type` | The SDK's `rate_limit_type`. |
| `status` | `allowed`, `allowed_warning` (nearly used up) or `rejected` (requests are refused until it resets). |
| `utilization` | How much of the window is used, 0 to 1; `null` when the report did not say. |
| `resetsAt`, `seenAt` | When the window resets, and when it was last reported; unix milliseconds (`resetsAt` may be `null`). Only hosted turns report: with none running, the figures are as old as `seenAt`. |
| `stale` | Its reset has passed since it was reported: `status` reads `allowed` and `utilization` `0` until the next report. |
| `limited` | The limit in force for every model: of the 5-hour and weekly windows that are `rejected`, the one that resets last, as `{"type", "resetsAt"}`; else `null`. A per-model window (`seven_day_opus`, ...) holds only that model's agents, so it is left out. |

**`agentRemote`**: remote access, approving hosted agents' requests from a phone ([proposal](proposals/phone-approvals.md)). Always present while the daemon runs.

```json
{"enabled": true, "configured": true, "settings": {"allowOversized": false, "freeText": false, "deskDelaySecs": 30, "relay": false, "relayAway": true, "newLevel": "off"}, "intakes": [], "generation": 2, "status": "connected", "detail": "strata in Approvals, answering @caleb", "link": null, "server": null, "others": [], "confirmed": null, "since": 1797641854203, "locked": false}
```

| Field | Meaning |
|---|---|
| `enabled` | The bridge is installed (the config's `remote.enable`, set by `programs.strata.agents.remote.enable`): remote access can be configured. |
| `configured` | A token is stored and the settings saved (`agent.remote.configure`): agents can be switched on with `agent.remote`. |
| `settings` | `allowOversized` (offer "Allow (see file)" for input too long for a card), `freeText` (text typed on the phone may reach agents), `deskDelaySecs` (how long a request waits before it is posted while the session is unlocked), `relay` (conversations may be relayed: agents at the `conversation` level and intakes on the phone), `relayAway` (relay only while the session is locked; the bridge catches up on the last reply when it locks), `newLevel` (the level a new hosted session starts at). |
| `intakes` | The projects whose intake is on the phone (`project.intake.remote`), in order. |
| `generation` | Bumped by every configure and forget. |
| `status` | What the bridge last said (`agent.remote.status`): `off` (nothing since strata-core started, or its connection closed), `connecting`, `connected` or `error`. |
| `detail` | One line from the bridge, or `null`. |
| `link` | A discord.com link the bridge offers with its status, or `null`. |
| `since` | When `status` last changed, unix milliseconds; 0 before it has. |
| `server` | With `error`, when the bot's server has others in it: `{"id", "name"}`; else `null`. |
| `others` | Who else is in it (`agent.remote.status`): `{"id", "name", "bot", "admin", "confirmed"}`, ids as strings; `admin` when they can read every channel. Empty unless `server` is set. |
| `confirmed` | Whom the user confirmed (`agent.remote.confirm`): `{"server", "members": [{"id", "name", "bot"}]}`, or `null`. |
| `locked` | The session is locked (logind's `LockedHint`), so nobody is at the desk. `false` when strata-core cannot follow the lock state. |
| `closed` | How the last 32 requests ended, oldest first: `{"requestId", "outcome", "via"}`, as their conversation's `requestClosed` says. Published before `agentRequests`, so a client that sees a request go already knows how. |

**`agentHost`**: the agent host, and whether it runs the build strata-core expects ([agents.md](agents.md#restarts)). Always present while the daemon runs.

```json
{"attached": true, "build": null, "expected": "/nix/store/…-strata-sidecar-0.1.0", "stale": true, "gaveUp": false, "notice": "Agent host is out of date: restarts when agents are idle"}
```

| Field | Meaning |
|---|---|
| `attached` | A host is attached. |
| `build` | The build the host (attached, or the last one) reported: its store path, or `null`. |
| `expected` | The build strata-core was configured with (`agentHost.build`), or `null`: then no host is stale. |
| `stale` | The host reported another build than `expected`, or none. |
| `gaveUp` | It is `stale`, and restarting it did not help (or the restart command failed): strata does not try again until strata-core restarts, so the agent window and the inbox show it as needing the user. |
| `notice` | What the agent window and the inbox show, or `null`: "Agent host is out of date: restarts when agents are idle" while it waits to restart, and another line once restarting it did not help. Plain text. |

**`agentRequests`**: `[Request]`, what hosted agents wait on: permission requests and questions not yet answered, oldest first ([agents.md](agents.md#permission-requests)). Always present while the daemon runs. A request leaves the part as soon as it is answered, from anywhere.

```json
{
  "id": 12,
  "agent": "claude-code:8f2c61b0-3e9a-4c1d-9a57-2b6f0e4d1c3a",
  "agentName": "Fix the flaky test",
  "session": "8f2c61b0-3e9a-4c1d-9a57-2b6f0e4d1c3a",
  "toolUseId": "toolu_01",
  "kind": "permission",
  "tool": "Bash",
  "input": {"command": "rm -r target", "description": "Clean the build"},
  "truncated": false,
  "summary": "Bash: rm -r target",
  "target": "rm -r target",
  "title": "Claude wants to run rm -r target",
  "description": null,
  "blockedPath": null,
  "decisionReason": null,
  "questions": [],
  "subagent": false,
  "askedAt": 1797641854203,
  "project": "1",
  "projectId": 1,
  "projectName": "strata",
  "canAlwaysAllow": true,
  "hiddenChars": false,
  "ownDesign": false,
  "closedDesign": null
}
```

| Field | Meaning |
|---|---|
| `id` | What `agent.request.answer` takes. |
| `kind` | `permission`, `question` (the tool `AskUserQuestion`), `plan` (the tool `ExitPlanMode`: strata-core writes its `input.plan` as `.strata/design/plan.html`, its `target`, and shows it as the agent's design when `agent.host.design` would open it unasked; when the agent has its own design shown, that design is the plan's `target` instead, nothing is written, and `ownDesign` is true. Before that, a design the agent changed since it was last opened opens again, as a new revision, under `agent.host.design`'s rules (out of them, a `design` request asks): its shown design (not the plan's page) if its file's modification time is past `lastOpenedAt`; with none shown, the newest of the agent's own design records other than `plan.html` whose file (a regular file, not a symlink) was modified after it was last opened and after the user last dismissed a `design` request for it (dismissals are kept in memory only). Never a page with no record of the agent's, nothing while the agent has a `design` request waiting, and nothing is hidden for it. Every hosted session is taken to be in design mode (the sidecar runs it whenever it can reach strata-core); `canAlwaysAllow` is false; answered with `approvePlan` or `deny`, see `agent.request.answer`), or `design`: the agent wants to show a design and strata asks first ([Design mode](#design-mode)). A design request's `tool` is `mcp__strata__design_open`, its `toolUseId` `strata-design-open` (no tool call waits on it), its `target` the design's path in the worktree, and it is answered with `allow` (open it) or `deny` (dismiss it). The first answer wins: an `allow` while another is opening it, or for a request the agent replaced meanwhile, returns `answered: false` and opens nothing. |
| `toolUseId` | The tool call's id; `agent.messages.full` takes it. |
| `input` | The tool's input as the agent gave it, strings cut to 4096 characters. Text from the agent: show it as plain text. |
| `truncated` | `input` was cut short: the tool runs with more than is shown. A surface must say so, and should offer the input in full (`agent.messages.full`) before Allow, or not offer Allow at all. |
| `summary` | One line: the tool and what it acts on, or a question's first question. |
| `target` | The command (`Bash`), file path (`Read`, `Write`, `Edit`, `MultiEdit`, `NotebookEdit`), URL (`WebFetch`), search (`WebSearch`) or pattern (`Grep`, `Glob`), or `null`. |
| `title`, `description`, `blockedPath`, `decisionReason` | What the SDK says about the request ("Claude wants to read foo.txt", the path outside the allowed directories, why a hook asked), or `null`. |
| `ownDesign` | A plan that is for the design its agent shows: `target` is that design. |
| `closedDesign` | The design a plan was for, closed while the plan waits: `{"design", "path", "rev"}`, its record (which `agent.design.open` takes), file and revision. `ownDesign` is `false` then and `target` the plan's page, and an approval would leave the design out, so show it again first. `null` once the agent shows any design, once the record is forgotten, and after strata-core restarts. |
| `questions` | For a question: the `questions` of its input (each `{"question", "header", "options": [{"label", "description"}], "multiSelect"}`), answered in order. Empty for a permission. |
| `subagent` | A helper agent inside the session asked. |
| `askedAt` | Unix milliseconds. |
| `agentName` | The agent's `title`, as in the `agents` part. |
| `project`, `projectId`, `projectName` | The agent's project, as in the `agents` part. |
| `canAlwaysAllow` | "Always allow" can be offered: a permission, from an agent in a project. |
| `hiddenChars` | Some string in `input` (as the agent sent it, before cleaning) has characters that draw as nothing or out of order: control characters but newline, tab and CRLF, bidi controls, zero-width and other invisible characters, line and paragraph separators. What any surface shows is not all of what runs: offer neither Allow nor Always allow, and say why. |

**`intake`**: `[Intake]`, each project's current intake conversation, by project ([Project intake](#project-intake)). Always present while the daemon runs (`[]` with none open).

```json
{
  "project": 1,
  "agent": "claude-code:0b6e7c1a-5d2f-4e8b-9c3a-7f1e2d4c6b8a",
  "startedAt": 1797641854203,
  "lastActivity": 1797641901112,
  "snapshot": {
    "takenAt": 1797641854100,
    "projectName": "strata",
    "branch": "main",
    "commits": ["Agents: session briefs and seeded titles (#144) (#152)"],
    "sessions": [
      {"agent": "claude-code:8f2c…", "title": "Drawer: group by project", "state": "running", "branch": "drawer",
       "brief": "Group the drawer's entries by project, keeping their order.", "diff": {"files": 3, "insertions": 40, "deletions": 2},
       "lastActivity": 1797641850000}
    ],
    "sessionsTotal": 1,
    "ideas": [],
    "ideasTotal": 0,
    "orphans": [{"agent": "claude-code:1d0f…", "branch": "old-footer", "title": "Lock screen footer", "createdAt": 1797041854203}],
    "orphansTotal": 1
  },
  "proposal": {
    "title": "Lock: show the date in the footer",
    "branch": "lock-footer-date",
    "brief": "Goal: the lock screen's footer shows today's date.\n\nKnown: …\n\nWatch: …\n\nFirst: …",
    "model": null,
    "proposedAt": 1797641900000
  },
  "idea": null,
  "ideas": [
    {"id": 4, "title": "Dark mode for the bar", "brief": "Goal: the bar follows the system's dark mode.",
     "createdAt": 1797541854203, "touchedAt": 1797541854203}
  ],
  "ideasTotal": 1
}
```

| Field | Meaning |
|---|---|
| `agent` | The conversation's agent, in the `agents` part with `intake: true`. |
| `startedAt` | When its session first started (the first prompt), unix milliseconds; `null` until then. |
| `lastActivity` | When it was opened, last prompted or last finished a turn. |
| `prompts` | How many prompts it has been sent since strata-core started (0 after a restart): a client that acts on what the conversation showed at some point can tell whether it has gone on since. |
| `snapshot` | What the orchestrator was given, as data: the tab shows exactly this. Built when the conversation opens and again when its session first starts, except that a session closed or deleted since leaves `sessions` at once (a closed one's kept worktree joins `orphans`); `null` after a restart of strata-core until it is opened or prompted again. `sessions` are the project's hosted agents with a worktree (and those handed off), the 12 most recently active (`sessionsTotal` counts all), each with its state, branch, its brief's first line (at most 120 characters, `null` without a brief), its diff stat (as `agent.diffStat`; `null` when the worktree is gone) and when its state last changed. `ideas` are the project's parked ideas when it was built, the 10 most recently touched (`ideasTotal` counts all), as in `ideas` below. `orphans` are worktrees whose agent was forgotten, the 5 newest. `branch` is the main checkout's (`null` when it is not on one) and `commits` its last 5 subjects. Every string is the agents' or git's text, cleaned as titles are (one line, no control, bidirectional or invisible formatting characters): show it as plain text. |
| `proposal` | The proposal card: the session the orchestrator last proposed (`propose_session`), `null` until it proposes one, and again once it is started or the conversation ends. `title` (at most 60 characters, one line), `branch` (a usable worktree and branch name), `brief` (line breaks kept, at most 16 KiB) `model` (`null`: Claude Code's default) and `mode` (`"plan"` when the orchestrator proposed designing first, else absent: the project's default) are cleaned, but the orchestrator wrote them: show them as plain text. It is kept across restarts. Start sends the card as the user edited it (`project.intake.start`). Closed when the orchestrator proposes a GitHub write. |
| `githubWrite` | The GitHub write the orchestrator proposed (`github_create_issue`, `github_update_issue`, `github_close_duplicate`), waiting for the user's approve or decline; `null` without one. `{"id", "repo": "owner/name", "kind", "hidden": int, "proposedAt", ...}`, `hidden` how many characters that cannot be seen were taken out of the title and body shown (say so on the card), and by `kind`: `create` with `title`, `body` and `labels`; `update` with `issue` (the issue as GitHub had it: `number`, `title`, `state`, `open`, `pull`, `url`, `body`, `labels`) and `title`, `body` and `labels`, each the new value or `null` for unchanged; `close_duplicate` with `target` and `original` (each `number`, `title`, `state`, `open`, `pull`, `url`) and `comment`, the text it posts. The orchestrator wrote some of it and GitHub the rest: show it as plain text. Not kept across restarts of strata-core, nor past the conversation's end. |
| `githubReceipt` | How the last GitHub write the user approved ended, until their next prompt: `{"ok", "text", "url": string | null, "number": int | null, "created": bool, "repo": string}`. `ok` is false when only part was written. `created` is true when `number` is an issue the write filed (not one edited or closed), which the card offers to start a session for (`project.issue.card` with `repo`, then `project.issue.start`); `repo` is the `owner/name` written to. Not kept across restarts. |
| `message` | The message the orchestrator wants to send to one of the project's running sessions (its `SendMessage`, #375), waiting for the user's Send or Decline; `null` without one. `{"id", "to": Target, "text", "hidden": int, "targets": [Target], "mark", "proposedAt"}`: `to` the session the orchestrator named, `text` its message, `hidden` how many characters that cannot be seen were taken out of it (say so on the card), `targets` every session it could go to instead (the project's open ones, hosted with their session running or in a terminal that has not ended, by title), and `mark` the attribution strata puts after the text. A `Target` is `{"agent", "title", "branch", "name", "terminal"}`: `name` is the session's Claude Code name, what `SendMessage` takes. The orchestrator wrote `text` and agents the titles: show them as plain text. Not kept across restarts of strata-core, nor past the conversation's end or the orchestrator's turn. |
| `messageReceipt` | How the last message the user answered ended, until their next prompt: `{"status", "text", "agent": string | null}`. `status` is `sending` (Send pressed, Claude Code has not said yet), `sent`, `failed` (Claude Code's reason in `text`), `declined`, or `dropped` (the card went unanswered: the orchestrator's turn ended). `agent` is the recipient, for a sent one. |
| `remote` | The project's intake is on the phone (`project.intake.remote`): its own channel in the bridge's `strata intake` category. |
| `idea` | The parked idea this conversation was resumed from (`project.idea.resume`), `null` for a new one. |
| `ideas` | The project's parked ideas, the 50 most recently touched first (`ideasTotal` counts all), this conversation's own left out; kept up to date as ideas are parked, resumed, started and dropped (unlike the snapshot's). Each has its `id` (for `project.idea.resume` and `project.idea.drop`), `title`, `brief` (its first line, at most 120 characters; `null` if blank), `createdAt` and `touchedAt`. Agents wrote them: show them as plain text. |

**`reviewNotes`**: each hosted agent's unsent review notes, oldest first, by agent id ([Review notes](#review-notes)); an agent without any has no entry. Always present while the daemon runs (`{}` with none). Paths, lines and notes are plain text.

**`designs`**: each hosted agent's shown design, by agent id ([Design mode](#design-mode)). Always present while the daemon runs (`{}` with none open). Its `approved` is `true` once the user approved it (`approvePlan` on the agent's `ExitPlanMode` request), until it is opened again.

```json
{
  "claude-code:8f2c61b0-3e9a-4c1d-9a57-2b6f0e4d1c3a": {
    "design": 12,
    "designTitle": "Settings",
    "agent": "claude-code:8f2c61b0-3e9a-4c1d-9a57-2b6f0e4d1c3a",
    "title": "Settings page",
    "project": 1,
    "worktree": "/home/me/src/strata-wt/settings",
    "file": "/home/me/src/strata-wt/settings/.strata/design/settings.html",
    "path": ".strata/design/settings.html",
    "rev": 3,
    "revSummary": "tightened spacing",
    "revisions": [{"rev": 3, "summary": "tightened spacing", "openedAt": 1797641899120}, {"rev": 2, "summary": "", "openedAt": 1797641870000}, {"rev": 1, "summary": "first draft", "openedAt": 1797641854203}],
    "openedAt": 1797641854203,
    "lastOpenedAt": 1797641899120,
    "remote": false,
    "planRequest": null,
    "notes": [{"id": 12, "kind": "element", "note": "Should be secondary", "selector": "#notif button", "tag": "button", "excerpt": "Save changes", "box": [612, 402, 118, 32], "createdAt": 1797641900000, "sentAt": null}]
  }
}
```

| Field | Meaning |
|---|---|
| `design`, `designTitle` | The design's record and its title ([Design mode](#design-mode)): page content, plain text. |
| `title`, `project` | The agent's `title` and `projectId`, as in the `agents` part. The viewer opens the design's window on that project. |
| `worktree`, `file` | The agent's worktree, and the design's file in it, absolute. |
| `path` | The file, relative to the worktree. Checked when it was opened; the file may change (or be replaced) since, so the viewer loads `file` as untrusted content. |
| `rev` | The number the page's revision marker gives; without one, 1 when it was first opened, plus one for each time it was opened again (the agent revised it, or it was shown again). |
| `revSummary` | The current revision's summary, from its marker; `""` for none. Page content, plain text. |
| `revisions` | The revisions it was opened at, newest first (at most 20): `{"rev", "summary", "openedAt"}`. |
| `openedAt`, `lastOpenedAt` | When it was first and last opened, unix milliseconds. |
| `remote` | Remote resources are allowed (`design.remote.allow`); `false` by default. |
| `planRequest` | For a plan's page (`plan.html`): the request it was written from. `null` for any other design, and after strata-core restarts. The page is one file for every plan, so compare this with the request before taking it for that plan's. |
| `notes` | Its unsent notes, oldest first (at most 50). Text from the page: show it as plain text. |

The design viewer is started by strata-core, through `terminal.launcher` as `app.launch` starts apps (the daemon config's `design.viewer`; never when it is unset), whenever a design is open and no viewer is attached. One that was started, or that may still run from before a restart of strata-core, gets 10 seconds to attach before another is started. A viewer window maps with the title `strata-design:<agent id>`; strata-core moves it, once, to the agent's project's workspace (or with the project's hidden windows, when it is closed) without focusing it, so the user may move it elsewhere afterwards. The viewer (`shell/design/`) attaches on every connection, shows a window per entry and quits once `designs` is empty; closing a window calls `agent.design.close`. On macOS, Strata.app shows the windows itself: `design.viewer` is unset, nothing attaches, and the app moves each window with [`window.toProject`](#windowtoproject).

**`portals`**: strata's portal backend.

```json
{"server": "owned"}
```

`server` is `"starting"`, `"owned"` (strata-core serves `org.freedesktop.impl.portal.desktop.strata`), `"taken"` (another process has the name; strata-core runs without the backend until it is restarted) or `"unavailable"` (no session bus).

**`appShortcuts`**: the keys apps were allowed through the GlobalShortcuts portal ([Portals](#portals)), oldest first; only with Hyprland's Lua config.

```json
[{"name": 1, "appId": "signal", "id": "ptt", "description": "Push to talk", "key": "CTRL + SHIFT + M", "display": "Ctrl+Shift+M", "state": "bound", "stored": true, "live": true}]
```

`name` identifies it to `shortcuts.*`. `key` and `display` are `null` for one allowed with no key. `state` is `bound`, `nokey`, `taken` (another bind has the key now, `takenBy` says which; it is not bound) `failed` (Hyprland refused, or is not there) or `unregistered` (bound, but strata-core is not registered with Hyprland's global shortcuts protocol, so a press reaches no app). `stored` is false for an app with no id (`appId` `""`): its shortcuts go with its session. `live`: a session of the app has bound it, so a press reaches the app.

**`background`**: the apps the portal frontend lists as running in the background, with no window ([Portals](#portals)); Flatpaks only. Empty while the frontend is not on the bus.

```json
{"apps": [{"appId": "org.gnome.Fractal", "instance": "3792481925", "message": "Syncing 3 rooms", "stopping": false}]}
```

`instance` is the Flatpak instance's id, for `background.stop`. `message` is what the app set with the portal's `SetStatus`, plain text, or `""`. `stopping`: `background.stop` was called and its 5 seconds have not run out.

**`tiles`**: external tiles ([External tiles](#external-tiles)). `server` is `owned` while strata-core owns `art.calebstew.Strata.Tiles`, `taken` when another process does, `unavailable` without a session bus, `starting` before it asks.

```json
{"server": "owned",
 "tiles": [{"key": "org.syncthing.Syncthing/sync", "app": "org.syncthing.Syncthing", "id": "sync",
            "kind": "toggle", "label": "Sync", "value": "Up to date", "detail": "3 folders", "glyph": "check",
            "glyphPath": "", "icon": "", "on": true, "enabled": true, "level": -1, "step": 0.05,
            "items": [{"id": "docs", "label": "Documents", "meta": "synced", "current": true, "glyph": ""}],
            "itemsTitle": "", "nix": false, "gone": false, "waiting": false}]}
```

`tiles` are the approved ones, by key (a tile waiting for an answer is asked about on the Access card, a `portalDialogs` dialog of kind `access`). `kind` is `toggle`, `menu`, `button`, `text` or `slider`. Text is plain and cut to its limits; `glyph` is a name strata may not know (the shell then tries `glyphPath`, SVG path data, then `icon`, a theme name). `level` is below 0 for none. `nix`: answered by being named in Nix (only approved tiles are in `tiles`). `gone`: its app's connection closed less than 10 s ago (it is then dropped). `waiting`: a toggle the user clicked whose app has not yet sent `on`. Published at most every 100 ms.

**`badges`**: app badges ([App badges](#app-badges)). `server` is `owned` while strata-core owns `com.canonical.Unity`, `taken` when another process does (broadcasts are still read), `unavailable` without a session bus, `starting` before it asks.

```json
{"server": "owned",
 "badges": [{"app": "org.telegram.desktop", "name": "Telegram", "count": 3, "progress": null,
             "urgent": true, "urgentApproval": "approved", "pulse": true,
             "since": 1767000000000, "urgentSince": 1767000060000}]}
```

`badges` are those shown (a count above 0 with `count-visible`, a progress with `progress-visible`, or `urgent`): those that `pulse` first, the oldest urgent first, then by `since`, when each began to show (ms). `app` is the verified app id and `name` its desktop entry's `Name`, else the id. `count` (1 to 9999) and `progress` (0 to 1) are `null` when hidden. `urgentApproval` is `approved`, `pending` or `denied` once the app has sent `urgent`, else `null`. `pulse`: urgent and approved. Published at most every 100 ms.

**`commands`**: palette commands apps registered ([External commands](#external-commands)). `server` is as for `tiles`, for `art.calebstew.Strata.Commands`.

```json
{"server": "owned",
 "commands": [{"key": "org.example.Backup/run", "app": "org.example.Backup", "appName": "Backup", "id": "run",
               "label": "Back up now", "keywords": "copy", "hint": "", "glyph": "check", "glyphPath": "",
               "icon": "", "enabled": true, "opens": false, "nix": false}],
 "views": [{"id": "v0123456789abcdef", "app": "org.example.Updates", "appName": "Updates", "title": "Roll back to…",
            "placeholder": "Generation", "empty": "No generations", "busy": false, "filter": "strata", "pending": false, "late": false, "gone": false,
            "items": [{"id": "gen-42", "label": "Generation 42", "meta": "3 days ago", "tag": "boot", "keywords": "",
                       "section": "This week", "glyph": "", "glyphPath": "", "icon": "", "current": true,
                       "enabled": true, "opens": false, "confirm": true,
                       "actions": [{"id": "delete", "label": "Delete"}]}]}],
 "waiting": null}
```

`commands` are those of approved apps only, by app id and then in the order the app sent them; a pending or denied app's never show. `appName` is the app's desktop entry `Name`, else its app id. `keywords` are searched, not shown. `glyph` is a name strata may not know, and is never `power`. `opens`: the command opens a view. `nix`: approved in Nix (#524). `views` is the stack of open app views (#526), bottom first, at most 4; the last is the one shown. `filter` is `strata` or `app`. `pending`: an app-filtered view's answer to what was typed has not come yet; `late`: it has not come for 3 seconds. Both are `false` when strata filters. `gone`: the view's app left, so it takes no input. Items are as the app sent them, cleaned (see [External commands](external-commands.md#views)); `actions` are an item's actions (#529), `[{"id", "label"}]`, at most 3, `[]` for none. `waiting` is `null`, or `{"app", "appName", "label"}` for the pick whose token is out, for at most 3 seconds. Published at most every 100 ms.

**`sendto`**: apps' share targets (#574, [External share targets](external-share.md)). `server` is as for `tiles`, for `art.calebstew.Strata.Share`.

```json
{"server": "owned",
 "targets": [{"key": "org.example.Chat/note", "app": "org.example.Chat", "appName": "Chat", "id": "note",
              "label": "Note to self", "accepts": ["image/*"], "multiple": false, "opens": false,
              "hint": "", "glyph": "", "glyphPath": "", "icon": "", "enabled": true}]}
```

`targets` are those of approved apps only, by app id and then in the order the app sent them. `appName` is the app's desktop entry `Name`, else its app id. `accepts` are lower-case `type/subtype` or `type/*`. `opens`: the app shows a view of its own for the pick. Published at most every 100 ms.

**`tray`**: the system tray's items ([Tray](#tray)), in the order they registered. `server` is `owned` while strata-core owns `org.kde.StatusNotifierWatcher`, `taken` when another tray does (strata then has none), `unavailable` without a session bus, `starting` before it asks.

```json
{"server": "owned", "items": [{"id": ":1.42/StatusNotifierItem", "appId": "com.discordapp.Discord", "itemId": "discord", "title": "Discord", "tooltip": "Discord · 2 mentions", "status": "needsAttention", "icon": "data:image/png;base64,…", "iconFallback": "", "hasMenu": true, "itemIsMenu": false, "menuRevision": 0}]}
```

`id` is the bus name it registered with and its object path. `appId` is the app strata-core found for it from its connection's process: the Flatpak's id (as in the `background` part), else the app id in the systemd scope strata launched it in, else `""`. `itemId` is the item's own `Id` and `title` its `Title` (else the tooltip's title, else `itemId`); `tooltip` the tooltip's title and text, markup removed. These are the app's, plain text, at most 200 characters. `status` is `passive` (the app says it need not be shown), `active` or `needsAttention`. `icon` is what to show: a `file://` URL, `theme:<name>` for the icon theme, a PNG `data:` URL from the item's pixels, or `""`; while it needs attention, its attention icon when it has one. `iconFallback` is its pixels when `icon` is a theme name the theme may lack, else `""`. `hasMenu`: it has a dbusmenu, for `tray.menu`; `itemIsMenu`: a click should show it rather than activate. `menuRevision` counts the menu's changes while it is open (see `tray.menu`). An item is listed once its properties have been read, and goes when its app leaves the bus.

**`polkit`**: the polkit authentication agent and its requests, oldest first ([Polkit](#polkit)).

```json
{"agent": "registered", "other": null, "requests": [{"id": 1, "actionId": "org.freedesktop.policykit.exec", "message": "Authentication is needed to run `/bin/bash' as the super user", "iconName": "", "program": "pkexec", "pid": 48213, "commandLine": "/bin/bash -c true", "details": [], "unit": null, "identities": [{"uid": 1000, "name": "caleb", "realName": "Caleb Stewart"}, {"uid": 0, "name": "root", "realName": ""}], "uid": 1000, "prompt": {"text": "Password: ", "echo": false}, "checking": false, "info": "", "error": "", "failures": 0, "maxFailures": 3, "since": 1798071178061}]}
```

`agent` is `off` (the config's `polkit.enable` is off), `starting`, `registered`, `taken` (another agent is registered for the session; `other` names it when strata-core recognised its process, else `null`) or `unavailable` (no system bus, no polkitd, or registering failed). A request's `iconName` and `actionId` are polkitd's, and so is `message`, except that a `commandLine` appearing in it verbatim, standing alone (not inside a longer word or path), is replaced by "the command below" (a caller may name the command in the message for agents that show only the message; the card shows it in its box, which collapses while the screen is shared). `program` and `pid` are who asks: for pkexec (a `program` detail is set) pkexec itself, otherwise the subject polkitd names (an app, or the client of a root helper that sends a `command_line` of its own); `program` is `""` when the process is gone. `details` are polkitd's other details, `[key, value]` sorted by key, without `polkit.*`, pkexec's `program`, `command_line` and `user*`, and, when `unit` is set, `unit` and `verb`. `unit` is `{"name": string, "verb": string, "description": string, "transient": bool}` for a systemd unit job (`org.freedesktop.systemd1.manage-units` with a `unit` detail), else `null`. `description` is systemd's, filled in when strata-core has asked systemd (at most 500 ms after the request appears); it is `""` until then, for a unit systemd doesn't have or that has no description, and for a transient unit. `transient` marks a new transient unit (`StartTransientUnit`, as run0 and systemd-run call it), which doesn't exist until the request is approved. `identities` are the users polkitd will take, the current user first; `uid` is the one being authenticated. `prompt` is PAM's (`echo` false for a hidden answer), `null` while there is none: before the helper asks, between attempts, while the request is not on screen, or while a fingerprint reader waits. `checking` is true from a response until the helper's next line. `info` and `error` are PAM's last info and error messages (`""` for none); a response clears both. `failures` counts failed attempts; at `maxFailures` the request fails. All text is plain.

**`secrets`**: NetworkManager's secret agent and its requests ([Network secrets](#network-secrets)).

```json
{"agent": "registered", "requests": [{"id": 2, "kind": "wifi", "connection": "Café Lumen", "uuid": "8f0c…", "ssid": "Café Lumen", "setting": "802-11-wireless-security", "fields": [{"key": "psk", "label": "Password", "secret": true}], "message": "", "retry": false, "since": 1798071178061}]}
```

`agent` is `off` (the config's `secrets.enable` is off), `starting`, `registered` or `unavailable` (no system bus, no NetworkManager, or registering failed). A request's `kind` is `wifi`, `8021x`, `vpn` or `other`; `connection` and `uuid` are the connection's, `ssid` the Wi-Fi network's name (`""` for another kind), `setting` the setting NetworkManager asks about. `fields` are what to ask for, in order: the secret's key in the setting, a label, and whether to hide what is typed (a VPN's user name is not hidden). `message` is the VPN plugin's or NetworkManager's words about it, or `""`. `retry` is true when NetworkManager asks again because the last answer was wrong. All text is plain; no value is ever in the part.

**`wifi`**: joining a Wi-Fi network that is not saved (`wifi.join`).

```json
{"joining": "Café Lumen", "errors": {"NETGEAR-71": "no password given"}, "attempt": 4}
```

`joining` is the network being joined, or `""`. `attempt` counts the joins started since strata-core started. `errors` is why the last join of each network failed, by name, until it is tried again.

**`bluetooth`**: the BlueZ pairing agent, the pairing in progress and what BlueZ asks for it ([Bluetooth pairing](#bluetooth-pairing)).

```json
{"agent": "registered", "pairing": {"address": "AA:BB:CC:DD:EE:01", "name": "Pixel 8", "icon": "phone", "since": 1798071178000}, "request": {"id": 3, "kind": "confirm", "address": "AA:BB:CC:DD:EE:01", "name": "Pixel 8", "icon": "phone", "code": "048213", "entered": null, "since": 1798071179000}}
```

`agent` is `off` (the config's `bluetooth.enable` is off), `starting`, `registered` (BlueZ's default agent) or `unavailable` (no system bus, no bluetoothd, or registering failed). `pairing` is the `bluetooth.pair` in progress, else `null`: the device's address, its alias (`""` with none) and BlueZ's icon name. `request` is what BlueZ asks for that pairing, else `null`. `kind` is `confirm` (does `code` match the device's?), `authorize` (pair with no code?), `pin` or `passkey` (typed here, with `bluetooth.respond`), `displayPasskey` (type `code` on the device; `entered` counts the keys typed so far) or `displayPin` (type the PIN `code` on the device). A passkey's `code` is six digits. A display lasts until the pairing ends; the others until answered, cancelled, or BlueZ calls them off. All text is plain.

**`drives`**: the removable drives, by label, and the passphrases asked for them ([Removable drives](#removable-drives)). There only with the config's `drives.enable`.

```json
{"status": "ready", "drives": [{"id": "/org/freedesktop/UDisks2/drives/Samsung_PSSD_T7_S6WB", "label": "Samsung PSSD T7", "size": 1000204886016, "sizeText": "1 TB", "contents": "exFAT · “T7”", "encrypted": false, "locked": false, "mountable": false, "mounted": true, "mounts": ["/run/media/alex/T7"], "free": 412000000000, "freeText": "412 GB", "canEject": true, "busy": ""}], "requests": [{"id": "drive:1", "kind": "drive", "drive": "/org/freedesktop/UDisks2/drives/Kingston_DataTraveler", "subject": "Kingston DataTraveler", "fields": [{"key": "passphrase", "label": "Passphrase", "secret": true}], "message": "Passphrase for Kingston DataTraveler", "retry": false}]}
```

`status` is `starting`, `ready` or `unavailable` (no system bus, or udisks does not answer). A drive is one udisks says is removable (`Removable` or `MediaRemovable`), or on USB, with a filesystem or a LUKS container on it that udisks does not mark `HintIgnore` or `HintSystem`. `id` is its udisks object path. `label` is its vendor and model, else a filesystem's label. `contents` says what is on it ("Encrypted" for a locked container). `locked`: a container on it is locked. `mountable`: a filesystem on it is not mounted. `free` is the free space on the first mount point, in bytes, `null` when not mounted. `canEject`: Eject has something to do. `busy` is `mounting`, `unlocking`, `ejecting` or `""`. A request is shaped as the [`secrets` part](#parts)'s, with `kind` `drive`, `drive` the drive's id and `subject` its label. `retry` is true after a wrong passphrase. No passphrase is ever in the part.

**`portalDialogs`**: dialogs the portal backend waits on, oldest first ([Portals](#portals)).

```json
[{"id": 3, "kind": "access", "appId": "org.mozilla.firefox", "parent": "wayland:Y2FmZQ", "monitor": "eDP-1", "since": 1797641899120, "body": {"title": "Allow Firefox to Use the Camera?", "subtitle": "Firefox wants to access camera devices.", "body": "", "grantLabel": "Allow", "denyLabel": "Don't Allow", "icon": "camera-web-symbolic", "modal": true, "choices": [], "advisory": false}}]
```

`body` is the kind's ([Portals](#portals)).

| Field | Meaning |
|---|---|
| `kind` | Which dialog, named by the interface that asks it; `body` is per kind: `access`, `shortcuts`, `background`, `permissions` or `hyprland`. |
| `appId` | The asking app's id as the portal frontend gives it; empty for a host app it cannot identify. From the app: show it as plain text. |
| `parent` | The frontend's `parent_window` (`wayland:<handle>`, or empty). Informational: a layer surface cannot be transient for it. |
| `monitor` | The monitor to centre the dialog on: the one showing the app's most recently focused window, else the focused one; `null` when Hyprland cannot say (use the focused screen). |
| `since` | When it was asked, unix milliseconds. |

### Events

One-off messages to every subscribed connection, whatever its part filter, as JSON-RPC notifications named after the event. They are not stored: a client that subscribes later never sees earlier ones. A subscriber that falls too far behind loses the oldest and gets a `state.snapshot` instead; the parts reflect what events announce (the toasts up are in the `notifications` part), so it can rebuild.

- **`notifications.toast`** `{"id", "app", "summary", "body", "bodyMarkup", "image", "appIcon", "time", "urgency", "source", "project", "projectName", "desktopEntry", "actions": [{"key", "label"}], "reply": {"placeholder", "label"} | null, "request": bool, "transient": bool, "timeoutMs": int | null}`: show a toast (or update the one with this id in place). `body`, `bodyMarkup`, `image` and `appIcon` are as in the history entries, except that `image` may also be a `data:image/png;base64,` URL (from `image-data`); `time` is unix milliseconds. `timeoutMs` is informational (`null`: sticky); the daemon sends `notifications.closed` when it expires. `reply` is set when the sender offers an inline reply. `request` is true for a hosted agent's permission request or question (never from D-Bus): the UI shows its buttons without the pointer on the toast and draws `body` as plain text in a block of its own, never as `bodyMarkup`. History entries carry `request` too, so a toast rebuilt from one keeps it. `transient` is true for a notification the history will never hold (the `transient` hint): the notification centre shows those itself while it hides the toasts.
- **`notifications.closed`** `{"id"}`: remove the toast (expired, dismissed, invoked, withdrawn by its sender, or the screen locked).
- **`screenshot.pick`** `{"shot": int, "project": int | null, "image": string | null, "recording": bool, "mimes": [string]}`: a screenshot's (or a recording's) Send to… was chosen. `shot` is its notification's id, to answer with `screenshot.send`, `screenshot.share` or `screenshot.cancel`; `mimes` the capture's types (`image/png`, `video/mp4`), for the share targets that take it; `project` the project focused now, else the one focused when it was taken; `image` the file's `file://` URL, for a thumbnail (`null` for a recording). Only the shell acts on it: the palette opens as the agent picker.
- **`sendto.opened`** `{"app": string, "appName": string, "label": string}`: an app's share target that `opens` (#574) was picked, from the palette or a toast's `share-last`. Sent before the app is offered the share, so the shell knows the views there were before the app's. The app shows its own view through Commands1; only the shell acts on it: the palette opens, waiting for that app's view, as after a command that opens one.
- **`sendto.failed`** `{"app": string, "message": string}`: the share after a `sendto.opened` was refused before the app heard of it (the target went, or the app is busy). The palette stops waiting for that app's view and says why; the notification comes back too.
- **`share.pick`** `{"id": int, "recording": bool, "allowToken": bool, "keys": bool | null, "requester": {"class": string} | null, "screens": [{"name", "x", "y", "width", "height"}], "projects": [{"workspace": int, "name": string, "project": int}], "windows": [{"handle": int, "class": string, "title": string, "address": string | null, "project": int | null, "requester": bool}]}`: an app asks to share the screen (see [Sharing the screen](#sharing-the-screen)). `requester` is the focused window's class when the share was asked for, a best guess at the app asking (`null` when nothing, or one of strata's own windows, is focused), and `windows[].requester` marks that window. `projects` are the workspaces xdph can share that are a project's, Home excepted (it spans every numbered workspace, and sharing one would not follow it); none when Hyprland offers no ext-workspace. `windows` come most recently focused first; `address` is Hyprland's, `null` when xdph could not map the window. `recording`: the pick is a [screen recording](#screen-recordings)'s, so the palette asks what to record and offers no "don't ask again". `keys`: where the Keys chip starts (`recordings.showKeys` for a recording's pick, `share.showKeys` for an app's); `null` offers no chip (the daemon config's `share.offerKeys` is off: the module sets it only with strata's binds in the Lua config). Window titles and classes come from the apps: show them as plain text. Only the shell acts on it: the palette opens as the share picker and answers `share.shown`, then `share.choose` or `share.cancel`.
- **`shortcuts.configure`** `{"appId": string}`: an app asked to configure its global shortcuts (`ConfigureShortcuts`). The shell's palette opens on that app's shortcuts.
- **`permissions.changed`** `{"table": string, "id": string}`: the permission store changed an id in a table strata lists (an app was asked, or an answer was changed or revoked). A list from `permissions.list` is out of date; the palette asks again while its Permissions mode is up.
- **`shortcuts.captureEnded`** `{}`: strata-core left the capture submap on its own (`shortcuts.capture` with no key in time). The shell stops waiting for a key.
- **`share.closed`** `{"id": int}`: pick `id` is over (answered, or the caller went away). A palette still showing it closes, without cancelling.
- **`agent.window.open`** `{"project": int, "agent": string | null, "attachments"?: [attachment]}`: open that project's agent window, on the agent's session if `agent` is set (see [`agent.window.open`](#agentwindowopen)), with `attachments` (a screenshot sent to the agent) in its reply box. Only the shell acts on it.

## QML

The shell already has a client: `shell/StrataState.qml`, a singleton exposing `parts` (every state part), `call(method, params, callback)` and an `event(method, params)` signal for notifications outside the state stream, and a `resynced` signal when `parts` was replaced wholesale (subscribing, or a `state.snapshot` after the client lagged; events may have been lost). Use it instead of opening another socket. The raw pattern it is built on:

```qml
import Quickshell
import Quickshell.Io
import QtQuick

Socket {
    id: core
    property var state: ({})

    path: Quickshell.env("XDG_RUNTIME_DIR") + "/strata/core.sock"
    // Connect after construction: a socket that connects while its
    // properties are still being set emits connectionStateChanged before
    // the handler below is attached, and the subscription is never sent.
    Component.onCompleted: connected = true

    onConnectionStateChanged: {
        if (connected) {
            write('{"jsonrpc":"2.0","id":1,"method":"state.subscribe"}\n');
            flush();
        }
        // On disconnect, Quickshell does not reconnect by itself: retry
        // with a Timer that sets connected = true.
    }

    parser: SplitParser {
        onRead: line => {
            const msg = JSON.parse(line);
            if (msg.id === 1 && msg.result)
                core.state = msg.result.state;
            else if (msg.method === "state.update")
                core.state = Object.assign({}, core.state, { [msg.params.part]: msg.params.value });
            else if (msg.method === "state.snapshot")
                core.state = msg.params.state;
        }
    }
}
```

Calls (open a project from a click) go over the same socket with another `id`, or over a second `Socket` to keep the stream connection simple.

## Adding to the protocol (for strata-core features)

- **Methods:** give the feature a `register(&mut rpc::Registry, ...)` function and call it from `main.rs`. `Registry::register` takes a closure from a `Deserialize` params struct to a `Serialize` result; absent params deserialize from `{}`. Use `#[serde(deny_unknown_fields)]` on params, and `RpcError` (with a code from the table above) for failures. A method that needs to call its client back registers with `Registry::register_peer` and keeps the connection's `Peer` (as `agent.host.attach` does).
- **State:** pick a new part name, publish it with `StateHub::set(part, value)` whenever it changes (unchanged values are not re-sent), and document its shape under [Parts](#parts).
- **Events:** for moments rather than state (a toast), `StateHub::emit(method, params)` sends a notification to every subscriber. Document it under [Events](#events), and keep anything a late subscriber needs in a part as well.
- **Tables:** add `crates/strata-base/src/store/migrations/NNNN_<name>.sql` with the next free number and one line in `store::MIGRATIONS`. Never edit a migration that has shipped.
- Document every new method and part here in the same change.

## On macOS

`strata-core-macos` has these methods, with the params and results described above. Any other method answers -32601.

- `core.ping`, `state.get`, `state.subscribe`
- `project.open`, `project.close`, `project.previous`, `project.list`, `project.rename`, `project.forget`, `project.defaultMode`, `project.defaultModel`
- `window.list`, `window.focus`, `window.toPrevious`
- `window.toProject`, `space.toggle`, `terminal.open` and `wm.changed`, which only macOS has
- `palette.rank`, `palette.record`, `palette.frecency`
- `timer.start`, `timer.cancel`, `timer.answer`
- `awake.set`, `awake.get`
- every `agent.*`, `project.intake.*`, `project.idea.*`, `project.issue.*`, `design.*` and `review.note.*` method in this document
- `project.issues`, `project.pulls`, `projects.githubCounts`

What differs:

- `project.open` takes only `path` or `project`, `terminal`, and with `project` also `monitor`: the name of the monitor to show it on instead of the focused one (-32001 if there is none). A project another monitor shows is still focused there. Its result has no `hidden`.
- `project.close` leaves the project's windows on its workspace, which nothing then shows. `terminals` is always 0, since terminals are not restored.
- A window's `address` is AeroSpace's window id, and its `class` is the app's bundle identifier.
- Home's `open` is true while it has windows.

### `window.toProject`

Params: `{"address": "123", "project": <key>}`. Moves the window to the project's workspace, without following it or giving it the focus. A closed project stays closed: the window shows once it is opened. Returns `{"moved": bool}`, `false` when it is there already; `-32001` for an unknown window or project. Strata.app puts a design's window beside its session with it.

### `space.toggle`

Params: `{"name": "comms"}`. Shows the workspace `special:<name>` on the focused monitor, or focuses it where another monitor shows it, and opens those of its apps that have no window (the daemon config's `spaces`). An app with windows only on other workspaces gets them moved here. Apps open in the background; the first window in an empty space gets the focus, if the space still has it by then (within 20 s). When the space has the focus already, goes back to the project shown before it, else to Home. Returns `{"shown": bool}`, whether the space shows now; `-32001` for a space not configured. The spaces' keys run it.

`project.previous` from a space goes back the same way.

### `terminal.open`

No params. Opens a terminal in the directory of the project on the focused workspace, else in Home's. Returns `null`. `Mod+Enter` runs it, as `strata call terminal.open`.

### `wm.changed`

No params. Reads AeroSpace again and publishes the result. Returns `null`. AeroSpace's callbacks run it, as `strata call wm.changed`; changes it is not called for are seen within 5 seconds.

### The `aerospace` part

macOS has no `hyprland` part. It has this one:

```json
{
  "connected": true,
  "error": null,
  "activeWorkspace": "strata",
  "activeProject": 2,
  "monitors": [{"id": 1, "name": "DELL U2723QE", "workspace": "strata", "focused": true, "project": 2}]
}
```

A monitor's `project` is the one whose workspace it shows (Home for a numbered one), or `null`. Each status line lights its own monitor's.

While `connected` is false, `error` says why, and the rest is what was last read.
