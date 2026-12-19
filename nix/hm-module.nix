# Home-Manager module: `programs.strata`.
#
# Takes `self` so the package defaults can point at this flake's own outputs
# without the consumer applying the overlay. flake.nix wraps the result with a
# `_file` so the options keep a source position.
{ self }:
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  system = pkgs.stdenv.hostPlatform.system;
  ownPackages = self.packages.${system};
  theme = import ./theme.nix { inherit lib; };

  hyprland = config.wayland.windowManager.hyprland;

  # The shell config with this home's palette and scale baked into Theme.qml.
  shellConfig = "${
    cfg.shellPackage.override {
      themePalette = cfg.palette;
      uiScale = cfg.ui.scale;
    }
  }/share/strata/shell";

  colours = theme.roles cfg.palette;

  # "zones" has no layout of its own in Hyprland. Until strata-core places
  # windows into zones itself (#3), master is the closest built-in shape:
  # one large area plus a stack.
  hyprLayout =
    {
      scrolling = "scrolling";
      zones = "master";
    }
    .${cfg.layout};

  # The compositor settings strata depends on: no gaps, 1px borders, the
  # layout, and border colours from the palette. Each is mkDefault so a host
  # can still override one, but a config that sets these at normal priority
  # (rather than mkDefault) will win silently, so check for that when strata
  # looks wrong.
  borderColours = {
    active_border = lib.mkDefault "rgba(${colours.accent}ff)";
    inactive_border = lib.mkDefault "rgba(${colours.surfaceHigh}ff)";
  };

  isLua = (hyprland.configType or "hyprlang") == "lua";

  hyprSettings = {
    general = {
      gaps_in = lib.mkDefault 0;
      gaps_out = lib.mkDefault 0;
      border_size = lib.mkDefault 1;
      layout = lib.mkDefault hyprLayout;
    }
    # Lua takes `col` as a nested table; hyprlang spells the key with a dot.
    // (
      if isLua then
        { col = borderColours; }
      else
        lib.mapAttrs' (name: lib.nameValuePair "col.${name}") borderColours
    );

    decoration.rounding = lib.mkDefault 0;

    # Two columns visible on a laptop screen. Only read by the scrolling
    # layout, so harmless under "zones".
    scrolling.column_width = lib.mkDefault 0.5;
  };
in
{
  options.programs.strata = {
    enable = lib.mkEnableOption "the strata desktop (daemon, CLI and Quickshell UI)";

    package = lib.mkOption {
      type = lib.types.package;
      default = ownPackages.strata;
      defaultText = lib.literalExpression "strata.packages.\${system}.strata";
      description = "Package providing `strata-core` (the daemon) and `strata` (the CLI).";
    };

    shellPackage = lib.mkOption {
      type = lib.types.package;
      default = ownPackages.strata-shell;
      defaultText = lib.literalExpression "strata.packages.\${system}.strata-shell";
      description = ''
        The Quickshell configuration. It must accept `themePalette` and `uiScale`
        through `.override`, which is how {option}`palette` and
        {option}`ui.scale` reach it.
      '';
    };

    quickshellPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.quickshell;
      defaultText = lib.literalExpression "pkgs.quickshell";
      description = "Quickshell build that runs the UI.";
    };

    palette = lib.mkOption {
      type = lib.types.attrsOf (lib.types.strMatching "[0-9a-fA-F]{6}");
      default = theme.defaultPalette;
      defaultText = lib.literalMD "Catppuccin Mocha";
      example = lib.literalExpression "config.colorScheme.palette";
      description = ''
        base16 palette (`base00` to `base0F`, six hex digits, no `#`) that
        every strata colour is derived from. A nix-colors
        `config.colorScheme.palette` can be passed as-is.
      '';
    };

    layout = lib.mkOption {
      type = lib.types.enum [
        "scrolling"
        "zones"
      ];
      default = "scrolling";
      description = ''
        How a project's windows are arranged on this machine.

        - `scrolling`: full-height columns in a horizontal strip
          (Hyprland's built-in scrolling layout). For small screens.
        - `zones`: agents, terminal and browser side by side. Until
          strata-core places windows itself, this is Hyprland's master
          layout.
      '';
    };

    ui.scale = lib.mkOption {
      type = lib.types.numbers.positive;
      default = 1.0;
      example = 1.25;
      description = ''
        Scale for strata's own UI (overlay, palette, toasts), on top of the
        monitor scale. Monitor scaling stays in the Hyprland monitor config.
      '';
    };

    hyprland.enable = lib.mkOption {
      type = lib.types.bool;
      default = hyprland.enable;
      defaultText = lib.literalExpression "config.wayland.windowManager.hyprland.enable";
      description = ''
        Write strata's compositor settings (gaps, borders, layout, border
        colours) into home-manager's Hyprland config. Works with both
        `configType = "lua"` and the hyprlang format.
      '';
    };

    systemd.autostart = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Start `strata.target` with the graphical session. Turn this off to
        install strata beside another shell and start it by hand with
        `systemctl --user start strata.target`.
      '';
    };
  };

  config = lib.mkIf cfg.enable (
    lib.mkMerge [
      {
        assertions = [
          {
            assertion = pkgs.stdenv.hostPlatform.isLinux;
            message = "programs.strata only runs on Linux.";
          }
          {
            assertion = theme.missingSlots cfg.palette == [ ];
            message = "programs.strata.palette is missing ${lib.concatStringsSep ", " (theme.missingSlots cfg.palette)}.";
          }
        ];

        home.packages = [ cfg.package ];

        xdg.configFile."strata/theme.json".text = theme.mkThemeJson {
          inherit (cfg) palette;
          inherit (cfg.ui) scale;
        };

        systemd.user.targets.strata = {
          Unit = {
            Description = "strata desktop";
            Documentation = [ "https://github.com/calebstewart/strata" ];
            BindsTo = [ "graphical-session.target" ];
            After = [ "graphical-session.target" ];
          };
          Install.WantedBy = lib.optional cfg.systemd.autostart "graphical-session.target";
        };

        systemd.user.services.strata-core = {
          Unit = {
            Description = "strata desktop daemon";
            PartOf = [ "strata.target" ];
            After = [ "graphical-session.target" ];
          };
          Service = {
            ExecStart = lib.getExe' cfg.package "strata-core";
            Restart = "on-failure";
          };
          Install.WantedBy = [ "strata.target" ];
        };

        systemd.user.services.strata-shell = {
          Unit = {
            Description = "strata Quickshell UI";
            PartOf = [ "strata.target" ];
            After = [
              "graphical-session.target"
              "strata-core.service"
            ];
            Wants = [ "strata-core.service" ];
            # A new palette or scale is a new store path, so a switch
            # restarts the shell.
            X-Restart-Triggers = [ shellConfig ];
          };
          Service = {
            ExecStart = "${lib.getExe' cfg.quickshellPackage "quickshell"} -p ${shellConfig}";
            Restart = "on-failure";

            # Restarting the UI must not kill what it launched. Quickshell
            # leaves spawned processes in its own cgroup, and systemd's default
            # KillMode=control-group would SIGTERM all of them (caelestia hit
            # exactly this with Chromium). The palette (#8) should also start
            # apps in their own scopes; this is the safety net.
            KillMode = "process";
          };
          Install.WantedBy = [ "strata.target" ];
        };
      }

      (lib.mkIf cfg.hyprland.enable {
        # home-manager's Lua config nests Hyprland's settings under `config`
        # (hl.config); the hyprlang format takes them at the top level.
        wayland.windowManager.hyprland.settings =
          if isLua then { config = hyprSettings; } else hyprSettings;
      })
    ]
  );
}
