# strata's NixOS module: the system half of what the home-manager module
# cannot do as the user: the battery's charge limit (#244), polkit for
# strata's authentication agent (#359), dconf (#418), Wayland for nixpkgs'
# Electron and Chromium apps (#450), gnome-keyring's secrets component for
# the lock screen (#444), what the portals need of the system (#446),
# fwupd for the firmware update notices (#437), udisks for removable
# drives (#435), and GeoClue for apps that ask where you are (#431).
#
# GeoClue (geolocation.enable, off by default): strata-core is its agent,
# `strata` (crates/strata-core/src/location), so it joins the whitelist
# (nixpkgs' default list kept) and the demo agent's GTK prompt goes. The
# Location portal asks on strata's Access card; host apps are not asked
# by GeoClue at all, only switched off together. Source "static" (the
# default) is nixpkgs' static source: the NixOS option `location.latitude`
# and `.longitude`, nothing sent anywhere, and every other source off (as
# nixpkgs does). "wifi" sends nearby access points to BeaconDB.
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
# fwupd: strata-core (home-manager's programs.strata.firmware) asks its
# daemon for firmware updates after fwupd's own metadata refresh
# (fwupd-refresh.timer, which NixOS's services.fwupd turns on), and a
# notice's Update runs the system's fwupdmgr in a terminal.
#
# udisks: strata-core (home-manager's programs.strata.drives) follows its
# daemon for removable drives, and mounts, unlocks and ejects them through
# it. polkit lets the active session do that without a password.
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
  options,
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
        agent helper comes with it (`polkit-agent-helper.socket`). fwupd
        (`firmware.enable`) and udisks (`drives.enable`) turn polkit on by
        themselves.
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

    firmware.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      example = false;
      description = ''
        Turn fwupd on (`services.fwupd.enable`, as a default), with its
        metadata refresh timer, for strata's firmware update notices
        (home-manager's `programs.strata.firmware`): one notification per
        new release, whose Update runs `fwupdmgr update` in a terminal.
      '';
    };

    geolocation.enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        GeoClue (`services.geoclue2`), with strata as its agent, so apps
        that ask where you are get an answer. A Flatpak asks through the
        Location portal, on strata's Access card; an unsandboxed app is let
        through by GeoClue without asking (it cannot tell those apps
        apart). The overlay's Location tile, the palette and
        `strata location off` refuse every app at once, and a location in
        use shows in the status line's privacy mark.
      '';
    };

    geolocation.source = lib.mkOption {
      type = lib.types.enum [
        "static"
        "wifi"
      ];
      default = "static";
      description = ''
        Where GeoClue finds you. `"static"`: the NixOS options
        `location.latitude` and `location.longitude`, given to every app
        that asks; nothing is sent anywhere. `"wifi"`: the Wi-Fi networks
        around you are sent to BeaconDB (nixpkgs'
        `services.geoclue2.geoProviderUrl`) for a position, with GeoClue's
        other sources (modem GPS, 3G) where there is hardware.
      '';
    };

    drives.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      example = false;
      description = ''
        Turn udisks on (`services.udisks2.enable`, as a default) for
        strata's removable drives (home-manager's `programs.strata.drives`):
        a notification when a drive is plugged in, with Mount, and Eject
        and Open in terminal in the palette and the shade. fwupd
        (`firmware.enable`) turns udisks on by itself.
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
    (lib.mkIf cfg.firmware.enable {
      services.fwupd.enable = lib.mkDefault true;
    })
    (lib.mkIf cfg.geolocation.enable {
      services.geoclue2 = {
        enable = lib.mkDefault true;
        whitelistedAgents = [ "strata" ] ++ options.services.geoclue2.whitelistedAgents.default;
        enableDemoAgent = lib.mkDefault false;
        # strata-core's own client, for night light and the weather with
        # programs.strata.location = "geoclue": not a system component,
        # so it shows in the privacy mark while it asks.
        appConfig.strata = {
          isAllowed = true;
          isSystem = false;
        };
      };
    })
    (lib.mkIf (cfg.geolocation.enable && cfg.geolocation.source == "static") {
      services.geoclue2 = {
        enableStatic = true;
        staticAltitude = lib.mkDefault 0;
        staticAccuracy = lib.mkDefault 1000;
      };
      assertions = [
        {
          assertion = options.location.latitude.isDefined && options.location.longitude.isDefined;
          message = ''
            programs.strata.geolocation.source = "static" gives apps the
            NixOS options location.latitude and location.longitude: set
            them, or use source = "wifi".
          '';
        }
      ];
    })
    (lib.mkIf cfg.drives.enable {
      services.udisks2.enable = lib.mkDefault true;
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
