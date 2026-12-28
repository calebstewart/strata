# The unplug guard (#567, media.pauseOnUnplug): a WirePlumber script that
# keeps the sound of an output that went away off the next one, until
# strata-core has paused the players (nix/unplug-guard.lua). Shared by the
# home-manager module (hm/media.nix) and the unplug-guard check, so the
# check runs what the module writes.
{
  profile ? "main",
  # `optional` for the module: WirePlumber is the system's, and a script
  # that fails to load in another version must not stop it starting (no
  # sound at all). The check makes it `required`, so a load error fails it.
  required ? false,
}:
{
  # Where WirePlumber looks for it: wireplumber/scripts under a data dir
  # ($XDG_DATA_HOME first).
  scriptPath = "wireplumber/scripts/strata/unplug-guard.lua";
  script = ./unplug-guard.lua;

  # A wireplumber.conf.d fragment, read when WirePlumber starts: the script
  # in `profile`, and WirePlumber's own pause off (its hold only covers a
  # pause still in flight; strata-core pauses, and the guard holds).
  wireplumber = builtins.toJSON {
    "wireplumber.components" = [
      {
        name = "strata/unplug-guard.lua";
        type = "script/lua";
        provides = "custom.strata-unplug-guard";
      }
    ];
    "wireplumber.profiles".${profile}."custom.strata-unplug-guard" =
      if required then "required" else "optional";
    "wireplumber.settings"."linking.pause-playback" = false;
  };

  # The same file with the option off: nothing. Always written, so turning
  # the option off changes it and restarts WirePlumber, which then forgets
  # the guard and turns its own pause back on.
  off = "{}";
}
