# The screen-share picker (#289): xdg-desktop-portal-hyprland (xdph) still
# captures, but asks strata's palette what to share instead of running its
# own Qt picker. xdph reads ~/.config/hypr/xdph.conf, which this writes:
# `screencopy:custom_picker_binary` is a path xdph runs as is (not a
# command line), so it points at a wrapper that runs `strata share-picker`.
# The user's own xdph settings go in `extraConfig`, after strata's; hyprlang
# reads a category's block as often as it comes, so a `screencopy { }` block
# there is fine, and a value set there wins. Declares its own options.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  share = cfg.sharePicker;

  picker = pkgs.writeShellScript "strata-share-picker" ''
    exec ${lib.getExe' cfg.package "strata"} share-picker "$@"
  '';
in
{
  options.programs.strata.sharePicker = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      example = false;
      description = ''
        Pick what to share (a screen, a project, a window or a region) in
        strata's palette when an app asks to share the screen, instead of
        xdg-desktop-portal-hyprland's own picker. Writes
        `~/.config/hypr/xdph.conf`: put any other xdph settings in
        `extraConfig` rather than writing that file yourself. xdph reads it
        when it starts, so a change applies from the next login (or
        `systemctl --user restart xdg-desktop-portal-hyprland`).
      '';
    };

    showKeys = lib.mkOption {
      type = lib.types.bool;
      default = false;
      example = true;
      description = ''
        Whether an app's share pick starts with its Keys chip on, as a
        recording's does with {option}`programs.strata.recordings.showKeys`:
        while the share runs, strata's binds pressed show in a corner of
        what is shared. A share the app was let do again without asking
        skips the picker, so it never shows the keys.
      '';
    };

    rememberByDefault = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Whether the picker's "Let the app share this again without asking"
        starts on (xdph's `screencopy:allow_token_by_default`). On, the app
        gets a restore token, and its next share of the same thing does not
        ask.
      '';
    };

    extraConfig = lib.mkOption {
      type = lib.types.lines;
      default = "";
      example = ''
        screencopy {
          max_fps = 60
        }
      '';
      description = ''
        More of xdph's settings, in its own syntax, appended to the
        `xdph.conf` strata writes. A value set here wins over strata's.
      '';
    };
  };

  config = lib.mkIf (cfg.enable && share.enable) {
    xdg.configFile."hypr/xdph.conf".text = ''
      # Written by programs.strata.sharePicker: put your own xdph settings
      # in programs.strata.sharePicker.extraConfig.
      screencopy {
        custom_picker_binary = ${picker}
        allow_token_by_default = ${lib.boolToString share.rememberByDefault}
      }
    ''
    + lib.optionalString (share.extraConfig != "") ("\n" + share.extraConfig);
  };
}
