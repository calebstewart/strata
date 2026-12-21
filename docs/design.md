# Strata: design

Draft v1, 18 Dec 2026; describes the shell as built through phase 3 (diff review, deliverable 8, is described where it is built). The interactive phase 1 version with UI mockups is [`design.html`](design.html) (it predates phase 2; the phase 2 mockups are in [`mockups/phase2/`](https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase2/), and the phase 3 ones in [`mockups/phase3/`](https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/)).

## Goal

A from-scratch Hyprland desktop environment for someone who uses two apps, a terminal and a web browser, and runs coding agents all day. It should waste no space and look calm and polished. It targets two machines: a Framework 13 and a Framework Desktop.

## Principles

1. **Projects, plus two fixed spaces.** A project is a git repo with its own terminals, browser tabs and agents, and switching project switches all of them together. Two spaces that belong to no project, *comms* and *research*, are always one key away.
2. **Every pixel is content.** No bar, no gaps, no title bars. Status is a 3px colour-only line along the top. More detail only appears on request.
3. **One search for everything.** A single palette searches projects, terminal windows, browser tabs, agents and system actions. It replaces the launcher, window switcher and tab bar.
4. **Agents are managed, not watched.** Agents report their state to the shell. You only look at one when it's blocked, finished or failed.
5. **Calm, then expressive.** Windows stay flat and quiet. Blur, motion and big type appear only on temporary overlays.

## Decisions

| Topic | Decision |
|---|---|
| Browser | Chromium. An MV3 extension talks to `strata-core` over native messaging for tab listing, focusing and grouping. Agents control Chromium through CDP (the Chrome DevTools Protocol) on a separate profile per project. |
| Splits | Hyprland handles every split. Plain Alacritty, one window per shell, with no tmux or zellij. The daemon restores each window's working directory and last command. |
| Agents | Claude Code first. An `AgentAdapter` trait maps each CLI's hook events to one shared state machine, so other CLIs can be added later. |
| Always-visible UI | A 3px colour-only status line, plus an overlay shown while Alt is held. |
| UI toolkit | Quickshell (QML). |
| State | A separate Rust daemon (`strata-core`) using sqlite. The UI only draws its state. |

## On-screen UI

