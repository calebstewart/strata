# The spaces that belong to no project, each a special workspace: the
# built-in comms (`special:comms`), research (`special:research`) and media
# (`special:media`, off by default), and any the user adds under
# `spaces.custom.<name>`. Every space has the same options (spaceOptions) and
# goes through one code path (`spaces` below), so another space is
# configuration, not code. Declares its own options (they are only read
# here, and keeping them beside the logic keeps this feature out of the
# shared options file that other issues are editing; ../macos/spaces.nix reads
# them on macOS), then contributes, per enabled space:
#
#   - a key binding, through `programs.strata.binds`;
#   - a window rule that sends its classes to the space, in both Hyprland
#     config formats (Lua `hl.window_rule`, hyprlang `windowrule`);
#   - one systemd user unit per app, so the space is filled at every login
#     (at the first unlock when strata's lock is on; see lock.nix), or on
#     the first key press with `startOnToggle`;
#   - `Esc` to return from it (Lua config only).
#
# Esc is one global bind whose callback checks the focused monitor's special
# workspace: for a strata space it closes it, otherwise it returns
# `{ pass_event = true }`, which forwards the key to the focused app. A submap
# was tried first, but while a submap is active every bind outside it stops
# working (workspaces, volume, lock, ...), including the user's own.
#
# Two things stay with one space. A message notification opens comms on its
# app: `comms.classes` reaches strata-core through its config (services.nix),
# which matches notifications against it (crates/strata-core/src/attention/
# comms.rs). Research's Chromium is a unit of its own (its profile, `--class`
# and desktop entry), beside any `research.apps`.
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
  # The options' defaults and texts only: the rest is Linux's alone.
  inherit (pkgs.stdenv.hostPlatform) isDarwin;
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

  builtinNames = [
    "comms"
    "research"
    "media"
  ];

  # Every space, in a fixed order (the built-ins, then custom ones by name):
  # `name` is the special workspace's, `bind` the `programs.strata.binds`
  # entry (a custom space's is prefixed, so `custom.terminal` cannot merge
  # into the keymap's `terminal`), and `extraUnits` the units a space has
  # beside its `apps` (research's browser), by unit name without `.service`.
  spaces =
    map (name: {
      inherit name;
      bind = name;
      cfg = sp.${name};
      extraUnits = lib.optionalAttrs (name == "research" && researchUnitEnabled) {
        ${researchUnit} = mkAppUnit "strata research browser" sp.research.autostart researchCommand { };
      };
    }) builtinNames
    ++ lib.mapAttrsToList (name: space: {
      inherit name;
      bind = "space-${name}";
      cfg = space;
      extraUnits = { };
    }) sp.custom;
  enabled = lib.filter (s: s.cfg.enable) spaces;

  regexOr = classes: "(?i)^(${lib.concatStringsSep "|" classes})$";

  # `silent` keeps the window from opening the special workspace (and stealing
  # focus) when an app starts at login; the bind shows it on demand.
  activeRules = map (s: {
    class = regexOr s.cfg.classes;
    workspace = "special:${s.name}";
  }) (lib.filter (s: s.cfg.classes != [ ]) enabled);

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
  mkAppUnit = description: wantedBy: command: environment: {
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
    }
    // lib.optionalAttrs (environment != { }) {
      # Quoted, so a value may hold spaces; systemd unquotes it.
      Environment = lib.mapAttrsToList (k: v: ''"${lib.escape [ "\\" ''"'' ] "${k}=${v}"}"'') environment;
    };
    Install.WantedBy = lib.optional wantedBy startTarget;
  };

  # The units of a space: one per app, and its extra ones.
  spaceUnits =
    s:
    lib.mapAttrs' (
      name: app:
      lib.nameValuePair (appUnit.service app.appId) (
        mkAppUnit "strata ${s.name}: ${name}" app.autostart app.command app.environment
      )
    ) s.cfg.apps
    // s.extraUnits;

  toggleLua = name: ''hl.dsp.workspace.toggle_special("${name}")'';
  toggleHyprlang = name: "togglespecialworkspace, ${name}";

  # Starts every unit of a space, for `startOnToggle`. By store path: the
  # compositor's environment may not have systemctl. A script, because a
  # unit name's `\x2d` would not survive Hyprland's `sh -c` or a Lua string.
  startScript =
    s:
    toString (
      pkgs.writeShellScript "strata-${s.name}-start" ''
        exec ${pkgs.systemd}/bin/systemctl --user start ${
          lib.escapeShellArgs (map (unit: "${unit}.service") (lib.attrNames (spaceUnits s)))
        }
      ''
    );
  # The desktop entry's: the browser alone, the same script as research's key
  # while research has no other apps.
  startResearch = toString (
    pkgs.writeShellScript "strata-research-start" ''
      exec ${pkgs.systemd}/bin/systemctl --user start ${lib.escapeShellArg "${researchUnit}.service"}
    ''
  );
  startsOnToggle = s: s.cfg.startOnToggle && spaceUnits s != { };

  spaceBind = s: {
    key = s.cfg.key;
    # A closed app is started first, so the space is not empty.
    lua =
      if startsOnToggle s then
        ''
          function()
            hl.dispatch(hl.dsp.exec_cmd("${startScript s}"))
            hl.dispatch(${toggleLua s.name})
          end''
      else
        toggleLua s.name;
    hyprlang = lib.optional (startsOnToggle s) "exec, ${startScript s}" ++ [ (toggleHyprlang s.name) ];
  };

  escapeSpaces = map (s: s.name) (lib.filter (s: s.cfg.escape) enabled);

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
        lib.concatMapStringsSep ", " (name: ''["special:${name}"] = "${name}"'') escapeSpaces
      } }
      local ws = hl.get_active_special_workspace()
      if ws ~= nil and spaces[ws.name] ~= nil then
        hl.dispatch(hl.dsp.workspace.toggle_special(spaces[ws.name]))
        return nil
      end
      return { pass_event = true }
    end'';
  escapeActive = sp.escape && escapeSpaces != [ ];

  researchCommand = lib.escapeShellArgs (
    [
      (lib.getExe sp.research.package)
      "--user-data-dir=${sp.research.dataDir}"
      "--class=${researchClass}"
      "--ozone-platform=wayland"
    ]
    ++ sp.research.extraArgs
  );

  # Checks across spaces. A custom name must not be a built-in's, nor one of
  # strata-core's own special workspaces (`special:strata-hidden-<slug>`,
  # `special:strata-scratch`), nor anything Hyprland or a unit name would
  # read differently.
  badNames = lib.filter (
    name:
    builtins.match "[a-z0-9][a-z0-9-]*" name == null
    || lib.elem name builtinNames
    || lib.hasPrefix "strata-" name
  ) (lib.attrNames sp.custom);
  # Two spaces' apps with one desktop id would be two units of one name.
  appIds = lib.concatMap (
    s:
    lib.mapAttrsToList (_: app: app.appId) s.cfg.apps
    ++ lib.optional (s.name == "research" && researchUnitEnabled) researchId
  ) enabled;
  duplicateOf = list: lib.unique (lib.filter (x: lib.count (y: y == x) list > 1) list);
  # A class in two spaces would go to the first rule's, without a word.
  classesSeen = lib.concatMap (s: lib.unique (map lib.toLower s.cfg.classes)) enabled;

  appType = lib.types.coercedTo lib.types.str (command: { inherit command; }) (
    lib.types.submodule (
      { name, ... }:
      {
        options = {
          command =
            lib.mkOption {
              type = lib.types.str;
              description = "The command that starts the app. Not used on macOS, which opens it by its {option}`appId`.";
            }
            // lib.optionalAttrs isDarwin { default = ""; };
          appId = lib.mkOption {
            type = lib.types.str;
            default = name;
            defaultText = lib.literalMD "the attribute name";
            example = "legcord";
            description = ''
              The app's desktop file id, without `.desktop`. Its unit is
              named after it (`app-<id>.service`, a `-` in the id
              written `\x2d`), so portals and notifications see the app's own
              id. On macOS, the app's bundle identifier
              (`com.tinyspeck.slackmacgap`), which has to be set.
            '';
          };
          autostart = lib.mkOption {
            type = lib.types.bool;
            default = true;
            description = ''
              Start the app at login (with strata's lock on, at the first
              unlock after login, so the login keyring is open). Off, its
              unit is still there, for the space's `startOnToggle`. On macOS
              it starts in the background.
            '';
          };
          environment = lib.mkOption {
            type = lib.types.attrsOf lib.types.str;
            default = { };
            example = {
              NIXOS_OZONE_WL = "1";
            };
            description = "Environment variables set in the app's unit (`Environment=`).";
          };
        };
      }
    )
  );

  # The options every space has. `label` names it in descriptions, and the
  # rest are its defaults.
  spaceOptions =
    {
      label,
      enable,
      key,
      classes ? [ ],
      startOnToggle ? false,
      classesDescription ? "",
      appsExample ? null,
      appsDescription ? "",
    }:
    {
      enable = lib.mkEnableOption label // {
        default = enable;
      };

      key = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = key;
        example = "S";
        description = ''
          Key that toggles the space, with {option}`programs.strata.modifier`.
          `null` binds nothing.
        '';
      };

      classes = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        default = lib.optionals (!isDarwin) classes;
        description = ''
          Window classes (Wayland app_ids) placed in the space, matched
          case-insensitively against the whole class. A class may be in one
          space only.${classesDescription} On macOS these are bundle identifiers
          of apps besides {option}`apps`, whose windows go to the space anyway,
          and there are none by default.
        '';
      };

      apps = lib.mkOption {
        type = lib.types.attrsOf appType;
        default = { };
        example = appsExample;
        description = ''
          Apps of the space, each in its own user unit
          (`app-<appId>.service`), started at login unless its
          `autostart` is off, so the space is restored after a reboot. A
          plain string is the command, with the attribute name as the app's
          desktop id. Windows land in the space through {option}`classes`,
          not through these commands.${appsDescription}
        '';
      };

      startOnToggle = lib.mkOption {
        type = lib.types.bool;
        default = startOnToggle || isDarwin;
        defaultText = lib.literalMD "`${lib.boolToString startOnToggle}`, and `true` on macOS";
        description = ''
          Start the space's units when its key is pressed, so a closed app
          is started again rather than the key showing an empty space.
          Starting a running unit does nothing.
        '';
      };

      escape = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = ''
          `Esc` closes this space, under {option}`programs.strata.spaces.escape`.
          Lua config only, and not on macOS.
        '';
      };
    };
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
        warning says so. Each space can opt out with its own `escape`.
      '';
    };

    comms = spaceOptions {
      label = "the comms space (`special:comms`)";
      enable = true;
      key = "C";
      classes = [
        "signal"
        "vesktop"
        "equibop"
        "legcord"
        "discord"
      ];
      classesDescription = " A message notification from one of them opens comms on its app.";
      appsExample = lib.literalExpression ''
        {
          signal = lib.getExe pkgs.signal-desktop;
          vesktop = lib.getExe pkgs.vesktop;
          discord = {
            command = lib.getExe pkgs.legcord;
            appId = "legcord";
          };
        }
      '';
      appsDescription = " There is no default because Signal is unfree in nixpkgs: the host picks the packages.";
    };

    research =
      spaceOptions {
        label = "the research space (`special:research`)";
        enable = true;
        key = "R";
        classes = [ researchClass ];
        startOnToggle = true;
        classesDescription = " By default the research browser's (`strata-research`, from its `--class`).";
        appsDescription = " The research browser is not one of them: it has options of its own.";
      }
      // {
        startOnToggle = lib.mkOption {
          type = lib.types.bool;
          default = true;
          description = ''
            Start the research browser's unit
            (`app-strata\x2dresearch.service`), and those of
            {option}`apps`, when the key is pressed, so closing the browser
            and pressing the key again does not land in an empty space.
            Starting a running unit does nothing. The unit exists even with
            {option}`autostart` off, so this still works.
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

    media = spaceOptions {
      label = "the media space (`special:media`), with Spotify";
      enable = false;
      key = "S";
      classes = [ "spotify" ];
      startOnToggle = true;
      appsDescription = ''
        By default `spotify`, from `pkgs.spotify` (unfree: allow it, or set
        `apps.spotify.command`), started on the first key press and not at
        login, natively on Wayland (`NIXOS_OZONE_WL=1`, which nixpkgs'
        wrapper reads): under XWayland Spotify names its window only after
        it maps, too late for the window rule.
      '';
    };

    custom = lib.mkOption {
      type = lib.types.attrsOf (
        lib.types.submodule (
          { name, ... }:
          {
            options = spaceOptions {
              label = "the space `special:${name}`";
              enable = true;
              key = null;
            };
          }
        )
      );
      default = { };
      example = lib.literalExpression ''
        {
          notes = {
            key = "B";
            classes = [ "obsidian" ];
            apps.obsidian = lib.getExe pkgs.obsidian;
          };
        }
      '';
      description = ''
        Spaces of your own, each the special workspace `special:<name>`,
        with the same options as the built-in ones. Its key is bound as
        `programs.strata.binds.space-<name>`. A name is lowercase letters,
        digits and `-`, and is not `comms`, `research`, `media` or one
        starting with `strata-`.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    # Media's Spotify, field by field, so a host can change one
    # (`media.apps.spotify.command`) and keep the rest.
    programs.strata.spaces.media.apps.spotify = lib.mkIf sp.media.enable {
      command = lib.mkDefault (lib.getExe pkgs.spotify);
      autostart = lib.mkDefault false;
      environment.NIXOS_OZONE_WL = lib.mkDefault "1";
    };

    assertions = [
      {
        assertion = badNames == [ ];
        message = ''
          programs.strata.spaces.custom: ${lib.concatStringsSep ", " badNames} cannot
          name a space. A name is lowercase letters, digits and `-`, not
          comms, research or media, and not starting with `strata-`.
        '';
      }
      {
        assertion = duplicateOf appIds == [ ];
        message = "programs.strata.spaces: these app ids are in more than one space: ${lib.concatStringsSep ", " (duplicateOf appIds)}.";
      }
      {
        assertion = duplicateOf classesSeen == [ ];
        message = "programs.strata.spaces: these window classes are in more than one space: ${lib.concatStringsSep ", " (duplicateOf classesSeen)}.";
      }
    ];

    programs.strata.binds = lib.mkMerge (
      map (s: {
        ${s.bind} = lib.mkIf (s.cfg.enable && s.cfg.key != null) (spaceBind s);
      }) spaces
      ++ [
        # Lua only: the pass-through needs a callback, which hyprlang cannot
        # express. A rendered hyprlang Escape bind would swallow the key in
        # every app, so it is left out.
        {
          escape = lib.mkIf (escapeActive && isLua && cfg.hyprland.enable) {
            key = "Escape";
            mods = [ ];
            lua = escapeLua;
            # A failing callback must not swallow the key: with auto_consuming
            # Hyprland consumes only when the callback succeeds (`return nil`
            # still consumes, `pass_event` still passes).
            flags = [ "autoConsuming" ];
          };
        }
      ]
    );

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

    systemd.user.services = lib.mkMerge (map spaceUnits enabled);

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
