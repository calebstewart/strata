# The palette's key bindings: the palette (#8) and its clipboard history
# mode (#242).
#
# The palette itself lives in the shell (shell/palette); a bind only has to
# ask the running shell to toggle it, which `quickshell ipc` does. IPC rather
# than a GlobalShortcut because this is then an ordinary Hyprland bind like
# every other strata bind: it shows up in `programs.strata.binds`, can be
# rebound or dropped by name, and works the same in both config formats.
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
  ipc = "${lib.getExe' cfg.quickshellPackage "quickshell"} ipc -p ${strataShellConfig} call palette";
  toggle = "${ipc} toggle";
  # The palette's clipboard history mode (#242).
  clipboard = "${ipc} clipboard";
in
{
  config = lib.mkIf cfg.enable {
    programs.strata.binds.palette = {
      # Alt+Space with the author's modifier; Super+Space by default.
      key = lib.mkDefault "Space";
      lua = lib.mkDefault ''hl.dsp.exec_cmd("${toggle}")'';
      hyprlang = lib.mkDefault "exec, ${toggle}";
    };
    programs.strata.binds.clipboard = lib.mkIf cfg.clipboard.history {
      key = lib.mkDefault "V";
      lua = lib.mkDefault ''hl.dsp.exec_cmd("${clipboard}")'';
      hyprlang = lib.mkDefault "exec, ${clipboard}";
    };
  };
}
