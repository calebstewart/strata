# The session's start command (#445): `programs.strata.session.command`, and
# its link at ~/.config/strata/session.
#
# Hyprland runs through its watchdog, start-hyprland (0.55 and later), which
# restarts a crashed compositor in safe mode and locked. `--path` is the
# binary start-hyprland execs, so it names the compositor this configuration
# was generated for, whatever `Hyprland` is on PATH.
#
# Started locked, it is `--locked-cmd`, never `--locked`. Both force the lock
# at init, but only `--locked-cmd` names the client allowed to take that lock
# over, and starts it. (strata's misc:allow_session_lock_restore, hm/lock.nix,
# lifts the same check for the whole session; this keeps the handover
# independent of it.)
#
# The command is a store path that changes with every generation, so a
# system's session file cannot name it. The link is the fixed path it can:
# the `strata-session` of strata's NixOS module (nix/nixos-module.nix) execs
# it. In ~/.config, not the profile's bin: where the profile is depends on
# how home-manager is installed, and a greetd autologin has no PATH for it.
# Literally ~/.config, whatever xdg.configHome is: the system's script runs
# before the session's environment is there, so it cannot ask where that is.
#
# Started locked, the lock screen has to come up: it is a unit of
# strata.target, which home-manager's Hyprland systemd integration starts
# through graphical-session.target. Without either the session would stay
# locked with nothing to unlock it, so that fails evaluation.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  hyprland = config.wayland.windowManager.hyprland;

  # With `package = null` home-manager leaves Hyprland to the system: its
  # start-hyprland, from PATH, finds its own Hyprland.
  start =
    if hyprland.package != null then
      "${lib.getExe' hyprland.package "start-hyprland"} --path ${lib.getExe' hyprland.package "Hyprland"}"
    else
      "start-hyprland";
  # start-hyprland came with Hyprland 0.55. A warning, as for the config
  # format (hm/hyprland.nix): the command is of no use with an older one,
  # but the rest of strata may be.
  noWatchdog = hyprland.package != null && lib.versionOlder (lib.getVersion hyprland.package) "0.55";
  locked = lib.optionalString cfg.session.startLocked " --locked-cmd ${cfg.lock.command}";
in
{
  config = lib.mkMerge [
    {
      # Defined even with strata off, as lock.command is, so reading it never
      # fails evaluation.
      programs.strata.session.command = "${pkgs.writeShellScript "strata-session" ''
        exec ${start} --${locked} "$@"
      ''}";
    }

    (lib.mkIf cfg.enable {
      assertions = [
        {
          assertion = cfg.session.startLocked -> cfg.lock.enable;
          message = ''
            programs.strata.session.startLocked needs strata's lock screen
            (programs.strata.lock.enable): without it Hyprland would start
            locked with nothing to unlock it.
          '';
        }
        {
          assertion =
            cfg.session.startLocked -> (cfg.systemd.autostart && hyprland.enable && hyprland.systemd.enable);
          message = ''
            programs.strata.session.startLocked needs the lock screen to
            start with the session: programs.strata.systemd.autostart, and
            home-manager's Hyprland with its systemd integration
            (wayland.windowManager.hyprland.enable and .systemd.enable).
            Without them Hyprland would start locked and the lock screen
            would never come up.
          '';
        }
      ];
    })

    (lib.mkIf (cfg.enable && cfg.hyprland.enable) {
      warnings = lib.optional noWatchdog ''
        programs.strata: programs.strata.session.command (and
        ~/.config/strata/session, which the `strata` login session runs)
        needs start-hyprland, which Hyprland ${lib.getVersion hyprland.package} does not have: it
        came with Hyprland 0.55.
      '';

      home.file.".config/strata/session".source = cfg.session.command;
    })
  ];
}
