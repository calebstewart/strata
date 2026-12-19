# The agent inbox's key binding (#64).
#
# The inbox itself lives in the shell (shell/inbox): one glass panel over
# every project's hosted agents. The bind asks the running shell to toggle
# it through `quickshell ipc`, like the palette's (see palette.nix for why
# IPC). It is Mod+A; the agent window is Mod+Shift+A (agent-window.nix).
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
  toggle = "${lib.getExe' cfg.quickshellPackage "quickshell"} ipc -p ${strataShellConfig} call inbox toggle";
in
{
  config = lib.mkIf cfg.enable {
    programs.strata.binds.inbox = {
      # Alt+A with the author's modifier; Super+A by default.
      key = lib.mkDefault "A";
      lua = lib.mkDefault ''hl.dsp.exec_cmd("${toggle}")'';
      hyprlang = lib.mkDefault "exec, ${toggle}";
    };
  };
}
