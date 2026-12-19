# Alacritty's colours, from the same palette as the shell and Hyprland (#40).
#
# Written into `programs.alacritty.settings`, one mkDefault per colour, so a
# user's own `colors.*` (or any other Alacritty setting) wins and everything
# else is left alone. strata does not enable `programs.alacritty`: it only
# runs `terminal.package`, which may be another build or a wrapper, so
# whether home-manager manages Alacritty's config stays the user's call.
# Without it these settings are inert.
{ lib, config, ... }:
let
  cfg = config.programs.strata;
  theme = import ../theme.nix { inherit lib; };
in
{
  config = lib.mkIf cfg.enable {
    programs.alacritty.settings.colors = lib.mapAttrsRecursive (_: lib.mkDefault) (
      theme.mkAlacritty cfg.palette
    );
  };
}
