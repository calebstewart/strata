# The palette's key binding (#8).
#
# The palette itself lives in the shell (shell/palette); a bind only has to
# ask the running shell to toggle it, which `quickshell ipc` does. IPC rather
# than a GlobalShortcut because this is then an ordinary Hyprland bind like
# every other strata bind: it shows up in `programs.strata.binds`, can be
# rebound or dropped by name, and works the same in both config formats.
{
  lib,
  config,
  ...
}:
let
  cfg = config.programs.strata;

  # The same shell config strata-shell.service runs (services.nix builds it
  # the same way, so it is the same store path). `quickshell ipc` finds the
  # running instance by config path, so this must match what the unit runs.
  shellConfig = "${
    cfg.shellPackage.override {
      themePalette = cfg.palette;
      uiScale = cfg.ui.scale;
    }
  }/share/strata/shell";

  toggle = "${lib.getExe' cfg.quickshellPackage "quickshell"} ipc -p ${shellConfig} call palette toggle";
in
{
  config = lib.mkIf cfg.enable {
    programs.strata.binds.palette = {
      # Alt+Space with the author's modifier; Super+Space by default.
      key = lib.mkDefault "Space";
      lua = ''hl.dsp.exec_cmd("${toggle}")'';
      hyprlang = "exec, ${toggle}";
    };
  };
}
