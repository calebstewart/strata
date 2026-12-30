# AeroSpace, run and configured for strata through home-manager's
# `programs.aerospace`: the callback that tells the daemon a workspace
# changed, the space for the status line, how windows and monitors behave, and
# the keys in `programs.strata.binds` (./keymap.nix has the defaults).
#
# All of it is at `mkDefault`, so a setting or key of your own wins.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  aerospace = config.programs.aerospace;
  strata = lib.getExe' cfg.package "strata";
  # Home has one workspace on each of two monitors. AeroSpace then keeps them,
  # even empty, and moves neither to the other monitor. A third monitor gets
  # the next number by itself.
  assigned = {
    "1" = "main";
    "2" = [
      "secondary"
      "main"
    ];
  };

  # `mods`' names, and AeroSpace's. In one order, so that two spellings of the
  # same keys are the same.
  modifiers = [
    {
      name = "SUPER";
      value = "cmd";
    }
    {
      name = "CTRL";
      value = "ctrl";
    }
    {
      name = "ALT";
      value = "alt";
    }
    {
      name = "SHIFT";
      value = "shift";
    }
  ];
  combo =
    bind:
    let
      held = map lib.toUpper bind.mods;
      key = if lib.stringLength bind.key == 1 then lib.toLower bind.key else bind.key;
    in
    lib.concatStringsSep "-" (
      map (m: m.value) (lib.filter (m: lib.elem m.name held) modifiers) ++ [ key ]
    );

  binds = lib.filter (bind: bind.enable) (
    lib.mapAttrsToList (name: bind: bind // { inherit name; }) cfg.binds
  );
  # Strata.app holds these itself (./hm-module.nix).
  held = lib.filter (bind: bind.app != null) binds;
  written = lib.filter (bind: bind.app == null) binds;
  missing = lib.filter (bind: bind.aerospace == null) written;
  both = lib.filter (bind: bind.aerospace != null) held;
  combos = map combo (if cfg.aerospace.enable then binds else held);
  # AeroSpace takes modifiers in any order.
  sorted = keys: lib.sort lib.lessThan (lib.splitString "-" keys);
  others = map sorted (lib.attrNames (aerospace.settings.mode.main.binding or { }));
  taken = lib.filter (c: lib.elem (sorted c) others) (map combo held);
  names = lib.concatMapStringsSep ", " (bind: bind.name);
  duplicates = lib.unique (lib.filter (c: lib.count (other: other == c) combos > 1) combos);
in
{
  options.programs.strata.aerospace = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        On macOS, run AeroSpace at login ({option}`programs.aerospace`) with
        strata's settings and {option}`programs.strata.binds`. Your own
        {option}`programs.aerospace.settings` win over strata's.

        Turn it off to run and configure AeroSpace yourself. strata's keys are
        then not bound, and strata sees changes made outside it within 5
        seconds.
      '';
    };

    package = lib.mkOption {
      type = lib.types.package;
      default =
        if aerospace.enable && aerospace.package != null then aerospace.package else pkgs.aerospace;
      defaultText = lib.literalExpression "config.programs.aerospace.package";
      description = ''
        On macOS, the package with the `aerospace` command the daemon runs. It
        should be the version of the AeroSpace that is running.
      '';
    };
  };

  config = lib.mkIf (cfg.enable && pkgs.stdenv.hostPlatform.isDarwin) {
    assertions = [
      {
        assertion = cfg.aerospace.enable -> aerospace.enable;
        message = "strata runs AeroSpace, but programs.aerospace.enable is off: turn off programs.strata.aerospace.enable too, or neither.";
      }
      {
        assertion = cfg.aerospace.enable -> missing == [ ];
        message = "These programs.strata.binds have no `aerospace` command, which macOS needs: ${names missing}.";
      }
      {
        assertion = duplicates == [ ];
        message = "programs.strata.binds has more than one binding on: ${lib.concatStringsSep ", " duplicates}.";
      }
      {
        assertion = both == [ ];
        message = "These programs.strata.binds have both `app` and `aerospace`: ${names both}. Set `app = null` to use the AeroSpace command.";
      }
      {
        assertion = cfg.macos.app.enable || held == [ ];
        message = "These programs.strata.binds need Strata.app (programs.strata.macos.app.enable): ${names held}.";
      }
      {
        assertion = aerospace.enable -> taken == [ ];
        message = "Strata.app and programs.aerospace.settings both bind ${lib.concatStringsSep ", " taken}: rebind or drop one (programs.strata.binds).";
      }
    ];

    # Each monitor has its own spaces: AeroSpace works best so, and the status
    # line leaves only the monitor that is in full screen. A click on the
    # desktop does not push tiled windows away.
    targets.darwin.defaults = lib.mkIf cfg.aerospace.enable {
      "com.apple.spaces".spans-displays = lib.mkDefault false;
      "com.apple.WindowManager".EnableStandardClickToShowDesktop = lib.mkDefault false;
    };

    programs.aerospace.enable = lib.mkIf cfg.aerospace.enable (lib.mkDefault true);
    programs.aerospace.launchd.enable = lib.mkIf cfg.aerospace.enable (lib.mkDefault true);
    programs.aerospace.settings = lib.mkIf cfg.aerospace.enable {
      exec-on-workspace-change = lib.mkDefault [
        strata
        "call"
        "wm.changed"
      ];
      # As high as the status line (macos/Sources/StrataKit/StatusLine.swift).
      gaps = lib.mkIf (cfg.macos.app.enable && cfg.macos.statusLine.enable) {
        outer.top = lib.mkDefault 3;
      };
      enable-normalization-flatten-containers = lib.mkDefault true;
      enable-normalization-opposite-orientation-for-nested-containers = lib.mkDefault true;
      default-root-container-layout = lib.mkDefault "tiles";
      # Side by side on a wide monitor, stacked on a tall one.
      default-root-container-orientation = lib.mkDefault "auto";
      # Hiding is per app, and would leave holes: Cmd+H is easily hit.
      automatically-unhide-macos-hidden-apps = lib.mkDefault true;
      on-focused-monitor-changed = lib.mkDefault [ "move-mouse monitor-lazy-center" ];
      workspace-to-monitor-force-assignment = lib.mapAttrs (_: lib.mkDefault) assigned;
      mode.main.binding = lib.listToAttrs (
        map (bind: lib.nameValuePair (combo bind) (lib.mkDefault bind.aerospace)) written
      );
    };
  };
}
