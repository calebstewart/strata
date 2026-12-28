# The unplug guard (#567, media.pauseOnUnplug) end to end: the WirePlumber
# script and fragment the module writes (nix/unplug-guard.nix), in a
# PipeWire and WirePlumber of the build's own (unplug-guard.sh). With the
# guard, a stream on a default sink that goes away stays unlinked for the
# hold, then plays on the next sink; a pick by hand, and a sink that was
# not the default going away, relink at once; WirePlumber's own pause is
# off. Without it (the control), the stream is relinked at once: what the
# guard holds back is really there.
#
# The jack mute needs an ALSA card with routes, which no sandbox has: the
# check only proves that the script loads (it is `required`, so WirePlumber
# does not start with an error in it).
{ pkgs }:
let
  guard = import ../unplug-guard.nix { profile = "strata-test"; };
  run = name: withGuard: ''
    echo "== ${name}"
    GUARD=${if withGuard then "1" else "0"} \
    WP_FRAGMENT=${pkgs.writeText "50-strata-unplug-guard.conf" guard.wireplumber} \
    GUARD_SCRIPT=${guard.script} \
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
    ${run "without the guard (control)" false}
    ${run "with the guard" true}
    touch $out
  ''
