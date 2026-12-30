# strata's keymap on macOS: windows, workspaces, projects and screenshots, as
# AeroSpace commands. ../hm/keymap.nix is the Linux one; a key that does the
# same on both has the same name and keys here.
#
# What differs: the numbered workspaces, which are Home, have keys, as there
# is no other way to them; and h, j, k and l go on to the next monitor at the
# edge of one, as AeroSpace has no side column to walk through.
#
# Every binding is a `programs.strata.binds` entry at `mkDefault`, so it is
# rebound (`binds.close-window.key = "w"`) or dropped (`.enable = false`) by
# name.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  strata = lib.getExe' cfg.package "strata";
  aerospace = lib.getExe' cfg.aerospace.package "aerospace";
  exec = command: "exec-and-forget ${command}";

  bind =
    key: command:
    lib.mapAttrs (_: lib.mkDefault) {
      inherit key;
      aerospace = command;
    };
  shifted =
    key: command:
    bind key command
    // {
      mods = lib.mkDefault [
        cfg.modifier
        "SHIFT"
      ];
    };

  # Runs `$1` on the `$2`th numbered workspace of the focused monitor. Which
  # those are depends on the monitors there are. A project's workspace is on
  # the same list, and has the palette.
  numbered = pkgs.writeShellScript "strata-numbered-workspace" ''
    name=$(${aerospace} list-workspaces --monitor focused \
      | /usr/bin/grep -xE '[1-9][0-9]*' | /usr/bin/sort -n | /usr/bin/sed -n "$2p")
    [ -z "$name" ] || exec ${aerospace} "$1" "$name"
  '';
  workspaces = lib.mergeAttrsList (
    map (n: {
      "workspace-${toString n}" = bind (toString (lib.mod n 10)) (
        exec "${numbered} workspace ${toString n}"
      );
      "move-to-workspace-${toString n}" = shifted (toString (lib.mod n 10)) (
        exec "${numbered} move-node-to-workspace ${toString n}"
      );
    }) (lib.range 1 10)
  );

  focus = "focus --boundaries all-monitors-outer-frame";
  move = "move --boundaries all-monitors-outer-frame";
  screenshot = args: exec "/usr/sbin/screencapture ${args} -c";
in
{
  config = lib.mkIf (cfg.enable && cfg.keymap.enable && pkgs.stdenv.hostPlatform.isDarwin) {
    programs.strata.binds = workspaces // {
      focus-left = bind "h" "${focus} left";
      focus-down = bind "j" "${focus} down";
      focus-up = bind "k" "${focus} up";
      focus-right = bind "l" "${focus} right";
      move-column-left = shifted "h" "${move} left";
      move-window-down = shifted "j" "${move} down";
      move-window-up = shifted "k" "${move} up";
      move-column-right = shifted "l" "${move} right";

      column-narrower = bind "minus" "resize smart -50";
      column-wider = bind "equal" "resize smart +50";
      # Each again turns it between side by side and stacked.
      layout-tiles = bind "slash" "layout tiles horizontal vertical";
      layout-accordion = bind "comma" "layout accordion horizontal vertical";

      close-window = bind "q" "close";
      fullscreen = shifted "f" "fullscreen";
      toggle-floating = shifted "space" "layout floating tiling";

      previous-project = bind "tab" (exec "${strata} project previous");
      # Not a numbered workspace, which AeroSpace keeps on its monitor.
      move-project-to-monitor = bind "o" "move-workspace-to-monitor --wrap-around next";
      move-window-to-monitor = shifted "o" "move-node-to-monitor --wrap-around --focus-follows-window next";
      # The daemon opens it, so that macOS asks about Ghostty only once.
      terminal = bind "enter" (exec "${strata} call terminal.open");

      screenshot-region = shifted "r" (screenshot "-i");
      screenshot-screen = shifted "p" (screenshot "");
      screenshot-window = shifted "w" (screenshot "-iW");

      service-mode = shifted "semicolon" "mode service";
    };

    # For when windows are not where they should be. Each key goes back to the
    # usual ones.
    programs.aerospace.settings = lib.mkIf cfg.aerospace.enable {
      mode.service.binding = lib.mapAttrs (_: command: lib.mkDefault [ command "mode main" ]) {
        esc = "reload-config";
        r = "flatten-workspace-tree";
        f = "layout floating tiling";
        backspace = "close-all-windows-but-current";
      };
    };
  };
}
