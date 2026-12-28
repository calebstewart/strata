# Pausing media when its output goes away (#567, media.pauseOnUnplug):
# strata-core pauses the players and shows the pill (its `media` config is
# written in services.nix). This module adds the unplug guard, a
# WirePlumber script that keeps the sound off the next output meanwhile,
# and turns WirePlumber's own pause off (nix/unplug-guard.nix).
#
# WirePlumber reads scripts and wireplumber.conf.d only when it starts, so
# a change to either restarts it (streams pause for a moment, once), as the
# media ducking fragment does (hm/notifications.nix).
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  guard = import ../unplug-guard.nix { };
  restartWirePlumber = ''
    run ${pkgs.coreutils}/bin/env XDG_RUNTIME_DIR="''${XDG_RUNTIME_DIR:-/run/user/$UID}" \
      ${pkgs.systemd}/bin/systemctl --user try-restart wireplumber.service || true
  '';
in
{
  config = lib.mkIf (cfg.enable && cfg.media.pauseOnUnplug) {
    xdg.dataFile.${guard.scriptPath} = {
      source = guard.script;
      onChange = restartWirePlumber;
    };
    xdg.configFile."wireplumber/wireplumber.conf.d/50-strata-unplug-guard.conf" = {
      text = guard.wireplumber;
      onChange = restartWirePlumber;
    };
  };
}
