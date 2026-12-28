# The NixOS module (#244), evaluated in a minimal NixOS configuration: a
# charge limit becomes UPower's hwdb entry and turns UPower on, and without
# one the module adds nothing for it. polkit (#359) is on by default, with
# its agent-helper socket, and stays off with polkit.enable = false. dconf
# (#418) is always on. Portals (#446): xdg.portal is on by default, with the
# paths home-manager's xdg.portal asserts, gtk, the default route as a config
# package (nothing in /etc/xdg), and no warning or failed assertion of
# NixOS's own; portals.enable = false leaves it off. NIXOS_OZONE_WL (#450)
# is set by default, and not with ozoneWayland.enable = false.
# gnomeKeyring.enable (#444) turns
# gnome-keyring on and starts its secrets component, from the wrapper,
# before the graphical session; without it the module adds neither, and
# with gnome-keyring forced off the configuration is refused. The session (#445) is off by default; on, it
# turns programs.hyprland on and adds a `strata` session whose command execs
# the user's ~/.config/strata/session and fails without it. fwupd (#437)
# is on by default, with its refresh timer; firmware.enable = false
# leaves it off, and a host's own `services.fwupd.enable = false` wins.
# geolocation (#431) is off by default; on, GeoClue whitelists the `strata`
# agent beside nixpkgs' own, without the demo agent, from the static source
# (NixOS's location.*, refused without it) or from Wi-Fi.
# udisks (#435) likewise, with drives.enable and services.udisks2.enable.
# The boot splash is off by default and adds nothing then; on, Plymouth
# runs strata's theme in the palette given, quietly, and with greetd it is
# handed to the session (deactivated, then quit with --retain-splash by
# strata-plymouth-handoff); without greetd neither, and hideConsole alone
# keeps fbcon off tty1.
{
  pkgs,
  nixpkgs,
  nixosModule,
}:
let
  eval = strata: evalWith strata { };
  evalWith =
    strata: extra:
    (nixpkgs.lib.nixosSystem {
      inherit (pkgs.stdenv.hostPlatform) system;
      modules = [
        nixosModule
        {
          boot.loader.grub.enable = false;
          fileSystems."/" = {
            device = "nodev";
            fsType = "tmpfs";
          };
          system.stateVersion = "25.11";
          programs.strata = strata;
        }
        extra
      ];
    }).config;
  limited = eval { chargeLimit = 85; };
  plain = eval { };
  # fwupd's and udisks' own modules turn polkit on, so they go too.
  noPolkit = eval {
    polkit.enable = false;
    firmware.enable = false;
    drives.enable = false;
  };
  noPortals = eval { portals.enable = false; };
  noOzone = eval { ozoneWayland.enable = false; };
  noFirmware = eval { firmware.enable = false; };
  fwupdOff = evalWith { } { services.fwupd.enable = false; };
  # fwupd's module turns udisks on as well, so firmware goes too.
  noDrives = eval {
    drives.enable = false;
    firmware.enable = false;
  };
  udisksOff = evalWith { firmware.enable = false; } { services.udisks2.enable = false; };
  keyring = eval { gnomeKeyring.enable = true; };
  keyringSecrets = keyring.systemd.user.services.gnome-keyring-secrets;
  keyringForcedOff = evalWith { gnomeKeyring.enable = true; } {
    services.gnome.gnome-keyring.enable = nixpkgs.lib.mkForce false;
  };
  session = eval { session.enable = true; };
  providesStrata = p: (p.providedSessions or [ ]) == [ "strata" ];
  sessionPackage =
    pkgs.lib.findFirst providesStrata null
      session.services.displayManager.sessionPackages;
  sessionCommand = session.programs.strata.session.command;
  here = {
    location = {
      latitude = 51.5;
      longitude = -0.1;
    };
  };
  geoStatic = evalWith { geolocation.enable = true; } here;
  geoWifi = evalWith {
    geolocation = {
      enable = true;
      source = "wifi";
    };
  } { };
  geoNowhere = eval { geolocation.enable = true; };
  geoclueConf = c: c.environment.etc."geoclue/geoclue.conf".text;
  greetd = {
    services.greetd = {
      enable = true;
      settings.default_session.command = "true";
    };
  };
  splash = evalWith {
    plymouth = {
      enable = true;
      colors = (import ../theme.nix { inherit (pkgs) lib; }).defaultPalette // {
        base00 = "000000";
      };
    };
  } { };
  splashGreetd = evalWith { plymouth.enable = true; } greetd;
  splashHidden = evalWith {
    plymouth = {
      enable = true;
      hideConsole = true;
      quiet = false;
    };
  } { };
  plainGreetd = evalWith { } greetd;
  splashTheme = pkgs.lib.head splash.boot.plymouth.themePackages;
  has = c: p: pkgs.lib.elem p c.boot.kernelParams;
