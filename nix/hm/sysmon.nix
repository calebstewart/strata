# The system monitor's key binding (#397).
#
# The popup lives in the shell (shell/sysmon); strata-core samples only
# while it is open. The bind asks the running shell to toggle it through
# `quickshell ipc`, like the palette's (see palette.nix for why IPC).
{
  lib,
  config,
  strataShellConfig,
  ...
}:
let
  cfg = config.programs.strata;

  # strata-shell.service's own config path (services.nix): `quickshell ipc`
  # finds the running instance by it, so it must be the very same path.
  toggle = "${lib.getExe' cfg.quickshellPackage "quickshell"} ipc -p ${strataShellConfig} call sysmon toggle";
in
{
  config = lib.mkIf cfg.enable {
    programs.strata.binds.system-monitor = {
      # Alt+M with the author's modifier; Super+M by default.
      key = lib.mkDefault "M";
      lua = lib.mkDefault ''hl.dsp.exec_cmd("${toggle}")'';
      hyprlang = lib.mkDefault "exec, ${toggle}";
    };
  };
}
