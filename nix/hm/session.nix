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
      ];
    })

    (lib.mkIf (cfg.enable && cfg.hyprland.enable) {
      xdg.configFile."strata/session".source = cfg.session.command;
    })
  ];
}
