# strata's NixOS module: the system half of what the home-manager module
# cannot do as the user: the battery's charge limit (#244), polkit for
# strata's authentication agent (#359), dconf (#418), Wayland for nixpkgs'
# Electron and Chromium apps (#450), gnome-keyring's secrets component for
# the lock screen (#444), and what the portals need of the system (#446).
#
# Portals: the routing and the backends are the home's (nix/hm/portals.nix).
# What home-manager's xdg.portal needs of the system, as a NixOS module with
# useUserPackages, is /share/xdg-desktop-portal and /share/applications
# linked into the per-user profile (it asserts both). NixOS's
# xdg.portal.enable links them, so this turns it on. That option in turn
# asserts a backend and warns without a config: hence gtk, which strata
# installs in the home anyway, and the home's default route again as a
# config package (share/xdg-desktop-portal/strata-portals.conf, a data
# directory, which the frontend reads last). Not xdg.portal.config.strata:
# the frontend reads one conf per directory, so a strata-portals.conf in
# /etc/xdg would hide the routes a system keeps there under `common` or
# `hyprland`, which the home's file falls through to. In the data directory
# it stands in only for Hyprland's own conf, which says the same.
# programs.hyprland sets all of this too, with xdph.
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
# NIXOS_OZONE_WL=1 has nixpkgs' Electron and Chromium wrappers pass the
# Ozone Wayland flags when there is a Wayland display; without it those
# apps run under XWayland, blurry at a fractional scale. The home-manager
# module sets ELECTRON_OZONE_PLATFORM_HINT for Electron apps from elsewhere.
#
# gnome-keyring: the lock screen hands the typed password to
# pam_gnome_keyring (home-manager's programs.strata.lock.gnomeKeyring). The
# daemon PAM starts at login (`gnome-keyring-daemon --login`) owns no bus
# name, and its secrets component only comes up when something first asks
# for org.freedesktop.secrets. An unlock that comes before that is refused
# ("the password for the login keyring was invalid"), which at the lock
# screen reads as a wrong password: the first unlock after an autologin
# that starts locked. So a oneshot starts the secrets component before the
# graphical session. `--start` hands off to the daemon PAM started and
# exits; with the bus name owned, D-Bus activation never starts a second
# daemon. It runs the wrapper (cap_ipc_lock), which exists only with
# services.gnome.gnome-keyring: hence the assertion. A NixOS user unit, so
# it is in every user's session.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
in
{
  options.programs.strata = {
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

    portals.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      example = false;
      description = ''
        Turn on the system's side of the portals (`xdg.portal.enable`, as a
        default, with xdg-desktop-portal-gtk): it links
        `/share/xdg-desktop-portal` and `/share/applications` into the
        profiles, which home-manager's `xdg.portal` needs when home-manager
        is a NixOS module with `useUserPackages`. The routing and strata's
        backend are home-manager's `programs.strata.portals`.
      '';
    };

    ozoneWayland.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      example = false;
      description = ''
        Have nixpkgs' Electron and Chromium apps use Wayland instead of
        XWayland: sets `NIXOS_OZONE_WL=1` in the session
        (`environment.sessionVariables`, as a default), which their
        wrappers read. Applies from the next login.
      '';
    };

    gnomeKeyring.enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      example = true;
      description = ''
        Run gnome-keyring for strata's lock screen: turn it on
        (`services.gnome.gnome-keyring.enable`, as a default) and start its
        secrets component before the graphical session
        (`gnome-keyring-secrets.service`, a user unit). Turn this on with
        home-manager's `programs.strata.lock.gnomeKeyring.enable`: without
        the secrets component, the first unlock after an autologin that
        starts locked is refused as if the password were wrong.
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
    }
    (lib.mkIf cfg.polkit.enable {
      security.polkit.enable = lib.mkDefault true;
    })
    (lib.mkIf cfg.portals.enable {
      xdg.portal = {
        enable = lib.mkDefault true;
        extraPortals = [ pkgs.xdg-desktop-portal-gtk ];
        # mkDefault, as programs.hyprland's is: the two merge, and a list
        # of the system's own replaces both.
        configPackages = lib.mkDefault [
          (pkgs.writeTextDir "share/xdg-desktop-portal/strata-portals.conf" ''
            [preferred]
            default=hyprland;gtk
          '')
        ];
      };
    })
    (lib.mkIf cfg.ozoneWayland.enable {
      environment.sessionVariables.NIXOS_OZONE_WL = lib.mkDefault "1";
    })
    (lib.mkIf cfg.gnomeKeyring.enable {
      services.gnome.gnome-keyring.enable = lib.mkDefault true;
      assertions = [
        {
          assertion = config.services.gnome.gnome-keyring.enable;
          message = ''
            programs.strata.gnomeKeyring.enable needs
            services.gnome.gnome-keyring.enable, which provides the
            gnome-keyring-daemon wrapper it starts. Turn that back on, or
            programs.strata.gnomeKeyring.enable off.
          '';
        }
      ];
      systemd.user.services.gnome-keyring-secrets = {
        description = "gnome-keyring's secrets component, for strata's lock screen";
        wantedBy = [ "graphical-session-pre.target" ];
        before = [ "graphical-session.target" ];
        # Stopped with the session, so the next login in the same user
        # manager (lingering, or another session still open) runs it again:
        # PAM starts a new daemon then, without the component.
        partOf = [ "graphical-session.target" ];
        after = [ "dbus.socket" ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
          ExecStart = "${config.security.wrapperDir}/gnome-keyring-daemon --start --components=secrets";
        };
      };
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
