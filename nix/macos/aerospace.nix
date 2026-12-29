# strata's part of AeroSpace's config, written into home-manager's
# `programs.aerospace.settings` beside your own: the callback that tells the
# daemon a workspace changed, the space for the status line, and strata's keys.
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
      default = aerospace.enable;
      defaultText = lib.literalExpression "config.programs.aerospace.enable";
      description = ''
        On macOS, add strata's callback and {option}`programs.strata.binds` to
        {option}`programs.aerospace.settings`. Your own settings win over
        strata's. AeroSpace's built-in keys are gone once its config has any,
        so with this on, bind the ones you want.

        Without it, strata sees changes made outside it within 5 seconds.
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
        message = "programs.strata.aerospace.enable writes to programs.aerospace.settings: set programs.aerospace.enable too.";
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

    programs.strata.binds = lib.mkIf cfg.keymap.enable {
      previous-project = lib.mapAttrs (_: lib.mkDefault) {
        key = "tab";
        aerospace = "exec-and-forget ${strata} project previous";
      };
    };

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
      mode.main.binding = lib.listToAttrs (
        map (bind: lib.nameValuePair (combo bind) (lib.mkDefault bind.aerospace)) written
      );
    };
  };
}
