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
          modifier = "ALT";
          spaces.comms.apps.signal = "/bin/true";
          binds.test = {
            key = "T";
            lua = ''hl.dsp.exec_cmd("true")'';
            hyprlang = "exec, true";
          };
        };
      }
    ];
  };

  files = hm.config.home-files;
  isLua = configType == "lua";
  hyprFile = if isLua then "hyprland.lua" else "hyprland.conf";

  # The same settings in each format's own spelling, so a border key written in
  # the other format's shape (nested `col` vs `col.active_border`) fails here.
  expected =
    if isLua then
      [
        ''["layout"] = "master"''
        ''["gaps_out"] = 0''
        ''["active_border"] = "rgba(89b4faff)"''
        ''hl.bind("ALT + T", (hl.dsp.exec_cmd("true")))''
        ''hl.bind("ALT + C", (hl.dsp.workspace.toggle_special("comms")))''
        ''hl.bind("ALT + R", (hl.dsp.workspace.toggle_special("research")))''
        ''["workspace"] = "special:comms silent"''
        ''["workspace"] = "special:research silent"''
        ''["class"] = "^strata-research$"''
        ''["class"] = "(?i)^(signal|vesktop|equibop|legcord|discord)$"''
      ]
    else
      [
        "layout=master"
        "gaps_out=0"
        "col.active_border=rgba(89b4faff)"
        "bind=ALT, T, exec, true"
        "bind=ALT, C, togglespecialworkspace, comms"
        "bind=ALT, R, togglespecialworkspace, research"
        "windowrule=workspace special:comms silent, match:class (?i)^(signal|vesktop|equibop|legcord|discord)$"
        "windowrule=workspace special:research silent, match:class ^strata-research$"
      ];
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
  grep -qx 'BindsTo=graphical-session.target' "$units/strata.target" \
    || { echo "strata.target is not bound to graphical-session.target"; exit 1; }
  for unit in strata-core.service strata-shell.service; do
    grep -qx 'PartOf=strata.target' "$units/$unit" \
      || { echo "$unit is not PartOf strata.target"; exit 1; }
    test -e "$units/strata.target.wants/$unit" \
      || { echo "$unit is not wanted by strata.target"; exit 1; }
  done
  grep -qx 'KillMode=process' "$units/strata-shell.service" \
    || { echo "strata-shell.service would kill the apps it launched"; exit 1; }

  for unit in strata-research strata-comms-signal; do
    test -e "$units/$unit.service" || { echo "missing $unit.service"; exit 1; }
    test -e "$units/graphical-session.target.wants/$unit.service" \
      || { echo "$unit is not wanted by graphical-session.target"; exit 1; }
  done
  grep -q -- '--user-data-dir=/home/strata/.local/share/strata/research-chromium' "$units/strata-research.service" \
    || { echo "research browser lacks its own profile"; exit 1; }
  grep -q -- '--class=strata-research' "$units/strata-research.service" \
    || { echo "research browser lacks --class"; exit 1; }

  grep -q '"scale":1.25' ${files}/.config/strata/theme.json \
    || { echo "theme.json lacks the scale"; cat ${files}/.config/strata/theme.json; exit 1; }

  # The shell unit runs a config whose Theme.qml carries the scale.
  shell=$(grep -o '/nix/store/[^ ]*/share/strata/shell' "$units/strata-shell.service" | head -n1)
  grep -q 'property real scale: 1.25' "$shell/Theme.qml" \
    || { echo "Theme.qml lacks the scale"; cat "$shell/Theme.qml"; exit 1; }

  echo "--- $hypr"
  cat "$hypr"
  ${pkgs.lib.concatMapStrings (line: ''
    grep -qF -- ${pkgs.lib.escapeShellArg line} "$hypr" \
      || { echo ${pkgs.lib.escapeShellArg "missing from ${hyprFile}: ${line}"}; exit 1; }
  '') expected}

  touch $out
''
