# The NixOS module (#244), evaluated in a minimal NixOS configuration: a
# charge limit becomes UPower's hwdb entry and turns UPower on, and without
# one the module adds nothing.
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
in
assert limited.services.upower.enable;
assert pkgs.lib.hasInfix "battery:*:*:dmi:*\n CHARGE_LIMIT=75,85\n" limited.services.udev.extraHwdb;
assert plain.services.udev.extraHwdb == "";
assert !plain.services.upower.enable;
pkgs.runCommand "strata-nixos-module" { } "touch $out"