in
assert limited.services.upower.enable;
assert pkgs.lib.hasInfix "battery:*:*:dmi:*\n CHARGE_LIMIT=75,85\n" limited.services.udev.extraHwdb;
assert plain.services.udev.extraHwdb == "";
assert !plain.services.upower.enable;
assert plain.security.polkit.enable;
assert plain.systemd.sockets ? "polkit-agent-helper";
assert !noPolkit.security.polkit.enable;
assert plain.programs.dconf.enable;
assert plain.xdg.portal.enable;
assert pkgs.lib.elem "/share/xdg-desktop-portal" plain.environment.pathsToLink;
assert pkgs.lib.elem "/share/applications" plain.environment.pathsToLink;
assert pkgs.lib.elem pkgs.xdg-desktop-portal-gtk plain.xdg.portal.extraPortals;
assert plain.xdg.portal.config == { };
assert
  builtins.readFile "${builtins.head plain.xdg.portal.configPackages}/share/xdg-desktop-portal/strata-portals.conf"
  == "[preferred]\ndefault=hyprland;gtk\n";
assert !pkgs.lib.any (pkgs.lib.hasInfix "xdg-desktop-portal") plain.warnings;
assert pkgs.lib.all (a: a.assertion) plain.assertions;
assert !noPortals.xdg.portal.enable;
assert plain.environment.sessionVariables.NIXOS_OZONE_WL == "1";
assert !(noOzone.environment.sessionVariables ? NIXOS_OZONE_WL);
assert plain.services.fwupd.enable;
assert plain.systemd.timers.fwupd-refresh.wantedBy == [ "timers.target" ];
assert !noFirmware.services.fwupd.enable;
assert !fwupdOff.services.fwupd.enable;
assert plain.services.udisks2.enable;
assert !noDrives.services.udisks2.enable;
assert !udisksOff.services.udisks2.enable;
assert keyring.services.gnome.gnome-keyring.enable;
assert
  keyringSecrets.serviceConfig.ExecStart
  == "/run/wrappers/bin/gnome-keyring-daemon --start --components=secrets";
assert keyringSecrets.serviceConfig.Type == "oneshot";
assert keyringSecrets.serviceConfig.RemainAfterExit;
assert keyringSecrets.wantedBy == [ "graphical-session-pre.target" ];
assert keyringSecrets.before == [ "graphical-session.target" ];
assert keyringSecrets.partOf == [ "graphical-session.target" ];
assert keyringSecrets.after == [ "dbus.socket" ];
assert !plain.services.gnome.gnome-keyring.enable;
assert !(plain.systemd.user.services ? "gnome-keyring-secrets");
assert pkgs.lib.any (
  a: !a.assertion && pkgs.lib.hasInfix "programs.strata.gnomeKeyring.enable needs" a.message
) keyringForcedOff.assertions;
assert !plain.programs.hyprland.enable;
assert !pkgs.lib.any providesStrata plain.services.displayManager.sessionPackages;
assert session.programs.hyprland.enable;
assert sessionPackage != null;
# With the portals (#446) and the rest of the module beside it, nothing of
# NixOS's own is refused.
assert pkgs.lib.all (a: a.assertion) session.assertions;
assert !plain.services.geoclue2.enable;
assert geoStatic.services.geoclue2.enable;
assert
  geoStatic.services.geoclue2.whitelistedAgents == [
    "strata"
    "gnome-shell"
    "io.elementary.desktop.agent-geoclue2"
  ];
