# The unplug guard (#567, media.pauseOnUnplug) end to end: the WirePlumber
# script and fragment the module writes (nix/unplug-guard.nix), in a
# PipeWire and WirePlumber of the build's own (unplug-guard.sh), the hold
# made 3 s. With the guard, a stream on a default sink that goes away
# stays unlinked for the hold, then plays on the next sink; a new sink of
# the same device (a profile switch) ends the hold at once; a pick by hand,
# and a sink that was not the default going away, relink at once;
# WirePlumber's own pause is off. Without it (the control), the stream is relinked at once: what the
# guard holds back is really there.
#
# The fragment is the module's, the profile aside: the check proves that
# WirePlumber loads the script through it, and that a script that does not
# compile is skipped while WirePlumber keeps running. The jack mute needs an
# ALSA card with routes, which no sandbox has: it is not run here.
{ pkgs }:
let
  guard = import ../unplug-guard.nix { profile = "strata-test"; };
  # The module's script with a 3 s hold, so the windows the check measures
  # stay far apart on a loaded machine.
  script = pkgs.runCommand "unplug-guard-test.lua" { } ''
    sed 's/^HOLD_MSEC = 1000$/HOLD_MSEC = 3000/' ${guard.script} > $out
    grep -q '^HOLD_MSEC = 3000$' $out
  '';
  run = name: mode: ''
    echo "== ${name}"
    GUARD=${mode} \
    WP_FRAGMENT=${pkgs.writeText "50-strata-unplug-guard.conf" guard.wireplumber} \
    GUARD_SCRIPT=${script} \
      timeout 120 bash ${./unplug-guard.sh}
  '';
in
pkgs.runCommand "strata-unplug-guard"
  {
    nativeBuildInputs = [
      pkgs.pipewire
      pkgs.wireplumber
      pkgs.jq
    ];
    WP_CONF = "${pkgs.wireplumber}/share/wireplumber/wireplumber.conf";
  }
  ''
    ${run "without the guard (control)" "0"}
    ${run "with the guard" "1"}
    ${run "with a script that does not compile" "broken"}
    touch $out
  ''
