# The packages, theme file and systemd user units: strata.target with the
# daemon and the Quickshell UI under it.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  # The keys just pressed (#495) come from strata's binds in the Lua config
  # (hyprland.nix): without it, the picker offers no Keys chip.
  keysSent =
    cfg.hyprland.enable && (config.wayland.windowManager.hyprland.configType or "hyprlang") == "lua";
  theme = import ../theme.nix { inherit lib; };

  # programs.strata.permissions (#521): each kind's table and id in the
  # permission store (crates/strata-core/src/portal/permissions). The names
  # are the kinds options.nix declares.
  permissionTables = {
    tiles = {
      table = "strata-tiles";
      id = null; # the key is the id
    };
    commands = {
      table = "strata-commands";
      id = null; # the key is the id, and the app
    };
    attention = {
      table = "strata-attention";
      id = "urgent";
    };
    projects = {
      table = "strata-projects";
      id = "projects";
    };
    share = {
      table = "strata-share";
      id = "share";
    };
    camera = {
      table = "devices";
      id = "camera";
    };
    microphone = {
      table = "devices";
      id = "microphone";
    };
    speakers = {
      table = "devices";
      id = "speakers";
    };
    screenshot = {
      table = "screenshot";
      id = "screenshot";
    };
    background = {
      table = "background";
      id = "background";
    };
    wallpaper = {
      table = "wallpaper";
      id = "wallpaper";
    };
    notifications = {
      table = "notifications";
      id = "notification";
    };
    gamemode = {
      table = "gamemode";
      id = "gamemode";
    };
    realtime = {
      table = "realtime";
      id = "realtime";
    };
  };

  # Keys of programs.strata.permissions that are not ids strata-core takes:
  # an app id for each kind, `<app-id>/<tile-id>` for tiles. Not "", the
  # store's "every host app the portal cannot identify".
  badPermissionKeys = lib.concatLists (
    lib.mapAttrsToList (
      kind: _:
      map (key: "${kind}.\"${key}\"") (
        lib.filter (
          key:
          builtins.match (
            if kind == "tiles" then "[A-Za-z0-9_.-]{1,255}/[a-z0-9-]{1,32}" else "[A-Za-z0-9_.-]{1,255}"
          ) key == null
        ) (lib.attrNames cfg.permissions.${kind})
      )
    ) permissionTables
  );

  # Kinds set here that nothing reads (#582): kept, as a later portal may.
  deadPermissionKinds = lib.filter (kind: cfg.permissions.${kind} != { }) [
    "microphone"
    "speakers"
  ];
  # portals.nix sends the Wallpaper portal to `none` unless routed; with
  # portals.enable off the routing is not strata's.
  wallpaperRouted =
    !cfg.portals.enable
    || !(lib.elem (cfg.portals.routes."org.freedesktop.impl.portal.Wallpaper" or [ "none" ]) [
      [ ]
      [ "none" ]
    ]);

  # The shell config with this home's colours, scale and fonts baked into
  # Theme.qml.
  shellConfig = "${
    cfg.shellPackage.override {
      themePalette = cfg.colors;
      uiScale = cfg.ui.scale;
      uiFonts = lib.mapAttrs (_: font: font.family) cfg.fonts;
      uiReducedMotion = cfg.ui.reducedMotion;
      suspendCommand = cfg.idle.suspendCommand;
      # Night light's tile only with night light (nightlight.nix).
      overlayTiles =
        if cfg.nightLight.enable then cfg.overlay.tiles else lib.remove "night-light" cfg.overlay.tiles;
      overlaySliders = cfg.overlay.sliders;
      overlayHoldDelay = cfg.overlay.holdDelay;
      trayHidden = cfg.tray.hidden;
      paletteHideActions = cfg.palette.hideActions;
      desktopWidgets = if cfg.desktop.enable then cfg.desktop.widgets else [ ];
      # The scratch as a panel (scratch.nix): the terminal item and the
      # tmux its sessions are attached with.
      scratchPanel =
        if cfg.scratch.enable && cfg.scratch.backend == "panel" then
          {
            plugin = cfg.scratch.panel.package;
            inherit (cfg.scratch.panel) tmux;
          }
        else
          null;
    }
  }/share/strata/shell";

  # The hold-key overlay (shell/overlay/Overlay.qml). Hyprland has no
  # "while held" binding, so the overlay's key (`overlay.key`, Super by
  # default, apart from `modifier`) is itself bound to the `strata:overlay`
  # global shortcut, which the shell registers in-process (Quickshell's
  # GlobalShortcut). Hyprland delivers a `global` bind's press on key-down and
  # its release on key-up to that one shortcut, in order and without spawning
  # anything per keypress. `ignoreMods` makes the bind match the key whatever
  # else is held, and `nonConsuming` keeps the key event flowing to
  # applications and other binds, so chords on it behave exactly as without
  # the overlay. The overlay shows after `overlay.holdDelay` (at once by
  # default) and never takes keyboard focus.
  holdKey =
    {
      ALT = "Alt_L";
      SUPER = "Super_L";
      CTRL = "Control_L";
      SHIFT = "Shift_L";
    }
    .${cfg.overlay.key};

  # strata-core's settings (crates/strata-core/src/config.rs), passed with
  # --config. A store file rather than one under ~/.config: a change is a new
  # path, so a switch restarts the daemon with it.
  coreConfig = pkgs.writeText "strata-core.json" (
    builtins.toJSON (
      {
        layout = if cfg.layout.enable then "strata" else "hyprland";
        # The theme file, which the Settings portal serves from
        # (crates/strata-core/src/portal/settings.rs). A path under
        # ~/.config, not the store file, so the theme does not make this a
        # new config: strata-core reads it again (`theme.reload`) rather
        # than restarting for it.
        theme = "${config.xdg.configHome}/strata/theme.json";
        # Hyprland's request socket takes dispatchers in the config's own
        # language: Lua (`hl.dsp.*`) on 0.55+, hyprlang before.
        hyprland.dispatchSyntax =
          if (config.wayland.windowManager.hyprland.configType or "hyprlang") == "lua" then
            "lua"
          else
            "hyprlang";
        terminal = {
          command = [ (lib.getExe cfg.terminal.package) ];
          # Each terminal gets its own scope, so restarting strata-core (whose
          # cgroup would otherwise hold them) leaves them running.
          launcher = [
            "${pkgs.systemd}/bin/systemd-run"
            "--user"
            "--scope"
            "--quiet"
            "--collect"
          ];
          # The scope each terminal gets is named after its desktop id
          # (app-unit.nix), as app.launch names an app's.
          inherit (cfg.terminal) appId restoreCommands;
        };
        # Activating a notification from one of these apps shows the comms space
        # on its window (crates/strata-core/src/attention/comms.rs).
        comms.classes = lib.optionals cfg.spaces.comms.enable cfg.spaces.comms.classes;
        # Battery warnings and the critical action
        # (crates/strata-core/src/attention/battery.rs), and power saver at
        # low battery (crates/strata-core/src/power/auto.rs).
        battery = {
          inherit (cfg.battery)
            low
            critical
            criticalAction
            powerSaver
            ;
        };
        # Night light (crates/strata-core/src/nightlight, nightlight.nix):
        # hyprsunset's tint on a schedule or by hand.
        nightLight = {
          inherit (cfg.nightLight)
            enable
            temperature
            schedule
            ;
        };
        # Night light's sun and the weather card's forecast (#406;
        # crates/strata-core/src/weather): nothing is fetched without both
        # a location and weather.enable.
        inherit (cfg) location;
        weather = {
          inherit (cfg.weather) enable units;
        };
        # Working agent sessions hold off suspend
        # (crates/strata-core/src/awake/agents.rs).
        agentsKeepAwake = {
          inherit (cfg.agents.keepAwake) enable maxHours;
        };
        # The lock screen's agenda (#377; crates/strata-core/src/calendar):
        # strata-core cuts calendar.lock down to this level, and with "off"
        # there is no such method. The lock gets the same (hm/lock.nix).
        calendar.lock = if cfg.lock.enable && cfg.lock.agenda.enable then cfg.lock.agenda.show else "off";
        # The system monitor's About view (crates/strata-core/src/sysmon/about.rs):
        # strata's commit, from the package, and hwdata's pci.ids to name
        # the GPUs from.
        about = {
          rev = cfg.package.rev or null;
          pciIds = "${pkgs.hwdata}/share/hwdata/pci.ids";
        };
        # Per-app notification rules
        # (crates/strata-core/src/notifications/mod.rs).
        notifications = {
          inherit (cfg.notifications) mute noToasts silent;
          # Sounds (crates/strata-core/src/notifications/sound.rs): pw-play
          # from the pipewire already here for pw-dump, and
          # the generated theme (notifications.nix), searched by path with
          # the packages' themes, sound-theme-freedesktop's last.
          sound = {
            inherit (cfg.notifications.sound)
              enable
              whileLocked
              whileSharing
              normal
              critical
              agent
              longTurn
              volume
              selfSounding
              events
              ;
            player = lib.getExe' pkgs.pipewire "pw-play";
            inherit (cfg.notifications.sound.generated) theme;
            themeDirs = [ cfg.notifications.sound.generated.dir ];
            fallback = "${pkgs.sound-theme-freedesktop}/share/sounds";
          };
        };
        # Hosted agents' worktrees (crates/strata-core/src/agents/worktree.rs).
        git = lib.getExe config.programs.git.package;
        # A screenshot pasted into an agent's reply box
        # (crates/strata-core/src/agents/attachment.rs).
        clipboard = lib.getExe' pkgs.wl-clipboard "wl-paste";
        # Clipboard history (crates/strata-core/src/clipboard): read with
        # `clipboard` above, put back with `screenshots.copy`.
        clipboardHistory = {
          enabled = cfg.clipboard.history;
          inherit (cfg.clipboard)
            maxEntries
            maxTextBytes
            maxImageBytes
            maxTotalBytes
            excludeClasses
            excludeSources
            ;
        };
        # Screenshots (crates/strata-core/src/screenshot.rs): captured with
        # grimblast to a temporary file, then saved, copied or sent to an
        # agent from their toast.
        screenshots = {
          inherit (cfg.screenshots) dir;
          grimblast = lib.getExe pkgs.grimblast;
          copy = lib.getExe' pkgs.wl-clipboard "wl-copy";
          open = lib.getExe' pkgs.xdg-utils "xdg-open";
          # The Screenshot portal's PickColor (portal/screenshot.rs).
          hyprpicker = lib.getExe pkgs.hyprpicker;
        };
        # Screen recordings (crates/strata-core/src/recording.rs):
        # gpu-screen-recorder through the ScreenCast portal, whose picker
        # is strata's share picker below.
        recordings = {
          inherit (cfg.recordings)
            audio
            dir
            maxMinutes
            showKeys
            ;
          # Only strata's share picker can ask what to record.
          enable = cfg.sharePicker.enable;
          recorder = lib.getExe pkgs.gpu-screen-recorder;
        };
        # The screen-share picker (crates/strata-core/src/share.rs): a
        # region to share is drawn with slurp.
        share = {
          slurp = lib.getExe pkgs.slurp;
          # Where an app's pick starts its Keys chip (#495).
          inherit (cfg.sharePicker) showKeys;
          offerKeys = keysSent;
        };
        # Capture in use (crates/strata-core/src/capture): PipeWire's graph
        # is followed with pw-dump --monitor.
        capture.pwDump = lib.getExe' pkgs.pipewire "pw-dump";
        # Pausing media when the output goes away (#567), from the same
        # pw-dump (crates/strata-core/src/media).
        media = { inherit (cfg.media) pauseOnUnplug; };
        # The polkit authentication agent (hm/polkit.nix,
        # crates/strata-core/src/polkit).
        polkit = { inherit (cfg.polkit) enable maxFailures; };
        # The Bluetooth pairing agent (hm/bluetooth.nix,
        # crates/strata-core/src/bluetooth).
        bluetooth = { inherit (cfg.bluetooth) enable; };
        # NetworkManager's secret agent (hm/network-secrets.nix,
        # crates/strata-core/src/secrets).
        secrets.enable = cfg.networkSecrets.enable;
        # Firmware update notices (hm/firmware.nix,
        # crates/strata-core/src/firmware).
        firmware = { inherit (cfg.firmware) enable securityOnly; };
        # Removable drives (hm/drives.nix, crates/strata-core/src/drives).
        drives.enable = cfg.drives.enable;
        # What a project with nothing in it opens with
        # (crates/strata-core/src/project/first_open.rs).
        projects.firstOpen = map (
          o: if lib.isString o then o else lib.filterAttrs (_: v: v != null) o
        ) cfg.projects.firstOpen;
        # External tiles named in Nix are approved without asking (#367,
        # crates/strata-core/src/tiles): `<app-id>/<tile-id>`.
        tiles.approved = map (lib.removePrefix "external:") (
          lib.filter (lib.hasPrefix "external:") (cfg.overlay.tiles ++ cfg.overlay.sliders)
        );
        # Explicit grants (#521): one {table, id, app, values} per entry, in
        # kind and key order. strata-core holds strata-tiles ones in memory
        # and writes the portals' to the permission store.
        permissions = lib.concatLists (
          lib.mapAttrsToList (
            kind: where:
            lib.mapAttrsToList (key: allow: {
              inherit (where) table;
              id = if where.id == null then key else where.id;
              app = if where.id == null then lib.head (lib.splitString "/" key) else key;
              values = [ (if allow then "yes" else "no") ];
            }) cfg.permissions.${kind}
          ) permissionTables
        );
      }
      # The intake orchestrator's GitHub tools read with `gh auth token`'s
      # token when strata-core has no GITHUB_TOKEN; without this, `gh` on
      # PATH (crates/strata-core/src/agents/github.rs).
      // lib.optionalAttrs (config.programs.gh.enable or false) {
        gh = lib.getExe config.programs.gh.package;
      }
      # A hand-off (agent.handOff) resumes the session in a terminal with the
      # Claude Code the agent host runs; without one, `claude` on PATH.
      // lib.optionalAttrs (cfg.agents.host.claude != null) { inherit (cfg.agents.host) claude; }
      # The agent host's build (crates/strata-core/src/agents/upgrade.rs): a
      # switch leaves the running sidecar alone, so strata-core restarts one
      # that reports another build once no hosted agent is busy. A new
      # sidecar is a new path here, so the switch restarts strata-core.
      // lib.optionalAttrs cfg.agents.host.enable {
        agentHost = {
          build = "${cfg.sidecarPackage}";
          restart = [
            "${pkgs.systemd}/bin/systemctl"
            "--user"
            "restart"
            "strata-sidecar.service"
          ];
        };
      }
      # The scratch terminal (hm/scratch.nix): its class, which the window
      # rules match, and the glass it is started with. As a panel, the tmux
      # that holds its shells instead.
      // lib.optionalAttrs cfg.scratch.enable {
        scratch = {
          inherit (cfg.scratch) class args;
        }
        // lib.optionalAttrs (cfg.scratch.backend == "panel") {
          backend = "panel";
          inherit (cfg.scratch.panel) tmux;
        };
      }
      # Design mode (hm/design.nix): the viewer, which strata-core starts
      # through `terminal.launcher` while a design is open, and what a
      # design's Approve asks for, where set.
      // {
        design = lib.optionalAttrs cfg.agents.design.enable { viewer = cfg.agents.design.command; } // {
          approve = lib.filterAttrs (_: v: v != null) {
            inherit (cfg.agents.design.approve) pullRequest codeReview message;
          };
        };
      }
      # Remote access (hm/remote.nix): the bridge is installed, so strata
      # offers its setup.
      // lib.optionalAttrs (cfg.agents.remote.enable && cfg.agents.host.enable) {
        remote.enable = true;
      }
      # A toast when the week's agent spend passes it
      # (crates/strata-core/src/attention/limits.rs).
      // lib.optionalAttrs (cfg.agents.spend.weeklyAlertUsd != null) {
        spend.weeklyAlertUsd = cfg.agents.spend.weeklyAlertUsd;
      }
    )
  );
