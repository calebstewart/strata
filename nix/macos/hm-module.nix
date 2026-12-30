# strata on macOS (#601): the daemon and the agent host as launchd agents, and
# the `strata` command. Imported by ../hm-module.nix, whose options it shares.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  terminal = lib.getName cfg.terminal.package;
  host = cfg.agents.host;
  app = cfg.macos.app;
  spaces = {
    inherit (cfg.spaces) comms research media;
  }
  // cfg.spaces.custom;
  theme = import ../theme.nix { inherit lib; };
  logs = "${config.home.homeDirectory}/Library/Logs";

  # launchd gives its agents a PATH of the system's directories only. git's
  # hooks, and the tools and MCP servers of hosted agents, need the user's.
  inLoginShell =
    argv:
    [
      "/bin/zsh"
      "-lc"
      ''exec "$0" "$@"''
    ]
    ++ argv;

  # The agent host is not one of `launchd.agents`: home-manager restarts those
  # whenever their file changes, which it does with nixpkgs, and that would
  # stop every hosted agent mid-turn. This file names a script instead, whose
  # path never changes. A switch replaces the script, and strata-core restarts
  # the host onto it once no hosted agent is busy (`agentHost.build`;
  # crates/strata-agents/src/upgrade.rs has the label).
  hostLabel = "strata-sidecar";
  hostScript = "${config.xdg.configHome}/strata/agent-host";
  hostPlist = pkgs.writeText "${hostLabel}.plist" (
    lib.generators.toPlist { escape = true; } {
      Label = hostLabel;
      ProgramArguments = inLoginShell [
        "/bin/sh"
        "-c"
        "/bin/wait4path /nix/store && exec ${lib.escapeShellArg hostScript}"
      ];
      KeepAlive = true;
      RunAtLoad = true;
      # Not slowed down like background work: agents build and test.
      ProcessType = "Interactive";
      StandardErrorPath = "${logs}/strata-sidecar.log";
    }
  );
  runHost = cfg.enable && host.enable;
