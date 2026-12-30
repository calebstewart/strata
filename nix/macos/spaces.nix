# The spaces on macOS: comms, research, media and the user's own, each an
# AeroSpace workspace that no project has. ../hm/spaces.nix has the options and
# the Linux version.
#
# Per enabled space this contributes a key, through `programs.strata.binds`,
# an AeroSpace callback per app that sends its windows there, the apps for the
# daemon to open with the key, and those to open at login.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.strata;
  sp = cfg.spaces;
  strata = lib.getExe' cfg.package "strata";

  builtinNames = [
    "comms"
    "research"
    "media"
  ];
  spaces = lib.filter (s: s.cfg.enable) (
    map (name: {
      inherit name;
      bind = name;
      cfg = sp.${name};
    }) builtinNames
    ++ lib.mapAttrsToList (name: space: {
      inherit name;
      bind = "space-${name}";
      cfg = space;
    }) sp.custom
  );
  appsOf = s: map (app: app.appId) (lib.attrValues s.cfg.apps);
  # Everything whose windows go to the space.
  idsOf = s: lib.unique (appsOf s ++ s.cfg.classes);

  atLogin = lib.concatMap (
    s: map (app: app.appId) (lib.filter (app: app.autostart) (lib.attrValues s.cfg.apps))
  ) spaces;

  badNames = lib.filter (
    name: builtins.match "[a-z0-9][a-z0-9-]*" name == null || lib.elem name builtinNames
  ) (lib.attrNames sp.custom);
  allIds = lib.concatMap idsOf spaces;
  duplicates = lib.unique (lib.filter (id: lib.count (other: other == id) allIds > 1) allIds);
  # A bundle identifier has a dot. The attribute's name, the default, has none.
  notBundles = lib.filter (id: !lib.hasInfix "." id) allIds;
in
{
  config = lib.mkIf (cfg.enable && pkgs.stdenv.hostPlatform.isDarwin) {
    assertions = [
      {
        assertion = badNames == [ ];
        message = "programs.strata.spaces.custom: ${lib.concatStringsSep ", " badNames} cannot name a space. A name is lowercase letters, digits and `-`, and not comms, research or media.";
      }
      {
        assertion = duplicates == [ ];
        message = "programs.strata.spaces: these apps are in more than one space: ${lib.concatStringsSep ", " duplicates}.";
      }
      {
        assertion = notBundles == [ ];
        message = "programs.strata.spaces: on macOS an app's `appId` and `classes` are bundle identifiers, as com.tinyspeck.slackmacgap, not: ${lib.concatStringsSep ", " notBundles}.";
      }
    ];

    programs.strata.spaces = {
      # The browser as it is, with the profile it asks for or used last.
      research.apps.browser = lib.mapAttrs (_: lib.mkDefault) {
        appId = "com.google.Chrome";
        autostart = false;
      };
      media.apps.spotify = lib.mapAttrs (_: lib.mkDefault) {
        appId = "com.spotify.client";
        autostart = false;
      };
    };

    programs.strata.binds = lib.mkIf cfg.keymap.enable (
      lib.listToAttrs (
        map (
          s:
          lib.nameValuePair s.bind (
            lib.mapAttrs (_: lib.mkDefault) {
              inherit (s.cfg) key;
              aerospace = "exec-and-forget ${strata} call space.toggle '${
                builtins.toJSON { inherit (s) name; }
              }'";
            }
          )
        ) (lib.filter (s: s.cfg.key != null) spaces)
      )
    );

    # After the user's own: AeroSpace runs the first that matches.
    programs.aerospace.settings = lib.mkIf (cfg.aerospace.enable && allIds != [ ]) {
      on-window-detected = lib.mkAfter (
        lib.concatMap (
          s:
          map (id: {
            "if".app-id = id;
            run = [ "move-node-to-workspace special:${s.name}" ];
          }) (idsOf s)
        ) spaces
      );
    };

    # In the background. One that runs already only gets a window if it has
    # none.
    launchd.agents.strata-spaces = lib.mkIf (atLogin != [ ]) {
      enable = true;
      config = {
        ProgramArguments = [
          "/bin/sh"
          "-c"
          ''for app; do /usr/bin/open -g -b "$app"; done''
          "strata-spaces"
        ]
        ++ atLogin;
        RunAtLoad = true;
        StandardErrorPath = "${config.home.homeDirectory}/Library/Logs/strata-spaces.log";
      };
    };
  };
}