in
{
  # Shared with hm/palette.nix, which needs the same path to address the
  # running shell over IPC. Set unconditionally: `_module.args` must not
  # depend on `cfg.enable`, or a module that sets `programs.strata.enable`
  # and takes `pkgs` recurses (pkgs comes from _module.args). The value is
  # lazy, so nothing is built unless the palette bind reads it.
  config = lib.mkMerge [
    { _module.args.strataShellConfig = shellConfig; }
    (lib.mkIf cfg.enable {
      # The weather widget needs somewhere to forecast for (#406).
      warnings =
        lib.optional (cfg.weather.enable && cfg.location == null) ''
          programs.strata.weather.enable is on but programs.strata.location is
          not set, so the weather widget stays hidden and nothing is fetched.
        ''
        # Answers nothing reads (#582, docs/permissions.md).
        ++ lib.optional (deadPermissionKinds != [ ]) ''
          programs.strata.permissions.${lib.concatStringsSep ", " deadPermissionKinds}: no portal reads
          these answers, so they do nothing. Apps use the microphone and the
          speakers without asking.
        ''
        ++ lib.optional (cfg.permissions.wallpaper != { } && !wallpaperRouted) ''
          programs.strata.permissions.wallpaper does nothing: strata offers apps
          no wallpaper portal. Route org.freedesktop.impl.portal.Wallpaper to a
          backend in programs.strata.portals.routes, or remove it.
        '';
      assertions = [
        {
          assertion = pkgs.stdenv.hostPlatform.isLinux;
          message = "programs.strata only runs on Linux.";
        }
        {
          # The colours moved (#520); options.nix keeps the old slots, hidden.
          assertion = lib.all (slot: cfg.palette.${slot} == null) theme.slots;
          message = "programs.strata.palette.${
            lib.concatStringsSep ", " (lib.filter (slot: cfg.palette.${slot} != null) theme.slots)
          }: the colours moved to programs.strata.colors.";
        }
        {
          assertion = theme.missingSlots cfg.colors == [ ];
          message = "programs.strata.colors is missing ${lib.concatStringsSep ", " (theme.missingSlots cfg.colors)}.";
        }
        {
          assertion = badPermissionKeys == [ ];
          message = "programs.strata.permissions: ${lib.concatStringsSep ", " badPermissionKeys}: a key is an app id (A-Z, a-z, 0-9, _, . and -, at most 255 characters), and a tile's <app-id>/<tile-id>.";
        }
        {
          assertion = lib.allUnique cfg.overlay.tiles;
          message = "programs.strata.overlay.tiles lists a tile more than once.";
        }
        {
          assertion = lib.allUnique cfg.overlay.sliders;
          message = "programs.strata.overlay.sliders lists a slider more than once.";
        }
        {
          assertion = lib.allUnique cfg.desktop.widgets;
          message = "programs.strata.desktop.widgets lists a widget more than once.";
        }
        {
          assertion = lib.all (
            o: lib.isString o || ((o.app == null) != (o.command == null))
          ) cfg.projects.firstOpen;
          message = "programs.strata.projects.firstOpen: set exactly one of app and command in each entry.";
        }
        {
          # strata-core refuses more (crates/strata-core/src/project/first_open.rs).
          assertion =
            lib.allUnique (lib.filter (o: lib.isString o || o.app != null) cfg.projects.firstOpen)
            && lib.length cfg.projects.firstOpen <= 8;
          message = "programs.strata.projects.firstOpen lists agents, terminal or an app twice, or more than 8 things.";
        }
        {
          # As strata-core's (crate::portal::chooser::valid_id), which
          # otherwise leaves the entry out with a warning.
          assertion = lib.all (
            o:
            lib.isString o
            || o.app == null
            || builtins.match "[A-Za-z0-9_+-][A-Za-z0-9._+-]{0,254}" o.app != null
          ) cfg.projects.firstOpen;
          message = "programs.strata.projects.firstOpen: an app is a desktop id without .desktop (letters, digits, . _ - +).";
        }
        {
          assertion = lib.all (
            o: lib.isString o || o.command == null || lib.head o.command != ""
          ) cfg.projects.firstOpen;
          message = "programs.strata.projects.firstOpen: a command needs a program.";
        }
      ];

      # The UI's fonts, where fontconfig finds them for the shell and the
      # lock screen.
      home.packages = [
        cfg.package
      ]
      ++ lib.filter (p: p != null) [
        cfg.fonts.sans.package
        cfg.fonts.mono.package
      ];
      fonts.fontconfig.enable = lib.mkDefault true;

      programs.strata.binds.overlay = {
        key = lib.mkDefault holdKey;
        mods = lib.mkDefault [ ];
        flags = lib.mkDefault [
          "ignoreMods"
          "nonConsuming"
        ];
        lua = lib.mkDefault ''hl.dsp.global("strata:overlay")'';
        hyprlang = lib.mkDefault "global, strata:overlay";
      };

      xdg.configFile."strata/theme.json".text = theme.mkThemeJson {
        palette = cfg.colors;
        inherit (cfg.ui) scale reducedMotion;
        fonts = lib.mapAttrs (_: font: font.family) cfg.fonts;
      };

      # strata-core serves theme.json's `appearance` to apps through the
      # Settings portal (#287). It reads the file when it starts; a running
      # one is asked to read it again here, once the new file is linked and
      # before units restart, so apps that are open switch palette without
      # restarting. A strata-core that is down reads the new file when it
      # starts; one this switch restarts (design mode's viewer carries the
      # palette, so a palette change can) has told apps before it stops.
      home.activation.strataThemeReload =
        lib.hm.dag.entryBetween [ "reloadSystemd" ] [ "linkGeneration" ]
          ''
            run ${pkgs.coreutils}/bin/env XDG_RUNTIME_DIR="''${XDG_RUNTIME_DIR:-/run/user/$UID}" \
              ${pkgs.coreutils}/bin/timeout 5 ${lib.getExe' cfg.package "strata"} call theme.reload \
              >/dev/null 2>&1 || true
          '';

      systemd.user.targets.strata = {
        Unit = {
          Description = "strata desktop";
          Documentation = [ "https://github.com/calebstewart/strata" ];
          BindsTo = [ "graphical-session.target" ];
          After = [ "graphical-session.target" ];
          # XDG autostart entries, the portal's among them (#338): systemd's
          # generator makes a unit of each, which this target starts.
          Wants = lib.optional cfg.systemd.xdgAutostart "xdg-desktop-autostart.target";
        };
        Install.WantedBy = lib.optional cfg.systemd.autostart "graphical-session.target";
      };

      systemd.user.services.strata-core = {
        Unit = {
          Description = "strata desktop daemon";
          PartOf = [ "strata.target" ];
          After = [ "graphical-session.target" ];
        };
        Service = {
          ExecStart = "${lib.getExe' cfg.package "strata-core"} --config ${coreConfig}";
          Restart = "on-failure";
          # Keep awake's and apps' logind inhibitors outlive a restart (a
          # switch, a crash): strata-core hands each fd to systemd, which
          # keeps them while the unit restarts and passes them back. A stop
          # or logging out lets them go (crates/strata-core/src/fdstore.rs).
          NotifyAccess = "main";
          FileDescriptorStoreMax = 128;
          FileDescriptorStorePreserve = "restart";
          # The kernel killing one of its processes in an OOM must not stop
          # the desktop daemon (systemd's default, stop, would). The oomd
          # preference is a hint (see hm/agents.nix's sidecar unit).
          OOMPolicy = "continue";
          ManagedOOMPreference = "avoid";
        };
        Install.WantedBy = [ "strata.target" ];
      };

      systemd.user.services.strata-shell = {
        Unit = {
          Description = "strata Quickshell UI";
          PartOf = [ "strata.target" ];
          After = [
            "graphical-session.target"
            "strata-core.service"
          ];
          Wants = [ "strata-core.service" ];
          # A new palette or scale is a new store path, so a switch
          # restarts the shell.
          X-Restart-Triggers = [ shellConfig ];
        };
        Service = {
          ExecStart = "${lib.getExe' cfg.quickshellPackage "quickshell"} -p ${shellConfig}";
          Restart = "on-failure";

          # Restarting the UI must not kill what it launched. Quickshell
          # leaves spawned processes in its own cgroup, and systemd's default
          # KillMode=control-group would SIGTERM all of them (caelestia hit
          # exactly this with Chromium). The palette (#8) should also start
          # apps in their own scopes; this is the safety net.
          KillMode = "process";
          # An app it launched being OOM-killed (they share its cgroup, see
          # above) must not stop the UI: systemd's default, stop, would.
          OOMPolicy = "continue";
          ManagedOOMPreference = "avoid";
        };
        Install.WantedBy = [ "strata.target" ];
      };
    })
  ];
}
