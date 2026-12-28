# Pausing media when its output goes away (#567, media.pauseOnUnplug):
# strata-core pauses the players and shows the pill (its `media` config is
# written in services.nix). This module adds the unplug guard, a
# WirePlumber script that keeps the sound off the next output meanwhile,
# and turns WirePlumber's own pause off (nix/unplug-guard.nix).
#
# WirePlumber reads scripts and wireplumber.conf.d only when it starts, so
# a change to either restarts it (streams pause for a moment, once), as the
# media ducking fragment does (hm/notifications.nix). home-manager runs
# onChange only for a file that is new or changed, never for one removed:
# so both files stay while strata is on, and the fragment says `{}` with
# the option off. Turning it off then changes the fragment, and the
# restart drops the guard.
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
  config = lib.mkIf cfg.enable {
    # Loaded only through the fragment below; unused with the option off.
    xdg.dataFile.${guard.scriptPath} = {
      source = guard.script;
      onChange = lib.optionalString cfg.media.pauseOnUnplug restartWirePlumber;
    };
    xdg.configFile."wireplumber/wireplumber.conf.d/50-strata-unplug-guard.conf" = {
      text = if cfg.media.pauseOnUnplug then guard.wireplumber else guard.off;
      onChange = restartWirePlumber;
    };
  };
}
