<p align="center"><img src="assets/strata.svg" width="96" height="96" alt="strata logo"></p>

# strata

A calm, gapless Hyprland desktop for terminals, a browser and coding agents.

strata groups everything into **projects**: a git repo with its own workspace, terminals and Claude Code agents. There is no bar, only a 3px colour line along the top. Hold `Super` for the details, and press `Mod+Space` to search everything. Agents work in their own git worktrees and ask for your attention only when they need it.

- **Projects**: one workspace per repo, with terminals restored after a reboot
- **Overlay**: hold `Super` for the clock, volume, brightness, Wi-Fi, Bluetooth and agent status
- **Desktop**: an empty workspace shows the time, weather, agenda, agents, a project's issues and pull requests, projects, system and now playing on your wallpaper
- **Palette**: one search over projects, windows, apps and power actions
- **Notifications**: glass toasts, a notification centre, per-project focus mode (on a timer if you like) and per-app mute rules
- **Agents**: run Claude Code sessions, answer them, review their diffs and merge, all from the desktop
- **Lock and idle**: a PAM and fingerprint lock screen and an idle chain, built in, with a keep-awake switch

> The desktop is for Linux: NixOS with home-manager, Hyprland 0.57 or newer (Lua config), Alacritty, Chromium and Claude Code. Built for a Framework 13 and a Framework Desktop. A [macOS version](https://github.com/calebstewart/strata/issues/601) is being built; so far it has the status line, the overlay and the palette, with projects, windows, apps, power actions, timers and the clipboard's history, and hosts agents.

## Install

Add the flake and enable the home-manager module:

```nix
# flake.nix
inputs.strata = {
  url = "github:calebstewart/strata";
  inputs.nixpkgs.follows = "nixpkgs";
};

# home.nix
{ inputs, ... }: {
  imports = [ inputs.strata.homeModules.default ];

  wayland.windowManager.hyprland.configType = "lua";
  programs.strata.enable = true;

  # Optional: agents. strata's hooks and agent host turn on with Claude Code.
  programs.claude-code.enable = true;
}
```

Switch, then log in to Hyprland: strata starts with the graphical session. On NixOS, strata's module adds a `strata` entry to the display manager, which can also [start locked](docs/usage.md#logging-in) for an autologin. To try it next to your current shell, set `programs.strata.systemd.autostart = false` and run `systemctl --user start strata.target`.

## Keys

| Key | Does |
|---|---|
| hold `Super` | Overlay |
| `Mod+Space` | Palette |
| `Mod+V` | Clipboard history |
| `Mod+N` | Notification centre |
| `Mod+A` / `Mod+Shift+A` | Agent inbox / agent window |
| `Mod+Enter` | Terminal in the current project |
| `Mod+Tab` | Previous project (or leave comms/research) |

`Mod` is Alt by default (`programs.strata.modifier`). The overlay has its own key, Super (`programs.strata.overlay.key`). See the [full key map](docs/usage.md#keys).

## Documentation

Also published at [calebstew.art/strata](https://calebstew.art/strata/).

| | |
|---|---|
| [Usage](docs/usage.md) | First run, keys, overlay, palette, notifications, projects, lock |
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
