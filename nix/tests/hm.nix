# Builds a home configuration with strata enabled and checks what the module
# produced: the units, the theme, and strata's settings in the Hyprland
# config. Hyprland itself comes from the binary cache, so this is cheap.
{
  pkgs,
  home-manager,
  homeModule,
  configType,
}:
let
  hm = home-manager.lib.homeManagerConfiguration {
    inherit pkgs;
    modules = [
      homeModule
      {
        home = {
          username = "strata";
          homeDirectory = "/home/strata";
          stateVersion = "25.05";
        };

        wayland.windowManager.hyprland = {
          enable = true;
          inherit configType;
        };

        # Claude Code with a hook of the user's own, which strata's must
        # join rather than replace. No package: it is unfree, and only the
        # settings file is under test.
        programs.claude-code = {
          enable = true;
          package = null;
          settings.hooks.Stop = [
            {
              hooks = [
                {
                  type = "command";
                  command = "notify-send done";
                }
              ];
            }
          ];
        };

        # Alacritty with settings of the user's own: a colour that overrides
        # strata's, and a setting strata has no say in.
        programs.alacritty = {
          enable = true;
          settings = {
            colors.cursor.cursor = "#ff00ff";
            window.opacity = 0.9;
            font.bold.family = "My Bold";
          };
        };

        programs.strata = {
          enable = true;
          # strata's layout is on by default with Lua (off with hyprlang).
          layout.sideVisible = 1;
          ui.scale = 1.25;
          # A family of the user's own, which must reach both Theme.qml files;
          # its package stays the default and is still installed.
          fonts.mono.family = "Test Mono";
          spaces.comms.apps.signal = "/bin/true";
          # A desktop id with a dash, which its unit name escapes.
          spaces.comms.apps.chat = {
            command = "/bin/true";
            appId = "org.example.Chat-App";
          };
          # Both optional PAM modules on, so their stacks are checked.
          lock.fingerprint.enable = true;
          lock.gnomeKeyring.enable = true;
          terminal.restoreCommands = [ "nvim" ];
          projects.firstOpen = [
            "agents"
            { app = "obsidian"; }
            { command = [ "true" ]; }
          ];
          notifications.mute = [ "Spotify" ];
          notifications.noToasts = [ "Slack" ];
          notifications.silent = [ "Steam" ];
          notifications.sound.whileSharing = true;
          notifications.sound.events.powerUnplug.enable = false;
          binds.test = {
            key = "T";
            lua = ''hl.dsp.exec_cmd("true")'';
            hyprlang = "exec, true";
          };
          # Same combo on key-up: allowed next to `test`, rendered as a release bind.
          binds.test-release = {
            key = "T";
            flags = [ "release" ];
            lua = ''hl.dsp.exec_cmd("false")'';
            hyprlang = "exec, false";
          };
          # Dropped by name: must not be rendered.
          binds.test-disabled = {
            enable = false;
            key = "Y";
            lua = ''hl.dsp.exec_cmd("disabled-bind")'';
            hyprlang = "exec, disabled-bind";
          };
          idle.suspendCommand = "systemctl suspend-then-hibernate";
        };
      }
    ];
  };

  files = hm.config.home-files;
  # The scratch terminal as a panel (scratch.nix), away from its default.
  panelFiles =
    (hm.extendModules { modules = [ { programs.strata.scratch.backend = "panel"; } ]; })
    .config.home-files;
  noEscapeFiles =
    (hm.extendModules { modules = [ { programs.strata.spaces.escape = false; } ]; }).config.home-files;
  # The media space and two of the user's own, on the same code path as
  # comms and research: each with its bind, rule and units, and in Esc's
  # table unless it opts out. Spotify is unfree, so it gets a stand-in
  # command; the rest of its defaults stay.
  spacesHm = hm.extendModules {
    modules = [
      {
        programs.strata.spaces = {
          media.enable = true;
          media.apps.spotify.command = "/bin/true";
          custom.notes = {
            key = "B";
            classes = [ "obsidian" ];
            apps.obsidian = "/bin/true";
          };
          custom.quiet = {
            key = "G";
            classes = [ "quiet-app" ];
            escape = false;
            startOnToggle = true;
            apps.quiet = {
              command = "/bin/true";
              autostart = false;
            };
          };
        };
      }
    ];
  };
  spacesFiles = spacesHm.config.home-files;
  spotifyApp = spacesHm.config.programs.strata.spaces.media.apps.spotify;
  spotifyDefaults =
    spotifyApp.appId == "spotify"
    && !spotifyApp.autostart
    &&
      spotifyApp.environment == {
        NIXOS_OZONE_WL = "1";
      };
  # Spaces that cannot be: a reserved or built-in name, an app id or a
  # class (in another case) already in comms. A disabled space shares freely.
  spaceRefused = module: !(evaluatesWith { programs.strata.spaces = module; });
  spacesRefused =
    spaceRefused { custom.strata-hidden.key = "B"; }
    && spaceRefused { custom.comms.key = "B"; }
    && spaceRefused { custom."Notes".key = "B"; }
    && spaceRefused { custom.notes.apps.signal = "/bin/true"; }
    && spaceRefused { custom.notes.classes = [ "Signal" ]; };
  disabledSpaceShares = evaluatesWith {
    programs.strata.spaces.custom.notes = {
      enable = false;
      classes = [ "signal" ];
    };
  };
  # A second home with settings away from their defaults: a suspend command
  # with everything a string literal must escape (both quotes, a backslash,
  # a `$` and a newline), which must reach ShellConfig.qml as exactly this
  # command, no lock on idle, the lock screen's footer status off and its
  # desktop fade on, the lock agenda with titles, the keyring left unlocked over sleep, the share picker
  # remembering by default with an xdph
  # setting of the user's own, the overlay with two tiles, reordered, and
  # no sliders, and the overlay's key and delay as before they were options
  # (Alt, which is also the default `modifier`, after 300 ms), and two
  # desktop ids whose actions the palette leaves out.
  quotedSuspend = "systemctl suspend && echo \"it's done\" \\ \${HOME}\n";
  altFiles =
    (hm.extendModules {
      modules = [
        {
          programs.strata.idle.suspendCommand = pkgs.lib.mkForce quotedSuspend;
          programs.strata.idle.lockAfter = null;
          programs.strata.lock.systemStatus.enable = false;
          programs.strata.lock.desktopFade.enable = true;
          programs.strata.lock.agenda = {
            enable = true;
            show = "titles";
          };
          programs.strata.lock.gnomeKeyring.lockOnSleep = false;
          programs.strata.overlay.tiles = [
            "spend"
            "external:org.syncthing.Syncthing/sync"
            "network"
          ];
          programs.strata.overlay.sliders = [ ];
          programs.strata.overlay.key = "ALT";
          programs.strata.overlay.holdDelay = 300;
          programs.strata.palette.hideActions = [
            "art.calebstew.NixOSUpdateManager"
            "firefox"
          ];
          programs.strata.sharePicker.rememberByDefault = true;
          programs.strata.firmware.securityOnly = true;
          programs.strata.drives.enable = false;
          # A wallpaper (#448) whose path systemd must not split or expand.
          programs.strata.wallpaper = {
            image = "/home/strata/My Pictures/100% $HOME.png";
            mode = "fit";
            color = "0A0b0C";
          };
          programs.strata.agents.design.approve = {
            pullRequest = false;
            message = "Ship it.";
          };
          programs.strata.sharePicker.extraConfig = ''
            screencopy {
              max_fps = 30
            }
          '';
          programs.strata.portals.routes = {
            "org.freedesktop.impl.portal.Wallpaper" = [ "gtk" ];
            "org.freedesktop.impl.portal.Secret" = [ "none" ];
          };
        }
      ];
    }).config.home-files;
  # The sound themes (#419): a generated theme that inherits the list, in
  # one directory with the packages' themes. strata-core searches it by
  # path, the profile has it for other apps, and GTK (with gtk.enable,
  # which writes settings.ini), dconf and kdeglobals name it. Here with
  # another order, and with the deprecated `theme` and `package`.
  soundThemes = hm.config.programs.strata.notifications.sound.generated.dir;
  soundHm =
    (hm.extendModules {
      modules = [
        {
          programs.strata.notifications.sound = {
            themes = [
              "freedesktop"
              "Yaru"
              "ocean"
            ];
            packages = [ pkgs.yaru-theme ];
            theme = "ocean";
            package = pkgs.kdePackages.ocean-sound-theme;
          };
          gtk.enable = true;
        }
      ];
    }).config;
  soundHmThemes = soundHm.programs.strata.notifications.sound.generated.dir;
  soundDconf = soundHm.dconf.settings."org/gnome/desktop/sound".theme-name or null;
  soundWarnings = builtins.filter (pkgs.lib.hasInfix "notifications.sound.") soundHm.warnings;
  kdeThemeOn = hm.config.home.activation.strataKdeSoundTheme.data;
  kdeThemeOff =
    (hm.extendModules {
      modules = [ { programs.strata.notifications.sound.kdeTheme = false; } ];
    }).config.home.activation.strataKdeSoundTheme.data;
  # KDE apps' own sounds (#423): turned off in kdeglobals by default; with
  # the option off, only strata's own value is taken back.
  kdeSoundsOn = hm.config.home.activation.strataKdeSounds.data;
  kdeSoundsOff =
    (hm.extendModules {
      modules = [ { programs.strata.notifications.sound.disableKdeSounds = false; } ];
    }).config.home.activation.strataKdeSounds.data;
  # Media ducking (#536): on by default, with strata's sounds: the role
  # sinks' unit and WirePlumber's level, which restarts it on a change, and
  # pipewire-pulse's untaggedRole rule. Without untaggedRole, no rule. Off
  # with the sounds off, or by hand; turned on by hand, it needs the sounds.
  duckHm = hm.config;
  duckFiles = files;
  duckOptOut =
    (hm.extendModules {
      modules = [ { programs.strata.notifications.sound.duckMedia.enable = false; } ];
    }).config.home-files;
  duckSoundOff =
    (hm.extendModules {
      modules = [ { programs.strata.notifications.sound.enable = false; } ];
    }).config.home-files;
  duckUntaggedOff =
    (hm.extendModules {
      modules = [
        {
          programs.strata.notifications.sound.duckMedia = {
            enable = true;
            level = 0.5;
            untaggedRole = null;
          };
        }
      ];
    }).config.home-files;
  duckSilent = evaluatesWith {
    programs.strata.notifications.sound = {
      enable = false;
      duckMedia.enable = true;
    };
  };
  duckNotification = evaluatesWith {
    programs.strata.notifications.sound.duckMedia = {
      enable = true;
      roles = [ "Notification" ];
    };
  };
  duckWpFragment = "wireplumber/wireplumber.conf.d/50-strata-media-roles.conf";
  duckOnChange = duckHm.xdg.configFile.${duckWpFragment}.onChange;
  duckPulseFragment = "pipewire/pipewire-pulse.conf.d/50-strata-media-roles.conf";
  soundInstalled = builtins.any (p: "${p}/share/sounds" == soundThemes) hm.config.home.packages;
  # The toolkits' theme (#447). The main home has it as it comes: on, with
  # the default (dark) palette. Then a light palette, the theme off, a home
  # with themes of the user's own, hyprqt6engine, and Qt 5 beside Qt 6.
  themeDconf = cfgOf: cfgOf.dconf.settings."org/gnome/desktop/interface" or { };
  themeQtVar = cfgOf: cfgOf.home.sessionVariables.QT_QPA_PLATFORMTHEME or "";
  themeLightHm =
    (hm.extendModules {
      modules = [
        {
          # Catppuccin Latte's two ends: text darker than the background.
          programs.strata.colors = (import ../theme.nix { inherit (pkgs) lib; }).defaultPalette // {
            base00 = "eff1f5";
            base05 = "4c4f69";
          };
        }
      ];
    }).config;
  themeOffHm = (hm.extendModules { modules = [ { programs.strata.theme.enable = false; } ]; }).config;
  themeOwnHm =
    (hm.extendModules {
      modules = [
        {
          gtk.theme.name = "Mine";
          gtk.iconTheme.name = "MyIcons";
          qt.platformTheme.name = "kde";
          home.pointerCursor.name = "MyCursor";
        }
      ];
    }).config;
  # The cursor turned off in home-manager, with strata's left as it comes.
  themeNoCursorHm =
    (hm.extendModules {
      modules = [
        {
          home.pointerCursor.enable = false;
        }
      ];
    }).config;
  # A stand-in for hyprqt6engine, laid out as its own flake builds it:
  # plugins in lib/qt-6, one level above where Qt looks in a profile.
  hyprQtEngine = pkgs.runCommand "hyprqt6engine-stand-in" { } ''
    mkdir -p $out/lib/qt-6/platformthemes $out/lib/qt-6/styles
    touch $out/lib/qt-6/platformthemes/libhyprqt6engine.so $out/lib/qt-6/styles/libhypr-style.so
  '';
  hyprQtPlugins = pkgs.lib.findFirst (
    p: pkgs.lib.hasInfix "hyprqt6engine-plugins" (p.name or "")
  ) null themeHyprQtHm.home.packages;
  # A Qt style, or a qt6ct setting, of the user's own; and GTK off.
  themeQtStyleHm = (hm.extendModules { modules = [ { qt.style.name = "adwaita-dark"; } ]; }).config;
  themeQtFontHm =
    (hm.extendModules {
      modules = [ { qt.qt6ctSettings.Fonts.general = "\"Inter,11\""; } ];
    }).config;
  themeNoGtkHm = (hm.extendModules { modules = [ { gtk.enable = false; } ]; }).config;
  themeHyprQtHm =
    (hm.extendModules {
      modules = [
        {
          programs.strata.theme.qt = {
            engine = "hyprqt6engine";
            package = hyprQtEngine;
          };
        }
      ];
    }).config;
  themeQt5Hm = (hm.extendModules { modules = [ { programs.strata.theme.qt.qt5 = true; } ]; }).config;
  # A tile or slider listed twice fails evaluation (an assertion, which
  # homeManagerConfiguration throws; the same home without it evaluates).
  evaluates =
    overlay:
    (builtins.tryEval
      (hm.extendModules { modules = [ { programs.strata.overlay = overlay; } ]; })
      .config.home-files.drvPath
    ).success;
  # strata's polkit agent and home-manager's hyprpolkitagent both on fails
  # evaluation (#359): polkit keeps one agent per session. Either alone
  # evaluates.
  evaluatesWith =
    module:
    (builtins.tryEval (hm.extendModules { modules = [ module ]; }).config.home-files.drvPath).success;
  bothAgents = evaluatesWith { services.hyprpolkitagent.enable = true; };
  hyprAgentAlone = evaluatesWith {
    services.hyprpolkitagent.enable = true;
    programs.strata.polkit.enable = false;
  };
  # strata's Bluetooth agent and blueman's applet both on fails evaluation
  # (#438): BlueZ keeps one default agent. Either alone evaluates.
  bothBluetoothAgents = evaluatesWith { services.blueman-applet.enable = true; };
  bluemanAlone = evaluatesWith {
    services.blueman-applet.enable = true;
    programs.strata.bluetooth.enable = false;
  };
  repeatedTile = evaluates {
    tiles = [
      "spend"
      "network"
      "spend"
    ];
  };
  # A name that is neither a tile nor `external:<app-id>/<tile-id>`.
  oddTile = evaluates { tiles = [ "external:no-tile-id" ]; };
  repeatedSlider = evaluates {
    sliders = [
      "mic"
      "mic"
    ];
  };
  # Remote access on: its bridge's unit, and strata-core told it is there.
  remoteFiles =
    (hm.extendModules { modules = [ { programs.strata.agents.remote.enable = true; } ]; })
    .config.home-files;
  # Night light (#252) on a sun schedule, warmer, with the shared location
  # (#406); and turned off, with its tile listed.
  nightFiles =
    (hm.extendModules {
      modules = [
        {
          programs.strata.nightLight = {
            temperature = 3400;
            schedule = {
              from = "sunset";
              to = "7:30";
            };
          };
          programs.strata.location = {
            latitude = 51.5;
            longitude = -0.1;
          };
        }
      ];
    }).config.home-files;
  # The old nightLight.location (removed in #406) fails evaluation with a
  # pointer to programs.strata.location.
  oldLocationHm = hm.extendModules {
    modules = [
      {
        programs.strata.nightLight.location = {
          latitude = 51.5;
          longitude = -0.1;
        };
      }
    ];
  };
  # home-manager throws on a failed assertion, which tryEval catches (the
  # message, "Set programs.strata.location instead…", is not reachable).
  oldLocationRefused = !(builtins.tryEval oldLocationHm.activationPackage.drvPath).success;
  # The colours' old name (#520) fails evaluation...
  oldPalette = {
    programs.strata.palette.base0D = "1e66f5";
  };
  oldPaletteRefused = !(evaluatesWith oldPalette);
  # ...with a pointer to programs.strata.colors. home-manager throws on a
  # failed assertion and tryEval cannot see the message, so a second
  # declaration of `assertions` adds only an apply: it marks every assertion
  # passed for home-manager's check and keeps the result in `failed`.
  failedMessages =
    module:
    map (a: a.message) (
      pkgs.lib.filter (a: a.failed) (
        (hm.extendModules {
          modules = [
            module
            {
              options.assertions = pkgs.lib.mkOption {
                apply = map (
                  a:
                  a
                  // {
                    assertion = true;
                    failed = !a.assertion;
                  }
                );
              };
            }
          ];
        }).config.assertions
      )
    );
  oldPaletteMessages = failedMessages oldPalette;
  oldPalettePoints =
    oldPaletteRefused
    && pkgs.lib.any (pkgs.lib.hasInfix "the colours moved to programs.strata.colors") oldPaletteMessages
    && pkgs.lib.any (pkgs.lib.hasInfix "programs.strata.palette.base0D") oldPaletteMessages
    # The whole old palette gives one message, not sixteen.
    &&
      builtins.length (failedMessages {
        programs.strata.palette = (import ../theme.nix { inherit (pkgs) lib; }).defaultPalette;
      }) == 1
    # The default home has no failed assertion at all, so the probe sees them.
    && failedMessages { } == [ ]
    # palette.hideActions is no old colour slot: it trips nothing.
    && failedMessages { programs.strata.palette.hideActions = [ "x" ]; } == [ ];
  # Explicit grants (#521): every kind set, and what is refused.
  permissionsFiles =
    (hm.extendModules {
      modules = [
        {
          programs.strata.permissions = {
            tiles."org.example.App/sync" = true;
            tiles."org.syncthing.Syncthing/sync" = false;
            attention."org.telegram.desktop" = true;
            camera."com.example.App" = false;
            commands."org.example.Backup" = true;
            commands."org.example.Nope" = false;
            microphone."com.example.App" = true;
            speakers."com.example.App" = true;
            screenshot."com.example.App" = true;
            background."com.example.App" = false;
            wallpaper."com.example.App" = true;
            notifications."org.signal.Signal" = true;
            projects."dev.zed.Zed" = true;
            share."org.signal.Signal" = false;
            gamemode."com.example.Game" = true;
            realtime."com.example.Game" = false;
          };
        }
      ];
    }).config.home-files;
  # Kinds nothing reads warn (#582), wallpaper only while it has no backend.
  permissionWarnings =
    module:
    builtins.filter (pkgs.lib.hasInfix "programs.strata.permissions")
      (hm.extendModules { modules = [ module ]; }).config.warnings;
  deadPermissionsWarn =
    let
      wallpaper.programs.strata.permissions.wallpaper."com.example.App" = true;
      microphone = permissionWarnings {
        programs.strata.permissions.microphone."com.example.App" = false;
      };
    in
    builtins.length microphone == 1
    && pkgs.lib.hasInfix "programs.strata.permissions.microphone:" (builtins.head microphone)
    && builtins.length (permissionWarnings wallpaper) == 1
    &&
      permissionWarnings {
        imports = [ wallpaper ];
        programs.strata.portals.routes."org.freedesktop.impl.portal.Wallpaper" = [ "gtk" ];
      } == [ ]
    &&
      permissionWarnings {
        imports = [ wallpaper ];
        programs.strata.portals.enable = false;
      } == [ ]
    && permissionWarnings { programs.strata.permissions.camera."com.example.App" = false; } == [ ];
  permissionsRefused = map evaluatesWith [
    { programs.strata.permissions.camera."not an id" = true; }
    { programs.strata.permissions.camera."" = true; }
    { programs.strata.permissions.tiles."org.example.App" = true; }
    { programs.strata.permissions.commands."org.example.App/run" = true; }
    { programs.strata.permissions.tiles."org.example.App/Bad_Tile" = true; }
    { programs.strata.permissions.location."org.gnome.Maps" = true; }
    { programs.strata.permissions.camera."com.example.App" = "yes"; }
  ];
  permissionsMessages = failedMessages { programs.strata.permissions.camera."not an id" = true; };
  permissionsPoint =
    !(pkgs.lib.any (x: x) permissionsRefused)
    && evaluatesWith { programs.strata.permissions.camera."com.example.App" = true; }
    && pkgs.lib.any (
      m: pkgs.lib.hasInfix "programs.strata.permissions" m && pkgs.lib.hasInfix ''camera."not an id"'' m
    ) permissionsMessages;
  # The weather widget turned on, with a location and units (#406); and on
  # without a location, which warns.
  weatherFiles =
    (hm.extendModules {
      modules = [
        {
          programs.strata = {
            location = {
              latitude = 48.85;
              longitude = 2.35;
            };
            weather = {
              enable = true;
              units = "imperial";
            };
          };
        }
      ];
    }).config.home-files;
  # The place from GeoClue (#431): written as "geoclue", and no warning.
  geoclueHm = hm.extendModules {
    modules = [
      {
        programs.strata = {
          location = "geoclue";
          weather.enable = true;
        };
      }
    ];
  };
  geoclueFiles = geoclueHm.config.home-files;
  geoclueWarns = pkgs.lib.any (pkgs.lib.hasInfix "programs.strata.location") geoclueHm.config.warnings;
  weatherNoPlaceWarns = pkgs.lib.any (pkgs.lib.hasInfix "programs.strata.location is\nnot set") (
    (hm.extendModules { modules = [ { programs.strata.weather.enable = true; } ]; }).config.warnings
  );
  # A portal backend strata's routes never pick (#446) warns, unless a route
  # names it.
  portalWarns =
    modules:
    pkgs.lib.any (pkgs.lib.hasInfix "strata's portal routing never uses")
      (hm.extendModules {
        inherit modules;
      }).config.warnings;
  strayPortal.xdg.portal.extraPortals = [ pkgs.xdg-desktop-portal-wlr ];
  strayPortalWarns =
    portalWarns [ strayPortal ]
    && !portalWarns [ ]
    && !portalWarns [
      strayPortal
      { programs.strata.portals.routes."org.freedesktop.impl.portal.ScreenCast" = [ "wlr" ]; }
    ];
  # A wallpaper as a Nix path whose name a store path cannot carry (#448):
  # copied under a fixed name. The file is empty: only the unit is read.
  nixWallpaperFiles =
    (hm.extendModules {
      modules = [ { programs.strata.wallpaper.image = ./wallpaper + "/My Wallpaper.png"; } ];
    }).config.home-files;
  noNightFiles =
    (hm.extendModules { modules = [ { programs.strata.nightLight.enable = false; } ]; })
    .config.home-files;
  # strata's lock screen turned off: the volume keys call strata-shell's
  # pill alone. And the volume keys' sound turned off (#422): they do not
  # call strata-core either.
  noLockFiles =
    (hm.extendModules {
      modules = [
        {
          programs.strata.lock.enable = false;
          programs.strata.notifications.sound.events.volume.enable = false;
        }
      ];
    }).config.home-files;
  # The share picker turned off: no xdph.conf at all.
  noShareFiles =
    (hm.extendModules { modules = [ { programs.strata.sharePicker.enable = false; } ]; })
    .config.home-files;
  # Hyprland's dialogs (#456) left to hyprland-guiutils.
  noDialogsHm = hm.extendModules { modules = [ { programs.strata.dialogs.enable = false; } ]; };
  # strata's portal routing turned off: no strata-portals.conf, and
  # Hyprland's own XDG_CURRENT_DESKTOP.
  xdgAutostartFiles =
    (hm.extendModules { modules = [ { programs.strata.systemd.xdgAutostart = true; } ]; })
    .config.home-files;
  # Electron's Wayland hint turned off (#450).
  noOzoneFiles =
    (hm.extendModules { modules = [ { programs.strata.ozoneWayland.enable = false; } ]; })
    .config.home-files;
  # A value of the user's own, which both halves must carry.
  x11OzoneFiles =
    (hm.extendModules {
      modules = [ { systemd.user.sessionVariables.ELECTRON_OZONE_PLATFORM_HINT = "x11"; } ];
    }).config.home-files;
  noPortalsHm = hm.extendModules { modules = [ { programs.strata.portals.enable = false; } ]; };
  # Secret (#298, #348): on with lock.gnomeKeyring (the standalone hm
  # above has it), or when the system runs gnome-keyring (osConfig, as
  # home-manager's NixOS module passes it); off with neither.
  noKeyringHm = hm.extendModules {
    modules = [ { programs.strata.lock.gnomeKeyring.enable = pkgs.lib.mkForce false; } ];
  };
  osKeyringHm = noKeyringHm.extendModules {
    specialArgs.osConfig.services.gnome.gnome-keyring.enable = true;
  };
  # lock.gnomeKeyring (#444) warns unless the system (osConfig) sets
  # strata's NixOS option, which starts the secrets component: with no
  # gnome-keyring, and with one that nothing starts the component of. Not
  # standalone, where nothing is known of the system.
  keyringWarns =
    h:
    pkgs.lib.any (pkgs.lib.hasInfix "programs.strata.gnomeKeyring.enable is not set") h.config.warnings;
  keyringWarnings = {
    standalone = keyringWarns hm;
    without = keyringWarns (hm.extendModules { specialArgs.osConfig = { }; });
    daemonOnly = keyringWarns (
      hm.extendModules { specialArgs.osConfig.services.gnome.gnome-keyring.enable = true; }
    );
    withOption = keyringWarns (
      hm.extendModules { specialArgs.osConfig.programs.strata.gnomeKeyring.enable = true; }
    );
  };
  # A light palette (Catppuccin Latte) and reduced motion: what the Settings
  # portal serves (#287), and the shell and lock screen standing still.
  lightFiles =
    (hm.extendModules {
      modules = [
        {
          programs.strata.colors = {
            base00 = "eff1f5";
            base01 = "e6e9ef";
            base02 = "ccd0da";
            base03 = "bcc0cc";
            base04 = "acb0be";
            base05 = "4c4f69";
            base06 = "dc8a78";
            base07 = "7287fd";
            base08 = "d20f39";
            base09 = "fe640b";
            base0A = "df8e1d";
            base0B = "40a02b";
            base0C = "179299";
            base0D = "1e66f5";
            base0E = "8839ef";
            base0F = "dd7878";
          };
          programs.strata.ui.reducedMotion = true;
        }
      ];
    }).config.home-files;
  # The research browser is the build programs.chromium configures, flags
  # included, and plain Chromium without it. Compared by derivation path, so
  # nothing is built.
  drvOf = p: p.drvPath;
  researchPackage = hm.config.programs.strata.spaces.research.package;
  chromiumHm = hm.extendModules {
    modules = [
      {
        programs.chromium = {
          enable = true;
          commandLineArgs = [ "--strata-test-flag" ];
        };
      }
    ];
  };
  researchFollowsChromium =
    drvOf chromiumHm.config.programs.strata.spaces.research.package
    == drvOf chromiumHm.config.programs.chromium.finalPackage
    && drvOf chromiumHm.config.programs.chromium.finalPackage != drvOf pkgs.chromium;
  researchDefaultsToChromium = drvOf researchPackage == drvOf pkgs.chromium;
  # `programs.strata.enable` set by a module that takes `pkgs` and decides on
  # other config, as a desktop module wrapping strata does. Any strata
  # `_module.args` that depended on `enable` would make this recurse.
  wrappedFiles =
    (hm.extendModules {
      modules = [
        (
          {
            pkgs,
            config,
            lib,
            ...
          }:
          {
            options.wrapper.shell = lib.mkOption {
              type = lib.types.str;
              default = "strata";
            };
            config = lib.mkIf (config.wrapper.shell == "strata" && pkgs.stdenv.hostPlatform.isLinux) {
              programs.strata.enable = lib.mkForce true;
            };
          }
        )
      ];
    }).config.home-files;
  # The UI fonts are installed where fontconfig finds them.
  fontsInstalled =
    builtins.elem pkgs.inter hm.config.home.packages
    && builtins.elem pkgs.jetbrains-mono hm.config.home.packages
    && hm.config.fonts.fontconfig.enable;
  hasEscapeWarning = pkgs.lib.any (pkgs.lib.hasInfix "Esc-to-close needs the Lua") hm.config.warnings;
  lockCommand = hm.config.programs.strata.lock.command;
  # The session's start command (#445), as it is and started locked. With
  # the lock off, starting locked fails evaluation.
  sessionCommand = hm.config.programs.strata.session.command;
  lockedSessionCommand =
    (hm.extendModules { modules = [ { programs.strata.session.startLocked = true; } ]; })
    .config.programs.strata.session.command;
  nullPackageSessionCommand =
    (hm.extendModules { modules = [ { wayland.windowManager.hyprland.package = null; } ]; })
    .config.programs.strata.session.command;
  startLockedWithoutLock = evaluatesWith {
    programs.strata.session.startLocked = true;
    programs.strata.lock.enable = false;
  };
  # Nor without what starts the lock screen at login.
  startLockedWithoutAutostart = evaluatesWith {
    programs.strata.session.startLocked = true;
    programs.strata.systemd.autostart = false;
  };
  startLockedWithoutSystemd = evaluatesWith {
    programs.strata.session.startLocked = true;
    wayland.windowManager.hyprland.systemd.enable = false;
  };
  startLockedEvaluates = evaluatesWith { programs.strata.session.startLocked = true; };
  # start-hyprland came with Hyprland 0.53: an older package is warned about.
  hyprlandAt =
    version:
    let
      stub = pkgs.emptyDirectory // {
        inherit version;
        override = _: stub;
      };
    in
    pkgs.lib.mkForce stub;
  # --locked-cmd came with Hyprland 0.56: starting locked with an older one
  # fails evaluation.
  startLockedOldHyprland = evaluatesWith {
    programs.strata.session.startLocked = true;
    wayland.windowManager.hyprland.package = hyprlandAt "0.55.4";
  };
  # With strata off, the command would still start locked: refused too.
  startLockedWithoutStrata = evaluatesWith {
    programs.strata.session.startLocked = true;
    programs.strata.enable = pkgs.lib.mkForce false;
  };
  # The command runs the build home-manager installs (finalPackage). Not
  # checked with XWayland off, which would compile Hyprland here.
  sessionHyprland = hm.config.wayland.windowManager.hyprland.finalPackage;
  oldHyprlandWarns = pkgs.lib.any (pkgs.lib.hasInfix "needs start-hyprland") (
    (hm.extendModules {
      modules = [ { wayland.windowManager.hyprland.package = hyprlandAt "0.52.2"; } ];
    }).config.warnings
  );
  hasWatchdogWarning = pkgs.lib.any (pkgs.lib.hasInfix "needs start-hyprland") hm.config.warnings;
  focusCommand = "${pkgs.lib.getExe' hm.config.programs.strata.package "strata"} notifications focus";
  isLua = configType == "lua";
  # What the config format cannot change is checked in hm-lua alone: each
  # variant home is a whole home-manager evaluation (about a second), and
  # hm-hyprlang would evaluate it again to the same answer. hm-hyprlang keeps
  # the variants whose Hyprland file it reads: altFiles, noLockFiles and
  # noPortalsHm.
  luaOnly = pkgs.lib.optionalString isLua;
  hyprFile = if isLua then "hyprland.lua" else "hyprland.conf";
  hyprland = hm.config.wayland.windowManager.hyprland.package;
  # Hyprland 0.57 removed the hyprlang config format and reads only Lua.
  hyprlangRemoved = pkgs.lib.versionAtLeast (pkgs.lib.getVersion hyprland) "0.57";
  hasHyprlangWarning = pkgs.lib.any (pkgs.lib.hasInfix ''configType = "hyprlang"'') hm.config.warnings;

  # What `--verify-config` has to say about the rendered file. It needs no
  # display or GPU, only a directory for its sockets and log. Hyprland 0.57
  # rejects a hyprlang file, so there the check is that it does (which is what
  # the module's warning is about); an older Hyprland must accept it.
  verifyScript = ''
    verify() {
      local dir
      dir=$(mktemp -d)
      chmod 700 "$dir"
      env -i HOME="$dir" XDG_RUNTIME_DIR="$dir" XDG_CONFIG_HOME=${files}/.config ${pkgs.lib.getExe hyprland} --verify-config -c "$hypr" >"$dir/log" 2>&1 \
        || { cat "$dir/log"; return 1; }
    }
    ${
      if isLua then
        ''
          verify || { echo "Hyprland rejects the rendered Lua config"; exit 1; }
        ''
      else if hyprlangRemoved then
        ''
          if res=$(verify); then
            echo "Hyprland ${pkgs.lib.getVersion hyprland} accepts hyprlang again: drop the warning"
            exit 1
          fi
          # Rejected by the config parser, not a crash or a missing file.
          echo "$res" | grep -qF "Config parsing result" \
            || { echo "Hyprland failed without a config parse result:"; echo "$res"; exit 1; }
          ${if hasHyprlangWarning then "" else ''echo "no warning that Hyprland dropped hyprlang"; exit 1''}
        ''
      else
        ''
          verify || { echo "Hyprland rejects the rendered hyprlang config"; exit 1; }
          ${
            if hasHyprlangWarning then
              ''echo "warning for a Hyprland that still reads hyprlang"; exit 1''
            else
              ""
          }
        ''
    }
  '';

  # The palette binding as an extended regex per format. It runs a store path,
  # so it cannot be one of the fixed strings below.
  paletteBind =
    if isLua then
      ''hl\.bind\("ALT \+ Space", \(function\(\) hl\.dispatch\(hl\.dsp\.event\("strata-key>>[^"]*"\)\) local d = \(hl\.dsp\.exec_cmd\(".*/bin/quickshell ipc ''
    else
      "^bind=ALT, Space, exec, .*/bin/quickshell ipc ";

  # The clipboard history's (Mod+V), the same way.
  clipboardBind =
    if isLua then
      ''hl\.bind\("ALT \+ V", \(function\(\) hl\.dispatch\(hl\.dsp\.event\("strata-key>>[^"]*"\)\) local d = \(hl\.dsp\.exec_cmd\(".*/bin/quickshell ipc ''
    else
      "^bind=ALT, V, exec, .*/bin/quickshell ipc ";

  # The agent window's, the same way.
  agentWindowBind =
    if isLua then
      ''hl\.bind\("ALT \+ SHIFT \+ A", \(function\(\) hl\.dispatch\(hl\.dsp\.event\("strata-key>>[^"]*"\)\) local d = \(hl\.dsp\.exec_cmd\(".*/bin/quickshell ipc ''
    else
      "^bind=ALT SHIFT, A, exec, .*/bin/quickshell ipc ";

  # The inbox's, on the bare modifier: no clash with the agent window's.
  inboxBind =
    if isLua then
      ''hl\.bind\("ALT \+ A", \(function\(\) hl\.dispatch\(hl\.dsp\.event\("strata-key>>[^"]*"\)\) local d = \(hl\.dsp\.exec_cmd\(".*/bin/quickshell ipc ''
    else
      "^bind=ALT, A, exec, .*/bin/quickshell ipc ";

  # The system monitor's (#397).
  sysmonBind =
    if isLua then
      ''hl\.bind\("ALT \+ M", \(function\(\) hl\.dispatch\(hl\.dsp\.event\("strata-key>>[^"]*"\)\) local d = \(hl\.dsp\.exec_cmd\(".*/bin/quickshell ipc ''
    else
      "^bind=ALT, M, exec, .*/bin/quickshell ipc ";

  # The notification centre's (#105).
  centreBind =
    if isLua then
      ''hl\.bind\("ALT \+ N", \(function\(\) hl\.dispatch\(hl\.dsp\.event\("strata-key>>[^"]*"\)\) local d = \(hl\.dsp\.exec_cmd\(".*/bin/quickshell ipc ''
    else
      "^bind=ALT, N, exec, .*/bin/quickshell ipc ";

  # The same settings in each format's own spelling, so a border key written in
  # the other format's shape (nested `col` vs `col.active_border`) fails here.
  expected =
    if isLua then
      [
        ''["layout"] = "lua:strata"''
        ''["gaps_out"] = 0''
        # Blur behind the glass layer surfaces (not the lock screen), at the
        # theme's strength.
        ''["size"] = 14''
        "hl.layer_rule({"
        ''["blur"] = true,''
        ''["ignore_alpha"] = 0.6,''
        ''["namespace"] = "^strata-(overlay|palette|toasts|peek|inbox|sysmon|notifications|osd|portal|polkit|bluetooth|desktop|slot)$"''
        # The desktop widgets fade themselves in; Hyprland does not too.
        ''["no_anim"] = true''
        ''["namespace"] = "^strata-desktop$"''
        ''["active_border"] = "rgba(89b4faff)"''
        ''["allow_session_lock_restore"] = true''
        ''["focus_on_activate"] = true''
        # The palette's background where nothing else draws (after the boot
        # splash, before the lock screen maps).
        ''["background_color"] = "rgb(1e1e2e)"''
        ''hl.bind("ALT + T", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+T>>test")) local d = (hl.dsp.exec_cmd("true")) if type(d) == "function" then return d() end return hl.dispatch(d) end), ({ description = "strata:''
        ''hl.bind("ALT + C", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+C>>comms")) local d = (hl.dsp.workspace.toggle_special("comms")) if type(d) == "function" then return d() end return hl.dispatch(d) end), ({ description = "strata:''
        ''hl.dispatch(hl.dsp.exec_cmd("/nix/store/''
        ''hl.bind("ALT + T", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+T>>test-release")) local d = (hl.dsp.exec_cmd("false")) if type(d) == "function" then return d() end return hl.dispatch(d) end), ({ release = true, description = "strata:''
        # The overlay on its own key, Super by default, not on `modifier`.
        ''hl.bind("Super_L", (hl.dsp.global("strata:overlay")), ({ ignore_mods = true, non_consuming = true, description = "strata:''
        ''hl.bind("ALT + F", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+F>>focus-mode")) local d = (hl.dsp.exec_cmd("${focusCommand}")) if type(d) == "function" then return d() end return hl.dispatch(d) end), ({ description = "strata:''
        ''["workspace"] = "special:comms silent"''
        ''["workspace"] = "special:research silent"''
        ''["class"] = "(?i)^(strata-research)$"''
        ''["class"] = "(?i)^(signal|vesktop|equibop|legcord|discord)$"''
        # The design viewer tiles and never takes focus as it maps.
        ''["class"] = "^strata-design$"''
        ''["no_initial_focus"] = true''
        ''["tile"] = true''
        # The scratch terminal (scratch.nix): its key, a floating box that
        # keeps focus, the palette's dim, and Esc passed to it over a space.
        ''hl.bind("ALT + grave", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+grave>>scratch")) local d = (hl.dsp.exec_cmd("/nix/store/''
        ''["class"] = "^strata-scratch$"''
        ''["stay_focused"] = true''
        ''["dim_around"] = 0.45''
        ''if w ~= nil and w.class == "strata-scratch" then''
        # The keymap (keymap.nix), under strata's layout.
        ''hl.bind("ALT + H", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+H>>focus-left")) local d = (hl.dsp.layout("focus left")) if type(d) == "function" then return d() end return hl.dispatch(d) end), ({ description = "strata:''
        ''hl.bind("ALT + SHIFT + H", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+SHIFT+H>>move-column-left")) local d = (hl.dsp.layout("swap")) if type(d) == "function" then return d() end return hl.dispatch(d) end), ({ description = "strata:''
        ''hl.bind("ALT + SHIFT + J", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+SHIFT+J>>move-window-down")) local d = (hl.dsp.layout("move down")) if type(d) == "function" then return d() end return hl.dispatch(d) end), ({ description = "strata:''
        ''hl.bind("ALT + Tab", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+Tab>>previous-project")) local d = (hl.dsp.exec_cmd("/nix/store/''
        ''/bin/strata project previous")) if type(d) == "function" then return d() end return hl.dispatch(d) end), ({ description = "strata:''
        ''hl.bind("ALT + O", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+O>>move-project-to-monitor")) local d = (hl.dsp.exec_cmd("/nix/store/''
        ''/bin/strata project move")) if type(d) == "function" then return d() end return hl.dispatch(d) end), ({ description = "strata:''
        # A bind that is a callback itself (research's, which starts the
        # browser first) is run, not dispatched (#495).
        ''hl.bind("ALT + R", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+R>>research")) local d = (function()''
        ''hl.bind("ALT + Q", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+Q>>close-window")) local d = (hl.dsp.window.close()) if type(d) == "function" then return d() end return hl.dispatch(d) end), ({ description = "strata:close-window" }))''
        ''hl.bind("ALT + Return", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+Return>>terminal")) local d = (hl.dsp.exec_cmd("/nix/store/''
        ''hl.bind("XF86AudioRaiseVolume", (hl.dsp.exec_cmd("''
        # strata's own sound level (#425): Shift with the volume keys.
        ''hl.bind("SHIFT + XF86AudioRaiseVolume", (hl.dsp.exec_cmd("''
        ''({ locked = true, repeating = true, description = "strata:''
      ]
    else
      [
        "gaps_out=0"
        # Blur behind the glass layer surfaces (not the lock screen), at the
        # theme's strength.
        "size=14"
        "layerrule=blur on, match:namespace ^strata-(overlay|palette|toasts|peek|inbox|sysmon|notifications|osd|portal|polkit|bluetooth|desktop|slot)$"
        "layerrule=ignore_alpha 0.6, match:namespace ^strata-(overlay|palette|toasts|peek|inbox|sysmon|notifications|osd|portal|polkit|bluetooth|desktop|slot)$"
        "layerrule=no_anim on, match:namespace ^strata-desktop$"
        "col.active_border=rgba(89b4faff)"
        "allow_session_lock_restore=true"
        "focus_on_activate=true"
        "background_color=rgb(1e1e2e)"
        "bind=ALT, T, exec, true"
        "bind=ALT, C, togglespecialworkspace, comms"
        "bind=ALT, R, exec, /nix/store/"
        "bind=ALT, R, togglespecialworkspace, research"
        "bindr=ALT, T, exec, false"
        "bindin=, Super_L, global, strata:overlay"
        "bind=ALT, F, exec, ${focusCommand}"
        "windowrule=workspace special:comms silent, match:class (?i)^(signal|vesktop|equibop|legcord|discord)$"
        "windowrule=workspace special:research silent, match:class (?i)^(strata-research)$"
        # The design viewer tiles and never takes focus as it maps.
        "windowrule=tile on, match:class ^strata-design$"
        "windowrule=no_initial_focus on, match:class ^strata-design$"
        # The scratch terminal (scratch.nix).
        "bind=ALT, grave, exec, /nix/store/"
        "windowrule=float on, match:class ^strata-scratch$"
        "windowrule=size monitor_w*0.7 monitor_h*0.55, match:class ^strata-scratch$"
        "windowrule=stay_focused on, match:class ^strata-scratch$"
        "dim_around=0.45"
        # The keymap (keymap.nix).
        "bind=ALT, H, movefocus, l"
        # Without strata's layout, the window keys any layout takes.
        "bind=ALT SHIFT, H, movewindow, l"
        "bind=ALT SHIFT, J, movewindow, d"
        "bind=ALT, Tab, exec, /nix/store/"
        "/bin/strata project previous"
        "bind=ALT SHIFT, O, exec, /nix/store/"
        "/bin/strata window move-monitor"
        "bind=ALT, Q, killactive,"
        "bind=ALT, Return, exec, /nix/store/"
        "bindle=, XF86AudioRaiseVolume, exec, "
        "bindl=, XF86AudioMute, exec, "
        "bindle=SHIFT, XF86AudioRaiseVolume, exec, "
        "bindl=SHIFT, XF86AudioMute, exec, "
      ];
in
pkgs.runCommand "strata-hm-${configType}" { } ''
  set -euo pipefail
  units=${files}/.config/systemd/user
  hypr=${files}/.config/hypr/${hyprFile}

  # The layout (#442), on by default with Lua: the Lua layout, loaded
  # before the settings that name it, with its options; the window keys
  # send it layout messages. Off with hyprlang, which cannot load it:
  # `general.layout` is left to the Hyprland config.
  ${
    if isLua then
      ''
        layout=${files}/.config/hypr/strata/layout.lua
        test -e "$layout" || { echo "no strata/layout.lua"; exit 1; }
        grep -qF 'hl.layout.register("strata"' "$layout" \
          && grep -qF '["terminal_class"] = "Alacritty"' "$layout" \
          && grep -qF '["side_visible"] = 1' "$layout" \
          && grep -qF '["ratio"] = 0.6' "$layout" \
          || { echo "strata/layout.lua lacks the layout or its options"; cat "$layout"; exit 1; }
        grep -qF 'require("strata.layout")' "$hypr" \
          && grep -qF '["layout"] = "lua:strata"' "$hypr" \
          || { echo "the Hyprland config does not load and use strata's layout"; exit 1; }
        test "$(grep -nF 'require("strata.layout")' "$hypr" | cut -d: -f1)" -lt "$(grep -nF '["layout"] = "lua:strata"' "$hypr" | cut -d: -f1)" \
          || { echo "strata's layout is named before it is registered"; exit 1; }
        grep -qF 'hl.dsp.layout("focus left")' "$hypr" \
          && grep -qF 'hl.dsp.layout("ratio +0.05")' "$hypr" \
          && grep -qF 'hl.dsp.layout("swap")' "$hypr" \
          || { echo "the window keys do not drive strata's layout"; exit 1; }
      ''
    else
      ''
        ! grep -qE '^ *layout=' "$hypr" \
          || { echo "general.layout is set without strata's layout"; grep -n layout "$hypr"; exit 1; }
        ! grep -qE 'layoutmsg' "$hypr" \
          || { echo "a layout message is bound without strata's layout"; grep -n layoutmsg "$hypr"; exit 1; }
        test ! -e ${files}/.config/hypr/strata/layout.lua \
          || { echo "a Lua layout is written for a hyprlang config"; exit 1; }
      ''
  }

  for unit in strata.target strata-core.service strata-shell.service strata-sidecar.service strata-lock.service strata-lockd.service; do
    test -e "$units/$unit" || { echo "missing $unit"; exit 1; }
  done
  test -e "$units/graphical-session.target.wants/strata.target" \
    || { echo "strata.target is not wanted by graphical-session.target"; exit 1; }
  grep -qx 'BindsTo=graphical-session.target' "$units/strata.target" \
    || { echo "strata.target is not bound to graphical-session.target"; exit 1; }
  # XDG autostart entries run only when asked for (#338).
  ! grep -q 'xdg-desktop-autostart.target' "$units/strata.target" \
    || { echo "strata.target starts XDG autostart entries by default"; exit 1; }
  ${luaOnly ''
    grep -qx 'Wants=xdg-desktop-autostart.target' ${xdgAutostartFiles}/.config/systemd/user/strata.target \
      || { echo "systemd.xdgAutostart does not start xdg-desktop-autostart.target"; exit 1; }
  ''}
  for unit in strata-core.service strata-shell.service strata-sidecar.service strata-lock.service strata-lockd.service; do
    grep -qx 'PartOf=strata.target' "$units/$unit" \
      || { echo "$unit is not PartOf strata.target"; exit 1; }
    test -e "$units/strata.target.wants/$unit" \
      || { echo "$unit is not wanted by strata.target"; exit 1; }
  done
  # The daemon runs with a config carrying this home's layout, the dispatch
  # syntax for the Hyprland config format, the terminal it restores, the
  # comms apps whose notifications open the comms space, the git that
  # makes hosted agents' worktrees, and the agent host build it expects.
  # Inhibitors outlive a restart of strata-core (#290).
  grep -qx 'FileDescriptorStoreMax=128' "$units/strata-core.service" \
    && grep -qx 'FileDescriptorStorePreserve=restart' "$units/strata-core.service" \
    && grep -qx 'NotifyAccess=main' "$units/strata-core.service" \
    || { echo "strata-core.service keeps no fd store"; cat "$units/strata-core.service"; exit 1; }
  core=$(grep -o -- '--config /nix/store/[^ ]*' "$units/strata-core.service" | cut -d' ' -f2)
  test -n "$core" || { echo "strata-core.service has no --config"; cat "$units/strata-core.service"; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e '
    .layout == "${if isLua then "strata" else "hyprland"}"
    and .hyprland.dispatchSyntax == "${if isLua then "lua" else "hyprlang"}"
    and (.terminal.command[0] | endswith("/bin/alacritty"))
    and (.terminal.launcher[0] | endswith("/bin/systemd-run"))
    and .terminal.appId == "Alacritty"
    and .terminal.restoreCommands == ["nvim"]
    and .comms.classes == ["signal", "vesktop", "equibop", "legcord", "discord"]
    and .agentsKeepAwake == {"enable": true, "maxHours": 4}
    and (.notifications | del(.sound)) == {"mute": ["Spotify"], "noToasts": ["Slack"], "silent": ["Steam"]}
    and .notifications.sound.enable and .notifications.sound.whileLocked
    and .notifications.sound.whileSharing
    and .notifications.sound.normal == "message-new-instant"
    and .notifications.sound.agent == "message-attention"
    and .notifications.sound.longTurn == 30
    and .notifications.sound.events.agentDone == {"enable": true, "name": "complete"}
    and .notifications.sound.events.agentFailed.name == "dialog-error"
    and .notifications.sound.events.screenshot == {"enable": true, "name": "screen-capture"}
    and .notifications.sound.events.powerUnplug == {"enable": false, "name": "power-unplug"}
    and .notifications.sound.events.batteryCritical.name == "battery-caution"
    and .notifications.sound.events.preview == {"enable": true, "name": "audio-volume-change"}
    and .notifications.sound.events.volume == {"enable": true, "name": "audio-volume-change"}
    and (.notifications.sound.selfSounding | any(. == "vesktop"))
    and (.notifications.sound.player | test("^/nix/store/[^/]*-pipewire-[^/]*/bin/pw-play$"))
    and .notifications.sound.theme == "strata"
    and .notifications.sound.volume == 0.4
    and .notifications.sound.themeDirs == ["${soundThemes}"]
    and (.notifications.sound.fallback | test("^/nix/store/[^/]*-sound-theme-freedesktop-[^/]*/share/sounds$"))
    and (.git | endswith("/bin/git"))
    and .theme == "/home/strata/.config/strata/theme.json"
    and (has("claude") | not)
    and (.agentHost.build | test("^/nix/store/[^/]*-strata-sidecar-[^/]*$"))
    and (.agentHost.restart | .[0] | endswith("/bin/systemctl"))
    and (.agentHost.restart[1:] == ["--user", "restart", "strata-sidecar.service"])
    and (.design.viewer | length == 1 and (.[0] | endswith("/bin/strata-design")))
    and .design.approve == {}
    and .scratch.class == "strata-scratch"
    and .scratch.args == ["-o", "window.opacity=0.78", "-o", "window.padding.x=16", "-o", "window.padding.y=12"]
    and .clipboardHistory.enabled == true
    and .clipboardHistory.maxEntries == 100
    and .clipboardHistory.maxTotalBytes == 67108864
    and (.clipboardHistory.excludeSources | index("chrome-extension://hdokiejnpimakedhajhdlcegeplioahd/") != null)
    and (.share.slurp | endswith("/bin/slurp"))
    and (.recordings.recorder | endswith("/bin/gpu-screen-recorder"))
    and .recordings.dir == "/home/strata/Videos/Recordings"
    and .recordings.maxMinutes == 30
    and .recordings.audio == "none"
    and .recordings.showKeys == true
    and .share.showKeys == false
    and .share.offerKeys == ${if isLua then "true" else "false"}
    and .recordings.enable == true
    and (.capture.pwDump | endswith("/bin/pw-dump"))
    and .polkit == {"enable": true, "maxFailures": 3}
    and .bluetooth == {"enable": true}
    and .firmware == {"enable": true, "securityOnly": false}
    and .drives == {"enable": true}
    and .projects == {"firstOpen": ["agents", {"app": "obsidian"}, {"command": ["true"]}]}
    and (has("remote") | not)
    and .nightLight == {"enable": true, "temperature": 4000, "schedule": null}
    and .location == null
    and .weather == {"enable": false, "units": "metric"}
    and .calendar == {"lock": "off"}
    and .tiles == {"approved": []}
    and .permissions == []
  ' "$core" >/dev/null || { echo "unexpected strata-core config:"; cat "$core"; exit 1; }
  # The cursor reaches Hyprland's own environment, in either format.
  grep -q 'XCURSOR_THEME.*Adwaita' ${files}/.config/hypr/${hyprFile} \
    && grep -q 'XCURSOR_SIZE.*24' ${files}/.config/hypr/${hyprFile} \
    || { echo "the cursor theme does not reach Hyprland's env"; cat ${files}/.config/hypr/${hyprFile}; exit 1; }
  test ${
    builtins.toJSON (
      builtins.toJSON {
        inherit (hm.config.systemd.user.sessionVariables) XCURSOR_THEME XCURSOR_SIZE;
      }
    )
  } = '{"XCURSOR_SIZE":24,"XCURSOR_THEME":"Adwaita"}' \
    || { echo "the cursor does not reach systemd's user environment"; exit 1; }
  # Qt's platform theme and plugin path reach Hyprland's env too.
  grep -q 'QT_QPA_PLATFORMTHEME.*qt6ct' ${files}/.config/hypr/${hyprFile} \
    && grep -q 'QT_PLUGIN_PATH.*lib/qt-6/plugins' ${files}/.config/hypr/${hyprFile} \
    || { echo "Qt's platform theme does not reach Hyprland's env"; cat ${files}/.config/hypr/${hyprFile}; exit 1; }
  ${luaOnly ''
    # The toolkits' theme (#447), as it comes: GTK 3 on adw-gtk3's dark
    # variant, GTK 4 with no theme, the palette as libadwaita's named
    # colours in both, the icons and the cursor.
    gtk3=${files}/.config/gtk-3.0
    gtk4=${files}/.config/gtk-4.0
    for line in gtk-theme-name=adw-gtk3-dark gtk-icon-theme-name=Papirus-Dark \
        gtk-cursor-theme-name=Adwaita gtk-cursor-theme-size=24 gtk-application-prefer-dark-theme=true; do
      grep -qx "$line" $gtk3/settings.ini \
        || { echo "GTK 3's settings.ini lacks $line"; cat $gtk3/settings.ini; exit 1; }
    done
    grep -qx 'gtk-icon-theme-name=Papirus-Dark' $gtk4/settings.ini \
      && ! grep -q 'gtk-theme-name' $gtk4/settings.ini \
      || { echo "GTK 4's settings.ini: no icon theme, or a theme"; cat $gtk4/settings.ini; exit 1; }
    for css in $gtk3/gtk.css $gtk4/gtk.css; do
      for line in 'window_bg_color #1e1e2e' 'window_fg_color #cdd6f4' 'view_bg_color #181825' \
          'card_bg_color #313244' 'accent_bg_color #89b4fa' 'accent_fg_color #1e1e2e' \
          'destructive_bg_color #f38ba8' 'success_color #a6e3a1' 'warning_color #f9e2af'; do
        grep -qx "@define-color $line;" $css \
          || { echo "$css lacks $line"; cat $css; exit 1; }
      done
      ! grep -q '@import' $css || { echo "$css imports a theme"; cat $css; exit 1; }
    done
    test ${
      builtins.toJSON (
        builtins.toJSON {
          inherit (themeDconf hm.config)
            color-scheme
            gtk-theme
            icon-theme
            cursor-theme
            cursor-size
            ;
        }
      )
    } = '{"color-scheme":"prefer-dark","cursor-size":24,"cursor-theme":"Adwaita","gtk-theme":"adw-gtk3-dark","icon-theme":"Papirus-Dark"}' \
      || { echo "dconf's interface keys are not the theme's"; exit 1; }

    # Qt: qt6ct alone, Fusion, and a colour scheme of three rows of 22
    # colours with the palette in QPalette's places (Window is the 11th,
    # Highlight the 13th).
    qtct=${files}/.config/qt6ct/qt6ct.conf
    grep -qx 'style=Fusion' $qtct && grep -qx 'custom_palette=true' $qtct \
      && grep -qx 'fixed="monospace,9"' $qtct \
      && grep -qx 'icon_theme=Papirus-Dark' $qtct \
      || { echo "unexpected qt6ct.conf"; cat $qtct; exit 1; }
    qtColors=$(sed -n 's/^color_scheme_path=//p' $qtct)
    test "$(head -n1 "$qtColors")" = '[ColorScheme]' \
      && test "$(grep -cE '^(active|disabled|inactive)_colors=(#ff[0-9a-f]{6}, ){21}#ff[0-9a-f]{6}$' "$qtColors")" = 3 \
      || { echo "the Qt colour scheme is not three rows of 22 colours"; cat "$qtColors"; exit 1; }
    test "$(sed -n 's/^active_colors=//p' "$qtColors" | cut -d, -f11,13 | tr -d ' ')" = '#ff1e1e2e,#ff89b4fa' \
      || { echo "Window and Highlight are not the background and the accent"; cat "$qtColors"; exit 1; }
    # Disabled text is tertiary; the rest is as active.
    test "$(sed -n 's/^disabled_colors=//p' "$qtColors" | cut -d, -f1,11 | tr -d ' ')" = '#ff7f849c,#ff1e1e2e' \
      || { echo "unexpected disabled colours"; cat "$qtColors"; exit 1; }
    test ${themeQtVar hm.config} = qt6ct \
      || { echo "QT_QPA_PLATFORMTHEME is not qt6ct"; exit 1; }
    ! test -e ${files}/.config/qt5ct \
      || { echo "qt5ct.conf is written without theme.qt.qt5"; exit 1; }

    toolkit=${files}/.config/hypr/hyprtoolkit.conf
    for line in 'background = 0xff1e1e2e' 'base = 0xff181825' 'text = 0xffcdd6f4' \
        'accent = 0xff89b4fa' 'font_family = Inter' 'font_family_monospace = Test Mono' \
        'icon_theme = Papirus-Dark'; do
      grep -qx "$line" $toolkit || { echo "hyprtoolkit.conf lacks $line"; cat $toolkit; exit 1; }
    done

    # A light palette: the light theme, icons and scheme, and dark text on
    # nothing: the accent is nearer the light background, so text on it is
    # the dark foreground.
    light=${themeLightHm.home-files}/.config
    grep -qx 'gtk-theme-name=adw-gtk3' $light/gtk-3.0/settings.ini \
      && grep -qx 'gtk-icon-theme-name=Papirus-Light' $light/gtk-3.0/settings.ini \
      && ! grep -q 'prefer-dark' $light/gtk-3.0/settings.ini \
      && grep -qx '@define-color accent_fg_color #4c4f69;' $light/gtk-4.0/gtk.css \
      && grep -qx 'icon_theme=Papirus-Light' $light/qt6ct/qt6ct.conf \
      || { echo "a light palette does not get the light theme"; cat $light/gtk-3.0/settings.ini $light/gtk-4.0/gtk.css; exit 1; }
    test ${(themeDconf themeLightHm).color-scheme} = prefer-light \
      || { echo "a light palette's dconf colour scheme is not prefer-light"; exit 1; }

    # Off: none of it, as before the option.
    test ${
      pkgs.lib.boolToString (
        themeOffHm.gtk.enable
        || themeOffHm.qt.enable
        || themeOffHm.home.pointerCursor.enable
        || themeDconf themeOffHm != { }
      )
    } = false \
      || { echo "theme.enable = false still sets GTK, Qt, the cursor or dconf"; exit 1; }
    for f in gtk-3.0 gtk-4.0 qt6ct hypr/hyprtoolkit.conf; do
      ! test -e ${themeOffHm.home-files}/.config/$f \
        || { echo "theme.enable = false still writes $f"; exit 1; }
    done
    ! grep -q XCURSOR ${themeOffHm.home-files}/.config/hypr/${hyprFile} \
      || { echo "theme.enable = false still sets Hyprland's cursor"; exit 1; }

    # Themes of the user's own win, and reach what strata tells: dconf,
    # hyprtoolkit and Hyprland. Another platform theme leaves no qt6ct.conf.
    own=${themeOwnHm.home-files}/.config
    grep -qx 'gtk-theme-name=Mine' $own/gtk-3.0/settings.ini \
      && grep -qx 'gtk-icon-theme-name=MyIcons' $own/gtk-3.0/settings.ini \
      && grep -qx 'gtk-cursor-theme-name=MyCursor' $own/gtk-3.0/settings.ini \
      && grep -qx 'icon_theme = MyIcons' $own/hypr/hyprtoolkit.conf \
      && grep -q 'XCURSOR_THEME.*MyCursor' $own/hypr/${hyprFile} \
      || { echo "the user's own themes do not win"; cat $own/gtk-3.0/settings.ini $own/hypr/hyprtoolkit.conf; exit 1; }
    # A cursor of the user's own keeps home-manager's size, not strata's 24.
    grep -qx 'gtk-cursor-theme-size=32' $own/gtk-3.0/settings.ini \
      && grep -q 'XCURSOR_SIZE.*32' $own/hypr/${hyprFile} \
      || { echo "a cursor of the user's own takes strata's size"; cat $own/gtk-3.0/settings.ini; exit 1; }
    # The cursor off in home-manager: no cursor variables anywhere.
    test ${
      pkgs.lib.boolToString (themeNoCursorHm.systemd.user.sessionVariables ? XCURSOR_THEME)
    } = false \
      && ! grep -q XCURSOR ${themeNoCursorHm.home-files}/.config/hypr/${hyprFile} \
      || { echo "home.pointerCursor.enable = false still sets XCURSOR variables"; exit 1; }
    ! grep -q QT_ $own/hypr/${hyprFile} \
      || { echo "Qt's variables are in Hyprland's env beside another platform theme"; exit 1; }
    ! test -e $own/qt6ct \
      || { echo "qt6ct.conf is written beside another platform theme"; exit 1; }
    test ${
      builtins.toJSON (
        builtins.toJSON {
          inherit (themeDconf themeOwnHm) gtk-theme icon-theme cursor-theme;
          qt = themeQtVar themeOwnHm;
        }
      )
    } = '{"cursor-theme":"MyCursor","gtk-theme":"Mine","icon-theme":"MyIcons","qt":"kde"}' \
      || { echo "the user's own themes do not reach dconf, or Qt's is replaced"; exit 1; }

    # hyprqt6engine: its own file with the same colour scheme, from a
    # package the user supplies; without one, evaluation fails.
    hyprqt=${themeHyprQtHm.home-files}/.config/hypr/hyprqt6engine.conf
    grep -qx '  style = Fusion' $hyprqt && grep -qx '  icon_theme = Papirus-Dark' $hyprqt \
      && test "$(sed -n 's/^  color_scheme = //p' $hyprqt)" = "$qtColors" \
      || { echo "unexpected hyprqt6engine.conf"; cat $hyprqt; exit 1; }
    test ${themeQtVar themeHyprQtHm} = hyprqt6engine \
      && ! test -e ${themeHyprQtHm.home-files}/.config/qt6ct \
      || { echo "hyprqt6engine is not the platform theme alone"; exit 1; }
    test ${
      pkgs.lib.boolToString (evaluatesWith {
        programs.strata.theme.qt.engine = "hyprqt6engine";
      })
    } = false \
      || { echo "hyprqt6engine without a package evaluates"; exit 1; }

    # The plugins end up where Qt looks in a profile.
    test -e ${hyprQtPlugins}/lib/qt-6/plugins/platformthemes/libhyprqt6engine.so \
      && test -e ${hyprQtPlugins}/lib/qt-6/plugins/styles/libhypr-style.so \
      || { echo "hyprqt6engine's plugins are not under lib/qt-6/plugins"; exit 1; }

    # A Qt style of the user's own: no platform theme, no qt6ct.conf.
    test -z ${builtins.toJSON (themeQtVar themeQtStyleHm)} \
      && ! test -e ${themeQtStyleHm.home-files}/.config/qt6ct \
      || { echo "strata's platform theme is set beside the user's Qt style"; exit 1; }
    # A qt6ct setting of the user's own joins strata's.
    grep -qx 'style=Fusion' ${themeQtFontHm.home-files}/.config/qt6ct/qt6ct.conf \
      && grep -q '^general=' ${themeQtFontHm.home-files}/.config/qt6ct/qt6ct.conf \
      || { echo "a qt6ct setting of the user's own replaces strata's"; cat ${themeQtFontHm.home-files}/.config/qt6ct/qt6ct.conf; exit 1; }
    # With GTK off, Qt is still told Papirus, so strata installs it; with
    # GTK on, home-manager's GTK module does.
    grep -qx 'icon_theme=Papirus-Dark' ${themeNoGtkHm.home-files}/.config/qt6ct/qt6ct.conf \
      && test ${
        pkgs.lib.boolToString (
          builtins.elem pkgs.papirus-icon-theme themeNoGtkHm.home.packages
          && builtins.elem pkgs.papirus-icon-theme hm.config.home.packages
        )
      } = true \
      || { echo "the icon theme is not installed"; exit 1; }

    # Qt 5 beside Qt 6: qt5ct's file too, under the name both answer to.
    cmp ${themeQt5Hm.home-files}/.config/qt5ct/qt5ct.conf ${themeQt5Hm.home-files}/.config/qt6ct/qt6ct.conf \
      && test ${themeQtVar themeQt5Hm} = qt5ct \
      || { echo "theme.qt.qt5 does not set qt5ct up"; exit 1; }
  ''}
  ${luaOnly ''
    # The default order, in the generated theme, and where each default
    # sound comes from with it (#419): the first theme with the file.
    grep -qx 'Inherits=ocean,Yaru,freedesktop' ${soundThemes}/strata/index.theme \
      || { echo "the generated sound theme does not inherit the default order"; cat ${soundThemes}/strata/index.theme; exit 1; }
    for want in \
      message-new-instant:ocean dialog-warning:ocean message-attention:ocean \
      bell:ocean completion-success:ocean completion-fail:ocean \
      power-plug:ocean power-unplug:ocean battery-low:ocean battery-caution:ocean \
      audio-volume-change:ocean dialog-error:ocean complete:Yaru screen-capture:freedesktop; do
      got=
      for theme in ocean Yaru freedesktop; do
        if [ -e ${soundThemes}/$theme/stereo/''${want%%:*}.oga ]; then got=$theme; break; fi
      done
      [ "$got" = "''${want##*:}" ] \
        || { echo "''${want%%:*} comes from '$got', not ''${want##*:}"; exit 1; }
    done
    test "$(readlink ${hm.config.home-files}/.local/share/sounds/strata/index.theme)" \
      = ${soundThemes}/strata/index.theme \
      || { echo "the generated sound theme is not in ~/.local/share/sounds"; exit 1; }
    test ${pkgs.lib.boolToString soundInstalled} = true \
      || { echo "the sound themes are not installed"; exit 1; }
    # Another order: freedesktop stays last, the deprecated `theme` goes
    # first (and both deprecated options warn), and the one generated
    # directory reaches strata-core.
    grep -qx 'Inherits=ocean,Yaru,freedesktop' ${soundHmThemes}/strata/index.theme \
      || { echo "the sound themes are not in the order asked for"; cat ${soundHmThemes}/strata/index.theme; exit 1; }
    test -e ${soundHmThemes}/ocean/stereo/bell.oga && test -e ${soundHmThemes}/Yaru/stereo/complete.oga \
      && test -e ${soundHmThemes}/freedesktop/stereo/screen-capture.oga \
      || { echo "a sound theme package's theme is missing"; ls ${soundHmThemes}; exit 1; }
    test ${toString (builtins.length soundWarnings)} = 2 \
      || { echo "sound.theme and sound.package do not each warn"; exit 1; }
    soundCore=$(grep -o -- '--config /nix/store/[^ ]*' ${soundHm.home-files}/.config/systemd/user/strata-core.service | cut -d' ' -f2)
    ${pkgs.lib.getExe pkgs.jq} -e '.notifications.sound.theme == "strata"
      and .notifications.sound.themeDirs == ["${soundHmThemes}"]' "$soundCore" >/dev/null \
      || { echo "the sound themes do not reach strata-core"; cat "$soundCore"; exit 1; }
    grep -qx 'gtk-sound-theme-name=strata' ${soundHm.home-files}/.config/gtk-3.0/settings.ini \
      || { echo "gtk-sound-theme-name is not the sound theme"; cat ${soundHm.home-files}/.config/gtk-3.0/settings.ini; exit 1; }
    test ${builtins.toJSON soundDconf} = strata \
      || { echo "dconf's sound theme-name is not the sound theme"; exit 1; }
    grep -q -- '--group Sounds --key Theme strata' ${pkgs.writeText "kde-theme-on" kdeThemeOn} \
      || { echo "KDE apps are not given the sound theme"; cat ${pkgs.writeText "kde-theme-on" kdeThemeOn}; exit 1; }
    grep -q -- '--group Sounds --key Theme --delete' ${pkgs.writeText "kde-theme-off" kdeThemeOff} \
      && ! grep -q -- '--key Theme strata' ${pkgs.writeText "kde-theme-off" kdeThemeOff} \
      || { echo "kdeTheme = false still names the sound theme"; cat ${pkgs.writeText "kde-theme-off" kdeThemeOff}; exit 1; }
    grep -q -- '--group Sounds --key Enable --type bool false' ${pkgs.writeText "kde-on" kdeSoundsOn} \
      || { echo "KDE apps' own sounds are not turned off"; cat ${pkgs.writeText "kde-on" kdeSoundsOn}; exit 1; }
    grep -q -- '--group Sounds --key Enable --delete' ${pkgs.writeText "kde-off" kdeSoundsOff} \
      && ! grep -q -- '--type bool false' ${pkgs.writeText "kde-off" kdeSoundsOff} \
      || { echo "disableKdeSounds = false still turns KDE sounds off"; cat ${pkgs.writeText "kde-off" kdeSoundsOff}; exit 1; }
    test ${
      builtins.toJSON (hm.config.dconf.settings."org/gnome/desktop/sound".theme-name or null)
    } = strata \
      || { echo "dconf's sound theme-name is not the generated theme"; exit 1; }
  ''}
  # Media ducking (#536).
  for home in ${duckOptOut} ${duckSoundOff}; do
    test ! -e "$home/.config/systemd/user/strata-media-roles.service" \
      && test ! -e "$home/.config/${duckWpFragment}" \
      && test ! -e "$home/.config/${duckPulseFragment}" \
      || { echo "media ducking is on with duckMedia.enable or sound.enable off ($home)"; exit 1; }
  done
  duckUnit=${duckFiles}/.config/systemd/user/strata-media-roles.service
  grep -qx 'PartOf=strata.target' "$duckUnit" \
    && grep -qx 'BindsTo=pipewire.service' "$duckUnit" \
    && grep -qx 'After=wireplumber.service' "$duckUnit" \
    && test -e ${duckFiles}/.config/systemd/user/strata.target.wants/strata-media-roles.service \
    && test -e ${duckFiles}/.config/systemd/user/pipewire.service.wants/strata-media-roles.service \
    || { echo "strata-media-roles.service does not follow strata.target and PipeWire"; cat "$duckUnit"; exit 1; }
  rolesConf=$(grep -o -- '-c /nix/store/[^ ]*' "$duckUnit" | cut -d' ' -f2)
  ${pkgs.lib.getExe pkgs.jq} -e '. as $c | [."context.modules"[] | select(.name == "libpipewire-module-loopback") | .args."capture.props"]
    | length == 2
    and (map(select(."node.name" == "strata.role.media"))[0] | ."device.intended-roles" == ["Music", "Movie", "Game"]
         and ."policy.role-based.target" and ."policy.role-based.action.lower-priority" == "mix")
    and (map(select(."node.name" == "strata.role.notification"))[0] | ."device.intended-roles" == ["Notification"]
         and ."policy.role-based.target" and ."policy.role-based.action.lower-priority" == "duck")
    and all(has("policy.role-based.preferred-target") | not)
    and ([$c."context.modules"[] | select(.name == "libpipewire-module-loopback") | .args."playback.props"]
         | all(."state.restore-props" == false and ."media.role" == "Loopback"))' "$rolesConf" >/dev/null \
    || { echo "the role sinks are not as WirePlumber needs them"; cat "$rolesConf"; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e '."wireplumber.settings" == {"linking.role-based.duck-level": 0.3}' \
    ${duckFiles}/.config/${duckWpFragment} >/dev/null \
    || { echo "WirePlumber's ducking settings are wrong"; cat ${duckFiles}/.config/${duckWpFragment}; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e '."wireplumber.settings" == {"linking.role-based.duck-level": 0.5}' \
    ${duckUntaggedOff}/.config/${duckWpFragment} >/dev/null \
    || { echo "the level is not WirePlumber's"; cat ${duckUntaggedOff}/.config/${duckWpFragment}; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e '."stream.rules" == [{"matches": [{"media.role": null}], "actions": {"update-props": {"media.role": "Music"}}}]' \
    ${duckFiles}/.config/${duckPulseFragment} >/dev/null \
    || { echo "untaggedRole is not a pipewire-pulse stream rule"; cat ${duckFiles}/.config/${duckPulseFragment}; exit 1; }
  test ! -e ${duckUntaggedOff}/.config/${duckPulseFragment} \
    || { echo "untaggedRole = null still writes a stream rule"; exit 1; }
  grep -qF 'try-restart wireplumber.service' ${pkgs.writeText "duck-onchange" duckOnChange} \
    || { echo "a change to the ducking settings does not restart WirePlumber"; exit 1; }
  ${if duckSilent then ''echo "duckMedia evaluates with sound.enable = false"; exit 1'' else ""}
  ${
    if duckNotification then
      ''echo "duckMedia evaluates with Notification among the ducked roles"; exit 1''
    else
      ""
  }

  # External tiles named in Nix are approved in strata-core's config (#367).
  altCore=$(grep -o -- '--config /nix/store/[^ ]*' ${altFiles}/.config/systemd/user/strata-core.service | cut -d' ' -f2)
  ${pkgs.lib.getExe pkgs.jq} -e '.tiles == {"approved": ["org.syncthing.Syncthing/sync"]}' "$altCore" >/dev/null \
    || { echo "a tile named in Nix is not approved in strata-core's config:"; cat "$altCore"; exit 1; }
  # Explicit grants reach strata-core's config as {table, id, app, values},
  # and not as approved tiles (#521).
  permCore=$(grep -o -- '--config /nix/store/[^ ]*' ${permissionsFiles}/.config/systemd/user/strata-core.service | cut -d' ' -f2)
  ${pkgs.lib.getExe pkgs.jq} -e '.tiles == {"approved": []} and .permissions == [
    {"table":"strata-attention","id":"urgent","app":"org.telegram.desktop","values":["yes"]},
    {"table":"background","id":"background","app":"com.example.App","values":["no"]},
    {"table":"devices","id":"camera","app":"com.example.App","values":["no"]},
    {"table":"strata-commands","id":"org.example.Backup","app":"org.example.Backup","values":["yes"]},
    {"table":"strata-commands","id":"org.example.Nope","app":"org.example.Nope","values":["no"]},
    {"table":"gamemode","id":"gamemode","app":"com.example.Game","values":["yes"]},
    {"table":"devices","id":"microphone","app":"com.example.App","values":["yes"]},
    {"table":"notifications","id":"notification","app":"org.signal.Signal","values":["yes"]},
    {"table":"strata-projects","id":"projects","app":"dev.zed.Zed","values":["yes"]},
    {"table":"realtime","id":"realtime","app":"com.example.Game","values":["no"]},
    {"table":"screenshot","id":"screenshot","app":"com.example.App","values":["yes"]},
    {"table":"strata-share","id":"share","app":"org.signal.Signal","values":["no"]},
    {"table":"devices","id":"speakers","app":"com.example.App","values":["yes"]},
    {"table":"strata-tiles","id":"org.example.App/sync","app":"org.example.App","values":["yes"]},
    {"table":"strata-tiles","id":"org.syncthing.Syncthing/sync","app":"org.syncthing.Syncthing","values":["no"]},
    {"table":"wallpaper","id":"wallpaper","app":"com.example.App","values":["yes"]}
  ]' "$permCore" >/dev/null \
    || { echo "programs.strata.permissions is not in strata-core's config as set:"; cat "$permCore"; exit 1; }
  ${
    if deadPermissionsWarn then
      ""
    else
      ''echo "programs.strata.permissions does not warn of the kinds nothing reads"; exit 1''
  }
  ${
    if permissionsPoint then
      ""
    else
      ''echo "programs.strata.permissions accepts a bad key, kind or type, or names the wrong offender"; exit 1''
  }
  # What a design's Approve asks for, only where set (#386), beside the
  # viewer.
  ${pkgs.lib.getExe pkgs.jq} -e '.design.approve == {"pullRequest": false, "message": "Ship it."} and (.design.viewer | length == 1)' "$altCore" >/dev/null \
    || { echo "design.approve is not in strata-core's config as set:"; cat "$altCore"; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e '.calendar == {"lock": "titles"}' "$altCore" >/dev/null \
    || { echo "lock.agenda does not reach strata-core's config:"; cat "$altCore"; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e '.firmware == {"enable": true, "securityOnly": true}' "$altCore" >/dev/null \
    || { echo "firmware.securityOnly does not reach strata-core's config:"; cat "$altCore"; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e '.drives == {"enable": false}' "$altCore" >/dev/null \
    || { echo "drives.enable does not reach strata-core's config:"; cat "$altCore"; exit 1; }

  # The wallpaper (#448): no unit until an image is set; then swaybg under
  # strata.target, with the path as one argument that systemd leaves as
  # written (`%` and `$` doubled).
  test ! -e "$units/strata-wallpaper.service" \
    || { echo "strata-wallpaper.service without wallpaper.image"; exit 1; }
  altUnits=${altFiles}/.config/systemd/user
  grep -qxE 'ExecStart=/nix/store/[^ ]*-swaybg-[^/]*/bin/swaybg --mode fit --color "#0A0b0C" --image "/home/strata/My Pictures/100%% \$\$HOME\.png"' "$altUnits/strata-wallpaper.service" \
    || { echo "strata-wallpaper.service does not run swaybg with the image, mode and colour"; cat "$altUnits/strata-wallpaper.service"; exit 1; }
  grep -qx 'PartOf=strata.target' "$altUnits/strata-wallpaper.service" \
    && test -e "$altUnits/strata.target.wants/strata-wallpaper.service" \
    || { echo "strata-wallpaper.service is not part of strata.target"; exit 1; }
  grep -qxE 'ExecStart=/nix/store/[^ ]*/bin/swaybg --mode fill --color "#[0-9a-fA-F]{6}" --image "/nix/store/[a-z0-9]{32}-strata-wallpaper"' ${nixWallpaperFiles}/.config/systemd/user/strata-wallpaper.service \
    || { echo "a Nix path wallpaper is not copied to the store under a fixed name"; cat ${nixWallpaperFiles}/.config/systemd/user/strata-wallpaper.service; exit 1; }

  # Night light (#252): hyprsunset under strata.target, untinted and with
  # no profiles of its own, and the schedule in strata-core's config.
  # Exactly `--identity`: hyprsunset 0.4.0 exits on `--config <path>`.
  grep -qE '^ExecStart=/nix/store/[^ ]*-hyprsunset-[^/]*/bin/hyprsunset --identity$' "$units/strata-hyprsunset.service" \
    || { echo "strata-hyprsunset.service does not run hyprsunset untinted"; cat "$units/strata-hyprsunset.service"; exit 1; }
  sunsetHome=$(sed -n 's/^Environment=XDG_CONFIG_HOME=//p' "$units/strata-hyprsunset.service")
  test -f "$sunsetHome/hypr/hyprsunset.conf" && test ! -s "$sunsetHome/hypr/hyprsunset.conf" \
    || { echo "strata-hyprsunset.service has no empty config to find"; cat "$units/strata-hyprsunset.service"; exit 1; }
  grep -qx 'PartOf=strata.target' "$units/strata-hyprsunset.service" \
    && test -e "$units/strata.target.wants/strata-hyprsunset.service" \
    || { echo "strata-hyprsunset.service is not part of strata.target"; exit 1; }
  ${luaOnly ''
    nightCore=$(grep -o -- '--config /nix/store/[^ ]*' ${nightFiles}/.config/systemd/user/strata-core.service | cut -d' ' -f2)
    ${pkgs.lib.getExe pkgs.jq} -e '
      .nightLight == {"enable": true, "temperature": 3400, "schedule": {"from": "sunset", "to": "7:30"}}
      and .location == {"latitude": 51.5, "longitude": -0.1}
    ' "$nightCore" >/dev/null || { echo "the night light schedule does not reach strata-core:"; cat "$nightCore"; exit 1; }
    ${
      if oldLocationRefused then
        ""
      else
        ''echo "nightLight.location does not fail with a pointer to programs.strata.location"; exit 1''
    }
    ${
      if weatherNoPlaceWarns then
        ""
      else
        ''echo "no warning that weather.enable needs a location"; exit 1''
    }
    ${
      if strayPortalWarns then
        ""
      else
        ''echo "a stray portal backend does not warn, or a routed one does"; exit 1''
    }
    ${
      if
        keyringWarnings == {
          standalone = false;
          without = true;
          daemonOnly = true;
          withOption = false;
        }
      then
        ""
      else
        ''echo "lock.gnomeKeyring warns wrongly about the system's keyring option: ${builtins.toJSON keyringWarnings}"; exit 1''
    }
    weatherCore=$(grep -o -- '--config /nix/store/[^ ]*' ${weatherFiles}/.config/systemd/user/strata-core.service | cut -d' ' -f2)
    ${pkgs.lib.getExe pkgs.jq} -e '
      .location == {"latitude": 48.85, "longitude": 2.35} and .weather == {"enable": true, "units": "imperial"}
    ' "$weatherCore" >/dev/null || { echo "the location and units do not reach strata-core:"; cat "$weatherCore"; exit 1; }
    geoclueCore=$(grep -o -- '--config /nix/store/[^ ]*' ${geoclueFiles}/.config/systemd/user/strata-core.service | cut -d' ' -f2)
    ${pkgs.lib.getExe pkgs.jq} -e '.location == "geoclue"' "$geoclueCore" >/dev/null \
      || { echo "location = \"geoclue\" does not reach strata-core:"; cat "$geoclueCore"; exit 1; }
    ${
      if geoclueWarns then
        ''echo "location = \"geoclue\" warns about a missing location"; exit 1''
      else
        ""
    }
    test ! -e ${noNightFiles}/.config/systemd/user/strata-hyprsunset.service \
      || { echo "strata-hyprsunset.service with night light off"; exit 1; }
    noNightCore=$(grep -o -- '--config /nix/store/[^ ]*' ${noNightFiles}/.config/systemd/user/strata-core.service | cut -d' ' -f2)
    ${pkgs.lib.getExe pkgs.jq} -e '.nightLight.enable == false' "$noNightCore" >/dev/null \
      || { echo "strata-core is not told night light is off"; cat "$noNightCore"; exit 1; }
    noNightShell=$(grep -o '/nix/store/[^ ]*/share/strata/shell' ${noNightFiles}/.config/systemd/user/strata-shell.service | head -n1)
    grep -qF 'overlayTiles: ["network","bluetooth","keep-awake","timers","spend","power-mode","charge-limit","location","external"]' "$noNightShell/ShellConfig.qml" \
      || { echo "night light's tile stays with night light off"; cat "$noNightShell/ShellConfig.qml"; exit 1; }
  ''}

  # The scratch terminal as a panel (scratch.nix). By default nothing of it
  # is there: no backend for strata-core, a shell.qml as written, and the
  # window rules (checked with the rest of the Hyprland config). With it,
  # strata-core and the shell get one tmux command line, on strata's own
  # socket and config; the shell finds the terminal plugin and the
  # palette's colour scheme through shell.qml's pragmas; the panel's
  # namespace is blurred; and no window rule is left.
  ${pkgs.lib.getExe pkgs.jq} -e '.scratch | has("backend") or has("tmux") | not' "$core" >/dev/null \
    || { echo "strata-core is given a scratch backend by default"; cat "$core"; exit 1; }
  windowShell=$(grep -o '/nix/store/[^ ]*/share/strata/shell' "$units/strata-shell.service" | head -n1)
  grep -qF 'scratchPanel: false' "$windowShell/ShellConfig.qml" && ! grep -q '^//@ pragma' "$windowShell/shell.qml" \
    || { echo "the default shell is set up for the scratch panel"; head -n3 "$windowShell/shell.qml"; exit 1; }
  panelUnits=${panelFiles}/.config/systemd/user
  panelCore=$(grep -o -- '--config /nix/store/[^ ]*' "$panelUnits/strata-core.service" | cut -d' ' -f2)
  ${pkgs.lib.getExe pkgs.jq} -e '
    .scratch.backend == "panel"
    and (.scratch.tmux[0] | test("^/nix/store/[^/]*-tmux-[^/]*/bin/tmux$"))
    and .scratch.tmux[1:4] == ["-L", "strata-scratch", "-f"]
    and (.scratch.tmux[4] | test("^/nix/store/[^/]*-strata-scratch-tmux.conf$"))
  ' "$panelCore" >/dev/null || { echo "the scratch panel does not reach strata-core:"; cat "$panelCore"; exit 1; }
  panelShell=$(grep -o '/nix/store/[^ ]*/share/strata/shell' "$panelUnits/strata-shell.service" | head -n1)
  panelTmux=$(${pkgs.lib.getExe pkgs.jq} -c '.scratch.tmux' "$panelCore")
  grep -qF 'scratchPanel: true' "$panelShell/ShellConfig.qml" \
    && grep -qF "scratchTmux: $panelTmux" "$panelShell/ShellConfig.qml" \
    || { echo "the shell and strata-core disagree about the scratch panel's tmux"; cat "$panelShell/ShellConfig.qml"; exit 1; }
  sed -n '1,2p' "$panelShell/shell.qml" > panel-pragmas
  grep -qE '^//@ pragma Env QML_IMPORT_PATH = /nix/store/[^/]*-qmltermwidget-[^/]*/lib/qt-6/qml$' panel-pragmas \
    && grep -qxF "//@ pragma Env COLORSCHEMES_DIR = $panelShell/scratch/color-schemes" panel-pragmas \
    && test -e "$panelShell/scratch/color-schemes/Strata.colorscheme" \
    && test -e "$(sed -n 's|^//@ pragma Env QML_IMPORT_PATH = ||p' panel-pragmas)/QMLTermWidget/qmldir" \
    || { echo "the panel shell does not find its terminal or colour scheme"; cat panel-pragmas; exit 1; }
  panelConf=$(${pkgs.lib.getExe pkgs.jq} -r '.scratch.tmux[4]' "$panelCore")
  grep -qx 'set -g status off' "$panelConf" && grep -qx 'set -g prefix None' "$panelConf" \
    && grep -q '^set -s copy-command .*/bin/wl-copy' "$panelConf" \
    || { echo "the scratch panel's tmux is not made invisible:"; cat "$panelConf"; exit 1; }
  panelHypr=${panelFiles}/.config/hypr/${hyprFile}
  grep -qF 'desktop|slot|scratch)$' "$panelHypr" \
    || { echo "the scratch panel's layer is not blurred"; exit 1; }
  ! grep -qE 'stay_focused|dim_around' "$panelHypr" \
    || { echo "the scratch window's rules stay with the panel backend"; grep -nE 'stay_focused|dim_around' "$panelHypr"; exit 1; }
  # Esc over a space reaches the panel's terminal: the rule looks for its
  # layer, not for a scratch window (Lua only, as the Esc bind is).
  ${pkgs.lib.optionalString isLua ''
    grep -qF 'hl.get_layers({ namespace = "strata-scratch" })' "$panelHypr" \
      && grep -qF 'layer.mapped ~= false and layer.keyboard_interactivity ~= 0' "$panelHypr" \
      && ! grep -qF 'w.class == "strata-scratch"' "$panelHypr" \
      || { echo "Esc does not reach the scratch panel over a space"; exit 1; }
    ! grep -qF 'get_layers' "$hypr" \
      || { echo "the default Esc rule looks for the scratch panel"; exit 1; }
  ''}
  grep -q 'scratch toggle' "$panelHypr" \
    || { echo "the scratch key is gone with the panel backend"; exit 1; }

  # Remote access: off by default (no unit, nothing in the config above);
  # on, the bridge runs under strata.target and strata-core offers setup.
  # Nothing about Discord is in Nix.
  test ! -e "$units/strata-remote.service" || { echo "strata-remote.service without remote access"; exit 1; }
  ${luaOnly ''
    remoteUnits=${remoteFiles}/.config/systemd/user
    grep -q '^ExecStart=/nix/store/[^ ]*/bin/strata-remote$' "$remoteUnits/strata-remote.service" \
      || { echo "strata-remote.service does not run strata-remote"; cat "$remoteUnits/strata-remote.service"; exit 1; }
    grep -qx 'PartOf=strata.target' "$remoteUnits/strata-remote.service" \
      || { echo "strata-remote.service is not PartOf strata.target"; exit 1; }
    test -e "$remoteUnits/strata.target.wants/strata-remote.service" \
      || { echo "strata-remote.service is not wanted by strata.target"; exit 1; }
    remoteCore=$(grep -o -- '--config /nix/store/[^ ]*' "$remoteUnits/strata-core.service" | cut -d' ' -f2)
    ${pkgs.lib.getExe pkgs.jq} -e '.remote == {"enable": true}' "$remoteCore" >/dev/null \
      || { echo "strata-core is not told remote access is installed:"; cat "$remoteCore"; exit 1; }
  ''}

  # The design viewer strata-core starts: the patched Quickshell (and only
  # it: the shell keeps the cached build) on its own config, with this
  # home's Theme.qml, and QtWebEngine where its QML engine finds it.
  viewer=$(${pkgs.lib.getExe pkgs.jq} -r '.design.viewer[0]' "$core")
  design=$(grep -o '/nix/store/[^ "]*/share/strata/design' "$viewer" | head -n1)
  test -n "$design" || { echo "the design viewer runs no design config"; cat "$viewer"; exit 1; }
  for file in shell.qml DesignWindow.qml DesignView.qml DesignPage.qml DesignTheme.qml StrataState.qml Theme.qml DesignConfig.qml; do
    test -e "$design/$file" || { echo "design config lacks $file"; exit 1; }
  done
  grep -q '^//@ pragma AppId strata-design$' "$design/shell.qml" \
    || { echo "the design viewer does not set the app id its window rule matches"; exit 1; }
  grep -q 'property real scale: 1.25' "$design/Theme.qml" \
    || { echo "the design viewer's Theme.qml lacks the scale"; exit 1; }
  grep -q 'quickshell-webengine-[^/]*/bin/quickshell' "$viewer" \
    || { echo "the design viewer does not run the patched Quickshell"; cat "$viewer"; exit 1; }
  grep -q 'qtwebengine-[^/]*/lib/qt-6/qml' "$viewer" \
    || { echo "the design viewer cannot import QtWebEngine"; cat "$viewer"; exit 1; }
  if grep -q webengine "$units/strata-shell.service"; then
    echo "strata-shell runs the patched Quickshell"; exit 1
  fi

  # Claude Code reports to strata through a hook on every event the
  # adapter reads, next to (not instead of) the user's own hooks.
  claude=${files}/.claude/settings.json
  test -e "$claude" || { echo "no Claude Code settings"; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e --argjson events '${builtins.toJSON hm.config.programs.strata.agents.claudeCode.events}' '
    def strata: .hooks | any(.command | test("/bin/strata agent hook --adapter claude-code$"));
    ($events | length) > 10
    and ([$events[] as $e | .hooks[$e] | any(strata)] | all)
    and (.hooks.Stop | any(.hooks | any(.command == "notify-send done")))
    and (.hooks.Stop | length == 2)
    and ([.hooks[][] | select(strata) | .hooks[] | .timeout] | all(. == 5))
  ' "$claude" >/dev/null || { echo "unexpected Claude Code settings:"; cat "$claude"; exit 1; }

  grep -qx 'KillMode=process' "$units/strata-shell.service" \
    || { echo "strata-shell.service would kill the apps it launched"; exit 1; }

  # The agent host is on (programs.claude-code is), runs the sidecar, and is
  # left alone by a switch, which would otherwise stop hosted agents
  # mid-turn. programs.claude-code has no package here, so the SDK finds
  # `claude` itself: no --claude.
  sidecar="$units/strata-sidecar.service"
  grep -qx "ExecStart=/nix/store/[^ ]*-strata-sidecar-[^ ]*/bin/strata-sidecar --launcher /home/strata/.config/strata/agent-launcher" "$sidecar" \
    || { echo "unexpected strata-sidecar ExecStart:"; cat "$sidecar"; exit 1; }
  # Each agent's Claude Code runs in a scope of its own, in
  # strata-agents.slice, with the default limits; an OOM kill inside one
  # stops neither it nor the sidecar, and the sidecar's stop ends them all.
  launcher=${files}/.config/strata/agent-launcher
  for want in \
    "/bin/systemd-run --user --scope --quiet --collect" \
    "--slice=strata-agents.slice" \
    "--property=MemoryMax=50%" \
    "--property=OOMPolicy=continue" \
    "--property=BindsTo=strata-sidecar.service" \
    "--property=After=strata-sidecar.service" \
    '--unit="strata-agent-$name-$$"' \
    '-- "''${STRATA_AGENT_CLAUDE:-claude}" "$@"' \
    "echo 500 > /proc/self/oom_score_adj"; do
    grep -qF -- "$want" "$launcher" || { echo "the agent launcher lacks $want:"; cat "$launcher"; exit 1; }
  done
  if grep -qE 'MemoryHigh|MemorySwapMax' "$launcher"; then
    echo "the agent launcher sets a limit left unset:"; cat "$launcher"; exit 1
  fi
  ${pkgs.bash}/bin/bash -n "$launcher"
  slice="$units/strata-agents.slice"
  grep -qx 'MemoryMax=75%' "$slice" && grep -qx 'X-RestartIfChanged=false' "$slice" \
    || { echo "unexpected strata-agents.slice:"; cat "$slice"; exit 1; }
  # No strata unit is stopped by the kernel killing one of its processes.
  for unit in strata-core.service strata-shell.service strata-sidecar.service strata-lock.service strata-lockd.service; do
    grep -qx 'OOMPolicy=continue' "$units/$unit" || { echo "$unit stops on an OOM kill"; cat "$units/$unit"; exit 1; }
    grep -qx 'ManagedOOMPreference=avoid' "$units/$unit" || { echo "$unit has no oomd preference"; exit 1; }
  done
  grep -qx 'X-RestartIfChanged=false' "$sidecar" \
    || { echo "a switch would restart strata-sidecar.service"; cat "$sidecar"; exit 1; }
  grep -qx 'Wants=strata-core.service' "$sidecar" \
    || { echo "strata-sidecar.service does not want strata-core"; exit 1; }
  # strata-core expects the build the unit runs, and restarts a stale one.
  build=$(${pkgs.lib.getExe pkgs.jq} -r .agentHost.build "$core")
  grep -q "^ExecStart=$build/bin/strata-sidecar " "$sidecar" \
    || { echo "strata-core expects $build, not the sidecar the unit runs:"; cat "$sidecar"; exit 1; }
  ${luaOnly ''
    ${
      let
        limited =
          (hm.extendModules {
            modules = [
              {
                programs.strata.agents.host.memory = {
                  max = "8G";
                  high = "6G";
                  swapMax = "0";
                  total = {
                    max = "90%";
                    swapMax = "25%";
                  };
                };
              }
            ];
          }).config.home-files;
        unlimited =
          (hm.extendModules {
            modules = [ { programs.strata.agents.host.memory.enable = false; } ];
          }).config.home-files;
      in
      ''
        # The limits as set.
        limited_launcher=${limited}/.config/strata/agent-launcher
        for want in MemoryMax=8G MemoryHigh=6G MemorySwapMax=0; do
          grep -qF -- "--property=$want" "$limited_launcher" \
            || { echo "the agent launcher lacks $want:"; cat "$limited_launcher"; exit 1; }
        done
        grep -qx 'MemoryMax=90%' ${limited}/.config/systemd/user/strata-agents.slice \
          && grep -qx 'MemorySwapMax=25%' ${limited}/.config/systemd/user/strata-agents.slice \
          || { echo "unexpected strata-agents.slice:"; cat ${limited}/.config/systemd/user/strata-agents.slice; exit 1; }
        # Off: agents in the sidecar's cgroup, as before, which still
        # survives an OOM kill in it.
        grep -qx 'ExecStart=/nix/store/[^ ]*-strata-sidecar-[^ ]*/bin/strata-sidecar' ${unlimited}/.config/systemd/user/strata-sidecar.service \
          || { echo "agents.host.memory.enable = false still uses the launcher"; exit 1; }
        grep -qx 'OOMPolicy=continue' ${unlimited}/.config/systemd/user/strata-sidecar.service \
          || { echo "strata-sidecar.service stops on an OOM kill"; exit 1; }
        [ ! -e ${unlimited}/.config/systemd/user/strata-agents.slice ] && [ ! -e ${unlimited}/.config/strata/agent-launcher ] \
          || { echo "agents.host.memory.enable = false still writes the slice or the launcher"; exit 1; }
      ''
    }
    ${
      let
        sidecarWithClaude =
          (hm.extendModules {
            modules = [ { programs.strata.agents.host.claude = "/opt/claude code/claude"; } ];
          }).config.home-files;
      in
      ''
        grep -qF -- "--claude '/opt/claude code/claude'" ${sidecarWithClaude}/.config/systemd/user/strata-sidecar.service \
          || { echo "strata-sidecar.service does not run agents.host.claude"; exit 1; }
        # A hand-off resumes the session in a terminal with the same Claude Code.
        claude_core=$(grep -o -- '--config /nix/store/[^ ]*' ${sidecarWithClaude}/.config/systemd/user/strata-core.service | cut -d' ' -f2)
        ${pkgs.lib.getExe pkgs.jq} -e '.claude == "/opt/claude code/claude"' "$claude_core" >/dev/null \
          || { echo "strata-core does not hand off to agents.host.claude:"; cat "$claude_core"; exit 1; }
      ''
    }
  ''}

  # With the lock on, the apps wait for the first unlock (strata-lockd starts
  # strata-unlocked.target), so the login keyring is open when they start.
  # The units are named after systemd's convention for apps
  # (`app-strata-<desktop id>.service`, `-` in the id as `\x2d`; app-unit.nix),
  # so the app id can be read off their cgroups.
  research='app-strata-strata\x2dresearch'
  for unit in "$research" app-strata-signal 'app-strata-org.example.Chat\x2dApp'; do
    test -e "$units/$unit.service" || { echo "missing $unit.service"; ls "$units"; exit 1; }
    test -e "$units/strata-unlocked.target.wants/$unit.service" \
      || { echo "$unit is not wanted by strata-unlocked.target"; exit 1; }
    test ! -e "$units/graphical-session.target.wants/$unit.service" \
      || { echo "$unit starts at login, before the keyring is unlocked"; exit 1; }
  done
  ! ls "$units" | grep -E '^strata-(comms-|research)' \
    || { echo "units under their old names remain"; exit 1; }
  test -e "$units/strata-unlocked.target" || { echo "missing strata-unlocked.target"; exit 1; }
  grep -qF -- "--unlocked-unit strata-unlocked.target" "$units/strata-lockd.service" \
    || { echo "strata-lockd does not start strata-unlocked.target"; exit 1; }
  grep -q -- '--user-data-dir=/home/strata/.local/share/strata/research-chromium' "$units/$research.service" \
    || { echo "research browser lacks its own profile"; exit 1; }
  grep -q -- '--class=strata-research' "$units/$research.service" \
    || { echo "research browser lacks --class"; exit 1; }
  # Its key starts the unit through a script (the `\x2d` would not survive
  # sh -c or a Lua string), and its desktop id exists, hidden, doing the same.
  start=$(grep -o '/nix/store/[^" ]*-strata-research-start' "$hypr" | head -1)
  grep -qxF "exec ${pkgs.systemd}/bin/systemctl --user start '$research.service'" "$start" \
    || { echo "the research key does not start $research.service:"; cat "$start"; exit 1; }
  entry=${hm.config.home.path}/share/applications/strata-research.desktop
  grep -qx "Exec=$start" "$entry" && grep -qx 'NoDisplay=true' "$entry" \
    || { echo "strata-research.desktop does not start the research unit:"; cat "$entry"; exit 1; }

  # The media space is off by default: no rule, bind or unit.
  ! grep -qE 'special:media|media"\)' "$hypr" \
    || { echo "media is rendered while off"; exit 1; }
  test ! -e "$units/app-strata-spotify.service" || { echo "Spotify has a unit while media is off"; exit 1; }
  # On, media and the custom spaces each get theirs, in both formats.
  shypr=${spacesFiles}/.config/hypr/${hyprFile}
  sunits=${spacesFiles}/.config/systemd/user
  for want in ${
    pkgs.lib.escapeShellArgs (
      if isLua then
        [
          ''hl.bind("ALT + S", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+S>>media")) local d = (function()''
          ''hl.dispatch(hl.dsp.workspace.toggle_special("media"))''
          ''["workspace"] = "special:media silent"''
          ''["class"] = "(?i)^(spotify)$"''
          ''hl.bind("ALT + B", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+B>>space-notes")) local d = (hl.dsp.workspace.toggle_special("notes"))''
          ''["workspace"] = "special:notes silent"''
          ''["class"] = "(?i)^(obsidian)$"''
          ''hl.bind("ALT + G", (function() hl.dispatch(hl.dsp.event("strata-key>>ALT+G>>space-quiet")) local d = (function()''
          ''["workspace"] = "special:quiet silent"''
          ''["special:media"] = "media"''
          ''["special:notes"] = "notes"''
        ]
      else
        [
          "bind=ALT, S, exec, /nix/store/"
          "bind=ALT, S, togglespecialworkspace, media"
          "windowrule=workspace special:media silent, match:class (?i)^(spotify)$"
          "bind=ALT, B, togglespecialworkspace, notes"
          "windowrule=workspace special:notes silent, match:class (?i)^(obsidian)$"
          "bind=ALT, G, exec, /nix/store/"
          "bind=ALT, G, togglespecialworkspace, quiet"
          "windowrule=workspace special:quiet silent, match:class (?i)^(quiet-app)$"
        ]
    )
  }; do
    grep -qF -- "$want" "$shypr" || { echo "the media and custom spaces lack: $want"; exit 1; }
  done
  ! grep -qF '["special:quiet"]' "$shypr" || { echo "a space with escape = false is in Esc's table"; exit 1; }
  # Spotify starts on the first key press, not at login, natively on Wayland;
  # notes' app at login (the first unlock); quiet's only on its key.
  for unit in app-strata-spotify app-strata-obsidian app-strata-quiet; do
    test -e "$sunits/$unit.service" || { echo "missing $unit.service"; ls "$sunits"; exit 1; }
  done
  test -e "$sunits/strata-unlocked.target.wants/app-strata-obsidian.service" \
    || { echo "a custom space's app does not start at the first unlock"; exit 1; }
  for unit in app-strata-spotify app-strata-quiet; do
    test ! -e "$sunits/strata-unlocked.target.wants/$unit.service" \
      || { echo "$unit starts at login with autostart off"; exit 1; }
  done
  grep -qxF 'Environment="NIXOS_OZONE_WL=1"' "$sunits/app-strata-spotify.service" \
    || { echo "Spotify's unit does not ask for Wayland:"; cat "$sunits/app-strata-spotify.service"; exit 1; }
  grep -qxF 'Description=strata media: spotify' "$sunits/app-strata-spotify.service" \
    || { echo "Spotify's unit is misnamed"; exit 1; }
  mstart=$(grep -o '/nix/store/[^" ]*-strata-media-start' "$shypr" | head -1)
  grep -qxF "exec ${pkgs.systemd}/bin/systemctl --user start app-strata-spotify.service" "$mstart" \
    || { echo "the media key does not start Spotify's unit:"; cat "$mstart"; exit 1; }
  ${
    if spotifyDefaults then
      ""
    else
      ''echo "media's Spotify lost its defaults with its command set"; exit 1''
  }
  ${
    if spacesRefused then
      ""
    else
      ''echo "a bad custom space, or one sharing an app or class, evaluates"; exit 1''
  }
  ${
    if oldPalettePoints then
      ""
    else
      ''echo "programs.strata.palette.base0D does not fail with a pointer to programs.strata.colors"; exit 1''
  }
  ${if disabledSpaceShares then "" else ''echo "a disabled space may not share a class"; exit 1''}
  # Mod+Return's terminal gets a scope named for the terminal, as strata-core's do.
  terminal=$(grep -o '/nix/store/[^" ]*-strata-terminal' "$hypr" | head -1)
  grep -qF -- "--unit=app-strata-Alacritty-\"\$suffix\" --" "$terminal" \
    || { echo "Mod+Return's terminal scope is not named for the terminal:"; cat "$terminal"; exit 1; }

  # The screen-share picker (#289): xdph runs a wrapper that runs `strata
  # share-picker`; "don't ask again" starts off unless asked for, and the
  # user's own xdph settings follow strata's.
  xdph=${files}/.config/hypr/xdph.conf
  wrapper=$(sed -n 's/^ *custom_picker_binary = //p' "$xdph")
  test -x "$wrapper" || { echo "xdph.conf has no picker:"; cat "$xdph"; exit 1; }
  grep -qE '^exec /nix/store/[^ ]*/bin/strata share-picker "\$@"$' "$wrapper" \
    || { echo "the share picker wrapper does not run strata share-picker:"; cat "$wrapper"; exit 1; }
  grep -qx '  allow_token_by_default = false' "$xdph" \
    || { echo "xdph.conf remembers by default:"; cat "$xdph"; exit 1; }
  grep -qx '  allow_token_by_default = true' ${altFiles}/.config/hypr/xdph.conf \
    || { echo "rememberByDefault does not reach xdph.conf"; cat ${altFiles}/.config/hypr/xdph.conf; exit 1; }
  grep -qx '  max_fps = 30' ${altFiles}/.config/hypr/xdph.conf \
    || { echo "extraConfig does not reach xdph.conf"; cat ${altFiles}/.config/hypr/xdph.conf; exit 1; }
  ${luaOnly ''
    test ! -e ${noShareFiles}/.config/hypr/xdph.conf \
      || { echo "sharePicker.enable = false still writes xdph.conf"; exit 1; }
  ''}

  # Wayland for Electron apps (#450): the hint in Hyprland's environment and
  # in systemd's user environment, where strata-core's launches get it.
  ${
    if isLua then
      ''
        grep -qF 'hl.env("ELECTRON_OZONE_PLATFORM_HINT", "auto")' "$hypr" \
          || { echo "Hyprland's config does not set ELECTRON_OZONE_PLATFORM_HINT"; exit 1; }
      ''
    else
      ''
        grep -qx 'env=ELECTRON_OZONE_PLATFORM_HINT,auto' "$hypr" \
          || { echo "Hyprland's config does not set ELECTRON_OZONE_PLATFORM_HINT"; exit 1; }
      ''
  }
  grep -qx 'ELECTRON_OZONE_PLATFORM_HINT=auto' ${files}/.config/environment.d/10-home-manager.conf \
    || { echo "systemd's user environment lacks ELECTRON_OZONE_PLATFORM_HINT"; exit 1; }
  if grep -qs 'ELECTRON_OZONE_PLATFORM_HINT' \
    ${noOzoneFiles}/.config/hypr/${hyprFile} \
    ${noOzoneFiles}/.config/environment.d/10-home-manager.conf; then
    echo "ozoneWayland.enable = false still sets ELECTRON_OZONE_PLATFORM_HINT"; exit 1
  fi
  grep -q 'ELECTRON_OZONE_PLATFORM_HINT.*x11' ${x11OzoneFiles}/.config/hypr/${hyprFile} \
    && ! grep -q 'ELECTRON_OZONE_PLATFORM_HINT.*auto' ${x11OzoneFiles}/.config/hypr/${hyprFile} \
    && grep -qx 'ELECTRON_OZONE_PLATFORM_HINT=x11' ${x11OzoneFiles}/.config/environment.d/10-home-manager.conf \
    || { echo "a user's ELECTRON_OZONE_PLATFORM_HINT does not reach both Hyprland and systemd"; exit 1; }

  # Hyprland's dialogs (#456): the profile's hyprland-dialog runs `strata
  # dialog`, falling back to guiutils' own. It is found first only because
  # nixpkgs' Hyprland wrapper appends guiutils to PATH, so that is checked
  # too.
  stand=${hm.config.home.path}/bin/hyprland-dialog
  grep -qE '^exec /nix/store/[^ ]*/bin/strata dialog --fallback /nix/store/[^ ]*-hyprland-guiutils-[^ ]*/bin/hyprland-dialog -- "\$@"$' "$stand" \
    || { echo "the profile's hyprland-dialog does not run strata dialog:"; cat "$stand"; exit 1; }
  if test -e ${noDialogsHm.config.home.path}/bin/hyprland-dialog; then
    echo "dialogs.enable = false still puts hyprland-dialog in the profile"; exit 1
  fi
  ${luaOnly ''
    if test -e ${hyprland}/bin/.Hyprland-wrapped; then
      grep -aqF -- "--suffix 'PATH'" ${hyprland}/bin/Hyprland \
        || { echo "Hyprland's wrapper no longer appends to PATH: the profile's hyprland-dialog may not come first"; exit 1; }
    fi
  ''}

  # Portals (#286): strata's routing, read because the session's desktop is
  # strata:Hyprland, and strata's backend in the profile, activated through
  # strata-core's unit.
  conf=${files}/.config/xdg-desktop-portal/strata-portals.conf
  test -e "$conf" || { echo "no strata-portals.conf"; exit 1; }
  grep -qx 'default=hyprland;gtk' "$conf" \
    && grep -qx 'org.freedesktop.impl.portal.Wallpaper=none' "$conf" \
    && grep -qx 'org.freedesktop.impl.portal.Inhibit=strata' "$conf" \
    || { echo "strata-portals.conf lacks strata's routes:"; cat "$conf"; exit 1; }
  altConf=${altFiles}/.config/xdg-desktop-portal/strata-portals.conf
  grep -qx 'org.freedesktop.impl.portal.Wallpaper=gtk' "$altConf" \
    && grep -qx 'org.freedesktop.impl.portal.Secret=none' "$altConf" \
    && grep -qx 'default=hyprland;gtk' "$altConf" \
    || { echo "portals.routes do not merge over strata's:"; cat "$altConf"; exit 1; }
  ${
    if isLua then
      ''
        grep -qF 'hl.env("XDG_CURRENT_DESKTOP", "strata:Hyprland")' "$hypr" \
          || { echo "Hyprland's config does not set XDG_CURRENT_DESKTOP"; exit 1; }
        grep -qF '["disable_xdg_env_checks"] = true' "$hypr" \
          || { echo "Hyprland would warn about XDG_CURRENT_DESKTOP"; exit 1; }
      ''
    else
      ''
        grep -qx 'env=XDG_CURRENT_DESKTOP,strata:Hyprland' "$hypr" \
          || { echo "Hyprland's config does not set XDG_CURRENT_DESKTOP"; exit 1; }
        grep -qx '  disable_xdg_env_checks=true' "$hypr" \
          || { echo "Hyprland would warn about XDG_CURRENT_DESKTOP"; exit 1; }
      ''
  }
  grep -qx 'Environment=XDG_CURRENT_DESKTOP=strata:Hyprland' ${files}/.config/systemd/user/xdg-desktop-portal.service.d/strata.conf \
    || { echo "the portal frontend's unit does not get XDG_CURRENT_DESKTOP"; exit 1; }
  test ! -e ${noPortalsHm.config.home-files}/.config/systemd/user/xdg-desktop-portal.service.d/strata.conf \
    || { echo "portals.enable = false still sets the frontend's desktop"; exit 1; }
  noPortalsHypr=${noPortalsHm.config.home-files}/.config/hypr/${hyprFile}
  if grep -q 'strata:Hyprland' "$noPortalsHypr"; then
    echo "portals.enable = false still sets XDG_CURRENT_DESKTOP"; exit 1
  fi
  test ! -e ${noPortalsHm.config.home-files}/.config/xdg-desktop-portal/strata-portals.conf \
    || { echo "portals.enable = false still writes strata-portals.conf"; exit 1; }
  profile=${hm.config.home.path}
  portal=$profile/share/xdg-desktop-portal/portals/strata.portal
  grep -qx 'DBusName=org.freedesktop.impl.portal.desktop.strata' "$portal" \
    && grep -qx 'Interfaces=org.freedesktop.impl.portal.Settings;org.freedesktop.impl.portal.Inhibit;org.freedesktop.impl.portal.Screenshot;org.freedesktop.impl.portal.Access;org.freedesktop.impl.portal.GlobalShortcuts;org.freedesktop.impl.portal.Background;org.freedesktop.impl.portal.Notification;org.freedesktop.impl.portal.AppChooser;org.freedesktop.impl.portal.FileChooser' "$portal" \
    || { echo "strata.portal is missing or wrong:"; cat "$portal"; exit 1; }
  test -e $profile/share/xdg-desktop-portal/portals/gtk.portal \
    || { echo "the gtk portal is not installed"; exit 1; }
  # Secret (#298, #348): with lock.gnomeKeyring (standalone, no osConfig),
  # the route and gnome-keyring's portal file where the frontend reads, and
  # not the rest of the package (its daemon and D-Bus services stay the
  # system's). The same with only the system's gnome-keyring; with
  # neither, no route and no file.
  grep -qx 'org.freedesktop.impl.portal.Secret=gnome-keyring' "$conf" \
    || { echo "lock.gnomeKeyring does not route Secret to gnome-keyring:"; cat "$conf"; exit 1; }
  grep -qx 'Interfaces=org.freedesktop.impl.portal.Secret' $profile/share/xdg-desktop-portal/portals/gnome-keyring.portal \
    || { echo "gnome-keyring.portal is not installed"; exit 1; }
  if test -e $profile/bin/gnome-keyring-daemon; then
    echo "the whole gnome-keyring package is in the profile"; exit 1
  fi
  ${luaOnly ''
    grep -qx 'org.freedesktop.impl.portal.Secret=gnome-keyring' ${osKeyringHm.config.home-files}/.config/xdg-desktop-portal/strata-portals.conf \
      && test -e ${osKeyringHm.config.home.path}/share/xdg-desktop-portal/portals/gnome-keyring.portal \
      || { echo "the system's gnome-keyring does not route Secret to it"; exit 1; }
    if grep -q 'Secret=gnome-keyring' ${noKeyringHm.config.home-files}/.config/xdg-desktop-portal/strata-portals.conf \
      || test -e ${noKeyringHm.config.home.path}/share/xdg-desktop-portal/portals/gnome-keyring.portal; then
      echo "Secret goes to gnome-keyring with no sign of gnome-keyring"; exit 1
    fi
  ''}
  if test -e $profile/share/xdg-desktop-portal/portals/wlr.portal; then
    echo "the wlr portal is installed"; exit 1
  fi
  # Settings (#287): routed to strata, then gtk for GTK's own keys.
  grep -qx 'org.freedesktop.impl.portal.Settings=strata;gtk' "$conf" \
    || { echo "strata-portals.conf does not route Settings to strata:"; cat "$conf"; exit 1; }
  # Screenshot (#292): strata alone, PickColor with it.
  grep -qx 'org.freedesktop.impl.portal.Screenshot=strata' "$conf" \
    || { echo "strata-portals.conf does not route Screenshot to strata:"; cat "$conf"; exit 1; }
  # Access (#291): strata's card, gtk's dialog only without strata's backend.
  grep -qx 'org.freedesktop.impl.portal.Access=strata;gtk' "$conf" \
    || { echo "strata-portals.conf does not route Access to strata:"; cat "$conf"; exit 1; }
  # Background (#297): strata alone; no other installed backend has it.
  grep -qx 'org.freedesktop.impl.portal.Background=strata' "$conf" \
    || { echo "strata-portals.conf does not route Background to strata:"; cat "$conf"; exit 1; }
  # Notification (#295): v2 into the attention router; gtk only without
  # strata's backend.
  grep -qx 'org.freedesktop.impl.portal.Notification=strata;gtk' "$conf" \
    || { echo "strata-portals.conf does not route Notification to strata:"; cat "$conf"; exit 1; }
  # AppChooser (#294): Open with… in the palette.
  grep -qx 'org.freedesktop.impl.portal.AppChooser=strata;gtk' "$conf" \
    || { echo "strata-portals.conf does not route AppChooser to strata:"; cat "$conf"; exit 1; }
  # FileChooser (#299): open and save dialogs in the palette.
  grep -qx 'org.freedesktop.impl.portal.FileChooser=strata;gtk' "$conf" \
    || { echo "strata-portals.conf does not route FileChooser to strata:"; cat "$conf"; exit 1; }
  # GlobalShortcuts (#293): strata's runtime binds need the Lua config;
  # with hyprlang it stays with xdph (the default route).
  ${
    if isLua then
      ''
        grep -qx 'org.freedesktop.impl.portal.GlobalShortcuts=strata' "$conf" \
          || { echo "strata-portals.conf does not route GlobalShortcuts to strata:"; cat "$conf"; exit 1; }
      ''
    else
      ''
        ! grep -q GlobalShortcuts "$conf" \
          || { echo "GlobalShortcuts is routed to strata with hyprlang:"; cat "$conf"; exit 1; }
      ''
  }
  activation=$profile/share/dbus-1/services/org.freedesktop.impl.portal.desktop.strata.service
  grep -qx 'Name=org.freedesktop.impl.portal.desktop.strata' "$activation" \
    && grep -qx 'SystemdService=strata-core.service' "$activation" \
    || { echo "the portal's D-Bus activation file is missing or wrong:"; cat "$activation"; exit 1; }

  grep -q '"scale":1.25' ${files}/.config/strata/theme.json \
    || { echo "theme.json lacks the scale"; cat ${files}/.config/strata/theme.json; exit 1; }
  ${pkgs.lib.getExe pkgs.jq} -e '
    .fonts == { sans: "Inter", mono: "Test Mono" }
    and .colours.text2 == "#a6adc8" and .colours.text3 == "#7f849c"
    and .colours.syntaxKeyword == "#cba6f7" and .colours.syntaxComment == "#7f849c"
    and .tokens.motion.fast == 120
  ' ${files}/.config/strata/theme.json >/dev/null \
    || { echo "theme.json lacks the fonts or tokens"; cat ${files}/.config/strata/theme.json; exit 1; }

  # What the Settings portal serves (#287): dark from Mocha, light from
  # Latte, the accent role, and reduced motion when asked for.
  ${pkgs.lib.getExe pkgs.jq} -e '
    .appearance == { colorScheme: "dark", accent: "#89b4fa", contrast: "normal", reducedMotion: false }
  ' ${files}/.config/strata/theme.json >/dev/null \
    || { echo "theme.json's appearance is wrong for Mocha"; cat ${files}/.config/strata/theme.json; exit 1; }
  ${luaOnly ''
    ${pkgs.lib.getExe pkgs.jq} -e '
      .appearance == { colorScheme: "light", accent: "#1e66f5", contrast: "normal", reducedMotion: true }
    ' ${lightFiles}/.config/strata/theme.json >/dev/null \
      || { echo "theme.json's appearance is wrong for Latte"; cat ${lightFiles}/.config/strata/theme.json; exit 1; }
    # strata-core reads the theme from ~/.config, not the store: apart from
    # design mode's viewer, which carries the palette itself, a palette
    # change leaves its config alone.
    lightCore=$(grep -o -- '--config /nix/store/[^ ]*' ${lightFiles}/.config/systemd/user/strata-core.service | cut -d' ' -f2)
    test "$(${pkgs.lib.getExe pkgs.jq} -S 'del(.design)' "$lightCore")" = "$(${pkgs.lib.getExe pkgs.jq} -S 'del(.design)' "$core")" \
      || { echo "a palette change changes strata-core's config"; exit 1; }
  ''}
  # The switch asks a running strata-core to read theme.json again.
  grep -qF 'call theme.reload' ${pkgs.writeText "activation" hm.config.home.activation.strataThemeReload.data} \
    || { echo "the switch does not reload the theme"; exit 1; }
  ${if fontsInstalled then "" else ''echo "the UI fonts are not installed"; exit 1''}

  # Alacritty's colours come from the palette (Catppuccin Mocha here), and the
  # user's own settings win over, or sit next to, them.
  alacritty=${files}/.config/alacritty/alacritty.toml
  test -e "$alacritty" || { echo "no Alacritty config"; exit 1; }
  ${pkgs.lib.getExe pkgs.remarshal} -i "$alacritty" -if toml -of json | ${pkgs.lib.getExe pkgs.jq} -e '
    .colors.primary == { background: "#1e1e2e", foreground: "#cdd6f4" }
    and .colors.selection == { text: "#cdd6f4", background: "#313244" }
    and .colors.cursor == { text: "#1e1e2e", cursor: "#ff00ff" }
    and .colors.normal == {
      black: "#1e1e2e", red: "#f38ba8", green: "#a6e3a1", yellow: "#f9e2af",
      blue: "#89b4fa", magenta: "#cba6f7", cyan: "#94e2d5", white: "#cdd6f4"
    }
    and .colors.bright == {
      black: "#45475a", red: "#f38ba8", green: "#a6e3a1", yellow: "#f9e2af",
      blue: "#89b4fa", magenta: "#cba6f7", cyan: "#94e2d5", white: "#b4befe"
    }
    and .window.opacity == 0.9
    and .font.normal.family == "Test Mono"
    and .font.bold == { family: "My Bold" }
  ' >/dev/null || { echo "unexpected Alacritty config:"; cat "$alacritty"; exit 1; }

  # The shell unit runs a config whose Theme.qml carries the scale.
  shell=$(grep -o '/nix/store/[^ ]*/share/strata/shell' "$units/strata-shell.service" | head -n1)
  grep -q 'property real scale: 1.25' "$shell/Theme.qml" \
    || { echo "Theme.qml lacks the scale"; cat "$shell/Theme.qml"; exit 1; }
  # The palette's Suspend action runs the module's idle.suspendCommand.
  grep -qF 'suspendCommand: "systemctl suspend-then-hibernate"' "$shell/ShellConfig.qml" \
    || { echo "ShellConfig.qml lacks idle.suspendCommand"; cat "$shell/ShellConfig.qml"; exit 1; }
  # A command with quotes in it comes out as a string literal that holds
  # exactly that command. (A QML string literal and a JSON one agree on all
  # of these escapes, so jq reads it back.)
  qshell=$(grep -o '/nix/store/[^ ]*/share/strata/shell' ${altFiles}/.config/systemd/user/strata-shell.service | head -n1)
  sed -n 's/^ *readonly property string suspendCommand: //p' "$qshell/ShellConfig.qml" \
    | ${pkgs.lib.getExe pkgs.jq} -e --arg want ${pkgs.lib.escapeShellArg quotedSuspend} '. == $want' >/dev/null \
    || { echo "ShellConfig.qml mangles a quoted suspendCommand"; cat "$qshell/ShellConfig.qml"; exit 1; }
  # The keep-awake tile reads the idle chain from strata-idled (through
  # strata-core's awake part), not from the config.
  if grep -qE 'idle(Managed|LockAfter|ScreenOffAfter|SuspendAfter)' "$shell/ShellConfig.qml"; then
    echo "ShellConfig.qml still carries the idle chain's config"; cat "$shell/ShellConfig.qml"; exit 1
  fi
  # The overlay's tiles and sliders (#249): today's set by default, and the
  # home's own, in its order.
  grep -qF 'overlayTiles: ["network","bluetooth","keep-awake","timers","spend","power-mode","charge-limit","night-light","location","external"]' "$shell/ShellConfig.qml" \
    || { echo "ShellConfig.qml lacks the default overlay tiles"; cat "$shell/ShellConfig.qml"; exit 1; }
  grep -qF 'overlaySliders: ["volume","sounds","mic","brightness","external"]' "$shell/ShellConfig.qml" \
    || { echo "ShellConfig.qml lacks the default overlay sliders"; cat "$shell/ShellConfig.qml"; exit 1; }
  grep -qF 'overlayTiles: ["spend","external:org.syncthing.Syncthing/sync","network"]' "$qshell/ShellConfig.qml" \
    || { echo "ShellConfig.qml lacks the chosen overlay tiles"; cat "$qshell/ShellConfig.qml"; exit 1; }
  grep -qF 'overlaySliders: []' "$qshell/ShellConfig.qml" \
    || { echo "ShellConfig.qml lacks the empty overlay sliders"; cat "$qshell/ShellConfig.qml"; exit 1; }
  # The overlay's hold delay: none by default, the home's own otherwise.
  grep -qF 'overlayHoldDelay: 0' "$shell/ShellConfig.qml" \
    || { echo "ShellConfig.qml lacks the default overlay hold delay"; cat "$shell/ShellConfig.qml"; exit 1; }
  grep -qF 'overlayHoldDelay: 300' "$qshell/ShellConfig.qml" \
    || { echo "ShellConfig.qml lacks the chosen overlay hold delay"; cat "$qshell/ShellConfig.qml"; exit 1; }
  # The palette's hidden desktop actions (#514): none by default, the home's own otherwise.
  grep -qF 'paletteHideActions: []' "$shell/ShellConfig.qml" \
    || { echo "ShellConfig.qml lacks the default palette.hideActions"; cat "$shell/ShellConfig.qml"; exit 1; }
  grep -qF 'paletteHideActions: ["art.calebstew.NixOSUpdateManager","firefox"]' "$qshell/ShellConfig.qml" \
    || { echo "ShellConfig.qml lacks the chosen palette.hideActions"; cat "$qshell/ShellConfig.qml"; exit 1; }
  # overlay.key = "ALT", the same key as `modifier`, binds Alt_L (and no
  # longer Super_L) without failing.
  grep -qE '${
    if isLua then
      ''hl\.bind\("Alt_L", \(hl\.dsp\.global\("strata:overlay"\)\)''
    else
      "^bindin=, Alt_L, global, strata:overlay$"
  }' ${altFiles}/.config/hypr/${hyprFile} \
    || { echo "overlay.key = ALT does not bind Alt_L"; cat ${altFiles}/.config/hypr/${hyprFile}; exit 1; }
  ! grep -qF 'Super_L' ${altFiles}/.config/hypr/${hyprFile} \
    || { echo "overlay.key = ALT still binds Super_L"; exit 1; }
  ${luaOnly ''
    ${
      if bothAgents then
        "echo 'strata polkit and hyprpolkitagent together do not fail evaluation'; exit 1"
      else
        ""
    }
    ${
      if hyprAgentAlone then
        ""
      else
        "echo 'hyprpolkitagent with strata polkit off does not evaluate'; exit 1"
    }
    ${
      if bothBluetoothAgents then
        "echo 'strata bluetooth and blueman-applet together do not fail evaluation'; exit 1"
      else
        ""
    }
    ${
      if bluemanAlone then
        ""
      else
        "echo 'blueman-applet with strata bluetooth off does not evaluate'; exit 1"
    }
    ${if repeatedTile then "echo 'a repeated overlay tile does not fail evaluation'; exit 1" else ""}
    ${if oddTile then "echo 'a malformed external tile name does not fail evaluation'; exit 1" else ""}
    ${
      if repeatedSlider then "echo 'a repeated overlay slider does not fail evaluation'; exit 1" else ""
    }
  ''}
  test ! -e "$shell/lock" \
    || { echo "the main shell config carries the lock screen"; exit 1; }
  test ! -e "$shell/design" || { echo "the main shell config carries the design viewer"; exit 1; }

  # The lock screen: its units restart no matter how often it dies, and the
  # daemon drives the same config the lock unit runs.
  for unit in strata-lock.service strata-lockd.service; do
    grep -qx 'Restart=always' "$units/$unit" \
      || { echo "$unit does not always restart"; exit 1; }
    grep -qx 'StartLimitIntervalSec=0' "$units/$unit" \
      || { echo "$unit can hit the start rate limit"; exit 1; }
  done
  start=$(sed -n 's/^ExecStart=//p' "$units/strata-lock.service")
  lock=$(grep -o '/nix/store/[^ ]*/share/strata/lock' "$start" | head -n1)
  test -n "$lock" || { echo "strata-lock's start script runs no lock config"; cat "$start"; exit 1; }
  grep -qx 'readonly property bool systemStatus: true' <(sed 's/^ *//' "$lock/LockConfig.qml") \
    || { echo "the lock screen's footer status is off by default"; cat "$lock/LockConfig.qml"; exit 1; }
  altStart=$(sed -n 's/^ExecStart=//p' ${altFiles}/.config/systemd/user/strata-lock.service)
  altLock=$(grep -o '/nix/store/[^ ]*/share/strata/lock' "$altStart" | head -n1)
  grep -qx 'readonly property bool systemStatus: false' <(sed 's/^ *//' "$altLock/LockConfig.qml") \
    || { echo "lock.systemStatus.enable = false does not reach LockConfig.qml"; exit 1; }
  grep -qx 'readonly property string agenda: "off"' <(sed 's/^ *//' "$lock/LockConfig.qml") \
    || { echo "the lock screen's agenda is on by default"; cat "$lock/LockConfig.qml"; exit 1; }
  grep -qx 'readonly property string agenda: "titles"' <(sed 's/^ *//' "$altLock/LockConfig.qml") \
    || { echo "lock.agenda does not reach LockConfig.qml"; exit 1; }
  # The desktop fade: off by default. On, it needs Hyprland to keep drawing
  # the desktop under the lock.
  grep -qx 'readonly property bool desktopFade: false' <(sed 's/^ *//' "$lock/LockConfig.qml") \
    || { echo "the lock screen's desktop fade is on by default"; cat "$lock/LockConfig.qml"; exit 1; }
  grep -qx 'readonly property bool desktopFade: true' <(sed 's/^ *//' "$altLock/LockConfig.qml") \
    || { echo "lock.desktopFade.enable does not reach LockConfig.qml"; exit 1; }
  if grep -q 'session_lock_xray' ${files}/.config/hypr/${hyprFile}; then
    echo "session_lock_xray is set without the desktop fade"; exit 1
  fi
  grep -qE 'session_lock_xray"?\]? ?= ?true' ${altFiles}/.config/hypr/${hyprFile} \
    || { echo "lock.desktopFade.enable does not set session_lock_xray"; cat ${altFiles}/.config/hypr/${hyprFile}; exit 1; }

  # The start script goes to safe mode from the 4th start within a minute,
  # and back once those starts are a minute old. Run with its `exec` swapped
  # for an echo of what it would have started with.
  fake=$(mktemp -d)
  sed 's|^exec .*|echo "''${STRATA_LOCK_SAFE:-0}"|' "$start" >"$fake/start"
  modes=$(for i in 1 2 3 4 5; do XDG_RUNTIME_DIR=$fake bash "$fake/start" 2>/dev/null; done | tr -d '\n')
  test "$modes" = 00011 || { echo "lock start modes over 5 quick starts: $modes, not 00011"; exit 1; }
  printf '1\n2\nnot-a-time\n3\n4\n' >"$fake/strata/lock-starts"
  test "$(XDG_RUNTIME_DIR=$fake bash "$fake/start")" = 0 \
    || { echo "old lock starts still count towards safe mode"; exit 1; }

  grep -qF -- "daemon --quickshell" "$units/strata-lockd.service" \
    || { echo "strata-lockd.service does not run the daemon"; exit 1; }
  grep -qF -- "--config $lock" "$units/strata-lockd.service" \
    || { echo "strata-lockd drives a different config than strata-lock runs"; exit 1; }
  # The volume, mute and brightness keys call the lock screen's level pill
  # as well as strata-shell's (#276), side by side; with the lock off, only
  # strata-shell's.
  for kind in volume mic brightness; do
    key=$(grep -o "/nix/store/[^ \"]*-strata-key-$kind" ${files}/.config/hypr/${hyprFile} | head -n1)
    test -n "$key" || { echo "no strata-key-$kind script in the keymap"; exit 1; }
    grep -qF "ipc -p $lock call osd" "$key" \
      || { echo "strata-key-$kind does not call the lock screen's pill"; cat "$key"; exit 1; }
    grep -qF "ipc -p $shell call osd" "$key" \
      || { echo "strata-key-$kind does not call strata-shell's pill"; cat "$key"; exit 1; }
    grep -qx 'wait' "$key" || { echo "strata-key-$kind does not wait for its calls"; cat "$key"; exit 1; }
    noLockKey=$(grep -o "/nix/store/[^ \"]*-strata-key-$kind" ${noLockFiles}/.config/hypr/${hyprFile} | head -n1)
    test "$(grep -c 'call osd' "$noLockKey")" = 1 \
      || { echo "with the lock off, strata-key-$kind still calls a lock screen"; cat "$noLockKey"; exit 1; }
  done
  # The volume keys' sound (#422): on by default, and the volume and mute
  # keys ask strata-core for the sound beside the pill's calls, after
  # wpctl; the mic and brightness keys never do. Off, their script does
  # not call strata-core at all.
  for kind in volume mic brightness; do
    for from in ${files} ${noLockFiles}; do
      key=$(grep -o "/nix/store/[^ \"]*-strata-key-$kind" $from/.config/hypr/${hyprFile} | head -n1)
      want=0
      if [ "$kind" = volume ] && [ "$from" = ${files} ]; then want=1; fi
      test "$(grep -c '/bin/strata sound volume-changed >/dev/null 2>&1 &$' "$key")" = "$want" \
        || { echo "strata-key-$kind: $want calls for the volume sound expected"; cat "$key"; exit 1; }
    done
  done
  volumeKey=$(grep -o '/nix/store/[^ "]*-strata-key-volume' ${files}/.config/hypr/${hyprFile} | head -n1)
  test "$(grep -n -m1 -e '^"\$@"$' "$volumeKey" | cut -d: -f1)" -lt "$(grep -n 'sound volume-changed' "$volumeKey" | cut -d: -f1)" \
    && test "$(grep -n 'sound volume-changed' "$volumeKey" | cut -d: -f1)" -lt "$(grep -n -x 'wait' "$volumeKey" | cut -d: -f1)" \
    || { echo "the volume sound is not asked for between wpctl and the wait"; cat "$volumeKey"; exit 1; }
  test "$(grep -o "$volumeKey" ${files}/.config/hypr/${hyprFile} | wc -l)" = 3 \
    || { echo "volume up, down and mute do not all run the volume key's script"; exit 1; }
  volumeCore=$(grep -o -- '--config /nix/store/[^ ]*' ${noLockFiles}/.config/systemd/user/strata-core.service | cut -d' ' -f2)
  ${pkgs.lib.getExe pkgs.jq} -e '.notifications.sound.events.volume == {"enable": false, "name": "audio-volume-change"}' "$volumeCore" >/dev/null \
    || { echo "sound.events.volume does not reach strata-core"; exit 1; }
  grep -qF 'call osd brightness "$percent"' "$(grep -o '/nix/store/[^ "]*-strata-key-brightness' ${files}/.config/hypr/${hyprFile} | head -n1)" \
    || { echo "the brightness key does not pass its level"; exit 1; }
  grep -q 'property real scale: 1.25' "$lock/Theme.qml" \
    || { echo "the lock screen's Theme.qml lacks the scale"; exit 1; }

  ${luaOnly ''
    # ui.reducedMotion reaches the shell's and the lock screen's Theme.qml.
    lightShell=$(grep -o '/nix/store/[^ ]*/share/strata/shell' ${lightFiles}/.config/systemd/user/strata-shell.service | head -n1)
    lightLock=$(grep -o -- '--config /nix/store/[^ ]*/share/strata/lock' ${lightFiles}/.config/systemd/user/strata-lockd.service | cut -d' ' -f2)
    for theme in "$shell/Theme.qml" "$lock/Theme.qml"; do
      grep -qF 'readonly property bool reducedMotion: false' "$theme" \
        || { echo "$theme reduces motion by default"; exit 1; }
    done
    for theme in "$lightShell/Theme.qml" "$lightLock/Theme.qml"; do
      grep -qF 'readonly property bool reducedMotion: true' "$theme" \
        || { echo "ui.reducedMotion does not reach $theme"; exit 1; }
    done
  ''}

  # Both instances get the same design tokens, with this home's fonts and
  # the derived text tones.
  for theme in "$shell/Theme.qml" "$lock/Theme.qml"; do
    for want in \
      'readonly property string sans: "Inter"' \
      'readonly property string mono: "Test Mono"' \
      'readonly property color text2: "#a6adc8"' \
      'readonly property color text3: "#7f849c"' \
      'readonly property color syntaxKeyword: "#cba6f7"' \
      'readonly property color syntaxComment: "#7f849c"' \
      'readonly property font display: Qt.font({ family: sans, pixelSize: Math.round(64 * scale), weight: Font.ExtraLight' \
      'readonly property real spaceXxl: 32 * scale' \
      'readonly property real radiusPanel: 16 * scale' \
      'readonly property real glassOpacity: 0.78' \
      'readonly property int motionNormal: 220' \
      'readonly property string clockFormat: "HH:mm"' \
      'readonly property string dateFormat: "dddd, d MMMM"'; do
      grep -qF -- "$want" "$theme" || { echo "$theme lacks: $want"; cat "$theme"; exit 1; }
    done
  done
  for file in shell.qml Auth.qml LockSurface.qml Counts.qml LockConfig.qml; do
    test -e "$lock/$file" || { echo "lock config lacks $file"; exit 1; }
  done
  grep -q 'property bool fingerprint: true' "$lock/LockConfig.qml" \
    || { echo "fingerprint unlock is not switched on"; exit 1; }
  # Fingerprint and keyring together: fingerprint waits for the keyring.
  grep -q 'property bool keyring: true' "$lock/LockConfig.qml" \
    || { echo "the lock screen does not know the keyring is in use"; exit 1; }
  grep -qF -- "--keyring" "$units/strata-lockd.service" \
    || { echo "strata-lockd does not follow the keyring"; exit 1; }
  # On by default with the keyring module; off when asked.
  grep -qF -- "--keyring-lock-on-sleep" "$units/strata-lockd.service" \
    || { echo "strata-lockd does not lock the keyring before sleep"; exit 1; }
  if grep -qF -- "--keyring-lock-on-sleep" ${altFiles}/.config/systemd/user/strata-lockd.service; then
    echo "strata-lockd locks the keyring on sleep with lockOnSleep = false"; exit 1
  fi
  grep -q '^auth *requisite *pam_unix.so$' "$lock/pam.d/password" \
    || { echo "password stack lacks pam_unix"; cat "$lock/pam.d/password"; exit 1; }
  grep -q 'pam_gnome_keyring.so$' "$lock/pam.d/password" \
    || { echo "password stack lacks pam_gnome_keyring"; exit 1; }
  if grep -q nullok "$lock/pam.d/password"; then
    echo "password stack accepts empty passwords"; exit 1
  fi
  grep -q 'pam_fprintd.so max-tries=1$' "$lock/pam.d/fingerprint" \
    || { echo "fingerprint stack lacks pam_fprintd"; exit 1; }
  for module in $(grep -oh '/nix/store/[^ ]*\.so' "$lock"/pam.d/*); do
    test -e "$module" || { echo "PAM module $module does not exist"; exit 1; }
  done

  # The start-locked command is one store path, runnable and pointing at
  # the same lock config.
  test -x ${lockCommand} || { echo "lock.command is not executable"; exit 1; }
  grep -qF -- "lock --quickshell" ${lockCommand} \
    || { echo "lock.command does not run strata-lockd lock"; exit 1; }
  grep -qF -- "--config $lock" ${lockCommand} \
    || { echo "lock.command locks a different config"; exit 1; }

  # The session's start command (#445): Hyprland through its watchdog, with
  # the home's own compositor as --path, and linked where the system's
  # session entry looks for it.
  test -x ${sessionCommand} || { echo "session.command is not executable"; exit 1; }
  test -x ${sessionHyprland}/bin/start-hyprland || { echo "Hyprland has no start-hyprland"; exit 1; }
  grep -qxF -- 'exec ${sessionHyprland}/bin/start-hyprland --path ${sessionHyprland}/bin/Hyprland -- "$@"' ${sessionCommand} \
    || { echo "session.command does not run start-hyprland --path"; cat ${sessionCommand}; exit 1; }
  test "$(readlink -f ${files}/.config/strata/session)" = ${sessionCommand} \
    || { echo "~/.config/strata/session is not session.command"; exit 1; }
  ${luaOnly ''
    grep -qxF -- 'exec ${sessionHyprland}/bin/start-hyprland --path ${sessionHyprland}/bin/Hyprland -- --locked-cmd ${lockCommand} "$@"' ${lockedSessionCommand} \
      || { echo "startLocked does not pass lock.command as --locked-cmd"; cat ${lockedSessionCommand}; exit 1; }
    grep -qxF -- 'exec start-hyprland -- "$@"' ${nullPackageSessionCommand} \
      || { echo "without a Hyprland package, session.command names one"; cat ${nullPackageSessionCommand}; exit 1; }
    ${pkgs.lib.optionalString startLockedWithoutLock ''
      echo "session.startLocked evaluates with the lock off"; exit 1
    ''}
    ${pkgs.lib.optionalString (startLockedWithoutAutostart || startLockedWithoutSystemd) ''
      echo "session.startLocked evaluates with nothing to start the lock screen"; exit 1
    ''}
    ${pkgs.lib.optionalString (startLockedOldHyprland || startLockedWithoutStrata) ''
      echo "session.startLocked evaluates with a Hyprland before 0.56, or with strata off"; exit 1
    ''}
    ${pkgs.lib.optionalString (!startLockedEvaluates) ''
      echo "session.startLocked alone does not evaluate"; exit 1
    ''}
    ${pkgs.lib.optionalString (!oldHyprlandWarns || hasWatchdogWarning) ''
      echo "the start-hyprland warning: old Hyprland ${toString oldHyprlandWarns}, this one ${toString hasWatchdogWarning}"; exit 1
    ''}
  ''}

  # The palette bind toggles the instance strata-shell.service runs:
  # quickshell finds an instance by its config path, so any other path would
  # silently do nothing.
  grep -qE -- ${pkgs.lib.escapeShellArg paletteBind} "$hypr" \
    || { echo "no palette bind on ALT+Space"; exit 1; }
  grep -qF -- "ipc -p $shell call palette toggle" "$hypr" \
    || { echo "the palette bind does not target the running shell config"; exit 1; }
  grep -qE -- ${pkgs.lib.escapeShellArg clipboardBind} "$hypr" \
    || { echo "no clipboard history bind on ALT+V"; exit 1; }
  grep -qF -- "ipc -p $shell call palette clipboard" "$hypr" \
    || { echo "the clipboard history bind does not target the running shell config"; exit 1; }
  grep -qE -- ${pkgs.lib.escapeShellArg agentWindowBind} "$hypr" \
    || { echo "no agent window bind on ALT+SHIFT+A"; exit 1; }
  grep -qF -- "ipc -p $shell call agents toggle" "$hypr" \
    || { echo "the agent window bind does not target the running shell config"; exit 1; }
  grep -qE -- ${pkgs.lib.escapeShellArg inboxBind} "$hypr" \
    || { echo "no inbox bind on ALT+A"; exit 1; }
  grep -qF -- "ipc -p $shell call inbox toggle" "$hypr" \
    || { echo "the inbox bind does not target the running shell config"; exit 1; }
  grep -qE -- ${pkgs.lib.escapeShellArg sysmonBind} "$hypr" \
    || { echo "no system monitor bind on ALT+M"; exit 1; }
  grep -qF -- "ipc -p $shell call sysmon toggle" "$hypr" \
    || { echo "the system monitor bind does not target the running shell config"; exit 1; }
  grep -qE -- ${pkgs.lib.escapeShellArg centreBind} "$hypr" \
    || { echo "no notification centre bind on ALT+N"; exit 1; }
  grep -qF -- "ipc -p $shell call notifications toggle" "$hypr" \
    || { echo "the notification centre bind does not target the running shell config"; exit 1; }

  # Esc closes a strata space, and passes through to the app otherwise.
  # Lua only: hyprlang has no callback, so there it is not bound at all (a
  # plain Escape bind would swallow the key in every app).
  ${
    if isLua then
      ''
        grep -c 'hl.bind("Escape"' "$hypr" | grep -qx 1 \
          || { echo "expected exactly one Escape bind"; exit 1; }
        for want in ${
          pkgs.lib.escapeShellArgs [
            ''["special:comms"] = "comms"''
            ''["special:research"] = "research"''
            "hl.get_active_special_workspace()"
            "hl.dispatch(hl.dsp.workspace.toggle_special(spaces[ws.name]))"
            "return { pass_event = true }"
            "auto_consuming = true"
          ]
        }; do
          grep -qF -- "$want" "$hypr" || { echo "Escape bind lacks: $want"; exit 1; }
        done
      ''
    else
      ''
        if grep -qi escape "$hypr"; then
          echo "hyprlang binds Escape, which would swallow it in every app"; exit 1
        fi
        ${if hasEscapeWarning then "" else ''echo "no warning that Esc needs the Lua config"; exit 1''}
      ''
  }
  ${luaOnly ''
    ${
      if researchFollowsChromium then
        ""
      else
        ''echo "the research browser is not the build programs.chromium configures"; exit 1''
    }
  ''}
  ${
    if researchDefaultsToChromium then
      ""
    else
      ''echo "without programs.chromium the research browser is not pkgs.chromium"; exit 1''
  }

  ${luaOnly ''
    # With spaces.escape off nothing binds Escape.
    test -e ${wrappedFiles}/.config/hypr/${hyprFile}

    if grep -qi escape ${noEscapeFiles}/.config/hypr/${hyprFile}; then
      echo "spaces.escape = false still binds Escape"; exit 1
    fi
  ''}

  if grep -q disabled-bind "$hypr"; then
    echo "a bind with enable = false was rendered"; exit 1
  fi

  # The idle chain: strata-idled, configured by a JSON file, and no hypridle.
  idled="$units/strata-idled.service"
  test -e "$idled" || { echo "strata-idled.service is not installed"; exit 1; }
  grep -qE '^ExecStart=/nix/store/[^ ]*/bin/strata-idled --config /nix/store/[^ ]*-strata-idle.json$' "$idled" \
    || { echo "strata-idled.service runs something else"; cat "$idled"; exit 1; }
  grep -qx 'Type=notify' "$idled" && grep -qx 'FileDescriptorStorePreserve=restart' "$idled" \
    || { echo "strata-idled.service cannot keep its inhibitors across a restart"; cat "$idled"; exit 1; }
  idlecfg=$(grep -o '/nix/store/[^ ]*-strata-idle.json' "$idled" | head -n1)
  ${pkgs.lib.getExe pkgs.jq} -e '.lockAfter == 180 and .screenOffAfter == 300 and .suspendAfter == 600
    and .suspendCommand == "systemctl suspend-then-hibernate"
    and (.screensOff | length) > 2 and (.screensOn | length) > 2' "$idlecfg" >/dev/null \
    || { echo "strata-idled's config is not the chain asked for"; cat "$idlecfg"; exit 1; }
  # A skipped step is null.
  altidle=$(grep -o '/nix/store/[^ ]*-strata-idle.json' ${altFiles}/.config/systemd/user/strata-idled.service | head -n1)
  ${pkgs.lib.getExe pkgs.jq} -e '.lockAfter == null' "$altidle" >/dev/null \
    || { echo "a skipped lock is not null"; cat "$altidle"; exit 1; }
  if test -e "$units/hypridle.service" || test -e ${files}/.config/hypr/hypridle.conf; then
    echo "hypridle is still installed"; exit 1
  fi

  ${verifyScript}

  echo "--- $hypr"
  cat "$hypr"
  ${pkgs.lib.concatMapStrings (line: ''
    grep -qF -- ${pkgs.lib.escapeShellArg line} "$hypr" \
      || { echo ${pkgs.lib.escapeShellArg "missing from ${hyprFile}: ${line}"}; exit 1; }
  '') expected}

  touch $out
''
