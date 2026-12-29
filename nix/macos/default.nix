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
    hm-darwin =
      (home-manager.lib.homeManagerConfiguration {
        inherit pkgs;
        modules = [
          homeModule
          {
            home = {
              username = "test";
              homeDirectory = "/Users/test";
              stateVersion = "25.11";
            };
            programs.strata.enable = true;
          }
        ];
      }).activationPackage;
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
