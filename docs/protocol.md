# strata-core protocol

How clients (the `strata` CLI, the Quickshell UI, agent hooks) talk to `strata-core`. The Rust types are in [`crates/strata-ipc`](../crates/strata-ipc/src/lib.rs); this document is the reference for everything else.

Protocol version: **1** (`core.ping` reports it). Adding methods, state parts or fields does not change the version; removing or changing the meaning of one does.

## Transport

- **Socket:** a unix stream socket at `$XDG_RUNTIME_DIR/strata/core.sock`. The `strata/` directory is mode `0700` and the socket `0600`, so only the owning user can connect. `$STRATA_SOCKET` overrides the path, for both the daemon and the CLI (tests, or a second daemon beside the real one).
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
{"jsonrpc": "2.0", "id": 1, "result": {"project": {"id": 1, "name": "strata"}, "shown": 0, "launched": 1}}
{"jsonrpc": "2.0", "id": 1, "error": {"code": -32001, "message": "no project foo"}}
```

Notification (daemon → client, only on a subscribed connection): `{"jsonrpc": "2.0", "method": "state.update", "params": {...}}`. No `id`.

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
| -32002 | Hyprland is unavailable: not running, or its socket did not answer. |
| -32003 | Hyprland refused a dispatcher. |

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

Shows the project's hidden windows, switches to its workspace, and starts every saved terminal that has no window (after a reboot, all of them). A project with no terminals and no windows gets one terminal at its root.

Returns `{"project": Project, "shown": int, "launched": int}`: windows brought back and terminals started.

### `project.close`

Params: `{"project"?: <key>}`, defaulting to the project on the focused workspace. Hides every window on the project's workspace (nothing is closed or killed) and, if that workspace was focused, switches to the most recently opened project still open. Returns the `Project`.

Errors with -32001 when no key is given and the focused workspace is not a project's.

### `project.list`

No params. Returns `[Project]`, most recently opened first.

### `window.list`

No params. Returns every mapped Hyprland window:

```json
{"address": "0x5c2e12c94360", "class": "Alacritty", "title": "~/src/strata", "workspace": "strata", "pid": 33558, "project": 1}
```

`project` is the id of the project whose workspace (visible or hidden) holds the window, or `null`.

### `window.focus`

Params: `{"address": "0x..."}`. Focuses the window. If it belongs to a closed project, the project is opened first. Returns `null`.

### `palette.rank`

Params: `{"query": "gc", "items": [Item], "limit": 50}`; `query` and `limit` are optional (default 50, at most 200). An `Item` is `{"kind": "app", "key": "org.mozilla.firefox", "label": "Firefox", "extra": "Web Browser"}`; `extra` is optional secondary text that may match too, at half weight.

The palette sends every entry it can show and gets back the matches, best first: `[{"index": 3, "score": 107.7, "positions": [0, 1]}]`. `index` points into `items`, `positions` are the matched character positions in `label` (for highlighting; empty for a match in `extra`). Entries that do not match are left out; an empty query matches everything. The score is a subsequence match (word starts and runs score higher) plus a frecency boost that is bounded, so a favourite beats a comparable match but never a clearly better one.

### `palette.record`

Params: `{"kind": "app", "key": "org.mozilla.firefox"}`. Notes that the user picked the entry; returns `null`. Frecency is an exponentially decayed use count (half-life two weeks), kept in sqlite per (`kind`, `key`).

### `palette.frecency`

No params. Returns the stored scores, highest first, decayed to now: `[{"kind", "key", "score"}]`.

### `app.launch`

Params: `{"exec": "firefox --new-window %u", "name": "org.mozilla.firefox", "cwd": "/abs/dir", "terminal": false}`; give `exec` or `argv`, not both. `exec` is a desktop entry's raw `Exec` value (Quickshell's `execString`); the daemon parses it once, per the Desktop Entry spec: whitespace splits arguments, double quotes group them (with `\"`, `` \` ``, `\$` and `\\` escapes inside), `%%` is a literal percent, and field codes (`%f`, `%u`, ...) expand to nothing. `argv` is an already split command taken literally, with no field codes or quoting interpreted. Starts the program, with no shell involved, through the configured launcher (`terminal.launcher` in the daemon config: `systemd-run --user --scope` by default) so it lives in its own scope rather than strata-core's or the shell's cgroup. With a `systemd-run` launcher the scope is named `app-strata-<name>-<random>`. `terminal: true` runs it inside `terminal.command` with `-e`. `cwd` must be an absolute directory, else the home directory is used. Returns `{"pid": n}`; `-32602` for an empty command, an unterminated quote in `exec`, or both or neither of `exec` and `argv`.

