# The agent window's key binding (#63).
#
# The window itself lives in the shell (shell/agents): one per project, a
# normal window tiled on the project's workspace. The bind asks the running
# shell to open the focused project's window, focus it, or close it when it
# has focus, through `quickshell ipc` like the palette's (see palette.nix
# for why IPC). Closing it never stops an agent.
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
  toggle = "${lib.getExe' cfg.quickshellPackage "quickshell"} ipc -p ${strataShellConfig} call agents toggle";
in
{
  config = lib.mkIf cfg.enable {
    programs.strata.binds.agent-window = {
      # Alt+Shift+A with the author's modifier; Super+Shift+A by default.
      key = lib.mkDefault "A";
      mods = lib.mkDefault [
        cfg.modifier
        "SHIFT"
      ];
      lua = lib.mkDefault ''hl.dsp.exec_cmd("${toggle}")'';
      hyprlang = lib.mkDefault "exec, ${toggle}";
    };
  };
}
