# Install

strata comes as a flake with one home-manager module, `homeModules.default`, for both systems:

- [Linux](#linux): a whole Hyprland desktop.
- [macOS](#macos): projects, agents and a palette over the Mac's own desktop. It is [early](#early).

Add the flake to yours:

```nix
# flake.nix
inputs.strata = {
  url = "github:calebstewart/strata";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

## Linux

You need NixOS with home-manager, and Hyprland 0.57 or newer. strata uses Alacritty, Chromium and Claude Code by default.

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

Without `configType = "lua"`, the module warns that Hyprland ignores the config it writes.

To try strata next to your current shell, set `programs.strata.systemd.autostart = false` and run `systemctl --user start strata.target`.

### First run on Linux

After a home-manager switch, log in to Hyprland. On NixOS, strata's own module adds a `strata` entry to the display manager: see [Logging in](usage.md#logging-in). `strata.target` starts with the graphical session and runs four services: `strata-core` (the daemon), the shell, the lock screen and, with Claude Code enabled, the agent host.

```sh
strata ping                     # is strata-core up?
strata project open ~/src/app   # create the project and switch to it
```

Press `Mod+Enter` for a terminal in the project, `Mod+Space` for the palette, and hold `Super` to see the overlay. `Mod` is Alt.

If something is missing, look in the logs: `journalctl --user -u strata-core` for the daemon and `-u strata-shell` for the UI.

Next: [Using strata on Linux](usage.md), [Agents](agents.md) and [every option](configuration.md).

## macOS

You need:

- A Mac with Apple silicon and macOS 26 or later.
- Nix with home-manager. Neither Xcode nor Apple's Command Line Tools are needed to build strata.
- A terminal. strata does not install one. The default is Alacritty; Ghostty gets its windows from the copy that already runs.

```nix
# home.nix
{ inputs, pkgs, ... }: {
  imports = [ inputs.strata.homeModules.default ];

  programs.strata = {
    enable = true;
    terminal.package = pkgs.ghostty-bin;
  };
  home.packages = [ pkgs.ghostty-bin ];

  # Optional: agents. The agent host turns on with Claude Code.
  programs.claude-code.enable = true;
}
```

If you installed Claude Code some other way, set `programs.strata.agents.host.enable = true` instead. `claude` has to be on the `PATH` of your login shell.

strata also changes how the Mac looks and works. Each of these can be turned off:

| strata | Option |
|---|---|
| Runs AeroSpace at login, with strata's settings and keys. It tiles your windows | `aerospace.enable` |
| Hides the menu bar | `macos.hideMenuBar` |
| Has the Dock hide until the pointer reaches its edge | `macos.hideDock` |
| Has each monitor keep its own spaces, and turns off showing the desktop at a click on it | part of `aerospace.enable` |

### What macOS asks

macOS asks before it lets an app do some things, each at the first time it is needed:

| When | Allow | If you refuse |
|---|---|---|
| AeroSpace starts | Accessibility, for AeroSpace | It cannot move windows, which projects depend on |
| strata opens a Ghostty window | Controlling Ghostty | Projects open without a terminal. Other terminals need no permission |
| An agent needs you, or fails | Notifications from Strata | It still shows in the status line and the inbox |
| You copy something | Strata pasting from other apps | There is no clipboard history, and the palette says so |
| You restart, shut down or log out from the palette | Strata controlling loginwindow | Use the Apple menu |

All of them are in System Settings, most under Privacy & Security.

### First run on macOS

After a home-manager switch, log out and in once: the Dock and the monitors' own spaces change only then.

```sh
strata ping                     # is the daemon up?
strata project open ~/src/app   # create the project and switch to it
```

A project with no windows opens a terminal in its directory. `Mod` is Option:

- `Mod+Space` opens the palette. Raycast has the same key until you change it.
- `Mod+Shift+A` opens the project's agent window, and `Mod+A` the inbox of every agent.
- Hold `` Mod+` `` for the overlay.

If something is missing, look in the [logs](macos.md#logs).

Next: [Using strata on macOS](macos.md), [Agents on macOS](agents.md#on-macos) and [its options](configuration.md#macos).

### Early

The macOS version is new, from December 2026, and was built for one Mac with two external monitors. It changes often. Two things it relies on can break it:

- **AeroSpace** is in beta, and moves every window strata does.
- **Hiding the menu bar** uses a private macOS call. If an update of macOS breaks that, the bar shows when the pointer reaches the top edge.

What is done and what is planned is in [#601](https://github.com/calebstewart/strata/issues/601).