### `agent.event`

Params: `{"adapter": "claude-code", "payload": {...}, "pid"?: int}`. What an agent CLI's hook sends (through `strata agent hook`): `payload` is the CLI's raw event, `pid` the agent's process if the hook could find it. Returns `{"agent": "claude-code:<session>", "state": "running"}`; `agent` is `null` for an event that means nothing to strata, `state` is `null` once the session has ended. Errors with -32602 for an unknown adapter, a payload the adapter cannot read, a session id over 256 bytes or a `cwd` over 4096, or a new session when 256 agents are already tracked (known sessions keep reporting). The mapping of each Claude Code hook event is in [agents.md](agents.md#event-mapping).

### `agent.list`

No params. Returns `[Agent]`, as in the `agents` part.

### `agent.forget`

Params: `{"id": "claude-code:<session>"}`. Drops an agent whose end strata missed. Returns `null`; -32001 if there is no such agent.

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
  "windows": 3,
  "terminals": 2,
  "lastOpenedAt": 1797000000
}
```

| Field | Meaning |
|---|---|
| `name` | Directory name, for display. |
| `workspace` | Hyprland workspace name (select it as `name:<workspace>`). A slug of the name, unique among projects. |
| `open` | Its windows are on its workspace (true) or hidden (false). |
| `active` | Its workspace is the focused one. |
| `windows` | Live windows on its workspace or hidden for it. |
| `terminals` | Saved terminals: live, or waiting to be restored. |
| `lastOpenedAt` | Unix seconds, or `null` if never opened. |

## State stream

The UI's state is a set of named **parts**, each a JSON value owned by one daemon feature. A change replaces a part wholesale; there are no diffs to apply. In QML, keep an object and assign `state[part] = value`.

After `state.subscribe`, the daemon sends:

- `state.update`, params `{"seq": int, "part": string, "value": any}`: the part's new value.
- `state.snapshot`, params `{"seq": int, "state": {...}}`: the whole (filtered) state, sent when the client fell too far behind to receive every update. Replace everything.

`seq` increases by one with every change to any part, so filtered subscribers see gaps; it only orders messages and detects a stale snapshot.

### Parts

**`core`**: the daemon itself.

```json
{"version": "0.1.0", "protocol": 1, "layout": "scrolling"}
```

`layout` is `programs.strata.layout`: `"scrolling"` or `"zones"`.

**`hyprland`**: the compositor connection and focus.

```json
{"connected": true, "activeWorkspace": "strata", "activeWindow": {"address": "0x...", "class": "Alacritty", "title": "nvim"}, "activeProject": 1}
```

`activeWorkspace` is the workspace's name as Hyprland reports it (`"2"`, `"strata"`, `"special:comms"`). `activeWindow` and `activeProject` are `null` when nothing is focused or the workspace is not a project's. While `connected` is false the other fields are stale.

**`projects`**: `[Project]`, as `project.list` returns it.

**`agents`**: `[Agent]`, coding agents known from their hooks ([agents.md](agents.md)), oldest first. Always present (`[]` with no agents) while the daemon runs.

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
  "ended": false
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

Later features add parts here (notifications, ...).

## QML

The shell already has a client: `shell/StrataState.qml`, a singleton exposing `parts` (every state part), `call(method, params, callback)` and an `event(method, params)` signal for notifications outside the state stream. Use it instead of opening another socket. The raw pattern it is built on:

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

- **Methods:** give the feature a `register(&mut rpc::Registry, ...)` function and call it from `main.rs`. `Registry::register` takes a closure from a `Deserialize` params struct to a `Serialize` result; absent params deserialize from `{}`. Use `#[serde(deny_unknown_fields)]` on params, and `RpcError` (with a code from the table above) for failures.
- **State:** pick a new part name, publish it with `StateHub::set(part, value)` whenever it changes (unchanged values are not re-sent), and document its shape under [Parts](#parts).
- **Tables:** add `crates/strata-core/src/store/migrations/NNNN_<name>.sql` with the next free number and one line in `store::MIGRATIONS`. Never edit a migration that has shipped.
- Document every new method and part here in the same change.
