# Unit names for the apps strata starts, after systemd's convention for
# desktop environments (https://systemd.io/DESKTOP_ENVIRONMENTS/):
# `app-strata-<id>.service` for a single-instance service and
# `app-strata-<id>-<random>.scope` for a launch (`strata` is the optional
# launcher field). Portals, notification grouping and the approval cards
# read the app id back off the unit, so `<id>` must be the app's desktop
# file id (without `.desktop`), escaped as `systemd-escape` does. A desktop
# id may only hold letters, digits, `.`, `_` and `-`, and of those only `-`
# is escaped (`\x2d`): it is the field separator. strata-core does the same
# for what it launches (crates/strata-core/src/palette/launch.rs).
#
# A name with `\x2d` in it must never pass through a shell or a Lua string
# unquoted: both read `\x` as an escape. Quote it with lib.escapeShellArg.
{ lib }:
rec {
  escape =
    id:
    assert lib.assertMsg (builtins.match "[A-Za-z0-9_][A-Za-z0-9._-]*" id != null)
      "strata: `${id}` is not a desktop file id (letters, digits, `.`, `_` and `-`, not starting with `.` or `-`)";
    lib.replaceStrings [ "-" ] [ "\\x2d" ] id;

  # The service for `id`, without `.service`.
  service = id: "app-strata-${escape id}";

  # The `--unit=` a `systemd-run --scope` of `id` takes, without the random
  # suffix the caller appends.
  scopePrefix = id: "app-strata-${escape id}-";
}