assert !geoStatic.services.geoclue2.enableDemoAgent;
assert !(geoStatic.systemd.user.services ? "geoclue-agent");
assert pkgs.lib.hasInfix "whitelist=strata;gnome-shell;" (geoclueConf geoStatic);
assert pkgs.lib.hasInfix "[strata]" (geoclueConf geoStatic);
assert geoStatic.services.geoclue2.enableStatic;
assert !geoStatic.services.geoclue2.enableWifi;
assert geoStatic.environment.etc.geolocation.text == "51.500000\n-0.100000\n0\n1000\n";
assert pkgs.lib.all (a: a.assertion) geoStatic.assertions;
assert !geoWifi.services.geoclue2.enableStatic;
assert geoWifi.services.geoclue2.enableWifi;
assert pkgs.lib.all (a: a.assertion) geoWifi.assertions;
assert pkgs.lib.any (
  a: !a.assertion && pkgs.lib.hasInfix "location.latitude and location.longitude" a.message
) geoNowhere.assertions;
assert !plain.boot.plymouth.enable;
assert !has plain "quiet";
assert !has plain "fbcon=vc:2-63";
assert !(plain.systemd.services ? "strata-plymouth-handoff");
assert !(plainGreetd.systemd.services ? "strata-plymouth-handoff");
assert !plainGreetd.services.greetd.greeterManagesPlymouth;
assert plainGreetd.systemd.services.greetd.serviceConfig.Type == "idle";
assert splash.boot.plymouth.enable;
assert splash.boot.plymouth.theme == "strata";
assert has splash "quiet" && has splash "udev.log_level=3";
assert splash.boot.consoleLogLevel == 3;
assert !has splash "fbcon=vc:2-63";
assert !(splash.systemd.services ? "strata-plymouth-handoff");
assert splashGreetd.services.greetd.greeterManagesPlymouth;
assert splashGreetd.systemd.services.greetd.serviceConfig.Type == "simple";
assert pkgs.lib.any (pkgs.lib.hasSuffix "/bin/plymouth deactivate") (
  pkgs.lib.toList splashGreetd.systemd.services.greetd.serviceConfig.ExecStartPre
);
assert pkgs.lib.elem "strata-plymouth-handoff.service" splashGreetd.systemd.services.greetd.wants;
assert pkgs.lib.elem "greetd.service" splashGreetd.systemd.services.strata-plymouth-handoff.after;
assert pkgs.lib.elem "cryptsetup.target" splashGreetd.systemd.services.greetd.after;
assert splashGreetd.systemd.services.strata-plymouth-handoff.before == [ "plymouth-quit.service" ];
assert pkgs.lib.all (a: a.assertion) splashGreetd.assertions;
assert has splashHidden "fbcon=vc:2-63";
assert !has splashHidden "quiet";
pkgs.runCommand "strata-nixos-module" { } ''
  # The splash is in the palette given: its script's background is base00.
  grep -qxF 'strata.background.red = 0.000000;' ${splashTheme}/share/plymouth/themes/strata/strata.script \
    || { echo "the splash ignores plymouth.colors"; head -8 ${splashTheme}/share/plymouth/themes/strata/strata.script; exit 1; }
  handoff=${splashGreetd.systemd.services.strata-plymouth-handoff.serviceConfig.ExecStart}
  grep -q 'plymouth quit --retain-splash' "$handoff" \
    || { echo "the handoff does not quit with --retain-splash"; cat "$handoff"; exit 1; }

  entry=${sessionPackage}/share/wayland-sessions/strata.desktop
  grep -qxF 'Exec=${sessionCommand}' "$entry" \
    || { echo "strata.desktop does not run session.command"; cat "$entry"; exit 1; }
  grep -qxF 'DesktopNames=Hyprland' "$entry" \
    || { echo "strata.desktop lacks DesktopNames"; cat "$entry"; exit 1; }

  # With the user's command in place, the session execs it with its
  # arguments: ~/.config, where home-manager links it, whatever
  # XDG_CONFIG_HOME the display manager has.
  export HOME=$PWD/home
  mkdir -p "$HOME/.config/strata"
  printf '#!/bin/sh\necho "home $*"\n' >"$HOME/.config/strata/session"
  chmod +x "$HOME/.config/strata/session"
  test "$(XDG_CONFIG_HOME=$PWD/xdg ${sessionCommand} a b)" = "home a b" \
    || { echo "session.command does not exec ~/.config/strata/session"; exit 1; }

  # Without it, the login fails: no fallback to an unlocked compositor.
  rm "$HOME/.config/strata/session"
  if ${sessionCommand} 2>err; then
    echo "session.command succeeds without the user's command"; exit 1
  fi
  grep -q 'is missing' err || { echo "no message for a missing command"; cat err; exit 1; }
  touch $out
''
