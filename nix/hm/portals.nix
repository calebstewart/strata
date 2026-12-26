# Portals (#286): strata owns the portal routing, and its own backend
# (strata-core, `org.freedesktop.impl.portal.desktop.strata`) is one of the
# portals it routes to.
#
# xdg-desktop-portal (1.22) reads one `<desktop>-portals.conf` per config
# directory, trying each entry of XDG_CURRENT_DESKTOP in order, and stacks
# what it finds: ~/.config first, then the system and data directories, where
# Hyprland's own hyprland-portals.conf sits. So the session's desktop is
# `strata:Hyprland`: ~/.config/xdg-desktop-portal/strata-portals.conf comes
# first, and what it routes to no installed backend falls through to
# Hyprland's. Hyprland sets XDG_CURRENT_DESKTOP itself; its `env` overrides
# that for everything it starts, the systemd import home-manager runs at
# startup included. Hyprland warns about a value other than its own unless
# misc:disable_xdg_env_checks is set. The frontend's unit gets the value
# too, in a drop-in, so the routing does not hang on that import.
#
# home-manager's Hyprland module already adds xdph and Hyprland's conf
# (xdg.portal.extraPortals, .configPackages); this adds gtk and strata,
# and gnome-keyring's Secret portal file with portals.secret.enable.
# Declares its own options.
{
  lib,
  config,
  pkgs,
  ...
}@args:
let
  cfg = config.programs.strata;
  portals = cfg.portals;
  # home-manager as a NixOS module passes the system's config as
  # osConfig (a specialArg); standalone it is absent.
  osConfig = args.osConfig or null;
  hyprland = config.wayland.windowManager.hyprland;
  isLua = (hyprland.configType or "hyprlang") == "lua";

  desktop = "strata:Hyprland";

  # Secret (#298, with portals.secret.enable): gnome-keyring backs it;
  # strata never hosts Secret itself. Its portal file says UseIn=gnome, so
  # without a route the frontend never picks it on strata:Hyprland; the
  # route names it. The file's DBusName is org.freedesktop.secrets, which
  # any Secret Service (KeePassXC, KWallet) may own, and only gnome-keyring
  # implements the portal backend there: hence off unless gnome-keyring is
  # the one. The file is also
  # installed in the home profile (xdg.portal.extraPortals), so the route
  # does not hang on the system profile carrying it; where both have it the
  # frontend skips the second as a duplicate. Only the .portal file: the
  # whole package in the profile would put an unwrapped gnome-keyring-daemon
  # and its D-Bus services beside the system's. The daemon stays the
  # system's (NixOS services.gnome.gnome-keyring), on org.freedesktop.secrets.
  gnomeKeyringPortal = pkgs.runCommand "gnome-keyring-portal" { } ''
    install -Dm644 ${pkgs.gnome-keyring}/share/xdg-desktop-portal/portals/gnome-keyring.portal \
      $out/share/xdg-desktop-portal/portals/gnome-keyring.portal
  '';

  # Wallpaper: gtk's writes org.gnome.desktop.background, which nothing
  # reads on Hyprland, so "Set as wallpaper" would do nothing; `none` makes
  # apps see there is no wallpaper portal instead.
  # Inhibit (#290): strata-core holds apps' idle, sleep and shutdown
  # inhibitors through logind and names them on the keep-awake tile; gtk's
  # passed only idle on, to org.freedesktop.ScreenSaver (now strata-idled's).
  routes = {
    default = [
      "hyprland"
      "gtk"
    ];
    "org.freedesktop.impl.portal.Wallpaper" = [ "none" ];
    # Settings (#287): the frontend asks every backend listed and merges
    # their answers, earlier ones winning per key. strata answers only
    # org.freedesktop.appearance; gtk still gives GTK's org.gnome.* keys
    # (fonts, cursor).
    "org.freedesktop.impl.portal.Settings" = [
      "strata"
      "gtk"
    ];
    "org.freedesktop.impl.portal.Inhibit" = [ "strata" ];
    # Screenshot (#292): strata's own capture, so an app's screenshot is
    # taken as strata's keys take one. PickColor is on the same interface;
    # strata runs hyprpicker for it, as xdph did.
    "org.freedesktop.impl.portal.Screenshot" = [ "strata" ];
    # Access (#291): strata's card for "may this app…?" (the camera, …);
    # gtk's dialog only where strata's backend is not installed.
    "org.freedesktop.impl.portal.Access" = [
      "strata"
      "gtk"
    ];
    # Background (#297): which apps have windows, strata's card for an app
    # running without one, and the overlay's list. No other backend
    # installed here serves it.
    "org.freedesktop.impl.portal.Background" = [ "strata" ];
    # Notification (#295): v2, straight into the attention router with the
    # app's id; gtk forwarded it to org.freedesktop.Notifications at v1.
    "org.freedesktop.impl.portal.Notification" = [
      "strata"
      "gtk"
    ];
    # AppChooser (#294): "Open … with…" in the palette when OpenURI has
    # no handler; gtk's dialog only without strata's backend.
    "org.freedesktop.impl.portal.AppChooser" = [
      "strata"
      "gtk"
    ];
    # FileChooser (#299): apps' open and save dialogs in the palette,
    # project-aware; gtk's dialog only without strata's backend.
    "org.freedesktop.impl.portal.FileChooser" = [
      "strata"
      "gtk"
    ];
  }
  // lib.optionalAttrs portals.secret.enable {
    "org.freedesktop.impl.portal.Secret" = [ "gnome-keyring" ];
  }
  # GlobalShortcuts (#293): strata's approval card, and runtime Hyprland
  # binds kept apart from the nix keymap. Those need Hyprland's Lua config
  # (`eval`); with hyprlang the interface stays with xdph.
  // lib.optionalAttrs isLua {
    "org.freedesktop.impl.portal.GlobalShortcuts" = [ "strata" ];
  };

  # Backends strata's routes never pick (#446): wlr has nothing xdph lacks,
  # and gnome's and kde's want their own shell. One named in a route (or a
  # `*` route) was asked for, and is left alone.
  strayNames = {
    xdg-desktop-portal-wlr = "wlr";
    xdg-desktop-portal-gnome = "gnome";
    xdg-desktop-portal-kde = "kde";
  };
  routed = lib.concatMap (lib.splitString ";") (
    lib.attrValues (config.xdg.portal.config.strata or { })
  );
  strays = lib.filter (
    p:
    let
      name = strayNames.${lib.getName p} or null;
    in
    name != null && !lib.elem name routed && !lib.elem "*" routed
  ) config.xdg.portal.extraPortals;
