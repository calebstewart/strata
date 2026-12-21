# strata

A tiling desktop environment for Hyprland, built around three things: **terminals, browser views and agents**.

Strata organizes everything into **projects**. A project is a git repo together with its terminals, browser tabs and coding agents. There's no permanent bar. Status is shown by a 3px colour-only line, with full detail when you hold Alt. Agents are managed the way windows are: they have states, they ask for your attention when blocked, and they can be approved, reviewed, merged or discarded.

> Status: phase 1 (the daily-driver basics) and phase 2 (making the UI match the design) are done, and phase 3 (agents strata runs itself) is built apart from diff review. The flake, home-manager module, daemon (projects, Hyprland bridge, notifications, agent states) and CLI work, and the shell has the status line, overlay, palette, toasts and lock screen. See [`docs/design.md`](docs/design.md).

## Look and feel

One design system drives the shell, the lock screen, Hyprland's blur and Alacritty. It comes from the base16 palette (`programs.strata.palette`) and a shared set of type, spacing, radius and motion tokens (`nix/theme.nix`).

- **Fonts.** `programs.strata.fonts.sans` and `fonts.mono` (each a `family` and a `package`) set the UI and monospace fonts. They default to Inter and JetBrains Mono, installed with the home configuration (a `package` of `null` installs nothing).
- **Glass and motion.** The overlay, palette and toasts are translucent panels with a shadow, blurred by Hyprland layer rules. They fade or slide in and out with shared durations.
- **Alacritty.** The palette's colours and the mono font are written to `programs.alacritty.settings` as defaults when `programs.strata.enable` is true. They only take effect when `programs.alacritty.enable` is true, because strata does not enable Alacritty itself. Your own `colors.*` or `font.*` settings win.
- **Project colours.** Each open project gets the next free colour from hues no signal uses (blue, peach, green, flamingo, lavender, then deeper and paler variants of them), kept across restarts. The colour is freed when the project closes, and a reopened project takes the lowest free one. Cyan (unread), mauve (an agent needs you) and the battery colours are never used for projects.

## Target

- Linux only, specifically a Framework 13 and a Framework Desktop
- Hyprland (Lua config), NixOS + home-manager
- Alacritty, Chromium and Claude Code

## Using the flake

```nix
# flake.nix
inputs.strata = {
  url = "github:calebstewart/strata";
  inputs.nixpkgs.follows = "nixpkgs";
};

# a home-manager module
{ config, inputs, ... }:
{
  imports = [ inputs.strata.homeModules.default ];

  programs.strata = {
    enable = true;
    palette = config.colorScheme.palette; # any base16 palette; defaults to Catppuccin Mocha
    layout = "scrolling";                 # "zones" on a large monitor
    ui.scale = 1.0;
  };
}
```

The module installs `strata-core` (daemon) and `strata` (CLI), runs them and the Quickshell UI as systemd user units under `strata.target`, writes `~/.config/strata/theme.json`, runs hypridle with an idle chain, and adds strata's settings (no gaps, 1px borders, layout, border colours) and its keymap (see [Keys](#keys)) to home-manager's Hyprland config in either `lua` or `hyprlang` format. Hyprland 0.57 removed hyprlang and reads only Lua (it fails `--verify-config` on a `hyprland.conf`), so with 0.57 or newer set `wayland.windowManager.hyprland.configType = "lua"`; the module warns otherwise. The check suite runs `Hyprland --verify-config` on the rendered file.

To try strata beside another shell, set `programs.strata.systemd.autostart = false` and start it by hand with `systemctl --user start strata.target`.

### Overlay

