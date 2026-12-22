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
{
  lib,
  config,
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
  };

  config = lib.mkIf (cfg.enable && sc.enable) {
    programs.strata.binds.scratch = {
      key = lib.mkDefault sc.key;
      lua = lib.mkDefault ''hl.dsp.exec_cmd("${toggle}")'';
      hyprlang = lib.mkDefault "exec, ${toggle}";
    };

    wayland.windowManager.hyprland.settings = lib.mkIf cfg.hyprland.enable (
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