in
{
  options.programs.strata.portals = {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      example = false;
      description = ''
        Route xdg-desktop-portal's interfaces the way strata wants, with
        strata's own backend among the portals: sets `xdg.portal`, writes
        `~/.config/xdg-desktop-portal/strata-portals.conf`, and sets the
        session's `XDG_CURRENT_DESKTOP` to `strata:Hyprland` so the portal
        frontend reads it. The frontend reads its configuration when it
        starts: a change applies from the next login (or
        `systemctl --user restart xdg-desktop-portal`).
      '';
    };

    secret.enable = lib.mkOption {
      type = lib.types.bool;
      # lock.gnomeKeyring is the home's own sign of gnome-keyring, so it
      # holds with standalone home-manager, where osConfig is absent (#348).
      default =
        cfg.lock.gnomeKeyring.enable
        || (osConfig != null && (osConfig.services.gnome.gnome-keyring.enable or false));
      defaultText = lib.literalExpression "config.programs.strata.lock.gnomeKeyring.enable || osConfig.services.gnome.gnome-keyring.enable (the latter only where osConfig exists)";
      example = true;
      description = ''
        Serve the Secret portal (`org.freedesktop.portal.Secret`, which
        sandboxed apps use for their secrets) from gnome-keyring: installs
        gnome-keyring's `.portal` file in the profile and routes
        `org.freedesktop.impl.portal.Secret` to it. Only for a session whose
        Secret Service (`org.freedesktop.secrets`) is gnome-keyring's: the
        portal file points at that name, so with another provider there
        (KeePassXC, KWallet) apps would get a Secret portal that always
        fails. On by default with
        {option}`programs.strata.lock.gnomeKeyring.enable`, or when
        home-manager runs as a NixOS module with
        `services.gnome.gnome-keyring.enable`; off otherwise.
      '';
    };

    routes = lib.mkOption {
      type = lib.types.attrsOf (lib.types.listOf lib.types.str);
      default = { };
      example = {
        "org.freedesktop.impl.portal.FileChooser" = [ "gtk" ];
        "org.freedesktop.impl.portal.Secret" = [ "none" ];
      };
      description = ''
        Backends per portal interface, in order of preference, merged over
        strata's own (`default` is `hyprland`, `gtk`; `Wallpaper` is
        `none`; `Settings`, `Access`, `Notification`, `AppChooser` and
        `FileChooser` are `strata`, `gtk`; `Inhibit`, `Screenshot` and
        `Background` are `strata`, and so is `GlobalShortcuts` with
        Hyprland's Lua config; `Secret` is `gnome-keyring` with
        `portals.secret.enable`). A key is an interface's implementation name
        (`org.freedesktop.impl.portal.<Name>`) or `default`; a value lists
        backends by their `.portal` file's name, and may be `none` (no
        backend) or `*` (any that has the interface). See portals.conf(5).
      '';
    };
  };

  config = lib.mkIf (cfg.enable && portals.enable) (
    lib.mkMerge [
      {
        warnings = lib.optional (strays != [ ]) ''
          xdg.portal.extraPortals holds ${lib.concatMapStringsSep ", " lib.getName strays}, which
          strata's portal routing never uses: xdg-desktop-portal-hyprland, -gtk
          and strata's own backend serve every interface it routes. Remove it,
          or name it in programs.strata.portals.routes for the interfaces it
          should serve.
        '';

        xdg.portal = {
          enable = true;
          extraPortals = [
            pkgs.xdg-desktop-portal-gtk
            cfg.package
          ]
          ++ lib.optional portals.secret.enable gnomeKeyringPortal;
          config.strata = lib.mapAttrs (_: lib.mkDefault) routes // portals.routes;
        };

        # The frontend gets the desktop directly too, so the routing holds
        # whether or not Hyprland's environment reaches the systemd user
        # manager (home-manager's import off, UWSM, or Hyprland settings
        # not managed by strata). D-Bus activation starts it through this
        # unit.
        xdg.configFile."systemd/user/xdg-desktop-portal.service.d/strata.conf".text = ''
          [Service]
          Environment=XDG_CURRENT_DESKTOP=${desktop}
        '';
      }
      (lib.mkIf cfg.hyprland.enable {
        wayland.windowManager.hyprland.settings =
          if isLua then
            {
              env = [
                {
                  _args = [
                    "XDG_CURRENT_DESKTOP"
                    desktop
                  ];
                }
              ];
              config.misc.disable_xdg_env_checks = lib.mkDefault true;
            }
          else
            {
              env = [ "XDG_CURRENT_DESKTOP,${desktop}" ];
              misc.disable_xdg_env_checks = lib.mkDefault true;
            };
      })
    ]
  );
}
