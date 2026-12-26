# Notifications: the focus-mode and notification-centre bindings, the
# per-app rules (#248) and the sounds (#387), which services.nix hands
# strata-core in its config.
# The notification server itself runs inside strata-core, and the toasts and
# the notification centre inside the shell.
{
  lib,
  config,
  pkgs,
  strataShellConfig,
  ...
}:
let
  cfg = config.programs.strata;
  sound = cfg.notifications.sound;

  # KDE apps' own sounds (#423): KNotifications plays an event's sound in
  # the app (libcanberra) and still sends the notification, with no sound
  # hint, so strata would add its own. kdeglobals' [Sounds] Enable is
  # KNotifications' global switch, read by running apps too. It is merged
  # in with kwriteconfig6, not linked, since KDE apps write kdeglobals
  # themselves. A marker in strata's state remembers that strata set it, so
  # turning the option off takes back only strata's own value.
  kconfig = pkgs.kdePackages.kconfig;
  kdeSoundsMarker = lib.escapeShellArg "${config.xdg.stateHome}/strata/kde-sounds-off";
  kdeSoundsKey = "--file kdeglobals --group Sounds --key Enable";

  # The full store path rather than `strata` from PATH: Hyprland's exec
  # environment is whatever started the compositor, which need not include
  # the home profile.
  toggleFocus = "${lib.getExe' cfg.package "strata"} notifications focus";

  # The notification centre (#105) lives in the shell (shell/notifications):
  # the bind asks the running shell to toggle it through `quickshell ipc`,
  # like the inbox's. strata-shell.service's own config path (services.nix):
  # `quickshell ipc` finds the running instance by it.
  toggleCentre = "${lib.getExe' cfg.quickshellPackage "quickshell"} ipc -p ${strataShellConfig} call notifications toggle";

  # One of strata's own event sounds (#420): a switch and the theme's name.
  eventSound =
    name: what:
    lib.mkOption {
      type = lib.types.submodule {
        options = {
          enable = lib.mkOption {
            type = lib.types.bool;
            default = true;
            description = "Play this sound.";
          };
          name = lib.mkOption {
            type = lib.types.str;
            default = name;
            description = "The sound theme name to play, falling back by dropping `-parts` as usual.";
          };
        };
      };
      default = { };
      description = what;
    };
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
    silent = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "Spotify" ];
      description = ''
        Apps whose notifications toast as usual but make no sound, even when
        the app asks strata for one. Named as for `mute`. An app in this list
        and another gets the other's rule.
      '';
    };

    sound = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = ''
          Play a sound when a notification toasts (or would, behind the lock
          screen), with pw-play from the sound theme. Never for apps that
          play their own (`selfSounding`), nor with the lid shut and nothing
          docked.
        '';
      };
      whileLocked = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = "Play sounds while the screen is locked (the toasts wait in the history).";
      };
      whileSharing = lib.mkOption {
        type = lib.types.bool;
        default = false;
        description = "Play sounds while a screencast runs. A share often carries audio.";
      };
      theme = lib.mkOption {
        type = lib.types.str;
        default = "freedesktop";
        description = ''
          The freedesktop sound theme, looked up in ~/.local/share/sounds,
          XDG_DATA_DIRS and `package`, then sound-theme-freedesktop. Also
          set as GTK 3's `gtk-sound-theme-name` (written only with
          `gtk.enable`) and dconf's `org/gnome/desktop/sound/theme-name`, so
          apps that play sounds with libcanberra (GTK 3, Xfce and MATE apps,
          KNotifications) use the same theme.
        '';
      };
      package = lib.mkOption {
        type = lib.types.nullOr lib.types.package;
        default = null;
        example = lib.literalExpression "pkgs.kdePackages.ocean-sound-theme";
        description = ''
          A package with the sound theme in `share/sounds`. strata searches it
          before sound-theme-freedesktop, so the theme is found even when the
          systemd user manager's XDG_DATA_DIRS lacks the home profile. It is
          also installed, for other apps to find through XDG_DATA_DIRS.
        '';
      };
      normal = lib.mkOption {
        type = lib.types.str;
        default = "message-new-instant";
        description = ''Sound theme name for normal notifications; "" for none.'';
      };
      critical = lib.mkOption {
        type = lib.types.str;
        default = "dialog-warning";
        description = ''Sound theme name for critical notifications; "" for none.'';
      };
      agent = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = "message-attention";
        example = "bell";
        description = ''
          Sound theme name for an agent that needs you (a permission, a
          question); null for `normal`'s. The default falls back to
          `message` in themes without it (freedesktop, Yaru).
        '';
      };
      longTurn = lib.mkOption {
        type = lib.types.ints.unsigned;
        default = 30;
        description = ''
          How long, in seconds, a hosted agent's turn must run before its end
          plays `events.agentDone` or `events.agentFailed`. 0: every turn.
        '';
      };
      volume = lib.mkOption {
        type = lib.types.numbers.between 0 1;
        default = 0.8;
        description = ''
          The starting level of strata's sounds, 0 to 1 (a stream volume,
          under the system volume). The overlay's Sounds slider and
          Shift with the volume keys change it while running; strata keeps
          that level, and its mute, from then on.
        '';
      };
      selfSounding = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        default = [
          "discord"
          "com.discordapp.Discord"
          "vesktop"
          "dev.vencord.Vesktop"
          "equibop"
          "legcord"
          "app.legcord.Legcord"
          "slack"
          "com.slack.Slack"
          "signal"
          "signal-desktop"
          "org.signal.Signal"
          "org.telegram.desktop"
          "element"
          "im.riot.Riot"
          "teams-for-linux"
          "com.github.IsmaelMartinez.teams_for_linux"
        ];
        description = ''
          Apps that play their own notification sounds, so strata stays quiet
          for them unless one asks for a sound (`sound-name`, `sound-file`, or
          the portal's `default`). Named as for `mute`. Setting this replaces
          the list; to add to it, use
          `options.programs.strata.notifications.sound.selfSounding.default ++ [ … ]`.
        '';
      };
      disableKdeSounds = lib.mkOption {
        type = lib.types.bool;
        default = sound.enable;
        defaultText = lib.literalExpression "config.programs.strata.notifications.sound.enable";
        description = ''
          Turn off KDE apps' own notification sounds (KNotifications), so
          strata plays theirs as for any app, and only once. Sets
          `[Sounds] Enable=false` in `~/.config/kdeglobals`, merged into the
          file. Off: KDE apps play their event sounds themselves, and strata
          adds its own unless the app is in `selfSounding`. An event that
          only plays a sound (no popup) is silent while this is on.
        '';
      };
      # strata's own events (#420). The screenshot and the plug are
      # feedback: a short gap of their own, never over a notification
      # sound, and not silenced by focus mode. The battery warnings are
      # notification sounds with a name of their own. A hosted agent's
      # turn that ends (#421) is a normal sound with no notification.
      events = {
        screenshot = eventSound "screen-capture" "The screenshot toast's shutter (feedback; plays in focus mode too).";
        powerPlug = eventSound "power-plug" "Power plugged in (feedback). Not on the first reading after starting, nor for the first change after waking (a cable changed while asleep).";
        powerUnplug = eventSound "power-unplug" "Power unplugged (feedback). Not on the first reading after starting, nor for the first change after waking (a cable changed while asleep).";
        batteryLow = eventSound "battery-low" "The low battery warning (a notification sound; falls back to `normal`'s). Off: no sound at all.";
        batteryCritical = eventSound "battery-caution" "The critical battery warning (a notification sound; falls back to `critical`'s). Off: no sound at all.";
        preview = eventSound "audio-volume-change" "Feedback at the new level, once, after the Sounds slider or Shift+volume keys stop changing it.";
        agentDone = eventSound "complete" "A hosted agent's turn that ran at least `longTurn` finished while you were not in its agent window (or behind the lock). In focus mode, only the focused project's agents.";
        agentFailed = eventSound "dialog-error" "As `agentDone`, for a turn that failed (an error, or the agent exited mid-turn). Not for one a usage limit ended: that one toasts.";
      };
    };
  };

  config = lib.mkIf cfg.enable {
    # The theme for other apps' sounds (libcanberra): installed, so the
    # profile's share/sounds has it, and named where GTK and dconf readers
    # look. GTK 3 on Wayland reads the dconf key; settings.ini covers X11
    # and is only written by home-manager with gtk.enable.
    home.packages = lib.optional (
      cfg.notifications.sound.package != null
    ) cfg.notifications.sound.package;
    gtk.gtk3.extraConfig.gtk-sound-theme-name = lib.mkDefault cfg.notifications.sound.theme;
    dconf.settings."org/gnome/desktop/sound".theme-name = lib.mkDefault cfg.notifications.sound.theme;

    home.activation.strataKdeSounds = lib.hm.dag.entryAfter [ "writeBoundary" ] (
      if sound.disableKdeSounds then
        ''
          # Exit status 0: on, as KConfig reads it (false, False, 0, off and no
          # are all off), or unset.
          if ${lib.getExe' kconfig "kreadconfig6"} ${kdeSoundsKey} --type bool --default true; then
            if run ${lib.getExe' kconfig "kwriteconfig6"} ${kdeSoundsKey} --type bool false; then
              run mkdir -p "$(dirname ${kdeSoundsMarker})" && run touch ${kdeSoundsMarker}
            else
              warnEcho "strata: could not turn off KDE apps' own sounds in kdeglobals (a read-only file?)"
            fi
          fi
        ''
      else
        ''
          if [ -e ${kdeSoundsMarker} ]; then
            run ${lib.getExe' kconfig "kwriteconfig6"} ${kdeSoundsKey} --delete \
              && run rm ${kdeSoundsMarker} \
              || warnEcho "strata: could not turn KDE apps' own sounds back on in kdeglobals"
          fi
        ''
    );

    # Toggles focus mode for the focused project: normal notifications go
    # straight to the history, critical ones and the project's own agents
    # still interrupt.
    programs.strata.binds.focus-mode = {
      key = lib.mkDefault "F";
      lua = ''hl.dsp.exec_cmd("${toggleFocus}")'';
      hyprlang = "exec, ${toggleFocus}";
    };

    # Opens and closes the notification centre: Mod+N (Alt+N by default).
    programs.strata.binds.notifications = {
      key = lib.mkDefault "N";
      lua = lib.mkDefault ''hl.dsp.exec_cmd("${toggleCentre}")'';
      hyprlang = lib.mkDefault "exec, ${toggleCentre}";
    };
  };
}
