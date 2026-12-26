# Hyprland's dialogs as a strata card (#456). Hyprland asks the user things
# (an app not responding, a permission, safe mode) by running
# `hyprland-dialog` from its PATH and reading the chosen button from stdout.
# nixpkgs' Hyprland wrapper only appends hyprland-guiutils to PATH
# (`--suffix`), so a `hyprland-dialog` in the user's profile comes first:
# this one execs `strata dialog`, which shows the card, and falls back to
# guiutils' own dialog whenever the card cannot be shown. Declares its own
# option.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  # hiPrio: guiutils in the same profile must not collide, and must lose.
  dialog = lib.hiPrio (
    pkgs.writeShellScriptBin "hyprland-dialog" ''
      exec ${lib.getExe' cfg.package "strata"} dialog --fallback ${lib.getExe' pkgs.hyprland-guiutils "hyprland-dialog"} -- "$@"
    ''
  );
in
{
  options.programs.strata.dialogs.enable = lib.mkOption {
    type = lib.types.bool;
    default = true;
    example = false;
    description = ''
      Show Hyprland's own dialogs ("Application Not Responding", permission
      requests) as a strata card, through a `hyprland-dialog` in the
      profile that runs `strata dialog`. When strata cannot show the card
      (strata-core or the shell is not running), hyprland-guiutils' own
      dialog shows instead. Hyprland finds it on its PATH, so a change
      applies from the next dialog.
    '';
  };

  # Only with a real dialog to fall back to: older nixpkgs have
  # hyprland-qtutils instead, and a stand-in with no fallback would leave a
  # frozen window with no dialog at all whenever the card cannot show.
  config = lib.mkIf (cfg.enable && cfg.dialogs.enable && pkgs ? hyprland-guiutils) {
    home.packages = [ dialog ];
  };
}
