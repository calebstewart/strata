# Alacritty's colours and font, from the same design system as the shell and
# Hyprland (#40).
#
# Written into `programs.alacritty.settings`, one mkDefault per setting, so a
# user's own `colors.*` or `font.*` (or any other Alacritty setting) wins and
# everything else is left alone. Only the normal family is set: Alacritty uses
# it for bold and italic too unless told otherwise. strata does not enable
# `programs.alacritty`: it only runs `terminal.package`, which may be another
# build or a wrapper, so whether home-manager manages Alacritty's config stays
# the user's call. Without it these settings are inert.
{ lib, config, ... }:
let
  cfg = config.programs.strata;
  theme = import ../theme.nix { inherit lib; };
in
{
  config = lib.mkIf cfg.enable {
    programs.alacritty.settings = {
      colors = lib.mapAttrsRecursive (_: lib.mkDefault) (theme.mkAlacritty cfg.palette);
      font.normal.family = lib.mkDefault cfg.fonts.mono.family;
    };
  };
}