in
{
  options.programs.strata.macos.terminalCommand = lib.mkOption {
    type = with lib.types; nullOr (nonEmptyListOf str);
    default =
      if
        lib.elem terminal [
          "ghostty"
          "ghostty-bin"
        ]
      then
        null
      else
        [
          "/usr/bin/open"
          "-na"
          terminal
          "--args"
          "--working-directory={dir}"
        ];
    defaultText = lib.literalMD ''
      for Ghostty, `null`; else `open -na` with {option}`terminal.package`'s
      name and `--working-directory={dir}`
    '';
    example = [
      "/usr/bin/open"
      "-na"
      "kitty"
      "--args"
      "--directory={dir}"
    ];
    description = ''
      On macOS, the command that opens a project's first terminal. `{dir}` is
      replaced by the project's directory. `null` asks Ghostty for a window by
      AppleScript: `open -na` starts a second Ghostty, which also restores the
      first one's windows. macOS asks once whether strata may control Ghostty.
    '';
  };

  options.programs.strata.macos.app.enable = lib.mkOption {
    type = lib.types.bool;
    default = true;
    description = ''
      Run Strata.app, which draws strata's surfaces on macOS: so far the
      palette of projects, windows, apps, power actions and keep awake, on
      {option}`binds.palette`, the clipboard's history, on
      {option}`binds.clipboard`, a project's agent window, on
      {option}`binds.agent-window`, the inbox of every project's agents, on
      {option}`binds.inbox`, the overlay, while {option}`binds.overlay` is
      held, the cards of timers that rang, and the status
      line.
    '';
  };

  options.programs.strata.macos.statusLine.enable = lib.mkOption {
    type = lib.types.bool;
    default = true;
    description = ''
      Draw Strata.app's status line, 3px along the top of every monitor, and
      use the strip beside a camera housing for the project and the time. With
      {option}`aerospace.enable`, AeroSpace's `gaps.outer.top` is 3 to keep it
      free, unless you set that yourself.
    '';
  };

  options.programs.strata.macos.hideMenuBar = lib.mkOption {
    type = lib.types.bool;
    default = true;
    description = ''
      Have Strata.app hide macOS's menu bar completely, so that not even the
      pointer brings it back. The palette's "Show or hide the menu bar" does.
      It turns on macOS's own auto-hide, which stays on when this is turned
      off again: see System Settings › Menu Bar.
    '';
  };

  options.programs.strata.macos.hideDock = lib.mkOption {
    type = lib.types.bool;
    default = true;
    description = ''
      Have the Dock hide until the pointer reaches its edge, as
      `targets.darwin.defaults."com.apple.dock".autohide`. It applies when the
      Dock next starts: at the next login, or after `killall Dock`.
    '';
  };

  config = lib.mkIf pkgs.stdenv.hostPlatform.isDarwin (
    lib.mkMerge [
      (lib.mkIf cfg.enable {
        home.packages = [ cfg.package ];

        # Claude Code need not be home-manager's for the agent host.
        programs.strata.agents.keepAwake.enable = lib.mkDefault host.enable;

        launchd.agents.strata-core = {
          enable = true;
          config = {
            ProgramArguments = inLoginShell [
              (lib.getExe' cfg.package "strata-core-macos")
              "--config"
              "${(pkgs.formats.json { }).generate "strata-core-macos.json" (
                {
                  aerospace = lib.getExe' cfg.aerospace.package "aerospace";
                  git = lib.getExe config.programs.git.package;
                  agentsKeepAwake = {
                    inherit (cfg.agents.keepAwake) enable maxHours;
                  };
                  # What each one's key opens (./spaces.nix).
                  spaces = lib.mapAttrs (_: space: {
                    apps = lib.optionals space.startOnToggle (map (app: app.appId) (lib.attrValues space.apps));
                  }) (lib.filterAttrs (_: space: space.enable) spaces);
                }
                // lib.optionalAttrs (config.programs.gh.enable or false) {
                  gh = lib.getExe config.programs.gh.package;
                }
                // lib.optionalAttrs (host.claude != null) { inherit (host) claude; }
                // lib.optionalAttrs host.enable { agentHost.build = "${cfg.sidecarPackage}"; }
                // lib.optionalAttrs (cfg.macos.terminalCommand != null) {
                  terminal = cfg.macos.terminalCommand;
                }
              )}"
            ];
            KeepAlive = true;
            RunAtLoad = true;
            StandardErrorPath = "${logs}/strata-core.log";
          };
        };
      })

      (lib.mkIf (cfg.enable && cfg.keymap.enable) {
        programs.strata.binds.palette = lib.mapAttrs (_: lib.mkDefault) {
          # Without the app, only for an AeroSpace command of your own.
          enable = app.enable || cfg.binds.palette.aerospace != null;
          key = "space";
          app = if app.enable then "palette" else null;
        };
        programs.strata.binds.clipboard = lib.mapAttrs (_: lib.mkDefault) {
          enable = app.enable && cfg.clipboard.history || cfg.binds.clipboard.aerospace != null;
          key = "v";
          app = if app.enable && cfg.clipboard.history then "clipboard" else null;
        };
        programs.strata.binds.agent-window = lib.mapAttrs (_: lib.mkDefault) {
          enable = app.enable || cfg.binds.agent-window.aerospace != null;
          key = "a";
          mods = [
            cfg.modifier
            "SHIFT"
          ];
          app = if app.enable then "agents" else null;
        };
        programs.strata.binds.inbox = lib.mapAttrs (_: lib.mkDefault) {
          enable = app.enable || cfg.binds.inbox.aerospace != null;
          key = "a";
          app = if app.enable then "inbox" else null;
        };
        # Held. Beside Alt's hand, and neither AeroSpace nor macOS uses it.
        programs.strata.binds.overlay = lib.mapAttrs (_: lib.mkDefault) {
          enable = app.enable || cfg.binds.overlay.aerospace != null;
          key = "backtick";
          app = if app.enable then "overlay" else null;
        };
      })

      (lib.mkIf (cfg.enable && cfg.macos.hideDock) {
        targets.darwin.defaults."com.apple.dock".autohide = lib.mkDefault true;
      })

      (lib.mkIf (cfg.enable && app.enable) {
        launchd.agents.strata-app = {
          enable = true;
          config = {
            ProgramArguments = [
              "${cfg.appPackage}/Applications/Strata.app/Contents/MacOS/Strata"
              "--config"
              "${(pkgs.formats.json { }).generate "strata-app.json" {
                binds = map (bind: { inherit (bind) app key mods; }) (
                  lib.filter (bind: bind.enable && bind.app != null) (lib.attrValues cfg.binds)
                );
                clipboard = {
                  enabled = cfg.clipboard.history;
                  inherit (cfg.clipboard)
                    maxEntries
                    maxTextBytes
                    maxImageBytes
                    maxTotalBytes
                    excludeSources
                    ;
                  excludeApps = cfg.clipboard.excludeClasses;
                };
                statusLine = cfg.macos.statusLine.enable;
                overlayHoldDelay = cfg.overlay.holdDelay;
                inherit (cfg.macos) hideMenuBar;
                theme = {
                  dark = theme.scheme cfg.colors == "dark";
                  projects = theme.projectColours cfg.colors;
                  inherit (theme.roles cfg.colors)
                    background
                    surface
                    surfaceHigh
                    foreground
                    text2
                    text3
                    muted
                    accent
                    ok
                    warn
                    error
                    notify
                    attention
                    syntaxKeyword
                    syntaxType
                    syntaxFunction
                    syntaxString
                    syntaxConstant
                    syntaxMeta
                    ;
                };
              }}"
            ];
            KeepAlive = true;
            RunAtLoad = true;
            # Not slowed down like background work: it answers keys.
            ProcessType = "Interactive";
            StandardErrorPath = "${logs}/strata-app.log";
          };
        };
      })

      (lib.mkIf runHost {
        home.packages = [ cfg.sidecarPackage ];
        xdg.configFile."strata/agent-host".source = pkgs.writeShellScript "strata-agent-host" ''
          exec ${lib.getExe cfg.sidecarPackage}${
            lib.optionalString (host.claude != null) " --claude ${lib.escapeShellArg host.claude}"
          }
        '';
      })

      {
        # Starts the agent host if it is not running, and never restarts it:
        # a changed plist applies from the next login. Without the host,
        # stops one an earlier generation started.
        home.activation.strataAgentHost = lib.hm.dag.entryAfter [ "linkGeneration" "setupLaunchAgents" ] (
          ''
            strataHost="gui/$UID/${hostLabel}"
            strataHostPlist=${lib.escapeShellArg "${config.home.homeDirectory}/Library/LaunchAgents/${hostLabel}.plist"}
          ''
          + (
            if runHost then
              ''
                if ! cmp -s ${hostPlist} "$strataHostPlist"; then
                  run install -Dm444 -T ${hostPlist} "$strataHostPlist"
                fi
                if ! /bin/launchctl print "$strataHost" >/dev/null 2>&1; then
                  run /bin/launchctl bootstrap "gui/$UID" "$strataHostPlist" ||
                    warnEcho "cannot start strata's agent host; it starts at the next login"
                fi
              ''
            else
              ''
                if [[ -e "$strataHostPlist" ]]; then
                  run /bin/launchctl bootout "$strataHost" ||
                    warnEcho "strata's agent host was not running"
                  run rm -f "$strataHostPlist"
                fi
              ''
          )
        );
      }
    ]
  );
}
