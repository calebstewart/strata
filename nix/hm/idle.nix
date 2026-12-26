# The idle chain: lock, then screens off, then suspend, through strata's own
# strata-idled (#491), which also owns org.freedesktop.ScreenSaver.
#
# strata owns the lock (lock.nix), so it owns when idling locks too. Locking
# goes through logind (LockSession), which strata-lockd answers;
# strata-lockd also locks before suspend, so idled needs no sleep hook.
# Wayland idle inhibitors are honoured (Hyprland holds the notifications
# back), and so are logind's: an `idle` block holds every step, a `sleep`
# block holds suspend, and a held suspend runs once it is let go.
#
# Keep awake (strata-core's `awake`) is a logind inhibitor like any other:
# `idle` while the session is unlocked, `sleep` while it is locked, so the
# screens go off behind the lock and the machine stays up. idled never asks
# strata-core anything, so the chain runs with strata-core down.
#
# Idle is one of strata's internals, not a piece to swap out: there is no
# switch for it. A `null` timeout skips its step.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  idle = cfg.idle;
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
      [
        hyprctl
        "dispatch"
        "hl.dsp.dpms({ action = \"${action}\" })"
      ]
    else
      [
        hyprctl
        "dispatch"
        "dpms"
        action
      ];

  idleConfig = pkgs.writeText "strata-idle.json" (
    builtins.toJSON {
      inherit (idle)
        lockAfter
        screenOffAfter
        suspendAfter
        suspendCommand
        ;
      screensOff = dpms "off";
      screensOn = dpms "on";
    }
  );

  timeout =
    description:
    lib.mkOption {
      type = lib.types.nullOr lib.types.ints.positive;
      inherit description;
    };
in
{
  imports = [
    (lib.mkRemovedOptionModule [ "programs" "strata" "idle" "enable" ] ''
      strata runs its own idle chain (strata-idled), which also owns
      org.freedesktop.ScreenSaver; it cannot be swapped for hypridle. Set
      programs.strata.idle.lockAfter, screenOffAfter or suspendAfter to null
      to skip a step.
    '')
  ];

  options.programs.strata.idle = {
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
      description = "Command run (through `sh -c`) after {option}`suspendAfter` seconds idle.";
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = !(config.services.hypridle.enable or false);
        message = ''
          programs.strata runs its own idle chain (strata-idled), which owns
          org.freedesktop.ScreenSaver. Turn services.hypridle off: two idle
          daemons would both lock and suspend, and race for that name.
        '';
      }
    ];

    systemd.user.services.strata-idled = {
      Unit = {
        Description = "strata idle chain (lock, screens off, suspend) and org.freedesktop.ScreenSaver";
        Documentation = [ "https://github.com/calebstewart/strata" ];
        PartOf = [ "strata.target" ];
        After = [ "graphical-session.target" ];
        X-Restart-Triggers = [ idleConfig ];
        # Nothing may stop it for good: while it is down nothing locks or
        # suspends on idle.
        StartLimitIntervalSec = 0;
      };
      Service = {
        # READY once its bus names are asked for; the fd store keeps the
        # ScreenSaver callers' inhibitors across a restart (an update).
        Type = "notify";
        NotifyAccess = "main";
        FileDescriptorStoreMax = 64;
        FileDescriptorStorePreserve = "restart";
        ExecStart = "${lib.getExe' cfg.package "strata-idled"} --config ${idleConfig}";
        Restart = "always";
        RestartSec = 1;
        OOMPolicy = "continue";
        ManagedOOMPreference = "avoid";
      };
      Install.WantedBy = [ "strata.target" ];
    };
  };
}
