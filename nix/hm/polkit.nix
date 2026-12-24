# The polkit authentication agent (#359): strata-core registers as the
# session's agent, and the shell shows polkit's "Authentication required"
# prompt (shell/polkit/PolkitCard.qml) instead of another agent's dialog.
# Declares its own options; strata-core reads them from its config
# (`polkit`, crates/strata-core/src/polkit).
#
# polkit keeps one agent per session. Another one running (hyprpolkitagent,
# polkit-gnome, ...) makes strata-core leave the session to it and log so;
# home-manager's own hyprpolkitagent service is refused here, so the two are
# not both asked for. polkit itself is the system's: `security.polkit` on
# NixOS (strata's NixOS module turns it on), whose agent helper the agent
# uses (polkit 126+ runs it from `polkit-agent-helper.socket`; older polkit
# needs the setuid `polkit-agent-helper-1`).
{
  lib,
  config,
  ...
}:
let
  cfg = config.programs.strata.polkit;
in
{
  options.programs.strata.polkit = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      example = false;
      description = ''
        Register strata as the session's polkit authentication agent, so a
        request for a password (pkexec, a privileged D-Bus action) is
        strata's card rather than another agent's dialog. Turn off any other
        agent (hyprpolkitagent, polkit-gnome, lxpolkit, ...): polkit keeps
        one per session, and strata-core leaves the session to one already
        registered (it says so in its journal). Needs polkit on the system
        (`security.polkit.enable`; strata's NixOS module turns it on).
      '';
    };

    maxFailures = lib.mkOption {
      type = lib.types.ints.positive;
      default = 3;
      example = 5;
      description = ''
        Failed attempts (a wrong password, say) before strata gives up on a
        request and polkit refuses it. The card asks again until then.
      '';
    };
  };

  config = lib.mkIf (config.programs.strata.enable && cfg.enable) {
    assertions = [
      {
        assertion = !(config.services.hyprpolkitagent.enable or false);
        message = ''
          programs.strata.polkit.enable and services.hyprpolkitagent.enable are
          both on, and polkit keeps one authentication agent per session. Turn
          one off: services.hyprpolkitagent.enable = false, or
          programs.strata.polkit.enable = false.
        '';
      }
    ];
  };
}
