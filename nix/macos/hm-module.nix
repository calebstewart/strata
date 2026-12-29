# strata on macOS (#601): the daemon as a launchd agent, and
# the `strata` command. The Linux desktop has its own module (../hm-module.nix)
# and shares none of these options yet.
{ self }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
in
{
  options.programs.strata = {
    enable = lib.mkEnableOption "strata, a desktop for projects and coding agents";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.strata;
      defaultText = lib.literalExpression "strata.packages.\${system}.strata";
      description = "The package with strata-core-macos and the strata command.";
    };

    aerospacePackage = lib.mkPackageOption pkgs "aerospace" { };

    terminal = lib.mkOption {
      type = lib.types.nonEmptyListOf lib.types.str;
      default = [
        "/usr/bin/open"
        "-na"
        "Ghostty"
        "--args"
        "--working-directory={dir}"
      ];
      description = ''
        The command that opens a project's first terminal. `{dir}` is replaced
        by the project's directory.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = pkgs.stdenv.hostPlatform.isDarwin;
        message = "strata's homeModules.darwin is for macOS: use homeModules.default on Linux.";
      }
    ];

    home.packages = [ cfg.package ];

    launchd.agents.strata-core = {
      enable = true;
      config = {
        ProgramArguments = [
          (lib.getExe' cfg.package "strata-core-macos")
          "--config"
          "${(pkgs.formats.json { }).generate "strata-core-macos.json" {
            aerospace = lib.getExe' cfg.aerospacePackage "aerospace";
            inherit (cfg) terminal;
          }}"
        ];
        KeepAlive = true;
        RunAtLoad = true;
        StandardErrorPath = "${config.home.homeDirectory}/Library/Logs/strata-core.log";
      };
    };
  };
}
