# The `programs.strata` options, except the groups that only one file reads:
# spaces.nix and agents.nix declare their own next to the code that uses them.
# The other files under nix/hm/ only read what is declared here.
#
# Takes `self` so the package defaults can point at this flake's own outputs
# without the consumer applying the overlay.
{ self }:
{
  lib,
  config,
  pkgs,
  ...
}:
let
  system = pkgs.stdenv.hostPlatform.system;
  ownPackages = self.packages.${system};
  theme = import ../theme.nix { inherit lib; };

  # An external tile's name in overlay.tiles and overlay.sliders (#367):
  # `external:<app-id>/<tile-id>`, as strata-core checks them
  # (crates/strata-core/src/tiles).
  externalTile = lib.types.strMatching "external:[A-Za-z0-9_.-]{1,255}/[a-z0-9-]{1,32}";

  # programs.strata.permissions (#521): the kinds, each an attrset of app
  # id (a tile's `<app-id>/<tile-id>`) to bool. services.nix maps a kind to
  # its permission-store table, and checks the keys.
  permissionKinds = {
    tiles = {
      what = "External overlay tiles (`<app-id>/<tile-id>`)";
      example = {
        "org.syncthing.Syncthing/sync" = true;
        "org.example.Fan/speed" = false;
      };
      effect = ''
        `true` approves the tile without it being placed, so it never asks,
        and `false` denies it, even when {option}`overlay.tiles` or
        {option}`overlay.sliders` names it. Held in memory, never written to
        the permission store.
      '';
    };
    commands = {
      what = "Palette commands apps add over D-Bus (the `strata-commands` table)";
      example."org.example.Backup" = true;
      effect = ''
        `true` shows the app's palette commands without asking (no card), and
        `false` denies them. Held in memory, never written to the permission
        store.
      '';
    };
    attention = {
      what = "An app badge's urgent pulse (the `strata-attention` table, `urgent`)";
      example."org.telegram.desktop" = true;
      effect = ''
        `true` lets the app's urgent badge pulse the status line and count on
        the lock without asking (no card), and `false` denies it: the badge
        still shows its count, unpulsed. Held in memory, never written to the
        permission store.
      '';
    };
    projects = {
      what = "Reading strata's projects over D-Bus (Projects1, the `strata-projects` table, `projects`)";
      example."dev.zed.Zed" = true;
      effect = ''
        `true` gives the app the Projects1 grant without asking (no card), and
        `false` denies it. The grant covers what the card lists: reading the
        projects and the one in front, and, as later versions add them,
        bringing a project to the front on your click, placing the app's own
        windows, adding its folders to the file chooser, and (for an app
        outside a sandbox) opening a terminal in a project. Held in memory,
        never written to the permission store.
      '';
    };
    share = {
      what = "Share targets apps register over D-Bus (Share1, the `strata-share` table, `share`)";
      example."org.signal.Signal" = true;
      effect = ''
        `true` lists the app's share targets in a capture's Send to… without
        asking (no card), and `false` denies them. The app gets only what you
        pick it for. Held in memory, never written to the permission store.
      '';
    };
    camera = {
      what = "Camera access (the `devices` table, `camera`)";
      example."com.example.App" = false;
    };
    microphone = {
      what = "Microphone access (the `devices` table, `microphone`)";
      example."com.example.App" = true;
      note = ''
        No portal reads it: apps record through PipeWire or PulseAudio
        without asking. strata writes it and warns that it does nothing.
      '';
    };
    speakers = {
      what = "Speaker access (the `devices` table, `speakers`)";
      example."com.example.App" = true;
      note = ''
        No portal reads it: apps play sound without asking. strata writes it
        and warns that it does nothing.
      '';
    };
    screenshot = {
      what = "Taking screenshots (the `screenshot` table)";
      example."com.example.App" = true;
    };
    background = {
      what = "Running in the background (the `background` table)";
      example."com.example.App" = false;
      note = ''
        For Flatpaks and Snaps only: the portal lets a host app run in the
        background without reading this.
      '';
    };
    wallpaper = {
      what = "Setting the wallpaper (the `wallpaper` table)";
      example."com.example.App" = true;
      note = ''
        strata offers apps no wallpaper portal, so this does nothing, and
        warns, unless {option}`portals.routes` sends
        `org.freedesktop.impl.portal.Wallpaper` to a backend.
      '';
    };
    notifications = {
      what = "Sending notifications (the `notifications` table)";
      example."org.signal.Signal" = true;
    };
    gamemode = {
      what = "Using GameMode (the `gamemode` table)";
      example."com.example.Game" = true;
    };
    realtime = {
      what = "Realtime scheduling (the `realtime` table)";
      example."com.example.Game" = false;
    };
  };

  # One of the UI's two font faces: a fontconfig family name and the package
  # that provides it, installed with the home configuration.
  fontOption =
    {
      what,
      family,
      package,
    }:
    {
      family = lib.mkOption {
        type = lib.types.str;
        default = family;
        example = "Noto Sans";
        description = "Font family (as fontconfig names it) of strata's ${what}. The lock screen uses it too.";
      };

      package = lib.mkOption {
        type = lib.types.nullOr lib.types.package;
        default = pkgs.${package};
        defaultText = lib.literalExpression "pkgs.${package}";
        description = ''
          Package providing the family above, installed into the home
          profile. `null` installs nothing, for a font the system already
          provides.
        '';
      };
    };

  bindType = lib.types.submodule {
    options = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        example = false;
        description = "Whether to bind this key. Set to `false` to drop one of strata's bindings by name.";
      };

      key = lib.mkOption {
        type = lib.types.str;
        example = "C";
        description = "Key name, as Hyprland spells it (`C`, `Space`, `Return`, `XF86AudioMute`, ...). On macOS, as AeroSpace does (`c`, `tab`, `leftSquareBracket`, ...); capitals are taken as lower case for a single letter.";
      };

      mods = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        default = [ config.programs.strata.modifier ];
        defaultText = lib.literalExpression "[ config.programs.strata.modifier ]";
        example = [
          "ALT"
          "SHIFT"
        ];
        description = "Modifiers, as Hyprland spells them (`SUPER`, `ALT`, `CTRL`, `SHIFT`). Empty for none. On macOS, `SUPER` is Command.";
      };

      flags = lib.mkOption {
        type = lib.types.listOf (
          lib.types.enum [
            "release"
            "ignoreMods"
            "nonConsuming"
            "autoConsuming"
            "locked"
            "repeating"
          ]
        );
        default = [ ];
        example = [ "release" ];
        description = ''
          How the binding fires. `release` triggers on key-up instead of
          key-down; `ignoreMods` matches whatever modifiers are held;
          `nonConsuming` lets the key event reach the focused window too;
          `autoConsuming` consumes the key unless the Lua callback fails, in
          which case it reaches the focused window (Lua only, Hyprland 0.57
          and later); `locked` also fires while the screen is locked;
          `repeating` repeats while the key is held. Otherwise these become
          bind options in the Lua config, and the `r`, `i`, `n`, `l` and `e`
          flags on `bind` in hyprlang.
        '';
      };

      lua = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        example = ''hl.dsp.exec_cmd("strata project open")'';
        description = "The dispatcher as a Lua expression, for `configType = \"lua\"`.";
      };

      hyprlang = lib.mkOption {
        type = lib.types.nullOr (lib.types.either lib.types.str (lib.types.listOf lib.types.str));
        default = null;
        example = "exec, strata project open";
        description = ''
          The dispatcher and its argument as hyprlang writes them, for the
          hyprlang format. A list binds several dispatchers to the one key
          (one `bind` line each, which Hyprland runs together), since
          hyprlang has no way to chain them.
        '';
      };

      aerospace = lib.mkOption {
        type = lib.types.nullOr (lib.types.either lib.types.str (lib.types.listOf lib.types.str));
        default = null;
        example = "exec-and-forget strata project open ~/notes";
        description = "On macOS, the AeroSpace command to run, or several in order.";
      };

      app = lib.mkOption {
        type = lib.types.nullOr (
          lib.types.enum [
            "palette"
            "clipboard"
            "agents"
            "inbox"
            "conversations"
            "overlay"
          ]
        );
        default = null;
        description = "On macOS, what the key shows or hides in Strata.app, which then holds the key instead of AeroSpace. `overlay` shows only while the key is held.";
      };
    };
  };
