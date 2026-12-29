# The flake's outputs for macOS (#601).
{
  self,
  pkgs,
  home-manager,
  formatter,
  homeModule,
  lib ? pkgs.lib,
}:
let
  strata = pkgs.callPackage ../package.nix {
    rev = self.shortRev or self.dirtyShortRev or null;
  };
  strata-sidecar = pkgs.callPackage ../sidecar.nix { };
  strata-app = pkgs.callPackage ../app.nix { };

  home =
    module:
    home-manager.lib.homeManagerConfiguration {
      inherit pkgs;
      modules = [
        homeModule
        module
        {
          home = {
            username = "test";
            homeDirectory = "/Users/test";
            stateVersion = "25.11";
          };
          programs.strata.enable = true;
        }
      ];
    };
in
{
  packages = {
    inherit strata strata-app strata-sidecar;
    default = strata;
  };

  formatter = formatter pkgs;

  checks = {
    inherit strata strata-app strata-sidecar;
    strata-tests = pkgs.callPackage ../package.nix { testsOnly = true; };

    # A full home configuration with strata enabled.
    hm-darwin = (home { }).activationPackage;

    # The same with the agent host.
    hm-darwin-agents =
      let
        made = home {
          programs.strata.agents.host = {
            enable = true;
            claude = "/Users/test/.local/bin/claude";
          };
        };
        daemon = lib.last made.config.launchd.agents.strata-core.config.ProgramArguments;
      in
      pkgs.runCommand "hm-darwin-agents" { nativeBuildInputs = [ pkgs.jq ]; } ''
        test -e ${made.activationPackage}
        jq -e '.agentsKeepAwake == {"enable": true, "maxHours": 4}' ${daemon}
        touch $out
      '';

    # The keys Strata.app holds: every enabled one, under any name, and one
    # AeroSpace would hold too is refused.
    hm-darwin-app =
      let
        made =
          module:
          home {
            imports = [
              { programs.aerospace.enable = true; }
              module
            ];
          };
        config = module: lib.last (made module).config.launchd.agents.strata-app.config.ProgramArguments;
        default = made { };
        rebound = config {
          programs.strata.binds = {
            palette.enable = false;
            clipboard.enable = false;
            mine = {
              key = "d";
              app = "palette";
            };
          };
        };
        plain = config {
          programs.strata.macos = {
            statusLine.enable = false;
            hideMenuBar = false;
          };
        };
        dock = module: (home module).config.targets.darwin.defaults."com.apple.dock".autohide;
        refused = module: !(builtins.tryEval (made module).activationPackage.drvPath).success;
        # Without a history its key is AeroSpace's to use.
        forgetful = made {
          programs.strata.clipboard.history = false;
          programs.aerospace.settings.mode.main.binding.alt-v = "layout tiling";
        };
        off = made {
          programs.strata.macos.app.enable = false;
          programs.strata.binds.palette.mods = [ "SUPER" ];
        };
        repurposed = made {
          programs.strata.binds.palette = {
            app = null;
            aerospace = "close";
          };
        };
      in
      assert !(default.config.programs.aerospace.settings.mode.main.binding ? alt-space);
      assert repurposed.config.programs.aerospace.settings.mode.main.binding.alt-space == "close";
      assert !refused { };
      assert (builtins.tryEval forgetful.activationPackage.drvPath).success;
      assert refused { programs.aerospace.settings.mode.main.binding.alt-v = "layout tiling"; };
      assert dock { };
      assert !dock { targets.darwin.defaults."com.apple.dock".autohide = false; };
      assert dock { programs.strata.macos.hideDock = false; } == null;
      assert !(off.config.launchd.agents ? strata-app);
      assert (builtins.tryEval off.activationPackage.drvPath).success;
      assert refused {
        programs.strata.binds.palette.mods = [
          "ALT"
          "SHIFT"
        ];
        programs.aerospace.settings.mode.main.binding.shift-alt-space = "layout tiling";
      };
      assert refused { programs.strata.binds.palette.aerospace = "close"; };
      assert refused {
        programs.strata.aerospace.enable = false;
        programs.strata.binds.mine = {
          key = "space";
          app = "palette";
        };
      };
      assert refused {
        programs.strata.macos.app.enable = false;
        programs.strata.binds.mine = {
          key = "d";
          app = "palette";
        };
      };
      pkgs.runCommand "hm-darwin-app" { nativeBuildInputs = [ pkgs.jq ]; } ''
        jq -e '.binds == [
          {"app": "clipboard", "key": "v", "mods": ["ALT"]},
          {"app": "palette", "key": "space", "mods": ["ALT"]}
        ]' ${config { }}
        jq -e '.clipboard | .enabled and .maxEntries == 100 and (.excludeApps | index("com.apple.Passwords") != null)' ${config { }}
        jq -e '.statusLine and .hideMenuBar and (.theme.attention | length == 6)' ${config { }}
        jq -e '(.statusLine or .hideMenuBar) | not' ${plain}
        jq -e '.binds == [{"app": "palette", "key": "d", "mods": ["ALT"]}]' ${rebound}
        jq -e '.theme | .dark and (.surface | test("^[0-9a-f]{6}$")) and (.projects | length > 0)' ${config { }}
        touch $out
      '';

    # What strata adds to AeroSpace's config, beside a user's own.
    hm-darwin-aerospace =
      let
        settings = module: (home module).config.programs.aerospace.settings;
        added = settings { programs.aerospace.enable = true; };
        kept = settings {
          programs.aerospace = {
            enable = true;
            settings = {
              gaps.inner.horizontal = 5;
              exec-on-workspace-change = [ "mine" ];
              mode.main.binding = {
                alt-tab = "workspace-back-and-forth";
                alt-h = "focus-monitor left";
              };
            };
          };
          programs.strata.binds.previous-project.mods = [
            "SHIFT"
            "ALT"
          ];
          programs.strata.binds.mine = {
            key = "tab";
            aerospace = "close";
          };
        };
        unlined = settings {
          programs.aerospace.enable = true;
          programs.strata.macos.statusLine.enable = false;
        };
        off = settings {
          programs.aerospace.enable = true;
          programs.strata.aerospace.enable = false;
        };
        previous = "exec-and-forget ${strata}/bin/strata project previous";
      in
      assert
        added == {
          exec-on-workspace-change = [
            "${strata}/bin/strata"
            "call"
            "wm.changed"
          ];
          gaps.outer.top = 3;
          mode.main.binding.alt-tab = previous;
        };
      assert unlined == removeAttrs added [ "gaps" ];
      assert
        (settings {
          programs.aerospace.enable = true;
          programs.aerospace.settings.gaps.outer.top = 8;
        }).gaps.outer.top == 8;
      assert
        kept == {
          gaps.inner.horizontal = 5;
          gaps.outer.top = 3;
          exec-on-workspace-change = [ "mine" ];
          mode.main.binding = {
            alt-h = "focus-monitor left";
            alt-tab = "workspace-back-and-forth";
            alt-shift-tab = previous;
          };
        };
      assert off == { };
      (home { programs.aerospace.enable = true; }).activationPackage;
  };

  devShells.default = pkgs.mkShell {
    name = "strata";
    inputsFrom = [ strata ];
    packages = with pkgs; [
      cargo
      rustc
      clippy
      rustfmt
      rust-analyzer
      cargo-nextest
      (formatter pkgs)
    ];
  };
}
