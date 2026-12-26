# The NixOS module (#244), evaluated in a minimal NixOS configuration: a
# charge limit becomes UPower's hwdb entry and turns UPower on, and without
# one the module adds nothing for it. polkit (#359) is on by default, with
# its agent-helper socket, and stays off with polkit.enable = false. dconf
# (#418) is always on. NIXOS_OZONE_WL (#450) is set by default, and not
# with ozoneWayland.enable = false.
{
  pkgs,
  nixpkgs,
  nixosModule,
}:
let
  eval =
    strata:
    (nixpkgs.lib.nixosSystem {
      inherit (pkgs.stdenv.hostPlatform) system;
      modules = [
        nixosModule
        {
          boot.loader.grub.enable = false;
          fileSystems."/".device = "nodev";
          system.stateVersion = "25.11";
          programs.strata = strata;
        }
      ];
    }).config;
  limited = eval { chargeLimit = 85; };
  plain = eval { };
  noPolkit = eval { polkit.enable = false; };
  noOzone = eval { ozoneWayland.enable = false; };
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
pkgs.runCommand "strata-nixos-module" { } "touch $out"
