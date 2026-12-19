# strata

A tiling desktop environment for Hyprland, built around three things: **terminals, browser views and agents**.

Strata organizes everything into **projects**. A project is a git repo together with its terminals, browser tabs and coding agents. There's no permanent bar. Status is shown by a 3px colour-only line, with full detail when you hold Alt. Agents are managed the way windows are: they have states, they ask for your attention when blocked, and they can be approved, reviewed, merged or discarded.

> Status: early phase 1. The flake and home-manager module work; the daemon, CLI and UI are placeholders.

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

The module installs `strata-core` (daemon) and `strata` (CLI), runs them and the Quickshell UI as systemd user units under `strata.target`, writes `~/.config/strata/theme.json`, and adds strata's settings (no gaps, 1px borders, layout, border colours) to home-manager's Hyprland config in either `lua` or `hyprlang` format.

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

## Development

```sh
nix develop          # cargo, rust-analyzer, quickshell, formatter
nix build .#strata-shell && quickshell -p result/share/strata/shell
nix fmt
nix flake check      # packages, home-manager evaluation (lua + hyprlang), formatting
```

## Documents

- [`docs/design.md`](docs/design.md): the written design (principles, model, architecture, decisions, phases, risks)
- [`docs/design.html`](docs/design.html): the interactive design review, including clickable UI mockups. Open it in a browser.
