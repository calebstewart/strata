# Wayland for Electron apps (#450): without a hint they run under XWayland,
# blurry at a fractional scale and off the portals' Wayland paths.
# ELECTRON_OZONE_PLATFORM_HINT=auto has Electron (28 to 37; 38 and later
# pick Wayland themselves and ignore it) use Wayland when there is a
# Wayland display.
#
# Set in two places, for the two ways an app starts here:
#
# - Hyprland's `env`, for everything Hyprland starts (its binds, exec-once).
# - systemd's user environment (environment.d), for what strata-core starts
#   (the palette's launches, terminals): strata-core is a user unit, so its
#   children get the user manager's environment, not Hyprland's.
#   home-manager's import at Hyprland's startup carries only the variables
#   it names (wayland.windowManager.hyprland.systemd.variables), and this
#   is not one of them.
#
# Not home.sessionVariables: that reaches login shells (and through them a
# Hyprland started from one), which the two above already cover.
#
# Chromium and nixpkgs' wrappers read NIXOS_OZONE_WL instead; that one is
# the system's (nix/nixos-module.nix). Declares its own option.
{ lib, config, ... }:
let
  cfg = config.programs.strata;
  hyprland = config.wayland.windowManager.hyprland;
  isLua = (hyprland.configType or "hyprlang") == "lua";

  name = "ELECTRON_OZONE_PLATFORM_HINT";
  # What Hyprland's `env` gets: the systemd value, so a value of the user's
  # own there (it is a default here) holds for both.
  value = toString config.systemd.user.sessionVariables.${name};
in
{
  options.programs.strata.ozoneWayland.enable = lib.mkOption {
    type = lib.types.bool;
    default = true;
    example = false;
    description = ''
      Have Electron apps use Wayland instead of XWayland: sets
      `ELECTRON_OZONE_PLATFORM_HINT=auto` in the session, through
      Hyprland's `env` and systemd's user environment
      (`systemd.user.sessionVariables`, as a default: a value of your own
      there is used for both). Applies from the next login. strata's
      NixOS module has the same option for `NIXOS_OZONE_WL`, which
      nixpkgs' Electron and Chromium wrappers read.
    '';
  };

  config = lib.mkIf (cfg.enable && cfg.ozoneWayland.enable) (
    lib.mkMerge [
      {
        systemd.user.sessionVariables.${name} = lib.mkDefault "auto";
      }
      (lib.mkIf cfg.hyprland.enable {
        wayland.windowManager.hyprland.settings.env =
          if isLua then
            [
              {
                _args = [
                  name
                  value
                ];
              }
            ]
          else
            [ "${name},${value}" ];
      })
    ]
  );
}
