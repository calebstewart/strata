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
  # KDE apps' theme (#419): KNotifications takes the name it gives
  # libcanberra from [Sounds] Theme, not from GTK or dconf, and falls back
  # to "ocean", which would skip the generated theme's order. Written when
  # the key is unset, and marked as for Enable: a name the user chose (in
  # KDE's settings, say) is left alone, before and after strata's.
  kdeThemeMarker = lib.escapeShellArg "${config.xdg.stateHome}/strata/kde-sound-theme";
  kdeThemeKey = "--file kdeglobals --group Sounds --key Theme";

  # The sound theme (#419). GTK, dconf and kdeglobals each take one name,
  # so the order is a theme of strata's own that only inherits: strata's
  # lookup and libcanberra's both follow Inherits, and every app falls
  # back through the same themes. freedesktop is last whatever the list
  # says: it is the fallback strata-core is handed anyway.
  themeName = "strata";
  themes = lib.unique (lib.optional (sound.theme != null) sound.theme ++ sound.themes);
  inherits = lib.filter (t: t != "freedesktop" && t != themeName) themes ++ [ "freedesktop" ];
  themePackages =
    lib.optional (sound.package != null) sound.package
    ++ sound.packages
    ++ [ pkgs.sound-theme-freedesktop ];
  # The generated theme beside the packages' themes, in one share/sounds:
  # strata-core searches it by path (the systemd user manager's
  # XDG_DATA_DIRS need not have the home profile), and the profile gets the
  # sounds without the rest of a package (yaru-theme's icons and GTK
  # themes). The first package with a theme provides it.
  soundThemes =
    pkgs.runCommandLocal "strata-sound-themes"
      {
        index = ''
          [Sound Theme]
          Name=strata
          Comment=The sound themes strata falls back through, in order (generated)
          Inherits=${lib.concatStringsSep "," inherits}
          Directories=stereo
        '';
        passAsFile = [ "index" ];
        packages = themePackages;
      }
      ''
        mkdir -p $out/share/sounds/${themeName}
        cp "$indexPath" $out/share/sounds/${themeName}/index.theme
        for package in $packages; do
          for theme in "$package"/share/sounds/*/; do
            [ -d "$theme" ] || continue
            name=$(basename "$theme")
            [ -e "$out/share/sounds/$name" ] || ln -s "''${theme%/}" "$out/share/sounds/$name"
          done
        done
      '';
  themeNameType = lib.types.strMatching "[A-Za-z0-9][A-Za-z0-9._+-]*";

  # Media ducking (#536): the role sinks, run by strata-media-roles.service
  # as a client of the user's PipeWire, and WirePlumber's settings for them
  # (nix/media-roles.nix, which the media-ducking check runs too).
  duck = sound.duckMedia;
  mediaRoles = import ../media-roles.nix {
    inherit lib;
    inherit (duck) roles level untaggedRole;
  };
  mediaRolesConf = pkgs.writeText "strata-media-roles.conf" mediaRoles.pipewire;
  mediaRoleType = lib.types.strMatching "[A-Za-z][A-Za-z0-9_-]*";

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
      themes = lib.mkOption {
        type = lib.types.listOf themeNameType;
        default = [
          "ocean"
          "Yaru"
          "freedesktop"
        ];
        example = [
          "Pop"
          "ocean"
        ];
        description = ''
          The freedesktop sound themes, in order: a sound comes from the
          first theme that has it. Names are the themes' directory names,
          in their case (`ocean`, `Yaru`). `freedesktop` is always last,
          wherever it is in the list. The module generates a theme named
          `strata` that inherits these (`~/.local/share/sounds/strata`) and
          names it to strata, GTK 3 (`gtk-sound-theme-name`, written only
          with `gtk.enable`), dconf (`org/gnome/desktop/sound/theme-name`)
          and KDE apps (`kdeTheme`), so apps that play sounds with
          libcanberra follow the same order.
        '';
      };
      packages = lib.mkOption {
        type = lib.types.listOf lib.types.package;
        default = [
          pkgs.kdePackages.ocean-sound-theme
          pkgs.yaru-theme
        ];
        defaultText = lib.literalExpression "[ pkgs.kdePackages.ocean-sound-theme pkgs.yaru-theme ]";
        description = ''
          Packages with the themes in `share/sounds`; sound-theme-freedesktop
          is always added. strata searches them by path, so the themes are
          found even when the systemd user manager's XDG_DATA_DIRS lacks the
          home profile. Their `share/sounds`, and nothing else of them, is
          also installed, for other apps to find through XDG_DATA_DIRS.
          Setting this replaces the list; a theme installed another way is
          still found through `~/.local/share/sounds` and XDG_DATA_DIRS.
        '';
      };
      theme = lib.mkOption {
        type = lib.types.nullOr themeNameType;
        default = null;
        description = ''
          Deprecated: a theme to put first in `themes`. Put it there instead.
        '';
      };
      package = lib.mkOption {
        type = lib.types.nullOr lib.types.package;
        default = null;
        description = ''
          Deprecated: a package to put first in `packages`. Put it there
          instead.
        '';
      };
      kdeTheme = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = ''
          Name the generated theme to KDE apps, which take it from
          `[Sounds] Theme` in `~/.config/kdeglobals` (merged into the file)
          and not from GTK or dconf; without it they use `ocean` alone. A
          name already there is left alone. Off: takes back only the name
          strata set.
        '';
      };
      # What the module made of `themes` and `packages`, for services.nix.
      generated = lib.mkOption {
        internal = true;
        readOnly = true;
        type = lib.types.attrsOf lib.types.str;
        default = {
          theme = themeName;
          dir = "${soundThemes}/share/sounds";
        };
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
          question); null for `normal`'s. Ocean has it; without it the
          default falls back to `message` (freedesktop, Yaru).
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
        default = 0.4;
        description = ''
          The starting level of strata's sounds, 0 to 1 (a stream volume,
          under the system volume). The overlay's Sounds slider and
          Shift with the volume keys change it while running; strata keeps
          that level, and its mute, from then on. The default suits Ocean,
          which is louder than the freedesktop theme.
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
      duckMedia = {
        enable = lib.mkOption {
          type = lib.types.bool;
          default = sound.enable;
          defaultText = lib.literalExpression "config.programs.strata.notifications.sound.enable";
          description = ''
            Lower media audio while a strata notification sound plays, and
            bring it back after. WirePlumber does it, with its role-based
            linking policy: strata adds two sinks, "strata: media" and
            "strata: notification sounds" (strata-media-roles.service, a
            client of your PipeWire), the level in
            `~/.config/wireplumber/wireplumber.conf.d` (a change restarts
            WirePlumber, so streams pause briefly once), and `untaggedRole`
            in `~/.config/pipewire/pipewire-pulse.conf.d` (read when
            pipewire-pulse starts: at the next login, or restart it, which
            reconnects every PulseAudio app). Streams of `roles` (and
            untagged ones, with `untaggedRole`) play through the
            media sink, whose output follows the default sink. The volume
            keys, the overlay and per-app volumes work as before.

            Side effects: `wpctl status` and pavucontrol list the two sinks,
            with apps playing into them; they are stereo, so 5.1 audio is
            downmixed; a stream moved to a device by hand is not ducked.
            strata's feedback sounds (the volume keys', the shutter) never
            duck. Stop the unit to rule it out: streams go straight to the
            default sink again.
          '';
        };
        level = lib.mkOption {
          type = lib.types.numbers.between 0 1;
          default = 0.3;
          description = "The level ducked media plays at, 0 to 1 (WirePlumber's `linking.role-based.duck-level`).";
        };
        roles = lib.mkOption {
          type = lib.types.nonEmptyListOf mediaRoleType;
          default = [
            "Music"
            "Movie"
            "Game"
          ];
          description = ''
            The `media.role`s that duck. Spotify tags `Music`, mpv `Movie`
            (a PulseAudio app's `video`), games `Game`. Calls
            (`Communication`) and other roles play straight to the default
            sink and never duck.
          '';
        };
        untaggedRole = lib.mkOption {
          type = lib.types.nullOr mediaRoleType;
          default = "Music";
          description = ''
            The role given to a PulseAudio app's stream that sets none
            (pipewire-pulse's `stream.rules`), so Chrome, Firefox and
            Electron apps duck too. A call in such an app is ducked too, for
            the length of the sound. Native PipeWire streams are left alone:
            not WirePlumber's `node.stream.default-media-role`, which would
            also tag filter-chains' and loopbacks' outputs (an equaliser as
            the default sink) and duck all audio. null: untagged streams
            never duck.
          '';
        };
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
        preview = eventSound "audio-volume-change" "Feedback at the new level when strata's own sound level changes: at once for a press of the Shift+volume keys, about five a second while one is held, and once more after the last press. The Sounds slider plays it once, after the drag.";
        # The volume keys' script calls strata-core only with this on
        # (#422; keymap.nix).
        volume = eventSound "audio-volume-change" "Feedback when the volume keys change the output's volume, so you hear the new level: at once for a press, about five a second while a key is held, and once more after the last press. The overlay's volume slider plays it once, after the drag. On the default output, so the mute key is heard when it unmutes. Not for the mic or brightness keys, nor for `preview`, which is strata's own level.";
        agentDone = eventSound "complete" "A hosted agent's turn that ran at least `longTurn` finished while you were not in its agent window (or behind the lock). In focus mode, only the focused project's agents.";
        agentFailed = eventSound "dialog-error" "As `agentDone`, for a turn that failed (an error, or the agent exited mid-turn). Not for one a usage limit ended: that one toasts.";
      };
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = duck.enable -> sound.enable;
        message = "programs.strata.notifications.sound.duckMedia needs notifications.sound.enable: it ducks for strata's sounds.";
      }
      {
        # Notification is the sink that ducks, and Loopback the role sinks'
        # own outputs (nix/media-roles.nix).
        assertion = lib.all (r: r != "Notification" && r != "Loopback") (
          duck.roles ++ lib.optional (duck.untaggedRole != null) duck.untaggedRole
        );
        message = "programs.strata.notifications.sound.duckMedia: roles and untaggedRole cannot be Notification or Loopback.";
      }
    ];

    # Media ducking (#536). The sinks are a unit of their own rather than a
    # pipewire.conf.d fragment, so a switch starts, stops or restarts them
    # without restarting the user's audio server, and if they stop, streams
    # go straight to the default sink at full level: nothing is left ducked.
    # BindsTo, and wanted by pipewire.service: the loopbacks lose their
    # sinks when PipeWire goes (a crash, a restart, socket activation) and
    # the client stays up without them, so it stops and starts with
    # PipeWire. WirePlumber reads its settings only when it starts, so a
    # change to them restarts it (home-manager runs onChange only for a new
    # or changed file; with the option off, the level it read stays until
    # it restarts, and does nothing without the sinks). pipewire-pulse is
    # not restarted for untaggedRole: that drops every PulseAudio app's
    # connection, and not all of them reconnect.
    systemd.user.services.strata-media-roles = lib.mkIf duck.enable {
      Unit = {
        Description = "strata: the role sinks WirePlumber ducks media with";
        Documentation = [ "https://github.com/calebstewart/strata/issues/536" ];
        PartOf = [ "strata.target" ];
        BindsTo = [ "pipewire.service" ];
        After = [
          "pipewire.service"
          "wireplumber.service"
        ];
      };
      Service = {
        ExecStart = "${lib.getExe' pkgs.pipewire "pipewire"} -c ${mediaRolesConf}";
        Restart = "on-failure";
      };
      Install.WantedBy = [
        "strata.target"
        "pipewire.service"
      ];
    };
    xdg.configFile."pipewire/pipewire-pulse.conf.d/50-strata-media-roles.conf" =
      lib.mkIf (duck.enable && mediaRoles.pulse != null)
        {
          text = mediaRoles.pulse;
          onChange = ''
            noteEcho "strata: untaggedRole takes effect when pipewire-pulse restarts: at the next login, or systemctl --user restart pipewire-pulse"
          '';
        };
    xdg.configFile."wireplumber/wireplumber.conf.d/50-strata-media-roles.conf" = lib.mkIf duck.enable {
      text = mediaRoles.wireplumber;
      onChange = ''
        run ${pkgs.coreutils}/bin/env XDG_RUNTIME_DIR="''${XDG_RUNTIME_DIR:-/run/user/$UID}" \
          ${pkgs.systemd}/bin/systemctl --user try-restart wireplumber.service || true
      '';
    };

    warnings =
      lib.optional (sound.theme != null) ''
        programs.strata.notifications.sound.theme is deprecated. It now only puts
        "${sound.theme}" first in notifications.sound.themes, and the order is
        ${lib.concatStringsSep ", " inherits} (freedesktop is always last). Set
        notifications.sound.themes instead.''
      ++ lib.optional (sound.package != null) ''
        programs.strata.notifications.sound.package is deprecated: add the package
        to notifications.sound.packages instead.'';

    # The themes for other apps' sounds (libcanberra): installed, so the
    # profile's share/sounds has them, with the generated theme also in
    # ~/.local/share/sounds, which libcanberra searches whatever
    # XDG_DATA_DIRS holds. Its name goes where GTK and dconf readers look.
    # GTK 3 on Wayland reads the dconf key; settings.ini covers X11 and is
    # only written by home-manager with gtk.enable.
    home.packages = [ soundThemes ];
    xdg.dataFile."sounds/${themeName}/index.theme".source =
      "${soundThemes}/share/sounds/${themeName}/index.theme";
    gtk.gtk3.extraConfig.gtk-sound-theme-name = lib.mkDefault themeName;
    dconf.settings."org/gnome/desktop/sound".theme-name = lib.mkDefault themeName;

    home.activation.strataKdeSoundTheme = lib.hm.dag.entryAfter [ "writeBoundary" ] (
      if sound.kdeTheme then
        ''
          kdeSoundTheme=$(${lib.getExe' kconfig "kreadconfig6"} ${kdeThemeKey} --default "" || true)
          if [ -z "$kdeSoundTheme" ]; then
            if run ${lib.getExe' kconfig "kwriteconfig6"} ${kdeThemeKey} ${themeName}; then
              run mkdir -p "$(dirname ${kdeThemeMarker})" && run touch ${kdeThemeMarker}
            else
              warnEcho "strata: could not name the sound theme to KDE apps in kdeglobals (a read-only file?)"
            fi
          elif [ "$kdeSoundTheme" != ${themeName} ]; then
            # Someone else's choice, even if strata's name was there before.
            run rm -f ${kdeThemeMarker}
            warnEcho "strata: kdeglobals names the $kdeSoundTheme sound theme, so KDE apps keep it; remove [Sounds] Theme there, or set notifications.sound.kdeTheme = false"
          fi
        ''
      else
        ''
          if [ -e ${kdeThemeMarker} ]; then
            if [ "$(${lib.getExe' kconfig "kreadconfig6"} ${kdeThemeKey} --default "" || true)" = ${themeName} ]; then
              run ${lib.getExe' kconfig "kwriteconfig6"} ${kdeThemeKey} --delete \
                && run rm ${kdeThemeMarker} \
                || warnEcho "strata: could not take the sound theme back out of kdeglobals"
            else
              run rm ${kdeThemeMarker}
            fi
          fi
        ''
    );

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
