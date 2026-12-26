# The NixOS module (#244), evaluated in a minimal NixOS configuration: a
# charge limit becomes UPower's hwdb entry and turns UPower on, and without
# one the module adds nothing for it. polkit (#359) is on by default, with
# its agent-helper socket, and stays off with polkit.enable = false. dconf
# (#418) is always on. NIXOS_OZONE_WL (#450) is set by default, and not
# with ozoneWayland.enable = false. gnomeKeyring.enable (#444) turns
# gnome-keyring on and starts its secrets component, from the wrapper,
# before the graphical session; without it the module adds neither, and
# with gnome-keyring forced off the configuration is refused.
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
  noPolkit = eval { polkit.enable = false; };
  noOzone = eval { ozoneWayland.enable = false; };
  keyring = eval { gnomeKeyring.enable = true; };
  keyringSecrets = keyring.systemd.user.services.gnome-keyring-secrets;
  keyringForcedOff = evalWith { gnomeKeyring.enable = true; } {
    services.gnome.gnome-keyring.enable = nixpkgs.lib.mkForce false;
  };
in
assert limited.services.upower.enable;
assert pkgs.lib.hasInfix "battery:*:*:dmi:*\n CHARGE_LIMIT=75,85\n" limited.services.udev.extraHwdb;
assert plain.services.udev.extraHwdb == "";
assert !plain.services.upower.enable;
assert plain.security.polkit.enable;
assert plain.systemd.sockets ? "polkit-agent-helper";
assert !noPolkit.security.polkit.enable;
assert plain.programs.dconf.enable;
assert plain.environment.sessionVariables.NIXOS_OZONE_WL == "1";
assert !(noOzone.environment.sessionVariables ? NIXOS_OZONE_WL);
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
pkgs.runCommand "strata-nixos-module" { } "touch $out"
