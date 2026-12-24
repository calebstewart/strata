# Design mode's viewer (nix/design.nix): the command strata-core starts it
# with, and the Hyprland window rule that keeps its windows from taking
# focus when they map.
#
# The viewer runs a patched build of {option}`programs.strata.quickshellPackage`
# with QtWebEngine and QtWebChannel from this `pkgs`, so it is built here
# rather than taken from the flake's packages: both must be built against
# the same Qt.
#
# Declares its own options (like agents.nix), since they only matter here.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  design = cfg.agents.design;
  hyprland = config.wayland.windowManager.hyprland;
  isLua = (hyprland.configType or "hyprlang") == "lua";

  viewer = pkgs.callPackage ../design.nix {
    quickshell = cfg.quickshellPackage;
    themePalette = cfg.palette;
    uiScale = cfg.ui.scale;
    uiFonts = lib.mapAttrs (_: font: font.family) cfg.fonts;
  };

  # The Qt the Quickshell build links, to compare with the QtWebEngine the
  # viewer loads into it.
  quickshellQt = lib.findFirst (p: (p.pname or "") == "qtbase") null (
    cfg.quickshellPackage.buildInputs or [ ]
  );

  # The app id the viewer sets (`//@ pragma AppId strata-design`). Tiled
  # like the agent window, and never focused when it maps: a design opens
  # or reloads while you type elsewhere. strata-core moves it to the
  # agent's project (by its title, `strata-design:<agent>`).
  appId = "^strata-design$";
in
{
  options.programs.strata.agents.design = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = cfg.agents.host.enable;
      defaultText = lib.literalExpression "config.programs.strata.agents.host.enable";
      description = ''
        Design mode's viewer: a separate Quickshell process with QtWebEngine
        that shows each hosted agent's open design (`strata agent design`,
        or the agent's `strata_design_open`) in a window on the agent's
        project. strata-core starts it while a design is open, and it exits
        when the last one closes. Without it, designs can still be opened,
        but nothing shows them.

        It runs a build of {option}`programs.strata.quickshellPackage` with
        a one-line patch (Chromium needs a non-empty argv), compiled here
        rather than taken from the binary cache. `strata-shell` and the lock
        screen keep the unpatched build and never load QtWebEngine.
      '';
    };

    # What the agent window's approve bar asks for (#386,
    # crates/strata-core/src/agents/approve.rs). A project's own setting
    # (`strata project approve`, the palette) wins over these.
    approve = {
      pullRequest = lib.mkOption {
        type = lib.types.nullOr lib.types.bool;
        default = null;
        description = ''
          Whether approving a design asks the agent to open a pull request
          after implementing it. `null`: when the project's `origin` is on
          github.com.
        '';
      };
      codeReview = lib.mkOption {
        type = lib.types.nullOr lib.types.bool;
        default = null;
        description = ''
          Whether approving a design asks the agent to start code review
          once it is done. `null`: when the project's `origin` is on
          github.com.
        '';
      };
      message = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        example = "Approved. Implement it and open a PR.";
        description = ''
          The whole message approving a design sends, in place of the one
          built from {option}`pullRequest` and {option}`codeReview` (which
          then do nothing, and the approve bar shows no chips for them).
        '';
      };
    };

    command = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      readOnly = true;
      internal = true;
      description = "The viewer's command, as strata-core's `design.viewer` takes it. Set by the module.";
    };
  };

  config = lib.mkMerge [
    { programs.strata.agents.design.command = [ (lib.getExe viewer) ]; }

    (lib.mkIf (cfg.enable && design.enable) {
      warnings = lib.optional (quickshellQt != null && quickshellQt.version != pkgs.qt6.qtbase.version) ''
        programs.strata.quickshellPackage is built against Qt ${quickshellQt.version}, but the
        design viewer loads QtWebEngine for Qt ${pkgs.qt6.qtbase.version} (pkgs.qt6). They must match,
        or the viewer fails to start: build Quickshell from the same nixpkgs, or turn off
        programs.strata.agents.design.enable.'';
    })

    (lib.mkIf (cfg.enable && design.enable && cfg.hyprland.enable) {
      wayland.windowManager.hyprland.settings =
        if isLua then
          {
            window_rule = [
              {
                match.class = appId;
                tile = true;
                no_initial_focus = true;
              }
            ];
          }
        else
          {
            windowrule = [
              "tile on, match:class ${appId}"
              "no_initial_focus on, match:class ${appId}"
            ];
          };
    })
  ];
}
