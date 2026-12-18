# Builds a home configuration with strata enabled and checks what the module
# produced: the units, the theme, and strata's settings in the Hyprland
# config. Hyprland itself comes from the binary cache, so this is cheap.
{
  pkgs,
  home-manager,
  homeModule,
  configType,
}:
let
  hm = home-manager.lib.homeManagerConfiguration {
    inherit pkgs;
    modules = [
      homeModule
      {
        home = {
          username = "strata";
          homeDirectory = "/home/strata";
          stateVersion = "25.05";
        };

        wayland.windowManager.hyprland = {
          enable = true;
          inherit configType;
        };

        programs.strata = {
          enable = true;
          layout = "zones";
          ui.scale = 1.25;
        };
      }
    ];
  };

  files = hm.config.home-files;
  hyprFile = if configType == "lua" then "hyprland.lua" else "hyprland.conf";
in
pkgs.runCommand "strata-hm-${configType}" { } ''
  set -euo pipefail
  units=${files}/.config/systemd/user
  hypr=${files}/.config/hypr/${hyprFile}

  for unit in strata.target strata-core.service strata-shell.service; do
    test -e "$units/$unit" || { echo "missing $unit"; exit 1; }
  done
  test -e "$units/graphical-session.target.wants/strata.target" \
    || { echo "strata.target is not wanted by graphical-session.target"; exit 1; }

  grep -q '"scale":1.25' ${files}/.config/strata/theme.json \
    || { echo "theme.json lacks the scale"; cat ${files}/.config/strata/theme.json; exit 1; }

  # The shell unit runs a config whose Theme.qml carries the scale.
  shell=$(grep -o '/nix/store/[^ ]*/share/strata/shell' "$units/strata-shell.service" | head -n1)
  grep -q 'property real scale: 1.25' "$shell/Theme.qml" \
    || { echo "Theme.qml lacks the scale"; cat "$shell/Theme.qml"; exit 1; }

  echo "--- $hypr"
  cat "$hypr"
  grep -q 'master' "$hypr" || { echo "layout = master not in $hypr"; exit 1; }
  grep -q 'gaps_out' "$hypr" || { echo "gaps_out not in $hypr"; exit 1; }
  grep -q 'rgba(89b4faff)' "$hypr" || { echo "accent border colour not in $hypr"; exit 1; }

  touch $out
''
