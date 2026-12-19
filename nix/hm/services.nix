# The packages, theme file and systemd user units: strata.target with the
# daemon and the Quickshell UI under it.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  theme = import ../theme.nix { inherit lib; };

  # The shell config with this home's palette and scale baked into Theme.qml.
  shellConfig = "${
    cfg.shellPackage.override {
      themePalette = cfg.palette;
      uiScale = cfg.ui.scale;
    }
  }/share/strata/shell";
in
{
  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = pkgs.stdenv.hostPlatform.isLinux;
        message = "programs.strata only runs on Linux.";
      }
      {
        assertion = theme.missingSlots cfg.palette == [ ];
        message = "programs.strata.palette is missing ${lib.concatStringsSep ", " (theme.missingSlots cfg.palette)}.";
      }
    ];

    home.packages = [ cfg.package ];

    xdg.configFile."strata/theme.json".text = theme.mkThemeJson {
      inherit (cfg) palette;
      inherit (cfg.ui) scale;
    };

    systemd.user.targets.strata = {
      Unit = {
        Description = "strata desktop";
        Documentation = [ "https://github.com/calebstewart/strata" ];
        BindsTo = [ "graphical-session.target" ];
        After = [ "graphical-session.target" ];
      };
      Install.WantedBy = lib.optional cfg.systemd.autostart "graphical-session.target";
    };

    systemd.user.services.strata-core = {
      Unit = {
        Description = "strata desktop daemon";
        PartOf = [ "strata.target" ];
        After = [ "graphical-session.target" ];
      };
      Service = {
        ExecStart = lib.getExe' cfg.package "strata-core";
        Restart = "on-failure";
      };
      Install.WantedBy = [ "strata.target" ];
    };

    systemd.user.services.strata-shell = {
      Unit = {
        Description = "strata Quickshell UI";
        PartOf = [ "strata.target" ];
        After = [
          "graphical-session.target"
          "strata-core.service"
        ];
        Wants = [ "strata-core.service" ];
        # A new palette or scale is a new store path, so a switch
        # restarts the shell.
        X-Restart-Triggers = [ shellConfig ];
      };
      Service = {
        ExecStart = "${lib.getExe' cfg.quickshellPackage "quickshell"} -p ${shellConfig}";
        Restart = "on-failure";

        # Restarting the UI must not kill what it launched. Quickshell
        # leaves spawned processes in its own cgroup, and systemd's default
        # KillMode=control-group would SIGTERM all of them (caelestia hit
        # exactly this with Chromium). The palette (#8) should also start
        # apps in their own scopes; this is the safety net.
        KillMode = "process";
      };
      Install.WantedBy = [ "strata.target" ];
    };
  };
}
