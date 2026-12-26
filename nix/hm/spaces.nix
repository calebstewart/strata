# The two fixed spaces that belong to no project: comms (`special:comms`) and
# research (`special:research`). Declares its own options (they are only read
# here, and keeping them beside the logic keeps this feature out of the shared
# options file that other issues are editing), then contributes:
#
#   - a key binding per space, through `programs.strata.binds`;
#   - window rules that send the apps to the space, in both Hyprland config
#     formats (Lua `hl.window_rule`, hyprlang `windowrule`);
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

  # Unit names after systemd's convention for apps (app-unit.nix), so the app
  # id can be read off each app's cgroup. The research browser's id is its
  # window class, and a desktop entry of that name (below) makes it a real
  # desktop id, which portals require before they take it.
  appUnit = import ./app-unit.nix { inherit lib; };
  researchId = researchClass;
  researchUnit = appUnit.service researchId;
  researchUnitEnabled = sp.research.enable && (sp.research.autostart || sp.research.startOnToggle);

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

  # With strata's lock, apps start at the first unlock (lock.nix), not at
  # login: Signal, Discord and Chromium read the login keyring as they start,
  # and under a start-locked login it is still locked then.
  startTarget = if cfg.lock.enable then "strata-unlocked.target" else "graphical-session.target";

  # A unit per app, in its own cgroup: apps must not live in strata-shell's.
  # They are tied to the graphical session, not strata.target, so stopping
  # strata does not close the user's chat windows.
  mkAppUnit = description: wantedBy: command: {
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

  # By store path: the compositor's environment may not have systemctl. A
  # script, because the unit name's `\x2d` would not survive Hyprland's
  # `sh -c` or a Lua string.
  startResearch = toString (
    pkgs.writeShellScript "strata-research-start" ''
      exec ${pkgs.systemd}/bin/systemctl --user start ${lib.escapeShellArg "${researchUnit}.service"}
    ''
  );

  enabledSpaces = lib.filter (name: sp.${name}.enable) [
    "comms"
    "research"
  ];

  # Without a strata space shown, the key must reach the app untouched
  # (`pass_event`). The callback reads the focused monitor's special
  # workspace, so with two monitors it closes the space under focus only.
  escapeLua = ''
    function()
      ${lib.optionalString (cfg.scratch.enable && cfg.scratch.backend == "panel") ''
        -- The scratch terminal as a panel (hm/scratch.nix) is a layer
        -- surface, not a window: while it is up and holds the keyboard
        -- (not while it fades out), Esc belongs to the terminal, even over
        -- a space. The shell destroys the surface when it hides, so being
        -- listed is being up; `mapped` and `keyboard_interactivity` only
        -- narrow that, and a Hyprland without them still passes Esc on.
        -- Under pcall: one whose get_layers is missing or different keeps
        -- the old behaviour rather than an Esc that errors everywhere.
        local ok, up = pcall(function()
          for _, layer in ipairs(hl.get_layers({ namespace = "strata-scratch" })) do
            if layer.namespace == "strata-scratch" and layer.mapped ~= false and layer.keyboard_interactivity ~= 0 then
              return true
            end
          end
          return false
        end)
        if ok and up then
          return { pass_event = true }
        end
      ''}
      ${lib.optionalString (cfg.scratch.enable && cfg.scratch.backend != "panel") ''
        -- In the scratch terminal (hm/scratch.nix), even over a space,
        -- Esc belongs to the terminal (vim, fzf, a shell's vi mode). Guarded:
        -- a Hyprland without get_active_window keeps the old behaviour
        -- rather than an Esc that errors everywhere.
        local w = hl.get_active_window and hl.get_active_window() or nil
        if w ~= nil and w.class == "${cfg.scratch.class}" then
          return { pass_event = true }
        end
      ''}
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
        type = lib.types.attrsOf (
          lib.types.coercedTo lib.types.str (command: { inherit command; }) (
            lib.types.submodule (
              { name, ... }:
              {
                options = {
                  command = lib.mkOption {
                    type = lib.types.str;
                    description = "The command that starts the app.";
                  };
                  appId = lib.mkOption {
                    type = lib.types.str;
                    default = name;
                    defaultText = lib.literalMD "the attribute name";
                    example = "legcord";
                    description = ''
                      The app's desktop file id, without `.desktop`. Its unit
                      is named after it (`app-strata-<id>.service`, a `-` in
                      the id written `\x2d`), so portals and notifications see
                      the app's own id.
                    '';
                  };
                };
              }
            )
          )
        );
        default = { };
        example = lib.literalExpression ''
          {
            signal = lib.getExe pkgs.signal-desktop;
            vesktop = lib.getExe pkgs.vesktop;
            discord = {
              command = lib.getExe pkgs.legcord;
              appId = "legcord";
            };
          }
        '';
        description = ''
          Apps started at login (with strata's lock on, at the first unlock
          after login, so the login keyring is open), each in its own user unit
          (`app-strata-<appId>.service`), so the space is restored after a
          reboot. A plain string is the command, with the attribute name as
          the app's desktop id. There is no default because Signal is unfree in nixpkgs:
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
          Start the research browser's unit
          (`app-strata-strata\x2dresearch.service`) when the key is pressed, so closing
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
        lua = toggleLua "comms";
        hyprlang = toggleHyprlang "comms";
      };
      research = lib.mkIf sp.research.enable {
        key = sp.research.key;
        # A closed browser is started first, so the space is not empty.
        lua =
          if sp.research.startOnToggle then
            ''
              function()
                hl.dispatch(hl.dsp.exec_cmd("${startResearch}"))
                hl.dispatch(${toggleLua "research"})
              end''
          else
            toggleLua "research";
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
        { window_rule = map luaRule activeRules; }
      else
        { windowrule = map hyprlangRule activeRules; }
    );

    systemd.user.services =
      lib.optionalAttrs sp.comms.enable (
        lib.mapAttrs' (
          name: app:
          lib.nameValuePair (appUnit.service app.appId) (mkAppUnit "strata comms: ${name}" true app.command)
        ) sp.comms.apps
      )
      // lib.optionalAttrs researchUnitEnabled {
        ${researchUnit} = mkAppUnit "strata research browser" sp.research.autostart researchCommand;
      };

    # The research browser's desktop id (researchId). Hidden from menus, and
    # it starts the unit, so it never opens a second browser.
    xdg.desktopEntries = lib.mkIf researchUnitEnabled {
      ${researchId} = {
        name = "Research";
        comment = "strata's research browser";
        exec = startResearch;
        icon = "chromium";
        noDisplay = true;
      };
    };
  };
}
