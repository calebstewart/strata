# strata's Hyprland layout (nix/hm/layout.lua, #442) under a plain Lua, the
# version Hyprland 0.57 links, with a stub `hl` (nix/tests/layout.lua): the
# kinds, the boxes for a project's usual windows, the slot on a small
# screen, the layout messages and the focus handler. Under a memory limit:
# a runaway test must fail here, not take the builder down.
{ pkgs, layout }:
pkgs.runCommand "strata-layout" { nativeBuildInputs = [ pkgs.lua5_5 ]; } ''
  ulimit -v 1000000
  lua ${./layout.lua} ${layout}
  touch $out
''
