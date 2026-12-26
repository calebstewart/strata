# strata's NixOS module: the system half of what the home-manager module
# cannot do as the user: the battery's charge limit (#244), polkit for
# strata's authentication agent (#359), and dconf (#418).
#
# dconf is on, not as a default: the home-manager module writes dconf keys
# (the sound theme, for libcanberra apps), and home-manager's activation
# fails without the dconf service. As GNOME's and Plasma's modules do, the
# desktop brings it; turning it off takes a mkForce.
#
# The agent itself is the user's (home-manager's programs.strata.polkit);
# what it needs of the system is polkit, which this turns on. With polkit
# 126 and later, NixOS runs polkit's agent helper from
# polkit-agent-helper.socket (on whenever polkit is), so nothing is setuid
# for it; older polkit needs the setuid polkit-agent-helper-1 instead.
#
# The limit is UPower's: strata-core turns it on and off over the system bus
# (EnableChargeThreshold, allowed for the active session by UPower's own
# polkit policy), and upowerd, as root, writes charge_control_end_threshold.
# The value comes from UPower's hwdb (CHARGE_LIMIT, 70,80 by default); this
# sets another in /etc/udev/hwdb.d/99-local.hwdb, which comes after UPower's
# 60-upower-battery.hwdb and so wins for the same match. The start threshold
# (only some batteries have one) stays 10 below the end, as in UPower's
# default.
#
# The session (#445): a `strata` entry for a display manager or a greetd
# autologin. What starts the session is the user's: home-manager's
# programs.strata.session.command, a store path of their generation, which
# the home-manager module links at ~/.config/strata/session. The entry runs
# `strata-session`, which execs that link (literally ~/.config: a display
# manager's XDG_CONFIG_HOME need not be the one home-manager wrote to).
# Without it the login fails,
# rather than starting a plain Hyprland: under an autologin meant to start
# locked, that would be an open desktop. nixpkgs' own Hyprland entry stays
# as the way in. programs.hyprland brings what the session needs of the
# system (portals with xdph, graphics, xwayland); the compositor that runs
# is the one the user's command names.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;

  strataSession = pkgs.writeShellScript "strata-session" ''
    session="$HOME/.config/strata/session"
    if [ -x "$session" ]; then
      exec "$session" "$@"
    fi
    echo "strata-session: $session is missing: enable programs.strata and Hyprland in this user's home-manager configuration" >&2
    exit 1
  '';

  # DesktopNames is what a display manager puts in XDG_CURRENT_DESKTOP.
  # Hyprland's own value: strata sets its `strata:Hyprland` in the session
  # itself, with its portal routing (hm/portals.nix), and with that off
  # Hyprland warns about any other value.
  sessionPackage =
    pkgs.runCommand "strata-session"
      {
        passthru.providedSessions = [ "strata" ];
        desktop = ''
          [Desktop Entry]
          Name=strata
          Comment=Hyprland with the strata desktop
          Exec=${strataSession}
          Type=Application
          DesktopNames=Hyprland
        '';
        passAsFile = [ "desktop" ];
      }
      ''
        install -Dm644 "$desktopPath" "$out/share/wayland-sessions/strata.desktop"
      '';
in
{
  options.programs.strata = {
    session.enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      example = true;
      description = ''
        Add a `strata` session for display managers
        (`services.displayManager.sessionPackages`; name it with
        `services.displayManager.defaultSession = "strata"`, or run
        {option}`programs.strata.session.command` from greetd), and turn
        `programs.hyprland.enable` on for what the session needs of the
        system. The session runs the user's own start command, which
        home-manager's `programs.strata` links at
        `~/.config/strata/session`; a user without it cannot log in to this
        session. Not a UWSM session: `programs.hyprland.withUWSM` does not
        change it.
      '';
    };

    session.command = lib.mkOption {
      type = lib.types.str;
      readOnly = true;
      description = ''
        The command the `strata` session runs: it execs the user's
        `~/.config/strata/session`, and fails if there is none. A single
        store path, for a greetd `initial_session` (autologin). Set by the
        module; read it, do not set it.
      '';
    };

    polkit.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      example = false;
      description = ''
        Turn polkit on (`security.polkit.enable`, as a default) for strata's
        authentication agent, which home-manager's
        `programs.strata.polkit.enable` registers in the session. polkit's
        agent helper comes with it (`polkit-agent-helper.socket`).
      '';
    };

    chargeLimit = lib.mkOption {
      type = lib.types.nullOr (lib.types.ints.between 20 100);
      default = null;
      example = 80;
      description = ''
        The percentage the battery stops charging at while the charge limit
        is on (the shade's Charge limit tile, or the palette, turns it on
        and off; UPower remembers which). null leaves UPower's own value,
        80%. Needs a battery with `charge_control_end_threshold` and UPower
        1.90 or later. Applies once udev re-reads the battery: after a
        reboot, or `udevadm trigger -s power_supply` and a restart of
        upower.service.
      '';
    };
  };

  config = lib.mkMerge [
    {
      programs.dconf.enable = true;
      programs.strata.session.command = "${strataSession}";
    }
    (lib.mkIf cfg.session.enable {
      programs.hyprland.enable = true;
      services.displayManager.sessionPackages = [ sessionPackage ];
    })
    (lib.mkIf cfg.polkit.enable {
      security.polkit.enable = lib.mkDefault true;
    })
    (lib.mkIf (cfg.chargeLimit != null) {
      services.upower.enable = lib.mkDefault true;
      services.udev.extraHwdb = ''
        battery:*:*:dmi:*
         CHARGE_LIMIT=${toString (cfg.chargeLimit - 10)},${toString cfg.chargeLimit}
      '';
    })
  ];
}
