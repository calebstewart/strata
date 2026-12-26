# The scratch terminal (#258): one floating Alacritty per project, shown over
# the workspace on a key and hidden again, styled to read like the palette.
#
# strata-core does the showing and hiding (crates/strata-core/src/project/
# scratch.rs, `strata scratch toggle`); this module contributes:
#
#   - the key, through `programs.strata.binds`;
#   - the window rules that make a `strata-scratch` window palette-like, in
#     both Hyprland config formats: floating, centred at the palette's top
#     offset, the palette's radius, the dim behind it, a pop-in, and
#     `stay_focused`, so `follow_mouse` cannot hand focus to whatever the
#     pointer crosses while it is up;
#   - the strength of that dim, the palette's (decoration.dim_around).
#
# The glass (opacity and padding) is passed to Alacritty on its command line
# by strata-core (services.nix, `scratch.args`), so the user's own Alacritty
# config is otherwise untouched. Click-outside is the shell's: a transparent
# layer with the scratch's box cut out of its input (shell/scratch).
#
# `scratch.backend = "panel"` is a prototype of the scratch as a panel the
# shell draws (shell/scratch/ScratchPanel.qml), with no window and so none
# of the window rules. Its shells live in a tmux server of strata's own,
# and this module writes that server's config: tmux made invisible.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  sc = cfg.scratch;
  theme = import ../theme.nix { inherit lib; };
  hyprland = config.wayland.windowManager.hyprland;
  isLua = (hyprland.configType or "hyprlang") == "lua";

  strata = lib.getExe' cfg.package "strata";
  toggle = "${strata} scratch toggle";

  match = "^${sc.class}$";
  # The palette's box, wider and taller: 70% x 55% of the monitor, centred,
  # its top at the palette's 9%.
  size = [
    "monitor_w*0.7"
    "monitor_h*0.55"
  ];
  move = [
    "monitor_w*0.15"
    "monitor_h*0.09"
  ];
  rounding = theme.tokens.radius.palette;
  # The palette's dim (Palette.qml: the background at 0.45).
  dim = 0.45;

  window = sc.backend == "alacritty";

  # The panel's tmux, so that nothing of tmux shows: no status line, no
  # prefix key and no key of its own, so every key reaches the program (a
  # tmux of the user's own, inside, sees its prefix), and Esc at once.
  # strata's server, by its socket name, with this file and never
  # ~/.tmux.conf.
  #
  # tmux draws on the alternate screen, so the history is tmux's, not the
  # terminal item's: `mouse on` gives the wheel to tmux, which scrolls it
  # (copy mode, left at the bottom). A drag there selects and copies to the
  # clipboard; Shift+drag is the terminal's own selection.
  paneShell = pkgs.writeShellScript "strata-scratch-shell" ''
    unset TMUX TMUX_PANE
    exec "''${SHELL:-/bin/sh}"
  '';
  tmuxConf = pkgs.writeText "strata-scratch-tmux.conf" ''
    set -g status off
    set -g prefix None
    set -g prefix2 None
    unbind-key -a -T prefix
    set -s escape-time 0
    set -g mouse on
    set -g history-limit 10000
    set -g default-terminal "tmux-256color"
    set -as terminal-features ",*:256:RGB"
    set -s copy-command ${lib.escapeShellArg (lib.getExe' pkgs.wl-clipboard "wl-copy")}
    # A session ends with its shell, and the server with its last session.
    set -g remain-on-exit off
    set -s exit-empty on
    # tmux marks its panes with TMUX, and a tmux started inside refuses to
    # nest. Nothing here is the user's tmux, so their shell does not see it.
    # A program's path and nothing else: tmux runs this line with the
    # user's shell (`$SHELL -c`), which may be fish or nushell.
    set -g default-command ${paneShell}
  '';
in
{
  options.programs.strata.scratch = {
    enable = lib.mkEnableOption "the scratch terminal, a floating terminal per project on a key" // {
      default = true;
    };

    key = lib.mkOption {
      type = lib.types.str;
      default = "grave";
      description = "Key that shows and hides the scratch terminal, with {option}`programs.strata.modifier`.";
    };

    class = lib.mkOption {
      type = lib.types.str;
      default = "strata-scratch";
      description = ''
        The window class scratch terminals get. The window rules match it,
        so it must differ from {option}`programs.strata.terminal` windows'
        class (Alacritty's default, `Alacritty`).
      '';
    };

    args = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [
        "-o"
        "window.opacity=${builtins.toJSON theme.tokens.glass.opacity}"
        "-o"
        "window.padding.x=${toString theme.tokens.space.l}"
        "-o"
        "window.padding.y=${toString theme.tokens.space.m}"
      ];
      defaultText = lib.literalExpression ''[ "-o" "window.opacity=0.78" "-o" "window.padding.x=16" "-o" "window.padding.y=12" ]'';
      description = ''
        Extra arguments for the scratch terminal, after strata's own
        (`--class`, `-T`, `--working-directory`). By default the glass
        surfaces' opacity and the theme's padding, as Alacritty `-o`
        overrides; Hyprland blurs what is behind it.
      '';
    };

    backend = lib.mkOption {
      type = lib.types.enum [
        "alacritty"
        "panel"
      ];
      default = "alacritty";
      description = ''
        What the scratch terminal is. `alacritty`: a terminal window that
        Hyprland floats ({option}`programs.strata.scratch.class` and
        {option}`programs.strata.scratch.args` are its).

        `panel` (experimental): a panel the shell draws, like the palette,
        with a terminal in it. Its shells run in a tmux server of strata's
        own, so a hidden scratch keeps its shell and history, through a
        restart of the shell too. tmux shows nothing of itself; the mouse
        wheel scrolls its history.
      '';
    };

    panel = {
      package = lib.mkOption {
        type = lib.types.package;
        default = pkgs.callPackage ../qmltermwidget.nix { };
        defaultText = lib.literalExpression "strata.packages.\${system}.strata-qmltermwidget";
        description = ''
          The terminal item of the `panel` backend, a QML plugin. It must
          be built against the Qt of
          {option}`programs.strata.quickshellPackage`, which loads it.
        '';
      };

      tmuxPackage = lib.mkPackageOption pkgs "tmux" { };

      tmux = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        internal = true;
        readOnly = true;
        default = [
          (lib.getExe sc.panel.tmuxPackage)
          "-L"
          "strata-scratch"
          "-f"
          "${tmuxConf}"
        ];
        description = "The command line of the panel backend's tmux server, for strata-core and the shell.";
      };
    };
  };

  config = lib.mkIf (cfg.enable && sc.enable) {
    programs.strata.binds.scratch = {
      key = lib.mkDefault sc.key;
      lua = lib.mkDefault ''hl.dsp.exec_cmd("${toggle}")'';
      hyprlang = lib.mkDefault "exec, ${toggle}";
    };

    wayland.windowManager.hyprland.settings = lib.mkIf (cfg.hyprland.enable && window) (
      if isLua then
        {
          config.decoration.dim_around = lib.mkDefault dim;
          window_rule = [
            {
              match.class = match;
              float = true;
              inherit size move rounding;
              dim_around = true;
              stay_focused = true;
              animation = "popin 97%";
            }
          ];
        }
      else
        {
          decoration.dim_around = lib.mkDefault dim;
          windowrule = map (effect: "${effect}, match:class ${match}") [
            "float on"
            "size ${lib.concatStringsSep " " size}"
            "move ${lib.concatStringsSep " " move}"
            "rounding ${toString rounding}"
            "dim_around on"
            "stay_focused on"
            "animation popin 97%"
          ];
        }
    );
  };
}
