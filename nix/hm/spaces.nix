# The two fixed spaces that belong to no project: comms (`special:comms`) and
# research (`special:research`). Declares its own options (they are only read
# here, and keeping them beside the logic keeps this feature out of the shared
# options file that other issues are editing), then contributes:
#
#   - a key binding per space, through `programs.strata.binds`;
#   - window rules that send the apps to the space, in both Hyprland config
#     formats (Lua `hl.window_rule`, hyprlang `windowrule`);
#   - a workspace rule per space giving its slide direction (`animation`);
#   - one systemd user unit per app, so the spaces are filled at every login
#     (at the first unlock when strata's lock is on; see lock.nix).
#   - `Esc` to return from a space (Lua config only).
#
# Esc is one global bind whose callback checks the focused monitor's special
# workspace: for a strata space it closes it, otherwise it returns
# `{ pass_event = true }`, which forwards the key to the focused app. A submap
# was tried first, but while a submap is active every bind outside it stops
# working (workspaces, volume, lock, ...), including the user's own.
#
# A message notification opens comms on its app: `comms.classes` reaches
# strata-core through its config (services.nix), which matches notifications
# against it (crates/strata-core/src/attention/comms.rs).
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

  # The spaces' own slide direction (`spaces.animation`). Hyprland starts a
  # special workspace's in-animation as if moving left and its out-animation
  # as if moving right (CMonitor::setSpecialWorkspace), so with a plain
  # `slide` a space enters from the right edge and leaves by the same edge,
  # and on a switch the two cross there. A direction in the style
  # (`slide right`) holds for both: enter from the right, leave to the
  # left, so a switch reads as one push. Hyprland reads the style once, as
  # the workspace is created, so it cannot be changed for a switch alone.
  spaceWorkspaces = map (rule: rule.workspace) activeRules;
  luaWorkspaceRule = workspace: {
    inherit workspace;
    animation = sp.animation;
  };
  hyprlangWorkspaceRule = workspace: "${workspace}, animation:${sp.animation}";

  # With strata's lock, apps start at the first unlock (lock.nix), not at
  # login: Signal, Discord and Chromium read the login keyring as they start,
  # and under a start-locked login it is still locked then.
  startTarget = if cfg.lock.enable then "strata-unlocked.target" else "graphical-session.target";

  # A unit per app, in its own cgroup: apps must not live in strata-shell's.
  # They are tied to the graphical session, not strata.target, so stopping
  # strata does not close the user's chat windows.
  appUnit = description: wantedBy: command: {
    Unit = {
      Description = description;
      After = lib.unique [
        "graphical-session.target"
        startTarget
      ];
      PartOf = [ "graphical-session.target" ];
    };
    Service = {
      ExecStart = command;
      Restart = "no";
    };
    Install.WantedBy = lib.optional wantedBy startTarget;
  };

  toggleLua = name: ''hl.dsp.workspace.toggle_special("${name}")'';
  toggleHyprlang = name: "togglespecialworkspace, ${name}";

  # By store path: the compositor's environment may not have systemctl.
  startResearch = "${pkgs.systemd}/bin/systemctl --user start strata-research.service";

  enabledSpaces = lib.filter (name: sp.${name}.enable) [
    "comms"
    "research"
  ];

  # Without a strata space shown, the key must reach the app untouched
  # (`pass_event`). The callback reads the focused monitor's special
  # workspace, so with two monitors it closes the space under focus only.
  escapeLua = ''
    function()
      local spaces = { ${
        lib.concatMapStringsSep ", " (name: ''["special:${name}"] = "${name}"'') enabledSpaces
      } }
      local ws = hl.get_active_special_workspace()
      if ws ~= nil and spaces[ws.name] ~= nil then
        hl.dispatch(hl.dsp.workspace.toggle_special(spaces[ws.name]))
        return nil
      end
      return { pass_event = true }
    end'';

  # Shows `name`, or hides it when it is the shown one. A plain toggle from
  # one space to another makes Hyprland swap them in one step
  # (CMonitor::setSpecialWorkspace): the outgoing space's out-animation
  # starts on the same frame as the incoming one's in-animation, under the
  # incoming windows, so it looks like it vanished. Closing the shown space
  # first and opening `name` a moment later lets each animation be seen.
  # Only strata spaces on the focused monitor are closed this way; any other
  # special workspace is swapped as before. `before` runs first in every case
  # (research starts its browser there).
  switchLua = name: before: ''
    function()
      ${lib.optionalString (before != "") "${before}\n  "}local spaces = { ${
        lib.concatMapStringsSep ", " (other: ''["special:${other}"] = "${other}"'') enabledSpaces
      } }
      local ws = hl.get_active_special_workspace()
      if ws ~= nil and spaces[ws.name] ~= nil and spaces[ws.name] ~= "${name}" then
        hl.dispatch(hl.dsp.workspace.toggle_special(spaces[ws.name]))
        hl.timer(function()
          hl.dispatch(${toggleLua name})
        end, { timeout = ${toString sp.switchDelay}, type = "oneshot" })
        return nil
      end
      hl.dispatch(${toggleLua name})
    end'';
  escapeActive = sp.escape && enabledSpaces != [ ];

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
    escape = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        `Esc` closes the shown space and returns to where you were. It is one
        global bind that closes a strata space when one is shown on the
        focused monitor and otherwise passes the key to the focused app. Lua
        config only: with `configType = "hyprlang"` it is not bound and a
        warning says so.
      '';
    };

    switchDelay = lib.mkOption {
      type = lib.types.ints.positive;
      default = 50;
      description = ''
        Milliseconds between closing the shown space and opening the other
        when you switch straight from one space to the other, so the outgoing
        space's animation plays before the incoming one covers it. Lua config
        only: hyprlang swaps the two in one step.
      '';
    };

    animation = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = "slide right";
      example = "slidevert bottom";
      description = ''
        Animation style of the spaces' workspaces, as a Hyprland workspace
        rule. Only the style is set: speed and curve stay those of your
        `specialWorkspace` (or `workspaces`) animation. The default enters
        from the right and leaves to the left, so switching from one space
        to the other reads as one push rather than both crossing the same
        edge; closing a space also leaves to the left. `null` sets no rule,
        and the spaces use your own style.
      '';
    };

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
          Commands started at login (with strata's lock on, at the first unlock
          after login, so the login keyring is open), each in its own user unit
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

      startOnToggle = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = ''
          Start `strata-research.service` when the key is pressed, so closing
          the browser and pressing the key again does not land in an empty
          space. Starting a running unit does nothing. The unit exists even
          with {option}`autostart` off, so this still works.
        '';
      };

      package = lib.mkOption {
        type = lib.types.package;
        default =
          let
            chromium = config.programs.chromium;
          in
          if chromium.enable && (chromium.finalPackage or null) != null then
            chromium.finalPackage
          else
            pkgs.chromium;
        defaultText = lib.literalExpression ''
          if config.programs.chromium.enable then config.programs.chromium.finalPackage else pkgs.chromium
        '';
        description = ''
          Chromium build for the research browser. By default the one
          {option}`programs.chromium` configures, with its
          `commandLineArgs` (and Widevine, if its package has it), so the
          research browser is the same build as your everyday one.
        '';
      };

      dataDir = lib.mkOption {
        type = lib.types.str;
        default = "${config.xdg.dataHome}/strata/research-chromium";
        defaultText = lib.literalExpression ''"''${config.xdg.dataHome}/strata/research-chromium"'';
        example = lib.literalExpression ''"''${config.xdg.configHome}/chromium"'';
        description = ''
          Chromium's `--user-data-dir`: by default a profile of its own,
          outside the store, kept across reboots, with its own history,
          logins and extensions.

          Set it to Chromium's default profile directory
          (`''${config.xdg.configHome}/chromium`) to make the research
          browser your everyday Chromium, with your history and
          {option}`programs.chromium.extensions`. Chromium runs one process
          per profile directory, and that process is the research browser,
          so then every Chromium window opens in `special:research`,
          including links opened from other apps. A Chromium started from
          that directory before the research one (without strata's
          `--class`) takes the research browser's place, and its windows
          are not placed in research until it is restarted.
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
        description = "Start the research browser at login (at the first unlock with strata's lock on).";
      };
    };
  };

  config = lib.mkIf cfg.enable {
    programs.strata.binds = {
      comms = lib.mkIf sp.comms.enable {
        key = sp.comms.key;
        lua = switchLua "comms" "";
        hyprlang = toggleHyprlang "comms";
      };
      research = lib.mkIf sp.research.enable {
        key = sp.research.key;
        # A closed browser is started first, so the space is not empty.
        lua = switchLua "research" (
          lib.optionalString sp.research.startOnToggle ''hl.dispatch(hl.dsp.exec_cmd("${startResearch}"))''
        );
        # No callbacks in hyprlang: switching between spaces is the one-step
        # swap, without the outgoing space's animation.
        hyprlang = lib.optional sp.research.startOnToggle "exec, ${startResearch}" ++ [
          (toggleHyprlang "research")
        ];
      };
    };

    # Lua only: the pass-through needs a callback, which hyprlang cannot
    # express. A rendered hyprlang Escape bind would swallow the key in every
    # app, so it is left out.
    programs.strata.binds.escape = lib.mkIf (escapeActive && isLua && cfg.hyprland.enable) {
      key = "Escape";
      mods = [ ];
      lua = escapeLua;
      # A failing callback must not swallow the key: with auto_consuming Hyprland
      # consumes only when the callback succeeds (`return nil` still consumes,
      # `pass_event` still passes).
      flags = [ "autoConsuming" ];
    };

    warnings = lib.optional (escapeActive && cfg.hyprland.enable && !isLua) ''
      programs.strata.spaces.escape: Esc-to-close needs the Lua Hyprland
      config (wayland.windowManager.hyprland.configType = "lua"); with
      hyprlang nothing is bound to Esc.
    '';

    wayland.windowManager.hyprland.settings = lib.mkIf cfg.hyprland.enable (
      if isLua then
        {
          window_rule = map luaRule activeRules;
          workspace_rule = lib.optionals (sp.animation != null) (map luaWorkspaceRule spaceWorkspaces);
        }
      else
        {
          windowrule = map hyprlangRule activeRules;
          workspace = lib.optionals (sp.animation != null) (map hyprlangWorkspaceRule spaceWorkspaces);
        }
    );

    systemd.user.services =
      lib.optionalAttrs sp.comms.enable (
        lib.mapAttrs' (
          name: command:
          lib.nameValuePair "strata-comms-${name}" (appUnit "strata comms: ${name}" true command)
        ) sp.comms.apps
      )
      // lib.optionalAttrs (sp.research.enable && (sp.research.autostart || sp.research.startOnToggle)) {
        strata-research = appUnit "strata research browser" sp.research.autostart researchCommand;
      };
  };
}
