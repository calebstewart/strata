# strata's keymap: windows, columns, projects and the session, on
# {option}`programs.strata.modifier`. The keys that belong to one feature
# (palette, spaces, focus mode, overlay) live with that feature; this file has
# the rest, the keys a desktop needs that no single feature owns.
#
# Built around strata's model rather than a classic desktop's: a project is a
# named workspace, so there are no numbered workspaces (the palette and
# `Mod+Tab` switch projects, on the focused monitor), and the window keys move
# through the layout: the main area and side column of strata's own
# (./layout.lua), or the scrolling layout's columns.
#
# Every binding is an ordinary `programs.strata.binds` entry at `mkDefault`,
# so a host rebinds one (`binds.close-window.key = "W"`) or drops it
# (`binds.screenshot-region.enable = false`) by name.
{
  lib,
  config,
  pkgs,
  strataShellConfig,
  strataLockConfig,
  ...
}:
let
  cfg = config.programs.strata;
  mod = cfg.modifier;
  appUnit = import ./app-unit.nix { inherit lib; };

  # The two config formats spell a dispatcher differently; `dsp` takes both.
  dsp = lua: hyprlang: { inherit lua hyprlang; };
  exec = command: dsp ''hl.dsp.exec_cmd("${command}")'' "exec, ${command}";
  layoutMsg = msg: dsp ''hl.dsp.layout("${msg}")'' "layoutmsg, ${msg}";

  # strata's layout (#442) takes its own messages (./layout.lua), so the
  # keys do not depend on where Hyprland finds a window by geometry: a side
  # window waiting off-screen is never the one a direction lands on.
  isLua = (config.wayland.windowManager.hyprland.configType or "hyprlang") == "lua";
  strataLayout = isLua && (cfg.layout == "strata" || cfg.layout == "zones");
  byLayout = strataMsg: other: if strataLayout then layoutMsg strataMsg else other;

  hyprDirection = {
    left = "l";
    right = "r";
    up = "u";
    down = "d";
  };
  focus =
    dir:
    let
      d = hyprDirection.${dir};
    in
    dsp ''hl.dsp.focus({ direction = "${d}" })'' "movefocus, ${d}";
  moveWindow =
    dir:
    let
      d = hyprDirection.${dir};
    in
    dsp ''hl.dsp.window.move({ direction = "${d}" })'' "movewindow, ${d}";

  strata = lib.getExe' cfg.package "strata";
  jq = lib.getExe pkgs.jq;
  wpctl = lib.getExe' pkgs.wireplumber "wpctl";
  brightnessctl = lib.getExe pkgs.brightnessctl;
  playerctl = lib.getExe pkgs.playerctl;
  loginctl = "${pkgs.systemd}/bin/loginctl";
  quickshell = lib.getExe' cfg.quickshellPackage "quickshell";

  # A hardware key's command, then the volume and brightness pill for `kind`
  # (volume or mic; shell/osd): after the command, so the shell reads the new
  # level. `quickshell ipc` finds the running shell by strata-shell.service's
  # own config path (services.nix); with no shell running the key still
  # works, it just shows nothing.
  #
  # With strata's lock screen, the same call goes to it as well (#276): its
  # session-lock surfaces cover strata-shell's pill, so while locked it shows
  # its own (shell/lock/LockOsd.qml), and while unlocked it ignores the call.
  # The calls run side by side, so a key press takes no longer for the
  # second.
  osdConfigs = [ strataShellConfig ] ++ lib.optional cfg.lock.enable strataLockConfig;
  osdCalls = osdCallsAnd "";
  # `also`: lines started beside the calls, each ending in `&`.
  osdCallsAnd =
    also: args:
    also
    + lib.concatMapStrings (
      shellConfig: "${quickshell} ipc -p ${shellConfig} call osd ${args} >/dev/null 2>&1 &\n"
    ) osdConfigs
    + "wait\n";
  withOsd = withOsdAnd "";
  withOsdAnd =
    also: kind: command:
    "${pkgs.writeShellScript "strata-key-${kind}" ''
      "$@"
      ${osdCallsAnd also kind}
    ''} ${command}";

  # The volume keys' sound (#422, `notifications.sound.events.volume`): strata-core plays it once `wpctl` has returned, so at the new
  # level, on the default sink, the one the keys change. Beside the pill's
  # calls, so the key takes no longer, and with no strata-core running it
  # fails quietly. Off, the script has no such line. A held key's sounds
  # are kept apart in strata-core, which also applies the lock, a screencast
  # and strata's own level. The mute key calls it too: muting, the sink is
  # silent, so only unmuting is heard.
  volumeSound =
    let
      sound = cfg.notifications.sound;
    in
    lib.optionalString (
      sound.enable && sound.events.volume.enable
    ) "${strata} sound volume-changed >/dev/null 2>&1 &\n";
  volumeWithOsd = withOsdAnd volumeSound "volume";
  # brightnessctl's own report of the level it set (`-m`: device, class,
  # current, percent, max), so the pill shows the device that changed, not
  # whichever backlight sysfs lists first.
  brightnessWithOsd =
    step:
    "${pkgs.writeShellScript "strata-key-brightness" ''
      out=$(${brightnessctl} -m set "$1") || exit
      IFS=, read -r _ _ _ percent _ <<<"$out"
      percent=''${percent%\%}
      [ -n "$percent" ] || exit 0
      ${osdCalls ''brightness "$percent"''}
    ''} ${step}";

  # strata's own sound level and mute (#425): `strata sound` changes it in
  # strata-core (which plays a preview at each press, a held key's kept
  # apart as the volume keys' sound is, #477) and reports the result, which goes to the "sounds" pill as a percent and
  # the mute, as brightness does: the lock process has no strata-core
  # connection to read it from.
  soundsWithOsd =
    name: args:
    "${pkgs.writeShellScript "strata-key-sounds-${name}" ''
      out=$(${strata} --json sound "$@") || exit
      read -r percent muted <<<"$(${jq} -r '"\(.level * 100 | round) \(.muted)"' <<<"$out")"
      [ -n "$percent" ] || exit 0
      ${osdCalls ''sounds "$percent" "$muted"''}
    ''} ${args}";

  # A terminal in the focused project's directory, or in $HOME when the
  # workspace is no project's. In its own scope like the terminals strata-core
  # starts, named the same way (`app-strata-<terminal id>-<random>.scope`,
  # app-unit.nix), and on the project's workspace, so strata-core remembers it
  # and brings it back after a reboot.
  projectTerminal = pkgs.writeShellScript "strata-terminal" ''
    dir=$(${strata} --json project list 2>/dev/null \
      | ${jq} -r 'first(.[] | select(.active) | .path) // empty')
    [ -d "$dir" ] || dir=$HOME
    suffix=$(printf '%04x%04x' "$RANDOM" "$RANDOM")
    exec ${pkgs.systemd}/bin/systemd-run --user --scope --quiet --collect \
      --unit=${lib.escapeShellArg (appUnit.scopePrefix cfg.terminal.appId)}"$suffix" -- \
      ${lib.getExe cfg.terminal.package} --working-directory "$dir"
  '';

  # Every field at mkDefault, so a host can override any one of them.
  bind = attrs: lib.mapAttrs (_: lib.mkDefault) ({ mods = [ mod ]; } // attrs);
  shifted =
    attrs:
    bind (
      {
        mods = [
          mod
          "SHIFT"
        ];
      }
      // attrs
    );
  # Hardware keys: no modifier (strata's sound keys add Shift), work on the
  # lock screen. The volume, mute, sound and brightness keys also show the
  # level briefly (withOsd, volumeWithOsd, soundsWithOsd, brightnessWithOsd).
  hardware =
    {
      repeat ? false,
    }:
    attrs:
    bind (
      {
        mods = [ ];
        flags = [ "locked" ] ++ lib.optional repeat "repeating";
      }
      // attrs
    );

  binds = {
    # Windows. h/j/k/l move through the columns (h/l) and through the windows
    # stacked in one column (j/k). Under strata's layout: h the main area,
    # l the side column, j/k the side column's windows, bringing one that
    # waits off-screen into view.
    focus-left = bind ({ key = "H"; } // byLayout "focus left" (focus "left"));
    focus-down = bind ({ key = "J"; } // byLayout "focus down" (focus "down"));
    focus-up = bind ({ key = "K"; } // byLayout "focus up" (focus "up"));
    focus-right = bind ({ key = "L"; } // byLayout "focus right" (focus "right"));

    # Shift moves instead: a whole column sideways, a window within its
    # column. Under strata's layout, sideways swaps the focused window with
    # the main one (and back), and up and down reorder the side column.
    move-column-left = shifted ({ key = "H"; } // byLayout "swap" (layoutMsg "swapcol l"));
    move-column-right = shifted ({ key = "L"; } // byLayout "swap" (layoutMsg "swapcol r"));
    move-window-down = shifted ({ key = "J"; } // byLayout "move down" (moveWindow "down"));
    move-window-up = shifted ({ key = "K"; } // byLayout "move up" (moveWindow "up"));

    # Building columns: pull the next column's window into this one, or push
    # the focused window out into a column of its own. Scrolling only.
    consume-window = bind (
      {
        key = "bracketleft";
        enable = !strataLayout;
      }
      // layoutMsg "consume"
    );
    expel-window = bind (
      {
        key = "bracketright";
        enable = !strataLayout;
      }
      // layoutMsg "expel"
    );

    # Column width, stepping through `scrolling.explicit_column_widths`;
    # under strata's layout, the main area's share, by 5%.
    column-narrower = bind ({ key = "minus"; } // byLayout "ratio -0.05" (layoutMsg "colresize -conf"));
    column-wider = bind ({ key = "equal"; } // byLayout "ratio +0.05" (layoutMsg "colresize +conf"));

    close-window = bind ({ key = "Q"; } // dsp "hl.dsp.window.close()" "killactive,");
    fullscreen = shifted ({ key = "F"; } // dsp "hl.dsp.window.fullscreen()" "fullscreen, 0");
    toggle-floating = shifted (
      { key = "Space"; } // dsp ''hl.dsp.window.float({ action = "toggle" })'' "togglefloating,"
    );

    # Projects. strata-core keeps each monitor's history of projects, so
    # "previous" is the one this monitor showed before, skipping projects
    # closed or moved away since (Hyprland's own `previous` is one history
    # for every monitor, and is lost when a monitor is unplugged). The
    # palette reaches any other project.
    previous-project = bind ({ key = "Tab"; } // exec "${strata} project previous");
    move-to-previous-project = shifted ({ key = "Tab"; } // exec "${strata} window to-previous");
    # More than one monitor: send the project, or the window, to the next
    # one. Nothing happens with one.
    move-project-to-monitor = bind ({ key = "O"; } // exec "${strata} project move");
    move-window-to-monitor = shifted ({ key = "O"; } // exec "${strata} window move-monitor");
    terminal = bind ({ key = "Return"; } // exec "${projectTerminal}");

    # Session.
    lock = bind ({ key = "Backspace"; } // exec "${loginctl} lock-session");
    # Screenshots go to a temporary file; their toast offers Send to agent,
    # Save and Copy (crates/strata-core/src/screenshot.rs).
    screenshot-region = shifted ({ key = "R"; } // exec "${strata} screenshot region");
    screenshot-screen = shifted ({ key = "P"; } // exec "${strata} screenshot screen");
    screenshot-window = shifted ({ key = "W"; } // exec "${strata} screenshot window");

    volume-up = hardware { repeat = true; } (
      {
        key = "XF86AudioRaiseVolume";
      }
      // exec (volumeWithOsd "${wpctl} set-volume -l 1 @DEFAULT_AUDIO_SINK@ 5%+")
    );
    volume-down = hardware { repeat = true; } (
      {
        key = "XF86AudioLowerVolume";
      }
      // exec (volumeWithOsd "${wpctl} set-volume @DEFAULT_AUDIO_SINK@ 5%-")
    );
    volume-mute = hardware { } (
      {
        key = "XF86AudioMute";
      }
      // exec (volumeWithOsd "${wpctl} set-mute @DEFAULT_AUDIO_SINK@ toggle")
    );
    # strata's own sounds: Shift with the volume keys. Hyprland matches
    # modifiers exactly, so these leave the plain volume keys alone.
    sounds-up = hardware { repeat = true; } (
      {
        mods = [ "SHIFT" ];
        key = "XF86AudioRaiseVolume";
      }
      // exec (soundsWithOsd "up" "level +5")
    );
    sounds-down = hardware { repeat = true; } (
      {
        mods = [ "SHIFT" ];
        key = "XF86AudioLowerVolume";
      }
      // exec (soundsWithOsd "down" "level -5")
    );
    sounds-mute = hardware { } (
      {
        mods = [ "SHIFT" ];
        key = "XF86AudioMute";
      }
      // exec (soundsWithOsd "mute" "mute toggle")
    );
    mic-mute = hardware { } (
      {
        key = "XF86AudioMicMute";
      }
      // exec (withOsd "mic" "${wpctl} set-mute @DEFAULT_AUDIO_SOURCE@ toggle")
    );
    brightness-up = hardware { repeat = true; } (
      { key = "XF86MonBrightnessUp"; } // exec (brightnessWithOsd "5%+")
    );
    brightness-down = hardware { repeat = true; } (
      { key = "XF86MonBrightnessDown"; } // exec (brightnessWithOsd "5%-")
    );
    media-play = hardware { } ({ key = "XF86AudioPlay"; } // exec "${playerctl} play-pause");
    media-pause = hardware { } ({ key = "XF86AudioPause"; } // exec "${playerctl} play-pause");
    media-next = hardware { } ({ key = "XF86AudioNext"; } // exec "${playerctl} next");
    media-previous = hardware { } ({ key = "XF86AudioPrev"; } // exec "${playerctl} previous");
  };
in
{
  options.programs.strata.keymap.enable = lib.mkOption {
    type = lib.types.bool;
    default = true;
    description = ''
      strata's keymap for windows, columns, projects and the session (see
      `nix/hm/keymap.nix` for the keys). Each is a
      {option}`programs.strata.binds` entry, rebound or dropped by name. Turn
      this off to bring your own window-management keys; the keys of
      strata's own features (palette, spaces, focus mode) stay.
    '';
  };

  config = lib.mkIf (cfg.enable && cfg.keymap.enable) {
    programs.strata.binds = binds;
  };
}
