# strata's part of AeroSpace's config, written into home-manager's
# `programs.aerospace.settings` beside your own: the callback that tells the
# daemon a workspace changed, and strata's keys.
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

  # AeroSpace takes the modifiers in any order; one order here makes two
  # spellings of the same keys the same.
  modifiers = [
    "cmd"
    "ctrl"
    "alt"
    "shift"
  ];
  combo =
    bind: lib.concatStringsSep "-" (lib.filter (m: lib.elem m bind.mods) modifiers ++ [ bind.key ]);

  binds = lib.filter (bind: bind.enable) (lib.attrValues cfg.binds);
  combos = map combo binds;
  duplicates = lib.unique (lib.filter (c: lib.count (other: other == c) combos > 1) combos);

  bindType = lib.types.submodule {
    options = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = "Whether to bind this.";
      };
      mods = lib.mkOption {
        type = lib.types.listOf (lib.types.enum modifiers);
        default = [ cfg.modifier ];
        defaultText = lib.literalExpression "[ config.programs.strata.modifier ]";
        description = "The modifiers held.";
      };
      key = lib.mkOption {
        type = lib.types.str;
        example = "tab";
        description = "The key, as AeroSpace names it.";
      };
      command = lib.mkOption {
        type = with lib.types; either str (listOf str);
        example = "workspace-back-and-forth";
        description = "The AeroSpace command to run, or several in order.";
      };
    };
  };
in
{
  options.programs.strata = {
    aerospace = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = aerospace.enable;
        defaultText = lib.literalExpression "config.programs.aerospace.enable";
        description = ''
          Add strata's callback and {option}`programs.strata.binds` to
          {option}`programs.aerospace.settings`. Your own settings win over
          strata's. AeroSpace drops its built-in keys once it has any config
          file, so with this on, bind the keys you want.

          Without it, strata sees changes made outside it within 5 seconds.
        '';
      };

      package = lib.mkOption {
        type = lib.types.package;
        default =
          if aerospace.enable && aerospace.package != null then aerospace.package else pkgs.aerospace;
        defaultText = lib.literalExpression "config.programs.aerospace.package";
        description = ''
          The package with the `aerospace` command the daemon runs. It should
          be the version of the AeroSpace that is running.
        '';
      };
    };

    modifier = lib.mkOption {
      type = lib.types.enum modifiers;
      default = "alt";
      description = "Modifier strata's own keys use unless a binding says otherwise.";
    };

    binds = lib.mkOption {
      type = lib.types.attrsOf bindType;
      default = { };
      example = lib.literalExpression ''
        {
          previous-project.key = "p";
          notes = {
            key = "n";
            command = "exec-and-forget strata project open ~/notes";
          };
        }
      '';
      description = ''
        strata's keys, by name, so that one can be rebound
        (`binds.previous-project.key = "p"`) or dropped
        (`binds.previous-project.enable = false`). Written into AeroSpace's
        config when {option}`programs.strata.aerospace.enable` is on. A key
        already in {option}`programs.aerospace.settings` keeps its own command.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = cfg.aerospace.enable -> aerospace.enable;
        message = "programs.strata.aerospace.enable writes to programs.aerospace.settings: set programs.aerospace.enable too.";
      }
      {
        assertion = duplicates == [ ];
        message = "programs.strata.binds has more than one binding on: ${lib.concatStringsSep ", " duplicates}.";
      }
    ];

    programs.strata.binds.previous-project = lib.mapAttrs (_: lib.mkDefault) {
      key = "tab";
      command = "exec-and-forget ${strata} project previous";
    };

    programs.aerospace.settings = lib.mkIf cfg.aerospace.enable {
      exec-on-workspace-change = lib.mkDefault [
        strata
        "call"
        "wm.changed"
      ];
      mode.main.binding = lib.listToAttrs (
        map (bind: lib.nameValuePair (combo bind) (lib.mkDefault bind.command)) binds
      );
    };
  };
}
