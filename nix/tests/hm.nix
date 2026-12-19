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

        # Claude Code with a hook of the user's own, which strata's must
        # join rather than replace. No package: it is unfree, and only the
        # settings file is under test.
        programs.claude-code = {
          enable = true;
          package = null;
          settings.hooks.Stop = [
            {
              hooks = [
                {
                  type = "command";
                  command = "notify-send done";
                }
              ];
            }
          ];
        };

        programs.strata = {
          enable = true;
          layout = "zones";
          ui.scale = 1.25;
          modifier = "ALT";
          spaces.comms.apps.signal = "/bin/true";
          # Both optional PAM modules on, so their stacks are checked.
          lock.fingerprint.enable = true;
          lock.gnomeKeyring.enable = true;
          terminal.restoreCommands = [ "nvim" ];
          binds.test = {
            key = "T";
            lua = ''hl.dsp.exec_cmd("true")'';
            hyprlang = "exec, true";
          };
          # Same combo on key-up: allowed next to `test`, rendered as a release bind.
          binds.test-release = {
            key = "T";
            flags = [ "release" ];
            lua = ''hl.dsp.exec_cmd("false")'';
            hyprlang = "exec, false";
          };
        };
      }
    ];
  };

  files = hm.config.home-files;
  lockCommand = hm.config.programs.strata.lock.command;
  focusCommand = "${pkgs.lib.getExe' hm.config.programs.strata.package "strata"} notifications focus";
  isLua = configType == "lua";
  hyprFile = if isLua then "hyprland.lua" else "hyprland.conf";
  hyprland = hm.config.wayland.windowManager.hyprland.package;
  # Hyprland 0.57 removed the hyprlang config format and reads only Lua.
  hyprlangRemoved = pkgs.lib.versionAtLeast (pkgs.lib.getVersion hyprland) "0.57";
  hasHyprlangWarning = pkgs.lib.any (pkgs.lib.hasInfix ''configType = "hyprlang"'') hm.config.warnings;

  # What `--verify-config` has to say about the rendered file. It needs no
  # display or GPU, only a directory for its sockets and log. Hyprland 0.57
  # rejects a hyprlang file, so there the check is that it does (which is what
  # the module's warning is about); an older Hyprland must accept it.
  verifyScript = ''
    verify() {
      local dir
      dir=$(mktemp -d)
      chmod 700 "$dir"
      env -i HOME="$dir" XDG_RUNTIME_DIR="$dir" ${pkgs.lib.getExe hyprland} --verify-config -c "$hypr" >"$dir/log" 2>&1 \
        || { cat "$dir/log"; return 1; }
    }
    ${
      if isLua then
        ''
          verify || { echo "Hyprland rejects the rendered Lua config"; exit 1; }
        ''
      else if hyprlangRemoved then
        ''
          if res=$(verify); then
            echo "Hyprland ${pkgs.lib.getVersion hyprland} accepts hyprlang again: drop the warning"
            exit 1
          fi
          # Rejected by the config parser, not a crash or a missing file.
          echo "$res" | grep -qF "Config parsing result" \
            || { echo "Hyprland failed without a config parse result:"; echo "$res"; exit 1; }
          ${if hasHyprlangWarning then "" else ''echo "no warning that Hyprland dropped hyprlang"; exit 1''}
        ''
      else
        ''
          verify || { echo "Hyprland rejects the rendered hyprlang config"; exit 1; }
          ${
            if hasHyprlangWarning then
              ''echo "warning for a Hyprland that still reads hyprlang"; exit 1''
            else
              ""
          }
        ''
    }
  '';

  systemctl = "${pkgs.systemd}/bin/systemctl";
  startResearch = "${systemctl} --user start strata-research.service";

  # What each submap must hold, per format: Esc closing its space and leaving
  # the submap, and the other strata binds repeated.
  submapContent =
    space:
    if isLua then
      [
        ''hl.bind("Escape", (function()''
        ''hl.dispatch(hl.dsp.workspace.toggle_special("${space}"))''
        ''hl.dispatch(hl.dsp.submap("reset"))''
        ''hl.bind("ALT + C", (hl.dsp.workspace.toggle_special("comms")))''
        ''hl.bind("Alt_L", (hl.dsp.global("strata:overlay")), ({ ignore_mods = true, non_consuming = true }))''
        ''hl.dispatch(hl.dsp.exec_cmd("${startResearch}"))''
      ]
    else
      [
        "bind=, Escape, togglespecialworkspace, ${space}"
        "bind=, Escape, submap, reset"
        "bind=ALT, C, togglespecialworkspace, comms"
        "bind=ALT, R, togglespecialworkspace, research"
        "bind=ALT, R, exec, ${startResearch}"
        "bindin=, Alt_L, global, strata:overlay"
      ];
  # Shell helpers: one submap's lines, and everything outside the submaps.
  submapHelpers =
    if isLua then
      ''
        submap_block() { sed -n "/^hl.define_submap(\"$1\"/,/^end)/p" "$hypr"; }
        outside_submaps() { awk '/^hl.define_submap/ { skip = 1 } !skip { print } /^end\)/ { skip = 0 }' "$hypr"; }
      ''
    else
      ''
        submap_block() { sed -n "/^submap = $1\$/,/^submap = reset\$/p" "$hypr"; }
        outside_submaps() { awk '/^submap = strata/ { skip = 1 } !skip { print } /^submap = reset/ { skip = 0 }' "$hypr"; }
      '';
  # The palette binding as an extended regex per format. It runs a store path,
  # so it cannot be one of the fixed strings below.
  paletteBind =
    if isLua then
      ''hl\.bind\("ALT \+ Space", \(hl\.dsp\.exec_cmd\(".*/bin/quickshell ipc ''
    else
      "^bind=ALT, Space, exec, .*/bin/quickshell ipc ";

  # The same settings in each format's own spelling, so a border key written in
  # the other format's shape (nested `col` vs `col.active_border`) fails here.
  expected =
    if isLua then
      [
        ''["layout"] = "master"''
        ''["gaps_out"] = 0''
        ''["active_border"] = "rgba(89b4faff)"''
        ''["allow_session_lock_restore"] = true''
        ''hl.bind("ALT + T", (hl.dsp.exec_cmd("true")))''
        ''hl.bind("ALT + C", (hl.dsp.workspace.toggle_special("comms")))''
        ''hl.dispatch(hl.dsp.exec_cmd("${startResearch}"))''
        ''hl.bind("Escape", (function()''
        ''hl.define_submap("strata-comms", function()''
        ''hl.define_submap("strata-research", function()''
        ''hl.bind("ALT + T", (hl.dsp.exec_cmd("false")), ({ release = true }))''
        ''hl.bind("Alt_L", (hl.dsp.global("strata:overlay")), ({ ignore_mods = true, non_consuming = true }))''
        ''hl.bind("ALT + F", (hl.dsp.exec_cmd("${focusCommand}")))''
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
        "allow_session_lock_restore=true"
        "bind=ALT, T, exec, true"
        "bind=ALT, C, togglespecialworkspace, comms"
        "bind=ALT, R, exec, ${startResearch}"
        "bind=ALT, R, togglespecialworkspace, research"
        "bind=, Escape, togglespecialworkspace, comms"
        "bind=, Escape, togglespecialworkspace, research"
        "bind=, Escape, submap, reset"
        "bindr=ALT, T, exec, false"
        "bindin=, Alt_L, global, strata:overlay"
        "bind=ALT, F, exec, ${focusCommand}"
        "windowrule=workspace special:comms silent, match:class (?i)^(signal|vesktop|equibop|legcord|discord)$"
        "windowrule=workspace special:research silent, match:class ^strata-research$"
      ];
in
pkgs.runCommand "strata-hm-${configType}" { } ''
  set -euo pipefail
  units=${files}/.config/systemd/user
  hypr=${files}/.config/hypr/${hyprFile}

  for unit in strata.target strata-core.service strata-shell.service strata-lock.service strata-lockd.service; do
    test -e "$units/$unit" || { echo "missing $unit"; exit 1; }
  done
  test -e "$units/graphical-session.target.wants/strata.target" \
    || { echo "strata.target is not wanted by graphical-session.target"; exit 1; }
  grep -qx 'BindsTo=graphical-session.target' "$units/strata.target" \
    || { echo "strata.target is not bound to graphical-session.target"; exit 1; }
  for unit in strata-core.service strata-shell.service strata-lock.service strata-lockd.service; do
    grep -qx 'PartOf=strata.target' "$units/$unit" \
      || { echo "$unit is not PartOf strata.target"; exit 1; }
    test -e "$units/strata.target.wants/$unit" \
      || { echo "$unit is not wanted by strata.target"; exit 1; }
  done
  # The daemon runs with a config carrying this home's layout, the dispatch
  # syntax for the Hyprland config format, and the terminal it restores.
  core=$(grep -o -- '--config /nix/store/[^ ]*' "$units/strata-core.service" | cut -d' ' -f2)
  test -n "$core" || { echo "strata-core.service has no --config"; cat "$units/strata-core.service"; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e '
    .layout == "zones"
    and .hyprland.dispatchSyntax == "${if isLua then "lua" else "hyprlang"}"
    and (.terminal.command[0] | endswith("/bin/alacritty"))
    and (.terminal.launcher[0] | endswith("/bin/systemd-run"))
    and .terminal.restoreCommands == ["nvim"]
  ' "$core" >/dev/null || { echo "unexpected strata-core config:"; cat "$core"; exit 1; }

  # Claude Code reports to strata through a hook on every event the
  # adapter reads, next to (not instead of) the user's own hooks.
  claude=${files}/.claude/settings.json
  test -e "$claude" || { echo "no Claude Code settings"; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e --argjson events '${builtins.toJSON hm.config.programs.strata.agents.claudeCode.events}' '
    def strata: .hooks | any(.command | test("/bin/strata agent hook --adapter claude-code$"));
    ($events | length) > 10
    and ([$events[] as $e | .hooks[$e] | any(strata)] | all)
    and (.hooks.Stop | any(.hooks | any(.command == "notify-send done")))
    and (.hooks.Stop | length == 2)
    and ([.hooks[][] | select(strata) | .hooks[] | .timeout] | all(. == 5))
  ' "$claude" >/dev/null || { echo "unexpected Claude Code settings:"; cat "$claude"; exit 1; }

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
  test ! -e "$shell/lock" \
    || { echo "the main shell config carries the lock screen"; exit 1; }

  # The lock screen: its units restart no matter how often it dies, and the
  # daemon drives the same config the lock unit runs.
  for unit in strata-lock.service strata-lockd.service; do
    grep -qx 'Restart=always' "$units/$unit" \
      || { echo "$unit does not always restart"; exit 1; }
    grep -qx 'StartLimitIntervalSec=0' "$units/$unit" \
      || { echo "$unit can hit the start rate limit"; exit 1; }
  done
  lock=$(grep -o '/nix/store/[^ ]*/share/strata/lock' "$units/strata-lock.service" | head -n1)
  grep -qF -- "daemon --quickshell" "$units/strata-lockd.service" \
    || { echo "strata-lockd.service does not run the daemon"; exit 1; }
  grep -qF -- "--config $lock" "$units/strata-lockd.service" \
    || { echo "strata-lockd drives a different config than strata-lock runs"; exit 1; }
  grep -q 'property real scale: 1.25' "$lock/Theme.qml" \
    || { echo "the lock screen's Theme.qml lacks the scale"; exit 1; }
  for file in shell.qml Auth.qml LockSurface.qml Counts.qml LockConfig.qml; do
    test -e "$lock/$file" || { echo "lock config lacks $file"; exit 1; }
  done
  grep -q 'property bool fingerprint: true' "$lock/LockConfig.qml" \
    || { echo "fingerprint unlock is not switched on"; exit 1; }
  grep -q '^auth *requisite *pam_unix.so$' "$lock/pam.d/password" \
    || { echo "password stack lacks pam_unix"; cat "$lock/pam.d/password"; exit 1; }
  grep -q 'pam_gnome_keyring.so$' "$lock/pam.d/password" \
    || { echo "password stack lacks pam_gnome_keyring"; exit 1; }
  if grep -q nullok "$lock/pam.d/password"; then
    echo "password stack accepts empty passwords"; exit 1
  fi
  grep -q 'pam_fprintd.so max-tries=1$' "$lock/pam.d/fingerprint" \
    || { echo "fingerprint stack lacks pam_fprintd"; exit 1; }
  for module in $(grep -oh '/nix/store/[^ ]*\.so' "$lock"/pam.d/*); do
    test -e "$module" || { echo "PAM module $module does not exist"; exit 1; }
  done

  # The start-locked command is one store path, runnable and pointing at
  # the same lock config.
  test -x ${lockCommand} || { echo "lock.command is not executable"; exit 1; }
  grep -qF -- "lock --quickshell" ${lockCommand} \
    || { echo "lock.command does not run strata-lockd lock"; exit 1; }
  grep -qF -- "--config $lock" ${lockCommand} \
    || { echo "lock.command locks a different config"; exit 1; }

  # The palette bind toggles the instance strata-shell.service runs:
  # quickshell finds an instance by its config path, so any other path would
  # silently do nothing.
  grep -qE -- ${pkgs.lib.escapeShellArg paletteBind} "$hypr" \
    || { echo "no palette bind on ALT+Space"; exit 1; }
  grep -qF -- "ipc -p $shell call palette toggle" "$hypr" \
    || { echo "the palette bind does not target the running shell config"; exit 1; }

  # Esc returns from a space, from a submap and nowhere else. The submap
  # repeats every other strata bind, since a submap passes no others through
  # (a stuck user could not open the palette), and an Escape outside the
  # submaps would be bound globally and break every app.
  ${submapHelpers}
  ${pkgs.lib.concatMapStrings
    (space: ''
      block=$(submap_block strata-${space})
      test -n "$block" || { echo "no strata-${space} submap"; exit 1; }
      for want in ${pkgs.lib.escapeShellArgs (submapContent space)}; do
        grep -qF -- "$want" <<<"$block" \
          || { echo "strata-${space} lacks: $want"; echo "$block"; exit 1; }
      done
      grep -qE -- ${pkgs.lib.escapeShellArg paletteBind} <<<"$block" \
        || { echo "strata-${space} lacks the palette bind"; exit 1; }
    '')
    [
      "comms"
      "research"
    ]
  }
  if outside_submaps | grep -q Escape; then
    echo "Escape is bound outside a submap:"; outside_submaps | grep Escape; exit 1
  fi
  ${pkgs.lib.getExe pkgs.jq} -e '
    .submaps == { "special:comms": "strata-comms", "special:research": "strata-research" }
  ' "$core" >/dev/null || { echo "strata-core does not know the submaps:"; cat "$core"; exit 1; }

  ${verifyScript}

  echo "--- $hypr"
  cat "$hypr"
  ${pkgs.lib.concatMapStrings (line: ''
    grep -qF -- ${pkgs.lib.escapeShellArg line} "$hypr" \
      || { echo ${pkgs.lib.escapeShellArg "missing from ${hyprFile}: ${line}"}; exit 1; }
  '') expected}

  touch $out
''
