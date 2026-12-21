# The idle chain: lock, then screen off, then suspend, through hypridle.
#
# strata owns the lock (lock.nix), so it owns when idling locks too. Locking
# goes through logind (`loginctl lock-session`), which strata-lockd answers;
# strata-lockd also locks before suspend, so hypridle needs no sleep hook.
# Idle inhibitors are honoured, so a playing video keeps the screen awake.
#
# Keep awake (strata-core's `awake`) holds a logind idle inhibitor while the
# session is unlocked. While it is locked it holds none, so the screens go off
# as usual, and the suspend listener's condition (`strata awake check`, which
# exits 1 while keep awake is on and 0 on any error) keeps the machine up. Its
# retry suspends within a minute of keep awake running out behind the lock.
{
  lib,
  config,
  ...
}:
let
  cfg = config.programs.strata;
  idle = cfg.idle;
  strata = lib.getExe' cfg.package "strata";
  hyprland = config.wayland.windowManager.hyprland;
  isLua = (hyprland.configType or "hyprlang") == "lua";

  hyprctl =
    if hyprland.enable && hyprland.package != null then
      lib.getExe' hyprland.package "hyprctl"
    else
      "hyprctl";
  # Hyprland's request socket takes dispatchers in the config's own language.
  dpms =
    action:
    if isLua then
      "${hyprctl} dispatch 'hl.dsp.dpms({ action = \"${action}\" })'"
    else
      "${hyprctl} dispatch dpms ${action}";

  timeout =
    description:
    lib.mkOption {
      type = lib.types.nullOr lib.types.ints.positive;
      inherit description;
    };
in
{
  options.programs.strata.idle = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Lock, turn the screens off and suspend after a while idle, through
        hypridle. Turn this off to configure `services.hypridle` yourself.
      '';
    };

    lockAfter = timeout "Seconds idle before the session locks, or `null` to never lock on idle." // {
      default = 180;
    };

    screenOffAfter =
      timeout "Seconds idle before the screens turn off, or `null` to leave them on."
      // {
        default = 300;
      };

    suspendAfter = timeout "Seconds idle before the machine suspends, or `null` to never suspend." // {
      default = 600;
    };

    suspendCommand = lib.mkOption {
      type = lib.types.str;
      default = "systemctl suspend";
      example = "systemctl suspend-then-hibernate";
      description = "Command run after {option}`suspendAfter` seconds idle.";
    };
  };

  config = lib.mkIf (cfg.enable && idle.enable) {
    services.hypridle = {
      enable = true;
      settings = {
        general = {
          ignore_dbus_inhibit = lib.mkDefault false;
          ignore_systemd_inhibit = lib.mkDefault false;
          after_sleep_cmd = lib.mkDefault (dpms "on");
        };
        listener = lib.mkDefault (
          lib.optional (idle.lockAfter != null) {
            timeout = idle.lockAfter;
            on-timeout = "loginctl lock-session";
          }
          ++ lib.optional (idle.screenOffAfter != null) {
            timeout = idle.screenOffAfter;
            on-timeout = dpms "off";
            on-resume = dpms "on";
          }
          ++ lib.optional (idle.suspendAfter != null) {
            timeout = idle.suspendAfter;
            on-timeout = idle.suspendCommand;
            condition_cmd = "${strata} awake check";
            condition_retry = 60;
          }
        );
      };
    };
  };
}
