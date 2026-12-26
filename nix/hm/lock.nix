# The lock screen: strata-lock.service (its own Quickshell instance) and
# strata-lockd.service (logind -> lock screen), both under strata.target,
# strata-unlocked.target (reached at the first unlock), and the one Hyprland
# setting the lock depends on.
#
# Why two units and not a lock in the main shell: the session must never
# unlock because something crashed, and the smaller the process holding the
# lock, the less there is to crash. ext-session-lock already guarantees a dead
# lock client leaves the session locked; these units make sure a new one comes
# back and takes the lock over.
{
  lib,
  config,
  pkgs,
  ...
}@args:
let
  cfg = config.programs.strata;
  # home-manager as a NixOS module passes the system's config as osConfig
  # (a specialArg); standalone it is absent, and nothing is known (#348).
  osConfig = args.osConfig or null;
  lockCfg = cfg.lock;
  hyprland = config.wayland.windowManager.hyprland;
  isLua = (hyprland.configType or "hyprlang") == "lua";

  lockConfig = "${
    lockCfg.package.override {
      themePalette = cfg.palette;
      uiScale = cfg.ui.scale;
      uiFonts = lib.mapAttrs (_: font: font.family) cfg.fonts;
      uiReducedMotion = cfg.ui.reducedMotion;
      fingerprintPamModule =
        if lockCfg.fingerprint.enable then
          "${lockCfg.fingerprint.package}/lib/security/pam_fprintd.so"
        else
          null;
      keyringPamModule =
        if lockCfg.gnomeKeyring.enable then
          "${lockCfg.gnomeKeyring.package}/lib/security/pam_gnome_keyring.so"
        else
          null;
      systemStatus = lockCfg.systemStatus.enable;
      desktopFade = lockCfg.desktopFade.enable;
      lockAgenda = if lockCfg.agenda.enable then lockCfg.agenda.show else "off";
    }
  }/share/strata/lock";

  quickshell = lib.getExe' cfg.quickshellPackage "quickshell";

  # Starts the lock screen, in safe mode (STRATA_LOCK_SAFE=1: no footer
  # status, no gradient; LockConfig.safeMode) when this is its 4th start or
  # more within a minute. Then a native crash in one of those parts cannot
  # keep the lock restarting with nothing to type into while the session
  # stays locked. The starts are kept, one unix time a line, in the runtime
  # directory.
  lockStart = pkgs.writeShellScript "strata-lock-start" ''
    starts="''${XDG_RUNTIME_DIR:?}/strata/lock-starts"
    ${lib.getExe' pkgs.coreutils "mkdir"} -p "''${starts%/*}"
    now=$EPOCHSECONDS
    recent=()
    if [[ -r $starts ]]; then
      while read -r t; do
        [[ $t =~ ^[0-9]+$ ]] && (( now - t < 60 )) && recent+=("$t")
      done <"$starts"
    fi
    recent+=("$now")
    printf '%s\n' "''${recent[@]}" >"$starts"
    if (( ''${#recent[@]} > 3 )); then
      echo "strata-lock: ''${#recent[@]} starts within a minute: starting without the footer status and the gradient" >&2
      export STRATA_LOCK_SAFE=1
    fi
    exec ${quickshell} -p ${lockConfig}
  '';
  lockd = lib.getExe' cfg.package "strata-lockd";
  lockdArgs = "--quickshell ${quickshell} --config ${lockConfig}";

  # Restoring a lock is what lets a restarted lock screen take over from a
  # crashed one. Without it Hyprland treats the new lock as a protocol error
  # and kills the client, so the session would sit on Hyprland's "lock screen
  # crashed" screen until fixed from a TTY.
  hyprSettings.misc = {
    allow_session_lock_restore = lib.mkDefault true;
  }
  # The desktop fade needs Hyprland to draw the workspaces under the lock.
  # It is on for the whole session: see the option's warning.
  // lib.optionalAttrs lockCfg.desktopFade.enable {
    session_lock_xray = lib.mkDefault true;
  };

  # A dead lock screen must always come back, however often it dies: while
  # it is down the session is locked with nothing to unlock it. So no start
  # rate limit, and restart on any exit.
  alwaysRestart = {
    Unit.StartLimitIntervalSec = 0;
    Service = {
      Restart = "always";
      RestartSec = 1;
      # Nor may an OOM kill of one of its processes stop it (systemd's
      # default OOMPolicy). The oomd preference is a hint (hm/agents.nix).
      OOMPolicy = "continue";
      ManagedOOMPreference = "avoid";
    };
  };
in
{
  config = lib.mkMerge [
    {
      # Shared with hm/keymap.nix, whose volume and brightness keys call the
      # lock screen's `osd` target too (#276). Set unconditionally, like
      # strataShellConfig (services.nix); lazy, so nothing is built unless
      # read.
      _module.args.strataLockConfig = lockConfig;

      # Defined even with the lock off, so reading it never fails evaluation;
      # nothing runs unless something calls it.
      programs.strata.lock.command = "${pkgs.writeShellScript "strata-lock-session" ''
        exec ${lockd} lock ${lockdArgs} "$@"
      ''}";
    }

    (lib.mkIf (cfg.enable && lockCfg.enable) {
      # pam_gnome_keyring needs the system's daemon, with its secrets
      # component already up when the first password is typed (#444). Only
      # strata's NixOS option is known to start it, so anything else warns,
      # a system that runs gnome-keyring without it included.
      warnings =
        lib.optional
          (
            lockCfg.gnomeKeyring.enable
            && osConfig != null
            && !(osConfig.programs.strata.gnomeKeyring.enable or false)
          )
          ''
            programs.strata.lock.gnomeKeyring.enable is on, but
            programs.strata.gnomeKeyring.enable is not set in the NixOS
            configuration (strata's NixOS module). It turns gnome-keyring on
            and starts its secrets component before the session; without that
            component the first unlock after login is refused as if the
            password were wrong.
          '';

      systemd.user.services.strata-lock = lib.recursiveUpdate alwaysRestart {
        Unit = {
          Description = "strata lock screen";
          PartOf = [ "strata.target" ];
          After = [ "graphical-session.target" ];
          # A new palette or PAM stack is a new store path. Restarting while
          # locked is safe: the session stays locked and strata-lockd locks
          # the new instance again.
          X-Restart-Triggers = [ lockConfig ];
        };
        Service.ExecStart = "${lockStart}";
        Install.WantedBy = [ "strata.target" ];
      };

      systemd.user.services.strata-lockd = lib.recursiveUpdate alwaysRestart {
        Unit = {
          Description = "strata lock daemon (logind to lock screen)";
          PartOf = [ "strata.target" ];
          After = [
            "graphical-session.target"
            "strata-lock.service"
          ];
          Wants = [ "strata-lock.service" ];
          X-Restart-Triggers = [ lockConfig ];
        };
        Service.ExecStart = lib.concatStringsSep " " (
          [
            "${lockd} daemon ${lockdArgs}"
            "--unlocked-unit strata-unlocked.target"
          ]
          # Keyring state only matters when there is a fingerprint to refuse.
          ++ lib.optional (lockCfg.gnomeKeyring.enable && lockCfg.fingerprint.enable) "--keyring"
          # Only with the keyring PAM module: the password must unlock it again.
          ++ lib.optional (
            lockCfg.gnomeKeyring.enable && lockCfg.gnomeKeyring.lockOnSleep
          ) "--keyring-lock-on-sleep"
        );
        Install.WantedBy = [ "strata.target" ];
      };

      # Started by strata-lockd the first time the session is unlocked: after
      # the password at a start-locked login, or a few seconds after a login
      # that comes up unlocked. Apps that read secrets at startup (the comms
      # and research spaces) hang off it, so they do not find the login
      # keyring locked and leave an unlock prompt behind the lock screen.
      # PartOf the graphical session, so the next login waits again.
      systemd.user.targets.strata-unlocked.Unit = {
        Description = "strata session unlocked since login";
        Documentation = [ "https://github.com/calebstewart/strata" ];
        After = [ "graphical-session.target" ];
        PartOf = [ "graphical-session.target" ];
      };
    })

    (lib.mkIf (cfg.enable && lockCfg.enable && cfg.hyprland.enable) {
      wayland.windowManager.hyprland.settings =
        if isLua then { config = hyprSettings; } else hyprSettings;
    })
  ];
}
