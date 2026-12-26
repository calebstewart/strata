# NetworkManager's secret agent (#432): strata-core registers with
# NetworkManager, and the palette asks for the passwords it needs (a new
# Wi-Fi network, a changed one, 802.1x, a VPN set to ask every time).
# Declares its own option; strata-core reads it from its config
# (`secrets`, crates/strata-core/src/secrets).
#
# NetworkManager keeps several agents per user and asks them in turn, so
# another one (nm-applet) is left alone.
{ lib, ... }:
{
  options.programs.strata.networkSecrets.enable = lib.mkOption {
    type = lib.types.bool;
    default = true;
    example = false;
    description = ''
      Register strata as a NetworkManager secret agent, so a password
      NetworkManager needs (joining a new Wi-Fi network, a saved one whose
      password changed, an 802.1x login, a VPN that asks every time) is
      asked for in the palette. Off: such a connection fails unless another
      agent (nm-applet, say) answers.
    '';
  };
}