in
{
  options.programs.strata = {
    enable = lib.mkEnableOption "the strata desktop (daemon, CLI and Quickshell UI)";

    package = lib.mkOption {
      type = lib.types.package;
      default = ownPackages.strata;
      defaultText = lib.literalExpression "strata.packages.\${system}.strata";
      description = "Package providing `strata-core` (the daemon) and `strata` (the CLI).";
    };

    shellPackage = lib.mkOption {
      type = lib.types.package;
      default = ownPackages.strata-shell;
      defaultText = lib.literalExpression "strata.packages.\${system}.strata-shell";
      description = ''
        The Quickshell configuration. It must accept `themePalette`, `uiScale`
        and `uiFonts`
        through `.override`, which is how {option}`colors`, {option}`fonts` and
        {option}`ui.scale` reach it.
      '';
    };

    quickshellPackage = lib.mkOption {
      type = lib.types.package;
      default = pkgs.quickshell;
      defaultText = lib.literalExpression "pkgs.quickshell";
      description = "Quickshell build that runs the UI.";
    };

    sidecarPackage = lib.mkOption {
      type = lib.types.package;
      default = ownPackages.strata-sidecar;
      defaultText = lib.literalExpression "strata.packages.\${system}.strata-sidecar";
      description = ''
        The agent host (`strata-sidecar`), which runs the agents strata starts
        itself through the Agent SDK. See {option}`agents.host.enable`.
      '';
    };

    appPackage = lib.mkOption {
      type = lib.types.package;
      default = ownPackages.strata-app;
      defaultText = lib.literalExpression "strata.packages.\${system}.strata-app";
      description = ''
        Strata.app, which draws strata's surfaces on macOS. See
        {option}`macos.app.enable`.
      '';
    };

    # The colours' old name (#520): they are {option}`colors` now. The slots
    # stay, hidden, so that a config still setting them fails with a pointer
    # (services.nix). `palette` also holds the command palette's own
    # options (`hideActions`).
    palette =
      lib.genAttrs theme.slots (
        _:
        lib.mkOption {
          type = lib.types.nullOr lib.types.str;
          default = null;
          visible = false;
        }
      )
      // {
        # The command palette (#514).
        hideActions = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          example = [ "firefox" ];
          description = ''
            Desktop ids (the desktop file's name without `.desktop`) whose
            desktop actions ("New Window", "Check for updates") the palette
            does not list. The app's own row stays. The palette lists every
            entry's actions by default, a hidden (`NoDisplay=true`) entry's
            too.
          '';
        };
      };

    layout = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = (config.wayland.windowManager.hyprland.configType or "hyprlang") == "lua";
        defaultText = lib.literalMD "`true` with Hyprland's Lua config";
        example = false;
        description = ''
          strata's layout (#442): a project's windows placed by kind, the
          agent window on the left and its designs, terminals and other
          windows in a column beside it. A Lua layout (`nix/hm/layout.lua`),
          so it needs Hyprland's Lua config.

          Off, strata leaves `general.layout` to the Hyprland config, and
          the window keys are the ones any layout takes: focus and move by
          direction.
        '';
      };

      ratio = lib.mkOption {
        type = lib.types.numbers.between 0.2 0.8;
        default = 0.6;
        example = 0.55;
        description = ''
          The agent window's share of the width once anything is beside it.
          `Mod+-` and `Mod+=` change it for one project until Hyprland
          restarts.
        '';
      };

      sideVisible = lib.mkOption {
        type = lib.types.ints.unsigned;
        default = 0;
        example = 1;
        description = ''
          How many windows the side column shows at once. `0` stacks them
          all. On a small screen, `1` shows one at full height: the newest,
          unless the one shown has focus. The rest wait off-screen, `Mod+J`
          and `Mod+K` bring them in, in the column's order, and a badge in
          the top right corner says how many there are.
        '';
      };
    };

    terminal = {
      package = lib.mkOption {
        type = lib.types.package;
        default = pkgs.alacritty;
        defaultText = lib.literalExpression "pkgs.alacritty";
        description = ''
          The terminal strata-core starts for projects and restores when a
          project opens. It is run as `<exe> --working-directory <dir>
          [-e <command>]`, which is Alacritty's interface.
        '';
      };

      appId = lib.mkOption {
        type = lib.types.str;
        default =
          let
            known = {
              alacritty = "Alacritty";
              foot = "foot";
              ghostty = "com.mitchellh.ghostty";
              kitty = "kitty";
              wezterm = "org.wezfurlong.wezterm";
            };
            pname = lib.getName config.programs.strata.terminal.package;
          in
          known.${pname} or pname;
        defaultText = lib.literalMD ''
          the desktop id of a known {option}`package` (`Alacritty`, `foot`,
          `com.mitchellh.ghostty`, `kitty`, `org.wezfurlong.wezterm`), else
          the package name
        '';
        example = "com.mitchellh.ghostty";
        description = ''
          The terminal's desktop file id, without `.desktop`. Every terminal
          strata starts runs in a scope named after it
          (`app-<id>-<random>.scope`, systemd's convention for
          desktop apps), so portals and anything else that reads the app id
          off the cgroup see the terminal's own.
        '';
      };

      restoreCommands = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        default = [
          "nvim"
          "vim"
          "hx"
          "less"
          "man"
          "htop"
          "btop"
          "top"
        ];
        example = [
          "nvim"
          "lazygit"
        ];
        description = ''
          Programs (by executable name) that are started again when a
          project's terminal is restored. A terminal running anything else
          comes back as a shell in its last working directory, and command
          lines of other programs are never saved.

          Arguments are never replayed as typed, since options can run
          commands (`nvim -c '!…'`, `less '+!…'`, `man -P …`). Options are
          dropped; editors (`nvim`, `vim`, `vi`, `hx`) and `less` keep the
          files (editors: and directories) they had open, as absolute paths,
          if they still exist; `man` keeps plain page names and sections. Any
          other program listed here restarts with no arguments, in the
          project directory: a program that does something on its own
          (`make` or `just` would run their default recipe) is started
          again and does it again. Only list programs that are safe to start
          unattended.
        '';
      };
    };

    projects.firstOpen = lib.mkOption {
      type = lib.types.listOf (
        lib.types.either
          (lib.types.enum [
            "agents"
            "terminal"
          ])
          (
            lib.types.submodule {
              options = {
                app = lib.mkOption {
                  type = lib.types.nullOr lib.types.str;
                  default = null;
                  example = "org.mozilla.firefox";
                  description = "An installed app's desktop id (without `.desktop`), started in the project's root.";
                };
                command = lib.mkOption {
                  type = lib.types.nullOr (lib.types.nonEmptyListOf lib.types.str);
                  default = null;
                  example = [
                    "firefox"
                    "--new-window"
                  ];
                  description = "A program and its arguments, started in the project's root.";
                };
              };
            }
          )
      );
      default = [ "agents" ];
      example = lib.literalExpression ''
        [ "terminal" { app = "obsidian"; } { command = [ "firefox" "--new-window" ]; } ]
      '';
      description = ''
        What a project opens with when it opens with nothing in it: no saved
        terminals, no windows on its workspace or hidden with it. `"agents"`
        is its agent window, `"terminal"` a terminal at its root (what every
        project opened with before), `{ app = "<desktop id>"; }` an installed
        app (its desktop entry, in the terminal if it says so), and
        `{ command = [ ... ]; }` a program, each started in the project's
        root, in its own scope; a command is not in a terminal (wrap it in
        your terminal yourself for one that is). Set exactly one of `app` and
        `command` in an entry. In order; an empty list opens nothing. A
        project's own setting (the palette's "opens with…", or
        `strata project first-open`) wins; it picks from agents, terminal and
        installed apps, so a command is set here.
      '';
    };

    ui.scale = lib.mkOption {
      type = lib.types.numbers.positive;
      default = 1.0;
      example = 1.25;
      description = ''
        Scale for strata's own UI (overlay, palette, toasts), on top of the
        monitor's scale. strata sets no monitor settings: a monitor's scale,
        mode and position stay in `wayland.windowManager.hyprland.settings`
        (docs/configuration.md, "Monitors and input").
      '';
    };

    ui.reducedMotion = lib.mkOption {
      type = lib.types.bool;
      default = false;
      example = true;
      description = ''
        Reduce motion, in strata and in apps. strata's surfaces stop moving
        (no slides, scaling or growth; the agent pulse and the spinner stand
        still) but still fade, and the Settings portal tells apps
        (`reduced-motion` in `org.freedesktop.appearance`), so libadwaita
        and browsers that follow it do the same.
      '';
    };

    # The system tray (#343).
    tray.hidden = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "nm-applet" ];
      description = ''
        Tray items the overlay's "In the background" box leaves out, by the
        app id strata found for them (`com.discordapp.Discord`) or the
        item's own id (`nm-applet`), as `strata tray list` shows them, case
        insensitive. Say, an applet a tile already covers. The palette still
        lists them.
      '';
    };

    # Where you are (#406): night light's sunset and sunrise
    # (nightlight.nix) and the desktop's weather card. Replaces
    # nightLight.location, which now fails evaluation. "geoclue" asks
    # GeoClue instead (#431, crates/strata-core/src/location).
    location = lib.mkOption {
      type = lib.types.nullOr (
        lib.types.either (lib.types.enum [ "geoclue" ]) (
          lib.types.submodule {
            options = {
              latitude = lib.mkOption {
                type = lib.types.numbers.between (-90) 90;
                example = 51.5;
                description = "Degrees north (south is negative).";
              };
              longitude = lib.mkOption {
                type = lib.types.numbers.between (-180) 180;
                example = -0.1;
                description = "Degrees east (west is negative).";
              };
            };
          }
        )
      );
      default = null;
      example = {
        latitude = 51.5;
        longitude = -0.1;
      };
      description = ''
        Where you are, for night light's sunset and sunrise and, with
        {option}`weather.enable`, the desktop's `weather` widget. Nothing
        is sent anywhere for night light. `null`: no weather, and night
        light reckons the sun for the main city of the system's time zone.

        `"geoclue"`: ask GeoClue, at city accuracy, once an hour. That
        needs GeoClue on the system with strata as its agent (the NixOS
        module's `programs.strata.geolocation`), and the location switch
        on; what GeoClue sends to find you depends on its source. Until it
        answers, night light uses the time zone's city and the weather the
        last place it had.
      '';
    };

    weather.enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        The desktop's `weather` widget: the forecast for {option}`location`
        from Open-Meteo, fetched while the widget shows, with the
        coordinates rounded to 0.1° (about 11 km). Needs
        {option}`location`. docs/configuration.md says exactly what is sent.
      '';
    };

    weather.units = lib.mkOption {
      type = lib.types.enum [
        "metric"
        "imperial"
      ];
      default = "metric";
      description = "The weather widget's temperatures: °C (`metric`) or °F (`imperial`).";
    };

    # The desktop widgets (#403): shell/desktop/desktop.js knows the same
    # names.
    desktop.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Widgets on an empty desktop: while the workspace a monitor shows has
        no windows (Home or a project), {option}`desktop.widgets` sit on the
        wallpaper, under every window. strata draws a background only with
        {option}`wallpaper.image` set.
      '';
    };

    desktop.widgets = lib.mkOption {
      type = lib.types.listOf (
        lib.types.enum [
          "clock"
          "weather"
          "agenda"
          "agents"
          "issues"
          "projects"
          "system"
          "media"
        ]
      );
      default = [
        "clock"
        "weather"
        "agenda"
        "agents"
        "issues"
        "projects"
        "system"
        "media"
      ];
      example = [
        "clock"
        "agenda"
        "agents"
      ];
      description = ''
        The empty desktop's widgets, in order, filling a column at each edge
        of the screen. `clock` is the time and date; `weather` the
        forecast for {option}`location` (left out unless
        {option}`weather.enable` is on and a location is set); `agenda` the overlay's
        agenda (left out with no calendar); `agents` the agents, waiting
        ones first (on a project's workspace, that project's); `issues` the
        project's open pull requests, with their checks, and open issues,
        read from GitHub (cached) while it shows, each opening in the
        browser (a project's workspace with a GitHub `origin` only);
        `projects` every project, to open with a click, with its open issue
        and pull request counts (Home only); `system` the CPU
        and memory, sampled while it shows; `media` now playing, while a
        player plays or is paused. Widgets that do not fit drop out from the
        end of the list. Each name once.
      '';
    };

    # The overlay's catalogues (#249): shell/overlay/SystemTiles.qml knows
    # the same names. `external:<app-id>/<tile-id>` and `external` are the
    # tiles apps ask for over D-Bus (#367, docs/external-tiles.md).
    overlay.tiles = lib.mkOption {
      type = lib.types.listOf (
        lib.types.either (lib.types.enum [
          "network"
          "bluetooth"
          "keep-awake"
          "timers"
          "spend"
          "power-mode"
          "charge-limit"
          "vpn"
          "night-light"
          "location"
          "keyboard"
          "external"
        ]) externalTile
      );
      default = [
        "network"
        "bluetooth"
        "keep-awake"
        "timers"
        "spend"
        "power-mode"
        "charge-limit"
        "night-light"
        "location"
        "external"
      ];
      example = [
        "network"
        "keep-awake"
        "power-mode"
        "spend"
      ];
      description = ''
        The overlay's toggle tiles, in order, filling rows of four (a last
        row never holds one tile alone). A tile whose device is missing (no
        Bluetooth adapter, no power-profiles-daemon, a battery without a
        charge limit, no saved VPN) drops out and the next one in the list
        takes its place. `vpn` (saved NetworkManager VPN and WireGuard
        connections) is not in the default; add it to show it. Nor is
        `keyboard` (the keyboard layout, its round button the next one),
        which shows only with more than one layout in `kb_layout`. `timers`
        shows only while a timer or alarm from the palette runs. Night
        light's tile is left out while
        {option}`programs.strata.nightLight.enable` is off. At most 8 are shown; further names are fallbacks for a
        machine that lacks some devices. An empty list leaves only the
        sliders. Each name once.

        Apps can ask for tiles of their own over D-Bus
        (`art.calebstew.Strata.Tiles`). `external:<app-id>/<tile-id>`
        (`external:org.syncthing.Syncthing/sync`) puts that tile here and
        approves it, so it never asks (`permissions.tiles."<key>" = false`
        denies it all the same). `external` stands for every other
        approved external tile, in name order; without it, only the ones
        named show. A named tile whose app is not running drops out like a
        missing device. A slider tile goes in {option}`overlay.sliders`
        instead.
      '';
    };

    overlay.sliders = lib.mkOption {
      type = lib.types.listOf (
        lib.types.either (lib.types.enum [
          "volume"
          "sounds"
          "mic"
          "brightness"
          "external"
        ]) externalTile
      );
      default = [
        "volume"
        "sounds"
        "mic"
        "brightness"
        "external"
      ];
      example = [
        "brightness"
        "volume"
      ];
      description = ''
        The overlay's sliders, in order, in one row of at most 4. `sounds`
        is strata's own sound level and mute (under the volume; see
        {option}`notifications.sound.volume`), and drops out with
        {option}`notifications.sound.enable` off. Mic drops out with no
        input device, and brightness with no backlight. An
        empty list leaves out the row. Each name once. External slider
        tiles are named as in {option}`overlay.tiles`
        (`external:<app-id>/<tile-id>`, which also approves it unless
        `permissions.tiles."<key>"` is `false`, and `external` for any
        other approved one).
      '';
    };

    # The overlay's own hold key, apart from `modifier` so the shortcut
    # prefix and the glance can be different keys.
    overlay.key = lib.mkOption {
      type = lib.types.enum [
        "SUPER"
        "ALT"
        "CTRL"
        "SHIFT"
      ];
      default = "SUPER";
      example = "ALT";
      description = ''
        The key held to show the overlay: the left one of that modifier
        (`Super_L`, `Alt_L`, `Control_L`, `Shift_L`), bound as
        {option}`programs.strata.binds.overlay`. It is separate from
        {option}`programs.strata.modifier`: by default strata's shortcuts
        are on Alt and the overlay is on Super.

        The key still reaches applications and other binds while held.
        With {option}`overlay.holdDelay` at 0, every chord on this key
        (a compositor bind, a launcher) shows the shade for as long as the
        key is down. When this is the same key as
        {option}`programs.strata.modifier`, that is every strata shortcut:
        set {option}`overlay.holdDelay` to about 300 then, as before this
        option existed.

        Not on macOS, which tells an app of a modifier alone only with the
        Input Monitoring permission. There the key is
        `programs.strata.binds.overlay.key` and `.mods`.
      '';
    };

    overlay.holdDelay = lib.mkOption {
      type = lib.types.ints.unsigned;
      default = 0;
      example = 300;
      description = ''
        Milliseconds {option}`overlay.key` (on macOS, `binds.overlay`) has
        to be held before the shade shows. 0 shows it on the key-down. A
        delay keeps a quick chord on the key from showing the shade; 300 is
        long enough for most.
        `overlay.key = "ALT"` with `overlay.holdDelay = 300` is the
        behaviour before these options.
      '';
    };

    colors = lib.mkOption {
      type = lib.types.attrsOf (lib.types.strMatching "[0-9a-fA-F]{6}");
      default = theme.defaultPalette;
      defaultText = lib.literalMD "Catppuccin Mocha";
      example = lib.literalExpression "config.colorScheme.palette";
      description = ''
        base16 palette (`base00` to `base0F`, six hex digits, no `#`) that
        every strata colour is derived from. A nix-colors
        `config.colorScheme.palette` can be passed as-is. Before #520 this
        was {option}`palette`.
      '';
    };

    permissions = lib.mapAttrs (
      kind: o:
      lib.mkOption {
        type = lib.types.attrsOf lib.types.bool;
        default = { };
        inherit (o) example;
        description = ''
          ${o.what}, set explicitly (#521). The key is an app id (A-Z, a-z,
          0-9, `_`, `.` and `-`, at most 255 characters), or
          `<app-id>/<tile-id>` for a tile; the empty id is refused.

          ${
            o.effect or ''
              `true` allows and `false` denies. strata-core writes it to the
              permission store when it starts, writes it back if it is changed
              there, and deletes it when it is dropped here (unless it was
              changed since). The palette's Permissions mode lists it as set in
              Nix. The key is the id the portal finds for the app, and a host
              app can go around a `false`: see "Permissions" in strata's docs
              (docs/permissions.md).
            ''
          }${lib.optionalString (o ? note) "\n${o.note}"}'';
      }
    ) permissionKinds;

    fonts = {
      sans = fontOption {
        what = "sans-serif face, for nearly all of strata's UI text";
        family = theme.defaultFonts.sans;
        package = "inter";
      };
      mono = fontOption {
        what = "monospace face, for hints, section headings and anything code-like";
        family = theme.defaultFonts.mono;
        package = "jetbrains-mono";
      };
    };

    hyprland.enable = lib.mkOption {
      type = lib.types.bool;
      default = config.wayland.windowManager.hyprland.enable;
      defaultText = lib.literalExpression "config.wayland.windowManager.hyprland.enable";
      description = ''
        Write strata's compositor settings (gaps, borders, layout, border
        colours) into home-manager's Hyprland config. Works with both
        `configType = "lua"` and the hyprlang format. Monitor and input
        settings are not strata's: set them in
        `wayland.windowManager.hyprland.settings` (docs/configuration.md,
        "Monitors and input").
      '';
    };

    systemd.autostart = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Start `strata.target` with the graphical session. Turn this off to
        install strata beside another shell and start it by hand with
        `systemctl --user start strata.target`.
      '';
    };

    systemd.xdgAutostart = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Start `xdg-desktop-autostart.target` with `strata.target`, as GNOME
        and KDE do with their sessions, so XDG autostart entries
        (`~/.config/autostart`, `/etc/xdg/autostart`) run at login. That
        is every entry on the machine, not only the ones xdg-desktop-portal
        writes when a sandboxed app asks to start at login, so it is off:
        strata's own services are systemd user units from nix, and with
        this off an app's request to start at login has no effect.
      '';
    };

    modifier = lib.mkOption {
      type = lib.types.enum [
        "SUPER"
        "ALT"
        "CTRL"
        "SHIFT"
      ];
      default = "ALT";
      example = "SUPER";
      description = ''
        Modifier strata's own key bindings use unless a binding says
        otherwise. Alt, so that Super is free for the overlay
        ({option}`programs.strata.overlay.key`).
      '';
    };

    lock = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = ''
          Run strata's lock screen: its own Quickshell instance
          (`strata-lock.service`) plus `strata-lockd.service`, which locks it
          on logind's `Lock` signal (`loginctl lock-session`, the idle chain) and
          before suspend. Also sets Hyprland's
          `misc:allow_session_lock_restore`, so a crashed lock screen can take
          the lock back. Turn this off if another locker answers logind.

          With `allow_session_lock_restore` on, any unsandboxed Wayland
          client in the session can replace a confirmed lock and release it.
          That does not move the real boundary: a process running as you
          could already unlock (for example through `hyprctl eval`), while
          sandboxed (security-context) clients cannot bind the session-lock
          protocol at all. Override the Hyprland setting if you prefer the
          narrower behaviour and accept that a crashed lock screen then
          leaves Hyprland's fallback screen until you switch to a TTY.

          If the lock screen is down when the machine suspends, logind waits
          at most `InhibitDelayMaxSec` for it and then suspends unlocked; the
          screen locks once the lock screen is back.
        '';
      };

      package = lib.mkOption {
        type = lib.types.package;
        default = ownPackages.strata-lock;
        defaultText = lib.literalExpression "strata.packages.\${system}.strata-lock";
        description = ''
          The lock screen's Quickshell configuration. It must accept
          `themePalette`, `uiScale`, `uiFonts`, `fingerprintPamModule`,
          `keyringPamModule`, `systemStatus`, `desktopFade` and `lockAgenda` through
          `.override`.
        '';
      };

      systemStatus.enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = ''
          Show the battery level and network in the lock screen's footer.
          They come from Quickshell's UPower and NetworkManager clients,
          native code inside the lock screen's process. Turn this off to keep
          that code out of the lock entirely.

          Either way, a lock screen that restarts more than 3 times within a
          minute starts without the footer and the gradient background, so a
          crash in either cannot keep the session locked with nothing to
          unlock it. They come back the next time it starts after a quiet
          minute.
        '';
      };

      agenda = {
        enable = lib.mkEnableOption ''
          the agenda on the lock screen (#377): the next three events still
          to come today, then tomorrow's, at the top right across from the
          clock. Anyone at the locked machine can read it, so it is off by
          default; {option}`programs.strata.lock.agenda.show` says how much
          it shows. strata-core sends the lock screen only that much.

          The calendar addresses are in the login keyring, which may be
          locked while the screen is (see
          {option}`programs.strata.lock.gnomeKeyring.lockOnSleep`): then
          nothing is downloaded, and the lock shows the events strata-core
          read last'';

        show = lib.mkOption {
          type = lib.types.enum [
            "busy"
            "titles"
          ];
          default = "busy";
          description = ''
            How much of each event the lock screen shows. `busy`: its times
            and its calendar's name and colour (`18:00–20:00 · busy · Family`),
            never its title; all-day events are left out. `titles`: its time,
            colour and title, with at most one all-day event, listed first. Locations never show.
          '';
        };
      };

      desktopFade.enable = lib.mkEnableOption ''
        the desktop fade: the live desktop dissolves into the lock screen
        when it locks, and back out when it unlocks, instead of the lock
        screen fading in over a flat background and the desktop returning in
        one frame.

        Sets Hyprland's `misc:session_lock_xray`, which keeps Hyprland
        drawing the workspaces under the lock screen for the whole session.
        Risk: wherever there is no opaque lock surface, the live desktop
        shows. That includes a lock screen that has crashed (until it
        restarts, about a second, Hyprland's crash screen may be drawn over
        the desktop), the moment before a lock taken back after a crash
        draws its first frame, and a screen connected while locked until
        its surface appears. Also costs some GPU while locked (a video left
        playing keeps rendering). The lock surface itself is opaque except
        during a fade, and always for a lock taken back after a crash, a
        lock before suspend and in safe mode'';

      fingerprint = {
        enable = lib.mkEnableOption ''
          fingerprint unlock through PAM and fprintd. The host must run
          fprintd (`services.fprintd.enable` in NixOS) and have a finger
          enrolled; without either, the lock screen falls back to the
          password alone'';

        package = lib.mkOption {
          type = lib.types.package;
          default = pkgs.fprintd;
          defaultText = lib.literalExpression "pkgs.fprintd";
          description = "Package providing `lib/security/pam_fprintd.so`.";
        };
      };

      gnomeKeyring = {
        enable = lib.mkEnableOption ''
          unlocking the GNOME login keyring with the password typed at the
          lock screen (`pam_gnome_keyring`). Useful with autologin, where the
          lock screen is the only place a password is typed. A fingerprint
          cannot unlock the keyring, so with fingerprint unlock on as well,
          the lock screen accepts only the password while the keyring is
          locked (after login, or after anything else locked it) and says so'';

        lockOnSleep = lib.mkOption {
          type = lib.types.bool;
          default = true;
          description = ''
            Lock the login keyring before every sleep (suspend, hibernate,
            suspend-then-hibernate), so a closed lid never carries readable
            secrets. The first unlock after a resume then needs the password,
            not a fingerprint, and that password unlocks the keyring again.
            Screen locks and idle leave the keyring unlocked. Only applies
            with {option}`programs.strata.lock.gnomeKeyring.enable`, the one
            case where the lock screen's password can unlock it again.

            Until then, apps that read the keyring on every call (`gh`, which
            keeps its token there) fail. Apps that read it once at startup,
            such as Chromium, keep working.
          '';
        };

        package = lib.mkOption {
          type = lib.types.package;
          default = pkgs.gnome-keyring;
          defaultText = lib.literalExpression "pkgs.gnome-keyring";
          description = "Package providing `lib/security/pam_gnome_keyring.so`.";
        };
      };

      command = lib.mkOption {
        type = lib.types.str;
        readOnly = true;
        description = ''
          A command that locks the session now, waiting up to 60 seconds for
          the lock screen to come up. Meant for Hyprland's start-locked
          handover (`start-hyprland -- --locked-cmd <command>`), where the
          compositor is force-locked before strata's services start. A single
          store path, so it can be spliced into a command line unquoted.
          Set by the module; read it, do not set it.
          {option}`programs.strata.session.startLocked` does this handover
          for you.
        '';
      };
    };

    session = {
      startLocked = lib.mkOption {
        type = lib.types.bool;
        default = false;
        example = true;
        description = ''
          Start the session locked: {option}`programs.strata.session.command`
          passes {option}`programs.strata.lock.command` as Hyprland's
          `--locked-cmd`, so the compositor is locked before anything is
          drawn and strata's lock screen takes the lock over. Meant for an
          autologin, where nothing has asked for the password yet. Behind a
          display manager it asks for the password a second time. Needs
          {option}`programs.strata.lock.enable`, and what starts the lock
          screen at login: {option}`programs.strata.systemd.autostart` and
          home-manager's Hyprland systemd integration; and Hyprland 0.56 or
          later.
        '';
      };

      command = lib.mkOption {
        type = lib.types.str;
        readOnly = true;
        description = ''
          A command that starts the session: Hyprland through its watchdog
          (`start-hyprland`, Hyprland 0.53 or later), which restarts a
          crashed compositor in safe mode, with `--path` naming the
          compositor home-manager installs (`wayland.windowManager.hyprland`), the one
          this configuration was written for. With that package `null`, it
          runs the `start-hyprland` on `PATH`. A single store path;
          arguments given to it go to Hyprland. With strata and its Hyprland
          settings on, it is also linked at `~/.config/strata/session`,
          where the `strata` session entry of strata's NixOS module
          (`programs.strata.session.enable`) finds it. Set by the module;
          read it, do not set it.
        '';
      };
    };

    battery = {
      low = lib.mkOption {
        type = lib.types.ints.between 0 100;
        default = 20;
        description = ''
          Battery percentage at which strata-core sends one notification
          while on battery. Never while charging, and at most once per
          discharge. 0 turns it off. The status line's battery segment
          keeps its own colours (warn below 20%, error below 10%).
        '';
      };

      critical = lib.mkOption {
        type = lib.types.ints.between 0 100;
        default = 10;
        description = ''
          Battery percentage at which strata-core sends a critical
          notification, which stays until dismissed (it replaces the low
          one). Never while charging, at most once per discharge, and
          withdrawn when the battery charges again. 0 turns it off.
        '';
      };

      criticalAction = lib.mkOption {
        type = lib.types.enum [
          "none"
          "suspend"
          "hibernate"
        ];
        default = "none";
        description = ''
          What strata-core does a minute after the critical notification if
          the machine is still on battery, at or below `critical`: nothing,
          suspend or hibernate (through logind). Plugging in meanwhile calls
          it off; it never runs while charging. Hibernate needs swap and a
          resume device set up on the host.
        '';
      };

      powerSaver = lib.mkOption {
        type = lib.types.ints.between 0 100;
        default = 20;
        description = ''
          Battery percentage at which strata-core switches the power profile
          to Power saver while on battery, and back to the profile before it
          on plugging in or once the charge is 5 points above this again. A
          profile picked by hand in between is kept. Needs
          power-profiles-daemon. 0 turns it off.
        '';
      };
    };

    screenshots.dir = lib.mkOption {
      type = lib.types.str;
      default = "${config.home.homeDirectory}/Pictures/Screenshots";
      defaultText = lib.literalExpression ''"''${config.home.homeDirectory}/Pictures/Screenshots"'';
      example = "~/Screenshots";
      description = ''
        Where a screenshot toast's Save puts the file. Made if missing; a
        leading `~/` is the home directory. Save never overwrites a file
        there: a taken name gets a number. Until saved, a screenshot is a
        temporary file under `$XDG_RUNTIME_DIR`, gone at logout.
      '';
    };

    # Screen recordings (crates/strata-core/src/recording.rs): the
    # palette's "Record the screen…", offered by the screenshot toast once
    # stopped.
    recordings = {
      dir = lib.mkOption {
        type = lib.types.str;
        default = "${config.home.homeDirectory}/Videos/Recordings";
        defaultText = lib.literalExpression ''"''${config.home.homeDirectory}/Videos/Recordings"'';
        example = "~/Videos";
        description = ''
          Where a recording's toast Save puts the file. Made if missing; a
          leading `~/` is the home directory. Save never overwrites a file
          there: a taken name gets a number. Until saved, a recording is a
          temporary file under `$XDG_RUNTIME_DIR`, gone at logout.
        '';
      };

      audio = lib.mkOption {
        type = lib.types.enum [
          "none"
          "mic"
          "system"
          "both"
        ];
        default = "none";
        example = "mic";
        description = ''
          The sound a recording offers first: none, the microphone (the
          default input), the system's sound (the default output), or both
          mixed into one track. "Record the screen…" asks each time, on this
          one; `strata record` uses it unless given `--audio`. A muted mic
          records silence.
        '';
      };

      maxMinutes = lib.mkOption {
        type = lib.types.ints.positive;
        default = 30;
        description = ''
          The longest a recording runs: it is stopped then, and offered, as
          when the user stops it. It is stopped sooner if the temporary
          directory (a tmpfs, often a tenth of the memory) has less than
          256 MiB left.
        '';
      };

      showKeys = lib.mkOption {
        type = lib.types.bool;
        default = true;
        example = false;
        description = ''
          Whether a recording's pick starts with its Keys chip on: while the
          recording runs, each of strata's binds pressed (one with Super,
          Alt or Ctrl, never plain typing) shows for a moment in a corner
          of what is recorded. Tab in the pick flips it for that recording.
          Never for a window, whose capture has no room for it, and never
          on the lock screen. Lua config only.
        '';
      };
    };

    # Media (crates/strata-core/src/media, #567).
    media = {
      pauseOnUnplug = lib.mkOption {
        type = lib.types.bool;
        default = true;
        example = false;
        description = ''
          Pause what is playing when the audio output it plays on goes
          away: headphones pulled from the jack, a USB headset unplugged, a
          Bluetooth headset switched off or out of range, a dock pulled
          out. Without it, PipeWire moves the sound to the next output
          (often the speakers). Every MPRIS player that is playing is
          paused (never resumed by strata), and a pill says so. A device
          connecting, an output or port picked by hand, and PipeWire or
          WirePlumber restarting pause nothing. Apps without MPRIS (most
          games) keep playing.
        '';
      };
    };

    # Clipboard history (crates/strata-core/src/clipboard): the palette's
    # Mod+V mode. In memory only, and cleared when the screen locks.
    clipboard = {
      history = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = ''
          Keep a history of what is copied, for the palette's clipboard mode
          (`Mod+V`). It is held in memory only (images on tmpfs under
          `$XDG_RUNTIME_DIR`), dropped when the screen locks, and nothing
          is kept while locked. Copies marked by a password manager
          (`x-kde-passwordManagerHint`) or from `excludeClasses` and
          `excludeSources` are never kept.
        '';
      };

      maxEntries = lib.mkOption {
        type = lib.types.ints.positive;
        default = 100;
        description = "The most clips kept; the oldest falls off.";
      };

      maxTextBytes = lib.mkOption {
        type = lib.types.ints.positive;
        default = 256 * 1024;
        defaultText = lib.literalExpression "256 * 1024";
        description = ''
          The largest text or file list kept, in bytes. A larger one is
          skipped whole, never cut short.
        '';
      };

      maxImageBytes = lib.mkOption {
        type = lib.types.ints.positive;
        default = 16 * 1024 * 1024;
        defaultText = lib.literalExpression "16 * 1024 * 1024";
        description = "The largest image kept, in bytes; a larger one is skipped.";
      };

      maxTotalBytes = lib.mkOption {
        type = lib.types.ints.positive;
        default = 64 * 1024 * 1024;
        defaultText = lib.literalExpression "64 * 1024 * 1024";
        description = ''
          All clips together, in bytes (they are held in memory). Over it,
          the oldest fall off.
        '';
      };

      excludeClasses = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        default =
          if pkgs.stdenv.hostPlatform.isDarwin then
            [
              "com.apple.Passwords"
              "com.apple.keychainaccess"
              "com.1password.1password"
              "com.agilebits.onepassword7"
              "com.bitwarden.desktop"
              "com.lastpass.LastPass"
              "org.keepassxc.keepassxc"
            ]
          else
            [
              "org.keepassxc.KeePassXC"
              "1Password"
              "Bitwarden"
            ];
        description = ''
          Window classes, or bundle identifiers on macOS (case-insensitive),
          whose copies are never kept: a copy made while one of them is
          focused. For desktop password
          managers that do not mark their copies.
        '';
      };

      excludeSources = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        default = [
          # LastPass, Bitwarden and 1Password (Chrome Web Store ids).
          "chrome-extension://hdokiejnpimakedhajhdlcegeplioahd/"
          "chrome-extension://nngceckbapebfimnlniiiahkandclblb/"
          "chrome-extension://aeblfdkhhhdcdjpifhhbdiojplfjncoa/"
        ];
        description = ''
          Prefixes of the source URL Chromium-based browsers attach to a
          copy (`chromium/x-source-url`); a copy from a matching source is
          never kept. The defaults are password-manager extensions. To find
          one's: copy from it, then run
          `wl-paste --type chromium/x-source-url`.
        '';
      };
    };

    binds = lib.mkOption {
      type = lib.types.attrsOf bindType;
      default = { };
      example = lib.literalExpression ''
        {
          comms = {
            key = "C";
            lua = '''hl.dsp.workspace.toggle_special("comms")''';
            hyprlang = "togglespecialworkspace, comms";
          };
        }
      '';
      description = ''
        strata's key bindings, keyed by a name of your choosing. Each feature
        contributes its bindings here, so a host can rebind or drop one by
        name (`programs.strata.binds.comms.key = "M"`, or
        `programs.strata.binds.comms.enable = false`). Written into home-manager's Hyprland config
        when {option}`hyprland.enable` is on; each binding must provide the
        dispatcher for the config format in use. On macOS, written into
        {option}`programs.aerospace.settings` when {option}`aerospace.enable`
        is on; each binding must provide `aerospace`.
      '';
    };
  };
}
