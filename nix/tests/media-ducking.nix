# Media ducking (#536, notifications.sound.duckMedia) end to end: the role
# sinks and WirePlumber settings the module writes (nix/media-roles.nix),
# in a PipeWire and WirePlumber of the build's own with two null sinks
# (media-ducking.sh), with pipewire-pulse. A Notification stream ducks
# Music, Game and untagged PulseAudio streams to the level and its end
# restores them, read off the loopback's node; a loopback's untagged
# output, feedback (Accessibility) and calls do not duck; role sinks
# restarted mid-duck come back at full level; the loopbacks follow the
# default sink and never become it; the real sink suspends when idle; with
# the role sinks gone, streams go straight to the default. Once more with
# untaggedRole = null: untagged streams are left alone.
{ pkgs }:
let
  inherit (pkgs) lib;
  generated =
    args:
    import ../media-roles.nix (
      {
        inherit lib;
        roles = [
          "Music"
          "Movie"
          "Game"
        ];
      }
      // args
    );
  run =
    name: args: expectLevel:
    let
      g = generated args;
    in
    ''
      echo "== ${name}"
      ROLES_CONF=${pkgs.writeText "strata-media-roles.conf" g.pipewire} \
      WP_FRAGMENT=${pkgs.writeText "50-strata-media-roles.conf" g.wireplumber} \
      PULSE_FRAGMENT=${
        if g.pulse == null then "''" else pkgs.writeText "50-strata-media-roles-pulse.conf" g.pulse
      } \
      EXPECT_LEVEL=${expectLevel} \
        timeout 120 bash ${./media-ducking.sh}
    '';
in
pkgs.runCommand "strata-media-ducking"
  {
    nativeBuildInputs = [
      pkgs.pipewire
      pkgs.wireplumber
      pkgs.jq
      pkgs.pulseaudio
      pkgs.gawk
    ];
    WP_CONF = "${pkgs.wireplumber}/share/wireplumber/wireplumber.conf";
  }
  ''
    ${run "the defaults" {
      level = 0.3;
      untaggedRole = "Music";
    } "0.30"}
    ${run "untaggedRole = null, level = 0.5" {
      level = 0.5;
      untaggedRole = null;
    } "0.50"}
    touch $out
  ''
