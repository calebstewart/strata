# The two fixed spaces that belong to no project: comms (`special:comms`) and
# research (`special:research`). Declares its own options (they are only read
# here, and keeping them beside the logic keeps this feature out of the shared
# options file that other issues are editing), then contributes:
#
#   - a key binding per space, through `programs.strata.binds`;
#   - window rules that send the apps to the space, in both Hyprland config
#     formats (Lua `hl.window_rule`, hyprlang `windowrule`);
#   - one systemd user unit per app, so the spaces are filled at every login.
#
# Not here yet: `Esc` to return from a space (it needs a submap that is only
# active while a space is open; a global Escape bind would break every app)
# and "a message notification opens comms on that conversation" (needs the
# notification server, #5). Both are follow-ups.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  sp = cfg.spaces;
  hyprland = config.wayland.windowManager.hyprland;
  isLua = (hyprland.configType or "hyprlang") == "lua";

  # The window class Chromium gets from `--class`. Chromium honours it for the
  # Wayland app_id of normal browser windows (`switches::kWmClass` in
  # chrome/browser/shell_integration_linux.cc), and a window rule matches the
  # app_id, so this is the reliable handle on the research browser.
  researchClass = "strata-research";

  regexOr = classes: "(?i)^(${lib.concatStringsSep "|" classes})$";

  # `silent` keeps the window from opening the special workspace (and stealing
  # focus) when an app starts at login; the bind shows it on demand.
  rules = [
    {
      class = regexOr sp.comms.classes;
      workspace = "special:comms";
    }
    {
      class = "^${researchClass}$";
      workspace = "special:research";
    }
  ];
  activeRules =
    lib.optional sp.comms.enable (lib.elemAt rules 0)
    ++ lib.optional sp.research.enable (lib.elemAt rules 1);

  luaRule = rule: {
    match.class = rule.class;
    workspace = "${rule.workspace} silent";
  };
  hyprlangRule = rule: "workspace ${rule.workspace} silent, match:class ${rule.class}";

  # A unit per app, in its own cgroup: apps must not live in strata-shell's.
  # They are tied to the graphical session, not strata.target, so stopping
  # strata does not close the user's chat windows.
  appUnit = description: command: {
    Unit = {
      Description = description;
      After = [ "graphical-session.target" ];
      PartOf = [ "graphical-session.target" ];
    };
    Service = {
      ExecStart = command;
      Restart = "no";
    };
    Install.WantedBy = [ "graphical-session.target" ];
  };

  researchCommand = lib.escapeShellArgs (
    [
      (lib.getExe sp.research.package)
      "--user-data-dir=${sp.research.dataDir}"
      "--class=${researchClass}"
      "--ozone-platform=wayland"
    ]
    ++ sp.research.extraArgs
  );
in
{
  options.programs.strata.spaces = {
    comms = {
      enable = lib.mkEnableOption "the comms space (`special:comms`)" // {
        default = true;
      };

      key = lib.mkOption {
        type = lib.types.str;
        default = "C";
        description = "Key that toggles comms, with {option}`programs.strata.modifier`.";
      };

      classes = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        default = [
          "signal"
          "vesktop"
          "equibop"
          "legcord"
          "discord"
        ];
        description = ''
          Window classes (Wayland app_ids) placed in comms, matched
          case-insensitively against the whole class.
        '';
      };

      apps = lib.mkOption {
        type = lib.types.attrsOf lib.types.str;
        default = { };
        example = lib.literalExpression ''
          {
            signal = lib.getExe pkgs.signal-desktop;
            discord = lib.getExe pkgs.vesktop;
          }
        '';
        description = ''
          Commands started at login, each in its own user unit
          (`strata-comms-<name>.service`), so the space is restored after a
          reboot. There is no default because Signal is unfree in nixpkgs:
          the host picks the packages. Windows land in comms through
          {option}`classes`, not through these commands.
        '';
      };
    };

    research = {
      enable = lib.mkEnableOption "the research space (`special:research`)" // {
        default = true;
      };

      key = lib.mkOption {
        type = lib.types.str;
        default = "R";
        description = "Key that toggles research, with {option}`programs.strata.modifier`.";
      };

      package = lib.mkOption {
        type = lib.types.package;
        default = pkgs.chromium;
        defaultText = lib.literalExpression "pkgs.chromium";
        description = "Chromium build for the research browser.";
      };

      dataDir = lib.mkOption {
        type = lib.types.str;
        default = "${config.xdg.dataHome}/strata/research-chromium";
        defaultText = lib.literalExpression ''"''${config.xdg.dataHome}/strata/research-chromium"'';
        description = ''
          Chromium's `--user-data-dir`: a profile of its own, outside the
          store, kept across reboots.
        '';
      };

      extraArgs = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        default = [ "--restore-last-session" ];
        description = "Further Chromium command-line arguments.";
      };

      autostart = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = "Start the research browser with the graphical session.";
      };
    };
  };

  config = lib.mkIf cfg.enable {
    programs.strata.binds = {
      comms = lib.mkIf sp.comms.enable {
        key = sp.comms.key;
        lua = ''hl.dsp.workspace.toggle_special("comms")'';
        hyprlang = "togglespecialworkspace, comms";
      };
      research = lib.mkIf sp.research.enable {
        key = sp.research.key;
        lua = ''hl.dsp.workspace.toggle_special("research")'';
        hyprlang = "togglespecialworkspace, research";
      };
    };

    wayland.windowManager.hyprland.settings = lib.mkIf cfg.hyprland.enable (
      if isLua then
        { window_rule = map luaRule activeRules; }
      else
        { windowrule = map hyprlangRule activeRules; }
    );

    systemd.user.services =
      lib.optionalAttrs sp.comms.enable (
        lib.mapAttrs' (
          name: command: lib.nameValuePair "strata-comms-${name}" (appUnit "strata comms: ${name}" command)
        ) sp.comms.apps
      )
      // lib.optionalAttrs (sp.research.enable && sp.research.autostart) {
        strata-research = appUnit "strata research browser" researchCommand;
      };
  };
}
