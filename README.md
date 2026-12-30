<p align="center"><img src="assets/strata.svg" width="96" height="96" alt="strata logo"></p>

# strata

A calm, gapless desktop for terminals, a browser and coding agents, on Hyprland and on macOS.

strata groups everything into **projects**: a git repo with its own workspace, terminals and Claude Code agents. There is no bar, only a 3px colour line along the top, and one palette searches everything. Agents work in their own git worktrees and ask for your attention only when they need it.

## What you get

**On Linux, a whole Hyprland desktop.** On macOS, projects and agents over the Mac's own desktop, with AeroSpace tiling the windows. The macOS version is [early](docs/install.md#early) and changes often.

| | Linux | macOS |
|---|---|---|
| **Projects**: one workspace per repo | Yes, with terminals restored after a reboot | Yes |
| **Agents**: run Claude Code sessions, answer them, review their diffs and merge | Yes, and from your phone | Yes |
| **Design mode and project intake** | Yes | Yes |
| **Palette**: one search over projects, windows, apps, agents and power actions | Yes, and Wi-Fi, Bluetooth and apps' own commands | Yes |
| **Overlay**: hold a key for the clock, agents and what they spend | Yes, and volume, brightness, Wi-Fi, Bluetooth and more | Yes, with fewer tiles |
| **Clipboard history, timers, spaces, keep awake** | Yes | Yes |
| **Notifications** | Toasts, a notification centre, focus mode per project | Agents send macOS notifications |
| **Desktop**: time, weather, agenda and agents on an empty workspace | Yes | No |
| **Lock and idle**: a PAM and fingerprint lock screen and an idle chain | Yes | macOS's own |

## Install

Add the flake:

```nix
# flake.nix
inputs.strata = {
  url = "github:calebstewart/strata";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

Then enable the home-manager module, which is the same on both systems. [Install](docs/install.md) has each step, the first run and what macOS will ask.

### Linux

NixOS with home-manager, and Hyprland 0.57 or newer (Lua config). Built for a Framework 13 and a Framework Desktop.

```nix
# home.nix
{ inputs, ... }: {
  imports = [ inputs.strata.homeModules.default ];

  wayland.windowManager.hyprland.configType = "lua";
  programs.strata.enable = true;

  # Optional: agents. strata's hooks and agent host turn on with Claude Code.
  programs.claude-code.enable = true;
}
```

Switch, then log in to Hyprland: strata starts with the graphical session.

### macOS

A Mac with Apple silicon and macOS 26 or later, and Nix with home-manager.

```nix
# home.nix
{ inputs, pkgs, ... }: {
  imports = [ inputs.strata.homeModules.default ];

  programs.strata.enable = true;

  # strata installs no terminal on a Mac. Its default is Alacritty.
  programs.strata.terminal.package = pkgs.ghostty-bin;
  home.packages = [ pkgs.ghostty-bin ];

  # Optional: agents. The agent host turns on with Claude Code.
  programs.claude-code.enable = true;
}
```

Switch, then log out and in once. macOS asks for [a few permissions](docs/install.md#what-macos-asks) as strata first needs them.

## Keys

| Key | Does |
|---|---|
| hold `Super` (Linux), hold `` Option+` `` (macOS) | Overlay |
| `Mod+Space` | Palette |
| `Mod+V` | Clipboard history |
| `Mod+A` / `Mod+Shift+A` | Agent inbox / agent window |
| `Mod+Enter` | Terminal in the current project |
| `Mod+Tab` | Previous project (or leave comms/research) |
| `Mod+N` (Linux) | Notification centre |

`Mod` is Alt by default (`programs.strata.modifier`), which is Option on a Mac. See the full key map for [Linux](docs/usage.md#keys) and [macOS](docs/macos.md#keys).

## Documentation

Also published at [calebstew.art/strata](https://calebstew.art/strata/).

| | |
|---|---|
| [Install](docs/install.md) | Linux and macOS: what you need, the flake, the first run |
| [Using strata on Linux](docs/usage.md) | Keys, overlay, palette, notifications, projects, lock |
| [Using strata on macOS](docs/macos.md) | Keys, status line, overlay, palette, projects, logs |
| [Agents](docs/agents.md) | Hosted agents, the agent window, inbox, review, intake, design mode |
| [Configuration](docs/configuration.md) | The `programs.strata` options |
| [Design](docs/design.md) | The decisions behind strata, and what is not built yet |
| [Protocol](docs/protocol.md) | The strata-core socket API |

## Development

```sh
nix develop        # cargo, quickshell, Python with the Agent SDK
nix flake check    # builds and tests, home-manager evaluation, formatting
nix fmt
```
