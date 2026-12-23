# Notifications: the focus-mode and notification-centre bindings, and the
# per-app rules (#248), which services.nix hands strata-core in its config.
# The notification server itself runs inside strata-core, and the toasts and
# the notification centre inside the shell.
{
  lib,
  config,
  strataShellConfig,
  ...
}:
let
  cfg = config.programs.strata;

  # The full store path rather than `strata` from PATH: Hyprland's exec
  # environment is whatever started the compositor, which need not include
  # the home profile.
  toggleFocus = "${lib.getExe' cfg.package "strata"} notifications focus";

  # The notification centre (#105) lives in the shell (shell/notifications):
  # the bind asks the running shell to toggle it through `quickshell ipc`,
  # like the inbox's. strata-shell.service's own config path (services.nix):
  # `quickshell ipc` finds the running instance by it.
  toggleCentre = "${lib.getExe' cfg.quickshellPackage "quickshell"} ipc -p ${strataShellConfig} call notifications toggle";
in
{
  options.programs.strata.notifications = {
    mute = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "Spotify" ];
      description = ''
        Apps whose notifications go only to the history, already read: no
        toast, nothing unread, critical ones included. By the app name the
        notification centre and `strata notifications list` show, or by its
        desktop entry id (a portal app's id, `org.gnome.Fractal`), in any
        case. The centre (`m`) and `strata notifications rule` cannot change
        these; an app in both lists is muted.
      '';
    };
    noToasts = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "Slack" ];
      description = ''
        Apps whose notifications never toast, critical ones included: they go
        to the history unread, and still light the status line. Named as for
        `mute`.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    # Toggles focus mode for the focused project: normal notifications go
    # straight to the history, critical ones and the project's own agents
    # still interrupt.
    programs.strata.binds.focus-mode = {
      key = lib.mkDefault "F";
      lua = ''hl.dsp.exec_cmd("${toggleFocus}")'';
      hyprlang = "exec, ${toggleFocus}";
    };

    # Opens and closes the notification centre: Mod+N (Alt+N with the
    # author's modifier; Super+N by default).
    programs.strata.binds.notifications = {
      key = lib.mkDefault "N";
      lua = lib.mkDefault ''hl.dsp.exec_cmd("${toggleCentre}")'';
      hyprlang = lib.mkDefault "exec, ${toggleCentre}";
    };
  };
}