- **Status line (3px, colour only).** Each open project has a slot in its own colour (see "Project colours are assigned in order" below), bright for the current project and dimmed for the rest; cyan (`base0C`) means unread notifications, a pulsing mauve (`base0E`) means an agent needs you, and grey shows battery. Resting the pointer on the line slides its labels down (as in the overlay's tab strip) until the pointer leaves them; a project's slot and its label brighten together under the pointer (which stays an arrow), and clicking either the slot or the label switches to that project, with or without the labels showing.
- **Hold Alt: overlay.** A shade pulls down from the status line on the focused monitor (up to 60% of the screen height). The status line becomes a tab strip, with a label under each segment. The shade shows the clock, system status (battery, network, volume, brightness) and a keep-awake switch, agent states (clicking one opens its project, and a hosted agent's session in the agent window) and a summary of the notifications (how many, from which apps, how many unread, the newest) that opens the notification centre. The "spend this week" tile shows what agents spent since Monday, as an estimate (see [agents.md](agents.md#spend)).
- **Alt+Space: palette.** Searches projects, terminal windows, tabs, agents and actions together, and replaces rofi.
- **Alt+N: notification centre.** A drawer down the right edge holding every notification not yet dismissed, grouped by app; see "Notification centre" below.
- **Alt+A: agent inbox (phase 3).** Shows pending permission requests (allow, always allow, deny), plus running, finished, failed and idle agents, across every project. Each project also gets an agent window for talking to its hosted agents; see "Phase 3" below.
- **Borders.** 1px separators between windows and a 1px accent outline on the focused one. No gaps.

## Data model: the project

- A project is a repo path plus its saved session.
- **Terminals:** Alacritty windows, with working directory and last command restored. Scrollback and running processes aren't kept across reboots; that's accepted.
- **Browser views:** a Chromium tab group per project, hidden when the project isn't focused.
- **Agents:** each one runs in its own git worktree, never in your checkout. Agents can read and drive the project's browser views through the desktop MCP server.
- Closing a project hides its windows rather than destroying them, so reopening it is instant.

## Fixed spaces: comms and research

Both are Hyprland special workspaces. They slide over the current project without changing its layout.

- **Comms (`Alt+C`, `special:comms`).** Window rules place Signal and the Discord client (vesktop, equibop or legcord) side by side. Opening a message notification shows that conversation (#23), and `Esc` returns to where you were: one global Escape bind whose Lua callback closes a shown strata space and otherwise passes the key to the app. Messages follow the same attention rules and focus mode as everything else.
- **Research (`Alt+R`, `special:research`).** Chromium with its own profile (`--user-data-dir`), restored across reboots; `Alt+R` restarts it if it was closed. `Alt+P` moves a tab into a project. "New project from research" creates a scratch project and takes the selected tabs with it. Research agents (phase 5) work here without a worktree, using CDP.

## Agent lifecycle

```
spawn → running ⇄ needs permission
              ⇄ waiting for input
        running → done → review (merge / rebase / discard)
        any     → failed (crash, hook timeout, budget limit hit)
```

- State comes from Claude Code hooks posting to the core socket, not from reading terminal output.
- Only *needs permission* and *waiting for input* make the status line pulse.
- Failed agents keep their worktree and show in the inbox with their last 50 lines of output.
- Agents in terminals are read-only: strata never answers their prompts. Hosted agents (phase 3) take their answers from the agent window, the inbox or a toast, through the sidecar.

## Notifications and attention

`strata-core` runs `org.freedesktop.Notifications` itself (via zbus). App notifications, agent events and system events all go through one **attention router**, which takes into account urgency, focus mode and whether the screen is locked, and stores history in sqlite.

| Input | Result |
|---|---|
| Low urgency, or focus mode | History only |
| Normal | Toast for 4s, then the cyan segment until read |
| Critical | Toast stays until dismissed |
| Agent needs you | Toast, then the mauve pulse until answered. A hosted agent's permission toast has Allow and Deny and no timeout; a hook-watched agent's is read-only |

- Toasts appear top-right over the focused window, never push the layout, and stack up to 3.
- Toasts are rounded glass cards with an icon, a one-line body and a hint line. Agent toasts have a mauve border and critical ones a red border. Hovering pauses the timeout, and more than three show "+N more". Bodies take a sanitised markup subset, cleaned in `strata-core`.
- The history is read, answered and cleared in the notification centre (below). The Alt overlay only sums it up.
- **Focus mode (`Alt+F`) works per project.** Normal toasts go straight to history, while critical alerts and agents in this project still interrupt. Agents in other projects only light the status line.

### Notification centre

`Alt+N` (the `notifications` bind) opens a glass drawer down the right edge of the focused monitor, at full height under the status line, as in [`mockups/notifications/drawer.png`](https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/notifications/drawer.png) (#105). The same key or `Esc` closes it, and so does a click outside it. It takes the keyboard only while open.

- **It holds every notification still in the history** (up to the 500 kept), newest first, **grouped by app**. Groups holding a critical notification come first, then by their newest notification. Each group shows its newest 3; "+N older · show" shows the rest until the drawer closes, and its caret folds it away.
- **Each notification is drawn and works as its toast** (the same QML): icon or image, summary, body in the same safe markup subset, age, action buttons, inline reply and ×. Clicking it runs its default action while its sender still listens, otherwise opens its project, otherwise focuses the sending app's window; opened, it leaves the history (unless it is resident and still open). × removes it from the history. An agent's permission request keeps its toast's rules: Allow only for input shown whole, never "always allow", answered with the pointer only.
- **Clearing:** Clear all in the header and Clear on each app's group (`notifications.clear`, with an `app` for one group). Both take two steps: the first arms them ("Clear 3?") for about 3 seconds.
- **Keys:** ↑↓ (or `j` `k`) move, `Enter` opens (or shows a group's older ones), `r` replies inline, `x` or `Delete` dismisses, `c` clears the selected app, `C` clears all, `Esc` closes.
- **While it is open, toasts do not show:** new notifications appear in the drawer instead, live, as the history changes. Nothing is held back or lost: every notification but a transient one is in the history the drawer lists, the toasts' timers run on as usual in `strata-core`, and a toast still up when the drawer closes (a critical one, an agent's request) shows again. Transient notifications, which the history never holds, are listed at the top of the drawer under "Now" while their toast would be up.
- **Read state:** as with the overlay before it, what the drawer showed is marked read when it closes (not when it opens, so the dots and the cyan segment still say what was new while you look); what arrives during a lock stays unread. The Alt overlay now only shows counts and the newest line, and marks nothing read.
- The header shows the count and apps, and a "Focus mode" toggle chip for the focused project (filled with the accent when on, outlined when off; click to toggle). Focus mode and the lock screen apply as for toasts: the drawer closes when the session locks and does not open while it is locked.
- **The Alt overlay's Notifications box** is a summary ([`mockups/notifications/overlay.png`](https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/notifications/overlay.png)): the count, how many apps, how many unread, one icon and count per app (a critical app in red) and the newest line. Clicking it opens the drawer; clicking an app's icon opens it at that app.

## Lock screen

- Built in Quickshell with `WlSessionLock` (`ext-session-lock-v1`) and `PamContext`. Fingerprint unlock works through PAM + fprintd on the Framework 13.
- The daemon listens for logind's `Lock` signal, so the existing `loginctl lock-session` keybinding and hypridle keep working. It locks before suspend.
- Shows a big thin clock and date top-left and a password field on the left, over a gradient background made from the palette (no screen capture). The footer shows **counts only** (agents running or waiting, unread notifications) and never content. Agents can't be approved from the lock screen.
- Agents keep running while the screen is locked. On unlock, a single toast summarizes what happened.
- Runs as its own Quickshell instance. With `misc:allow_session_lock_restore` set, a crashed shell can take the lock back, and the session never unlocks on a crash.

## Keep awake

- Approved design: [`docs/designs/keep-awake.html`](designs/keep-awake.html). A manual switch that holds off the idle chain (lock, screens off, suspend): a tile in the overlay's toggle row, between Bluetooth and spend, and a palette entry. No keybinding. The round button turns it on until turned off, or off; the tile lists 30 min, 1 h, 2 h and 4 h, and the running one counts down ("1 h 42 min left").
- No status-line indicator: the line stays colour-only and its hues are taken. The tile is tinted while on, and a timer bounds how long it can be forgotten.
- strata-core holds a logind `idle` block inhibitor while it is on and the session unlocked; hypridle honours it. A file descriptor, so a crash or the session ending releases it; nothing is persisted, and the timer runs in the daemon, not the shell.
- Locking never turns it off. While locked the daemon lets the inhibitor go, so the screens blank as usual, and the suspend listener's `condition_cmd` (`strata awake check`, exit 1 while on, 0 on any error) keeps the machine up, retrying every minute so a keep awake that runs out behind the lock still suspends. A logind sleep inhibitor was not used: hypridle tries to suspend once per idle stretch and would not try again.

## Architecture

```
┌──────────────────────────────────────────────────────────┐
│ UI · Quickshell                                          │
│ status line · overlay · palette · inbox · toasts · lock  │
└────────────────────────────▲─────────────────────────────┘
                             │ JSON-RPC over a unix socket (state stream)
┌────────────────────────────┴─────────────────────────────┐
│ strata-core · Rust daemon                                │
│ projects · tabs · agents · notifications · lock · sqlite │
└───▲─────────────▲───────────────────▲─────────────▲──────┘
 Hyprland      Chromium             agent hooks    desktop MCP
 socket2 +     extension + native   AgentAdapter   (for agents: tabs,
 dispatchers   messaging · CDP      · claude-code   screenshots, notify)
```

- A CLI (`strata project open`, `strata agent new`) talks to the same daemon, for scripts and for agents themselves.
- Everything is packaged as a flake with a home-manager module, so both hosts get the same build. Per-host settings (layout, scaling) go in module options.
- One Nix-defined colour palette generates the themes for Hyprland, Quickshell, Alacritty, the Chromium extension and agent TUIs.

## Layout per machine

- **Framework 13: scrolling layout.** Full-height columns you scroll through with `Alt+H` / `Alt+L`. Agent terminals sit in columns off to the right.
- **Framework Desktop: three zones.** Agents on the left, the main terminal in the middle and the browser on the right.

## Build plan

### Phase 1: smallest version worth using every day (replaces Caelestia on the Framework 13)

| # | Deliverable | Done when |
|---|---|---|
| 1 | `strata` flake + home-manager module | Both hosts build it, with per-host options for layout and scaling |
| 2 | `strata-core`: projects + Hyprland bridge | Opening a project creates or focuses its workspace and restores Alacritty windows with their working directories |
| 3 | Quickshell: status line + Alt overlay | Clock, battery, network, volume and project list all work. Caelestia is turned off |
| 3a | Notification server + toasts + history | `strata-core` owns the D-Bus name. Toasts, the cyan segment, focus mode and history all work |
| 3b | Lock screen | Password and fingerprint unlock work, logind and hypridle trigger it, and it locks before suspend |
| 3c | Comms + research spaces (basic) | `Alt+C` / `Alt+R` toggle the special workspaces, and window rules place the apps |
| 4 | Palette (projects, windows, actions) | `Alt+Space` replaces rofi for launching and power actions |
| 5 | Claude Code adapter (read-only) | Agent states show in the status line and overlay |

### Phase 2: make the UI match the design (done)

Phase 1 worked, but it didn't look like the mockups in [`design.html`](design.html): no blur, flat square toasts with no icons, a centred lock screen on a plain background, and a clunky overlay (#31). Phase 2 was polish and cleanup, with no new subsystems. The mockups are in [`mockups/phase2/`](https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase2/). What was built:

| # | Deliverable | As built |
|---|---|---|
| 1 | Design system | `Theme` (generated from `nix/theme.nix`) carries a type scale, spacing steps, radii, sans and mono font options (`programs.strata.fonts.{sans,mono}`), glass translucency and shadow, and shared animation durations. A flake check (`qml-tokens`) fails on hardcoded sizes, fonts, radii and durations in QML. Colour roles: position (project colours), unread (cyan), agent needs you (mauve, `base0E`). The clock and date formats are the same everywhere |
| 2 | Blur and motion | Hyprland layer rules blur `strata-overlay`, `strata-palette` and `strata-toasts` (blur size from the theme). Panels and toasts fade or slide in and out using the shared durations |
| 3 | Overlay redesign (#31) | A shade pulls down from the status line, on the focused monitor only. The status line's segments become tabs with labels under them: projects show their names (the active one in full, others shortened, all of them on hover), battery shows its level, and the unread and agent segments say what they mean. Agent chips never overflow. Clicking a history entry opens it, and entries can be dismissed. The "spend this week" tile shows `--` (see below) |
| 4 | Per-project colours (#31) | Each open project holds the smallest free colour index, kept across restarts and freed when the project closes. It is bright when active and dim otherwise, in the status line and the overlay |
| 5 | Toasts as in the mockup | Rounded glass with shadow and blur. An icon (the notification's image, the app icon, the desktop entry's icon, otherwise a tinted glyph; agents show a mauve ◆, critical a red `!`). A hint line. Agent toasts have a mauve border, critical ones a red border. Hovering pauses the timeout (`notifications.hold`). At most three show, with "+N more". Bodies take a sanitised markup subset (`<b>`, `<i>`, `<u>`, and `<a href>` with http, https or mailto; a mailto link keeps only the address), sanitised in `strata-core` |
| 6 | Lock screen as in the mockup | Left-aligned layout: big thin clock and date top-left, the password field (dots and a cursor) on the left, a monospace hint under it. The footer has the count pills on the left, battery and network on the right. Gradient background from the palette. Nothing shifts when the password-required hint appears |
| 7 | Palette polish | App icons. Opens on the focused monitor. Translucent with shadow and blur. Suspend uses `programs.strata.idle.suspendCommand`. Unused code removed |
| 8 | Status line fixes | The unread, agent and battery segments never cover a project's slot. One battery helper shared with the overlay, with one set of low-battery thresholds |
| 9 | Alacritty colours and font | The palette generates Alacritty's colours and the mono font is applied, as for Hyprland and Quickshell. They are written to `programs.alacritty.settings` as defaults when `programs.strata.enable` is true, and they only take effect when `programs.alacritty.enable` is true; strata does not enable Alacritty itself |
| 10 | Docs | README and this file describe the shell as built |

Decisions made in phase 2:

- **Lock background: a gradient from the palette only.** No screen capture. `ext-session-lock` hides the desktop from the lock client, so a blurred desktop would mean capturing the screen before locking, which puts what was on screen into the lock process.
- **Overlay shape: a pull-down shade** from the status line, up to 60% of the screen height, on the focused monitor only. This is tentative: revisit it once it's in daily use.
- **Overlay strip: the line becomes tabs.** The 3px status line keeps its thickness and colours when the shade opens, and each segment gets a label in neutral text under it. The active project's segment is thicker and fully opaque. No solid colour blocks: colour stays an accent, as in the rest of the design.
- **Project colours are assigned in order** from the hues no signal uses (blue, peach, green, flamingo, lavender: `base0D`, `base09`, `base0B`, `base0F`, `base07`), then from lighter and darker variants of them. Cyan (`base0C`, unread), mauve (`base0E`, agent needs you), yellow and red (battery) stay reserved, so a project can never look like an alert. Agents use `base0E` (mauve), as `theme.nix` does.
- **A project's colour is freed when it closes.** Closed projects have no colour; reopening takes the lowest free one, so a colour can change between sessions.
- **Notifications are marked read when the overlay closes**, not when it opens, so the history still shows what was new while you read it. (Since #105 the notification centre does this, and the overlay only shows counts.)
- **Dismissing a notification in the overlay removes it from the history** (`notifications.remove`). (Since #105, in the notification centre.)
- **A notification leaves the history once it is dealt with** (#136): dismissed (× on a toast as in the notification centre), acted on (unless resident) or replied to, or closed by its sender (`CloseNotification`: Signal does this when the message is read in the app). What timed out stays, and so does a hosted agent's Bypass or Auto notice once the agent leaves the mode (a record that it ran without asking). Closed notifications are deleted rather than kept hidden; the history stays bounded at 500 either way.
- **Overlay tiles stay read-only.** Controls come later.
- **Agent spend is deferred to phase 3.** Nothing in `strata-core` has cost or token data today: the Claude Code adapter only sees hook events. Getting it needs a transcript reader and a per-model price table, a new subsystem. The overlay's "spend this week" tile shows `--` until then.
- **The `zones` layout** is a separate deliverable after phase 2.
- **The mockups are design mockups.** Real screenshots from the Framework 13 will replace them once taken.

### Phase 3: strata-hosted agents

Status: built, apart from diff review (deliverable 8). The mockups are still the design mockups; real screenshots are to come.

Today Claude Code runs in your terminals, and strata only watches it through hooks. In phase 3 strata starts agents itself, through the Agent SDK, each in its own git worktree. You talk to them in a per-project agent window, answer their permission prompts inline, from an inbox or from a toast, review their diffs, hand a session to a terminal, and see real spend. Agents you start in a terminal keep working as they do today: watched through hooks, read-only. The mockups are in [`mockups/phase3/`](https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/).

![How the pieces fit](https://github.com/calebstewart/strata/raw/716b2b4/docs/mockups/phase3/architecture.png)

| # | Deliverable | Done when |
|---|---|---|
| 1 | Sidecar skeleton | One sidecar process, packaged by Nix and run as a user unit under `strata.target`, runs every hosted agent. It talks to `strata-core` over the existing socket (`agent.host.*`: spawn, prompt, interrupt, stop). Hosted agents show in the `agents` part through the same state machine, as a second source beside hooks |
| 2 | Worktrees | Spawning creates `<repo>-wt/<name>` on a new branch from the project. Failed and finished agents keep theirs; discarding removes it |
| 3 | Permissions | The SDK's permission callback becomes a pending request in `strata-core`: allow, always allow (per tool and project), deny, or deny with a reason. Requests are stored, so a restart doesn't lose them |
| 4 | Message stream | The sidecar passes each agent's messages through `strata-core`: prompts, replies, tool calls and their (cut short) results, permission requests and questions. A client catches up on an agent's history, then follows it live. History comes from the session's transcript, so it survives restarts |
| 5 | Agent window | One window per project, tiled on its workspace and toggled with a key. Tabs switch between the project's sessions; the selected one shows its conversation, with tool calls folded and requests answered inline. A reply box sends follow-up prompts; Esc interrupts |
| 6 | Inbox (`Alt+A`) | One glass panel across every project: needs you, running, done, failed (with the last 50 lines of output), idle. Keyboard driven; Enter opens an agent's session in its project's agent window |
| 7 | Spawning | A palette action, "New agent in &lt;project&gt;", with a prompt field, and `strata agent spawn` on the CLI. The new session opens in the agent window |
| 8 | Diff review | An agent's diff against its base, by file and hunk, with merge, rebase onto main, discard and dismiss |
| 9 | Hand-off | A terminal opens in the worktree with `claude --resume <session>`; the hosted agent stops and the hook-watched one takes over |
| 10 | Spend | Per-turn cost and tokens for hosted agents from the SDK's results; for terminal agents, a transcript reader and a per-model price table. The "spend this week" tile shows real numbers |
| 11 | Attention and docs | Router rules for hosted agents: a toast with Allow and Deny on a permission request (Deny and Open only when its input is not shown whole), and one that opens the conversation on a question; several requests from one agent fold into one toast. `docs/agents.md` and this file describe it as built |

Decisions made while scoping phase 3:

- **Authentication: the local Claude Code login.** The sidecar uses the credentials Claude Code already has on the machine, as editor integrations such as claude-code.nvim do; strata adds no login of its own. On a subscription, the cost the SDK reports is an estimate of usage, not a bill, and the spend tile says so.
- **Sidecar language: Python**, whichever SDK packaged more simply in Nix (decided in deliverable 1): nixpkgs builds and caches the Python Agent SDK, while the TypeScript one would need an npm lock file and hash kept in this repo.
- **One agent window per project.** A normal window, tiled on the project's workspace and hidden with it, opened and closed with a key (proposed `Mod+Shift+A`). Closing it never stops an agent, so agents can work in the background. It switches between the project's sessions with tabs, instead of opening a window per session.
- **Permission prompts can be answered in three places:** inline in the agent window, in the inbox, and with Allow / Deny on the agent's toast. "Always allow" is offered only in the inbox and the agent window, where you can see what it covers. Permission toasts don't time out, and several requests from one agent fold into one toast. The toast offers Allow only for input it shows whole; a long, cut-short or unspelled-out input gets Deny and Open, which leads to the agent window.
- **strata reviews finished branches itself:** it shows the diff and does merge, rebase onto main or discard. A fourth action, dismiss, closes the review and leaves the branch and worktree alone, so you can tell the agent what to do in its conversation.
- **Nothing is allowed automatically by default.** "Always allow" is scoped to one tool in one project, and can be seen and revoked.

Risks specific to phase 3:

- **Double counting.** A hosted session must ignore hook events, or the state machine sees every turn twice.
- **Transcript format drift.** Spend for terminal agents reads Claude Code's transcripts, whose format can change; the reader tolerates unknown entries and is tested against recorded transcripts.
- **The keyboard.** Every strata surface so far avoids it (toasts take it only while you type a reply). The agent window has to take it while you type, and never steal it when a message arrives.
- **Restarts.** The sidecar or the daemon restarting mid-turn must not lose pending permission requests or leave orphaned agents.

### Later phases

- **Phase 3: strata-hosted agents.** Described above.
- **Phase 4:** Chromium extension, project tab groups, and moving tabs from research to projects.
- **Phase 5:** desktop MCP and CDP access for agents, including research agents.

## Risks

- **Chromium's tab strip may stay visible.** Chromium has no equivalent of Firefox's userChrome.css. Before phase 4, test in a throwaway prototype: a normal window with the extension managing tabs, against one `--app` window per tab. If neither works, keep the tab strip and accept losing about 34px.
- **Hook APIs change.** The `AgentAdapter` trait limits the impact: if the events change, only that one adapter needs rewriting.
- **The lock screen is security-critical.** Rely on `ext-session-lock` (no unlock on crash), set `misc:allow_session_lock_restore`, and run the lock in its own process.
- **Restored terminals aren't really restored.** Without a multiplexer, scrollback and running processes are lost after a reboot. That's accepted.
- **Scope grows.** The phases are strict, and Caelestia stays installed as a fallback session until phase 1 is finished.
