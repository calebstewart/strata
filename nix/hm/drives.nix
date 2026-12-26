# Removable drives (#435): strata-core follows udisks and sends a
# notification when a drive is plugged in, with Mount (Unlock for an
# encrypted one). The palette and the shade list the drives, with Mount,
# Unlock, Open in terminal and Eject. Declares its own option; strata-core
# reads it from its config (`drives`, crates/strata-core/src/drives).
#
# udisks itself is the system's: strata's NixOS module turns
# `services.udisks2` on (programs.strata.drives.enable there). Without it
# strata-core says so once in its log and lists no drives.
{
  lib,
  ...
}:
{
  options.programs.strata.drives.enable = lib.mkOption {
    type = lib.types.bool;
    default = true;
    example = false;
    description = ''
      Follow removable drives through udisks: a notification when one is
      plugged in, with Mount (nothing is mounted until asked), and Mount,
      Unlock, Open in terminal and Eject in the palette and the shade. An
      encrypted drive's passphrase is asked in the palette. A drive pulled
      out while mounted gets a warning. Needs udisks on the system
      (`services.udisks2.enable`, which strata's NixOS module turns on).
    '';
  };
}
