# Notifications: the focus-mode binding. The notification server itself runs
# inside strata-core and the toasts inside the shell, so there is nothing
# else to configure here.
{
  lib,
  config,
  ...
}:
let
  cfg = config.programs.strata;

  # The full store path rather than `strata` from PATH: Hyprland's exec
  # environment is whatever started the compositor, which need not include
  # the home profile.
  toggle = "${lib.getExe' cfg.package "strata"} notifications focus";
in
{
  config = lib.mkIf cfg.enable {
    # Toggles focus mode for the focused project: normal notifications go
    # straight to the history, critical ones and the project's own agents
    # still interrupt.
    programs.strata.binds.focus-mode = {
      key = lib.mkDefault "F";
      lua = ''hl.dsp.exec_cmd("${toggle}")'';
      hyprlang = "exec, ${toggle}";
    };
  };
}
