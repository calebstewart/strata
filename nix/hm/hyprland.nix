# strata's settings in home-manager's Hyprland config, and the rendering of
# `programs.strata.binds`. Handles both of home-manager's config formats: Lua
# (`configType = "lua"`) nests settings under `config` (hl.config) and binds
# as `hl.bind(combo, dispatcher)`; hyprlang takes settings at the top level and
# binds as "MODS, key, dispatcher, arg" strings.
{
  lib,
  config,
  ...
}:
let
  cfg = config.programs.strata;
  theme = import ../theme.nix { inherit lib; };
  hyprland = config.wayland.windowManager.hyprland;
  isLua = (hyprland.configType or "hyprlang") == "lua";
  format = if isLua then "lua" else "hyprlang";

  # Hyprland 0.57 removed the hyprlang config format ("config: remove legacy
  # config support"): it reads only Lua, whatever the file is called, and
  # fails on line 1 of a hyprland.conf. 0.56 and older still read hyprlang,
  # so this is a warning, not an assertion: the package may not be the
  # compositor that runs, and `package = null` hides its version.
  hyprlangUnsupported =
    !isLua && hyprland.package != null && lib.versionAtLeast (lib.getVersion hyprland.package) "0.57";

  colours = theme.roles cfg.colors;

  # strata's own layout (#442), a Lua one (./layout.lua) registered as
  # `lua:strata`. Off, `general.layout` is the Hyprland config's own.
  strataLayout = cfg.layout.enable;

  # ./layout.lua with its options before it, as `local options`: loaded by
  # home-manager's `require` before the settings that name the layout.
  layoutOptions = {
    ratio = cfg.layout.ratio;
    side_visible = cfg.layout.sideVisible;
    # The agent window's title (AGENT_WINDOW_TITLE_PREFIX in
    # crates/strata-core/src/project/mod.rs), the design viewer's app id
    # (nix/hm/design.nix) and the terminal's.
    agent_title_prefix = "Agents · ";
    design_class = "strata-design";
    terminal_class = cfg.terminal.appId;
  };
  layoutLua = ''
    -- strata's layout: nix/hm/layout.lua, written by programs.strata.
    local options = ${lib.generators.toLua { } layoutOptions}
  ''
  + builtins.readFile ./layout.lua;

  # The compositor settings strata depends on: no gaps, 1px borders, the
  # layout, and border colours from the palette. Each is mkDefault so a host
  # can still override one, but a config that sets these at normal priority
  # (rather than mkDefault) will win silently, so check for that when strata
  # looks wrong.
  borderColours = {
    active_border = lib.mkDefault "rgba(${colours.accent}ff)";
    inactive_border = lib.mkDefault "rgba(${colours.surfaceHigh}ff)";
  };

  hyprSettings = {
    general = {
      gaps_in = lib.mkDefault 0;
      gaps_out = lib.mkDefault 0;
      border_size = lib.mkDefault 1;
    }
    // lib.optionalAttrs strataLayout { layout = lib.mkDefault "lua:strata"; }
    # Lua takes `col` as a nested table; hyprlang spells the key with a dot.
    // (
      if isLua then
        { col = borderColours; }
      else
        lib.mapAttrs' (name: lib.nameValuePair "col.${name}") borderColours
    );

    decoration = {
      rounding = lib.mkDefault 0;
      # The glass surfaces (the layer rules below) are blurred at the theme's
      # strength.
      blur.size = lib.mkDefault theme.tokens.glass.blur;
    };

    # A notification click hands the app an XDG activation token (#339).
    # Hyprland focuses the window the app presents with it, even on another
    # workspace, only with this on. It also lets any app that asks for
    # activation take focus.
    misc.focus_on_activate = lib.mkDefault true;
    # What Hyprland draws where nothing else is: before the lock screen
    # maps at a locked start, after the boot splash (the NixOS module's
    # programs.strata.plymouth), the palette's background, not Hyprland's
    # near-black.
    misc.background_color = lib.mkDefault "rgb(${colours.background})";
  };

  # Blur behind the glass layer surfaces: the overlay, the palette, the
  # toasts, the status line's hover peek, the agent inbox, the system
  # monitor, the notification centre, the volume and brightness pill, the
  # portal, polkit and Bluetooth pairing cards, the desktop widgets, the slot
  # badge (#442), and
  # the scratch terminal when it is a panel (scratch.nix; its dim is the
  # palette's). `ignore_alpha` skips pixels more
  # transparent than the threshold, so only the glass panel is blurred, not
  # the clear space (or the soft shadow, at most half opaque, and the dim of
  # the palette, the inbox and the system monitor, at 0.45, and the notification centre's, at 0.35) around it. The glass
  # (0.78) and the overlay's shade (0.82) are above it. The lock screen is
  # deliberately not matched.
  glassNamespaces = "^strata-(overlay|palette|toasts|peek|inbox|sysmon|notifications|osd|portal|polkit|bluetooth|desktop|slot${lib.optionalString scratchPanel "|scratch"})$";
  scratchPanel = cfg.scratch.enable && cfg.scratch.backend == "panel";
  glassIgnoreAlpha = "0.6";
  # The desktop widgets fade themselves in (shell/desktop/DesktopWindow.qml).
  # Hyprland's own layer animation (fadeLayersIn, from `fade`: 700 ms here)
  # would run over that, as the surface maps, and made them take a second.
  desktopNamespace = "^strata-desktop$";
  luaLayerRules = [
    {
      name = "strata-glass";
      match.namespace = glassNamespaces;
      blur = true;
      ignore_alpha = builtins.fromJSON glassIgnoreAlpha;
    }
    {
      name = "strata-desktop";
      match.namespace = desktopNamespace;
      no_anim = true;
    }
  ];
  hyprlangLayerRules = [
    "blur on, match:namespace ${glassNamespaces}"
    "ignore_alpha ${glassIgnoreAlpha}, match:namespace ${glassNamespaces}"
    "no_anim on, match:namespace ${desktopNamespace}"
  ];

  # Sorted by name so the rendered config is stable.
  binds = lib.filter (bind: bind.enable) (
    lib.mapAttrsToList (name: bind: bind // { inherit name; }) cfg.binds
  );
  missing = lib.filter (bind: bind.${format} == null) binds;

  luaOptionNames = {
    release = "release";
    ignoreMods = "ignore_mods";
    nonConsuming = "non_consuming";
    autoConsuming = "auto_consuming";
    locked = "locked";
    repeating = "repeating";
  };
  hyprlangFlagLetters = {
    release = "r";
    ignoreMods = "i";
    nonConsuming = "n";
    # Lua only: hyprlang has no such flag. The assertion below rejects the
    # combination, so this letter is never rendered.
    autoConsuming = "";
    locked = "l";
    repeating = "e";
  };

  luaCombo = bind: lib.concatStringsSep " + " (bind.mods ++ [ bind.key ]);
  # The keys just pressed (#495, crates/strata-core/src/keys.rs): a bind
  # with Super, Alt or Ctrl first sends Hyprland's `event` dispatcher, which
  # Hyprland writes to its event socket as
  # `custom>>strata-key>>ALT+SHIFT+H>>move-column-left`, and strata-core
  # shows it while a recording or share asked for the keys. Plain typing
  # never reaches a bind; a bind with no such modifier (the volume and
  # media keys, Shift with them) sends nothing. Nor does an `autoConsuming`
  # one, whose callback's own result decides whether the key is consumed.
  chordMods = [
    "SUPER"
    "MOD4"
    "WIN"
    "LOGO"
    "ALT"
    "MOD1"
    "CTRL"
    "CONTROL"
  ];
  showsKeys =
    bind:
    lib.any (m: lib.elem (lib.toUpper m) chordMods) bind.mods && !(lib.elem "autoConsuming" bind.flags);
  keyEvent =
    bind:
    "strata-key>>${lib.concatStringsSep "+" (map lib.toUpper bind.mods ++ [ bind.key ])}>>${bind.name}";
  luaDispatcher =
    bind:
    if showsKeys bind then
      # A bind's `lua` may be a callback itself: it is run, so what it
      # returns (`{ pass_event = true }`) still counts; else dispatched.
      "function() hl.dispatch(hl.dsp.event(${builtins.toJSON (keyEvent bind)})) local d = (${bind.lua}) if type(d) == \"function\" then return d() end return hl.dispatch(d) end"
    else
      bind.lua;
  # Each bind is described as `strata:<name>`, so `hyprctl binds` and the
  # GlobalShortcuts approval card (#293) can say which named bind has a key.
  luaBind = bind: {
    _args = [
      (luaCombo bind)
      (lib.generators.mkLuaInline (luaDispatcher bind))
      (lib.generators.mkLuaInline "{ ${
        lib.concatStringsSep ", " (
          map (flag: "${luaOptionNames.${flag}} = true") (lib.unique bind.flags)
          ++ [ "description = ${builtins.toJSON "strata:${bind.name}"}" ]
        )
      } }")
    ];
  };
  hyprlangBind =
    bind:
    map (dispatcher: "${lib.concatStringsSep " " bind.mods}, ${bind.key}, ${dispatcher}") (
      lib.toList bind.hyprlang
    );

  # hyprlang spells flags into the keyword (`bindr`, `bindir`), so binds are
  # grouped by their flag letters, in a fixed order.
  hyprlangKeyword =
    bind:
    "bind"
    + lib.concatMapStrings (flag: hyprlangFlagLetters.${flag}) (
      lib.sort lib.lessThan (lib.unique bind.flags)
    );
  hyprlangBinds = lib.mapAttrs (_: lib.concatMap hyprlangBind) (lib.groupBy hyprlangKeyword binds);

  combos = map (
    bind:
    lib.concatStringsSep "+" (
      lib.sort lib.lessThan bind.mods
      ++ [ bind.key ]
      ++ lib.optional (lib.elem "release" bind.flags) "release"
    )
  ) binds;
  luaOnly = lib.filter (bind: lib.elem "autoConsuming" bind.flags) binds;
  duplicates = lib.unique (lib.filter (combo: lib.count (c: c == combo) combos > 1) combos);
