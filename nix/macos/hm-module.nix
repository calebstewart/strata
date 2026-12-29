# strata on macOS (#601): the daemon as a launchd agent, and the `strata`
# command. Imported by ../hm-module.nix, whose options it shares.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  terminal = lib.getName cfg.terminal.package;
in
{
  options.programs.strata.macos.terminalCommand = lib.mkOption {
    type = with lib.types; nullOr (nonEmptyListOf str);
    default =
      if
        lib.elem terminal [
          "ghostty"
          "ghostty-bin"
        ]
      then
        null
      else
        [
          "/usr/bin/open"
          "-na"
          terminal
          "--args"
          "--working-directory={dir}"
        ];
    defaultText = lib.literalMD ''
      for Ghostty, `null`; else `open -na` with {option}`terminal.package`'s
      name and `--working-directory={dir}`
    '';
    example = [
      "/usr/bin/open"
      "-na"
      "kitty"
      "--args"
      "--directory={dir}"
    ];
    description = ''
      On macOS, the command that opens a project's first terminal. `{dir}` is
      replaced by the project's directory. `null` asks Ghostty for a window by
      AppleScript: `open -na` starts a second Ghostty, which also restores the
      first one's windows. macOS asks once whether strata may control Ghostty.
    '';
  };

  config = lib.mkIf (cfg.enable && pkgs.stdenv.hostPlatform.isDarwin) {
    home.packages = [ cfg.package ];

    launchd.agents.strata-core = {
      enable = true;
      config = {
        ProgramArguments = [
          (lib.getExe' cfg.package "strata-core-macos")
          "--config"
          "${(pkgs.formats.json { }).generate "strata-core-macos.json" (
            {
              aerospace = lib.getExe' cfg.aerospace.package "aerospace";
            }
            // lib.optionalAttrs (cfg.macos.terminalCommand != null) {
              terminal = cfg.macos.terminalCommand;
            }
          )}"
        ];
        KeepAlive = true;
        RunAtLoad = true;
        StandardErrorPath = "${config.home.homeDirectory}/Library/Logs/strata-core.log";
      };
    };
  };
}
