# The unplug guard (#567, media.pauseOnUnplug): a WirePlumber script that
# keeps the sound of an output that went away off the next one, until
# strata-core has paused the players (nix/unplug-guard.lua). Shared by the
# home-manager module (hm/media.nix) and the unplug-guard check, so the
# check runs what the module writes.
{
  profile ? "main",
}:
{
  # Where WirePlumber looks for it: wireplumber/scripts under a data dir
  # ($XDG_DATA_HOME first).
  scriptPath = "wireplumber/scripts/strata/unplug-guard.lua";
  script = ./unplug-guard.lua;

  # A wireplumber.conf.d fragment, read when WirePlumber starts: the script,
  # and WirePlumber's own pause off (its hold only covers a pause still in
  # flight; strata-core pauses, and the guard holds).
  #
  # A profile entry of `optional` loads nothing by itself: WirePlumber 0.5
  # loads an optional component only when a loaded one `wants` it. So the
  # profile requires a virtual component (it cannot fail) that wants the
  # script. A script that fails to load, in another WirePlumber version, is
  # then skipped with a notice, and WirePlumber still starts; a `required`
  # one would stop it (no sound at all).
  #
  # Written by hand, not with toJSON: WirePlumber reads the names in
  # `wants` raw, quotes and all, so they must be bare (SPA-JSON).
  wireplumber = ''
    {
      "wireplumber.components": [
        {
          "name": "strata/unplug-guard.lua",
          "type": "script/lua",
          "provides": "custom.strata-unplug-guard"
        },
        {
          "type": "virtual",
          "provides": "custom.strata",
          "wants": [ custom.strata-unplug-guard ]
        }
      ],
      "wireplumber.profiles": { "${profile}": { "custom.strata": "required" } },
      "wireplumber.settings": { "linking.pause-playback": false }
    }
  '';

  # The same file with the option off: nothing. Always written, so turning
  # the option off changes it and restarts WirePlumber, which then forgets
  # the guard and turns its own pause back on.
  off = "{}";
}