Hold `Mod` (the `overlay` bind) and a shade pulls down from the status line, on the focused monitor only. The status line's segments become tabs with labels under them: project names (the active one in full, the others shortened, all of them on hover), the battery level, and what the unread and agent segments mean. Below sit the clock, system tiles (volume and brightness over the network, Bluetooth, [keep awake](#idle) and spend; a tile drops out when its hardware is missing, and reads `--` when its service is down; the Bluetooth tile's button turns the adapter on and off, and the tile lists the paired devices to connect or disconnect, with no scanning or pairing), agent chips and a summary of the notifications: how many, from how many apps, how many unread, one icon and count per app, and the newest. Clicking it opens the [notification centre](#notification-centre), or at one app if you click its icon. The "spend · week" tile shows what agents spent since Monday, estimated from API prices (on a subscription, a measure of usage, not a bill), with a bar of the top projects' shares in their colours; `strata agent spend` breaks it down by project and agent.

The shade takes the pointer while `Mod` is held. Letting go of `Mod` in the middle of a drag keeps the shade until the button comes up, and using it restarts the 20 s timeout that hides a shade whose key release went missing. Where a tile opens a list, the shade pins: it stays after `Mod` is released, takes the keyboard (the only time it does, so while pinned an app's own `Mod`+key chords reach the shade instead; Hyprland's binds still work), and closes on Escape, a click outside it, or a change of workspace or focused window. If your Hyprland config binds `Mod` with a mouse button (for example `bindm = ALT, mouse:272, movewindow`), Hyprland takes those clicks before the shade sees them, wherever the pointer is; strata sets no such bind.

To see only the labels, rest the pointer on the status line for a moment (150 ms). A glass strip slides down with every project name in full, the battery and the unread and agent segments, on that monitor, until the pointer leaves the line and the strip. Click a project's label to switch to it. While the strip is down it takes the clicks over the top of the window under it.

### Toasts

Notifications appear as rounded glass cards over the focused window and never push the layout. Each has an icon (the notification's image, the app's icon, or a tinted glyph), a one-line body and a hint line. Agent toasts have a mauve border and critical toasts a red one, and critical toasts stay until dismissed. A hosted agent's permission request toasts with **Allow** and **Deny** (no timeout, never "always allow"; a request whose input the toast cannot show whole gets Deny and Open instead), several requests from one agent fold into one toast, a question opens the conversation, and clicking the body opens the agent window on that session ([`docs/agents.md`](docs/agents.md#toasts)). Hovering pauses the timeout. At most three show at once, with "+N more" under them. Bodies may use a small safe subset of markup (`<b>`, `<i>`, `<u>` and `http`, `https` or `mailto` links), sanitised by `strata-core`. A mailto link keeps only the address, not its query.

### Notification centre

`Mod+N` (the `notifications` bind) opens a drawer down the right edge of the focused monitor holding every notification not yet dismissed, newest first, grouped by app (critical ones first). Each is drawn and works as its toast: click it to open it, use its buttons or reply inline, × to dismiss it (it leaves the history). Each group shows its newest 3 ("+N older · show" for the rest), has its own Clear, and the header has Clear all; both ask twice ("Clear 3?"). Keys: ↑↓ or `j` `k` move, `Enter` opens, `r` replies, `x` dismisses, `c` clears the app, `C` clears all, `Esc` or `Mod+N` closes. While it is open, new notifications appear in it rather than as toasts, and what it showed is marked read when it closes. `strata notifications clear --app <name>` clears one app from the command line. See [`docs/design.md`](docs/design.md#notification-centre).

### Lock screen

The lock screen is laid out as in the mockup: a big thin clock and date top left, the password field below it on the left, and count pills (agents, unread; counts only, never content) with battery and network in the footer. The background is a gradient made from the palette. There is no screen capture, because that would put what was on screen into the lock process.

The lock screen is a separate Quickshell instance (`strata-lock.service`), driven by `strata-lockd.service`, which locks it on logind's `Lock` signal (so `loginctl lock-session` and hypridle work) and holds a sleep delay inhibitor so the machine never suspends unlocked. It unlocks only after PAM authentication; a crash leaves the session locked, and the restarted instance takes the lock back (the module sets Hyprland's `misc:allow_session_lock_restore`).

```nix
programs.strata.lock = {
  fingerprint.enable = true;   # pam_fprintd; the host runs fprintd
  gnomeKeyring.enable = true;  # the typed password also unlocks the login keyring
};
```

For Hyprland's start-locked handover, pass `config.programs.strata.lock.command` as `--locked-cmd`. If another locker already answers logind, set `programs.strata.lock.enable = false`. Never run the lock config with plain `quickshell -p` in your own session; it locks it.

### Idle

strata runs hypridle with an idle chain: lock after `programs.strata.idle.lockAfter` seconds (180), screens off after `screenOffAfter` (300), then `suspendCommand` (`systemctl suspend`) after `suspendAfter` (600). Set any of them to `null` to skip that step. Idle inhibitors are honoured, so a playing video keeps the screen on. Set `idle.enable = false` to configure `services.hypridle` yourself.

**Keep awake** holds the chain off by hand: the overlay's "Keep awake" tile (its round button turns it on until turned off, or off; the tile lists 30 min, 1 h, 2 h and 4 h), "Keep awake" in the palette, or `strata awake [on|off|for 2h]`. While it is on, strata-core holds a logind idle inhibitor (`systemd-inhibit --list` shows it), so nothing locks, blanks or suspends. Locking by hand does not turn it off: while locked, strata-core lets the inhibitor go so the screens turn off as usual, and the suspend step's `condition_cmd` (`strata awake check`) keeps the machine up, retrying every minute, so a timed keep awake that runs out behind the lock still suspends. Closing the lid suspends as before. Nothing is kept across a restart: the inhibitor goes with strata-core's process, so a crash or logging out turns it off, and `strata awake check` answers "not awake" whenever strata-core does not. With `idle.enable = false`, the inhibitor still works while unlocked; to keep the machine up while locked too, add `condition_cmd = strata awake check` (and a `condition_retry`) to your own suspend listener.

## Keys

strata ships a complete keymap built around projects and the scrolling layout, so a host does not need its own Hyprland binds. `Mod` is `programs.strata.modifier` (`SUPER` by default). Every key is a `programs.strata.binds.<name>` entry: rebind one with `binds.<name>.key`, drop one with `binds.<name>.enable = false`, or set `programs.strata.keymap.enable = false` to drop the window, project and session keys and bring your own (the feature keys stay).

| Key | Bind | Does |
|---|---|---|
| `Mod+Space` | `palette` | Palette: projects, windows, apps, system actions |
| hold `Mod` | `overlay` | Status overlay (a shade with tabs) |
| `Mod+C` / `Mod+R` | `comms` / `research` | Toggle the comms / research space; `Esc` closes it |
| `Mod+F` | `focus-mode` | Focus mode for the current project |
| `Mod+N` | `notifications` | The notification centre: every notification not yet dismissed, by app |
| `Mod+A` | `inbox` | The agent inbox: every hosted agent, what needs you first |
| `Mod+Shift+A` | `agent-window` | The focused project's agent window: open, focus, or close it |
| `Mod+H` / `Mod+L` | `focus-left` / `focus-right` | Focus the column to the left / right |
| `Mod+J` / `Mod+K` | `focus-down` / `focus-up` | Focus the window below / above, within a column |
| `Mod+Shift+H` / `Mod+Shift+L` | `move-column-left` / `-right` | Move the column left / right |
| `Mod+Shift+J` / `Mod+Shift+K` | `move-window-down` / `-up` | Move the window down / up within its column |
| `Mod+[` / `Mod+]` | `consume-window` / `expel-window` | Pull the next column's window into this column / push this window into its own column |
| `Mod+-` / `Mod+=` | `column-narrower` / `column-wider` | Step the column width through `scrolling.explicit_column_widths` |
| `Mod+Q` | `close-window` | Close the window |
| `Mod+Shift+F` | `fullscreen` | Fullscreen |
| `Mod+Shift+Space` | `toggle-floating` | Float / tile the window |
| `Mod+Tab` | `previous-project` | Back to the previous project (workspace) |
| `Mod+Shift+Tab` | `move-to-previous-project` | Send the window to the previous project |
| `Mod+Enter` | `terminal` | Terminal in the focused project's directory |
| `Mod+Backspace` | `lock` | Lock the session |
| `Mod+Shift+R` / `Mod+Shift+P` | `screenshot-region` / `-screen` | Screenshot to the clipboard (grimblast) |
| volume, mute, mic mute, brightness, media keys | `volume-up`, … | Work on the lock screen; volume and brightness repeat while held |

There are no numbered workspaces: each project is its own workspace, reached through the palette or `Mod+Tab`.

## Palette

`Alt+Space` (with `modifier = "ALT"`; the `palette` bind, `programs.strata.binds.palette`) opens, on the focused monitor, one search over projects, windows, desktop apps and system actions, and replaces rofi. It runs `quickshell ipc ... call palette toggle`, so it is an ordinary Hyprland bind. Results are ranked by fuzzy match and frecency (what you pick often and recently floats up). Apps start in their own systemd scope, not strata's. Typing an absolute path (`/...` or `~/...`) offers to open it as a project. "Open design for <agent>…" asks for a design's path in a hosted agent's worktree and opens it in design mode. Reboot, power off and log out ask for a second Enter; lock and suspend run at once. Suspend runs `programs.strata.idle.suspendCommand`, the same command as the idle chain. Escape, a click outside, or losing keyboard focus closes it.

## Comms and research spaces

`Alt+C` and `Alt+R` (`programs.strata.spaces.comms.key` / `research.key`) toggle the special workspaces `special:comms` and `special:research`. While one is shown on the focused monitor, `Esc` closes it and returns to where you were (`programs.strata.spaces.escape`). It is one global Escape bind with a Lua callback: when a strata space is shown it closes it, otherwise it passes the key through to the focused app, so Esc keeps working everywhere else, and no submap is involved (a submap would disable every bind outside it, including your own). It needs `configType = "lua"`; with hyprlang nothing is bound to Esc and a warning says so. `Alt+R` also starts `strata-research.service` first, so a closed browser comes back (`spaces.research.startOnToggle`).

## Projects

```sh
strata project open ~/src/strata   # create or switch to the project, restoring its terminals
strata project list
strata project close               # hide the focused project's windows
strata project mode strata auto    # new hosted sessions in it start in Auto (none: Claude Code's settings)
strata state --watch               # the state stream the UI draws
```

Each project gets a Hyprland workspace named after its directory. Closing a project hides its windows on a special workspace rather than closing them; opening it brings them back. Alacritty windows on a project's workspace are remembered with their working directory (and, for programs in `programs.strata.terminal.restoreCommands` such as `nvim`, the files they had open; options are never replayed) and started again when the project is opened after a reboot.

## Agents

Claude Code sessions in terminals report their state to strata through hooks (read-only: strata never answers their prompts). With home-manager's `programs.claude-code` enabled, `programs.strata.agents.claudeCode.enable` (on by default then) adds the hooks next to your own; otherwise see [`docs/agents.md`](docs/agents.md) for the snippet.

```sh
strata agent list                  # agents, their state and project
strata agent worktrees             # hosted agents' worktrees, and those no agent uses
strata agent stop <id>             # end a hosted agent's turn and its Claude Code process; the next prompt resumes it
strata agent rename <id> <title>   # retitle a hosted agent, in strata and in Claude Code (the branch keeps its name)
strata agent model <id> <name>     # a hosted agent's model: sonnet, opus, haiku, opus[1m], a full id, or default
strata agent mode <id> <mode>      # default, acceptEdits, plan, auto, dontAsk, or bypassPermissions (needs --yes)
strata agent discard <id>          # stop a hosted agent, remove its worktree and branch
strata agent merge <id>            # merge a finished agent's branch into the checkout's branch
strata agent rebase <id>           # rebase its branch onto the checkout's branch
strata agent dismiss <id>          # close its review, keeping branch and worktree
strata agent requests              # what hosted agents wait on
strata agent answer 12 allow       # or always, deny [--reason ...]; --text for a question
strata agent rules                 # "always allow" rules; strata agent rules revoke <id>
strata agent show <id>             # open an agent's session in its project's agent window
strata agent spawn [--project <name>] [--name <name>] [--title <title>] [--model <name>] [--mode <mode>] <prompt>  # start a hosted agent in a new worktree and open its session
strata agent hand-off <id>         # stop a hosted agent and open its session in a terminal (claude --resume)
strata agent spend [--since YYYY-MM-DD]  # estimated spend this week, by project and agent
strata intake start <project>      # start the session the project's intake conversation proposes, and open it
```

Phase 3 adds agents strata runs itself. `programs.strata.agents.host.enable` (on with `programs.claude-code`) runs `strata-sidecar.service`, which runs them through the Agent SDK with your existing Claude Code login. Each works in a git worktree of its own, `<repo>-wt/<name>` on a new branch, never in your checkout. You start and talk to them in each project's agent window (`Mod+Shift+A`): tabs for its sessions, a status strip (working or idle, the current tool, the turn's time, tokens and cost, and a line per sub-agent and background task), the conversation, permission requests answered inline, and a reply box that highlights markdown as you type and completes the session's slash commands after `/` (Enter sends, Esc interrupts). Closing the window never stops an agent. Their permission requests and questions wait in strata until answered (nothing is allowed automatically). The inbox (`Mod+A`) lists every hosted agent across projects, those that need you first, and answers their requests from the keyboard ([`docs/agents.md`](docs/agents.md#inbox)). A finished agent's changes are reviewed by file and hunk in its agent window (`d` in the inbox), then merged, rebased onto the checkout's branch, discarded or dismissed; merge and rebase refuse a dirty checkout or a conflict and never force ([`docs/agents.md`](docs/agents.md#diff-review)). Their requests also toast, with Allow and Deny when the toast shows the whole input ([`docs/agents.md`](docs/agents.md#toasts)); the spend tile and `strata agent spend` show real numbers, and a session can be handed to a terminal (`strata agent hand-off <id>`).

## Development

```sh
nix develop          # cargo, rust-analyzer, quickshell, formatter, Python with the Agent SDK
cd sidecar && python -m unittest   # the agent host's tests (inside nix develop)
nix build .#strata-shell && quickshell -p result/share/strata/shell
nix fmt
nix flake check      # packages (with cargo and sidecar tests), home-manager evaluation (lua + hyprlang), formatting
```

## Documents

- [`docs/design.md`](docs/design.md): the written design (principles, model, architecture, decisions, phases, risks)
- [`docs/protocol.md`](docs/protocol.md): the strata-core socket protocol (JSON-RPC methods, state stream), for the UI, the CLI and hooks
- [`docs/agents.md`](docs/agents.md): agent states, the Claude Code hook mapping, and the adapter interface
- [`docs/design.html`](docs/design.html): the interactive design review, including clickable UI mockups. Open it in a browser. It is the phase 1 mockup and predates phase 2.
- [`docs/mockups/phase2/`](https://github.com/calebstewart/strata/tree/716b2b4/docs/mockups/phase2): the phase 2 design mockups (HTML sources and rendered PNGs)
