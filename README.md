# strata

A tiling desktop environment for Hyprland, built around three things: **terminals, browser views and agents**.

Strata organizes everything into **projects**. A project is a git repo together with its terminals, browser tabs and coding agents. There's no permanent bar. Status is shown by a 3px colour-only line, with full detail when you hold Alt. Agents are managed the way windows are: they have states, they ask for your attention when blocked, and they can be approved, reviewed, merged or discarded.

> Status: early phase 1. The flake, home-manager module, daemon (projects + Hyprland bridge) and CLI work; the UI is a placeholder.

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

The module installs `strata-core` (daemon) and `strata` (CLI), runs them and the Quickshell UI as systemd user units under `strata.target`, writes `~/.config/strata/theme.json`, and adds strata's settings (no gaps, 1px borders, layout, border colours) to home-manager's Hyprland config in either `lua` or `hyprlang` format. Hyprland 0.57 removed hyprlang and reads only Lua (it fails `--verify-config` on a `hyprland.conf`), so with 0.57 or newer set `wayland.windowManager.hyprland.configType = "lua"`; the module warns otherwise. The check suite runs `Hyprland --verify-config` on the rendered file.

To try strata beside another shell, set `programs.strata.systemd.autostart = false` and start it by hand with `systemctl --user start strata.target`.

### Lock screen

The lock screen is a separate Quickshell instance (`strata-lock.service`), driven by `strata-lockd.service`, which locks it on logind's `Lock` signal (so `loginctl lock-session` and hypridle work) and holds a sleep delay inhibitor so the machine never suspends unlocked. It unlocks only after PAM authentication; a crash leaves the session locked, and the restarted instance takes the lock back (the module sets Hyprland's `misc:allow_session_lock_restore`).

```nix
programs.strata.lock = {
  fingerprint.enable = true;   # pam_fprintd; the host runs fprintd
  gnomeKeyring.enable = true;  # the typed password also unlocks the login keyring
};
```

For Hyprland's start-locked handover, pass `config.programs.strata.lock.command` as `--locked-cmd`. If another locker already answers logind, set `programs.strata.lock.enable = false`. Never run the lock config with plain `quickshell -p` in your own session; it locks it.

## Palette

`Alt+Space` (with `modifier = "ALT"`; the `palette` bind, `programs.strata.binds.palette`) opens one search over projects, windows, desktop apps and system actions, and replaces rofi. It runs `quickshell ipc ... call palette toggle`, so it is an ordinary Hyprland bind. Results are ranked by fuzzy match and frecency (what you pick often and recently floats up). Apps start in their own systemd scope, not strata's. Typing an absolute path (`/...` or `~/...`) offers to open it as a project. Reboot, power off and log out ask for a second Enter; lock and suspend run at once. Escape, a click outside, or losing keyboard focus closes it.

## Comms and research spaces

`Alt+C` and `Alt+R` (`programs.strata.spaces.comms.key` / `research.key`) toggle the special workspaces `special:comms` and `special:research`. While one is shown, `Esc` closes it and returns to where you were (`programs.strata.spaces.escape`). `Esc` is bound in a Hyprland submap (`strata-comms`, `strata-research`), never globally, so it keeps working in every app the rest of the time. strata-core enters the submap when Hyprland reports the space shown and leaves it when the space is hidden, whether by `Esc`, the same key, the palette or a click on another workspace. Every other strata bind is repeated inside the submap, so the palette and the toggles still work; binds you wrote yourself are not, until the space is closed. Without strata-core running, `Esc` does nothing and nothing else changes. `Alt+R` also starts `strata-research.service` first, so a closed browser comes back (`spaces.research.startOnToggle`).

## Projects

```sh
strata project open ~/src/strata   # create or switch to the project, restoring its terminals
strata project list
strata project close               # hide the focused project's windows
strata state --watch               # the state stream the UI draws
```

Each project gets a Hyprland workspace named after its directory. Closing a project hides its windows on a special workspace rather than closing them; opening it brings them back. Alacritty windows on a project's workspace are remembered with their working directory (and, for programs in `programs.strata.terminal.restoreCommands` such as `nvim`, the files they had open; options are never replayed) and started again when the project is opened after a reboot.

## Agents

Claude Code sessions report their state to strata through hooks (read-only for now: nothing is approved from strata yet). With home-manager's `programs.claude-code` enabled, `programs.strata.agents.claudeCode.enable` (on by default then) adds the hooks next to your own; otherwise see [`docs/agents.md`](docs/agents.md) for the snippet.

```sh
strata agent list                  # agents, their state and project
```

## Development

```sh
nix develop          # cargo, rust-analyzer, quickshell, formatter
nix build .#strata-shell && quickshell -p result/share/strata/shell
nix fmt
nix flake check      # packages (with cargo tests), home-manager evaluation (lua + hyprlang), formatting
```

## Documents

- [`docs/design.md`](docs/design.md): the written design (principles, model, architecture, decisions, phases, risks)
- [`docs/protocol.md`](docs/protocol.md): the strata-core socket protocol (JSON-RPC methods, state stream), for the UI, the CLI and hooks
- [`docs/agents.md`](docs/agents.md): agent states, the Claude Code hook mapping, and the adapter interface
- [`docs/design.html`](docs/design.html): the interactive design review, including clickable UI mockups. Open it in a browser.
