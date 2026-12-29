# The flake's outputs for macOS (#601).
{
  self,
  pkgs,
  home-manager,
  formatter,
}:
let
  strata = pkgs.callPackage ../package.nix {
    rev = self.shortRev or self.dirtyShortRev or null;
  };

  homeModule = {
    _file = "${self}/nix/macos/hm-module.nix";
    imports = [ (import ./hm-module.nix { inherit self; }) ];
  };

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
  inherit homeModule;

  packages = {
    inherit strata;
    default = strata;
  };

  formatter = formatter pkgs;

  checks = {
    inherit strata;
    strata-tests = pkgs.callPackage ../package.nix { testsOnly = true; };

    # A full home configuration with strata enabled.
    hm-darwin = (home { }).activationPackage;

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
            "shift"
            "alt"
          ];
          programs.strata.binds.mine = {
            key = "tab";
            command = "close";
          };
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
          mode.main.binding.alt-tab = previous;
        };
      assert
        kept == {
          gaps.inner.horizontal = 5;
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
