# Home-Manager module: `programs.strata`.
#
# Split by concern so features can be added in parallel without every change
# landing in one file:
#
#   hm/options.nix   every option (the whole surface, in one place)
#   hm/services.nix  packages, theme.json, systemd user units
#   hm/hyprland.nix  compositor settings and the rendering of `binds`
#   hm/spaces.nix    the comms and research spaces (declares its own options)
#   hm/lock.nix      the lock screen and its daemon, and the Hyprland setting
#                    they need
#   hm/session.nix  the session's start command (start-hyprland, started
#                    locked or not) and its link in ~/.config/strata
#   hm/notifications.nix  the focus-mode binding and per-app rules
#   hm/palette.nix   the palette key binding
#   hm/agent-window.nix  the agent window key binding
#   hm/inbox.nix     the agent inbox key binding
#   hm/sysmon.nix    the system monitor key binding
#   hm/agents.nix    the hooks agent CLIs (Claude Code) report through, and
#                    the agent host that runs hosted agents (declares its
#                    own options)
#   hm/design.nix    design mode's viewer: strata-core's command for it and
#                    its window rule (declares its own options)
#   hm/remote.nix    remote access: the Discord bridge's service (declares
#                    its own options)
#   hm/keymap.nix    the keys no single feature owns: windows, columns,
#                    projects, the session (declares its own option)
#   hm/idle.nix      the idle chain: strata-idled, which also owns
#                    org.freedesktop.ScreenSaver (declares its own options)
#   hm/alacritty.nix  Alacritty's colours from the palette
#   hm/theme.nix     the toolkits' theme: GTK, Qt, hyprtoolkit, the cursor and
#                    icons from the palette (declares its own options)
#   hm/share.nix     the screen-share picker: xdph's xdph.conf (declares its
#                    own options)
#   hm/dialogs.nix   Hyprland's dialogs as a strata card: a hyprland-dialog
#                    in the profile (declares its own option)
#   hm/nightlight.nix  night light: hyprsunset's service (declares its own
#                    options)
#   hm/portals.nix   portal routing (xdg.portal, strata-portals.conf,
#                    XDG_CURRENT_DESKTOP) with strata's own backend among
#                    the portals (declares its own options)
#   hm/polkit.nix    the polkit authentication agent: strata-core's
#                    `polkit` config and the check against another agent
#                    (declares its own options)
#   hm/bluetooth.nix the Bluetooth pairing agent: strata-core's `bluetooth`
#                    config and the check against blueman's applet
#                    (declares its own option)
#   hm/network-secrets.nix  NetworkManager's secret agent: strata-core's
#                    `secrets` config (declares its own option)
#   hm/firmware.nix  firmware update notices from fwupd: strata-core's
#                    `firmware` config (declares its own options)
#   hm/drives.nix    removable drives from udisks: strata-core's `drives`
#                    config (declares its own option)
#   hm/wallpaper.nix  the wallpaper: swaybg's service (declares its own
#                    options)
#   hm/ozone.nix     Wayland for Electron apps: ELECTRON_OZONE_PLATFORM_HINT
#                    in the session (declares its own option)
#   hm/media.nix     pausing media on unplug: the WirePlumber unplug guard
#
# All of these configure the Linux desktop, and on any other system only their
# options exist (`onLinux`). The macOS desktop is ./macos, and shares
# hm/options.nix: a configuration for both imports this one module. The options
# it reads are `enable`, `package`, `modifier`, `binds`, `keymap.enable`,
# `terminal.package`, `sidecarPackage`, `appPackage`, `colors`,
# `agents.host.enable`, `agents.host.claude`, `spaces`, and its own `aerospace.*` and `macos.*`.
#
# A feature that needs a key binding contributes it through
# `programs.strata.binds.<name>`, not by writing Hyprland's `bind` itself.
#
# Takes `self` so the package defaults can point at this flake's own outputs.
# flake.nix wraps the result with a `_file` so the options keep a source
# position; the options file is a function too, so it gets its own.
{ self }:
let
  inherit (self.inputs.nixpkgs) lib;

  # The module in `file`, with its `config` only on Linux. The condition is on
  # what it defines, not on the import, which cannot depend on `pkgs`.
  onLinux =
    file:
    let
      module = import file;
    in
    {
      _file = toString file;
      key = toString file;
      imports = [
        (lib.setFunctionArgs (
          args:
          let
            result = module args;
          in
          result
          // lib.optionalAttrs (result ? config) {
            config = lib.mkIf args.pkgs.stdenv.hostPlatform.isLinux result.config;
          }
        ) (lib.functionArgs module // { pkgs = false; }))
      ];
    };
in
{
  imports = [
    {
      _file = "${self}/nix/hm/options.nix";
      imports = [ (import ./hm/options.nix { inherit self; }) ];
    }
    (
      { config, pkgs, ... }:
      {
        assertions = [
          {
            assertion =
              config.programs.strata.enable
              -> (pkgs.stdenv.hostPlatform.isLinux || pkgs.stdenv.hostPlatform.isDarwin);
            message = "programs.strata only runs on Linux and macOS.";
          }
        ];
      }
    )
    ./macos/hm-module.nix
    ./macos/aerospace.nix
    ./macos/keymap.nix
    ./macos/spaces.nix
  ]
  ++ map onLinux [
    ./hm/services.nix
    ./hm/hyprland.nix
    ./hm/spaces.nix
    ./hm/scratch.nix
    ./hm/lock.nix
    ./hm/session.nix
    ./hm/notifications.nix
    ./hm/palette.nix
    ./hm/agent-window.nix
    ./hm/inbox.nix
    ./hm/sysmon.nix
    ./hm/agents.nix
    ./hm/design.nix
    ./hm/remote.nix
    ./hm/keymap.nix
    ./hm/idle.nix
    ./hm/alacritty.nix
    ./hm/theme.nix
    ./hm/share.nix
    ./hm/dialogs.nix
    ./hm/portals.nix
    ./hm/polkit.nix
    ./hm/bluetooth.nix
    ./hm/network-secrets.nix
    ./hm/firmware.nix
    ./hm/drives.nix
    ./hm/nightlight.nix
    ./hm/wallpaper.nix
    ./hm/ozone.nix
    ./hm/media.nix
  ];
}
