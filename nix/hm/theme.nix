# The toolkits' theme (#447): GTK 3 and 4, Qt, hyprtoolkit, the cursor and
# the icon theme follow `programs.strata.palette`, so other apps' windows
# are drawn in the colours of strata's own.
#
# Nothing here draws anything: it feeds home-manager's own `gtk.*`, `qt.*`,
# `dconf.settings` and `home.pointerCursor`, each value a mkDefault, so a
# setting of the user's own wins option by option (as alacritty.nix does).
# The colours come from nix/theme.nix: `mkGtkCss` (libadwaita's named
# colours), `mkQtColors` (a qt5ct colour scheme) and `mkHyprtoolkit`.
#
# - GTK 3: the adw-gtk3 theme (its dark variant on a dark palette), which is
#   drawn from libadwaita's named colours, plus those colours in gtk.css.
# - GTK 4 and libadwaita: no theme, the same colours in gtk.css.
# - dconf's org/gnome/desktop/interface, which GTK reads on Wayland and
#   xdg-desktop-portal-gtk serves to sandboxed apps: the colour scheme, and
#   the GTK, icon and cursor themes.
# - Qt: a platform theme (qt6ct, or hyprqt6engine from a package the user
#   supplies) with Fusion, the style that draws wholly from the QPalette,
#   and the colour scheme.
# - The cursor and the icon theme are assets no palette can express, so they
#   are packages with defaults: Adwaita's cursor, and Papirus by scheme.
#
# What is read back rather than written twice: Qt's and hyprtoolkit's icon
# theme, dconf's keys and Hyprland's cursor come from `gtk.iconTheme`,
# `gtk.gtk3.theme` and `home.pointerCursor` as they ended up, so a theme of
# the user's own reaches everything strata would have told.
{
  lib,
  config,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  t = cfg.theme;
  theme = import ../theme.nix { inherit lib; };

  scheme = theme.scheme cfg.palette;
  isLua = (config.wayland.windowManager.hyprland.configType or "hyprlang") == "lua";

  # A name that may differ by scheme: "Papirus-Dark" on a dark palette.
  schemeName = lib.types.either lib.types.str (
    lib.types.submodule {
      options = {
        dark = lib.mkOption {
          type = lib.types.str;
          description = "The name on a dark palette.";
        };
        light = lib.mkOption {
          type = lib.types.str;
          description = "The name on a light palette.";
        };
      };
    }
  );
  byScheme = name: if builtins.isAttrs name then name.${scheme} else name;

  on = cfg.enable && t.enable;

  css = theme.mkGtkCss cfg.palette;
  qtColors = pkgs.writeText "strata-qt-colors.conf" (theme.mkQtColors cfg.palette);

  # The themes as they ended up, the user's own included.
  gtkTheme = if config.gtk.enable then config.gtk.gtk3.theme else null;
  iconTheme =
    if config.gtk.enable && config.gtk.iconTheme != null then
      config.gtk.iconTheme.name
    else if t.icons != null then
      byScheme t.icons.name
    else
      null;
  cursor = config.home.pointerCursor;
  hasCursor = t.cursor != null && cursor.enable;

  # hyprqt6engine's plugins where Qt looks in a profile. Its own build
  # installs them one level up (lib/qt-6/platformthemes), which
  # home-manager's QT_PLUGIN_PATH does not reach, and Qt would then fall
  # back to no theme without a word. Either layout is taken; a package with
  # no platform theme plugin fails the build.
  hyprQtPlugins =
    let
      plugins = "$out/${pkgs.qt6.qtbase.qtPluginPrefix}";
    in
    pkgs.runCommand "strata-hyprqt6engine-plugins" { } ''
      mkdir -p ${plugins}
      for dir in ${t.qt.package}/${pkgs.qt6.qtbase.qtPluginPrefix} ${t.qt.package}/lib/qt-6; do
        for kind in platformthemes styles; do
          if [ -d $dir/$kind ] && [ ! -e ${plugins}/$kind ]; then
            ln -s $dir/$kind ${plugins}/$kind
          fi
        done
      done
      ls ${plugins}/platformthemes/*.so >/dev/null \
        || { echo "programs.strata.theme.qt.package (${t.qt.package}) has no Qt 6 platform theme plugin"; exit 1; }
    '';

  # home-manager's name for each engine: "qtct" is qt5ct and qt6ct together
  # (QT_QPA_PLATFORMTHEME=qt5ct, which both answer to), anything else is
  # the variable's own value.
  platformTheme =
    if t.qt.engine == "hyprqt6engine" then
      {
        name = "hyprqt6engine";
        package = hyprQtPlugins;
      }
    else if t.qt.qt5 then
      { name = "qtct"; }
    else
      {
        name = "qt6ct";
        package = pkgs.qt6Packages.qt6ct;
      };
  # A Qt style of the user's own (`qt.style.name`, which becomes
  # QT_STYLE_OVERRIDE) is their theme for Qt: strata's palette under another
  # style's drawing is neither.
  qtStyled = config.qt.style.name != null;
  # Whether the platform theme in use is the one strata chose. With another
  # (the user's own `qt.platformTheme`), strata's files for its engine would
  # be read by nothing.
  qtIsOurs =
    config.qt.enable
    && !qtStyled
    && config.qt.platformTheme != null
    && config.qt.platformTheme.name == platformTheme.name;
  qtctSettings = {
    Appearance = {
      style = "Fusion";
      custom_palette = true;
      color_scheme_path = "${qtColors}";
    }
    // lib.optionalAttrs (iconTheme != null) { icon_theme = iconTheme; };
    # Qt's own fixed font, as without a platform theme. qt6ct gives apps
    # that ask for the system's monospace font the general one when this is
    # unset. The general font is left to Qt.
    Fonts.fixed = ''"monospace,9"'';
  };
  # Hyprland's `env` for these variables, each with the value systemd's user
  # environment has, so a value of the user's own there holds for both.
  hyprEnv = map (
    name:
    let
      pair = [
        name
        (toString config.systemd.user.sessionVariables.${name})
      ];
    in
    if isLua then { _args = pair; } else lib.concatStringsSep "," pair
  );
  # Key by key, so a qt6ct setting of the user's own (a font) joins these.
  qtctDefaults = lib.mapAttrs (_: lib.mapAttrs (_: lib.mkDefault)) qtctSettings;
  # Whether the icon theme in use is strata's and nothing installs it:
  # home-manager's GTK module installs `gtk.iconTheme`'s package, when on.
  iconsUninstalled = t.icons != null && !(config.gtk.enable && config.gtk.iconTheme != null);
in
{
  options.programs.strata.theme = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Carry {option}`palette` into other apps: GTK 3 and 4, Qt, hyprtoolkit,
        the cursor and the icon theme. Every setting is a default, so
        home-manager's own `gtk.*`, `qt.*` and `home.pointerCursor` win where
        you set them. This turns `gtk.enable` and `qt.enable` on, so
        home-manager writes GTK's `gtk.css` and `settings.ini` and Qt's
        `qt6ct.conf`: a file of your own in one of those places stops the
        switch until it is moved. Off: strata sets none of this.
      '';
    };

    gtk.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        GTK 3 (the adw-gtk3 theme) and GTK 4 and libadwaita, with
        libadwaita's named colours from the palette in each one's `gtk.css`,
        and dconf's `org/gnome/desktop/interface` keys.
      '';
    };

    qt = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = ''
          Qt: a platform theme ({option}`theme.qt.engine`) with the Fusion
          style and a colour scheme from the palette. Sets
          `QT_QPA_PLATFORMTHEME` for the session.
        '';
      };

      engine = lib.mkOption {
        type = lib.types.enum [
          "qt6ct"
          "hyprqt6engine"
        ];
        default = "qt6ct";
        description = ''
          The Qt platform theme that loads the colour scheme. `qt6ct` is in
          nixpkgs. `hyprqt6engine` is Hyprland's own, for Qt 6 only, and
          needs {option}`theme.qt.package`.
        '';
      };

      package = lib.mkOption {
        type = lib.types.nullOr lib.types.package;
        default = null;
        description = ''
          The hyprqt6engine package, for `engine = "hyprqt6engine"`, as its
          own flake builds it (plugins in `lib/qt-6`) or with them in
          `lib/qt-6/plugins`.
        '';
      };

      qt5 = lib.mkOption {
        type = lib.types.bool;
        default = false;
        description = ''
          Theme Qt 5 apps too, through qt5ct, which brings Qt 5's libraries
          along. Only with `engine = "qt6ct"`.
        '';
      };
    };

    hyprtoolkit.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Write `hypr/hyprtoolkit.conf` from the palette, for Hyprland's own
        dialogs and the apps built on hyprtoolkit.
      '';
    };

    cursor = lib.mkOption {
      type = lib.types.nullOr (
        lib.types.submodule {
          options = {
            package = lib.mkOption {
              type = lib.types.package;
              description = "The package with the cursor theme in `share/icons`.";
            };
            name = lib.mkOption {
              type = schemeName;
              description = "The cursor theme's name, or one each for `dark` and `light` palettes.";
            };
            size = lib.mkOption {
              type = lib.types.ints.positive;
              default = 24;
              description = "The cursor's size.";
            };
          };
        }
      );
      default = {
        package = pkgs.adwaita-icon-theme;
        name = "Adwaita";
      };
      defaultText = lib.literalExpression ''
        {
          package = pkgs.adwaita-icon-theme;
          name = "Adwaita";
          size = 24;
        }
      '';
      description = ''
        The cursor theme, set through `home.pointerCursor` for GTK, Qt,
        XWayland and Hyprland alike. `null` leaves the cursor alone.
      '';
    };

    icons = lib.mkOption {
      type = lib.types.nullOr (
        lib.types.submodule {
          options = {
            package = lib.mkOption {
              type = lib.types.package;
              description = "The package with the icon theme in `share/icons`.";
            };
            name = lib.mkOption {
              type = schemeName;
              description = "The icon theme's name, or one each for `dark` and `light` palettes.";
            };
          };
        }
      );
      default = {
        package = pkgs.papirus-icon-theme;
        name = {
          dark = "Papirus-Dark";
          light = "Papirus-Light";
        };
      };
      defaultText = lib.literalExpression ''
        {
          package = pkgs.papirus-icon-theme;
          name = {
            dark = "Papirus-Dark";
            light = "Papirus-Light";
          };
        }
      '';
      description = ''
        The icon theme, for GTK, Qt and hyprtoolkit. `null` leaves icons
        alone.
      '';
    };
  };

  config = lib.mkMerge [
    (lib.mkIf (on && t.gtk.enable) {
      gtk = {
        enable = lib.mkDefault true;
        # GTK 3 alone, and only when `gtk.theme` is not set: that one is
        # also GTK 2's and, before stateVersion 26.05, GTK 4's, where a
        # theme is imported over libadwaita's own stylesheet.
        gtk3.theme = lib.mkIf (config.gtk.theme == null) (
          lib.mkDefault {
            name = if scheme == "dark" then "adw-gtk3-dark" else "adw-gtk3";
            package = pkgs.adw-gtk3;
          }
        );
        colorScheme = lib.mkDefault scheme;
        iconTheme = lib.mkIf (t.icons != null) (
          lib.mkDefault {
            inherit (t.icons) package;
            name = byScheme t.icons.name;
          }
        );
        gtk3.extraCss = lib.mkDefault css;
        gtk4.extraCss = lib.mkDefault css;
      };

      # What GTK reads on Wayland, where settings.ini is only the fallback,
      # and what GTK 3 apps that do not ask the portal take light or dark
      # from. Needs the dconf service, as the sound theme's key does (#418).
      dconf.settings."org/gnome/desktop/interface" = lib.mapAttrs (_: lib.mkDefault) (
        {
          color-scheme = "prefer-${scheme}";
        }
        // lib.optionalAttrs (gtkTheme != null) { gtk-theme = gtkTheme.name; }
        // lib.optionalAttrs (iconTheme != null) { icon-theme = iconTheme; }
        // lib.optionalAttrs hasCursor {
          cursor-theme = cursor.name;
          cursor-size = cursor.size;
        }
      );
    })

    # Qt and hyprtoolkit are told the icon theme whether or not GTK's part
    # (or `gtk.enable` itself) is on.
    (lib.mkIf (on && iconsUninstalled) {
      home.packages = [ t.icons.package ];
    })

    (lib.mkIf (on && t.qt.enable) {
      assertions = [
        {
          assertion = t.qt.engine == "hyprqt6engine" -> t.qt.package != null;
          message = ''programs.strata.theme.qt.engine = "hyprqt6engine" needs programs.strata.theme.qt.package: hyprqt6engine is not in nixpkgs.'';
        }
      ];
      warnings =
        lib.optional (t.qt.engine == "hyprqt6engine" && t.qt.qt5)
          ''programs.strata.theme.qt.qt5 does nothing with engine = "hyprqt6engine", which is for Qt 6 only.'';

      qt = {
        enable = lib.mkDefault true;
        # As a whole, so a platform theme of the user's own does not keep
        # strata's package.
        platformTheme = lib.mkIf (!qtStyled) (lib.mkDefault platformTheme);
        qt6ctSettings = lib.mkIf (qtIsOurs && t.qt.engine == "qt6ct") qtctDefaults;
        qt5ctSettings = lib.mkIf (qtIsOurs && t.qt.engine == "qt6ct" && t.qt.qt5) qtctDefaults;
      };

      xdg.configFile."hypr/hyprqt6engine.conf" = lib.mkIf (qtIsOurs && t.qt.engine == "hyprqt6engine") {
        text = lib.mkDefault (
          ''
            # Generated by strata (nix/hm/theme.nix).
            theme {
              style = Fusion
              color_scheme = ${qtColors}
          ''
          + lib.optionalString (iconTheme != null) ''
            ${"  "}icon_theme = ${iconTheme}
          ''
          + ''
            }
          ''
        );
      };
    })

    (lib.mkIf (on && t.hyprtoolkit.enable) {
      xdg.configFile."hypr/hyprtoolkit.conf".text = lib.mkDefault (
        theme.mkHyprtoolkit {
          inherit (cfg) palette;
          fonts = lib.mapAttrs (_: font: font.family) cfg.fonts;
          inherit iconTheme;
        }
      );
    })

    (lib.mkIf (on && t.cursor != null) {
      # hyprcursor's part is left off: it is for a theme built in that
      # format, which Adwaita's is not. Hyprland falls back to XCursor.
      home.pointerCursor = {
        enable = lib.mkDefault true;
        package = lib.mkDefault t.cursor.package;
        name = lib.mkDefault (byScheme t.cursor.name);
        # The size goes with strata's own cursor: under a cursor of the
        # user's own, home-manager's default size stays as it was.
        size = lib.mkIf (cursor.name == byScheme t.cursor.name) (lib.mkDefault t.cursor.size);
        gtk.enable = lib.mkDefault true;
      };
    })

    # The session's variables where a login shell's do not reach
    # (home-manager's session variables are a login shell's): Hyprland's
    # `env`, for what Hyprland draws, hands to XWayland and starts from its
    # binds, and systemd's user environment, for what strata-core starts (as
    # ozone.nix has it). The cursor is whichever `home.pointerCursor` ended
    # up with, and none when that is off.
    (lib.mkIf (on && hasCursor) {
      systemd.user.sessionVariables = {
        XCURSOR_THEME = lib.mkDefault cursor.name;
        XCURSOR_SIZE = lib.mkDefault cursor.size;
      };
    })
    (lib.mkIf (on && hasCursor && cfg.hyprland.enable) {
      wayland.windowManager.hyprland.settings.env = hyprEnv [
        "XCURSOR_THEME"
        "XCURSOR_SIZE"
      ];
    })
    # Qt's platform theme and where its plugin is, which home-manager's Qt
    # module puts in systemd's environment itself.
    (lib.mkIf (on && t.qt.enable && qtIsOurs && cfg.hyprland.enable) {
      wayland.windowManager.hyprland.settings.env = hyprEnv [
        "QT_QPA_PLATFORMTHEME"
        "QT_PLUGIN_PATH"
      ];
    })
  ];
}
