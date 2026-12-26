# The Bluetooth pairing agent (#438): strata-core registers as BlueZ's
# default agent, so the palette's "Pair a Bluetooth device…" can pair a new
# device and the shell's pairing card (shell/bluetooth/PairCard.qml) shows
# the code to confirm or takes the PIN. Declares its own option;
# strata-core reads it from its config (`bluetooth`,
# crates/strata-core/src/bluetooth).
#
# BlueZ keeps one default agent. blueman's applet registers its own, so
# home-manager's blueman-applet service is refused here, as hm/polkit.nix
# refuses hyprpolkitagent. Bluetooth itself is the system's
# (`hardware.bluetooth.enable` on NixOS); without bluetoothd the agent
# waits, and the palette offers no pairing.
{
  lib,
  config,
  ...
}:
let
  cfg = config.programs.strata.bluetooth;
in
{
  options.programs.strata.bluetooth = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      example = false;
      description = ''
        Register strata as BlueZ's pairing agent, so the palette's "Pair a
        Bluetooth device…" scans for devices nearby and pairs one, with the
        code to confirm (or the PIN to type) on strata's own card. A paired
        device is trusted and connected. Requests strata did not start (a
        device pairing to this machine) are refused. Turn off any other
        Bluetooth agent (blueman's applet): BlueZ keeps one default agent.
        Needs Bluetooth on the system (`hardware.bluetooth.enable`).
      '';
    };
  };

  config = lib.mkIf (config.programs.strata.enable && cfg.enable) {
    assertions = [
      {
        assertion = !(config.services.blueman-applet.enable or false);
        message = ''
          programs.strata.bluetooth.enable and services.blueman-applet.enable
          are both on, and BlueZ keeps one default agent, so pairing would
          ask whichever registered last. Turn one off:
          services.blueman-applet.enable = false, or
          programs.strata.bluetooth.enable = false.
        '';
      }
    ];
  };
}
