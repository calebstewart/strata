# The wallpaper (#448): swaybg as strata-wallpaper.service, drawing one
# image on every output's `background` layer. The desktop widgets are on
# the `bottom` layer (shell/desktop/DesktopWindow.qml), so they sit over it
# with no ordering of strata's own.
#
# Nix-only: the image is in the unit's command, so a change applies when
# home-manager switches and restarts the unit. Off (no unit) until
# `wallpaper.image` is set, so a wallpaper daemon of the user's own is left
# alone.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  wp = cfg.wallpaper;

  # One argument of a unit's ExecStart: quoted, since a path may hold
  # spaces, with `%` and `$` doubled so systemd expands neither.
  arg = value: lib.replaceStrings [ "%" "$" ] [ "%%" "$$" ] (builtins.toJSON value);

  # A Nix path is copied to the store under a fixed name: its own may hold
  # characters a store name cannot (`./My Wallpaper.png`). swaybg reads the
  # format from the file, not its name. A string is used where it is.
  image =
    if builtins.isPath wp.image then
      builtins.path {
        path = wp.image;
        name = "strata-wallpaper";
      }
    else
      wp.image;
in
{
  options.programs.strata.wallpaper = {
    image = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      example = lib.literalExpression "./wall.png";
      description = ''
        The wallpaper, on every monitor, under the desktop widgets. `null`
        draws none: strata then leaves the background to Hyprland, or to a
        wallpaper daemon of your own. A Nix path (`./wall.png`) is copied
        to the store; a string (`"/home/me/wall.png"`) is read where it is,
        at login. Any format gdk-pixbuf reads (PNG, JPEG and others).
      '';
    };

    mode = lib.mkOption {
      type = lib.types.enum [
        "fill"
        "fit"
        "center"
        "tile"
        "stretch"
      ];
      default = "fill";
      description = ''
        How the image is laid on a monitor it does not match: `fill` covers
        the screen and crops what overhangs, `fit` shows the whole image
        with bars of {option}`wallpaper.color`, `center` shows it unscaled,
        `tile` repeats it, and `stretch` distorts it to the screen's shape.
      '';
    };

    color = lib.mkOption {
      type = lib.types.strMatching "[0-9a-fA-F]{6}";
      default = cfg.palette.base00;
      defaultText = lib.literalExpression "config.programs.strata.palette.base00";
      example = "000000";
      description = ''
        The colour behind the image (six hex digits, no `#`): what `fit`
        and `center` leave uncovered, and the whole screen when the image
        cannot be read.
      '';
    };

    package = lib.mkPackageOption pkgs "swaybg" { };
  };

  config = lib.mkIf (cfg.enable && wp.image != null) {
    systemd.user.services.strata-wallpaper = {
      Unit = {
        Description = "swaybg, strata's wallpaper";
        PartOf = [ "strata.target" ];
        After = [ "graphical-session.target" ];
        ConditionEnvironment = "WAYLAND_DISPLAY";
      };
      Service = {
        ExecStart = lib.concatStringsSep " " [
          (lib.getExe' wp.package "swaybg")
          "--mode ${wp.mode}"
          "--color ${arg "#${wp.color}"}"
          "--image ${arg "${image}"}"
        ];
        Restart = "on-failure";
        RestartSec = 2;
      };
      Install.WantedBy = [ "strata.target" ];
    };
  };
}
