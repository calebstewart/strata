# Firmware update notices (#437): strata-core asks fwupd for updates and
# sends one low-urgency notification per new release, whose Update runs
# `fwupdmgr update` in the terminal. Declares its own options;
# strata-core reads them from its config (`firmware`,
# crates/strata-core/src/firmware).
#
# fwupd itself is the system's: strata's NixOS module turns
# `services.fwupd` on (programs.strata.firmware.enable there). Without it
# strata-core stays quiet. The fwupdmgr the terminal runs is the one on
# the system's PATH, so it matches the daemon.
{
  lib,
  ...
}:
{
  options.programs.strata.firmware = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      example = false;
      description = ''
        Tell the user, with one low-urgency notification per new release,
        when fwupd has a firmware update ("Framework System Firmware
        0.0.3.8"). Its Update runs `fwupdmgr update` in the terminal, where
        strata's polkit agent answers any password prompt and fwupd says
        why it refuses (on battery, say). Asked after fwupd's own metadata
        refresh, and once a day. Needs fwupd on the system
        (`services.fwupd.enable`, which strata's NixOS module turns on);
        without it nothing is announced.
      '';
    };

    securityOnly = lib.mkOption {
      type = lib.types.bool;
      default = false;
      example = true;
      description = ''
        Announce only releases that fwupd lists security issues for (CVE or
        vendor advisory ids). Off by default: most BIOS releases list none.
      '';
    };
  };
}