in
{
  config = lib.mkIf (cfg.enable && cfg.hyprland.enable) {
    warnings = lib.optional hyprlangUnsupported ''
      programs.strata: wayland.windowManager.hyprland.configType = "hyprlang"
      writes a hyprland.conf, but Hyprland ${lib.getVersion hyprland.package} reads only Lua (hyprlang
      support was removed in 0.57), so it would fail on line 1 and strata's
      settings and binds would not apply. Set configType = "lua", or use a
      Hyprland older than 0.57.
    '';

    assertions = [
      {
        assertion = missing == [ ];
        message = ''
          These programs.strata.binds have no dispatcher for the ${format} config
          format: ${lib.concatMapStringsSep ", " (bind: bind.name) missing}.
          Set programs.strata.binds.<name>.${format}.
        '';
      }
      {
        assertion = isLua || !strataLayout;
        message = ''
          programs.strata.layout.enable is a Lua layout, which needs
          wayland.windowManager.hyprland.configType = "lua".
        '';
      }
      {
        assertion = isLua || luaOnly == [ ];
        message = "These programs.strata.binds set the autoConsuming flag, which only the Lua config has: ${
          lib.concatMapStringsSep ", " (bind: bind.name) luaOnly
        }.";
      }
      {
        assertion = duplicates == [ ];
        message = "These key combinations are bound more than once by programs.strata.binds: ${lib.concatStringsSep ", " duplicates}.";
      }
    ];

    wayland.windowManager.hyprland.extraLuaFiles = lib.mkIf (isLua && strataLayout) {
      "strata/layout" = layoutLua;
    };

    wayland.windowManager.hyprland.settings =
      (if isLua then { config = hyprSettings; } else hyprSettings)
      // (if isLua then { layer_rule = luaLayerRules; } else { layerrule = hyprlangLayerRules; })
      // lib.optionalAttrs (binds != [ ] && missing == [ ]) (
        if isLua then { bind = map luaBind binds; } else hyprlangBinds
      );
  };
}
